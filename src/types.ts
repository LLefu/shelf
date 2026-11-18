export type StoreId = "steam" | "gog" | "epic" | "ubisoft" | "battlenet" | "ea" | "manual";

export interface Source {
  id: number;
  store: StoreId;
  storeGameId: string;
  installed: boolean;
  installPath: string | null;
  exePath: string | null;
  launchArgs: string | null;
  playtimeMinutes: number;
  lastPlayed: number | null;
}

export interface Game {
  id: number;
  title: string;
  sortTitle: string;
  favorite: boolean;
  coverPath: string | null;
  hasCustomCover: boolean;
  defaultSourceId: number | null;
  addedAt: number;
  installed: boolean;
  playtimeMinutes: number;
  lastPlayed: number | null;
  sources: Source[];
  collectionIds: number[];
  achievements: Achievements | null;
}

export interface Collection {
  id: number;
  name: string;
  sortOrder: number;
}

export interface ManualGameInput {
  title: string;
  exePath: string;
  launchArgs: string | null;
  workingDir: string | null;
}

export interface GamePatch {
  title?: string;
  favorite?: boolean;
  defaultSourceId?: number;
}

export type View =
  | { kind: "all" }
  | { kind: "favorites" }
  | { kind: "store"; store: StoreId }
  | { kind: "collection"; id: number }
  | { kind: "settings" };

export type SortKey = "title" | "lastPlayed" | "playtime";

export interface SyncReport {
  added: number;
  updated: number;
  errors: string[];
}

export interface SteamSettings {
  hasApiKey: boolean;
  steamId: string | null;
  steamInstalled: boolean;
}

export interface Achievements {
  unlocked: number;
  total: number;
}
