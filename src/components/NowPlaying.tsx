import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { Game } from "../types";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  /** Running games with the unix time their session started, newest first. */
  playing: { game: Game; startedAt: number }[];
  onContextMenu: (game: Game, x: number, y: number) => void;
  onQuit: (game: Game) => void;
}

/** Spotify-style "Now playing" cards at the bottom of the sidebar, one per running game. */
export function NowPlaying({ playing, onContextMenu, onQuit }: Props) {
  const now = useNow(playing.length > 0);
  if (playing.length === 0) return null;
  return (
    <section className="now-playing" aria-label="Now playing">
      {playing.map(({ game, startedAt }) => (
        <NowPlayingCard
          key={game.id}
          game={game}
          seconds={Math.max(0, now - startedAt)}
          onQuit={() => onQuit(game)}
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
  onQuit: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
}

function NowPlayingCard({ game, seconds, onQuit, onContextMenu }: CardProps) {
  // The copy that's being played: an installed real copy (test builds only add hours).
  const store = game.sources.find((s) => s.installed && !s.variant)?.store;
  const art = game.coverPath ? `url("${convertFileSrc(game.coverPath)}")` : undefined;
  return (
    <div className="np-card" onContextMenu={onContextMenu}>
      <div className="np-bg" style={art ? { backgroundImage: art } : undefined} aria-hidden />
      <div className="np-shade" aria-hidden />

      <div className="np-body">
        <div className="np-thumb">
          <Cover path={game.coverPath} title={game.title} />
        </div>
        <div className="np-info">
          <div className="np-eyebrow">
            <span className="np-eq" aria-hidden>
              <i />
              <i />
              <i />
            </span>
            Playing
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
            <button className="np-quit" onClick={onQuit} aria-label={`Quit ${game.title}`}>
              <Icon name="stop" size={12} />
              Quit
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

/** The current unix time in seconds, ticking every second while `active`. */
function useNow(active: boolean): number {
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
function formatClock(total: number): string {
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}
