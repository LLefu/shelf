import { memo } from "react";
import { STORES, canInstall, formatPlaytime, installSources, installStore } from "../stores";
import type { Game, QuitState, StoreId } from "../types";
import { AchievementRing } from "./AchievementRing";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  game: Game;
  running: boolean;
  /** Opens the game's page (clicking the card). */
  onOpen: (game: Game) => void;
  /** Plays or installs right away (the round button on hover); (x, y) is where to ask which store. */
  onLaunch: (game: Game, x?: number, y?: number) => void;
  onContextMenu: (game: Game, x: number, y: number) => void;
  /** Shows the library for a store (clicking a store badge). */
  onStore: (store: StoreId) => void;
  onQuit: (game: Game) => void;
  onForceQuit: (game: Game) => void;
  quitState?: QuitState;
}

export const GameTile = memo(function GameTile({ game, running, onOpen, onLaunch, onContextMenu, onStore, onQuit, onForceQuit, quitState }: Props) {
  // Hidden test builds (experimental, playtest…) only add playtime; they get no store badge.
  const stores = [...new Set(game.sources.filter((s) => !s.variant).map((s) => s.store))];
  const installable = !game.installed && canInstall(game);
  return (
    <div
      className={`tile${game.installed ? "" : " not-installed"}${running ? " running" : ""}`}
      role="button"
      tabIndex={0}
      aria-label={running ? `${game.title} (running)` : game.title}
      onClick={() => onOpen(game)}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onOpen(game);
        }
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onContextMenu(game, e.clientX, e.clientY);
      }}
    >
      <div className="poster">
        <Cover path={game.coverPath} title={game.title} />
        <div className="shade" />

        <div className="badges">
          {stores.map((s) => (
            <button
              key={s}
              className="badge clickable"
              tabIndex={-1}
              title={`Your ${STORES[s].name} games`}
              onClick={(e) => {
                e.stopPropagation();
                onStore(s);
              }}
            >
              <StoreIcon store={s} size={16} />
            </button>
          ))}
          {game.familyShared && (
            <span className="badge" aria-label="Shared through Steam Families">
              <Icon name="family" size={16} />
            </span>
          )}
        </div>

        {game.achievements && <AchievementRing achievements={game.achievements} />}

        {!running && (game.installed || installable) && (
          <button
            className={`tile-play${game.installed ? "" : " install"}`}
            tabIndex={-1}
            title={game.installed ? "Play" : installSources(game).length > 1 ? "Install…" : `Install via ${STORES[installStore(game)!].name}`}
            aria-label={game.installed ? `Play ${game.title}` : `Install ${game.title}`}
            onClick={(e) => {
              e.stopPropagation();
              const r = e.currentTarget.getBoundingClientRect();
              onLaunch(game, r.left, r.bottom + 6);
            }}
          >
            <Icon name={game.installed ? "play" : "download"} size={22} />
          </button>
        )}

        {running && quitState === "closing" && (
          <div className="playing-pill closing">
            <span className="spinner" /> Closing…
          </div>
        )}
        {running && quitState === "stuck" && (
          <button
            className="playing-pill force"
            aria-label={`Force quit ${game.title}`}
            onClick={(e) => {
              e.stopPropagation();
              onForceQuit(game);
            }}
            onKeyDown={(e) => e.stopPropagation()}
          >
            <Icon name="stop" size={12} /> Force quit
          </button>
        )}
        {running && !quitState && (
          // Shows "Playing"; hovering the card turns it into a Quit button.
          <button
            className="playing-pill"
            aria-label={`Quit ${game.title}`}
            onClick={(e) => {
              e.stopPropagation();
              onQuit(game);
            }}
            onKeyDown={(e) => e.stopPropagation()}
          >
            <span className="pill-playing">
              <span className="dot" /> Playing
            </span>
            <span className="pill-quit">
              <Icon name="stop" size={12} /> Quit
            </span>
          </button>
        )}
      </div>
      <div className="tile-title">{game.title}</div>
      <div className="tile-meta">{running ? "Playing now" : <Playtime game={game} />}</div>
    </div>
  );
});

/**
 * Total hours played. When they come from more than one place (several stores, or a test build),
 * a small icon marks them as combined and hovering shows where each part comes from.
 */
function Playtime({ game }: { game: Game }) {
  if (game.playtimeMinutes <= 0) return <>{" "}</>;
  const parts = game.sources
    .filter((s) => s.playtimeMinutes > 0)
    .sort((a, b) => b.playtimeMinutes - a.playtimeMinutes);
  if (parts.length < 2) return <>{formatPlaytime(game.playtimeMinutes)}</>;
  return (
    <span className="playtime combined">
      <Icon name="layers" size={12} />
      {formatPlaytime(game.playtimeMinutes)}
      <span className="playtime-pop" role="tooltip">
        {parts.map((s) => (
          <span key={s.id} className="playtime-row">
            <StoreIcon store={s.store} size={12} />
            <span className="playtime-label">{s.variant ? (s.storeTitle ?? STORES[s.store].name) : STORES[s.store].name}</span>
            <span className="playtime-hours">{formatPlaytime(s.playtimeMinutes)}</span>
          </span>
        ))}
      </span>
    </span>
  );
}
