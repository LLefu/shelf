//! Steam features that need a signed-in session instead of a Web API key: the family library
//! and playtime for games borrowed through Steam Families.
//!
//! The user signs in on Steam's own login page in a Shelf window; Shelf never sees the password.
//! Afterwards the session lives in the webview's cookie store, and Shelf derives a short-lived
//! web API token from it (refreshed silently by loading a Steam page when it expires).

use crate::error::{Error, Result};
use crate::secrets;
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const STORE: &str = "https://store.steampowered.com/";
const API: &str = "https://api.steampowered.com";
const LOGIN_WINDOW: &str = "steam-login";
const REFRESH_WINDOW: &str = "steam-refresh";

// ---------- tokens ----------

/// The `exp` claim of a JWT (unix seconds), without verifying it.
fn jwt_exp(token: &str) -> Option<i64> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()?.get("exp")?.as_i64()
}

fn is_fresh(token: &str) -> bool {
    jwt_exp(token).is_some_and(|exp| exp > crate::db::now() + 60)
}

/// The access token inside the `steamLoginSecure` cookie (`<steamid>||<jwt>`).
fn token_from_cookie(value: &str) -> Option<String> {
    let decoded = value.replace("%7C", "|").replace("%7c", "|");
    let token = decoded.split("||").nth(1)?.to_string();
    is_fresh(&token).then_some(token)
}

/// A fresh token from the webview's Steam session, if there is one.
fn token_from_window(window: &WebviewWindow) -> Option<String> {
    let url = tauri::Url::parse(STORE).ok()?;
    let cookies = window.cookies_for_url(url).ok()?;
    cookies.iter().find(|c| c.name() == "steamLoginSecure").and_then(|c| token_from_cookie(c.value()))
}

/// Returns a valid token: the stored one, or a silently refreshed one from the Steam session.
pub async fn access_token(app: &AppHandle) -> Result<Option<String>> {
    if let Some(t) = secrets::get(secrets::STEAM_WEB_TOKEN)? {
        if is_fresh(&t) {
            return Ok(Some(t));
        }
    } else {
        return Ok(None); // never signed in
    }
    // Expired: load a Steam page in a hidden window. Steam renews the session from its refresh cookie.
    let window = match app.get_webview_window(REFRESH_WINDOW) {
        Some(w) => w,
        None => WebviewWindowBuilder::new(app, REFRESH_WINDOW, WebviewUrl::External(STORE.parse().unwrap()))
            .visible(false)
            .build()?,
    };
    let mut token = None;
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(750)).await;
        let w = window.clone();
        if let Some(t) = tauri::async_runtime::spawn_blocking(move || token_from_window(&w)).await.ok().flatten() {
            token = Some(t);
            break;
        }
    }
    let _ = window.destroy();
    match token {
        Some(t) => {
            secrets::set(secrets::STEAM_WEB_TOKEN, &t)?;
            Ok(Some(t))
        }
        None => Err("Your Steam sign-in expired. Sign in again in Settings to keep your family library up to date.".into()),
    }
}

/// Opens Steam's login page and waits until the user has signed in (or closed the window).
pub async fn sign_in(app: &AppHandle) -> Result<()> {
    if let Some(w) = app.get_webview_window(LOGIN_WINDOW) {
        let _ = w.set_focus();
        return Err("The Steam sign-in window is already open".into());
    }
    let url = format!("{STORE}login/?redir=&redir_ssl=1");
    let window = WebviewWindowBuilder::new(app, LOGIN_WINDOW, WebviewUrl::External(url.parse().unwrap()))
        .title("Sign in to Steam")
        .inner_size(520.0, 760.0)
        .center()
        .build()?;
    // Up to 10 minutes to sign in (2FA included).
    for _ in 0..600 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let Some(w) = app.get_webview_window(LOGIN_WINDOW) else {
            return Err("Sign-in cancelled".into());
        };
        if let Some(token) = tauri::async_runtime::spawn_blocking(move || token_from_window(&w)).await.ok().flatten() {
            secrets::set(secrets::STEAM_WEB_TOKEN, &token)?;
            let _ = window.destroy();
            return Ok(());
        }
    }
    let _ = window.destroy();
    Err("Sign-in timed out".into())
}

/// Forgets the token and Steam's cookies in Shelf's webview.
pub async fn sign_out(app: &AppHandle) -> Result<()> {
    secrets::delete(secrets::STEAM_WEB_TOKEN)?;
    if let Some(main) = app.get_webview_window("main") {
        let _ = tauri::async_runtime::spawn_blocking(move || {
            // Clears all browsing data of the webview profile; Shelf itself keeps nothing in it.
            main.clear_all_browsing_data()
        })
        .await;
    }
    Ok(())
}

// ---------- family library ----------

#[derive(Deserialize)]
struct Envelope<T> {
    response: T,
}

#[derive(Deserialize)]
struct FamilyGroupForUser {
    family_groupid: Option<Value>,
    #[serde(default)]
    is_not_member_of_any_group: bool,
}

#[derive(Deserialize)]
struct SharedApps {
    #[serde(default)]
    apps: Vec<SharedApp>,
}

#[derive(Deserialize)]
struct SharedApp {
    appid: u32,
    #[serde(default)]
    owner_steamids: Vec<Value>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    exclude_reason: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct FamilyApp {
    pub appid: u32,
    pub name: String,
}

fn as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

async fn get<T: serde::de::DeserializeOwned>(client: &reqwest::Client, path: &str, query: &[(&str, &str)]) -> Result<T> {
    let resp = client.get(format!("{API}{path}")).query(query).send().await.map_err(|e| Error(e.to_string()))?;
    match resp.status().as_u16() {
        200 => {}
        401 | 403 => return Err("Steam rejected the sign-in token. Sign in to Steam again in Settings.".into()),
        code => return Err(format!("Steam API returned HTTP {code}").into()),
    }
    resp.json::<Envelope<T>>().await.map(|e| e.response).map_err(|e| Error(format!("Unexpected response from Steam: {e}")))
}

/// Games shared with you through Steam Families that you don't own yourself.
/// `Ok(None)` when you're not in a family.
pub async fn family_only_apps(client: &reqwest::Client, token: &str, steam_id: &str) -> Result<Option<Vec<FamilyApp>>> {
    let group: FamilyGroupForUser = get(
        client,
        "/IFamilyGroupsService/GetFamilyGroupForUser/v1/",
        &[("access_token", token), ("steamid", steam_id)],
    )
    .await?;
    let Some(group_id) = group.family_groupid.as_ref().and_then(as_string).filter(|g| g != "0") else {
        return Ok(None);
    };
    if group.is_not_member_of_any_group {
        return Ok(None);
    }
    let shared: SharedApps = get(
        client,
        "/IFamilyGroupsService/GetSharedLibraryApps/v1/",
        &[
            ("access_token", token),
            ("family_groupid", &group_id),
            ("steamid", steam_id),
            ("include_own", "false"),
            ("include_excluded", "false"),
            ("include_free", "false"),
            ("include_non_games", "false"),
            ("language", "english"),
        ],
    )
    .await?;
    Ok(Some(
        shared
            .apps
            .into_iter()
            .filter(|a| a.exclude_reason.unwrap_or(0) == 0)
            .filter(|a| !a.owner_steamids.iter().filter_map(as_string).any(|o| o == steam_id))
            .map(|a| FamilyApp { name: a.name.unwrap_or_else(|| format!("Steam app {}", a.appid)), appid: a.appid })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct LastPlayed {
    #[serde(default)]
    games: Vec<LastPlayedGame>,
}

#[derive(Deserialize)]
struct LastPlayedGame {
    appid: u32,
    #[serde(default)]
    last_playtime: i64,
    #[serde(default)]
    playtime_forever: i64,
}

/// Your playtime (minutes) and last played time for every app you've played, including borrowed ones.
pub async fn played_times(client: &reqwest::Client, token: &str) -> Result<Vec<(u32, i64, Option<i64>)>> {
    let r: LastPlayed =
        get(client, "/IPlayerService/ClientGetLastPlayedTimes/v1/", &[("access_token", token), ("min_last_played", "0")]).await?;
    Ok(r.games
        .into_iter()
        .map(|g| (g.appid, g.playtime_forever, (g.last_playtime > 0).then_some(g.last_playtime)))
        .collect())
}

/// App ids owned by the user (to tell family-only games apart).
pub fn owned_set(owned: &[crate::stores::steam::OwnedGame]) -> HashSet<u32> {
    owned.iter().map(|g| g.appid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(exp: i64) -> String {
        let enc = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
        format!("{}.{}.sig", enc(r#"{"alg":"EdDSA"}"#), enc(&format!(r#"{{"sub":"7656","exp":{exp}}}"#)))
    }

    #[test]
    fn reads_token_from_cookie() {
        let fresh = jwt(crate::db::now() + 3600);
        assert_eq!(token_from_cookie(&format!("76561198000000000%7C%7C{fresh}")), Some(fresh.clone()));
        assert_eq!(token_from_cookie(&format!("76561198000000000||{fresh}")), Some(fresh));
        assert_eq!(token_from_cookie(&format!("76561198000000000%7C%7C{}", jwt(1000))), None, "expired");
        assert_eq!(token_from_cookie("garbage"), None);
    }

    #[test]
    fn parses_family_responses() {
        let apps: Envelope<SharedApps> = serde_json::from_str(
            r#"{"response":{"apps":[
                {"appid":10,"owner_steamids":["76561198000000001"],"name":"Borrowed","exclude_reason":0},
                {"appid":20,"owner_steamids":["76561198000000001","76561198211588015"],"name":"Both own it"},
                {"appid":30,"owner_steamids":[76561198000000001],"name":"Excluded","exclude_reason":3}]}}"#,
        )
        .unwrap();
        let me = "76561198211588015";
        let family: Vec<u32> = apps
            .response
            .apps
            .into_iter()
            .filter(|a| a.exclude_reason.unwrap_or(0) == 0)
            .filter(|a| !a.owner_steamids.iter().filter_map(as_string).any(|o| o == me))
            .map(|a| a.appid)
            .collect();
        assert_eq!(family, vec![10]);

        let group: Envelope<FamilyGroupForUser> =
            serde_json::from_str(r#"{"response":{"family_groupid":"12345","is_not_member_of_any_group":false}}"#).unwrap();
        assert_eq!(group.response.family_groupid.as_ref().and_then(as_string).as_deref(), Some("12345"));
    }
}
