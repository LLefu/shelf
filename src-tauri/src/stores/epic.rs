//! Epic Games: sign-in through Epic's login page (the Epic launcher's public client, as
//! Legendary/Heroic use), owned games from the library service, titles/art/type from the catalog,
//! playtime from Epic, and installed games from the Epic launcher's manifest files.

use crate::error::{Error, Result};
use crate::secrets;
use crate::stores::login_window::{self, OnRedirect};
use crate::stores::{Install, StoreEntry};
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use tauri::{AppHandle, Url};

const CLIENT_ID: &str = "34a02cf8f4414e29b15921876da36f9a";
const CLIENT_SECRET: &str = "daafbccc737745039dffe53d94fc76cf";
const OAUTH: &str = "https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/token";
const LIBRARY: &str = "https://library-service.live.use1a.on.epicgames.com/library/api/public";
const CATALOG: &str = "https://catalog-public-service-prod06.ol.epicgames.com/catalog/api/shared/namespace";
pub const ACCOUNT_SETTING: &str = "epic_account";

// ---------- sign-in ----------

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: i64,
    refresh_token: String,
    account_id: String,
    #[serde(default, rename = "displayName")]
    display_name: Option<String>,
}

/// Returns (account id, display name).
pub async fn sign_in(app: &AppHandle, client: &reqwest::Client) -> Result<(String, Option<String>)> {
    let redirect_api = format!("https://www.epicgames.com/id/api/redirect?clientId={CLIENT_ID}&responseType=code");
    let start = format!("https://www.epicgames.com/id/login?redirectUrl={}", urlencode(&redirect_api));
    let redirect = login_window::sign_in(
        app,
        "epic-login",
        "Sign in to Epic Games",
        &start,
        |u: &Url| u.host_str() == Some("www.epicgames.com") && u.path() == "/id/api/redirect",
        OnRedirect::Load,
    )
    .await?;
    // The redirect page is JSON with the authorization code; fetch it with the login session's cookies.
    let page: Value = client
        .get(redirect.url.as_str())
        .header(reqwest::header::COOKIE, redirect.cookie_header)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Epic: {e}")))?
        .json()
        .await
        .map_err(|_| Error("Epic didn't return a sign-in code. Try again.".into()))?;
    let code = page
        .get("authorizationCode")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
        .ok_or("Epic didn't return a sign-in code. Try again.")?;
    let t = token(client, &[("grant_type", "authorization_code"), ("code", code)]).await?;
    store(&t)?;
    Ok((t.account_id, t.display_name))
}

async fn token(client: &reqwest::Client, form: &[(&str, &str)]) -> Result<TokenResponse> {
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"));
    let mut form = form.to_vec();
    form.push(("token_type", "eg1"));
    let resp = client
        .post(OAUTH)
        .header(reqwest::header::AUTHORIZATION, format!("basic {basic}"))
        .form(&form)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Epic: {e}")))?;
    if !resp.status().is_success() {
        return Err("Epic sign-in failed or expired. Sign in to Epic Games again in Settings.".into());
    }
    resp.json().await.map_err(|e| Error(format!("Unexpected response from Epic: {e}")))
}

fn store(t: &TokenResponse) -> Result<()> {
    secrets::set(secrets::EPIC_REFRESH_TOKEN, &t.refresh_token)?;
    let expires = crate::db::now() + t.expires_in.max(60);
    secrets::set(secrets::EPIC_ACCESS_TOKEN, &format!("{expires}|{}|{}", t.account_id, t.access_token))
}

pub fn is_signed_in() -> Result<bool> {
    Ok(secrets::get(secrets::EPIC_REFRESH_TOKEN)?.is_some())
}

pub fn sign_out() -> Result<()> {
    secrets::delete(secrets::EPIC_ACCESS_TOKEN)?;
    secrets::delete(secrets::EPIC_REFRESH_TOKEN)
}

/// (account id, access token), refreshed when needed. `None` when not signed in.
async fn session(client: &reqwest::Client) -> Result<Option<(String, String)>> {
    if let Some(stored) = secrets::get(secrets::EPIC_ACCESS_TOKEN)? {
        let mut parts = stored.splitn(3, '|');
        if let (Some(exp), Some(account), Some(token)) = (parts.next(), parts.next(), parts.next()) {
            if exp.parse::<i64>().is_ok_and(|e| e > crate::db::now() + 60) {
                return Ok(Some((account.to_string(), token.to_string())));
            }
        }
    }
    let Some(refresh) = secrets::get(secrets::EPIC_REFRESH_TOKEN)? else { return Ok(None) };
    let t = token(client, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await?;
    store(&t)?;
    Ok(Some((t.account_id, t.access_token)))
}

// ---------- library ----------

#[derive(Deserialize)]
struct LibraryPage {
    #[serde(default)]
    records: Vec<LibraryRecord>,
    #[serde(rename = "responseMetadata")]
    meta: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRecord {
    pub namespace: String,
    pub catalog_item_id: String,
    pub app_name: String,
}

async fn get_json(client: &reqwest::Client, token: &str, url: &str, query: &[(&str, &str)]) -> Result<Value> {
    let resp = client.get(url).bearer_auth(token).query(query).send().await.map_err(|e| Error(format!("Couldn't reach Epic: {e}")))?;
    if !resp.status().is_success() {
        return Err(format!("Epic returned HTTP {}. Try signing in to Epic Games again.", resp.status().as_u16()).into());
    }
    resp.json().await.map_err(|e| Error(format!("Unexpected response from Epic: {e}")))
}

pub struct Library {
    pub records: Vec<LibraryRecord>,
    /// appName -> minutes played
    pub playtime: HashMap<String, i64>,
    token: String,
}

/// Everything in the account's library (games, DLC, engine assets mixed), plus playtime.
/// `None` when not signed in.
pub async fn library(client: &reqwest::Client) -> Result<Option<Library>> {
    let Some((account, token)) = session(client).await? else { return Ok(None) };
    let mut records = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..50 {
        let mut q = vec![("includeMetadata", "true")];
        if let Some(c) = &cursor {
            q.push(("cursor", c));
        }
        let page: LibraryPage = serde_json::from_value(get_json(client, &token, &format!("{LIBRARY}/items"), &q).await?)
            .map_err(|e| Error(format!("Unexpected response from Epic: {e}")))?;
        records.extend(page.records);
        cursor = page.meta.and_then(|m| m.get("nextCursor").and_then(Value::as_str).map(str::to_string));
        if cursor.is_none() {
            break;
        }
    }
    // Engine/marketplace assets live in the "ue" namespace; never games.
    records.retain(|r| r.namespace != "ue" && !r.app_name.is_empty());

    let playtime = match get_json(client, &token, &format!("{LIBRARY}/playtime/account/{account}/all"), &[]).await {
        Ok(Value::Array(items)) => items
            .iter()
            .filter_map(|i| {
                let app = i.get("artifactId")?.as_str()?.to_string();
                let secs = i.get("totalTime")?.as_i64()?;
                Some((app, secs / 60))
            })
            .collect(),
        _ => HashMap::new(),
    };
    Ok(Some(Library { records, playtime, token }))
}

/// Catalog info for a library item: (title, is a base game, portrait art).
pub async fn catalog_info(client: &reqwest::Client, lib: &Library, r: &LibraryRecord) -> Result<Option<(String, bool, Option<String>)>> {
    let v = get_json(
        client,
        &lib.token,
        &format!("{CATALOG}/{}/bulk/items", r.namespace),
        &[
            ("id", r.catalog_item_id.as_str()),
            ("includeDLCDetails", "true"),
            ("includeMainGameDetails", "true"),
            ("country", "US"),
            ("locale", "en"),
        ],
    )
    .await?;
    Ok(v.get(&r.catalog_item_id).map(parse_catalog_item))
}

fn parse_catalog_item(item: &Value) -> (String, bool, Option<String>) {
    let title = item.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
    let categories: Vec<&str> = item
        .get("categories")
        .and_then(Value::as_array)
        .map(|c| c.iter().filter_map(|c| c.get("path").and_then(Value::as_str)).collect())
        .unwrap_or_default();
    let is_dlc = item.get("mainGameItem").is_some_and(|m| !m.is_null()) || categories.iter().any(|c| c.starts_with("addons"));
    // Many games also carry "applications", so only "games" decides; software isn't tagged "games".
    let is_game = categories.contains(&"games") && !is_dlc;
    let images = item.get("keyImages").and_then(Value::as_array).cloned().unwrap_or_default();
    let art = ["DieselGameBoxTall", "OfferImageTall", "DieselGameBox"].iter().find_map(|kind| {
        images
            .iter()
            .find(|i| i.get("type").and_then(Value::as_str) == Some(kind))
            .and_then(|i| i.get("url").and_then(Value::as_str))
            .map(str::to_string)
    });
    (title, is_game, art)
}

// ---------- installed games ----------

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    app_name: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    install_location: String,
    #[serde(default)]
    launch_executable: String,
    #[serde(default)]
    main_game_app_name: String,
    #[serde(default)]
    b_is_incomplete_install: bool,
}

fn manifests_dir() -> std::path::PathBuf {
    let program_data = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    std::path::Path::new(&program_data).join(r"Epic\EpicGamesLauncher\Data\Manifests")
}

/// Fully installed Epic games: appName -> (display name, install info).
pub fn installed() -> HashMap<String, (String, Install)> {
    let Ok(dir) = std::fs::read_dir(manifests_dir()) else { return HashMap::new() };
    dir.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("item")))
        .filter_map(|e| serde_json::from_str::<Manifest>(&std::fs::read_to_string(e.path()).ok()?).ok())
        // DLC manifests point at their main game; incomplete installs aren't playable yet.
        .filter(|m| !m.b_is_incomplete_install && (m.main_game_app_name.is_empty() || m.main_game_app_name == m.app_name))
        .filter(|m| std::path::Path::new(&m.install_location).is_dir())
        .map(|m| {
            let exe = (!m.launch_executable.is_empty())
                .then(|| std::path::Path::new(&m.install_location).join(&m.launch_executable).to_string_lossy().into_owned());
            (m.app_name, (m.display_name, Install { path: m.install_location, exe, args: None }))
        })
        .collect()
}

pub fn launch_uri(r: &LibraryRecord) -> String {
    format!(
        "com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true",
        r.namespace, r.catalog_item_id, r.app_name
    )
}

/// The Epic launcher handles "install" itself when it gets a launch request for a missing game.
/// Without the launcher, send the user to download it.
pub fn install_uri(launch_uri: Option<&str>) -> String {
    let launcher = std::path::Path::new(r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe");
    match launch_uri {
        Some(uri) if launcher.is_file() => uri.replace("action=launch", "action=install"),
        _ => "https://store.epicgames.com/download".into(),
    }
}

/// Library entries from owned games (with cached catalog info) + installed manifests + playtime.
pub fn entries(
    owned: &[(LibraryRecord, String, Option<String>)],
    playtime: &HashMap<String, i64>,
    mut installed: HashMap<String, (String, Install)>,
) -> Vec<StoreEntry> {
    owned
        .iter()
        .map(|(r, title, art)| StoreEntry {
            id: r.app_name.clone(),
            title: title.clone(),
            installed: installed.remove(&r.app_name).map(|(_, i)| i),
            playtime_minutes: Some(playtime.get(&r.app_name).copied().unwrap_or(0)),
            last_played: None,
            launch_uri: Some(launch_uri(r)),
            art_url: art.clone(),
            variant_of: None,
        })
        .collect()
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_catalog_items() {
        let game: Value = serde_json::from_str(
            r#"{"title":"Control","categories":[{"path":"games"},{"path":"games/edition/base"},{"path":"applications"}],
                "keyImages":[{"type":"DieselGameBox","url":"wide"},{"type":"DieselGameBoxTall","url":"tall"}]}"#,
        )
        .unwrap();
        // Real games often carry "applications" too; that must not hide them.
        let (t, is_game, art) = parse_catalog_item(&game);
        assert_eq!((t.as_str(), art.as_deref()), ("Control", Some("tall")));
        assert!(is_game);
        let app: Value = serde_json::from_str(r#"{"title":"Some Tool","categories":[{"path":"applications"},{"path":"software"}]}"#).unwrap();
        assert!(!parse_catalog_item(&app).1);

        let plain: Value = serde_json::from_str(r#"{"title":"Celeste","categories":[{"path":"games"}],"keyImages":[]}"#).unwrap();
        assert!(parse_catalog_item(&plain).1);
        let dlc: Value =
            serde_json::from_str(r#"{"title":"Expansion","categories":[{"path":"addons"}],"mainGameItem":{"id":"x"}}"#).unwrap();
        assert!(!parse_catalog_item(&dlc).1);
    }
}

#[cfg(test)]
mod live {
    /// Needs a signed-in Shelf: `cargo test epic_library_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn epic_library_live() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            let lib = super::library(&c).await.unwrap().expect("not signed in");
            println!("{} library records, playtime for {} apps", lib.records.len(), lib.playtime.len());
            for r in lib.records.iter().take(6) {
                println!("  {} -> {:?}", r.app_name, super::catalog_info(&c, &lib, r).await.map(|i| i.map(|(t, g, a)| (t, g, a.is_some()))));
            }
            println!("installed: {}", super::installed().len());
        });
    }
}
