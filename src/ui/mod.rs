pub mod channel;
pub mod home;
pub mod icons;
pub mod messages;
pub mod player;
pub mod search;
pub mod settings;
pub mod shorts;

use crate::models::ThemeMode;
use iced::border::Radius;
use iced::widget::{button, container, text, Container, Text};
use iced::{Border, Color, Element, Theme};

/// Warm retro Watchkitty palette inspired by the Kitty icon and design mockups:
/// - Terracotta frame / active pill: #AB503E
/// - Mint-sage brand highlight: #7CBBB3 / #64AC94
/// - Dark espresso-charcoal background: #131210 / #1A1815 / #231F1B
/// - Vintage parchment cream light background: #F4EEE2 / #FAF5EA / #ECE3D2
#[derive(Debug, Clone, Copy)]
pub struct PaletteTokens {
    pub bg: Color,
    pub surface: Color,
    pub surface_elevated: Color,
    pub surface_hover: Color,
    pub border: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_text: Color,
    pub frame: Color,
    pub frame_hover: Color,
    pub frame_text: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
}

impl PaletteTokens {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg: Color::from_rgb(0.075, 0.071, 0.063),               // #131210 warm espresso-black
                surface: Color::from_rgb(0.102, 0.094, 0.082),          // #1A1815 sidebar & cards
                surface_elevated: Color::from_rgb(0.137, 0.122, 0.106), // #231F1B elevated card
                surface_hover: Color::from_rgb(0.180, 0.161, 0.141),    // #2E2924
                border: Color::from_rgb(0.361, 0.212, 0.173),           // #5C362C subtle terracotta border
                text_primary: Color::from_rgb(0.941, 0.910, 0.855),     // #F0E8DA warm cream
                text_secondary: Color::from_rgb(0.722, 0.675, 0.600),   // #B8AC99 cream dot
                text_muted: Color::from_rgb(0.553, 0.525, 0.486),       // #8D867C
                accent: Color::from_rgb(0.486, 0.733, 0.702),           // #7CBBB3 mint-sage
                accent_hover: Color::from_rgb(0.392, 0.675, 0.580),     // #64AC94
                accent_text: Color::from_rgb(0.075, 0.071, 0.063),
                frame: Color::from_rgb(0.671, 0.314, 0.243),            // #AB503E terracotta
                frame_hover: Color::from_rgb(0.745, 0.365, 0.286),      // #BE5D49
                frame_text: Color::from_rgb(0.969, 0.945, 0.898),       // #FAF5EA
                danger: Color::from_rgb(0.824, 0.314, 0.247),           // #D2503F
                success: Color::from_rgb(0.392, 0.675, 0.580),          // #64AC94
                warning: Color::from_rgb(0.851, 0.627, 0.357),          // #D9A05B
            },
            ThemeMode::Light => Self {
                bg: Color::from_rgb(0.957, 0.933, 0.886),               // #F4EEE2 vintage paper
                surface: Color::from_rgb(0.980, 0.961, 0.918),          // #FAF5EA warm cream card
                surface_elevated: Color::from_rgb(0.925, 0.890, 0.824), // #ECE3D2 elevated cream
                surface_hover: Color::from_rgb(0.882, 0.835, 0.745),    // #E1D5BE
                border: Color::from_rgb(0.718, 0.447, 0.369),           // #B7725E soft terracotta
                text_primary: Color::from_rgb(0.149, 0.102, 0.078),     // #261A14 espresso ink
                text_secondary: Color::from_rgb(0.353, 0.267, 0.216),   // #5A4437 warm sepia
                text_muted: Color::from_rgb(0.494, 0.412, 0.353),       // #7E695A
                accent: Color::from_rgb(0.247, 0.522, 0.455),           // #3F8574 deep mint
                accent_hover: Color::from_rgb(0.200, 0.435, 0.376),
                accent_text: Color::from_rgb(0.980, 0.961, 0.918),
                frame: Color::from_rgb(0.671, 0.314, 0.243),            // #AB503E terracotta
                frame_hover: Color::from_rgb(0.569, 0.243, 0.180),      // #913E2E
                frame_text: Color::from_rgb(0.980, 0.961, 0.918),
                danger: Color::from_rgb(0.690, 0.200, 0.149),
                success: Color::from_rgb(0.231, 0.478, 0.412),
                warning: Color::from_rgb(0.722, 0.471, 0.165),
            },
        }
    }
}

pub fn iced_theme(mode: ThemeMode) -> Theme {
    let t = PaletteTokens::for_mode(mode);
    let palette = iced::theme::Palette {
        background: t.bg,
        text: t.text_primary,
        primary: t.frame,
        success: t.success,
        warning: t.warning,
        danger: t.danger,
    };
    let name = match mode {
        ThemeMode::Dark => "Watchkitty Retro Dark",
        ThemeMode::Light => "Watchkitty Retro Light",
    };
    Theme::custom(name.to_string(), palette)
}

pub fn card_style(mode: ThemeMode) -> impl Fn(&Theme) -> container::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme| container::Style {
        background: Some(t.surface.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: Radius::from(12.0),
        },
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

pub fn elevated_style(mode: ThemeMode) -> impl Fn(&Theme) -> container::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme| container::Style {
        background: Some(t.surface_elevated.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: Radius::from(10.0),
        },
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

pub fn sidebar_style(mode: ThemeMode) -> impl Fn(&Theme) -> container::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme| container::Style {
        background: Some(t.surface.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: Radius::from(0.0),
        },
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

pub fn primary_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => t.frame_hover,
            button::Status::Disabled => t.surface_elevated,
            button::Status::Active => t.frame,
        };
        let tc = match status {
            button::Status::Disabled => t.text_muted,
            _ => t.frame_text,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: tc,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn ghost_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered => Some(t.surface_hover.into()),
            button::Status::Pressed => Some(t.surface_elevated.into()),
            _ => Some(Color::TRANSPARENT.into()),
        };
        button::Style {
            background: bg,
            text_color: match status {
                button::Status::Disabled => t.text_muted,
                _ => t.text_primary,
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

/// Mockup-faithful nav button: solid terracotta fill (`#AB503E`) when active!
pub fn nav_button_style(
    mode: ThemeMode,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = if active {
            if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                t.frame_hover
            } else {
                t.frame
            }
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            t.surface_hover
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if active { t.frame_text } else { t.text_primary },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: Radius::from(10.0),
            },
            ..Default::default()
        }
    }
}

pub fn toggle_button_style(
    mode: ThemeMode,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        if active {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => t.frame_hover,
                button::Status::Disabled => t.surface_elevated,
                button::Status::Active => t.frame,
            };
            let tc = match status {
                button::Status::Disabled => t.text_muted,
                _ => t.frame_text,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: tc,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: Radius::from(8.0),
                },
                ..Default::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered | button::Status::Pressed => t.surface_hover,
                _ => t.surface,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: match status {
                    button::Status::Disabled => t.text_muted,
                    _ => t.text_primary,
                },
                border: Border {
                    color: t.border,
                    width: 1.0,
                    radius: Radius::from(8.0),
                },
                ..Default::default()
            }
        }
    }
}

pub fn danger_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => t.danger,
            _ => t.surface_elevated,
        };
        let tc = match status {
            button::Status::Hovered | button::Status::Pressed => Color::WHITE,
            _ => t.danger,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: tc,
            border: Border {
                color: t.danger,
                width: 1.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn outline_button_style(mode: ThemeMode) -> impl Fn(&Theme, button::Status) -> button::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => t.surface_hover,
            _ => t.surface,
        };
        button::Style {
            background: Some(bg.into()),
            text_color: match status {
                button::Status::Disabled => t.text_muted,
                _ => t.text_primary,
            },
            border: Border {
                color: t.border,
                width: 1.0,
                radius: Radius::from(8.0),
            },
            ..Default::default()
        }
    }
}

pub fn pill_style(mode: ThemeMode) -> impl Fn(&Theme) -> container::Style {
    let t = PaletteTokens::for_mode(mode);
    move |_theme| container::Style {
        background: Some(t.surface_elevated.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: Radius::from(999.0),
        },
        text_color: Some(t.text_secondary),
        ..Default::default()
    }
}

pub fn badge<'a, M: 'a>(label: String, mode: ThemeMode) -> Container<'a, M> {
    let t = PaletteTokens::for_mode(mode);
    container(text(label).size(11).color(t.text_primary))
        .padding([2, 7])
        .style(move |_| container::Style {
            background: Some(Color::from_rgba(0.05, 0.04, 0.03, 0.80).into()),
            border: Border {
                radius: Radius::from(5.0),
                ..Default::default()
            },
            text_color: Some(Color::WHITE),
            ..Default::default()
        })
}

pub fn muted_text<'a>(content: impl Into<String>, mode: ThemeMode, size: f32) -> Text<'a> {
    let t = PaletteTokens::for_mode(mode);
    text(content.into()).size(size).color(t.text_secondary)
}

pub fn truncate_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn thumbnail_box<'a, M: 'a>(
    handle: Option<iced::widget::image::Handle>,
    duration: &str,
    width: f32,
    height: f32,
    mode: ThemeMode,
) -> Element<'a, M> {
    progress_thumbnail_box(handle, duration, None, width, height, mode)
}

/// Thumbnail with optional resume progress bar (0.0..=1.0) along bottom edge.
pub fn progress_thumbnail_box<'a, M: 'a>(
    handle: Option<iced::widget::image::Handle>,
    duration: &str,
    progress_fraction: Option<f32>,
    width: f32,
    height: f32,
    mode: ThemeMode,
) -> Element<'a, M> {
    let t = PaletteTokens::for_mode(mode);
    let media: Element<'a, M> = if let Some(h) = handle {
        iced::widget::image(h)
            .width(width)
            .height(height)
            .content_fit(iced::ContentFit::Cover)
            .into()
    } else {
        container(text("VIDEO").size(11).color(t.text_muted))
            .width(width)
            .height(height)
            .center_x(width)
            .center_y(height)
            .style(move |_| container::Style {
                background: Some(t.surface_elevated.into()),
                border: Border {
                    radius: Radius::from(8.0),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    };

    let mut stack = iced::widget::stack![media];

    if !duration.is_empty() {
        let overlay = container(badge(duration.to_string(), mode))
            .width(width)
            .height(height)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(if progress_fraction.is_some() {
                iced::Padding {
                    top: 6.0,
                    right: 6.0,
                    bottom: 9.0,
                    left: 6.0,
                }
            } else {
                iced::Padding::from(6.0)
            });
        stack = stack.push(overlay);
    }

    if let Some(frac) = progress_fraction {
        let f = frac.clamp(0.03, 1.0);
        let track = container(iced::widget::Space::new().width(width).height(3.0)).style(|_| {
            container::Style {
                background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.55).into()),
                ..Default::default()
            }
        });
        let fill = container(iced::widget::Space::new().width(width * f).height(3.0)).style(
            move |_| container::Style {
                background: Some(t.frame.into()),
                ..Default::default()
            },
        );
        let bar_layer = container(iced::widget::stack![track, fill])
            .width(width)
            .height(height)
            .align_y(iced::alignment::Vertical::Bottom);
        stack = stack.push(bar_layer);
    }

    stack.into()
}
