use crate::adblock::AdblockService;
use crate::cache::AppCache;
use crate::models::{
    ChannelDetails, ChannelSummary, PlaylistDetails, PlaylistSummary, QualityPreset,
    ResolvedStreams, SearchResults, StreamFormat, VideoComment, VideoDetails, VideoSummary,
};
use crate::youtube::metadata::{best_thumbnail_url, format_view_count};
use crate::youtube::provider::{ProviderError, YouTubeProvider};
use crate::youtube::search::parse_duration_text;
use crate::youtube::streams::{parse_mime_metadata, select_best_pair};
use async_trait::async_trait;
use innertube_rs::endpoints::player::resolve_stream_url_full;
use innertube_rs::models::search::SearchResultItem;
use innertube_rs::{GetVideoInfoOptions, Innertube, StreamingFormat};
use std::sync::Arc;
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

/// Primary YouTube provider backed by `innertube-rs` (pure Rust + embedded QuickJS decipher engine).
pub struct InnerTubeProvider {
    client: OnceCell<Arc<Innertube>>,
    cache: AppCache,
    adblock: AdblockService,
    probe_http: reqwest::Client,
}

impl InnerTubeProvider {
    pub fn new(cache: AppCache, adblock: AdblockService) -> Self {
        let probe_http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(4))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .unwrap_or_default();
        Self {
            client: OnceCell::new(),
            cache,
            adblock,
            probe_http,
        }
    }

    /// Lightweight `Range: bytes=0-0` check to catch dead/403 signed URLs before handing
    /// them to libmpv or ExoPlayer. Returns `true` for 200/206 (or ambiguous network errors
    /// so we don't falsely reject valid streams on flaky connections).
    async fn probe_stream_reachable(&self, url: &str) -> bool {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return true;
        }
        let resp = self
            .probe_http
            .get(url)
            .header(
                "User-Agent",
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
            )
            .header("Range", "bytes=0-0")
            .send()
            .await;
        match resp {
            Ok(r) => {
                let code = r.status().as_u16();
                if matches!(code, 403 | 404 | 410) {
                    warn!(status = code, "Pre-flight stream probe rejected URL");
                    false
                } else {
                    true
                }
            }
            Err(_) => true,
        }
    }

    fn build_resolved_from_player_response(
        yt: &Innertube,
        video_id: &str,
        pr: &innertube_rs::PlayerResponse,
        preferred_quality: QualityPreset,
    ) -> Result<ResolvedStreams, ProviderError> {
        let captions = Self::extract_captions(pr);
        let streaming = pr
            .streaming_data
            .as_ref()
            .ok_or_else(|| ProviderError::NoPlayableStream(video_id.to_string()))?;

        let mut all_formats = Vec::new();
        for f in &streaming.formats {
            if let Some(sf) = Self::decipher_format(yt, f) {
                all_formats.push(sf);
            }
        }
        for f in &streaming.adaptive_formats {
            if let Some(sf) = Self::decipher_format(yt, f) {
                all_formats.push(sf);
            }
        }

        select_best_pair(
            video_id,
            all_formats,
            captions,
            streaming.hls_manifest_url.clone(),
            preferred_quality,
        )
    }

    async fn get_client(&self) -> Result<Arc<Innertube>, ProviderError> {
        let client = self
            .client
            .get_or_try_init(|| async {
                info!("Bootstrapping innertube-rs session and embedded QuickJS decipherer...");
                let yt = Innertube::new()
                    .await
                    .map_err(|e| ProviderError::Upstream(format!("InnerTube init failed: {e}")))?;
                info!("innertube-rs initialized successfully");
                Ok::<Arc<Innertube>, ProviderError>(Arc::new(yt))
            })
            .await?;
        Ok(Arc::clone(client))
    }

    fn map_innertube_err(err: innertube_rs::InnertubeError) -> ProviderError {
        let msg = err.to_string();
        match err {
            innertube_rs::InnertubeError::Network(_) => ProviderError::Network(msg),
            innertube_rs::InnertubeError::Restricted(_) => ProviderError::Restricted(msg),
            innertube_rs::InnertubeError::NotFound(_) => ProviderError::NotFound(msg),
            innertube_rs::InnertubeError::Format(_) => ProviderError::Parse(msg),
            _ => ProviderError::Upstream(msg),
        }
    }

    fn extract_captions(pr: &innertube_rs::PlayerResponse) -> Vec<crate::models::CaptionTrack> {
        pr.caption_tracks()
            .into_iter()
            .map(|t| {
                let mut url = t.base_url;
                if !url.contains("fmt=") {
                    if url.contains('?') {
                        url.push_str("&fmt=vtt");
                    } else {
                        url.push_str("?fmt=vtt");
                    }
                }
                crate::models::CaptionTrack {
                    language_code: t.language_code,
                    name: t.name,
                    url,
                    is_auto_generated: t.kind.as_deref() == Some("asr"),
                }
            })
            .collect()
    }

    fn decipher_format(yt: &Innertube, fmt: &StreamingFormat) -> Option<StreamFormat> {
        // Skip DRM-protected streams rather than trying to bypass access controls.
        if fmt
            .drm_families
            .as_ref()
            .is_some_and(|d| !d.is_empty())
        {
            return None;
        }
        let url = resolve_stream_url_full(
            fmt,
            &yt.player.decipherer,
            yt.session.po_token.as_deref(),
            None,
        )
        .ok()?;

        let (mime_video, mime_audio, codec) = parse_mime_metadata(&fmt.mime_type);
        let has_video = mime_video || fmt.has_video();
        let has_audio = mime_audio || fmt.has_audio();
        let quality_label = fmt.quality_label.clone().unwrap_or_else(|| {
            if let Some(h) = fmt.height {
                format!("{h}p")
            } else if has_audio && !has_video {
                "audio".to_string()
            } else {
                "unknown".to_string()
            }
        });
        let content_length = fmt
            .content_length
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok());
        let audio_language = fmt
            .audio_track
            .as_ref()
            .map(|a| a.display_name.clone())
            .or_else(|| fmt.language());

        Some(StreamFormat {
            itag: Some(fmt.itag),
            url,
            mime_type: fmt.mime_type.clone(),
            codec,
            width: fmt.width,
            height: fmt.height,
            fps: fmt.fps,
            bitrate: if fmt.bitrate > 0 {
                Some(fmt.bitrate)
            } else {
                fmt.average_bitrate
            },
            content_length,
            has_video,
            has_audio,
            quality_label,
            audio_language,
            is_adaptive: !(has_video && has_audio),
        })
    }

    fn convert_playlist_id(raw: &str) -> String {
        raw.strip_prefix("VL").unwrap_or(raw).to_string()
    }
}

#[async_trait]
impl YouTubeProvider for InnerTubeProvider {
    fn backend_name(&self) -> &str {
        "InnerTube (innertube-rs)"
    }

    async fn search(
        &self,
        query: &str,
        cancel: CancellationToken,
    ) -> Result<SearchResults, ProviderError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(SearchResults {
                query: String::new(),
                videos: Vec::new(),
                channels: Vec::new(),
                playlists: Vec::new(),
                continuation: None,
            });
        }

        let cache_key = trimmed.to_ascii_lowercase();
        if let Some(cached) = self.cache.search_results.get(&cache_key).await {
            debug!(query = trimmed, "Returning cached search results");
            return Ok(cached);
        }

        // Check adblock rules for the logical InnerTube search endpoint.
        let decision = self.adblock.check_request(
            "https://www.youtube.com/youtubei/v1/search",
            "https://www.youtube.com/",
            Some("xmlhttprequest"),
        );
        if decision.blocked {
            warn!(filter = ?decision.matched_filter, "Filter matched core search API; proceeding only if not blocked");
        }

        let yt = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Canceled),
            res = self.get_client() => res?,
        };

        let raw = tokio::select! {
            _ = cancel.cancelled() => {
                debug!(query = trimmed, "Canceled obsolete search request");
                return Err(ProviderError::Canceled);
            }
            res = yt.search(trimmed, None) => res.map_err(Self::map_innertube_err)?,
        };

        if cancel.is_cancelled() {
            return Err(ProviderError::Canceled);
        }

        let mut videos = Vec::new();
        let mut channels = Vec::new();
        let mut playlists = Vec::new();

        for item in raw.items {
            match item {
                SearchResultItem::Video(v) => {
                    let duration_seconds = v.duration.as_deref().and_then(parse_duration_text);
                    let thumb = v
                        .thumbnails
                        .iter()
                        .max_by_key(|t| t.width)
                        .map(|t| t.url.clone());
                    videos.push(VideoSummary {
                        id: v.video_id,
                        title: v.title,
                        channel_id: if v.channel_id.is_empty() {
                            None
                        } else {
                            Some(v.channel_id)
                        },
                        channel_name: v.author,
                        channel_avatar_url: None,
                        thumbnail_url: thumb,
                        duration_seconds,
                        duration_text: v.duration,
                        view_count_text: v.view_count,
                        published_text: v.published_time,
                        is_live: duration_seconds.is_none(),
                        description_snippet: None,
                    });
                }
                SearchResultItem::Channel(c) => {
                    let thumb = c
                        .thumbnails
                        .iter()
                        .max_by_key(|t| t.width)
                        .map(|t| t.url.clone());
                    channels.push(ChannelSummary {
                        id: c.channel_id,
                        name: c.title,
                        handle: None,
                        avatar_url: thumb,
                        subscriber_count_text: c.subscriber_count,
                        description_snippet: c.video_count,
                        verified: false,
                    });
                }
                SearchResultItem::Playlist(p) => {
                    let thumb = p
                        .thumbnails
                        .iter()
                        .max_by_key(|t| t.width)
                        .map(|t| t.url.clone());
                    playlists.push(PlaylistSummary {
                        id: Self::convert_playlist_id(&p.playlist_id),
                        title: p.title,
                        channel_id: None,
                        channel_name: if p.author.is_empty() {
                            None
                        } else {
                            Some(p.author)
                        },
                        thumbnail_url: thumb,
                        video_count_text: p.video_count,
                    });
                }
            }
        }

        let results = SearchResults {
            query: trimmed.to_string(),
            videos,
            channels,
            playlists,
            continuation: raw.continuation_token,
        };
        self.cache
            .search_results
            .insert(cache_key, results.clone())
            .await;
        Ok(results)
    }

    async fn get_video_details(&self, video_id: &str) -> Result<VideoDetails, ProviderError> {
        if let Some(cached) = self.cache.video_details.get(video_id).await {
            return Ok(cached);
        }

        let yt = self.get_client().await?;
        let info = yt
            .get_full_info(video_id, None)
            .await
            .map_err(Self::map_innertube_err)?;

        let pr = &info.player_response;
        let details = pr
            .video_details
            .as_ref()
            .ok_or_else(|| ProviderError::NotFound(format!("No videoDetails for {video_id}")))?;

        let duration_seconds = details.length_seconds.parse::<u64>().ok();
        let view_count = details
            .view_count
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok());
        let view_count_text = view_count.map(format_view_count);
        let thumbnail_url = details.thumbnail.as_ref().and_then(|tc| {
            let domain_thumbs: Vec<crate::models::Thumbnail> = tc
                .thumbnails
                .iter()
                .map(|t| crate::models::Thumbnail {
                    url: t.url.clone(),
                    width: Some(t.width),
                    height: Some(t.height),
                })
                .collect();
            best_thumbnail_url(&domain_thumbs)
        });
        let upload_date = pr
            .publish_date()
            .or_else(|| pr.upload_date())
            .map(str::to_string);

        let captions = Self::extract_captions(pr);
        let mut related_videos = Vec::new();
        let mut channel_avatar_url = None;

        if let Some(wn) = info.watch_next {
            channel_avatar_url = wn.current_author_avatar;
            for rv in wn.related_videos {
                let thumb = rv
                    .thumbnails
                    .iter()
                    .max_by_key(|t| t.width)
                    .map(|t| t.url.clone());
                let dur_secs = rv
                    .duration_seconds
                    .or_else(|| rv.duration_text.as_deref().and_then(parse_duration_text));
                related_videos.push(VideoSummary {
                    id: rv.video_id,
                    title: rv.title,
                    channel_id: rv.author_id,
                    channel_name: rv.author,
                    channel_avatar_url: rv.author_avatar,
                    thumbnail_url: thumb,
                    duration_seconds: dur_secs,
                    duration_text: rv.duration_text,
                    view_count_text: rv.view_count_text,
                    published_text: rv.published_time_text,
                    is_live: rv.is_live,
                    description_snippet: None,
                });
            }
        }

        let result = VideoDetails {
            id: details.video_id.clone(),
            title: details.title.clone(),
            description: details.short_description.clone().unwrap_or_default(),
            channel_id: if details.channel_id.is_empty() {
                None
            } else {
                Some(details.channel_id.clone())
            },
            channel_name: details.author.clone(),
            channel_avatar_url,
            subscriber_count_text: None,
            thumbnail_url,
            duration_seconds,
            view_count,
            view_count_text,
            like_count_text: None,
            published_text: upload_date.clone(),
            upload_date,
            keywords: Vec::new(),
            is_live: details.is_live.unwrap_or(false),
            related_videos,
            captions,
        };

        self.cache
            .video_details
            .insert(video_id.to_string(), result.clone())
            .await;
        Ok(result)
    }

    async fn resolve_streams(
        &self,
        video_id: &str,
        preferred_quality: QualityPreset,
        force_refresh: bool,
    ) -> Result<ResolvedStreams, ProviderError> {
        let now = chrono::Utc::now().timestamp();
        let cache_key = format!("{video_id}:{}", preferred_quality.as_str());

        if !force_refresh {
            if let Some(cached) = self.cache.streams.get(&cache_key).await {
                if !cached.is_likely_expired(now) {
                    debug!(video_id, quality = %preferred_quality, "Using cached stream URLs");
                    return Ok(cached);
                }
            }
        }

        let yt = self.get_client().await?;
        let pr = yt
            .get_video_info(video_id)
            .await
            .map_err(Self::map_innertube_err)?;

        let mut resolved =
            Self::build_resolved_from_player_response(&yt, video_id, &pr, preferred_quality)?;

        // Pre-flight check the chosen stream URL. If YouTube rejects the default client's URL
        // with HTTP 403/404/410, automatically fall back across alternative InnerTube clients.
        let mut reachable = self.probe_stream_reachable(&resolved.video_url).await;
        if reachable {
            if let Some(ref au) = resolved.audio_url {
                reachable = self.probe_stream_reachable(au).await;
            }
        }

        if !reachable {
            let fallback_clients = ["ANDROID_VR", "IOS", "ANDROID", "MWEB", "VISIONOS"];
            for client_name in fallback_clients {
                let opts = GetVideoInfoOptions {
                    client: Some(client_name.to_string()),
                    ..Default::default()
                };
                match yt.get_basic_info(video_id, Some(&opts)).await {
                    Ok(info) => {
                        if let Ok(candidate) = Self::build_resolved_from_player_response(
                            &yt,
                            video_id,
                            &info.player_response,
                            preferred_quality,
                        ) {
                            let vid_ok = self.probe_stream_reachable(&candidate.video_url).await;
                            let aud_ok = match candidate.audio_url.as_deref() {
                                Some(au) => self.probe_stream_reachable(au).await,
                                None => true,
                            };
                            if vid_ok && aud_ok {
                                info!(
                                    video_id,
                                    client = client_name,
                                    "Recovered playable stream via fallback InnerTube client"
                                );
                                resolved = candidate;
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        debug!(video_id, client = client_name, error = %e, "Fallback client failed");
                    }
                }
            }
        }

        info!(
            video_id,
            formats = resolved.all_formats.len(),
            separate_audio = resolved.audio_url.is_some(),
            video_quality = resolved
                .video_format
                .as_ref()
                .map(|f| f.quality_label.as_str())
                .unwrap_or("hls/audio"),
            "Resolved YouTube stream bundle"
        );

        self.cache.streams.insert(cache_key, resolved.clone()).await;
        Ok(resolved)
    }

    async fn get_channel_details(&self, channel_id: &str) -> Result<ChannelDetails, ProviderError> {
        if let Some(cached) = self.cache.channel_details.get(channel_id).await {
            return Ok(cached);
        }

        let yt = self.get_client().await?;
        let (about_res, videos_res, artist_res) = tokio::join!(
            yt.get_channel_about(channel_id),
            yt.get_channel_videos(channel_id, None),
            yt.get_channel(channel_id),
        );

        let about = about_res.ok();
        let artist = artist_res.ok();
        let resolved_name = about
            .as_ref()
            .map(|a| a.title.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| artist.as_ref().map(|a| a.name.clone()))
            .ok_or_else(|| ProviderError::NotFound(format!("Channel {channel_id} not found")))?;

        let resolved_id = about
            .as_ref()
            .map(|a| a.channel_id.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| artist.as_ref().map(|a| a.id.clone()))
            .unwrap_or_else(|| channel_id.to_string());

        let mut videos = Vec::new();
        if let Ok(vresp) = videos_res {
            for v in vresp.videos {
                let dur_secs = v.duration.as_deref().and_then(parse_duration_text);
                videos.push(VideoSummary {
                    id: v.video_id,
                    title: v.title,
                    channel_id: Some(resolved_id.clone()),
                    channel_name: resolved_name.clone(),
                    channel_avatar_url: about.as_ref().and_then(|a| a.avatar.clone()),
                    thumbnail_url: v.thumbnail,
                    duration_seconds: dur_secs,
                    duration_text: v.duration,
                    view_count_text: v.views,
                    published_text: v.published_time,
                    is_live: false,
                    description_snippet: None,
                });
            }
        } else if let Some(ref a) = artist {
            for t in &a.top_tracks {
                videos.push(VideoSummary {
                    id: t.youtube_id.clone(),
                    title: t.title.clone(),
                    channel_id: Some(resolved_id.clone()),
                    channel_name: resolved_name.clone(),
                    channel_avatar_url: a.image.clone(),
                    thumbnail_url: if t.thumbnail.is_empty() {
                        None
                    } else {
                        Some(t.thumbnail.clone())
                    },
                    duration_seconds: if t.duration > 0 {
                        Some(t.duration as u64)
                    } else {
                        None
                    },
                    duration_text: None,
                    view_count_text: None,
                    published_text: None,
                    is_live: false,
                    description_snippet: None,
                });
            }
        }

        let playlists = artist
            .as_ref()
            .map(|a| {
                a.channel_playlists
                    .iter()
                    .map(|p| PlaylistSummary {
                        id: Self::convert_playlist_id(&p.id),
                        title: p.name.clone(),
                        channel_id: Some(resolved_id.clone()),
                        channel_name: Some(resolved_name.clone()),
                        thumbnail_url: p.image.clone(),
                        video_count_text: if p.total_tracks > 0 {
                            Some(format!("{} videos", p.total_tracks))
                        } else {
                            None
                        },
                    })
                    .collect()
            })
            .unwrap_or_default();

        let result = ChannelDetails {
            id: resolved_id,
            name: resolved_name,
            handle: about.as_ref().and_then(|a| a.custom_url.clone()),
            description: about
                .as_ref()
                .and_then(|a| a.description.clone())
                .unwrap_or_default(),
            avatar_url: about
                .as_ref()
                .and_then(|a| a.avatar.clone())
                .or_else(|| artist.as_ref().and_then(|a| a.image.clone())),
            banner_url: about.as_ref().and_then(|a| a.banner.clone()),
            subscriber_count_text: about
                .as_ref()
                .and_then(|a| a.subscriber_count.clone())
                .or_else(|| artist.as_ref().and_then(|a| a.followers.clone())),
            video_count_text: about.as_ref().and_then(|a| a.video_count.clone()),
            videos,
            playlists,
        };

        self.cache
            .channel_details
            .insert(channel_id.to_string(), result.clone())
            .await;
        Ok(result)
    }

    async fn get_playlist_details(
        &self,
        playlist_id: &str,
    ) -> Result<PlaylistDetails, ProviderError> {
        let normalized_id = Self::convert_playlist_id(playlist_id);
        if let Some(cached) = self.cache.playlist_details.get(&normalized_id).await {
            return Ok(cached);
        }

        let yt = self.get_client().await?;
        let pl = yt
            .get_playlist(&normalized_id)
            .await
            .map_err(Self::map_innertube_err)?;

        let videos: Vec<VideoSummary> = pl
            .videos
            .into_iter()
            .filter(|v| v.is_playable && !v.id.is_empty())
            .map(|v| VideoSummary {
                id: v.id,
                title: v.title,
                channel_id: v.author_id,
                channel_name: v.author,
                channel_avatar_url: None,
                thumbnail_url: v.thumbnail,
                duration_seconds: v
                    .duration_ms
                    .map(|ms| ms / 1000)
                    .or_else(|| v.duration.as_deref().and_then(parse_duration_text)),
                duration_text: v.duration,
                view_count_text: None,
                published_text: None,
                is_live: false,
                description_snippet: None,
            })
            .collect();

        let details = PlaylistDetails {
            id: Self::convert_playlist_id(&pl.id),
            title: pl.title,
            description: pl.description.unwrap_or_default(),
            channel_id: pl.author_id,
            channel_name: pl.author,
            thumbnail_url: pl.thumbnail,
            video_count_text: pl
                .video_count
                .map(|c| format!("{c} videos"))
                .or_else(|| Some(format!("{} videos", videos.len()))),
            videos,
        };

        self.cache
            .playlist_details
            .insert(normalized_id, details.clone())
            .await;
        Ok(details)
    }

    async fn get_comments(&self, video_id: &str) -> Result<Vec<VideoComment>, ProviderError> {
        let yt = self.get_client().await?;
        let res = yt
            .get_comments(video_id)
            .await
            .map_err(Self::map_innertube_err)?;
        let out = res
            .comments
            .into_iter()
            .take(30)
            .map(|thread| {
                let c = thread.comment;
                let author = if c.author_name.trim().is_empty() {
                    "YouTube user".to_string()
                } else {
                    c.author_name
                };
                VideoComment {
                    id: c.comment_id,
                    author_name: author,
                    author_avatar_url: c.author_thumbnail,
                    text: c.text,
                    published_text: c.published_time,
                    like_count_text: c.like_count_text,
                    reply_count: c.reply_count.unwrap_or(0),
                    is_pinned: c.is_pinned,
                    is_channel_owner: c.is_author_channel_owner,
                }
            })
            .collect();
        Ok(out)
    }

    async fn get_search_suggestions(&self, query: &str) -> Result<Vec<String>, ProviderError> {
        let q = query.trim();
        if q.len() < 2 {
            return Ok(Vec::new());
        }
        let yt = self.get_client().await?;
        let res = yt
            .get_search_suggestions(q, false)
            .await
            .map_err(Self::map_innertube_err)?;
        Ok(res.suggestions.into_iter().take(8).collect())
    }

    async fn get_shorts_feed(&self) -> Result<Vec<VideoSummary>, ProviderError> {
        let yt = self.get_client().await?;
        let mut videos = Vec::new();
        // Query `#shorts` and prioritize short-duration clips (<= 90s)
        let queries = ["#shorts trending", "#shorts", "#shorts science", "#shorts tech"];
        for q in queries {
            if let Ok(raw) = yt.search(q, None).await {
                for item in raw.items {
                    if let SearchResultItem::Video(v) = item {
                        let dur = v.duration.as_deref().and_then(parse_duration_text);
                        let looks_short = dur.map(|d| d <= 90).unwrap_or(false)
                            || v.title.to_ascii_lowercase().contains("#short");
                        if !looks_short {
                            continue;
                        }
                        if videos.iter().any(|existing: &VideoSummary| existing.id == v.video_id) {
                            continue;
                        }
                        let thumb = v
                            .thumbnails
                            .iter()
                            .max_by_key(|t| t.width)
                            .map(|t| t.url.clone());
                        videos.push(VideoSummary {
                            id: v.video_id,
                            title: v.title,
                            channel_id: if v.channel_id.is_empty() {
                                None
                            } else {
                                Some(v.channel_id)
                            },
                            channel_name: v.author,
                            channel_avatar_url: None,
                            thumbnail_url: thumb,
                            duration_seconds: dur,
                            duration_text: v.duration,
                            view_count_text: v.view_count,
                            published_text: v.published_time,
                            is_live: false,
                            description_snippet: None,
                        });
                    }
                }
            }
            if videos.len() >= 15 {
                break;
            }
        }
        Ok(videos)
    }
}
