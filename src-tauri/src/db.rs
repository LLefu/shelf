use rusqlite::Connection;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Schema migrations, applied in order. Index + 1 is stored in `PRAGMA user_version`.
/// Never edit a released migration — append a new one.
const MIGRATIONS: &[&str] = &[r#"
CREATE TABLE game (
    id                INTEGER PRIMARY KEY,
    title             TEXT    NOT NULL,
    sort_title        TEXT    NOT NULL,
    favorite          INTEGER NOT NULL DEFAULT 0,
    hidden            INTEGER NOT NULL DEFAULT 0,
    cover_file        TEXT,
    default_source_id INTEGER,
    added_at          INTEGER NOT NULL
);

-- One copy of a game on one store. Several sources can point at the same game (merged tile).
CREATE TABLE game_source (
    id                     INTEGER PRIMARY KEY,
    game_id                INTEGER NOT NULL REFERENCES game(id) ON DELETE CASCADE,
    store                  TEXT    NOT NULL,
    store_game_id          TEXT    NOT NULL,
    installed              INTEGER NOT NULL DEFAULT 0,
    install_path           TEXT,
    exe_path               TEXT,
    launch_args            TEXT,
    launch_uri             TEXT,
    store_playtime_minutes INTEGER NOT NULL DEFAULT 0,
    store_last_played      INTEGER,
    UNIQUE (store, store_game_id)
);
CREATE INDEX idx_source_game ON game_source(game_id);

CREATE TABLE collection (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE collection_game (
    collection_id INTEGER NOT NULL REFERENCES collection(id) ON DELETE CASCADE,
    game_id       INTEGER NOT NULL REFERENCES game(id) ON DELETE CASCADE,
    PRIMARY KEY (collection_id, game_id)
);

-- Sessions tracked by Shelf itself. ended_at is updated periodically while running,
-- so a crash or closing Shelf mid-session loses at most a few seconds.
CREATE TABLE play_session (
    id         INTEGER PRIMARY KEY,
    game_id    INTEGER NOT NULL REFERENCES game(id) ON DELETE CASCADE,
    source_id  INTEGER REFERENCES game_source(id) ON DELETE SET NULL,
    started_at INTEGER NOT NULL,
    ended_at   INTEGER NOT NULL
);
CREATE INDEX idx_session_game ON play_session(game_id);

CREATE TABLE setting (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#,
// 2: store-provided art. `cover_file` stays the user's custom cover and wins over `art_file`.
r#"
ALTER TABLE game ADD COLUMN art_file TEXT;
ALTER TABLE game ADD COLUMN art_checked_at INTEGER;
"#,
// 3: hiding was removed (the `hidden` column stays but is unused); Steam app types; achievements.
r#"
UPDATE game SET hidden = 0;

-- What the Steam store says an app is (0 = game, 6 = software, 12 = playtest, ...).
-- app_type NULL = not on the store (delisted, or a beta branch / tool).
CREATE TABLE steam_app (
    appid      TEXT PRIMARY KEY,
    app_type   INTEGER,
    checked_at INTEGER NOT NULL
);

ALTER TABLE game_source ADD COLUMN ach_unlocked INTEGER;
ALTER TABLE game_source ADD COLUMN ach_total INTEGER;
ALTER TABLE game_source ADD COLUMN ach_checked_at INTEGER;
"#,
// 4: Steam ownership: 'owned' (your own copy) or 'family' (borrowed through Steam Families).
r#"
ALTER TABLE game_source ADD COLUMN ownership TEXT;
"#,
// 5: the Steam Web API key option was removed (Steam sign-in covers everything).
r#"
DELETE FROM setting WHERE key = 'steam_id';
"#,
// 6: Epic + GOG: portrait art URL from a store's catalog; catalog lookups cached per store item.
r#"
ALTER TABLE game_source ADD COLUMN art_url TEXT;
CREATE TABLE catalog_cache (
    store      TEXT    NOT NULL,
    item_id    TEXT    NOT NULL,
    title      TEXT,
    is_game    INTEGER NOT NULL DEFAULT 1,
    art_url    TEXT,
    checked_at INTEGER NOT NULL,
    PRIMARY KEY (store, item_id)
);
"#,
// 7: test builds (experimental, playtest, staging…) are hidden copies of their main game whose
// playtime counts toward it; store_title keeps the store's own name for each copy.
r#"
ALTER TABLE game_source ADD COLUMN variant INTEGER NOT NULL DEFAULT 0;
ALTER TABLE game_source ADD COLUMN store_title TEXT;
"#,
// 8: the detail page's store info, looked up the first time a game's page opens. `found` is 0
// when no store knew the game (looked up again after a while). Lists are newline-separated.
r#"
CREATE TABLE game_details (
    game_id      INTEGER PRIMARY KEY REFERENCES game(id) ON DELETE CASCADE,
    found        INTEGER NOT NULL,
    description  TEXT,
    developers   TEXT,
    publishers   TEXT,
    release_date TEXT,
    genres       TEXT,
    metacritic   INTEGER,
    hero_file    TEXT,
    logo_file    TEXT,
    fetched_at   INTEGER NOT NULL
);
"#,
// 9: details are now also looked up in the background for the whole library (text only, so genre
// and developer filters work); banner art follows when a game's page is opened. art_done = 0 until
// then. Metacritic's page link comes with the score.
r#"
ALTER TABLE game_details ADD COLUMN art_done INTEGER NOT NULL DEFAULT 1;
ALTER TABLE game_details ADD COLUMN metacritic_url TEXT;
"#,
// 10: details saved before 9 have a Metacritic score but no link: look them up again when their
// page opens.
r#"
UPDATE game_details SET art_done = 0 WHERE metacritic IS NOT NULL AND metacritic_url IS NULL;
"#,
// 11: the small square icon Steam has for each owned game (a hash on its CDN), for the sidebar.
r#"
CREATE TABLE steam_icon (
    appid TEXT PRIMARY KEY,
    hash  TEXT NOT NULL
);
"#,
// 12: a small square icon from SteamGridDB for games without a Steam icon (file in the covers
// folder), and when that was last looked for.
r#"
ALTER TABLE game ADD COLUMN icon_file TEXT;
ALTER TABLE game ADD COLUMN icon_checked_at INTEGER;
"#,
// 13: which version of Steam's art the cover (game) and the banner (game_details) are, so updated
// store art replaces them. NULL = not known yet (recorded at the next check, without downloading).
r#"
ALTER TABLE game ADD COLUMN art_version TEXT;
ALTER TABLE game_details ADD COLUMN art_version TEXT;
"#,
// 14: versions recorded before stale art was detected on the first check: check them again.
r#"
UPDATE game SET art_version = NULL;
UPDATE game_details SET art_version = NULL;
DELETE FROM setting WHERE key IN ('steam_art_checked_at', 'steam_art_refreshed_at');
"#];

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        conn.execute_batch(&format!(
            "BEGIN; {sql}\nPRAGMA user_version = {}; COMMIT;",
            i + 1
        ))?;
    }
    Ok(())
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Lowercased title without a leading article, used for A–Z sorting.
pub fn sort_title(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = lower.strip_prefix(article) {
            return rest.trim_start().to_string();
        }
    }
    lower
}
