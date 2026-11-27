//! Battle.net: sign-in on Blizzard's own account page; the login session (cookies) then reads
//! "Games & subscriptions" and classic games from account.battle.net (the route Playnite uses).
//! Installed games come from the Battle.net agent's product database, which also holds the
//! product code Battle.net needs to launch each game, so nothing here is game-specific.

use crate::error::{Error, Result};
use crate::secrets;
use crate::stores::login_window::{self, Extras, OnRedirect};
use crate::stores::web_session::Cookies;
use crate::stores::{steam::normalize_title, Install, StoreEntry};
use serde_json::Value;
use tauri::{AppHandle, Url};

const ACCOUNT: &str = "https://account.battle.net";
/// Visiting this renews the account site's session from the longer-lived Battle.net login.
const RENEW: &str = "https://account.battle.net/oauth2/authorization/account-settings";
const GAMES: &str = "https://account.battle.net/api/games-and-subs";
const CLASSIC: &str = "https://account.battle.net/api/classic-games";
const OAUTH: &str = "https://oauth.battle.net/oauth/authorize";
/// Regional login servers; renewal is redirected to the one for your region.
const LOGIN_SERVERS: &[&str] = &[
    "https://eu.account.battle.net/login/",
    "https://us.account.battle.net/login/",
    "https://kr.account.battle.net/login/",
    "https://tw.account.battle.net/login/",
    "https://account.battle.net/login/",
];
pub const ACCOUNT_SETTING: &str = "battlenet_account";
const EXPIRED: &str = "Battle.net sign-in expired. Sign in to Battle.net again in Settings.";

// ---------- sign-in ----------

pub async fn sign_in(app: &AppHandle) -> Result<()> {
    let redirect = login_window::sign_in_with(
        app,
        "battlenet-login",
        "Sign in to Battle.net",
        RENEW,
        // Done once the account site itself shows (not its login/OAuth steps).
        |u: &Url| {
            let p = u.path();
            u.host_str() == Some("account.battle.net") && !p.starts_with("/oauth2") && !p.contains("login") && !p.starts_with("/api")
        },
        OnRedirect::Load,
        Extras {
            // The long-lived "stay signed in" cookie lives on the regional login server that
            // renewal is sent to, so keep those too.
            cookie_urls: [GAMES, OAUTH].iter().copied().chain(LOGIN_SERVERS.iter().copied()).map(String::from).collect(),
            ..Default::default()
        },
    )
    .await?;
    let mut cookies = Cookies::from_pairs(redirect.cookies);
    // Check it works before keeping it.
    fetch(&mut cookies, GAMES).await.map_err(|_| Error("Battle.net didn't finish the sign-in. Try again.".into()))?;
    cookies.save(secrets::BATTLENET_SESSION)
}

pub fn is_signed_in() -> Result<bool> {
    Ok(secrets::get(secrets::BATTLENET_SESSION)?.is_some())
}

pub fn sign_out() -> Result<()> {
    secrets::delete(secrets::BATTLENET_SESSION)
}

/// GETs an account API as JSON, renewing the account session once if it ran out.
async fn fetch(cookies: &mut Cookies, url: &str) -> Result<Value> {
    let (client, jar) = cookies.client()?;
    let get = |url: &str| {
        let client = client.clone();
        let url = url.to_string();
        async move {
            let resp = client
                .get(&url)
                .header(reqwest::header::ACCEPT, "application/json")
                .header(reqwest::header::REFERER, format!("{ACCOUNT}/"))
                .send()
                .await
                .map_err(|e| Error(format!("Couldn't reach Battle.net: {e}")))?;
            if !resp.status().is_success() {
                return Err(Error(EXPIRED.into()));
            }
            resp.json::<Value>().await.map_err(|_| Error(EXPIRED.into()))
        }
    };
    let v = match get(url).await {
        Ok(v) => v,
        Err(_) => {
            let _ = client.get(RENEW).send().await;
            get(url).await?
        }
    };
    cookies.update_from(&jar);
    Ok(v)
}

// ---------- library ----------

#[derive(Debug, Clone, PartialEq)]
pub struct OwnedGame {
    pub id: String,
    pub title: String,
}

/// Games on the account (modern and classic). `None` when not signed in.
pub async fn owned_games() -> Result<Option<Vec<OwnedGame>>> {
    let Some(mut cookies) = Cookies::load(secrets::BATTLENET_SESSION)? else { return Ok(None) };
    let games = fetch(&mut cookies, GAMES).await?;
    // Classic games are a bonus; their absence never fails the sync.
    let classic = fetch(&mut cookies, CLASSIC).await.unwrap_or(Value::Null);
    cookies.save(secrets::BATTLENET_SESSION)?;
    Ok(Some(parse_owned(&games, &classic)))
}

fn parse_owned(games: &Value, classic: &Value) -> Vec<OwnedGame> {
    let mut out: Vec<OwnedGame> = Vec::new();
    let mut push = |id: String, title: &str| {
        let title = title.trim();
        if !title.is_empty() && !out.iter().any(|g| g.id == id || normalize_title(&g.title) == normalize_title(title)) {
            out.push(OwnedGame { id, title: title.to_string() });
        }
    };
    // One game can have several game accounts (regions); one card each title.
    for a in games.get("gameAccounts").and_then(Value::as_array).into_iter().flatten() {
        let Some(title) = a.get("localizedGameName").and_then(Value::as_str) else { continue };
        let id = a.get("titleId").map(|t| t.to_string().trim_matches('"').to_string()).filter(|t| t != "null");
        push(id.unwrap_or_else(|| normalize_title(title)), title);
    }
    for c in classic.get("classicGames").and_then(Value::as_array).into_iter().flatten() {
        let Some(title) = c.get("localizedGameName").and_then(Value::as_str) else { continue };
        push(format!("classic-{}", normalize_title(title).replace(' ', "-")), title);
    }
    out
}

// ---------- installed games ----------

pub struct Installed {
    /// Battle.net's internal id ("prometheus"), used in uninstall entries.
    pub uid: String,
    /// The product code Battle.net launches by ("Pro").
    pub code: String,
    pub name: String,
    pub install: Install,
}

fn product_db() -> std::path::PathBuf {
    let program_data = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    std::path::Path::new(&program_data).join(r"Battle.net\Agent\product.db")
}

/// Installed games from the agent's product database, named from their uninstall entries.
pub fn installed() -> Vec<Installed> {
    let Ok(bytes) = std::fs::read(product_db()) else { return Vec::new() };
    let entries = crate::stores::uninstall_entries();
    parse_product_db(&bytes)
        .into_iter()
        .filter(|(uid, code, path)| {
            !code.is_empty() && !matches!(uid.as_str(), "agent" | "battle.net" | "bna") && std::path::Path::new(path).is_dir()
        })
        .filter_map(|(uid, code, path)| {
            let tag = format!("--uid={uid}");
            let name = entries
                .iter()
                .find(|e| e.uninstall_string.as_deref().is_some_and(|u| u.split_whitespace().any(|w| w.trim_matches('"') == tag)))
                .map(|e| e.display_name.clone())?;
            Some(Installed { uid, code, name, install: Install { path: path.replace('/', "\\"), exe: None, args: None } })
        })
        .collect()
}

/// (uid, product code, install path) for each product in product.db (protobuf:
/// repeated field 1 = { 1: uid, 2: product code, 3: { 1: install path } }).
fn parse_product_db(bytes: &[u8]) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for (field, value) in proto_fields(bytes) {
        if field != 1 {
            continue;
        }
        let (mut uid, mut code, mut path) = (String::new(), String::new(), String::new());
        for (f, v) in proto_fields(value) {
            match f {
                1 => uid = String::from_utf8_lossy(v).into_owned(),
                2 => code = String::from_utf8_lossy(v).into_owned(),
                3 => {
                    if let Some((_, p)) = proto_fields(v).into_iter().find(|(f, _)| *f == 1) {
                        path = String::from_utf8_lossy(p).into_owned();
                    }
                }
                _ => {}
            }
        }
        out.push((uid, code, path));
    }
    out
}

/// The length-delimited fields of a protobuf message (other wire types are skipped).
fn proto_fields(mut b: &[u8]) -> Vec<(u64, &[u8])> {
    fn varint(b: &mut &[u8]) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = b.split_first()?;
            *b = rest;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    let mut out = Vec::new();
    while !b.is_empty() {
        let Some(key) = varint(&mut b) else { break };
        match key & 7 {
            0 => {
                if varint(&mut b).is_none() {
                    break;
                }
            }
            1 => b = b.get(8..).unwrap_or_default(),
            5 => b = b.get(4..).unwrap_or_default(),
            2 => {
                let Some(len) = varint(&mut b) else { break };
                let Some(value) = b.get(..len as usize) else { break };
                out.push((key >> 3, value));
                b = &b[len as usize..];
            }
            _ => break,
        }
    }
    out
}

/// Battle.net's own program, if installed.
pub fn client_exe() -> Option<std::path::PathBuf> {
    let from_registry = crate::stores::uninstall_entries()
        .into_iter()
        .filter(|e| e.display_name == "Battle.net")
        .filter_map(|e| e.install_location)
        .map(|d| std::path::Path::new(&d).join("Battle.net.exe"));
    from_registry
        .chain(std::iter::once(std::path::PathBuf::from(r"C:\Program Files (x86)\Battle.net\Battle.net.exe")))
        .find(|p| p.is_file())
}

/// Stored as the source's launch URI; [`crate::launcher`] turns it into a Battle.net launch.
pub fn launch_uri(code: &str) -> String {
    format!("battlenet://{code}")
}

/// The product code back from [`launch_uri`].
pub fn code_from_uri(uri: &str) -> Option<&str> {
    uri.strip_prefix("battlenet://").filter(|c| !c.is_empty())
}

/// Where "Install" sends the user: the Battle.net app, or its download page.
pub fn install_uri() -> Option<String> {
    client_exe().is_none().then(|| "https://download.battle.net/".into())
}

/// Owned games plus installed ones (matched by title; unmatched get their own entry).
pub fn entries(owned: &[OwnedGame], installed: Vec<Installed>) -> Vec<StoreEntry> {
    let mut out: Vec<StoreEntry> = owned
        .iter()
        .map(|g| StoreEntry {
            id: g.id.clone(),
            title: g.title.clone(),
            installed: None,
            playtime_minutes: None,
            last_played: None,
            launch_uri: None,
            art_url: None,
            variant_of: None,
        })
        .collect();
    for i in installed {
        let key = normalize_title(&i.name);
        match out.iter_mut().find(|e| e.installed.is_none() && normalize_title(&e.title) == key) {
            Some(e) => {
                e.installed = Some(i.install);
                e.launch_uri = Some(launch_uri(&i.code));
            }
            None => out.push(StoreEntry {
                id: format!("install-{}", i.uid),
                title: i.name,
                installed: Some(i.install),
                playtime_minutes: None,
                last_played: None,
                launch_uri: Some(launch_uri(&i.code)),
                art_url: None,
                variant_of: None,
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(n: u64, value: &[u8]) -> Vec<u8> {
        let mut out = vec![((n << 3) | 2) as u8, value.len() as u8];
        out.extend_from_slice(value);
        out
    }

    #[test]
    fn reads_product_db() {
        let settings = field(1, b"C:/Games/Overwatch");
        let mut install = field(1, b"prometheus");
        install.extend(field(2, b"Pro"));
        install.extend([0x20, 0x05]); // a varint field that must be skipped
        install.extend(field(3, &settings));
        let mut db = field(1, &install);
        db.extend(field(1, &[field(1, b"agent"), field(2, b"")].concat()));
        let products = parse_product_db(&db);
        assert_eq!(products[0], ("prometheus".into(), "Pro".into(), "C:/Games/Overwatch".into()));
        assert_eq!(products[1].0, "agent");
    }

    #[test]
    fn parses_account_games() {
        let games: Value = serde_json::from_str(
            r#"{"gameAccounts":[
                {"titleId":5272175,"localizedGameName":"Overwatch® 2","gameAccountRegion":"EU"},
                {"titleId":5272175,"localizedGameName":"Overwatch® 2","gameAccountRegion":"US"},
                {"titleId":1146311730,"localizedGameName":"Diablo® IV"}]}"#,
        )
        .unwrap();
        let classic: Value = serde_json::from_str(r#"{"classicGames":[{"localizedGameName":"Diablo II"}]}"#).unwrap();
        let owned = parse_owned(&games, &classic);
        assert_eq!(owned.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), vec!["5272175", "1146311730", "classic-diablo-ii"]);

        let installed = vec![Installed {
            uid: "prometheus".into(),
            code: "Pro".into(),
            name: "Overwatch 2".into(),
            install: Install { path: "C:\\OW".into(), exe: None, args: None },
        }];
        let e = entries(&owned, installed);
        assert_eq!(e[0].launch_uri.as_deref(), Some("battlenet://Pro"));
        assert_eq!(code_from_uri("battlenet://Pro"), Some("Pro"));
        assert_eq!(e.len(), 3);
    }
}

#[cfg(test)]
mod live {
    /// Why renewing fails: follows the renewal redirects by hand, printing status and host/path only
    /// (never cookies or query strings): `cargo test battlenet_renew_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn battlenet_renew_live() {
        use super::*;
        tauri::async_runtime::block_on(async {
            let cookies = Cookies::load(secrets::BATTLENET_SESSION).unwrap().expect("not signed in");
            for (url, header) in &cookies.0 {
                let names: Vec<&str> = header.split("; ").filter_map(|c| c.split('=').next()).collect();
                println!("stored for {url}: {names:?}");
            }
            let jar = std::sync::Arc::new(reqwest::cookie::Jar::default());
            for (url, header) in &cookies.0 {
                let root = url.parse::<Url>().unwrap().join("/").unwrap();
                for c in header.split("; ").filter(|c| c.contains('=')) {
                    jar.add_cookie_str(&format!("{c}; Path=/"), &root);
                }
            }
            let client = reqwest::Client::builder()
                .cookie_provider(jar)
                .user_agent(crate::stores::web_session::BROWSER_UA)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap();
            for start in [GAMES, RENEW] {
                let mut url: Url = start.parse().unwrap();
                println!("--- {start}");
                for _ in 0..10 {
                    let resp = client.get(url.clone()).header(reqwest::header::ACCEPT, "application/json, text/html").send().await.unwrap();
                    let status = resp.status();
                    let loc = resp.headers().get("location").and_then(|l| l.to_str().ok()).map(|l| url.join(l).unwrap());
                    println!("{status} {}{}", url.host_str().unwrap_or(""), url.path());
                    match loc {
                        Some(next) if status.is_redirection() => url = next,
                        _ => {
                            let body = resp.text().await.unwrap_or_default();
                            println!("  body: {}", &body.chars().take(160).collect::<String>().replace('\n', " "));
                            break;
                        }
                    }
                }
            }
        });
    }
}
