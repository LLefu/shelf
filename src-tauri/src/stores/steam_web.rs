//! Steam features that need a signed-in session instead of a Web API key: owned games, the family
//! library, playtime for borrowed games, achievements.
//!
//! Shelf signs in the way the Steam website does, as a web browser: Steam's login service (QR code
//! with the Steam mobile app, or username + password encrypted with Steam's RSA key and sent only
//! to Steam, plus Steam Guard), all inside Shelf's UI. Then, like the website, it "finalizes" the
//! login, which gives the website session cookies, and renews those the way the website does when
//! its session runs out. Nothing pretends to be another Steam app. The long-lived refresh token and
//! the session cookies are kept in Windows Credential Manager.

use crate::error::{Error, Result};
use crate::secrets;
use crate::stores::web_session::{Cookies, BROWSER_UA};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

const API: &str = "https://api.steampowered.com";
const AUTH: &str = "https://api.steampowered.com/IAuthenticationService";
/// EAuthTokenPlatformType::WebBrowser, like the Steam website's own login.
const PLATFORM_WEB: &str = "2";
const WEBSITE_ID: &str = "Community";
/// What Steam shows for this sign-in in your device list.
const DEVICE_NAME: &str = "Shelf";
/// Where the website's login runs from.
const COMMUNITY: &str = "https://steamcommunity.com";
const LOGIN: &str = "https://login.steampowered.com/";
const STORE: &str = "https://store.steampowered.com/";
const EXPIRED: &str = "Your Steam sign-in expired. Sign in to Steam again in Settings.";

// ---------- tokens ----------

fn jwt_claims(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn is_fresh(token: &str) -> bool {
    jwt_claims(token).and_then(|c| c.get("exp")?.as_i64()).is_some_and(|exp| exp > crate::db::now() + 60)
}

/// The SteamID64 a token belongs to.
pub fn token_steam_id(token: &str) -> Option<String> {
    jwt_claims(token)?.get("sub")?.as_str().map(str::to_string)
}

fn has_audience(token: &str, aud: &str) -> bool {
    jwt_claims(token)
        .and_then(|c| c.get("aud").and_then(Value::as_array).map(|a| a.iter().any(|v| v.as_str() == Some(aud))))
        .unwrap_or(false)
}

pub fn is_signed_in() -> Result<bool> {
    Ok(secrets::get(secrets::STEAM_REFRESH_TOKEN)?.is_some())
}

/// A valid access token, renewed the way the Steam website renews its session. `None` when not
/// signed in.
pub async fn access_token(_client: &reqwest::Client) -> Result<Option<String>> {
    if let Some(t) = secrets::get(secrets::STEAM_WEB_TOKEN)? {
        if is_fresh(&t) {
            return Ok(Some(t));
        }
    }
    let Some(refresh) = secrets::get(secrets::STEAM_REFRESH_TOKEN)? else { return Ok(None) };
    if !is_fresh(&refresh) {
        return Err(EXPIRED.into());
    }
    // Sign-ins made the earlier (mobile-app) way aren't website sessions.
    if has_audience(&refresh, "mobile") {
        return Err("Sign in to Steam again in Settings (Shelf now signs in the way the Steam website does).".into());
    }
    let token = renew(&refresh).await?;
    secrets::set(secrets::STEAM_WEB_TOKEN, &token)?;
    Ok(Some(token))
}

/// A fresh access token for the stored website session: first the website's own renewal
/// (`/jwt/refresh` with its long-lived cookie), else finalizing the login again with the refresh
/// token, as the website does right after signing in.
async fn renew(refresh: &str) -> Result<String> {
    let steam_id = token_steam_id(refresh).ok_or(EXPIRED)?;
    if let Some(mut cookies) = Cookies::load(secrets::STEAM_WEB_SESSION)? {
        if let Ok(token) = renew_with_cookie(&mut cookies).await {
            cookies.save(secrets::STEAM_WEB_SESSION)?;
            return Ok(token);
        }
    }
    finalize_login(refresh, &steam_id).await.map_err(|_| Error(EXPIRED.into()))
}

/// The website's renewal: login.steampowered.com/jwt/refresh with the long-lived steamRefresh
/// cookie, following its redirects back to the store, which sets a new session cookie.
async fn renew_with_cookie(cookies: &mut Cookies) -> Result<String> {
    let before = cookies.0.get(STORE).cloned().unwrap_or_default();
    let (client, jar) = cookies.client()?;
    client
        .get(format!("{LOGIN}jwt/refresh"))
        .query(&[("redir", STORE)])
        .header(reqwest::header::REFERER, STORE)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?;
    cookies.update_from(&jar);
    let after = cookies.0.get(STORE).cloned().unwrap_or_default();
    let token = session_token(&after).filter(|t| is_fresh(t) && after != before).ok_or(EXPIRED)?;
    Ok(token)
}

/// Finalizes a login like the website does after signing in: Steam answers with "transfers" that
/// set the session cookies on each Steam site. Stores the cookies (including the long-lived
/// steamRefresh cookie used for renewal) and returns the store session's access token.
async fn finalize_login(refresh: &str, steam_id: &str) -> Result<String> {
    let mut cookies = Cookies(
        [LOGIN, STORE, "https://steamcommunity.com/", "https://help.steampowered.com/"]
            .iter()
            .map(|u| (u.to_string(), String::new()))
            .collect(),
    );
    let (client, jar) = cookies.client()?;
    let session_id: String = (0..24).map(|_| format!("{:x}", rand::random::<u8>() % 16)).collect();
    let form = reqwest::multipart::Form::new()
        .text("nonce", refresh.to_string())
        .text("sessionid", session_id)
        .text("redir", format!("{COMMUNITY}/login/home/?goto="));
    let resp: Value = client
        .post(format!("{LOGIN}jwt/finalizelogin"))
        .header(reqwest::header::ORIGIN, COMMUNITY)
        .header(reqwest::header::REFERER, format!("{COMMUNITY}/"))
        .multipart(form)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?
        .json()
        .await
        .map_err(|_| Error("Steam didn't finish the sign-in. Try again.".into()))?;
    let transfers = resp.get("transfer_info").and_then(Value::as_array).ok_or("Steam didn't finish the sign-in. Try again.")?;
    for t in transfers {
        let Some(url) = t.get("url").and_then(Value::as_str) else { continue };
        let mut form = reqwest::multipart::Form::new().text("steamID", steam_id.to_string());
        for (k, v) in t.get("params").and_then(Value::as_object).into_iter().flatten() {
            let v = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
            form = form.text(k.clone(), v);
        }
        // A failing site (help, community…) doesn't matter as long as the store session is set.
        let _ = client.post(url).multipart(form).send().await;
    }
    cookies.update_from(&jar);
    let token = cookies.0.get(STORE).and_then(|h| session_token(h)).filter(|t| is_fresh(t)).ok_or("Steam didn't finish the sign-in. Try again.")?;
    cookies.0.retain(|_, h| !h.is_empty());
    cookies.save(secrets::STEAM_WEB_SESSION)?;
    Ok(token)
}

/// The access token inside a `steamLoginSecure` cookie ("<steamid>||<token>", URL-encoded).
fn session_token(cookie_header: &str) -> Option<String> {
    let value = cookie_header.split("; ").find_map(|c| c.strip_prefix("steamLoginSecure="))?;
    let decoded = value.replace("%7C", "|").replace("%7c", "|");
    decoded.split_once("||").map(|(_, t)| t.to_string()).filter(|t| !t.is_empty())
}

pub fn sign_out() -> Result<()> {
    secrets::delete(secrets::STEAM_WEB_TOKEN)?;
    secrets::delete(secrets::STEAM_WEB_SESSION)?;
    secrets::delete(secrets::STEAM_REFRESH_TOKEN)
}

// ---------- sign-in ----------

#[derive(Deserialize)]
struct Envelope<T> {
    response: T,
}

/// POSTs to an IAuthenticationService method from the website's login page. Steam reports
/// failures in the `x-eresult` header.
async fn post<T: serde::de::DeserializeOwned>(client: &reqwest::Client, method: &str, form: &[(&str, &str)]) -> Result<T> {
    let resp = client
        .post(format!("{AUTH}/{method}/v1/"))
        .header(reqwest::header::USER_AGENT, BROWSER_UA)
        .header(reqwest::header::ORIGIN, COMMUNITY)
        .header(reqwest::header::REFERER, format!("{COMMUNITY}/"))
        .form(form)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?;
    let eresult: i64 = resp.headers().get("x-eresult").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(1);
    if eresult != 1 {
        return Err(eresult_message(eresult).into());
    }
    if !resp.status().is_success() {
        return Err(format!("Steam returned HTTP {}", resp.status().as_u16()).into());
    }
    resp.json::<Envelope<T>>().await.map(|e| e.response).map_err(|e| Error(format!("Unexpected response from Steam: {e}")))
}

fn eresult_message(code: i64) -> String {
    match code {
        5 => "Wrong username or password.".into(),
        9 => "The sign-in request expired. Try again.".into(),
        27 | 29 => "This sign-in was cancelled or timed out. Try again.".into(),
        63 | 65 | 88 => "That Steam Guard code isn't right. Try again.".into(),
        84 | 87 => "Too many sign-in attempts. Wait a bit and try again.".into(),
        c => format!("Steam couldn't sign you in (error {c})."),
    }
}

/// How Steam wants the sign-in confirmed (EAuthSessionGuardType).
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Guard {
    None,
    EmailCode,
    DeviceCode,
    DeviceConfirmation,
    EmailConfirmation,
}

impl Guard {
    fn from_type(t: i64) -> Option<Self> {
        Some(match t {
            1 => Guard::None,
            2 => Guard::EmailCode,
            3 => Guard::DeviceCode,
            4 => Guard::DeviceConfirmation,
            5 => Guard::EmailConfirmation,
            _ => return None,
        })
    }
}

#[derive(Deserialize)]
struct Confirmation {
    confirmation_type: i64,
    #[serde(default)]
    associated_message: Option<String>,
}

#[derive(Deserialize)]
struct BeginResponse {
    client_id: Value,
    request_id: String,
    #[serde(default)]
    interval: Option<f64>,
    #[serde(default)]
    challenge_url: Option<String>,
    #[serde(default)]
    steamid: Option<Value>,
    #[serde(default)]
    allowed_confirmations: Vec<Confirmation>,
}

/// A sign-in in progress; the UI polls it until Steam confirms.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginSession {
    pub client_id: String,
    pub request_id: String,
    pub interval_ms: u64,
    /// QR sign-in: the URL to show as a QR code.
    pub challenge_url: Option<String>,
    /// Password sign-in: whose account it is and how to confirm it (best option first).
    pub steam_id: Option<String>,
    pub guards: Vec<Guard>,
    /// E.g. the email domain the code was sent to.
    pub guard_hint: Option<String>,
}

fn json_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

impl From<BeginResponse> for LoginSession {
    fn from(r: BeginResponse) -> Self {
        LoginSession {
            client_id: json_string(&r.client_id),
            request_id: r.request_id,
            interval_ms: (r.interval.unwrap_or(5.0).clamp(1.0, 10.0) * 1000.0) as u64,
            challenge_url: r.challenge_url,
            steam_id: r.steamid.as_ref().map(json_string),
            guard_hint: r.allowed_confirmations.iter().find_map(|c| c.associated_message.clone()).filter(|m| !m.is_empty()),
            guards: r.allowed_confirmations.iter().filter_map(|c| Guard::from_type(c.confirmation_type)).collect(),
        }
    }
}

pub async fn begin_qr(client: &reqwest::Client) -> Result<LoginSession> {
    let r: BeginResponse =
        post(client, "BeginAuthSessionViaQR", &[("device_friendly_name", DEVICE_NAME), ("platform_type", PLATFORM_WEB)]).await?;
    Ok(r.into())
}

#[derive(Deserialize)]
struct RsaKey {
    publickey_mod: String,
    publickey_exp: String,
    timestamp: Value,
}

pub async fn begin_password(client: &reqwest::Client, account: &str, password: &str) -> Result<LoginSession> {
    let account = account.trim();
    if account.is_empty() || password.is_empty() {
        return Err("Enter your Steam username and password".into());
    }
    let key: RsaKey = {
        let resp = client
            .get(format!("{AUTH}/GetPasswordRSAPublicKey/v1/"))
            .query(&[("account_name", account)])
            .send()
            .await
            .map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?;
        resp.json::<Envelope<RsaKey>>().await.map(|e| e.response).map_err(|_| Error("Wrong username or password.".into()))?
    };
    let encrypted = encrypt_password(&key.publickey_mod, &key.publickey_exp, password)?;
    let timestamp = json_string(&key.timestamp);
    let r: BeginResponse = post(
        client,
        "BeginAuthSessionViaCredentials",
        &[
            ("account_name", account),
            ("encrypted_password", &encrypted),
            ("encryption_timestamp", &timestamp),
            ("remember_login", "true"),
            ("persistence", "1"),
            ("website_id", WEBSITE_ID),
            ("device_friendly_name", DEVICE_NAME),
            ("platform_type", PLATFORM_WEB),
        ],
    )
    .await?;
    Ok(r.into())
}

/// RSA (PKCS#1 v1.5) encryption of the password with Steam's per-account public key, base64'd.
fn encrypt_password(modulus_hex: &str, exponent_hex: &str, password: &str) -> Result<String> {
    use rsa::{BigUint, Pkcs1v15Encrypt, RsaPublicKey};
    let n = BigUint::parse_bytes(modulus_hex.as_bytes(), 16).ok_or("Steam sent an invalid key")?;
    let e = BigUint::parse_bytes(exponent_hex.as_bytes(), 16).ok_or("Steam sent an invalid key")?;
    let key = RsaPublicKey::new(n, e).map_err(|_| Error("Steam sent an invalid key".into()))?;
    let encrypted = key
        .encrypt(&mut rand::thread_rng(), Pkcs1v15Encrypt, password.as_bytes())
        .map_err(|_| Error("Couldn't encrypt the password".into()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(encrypted))
}

pub async fn submit_code(client: &reqwest::Client, client_id: &str, steam_id: &str, code: &str, guard: Guard) -> Result<()> {
    let code_type = match guard {
        Guard::EmailCode => "2",
        Guard::DeviceCode => "3",
        _ => return Err("This sign-in doesn't use a code".into()),
    };
    let _: Value = post(
        client,
        "UpdateAuthSessionWithSteamGuardCode",
        &[("client_id", client_id), ("steamid", steam_id), ("code", code.trim()), ("code_type", code_type)],
    )
    .await?;
    Ok(())
}

#[derive(Deserialize)]
struct PollResponse {
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    new_challenge_url: Option<String>,
    #[serde(default)]
    account_name: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PollResult {
    /// Not confirmed yet. A QR code may have been replaced by a new one.
    Pending { challenge_url: Option<String> },
    /// Signed in; tokens are stored.
    Done { steam_id: String, account_name: Option<String> },
}

pub async fn poll(client: &reqwest::Client, client_id: &str, request_id: &str) -> Result<PollResult> {
    let r: PollResponse = post(client, "PollAuthSessionStatus", &[("client_id", client_id), ("request_id", request_id)]).await?;
    match r.refresh_token {
        Some(refresh) => {
            let steam_id = token_steam_id(&refresh).ok_or("Steam sent an invalid sign-in token")?;
            // Like the website right after logging in: finalize, which sets up the website
            // session (and the cookie it renews itself with later).
            let token = finalize_login(&refresh, &steam_id).await?;
            secrets::set(secrets::STEAM_REFRESH_TOKEN, &refresh)?;
            secrets::set(secrets::STEAM_WEB_TOKEN, &token)?;
            Ok(PollResult::Done { steam_id, account_name: r.account_name })
        }
        None => Ok(PollResult::Pending { challenge_url: r.new_challenge_url }),
    }
}

// ---------- family library ----------

#[derive(Deserialize)]
struct FamilyGroupForUser {
    family_groupid: Option<Value>,
    #[serde(default)]
    is_not_member_of_any_group: bool,
}

#[derive(Deserialize)]
struct SharedApps {
    #[serde(default)]
    apps: Vec<SharedApp>,
}

#[derive(Deserialize)]
struct SharedApp {
    appid: u32,
    #[serde(default)]
    owner_steamids: Vec<Value>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    exclude_reason: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct FamilyApp {
    pub appid: u32,
    pub name: String,
}

async fn get<T: serde::de::DeserializeOwned>(client: &reqwest::Client, path: &str, query: &[(&str, &str)]) -> Result<T> {
    let resp = client.get(format!("{API}{path}")).query(query).send().await.map_err(|e| Error(e.to_string()))?;
    match resp.status().as_u16() {
        200 => {}
        401 | 403 => return Err("Steam rejected the sign-in. Sign in to Steam again in Settings.".into()),
        code => return Err(format!("Steam API returned HTTP {code}").into()),
    }
    resp.json::<Envelope<T>>().await.map(|e| e.response).map_err(|e| Error(format!("Unexpected response from Steam: {e}")))
}

fn shared_with_me(apps: Vec<SharedApp>, steam_id: &str) -> Vec<FamilyApp> {
    apps.into_iter()
        .filter(|a| a.exclude_reason.unwrap_or(0) == 0)
        .filter(|a| !a.owner_steamids.iter().map(json_string).any(|o| o == steam_id))
        .map(|a| FamilyApp { name: a.name.unwrap_or_else(|| format!("Steam app {}", a.appid)), appid: a.appid })
        .collect()
}

/// Games shared with you through Steam Families that you don't own yourself.
/// `Ok(None)` when you're not in a family.
pub async fn family_only_apps(client: &reqwest::Client, token: &str, steam_id: &str) -> Result<Option<Vec<FamilyApp>>> {
    let group: FamilyGroupForUser = get(
        client,
        "/IFamilyGroupsService/GetFamilyGroupForUser/v1/",
        &[("access_token", token), ("steamid", steam_id)],
    )
    .await?;
    let Some(group_id) = group.family_groupid.as_ref().map(json_string).filter(|g| g != "0" && g != "null") else {
        return Ok(None);
    };
    if group.is_not_member_of_any_group {
        return Ok(None);
    }
    let shared: SharedApps = get(
        client,
        "/IFamilyGroupsService/GetSharedLibraryApps/v1/",
        &[
            ("access_token", token),
            ("family_groupid", &group_id),
            ("steamid", steam_id),
            ("include_own", "false"),
            ("include_excluded", "false"),
            ("include_free", "false"),
            ("include_non_games", "false"),
            ("language", "english"),
        ],
    )
    .await?;
    Ok(Some(shared_with_me(shared.apps, steam_id)))
}

#[derive(Deserialize)]
struct LastPlayed {
    #[serde(default)]
    games: Vec<LastPlayedGame>,
}

#[derive(Deserialize)]
struct LastPlayedGame {
    appid: u32,
    #[serde(default)]
    last_playtime: i64,
    #[serde(default)]
    playtime_forever: i64,
}

/// Your playtime (minutes) and last played time for every app you've played, including borrowed ones.
pub async fn played_times(client: &reqwest::Client, token: &str) -> Result<Vec<(u32, i64, Option<i64>)>> {
    let r: LastPlayed =
        get(client, "/IPlayerService/ClientGetLastPlayedTimes/v1/", &[("access_token", token), ("min_last_played", "0")]).await?;
    Ok(r.games
        .into_iter()
        .map(|g| (g.appid, g.playtime_forever, (g.last_playtime > 0).then_some(g.last_playtime)))
        .collect())
}

/// App ids owned by the user (to tell family-only games apart).
pub fn owned_set(owned: &[crate::stores::steam::OwnedGame]) -> HashSet<u32> {
    owned.iter().map(|g| g.appid).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(sub: &str, exp: i64) -> String {
        let enc = |s: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
        format!("{}.{}.sig", enc(r#"{"alg":"EdDSA"}"#), enc(&format!(r#"{{"sub":"{sub}","exp":{exp}}}"#)))
    }

    #[test]
    fn token_claims() {
        let t = jwt("76561198000000001", crate::db::now() + 3600);
        assert!(is_fresh(&t));
        assert_eq!(token_steam_id(&t).as_deref(), Some("76561198000000001"));
        assert!(!is_fresh(&jwt("1", 1000)));
        assert!(!is_fresh("garbage"));
    }

    #[test]
    fn parses_login_responses() {
        let qr: Envelope<BeginResponse> = serde_json::from_str(
            r#"{"response":{"client_id":"10884461963128265546","challenge_url":"https://s.team/q/1/10884461963128265546",
                "request_id":"AiCG4DiayuD3/b1EAlN+aw==","interval":5,"allowed_confirmations":[{"confirmation_type":4},{"confirmation_type":3}],"version":1}}"#,
        )
        .unwrap();
        let s: LoginSession = qr.response.into();
        assert_eq!(s.client_id, "10884461963128265546");
        assert_eq!(s.interval_ms, 5000);
        assert_eq!(s.guards, vec![Guard::DeviceConfirmation, Guard::DeviceCode]);

        let pw: Envelope<BeginResponse> = serde_json::from_str(
            r#"{"response":{"client_id":"1","request_id":"x","interval":0.1,"steamid":"76561198000000001",
                "allowed_confirmations":[{"confirmation_type":2,"associated_message":"gmail.com"}]}}"#,
        )
        .unwrap();
        let s: LoginSession = pw.response.into();
        assert_eq!(s.interval_ms, 1000, "interval is clamped");
        assert_eq!((s.steam_id.as_deref(), s.guard_hint.as_deref()), (Some("76561198000000001"), Some("gmail.com")));
    }

    #[test]
    fn encrypts_with_steam_style_key() {
        use rsa::traits::PublicKeyParts;
        let private = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
        let public = rsa::RsaPublicKey::from(&private);
        let enc = encrypt_password(&public.n().to_str_radix(16), &public.e().to_str_radix(16), "hunter2").unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(enc).unwrap();
        let plain = private.decrypt(rsa::Pkcs1v15Encrypt, &bytes).unwrap();
        assert_eq!(plain, b"hunter2");
    }

    #[test]
    fn family_filtering() {
        let apps: Envelope<SharedApps> = serde_json::from_str(
            r#"{"response":{"apps":[
                {"appid":10,"owner_steamids":["76561198000000001"],"name":"Borrowed","exclude_reason":0},
                {"appid":20,"owner_steamids":["76561198000000001","76561198211588015"],"name":"Both own it"},
                {"appid":30,"owner_steamids":[76561198000000001],"name":"Excluded","exclude_reason":3}]}}"#,
        )
        .unwrap();
        let family: Vec<u32> = shared_with_me(apps.response.apps, "76561198211588015").into_iter().map(|a| a.appid).collect();
        assert_eq!(family, vec![10]);
    }

    /// Starts (and abandons) a real QR sign-in: `cargo test qr_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn qr_live() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            let s = begin_qr(&c).await.unwrap();
            println!("QR: {:?} every {}ms", s.challenge_url, s.interval_ms);
            println!("poll: {:?}", poll(&c, &s.client_id, &s.request_id).await);
        });
    }
}

#[cfg(test)]
mod token_live {
    /// Checks which Steam APIs work with only the sign-in token (no Web API key).
    /// Needs a signed-in Shelf. `cargo test token_only_apis -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn token_only_apis() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            let token = super::access_token(&c).await.unwrap().expect("not signed in");
            let me = super::token_steam_id(&token).unwrap();
            let api = "https://api.steampowered.com";
            let status = |name: &str, r: &reqwest::Response| println!("{name}: HTTP {}", r.status().as_u16());

            let r = c
                .get(format!("{api}/IPlayerService/GetOwnedGames/v1/"))
                .query(&[("access_token", token.as_str()), ("steamid", &me), ("include_appinfo", "1"), ("include_played_free_games", "1")])
                .send()
                .await
                .unwrap();
            status("GetOwnedGames", &r);
            let j: serde_json::Value = r.json().await.unwrap_or_default();
            let games = j["response"]["games"].as_array().map(|a| a.len()).unwrap_or(0);
            let with_names = j["response"]["games"].as_array().map(|a| a.iter().filter(|g| g["name"].is_string()).count()).unwrap_or(0);
            let with_playtime = j["response"]["games"].as_array().map(|a| a.iter().filter(|g| g["playtime_forever"].as_i64().unwrap_or(0) > 0).count()).unwrap_or(0);
            println!("  game_count={:?}, {games} games, {with_names} with names, {with_playtime} with playtime", j["response"]["game_count"]);

            for appid in ["620", "4000"] {
                let r = c
                    .get(format!("{api}/ISteamUserStats/GetPlayerAchievements/v1/"))
                    .query(&[("access_token", token.as_str()), ("steamid", &me), ("appid", appid)])
                    .send()
                    .await
                    .unwrap();
                status(&format!("GetPlayerAchievements {appid}"), &r);
                let j: serde_json::Value = r.json().await.unwrap_or_default();
                let list = j["playerstats"]["achievements"].as_array().cloned().unwrap_or_default();
                println!("  {}/{} unlocked", list.iter().filter(|a| a["achieved"] == 1).count(), list.len());
            }

            let fam = super::family_only_apps(&c, &token, &me).await;
            println!("Family library: {:?}", fam.map(|f| f.map(|v| v.len())));
            let played = super::played_times(&c, &token).await;
            println!("ClientGetLastPlayedTimes: {:?} games", played.map(|p| p.len()));
        });
    }
}


#[derive(Deserialize)]
struct AchievementsProgress {
    #[serde(default)]
    achievement_progress: Vec<AppProgress>,
}

#[derive(Deserialize)]
struct AppProgress {
    appid: u32,
    #[serde(default)]
    unlocked: i64,
    #[serde(default)]
    total: i64,
}

/// (unlocked, total) achievements for many games in one call (what Steam's own library uses).
/// Games without achievements come back with total 0.
pub async fn achievements_progress(
    client: &reqwest::Client,
    token: &str,
    steam_id: &str,
    appids: &[u32],
) -> Result<std::collections::HashMap<u32, (i64, i64)>> {
    let mut out = std::collections::HashMap::new();
    for chunk in appids.chunks(50) {
        let mut form: Vec<(String, String)> = vec![
            ("access_token".into(), token.into()),
            ("steamid".into(), steam_id.into()),
            ("language".into(), "english".into()),
        ];
        form.extend(chunk.iter().enumerate().map(|(i, id)| (format!("appids[{i}]"), id.to_string())));
        let resp = client
            .post(format!("{API}/IPlayerService/GetAchievementsProgress/v1/"))
            .form(&form)
            .send()
            .await
            .map_err(|e| Error(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(format!("Steam API returned HTTP {}", resp.status().as_u16()).into());
        }
        let r: Envelope<AchievementsProgress> = resp.json().await.map_err(|e| Error(e.to_string()))?;
        out.extend(r.response.achievement_progress.into_iter().map(|p| (p.appid, (p.unlocked, p.total))));
    }
    Ok(out)
}

#[cfg(test)]
mod progress_live {
    /// `cargo test achievements_progress_live -- --ignored --nocapture` (needs a signed-in Shelf)
    #[test]
    #[ignore]
    fn achievements_progress_live() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            let token = super::access_token(&c).await.unwrap().expect("not signed in");
            let me = super::token_steam_id(&token).unwrap();
            let p = super::achievements_progress(&c, &token, &me, &[620, 4000, 105600]).await.unwrap();
            println!("{p:?}");
            assert_eq!(p.len(), 3);
        });
    }
}

#[cfg(test)]
mod renew_live {
    use super::*;

    /// Checks the website-style session once you've signed in: renews it both ways the website
    /// does, and after each renewal checks the new session can load owned games, the family
    /// library and achievements. Prints counts and expiry times, never tokens or cookies:
    /// `cargo test steam_web_session_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn steam_web_session_live() {
        tauri::async_runtime::block_on(async {
            let refresh = secrets::get(secrets::STEAM_REFRESH_TOKEN).unwrap().expect("not signed in");
            let claims = jwt_claims(&refresh).unwrap();
            println!("sign-in: aud={:?}, valid for {} more days", claims.get("aud"), (claims["exp"].as_i64().unwrap() - crate::db::now()) / 86400);
            let id = token_steam_id(&refresh).unwrap();
            let c = reqwest::Client::new();
            let check = |label: &'static str, token: String| {
                let (c, id) = (c.clone(), id.clone());
                async move {
                    let mins = (jwt_claims(&token).and_then(|c| c["exp"].as_i64()).unwrap_or(0) - crate::db::now()) / 60;
                    let owned = crate::stores::steam::owned_games(&c, &token, &id).await.map(|g| g.len());
                    let family = family_only_apps(&c, &token, &id).await.map(|f| f.map(|a| a.len()));
                    let ach = achievements_progress(&c, &token, &id, &[620]).await.map(|p| p.len());
                    println!("{label}: new session valid {mins} min; owned {owned:?}; family {family:?}; achievements {ach:?}");
                }
            };
            for round in 1..=2 {
                let mut cookies = Cookies::load(secrets::STEAM_WEB_SESSION).unwrap().expect("no website session");
                match renew_with_cookie(&mut cookies).await {
                    Ok(t) => {
                        cookies.save(secrets::STEAM_WEB_SESSION).unwrap();
                        check(if round == 1 { "website renewal #1" } else { "website renewal #2" }, t).await
                    }
                    Err(e) => println!("website renewal #{round}: FAILED ({e})"),
                }
            }
            match finalize_login(&refresh, &id).await {
                Ok(t) => check("finalize again", t).await,
                Err(e) => println!("finalize again: FAILED ({e})"),
            }
        });
    }

    #[test]
    fn reads_the_session_cookie() {
        assert_eq!(session_token("sessionid=x; steamLoginSecure=76561198000000000%7C%7Cey.abc.def").as_deref(), Some("ey.abc.def"));
        assert_eq!(session_token("sessionid=x"), None);
    }
}


// ---------- friends ----------

#[derive(Debug, Clone)]
pub struct FriendOwner {
    pub steam_id: String,
    pub playtime_minutes: i64,
    pub recent_minutes: i64,
}

#[derive(Debug, Default)]
pub struct FriendLists {
    pub owners: Vec<FriendOwner>,
    /// Steam IDs of friends who wishlisted the game.
    pub wishlisted: Vec<String>,
}

/// Your friends who own `appid` (with their playtime) and who wishlisted it: what the "Friends who
/// own this" box on the Steam store page loads, with the store session from the sign-in.
pub async fn friends_with_app(appid: &str) -> Result<FriendLists> {
    let cookies = Cookies::load(secrets::STEAM_WEB_SESSION)?.ok_or(EXPIRED)?;
    let (client, _jar) = cookies.client()?;
    let resp = client
        .get(format!("{STORE}api/appuserdetails/"))
        .query(&[("appids", appid)])
        .header(reqwest::header::REFERER, format!("{STORE}app/{appid}/"))
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?;
    if !resp.status().is_success() {
        return Err(format!("Steam store returned HTTP {}", resp.status().as_u16()).into());
    }
    let j: Value = resp.json().await.map_err(|e| Error(format!("Unexpected response from Steam: {e}")))?;
    Ok(parse_friend_lists(&j[appid]["data"]))
}

/// Every app the account owns, DLC included: what the Steam store loads on each page to mark
/// things "In library", with the store session from the sign-in.
pub async fn owned_apps() -> Result<HashSet<u32>> {
    let cookies = Cookies::load(secrets::STEAM_WEB_SESSION)?.ok_or(EXPIRED)?;
    let (client, _jar) = cookies.client()?;
    let resp = client
        .get(format!("{STORE}dynamicstore/userdata/"))
        .header(reqwest::header::REFERER, STORE)
        .send()
        .await
        .map_err(|e| Error(format!("Couldn't reach Steam: {e}")))?;
    if !resp.status().is_success() {
        return Err(format!("Steam store returned HTTP {}", resp.status().as_u16()).into());
    }
    let j: Value = resp.json().await.map_err(|e| Error(format!("Unexpected response from Steam: {e}")))?;
    let owned: HashSet<u32> = j["rgOwnedApps"].as_array().into_iter().flatten().filter_map(Value::as_u64).map(|v| v as u32).collect();
    // A signed-out store session answers with empty lists.
    if owned.is_empty() {
        return Err(EXPIRED.into());
    }
    Ok(owned)
}

fn parse_friend_lists(data: &Value) -> FriendLists {
    let num = |v: &Value| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
    let list = |key: &str| data[key].as_array().cloned().unwrap_or_default();
    FriendLists {
        owners: list("friendsown")
            .iter()
            .filter_map(|f| {
                Some(FriendOwner {
                    steam_id: json_string(f.get("steamid")?),
                    playtime_minutes: num(&f["playtime_total"]),
                    recent_minutes: num(&f["playtime_twoweeks"]),
                })
            })
            .collect(),
        wishlisted: list("friendswant").iter().filter_map(|f| f.get("steamid").map(json_string)).collect(),
    }
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub name: String,
    pub avatar_url: Option<String>,
    /// 0 offline, 1 online, 2 busy, 3 away, 4 snooze, 5/6 looking to trade/play.
    pub persona_state: i64,
    /// The app they're playing right now.
    pub game_id: Option<String>,
    pub last_online: Option<i64>,
}

/// Names, avatars and status for Steam accounts, the way the Steam website loads them.
pub async fn player_profiles(client: &reqwest::Client, token: &str, ids: &[String]) -> Result<std::collections::HashMap<String, Profile>> {
    let mut out = std::collections::HashMap::new();
    for chunk in ids.chunks(100) {
        let mut query: Vec<(String, String)> = vec![("access_token".into(), token.into())];
        query.extend(chunk.iter().enumerate().map(|(i, id)| (format!("steamids[{i}]"), id.clone())));
        let r: Value = get(client, "/IPlayerService/GetPlayerLinkDetails/v1/", &query.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>()).await?;
        for a in r["accounts"].as_array().into_iter().flatten() {
            let (public, private) = (&a["public_data"], &a["private_data"]);
            let Some(id) = public.get("steamid").map(json_string) else { continue };
            let num = |v: &Value| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
            out.insert(
                id,
                Profile {
                    name: public["persona_name"].as_str().unwrap_or("Steam friend").to_string(),
                    avatar_url: public["sha_digest_avatar"].as_str().and_then(avatar_url),
                    persona_state: num(&private["persona_state"]).unwrap_or(0),
                    game_id: private.get("game_id").map(json_string).filter(|g| !g.is_empty() && g != "0"),
                    last_online: num(&private["last_seen_online"]).or_else(|| num(&private["last_logoff_time"])).filter(|&t| t > 0),
                },
            );
        }
    }
    Ok(out)
}

/// Steam IDs of your friends (not pending requests or ignored ones).
pub async fn friend_ids(client: &reqwest::Client, token: &str) -> Result<Vec<String>> {
    let r: Value = get(client, "/IFriendsListService/GetFriendsList/v1/", &[("access_token", token)]).await?;
    Ok(r["friendslist"]["friends"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["efriendrelationship"].as_i64() == Some(3))
        .filter_map(|f| f.get("ulfriendid").map(json_string))
        .collect())
}

/// Steam's avatar URL from the base64 SHA-1 it gives (none means the default avatar).
fn avatar_url(sha_base64: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(sha_base64).ok()?;
    let hex: String = if bytes.iter().all(|&b| b == 0) {
        "fef49e7fa7e1997310d705b2a6158ff8dc1cdfeb".into()
    } else {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    };
    Some(format!("https://avatars.steamstatic.com/{hex}_medium.jpg"))
}

#[cfg(test)]
mod friends_tests {
    use super::*;

    #[test]
    fn parses_friend_lists() {
        let data: Value = serde_json::from_str(
            r#"{"is_owned":true,"friendsown":[{"steamid":"76561198000000001","playtime_twoweeks":120,"playtime_total":7300}],
                "friendswant":[{"steamid":"76561198000000002"}]}"#,
        )
        .unwrap();
        let l = parse_friend_lists(&data);
        assert_eq!(l.owners.len(), 1);
        assert_eq!(l.owners[0].steam_id, "76561198000000001");
        assert_eq!((l.owners[0].playtime_minutes, l.owners[0].recent_minutes), (7300, 120));
        assert_eq!(l.wishlisted, vec!["76561198000000002"]);
        assert!(parse_friend_lists(&Value::Null).owners.is_empty());
    }

    #[test]
    fn builds_avatar_urls() {
        assert_eq!(
            avatar_url("AAAAAAAAAAAAAAAAAAAAAAAAAAA=").as_deref(),
            Some("https://avatars.steamstatic.com/fef49e7fa7e1997310d705b2a6158ff8dc1cdfeb_medium.jpg")
        );
        assert_eq!(avatar_url("/wAB").map(|u| u.len()), Some("https://avatars.steamstatic.com/ff0001_medium.jpg".len()));
    }

    /// `cargo test friends_live -- --ignored --nocapture` (needs a signed-in Shelf). Prints counts only.
    #[test]
    #[ignore]
    fn friends_live() {
        tauri::async_runtime::block_on(async {
            let c = reqwest::Client::new();
            let token = access_token(&c).await.unwrap().expect("not signed in");
            let lists = friends_with_app("553850").await.unwrap();
            let ids: Vec<String> = lists.owners.iter().map(|o| o.steam_id.clone()).collect();
            let profiles = player_profiles(&c, &token, &ids).await.unwrap();
            println!("{} own, {} wishlisted, {} profiles, {} with avatars", lists.owners.len(), lists.wishlisted.len(), profiles.len(), profiles.values().filter(|p| p.avatar_url.is_some()).count());
            if let Some(url) = profiles.values().find_map(|p| p.avatar_url.clone()) {
                println!("avatar: HTTP {}", c.get(url).send().await.unwrap().status().as_u16());
            }
        });
    }
}

