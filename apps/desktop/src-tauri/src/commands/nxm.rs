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

#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NxmInstallFailure {
    game_id: Option<String>,
    mod_id: Option<u32>,
    file_id: Option<u32>,
    message: String,
}

// Tauri delivers an event only to listeners already registered, and a link that launched
// Modrex can fail before the renderer has registered one. Failures wait here until the
// renderer, listening by then, takes them. The flag flips under the same lock, so a
// failure is either queued before the take or emitted after it, never lost between.
struct EarlyFailures {
    renderer_listening: bool,
    queued: Vec<NxmInstallFailure>,
}

static EARLY_FAILURES: Mutex<EarlyFailures> = Mutex::new(EarlyFailures {
    renderer_listening: false,
    queued: Vec::new(),
});

/// Hands the renderer the failures that happened before it listened. Call it only after
/// the nxm:install-failed listener is registered; later failures arrive as that event.
#[tauri::command]
#[specta::specta]
pub fn take_early_nxm_failures() -> Vec<NxmInstallFailure> {
    EARLY_FAILURES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

impl EarlyFailures {
    /// The failure back when the renderer is listening and it must be emitted.
    fn queue_until_listening(&mut self, failure: NxmInstallFailure) -> Option<NxmInstallFailure> {
        if self.renderer_listening {
            return Some(failure);
        }
        self.queued.push(failure);
        None
    }

    fn take(&mut self) -> Vec<NxmInstallFailure> {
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

    let pairs: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
    let key = pairs.get("key").cloned().ok_or("nxm: missing key param")?;
    let expires = pairs
        .get("expires")
        .cloned()
        .ok_or("nxm: missing expires param")?;

    Ok(NxmLink {
        game_id,
        mod_id,
        file_id,
        key,
        expires,
    })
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

// The published filename decides whether a loose INI is Engine.ini. CDN names can be opaque.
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

async fn download_from_mirrors(
    app: &AppHandle,
    uris: &[&str],
    ext: &str,
    download_id: &str,
    game_id: &str,
) -> Result<std::path::PathBuf, String> {
    let mut last_error = String::from("nxm: no download URI in resolved link");
    for (index, uri) in uris.iter().enumerate() {
        match download_file(app, uri, ext, download_id, Some(game_id)).await {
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

async fn resolve_file(
    app: &AppHandle,
    link: &NxmLink,
    uri: &str,
) -> Result<(String, String, serde_json::Value), String> {
    let file_info = nexus_get_file(app, &link.game_id, link.mod_id, link.file_id).await?;
    let (name, ext) = file_info["file_name"]
        .as_str()
        .and_then(named_file)
        .or_else(|| file_from_uri(uri))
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
        let parsed = parse_nxm_url(&url);
        let link = parsed.as_ref().ok();
        let result = match &parsed {
            Ok(link) => handle_nxm_link(&app, link).await,
            Err(error) => Err(error.clone()),
        };
        if let Err(message) = result {
            log::warn!("nxm handoff failed: {message}");
            report_failure(
                &app,
                NxmInstallFailure {
                    game_id: link.map(|link| link.game_id.clone()),
                    mod_id: link.map(|link| link.mod_id),
                    file_id: link.map(|link| link.file_id),
                    message,
                },
            );
        }
    });
}

async fn handle_nxm_link(app: &AppHandle, link: &NxmLink) -> Result<(), String> {
    // Fired before any network work so the card leaves its idle state the moment
    // the handoff lands, not seconds later when download bytes start flowing.
    let _ = app.emit(
        "nxm:install-started",
        serde_json::json!({
            "gameId": link.game_id,
            "modId": link.mod_id,
            "fileId": link.file_id,
        }),
    );

    // Checked before any network work so a misconfigured game fails fast and
    // never leaves an orphaned temp download.
    let settings = read_settings(app);
    let game_path = game_settings(&settings, &link.game_id)
        .and_then(|gs| gs.game_path.clone())
        .ok_or_else(|| format!("nxm: no game path configured for '{}'", link.game_id))?;

    // Independent requests, and the rate limiter's burst covers both at once.
    let (mod_info, resolved) = futures::join!(
        nexus_get_mod(app.clone(), link.game_id.clone(), link.mod_id),
        nexus_get_download_link(
            app.clone(),
            link.game_id.clone(),
            link.mod_id,
            link.file_id,
            Some(link.key.clone()),
            Some(link.expires.clone()),
        )
    );
    let mod_info = mod_info?;
    let resolved = resolved?;

    let mod_name = mod_info["name"]
        .as_str()
        .ok_or("nxm: mod info missing name")?
        .to_string();
    let mod_author = mod_info["author"].as_str().map(|s| s.to_string());
    let thumbnail_url = mod_info["picture_url"].as_str().map(|s| s.to_string());

    let uris = download_uris(&resolved);
    let uri = *uris
        .first()
        .ok_or("nxm: no download URI in resolved link")?;
    let (source_name, ext, file_info) = resolve_file(app, link, uri).await?;
    let mod_version = crate::commands::domain::nexus_installed_file_version(
        &file_info,
        mod_info["version"].as_str().unwrap_or(""),
    );

    // nxm-prefixed so it never collides with the app's other download-id conventions.
    // Carries the game so the renderer can scope progress to it.
    let download_id = format!("nxm:{}:{}:{}", link.game_id, link.mod_id, link.file_id);
    let dest = download_from_mirrors(app, &uris, &ext, &download_id, &link.game_id).await?;

    let outcome = install_nexus_download(
        app,
        &link.game_id,
        &game_path,
        dest,
        NexusInstallMeta {
            mod_id: link.mod_id,
            file_id: link.file_id,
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
                link.mod_id,
                link.file_id
            );
            return emit_install_complete(
                app,
                &link.game_id,
                link.mod_id,
                i64::from(link.file_id),
                &mod_name,
            );
        }
        NexusInstallOutcome::NeedsResourceReview(handle) => handle,
    };
    log::info!(
        "nxm download needs a resource review: mod {} file {} ({mod_name})",
        link.mod_id,
        link.file_id
    );
    // Nothing is installed yet. The completion is sent by whichever review command actually
    // installs something, so the handle is all the renderer needs to open the review.
    let emitted = app.emit(
        "nxm:resource-review",
        serde_json::json!({
            "gameId": link.game_id,
            "modId": link.mod_id,
            "fileId": link.file_id,
            "reviewHandle": review_handle,
        }),
    );
    if let Err(e) = emitted {
        cancel_resource_review(app.clone(), review_handle);
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(test)]
#[path = "nxm_tests.rs"]
mod tests;
