pub mod innertube;
pub mod metadata;
pub mod provider;
pub mod search;
pub mod streams;

use crate::adblock::AdblockService;
use crate::config::DEFAULT_USER_AGENT;
use crate::youtube::provider::ProviderError;
use bytes::Bytes;

/// Download an arbitrary remote asset (e.g. video thumbnail) while respecting `adblock-rust` rules.
pub async fn fetch_filtered_bytes(
    client: &reqwest::Client,
    adblock: &AdblockService,
    url: &str,
    source_url: &str,
    resource_type_hint: Option<&str>,
) -> Result<Bytes, ProviderError> {
    let decision = adblock.check_request(url, source_url, resource_type_hint);
    if decision.blocked {
        return Err(ProviderError::BlockedByFilter(
            decision
                .matched_filter
                .unwrap_or_else(|| "Matched block rule".to_string()),
        ));
    }

    let resp = client
        .get(url)
        .header(reqwest::header::USER_AGENT, DEFAULT_USER_AGENT)
        .send()
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))?;

    if !resp.status().is_success() {
        return Err(ProviderError::Network(format!(
            "HTTP {} fetching {url}",
            resp.status()
        )));
    }

    resp.bytes()
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))
}
