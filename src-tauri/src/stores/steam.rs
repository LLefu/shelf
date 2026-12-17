//! Steam: owned games via the Web API, installed games from local app manifests,
//! poster art from Steam's local library cache or CDN.

use crate::error::{Error, Result};
use crate::vdf;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Apps that show up in local manifests but aren't games.
const TOOL_APP_IDS: &[u32] = &[228980, 1070560, 1391110, 1628350, 1493710, 1826330, 2180100, 2805730, 3658110];
const TOOL_NAME_PREFIXES: &[&str] = &["Proton ", "Steam Linux Runtime", "Steamworks Common", "SteamVR"];

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub appid: u32,
    pub name: String,
    pub install_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct OwnedGame {
    pub appid: u32,
    pub name: String,
    pub playtime_minutes: i64,
    pub last_played: Option<i64>,
    /// Hash of the game's 32x32 icon on Steam's CDN (see `icon_url`).
    pub icon_hash: Option<String>,
}

/// The URL of a game's small square icon, from the hash `GetOwnedGames` gives.
pub fn icon_url(appid: &str, hash: &str) -> String {
    format!("https://shared.steamstatic.com/community_assets/images/apps/{appid}/{hash}.jpg")
}

pub fn launch_uri(appid: &str) -> String {
    format!("steam://rungameid/{appid}")
}

pub fn install_uri(appid: &str) -> String {
    format!("steam://install/{appid}")
}

// ---------- local install detection ----------

/// Steam's install folder, from the registry or the default location.
pub fn steam_root() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        use winreg::RegKey;
        let from_reg = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Valve\Steam")
            .and_then(|k| k.get_value::<String, _>("SteamPath"))
            .or_else(|_| {
                RegKey::predef(HKEY_LOCAL_MACHINE)
                    .open_subkey(r"SOFTWARE\WOW6432Node\Valve\Steam")
                    .and_then(|k| k.get_value::<String, _>("InstallPath"))
            });
        if let Ok(p) = from_reg {
            let p = PathBuf::from(p.replace('/', "\\"));
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    let default = PathBuf::from(r"C:\Program Files (x86)\Steam");
    default.is_dir().then_some(default)
}

/// All Steam library folders (each contains a `steamapps` folder).
pub fn library_folders(root: &Path) -> Vec<PathBuf> {
    let mut folders = vec![root.to_path_buf()];
    if let Ok(text) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
        let doc = vdf::parse(&text);
        if let Some(lf) = doc.get("libraryfolders") {
            for (_, entry) in lf.entries() {
                if let Some(path) = entry.get_str("path") {
                    let p = PathBuf::from(path);
                    if !folders.iter().any(|f| same_path(f, &p)) {
                        folders.push(p);
                    }
                }
            }
        }
    }
    folders
}

/// Fully installed games across all library folders.
pub fn installed_apps(root: &Path) -> Vec<InstalledApp> {
    let mut apps: HashMap<u32, InstalledApp> = HashMap::new();
    for lib in library_folders(root) {
        let steamapps = lib.join("steamapps");
        let Ok(dir) = std::fs::read_dir(&steamapps) else { continue };
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
            if let Some(app) = parse_manifest(&text, &steamapps) {
                apps.insert(app.appid, app);
            }
        }
    }
    let mut apps: Vec<_> = apps.into_values().filter(|a| !is_tool(a.appid, &a.name)).collect();
    apps.sort_by_key(|a| a.appid);
    apps
}

fn parse_manifest(text: &str, steamapps: &Path) -> Option<InstalledApp> {
    let doc = vdf::parse(text);
    let state = doc.get("AppState")?;
    let appid: u32 = state.get_str("appid")?.parse().ok()?;
    // StateFlags bit 4 = fully installed. Games mid-download or uninstalled don't count.
    let flags: u32 = state.get_str("StateFlags").and_then(|f| f.parse().ok()).unwrap_or(0);
    if flags & 4 == 0 {
        return None;
    }
    let name = state.get_str("name").unwrap_or_default().to_string();
    let install_dir = steamapps.join("common").join(state.get_str("installdir")?);
    Some(InstalledApp { appid, name: if name.is_empty() { format!("Steam app {appid}") } else { name }, install_dir })
}

pub fn is_tool(appid: u32, name: &str) -> bool {
    TOOL_APP_IDS.contains(&appid) || TOOL_NAME_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches('\\'))
}

// ---------- Web API ----------

const API: &str = "https://api.steampowered.com";

#[derive(Deserialize)]
struct Envelope<T> {
    response: T,
}

#[derive(Deserialize)]
struct OwnedGamesResponse {
    game_count: Option<u32>,
    #[serde(default)]
    games: Vec<ApiGame>,
}

#[derive(Deserialize)]
struct ApiGame {
    appid: u32,
    #[serde(default)]
    name: String,
    #[serde(default)]
    playtime_forever: i64,
    #[serde(default)]
    rtime_last_played: i64,
    #[serde(default)]
    img_icon_url: String,
}

async fn get_json<T: serde::de::DeserializeOwned>(client: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> Result<T> {
    let resp = client.get(url).query(query).send().await.map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?;
    match resp.status().as_u16() {
        200 => {}
        401 | 403 => return Err("Steam rejected the sign-in. Sign in to Steam again in Settings.".into()),
        429 => return Err("Steam is rate-limiting requests. Try again in a minute.".into()),
        code => return Err(format!("Steam API returned HTTP {code}").into()),
    }
    resp.json::<T>().await.map_err(|e| Error(format!("Unexpected response from Steam: {e}")))
}

/// Every game on the account, with playtime. Errors clearly when the profile hides game details.
/// Uses the access token from the Steam sign-in.
pub async fn owned_games(client: &reqwest::Client, token: &str, steam_id: &str) -> Result<Vec<OwnedGame>> {
    let r: Envelope<OwnedGamesResponse> = get_json(
        client,
        &format!("{API}/IPlayerService/GetOwnedGames/v1/"),
        &[
            ("access_token", token),
            ("steamid", steam_id),
            ("include_appinfo", "1"),
            ("include_played_free_games", "1"),
            ("format", "json"),
        ],
    )
    .await?;
    if r.response.game_count.is_none() {
        return Err(
            "Steam returned no games. Set your profile's \"Game details\" to Public in Steam → Profile → Edit Profile → Privacy Settings."
                .into(),
        );
    }
    Ok(r.response
        .games
        .into_iter()
        .map(|g| OwnedGame {
            name: if g.name.is_empty() { format!("Steam app {}", g.appid) } else { g.name },
            appid: g.appid,
            playtime_minutes: g.playtime_forever,
            last_played: (g.rtime_last_played > 0).then_some(g.rtime_last_played),
            icon_hash: (!g.img_icon_url.is_empty()).then_some(g.img_icon_url),
        })
        .collect())
}

#[derive(Deserialize)]
struct StoreSearch {
    #[serde(default)]
    items: Vec<StoreItem>,
}

#[derive(Deserialize)]
struct StoreItem {
    id: u32,
    name: String,
}

/// Finds a Steam app whose name matches `title` exactly (ignoring case, ™/®, punctuation).
/// Used to find poster art for games that weren't added through Steam. Strict on purpose: no art beats wrong art.
pub async fn find_app_by_title(client: &reqwest::Client, title: &str) -> Option<u32> {
    let wanted = normalize_title(title);
    if wanted.is_empty() {
        return None;
    }
    let resp = client
        .get("https://store.steampowered.com/api/storesearch/")
        .query(&[("term", title), ("l", "english"), ("cc", "US")])
        .send()
        .await
        .ok()?;
    let found: StoreSearch = resp.json().await.ok()?;
    found.items.into_iter().find(|i| normalize_title(&i.name) == wanted).map(|i| i.id)
}

pub fn normalize_title(s: &str) -> String {
    s.chars()
        // Apostrophes vanish rather than split words: "Assassin's" and "Assassins" are one title.
        .filter(|c| !matches!(c, '™' | '®' | '©' | '\'' | '’' | '‘' | '`'))
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------- art ----------

/// Portrait art Steam has already cached locally (`librarycache/<appid>/[<hash>/]library_600x900.jpg`).
pub fn local_portrait(root: &Path, appid: &str) -> Option<PathBuf> {
    let legacy = root.join("appcache").join("librarycache").join(format!("{appid}_library_600x900.jpg"));
    if legacy.is_file() {
        return Some(legacy);
    }
    local_art(root, appid, &["library_600x900.jpg", "library_capsule.jpg"])
}

/// The wide library banner Steam has cached locally, if any.
pub fn local_hero(root: &Path, appid: &str) -> Option<PathBuf> {
    local_art(root, appid, &["library_hero.jpg"])
}

/// The game logo Steam has cached locally, if any.
pub fn local_logo(root: &Path, appid: &str) -> Option<PathBuf> {
    local_art(root, appid, &["logo.png"])
}

/// The first of `names` in Steam's art cache for an app (`librarycache/<appid>/[<hash>/]<name>`).
fn local_art(root: &Path, appid: &str, names: &[&str]) -> Option<PathBuf> {
    let dir = root.join("appcache").join("librarycache").join(appid);
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    for &name in names {
        // Newer Steam versions put updated art in a hash-named subfolder, next to the old one:
        // the newest file is the current art.
        let subfolders = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path().join(name));
        let newest = std::iter::once(dir.join(name))
            .chain(subfolders)
            .filter(|p| p.is_file())
            .max_by_key(|p| modified(p));
        if newest.is_some() {
            return newest;
        }
    }
    None
}

/// Steam store app type for a game (`EStoreAppType`). Others: 1 demo, 4 DLC, 6 software, 11 music, 12 beta/playtest, 13 tool…
pub const APP_TYPE_GAME: i64 = 0;

/// What a Steam app is. `app_type` is `Some(None)` when Steam doesn't list it (delisted games are
/// kept unless their name gives them away), `None` when we couldn't check.
pub fn kind(appid: u32, name: &str, app_type: Option<Option<i64>>) -> crate::stores::Kind {
    use crate::stores::{classify_title, Kind};
    if is_tool(appid, name) {
        return Kind::Drop;
    }
    match classify_title(name) {
        Kind::Drop => Kind::Drop,
        // Software with a test-ish name is still software.
        Kind::Variant(_) if app_type == Some(Some(6)) => Kind::Drop,
        Kind::Variant(base) => Kind::Variant(base),
        Kind::Game => match app_type {
            Some(Some(t)) if t != APP_TYPE_GAME => Kind::Drop,
            _ => Kind::Game,
        },
    }
}

#[derive(Deserialize)]
struct TypeItems {
    #[serde(default)]
    store_items: Vec<TypeItem>,
}

#[derive(Deserialize)]
struct TypeItem {
    #[serde(default)]
    success: i64,
    #[serde(rename = "type")]
    app_type: Option<i64>,
}

/// Looks up store app types in batches. Returns appid -> type (`None` = not on the store).
/// Apps missing from the result couldn't be checked (network trouble) and should be retried later.
pub async fn app_types(client: &reqwest::Client, appids: &[u32]) -> HashMap<u32, Option<i64>> {
    let mut out = HashMap::new();
    for chunk in appids.chunks(100) {
        let input = serde_json::json!({
            "ids": chunk.iter().map(|id| serde_json::json!({ "appid": id })).collect::<Vec<_>>(),
            "context": { "language": "english", "country_code": "US" },
        });
        let resp: Option<Envelope<TypeItems>> = async {
            client
                .get(format!("{API}/IStoreBrowseService/GetItems/v1/"))
                .query(&[("input_json", input.to_string())])
                .send()
                .await
                .ok()?
                .json()
                .await
                .ok()
        }
        .await;
        let Some(resp) = resp else { continue };
        // Items come back in request order; unknown apps have no appid, so match by position.
        if resp.response.store_items.len() != chunk.len() {
            continue;
        }
        for (appid, item) in chunk.iter().zip(resp.response.store_items) {
            out.insert(*appid, if item.success == 1 { item.app_type.or(Some(APP_TYPE_GAME)) } else { None });
        }
    }
    out
}

#[derive(Deserialize)]
struct StoreItems {
    #[serde(default)]
    store_items: Vec<StoreItemAssets>,
}

#[derive(Deserialize)]
struct StoreItemAssets {
    assets: Option<Assets>,
}

#[derive(Deserialize)]
struct Assets {
    asset_url_format: Option<String>,
    library_capsule: Option<String>,
    library_capsule_2x: Option<String>,
    library_hero: Option<String>,
    library_hero_2x: Option<String>,
}

/// Exact portrait URLs from the store API. Newer games keep art under hashed paths that
/// [`portrait_urls`] can't guess.
pub async fn store_portrait_urls(client: &reqwest::Client, appid: &str) -> Vec<String> {
    store_asset_urls(client, appid, |a| [a.library_capsule_2x.clone(), a.library_capsule.clone()]).await
}

/// Exact URLs of the wide library banner ("hero") from the store API, best first.
pub async fn store_hero_urls(client: &reqwest::Client, appid: &str) -> Vec<String> {
    store_asset_urls(client, appid, |a| [a.library_hero_2x.clone(), a.library_hero.clone()]).await
}

/// CDN URLs to try for the wide library banner when the store API doesn't answer.
pub fn hero_urls(appid: &str) -> [String; 2] {
    [
        format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{appid}/library_hero.jpg"),
        format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/library_hero.jpg"),
    ]
}

/// CDN URLs to try for the game's logo (transparent PNG, drawn over the banner).
pub fn logo_urls(appid: &str) -> [String; 2] {
    [
        format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{appid}/logo.png"),
        format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/logo.png"),
    ]
}

async fn store_asset_urls(client: &reqwest::Client, appid: &str, pick: impl Fn(&Assets) -> [Option<String>; 2]) -> Vec<String> {
    let Ok(appid_num) = appid.parse::<u32>() else { return Vec::new() };
    let input = serde_json::json!({
        "ids": [{ "appid": appid_num }],
        "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true },
    });
    let resp: Option<Envelope<StoreItems>> = async {
        client
            .get(format!("{API}/IStoreBrowseService/GetItems/v1/"))
            .query(&[("input_json", input.to_string())])
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()
    }
    .await;
    let Some(assets) = resp.and_then(|r| r.response.store_items.into_iter().next()).and_then(|i| i.assets) else {
        return Vec::new();
    };
    let Some(format) = assets.asset_url_format.clone() else { return Vec::new() };
    pick(&assets)
        .into_iter()
        .flatten()
        .map(|file| format!("https://shared.akamai.steamstatic.com/store_item_assets/{}", format.replace("${FILENAME}", &file)))
        .collect()
}

/// The store's current library art for one app.
pub struct LibraryArt {
    /// Exact portrait URLs, best first (empty when the store has none).
    pub portrait_urls: Vec<String>,
    /// Changes whenever the developer uploads a new portrait: updated art lives under a new
    /// hash-named folder, so the file names differ.
    pub portrait_version: String,
    /// Same for the wide library banner.
    pub hero_version: String,
    /// When any of the app's store art last changed (unix seconds).
    pub last_modified: Option<i64>,
}

/// The current library art of many apps at once (100 per request). Apps the store didn't answer
/// for are missing, so they're simply checked again next time.
pub async fn library_art(client: &reqwest::Client, appids: &[u32]) -> HashMap<u32, LibraryArt> {
    let mut out = HashMap::new();
    for chunk in appids.chunks(100) {
        let items = store_items(client, chunk, serde_json::json!({ "include_assets": true })).await;
        for item in items {
            let (Some(appid), Some(a)) = (item["appid"].as_u64(), item.get("assets")) else { continue };
            let file = |k: &str| a[k].as_str().unwrap_or("").to_string();
            let format = a["asset_url_format"].as_str().unwrap_or("");
            let portrait_urls = ["library_capsule_2x", "library_capsule"]
                .iter()
                .map(|k| file(k))
                .filter(|f| !f.is_empty() && !format.is_empty())
                .map(|f| asset_url(format, &f))
                .collect();
            out.insert(
                appid as u32,
                LibraryArt {
                    portrait_urls,
                    portrait_version: file("library_capsule"),
                    hero_version: file("library_hero"),
                    last_modified: a["last_modified"].as_i64(),
                },
            );
        }
    }
    out
}

/// Full URL of a store asset from the store API's `asset_url_format` and file name.
fn asset_url(format: &str, file: &str) -> String {
    format!("https://shared.steamstatic.com/store_item_assets/{}", format.replace("${FILENAME}", file))
}

/// Store items (`IStoreBrowseService/GetItems`) for up to 100 apps, with what `data_request`
/// asks for. Unknown apps are left out.
async fn store_items(client: &reqwest::Client, appids: &[u32], data_request: serde_json::Value) -> Vec<serde_json::Value> {
    let input = serde_json::json!({
        "ids": appids.iter().map(|id| serde_json::json!({ "appid": id })).collect::<Vec<_>>(),
        "context": { "language": "english", "country_code": "US" },
        "data_request": data_request,
    });
    let resp: Option<serde_json::Value> = async {
        client
            .get(format!("{API}/IStoreBrowseService/GetItems/v1/"))
            .query(&[("input_json", input.to_string())])
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()
    }
    .await;
    resp.and_then(|r| r["response"]["store_items"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i["success"].as_i64() == Some(1))
        .collect()
}

/// One DLC of a game, as the store lists it.
#[derive(Clone)]
pub struct DlcItem {
    pub appid: u32,
    pub name: String,
    /// The store header image (460×215), as the Steam app shows DLC.
    pub image_url: Option<String>,
    /// Release date (unix seconds), if known.
    pub released: Option<i64>,
    /// Listed on the store (unlisted DLC is only shown when you own it).
    pub visible: bool,
}

/// A game's name and its DLC on the Steam store (public, no sign-in). `None` when Steam couldn't
/// be asked; an empty list when the game has no DLC.
pub async fn dlc(client: &reqwest::Client, appid: &str) -> Option<(String, Vec<DlcItem>)> {
    let resp: serde_json::Value = client
        .get("https://store.steampowered.com/api/appdetails")
        .query(&[("appids", appid), ("filters", "basic"), ("l", "english")])
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let data = resp.get(appid).filter(|e| e["success"].as_bool() == Some(true))?.get("data")?;
    let name = data["name"].as_str().unwrap_or("").to_string();
    let ids: Vec<u32> = data["dlc"].as_array().map(|a| a.iter().filter_map(|v| v.as_u64()).map(|v| v as u32).collect()).unwrap_or_default();
    let mut items = Vec::new();
    for chunk in ids.chunks(100) {
        let found = store_items(client, chunk, serde_json::json!({ "include_assets": true, "include_release": true })).await;
        items.extend(found.iter().filter_map(dlc_item));
    }
    Some((name, items))
}

fn dlc_item(i: &serde_json::Value) -> Option<DlcItem> {
    let a = &i["assets"];
    let format = a["asset_url_format"].as_str();
    let header = a["header"].as_str();
    Some(DlcItem {
        appid: i["appid"].as_u64()? as u32,
        name: i["name"].as_str()?.trim().to_string(),
        image_url: format.zip(header).map(|(f, s)| asset_url(f, s)),
        released: i["release"]["steam_release_date"].as_i64().or_else(|| i["release"]["original_release_date"].as_i64()),
        visible: i["visible"].as_bool().unwrap_or(true),
    })
}

/// For each of `appids` that is DLC: the game it belongs to, and the DLC itself. The store still
/// answers for DLC that's no longer sold, so this finds owned DLC that the game's list leaves out.
pub async fn dlc_parents(client: &reqwest::Client, appids: &[u32]) -> HashMap<u32, (u32, DlcItem)> {
    let mut out = HashMap::new();
    for chunk in appids.chunks(100) {
        let found = store_items(client, chunk, serde_json::json!({ "include_assets": true, "include_release": true })).await;
        for i in &found {
            let Some(parent) = i["related_items"]["parent_appid"].as_u64() else { continue };
            if let Some(d) = dlc_item(i) {
                out.insert(d.appid, (parent as u32, d));
            }
        }
    }
    out
}

/// What the Steam store page says about a game.
pub struct AppDetails {
    pub description: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub metacritic: Option<i64>,
    pub metacritic_url: Option<String>,
}

/// An app's name from the Steam store (public, no sign-in). `None` when Steam doesn't list it.
pub async fn app_name(client: &reqwest::Client, appid: &str) -> Option<String> {
    let resp: serde_json::Value = client
        .get("https://store.steampowered.com/api/appdetails")
        .query(&[("appids", appid), ("filters", "basic"), ("l", "english")])
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    resp[appid]["data"]["name"].as_str().map(str::to_string).filter(|n| !n.is_empty())
}

/// The store page details of an app (public, no sign-in). `None` when Steam doesn't list it.
pub async fn app_details(client: &reqwest::Client, appid: &str) -> Option<AppDetails> {
    let resp: serde_json::Value = client
        .get("https://store.steampowered.com/api/appdetails")
        .query(&[("appids", appid), ("l", "english"), ("cc", "US")])
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let d = resp.get(appid).filter(|e| e["success"].as_bool() == Some(true))?.get("data")?;
    let strings = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .map(|a| a.iter().filter_map(|s| s.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default()
    };
    Some(AppDetails {
        description: d["short_description"].as_str().map(crate::stores::html_to_text).filter(|s| !s.is_empty()),
        developers: strings(&d["developers"]),
        publishers: strings(&d["publishers"]),
        release_date: d["release_date"]["date"].as_str().map(str::to_string).filter(|s| !s.is_empty()),
        genres: d["genres"]
            .as_array()
            .map(|a| a.iter().filter_map(|g| g["description"].as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        metacritic: d["metacritic"]["score"].as_i64(),
        metacritic_url: d["metacritic"]["url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string),
    })
}

/// CDN URLs to try for portrait art, best first.
pub fn portrait_urls(appid: &str) -> [String; 3] {
    [
        format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900_2x.jpg"),
        format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900.jpg"),
        format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/library_600x900.jpg"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_parsing() {
        let acf = r#""AppState" { "appid" "620" "name" "Portal 2" "StateFlags" "4" "installdir" "Portal 2" }"#;
        let app = parse_manifest(acf, Path::new(r"G:\SteamLibrary\steamapps")).unwrap();
        assert_eq!(app.appid, 620);
        assert_eq!(app.name, "Portal 2");
        assert_eq!(app.install_dir, PathBuf::from(r"G:\SteamLibrary\steamapps\common\Portal 2"));

        let downloading = r#""AppState" { "appid" "620" "name" "Portal 2" "StateFlags" "1026" "installdir" "Portal 2" }"#;
        assert!(parse_manifest(downloading, Path::new("x")).is_none());
    }

    #[test]
    fn tool_detection() {
        assert!(is_tool(228980, "Steamworks Common Redistributables"));
        assert!(is_tool(1, "Proton 9.0"));
        assert!(!is_tool(620, "Portal 2"));
    }

    #[test]
    fn game_filter() {
        use crate::stores::Kind;
        let v = |s: &str| Kind::Variant(s.into());
        assert_eq!(kind(620, "Portal 2", Some(Some(0))), Kind::Game);
        assert_eq!(kind(431960, "Wallpaper Engine", Some(Some(6))), Kind::Drop);
        assert_eq!(kind(3780860, "Hell Let Loose Vietnam: Playtest", Some(Some(12))), v("hell let loose vietnam"));
        assert_eq!(kind(367540, "Starbound - Unstable", Some(None)), v("starbound"));
        assert_eq!(kind(700580, "Rust - Staging Branch", Some(None)), v("rust"));
        assert_eq!(kind(1836200, "Fallout 76 Public Test Server", None), v("fallout 76"));
        assert_eq!(kind(436820, "Waltz of the Wizard (Legacy demo)", Some(Some(0))), Kind::Drop);
        assert_eq!(kind(2, "Satisfactory Experimental", Some(Some(0))), v("satisfactory"));
        assert_eq!(kind(3, "Some Tool Beta", Some(Some(6))), Kind::Drop, "software stays software");
        assert_eq!(kind(4, "Untitled Playtest Thing", Some(Some(12))), Kind::Drop, "beta type without a base name");
        // Delisted games stay; unknown (network error) stays.
        assert_eq!(kind(12345, "Some Delisted Classic", Some(None)), Kind::Game);
        assert_eq!(kind(4000, "Garry's Mod", None), Kind::Game);
        assert_eq!(kind(1, "Beta Decay Adventures", Some(Some(0))), Kind::Game);
    }

    #[test]
    fn title_normalization() {
        assert_eq!(normalize_title("The Sims™ 4"), normalize_title("The sims 4"));
        assert_eq!(normalize_title("STAR WARS: Zero Company"), "star wars zero company");
        assert_ne!(normalize_title("Portal"), normalize_title("Portal 2"));
    }

    /// Hits the real store search. `cargo test -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn search_titles() {
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::new();
            for t in ["Paralives", "The sims 4", "STAR WARS Zero Company", "Hytale", "Soulframe"] {
                println!("{t} -> {:?}", find_app_by_title(&client, t).await);
            }
        });
    }

    /// Scans this machine's real Steam install. Run with `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn scan_local_steam() {
        let root = steam_root().expect("Steam not found");
        println!("root: {}", root.display());
        println!("libraries: {:?}", library_folders(&root));
        let apps = installed_apps(&root);
        println!("{} installed games", apps.len());
        let with_art = apps.iter().filter(|a| local_portrait(&root, &a.appid.to_string()).is_some()).count();
        println!("{with_art} have local portrait art");
        for a in apps.iter().take(8) {
            println!("  {} {} -> {}", a.appid, a.name, a.install_dir.display());
        }
    }
}

#[cfg(test)]
mod net_tests {
    /// `cargo test store_portraits -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn store_portraits() {
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::new();
            for id in ["2075800", "4095380"] {
                let urls = super::store_portrait_urls(&client, id).await;
                let status = match urls.first() {
                    Some(u) => client.get(u).send().await.map(|r| r.status().as_u16()).unwrap_or(0),
                    None => 0,
                };
                println!("{id}: {} urls, first -> HTTP {status}", urls.len());
            }
        });
    }
}
