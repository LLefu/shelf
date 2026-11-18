use crate::db::{now, sort_title};
use crate::error::{Error, Result};
use crate::models::*;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Loads the full library with sources, collections and computed playtime.
pub fn list_games(conn: &Connection, covers_dir: &Path) -> Result<Vec<Game>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, sort_title, favorite, hidden, cover_file, default_source_id, added_at
         FROM game",
    )?;
    let mut games: Vec<Game> = stmt
        .query_map([], |r| {
            let cover: Option<String> = r.get(5)?;
            Ok(Game {
                id: r.get(0)?,
                title: r.get(1)?,
                sort_title: r.get(2)?,
                favorite: r.get(3)?,
                hidden: r.get(4)?,
                cover_path: cover.map(|f| covers_dir.join(f).to_string_lossy().into_owned()),
                default_source_id: r.get(6)?,
                added_at: r.get(7)?,
                installed: false,
                playtime_minutes: 0,
                last_played: None,
                sources: Vec::new(),
                collection_ids: Vec::new(),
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
                store_playtime_minutes, store_last_played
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

    let mut stmt = conn.prepare("SELECT game_id, collection_id FROM collection_game")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (game_id, collection_id) = row?;
        if let Some(&i) = index.get(&game_id) {
            games[i].collection_ids.push(collection_id);
        }
    }

    for game in &mut games {
        game.installed = game.sources.iter().any(|s| s.installed);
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

pub fn update_game(conn: &Connection, id: i64, patch: &GamePatch) -> Result<()> {
    if let Some(title) = &patch.title {
        let title = title.trim();
        if title.is_empty() {
            return Err("Title can't be empty".into());
        }
        conn.execute(
            "UPDATE game SET title = ?2, sort_title = ?3 WHERE id = ?1",
            params![id, title, sort_title(title)],
        )?;
    }
    if let Some(v) = patch.favorite {
        conn.execute("UPDATE game SET favorite = ?2 WHERE id = ?1", params![id, v])?;
    }
    if let Some(v) = patch.hidden {
        conn.execute("UPDATE game SET hidden = ?2 WHERE id = ?1", params![id, v])?;
    }
    if let Some(v) = patch.default_source_id {
        conn.execute("UPDATE game SET default_source_id = ?2 WHERE id = ?1", params![id, v])?;
    }
    Ok(())
}

pub fn remove_game(conn: &Connection, covers_dir: &Path, id: i64) -> Result<()> {
    let cover: Option<Option<String>> = conn
        .query_row("SELECT cover_file FROM game WHERE id = ?1", [id], |r| r.get(0))
        .optional()?;
    conn.execute("DELETE FROM game WHERE id = ?1", [id])?;
    if let Some(Some(file)) = cover {
        let _ = std::fs::remove_file(covers_dir.join(file));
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

/// Refreshes install status. For now only manual games; store integrations hook in here later.
pub fn sync(conn: &Connection) -> Result<SyncReport> {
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
    Ok(SyncReport { checked: rows.len(), changed })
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
        let dir = std::env::temp_dir().join(format!("shelf-test-{}-{}", std::process::id(), now()));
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
        update_game(&conn, id, &GamePatch { title: None, favorite: Some(true), hidden: None, default_source_id: None }).unwrap();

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
        assert_eq!(sync(&conn).unwrap().changed, 1);
        assert!(!list_games(&conn, &covers).unwrap()[0].installed);

        remove_game(&conn, &covers, id).unwrap();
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
