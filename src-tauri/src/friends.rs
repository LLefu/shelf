//! Your Steam friends who own a game (and who wishlisted it), for the game's page: what the
//! "Friends who own this" box on Steam's store page shows, plus each friend's status and
//! achievement progress. Also which friends are online right now, for the home page. Steam only;
//! the other stores don't share what your friends own.

use crate::error::Result;
use crate::stores::steam_web;
use crate::AppState;
use rusqlite::OptionalExtension;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Opening a page again shortly after reuses what Steam said.
const CACHE_FOR: Duration = Duration::from_secs(5 * 60);
/// Achievement progress is looked up for at most this many friends per game.
const MAX_ACHIEVEMENT_LOOKUPS: usize = 40;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    pub steam_id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    /// "playing" (this game right now), "in-game" (another game), "online", "away" or "offline".
    pub status: &'static str,
    /// When they were last online (unix seconds), for offline friends.
    pub last_online: Option<i64>,
    pub playtime_minutes: i64,
    /// Played in the past two weeks.
    pub recent_minutes: i64,
    pub achievements: Option<crate::models::Achievements>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameFriends {
    /// Friends who own the game: playing now first, then by recent and total playtime.
    pub owners: Vec<Friend>,
    /// Friends with the game on their wishlist.
    pub wishlisted: Vec<Friend>,
}

static CACHE: LazyLock<Mutex<HashMap<String, (Instant, GameFriends)>>> = LazyLock::new(Default::default);

/// Friends for a game's Steam copy. `None` when the game isn't on Steam or you're not signed in.
pub async fn for_game(app: &AppHandle, game_id: i64) -> Result<Option<GameFriends>> {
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
    if !steam_web::is_signed_in()? {
        return Ok(None);
    }
    if let Some((at, friends)) = CACHE.lock().unwrap().get(&appid) {
        if at.elapsed() < CACHE_FOR {
            return Ok(Some(friends.clone()));
        }
    }

    let Some(token) = steam_web::access_token(&state.http).await? else { return Ok(None) };
    let lists = steam_web::friends_with_app(&appid).await?;
    let ids: Vec<String> = lists.owners.iter().map(|o| o.steam_id.clone()).chain(lists.wishlisted.iter().cloned()).collect();
    let profiles = steam_web::player_profiles(&state.http, &token, &ids).await?;

    // Achievement progress, if the game has achievements (friends with private profiles have none).
    let has_achievements = state
        .conn()
        .query_row(
            "SELECT ach_total FROM game_source WHERE game_id = ?1 AND store = 'steam' AND variant = 0 ORDER BY id LIMIT 1",
            [game_id],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten()
        .is_some_and(|t| t > 0);
    let app_num: u32 = appid.parse().unwrap_or(0);
    let mut achievements: HashMap<String, (i64, i64)> = HashMap::new();
    if has_achievements {
        use futures_util::StreamExt;
        let jobs: Vec<(reqwest::Client, String, String)> = lists
            .owners
            .iter()
            .take(MAX_ACHIEVEMENT_LOOKUPS)
            .map(|o| (state.http.clone(), token.clone(), o.steam_id.clone()))
            .collect();
        let mut stream = futures_util::stream::iter(jobs).map(move |(http, token, id)| progress(http, token, id, app_num)).buffer_unordered(8);
        while let Some((id, p)) = stream.next().await {
            if let Some(p) = p.filter(|p| p.1 > 0) {
                achievements.insert(id, p);
            }
        }
    }

    let friend = |id: &str, playtime: i64, recent: i64| -> Friend {
        let p = profiles.get(id);
        Friend {
            steam_id: id.to_string(),
            name: p.map(|p| p.name.clone()).unwrap_or_else(|| "Steam friend".into()),
            avatar_url: p.and_then(|p| p.avatar_url.clone()),
            status: p.map(|p| status(p, &appid)).unwrap_or("offline"),
            last_online: p.and_then(|p| p.last_online),
            playtime_minutes: playtime,
            recent_minutes: recent,
            achievements: achievements.get(id).map(|&(unlocked, total)| crate::models::Achievements { unlocked, total }),
        }
    };
    let mut owners: Vec<Friend> =
        lists.owners.iter().map(|o| friend(&o.steam_id, o.playtime_minutes, o.recent_minutes)).collect();
    owners.sort_by(|a, b| {
        (b.status == "playing")
            .cmp(&(a.status == "playing"))
            .then(b.recent_minutes.cmp(&a.recent_minutes))
            .then(b.playtime_minutes.cmp(&a.playtime_minutes))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let mut wishlisted: Vec<Friend> = lists.wishlisted.iter().map(|id| friend(id, 0, 0)).collect();
    wishlisted.sort_by_key(|f| f.name.to_lowercase());

    let result = GameFriends { owners, wishlisted };
    CACHE.lock().unwrap().insert(appid, (Instant::now(), result.clone()));
    Ok(Some(result))
}

async fn progress(http: reqwest::Client, token: String, id: String, appid: u32) -> (String, Option<(i64, i64)>) {
    let p = steam_web::achievements_progress(&http, &token, &id, &[appid]).await.ok();
    (id, p.and_then(|p| p.get(&appid).copied()))
}

fn status(p: &steam_web::Profile, appid: &str) -> &'static str {
    match (p.game_id.as_deref(), p.persona_state) {
        (Some(g), _) if g == appid => "playing",
        (Some(_), _) => "in-game",
        (None, 0) => "offline",
        (None, 3 | 4) => "away",
        (None, _) => "online",
    }
}

// ---------- online friends (home page) ----------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineFriend {
    pub steam_id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    /// "in-game", "online" or "away".
    pub status: &'static str,
    /// The Steam app they're playing, and its name.
    pub game_appid: Option<String>,
    pub game_name: Option<String>,
}

/// Names of apps friends play that aren't in the library, so they're looked up once.
static APP_NAMES: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Default::default);

/// Your Steam friends who are online: in a game first, then online, then away. `None` when
/// you're not signed in to Steam.
pub async fn online(app: &AppHandle) -> Result<Option<Vec<OnlineFriend>>> {
    if !steam_web::is_signed_in()? {
        return Ok(None);
    }
    let state = app.state::<AppState>();
    let Some(token) = steam_web::access_token(&state.http).await? else { return Ok(None) };
    let ids = steam_web::friend_ids(&state.http, &token).await?;
    let profiles = steam_web::player_profiles(&state.http, &token, &ids).await?;

    // Game names: your library's titles, else the Steam store's name for the app.
    let library: HashMap<String, String> = {
        let conn = state.conn();
        let mut stmt = conn.prepare(
            "SELECT s.store_game_id, g.title FROM game_source s JOIN game g ON g.id = s.game_id WHERE s.store = 'steam'",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        rows
    };
    let unknown: Vec<String> = {
        let names = APP_NAMES.lock().unwrap();
        let mut v: Vec<String> = profiles
            .values()
            .filter_map(|p| p.game_id.clone())
            .filter(|g| !library.contains_key(g) && !names.contains_key(g))
            .collect();
        v.sort();
        v.dedup();
        v
    };
    for appid in unknown {
        let name = crate::stores::steam::app_name(&state.http, &appid).await;
        APP_NAMES.lock().unwrap().insert(appid, name);
    }
    let names = APP_NAMES.lock().unwrap().clone();

    let mut out: Vec<OnlineFriend> = profiles
        .into_iter()
        .filter(|(_, p)| p.persona_state != 0 || p.game_id.is_some())
        .map(|(id, p)| {
            let game_name = p.game_id.as_ref().and_then(|g| library.get(g).cloned().or_else(|| names.get(g).cloned().flatten()));
            OnlineFriend {
                steam_id: id,
                status: match (&p.game_id, p.persona_state) {
                    (Some(_), _) => "in-game",
                    (None, 3 | 4) => "away",
                    _ => "online",
                },
                name: p.name,
                avatar_url: p.avatar_url,
                game_appid: p.game_id,
                game_name,
            }
        })
        .collect();
    let rank = |s: &str| match s {
        "in-game" => 0,
        "online" => 1,
        _ => 2,
    };
    out.sort_by(|a, b| rank(a.status).cmp(&rank(b.status)).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(Some(out))
}
