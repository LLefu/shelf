import { invoke } from "@tauri-apps/api/core";
import type {
  ActivityData,
  Collection,
  Dlc,
  Game,
  GameDetails,
  GamePatch,
  GameSessions,
  GameFriends,
  OnlineFriend,
  Guard,
  LoginSession,
  ManualGameInput,
  PollResult,
  RunningGame,
  SgdbGame,
  SgdbGrid,
  SteamSettings,
  AccountStore,
  StoreAccounts,
  StoreStatus,
  SyncReport,
} from "./types";

export const api = {
  listGames: () => invoke<Game[]>("list_games"),
  syncLibrary: () => invoke<SyncReport>("sync_library"),
  getSteamSettings: () => invoke<SteamSettings>("get_steam_settings"),
  steamLoginQr: () => invoke<LoginSession>("steam_login_qr"),
  steamLoginPassword: (account: string, password: string) =>
    invoke<LoginSession>("steam_login_password", { account, password }),
  steamLoginCode: (clientId: string, steamId: string, code: string, guard: Guard) =>
    invoke<void>("steam_login_code", { clientId, steamId, code, guard }),
  steamLoginPoll: (clientId: string, requestId: string) => invoke<PollResult>("steam_login_poll", { clientId, requestId }),
  steamSignOut: () => invoke<SteamSettings>("steam_sign_out"),
  getStoreAccounts: () => invoke<StoreAccounts>("get_store_accounts"),
  getStoreStatus: () => invoke<StoreStatus[]>("get_store_status"),
  storeSignIn: (store: AccountStore) => invoke<StoreAccounts>("store_sign_in", { store }),
  storeSignOut: (store: AccountStore) => invoke<StoreAccounts>("store_sign_out", { store }),
  installGame: (gameId: number, sourceId?: number) => invoke<void>("install_game", { gameId, sourceId: sourceId ?? null }),
  /** Whether this build can use SteamGridDB (it has a key built in). */
  sgdbAvailable: () => invoke<boolean>("get_sgdb_settings"),
  sgdbFindGame: (gameId: number) => invoke<SgdbGame | null>("sgdb_find_game", { gameId }),
  sgdbSearch: (query: string) => invoke<SgdbGame[]>("sgdb_search", { query }),
  sgdbGrids: (sgdbGameId: number) => invoke<SgdbGrid[]>("sgdb_grids", { sgdbGameId }),
  setCoverFromUrl: (gameId: number, url: string) => invoke<void>("set_cover_from_url", { gameId, url }),
  addManualGame: (input: ManualGameInput, coverPath: string | null) =>
    invoke<number>("add_manual_game", { input, coverPath }),
  updateManualSource: (sourceId: number, input: ManualGameInput) =>
    invoke<void>("update_manual_source", { sourceId, input }),
  updateGame: (id: number, patch: GamePatch) => invoke<void>("update_game", { id, patch }),
  removeGame: (id: number) => invoke<void>("remove_game", { id }),
  setCover: (id: number, imagePath: string | null) => invoke<void>("set_cover", { id, imagePath }),
  allowImagePreview: (path: string) => invoke<void>("allow_image_preview", { path }),
  resolveShortcut: (path: string) =>
    invoke<{ name: string; target: string; arguments: string | null; workingDir: string | null }>("resolve_shortcut", { path }),
  launchGame:(gameId: number, sourceId?: number) =>
    invoke<void>("launch_game", { gameId, sourceId: sourceId ?? null }),
  runningGames: () => invoke<RunningGame[]>("running_games"),
  quitGame: (gameId: number, force: boolean) => invoke<void>("quit_game", { gameId, force }),
  openGameLocation: (gameId: number) => invoke<void>("open_game_location", { gameId }),
  openInStore: (sourceId: number) => invoke<void>("open_in_store", { sourceId }),
  openAchievements: (gameId: number) => invoke<void>("open_achievements", { gameId }),
  gameDetails: (gameId: number) => invoke<GameDetails>("game_details", { gameId }),
  gameSessions: (gameId: number) => invoke<GameSessions>("game_sessions", { gameId }),
  gameFriends: (gameId: number) => invoke<GameFriends | null>("game_friends", { gameId }),
  gameDlc: (gameId: number) => invoke<Dlc[] | null>("game_dlc", { gameId }),
  openSteamStorePage: (appid: number) => invoke<void>("open_steam_store_page", { appid }),
  onlineFriends: () => invoke<OnlineFriend[] | null>("online_friends"),
  openSteamProfile: (steamId: string) => invoke<void>("open_steam_profile", { steamId }),
  activity: (since: number) => invoke<ActivityData>("activity", { since }),
  listCollections: () => invoke<Collection[]>("list_collections"),
  createCollection: (name: string) => invoke<Collection>("create_collection", { name }),
  renameCollection: (id: number, name: string) => invoke<void>("rename_collection", { id, name }),
  deleteCollection: (id: number) => invoke<void>("delete_collection", { id }),
  setGameCollection: (gameId: number, collectionId: number, member: boolean) =>
    invoke<void>("set_game_collection", { gameId, collectionId, member }),
  getSettings: () => invoke<Record<string, string>>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
};

/** Commands reject with the backend's error message as a plain string. */
export function errorMessage(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}
