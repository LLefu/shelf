import { useState } from "react";
import { STORES, STORE_ORDER } from "../stores";
import type { Collection, Game, QuitState, StoreId, View } from "../types";
import catHead from "../assets/brand/cat-head.svg";
import { GameIcon } from "./GameIcon";
import { Icon } from "./Icon";
import { NowPlaying } from "./NowPlaying";
import { StoreIcon } from "./StoreIcon";
import { UpdateCard } from "./UpdateDialog";
import type { Updater } from "../updater";

interface Props {
  games: Game[];
  collections: Collection[];
  view: View;
  onView: (v: View) => void;
  onCreateCollection: (name: string) => Promise<boolean>;
  onCollectionMenu: (c: Collection, x: number, y: number) => void;
  syncing: boolean;
  /** Running games -> session start (unix seconds). */
  running: Map<number, number>;
  onGameMenu: (game: Game, x: number, y: number) => void;
  onQuit: (game: Game) => void;
  onForceQuit: (game: Game) => void;
  quitStates: Map<number, QuitState>;
  updater: Updater;
  onOpenUpdate: () => void;
  /** Opens a game's page (from the Now playing card). */
  onOpenGame: (game: Game) => void;
  /** The game whose page is open, if any. */
  openGameId?: number;
}

export function Sidebar(props: Props) {
  const { games, collections, view, onView, onCreateCollection, onCollectionMenu, syncing, running, onGameMenu, onQuit } = props;
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");

  const visible = games;
  const storeCounts = new Map<StoreId, number>();
  for (const g of visible) {
    for (const s of new Set(g.sources.filter((s) => !s.variant).map((s) => s.store))) storeCounts.set(s, (storeCounts.get(s) ?? 0) + 1);
  }
  const favorites = games.filter((g) => g.favorite).sort((a, b) => a.sortTitle.localeCompare(b.sortTitle));
  // A favorite's page is highlighted on the favorite itself, not on the list it was opened from.
  const favoriteOpen = favorites.some((g) => g.id === props.openGameId);
  const is = (v: View) =>
    !favoriteOpen &&
    view.kind === v.kind &&
    (v.kind !== "store" || (view.kind === "store" && view.store === v.store)) &&
    (v.kind !== "collection" || (view.kind === "collection" && view.id === v.id));

  const Item = ({ v, label, count, icon, store }: { v: View; label: string; count?: number; icon?: string; store?: StoreId }) => (
    <button className={`nav-item${is(v) ? " active" : ""}`} onClick={() => onView(v)}>
      {icon && <Icon name={icon} />}
      {store && <StoreIcon store={store} size={15} />}
      <span className="nav-label">{label}</span>
      {count != null && <span className="nav-count">{count}</span>}
    </button>
  );

  const submit = async () => {
    if (name.trim() && (await onCreateCollection(name))) {
      setName("");
      setAdding(false);
    }
  };

  return (
    <aside className="sidebar">
      <div className="brand" data-tauri-drag-region>
        <img className="brand-mark" src={catHead} alt="" draggable={false} data-tauri-drag-region />
        Shelf
      </div>

      <nav>
        <div className="nav-section">Library</div>
        <Item v={{ kind: "home" }} label="Home" icon="home" />
        <Item v={{ kind: "all" }} label="All games" count={visible.length} icon="grid" />

        {favorites.length > 0 && <div className="nav-section">Favorites</div>}
        {favorites.map((g) => (
          <button
            key={g.id}
            className={`nav-item nav-game${props.openGameId === g.id ? " active" : ""}${g.installed ? "" : " not-installed"}`}
            title={g.title}
            onClick={() => props.onOpenGame(g)}
            onContextMenu={(e) => {
              e.preventDefault();
              onGameMenu(g, e.clientX, e.clientY);
            }}
          >
            <span className="nav-game-icon">
              <GameIcon game={g} size={22} />
            </span>
            <span className="nav-label">{g.title}</span>
            {running.has(g.id) && <span className="nav-running" title="Running" />}
          </button>
        ))}

        {storeCounts.size > 0 && <div className="nav-section">Stores</div>}
        {STORE_ORDER.filter((s) => storeCounts.has(s)).map((s) => (
          <Item key={s} v={{ kind: "store", store: s }} label={STORES[s].name} count={storeCounts.get(s)!} store={s} />
        ))}

        <div className="nav-section with-action">
          Collections
          <button className="icon-btn" title="New collection" onClick={() => setAdding(true)}>
            <Icon name="plus" size={14} />
          </button>
        </div>
        {collections.map((c) => (
          <div
            key={c.id}
            onContextMenu={(e) => {
              e.preventDefault();
              onCollectionMenu(c, e.clientX, e.clientY);
            }}
          >
            <Item
              v={{ kind: "collection", id: c.id }}
              label={c.name}
              count={visible.filter((g) => g.collectionIds.includes(c.id)).length}
              icon="folder"
            />
          </div>
        ))}
        {adding && (
          <input
            className="nav-input"
            autoFocus
            placeholder="Collection name"
            value={name}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") submit();
              if (e.key === "Escape") {
                setAdding(false);
                setName("");
              }
            }}
            onBlur={() => !name.trim() && setAdding(false)}
          />
        )}
        {!adding && collections.length === 0 && (
          <button className="nav-hint" onClick={() => setAdding(true)}>
            + Create your first collection
          </button>
        )}
      </nav>

      <NowPlaying
        playing={[...running]
          .sort((a, b) => b[1] - a[1])
          .flatMap(([id, startedAt]) => {
            const game = games.find((g) => g.id === id);
            return game ? [{ game, startedAt }] : [];
          })}
        onContextMenu={onGameMenu}
        onOpen={props.onOpenGame}
        onQuit={onQuit}
        onForceQuit={props.onForceQuit}
        quitStates={props.quitStates}
      />

      <UpdateCard updater={props.updater} gameRunning={running.size > 0} onOpen={props.onOpenUpdate} />

      <div className="sidebar-footer">
        <button className={`nav-item${view.kind === "settings" ? " active" : ""}`} onClick={() => onView({ kind: "settings" })}>
          <Icon name="settings" />
          <span className="nav-label">Settings</span>
          {syncing && (
            <span className="sync-status" title="Syncing your stores">
              <span className="spinner" /> Syncing
            </span>
          )}
        </button>
      </div>
    </aside>
  );
}
