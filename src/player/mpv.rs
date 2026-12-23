use crate::player::{
    FrameBuffer, LoadMediaRequest, MediaPlayer, PlaybackStatus, PlayerError, PlayerSnapshot,
    TrackInfo, TrackType,
};
use libmpv2::Mpv;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, error, info, warn};

enum PlayerCmd {
    Load(LoadMediaRequest),
    SetPaused(bool),
    TogglePause,
    Stop,
    SeekAbsolute(f64),
    SeekRelative(f64),
    SetVolume(f64),
    SetMuted(bool),
    SetSpeed(f64),
    SetAudioTrack(i64),
    SetSubTrack(Option<i64>),
    SetHwdec(bool),
    SetVideoEnabled(bool),
    AddExternalAudio(String),
    AddExternalSubtitle {
        url: String,
        title: Option<String>,
        lang: Option<String>,
    },
    Shutdown,
}

/// Real `libmpv2` backend using a dedicated worker thread and libmpv's `MPV_RENDER_API_TYPE_SW`
/// software render context into a shared `rgb0` frame buffer displayed by Iced's wgpu shader.
///
/// Hardware decoding (`hwdec=auto-copy`) remains supported when available on the host system,
/// copying decoded frames back into the CPU buffer for seamless UI compositing.
pub struct LibMpvPlayer {
    tx: mpsc::Sender<PlayerCmd>,
    snapshot: Arc<Mutex<PlayerSnapshot>>,
    frames: FrameBuffer,
    target_width: Arc<AtomicU32>,
    target_height: Arc<AtomicU32>,
    _thread: Option<thread::JoinHandle<()>>,
}

struct SwRenderContext {
    ctx: *mut libmpv2_sys::mpv_render_context,
    dirty: Arc<AtomicBool>,
    callback_ctx: *mut Arc<AtomicBool>,
}

impl SwRenderContext {
    fn create(mpv: &Mpv) -> Result<Self, PlayerError> {
        let dirty = Arc::new(AtomicBool::new(false));
        let callback_ctx = Box::into_raw(Box::new(Arc::clone(&dirty)));

        let mut params = [
            libmpv2_sys::mpv_render_param {
                type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_API_TYPE,
                data: libmpv2_sys::MPV_RENDER_API_TYPE_SW.as_ptr() as *mut c_void,
            },
            libmpv2_sys::mpv_render_param {
                type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];

        let mut render_ctx: *mut libmpv2_sys::mpv_render_context = ptr::null_mut();
        let rc = unsafe {
            libmpv2_sys::mpv_render_context_create(
                &mut render_ctx,
                mpv.ctx.as_ptr(),
                params.as_mut_ptr(),
            )
        };
        if rc < 0 || render_ctx.is_null() {
            unsafe {
                drop(Box::from_raw(callback_ctx));
            }
            return Err(PlayerError::Init(format!(
                "mpv_render_context_create (SW) failed with error code {rc}"
            )));
        }

        unsafe {
            libmpv2_sys::mpv_render_context_set_update_callback(
                render_ctx,
                Some(render_update_cb),
                callback_ctx as *mut c_void,
            );
        }

        Ok(Self {
            ctx: render_ctx,
            dirty,
            callback_ctx,
        })
    }

    fn has_new_frame(&self) -> bool {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return false;
        }
        let flags = unsafe { libmpv2_sys::mpv_render_context_update(self.ctx) };
        (flags & libmpv2_sys::mpv_render_update_flag_MPV_RENDER_UPDATE_FRAME as u64) != 0
    }

    fn render_into(&self, width: u32, height: u32, buf: &mut [u8]) -> Result<(), i32> {
        let mut size: [c_int; 2] = [width as c_int, height as c_int];
        let fmt = b"rgb0\0";
        let mut stride: usize = (width as usize) * 4;
        let mut params = [
            libmpv2_sys::mpv_render_param {
                type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_SIZE,
                data: size.as_mut_ptr() as *mut c_void,
            },
            libmpv2_sys::mpv_render_param {
                type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_FORMAT,
                data: fmt.as_ptr() as *mut c_void,
            },
            libmpv2_sys::mpv_render_param {
                type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_STRIDE,
                data: &mut stride as *mut usize as *mut c_void,
            },
            libmpv2_sys::mpv_render_param {
                type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_SW_POINTER,
                data: buf.as_mut_ptr() as *mut c_void,
            },
            libmpv2_sys::mpv_render_param {
                type_: libmpv2_sys::mpv_render_param_type_MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];

        let rc = unsafe { libmpv2_sys::mpv_render_context_render(self.ctx, params.as_mut_ptr()) };
        if rc < 0 { Err(rc) } else { Ok(()) }
    }
}

impl Drop for SwRenderContext {
    fn drop(&mut self) {
        unsafe {
            libmpv2_sys::mpv_render_context_set_update_callback(self.ctx, None, ptr::null_mut());
            libmpv2_sys::mpv_render_context_free(self.ctx);
            drop(Box::from_raw(self.callback_ctx));
        }
    }
}

unsafe extern "C" fn render_update_cb(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let flag = unsafe { &*(ctx as *const Arc<AtomicBool>) };
    flag.store(true, Ordering::Release);
}

impl LibMpvPlayer {
    /// Spawn a new `libmpv` player backend on a dedicated thread.
    /// Set `headless` to true in automated tests where no audio device may be needed.
    pub fn new(initial_volume: f64, initial_hwdec: bool, headless: bool) -> Result<Self, PlayerError> {
        let (tx, rx) = mpsc::channel::<PlayerCmd>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), PlayerError>>(1);
        let snapshot = Arc::new(Mutex::new(PlayerSnapshot {
            volume: initial_volume.clamp(0.0, 130.0),
            ..Default::default()
        }));
        let frames = Arc::new(Mutex::new(crate::player::SharedVideoFrame::default()));
        let target_width = Arc::new(AtomicU32::new(960));
        let target_height = Arc::new(AtomicU32::new(540));

        let snap_clone = Arc::clone(&snapshot);
        let frames_clone = Arc::clone(&frames);
        let tw_clone = Arc::clone(&target_width);
        let th_clone = Arc::clone(&target_height);

        let handle = thread::Builder::new()
            .name("watchkitty-libmpv".to_string())
            .spawn(move || {
                run_mpv_thread(
                    rx,
                    ready_tx,
                    snap_clone,
                    frames_clone,
                    tw_clone,
                    th_clone,
                    initial_volume,
                    initial_hwdec,
                    headless,
                );
            })
            .map_err(|e| PlayerError::Init(format!("Failed to spawn mpv thread: {e}")))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx,
                snapshot,
                frames,
                target_width,
                target_height,
                _thread: Some(handle),
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(PlayerError::Init(
                "libmpv thread exited before signaling readiness".to_string(),
            )),
        }
    }

    fn send(&self, cmd: PlayerCmd) -> Result<(), PlayerError> {
        self.tx.send(cmd).map_err(|_| PlayerError::Disconnected)
    }

    /// Return the linked runtime `libmpv` client API version `(major, minor)`.
    pub fn client_api_version() -> (u32, u32) {
        let v = unsafe { libmpv2_sys::mpv_client_api_version() };
        (((v >> 16) & 0xFFFF) as u32, (v & 0xFFFF) as u32)
    }
}

impl Drop for LibMpvPlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(PlayerCmd::Shutdown);
        if let Some(h) = self._thread.take() {
            let _ = h.join();
        }
    }
}

impl MediaPlayer for LibMpvPlayer {
    fn load(&self, req: LoadMediaRequest) -> Result<(), PlayerError> {
        self.send(PlayerCmd::Load(req))
    }

    fn set_paused(&self, paused: bool) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetPaused(paused))
    }

    fn toggle_pause(&self) -> Result<(), PlayerError> {
        self.send(PlayerCmd::TogglePause)
    }

    fn stop(&self) -> Result<(), PlayerError> {
        self.send(PlayerCmd::Stop)
    }

    fn seek_absolute(&self, seconds: f64) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SeekAbsolute(seconds))
    }

    fn seek_relative(&self, delta_seconds: f64) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SeekRelative(delta_seconds))
    }

    fn set_volume(&self, volume: f64) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetVolume(volume))
    }

    fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetMuted(muted))
    }

    fn set_speed(&self, speed: f64) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetSpeed(speed))
    }

    fn set_audio_track(&self, track_id: i64) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetAudioTrack(track_id))
    }

    fn set_sub_track(&self, track_id: Option<i64>) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetSubTrack(track_id))
    }

    fn set_hwdec(&self, enabled: bool) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetHwdec(enabled))
    }

    fn set_video_enabled(&self, enabled: bool) -> Result<(), PlayerError> {
        self.send(PlayerCmd::SetVideoEnabled(enabled))
    }

    fn add_external_audio(&self, url: &str) -> Result<(), PlayerError> {
        self.send(PlayerCmd::AddExternalAudio(url.to_string()))
    }

    fn add_external_subtitle(
        &self,
        url: &str,
        title: Option<&str>,
        lang: Option<&str>,
    ) -> Result<(), PlayerError> {
        self.send(PlayerCmd::AddExternalSubtitle {
            url: url.to_string(),
            title: title.map(str::to_string),
            lang: lang.map(str::to_string),
        })
    }

    fn set_render_size(&self, width: u32, height: u32) {
        let w = width.clamp(160, 1920);
        let h = height.clamp(90, 1080);
        self.target_width.store(w, Ordering::Relaxed);
        self.target_height.store(h, Ordering::Relaxed);
    }

    fn snapshot(&self) -> PlayerSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn frame_buffer(&self) -> FrameBuffer {
        Arc::clone(&self.frames)
    }
}

#[allow(clippy::too_many_arguments)]
fn run_mpv_thread(
    rx: mpsc::Receiver<PlayerCmd>,
    ready_tx: mpsc::SyncSender<Result<(), PlayerError>>,
    snapshot: Arc<Mutex<PlayerSnapshot>>,
    frames: FrameBuffer,
    target_width: Arc<AtomicU32>,
    target_height: Arc<AtomicU32>,
    initial_volume: f64,
    initial_hwdec: bool,
    headless: bool,
) {
    let mpv = match Mpv::with_initializer(|init| {
        init.set_option("vo", "libmpv")?;
        init.set_option("idle", "yes")?;
        init.set_option("keep-open", "yes")?;
        init.set_option("ytdl", "no")?;
        init.set_option("osc", "no")?;
        init.set_option("osd-level", 0i64)?;
        init.set_option("cache", "yes")?;
        init.set_option("cache-secs", 120i64)?;
        init.set_option("demuxer-readahead-secs", 60i64)?;
        init.set_option("demuxer-max-bytes", "128MiB")?;
        init.set_option("demuxer-max-back-bytes", "64MiB")?;
        init.set_option("stream-buffer-size", "4MiB")?;
        init.set_option("force-seekable", "yes")?;
        init.set_option("hwdec", if initial_hwdec { "auto-copy" } else { "no" })?;
        init.set_option("volume", initial_volume.clamp(0.0, 130.0))?;
        init.set_option("network-timeout", 20i64)?;
        init.set_option(
            "user-agent",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
        )?;
        init.set_option("referrer", "https://www.youtube.com/")?;
        if headless {
            init.set_option("ao", "null")?;
        }
        Ok(())
    }) {
        Ok(m) => m,
        Err(e) => {
            let _ = ready_tx.send(Err(PlayerError::Init(e.to_string())));
            return;
        }
    };

    // Request libmpv warning/error log messages for structured diagnostics.
    let log_level = CString::new("warn").ok();
    if let Some(level) = log_level {
        unsafe {
            libmpv2_sys::mpv_request_log_messages(mpv.ctx.as_ptr(), level.as_ptr());
        }
    }

    let render_ctx = match SwRenderContext::create(&mpv) {
        Ok(r) => r,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    info!("libmpv player initialized with SW render context");
    let _ = ready_tx.send(Ok(()));

    let stream_proxy = match crate::player::proxy::LocalStreamProxy::start(None) {
        Ok(p) => Some(p),
        Err(e) => {
            warn!(error = %e, "Falling back to direct libmpv HTTP (no loopback proxy)");
            None
        }
    };

    let mut pending_audio: Option<String> = None;
    let mut pending_subs: Vec<String> = Vec::new();
    let mut pending_seek: Option<f64> = None;
    let mut last_poll = Instant::now();
    let mut last_render = Instant::now();
    let mut render_scratch: Vec<u8> = Vec::new();
    let mut frame_revision: u64 = 0;

    loop {
        // 1. Drain all queued commands promptly.
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                PlayerCmd::Load(req) => {
                    info!(
                        title = %req.title,
                        separate_audio = req.audio_url.is_some(),
                        start = req.start_seconds,
                        "Loading media into libmpv"
                    );
                    let _ = mpv.set_property("hwdec", if req.hwdec { "auto-copy" } else { "no" });
                    let _ = mpv.set_property("force-media-title", req.title.as_str());
                    let effective_video_url = if let Some(ref p) = stream_proxy {
                        if crate::player::proxy::should_proxy_url(&req.video_url) {
                            p.register_url(
                                &req.video_url,
                                req.user_agent.as_deref(),
                                req.referer.as_deref(),
                            )
                        } else {
                            req.video_url.clone()
                        }
                    } else {
                        req.video_url.clone()
                    };
                    let ua_clone = req.user_agent.clone();
                    let ref_clone = req.referer.clone();
                    pending_audio = req.audio_url.map(|au| {
                        if let Some(ref p) = stream_proxy {
                            if crate::player::proxy::should_proxy_url(&au) {
                                return p.register_url(
                                    &au,
                                    ua_clone.as_deref(),
                                    ref_clone.as_deref(),
                                );
                            }
                        }
                        au
                    });
                    pending_subs = req.subtitle_urls;
                    pending_seek = if req.start_seconds > 1.0 {
                        Some(req.start_seconds)
                    } else {
                        None
                    };
                    if let Err(e) = mpv.command("loadfile", &[&effective_video_url, "replace"]) {
                        let msg = format!("loadfile failed: {e}");
                        error!("{msg}");
                        let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                        s.status = PlaybackStatus::Error;
                        s.last_error = Some(msg);
                    } else {
                        let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                        s.status = PlaybackStatus::Loading;
                        s.position_seconds = 0.0;
                        s.duration_seconds = 0.0;
                        s.buffered_seconds = 0.0;
                        s.last_error = None;
                        s.end_of_file_reason = None;
                        s.tracks.clear();
                    }
                    let _ = mpv.set_property("pause", false);
                }
                PlayerCmd::SetPaused(p) => {
                    let _ = mpv.set_property("pause", p);
                }
                PlayerCmd::TogglePause => {
                    let cur: bool = mpv.get_property("pause").unwrap_or(false);
                    let _ = mpv.set_property("pause", !cur);
                }
                PlayerCmd::Stop => {
                    pending_audio = None;
                    pending_subs.clear();
                    pending_seek = None;
                    let _ = mpv.command("stop", &[]);
                    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    s.status = PlaybackStatus::Idle;
                    s.position_seconds = 0.0;
                    s.duration_seconds = 0.0;
                    s.buffered_seconds = 0.0;
                    s.tracks.clear();
                }
                PlayerCmd::SeekAbsolute(secs) => {
                    let target = format!("{:.3}", secs.max(0.0));
                    let _ = mpv.command("seek", &[&target, "absolute"]);
                }
                PlayerCmd::SeekRelative(delta) => {
                    let d = format!("{delta:.3}");
                    let _ = mpv.command("seek", &[&d, "relative"]);
                }
                PlayerCmd::SetVolume(vol) => {
                    let v = vol.clamp(0.0, 130.0);
                    let _ = mpv.set_property("volume", v);
                    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    s.volume = v;
                }
                PlayerCmd::SetMuted(muted) => {
                    let _ = mpv.set_property("mute", muted);
                    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    s.muted = muted;
                }
                PlayerCmd::SetSpeed(speed) => {
                    let sp = speed.clamp(0.25, 4.0);
                    let _ = mpv.set_property("speed", sp);
                    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    s.speed = sp;
                }
                PlayerCmd::SetAudioTrack(id) => {
                    let _ = mpv.set_property("aid", id);
                }
                PlayerCmd::SetSubTrack(Some(id)) => {
                    let _ = mpv.set_property("sid", id);
                }
                PlayerCmd::SetSubTrack(None) => {
                    let _ = mpv.set_property("sid", "no");
                }
                PlayerCmd::SetHwdec(enabled) => {
                    let _ = mpv.set_property("hwdec", if enabled { "auto-copy" } else { "no" });
                }
                PlayerCmd::SetVideoEnabled(enabled) => {
                    let _ = mpv.set_property("vid", if enabled { "auto" } else { "no" });
                }
                PlayerCmd::AddExternalAudio(url) => {
                    if let Err(e) = mpv.command("audio-add", &[&url, "select", "External Audio"]) {
                        warn!(error = %e, "Failed to attach external audio stream");
                    }
                }
                PlayerCmd::AddExternalSubtitle { url, title, lang } => {
                    let t = title.unwrap_or_else(|| "Subtitle".to_string());
                    let l = lang.unwrap_or_else(|| "und".to_string());
                    if let Err(e) = mpv.command("sub-add", &[&url, "select", &t, &l]) {
                        warn!(error = %e, "Failed to attach subtitle track");
                    }
                }
                PlayerCmd::Shutdown => {
                    info!("Shutting down libmpv thread");
                    drop(render_ctx);
                    drop(mpv);
                    return;
                }
            }
        }

        // 2. Drain mpv core events with a short wait so CPU stays idle when nothing happens.
        loop {
            let ev = unsafe { libmpv2_sys::mpv_wait_event(mpv.ctx.as_ptr(), 0.008) };
            if ev.is_null() {
                break;
            }
            let event = unsafe { &*ev };
            match event.event_id {
                libmpv2_sys::mpv_event_id_MPV_EVENT_NONE => break,
                libmpv2_sys::mpv_event_id_MPV_EVENT_FILE_LOADED => {
                    debug!("mpv FILE_LOADED");
                    if let Some(audio_url) = pending_audio.take() {
                        if let Err(e) =
                            mpv.command("audio-add", &[&audio_url, "select", "External Audio"])
                        {
                            warn!(error = %e, "audio-add failed on FILE_LOADED");
                        }
                    }
                    // Add up to 6 subtitle tracks automatically so user can pick from UI.
                    for sub_url in pending_subs.drain(..).take(6) {
                        let _ = mpv.command("sub-add", &[&sub_url, "auto"]);
                    }
                    if let Some(start) = pending_seek.take() {
                        let target = format!("{start:.3}");
                        let _ = mpv.command("seek", &[&target, "absolute"]);
                    }
                    refresh_snapshot(&mpv, &snapshot);
                }
                libmpv2_sys::mpv_event_id_MPV_EVENT_END_FILE => {
                    if !event.data.is_null() {
                        let end = unsafe { &*(event.data as *const libmpv2_sys::mpv_event_end_file) };
                        let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                        match end.reason {
                            libmpv2_sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR => {
                                let err_str = unsafe {
                                    let p = libmpv2_sys::mpv_error_string(end.error);
                                    if p.is_null() {
                                        format!("mpv error {}", end.error)
                                    } else {
                                        CStr::from_ptr(p).to_string_lossy().into_owned()
                                    }
                                };
                                warn!(error = %err_str, "mpv END_FILE with error");
                                s.status = PlaybackStatus::Error;
                                let detail = s.last_error.take();
                                s.last_error = Some(match detail {
                                    Some(d) => format!("Stream playback failed: {err_str} ({d})"),
                                    None => format!("Stream playback failed: {err_str}"),
                                });
                                s.end_of_file_reason = Some("error".to_string());
                            }
                            libmpv2_sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF => {
                                s.status = PlaybackStatus::Ended;
                                s.end_of_file_reason = Some("eof".to_string());
                            }
                            _ => {
                                s.end_of_file_reason = Some("stop".to_string());
                            }
                        }
                    }
                }
                libmpv2_sys::mpv_event_id_MPV_EVENT_LOG_MESSAGE => {
                    if !event.data.is_null() {
                        let log = unsafe { &*(event.data as *const libmpv2_sys::mpv_event_log_message) };
                        let text = cstr_to_string(log.text);
                        let prefix = cstr_to_string(log.prefix);
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            if log.log_level
                                <= libmpv2_sys::mpv_log_level_MPV_LOG_LEVEL_ERROR
                            {
                                warn!(component = %prefix, "libmpv: {trimmed}");
                                // Capture HTTP/TLS errors early so END_FILE preserves the real root cause.
                                if trimmed.contains("HTTP error")
                                    || trimmed.contains("403")
                                    || trimmed.contains("410")
                                    || trimmed.contains("404")
                                    || trimmed.contains("Forbidden")
                                    || trimmed.contains("TLS")
                                    || trimmed.contains("SSL")
                                {
                                    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                                    if s.last_error.is_none() {
                                        s.last_error = Some(trimmed.to_string());
                                    }
                                }
                            } else {
                                debug!(component = %prefix, "libmpv: {trimmed}");
                            }
                        }
                    }
                }
                libmpv2_sys::mpv_event_id_MPV_EVENT_SHUTDOWN => return,
                _ => {}
            }
        }

        // 3. Render updated video frame (cap at ~60fps to avoid wasting CPU).
        if last_render.elapsed() >= Duration::from_millis(16) && render_ctx.has_new_frame() {
            let w = target_width.load(Ordering::Relaxed);
            let h = target_height.load(Ordering::Relaxed);
            let needed = (w as usize) * (h as usize) * 4;
            if render_scratch.len() != needed {
                render_scratch.resize(needed, 0);
            }
            if render_ctx.render_into(w, h, &mut render_scratch).is_ok() {
                frame_revision = frame_revision.wrapping_add(1);
                let mut fb = frames.lock().unwrap_or_else(|e| e.into_inner());
                fb.width = w;
                fb.height = h;
                fb.revision = frame_revision;
                if fb.rgba.len() != needed {
                    fb.rgba.resize(needed, 0);
                }
                fb.rgba.copy_from_slice(&render_scratch);
                last_render = Instant::now();
            }
        }

        // 4. Periodically refresh properties snapshot (~150ms).
        if last_poll.elapsed() >= Duration::from_millis(150) {
            refresh_snapshot(&mpv, &snapshot);
            last_poll = Instant::now();
        }
    }
}

fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
    }
}

fn refresh_snapshot(mpv: &Mpv, snapshot: &Arc<Mutex<PlayerSnapshot>>) {
    let idle: bool = mpv.get_property("idle-active").unwrap_or(true);
    let paused: bool = mpv.get_property("pause").unwrap_or(false);
    let eof_reached: bool = mpv.get_property("eof-reached").unwrap_or(false);
    let buffering: bool = mpv.get_property("paused-for-cache").unwrap_or(false);
    let pos: f64 = mpv.get_property("time-pos").unwrap_or(0.0);
    let dur: f64 = mpv.get_property("duration").unwrap_or(0.0);
    let cache_dur: f64 = mpv.get_property("demuxer-cache-duration").unwrap_or(0.0);
    let vol: f64 = mpv.get_property("volume").unwrap_or(80.0);
    let muted: bool = mpv.get_property("mute").unwrap_or(false);
    let speed: f64 = mpv.get_property("speed").unwrap_or(1.0);
    let hwdec_active: String = mpv.get_property("hwdec-current").unwrap_or_default();
    let vw: i64 = mpv.get_property("video-params/w").unwrap_or(0);
    let vh: i64 = mpv.get_property("video-params/h").unwrap_or(0);

    let track_count: i64 = mpv.get_property("track-list/count").unwrap_or(0);
    let mut tracks = Vec::with_capacity(track_count.max(0) as usize);
    for i in 0..track_count.min(64) {
        let t_type: String = mpv
            .get_property(&format!("track-list/{i}/type"))
            .unwrap_or_default();
        let track_type = match t_type.as_str() {
            "video" => TrackType::Video,
            "audio" => TrackType::Audio,
            "sub" => TrackType::Sub,
            _ => continue,
        };
        let id: i64 = mpv
            .get_property(&format!("track-list/{i}/id"))
            .unwrap_or(i);
        let title: Option<String> = mpv.get_property(&format!("track-list/{i}/title")).ok();
        let lang: Option<String> = mpv.get_property(&format!("track-list/{i}/lang")).ok();
        let selected: bool = mpv
            .get_property(&format!("track-list/{i}/selected"))
            .unwrap_or(false);
        let external: bool = mpv
            .get_property(&format!("track-list/{i}/external"))
            .unwrap_or(false);
        tracks.push(TrackInfo {
            id,
            track_type,
            title,
            lang,
            selected,
            external,
        });
    }

    let mut s = snapshot.lock().unwrap_or_else(|e| e.into_inner());
    let keep_error = s.status == PlaybackStatus::Error && idle;
    if !keep_error {
        s.status = if idle {
            if s.status == PlaybackStatus::Loading {
                PlaybackStatus::Loading
            } else {
                PlaybackStatus::Idle
            }
        } else if eof_reached {
            PlaybackStatus::Ended
        } else if buffering {
            PlaybackStatus::Buffering
        } else if paused {
            PlaybackStatus::Paused
        } else {
            PlaybackStatus::Playing
        };
    }

    s.position_seconds = if pos.is_finite() { pos.max(0.0) } else { 0.0 };
    s.duration_seconds = if dur.is_finite() { dur.max(0.0) } else { 0.0 };
    s.buffered_seconds = if cache_dur.is_finite() {
        (s.position_seconds + cache_dur).max(s.position_seconds)
    } else {
        s.position_seconds
    };
    s.volume = vol;
    s.muted = muted;
    s.speed = speed;
    s.hwdec_active = hwdec_active;
    s.video_width = vw.max(0) as u32;
    s.video_height = vh.max(0) as u32;
    s.tracks = tracks;
}
