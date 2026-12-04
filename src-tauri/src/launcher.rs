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
/// `source_id` picks the store copy; without it Steam is preferred when a game is on several stores.
pub fn install(app: &AppHandle, game_id: i64, source_id: Option<i64>) -> Result<()> {
    let state = app.state::<AppState>();
    let source: Option<(String, String, Option<String>)> = state
        .conn()
        .query_row(
            "SELECT store, store_game_id, launch_uri FROM game_source
             WHERE game_id = ?1 AND variant = 0 AND store != 'manual' AND (?2 IS NULL OR id = ?2)
             ORDER BY CASE store WHEN 'steam' THEN 0 WHEN 'gog' THEN 1 WHEN 'epic' THEN 2 ELSE 3 END LIMIT 1",
            params![game_id, source_id],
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

/// Shows a game's executable in File Explorer. A shortcut is followed to the program it points
/// at. While the game runs, its running exe is shown; store games otherwise get their main exe,
/// picked from the install folder, or just the folder when none stands out.
pub fn open_location(app: &AppHandle, game_id: i64) -> Result<()> {
    let state = app.state::<AppState>();
    let (exe_path, install_path, title) = state
        .conn()
        .query_row(
            "SELECT s.exe_path, s.install_path, g.title
             FROM game_source s JOIN game g ON g.id = s.game_id
             WHERE s.game_id = ?1 AND s.variant = 0 AND s.installed = 1
               AND (s.exe_path IS NOT NULL OR s.install_path IS NOT NULL)
             ORDER BY (s.id = g.default_source_id) DESC, s.id
             LIMIT 1",
            params![game_id],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?)),
        )
        .optional()?
        .ok_or("Shelf doesn't know where this game is installed")?;

    let exe = exe_path.as_deref().and_then(follow_shortcut).filter(|p| p.is_file());
    let folder = install_path
        .map(std::path::PathBuf::from)
        .or_else(|| exe_path.as_deref().and_then(|p| Path::new(p).parent().map(Path::to_path_buf)))
        .filter(|d| d.is_dir());
    let running = running_exe(app, game_id, folder.as_deref());

    if let Some(path) = running.or(exe).or_else(|| folder.as_deref().and_then(|d| main_exe(d, &title))) {
        app.opener().reveal_item_in_dir(path)?;
    } else if let Some(dir) = folder {
        app.opener().open_path(dir.to_string_lossy(), None::<&str>)?;
    } else {
        return Err("This game's folder doesn't exist anymore".into());
    }
    Ok(())
}

/// The program a `.lnk` shortcut points at; any other path is returned as is.
fn follow_shortcut(path: &str) -> Option<std::path::PathBuf> {
    if Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
        crate::shortcut::resolve(path).ok().map(|s| s.target.into())
    } else {
        Some(path.into())
    }
}

/// The exe of the game's running process, preferring one inside its install folder.
fn running_exe(app: &AppHandle, game_id: i64, folder: Option<&Path>) -> Option<std::path::PathBuf> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let procs = app.state::<AppState>().game_processes().get(&game_id).cloned()?;
    let pids: Vec<Pid> = procs.iter().map(|&(pid, _)| Pid::from_u32(pid)).collect();
    let mut sys = System::new().ok()?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    let exes: Vec<std::path::PathBuf> = procs
        .iter()
        .filter_map(|&(pid, start)| sys.process(Pid::from_u32(pid)).filter(|p| p.start_time() == start))
        .filter_map(|p| p.exe().map(Path::to_path_buf))
        .collect();
    exes.iter()
        .find(|e| folder.is_some_and(|f| e.starts_with(f)))
        .or(exes.first())
        .cloned()
}

/// Best guess at a game's main executable, within a few folders of the install folder: an exe
/// named after the game wins, then the largest. Installers, redistributables, crash reporters and
/// anti-cheat services are skipped.
fn main_exe(dir: &Path, title: &str) -> Option<std::path::PathBuf> {
    const SKIP_FILES: &[&str] = &[
        "unins", "setup", "install", "redist", "crash", "report", "dxwebsetup", "eac", "easyanticheat",
        "battleye", "beservice", "helper", "updater", "prereq", "dotnet", "vc_", "server",
    ];
    const SKIP_DIRS: &[&str] = &[
        "_commonredist", "redist", "redistributables", "__installer", "directx", "support", "easyanticheat",
        "battleye", "prereqs", "engine", "_redist", "dotnet", "vcredist",
    ];
    /// Words too common in titles to say an exe belongs to the game.
    const GENERIC_WORDS: &[&str] = &["game", "games", "edition", "remastered", "definitive", "collection", "complete"];

    fn walk(dir: &Path, depth: u32, found: &mut Vec<(String, u64, std::path::PathBuf)>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if depth < 3 && !SKIP_DIRS.contains(&name.as_str()) {
                    walk(&path, depth + 1, found);
                }
            } else if name.ends_with(".exe") && !SKIP_FILES.iter().any(|s| name.contains(s)) {
                found.push((name, meta.len(), path));
            }
        }
    }
    let mut found = Vec::new();
    walk(dir, 0, &mut found);

    let title = title.to_lowercase();
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4 && !GENERIC_WORDS.contains(w))
        .collect();
    let named_after_game = |name: &str| {
        let stem: String = name.trim_end_matches(".exe").chars().filter(|c| c.is_alphanumeric()).collect();
        words.iter().any(|w| stem.contains(w))
    };
    found
        .into_iter()
        .max_by_key(|(name, size, _)| (named_after_game(name), *size))
        .map(|(_, _, p)| p)
}

#[cfg(test)]
mod location_tests {
    use super::main_exe;

    /// Prints the exe Shelf would show for each installed store game in your library.
    #[test]
    #[ignore]
    fn main_exe_for_my_games() {
        let db = std::path::PathBuf::from(std::env::var("APPDATA").unwrap()).join(r"com.tommy.shelf\shelf.db");
        let conn = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut stmt = conn
            .prepare("SELECT g.title, s.store, s.install_path FROM game_source s JOIN game g ON g.id = s.game_id
                      WHERE s.installed = 1 AND s.variant = 0 AND s.exe_path IS NULL AND s.install_path IS NOT NULL
                      ORDER BY g.title")
            .unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .unwrap();
        for (title, store, dir) in rows.flatten() {
            let pick = main_exe(std::path::Path::new(&dir), &title);
            let shown = pick.as_deref().map(|p| p.strip_prefix(&dir).unwrap_or(p).display().to_string());
            println!("{title} [{store}] -> {}", shown.unwrap_or_else(|| "(folder)".into()));
        }
    }

    #[test]
    fn picks_the_game_exe_over_installers_and_tools() {
        let dir = std::env::temp_dir().join(format!("shelf-main-exe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |rel: &str, size: usize| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0u8; size]).unwrap();
        };
        write("Game.exe", 300);
        write("unins000.exe", 900);
        write("UnityCrashHandler64.exe", 900);
        write("_CommonRedist/vcredist_x64.exe", 5000);
        write("Data/readme.txt", 9000);
        assert_eq!(main_exe(&dir, "Game"), Some(dir.join("Game.exe")));

        write("Game/Binaries/Win64/Game-Win64-Shipping.exe", 2000);
        assert_eq!(main_exe(&dir, "Game"), Some(dir.join("Game/Binaries/Win64/Game-Win64-Shipping.exe")));

        // An exe named after the game beats a bigger tool next to it.
        write("dl/bin/win64/vconsole2.exe", 8000);
        write("dl/bin/win64/deadlock.exe", 1000);
        assert_eq!(main_exe(&dir, "Deadlock"), Some(dir.join("dl/bin/win64/deadlock.exe")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Opens a store copy in its store's own app: the game's page where the store has a link for it,
/// otherwise the app's library. Errors name the store so a missing app is obvious.
pub fn open_in_store(app: &AppHandle, source_id: i64) -> Result<()> {
    let (store, id, launch_uri): (String, String, Option<String>) = app
        .state::<AppState>()
        .conn()
        .query_row(
            "SELECT store, store_game_id, launch_uri FROM game_source WHERE id = ?1",
            [source_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or("This copy of the game is no longer in your library")?;
    let (uri, name) = match store.as_str() {
        "steam" => (format!("steam://nav/games/details/{id}"), "Steam"),
        "gog" => (format!("goggalaxy://openGameView/{id}"), "GOG Galaxy"),
        "epic" => ("com.epicgames.launcher://store/library".to_string(), "Epic Games Launcher"),
        "ea" => ("origin2://library/open".to_string(), "EA app"),
        // Installed Ubisoft games have a numeric product id; owned-only ones a space id.
        "ubisoft" if id.chars().all(|c| c.is_ascii_digit()) => (format!("uplay://open/game/{id}"), "Ubisoft Connect"),
        "ubisoft" => ("uplay://".to_string(), "Ubisoft Connect"),
        // battlenet://<code> opens the game's tab in the Battle.net app.
        "battlenet" => (launch_uri.unwrap_or_else(|| "battlenet://".to_string()), "Battle.net"),
        _ => return Err("Games you added yourself don't belong to a store".into()),
    };
    app.opener()
        .open_url(uri, None::<&str>)
        .map_err(|_| format!("Couldn't open {name}. Is it installed?").into())
}

/// Opens a Steam user's profile in the Steam app.
pub fn open_steam_profile(app: &AppHandle, steam_id: &str) -> Result<()> {
    if steam_id.is_empty() || !steam_id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Not a Steam ID".into());
    }
    let uri = format!("steam://url/SteamIDPage/{steam_id}");
    app.opener().open_url(uri, None::<&str>).map_err(|_| "Couldn't open Steam. Is it installed?".into())
}

/// Opens your achievements for a game's Steam copy in the Steam app.
pub fn open_achievements(app: &AppHandle, game_id: i64) -> Result<()> {
    let appid: String = app
        .state::<AppState>()
        .conn()
        .query_row(
            "SELECT store_game_id FROM game_source WHERE game_id = ?1 AND store = 'steam' AND variant = 0 ORDER BY id LIMIT 1",
            [game_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or("Achievements come from Steam, and this game isn't on Steam")?;
    let uri = format!("steam://openurl/https://steamcommunity.com/my/stats/{appid}/achievements");
    app.opener().open_url(uri, None::<&str>).map_err(|_| "Couldn't open Steam. Is it installed?".into())
}
