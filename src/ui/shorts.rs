use crate::models::{GestureConfig, ThemeMode, VideoSummary};
use crate::player::{FrameBuffer, PlaybackStatus, PlayerSnapshot};
use crate::ui::messages::Message;
use crate::ui::player::VideoShader;
use crate::ui::{
    card_style, muted_text, outline_button_style, primary_button_style, toggle_button_style,
    truncate_text, PaletteTokens,
};
use iced::widget::shader::Shader;
use iced::widget::{button, column, container, row, text, Space};
use iced::{Alignment, Color, Element, Length};
use std::collections::HashSet;

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    mode: ThemeMode,
    shorts: &'a [VideoSummary],
    current_index: usize,
    is_loading: bool,
    error: Option<&'a str>,
    snap: &'a PlayerSnapshot,
    frames: FrameBuffer,
    frame_revision: u64,
    audio_only_mode: bool,
    gestures: &'a GestureConfig,
    saved_ids: &'a HashSet<String>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    if is_loading && shorts.is_empty() {
        return container(
            column![
                text("Loading Shorts…").size(18).color(t.text_primary),
                muted_text("Fetching short-form vertical videos via InnerTube.", mode, 13.0),
            ]
            .spacing(6),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    if let Some(err) = error {
        if shorts.is_empty() {
            return container(
                column![
                    text("Could not load Shorts").size(18).color(t.danger),
                    muted_text(err, mode, 13.0),
                    button(text("Retry").size(13))
                        .padding([8, 18])
                        .style(primary_button_style(mode))
                        .on_press(Message::LoadShorts),
                ]
                .spacing(10),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into();
        }
    }

    let Some(cur) = shorts.get(current_index) else {
        return container(
            column![
                text("No Shorts loaded yet").size(18).color(t.text_primary),
                button(text("Load Shorts").size(13))
                    .padding([9, 20])
                    .style(primary_button_style(mode))
                    .on_press(Message::LoadShorts),
            ]
            .spacing(10),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    };

    let is_saved = saved_ids.contains(&cur.id);
    let stage: Element<'a, Message> = if audio_only_mode {
        container(
            column![
                text("AUDIO-ONLY SHORT").size(12).color(t.accent),
                text(truncate_text(&cur.title, 60))
                    .size(16)
                    .color(t.text_primary),
                muted_text(&cur.channel_name, mode, 12.0),
                muted_text("Video bytes are not fetched.", mode, 11.0),
            ]
            .spacing(8)
            .align_x(Alignment::Center)
            .padding(20),
        )
        .width(340.0)
        .height(600.0)
        .center_x(340.0)
        .center_y(600.0)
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
        .width(340.0)
        .height(600.0)
        .style(move |_| container::Style {
            background: Some(Color::BLACK.into()),
            border: iced::Border {
                color: t.border,
                width: 1.5,
                radius: iced::border::Radius::from(14.0),
            },
            ..Default::default()
        })
        .into()
    };

    let play_label = match snap.status {
        PlaybackStatus::Playing | PlaybackStatus::Loading => "Pause",
        _ => "Play",
    };

    let actions = column![
        text(format!("Short {} / {}", current_index + 1, shorts.len()))
            .size(12)
            .color(t.accent),
        text(truncate_text(&cur.title, 90))
            .size(16)
            .color(t.text_primary),
        muted_text(&cur.channel_name, mode, 13.0),
        muted_text(
            cur.view_count_text.as_deref().unwrap_or(""),
            mode,
            12.0
        ),
        Space::new().height(8),
        row![
            button(text("▲ Prev").size(12))
                .padding([8, 14])
                .style(outline_button_style(mode))
                .on_press(Message::ShortPrev),
            button(text("▼ Next").size(12))
                .padding([8, 14])
                .style(primary_button_style(mode))
                .on_press(Message::ShortNext),
        ]
        .spacing(8),
        row![
            button(text(play_label).size(12))
                .padding([7, 14])
                .style(outline_button_style(mode))
                .on_press(Message::TogglePause),
            button(text(if is_saved { "Saved" } else { "Save" }).size(12))
                .padding([7, 14])
                .style(toggle_button_style(mode, is_saved))
                .on_press(Message::ToggleSaveVideo(cur.clone())),
        ]
        .spacing(8),
        row![
            button(text("+ Queue").size(12))
                .padding([7, 14])
                .style(outline_button_style(mode))
                .on_press(Message::AddToQueue(cur.clone())),
            button(text("Share").size(12))
                .padding([7, 14])
                .style(outline_button_style(mode))
                .on_press(Message::CopyVideoLink(cur.id.clone())),
        ]
        .spacing(8),
        row![
            button(text("Full player").size(12))
                .padding([7, 14])
                .style(outline_button_style(mode))
                .on_press(Message::OpenVideo(cur.clone())),
            button(text("Refresh").size(12))
                .padding([7, 14])
                .style(outline_button_style(mode))
                .on_press(Message::LoadShorts),
        ]
        .spacing(8),
        if snap.status == PlaybackStatus::Buffering {
            text("Buffering…").size(12).color(t.warning)
        } else {
            text("Tip: Use ↑ / ↓ arrow keys to switch Shorts.").size(11).color(t.text_muted)
        },
    ]
    .spacing(10)
    .width(290.0)
    .padding(16);

    container(
        row![stage, container(actions).style(card_style(mode))]
            .spacing(22)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .padding(20)
    .into()
}
