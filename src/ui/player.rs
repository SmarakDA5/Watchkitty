use crate::models::{
    format_duration, DownloadMode, GestureConfig, ResolvedStreams, ThemeMode, VideoChapter,
    VideoDetails, VideoSummary,
};
use crate::player::{FrameBuffer, PlaybackStatus, PlayerSnapshot, TrackType};
use crate::sponsorblock::{SkipSegment, SponsorBlockPreferences, SponsorCategory};
use crate::ui::messages::{Message, QualityChoice, SpeedChoice, TrackChoice};
use crate::ui::{
    card_style, elevated_style, ghost_button_style, muted_text, outline_button_style,
    primary_button_style, thumbnail_box, toggle_button_style, truncate_text, PaletteTokens,
};
use crate::youtube::metadata::join_meta;
use iced::mouse;
use iced::widget::canvas::{self, Canvas, Event as CanvasEvent, Frame, Geometry, Path};
use iced::widget::shader::{self, Shader, Viewport};
use iced::widget::{
    button, column, container, pick_list, row, scrollable, slider, text, text_input, Space,
};
use iced::wgpu;
use iced::{Alignment, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme};
use std::collections::{HashMap, HashSet};

const VIDEO_WGSL: &str = r#"
struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var positions = array<vec2<f32>, 4>(
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
    );
    var uvs = array<vec2<f32>, 4>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
    );
    var out: VertexOut;
    out.pos = vec4<f32>(positions[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@group(0) @binding(0) var frame_tex: texture_2d<f32>;
@group(0) @binding(1) var frame_sampler: sampler;

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let sample = textureSample(frame_tex, frame_sampler, in.uv);
    // libmpv `rgb0` leaves byte 3 uninitialized; force opaque alpha in shader at zero CPU cost.
    return vec4<f32>(sample.rgb, 1.0);
}
"#;

pub struct VideoShader {
    pub frames: FrameBuffer,
    pub revision: u64,
    pub gestures: GestureConfig,
}

#[derive(Default)]
pub struct VideoShaderState {
    last_click_at: Option<std::time::Instant>,
    last_click_zone: u8,
}

impl shader::Program<Message> for VideoShader {
    type State = VideoShaderState;
    type Primitive = VideoPrimitive;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        let pos = cursor.position_in(bounds)?;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let rel_x = (pos.x / bounds.width.max(1.0)).clamp(0.0, 1.0);
                let zone = if rel_x < 0.33 {
                    0
                } else if rel_x > 0.67 {
                    2
                } else {
                    1
                };
                let now = std::time::Instant::now();
                let is_double = state
                    .last_click_at
                    .map(|t| t.elapsed() <= std::time::Duration::from_millis(320) && state.last_click_zone == zone)
                    .unwrap_or(false);
                if is_double {
                    state.last_click_at = None;
                    let action = match zone {
                        0 => self.gestures.double_tap_left,
                        2 => self.gestures.double_tap_right,
                        _ => self.gestures.double_tap_center,
                    };
                    if action != crate::models::GestureAction::None {
                        return Some(shader::Action::publish(Message::TriggerGesture(action)).and_capture());
                    }
                } else {
                    state.last_click_at = Some(now);
                    state.last_click_zone = zone;
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / 40.0,
                };
                if dy.abs() > 0.01 && self.gestures.scroll_wheel != crate::models::ScrollGesture::None {
                    return Some(shader::Action::publish(Message::ScrollOnVideo(dy)).and_capture());
                }
            }
            _ => {}
        }
        None
    }

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        VideoPrimitive {
            frames: self.frames.clone(),
            revision: self.revision,
        }
    }
}

#[derive(Debug)]
pub struct VideoPrimitive {
    frames: FrameBuffer,
    revision: u64,
}

pub struct VideoPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    tex_format: wgpu::TextureFormat,
    texture: Option<wgpu::Texture>,
    bind_group: Option<wgpu::BindGroup>,
    tex_width: u32,
    tex_height: u32,
    uploaded_revision: u64,
}

impl shader::Pipeline for VideoPipeline {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("watchkitty_video_shader"),
            source: wgpu::ShaderSource::Wgsl(VIDEO_WGSL.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("watchkitty_video_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("watchkitty_video_pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("watchkitty_video_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            multiview: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("watchkitty_video_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let tex_format = if format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };

        // Create a 1x1 black placeholder texture so initial draws are valid.
        let (texture, bind_group) =
            create_video_texture(device, &bind_group_layout, &sampler, tex_format, 1, 1);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[0u8, 0, 0, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );

        Self {
            pipeline,
            bind_group_layout,
            sampler,
            tex_format,
            texture: Some(texture),
            bind_group: Some(bind_group),
            tex_width: 1,
            tex_height: 1,
            uploaded_revision: 0,
        }
    }
}

fn create_video_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("watchkitty_video_frame_tex"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("watchkitty_video_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    (texture, bind_group)
}

impl shader::Primitive for VideoPrimitive {
    type Pipeline = VideoPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &Rectangle,
        _viewport: &Viewport,
    ) {
        if self.revision == pipeline.uploaded_revision {
            return;
        }
        let fb = self.frames.lock().unwrap_or_else(|e| e.into_inner());
        if fb.width == 0 || fb.height == 0 || fb.rgba.len() < (fb.width as usize) * (fb.height as usize) * 4
        {
            return;
        }
        if fb.width != pipeline.tex_width || fb.height != pipeline.tex_height || pipeline.texture.is_none()
        {
            let (tex, bg) = create_video_texture(
                device,
                &pipeline.bind_group_layout,
                &pipeline.sampler,
                pipeline.tex_format,
                fb.width,
                fb.height,
            );
            pipeline.texture = Some(tex);
            pipeline.bind_group = Some(bg);
            pipeline.tex_width = fb.width;
            pipeline.tex_height = fb.height;
        }
        if let Some(ref tex) = pipeline.texture {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &fb.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(fb.width * 4),
                    rows_per_image: Some(fb.height),
                },
                wgpu::Extent3d {
                    width: fb.width,
                    height: fb.height,
                    depth_or_array_layers: 1,
                },
            );
            pipeline.uploaded_revision = fb.revision;
        }
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(ref bg) = pipeline.bind_group else {
            return false;
        };
        render_pass.set_pipeline(&pipeline.pipeline);
        render_pass.set_bind_group(0, bg, &[]);
        render_pass.draw(0..4, 0..1);
        true
    }
}

/// Custom Canvas seekbar rendering buffered range, SponsorBlock colored segments, and scrub knob.
pub struct SponsorSeekBar<'a> {
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub segments: &'a [SkipSegment],
    pub sb_enabled: bool,
    pub sb_prefs: &'a SponsorBlockPreferences,
    pub mode: ThemeMode,
}

#[derive(Default)]
pub struct SeekBarState {
    dragging: bool,
    hover_x: Option<f32>,
}

impl<'a> canvas::Program<Message> for SponsorSeekBar<'a> {
    type State = SeekBarState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &CanvasEvent,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if self.duration <= 0.1 {
            return None;
        }
        let pos_in = cursor.position_in(bounds);
        match event {
            CanvasEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = pos_in {
                    state.dragging = true;
                    state.hover_x = Some(p.x.clamp(0.0, bounds.width));
                    let frac = (p.x / bounds.width).clamp(0.0, 1.0) as f64;
                    return Some(
                        canvas::Action::publish(Message::SeekAbsolute(frac * self.duration))
                            .and_capture(),
                    );
                }
            }
            CanvasEvent::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(p) = pos_in {
                    state.hover_x = Some(p.x.clamp(0.0, bounds.width));
                    if state.dragging {
                        let frac = (p.x / bounds.width).clamp(0.0, 1.0) as f64;
                        return Some(
                            canvas::Action::publish(Message::SeekAbsolute(frac * self.duration))
                                .and_capture(),
                        );
                    }
                    return Some(canvas::Action::request_redraw());
                } else {
                    state.hover_x = None;
                }
            }
            CanvasEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.dragging {
                    state.dragging = false;
                    return Some(canvas::Action::request_redraw().and_capture());
                }
            }
            _ => {}
        }
        None
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = PaletteTokens::for_mode(self.mode);
        let mut frame = Frame::new(renderer, bounds.size());
        let bar_h = 8.0;
        let bar_y = (bounds.height - bar_h) * 0.5;
        let w = bounds.width;

        // Track background
        frame.fill_rectangle(
            Point::new(0.0, bar_y),
            Size::new(w, bar_h),
            t.surface_hover,
        );

        if self.duration > 0.1 {
            // Buffered range
            let buf_frac = (self.buffered / self.duration).clamp(0.0, 1.0) as f32;
            frame.fill_rectangle(
                Point::new(0.0, bar_y),
                Size::new(w * buf_frac, bar_h),
                Color::from_rgba(0.65, 0.72, 0.80, 0.45),
            );

            // Played progress
            let play_frac = (self.position / self.duration).clamp(0.0, 1.0) as f32;
            frame.fill_rectangle(
                Point::new(0.0, bar_y),
                Size::new(w * play_frac, bar_h),
                t.accent,
            );

            // SponsorBlock segment markers overlaid cleanly above the base fill
            if self.sb_enabled {
                for seg in self.segments {
                    if !self.sb_prefs.is_enabled(seg.category) {
                        continue;
                    }
                    let start_f = (seg.start / self.duration).clamp(0.0, 1.0) as f32;
                    let end_f = (seg.end / self.duration).clamp(0.0, 1.0) as f32;
                    let seg_w = ((end_f - start_f) * w).max(3.0);
                    let (r, g, b) = seg.category.color_rgb();
                    frame.fill_rectangle(
                        Point::new(start_f * w, bar_y - 1.0),
                        Size::new(seg_w, bar_h + 2.0),
                        Color::from_rgba(r, g, b, 0.90),
                    );
                }
            }

            // Hover indicator line
            if let Some(hx) = state.hover_x {
                frame.fill_rectangle(
                    Point::new(hx - 1.0, 2.0),
                    Size::new(2.0, bounds.height - 4.0),
                    Color::from_rgba(1.0, 1.0, 1.0, 0.5),
                );
            }

            // Playhead handle
            let knob_x = (play_frac * w).clamp(6.0, (w - 6.0).max(6.0));
            let knob = Path::circle(Point::new(knob_x, bounds.height * 0.5), 7.0);
            frame.fill(&knob, t.text_primary);
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) && self.duration > 0.1 {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    mode: ThemeMode,
    fullscreen: bool,
    video: Option<&'a VideoSummary>,
    details: Option<&'a VideoDetails>,
    streams: Option<&'a ResolvedStreams>,
    is_loading_streams: bool,
    stream_error: Option<&'a str>,
    snap: &'a PlayerSnapshot,
    frames: FrameBuffer,
    frame_revision: u64,
    segments: &'a [SkipSegment],
    sb_enabled: bool,
    sb_prefs: &'a SponsorBlockPreferences,
    active_skip_prompt: Option<&'a SkipSegment>,
    skip_banner: Option<&'a str>,
    description_expanded: bool,
    saved_ids: &'a HashSet<String>,
    subscribed_ids: &'a HashSet<String>,
    show_related: bool,
    autoplay_next: bool,
    queue_len: usize,
    hwdec_enabled: bool,
    selected_quality_key: Option<&'a str>,
    selected_audio_key: Option<&'a str>,
    submit_drawer_open: bool,
    submit_start: &'a str,
    submit_end: &'a str,
    submit_category: SponsorCategory,
    submit_status: Option<&'a str>,
    audio_only_mode: bool,
    gestures: &'a GestureConfig,
    download_menu_open: bool,
    download_status: Option<&'a str>,
    is_liked: bool,
    chapters: &'a [VideoChapter],
    loop_label: &'a str,
    loop_active: bool,
    jump_input: &'a str,
    sidebar_show_queue: bool,
    queue: &'a [VideoSummary],
    queue_index: Option<usize>,
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let video_height = if fullscreen {
        Length::Fill
    } else if audio_only_mode {
        Length::Fixed(240.0)
    } else {
        Length::Fixed(520.0)
    };

    let video_surface: Element<'a, Message> = if audio_only_mode {
        let thumb = video
            .and_then(|v| v.thumbnail_url.as_ref())
            .and_then(|u| thumbnails.get(u))
            .cloned();
        let title_str = video.map(|v| v.title.as_str()).unwrap_or("Audio-only mode");
        let ch_str = video.map(|v| v.channel_name.as_str()).unwrap_or("");
        container(
            row![
                thumbnail_box(thumb, "AUDIO ONLY", 256.0, 144.0, mode),
                column![
                    text("Audio-only Data Saver Active").size(18).color(t.accent),
                    text(title_str).size(16).color(t.text_primary),
                    muted_text(ch_str, mode, 13.0),
                    muted_text(
                        "Only the audio stream is fetched and decoded. Video bytes are not downloaded.",
                        mode,
                        12.0,
                    ),
                    button(text("Switch back to video").size(12))
                        .padding([7, 14])
                        .style(outline_button_style(mode))
                        .on_press(Message::ToggleAudioOnlyMode),
                ]
                .spacing(8)
                .width(Length::Fill),
            ]
            .spacing(20)
            .align_y(Alignment::Center)
            .padding(20),
        )
        .width(Length::Fill)
        .height(video_height)
        .center_y(video_height)
        .style(card_style(mode))
        .into()
    } else {
        container(
            Shader::new(VideoShader {
                frames,
                revision: frame_revision,
                gestures: gestures.clone(),
            })
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(video_height)
        .style(|_| container::Style {
            background: Some(Color::BLACK.into()),
            ..Default::default()
        })
        .into()
    };

    // Status overlay hint if loading or error
    let status_overlay: Element<'a, Message> = if is_loading_streams {
        container(text("Resolving streams via InnerTube…").size(13).color(t.accent))
            .padding([6, 12])
            .style(elevated_style(mode))
            .into()
    } else if let Some(err) = stream_error {
        container(text(err).size(13).color(t.danger))
            .padding([6, 12])
            .style(elevated_style(mode))
            .into()
    } else if let Some(ref err) = snap.last_error {
        container(text(err).size(13).color(t.danger))
            .padding([6, 12])
            .style(elevated_style(mode))
            .into()
    } else if snap.status == PlaybackStatus::Buffering {
        container(text("Buffering…").size(12).color(t.warning))
            .padding([4, 10])
            .style(elevated_style(mode))
            .into()
    } else if let Some(banner) = skip_banner {
        container(text(banner).size(12).color(t.success))
            .padding([4, 10])
            .style(elevated_style(mode))
            .into()
    } else {
        Space::new().height(0).into()
    };

    // Seekbar with SponsorBlock segment overlays
    let seekbar = Canvas::new(SponsorSeekBar {
        position: snap.position_seconds,
        duration: snap.duration_seconds,
        buffered: snap.buffered_seconds,
        segments,
        sb_enabled,
        sb_prefs,
        mode,
    })
    .width(Length::Fill)
    .height(22.0);

    // Quality selector choices from real extracted formats
    let quality_choices: Vec<QualityChoice> = streams
        .map(|s| {
            s.video_quality_choices()
                .into_iter()
                .map(|f| QualityChoice {
                    label: f.display_label(),
                    key: format!("itag:{}:{}", f.itag.unwrap_or(0), f.url.len()),
                })
                .collect()
        })
        .unwrap_or_default();
    let cur_quality = selected_quality_key
        .and_then(|k| quality_choices.iter().find(|c| c.key == k).cloned())
        .or_else(|| quality_choices.first().cloned());

    // Audio format choices (independent audio streams)
    let audio_format_choices: Vec<QualityChoice> = streams
        .map(|s| {
            s.audio_choices()
                .into_iter()
                .map(|f| QualityChoice {
                    label: f.display_label(),
                    key: format!("aitag:{}:{}", f.itag.unwrap_or(0), f.url.len()),
                })
                .collect()
        })
        .unwrap_or_default();
    let cur_audio_fmt = selected_audio_key
        .and_then(|k| audio_format_choices.iter().find(|c| c.key == k).cloned())
        .or_else(|| audio_format_choices.first().cloned());

    // Subtitle tracks reported by libmpv
    let mut sub_choices = vec![TrackChoice {
        label: "Sub: Off".to_string(),
        id: None,
    }];
    let mut selected_sub = sub_choices[0].clone();
    for tr in snap.tracks.iter().filter(|tr| tr.track_type == TrackType::Sub) {
        let choice = TrackChoice {
            label: format!("Sub: {}", truncate_text(&tr.display_label(), 22)),
            id: Some(tr.id),
        };
        if tr.selected {
            selected_sub = choice.clone();
        }
        sub_choices.push(choice);
    }

    // Active mpv audio tracks (in case multiple tracks exist inside container or external)
    let mut mpv_audio_choices = Vec::new();
    let mut selected_mpv_audio: Option<TrackChoice> = None;
    for tr in snap.tracks.iter().filter(|tr| tr.track_type == TrackType::Audio) {
        let choice = TrackChoice {
            label: format!("Track: {}", truncate_text(&tr.display_label(), 18)),
            id: Some(tr.id),
        };
        if tr.selected {
            selected_mpv_audio = Some(choice.clone());
        }
        mpv_audio_choices.push(choice);
    }

    let speeds: Vec<SpeedChoice> = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0]
        .into_iter()
        .map(SpeedChoice)
        .collect();
    let cur_speed = SpeedChoice(snap.speed);

    let play_label = match snap.status {
        PlaybackStatus::Playing | PlaybackStatus::Loading => "Pause",
        _ => "Play",
    };

    let controls_top = row![
        button(text("Prev").size(12))
            .padding([7, 10])
            .style(outline_button_style(mode))
            .on_press(Message::PlayPrevInQueue),
        button(text(play_label).size(13))
            .padding([7, 16])
            .style(primary_button_style(mode))
            .on_press(Message::TogglePause),
        button(text("Next").size(12))
            .padding([7, 10])
            .style(outline_button_style(mode))
            .on_press(Message::PlayNextInQueue),
        button(text("-10s").size(12))
            .padding([7, 10])
            .style(outline_button_style(mode))
            .on_press(Message::SeekRelative(-10.0)),
        button(text("+10s").size(12))
            .padding([7, 10])
            .style(outline_button_style(mode))
            .on_press(Message::SeekRelative(10.0)),
        text(format!(
            "{} / {}",
            format_duration(snap.position_seconds),
            format_duration(snap.duration_seconds)
        ))
        .size(12)
        .color(t.text_primary),
        Space::new().width(Length::Fill),
        button(text(if snap.muted { "Unmute" } else { "Mute" }).size(12))
            .padding([6, 10])
            .style(outline_button_style(mode))
            .on_press(Message::ToggleMute),
        slider(0.0..=100.0, snap.volume, Message::VolumeChanged).width(95),
        text(format!("{:.0}%", snap.volume))
            .size(11)
            .color(t.text_secondary)
            .width(34),
        pick_list(speeds, Some(cur_speed), |s| Message::SpeedSelected(s.0))
            .text_size(12)
            .padding([5, 8]),
        button(text(if fullscreen { "Exit FS" } else { "Fullscreen" }).size(12))
            .padding([7, 12])
            .style(outline_button_style(mode))
            .on_press(Message::ToggleFullscreen),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut controls_bottom = row![].spacing(8).align_y(Alignment::Center);
    if !quality_choices.is_empty() {
        controls_bottom = controls_bottom.push(
            pick_list(quality_choices, cur_quality, |c| {
                Message::QualitySelected(c.key)
            })
            .text_size(11)
            .padding([5, 8]),
        );
    }
    if !audio_format_choices.is_empty() {
        controls_bottom = controls_bottom.push(
            pick_list(audio_format_choices, cur_audio_fmt, |c| {
                Message::AudioFormatSelected(c.key)
            })
            .text_size(11)
            .padding([5, 8]),
        );
    }
    if mpv_audio_choices.len() > 1 {
        controls_bottom = controls_bottom.push(
            pick_list(mpv_audio_choices, selected_mpv_audio, |c| {
                Message::AudioTrackSelected(c.id.unwrap_or(1))
            })
            .text_size(11)
            .padding([5, 8]),
        );
    }
    controls_bottom = controls_bottom.push(
        pick_list(sub_choices, Some(selected_sub), |c| {
            Message::SubtitleTrackSelected(c.id)
        })
        .text_size(11)
        .padding([5, 8]),
    );
    controls_bottom = controls_bottom.push(
        button(
            text(if hwdec_enabled {
                if !snap.hwdec_active.is_empty() && snap.hwdec_active != "no" {
                    format!("HW: {}", snap.hwdec_active)
                } else {
                    "HW: auto".to_string()
                }
            } else {
                "HW: off".to_string()
            })
            .size(11),
        )
        .padding([5, 10])
        .style(outline_button_style(mode))
        .on_press(Message::ToggleHwdec(!hwdec_enabled)),
    );

    if let Some(seg) = active_skip_prompt {
        controls_bottom = controls_bottom.push(
            button(text(format!("Skip {}", seg.category.label())).size(11))
                .padding([5, 12])
                .style(primary_button_style(mode))
                .on_press(Message::ManualSkipCurrent),
        );
    } else if !segments.is_empty() {
        controls_bottom = controls_bottom.push(
            button(text(format!("Next skip ({})", segments.len())).size(11))
                .padding([5, 10])
                .style(outline_button_style(mode))
                .on_press(Message::SkipNextSegment),
        );
    }

    controls_bottom = controls_bottom.push(
        button(text(if autoplay_next {
            "Autoplay: ON"
        } else {
            "Autoplay: OFF"
        })
        .size(11))
        .padding([5, 11])
        .style(toggle_button_style(mode, autoplay_next))
        .on_press(Message::ToggleAutoplayNext(!autoplay_next)),
    );

    controls_bottom = controls_bottom.push(
        button(text(format!("Queue ({queue_len})")).size(11))
            .padding([5, 10])
            .style(outline_button_style(mode))
            .on_press(Message::Navigate(crate::ui::messages::Route::Queue)),
    );

    controls_bottom = controls_bottom.push(
        button(text(loop_label).size(11))
            .padding([5, 11])
            .style(toggle_button_style(mode, loop_active))
            .on_press(Message::CycleLoopMode),
    );

    controls_bottom = controls_bottom.push(
        button(text(if audio_only_mode {
            "Audio only: ON"
        } else {
            "Audio only"
        })
        .size(11))
        .padding([5, 11])
        .style(toggle_button_style(mode, audio_only_mode))
        .on_press(Message::ToggleAudioOnlyMode),
    );

    controls_bottom = controls_bottom.push(
        button(text(if download_menu_open {
            "Close downloads"
        } else {
            "Download"
        })
        .size(11))
        .padding([5, 11])
        .style(toggle_button_style(mode, download_menu_open))
        .on_press(Message::ToggleDownloadMenu),
    );

    controls_bottom = controls_bottom.push(
        button(text(if submit_drawer_open {
            "Close SB submit"
        } else {
            "Submit segment"
        })
        .size(11))
        .padding([5, 10])
        .style(outline_button_style(mode))
        .on_press(Message::ToggleSubmitDrawer),
    );

    let download_drawer: Element<'a, Message> = if download_menu_open {
        container(
            column![
                text("Download media").size(14).color(t.text_primary),
                row![
                    button(text("Video + Audio").size(12))
                        .padding([7, 14])
                        .style(primary_button_style(mode))
                        .on_press(Message::StartDownload(DownloadMode::VideoAndAudio)),
                    button(text("Video only").size(12))
                        .padding([7, 14])
                        .style(outline_button_style(mode))
                        .on_press(Message::StartDownload(DownloadMode::VideoOnly)),
                    button(text("Audio only").size(12))
                        .padding([7, 14])
                        .style(outline_button_style(mode))
                        .on_press(Message::StartDownload(DownloadMode::AudioOnly)),
                ]
                .spacing(10),
                if let Some(ds) = download_status {
                    text(ds).size(12).color(t.accent)
                } else {
                    text("Video + Audio uses ffmpeg to mux adaptive MP4+M4A when installed; otherwise saves the best muxed stream or both part files.")
                        .size(11)
                        .color(t.text_secondary)
                },
            ]
            .spacing(8),
        )
        .padding(14)
        .width(Length::Fill)
        .style(card_style(mode))
        .into()
    } else {
        Space::new().height(0).into()
    };

    let controls_box = container(
        column![status_overlay, seekbar, controls_top, controls_bottom.wrap()].spacing(8),
    )
    .padding(12)
    .width(Length::Fill)
    .style(card_style(mode));

    if fullscreen {
        return column![video_surface, controls_box]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    // SponsorBlock segment submission drawer
    let submit_drawer: Element<'a, Message> = if submit_drawer_open {
        let mut cat_picker = Vec::new();
        for &c in SponsorCategory::ALL {
            cat_picker.push(c);
        }
        container(
            column![
                text("Submit SponsorBlock segment").size(14).color(t.text_primary),
                muted_text(
                    "Only submit segments you have personally verified. Times are in seconds.",
                    mode,
                    11.0
                ),
                row![
                    text_input("Start (s)", submit_start)
                        .on_input(Message::SubmitStartInput)
                        .padding(7)
                        .size(12)
                        .width(100),
                    button(text("Use current").size(11))
                        .padding([7, 10])
                        .style(outline_button_style(mode))
                        .on_press(Message::SubmitSetStartNow),
                    text_input("End (s)", submit_end)
                        .on_input(Message::SubmitEndInput)
                        .padding(7)
                        .size(12)
                        .width(100),
                    button(text("Use current").size(11))
                        .padding([7, 10])
                        .style(outline_button_style(mode))
                        .on_press(Message::SubmitSetEndNow),
                    pick_list(cat_picker, Some(submit_category), Message::SubmitCategorySelected)
                        .text_size(12)
                        .padding([6, 10]),
                    button(text("Submit").size(12))
                        .padding([7, 16])
                        .style(primary_button_style(mode))
                        .on_press(Message::SubmitSegment),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .wrap(),
                if let Some(st) = submit_status {
                    text(st).size(12).color(t.accent)
                } else {
                    text("").size(1)
                },
            ]
            .spacing(8),
        )
        .padding(14)
        .width(Length::Fill)
        .style(card_style(mode))
        .into()
    } else {
        Space::new().height(0).into()
    };

    // Metadata & description block
    let meta_panel: Element<'a, Message> = if let Some(v) = video {
        let title = details.map(|d| d.title.as_str()).unwrap_or(&v.title);
        let channel_name = details
            .map(|d| d.channel_name.as_str())
            .unwrap_or(&v.channel_name);
        let channel_id = details
            .and_then(|d| d.channel_id.clone())
            .or_else(|| v.channel_id.clone());
        let is_saved = saved_ids.contains(&v.id);
        let is_sub = channel_id
            .as_deref()
            .map(|id| subscribed_ids.contains(id))
            .unwrap_or(false);

        let meta_line = join_meta(&[
            details.and_then(|d| d.view_count_text.as_deref()).or(v.view_count_text.as_deref()),
            details.and_then(|d| d.published_text.as_deref()).or(v.published_text.as_deref()),
        ]);
        let res_info = if snap.video_width > 0 && snap.video_height > 0 {
            format!("{}x{}", snap.video_width, snap.video_height)
        } else {
            String::new()
        };

        let mut action_row = row![].spacing(10).align_y(Alignment::Center);
        if let Some(cid) = channel_id {
            let ch_summary = crate::models::ChannelSummary {
                id: cid.clone(),
                name: channel_name.to_string(),
                handle: None,
                avatar_url: details.and_then(|d| d.channel_avatar_url.clone()),
                subscriber_count_text: details.and_then(|d| d.subscriber_count_text.clone()),
                description_snippet: None,
                verified: false,
            };
            action_row = action_row
                .push(
                    button(text(channel_name).size(14).color(t.accent))
                        .padding(0)
                        .style(ghost_button_style(mode))
                        .on_press(Message::OpenChannel(cid)),
                )
                .push(
                    button(text(if is_sub { "Subscribed" } else { "Subscribe" }).size(12))
                        .padding([6, 14])
                        .style(toggle_button_style(mode, !is_sub))
                        .on_press(Message::ToggleSubscribe(ch_summary)),
                );
        } else {
            action_row = action_row.push(text(channel_name).size(14).color(t.text_primary));
        }

        action_row = action_row
            .push(Space::new().width(Length::Fill))
            .push(
                button(text(if is_liked { "Liked" } else { "Like" }).size(12))
                    .padding([6, 12])
                    .style(toggle_button_style(mode, is_liked))
                    .on_press(Message::ToggleLocalLike(v.id.clone())),
            )
            .push(
                button(text("Share").size(12))
                    .padding([6, 12])
                    .style(outline_button_style(mode))
                    .on_press(Message::CopyVideoLink(v.id.clone())),
            )
            .push(
                button(text("+ Queue").size(12))
                    .padding([6, 12])
                    .style(outline_button_style(mode))
                    .on_press(Message::AddToQueue(v.clone())),
            )
            .push(
                button(text(if is_saved { "Saved" } else { "Save" }).size(12))
                    .padding([6, 14])
                    .style(toggle_button_style(mode, is_saved))
                    .on_press(Message::ToggleSaveVideo(v.clone())),
            )
            .push(
                button(text("Stop").size(12))
                    .padding([6, 14])
                    .style(outline_button_style(mode))
                    .on_press(Message::StopPlayback),
            );

        let desc_text = details
            .map(|d| d.description.as_str())
            .unwrap_or("Loading video description…");
        let shown_desc = if description_expanded {
            desc_text.to_string()
        } else {
            truncate_text(desc_text, 260)
        };

        container(
            column![
                text(title).size(19).color(t.text_primary),
                row![
                    muted_text(meta_line, mode, 12.0),
                    Space::new().width(10),
                    muted_text(res_info, mode, 11.0),
                ],
                action_row,
                container(
                    column![
                        text(shown_desc).size(13).color(t.text_secondary),
                        if desc_text.chars().count() > 260 {
                            button(
                                text(if description_expanded {
                                    "Show less"
                                } else {
                                    "Show more"
                                })
                                .size(11)
                                .color(t.accent),
                            )
                            .padding([4, 0])
                            .style(ghost_button_style(mode))
                            .on_press(Message::ToggleDescriptionExpanded)
                        } else {
                            button(text("").size(1)).padding(0).style(ghost_button_style(mode))
                        },
                    ]
                    .spacing(4),
                )
                .padding(12)
                .width(Length::Fill)
                .style(elevated_style(mode)),
            ]
            .spacing(10),
        )
        .padding(16)
        .width(Length::Fill)
        .style(card_style(mode))
        .into()
    } else {
        container(
            column![
                text("Nothing playing").size(18).color(t.text_primary),
                muted_text(
                    "Search for a video or pick one from Home / History / Saved.",
                    mode,
                    13.0
                ),
            ]
            .spacing(4),
        )
        .padding(20)
        .width(Length::Fill)
        .style(card_style(mode))
        .into()
    };

    // Timestamps / Chapters card + Jump-to-timestamp input (Comments removed!)
    let timestamps_panel: Element<'a, Message> = if video.is_none() {
        Space::new().height(0).into()
    } else {
        let mut t_col = column![
            row![
                text(if chapters.is_empty() {
                    "Jump to timestamp".to_string()
                } else {
                    format!("Timestamps / Chapters ({})", chapters.len())
                })
                .size(14)
                .color(t.text_primary),
                Space::new().width(Length::Fill),
                text_input("MM:SS or HH:MM:SS", jump_input)
                    .on_input(Message::TimestampJumpChanged)
                    .on_submit(Message::SubmitTimestampJump)
                    .width(Length::Fixed(160.0))
                    .padding([5, 8])
                    .size(12),
                button(text("Go").size(12))
                    .padding([5, 12])
                    .style(primary_button_style(mode))
                    .on_press(Message::SubmitTimestampJump),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8);

        if !chapters.is_empty() {
            let mut ch_row = row![].spacing(8);
            for ch in chapters.iter().take(24) {
                ch_row = ch_row.push(
                    button(
                        text(format!(
                            "{}  {}",
                            format_duration(ch.start_seconds),
                            truncate_text(&ch.title, 28)
                        ))
                        .size(11),
                    )
                    .padding([5, 10])
                    .style(outline_button_style(mode))
                    .on_press(Message::SeekAbsolute(ch.start_seconds)),
                );
            }
            t_col = t_col.push(ch_row.wrap());
        }

        container(t_col)
            .padding(14)
            .width(Length::Fill)
            .style(card_style(mode))
            .into()
    };

    let main_col = scrollable(
        column![
            video_surface,
            controls_box,
            download_drawer,
            submit_drawer,
            meta_panel,
            timestamps_panel
        ]
        .spacing(12)
        .padding(16)
        .width(Length::Fill),
    )
    .height(Length::Fill)
    .width(Length::FillPortion(7));

    if !show_related && !sidebar_show_queue {
        return main_col.into();
    }

    let related_videos: &[VideoSummary] = details
        .map(|d| d.related_videos.as_slice())
        .unwrap_or(&[]);

    let mut rel_col = column![
        row![
            button(text(format!("Queue ({})", queue.len())).size(12))
                .padding([5, 10])
                .style(toggle_button_style(mode, sidebar_show_queue))
                .on_press(Message::TogglePlayerSidebarQueue(true)),
            button(text(format!("Related ({})", related_videos.len())).size(12))
                .padding([5, 10])
                .style(toggle_button_style(mode, !sidebar_show_queue))
                .on_press(Message::TogglePlayerSidebarQueue(false)),
        ]
        .spacing(6),
    ]
    .spacing(10);

    if sidebar_show_queue {
        if queue.is_empty() {
            rel_col = rel_col.push(
                container(muted_text(
                    "Queue is empty. Click +Q on any video to line it up next.",
                    mode,
                    12.0,
                ))
                .padding(14)
                .width(Length::Fill)
                .style(card_style(mode)),
            );
        } else {
            for (i, qv) in queue.iter().enumerate() {
                let is_now = queue_index == Some(i);
                let title_lbl = if is_now {
                    format!("> {}", truncate_text(&qv.title, 34))
                } else {
                    format!("{}. {}", i + 1, truncate_text(&qv.title, 34))
                };
                rel_col = rel_col.push(
                    container(
                        row![
                            button(
                                column![
                                    text(title_lbl)
                                        .size(12)
                                        .color(if is_now { t.accent } else { t.text_primary }),
                                    muted_text(truncate_text(&qv.channel_name, 22), mode, 11.0),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            )
                            .padding(0)
                            .width(Length::Fill)
                            .style(ghost_button_style(mode))
                            .on_press(Message::PlayQueueIndex(i)),
                            button(text("x").size(11))
                                .padding([4, 7])
                                .style(outline_button_style(mode))
                                .on_press(Message::RemoveFromQueue(i)),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding(8)
                    .width(Length::Fill)
                    .style(card_style(mode)),
                );
            }
        }
    } else if related_videos.is_empty() {
        rel_col = rel_col.push(
            container(muted_text(
                "Related videos will appear here when available.",
                mode,
                12.0,
            ))
            .padding(14)
            .width(Length::Fill)
            .style(card_style(mode)),
        );
    } else {
        for rv in related_videos.iter().take(20) {
            let thumb = rv
                .thumbnail_url
                .as_ref()
                .and_then(|u| thumbnails.get(u))
                .cloned();
            let dur = rv.formatted_duration();
            rel_col = rel_col.push(
                container(
                    row![
                        button(
                            row![
                                thumbnail_box(thumb, &dur, 112.0, 63.0, mode),
                                column![
                                    text(truncate_text(&rv.title, 40))
                                        .size(12)
                                        .color(t.text_primary),
                                    muted_text(truncate_text(&rv.channel_name, 22), mode, 11.0),
                                    muted_text(
                                        rv.view_count_text.as_deref().unwrap_or(""),
                                        mode,
                                        10.0
                                    ),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        )
                        .padding(0)
                        .width(Length::Fill)
                        .style(ghost_button_style(mode))
                        .on_press(Message::OpenVideo(rv.clone())),
                        button(text("+Q").size(11))
                            .padding([6, 8])
                            .style(outline_button_style(mode))
                            .on_press(Message::AddToQueue(rv.clone())),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding(8)
                .width(Length::Fill)
                .style(card_style(mode)),
            );
        }
    }

    let sidebar = scrollable(rel_col.padding(16))
        .height(Length::Fill)
        .width(Length::FillPortion(3));

    row![main_col, sidebar]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
