import { memo } from "react";
import { STORES, canInstall, formatPlaytime, installStore } from "../stores";
import type { Game } from "../types";
import { AchievementRing } from "./AchievementRing";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  game: Game;
  running: boolean;
  onLaunch: (game: Game) => void;
  onContextMenu: (game: Game, x: number, y: number) => void;
}

export const GameTile = memo(function GameTile({ game, running, onLaunch, onContextMenu }: Props) {
  const stores = [...new Set(game.sources.map((s) => s.store))];
  const installable = !game.installed && canInstall(game);
  return (
    <div
      className={`tile${game.installed ? "" : " not-installed"}${running ? " running" : ""}`}
      role="button"
      tabIndex={0}
      aria-label={running ? `${game.title} is running` : game.installed ? `Play ${game.title}` : installable ? `Install ${game.title} via ${STORES[installStore(game)!].name}` : game.title}
      onClick={() => onLaunch(game)}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onLaunch(game);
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
            <span key={s} className="badge">
              <StoreIcon store={s} size={16} />
            </span>
          ))}
          {game.familyShared && (
            <span className="badge" aria-label="Shared through Steam Families">
              <Icon name="family" size={16} />
            </span>
          )}
        </div>

        {game.achievements && <AchievementRing achievements={game.achievements} />}

        {running && (
          <div className="playing-pill">
            <span className="dot" /> Playing
          </div>
        )}
      </div>
      <div className="tile-title">
        {game.title}
      </div>
      <div className="tile-meta">
        {running ? "Playing now" : game.playtimeMinutes > 0 ? formatPlaytime(game.playtimeMinutes) : " "}
      </div>
    </div>
  );
});
