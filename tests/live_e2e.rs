use watchkitty::adblock::AdblockService;
use watchkitty::cache::AppCache;
use watchkitty::config::DEFAULT_SPONSORBLOCK_API;
use watchkitty::models::QualityPreset;
use watchkitty::player::mpv::LibMpvPlayer;
use watchkitty::player::{LoadMediaRequest, MediaPlayer, PlaybackStatus};
use watchkitty::sponsorblock::api::SponsorBlockClient;
use watchkitty::sponsorblock::SponsorCategory;
use watchkitty::youtube::innertube::InnerTubeProvider;
use watchkitty::youtube::provider::YouTubeProvider;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// End-to-end live verification against YouTube InnerTube, SponsorBlock, and real `libmpv-2.dll`.
/// Run explicitly with:
/// `cargo test --test live_e2e -- --ignored --nocapture`
#[tokio::test]
#[ignore = "Requires live network access and real libmpv-2.dll playback"]
async fn live_search_extract_sponsorblock_and_real_mpv_playback() {
    let (maj, min) = LibMpvPlayer::client_api_version();
    println!("[LIVE] libmpv client API version: {maj}.{min}");
    assert_eq!(maj, 2, "Expected libmpv major API version 2");

    let cache = AppCache::new();
    let adblock = AdblockService::new(true);
    let provider = InnerTubeProvider::new(cache, adblock);

    // 1. Live YouTube search
    let results = provider
        .search("Big Buck Bunny 60fps Blender Foundation", CancellationToken::new())
        .await
        .expect("InnerTube search failed");
    println!(
        "[LIVE] Search returned {} videos, {} channels, {} playlists",
        results.videos.len(),
        results.channels.len(),
        results.playlists.len()
    );
    assert!(!results.videos.is_empty(), "Expected at least one video");
    let first = &results.videos[0];
    println!("[LIVE] First result: {} ({})", first.title, first.id);

    // 2. Live video metadata retrieval
    let details = provider
        .get_video_details(&first.id)
        .await
        .expect("get_video_details failed");
    println!(
        "[LIVE] Details: title='{}', author='{}', duration={:?}s, related={}, captions={}",
        details.title,
        details.channel_name,
        details.duration_seconds,
        details.related_videos.len(),
        details.captions.len()
    );

    // 3. Live stream URL extraction (video + audio)
    let streams = provider
        .resolve_streams(&first.id, QualityPreset::P720, false)
        .await
        .expect("resolve_streams failed");
    println!(
        "[LIVE] Resolved {} formats; selected video={:?}, separate_audio={}",
        streams.all_formats.len(),
        streams.video_format.as_ref().map(|f| f.display_label()),
        streams.audio_url.is_some()
    );

    // 4. Live SponsorBlock API call (k-anonymous hash prefix)
    let sb = SponsorBlockClient::new(DEFAULT_SPONSORBLOCK_API);
    let sb_segs = sb
        .fetch_segments("jNQXAC9IVRw", &[SponsorCategory::Sponsor, SponsorCategory::Intro, SponsorCategory::Outro])
        .await;
    println!("[LIVE] SponsorBlock query result for jNQXAC9IVRw: {:?}", sb_segs.as_ref().map(|s| s.len()));
    assert!(sb_segs.is_ok(), "SponsorBlock HTTP request failed: {:?}", sb_segs.err());

    // 5. Real libmpv playback verification (headless audio = null, real SW frame rendering!)
    let player = LibMpvPlayer::new(50.0, false, true).expect("Failed to create LibMpvPlayer");
    player.set_render_size(640, 360);
    player
        .load(LoadMediaRequest {
            video_url: streams.video_url.clone(),
            audio_url: streams.audio_url.clone(),
            subtitle_urls: vec![],
            start_seconds: 0.0,
            title: details.title.clone(),
            hwdec: false,
            user_agent: streams.user_agent.clone(),
            referer: streams.referer.clone(),
        })
        .expect("mpv load failed");

    let start = Instant::now();
    let mut max_pos = 0.0f64;
    let mut max_rev = 0u64;
    let mut dur = 0.0f64;
    let mut vw = 0u32;
    let mut vh = 0u32;
    let mut non_zero_rgb_pixels = 0usize;

    while start.elapsed() < Duration::from_secs(25) {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let snap = player.snapshot();
        dur = dur.max(snap.duration_seconds);
        max_pos = max_pos.max(snap.position_seconds);
        vw = vw.max(snap.video_width);
        vh = vh.max(snap.video_height);

        let fb = player.frame_buffer();
        let guard = fb.lock().unwrap();
        if guard.revision > max_rev {
            max_rev = guard.revision;
            non_zero_rgb_pixels = guard
                .rgba
                .chunks_exact(4)
                .filter(|px| px[0] > 5 || px[1] > 5 || px[2] > 5)
                .count();
        }
        drop(guard);

        if snap.status == PlaybackStatus::Error {
            panic!("libmpv playback entered Error state: {:?}", snap.last_error);
        }
        if max_pos >= 1.5 && max_rev > 0 && non_zero_rgb_pixels > 1000 && dur > 0.0 {
            println!(
                "[LIVE] Playback VERIFIED: pos={max_pos:.2}s dur={dur:.2}s video={vw}x{vh} frame_rev={max_rev} lit_pixels={non_zero_rgb_pixels} tracks={}",
                snap.tracks.len()
            );
            break;
        }
    }

    assert!(dur > 0.0, "Expected positive media duration from libmpv, got {dur}");
    assert!(max_pos >= 1.5, "Expected playback time to advance >= 1.5s, got {max_pos}");
    assert!(max_rev > 0, "Expected at least one decoded frame rendered by SW render context");
    assert!(
        non_zero_rgb_pixels > 1000,
        "Expected decoded non-black video pixels, got {non_zero_rgb_pixels}"
    );

    // 6. Test seek & pause & speed
    player.seek_absolute(10.0).expect("seek failed");
    player.set_paused(true).expect("pause failed");
    player.set_speed(1.5).expect("speed failed");
    tokio::time::sleep(Duration::from_millis(600)).await;
    let after = player.snapshot();
    println!(
        "[LIVE] After seek+pause+speed: status={:?} pos={:.2}s speed={:.2}",
        after.status, after.position_seconds, after.speed
    );
    assert_eq!(after.status, PlaybackStatus::Paused);
    assert!((after.speed - 1.5).abs() < 0.05);
    player.stop().expect("stop failed");
}

#[tokio::test]
#[ignore = "Requires live network access"]
async fn live_comments_suggestions_shorts_and_regression_videos() {
    let cache = AppCache::new();
    let adblock = AdblockService::new(true);
    let provider = InnerTubeProvider::new(cache, adblock);

    let suggestions = provider
        .get_search_suggestions("rust prog")
        .await
        .expect("get_search_suggestions failed");
    println!("[LIVE-V3] Suggestions ({}): {:?}", suggestions.len(), suggestions);
    assert!(!suggestions.is_empty(), "Expected search suggestions");

    let comments = provider
        .get_comments("aqz-KE-bpKQ")
        .await
        .expect("get_comments failed");
    println!(
        "[LIVE-V3] Comments ({}), first={:?}",
        comments.len(),
        comments.first().map(|c| (&c.author_name, c.text.chars().take(60).collect::<String>()))
    );
    assert!(!comments.is_empty(), "Expected comments on Big Buck Bunny");

    let shorts = provider
        .get_shorts_feed()
        .await
        .expect("get_shorts_feed failed");
    println!(
        "[LIVE-V3] Shorts ({}), first={:?}",
        shorts.len(),
        shorts.first().map(|v| (&v.id, &v.title, v.duration_seconds))
    );
    assert!(!shorts.is_empty(), "Expected Shorts feed items");

    // Verify both previously failing user videos still resolve and play via chunked proxy
    for vid in ["8msOPSbJUKo", "dsWdH8-U8u8"] {
        let streams = provider
            .resolve_streams(vid, QualityPreset::P1080, false)
            .await
            .unwrap_or_else(|e| panic!("resolve_streams failed for {vid}: {e}"));
        let player = LibMpvPlayer::new(0.0, false, true).expect("LibMpvPlayer::new failed");
        player.set_render_size(640, 360);
        player
            .load(LoadMediaRequest {
                video_url: streams.video_url.clone(),
                audio_url: streams.audio_url.clone(),
                subtitle_urls: vec![],
                start_seconds: 0.0,
                title: vid.to_string(),
                hwdec: false,
                user_agent: streams.user_agent.clone(),
                referer: streams.referer.clone(),
            })
            .expect("load failed");
        let start = Instant::now();
        let mut ok = false;
        while start.elapsed() < Duration::from_secs(20) {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let snap = player.snapshot();
            if snap.status == PlaybackStatus::Error {
                panic!("Regression video {vid} failed: {:?}", snap.last_error);
            }
            if snap.position_seconds >= 1.0 && snap.video_width > 0 {
                println!(
                    "[LIVE-V3] Regression {vid} OK: {}x{} pos={:.2}s tracks={}",
                    snap.video_width, snap.video_height, snap.position_seconds, snap.tracks.len()
                );
                ok = true;
                break;
            }
        }
        player.stop().ok();
        assert!(ok, "Timed out playing regression video {vid}");
    }
}
