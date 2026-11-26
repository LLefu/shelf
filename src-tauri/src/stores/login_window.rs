//! Shared helper for stores whose sign-in only works on their own web page (Epic, GOG, EA,
//! Ubisoft, Battle.net): open that page in a small Shelf window, watch where it navigates, and hand
//! back the URL of the final redirect (and, if asked, the login session's cookies). The page never
//! gets access to Shelf.

use crate::error::{Error, Result};
use std::sync::mpsc;
use std::time::Duration;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

/// What to do when the login flow reaches the redirect URL.
pub enum OnRedirect {
    /// Stop there (the code is in the URL itself).
    Block,
    /// Let it load (the code is in the page body, or the session lives in cookies), then read the
    /// window's cookies.
    Load,
}

/// Optional extras for a sign-in window.
#[derive(Default)]
pub struct Extras {
    /// For sessions that only exist inside the page (local storage): when the page tries to go to
    /// a URL matching `.0`, that navigation is stopped and the script `.1` runs on the page that's
    /// still showing. The script then navigates to a URL the redirect check recognizes, carrying
    /// what it found.
    pub intercept: Option<(Box<dyn Fn(&Url) -> bool + Send>, String)>,
    /// More URLs whose cookies to collect with [`OnRedirect::Load`], besides the redirect's own.
    pub cookie_urls: Vec<String>,
}

pub struct Redirect {
    pub url: Url,
    /// Cookies of the login session, as a `Cookie` header value for the redirect's host.
    pub cookie_header: String,
    /// (url, `Cookie` header value) for each of [`Extras::cookie_urls`].
    pub cookies: Vec<(String, String)>,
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
    sign_in_with(app, label, title, start, is_redirect, on_redirect, Extras::default()).await
}

pub async fn sign_in_with(
    app: &AppHandle,
    label: &str,
    title: &str,
    start: &str,
    is_redirect: impl Fn(&Url) -> bool + Send + 'static,
    on_redirect: OnRedirect,
    extras: Extras,
) -> Result<Redirect> {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.set_focus();
        return Err("That sign-in window is already open".into());
    }
    let (tx, rx) = mpsc::channel::<Url>();
    let block = matches!(on_redirect, OnRedirect::Block);
    let (intercept_tx, intercept_rx) = mpsc::channel::<()>();
    let (intercept_match, intercept_script) = match extras.intercept {
        Some((m, s)) => (Some(m), Some(s)),
        None => (None, None),
    };
    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::External(start.parse().map_err(|_| Error("Bad login URL".into()))?))
        .title(title)
        .inner_size(520.0, 760.0)
        .center()
        .on_navigation(move |url| {
            if intercept_match.as_ref().is_some_and(|m| m(url)) {
                let _ = intercept_tx.send(());
                return false;
            }
            if is_redirect(url) {
                let _ = tx.send(url.clone());
                return !block;
            }
            true
        })
        // "Sign in with Google/Apple/Steam…" buttons open the provider in a popup that reports back
        // to the login page; let those open as ordinary popups of this window.
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Allow)
        .build()?;

    for _ in 0..1200 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if intercept_rx.try_recv().is_ok() {
            if let Some(script) = &intercept_script {
                let _ = window.eval(script);
            }
        }
        if let Ok(url) = rx.try_recv() {
            let (cookie_header, cookies) = match on_redirect {
                OnRedirect::Block => (String::new(), Vec::new()),
                OnRedirect::Load => {
                    // Give the redirect page a moment to load, then read the session cookies.
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    let own = cookies_for(&window, url.clone()).await;
                    let mut cookies = Vec::new();
                    for u in &extras.cookie_urls {
                        if let Ok(parsed) = u.parse::<Url>() {
                            cookies.push((u.clone(), cookies_for(&window, parsed).await));
                        }
                    }
                    (own, cookies)
                }
            };
            let _ = window.destroy();
            return Ok(Redirect { url, cookie_header, cookies });
        }
        if app.get_webview_window(label).is_none() {
            return Err("Sign-in cancelled".into());
        }
    }
    let _ = window.destroy();
    Err("Sign-in timed out".into())
}

/// The window's cookies for `url` as a `Cookie` header value (read off the async runtime:
/// WebView2 cookie access must not block it).
async fn cookies_for(window: &tauri::WebviewWindow, url: Url) -> String {
    let w = window.clone();
    tauri::async_runtime::spawn_blocking(move || w.cookies_for_url(url))
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default()
        .iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ")
}
