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
  /** Steam: "owned", or "family" (borrowed through Steam Families). */
  ownership: string | null;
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
  /** A small square icon (Steam games), for lists where the cover is too tall. */
  iconUrl: string | null;
  /** A small square icon from SteamGridDB (file path), for games without a Steam icon. */
  iconPath: string | null;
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
  /** From the store details (empty until Shelf has looked them up). */
  genres: string[];
  developers: string[];
  publishers: string[];
}

/** Built-in library selections: games never played, games with achievements (by progress). */
export type SmartView = "never-played" | "achievements";

/** What a tag view filters the library on. */
export type TagField = "genre" | "developer" | "publisher";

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
  | { kind: "home" }
  | { kind: "all" }
  | { kind: "store"; store: StoreId }
  | { kind: "collection"; id: number }
  /** A built-in selection of the library, opened from Home's tiles. */
  | { kind: "smart"; id: SmartView }
  /** Games with a genre, developer or publisher (from a game page's chips). */
  | { kind: "tag"; field: TagField; value: string }
  | { kind: "settings" }
  /** A game's detail page; `from` is the view to go back to. */
  | { kind: "game"; id: number; from: View };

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
  /** When the game list was last fetched (unix seconds); only kept for Battle.net. */
  listUpdatedAt: number | null;
}

/** Store info for a game's detail page (looked up once, then saved). */
export interface GameDetails {
  /** False when no store knew the game. */
  found: boolean;
  description: string | null;
  developers: string[];
  publishers: string[];
  releaseDate: string | null;
  genres: string[];
  metacritic: number | null;
  /** The game's page on Metacritic. */
  metacriticUrl: string | null;
  /** Wide banner image (local path). */
  heroPath: string | null;
  /** Transparent logo image (local path). */
  logoPath: string | null;
}

/** One session Shelf tracked (unix seconds). */
export interface PlaySession {
  startedAt: number;
  endedAt: number;
  store: StoreId | null;
}

export interface GameSessions {
  count: number;
  totalSeconds: number;
  firstPlayed: number | null;
  /** Newest first. */
  recent: PlaySession[];
}

/** One session Shelf tracked, of any game (unix seconds). */
export interface PlayedSession {
  gameId: number;
  startedAt: number;
  endedAt: number;
}

/** Sessions for the home page's activity section. */
export interface ActivityData {
  sessions: PlayedSession[];
  /** When Shelf tracked its very first session, if ever. */
  trackingSince: number | null;
}

/** A Steam friend, on a game's page. */
export interface SteamFriend {
  steamId: string;
  name: string;
  avatarUrl: string | null;
  /** "playing" means this game, right now; "in-game" another game. */
  status: "playing" | "in-game" | "online" | "away" | "offline";
  lastOnline: number | null;
  playtimeMinutes: number;
  /** Played in the past two weeks. */
  recentMinutes: number;
  achievements: Achievements | null;
}

export interface GameFriends {
  owners: SteamFriend[];
  wishlisted: SteamFriend[];
}

/** A Steam friend who's online, for the home page. */
export interface OnlineFriend {
  steamId: string;
  name: string;
  avatarUrl: string | null;
  status: "in-game" | "online" | "away";
  /** The Steam app they're playing, and its name. */
  gameAppid: string | null;
  gameName: string | null;
}

/** One DLC of a game's Steam copy. */
export interface Dlc {
  appid: number;
  /** Without the game's name in front. */
  name: string;
  /** E.g. "Expansion", when the store names that kind in front of the game. */
  kind: string | null;
  imageUrl: string | null;
  /** Release date (unix seconds). */
  released: number | null;
  /** null when Shelf can't tell (not signed in to Steam). */
  owned: boolean | null;
}
