use watchkitty::adblock::filters::{extract_rule_lines, infer_resource_type};
use watchkitty::adblock::AdblockService;
use watchkitty::database::{count_effective_rules, Database};
use watchkitty::downloader::{build_download_plan, sanitize_filename};
use watchkitty::models::{
    DownloadMode, GestureAction, QualityPreset, ResolvedStreams, StreamFormat, SubscriptionEntry,
    ThemeMode, UserPreferences, VideoSummary,
};
use watchkitty::player::controller::{ControllerTickAction, PlaybackController};
use watchkitty::player::{
    FrameBuffer, LoadMediaRequest, MediaPlayer, PlaybackStatus, PlayerError, PlayerSnapshot,
    SharedVideoFrame,
};
use watchkitty::sponsorblock::api::{parse_hash_bucket_response, SponsorBlockClient};
use watchkitty::sponsorblock::{
    CategoryPreference, SkipDecision, SkipEngine, SkipSegment, SponsorBlockPreferences,
    SponsorCategory,
};
use watchkitty::youtube::search::{
    parse_captions_from_player_json, parse_duration_text, parse_related_videos_from_next_json,
    parse_search_json, SearchCanceller,
};
use watchkitty::youtube::streams::{
    extract_expiry_unix, looks_like_expired_url_error, parse_mime_metadata, select_best_pair,
};
use serde_json::json;
use std::sync::{Arc, Mutex};

// --- YouTube response parsing tests ---

#[test]
fn parses_duration_texts() {
    assert_eq!(parse_duration_text("3:45"), Some(225));
    assert_eq!(parse_duration_text("1:02:03"), Some(3723));
    assert_eq!(parse_duration_text("0:09"), Some(9));
    assert_eq!(parse_duration_text("LIVE"), None);
    assert_eq!(parse_duration_text(""), None);
}

#[test]
fn parses_search_json_items() {
    let payload = json!({
        "contents": {
            "twoColumnSearchResultsRenderer": {
                "primaryContents": {
                    "sectionListRenderer": {
                        "contents": [{
                            "itemSectionRenderer": {
                                "contents": [
                                    {
                                        "videoRenderer": {
                                            "videoId": "abc123def45",
                                            "title": { "runs": [{ "text": "Rust Async Deep Dive" }] },
                                            "ownerText": {
                                                "runs": [{
                                                    "text": "Systems Channel",
                                                    "navigationEndpoint": {
                                                        "browseEndpoint": { "browseId": "UC12345" }
                                                    }
                                                }]
                                            },
                                            "lengthText": { "simpleText": "12:30" },
                                            "shortViewCountText": { "simpleText": "42K views" },
                                            "publishedTimeText": { "simpleText": "2 weeks ago" },
                                            "thumbnail": {
                                                "thumbnails": [
                                                    { "url": "//i.ytimg.com/vi/abc/default.jpg", "width": 120 },
                                                    { "url": "https://i.ytimg.com/vi/abc/hq720.jpg", "width": 720 }
                                                ]
                                            }
                                        }
                                    },
                                    {
                                        "channelRenderer": {
                                            "channelId": "UC999",
                                            "title": { "simpleText": "Rust Foundation" },
                                            "subscriberCountText": { "simpleText": "100K subscribers" },
                                            "ownerBadges": [{ "metadataBadgeRenderer": {} }]
                                        }
                                    },
                                    {
                                        "playlistRenderer": {
                                            "playlistId": "PL_TEST_1",
                                            "title": { "simpleText": "Rust Series" },
                                            "shortBylineText": { "simpleText": "Systems Channel" },
                                            "videoCount": "14",
                                            "thumbnails": [{ "thumbnails": [{ "url": "https://i.ytimg.com/pl.jpg", "width": 320 }] }]
                                        }
                                    }
                                ]
                            }
                        }]
                    }
                }
            }
        }
    });

    let (videos, channels, playlists) = parse_search_json(&payload);
    assert_eq!(videos.len(), 1);
    assert_eq!(videos[0].id, "abc123def45");
    assert_eq!(videos[0].duration_seconds, Some(750));
    assert_eq!(videos[0].channel_id.as_deref(), Some("UC12345"));
    assert_eq!(
        videos[0].thumbnail_url.as_deref(),
        Some("https://i.ytimg.com/vi/abc/hq720.jpg")
    );

    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].id, "UC999");
    assert!(channels[0].verified);

    assert_eq!(playlists.len(), 1);
    assert_eq!(playlists[0].id, "PL_TEST_1");
    assert_eq!(playlists[0].video_count_text.as_deref(), Some("14 videos"));
}

#[test]
fn parses_captions_and_related_videos() {
    let player_json = json!({
        "captions": {
            "playerCaptionsTracklistRenderer": {
                "captionTracks": [
                    {
                        "baseUrl": "//www.youtube.com/api/timedtext?v=x",
                        "languageCode": "en",
                        "name": { "simpleText": "English" }
                    },
                    {
                        "baseUrl": "https://www.youtube.com/api/timedtext?v=x&lang=es",
                        "languageCode": "es",
                        "name": { "runs": [{ "text": "Spanish (auto)" }] },
                        "kind": "asr"
                    }
                ]
            }
        }
    });

    let captions = parse_captions_from_player_json(&player_json);
    assert_eq!(captions.len(), 2);
    assert_eq!(captions[0].url, "https://www.youtube.com/api/timedtext?v=x");
    assert!(!captions[0].is_auto_generated);
    assert!(captions[1].is_auto_generated);

    let next_json = json!({
        "contents": {
            "twoColumnWatchNextResults": {
                "secondaryResults": {
                    "secondaryResults": {
                        "results": [
                            {
                                "compactVideoRenderer": {
                                    "videoId": "rel1",
                                    "title": { "simpleText": "Related Classic" },
                                    "shortBylineText": { "runs": [{ "text": "Author A" }] },
                                    "lengthText": { "simpleText": "4:20" }
                                }
                            },
                            {
                                "lockupViewModel": {
                                    "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
                                    "contentId": "rel2",
                                    "metadata": {
                                        "lockupMetadataViewModel": {
                                            "title": { "content": "Related Modern" },
                                            "metadata": {
                                                "contentMetadataViewModel": {
                                                    "metadataRows": [
                                                        { "metadataParts": [{ "text": { "content": "Author B" } }] },
                                                        { "metadataParts": [
                                                            { "text": { "content": "12K views" } },
                                                            { "text": { "content": "1 day ago" } }
                                                        ] }
                                                    ]
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        ]
                    }
                }
            }
        }
    });

    let related = parse_related_videos_from_next_json(&next_json);
    assert_eq!(related.len(), 2);
    assert_eq!(related[0].id, "rel1");
    assert_eq!(related[0].duration_seconds, Some(260));
    assert_eq!(related[1].id, "rel2");
    assert_eq!(related[1].channel_name, "Author B");
    assert_eq!(related[1].view_count_text.as_deref(), Some("12K views"));
}

#[test]
fn search_canceller_cancels_previous_token() {
    let canceller = SearchCanceller::new();
    let t1 = canceller.begin_new();
    assert!(!t1.is_cancelled());
    let t2 = canceller.begin_new();
    assert!(t1.is_cancelled());
    assert!(!t2.is_cancelled());
    canceller.cancel_current();
    assert!(t2.is_cancelled());
}

// --- Stream metadata tests ---

#[test]
fn parses_mime_and_expiry() {
    let (v, a, c) = parse_mime_metadata("video/mp4; codecs=\"avc1.640028, mp4a.40.2\"");
    assert!(v && a);
    assert_eq!(c.as_deref(), Some("avc1.640028, mp4a.40.2"));

    let (v2, a2, c2) = parse_mime_metadata("audio/webm; codecs=\"opus\"");
    assert!(!v2 && a2);
    assert_eq!(c2.as_deref(), Some("opus"));

    let exp = extract_expiry_unix("https://rr1---sn.googlevideo.com/videoplayback?expire=1790000000&itag=137");
    assert_eq!(exp, Some(1790000000));
    assert!(looks_like_expired_url_error("HTTP error 403 Forbidden"));
    assert!(!looks_like_expired_url_error("decoder paused briefly"));
}

#[test]
fn selects_best_adaptive_pair_and_respects_quality_cap() {
    let formats = vec![
        StreamFormat {
            itag: Some(18),
            url: "https://ex.com/360?expire=1000".into(),
            mime_type: "video/mp4; codecs=\"avc1, mp4a\"".into(),
            codec: Some("avc1".into()),
            width: Some(640),
            height: Some(360),
            fps: Some(30),
            bitrate: Some(500_000),
            content_length: None,
            has_video: true,
            has_audio: true,
            quality_label: "360p".into(),
            audio_language: None,
            is_adaptive: false,
        },
        StreamFormat {
            itag: Some(137),
            url: "https://ex.com/1080?expire=900".into(),
            mime_type: "video/mp4; codecs=\"avc1\"".into(),
            codec: Some("avc1".into()),
            width: Some(1920),
            height: Some(1080),
            fps: Some(30),
            bitrate: Some(4_000_000),
            content_length: None,
            has_video: true,
            has_audio: false,
            quality_label: "1080p".into(),
            audio_language: None,
            is_adaptive: true,
        },
        StreamFormat {
            itag: Some(313),
            url: "https://ex.com/2160?expire=950".into(),
            mime_type: "video/webm; codecs=\"vp9\"".into(),
            codec: Some("vp9".into()),
            width: Some(3840),
            height: Some(2160),
            fps: Some(60),
            bitrate: Some(12_000_000),
            content_length: None,
            has_video: true,
            has_audio: false,
            quality_label: "2160p".into(),
            audio_language: None,
            is_adaptive: true,
        },
        StreamFormat {
            itag: Some(251),
            url: "https://ex.com/audio?expire=850".into(),
            mime_type: "audio/webm; codecs=\"opus\"".into(),
            codec: Some("opus".into()),
            width: None,
            height: None,
            fps: None,
            bitrate: Some(160_000),
            content_length: None,
            has_video: false,
            has_audio: true,
            quality_label: "audio".into(),
            audio_language: Some("English".into()),
            is_adaptive: true,
        },
    ];

    let resolved_1080 = select_best_pair("vid1", formats.clone(), vec![], None, QualityPreset::P1080).unwrap();
    assert_eq!(resolved_1080.video_format.as_ref().unwrap().itag, Some(137));
    assert_eq!(resolved_1080.audio_format.as_ref().unwrap().itag, Some(251));
    assert_eq!(resolved_1080.expires_at_unix, Some(850));

    let resolved_audio = select_best_pair("vid1", formats, vec![], None, QualityPreset::AudioOnly).unwrap();
    assert!(resolved_audio.video_format.is_none());
    assert_eq!(resolved_audio.audio_format.as_ref().unwrap().itag, Some(251));
}

// --- SponsorBlock tests ---

#[test]
fn sponsorblock_hash_prefix_and_parsing() {
    let prefix = SponsorBlockClient::hash_prefix("dQw4w9WgXcQ");
    assert_eq!(prefix.len(), 4);
    assert!(prefix.chars().all(|c| c.is_ascii_hexdigit()));

    let json = json!([
        {
            "videoID": "other_video",
            "segments": [{
                "segment": [1.0, 5.0],
                "UUID": "other-1",
                "category": "sponsor"
            }]
        },
        {
            "videoID": "target_vid",
            "segments": [
                { "segment": [30.0, 60.0], "UUID": "u1", "category": "sponsor", "actionType": "skip" },
                { "segment": [30.0, 60.0], "UUID": "u1", "category": "sponsor", "actionType": "skip" }, // dup
                { "segment": [5.0, 12.5], "UUID": "u2", "category": "intro" },
                { "segment": [100.0, 100.0], "UUID": "bad", "category": "outro" }, // zero length
                { "segment": [15.0, 20.0], "UUID": "unknown_cat", "category": "nonexistent" }
            ]
        }
    ])
    .to_string();

    let segs = parse_hash_bucket_response(&json, "target_vid").unwrap();
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].uuid, "u2");
    assert_eq!(segs[0].category, SponsorCategory::Intro);
    assert_eq!(segs[1].uuid, "u1");
    assert_eq!(segs[1].category, SponsorCategory::Sponsor);
}

#[test]
fn skip_engine_auto_chains_and_rearms_on_rewind() {
    let mut engine = SkipEngine::new();
    let mut prefs = SponsorBlockPreferences::default();
    prefs.categories.insert(
        SponsorCategory::Sponsor,
        CategoryPreference { enabled: true, auto_skip: true },
    );
    prefs.categories.insert(
        SponsorCategory::SelfPromo,
        CategoryPreference { enabled: true, auto_skip: true },
    );
    prefs.categories.insert(
        SponsorCategory::Intro,
        CategoryPreference { enabled: true, auto_skip: false },
    );

    engine.set_segments(vec![
        SkipSegment {
            uuid: "s1".into(),
            start: 10.0,
            end: 25.0,
            category: SponsorCategory::Sponsor,
            action_type: "skip".into(),
            video_duration: Some(120.0),
            votes: Some(10),
        },
        SkipSegment {
            uuid: "s2".into(),
            start: 25.1,
            end: 35.0,
            category: SponsorCategory::SelfPromo,
            action_type: "skip".into(),
            video_duration: Some(120.0),
            votes: Some(5),
        },
        SkipSegment {
            uuid: "s3".into(),
            start: 50.0,
            end: 60.0,
            category: SponsorCategory::Intro,
            action_type: "skip".into(),
            video_duration: Some(120.0),
            votes: Some(3),
        },
    ]);

    // Auto-skip chains s1 (10..25) and adjacent s2 (25.1..35) into a single jump to 35.0.
    match engine.evaluate(11.0, true, true, &prefs) {
        SkipDecision::AutoSkip { target_seconds, .. } => {
            assert!((target_seconds - 35.0).abs() < 1e-6);
        }
        other => panic!("Expected chained AutoSkip, got {other:?}"),
    }

    // Already skipped s1 won't auto-skip immediately again without rewind.
    assert!(matches!(
        engine.evaluate(12.0, true, true, &prefs),
        SkipDecision::OfferManualSkip { .. }
    ));

    // Rewinding backward re-arms s1.
    engine.notify_manual_seek(5.0);
    assert!(matches!(
        engine.evaluate(10.5, true, true, &prefs),
        SkipDecision::AutoSkip { .. }
    ));

    // Intro has auto_skip = false -> surfaces manual skip prompt instead.
    assert!(matches!(
        engine.evaluate(52.0, true, true, &prefs),
        SkipDecision::OfferManualSkip { segment } if segment.uuid == "s3"
    ));

    // Disabling global SponsorBlock returns None.
    assert_eq!(engine.evaluate(52.0, false, true, &prefs), SkipDecision::None);
}

// --- Adblock filter rule tests ---

#[test]
fn adblock_rules_block_allow_and_track_stats() {
    let raw = r#"
[Adblock Plus 2.0]
! Comment line ignored
||doubleclick.net^
||ads.example.com^
@@||allowed.ads.example.com^
"#;
    assert_eq!(extract_rule_lines(raw).len(), 3);
    assert_eq!(count_effective_rules(raw), 3);
    assert_eq!(infer_resource_type("https://i.ytimg.com/vi/x/hq.jpg", None), "image");

    let service = AdblockService::from_raw_rules(raw, true);
    let blocked = service.check_request(
        "https://stats.doubleclick.net/pixel.js",
        "https://www.youtube.com/",
        Some("script"),
    );
    assert!(blocked.blocked);

    let excepted = service.check_request(
        "https://allowed.ads.example.com/ok.js",
        "https://www.youtube.com/",
        Some("script"),
    );
    assert!(!excepted.blocked);

    let safe = service.check_request(
        "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
        "https://www.youtube.com/",
        Some("image"),
    );
    assert!(!safe.blocked);

    let stats = service.stats();
    assert_eq!(stats.checked_requests, 3);
    assert_eq!(stats.blocked_requests, 1);

    // Pausing disables blocking cleanly.
    service.set_enabled(false);
    assert!(
        !service
            .check_request("https://stats.doubleclick.net/pixel.js", "https://www.youtube.com/", None)
            .blocked
    );
}

// --- Database integration tests ---

#[tokio::test]
async fn sqlite_persistence_roundtrip() {
    let db = Database::connect_in_memory().await.unwrap();

    // Built-in filter lists seeded automatically
    let lists = db.list_filter_lists().await.unwrap();
    assert!(lists.iter().any(|l| l.name == "EasyList"));
    assert!(lists.iter().any(|l| l.name == "EasyPrivacy"));
    assert!(lists.iter().any(|l| l.name == "User Custom Rules"));

    // Custom filter list CRUD
    let custom_id = db
        .add_filter_list("MyList", Some("https://example.com/list.txt"), "||bad.test^\n!comment\n", true)
        .await
        .unwrap();
    let lists2 = db.list_filter_lists().await.unwrap();
    let mine = lists2.iter().find(|l| l.id == custom_id).unwrap();
    assert_eq!(mine.rule_count, 1);
    db.set_filter_list_enabled(custom_id, false).await.unwrap();
    db.delete_filter_list(custom_id).await.unwrap();

    // History & progress
    let v = VideoSummary {
        id: "vid_db_1".into(),
        title: "Test Video".into(),
        channel_id: Some("UC1".into()),
        channel_name: "Channel One".into(),
        channel_avatar_url: None,
        thumbnail_url: Some("https://i.ytimg.com/1.jpg".into()),
        duration_seconds: Some(300),
        duration_text: Some("5:00".into()),
        view_count_text: None,
        published_text: None,
        is_live: false,
        description_snippet: None,
    };
    db.record_watch(&v, 42.5).await.unwrap();
    db.save_progress("vid_db_1", 120.0, Some(300.0)).await.unwrap();
    let prog = db.get_progress("vid_db_1").await.unwrap().unwrap();
    assert!((prog.position_seconds - 120.0).abs() < 1e-6);
    let hist = db.list_history(10).await.unwrap();
    assert_eq!(hist.len(), 1);
    assert!((hist[0].position_seconds - 120.0).abs() < 1e-6);

    // Saved videos
    db.save_video(&v).await.unwrap();
    assert_eq!(db.list_saved_videos().await.unwrap().len(), 1);
    db.unsave_video(&v.id).await.unwrap();
    assert!(db.list_saved_videos().await.unwrap().is_empty());

    // Subscriptions
    db.add_subscription(&SubscriptionEntry {
        channel_id: "UC_SUB".into(),
        channel_name: "Sub Channel".into(),
        handle: Some("@sub".into()),
        avatar_url: None,
        subscriber_count_text: Some("10K".into()),
        subscribed_at: String::new(),
    })
    .await
    .unwrap();
    assert_eq!(db.list_subscriptions().await.unwrap().len(), 1);
    db.remove_subscription("UC_SUB").await.unwrap();
    assert!(db.list_subscriptions().await.unwrap().is_empty());

    // Preferences, gestures, audio-only, background play & SponsorBlock category prefs
    let mut prefs = UserPreferences::default();
    prefs.theme = ThemeMode::Light;
    prefs.default_quality = QualityPreset::P720;
    prefs.hardware_decoding = false;
    prefs.default_volume = 55.0;
    prefs.background_play = false;
    prefs.audio_only_mode = true;
    prefs.gesture_config.seek_step_seconds = 15;
    prefs.gesture_config.double_tap_center = GestureAction::ToggleMute;
    db.save_preferences(&prefs).await.unwrap();
    let loaded = db.load_preferences().await.unwrap();
    assert_eq!(loaded.theme, ThemeMode::Light);
    assert_eq!(loaded.default_quality, QualityPreset::P720);
    assert!(!loaded.hardware_decoding);
    assert!(!loaded.background_play);
    assert!(loaded.audio_only_mode);
    assert_eq!(loaded.gesture_config.seek_step_seconds, 15);
    assert_eq!(loaded.gesture_config.double_tap_center, GestureAction::ToggleMute);
    assert!((loaded.default_volume - 55.0).abs() < 0.1);

    // Downloads table CRUD
    let dl_id = db
        .create_download_record(
            "vid_db_1",
            "Test Video",
            "Channel One",
            DownloadMode::AudioOnly,
            "/tmp/test.m4a",
            None,
            Some(1024),
            "downloading",
        )
        .await
        .unwrap();
    db.update_download_status(dl_id, 1024, Some(1024), "completed", None, None, None)
        .await
        .unwrap();
    let dls = db.list_downloads().await.unwrap();
    assert_eq!(dls.len(), 1);
    assert_eq!(dls[0].mode, DownloadMode::AudioOnly);
    assert_eq!(dls[0].status, "completed");
    db.delete_download(dl_id).await.unwrap();
    assert!(db.list_downloads().await.unwrap().is_empty());

    db.save_sponsorblock_category(
        SponsorCategory::Filler,
        CategoryPreference { enabled: true, auto_skip: true },
    )
    .await
    .unwrap();
    let sb = db.load_sponsorblock_prefs().await.unwrap();
    assert!(sb.is_auto_skip(SponsorCategory::Filler));
}

// --- PlaybackController unit test with mock player ---

struct MockPlayer {
    snap: Arc<Mutex<PlayerSnapshot>>,
    seeks: Arc<Mutex<Vec<f64>>>,
    frames: FrameBuffer,
}

impl MockPlayer {
    fn new() -> Self {
        Self {
            snap: Arc::new(Mutex::new(PlayerSnapshot::default())),
            seeks: Arc::new(Mutex::new(Vec::new())),
            frames: Arc::new(Mutex::new(SharedVideoFrame::default())),
        }
    }
}

impl MediaPlayer for MockPlayer {
    fn load(&self, _: LoadMediaRequest) -> Result<(), PlayerError> { Ok(()) }
    fn set_paused(&self, _: bool) -> Result<(), PlayerError> { Ok(()) }
    fn toggle_pause(&self) -> Result<(), PlayerError> { Ok(()) }
    fn stop(&self) -> Result<(), PlayerError> { Ok(()) }
    fn seek_absolute(&self, s: f64) -> Result<(), PlayerError> {
        self.seeks.lock().unwrap().push(s);
        self.snap.lock().unwrap().position_seconds = s;
        Ok(())
    }
    fn seek_relative(&self, d: f64) -> Result<(), PlayerError> {
        let mut st = self.snap.lock().unwrap();
        st.position_seconds = (st.position_seconds + d).max(0.0);
        Ok(())
    }
    fn set_volume(&self, _: f64) -> Result<(), PlayerError> { Ok(()) }
    fn set_muted(&self, _: bool) -> Result<(), PlayerError> { Ok(()) }
    fn set_speed(&self, _: f64) -> Result<(), PlayerError> { Ok(()) }
    fn set_audio_track(&self, _: i64) -> Result<(), PlayerError> { Ok(()) }
    fn set_sub_track(&self, _: Option<i64>) -> Result<(), PlayerError> { Ok(()) }
    fn set_hwdec(&self, _: bool) -> Result<(), PlayerError> { Ok(()) }
    fn set_video_enabled(&self, _: bool) -> Result<(), PlayerError> { Ok(()) }
    fn add_external_audio(&self, _: &str) -> Result<(), PlayerError> { Ok(()) }
    fn add_external_subtitle(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Result<(), PlayerError> { Ok(()) }
    fn set_render_size(&self, _: u32, _: u32) {}
    fn snapshot(&self) -> PlayerSnapshot { self.snap.lock().unwrap().clone() }
    fn frame_buffer(&self) -> FrameBuffer { Arc::clone(&self.frames) }
}

#[test]
fn controller_triggers_autoskip_and_one_shot_expired_url_recovery() {
    let mock = Arc::new(MockPlayer::new());
    let mut ctrl = PlaybackController::new(mock.clone());
    let video = VideoSummary {
        id: "ctrl_vid".into(),
        title: "Controller Test".into(),
        channel_id: None,
        channel_name: "Test".into(),
        channel_avatar_url: None,
        thumbnail_url: None,
        duration_seconds: Some(120),
        duration_text: None,
        view_count_text: None,
        published_text: None,
        is_live: false,
        description_snippet: None,
    };
    let streams = ResolvedStreams {
        video_id: "ctrl_vid".into(),
        video_url: "https://example.com/v.mp4".into(),
        audio_url: None,
        video_format: None,
        audio_format: None,
        all_formats: vec![],
        captions: vec![],
        hls_manifest_url: None,
        user_agent: None,
        referer: None,
        client_name: None,
        resolved_at_unix: 0,
        expires_at_unix: None,
    };
    ctrl.load_video(video, streams, 0.0, true).unwrap();
    ctrl.set_segments(vec![SkipSegment {
        uuid: "sp1".into(),
        start: 10.0,
        end: 25.0,
        category: SponsorCategory::Sponsor,
        action_type: "skip".into(),
        video_duration: Some(120.0),
        votes: Some(4),
    }]);

    {
        let mut st = mock.snap.lock().unwrap();
        st.status = PlaybackStatus::Playing;
        st.position_seconds = 12.0;
        st.duration_seconds = 120.0;
    }

    let sb_prefs = SponsorBlockPreferences::default();
    let actions = ctrl.tick(true, true, &sb_prefs);
    assert!(actions.iter().any(|a| matches!(a, ControllerTickAction::AutoSkipped { .. })));
    assert_eq!(*mock.seeks.lock().unwrap(), vec![25.0]);

    // Simulate HTTP 403 expired stream error -> emits RefreshExpiredStream exactly once.
    {
        let mut st = mock.snap.lock().unwrap();
        st.status = PlaybackStatus::Error;
        st.last_error = Some("Stream playback failed: HTTP 403 Forbidden".into());
    }
    let recovery = ctrl.tick(true, true, &sb_prefs);
    assert!(recovery
        .iter()
        .any(|a| matches!(a, ControllerTickAction::RefreshExpiredStream { video_id, .. } if video_id == "ctrl_vid")));
    let second = ctrl.tick(true, true, &sb_prefs);
    assert!(!second
        .iter()
        .any(|a| matches!(a, ControllerTickAction::RefreshExpiredStream { .. })));
}

#[test]
fn download_planner_supports_video_only_audio_only_and_video_audio() {
    assert_eq!(sanitize_filename("Hello: World?/Test*", 40), "Hello_ World__Test_");

    let streams = ResolvedStreams {
        video_id: "d1".into(),
        video_url: "https://ex.com/v1080".into(),
        audio_url: Some("https://ex.com/a140".into()),
        video_format: None,
        audio_format: None,
        all_formats: vec![
            StreamFormat {
                itag: Some(18),
                url: "https://ex.com/mux360".into(),
                mime_type: "video/mp4; codecs=\"avc1, mp4a\"".into(),
                codec: Some("avc1, mp4a".into()),
                width: Some(640),
                height: Some(360),
                fps: Some(30),
                bitrate: Some(500_000),
                content_length: Some(1000),
                has_video: true,
                has_audio: true,
                quality_label: "360p".into(),
                audio_language: None,
                is_adaptive: false,
            },
            StreamFormat {
                itag: Some(137),
                url: "https://ex.com/v1080".into(),
                mime_type: "video/mp4; codecs=\"avc1\"".into(),
                codec: Some("avc1".into()),
                width: Some(1920),
                height: Some(1080),
                fps: Some(30),
                bitrate: Some(4_000_000),
                content_length: Some(5000),
                has_video: true,
                has_audio: false,
                quality_label: "1080p".into(),
                audio_language: None,
                is_adaptive: true,
            },
            StreamFormat {
                itag: Some(140),
                url: "https://ex.com/a140".into(),
                mime_type: "audio/mp4; codecs=\"mp4a.40.2\"".into(),
                codec: Some("mp4a.40.2".into()),
                width: None,
                height: None,
                fps: None,
                bitrate: Some(128_000),
                content_length: Some(800),
                has_video: false,
                has_audio: true,
                quality_label: "audio".into(),
                audio_language: Some("English".into()),
                is_adaptive: true,
            },
        ],
        captions: vec![],
        hls_manifest_url: None,
        user_agent: None,
        referer: None,
        client_name: None,
        resolved_at_unix: 0,
        expires_at_unix: None,
    };

    let vo = build_download_plan("My Video", "d1", &streams, DownloadMode::VideoOnly, QualityPreset::P1080).unwrap();
    assert_eq!(vo.primary_format.itag, Some(137));
    assert!(vo.secondary_audio.is_none());

    let ao = build_download_plan("My Video", "d1", &streams, DownloadMode::AudioOnly, QualityPreset::P1080).unwrap();
    assert_eq!(ao.primary_format.itag, Some(140));
    assert!(ao.secondary_audio.is_none());

    let va = build_download_plan("My Video", "d1", &streams, DownloadMode::VideoAndAudio, QualityPreset::P1080).unwrap();
    assert_eq!(va.primary_format.itag, Some(137));
    assert_eq!(va.secondary_audio.as_ref().unwrap().itag, Some(140));
}

#[test]
fn parses_stt_responses_and_proxy_routing() {
    use watchkitty::player::proxy::should_proxy_url;
    use watchkitty::stt::parse_transcription_response;

    assert_eq!(
        parse_transcription_response(r#"{"text": " Lakshmi Panchali "}"#).unwrap(),
        "Lakshmi Panchali"
    );
    assert_eq!(
        parse_transcription_response("  Rust programming  ").unwrap(),
        "Rust programming"
    );
    assert!(parse_transcription_response(r#"{"text": "   "}"#).is_err());
    assert!(parse_transcription_response(r#"{"error": {"message": "bad key"}}"#).is_err());
    assert!(parse_transcription_response("   ").is_err());

    assert!(should_proxy_url("https://rr1---sn-abc.googlevideo.com/videoplayback?itag=137"));
    assert!(should_proxy_url("https://www.youtube.com/api/timedtext?v=abc"));
    assert!(!should_proxy_url("https://example.com/file.mp4"));
}

#[test]
fn parses_chapters_and_chunked_range_headers() {
    use watchkitty::models::parse_chapters_from_description;
    use watchkitty::player::proxy::{parse_content_range_total, parse_range_start};

    let desc = r#"
Welcome to the video!
0:00 Intro
(02:15) - Setup & Build
1:03:20 Q&A
2:00:00 Beyond duration
"#;
    let chapters = parse_chapters_from_description(desc, Some(4000));
    assert_eq!(chapters.len(), 3);
    assert_eq!(chapters[0].title, "Intro");
    assert_eq!(chapters[0].start_seconds, 0.0);
    assert_eq!(chapters[1].title, "Setup & Build");
    assert_eq!(chapters[1].start_seconds, 135.0);
    assert_eq!(chapters[2].title, "Q&A");
    assert_eq!(chapters[2].start_seconds, 3800.0);

    // Fewer than 2 chapters rejected
    assert!(parse_chapters_from_description("0:00 Only one", Some(120)).is_empty());
    // Must begin near start (<15s)
    assert!(parse_chapters_from_description("1:00 Too late\n2:00 Next", Some(300)).is_empty());

    assert_eq!(parse_range_start(None), None);
    assert_eq!(parse_range_start(Some("bytes=0-")), Some((0, None)));
    assert_eq!(parse_range_start(Some("bytes=1024-2047")), Some((1024, Some(2047))));
    assert_eq!(parse_range_start(Some("invalid")), None);

    assert_eq!(
        parse_content_range_total("bytes 0-2097151/12345678"),
        Some((0, 2097151, 12345678))
    );
    assert_eq!(parse_content_range_total("bytes */1234"), None);
}
