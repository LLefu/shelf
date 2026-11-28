import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { Game, QuitState } from "../types";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  /** Running games with the unix time their session started, newest first. */
  playing: { game: Game; startedAt: number }[];
  onContextMenu: (game: Game, x: number, y: number) => void;
  /** Opens the game's page (clicking the card). */
  onOpen: (game: Game) => void;
  onQuit: (game: Game) => void;
  onForceQuit: (game: Game) => void;
  quitStates: Map<number, QuitState>;
}

/** Spotify-style "Now playing" cards at the bottom of the sidebar, one per running game. */
export function NowPlaying({ playing, onContextMenu, onOpen, onQuit, onForceQuit, quitStates }: Props) {
  const now = useNow(playing.length > 0);
  if (playing.length === 0) return null;
  return (
    <section className="now-playing" aria-label="Now playing">
      {playing.map(({ game, startedAt }) => (
        <NowPlayingCard
          key={game.id}
          game={game}
          seconds={Math.max(0, now - startedAt)}
          quitState={quitStates.get(game.id)}
          onQuit={() => onQuit(game)}
          onForceQuit={() => onForceQuit(game)}
          onOpen={() => onOpen(game)}
          onContextMenu={(e) => {
            e.preventDefault();
            onContextMenu(game, e.clientX, e.clientY);
          }}
        />
      ))}
    </section>
  );
}

interface CardProps {
  game: Game;
  seconds: number;
  quitState?: QuitState;
  onQuit: () => void;
  onForceQuit: () => void;
  onOpen: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
}

function NowPlayingCard({ game, seconds, quitState, onQuit, onForceQuit, onOpen, onContextMenu }: CardProps) {
  // The copy that's being played: an installed real copy (test builds only add hours).
  const store = game.sources.find((s) => s.installed && !s.variant)?.store;
  const art = game.coverPath ? `url("${convertFileSrc(game.coverPath)}")` : undefined;
  return (
    // The card opens the game's page; its Quit buttons do their own thing.
    <div
      className={`np-card${quitState === "stuck" ? " stuck" : ""}`}
      role="button"
      tabIndex={0}
      title={`Open ${game.title}`}
      onClick={(e) => !(e.target as HTMLElement).closest("button") && onOpen()}
      onKeyDown={(e) => e.target === e.currentTarget && (e.key === "Enter" || e.key === " ") && (e.preventDefault(), onOpen())}
      onContextMenu={onContextMenu}
    >
      <div className="np-bg" style={art ? { backgroundImage: art } : undefined} aria-hidden />
      <div className="np-shade" aria-hidden />

      <div className="np-body">
        <div className="np-thumb">
          <Cover path={game.coverPath} title={game.title} />
        </div>
        <div className="np-info">
          <div className="np-eyebrow">
            {quitState === "stuck" ? (
              <span className="np-warn">Still running</span>
            ) : (
              <>
                <span className="np-eq" aria-hidden>
                  <i />
                  <i />
                  <i />
                </span>
                Playing
              </>
            )}
            {store && (
              <span className="np-store">
                <StoreIcon store={store} size={11} />
              </span>
            )}
          </div>
          <div className="np-title">{game.title}</div>
          <div className="np-row">
            <span className="np-timer" aria-label="This session">
              {formatClock(seconds)}
            </span>
            {quitState === "closing" && (
              <span className="np-quit closing" role="status">
                <span className="spinner" />
                Closing…
              </span>
            )}
            {quitState === "stuck" && (
              // The game didn't close by itself (maybe it's asking to save): offer to end it.
              <button className="np-quit force" onClick={onForceQuit} aria-label={`Force quit ${game.title}, unsaved progress is lost`}>
                <Icon name="stop" size={12} />
                Force quit
              </button>
            )}
            {!quitState && (
              <button className="np-quit" onClick={onQuit} aria-label={`Quit ${game.title}`}>
                <Icon name="stop" size={12} />
                Quit
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

/** The current unix time in seconds, ticking every second while `active`. */
export function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => {
    if (!active) return;
    setNow(Math.floor(Date.now() / 1000));
    const t = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000);
    return () => clearInterval(t);
  }, [active]);
  return now;
}

/** 4:05, 1:02:09 */
export function formatClock(total: number): string {
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}
