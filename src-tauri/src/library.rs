use crate::db::{now, sort_title};
use crate::error::{Error, Result};
use crate::models::*;
use crate::stores::Kind;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Loads the full library with sources, collections and computed playtime.
pub fn list_games(conn: &Connection, covers_dir: &Path) -> Result<Vec<Game>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, sort_title, favorite, cover_file, default_source_id, added_at, art_file, icon_file
         FROM game",
    )?;
    let mut games: Vec<Game> = stmt
        .query_map([], |r| {
            let custom: Option<String> = r.get(4)?;
            let art: Option<String> = r.get(7)?;
            Ok(Game {
                id: r.get(0)?,
                title: r.get(1)?,
                sort_title: r.get(2)?,
                favorite: r.get(3)?,
                has_custom_cover: custom.is_some(),
                icon_url: None,
                icon_path: r.get::<_, Option<String>>(8)?.map(|f| covers_dir.join(f).to_string_lossy().into_owned()),
                cover_path: custom.or(art).map(|f| covers_dir.join(f).to_string_lossy().into_owned()),
                default_source_id: r.get(5)?,
                added_at: r.get(6)?,
                installed: false,
                playtime_minutes: 0,
                last_played: None,
                achievements: None,
                family_shared: false,
                sources: Vec::new(),
                collection_ids: Vec::new(),
                genres: Vec::new(),
                developers: Vec::new(),
                publishers: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let index: HashMap<i64, usize> = games.iter().enumerate().map(|(i, g)| (g.id, i)).collect();

    // Tracked sessions, aggregated per (game, source). source_id may be NULL if the source was removed.
    let mut tracked: HashMap<(i64, Option<i64>), (i64, i64)> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT game_id, source_id, SUM(ended_at - started_at), MAX(ended_at)
         FROM play_session GROUP BY game_id, source_id",
    )?;
    for row in stmt.query_map([], |r| {
        Ok(((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?), (r.get(2)?, r.get(3)?)))
    })? {
        let (key, val) = row?;
        tracked.insert(key, val);
    }

    let mut stmt = conn.prepare(
        "SELECT id, game_id, store, store_game_id, installed, install_path, exe_path, launch_args,
                store_playtime_minutes, store_last_played, ach_unlocked, ach_total, ownership, variant, store_title
         FROM game_source ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(1)?,
            Source {
                id: r.get(0)?,
                store: r.get(2)?,
                store_game_id: r.get(3)?,
                installed: r.get(4)?,
                install_path: r.get(5)?,
                exe_path: r.get(6)?,
                launch_args: r.get(7)?,
                playtime_minutes: r.get(8)?,
                last_played: r.get(9)?,
                achievements: match (r.get::<_, Option<i64>>(10)?, r.get::<_, Option<i64>>(11)?) {
                    (Some(unlocked), Some(total)) if total > 0 => Some(Achievements { unlocked, total }),
                    _ => None,
                },
                ownership: r.get(12)?,
                variant: r.get(13)?,
                store_title: r.get(14)?,
            },
        ))
    })?;
    for row in rows {
        let (game_id, mut source) = row?;
        let Some(&i) = index.get(&game_id) else { continue };
        if let Some(&(secs, last)) = tracked.get(&(game_id, Some(source.id))) {
            if !store_reports_playtime(&source.store) {
                source.playtime_minutes = secs / 60;
            }
            source.last_played = source.last_played.max(Some(last));
        }
        games[i].sources.push(source);
    }

    let mut stmt = conn.prepare("SELECT appid, hash FROM steam_icon")?;
    let icons: HashMap<String, String> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for g in &mut games {
        g.icon_url = g
            .sources
            .iter()
            .filter(|s| s.store == "steam" && !s.variant)
            .find_map(|s| icons.get(&s.store_game_id).map(|h| crate::stores::steam::icon_url(&s.store_game_id, h)));
    }

    let lines = |s: Option<String>| -> Vec<String> { s.map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default() };
    let mut stmt = conn.prepare("SELECT game_id, genres, developers, publishers FROM game_details WHERE found = 1")?;
    for row in stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?))
    })? {
        let (game_id, genres, developers, publishers) = row?;
        if let Some(&i) = index.get(&game_id) {
            games[i].genres = lines(genres);
            games[i].developers = lines(developers);
            games[i].publishers = lines(publishers);
        }
    }

    let mut stmt = conn.prepare("SELECT game_id, collection_id FROM collection_game")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (game_id, collection_id) = row?;
        if let Some(&i) = index.get(&game_id) {
            games[i].collection_ids.push(collection_id);
        }
    }

    for game in &mut games {
        // Hidden test builds only add playtime; install status, achievements and badges come from real copies.
        game.installed = game.sources.iter().any(|s| s.installed && !s.variant);
        game.achievements = game.sources.iter().filter(|s| !s.variant).find_map(|s| s.achievements);
        // Borrowed only if every store copy is a family copy (owning it anywhere wins).
        let real: Vec<&Source> = game.sources.iter().filter(|s| !s.variant).collect();
        game.family_shared = !real.is_empty() && real.iter().all(|s| s.ownership.as_deref() == Some("family"));
        game.playtime_minutes = game.sources.iter().map(|s| s.playtime_minutes).sum();
        game.last_played = game.sources.iter().filter_map(|s| s.last_played).max();
        // Sessions whose source has since been removed still count for the game.
        if let Some(&(secs, last)) = tracked.get(&(game.id, None)) {
            game.playtime_minutes += secs / 60;
            game.last_played = game.last_played.max(Some(last));
        }
    }
    Ok(games)
}

pub fn add_manual_game(conn: &mut Connection, input: &ManualGameInput) -> Result<i64> {
    let title = input.title.trim();
    if title.is_empty() {
        return Err("Title can't be empty".into());
    }
    let exe = Path::new(input.exe_path.trim());
    if !exe.is_file() {
        return Err(format!("File not found: {}", exe.display()).into());
    }
    let store_id = manual_store_id(exe);
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM game_source WHERE store = 'manual' AND store_game_id = ?1)",
        [&store_id],
        |r| r.get(0),
    )?;
    if exists {
        return Err("That executable is already in your library".into());
    }

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO game (title, sort_title, added_at) VALUES (?1, ?2, ?3)",
        params![title, sort_title(title), now()],
    )?;
    let game_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO game_source (game_id, store, store_game_id, installed, install_path, exe_path, launch_args)
         VALUES (?1, 'manual', ?2, 1, ?3, ?4, ?5)",
        params![
            game_id,
            store_id,
            working_dir(exe, &input.working_dir),
            exe.to_string_lossy(),
            non_empty(&input.launch_args),
        ],
    )?;
    tx.commit()?;
    Ok(game_id)
}

pub fn update_manual_source(conn: &Connection, source_id: i64, input: &ManualGameInput) -> Result<()> {
    let exe = Path::new(input.exe_path.trim());
    if !exe.is_file() {
        return Err(format!("File not found: {}", exe.display()).into());
    }
    let changed = conn
        .execute(
            "UPDATE game_source SET store_game_id = ?2, installed = 1, install_path = ?3, exe_path = ?4, launch_args = ?5
             WHERE id = ?1 AND store = 'manual'",
            params![
                source_id,
                manual_store_id(exe),
                working_dir(exe, &input.working_dir),
                exe.to_string_lossy(),
                non_empty(&input.launch_args),
            ],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                Error("That executable is already in your library".into())
            }
            e => e.into(),
        })?;
    if changed == 0 {
        return Err("Source not found".into());
    }
    Ok(())
}

/// Returns true if the game's art was reset and should be looked up again.
pub fn update_game(conn: &Connection, covers_dir: &Path, id: i64, patch: &GamePatch) -> Result<bool> {
    let mut art_reset = false;
    if let Some(title) = &patch.title {
        let title = title.trim();
        if title.is_empty() {
            return Err("Title can't be empty".into());
        }
        let old: Option<(String, Option<String>, bool)> = conn
            .query_row(
                "SELECT title, art_file, EXISTS(SELECT 1 FROM game_source WHERE game_id = ?1 AND store = 'steam')
                 FROM game WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        conn.execute(
            "UPDATE game SET title = ?2, sort_title = ?3 WHERE id = ?1",
            params![id, title, sort_title(title)],
        )?;
        // Non-Steam games get art by title, so a new title means looking it up again.
        if let Some((old_title, art, false)) = old {
            if old_title != title {
                conn.execute("UPDATE game SET art_file = NULL, art_checked_at = NULL WHERE id = ?1", [id])?;
                if let Some(f) = art {
                    let _ = std::fs::remove_file(covers_dir.join(f));
                }
                art_reset = true;
            }
        }
    }
    if let Some(v) = patch.favorite {
        conn.execute("UPDATE game SET favorite = ?2 WHERE id = ?1", params![id, v])?;
    }
    if let Some(v) = patch.default_source_id {
        conn.execute("UPDATE game SET default_source_id = ?2 WHERE id = ?1", params![id, v])?;
    }
    Ok(art_reset)
}

pub fn remove_game(conn: &Connection, covers_dir: &Path, id: i64) -> Result<()> {
    let files: Option<(Option<String>, Option<String>, Option<String>)> = conn
        .query_row("SELECT cover_file, art_file, icon_file FROM game WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    conn.execute("DELETE FROM game WHERE id = ?1", [id])?;
    if let Some((cover, art, icon)) = files {
        for file in [cover, art, icon].into_iter().flatten() {
            let _ = std::fs::remove_file(covers_dir.join(file));
        }
    }
    Ok(())
}

/// Copies `image` into the cover cache and points the game at it. `None` clears the custom cover.
pub fn set_cover(conn: &Connection, covers_dir: &Path, id: i64, image: Option<&str>) -> Result<()> {
    let old: Option<String> = conn.query_row("SELECT cover_file FROM game WHERE id = ?1", [id], |r| r.get(0))?;
    let new_file = match image {
        Some(src) => {
            let src = Path::new(src);
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .filter(|e| ["png", "jpg", "jpeg", "webp", "gif", "avif"].contains(&e.as_str()))
                .ok_or("Unsupported image type")?;
            // Timestamp in the name so the webview never shows a stale cached image.
            let file = format!("{id}-{}.{ext}", now());
            std::fs::copy(src, covers_dir.join(&file))?;
            Some(file)
        }
        None => None,
    };
    conn.execute("UPDATE game SET cover_file = ?2 WHERE id = ?1", params![id, new_file])?;
    if let Some(old) = old {
        if Some(&old) != new_file.as_ref() {
            let _ = std::fs::remove_file(covers_dir.join(old));
        }
    }
    Ok(())
}

/// Refreshes install status of manual games. Returns how many changed.
pub fn sync_manual(conn: &Connection) -> Result<usize> {
    let mut stmt = conn.prepare("SELECT id, exe_path, installed FROM game_source WHERE store = 'manual'")?;
    let rows: Vec<(i64, Option<String>, bool)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = 0;
    for (id, exe, was_installed) in &rows {
        let installed = exe.as_deref().is_some_and(|p| Path::new(p).is_file());
        if installed != *was_installed {
            conn.execute("UPDATE game_source SET installed = ?2 WHERE id = ?1", params![id, installed])?;
            changed += 1;
        }
    }
    Ok(changed)
}

pub fn list_collections(conn: &Connection) -> Result<Vec<Collection>> {
    let mut stmt = conn.prepare("SELECT id, name, sort_order FROM collection ORDER BY sort_order, name")?;
    let rows = stmt
        .query_map([], |r| Ok(Collection { id: r.get(0)?, name: r.get(1)?, sort_order: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn create_collection(conn: &Connection, name: &str) -> Result<Collection> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name can't be empty".into());
    }
    let order: i64 = conn.query_row("SELECT COALESCE(MAX(sort_order), 0) + 1 FROM collection", [], |r| r.get(0))?;
    conn.execute("INSERT INTO collection (name, sort_order) VALUES (?1, ?2)", params![name, order])
        .map_err(|_| Error(format!("A collection named \"{name}\" already exists")))?;
    Ok(Collection { id: conn.last_insert_rowid(), name: name.to_string(), sort_order: order })
}

pub fn rename_collection(conn: &Connection, id: i64, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name can't be empty".into());
    }
    conn.execute("UPDATE collection SET name = ?2 WHERE id = ?1", params![id, name])
        .map_err(|_| Error(format!("A collection named \"{name}\" already exists")))?;
    Ok(())
}

pub fn delete_collection(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM collection WHERE id = ?1", [id])?;
    Ok(())
}

pub fn set_game_collection(conn: &Connection, game_id: i64, collection_id: i64, member: bool) -> Result<()> {
    if member {
        conn.execute(
            "INSERT OR IGNORE INTO collection_game (collection_id, game_id) VALUES (?1, ?2)",
            params![collection_id, game_id],
        )?;
    } else {
        conn.execute(
            "DELETE FROM collection_game WHERE collection_id = ?1 AND game_id = ?2",
            params![collection_id, game_id],
        )?;
    }
    Ok(())
}

pub fn get_settings(conn: &Connection) -> Result<HashMap<String, String>> {
    let mut stmt = conn.prepare("SELECT key, value FROM setting")?;
    let map = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(map)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

/// Cached catalog lookups for a store: item id -> (title, is a game, art URL).
pub fn catalog_cache(conn: &Connection, store: &str) -> Result<HashMap<String, (Option<String>, bool, Option<String>)>> {
    let mut stmt = conn.prepare("SELECT item_id, title, is_game, art_url FROM catalog_cache WHERE store = ?1")?;
    let rows = stmt
        .query_map([store], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Games in a store's catalog cache last looked up before `before`, to look up again (their art
/// may have changed).
pub fn stale_catalog(conn: &Connection, store: &str, before: i64) -> Result<std::collections::HashSet<String>> {
    let mut stmt = conn.prepare("SELECT item_id FROM catalog_cache WHERE store = ?1 AND is_game = 1 AND checked_at < ?2")?;
    let ids = stmt.query_map(params![store, before], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

pub fn save_catalog(conn: &Connection, store: &str, item_id: &str, title: Option<&str>, is_game: bool, art_url: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO catalog_cache (store, item_id, title, is_game, art_url, checked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![store, item_id, title, is_game, art_url, now()],
    )?;
    Ok(())
}

/// Normalized title -> game id, for merging copies of the same game from different stores.
/// Titles shared by several games are ambiguous (`None`). Each game is also indexed under
/// [`base_key`], so "X: Definitive Edition" on one store finds plain "X" on another.
fn title_index(tx: &rusqlite::Transaction) -> Result<HashMap<String, Option<i64>>> {
    let mut index: HashMap<String, Option<i64>> = HashMap::new();
    let mut stmt = tx.prepare("SELECT id, title FROM game")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (id, title) = row?;
        index_title(&mut index, &title, id);
    }
    Ok(index)
}

fn index_title(index: &mut HashMap<String, Option<i64>>, title: &str, id: i64) {
    let key = crate::stores::steam::normalize_title(title);
    for k in [base_key(&key), key] {
        index.entry(k).and_modify(|v| *v = if *v == Some(id) { Some(id) } else { None }).or_insert(Some(id));
    }
}

/// Index key for a title without its edition label (kept apart from exact titles).
fn base_key(normalized: &str) -> String {
    format!("~{}", crate::stores::edition_base(normalized))
}

/// The game a new store copy belongs to: an existing game with the same title that doesn't have a
/// copy from this store yet (merged card), or a newly created game.
fn game_for_new_source(
    tx: &rusqlite::Transaction,
    index: &mut HashMap<String, Option<i64>>,
    store: &str,
    title: &str,
) -> Result<i64> {
    let key = crate::stores::steam::normalize_title(title);
    // The exact title first; only if no game has it, the title without its edition label.
    let candidate = match index.get(&key).copied() {
        Some(found) => found,
        None => index.get(&base_key(&key)).copied().flatten(),
    };
    if let Some(game_id) = candidate {
        let has_store: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM game_source WHERE game_id = ?1 AND store = ?2)",
            params![game_id, store],
            |r| r.get(0),
        )?;
        if !has_store {
            return Ok(game_id);
        }
    }
    tx.execute("INSERT INTO game (title, sort_title, added_at) VALUES (?1, ?2, ?3)", params![title, sort_title(title), now()])?;
    let id = tx.last_insert_rowid();
    index_title(index, title, id);
    Ok(id)
}

/// Merges one store's games (Epic, GOG) into the library. `entries` is the complete list for the
/// store (owned + installed); copies no longer in it are removed. Returns (added, updated).
pub fn apply_store(
    conn: &mut Connection,
    store: &str,
    entries: &[crate::stores::StoreEntry],
    covers_dir: &Path,
) -> Result<(usize, usize)> {
    // (id, installed, install_path, exe, args, playtime, art_url, game_id, variant)
    type Row = (i64, bool, Option<String>, Option<String>, Option<String>, i64, Option<String>, i64, bool);
    let tx = conn.transaction()?;
    let existing: HashMap<String, Row> = {
        let mut stmt = tx.prepare(
            "SELECT store_game_id, id, installed, install_path, exe_path, launch_args, store_playtime_minutes, art_url,
                    game_id, variant
             FROM game_source WHERE store = ?1",
        )?;
        stmt.query_map([store], |r| {
            Ok((
                r.get(0)?,
                (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    let mut index = title_index(&tx)?;
    let (mut added, mut updated) = (0, 0);
    let mut seen = std::collections::HashSet::new();
    let mut removed_art = Vec::new();

    // Real games first, so test builds can find their main game (even one added in this sync).
    let mut order: Vec<&crate::stores::StoreEntry> = entries.iter().collect();
    order.sort_by_key(|e| e.variant_of.is_some());
    for e in order {
        seen.insert(e.id.as_str());
        let path = e.installed.as_ref().map(|i| i.path.clone());
        let exe = e.installed.as_ref().and_then(|i| i.exe.clone());
        let args = e.installed.as_ref().and_then(|i| i.args.clone());
        // For a test build: the main game it belongs to (None if that isn't in the library).
        let main = e.variant_of.as_ref().map(|base| index.get(base).copied().flatten());
        match existing.get(&e.id) {
            Some((id, was_installed, old_path, old_exe, old_args, old_playtime, old_art, old_game, was_variant)) => {
                match main {
                    // Now known to be a test build: fold it into its main game, or drop it.
                    Some(Some(m)) if !was_variant && m != *old_game => {
                        move_to_game(&tx, *id, m, true, &mut removed_art)?;
                        updated += 1;
                    }
                    Some(None) if !was_variant => {
                        remove_source(&tx, *id, &mut removed_art)?;
                        updated += 1;
                        continue;
                    }
                    _ => {}
                }
                let changed = *was_installed != e.installed.is_some()
                    || (e.installed.is_some() && (old_path != &path || old_exe != &exe || old_args != &args))
                    || e.playtime_minutes.is_some_and(|p| p != *old_playtime)
                    || (e.art_url.is_some() && old_art != &e.art_url);
                // The store has new art: the cover made from the old art is fetched again.
                if old_art.is_some() && e.art_url.is_some() && old_art != &e.art_url {
                    let old_file: Option<String> = tx
                        .query_row("SELECT art_file FROM game WHERE id = ?1 AND art_file LIKE 'store-%'", [old_game], |r| r.get(0))
                        .optional()?
                        .flatten();
                    if let Some(f) = old_file {
                        tx.execute("UPDATE game SET art_file = NULL, art_checked_at = NULL WHERE id = ?1", [old_game])?;
                        removed_art.push(f);
                    }
                }
                if changed {
                    tx.execute(
                        "UPDATE game_source SET installed = ?2,
                            install_path = CASE WHEN ?2 THEN ?3 ELSE install_path END,
                            exe_path = CASE WHEN ?2 THEN ?4 ELSE exe_path END,
                            launch_args = CASE WHEN ?2 THEN ?5 ELSE launch_args END,
                            store_playtime_minutes = COALESCE(?6, store_playtime_minutes),
                            store_last_played = COALESCE(?7, store_last_played),
                            launch_uri = COALESCE(?8, launch_uri),
                            art_url = COALESCE(?9, art_url),
                            store_title = ?10
                         WHERE id = ?1",
                        params![
                            id,
                            e.installed.is_some(),
                            path,
                            exe,
                            args,
                            e.playtime_minutes,
                            e.last_played,
                            e.launch_uri,
                            e.art_url,
                            e.title
                        ],
                    )?;
                    updated += 1;
                }
            }
            None => {
                let (game_id, variant) = match main {
                    Some(Some(m)) => (m, true),
                    Some(None) => continue, // test build of a game that isn't in the library
                    None => (game_for_new_source(&tx, &mut index, store, &e.title)?, false),
                };
                tx.execute(
                    "INSERT INTO game_source (game_id, store, store_game_id, installed, install_path, exe_path, launch_args,
                                              launch_uri, store_playtime_minutes, store_last_played, art_url, ownership,
                                              variant, store_title)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'owned', ?12, ?13)",
                    params![
                        game_id,
                        store,
                        e.id,
                        e.installed.is_some(),
                        path,
                        exe,
                        args,
                        e.launch_uri,
                        e.playtime_minutes.unwrap_or(0),
                        e.last_played,
                        e.art_url,
                        variant,
                        e.title
                    ],
                )?;
                added += 1;
            }
        }
    }

    // Copies the store no longer lists (refunded, filtered out, uninstalled offline installs).
    for (id, row) in &existing {
        if !seen.contains(id.as_str()) {
            remove_source(&tx, row.0, &mut removed_art)?;
            updated += 1;
        }
    }
    tx.commit()?;
    for f in removed_art {
        let _ = std::fs::remove_file(covers_dir.join(f));
    }
    Ok((added, updated))
}

/// Merges Steam data into the library. `installed` is the local scan (authoritative for install state).
/// `owned` is the Web API result and `family` the games borrowed through Steam Families (with your
/// playtime); either is `None` if it isn't configured or failed, and then that part is left alone.
/// `kind` classifies each app (game / test build of another game / not shown). Returns (added, updated).
pub fn apply_steam(
    conn: &mut Connection,
    installed: &[crate::stores::steam::InstalledApp],
    owned: Option<&[crate::stores::steam::OwnedGame]>,
    family: Option<&[crate::stores::steam::OwnedGame]>,
    kind: &dyn Fn(&str, &str) -> Kind,
    covers_dir: &Path,
) -> Result<(usize, usize)> {
    use crate::stores::steam;

    struct Existing {
        id: i64,
        game_id: i64,
        variant: bool,
        installed: bool,
        install_path: Option<String>,
        playtime: i64,
        last_played: Option<i64>,
        ownership: Option<String>,
    }
    struct Entry<'a> {
        name: &'a str,
        install_path: Option<String>,
        playtime: Option<i64>,
        last_played: Option<i64>,
        /// "owned" / "family"; None when we only know it's installed.
        ownership: Option<&'static str>,
    }

    let tx = conn.transaction()?;
    let existing: HashMap<String, Existing> = {
        let mut stmt = tx.prepare(
            "SELECT store_game_id, id, game_id, variant, installed, install_path, store_playtime_minutes,
                    store_last_played, ownership
             FROM game_source WHERE store = 'steam'",
        )?;
        stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                Existing {
                    id: r.get(1)?,
                    game_id: r.get(2)?,
                    variant: r.get(3)?,
                    installed: r.get(4)?,
                    install_path: r.get(5)?,
                    playtime: r.get(6)?,
                    last_played: r.get(7)?,
                    ownership: r.get(8)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?
    };

    let mut index = title_index(&tx)?;
    // Union of owned + family + installed. Owned wins over family.
    let mut entries: HashMap<String, Entry> = HashMap::new();
    for (list, ownership) in [(family, "family"), (owned, "owned")] {
        for g in list.unwrap_or_default() {
            entries.insert(
                g.appid.to_string(),
                Entry {
                    name: &g.name,
                    install_path: None,
                    playtime: Some(g.playtime_minutes),
                    last_played: g.last_played,
                    ownership: Some(ownership),
                },
            );
        }
    }
    for a in installed {
        let path = Some(a.install_dir.to_string_lossy().into_owned());
        entries.entry(a.appid.to_string()).and_modify(|e| e.install_path = path.clone()).or_insert(Entry {
            name: &a.name,
            install_path: path,
            playtime: None,
            last_played: None,
            ownership: None,
        });
    }
    let kinds: HashMap<String, Kind> = entries.iter().map(|(id, e)| (id.clone(), kind(id, e.name))).collect();

    let (mut added, mut updated) = (0, 0);
    let mut removed_art = Vec::new();
    for (appid, ex) in &existing {
        let entry = entries.get(appid);
        let k = kinds.get(appid);
        // A borrowed game that's no longer in the family library (and isn't installed).
        let left_family = family.is_some()
            && ex.ownership.as_deref() == Some("family")
            && entry.is_none_or(|e| e.ownership.is_none() && e.install_path.is_none());
        if matches!(k, Some(Kind::Drop)) || left_family {
            remove_source(&tx, ex.id, &mut removed_art)?;
            updated += 1;
        } else if let (Some(Kind::Variant(base)), false) = (k, ex.variant) {
            // Turned out to be a test build: fold it into its main game, or drop it if there's none.
            match index.get(base).copied().flatten().filter(|&main| main != ex.game_id) {
                Some(main) => move_to_game(&tx, ex.id, main, true, &mut removed_art)?,
                None => remove_source(&tx, ex.id, &mut removed_art)?,
            }
            updated += 1;
        }
    }
    entries.retain(|appid, _| !matches!(kinds.get(appid), Some(Kind::Drop)));

    // Games that were uninstalled since the last sync.
    for (appid, ex) in &existing {
        if ex.installed && !entries.get(appid).is_some_and(|e| e.install_path.is_some()) {
            tx.execute("UPDATE game_source SET installed = 0 WHERE id = ?1", [ex.id])?;
            updated += 1;
        }
    }

    // Real games first, so test builds added in the same sync can find their main game.
    let mut order: Vec<(&String, &Entry)> = entries.iter().collect();
    order.sort_by_key(|(id, _)| matches!(kinds.get(*id), Some(Kind::Variant(_))));
    for (appid, e) in order {
        let is_installed = e.install_path.is_some();
        match existing.get(appid) {
            Some(ex) => {
                let changed = ex.installed != is_installed
                    || (is_installed && ex.install_path != e.install_path)
                    || e.playtime.is_some_and(|p| p != ex.playtime)
                    || (e.last_played.is_some() && e.last_played != ex.last_played)
                    || (e.ownership.is_some() && e.ownership != ex.ownership.as_deref());
                if changed {
                    tx.execute(
                        "UPDATE game_source SET installed = ?2, install_path = COALESCE(?3, install_path),
                            store_playtime_minutes = COALESCE(?4, store_playtime_minutes),
                            store_last_played = COALESCE(?5, store_last_played),
                            ownership = COALESCE(?6, ownership), store_title = ?7
                         WHERE id = ?1",
                        params![ex.id, is_installed, e.install_path, e.playtime, e.last_played, e.ownership, e.name],
                    )?;
                    updated += 1;
                }
            }
            None => {
                let (game_id, variant) = match kinds.get(appid) {
                    // A test build only joins an existing main game; without one it stays out.
                    Some(Kind::Variant(base)) => match index.get(base).copied().flatten() {
                        Some(main) => (main, true),
                        None => continue,
                    },
                    _ => (game_for_new_source(&tx, &mut index, "steam", e.name)?, false),
                };
                tx.execute(
                    "INSERT INTO game_source (game_id, store, store_game_id, installed, install_path, launch_uri,
                                              store_playtime_minutes, store_last_played, ownership, variant, store_title)
                     VALUES (?1, 'steam', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        game_id,
                        appid,
                        is_installed,
                        e.install_path,
                        steam::launch_uri(appid),
                        e.playtime.unwrap_or(0),
                        e.last_played,
                        e.ownership,
                        variant,
                        e.name
                    ],
                )?;
                added += 1;
            }
        }
    }
    tx.commit()?;
    for f in removed_art {
        let _ = std::fs::remove_file(covers_dir.join(f));
    }
    Ok((added, updated))
}

/// Moves a store copy to another game (e.g. a test build into its main game), deleting the game
/// it leaves behind if that was its last copy.
fn move_to_game(tx: &rusqlite::Transaction, source_id: i64, game_id: i64, variant: bool, removed_art: &mut Vec<String>) -> Result<()> {
    let old: i64 = tx.query_row("SELECT game_id FROM game_source WHERE id = ?1", [source_id], |r| r.get(0))?;
    tx.execute("UPDATE game_source SET game_id = ?2, variant = ?3 WHERE id = ?1", params![source_id, game_id, variant])?;
    tx.execute("UPDATE play_session SET game_id = ?2 WHERE source_id = ?1", params![source_id, game_id])?;
    delete_if_orphan(tx, old, removed_art)
}

/// Joins cards that are the same game under different edition labels ("X" on Steam and
/// "X: Definitive Edition" on Epic) and were created before they could be matched. Only when
/// exactly two cards share the base title, one of them is the plain title, and no store has a
/// copy on both. The plain card stays; the other's copies, collections and favorite move to it.
/// Returns how many cards were joined.
pub fn merge_edition_splits(conn: &mut Connection, covers_dir: &Path) -> Result<usize> {
    let tx = conn.transaction()?;
    let cards: Vec<(i64, String)> = tx
        .prepare("SELECT id, title FROM game")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut groups: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    for (id, title) in cards {
        let key = crate::stores::steam::normalize_title(&title);
        groups.entry(crate::stores::edition_base(&key)).or_default().push((id, key));
    }
    let stores_of = |id: i64| -> Result<Vec<String>> {
        Ok(tx
            .prepare("SELECT DISTINCT store FROM game_source WHERE game_id = ?1 AND variant = 0")?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    };
    let mut removed_art = Vec::new();
    let mut joined = 0;
    for (base, cards) in groups {
        let [a, b] = cards.as_slice() else { continue };
        let (keep, merge) = match (a.1 == base, b.1 == base) {
            (true, false) => (a.0, b.0),
            (false, true) => (b.0, a.0),
            // Same title once normalized ("Assassins Creed" / "Assassin's Creed®"): keep the card
            // with more stores, else the older one.
            (true, true) => {
                let (sa, sb) = (stores_of(a.0)?.len(), stores_of(b.0)?.len());
                if sa > sb || (sa == sb && a.0 < b.0) { (a.0, b.0) } else { (b.0, a.0) }
            }
            (false, false) => continue,
        };
        let (keep_stores, merge_stores) = (stores_of(keep)?, stores_of(merge)?);
        if merge_stores.is_empty() || merge_stores.iter().any(|s| keep_stores.contains(s)) {
            continue;
        }
        tx.execute("INSERT OR IGNORE INTO collection_game (collection_id, game_id) SELECT collection_id, ?2 FROM collection_game WHERE game_id = ?1", params![merge, keep])?;
        tx.execute("UPDATE game SET favorite = MAX(favorite, (SELECT favorite FROM game WHERE id = ?1)) WHERE id = ?2", params![merge, keep])?;
        tx.execute("UPDATE play_session SET game_id = ?2 WHERE game_id = ?1", params![merge, keep])?;
        tx.execute("UPDATE game_source SET game_id = ?2 WHERE game_id = ?1", params![merge, keep])?;
        delete_if_orphan(&tx, merge, &mut removed_art)?;
        joined += 1;
    }
    tx.commit()?;
    for f in removed_art {
        let _ = std::fs::remove_file(covers_dir.join(f));
    }
    Ok(joined)
}

/// Deletes a store copy, and the game itself if that was its last copy (collecting its image files).
fn remove_source(tx: &rusqlite::Transaction, source_id: i64, removed_art: &mut Vec<String>) -> Result<()> {
    let game_id: i64 = tx.query_row("SELECT game_id FROM game_source WHERE id = ?1", [source_id], |r| r.get(0))?;
    tx.execute("DELETE FROM game_source WHERE id = ?1", [source_id])?;
    delete_if_orphan(tx, game_id, removed_art)
}

/// Deletes a game that has no real copy left (hidden test builds alone don't keep a card alive).
fn delete_if_orphan(tx: &rusqlite::Transaction, game_id: i64, removed_art: &mut Vec<String>) -> Result<()> {
    let orphan: bool = tx.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM game_source WHERE game_id = ?1 AND variant = 0)",
        [game_id],
        |r| r.get(0),
    )?;
    if orphan {
        let files: (Option<String>, Option<String>) =
            tx.query_row("SELECT cover_file, art_file FROM game WHERE id = ?1", [game_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        removed_art.extend([files.0, files.1].into_iter().flatten());
        tx.execute("DELETE FROM game WHERE id = ?1", [game_id])?;
    }
    Ok(())
}

/// Stable identity for a manual game: its normalized, lowercased executable path.
fn manual_store_id(exe: &Path) -> String {
    let abs: PathBuf = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    abs.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase()
}

/// The folder a manual game starts in: the given one if set, else the exe's folder.
fn working_dir(exe: &Path, dir: &Option<String>) -> Option<String> {
    non_empty(dir)
        .map(str::to_string)
        .or_else(|| exe.parent().map(|p| p.to_string_lossy().into_owned()))
}

fn non_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Connection, PathBuf, PathBuf) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("shelf-test-{}-{n}", std::process::id()));
        let covers = dir.join("covers");
        std::fs::create_dir_all(&covers).unwrap();
        let exe = dir.join("Some Game.exe");
        std::fs::write(&exe, b"").unwrap();
        (crate::db::open(Path::new(":memory:")).unwrap(), covers, exe)
    }

    fn input(exe: &Path) -> ManualGameInput {
        ManualGameInput { title: "The Witness".into(), exe_path: exe.to_string_lossy().into(), launch_args: Some("  ".into()), working_dir: None }
    }

    #[test]
    fn manual_game_lifecycle() {
        let (mut conn, covers, exe) = setup();
        let id = add_manual_game(&mut conn, &input(&exe)).unwrap();
        assert!(add_manual_game(&mut conn, &input(&exe)).is_err(), "duplicate exe must be rejected");

        // Tracked sessions count for manual games.
        let source_id: i64 = conn.query_row("SELECT id FROM game_source WHERE game_id = ?1", [id], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO play_session (game_id, source_id, started_at, ended_at) VALUES (?1, ?2, 1000, 1000 + 125 * 60)",
            params![id, source_id],
        )
        .unwrap();

        let c = create_collection(&conn, "Backlog").unwrap();
        assert!(create_collection(&conn, "backlog").is_err(), "names are case-insensitive unique");
        set_game_collection(&conn, id, c.id, true).unwrap();
        update_game(&conn, &covers, id, &GamePatch { title: None, favorite: Some(true), default_source_id: None }).unwrap();

        let games = list_games(&conn, &covers).unwrap();
        let g = &games[0];
        assert_eq!(g.sort_title, "witness");
        assert!(g.favorite && g.installed);
        assert_eq!(g.playtime_minutes, 125);
        assert_eq!(g.last_played, Some(1000 + 125 * 60));
        assert_eq!(g.collection_ids, vec![c.id]);
        assert_eq!(g.sources[0].launch_args, None, "blank args are stored as NULL");

        // Removing the exe marks the game as not installed on sync.
        std::fs::remove_file(&exe).unwrap();
        assert_eq!(sync_manual(&conn).unwrap(), 1);
        assert!(!list_games(&conn, &covers).unwrap()[0].installed);

        remove_game(&conn, &covers, id).unwrap();
        assert!(list_games(&conn, &covers).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(covers.parent().unwrap());
    }

    #[test]
    fn steam_merge() {
        use crate::stores::steam::{InstalledApp, OwnedGame};
        let (mut conn, covers, _) = setup();
        let owned = |appid, name: &str, mins| OwnedGame { appid, name: name.into(), playtime_minutes: mins, last_played: Some(5000), icon_hash: None };
        let inst = |appid, name: &str| InstalledApp { appid, name: name.into(), install_dir: PathBuf::from(format!(r"G:\s\{name}")) };

        let keep_all = |id: &str, name: &str| crate::stores::steam::kind(id.parse().unwrap_or(0), name, None);

        // First sync: two owned (one installed), one installed-only (family share), one tool, one playtest.
        let (added, _) = apply_steam(
            &mut conn,
            &[inst(620, "Portal 2"), inst(400, "Portal"), inst(228980, "Steamworks Common Redistributables")],
            Some(&[owned(620, "Portal 2", 90), owned(70, "Half-Life", 0), owned(999, "Some Game Playtest", 5)]),
            None,
            &keep_all,
            &covers,
        )
        .unwrap();
        assert_eq!(added, 3);

        // Store lookup later says Half-Life is software (pretend): it gets removed on the next sync.
        let not_hl = |id: &str, name: &str| if id == "70" { Kind::Drop } else { keep_all(id, name) };
        let (_, removed) = apply_steam(&mut conn, &[inst(620, "Portal 2"), inst(400, "Portal")], Some(&[owned(620, "Portal 2", 90), owned(70, "Half-Life", 0)]), None, &not_hl, &covers).unwrap();
        assert_eq!(removed, 1);
        assert!(!list_games(&conn, &covers).unwrap().iter().any(|g| g.title == "Half-Life"));
        let (added, _) =
            apply_steam(&mut conn, &[inst(620, "Portal 2"), inst(400, "Portal")], Some(&[owned(620, "Portal 2", 90), owned(70, "Half-Life", 0)]), None, &keep_all, &covers).unwrap();
        assert_eq!(added, 1);
        let games = list_games(&conn, &covers).unwrap();
        let by = |t: &str| games.iter().find(|g| g.title == t).unwrap();
        assert!(by("Portal 2").installed && !by("Half-Life").installed && by("Portal").installed);
        assert_eq!(by("Portal 2").playtime_minutes, 90);

        // User renames a game; a resync must not overwrite that.
        let p2 = by("Portal 2").id;
        update_game(&conn, &covers, p2, &GamePatch { title: Some("Portal Two".into()), favorite: None, default_source_id: None })
            .unwrap();

        // Second sync with API down: Portal 2 uninstalled, playtime must be kept.
        let (added, updated) = apply_steam(&mut conn, &[inst(400, "Portal")], None, None, &keep_all, &covers).unwrap();
        assert_eq!((added, updated), (0, 1));
        let g = list_games(&conn, &covers).unwrap().into_iter().find(|g| g.id == p2).unwrap();
        assert_eq!(g.title, "Portal Two");
        assert!(!g.installed);
        assert_eq!(g.playtime_minutes, 90);

        // Nothing changed -> nothing updated.
        assert_eq!(apply_steam(&mut conn, &[inst(400, "Portal")], None, None, &keep_all, &covers).unwrap(), (0, 0));
        let _ = std::fs::remove_dir_all(covers.parent().unwrap());
    }

    #[test]
    fn steam_family_library() {
        use crate::stores::steam::{InstalledApp, OwnedGame};
        let (mut conn, covers, _) = setup();
        let g = |appid, name: &str, mins| OwnedGame { appid, name: name.into(), playtime_minutes: mins, last_played: None, icon_hash: None };
        let keep = |id: &str, name: &str| crate::stores::steam::kind(id.parse().unwrap_or(0), name, None);
        let ownership = |conn: &Connection, appid: &str| -> Option<String> {
            conn.query_row("SELECT ownership FROM game_source WHERE store_game_id = ?1", [appid], |r| r.get(0)).ok().flatten()
        };

        // Borrowed game (installed) + one I also own myself.
        let installed = [InstalledApp { appid: 50, name: "Borrowed".into(), install_dir: PathBuf::from(r"G:\s\B") }];
        apply_steam(&mut conn, &installed, Some(&[g(60, "Mine", 10)]), Some(&[g(50, "Borrowed", 30), g(60, "Mine", 0)]), &keep, &covers)
            .unwrap();
        assert_eq!(ownership(&conn, "50").as_deref(), Some("family"));
        assert_eq!(ownership(&conn, "60").as_deref(), Some("owned"), "owning it myself wins");
        let games = list_games(&conn, &covers).unwrap();
        assert_eq!(games.iter().find(|x| x.title == "Borrowed").unwrap().playtime_minutes, 30);

        // Family call failed this time: borrowed game stays untouched.
        apply_steam(&mut conn, &installed, Some(&[g(60, "Mine", 10)]), None, &keep, &covers).unwrap();
        assert_eq!(ownership(&conn, "50").as_deref(), Some("family"));

        // Still installed but no longer shared: kept (installed). Uninstalled too: removed.
        apply_steam(&mut conn, &installed, Some(&[g(60, "Mine", 10)]), Some(&[]), &keep, &covers).unwrap();
        assert!(ownership(&conn, "50").is_some());
        apply_steam(&mut conn, &[], Some(&[g(60, "Mine", 10)]), Some(&[]), &keep, &covers).unwrap();
        assert!(!list_games(&conn, &covers).unwrap().iter().any(|x| x.title == "Borrowed"));
        let _ = std::fs::remove_dir_all(covers.parent().unwrap());
    }

    #[test]
    fn edition_labels_merge_into_the_base_game() {
        use crate::stores::steam::OwnedGame;
        use crate::stores::StoreEntry;
        let (mut conn, covers, _) = setup();
        let keep = |id: &str, name: &str| crate::stores::steam::kind(id.parse().unwrap_or(0), name, None);
        let owned = |appid: u32, name: &str| OwnedGame { appid, name: name.into(), playtime_minutes: 60, last_played: None, icon_hash: None };
        apply_steam(&mut conn, &[], Some(&[owned(1, "Tomb Raider"), owned(2, "Mass Effect")]), None, &keep, &covers).unwrap();
        let entry = |id: &str, title: &str| StoreEntry {
            id: id.into(),
            title: title.into(),
            installed: None,
            playtime_minutes: Some(30),
            last_played: None,
            launch_uri: None,
            art_url: None,
            variant_of: None,
        };
        // A new Epic copy with an edition label joins the plain Steam card; a different product doesn't.
        apply_store(&mut conn, "epic", &[entry("tr", "Tomb Raider GAME OF THE YEAR EDITION"), entry("me", "Mass Effect Legendary Edition")], &covers)
            .unwrap();
        let games = list_games(&conn, &covers).unwrap();
        assert_eq!(games.len(), 3);
        assert_eq!(games.iter().find(|g| g.title == "Tomb Raider").unwrap().playtime_minutes, 90);

        // Cards split before this rule existed are joined by the merge pass (keeping the plain title).
        for (title, store, minutes, favorite) in [("Shadow of the Tomb Raider: Definitive Edition", "epic", 45, 1), ("Shadow of the Tomb Raider", "steam", 60, 0)] {
            conn.execute("INSERT INTO game (title, sort_title, added_at, favorite) VALUES (?1, ?1, 0, ?2)", params![title, favorite]).unwrap();
            let id = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO game_source (game_id, store, store_game_id, store_playtime_minutes) VALUES (?1, ?2, 'sottr', ?3)",
                params![id, store, minutes],
            )
            .unwrap();
        }
        assert_eq!(list_games(&conn, &covers).unwrap().len(), 5);
        assert_eq!(merge_edition_splits(&mut conn, &covers).unwrap(), 1);
        let games = list_games(&conn, &covers).unwrap();
        assert_eq!(games.len(), 4);
        let sottr = games.iter().find(|g| g.title == "Shadow of the Tomb Raider").unwrap();
        assert_eq!((sottr.sources.len(), sottr.playtime_minutes, sottr.favorite), (2, 105, true));
        assert_eq!(merge_edition_splits(&mut conn, &covers).unwrap(), 0, "nothing left to join");

        // Spelled with and without an apostrophe: the same game, joined into one card.
        let (_, _) = apply_store(&mut conn, "ubisoft", &[entry("acs", "Assassin's Creed® Syndicate")], &covers).unwrap();
        apply_store(&mut conn, "gog", &[entry("acs", "Assassins Creed Syndicate")], &covers).unwrap();
        let games = list_games(&conn, &covers).unwrap();
        assert_eq!(games.iter().filter(|g| g.title.contains("Syndicate")).count(), 1, "matched on creation");
        conn.execute("INSERT INTO game (title, sort_title, added_at) VALUES ('Assassins Creed Syndicate', 'a', 0)", []).unwrap();
        let split = conn.last_insert_rowid();
        conn.execute("INSERT INTO game_source (game_id, store, store_game_id) VALUES (?1, 'epic', 'acs')", [split]).unwrap();
        assert_eq!(merge_edition_splits(&mut conn, &covers).unwrap(), 1, "an existing split card is joined");
        let games = list_games(&conn, &covers).unwrap();
        let acs: Vec<_> = games.iter().filter(|g| g.title.contains("Syndicate")).collect();
        assert_eq!((acs.len(), acs[0].sources.len()), (1, 3));
    }

    #[test]
    fn stores_merge_into_one_card() {
        use crate::stores::steam::OwnedGame;
        use crate::stores::{Install, StoreEntry};
        let (mut conn, covers, _) = setup();
        let keep = |id: &str, name: &str| crate::stores::steam::kind(id.parse().unwrap_or(0), name, None);
        apply_steam(&mut conn, &[], Some(&[OwnedGame { appid: 1, name: "Control".into(), playtime_minutes: 60, last_played: None, icon_hash: None }]), None, &keep, &covers)
            .unwrap();

        let entry = |id: &str, title: &str, installed: bool| StoreEntry {
            id: id.into(),
            title: title.into(),
            installed: installed.then(|| Install { path: r"D:\Games\X".into(), exe: Some(r"D:\Games\X\x.exe".into()), args: None }),
            playtime_minutes: Some(30),
            last_played: None,
            launch_uri: None,
            art_url: Some("https://art".into()),
            variant_of: None,
        };
        // "CONTROL™" on Epic joins the Steam card; a different game gets its own.
        let (added, _) = apply_store(&mut conn, "epic", &[entry("ctl", "CONTROL™", false), entry("cel", "Celeste", true)], &covers).unwrap();
        assert_eq!(added, 2);
        let games = list_games(&conn, &covers).unwrap();
        assert_eq!(games.len(), 2);
        let control = games.iter().find(|g| g.title == "Control").unwrap();
        assert_eq!(control.sources.len(), 2);
        assert_eq!(control.playtime_minutes, 90, "playtime adds up across stores");
        assert!(games.iter().find(|g| g.title == "Celeste").unwrap().installed);

        // Two copies from the same store never merge into one card.
        let (added, _) = apply_store(&mut conn, "epic", &[entry("ctl", "CONTROL™", false), entry("cel", "Celeste", true), entry("cel2", "Celeste", false)], &covers).unwrap();
        assert_eq!(added, 1);
        assert_eq!(list_games(&conn, &covers).unwrap().len(), 3);

        // No longer listed by the store: removed, and the Steam copy of Control stays.
        apply_store(&mut conn, "epic", &[], &covers).unwrap();
        let games = list_games(&conn, &covers).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].sources.len(), 1);
        let _ = std::fs::remove_dir_all(covers.parent().unwrap());
    }

    #[test]
    fn test_builds_count_toward_main_game() {
        use crate::stores::steam::{InstalledApp, OwnedGame};
        use crate::stores::StoreEntry;
        let (mut conn, covers, _) = setup();
        let kind = |id: &str, name: &str| crate::stores::steam::kind(id.parse().unwrap_or(0), name, None);
        let g = |appid, name: &str, mins| OwnedGame { appid, name: name.into(), playtime_minutes: mins, last_played: None, icon_hash: None };
        // Steam: the main game, its staging branch (installed!), and an orphan playtest.
        let installed = [InstalledApp { appid: 2, name: "Rust - Staging Branch".into(), install_dir: PathBuf::from(r"G:\s\RS") }];
        apply_steam(
            &mut conn,
            &installed,
            Some(&[g(1, "Rust", 600), g(2, "Rust - Staging Branch", 60), g(3, "Nothing Here Playtest", 30)]),
            None,
            &kind,
            &covers,
        )
        .unwrap();
        // Epic: the same game's experimental build.
        let exp = StoreEntry {
            id: "rexp".into(),
            title: "Rust Experimental".into(),
            installed: None,
            playtime_minutes: Some(15),
            last_played: None,
            launch_uri: None,
            art_url: None,
            variant_of: Some("rust".into()),
        };
        apply_store(&mut conn, "epic", &[exp], &covers).unwrap();

        let games = list_games(&conn, &covers).unwrap();
        assert_eq!(games.len(), 1, "test builds never get their own card");
        let rust = &games[0];
        assert_eq!(rust.playtime_minutes, 600 + 60 + 15, "their hours count for the main game");
        assert!(!rust.installed, "an installed test build doesn't make the main game installed");
        assert_eq!(rust.sources.iter().filter(|s| s.variant).count(), 2);
        assert_eq!(
            rust.sources.iter().find(|s| s.store == "epic").and_then(|s| s.store_title.as_deref()),
            Some("Rust Experimental")
        );

        // Main game dropped (e.g. reclassified): its test builds go with it.
        apply_steam(&mut conn, &[], Some(&[g(1, "Rust", 600)]), None, &|_: &str, _: &str| Kind::Drop, &covers).unwrap();
        assert!(list_games(&conn, &covers).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(covers.parent().unwrap());
    }

    #[test]
    fn sort_titles() {
        assert_eq!(sort_title("The Witcher 3"), "witcher 3");
        assert_eq!(sort_title("A Plague Tale"), "plague tale");
        assert_eq!(sort_title("Theme Hospital"), "theme hospital");
    }
}
