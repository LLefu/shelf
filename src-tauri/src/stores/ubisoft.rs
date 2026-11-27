//! Ubisoft Connect: sign-in on Ubisoft's own login page (the Ubisoft Club web app's ids, as GOG
//! Galaxy's Ubisoft plugin uses). The login page keeps its session in local storage, so a small
//! script hands it to Shelf when the login finishes. Owned games come from Ubisoft's GraphQL API;
//! installed games from the registry entries Ubisoft Connect writes. Games launch through
//! Ubisoft Connect.

use crate::error::{Error, Result};
use crate::secrets;
use crate::stores::login_window::{self, Extras, OnRedirect};
use crate::stores::web_session::BROWSER_UA;
use crate::stores::{steam::normalize_title, Install, StoreEntry};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Url};

/// The Ubisoft Club web app ids Lutris uses (the older ones GOG Galaxy used lost access to the games list).
const APP_ID: &str = "82b650c0-6cb3-40c0-9f41-25a53b62b206";
const GENOME_ID: &str = "42d07c95-9914-4450-8b38-267c4e462b21";
const SESSIONS: &str = "https://public-ubiservices.ubi.com/v3/profiles/sessions";
const GRAPHQL: &str = "https://public-ubiservices.ubi.com/v1/profiles/me/uplay/graphql";
pub const ACCOUNT_SETTING: &str = "ubisoft_account";
const EXPIRED: &str = "Ubisoft sign-in expired. Sign in to Ubisoft Connect again in Settings.";
/// Where the hand-off script sends the session; never actually loaded.
const HANDOFF_PATH: &str = "/shelf-signed-in";
/// Ubisoft tickets last about three hours; renew well before that.
const TICKET_TTL: i64 = 2 * 3600;
/// After this, a ticket can't be extended any more (only the "remember me" ticket helps).
const TICKET_LIFETIME: i64 = 3 * 3600 - 300;

/// When the login finishes, Ubisoft's page heads for its `nextUrl` (/ready, which no longer
/// exists). Shelf stops that navigation and runs this on the login page, whose local storage now
/// holds the session, to hand it over via a URL Shelf recognizes.
const HANDOFF_SCRIPT: &str = r#"(function () {
  var tries = 0;
  var timer = setInterval(function () {
    var login = localStorage.getItem("PRODloginData");
    if ((login && login.indexOf("ticket") >= 0) || ++tries > 60) {
      clearInterval(timer);
      var data = [login, localStorage.getItem("PRODrememberMe"), localStorage.getItem("PRODlastProfile")];
      location.replace("https://connect.ubisoft.com/shelf-signed-in?d=" + encodeURIComponent(JSON.stringify(data)));
    }
  }, 250);
})();"#;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Session {
    ticket: String,
    session_id: String,
    remember_me: Option<String>,
    issued_at: i64,
}

// ---------- sign-in ----------

/// Returns the Ubisoft account name, if known.
pub async fn sign_in(app: &AppHandle, client: &reqwest::Client) -> Result<Option<String>> {
    let start = format!(
        "https://connect.ubisoft.com/login?appId={APP_ID}&genomeId={GENOME_ID}&lang=en-US&nextUrl=https:%2F%2Fconnect.ubisoft.com%2Fready"
    );
    let redirect = login_window::sign_in_with(
        app,
        "ubisoft-login",
        "Sign in to Ubisoft Connect",
        &start,
        |u: &Url| u.host_str() == Some("connect.ubisoft.com") && u.path().starts_with(HANDOFF_PATH),
        OnRedirect::Block,
        Extras {
            intercept: Some((
                Box::new(|u: &Url| u.host_str() == Some("connect.ubisoft.com") && u.path().starts_with("/ready")),
                HANDOFF_SCRIPT.into(),
            )),
            ..Default::default()
        },
    )
    .await?;
    let data = redirect.url.query_pairs().find(|(k, _)| k == "d").map(|(_, v)| v.into_owned()).unwrap_or_default();
    let (mut session, name) = parse_handoff(&data).ok_or("Ubisoft didn't finish the sign-in. Try again.")?;
    // Check the session works by extending its ticket, keeping the one-time "remember me" ticket
    // for when it's needed.
    if refresh(client, &mut session, false).await.is_err() {
        return Err("Ubisoft didn't finish the sign-in. Try again.".into());
    }
    save(&session)?;
    Ok(name)
}

/// Reads the session from the hand-off: a JSON array of local-storage values, each JSON itself.
fn parse_handoff(data: &str) -> Option<(Session, Option<String>)> {
    let parts: Vec<Option<String>> = serde_json::from_str(data).ok()?;
    let objects: Vec<Value> = parts.iter().flatten().filter_map(|p| serde_json::from_str(p).ok()).collect();
    let find = |key: &str| objects.iter().find_map(|o| o.get(key).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_string));
    let session = Session {
        ticket: find("ticket")?,
        session_id: find("sessionId")?,
        remember_me: find("rememberMeTicket"),
        issued_at: crate::db::now(),
    };
    Some((session, find("nameOnPlatform")))
}

fn save(s: &Session) -> Result<()> {
    secrets::set(secrets::UBISOFT_SESSION, &serde_json::to_string(s).map_err(|e| Error(e.to_string()))?)
}

pub fn is_signed_in() -> Result<bool> {
    Ok(secrets::get(secrets::UBISOFT_SESSION)?.is_some())
}

pub fn sign_out() -> Result<()> {
    secrets::delete(secrets::UBISOFT_SESSION)
}

/// A new ticket: from the "remember me" ticket when there is one, else by extending the current one.
async fn refresh(client: &reqwest::Client, s: &mut Session, use_remember_me: bool) -> Result<()> {
    // Extending a still-valid ticket comes first. The "remember me" ticket is only for when the
    // ticket has expired (Shelf wasn't running): Ubisoft lets each one be used once.
    let mut attempts: Vec<(reqwest::Method, String)> = Vec::new();
    if crate::db::now() - s.issued_at < TICKET_LIFETIME {
        attempts.push((reqwest::Method::PUT, format!("Ubi_v1 t={}", s.ticket)));
    }
    if let (true, Some(rm)) = (use_remember_me, &s.remember_me) {
        attempts.push((reqwest::Method::POST, format!("rm_v1 t={rm}")));
    }
    for (method, auth) in attempts {
        let mut req = client
            .request(method.clone(), SESSIONS)
            .header(reqwest::header::AUTHORIZATION, auth)
            .header("Ubi-AppId", APP_ID)
            .header(reqwest::header::USER_AGENT, BROWSER_UA)
            .header(reqwest::header::ORIGIN, "https://connect.ubisoft.com")
            .header(reqwest::header::REFERER, "https://connect.ubisoft.com/");
        if method == reqwest::Method::POST {
            req = req.json(&json!({ "rememberMe": true }));
        } else {
            req = req.header("Ubi-SessionId", &s.session_id).json(&json!({}));
        }
        let Ok(resp) = req.send().await else { continue };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(v) = resp.json::<Value>().await else { continue };
        let get = |k: &str| v.get(k).and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string);
        if let (Some(ticket), Some(session_id)) = (get("ticket"), get("sessionId")) {
            s.ticket = ticket;
            s.session_id = session_id;
            if let Some(rm) = get("rememberMeTicket") {
                s.remember_me = Some(rm);
            }
            s.issued_at = crate::db::now();
            return Ok(());
        }
    }
    Err(EXPIRED.into())
}

/// The stored session, renewed when its ticket is getting old. `None` when not signed in.
async fn session(client: &reqwest::Client) -> Result<Option<Session>> {
    let Some(raw) = secrets::get(secrets::UBISOFT_SESSION)? else { return Ok(None) };
    let mut s: Session = serde_json::from_str(&raw).map_err(|_| Error(EXPIRED.into()))?;
    if crate::db::now() - s.issued_at > TICKET_TTL {
        refresh(client, &mut s, true).await?;
        save(&s)?;
    }
    Ok(Some(s))
}

// ---------- library ----------

const OWNED_QUERY: &str = "query AllGames { viewer { id ownedGames: games(filterBy: {isOwned: true}) { totalCount nodes { id spaceId name coverUrl viewer { meta { id ownedPlatformGroups { id name type } } } } } } }";

#[derive(Debug, Clone, PartialEq)]
pub struct OwnedGame {
    pub space_id: String,
    pub title: String,
    pub cover_url: Option<String>,
}

/// Games you own on PC through Ubisoft. `None` when not signed in.
pub async fn owned_games(client: &reqwest::Client) -> Result<Option<Vec<OwnedGame>>> {
    let Some(mut s) = session(client).await? else { return Ok(None) };
    let mut resp = query(client, &s).await?;
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        // Ticket ended early: renew once and retry.
        refresh(client, &mut s, true).await?;
        save(&s)?;
        resp = query(client, &s).await?;
    }
    if !resp.status().is_success() {
        return Err(format!("Ubisoft returned HTTP {}. Try signing in to Ubisoft Connect again.", resp.status().as_u16()).into());
    }
    let v: Value = resp.json().await.map_err(|e| Error(format!("Unexpected response from Ubisoft: {e}")))?;
    let nodes = v.pointer("/data/viewer/ownedGames/nodes").and_then(Value::as_array).ok_or("Unexpected response from Ubisoft")?;
    Ok(Some(parse_owned(nodes)))
}

async fn query(client: &reqwest::Client, s: &Session) -> Result<reqwest::Response> {
    client
        .post(GRAPHQL)
        .header(reqwest::header::AUTHORIZATION, format!("Ubi_v1 t={}", s.ticket))
        .header("Ubi-AppId", APP_ID)
        .header("Ubi-SessionId", &s.session_id)
        .header(reqwest::header::USER_AGENT, BROWSER_UA)
        .json(&json!({ "operationName": "AllGames", "variables": { "owned": true }, "query": OWNED_QUERY }))
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Ubisoft: {e}")))
}

/// Owned games that include a PC version (games without platform info are kept).
fn parse_owned(nodes: &[Value]) -> Vec<OwnedGame> {
    let mut out: Vec<OwnedGame> = Vec::new();
    for n in nodes {
        let (Some(space_id), Some(title)) = (n.get("spaceId").and_then(Value::as_str), n.get("name").and_then(Value::as_str)) else {
            continue;
        };
        let platforms = n.pointer("/viewer/meta/ownedPlatformGroups").filter(|p| !p.is_null() && p.as_array().is_none_or(|a| !a.is_empty()));
        if platforms.is_some_and(|p| !p.to_string().contains("\"PC\"")) {
            continue;
        }
        if title.trim().is_empty() || out.iter().any(|g| g.space_id == space_id) {
            continue;
        }
        let cover_url = n.get("coverUrl").and_then(Value::as_str).filter(|u| u.starts_with("http")).map(str::to_string);
        out.push(OwnedGame { space_id: space_id.to_string(), title: title.trim().to_string(), cover_url });
    }
    out
}

// ---------- installed games ----------

pub struct Installed {
    pub product_id: String,
    pub name: String,
    pub install: Install,
}

/// Games installed by Ubisoft Connect, named from their uninstall entries ("Uplay Install <id>").
pub fn installed() -> Vec<Installed> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;
        let Ok(installs) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs") else {
            return Vec::new();
        };
        let names = crate::stores::uninstall_entries();
        installs
            .enum_keys()
            .flatten()
            .filter_map(|id| {
                let dir: String = installs.open_subkey(&id).ok()?.get_value("InstallDir").ok()?;
                let dir = dir.replace('/', "\\").trim_end_matches('\\').to_string();
                if !std::path::Path::new(&dir).is_dir() {
                    return None;
                }
                let name = names
                    .iter()
                    .find(|e| e.key == format!("Uplay Install {id}"))
                    .map(|e| e.display_name.clone())
                    .or_else(|| std::path::Path::new(&dir).file_name().map(|f| f.to_string_lossy().into_owned()))?;
                Some(Installed { product_id: id, name, install: Install { path: dir, exe: None, args: None } })
            })
            .collect()
    }
    #[cfg(not(windows))]
    Vec::new()
}

pub fn launch_uri(product_id: &str) -> String {
    format!("uplay://launch/{product_id}/0")
}

fn connect_installed() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\WOW6432Node\Ubisoft\Launcher")
            .and_then(|k| k.get_value::<String, _>("InstallDir"))
            .is_ok_and(|p| std::path::Path::new(&p).is_dir())
    }
    #[cfg(not(windows))]
    false
}

/// Where "Install" sends the user: Ubisoft Connect, or its download page.
pub fn install_uri() -> String {
    if connect_installed() {
        "uplay://".into()
    } else {
        "https://www.ubisoft.com/en-us/ubisoft-connect".into()
    }
}

/// Owned games (by space id) plus installed ones (matched by title; unmatched get their own entry).
pub fn entries(owned: &[OwnedGame], installed: Vec<Installed>) -> Vec<StoreEntry> {
    let mut out: Vec<StoreEntry> = owned
        .iter()
        .map(|g| StoreEntry {
            id: g.space_id.clone(),
            title: g.title.clone(),
            installed: None,
            playtime_minutes: None,
            last_played: None,
            launch_uri: None,
            art_url: g.cover_url.clone(),
            variant_of: None,
        })
        .collect();
    for i in installed {
        let key = normalize_title(&i.name);
        match out.iter_mut().find(|e| e.installed.is_none() && normalize_title(&e.title) == key) {
            Some(e) => {
                e.installed = Some(i.install);
                e.launch_uri = Some(launch_uri(&i.product_id));
            }
            None => out.push(StoreEntry {
                id: format!("install-{}", i.product_id),
                title: i.name,
                installed: Some(i.install),
                playtime_minutes: None,
                last_played: None,
                launch_uri: Some(launch_uri(&i.product_id)),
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

    #[test]
    fn reads_the_handoff() {
        let login = r#"{"ticket":"T","sessionId":"S","userId":"U","nameOnPlatform":"Tommy"}"#;
        let remember = r#"{"rememberMeTicket":"R"}"#;
        let data = serde_json::to_string(&vec![Some(login), Some(remember), None]).unwrap();
        let (s, name) = parse_handoff(&data).unwrap();
        assert_eq!((s.ticket.as_str(), s.session_id.as_str(), s.remember_me.as_deref()), ("T", "S", Some("R")));
        assert_eq!(name.as_deref(), Some("Tommy"));
        assert!(parse_handoff(r#"[null,null,null]"#).is_none());
    }

    #[test]
    fn keeps_pc_games_and_merges_installs() {
        let nodes: Vec<Value> = serde_json::from_str(
            r#"[{"spaceId":"a","name":"Far Cry® 5","viewer":{"meta":{"ownedPlatformGroups":[{"id":"1","name":"PC","type":"PC"}]}}},
                {"spaceId":"b","name":"Console Only","viewer":{"meta":{"ownedPlatformGroups":[{"id":"2","name":"PS4","type":"PS4"}]}}},
                {"spaceId":"c","name":"No Platform Info","viewer":null},
                {"spaceId":"a","name":"Far Cry® 5"}]"#,
        )
        .unwrap();
        let owned = parse_owned(&nodes);
        assert_eq!(owned.iter().map(|g| g.space_id.as_str()).collect::<Vec<_>>(), vec!["a", "c"]);

        let installed = vec![
            Installed { product_id: "4311".into(), name: "Far Cry 5".into(), install: Install { path: "C:\\FC5".into(), exe: None, args: None } },
            Installed { product_id: "99".into(), name: "Trackmania".into(), install: Install { path: "C:\\TM".into(), exe: None, args: None } },
        ];
        let e = entries(&owned, installed);
        assert_eq!(e[0].launch_uri.as_deref(), Some("uplay://launch/4311/0"));
        assert!(e[0].installed.is_some() && e[1].installed.is_none());
        assert_eq!((e[2].id.as_str(), e[2].title.as_str()), ("install-99", "Trackmania"));
    }
}

#[cfg(test)]
mod live {
    /// Why the owned-games request fails (prints Ubisoft's reply, never the tickets):
    /// `cargo test ubisoft_owned_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn ubisoft_owned_live() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            let s = super::session(&c).await.unwrap().expect("not signed in");
            println!("remember_me: {}, ticket age: {}s", s.remember_me.is_some(), crate::db::now() - s.issued_at);
            let resp = super::query(&c, &s).await.unwrap();
            let status = resp.status();
            let headers: Vec<String> = resp.headers().iter().filter(|(k, _)| !k.as_str().contains("cookie")).map(|(k, v)| format!("{k}: {v:?}")).collect();
            let body = resp.text().await.unwrap();
            println!("status {status}\n{}\nbody: {}", headers.join("\n"), &body[..body.len().min(800)]);
        });
    }

    /// Checks the overnight case: renews twice with the "remember me" ticket only (as if the ticket
    /// had expired), through Shelf's own code, saving each time. Prints no tickets:
    /// `cargo test ubisoft_remember_me_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn ubisoft_remember_me_live() {
        use super::*;
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            for round in 1..=2 {
                let raw = secrets::get(secrets::UBISOFT_SESSION).unwrap().expect("not signed in");
                let mut s: Session = serde_json::from_str(&raw).unwrap();
                let old_rm = s.remember_me.clone();
                s.issued_at = 0; // pretend the ticket expired overnight
                match refresh(&c, &mut s, true).await {
                    Ok(()) => {
                        save(&s).unwrap();
                        println!("round {round}: renewed; got a new remember-me ticket: {}", s.remember_me != old_rm);
                    }
                    Err(e) => println!("round {round}: FAILED: {e}"),
                }
            }
        });
    }

    /// Why renewing fails: tries both renewal methods with the stored session and prints Ubisoft's
    /// reply for failures only (a successful reply holds tickets):
    /// `cargo test ubisoft_renew_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn ubisoft_renew_live() {
        use super::*;
        tauri::async_runtime::block_on(async {
            let raw = secrets::get(secrets::UBISOFT_SESSION).unwrap().expect("not signed in");
            let s: Session = serde_json::from_str(&raw).unwrap();
            println!("remember_me: {}, ticket age: {} h", s.remember_me.is_some(), (crate::db::now() - s.issued_at) / 3600);
            let c = reqwest::Client::new();
            let mut tries = vec![];
            if let Some(rm) = &s.remember_me {
                tries.push(("rememberMe POST", reqwest::Method::POST, format!("rm_v1 t={rm}")));
            }
            tries.push(("ticket PUT", reqwest::Method::PUT, format!("Ubi_v1 t={}", s.ticket)));
            for (label, method, auth) in tries {
                for app_id in [APP_ID, "b8fde481-327d-4031-85ce-7c10a202a700"] {
                    let mut req = c
                        .request(method.clone(), SESSIONS)
                        .header(reqwest::header::AUTHORIZATION, &auth)
                        .header("Ubi-AppId", app_id)
                        .header(reqwest::header::USER_AGENT, BROWSER_UA)
                        .header(reqwest::header::ORIGIN, "https://connect.ubisoft.com")
                        .header(reqwest::header::REFERER, "https://connect.ubisoft.com/");
                    req = if method == reqwest::Method::POST {
                        req.json(&json!({ "rememberMe": true }))
                    } else {
                        req.header("Ubi-SessionId", &s.session_id).json(&json!({}))
                    };
                    let resp = req.send().await.unwrap();
                    let status = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    if status.is_success() {
                        println!("{label} with app {app_id}: {status} OK (has rememberMeTicket: {})", body.contains("rememberMeTicket"));
                    } else {
                        println!("{label} with app {app_id}: {status} {}", &body[..body.len().min(300)]);
                    }
                }
            }
        });
    }
}
