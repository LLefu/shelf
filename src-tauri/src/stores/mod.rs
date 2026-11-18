pub mod epic;
pub mod gog;
pub mod login_window;
pub mod sgdb;
pub mod steam;
pub mod steam_web;

/// How an installed store game is run directly (DRM-free stores like GOG) and where it lives.
#[derive(Debug, Clone)]
pub struct Install {
    /// Game folder; also the working directory when launching the exe.
    pub path: String,
    pub exe: Option<String>,
    pub args: Option<String>,
}

/// One game on a store (other than Steam, which has its own richer merge).
#[derive(Debug, Clone)]
pub struct StoreEntry {
    /// The store's id for the game.
    pub id: String,
    pub title: String,
    pub installed: Option<Install>,
    /// `None` when the store doesn't report playtime (Shelf tracks it instead).
    pub playtime_minutes: Option<i64>,
    pub last_played: Option<i64>,
    pub launch_uri: Option<String>,
    /// Portrait art from the store's catalog.
    pub art_url: Option<String>,
}
