import { memo } from "react";
import { STORES, canInstall, formatPlaytime } from "../stores";
import type { Game } from "../types";
import { Cover } from "./Cover";
import { Icon } from "./Icon";

interface Props {
  game: Game;
  running: boolean;
  onLaunch: (game: Game) => void;
  onToggleFavorite: (game: Game) => void;
  onContextMenu: (game: Game, x: number, y: number) => void;
}

export const GameTile = memo(function GameTile({ game, running, onLaunch, onToggleFavorite, onContextMenu }: Props) {
  const stores = [...new Set(game.sources.map((s) => s.store))];
  return (
    <div
      className={`tile${game.installed ? "" : " not-installed"}${running ? " running" : ""}`}
      onDoubleClick={() => onLaunch(game)}
      onContextMenu={(e) => {
        e.preventDefault();
        onContextMenu(game, e.clientX, e.clientY);
      }}
      title={game.title}
    >
      <div className="poster">
        <Cover path={game.coverPath} title={game.title} />
        <div className="badges">
          {stores.map((s) => (
            <span key={s} className="badge" style={{ color: STORES[s].color }}>
              {STORES[s].short}
            </span>
          ))}
        </div>
        <button
          className={`fav${game.favorite ? " on" : ""}`}
          onClick={(e) => {
            e.stopPropagation();
            onToggleFavorite(game);
          }}
          title={game.favorite ? "Remove from favorites" : "Add to favorites"}
        >
          <Icon name={game.favorite ? "star-filled" : "star"} />
        </button>
        {running ? (
          <div className="playing-pill">
            <span className="dot" /> Playing
          </div>
        ) : (
          <div className="overlay">
            {game.installed ? (
              <button className="play" onClick={() => onLaunch(game)}>
                <Icon name="play" /> Play
              </button>
            ) : canInstall(game) ? (
              <button className="play install" onClick={() => onLaunch(game)}>
                <Icon name="download" /> Install
              </button>
            ) : (
              <span className="not-installed-label">Not installed</span>
            )}
          </div>
        )}
      </div>
      <div className="tile-title">{game.title}</div>
      <div className="tile-meta">{formatPlaytime(game.playtimeMinutes)}</div>
    </div>
  );
});
