use crate::error::Result;
use crate::models::*;
use crate::stores::{sgdb, steam};
use crate::{launcher, library, secrets, AppState};
use std::collections::HashMap;
use tauri::{AppHandle, Emitter, Manager, State};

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

fn steam_settings(_state: &AppState) -> Result<SteamSettings> {
    Ok(SteamSettings {
        steam_installed: steam::steam_root().is_some(),
        signed_in: crate::stores::steam_web::is_signed_in()?,
    })
}


// ---------- SteamGridDB ----------

fn sgdb_key() -> Result<String> {
    secrets::sgdb_key().map(str::to_string).ok_or_else(|| "This build of Shelf has no SteamGridDB key".into())
}

/// Whether this build can use SteamGridDB (it has a key built in).
#[tauri::command]
pub fn get_sgdb_settings() -> bool {
    secrets::sgdb_key().is_some()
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
pub fn install_game(app: AppHandle, game_id: i64, source_id: Option<i64>) -> Result<()> {
    launcher::install(&app, game_id, source_id)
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

/// Store info for a game's detail page (looked up the first time, then saved).
#[tauri::command]
pub async fn game_details(app: AppHandle, game_id: i64) -> Result<crate::details::GameDetails> {
    crate::details::get(&app, game_id).await
}

/// A game's DLC on Steam and which you own. None when it isn't on Steam (or Steam didn't answer).
#[tauri::command]
pub async fn game_dlc(app: AppHandle, game_id: i64) -> Result<Option<Vec<crate::dlc::Dlc>>> {
    crate::dlc::for_game(&app, game_id).await
}

/// Opens a Steam store page (e.g. a DLC's) in the Steam app.
#[tauri::command]
pub fn open_steam_store_page(app: AppHandle, appid: u32) -> Result<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(format!("steam://store/{appid}"), None::<&str>)
        .map_err(|_| "Couldn't open Steam. Is it installed?".into())
}

/// Sessions of every game since `since` (unix seconds), for the home page.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityData {
    pub sessions: Vec<crate::details::PlayedSession>,
    /// When Shelf tracked its very first session (unix seconds), if any.
    pub tracking_since: Option<i64>,
}

#[tauri::command]
pub fn activity(state: State<'_, AppState>, since: i64) -> Result<ActivityData> {
    let (sessions, tracking_since) = crate::details::sessions_since(&state.conn(), since)?;
    Ok(ActivityData { sessions, tracking_since })
}

/// The sessions Shelf tracked for a game: totals and the most recent ones.
#[tauri::command]
pub fn game_sessions(state: State<'_, AppState>, game_id: i64) -> Result<crate::details::Sessions> {
    crate::details::sessions(&state.conn(), game_id, 10)
}

/// Your Steam friends who own the game or wishlisted it. None when it isn't on Steam or you're not signed in.
#[tauri::command]
pub async fn game_friends(app: AppHandle, game_id: i64) -> Result<Option<crate::friends::GameFriends>> {
    crate::friends::for_game(&app, game_id).await
}

/// Your Steam friends who are online right now. None when you're not signed in to Steam.
#[tauri::command]
pub async fn online_friends(app: AppHandle) -> Result<Option<Vec<crate::friends::OnlineFriend>>> {
    crate::friends::online(&app).await
}

/// Opens a Steam user's profile in the Steam app.
#[tauri::command]
pub fn open_steam_profile(app: AppHandle, steam_id: String) -> Result<()> {
    launcher::open_steam_profile(&app, &steam_id)
}

/// Opens a store copy in its store's app (the game's page where possible).
#[tauri::command]
pub fn open_in_store(app: AppHandle, source_id: i64) -> Result<()> {
    launcher::open_in_store(&app, source_id)
}

/// Opens your Steam achievements for a game in the Steam app.
#[tauri::command]
pub fn open_achievements(app: AppHandle, game_id: i64) -> Result<()> {
    launcher::open_achievements(&app, game_id)
}

/// The tray menu measured itself: show it at the tray icon.
#[tauri::command]
pub fn tray_menu_show(app: AppHandle, height: f64) -> Result<()> {
    crate::tray::show_menu(&app, height).map_err(|e| crate::error::Error(e.to_string()))
}

/// Something in the tray menu was picked: hide it, and open Shelf on a page (home, library,
/// settings) or just bring it up (show). "hide" only hides the menu.
#[tauri::command]
pub fn tray_action(app: AppHandle, action: String) {
    crate::tray::hide_menu(&app);
    match action.as_str() {
        "home" | "library" | "settings" => {
            crate::tray::show_main(&app);
            let _ = app.emit_to("main", "navigate", action);
        }
        "show" => crate::tray::show_main(&app),
        _ => {}
    }
}

#[tauri::command]
pub fn open_game_location(app: AppHandle, game_id: i64) -> Result<()> {
    launcher::open_location(&app, game_id)
}

#[tauri::command]
pub fn launch_game(app: AppHandle, game_id: i64, source_id: Option<i64>) -> Result<()> {
    launcher::launch(&app, game_id, source_id)
}

/// A game that is running right now, and when this session started (unix seconds).
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningGame {
    pub game_id: i64,
    pub started_at: i64,
}

#[tauri::command]
pub fn running_games(state: State<AppState>) -> Vec<RunningGame> {
    state.running().iter().map(|(&game_id, &started_at)| RunningGame { game_id, started_at }).collect()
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

/// Polled by the sign-in dialog. When done, the tokens are stored and that account is the one Shelf syncs.
#[tauri::command]
pub async fn steam_login_poll(app: AppHandle, client_id: String, request_id: String) -> Result<PollResult> {
    let state = app.state::<AppState>();
    let result = steam_web::poll(&state.http, &client_id, &request_id).await?;
    if matches!(result, PollResult::Done { .. }) {
        state.sign_in_problems().remove("steam");
        let _ = app.emit("accounts-changed", ());
    }
    Ok(result)
}

#[tauri::command]
pub fn steam_sign_out(state: State<AppState>) -> Result<SteamSettings> {
    steam_web::sign_out()?;
    steam_settings(&state)
}

// ---------- Store accounts (Epic, GOG, EA, Ubisoft, Battle.net) ----------

use crate::stores::{battlenet, ea, epic, gog, ubisoft};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreAccounts {
    pub epic: Option<String>,
    pub gog: Option<String>,
    pub ea: Option<String>,
    pub ubisoft: Option<String>,
    pub battlenet: Option<String>,
}

/// Signed-in store accounts (display name, or "Signed in" when the store didn't give one).
#[tauri::command]
pub fn get_store_accounts(state: State<AppState>) -> Result<StoreAccounts> {
    let conn = state.conn();
    let name = |signed_in: bool, setting: &str| -> Result<Option<String>> {
        Ok(signed_in.then(|| library::get_setting(&conn, setting).ok().flatten().unwrap_or_else(|| "Signed in".into())))
    };
    Ok(StoreAccounts {
        epic: name(epic::is_signed_in()?, epic::ACCOUNT_SETTING)?,
        gog: name(gog::is_signed_in()?, gog::USER_SETTING)?,
        ea: name(ea::is_signed_in()?, ea::ACCOUNT_SETTING)?,
        ubisoft: name(ubisoft::is_signed_in()?, ubisoft::ACCOUNT_SETTING)?,
        battlenet: name(battlenet::is_signed_in()?, battlenet::ACCOUNT_SETTING)?,
    })
}

/// Opens the store's own login page in a Shelf window and waits for the sign-in to finish.
#[tauri::command]
pub async fn store_sign_in(app: AppHandle, store: String) -> Result<StoreAccounts> {
    let state = app.state::<AppState>();
    match store.as_str() {
        "epic" => {
            let (account, name) = epic::sign_in(&app, &state.http).await?;
            library::set_setting(&state.conn(), epic::ACCOUNT_SETTING, &name.unwrap_or(account))?;
        }
        "gog" => {
            gog::sign_in(&app, &state.http).await?;
            library::set_setting(&state.conn(), gog::USER_SETTING, "Signed in")?;
        }
        "ea" => {
            let name = ea::sign_in(&app).await?;
            library::set_setting(&state.conn(), ea::ACCOUNT_SETTING, name.as_deref().unwrap_or("Signed in"))?;
        }
        "ubisoft" => {
            let name = ubisoft::sign_in(&app, &state.http).await?;
            library::set_setting(&state.conn(), ubisoft::ACCOUNT_SETTING, name.as_deref().unwrap_or("Signed in"))?;
        }
        "battlenet" => {
            battlenet::sign_in(&app).await?;
            library::set_setting(&state.conn(), battlenet::ACCOUNT_SETTING, "Signed in")?;
        }
        _ => return Err("Unknown store".into()),
    }
    state.sign_in_problems().remove(store.as_str());
    // Sync in the background and announce it, so a reloaded or closed page can't lose the result.
    let _ = app.emit("accounts-changed", ());
    crate::sync::spawn_sync(app.clone());
    get_store_accounts(state)
}

/// Signs out; that store's games leave the library on the next sync (installed games stay).
#[tauri::command]
pub fn store_sign_out(state: State<AppState>, store: String) -> Result<StoreAccounts> {
    match store.as_str() {
        "epic" => epic::sign_out()?,
        "gog" => gog::sign_out()?,
        "ea" => ea::sign_out()?,
        "ubisoft" => ubisoft::sign_out()?,
        "battlenet" => battlenet::sign_out()?,
        _ => return Err("Unknown store".into()),
    }
    get_store_accounts(state)
}

/// Closes a running game (`force`: end its processes outright).
#[tauri::command]
pub fn quit_game(app: AppHandle, game_id: i64, force: bool) -> Result<()> {
    launcher::quit(&app, game_id, force)
}

/// One store's sign-in state, for the library banner.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreStatus {
    pub store: String,
    pub signed_in: bool,
    /// The last sync couldn't use the sign-in (expired or refused): it needs to be redone.
    pub sign_in_problem: bool,
    /// When the store's game list was last fetched (unix seconds); only kept for Battle.net,
    /// whose sign-in expires after about a day.
    pub list_updated_at: Option<i64>,
}

/// Sign-in state of every store Shelf can sign in to.
#[tauri::command]
pub fn get_store_status(state: State<AppState>) -> Result<Vec<StoreStatus>> {
    let problems = state.sign_in_problems().clone();
    let battlenet_list = library::get_setting(&state.conn(), crate::sync::LIST_UPDATED_BATTLENET)?.and_then(|v| v.parse().ok());
    let stores: [(&str, bool); 6] = [
        ("steam", steam_web::is_signed_in()?),
        ("epic", epic::is_signed_in()?),
        ("gog", gog::is_signed_in()?),
        ("ea", ea::is_signed_in()?),
        ("ubisoft", ubisoft::is_signed_in()?),
        ("battlenet", battlenet::is_signed_in()?),
    ];
    Ok(stores
        .into_iter()
        .map(|(store, signed_in)| StoreStatus {
            store: store.into(),
            signed_in,
            sign_in_problem: signed_in && problems.contains_key(store),
            list_updated_at: if store == "battlenet" { battlenet_list } else { None },
        })
        .collect())
}
