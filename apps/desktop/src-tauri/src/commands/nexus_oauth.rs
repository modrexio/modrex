// OAuth2 + PKCE (RFC 7636) against users.nexusmods.com, mirroring the flow
// the first-party NexusMods.App uses: public client (no secret), S256
// challenge, custom-scheme redirect, form-encoded token exchange, and the
// refresh_token grant. Endpoints verified live via
// users.nexusmods.com/.well-known/openid-configuration.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

use crate::commands::api::{describe_request_error, http_client, user_agent};
use crate::commands::launchers::try_shell_open_external;
use crate::commands::secrets;
use crate::commands::settings::{NexusOAuthTokens, read_settings, update_settings};

const OAUTH_BASE: &str = "https://users.nexusmods.com/oauth";

// Credential-store keys for the two tokens. See commands::secrets.
const ACCESS_TOKEN_KEY: &str = "nexus_access_token";
const REFRESH_TOKEN_KEY: &str = "nexus_refresh_token";

// These values must remain aligned with the registered public OAuth client.
pub(crate) const CLIENT_ID: &str = "modrex";
pub(crate) const REDIRECT_URI: &str = "modrex://oauth/callback";

// The three scopes Nexus's registration offers (confirmed by support):
// public covers API access, openid the sign-in itself, and profile the user's
// display name and avatar for the settings page.
const SCOPE: &str = "public openid profile";

pub(crate) struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

pub(crate) fn generate_pkce() -> Pkce {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = s256_challenge(&verifier);
    Pkce {
        verifier,
        challenge,
    }
}

fn s256_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub(crate) fn authorize_url(challenge: &str, state: &str) -> String {
    let mut url =
        reqwest::Url::parse(&format!("{OAUTH_BASE}/authorize")).expect("static oauth url");
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPE)
        .append_pair("code_challenge_method", "S256")
        .append_pair("client_id", CLIENT_ID)
        .append_pair("redirect_uri", REDIRECT_URI)
        .append_pair("code_challenge", challenge)
        .append_pair("state", state);
    url.to_string()
}

#[derive(Deserialize, Debug, Clone)]
pub(crate) struct TokenResponse {
    pub access_token: String,
    // Absent when the server does not rotate the refresh token on this grant. The caller
    // keeps the token it already holds in that case, so requiring the field here would
    // turn a successful refresh into a failed one.
    #[serde(default)]
    pub refresh_token: Option<String>,
    pub expires_in: u64,
}

/// Why a token grant failed. Only the authorization server rejecting the grant itself
/// justifies discarding a stored sign-in, so the two cases stay distinct up to the caller.
#[derive(Debug)]
pub(crate) enum TokenError {
    /// The presented grant is expired, revoked, or already consumed. No retry recovers
    /// it, only a new sign-in.
    Rejected(String),
    /// Network fault, timeout, or a server-side error. This says nothing about whether
    /// the grant is still good, so the sign-in must survive it.
    Transient(String),
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(message) | Self::Transient(message) => write!(f, "{message}"),
        }
    }
}

// RFC 6749 section 5.2 error body: {"error": "...", "error_description": "..."}.
// invalid_grant is deliberately the only code that ends the session. Its siblings
// (invalid_client, unsupported_grant_type) mean this client is misconfigured, where
// discarding the user's credentials would only produce a sign-in loop that fixes
// nothing, and an unparseable body is usually a proxy or captive-portal page.
pub(crate) fn classify_token_error(status: u16, body: &str) -> TokenError {
    let code = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_string));
    match code.as_deref() {
        Some("invalid_grant") => TokenError::Rejected("invalid_grant".to_string()),
        Some(other) => TokenError::Transient(format!("{status}: {other}")),
        None => TokenError::Transient(format!("{status}")),
    }
}

pub(crate) async fn exchange_code(
    app: &AppHandle,
    code: &str,
    verifier: &str,
) -> Result<TokenResponse, TokenError> {
    token_request(
        app,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", REDIRECT_URI),
            ("code", code),
            ("code_verifier", verifier),
        ],
    )
    .await
}

pub(crate) async fn refresh_tokens(
    app: &AppHandle,
    refresh_token: &str,
) -> Result<TokenResponse, TokenError> {
    token_request(
        app,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT_ID),
            ("refresh_token", refresh_token),
        ],
    )
    .await
}

async fn token_request(
    app: &AppHandle,
    params: &[(&str, &str)],
) -> Result<TokenResponse, TokenError> {
    let res = http_client()
        .post(format!("{OAUTH_BASE}/token"))
        .header("User-Agent", user_agent(app))
        .form(params)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| TokenError::Transient(describe_request_error(&e)))?;

    let status = res.status();
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        return Err(classify_token_error(status.as_u16(), &body));
    }
    res.json()
        .await
        .map_err(|e| TokenError::Transient(e.to_string()))
}

struct PendingLogin {
    verifier: String,
    state: String,
}

// One login attempt at a time. A new "sign in" click replaces any stale attempt whose
// browser tab the user abandoned. generation moves on every new attempt and every
// sign-out, under the same lock as pending, so an attempt that is still exchanging its
// code learns it was replaced and neither stores its tokens nor reports its failure.
struct Logins {
    pending: Option<PendingLogin>,
    generation: u64,
}

static LOGINS: Mutex<Logins> = Mutex::new(Logins {
    pending: None,
    generation: 0,
});

fn logins() -> std::sync::MutexGuard<'static, Logins> {
    LOGINS.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
#[specta::specta]
pub async fn nexus_oauth_start() -> Result<(), String> {
    let pkce = generate_pkce();
    let state = uuid::Uuid::new_v4().to_string();
    let url = authorize_url(&pkce.challenge, &state);
    // An older attempt stores its tokens and reports its failure under this lock, so it
    // either finishes before this attempt begins or sees that it was replaced.
    let guard = REFRESH_LOCK.lock().await;
    begin_login(PendingLogin {
        verifier: pkce.verifier,
        state: state.clone(),
    });
    drop(guard);
    if let Err(error) = try_shell_open_external(&url) {
        abandon_login(&state);
        return Err(format!("could not open your browser ({error})"));
    }
    Ok(())
}

/// A sign-in callback, matched to its attempt by state. Its outcome is the authorization
/// code, or the reason Nexus gave for not issuing one.
pub(crate) struct Callback {
    pub state: String,
    pub outcome: Result<String, String>,
}

// Callback shape: modrex://oauth/callback?code=...&state=..., or an
// error/error_description pair when the user denies the request. Nexus returns the state
// on both, and it is required on both, so only the attempt in progress can be ended by one.
pub(crate) fn parse_callback_url(url: &str) -> Result<Callback, String> {
    let parsed =
        reqwest::Url::parse(url).map_err(|e| format!("nexus oauth: invalid callback: {e}"))?;
    let full = format!(
        "{}://{}{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or(""),
        parsed.path()
    );
    if full != REDIRECT_URI {
        return Err(format!("nexus oauth: unexpected callback '{full}'"));
    }

    let pairs: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
    let state = pairs
        .get("state")
        .cloned()
        .ok_or("nexus oauth: missing state param")?;
    if let Some(error) = pairs.get("error") {
        if error == "access_denied" {
            return Ok(Callback {
                state,
                outcome: Err("access was declined on Nexus Mods".to_string()),
            });
        }
        let description = pairs
            .get("error_description")
            .map(|d| format!(": {d}"))
            .unwrap_or_default();
        return Ok(Callback {
            state,
            outcome: Err(format!("nexus oauth: {error}{description}")),
        });
    }
    let outcome = pairs
        .get("code")
        .cloned()
        .ok_or_else(|| "nexus oauth: missing code param".to_string());
    Ok(Callback { state, outcome })
}

// A late callback from an abandoned attempt carries a different state and must leave the
// attempt in progress untouched, or that attempt's own callback finds nothing to finish.
// The generation comes back with the attempt, for sign_in_still_current.
fn take_pending_login(state: &str) -> Result<(PendingLogin, u64), String> {
    let mut logins = logins();
    if let Some(login) = logins.pending.take_if(|login| login.state == state) {
        return Ok((login, logins.generation));
    }
    if logins.pending.is_some() {
        return Err("nexus oauth: state mismatch".to_string());
    }
    Err("nexus oauth: no sign-in in progress".to_string())
}

fn begin_login(login: PendingLogin) {
    let mut logins = logins();
    logins.generation += 1;
    logins.pending = Some(login);
}

// A newer click may already have replaced this attempt, and that one stays.
fn abandon_login(state: &str) {
    logins().pending.take_if(|login| login.state == state);
}

fn end_pending_logins() {
    let mut logins = logins();
    logins.generation += 1;
    logins.pending = None;
}

fn sign_in_still_current(generation: u64) -> bool {
    logins().generation == generation
}

pub fn spawn_handle_oauth_callback(app: &AppHandle, url: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { handle_oauth_callback(&app, &url).await });
}

async fn handle_oauth_callback(app: &AppHandle, url: &str) {
    // A callback that belongs to no attempt in progress is logged and dropped. Reporting it
    // would end the attempt the user is actually waiting on in the UI.
    let matched = parse_callback_url(url)
        .and_then(|callback| take_pending_login(&callback.state).map(|taken| (callback, taken)));
    let (callback, (pending, generation)) = match matched {
        Ok(matched) => matched,
        Err(error) => {
            log::warn!("nexus oauth: ignored a callback ({error})");
            return;
        }
    };
    let Err(error) = finish_sign_in(app, callback, pending, generation).await else {
        return;
    };
    log::warn!("nexus oauth sign-in failed: {error}");
    // A newer attempt or a sign-out owns the UI now, and this failure is not about it.
    // Both begin under the lock, so neither can slip in between this check and the event.
    let _guard = REFRESH_LOCK.lock().await;
    if !sign_in_still_current(generation) {
        return;
    }
    if let Err(e) = app.emit("nexus-oauth:failed", error) {
        log::warn!("nexus oauth: failed event not delivered ({e})");
    }
}

async fn finish_sign_in(
    app: &AppHandle,
    callback: Callback,
    pending: PendingLogin,
    generation: u64,
) -> Result<(), String> {
    let code = callback.outcome?;
    // Only a progress hint for the UI. The pending login is already consumed, so failing
    // the exchange over an undelivered hint would throw away a valid sign-in.
    if let Err(e) = app.emit("nexus-oauth:callback-received", ()) {
        log::warn!("nexus oauth: callback-received event not delivered ({e})");
    }
    let tokens = exchange_code(app, &code, &pending.verifier)
        .await
        .map_err(|e| format!("nexus oauth: token exchange failed ({e})"))?;
    // The authorization_code grant always issues one, unlike a refresh (see TokenResponse):
    // without it the session would die at the first expiry with nothing to refresh from.
    let refresh_token = tokens
        .refresh_token
        .clone()
        .ok_or("nexus oauth: sign-in response carried no refresh token")?;
    // Sign-out and a newer sign-in take the same lock, so either they come after these
    // tokens are stored or this sees the new generation and stores nothing. Events are
    // sent under the lock too, so they arrive in the order these happened.
    let _guard = REFRESH_LOCK.lock().await;
    if !sign_in_still_current(generation) {
        log::info!("nexus oauth: sign-in discarded, a sign-out or newer sign-in replaced it");
        return Ok(());
    }
    store_tokens(app, &tokens, &refresh_token).await?;
    log::info!("nexus oauth: signed in");
    app.emit("nexus-oauth:signed-in", ())
        .map_err(|e| e.to_string())
}

// Refresh a minute early so a token never expires mid-request.
const EXPIRY_MARGIN_SECS: i64 = 60;

fn needs_refresh(expires_at: i64, now: i64) -> bool {
    now + EXPIRY_MARGIN_SECS >= expires_at
}

// Serializes refreshes: concurrent requests (e.g. the nxm flow's joined pair)
// would otherwise both send the same refresh token, and if Nexus rotates
// refresh tokens the losing request would invalidate the winner's grant.
static REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct LoadedTokens {
    access_token: String,
    refresh_token: String,
    expires_at: i64,
    // Read from settings.json because the credential store was unavailable when saved.
    inline: bool,
}

pub(crate) const SIGN_IN_REQUIRED: &str = "nexus oauth: sign in required";
pub(crate) const SESSION_EXPIRED: &str = "nexus oauth: session expired, sign in again";

// Emitted whenever a stored sign-in is discarded without the user asking for it, so the
// UI can stop reporting a session that no longer works and offer re-authorization.
// Signing out deliberately does not emit it: the user already knows.
const EXPIRED_EVENT: &str = "nexus-oauth:expired";

// settings.json's nexus_oauth record is the sign-in marker either way. The two token
// values live either inline (the credential store was unavailable at write time) or in
// the OS credential store on the normal path. See store_tokens.
//
// A record whose credential-store entries have gone missing is not recoverable by
// retrying, so it ends the session rather than failing every request forever behind a UI
// that still claims to be signed in.
//
// Callers hold REFRESH_LOCK. Sign-in and sign-out change the record and the store under
// that lock, so a missing credential seen here is never one of them halfway through.
async fn require_tokens(app: &AppHandle) -> Result<LoadedTokens, String> {
    let Some(tokens) = load_tokens(app).await? else {
        end_session(app, "credentials missing from the credential store").await;
        return Err(SIGN_IN_REQUIRED.to_string());
    };
    Ok(tokens)
}

// None means the record says signed in but the credential store has no tokens for it.
async fn load_tokens(app: &AppHandle) -> Result<Option<LoadedTokens>, String> {
    let Some(saved) = read_settings(app).nexus_oauth else {
        return Err(SIGN_IN_REQUIRED.to_string());
    };
    if let (Some(access_token), Some(refresh_token)) =
        (saved.access_token.clone(), saved.refresh_token.clone())
    {
        return Ok(Some(LoadedTokens {
            access_token,
            refresh_token,
            expires_at: saved.expires_at,
            inline: true,
        }));
    }
    // A read failure here is the store being unreadable right now, which is transient and
    // must not end the session; only a confirmed absence below does.
    let access_token = secrets::get_secret(ACCESS_TOKEN_KEY).await?;
    let refresh_token = secrets::get_secret(REFRESH_TOKEN_KEY).await?;
    let (Some(access_token), Some(refresh_token)) = (access_token, refresh_token) else {
        return Ok(None);
    };
    Ok(Some(LoadedTokens {
        access_token,
        refresh_token,
        expires_at: saved.expires_at,
        inline: false,
    }))
}

// Set once a launch has checked whether inline tokens can move, matching the credential
// store probe, which is also answered once per launch.
static INLINE_TOKENS_CHECKED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

// Tokens saved in settings.json while the credential store was unavailable move into it
// once it is. Callers hold REFRESH_LOCK, so a refresh cannot store newer tokens that this
// would then overwrite with the older ones it read. A failure leaves them inline, where
// they still work, and the next launch tries again.
async fn move_inline_tokens(app: &AppHandle) {
    if secrets::store_status().await != secrets::SecretStoreStatus::Available {
        return;
    }
    let Some(saved) = read_settings(app).nexus_oauth else {
        return;
    };
    let (Some(access_token), Some(refresh_token)) = (saved.access_token, saved.refresh_token)
    else {
        return;
    };
    let stored = match secrets::store_secret(ACCESS_TOKEN_KEY, access_token).await {
        Ok(()) => secrets::store_secret(REFRESH_TOKEN_KEY, refresh_token).await,
        Err(e) => Err(e),
    };
    if let Err(e) = stored {
        log::warn!("nexus oauth: moving the sign-in into the credential store failed ({e})");
        return;
    }
    update_settings(app, |s| {
        s.nexus_oauth = Some(NexusOAuthTokens {
            access_token: None,
            refresh_token: None,
            expires_at: saved.expires_at,
        })
    });
    // update_settings only logs a failed write, which leaves the tokens inline too.
    let moved = read_settings(app)
        .nexus_oauth
        .is_some_and(|record| record.access_token.is_none());
    if !moved {
        log::warn!("nexus oauth: the sign-in stays in settings.json, it could not be rewritten");
        return;
    }
    log::info!("nexus oauth: moved the sign-in into the credential store");
}

pub(crate) async fn access_token(app: &AppHandle) -> Result<String, String> {
    let tokens = match load_tokens(app).await? {
        Some(tokens) => tokens,
        // Read without the lock, this may be a sign-in or sign-out halfway through.
        None => {
            let _guard = REFRESH_LOCK.lock().await;
            require_tokens(app).await?
        }
    };
    if tokens.inline && !INLINE_TOKENS_CHECKED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let _guard = REFRESH_LOCK.lock().await;
        move_inline_tokens(app).await;
    }
    if !needs_refresh(tokens.expires_at, chrono::Utc::now().timestamp()) {
        return Ok(tokens.access_token);
    }

    let _guard = REFRESH_LOCK.lock().await;
    // Another request may have refreshed while this one waited on the lock.
    let tokens = require_tokens(app).await?;
    if !needs_refresh(tokens.expires_at, chrono::Utc::now().timestamp()) {
        return Ok(tokens.access_token);
    }
    refresh_and_store(app, &tokens.refresh_token).await
}

/// Refreshes regardless of the stored expiry, for a request that was rejected as
/// unauthorized while its token still looked valid. Nexus can retire an access token
/// before expires_at says so (the user revoked the app or changed their password, or the
/// local clock is wrong), and the expiry-driven path above would then never refresh,
/// leaving every request to fail permanently.
///
/// stale is the token that was rejected. Concurrent callers hitting the same rejection
/// must not each spend a refresh: Nexus consumes the refresh token it is given, so the
/// second call would present one the server has already retired and read the rejection as
/// an expired session.
pub(crate) async fn force_refresh(app: &AppHandle, stale: &str) -> Result<String, String> {
    let _guard = REFRESH_LOCK.lock().await;
    let tokens = require_tokens(app).await?;
    if tokens.access_token != stale {
        return Ok(tokens.access_token);
    }
    refresh_and_store(app, &tokens.refresh_token).await
}

// Callers must hold REFRESH_LOCK, for the reason given on force_refresh.
async fn refresh_and_store(app: &AppHandle, refresh_token: &str) -> Result<String, String> {
    let fresh = match refresh_tokens(app, refresh_token).await {
        Ok(fresh) => fresh,
        Err(rejected @ TokenError::Rejected(_)) => {
            end_session(app, &rejected.to_string()).await;
            return Err(SESSION_EXPIRED.to_string());
        }
        Err(transient) => {
            return Err(format!("nexus oauth: token refresh failed ({transient})"));
        }
    };
    let rotated = fresh
        .refresh_token
        .clone()
        .unwrap_or_else(|| refresh_token.to_string());
    // The fresh token is still returned below even if persisting it fails: it is valid
    // for this call regardless, and the only consequence of a failed persist is the user
    // signing in again next launch, not a broken current request.
    if let Err(e) = store_tokens(app, &fresh, &rotated).await {
        log::warn!("nexus oauth: token refreshed but failed to persist ({e})");
    }
    Ok(fresh.access_token)
}

async fn end_session(app: &AppHandle, reason: &str) {
    log::warn!("nexus oauth: session ended ({reason})");
    // The tokens are already dead, so a record left behind only fails its next use and
    // ends the session again.
    if let Err(e) = clear_stored_tokens(app).await {
        log::warn!("nexus oauth: {e}");
    }
    let _ = app.emit(EXPIRED_EVENT, ());
}

// The settings.json record is what says signed in, so it goes first. Until it is gone
// the credential store keeps the tokens it points to, and a sign-out that could not
// remove it leaves a working sign-in rather than one that expires at its next use.
async fn clear_stored_tokens(app: &AppHandle) -> Result<(), String> {
    // update_settings writes defaults over a file it cannot read, which would take every
    // other setting with the sign-in, so an unreadable file stops the sign-out first.
    saved_sign_in(app)?;
    update_settings(app, |s| s.nexus_oauth = None);
    // update_settings only logs a failed write.
    if saved_sign_in(app)? {
        return Err("could not remove the sign-in from settings.json".to_string());
    }
    // Attempted unconditionally: a sign-in stored under the settings.json fallback
    // never touched the credential store, so these are no-ops for it (delete_secret
    // treats a missing entry as success).
    if let Err(e) = secrets::delete_secret(ACCESS_TOKEN_KEY).await {
        log::warn!("nexus oauth: clearing stored access token: {e}");
    }
    if let Err(e) = secrets::delete_secret(REFRESH_TOKEN_KEY).await {
        log::warn!("nexus oauth: clearing stored refresh token: {e}");
    }
    Ok(())
}

fn saved_sign_in(app: &AppHandle) -> Result<bool, String> {
    crate::commands::settings::nexus_sign_in_saved(app)
        .map_err(|e| format!("could not read settings.json ({e})"))
}

/// refresh_token is passed separately from tokens because a refresh response may omit it
/// (see TokenResponse), in which case the caller passes the one it already holds.
pub(crate) async fn store_tokens(
    app: &AppHandle,
    tokens: &TokenResponse,
    refresh_token: &str,
) -> Result<(), String> {
    let expires_at = chrono::Utc::now().timestamp() + tokens.expires_in as i64;
    let record = if secrets::store_status().await == secrets::SecretStoreStatus::Available {
        secrets::store_secret(ACCESS_TOKEN_KEY, tokens.access_token.clone()).await?;
        secrets::store_secret(REFRESH_TOKEN_KEY, refresh_token.to_string()).await?;
        NexusOAuthTokens {
            access_token: None,
            refresh_token: None,
            expires_at,
        }
    } else {
        log::warn!("nexus oauth: credential store unavailable, storing tokens in settings.json");
        NexusOAuthTokens {
            access_token: Some(tokens.access_token.clone()),
            refresh_token: Some(refresh_token.to_string()),
            expires_at,
        }
    };
    update_settings(app, |s| s.nexus_oauth = Some(record));
    Ok(())
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum NexusMembership {
    Premium,
    Free,
}

// Nexus's own API client decides Premium the same way, from the premium role alone. A
// stale answer costs only the website handoff, because a refused direct download falls
// back to it.
pub(crate) fn membership_from_claims(
    claims: &serde_json::Value,
) -> Result<NexusMembership, String> {
    let roles = claims["membership_roles"]
        .as_array()
        .ok_or("nexus oauth: userinfo has no membership_roles claim")?;
    if roles.iter().any(|role| role.as_str() == Some("premium")) {
        return Ok(NexusMembership::Premium);
    }
    Ok(NexusMembership::Free)
}

/// The signed-in account as the OIDC userinfo endpoint describes it.
#[derive(Debug, PartialEq, serde::Serialize, specta::Type)]
pub struct NexusAccount {
    pub membership: NexusMembership,
    pub name: Option<String>,
    /// An https URL, the only kind the renderer puts in an img src.
    pub avatar: Option<String>,
}

// Nexus's own client reads name and avatar from the same userinfo answer, which the
// profile scope grants. Either can be missing without the sign-in being wrong.
pub(crate) fn account_from_claims(claims: &serde_json::Value) -> Result<NexusAccount, String> {
    let text = |key: &str| {
        claims[key]
            .as_str()
            .filter(|value| !value.trim().is_empty())
            .map(String::from)
    };
    let avatar = text("avatar")
        .filter(|url| reqwest::Url::parse(url).is_ok_and(|parsed| parsed.scheme() == "https"));
    Ok(NexusAccount {
        membership: membership_from_claims(claims)?,
        name: text("name"),
        avatar,
    })
}

/// The signed-in account, read from the OIDC userinfo endpoint.
#[tauri::command]
#[specta::specta]
pub async fn nexus_account(app: AppHandle) -> Result<NexusAccount, String> {
    let token = access_token(&app).await?;
    let res = http_client()
        .get(format!("{OAUTH_BASE}/userinfo"))
        .header("User-Agent", user_agent(&app))
        .bearer_auth(token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| describe_request_error(&e))?;
    if !res.status().is_success() {
        return Err(format!("nexus oauth: userinfo HTTP {}", res.status()));
    }
    let claims: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
    account_from_claims(&claims)
}

#[tauri::command]
#[specta::specta]
pub fn nexus_oauth_signed_in(app: AppHandle) -> bool {
    read_settings(&app).nexus_oauth.is_some()
}

// RFC 7009 revocation, advertised as revocation_endpoint by the discovery document.
// The endpoint answers 200 for a token it does not know, so any other status is a real
// failure worth logging.
async fn revoke_token(app: &AppHandle, token: &str, hint: &str) -> Result<(), String> {
    let res = http_client()
        .post(format!("{OAUTH_BASE}/revoke"))
        .header("User-Agent", user_agent(app))
        .form(&[
            ("token", token),
            ("token_type_hint", hint),
            ("client_id", CLIENT_ID),
        ])
        .timeout(REVOKE_TIMEOUT)
        .send()
        .await
        .map_err(|e| describe_request_error(&e))?;
    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status()));
    }
    Ok(())
}

// Sign-out waits on revocation so it completes before the user can quit, but never
// longer than this, because the user is signed out locally either way.
const REVOKE_TIMEOUT: Duration = Duration::from_secs(5);

// Not require_tokens: a sign-in whose credential-store entries are gone would end the
// session there and raise the expired banner, which signing out must never do.
async fn stored_tokens(app: &AppHandle) -> Vec<(String, &'static str)> {
    let Some(saved) = read_settings(app).nexus_oauth else {
        return Vec::new();
    };
    let mut tokens = Vec::new();
    for (inline, key, hint) in [
        (saved.refresh_token, REFRESH_TOKEN_KEY, "refresh_token"),
        (saved.access_token, ACCESS_TOKEN_KEY, "access_token"),
    ] {
        let token = match inline {
            Some(token) => Some(token),
            None => secrets::get_secret(key).await.unwrap_or_else(|e| {
                log::warn!("nexus oauth: reading the {hint} to revoke it: {e}");
                None
            }),
        };
        if let Some(token) = token {
            tokens.push((token, hint));
        }
    }
    tokens
}

#[tauri::command]
#[specta::specta]
pub async fn nexus_oauth_sign_out(app: AppHandle) -> Result<(), String> {
    // Held across read and clear so a refresh or sign-in already in flight cannot store
    // fresh tokens after this clears them, which would quietly sign the user back in.
    let guard = REFRESH_LOCK.lock().await;
    end_pending_logins();
    let tokens = stored_tokens(&app).await;
    // Still signed in, so nothing is announced or revoked.
    clear_stored_tokens(&app)
        .await
        .map_err(|e| format!("nexus oauth: sign-out failed, {e}"))?;
    // Sent before revoking, since the user is signed out locally from here on and the UI
    // must not wait on Nexus to say so.
    if let Err(e) = app.emit("nexus-oauth:signed-out", ()) {
        log::warn!("nexus oauth: signed-out event not delivered ({e})");
    }
    drop(guard);
    // Both revocations run at once, so REVOKE_TIMEOUT bounds the whole wait. A failed
    // revoke is logged, not shown, since the user is signed out here either way.
    let app = &app;
    let revocations = tokens.iter().map(|(token, hint)| async move {
        if let Err(e) = revoke_token(app, token, hint).await {
            log::warn!("nexus oauth: revoking the {hint} failed ({e})");
        }
    });
    futures::future::join_all(revocations).await;
    Ok(())
}

#[cfg(test)]
#[path = "nexus_oauth_tests.rs"]
mod tests;
