use crate::models::{Thumbnail, VideoSummary};

/// Pick the largest thumbnail URL from a slice of domain thumbnails.
pub fn best_thumbnail_url(thumbs: &[Thumbnail]) -> Option<String> {
    thumbs
        .iter()
        .max_by_key(|t| t.width.unwrap_or(0))
        .map(|t| t.url.clone())
}

/// Format an integer view count into a compact human-readable label (e.g. `1.4M views`).
pub fn format_view_count(views: u64) -> String {
    if views >= 1_000_000_000 {
        format!("{:.1}B views", views as f64 / 1_000_000_000.0)
    } else if views >= 1_000_000 {
        format!("{:.1}M views", views as f64 / 1_000_000.0)
    } else if views >= 1_000 {
        format!("{:.1}K views", views as f64 / 1_000.0)
    } else {
        format!("{views} views")
    }
}

/// Join non-empty metadata fields with a middle dot (`·`).
pub fn join_meta(parts: &[Option<&str>]) -> String {
    parts
        .iter()
        .filter_map(|p| p.map(str::trim).filter(|s| !s.is_empty()))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Convert a `VideoDetails` record into a compact `VideoSummary` suitable for history/saved lists.
pub fn summary_from_details(details: &crate::models::VideoDetails) -> VideoSummary {
    VideoSummary {
        id: details.id.clone(),
        title: details.title.clone(),
        channel_id: details.channel_id.clone(),
        channel_name: details.channel_name.clone(),
        channel_avatar_url: details.channel_avatar_url.clone(),
        thumbnail_url: details.thumbnail_url.clone(),
        duration_seconds: details.duration_seconds,
        duration_text: details
            .duration_seconds
            .map(|s| crate::models::format_duration(s as f64)),
        view_count_text: details.view_count_text.clone(),
        published_text: details.published_text.clone(),
        is_live: details.is_live,
        description_snippet: None,
    }
}
