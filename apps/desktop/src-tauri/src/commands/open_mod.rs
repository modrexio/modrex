// Handles modrex://mod links, which the "Open in Modrex" badge on modrex.net/open hands to
// the app. A link only opens a mod page, never installs, so anyone can craft one safely.
// Shapes: modrex://mod/modworkshop/<mod_id> and modrex://mod/nexus/<game_id>/<mod_id>.
// ModWorkshop ids are unique across that site, Nexus ids only within one game, so only a
// Nexus link names a Modrex game. apps/site/src/lib/mod-badge.ts builds the same links.

use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

use crate::commands::api::{WorkshopLookupError, get_json, user_agent};
use crate::commands::domain::{ModDetail, parse_mod_detail};
use crate::commands::sources::{game_id_for_native, native_id};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ModSource {
    Modworkshop,
    Nexus,
}

/// A mod page the renderer opens, in the game it belongs to.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenModRequest {
    pub game_id: String,
    pub source: ModSource,
    pub mod_id: u32,
    /// The ModWorkshop detail fetched to find the mod's game, so the page does not fetch it
    /// again. Nexus links name their game and arrive without one.
    pub detail: Option<Box<ModDetail>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OpenModFailure {
    Invalid,
    NotFound,
    UnsupportedGame,
    Unreachable,
    /// ModWorkshop answered with something this build cannot read.
    Unreadable,
}

/// What the renderer does with a link: open its page, or tell the user why it cannot.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OpenModEvent {
    Open {
        request: OpenModRequest,
    },
    Failed {
        reason: OpenModFailure,
        /// The mod's own page, when the link named one.
        page: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModLink {
    Modworkshop { mod_id: u32 },
    Nexus { game_id: String, mod_id: u32 },
}

pub fn parse_open_mod_url(url: &tauri::Url) -> Result<ModLink, String> {
    if url.scheme() != "modrex" || url.host_str() != Some("mod") {
        return Err(format!("not a mod link: {url}"));
    }
    let segments: Vec<&str> = url
        .path_segments()
        .map(|segments| segments.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    match segments[..] {
        ["modworkshop", mod_id] => Ok(ModLink::Modworkshop {
            mod_id: parse_mod_id(mod_id)?,
        }),
        ["nexus", game_id, mod_id] => {
            // None both for a game this build does not know and for one Nexus does not serve.
            if native_id("nexus", game_id).is_none() {
                return Err(format!(
                    "mod link names '{game_id}', which nexus does not serve here"
                ));
            }
            Ok(ModLink::Nexus {
                game_id: game_id.to_string(),
                mod_id: parse_mod_id(mod_id)?,
            })
        }
        _ => Err(format!(
            "mod link needs modworkshop/<mod> or nexus/<game>/<mod>: {url}"
        )),
    }
}

fn parse_mod_id(mod_id: &str) -> Result<u32, String> {
    mod_id
        .parse::<u32>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("mod link has an invalid mod id '{mod_id}'"))
}

// A link that launched Modrex arrives before the renderer listens, and Tauri drops events
// nobody is listening for, so the newest one waits here. ModWorkshop links finish their
// lookup out of order, so each link takes a number when it arrives and only the newest
// arrival is delivered. Otherwise a slow lookup would replace the page of a later click.
struct LinkQueue {
    renderer_listening: bool,
    pending: Option<OpenModEvent>,
    latest: u64,
}

impl LinkQueue {
    const fn new() -> Self {
        Self {
            renderer_listening: false,
            pending: None,
            latest: 0,
        }
    }

    fn arrive(&mut self) -> u64 {
        self.latest += 1;
        self.latest
    }

    /// The event to emit now, or None when it waits for the renderer or a newer link
    /// replaced it.
    fn settle(&mut self, arrival: u64, event: OpenModEvent) -> Option<OpenModEvent> {
        if arrival != self.latest {
            return None;
        }
        if !self.renderer_listening {
            self.pending = Some(event);
            return None;
        }
        Some(event)
    }

    fn take(&mut self) -> Option<OpenModEvent> {
        self.renderer_listening = true;
        self.pending.take()
    }
}

static LINKS: Mutex<LinkQueue> = Mutex::new(LinkQueue::new());

/// Hands the renderer a link that arrived before it listened. Call it only after the
/// open-mod listener is registered. Later links arrive as that event.
#[tauri::command]
#[specta::specta]
pub fn take_early_open_mod() -> Option<OpenModEvent> {
    LINKS.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn spawn_handle_open_mod_url(app: &AppHandle, url: &tauri::Url) {
    let arrival = LINKS.lock().unwrap_or_else(|e| e.into_inner()).arrive();
    let link = match parse_open_mod_url(url) {
        Ok(link) => link,
        Err(error) => {
            deliver(app, arrival, failed(OpenModFailure::Invalid, None, &error));
            return;
        }
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let event = match link {
            ModLink::Nexus { game_id, mod_id } => OpenModEvent::Open {
                request: OpenModRequest {
                    game_id,
                    source: ModSource::Nexus,
                    mod_id,
                    detail: None,
                },
            },
            ModLink::Modworkshop { mod_id } => workshop_event(&app, mod_id).await,
        };
        deliver(&app, arrival, event);
    });
}

// The mod's own game decides which workspace opens it, and so which game's folders an
// install from that page writes to.
async fn workshop_event(app: &AppHandle, mod_id: u32) -> OpenModEvent {
    let page = Some(format!("https://modworkshop.net/mod/{mod_id}"));
    let value = match get_json(&user_agent(app), &format!("/mods/{mod_id}"), vec![]).await {
        Ok(value) => value,
        Err(WorkshopLookupError::Unavailable(error)) => {
            return failed(OpenModFailure::NotFound, page, &error);
        }
        Err(WorkshopLookupError::Failed(error)) => {
            return failed(OpenModFailure::Unreachable, page, &error);
        }
    };
    let game_id = match workshop_owner(&value, mod_id) {
        Ok(game_id) => game_id,
        Err((reason, error)) => return failed(reason, page, &error),
    };
    match parse_mod_detail(value) {
        Ok(detail) => OpenModEvent::Open {
            request: OpenModRequest {
                game_id: game_id.to_string(),
                source: ModSource::Modworkshop,
                mod_id,
                detail: Some(Box::new(detail)),
            },
        },
        Err(error) => failed(OpenModFailure::Unreadable, page, &error),
    }
}

/// The Modrex game a ModWorkshop /mods/{id} response belongs to.
fn workshop_owner(
    detail: &serde_json::Value,
    mod_id: u32,
) -> Result<&'static str, (OpenModFailure, String)> {
    let workshop_game = detail["game_id"].as_u64().ok_or_else(|| {
        (
            OpenModFailure::Unreadable,
            format!("ModWorkshop mod {mod_id} has no game id"),
        )
    })?;
    game_id_for_native("modworkshop", &workshop_game.to_string()).ok_or_else(|| {
        (
            OpenModFailure::UnsupportedGame,
            format!("ModWorkshop mod {mod_id} belongs to game {workshop_game}, which Modrex does not support"),
        )
    })
}

fn failed(reason: OpenModFailure, page: Option<String>, error: &str) -> OpenModEvent {
    log::warn!("open mod link failed: {error}");
    OpenModEvent::Failed { reason, page }
}

fn deliver(app: &AppHandle, arrival: u64, event: OpenModEvent) {
    if let OpenModEvent::Open { request } = &event {
        log::info!(
            "opening {:?} mod {} in {}",
            request.source,
            request.mod_id,
            request.game_id
        );
    }
    let mut links = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(event) = links.settle(arrival, event) else {
        return;
    };
    if let Err(error) = app.emit("open-mod", event) {
        log::warn!("open mod notification failed: {error}");
    }
}

#[cfg(test)]
#[path = "open_mod_tests.rs"]
mod tests;
