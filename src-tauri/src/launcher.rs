use crate::error::Result;
use crate::AppState;
use rusqlite::{params, OptionalExtension};
use std::path::Path;
use std::process::Command;
use tauri::{AppHandle, Manager};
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
             WHERE s.game_id = ?1 AND s.variant = 0 AND (?2 IS NULL OR s.id = ?2)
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
        // Manual and DRM-free store games (GOG) run their exe directly; the watcher tracks them.
        ("manual" | "gog", Some(exe), _) => launch_exe(
            app,
            game_id,
            target.id,
            exe,
            target.launch_args.as_deref(),
            target.install_path.as_deref(),
        ),
        // Battle.net launches by product code through its own program.
        ("battlenet", _, Some(uri)) => {
            let code = crate::stores::battlenet::code_from_uri(uri);
            match (crate::stores::battlenet::client_exe(), code) {
                (Some(exe), Some(code)) => {
                    Command::new(exe).arg(format!("--exec=launch {code}")).spawn().map_err(|e| format!("Couldn't start Battle.net: {e}"))?;
                }
                _ => app.opener().open_url(uri, None::<&str>)?,
            }
            Ok(())
        }
        (_, _, Some(uri)) => {
            // Store launchers (Steam, Epic) start the game themselves; the watcher sees it via its folder.
            app.opener().open_url(uri, None::<&str>)?;
            Ok(())
        }
        _ => Err("Don't know how to launch this game".into()),
    }
}

/// Hands installation off to the store's own client (or its download page when that isn't installed).
/// Steam is preferred when a game is on several stores.
pub fn install(app: &AppHandle, game_id: i64) -> Result<()> {
    let state = app.state::<AppState>();
    let source: Option<(String, String, Option<String>)> = state
        .conn()
        .query_row(
            "SELECT store, store_game_id, launch_uri FROM game_source
             WHERE game_id = ?1 AND variant = 0 AND store != 'manual'
             ORDER BY CASE store WHEN 'steam' THEN 0 WHEN 'gog' THEN 1 WHEN 'epic' THEN 2 ELSE 3 END LIMIT 1",
            [game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (store, id, launch_uri) = source.ok_or("Shelf can't install this game. Install it from its store's launcher.")?;
    let uri = match store.as_str() {
        "steam" => crate::stores::steam::install_uri(&id),
        "epic" => crate::stores::epic::install_uri(launch_uri.as_deref()),
        "gog" => crate::stores::gog::install_uri(&id),
        "ea" => crate::stores::ea::install_uri(&id),
        "ubisoft" => crate::stores::ubisoft::install_uri(),
        "battlenet" => match crate::stores::battlenet::install_uri() {
            Some(uri) => uri,
            None => {
                // Open the Battle.net app; installing happens there.
                if let Some(exe) = crate::stores::battlenet::client_exe() {
                    Command::new(exe).spawn().map_err(|e| format!("Couldn't start Battle.net: {e}"))?;
                }
                return Ok(());
            }
        },
        _ => return Err("Shelf can't install this game. Install it from its store's launcher.".into()),
    };
    app.opener().open_url(uri, None::<&str>)?;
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
            // The playtime watcher follows this process (and whatever it starts) from here.
            app.state::<AppState>().watch_root(game_id, source_id, child.id());
            Ok(())
        }
        Err(e) if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
            // Let the shell handle the UAC prompt (arguments are lost this way). The playtime
            // watcher still picks the game up through its folder.
            app.opener().open_path(exe, None::<&str>)?;
            Ok(())
        }
        Err(e) => Err(format!("Couldn't start {exe}: {e}").into()),
    }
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

/// Closes a running game. Normally it's asked to close like clicking its window's X (so it can
/// save); with `force` its processes are ended outright. Only processes the playtime watcher
/// attributes to the game are touched, and only if they're still the same processes
/// (same pid and start time).
pub fn quit(app: &AppHandle, game_id: i64, force: bool) -> Result<()> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let procs = app.state::<AppState>().game_processes().get(&game_id).cloned().unwrap_or_default();
    if procs.is_empty() {
        return Err("This game isn't running".into());
    }
    let pids: Vec<Pid> = procs.iter().map(|&(pid, _)| Pid::from_u32(pid)).collect();
    let mut sys = System::new().map_err(|e| format!("Couldn't list processes: {e:?}"))?;
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, ProcessRefreshKind::nothing());
    let alive: Vec<&sysinfo::Process> = procs
        .iter()
        .filter_map(|&(pid, start)| sys.process(Pid::from_u32(pid)).filter(|p| p.start_time() == start))
        .collect();
    if alive.is_empty() {
        return Err("This game isn't running".into());
    }
    for p in alive {
        if force {
            p.kill();
        } else {
            close_gracefully(p.pid().as_u32());
        }
    }
    Ok(())
}

/// Asks a process to close its windows, the way `taskkill` without /F does.
fn close_gracefully(pid: u32) {
    let mut cmd = Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string()]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    // Processes without windows refuse; that's fine, the windowed one is what matters.
    let _ = cmd.output();
}
