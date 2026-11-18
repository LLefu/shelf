import { memo } from "react";
import { canInstall, formatPlaytime } from "../stores";
import type { Game } from "../types";
import { AchievementRing } from "./AchievementRing";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  game: Game;
  running: boolean;
  onLaunch: (game: Game) => void;
  onToggleFavorite: (game: Game) => void;
  onContextMenu: (game: Game, x: number, y: number) => void;
}

export const GameTile = memo(function GameTile({ game, running, onLaunch, onToggleFavorite, onContextMenu }: Props) {
  const stores = [...new Set(game.sources.map((s) => s.store))];
  const installable = !game.installed && canInstall(game);
  return (
    <div
      className={`tile${game.installed ? "" : " not-installed"}${running ? " running" : ""}`}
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
        </div>

        {game.achievements && <AchievementRing achievements={game.achievements} />}

        <button
          className={`fav${game.favorite ? " on" : ""}`}
          onClick={() => onToggleFavorite(game)}
          title={game.favorite ? "Remove from favorites" : "Add to favorites"}
        >
          <Icon name={game.favorite ? "star-filled" : "star"} size={16} />
        </button>

        {running ? (
          <div className="playing-pill">
            <span className="dot" /> Playing
          </div>
        ) : game.installed ? (
          <button className="play" onClick={() => onLaunch(game)} title={`Play ${game.title}`}>
            <Icon name="play" size={18} />
          </button>
        ) : installable ? (
          <button className="play install" onClick={() => onLaunch(game)} title="Install via Steam">
            <Icon name="download" size={18} />
          </button>
        ) : null}
      </div>
      <div className="tile-title" title={game.title}>
        {game.title}
      </div>
      <div className="tile-meta">
        {running ? "Playing now" : game.playtimeMinutes > 0 ? formatPlaytime(game.playtimeMinutes) : " "}
      </div>
    </div>
  );
});
