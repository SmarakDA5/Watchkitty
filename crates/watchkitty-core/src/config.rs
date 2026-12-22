use std::env;
use std::path::PathBuf;

pub const APP_NAME: &str = "Watchkitty";
pub const APP_ID: &str = "watchkitty";
pub const DEFAULT_SPONSORBLOCK_API: &str = "https://sponsor.ajay.app";
pub const DEFAULT_USER_AGENT: &str = "Watchkitty/0.1.0 (Multiplatform Rust Client; +https://github.com/SmarakDA5/Watchkitty)";

pub const EASYLIST_URL: &str = "https://easylist-downloads.adblockplus.org/easylist.txt";
pub const EASYPRIVACY_URL: &str = "https://easylist-downloads.adblockplus.org/easyprivacy.txt";

/// Filesystem paths resolved without requiring an account or hardcoded user paths.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub filter_lists_dir: PathBuf,
    pub downloads_dir: PathBuf,
    pub database_path: PathBuf,
}

impl AppPaths {
    /// Construct paths from explicit host-supplied directories (e.g., Android `filesDir` / `cacheDir`).
    pub fn from_custom_dirs(data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        let downloads_dir = data_dir.join("downloads");
        Self::from_custom_dirs_with_downloads(data_dir, cache_dir, downloads_dir)
    }

    pub fn from_custom_dirs_with_downloads(
        data_dir: PathBuf,
        cache_dir: PathBuf,
        downloads_dir: PathBuf,
    ) -> Self {
        let filter_lists_dir = data_dir.join("filters");
        let database_path = data_dir.join("watchkitty.db");
        Self {
            data_dir,
            cache_dir,
            filter_lists_dir,
            downloads_dir,
            database_path,
        }
    }

    pub fn resolve() -> Self {
        if let Some(custom_data) = env::var_os("WATCHKITTY_DATA_DIR").map(PathBuf::from) {
            let custom_cache = env::var_os("WATCHKITTY_CACHE_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| custom_data.join("cache"));
            let custom_dl = env::var_os("WATCHKITTY_DOWNLOADS_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| custom_data.join("downloads"));
            return Self::from_custom_dirs_with_downloads(custom_data, custom_cache, custom_dl);
        }

        let base_data = if cfg!(target_os = "windows") {
            env::var_os("APPDATA")
                .map(PathBuf::from)
                .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Roaming")))
                .unwrap_or_else(|| PathBuf::from("."))
        } else if cfg!(target_os = "macos") {
            env::var_os("HOME")
                .map(|p| PathBuf::from(p).join("Library").join("Application Support"))
                .unwrap_or_else(|| PathBuf::from("."))
        } else {
            env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local").join("share")))
                .unwrap_or_else(|| PathBuf::from("."))
        };

        let base_cache = if cfg!(target_os = "windows") {
            env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Local")))
                .unwrap_or_else(|| base_data.clone())
        } else if cfg!(target_os = "macos") {
            env::var_os("HOME")
                .map(|p| PathBuf::from(p).join("Library").join("Caches"))
                .unwrap_or_else(|| base_data.clone())
        } else {
            env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))
                .unwrap_or_else(|| base_data.clone())
        };

        let base_downloads = env::var_os("USERPROFILE")
            .or_else(|| env::var_os("HOME"))
            .map(|p| PathBuf::from(p).join("Downloads").join(APP_NAME))
            .unwrap_or_else(|| base_data.join(APP_ID).join("downloads"));

        let data_dir = base_data.join(APP_ID);
        let cache_dir = base_cache.join(APP_ID);
        let filter_lists_dir = data_dir.join("filters");
        let database_path = data_dir.join("watchkitty.db");

        Self {
            data_dir,
            cache_dir,
            filter_lists_dir,
            downloads_dir: base_downloads,
            database_path,
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.filter_lists_dir)?;
        std::fs::create_dir_all(&self.downloads_dir)?;
        Ok(())
    }

    pub fn database_url(&self) -> String {
        let normalized = self.database_path.to_string_lossy().replace('\\', "/");
        format!("sqlite://{}?mode=rwc", normalized)
    }
}

/// Curated non-algorithmic discovery topics shown on the Home page when user clicks them.
pub const DISCOVERY_TOPICS: &[&str] = &[
    "Rust programming",
    "Linux desktop",
    "Open source software",
    "Computer science lectures",
    "Blender animation",
    "Hardware engineering",
    "Documentaries 4K",
    "Classical piano",
];
