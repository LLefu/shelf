//! SteamGridDB: community artwork for any game. Needs the user's own (free) API key.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

const API: &str = "https://www.steamgriddb.com/api/v2";
/// Portrait grid sizes (2:3-ish), best first.
const PORTRAIT_DIMENSIONS: &str = "600x900,660x930,342x482";
/// Only images from SteamGridDB's own CDN are ever downloaded.
pub const CDN_PREFIX: &str = "https://cdn2.steamgriddb.com/";

#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    success: bool,
    data: Option<T>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SgdbGame {
    pub id: u64,
    pub name: String,
    #[serde(default, alias = "release_date")]
    pub release_date: Option<i64>,
    #[serde(default)]
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grid {
    pub id: u64,
    pub url: String,
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub score: i64,
    #[serde(default)]
    pub author: Option<Author>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
}

async fn get<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    key: &str,
    path: &str,
    query: &[(&str, &str)],
) -> Result<Option<T>> {
    let resp = client
        .get(format!("{API}{path}"))
        .bearer_auth(key)
        .query(query)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach SteamGridDB: {e}")))?;
    match resp.status().as_u16() {
        200 => {}
        401 | 403 => return Err("SteamGridDB rejected the API key. Check it in Settings.".into()),
        404 => return Ok(None),
        429 => return Err("SteamGridDB is rate-limiting requests. Try again in a minute.".into()),
        code => return Err(format!("SteamGridDB returned HTTP {code}").into()),
    }
    let env: Envelope<T> = resp.json().await.map_err(|e| Error(format!("Unexpected response from SteamGridDB: {e}")))?;
    Ok(if env.success { env.data } else { None })
}

pub async fn search(client: &reqwest::Client, key: &str, term: &str) -> Result<Vec<SgdbGame>> {
    let term = term.trim();
    if term.is_empty() {
        return Ok(Vec::new());
    }
    // The term is a path segment, so it must be percent-encoded.
    let path = format!("/search/autocomplete/{}", encode_segment(term));
    Ok(get(client, key, &path, &[]).await?.unwrap_or_default())
}

pub async fn game_by_steam_appid(client: &reqwest::Client, key: &str, appid: &str) -> Result<Option<SgdbGame>> {
    get(client, key, &format!("/games/steam/{appid}"), &[]).await
}

/// Portrait covers for a game, best rated first.
pub async fn portrait_grids(client: &reqwest::Client, key: &str, game_id: u64) -> Result<Vec<Grid>> {
    let grids: Vec<Grid> = get(
        client,
        key,
        &format!("/grids/game/{game_id}"),
        &[("dimensions", PORTRAIT_DIMENSIONS), ("types", "static"), ("nsfw", "false"), ("humor", "false")],
    )
    .await?
    .unwrap_or_default();
    Ok(grids.into_iter().filter(|g| g.url.starts_with(CDN_PREFIX)).collect())
}

/// Square icons for a game (PNG only), best rated first.
pub async fn icons(client: &reqwest::Client, key: &str, game_id: u64) -> Result<Vec<Grid>> {
    let icons: Vec<Grid> = get(
        client,
        key,
        &format!("/icons/game/{game_id}"),
        &[("types", "static"), ("mimes", "image/png"), ("nsfw", "false"), ("humor", "false")],
    )
    .await?
    .unwrap_or_default();
    Ok(icons.into_iter().filter(|i| i.url.starts_with(CDN_PREFIX)).collect())
}

/// The icon to use in small lists: the best rated one that's at least 64px and roughly square,
/// else the best rated one.
pub fn pick_icon(icons: &[Grid]) -> Option<&Grid> {
    let squareish = |i: &&Grid| i.width.max(1) * 10 / i.height.max(1) >= 8 && i.height.max(1) * 10 / i.width.max(1) >= 8;
    icons.iter().filter(squareish).find(|i| i.width >= 64).or_else(|| icons.first())
}

/// Finds the SteamGridDB entry for a game: by Steam app id if we have one, else an exact title match.
pub async fn find_game(client: &reqwest::Client, key: &str, steam_appid: Option<&str>, title: &str) -> Result<Option<SgdbGame>> {
    if let Some(appid) = steam_appid {
        if let Some(g) = game_by_steam_appid(client, key, appid).await? {
            return Ok(Some(g));
        }
    }
    let wanted = crate::stores::steam::normalize_title(title);
    let results = search(client, key, title).await?;
    Ok(results.into_iter().find(|g| crate::stores::steam::normalize_title(&g.name) == wanted))
}

fn encode_segment(s: &str) -> String {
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
    fn parses_responses() {
        let search: Envelope<Vec<SgdbGame>> = serde_json::from_str(
            r#"{"success":true,"data":[{"types":["steam"],"id":5248,"name":"Hytale","verified":true,"release_date":1767225600}]}"#,
        )
        .unwrap();
        let g = &search.data.unwrap()[0];
        assert_eq!((g.id, g.name.as_str(), g.verified, g.release_date), (5248, "Hytale", true, Some(1767225600)));

        let grids: Envelope<Vec<Grid>> = serde_json::from_str(
            r#"{"success":true,"page":0,"total":1,"limit":50,"data":[{"id":1,"score":3,"style":"alternate","width":600,"height":900,
              "nsfw":false,"humor":false,"notes":null,"mime":"image/png","language":"en",
              "url":"https://cdn2.steamgriddb.com/grid/abc.png","thumb":"https://cdn2.steamgriddb.com/thumb/abc.jpg",
              "lock":false,"epilepsy":false,"upvotes":3,"downvotes":0,"author":{"name":"someone","steam64":"1","avatar":"x"}}]}"#,
        )
        .unwrap();
        let grid = &grids.data.unwrap()[0];
        assert_eq!(grid.author.as_ref().unwrap().name, "someone");
        assert!(grid.url.starts_with(CDN_PREFIX));
    }

    #[test]
    fn picks_a_square_icon_of_at_least_64px() {
        let icon = |id, width, height| Grid { id, url: String::new(), thumb: String::new(), width, height, style: String::new(), score: 0, author: None };
        let icons = [icon(1, 32, 32), icon(2, 256, 128), icon(3, 128, 128)];
        assert_eq!(pick_icon(&icons).map(|i| i.id), Some(3));
        assert_eq!(pick_icon(&icons[..1]).map(|i| i.id), Some(1));
        assert!(pick_icon(&[]).is_none());
    }

    #[test]
    fn encodes_search_terms() {
        assert_eq!(encode_segment("STAR WARS: Zero"), "STAR%20WARS%3A%20Zero");
        assert_eq!(encode_segment("a/b?c"), "a%2Fb%3Fc");
    }

    /// Live check: `SGDB_KEY=... cargo test sgdb_live -- --ignored --nocapture` (find_game fails on a bad key)
    #[test]
    #[ignore]
    fn sgdb_live() {
        let Ok(key) = std::env::var("SGDB_KEY") else { return };
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::builder().user_agent("Shelf-test").build().unwrap();
            let g = find_game(&c, &key, None, "Hytale").await.unwrap().expect("Hytale on SGDB");
            let grids = portrait_grids(&c, &key, g.id).await.unwrap();
            println!("{} (#{}) -> {} portrait grids, first {:?}", g.name, g.id, grids.len(), grids.first().map(|g| &g.url));
            let by_steam = find_game(&c, &key, Some("620"), "Portal 2").await.unwrap();
            println!("Steam 620 -> {:?}", by_steam.map(|g| g.name));
        });
    }
}

#[cfg(test)]
mod icons_live {
    /// `cargo test sgdb_icons_live -- --ignored --nocapture` (needs SHELF_SGDB_KEY)
    #[test]
    #[ignore]
    fn sgdb_icons_live() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            let key = crate::secrets::sgdb_key().expect("no key");
            for title in ["Hytale", "The sims 4", "Overwatch®"] {
                let g = super::find_game(&c, key, None, title).await.unwrap();
                let icons = match &g { Some(g) => super::icons(&c, key, g.id).await.unwrap(), None => vec![] };
                let pick = super::pick_icon(&icons).map(|i| (i.width, i.height));
                println!("{title}: found {}, {} icons, pick {pick:?}", g.is_some(), icons.len());
            }
        });
    }
}
