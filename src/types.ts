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
  hidden: boolean;
  coverPath: string | null;
  defaultSourceId: number | null;
  addedAt: number;
  installed: boolean;
  playtimeMinutes: number;
  lastPlayed: number | null;
  sources: Source[];
  collectionIds: number[];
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
  hidden?: boolean;
  defaultSourceId?: number;
}

export type View =
  | { kind: "all" }
  | { kind: "installed" }
  | { kind: "favorites" }
  | { kind: "hidden" }
  | { kind: "store"; store: StoreId }
  | { kind: "collection"; id: number };

export type SortKey = "title" | "lastPlayed" | "playtime" | "added";
