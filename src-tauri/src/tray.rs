//! System tray icon. Closing the window hides Shelf to the tray (unless turned off in Settings),
//! so playtime tracking keeps running; "Quit Shelf" in the tray menu really exits.
//!
//! Right-clicking the icon opens Shelf's own tray menu: a small borderless window in Shelf's
//! style (recent games to play, the running game with Quit, Home / Library / Settings), placed
//! above the taskbar and hidden again as soon as it loses focus. Native menus can't be styled.

use crate::{library, AppState};
use std::sync::Mutex;
use tauri::image::Image;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const TRAY_ID: &str = "main";
/// The tray menu's window.
pub const MENU_WINDOW: &str = "tray-menu";
/// The tray menu's width in logical pixels.
const MENU_WIDTH: f64 = 300.0;

pub const CLOSE_TO_TRAY_SETTING: &str = "closeToTray";

/// Where the tray icon was right-clicked (physical pixels), to place the menu there.
static LAST_CLICK: Mutex<Option<(f64, f64)>> = Mutex::new(None);

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, MENU_WINDOW, WebviewUrl::App("index.html#tray".into()))
        .title("Shelf")
        .inner_size(MENU_WIDTH, 360.0)
        .visible(false)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(true)
        .focused(false)
        .background_color(tauri::window::Color(0x15, 0x17, 0x1e, 0xff))
        .build()?;

    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon(app, false))
        .tooltip("Shelf")
        .on_tray_icon_event(|tray, event| {
            let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, position, .. } = event else { return };
            match button {
                MouseButton::Left => show_main(tray.app_handle()),
                MouseButton::Right => open_menu(tray.app_handle(), position),
                _ => {}
            }
        });
    tray.build(app)?;
    Ok(())
}

/// Asks the menu window to load what's current; it measures itself and calls [`show_menu`].
fn open_menu(app: &AppHandle, at: PhysicalPosition<f64>) {
    *LAST_CLICK.lock().unwrap_or_else(|e| e.into_inner()) = Some((at.x, at.y));
    let _ = app.emit_to(MENU_WINDOW, "tray-menu-open", ());
}

/// Shows the menu window, `height` logical pixels tall, with its corner at the click and kept
/// inside the screen's work area (so it sits above the taskbar).
pub fn show_menu(app: &AppHandle, height: f64) -> tauri::Result<()> {
    let Some(w) = app.get_webview_window(MENU_WINDOW) else { return Ok(()) };
    let (x, y) = LAST_CLICK.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or((0.0, 0.0));
    let monitor = app.monitor_from_point(x, y)?.or(app.primary_monitor()?);
    let scale = monitor.as_ref().map(|m| m.scale_factor()).unwrap_or(1.0);
    let (width, height) = (MENU_WIDTH * scale, height * scale);
    let (mut left, mut top) = (x - width, y - height);
    if let Some(m) = &monitor {
        let area = m.work_area();
        let (ax, ay) = (area.position.x as f64, area.position.y as f64);
        let (aw, ah) = (area.size.width as f64, area.size.height as f64);
        left = left.clamp(ax + 8.0, (ax + aw - width - 8.0).max(ax));
        top = top.clamp(ay + 8.0, (ay + ah - height - 8.0).max(ay));
    }
    w.set_size(LogicalSize::new(MENU_WIDTH, height / scale))?;
    w.set_position(PhysicalPosition::new(left.round() as i32, top.round() as i32))?;
    w.show()?;
    w.set_focus()?;
    Ok(())
}

pub fn hide_menu(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MENU_WINDOW) {
        let _ = w.hide();
    }
}

/// Tells an open tray menu to reload (recent and running games change while Shelf runs).
pub fn refresh_menu(app: &AppHandle) {
    let _ = app.emit_to(MENU_WINDOW, "tray-refresh", ());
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
/// being played, and an open menu reloads.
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

/// Window events: closing the main window hides it to the tray (if enabled); the tray menu hides
/// as soon as you click anywhere else.
pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    match event {
        WindowEvent::CloseRequested { api, .. } if window.label() == "main" && close_to_tray(window.app_handle()) => {
            api.prevent_close();
            let _ = window.hide();
        }
        WindowEvent::CloseRequested { api, .. } if window.label() == MENU_WINDOW => {
            api.prevent_close();
            let _ = window.hide();
        }
        WindowEvent::Focused(false) if window.label() == MENU_WINDOW => {
            let _ = window.hide();
        }
        _ => {}
    }
}

fn close_to_tray(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    // On by default.
    library::get_setting(&state.conn(), CLOSE_TO_TRAY_SETTING).ok().flatten().is_none_or(|v| v != "false")
}
