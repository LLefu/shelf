//! Shared helper for stores whose sign-in only works on their own web page (Epic, GOG):
//! open that page in a small Shelf window, watch where it navigates, and hand back the URL of the
//! final redirect (which carries the authorization code). The page never gets access to Shelf.

use crate::error::{Error, Result};
use std::sync::mpsc;
use std::time::Duration;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

/// What to do when the login flow reaches the redirect URL.
pub enum OnRedirect {
    /// Stop there (the code is in the URL itself).
    Block,
    /// Let it load (the code is in the page body; read it with the window's cookies afterwards).
    Load,
}

pub struct Redirect {
    pub url: Url,
    /// Cookies of the login session, as a `Cookie` header value for the redirect's host.
    pub cookie_header: String,
}

/// Opens `start` and waits (up to 10 minutes) until a navigation matches `is_redirect`.
pub async fn sign_in(
    app: &AppHandle,
    label: &str,
    title: &str,
    start: &str,
    is_redirect: impl Fn(&Url) -> bool + Send + 'static,
    on_redirect: OnRedirect,
) -> Result<Redirect> {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.set_focus();
        return Err("That sign-in window is already open".into());
    }
    let (tx, rx) = mpsc::channel::<Url>();
    let block = matches!(on_redirect, OnRedirect::Block);
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(start.parse().map_err(|_| Error("Bad login URL".into()))?))
        .title(title)
        .inner_size(520.0, 760.0)
        .center()
        .on_navigation(move |url| {
            if is_redirect(url) {
                let _ = tx.send(url.clone());
                return !block;
            }
            true
        })
        .build()?;

    for _ in 0..1200 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Ok(url) = rx.try_recv() {
            let cookie_header = match on_redirect {
                OnRedirect::Block => String::new(),
                OnRedirect::Load => {
                    // Give the redirect page a moment to load, then read the session cookies
                    // (off the async runtime: WebView2 cookie access must not block it).
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    let w = window.clone();
                    let u = url.clone();
                    tauri::async_runtime::spawn_blocking(move || w.cookies_for_url(u))
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or_default()
                        .iter()
                        .map(|c| format!("{}={}", c.name(), c.value()))
                        .collect::<Vec<_>>()
                        .join("; ")
                }
            };
            let _ = window.destroy();
            return Ok(Redirect { url, cookie_header });
        }
        if app.get_webview_window(label).is_none() {
            return Err("Sign-in cancelled".into());
        }
    }
    let _ = window.destroy();
    Err("Sign-in timed out".into())
}
