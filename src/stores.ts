import type { Game, Source, StoreId } from "./types";

export interface StoreMeta {
  name: string;
  /** Short label used on poster badges. */
  short: string;
  color: string;
}

export const STORES: Record<StoreId, StoreMeta> = {
  steam: { name: "Steam", short: "Steam", color: "#66c0f4" },
  gog: { name: "GOG", short: "GOG", color: "#b57cf0" },
  epic: { name: "Epic Games", short: "Epic", color: "#e6e6e6" },
  ubisoft: { name: "Ubisoft Connect", short: "Ubi", color: "#3d8bff" },
  battlenet: { name: "Battle.net", short: "B.net", color: "#20a4ff" },
  ea: { name: "EA app", short: "EA", color: "#ff5a5a" },
  manual: { name: "Other games", short: "PC", color: "#9aa3b2" },
};

export const STORE_ORDER: StoreId[] = ["steam", "gog", "epic", "ubisoft", "battlenet", "ea", "manual"];

export function formatPlaytime(minutes: number): string {
  if (minutes <= 0) return "Never played";
  if (minutes < 60) return `${minutes} min`;
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  // Minutes only matter for shorter playtimes, and never as "0 min".
  return h >= 100 || m === 0 ? `${h} h` : `${h} h ${m} min`;
}

export function formatLastPlayed(ts: number | null): string {
  if (!ts) return "Never";
  const days = Math.floor((Date.now() / 1000 - ts) / 86400);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 30) return `${days} days ago`;
  return new Date(ts * 1000).toLocaleDateString();
}

const INSTALL_ORDER: StoreId[] = ["steam", "gog", "epic", "ea", "ubisoft", "battlenet"];

/** The store copies that can install a game, one per store, Steam first (like the backend). */
export function installSources(game: Game): Source[] {
  return INSTALL_ORDER.flatMap((store) => {
    const s = game.sources.find((src) => src.store === store && !src.variant);
    return s ? [s] : [];
  });
}

/** The store Shelf hands installs to by default, or null if none can. */
export function installStore(game: Game): StoreId | null {
  return installSources(game)[0]?.store ?? null;
}

/** Not installed, but a store can install it for us. */
export function canInstall(game: Game): boolean {
  return installStore(game) !== null;
}
