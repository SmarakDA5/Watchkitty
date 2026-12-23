use crate::models::{ResolvedStreams, VideoSummary};
use crate::player::{LoadMediaRequest, MediaPlayer, PlayerError, PlayerSnapshot};
use crate::sponsorblock::{SkipDecision, SkipEngine, SkipSegment, SponsorBlockPreferences};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{debug, info};

#[derive(Debug, Clone)]
pub enum ControllerTickAction {
    None,
    AutoSkipped {
        segment: SkipSegment,
        target_seconds: f64,
    },
    OfferManualSkip {
        segment: SkipSegment,
    },
    SaveProgress {
        video_id: String,
        position_seconds: f64,
        duration_seconds: f64,
    },
    RefreshExpiredStream {
        video_id: String,
        resume_position: f64,
    },
    PlaybackEnded {
        video_id: String,
    },
}

/// Coordinates a `MediaPlayer` with SponsorBlock skipping, progress persistence,
/// and expired streaming URL recovery.
pub struct PlaybackController {
    player: Arc<dyn MediaPlayer>,
    skip_engine: SkipEngine,
    current_video: Option<VideoSummary>,
    current_streams: Option<ResolvedStreams>,
    last_progress_save: Instant,
    last_saved_position: f64,
    stream_refresh_attempted: bool,
    end_notified: bool,
    pub active_skip_prompt: Option<SkipSegment>,
    pub last_skip_banner: Option<(String, Instant)>,
}

impl PlaybackController {
    pub fn new(player: Arc<dyn MediaPlayer>) -> Self {
        Self {
            player,
            skip_engine: SkipEngine::new(),
            current_video: None,
            current_streams: None,
            last_progress_save: Instant::now(),
            last_saved_position: 0.0,
            stream_refresh_attempted: false,
            end_notified: false,
            active_skip_prompt: None,
            last_skip_banner: None,
        }
    }

    pub fn player(&self) -> &Arc<dyn MediaPlayer> {
        &self.player
    }

    pub fn current_video(&self) -> Option<&VideoSummary> {
        self.current_video.as_ref()
    }

    pub fn current_streams(&self) -> Option<&ResolvedStreams> {
        self.current_streams.as_ref()
    }

    pub fn segments(&self) -> &[SkipSegment] {
        self.skip_engine.segments()
    }

    pub fn set_segments(&mut self, segments: Vec<SkipSegment>) {
        self.skip_engine.set_segments(segments);
        self.active_skip_prompt = None;
    }

    pub fn load_video(
        &mut self,
        video: VideoSummary,
        streams: ResolvedStreams,
        start_seconds: f64,
        hwdec: bool,
    ) -> Result<(), PlayerError> {
        let subtitle_urls: Vec<String> = streams.captions.iter().map(|c| c.url.clone()).collect();
        let req = LoadMediaRequest {
            video_url: streams.video_url.clone(),
            audio_url: streams.audio_url.clone(),
            subtitle_urls,
            start_seconds: start_seconds.max(0.0),
            title: video.title.clone(),
            hwdec,
            user_agent: streams.user_agent.clone(),
            referer: streams.referer.clone(),
        };

        self.player.load(req)?;
        self.current_video = Some(video);
        self.current_streams = Some(streams);
        self.skip_engine.clear();
        self.last_progress_save = Instant::now();
        self.last_saved_position = start_seconds.max(0.0);
        self.stream_refresh_attempted = false;
        self.end_notified = false;
        self.active_skip_prompt = None;
        self.last_skip_banner = None;
        Ok(())
    }

    /// Replace stream URLs (e.g., quality switch or expired-URL recovery) keeping current position.
    pub fn reload_stream(
        &mut self,
        streams: ResolvedStreams,
        resume_position: f64,
        hwdec: bool,
        is_recovery: bool,
    ) -> Result<(), PlayerError> {
        let title = self
            .current_video
            .as_ref()
            .map(|v| v.title.clone())
            .unwrap_or_default();
        let subtitle_urls: Vec<String> = streams.captions.iter().map(|c| c.url.clone()).collect();
        self.player.load(LoadMediaRequest {
            video_url: streams.video_url.clone(),
            audio_url: streams.audio_url.clone(),
            subtitle_urls,
            start_seconds: resume_position.max(0.0),
            title,
            hwdec,
            user_agent: streams.user_agent.clone(),
            referer: streams.referer.clone(),
        })?;
        self.current_streams = Some(streams);
        self.end_notified = false;
        if is_recovery {
            self.stream_refresh_attempted = true;
        } else {
            self.stream_refresh_attempted = false;
        }
        Ok(())
    }

    pub fn seek_absolute(&mut self, seconds: f64) -> Result<(), PlayerError> {
        let clamped = seconds.max(0.0);
        self.skip_engine.notify_manual_seek(clamped);
        self.player.seek_absolute(clamped)
    }

    pub fn seek_relative(&mut self, delta: f64) -> Result<(), PlayerError> {
        let snap = self.player.snapshot();
        let target = (snap.position_seconds + delta).max(0.0);
        self.skip_engine.notify_manual_seek(target);
        self.player.seek_relative(delta)
    }

    pub fn manual_skip_current(
        &mut self,
        prefs: &SponsorBlockPreferences,
    ) -> Result<Option<SkipSegment>, PlayerError> {
        let pos = self.player.snapshot().position_seconds;
        if let Some((seg, target)) = self.skip_engine.manual_skip_target(pos, prefs) {
            info!(
                category = seg.category.api_name(),
                from = pos,
                to = target,
                "Manual SponsorBlock skip"
            );
            self.player.seek_absolute(target)?;
            self.active_skip_prompt = None;
            self.last_skip_banner = Some((
                format!("Skipped {} ({:.0}s)", seg.category.label(), seg.duration()),
                Instant::now(),
            ));
            return Ok(Some(seg));
        }
        Ok(None)
    }

    pub fn skip_to_next_segment(
        &mut self,
        prefs: &SponsorBlockPreferences,
    ) -> Result<Option<SkipSegment>, PlayerError> {
        let pos = self.player.snapshot().position_seconds;
        if let Some(seg) = self.skip_engine.next_segment(pos, prefs).cloned() {
            self.player.seek_absolute(seg.end)?;
            self.last_skip_banner = Some((
                format!("Skipped {} ({:.0}s)", seg.category.label(), seg.duration()),
                Instant::now(),
            ));
            return Ok(Some(seg));
        }
        Ok(None)
    }

    /// Periodic tick driven by Iced subscription (~200ms). Never blocks on network or disk.
    pub fn tick(
        &mut self,
        sb_enabled: bool,
        sb_auto_skip: bool,
        sb_prefs: &SponsorBlockPreferences,
    ) -> Vec<ControllerTickAction> {
        let mut actions = Vec::new();
        let snap: PlayerSnapshot = self.player.snapshot();

        // Clear stale skip banner after 4s.
        if let Some((_, shown_at)) = &self.last_skip_banner {
            if shown_at.elapsed() > Duration::from_secs(4) {
                self.last_skip_banner = None;
            }
        }

        let Some(video_id) = self.current_video.as_ref().map(|v| v.id.clone()) else {
            return actions;
        };

        // 1. Check expired URL / stream failure recovery once per video.
        if snap.status == crate::player::PlaybackStatus::Error && !self.stream_refresh_attempted {
            if let Some(ref err) = snap.last_error {
                if crate::youtube::streams::looks_like_expired_url_error(err) {
                    self.stream_refresh_attempted = true;
                    info!(video_id, error = %err, "Triggering automatic expired stream refresh");
                    actions.push(ControllerTickAction::RefreshExpiredStream {
                        video_id: video_id.clone(),
                        resume_position: snap.position_seconds,
                    });
                    return actions;
                }
            }
        }

        // 2. Notify end of playback once.
        if snap.status == crate::player::PlaybackStatus::Ended && !self.end_notified {
            self.end_notified = true;
            actions.push(ControllerTickAction::PlaybackEnded {
                video_id: video_id.clone(),
            });
        }

        // 3. SponsorBlock segment evaluation during active playback.
        if snap.status == crate::player::PlaybackStatus::Playing {
            match self
                .skip_engine
                .evaluate(snap.position_seconds, sb_enabled, sb_auto_skip, sb_prefs)
            {
                SkipDecision::AutoSkip {
                    segment,
                    target_seconds,
                } => {
                    debug!(
                        video_id,
                        category = segment.category.api_name(),
                        from = snap.position_seconds,
                        to = target_seconds,
                        "Auto-skipping SponsorBlock segment"
                    );
                    let _ = self.player.seek_absolute(target_seconds);
                    self.active_skip_prompt = None;
                    self.last_skip_banner = Some((
                        format!(
                            "Auto-skipped {} ({:.0}s)",
                            segment.category.label(),
                            segment.duration()
                        ),
                        Instant::now(),
                    ));
                    actions.push(ControllerTickAction::AutoSkipped {
                        segment,
                        target_seconds,
                    });
                }
                SkipDecision::OfferManualSkip { segment } => {
                    self.active_skip_prompt = Some(segment.clone());
                    actions.push(ControllerTickAction::OfferManualSkip { segment });
                }
                SkipDecision::None => {
                    self.active_skip_prompt = None;
                }
            }
        } else if snap.status == crate::player::PlaybackStatus::Paused {
            // Keep manual skip button visible if paused inside a segment.
            match self
                .skip_engine
                .evaluate(snap.position_seconds, sb_enabled, false, sb_prefs)
            {
                SkipDecision::OfferManualSkip { segment } => {
                    self.active_skip_prompt = Some(segment);
                }
                _ => {
                    self.active_skip_prompt = None;
                }
            }
        }

        // 4. Periodically persist playback progress (every 5 seconds if moved > 2 seconds).
        if snap.position_seconds > 1.0
            && (snap.position_seconds - self.last_saved_position).abs() > 2.0
            && self.last_progress_save.elapsed() >= Duration::from_secs(5)
        {
            self.last_progress_save = Instant::now();
            self.last_saved_position = snap.position_seconds;
            actions.push(ControllerTickAction::SaveProgress {
                video_id,
                position_seconds: snap.position_seconds,
                duration_seconds: snap.duration_seconds,
            });
        }

        actions
    }

    pub fn flush_progress(&mut self) -> Option<(String, f64, f64)> {
        let video_id = self.current_video.as_ref()?.id.clone();
        let snap = self.player.snapshot();
        if snap.position_seconds > 1.0 {
            self.last_saved_position = snap.position_seconds;
            self.last_progress_save = Instant::now();
            Some((video_id, snap.position_seconds, snap.duration_seconds))
        } else {
            None
        }
    }
}
