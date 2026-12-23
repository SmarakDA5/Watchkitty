use serde::{Deserialize, Serialize};
use std::fmt;

/// Theme mode persisted in SQLite user preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => ThemeMode::Light,
            _ => ThemeMode::Dark,
        }
    }
}

/// Preferred video quality cap used during stream resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum QualityPreset {
    P2160,
    P1440,
    #[default]
    P1080,
    P720,
    P480,
    P360,
    AudioOnly,
}

impl QualityPreset {
    pub const ALL: &'static [QualityPreset] = &[
        QualityPreset::P2160,
        QualityPreset::P1440,
        QualityPreset::P1080,
        QualityPreset::P720,
        QualityPreset::P480,
        QualityPreset::P360,
        QualityPreset::AudioOnly,
    ];

    pub fn max_height(self) -> Option<u32> {
        match self {
            QualityPreset::P2160 => Some(2160),
            QualityPreset::P1440 => Some(1440),
            QualityPreset::P1080 => Some(1080),
            QualityPreset::P720 => Some(720),
            QualityPreset::P480 => Some(480),
            QualityPreset::P360 => Some(360),
            QualityPreset::AudioOnly => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            QualityPreset::P2160 => "2160p (4K)",
            QualityPreset::P1440 => "1440p (2K)",
            QualityPreset::P1080 => "1080p (HD)",
            QualityPreset::P720 => "720p (HD)",
            QualityPreset::P480 => "480p",
            QualityPreset::P360 => "360p",
            QualityPreset::AudioOnly => "Audio only",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            QualityPreset::P2160 => "2160p",
            QualityPreset::P1440 => "1440p",
            QualityPreset::P1080 => "1080p",
            QualityPreset::P720 => "720p",
            QualityPreset::P480 => "480p",
            QualityPreset::P360 => "360p",
            QualityPreset::AudioOnly => "audio",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "2160p" => QualityPreset::P2160,
            "1440p" => QualityPreset::P1440,
            "1080p" => QualityPreset::P1080,
            "720p" => QualityPreset::P720,
            "480p" => QualityPreset::P480,
            "360p" => QualityPreset::P360,
            "audio" => QualityPreset::AudioOnly,
            _ => QualityPreset::P1080,
        }
    }
}

impl fmt::Display for QualityPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumbnail {
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoSummary {
    pub id: String,
    pub title: String,
    pub channel_id: Option<String>,
    pub channel_name: String,
    pub channel_avatar_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<u64>,
    pub duration_text: Option<String>,
    pub view_count_text: Option<String>,
    pub published_text: Option<String>,
    pub is_live: bool,
    pub description_snippet: Option<String>,
}

impl VideoSummary {
    pub fn formatted_duration(&self) -> String {
        if let Some(secs) = self.duration_seconds {
            format_duration(secs as f64)
        } else if let Some(ref text) = self.duration_text {
            text.clone()
        } else if self.is_live {
            "LIVE".to_string()
        } else {
            String::new()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSummary {
    pub id: String,
    pub name: String,
    pub handle: Option<String>,
    pub avatar_url: Option<String>,
    pub subscriber_count_text: Option<String>,
    pub description_snippet: Option<String>,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub id: String,
    pub title: String,
    pub channel_id: Option<String>,
    pub channel_name: Option<String>,
    pub thumbnail_url: Option<String>,
    pub video_count_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResults {
    pub query: String,
    pub videos: Vec<VideoSummary>,
    pub channels: Vec<ChannelSummary>,
    pub playlists: Vec<PlaylistSummary>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchFilter {
    #[default]
    All,
    Videos,
    Channels,
    Playlists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionTrack {
    pub language_code: String,
    pub name: String,
    pub url: String,
    pub is_auto_generated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamFormat {
    pub itag: Option<u32>,
    pub url: String,
    pub mime_type: String,
    pub codec: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    pub bitrate: Option<u64>,
    pub content_length: Option<u64>,
    pub has_video: bool,
    pub has_audio: bool,
    pub quality_label: String,
    pub audio_language: Option<String>,
    pub is_adaptive: bool,
}

impl StreamFormat {
    pub fn display_label(&self) -> String {
        let kind = match (self.has_video, self.has_audio) {
            (true, true) => "muxed",
            (true, false) => "video",
            (false, true) => "audio",
            (false, false) => "unknown",
        };
        let lang = self
            .audio_language
            .as_deref()
            .map(|l| format!(" [{l}]"))
            .unwrap_or_default();
        let fps = self
            .fps
            .filter(|&f| f > 30)
            .filter(|&f| !self.quality_label.contains(&format!("{f}")))
            .map(|f| format!(" {f}fps"))
            .unwrap_or_default();
        let br = self
            .bitrate
            .map(|b| format!(" {}kbps", b / 1000))
            .unwrap_or_default();
        format!("{}{}{} ({kind}){br}", self.quality_label, fps, lang)
    }
}

/// Resolved playback media bundle, supporting both muxed and separate video+audio streams.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedStreams {
    pub video_id: String,
    pub video_url: String,
    pub audio_url: Option<String>,
    pub video_format: Option<StreamFormat>,
    pub audio_format: Option<StreamFormat>,
    pub all_formats: Vec<StreamFormat>,
    pub captions: Vec<CaptionTrack>,
    pub hls_manifest_url: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub referer: Option<String>,
    #[serde(default)]
    pub client_name: Option<String>,
    pub resolved_at_unix: i64,
    pub expires_at_unix: Option<i64>,
}

impl ResolvedStreams {
    pub fn is_likely_expired(&self, now_unix: i64) -> bool {
        if let Some(exp) = self.expires_at_unix {
            now_unix + 90 >= exp
        } else {
            // YouTube signed URLs typically expire in ~6 hours; treat >5h as stale.
            now_unix - self.resolved_at_unix > 5 * 3600
        }
    }

    pub fn video_quality_choices(&self) -> Vec<StreamFormat> {
        let mut out: Vec<StreamFormat> = self
            .all_formats
            .iter()
            .filter(|f| f.has_video)
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            b.height
                .unwrap_or(0)
                .cmp(&a.height.unwrap_or(0))
                .then_with(|| b.fps.unwrap_or(0).cmp(&a.fps.unwrap_or(0)))
                .then_with(|| b.has_audio.cmp(&a.has_audio))
                .then_with(|| b.bitrate.unwrap_or(0).cmp(&a.bitrate.unwrap_or(0)))
        });
        out
    }

    pub fn audio_choices(&self) -> Vec<StreamFormat> {
        let mut out: Vec<StreamFormat> = self
            .all_formats
            .iter()
            .filter(|f| f.has_audio && !f.has_video)
            .cloned()
            .collect();
        out.sort_by(|a, b| b.bitrate.unwrap_or(0).cmp(&a.bitrate.unwrap_or(0)));
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoDetails {
    pub id: String,
    pub title: String,
    pub description: String,
    pub channel_id: Option<String>,
    pub channel_name: String,
    pub channel_avatar_url: Option<String>,
    pub subscriber_count_text: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<u64>,
    pub view_count: Option<u64>,
    pub view_count_text: Option<String>,
    pub like_count_text: Option<String>,
    pub published_text: Option<String>,
    pub upload_date: Option<String>,
    pub keywords: Vec<String>,
    pub is_live: bool,
    pub related_videos: Vec<VideoSummary>,
    pub captions: Vec<CaptionTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoComment {
    pub id: String,
    pub author_name: String,
    pub author_avatar_url: Option<String>,
    pub text: String,
    pub published_text: Option<String>,
    pub like_count_text: Option<String>,
    pub reply_count: u64,
    pub is_pinned: bool,
    pub is_channel_owner: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoChapter {
    pub title: String,
    pub start_seconds: f64,
}

/// Extract clickable chapters from description lines like `0:00 Intro`, `02:15 - Setup`, `1:03:20 Q&A`.
pub fn parse_chapters_from_description(
    description: &str,
    duration_seconds: Option<u64>,
) -> Vec<VideoChapter> {
    let max_secs = duration_seconds.map(|d| d as f64).unwrap_or(f64::MAX);
    let mut chapters: Vec<VideoChapter> = Vec::new();
    for raw_line in description.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Look for a leading timestamp token (optionally wrapped in parentheses or brackets).
        let stripped = line.trim_start_matches(['(', '[', '-', '•', '*']).trim_start();
        let mut split_at = None;
        for (idx, ch) in stripped.char_indices() {
            if !ch.is_ascii_digit() && ch != ':' {
                split_at = Some(idx);
                break;
            }
        }
        let Some(end_idx) = split_at else {
            continue;
        };
        let ts_token = &stripped[..end_idx];
        if !ts_token.contains(':') {
            continue;
        }
        let parts: Vec<&str> = ts_token.split(':').collect();
        if parts.len() < 2 || parts.len() > 3 {
            continue;
        }
        let mut secs: u64 = 0;
        let mut valid = true;
        for (i, p) in parts.iter().enumerate() {
            if p.is_empty() || p.len() > 3 {
                valid = false;
                break;
            }
            match p.parse::<u64>() {
                Ok(v) if i == 0 || v < 60 => secs = secs * 60 + v,
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid || (secs as f64) > max_secs {
            continue;
        }
        let title = stripped[end_idx..]
            .trim_start_matches([')', ']', '-', '–', '—', ':', '|', ' '])
            .trim();
        if title.is_empty() {
            continue;
        }
        if chapters.last().map(|c| (c.start_seconds - secs as f64).abs() < 0.5).unwrap_or(false) {
            continue;
        }
        chapters.push(VideoChapter {
            title: title.to_string(),
            start_seconds: secs as f64,
        });
    }
    if chapters.len() >= 2 && chapters[0].start_seconds < 15.0 {
        chapters.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
        chapters
    } else {
        Vec::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelDetails {
    pub id: String,
    pub name: String,
    pub handle: Option<String>,
    pub description: String,
    pub avatar_url: Option<String>,
    pub banner_url: Option<String>,
    pub subscriber_count_text: Option<String>,
    pub video_count_text: Option<String>,
    pub videos: Vec<VideoSummary>,
    pub playlists: Vec<PlaylistSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistDetails {
    pub id: String,
    pub title: String,
    pub description: String,
    pub channel_id: Option<String>,
    pub channel_name: Option<String>,
    pub thumbnail_url: Option<String>,
    pub video_count_text: Option<String>,
    pub videos: Vec<VideoSummary>,
}

// --- Persistence models ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchHistoryEntry {
    pub video_id: String,
    pub title: String,
    pub channel_id: Option<String>,
    pub channel_name: String,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<u64>,
    pub watched_at: String,
    pub position_seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedVideo {
    pub video_id: String,
    pub title: String,
    pub channel_id: Option<String>,
    pub channel_name: String,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<u64>,
    pub saved_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionEntry {
    pub channel_id: String,
    pub channel_name: String,
    pub handle: Option<String>,
    pub avatar_url: Option<String>,
    pub subscriber_count_text: Option<String>,
    pub subscribed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackProgress {
    pub video_id: String,
    pub position_seconds: f64,
    pub duration_seconds: Option<f64>,
    pub updated_at: String,
}

/// Download mode requested by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DownloadMode {
    #[default]
    VideoAndAudio,
    VideoOnly,
    AudioOnly,
}

impl DownloadMode {
    pub fn as_str(self) -> &'static str {
        match self {
            DownloadMode::VideoAndAudio => "video_audio",
            DownloadMode::VideoOnly => "video_only",
            DownloadMode::AudioOnly => "audio_only",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "video_only" | "video" => DownloadMode::VideoOnly,
            "audio_only" | "audio" => DownloadMode::AudioOnly,
            _ => DownloadMode::VideoAndAudio,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DownloadMode::VideoAndAudio => "Video + Audio",
            DownloadMode::VideoOnly => "Video only",
            DownloadMode::AudioOnly => "Audio only",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub id: i64,
    pub video_id: String,
    pub title: String,
    pub channel_name: String,
    pub mode: DownloadMode,
    pub file_path: String,
    pub secondary_path: Option<String>,
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub status: String,
    pub error_message: Option<String>,
    pub created_at: String,
}

/// Action triggered by a customizable tap/double-tap/long-press gesture in the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GestureAction {
    None,
    #[default]
    TogglePause,
    SeekBackward,
    SeekForward,
    ToggleFullscreen,
    ToggleMute,
    ManualSkip,
    ToggleAudioOnly,
    SpeedBurst2x,
}

impl GestureAction {
    pub const ALL: &'static [GestureAction] = &[
        GestureAction::TogglePause,
        GestureAction::SeekBackward,
        GestureAction::SeekForward,
        GestureAction::ToggleFullscreen,
        GestureAction::ToggleMute,
        GestureAction::ManualSkip,
        GestureAction::ToggleAudioOnly,
        GestureAction::SpeedBurst2x,
        GestureAction::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GestureAction::None => "Disabled",
            GestureAction::TogglePause => "Play / Pause",
            GestureAction::SeekBackward => "Seek backward",
            GestureAction::SeekForward => "Seek forward",
            GestureAction::ToggleFullscreen => "Toggle fullscreen",
            GestureAction::ToggleMute => "Mute / Unmute",
            GestureAction::ManualSkip => "Skip SponsorBlock",
            GestureAction::ToggleAudioOnly => "Toggle audio-only",
            GestureAction::SpeedBurst2x => "2x speed burst (hold)",
        }
    }
}

impl fmt::Display for GestureAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VerticalGesture {
    None,
    #[default]
    Volume,
    Brightness,
}

impl VerticalGesture {
    pub const ALL: &'static [VerticalGesture] = &[
        VerticalGesture::Volume,
        VerticalGesture::Brightness,
        VerticalGesture::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            VerticalGesture::None => "Disabled",
            VerticalGesture::Volume => "Volume",
            VerticalGesture::Brightness => "Brightness (mobile)",
        }
    }
}

impl fmt::Display for VerticalGesture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HorizontalGesture {
    None,
    #[default]
    Seek,
}

impl HorizontalGesture {
    pub const ALL: &'static [HorizontalGesture] = &[
        HorizontalGesture::Seek,
        HorizontalGesture::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HorizontalGesture::None => "Disabled",
            HorizontalGesture::Seek => "Scrub / Seek",
        }
    }
}

impl fmt::Display for HorizontalGesture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ScrollGesture {
    None,
    #[default]
    Volume,
    Seek,
    Speed,
}

impl ScrollGesture {
    pub const ALL: &'static [ScrollGesture] = &[
        ScrollGesture::Volume,
        ScrollGesture::Seek,
        ScrollGesture::Speed,
        ScrollGesture::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ScrollGesture::None => "Disabled",
            ScrollGesture::Volume => "Volume",
            ScrollGesture::Seek => "Seek",
            ScrollGesture::Speed => "Playback speed",
        }
    }
}

impl fmt::Display for ScrollGesture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureConfig {
    pub seek_step_seconds: u32,
    pub double_tap_left: GestureAction,
    pub double_tap_center: GestureAction,
    pub double_tap_right: GestureAction,
    pub long_press: GestureAction,
    pub vertical_swipe_left: VerticalGesture,
    pub vertical_swipe_right: VerticalGesture,
    pub horizontal_swipe: HorizontalGesture,
    pub scroll_wheel: ScrollGesture,
}

impl Default for GestureConfig {
    fn default() -> Self {
        Self {
            seek_step_seconds: 10,
            double_tap_left: GestureAction::SeekBackward,
            double_tap_center: GestureAction::TogglePause,
            double_tap_right: GestureAction::SeekForward,
            long_press: GestureAction::SpeedBurst2x,
            vertical_swipe_left: VerticalGesture::Brightness,
            vertical_swipe_right: VerticalGesture::Volume,
            horizontal_swipe: HorizontalGesture::Seek,
            scroll_wheel: ScrollGesture::Volume,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPreferences {
    pub theme: ThemeMode,
    pub default_quality: QualityPreset,
    pub hardware_decoding: bool,
    pub default_volume: f64,
    pub default_speed: f64,
    pub autoplay_next: bool,
    pub resume_playback: bool,
    pub background_play: bool,
    pub audio_only_mode: bool,
    pub gesture_config: GestureConfig,
    pub sponsorblock_enabled: bool,
    pub sponsorblock_auto_skip: bool,
    pub sponsorblock_api_url: String,
    pub sponsorblock_user_id: String,
    pub adblock_enabled: bool,
    pub show_related_videos: bool,
    pub stt_endpoint_url: String,
    pub stt_api_key: String,
    pub stt_model: String,
    pub stt_language: String,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            default_quality: QualityPreset::P1080,
            hardware_decoding: true,
            default_volume: 80.0,
            default_speed: 1.0,
            autoplay_next: false,
            resume_playback: true,
            background_play: true,
            audio_only_mode: false,
            gesture_config: GestureConfig::default(),
            sponsorblock_enabled: true,
            sponsorblock_auto_skip: true,
            sponsorblock_api_url: crate::config::DEFAULT_SPONSORBLOCK_API.to_string(),
            sponsorblock_user_id: generate_anon_user_id(),
            adblock_enabled: true,
            show_related_videos: true,
            stt_endpoint_url: String::new(),
            stt_api_key: String::new(),
            stt_model: "whisper-1".to_string(),
            stt_language: String::new(),
        }
    }
}

pub fn generate_anon_user_id() -> String {
    // SponsorBlock expects a local anonymous 30+ char identifier for segment submissions.
    let a = uuid::Uuid::new_v4().simple().to_string();
    let b = uuid::Uuid::new_v4().simple().to_string();
    format!("{a}{}", &b[..8])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilterListEntry {
    pub id: i64,
    pub name: String,
    pub url: Option<String>,
    pub is_builtin: bool,
    pub enabled: bool,
    pub rules_text: String,
    pub last_updated: Option<String>,
    pub rule_count: i64,
}

pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_string();
    }
    let total = seconds.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
