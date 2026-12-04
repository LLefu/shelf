# Shelf — Specification

A personal game library hub for Windows. One place that shows every game you own across
Steam, Epic Games, GOG, EA, Ubisoft Connect, Battle.net plus manually added games,
with proper poster art, playtime and achievements, and launches them through their own launchers.

## Principles

- **Local only.** No server, cloud, account or telemetry of our own. The app talks directly to
  store APIs and art sources; everything else (library database, tokens, image cache, settings)
  lives on this PC. Tokens and keys live in Windows Credential Manager (`Shelf:*`).
- **Sign in, don't configure.** Stores are connected by signing in, never by pasting API keys.
- **Launcher, not installer.** Install, update and uninstall are handed off to each store's client.
- **Generic logic.** Nothing is special-cased for individual games.

## Tech stack

| Layer    | Choice |
|----------|--------|
| Shell    | Tauri 2 (Rust), tray icon, single instance |
| UI       | React + TypeScript, Vite, plain CSS (dark theme) |
| Storage  | SQLite via `rusqlite` (bundled) in the app data dir, schema migrations in `db.rs` |
| Secrets  | Windows Credential Manager (long values are split into parts) |
| Images   | Cached on disk in `covers/`, served via the Tauri asset protocol |

## Stores

| Store | Sign-in | Owned games | Installed | Launch | Playtime |
|---|---|---|---|---|---|
| Steam | In-app: QR code (Steam app) or password + Steam Guard, via Steam's auth API as a web browser; finalized and renewed like the Steam website (`jwt/finalizelogin`, `jwt/refresh`). Never poses as another Steam app. | `GetOwnedGames` + Steam Families library | `libraryfolders.vdf` + `appmanifest_*.acf` | `steam://rungameid/` | Steam |
| Epic | Epic's login page in a Shelf window | Library service + catalog | Launcher manifests (`*.item`) | `com.epicgames.launcher://` | Epic |
| GOG | GOG's login page in a Shelf window | `user/data/games` + public catalog | Registry (`GOG.com\Games`) | Runs the exe directly | Shelf's watcher |
| Manual | — | User adds an `.exe` or shortcut (`.lnk`) | File exists | Runs the exe | Shelf's watcher |
| EA | EA's login page in a Shelf window; its cookies (Credential Manager) yield access tokens | GraphQL `ownedGameProducts` + offers (titles, pack art) | Uninstall entries with `__Installer\installerdata.xml` | `origin2://game/launch` | Shelf's watcher |
| Ubisoft Connect | Ubisoft's login page; a hand-off script passes the session from local storage; renewed with the remember-me ticket | GraphQL `games(isOwned)` (PC only) | Registry (`Ubisoft\Launcher\Installs`) | `uplay://launch/` | Shelf's watcher |
| Battle.net | Blizzard's account page; its cookies are replayed and renewed | `account.battle.net/api/games-and-subs` + classic games | Agent `product.db` (product codes) + uninstall entries | `Battle.net.exe --exec="launch <code>"` | Shelf's watcher |

Only real games are listed: Steam apps are classified through the store API (software, playtests,
demos and test branches are dropped), Epic/GOG items through their catalogs (DLC/add-ons dropped).
Catalog lookups are cached (`steam_app`, `catalog_cache`).

The Epic/GOG/EA/Ubisoft/Battle.net sign-ins and the Steam family API are unofficial (the same ones Heroic, Legendary and
Playnite use) and can change; each store is isolated so one breaking never affects the others.

## Library

- **One card per game.** Copies from different stores merge by (normalized) title; a store never
  merges two of its own games. Playtime adds up across stores; "Play via …" in the right-click menu.
- **Steam Families:** borrowed games show a family badge (only when you don't own the game yourself).
- **Achievements ring** on the poster (Steam, batched via `GetAchievementsProgress`).
- Dark poster grid, sidebar (All, per store, favorite games, collections), search, All/Installed toggle,
  sort by recently played / most played, poster size slider, click a card to play/install.
- Favorites and collections via right-click. Store games can't be removed (they'd return on sync).
- **Sync** on startup (and "Sync now"): Steam, then Epic and GOG; per-store errors are reported.

## Playtime

- Stores that report playtime (Steam, Epic) are used as-is.
- Everything else is tracked by a generic **process watcher**: a game's process family is the
  process Shelf launched, or any process running from the game's folder, plus everything it
  starts. A root whose child ran 60s+ is treated as a launcher; the session ends when only the
  idle launcher is left. Broad or shared folders are never used for matching.
- The watcher also shows "Playing" for Steam/Epic games without recording (no double counting).
- Closing the window hides Shelf to the tray (setting) so tracking continues.

## Artwork

Custom cover (user) → store portrait art (Epic/GOG catalog, Steam local cache, Steam CDN, Steam
store API asset paths) → Steam store match by exact title → SteamGridDB (key built in at compile time from `SHELF_SGDB_KEY`: the repo secret for releases, your environment for dev builds; no key, no SteamGridDB).
Right-click → Change cover… browses SteamGridDB or picks a local file.

## Planned

- Achievement list on the game page (names, icons, unlock dates; needs the Steam sign-in).
- Choosing a default store per merged game; manual merge/split of cards.

## Releases

- Public repo: github.com/LLefu/shelf. Every `v*` tag builds the Windows installer (NSIS,
  per-user, no admin) in GitHub Actions and publishes a release with that version's
  CHANGELOG.md section as its notes (`scripts/changelog.mjs` also checks the tag matches the
  app's version).
- In-app updates (`tauri-plugin-updater`) read `latest.json` from the latest release. Update files
  are signed; the public key is in `tauri.conf.json`, the private key in `~/.tauri/shelf-updater.key`
  and the repo secret `TAURI_SIGNING_PRIVATE_KEY`. Losing it means existing installs can't update.
- Shelf checks 20 s after start and every 6 hours (not in dev builds), or from Settings → About.
  It shows the changelog, won't restart while a game runs, and shows the changelog once more
  after restarting into the new version.
- To release: notes under Unreleased in CHANGELOG.md, `npm run release <version>`,
  `git push --follow-tags`.

## Development

Prerequisites: Node 22+, Rust (stable), WebView2 (preinstalled on Windows 11).

```sh
npm install
npm run tauri dev     # run the app
npm run tauri build   # build an installer
cd src-tauri && cargo test                            # unit tests
cd src-tauri && cargo test -- --ignored --nocapture   # live checks against real services / this PC
```
