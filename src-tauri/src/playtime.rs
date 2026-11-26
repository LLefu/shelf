//! Playtime tracking for games Shelf can't get playtime for from a store (manual games).
//!
//! The rule is generic, nothing is game-specific:
//! - A game's *family* starts from a **root** process: the process Shelf launched, or any process
//!   whose executable lives in the game's folder (so games started outside Shelf count too).
//! - Every process started by a family member (at any depth) joins the family. This follows a
//!   launcher into the real game even when the game lives somewhere else and the launcher exits.
//! - The game is *playing* while any family member is alive, except: once a root has had a child
//!   that ran for a while ([`LAUNCHER_CHILD_SECS`]), that root is treated as a launcher, and the root
//!   on its own (sitting idle) no longer counts. Launcher executables are remembered, so the next
//!   time that launcher is open on its own it doesn't count from the start.
//! - Helper processes that are never the game itself (embedded browser views that draw a
//!   launcher's window, crash reporters, consoles) never join a family.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A child that runs at least this long marks its root as a launcher.
pub const LAUNCHER_CHILD_SECS: i64 = 60;
/// Setting holding the remembered launcher executables (JSON array).
const LAUNCHERS_SETTING: &str = "launcher_exes";

/// Executable names (lowercase) of runtime helpers that are never a game: embedded browser
/// engines that launchers draw their UI with, crash reporters, console hosts.
const HELPER_EXES: &[&str] = &[
    "msedgewebview2.exe",
    "cefsharp.browsersubprocess.exe",
    "qtwebengineprocess.exe",
    "crashpad_handler.exe",
    "werfault.exe",
    "conhost.exe",
];

fn is_helper(exe: Option<&Path>) -> bool {
    let Some(name) = exe.and_then(Path::file_name) else { return false };
    let name = name.to_string_lossy().to_lowercase();
    HELPER_EXES.contains(&name.as_str()) || name.contains("crashhandler") || name.contains("crashreport")
}

/// Lowercased path used to remember launcher executables.
fn exe_key(exe: &Path) -> String {
    exe.to_string_lossy().to_lowercase()
}

#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub exe: Option<PathBuf>,
    /// Process start time; together with the pid it identifies a process (pids get reused).
    pub start: u64,
}

#[derive(Debug, Clone)]
pub struct WatchedGame {
    pub game_id: i64,
    pub source_id: i64,
    /// Folder whose processes belong to this game, if it's specific enough to be safe.
    pub folder: Option<PathBuf>,
    /// Record play sessions (false when the store reports playtime itself).
    pub record: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `since`: when the game's oldest playing process started (unix seconds; 0 if unknown).
    /// Only for showing the session length: Shelf may have noticed the game later (e.g. after a
    /// restart), and recorded sessions start when Shelf noticed it.
    Started { game_id: i64, source_id: i64, since: u64 },
    Stopped { game_id: i64 },
}

#[derive(Debug)]
struct Member {
    start: u64,
    is_root: bool,
    first_seen: i64,
    exe: Option<PathBuf>,
}

#[derive(Debug)]
struct Tracker {
    source_id: i64,
    members: HashMap<u32, Member>,
    launcher: bool,
    active: bool,
}

#[derive(Debug, Default)]
pub struct Watcher {
    trackers: HashMap<i64, Tracker>,
    pending_roots: Vec<(i64, i64, u32)>,
    /// Executables known to be launchers (see [`exe_key`]).
    launchers: HashSet<String>,
    launchers_changed: bool,
}

impl Watcher {
    /// A watcher that already knows these launcher executables (saved from earlier runs).
    pub fn with_launchers(launchers: HashSet<String>) -> Self {
        Watcher { launchers, ..Default::default() }
    }

    /// The known launcher executables, if they changed since the last call (to save them).
    pub fn take_changed_launchers(&mut self) -> Option<&HashSet<String>> {
        std::mem::take(&mut self.launchers_changed).then_some(&self.launchers)
    }

    /// Registers a process Shelf just launched for a game.
    pub fn add_root(&mut self, game_id: i64, source_id: i64, pid: u32) {
        self.pending_roots.push((game_id, source_id, pid));
    }

    #[cfg(test)]
    pub fn is_active(&self, game_id: i64) -> bool {
        self.trackers.get(&game_id).is_some_and(|t| t.active)
    }

    /// Feeds one process snapshot; returns games that started or stopped playing.
    pub fn update(&mut self, procs: &[Proc], games: &[WatchedGame], now: i64) -> Vec<Event> {
        let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();

        // Forget processes that exited (or whose pid now belongs to a different process).
        for t in self.trackers.values_mut() {
            t.members.retain(|pid, m| by_pid.get(pid).is_some_and(|p| p.start == m.start));
        }
        let mut owned: HashSet<u32> = self.trackers.values().flat_map(|t| t.members.keys().copied()).collect();

        // Roots: processes Shelf launched…
        for (game_id, source_id, pid) in std::mem::take(&mut self.pending_roots) {
            if let Some(p) = by_pid.get(&pid) {
                if owned.insert(pid) {
                    self.add_root_member(game_id, source_id, p, now);
                }
            }
        }
        // …and processes running from a game's folder (the most specific folder wins).
        let folders = folder_index(games);
        for p in procs {
            if owned.contains(&p.pid) || is_helper(p.exe.as_deref()) {
                continue;
            }
            if let Some(game) = p.exe.as_deref().and_then(|exe| match_folder(&folders, exe)) {
                owned.insert(p.pid);
                self.add_root_member(game.game_id, game.source_id, p, now);
            }
        }

        // Children of family members join the family, at any depth (helpers never do).
        loop {
            let mut added = false;
            for p in procs {
                if owned.contains(&p.pid) || is_helper(p.exe.as_deref()) {
                    continue;
                }
                let Some(parent) = p.parent else { continue };
                let family = self.trackers.values_mut().find(|t| {
                    // The parent must be older than the child, otherwise it's a reused pid.
                    t.members.get(&parent).is_some_and(|m| m.start <= p.start)
                });
                if let Some(t) = family {
                    t.members.insert(p.pid, Member { start: p.start, is_root: false, first_seen: now, exe: p.exe.clone() });
                    owned.insert(p.pid);
                    added = true;
                }
            }
            if !added {
                break;
            }
        }

        // Decide who's playing.
        let mut events = Vec::new();
        let (launchers, launchers_changed) = (&mut self.launchers, &mut self.launchers_changed);
        self.trackers.retain(|&game_id, t| {
            if !t.launcher && t.members.values().any(|m| !m.is_root && now - m.first_seen >= LAUNCHER_CHILD_SECS) {
                t.launcher = true;
                // Remember it, so this launcher open on its own never counts as playing again.
                for m in t.members.values().filter(|m| m.is_root) {
                    if let Some(exe) = &m.exe {
                        *launchers_changed |= launchers.insert(exe_key(exe));
                    }
                }
            }
            let playing = |m: &&Member| !m.is_root || !t.launcher;
            let active = t.members.values().any(|m| playing(&m));
            if active != t.active {
                t.active = active;
                events.push(if active {
                    let since = t.members.values().filter(playing).map(|m| m.start).filter(|&s| s > 0).min().unwrap_or(0);
                    Event::Started { game_id, source_id: t.source_id, since }
                } else {
                    Event::Stopped { game_id }
                });
            }
            !t.members.is_empty()
        });
        events
    }

    fn add_root_member(&mut self, game_id: i64, source_id: i64, p: &Proc, now: i64) {
        let known_launcher = p.exe.as_deref().is_some_and(|e| self.launchers.contains(&exe_key(e)));
        let t = self.tracker(game_id, source_id);
        t.members.insert(p.pid, Member { start: p.start, is_root: true, first_seen: now, exe: p.exe.clone() });
        t.launcher |= known_launcher;
    }

    /// The processes of each game that's playing: (pid, start time).
    pub fn playing_processes(&self) -> HashMap<i64, Vec<(u32, u64)>> {
        self.trackers
            .iter()
            .filter(|(_, t)| t.active)
            .map(|(&game_id, t)| (game_id, t.members.iter().map(|(&pid, m)| (pid, m.start)).collect()))
            .collect()
    }

    fn tracker(&mut self, game_id: i64, source_id: i64) -> &mut Tracker {
        self.trackers
            .entry(game_id)
            .or_insert_with(|| Tracker { source_id, members: HashMap::new(), launcher: false, active: false })
    }
}

/// Lowercased folder prefixes (with trailing separator) per game. Folders shared by several games
/// are ambiguous and left out; those games are only tracked when launched from Shelf.
fn folder_index(games: &[WatchedGame]) -> Vec<(String, &WatchedGame)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let entries: Vec<(String, &WatchedGame)> = games
        .iter()
        .filter_map(|g| g.folder.as_deref().map(|f| (folder_key(f), g)))
        .collect();
    for (k, _) in &entries {
        *counts.entry(k.clone()).or_default() += 1;
    }
    entries.into_iter().filter(|(k, _)| counts[k] == 1).collect()
}

fn match_folder<'a>(folders: &[(String, &'a WatchedGame)], exe: &Path) -> Option<&'a WatchedGame> {
    let exe = exe.to_string_lossy().to_lowercase();
    folders.iter().filter(|(f, _)| exe.starts_with(f.as_str())).max_by_key(|(f, _)| f.len()).map(|(_, g)| *g)
}

fn folder_key(folder: &Path) -> String {
    let mut s = folder.to_string_lossy().to_lowercase().replace('/', "\\");
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

/// The folder to watch for a game's executable, or `None` if it's too broad to attribute
/// processes safely (a drive root, a top-level folder, or a system folder).
pub fn watch_folder(exe: &Path) -> Option<PathBuf> {
    watch_dir(exe.parent()?)
}

/// `folder` itself, if it's specific enough to attribute processes to one game.
pub fn watch_dir(folder: &Path) -> Option<PathBuf> {
    let key = folder_key(folder);
    let depth = key.trim_end_matches('\\').split('\\').count(); // "d:" = 1, "d:\games" = 2
    let system = ["\\windows\\", "\\program files\\", "\\program files (x86)\\", "\\programdata\\"];
    let is_system_root = system.iter().any(|s| key.ends_with(s)) || key.contains("\\windows\\");
    (depth >= 3 && !is_system_root).then(|| folder.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: Option<u32>, exe: &str, start: u64) -> Proc {
        Proc { pid, parent, exe: Some(PathBuf::from(exe)), start }
    }

    fn game(id: i64, exe: &str) -> WatchedGame {
        WatchedGame { game_id: id, source_id: id * 10, folder: watch_folder(Path::new(exe)), record: true }
    }

    #[test]
    fn plain_game_launched_by_shelf() {
        let games = [game(1, r"D:\Games\Foo\foo.exe")];
        let mut w = Watcher::default();
        w.add_root(1, 10, 100);
        let snap = [p(100, Some(1), r"D:\Games\Foo\foo.exe", 5)];
        assert_eq!(w.update(&snap, &games, 0), vec![Event::Started { game_id: 1, source_id: 10, since: 5 }]);
        // Long-running crash handler child doesn't end the session while the game runs.
        let snap2 = [p(100, Some(1), r"D:\Games\Foo\foo.exe", 5), p(101, Some(100), r"D:\Games\Foo\crash.exe", 6)];
        assert!(w.update(&snap2, &games, 10).is_empty());
        assert!(w.update(&snap2, &games, 500).is_empty());
        assert_eq!(w.update(&[], &games, 600), vec![Event::Stopped { game_id: 1 }]);
    }

    #[test]
    fn launcher_that_exits_and_game_elsewhere() {
        let games = [game(1, r"C:\Users\me\AppData\Local\Thing\Launcher\launch.exe")];
        let mut w = Watcher::default();
        w.add_root(1, 10, 100);
        w.update(&[p(100, Some(1), r"C:\Users\me\AppData\Local\Thing\Launcher\launch.exe", 5)], &games, 0);
        // Launcher starts the game (in a different folder), then quits.
        let both = [
            p(100, Some(1), r"C:\Users\me\AppData\Local\Thing\Launcher\launch.exe", 5),
            p(200, Some(100), r"C:\Users\me\AppData\Roaming\Thing\Client\game.exe", 8),
        ];
        assert!(w.update(&both, &games, 3).is_empty());
        let game_only = [p(200, Some(100), r"C:\Users\me\AppData\Roaming\Thing\Client\game.exe", 8)];
        assert!(w.update(&game_only, &games, 5).is_empty());
        assert!(w.is_active(1));
        assert_eq!(w.update(&[], &games, 4000), vec![Event::Stopped { game_id: 1 }]);
    }

    #[test]
    fn launcher_that_stays_open_idle() {
        let games = [game(1, r"C:\Apps\Launcher\launch.exe")];
        let mut w = Watcher::default();
        let launcher = p(100, Some(1), r"C:\Apps\Launcher\launch.exe", 5);
        let client = p(200, Some(100), r"C:\Other\Client\game.exe", 8);
        // Started outside Shelf: found through its folder.
        assert_eq!(w.update(&[launcher.clone()], &games, 0), vec![Event::Started { game_id: 1, source_id: 10, since: 5 }]);
        w.update(&[launcher.clone(), client.clone()], &games, 10);
        w.update(&[launcher.clone(), client.clone()], &games, 100); // game ran > 60s: root is a launcher
        // Game closed, launcher sits idle: not playing any more.
        assert_eq!(w.update(&[launcher.clone()], &games, 200), vec![Event::Stopped { game_id: 1 }]);
        assert!(w.update(&[launcher.clone()], &games, 300).is_empty());
        // Playing again from the same launcher starts a new session.
        let client2 = p(201, Some(100), r"C:\Other\Client\game.exe", 400);
        assert_eq!(w.update(&[launcher, client2], &games, 400), vec![Event::Started { game_id: 1, source_id: 10, since: 400 }]);
    }

    #[test]
    fn launcher_with_webview_is_remembered() {
        let games = [game(1, r"C:\Program Files\Studio\Launcher\launcher.exe")];
        let mut w = Watcher::default();
        let launcher = p(100, Some(1), r"C:\Program Files\Studio\Launcher\launcher.exe", 5);
        // The launcher draws its window with an embedded browser: that's never the game.
        let webview = p(101, Some(100), r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\1\msedgewebview2.exe", 5);
        let client = p(200, Some(100), r"C:\Users\me\AppData\Roaming\Studio\Client\game.exe", 8);
        w.add_root(1, 10, 100);
        assert_eq!(w.update(&[launcher.clone(), webview.clone()], &games, 0).len(), 1, "first time: launcher not known yet");
        w.update(&[launcher.clone(), webview.clone(), client.clone()], &games, 10);
        w.update(&[launcher.clone(), webview.clone(), client.clone()], &games, 100); // the game ran > 60s
        // Game closed, launcher (with its webview) still open: not playing.
        assert_eq!(w.update(&[launcher.clone(), webview.clone()], &games, 200), vec![Event::Stopped { game_id: 1 }]);
        let saved = w.take_changed_launchers().cloned().expect("launcher remembered");
        assert!(w.take_changed_launchers().is_none());

        // Next run (even after a restart): the launcher open on its own never counts.
        let mut w = Watcher::with_launchers(saved);
        let launcher2 = p(300, Some(1), r"C:\Program Files\Studio\Launcher\launcher.exe", 500);
        let webview2 = p(301, Some(300), r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\1\msedgewebview2.exe", 500);
        w.add_root(1, 10, 300);
        assert!(w.update(&[launcher2.clone(), webview2.clone()], &games, 500).is_empty());
        let client2 = p(400, Some(300), r"C:\Users\me\AppData\Roaming\Studio\Client\game.exe", 520);
        assert_eq!(
            w.update(&[launcher2.clone(), webview2.clone(), client2], &games, 520),
            vec![Event::Started { game_id: 1, source_id: 10, since: 520 }]
        );
        assert_eq!(w.update(&[launcher2, webview2], &games, 600), vec![Event::Stopped { game_id: 1 }]);
    }

    #[test]
    fn reused_pids_and_unrelated_processes() {
        let games = [game(1, r"D:\Games\Foo\foo.exe")];
        let mut w = Watcher::default();
        w.update(&[p(100, None, r"D:\Games\Foo\foo.exe", 5)], &games, 0);
        // Pid 100 now belongs to something else (different start time): game stopped.
        assert_eq!(w.update(&[p(100, None, r"C:\Windows\notepad.exe", 50)], &games, 10), vec![Event::Stopped { game_id: 1 }]);
        // A process whose parent pid matches but which is older than the parent isn't a child.
        w.update(&[p(300, None, r"D:\Games\Foo\foo.exe", 60)], &games, 20);
        let events = w.update(&[p(300, None, r"D:\Games\Foo\foo.exe", 60), p(301, Some(300), r"C:\x\y.exe", 1)], &games, 21);
        assert!(events.is_empty());
        assert_eq!(w.update(&[p(301, Some(300), r"C:\x\y.exe", 1)], &games, 30), vec![Event::Stopped { game_id: 1 }]);
    }

    #[test]
    fn folder_rules() {
        assert!(watch_folder(Path::new(r"D:\game.exe")).is_none());
        assert!(watch_folder(Path::new(r"D:\Games\game.exe")).is_none());
        assert!(watch_folder(Path::new(r"C:\Program Files\game.exe")).is_none());
        assert!(watch_folder(Path::new(r"C:\Windows\System32\cmd.exe")).is_none());
        assert!(watch_folder(Path::new(r"D:\Games\Foo\foo.exe")).is_some());
        assert!(watch_folder(Path::new(r"C:\Program Files\Studio\Launcher\l.exe")).is_some());
        // Two games in the same folder: ambiguous, not matched by folder.
        let games = [game(1, r"D:\Games\Pack\a.exe"), game(2, r"D:\Games\Pack\b.exe")];
        let mut w = Watcher::default();
        assert!(w.update(&[p(100, None, r"D:\Games\Pack\a.exe", 1)], &games, 0).is_empty());
        // Nested folders: the deeper one wins.
        let games = [game(1, r"G:\Sims\Game\launcher.exe"), game(2, r"G:\Sims\Game\Bin\ts.exe")];
        let mut w = Watcher::default();
        assert_eq!(w.update(&[p(100, None, r"G:\Sims\Game\Bin\ts.exe", 1)], &games, 0), vec![Event::Started { game_id: 2, source_id: 20, since: 1 }]);
    }
}

// ---------- background service ----------

use crate::db::now;
use crate::AppState;
use rusqlite::params;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tauri::{AppHandle, Emitter, Manager};

/// How often running processes are checked.
const POLL: Duration = Duration::from_secs(3);
/// How often open sessions are saved, so closing Shelf (or a crash) loses at most this much.
const SAVE_EVERY: Duration = Duration::from_secs(30);

/// Runs for the app's lifetime: watches processes, records play sessions, and emits
/// `game-started` / `game-stopped`. Roots launched by Shelf arrive through `roots`.
pub fn spawn_service(app: AppHandle, roots: Receiver<(i64, i64, u32)>) {
    std::thread::spawn(move || {
        let Ok(mut sys) = System::new() else {
            eprintln!("playtime: process listing unavailable");
            return;
        };
        let known_launchers: HashSet<String> = crate::library::get_setting(&app.state::<AppState>().conn(), LAUNCHERS_SETTING)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut watcher = Watcher::with_launchers(known_launchers);
        let mut sessions: HashMap<i64, i64> = HashMap::new(); // game id -> session row id
        let mut last_save = Instant::now();
        loop {
            // Wake up right away when Shelf launches something, so its process is caught early.
            match roots.recv_timeout(POLL) {
                Ok((game, source, pid)) => {
                    watcher.add_root(game, source, pid);
                    while let Ok((game, source, pid)) = roots.try_recv() {
                        watcher.add_root(game, source, pid);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }

            let games = watched_games(&app);
            sys.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
            );
            let procs: Vec<Proc> = sys
                .processes()
                .values()
                .map(|p| Proc {
                    pid: p.pid().as_u32(),
                    parent: p.parent().map(|pp| pp.as_u32()),
                    exe: p.exe().map(Path::to_path_buf),
                    start: p.start_time(),
                })
                .collect();

            let state = app.state::<AppState>();
            for event in watcher.update(&procs, &games, now()) {
                match event {
                    Event::Started { game_id, source_id, since } => {
                        let t = now();
                        // Shown session start: when the game really started, if we know (never in the future).
                        let shown = if since > 0 { (since as i64).min(t) } else { t };
                        let conn = state.conn();
                        // Stores that report playtime themselves (Steam, Epic) only get the "Playing" status.
                        let record = games.iter().any(|g| g.source_id == source_id && g.record);
                        if record
                            && conn
                                .execute(
                                    "INSERT INTO play_session (game_id, source_id, started_at, ended_at) VALUES (?1, ?2, ?3, ?3)",
                                    params![game_id, source_id, t],
                                )
                                .is_ok()
                        {
                            sessions.insert(game_id, conn.last_insert_rowid());
                        }
                        drop(conn);
                        state.running().insert(game_id, shown);
                        let _ = app.emit("game-started", crate::commands::RunningGame { game_id, started_at: shown });
                    }
                    Event::Stopped { game_id } => {
                        if let Some(id) = sessions.remove(&game_id) {
                            let _ = state.conn().execute("UPDATE play_session SET ended_at = ?2 WHERE id = ?1", params![id, now()]);
                        }
                        state.running().remove(&game_id);
                        let _ = app.emit("game-stopped", game_id);
                    }
                }
            }

            // For "Quit game": which processes make up each running game right now.
            *state.game_processes() = watcher.playing_processes();
            if let Some(launchers) = watcher.take_changed_launchers() {
                if let Ok(json) = serde_json::to_string(launchers) {
                    let _ = crate::library::set_setting(&state.conn(), LAUNCHERS_SETTING, &json);
                }
            }

            if last_save.elapsed() >= SAVE_EVERY && !sessions.is_empty() {
                let conn = state.conn();
                for id in sessions.values() {
                    let _ = conn.execute("UPDATE play_session SET ended_at = ?2 WHERE id = ?1", params![id, now()]);
                }
                last_save = Instant::now();
            }
        }
    });
}

/// Installed games and the folder to watch for each: a manual game's exe folder, a store game's
/// install folder. Sessions are only recorded for stores that don't report playtime themselves.
fn watched_games(app: &AppHandle) -> Vec<WatchedGame> {
    let state = app.state::<AppState>();
    let conn = state.conn();
    let Ok(mut stmt) =
        conn.prepare("SELECT game_id, id, store, exe_path, install_path FROM game_source WHERE installed = 1")
    else {
        return Vec::new();
    };
    stmt.query_map([], |r| {
        let store: String = r.get(2)?;
        let exe: Option<String> = r.get(3)?;
        let install: Option<String> = r.get(4)?;
        let folder = match store.as_str() {
            "manual" => exe.as_deref().and_then(|e| watch_folder(Path::new(e))),
            _ => install.as_deref().and_then(|d| watch_dir(Path::new(d))),
        };
        Ok(WatchedGame {
            game_id: r.get(0)?,
            source_id: r.get(1)?,
            folder,
            record: !crate::models::store_reports_playtime(&store),
        })
    })
    .map(|rows| rows.filter_map(|r| r.ok()).collect())
    .unwrap_or_default()
}

#[cfg(test)]
mod live_tests {
    /// Checks real process listing: `cargo test process_snapshot -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn process_snapshot() {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut sys = System::new().unwrap();
        let t = std::time::Instant::now();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet));
        let first = t.elapsed();
        let t = std::time::Instant::now();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet));
        let again = t.elapsed();
        let procs = sys.processes();
        let with_exe = procs.values().filter(|p| p.exe().is_some()).count();
        let with_parent = procs.values().filter(|p| p.parent().is_some()).count();
        let with_start = procs.values().filter(|p| p.start_time() > 0).count();
        println!("{} processes, {with_exe} with exe, {with_parent} with parent, {with_start} with start time", procs.len());
        println!("first refresh {first:?}, next refresh {again:?}");
        let me = procs.get(&sysinfo::get_current_pid().unwrap()).unwrap();
        println!("this test: exe={:?} parent={:?} start={}", me.exe(), me.parent(), me.start_time());
    }
}
