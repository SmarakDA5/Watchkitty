use crate::models::{
    ChannelDetails, PlaylistDetails, QualityPreset, ResolvedStreams, SearchResults, VideoComment,
    VideoDetails, VideoSummary,
};
use async_trait::async_trait;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("Network error: {0}")]
    Network(String),
    #[error("Request canceled")]
    Canceled,
    #[error("YouTube API / InnerTube error: {0}")]
    Upstream(String),
    #[error("Failed to parse response: {0}")]
    Parse(String),
    #[error("Video or resource not found: {0}")]
    NotFound(String),
    #[error("No playable stream found for {0}")]
    NoPlayableStream(String),
    #[error("Content restricted or requires authentication: {0}")]
    Restricted(String),
    #[error("Request blocked by local ad/privacy filter rule: {0}")]
    BlockedByFilter(String),
    #[error("Unsupported operation: {0}")]
    Unsupported(String),
}

/// Trait isolating all YouTube-specific InnerTube / extraction operations
/// behind a stable internal boundary so upstream API changes stay contained.
#[async_trait]
pub trait YouTubeProvider: Send + Sync {
    /// Name of the active backend implementation (e.g. `"InnerTube (innertube-rs)"`).
    fn backend_name(&self) -> &str;

    /// Search videos, channels, and playlists. Respects `cancel` for aborting obsolete queries.
    async fn search(
        &self,
        query: &str,
        cancel: CancellationToken,
    ) -> Result<SearchResults, ProviderError>;

    /// Retrieve full metadata, description, captions, and related videos for a video ID.
    async fn get_video_details(&self, video_id: &str) -> Result<VideoDetails, ProviderError>;

    /// Retrieve direct playable video/audio stream URLs honoring `preferred_quality`.
    /// When `force_refresh` is true, bypasses any cached URLs (used to recover from HTTP 403/expiry).
    async fn resolve_streams(
        &self,
        video_id: &str,
        preferred_quality: QualityPreset,
        force_refresh: bool,
    ) -> Result<ResolvedStreams, ProviderError>;

    /// Retrieve channel metadata, recent videos, and playlists.
    async fn get_channel_details(&self, channel_id: &str) -> Result<ChannelDetails, ProviderError>;

    /// Retrieve playlist metadata and ordered video list.
    async fn get_playlist_details(
        &self,
        playlist_id: &str,
    ) -> Result<PlaylistDetails, ProviderError>;

    /// Retrieve top comments for a video (read-only, no account required).
    async fn get_comments(&self, _video_id: &str) -> Result<Vec<VideoComment>, ProviderError> {
        Ok(Vec::new())
    }

    /// Retrieve live search autocomplete suggestions.
    async fn get_search_suggestions(&self, _query: &str) -> Result<Vec<String>, ProviderError> {
        Ok(Vec::new())
    }

    /// Retrieve a feed of short-form vertical videos (Shorts).
    async fn get_shorts_feed(&self) -> Result<Vec<VideoSummary>, ProviderError> {
        Ok(Vec::new())
    }
}
