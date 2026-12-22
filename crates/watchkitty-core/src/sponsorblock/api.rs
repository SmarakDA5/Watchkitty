use crate::config::DEFAULT_USER_AGENT;
use crate::sponsorblock::{normalize_segments, SkipSegment, SponsorCategory};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tracing::{debug, warn};

#[derive(Debug, Error)]
pub enum SponsorBlockError {
    #[error("HTTP error contacting SponsorBlock: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Failed to parse SponsorBlock response: {0}")]
    Parse(String),
    #[error("Invalid segment range ({start:.2}s - {end:.2}s)")]
    InvalidSegment { start: f64, end: f64 },
    #[error("SponsorBlock API returned status {status}: {body}")]
    ApiStatus { status: u16, body: String },
}

#[derive(Debug, Clone)]
pub struct SponsorBlockClient {
    http: reqwest::Client,
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct HashBucketEntry {
    #[serde(rename = "videoID")]
    video_id: String,
    segments: Vec<RawSegment>,
}

#[derive(Debug, Deserialize)]
struct RawSegment {
    segment: [f64; 2],
    #[serde(rename = "UUID")]
    uuid: String,
    category: String,
    #[serde(rename = "actionType", default = "default_action_type")]
    action_type: String,
    #[serde(rename = "videoDuration")]
    video_duration: Option<f64>,
    votes: Option<i64>,
}

fn default_action_type() -> String {
    "skip".to_string()
}

#[derive(Debug, Serialize)]
struct SubmitSegmentRequest<'a> {
    #[serde(rename = "videoID")]
    video_id: &'a str,
    #[serde(rename = "userID")]
    user_id: &'a str,
    segments: Vec<SubmitSegmentItem<'a>>,
}

#[derive(Debug, Serialize)]
struct SubmitSegmentItem<'a> {
    segment: [f64; 2],
    category: &'a str,
    #[serde(rename = "actionType")]
    action_type: &'a str,
}

impl SponsorBlockClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(DEFAULT_USER_AGENT)
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let base_url = base_url.into().trim_end_matches('/').to_string();
        Self { http, base_url }
    }

    pub fn set_base_url(&mut self, base_url: impl Into<String>) {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Compute the 4-character lowercase SHA-256 prefix for SponsorBlock k-anonymity lookups.
    pub fn hash_prefix(video_id: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(video_id.as_bytes());
        let digest = hasher.finalize();
        let full_hex = hex::encode(digest);
        full_hex[..4].to_string()
    }

    /// Fetch skip segments for `video_id` using SponsorBlock's k-anonymous hash prefix endpoint.
    pub async fn fetch_segments(
        &self,
        video_id: &str,
        categories: &[SponsorCategory],
    ) -> Result<Vec<SkipSegment>, SponsorBlockError> {
        if video_id.trim().is_empty() {
            return Ok(Vec::new());
        }
        let cats: Vec<&str> = if categories.is_empty() {
            SponsorCategory::ALL.iter().map(|c| c.api_name()).collect()
        } else {
            categories.iter().map(|c| c.api_name()).collect()
        };
        let cats_json = serde_json::to_string(&cats)
            .map_err(|e| SponsorBlockError::Parse(e.to_string()))?;
        let prefix = Self::hash_prefix(video_id);
        let url = format!("{}/api/skipSegments/{prefix}", self.base_url);

        debug!(video_id, prefix, url, "Fetching SponsorBlock segments");
        let resp = self
            .http
            .get(&url)
            .query(&[
                ("categories", cats_json.as_str()),
                ("actionTypes", r#"["skip"]"#),
                ("service", "YouTube"),
            ])
            .send()
            .await?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            warn!(video_id, status, "SponsorBlock non-success status");
            return Err(SponsorBlockError::ApiStatus { status, body });
        }

        let body = resp.text().await?;
        parse_hash_bucket_response(&body, video_id)
    }

    /// Submit a user-verified segment to the SponsorBlock API.
    pub async fn submit_segment(
        &self,
        video_id: &str,
        user_id: &str,
        start: f64,
        end: f64,
        category: SponsorCategory,
    ) -> Result<String, SponsorBlockError> {
        if !start.is_finite() || !end.is_finite() || start < 0.0 || end <= start + 0.5 {
            return Err(SponsorBlockError::InvalidSegment { start, end });
        }
        let url = format!("{}/api/skipSegments", self.base_url);
        let payload = SubmitSegmentRequest {
            video_id,
            user_id,
            segments: vec![SubmitSegmentItem {
                segment: [start, end],
                category: category.api_name(),
                action_type: "skip",
            }],
        };

        let resp = self.http.post(&url).json(&payload).send().await?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(SponsorBlockError::ApiStatus {
                status: status.as_u16(),
                body,
            });
        }
        Ok(body)
    }
}

/// Parse a SponsorBlock k-anonymity response array, extracting and normalizing segments matching `target_video_id`.
pub fn parse_hash_bucket_response(
    json_body: &str,
    target_video_id: &str,
) -> Result<Vec<SkipSegment>, SponsorBlockError> {
    let entries: Vec<HashBucketEntry> =
        serde_json::from_str(json_body).map_err(|e| SponsorBlockError::Parse(e.to_string()))?;

    let mut out = Vec::new();
    for entry in entries {
        if entry.video_id != target_video_id {
            continue;
        }
        for raw in entry.segments {
            let Some(category) = SponsorCategory::from_api_name(&raw.category) else {
                continue;
            };
            out.push(SkipSegment {
                uuid: raw.uuid,
                start: raw.segment[0],
                end: raw.segment[1],
                category,
                action_type: raw.action_type,
                video_duration: raw.video_duration,
                votes: raw.votes,
            });
        }
    }

    Ok(normalize_segments(out))
}

/// Parse a direct non-hashed `/api/skipSegments?videoID=...` response array (kept for compatibility).
#[allow(dead_code)]
pub fn parse_direct_segments_response(json_body: &str) -> Result<Vec<SkipSegment>, SponsorBlockError> {
    let raw_list: Vec<RawSegment> =
        serde_json::from_str(json_body).map_err(|e| SponsorBlockError::Parse(e.to_string()))?;
    let mut out = Vec::new();
    for raw in raw_list {
        let Some(category) = SponsorCategory::from_api_name(&raw.category) else {
            continue;
        };
        out.push(SkipSegment {
            uuid: raw.uuid,
            start: raw.segment[0],
            end: raw.segment[1],
            category,
            action_type: raw.action_type,
            video_duration: raw.video_duration,
            votes: raw.votes,
        });
    }
    Ok(normalize_segments(out))
}
