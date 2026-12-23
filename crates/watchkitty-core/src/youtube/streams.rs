use crate::models::{CaptionTrack, QualityPreset, ResolvedStreams, StreamFormat};
use crate::youtube::provider::ProviderError;
use chrono::Utc;
use url::Url;

/// Extract the `expire=<unix>` parameter commonly present on signed YouTube media URLs.
pub fn extract_expiry_unix(stream_url: &str) -> Option<i64> {
    let parsed = Url::parse(stream_url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "expire" {
            return v.parse::<i64>().ok();
        }
    }
    None
}

/// Parse codec name and video/audio presence from a MIME string such as
/// `video/webm; codecs="vp9"` or `video/mp4; codecs="avc1.640028, mp4a.40.2"`.
pub fn parse_mime_metadata(mime_type: &str) -> (bool, bool, Option<String>) {
    let lower = mime_type.to_ascii_lowercase();
    let is_video_mime = lower.starts_with("video/");
    let is_audio_mime = lower.starts_with("audio/");

    let codecs = mime_type
        .split(';')
        .find_map(|part| {
            let trimmed = part.trim();
            trimmed
                .strip_prefix("codecs=")
                .or_else(|| trimmed.strip_prefix("CODECS="))
        })
        .map(|s| s.trim_matches('"').trim_matches('\'').trim().to_string())
        .filter(|s| !s.is_empty());

    let (has_video, has_audio) = if let Some(ref c) = codecs {
        let cl = c.to_ascii_lowercase();
        let has_audio_codec = cl.contains("mp4a")
            || cl.contains("opus")
            || cl.contains("vorbis")
            || cl.contains("flac")
            || cl.contains("ac-3")
            || cl.contains("ec-3");
        let has_video_codec = cl.contains("avc1")
            || cl.contains("vp9")
            || cl.contains("vp09")
            || cl.contains("vp8")
            || cl.contains("av01")
            || cl.contains("hev1")
            || cl.contains("hvc1");
        (
            is_video_mime || has_video_codec,
            is_audio_mime || has_audio_codec,
        )
    } else {
        (is_video_mime, is_audio_mime)
    };

    (has_video, has_audio, codecs)
}

/// Score a codec for libmpv compatibility and efficiency (H.264/VP9/AV1).
fn video_codec_score(fmt: &StreamFormat) -> u32 {
    let c = fmt.codec.as_deref().unwrap_or("").to_ascii_lowercase();
    if c.contains("avc1") {
        30 // Broadest hardware decode support
    } else if c.contains("vp9") || c.contains("vp09") {
        25
    } else if c.contains("av01") {
        20
    } else {
        10
    }
}

fn audio_codec_score(fmt: &StreamFormat) -> u32 {
    let c = fmt.codec.as_deref().unwrap_or("").to_ascii_lowercase();
    if c.contains("opus") {
        25
    } else if c.contains("mp4a") {
        20
    } else {
        10
    }
}

/// Choose the optimal video (+ optional separate audio) stream pair from extracted formats.
pub fn select_best_pair(
    video_id: &str,
    all_formats: Vec<StreamFormat>,
    captions: Vec<CaptionTrack>,
    hls_manifest_url: Option<String>,
    preferred: QualityPreset,
) -> Result<ResolvedStreams, ProviderError> {
    let now = Utc::now().timestamp();

    // Audio-only mode: select highest quality audio-only stream (or muxed fallback).
    if preferred == QualityPreset::AudioOnly {
        let best_audio = all_formats
            .iter()
            .filter(|f| f.has_audio && !f.has_video && !f.url.is_empty())
            .max_by_key(|f| (audio_codec_score(f), f.bitrate.unwrap_or(0)))
            .or_else(|| {
                all_formats
                    .iter()
                    .filter(|f| f.has_audio && !f.url.is_empty())
                    .max_by_key(|f| f.bitrate.unwrap_or(0))
            })
            .cloned();

        if let Some(audio) = best_audio {
            let exp = extract_expiry_unix(&audio.url);
            return Ok(ResolvedStreams {
                video_id: video_id.to_string(),
                video_url: audio.url.clone(),
                audio_url: None,
                video_format: None,
                audio_format: Some(audio),
                all_formats,
                captions,
                hls_manifest_url,
                user_agent: None,
                referer: None,
                client_name: None,
                resolved_at_unix: now,
                expires_at_unix: exp,
            });
        }
    }

    let max_h = preferred.max_height().unwrap_or(1080);

    // Best separate audio track for adaptive video-only streams.
    let best_audio = all_formats
        .iter()
        .filter(|f| f.has_audio && !f.has_video && !f.url.is_empty())
        .max_by_key(|f| (audio_codec_score(f), f.bitrate.unwrap_or(0)))
        .cloned();

    // Prefer adaptive video streams up to `max_h` when paired audio is available,
    // or fall back to muxed streams when no separate audio exists.
    let mut video_candidates: Vec<&StreamFormat> = all_formats
        .iter()
        .filter(|f| f.has_video && !f.url.is_empty())
        .filter(|f| f.has_audio || best_audio.is_some())
        .collect();

    if video_candidates.is_empty() {
        // Last resort: HLS manifest for live streams.
        if let Some(ref hls) = hls_manifest_url {
            let hls_url = hls.clone();
            let exp = extract_expiry_unix(&hls_url);
            return Ok(ResolvedStreams {
                video_id: video_id.to_string(),
                video_url: hls_url,
                audio_url: None,
                video_format: None,
                audio_format: None,
                all_formats,
                captions,
                hls_manifest_url,
                user_agent: None,
                referer: None,
                client_name: None,
                resolved_at_unix: now,
                expires_at_unix: exp,
            });
        }
        return Err(ProviderError::NoPlayableStream(video_id.to_string()));
    }

    // Separate candidates <= max_h from larger ones.
    let within_cap: Vec<&StreamFormat> = video_candidates
        .iter()
        .copied()
        .filter(|f| f.height.unwrap_or(0) <= max_h)
        .collect();
    if !within_cap.is_empty() {
        video_candidates = within_cap;
    } else {
        // If all streams exceed `max_h`, pick the smallest available height.
        video_candidates.sort_by_key(|f| f.height.unwrap_or(u32::MAX));
        let min_h = video_candidates[0].height;
        video_candidates.retain(|f| f.height == min_h);
    }

    video_candidates.sort_by(|a, b| {
        b.height
            .unwrap_or(0)
            .cmp(&a.height.unwrap_or(0))
            .then_with(|| video_codec_score(b).cmp(&video_codec_score(a)))
            .then_with(|| b.fps.unwrap_or(0).cmp(&a.fps.unwrap_or(0)))
            .then_with(|| b.bitrate.unwrap_or(0).cmp(&a.bitrate.unwrap_or(0)))
            .then_with(|| b.has_audio.cmp(&a.has_audio))
    });

    let chosen_video = video_candidates[0].clone();
    let (audio_url, audio_format) = if chosen_video.has_audio {
        (None, None)
    } else {
        match best_audio {
            Some(a) => (Some(a.url.clone()), Some(a)),
            None => (None, None),
        }
    };

    let exp = extract_expiry_unix(&chosen_video.url)
        .into_iter()
        .chain(audio_url.as_deref().and_then(extract_expiry_unix))
        .min();

    Ok(ResolvedStreams {
        video_id: video_id.to_string(),
        video_url: chosen_video.url.clone(),
        audio_url,
        video_format: Some(chosen_video),
        audio_format,
        all_formats,
        captions,
        hls_manifest_url,
        user_agent: None,
        referer: None,
        client_name: None,
        resolved_at_unix: now,
        expires_at_unix: exp,
    })
}

/// Check if an error message indicates an expired or rejected YouTube signed stream URL.
pub fn looks_like_expired_url_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("403")
        || lower.contains("410")
        || lower.contains("forbidden")
        || lower.contains("gone")
        || lower.contains("expired")
        || lower.contains("failed to open")
        || lower.contains("loading failed")
}
