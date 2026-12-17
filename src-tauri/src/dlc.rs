//! A game's DLC, for its page: what the Steam store lists for the game's Steam copy, and which of
//! it you own (when signed in to Steam). Steam only for now.

use crate::error::Result;
use crate::stores::{steam, steam_web};
use crate::AppState;
use rusqlite::OptionalExtension;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// The store's DLC list per game is reused this long.
const LIST_CACHE_FOR: Duration = Duration::from_secs(6 * 3600);
/// What you own is reused this long (so a DLC bought meanwhile shows up soon).
const OWNED_CACHE_FOR: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dlc {
    pub appid: u32,
    /// The DLC's name without the game's name ("Invasion Bundle").
    pub name: String,
    /// What kind of DLC, when the store puts it in front of the game's name ("Expansion" in
    /// "Expansion - Europa Universalis IV: Rights of Man").
    pub kind: Option<String>,
    pub image_url: Option<String>,
    pub released: Option<i64>,
    /// `None` when Shelf can't tell (not signed in to Steam).
    pub owned: Option<bool>,
}

#[derive(Clone)]
struct Listed {
    game_name: String,
    items: Vec<steam::DlcItem>,
}

static LISTS: LazyLock<Mutex<HashMap<String, (Instant, Listed)>>> = LazyLock::new(Default::default);
static OWNED: LazyLock<Mutex<Option<(Instant, HashSet<u32>)>>> = LazyLock::new(Default::default);
/// Owned apps looked up so far: the game each DLC belongs to (None: not DLC).
static PARENTS: LazyLock<Mutex<HashMap<u32, Option<(u32, steam::DlcItem)>>>> = LazyLock::new(Default::default);

/// The DLC of a game's Steam copy: owned first, then newest first. `None` when the game isn't on
/// Steam or Steam couldn't be reached; empty when it has no DLC.
pub async fn for_game(app: &AppHandle, game_id: i64) -> Result<Option<Vec<Dlc>>> {
    let state = app.state::<AppState>();
    let appid: Option<String> = state
        .conn()
        .query_row(
            "SELECT store_game_id FROM game_source WHERE game_id = ?1 AND store = 'steam' AND variant = 0 ORDER BY id LIMIT 1",
            [game_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(appid) = appid else { return Ok(None) };

    let cached = LISTS.lock().unwrap().get(&appid).filter(|(at, _)| at.elapsed() < LIST_CACHE_FOR).map(|(_, l)| l.clone());
    let listed = match cached {
        Some(l) => l,
        None => {
            let Some((game_name, items)) = steam::dlc(&state.http, &appid).await else { return Ok(None) };
            let l = Listed { game_name, items };
            LISTS.lock().unwrap().insert(appid.clone(), (Instant::now(), l.clone()));
            l
        }
    };
    let owned = owned(app).await;
    // DLC you own that the store no longer lists for the game (e.g. a past season's bundle).
    let mut items = listed.items.clone();
    if let (Some(owned), Ok(game)) = (&owned, appid.parse::<u32>()) {
        let extra = owned_dlc_of(&state.http, owned, game).await;
        items.extend(extra.into_iter().filter(|d| !listed.items.iter().any(|l| l.appid == d.appid)));
    }
    let mut out: Vec<Dlc> = items
        .iter()
        .map(|d| {
            let (name, kind) = short_name(&d.name, &listed.game_name);
            let is_owned = owned.as_ref().map(|o| o.contains(&d.appid));
            (Dlc { appid: d.appid, name, kind, image_url: d.image_url.clone(), released: d.released, owned: is_owned }, d.visible)
        })
        .filter(|(d, visible)| *visible || d.owned == Some(true))
        .map(|(d, _)| d)
        .collect();
    out.sort_by(|a, b| b.owned.cmp(&a.owned).then(b.released.cmp(&a.released)));
    Ok(Some(out))
}

/// Owned DLC of `game`, from what each owned app is (looked up once per run, 100 apps per request).
async fn owned_dlc_of(client: &reqwest::Client, owned: &HashSet<u32>, game: u32) -> Vec<steam::DlcItem> {
    let unknown: Vec<u32> = {
        let known = PARENTS.lock().unwrap();
        owned.iter().copied().filter(|id| !known.contains_key(id)).collect()
    };
    if !unknown.is_empty() {
        let found = steam::dlc_parents(client, &unknown).await;
        let mut known = PARENTS.lock().unwrap();
        for id in unknown {
            // Not DLC (or the store didn't know it): remembered as None so it isn't asked again.
            known.insert(id, found.get(&id).cloned());
        }
    }
    PARENTS.lock().unwrap().values().flatten().filter(|(parent, _)| *parent == game).map(|(_, d)| d.clone()).collect()
}

/// What the Steam account owns, or `None` when not signed in (or Steam didn't answer).
async fn owned(app: &AppHandle) -> Option<HashSet<u32>> {
    if let Some((at, set)) = OWNED.lock().unwrap().as_ref() {
        if at.elapsed() < OWNED_CACHE_FOR {
            return Some(set.clone());
        }
    }
    if !steam_web::is_signed_in().unwrap_or(false) {
        return None;
    }
    // Renews the store session first if it ran out.
    steam_web::access_token(&app.state::<AppState>().http).await.ok()??;
    let set = steam_web::owned_apps().await.ok()?;
    *OWNED.lock().unwrap() = Some((Instant::now(), set.clone()));
    Some(set)
}

/// Splits the game's name out of a DLC's name: "Overwatch® - Invasion Bundle" → "Invasion Bundle",
/// and "Expansion - Europa Universalis IV: Rights of Man" → "Rights of Man" of kind "Expansion".
/// Keeps the full name when the game's name isn't a separate part of it.
fn short_name(name: &str, game: &str) -> (String, Option<String>) {
    let clean = |s: &str| s.chars().filter(|c| !matches!(c, '™' | '®' | '©')).collect::<String>();
    let (name_c, game_c) = (clean(name), clean(game));
    let game_c = game_c.trim();
    let is_sep = |c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':' | '|');
    let full = || (name.to_string(), None);
    // ASCII lowercasing keeps byte positions, so they can be used on the original.
    let Some(pos) = (!game_c.is_empty()).then(|| name_c.to_ascii_lowercase().find(&game_c.to_ascii_lowercase())).flatten() else {
        return full();
    };
    let (before, after) = (&name_c[..pos], &name_c[pos + game_c.len()..]);
    let mut rest = after.trim_start_matches(is_sep).trim();
    // The game's name ran into a longer word, or nothing is left.
    if !after.starts_with(is_sep) || rest.is_empty() {
        return full();
    }
    // A sequel number from before the game was renamed ("Overwatch® 2: Pink Mercy Skin" of
    // "Overwatch®"). Every DLC here belongs to the game, so the number is part of its old name.
    let mut chars = rest.chars();
    if chars.next().is_some_and(|c| c.is_ascii_digit()) && chars.next().is_some_and(is_sep) {
        let without = rest[1..].trim_start_matches(is_sep).trim();
        if without.is_empty() {
            return full();
        }
        rest = without;
    }
    if before.is_empty() {
        return (rest.to_string(), None);
    }
    // In the middle only when set off by punctuation ("Expansion - Game: …"), not just spaces.
    let kind = before.trim_end_matches(is_sep).trim();
    let punctuated = before.trim_end().ends_with(|c: char| is_sep(c) && !c.is_whitespace());
    if !punctuated || kind.is_empty() {
        return full();
    }
    (rest.to_string(), Some(kind.to_string()))
}

#[cfg(test)]
mod tests {
    use super::short_name;

    #[test]
    fn dlc_names_drop_the_game_name() {
        assert_eq!(short_name("Overwatch® - Invasion Bundle", "Overwatch®").0, "Invasion Bundle");
        assert_eq!(short_name("Overwatch®: Sweet Brigitte Bundle", "Overwatch®").0, "Sweet Brigitte Bundle");
        assert_eq!(short_name("Cyberpunk 2077: Phantom Liberty", "Cyberpunk 2077").0, "Phantom Liberty");
        assert_eq!(short_name("Overwatch® 2: Pink Mercy Skin", "Overwatch®").0, "Pink Mercy Skin");
        assert_eq!(short_name("Overwatch® 2 Starter Pack: Season 13", "Overwatch®").0, "Starter Pack: Season 13");
        assert_eq!(short_name("Overwatch® 2 - Ultimate Battle Pass Bundle: Season 18", "Overwatch®").0, "Ultimate Battle Pass Bundle: Season 18");
        assert_eq!(short_name("Hearts of Iron IV: 1936 Pack", "Hearts of Iron IV").0, "1936 Pack");
        assert_eq!(short_name("Portals Pack", "Portal").0, "Portals Pack");
        assert_eq!(short_name("Hades Soundtrack", "Hades").0, "Soundtrack");
        assert_eq!(short_name("Season Pass", "Some Game").0, "Season Pass");
        assert_eq!(short_name("Hades", "Hades").0, "Hades");
        assert_eq!(
            short_name("Expansion - Europa Universalis IV: Rights of Man", "Europa Universalis IV"),
            ("Rights of Man".to_string(), Some("Expansion".to_string()))
        );
        assert_eq!(short_name("Immersion Pack - Europa Universalis IV: Rule Britannia", "Europa Universalis IV").1.as_deref(), Some("Immersion Pack"));
        assert_eq!(short_name("The Great Hades Box", "Hades").0, "The Great Hades Box");
    }

    /// Asks the real Steam store: `cargo test dlc_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn dlc_live() {
        tauri::async_runtime::block_on(dlc_live_async());
    }

    async fn dlc_live_async() {
        let c = reqwest::Client::new();
        let (name, items) = crate::stores::steam::dlc(&c, "2357570").await.expect("store answered");
        println!("{name}: {} DLC", items.len());
        for d in items.iter().take(5) {
            println!("  {} {:?} {:?} {}", d.appid, short_name(&d.name, &name), d.released, d.image_url.as_deref().unwrap_or("-"));
        }
        assert!(!items.is_empty());
        let art = crate::stores::steam::library_art(&c, &[2357570, 730, 220]).await;
        for (id, a) in &art {
            println!("{id}: portrait {:?} hero {:?} urls {:?}", a.portrait_version, a.hero_version, a.portrait_urls);
        }
        assert_eq!(art.len(), 3);
    }
}


