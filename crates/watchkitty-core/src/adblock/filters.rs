use crate::config::DEFAULT_USER_AGENT;
use crate::models::FilterListEntry;
use thiserror::Error;
use tracing::info;

#[derive(Debug, Error)]
pub enum FilterError {
    #[error("Failed to download filter list '{name}': {source}")]
    Download {
        name: String,
        source: reqwest::Error,
    },
    #[error("HTTP {status} when downloading filter list '{name}'")]
    HttpStatus { name: String, status: u16 },
    #[error("Invalid filter list URL: {0}")]
    InvalidUrl(String),
    #[error("I/O error persisting filter list: {0}")]
    Io(#[from] std::io::Error),
}

/// Download the raw Adblock Plus / EasyList / EasyPrivacy syntax text for a subscription URL.
pub async fn download_filter_list(name: &str, raw_url: &str) -> Result<String, FilterError> {
    let parsed = url::Url::parse(raw_url.trim())
        .map_err(|e| FilterError::InvalidUrl(format!("{raw_url}: {e}")))?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(FilterError::InvalidUrl(format!(
            "Unsupported scheme '{}'",
            parsed.scheme()
        )));
    }

    let client = reqwest::Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| FilterError::Download {
            name: name.to_string(),
            source: e,
        })?;

    info!(name, url = %parsed, "Downloading filter list");
    let resp = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| FilterError::Download {
            name: name.to_string(),
            source: e,
        })?;

    if !resp.status().is_success() {
        return Err(FilterError::HttpStatus {
            name: name.to_string(),
            status: resp.status().as_u16(),
        });
    }

    resp.text().await.map_err(|e| FilterError::Download {
        name: name.to_string(),
        source: e,
    })
}

/// Split raw filter-list text into normalized, non-comment rule lines.
pub fn extract_rule_lines(rules_text: &str) -> Vec<String> {
    rules_text
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('!')
                && !line.starts_with('[') // Skip "[Adblock Plus 2.0]" headers
        })
        .map(str::to_string)
        .collect()
}

/// Combine all enabled filter lists into one deduplicated list of rules.
pub fn collect_enabled_rules(lists: &[FilterListEntry]) -> Vec<String> {
    let mut rules = Vec::new();
    for list in lists {
        if !list.enabled {
            continue;
        }
        rules.extend(extract_rule_lines(&list.rules_text));
    }
    rules
}

/// Infer an `adblock-rust` request resource type from a URL and context hint.
pub fn infer_resource_type(url: &str, hint: Option<&str>) -> String {
    if let Some(h) = hint {
        return h.to_string();
    }
    let lower = url.to_ascii_lowercase();
    if lower.contains(".jpg")
        || lower.contains(".jpeg")
        || lower.contains(".png")
        || lower.contains(".webp")
        || lower.contains(".gif")
        || lower.contains("ytimg.com")
    {
        "image".to_string()
    } else if lower.contains(".js") {
        "script".to_string()
    } else if lower.contains(".css") {
        "stylesheet".to_string()
    } else if lower.contains("googlevideo.com") || lower.contains(".mp4") || lower.contains(".webm")
    {
        "media".to_string()
    } else {
        "xmlhttprequest".to_string()
    }
}

/// Baseline built-in network block rules applied immediately on first run
/// before the user fetches full EasyList/EasyPrivacy subscriptions.
pub const BOOTSTRAP_AD_PRIVACY_RULES: &[&str] = &[
    "||doubleclick.net^",
    "||googlesyndication.com^",
    "||googleadservices.com^",
    "||google-analytics.com^",
    "||youtube.com/api/stats/ads^",
    "||youtube.com/pagead/^",
    "||youtube.com/ptracking^",
    "||youtube.com/get_midroll_info^",
];
