//! EA app: sign-in on EA's own login page; the login session (cookies) then yields short-lived
//! access tokens for EA's GraphQL API, which lists owned games with titles and box art (the route
//! Lutris uses). Installed games are found through their `__Installer\installerdata.xml`, and
//! everything launches through the EA app.

use crate::error::{Error, Result};
use crate::secrets;
use crate::stores::login_window::{self, Extras, OnRedirect};
use crate::stores::web_session::Cookies;
use crate::stores::{Install, StoreEntry};
use serde_json::{json, Value};
use std::collections::HashMap;
use tauri::{AppHandle, Url};

const LOGIN: &str = "https://www.ea.com/login";
const AUTH: &str = "https://accounts.ea.com/connect/auth";
const GRAPHQL: &str = "https://service-aggregation-layer.juno.ea.com/graphql";
pub const ACCOUNT_SETTING: &str = "ea_account";
const EXPIRED: &str = "EA sign-in expired. Sign in to EA again in Settings.";

// ---------- sign-in ----------

/// Returns the display name, if EA gives one.
pub async fn sign_in(app: &AppHandle) -> Result<Option<String>> {
    let redirect = login_window::sign_in_with(
        app,
        "ea-login",
        "Sign in to EA",
        LOGIN,
        // After signing in, EA sends you back to its home page.
        |u: &Url| u.host_str() == Some("www.ea.com") && !u.path().to_ascii_lowercase().contains("login"),
        OnRedirect::Load,
        Extras { cookie_urls: vec![AUTH.into()], ..Default::default() },
    )
    .await?;
    let mut cookies = Cookies::from_pairs(redirect.cookies);
    if cookies.is_empty() {
        return Err("EA didn't finish the sign-in. Try again.".into());
    }
    let token = access_token(&mut cookies).await.map_err(|_| Error("EA didn't finish the sign-in. Try again.".into()))?;
    cookies.save(secrets::EA_SESSION)?;
    let name = graphql(&token, "query { me { player { displayName } } }", json!({}))
        .await
        .ok()
        .and_then(|v| v.pointer("/me/player/displayName").and_then(Value::as_str).map(str::to_string));
    Ok(name)
}

pub fn is_signed_in() -> Result<bool> {
    Ok(secrets::get(secrets::EA_SESSION)?.is_some())
}

pub fn sign_out() -> Result<()> {
    secrets::delete(secrets::EA_SESSION)
}

/// A fresh access token from the login session's cookies (which EA may renew meanwhile).
async fn access_token(cookies: &mut Cookies) -> Result<String> {
    let (client, jar) = cookies.client()?;
    let resp = client
        .get(AUTH)
        .query(&[("client_id", "ORIGIN_JS_SDK"), ("response_type", "token"), ("redirect_uri", "nucleus:rest"), ("prompt", "none")])
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach EA: {e}")))?;
    let v: Value = resp.json().await.map_err(|_| Error(EXPIRED.into()))?;
    let token = v.get("access_token").and_then(Value::as_str).filter(|t| !t.is_empty()).ok_or(EXPIRED)?.to_string();
    cookies.update_from(&jar);
    Ok(token)
}

/// An access token for the stored session, or `None` when not signed in.
async fn session() -> Result<Option<String>> {
    let Some(mut cookies) = Cookies::load(secrets::EA_SESSION)? else { return Ok(None) };
    let token = access_token(&mut cookies).await?;
    cookies.save(secrets::EA_SESSION)?;
    Ok(Some(token))
}

async fn graphql(token: &str, query: &str, variables: Value) -> Result<Value> {
    let client = reqwest::Client::builder()
        .user_agent(crate::stores::web_session::BROWSER_UA)
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| Error(e.to_string()))?;
    let resp = client
        .post(GRAPHQL)
        .bearer_auth(token)
        .header("AuthToken", token)
        .header("X-AuthToken", token)
        .json(&json!({ "query": query, "variables": variables }))
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach EA: {e}")))?;
    let status = resp.status();
    let v: Value = resp.json().await.map_err(|_| Error(format!("EA returned HTTP {}", status.as_u16())))?;
    match v.get("data") {
        Some(data) if !data.is_null() => Ok(data.clone()),
        _ => {
            let msg = v.pointer("/errors/0/message").and_then(Value::as_str).unwrap_or("unexpected response");
            Err(format!("EA: {msg}").into())
        }
    }
}

// ---------- library ----------

#[derive(Debug, Clone, PartialEq)]
pub struct OwnedGame {
    pub offer_id: String,
    pub content_id: Option<String>,
    pub title: String,
    pub art_url: Option<String>,
}

const OWNED_QUERY: &str = r#"query getEntitlements($limit: Int, $next: String) {
  me {
    ownedGameProducts(locale: "DEFAULT", entitlementEnabled: true, storefronts: [EA],
                      type: [DIGITAL_FULL_GAME, PACKAGED_FULL_GAME], platforms: [PC],
                      paging: { limit: $limit, next: $next }) {
      next
      items { originOfferId product { baseItem { gameType } } }
    }
  }
}"#;

const OFFERS_QUERY: &str = r#"query getOffers($offerIds: [String!]!) {
  legacyOffers(offerIds: $offerIds, locale: "DEFAULT") { offerId: id contentId }
  gameProducts(offerIds: $offerIds, locale: "DEFAULT") {
    items { id originOfferId baseItem { title packArt { largestImage { path } } } }
  }
}"#;

/// Every base game you own on EA (PC). `None` when not signed in.
pub async fn owned_games() -> Result<Option<Vec<OwnedGame>>> {
    let Some(token) = session().await? else { return Ok(None) };
    let mut offer_ids: Vec<String> = Vec::new();
    let mut next: Option<String> = None;
    for _ in 0..50 {
        let data = graphql(&token, OWNED_QUERY, json!({ "limit": 100, "next": next })).await?;
        let products = data.pointer("/me/ownedGameProducts").ok_or("EA: unexpected response")?;
        for item in products.get("items").and_then(Value::as_array).into_iter().flatten() {
            let base_game = item.pointer("/product/baseItem/gameType").and_then(Value::as_str) == Some("BASE_GAME");
            if let (true, Some(id)) = (base_game, item.get("originOfferId").and_then(Value::as_str)) {
                if !offer_ids.iter().any(|o| o == id) {
                    offer_ids.push(id.to_string());
                }
            }
        }
        next = products.get("next").and_then(Value::as_str).map(str::to_string);
        if next.is_none() {
            break;
        }
    }
    let mut games = Vec::new();
    for chunk in offer_ids.chunks(100) {
        let data = graphql(&token, OFFERS_QUERY, json!({ "offerIds": chunk })).await?;
        games.extend(parse_offers(&data));
    }
    Ok(Some(games))
}

/// Joins the legacy offers (offer -> content id) with the game products (titles, art).
fn parse_offers(data: &Value) -> Vec<OwnedGame> {
    let products: Vec<&Value> = data.pointer("/gameProducts/items").and_then(Value::as_array).into_iter().flatten().collect();
    let find = |key: &str, id: &str| products.iter().copied().find(|p| p.get(key).and_then(Value::as_str) == Some(id));
    data.get("legacyOffers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let offer_id = o.get("offerId").and_then(Value::as_str)?.to_string();
            let content_id = o.get("contentId").and_then(Value::as_str).map(str::to_string);
            let product = find("originOfferId", &offer_id)
                .or_else(|| content_id.as_deref().and_then(|c| find("id", c)))
                .or_else(|| find("id", &offer_id))?;
            let title = product.pointer("/baseItem/title").and_then(Value::as_str)?.trim().to_string();
            if title.is_empty() {
                return None;
            }
            let art_url = product.pointer("/baseItem/packArt/largestImage/path").and_then(Value::as_str).map(str::to_string);
            Some(OwnedGame { offer_id, content_id, title, art_url })
        })
        .collect()
}

// ---------- installed games ----------

pub struct Installed {
    pub name: String,
    pub content_ids: Vec<String>,
    pub install: Install,
}

/// Installed EA games: uninstall entries whose folder has EA's `__Installer\installerdata.xml`.
pub fn installed() -> Vec<Installed> {
    crate::stores::uninstall_entries()
        .into_iter()
        .filter_map(|e| {
            let dir = std::path::Path::new(e.install_location.as_deref()?);
            let xml = std::fs::read_to_string(dir.join(r"__Installer\installerdata.xml")).ok()?;
            Some(Installed {
                name: e.display_name,
                content_ids: content_ids(&xml),
                install: Install { path: dir.to_string_lossy().into_owned(), exe: None, args: None },
            })
        })
        .collect()
}

fn content_ids(xml: &str) -> Vec<String> {
    xml.split("<contentID>")
        .skip(1)
        .filter_map(|s| s.split("</contentID>").next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn launch_uri(offer_id: &str) -> String {
    format!("origin2://game/launch?offerIds={offer_id}")
}

fn ea_app_installed() -> bool {
    std::path::Path::new(r"C:\Program Files\Electronic Arts\EA Desktop\EA Desktop\EADesktop.exe").is_file()
}

/// Where "Install" sends the user: the EA app (which downloads the game), or its download page.
pub fn install_uri(offer_id: &str) -> String {
    if ea_app_installed() {
        format!("origin2://game/launch?offerIds={offer_id}&autoDownload=1")
    } else {
        "https://www.ea.com/ea-app".into()
    }
}

/// Library entries: owned games, marked installed when found on disk (by content id, else title).
pub fn entries(owned: &[OwnedGame], installed: Vec<Installed>) -> Vec<StoreEntry> {
    let mut installed: Vec<Option<Installed>> = installed.into_iter().map(Some).collect();
    let mut take = |g: &OwnedGame| -> Option<Install> {
        let by_content = installed.iter().position(|i| {
            i.as_ref().is_some_and(|i| g.content_id.as_ref().is_some_and(|c| i.content_ids.contains(c)))
        });
        let key = crate::stores::steam::normalize_title(&g.title);
        let idx = by_content.or_else(|| {
            installed.iter().position(|i| i.as_ref().is_some_and(|i| crate::stores::steam::normalize_title(&i.name) == key))
        })?;
        installed[idx].take().map(|i| i.install)
    };
    let mut seen = HashMap::new();
    owned
        .iter()
        .filter(|g| seen.insert(g.offer_id.clone(), ()).is_none())
        .map(|g| StoreEntry {
            id: g.offer_id.clone(),
            title: g.title.clone(),
            installed: take(g),
            playtime_minutes: None,
            last_played: None,
            launch_uri: Some(launch_uri(&g.offer_id)),
            art_url: g.art_url.clone(),
            variant_of: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_offers_and_matches_installs() {
        let data: Value = serde_json::from_str(
            r#"{"legacyOffers":[{"offerId":"Origin.OFR.1","contentId":"111"},{"offerId":"Origin.OFR.2","contentId":"222"},{"offerId":"Origin.OFR.3","contentId":null}],
                "gameProducts":{"items":[
                  {"id":"p1","originOfferId":"Origin.OFR.1","baseItem":{"title":"Mass Effect™ Legendary Edition","packArt":{"largestImage":{"path":"https://x/pack.jpg"}}}},
                  {"id":"222","originOfferId":null,"baseItem":{"title":"Unravel","packArt":null}}]}}"#,
        )
        .unwrap();
        let owned = parse_offers(&data);
        assert_eq!(owned.len(), 2, "offer 3 has no product info");
        assert_eq!(owned[0].art_url.as_deref(), Some("https://x/pack.jpg"));
        assert_eq!(owned[1].title, "Unravel");

        let installed = vec![
            Installed { name: "Something Else".into(), content_ids: vec!["111".into()], install: Install { path: "C:\\ME".into(), exe: None, args: None } },
            Installed { name: "Unravel".into(), content_ids: vec![], install: Install { path: "C:\\U".into(), exe: None, args: None } },
        ];
        let e = entries(&owned, installed);
        assert_eq!(e[0].installed.as_ref().map(|i| i.path.as_str()), Some("C:\\ME"), "matched by content id");
        assert_eq!(e[1].installed.as_ref().map(|i| i.path.as_str()), Some("C:\\U"), "matched by title");
        assert_eq!(e[0].launch_uri.as_deref(), Some("origin2://game/launch?offerIds=Origin.OFR.1"));
        assert_eq!(content_ids("<contentIDs><contentID>71</contentID>\n<contentID> 72 </contentID></contentIDs>"), vec!["71", "72"]);
    }
}
