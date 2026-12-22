use crate::config::DISCOVERY_TOPICS;
use crate::models::{
    format_duration, SavedVideo, SubscriptionEntry, ThemeMode, VideoSummary, WatchHistoryEntry,
};
use crate::ui::messages::{Message, Route};
use crate::ui::{
    card_style, muted_text, outline_button_style, primary_button_style, progress_thumbnail_box,
    toggle_button_style, truncate_text, PaletteTokens,
};
use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{Alignment, Element, Length};
use std::collections::HashMap;

pub fn view<'a>(
    mode: ThemeMode,
    history: &'a [WatchHistoryEntry],
    saved: &'a [SavedVideo],
    subscriptions: &'a [SubscriptionEntry],
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let header = column![
        text("Welcome back").size(26).color(t.text_primary),
        muted_text(
            "Local-first workspace without algorithmic feeds or account tracking.",
            mode,
            13.0,
        ),
    ]
    .spacing(4);

    // Mockup-faithful discovery topic pills ("All" active in terracotta)
    let mut topic_row = row![
        button(text("All").size(12))
            .padding([7, 15])
            .style(toggle_button_style(mode, true))
            .on_press(Message::Navigate(Route::Home)),
    ]
    .spacing(8);
    for topic in DISCOVERY_TOPICS {
        topic_row = topic_row.push(
            button(text(*topic).size(12))
                .padding([7, 14])
                .style(outline_button_style(mode))
                .on_press(Message::SearchSubmitted((*topic).to_string())),
        );
    }

    // Subscriptions strip
    let subs_section: Element<'a, Message> = if subscriptions.is_empty() {
        container(
            row![
                text("No subscriptions yet — Search for channels and subscribe locally. Subscriptions stay strictly in SQLite.")
                    .size(13)
                    .color(t.text_secondary)
                    .width(Length::Fill),
                button(text("Search channels").size(12))
                    .padding([8, 16])
                    .style(primary_button_style(mode))
                    .on_press(Message::Navigate(Route::Search)),
            ]
            .align_y(Alignment::Center)
            .spacing(12),
        )
        .padding([12, 16])
        .width(Length::Fill)
        .style(card_style(mode))
        .into()
    } else {
        let mut strip = row![].spacing(10);
        for sub in subscriptions.iter().take(12) {
            strip = strip.push(
                button(
                    column![
                        text(truncate_text(&sub.channel_name, 20))
                            .size(13)
                            .color(t.text_primary),
                        muted_text(
                            sub.subscriber_count_text
                                .as_deref()
                                .unwrap_or("Local sub"),
                            mode,
                            11.0
                        ),
                    ]
                    .spacing(2),
                )
                .padding([9, 14])
                .style(outline_button_style(mode))
                .on_press(Message::OpenChannel(sub.channel_id.clone())),
            );
        }
        column![
            row![
                text("Subscriptions").size(17).color(t.text_primary),
                Space::new().width(Length::Fill),
                button(text("Manage").size(12))
                    .style(outline_button_style(mode))
                    .padding([4, 10])
                    .on_press(Message::Navigate(Route::Subscriptions)),
            ]
            .align_y(Alignment::Center),
            strip.wrap(),
        ]
        .spacing(10)
        .into()
    };

    // Continue watching with terracotta resume progress bar + inline "+Q" button
    let history_section: Element<'a, Message> = if history.is_empty() {
        container(
            column![
                text("Your watch history is empty")
                    .size(15)
                    .color(t.text_primary),
                muted_text(
                    "Videos you play will appear here with saved playback progress.",
                    mode,
                    12.0
                ),
            ]
            .spacing(4),
        )
        .padding(18)
        .width(Length::Fill)
        .style(card_style(mode))
        .into()
    } else {
        let mut grid = row![].spacing(14);
        for entry in history.iter().take(8) {
            let thumb = entry
                .thumbnail_url
                .as_ref()
                .and_then(|u| thumbnails.get(u))
                .cloned();
            let dur = entry
                .duration_seconds
                .map(|d| format_duration(d as f64))
                .unwrap_or_default();
            let prog_frac = match entry.duration_seconds {
                Some(d) if d > 0 && entry.position_seconds > 3.0 => {
                    Some((entry.position_seconds / d as f64) as f32)
                }
                _ => None,
            };
            let summary = VideoSummary {
                id: entry.video_id.clone(),
                title: entry.title.clone(),
                channel_id: entry.channel_id.clone(),
                channel_name: entry.channel_name.clone(),
                channel_avatar_url: None,
                thumbnail_url: entry.thumbnail_url.clone(),
                duration_seconds: entry.duration_seconds,
                duration_text: Some(dur.clone()),
                view_count_text: None,
                published_text: None,
                is_live: false,
                description_snippet: None,
            };
            let meta_hint = if entry.position_seconds > 5.0 {
                format!(
                    "{} · Resume {}",
                    truncate_text(&entry.channel_name, 18),
                    format_duration(entry.position_seconds)
                )
            } else {
                truncate_text(&entry.channel_name, 26)
            };

            let card = container(
                column![
                    button(progress_thumbnail_box(
                        thumb, &dur, prog_frac, 240.0, 135.0, mode
                    ))
                    .padding(0)
                    .style(crate::ui::ghost_button_style(mode))
                    .on_press(Message::OpenVideo(summary.clone())),
                    row![
                        column![
                            button(
                                text(truncate_text(&entry.title, 40))
                                    .size(13)
                                    .color(t.text_primary)
                            )
                            .padding(0)
                            .style(crate::ui::ghost_button_style(mode))
                            .on_press(Message::OpenVideo(summary.clone())),
                            muted_text(meta_hint, mode, 11.0),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        button(text("+Q").size(11))
                            .padding([4, 8])
                            .style(outline_button_style(mode))
                            .on_press(Message::AddToQueue(summary)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Start),
                ]
                .spacing(8)
                .width(240.0),
            )
            .padding(10)
            .style(card_style(mode));
            grid = grid.push(card);
        }

        column![
            row![
                text("Continue watching").size(17).color(t.text_primary),
                Space::new().width(Length::Fill),
                button(text("View all").size(12))
                    .style(outline_button_style(mode))
                    .padding([5, 12])
                    .on_press(Message::Navigate(Route::History)),
            ]
            .align_y(Alignment::Center),
            grid.wrap(),
        ]
        .spacing(12)
        .into()
    };

    // Saved for later
    let saved_section: Element<'a, Message> = if saved.is_empty() {
        Space::new().height(0).into()
    } else {
        let mut grid = row![].spacing(14);
        for item in saved.iter().take(4) {
            let thumb = item
                .thumbnail_url
                .as_ref()
                .and_then(|u| thumbnails.get(u))
                .cloned();
            let dur = item
                .duration_seconds
                .map(|d| format_duration(d as f64))
                .unwrap_or_default();
            let summary = VideoSummary {
                id: item.video_id.clone(),
                title: item.title.clone(),
                channel_id: item.channel_id.clone(),
                channel_name: item.channel_name.clone(),
                channel_avatar_url: None,
                thumbnail_url: item.thumbnail_url.clone(),
                duration_seconds: item.duration_seconds,
                duration_text: Some(dur.clone()),
                view_count_text: None,
                published_text: None,
                is_live: false,
                description_snippet: None,
            };
            grid = grid.push(
                container(
                    column![
                        button(progress_thumbnail_box(
                            thumb, &dur, None, 240.0, 135.0, mode
                        ))
                        .padding(0)
                        .style(crate::ui::ghost_button_style(mode))
                        .on_press(Message::OpenVideo(summary.clone())),
                        row![
                            column![
                                button(
                                    text(truncate_text(&item.title, 40))
                                        .size(13)
                                        .color(t.text_primary)
                                )
                                .padding(0)
                                .style(crate::ui::ghost_button_style(mode))
                                .on_press(Message::OpenVideo(summary.clone())),
                                muted_text(truncate_text(&item.channel_name, 24), mode, 11.0),
                            ]
                            .spacing(3)
                            .width(Length::Fill),
                            button(text("+Q").size(11))
                                .padding([4, 8])
                                .style(outline_button_style(mode))
                                .on_press(Message::AddToQueue(summary)),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Start),
                    ]
                    .spacing(8)
                    .width(240.0),
                )
                .padding(10)
                .style(card_style(mode)),
            );
        }

        column![
            row![
                text("Saved for later").size(17).color(t.text_primary),
                Space::new().width(Length::Fill),
                button(text("View all").size(12))
                    .style(outline_button_style(mode))
                    .padding([5, 12])
                    .on_press(Message::Navigate(Route::Saved)),
            ]
            .align_y(Alignment::Center),
            grid.wrap(),
        ]
        .spacing(12)
        .into()
    };

    let content = column![header, topic_row.wrap(), subs_section, history_section, saved_section]
        .spacing(18)
        .padding(24)
        .width(Length::Fill);

    scrollable(content).height(Length::Fill).into()
}
