use crate::config::DEFAULT_USER_AGENT;
use crate::models::{DownloadMode, QualityPreset, ResolvedStreams, StreamFormat};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("No suitable stream available for {mode}")]
    NoFormat { mode: String },
    #[error("HTTP error downloading media: {0}")]
    Http(#[from] reqwest::Error),
    #[error("HTTP status {status} while downloading media")]
    HttpStatus { status: u16 },
    #[error("I/O error writing download: {0}")]
    Io(#[from] std::io::Error),
    #[error("Download canceled")]
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadPlan {
    pub mode: DownloadMode,
    pub primary_format: StreamFormat,
    pub secondary_audio: Option<StreamFormat>,
    pub primary_filename: String,
    pub secondary_filename: Option<String>,
    pub output_filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadResult {
    pub file_path: PathBuf,
    pub secondary_path: Option<PathBuf>,
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub muxed: bool,
    pub note: Option<String>,
}

/// Sanitize a video title for safe Windows, Linux, and Android filenames.
pub fn sanitize_filename(raw: &str, max_len: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    let out: String = trimmed.chars().take(max_len).collect();
    if out.is_empty() {
        "watchkitty_media".to_string()
    } else {
        out.to_string()
    }
}

pub fn extension_for_format(fmt: &StreamFormat) -> &'static str {
    let m = fmt.mime_type.to_ascii_lowercase();
    if m.starts_with("audio/") {
        if m.contains("webm") || m.contains("opus") {
            "opus.webm"
        } else if m.contains("mp4") || m.contains("m4a") {
            "m4a"
        } else {
            "audio"
        }
    } else if m.contains("webm") {
        "webm"
    } else {
        "mp4"
    }
}

/// Select the exact stream(s) to download for `VideoOnly`, `AudioOnly`, or `VideoAndAudio`.
pub fn build_download_plan(
    title: &str,
    video_id: &str,
    streams: &ResolvedStreams,
    mode: DownloadMode,
    preferred_quality: QualityPreset,
) -> Result<DownloadPlan, DownloadError> {
    let stem = format!("{}-{}", sanitize_filename(title, 64), sanitize_filename(video_id, 16));
    let max_h = preferred_quality.max_height().unwrap_or(1080);

    match mode {
        DownloadMode::VideoOnly => {
            let mut candidates: Vec<&StreamFormat> = streams
                .all_formats
                .iter()
                .filter(|f| f.has_video && !f.has_audio && !f.url.is_empty())
                .collect();
            if candidates.is_empty() {
                candidates = streams
                    .all_formats
                    .iter()
                    .filter(|f| f.has_video && !f.url.is_empty())
                    .collect();
            }
            if candidates.is_empty() {
                return Err(DownloadError::NoFormat {
                    mode: mode.label().to_string(),
                });
            }
            let within: Vec<&StreamFormat> = candidates
                .iter()
                .copied()
                .filter(|f| f.height.unwrap_or(0) <= max_h)
                .collect();
            if !within.is_empty() {
                candidates = within;
            }
            candidates.sort_by(|a, b| {
                b.height
                    .unwrap_or(0)
                    .cmp(&a.height.unwrap_or(0))
                    .then_with(|| b.fps.unwrap_or(0).cmp(&a.fps.unwrap_or(0)))
                    .then_with(|| b.bitrate.unwrap_or(0).cmp(&a.bitrate.unwrap_or(0)))
            });
            let primary = candidates[0].clone();
            let ext = extension_for_format(&primary);
            let filename = format!("{stem}.video.{ext}");
            Ok(DownloadPlan {
                mode,
                primary_format: primary,
                secondary_audio: None,
                primary_filename: filename.clone(),
                secondary_filename: None,
                output_filename: filename,
            })
        }
        DownloadMode::AudioOnly => {
            let best_audio = streams
                .all_formats
                .iter()
                .filter(|f| f.has_audio && !f.has_video && !f.url.is_empty())
                .max_by_key(|f| {
                    let is_m4a = f.mime_type.to_ascii_lowercase().contains("mp4") as u32;
                    (is_m4a, f.bitrate.unwrap_or(0))
                })
                .or_else(|| {
                    streams
                        .all_formats
                        .iter()
                        .filter(|f| f.has_audio && !f.url.is_empty())
                        .max_by_key(|f| f.bitrate.unwrap_or(0))
                })
                .cloned()
                .ok_or_else(|| DownloadError::NoFormat {
                    mode: mode.label().to_string(),
                })?;
            let ext = extension_for_format(&best_audio);
            let filename = format!("{stem}.audio.{ext}");
            Ok(DownloadPlan {
                mode,
                primary_format: best_audio,
                secondary_audio: None,
                primary_filename: filename.clone(),
                secondary_filename: None,
                output_filename: filename,
            })
        }
        DownloadMode::VideoAndAudio => {
            // Prefer MP4/AVC video + M4A/AAC audio pair when muxing works, else best muxed stream.
            let best_muxed = streams
                .all_formats
                .iter()
                .filter(|f| f.has_video && f.has_audio && !f.url.is_empty())
                .max_by_key(|f| (f.height.unwrap_or(0), f.bitrate.unwrap_or(0)))
                .cloned();

            let best_mp4_video = streams
                .all_formats
                .iter()
                .filter(|f| {
                    f.has_video
                        && !f.has_audio
                        && f.height.unwrap_or(0) <= max_h
                        && f.mime_type.to_ascii_lowercase().contains("mp4")
                        && !f.url.is_empty()
                })
                .max_by_key(|f| (f.height.unwrap_or(0), f.fps.unwrap_or(0), f.bitrate.unwrap_or(0)))
                .cloned();

            let best_m4a_audio = streams
                .all_formats
                .iter()
                .filter(|f| {
                    f.has_audio
                        && !f.has_video
                        && f.mime_type.to_ascii_lowercase().contains("mp4")
                        && !f.url.is_empty()
                })
                .max_by_key(|f| f.bitrate.unwrap_or(0))
                .cloned();

            // If we have a high-res adaptive MP4+M4A pair, choose it (muxed via ffmpeg on desktop or MediaMuxer on Android).
            if let (Some(v), Some(a)) = (best_mp4_video, best_m4a_audio) {
                let vh = v.height.unwrap_or(0);
                let mh = best_muxed.as_ref().and_then(|m| m.height).unwrap_or(0);
                if vh > mh || best_muxed.is_none() {
                    return Ok(DownloadPlan {
                        mode,
                        primary_format: v,
                        secondary_audio: Some(a),
                        primary_filename: format!("{stem}.vpart.mp4"),
                        secondary_filename: Some(format!("{stem}.apart.m4a")),
                        output_filename: format!("{stem}.mp4"),
                    });
                }
            }

            if let Some(m) = best_muxed {
                let ext = extension_for_format(&m);
                let filename = format!("{stem}.{ext}");
                return Ok(DownloadPlan {
                    mode,
                    primary_format: m,
                    secondary_audio: None,
                    primary_filename: filename.clone(),
                    secondary_filename: None,
                    output_filename: filename,
                });
            }

            Err(DownloadError::NoFormat {
                mode: mode.label().to_string(),
            })
        }
    }
}

/// Download a planned stream bundle to `target_dir` with progress callback.
/// If `secondary_audio` is present and `try_ffmpeg_mux` is true and `ffmpeg` is in `PATH`,
/// merges into one `.mp4` and deletes the temporary part files.
pub async fn execute_download<F>(
    target_dir: &Path,
    plan: &DownloadPlan,
    try_ffmpeg_mux: bool,
    cancel: CancellationToken,
    mut on_progress: F,
) -> Result<DownloadResult, DownloadError>
where
    F: FnMut(u64, Option<u64>),
{
    tokio::fs::create_dir_all(target_dir).await?;
    let client = reqwest::Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .timeout(std::time::Duration::from_secs(300))
        .build()?;

    let primary_path = target_dir.join(&plan.primary_filename);
    let total_est = match (plan.primary_format.content_length, plan.secondary_audio.as_ref().and_then(|a| a.content_length)) {
        (Some(p), Some(s)) => Some(p + s),
        (Some(p), None) => Some(p),
        _ => None,
    };

    let bytes_p = download_url_to_file(&client, &plan.primary_format.url, &primary_path, cancel.clone(), |done| {
        on_progress(done, total_est);
    })
    .await?;

    if let (Some(audio), Some(sec_name)) = (&plan.secondary_audio, &plan.secondary_filename) {
        let secondary_path = target_dir.join(sec_name);
        let bytes_a = download_url_to_file(&client, &audio.url, &secondary_path, cancel, |done| {
            on_progress(bytes_p + done, total_est);
        })
        .await?;
        let combined = bytes_p + bytes_a;

        if try_ffmpeg_mux {
            let output_path = target_dir.join(&plan.output_filename);
            if try_mux_with_ffmpeg(&primary_path, &secondary_path, &output_path) {
                let _ = tokio::fs::remove_file(&primary_path).await;
                let _ = tokio::fs::remove_file(&secondary_path).await;
                info!(output = %output_path.display(), "Muxed video+audio download with ffmpeg");
                return Ok(DownloadResult {
                    file_path: output_path,
                    secondary_path: None,
                    bytes_downloaded: combined,
                    total_bytes: total_est.or(Some(combined)),
                    muxed: true,
                    note: None,
                });
            }
            warn!("ffmpeg not found; kept separate video and audio files");
        }

        return Ok(DownloadResult {
            file_path: primary_path,
            secondary_path: Some(secondary_path),
            bytes_downloaded: combined,
            total_bytes: total_est.or(Some(combined)),
            muxed: false,
            note: Some("Install ffmpeg to auto-mux adaptive video+audio into one MP4 (both tracks saved).".to_string()),
        });
    }

    Ok(DownloadResult {
        file_path: primary_path,
        secondary_path: None,
        bytes_downloaded: bytes_p,
        total_bytes: total_est.or(Some(bytes_p)),
        muxed: plan.mode != DownloadMode::VideoAndAudio || plan.primary_format.has_audio,
        note: None,
    })
}

async fn download_url_to_file<F>(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    cancel: CancellationToken,
    mut on_bytes: F,
) -> Result<u64, DownloadError>
where
    F: FnMut(u64),
{
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(DownloadError::HttpStatus {
            status: resp.status().as_u16(),
        });
    }
    let mut file = tokio::fs::File::create(dest).await?;
    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                drop(file);
                let _ = tokio::fs::remove_file(dest).await;
                return Err(DownloadError::Canceled);
            }
            next = stream.next() => {
                match next {
                    Some(Ok(chunk)) => {
                        file.write_all(&chunk).await?;
                        downloaded += chunk.len() as u64;
                        on_bytes(downloaded);
                    }
                    Some(Err(e)) => {
                        drop(file);
                        let _ = tokio::fs::remove_file(dest).await;
                        return Err(DownloadError::Http(e));
                    }
                    None => break,
                }
            }
        }
    }

    file.flush().await?;
    Ok(downloaded)
}

fn try_mux_with_ffmpeg(video_path: &Path, audio_path: &Path, output_path: &Path) -> bool {
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-i",
            &video_path.to_string_lossy(),
            "-i",
            &audio_path.to_string_lossy(),
            "-c",
            "copy",
            &output_path.to_string_lossy(),
        ])
        .status();
    matches!(status, Ok(s) if s.success())
}
