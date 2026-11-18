use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: i64,
    pub title: String,
    pub sort_title: String,
    pub favorite: bool,
    pub hidden: bool,
    /// Absolute path of the cached cover image, if any.
    pub cover_path: Option<String>,
    pub default_source_id: Option<i64>,
    pub added_at: i64,
    pub installed: bool,
    pub playtime_minutes: i64,
    pub last_played: Option<i64>,
    pub sources: Vec<Source>,
    pub collection_ids: Vec<i64>,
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
    pub hidden: Option<bool>,
    pub default_source_id: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub checked: usize,
    pub changed: usize,
}

/// Stores whose own playtime figure we trust over Shelf's tracked sessions.
pub fn store_reports_playtime(store: &str) -> bool {
    matches!(store, "steam" | "gog")
}
