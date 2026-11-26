pub mod battlenet;
pub mod ea;
pub mod epic;
pub mod gog;
pub mod login_window;
pub mod sgdb;
pub mod steam;
pub mod steam_web;
pub mod ubisoft;
pub mod web_session;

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
    /// For a test build: the normalized title of the main game it belongs to.
    pub variant_of: Option<String>,
}

/// One program from Windows' "Apps & features" list (the registry uninstall entries).
#[derive(Debug, Clone)]
pub struct UninstallEntry {
    /// The entry's registry key name.
    pub key: String,
    pub display_name: String,
    /// Existing folder, if the entry names one.
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
}

/// All uninstall entries (machine-wide 64/32-bit and per-user) that have a display name.
pub fn uninstall_entries() -> Vec<UninstallEntry> {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        use winreg::RegKey;
        let roots = [
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        ];
        let mut out = Vec::new();
        for (hive, path) in roots {
            let Ok(list) = RegKey::predef(hive).open_subkey(path) else { continue };
            for k in list.enum_keys().flatten() {
                let Ok(key) = list.open_subkey(&k) else { continue };
                let get = |n: &str| key.get_value::<String, _>(n).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                let Some(display_name) = get("DisplayName") else { continue };
                let install_location = get("InstallLocation")
                    .map(|p| p.trim_matches('"').trim_end_matches(['\\', '/']).to_string())
                    .filter(|p| std::path::Path::new(p).is_dir());
                out.push(UninstallEntry { key: k, display_name, install_location, uninstall_string: get("UninstallString") });
            }
        }
        out
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// What a store item is, for the library.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Game,
    /// A test/experimental build of another game: no card of its own, but its playtime counts
    /// toward that game. Holds the main game's normalized title.
    Variant(String),
    /// Not something to show (software, DLC, demos, servers, soundtracks…).
    Drop,
}

/// Words that mark a test build of a game ("Satisfactory Experimental", "Rust - Staging Branch").
const VARIANT_MARKERS: &[&str] = &["experimental", "playtest", "staging", "unstable", "ptr"];
/// Words that may follow a marker ("… Public Test Server", "… Staging Branch").
const VARIANT_TAIL: &[&str] = &["experimental", "playtest", "staging", "unstable", "ptr", "public", "test", "testing", "beta", "branch", "build", "server", "client", "version"];

/// Last words that mark an edition label ("… Definitive Edition", "… 20 Year Celebration").
const EDITION_ENDINGS: &[&str] = &["edition", "celebration", "goty"];
/// Words an edition label may consist of (besides numbers). Deliberately leaves out words that
/// usually name a different product ("VR Edition", "Legendary Edition" remasters).
const EDITION_WORDS: &[&str] = &[
    "edition", "celebration", "goty", "game", "of", "the", "year", "definitive", "complete", "deluxe", "digital",
    "ultimate", "gold", "standard", "premium", "special", "anniversary", "collector", "collectors", "s", "enhanced",
];

/// A normalized title without a trailing edition label: "shadow of the tomb raider definitive
/// edition" -> "shadow of the tomb raider". Titles without one come back unchanged.
pub fn edition_base(normalized: &str) -> String {
    let words: Vec<&str> = normalized.split(' ').filter(|w| !w.is_empty()).collect();
    if !words.last().is_some_and(|w| EDITION_ENDINGS.contains(w)) {
        return words.join(" ");
    }
    let mut keep = words.len() - 1;
    while keep > 1 {
        let w = words[keep - 1];
        if EDITION_WORDS.contains(&w) || w.chars().all(|c| c.is_ascii_digit()) {
            keep -= 1;
        } else {
            break;
        }
    }
    // A bare "… Edition" ("VR Edition") names a product, not an edition label.
    if keep == words.len() - 1 && words[keep] == "edition" {
        return words.join(" ");
    }
    words[..keep].join(" ")
}

/// Classifies an item by its name alone. Generic rules, nothing game-specific.
pub fn classify_title(title: &str) -> Kind {
    let n = steam::normalize_title(title);
    let words: Vec<&str> = n.split(' ').filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    if has("demo") || has("sdk") || has("soundtrack") || n.contains("dedicated server") {
        return Kind::Drop;
    }
    // A test build: a marker word, followed only by more marker/tail words, after a non-empty base.
    // "test"/"beta" only count at the very end ("Bigscreen Beta"), or as "public test …" / "test server".
    let starts_variant = |i: usize| {
        let w = words[i];
        VARIANT_MARKERS.contains(&w)
            || (w == "public" && matches!(words.get(i + 1), Some(&"test") | Some(&"testing")))
            || (w == "test" && (i + 1 == words.len() || words.get(i + 1) == Some(&"server")))
            || (w == "beta" && i + 1 == words.len())
    };
    for i in 1..words.len() {
        if starts_variant(i) && words[i..].iter().all(|w| VARIANT_TAIL.contains(w)) {
            return Kind::Variant(words[..i].join(" "));
        }
    }
    Kind::Game
}

#[cfg(test)]
mod tests {
    use super::{classify_title, Kind};

    fn variant(s: &str) -> Kind {
        Kind::Variant(s.into())
    }

    #[test]
    fn classifies_titles() {
        assert_eq!(classify_title("Satisfactory Experimental"), variant("satisfactory"));
        assert_eq!(classify_title("Rust - Staging Branch"), variant("rust"));
        assert_eq!(classify_title("Starbound - Unstable"), variant("starbound"));
        assert_eq!(classify_title("Fallout 76 Public Test Server"), variant("fallout 76"));
        assert_eq!(classify_title("Hell Let Loose Vietnam: Playtest"), variant("hell let loose vietnam"));
        assert_eq!(classify_title("Bigscreen Beta"), variant("bigscreen"));
        assert_eq!(classify_title("Chivalry 2 - Public Testing"), variant("chivalry 2"));
        assert_eq!(classify_title("Waltz of the Wizard (Legacy demo)"), Kind::Drop);
        assert_eq!(classify_title("ARK Dedicated Server"), Kind::Drop);
        // Real games that merely contain such words stay games.
        assert_eq!(classify_title("Satisfactory"), Kind::Game);
        assert_eq!(classify_title("Unstable Unicorns"), Kind::Game);
        assert_eq!(classify_title("Beta Decay Adventures"), Kind::Game);
        assert_eq!(classify_title("The Experimental Lab of Doom"), Kind::Game);
        assert_eq!(classify_title("Test Drive Unlimited"), Kind::Game);
    }

    #[test]
    fn strips_edition_labels() {
        use super::{edition_base, steam::normalize_title as n};
        let base = |s: &str| edition_base(&n(s));
        assert_eq!(base("Shadow of the Tomb Raider: Definitive Edition"), "shadow of the tomb raider");
        assert_eq!(base("Tomb Raider GAME OF THE YEAR EDITION"), "tomb raider");
        assert_eq!(base("Rise of the Tomb Raider: 20 Year Celebration"), "rise of the tomb raider");
        assert_eq!(base("The Witcher 3: Wild Hunt - Game of the Year Edition"), "the witcher 3 wild hunt");
        // Different products, and titles without a label, stay as they are.
        assert_eq!(base("Hellblade: Senua's Sacrifice VR Edition"), "hellblade senua s sacrifice vr edition");
        assert_eq!(base("Mass Effect Legendary Edition"), "mass effect legendary edition");
        assert_eq!(base("Dying Light 2: Reloaded Edition"), "dying light 2 reloaded edition");
        assert_eq!(base("Edition"), "edition");
        assert_eq!(base("Elden Ring"), "elden ring");
    }
}
