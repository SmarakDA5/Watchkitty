use crate::adblock::filters::download_filter_list;
use crate::adblock::AdblockService;
use crate::cache::AppCache;
use crate::config::{AppPaths, APP_NAME};
use crate::database::Database;
use crate::downloader::{build_download_plan, execute_download};
use crate::models::{
    format_duration, parse_chapters_from_description, ChannelDetails, DownloadEntry, DownloadMode,
    FilterListEntry, GestureAction, PlaylistDetails, QualityPreset, ResolvedStreams, SavedVideo,
    ScrollGesture, SearchFilter, SearchResults, SubscriptionEntry, ThemeMode, UserPreferences,
    VideoChapter, VideoDetails, VideoSummary, WatchHistoryEntry,
};
use crate::player::controller::{ControllerTickAction, PlaybackController};
use crate::player::mpv::LibMpvPlayer;
use crate::player::{MediaPlayer, PlaybackStatus, PlayerSnapshot};
use crate::sponsorblock::api::SponsorBlockClient;
use crate::sponsorblock::{CategoryPreference, SponsorBlockPreferences, SponsorCategory};
use crate::ui::messages::{ChannelTab, DbSnapshot, Message, Route};
use crate::ui::{
    channel, home, iced_theme, icons, nav_button_style, outline_button_style, pill_style, player,
    primary_button_style, search, settings, shorts, sidebar_style, thumbnail_box, truncate_text,
    PaletteTokens,
};
use crate::youtube::fetch_filtered_bytes;
use crate::youtube::innertube::InnerTubeProvider;
use crate::youtube::metadata::summary_from_details;
use crate::youtube::provider::{ProviderError, YouTubeProvider};
use crate::youtube::search::SearchCanceller;
use iced::keyboard::{self, key::Named, Key};
use iced::widget::{button, column, container, row, text, text_input, Space};
use iced::window;
use iced::{Alignment, Element, Event, Length, Subscription, Task, Theme};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

pub struct WatchkittyApp {
    route: Route,
    fullscreen: bool,
    window_id: Option<window::Id>,

    // Shared services
    db: Database,
    paths: AppPaths,
    downloads_dir_str: String,
    cache: AppCache,
    adblock: AdblockService,
    provider: Arc<dyn YouTubeProvider>,
    http: reqwest::Client,
    sb_client: SponsorBlockClient,
    search_canceller: SearchCanceller,

    // Playback engine
    controller: PlaybackController,
    snapshot: PlayerSnapshot,
    frame_revision: u64,

    // Persisted state mirrors
    prefs: UserPreferences,
    sb_prefs: SponsorBlockPreferences,
    history: Vec<WatchHistoryEntry>,
    saved: Vec<SavedVideo>,
    saved_ids: HashSet<String>,
    subscriptions: Vec<SubscriptionEntry>,
    subscribed_ids: HashSet<String>,
    filter_lists: Vec<FilterListEntry>,
    downloads: Vec<DownloadEntry>,

    // Search state
    search_query: String,
    search_filter: SearchFilter,
    search_generation: u64,
    search_loading: bool,
    search_error: Option<String>,
    search_results: Option<SearchResults>,
    voice_recorder: Option<crate::voice::VoiceRecorder>,
    voice_recording: bool,
    voice_transcribing: bool,
    voice_status: Option<String>,
    search_suggestions: Vec<String>,

    // Shorts state
    shorts_feed: Vec<VideoSummary>,
    shorts_index: usize,
    shorts_loading: bool,
    shorts_error: Option<String>,

    // Chapters, loops, timestamp jump, queue panel & local likes
    current_chapters: Vec<VideoChapter>,
    liked_ids: HashSet<String>,
    loop_mode: u8, // 0=Off, 1=Once, 2=Video, 3=Queue
    jump_timestamp_input: String,
    player_show_queue: bool,

    // Video page state
    current_details: Option<VideoDetails>,
    stream_generation: u64,
    streams_loading: bool,
    stream_error: Option<String>,
    description_expanded: bool,
    selected_quality_key: Option<String>,
    selected_audio_key: Option<String>,
    active_playlist_queue: Vec<VideoSummary>,
    active_playlist_index: Option<usize>,

    // Downloads UI state
    download_menu_open: bool,
    download_status: Option<String>,

    // SponsorBlock submit drawer state
    submit_drawer_open: bool,
    submit_start: String,
    submit_end: String,
    submit_category: SponsorCategory,
    submit_status: Option<String>,

    // Channel / Playlist pages
    active_channel: Option<ChannelDetails>,
    channel_loading: bool,
    channel_error: Option<String>,
    channel_tab: ChannelTab,
    active_playlist: Option<PlaylistDetails>,
    playlist_loading: bool,
    playlist_error: Option<String>,

    // Settings editor state
    new_filter_name: String,
    new_filter_url: String,
    custom_rules_text: String,
    settings_banner: Option<String>,
    refreshing_filters: bool,

    // Thumbnail handles decoded for Iced UI
    thumbnails: HashMap<String, iced::widget::image::Handle>,
    thumbnail_in_flight: HashSet<String>,
    app_icon: iced::widget::image::Handle,

    init_error: Option<String>,
}

pub struct StartupContext {
    pub db: Database,
    pub paths: AppPaths,
    pub prefs: UserPreferences,
    pub sb_prefs: SponsorBlockPreferences,
    pub history: Vec<WatchHistoryEntry>,
    pub saved: Vec<SavedVideo>,
    pub subscriptions: Vec<SubscriptionEntry>,
    pub filter_lists: Vec<FilterListEntry>,
    pub downloads: Vec<DownloadEntry>,
}

impl WatchkittyApp {
    pub fn boot(ctx: StartupContext) -> (Self, Task<Message>) {
        let cache = AppCache::new();
        let adblock = AdblockService::new(ctx.prefs.adblock_enabled);
        adblock.reload_from_lists(&ctx.filter_lists);

        let provider: Arc<dyn YouTubeProvider> =
            Arc::new(InnerTubeProvider::new(cache.clone(), adblock.clone()));
        let sb_client = SponsorBlockClient::new(ctx.prefs.sponsorblock_api_url.clone());

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let (mpv_player, init_error): (Arc<dyn MediaPlayer>, Option<String>) =
            match LibMpvPlayer::new(ctx.prefs.default_volume, ctx.prefs.hardware_decoding, false) {
                Ok(p) => {
                    let _ = p.set_speed(ctx.prefs.default_speed);
                    if ctx.prefs.audio_only_mode {
                        let _ = p.set_video_enabled(false);
                    }
                    (Arc::new(p), None)
                }
                Err(e) => {
                    error!(error = %e, "Failed to initialize libmpv");
                    (Arc::new(FallbackNullPlayer::new(e.to_string())), Some(e.to_string()))
                }
            };

        let controller = PlaybackController::new(mpv_player);
        let saved_ids: HashSet<String> = ctx.saved.iter().map(|s| s.video_id.clone()).collect();
        let subscribed_ids: HashSet<String> =
            ctx.subscriptions.iter().map(|s| s.channel_id.clone()).collect();

        let custom_rules_text = ctx
            .filter_lists
            .iter()
            .find(|l| l.name == "User Custom Rules")
            .map(|l| {
                l.rules_text
                    .lines()
                    .filter(|ln| !ln.trim_start().starts_with('!') && !ln.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .unwrap_or_default();

        let downloads_dir_str = ctx.paths.downloads_dir.to_string_lossy().to_string();
        let app_icon = iced::widget::image::Handle::from_bytes(
            include_bytes!("../assets/watchkitty-icon.png").to_vec(),
        );
        let mut app = Self {
            route: Route::Home,
            fullscreen: false,
            window_id: None,
            db: ctx.db,
            paths: ctx.paths,
            downloads_dir_str,
            cache,
            adblock,
            provider,
            http,
            sb_client,
            search_canceller: SearchCanceller::new(),
            controller,
            snapshot: PlayerSnapshot::default(),
            frame_revision: 0,
            prefs: ctx.prefs,
            sb_prefs: ctx.sb_prefs,
            history: ctx.history,
            saved: ctx.saved,
            saved_ids,
            subscriptions: ctx.subscriptions,
            subscribed_ids,
            filter_lists: ctx.filter_lists,
            downloads: ctx.downloads,
            search_query: String::new(),
            search_filter: SearchFilter::All,
            search_generation: 0,
            search_loading: false,
            search_error: None,
            search_results: None,
            voice_recorder: None,
            voice_recording: false,
            voice_transcribing: false,
            voice_status: None,
            search_suggestions: Vec::new(),
            shorts_feed: Vec::new(),
            shorts_index: 0,
            shorts_loading: false,
            shorts_error: None,
            current_chapters: Vec::new(),
            liked_ids: HashSet::new(),
            loop_mode: 0,
            jump_timestamp_input: String::new(),
            player_show_queue: false,
            current_details: None,
            stream_generation: 0,
            streams_loading: false,
            stream_error: None,
            description_expanded: false,
            selected_quality_key: None,
            selected_audio_key: None,
            active_playlist_queue: Vec::new(),
            active_playlist_index: None,
            download_menu_open: false,
            download_status: None,
            submit_drawer_open: false,
            submit_start: String::new(),
            submit_end: String::new(),
            submit_category: SponsorCategory::Sponsor,
            submit_status: None,
            active_channel: None,
            channel_loading: false,
            channel_error: None,
            channel_tab: ChannelTab::Videos,
            active_playlist: None,
            playlist_loading: false,
            playlist_error: None,
            new_filter_name: String::new(),
            new_filter_url: String::new(),
            custom_rules_text,
            settings_banner: init_error.clone(),
            refreshing_filters: false,
            thumbnails: HashMap::new(),
            thumbnail_in_flight: HashSet::new(),
            app_icon,
            init_error,
        };

        let mut tasks = vec![window::latest().map(Message::SetWindowId)];
        let urls: Vec<String> = app
            .history
            .iter()
            .filter_map(|h| h.thumbnail_url.clone())
            .chain(app.saved.iter().filter_map(|s| s.thumbnail_url.clone()))
            .take(16)
            .collect();
        for url in urls {
            tasks.push(app.queue_thumbnail(url));
        }

        (app, Task::batch(tasks))
    }

    pub fn theme(&self) -> Theme {
        iced_theme(self.prefs.theme)
    }

    pub fn title(&self) -> String {
        if let Some(v) = self.controller.current_video() {
            format!("{} — {APP_NAME}", v.title)
        } else {
            APP_NAME.to_string()
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let tick = iced::time::every(Duration::from_millis(200)).map(|_| Message::Tick);
        let events = iced::event::listen_with(|event, status, _id| {
            if status == iced::event::Status::Ignored {
                if matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { .. })) {
                    return Some(Message::GlobalEvent(event));
                }
            }
            None
        });

        if matches!(
            self.snapshot.status,
            PlaybackStatus::Playing | PlaybackStatus::Buffering | PlaybackStatus::Loading
        ) && matches!(self.route, Route::Player | Route::Shorts)
            && !self.prefs.audio_only_mode
        {
            let frames =
                iced::time::every(Duration::from_millis(33)).map(|_| Message::FrameTick);
            Subscription::batch([tick, frames, events])
        } else {
            Subscription::batch([tick, events])
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SetWindowId(id) => {
                self.window_id = id;
                Task::none()
            }
            Message::Navigate(route) => {
                if route != Route::Player && route != Route::Shorts {
                    if self.fullscreen {
                        self.fullscreen = false;
                    }
                    // Pause when navigating away only if user disabled background play.
                    if !self.prefs.background_play {
                        let _ = self.controller.player().set_paused(true);
                    }
                }
                let need_shorts = route == Route::Shorts && self.shorts_feed.is_empty() && !self.shorts_loading;
                self.route = route;
                if need_shorts {
                    return self.update(Message::LoadShorts);
                }
                Task::none()
            }
            Message::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                if self.fullscreen {
                    self.controller.player().set_render_size(1280, 720);
                } else {
                    self.controller.player().set_render_size(960, 540);
                }
                let mode = if self.fullscreen {
                    window::Mode::Fullscreen
                } else {
                    window::Mode::Windowed
                };
                if let Some(id) = self.window_id {
                    window::set_mode(id, mode)
                } else {
                    window::latest().then(move |opt| {
                        opt.map(|id| window::set_mode(id, mode))
                            .unwrap_or_else(Task::none)
                    })
                }
            }
            Message::ExitFullscreen => {
                if self.fullscreen {
                    self.fullscreen = false;
                    self.controller.player().set_render_size(960, 540);
                    if let Some(id) = self.window_id {
                        return window::set_mode(id, window::Mode::Windowed);
                    }
                }
                Task::none()
            }
            Message::SetTheme(mode) => {
                self.prefs.theme = mode;
                self.persist_prefs_task()
            }
            Message::GlobalEvent(Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                ..
            })) => self.handle_shortcut(key, modifiers),
            Message::GlobalEvent(_) => Task::none(),

            Message::FrameTick => {
                let rev = self
                    .controller
                    .player()
                    .frame_buffer()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .revision;
                self.frame_revision = rev;
                Task::none()
            }
            Message::Tick => {
                self.snapshot = self.controller.player().snapshot();
                let rev = self
                    .controller
                    .player()
                    .frame_buffer()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .revision;
                self.frame_revision = rev;

                let actions = self.controller.tick(
                    self.prefs.sponsorblock_enabled,
                    self.prefs.sponsorblock_auto_skip,
                    &self.sb_prefs,
                );
                let mut tasks = Vec::new();
                for act in actions {
                    match act {
                        ControllerTickAction::SaveProgress {
                            video_id,
                            position_seconds,
                            duration_seconds,
                        } => {
                            let db = self.db.clone();
                            tasks.push(Task::perform(
                                async move {
                                    db.save_progress(
                                        &video_id,
                                        position_seconds,
                                        Some(duration_seconds),
                                    )
                                    .await
                                    .map_err(|e| e.to_string())
                                },
                                Message::NoopResult,
                            ));
                        }
                        ControllerTickAction::RefreshExpiredStream {
                            video_id,
                            resume_position,
                        } => {
                            tasks.push(self.resolve_streams_task(
                                video_id,
                                true,
                                resume_position,
                                self.prefs.audio_only_mode,
                            ));
                        }
                        ControllerTickAction::PlaybackEnded { video_id: _ } => {
                            if self.route == Route::Shorts {
                                let _ = self.controller.player().seek_absolute(0.0);
                                let _ = self.controller.player().set_paused(false);
                            } else if self.loop_mode == 1 {
                                self.loop_mode = 0;
                                let _ = self.controller.player().seek_absolute(0.0);
                                let _ = self.controller.player().set_paused(false);
                            } else if self.loop_mode == 2 {
                                let _ = self.controller.player().seek_absolute(0.0);
                                let _ = self.controller.player().set_paused(false);
                            } else if self.loop_mode == 3 && !self.active_playlist_queue.is_empty() {
                                let next_idx = self
                                    .active_playlist_index
                                    .map(|i| (i + 1) % self.active_playlist_queue.len())
                                    .unwrap_or(0);
                                self.active_playlist_index = Some(next_idx);
                                let next = self.active_playlist_queue[next_idx].clone();
                                tasks.push(self.start_video(next));
                            } else if self.prefs.autoplay_next {
                                if let Some(next_task) = self.advance_queue_or_related() {
                                    tasks.push(next_task);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Task::batch(tasks)
            }

            // --- Search ---
            Message::SearchInputChanged(q) => {
                self.search_query = q.clone();
                if q.trim().len() >= 2 {
                    let provider = Arc::clone(&self.provider);
                    let q_async = q.clone();
                    return Task::perform(
                        async move {
                            provider
                                .get_search_suggestions(&q_async)
                                .await
                                .map_err(|e| e.to_string())
                        },
                        move |res| Message::SearchSuggestionsLoaded(q.clone(), res),
                    );
                } else {
                    self.search_suggestions.clear();
                }
                Task::none()
            }
            Message::SearchSuggestionsLoaded(q, res) => {
                if q == self.search_query {
                    if let Ok(list) = res {
                        self.search_suggestions = list;
                    }
                }
                Task::none()
            }
            Message::SearchSubmitted(raw_q) => {
                let query = raw_q.trim().to_string();
                self.search_query = query.clone();
                self.route = Route::Search;
                if query.is_empty() {
                    return Task::none();
                }
                self.search_generation = self.search_generation.wrapping_add(1);
                let generation = self.search_generation;
                self.search_loading = true;
                self.search_error = None;
                let cancel = self.search_canceller.begin_new();
                let provider = Arc::clone(&self.provider);
                Task::perform(
                    async move {
                        provider
                            .search(&query, cancel)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    move |res| Message::SearchFinished(generation, res),
                )
            }
            Message::CancelSearch => {
                self.search_canceller.cancel_current();
                self.search_loading = false;
                Task::none()
            }
            Message::SetSearchFilter(f) => {
                self.search_filter = f;
                Task::none()
            }
            Message::SearchFinished(generation, res) => {
                if generation != self.search_generation {
                    return Task::none();
                }
                self.search_loading = false;
                match res {
                    Ok(results) => {
                        let mut tasks = Vec::new();
                        let urls: Vec<String> = results
                            .videos
                            .iter()
                            .filter_map(|v| v.thumbnail_url.clone())
                            .chain(results.playlists.iter().filter_map(|p| p.thumbnail_url.clone()))
                            .take(24)
                            .collect();
                        self.search_results = Some(results);
                        self.search_error = None;
                        for url in urls {
                            tasks.push(self.queue_thumbnail(url));
                        }
                        Task::batch(tasks)
                    }
                    Err(e) => {
                        if !e.to_ascii_lowercase().contains("canceled") {
                            self.search_error = Some(e);
                        }
                        Task::none()
                    }
                }
            }
            Message::ToggleVoiceSearch => {
                if self.voice_transcribing {
                    return Task::none();
                }
                if self.voice_recording {
                    self.voice_recording = false;
                    let Some(rec) = self.voice_recorder.take() else {
                        self.voice_status = None;
                        return Task::none();
                    };
                    match rec.stop() {
                        Ok(wav_path) => {
                            self.voice_transcribing = true;
                            self.voice_status = Some("Transcribing recorded audio…".to_string());
                            let prefs = self.prefs.clone();
                            let http = self.http.clone();
                            Task::perform(
                                async move {
                                    let res = crate::stt::transcribe_wav_file(&wav_path, &prefs, &http)
                                        .await
                                        .map_err(|e| e.to_string());
                                    let _ = tokio::fs::remove_file(&wav_path).await;
                                    res
                                },
                                Message::VoiceTranscriptionFinished,
                            )
                        }
                        Err(e) => {
                            self.voice_status = Some(format!("Microphone error: {e}"));
                            Task::none()
                        }
                    }
                } else {
                    match crate::voice::VoiceRecorder::start(&self.paths.cache_dir) {
                        Ok(rec) => {
                            self.voice_recorder = Some(rec);
                            self.voice_recording = true;
                            self.voice_status = Some(
                                "Recording from microphone… click 'Stop & Transcribe' when finished."
                                    .to_string(),
                            );
                        }
                        Err(e) => {
                            self.voice_status = Some(format!("Microphone error: {e}"));
                        }
                    }
                    Task::none()
                }
            }
            Message::VoiceTranscriptionFinished(res) => {
                self.voice_transcribing = false;
                match res {
                    Ok(transcript) => {
                        let clean = transcript.trim().to_string();
                        self.voice_status = Some(format!("Transcribed: \"{clean}\""));
                        self.search_query = clean.clone();
                        self.update(Message::SearchSubmitted(clean))
                    }
                    Err(e) => {
                        self.voice_status = Some(e);
                        Task::none()
                    }
                }
            }

            // --- Video Playback & Queue ---
            Message::OpenVideo(summary) => {
                if let Some(pos) = self
                    .active_playlist_queue
                    .iter()
                    .position(|v| v.id == summary.id)
                {
                    self.active_playlist_index = Some(pos);
                } else {
                    self.active_playlist_index = None;
                }
                self.start_video(summary)
            }
            Message::AddToQueue(video) => {
                if !self.active_playlist_queue.iter().any(|v| v.id == video.id) {
                    let thumb = video.thumbnail_url.clone();
                    self.active_playlist_queue.push(video);
                    self.settings_banner = Some(format!(
                        "Added to queue ({} videos).",
                        self.active_playlist_queue.len()
                    ));
                    if let Some(u) = thumb {
                        return self.queue_thumbnail(u);
                    }
                }
                Task::none()
            }
            Message::RemoveFromQueue(idx) => {
                if idx < self.active_playlist_queue.len() {
                    self.active_playlist_queue.remove(idx);
                    if let Some(cur) = self.active_playlist_index {
                        self.active_playlist_index = if cur == idx {
                            None
                        } else if cur > idx {
                            Some(cur - 1)
                        } else {
                            Some(cur)
                        };
                    }
                }
                Task::none()
            }
            Message::MoveQueueItem(idx, delta) => {
                let len = self.active_playlist_queue.len();
                if idx < len {
                    let target = idx as isize + delta as isize;
                    if target >= 0 && (target as usize) < len {
                        let t = target as usize;
                        self.active_playlist_queue.swap(idx, t);
                        if self.active_playlist_index == Some(idx) {
                            self.active_playlist_index = Some(t);
                        } else if self.active_playlist_index == Some(t) {
                            self.active_playlist_index = Some(idx);
                        }
                    }
                }
                Task::none()
            }
            Message::PlayQueueIndex(idx) => {
                if let Some(v) = self.active_playlist_queue.get(idx).cloned() {
                    self.active_playlist_index = Some(idx);
                    return self.start_video(v);
                }
                Task::none()
            }
            Message::ClearQueue => {
                self.active_playlist_queue.clear();
                self.active_playlist_index = None;
                Task::none()
            }
            Message::PlayNextInQueue => self.advance_queue_or_related().unwrap_or_else(Task::none),
            Message::PlayPrevInQueue => {
                if let Some(idx) = self.active_playlist_index {
                    if idx > 0 {
                        let prev = self.active_playlist_queue[idx - 1].clone();
                        self.active_playlist_index = Some(idx - 1);
                        return self.start_video(prev);
                    }
                }
                Task::none()
            }
            Message::LoadShorts => {
                self.shorts_loading = true;
                self.shorts_error = None;
                let provider = Arc::clone(&self.provider);
                Task::perform(
                    async move {
                        provider
                            .get_shorts_feed()
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::ShortsLoaded,
                )
            }
            Message::ShortsLoaded(res) => {
                self.shorts_loading = false;
                match res {
                    Ok(list) => {
                        self.shorts_feed = list;
                        self.shorts_index = 0;
                        if self.route == Route::Shorts {
                            if let Some(first) = self.shorts_feed.first().cloned() {
                                return self.start_short_playback(first);
                            }
                        }
                    }
                    Err(e) => {
                        self.shorts_error = Some(e);
                    }
                }
                Task::none()
            }
            Message::ShortNext => {
                if !self.shorts_feed.is_empty() {
                    self.shorts_index = (self.shorts_index + 1) % self.shorts_feed.len();
                    let next = self.shorts_feed[self.shorts_index].clone();
                    return self.start_short_playback(next);
                }
                Task::none()
            }
            Message::ShortPrev => {
                if !self.shorts_feed.is_empty() {
                    self.shorts_index = if self.shorts_index == 0 {
                        self.shorts_feed.len() - 1
                    } else {
                        self.shorts_index - 1
                    };
                    let prev = self.shorts_feed[self.shorts_index].clone();
                    return self.start_short_playback(prev);
                }
                Task::none()
            }
            Message::CycleLoopMode => {
                self.loop_mode = (self.loop_mode + 1) % 4;
                Task::none()
            }
            Message::TimestampJumpChanged(val) => {
                self.jump_timestamp_input = val;
                Task::none()
            }
            Message::SubmitTimestampJump => {
                if let Some(secs) = parse_jump_timestamp(&self.jump_timestamp_input) {
                    let dur = self.snapshot.duration_seconds;
                    let target = if dur > 0.0 { secs.clamp(0.0, dur) } else { secs.max(0.0) };
                    let _ = self.controller.player().seek_absolute(target);
                }
                Task::none()
            }
            Message::TogglePlayerSidebarQueue(show_q) => {
                self.player_show_queue = show_q;
                Task::none()
            }
            Message::CopyVideoLink(vid) => {
                let url = format!("https://youtu.be/{vid}");
                copy_to_clipboard(&url);
                self.settings_banner = Some(format!("Copied link: {url}"));
                Task::none()
            }
            Message::ToggleLocalLike(vid) => {
                if !self.liked_ids.remove(&vid) {
                    self.liked_ids.insert(vid);
                }
                Task::none()
            }
            Message::VideoDetailsLoaded(vid, res) => {
                let is_current = self
                    .controller
                    .current_video()
                    .map(|v| v.id == vid)
                    .unwrap_or(false)
                    || self.current_details.as_ref().map(|d| d.id == vid).unwrap_or(false)
                    || self.route == Route::Player;
                match res {
                    Ok(details) => {
                        let mut tasks = Vec::new();
                        if is_current {
                            let summary = summary_from_details(&details);
                            let db = self.db.clone();
                            tasks.push(Task::perform(
                                async move {
                                    let _ = db.record_watch(&summary, 0.0).await;
                                },
                                |_| Message::NoopResult(Ok(())),
                            ));
                            let rel_urls: Vec<String> = details
                                .related_videos
                                .iter()
                                .filter_map(|v| v.thumbnail_url.clone())
                                .take(16)
                                .collect();
                            self.current_chapters = parse_chapters_from_description(
                                &details.description,
                                details.duration_seconds,
                            );
                            self.current_details = Some(details);
                            for u in rel_urls {
                                tasks.push(self.queue_thumbnail(u));
                            }
                        }
                        tasks.push(self.refresh_db_task());
                        Task::batch(tasks)
                    }
                    Err(e) => {
                        warn!(video_id = vid, error = %e, "Failed to fetch video details");
                        Task::none()
                    }
                }
            }
            Message::StreamsResolved {
                video_id,
                generation,
                is_recovery,
                resume_position,
                audio_only,
                result,
            } => {
                if generation != self.stream_generation {
                    return Task::none();
                }
                self.streams_loading = false;
                match result {
                    Ok(streams) => {
                        self.stream_error = None;
                        self.selected_quality_key = streams.video_format.as_ref().map(|f| {
                            format!("itag:{}:{}", f.itag.unwrap_or(0), f.url.len())
                        });
                        self.selected_audio_key = streams.audio_format.as_ref().map(|f| {
                            format!("aitag:{}:{}", f.itag.unwrap_or(0), f.url.len())
                        });
                        let _ = self.controller.player().set_video_enabled(!audio_only);
                        let hwdec = self.prefs.hardware_decoding && !audio_only;
                        let load_res = if is_recovery {
                            self.controller
                                .reload_stream(streams, resume_position, hwdec, true)
                        } else if let Some(v) = self.current_pending_video(&video_id) {
                            self.controller
                                .load_video(v, streams, resume_position, hwdec)
                        } else {
                            self.controller
                                .reload_stream(streams, resume_position, hwdec, false)
                        };
                        if let Err(e) = load_res {
                            self.stream_error = Some(e.to_string());
                        }
                    }
                    Err(e) => {
                        self.stream_error = Some(format!("Could not load stream: {e}"));
                    }
                }
                Task::none()
            }
            Message::SponsorSegmentsLoaded(video_id, res) => {
                let is_current = self
                    .controller
                    .current_video()
                    .map(|v| v.id == video_id)
                    .unwrap_or(false)
                    || self.current_details.as_ref().map(|d| d.id == video_id).unwrap_or(false);
                if is_current {
                    match res {
                        Ok(segs) => {
                            info!(video_id, count = segs.len(), "Loaded SponsorBlock segments");
                            self.controller.set_segments(segs);
                        }
                        Err(e) => warn!(video_id, error = %e, "SponsorBlock lookup failed"),
                    }
                }
                Task::none()
            }

            // --- Player Controls ---
            Message::TogglePause => {
                let _ = self.controller.player().toggle_pause();
                self.snapshot = self.controller.player().snapshot();
                Task::none()
            }
            Message::StopPlayback => {
                if let Some((vid, pos, dur)) = self.controller.flush_progress() {
                    let db = self.db.clone();
                    let _ = self.controller.player().stop();
                    return Task::perform(
                        async move {
                            db.save_progress(&vid, pos, Some(dur))
                                .await
                                .map_err(|e| e.to_string())
                        },
                        Message::NoopResult,
                    );
                }
                let _ = self.controller.player().stop();
                Task::none()
            }
            Message::SeekAbsolute(secs) => {
                let _ = self.controller.seek_absolute(secs);
                Task::none()
            }
            Message::SeekRelative(delta) => {
                let _ = self.controller.seek_relative(delta);
                Task::none()
            }
            Message::VolumeChanged(v) => {
                let _ = self.controller.player().set_volume(v);
                self.snapshot.volume = v;
                self.prefs.default_volume = v;
                Task::none()
            }
            Message::ToggleMute => {
                let new_muted = !self.snapshot.muted;
                let _ = self.controller.player().set_muted(new_muted);
                self.snapshot.muted = new_muted;
                Task::none()
            }
            Message::SpeedSelected(sp) => {
                let _ = self.controller.player().set_speed(sp);
                self.snapshot.speed = sp;
                Task::none()
            }
            Message::QualitySelected(key) => {
                if let Some(mut streams) = self.controller.current_streams().cloned() {
                    let chosen = streams
                        .video_quality_choices()
                        .into_iter()
                        .find(|f| format!("itag:{}:{}", f.itag.unwrap_or(0), f.url.len()) == key);
                    if let Some(fmt) = chosen {
                        let resume = self.snapshot.position_seconds;
                        streams.video_url = fmt.url.clone();
                        if fmt.has_audio {
                            streams.audio_url = None;
                            streams.audio_format = None;
                        } else if streams.audio_url.is_none() {
                            if let Some(a) = streams.audio_choices().into_iter().next() {
                                streams.audio_url = Some(a.url.clone());
                                streams.audio_format = Some(a);
                            }
                        }
                        streams.video_format = Some(fmt);
                        self.selected_quality_key = Some(key);
                        self.prefs.audio_only_mode = false;
                        let _ = self.controller.player().set_video_enabled(true);
                        if let Err(e) = self.controller.reload_stream(
                            streams,
                            resume,
                            self.prefs.hardware_decoding,
                            false,
                        ) {
                            self.stream_error = Some(e.to_string());
                        }
                    }
                }
                Task::none()
            }
            Message::AudioFormatSelected(key) => {
                if let Some(mut streams) = self.controller.current_streams().cloned() {
                    let chosen = streams
                        .audio_choices()
                        .into_iter()
                        .find(|f| format!("aitag:{}:{}", f.itag.unwrap_or(0), f.url.len()) == key);
                    if let Some(fmt) = chosen {
                        self.selected_audio_key = Some(key);
                        let resume = self.snapshot.position_seconds;
                        if self.prefs.audio_only_mode {
                            streams.video_url = fmt.url.clone();
                            streams.audio_url = None;
                        } else {
                            streams.audio_url = Some(fmt.url.clone());
                        }
                        streams.audio_format = Some(fmt);
                        if let Err(e) = self.controller.reload_stream(
                            streams,
                            resume,
                            self.prefs.hardware_decoding && !self.prefs.audio_only_mode,
                            false,
                        ) {
                            self.stream_error = Some(e.to_string());
                        }
                    }
                }
                Task::none()
            }
            Message::AudioTrackSelected(id) => {
                let _ = self.controller.player().set_audio_track(id);
                Task::none()
            }
            Message::SubtitleTrackSelected(id) => {
                let _ = self.controller.player().set_sub_track(id);
                Task::none()
            }
            Message::ToggleHwdec(enabled) => {
                self.prefs.hardware_decoding = enabled;
                let _ = self.controller.player().set_hwdec(enabled);
                self.persist_prefs_task()
            }
            Message::ToggleAudioOnlyMode => {
                self.prefs.audio_only_mode = !self.prefs.audio_only_mode;
                let audio_only = self.prefs.audio_only_mode;
                let _ = self.controller.player().set_video_enabled(!audio_only);
                let mut tasks = vec![self.persist_prefs_task()];
                if let Some(vid) = self.controller.current_video().map(|v| v.id.clone()) {
                    let resume = self.snapshot.position_seconds;
                    // Re-resolve strictly AudioOnly when turned ON so NO video stream URL is fetched.
                    tasks.push(self.resolve_streams_task(vid, false, resume, audio_only));
                }
                Task::batch(tasks)
            }
            Message::ToggleBackgroundPlay(v) => {
                self.prefs.background_play = v;
                self.persist_prefs_task()
            }
            Message::ToggleDescriptionExpanded => {
                self.description_expanded = !self.description_expanded;
                Task::none()
            }

            // --- Customizable Gestures ---
            Message::TriggerGesture(action) => self.execute_gesture_action(action),
            Message::ScrollOnVideo(dy) => match self.prefs.gesture_config.scroll_wheel {
                ScrollGesture::Volume => {
                    let delta = if dy > 0.0 { 5.0 } else { -5.0 };
                    self.update(Message::VolumeChanged(
                        (self.snapshot.volume + delta).clamp(0.0, 100.0),
                    ))
                }
                ScrollGesture::Seek => {
                    let step = self.prefs.gesture_config.seek_step_seconds as f64;
                    let delta = if dy > 0.0 { step } else { -step };
                    self.update(Message::SeekRelative(delta))
                }
                ScrollGesture::Speed => {
                    let delta = if dy > 0.0 { 0.25 } else { -0.25 };
                    self.update(Message::SpeedSelected(
                        (self.snapshot.speed + delta).clamp(0.25, 3.0),
                    ))
                }
                ScrollGesture::None => Task::none(),
            },
            Message::SetGestureSeekStep(s) => {
                self.prefs.gesture_config.seek_step_seconds = s;
                self.persist_prefs_task()
            }
            Message::SetDoubleTapLeft(a) => {
                self.prefs.gesture_config.double_tap_left = a;
                self.persist_prefs_task()
            }
            Message::SetDoubleTapCenter(a) => {
                self.prefs.gesture_config.double_tap_center = a;
                self.persist_prefs_task()
            }
            Message::SetDoubleTapRight(a) => {
                self.prefs.gesture_config.double_tap_right = a;
                self.persist_prefs_task()
            }
            Message::SetLongPressGesture(a) => {
                self.prefs.gesture_config.long_press = a;
                self.persist_prefs_task()
            }
            Message::SetVerticalSwipeLeft(v) => {
                self.prefs.gesture_config.vertical_swipe_left = v;
                self.persist_prefs_task()
            }
            Message::SetVerticalSwipeRight(v) => {
                self.prefs.gesture_config.vertical_swipe_right = v;
                self.persist_prefs_task()
            }
            Message::SetHorizontalSwipe(h) => {
                self.prefs.gesture_config.horizontal_swipe = h;
                self.persist_prefs_task()
            }
            Message::SetScrollGesture(s) => {
                self.prefs.gesture_config.scroll_wheel = s;
                self.persist_prefs_task()
            }

            // --- Downloads ---
            Message::ToggleDownloadMenu => {
                self.download_menu_open = !self.download_menu_open;
                self.download_status = None;
                Task::none()
            }
            Message::StartDownload(mode) => {
                let Some(video) = self.controller.current_video().cloned() else {
                    self.download_status = Some("No video loaded.".to_string());
                    return Task::none();
                };
                self.download_status = Some(format!("Starting {} download…", mode.label()));
                let provider = Arc::clone(&self.provider);
                let db = self.db.clone();
                let dl_dir = self.paths.downloads_dir.clone();
                let quality = self.prefs.default_quality;
                Task::perform(
                    async move {
                        let streams = provider
                            .resolve_streams(&video.id, quality, false)
                            .await
                            .map_err(|e| e.to_string())?;
                        let plan = build_download_plan(&video.title, &video.id, &streams, mode, quality)
                            .map_err(|e| e.to_string())?;
                        let est = plan.primary_format.content_length.unwrap_or(0)
                            + plan
                                .secondary_audio
                                .as_ref()
                                .and_then(|a| a.content_length)
                                .unwrap_or(0);
                        let est_opt = if est > 0 { Some(est) } else { None };
                        let initial_path = dl_dir.join(&plan.primary_filename);
                        let row_id = db
                            .create_download_record(
                                &video.id,
                                &video.title,
                                &video.channel_name,
                                mode,
                                &initial_path.to_string_lossy(),
                                None,
                                est_opt,
                                "downloading",
                            )
                            .await
                            .map_err(|e| e.to_string())?;

                        match execute_download(
                            &dl_dir,
                            &plan,
                            true,
                            CancellationToken::new(),
                            |_done, _tot| {},
                        )
                        .await
                        {
                            Ok(res) => {
                                let status = if res.muxed || mode != DownloadMode::VideoAndAudio {
                                    "completed"
                                } else {
                                    "completed (separate tracks)"
                                };
                                let _ = db
                                    .update_download_status(
                                        row_id,
                                        res.bytes_downloaded,
                                        res.total_bytes,
                                        status,
                                        res.note.as_deref(),
                                        Some(&res.file_path.to_string_lossy()),
                                        res.secondary_path.as_deref().map(|p| p.to_str().unwrap_or("")),
                                    )
                                    .await;
                                let mb = res.bytes_downloaded as f64 / (1024.0 * 1024.0);
                                let extra = res
                                    .note
                                    .map(|n| format!(" ({n})"))
                                    .unwrap_or_default();
                                Ok(format!(
                                    "Downloaded {} ({mb:.1} MB) -> {}{extra}",
                                    mode.label(),
                                    res.file_path.display()
                                ))
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                let _ = db
                                    .update_download_status(
                                        row_id,
                                        0,
                                        est_opt,
                                        "failed",
                                        Some(&msg),
                                        None,
                                        None,
                                    )
                                    .await;
                                Err(msg)
                            }
                        }
                    },
                    Message::DownloadFinished,
                )
            }
            Message::DownloadFinished(res) => {
                self.download_status = Some(match res {
                    Ok(msg) => msg,
                    Err(e) => format!("Download failed: {e}"),
                });
                self.refresh_db_task()
            }
            Message::DeleteDownload(id) => {
                let db = self.db.clone();
                Task::perform(
                    async move {
                        let _ = db.delete_download(id).await;
                        load_db_snapshot(&db).await
                    },
                    Message::DbRefreshed,
                )
            }

            // --- SponsorBlock Actions ---
            Message::ManualSkipCurrent => {
                let _ = self.controller.manual_skip_current(&self.sb_prefs);
                Task::none()
            }
            Message::SkipNextSegment => {
                let _ = self.controller.skip_to_next_segment(&self.sb_prefs);
                Task::none()
            }
            Message::ToggleSubmitDrawer => {
                self.submit_drawer_open = !self.submit_drawer_open;
                self.submit_status = None;
                Task::none()
            }
            Message::SubmitSetStartNow => {
                self.submit_start = format!("{:.2}", self.snapshot.position_seconds);
                Task::none()
            }
            Message::SubmitSetEndNow => {
                self.submit_end = format!("{:.2}", self.snapshot.position_seconds);
                Task::none()
            }
            Message::SubmitStartInput(s) => {
                self.submit_start = s;
                Task::none()
            }
            Message::SubmitEndInput(s) => {
                self.submit_end = s;
                Task::none()
            }
            Message::SubmitCategorySelected(cat) => {
                self.submit_category = cat;
                Task::none()
            }
            Message::SubmitSegment => {
                let Some(vid) = self.controller.current_video().map(|v| v.id.clone()) else {
                    self.submit_status = Some("No active video loaded.".to_string());
                    return Task::none();
                };
                let (Ok(start), Ok(end)) = (
                    self.submit_start.trim().parse::<f64>(),
                    self.submit_end.trim().parse::<f64>(),
                ) else {
                    self.submit_status =
                        Some("Enter valid numeric start and end timestamps (seconds).".to_string());
                    return Task::none();
                };
                let client = self.sb_client.clone();
                let uid = self.prefs.sponsorblock_user_id.clone();
                let cat = self.submit_category;
                self.submit_status = Some("Submitting segment…".to_string());
                Task::perform(
                    async move {
                        client
                            .submit_segment(&vid, &uid, start, end, cat)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::SubmitSegmentResult,
                )
            }
            Message::SubmitSegmentResult(res) => {
                self.submit_status = Some(match res {
                    Ok(_) => "Segment submitted to SponsorBlock successfully.".to_string(),
                    Err(e) => format!("Submission failed: {e}"),
                });
                Task::none()
            }

            // --- Channels & Playlists ---
            Message::OpenChannel(cid) => {
                self.route = Route::Channel(cid.clone());
                self.channel_loading = true;
                self.channel_error = None;
                self.active_channel = None;
                self.channel_tab = ChannelTab::Videos;
                let provider = Arc::clone(&self.provider);
                Task::perform(
                    async move {
                        provider
                            .get_channel_details(&cid)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |res| Message::ChannelLoaded(String::new(), res),
                )
            }
            Message::ChannelLoaded(_, res) => {
                self.channel_loading = false;
                match res {
                    Ok(ch) => {
                        let urls: Vec<String> = ch
                            .videos
                            .iter()
                            .filter_map(|v| v.thumbnail_url.clone())
                            .take(20)
                            .collect();
                        self.active_channel = Some(ch);
                        Task::batch(urls.into_iter().map(|u| self.queue_thumbnail(u)))
                    }
                    Err(e) => {
                        self.channel_error = Some(e);
                        Task::none()
                    }
                }
            }
            Message::SetChannelTab(tab) => {
                self.channel_tab = tab;
                Task::none()
            }
            Message::OpenPlaylist(pid) => {
                self.route = Route::Playlist(pid.clone());
                self.playlist_loading = true;
                self.playlist_error = None;
                self.active_playlist = None;
                let provider = Arc::clone(&self.provider);
                Task::perform(
                    async move {
                        provider
                            .get_playlist_details(&pid)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    |res| Message::PlaylistLoaded(String::new(), res),
                )
            }
            Message::PlaylistLoaded(_, res) => {
                self.playlist_loading = false;
                match res {
                    Ok(pl) => {
                        let urls: Vec<String> = pl
                            .videos
                            .iter()
                            .filter_map(|v| v.thumbnail_url.clone())
                            .take(24)
                            .collect();
                        self.active_playlist = Some(pl);
                        Task::batch(urls.into_iter().map(|u| self.queue_thumbnail(u)))
                    }
                    Err(e) => {
                        self.playlist_error = Some(e);
                        Task::none()
                    }
                }
            }
            Message::PlayPlaylistFrom(idx) => {
                if let Some(pl) = self.active_playlist.clone() {
                    if let Some(video) = pl.videos.get(idx).cloned() {
                        self.active_playlist_queue = pl.videos;
                        self.active_playlist_index = Some(idx);
                        return self.start_video(video);
                    }
                }
                Task::none()
            }

            // --- Persistence ---
            Message::ToggleSaveVideo(v) => {
                let db = self.db.clone();
                let currently_saved = self.saved_ids.contains(&v.id);
                if currently_saved {
                    self.saved_ids.remove(&v.id);
                } else {
                    self.saved_ids.insert(v.id.clone());
                }
                Task::perform(
                    async move {
                        if currently_saved {
                            let _ = db.unsave_video(&v.id).await;
                        } else {
                            let _ = db.save_video(&v).await;
                        }
                        load_db_snapshot(&db).await
                    },
                    Message::DbRefreshed,
                )
            }
            Message::ToggleSubscribe(ch) => {
                let db = self.db.clone();
                let currently_sub = self.subscribed_ids.contains(&ch.id);
                if currently_sub {
                    self.subscribed_ids.remove(&ch.id);
                } else {
                    self.subscribed_ids.insert(ch.id.clone());
                }
                let entry = SubscriptionEntry {
                    channel_id: ch.id.clone(),
                    channel_name: ch.name,
                    handle: ch.handle,
                    avatar_url: ch.avatar_url,
                    subscriber_count_text: ch.subscriber_count_text,
                    subscribed_at: chrono::Utc::now().to_rfc3339(),
                };
                Task::perform(
                    async move {
                        if currently_sub {
                            let _ = db.remove_subscription(&entry.channel_id).await;
                        } else {
                            let _ = db.add_subscription(&entry).await;
                        }
                        load_db_snapshot(&db).await
                    },
                    Message::DbRefreshed,
                )
            }
            Message::RemoveHistoryItem(vid) => {
                let db = self.db.clone();
                Task::perform(
                    async move {
                        let _ = db.remove_history_item(&vid).await;
                        load_db_snapshot(&db).await
                    },
                    Message::DbRefreshed,
                )
            }
            Message::ClearHistory => {
                let db = self.db.clone();
                Task::perform(
                    async move {
                        let _ = db.clear_history().await;
                        load_db_snapshot(&db).await
                    },
                    Message::DbRefreshed,
                )
            }
            Message::DbRefreshed(snap) => {
                self.saved_ids = snap.saved.iter().map(|s| s.video_id.clone()).collect();
                self.subscribed_ids =
                    snap.subscriptions.iter().map(|s| s.channel_id.clone()).collect();
                self.history = snap.history;
                self.saved = snap.saved;
                self.subscriptions = snap.subscriptions;
                self.filter_lists = snap.filter_lists;
                self.downloads = snap.downloads;
                Task::none()
            }
            Message::NoopResult(Err(e)) => {
                warn!(error = %e, "Background persistence operation failed");
                Task::none()
            }
            Message::NoopResult(Ok(())) => Task::none(),

            // --- Thumbnails ---
            Message::ThumbnailLoaded(url, res) => {
                self.thumbnail_in_flight.remove(&url);
                if let Ok(bytes) = res {
                    if let Ok(img) = image::load_from_memory(&bytes) {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        let handle = iced::widget::image::Handle::from_rgba(w, h, rgba.into_raw());
                        self.thumbnails.insert(url, handle);
                    }
                }
                Task::none()
            }

            // --- Settings: Playback & SponsorBlock ---
            Message::SetDefaultQuality(q) => {
                self.prefs.default_quality = q;
                self.persist_prefs_task()
            }
            Message::SetDefaultSpeed(sp) => {
                self.prefs.default_speed = sp;
                let _ = self.controller.player().set_speed(sp);
                self.persist_prefs_task()
            }
            Message::SetDefaultVolume(v) => {
                self.prefs.default_volume = v;
                let _ = self.controller.player().set_volume(v);
                self.persist_prefs_task()
            }
            Message::ToggleAutoplayNext(v) => {
                self.prefs.autoplay_next = v;
                self.persist_prefs_task()
            }
            Message::ToggleResumePlayback(v) => {
                self.prefs.resume_playback = v;
                self.persist_prefs_task()
            }
            Message::ToggleShowRelated(v) => {
                self.prefs.show_related_videos = v;
                self.persist_prefs_task()
            }
            Message::ToggleSponsorBlockEnabled(v) => {
                self.prefs.sponsorblock_enabled = v;
                self.persist_prefs_task()
            }
            Message::ToggleSponsorBlockAutoSkip(v) => {
                self.prefs.sponsorblock_auto_skip = v;
                self.persist_prefs_task()
            }
            Message::SponsorBlockApiUrlChanged(u) => {
                self.prefs.sponsorblock_api_url = u;
                Task::none()
            }
            Message::SaveSponsorBlockApiUrl => {
                self.sb_client
                    .set_base_url(self.prefs.sponsorblock_api_url.clone());
                self.settings_banner = Some("SponsorBlock API URL saved.".to_string());
                self.persist_prefs_task()
            }
            Message::ToggleSponsorCategoryEnabled(cat, enabled) => {
                let entry = self
                    .sb_prefs
                    .categories
                    .entry(cat)
                    .or_insert(CategoryPreference {
                        enabled,
                        auto_skip: cat.default_auto_skip(),
                    });
                entry.enabled = enabled;
                let pref = *entry;
                let db = self.db.clone();
                Task::perform(
                    async move {
                        db.save_sponsorblock_category(cat, pref)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::NoopResult,
                )
            }
            Message::ToggleSponsorCategoryAutoSkip(cat, auto_skip) => {
                let entry = self
                    .sb_prefs
                    .categories
                    .entry(cat)
                    .or_insert(CategoryPreference {
                        enabled: cat.default_enabled(),
                        auto_skip,
                    });
                entry.auto_skip = auto_skip;
                if auto_skip {
                    entry.enabled = true;
                }
                let pref = *entry;
                let db = self.db.clone();
                Task::perform(
                    async move {
                        db.save_sponsorblock_category(cat, pref)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::NoopResult,
                )
            }

            // --- Settings: Adblock ---
            Message::ToggleAdblockEnabled(v) => {
                self.prefs.adblock_enabled = v;
                self.adblock.set_enabled(v);
                self.persist_prefs_task()
            }
            Message::ToggleFilterListEnabled(id, enabled) => {
                let db = self.db.clone();
                let adblock = self.adblock.clone();
                Task::perform(
                    async move {
                        let _ = db.set_filter_list_enabled(id, enabled).await;
                        let lists = db.list_filter_lists().await.unwrap_or_default();
                        adblock.reload_from_lists(&lists);
                        lists
                    },
                    Message::FilterListsReloaded,
                )
            }
            Message::RefreshFilterList(id) => {
                let Some(entry) = self.filter_lists.iter().find(|l| l.id == id).cloned() else {
                    return Task::none();
                };
                let Some(url) = entry.url else {
                    return Task::none();
                };
                self.refreshing_filters = true;
                self.settings_banner = Some(format!("Downloading {}…", entry.name));
                let name = entry.name;
                Task::perform(
                    async move {
                        download_filter_list(&name, &url)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    move |res| Message::FilterListDownloaded(id, res),
                )
            }
            Message::RefreshAllFilterLists => {
                let targets: Vec<(i64, String, String)> = self
                    .filter_lists
                    .iter()
                    .filter(|l| l.enabled)
                    .filter_map(|l| Some((l.id, l.name.clone(), l.url.clone()?)))
                    .collect();
                if targets.is_empty() {
                    self.settings_banner =
                        Some("No enabled subscription URLs to update.".to_string());
                    return Task::none();
                }
                self.refreshing_filters = true;
                self.settings_banner = Some(format!("Updating {} filter list(s)…", targets.len()));
                let tasks = targets.into_iter().map(|(id, name, url)| {
                    Task::perform(
                        async move {
                            download_filter_list(&name, &url)
                                .await
                                .map_err(|e| e.to_string())
                        },
                        move |res| Message::FilterListDownloaded(id, res),
                    )
                });
                Task::batch(tasks)
            }
            Message::FilterListDownloaded(id, res) => {
                self.refreshing_filters = false;
                match res {
                    Ok(rules_text) => {
                        let count = crate::database::count_effective_rules(&rules_text);
                        self.settings_banner =
                            Some(format!("Updated filter list ({count} rules loaded)."));
                        let db = self.db.clone();
                        let adblock = self.adblock.clone();
                        Task::perform(
                            async move {
                                let _ = db.update_filter_list_rules(id, &rules_text).await;
                                let lists = db.list_filter_lists().await.unwrap_or_default();
                                adblock.reload_from_lists(&lists);
                                lists
                            },
                            Message::FilterListsReloaded,
                        )
                    }
                    Err(e) => {
                        self.settings_banner = Some(format!("Filter list update failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::NewFilterNameChanged(s) => {
                self.new_filter_name = s;
                Task::none()
            }
            Message::NewFilterUrlChanged(s) => {
                self.new_filter_url = s;
                Task::none()
            }
            Message::AddFilterListSubscription => {
                let name = self.new_filter_name.trim().to_string();
                let url = self.new_filter_url.trim().to_string();
                if name.is_empty() || url.is_empty() {
                    self.settings_banner = Some("Provide both a name and URL.".to_string());
                    return Task::none();
                }
                self.new_filter_name.clear();
                self.new_filter_url.clear();
                let db = self.db.clone();
                let adblock = self.adblock.clone();
                Task::perform(
                    async move {
                        let _ = db.add_filter_list(&name, Some(&url), "", true).await;
                        let lists = db.list_filter_lists().await.unwrap_or_default();
                        adblock.reload_from_lists(&lists);
                        lists
                    },
                    Message::FilterListsReloaded,
                )
            }
            Message::DeleteFilterList(id) => {
                let db = self.db.clone();
                let adblock = self.adblock.clone();
                Task::perform(
                    async move {
                        let _ = db.delete_filter_list(id).await;
                        let lists = db.list_filter_lists().await.unwrap_or_default();
                        adblock.reload_from_lists(&lists);
                        lists
                    },
                    Message::FilterListsReloaded,
                )
            }
            Message::CustomRulesChanged(s) => {
                self.custom_rules_text = s;
                Task::none()
            }
            Message::SaveCustomRules => {
                let normalized = self
                    .custom_rules_text
                    .split('|')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                let Some(id) = self
                    .filter_lists
                    .iter()
                    .find(|l| l.name == "User Custom Rules")
                    .map(|l| l.id)
                else {
                    return Task::none();
                };
                self.settings_banner =
                    Some("Custom filter rules saved and engine reloaded.".to_string());
                let db = self.db.clone();
                let adblock = self.adblock.clone();
                Task::perform(
                    async move {
                        let _ = db.update_filter_list_rules(id, &normalized).await;
                        let lists = db.list_filter_lists().await.unwrap_or_default();
                        adblock.reload_from_lists(&lists);
                        lists
                    },
                    Message::FilterListsReloaded,
                )
            }
            Message::FilterListsReloaded(lists) => {
                self.filter_lists = lists;
                Task::none()
            }
            Message::SttEndpointChanged(u) => {
                self.prefs.stt_endpoint_url = u;
                Task::none()
            }
            Message::SttApiKeyChanged(k) => {
                self.prefs.stt_api_key = k;
                Task::none()
            }
            Message::SttModelChanged(m) => {
                self.prefs.stt_model = m;
                Task::none()
            }
            Message::SttLanguageChanged(l) => {
                self.prefs.stt_language = l;
                Task::none()
            }
            Message::SaveSttSettings => {
                self.settings_banner = Some("Audio transcription settings saved.".to_string());
                self.persist_prefs_task()
            }
            Message::ClearBanner => {
                self.settings_banner = None;
                Task::none()
            }
        }
    }

    fn execute_gesture_action(&mut self, action: GestureAction) -> Task<Message> {
        let step = self.prefs.gesture_config.seek_step_seconds as f64;
        match action {
            GestureAction::None => Task::none(),
            GestureAction::TogglePause => self.update(Message::TogglePause),
            GestureAction::SeekBackward => self.update(Message::SeekRelative(-step)),
            GestureAction::SeekForward => self.update(Message::SeekRelative(step)),
            GestureAction::ToggleFullscreen => self.update(Message::ToggleFullscreen),
            GestureAction::ToggleMute => self.update(Message::ToggleMute),
            GestureAction::ManualSkip => self.update(Message::ManualSkipCurrent),
            GestureAction::ToggleAudioOnly => self.update(Message::ToggleAudioOnlyMode),
            GestureAction::SpeedBurst2x => {
                let next = if (self.snapshot.speed - 2.0).abs() < 0.05 {
                    1.0
                } else {
                    2.0
                };
                self.update(Message::SpeedSelected(next))
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let mode = self.prefs.theme;
        let t = PaletteTokens::for_mode(mode);

        let is_liked = self
            .controller
            .current_video()
            .map(|v| self.liked_ids.contains(&v.id))
            .unwrap_or(false);

        let content: Element<'_, Message> = match &self.route {
            Route::Home => home::view(
                mode,
                &self.history,
                &self.saved,
                &self.subscriptions,
                &self.thumbnails,
            ),
            Route::Shorts => shorts::view(
                mode,
                &self.shorts_feed,
                self.shorts_index,
                self.shorts_loading,
                self.shorts_error.as_deref(),
                &self.snapshot,
                self.controller.player().frame_buffer(),
                self.frame_revision,
                self.prefs.audio_only_mode,
                &self.prefs.gesture_config,
                &self.saved_ids,
            ),
            Route::Search => search::view(
                mode,
                &self.search_query,
                self.search_filter,
                self.search_loading,
                self.voice_recording,
                self.voice_transcribing,
                self.voice_status.as_deref(),
                &self.search_suggestions,
                self.search_error.as_deref(),
                self.search_results.as_ref(),
                &self.subscribed_ids,
                &self.saved_ids,
                &self.thumbnails,
            ),
            Route::Player => player::view(
                mode,
                self.fullscreen,
                self.controller.current_video(),
                self.current_details.as_ref(),
                self.controller.current_streams(),
                self.streams_loading,
                self.stream_error.as_deref(),
                &self.snapshot,
                self.controller.player().frame_buffer(),
                self.frame_revision,
                self.controller.segments(),
                self.prefs.sponsorblock_enabled,
                &self.sb_prefs,
                self.controller.active_skip_prompt.as_ref(),
                self.controller
                    .last_skip_banner
                    .as_ref()
                    .map(|(s, _)| s.as_str()),
                self.description_expanded,
                &self.saved_ids,
                &self.subscribed_ids,
                self.prefs.show_related_videos,
                self.prefs.autoplay_next,
                self.active_playlist_queue.len(),
                self.prefs.hardware_decoding,
                self.selected_quality_key.as_deref(),
                self.selected_audio_key.as_deref(),
                self.submit_drawer_open,
                &self.submit_start,
                &self.submit_end,
                self.submit_category,
                self.submit_status.as_deref(),
                self.prefs.audio_only_mode,
                &self.prefs.gesture_config,
                self.download_menu_open,
                self.download_status.as_deref(),
                is_liked,
                &self.current_chapters,
                match self.loop_mode {
                    1 => "Loop: Once",
                    2 => "Loop: Video",
                    3 => "Loop: Queue",
                    _ => "Loop: Off",
                },
                self.loop_mode != 0,
                &self.jump_timestamp_input,
                self.player_show_queue,
                &self.active_playlist_queue,
                self.active_playlist_index,
                &self.thumbnails,
            ),
            Route::Queue => channel::view_queue(
                mode,
                &self.active_playlist_queue,
                self.active_playlist_index,
                self.prefs.autoplay_next,
                &self.thumbnails,
            ),
            Route::Channel(_) => channel::view_channel(
                mode,
                self.active_channel.as_ref(),
                self.channel_loading,
                self.channel_error.as_deref(),
                self.channel_tab,
                &self.subscribed_ids,
                &self.thumbnails,
            ),
            Route::Playlist(_) => channel::view_playlist(
                mode,
                self.active_playlist.as_ref(),
                self.playlist_loading,
                self.playlist_error.as_deref(),
                &self.thumbnails,
            ),
            Route::History => channel::view_history(mode, &self.history, &self.thumbnails),
            Route::Saved => channel::view_saved(mode, &self.saved, &self.thumbnails),
            Route::Subscriptions => channel::view_subscriptions(mode, &self.subscriptions),
            Route::Downloads => channel::view_downloads(mode, &self.downloads, &self.downloads_dir_str),
            Route::Settings => settings::view(
                mode,
                &self.prefs,
                &self.sb_prefs,
                self.adblock.stats(),
                &self.filter_lists,
                &self.new_filter_name,
                &self.new_filter_url,
                &self.custom_rules_text,
                self.settings_banner.as_deref(),
                self.refreshing_filters,
            ),
        };

        if self.fullscreen && self.route == Route::Player {
            return container(content)
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }

        let ad_stats = self.adblock.stats();

        // Persistent Mockup-style Top Header Bar with global search, mic, and status pills
        let top_bar = container(
            row![
                text_input("Search videos, channels, playlists…", &self.search_query)
                    .padding([8, 12])
                    .size(13)
                    .on_input(Message::SearchInputChanged)
                    .on_submit(Message::SearchSubmitted(self.search_query.clone()))
                    .width(Length::FillPortion(5)),
                button(icons::search(t.frame_text, 16.0))
                    .padding([8, 12])
                    .style(primary_button_style(mode))
                    .on_press(Message::SearchSubmitted(self.search_query.clone())),
                button(icons::mic(
                    if self.voice_recording {
                        t.danger
                    } else {
                        t.text_primary
                    },
                    16.0,
                ))
                .padding([8, 10])
                .style(outline_button_style(mode))
                .on_press(Message::ToggleVoiceSearch),
                Space::new().width(Length::FillPortion(1)),
                container(
                    text(if self.init_error.is_some() {
                        "mpv offline"
                    } else {
                        "libmpv ready"
                    })
                    .size(11)
                    .color(if self.init_error.is_some() {
                        t.danger
                    } else {
                        t.success
                    }),
                )
                .padding([5, 10])
                .style(pill_style(mode)),
                container(
                    text(format!(
                        "Filter: {} rules, Blocked: {}",
                        ad_stats.loaded_rules, ad_stats.blocked_requests
                    ))
                    .size(11)
                    .color(t.text_secondary),
                )
                .padding([5, 10])
                .style(pill_style(mode)),
                button(icons::settings(t.text_primary, 16.0))
                    .padding([7, 9])
                    .style(outline_button_style(mode))
                    .on_press(Message::Navigate(Route::Settings)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([10, 20])
        .width(Length::Fill)
        .style(sidebar_style(mode));

        // Persistent Mini-Player bar (mockups 3 & 4) for Background Play when browsing other pages.
        let main_area: Element<'_, Message> =
            if !matches!(self.route, Route::Player | Route::Shorts)
                && self.controller.current_video().is_some()
            {
                if let Some(cv) = self.controller.current_video() {
                    let is_playing = self.snapshot.status == PlaybackStatus::Playing;
                    let thumb = cv
                        .thumbnail_url
                        .as_ref()
                        .and_then(|u| self.thumbnails.get(u))
                        .cloned();
                    let mini = container(
                        row![
                            button(thumbnail_box(thumb, "", 64.0, 36.0, mode))
                                .padding(0)
                                .style(crate::ui::ghost_button_style(mode))
                                .on_press(Message::Navigate(Route::Player)),
                            column![
                                text(truncate_text(&cv.title, 46))
                                    .size(13)
                                    .color(t.text_primary),
                                text(format!(
                                    "{} / {}{}",
                                    format_duration(self.snapshot.position_seconds),
                                    format_duration(self.snapshot.duration_seconds),
                                    if self.prefs.audio_only_mode {
                                        " · Audio-only"
                                    } else {
                                        ""
                                    }
                                ))
                                .size(11)
                                .color(t.text_secondary),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            button(text("Prev").size(12))
                                .padding([6, 12])
                                .style(primary_button_style(mode))
                                .on_press(Message::PlayPrevInQueue),
                            button(text(if is_playing { "Pause" } else { "Play" }).size(12))
                                .padding([6, 12])
                                .style(primary_button_style(mode))
                                .on_press(Message::TogglePause),
                            button(text("Next").size(12))
                                .padding([6, 12])
                                .style(primary_button_style(mode))
                                .on_press(Message::PlayNextInQueue),
                            button(text(if self.prefs.autoplay_next {
                                "Autoplay: ON"
                            } else {
                                "Autoplay: OFF"
                            })
                            .size(11))
                            .padding([6, 10])
                            .style(outline_button_style(mode))
                            .on_press(Message::ToggleAutoplayNext(!self.prefs.autoplay_next)),
                            button(text(if self.prefs.audio_only_mode {
                                "Video mode"
                            } else {
                                "Audio only"
                            })
                            .size(11))
                            .padding([6, 10])
                            .style(outline_button_style(mode))
                            .on_press(Message::ToggleAudioOnlyMode),
                            button(text("Open").size(11))
                                .padding([6, 10])
                                .style(outline_button_style(mode))
                                .on_press(Message::Navigate(Route::Player)),
                            button(text("Stop").size(11))
                                .padding([6, 10])
                                .style(outline_button_style(mode))
                                .on_press(Message::StopPlayback),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .padding([10, 16])
                    .width(Length::Fill)
                    .style(crate::ui::elevated_style(mode));

                    column![top_bar, content, mini]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                } else {
                    column![top_bar, content]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                }
            } else {
                column![top_bar, content]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            };

        let queue_label = format!("Queue ({})", self.active_playlist_queue.len());
        let icon_color = |active: bool| {
            if active {
                t.frame_text
            } else {
                t.text_secondary
            }
        };
        let nav_item_with_icon = |icon_el: iced::widget::svg::Svg<'static>, label: String, target: Route| {
            let active = std::mem::discriminant(&self.route) == std::mem::discriminant(&target);
            button(
                row![icon_el, text(label).size(13)]
                    .spacing(10)
                    .align_y(Alignment::Center),
            )
            .padding([9, 12])
            .width(Length::Fill)
            .style(nav_button_style(mode, active))
            .on_press(Message::Navigate(target))
        };

        let sidebar = container(
            column![
                row![
                    container(
                        iced::widget::image(self.app_icon.clone())
                            .width(38)
                            .height(38)
                            .content_fit(iced::ContentFit::Cover),
                    )
                    .style(move |_| container::Style {
                        border: iced::Border {
                            color: t.frame,
                            width: 1.5,
                            radius: iced::border::Radius::from(7.0),
                        },
                        ..Default::default()
                    }),
                    column![
                        text(APP_NAME).size(18).color(t.accent),
                        text("Retro media client").size(10).color(t.text_muted),
                    ]
                    .spacing(1),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding([4, 4]),
                Space::new().height(12),
                nav_item_with_icon(icons::home(icon_color(self.route == Route::Home), 17.0), "Home".to_string(), Route::Home),
                nav_item_with_icon(icons::shorts(icon_color(self.route == Route::Shorts), 17.0), "Shorts".to_string(), Route::Shorts),
                nav_item_with_icon(icons::search(icon_color(self.route == Route::Search), 17.0), "Search".to_string(), Route::Search),
                nav_item_with_icon(icons::player(icon_color(self.route == Route::Player), 17.0), "Player".to_string(), Route::Player),
                nav_item_with_icon(icons::queue(icon_color(self.route == Route::Queue), 17.0), queue_label, Route::Queue),
                Space::new().height(10),
                text("LIBRARY").size(10).color(t.text_muted),
                nav_item_with_icon(icons::history(icon_color(self.route == Route::History), 17.0), "Watch history".to_string(), Route::History),
                nav_item_with_icon(icons::saved(icon_color(self.route == Route::Saved), 17.0), "Saved videos".to_string(), Route::Saved),
                nav_item_with_icon(icons::subscriptions(icon_color(self.route == Route::Subscriptions), 17.0), "Subscriptions".to_string(), Route::Subscriptions),
                nav_item_with_icon(icons::downloads(icon_color(self.route == Route::Downloads), 17.0), "Downloads".to_string(), Route::Downloads),
                Space::new().height(Length::Fill),
                nav_item_with_icon(icons::settings(icon_color(self.route == Route::Settings), 17.0), "Settings".to_string(), Route::Settings),
                button(
                    text(if mode == ThemeMode::Dark {
                        "Switch to Light Mode"
                    } else {
                        "Switch to Dark Mode"
                    })
                    .size(12)
                )
                .padding([8, 12])
                .width(Length::Fill)
                .style(outline_button_style(mode))
                .on_press(Message::SetTheme(match mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                })),
            ]
            .spacing(5)
            .padding(14),
        )
        .width(214)
        .height(Length::Fill)
        .style(sidebar_style(mode));

        row![
            sidebar,
            container(main_area)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(t.bg.into()),
                    ..Default::default()
                }),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Start)
        .into()
    }

    fn advance_queue_or_related(&mut self) -> Option<Task<Message>> {
        if let Some(idx) = self.active_playlist_index {
            if idx + 1 < self.active_playlist_queue.len() {
                let next = self.active_playlist_queue[idx + 1].clone();
                self.active_playlist_index = Some(idx + 1);
                return Some(self.start_video(next));
            }
        } else if !self.active_playlist_queue.is_empty() {
            let next = self.active_playlist_queue[0].clone();
            self.active_playlist_index = Some(0);
            return Some(self.start_video(next));
        }
        if let Some(next) = self
            .current_details
            .as_ref()
            .and_then(|d| d.related_videos.first())
            .cloned()
        {
            return Some(self.start_video(next));
        }
        None
    }

    fn handle_shortcut(&mut self, key: Key, _modifiers: keyboard::Modifiers) -> Task<Message> {
        if self.route == Route::Shorts {
            return match key {
                Key::Named(Named::ArrowDown) => self.update(Message::ShortNext),
                Key::Named(Named::ArrowUp) => self.update(Message::ShortPrev),
                Key::Named(Named::Space) => self.update(Message::TogglePause),
                Key::Character(ref ch) if ch.eq_ignore_ascii_case("m") => {
                    self.update(Message::ToggleMute)
                }
                _ => Task::none(),
            };
        }
        if self.route != Route::Player {
            return Task::none();
        }
        let step = self.prefs.gesture_config.seek_step_seconds as f64;
        match key {
            Key::Named(Named::Space) => self.update(Message::TogglePause),
            Key::Named(Named::ArrowLeft) => self.update(Message::SeekRelative(-5.0)),
            Key::Named(Named::ArrowRight) => self.update(Message::SeekRelative(5.0)),
            Key::Named(Named::ArrowUp) => {
                self.update(Message::VolumeChanged((self.snapshot.volume + 5.0).min(100.0)))
            }
            Key::Named(Named::ArrowDown) => {
                self.update(Message::VolumeChanged((self.snapshot.volume - 5.0).max(0.0)))
            }
            Key::Named(Named::Escape) => self.update(Message::ExitFullscreen),
            Key::Character(ref ch) => match ch.to_ascii_lowercase().as_str() {
                "k" => self.update(Message::TogglePause),
                "j" => self.update(Message::SeekRelative(-step)),
                "l" => self.update(Message::SeekRelative(step)),
                "m" => self.update(Message::ToggleMute),
                "f" => self.update(Message::ToggleFullscreen),
                "s" => self.update(Message::ManualSkipCurrent),
                "a" => self.update(Message::ToggleAudioOnlyMode),
                _ => Task::none(),
            },
            _ => Task::none(),
        }
    }

    fn start_video(&mut self, summary: VideoSummary) -> Task<Message> {
        let mut tasks = Vec::new();
        if let Some((prev_id, pos, dur)) = self.controller.flush_progress() {
            let db = self.db.clone();
            tasks.push(Task::perform(
                async move {
                    db.save_progress(&prev_id, pos, Some(dur))
                        .await
                        .map_err(|e| e.to_string())
                },
                Message::NoopResult,
            ));
        }

        let vid = summary.id.clone();
        let audio_only = self.prefs.audio_only_mode;
        self.route = Route::Player;
        self.streams_loading = true;
        self.stream_error = None;
        self.description_expanded = false;
        self.current_chapters.clear();
        self.current_details = None;
        self.submit_drawer_open = false;
        self.submit_status = None;
        self.download_menu_open = false;
        self.download_status = None;
        self.stream_generation = self.stream_generation.wrapping_add(1);
        let generation = self.stream_generation;

        let db_rec = self.db.clone();
        let rec_summary = summary.clone();
        tasks.push(Task::perform(
            async move {
                let _ = db_rec.record_watch(&rec_summary, 0.0).await;
                load_db_snapshot(&db_rec).await
            },
            Message::DbRefreshed,
        ));

        let db_prog = self.db.clone();
        let provider_streams = Arc::clone(&self.provider);
        let preferred_quality = if audio_only {
            QualityPreset::AudioOnly
        } else {
            self.prefs.default_quality
        };
        let resume_enabled = self.prefs.resume_playback;
        let vid_s = vid.clone();
        let stream_task = Task::perform(
            async move {
                let resume = if resume_enabled {
                    db_prog
                        .get_progress(&vid_s)
                        .await
                        .ok()
                        .flatten()
                        .map(|p| {
                            if let Some(d) = p.duration_seconds {
                                if d > 30.0 && p.position_seconds > d - 15.0 {
                                    return 0.0;
                                }
                            }
                            p.position_seconds
                        })
                        .unwrap_or(0.0)
                } else {
                    0.0
                };
                let res = provider_streams
                    .resolve_streams(&vid_s, preferred_quality, false)
                    .await
                    .map_err(|e| e.to_string());
                (resume, res)
            },
            move |(resume, res)| Message::StreamsResolved {
                video_id: vid.clone(),
                generation,
                is_recovery: false,
                resume_position: resume,
                audio_only,
                result: res,
            },
        );
        let _ = self.controller.player().stop();
        self.current_details = Some(VideoDetails {
            id: summary.id.clone(),
            title: summary.title.clone(),
            description: "Loading video metadata…".to_string(),
            channel_id: summary.channel_id.clone(),
            channel_name: summary.channel_name.clone(),
            channel_avatar_url: summary.channel_avatar_url.clone(),
            subscriber_count_text: None,
            thumbnail_url: summary.thumbnail_url.clone(),
            duration_seconds: summary.duration_seconds,
            view_count: None,
            view_count_text: summary.view_count_text.clone(),
            like_count_text: None,
            published_text: summary.published_text.clone(),
            upload_date: None,
            keywords: Vec::new(),
            is_live: summary.is_live,
            related_videos: Vec::new(),
            captions: Vec::new(),
        });
        tasks.push(stream_task);

        let provider_det = Arc::clone(&self.provider);
        let vid_d = summary.id.clone();
        let vid_d_msg = summary.id.clone();
        tasks.push(Task::perform(
            async move {
                provider_det
                    .get_video_details(&vid_d)
                    .await
                    .map_err(|e| e.to_string())
            },
            move |res| Message::VideoDetailsLoaded(vid_d_msg, res),
        ));

        if self.prefs.sponsorblock_enabled {
            let sb = self.sb_client.clone();
            let cache = self.cache.clone();
            let vid_sb = self
                .current_details
                .as_ref()
                .map(|d| d.id.clone())
                .unwrap_or_default();
            let vid_sb_msg = vid_sb.clone();
            let enabled_cats = self.sb_prefs.enabled_categories();
            tasks.push(Task::perform(
                async move {
                    if let Some(cached) = cache.sponsor_segments.get(&vid_sb).await {
                        return Ok(cached);
                    }
                    let segs = sb
                        .fetch_segments(&vid_sb, &enabled_cats)
                        .await
                        .map_err(|e| e.to_string())?;
                    cache.sponsor_segments.insert(vid_sb, segs.clone()).await;
                    Ok(segs)
                },
                move |res| Message::SponsorSegmentsLoaded(vid_sb_msg, res),
            ));
        }

        Task::batch(tasks)
    }

    fn start_short_playback(&mut self, summary: VideoSummary) -> Task<Message> {
        let vid = summary.id.clone();
        let audio_only = self.prefs.audio_only_mode;
        self.stream_error = None;
        self.streams_loading = true;
        self.stream_generation = self.stream_generation.wrapping_add(1);
        let generation = self.stream_generation;
        self.controller.player().set_render_size(540, 960);
        let _ = self.controller.player().stop();
        self.current_details = Some(VideoDetails {
            id: summary.id.clone(),
            title: summary.title.clone(),
            description: String::new(),
            channel_id: summary.channel_id.clone(),
            channel_name: summary.channel_name.clone(),
            channel_avatar_url: summary.channel_avatar_url.clone(),
            subscriber_count_text: None,
            thumbnail_url: summary.thumbnail_url.clone(),
            duration_seconds: summary.duration_seconds,
            view_count: None,
            view_count_text: summary.view_count_text.clone(),
            like_count_text: None,
            published_text: summary.published_text.clone(),
            upload_date: None,
            keywords: Vec::new(),
            is_live: false,
            related_videos: Vec::new(),
            captions: Vec::new(),
        });
        let provider_s = Arc::clone(&self.provider);
        let vid_s = vid.clone();
        let pref = if audio_only {
            QualityPreset::AudioOnly
        } else {
            QualityPreset::P720
        };
        let mut tasks = vec![Task::perform(
            async move {
                provider_s
                    .resolve_streams(&vid_s, pref, false)
                    .await
                    .map_err(|e| e.to_string())
            },
            move |res| Message::StreamsResolved {
                video_id: vid.clone(),
                generation,
                is_recovery: false,
                resume_position: 0.0,
                audio_only,
                result: res,
            },
        )];
        let db_rec = self.db.clone();
        tasks.push(Task::perform(
            async move {
                let _ = db_rec.record_watch(&summary, 0.0).await;
                load_db_snapshot(&db_rec).await
            },
            Message::DbRefreshed,
        ));
        Task::batch(tasks)
    }

    fn current_pending_video(&self, video_id: &str) -> Option<VideoSummary> {
        if let Some(d) = self.current_details.as_ref() {
            if d.id == video_id {
                return Some(summary_from_details(d));
            }
        }
        self.controller.current_video().cloned()
    }

    fn resolve_streams_task(
        &mut self,
        video_id: String,
        force_refresh: bool,
        resume_position: f64,
        audio_only: bool,
    ) -> Task<Message> {
        self.stream_generation = self.stream_generation.wrapping_add(1);
        let generation = self.stream_generation;
        self.streams_loading = true;
        let provider = Arc::clone(&self.provider);
        let quality = if audio_only {
            QualityPreset::AudioOnly
        } else {
            self.prefs.default_quality
        };
        let vid_clone = video_id.clone();
        Task::perform(
            async move {
                provider
                    .resolve_streams(&vid_clone, quality, force_refresh)
                    .await
                    .map_err(|e| e.to_string())
            },
            move |res| Message::StreamsResolved {
                video_id,
                generation,
                is_recovery: force_refresh,
                resume_position,
                audio_only,
                result: res,
            },
        )
    }

    fn queue_thumbnail(&mut self, url: String) -> Task<Message> {
        if url.is_empty()
            || self.thumbnails.contains_key(&url)
            || self.thumbnail_in_flight.contains(&url)
        {
            return Task::none();
        }
        self.thumbnail_in_flight.insert(url.clone());
        let cache = self.cache.clone();
        let http = self.http.clone();
        let adblock = self.adblock.clone();
        let url_msg = url.clone();
        Task::perform(
            async move {
                if let Some(cached) = cache.thumbnails.get(&url).await {
                    return Ok(cached.to_vec());
                }
                let bytes = fetch_filtered_bytes(
                    &http,
                    &adblock,
                    &url,
                    "https://www.youtube.com/",
                    Some("image"),
                )
                .await
                .map_err(|e| e.to_string())?;
                cache.thumbnails.insert(url, bytes.clone()).await;
                Ok(bytes.to_vec())
            },
            move |res| Message::ThumbnailLoaded(url_msg, res),
        )
    }

    fn persist_prefs_task(&self) -> Task<Message> {
        let db = self.db.clone();
        let prefs = self.prefs.clone();
        Task::perform(
            async move { db.save_preferences(&prefs).await.map_err(|e| e.to_string()) },
            Message::NoopResult,
        )
    }

    fn refresh_db_task(&self) -> Task<Message> {
        let db = self.db.clone();
        Task::perform(async move { load_db_snapshot(&db).await }, Message::DbRefreshed)
    }
}

pub async fn load_db_snapshot(db: &Database) -> DbSnapshot {
    DbSnapshot {
        history: db.list_history(100).await.unwrap_or_default(),
        saved: db.list_saved_videos().await.unwrap_or_default(),
        subscriptions: db.list_subscriptions().await.unwrap_or_default(),
        filter_lists: db.list_filter_lists().await.unwrap_or_default(),
        downloads: db.list_downloads().await.unwrap_or_default(),
    }
}

struct FallbackNullPlayer {
    snapshot: PlayerSnapshot,
    frames: crate::player::FrameBuffer,
    error: String,
}

impl FallbackNullPlayer {
    fn new(error: String) -> Self {
        Self {
            snapshot: PlayerSnapshot {
                status: PlaybackStatus::Error,
                last_error: Some(format!("libmpv unavailable: {error}")),
                ..Default::default()
            },
            frames: Arc::new(std::sync::Mutex::new(crate::player::SharedVideoFrame::default())),
            error,
        }
    }
}

impl MediaPlayer for FallbackNullPlayer {
    fn load(&self, _: crate::player::LoadMediaRequest) -> Result<(), crate::player::PlayerError> {
        Err(crate::player::PlayerError::Init(self.error.clone()))
    }
    fn set_paused(&self, _: bool) -> Result<(), crate::player::PlayerError> {
        Err(crate::player::PlayerError::Init(self.error.clone()))
    }
    fn toggle_pause(&self) -> Result<(), crate::player::PlayerError> {
        Err(crate::player::PlayerError::Init(self.error.clone()))
    }
    fn stop(&self) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn seek_absolute(&self, _: f64) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn seek_relative(&self, _: f64) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_volume(&self, _: f64) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_muted(&self, _: bool) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_speed(&self, _: f64) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_audio_track(&self, _: i64) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_sub_track(&self, _: Option<i64>) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_hwdec(&self, _: bool) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_video_enabled(&self, _: bool) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn add_external_audio(&self, _: &str) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn add_external_subtitle(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Result<(), crate::player::PlayerError> { Ok(()) }
    fn set_render_size(&self, _: u32, _: u32) {}
    fn snapshot(&self) -> PlayerSnapshot { self.snapshot.clone() }
    fn frame_buffer(&self) -> crate::player::FrameBuffer { Arc::clone(&self.frames) }
}

#[allow(dead_code)]
fn _assert_types(_: ResolvedStreams, _: ProviderError) {}

fn copy_to_clipboard(text: &str) {
    let val = text.to_string();
    std::thread::spawn(move || {
        #[cfg(target_os = "windows")]
        {
            let escaped = val.replace('\'', "''");
            let _ = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    &format!("Set-Clipboard -Value '{escaped}'"),
                ])
                .status();
        }
        #[cfg(target_os = "linux")]
        {
            use std::io::Write;
            if let Ok(mut child) = std::process::Command::new("wl-copy")
                .stdin(std::process::Stdio::piped())
                .spawn()
                .or_else(|_| {
                    std::process::Command::new("xclip")
                        .args(["-selection", "clipboard"])
                        .stdin(std::process::Stdio::piped())
                        .spawn()
                })
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(val.as_bytes());
                }
                let _ = child.wait();
            }
        }
    });
}

fn parse_jump_timestamp(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if !t.contains(':') {
        return t.parse::<f64>().ok().filter(|v| *v >= 0.0);
    }
    let parts: Vec<&str> = t.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut secs: u64 = 0;
    for (i, part) in parts.iter().enumerate() {
        let v = part.trim().parse::<u64>().ok()?;
        if i > 0 && v >= 60 {
            return None;
        }
        secs = secs.checked_mul(60)?.checked_add(v)?;
    }
    Some(secs as f64)
}
