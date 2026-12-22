pub mod api;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fmt;

/// All eight SponsorBlock categories required by the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SponsorCategory {
    Sponsor,
    SelfPromo,
    Interaction,
    Intro,
    Outro,
    Preview,
    Filler,
    MusicOfftopic,
}

impl SponsorCategory {
    pub const ALL: &'static [SponsorCategory] = &[
        SponsorCategory::Sponsor,
        SponsorCategory::SelfPromo,
        SponsorCategory::Interaction,
        SponsorCategory::Intro,
        SponsorCategory::Outro,
        SponsorCategory::Preview,
        SponsorCategory::Filler,
        SponsorCategory::MusicOfftopic,
    ];

    pub fn api_name(self) -> &'static str {
        match self {
            SponsorCategory::Sponsor => "sponsor",
            SponsorCategory::SelfPromo => "selfpromo",
            SponsorCategory::Interaction => "interaction",
            SponsorCategory::Intro => "intro",
            SponsorCategory::Outro => "outro",
            SponsorCategory::Preview => "preview",
            SponsorCategory::Filler => "filler",
            SponsorCategory::MusicOfftopic => "music_offtopic",
        }
    }

    pub fn from_api_name(name: &str) -> Option<Self> {
        match name.trim() {
            "sponsor" => Some(SponsorCategory::Sponsor),
            "selfpromo" => Some(SponsorCategory::SelfPromo),
            "interaction" => Some(SponsorCategory::Interaction),
            "intro" => Some(SponsorCategory::Intro),
            "outro" => Some(SponsorCategory::Outro),
            "preview" => Some(SponsorCategory::Preview),
            "filler" => Some(SponsorCategory::Filler),
            "music_offtopic" => Some(SponsorCategory::MusicOfftopic),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SponsorCategory::Sponsor => "Sponsor",
            SponsorCategory::SelfPromo => "Self-promotion",
            SponsorCategory::Interaction => "Interaction reminder",
            SponsorCategory::Intro => "Intro / Intermission",
            SponsorCategory::Outro => "Outro / Endcards",
            SponsorCategory::Preview => "Preview / Recap",
            SponsorCategory::Filler => "Filler / Tangent",
            SponsorCategory::MusicOfftopic => "Non-music section",
        }
    }

    /// RGB color (0.0..=1.0) matching conventional SponsorBlock segment hues.
    pub fn color_rgb(self) -> (f32, f32, f32) {
        match self {
            SponsorCategory::Sponsor => (0.0, 0.83, 0.0),
            SponsorCategory::SelfPromo => (1.0, 1.0, 0.0),
            SponsorCategory::Interaction => (0.8, 0.0, 1.0),
            SponsorCategory::Intro => (0.0, 1.0, 1.0),
            SponsorCategory::Outro => (0.01, 0.01, 0.93),
            SponsorCategory::Preview => (0.0, 0.56, 0.84),
            SponsorCategory::Filler => (0.45, 0.0, 1.0),
            SponsorCategory::MusicOfftopic => (1.0, 0.6, 0.0),
        }
    }

    pub fn default_enabled(self) -> bool {
        matches!(
            self,
            SponsorCategory::Sponsor
                | SponsorCategory::SelfPromo
                | SponsorCategory::Interaction
                | SponsorCategory::Intro
                | SponsorCategory::Outro
                | SponsorCategory::Preview
                | SponsorCategory::MusicOfftopic
        )
    }

    pub fn default_auto_skip(self) -> bool {
        matches!(
            self,
            SponsorCategory::Sponsor
                | SponsorCategory::SelfPromo
                | SponsorCategory::Interaction
                | SponsorCategory::MusicOfftopic
        )
    }
}

impl fmt::Display for SponsorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryPreference {
    pub enabled: bool,
    pub auto_skip: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SponsorBlockPreferences {
    pub categories: BTreeMap<SponsorCategory, CategoryPreference>,
}

impl Default for SponsorBlockPreferences {
    fn default() -> Self {
        let mut categories = BTreeMap::new();
        for &cat in SponsorCategory::ALL {
            categories.insert(
                cat,
                CategoryPreference {
                    enabled: cat.default_enabled(),
                    auto_skip: cat.default_auto_skip(),
                },
            );
        }
        Self { categories }
    }
}

impl SponsorBlockPreferences {
    pub fn is_enabled(&self, cat: SponsorCategory) -> bool {
        self.categories
            .get(&cat)
            .map(|p| p.enabled)
            .unwrap_or(false)
    }

    pub fn is_auto_skip(&self, cat: SponsorCategory) -> bool {
        self.categories
            .get(&cat)
            .map(|p| p.enabled && p.auto_skip)
            .unwrap_or(false)
    }

    pub fn enabled_categories(&self) -> Vec<SponsorCategory> {
        SponsorCategory::ALL
            .iter()
            .copied()
            .filter(|c| self.is_enabled(*c))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkipSegment {
    pub uuid: String,
    pub start: f64,
    pub end: f64,
    pub category: SponsorCategory,
    pub action_type: String,
    pub video_duration: Option<f64>,
    pub votes: Option<i64>,
}

impl SkipSegment {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    pub fn is_valid(&self) -> bool {
        self.start.is_finite()
            && self.end.is_finite()
            && self.start >= 0.0
            && self.end > self.start + 0.05
            && !self.uuid.is_empty()
    }

    pub fn contains(&self, position: f64) -> bool {
        position >= self.start && position < self.end - 0.15
    }
}

/// Pure, side-effect-free state machine that decides when playback should skip a SponsorBlock segment.
#[derive(Debug, Clone, Default)]
pub struct SkipEngine {
    segments: Vec<SkipSegment>,
    skipped_once: HashSet<String>,
    last_position: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SkipDecision {
    None,
    AutoSkip {
        segment: SkipSegment,
        target_seconds: f64,
    },
    OfferManualSkip {
        segment: SkipSegment,
    },
}

impl SkipEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_segments(&mut self, mut segments: Vec<SkipSegment>) {
        segments.retain(|s| s.is_valid());
        segments.sort_by(|a, b| {
            a.start
                .total_cmp(&b.start)
                .then_with(|| b.end.total_cmp(&a.end))
        });
        self.segments = segments;
        self.skipped_once.clear();
        self.last_position = 0.0;
    }

    pub fn clear(&mut self) {
        self.segments.clear();
        self.skipped_once.clear();
        self.last_position = 0.0;
    }

    pub fn segments(&self) -> &[SkipSegment] {
        &self.segments
    }

    /// Re-arm segments after the user explicitly seeks backward so they can revisit content.
    pub fn notify_manual_seek(&mut self, new_position: f64) {
        if new_position + 1.0 < self.last_position {
            self.skipped_once.clear();
        }
        self.last_position = new_position;
    }

    /// Evaluate the current playback position against loaded segments and user preferences.
    pub fn evaluate(
        &mut self,
        position: f64,
        global_enabled: bool,
        global_auto_skip: bool,
        prefs: &SponsorBlockPreferences,
    ) -> SkipDecision {
        // Detect user backward scrub even if notified indirectly through mpv position updates.
        if position + 3.0 < self.last_position {
            let to_rearm: Vec<String> = self
                .segments
                .iter()
                .filter(|s| s.start >= position)
                .map(|s| s.uuid.clone())
                .collect();
            for uuid in to_rearm {
                self.skipped_once.remove(&uuid);
            }
        }
        self.last_position = position;

        if !global_enabled {
            return SkipDecision::None;
        }

        // Find the active skip-action segment containing `position`.
        let matching: Vec<SkipSegment> = self
            .segments
            .iter()
            .filter(|s| s.action_type == "skip" || s.action_type.is_empty())
            .filter(|s| prefs.is_enabled(s.category))
            .filter(|s| s.contains(position))
            .cloned()
            .collect();

        if matching.is_empty() {
            return SkipDecision::None;
        }

        // Prefer auto-skippable segment that hasn't been auto-skipped yet.
        if global_auto_skip {
            if let Some(seg) = matching
                .iter()
                .find(|s| prefs.is_auto_skip(s.category) && !self.skipped_once.contains(&s.uuid))
            {
                let mut target = seg.end;
                self.skipped_once.insert(seg.uuid.clone());

                // Chain adjacent/overlapping auto-skip segments to avoid double-jump stutter.
                let mut extended = true;
                while extended {
                    extended = false;
                    for other in &self.segments {
                        if (other.action_type == "skip" || other.action_type.is_empty())
                            && prefs.is_auto_skip(other.category)
                            && !self.skipped_once.contains(&other.uuid)
                            && other.start <= target + 0.25
                            && other.end > target
                        {
                            target = other.end;
                            self.skipped_once.insert(other.uuid.clone());
                            extended = true;
                        }
                    }
                }

                return SkipDecision::AutoSkip {
                    segment: seg.clone(),
                    target_seconds: target,
                };
            }
        }

        // Otherwise surface the first matching enabled segment for manual skipping.
        SkipDecision::OfferManualSkip {
            segment: matching[0].clone(),
        }
    }

    /// Return the segment to skip to if the user presses "Skip segment" manually right now.
    pub fn manual_skip_target(
        &mut self,
        position: f64,
        prefs: &SponsorBlockPreferences,
    ) -> Option<(SkipSegment, f64)> {
        let seg = self
            .segments
            .iter()
            .filter(|s| s.action_type == "skip" || s.action_type.is_empty())
            .filter(|s| prefs.is_enabled(s.category))
            .find(|s| s.contains(position))?
            .clone();
        self.skipped_once.insert(seg.uuid.clone());
        let target = seg.end;
        Some((seg, target))
    }

    /// Return the next upcoming segment starting strictly after `position`.
    pub fn next_segment(
        &self,
        position: f64,
        prefs: &SponsorBlockPreferences,
    ) -> Option<&SkipSegment> {
        self.segments
            .iter()
            .filter(|s| s.action_type == "skip" || s.action_type.is_empty())
            .filter(|s| prefs.is_enabled(s.category))
            .find(|s| s.start > position)
    }
}

/// Normalize, deduplicate by UUID, and filter invalid raw segments.
pub fn normalize_segments(mut segments: Vec<SkipSegment>) -> Vec<SkipSegment> {
    let mut seen = HashSet::new();
    segments.retain(|s| s.is_valid() && seen.insert(s.uuid.clone()));
    segments.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then_with(|| b.end.total_cmp(&a.end))
    });
    segments
}
