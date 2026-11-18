//! Cookie sessions for stores whose web APIs only accept a logged-in browser session (EA,
//! Battle.net). The login window's cookies are kept in Windows Credential Manager and replayed on
//! each sync; cookies the store renews along the way are saved again.

use crate::error::{Error, Result};
use crate::secrets;
use reqwest::cookie::{CookieStore, Jar};
use std::collections::BTreeMap;
use std::sync::Arc;
use tauri::Url;

/// These stores serve their account APIs to browsers; a browser user agent keeps them happy.
pub const BROWSER_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

/// url -> `Cookie` header value for that url.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Cookies(pub BTreeMap<String, String>);

impl Cookies {
    pub fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Cookies(pairs.into_iter().filter(|(_, h)| !h.is_empty()).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn load(secret: &str) -> Result<Option<Self>> {
        Ok(secrets::get(secret)?.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn save(&self, secret: &str) -> Result<()> {
        secrets::set(secret, &serde_json::to_string(self).map_err(|e| Error(e.to_string()))?)
    }

    /// A client that sends these cookies (and any the server sets meanwhile) and follows redirects.
    pub fn client(&self) -> Result<(reqwest::Client, Arc<Jar>)> {
        let jar = Arc::new(Jar::default());
        for (url, header) in &self.0 {
            let Ok(url) = url.parse::<Url>() else { continue };
            // Host-wide, so a cookie read for one path still goes to the host's other API paths.
            let Ok(root) = url.join("/") else { continue };
            for c in header.split("; ").filter(|c| c.contains('=')) {
                jar.add_cookie_str(&format!("{c}; Path=/"), &root);
            }
        }
        let client = reqwest::Client::builder()
            .cookie_provider(jar.clone())
            .user_agent(BROWSER_UA)
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| Error(e.to_string()))?;
        Ok((client, jar))
    }

    /// Takes over cookies the server renewed during requests made with [`Cookies::client`].
    pub fn update_from(&mut self, jar: &Jar) {
        for (url, header) in self.0.iter_mut() {
            let Ok(u) = url.parse::<Url>() else { continue };
            if let Some(v) = jar.cookies(&u).and_then(|v| v.to_str().ok().map(str::to_string)) {
                if !v.is_empty() {
                    *header = v;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replays_and_renews_cookies() {
        let mut c = Cookies::from_pairs(vec![
            ("https://accounts.example.com/connect/auth".into(), "sid=1; remid=2".into()),
            ("https://empty.example.com/".into(), String::new()),
        ]);
        assert_eq!(c.0.len(), 1, "empty cookie sets are dropped");
        let (_, jar) = c.client().unwrap();
        // The server renews one cookie.
        jar.add_cookie_str("sid=9; Path=/", &"https://accounts.example.com/".parse().unwrap());
        c.update_from(&jar);
        let h = &c.0["https://accounts.example.com/connect/auth"];
        assert!(h.contains("sid=9") && h.contains("remid=2") && !h.contains("sid=1"), "{h}");
    }
}
