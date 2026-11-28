import { invoke } from "@tauri-apps/api/core";
import { emitTo, listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, errorMessage } from "../api";
import catHead from "../assets/brand/cat-head.svg";
import { formatLastPlayed } from "../stores";
import type { Game, RunningGame } from "../types";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { formatClock, useNow } from "./NowPlaying";

/** How many recent games the menu lists. */
const RECENT = 5;

/**
 * Shelf's tray menu, in its own small window (Windows' native menus can't be styled): the game
 * that's running with Quit, your recent games to play, and Home / Library / Settings. It loads
 * fresh data each time it opens, measures itself, and asks the app to show it at the tray icon.
 */
export function TrayMenu() {
  const [games, setGames] = useState<Game[]>([]);
  const [running, setRunning] = useState<RunningGame[]>([]);
  /** Set when the menu was asked to open: once the new data is rendered, it measures and shows. */
  const [opening, setOpening] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const now = useNow(running.length > 0);

  const load = useCallback(async () => {
    const [g, r] = await Promise.all([api.listGames(), api.runningGames()]);
    setGames(g);
    setRunning(r);
  }, []);

  useEffect(() => {
    const unlisten = [
      listen("tray-menu-open", () => load().finally(() => setOpening((n) => n + 1))),
      listen("tray-refresh", () => load().catch(() => {})),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, [load]);

  // Rendered with fresh data: report the height so the app can place and show the window.
  useLayoutEffect(() => {
    if (!opening || !root.current) return;
    invoke("tray_menu_show", { height: Math.ceil(root.current.getBoundingClientRect().height) }).catch(() => {});
  }, [opening]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && action("hide");
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const byId = new Map(games.map((g) => [g.id, g]));
  const playing = running.flatMap((r) => {
    const g = byId.get(r.gameId);
    return g ? [{ game: g, startedAt: r.startedAt }] : [];
  });
  const runningIds = new Set(running.map((r) => r.gameId));
  const recent = games
    .filter((g) => g.installed && g.lastPlayed && !runningIds.has(g.id))
    .sort((a, b) => (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0))
    .slice(0, RECENT);

  /** Runs something for the main window; failures show there as a message. */
  const run = (task: Promise<unknown>) =>
    task.catch(async (e) => {
      await action("show");
      emitTo("main", "shelf-error", errorMessage(e)).catch(() => {});
    });

  return (
    <div className="tray-menu" ref={root} onContextMenu={(e) => e.preventDefault()}>
      <button className="tray-brand" onClick={() => action("home")} title="Open Shelf">
        <img src={catHead} alt="" draggable={false} />
        <span>Shelf</span>
      </button>

      {playing.map(({ game, startedAt }) => (
        <div key={game.id} className="tray-playing">
          <span className="tray-cover">
            <Cover path={game.coverPath} title={game.title} />
          </span>
          <span className="tray-text">
            <span className="tray-eyebrow">
              <span className="np-eq" aria-hidden>
                <i />
                <i />
                <i />
              </span>
              Playing · {formatClock(Math.max(0, now - startedAt))}
            </span>
            <span className="tray-title">{game.title}</span>
          </span>
          <button
            className="tray-quit"
            title={`Quit ${game.title}`}
            onClick={() => {
              action("hide");
              run(api.quitGame(game.id, false));
            }}
          >
            <Icon name="stop" size={11} /> Quit
          </button>
        </div>
      ))}

      {recent.length > 0 && (
        <div className="tray-group">
          <div className="tray-heading">Recent games</div>
          {recent.map((g) => (
            <button
              key={g.id}
              className="tray-item game"
              title={`Play ${g.title}`}
              onClick={() => {
                action("hide");
                run(api.launchGame(g.id));
              }}
            >
              <span className="tray-cover">
                <Cover path={g.coverPath} title={g.title} />
              </span>
              <span className="tray-text">
                <span className="tray-title">{g.title}</span>
                <span className="tray-sub">{formatLastPlayed(g.lastPlayed)}</span>
              </span>
              <span className="tray-play">
                <Icon name="play" size={12} />
              </span>
            </button>
          ))}
        </div>
      )}

      <div className="tray-group">
        <button className="tray-item" onClick={() => action("home")}>
          <Icon name="home" size={15} /> Home
        </button>
        <button className="tray-item" onClick={() => action("library")}>
          <Icon name="grid" size={15} /> Library
        </button>
        <button className="tray-item" onClick={() => action("settings")}>
          <Icon name="settings" size={15} /> Settings
        </button>
      </div>

      <div className="tray-group">
        <button className="tray-item danger" onClick={() => invoke("quit_app")}>
          <Icon name="close" size={15} /> Quit Shelf
        </button>
      </div>
    </div>
  );
}

/** Hides the menu and, for a page, opens Shelf on it. */
function action(what: "hide" | "show" | "home" | "library" | "settings") {
  return invoke("tray_action", { action: what }).catch(() => {});
}
