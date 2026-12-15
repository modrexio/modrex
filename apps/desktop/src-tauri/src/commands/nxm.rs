// Handles nxm:// links, the free-tier download handoff. See the comment on
// nexus.rs's nexus_get_download_link for why this path exists at all.
// Shape: nxm://<domain>/mods/<mod_id>/files/<file_id>?key=...&expires=...

use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

use crate::commands::download::download_file;
use crate::commands::mods::{
    cancel_resource_review, install_nexus_download, NexusInstallMeta, NexusInstallOutcome,
};
use crate::commands::nexus::{
    game_id_for_domain, nexus_get_download_link, nexus_get_file, nexus_get_mod,
};
use crate::commands::settings::{game_settings, read_settings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NxmLink {
    pub game_id: String,
    pub mod_id: u32,
    pub file_id: u32,
    pub key: String,
    pub expires: String,
}

/// One file on Nexus, as every download path names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NexusFile {
    pub game_id: String,
    pub mod_id: u32,
    pub file_id: u32,
}

impl NxmLink {
    fn file(&self) -> NexusFile {
        NexusFile {
            game_id: self.game_id.clone(),
            mod_id: self.mod_id,
            file_id: self.file_id,
        }
    }
}

#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NxmInstallFailure {
    game_id: Option<String>,
    mod_id: Option<u32>,
    file_id: Option<u32>,
    message: String,
    // The link itself was unusable, so no download began. Only a row still waiting for
    // the website can own this failure, never an install of the same file already running.
    link_rejected: bool,
}

/// A Nexus download staged for a resource review, which installs nothing until reviewed.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NxmResourceReview {
    game_id: String,
    mod_id: u32,
    file_id: u32,
    review_handle: String,
}

// Tauri delivers an event only to listeners already registered, and a link that launched
// Modrex can fail or reach its review before the renderer has registered one. Events wait
// here until the renderer, listening by then, takes them. The flag flips under the same
// lock, so an event is either queued before the take or emitted after it, never lost.
struct EarlyFailures<T = NxmInstallFailure> {
    renderer_listening: bool,
    queued: Vec<T>,
}

static EARLY_FAILURES: Mutex<EarlyFailures> = Mutex::new(EarlyFailures {
    renderer_listening: false,
    queued: Vec::new(),
});

static EARLY_REVIEWS: Mutex<EarlyFailures<NxmResourceReview>> = Mutex::new(EarlyFailures {
    renderer_listening: false,
    queued: Vec::new(),
});

// The files with a download or install running. A website link and a Premium direct
// download can both name one file at once, and the renderer follows one install per file,
// so a second run would finish or fail that row while the first still works.
static RUNNING: Mutex<Vec<NexusFile>> = Mutex::new(Vec::new());

/// A file's place in RUNNING, given up when dropped.
struct RunningFile(NexusFile);

impl RunningFile {
    /// None when the file is already downloading, installing or waiting on its review.
    fn claim_for_install(app: &AppHandle, file: &NexusFile) -> Option<Self> {
        let claim = Self::claim(file)?;
        let reviewing =
            crate::commands::mods::nexus_review_open(app, &file.game_id, file.mod_id, file.file_id);
        (!reviewing).then_some(claim)
    }

    fn claim(file: &NexusFile) -> Option<Self> {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if running.contains(file) {
            return None;
        }
        running.push(file.clone());
        Some(Self(file.clone()))
    }
}

impl Drop for RunningFile {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        running.retain(|file| file != &self.0);
    }
}

/// Hands the renderer the reviews that were staged before it listened. Call it only after
/// the nxm:resource-review listener is registered. Later reviews arrive as that event.
#[tauri::command]
#[specta::specta]
pub fn take_early_nxm_reviews() -> Vec<NxmResourceReview> {
    EARLY_REVIEWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

/// Hands the renderer the failures that happened before it listened. Call it only after
/// the nxm:install-failed listener is registered. Later failures arrive as that event.
#[tauri::command]
#[specta::specta]
pub fn take_early_nxm_failures() -> Vec<NxmInstallFailure> {
    EARLY_FAILURES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

impl<T> EarlyFailures<T> {
    /// The event back when the renderer is listening and it must be emitted.
    fn queue_until_listening(&mut self, event: T) -> Option<T> {
        if self.renderer_listening {
            return Some(event);
        }
        self.queued.push(event);
        None
    }

    fn take(&mut self) -> Vec<T> {
        self.renderer_listening = true;
        std::mem::take(&mut self.queued)
    }
}

fn report_failure(app: &AppHandle, failure: NxmInstallFailure) {
    let mut early = EARLY_FAILURES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(failure) = early.queue_until_listening(failure) else {
        return;
    };
    if let Err(error) = app.emit("nxm:install-failed", failure) {
        log::warn!("nxm failure notification failed: {error}");
    }
}

pub fn parse_nxm_url(url: &str) -> Result<NxmLink, String> {
    let (file, parsed) = parse_nxm_target(url)?;
    let pairs: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
    let key = pairs.get("key").cloned().ok_or("nxm: missing key param")?;
    let expires = pairs
        .get("expires")
        .cloned()
        .ok_or("nxm: missing expires param")?;

    Ok(NxmLink {
        game_id: file.game_id,
        mod_id: file.mod_id,
        file_id: file.file_id,
        key,
        expires,
    })
}

// The file a link names, read apart from its key so a link that fails only on its key
// still reaches the install row that is waiting for that file.
fn parse_nxm_target(url: &str) -> Result<(NexusFile, reqwest::Url), String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("nxm: invalid url: {e}"))?;
    if parsed.scheme() != "nxm" {
        return Err(format!("nxm: unexpected scheme '{}'", parsed.scheme()));
    }
    // nxm is not a special scheme, so url leaves the host case as-is unlike http(s).
    let domain = parsed
        .host_str()
        .ok_or("nxm: missing game domain")?
        .to_lowercase();
    let game_id = game_id_for_domain(&domain)?.to_string();

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.collect())
        .unwrap_or_default();
    let ["mods", mod_id, "files", file_id] = segments.as_slice() else {
        return Err(format!("nxm: unexpected path shape '{}'", parsed.path()));
    };
    let mod_id: u32 = mod_id
        .parse()
        .map_err(|_| format!("nxm: bad mod id '{mod_id}'"))?;
    let file_id: u32 = file_id
        .parse()
        .map_err(|_| format!("nxm: bad file id '{file_id}'"))?;
    let file = NexusFile {
        game_id,
        mod_id,
        file_id,
    };
    Ok((file, parsed))
}

fn extension_from_name(name: &str) -> Option<String> {
    std::path::Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_string())
}

/// A file name and its extension, from the last component only so a name carrying a path
/// can never name a location.
fn named_file(name: &str) -> Option<(String, String)> {
    let name = name.rsplit(['/', '\\']).next()?;
    extension_from_name(name).map(|ext| (name.to_string(), ext))
}

fn file_from_uri(uri: &str) -> Option<(String, String)> {
    let parsed = reqwest::Url::parse(uri).ok()?;
    let segment = parsed.path_segments()?.next_back()?;
    named_file(
        &percent_encoding::percent_decode_str(segment)
            .decode_utf8()
            .ok()?,
    )
}

// download_link.json lists one entry per CDN mirror, the preferred one first. Every
// entry is a working source for the same file, so one bad mirror is not a failed download.
pub(crate) fn download_uris(resolved: &serde_json::Value) -> Vec<&str> {
    resolved
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|mirror| mirror.get("URI").and_then(|uri| uri.as_str()))
        .collect()
}

async fn download_from_mirrors<'a, F>(
    uris: &[&'a str],
    mut download: impl FnMut(&'a str) -> F,
) -> Result<std::path::PathBuf, String>
where
    F: std::future::Future<Output = Result<std::path::PathBuf, String>>,
{
    let mut last_error = String::from("nxm: no download URI in resolved link");
    for (index, uri) in uris.iter().enumerate() {
        match download(uri).await {
            Ok(dest) => return Ok(dest),
            Err(error) => {
                log::warn!(
                    "nxm download from mirror {} of {} failed: {error}",
                    index + 1,
                    uris.len()
                );
                last_error = error;
            }
        }
    }
    Err(last_error)
}

// The published filename decides whether a loose INI is Engine.ini. CDN names can be
// opaque, and any mirror can be the one whose path carries the real name.
pub(crate) fn published_name(
    file_info: &serde_json::Value,
    uris: &[&str],
) -> Option<(String, String)> {
    file_info["file_name"]
        .as_str()
        .and_then(named_file)
        .or_else(|| uris.iter().find_map(|uri| file_from_uri(uri)))
}

async fn resolve_file(
    app: &AppHandle,
    file: &NexusFile,
    uris: &[&str],
) -> Result<(String, String, serde_json::Value), String> {
    let file_info = nexus_get_file(app, &file.game_id, file.mod_id, file.file_id).await?;
    let (name, ext) = published_name(&file_info, uris)
        .ok_or_else(|| "nxm: could not determine file type from URI or file details".to_string())?;
    Ok((name, ext, file_info))
}

/// Reports a Nexus download as installed. Sent only once its files are in place, so a page
/// waiting on the download never shows it installed early.
pub(crate) fn emit_install_complete(
    app: &AppHandle,
    game_id: &str,
    mod_id: u32,
    file_id: i64,
    name: &str,
) -> Result<(), String> {
    app.emit(
        "nxm:install-complete",
        serde_json::json!({
            "gameId": game_id,
            "modId": mod_id,
            "fileId": file_id,
            "name": name,
        }),
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn emit_review_closed(
    app: &AppHandle,
    game_id: &str,
    mod_id: u32,
    file_id: i64,
) -> Result<(), String> {
    app.emit(
        "nxm:review-closed",
        serde_json::json!({ "gameId": game_id, "modId": mod_id, "fileId": file_id }),
    )
    .map_err(|error| error.to_string())
}

pub fn spawn_handle_nxm_url(app: &AppHandle, url: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let link = match read_link(&url) {
            Ok(link) => link,
            Err(failure) => {
                log::warn!("nxm handoff failed: {}", failure.message);
                report_failure(&app, failure);
                return;
            }
        };
        if let Err(message) = handle_nxm_link(&app, &link).await {
            report_handoff_failure(&app, Some(&link.file()), false, message);
        }
    });
}

// A link that does not parse never starts a download. Its failure still names the file
// when the path does, so the row waiting for that file shows it.
fn read_link(url: &str) -> Result<NxmLink, NxmInstallFailure> {
    parse_nxm_url(url).map_err(|message| {
        let file = parse_nxm_target(url).ok().map(|(file, _)| file);
        handoff_failure(file.as_ref(), true, message)
    })
}

fn handoff_failure(
    file: Option<&NexusFile>,
    link_rejected: bool,
    message: String,
) -> NxmInstallFailure {
    NxmInstallFailure {
        game_id: file.map(|file| file.game_id.clone()),
        mod_id: file.map(|file| file.mod_id),
        file_id: file.map(|file| file.file_id),
        message,
        link_rejected,
    }
}

fn report_handoff_failure(
    app: &AppHandle,
    file: Option<&NexusFile>,
    link_rejected: bool,
    message: String,
) {
    log::warn!("nxm handoff failed: {message}");
    report_failure(app, handoff_failure(file, link_rejected, message));
}

fn emit_install_started(app: &AppHandle, file: &NexusFile) {
    // Fired before any network work so the card leaves its idle state the moment
    // the handoff lands, not seconds later when download bytes start flowing.
    if let Err(error) = app.emit(
        "nxm:install-started",
        serde_json::json!({
            "gameId": file.game_id,
            "modId": file.mod_id,
            "fileId": file.file_id,
        }),
    ) {
        log::warn!("nxm install-started notification failed: {error}");
    }
}

// Checked before any network work so a misconfigured game fails fast and never leaves an
// orphaned temp download.
fn configured_game_path(app: &AppHandle, game_id: &str) -> Result<String, String> {
    let settings = read_settings(app);
    game_settings(&settings, game_id)
        .and_then(|gs| gs.game_path.clone())
        .ok_or_else(|| format!("nxm: no game path configured for '{game_id}'"))
}

async fn handle_nxm_link(app: &AppHandle, link: &NxmLink) -> Result<(), String> {
    let file = link.file();
    let Some(_running) = RunningFile::claim_for_install(app, &file) else {
        log::info!("nxm link for a file already being installed, leaving it to that install");
        return Ok(());
    };
    emit_install_started(app, &file);
    let game_path = configured_game_path(app, &file.game_id)?;
    let resolved = nexus_get_download_link(
        app.clone(),
        file.game_id.clone(),
        file.mod_id,
        file.file_id,
        Some(link.key.clone()),
        Some(link.expires.clone()),
    )
    .await?;
    install_resolved(app, &file, &game_path, resolved).await
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DirectDownload {
    Started,
    NeedsWebsite,
}

/// Downloads a Nexus file without the website handoff, which Nexus allows only for
/// Premium accounts. NeedsWebsite means Nexus refused the keyless link, and the caller
/// falls back to the Mod Manager Download button. Started reports the rest of the install
/// through the same nxm events as a website handoff.
#[tauri::command]
#[specta::specta]
pub async fn nexus_install_direct(
    app: AppHandle,
    game_id: String,
    mod_id: u32,
    file_id: u32,
) -> Result<DirectDownload, String> {
    let file = NexusFile {
        game_id,
        mod_id,
        file_id,
    };
    let Some(running) = RunningFile::claim_for_install(&app, &file) else {
        return Ok(DirectDownload::Started);
    };
    let game_path = configured_game_path(&app, &file.game_id)?;
    let resolved = match nexus_get_download_link(
        app.clone(),
        file.game_id.clone(),
        file.mod_id,
        file.file_id,
        None,
        None,
    )
    .await
    {
        Ok(resolved) => resolved,
        Err(error) if is_premium_refusal(&error) => return Ok(DirectDownload::NeedsWebsite),
        Err(error) => return Err(error),
    };
    emit_install_started(&app, &file);
    tauri::async_runtime::spawn(async move {
        let _running = running;
        if let Err(message) = install_resolved(&app, &file, &game_path, resolved).await {
            report_handoff_failure(&app, Some(&file), false, message);
        }
    });
    Ok(DirectDownload::Started)
}

// nexus.rs's response_json reports every 403 with this prefix and drops the body. The
// reason is not needed: a free account, a lapsed Premium and a restricted file all
// belong on the website, which either hands back an nxm link or shows Nexus's reason.
pub(crate) fn is_premium_refusal(error: &str) -> bool {
    error.starts_with("nexus: 403")
}

async fn install_resolved(
    app: &AppHandle,
    file: &NexusFile,
    game_path: &str,
    resolved: serde_json::Value,
) -> Result<(), String> {
    let mod_info = nexus_get_mod(app.clone(), file.game_id.clone(), file.mod_id).await?;
    let mod_name = mod_info["name"]
        .as_str()
        .ok_or("nxm: mod info missing name")?
        .to_string();
    let mod_author = mod_info["author"].as_str().map(|s| s.to_string());
    let thumbnail_url = mod_info["picture_url"].as_str().map(|s| s.to_string());

    let uris = download_uris(&resolved);
    if uris.is_empty() {
        return Err("nxm: no download URI in resolved link".to_string());
    }
    let (source_name, ext, file_info) = resolve_file(app, file, &uris).await?;
    let mod_version = crate::commands::domain::nexus_installed_file_version(
        &file_info,
        mod_info["version"].as_str().unwrap_or(""),
    );

    // nxm-prefixed so it never collides with the app's other download-id conventions.
    // Carries the game so the renderer can scope progress to it.
    let download_id = format!("nxm:{}:{}:{}", file.game_id, file.mod_id, file.file_id);
    let dest = download_from_mirrors(&uris, |uri| {
        download_file(app, uri, &ext, &download_id, Some(&file.game_id))
    })
    .await?;

    let outcome = install_nexus_download(
        app,
        &file.game_id,
        game_path,
        dest,
        NexusInstallMeta {
            mod_id: file.mod_id,
            file_id: file.file_id,
            name: mod_name.clone(),
            version: mod_version,
            author: mod_author,
            thumbnail_url,
            file_type: ext,
            source_name,
        },
    )
    .await?;

    let review_handle = match outcome {
        NexusInstallOutcome::Installed => {
            log::info!(
                "nxm install complete: mod {} file {} ({mod_name})",
                file.mod_id,
                file.file_id
            );
            return emit_install_complete(
                app,
                &file.game_id,
                file.mod_id,
                i64::from(file.file_id),
                &mod_name,
            );
        }
        NexusInstallOutcome::NeedsResourceReview(handle) => handle,
    };
    log::info!(
        "nxm download needs a resource review: mod {} file {} ({mod_name})",
        file.mod_id,
        file.file_id
    );
    // Nothing is installed yet. The completion is sent by whichever review command actually
    // installs something, so the handle is all the renderer needs to open the review.
    let review = NxmResourceReview {
        game_id: file.game_id.clone(),
        mod_id: file.mod_id,
        file_id: file.file_id,
        review_handle: review_handle.clone(),
    };
    let mut early = EARLY_REVIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(review) = early.queue_until_listening(review) else {
        return Ok(());
    };
    let emitted = app.emit("nxm:resource-review", review);
    drop(early);
    if let Err(e) = emitted {
        cancel_resource_review(app.clone(), review_handle);
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(test)]
#[path = "nxm_tests.rs"]
mod tests;
