import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useRef, useState, useLayoutEffect } from "react";
import { api, errorMessage } from "./api";
import { ContextMenu, type MenuItem } from "./components/ContextMenu";
import { GameDetail } from "./components/GameDetail";
import { HomePage, type LibraryTarget } from "./components/HomePage";
import { GameDialog } from "./components/GameDialog";
import { GameTile } from "./components/GameTile";
import { Icon } from "./components/Icon";
import { PromptDialog } from "./components/PromptDialog";
import { CoverPicker } from "./components/CoverPicker";
import { SettingsPage } from "./components/SettingsPage";
import { SignInBanner } from "./components/SignInBanner";
import { Sidebar } from "./components/Sidebar";
import { WindowControls } from "./components/WindowControls";
import { UpdateDialog, UpdatedDialog } from "./components/UpdateDialog";
import { useUpdater } from "./updater";
import { ADDABLE_RE, targetFromFile, type LaunchTarget } from "./launchTarget";
import { STORES, canInstall, installSources } from "./stores";
import type { Collection, Game, QuitState, RunningGame, SortKey, StoreStatus, View, TagField, SmartView, StoreId } from "./types";
import catCurious from "./assets/brand/cat-curious.svg";
import catPeek from "./assets/brand/cat-peek.svg";
import "./App.css";

const SORTS: { key: SortKey; label: string }[] = [
  { key: "lastPlayed", label: "Recently played" },
  { key: "playtime", label: "Most played" },
];

const LAUNCH_COOLDOWN_MS = 4000;
/** How long a game gets to close by itself before Shelf offers to force it. */
const QUIT_GRACE_MS = 8000;

type DialogState = { game: Game | null; initial?: LaunchTarget; missing?: boolean } | null;
type MenuState = { x: number; y: number; items: MenuItem[] } | null;

/** A game's genres, developers or publishers. */
function tagValues(g: Game, field: TagField): string[] {
  return field === "genre" ? g.genres : field === "developer" ? g.developers : g.publishers;
}
const TAG_LABEL: Record<TagField, string> = { genre: "Genre", developer: "Developer", publisher: "Publisher" };
const SMART_LABEL: Record<SmartView, string> = { "never-played": "Never played", achievements: "Achievement progress" };

/** A step in the back/forward history: the view, and how far down its page was scrolled. */
interface HistoryEntry {
  view: View;
  scroll: number;
}

/** The scrolling area of the page on screen (library, Home, Settings or a game's page). */
function pageScroller(): HTMLElement | null {
  for (const el of document.querySelectorAll<HTMLElement>(".grid-scroll, .detail-scroll")) {
    if (el.offsetParent !== null) return el;
  }
  return null;
}

/**
 * Scrolls the page on screen to `top`. Pages that are still loading (a game's details, the
 * library's covers) may not be tall enough yet, so it tries again a few times as they grow.
 */
function scrollPageTo(top: number) {
  const apply = () => {
    const el = pageScroller();
    if (!el) return false;
    el.scrollTop = top;
    return Math.abs(el.scrollTop - top) < 2;
  };
  if (apply() || top === 0) return;
  for (const wait of [50, 150, 350, 700]) setTimeout(apply, wait);
}

/** How many steps back Shelf remembers. */
const HISTORY_LIMIT = 50;

export default function App() {
  const [games, setGames] = useState<Game[]>([]);
  const [collections, setCollections] = useState<Collection[]>([]);
  // Running games -> when their session started (unix seconds).
  const [running, setRunning] = useState<Map<number, number>>(new Map());
  const [loaded, setLoaded] = useState(false);
  const [view, setView] = useState<View>({ kind: "home" });
  const updater = useUpdater();
  const [updateOpen, setUpdateOpen] = useState(false);
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<SortKey>("lastPlayed");
  const [tileSize, setTileSize] = useState(180);
  const [installedOnly, setInstalledOnly] = useState(false);
  const [dialog, setDialog] = useState<DialogState>(null);
  const [menu, setMenu] = useState<MenuState>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<Collection | null>(null);
  const [coverFor, setCoverFor] = useState<Game | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [storeStatus, setStoreStatus] = useState<StoreStatus[]>([]);
  const syncChain = useRef<Promise<void>>(Promise.resolve());
  const pendingSyncs = useRef(0);
  const searchRef = useRef<HTMLInputElement>(null);
  const lastLaunch = useRef(new Map<number, number>());
  const runningRef = useRef(running);
  runningRef.current = running;

  const showError = useCallback((e: unknown) => setToast(errorMessage(e)), []);

  const refresh = useCallback(async () => {
    const [g, c] = await Promise.all([api.listGames(), api.listCollections()]);
    setGames(g);
    setCollections(c);
  }, []);

  /**
   * Syncs all stores in the background; the library stays usable meanwhile.
   * Calls made while a sync runs are queued, so e.g. connecting Steam mid-sync still syncs with the new account.
   */
  const runSync = useCallback((): Promise<void> => {
    const doSync = async () => {
      pendingSyncs.current++;
      setSyncing(true);
      try {
        const report = await api.syncLibrary();
        await refresh();
        setStoreStatus(await api.getStoreStatus());
        if (report.errors.length) setToast(report.errors.join("\n"));
      } catch (e) {
        showError(e);
      } finally {
        if (--pendingSyncs.current === 0) setSyncing(false);
      }
    };
    syncChain.current = syncChain.current.then(doSync);
    return syncChain.current;
  }, [refresh, showError]);

  // Back from Settings (signed in or out there): refresh the sign-in banner.
  useEffect(() => {
    if (view.kind !== "settings") api.getStoreStatus().then(setStoreStatus).catch(() => {});
  }, [view.kind]);

  // Startup: show the saved library right away, then sync stores in the background.
  useEffect(() => {
    (async () => {
      try {
        const settings = await api.getSettings();
        if (settings.sort && SORTS.some((s) => s.key === settings.sort)) setSort(settings.sort as SortKey);
        if (settings.installedOnly) setInstalledOnly(settings.installedOnly === "true");
        if (settings.tileSize) setTileSize(Number(settings.tileSize));
        await refresh();
        setRunning(new Map((await api.runningGames()).map((r) => [r.gameId, r.startedAt])));
        setStoreStatus(await api.getStoreStatus());
      } catch (e) {
        showError(e);
      } finally {
        setLoaded(true);
      }
      runSync();
    })();
    const unlisten = [
      // Fired as cover art arrives in the background.
      listen("library-updated", () => refresh().catch(() => {})),
      // Background syncs (e.g. after signing in to a store) report their problems here.
      listen<string[]>("sync-finished", (e) => {
        if (e.payload.length) setToast(e.payload.join("\n"));
        api.getStoreStatus().then(setStoreStatus).catch(() => {});
      }),
      // Signed in or out somewhere: the banner may change.
      listen("accounts-changed", () => api.getStoreStatus().then(setStoreStatus).catch(() => {})),
      // The tray menu's Home / Library / Settings.
      listen<string>("navigate", (e) =>
        setView(e.payload === "settings" ? { kind: "settings" } : e.payload === "library" ? { kind: "all" } : { kind: "home" }),
      ),
      // Something the tray menu started went wrong (e.g. a game that couldn't start).
      listen<string>("shelf-error", (e) => showError(e.payload)),
      listen<RunningGame>("game-started", (e) => setRunning((r) => new Map(r).set(e.payload.gameId, e.payload.startedAt))),
      listen<number>("game-stopped", (e) => {
        setRunning((r) => {
          const next = new Map(r);
          next.delete(e.payload);
          return next;
        });
        setQuitRequests((q) => {
          if (!q.has(e.payload)) return q;
          const next = new Map(q);
          next.delete(e.payload);
          return next;
        });
        refresh(); // pick up the new playtime
      }),
      // Drop an .exe or a shortcut onto the window to add it.
      getCurrentWebview().onDragDropEvent((e) => {
        if (e.payload.type !== "drop") return;
        const file = e.payload.paths.find((p) => ADDABLE_RE.test(p));
        if (!file) {
          if (e.payload.paths.length) showError("Drop an .exe or a shortcut to a game to add it.");
          return;
        }
        targetFromFile(file)
          .then((initial) => setDialog({ game: null, initial }))
          .catch(showError);
      }),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, [refresh, runSync, showError]);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 5000);
    return () => clearTimeout(t);
  }, [toast]);

  // --- history: back / forward like a browser -------------------------------

  /** Steps to go back to and forward to (newest last), each with how far down it was scrolled. */
  const backStack = useRef<HistoryEntry[]>([]);
  const forwardStack = useRef<HistoryEntry[]>([]);
  /** The view before the latest change, and the scroll position to restore for this change. */
  const lastView = useRef<View>(view);
  const travelling = useRef<number | null>(null);
  /** How far the current page is scrolled, kept up to date while you scroll. */
  const scrollTop = useRef(0);

  // Remember the current page's scroll position as you scroll (the page may be hidden or gone by
  // the time the view changes, so it can't be read afterwards).
  useEffect(() => {
    const onScroll = (e: Event) => {
      const el = e.target;
      if (el instanceof HTMLElement && el === pageScroller()) scrollTop.current = el.scrollTop;
    };
    window.addEventListener("scroll", onScroll, true);
    return () => window.removeEventListener("scroll", onScroll, true);
  }, []);

  // Every view change is a step in the history, except going back or forward through it. A new
  // page starts at the top; going back or forward returns to where you were.
  useLayoutEffect(() => {
    const prev = lastView.current;
    lastView.current = view;
    if (JSON.stringify(prev) === JSON.stringify(view)) return;
    const restore = travelling.current;
    travelling.current = null;
    if (restore == null) {
      backStack.current.push({ view: prev, scroll: scrollTop.current });
      if (backStack.current.length > HISTORY_LIMIT) backStack.current.shift();
      forwardStack.current = [];
    }
    scrollPageTo(restore ?? 0);
    scrollTop.current = restore ?? 0;
  }, [view]);

  const goBack = useCallback(() => {
    const prev = backStack.current.pop();
    if (!prev) return;
    forwardStack.current.push({ view: lastView.current, scroll: scrollTop.current });
    travelling.current = prev.scroll;
    setView(prev.view);
  }, []);
  const goForward = useCallback(() => {
    const next = forwardStack.current.pop();
    if (!next) return;
    backStack.current.push({ view: lastView.current, scroll: scrollTop.current });
    travelling.current = next.scroll;
    setView(next.view);
  }, []);

  // The mouse's back/forward buttons, Alt+Left/Right and the keyboard's browser keys.
  useEffect(() => {
    const onMouseDown = (e: MouseEvent) => {
      // Stop the webview from treating them as its own (empty) page history.
      if (e.button === 3 || e.button === 4) e.preventDefault();
    };
    const onMouseUp = (e: MouseEvent) => {
      if (document.querySelector(".backdrop")) return;
      if (e.button === 3) {
        e.preventDefault();
        goBack();
      } else if (e.button === 4) {
        e.preventDefault();
        goForward();
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (document.querySelector(".backdrop")) return;
      const back = e.key === "BrowserBack" || (e.altKey && e.key === "ArrowLeft");
      const forward = e.key === "BrowserForward" || (e.altKey && e.key === "ArrowRight");
      if (back || forward) {
        e.preventDefault();
        if (back) goBack();
        else goForward();
      }
    };
    window.addEventListener("mousedown", onMouseDown);
    window.addEventListener("mouseup", onMouseUp);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onMouseDown);
      window.removeEventListener("mouseup", onMouseUp);
      window.removeEventListener("keydown", onKey);
    };
  }, [goBack, goForward]);

  const viewRef = useRef(view);
  viewRef.current = view;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        // Search lives in the library: from Home (or a game opened from Home) go to All games.
        const v = viewRef.current;
        const list = v.kind === "game" ? v.from : v;
        if (list.kind === "home") setView({ kind: "all" });
        else if (v.kind === "game") setView(v.from);
        // After a possible switch back to the library, so the search box is on screen.
        setTimeout(() => {
          searchRef.current?.focus();
          searchRef.current?.select();
        });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Persist view preferences (debounced so the slider doesn't hammer the DB).
  useEffect(() => {
    if (!loaded) return;
    const t = setTimeout(() => {
      api.setSetting("sort", sort).catch(showError);
      api.setSetting("tileSize", String(tileSize)).catch(showError);
      api.setSetting("installedOnly", String(installedOnly)).catch(showError);
    }, 400);
    return () => clearTimeout(t);
  }, [sort, tileSize, installedOnly, loaded, showError]);

  // If the selected collection is deleted, fall back to All.
  useEffect(() => {
    if (view.kind === "collection" && !collections.some((c) => c.id === view.id)) setView({ kind: "all" });
  }, [collections, view]);

  /** The library view on screen, or behind the game page that's open. */
  const listView = view.kind === "game" ? view.from : view;
  const detailGame = view.kind === "game" ? games.find((g) => g.id === view.id) : undefined;

  // A game whose page is open disappeared (removed or merged): back to the library.
  useEffect(() => {
    if (loaded && view.kind === "game" && !detailGame) setView(view.from);
  }, [loaded, view, detailGame]);

  const visibleGames = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = games.filter((g) => {
      if (installedOnly && !g.installed) return false;
      if (listView.kind === "favorites" && !g.favorite) return false;
      if (listView.kind === "store" && !g.sources.some((s) => s.store === listView.store && !s.variant)) return false;
      if (listView.kind === "collection" && !g.collectionIds.includes(listView.id)) return false;
      if (listView.kind === "tag" && !tagValues(g, listView.field).includes(listView.value)) return false;
      if (listView.kind === "smart" && listView.id === "never-played" && (g.playtimeMinutes > 0 || g.lastPlayed)) return false;
      if (listView.kind === "smart" && listView.id === "achievements" && !(g.achievements && g.achievements.total > 0)) return false;
      return !q || g.title.toLowerCase().includes(q);
    });
    const byTitle = (a: Game, b: Game) => a.sortTitle.localeCompare(b.sortTitle, undefined, { numeric: true });
    const cmp: Record<SortKey, (a: Game, b: Game) => number> = {
      lastPlayed: (a, b) => (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0) || byTitle(a, b),
      playtime: (a, b) => b.playtimeMinutes - a.playtimeMinutes || byTitle(a, b),

    };
    // Achievement progress has its own order: closest to 100% first.
    if (listView.kind === "smart" && listView.id === "achievements") {
      const ratio = (g: Game) => g.achievements!.unlocked / g.achievements!.total;
      return list.sort((a, b) => ratio(b) - ratio(a) || byTitle(a, b));
    }
    return list.sort(cmp[sort]);
  }, [games, listView, search, sort, installedOnly]);

  const viewTitle =
    listView.kind === "home" ? "Home"
    : listView.kind === "all" ? "All games"
    : listView.kind === "favorites" ? "Favorites"
    : listView.kind === "store" ? STORES[listView.store].name
    : listView.kind === "settings" ? "Settings"
    : listView.kind === "collection" ? (collections.find((c) => c.id === listView.id)?.name ?? "")
    : listView.kind === "tag" ? listView.value
    : listView.kind === "smart" ? SMART_LABEL[listView.id]
    : "";

  /** A store badge on a card: that store's games. */
  const openStore = useCallback((store: StoreId) => setView({ kind: "store", store }), []);

  /** Home's library tiles: all games, most played first, or a built-in selection. */
  const openLibrary = useCallback((target: LibraryTarget) => {
    if (target === "never-played" || target === "achievements") {
      setInstalledOnly(false);
      setView({ kind: "smart", id: target });
      return;
    }
    if (target === "most-played") setSort("playtime");
    setInstalledOnly(false);
    setView({ kind: "all" });
  }, []);

  /** Opens a game's page; "back" returns to the library view it was opened from. */
  const openGame = useCallback(
    (game: Game) => setView((v) => ({ kind: "game", id: game.id, from: v.kind === "game" ? v.from : v })),
    [],
  );
  /**
   * Leaves a game's page for the view it was opened from. When that's also the previous step in the
   * history, it's a real step back, so the mouse's forward button returns to the game.
   */
  const closeGame = useCallback(() => {
    const v = lastView.current;
    if (v.kind !== "game") return;
    const prev = backStack.current[backStack.current.length - 1];
    if (prev && JSON.stringify(prev.view) === JSON.stringify(v.from)) goBack();
    else setView(v.from);
  }, [goBack]);
  const launchSource = useCallback(
    (game: Game, sourceId: number) => api.launchGame(game.id, sourceId).catch(showError),
    [showError],
  );

  // --- actions -------------------------------------------------------------

  /** Hands installation to one store copy of a game. */
  const installFrom = useCallback(
    (game: Game, sourceId: number) => api.installGame(game.id, sourceId).catch(showError),
    [showError],
  );

  /**
   * Plays the game, or hands installation to its store if it isn't installed. When several stores
   * can install it, a menu at (x, y), under the button that was clicked, asks which one.
   */
  const launch = useCallback(
    async (game: Game, x?: number, y?: number) => {
      const options = game.installed ? [] : installSources(game);
      if (options.length > 1) {
        setMenu({
          x: x ?? window.innerWidth / 2,
          y: y ?? window.innerHeight / 2,
          items: [
            { type: "header", label: "Install via" },
            ...options.map((s): MenuItem => ({ type: "item", label: STORES[s.store].name, onClick: () => installFrom(game, s.id) })),
          ],
        });
        return;
      }
      // The whole card is clickable, so ignore repeat clicks while a launch is starting or the game runs.
      const now = Date.now();
      if (runningRef.current.has(game.id) || now - (lastLaunch.current.get(game.id) ?? 0) < LAUNCH_COOLDOWN_MS) return;
      lastLaunch.current.set(game.id, now);
      try {
        if (!game.installed && canInstall(game)) await api.installGame(game.id);
        // A manual game whose files are gone: let the user point Shelf at the new location.
        else if (!game.installed && game.sources.some((s) => s.store === "manual")) setDialog({ game, missing: true });
        else await api.launchGame(game.id);
      } catch (e) {
        showError(e);
      }
    },
    [showError, installFrom],
  );

  /**
   * Asks a running game to close (like clicking its window's X, so it can save). Games may ignore
   * that or show their own "save first?" prompt; if this same session is still running after a
   * while, its Quit buttons turn into Force quit. Tied to the session (its start time), so
   * starting the game again never inherits it.
   */
  const [quitRequests, setQuitRequests] = useState<Map<number, { startedAt: number; stuck: boolean }>>(new Map());
  const quitGame = useCallback(
    async (game: Game) => {
      const startedAt = runningRef.current.get(game.id);
      if (startedAt === undefined) return;
      try {
        await api.quitGame(game.id, false);
      } catch (e) {
        showError(e);
        return;
      }
      setQuitRequests((q) => new Map(q).set(game.id, { startedAt, stuck: false }));
      window.setTimeout(() => {
        setQuitRequests((q) => {
          const req = q.get(game.id);
          return req?.startedAt === startedAt ? new Map(q).set(game.id, { startedAt, stuck: true }) : q;
        });
      }, QUIT_GRACE_MS);
    },
    [showError],
  );
  const forceQuitGame = useCallback((game: Game) => api.quitGame(game.id, true).catch(showError), [showError]);
  // Only requests for the session that's running now count.
  const quitStates = useMemo(() => {
    const states = new Map<number, QuitState>();
    for (const [id, req] of quitRequests) {
      if (running.get(id) === req.startedAt) states.set(id, req.stuck ? "stuck" : "closing");
    }
    return states;
  }, [quitRequests, running]);

  const patch = useCallback(
    async (game: Game, p: Parameters<typeof api.updateGame>[1]) => {
      // Optimistic update so stars/hiding feel instant.
      setGames((gs) => gs.map((g) => (g.id === game.id ? { ...g, ...p } : g)));
      try {
        await api.updateGame(game.id, p);
      } catch (e) {
        showError(e);
        refresh();
      }
    },
    [refresh, showError],
  );

  const toggleFavorite = useCallback((g: Game) => patch(g, { favorite: !g.favorite }), [patch]);

  const removeGame = async (game: Game) => {
    const ok = await ask(`Remove "${game.title}" from Shelf?\n\nThis only removes it from your library — no game files are deleted.`, {
      title: "Remove game",
      kind: "warning",
      okLabel: "Remove",
    });
    if (!ok) return;
    try {
      await api.removeGame(game.id);
      await refresh();
    } catch (e) {
      showError(e);
    }
  };

  const toggleCollection = async (game: Game, c: Collection, member: boolean) => {
    try {
      await api.setGameCollection(game.id, c.id, member);
      await refresh();
    } catch (e) {
      showError(e);
    }
  };

  const openGameMenu = useCallback(
    (game: Game, x: number, y: number) => {
      const installedSources = game.sources.filter((s) => s.installed && !s.variant);
      const items: MenuItem[] =
        !game.installed && canInstall(game)
          ? installSources(game).map((s): MenuItem => ({ type: "item", label: `Install via ${STORES[s.store].name}`, onClick: () => installFrom(game, s.id) }))
          : running.has(game.id)
            ? quitStates.get(game.id) === "stuck"
              ? [{ type: "item", label: "Force quit", danger: true, onClick: () => forceQuitGame(game) }]
              : [{ type: "item", label: "Quit game", onClick: () => quitGame(game) }]
            : [{ type: "item", label: "Play", onClick: () => launch(game), disabled: !game.installed }];
      // Merged games: let the user pick which store copy to launch.
      if (installedSources.length > 1) {
        for (const s of installedSources) {
          items.push({ type: "item", label: `Play via ${STORES[s.store].name}`, onClick: () => api.launchGame(game.id, s.id).catch(showError) });
        }
      }
      items.push(
        { type: "separator" },
        { type: "item", label: game.favorite ? "Remove from favorites" : "Add to favorites", onClick: () => toggleFavorite(game) },
        { type: "item", label: "Change cover…", onClick: () => setCoverFor(game) },
        { type: "item", label: "Edit…", onClick: () => setDialog({ game }) },
      );
      if (game.installed) {
        items.push({ type: "item", label: "Open file location", onClick: () => api.openGameLocation(game.id).catch(showError) });
      }
      if (collections.length) {
        items.push({ type: "separator" }, { type: "header", label: "Collections" });
        for (const c of collections) {
          const member = game.collectionIds.includes(c.id);
          items.push({ type: "item", label: c.name, checked: member, onClick: () => toggleCollection(game, c, !member) });
        }
      }
      // Store games would just come back on the next sync, so only manual games can be removed.
      if (game.sources.every((s) => s.store === "manual")) {
        items.push({ type: "separator" }, { type: "item", label: "Remove from library", danger: true, onClick: () => removeGame(game) });
      }
      setMenu({ x, y, items });
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [collections, running, quitStates, launch, installFrom, quitGame, forceQuitGame, patch, toggleFavorite, showError],
  );

  const openCollectionMenu = (c: Collection, x: number, y: number) =>
    setMenu({
      x,
      y,
      items: [
        {
          type: "item",
          label: "Rename…",
          onClick: () => setRenaming(c),
        },
        {
          type: "item",
          label: "Delete collection",
          danger: true,
          onClick: async () => {
            const ok = await ask(`Delete the collection "${c.name}"? The games stay in your library.`, {
              title: "Delete collection",
              kind: "warning",
              okLabel: "Delete",
            });
            if (ok) api.deleteCollection(c.id).then(refresh).catch(showError);
          },
        },
      ],
    });

  const createCollection = async (name: string) => {
    try {
      await api.createCollection(name);
      await refresh();
      return true;
    } catch (e) {
      showError(e);
      return false;
    }
  };

  const closeMenu = useCallback(() => setMenu(null), []);

  // --- render --------------------------------------------------------------

  return (
    <div className="app">
      <Sidebar
        games={games}
        collections={collections}
        view={listView}
        onView={setView}
        onCreateCollection={createCollection}
        onCollectionMenu={openCollectionMenu}
        syncing={syncing}
        running={running}
        onGameMenu={openGameMenu}
        onQuit={quitGame}
        onForceQuit={forceQuitGame}
        quitStates={quitStates}
        updater={updater}
        onOpenUpdate={() => setUpdateOpen(true)}
        onOpenGame={openGame}
      />

      {view.kind === "settings" ? (
        <main className="main">
          <header className="toolbar" data-tauri-drag-region>
            <div className="view-title" data-tauri-drag-region>
              <h1 data-tauri-drag-region>Settings</h1>
            </div>
          </header>
          <section className="grid-scroll">
            <SettingsPage syncing={syncing} onSync={runSync} updater={updater} onOpenUpdate={() => setUpdateOpen(true)} />
          </section>
        </main>
      ) : listView.kind === "home" ? (
        // Stays mounted (hidden) behind a game's page, like the library.
        <main className="main" style={view.kind === "game" ? { display: "none" } : undefined}>
          <header className="toolbar" data-tauri-drag-region>
            <div className="view-title" data-tauri-drag-region>
              <h1 data-tauri-drag-region>Home</h1>
            </div>
          </header>
          <section className="grid-scroll">
            <HomePage games={games} running={running} onOpen={openGame} onLaunch={launch} onLibrary={openLibrary} />
          </section>
        </main>
      ) : (
      // Stays mounted (hidden) behind a game's page, so going back keeps the scroll position.
      <main className="main" style={view.kind === "game" ? { display: "none" } : undefined}>
        <header className="toolbar" data-tauri-drag-region>
          {listView.kind === "smart" && (
            <div className="view-chip">
              <span className="muted">Showing</span>
              <strong>{SMART_LABEL[listView.id]}</strong>
              <button className="icon-btn" title="Show all games" onClick={() => setView({ kind: "all" })}>
                <Icon name="close" size={13} />
              </button>
            </div>
          )}
          {listView.kind === "tag" && (
            // What the library is filtered to; ✕ goes back to All games.
            <div className="view-chip">
              <span className="muted">{TAG_LABEL[listView.field]}</span>
              <strong>{listView.value}</strong>
              <button className="icon-btn" title="Show all games" onClick={() => setView({ kind: "all" })}>
                <Icon name="close" size={13} />
              </button>
            </div>
          )}
          <div className="search">
            <Icon name="search" />
            <input
              ref={searchRef}
              value={search}
              placeholder="Search library  (Ctrl+F)"
              onChange={(e) => setSearch(e.target.value)}
              onKeyDown={(e) => e.key === "Escape" && (setSearch(""), e.currentTarget.blur())}
            />
          </div>
          <div className="spacer" data-tauri-drag-region />
          <div className="segmented" role="group" aria-label="Which games to show">
            <button className={installedOnly ? "" : "on"} onClick={() => setInstalledOnly(false)}>
              All
            </button>
            <button className={installedOnly ? "on" : ""} onClick={() => setInstalledOnly(true)}>
              Installed
            </button>
          </div>
          <div className="segmented" role="group" aria-label="Sort by">
            {SORTS.map((s) => (
              <button key={s.key} className={sort === s.key ? "on" : ""} onClick={() => setSort(s.key)}>
                {s.label}
              </button>
            ))}
          </div>
        </header>

        <section className="grid-scroll">
          {loaded && games.length === 0 ? (
            <div className="empty">
              <img
                className={syncing ? "empty-art small" : "empty-art"}
                src={syncing ? catCurious : catPeek}
                alt=""
                draggable={false}
              />
              <h2>Your shelf is empty</h2>
              <p className="muted">
                {syncing
                  ? "Looking for your games…"
                  : "Connect a store in Settings, add a game by picking its .exe, or drag an .exe or a shortcut onto this window."}
              </p>
              <div className="row">
                <button className="btn" onClick={() => setView({ kind: "settings" })}>
                  Sign in to Steam
                </button>
                <button className="btn primary" onClick={() => setDialog({ game: null })}>
                  <Icon name="plus" /> Add a game
                </button>
              </div>
            </div>
          ) : loaded && visibleGames.length === 0 ? (
            <div className="empty">
              <img className="empty-art small" src={catCurious} alt="" draggable={false} />
              <p className="muted">{search ? `No games match "${search}".` : "Nothing here yet."}</p>
            </div>
          ) : (
            <>
            <SignInBanner statuses={storeStatus} games={games} onSignIn={() => setView({ kind: "settings" })} />
            <div className="grid" style={{ "--tile": `${tileSize}px` } as React.CSSProperties}>
              {visibleGames.map((g) => (
                <GameTile
                  key={g.id}
                  game={g}
                  running={running.has(g.id)}
                  onOpen={openGame}
                  onStore={openStore}
                  onLaunch={launch}
                  onContextMenu={openGameMenu}
                  onQuit={quitGame}
                  onForceQuit={forceQuitGame}
                  quitState={quitStates.get(g.id)}
                />
              ))}
            </div>
            </>
          )}
        </section>
        <footer className="statusbar">
          <span className="muted">
            {viewTitle} · {visibleGames.length} {visibleGames.length === 1 ? "game" : "games"}
          </span>
          <div className="spacer" />
          <Icon name="grid" size={13} />
          <input
            className="size-slider"
            type="range"
            min={120}
            max={280}
            step={10}
            value={tileSize}
            onChange={(e) => setTileSize(Number(e.target.value))}
            title="Poster size"
            aria-label="Poster size"
          />
          <button className="add-btn" onClick={() => setDialog({ game: null })} title="Add a game">
            <Icon name="plus" size={16} />
          </button>
        </footer>
      </main>
      )}

      {view.kind === "game" && detailGame && (
        <main className="main">
          <GameDetail
            game={detailGame}
            running={running.has(detailGame.id)}
            quitState={quitStates.get(detailGame.id)}
            backLabel={viewTitle}
            onBack={closeGame}
            onLaunch={launch}
            onLaunchSource={launchSource}
            onQuit={quitGame}
            onForceQuit={forceQuitGame}
            onToggleFavorite={toggleFavorite}
            onMenu={openGameMenu}
            onError={showError}
            onTag={(field, value) => setView({ kind: "tag", field, value })}
          />
        </main>
      )}

      <WindowControls />
      {updateOpen && <UpdateDialog updater={updater} gameRunning={running.size > 0} onClose={() => setUpdateOpen(false)} />}
      <UpdatedDialog updater={updater} />
      {menu && <ContextMenu {...menu} onClose={closeMenu} />}
      {dialog && (
        <GameDialog game={dialog.game} initial={dialog.initial} missing={dialog.missing} onClose={() => setDialog(null)} onSaved={() => refresh().catch(showError)} />
      )}
      {coverFor && (
        <CoverPicker
          game={coverFor}
          onClose={() => setCoverFor(null)}
          onChanged={() => refresh().catch(showError)}
        />
      )}
      {renaming && (
        <PromptDialog
          title="Rename collection"
          initial={renaming.name}
          onClose={() => setRenaming(null)}
          onSubmit={(name) => {
            if (name !== renaming.name) api.renameCollection(renaming.id, name).then(refresh).catch(showError);
          }}
        />
      )}
      {toast && (
        <div className="toast" onClick={() => setToast(null)}>
          {toast}
        </div>
      )}
    </div>
  );
}
