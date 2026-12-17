mod commands;
mod db;
mod details;
mod dlc;
mod error;
mod friends;
mod launcher;
mod library;
mod models;
mod playtime;
mod secrets;
mod shortcut;
mod stores;
mod sync;
mod tray;
mod vdf;

use rusqlite::Connection;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tauri::Manager;

pub struct AppState {
    db: Mutex<Connection>,
    /// Cached cover images, inside the app data dir.
    covers_dir: PathBuf,
    /// Games currently running that Shelf is tracking: game id -> start time.
    running: Mutex<HashMap<i64, i64>>,
    /// Processes of each running game (pid, start time), published by the playtime watcher.
    game_processes: Mutex<HashMap<i64, Vec<(u32, u64)>>>,
    /// Stores whose sign-in failed during the last sync (store id -> Shelf's message).
    sign_in_problems: Mutex<HashMap<String, String>>,
    /// Shared HTTP client for store APIs and art downloads.
    http: reqwest::Client,
    /// Held while a library sync runs, so syncs never overlap.
    sync_lock: tokio::sync::Mutex<()>,
    /// True while the background art fetch is running.
    art_running: AtomicBool,
    /// Set when art is requested while a fetch is running; the fetch then runs once more.
    art_rerun: AtomicBool,
    /// True while achievement counts are being refreshed.
    achievements_running: AtomicBool,
    /// True while game details are being looked up in the background.
    details_running: AtomicBool,
    /// Hands processes Shelf launches to the playtime watcher.
    watch_tx: Mutex<std::sync::mpsc::Sender<(i64, i64, u32)>>,
}

impl AppState {
    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn running(&self) -> MutexGuard<'_, HashMap<i64, i64>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn game_processes(&self) -> MutexGuard<'_, HashMap<i64, Vec<(u32, u64)>>> {
        self.game_processes.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn sign_in_problems(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.sign_in_problems.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tells the playtime watcher about a process Shelf just started for a game.
    pub fn watch_root(&self, game_id: i64, source_id: i64, pid: u32) {
        let _ = self.watch_tx.lock().unwrap_or_else(|e| e.into_inner()).send((game_id, source_id, pid));
    }
}

/// Passed when Windows starts Shelf at login.
const AUTOSTART_FLAG: &str = "--autostart";
/// Set once Shelf has turned on "start with Windows" by itself, so turning it off sticks.
const AUTOSTART_DEFAULT_APPLIED: &str = "autostartDefaultApplied";

/// "Start with Windows" is on by default: the first time the installed app runs, it turns it on.
/// Dev builds never do, or Windows would start the dev build at login.
fn start_with_windows_by_default(app: &tauri::AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    use tauri_plugin_autostart::ManagerExt;
    let state = app.state::<AppState>();
    let conn = state.conn();
    if library::get_setting(&conn, AUTOSTART_DEFAULT_APPLIED).ok().flatten().is_some() {
        return;
    }
    if app.autolaunch().enable().is_ok() {
        let _ = library::set_setting(&conn, AUTOSTART_DEFAULT_APPLIED, "1");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch just brings the running Shelf to the front.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| tray::show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // In-app updates from GitHub Releases (signed; see SPEC.md "Releases"), and restarting into them.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        // Start with Windows. The flag tells a login start apart from opening Shelf yourself.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_FLAG]),
        ))
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let covers_dir = data_dir.join("covers");
            std::fs::create_dir_all(&covers_dir)?;
            let conn = db::open(&data_dir.join("shelf.db"))?;
            // The Steam Web API key option was removed; forget any key saved by older versions.
            let _ = secrets::delete("steam_api_key");
            let (watch_tx, watch_rx) = std::sync::mpsc::channel();
            app.manage(AppState {
                db: Mutex::new(conn),
                covers_dir,
                running: Mutex::new(HashMap::new()),
                game_processes: Mutex::new(HashMap::new()),
                sign_in_problems: Mutex::new(HashMap::new()),
                http: reqwest::Client::builder()
                    .user_agent(concat!("Shelf/", env!("CARGO_PKG_VERSION")))
                    .connect_timeout(Duration::from_secs(10))
                    .timeout(Duration::from_secs(30))
                    .build()?,
                sync_lock: tokio::sync::Mutex::new(()),
                art_running: AtomicBool::new(false),
                art_rerun: AtomicBool::new(false),
                achievements_running: AtomicBool::new(false),
                details_running: AtomicBool::new(false),
                watch_tx: Mutex::new(watch_tx),
            });
            playtime::spawn_service(app.handle().clone(), watch_rx);
            tray::setup(app.handle())?;
            start_with_windows_by_default(app.handle());
            // The window starts hidden: started at login, Shelf stays in the tray; otherwise it opens.
            if !std::env::args().any(|a| a == AUTOSTART_FLAG) {
                tray::show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(tray::on_window_event)
        .invoke_handler(tauri::generate_handler![
            commands::list_games,
            commands::sync_library,
            commands::add_manual_game,
            commands::update_manual_source,
            commands::update_game,
            commands::remove_game,
            commands::set_cover,
            commands::allow_image_preview,
            commands::resolve_shortcut,
            commands::launch_game,
            commands::open_game_location,
            commands::tray_menu_show,
            commands::tray_action,
            commands::open_in_store,
            commands::open_achievements,
            commands::game_details,
            commands::game_sessions,
            commands::game_friends,
            commands::game_dlc,
            commands::open_steam_store_page,
            commands::online_friends,
            commands::open_steam_profile,
            commands::activity,
            commands::install_game,
            commands::get_sgdb_settings,
            commands::sgdb_find_game,
            commands::sgdb_search,
            commands::sgdb_grids,
            commands::set_cover_from_url,
            commands::steam_login_qr,
            commands::steam_login_password,
            commands::steam_login_code,
            commands::steam_login_poll,
            commands::steam_sign_out,
            commands::quit_app,
            commands::get_store_accounts,
            commands::get_store_status,
            commands::store_sign_in,
            commands::store_sign_out,
            commands::get_steam_settings,
            commands::running_games,
            commands::quit_game,
            commands::list_collections,
            commands::create_collection,
            commands::rename_collection,
            commands::delete_collection,
            commands::set_game_collection,
            commands::get_settings,
            commands::set_setting,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Shelf");
}
