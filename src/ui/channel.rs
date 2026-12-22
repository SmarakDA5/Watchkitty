use crate::models::{
    format_duration, ChannelDetails, ChannelSummary, DownloadEntry, PlaylistDetails, SavedVideo,
    SubscriptionEntry, ThemeMode, VideoSummary, WatchHistoryEntry,
};
use crate::ui::messages::{ChannelTab, Message};
use crate::ui::{
    card_style, danger_button_style, ghost_button_style, muted_text, outline_button_style,
    primary_button_style, thumbnail_box, toggle_button_style, truncate_text, PaletteTokens,
};
use crate::youtube::metadata::join_meta;
use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{Alignment, Element, Length};
use std::collections::{HashMap, HashSet};

pub fn view_channel<'a>(
    mode: ThemeMode,
    channel: Option<&'a ChannelDetails>,
    loading: bool,
    error: Option<&'a str>,
    tab: ChannelTab,
    subscribed_ids: &'a HashSet<String>,
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    if loading {
        return container(text("Loading channelÃ¢â‚¬Â¦").size(14).color(t.text_secondary))
            .padding(24)
            .into();
    }
    if let Some(err) = error {
        return container(text(err).size(14).color(t.danger))
            .padding(24)
            .into();
    }
    let Some(ch) = channel else {
        return container(muted_text("Select a channel to view.", mode, 14.0))
            .padding(24)
            .into();
    };

    let is_sub = subscribed_ids.contains(&ch.id);
    let summary = ChannelSummary {
        id: ch.id.clone(),
        name: ch.name.clone(),
        handle: ch.handle.clone(),
        avatar_url: ch.avatar_url.clone(),
        subscriber_count_text: ch.subscriber_count_text.clone(),
        description_snippet: None,
        verified: false,
    };

    let header = container(
        row![
            column![
                text(&ch.name).size(24).color(t.text_primary),
                muted_text(
                    join_meta(&[
                        ch.handle.as_deref(),
                        ch.subscriber_count_text.as_deref(),
                        ch.video_count_text.as_deref(),
                    ]),
                    mode,
                    13.0,
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
            button(text(if is_sub { "Subscribed" } else { "Subscribe" }).size(13))
                .padding([9, 18])
                .style(toggle_button_style(mode, !is_sub))
                .on_press(Message::ToggleSubscribe(summary)),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .padding(20)
    .width(Length::Fill)
    .style(card_style(mode));

    let tabs = row![
        tab_btn("Videos", ChannelTab::Videos, tab, mode),
        tab_btn("Playlists", ChannelTab::Playlists, tab, mode),
        tab_btn("About", ChannelTab::About, tab, mode),
    ]
    .spacing(8);

    let body: Element<'a, Message> = match tab {
        ChannelTab::Videos => {
            if ch.videos.is_empty() {
                container(muted_text("No videos returned for this channel.", mode, 13.0))
                    .padding(16)
                    .style(card_style(mode))
                    .into()
            } else {
                let mut grid = row![].spacing(14);
                for v in &ch.videos {
                    let thumb = v
                        .thumbnail_url
                        .as_ref()
                        .and_then(|u| thumbnails.get(u))
                        .cloned();
                    let dur = v.formatted_duration();
                    grid = grid.push(
                        button(
                            column![
                                thumbnail_box(thumb, &dur, 240.0, 135.0, mode),
                                text(truncate_text(&v.title, 48))
                                    .size(13)
                                    .color(t.text_primary),
                                muted_text(
                                    join_meta(&[
                                        v.view_count_text.as_deref(),
                                        v.published_text.as_deref(),
                                    ]),
                                    mode,
                                    11.0,
                                ),
                            ]
                            .spacing(5)
                            .width(240.0),
                        )
                        .padding(10)
                        .style(outline_button_style(mode))
                        .on_press(Message::OpenVideo(v.clone())),
                    );
                }
                grid.wrap().into()
            }
        }
        ChannelTab::Playlists => {
            if ch.playlists.is_empty() {
                container(muted_text("No playlists returned for this channel.", mode, 13.0))
                    .padding(16)
                    .style(card_style(mode))
                    .into()
            } else {
                let mut col = column![].spacing(10);
                for pl in &ch.playlists {
                    col = col.push(
                        container(
                            row![
                                column![
                                    text(&pl.title).size(14).color(t.text_primary),
                                    muted_text(
                                        pl.video_count_text.as_deref().unwrap_or("Playlist"),
                                        mode,
                                        12.0
                                    ),
                                ]
                                .width(Length::Fill),
                                button(text("Open").size(12))
                                    .padding([6, 14])
                                    .style(outline_button_style(mode))
                                    .on_press(Message::OpenPlaylist(pl.id.clone())),
                            ]
                            .align_y(Alignment::Center),
                        )
                        .padding(14)
                        .style(card_style(mode)),
                    );
                }
                col.into()
            }
        }
        ChannelTab::About => container(
            column![
                text("Description").size(15).color(t.text_primary),
                text(if ch.description.trim().is_empty() {
                    "No channel description provided."
                } else {
                    ch.description.as_str()
                })
                .size(13)
                .color(t.text_secondary),
            ]
            .spacing(8),
        )
        .padding(16)
        .width(Length::Fill)
        .style(card_style(mode))
        .into(),
    };

    scrollable(column![header, tabs, body].spacing(18).padding(24))
        .height(Length::Fill)
        .into()
}

pub fn view_playlist<'a>(
    mode: ThemeMode,
    playlist: Option<&'a PlaylistDetails>,
    loading: bool,
    error: Option<&'a str>,
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    if loading {
        return container(text("Loading playlistÃ¢â‚¬Â¦").size(14).color(t.text_secondary))
            .padding(24)
            .into();
    }
    if let Some(err) = error {
        return container(text(err).size(14).color(t.danger))
            .padding(24)
            .into();
    }
    let Some(pl) = playlist else {
        return container(muted_text("Select a playlist to view.", mode, 14.0))
            .padding(24)
            .into();
    };

    let header = container(
        row![
            column![
                text(&pl.title).size(22).color(t.text_primary),
                muted_text(
                    join_meta(&[
                        pl.channel_name.as_deref(),
                        pl.video_count_text.as_deref(),
                    ]),
                    mode,
                    13.0,
                ),
                if !pl.description.trim().is_empty() {
                    muted_text(truncate_text(&pl.description, 180), mode, 12.0)
                } else {
                    muted_text("", mode, 1.0)
                },
            ]
            .spacing(5)
            .width(Length::Fill),
            if !pl.videos.is_empty() {
                button(text("Play first").size(13))
                    .padding([9, 18])
                    .style(primary_button_style(mode))
                    .on_press(Message::PlayPlaylistFrom(0))
            } else {
                button(text("Empty").size(13)).padding([9, 18])
            },
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(20)
    .width(Length::Fill)
    .style(card_style(mode));

    let mut list = column![].spacing(10);
    for (idx, v) in pl.videos.iter().enumerate() {
        let thumb = v
            .thumbnail_url
            .as_ref()
            .and_then(|u| thumbnails.get(u))
            .cloned();
        let dur = v.formatted_duration();
        list = list.push(
            container(
                row![
                    text(format!("{:>2}", idx + 1))
                        .size(13)
                        .color(t.text_muted)
                        .width(28),
                    button(thumbnail_box(thumb, &dur, 160.0, 90.0, mode))
                        .padding(0)
                        .style(ghost_button_style(mode))
                        .on_press(Message::PlayPlaylistFrom(idx)),
                    column![
                        button(
                            text(truncate_text(&v.title, 78))
                                .size(14)
                                .color(t.text_primary)
                        )
                        .padding(0)
                        .style(ghost_button_style(mode))
                        .on_press(Message::PlayPlaylistFrom(idx)),
                        muted_text(&v.channel_name, mode, 12.0),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(10)
            .width(Length::Fill)
            .style(card_style(mode)),
        );
    }

    scrollable(column![header, list].spacing(16).padding(24))
        .height(Length::Fill)
        .into()
}

pub fn view_history<'a>(
    mode: ThemeMode,
    history: &'a [WatchHistoryEntry],
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let header = row![
        column![
            text("Watch history").size(24).color(t.text_primary),
            muted_text("Stored exclusively in your local SQLite database.", mode, 13.0),
        ]
        .spacing(4)
        .width(Length::Fill),
        if !history.is_empty() {
            button(text("Clear all").size(12))
                .padding([7, 14])
                .style(danger_button_style(mode))
                .on_press(Message::ClearHistory)
        } else {
            button(text("Clear all").size(12))
                .padding([7, 14])
                .style(outline_button_style(mode))
        },
    ]
    .align_y(Alignment::Center);

    let mut list = column![].spacing(10);
    if history.is_empty() {
        list = list.push(
            container(muted_text("No videos watched yet.", mode, 14.0))
                .padding(24)
                .width(Length::Fill)
                .style(card_style(mode)),
        );
    } else {
        for entry in history {
            let thumb = entry
                .thumbnail_url
                .as_ref()
                .and_then(|u| thumbnails.get(u))
                .cloned();
            let dur = entry
                .duration_seconds
                .map(|d| format_duration(d as f64))
                .unwrap_or_default();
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
            list = list.push(
                container(
                    row![
                        button(thumbnail_box(thumb, &dur, 180.0, 101.0, mode))
                            .padding(0)
                            .style(ghost_button_style(mode))
                            .on_press(Message::OpenVideo(summary.clone())),
                        column![
                            button(
                                text(truncate_text(&entry.title, 74))
                                    .size(14)
                                    .color(t.text_primary)
                            )
                            .padding(0)
                            .style(ghost_button_style(mode))
                            .on_press(Message::OpenVideo(summary.clone())),
                            muted_text(&entry.channel_name, mode, 12.0),
                            text(format!(
                                "Progress: {}",
                                format_duration(entry.position_seconds)
                            ))
                            .size(11)
                            .color(t.accent),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                        button(text("+ Queue").size(12))
                            .padding([6, 12])
                            .style(outline_button_style(mode))
                            .on_press(Message::AddToQueue(summary)),
                        button(text("Remove").size(12))
                            .padding([6, 12])
                            .style(outline_button_style(mode))
                            .on_press(Message::RemoveHistoryItem(entry.video_id.clone())),
                    ]
                    .spacing(14)
                    .align_y(Alignment::Center),
                )
                .padding(12)
                .width(Length::Fill)
                .style(card_style(mode)),
            );
        }
    }

    scrollable(column![header, list].spacing(18).padding(24))
        .height(Length::Fill)
        .into()
}

pub fn view_saved<'a>(
    mode: ThemeMode,
    saved: &'a [SavedVideo],
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let header = column![
        text("Saved videos").size(24).color(t.text_primary),
        muted_text("Bookmarked videos stored locally in SQLite.", mode, 13.0),
    ]
    .spacing(4);

    let mut list = column![].spacing(10);
    if saved.is_empty() {
        list = list.push(
            container(muted_text("No saved videos yet.", mode, 14.0))
                .padding(24)
                .width(Length::Fill)
                .style(card_style(mode)),
        );
    } else {
        for item in saved {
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
            list = list.push(
                container(
                    row![
                        button(thumbnail_box(thumb, &dur, 180.0, 101.0, mode))
                            .padding(0)
                            .style(ghost_button_style(mode))
                            .on_press(Message::OpenVideo(summary.clone())),
                        column![
                            button(
                                text(truncate_text(&item.title, 74))
                                    .size(14)
                                    .color(t.text_primary)
                            )
                            .padding(0)
                            .style(ghost_button_style(mode))
                            .on_press(Message::OpenVideo(summary.clone())),
                            muted_text(&item.channel_name, mode, 12.0),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                        button(text("+ Queue").size(12))
                            .padding([6, 12])
                            .style(outline_button_style(mode))
                            .on_press(Message::AddToQueue(summary.clone())),
                        button(text("Unsave").size(12))
                            .padding([6, 12])
                            .style(outline_button_style(mode))
                            .on_press(Message::ToggleSaveVideo(summary)),
                    ]
                    .spacing(14)
                    .align_y(Alignment::Center),
                )
                .padding(12)
                .width(Length::Fill)
                .style(card_style(mode)),
            );
        }
    }

    scrollable(column![header, list].spacing(18).padding(24))
        .height(Length::Fill)
        .into()
}

pub fn view_subscriptions<'a>(
    mode: ThemeMode,
    subscriptions: &'a [SubscriptionEntry],
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let header = column![
        text("Subscriptions").size(24).color(t.text_primary),
        muted_text("Local channel subscriptions with zero YouTube account required.", mode, 13.0),
    ]
    .spacing(4);

    let mut list = column![].spacing(10);
    if subscriptions.is_empty() {
        list = list.push(
            container(muted_text(
                "No channels subscribed yet. Use Search to find channels.",
                mode,
                14.0,
            ))
            .padding(24)
            .width(Length::Fill)
            .style(card_style(mode)),
        );
    } else {
        for sub in subscriptions {
            let summary = ChannelSummary {
                id: sub.channel_id.clone(),
                name: sub.channel_name.clone(),
                handle: sub.handle.clone(),
                avatar_url: sub.avatar_url.clone(),
                subscriber_count_text: sub.subscriber_count_text.clone(),
                description_snippet: None,
                verified: false,
            };
            list = list.push(
                container(
                    row![
                        column![
                            button(text(&sub.channel_name).size(15).color(t.text_primary))
                                .padding(0)
                                .style(ghost_button_style(mode))
                                .on_press(Message::OpenChannel(sub.channel_id.clone())),
                            muted_text(
                                join_meta(&[
                                    sub.handle.as_deref(),
                                    sub.subscriber_count_text.as_deref(),
                                ]),
                                mode,
                                12.0,
                            ),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        Space::new().width(8),
                        button(text("Open").size(12))
                            .padding([6, 14])
                            .style(outline_button_style(mode))
                            .on_press(Message::OpenChannel(sub.channel_id.clone())),
                        button(text("Unsubscribe").size(12))
                            .padding([6, 14])
                            .style(danger_button_style(mode))
                            .on_press(Message::ToggleSubscribe(summary)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding(14)
                .width(Length::Fill)
                .style(card_style(mode)),
            );
        }
    }

    scrollable(column![header, list].spacing(18).padding(24))
        .height(Length::Fill)
        .into()
}

pub fn view_downloads<'a>(
    mode: ThemeMode,
    downloads: &'a [DownloadEntry],
    downloads_dir: &'a str,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let header = column![
        text("Downloads").size(24).color(t.text_primary),
        muted_text(format!("Saved to: {downloads_dir}"), mode, 12.0),
    ]
    .spacing(4);

    let mut list = column![].spacing(10);
    if downloads.is_empty() {
        list = list.push(
            container(muted_text(
                "No downloads yet. Open any video and pick Video + Audio, Video only, or Audio only.",
                mode,
                14.0,
            ))
            .padding(24)
            .width(Length::Fill)
            .style(card_style(mode)),
        );
    } else {
        for d in downloads {
            let size_mb = d.bytes_downloaded as f64 / (1024.0 * 1024.0);
            let meta = match d.total_bytes {
                Some(tot) if tot > 0 => format!(
                    "{} Ã‚Â· {:.1} / {:.1} MB Ã‚Â· {}",
                    d.mode.label(),
                    size_mb,
                    tot as f64 / (1024.0 * 1024.0),
                    d.status
                ),
                _ => format!("{} Ã‚Â· {:.1} MB Ã‚Â· {}", d.mode.label(), size_mb, d.status),
            };
            let mut info = column![
                text(truncate_text(&d.title, 76)).size(14).color(t.text_primary),
                muted_text(meta, mode, 12.0),
                muted_text(&d.file_path, mode, 11.0),
            ]
            .spacing(3)
            .width(Length::Fill);
            if let Some(ref sec) = d.secondary_path {
                info = info.push(muted_text(format!("Audio file: {sec}"), mode, 11.0));
            }
            if let Some(ref err) = d.error_message {
                info = info.push(text(err).size(11).color(t.warning));
            }

            list = list.push(
                container(
                    row![
                        info,
                        button(text("Remove").size(12))
                            .padding([6, 12])
                            .style(danger_button_style(mode))
                            .on_press(Message::DeleteDownload(d.id)),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding(14)
                .width(Length::Fill)
                .style(card_style(mode)),
            );
        }
    }

    scrollable(column![header, list].spacing(18).padding(24))
        .height(Length::Fill)
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn view_queue<'a>(
    mode: ThemeMode,
    queue: &'a [VideoSummary],
    current_index: Option<usize>,
    autoplay_next: bool,
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let header = row![
        column![
            text(format!("Playback Queue ({})", queue.len()))
                .size(24)
                .color(t.text_primary),
            muted_text(
                "Add videos with '+ Queue' from Search, History, Playlists, or Related.",
                mode,
                13.0
            ),
        ]
        .spacing(4)
        .width(Length::Fill),
        button(text(if autoplay_next {
            "Autoplay: ON"
        } else {
            "Autoplay: OFF"
        })
        .size(12))
        .padding([7, 14])
        .style(toggle_button_style(mode, autoplay_next))
        .on_press(Message::ToggleAutoplayNext(!autoplay_next)),
        button(text("Clear queue").size(12))
            .padding([7, 14])
            .style(danger_button_style(mode))
            .on_press(Message::ClearQueue),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let mut list = column![].spacing(10);
    if queue.is_empty() {
        list = list.push(
            container(muted_text(
                "Your queue is empty. Click '+ Queue' on any video to line it up next.",
                mode,
                14.0,
            ))
            .padding(24)
            .width(Length::Fill)
            .style(card_style(mode)),
        );
    } else {
        for (idx, v) in queue.iter().enumerate() {
            let is_now = current_index == Some(idx);
            let thumb = v
                .thumbnail_url
                .as_ref()
                .and_then(|u| thumbnails.get(u))
                .cloned();
            let dur = v.formatted_duration();
            list = list.push(
                container(
                    row![
                        text(if is_now { "Ã¢â€“Â¶".to_string() } else { format!("{:>2}", idx + 1) })
                            .size(13)
                            .color(if is_now { t.accent } else { t.text_muted })
                            .width(28),
                        button(thumbnail_box(thumb, &dur, 128.0, 72.0, mode))
                            .padding(0)
                            .style(ghost_button_style(mode))
                            .on_press(Message::PlayQueueIndex(idx)),
                        column![
                            button(
                                text(truncate_text(&v.title, 70))
                                    .size(14)
                                    .color(if is_now { t.accent } else { t.text_primary })
                            )
                            .padding(0)
                            .style(ghost_button_style(mode))
                            .on_press(Message::PlayQueueIndex(idx)),
                            muted_text(&v.channel_name, mode, 12.0),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        button(text("Ã¢â€ â€˜").size(12))
                            .padding([5, 9])
                            .style(outline_button_style(mode))
                            .on_press(Message::MoveQueueItem(idx, -1)),
                        button(text("Ã¢â€ â€œ").size(12))
                            .padding([5, 9])
                            .style(outline_button_style(mode))
                            .on_press(Message::MoveQueueItem(idx, 1)),
                        button(text("Remove").size(12))
                            .padding([5, 10])
                            .style(outline_button_style(mode))
                            .on_press(Message::RemoveFromQueue(idx)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding(10)
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(
                        if is_now {
                            t.surface_elevated
                        } else {
                            t.surface
                        }
                        .into(),
                    ),
                    border: iced::Border {
                        color: if is_now { t.frame } else { t.border },
                        width: if is_now { 1.5 } else { 1.0 },
                        radius: iced::border::Radius::from(10.0),
                    },
                    text_color: Some(t.text_primary),
                    ..Default::default()
                }),
            );
        }
    }

    scrollable(column![header, list].spacing(18).padding(24))
        .height(Length::Fill)
        .into()
}

fn tab_btn<'a>(
    label: &'static str,
    target: ChannelTab,
    current: ChannelTab,
    mode: ThemeMode,
) -> Element<'a, Message> {
    button(text(label).size(12))
        .padding([7, 16])
        .style(toggle_button_style(mode, target == current))
        .on_press(Message::SetChannelTab(target))
        .into()
}

