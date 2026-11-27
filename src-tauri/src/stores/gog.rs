//! GOG: sign-in through GOG's OAuth page (GOG Galaxy's public client, as Heroic/Playnite use),
//! owned games from the account, titles + box art from GOG's public catalog API, and installed
//! games from the registry entries GOG Galaxy / the offline installers write.

use crate::error::{Error, Result};
use crate::secrets;
use crate::stores::login_window::{self, OnRedirect};
use crate::stores::{Install, StoreEntry};
use serde::Deserialize;
use tauri::{AppHandle, Url};

const CLIENT_ID: &str = "46899977096215655";
const CLIENT_SECRET: &str = "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const REDIRECT: &str = "https://embed.gog.com/on_login_success?origin=client";
pub const USER_SETTING: &str = "gog_user";

// ---------- sign-in ----------

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: i64,
    refresh_token: String,
    #[serde(default)]
    user_id: Option<String>,
}

pub async fn sign_in(app: &AppHandle, client: &reqwest::Client) -> Result<String> {
    let start = format!(
        "https://auth.gog.com/auth?client_id={CLIENT_ID}&redirect_uri={}&response_type=code&layout=client2",
        urlencode(REDIRECT)
    );
    let redirect = login_window::sign_in(
        app,
        "gog-login",
        "Sign in to GOG",
        &start,
        |u: &Url| u.host_str() == Some("embed.gog.com") && u.path().starts_with("/on_login_success"),
        OnRedirect::Block,
    )
    .await?;
    let code = redirect
        .url
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.into_owned())
        .ok_or("GOG didn't return a sign-in code")?;
    let t = token(client, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", REDIRECT)]).await?;
    store(&t)?;
    Ok(t.user_id.unwrap_or_default())
}

async fn token(client: &reqwest::Client, params: &[(&str, &str)]) -> Result<TokenResponse> {
    let mut q = vec![("client_id", CLIENT_ID), ("client_secret", CLIENT_SECRET)];
    q.extend_from_slice(params);
    let resp = client.get("https://auth.gog.com/token").query(&q).send().await.map_err(|e| Error(format!("Couldn't reach GOG: {e}")))?;
    if !resp.status().is_success() {
        return Err("GOG sign-in failed. Sign in to GOG again in Settings.".into());
    }
    resp.json().await.map_err(|e| Error(format!("Unexpected response from GOG: {e}")))
}

fn store(t: &TokenResponse) -> Result<()> {
    secrets::set(secrets::GOG_REFRESH_TOKEN, &t.refresh_token)?;
    let expires = crate::db::now() + t.expires_in.max(60);
    secrets::set(secrets::GOG_ACCESS_TOKEN, &format!("{expires}|{}", t.access_token))
}

pub fn is_signed_in() -> Result<bool> {
    Ok(secrets::get(secrets::GOG_REFRESH_TOKEN)?.is_some())
}

pub fn sign_out() -> Result<()> {
    secrets::delete(secrets::GOG_ACCESS_TOKEN)?;
    secrets::delete(secrets::GOG_REFRESH_TOKEN)
}

/// A valid access token (refreshed when needed), or `None` when not signed in.
async fn access_token(client: &reqwest::Client) -> Result<Option<String>> {
    if let Some(stored) = secrets::get(secrets::GOG_ACCESS_TOKEN)? {
        if let Some((exp, token)) = stored.split_once('|') {
            if exp.parse::<i64>().is_ok_and(|e| e > crate::db::now() + 60) {
                return Ok(Some(token.to_string()));
            }
        }
    }
    let Some(refresh) = secrets::get(secrets::GOG_REFRESH_TOKEN)? else { return Ok(None) };
    let t = token(client, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await?;
    store(&t)?;
    Ok(Some(t.access_token))
}

// ---------- library ----------

#[derive(Deserialize)]
struct Owned {
    #[serde(default)]
    owned: Vec<u64>,
}

/// Owned product ids (games, DLC and packs mixed; filter with [`product_info`]). `None` when not signed in.
pub async fn owned_ids(client: &reqwest::Client) -> Result<Option<Vec<u64>>> {
    let Some(token) = access_token(client).await? else { return Ok(None) };
    let resp = client
        .get("https://embed.gog.com/user/data/games")
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach GOG: {e}")))?;
    if !resp.status().is_success() {
        return Err(format!("GOG returned HTTP {}. Try signing in to GOG again.", resp.status().as_u16()).into());
    }
    let owned: Owned = resp.json().await.map_err(|e| Error(format!("Unexpected response from GOG: {e}")))?;
    Ok(Some(owned.owned))
}

#[derive(Deserialize)]
struct V2Game {
    #[serde(rename = "_embedded")]
    embedded: Option<V2Embedded>,
    #[serde(rename = "_links")]
    links: Option<V2Links>,
}

#[derive(Deserialize)]
struct V2Embedded {
    product: Option<V2Product>,
    #[serde(rename = "productType")]
    product_type: Option<String>,
}

#[derive(Deserialize)]
struct V2Product {
    title: String,
}

#[derive(Deserialize)]
struct V2Links {
    #[serde(rename = "boxArtImage")]
    box_art: Option<Href>,
}

#[derive(Deserialize)]
struct Href {
    href: String,
}

/// Catalog info for one product: (title, is a game, portrait box art).
/// `Ok(None)` when GOG doesn't know the id (delisted products).
pub async fn product_info(client: &reqwest::Client, id: u64) -> Result<Option<(String, bool, Option<String>)>> {
    let resp = client
        .get(format!("https://api.gog.com/v2/games/{id}"))
        .query(&[("locale", "en-US")])
        .send()
        .await
        .map_err(|e| Error(e.to_string()))?;
    if resp.status().as_u16() == 404 {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(format!("GOG catalog returned HTTP {}", resp.status().as_u16()).into());
    }
    let g: V2Game = resp.json().await.map_err(|e| Error(e.to_string()))?;
    let Some(embedded) = g.embedded else { return Ok(None) };
    let Some(product) = embedded.product else { return Ok(None) };
    let is_game = embedded.product_type.as_deref() == Some("GAME");
    Ok(Some((product.title, is_game, g.links.and_then(|l| l.box_art).map(|b| b.href))))
}

/// What GOG's catalog says about a game, for its detail page.
pub struct ProductDetails {
    pub description: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    /// e.g. "26 Oct, 2007" (the same style as Steam's).
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    /// Wide background art.
    pub background_url: Option<String>,
}

/// Catalog details of a product (public, no sign-in). `None` when GOG doesn't know it.
pub async fn product_details(client: &reqwest::Client, id: &str) -> Option<ProductDetails> {
    let resp = client.get(format!("https://api.gog.com/v2/games/{id}")).query(&[("locale", "en-US")]).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let g: serde_json::Value = resp.json().await.ok()?;
    let e = &g["_embedded"];
    let names = |v: &serde_json::Value| -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()).unwrap_or_default()
    };
    let description = g["description"]
        .as_str()
        .or(g["overview"].as_str())
        .map(|html| first_paragraphs(&crate::stores::html_to_text(html), 600))
        .filter(|s| !s.is_empty());
    let publishers = match names(&e["publishers"]) {
        p if !p.is_empty() => p,
        _ => e["publisher"]["name"].as_str().map(|p| vec![p.to_string()]).unwrap_or_default(),
    };
    Some(ProductDetails {
        description,
        developers: names(&e["developers"]),
        publishers,
        release_date: e["product"]["globalReleaseDate"].as_str().and_then(format_date),
        // Top-level tags are the genres ("Role-playing", "Action"…).
        genres: e["tags"]
            .as_array()
            .map(|a| a.iter().filter(|t| t["level"].as_i64() == Some(1)).filter_map(|t| t["name"].as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        background_url: ["galaxyBackgroundImage", "backgroundImage"]
            .iter()
            .find_map(|k| g["_links"][k]["href"].as_str().map(str::to_string)),
    })
}

/// Whole paragraphs from the start of `text`, stopping once `max` characters are reached
/// (always at least the first paragraph).
fn first_paragraphs(text: &str, max: usize) -> String {
    let mut out = String::new();
    for para in text.split("\n\n") {
        if !out.is_empty() && out.chars().count() + para.chars().count() > max {
            break;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(para);
    }
    out
}

/// "2007-10-26T00:00:00+02:00" -> "26 Oct, 2007".
fn format_date(iso: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = iso.get(..10)?.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?.parse::<usize>().ok()?, parts.next()?.parse::<u32>().ok()?);
    Some(format!("{d} {}, {y}", MONTHS.get(m.checked_sub(1)?)?))
}

// ---------- installed games ----------

/// Installed GOG games from the registry. DLC entries (no executable of their own) are skipped.
pub fn installed() -> Vec<(String, String, Install)> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;
        let Ok(games) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\GOG.com\Games") else {
            return Vec::new();
        };
        games
            .enum_keys()
            .flatten()
            .filter_map(|k| {
                let key = games.open_subkey(&k).ok()?;
                let get = |n: &str| key.get_value::<String, _>(n).ok().filter(|v| !v.trim().is_empty());
                let id = get("gameID")?;
                let exe = get("exe")?;
                if !std::path::Path::new(&exe).is_file() {
                    return None;
                }
                let path = get("path").unwrap_or_default();
                Some((
                    id,
                    get("gameName").unwrap_or_default(),
                    Install { path: get("workingDir").unwrap_or(path), exe: Some(exe), args: get("launchParam") },
                ))
            })
            .collect()
    }
    #[cfg(not(windows))]
    Vec::new()
}

pub fn galaxy_installed() -> bool {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\WOW6432Node\GOG.com\GalaxyClient\paths")
            .and_then(|k| k.get_value::<String, _>("client"))
            .is_ok_and(|p| std::path::Path::new(&p).is_dir())
    }
    #[cfg(not(windows))]
    false
}

/// Where "Install" sends the user: GOG Galaxy if it's there, else GOG's website library.
pub fn install_uri(id: &str) -> String {
    if galaxy_installed() {
        format!("goggalaxy://openGameView/{id}")
    } else {
        "https://www.gog.com/account".into()
    }
}

/// Builds library entries: owned games (from the cached catalog info) plus installed ones.
pub fn entries(owned: &[(String, String, Option<String>)], installed: Vec<(String, String, Install)>) -> Vec<StoreEntry> {
    let mut out: Vec<StoreEntry> = owned
        .iter()
        .map(|(id, title, art)| StoreEntry {
            id: id.clone(),
            title: title.clone(),
            installed: None,
            playtime_minutes: None,
            last_played: None,
            launch_uri: None,
            art_url: art.clone(),
            variant_of: None,
        })
        .collect();
    for (id, name, install) in installed {
        match out.iter_mut().find(|e| e.id == id) {
            Some(e) => e.installed = Some(install),
            None => out.push(StoreEntry {
                id,
                title: name,
                installed: Some(install),
                playtime_minutes: None,
                last_played: None,
                launch_uri: None,
                art_url: None,
                variant_of: None,
            }),
        }
    }
    out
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

    /// Public catalog, no sign-in needed: `cargo test gog_catalog_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn gog_catalog_live() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            println!("{:?}", product_info(&c, 1423049311).await.unwrap());
            println!("{:?}", product_info(&c, 1256837418).await.unwrap());
        });
        println!("installed: {:?}", installed().iter().map(|(id, n, i)| (id, n, &i.exe)).collect::<Vec<_>>());
    }

    #[test]
    fn merges_owned_and_installed() {
        let owned = vec![("1".to_string(), "Witcher".to_string(), Some("art".to_string()))];
        let installed = vec![
            ("1".to_string(), "The Witcher".to_string(), Install { path: "C:\\W".into(), exe: Some("w.exe".into()), args: None }),
            ("2".to_string(), "Offline Only".to_string(), Install { path: "C:\\O".into(), exe: Some("o.exe".into()), args: None }),
        ];
        let e = entries(&owned, installed);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].title, "Witcher", "owned title wins");
        assert!(e[0].installed.is_some() && e[0].art_url.is_some());
        assert_eq!(e[1].title, "Offline Only");
    }
}
