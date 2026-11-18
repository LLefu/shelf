use crate::error::Result;
use crate::models::*;
use crate::stores::{sgdb, steam};
use crate::{launcher, library, secrets, AppState};
use std::collections::HashMap;
use tauri::{AppHandle, Manager, State};

#[tauri::command]
pub fn list_games(state: State<AppState>) -> Result<Vec<Game>> {
    library::list_games(&state.conn(), &state.covers_dir)
}

#[tauri::command]
pub async fn sync_library(app: AppHandle) -> Result<SyncReport> {
    crate::sync::sync_all(&app).await
}

#[tauri::command]
pub fn get_steam_settings(state: State<AppState>) -> Result<SteamSettings> {
    steam_settings(&state)
}

fn steam_settings(state: &AppState) -> Result<SteamSettings> {
    Ok(SteamSettings {
        has_api_key: secrets::get(secrets::STEAM_API_KEY)?.is_some(),
        steam_id: library::get_setting(&state.conn(), crate::sync::STEAM_ID_SETTING)?,
        steam_installed: steam::steam_root().is_some(),
        signed_in: crate::stores::steam_web::is_signed_in()?,
    })
}

/// Validates the key + profile against the real API before saving anything.
/// `api_key: None` (or blank) keeps the stored key.
#[tauri::command]
pub async fn save_steam_settings(app: AppHandle, api_key: Option<String>, steam_id: String) -> Result<SteamSettings> {
    let state = app.state::<AppState>();
    let new_key = api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    if let Some(k) = &new_key {
        if k.len() != 32 || !k.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("That doesn't look like a Steam Web API key (it should be 32 letters and digits)".into());
        }
    }
    let key = match new_key.clone() {
        Some(k) => k,
        None => secrets::get(secrets::STEAM_API_KEY)?.ok_or("Enter your Steam Web API key")?,
    };
    let id = steam::resolve_steam_id(&state.http, &key, &steam_id).await?;
    steam::owned_games(&state.http, steam::SteamAuth::Key(&key), &id).await?;

    if let Some(k) = new_key {
        secrets::set(secrets::STEAM_API_KEY, &k)?;
    }
    library::set_setting(&state.conn(), crate::sync::STEAM_ID_SETTING, &id)?;
    steam_settings(&state)
}

/// Forgets the API key and account. Games already in the library stay.
#[tauri::command]
pub fn disconnect_steam(state: State<AppState>) -> Result<SteamSettings> {
    secrets::delete(secrets::STEAM_API_KEY)?;
    library::delete_setting(&state.conn(), crate::sync::STEAM_ID_SETTING)?;
    steam_settings(&state)
}

// ---------- SteamGridDB ----------

fn sgdb_key() -> Result<String> {
    secrets::get(secrets::SGDB_API_KEY)?.ok_or_else(|| "Add a SteamGridDB API key in Settings first".into())
}

#[tauri::command]
pub fn get_sgdb_settings() -> Result<bool> {
    Ok(secrets::get(secrets::SGDB_API_KEY)?.is_some())
}

/// Validates and stores the key, then retries art for every game that has none.
#[tauri::command]
pub async fn save_sgdb_key(app: AppHandle, api_key: String) -> Result<bool> {
    let key = api_key.trim().to_string();
    if key.len() != 32 || !key.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("That doesn't look like a SteamGridDB API key (it should be 32 letters and digits)".into());
    }
    let state = app.state::<AppState>();
    sgdb::validate_key(&state.http, &key).await?;
    secrets::set(secrets::SGDB_API_KEY, &key)?;
    state.conn().execute("UPDATE game SET art_checked_at = NULL WHERE art_file IS NULL", [])?;
    crate::sync::spawn_art_fetch(app.clone());
    Ok(true)
}

#[tauri::command]
pub fn disconnect_sgdb() -> Result<bool> {
    secrets::delete(secrets::SGDB_API_KEY)?;
    Ok(false)
}

/// The SteamGridDB entry for a library game (via its Steam app id, else exact title match).
#[tauri::command]
pub async fn sgdb_find_game(app: AppHandle, game_id: i64) -> Result<Option<sgdb::SgdbGame>> {
    let key = sgdb_key()?;
    let state = app.state::<AppState>();
    let (title, appid): (String, Option<String>) = state.conn().query_row(
        "SELECT g.title, (SELECT store_game_id FROM game_source WHERE game_id = g.id AND store = 'steam' LIMIT 1)
         FROM game g WHERE g.id = ?1",
        [game_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    sgdb::find_game(&state.http, &key, appid.as_deref(), &title).await
}

#[tauri::command]
pub async fn sgdb_search(app: AppHandle, query: String) -> Result<Vec<sgdb::SgdbGame>> {
    let key = sgdb_key()?;
    sgdb::search(&app.state::<AppState>().http, &key, &query).await
}

#[tauri::command]
pub async fn sgdb_grids(app: AppHandle, sgdb_game_id: u64) -> Result<Vec<sgdb::Grid>> {
    let key = sgdb_key()?;
    sgdb::portrait_grids(&app.state::<AppState>().http, &key, sgdb_game_id).await
}

/// Downloads a SteamGridDB image and makes it the game's custom cover.
#[tauri::command]
pub async fn set_cover_from_url(app: AppHandle, game_id: i64, url: String) -> Result<()> {
    if !url.starts_with(sgdb::CDN_PREFIX) {
        return Err("Covers can only be downloaded from SteamGridDB".into());
    }
    let state = app.state::<AppState>();
    let resp = state.http.get(&url).send().await.map_err(|e| crate::error::Error(format!("Download failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(format!("Download failed: HTTP {}", resp.status().as_u16()).into());
    }
    let bytes = resp.bytes().await.map_err(|e| crate::error::Error(format!("Download failed: {e}")))?;
    // Stage the file, then reuse the normal custom-cover path (which copies it under a fresh name).
    let tmp = state.covers_dir.join(format!("download-{game_id}.{}", crate::sync::image_ext(&url)));
    std::fs::write(&tmp, &bytes)?;
    let result = library::set_cover(&state.conn(), &state.covers_dir, game_id, Some(&tmp.to_string_lossy()));
    let _ = std::fs::remove_file(&tmp);
    result
}

#[tauri::command]
pub fn install_game(app: AppHandle, game_id: i64) -> Result<()> {
    launcher::install(&app, game_id)
}

#[tauri::command]
pub fn add_manual_game(
    app: AppHandle,
    state: State<AppState>,
    input: ManualGameInput,
    cover_path: Option<String>,
) -> Result<i64> {
    let id = {
        let mut conn = state.conn();
        let id = library::add_manual_game(&mut conn, &input)?;
        if let Some(cover) = cover_path {
            library::set_cover(&conn, &state.covers_dir, id, Some(&cover))?;
        }
        id
    };
    // Look up poster art in the background (shows up via `library-updated`).
    crate::sync::spawn_art_fetch(app);
    Ok(id)
}

#[tauri::command]
pub fn update_manual_source(state: State<AppState>, source_id: i64, input: ManualGameInput) -> Result<()> {
    library::update_manual_source(&state.conn(), source_id, &input)
}

#[tauri::command]
pub fn update_game(app: AppHandle, state: State<AppState>, id: i64, patch: GamePatch) -> Result<()> {
    if library::update_game(&state.conn(), &state.covers_dir, id, &patch)? {
        crate::sync::spawn_art_fetch(app);
    }
    Ok(())
}

#[tauri::command]
pub fn remove_game(state: State<AppState>, id: i64) -> Result<()> {
    library::remove_game(&state.conn(), &state.covers_dir, id)
}

#[tauri::command]
pub fn set_cover(state: State<AppState>, id: i64, image_path: Option<String>) -> Result<()> {
    library::set_cover(&state.conn(), &state.covers_dir, id, image_path.as_deref())
}

/// Lets the webview show a user-picked image (e.g. a cover preview before it's saved).
#[tauri::command]
pub fn allow_image_preview(app: AppHandle, path: String) -> Result<()> {
    let is_image = std::path::Path::new(&path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg", "webp", "gif", "avif"].contains(&e.to_lowercase().as_str()));
    if !is_image {
        return Err("Unsupported image type".into());
    }
    app.asset_protocol_scope().allow_file(&path)?;
    Ok(())
}

#[tauri::command]
pub fn resolve_shortcut(path: String) -> Result<crate::shortcut::Shortcut> {
    crate::shortcut::resolve(&path)
}

#[tauri::command]
pub fn launch_game(app: AppHandle, game_id: i64, source_id: Option<i64>) -> Result<()> {
    launcher::launch(&app, game_id, source_id)
}

#[tauri::command]
pub fn running_games(state: State<AppState>) -> Vec<i64> {
    state.running().keys().copied().collect()
}

#[tauri::command]
pub fn list_collections(state: State<AppState>) -> Result<Vec<Collection>> {
    library::list_collections(&state.conn())
}

#[tauri::command]
pub fn create_collection(state: State<AppState>, name: String) -> Result<Collection> {
    library::create_collection(&state.conn(), &name)
}

#[tauri::command]
pub fn rename_collection(state: State<AppState>, id: i64, name: String) -> Result<()> {
    library::rename_collection(&state.conn(), id, &name)
}

#[tauri::command]
pub fn delete_collection(state: State<AppState>, id: i64) -> Result<()> {
    library::delete_collection(&state.conn(), id)
}

#[tauri::command]
pub fn set_game_collection(state: State<AppState>, game_id: i64, collection_id: i64, member: bool) -> Result<()> {
    library::set_game_collection(&state.conn(), game_id, collection_id, member)
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Result<HashMap<String, String>> {
    library::get_settings(&state.conn())
}

#[tauri::command]
pub fn set_setting(state: State<AppState>, key: String, value: String) -> Result<()> {
    library::set_setting(&state.conn(), &key, &value)
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

// ---------- Steam sign-in (in-app, via Steam's authentication API) ----------

use crate::stores::steam_web::{self, Guard, LoginSession, PollResult};

#[tauri::command]
pub async fn steam_login_qr(app: AppHandle) -> Result<LoginSession> {
    steam_web::begin_qr(&app.state::<AppState>().http).await
}

/// The password is encrypted with Steam's key and sent to Steam only; it's never stored.
#[tauri::command]
pub async fn steam_login_password(app: AppHandle, account: String, password: String) -> Result<LoginSession> {
    steam_web::begin_password(&app.state::<AppState>().http, &account, &password).await
}

#[tauri::command]
pub async fn steam_login_code(app: AppHandle, client_id: String, steam_id: String, code: String, guard: String) -> Result<()> {
    let guard = match guard.as_str() {
        "email_code" => Guard::EmailCode,
        "device_code" => Guard::DeviceCode,
        _ => return Err("This sign-in doesn't use a code".into()),
    };
    steam_web::submit_code(&app.state::<AppState>().http, &client_id, &steam_id, &code, guard).await
}

/// Polled by the sign-in dialog. When done, the tokens are stored and the account becomes the
/// Steam account Shelf syncs (if none was set up yet).
#[tauri::command]
pub async fn steam_login_poll(app: AppHandle, client_id: String, request_id: String) -> Result<PollResult> {
    let state = app.state::<AppState>();
    let result = steam_web::poll(&state.http, &client_id, &request_id).await?;
    if let PollResult::Done { steam_id, .. } = &result {
        let conn = state.conn();
        if library::get_setting(&conn, crate::sync::STEAM_ID_SETTING)?.is_none() {
            library::set_setting(&conn, crate::sync::STEAM_ID_SETTING, steam_id)?;
        }
    }
    Ok(result)
}

#[tauri::command]
pub fn steam_sign_out(state: State<AppState>) -> Result<SteamSettings> {
    steam_web::sign_out()?;
    steam_settings(&state)
}
