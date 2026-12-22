use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;
use watchkitty_core::adblock::filters::download_filter_list;
use watchkitty_core::adblock::AdblockService;
use watchkitty_core::cache::AppCache;
use watchkitty_core::config::AppPaths;
use watchkitty_core::database::Database;
use watchkitty_core::downloader::{build_download_plan, execute_download};
use watchkitty_core::models::{
    DownloadMode, QualityPreset, SubscriptionEntry, UserPreferences, VideoSummary,
};
use watchkitty_core::sponsorblock::api::SponsorBlockClient;
use watchkitty_core::sponsorblock::{CategoryPreference, SponsorCategory};
use watchkitty_core::youtube::fetch_filtered_bytes;
use watchkitty_core::youtube::innertube::InnerTubeProvider;
use watchkitty_core::youtube::provider::YouTubeProvider;
use watchkitty_core::youtube::search::SearchCanceller;

struct CoreRuntime {
    rt: Runtime,
    db: Database,
    downloads_dir: PathBuf,
    cache: AppCache,
    adblock: AdblockService,
    provider: Arc<dyn YouTubeProvider>,
    http: reqwest::Client,
    sb_client: std::sync::Mutex<SponsorBlockClient>,
    search_canceller: SearchCanceller,
}

static CORE: OnceLock<CoreRuntime> = OnceLock::new();

#[derive(Serialize)]
struct Envelope<T: Serialize> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn ok_json<T: Serialize>(data: T) -> String {
    serde_json::to_string(&Envelope {
        ok: true,
        data: Some(data),
        error: None,
    })
    .unwrap_or_else(|e| err_json(&format!("JSON serialization error: {e}")))
}

fn err_json(msg: &str) -> String {
    serde_json::to_string(&Envelope::<()> {
        ok: false,
        data: None,
        error: Some(msg.to_string()),
    })
    .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_string())
}

fn get_string(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s)
        .map(|js| js.into())
        .map_err(|e| format!("Invalid JNI string: {e}"))
}

fn to_jstring(env: &JNIEnv, value: String) -> jstring {
    match env.new_string(value) {
        Ok(js) => js.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn with_core<F>(f: F) -> String
where
    F: FnOnce(&CoreRuntime) -> Result<String, String>,
{
    let Some(core) = CORE.get() else {
        return err_json("WatchkittyCore not initialized; call init() first");
    };
    match f(core) {
        Ok(json) => json,
        Err(e) => err_json(&e),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeInit(
    mut env: JNIEnv,
    _class: JClass,
    data_dir: JString,
    cache_dir: JString,
    downloads_dir: JString,
) -> jstring {
    let result = (|| -> Result<String, String> {
        if CORE.get().is_some() {
            return Ok(ok_json("already_initialized"));
        }
        let data = get_string(&mut env, &data_dir)?;
        let cache = get_string(&mut env, &cache_dir)?;
        let dl = get_string(&mut env, &downloads_dir)?;
        let paths = AppPaths::from_custom_dirs_with_downloads(
            PathBuf::from(data),
            PathBuf::from(cache),
            PathBuf::from(dl),
        );
        paths
            .ensure_dirs()
            .map_err(|e| format!("Failed creating app dirs: {e}"))?;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("Failed building Tokio runtime: {e}"))?;

        let (db, prefs, lists) = rt.block_on(async {
            let db = Database::connect(&paths.database_url())
                .await
                .map_err(|e| e.to_string())?;
            let prefs = db.load_preferences().await.map_err(|e| e.to_string())?;
            let lists = db.list_filter_lists().await.map_err(|e| e.to_string())?;
            Ok::<_, String>((db, prefs, lists))
        })?;

        let cache = AppCache::new();
        let adblock = AdblockService::new(prefs.adblock_enabled);
        adblock.reload_from_lists(&lists);
        let provider: Arc<dyn YouTubeProvider> =
            Arc::new(InnerTubeProvider::new(cache.clone(), adblock.clone()));
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .map_err(|e| e.to_string())?;
        let sb_client = std::sync::Mutex::new(SponsorBlockClient::new(prefs.sponsorblock_api_url));

        let _ = CORE.set(CoreRuntime {
            rt,
            db,
            downloads_dir: paths.downloads_dir,
            cache,
            adblock,
            provider,
            http,
            sb_client,
            search_canceller: SearchCanceller::new(),
        });
        Ok(ok_json("initialized"))
    })();

    to_jstring(&env, result.unwrap_or_else(|e| err_json(&e)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeSearch(
    mut env: JNIEnv,
    _class: JClass,
    query: JString,
) -> jstring {
    let q = match get_string(&mut env, &query) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let cancel = core.search_canceller.begin_new();
        let res = core
            .rt
            .block_on(core.provider.search(&q, cancel))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(res))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeCancelSearch(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(core) = CORE.get() {
        core.search_canceller.cancel_current();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeGetVideoDetails(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let details = core
            .rt
            .block_on(core.provider.get_video_details(&vid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(details))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeResolveStreams(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
    quality: JString,
    force_refresh: u8,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let q_str = match get_string(&mut env, &quality) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let preset = QualityPreset::parse(&q_str);
    let out = with_core(|core| {
        let streams = core
            .rt
            .block_on(
                core.provider
                    .resolve_streams(&vid, preset, force_refresh != 0),
            )
            .map_err(|e| e.to_string())?;
        Ok(ok_json(streams))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeDownloadMedia(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
    title: JString,
    channel_name: JString,
    mode: JString,
    quality: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let title_s = match get_string(&mut env, &title) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let ch_s = match get_string(&mut env, &channel_name) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let mode_s = match get_string(&mut env, &mode) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let q_s = match get_string(&mut env, &quality) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let dl_mode = DownloadMode::parse(&mode_s);
    let preset = QualityPreset::parse(&q_s);

    let out = with_core(|core| {
        let res = core.rt.block_on(async {
            let streams = core
                .provider
                .resolve_streams(&vid, preset, false)
                .await
                .map_err(|e| e.to_string())?;
            let plan = build_download_plan(&title_s, &vid, &streams, dl_mode, preset)
                .map_err(|e| e.to_string())?;
            let est = plan.primary_format.content_length.unwrap_or(0)
                + plan
                    .secondary_audio
                    .as_ref()
                    .and_then(|a| a.content_length)
                    .unwrap_or(0);
            let est_opt = if est > 0 { Some(est) } else { None };
            let init_path = core.downloads_dir.join(&plan.primary_filename);
            let row_id = core
                .db
                .create_download_record(
                    &vid,
                    &title_s,
                    &ch_s,
                    dl_mode,
                    &init_path.to_string_lossy(),
                    None,
                    est_opt,
                    "downloading",
                )
                .await
                .map_err(|e| e.to_string())?;

            // Do not call ffmpeg on Android; Kotlin muxes adaptive MP4+M4A natively via MediaMuxer.
            match execute_download(
                &core.downloads_dir,
                &plan,
                false,
                CancellationToken::new(),
                |_, _| {},
            )
            .await
            {
                Ok(done) => {
                    let status = if done.secondary_path.is_some() {
                        "needs_mux"
                    } else {
                        "completed"
                    };
                    let _ = core
                        .db
                        .update_download_status(
                            row_id,
                            done.bytes_downloaded,
                            done.total_bytes,
                            status,
                            None,
                            Some(&done.file_path.to_string_lossy()),
                            done.secondary_path
                                .as_deref()
                                .and_then(|p| p.to_str()),
                        )
                        .await;
                    Ok::<_, String>(serde_json::json!({
                        "id": row_id,
                        "file_path": done.file_path.to_string_lossy(),
                        "secondary_path": done.secondary_path.map(|p| p.to_string_lossy().to_string()),
                        "output_path": core.downloads_dir.join(&plan.output_filename).to_string_lossy(),
                        "bytes_downloaded": done.bytes_downloaded,
                        "mode": dl_mode.as_str(),
                    }))
                }
                Err(e) => {
                    let msg = e.to_string();
                    let _ = core
                        .db
                        .update_download_status(row_id, 0, est_opt, "failed", Some(&msg), None, None)
                        .await;
                    Err(msg)
                }
            }
        })?;
        Ok(ok_json(res))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeMarkDownloadMuxed(
    mut env: JNIEnv,
    _class: JClass,
    id: i64,
    output_path: JString,
    bytes: i64,
) -> jstring {
    let out_p = match get_string(&mut env, &output_path) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.update_download_status(
                id,
                bytes.max(0) as u64,
                None,
                "completed",
                None,
                Some(&out_p),
                None,
            ))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeListDownloads(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let list = core
            .rt
            .block_on(core.db.list_downloads())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(list))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeDeleteDownload(
    env: JNIEnv,
    _class: JClass,
    id: i64,
) -> jstring {
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.delete_download(id))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeGetChannelDetails(
    mut env: JNIEnv,
    _class: JClass,
    channel_id: JString,
) -> jstring {
    let cid = match get_string(&mut env, &channel_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let ch = core
            .rt
            .block_on(core.provider.get_channel_details(&cid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(ch))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeGetPlaylistDetails(
    mut env: JNIEnv,
    _class: JClass,
    playlist_id: JString,
) -> jstring {
    let pid = match get_string(&mut env, &playlist_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let pl = core
            .rt
            .block_on(core.provider.get_playlist_details(&pid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(pl))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeFetchSponsorSegments(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let segs = core.rt.block_on(async {
            if let Some(cached) = core.cache.sponsor_segments.get(&vid).await {
                return Ok::<_, String>(cached);
            }
            let sb_prefs = core
                .db
                .load_sponsorblock_prefs()
                .await
                .map_err(|e| e.to_string())?;
            let enabled = sb_prefs.enabled_categories();
            let client = core
                .sb_client
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let segs = client
                .fetch_segments(&vid, &enabled)
                .await
                .map_err(|e| e.to_string())?;
            core.cache
                .sponsor_segments
                .insert(vid.clone(), segs.clone())
                .await;
            Ok(segs)
        })?;
        Ok(ok_json(segs))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeSubmitSponsorSegment(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
    start_sec: f64,
    end_sec: f64,
    category: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let cat_str = match get_string(&mut env, &category) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let Some(cat) = SponsorCategory::from_api_name(&cat_str) else {
        return to_jstring(&env, err_json("Invalid SponsorBlock category"));
    };
    let out = with_core(|core| {
        let res = core.rt.block_on(async {
            let prefs = core.db.load_preferences().await.map_err(|e| e.to_string())?;
            let client = core
                .sb_client
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            client
                .submit_segment(&vid, &prefs.sponsorblock_user_id, start_sec, end_sec, cat)
                .await
                .map_err(|e| e.to_string())
        })?;
        Ok(ok_json(res))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeRecordWatch(
    mut env: JNIEnv,
    _class: JClass,
    video_json: JString,
    position_sec: f64,
) -> jstring {
    let json = match get_string(&mut env, &video_json) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let video: VideoSummary = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(e) => return to_jstring(&env, err_json(&e.to_string())),
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.record_watch(&video, position_sec))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeListHistory(
    env: JNIEnv,
    _class: JClass,
    limit: i64,
) -> jstring {
    let out = with_core(|core| {
        let list = core
            .rt
            .block_on(core.db.list_history(limit.max(1)))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(list))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeRemoveHistoryItem(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.remove_history_item(&vid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeClearHistory(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.clear_history())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeSaveVideo(
    mut env: JNIEnv,
    _class: JClass,
    video_json: JString,
) -> jstring {
    let json = match get_string(&mut env, &video_json) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let video: VideoSummary = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(e) => return to_jstring(&env, err_json(&e.to_string())),
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.save_video(&video))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeUnsaveVideo(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.unsave_video(&vid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeListSavedVideos(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let list = core
            .rt
            .block_on(core.db.list_saved_videos())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(list))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeAddSubscription(
    mut env: JNIEnv,
    _class: JClass,
    sub_json: JString,
) -> jstring {
    let json = match get_string(&mut env, &sub_json) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let mut sub: SubscriptionEntry = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(e) => return to_jstring(&env, err_json(&e.to_string())),
    };
    if sub.subscribed_at.is_empty() {
        sub.subscribed_at = chrono::Utc::now().to_rfc3339();
    }
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.add_subscription(&sub))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeRemoveSubscription(
    mut env: JNIEnv,
    _class: JClass,
    channel_id: JString,
) -> jstring {
    let cid = match get_string(&mut env, &channel_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.remove_subscription(&cid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeListSubscriptions(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let list = core
            .rt
            .block_on(core.db.list_subscriptions())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(list))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeSaveProgress(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
    position_sec: f64,
    duration_sec: f64,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let dur = if duration_sec > 0.0 {
        Some(duration_sec)
    } else {
        None
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.save_progress(&vid, position_sec, dur))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeGetProgress(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let p = core
            .rt
            .block_on(core.db.get_progress(&vid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(p))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeLoadPreferences(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let prefs = core
            .rt
            .block_on(core.db.load_preferences())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(prefs))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeSavePreferences(
    mut env: JNIEnv,
    _class: JClass,
    prefs_json: JString,
) -> jstring {
    let json = match get_string(&mut env, &prefs_json) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let prefs: UserPreferences = match serde_json::from_str(&json) {
        Ok(p) => p,
        Err(e) => return to_jstring(&env, err_json(&e.to_string())),
    };
    let out = with_core(|core| {
        core.adblock.set_enabled(prefs.adblock_enabled);
        core.sb_client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_base_url(prefs.sponsorblock_api_url.clone());
        core.rt
            .block_on(core.db.save_preferences(&prefs))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeLoadSponsorBlockPrefs(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let prefs = core
            .rt
            .block_on(core.db.load_sponsorblock_prefs())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(prefs))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeSaveSponsorBlockCategory(
    mut env: JNIEnv,
    _class: JClass,
    category: JString,
    enabled: u8,
    auto_skip: u8,
) -> jstring {
    let cat_str = match get_string(&mut env, &category) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let Some(cat) = SponsorCategory::from_api_name(&cat_str) else {
        return to_jstring(&env, err_json("Invalid SponsorBlock category"));
    };
    let out = with_core(|core| {
        core.rt
            .block_on(core.db.save_sponsorblock_category(
                cat,
                CategoryPreference {
                    enabled: enabled != 0,
                    auto_skip: auto_skip != 0,
                },
            ))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(true))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeListFilterLists(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let lists = core
            .rt
            .block_on(core.db.list_filter_lists())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(lists))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeSetFilterListEnabled(
    env: JNIEnv,
    _class: JClass,
    id: i64,
    enabled: u8,
) -> jstring {
    let out = with_core(|core| {
        let lists = core.rt.block_on(async {
            core.db
                .set_filter_list_enabled(id, enabled != 0)
                .await
                .map_err(|e| e.to_string())?;
            let lists = core.db.list_filter_lists().await.map_err(|e| e.to_string())?;
            core.adblock.reload_from_lists(&lists);
            Ok::<_, String>(lists)
        })?;
        Ok(ok_json(lists))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeAddFilterList(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    url: JString,
) -> jstring {
    let name_s = match get_string(&mut env, &name) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let url_s = match get_string(&mut env, &url) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let lists = core.rt.block_on(async {
            core.db
                .add_filter_list(&name_s, Some(&url_s), "", true)
                .await
                .map_err(|e| e.to_string())?;
            core.db.list_filter_lists().await.map_err(|e| e.to_string())
        })?;
        Ok(ok_json(lists))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeUpdateFilterListRules(
    mut env: JNIEnv,
    _class: JClass,
    id: i64,
    rules_text: JString,
) -> jstring {
    let rules = match get_string(&mut env, &rules_text) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let lists = core.rt.block_on(async {
            core.db
                .update_filter_list_rules(id, &rules)
                .await
                .map_err(|e| e.to_string())?;
            let lists = core.db.list_filter_lists().await.map_err(|e| e.to_string())?;
            core.adblock.reload_from_lists(&lists);
            Ok::<_, String>(lists)
        })?;
        Ok(ok_json(lists))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeDeleteFilterList(
    env: JNIEnv,
    _class: JClass,
    id: i64,
) -> jstring {
    let out = with_core(|core| {
        let lists = core.rt.block_on(async {
            core.db
                .delete_filter_list(id)
                .await
                .map_err(|e| e.to_string())?;
            let lists = core.db.list_filter_lists().await.map_err(|e| e.to_string())?;
            core.adblock.reload_from_lists(&lists);
            Ok::<_, String>(lists)
        })?;
        Ok(ok_json(lists))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeRefreshFilterList(
    mut env: JNIEnv,
    _class: JClass,
    id: i64,
    name: JString,
    url: JString,
) -> jstring {
    let name_s = match get_string(&mut env, &name) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let url_s = match get_string(&mut env, &url) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let lists = core.rt.block_on(async {
            let text = download_filter_list(&name_s, &url_s)
                .await
                .map_err(|e| e.to_string())?;
            core.db
                .update_filter_list_rules(id, &text)
                .await
                .map_err(|e| e.to_string())?;
            let lists = core.db.list_filter_lists().await.map_err(|e| e.to_string())?;
            core.adblock.reload_from_lists(&lists);
            Ok::<_, String>(lists)
        })?;
        Ok(ok_json(lists))
    });
    to_jstring(&env, out)
}

#[derive(Serialize)]
struct StatsJson {
    enabled: bool,
    loaded_lists: usize,
    loaded_rules: usize,
    checked_requests: u64,
    blocked_requests: u64,
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeAdblockStats(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let s = core.adblock.stats();
        Ok(ok_json(StatsJson {
            enabled: s.enabled,
            loaded_lists: s.loaded_lists,
            loaded_rules: s.loaded_rules,
            checked_requests: s.checked_requests,
            blocked_requests: s.blocked_requests,
        }))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeCheckNetworkRequest(
    mut env: JNIEnv,
    _class: JClass,
    url: JString,
    source_url: JString,
    resource_type: JString,
) -> jstring {
    let u = match get_string(&mut env, &url) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let s = match get_string(&mut env, &source_url) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let rt = match get_string(&mut env, &resource_type) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let hint = if rt.is_empty() { None } else { Some(rt.as_str()) };
        let dec = core.adblock.check_request(&u, &s, hint);
        Ok(ok_json(dec.blocked))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeGetComments(
    mut env: JNIEnv,
    _class: JClass,
    video_id: JString,
) -> jstring {
    let vid = match get_string(&mut env, &video_id) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let list = core
            .rt
            .block_on(core.provider.get_comments(&vid))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(list))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeGetSearchSuggestions(
    mut env: JNIEnv,
    _class: JClass,
    query: JString,
) -> jstring {
    let q = match get_string(&mut env, &query) {
        Ok(s) => s,
        Err(e) => return to_jstring(&env, err_json(&e)),
    };
    let out = with_core(|core| {
        let list = core
            .rt
            .block_on(core.provider.get_search_suggestions(&q))
            .map_err(|e| e.to_string())?;
        Ok(ok_json(list))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeGetShortsFeed(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let out = with_core(|core| {
        let list = core
            .rt
            .block_on(core.provider.get_shorts_feed())
            .map_err(|e| e.to_string())?;
        Ok(ok_json(list))
    });
    to_jstring(&env, out)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_watchkitty_app_WatchkittyCore_nativeFetchImageBytes<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    url: JString<'local>,
) -> jni::sys::jbyteArray {
    let u = match get_string(&mut env, &url) {
        Ok(s) => s,
        Err(_) => return std::ptr::null_mut(),
    };
    let Some(core) = CORE.get() else {
        return std::ptr::null_mut();
    };
    let bytes = core.rt.block_on(async {
        if let Some(cached) = core.cache.thumbnails.get(&u).await {
            return Some(cached);
        }
        let fetched = fetch_filtered_bytes(
            &core.http,
            &core.adblock,
            &u,
            "https://www.youtube.com/",
            Some("image"),
        )
        .await
        .ok()?;
        core.cache.thumbnails.insert(u, fetched.clone()).await;
        Some(fetched)
    });
    match bytes {
        Some(b) => match env.byte_array_from_slice(&b) {
            Ok(arr) => arr.into_raw(),
            Err(_) => std::ptr::null_mut(),
        },
        None => std::ptr::null_mut(),
    }
}
