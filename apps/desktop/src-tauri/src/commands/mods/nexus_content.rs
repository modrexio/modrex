// Selects which shape of Nexus content query a mod needs, branching on ModUnit rather than
// on game. The two engine families need genuinely different discriminators, and collapsing
// them into one generic matcher would silently produce the wrong query for half of Modrex's
// games. The actual network call lives in commands::nexus, and this module only decides
// what to ask.

use super::engine::{ModUnit, ScanTarget};
use super::identity::IdentityEvidence;
use super::naming::{derive_content_segment, recover_published_filename};
use super::paths::{active_mod_path, disabled_mod_path};
use super::state::get_folder_path;
use super::types::{InstalledMod, ModFolder};
use crate::commands::nexus::{self, NexusContentQuery};
use tauri::AppHandle;

/// Builds the Nexus content query for an installed mod, or None when nothing usable
/// can be derived (a Directory-unit mod with no folder segment, or a File-unit mod
/// whose on-disk byte size is not yet known).
pub(crate) fn nexus_content_query_for(
    unit: &ModUnit,
    on_disk_filename: &str,
    file_size: Option<i64>,
) -> Option<NexusContentQuery> {
    match unit {
        ModUnit::File {
            disabled_suffix, ..
        } => {
            let file_name = recover_published_filename(on_disk_filename, disabled_suffix);
            Some(NexusContentQuery::FileNameAndSize {
                file_name,
                file_size: file_size?,
            })
        }
        // A bundle is only ever recorded by an install, which already knows its source.
        ModUnit::Bundle { .. } => None,
        ModUnit::Directory { .. } => {
            let segment = derive_content_segment(on_disk_filename)?.to_string();
            Some(NexusContentQuery::FolderSegment { segment })
        }
    }
}

/// What attempting Nexus content identification for one installed mod produced.
#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum NexusContentIdentifyOutcome {
    /// Already identified, already carrying a permanent miss, or nothing queryable could
    /// be derived (no folder segment, or the file could not be found on disk). Nothing was
    /// attempted, so nothing was recorded.
    Skipped,
    NotFound,
    Ambiguous,
    Identified,
}

/// The content query for one installed, unidentified mod, or None when it is already
/// identified, already carries a permanent miss, or nothing queryable can be derived (no
/// folder segment, or the file is not on disk). It reads only local files, so the caller
/// runs it under the game's state lock and asks Nexus after releasing it.
pub(crate) async fn content_query(
    game_path: &str,
    folders: &[ModFolder],
    target: &ScanTarget,
    m: &InstalledMod,
) -> Result<Option<NexusContentQuery>, String> {
    if m.remote_id.is_some() || m.nexus_content_missed == Some(true) {
        return Ok(None);
    }

    let rel = get_folder_path(folders, m.folder_id.as_deref());
    let active = active_mod_path(game_path, &m.filename, rel.as_deref(), target);
    let disabled = disabled_mod_path(game_path, &m.filename, rel.as_deref(), target);
    let path = if active.exists() {
        active
    } else if disabled.exists() {
        disabled
    } else {
        return Ok(None);
    };

    let file_size = match &target.unit {
        ModUnit::File { .. } => Some(
            tokio::fs::metadata(&path)
                .await
                .map_err(|e| e.to_string())?
                .len() as i64,
        ),
        ModUnit::Directory { .. } | ModUnit::Bundle { .. } => None,
    };
    Ok(nexus_content_query_for(
        &target.unit,
        &m.filename,
        file_size,
    ))
}

/// What Nexus's content index answered for one query.
pub(crate) enum ContentMatch {
    None,
    Several,
    One {
        mod_id: u32,
        detail: Box<crate::commands::domain::ModDetail>,
    },
}

/// Asks Nexus which mod a content query belongs to. Rate limits can hold this for a
/// minute, which is why it never runs under a state lock.
pub(crate) async fn look_up_content(
    app: &AppHandle,
    game_id: &str,
    query: NexusContentQuery,
) -> Result<ContentMatch, String> {
    let ids = nexus::nexus_lookup_content_mod_ids(app.clone(), game_id.to_string(), query).await?;
    let [mod_id] = ids.as_slice() else {
        return Ok(if ids.is_empty() {
            ContentMatch::None
        } else {
            ContentMatch::Several
        });
    };
    let detail_value = nexus::nexus_get_mod(app.clone(), game_id.to_string(), *mod_id).await?;
    Ok(ContentMatch::One {
        mod_id: *mod_id,
        detail: Box::new(crate::commands::domain::parse_nexus_detail(detail_value)?),
    })
}

/// The installation a lookup was about. A file installed again under the same name keeps
/// its uid, filename and install_id, so only its content hashes tell it apart.
pub(crate) struct AskedRecord {
    install_id: String,
    uid: String,
    filename: String,
    sha256: Option<String>,
    placed_sha256: Option<String>,
}

impl AskedRecord {
    pub(crate) fn of(m: &InstalledMod) -> Self {
        AskedRecord {
            install_id: m.install_id.clone(),
            uid: m.uid.clone(),
            filename: m.filename.clone(),
            sha256: m.sha256.clone(),
            placed_sha256: m.placed_sha256.clone(),
        }
    }
}

/// Records what Nexus answered on the record it was asked about, and Skipped when that
/// record was removed, replaced or identified while the lookup ran, since the answer was
/// only about the file that was there before. Anything else must be saved.
pub(crate) fn record_content_match(
    mods: &mut [InstalledMod],
    asked: &AskedRecord,
    found: ContentMatch,
) -> NexusContentIdentifyOutcome {
    let record = mods.iter_mut().find(|m| {
        m.install_id == asked.install_id
            && m.uid == asked.uid
            && m.filename == asked.filename
            && m.sha256 == asked.sha256
            && m.placed_sha256 == asked.placed_sha256
            && m.remote_id.is_none()
    });
    match record {
        Some(m) => apply_content_match(m, found),
        None => NexusContentIdentifyOutcome::Skipped,
    }
}

// A miss is recorded too, via nexus_content_missed, so the same mod is asked at most once.
fn apply_content_match(m: &mut InstalledMod, found: ContentMatch) -> NexusContentIdentifyOutcome {
    let (mod_id, detail) = match found {
        ContentMatch::None => {
            m.nexus_content_missed = Some(true);
            return NexusContentIdentifyOutcome::NotFound;
        }
        ContentMatch::Several => {
            m.nexus_content_missed = Some(true);
            return NexusContentIdentifyOutcome::Ambiguous;
        }
        ContentMatch::One { mod_id, detail } => (mod_id, detail),
    };
    m.attach_catalog(
        "nexus",
        mod_id.to_string(),
        IdentityEvidence::CatalogContentMatch,
    );
    m.name = detail.name;
    m.version = detail.version;
    m.author = Some(detail.user.name);
    m.thumbnail_url = detail.thumbnail.map(|t| t.file);
    m.nexus_content_missed = None;
    NexusContentIdentifyOutcome::Identified
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_unit() -> ModUnit {
        ModUnit::File {
            extension: "pak",
            disabled_suffix: ".disabled",
            priority_prefix: true,
            keeps_archive_filename: false,
        }
    }

    fn directory_unit() -> ModUnit {
        ModUnit::Directory {
            entry_markers: &["mod.txt", "main.xml"],
            scan_markers: &["mod.txt", "main.xml"],
            index_gated_markers: &[],
            excluded_names: &[],
            priority_prefix: false,
            unreal_plugin: false,
        }
    }

    #[test]
    fn file_unit_recovers_the_published_name_and_carries_size() {
        let query = nexus_content_query_for(&file_unit(), "003_Foo.pak.disabled", Some(468));
        assert_eq!(
            query,
            Some(NexusContentQuery::FileNameAndSize {
                file_name: "Foo.pak".to_string(),
                file_size: 468,
            })
        );
    }

    #[test]
    fn file_unit_with_no_known_size_is_not_queryable() {
        assert_eq!(nexus_content_query_for(&file_unit(), "Foo.pak", None), None);
    }

    #[test]
    fn directory_unit_uses_the_folder_name_as_a_segment() {
        let query = nexus_content_query_for(&directory_unit(), "Welrod", None);
        assert_eq!(
            query,
            Some(NexusContentQuery::FolderSegment {
                segment: "Welrod".to_string(),
            })
        );
    }

    #[test]
    fn directory_unit_strips_the_mod_overrides_wrapper() {
        let query = nexus_content_query_for(&directory_unit(), "assets/mod_overrides/Welrod", None);
        assert_eq!(
            query,
            Some(NexusContentQuery::FolderSegment {
                segment: "Welrod".to_string(),
            })
        );
    }

    #[test]
    fn directory_unit_with_no_usable_segment_is_not_queryable() {
        assert_eq!(nexus_content_query_for(&directory_unit(), "", None), None);
    }

    fn record(uid: &str, filename: &str) -> InstalledMod {
        InstalledMod {
            install_id: "first".to_string(),
            uid: uid.to_string(),
            filename: filename.to_string(),
            ..InstalledMod::default()
        }
    }

    #[test]
    fn an_answer_lands_only_on_the_record_it_was_about() {
        let asked = AskedRecord::of(&record("a", "Foo.pak"));
        let mut mods = vec![record("a", "Foo.pak")];
        let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
        assert_eq!(outcome, NexusContentIdentifyOutcome::NotFound);
        assert_eq!(mods[0].nexus_content_missed, Some(true));

        // Replaced by another file under the same uid while the lookup ran.
        let mut mods = vec![record("a", "Bar.pak")];
        let outcome = record_content_match(&mut mods, &asked, ContentMatch::Several);
        assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);
        assert_eq!(mods[0].nexus_content_missed, None);

        // Identified some other way while the lookup ran.
        let mut mods = vec![InstalledMod {
            remote_id: Some("7".to_string()),
            ..record("a", "Foo.pak")
        }];
        let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
        assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);
        assert_eq!(mods[0].nexus_content_missed, None);

        // Removed and installed again under the same name while the lookup ran.
        let mut mods = vec![InstalledMod {
            install_id: "second".to_string(),
            ..record("a", "Foo.pak")
        }];
        let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
        assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);

        // A different file installed over it, which inherits the record's install_id.
        let mut mods = vec![InstalledMod {
            placed_sha256: Some("other".to_string()),
            ..record("a", "Foo.pak")
        }];
        let outcome = record_content_match(&mut mods, &asked, ContentMatch::None);
        assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);

        let outcome = record_content_match(&mut [], &asked, ContentMatch::None);
        assert_eq!(outcome, NexusContentIdentifyOutcome::Skipped);
    }
}
