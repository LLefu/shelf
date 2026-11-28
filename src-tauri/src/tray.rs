//! System tray icon. Closing the window hides Shelf to the tray (unless turned off in Settings),
//! so playtime tracking keeps running; "Quit Shelf" in the tray menu really exits.
//!
//! The tray menu works like Steam's: your recent games (click to play), Quit for a running game,
//! then Home / Library / Settings, which open Shelf on that page.

use crate::{launcher, library, AppState};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

const TRAY_ID: &str = "main";
/// How many recent games the tray menu lists.
const RECENT_GAMES: usize = 5;

pub const CLOSE_TO_TRAY_SETTING: &str = "closeToTray";

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon(app, false))
        .tooltip("Shelf")
        .menu(&build_menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    tray.build(app)?;
    Ok(())
}

/// The menu for the library as it is now: recent installed games, Quit for running games, pages.
fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let state = app.state::<AppState>();
    let running: Vec<i64> = state.running().keys().copied().collect();
    let (recent, playing) = {
        let conn = state.conn();
        let games = library::list_games(&conn, &state.covers_dir).unwrap_or_default();
        let mut recent: Vec<(i64, String, i64)> = games
            .iter()
            .filter(|g| g.installed && !running.contains(&g.id))
            .filter_map(|g| g.last_played.map(|t| (g.id, g.title.clone(), t)))
            .collect();
        recent.sort_by(|a, b| b.2.cmp(&a.2));
        recent.truncate(RECENT_GAMES);
        let playing: Vec<(i64, String)> =
            games.iter().filter(|g| running.contains(&g.id)).map(|g| (g.id, g.title.clone())).collect();
        (recent, playing)
    };

    let menu = Menu::new(app)?;
    if !recent.is_empty() {
        menu.append(&MenuItem::with_id(app, "header:recent", "Recent games", false, None::<&str>)?)?;
        for (id, title, _) in &recent {
            menu.append(&MenuItem::with_id(app, format!("play:{id}"), label(title), true, None::<&str>)?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    if !playing.is_empty() {
        for (id, title) in &playing {
            menu.append(&MenuItem::with_id(app, format!("quitgame:{id}"), format!("Quit {}", label(title)), true, None::<&str>)?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    menu.append(&MenuItem::with_id(app, "nav:home", "Home", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "nav:library", "Library", true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "nav:settings", "Settings", true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit Shelf", true, None::<&str>)?)?;
    Ok(menu)
}

/// A game title as a menu label: "&" would mark a keyboard shortcut on Windows, and very long
/// titles are shortened.
fn label(title: &str) -> String {
    let short: String = if title.chars().count() > 42 { format!("{}…", title.chars().take(41).collect::<String>()) } else { title.to_string() };
    short.replace('&', "&&")
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        "quit" => app.exit(0),
        "nav:home" | "nav:library" | "nav:settings" => {
            show_main(app);
            let _ = app.emit("navigate", id.trim_start_matches("nav:"));
        }
        _ => {
            if let Some(game_id) = id.strip_prefix("play:").and_then(|n| n.parse::<i64>().ok()) {
                if let Err(e) = launcher::launch(app, game_id, None) {
                    show_main(app);
                    let _ = app.emit("shelf-error", e.to_string());
                }
            } else if let Some(game_id) = id.strip_prefix("quitgame:").and_then(|n| n.parse::<i64>().ok()) {
                if let Err(e) = launcher::quit(app, game_id, false) {
                    show_main(app);
                    let _ = app.emit("shelf-error", e.to_string());
                }
            }
        }
    }
}

/// Rebuilds the tray menu (recent games and running games change while Shelf runs).
pub fn refresh_menu(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    if let Ok(menu) = build_menu(app) {
        let _ = tray.set_menu(Some(menu));
    }
}

/// The mascot for the tray: asleep when idle, awake while a game is playing. The 64 px version
/// for scaled displays (the tray icon is 16 px times the display scale).
fn icon(app: &AppHandle, playing: bool) -> Image<'static> {
    let hidpi = app.get_webview_window("main").and_then(|w| w.scale_factor().ok()).is_some_and(|s| s > 1.0);
    let bytes: &'static [u8] = match (playing, hidpi) {
        (false, false) => include_bytes!("../icons/tray-idle.png"),
        (false, true) => include_bytes!("../icons/tray-idle@2x.png"),
        (true, false) => include_bytes!("../icons/tray-playing.png"),
        (true, true) => include_bytes!("../icons/tray-playing@2x.png"),
    };
    Image::from_bytes(bytes).expect("bundled tray icon")
}

/// Updates the tray for the games playing right now: the cat wakes up, the tooltip says what's
/// being played, and the menu gets Quit for them (and an up-to-date recent list).
pub fn update(app: &AppHandle, playing: &[String]) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let _ = tray.set_icon(Some(icon(app, !playing.is_empty())));
    let tooltip = if playing.is_empty() { "Shelf".to_string() } else { format!("Shelf · Playing {}", playing.join(", ")) };
    let _ = tray.set_tooltip(Some(tooltip));
    refresh_menu(app);
}

/// Brings the main window back (from the tray, minimized, or behind other windows).
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Window close handler: hide the main window to the tray instead of quitting, if enabled.
pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        if window.label() == "main" && close_to_tray(window.app_handle()) {
            api.prevent_close();
            let _ = window.hide();
        }
    }
}

fn close_to_tray(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    // On by default.
    library::get_setting(&state.conn(), CLOSE_TO_TRAY_SETTING).ok().flatten().is_none_or(|v| v != "false")
}
