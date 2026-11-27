# Shelf

All your PC games in one library. Shelf brings together what you own on **Steam, Epic Games,
GOG, EA app, Ubisoft Connect and Battle.net**, plus anything you add yourself, and tracks how
long you play.

- One card per game, even when you own it on several stores, with playtime from every store added up.
- A page per game with banner art, playtime, achievements, your sessions and store info.
- Play, install (from the store you pick) and quit games from one place.
- Lives in the tray, and keeps tracking playtime with the window closed.
- Updates itself, with the changelog shown in the app.

Windows only.

## Install

Download the installer (`Shelf_x.y.z_x64-setup.exe`) from the
[latest release](https://github.com/LLefu/shelf/releases/latest) and run it. No admin rights
needed. Shelf checks for updates by itself afterwards.

Sign-ins are stored in Windows Credential Manager and never leave your PC except to talk to the
stores themselves.

## Development

Needs [Node.js](https://nodejs.org) 22+ and [Rust](https://rustup.rs) (stable).

```sh
npm install
npm run tauri dev
```

Tests: `cargo test` in `src-tauri`. See [SPEC.md](SPEC.md) for how Shelf works.

## Releasing

1. Write what changed under **Unreleased** in [CHANGELOG.md](CHANGELOG.md).
2. `npm run release 0.2.0` moves those notes into the version, sets the version everywhere, and
   commits and tags it.
3. `git push --follow-tags`. GitHub Actions builds the installer and publishes the release with
   the notes; Shelf offers the update to everyone on an older version.

Updates are signed. The private key lives outside the repo (`~/.tauri/shelf-updater.key`) and in
the `TAURI_SIGNING_PRIVATE_KEY` secret of this repository; the public key is in
`src-tauri/tauri.conf.json`. Without that exact key, no update can be released.
