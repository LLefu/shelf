use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: i64,
    pub title: String,
    pub sort_title: String,
    pub favorite: bool,
    /// Absolute path of the cover to show: the custom cover if set, else store art.
    pub cover_path: Option<String>,
    pub has_custom_cover: bool,
    /// A small square icon (Steam games), for lists where the cover is too tall.
    pub icon_url: Option<String>,
    /// A small square icon from SteamGridDB (absolute path), for games without a Steam icon.
    pub icon_path: Option<String>,
    pub default_source_id: Option<i64>,
    pub added_at: i64,
    pub installed: bool,
    pub playtime_minutes: i64,
    pub last_played: Option<i64>,
    /// Achievement progress (from the Steam copy), if the game has achievements.
    pub achievements: Option<Achievements>,
    /// Only available through Steam Families (not owned on any store).
    pub family_shared: bool,
    pub sources: Vec<Source>,
    pub collection_ids: Vec<i64>,
    /// From the store details (empty until they're looked up), for the genre / company filters.
    pub genres: Vec<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: i64,
    pub store: String,
    pub store_game_id: String,
    pub installed: bool,
    pub install_path: Option<String>,
    pub exe_path: Option<String>,
    pub launch_args: Option<String>,
    pub playtime_minutes: i64,
    pub last_played: Option<i64>,
    pub achievements: Option<Achievements>,
    /// Steam: "owned" or "family" (borrowed through Steam Families).
    pub ownership: Option<String>,
    /// A hidden test build of this game (experimental, playtest…): only its playtime counts.
    pub variant: bool,
    /// The store's own name for this copy (e.g. "Satisfactory Experimental").
    pub store_title: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub sort_order: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualGameInput {
    pub title: String,
    pub exe_path: String,
    pub launch_args: Option<String>,
    /// "Start in" folder; defaults to the executable's folder.
    pub working_dir: Option<String>,
}

/// Partial update of a game; only fields that are present are changed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamePatch {
    pub title: Option<String>,
    pub favorite: Option<bool>,
    pub default_source_id: Option<i64>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub added: usize,
    pub updated: usize,
    /// Per-store problems; the rest of the sync still went through.
    pub errors: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamSettings {
    /// Signed in to Steam inside Shelf (needed for the family library).
    pub signed_in: bool,
    /// Whether a local Steam install was found.
    pub steam_installed: bool,
}

/// Stores whose own playtime figure we trust over Shelf's tracked sessions.
pub fn store_reports_playtime(store: &str) -> bool {
    matches!(store, "steam" | "epic")
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Achievements {
    pub unlocked: i64,
    pub total: i64,
}
