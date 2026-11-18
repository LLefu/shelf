use crate::db::now;
use crate::error::Result;
use crate::AppState;
use rusqlite::{params, OptionalExtension};
use std::path::Path;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

/// Windows error code when an executable requires elevation (UAC).
const ERROR_ELEVATION_REQUIRED: i32 = 740;

struct LaunchTarget {
    id: i64,
    store: String,
    installed: bool,
    exe_path: Option<String>,
    launch_args: Option<String>,
    install_path: Option<String>,
    launch_uri: Option<String>,
}

/// Launches a game via the given source, or the game's default / first installed source.
pub fn launch(app: &AppHandle, game_id: i64, source_id: Option<i64>) -> Result<()> {
    let state = app.state::<AppState>();
    if state.running().contains_key(&game_id) {
        return Err("This game is already running".into());
    }

    let target = {
        let conn = state.conn();
        conn.query_row(
            "SELECT s.id, s.store, s.installed, s.exe_path, s.launch_args, s.launch_uri, s.install_path
             FROM game_source s JOIN game g ON g.id = s.game_id
             WHERE s.game_id = ?1 AND (?2 IS NULL OR s.id = ?2)
             ORDER BY (s.id = g.default_source_id) DESC, s.installed DESC, s.id
             LIMIT 1",
            params![game_id, source_id],
            |r| {
                Ok(LaunchTarget {
                    id: r.get(0)?,
                    store: r.get(1)?,
                    installed: r.get(2)?,
                    exe_path: r.get(3)?,
                    launch_args: r.get(4)?,
                    launch_uri: r.get(5)?,
                    install_path: r.get(6)?,
                })
            },
        )
        .optional()?
        .ok_or("No launchable copy of this game found")?
    };
    if !target.installed {
        return Err("This game isn't installed".into());
    }

    match (target.store.as_str(), &target.exe_path, &target.launch_uri) {
        ("manual", Some(exe), _) => launch_exe(
            app,
            game_id,
            target.id,
            exe,
            target.launch_args.as_deref(),
            target.install_path.as_deref(),
        ),
        (_, _, Some(uri)) => {
            // Store launchers start the game themselves, so we can't track the process here (yet).
            app.opener().open_url(uri, None::<&str>)?;
            Ok(())
        }
        _ => Err("Don't know how to launch this game".into()),
    }
}

/// Hands installation off to the store's own client (currently Steam).
pub fn install(app: &AppHandle, game_id: i64) -> Result<()> {
    let state = app.state::<AppState>();
    let appid: Option<String> = state
        .conn()
        .query_row(
            "SELECT store_game_id FROM game_source WHERE game_id = ?1 AND store = 'steam' ORDER BY id LIMIT 1",
            [game_id],
            |r| r.get(0),
        )
        .optional()?;
    let appid = appid.ok_or("Shelf can't install this game. Install it from its store's launcher.")?;
    app.opener().open_url(crate::stores::steam::install_uri(&appid), None::<&str>)?;
    Ok(())
}

fn launch_exe(
    app: &AppHandle,
    game_id: i64,
    source_id: i64,
    exe: &str,
    args: Option<&str>,
    working_dir: Option<&str>,
) -> Result<()> {
    let exe_path = Path::new(exe);
    let mut cmd = Command::new(exe_path);
    // Use the saved "Start in" folder if it still exists, otherwise the exe's own folder.
    let dir = working_dir.map(Path::new).filter(|d| d.is_dir()).or_else(|| exe_path.parent());
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    if let Some(args) = args {
        cmd.args(split_args(args));
    }
    match cmd.spawn() {
        Ok(child) => {
            track(app.clone(), game_id, source_id, child);
            Ok(())
        }
        Err(e) if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
            // Let the shell handle the UAC prompt. Arguments and tracking aren't available this way.
            app.opener().open_path(exe, None::<&str>)?;
            Ok(())
        }
        Err(e) => Err(format!("Couldn't start {exe}: {e}").into()),
    }
}

/// Records a play session for the child process and emits `game-started` / `game-stopped`.
fn track(app: AppHandle, game_id: i64, source_id: i64, mut child: Child) {
    let state = app.state::<AppState>();
    let started = now();
    let session_id = {
        let conn = state.conn();
        conn.execute(
            "INSERT INTO play_session (game_id, source_id, started_at, ended_at) VALUES (?1, ?2, ?3, ?3)",
            params![game_id, source_id, started],
        )
        .ok()
        .map(|_| conn.last_insert_rowid())
    };
    state.running().insert(game_id, started);
    let _ = app.emit("game-started", game_id);

    thread::spawn(move || {
        let state = app.state::<AppState>();
        let save = |end: i64| {
            if let Some(id) = session_id {
                let _ = state.conn().execute("UPDATE play_session SET ended_at = ?2 WHERE id = ?1", params![id, end]);
            }
        };
        let mut last_save = Instant::now();
        loop {
            match child.try_wait() {
                Ok(None) => {}
                _ => break,
            }
            if last_save.elapsed() >= Duration::from_secs(30) {
                save(now());
                last_save = Instant::now();
            }
            thread::sleep(Duration::from_secs(2));
        }
        save(now());
        state.running().remove(&game_id);
        let _ = app.emit("game-stopped", game_id);
    });
}

/// Splits a command line on whitespace, keeping double-quoted parts together.
fn split_args(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut has_token = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                has_token = true;
            }
            c if c.is_whitespace() && !quoted => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(cur);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::split_args;

    #[test]
    fn splits_quoted_args() {
        assert_eq!(split_args(r#"-w 1920 "C:\My Mods\x" --x="" "#), vec!["-w", "1920", r"C:\My Mods\x", "--x="]);
        assert!(split_args("   ").is_empty());
    }
}
