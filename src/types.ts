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
  /** A hidden test build of this game (experimental, playtest…): only its playtime counts. */
  variant: boolean;
  /** The store's own name for this copy, e.g. "Satisfactory Experimental". */
  storeTitle: string | null;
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
  /** Only available through Steam Families (you don't own it yourself). */
  familyShared: boolean;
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

export type SortKey = "lastPlayed" | "playtime";

export interface SyncReport {
  added: number;
  updated: number;
  errors: string[];
}

export interface SteamSettings {
  steamInstalled: boolean;
  signedIn: boolean;
}

export interface Achievements {
  unlocked: number;
  total: number;
}

export interface SgdbGame {
  id: number;
  name: string;
  releaseDate: number | null;
  verified: boolean;
}

export interface SgdbGrid {
  id: number;
  url: string;
  thumb: string;
  width: number;
  height: number;
  style: string;
  score: number;
  author: { name: string } | null;
}

/** How Steam wants a sign-in confirmed. */
export type Guard = "none" | "email_code" | "device_code" | "device_confirmation" | "email_confirmation";

export interface LoginSession {
  clientId: string;
  requestId: string;
  intervalMs: number;
  challengeUrl: string | null;
  steamId: string | null;
  guards: Guard[];
  guardHint: string | null;
}

export type PollResult =
  | { status: "pending"; challenge_url: string | null }
  | { status: "done"; steam_id: string; account_name: string | null };

/** Signed-in store accounts: a display name, or null when not signed in. */
export interface StoreAccounts {
  epic: string | null;
  gog: string | null;
  ea: string | null;
  ubisoft: string | null;
  battlenet: string | null;
}

/** Stores that sign in through their own login page. */
export type AccountStore = keyof StoreAccounts;

/** A game that is running right now; `startedAt` is when this session began (unix seconds). */
export interface RunningGame {
  gameId: number;
  startedAt: number;
}

/** A quit in progress: asked to close ("closing"), or still running after a while ("stuck"). */
export type QuitState = "closing" | "stuck";

/** A store's sign-in state, for the library banner. */
export interface StoreStatus {
  store: StoreId;
  signedIn: boolean;
  /** The last sync couldn't use the sign-in (expired): it needs to be redone. */
  signInProblem: boolean;
}
