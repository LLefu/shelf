# Changelog

What changed in each Shelf release, newest first. Each version's section becomes its GitHub
release notes and the "What's new" Shelf shows before and after updating.

Write new changes under **Unreleased**; `npm run release <version>` moves them into a version.

## [Unreleased]

## [0.4.0] - 2026-12-17

### Added
- **DLC on a game's page** (Steam games): every DLC with a small image, the ones you own first with a check (when you're signed in to Steam). DLC you own that's no longer sold shows up too, like a past season's bundle. Long lists scroll in their own box. Click one to open its store page in Steam.

### Changed
- **Art stays up to date.** When a game gets new store art (a new season, a new look), Shelf now picks it up: Steam covers and banners are checked once a day, Epic and GOG covers once a week. Your own custom covers are never replaced.

## [0.3.1] - 2026-12-04

### Fixed
- **Steam and Epic games get sessions too.** Shelf showed them as playing but didn't record the session, so they were missing from a game's sessions and from Home's activity stats. Their total playtime still comes from the store.
- A little more room between the game's name and the Quit button in the Now playing card.

## [0.3.0] - 2026-12-04

### Added
- **Friends on a game's page** (Steam games, when you're signed in to Steam): which of your friends own the game, who's playing it right now, their hours and achievement progress, and whose wishlist it's on. Click a friend to open their profile in Steam.
- **Friends online** on Home, under Continue playing: a thin strip of your Steam friends who are online and what they're playing, refreshed every minute. Click a game you own there to open its page.

### Changed
- Your **favorites live in the sidebar** now, with their icon and name, like a quick-launch list: click one to open its page, right-click for its menu. The separate Favorites page is gone. Steam games show their own icon there; other games get one from SteamGridDB.
- Home's game lists and the tray menu show those square icons too, instead of tiny covers.
- Continue playing shows as many games as fit the window, without scrolling sideways.

## [0.2.0] - 2026-11-28

### Added
- A **Home page**, where Shelf now opens: continue where you left off, this week against last week with your streak and the games you played, games new in your library, your library at a glance, your most played games, games you're close to finishing the achievements of, and your activity over 7 days to 12 months (time played per day, week or month, when in the week you play, and what you played most).
- Home and Settings use the full width of the window.
- **Click through everything**: on a game's page, Achievements opens your achievements in Steam, each store row opens the game in that store's app, "Installed" opens the game's folder, genres and developers show all your games with them, and the Metacritic score opens Metacritic. On Home, the library tiles open the matching part of your library (most played, never played, achievement progress), and clicking a day in Time played or a cell in When you play lists those sessions. The Now playing card opens the game, and a store badge on a card shows that store's games.
- A new **tray menu** in Shelf's own style (right-click the tray icon): your recent games to start straight away, the game you're playing with Quit, and Home, Library and Settings.
- **Back and forward** with your mouse's side buttons or Alt+Left/Right, back to where you'd scrolled. New pages start at the top.
- **Start with Windows**, on by default: Shelf starts quietly in the tray when you log in, so playtime is tracked from the start. Turn it off in Settings → General.

### Changed
- **Settings** is redesigned: every store as a tile in one grid, with General and About side by side, so it all fits at a glance.
- **Community covers work out of the box**: Shelf has a SteamGridDB key built in, so there's no key to set up anymore.
- When an update is ready, the card above Settings has an **Update** button and a **What's new** button for the changelog.
- **Release notes** in Settings open inside Shelf, with the notes of every version.
- An expired **Battle.net** sign-in no longer shows in the library banner. Battle.net asks for your password again after about a day; your games stay and installed ones keep working. Settings shows when the game list was last updated, with a button to refresh it.

## [0.1.0] - 2026-11-27

The first release: one library for every game you own.

### Stores
- Sign in to **Steam, Epic Games, GOG, EA app, Ubisoft Connect and Battle.net** and see every game you own in one place, plus games you add yourself (an .exe or a shortcut).
- Games you own on several stores show up as **one card**, with playtime from every store added together.
- Shows which games are installed, and installs the rest through their store. When a game is on more than one store, you pick which one.

### Playing
- **Play** from the card or the game's page; Shelf tracks every session itself, also for stores that don't share playtime.
- A **Now playing** card with the session time, and **Quit** (or Force quit when a game hangs) from the card, the sidebar or the tray.
- The tray icon wakes up while you play.

### Your library
- A **page for every game**: banner art, playtime, last played, achievements, your copies per store, the store's description, developer, release date, genres, Metacritic score, and your recent sessions.
- Favorites, collections, sorting by recently or most played, and a search (Ctrl+F).
- Change any cover, with SteamGridDB art if you add a key.
- **Open file location** goes straight to the game's .exe.

### Shelf itself
- Updates itself: you'll see what's new and can update with one click.
