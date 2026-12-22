use crate::adblock::AdblockStats;
use crate::models::{
    FilterListEntry, GestureAction, HorizontalGesture, QualityPreset, ScrollGesture, ThemeMode,
    UserPreferences, VerticalGesture,
};
use crate::sponsorblock::{SponsorBlockPreferences, SponsorCategory};
use crate::ui::messages::{Message, SeekStepChoice, SpeedChoice};
use crate::ui::{
    card_style, danger_button_style, muted_text, outline_button_style, primary_button_style,
    toggle_button_style, PaletteTokens,
};
use iced::border::Radius;
use iced::widget::{
    button, checkbox, column, container, pick_list, row, scrollable, slider, text, text_input,
    Space,
};
use iced::{Alignment, Border, Color, Element, Length};

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    mode: ThemeMode,
    prefs: &'a UserPreferences,
    sb_prefs: &'a SponsorBlockPreferences,
    adblock_stats: AdblockStats,
    filter_lists: &'a [FilterListEntry],
    new_filter_name: &'a str,
    new_filter_url: &'a str,
    custom_rules_text: &'a str,
    status_note: Option<&'a str>,
    is_refreshing_filters: bool,
) -> Element<'a, Message> {
    let t = PaletteTokens::for_mode(mode);

    let header = column![
        text("Settings").size(24).color(t.text_primary),
        muted_text(
            "Configure appearance, libmpv playback defaults, SponsorBlock categories, and network filtering.",
            mode,
            13.0
        ),
    ]
    .spacing(4);

    let status_banner: Element<'a, Message> = if let Some(msg) = status_note {
        container(
            row![
                text(msg).size(13).color(t.accent).width(Length::Fill),
                button(text("Dismiss").size(11))
                    .padding([4, 10])
                    .style(outline_button_style(mode))
                    .on_press(Message::ClearBanner),
            ]
            .align_y(Alignment::Center),
        )
        .padding(12)
        .width(Length::Fill)
        .style(card_style(mode))
        .into()
    } else {
        Space::new().height(0).into()
    };

    // --- Appearance ---
    let appearance = container(
        column![
            text("Appearance").size(16).color(t.text_primary),
            row![
                muted_text("Theme", mode, 13.0).width(180),
                button(text("Dark").size(13))
                    .padding([7, 18])
                    .style(toggle_button_style(mode, mode == ThemeMode::Dark))
                    .on_press(Message::SetTheme(ThemeMode::Dark)),
                button(text("Light").size(13))
                    .padding([7, 18])
                    .style(toggle_button_style(mode, mode == ThemeMode::Light))
                    .on_press(Message::SetTheme(ThemeMode::Light)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(card_style(mode));

    // --- Playback defaults ---
    let speeds: Vec<SpeedChoice> = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0]
        .into_iter()
        .map(SpeedChoice)
        .collect();
    let cur_speed = SpeedChoice(prefs.default_speed);

    let playback = container(
        column![
            text("Playback (libmpv)").size(16).color(t.text_primary),
            row![
                muted_text("Preferred quality", mode, 13.0).width(180),
                pick_list(
                    QualityPreset::ALL,
                    Some(prefs.default_quality),
                    Message::SetDefaultQuality
                )
                .text_size(13)
                .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Default speed", mode, 13.0).width(180),
                pick_list(speeds, Some(cur_speed), |s| Message::SetDefaultSpeed(s.0))
                    .text_size(13)
                    .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text(
                    format!("Default volume ({:.0}%)", prefs.default_volume),
                    mode,
                    13.0
                )
                .width(180),
                slider(0.0..=100.0, prefs.default_volume, Message::SetDefaultVolume).width(220),
            ]
            .align_y(Alignment::Center),
            checkbox(prefs.hardware_decoding)
                .label("Enable hardware decoding where supported (hwdec=auto-copy)")
                .on_toggle(Message::ToggleHwdec)
                .text_size(13),
            checkbox(prefs.resume_playback)
                .label("Resume videos from saved playback progress")
                .on_toggle(Message::ToggleResumePlayback)
                .text_size(13),
            checkbox(prefs.autoplay_next)
                .label("Autoplay next video in playlist or related queue")
                .on_toggle(Message::ToggleAutoplayNext)
                .text_size(13),
            checkbox(prefs.show_related_videos)
                .label("Show related videos sidebar in player")
                .on_toggle(Message::ToggleShowRelated)
                .text_size(13),
            checkbox(prefs.background_play)
                .label("Background play (keep playing while browsing other pages or minimized)")
                .on_toggle(Message::ToggleBackgroundPlay)
                .text_size(13),
            checkbox(prefs.audio_only_mode)
                .label("Default to Audio-only data saver (do not fetch video stream)")
                .on_toggle(|_| Message::ToggleAudioOnlyMode)
                .text_size(13),
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(card_style(mode));

    // --- Customizable Player Gestures ---
    let seek_steps = [
        SeekStepChoice(5),
        SeekStepChoice(10),
        SeekStepChoice(15),
        SeekStepChoice(30),
    ];
    let gc = &prefs.gesture_config;
    let gestures = container(
        column![
            text("Customizable Player Gestures").size(16).color(t.text_primary),
            muted_text(
                "Desktop: double-click left/center/right video zones and scroll wheel over video. Android: also supports swipe & long-press.",
                mode,
                12.0,
            ),
            row![
                muted_text("Seek step", mode, 13.0).width(200),
                pick_list(
                    seek_steps,
                    Some(SeekStepChoice(gc.seek_step_seconds)),
                    |s| Message::SetGestureSeekStep(s.0),
                )
                .text_size(12)
                .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Double-tap / click Left", mode, 13.0).width(200),
                pick_list(GestureAction::ALL, Some(gc.double_tap_left), Message::SetDoubleTapLeft)
                    .text_size(12)
                    .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Double-tap / click Center", mode, 13.0).width(200),
                pick_list(
                    GestureAction::ALL,
                    Some(gc.double_tap_center),
                    Message::SetDoubleTapCenter,
                )
                .text_size(12)
                .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Double-tap / click Right", mode, 13.0).width(200),
                pick_list(GestureAction::ALL, Some(gc.double_tap_right), Message::SetDoubleTapRight)
                    .text_size(12)
                    .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Long-press (mobile)", mode, 13.0).width(200),
                pick_list(GestureAction::ALL, Some(gc.long_press), Message::SetLongPressGesture)
                    .text_size(12)
                    .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Vertical swipe Left (mobile)", mode, 13.0).width(200),
                pick_list(
                    VerticalGesture::ALL,
                    Some(gc.vertical_swipe_left),
                    Message::SetVerticalSwipeLeft,
                )
                .text_size(12)
                .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Vertical swipe Right (mobile)", mode, 13.0).width(200),
                pick_list(
                    VerticalGesture::ALL,
                    Some(gc.vertical_swipe_right),
                    Message::SetVerticalSwipeRight,
                )
                .text_size(12)
                .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Horizontal swipe (mobile)", mode, 13.0).width(200),
                pick_list(
                    HorizontalGesture::ALL,
                    Some(gc.horizontal_swipe),
                    Message::SetHorizontalSwipe,
                )
                .text_size(12)
                .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Mouse wheel (desktop)", mode, 13.0).width(200),
                pick_list(ScrollGesture::ALL, Some(gc.scroll_wheel), Message::SetScrollGesture)
                    .text_size(12)
                    .padding([6, 10]),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10),
    )
    .padding(18)
    .width(Length::Fill)
    .style(card_style(mode));

    // --- SponsorBlock ---
    let mut cat_rows = column![].spacing(8);
    for &cat in SponsorCategory::ALL {
        let (r, g, b) = cat.color_rgb();
        let dot = container(Space::new().width(10).height(10)).style(move |_| container::Style {
            background: Some(Color::from_rgb(r, g, b).into()),
            border: Border {
                radius: Radius::from(5.0),
                ..Default::default()
            },
            ..Default::default()
        });
        let enabled = sb_prefs.is_enabled(cat);
        let auto = sb_prefs
            .categories
            .get(&cat)
            .map(|p| p.auto_skip)
            .unwrap_or(false);
        cat_rows = cat_rows.push(
            row![
                dot,
                text(cat.label()).size(13).color(t.text_primary).width(200),
                checkbox(enabled)
                    .label("Show & allow skip")
                    .on_toggle(move |v| Message::ToggleSponsorCategoryEnabled(cat, v))
                    .text_size(12),
                checkbox(auto)
                    .label("Auto-skip")
                    .on_toggle(move |v| Message::ToggleSponsorCategoryAutoSkip(cat, v))
                    .text_size(12),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }

    let sponsorblock = container(
        column![
            text("SponsorBlock").size(16).color(t.text_primary),
            muted_text(
                "Queries use k-anonymous 4-character SHA-256 hash prefixes. Skipping happens in the playback controller without modifying media streams.",
                mode,
                12.0,
            ),
            checkbox(prefs.sponsorblock_enabled)
                .label("Enable SponsorBlock integration")
                .on_toggle(Message::ToggleSponsorBlockEnabled)
                .text_size(13),
            checkbox(prefs.sponsorblock_auto_skip)
                .label("Automatically skip categories marked Auto-skip")
                .on_toggle(Message::ToggleSponsorBlockAutoSkip)
                .text_size(13),
            row![
                muted_text("API server URL", mode, 13.0).width(140),
                text_input("https://sponsor.ajay.app", &prefs.sponsorblock_api_url)
                    .on_input(Message::SponsorBlockApiUrlChanged)
                    .on_submit(Message::SaveSponsorBlockApiUrl)
                    .padding(8)
                    .size(13)
                    .width(Length::Fill),
                button(text("Save URL").size(12))
                    .padding([8, 14])
                    .style(outline_button_style(mode))
                    .on_press(Message::SaveSponsorBlockApiUrl),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            text("Categories").size(14).color(t.text_primary),
            cat_rows,
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(card_style(mode));

    // --- Adblock-rust ---
    let mut lists_col = column![].spacing(8);
    for list in filter_lists {
        let meta = if let Some(ref url) = list.url {
            format!("{} rules · {}", list.rule_count, url)
        } else {
            format!("{} rules · local custom rules", list.rule_count)
        };
        let list_id = list.id;
        let mut r = row![
            checkbox(list.enabled)
                .label(&list.name)
                .on_toggle(move |v| Message::ToggleFilterListEnabled(list_id, v))
                .text_size(13),
            muted_text(meta, mode, 11.0).width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if list.url.is_some() {
            r = r.push(
                button(text("Update").size(11))
                    .padding([5, 10])
                    .style(outline_button_style(mode))
                    .on_press(Message::RefreshFilterList(list_id)),
            );
        }
        if !list.is_builtin {
            r = r.push(
                button(text("Delete").size(11))
                    .padding([5, 10])
                    .style(danger_button_style(mode))
                    .on_press(Message::DeleteFilterList(list_id)),
            );
        }
        lists_col = lists_col.push(r);
    }

    let adblock_section = container(
        column![
            row![
                text("Ad & Privacy Filtering (adblock-rust)")
                    .size(16)
                    .color(t.text_primary)
                    .width(Length::Fill),
                button(
                    text(if is_refreshing_filters {
                        "Updating…"
                    } else {
                        "Update all lists"
                    })
                    .size(12)
                )
                .padding([7, 14])
                .style(primary_button_style(mode))
                .on_press_maybe(if is_refreshing_filters {
                    None
                } else {
                    Some(Message::RefreshAllFilterLists)
                }),
            ]
            .align_y(Alignment::Center),
            container(
                text(
                    "Important limitation: Brave's adblock-rust filters network requests (ad servers, trackers, EasyList/EasyPrivacy/custom URL rules) before requests are made. It CANNOT remove advertisements embedded directly inside a video media stream. Use SponsorBlock above to skip creator-embedded segments.",
                )
                .size(12)
                .color(t.warning),
            )
            .padding(10)
            .width(Length::Fill)
            .style(crate::ui::elevated_style(mode)),
            row![
                checkbox(prefs.adblock_enabled)
                    .label("Enable network request filtering")
                    .on_toggle(Message::ToggleAdblockEnabled)
                    .text_size(13),
                Space::new().width(Length::Fill),
                muted_text(
                    format!(
                        "{} lists · {} rules · {} checked · {} blocked",
                        adblock_stats.loaded_lists,
                        adblock_stats.loaded_rules,
                        adblock_stats.checked_requests,
                        adblock_stats.blocked_requests
                    ),
                    mode,
                    12.0,
                ),
            ]
            .align_y(Alignment::Center),
            lists_col,
            text("Add custom filter-list subscription").size(14).color(t.text_primary),
            row![
                text_input("List name (e.g. Fanboy Annoyances)", new_filter_name)
                    .on_input(Message::NewFilterNameChanged)
                    .padding(8)
                    .size(12)
                    .width(240),
                text_input("https://example.com/filters.txt", new_filter_url)
                    .on_input(Message::NewFilterUrlChanged)
                    .on_submit(Message::AddFilterListSubscription)
                    .padding(8)
                    .size(12)
                    .width(Length::Fill),
                button(text("Add").size(12))
                    .padding([8, 16])
                    .style(primary_button_style(mode))
                    .on_press(Message::AddFilterListSubscription),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text("User-defined rules (one Adblock Plus rule per line)")
                .size(14)
                .color(t.text_primary),
            text_input(
                "||example-ads.com^ (single-line quick rule; separate multiple with ' | ' or edit filters in DB)",
                custom_rules_text,
            )
            .on_input(Message::CustomRulesChanged)
            .on_submit(Message::SaveCustomRules)
            .padding(8)
            .size(12)
            .width(Length::Fill),
            row![
                button(text("Save & reload rules").size(12))
                    .padding([7, 14])
                    .style(outline_button_style(mode))
                    .on_press(Message::SaveCustomRules),
                muted_text(
                    "Separate multiple rules with ' | ' or paste a rule and click Save.",
                    mode,
                    11.0,
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(card_style(mode));

    let voice_section = container(
        column![
            text("Audio Transcription (Voice Search)")
                .size(16)
                .color(t.text_primary),
            muted_text(
                "Used by the 'Transcribe Audio' button in Search. Point to a local whisper.cpp server (e.g. http://127.0.0.1:8080/inference), any OpenAI-compatible /v1/audio/transcriptions API, or leave empty to auto-use WATCHKITTY_STT_CMD / whisper-cli / Windows System.Speech if installed. Android uses the built-in system speech recognizer.",
                mode,
                12.0,
            ),
            row![
                muted_text("Endpoint URL", mode, 13.0).width(180),
                text_input(
                    "http://127.0.0.1:8080/inference",
                    &prefs.stt_endpoint_url,
                )
                .on_input(Message::SttEndpointChanged)
                .padding(8)
                .size(12)
                .width(Length::Fill),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("API key (optional)", mode, 13.0).width(180),
                text_input("Bearer token (leave empty for local server)", &prefs.stt_api_key)
                    .on_input(Message::SttApiKeyChanged)
                    .secure(true)
                    .padding(8)
                    .size(12)
                    .width(Length::Fill),
            ]
            .align_y(Alignment::Center),
            row![
                muted_text("Model", mode, 13.0).width(180),
                text_input("whisper-1", &prefs.stt_model)
                    .on_input(Message::SttModelChanged)
                    .padding(8)
                    .size(12)
                    .width(220),
                muted_text("Language (optional, e.g. bn, hi, en)", mode, 12.0),
                text_input("auto", &prefs.stt_language)
                    .on_input(Message::SttLanguageChanged)
                    .padding(8)
                    .size(12)
                    .width(120),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            button(text("Save transcription settings").size(12))
                .padding([7, 14])
                .style(primary_button_style(mode))
                .on_press(Message::SaveSttSettings),
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Length::Fill)
    .style(card_style(mode));

    scrollable(
        column![
            header,
            status_banner,
            appearance,
            playback,
            gestures,
            voice_section,
            sponsorblock,
            adblock_section
        ]
        .spacing(18)
        .padding(24)
        .width(Length::Fill),
    )
    .height(Length::Fill)
    .into()
}
