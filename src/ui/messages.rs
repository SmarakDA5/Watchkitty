use crate::models::{
    ChannelDetails, ChannelSummary, DownloadEntry, DownloadMode, FilterListEntry, GestureAction,
    HorizontalGesture, PlaylistDetails, QualityPreset, ScrollGesture, SearchFilter, SearchResults,
    ThemeMode, VerticalGesture, VideoDetails, VideoSummary,
};
use crate::sponsorblock::{SkipSegment, SponsorCategory};
use iced::window;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Route {
    #[default]
    Home,
    Shorts,
    Search,
    Player,
    Queue,
    Channel(String),
    Playlist(String),
    History,
    Saved,
    Subscriptions,
    Downloads,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChannelTab {
    #[default]
    Videos,
    Playlists,
    About,
}

#[derive(Debug, Clone)]
pub enum Message {
    // Navigation & window
    Navigate(Route),
    ToggleFullscreen,
    ExitFullscreen,
    SetWindowId(Option<window::Id>),
    SetTheme(ThemeMode),
    GlobalEvent(iced::Event),

    // Periodic ticks
    Tick,
    FrameTick,

    // Search
    SearchInputChanged(String),
    SearchSubmitted(String),
    CancelSearch,
    SetSearchFilter(SearchFilter),
    SearchFinished(u64, Result<SearchResults, String>),
    SearchSuggestionsLoaded(String, Result<Vec<String>, String>),
    ToggleVoiceSearch,
    VoiceTranscriptionFinished(Result<String, String>),

    // Shorts
    LoadShorts,
    ShortsLoaded(Result<Vec<VideoSummary>, String>),
    ShortNext,
    ShortPrev,

    // Video playback & loading
    OpenVideo(VideoSummary),
    VideoDetailsLoaded(String, Result<VideoDetails, String>),
    CopyVideoLink(String),
    ToggleLocalLike(String),
    CycleLoopMode,
    TimestampJumpChanged(String),
    SubmitTimestampJump,
    TogglePlayerSidebarQueue(bool),
    StreamsResolved {
        video_id: String,
        generation: u64,
        is_recovery: bool,
        resume_position: f64,
        audio_only: bool,
        result: Result<crate::models::ResolvedStreams, String>,
    },
    SponsorSegmentsLoaded(String, Result<Vec<SkipSegment>, String>),

    // Player controls
    TogglePause,
    StopPlayback,
    SeekAbsolute(f64),
    SeekRelative(f64),
    VolumeChanged(f64),
    ToggleMute,
    SpeedSelected(f64),
    QualitySelected(String),
    AudioFormatSelected(String),
    AudioTrackSelected(i64),
    SubtitleTrackSelected(Option<i64>),
    ToggleHwdec(bool),
    ToggleAudioOnlyMode,
    ToggleBackgroundPlay(bool),
    ToggleDescriptionExpanded,

    // Customizable gesture execution & settings
    TriggerGesture(GestureAction),
    ScrollOnVideo(f32),
    SetGestureSeekStep(u32),
    SetDoubleTapLeft(GestureAction),
    SetDoubleTapCenter(GestureAction),
    SetDoubleTapRight(GestureAction),
    SetLongPressGesture(GestureAction),
    SetVerticalSwipeLeft(VerticalGesture),
    SetVerticalSwipeRight(VerticalGesture),
    SetHorizontalSwipe(HorizontalGesture),
    SetScrollGesture(ScrollGesture),

    // Downloads (Video + Audio, Video only, Audio only)
    ToggleDownloadMenu,
    StartDownload(DownloadMode),
    DownloadFinished(Result<String, String>),
    DeleteDownload(i64),

    // SponsorBlock actions
    ManualSkipCurrent,
    SkipNextSegment,
    ToggleSubmitDrawer,
    SubmitSetStartNow,
    SubmitSetEndNow,
    SubmitStartInput(String),
    SubmitEndInput(String),
    SubmitCategorySelected(SponsorCategory),
    SubmitSegment,
    SubmitSegmentResult(Result<String, String>),

    // Queue & Autoplay
    AddToQueue(VideoSummary),
    RemoveFromQueue(usize),
    MoveQueueItem(usize, i32),
    PlayQueueIndex(usize),
    ClearQueue,
    PlayNextInQueue,
    PlayPrevInQueue,

    // Channels & Playlists
    OpenChannel(String),
    ChannelLoaded(String, Result<ChannelDetails, String>),
    SetChannelTab(ChannelTab),
    OpenPlaylist(String),
    PlaylistLoaded(String, Result<PlaylistDetails, String>),
    PlayPlaylistFrom(usize),

    // Persistence (History / Saved / Subscriptions / Downloads)
    ToggleSaveVideo(VideoSummary),
    ToggleSubscribe(ChannelSummary),
    RemoveHistoryItem(String),
    ClearHistory,
    DbRefreshed(DbSnapshot),
    NoopResult(Result<(), String>),

    // Thumbnails
    ThumbnailLoaded(String, Result<Vec<u8>, String>),

    // Settings: Playback & SponsorBlock
    SetDefaultQuality(QualityPreset),
    SetDefaultSpeed(f64),
    SetDefaultVolume(f64),
    ToggleAutoplayNext(bool),
    ToggleResumePlayback(bool),
    ToggleShowRelated(bool),
    ToggleSponsorBlockEnabled(bool),
    ToggleSponsorBlockAutoSkip(bool),
    SponsorBlockApiUrlChanged(String),
    SaveSponsorBlockApiUrl,
    ToggleSponsorCategoryEnabled(SponsorCategory, bool),
    ToggleSponsorCategoryAutoSkip(SponsorCategory, bool),

    // Settings: Adblock filters
    ToggleAdblockEnabled(bool),
    ToggleFilterListEnabled(i64, bool),
    RefreshFilterList(i64),
    RefreshAllFilterLists,
    FilterListDownloaded(i64, Result<String, String>),
    NewFilterNameChanged(String),
    NewFilterUrlChanged(String),
    AddFilterListSubscription,
    DeleteFilterList(i64),
    CustomRulesChanged(String),
    SaveCustomRules,
    FilterListsReloaded(Vec<FilterListEntry>),

    // Settings: Audio Transcription (Voice Search)
    SttEndpointChanged(String),
    SttApiKeyChanged(String),
    SttModelChanged(String),
    SttLanguageChanged(String),
    SaveSttSettings,

    // Status toast dismissal
    ClearBanner,
}

#[derive(Debug, Clone)]
pub struct DbSnapshot {
    pub history: Vec<crate::models::WatchHistoryEntry>,
    pub saved: Vec<crate::models::SavedVideo>,
    pub subscriptions: Vec<crate::models::SubscriptionEntry>,
    pub filter_lists: Vec<FilterListEntry>,
    pub downloads: Vec<DownloadEntry>,
}

#[derive(Debug, Clone)]
pub struct QualityChoice {
    pub label: String,
    pub key: String,
}

impl std::fmt::Display for QualityChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

impl PartialEq for QualityChoice {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl Eq for QualityChoice {}

#[derive(Debug, Clone)]
pub struct TrackChoice {
    pub label: String,
    pub id: Option<i64>,
}

impl std::fmt::Display for TrackChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

impl PartialEq for TrackChoice {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.label == other.label
    }
}
impl Eq for TrackChoice {}

#[derive(Debug, Clone, Copy)]
pub struct SpeedChoice(pub f64);

impl std::fmt::Display for SpeedChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.2}x", self.0)
    }
}

impl PartialEq for SpeedChoice {
    fn eq(&self, other: &Self) -> bool {
        (self.0 - other.0).abs() < 0.001
    }
}
impl Eq for SpeedChoice {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekStepChoice(pub u32);

impl std::fmt::Display for SeekStepChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}s", self.0)
    }
}
