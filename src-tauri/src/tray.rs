//! System tray icon. Closing the window hides Shelf to the tray (unless turned off in Settings),
//! so playtime tracking keeps running; "Quit Shelf" in the tray menu really exits.

use crate::{library, AppState};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::image::Image;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};

const TRAY_ID: &str = "main";

pub const CLOSE_TO_TRAY_SETTING: &str = "closeToTray";

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Shelf", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Shelf", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &PredefinedMenuItem::separator(app)?, &quit])?;
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon(app, false))
        .tooltip("Shelf")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    tray.build(app)?;
    Ok(())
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

/// Updates the tray for the games playing right now: the cat wakes up, and the tooltip says what's
/// being played.
pub fn update(app: &AppHandle, playing: &[String]) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let _ = tray.set_icon(Some(icon(app, !playing.is_empty())));
    let tooltip = if playing.is_empty() { "Shelf".to_string() } else { format!("Shelf · Playing {}", playing.join(", ")) };
    let _ = tray.set_tooltip(Some(tooltip));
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
