use iced::Size;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;
use watchkitty::app::{StartupContext, WatchkittyApp};
use watchkitty::config::AppPaths;
use watchkitty::database::Database;
use watchkitty::player;

fn init_logging() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("watchkitty=info,watchkitty_core=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .try_init();
}

fn main() -> iced::Result {
    init_logging();

    let (maj, min) = player::mpv::LibMpvPlayer::client_api_version();
    info!(mpv_api = format!("{maj}.{min}"), "Starting Watchkitty");

    let paths = AppPaths::resolve();
    if let Err(e) = paths.ensure_dirs() {
        error!(error = %e, "Failed to create application data directories");
    }
    info!(
        data_dir = %paths.data_dir.display(),
        db_path = %paths.database_path.display(),
        downloads_dir = %paths.downloads_dir.display(),
        "Resolved application paths"
    );

    let startup_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");

    let startup = match startup_rt.block_on(async {
        let db = Database::connect(&paths.database_url()).await?;
        let prefs = db.load_preferences().await?;
        let sb_prefs = db.load_sponsorblock_prefs().await?;
        let history = db.list_history(100).await?;
        let saved = db.list_saved_videos().await?;
        let subscriptions = db.list_subscriptions().await?;
        let filter_lists = db.list_filter_lists().await?;
        let downloads = db.list_downloads().await?;
        Ok::<StartupContext, anyhow::Error>(StartupContext {
            db,
            paths,
            prefs,
            sb_prefs,
            history,
            saved,
            subscriptions,
            filter_lists,
            downloads,
        })
    }) {
        Ok(ctx) => ctx,
        Err(e) => {
            error!(error = %e, "Fatal startup error initializing local database");
            panic!("Failed to initialize Watchkitty database: {e}");
        }
    };
    let _rt_guard = startup_rt.enter();

    let startup_cell = std::sync::Mutex::new(Some(startup));

    let icon = image::load_from_memory(include_bytes!("../assets/watchkitty-icon.png"))
        .ok()
        .and_then(|img| {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            iced::window::icon::from_rgba(rgba.into_raw(), w, h).ok()
        });

    let res = iced::application(
        move || {
            let ctx = startup_cell
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .expect("boot called once");
            WatchkittyApp::boot(ctx)
        },
        WatchkittyApp::update,
        WatchkittyApp::view,
    )
    .title(WatchkittyApp::title)
    .theme(WatchkittyApp::theme)
    .subscription(WatchkittyApp::subscription)
    .window(iced::window::Settings {
        size: Size::new(1360.0, 820.0),
        min_size: Some(Size::new(960.0, 600.0)),
        position: iced::window::Position::Centered,
        icon,
        ..Default::default()
    })
    .run();

    drop(_rt_guard);
    res
}
