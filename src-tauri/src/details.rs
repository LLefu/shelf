//! A game's detail page: store info (description, developer, banner art…) looked up once and
//! saved, plus the sessions Shelf tracked.

use crate::db::now;
use crate::error::Result;
use crate::stores::{gog, steam};
use crate::sync::{download_first, image_ext};
use crate::AppState;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// When no store knew a game, look again after this long.
const RETRY_NOT_FOUND_SECS: i64 = 7 * 24 * 3600;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDetails {
    /// False when no store knew the game: the page shows only what Shelf has itself.
    pub found: bool,
    pub description: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub metacritic: Option<i64>,
    /// The game's page on Metacritic.
    pub metacritic_url: Option<String>,
    /// Wide banner image (absolute path), if one was found.
    pub hero_path: Option<String>,
    /// Transparent logo image (absolute path), if one was found.
    pub logo_path: Option<String>,
}

/// The game's details: saved ones right away, otherwise looked up now (Steam, by the game's
/// Steam copy or its title; then GOG's catalog for GOG games) and saved for next time.
pub async fn get(app: &AppHandle, game_id: i64) -> Result<GameDetails> {
    let state = app.state::<AppState>();
    let covers = state.covers_dir.clone();
    let (cached, title, steam_id, gog_id) = {
        let conn = state.conn();
        let title: String = conn.query_row("SELECT title FROM game WHERE id = ?1", [game_id], |r| r.get(0))?;
        (read(&conn, &covers, game_id)?, title, source_id(&conn, game_id, "steam")?, source_id(&conn, game_id, "gog")?)
    };
    if let Some((details, fetched_at, art_done)) = cached {
        // Looked up in the background without art: fetch it all now, art included.
        if art_done && (details.found || now() - fetched_at < RETRY_NOT_FOUND_SECS) {
            return Ok(details);
        }
    }
    let mut found = fetch(&state.http, &covers, game_id, &title, steam_id, gog_id, true).await;
    let conn = state.conn();
    // Art fetched again (e.g. the store updated it) is saved under new names: drop the old files,
    // or keep them when nothing new came.
    let (old_hero, old_logo): (Option<String>, Option<String>) = conn
        .query_row("SELECT hero_file, logo_file FROM game_details WHERE game_id = ?1", [game_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .unwrap_or_default();
    for (old, new) in [(old_hero, &mut found.hero_file), (old_logo, &mut found.logo_file)] {
        match (old, new.is_some()) {
            (Some(old), true) if Some(&old) != new.as_ref() => {
                let _ = std::fs::remove_file(covers.join(old));
            }
            (Some(old), false) => *new = Some(old),
            _ => {}
        }
    }
    save(&conn, game_id, &found, true)?;
    Ok(read(&conn, &covers, game_id)?.map(|(d, _, _)| d).unwrap_or_default())
}

/// Seconds between background lookups: Steam's store API allows about 200 requests per 5 minutes.
const BACKGROUND_PACE: std::time::Duration = std::time::Duration::from_millis(1600);

/// Looks up details (text only) for every game that has none yet, one at a time, so genre and
/// developer filters work across the library. Runs once at a time; the library refreshes as it goes.
pub fn spawn_background(app: AppHandle) {
    use std::sync::atomic::Ordering;
    use tauri::Emitter;
    if app.state::<AppState>().details_running.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let todo: Vec<(i64, String, Option<String>, Option<String>)> = {
            let conn = state.conn();
            let cutoff = now() - RETRY_NOT_FOUND_SECS;
            let ids: Vec<(i64, String)> = conn
                .prepare(
                    "SELECT g.id, g.title FROM game g LEFT JOIN game_details d ON d.game_id = g.id
                     WHERE d.game_id IS NULL OR (d.found = 0 AND d.fetched_at < ?1)
                     ORDER BY g.id",
                )
                .and_then(|mut s| s.query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
                .unwrap_or_default();
            ids.into_iter()
                .map(|(id, title)| {
                    let steam = source_id(&conn, id, "steam").ok().flatten();
                    let gog = source_id(&conn, id, "gog").ok().flatten();
                    (id, title, steam, gog)
                })
                .collect()
        };
        let covers = state.covers_dir.clone();
        for (n, (game_id, title, steam_id, gog_id)) in todo.into_iter().enumerate() {
            let found = fetch(&state.http, &covers, game_id, &title, steam_id, gog_id, false).await;
            // A page opened meanwhile may have saved full details (with art): keep those.
            let already = state.conn().query_row("SELECT 1 FROM game_details WHERE game_id = ?1 AND found = 1", [game_id], |_| Ok(())).is_ok();
            if !already {
                let _ = save(&state.conn(), game_id, &found, false);
            }
            if n % 20 == 19 {
                let _ = app.emit("library-updated", ());
            }
            tokio::time::sleep(BACKGROUND_PACE).await;
        }
        let _ = app.emit("library-updated", ());
        state.details_running.store(false, Ordering::SeqCst);
    });
}

fn source_id(conn: &Connection, game_id: i64, store: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT store_game_id FROM game_source WHERE game_id = ?1 AND store = ?2 AND variant = 0 ORDER BY id LIMIT 1",
            params![game_id, store],
            |r| r.get(0),
        )
        .optional()?)
}

/// Saved details, when they were looked up, and whether their art was fetched.
fn read(conn: &Connection, covers: &Path, game_id: i64) -> Result<Option<(GameDetails, i64, bool)>> {
    let list = |s: Option<String>| -> Vec<String> {
        s.map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
    };
    let file = |f: Option<String>| -> Option<String> {
        f.map(|f| covers.join(f)).filter(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
    };
    Ok(conn
        .query_row(
            "SELECT found, description, developers, publishers, release_date, genres, metacritic, hero_file, logo_file, fetched_at,
                    art_done, metacritic_url
             FROM game_details WHERE game_id = ?1",
            [game_id],
            |r| {
                Ok((
                    GameDetails {
                        found: r.get(0)?,
                        description: r.get(1)?,
                        developers: list(r.get(2)?),
                        publishers: list(r.get(3)?),
                        release_date: r.get(4)?,
                        genres: list(r.get(5)?),
                        metacritic: r.get(6)?,
                        metacritic_url: r.get(11)?,
                        hero_path: file(r.get(7)?),
                        logo_path: file(r.get(8)?),
                    },
                    r.get(9)?,
                    r.get(10)?,
                ))
            },
        )
        .optional()?)
}

/// Details as looked up, with art as file names inside the covers folder.
#[derive(Default)]
struct Found {
    description: Option<String>,
    developers: Vec<String>,
    publishers: Vec<String>,
    release_date: Option<String>,
    genres: Vec<String>,
    metacritic: Option<i64>,
    metacritic_url: Option<String>,
    hero_file: Option<String>,
    logo_file: Option<String>,
}

impl Found {
    fn any(&self) -> bool {
        self.description.is_some() || self.hero_file.is_some() || !self.developers.is_empty() || !self.genres.is_empty()
    }
}

/// Saves looked-up details; `art_done` says whether art was part of the lookup.
fn save(conn: &Connection, game_id: i64, f: &Found, art_done: bool) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO game_details
           (game_id, found, description, developers, publishers, release_date, genres, metacritic, hero_file, logo_file,
            fetched_at, art_done, metacritic_url)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            game_id,
            f.any(),
            f.description,
            (!f.developers.is_empty()).then(|| f.developers.join("\n")),
            (!f.publishers.is_empty()).then(|| f.publishers.join("\n")),
            f.release_date,
            (!f.genres.is_empty()).then(|| f.genres.join("\n")),
            f.metacritic,
            f.hero_file,
            f.logo_file,
            now(),
            art_done,
            f.metacritic_url
        ],
    )?;
    Ok(())
}

async fn fetch(
    client: &reqwest::Client,
    covers: &Path,
    game_id: i64,
    title: &str,
    steam_id: Option<String>,
    gog_id: Option<String>,
    with_art: bool,
) -> Found {
    let mut f = Found::default();
    let appid = match steam_id {
        Some(id) => Some(id),
        None => steam::find_app_by_title(client, title).await.map(|id| id.to_string()),
    };

    if let Some(appid) = &appid {
        if let Some(d) = steam::app_details(client, appid).await {
            f.description = d.description;
            f.developers = d.developers;
            f.publishers = d.publishers;
            f.release_date = d.release_date;
            f.genres = d.genres;
            f.metacritic = d.metacritic;
            f.metacritic_url = d.metacritic_url;
        }
    }
    if let Some(appid) = appid.as_ref().filter(|_| with_art) {
        let root = steam::steam_root();
        // The store's exact current banner first: Steam's own cache can still hold an older one.
        let exact = steam::store_hero_urls(client, appid).await;
        let local_hero = root.as_deref().and_then(|r| steam::local_hero(r, appid));
        // Timestamped names, so art fetched again never shows a cached copy of the old file.
        let stamp = now();
        let hero_file = format!("hero-{game_id}-{stamp}.jpg");
        f.hero_file = match download_first(client, &exact, &covers.join(&hero_file)).await {
            true => Some(hero_file.clone()),
            false => save_image(client, covers, local_hero, &steam::hero_urls(appid), &hero_file).await,
        };
        let local_logo = root.as_deref().and_then(|r| steam::local_logo(r, appid));
        f.logo_file =
            save_image(client, covers, local_logo, &steam::logo_urls(appid), &format!("logo-{game_id}-{stamp}.png")).await;
    }

    // GOG's catalog fills in what Steam didn't have.
    if let Some(gog_id) = gog_id.filter(|_| f.description.is_none() || (with_art && f.hero_file.is_none())) {
        if let Some(d) = gog::product_details(client, &gog_id).await {
            if f.description.is_none() {
                f.description = d.description;
                f.developers = d.developers;
                f.publishers = d.publishers;
                f.release_date = d.release_date;
                f.genres = d.genres;
            }
            if f.hero_file.is_none() && with_art {
                if let Some(url) = d.background_url {
                    let file = format!("hero-{game_id}-{}.{}", now(), image_ext(&url));
                    f.hero_file = save_image(client, covers, None, &[url], &file).await;
                }
            }
        }
    }
    f
}

/// Copies a local image, or else downloads the first URL that works, to `file` in the covers
/// folder. Returns the file name on success.
async fn save_image(client: &reqwest::Client, covers: &Path, local: Option<PathBuf>, urls: &[String], file: &str) -> Option<String> {
    let dest = covers.join(file);
    let ok = local.is_some_and(|src| std::fs::copy(src, &dest).is_ok()) || download_first(client, urls, &dest).await;
    ok.then(|| file.to_string())
}

// ---------- sessions ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub started_at: i64,
    pub ended_at: i64,
    /// The store copy that was played, if known.
    pub store: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sessions {
    pub count: i64,
    pub total_seconds: i64,
    pub first_played: Option<i64>,
    /// The most recent sessions, newest first.
    pub recent: Vec<Session>,
}

/// One tracked session of any game, for the home page's activity charts.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayedSession {
    pub game_id: i64,
    pub started_at: i64,
    pub ended_at: i64,
}

/// Every session that was still going at or after `since` (unix seconds), oldest first, and when
/// Shelf tracked its first session at all (so the page can say how far back its data goes).
pub fn sessions_since(conn: &Connection, since: i64) -> Result<(Vec<PlayedSession>, Option<i64>)> {
    let list = conn
        .prepare("SELECT game_id, started_at, ended_at FROM play_session WHERE ended_at >= ?1 ORDER BY started_at")?
        .query_map([since], |r| Ok(PlayedSession { game_id: r.get(0)?, started_at: r.get(1)?, ended_at: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let first = conn.query_row("SELECT MIN(started_at) FROM play_session", [], |r| r.get(0))?;
    Ok((list, first))
}

/// The sessions Shelf tracked for a game.
pub fn sessions(conn: &Connection, game_id: i64, limit: i64) -> Result<Sessions> {
    let (count, total_seconds, first_played) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(ended_at - started_at), 0), MIN(started_at) FROM play_session WHERE game_id = ?1",
        [game_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let recent = conn
        .prepare(
            "SELECT p.started_at, p.ended_at, s.store FROM play_session p
             LEFT JOIN game_source s ON s.id = p.source_id
             WHERE p.game_id = ?1 ORDER BY p.started_at DESC LIMIT ?2",
        )?
        .query_map(params![game_id, limit], |r| Ok(Session { started_at: r.get(0)?, ended_at: r.get(1)?, store: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Sessions { count, total_seconds, first_played, recent })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(name: &str) -> Connection {
        let path = std::env::temp_dir().join(format!("shelf-details-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let conn = crate::db::open(&path).unwrap();
        conn.execute("INSERT INTO game (id, title, sort_title, added_at) VALUES (1, 'Hades', 'hades', 0)", []).unwrap();
        conn
    }

    #[test]
    fn details_are_saved_and_read_back() {
        let conn = db("saved");
        let covers = std::env::temp_dir();
        assert!(read(&conn, &covers, 1).unwrap().is_none());
        let found = Found {
            description: Some("Defy the god of the dead.".into()),
            developers: vec!["Supergiant Games".into()],
            genres: vec!["Action".into(), "Roguelike".into()],
            metacritic: Some(93),
            hero_file: Some("hero-missing-file.jpg".into()),
            ..Default::default()
        };
        save(&conn, 1, &found, false).unwrap();
        let (d, _, art_done) = read(&conn, &covers, 1).unwrap().unwrap();
        assert!(d.found);
        // Saved by the background lookup: the page fetches the art when it opens.
        assert!(!art_done);
        assert_eq!(d.genres, ["Action", "Roguelike"]);
        assert_eq!(d.developers, ["Supergiant Games"]);
        assert!(d.publishers.is_empty());
        // Art whose file is gone isn't offered to the page.
        assert_eq!(d.hero_path, None);

        save(&conn, 1, &Found::default(), true).unwrap();
        assert!(!read(&conn, &covers, 1).unwrap().unwrap().0.found);
    }

    /// Looks up details for one game per store from your library (read-only; art goes to a temp
    /// folder): `cargo test details_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn details_live() {
        let db = PathBuf::from(std::env::var("APPDATA").unwrap()).join(r"com.tommy.shelf\shelf.db");
        let conn = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let covers = std::env::temp_dir().join("shelf-details-live");
        std::fs::create_dir_all(&covers).unwrap();
        let client = reqwest::Client::builder().user_agent("Shelf-test").build().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        for store in ["steam", "gog", "epic", "ea", "ubisoft", "battlenet", "manual"] {
            let games: Vec<(i64, String)> = conn
                .prepare(
                    "SELECT g.id, g.title FROM game g JOIN game_source s ON s.game_id = g.id
                     WHERE s.store = ?1 AND s.variant = 0 GROUP BY g.id ORDER BY g.id LIMIT 2",
                )
                .unwrap()
                .query_map([store], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .flatten()
                .collect();
            for (id, title) in games {
                let (steam_id, gog_id) = (source_id(&conn, id, "steam").unwrap(), source_id(&conn, id, "gog").unwrap());
                let f = rt.block_on(fetch(&client, &covers, id, &title, steam_id, gog_id, true));
                println!(
                    "[{store}] {title}: desc {} | dev {:?} | pub {:?} | {:?} | genres {:?} | meta {:?} | hero {} | logo {}",
                    f.description.as_deref().map(|d| d.chars().count()).unwrap_or(0),
                    f.developers,
                    f.publishers,
                    f.release_date,
                    f.genres,
                    f.metacritic,
                    f.hero_file.is_some(),
                    f.logo_file.is_some()
                );
            }
        }
    }

    #[test]
    fn sessions_since_includes_ones_still_going_at_the_start() {
        let conn = db("since");
        for (start, end) in [(100, 160), (500, 800), (300, 330)] {
            conn.execute("INSERT INTO play_session (game_id, started_at, ended_at) VALUES (1, ?1, ?2)", [start, end]).unwrap();
        }
        let (list, first) = sessions_since(&conn, 320).unwrap();
        assert_eq!(list.iter().map(|s| s.started_at).collect::<Vec<_>>(), [300, 500]);
        assert_eq!(first, Some(100));
    }

    #[test]
    fn sessions_newest_first() {
        let conn = db("sessions");
        for (start, end) in [(100, 160), (500, 800), (300, 330)] {
            conn.execute("INSERT INTO play_session (game_id, started_at, ended_at) VALUES (1, ?1, ?2)", [start, end]).unwrap();
        }
        let s = sessions(&conn, 1, 2).unwrap();
        assert_eq!((s.count, s.total_seconds, s.first_played), (3, 390, Some(100)));
        assert_eq!(s.recent.iter().map(|x| x.started_at).collect::<Vec<_>>(), [500, 300]);
    }
}
