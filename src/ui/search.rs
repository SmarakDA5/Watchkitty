use crate::models::{ChannelSummary, SearchFilter, SearchResults, ThemeMode};
use crate::ui::messages::Message;
use crate::ui::{
    card_style, danger_button_style, muted_text, outline_button_style, primary_button_style,
    thumbnail_box, toggle_button_style, truncate_text, PaletteTokens,
};
use crate::youtube::metadata::join_meta;
use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Length};
use std::collections::{HashMap, HashSet};

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    mode: ThemeMode,
    query: &'a str,
    filter: SearchFilter,
    is_loading: bool,
    voice_recording: bool,
    voice_transcribing: bool,
    voice_status: Option<&'a str>,
    suggestions: &'a [String],
    error: Option<&'a str>,
    results: Option<&'a SearchResults>,
    subscribed_ids: &'a HashSet<String>,
    saved_ids: &'a HashSet<String>,
    thumbnails: &'a HashMap<String, iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let input = text_input("Search videos, channels, or playlists…", query)
        .padding(10)
        .size(14)
        .on_input(Message::SearchInputChanged)
        .on_submit(Message::SearchSubmitted(query.to_string()))
        .width(Length::Fill);

    let voice_btn: Element<'a, Message> = if voice_recording {
        button(text("Stop & Transcribe").size(13))
            .padding([10, 14])
            .style(danger_button_style(mode))
            .on_press(Message::ToggleVoiceSearch)
            .into()
    } else if voice_transcribing {
        button(text("Transcribing…").size(13))
            .padding([10, 14])
            .style(outline_button_style(mode))
            .into()
    } else {
        button(text("Transcribe Audio").size(13))
            .padding([10, 14])
            .style(outline_button_style(mode))
            .on_press(Message::ToggleVoiceSearch)
            .into()
    };

    let action_btn: Element<'a, Message> = if is_loading {
        button(text("Cancel").size(13))
            .padding([10, 18])
            .style(outline_button_style(mode))
            .on_press(Message::CancelSearch)
            .into()
    } else {
        button(text("Search").size(13))
            .padding([10, 18])
            .style(primary_button_style(mode))
            .on_press(Message::SearchSubmitted(query.to_string()))
            .into()
    };

    let tabs = row![
        filter_tab("All", SearchFilter::All, filter, mode),
        filter_tab("Videos", SearchFilter::Videos, filter, mode),
        filter_tab("Channels", SearchFilter::Channels, filter, mode),
        filter_tab("Playlists", SearchFilter::Playlists, filter, mode),
    ]
    .spacing(8);

    let mut body = column![].spacing(14).width(Length::Fill);

    if let Some(vstatus) = voice_status {
        let color = if voice_recording || voice_transcribing {
            t.accent
        } else {
            t.warning
        };
        body = body.push(
            container(text(vstatus).size(13).color(color))
                .padding(12)
                .width(Length::Fill)
                .style(card_style(mode)),
        );
    }

    if is_loading {
        body = body.push(
            container(
                text(format!("Searching InnerTube for \"{query}\"…"))
                    .size(13)
                    .color(t.text_secondary),
            )
            .padding(16)
            .width(Length::Fill)
            .style(card_style(mode)),
        );
    }

    if let Some(err) = error {
        body = body.push(
            container(text(err).size(13).color(t.danger))
                .padding(14)
                .width(Length::Fill)
                .style(card_style(mode)),
        );
    }

    if let Some(res) = results {
        let show_videos = matches!(filter, SearchFilter::All | SearchFilter::Videos);
        let show_channels = matches!(filter, SearchFilter::All | SearchFilter::Channels);
        let show_playlists = matches!(filter, SearchFilter::All | SearchFilter::Playlists);

        if show_channels && !res.channels.is_empty() {
            body = body.push(
                text(format!("Channels ({})", res.channels.len()))
                    .size(15)
                    .color(t.text_primary),
            );
            for ch in &res.channels {
                let is_sub = subscribed_ids.contains(&ch.id);
                let sub_btn_label = if is_sub { "Subscribed" } else { "Subscribe" };
                let ch_summary = ChannelSummary {
                    id: ch.id.clone(),
                    name: ch.name.clone(),
                    handle: ch.handle.clone(),
                    avatar_url: ch.avatar_url.clone(),
                    subscriber_count_text: ch.subscriber_count_text.clone(),
                    description_snippet: ch.description_snippet.clone(),
                    verified: ch.verified,
                };
                let card = container(
                    row![
                        column![
                            button(text(&ch.name).size(15).color(t.text_primary))
                                .padding(0)
                                .style(crate::ui::ghost_button_style(mode))
                                .on_press(Message::OpenChannel(ch.id.clone())),
                            muted_text(
                                join_meta(&[
                                    ch.subscriber_count_text.as_deref(),
                                    ch.description_snippet.as_deref(),
                                ]),
                                mode,
                                12.0,
                            ),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                        button(text("View").size(12))
                            .padding([7, 14])
                            .style(outline_button_style(mode))
                            .on_press(Message::OpenChannel(ch.id.clone())),
                        button(text(sub_btn_label).size(12))
                            .padding([7, 14])
                            .style(toggle_button_style(mode, !is_sub))
                            .on_press(Message::ToggleSubscribe(ch_summary)),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding(14)
                .width(Length::Fill)
                .style(card_style(mode));
                body = body.push(card);
            }
        }

        if show_playlists && !res.playlists.is_empty() {
            body = body.push(
                text(format!("Playlists ({})", res.playlists.len()))
                    .size(15)
                    .color(t.text_primary),
            );
            for pl in &res.playlists {
                let thumb = pl
                    .thumbnail_url
                    .as_ref()
                    .and_then(|u| thumbnails.get(u))
                    .cloned();
                let card = container(
                    row![
                        thumbnail_box(
                            thumb,
                            pl.video_count_text.as_deref().unwrap_or("LIST"),
                            180.0,
                            101.0,
                            mode,
                        ),
                        column![
                            text(truncate_text(&pl.title, 72))
                                .size(15)
                                .color(t.text_primary),
                            muted_text(
                                join_meta(&[
                                    pl.channel_name.as_deref(),
                                    pl.video_count_text.as_deref(),
                                ]),
                                mode,
                                12.0,
                            ),
                            Space::new().height(4),
                            button(text("Open playlist").size(12))
                                .padding([6, 12])
                                .style(outline_button_style(mode))
                                .on_press(Message::OpenPlaylist(pl.id.clone())),
                        ]
                        .spacing(6)
                        .width(Length::Fill),
                    ]
                    .spacing(14)
                    .align_y(Alignment::Center),
                )
                .padding(12)
                .width(Length::Fill)
                .style(card_style(mode));
                body = body.push(card);
            }
        }

        if show_videos && !res.videos.is_empty() {
            body = body.push(
                text(format!("Videos ({})", res.videos.len()))
                    .size(15)
                    .color(t.text_primary),
            );
            for v in &res.videos {
                let thumb = v
                    .thumbnail_url
                    .as_ref()
                    .and_then(|u| thumbnails.get(u))
                    .cloned();
                let dur = v.formatted_duration();
                let is_saved = saved_ids.contains(&v.id);
                let meta = join_meta(&[
                    v.view_count_text.as_deref(),
                    v.published_text.as_deref(),
                ]);

                let channel_elem: Element<'a, Message> = if let Some(ref cid) = v.channel_id {
                    button(text(&v.channel_name).size(12).color(t.accent))
                        .padding(0)
                        .style(crate::ui::ghost_button_style(mode))
                        .on_press(Message::OpenChannel(cid.clone()))
                        .into()
                } else {
                    muted_text(&v.channel_name, mode, 12.0).into()
                };

                let card = container(
                    row![
                        button(thumbnail_box(thumb, &dur, 214.0, 120.0, mode))
                            .padding(0)
                            .style(crate::ui::ghost_button_style(mode))
                            .on_press(Message::OpenVideo(v.clone())),
                        column![
                            button(
                                text(truncate_text(&v.title, 86))
                                    .size(15)
                                    .color(t.text_primary)
                            )
                            .padding(0)
                            .style(crate::ui::ghost_button_style(mode))
                            .on_press(Message::OpenVideo(v.clone())),
                            channel_elem,
                            muted_text(meta, mode, 12.0),
                            row![
                                button(text("Play").size(12))
                                    .padding([6, 14])
                                    .style(primary_button_style(mode))
                                    .on_press(Message::OpenVideo(v.clone())),
                                button(text(if is_saved { "Saved" } else { "Save" }).size(12))
                                    .padding([6, 14])
                                    .style(outline_button_style(mode))
                                    .on_press(Message::ToggleSaveVideo(v.clone())),
                                button(text("+ Queue").size(12))
                                    .padding([6, 12])
                                    .style(outline_button_style(mode))
                                    .on_press(Message::AddToQueue(v.clone())),
                            ]
                            .spacing(8),
                        ]
                        .spacing(6)
                        .width(Length::Fill),
                    ]
                    .spacing(16)
                    .align_y(Alignment::Center),
                )
                .padding(12)
                .width(Length::Fill)
                .style(card_style(mode));
                body = body.push(card);
            }
        }

        if res.videos.is_empty() && res.channels.is_empty() && res.playlists.is_empty() && !is_loading
        {
            body = body.push(
                container(muted_text(
                    format!("No results found for \"{}\".", res.query),
                    mode,
                    14.0,
                ))
                .padding(20)
                .width(Length::Fill)
                .style(card_style(mode)),
            );
        }
    } else if !is_loading && error.is_none() {
        body = body.push(
            container(
                column![
                    text("Search YouTube via InnerTube")
                        .size(16)
                        .color(t.text_primary),
                    muted_text(
                        "Results are fetched directly via innertube-rs with no official frontend scripts.",
                        mode,
                        13.0,
                    ),
                ]
                .spacing(6),
            )
            .padding(24)
            .width(Length::Fill)
            .style(card_style(mode)),
        );
    }

    let mut sug_row = row![].spacing(6);
    if !suggestions.is_empty() && results.is_none() {
        for s in suggestions.iter().take(6) {
            sug_row = sug_row.push(
                button(text(s).size(12))
                    .padding([5, 11])
                    .style(outline_button_style(mode))
                    .on_press(Message::SearchSubmitted(s.clone())),
            );
        }
    } else if !suggestions.is_empty() && query.trim().len() >= 2 {
        for s in suggestions.iter().take(6) {
            if s.eq_ignore_ascii_case(query.trim()) {
                continue;
            }
            sug_row = sug_row.push(
                button(text(s).size(11))
                    .padding([4, 10])
                    .style(outline_button_style(mode))
                    .on_press(Message::SearchSubmitted(s.clone())),
            );
        }
    }

    let content = column![
        row![input, voice_btn, action_btn]
            .spacing(10)
            .align_y(Alignment::Center),
        sug_row.wrap(),
        tabs,
        body,
    ]
    .spacing(16)
    .padding(24)
    .width(Length::Fill);

    scrollable(content).height(Length::Fill).into()
}

fn filter_tab<'a>(
    label: &'static str,
    target: SearchFilter,
    current: SearchFilter,
    mode: ThemeMode,
) -> Element<'a, Message> {
    let active = target == current;
    button(text(label).size(12))
        .padding([6, 14])
        .style(toggle_button_style(mode, active))
        .on_press(Message::SetSearchFilter(target))
        .into()
}
