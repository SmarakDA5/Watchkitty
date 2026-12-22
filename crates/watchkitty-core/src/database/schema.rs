/// SQLite schema definitions (executed idempotently at startup).
pub const INIT_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS watch_history (
    video_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    channel_id TEXT,
    channel_name TEXT NOT NULL,
    thumbnail_url TEXT,
    duration_seconds INTEGER,
    watched_at TEXT NOT NULL,
    position_seconds REAL NOT NULL DEFAULT 0.0
);

CREATE INDEX IF NOT EXISTS idx_watch_history_watched_at
    ON watch_history (watched_at DESC);

CREATE TABLE IF NOT EXISTS saved_videos (
    video_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    channel_id TEXT,
    channel_name TEXT NOT NULL,
    thumbnail_url TEXT,
    duration_seconds INTEGER,
    saved_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_saved_videos_saved_at
    ON saved_videos (saved_at DESC);

CREATE TABLE IF NOT EXISTS subscriptions (
    channel_id TEXT PRIMARY KEY,
    channel_name TEXT NOT NULL,
    handle TEXT,
    avatar_url TEXT,
    subscriber_count_text TEXT,
    subscribed_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_subscriptions_name
    ON subscriptions (channel_name COLLATE NOCASE);

CREATE TABLE IF NOT EXISTS playback_progress (
    video_id TEXT PRIMARY KEY,
    position_seconds REAL NOT NULL,
    duration_seconds REAL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS user_preferences (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sponsorblock_categories (
    category TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL,
    auto_skip INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS filter_lists (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    url TEXT,
    is_builtin INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    rules_text TEXT NOT NULL DEFAULT '',
    last_updated TEXT,
    rule_count INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS downloads (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    video_id TEXT NOT NULL,
    title TEXT NOT NULL,
    channel_name TEXT NOT NULL,
    mode TEXT NOT NULL,
    file_path TEXT NOT NULL,
    secondary_path TEXT,
    bytes_downloaded INTEGER NOT NULL DEFAULT 0,
    total_bytes INTEGER,
    status TEXT NOT NULL,
    error_message TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_downloads_created_at
    ON downloads (created_at DESC);
"#;
