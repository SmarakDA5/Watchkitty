pub mod schema;

use crate::config::{EASYLIST_URL, EASYPRIVACY_URL};
use crate::models::{
    DownloadEntry, DownloadMode, FilterListEntry, GestureConfig, PlaybackProgress, QualityPreset,
    SavedVideo, SubscriptionEntry, ThemeMode, UserPreferences, VideoSummary, WatchHistoryEntry,
};
use crate::sponsorblock::{CategoryPreference, SponsorBlockPreferences, SponsorCategory};
use chrono::Utc;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use std::str::FromStr;
use thiserror::Error;
use tracing::info;

#[derive(Debug, Error)]
pub enum DatabaseError {
    #[error("SQLite error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("Data serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    pub async fn connect(database_url: &str) -> Result<Self, DatabaseError> {
        let opts = SqliteConnectOptions::from_str(database_url)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true);

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await?;

        let db = Self { pool };
        db.init().await?;
        info!(database_url, "SQLite database initialized");
        Ok(db)
    }

    pub async fn connect_in_memory() -> Result<Self, DatabaseError> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?;
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await?;
        let db = Self { pool };
        db.init().await?;
        Ok(db)
    }

    async fn init(&self) -> Result<(), DatabaseError> {
        for stmt in schema::INIT_SCHEMA.split(';') {
            let trimmed = stmt.trim();
            if !trimmed.is_empty() {
                sqlx::query(trimmed).execute(&self.pool).await?;
            }
        }

        // Seed built-in filter list subscriptions (EasyList & EasyPrivacy & Custom User Rules) once.
        sqlx::query(
            "INSERT OR IGNORE INTO filter_lists (name, url, is_builtin, enabled, rules_text, rule_count)
             VALUES (?, ?, 1, 1, '', 0)",
        )
        .bind("EasyList")
        .bind(EASYLIST_URL)
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "INSERT OR IGNORE INTO filter_lists (name, url, is_builtin, enabled, rules_text, rule_count)
             VALUES (?, ?, 1, 1, '', 0)",
        )
        .bind("EasyPrivacy")
        .bind(EASYPRIVACY_URL)
        .execute(&self.pool)
        .await?;

        sqlx::query(
            "INSERT OR IGNORE INTO filter_lists (name, url, is_builtin, enabled, rules_text, rule_count)
             VALUES (?, NULL, 1, 1, ?, 0)",
        )
        .bind("User Custom Rules")
        .bind(
            "! Custom Adblock Plus / EasyList syntax rules\n\
             ! Example: ||doubleclick.net^\n\
             ! Example: ||googleadservices.com^\n",
        )
        .execute(&self.pool)
        .await?;

        // Seed SponsorBlock category defaults.
        for &cat in SponsorCategory::ALL {
            sqlx::query(
                "INSERT OR IGNORE INTO sponsorblock_categories (category, enabled, auto_skip)
                 VALUES (?, ?, ?)",
            )
            .bind(cat.api_name())
            .bind(i64::from(cat.default_enabled()))
            .bind(i64::from(cat.default_auto_skip()))
            .execute(&self.pool)
            .await?;
        }

        Ok(())
    }

    // --- Watch History ---

    pub async fn record_watch(
        &self,
        video: &VideoSummary,
        position_seconds: f64,
    ) -> Result<(), DatabaseError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO watch_history
                (video_id, title, channel_id, channel_name, thumbnail_url, duration_seconds, watched_at, position_seconds)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(video_id) DO UPDATE SET
                title = excluded.title,
                channel_id = COALESCE(excluded.channel_id, watch_history.channel_id),
                channel_name = excluded.channel_name,
                thumbnail_url = COALESCE(excluded.thumbnail_url, watch_history.thumbnail_url),
                duration_seconds = COALESCE(excluded.duration_seconds, watch_history.duration_seconds),
                watched_at = excluded.watched_at,
                position_seconds = excluded.position_seconds",
        )
        .bind(&video.id)
        .bind(&video.title)
        .bind(&video.channel_id)
        .bind(&video.channel_name)
        .bind(&video.thumbnail_url)
        .bind(video.duration_seconds.map(|d| d as i64))
        .bind(&now)
        .bind(position_seconds.max(0.0))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_history(&self, limit: i64) -> Result<Vec<WatchHistoryEntry>, DatabaseError> {
        let rows = sqlx::query(
            "SELECT video_id, title, channel_id, channel_name, thumbnail_url, duration_seconds, watched_at, position_seconds
             FROM watch_history
             ORDER BY watched_at DESC
             LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| WatchHistoryEntry {
                video_id: r.get("video_id"),
                title: r.get("title"),
                channel_id: r.get("channel_id"),
                channel_name: r.get("channel_name"),
                thumbnail_url: r.get("thumbnail_url"),
                duration_seconds: r.get::<Option<i64>, _>("duration_seconds").map(|d| d as u64),
                watched_at: r.get("watched_at"),
                position_seconds: r.get("position_seconds"),
            })
            .collect())
    }

    pub async fn remove_history_item(&self, video_id: &str) -> Result<(), DatabaseError> {
        sqlx::query("DELETE FROM watch_history WHERE video_id = ?")
            .bind(video_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn clear_history(&self) -> Result<(), DatabaseError> {
        sqlx::query("DELETE FROM watch_history")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // --- Saved Videos ---

    pub async fn save_video(&self, video: &VideoSummary) -> Result<(), DatabaseError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO saved_videos
                (video_id, title, channel_id, channel_name, thumbnail_url, duration_seconds, saved_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(video_id) DO UPDATE SET
                title = excluded.title,
                channel_id = COALESCE(excluded.channel_id, saved_videos.channel_id),
                channel_name = excluded.channel_name,
                thumbnail_url = COALESCE(excluded.thumbnail_url, saved_videos.thumbnail_url),
                duration_seconds = COALESCE(excluded.duration_seconds, saved_videos.duration_seconds)",
        )
        .bind(&video.id)
        .bind(&video.title)
        .bind(&video.channel_id)
        .bind(&video.channel_name)
        .bind(&video.thumbnail_url)
        .bind(video.duration_seconds.map(|d| d as i64))
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn unsave_video(&self, video_id: &str) -> Result<(), DatabaseError> {
        sqlx::query("DELETE FROM saved_videos WHERE video_id = ?")
            .bind(video_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_saved_videos(&self) -> Result<Vec<SavedVideo>, DatabaseError> {
        let rows = sqlx::query(
            "SELECT video_id, title, channel_id, channel_name, thumbnail_url, duration_seconds, saved_at
             FROM saved_videos
             ORDER BY saved_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| SavedVideo {
                video_id: r.get("video_id"),
                title: r.get("title"),
                channel_id: r.get("channel_id"),
                channel_name: r.get("channel_name"),
                thumbnail_url: r.get("thumbnail_url"),
                duration_seconds: r.get::<Option<i64>, _>("duration_seconds").map(|d| d as u64),
                saved_at: r.get("saved_at"),
            })
            .collect())
    }

    // --- Subscriptions ---

    pub async fn add_subscription(&self, sub: &SubscriptionEntry) -> Result<(), DatabaseError> {
        let now = if sub.subscribed_at.is_empty() {
            Utc::now().to_rfc3339()
        } else {
            sub.subscribed_at.clone()
        };
        sqlx::query(
            "INSERT INTO subscriptions
                (channel_id, channel_name, handle, avatar_url, subscriber_count_text, subscribed_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT(channel_id) DO UPDATE SET
                channel_name = excluded.channel_name,
                handle = COALESCE(excluded.handle, subscriptions.handle),
                avatar_url = COALESCE(excluded.avatar_url, subscriptions.avatar_url),
                subscriber_count_text = COALESCE(excluded.subscriber_count_text, subscriptions.subscriber_count_text)",
        )
        .bind(&sub.channel_id)
        .bind(&sub.channel_name)
        .bind(&sub.handle)
        .bind(&sub.avatar_url)
        .bind(&sub.subscriber_count_text)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn remove_subscription(&self, channel_id: &str) -> Result<(), DatabaseError> {
        sqlx::query("DELETE FROM subscriptions WHERE channel_id = ?")
            .bind(channel_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_subscriptions(&self) -> Result<Vec<SubscriptionEntry>, DatabaseError> {
        let rows = sqlx::query(
            "SELECT channel_id, channel_name, handle, avatar_url, subscriber_count_text, subscribed_at
             FROM subscriptions
             ORDER BY channel_name COLLATE NOCASE",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| SubscriptionEntry {
                channel_id: r.get("channel_id"),
                channel_name: r.get("channel_name"),
                handle: r.get("handle"),
                avatar_url: r.get("avatar_url"),
                subscriber_count_text: r.get("subscriber_count_text"),
                subscribed_at: r.get("subscribed_at"),
            })
            .collect())
    }

    // --- Playback Progress ---

    pub async fn save_progress(
        &self,
        video_id: &str,
        position_seconds: f64,
        duration_seconds: Option<f64>,
    ) -> Result<(), DatabaseError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO playback_progress (video_id, position_seconds, duration_seconds, updated_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(video_id) DO UPDATE SET
                position_seconds = excluded.position_seconds,
                duration_seconds = COALESCE(excluded.duration_seconds, playback_progress.duration_seconds),
                updated_at = excluded.updated_at",
        )
        .bind(video_id)
        .bind(position_seconds.max(0.0))
        .bind(duration_seconds)
        .bind(&now)
        .execute(&self.pool)
        .await?;

        sqlx::query("UPDATE watch_history SET position_seconds = ? WHERE video_id = ?")
            .bind(position_seconds.max(0.0))
            .bind(video_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_progress(
        &self,
        video_id: &str,
    ) -> Result<Option<PlaybackProgress>, DatabaseError> {
        let row = sqlx::query(
            "SELECT video_id, position_seconds, duration_seconds, updated_at
             FROM playback_progress
             WHERE video_id = ?",
        )
        .bind(video_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| PlaybackProgress {
            video_id: r.get("video_id"),
            position_seconds: r.get("position_seconds"),
            duration_seconds: r.get("duration_seconds"),
            updated_at: r.get("updated_at"),
        }))
    }

    // --- User Preferences ---

    pub async fn load_preferences(&self) -> Result<UserPreferences, DatabaseError> {
        let rows = sqlx::query("SELECT key, value FROM user_preferences")
            .fetch_all(&self.pool)
            .await?;
        let mut prefs = UserPreferences::default();
        let mut had_user_id = false;
        for row in rows {
            let key: String = row.get("key");
            let val: String = row.get("value");
            match key.as_str() {
                "theme" => prefs.theme = ThemeMode::parse(&val),
                "default_quality" => prefs.default_quality = QualityPreset::parse(&val),
                "hardware_decoding" => prefs.hardware_decoding = val == "true",
                "default_volume" => {
                    if let Ok(v) = val.parse::<f64>() {
                        prefs.default_volume = v.clamp(0.0, 130.0);
                    }
                }
                "default_speed" => {
                    if let Ok(v) = val.parse::<f64>() {
                        prefs.default_speed = v.clamp(0.25, 4.0);
                    }
                }
                "autoplay_next" => prefs.autoplay_next = val == "true",
                "resume_playback" => prefs.resume_playback = val == "true",
                "background_play" => prefs.background_play = val == "true",
                "audio_only_mode" => prefs.audio_only_mode = val == "true",
                "gesture_config" => {
                    if let Ok(gc) = serde_json::from_str::<GestureConfig>(&val) {
                        prefs.gesture_config = gc;
                    }
                }
                "sponsorblock_enabled" => prefs.sponsorblock_enabled = val == "true",
                "sponsorblock_auto_skip" => prefs.sponsorblock_auto_skip = val == "true",
                "sponsorblock_api_url" => {
                    if !val.trim().is_empty() {
                        prefs.sponsorblock_api_url = val;
                    }
                }
                "sponsorblock_user_id" => {
                    if val.len() >= 16 {
                        prefs.sponsorblock_user_id = val;
                        had_user_id = true;
                    }
                }
                "adblock_enabled" => prefs.adblock_enabled = val == "true",
                "show_related_videos" => prefs.show_related_videos = val == "true",
                "stt_endpoint_url" => prefs.stt_endpoint_url = val,
                "stt_api_key" => prefs.stt_api_key = val,
                "stt_model" => {
                    if !val.trim().is_empty() {
                        prefs.stt_model = val;
                    }
                }
                "stt_language" => prefs.stt_language = val,
                _ => {}
            }
        }
        if !had_user_id {
            self.set_pref("sponsorblock_user_id", &prefs.sponsorblock_user_id)
                .await?;
        }
        Ok(prefs)
    }

    pub async fn save_preferences(&self, prefs: &UserPreferences) -> Result<(), DatabaseError> {
        let gesture_json = serde_json::to_string(&prefs.gesture_config)?;
        let pairs = [
            ("theme", prefs.theme.as_str().to_string()),
            ("default_quality", prefs.default_quality.as_str().to_string()),
            ("hardware_decoding", prefs.hardware_decoding.to_string()),
            ("default_volume", format!("{:.1}", prefs.default_volume)),
            ("default_speed", format!("{:.2}", prefs.default_speed)),
            ("autoplay_next", prefs.autoplay_next.to_string()),
            ("resume_playback", prefs.resume_playback.to_string()),
            ("background_play", prefs.background_play.to_string()),
            ("audio_only_mode", prefs.audio_only_mode.to_string()),
            ("gesture_config", gesture_json),
            ("sponsorblock_enabled", prefs.sponsorblock_enabled.to_string()),
            ("sponsorblock_auto_skip", prefs.sponsorblock_auto_skip.to_string()),
            ("sponsorblock_api_url", prefs.sponsorblock_api_url.clone()),
            ("sponsorblock_user_id", prefs.sponsorblock_user_id.clone()),
            ("adblock_enabled", prefs.adblock_enabled.to_string()),
            ("show_related_videos", prefs.show_related_videos.to_string()),
            ("stt_endpoint_url", prefs.stt_endpoint_url.clone()),
            ("stt_api_key", prefs.stt_api_key.clone()),
            ("stt_model", prefs.stt_model.clone()),
            ("stt_language", prefs.stt_language.clone()),
        ];
        for (k, v) in pairs {
            self.set_pref(k, &v).await?;
        }
        Ok(())
    }

    async fn set_pref(&self, key: &str, value: &str) -> Result<(), DatabaseError> {
        sqlx::query(
            "INSERT INTO user_preferences (key, value) VALUES (?, ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // --- SponsorBlock Category Preferences ---

    pub async fn load_sponsorblock_prefs(&self) -> Result<SponsorBlockPreferences, DatabaseError> {
        let rows = sqlx::query("SELECT category, enabled, auto_skip FROM sponsorblock_categories")
            .fetch_all(&self.pool)
            .await?;
        let mut prefs = SponsorBlockPreferences::default();
        for row in rows {
            let name: String = row.get("category");
            let enabled: i64 = row.get("enabled");
            let auto_skip: i64 = row.get("auto_skip");
            if let Some(cat) = SponsorCategory::from_api_name(&name) {
                prefs.categories.insert(
                    cat,
                    CategoryPreference {
                        enabled: enabled != 0,
                        auto_skip: auto_skip != 0,
                    },
                );
            }
        }
        Ok(prefs)
    }

    pub async fn save_sponsorblock_category(
        &self,
        category: SponsorCategory,
        pref: CategoryPreference,
    ) -> Result<(), DatabaseError> {
        sqlx::query(
            "INSERT INTO sponsorblock_categories (category, enabled, auto_skip)
             VALUES (?, ?, ?)
             ON CONFLICT(category) DO UPDATE SET
                enabled = excluded.enabled,
                auto_skip = excluded.auto_skip",
        )
        .bind(category.api_name())
        .bind(i64::from(pref.enabled))
        .bind(i64::from(pref.auto_skip))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // --- Filter Lists ---

    pub async fn list_filter_lists(&self) -> Result<Vec<FilterListEntry>, DatabaseError> {
        let rows = sqlx::query(
            "SELECT id, name, url, is_builtin, enabled, rules_text, last_updated, rule_count
             FROM filter_lists
             ORDER BY is_builtin DESC, id ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| FilterListEntry {
                id: r.get("id"),
                name: r.get("name"),
                url: r.get("url"),
                is_builtin: r.get::<i64, _>("is_builtin") != 0,
                enabled: r.get::<i64, _>("enabled") != 0,
                rules_text: r.get("rules_text"),
                last_updated: r.get("last_updated"),
                rule_count: r.get("rule_count"),
            })
            .collect())
    }

    pub async fn add_filter_list(
        &self,
        name: &str,
        url: Option<&str>,
        rules_text: &str,
        enabled: bool,
    ) -> Result<i64, DatabaseError> {
        let count = count_effective_rules(rules_text);
        let now = if rules_text.trim().is_empty() {
            None
        } else {
            Some(Utc::now().to_rfc3339())
        };
        let res = sqlx::query(
            "INSERT INTO filter_lists (name, url, is_builtin, enabled, rules_text, last_updated, rule_count)
             VALUES (?, ?, 0, ?, ?, ?, ?)",
        )
        .bind(name.trim())
        .bind(url.map(str::trim).filter(|s| !s.is_empty()))
        .bind(i64::from(enabled))
        .bind(rules_text)
        .bind(now)
        .bind(count as i64)
        .execute(&self.pool)
        .await?;
        Ok(res.last_insert_rowid())
    }

    pub async fn set_filter_list_enabled(
        &self,
        id: i64,
        enabled: bool,
    ) -> Result<(), DatabaseError> {
        sqlx::query("UPDATE filter_lists SET enabled = ? WHERE id = ?")
            .bind(i64::from(enabled))
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_filter_list_rules(
        &self,
        id: i64,
        rules_text: &str,
    ) -> Result<(), DatabaseError> {
        let count = count_effective_rules(rules_text);
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "UPDATE filter_lists SET rules_text = ?, last_updated = ?, rule_count = ? WHERE id = ?",
        )
        .bind(rules_text)
        .bind(&now)
        .bind(count as i64)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_filter_list(&self, id: i64) -> Result<(), DatabaseError> {
        sqlx::query("DELETE FROM filter_lists WHERE id = ? AND is_builtin = 0")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // --- Downloads ---

    #[allow(clippy::too_many_arguments)]
    pub async fn create_download_record(
        &self,
        video_id: &str,
        title: &str,
        channel_name: &str,
        mode: DownloadMode,
        file_path: &str,
        secondary_path: Option<&str>,
        total_bytes: Option<u64>,
        status: &str,
    ) -> Result<i64, DatabaseError> {
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query(
            "INSERT INTO downloads
                (video_id, title, channel_name, mode, file_path, secondary_path, bytes_downloaded, total_bytes, status, error_message, created_at)
             VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?, NULL, ?)",
        )
        .bind(video_id)
        .bind(title)
        .bind(channel_name)
        .bind(mode.as_str())
        .bind(file_path)
        .bind(secondary_path)
        .bind(total_bytes.map(|b| b as i64))
        .bind(status)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(res.last_insert_rowid())
    }

    pub async fn update_download_status(
        &self,
        id: i64,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
        status: &str,
        error_message: Option<&str>,
        file_path: Option<&str>,
        secondary_path: Option<&str>,
    ) -> Result<(), DatabaseError> {
        sqlx::query(
            "UPDATE downloads SET
                bytes_downloaded = ?,
                total_bytes = COALESCE(?, total_bytes),
                status = ?,
                error_message = ?,
                file_path = COALESCE(?, file_path),
                secondary_path = ?
             WHERE id = ?",
        )
        .bind(bytes_downloaded as i64)
        .bind(total_bytes.map(|b| b as i64))
        .bind(status)
        .bind(error_message)
        .bind(file_path)
        .bind(secondary_path)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_downloads(&self) -> Result<Vec<DownloadEntry>, DatabaseError> {
        let rows = sqlx::query(
            "SELECT id, video_id, title, channel_name, mode, file_path, secondary_path,
                    bytes_downloaded, total_bytes, status, error_message, created_at
             FROM downloads
             ORDER BY id DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| DownloadEntry {
                id: r.get("id"),
                video_id: r.get("video_id"),
                title: r.get("title"),
                channel_name: r.get("channel_name"),
                mode: DownloadMode::parse(&r.get::<String, _>("mode")),
                file_path: r.get("file_path"),
                secondary_path: r.get("secondary_path"),
                bytes_downloaded: r.get::<i64, _>("bytes_downloaded").max(0) as u64,
                total_bytes: r.get::<Option<i64>, _>("total_bytes").map(|b| b.max(0) as u64),
                status: r.get("status"),
                error_message: r.get("error_message"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn delete_download(&self, id: i64) -> Result<(), DatabaseError> {
        sqlx::query("DELETE FROM downloads WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

pub fn count_effective_rules(rules_text: &str) -> usize {
    rules_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('!') && !line.starts_with('['))
        .count()
}
