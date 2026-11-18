use crate::error::Result;
use crate::models::*;
use crate::{launcher, library, AppState};
use std::collections::HashMap;
use tauri::{AppHandle, Manager, State};

#[tauri::command]
pub fn list_games(state: State<AppState>) -> Result<Vec<Game>> {
    library::list_games(&state.conn(), &state.covers_dir)
}

#[tauri::command]
pub fn sync_library(state: State<AppState>) -> Result<SyncReport> {
    library::sync(&state.conn())
}

#[tauri::command]
pub fn add_manual_game(state: State<AppState>, input: ManualGameInput, cover_path: Option<String>) -> Result<i64> {
    let mut conn = state.conn();
    let id = library::add_manual_game(&mut conn, &input)?;
    if let Some(cover) = cover_path {
        library::set_cover(&conn, &state.covers_dir, id, Some(&cover))?;
    }
    Ok(id)
}

#[tauri::command]
pub fn update_manual_source(state: State<AppState>, source_id: i64, input: ManualGameInput) -> Result<()> {
    library::update_manual_source(&state.conn(), source_id, &input)
}

#[tauri::command]
pub fn update_game(state: State<AppState>, id: i64, patch: GamePatch) -> Result<()> {
    library::update_game(&state.conn(), id, &patch)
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
