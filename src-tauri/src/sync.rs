//! Library sync across stores, plus background art fetching.

use crate::db::now;
use crate::error::{Error, Result};
use crate::models::SyncReport;
use crate::stores::{battlenet, ea, epic, gog, sgdb, steam, steam_web, ubisoft};
use crate::{library, secrets, AppState};
use futures_util::StreamExt;
use rusqlite::params;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};

/// Don't retry games without art more than once a week.
const ART_RETRY_SECS: i64 = 7 * 24 * 3600;
const ART_DOWNLOAD_CONCURRENCY: usize = 6;


/// Refreshes every store. A failing store is reported in `errors` and doesn't stop the others.
pub async fn sync_all(app: &AppHandle) -> Result<SyncReport> {
    let state = app.state::<AppState>();
    // One sync at a time; a second request waits for the running one and then syncs again.
    let _guard = state.sync_lock.lock().await;
    let mut report = SyncReport::default();

    report.updated += library::sync_manual(&state.conn())?;

    // Sign-in problems go to the library banner (they stay until fixed); other errors are reported.
    let mut sign_in_problems = HashMap::new();
    let mut fail = |store: &str, name: &str, e: Error, report: &mut SyncReport| {
        if is_sign_in_problem(&e.0) {
            sign_in_problems.insert(store.to_string(), e.0);
        } else {
            report.errors.push(format!("{name}: {e}"));
        }
    };

    match sync_steam(app).await {
        Ok((added, updated, err)) => {
            report.added += added;
            report.updated += updated;
            if let Some(e) = err {
                fail("steam", "Steam", e, &mut report);
            }
        }
        Err(e) => fail("steam", "Steam", e, &mut report),
    }

    // The other stores after Steam, so their copies of games you have on Steam merge into those cards.
    let others = [
        ("epic", "Epic Games", sync_epic(&state).await),
        ("gog", "GOG", sync_gog(&state).await),
        ("ea", "EA", sync_ea(&state).await),
        ("ubisoft", "Ubisoft Connect", sync_ubisoft(&state).await),
        ("battlenet", "Battle.net", sync_battlenet(&state).await),
    ];
    for (store, name, result) in others {
        match result {
            Ok((added, updated)) => {
                report.added += added;
                report.updated += updated;
            }
            Err(e) => fail(store, name, e, &mut report),
        }
    }
    *state.sign_in_problems() = sign_in_problems;

    // Cards split only by an edition label ("X" / "X: Definitive Edition") become one.
    report.updated += library::merge_edition_splits(&mut state.conn(), &state.covers_dir)?;

    spawn_art_fetch(app.clone());
    crate::details::spawn_background(app.clone());
    // New games may have become your most recent ones in the tray menu.
    crate::tray::refresh_menu(app);
    Ok(report)
}

/// Returns (added, updated, web API error). Local install data is applied even if the API fails.
async fn sync_steam(app: &AppHandle) -> Result<(usize, usize, Option<Error>)> {
    let state = app.state::<AppState>();
    let root = steam::steam_root();
    let installed = match root.clone() {
        Some(r) => tauri::async_runtime::spawn_blocking(move || steam::installed_apps(&r))
            .await
            .map_err(|e| Error(e.to_string()))?,
        None => Vec::new(),
    };

    // Owned games, playtime and your SteamID all come from the Steam sign-in.
    let (token, token_error) = match steam_web::access_token(&state.http).await {
        Ok(t) => (t, None),
        Err(e) => (None, Some(e)),
    };
    let steam_id = token.as_deref().and_then(steam_web::token_steam_id);

    let mut owned = None;
    let mut api_error = token_error;
    if let (Some(t), Some(id)) = (&token, &steam_id) {
        match steam::owned_games(&state.http, t, id).await {
            Ok(games) => {
                if let Err(e) = save_steam_icons(&state, &games) {
                    eprintln!("sync: couldn't save Steam icons: {e}");
                }
                owned = Some(games)
            }
            Err(e) => api_error = Some(e),
        }
    }

    // No Steam on this PC and not signed in: nothing to do.
    if root.is_none() && owned.is_none() {
        return Ok((0, 0, api_error));
    }

    // Family library (only when signed in to Steam). Failures leave borrowed games as they are.
    let (family, family_error) = match (&token, &steam_id, &owned) {
        (Some(t), Some(id), Some(owned)) => match family_games(&state, t, id, owned).await {
            Ok(f) => (f, None),
            Err(e) => (None, Some(e)),
        },
        _ => (None, None),
    };
    let api_error = api_error.or(family_error);

    // Ask the store what each app is (game / software / playtest…). Cached, so only new apps are looked up.
    let appids: Vec<u32> = owned
        .iter()
        .flatten()
        .chain(family.iter().flatten())
        .map(|g| g.appid)
        .chain(installed.iter().map(|a| a.appid))
        .collect();
    let types = steam_app_types(&state, &appids).await?;
    let keep = |appid: &str, name: &str| {
        let id: u32 = appid.parse().unwrap_or(0);
        steam::kind(id, name, types.get(&id).copied())
    };

    let (added, updated) =
        library::apply_steam(&mut state.conn(), &installed, owned.as_deref(), family.as_deref(), &keep, &state.covers_dir)?;
    if owned.is_some() {
        spawn_achievements_fetch(app.clone());
    }
    Ok((added, updated, api_error))
}

const CATALOG_CONCURRENCY: usize = 6;
/// Store catalog info (title, art) of owned games is looked up again after this long, so updated
/// store art replaces the old cover.
const CATALOG_REFRESH_SECS: i64 = 7 * 24 * 3600;

/// GOG: owned games (when signed in) + installed games. If the owned list can't be fetched,
/// nothing is changed, so a network hiccup never removes games.
async fn sync_gog(state: &AppState) -> Result<(usize, usize)> {
    let installed = tauri::async_runtime::spawn_blocking(gog::installed).await.map_err(|e| Error(e.to_string()))?;
    let owned_ids = gog::owned_ids(&state.http).await?;
    if owned_ids.is_none() && installed.is_empty() {
        // Not signed in and nothing installed: forget GOG games from an earlier sign-in.
        return library::apply_store(&mut state.conn(), "gog", &[], &state.covers_dir);
    }
    let owned_ids = owned_ids.unwrap_or_default();

    // Look up titles/art/type for products we haven't seen before.
    let cache = library::catalog_cache(&state.conn(), "gog")?;
    let stale = library::stale_catalog(&state.conn(), "gog", now() - CATALOG_REFRESH_SECS)?;
    let unknown: Vec<u64> =
        owned_ids.iter().copied().filter(|id| !cache.contains_key(&id.to_string()) || stale.contains(&id.to_string())).collect();
    let client = state.http.clone();
    let mut lookups = futures_util::stream::iter(unknown)
        .map(|id| {
            let client = client.clone();
            async move { (id, gog::product_info(&client, id).await) }
        })
        .buffer_unordered(CATALOG_CONCURRENCY);
    while let Some((id, info)) = lookups.next().await {
        match info {
            Ok(Some((title, is_game, art))) => {
                library::save_catalog(&state.conn(), "gog", &id.to_string(), Some(&title), is_game, art.as_deref())?
            }
            Ok(None) => library::save_catalog(&state.conn(), "gog", &id.to_string(), None, false, None)?,
            Err(_) => {} // retried next sync
        }
    }
    let cache = library::catalog_cache(&state.conn(), "gog")?;
    let owned: Vec<(String, String, Option<String>)> = owned_ids
        .iter()
        .filter_map(|id| {
            let (title, is_game, art) = cache.get(&id.to_string())?;
            if !*is_game {
                return None;
            }
            Some((id.to_string(), title.clone()?, art.clone()))
        })
        .collect();
    let entries = classify_entries(gog::entries(&owned, installed));
    library::apply_store(&mut state.conn(), "gog", &entries, &state.covers_dir)
}

/// Epic: owned games with playtime (only when signed in). Unchanged on errors.
async fn sync_epic(state: &AppState) -> Result<(usize, usize)> {
    let Some(lib) = epic::library(&state.http).await? else {
        return library::apply_store(&mut state.conn(), "epic", &[], &state.covers_dir);
    };
    let cache = library::catalog_cache(&state.conn(), "epic")?;
    let stale = library::stale_catalog(&state.conn(), "epic", now() - CATALOG_REFRESH_SECS)?;
    let unknown: Vec<epic::LibraryRecord> =
        lib.records.iter().filter(|r| !cache.contains_key(&r.catalog_item_id) || stale.contains(&r.catalog_item_id)).cloned().collect();
    let mut lookups = futures_util::stream::iter(unknown)
        .map(|r| {
            let (client, lib) = (state.http.clone(), &lib);
            async move { (r.catalog_item_id.clone(), epic::catalog_info(&client, lib, &r).await) }
        })
        .buffer_unordered(CATALOG_CONCURRENCY);
    while let Some((id, info)) = lookups.next().await {
        match info {
            Ok(Some((title, is_game, art))) => library::save_catalog(&state.conn(), "epic", &id, Some(&title), is_game, art.as_deref())?,
            Ok(None) => library::save_catalog(&state.conn(), "epic", &id, None, false, None)?,
            Err(_) => {}
        }
    }
    let cache = library::catalog_cache(&state.conn(), "epic")?;
    let mut seen = std::collections::HashSet::new();
    let owned: Vec<(epic::LibraryRecord, String, Option<String>)> = lib
        .records
        .iter()
        .filter(|r| seen.insert(r.app_name.clone()))
        .filter_map(|r| {
            let (title, is_game, art) = cache.get(&r.catalog_item_id)?;
            if !*is_game {
                return None;
            }
            Some((r.clone(), title.clone()?, art.clone()))
        })
        .collect();
    let installed = tauri::async_runtime::spawn_blocking(epic::installed).await.map_err(|e| Error(e.to_string()))?;
    let entries = classify_entries(epic::entries(&owned, &lib.playtime, installed));
    library::apply_store(&mut state.conn(), "epic", &entries, &state.covers_dir)
}

/// EA: owned games (only when signed in), marked installed when found on disk. Unchanged on errors.
async fn sync_ea(state: &AppState) -> Result<(usize, usize)> {
    let Some(owned) = ea::owned_games().await? else {
        return library::apply_store(&mut state.conn(), "ea", &[], &state.covers_dir);
    };
    let installed = tauri::async_runtime::spawn_blocking(ea::installed).await.map_err(|e| Error(e.to_string()))?;
    let entries = classify_entries(ea::entries(&owned, installed));
    library::apply_store(&mut state.conn(), "ea", &entries, &state.covers_dir)
}

/// Ubisoft Connect: owned games (when signed in) + installed games. Unchanged on errors.
async fn sync_ubisoft(state: &AppState) -> Result<(usize, usize)> {
    let installed = tauri::async_runtime::spawn_blocking(ubisoft::installed).await.map_err(|e| Error(e.to_string()))?;
    let owned = ubisoft::owned_games(&state.http).await?.unwrap_or_default();
    let entries = classify_entries(ubisoft::entries(&owned, installed));
    library::apply_store(&mut state.conn(), "ubisoft", &entries, &state.covers_dir)
}

/// Battle.net: games on the account (when signed in) + installed games. Unchanged on errors.
/// Setting: when the Battle.net game list was last fetched (unix seconds).
pub const LIST_UPDATED_BATTLENET: &str = "battlenet.listUpdatedAt";

async fn sync_battlenet(state: &AppState) -> Result<(usize, usize)> {
    let installed = tauri::async_runtime::spawn_blocking(battlenet::installed).await.map_err(|e| Error(e.to_string()))?;
    let owned = battlenet::owned_games().await?;
    if owned.is_some() {
        // Battle.net wants your password again after about a day, so the list is often older than
        // the last sync; Settings shows when it was last fetched.
        library::set_setting(&state.conn(), LIST_UPDATED_BATTLENET, &now().to_string())?;
    }
    let entries = classify_entries(battlenet::entries(&owned.unwrap_or_default(), installed));
    library::apply_store(&mut state.conn(), "battlenet", &entries, &state.covers_dir)
}

/// Borrowed games with your own playtime, or `None` when not signed in / not in a family.
async fn family_games(
    state: &AppState,
    token: &str,
    steam_id: &str,
    owned: &[steam::OwnedGame],
) -> Result<Option<Vec<steam::OwnedGame>>> {

    let Some(shared) = steam_web::family_only_apps(&state.http, token, steam_id).await? else { return Ok(None) };
    let mine = steam_web::owned_set(owned);
    // Playtime for borrowed games isn't in the owned-games list; this call covers every game you've played.
    let played: HashMap<u32, (i64, Option<i64>)> = steam_web::played_times(&state.http, token)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(appid, minutes, last)| (appid, (minutes, last)))
        .collect();
    Ok(Some(
        shared
            .into_iter()
            .filter(|a| !mine.contains(&a.appid))
            .map(|a| {
                let (minutes, last) = played.get(&a.appid).copied().unwrap_or((0, None));
                steam::OwnedGame { appid: a.appid, name: a.name, playtime_minutes: minutes, last_played: last, icon_hash: None }
            })
            .collect(),
    ))
}

/// Remembers each owned game's icon hash, for the small icons in the sidebar.
fn save_steam_icons(state: &AppState, games: &[steam::OwnedGame]) -> Result<()> {
    let mut conn = state.conn();
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare("INSERT OR REPLACE INTO steam_icon (appid, hash) VALUES (?1, ?2)")?;
        for g in games {
            if let Some(hash) = &g.icon_hash {
                stmt.execute(rusqlite::params![g.appid.to_string(), hash])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

/// Store app types for `appids`, from the `steam_app` cache or the store API for unknown ones.
async fn steam_app_types(state: &AppState, appids: &[u32]) -> Result<HashMap<u32, Option<i64>>> {
    let mut types: HashMap<u32, Option<i64>> = {
        let conn = state.conn();
        let mut stmt = conn.prepare("SELECT appid, app_type FROM steam_app")?;
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)))?
            .filter_map(|r| r.ok())
            .filter_map(|(id, t)| id.parse().ok().map(|id| (id, t)))
            .collect()
    };
    let unknown: Vec<u32> = appids.iter().copied().filter(|id| !types.contains_key(id)).collect();
    if unknown.is_empty() {
        return Ok(types);
    }
    let fetched = steam::app_types(&state.http, &unknown).await;
    {
        let conn = state.conn();
        let checked = now();
        for (id, t) in &fetched {
            conn.execute(
                "INSERT OR REPLACE INTO steam_app (appid, app_type, checked_at) VALUES (?1, ?2, ?3)",
                params![id.to_string(), t, checked],
            )?;
        }
    }
    types.extend(fetched);
    Ok(types)
}

// ---------- achievements ----------


/// Refreshes achievement counts for Steam games played since their last check.
fn spawn_achievements_fetch(app: AppHandle) {
    let state = app.state::<AppState>();
    if state.achievements_running.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        if let Err(e) = fetch_achievements(&app).await {
            eprintln!("achievements fetch failed: {e}");
        }
        app.state::<AppState>().achievements_running.store(false, Ordering::SeqCst);
        let _ = app.emit("library-updated", ());
    });
}

async fn fetch_achievements(app: &AppHandle) -> Result<()> {
    let state = app.state::<AppState>();
    // Only played games can have unlocked achievements; re-check when played again since the last check.
    let todo: Vec<(i64, String)> = {
        let conn = state.conn();
        let mut stmt = conn.prepare(
            "SELECT id, store_game_id FROM game_source
             WHERE store = 'steam' AND store_playtime_minutes > 0
               AND (ach_checked_at IS NULL OR COALESCE(store_last_played, 0) > ach_checked_at)",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    if todo.is_empty() {
        return Ok(());
    }
    let save = |source_id: i64, unlocked: i64, total: i64| {
        let _ = state.conn().execute(
            "UPDATE game_source SET ach_unlocked = ?2, ach_total = ?3, ach_checked_at = ?4 WHERE id = ?1",
            params![source_id, unlocked, total, now()],
        );
    };

    // One batched request per 50 games (on errors, games stay unchecked so the next sync retries).
    let Some(token) = steam_web::access_token(&state.http).await? else { return Ok(()) };
    let Some(steam_id) = steam_web::token_steam_id(&token) else { return Ok(()) };
    let appids: Vec<u32> = todo.iter().filter_map(|(_, a)| a.parse().ok()).collect();
    let progress = steam_web::achievements_progress(&state.http, &token, &steam_id, &appids).await?;
    for (source_id, appid) in &todo {
        let (unlocked, total) = appid.parse().ok().and_then(|id: u32| progress.get(&id).copied()).unwrap_or((0, 0));
        save(*source_id, unlocked, total);
    }
    Ok(())
}

// ---------- art ----------

/// SteamGridDB lookups at a time when looking for icons.
const ICON_CONCURRENCY: usize = 4;

/// Starts the background art fetch. If one is already running, it runs once more when done,
/// so games added in the meantime (e.g. a new shortcut) still get art.
pub fn spawn_art_fetch(app: AppHandle) {
    let state = app.state::<AppState>();
    if state.art_running.swap(true, Ordering::SeqCst) {
        state.art_rerun.store(true, Ordering::SeqCst);
        return;
    }
    tauri::async_runtime::spawn(async move {
        loop {
            if let Err(e) = refresh_steam_art(&app).await {
                eprintln!("art refresh failed: {e}");
            }
            if let Err(e) = fetch_missing_art(&app).await {
                eprintln!("art fetch failed: {e}");
            }
            if let Err(e) = fetch_missing_icons(&app).await {
                eprintln!("icon fetch failed: {e}");
            }
            let _ = app.emit("library-updated", ());
            let state = app.state::<AppState>();
            if !state.art_rerun.swap(false, Ordering::SeqCst) {
                state.art_running.store(false, Ordering::SeqCst);
                break;
            }
        }
    });
}

/// How often Steam games are checked for updated art.
const ART_REFRESH_SECS: i64 = 24 * 3600;

/// Developers update their store art now and then (a new season, a new logo). Once a day, asks
/// the store which art version each Steam game has (100 games per request) and replaces covers
/// that changed; changed banners are looked up again the next time the game's page opens.
/// Custom covers are never touched: they're a separate file that wins over store art.
async fn refresh_steam_art(app: &AppHandle) -> Result<()> {
    let state = app.state::<AppState>();
    let last: i64 = library::get_setting(&state.conn(), "art_refreshed_at")?.and_then(|v| v.parse().ok()).unwrap_or(0);
    if now() - last < ART_REFRESH_SECS {
        return Ok(());
    }
    // (game id, appid, cover file, its art version, banner file and its art version if the banner was fetched)
    type Row = (i64, String, Option<String>, Option<String>, Option<(String, Option<String>)>);
    let games: Vec<Row> = {
        let conn = state.conn();
        let mut stmt = conn.prepare(
            "SELECT g.id, MIN(s.store_game_id), g.art_file, g.art_version,
                    d.hero_file, d.art_version
             FROM game g JOIN game_source s ON s.game_id = g.id AND s.store = 'steam' AND s.variant = 0
             LEFT JOIN game_details d ON d.game_id = g.id AND d.art_done = 1
             GROUP BY g.id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let hero: Option<String> = r.get(4)?;
                let hero_version: Option<String> = r.get(5)?;
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, hero.map(|h| (h, hero_version))))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    let appids: Vec<u32> = games.iter().filter_map(|g| g.1.parse().ok()).collect();
    let art = steam::library_art(&state.http, &appids).await;
    if art.is_empty() && !appids.is_empty() {
        return Ok(()); // Steam didn't answer: try again next time
    }

    let mut updated = 0;
    for (game_id, appid, art_file, version, hero_version) in games {
        let Some(a) = appid.parse().ok().and_then(|id: u32| art.get(&id)) else { continue };
        // Banner: changed since it was fetched, so fetch it again when the page opens.
        if let Some((hero_file, old)) = hero_version {
            if old.as_deref() != Some(a.hero_version.as_str()) {
                let refetch = match old {
                    Some(_) => true,
                    // Version not known yet: fetched before Steam last changed the art?
                    None => older_than(&state.covers_dir.join(&hero_file), a.last_modified),
                };
                state.conn().execute(
                    "UPDATE game_details SET art_version = ?2, art_done = CASE WHEN ?3 THEN 0 ELSE art_done END WHERE game_id = ?1",
                    params![game_id, a.hero_version, refetch],
                )?;
            }
        }
        // Cover: download the new portrait (under a new name, so the window doesn't show a cached
        // copy of the old one), then drop the old file.
        if version.as_deref() == Some(a.portrait_version.as_str()) {
            continue;
        }
        let stale = match (&version, &art_file) {
            (Some(_), Some(_)) => true,
            // Version not known yet (first check): replace covers downloaded before Steam last
            // changed the game's art.
            (None, Some(f)) => f.starts_with("steam-") && older_than(&state.covers_dir.join(f), a.last_modified),
            _ => false,
        };
        let replace = stale && !a.portrait_urls.is_empty();
        if replace {
            let file = format!("steam-{appid}-{game_id}-{}.jpg", now());
            if !download_first(&state.http, &a.portrait_urls, &state.covers_dir.join(&file)).await {
                continue; // keep the old version so it's tried again
            }
            state.conn().execute("UPDATE game SET art_file = ?2 WHERE id = ?1", params![game_id, file])?;
            if let Some(old) = &art_file {
                let _ = std::fs::remove_file(state.covers_dir.join(old));
            }
            updated += 1;
        }
        state.conn().execute("UPDATE game SET art_version = ?2 WHERE id = ?1", params![game_id, a.portrait_version])?;
    }
    library::set_setting(&state.conn(), "art_refreshed_at", &now().to_string())?;
    if updated > 0 {
        let _ = app.emit("library-updated", ());
    }
    Ok(())
}

/// Games without a Steam icon get one from SteamGridDB, for the sidebar and Home's lists:
/// favorites first, then the newest. Not found: tried again after a while, like covers.
async fn fetch_missing_icons(app: &AppHandle) -> Result<()> {
    let Some(key) = secrets::sgdb_key() else { return Ok(()) };
    let state = app.state::<AppState>();
    let jobs: Vec<(i64, String, Option<String>)> = {
        let conn = state.conn();
        let mut stmt = conn.prepare(
            "SELECT g.id, g.title,
                    (SELECT store_game_id FROM game_source s WHERE s.game_id = g.id AND s.store = 'steam' AND s.variant = 0 LIMIT 1)
             FROM game g
             WHERE g.icon_file IS NULL AND (g.icon_checked_at IS NULL OR g.icon_checked_at < ?1)
               AND NOT EXISTS (SELECT 1 FROM game_source s JOIN steam_icon i ON i.appid = s.store_game_id
                               WHERE s.game_id = g.id AND s.store = 'steam' AND s.variant = 0)
             ORDER BY g.favorite DESC, g.added_at DESC",
        )?;
        let rows = stmt.query_map([now() - ART_RETRY_SECS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        rows
    };
    let (client, covers) = (state.http.clone(), state.covers_dir.clone());
    let mut results = futures_util::stream::iter(jobs)
        .map(|(game_id, title, appid)| {
            let (client, covers) = (client.clone(), covers.clone());
            async move {
                let g = sgdb::find_game(&client, key, appid.as_deref(), &title).await.ok().flatten();
                let icons = match g {
                    Some(g) => sgdb::icons(&client, key, g.id).await.unwrap_or_default(),
                    None => Vec::new(),
                };
                if let Some(icon) = sgdb::pick_icon(&icons) {
                    let name = format!("icon-sgdb-{}-{game_id}.png", icon.id);
                    if download_image(&client, &icon.url, &covers.join(&name)).await {
                        return (game_id, Some(name));
                    }
                }
                (game_id, None)
            }
        })
        .buffer_unordered(ICON_CONCURRENCY);
    let mut found = 0;
    while let Some((game_id, file)) = results.next().await {
        state.conn().execute(
            "UPDATE game SET icon_file = COALESCE(?2, icon_file), icon_checked_at = ?3 WHERE id = ?1",
            params![game_id, file, now()],
        )?;
        if file.is_some() {
            found += 1;
            if found % 20 == 0 {
                let _ = app.emit("library-updated", ());
            }
        }
    }
    if found > 0 {
        let _ = app.emit("library-updated", ());
    }
    Ok(())
}

/// Downloads one image (any size, unlike covers: icons can be tiny). Returns whether it was saved.
async fn download_image(client: &reqwest::Client, url: &str, dest: &Path) -> bool {
    let Ok(resp) = client.get(url).send().await else { return false };
    let is_image =
        resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("image/"));
    if !resp.status().is_success() || !is_image {
        return false;
    }
    match resp.bytes().await {
        Ok(bytes) if bytes.len() > 64 => std::fs::write(dest, &bytes).is_ok(),
        _ => false,
    }
}

/// What to look up art for: a Steam game by app id, or any other game by title.
enum ArtJob {
    Steam { game_id: i64, appid: String, title: String },
    ByTitle { game_id: i64, title: String, art_url: Option<String> },
}

async fn fetch_missing_art(app: &AppHandle) -> Result<()> {
    let state = app.state::<AppState>();
    let jobs: Vec<ArtJob> = {
        let conn = state.conn();
        let cutoff = now() - ART_RETRY_SECS;
        let mut jobs: Vec<ArtJob> = conn
            .prepare(
                "SELECT g.id, s.store_game_id, g.title FROM game g JOIN game_source s ON s.game_id = g.id
                 WHERE s.store = 'steam' AND s.variant = 0 AND g.art_file IS NULL
                   AND (g.art_checked_at IS NULL OR g.art_checked_at < ?1)
                 GROUP BY g.id",
            )?
            .query_map([cutoff], |r| Ok(ArtJob::Steam { game_id: r.get(0)?, appid: r.get(1)?, title: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        let by_title: Vec<ArtJob> = conn
            .prepare(
                "SELECT g.id, g.title,
                        (SELECT art_url FROM game_source s WHERE s.game_id = g.id AND s.variant = 0 AND s.art_url IS NOT NULL LIMIT 1)
                 FROM game g
                 WHERE g.art_file IS NULL AND (g.art_checked_at IS NULL OR g.art_checked_at < ?1)
                   AND NOT EXISTS (SELECT 1 FROM game_source s WHERE s.game_id = g.id AND s.store = 'steam' AND s.variant = 0)",
            )?
            .query_map([cutoff], |r| Ok(ArtJob::ByTitle { game_id: r.get(0)?, title: r.get(1)?, art_url: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        jobs.extend(by_title);
        jobs
    };
    if jobs.is_empty() {
        return Ok(());
    }

    let covers = state.covers_dir.clone();
    let client = state.http.clone();
    let root = steam::steam_root();
    let sgdb_key = secrets::sgdb_key().map(str::to_string);
    let mut done = 0;
    let mut results = futures_util::stream::iter(jobs)
        .map(|job| {
            let (client, covers, root, sgdb_key) = (client.clone(), covers.clone(), root.clone(), sgdb_key.clone());
            async move {
                let (game_id, title, appid) = match job {
                    ArtJob::Steam { game_id, appid, title } => (game_id, title, Some(appid)),
                    ArtJob::ByTitle { game_id, title, art_url } => {
                        // 0. The store's own portrait art (Epic, GOG).
                        if let Some(url) = art_url {
                            let file = format!("store-{game_id}-{}.{}", now(), image_ext(&url));
                            if download_first(&client, std::slice::from_ref(&url), &covers.join(&file)).await {
                                return (game_id, Some(file));
                            }
                        }
                        let appid = steam::find_app_by_title(&client, &title).await.map(|id| id.to_string());
                        (game_id, title, appid)
                    }
                };
                // 1. Steam: art already on disk, then its CDN, then the store API's exact asset paths.
                if let Some(appid) = &appid {
                    let file = format!("steam-{appid}-{game_id}.jpg");
                    let dest = covers.join(&file);
                    let local = root.as_deref().and_then(|r| steam::local_portrait(r, appid));
                    let ok = match local {
                        Some(src) => std::fs::copy(&src, &dest).is_ok(),
                        None => false,
                    } || download_first(&client, &steam::portrait_urls(appid), &dest).await
                        || download_first(&client, &steam::store_portrait_urls(&client, appid).await, &dest).await;
                    if ok {
                        return (game_id, Some(file));
                    }
                }
                // 2. SteamGridDB, if the user added a key.
                if let Some(key) = &sgdb_key {
                    if let Ok(Some(g)) = sgdb::find_game(&client, key, appid.as_deref(), &title).await {
                        if let Ok(grids) = sgdb::portrait_grids(&client, key, g.id).await {
                            if let Some(grid) = grids.first() {
                                let file = format!("sgdb-{}-{game_id}.{}", grid.id, image_ext(&grid.url));
                                if download_first(&client, std::slice::from_ref(&grid.url), &covers.join(&file)).await {
                                    return (game_id, Some(file));
                                }
                            }
                        }
                    }
                }
                (game_id, None)
            }
        })
        .buffer_unordered(ART_DOWNLOAD_CONCURRENCY);
    while let Some((game_id, file)) = results.next().await {
        save_art(app, game_id, file.as_deref());
        done += 1;
        if done % 20 == 0 {
            let _ = app.emit("library-updated", ());
        }
    }
    Ok(())
}

fn save_art(app: &AppHandle, game_id: i64, file: Option<&str>) {
    let state = app.state::<AppState>();
    let _ = state.conn().execute(
        "UPDATE game SET art_file = COALESCE(?2, art_file), art_checked_at = ?3 WHERE id = ?1",
        params![game_id, file, now()],
    );
}

/// Downloads the first URL that returns an image. Returns whether one was saved.
pub(crate) async fn download_first(client: &reqwest::Client, urls: &[String], dest: &Path) -> bool {
    for url in urls {
        let Ok(resp) = client.get(url).send().await else { continue };
        let is_image = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("image/"));
        if !resp.status().is_success() || !is_image {
            continue;
        }
        let Ok(bytes) = resp.bytes().await else { continue };
        if bytes.len() > 1024 && std::fs::write(dest, &bytes).is_ok() {
            return true;
        }
    }
    false
}

/// File extension for a downloaded image URL (defaults to jpg).
pub fn image_ext(url: &str) -> &'static str {
    let path = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    ["png", "webp", "jpeg", "gif"].into_iter().find(|e| path.ends_with(&format!(".{e}"))).unwrap_or("jpg")
}

/// Runs a full sync in the background (e.g. right after signing in to a store) and tells the
/// window when it's done, so the result never depends on the page that started it.
pub fn spawn_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let report = sync_all(&app).await;
        let errors: Vec<String> = match report {
            Ok(r) => r.errors,
            Err(e) => vec![e.to_string()],
        };
        let _ = app.emit("sync-finished", errors);
        let _ = app.emit("library-updated", ());
    });
}

/// Whether a store error means its sign-in needs to be redone. Every store module words those as
/// "sign in (again)" / "sign-in"; network hiccups and other failures don't.
fn is_sign_in_problem(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("sign in") || m.contains("sign-in") || m.contains("signing in")
}

/// Applies the shared title rules to a store's entries: drops non-games (demos, servers…) and
/// marks test builds so their playtime counts toward the main game.
fn classify_entries(entries: Vec<crate::stores::StoreEntry>) -> Vec<crate::stores::StoreEntry> {
    use crate::stores::{classify_title, Kind};
    entries
        .into_iter()
        .filter_map(|mut e| match classify_title(&e.title) {
            Kind::Drop => None,
            Kind::Variant(base) => {
                e.variant_of = Some(base);
                Some(e)
            }
            Kind::Game => Some(e),
        })
        .collect()
}

/// Whether a file was saved before `changed_at` (unix seconds). False when either is unknown.
fn older_than(path: &Path, changed_at: Option<i64>) -> bool {
    let saved = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    matches!((saved, changed_at), (Some(s), Some(c)) if s < c)
}
