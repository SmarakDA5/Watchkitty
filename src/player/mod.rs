pub mod controller;
pub mod mpv;
pub mod proxy;

use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlayerError {
    #[error("libmpv initialization failed: {0}")]
    Init(String),
    #[error("Playback error: {0}")]
    Playback(String),
    #[error("Command error: {0}")]
    Command(String),
    #[error("Player backend disconnected")]
    Disconnected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub id: i64,
    pub track_type: TrackType,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub selected: bool,
    pub external: bool,
}

impl TrackInfo {
    pub fn display_label(&self) -> String {
        let mut parts = Vec::new();
        if let Some(ref title) = self.title {
            if !title.trim().is_empty() {
                parts.push(title.clone());
            }
        }
        if let Some(ref lang) = self.lang {
            if !lang.trim().is_empty() {
                parts.push(format!("[{lang}]"));
            }
        }
        if parts.is_empty() {
            format!("Track #{}", self.id)
        } else {
            parts.join(" ")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackType {
    Video,
    Audio,
    Sub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackStatus {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Buffering,
    Ended,
    Error,
}

/// Snapshot of live player state pushed to the GUI thread without blocking.
#[derive(Debug, Clone)]
pub struct PlayerSnapshot {
    pub status: PlaybackStatus,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub buffered_seconds: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub hwdec_active: String,
    pub tracks: Vec<TrackInfo>,
    pub last_error: Option<String>,
    pub end_of_file_reason: Option<String>,
    pub video_width: u32,
    pub video_height: u32,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Idle,
            position_seconds: 0.0,
            duration_seconds: 0.0,
            buffered_seconds: 0.0,
            volume: 80.0,
            muted: false,
            speed: 1.0,
            hwdec_active: String::new(),
            tracks: Vec::new(),
            last_error: None,
            end_of_file_reason: None,
            video_width: 0,
            video_height: 0,
        }
    }
}

/// Latest decoded RGBA video frame shared between the libmpv render thread and Iced.
#[derive(Debug, Default)]
pub struct SharedVideoFrame {
    pub width: u32,
    pub height: u32,
    pub revision: u64,
    pub rgba: Vec<u8>,
}

pub type FrameBuffer = Arc<Mutex<SharedVideoFrame>>;

#[derive(Debug, Clone)]
pub struct LoadMediaRequest {
    pub video_url: String,
    pub audio_url: Option<String>,
    pub subtitle_urls: Vec<String>,
    pub start_seconds: f64,
    pub title: String,
    pub hwdec: bool,
    pub user_agent: Option<String>,
    pub referer: Option<String>,
}

/// Media player trait decoupling PlaybackController and UI from libmpv internals.
pub trait MediaPlayer: Send + Sync {
    fn load(&self, req: LoadMediaRequest) -> Result<(), PlayerError>;
    fn set_paused(&self, paused: bool) -> Result<(), PlayerError>;
    fn toggle_pause(&self) -> Result<(), PlayerError>;
    fn stop(&self) -> Result<(), PlayerError>;
    fn seek_absolute(&self, seconds: f64) -> Result<(), PlayerError>;
    fn seek_relative(&self, delta_seconds: f64) -> Result<(), PlayerError>;
    fn set_volume(&self, volume: f64) -> Result<(), PlayerError>;
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError>;
    fn set_speed(&self, speed: f64) -> Result<(), PlayerError>;
    fn set_audio_track(&self, track_id: i64) -> Result<(), PlayerError>;
    fn set_sub_track(&self, track_id: Option<i64>) -> Result<(), PlayerError>;
    fn set_hwdec(&self, enabled: bool) -> Result<(), PlayerError>;
    fn set_video_enabled(&self, enabled: bool) -> Result<(), PlayerError>;
    fn add_external_audio(&self, url: &str) -> Result<(), PlayerError>;
    fn add_external_subtitle(&self, url: &str, title: Option<&str>, lang: Option<&str>)
        -> Result<(), PlayerError>;
    fn set_render_size(&self, width: u32, height: u32);
    fn snapshot(&self) -> PlayerSnapshot;
    fn frame_buffer(&self) -> FrameBuffer;
}
