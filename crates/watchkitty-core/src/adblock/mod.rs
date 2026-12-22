pub mod filters;

use crate::adblock::filters::{
    collect_enabled_rules, infer_resource_type, BOOTSTRAP_AD_PRIVACY_RULES,
};
use crate::models::FilterListEntry;
use adblock::engine::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tracing::{debug, info};

/// Result of evaluating a network request against Brave's `adblock-rust` engine.
#[derive(Debug, Clone)]
pub struct FilterDecision {
    pub blocked: bool,
    pub matched_filter: Option<String>,
    pub exception: Option<String>,
}

/// Thread-safe wrapper around Brave's `adblock-rust` network filtering engine.
///
/// NOTE: Network-level filtering blocks ad/telemetry/tracking domains and URLs
/// (EasyList/EasyPrivacy/custom rules), such as thumbnail trackers, doubleclick,
/// pagead, and stats/ads pings. It CANNOT remove advertisements stitched directly
/// into the primary video media stream; those require segment skipping (e.g.,
/// SponsorBlock for creator-embedded sponsors).
#[derive(Clone)]
pub struct AdblockService {
    inner: Arc<RwLock<EngineState>>,
    enabled: Arc<AtomicBool>,
    checked_count: Arc<AtomicU64>,
    blocked_count: Arc<AtomicU64>,
}

struct EngineState {
    engine: Engine,
    rule_count: usize,
    list_count: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct AdblockStats {
    pub enabled: bool,
    pub loaded_lists: usize,
    pub loaded_rules: usize,
    pub checked_requests: u64,
    pub blocked_requests: u64,
}

impl AdblockService {
    /// Initialize with baseline bootstrap network rules so filtering works immediately on first run.
    pub fn new(enabled: bool) -> Self {
        let mut set = FilterSet::new(true);
        let baseline = BOOTSTRAP_AD_PRIVACY_RULES.join("\n");
        let count = BOOTSTRAP_AD_PRIVACY_RULES.len();
        set.add_filter_list(baseline, ParseOptions::default());
        let engine = Engine::new_with_filter_set(set);
        Self {
            inner: Arc::new(RwLock::new(EngineState {
                engine,
                rule_count: count,
                list_count: 1,
            })),
            enabled: Arc::new(AtomicBool::new(enabled)),
            checked_count: Arc::new(AtomicU64::new(0)),
            blocked_count: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Rebuild the immutable `adblock-rust` Engine atomically from persisted filter lists.
    /// Always includes baseline rules if no downloaded lists have rules yet so protection stays active.
    pub fn reload_from_lists(&self, lists: &[FilterListEntry]) {
        let enabled_lists: Vec<&FilterListEntry> = lists.iter().filter(|l| l.enabled).collect();
        let mut combined_rules = collect_enabled_rules(lists);

        // Include baseline rules when user hasn't fetched EasyList/EasyPrivacy yet.
        let has_large_list = combined_rules.len() >= 100;
        if !has_large_list && !enabled_lists.is_empty() {
            for r in BOOTSTRAP_AD_PRIVACY_RULES {
                combined_rules.push((*r).to_string());
            }
        }

        let rule_count = combined_rules.len();
        let mut filter_set = FilterSet::new(true);
        filter_set.add_filter_list(combined_rules.join("\n"), ParseOptions::default());
        let engine = Engine::new_with_filter_set(filter_set);

        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        guard.engine = engine;
        guard.rule_count = rule_count;
        guard.list_count = enabled_lists.len();
        info!(
            lists = guard.list_count,
            rules = guard.rule_count,
            "Rebuilt adblock-rust Engine"
        );
    }

    /// Build an engine directly from raw EasyList/ABP syntax text (primarily for testing).
    #[allow(dead_code)]
    pub fn from_raw_rules(raw_rules: &str, enabled: bool) -> Self {
        let lines = filters::extract_rule_lines(raw_rules);
        let mut set = FilterSet::new(true);
        set.add_filter_list(raw_rules.to_string(), ParseOptions::default());
        let engine = Engine::new_with_filter_set(set);
        Self {
            inner: Arc::new(RwLock::new(EngineState {
                engine,
                rule_count: lines.len(),
                list_count: 1,
            })),
            enabled: Arc::new(AtomicBool::new(enabled)),
            checked_count: Arc::new(AtomicU64::new(0)),
            blocked_count: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Evaluate whether an outgoing network request should be blocked.
    pub fn check_request(
        &self,
        url: &str,
        source_url: &str,
        resource_type_hint: Option<&str>,
    ) -> FilterDecision {
        if !self.is_enabled() {
            return FilterDecision {
                blocked: false,
                matched_filter: None,
                exception: None,
            };
        }

        self.checked_count.fetch_add(1, Ordering::Relaxed);
        let res_type = infer_resource_type(url, resource_type_hint);
        let Ok(req) = Request::new(url, source_url, &res_type, "GET") else {
            return FilterDecision {
                blocked: false,
                matched_filter: None,
                exception: None,
            };
        };

        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let result = guard.engine.check_network_request(&req);
        let blocked = result.should_block();
        if blocked {
            self.blocked_count.fetch_add(1, Ordering::Relaxed);
            debug!(
                url,
                source_url,
                filter = ?result.filter,
                "Blocked network request via adblock-rust"
            );
        }

        FilterDecision {
            blocked,
            matched_filter: result.filter.map(|f| f.to_string()),
            exception: result.exception.map(|e| e.to_string()),
        }
    }

    pub fn stats(&self) -> AdblockStats {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        AdblockStats {
            enabled: self.is_enabled(),
            loaded_lists: guard.list_count,
            loaded_rules: guard.rule_count,
            checked_requests: self.checked_count.load(Ordering::Relaxed),
            blocked_requests: self.blocked_count.load(Ordering::Relaxed),
        }
    }
}
