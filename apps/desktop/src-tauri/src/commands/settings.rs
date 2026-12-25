use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

/// Treats an explicit JSON null as the field's default.
///
/// serde(default) only covers an ABSENT field. Older settings.json files carry every field
/// below as an explicit null instead, which fails deserialization with "invalid type: null,
/// expected ..." and drops read_settings back to Settings::default(), silently wiping every
/// game path, launcher, and preference on the next launch. Same fix as domain.rs's
/// null_default for modworkshop responses.
fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn null_or_true<'de, D>(d: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<bool>::deserialize(d)?.unwrap_or(true))
}

/// A channel this build does not know, such as one a newer build added, fails the whole file
/// otherwise, and read_settings would reset every setting. It reads as no choice instead, so
/// the build follows its own kind.
fn known_update_channel<'de, D>(d: D) -> Result<Option<UpdateChannel>, D::Error>
where
    D: Deserializer<'de>,
{
    let Some(value) = Option::<serde_json::Value>::deserialize(d)? else {
        return Ok(None);
    };
    match serde_json::from_value(value.clone()) {
        Ok(channel) => Ok(Some(channel)),
        Err(_) => {
            log::warn!(
                "settings name an unknown update channel {value}, so this build follows its own kind"
            );
            Ok(None)
        }
    }
}

fn null_or_crimeboss_mode<'de, D>(d: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(d)?.unwrap_or_else(default_crimeboss_mode))
}

#[derive(Debug, Serialize, Deserialize, Clone, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GameSettings {
    // Not-yet-detected is a real third state here (auto-detection has not resolved, or the
    // game is not installed), so these two stay Option.
    pub game_path: Option<String>,
    pub launcher: Option<String>,
    // Whether which copy of the game to use has been settled. A game owned on two stores
    // has two installs that share nothing, so re-detection must not move between them
    // behind the user's back once one is in use. False on every settings file written
    // before this existed, which is what lets those re-settle once against the mod list
    // on disk rather than staying on whichever store was found first.
    #[serde(default, deserialize_with = "null_default")]
    #[specta(type = bool)]
    pub install_pinned: bool,
    // deserialize_with only ever narrows null to the same wire type (see null_default).
    // #[specta(type)] tells specta that, since it cannot infer through a custom deserializer.
    #[serde(default, deserialize_with = "null_default")]
    #[specta(type = String)]
    pub launch_options: String,
    #[serde(default, deserialize_with = "null_default")]
    #[specta(type = bool)]
    pub suppress_crash_reporter: bool,
    // Crime Boss only: "auto" (default, every install lands in Mods/) or "ask" (the renderer
    // shows a Mods/ vs ~mods choice before each new install).
    #[serde(
        default = "default_crimeboss_mode",
        deserialize_with = "null_or_crimeboss_mode"
    )]
    #[specta(type = String)]
    pub crimeboss_install_mode: String,
    /// What installed each mod loader, keyed by loader id.
    ///
    /// A loader is detected by the files it leaves next to the game, and those files say
    /// nothing about which page they came from or what version they are. Several pages
    /// distribute the same loader, so without this a user cannot tell which one they have or
    /// whether it is current, and every page reads as installed at once.
    #[serde(
        default,
        deserialize_with = "null_default",
        serialize_with = "serialize_loaders"
    )]
    #[specta(type = HashMap<String, LoaderInstall>)]
    pub loaders: HashMap<String, LoaderInstall>,
    #[serde(default)]
    pub config_directories: Vec<ConfigDirectory>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDirectory {
    pub canonical_game_path: String,
    pub launcher: Option<String>,
    pub directory: String,
}

/// The mod page a loader was installed from, recorded because the installed files carry no
/// identity of their own. Absent for a loader installed outside Modrex or before this was
/// recorded, which reads as present-but-unknown rather than absent.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LoaderInstall {
    /// Which catalogue the ids below belong to. ModWorkshop and Nexus number their mods
    /// independently, so a bare id says nothing without it.
    #[serde(default = "default_source")]
    #[specta(type = String)]
    pub source: String,
    pub remote_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<i64>,
    #[serde(default, deserialize_with = "null_default")]
    #[specta(type = String)]
    pub version: String,
    #[serde(default, deserialize_with = "null_default")]
    #[specta(type = String)]
    pub installed_at: String,
}

fn serialize_loaders<S: Serializer>(
    loaders: &HashMap<String, LoaderInstall>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    loaders
        .iter()
        .collect::<BTreeMap<_, _>>()
        .serialize(serializer)
}

fn default_crimeboss_mode() -> String {
    "auto".to_string()
}

/// Records written before a loader carried its source came only from ModWorkshop.
fn default_source() -> String {
    "modworkshop".to_string()
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            game_path: None,
            launcher: None,
            install_pinned: false,
            launch_options: String::new(),
            suppress_crash_reporter: false,
            crimeboss_install_mode: default_crimeboss_mode(),
            loaders: HashMap::new(),
            config_directories: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NexusOAuthTokens {
    // Present only when the OS credential store was unavailable at write time (see
    // commands::secrets). The normal path stores both tokens there instead and leaves
    // these None, with only expires_at kept here either way.
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    // Unix seconds, computed from the token response's expires_in at receipt.
    pub expires_at: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(serialize_with = "serialize_games")]
    pub games: Option<HashMap<String, GameSettings>>,
    #[serde(default, deserialize_with = "null_default")]
    pub skip_file_open_log_warning: bool,
    // modworkshop mod ids only; ids from other sources must not land here.
    #[serde(default, deserialize_with = "null_default")]
    pub dismissed_deps_warnings: Vec<i32>,
    // analytics_consent_asked distinguishes "never shown the first-run consent dialog"
    // from "shown it, and this is their answer". Its own bool keeps that state without
    // the dialog either nagging forever or the saved choice reading as "never asked".
    // analytics_id is a random per-install identifier, never transmitted unless enabled.
    #[serde(default)]
    pub analytics_consent_asked: bool,
    #[serde(default, deserialize_with = "null_default")]
    pub analytics_enabled: bool,
    // The privacy policy version the user last accepted. Every one before versioning reads as 0.
    #[serde(default, deserialize_with = "null_default")]
    pub analytics_consent_version: u32,
    pub analytics_id: Option<String>,
    #[serde(default = "default_true", deserialize_with = "null_or_true")]
    pub discord_rich_presence_enabled: bool,
    // Empty until the user picks a channel, so a build follows its own kind.
    #[serde(default, deserialize_with = "known_update_channel")]
    pub update_channel: Option<UpdateChannel>,
    #[serde(default, deserialize_with = "null_default")]
    pub auto_launch_sisr: bool,
    // OAuth credentials are persisted only in local settings and sent only to
    // Nexus's OAuth and API endpoints.
    pub nexus_oauth: Option<NexusOAuthTokens>,
    // One-time "star us on GitHub" prompt bookkeeping. Lives here (not localStorage)
    // so it shares the telemetry consent's lifecycle: survives uninstall/reinstall
    // (the NSIS uninstaller never touches app data) and only resets on a full
    // app-data wipe, where the guards below re-rate-limit it to once per 7+ days.
    #[serde(default, deserialize_with = "null_default")]
    pub successful_installs: u64,
    // 0 means not yet recorded. A real first-install timestamp is never near epoch.
    #[serde(default, deserialize_with = "null_default")]
    pub first_install_at: u64,
    #[serde(default, deserialize_with = "null_default")]
    pub support_prompt_shown: bool,
    // Legacy flat fields: deserialized from old files but never written back. Stay
    // Option since their whole purpose is detecting "field absent in an old file".
    #[serde(skip_serializing, default)]
    pub game_path: Option<String>,
    #[serde(skip_serializing, default)]
    pub launcher: Option<String>,
    #[serde(skip_serializing, default)]
    pub launch_options: Option<String>,
}

fn serialize_games<S: Serializer>(
    games: &Option<HashMap<String, GameSettings>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    games
        .as_ref()
        .map(|games| games.iter().collect::<BTreeMap<_, _>>())
        .serialize(serializer)
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            games: None,
            skip_file_open_log_warning: false,
            dismissed_deps_warnings: Vec::new(),
            analytics_consent_asked: false,
            analytics_enabled: false,
            analytics_consent_version: 0,
            analytics_id: None,
            discord_rich_presence_enabled: true,
            update_channel: None,
            auto_launch_sisr: false,
            nexus_oauth: None,
            successful_installs: 0,
            first_install_at: 0,
            support_prompt_shown: false,
            game_path: None,
            launcher: None,
            launch_options: None,
        }
    }
}

fn settings_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("no app data dir")
        .join("settings.json")
}

pub fn migrate_settings(mut s: Settings) -> Settings {
    if s.games.is_none() {
        let mut games: HashMap<String, GameSettings> = HashMap::new();
        if s.game_path.is_some() || s.launcher.is_some() || s.launch_options.is_some() {
            games.insert(
                "pd3".to_string(),
                GameSettings {
                    game_path: s.game_path.clone(),
                    launcher: s.launcher.clone(),
                    launch_options: s.launch_options.clone().unwrap_or_default(),
                    ..GameSettings::default()
                },
            );
        }
        s.games = Some(games);
    }
    s
}

pub fn read_settings(app: &AppHandle) -> Settings {
    let path = settings_path(app);
    if !path.exists() {
        return Settings::default();
    }
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    let mut s: Settings = match serde_json::from_str(&content) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("read_settings: parse failed: {e}; falling back to defaults");
            Settings::default()
        }
    };
    recover_legacy_analytics_consent(&mut s, &content);
    migrate_settings(s)
}

/// Whether settings.json on disk still holds a Nexus sign-in. Unlike read_settings, a file
/// that cannot be read or parsed is an error, since sign-out must not take it as removed.
pub(crate) fn nexus_sign_in_saved(app: &AppHandle) -> Result<bool, String> {
    let path = settings_path(app);
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(false);
    }
    let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    sign_in_in_settings(&content)
}

// Parsed as Settings, not as loose JSON, because update_settings writes defaults over any
// file that does not parse as Settings, and that is the write sign-out is about to make.
fn sign_in_in_settings(content: &str) -> Result<bool, String> {
    let settings: Settings = serde_json::from_str(content).map_err(|e| e.to_string())?;
    Ok(settings.nexus_oauth.is_some())
}

/// analytics_consent_asked is absent (and so defaults to false) in every settings.json
/// written before it existed. Without this recovery, a user who already answered the
/// consent dialog (recorded there as an explicit true or false, not the null that meant
/// "never asked") would be shown it again on their first launch after updating.
pub(crate) fn recover_legacy_analytics_consent(s: &mut Settings, raw_content: &str) {
    if s.analytics_consent_asked {
        return;
    }
    if let Ok(raw) = serde_json::from_str::<serde_json::Value>(raw_content)
        && raw.get("analyticsEnabled").is_some_and(|v| v.is_boolean())
    {
        s.analytics_consent_asked = true;
    }
}

fn write_settings(path: &Path, settings: &Settings) {
    let content = match serde_json::to_vec_pretty(settings) {
        Ok(content) => content,
        Err(e) => {
            log::warn!("write_settings: serialization failed: {e}");
            return;
        }
    };
    match std::fs::read(path) {
        Ok(saved) if saved == content => return,
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => log::warn!("write_settings: reading the current file failed: {e}"),
    }

    if let Some(parent) = path.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        log::warn!("write_settings: create_dir_all {parent:?}: {e}");
    }
    // Write-then-rename so a reader can never see a half-written file: a torn
    // read parses as default settings, and the next save would persist that
    // empty default, wiping every configured game.
    let tmp = path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp, content) {
        log::warn!("write_settings: write failed: {e}");
        return;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        log::warn!("write_settings: rename failed: {e}");
    }
}

static SETTINGS_LOCK: Mutex<()> = Mutex::new(());

/// Serializes every read-modify-write of settings.json. The game picker resolves all
/// games' paths concurrently, and without the lock those writers overwrite each other's
/// just-saved paths, making games flap between installed and not installed.
pub fn update_settings<T>(app: &AppHandle, mutate: impl FnOnce(&mut Settings) -> T) -> T {
    let _guard = SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = read_settings(app);
    let result = mutate(&mut s);
    write_settings(&settings_path(app), &s);
    result
}

pub fn game_settings<'a>(s: &'a Settings, game_id: &str) -> Option<&'a GameSettings> {
    s.games.as_ref()?.get(game_id)
}

/// Factory-resets settings.json to defaults: clears every configured game path,
/// launcher choice, launch options, analytics consent + id, and all other
/// preferences. Does not touch installed mods, game files, or the on-disk caches.
#[tauri::command]
#[specta::specta]
pub fn reset_app_settings(app: AppHandle) {
    update_settings(&app, |s| *s = Settings::default());
}

/// On first launch after the Electron-to-Tauri migration, copy settings.json
/// and mod-index.db from the old Electron userData path to the new Tauri path.
/// Safe to remove once no Electron installs remain in the wild.
pub fn migrate_from_old_identifier(app: &AppHandle) {
    let new_settings = settings_path(app);
    if new_settings.exists() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let Ok(appdata) = std::env::var("APPDATA") else {
            return;
        };
        let old_dir = PathBuf::from(appdata).join("io.github.shulhaoleh.pd3modmanager");
        let new_dir = new_settings.parent().expect("settings.json is in a folder");
        let _ = std::fs::create_dir_all(new_dir);
        if old_dir.join("settings.json").exists() {
            let _ = std::fs::copy(old_dir.join("settings.json"), &new_settings);
        }
        let old_index = old_dir.join("mod-index.db");
        let new_index = new_dir.join("mod-index.db");
        if old_index.exists() && !new_index.exists() {
            let _ = std::fs::copy(old_index, new_index);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let Ok(home) = std::env::var("HOME") else {
            return;
        };
        let old_dir = PathBuf::from(home)
            .join(".config")
            .join("io.github.shulhaoleh.pd3modmanager");
        let new_dir = new_settings.parent().expect("settings.json is in a folder");
        let _ = std::fs::create_dir_all(new_dir);
        if old_dir.join("settings.json").exists() {
            let _ = std::fs::copy(old_dir.join("settings.json"), &new_settings);
        }
        let old_index = old_dir.join("mod-index.db");
        let new_index = new_dir.join("mod-index.db");
        if old_index.exists() && !new_index.exists() {
            let _ = std::fs::copy(old_index, new_index);
        }
    }
}

/// Returns a backwards-compatible flat view of PD3 settings for the renderer. New callers
/// take get_game_settings instead, which is per-game rather than pinned to pd3.
#[tauri::command]
#[specta::specta]
pub fn get_settings(app: AppHandle) -> crate::commands::api::Json {
    let s = read_settings(&app);
    let gs = s.games.as_ref().and_then(|g| g.get("pd3"));
    crate::commands::api::Json(serde_json::json!({
        "gamePath": gs.and_then(|g| g.game_path.as_deref()),
        "launcher": gs.and_then(|g| g.launcher.as_deref()),
        "launchOptions": gs.map(|g| g.launch_options.as_str()),
        "skipFileOpenLogWarning": s.skip_file_open_log_warning,
        "dismissedDepsWarnings": s.dismissed_deps_warnings,
    }))
}

#[tauri::command]
#[specta::specta]
pub fn get_game_settings(app: AppHandle, game_id: String) -> GameSettings {
    let s = read_settings(&app);
    s.games
        .as_ref()
        .and_then(|g| g.get(&game_id))
        .cloned()
        .unwrap_or_default()
}

#[tauri::command]
#[specta::specta]
pub fn set_launch_options(app: AppHandle, game_id: String, launch_options: String) {
    update_settings(&app, |s| {
        s.games
            .get_or_insert_with(HashMap::new)
            .entry(game_id)
            .or_default()
            .launch_options = launch_options;
    });
}

#[tauri::command]
#[specta::specta]
pub fn set_crimeboss_install_mode(app: AppHandle, mode: String) {
    update_settings(&app, |s| {
        s.games
            .get_or_insert_with(HashMap::new)
            .entry("cb".to_string())
            .or_default()
            .crimeboss_install_mode = mode;
    });
}

#[tauri::command]
#[specta::specta]
pub fn set_suppress_crash_reporter(app: AppHandle, game_id: String, suppress: bool) {
    update_settings(&app, |s| {
        s.games
            .get_or_insert_with(HashMap::new)
            .entry(game_id)
            .or_default()
            .suppress_crash_reporter = suppress;
    });
}

#[tauri::command]
#[specta::specta]
pub fn set_skip_fileopenlog_warning(app: AppHandle, skip: bool) {
    update_settings(&app, |s| s.skip_file_open_log_warning = skip);
}

/// Which update file the app reads.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Nightly,
}

pub(crate) fn update_channel(s: &Settings, app_version: &str) -> UpdateChannel {
    let default = if app_version.contains("-nightly.") {
        UpdateChannel::Nightly
    } else {
        UpdateChannel::Stable
    };
    s.update_channel.unwrap_or(default)
}

#[tauri::command]
#[specta::specta]
pub fn get_update_channel(app: AppHandle) -> UpdateChannel {
    update_channel(
        &read_settings(&app),
        &app.package_info().version.to_string(),
    )
}

/// The analytics choice as the renderer needs it. Outdated means the user opted in under an
/// earlier privacy policy and must review the current one before anything is sent.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AnalyticsConsent {
    Unasked,
    Declined,
    Outdated,
    Granted,
}

pub(crate) fn analytics_consent(s: &Settings) -> AnalyticsConsent {
    if !s.analytics_consent_asked {
        return AnalyticsConsent::Unasked;
    }
    if !s.analytics_enabled {
        return AnalyticsConsent::Declined;
    }
    if s.analytics_consent_version < crate::commands::analytics::ANALYTICS_CONSENT_VERSION {
        return AnalyticsConsent::Outdated;
    }
    AnalyticsConsent::Granted
}

#[tauri::command]
#[specta::specta]
pub fn get_analytics_consent(app: AppHandle) -> AnalyticsConsent {
    analytics_consent(&read_settings(&app))
}

/// Records the user's explicit analytics choice. Generates the anonymous install
/// ID lazily on first opt-in, so a user who never enables analytics never gets one.
#[tauri::command]
#[specta::specta]
pub fn set_analytics_consent(app: AppHandle, enabled: bool) {
    let changed = update_settings(&app, |s| {
        let changed = s.analytics_enabled != enabled;
        s.analytics_consent_asked = true;
        s.analytics_enabled = enabled;
        if enabled {
            s.analytics_consent_version = crate::commands::analytics::ANALYTICS_CONSENT_VERSION;
        }
        if enabled && s.analytics_id.is_none() {
            s.analytics_id = Some(uuid::Uuid::new_v4().to_string());
        }
        changed
    });
    if !changed {
        return;
    }
    crate::commands::analytics::reset_activity();
    if enabled {
        crate::commands::analytics::track(&app, "consent_granted", serde_json::json!({}));
    }
}

/// Returns the persisted anonymous analytics ID, generating and persisting one if absent.
/// Used by the analytics sender. The ID never leaves the device unless the user has
/// enabled analytics.
pub(crate) fn ensure_analytics_id(app: &AppHandle) -> String {
    if let Some(id) = read_settings(app).analytics_id {
        return id;
    }
    update_settings(app, |s| {
        s.analytics_id
            .get_or_insert_with(|| uuid::Uuid::new_v4().to_string())
            .clone()
    })
}

const SUPPORT_PROMPT_MIN_INSTALLS: u64 = 10;
const SUPPORT_PROMPT_MIN_AGE_MS: u64 = 7 * 24 * 60 * 60 * 1000;

pub(crate) fn support_prompt_eligible(installs: u64, first_install_at: u64, now_ms: u64) -> bool {
    installs >= SUPPORT_PROMPT_MIN_INSTALLS
        && now_ms.saturating_sub(first_install_at) >= SUPPORT_PROMPT_MIN_AGE_MS
}

/// Counts a successful mod install toward the one-time "star us on GitHub" prompt. When
/// the milestone is reached in a clean session, the shown flag is persisted before the
/// renderer displays anything (write-on-show), so the prompt can never fire twice while
/// settings.json survives.
#[tauri::command]
#[specta::specta]
pub fn record_successful_install(app: AppHandle, clean_session: bool) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let show_prompt = update_settings(&app, |s| {
        if s.support_prompt_shown {
            return false;
        }
        if s.first_install_at == 0 {
            s.first_install_at = now;
        }
        let first = s.first_install_at;
        s.successful_installs += 1;
        let count = s.successful_installs;
        if clean_session && support_prompt_eligible(count, first, now) {
            s.support_prompt_shown = true;
            return true;
        }
        false
    });
    if show_prompt {
        let _ = app.emit("support-prompt:eligible", ());
    }
}

#[tauri::command]
#[specta::specta]
pub fn dismiss_deps_warning(app: AppHandle, mod_id: i32) {
    update_settings(&app, |s| {
        if !s.dismissed_deps_warnings.contains(&mod_id) {
            s.dismissed_deps_warnings.push(mod_id);
        }
    });
}

/// Records which mod page installed a loader for a game, or forgets the previous one when the
/// install had no page behind it.
///
/// A dropped archive replaces the files without saying where they came from, so keeping the
/// previous record would attribute someone else's release to a page it never came from. Only
/// ever called once the files are in place.
pub fn record_loader_install(
    app: &AppHandle,
    game_id: &str,
    loader_id: &str,
    record: Option<LoaderInstall>,
) {
    update_settings(app, |s| {
        let loaders = &mut s
            .games
            .get_or_insert_with(HashMap::new)
            .entry(game_id.to_string())
            .or_default()
            .loaders;
        match record {
            Some(record) => loaders.insert(loader_id.to_string(), record),
            None => loaders.remove(loader_id),
        };
    });
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
