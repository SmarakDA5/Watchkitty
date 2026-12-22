use crate::models::{ChannelDetails, PlaylistDetails, ResolvedStreams, SearchResults, VideoDetails};
use crate::sponsorblock::SkipSegment;
use bytes::Bytes;
use moka::future::Cache;
use std::time::Duration;

/// Centralized concurrent Moka caches for thumbnails, metadata, stream bundles, and SponsorBlock data.
#[derive(Clone)]
pub struct AppCache {
    pub thumbnails: Cache<String, Bytes>,
    pub video_details: Cache<String, VideoDetails>,
    pub channel_details: Cache<String, ChannelDetails>,
    pub playlist_details: Cache<String, PlaylistDetails>,
    pub search_results: Cache<String, SearchResults>,
    pub streams: Cache<String, ResolvedStreams>,
    pub sponsor_segments: Cache<String, Vec<SkipSegment>>,
}

impl AppCache {
    pub fn new() -> Self {
        let thumbnails = Cache::builder()
            .max_capacity(32 * 1024 * 1024) // 32 MiB encoded/decoded thumbnail budget
            .weigher(|_k: &String, v: &Bytes| v.len().min(u32::MAX as usize) as u32)
            .time_to_live(Duration::from_secs(60 * 60))
            .build();

        let video_details = Cache::builder()
            .max_capacity(200)
            .time_to_live(Duration::from_secs(20 * 60))
            .build();

        let channel_details = Cache::builder()
            .max_capacity(100)
            .time_to_live(Duration::from_secs(20 * 60))
            .build();

        let playlist_details = Cache::builder()
            .max_capacity(100)
            .time_to_live(Duration::from_secs(20 * 60))
            .build();

        let search_results = Cache::builder()
            .max_capacity(64)
            .time_to_live(Duration::from_secs(5 * 60))
            .build();

        let streams = Cache::builder()
            .max_capacity(48)
            .time_to_live(Duration::from_secs(2 * 60 * 60))
            .build();

        let sponsor_segments = Cache::builder()
            .max_capacity(256)
            .time_to_live(Duration::from_secs(30 * 60))
            .build();

        Self {
            thumbnails,
            video_details,
            channel_details,
            playlist_details,
            search_results,
            streams,
            sponsor_segments,
        }
    }
}

impl Default for AppCache {
    fn default() -> Self {
        Self::new()
    }
}
