# Shelf — Specification

A personal game library hub for Windows. One place that shows every game you own
across Steam, GOG, Epic, Ubisoft Connect, Battle.net, EA and manually added games,
with proper poster art, and launches them through their own launchers.

## Principles

- **Local only.** No server, cloud, account or telemetry of our own. The app talks
  directly to store APIs and art sources; everything else (library database,
  tokens, image cache, settings) lives on this PC.
- **Personal first, shareable later.** API keys are entered by the user in Settings,
  never hardcoded, so the app can be released later without rework.
- **Launcher, not installer.** Install, update and uninstall are handed off to each
  store's own client.

## Tech stack

| Layer    | Choice |
|----------|--------|
| Shell    | Tauri 2 (Rust) |
| UI       | React + TypeScript, Vite, plain CSS (dark theme) |
| Storage  | SQLite via `rusqlite` (bundled), in the app data dir |
| Secrets  | Windows Credential Manager (store tokens / API keys) |
| Images   | Cached on disk in the app data dir, served via Tauri asset protocol |

## Stores

| Store | Owned games | Installed detection | Launch |
|---|---|---|---|
| Steam | Web API (user's API key + SteamID64) | `libraryfolders.vdf` + `appmanifest_*.acf` | `steam://rungameid/<appid>` |
| GOG | Embedded OAuth login (unofficial API) | Registry / GOG Galaxy data | GOG Galaxy or game exe |
| Epic | Embedded OAuth login (Legendary-style) | Launcher manifests (`*.item`) | `com.epicgames.launcher://apps/...?action=launch` |
| Ubisoft Connect | Best effort | Registry + launcher config | `uplay://launch/<id>` |
| Battle.net | Best effort | Registry / `product.db` | `battlenet://` |
| EA App | Best effort | Registry / install data | EA launch URI |
| Manual | User adds any `.exe` | File exists | Direct process launch |

The unofficial GOG/Epic flows can break when those stores change things; each store
integration is isolated so one breaking never affects the others.

## Data model

- **game**: one logical game (title, sort title, favorite, hidden, custom cover, added date).
- **game_source**: one copy of a game on one store (store, store id, installed,
  install path / exe / launch URI, store-reported playtime, last played).
  Several sources can belong to one game, so duplicates across stores **merge into one tile**.
- **collection** + **collection_game**: user shelves / tags.
- **play_session**: sessions tracked by Shelf itself (start, end, source).
- **setting**: key/value settings (grid size, default sort, API keys reference, ...).

## Library features (v1)

- Dark **poster grid** with a sidebar: All, Installed, Favorites, per store, collections.
- Search, filter (store, installed, favorites, hidden), sort (A–Z, recently played,
  playtime, recently added).
- Store badges on each tile; merged games show one badge per store.
- Choose a default store per merged game, or pick when launching.
- Favorites, hide games, custom collections, grid-size slider.
- **Playtime:** Steam/GOG reported playtime, plus sessions Shelf tracks for games it
  launches while it's open (even minimized).
- **Sync on startup:** refresh libraries and install status each launch.
- Manual `.exe` games with their own art.

## Artwork

1. Store-provided art first (Steam CDN, GOG, Epic).
2. Fill gaps from **SteamGridDB** (free API key, set in Settings).
3. Cache everything on disk; user can pick an alternative cover per game.

## Out of scope for v1 (but designed for)

- **Game detail page** (hero banner, description, screenshots, genres, achievements).
  The data model and routing leave room for this.
- IGDB metadata, system tray, start with Windows, installer/auto-update.

## Build order

1. ✅ Scaffold, database, poster-grid UI, manual `.exe` games, collections, playtime tracking.
2. ✅ Steam (owned games, install detection, launch, install via Steam, store art).
3. ✅ Artwork pipeline (SteamGridDB, cache, cover picker).
4. Epic + GOG logins.
5. Ubisoft / Battle.net / EA detection.
6. Duplicate merging across stores, polish.

## Development

Prerequisites: Node 20+, Rust (stable), WebView2 (preinstalled on Windows 11).

```sh
npm install
npm run tauri dev     # run the app
npm run tauri build   # build an installer
```
