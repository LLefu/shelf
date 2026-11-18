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
}

async fn get_json<T: serde::de::DeserializeOwned>(client: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> Result<T> {
    let resp = client.get(url).query(query).send().await.map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?;
    match resp.status().as_u16() {
        200 => {}
        401 | 403 => return Err("Steam rejected the API key. Check it at steamcommunity.com/dev/apikey.".into()),
        429 => return Err("Steam is rate-limiting requests. Try again in a minute.".into()),
        code => return Err(format!("Steam API returned HTTP {code}").into()),
    }
    resp.json::<T>().await.map_err(|e| Error(format!("Unexpected response from Steam: {e}")))
}

/// Every game on the account, with playtime. Errors clearly when the profile hides game details.
/// How a Steam Web API call is authorized: the user's Web API key, or a signed-in session token.
#[derive(Clone, Copy)]
pub enum SteamAuth<'a> {
    Key(&'a str),
    Token(&'a str),
}

impl<'a> SteamAuth<'a> {
    pub fn param(self) -> (&'static str, &'a str) {
        match self {
            SteamAuth::Key(k) => ("key", k),
            SteamAuth::Token(t) => ("access_token", t),
        }
    }
}

pub async fn owned_games(client: &reqwest::Client, auth: SteamAuth<'_>, steam_id: &str) -> Result<Vec<OwnedGame>> {
    let r: Envelope<OwnedGamesResponse> = get_json(
        client,
        &format!("{API}/IPlayerService/GetOwnedGames/v1/"),
        &[
            auth.param(),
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
        })
        .collect())
}

#[derive(Deserialize)]
struct VanityResponse {
    success: u8,
    steamid: Option<String>,
}

/// Accepts a SteamID64, a profile URL (`/profiles/<id>` or `/id/<name>`) or a custom URL name.
pub async fn resolve_steam_id(client: &reqwest::Client, key: &str, input: &str) -> Result<String> {
    let input = input.trim().trim_end_matches('/');
    if input.is_empty() {
        return Err("Enter your SteamID64 or profile URL".into());
    }
    if let Some(id) = parse_steam_id64(input) {
        return Ok(id);
    }
    if let Some(rest) = input.split("/profiles/").nth(1) {
        return parse_steam_id64(rest.split('/').next().unwrap_or(""))
            .ok_or_else(|| Error("That profile URL doesn't contain a valid SteamID64".into()));
    }
    let vanity = input.split("/id/").nth(1).map(|s| s.split('/').next().unwrap_or("")).unwrap_or(input);
    let r: Envelope<VanityResponse> =
        get_json(client, &format!("{API}/ISteamUser/ResolveVanityURL/v1/"), &[("key", key), ("vanityurl", vanity)]).await?;
    match (r.response.success, r.response.steamid) {
        (1, Some(id)) => Ok(id),
        _ => Err(format!("Couldn't find a Steam profile called \"{vanity}\"").into()),
    }
}

fn parse_steam_id64(s: &str) -> Option<String> {
    (s.len() == 17 && s.starts_with("7656") && s.chars().all(|c| c.is_ascii_digit())).then(|| s.to_string())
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
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------- art ----------

/// Portrait art Steam has already cached locally (`librarycache/<appid>/[<hash>/]library_600x900.jpg`).
pub fn local_portrait(root: &Path, appid: &str) -> Option<PathBuf> {
    let cache = root.join("appcache").join("librarycache");
    let legacy = cache.join(format!("{appid}_library_600x900.jpg"));
    if legacy.is_file() {
        return Some(legacy);
    }
    let dir = cache.join(appid);
    for name in ["library_600x900.jpg", "library_capsule.jpg"] {
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        // Newer Steam versions put updated art in a hash-named subfolder.
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let p = e.path().join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// Steam store app type for a game (`EStoreAppType`). Others: 1 demo, 4 DLC, 6 software, 11 music, 12 beta/playtest, 13 tool…
pub const APP_TYPE_GAME: i64 = 0;

/// Names that mark test builds, servers and other non-games even when Steam calls them a game.
fn looks_like_non_game(name: &str) -> bool {
    let n = normalize_title(name);
    let words: Vec<&str> = n.split(' ').collect();
    let has = |w: &str| words.contains(&w);
    has("demo")
        || has("playtest")
        || has("staging")
        || has("unstable")
        || has("sdk")
        || has("soundtrack")
        || n.contains("test server")
        || n.contains("dedicated server")
        || n.contains("public test")
        || words.last() == Some(&"beta")
        || words.last() == Some(&"test")
}

/// Whether an app belongs in the library. `app_type` is `Some(None)` when Steam doesn't list it
/// (delisted games are kept unless their name gives them away), `None` when we couldn't check.
pub fn is_game(appid: u32, name: &str, app_type: Option<Option<i64>>) -> bool {
    if is_tool(appid, name) || looks_like_non_game(name) {
        return false;
    }
    match app_type {
        Some(Some(t)) => t == APP_TYPE_GAME,
        Some(None) | None => true,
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
struct PlayerStatsEnvelope {
    playerstats: PlayerStats,
}

#[derive(Deserialize)]
struct PlayerStats {
    #[serde(default)]
    achievements: Vec<PlayerAchievement>,
}

#[derive(Deserialize)]
struct PlayerAchievement {
    achieved: u8,
}

/// (unlocked, total) achievements. `Ok((0, 0))` for games without achievements.
pub async fn achievements(client: &reqwest::Client, key: &str, steam_id: &str, appid: &str) -> Result<(i64, i64)> {
    let resp = client
        .get(format!("{API}/ISteamUserStats/GetPlayerAchievements/v1/"))
        .query(&[("key", key), ("steamid", steam_id), ("appid", appid)])
        .send()
        .await
        .map_err(|e| Error(e.to_string()))?;
    // Games without stats answer 400 "Requested app has no stats".
    if resp.status().as_u16() == 400 {
        return Ok((0, 0));
    }
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()).into());
    }
    let stats: PlayerStatsEnvelope = resp.json().await.map_err(|e| Error(e.to_string()))?;
    let list = stats.playerstats.achievements;
    Ok((list.iter().filter(|a| a.achieved == 1).count() as i64, list.len() as i64))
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
}

/// Exact portrait URLs from the store API. Newer games keep art under hashed paths that
/// [`portrait_urls`] can't guess.
pub async fn store_portrait_urls(client: &reqwest::Client, appid: &str) -> Vec<String> {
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
    let Some(format) = assets.asset_url_format else { return Vec::new() };
    [assets.library_capsule_2x, assets.library_capsule]
        .into_iter()
        .flatten()
        .map(|file| format!("https://shared.akamai.steamstatic.com/store_item_assets/{}", format.replace("${FILENAME}", &file)))
        .collect()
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
    fn steam_id_parsing() {
        assert_eq!(parse_steam_id64("76561198000000000").as_deref(), Some("76561198000000000"));
        assert!(parse_steam_id64("1234").is_none());
        assert!(is_tool(228980, "Steamworks Common Redistributables"));
        assert!(is_tool(1, "Proton 9.0"));
        assert!(!is_tool(620, "Portal 2"));
    }

    #[test]
    fn game_filter() {
        assert!(is_game(620, "Portal 2", Some(Some(0))));
        assert!(!is_game(431960, "Wallpaper Engine", Some(Some(6))));
        assert!(!is_game(3780860, "Hell Let Loose Vietnam: Playtest", Some(Some(12))));
        assert!(!is_game(367540, "Starbound - Unstable", Some(None)));
        assert!(!is_game(700580, "Rust - Staging Branch", Some(None)));
        assert!(!is_game(1836200, "Fallout 76 Public Test Server", None));
        assert!(!is_game(436820, "Waltz of the Wizard (Legacy demo)", Some(Some(0))));
        assert!(!is_game(457550, "Bigscreen Beta", Some(Some(0))));
        // Delisted games stay; unknown (network error) stays.
        assert!(is_game(12345, "Some Delisted Classic", Some(None)));
        assert!(is_game(4000, "Garry's Mod", None));
        assert!(is_game(1, "Beta Decay Adventures", Some(Some(0))));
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

    /// Hits the real Web API. Run with STEAM_KEY and STEAM_ID set: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fetch_owned_games() {
        let (Ok(key), Ok(id)) = (std::env::var("STEAM_KEY"), std::env::var("STEAM_ID")) else {
            println!("STEAM_KEY / STEAM_ID not set, skipping");
            return;
        };
        let rt = tauri::async_runtime::block_on(async {
            let client = reqwest::Client::new();
            let id = resolve_steam_id(&client, &key, &id).await.unwrap();
            owned_games(&client, SteamAuth::Key(&key), &id).await
        });
        let games = rt.unwrap();
        println!("{} owned games", games.len());
        for g in games.iter().take(5) {
            println!("  {} {} {} min", g.appid, g.name, g.playtime_minutes);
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
