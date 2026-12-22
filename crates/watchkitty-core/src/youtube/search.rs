use crate::models::{CaptionTrack, VideoSummary};
use serde_json::Value;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// Manages cancellation for obsolete in-flight search queries.
#[derive(Default)]
pub struct SearchCanceller {
    current: Mutex<Option<CancellationToken>>,
}

impl SearchCanceller {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancel any previously running search and issue a fresh token for the newest query.
    pub fn begin_new(&self) -> CancellationToken {
        let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
        let next = CancellationToken::new();
        *guard = Some(next.clone());
        next
    }

    pub fn cancel_current(&self) {
        let mut guard = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
    }
}

/// Extract text from an InnerTube `runs` or `simpleText` JSON node.
pub fn extract_text(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        return Some(s.to_string());
    }
    if let Some(s) = value.get("simpleText").and_then(Value::as_str) {
        return Some(s.to_string());
    }
    if let Some(s) = value.get("content").and_then(Value::as_str) {
        return Some(s.to_string());
    }
    if let Some(runs) = value.get("runs").and_then(Value::as_array) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect();
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}

/// Pick the highest-width thumbnail URL from an InnerTube thumbnail object/array.
pub fn extract_best_thumbnail(value: &Value) -> Option<String> {
    let arr = value
        .get("thumbnails")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())?;
    arr.iter()
        .filter_map(|t| {
            let url = t.get("url").and_then(Value::as_str)?;
            let w = t.get("width").and_then(Value::as_u64).unwrap_or(0);
            Some((w, normalize_url(url)))
        })
        .max_by_key(|(w, _)| *w)
        .map(|(_, u)| u)
}

pub fn normalize_url(raw: &str) -> String {
    if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_string()
    }
}

/// Parse a `MM:SS` or `HH:MM:SS` string into seconds.
pub fn parse_duration_text(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut total = 0u64;
    for part in parts {
        let n = part.trim().parse::<u64>().ok()?;
        total = total.checked_mul(60)?.checked_add(n)?;
    }
    Some(total)
}

/// Parse captions list from an InnerTube `/youtubei/v1/player` JSON payload.
pub fn parse_captions_from_player_json(root: &Value) -> Vec<CaptionTrack> {
    let Some(tracks) = root
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    tracks
        .iter()
        .filter_map(|t| {
            let url = t.get("baseUrl").and_then(Value::as_str)?;
            let language_code = t
                .get("languageCode")
                .and_then(Value::as_str)
                .unwrap_or("und")
                .to_string();
            let name = t
                .get("name")
                .and_then(extract_text)
                .unwrap_or_else(|| language_code.clone());
            let is_auto_generated = t
                .get("kind")
                .and_then(Value::as_str)
                .map(|k| k == "asr")
                .unwrap_or(false);
            Some(CaptionTrack {
                language_code,
                name,
                url: normalize_url(url),
                is_auto_generated,
            })
        })
        .collect()
}

/// Parse related videos (`compactVideoRenderer` or `lockupViewModel`) from an InnerTube `/youtubei/v1/next` response.
pub fn parse_related_videos_from_next_json(root: &Value) -> Vec<VideoSummary> {
    let mut out = Vec::new();
    let Some(results) = root
        .pointer("/contents/twoColumnWatchNextResults/secondaryResults/secondaryResults/results")
        .and_then(Value::as_array)
    else {
        return out;
    };

    for item in results {
        if let Some(cv) = item.get("compactVideoRenderer") {
            let Some(id) = cv.get("videoId").and_then(Value::as_str) else {
                continue;
            };
            let title = cv
                .get("title")
                .and_then(extract_text)
                .unwrap_or_else(|| "Untitled".to_string());
            let channel_name = cv
                .get("longBylineText")
                .or_else(|| cv.get("shortBylineText"))
                .and_then(extract_text)
                .unwrap_or_else(|| "Unknown channel".to_string());
            let channel_id = cv
                .pointer("/longBylineText/runs/0/navigationEndpoint/browseEndpoint/browseId")
                .or_else(|| {
                    cv.pointer("/shortBylineText/runs/0/navigationEndpoint/browseEndpoint/browseId")
                })
                .and_then(Value::as_str)
                .map(str::to_string);
            let duration_text = cv.get("lengthText").and_then(extract_text);
            let duration_seconds = duration_text.as_deref().and_then(parse_duration_text);
            let view_count_text = cv
                .get("shortViewCountText")
                .or_else(|| cv.get("viewCountText"))
                .and_then(extract_text);
            let published_text = cv.get("publishedTimeText").and_then(extract_text);
            let thumbnail_url = cv.get("thumbnail").and_then(extract_best_thumbnail);
            let is_live = cv
                .pointer("/badges")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter().any(|b| {
                        b.pointer("/metadataBadgeRenderer/style")
                            .and_then(Value::as_str)
                            == Some("BADGE_STYLE_TYPE_LIVE_NOW")
                    })
                })
                .unwrap_or(false);

            out.push(VideoSummary {
                id: id.to_string(),
                title,
                channel_id,
                channel_name,
                channel_avatar_url: None,
                thumbnail_url,
                duration_seconds,
                duration_text,
                view_count_text,
                published_text,
                is_live,
                description_snippet: None,
            });
        } else if let Some(lockup) = item.get("lockupViewModel") {
            let content_type = lockup.get("contentType").and_then(Value::as_str);
            if content_type != Some("LOCKUP_CONTENT_TYPE_VIDEO") {
                continue;
            }
            let Some(id) = lockup.get("contentId").and_then(Value::as_str) else {
                continue;
            };
            let title = lockup
                .pointer("/metadata/lockupMetadataViewModel/title/content")
                .and_then(Value::as_str)
                .unwrap_or("Untitled")
                .to_string();
            let thumbnail_url = lockup
                .pointer("/contentImage/thumbnailViewModel/image/sources")
                .and_then(extract_best_thumbnail);
            let meta_rows = lockup
                .pointer("/metadata/lockupMetadataViewModel/metadata/contentMetadataViewModel/metadataRows")
                .and_then(Value::as_array);
            let mut channel_name = "Unknown channel".to_string();
            let mut view_count_text = None;
            let mut published_text = None;
            if let Some(rows) = meta_rows {
                if let Some(first) = rows
                    .first()
                    .and_then(|r| r.get("metadataParts"))
                    .and_then(Value::as_array)
                    .and_then(|p| p.first())
                {
                    if let Some(name) = first.pointer("/text/content").and_then(Value::as_str) {
                        channel_name = name.to_string();
                    }
                }
                if let Some(parts) = rows
                    .get(1)
                    .and_then(|r| r.get("metadataParts"))
                    .and_then(Value::as_array)
                {
                    view_count_text = parts
                        .first()
                        .and_then(|p| p.pointer("/text/content"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    published_text = parts
                        .get(1)
                        .and_then(|p| p.pointer("/text/content"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
            }
            let duration_text = lockup
                .pointer("/contentImage/thumbnailViewModel/overlays/0/thumbnailBottomOverlayViewModel/badges/0/thumbnailBadgeViewModel/text")
                .and_then(Value::as_str)
                .map(str::to_string);
            let duration_seconds = duration_text.as_deref().and_then(parse_duration_text);
            out.push(VideoSummary {
                id: id.to_string(),
                title,
                channel_id: None,
                channel_name,
                channel_avatar_url: None,
                thumbnail_url,
                duration_seconds,
                duration_text,
                view_count_text,
                published_text,
                is_live: false,
                description_snippet: None,
            });
        }
    }

    out
}

/// Parse a YouTube search JSON response (`search` endpoint) as a supplementary/fallback parser.
pub fn parse_search_json(root: &Value) -> (Vec<VideoSummary>, Vec<crate::models::ChannelSummary>, Vec<crate::models::PlaylistSummary>) {
    let mut videos = Vec::new();
    let mut channels = Vec::new();
    let mut playlists = Vec::new();

    let sections = root
        .pointer("/contents/twoColumnSearchResultsRenderer/primaryContents/sectionListRenderer/contents")
        .and_then(Value::as_array);

    let Some(sections) = sections else {
        return (videos, channels, playlists);
    };

    for section in sections {
        let Some(items) = section
            .pointer("/itemSectionRenderer/contents")
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in items {
            if let Some(vr) = item.get("videoRenderer") {
                if let Some(id) = vr.get("videoId").and_then(Value::as_str) {
                    let duration_text = vr.get("lengthText").and_then(extract_text);
                    videos.push(VideoSummary {
                        id: id.to_string(),
                        title: vr
                            .get("title")
                            .and_then(extract_text)
                            .unwrap_or_else(|| "Untitled".to_string()),
                        channel_id: vr
                            .pointer("/ownerText/runs/0/navigationEndpoint/browseEndpoint/browseId")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        channel_name: vr
                            .get("ownerText")
                            .and_then(extract_text)
                            .unwrap_or_else(|| "Unknown".to_string()),
                        channel_avatar_url: vr
                            .pointer("/channelThumbnailSupportedRenderers/channelThumbnailWithLinkRenderer/thumbnail")
                            .and_then(extract_best_thumbnail),
                        thumbnail_url: vr.get("thumbnail").and_then(extract_best_thumbnail),
                        duration_seconds: duration_text.as_deref().and_then(parse_duration_text),
                        duration_text,
                        view_count_text: vr
                            .get("shortViewCountText")
                            .or_else(|| vr.get("viewCountText"))
                            .and_then(extract_text),
                        published_text: vr.get("publishedTimeText").and_then(extract_text),
                        is_live: vr.get("lengthText").is_none(),
                        description_snippet: vr
                            .pointer("/detailedMetadataSnippets/0/snippetText")
                            .and_then(extract_text),
                    });
                }
            } else if let Some(cr) = item.get("channelRenderer") {
                if let Some(id) = cr.get("channelId").and_then(Value::as_str) {
                    let verified = cr
                        .get("ownerBadges")
                        .and_then(Value::as_array)
                        .map(|arr| !arr.is_empty())
                        .unwrap_or(false);
                    channels.push(crate::models::ChannelSummary {
                        id: id.to_string(),
                        name: cr
                            .get("title")
                            .and_then(extract_text)
                            .unwrap_or_else(|| "Unknown Channel".to_string()),
                        handle: cr
                            .get("subscriberCountText")
                            .and_then(extract_text)
                            .filter(|s| s.starts_with('@')),
                        avatar_url: cr.get("thumbnail").and_then(extract_best_thumbnail),
                        subscriber_count_text: cr
                            .get("videoCountText")
                            .or_else(|| cr.get("subscriberCountText"))
                            .and_then(extract_text),
                        description_snippet: cr.get("descriptionSnippet").and_then(extract_text),
                        verified,
                    });
                }
            } else if let Some(pr) = item.get("playlistRenderer") {
                if let Some(id) = pr.get("playlistId").and_then(Value::as_str) {
                    playlists.push(crate::models::PlaylistSummary {
                        id: id.to_string(),
                        title: pr
                            .get("title")
                            .and_then(extract_text)
                            .unwrap_or_else(|| "Playlist".to_string()),
                        channel_id: pr
                            .pointer("/shortBylineText/runs/0/navigationEndpoint/browseEndpoint/browseId")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        channel_name: pr.get("shortBylineText").and_then(extract_text),
                        thumbnail_url: pr
                            .pointer("/thumbnails/0")
                            .and_then(extract_best_thumbnail),
                        video_count_text: pr
                            .get("videoCount")
                            .and_then(Value::as_str)
                            .map(|c| format!("{c} videos")),
                    });
                }
            }
        }
    }

    (videos, channels, playlists)
}
