use super::cleanup::{self, CleanupPlan};
use super::crimeboss_settings;
use super::engine::{Activation, ModEngineConfig, ModUnit, ScanTarget, set_aside_dir};
use super::host_mods::{host_target_by_id, parse_host_location};
use super::moves::put_back;
use super::naming::log_name;
use super::naming::{apply_priority_prefix, mod_folder_name, sidecar_path, strip_priority_prefix};
use super::native_files::NativeGuard;
use super::paths::{
    active_mod_path, disabled_base, disabled_mod_path, host_pack_dir, host_pack_disabled_dir,
    installed_mod_path, mods_base, resolve_host_mod_dir,
};
use super::state::{get_folder_path, read_state, read_state_for_game, save_error, save_state};
use super::types::{InstalledMod, ModsState};
use super::ue4ss_modstxt;
use super::zip::extract_dir_entry;
use chrono::Utc;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// A loader listed beside the mods rather than tracked among them. It is presence-detected
/// from files it owns outside any mod folder, so none of the operations below can act on it,
/// and every one of them refuses rather than reporting a success it did not perform. Checked
/// on the uid because there is no state entry to look the rest up from.
fn is_loader_uid(uid: &str) -> bool {
    uid.starts_with("loader:")
}

fn loader_refusal(uid: &str) -> String {
    format!(
        "'{}' is a mod loader, not a mod: install the release you want over it instead.",
        uid.trim_start_matches("loader:")
    )
}

pub(super) fn is_host_pack(m: &InstalledMod) -> bool {
    m.location
        .as_deref()
        .is_some_and(|l| l.starts_with("host:"))
}

/// Installs a host-mod content pack (e.g. a Menu Backgrounds set) into the host mod's folder
/// at <host dir>/<subpath>/<set name>/ and records it in state so it can be managed. Returns
/// a HOST_MOD_MISSING: error when the host mod is not installed.
pub fn install_host_pack_op(
    game_path: &str,
    state_path: &Path,
    zip: &Path,
    entry_name: &str,
    mod_data: InstalledMod,
    cfg: &ModEngineConfig,
) -> Result<(), String> {
    let (host_id, host_subpath) = mod_data
        .location
        .as_deref()
        .and_then(parse_host_location)
        .ok_or("install_host_pack: mod_data.location is not a host location")?;
    let mut state = read_state_for_game(game_path, state_path, cfg).map_err(|e| e.to_string())?;
    let host_dir = resolve_host_mod_dir(game_path, cfg, &state.mods, &state.folders, host_id)
        .ok_or_else(|| {
            let name = host_target_by_id(host_id)
                .map(|h| h.host_name)
                .unwrap_or("");
            format!(
                "HOST_MOD_MISSING:{}",
                serde_json::json!({ "hostModId": host_id, "hostName": name })
            )
        })?;

    let set_name = Path::new(entry_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("set")
        .to_string();
    let mut dest = host_dir;
    for seg in host_subpath.split('/').filter(|s| !s.is_empty()) {
        dest = dest.join(seg);
    }
    let dest = dest.join(&set_name);
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest); // clean reinstall
    }
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    extract_dir_entry(zip, entry_name, &dest)?;

    let uid = format!("{}_{}", mod_data.file_id.unwrap_or(0), set_name);
    // The folder was just replaced, so a record of the same set in the same host is the
    // installation this one replaces, whatever release its uid names.
    let replaced: Vec<InstalledMod> = state
        .mods
        .extract_if(.., |x| {
            x.uid == uid || (x.location == mod_data.location && x.filename == set_name)
        })
        .collect();
    let mut record = InstalledMod {
        uid,
        filename: set_name,
        enabled: true,
        folder_id: None,
        installed_at: Utc::now().to_rfc3339(),
        ..mod_data
    };
    if let Some(predecessor) = replaced.first() {
        record.inherit_install_id(predecessor);
    }
    state.mods.push(record);
    save_state(
        state_path,
        &ModsState {
            folders: state.folders,
            mods: state.mods,
        },
    )
    .map_err(save_error)?;
    Ok(())
}

pub fn install_mod_from_path(
    game_path: &str,
    state_path: &Path,
    mod_data: InstalledMod,
    source: &Path,
    folder_id: Option<String>,
    cfg: &ModEngineConfig,
    target: &ScanTarget,
) -> Result<(), String> {
    if target.is_bundle() {
        return super::bundle::install(game_path, state_path, mod_data, source, cfg, target);
    }
    // BeardLib (mod_overrides) scans one level deep, so nested dirs are never loaded.
    let folder_id = if std::ptr::eq(target, cfg.primary()) {
        folder_id
    } else {
        None
    };
    // Restoring the folder launching without mods set aside would collide with this install.
    if target.shared_paks.is_none() && set_aside_dir(game_path, target).is_some() {
        return Err(
            "Mods are set aside for a launch without mods. Start the game normally once to restore them, then install again."
                .to_string(),
        );
    }
    let state = read_state_for_game(game_path, state_path, cfg).map_err(|e| e.to_string())?;
    let folder_rel = get_folder_path(&state.folders, folder_id.as_deref());

    // Unreal loads one plugin per folder name, so a plugin in the same folder is the release
    // being replaced whatever its uid.
    let existing = state
        .mods
        .iter()
        .find(|m| m.uid == mod_data.uid)
        .or_else(|| {
            state.mods.iter().find(|m| {
                target.is_unreal_plugin_unit()
                    && m.filename == mod_data.filename
                    && cfg.mod_target(m).tag == target.tag
            })
        })
        .cloned();

    let max_mod = state
        .mods
        .iter()
        .filter(|m| m.folder_id == folder_id)
        .filter_map(|m| m.priority)
        .max()
        .unwrap_or(0);
    let max_folder = state
        .folders
        .iter()
        .filter(|f| f.parent_id == folder_id)
        .map(|f| f.priority)
        .max()
        .unwrap_or(0);
    let priority = existing
        .as_ref()
        .and_then(|e| e.priority)
        .unwrap_or(max_mod.max(max_folder) + 1);
    let filename = if target.priority_prefix_enabled() {
        apply_priority_prefix(&mod_data.filename, priority)
    } else {
        mod_data.filename.clone()
    };
    let mut mod_data = InstalledMod {
        filename,
        priority: Some(priority),
        folder_id,
        enabled: true,
        location: (!std::ptr::eq(target, cfg.primary())).then(|| target.tag.to_string()),
        ..mod_data
    };
    if let Some(ex) = &existing {
        mod_data.inherit_install_id(ex);
    }

    if target.shared_paks.is_some() {
        let native = NativeGuard::load(game_path, cfg)?;
        return install_shared_pak(
            game_path, state_path, mod_data, source, cfg, target, state, &native,
        );
    }
    let dest_dir = match &folder_rel {
        Some(rel) => mods_base(game_path, target).join(rel),
        None => mods_base(game_path, target),
    };
    fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    let dest = active_mod_path(game_path, &mod_data.filename, folder_rel.as_deref(), target);
    match &target.unit {
        ModUnit::File { extension, .. } => {
            copy_file_with_sidecars(source, &dest, extension, target.companions)?;
        }
        ModUnit::Directory { .. } if target.is_unreal_plugin_unit() => {
            let previous = existing.as_ref().map(|ex| {
                let ex_rel = get_folder_path(&state.folders, ex.folder_id.as_deref());
                installed_mod_path(
                    game_path,
                    &ex.filename,
                    ex_rel.as_deref(),
                    target,
                    ex.enabled,
                )
            });
            replace_plugin_dir(
                source,
                &dest,
                previous.as_deref().filter(|p| *p != dest && p.exists()),
                &disabled_base(game_path, target),
            )?;
        }
        ModUnit::Directory { .. } => {
            let replaces_in_place = existing.as_ref().is_some_and(|ex| {
                let ex_rel = get_folder_path(&state.folders, ex.folder_id.as_deref());
                ex.enabled
                    && active_mod_path(game_path, &ex.filename, ex_rel.as_deref(), target) == dest
            });
            if replaces_in_place && superblt_manages(cfg) {
                fs::remove_dir_all(&dest)
                    .map_err(|e| format!("could not remove old {}: {e}", log_name(&dest)))?;
            }
            copy_dir_all(source, &dest)?;
        }
        ModUnit::Bundle { .. } => unreachable!("bundle installs return above"),
    }

    if let Some(ref ex) = existing {
        let ex_rel = get_folder_path(&state.folders, ex.folder_id.as_deref());
        let old = if ex.enabled {
            active_mod_path(game_path, &ex.filename, ex_rel.as_deref(), target)
        } else {
            disabled_mod_path(game_path, &ex.filename, ex_rel.as_deref(), target)
        };
        if old != dest && old.exists() {
            match &target.unit {
                ModUnit::File { extension, .. } => {
                    if let Err(e) = remove_file_with_sidecars(&old, extension, target.companions) {
                        log::warn!("install: remove old pak {}: {e}", log_name(&old));
                    }
                }
                ModUnit::Directory { .. } => {
                    if let Err(e) = fs::remove_dir_all(&old) {
                        log::warn!("install: remove old mod dir {}: {e}", log_name(&old));
                    }
                }
                ModUnit::Bundle { .. } => unreachable!("bundle installs return above"),
            }
        }
    }

    let mut new_mods: Vec<InstalledMod> = state
        .mods
        .into_iter()
        .filter(|m| {
            m.uid != mod_data.uid && existing.as_ref().map(|e| m.uid != e.uid).unwrap_or(true)
        })
        .collect();

    log::info!(
        "install: {} ({}) -> {} [{}]",
        mod_data.name,
        mod_data.uid,
        target.tag,
        mod_data.filename
    );
    new_mods.push(InstalledMod {
        installed_at: Utc::now().to_rfc3339(),
        ..mod_data
    });

    save_state(
        state_path,
        &ModsState {
            folders: state.folders,
            mods: new_mods,
        },
    )
    .map_err(save_error)?;
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "the callers hold these separately, and a struct would exist for this one call"
)]
pub(super) fn install_shared_pak(
    game_path: &str,
    state_path: &Path,
    mut mod_data: InstalledMod,
    source: &Path,
    cfg: &ModEngineConfig,
    target: &ScanTarget,
    mut state: ModsState,
    native: &NativeGuard,
) -> Result<(), String> {
    let existing = state.mods.iter().find(|entry| entry.uid == mod_data.uid);
    mod_data.enabled = existing.is_none_or(|entry| entry.enabled);
    let folder = get_folder_path(&state.folders, mod_data.folder_id.as_deref());
    let active = active_mod_path(game_path, &mod_data.filename, folder.as_deref(), target);
    native.check_file(&active)?;
    let disabled = disabled_mod_path(game_path, &mod_data.filename, folder.as_deref(), target);
    let dest = if mod_data.enabled { &active } else { &disabled };
    let old = existing
        .map(|entry| {
            let folder = get_folder_path(&state.folders, entry.folder_id.as_deref());
            let target = cfg.mod_target(entry);
            let active = active_mod_path(game_path, &entry.filename, folder.as_deref(), target);
            native.check_file(&active)?;
            let disabled = disabled_mod_path(game_path, &entry.filename, folder.as_deref(), target);
            let (old, counterpart) = if entry.enabled {
                (active, disabled)
            } else {
                (disabled, active)
            };
            if counterpart
                .try_exists()
                .map_err(|error| format!("Could not inspect the existing mod: {error}"))?
            {
                return Err(format!("{} has a conflicting active or disabled copy. Refresh the installed list and remove or move that copy before installing this file.", log_name(&counterpart)));
            }
            Ok(old)
        })
        .transpose()?;
    for entry in &state.mods {
        if entry.uid == mod_data.uid {
            continue;
        }
        let folder = get_folder_path(&state.folders, entry.folder_id.as_deref());
        let path = active_mod_path(
            game_path,
            &entry.filename,
            folder.as_deref(),
            cfg.mod_target(entry),
        );
        if path
            .to_string_lossy()
            .eq_ignore_ascii_case(&active.to_string_lossy())
        {
            return Err(format!(
                "{} is already used by another installed mod",
                log_name(&active)
            ));
        }
    }
    for path in [&active, &disabled] {
        if path
            .try_exists()
            .map_err(|error| format!("Could not inspect the mod destination: {error}"))?
            && old.as_deref() != Some(path.as_path())
        {
            return Err(format!(
                "{} already exists. Refresh the installed list and remove or move that mod before installing this file.",
                log_name(path)
            ));
        }
    }
    state.mods.retain(|entry| entry.uid != mod_data.uid);
    mod_data.installed_at = Utc::now().to_rfc3339();
    mod_data.placed_sha256 = Some(
        super::identify::hash_file(source)
            .map_err(|e| format!("Could not read {}: {e}", log_name(source)))?
            .ok_or_else(|| format!("{} disappeared before it was installed", log_name(source)))?,
    );
    state.mods.push(mod_data);
    super::file_transaction::replace_family(
        Some(source),
        dest,
        old.as_deref(),
        target,
        native,
        state_path,
        &state,
    )
}

/// Copies a plugin over dest. A folder already there moves aside into aside_dir, outside what
/// Unreal searches, and comes back if anything fails: a container an earlier release named
/// differently would otherwise keep mounting, and a half-copied plugin loads as broken. Files
/// the user added to the previous release (dest itself, or previous when it sits elsewhere)
/// carry over when the new release does not ship them, since several mods read loose images
/// or videos from their own folder.
fn replace_plugin_dir(
    source: &Path,
    dest: &Path,
    previous: Option<&Path>,
    aside_dir: &Path,
) -> Result<(), String> {
    let aside = dest
        .exists()
        .then(|| aside_dir.join(format!("{}.replaced-{}", log_name(dest), Uuid::new_v4())));
    if let Some(aside) = &aside {
        fs::create_dir_all(aside_dir).map_err(|e| e.to_string())?;
        fs::rename(dest, aside)
            .map_err(|e| format!("could not move {} aside: {e}", log_name(dest)))?;
    }
    let carried_from = aside.as_deref().or(previous);
    let installed = copy_dir_all(source, dest).and_then(|()| {
        carried_from.map_or(Ok(()), |from| {
            super::unreal_plugin::carry_user_files(from, dest)
                .map_err(|e| format!("could not keep the files you added to it: {e}"))
        })
    });
    if let Err(failure) = installed {
        let partial = match fs::remove_dir_all(dest) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
        let undo = partial.and_then(|()| {
            aside.as_ref().map_or(Ok(()), |aside| {
                fs::rename(aside, dest).map_err(|e| e.to_string())
            })
        });
        return Err(match undo {
            Ok(()) => format!("could not install {}: {failure}", log_name(dest)),
            Err(e) => format!(
                "could not install {}: {failure}, and the previous copy could not be put back: {e}",
                log_name(dest)
            ),
        });
    }
    if let Some(aside) = aside
        && let Err(e) = fs::remove_dir_all(&aside)
    {
        log::warn!(
            "install: could not remove replaced {}: {e}",
            log_name(&aside)
        );
    }
    Ok(())
}

// SuperBLT deletes a mod's folder on update, so nothing in it has to survive one.
fn superblt_manages(cfg: &ModEngineConfig) -> bool {
    crate::games::discovered().iter().any(|(id, pkg)| {
        *id == cfg.game_id
            && pkg.loaders.iter().any(|l| {
                matches!(
                    l,
                    crate::game_package::LoaderBinding::Superblt { .. }
                        | crate::game_package::LoaderBinding::RaidSuperblt { .. }
                )
            })
    })
}

/// Toggles a Crime Boss mod between the primary mods/<name>/ ModKit skeleton and the legacy
/// ~mods flat-pak target. No file content tells Modrex whether a .pak was built by the
/// official ModKit (safe for Mods/, gets the Data Table additive merge) or is a loose pak
/// needing ~mods with no merge semantics, so this is a user-initiated override rather than
/// something inferred. Crime Boss only: other games' secondary targets are not alternate
/// shapes of the same content, so there is nothing to toggle there.
pub fn move_crimeboss_mod_target_op(
    game_path: &str,
    state_path: &Path,
    uid: &str,
    cfg: &ModEngineConfig,
    launcher: Option<&str>,
) -> Result<(), String> {
    let state = read_state_for_game(game_path, state_path, cfg).map_err(|e| e.to_string())?;
    let m = state
        .mods
        .iter()
        .find(|m| m.uid == uid)
        .cloned()
        .ok_or_else(|| "mod not found".to_string())?;

    let old_target = cfg.mod_target(&m);
    let new_target = if std::ptr::eq(old_target, cfg.primary()) {
        cfg.targets
            .iter()
            .find(|t| t.tag == "paks")
            .ok_or_else(|| "no legacy paks target for this game".to_string())?
    } else {
        cfg.primary()
    };

    let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
    let active = active_mod_path(game_path, &m.filename, rel.as_deref(), old_target);
    let disabled = disabled_mod_path(game_path, &m.filename, rel.as_deref(), old_target);
    // A mod can be off in the game with its files still active, so the disabled copy may belong
    // to another mod of the same name.
    if !m.enabled && observe_placement(&active, &disabled, old_target) == Placement::Both {
        return Err(both_placements(&m.name));
    }
    let old_path = if m.enabled { active } else { disabled };
    if !old_path.exists() {
        return Err("mod files not found on disk".to_string());
    }

    // Builds the new target's on-disk shape in a temp location first, either unwrapping the
    // skeleton to a flat pak or wrapping a flat pak into one, so install_mod_from_path can
    // write it exactly like a normal install.
    let (source, new_filename, _staged) = match (&old_target.unit, &new_target.unit) {
        (ModUnit::Directory { .. }, ModUnit::File { extension, .. }) => {
            let pak_dir = old_path
                .join("Content")
                .join("Paks")
                .join("WindowsNoEditor");
            let pak = crimeboss_settings::find_content_file_in_dir(&pak_dir, extension)
                .ok_or_else(|| format!("no .{extension} found inside this mod's folder"))?;
            let filename = pak
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| "that mod's file has no usable name".to_string())?
                .to_string();
            let tmp_root = std::env::temp_dir().join(format!("modrex-move-{}", Uuid::new_v4()));
            let staged = cleanup::on_drop(CleanupPlan::RemoveOwnedDirectory(tmp_root.clone()));
            fs::create_dir_all(&tmp_root).map_err(|e| e.to_string())?;
            let dest = tmp_root.join(&filename);
            copy_file_with_sidecars(&pak, &dest, extension, new_target.companions)?;
            (dest, filename, staged)
        }
        (ModUnit::File { extension, .. }, ModUnit::Directory { .. }) => {
            let canonical = strip_priority_prefix(&m.filename).to_string();
            let tmp_root = std::env::temp_dir().join(format!("modrex-move-{}", Uuid::new_v4()));
            let staged = cleanup::on_drop(CleanupPlan::RemoveOwnedDirectory(tmp_root.clone()));
            let skeleton_dir = tmp_root
                .join("Content")
                .join("Paks")
                .join("WindowsNoEditor");
            fs::create_dir_all(&skeleton_dir).map_err(|e| e.to_string())?;
            copy_file_with_sidecars(
                &old_path,
                &skeleton_dir.join(&canonical),
                extension,
                old_target.companions,
            )?;
            (tmp_root, mod_folder_name(&m.name), staged)
        }
        _ => return Err("unsupported target shapes for this move".to_string()),
    };

    let mod_data = InstalledMod {
        filename: new_filename,
        ..m.clone()
    };
    install_mod_from_path(
        game_path,
        state_path,
        mod_data,
        &source,
        m.folder_id.clone(),
        cfg,
        new_target,
    )?;

    // install_mod_from_path always installs as enabled, being written for fresh installs, so
    // restore the disabled state here if the mod wasn't active before the move. A failure is
    // reported only after the old copy is gone, so that it cannot leave two copies.
    let disabled = if m.enabled {
        Ok(())
    } else {
        disable_mod_op(game_path, state_path, uid, cfg, launcher)
    };

    // install_mod_from_path's own "existing" cleanup computes the old path inside the new
    // target's directory using the old filename, which never matches a cross-target move. The
    // real old location, under the old target's directory, is removed here instead.
    let removed = match &old_target.unit {
        ModUnit::File { extension, .. } => {
            remove_file_with_sidecars(&old_path, extension, old_target.companions)
        }
        ModUnit::Directory { .. } => fs::remove_dir_all(&old_path)
            .map_err(|e| format!("could not remove {}: {e}", log_name(&old_path))),
        ModUnit::Bundle { .. } => unreachable!("only Crime Boss moves a mod between targets"),
    };
    // The mod now exists under both targets and the game would load it twice, which is the
    // one outcome this move exists to prevent. Nothing can undo the copy safely at this
    // point, so say so instead of reporting a clean move.
    removed.map_err(|e| {
        format!("the mod was moved but its old copy is still in place, so the game may load it twice: {e}")
    })?;
    disabled.map_err(|e| format!("The mod was moved, but it could not be switched off again: {e}"))
}

pub fn forget_mod_op(state_path: &Path, uid: &str) -> Result<(), String> {
    let mut state = read_state(state_path).map_err(|e| e.to_string())?;
    state.mods.retain(|m| m.uid != uid);
    save_state(state_path, &state).map_err(save_error)
}

pub fn uninstall_mod_op(
    game_path: &str,
    state_path: &Path,
    uid: &str,
    cfg: &ModEngineConfig,
) -> Result<(), String> {
    if is_loader_uid(uid) {
        return Err(loader_refusal(uid));
    }
    let mut state = read_state_for_game(game_path, state_path, cfg).map_err(|e| e.to_string())?;
    let Some(m) = state.mods.iter().find(|m| m.uid == uid).cloned() else {
        return Ok(());
    };
    log::info!("uninstall: {} ({})", m.name, m.uid);
    // Host packs live inside another mod's folder or in the disabled area. Remove either.
    if is_host_pack(&m) {
        for p in [
            host_pack_dir(game_path, cfg, &state.mods, &state.folders, &m),
            host_pack_disabled_dir(game_path, cfg, &m),
        ]
        .into_iter()
        .flatten()
        {
            remove_mod_dir(&p).map_err(|e| not_removed(&m.name, &p, &e))?;
        }
        state.mods.retain(|x| x.uid != uid);
        save_state(state_path, &state).map_err(save_error)?;
        return Ok(());
    }
    let target = cfg.mod_target(&m);
    if target.is_bundle() {
        super::bundle::refuse_while_hidden(game_path, target, "uninstall it again")?;
        let kept = super::bundle::remove(game_path, target, &m)?;
        if kept.is_empty() {
            state.mods.retain(|entry| entry.uid != uid);
            return save_state(state_path, &state).map_err(save_error);
        }
        let names: Vec<String> = kept.iter().map(|file| file.path.clone()).collect();
        state
            .mods
            .iter_mut()
            .find(|entry| entry.uid == uid)
            .expect("the mod was found above")
            .bundle = Some(kept);
        save_state(state_path, &state).map_err(save_error)?;
        return Err(format!(
            "{} was uninstalled except for files that changed since it was installed, which were left in place: {}",
            m.name,
            names.join(", ")
        ));
    }
    let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
    let active = active_mod_path(game_path, &m.filename, rel.as_deref(), target);
    let disabled = disabled_mod_path(game_path, &m.filename, rel.as_deref(), target);
    let (expected, other) = if m.enabled {
        (&active, &disabled)
    } else {
        (&disabled, &active)
    };
    // Crime Boss and UE4SS keep activation in files of their own, so a mod can be off without
    // ever having left the active folder.
    let flag_names_folder = cfg.game_id != "cb" && target.enabled_state != Activation::Ue4ssModsTxt;
    let elsewhere = !flag_names_folder
        && !has_any_file(target, expected)?
        && has_any_file(target, other)?
        && !may_hold_another_mod(game_path, cfg, &state, &m, other);
    let path = if elsewhere { other } else { expected };
    if target.shared_paks.is_some() {
        let native = super::native_files::NativeGuard::load(game_path, cfg)?;
        native.check_file(&active)?;
        state.mods.retain(|entry| entry.uid != uid);
        return super::file_transaction::replace_family(
            None, path, None, target, &native, state_path, &state,
        );
    }
    match &target.unit {
        ModUnit::File { extension, .. } => {
            remove_file_with_sidecars(path, extension, target.companions)
        }
        ModUnit::Directory { .. } => remove_mod_dir(path),
        ModUnit::Bundle { .. } => unreachable!("bundle uninstalls return above"),
    }
    .map_err(|e| not_removed(&m.name, path, &e))?;
    state.mods.retain(|m| m.uid != uid);
    save_state(state_path, &state).map_err(save_error)?;
    Ok(())
}

/// Whether path may hold files of another record. Another mod of the same kind and name counts
/// in any folder, because moving a mod that is off in the game leaves its files behind.
fn may_hold_another_mod(
    game_path: &str,
    cfg: &ModEngineConfig,
    state: &ModsState,
    this: &InstalledMod,
    path: &Path,
) -> bool {
    // Windows ignores the case of a name, so two spellings are one place.
    let folded = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let name = |m: &InstalledMod| strip_priority_prefix(&m.filename).to_lowercase();
    let path = folded(path);
    let this_name = name(this);
    let this_target = cfg.mod_target(this);
    state.mods.iter().filter(|m| m.uid != this.uid).any(|m| {
        let target = cfg.mod_target(m);
        let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
        (std::ptr::eq(target, this_target) && name(m) == this_name)
            || [
                active_mod_path(game_path, &m.filename, rel.as_deref(), target),
                disabled_mod_path(game_path, &m.filename, rel.as_deref(), target),
            ]
            .iter()
            .map(|other| folded(other))
            .any(|other| other.starts_with(&path))
    })
}

/// Whether the mod's own file or any companion is at path. An earlier attempt can have removed
/// only some of them, and the rest still say where the mod is.
fn has_any_file(target: &ScanTarget, path: &Path) -> Result<bool, String> {
    let companions = match &target.unit {
        ModUnit::File { extension, .. } => target
            .companions
            .iter()
            .filter_map(|ext| sidecar_path(path, extension, ext))
            .collect(),
        ModUnit::Directory { .. } | ModUnit::Bundle { .. } => Vec::new(),
    };
    for file in std::iter::once(path.to_path_buf()).chain(companions) {
        if file
            .try_exists()
            .map_err(|e| format!("Could not look for {}: {e}", log_name(&file)))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn remove_mod_dir(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

// The record stays when any of its files do, so the user can uninstall again once they are free.
fn not_removed(name: &str, path: &Path, error: &str) -> String {
    log::warn!("uninstall: remove {}: {error}", log_name(path));
    format!("Could not remove every file of {name}, so it stays in your list: {error}")
}

/// Where a mod's primary object actually sits.
///
/// Each location is checked against the kind its target expects, because a bare exists() says
/// only that the path is taken. A directory standing where a pak belongs is exactly what an
/// interrupted move leaves behind, and reading that as "the mod is here" gets the answer
/// backwards in the one case this check exists for.
#[derive(Debug, PartialEq, Eq)]
enum Placement {
    Active,
    Disabled,
    /// Both locations hold it. The active copy is the one the game loads, but a duplicate is
    /// reported rather than quietly resolved to a boolean.
    Both,
    /// Neither holds it, so nothing on disk says whether this mod is enabled.
    Missing,
}

fn holds_mod(target: &ScanTarget, path: &Path) -> bool {
    match &target.unit {
        ModUnit::File { .. } => path.is_file(),
        ModUnit::Directory { .. } => path.is_dir(),
        ModUnit::Bundle { .. } => unreachable!("set_activation handles bundles before placement"),
    }
}

fn observe_placement(active: &Path, disabled: &Path, target: &ScanTarget) -> Placement {
    match (holds_mod(target, active), holds_mod(target, disabled)) {
        (true, false) => Placement::Active,
        (false, true) => Placement::Disabled,
        (true, true) => Placement::Both,
        (false, false) => Placement::Missing,
    }
}

fn both_placements(name: &str) -> String {
    format!(
        "'{name}' is in both the active and disabled folders, so Modrex will not guess which copy to keep"
    )
}

fn move_mod_object(from: &Path, to: &Path, target: &ScanTarget) -> Result<(), String> {
    match &target.unit {
        ModUnit::File { extension, .. } => {
            rename_with_sidecars(from, to, extension, target.companions)
        }
        // A directory unit has no companions, so its move is the single rename.
        ModUnit::Directory { .. } => {
            fs::rename(from, to).map_err(|e| format!("could not move {}: {e}", log_name(from)))
        }
        ModUnit::Bundle { .. } => unreachable!("set_activation handles bundles before moving"),
    }
}

pub fn enable_mod_op(
    game_path: &str,
    state_path: &Path,
    uid: &str,
    cfg: &ModEngineConfig,
    launcher: Option<&str>,
) -> Result<(), String> {
    let on_failure = OnSwitchFailure::Refuse;
    set_activation(game_path, state_path, uid, cfg, launcher, true, on_failure)
}

pub fn disable_mod_op(
    game_path: &str,
    state_path: &Path,
    uid: &str,
    cfg: &ModEngineConfig,
    launcher: Option<&str>,
) -> Result<(), String> {
    let on_failure = OnSwitchFailure::Refuse;
    set_activation(game_path, state_path, uid, cfg, launcher, false, on_failure)
}

/// Turns a mod on or off as part of a profile switch. One Crime Boss settings file that cannot
/// be changed must not keep the user in a profile, so it is logged and the switch goes on.
pub(super) fn set_enabled_for_profile(
    game_path: &str,
    state_path: &Path,
    uid: &str,
    cfg: &ModEngineConfig,
    launcher: Option<&str>,
    enable: bool,
) -> Result<(), String> {
    let on_failure = OnSwitchFailure::Log;
    set_activation(
        game_path, state_path, uid, cfg, launcher, enable, on_failure,
    )
}

/// What to do when the settings file Crime Boss keeps for a mod cannot be changed.
#[derive(Clone, Copy)]
enum OnSwitchFailure {
    Refuse,
    Log,
}

/// Moves a mod between the active and disabled locations and records the result, in that
/// order.
///
/// The order is what makes the failure cases honest. A move that did not happen returns
/// before the flag is touched, so nothing claims a change the disk does not show. A save that
/// fails after a successful move puts the files back, because the record cannot describe them
/// otherwise: the scan reads a mod as known wherever it sits, so a disagreement between the
/// two would never be noticed again.
fn set_activation(
    game_path: &str,
    state_path: &Path,
    uid: &str,
    cfg: &ModEngineConfig,
    launcher: Option<&str>,
    enable: bool,
    on_switch_failure: OnSwitchFailure,
) -> Result<(), String> {
    if is_loader_uid(uid) {
        return Err(loader_refusal(uid));
    }
    let mut state = read_state_for_game(game_path, state_path, cfg).map_err(|e| e.to_string())?;
    let Some(m) = state
        .mods
        .iter()
        .find(|m| m.uid == uid && m.enabled != enable)
        .cloned()
    else {
        return Ok(());
    };
    let action = if enable { "enable" } else { "disable" };
    log::info!("{action}: {} ({})", m.name, m.uid);

    // Host packs live inside another mod's folder rather than at a target root.
    if is_host_pack(&m) {
        return move_host_pack(game_path, state_path, &mut state, &m, uid, cfg, enable);
    }

    let target = cfg.mod_target(&m);
    if target.is_bundle() {
        super::bundle::set_enabled(game_path, target, &m, enable)?;
        for entry in state.mods.iter_mut().filter(|entry| entry.uid == uid) {
            entry.enabled = enable;
        }
        let Err(e) = save_state(state_path, &state) else {
            return Ok(());
        };
        let failure = save_error(e);
        let moved = InstalledMod {
            enabled: enable,
            ..m.clone()
        };
        return match super::bundle::set_enabled(game_path, target, &moved, !enable) {
            Ok(()) => Err(failure),
            Err(undo) => Err(format!(
                "{failure}, and moving the files back also failed: {undo}"
            )),
        };
    }
    if target.enabled_state == Activation::Ue4ssModsTxt {
        return set_activation_in_mods_txt(
            game_path, state_path, &mut state, &m, uid, target, enable,
        );
    }

    let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
    let active = active_mod_path(game_path, &m.filename, rel.as_deref(), target);
    let disabled = disabled_mod_path(game_path, &m.filename, rel.as_deref(), target);
    if target.shared_paks.is_some() {
        let native = super::native_files::NativeGuard::load(game_path, cfg)?;
        native.check_file(&active)?;
        native.check_file(&disabled)?;
        let placement = observe_placement(&active, &disabled, target);
        if placement == Placement::Both || placement == Placement::Missing {
            return Err(format!(
                "{} must have exactly one installed copy before it can be enabled or disabled",
                m.name
            ));
        }
        let (from, to) = if enable {
            (&disabled, &active)
        } else {
            (&active, &disabled)
        };
        let needs_move = placement != wanted_placement(enable);
        if needs_move {
            let parent = to.parent().expect("the mod path has a target directory");
            native.check_path(parent)?;
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not prepare the mod folder: {error}"))?;
        }
        let mut moves = super::moves::Moves::with_native_guard(native);
        if needs_move {
            moves.unit(target, from.clone(), to.clone());
        }
        state
            .mods
            .iter_mut()
            .find(|entry| entry.uid == uid)
            .expect("the mod was found above")
            .enabled = enable;
        return moves.run()?.save(state_path, &state);
    }
    let (from, to) = if enable {
        (&disabled, &active)
    } else {
        (&active, &disabled)
    };
    let destination_parent = if enable {
        match &rel {
            Some(r) => mods_base(game_path, target).join(r),
            None => mods_base(game_path, target),
        }
    } else {
        match &rel {
            Some(r) => disabled_base(game_path, target).join(r),
            None => disabled_base(game_path, target),
        }
    };
    fs::create_dir_all(&destination_parent)
        .map_err(|e| format!("could not prepare the destination folder: {e}"))?;

    let activation_is_external = cfg.game_id == "cb";
    let placement = observe_placement(&active, &disabled, target);
    if placement == Placement::Both {
        return Err(both_placements(&m.name));
    }
    if placement == Placement::Missing && !activation_is_external {
        return Err(format!(
            "'{}' is no longer where Modrex installed it",
            m.name
        ));
    }

    // Crime Boss's own mod loader reads activation from its settings file, not from where the
    // files sit, so that write is the one that takes effect and the move below is bookkeeping.
    // resync_crimeboss_enabled_flags also flips the tracked flag without moving anything, so a
    // mod whose files are not where Modrex expects is normal here. Every failure past this
    // point puts the file back, because the game reads it the moment it is written and a
    // command that returned an error would have activated the mod anyway.
    let previous = if activation_is_external {
        let cb_path = if from.exists() { from } else { to };
        match (
            crimeboss_settings::sync_enabled(cb_path, target, launcher, enable),
            on_switch_failure,
        ) {
            (Ok(previous), _) => previous,
            (Err(e), OnSwitchFailure::Refuse) => return Err(e),
            (Err(e), OnSwitchFailure::Log) => {
                log::warn!("{action} {}: {e}", m.name);
                None
            }
        }
    } else {
        None
    };

    // Only a move that actually happened can be put back, so the branches that move nothing
    // say so rather than leaving a reversal to undo something this call never did. Already
    // being where this operation wanted it leaves the record as the only thing out of step.
    let moved = if placement == wanted_placement(enable) || placement == Placement::Missing {
        false
    } else {
        match move_mod_object(from, to, target) {
            Ok(()) => true,
            Err(e) => {
                undo_external_activation(previous);
                return Err(e);
            }
        }
    };

    for m in state.mods.iter_mut() {
        if m.uid == uid {
            m.enabled = enable;
        }
    }
    let Err(e) = save_state(state_path, &state) else {
        return Ok(());
    };
    let failure = save_error(e);
    if !moved {
        undo_external_activation(previous);
        return Err(failure);
    }
    let failure = undo_after_failed_save(to, from, target, failure);
    undo_external_activation(previous);
    Err(failure)
}

/// Puts Crime Boss's own settings file back after the rest of the operation failed.
///
/// That file, not the folder the files sit in, is what the game reads, so leaving it flipped
/// would activate a mod the command has just reported as unchanged. Every other game has none.
fn undo_external_activation(previous: Option<crimeboss_settings::PreviousSettings>) {
    if let Some(previous) = previous
        && let Err(e) = previous.restore()
    {
        log::warn!("undo of the Crime Boss switch: {e}");
    }
}

fn wanted_placement(enable: bool) -> Placement {
    if enable {
        Placement::Active
    } else {
        Placement::Disabled
    }
}

/// Puts the files back after the record could not be written, and composes both failures.
///
/// No second save follows a complete reversal: the file on disk was never replaced, so it
/// already describes the restored layout. A reversal that fails leaves the move standing and
/// the record behind it, which the message has to say outright.
fn undo_after_failed_save(
    from: &Path,
    to: &Path,
    target: &ScanTarget,
    save_failure: String,
) -> String {
    match move_mod_object(from, to, target) {
        Ok(()) => save_failure,
        Err(undo) => {
            format!("{save_failure}; the files were moved and could not be put back either: {undo}")
        }
    }
}

/// UE4SS loads whichever folders its own mods.txt lists, so that file is the activation and
/// the folder never moves. A record that cannot be written is put back the same way a file
/// move is.
fn set_activation_in_mods_txt(
    game_path: &str,
    state_path: &Path,
    state: &mut ModsState,
    m: &InstalledMod,
    uid: &str,
    target: &ScanTarget,
    enable: bool,
) -> Result<(), String> {
    let base = mods_base(game_path, target);
    let mods_txt = base.join("mods.txt");
    let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
    let mod_dir = active_mod_path(game_path, &m.filename, rel.as_deref(), target);
    ue4ss_modstxt::set_enabled(&mods_txt, &m.filename, enable)?;
    if let Err(e) = ue4ss_modstxt::set_enabled_marker(&mod_dir, enable) {
        return Err(with_undo_failures(
            e,
            [ue4ss_modstxt::set_enabled(&mods_txt, &m.filename, !enable)],
        ));
    }
    for x in state.mods.iter_mut() {
        if x.uid == uid {
            x.enabled = enable;
        }
    }
    let Err(e) = save_state(state_path, state) else {
        return Ok(());
    };
    Err(with_undo_failures(
        save_error(e),
        [
            ue4ss_modstxt::set_enabled_marker(&mod_dir, !enable),
            ue4ss_modstxt::set_enabled(&mods_txt, &m.filename, !enable),
        ],
    ))
}

/// Reports what the loader's files were left holding when an operation failed and putting them
/// back failed too.
///
/// A rollback that did not happen leaves the loader loading something the saved list does not
/// describe, and the user is the only one who can reconcile that. Swallowing it would report
/// one failure while hiding a worse one.
fn with_undo_failures<const N: usize>(failure: String, undo: [Result<(), String>; N]) -> String {
    let problems: Vec<String> = undo.into_iter().filter_map(|r| r.err()).collect();
    if problems.is_empty() {
        return failure;
    }
    format!(
        "{failure}; the loader's own files could not be put back either: {}",
        problems.join("; ")
    )
}

/// Moves a host pack between the host mod's folder and Modrex's disabled area, then flips its
/// enabled flag and persists. enable = true restores it into the host, false disables it.
fn move_host_pack(
    game_path: &str,
    state_path: &Path,
    state: &mut ModsState,
    m: &InstalledMod,
    uid: &str,
    cfg: &ModEngineConfig,
    enable: bool,
) -> Result<(), String> {
    let (Some(active), Some(disabled)) = (
        host_pack_dir(game_path, cfg, &state.mods, &state.folders, m),
        host_pack_disabled_dir(game_path, cfg, m),
    ) else {
        return Err(format!(
            "'{}' is a content pack for a mod that is no longer installed",
            m.name
        ));
    };
    let (from, to) = if enable {
        (disabled, active)
    } else {
        (active, disabled)
    };
    // A pack that is already at the destination only needs its record corrected.
    let moved = if from.is_dir() {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("could not prepare the destination folder: {e}"))?;
        }
        fs::rename(&from, &to).map_err(|e| format!("could not move {}: {e}", log_name(&from)))?;
        true
    } else if !to.is_dir() {
        return Err(format!(
            "'{}' is no longer where Modrex installed it",
            m.name
        ));
    } else {
        false
    };

    for x in state.mods.iter_mut() {
        if x.uid == uid {
            x.enabled = enable;
        }
    }
    let Err(e) = save_state(state_path, state) else {
        return Ok(());
    };
    let failure = save_error(e);
    if !moved {
        return Err(failure);
    }
    Err(match fs::rename(&to, &from) {
        Ok(()) => failure,
        Err(undo) => {
            format!("{failure}; the pack was moved and could not be put back either: {undo}")
        }
    })
}

/// Copies src to dest, plus any companion sharing src's stem, as one unit.
///
/// A missing companion is normal. A companion that fails to copy is not: an Unreal pak
/// mounts the container its ucas and utoc hold, so a pak installed without them is a mod the
/// game loads and cannot read. The outputs this call created are removed, leaving a
/// destination that already existed alone, since undoing an overwrite would need a copy of
/// what was there.
pub(super) fn copy_file_with_sidecars(
    src: &Path,
    dest: &Path,
    main_ext: &str,
    companions: &[&str],
) -> Result<(), String> {
    remove_stale_companions(src, dest, main_ext, companions)?;
    let dest_existed = dest.exists();
    fs::copy(src, dest).map_err(|e| format!("could not copy {}: {e}", log_name(src)))?;
    let mut created: Vec<std::path::PathBuf> = Vec::new();
    if !dest_existed {
        created.push(dest.to_path_buf());
    }
    for ext in companions {
        let Some(sidecar) = sidecar_path(src, main_ext, ext) else {
            continue;
        };
        if !sidecar.exists() {
            continue;
        }
        let Some(dest_sidecar) = sidecar_path(dest, main_ext, ext) else {
            continue;
        };
        let sidecar_existed = dest_sidecar.exists();
        if let Err(e) = fs::copy(&sidecar, &dest_sidecar) {
            let failed = format!("could not copy {}: {e}", log_name(&sidecar));
            let leftovers: Vec<String> = created
                .iter()
                .rev()
                .filter_map(|p| {
                    fs::remove_file(p)
                        .err()
                        .map(|e| format!("{}: {e}", log_name(p)))
                })
                .collect();
            if leftovers.is_empty() {
                return Err(failed);
            }
            return Err(format!(
                "{failed}; and the partial copy could not be cleaned up: {}",
                leftovers.join("; ")
            ));
        }
        if !sidecar_existed {
            created.push(dest_sidecar);
        }
    }
    Ok(())
}

// A companion is only valid beside the pak it was built with, so one at the destination
// that the incoming pak does not ship would load the old container with the new pak. It
// goes before anything is copied, so a removal that fails leaves the old set whole.
fn remove_stale_companions(
    src: &Path,
    dest: &Path,
    main_ext: &str,
    companions: &[&str],
) -> Result<(), String> {
    for ext in companions {
        let (Some(sidecar), Some(dest_sidecar)) = (
            sidecar_path(src, main_ext, ext),
            sidecar_path(dest, main_ext, ext),
        ) else {
            continue;
        };
        let check = |path: &Path| {
            path.try_exists()
                .map_err(|e| format!("could not check {}: {e}", log_name(path)))
        };
        if check(&sidecar)? || !check(&dest_sidecar)? {
            continue;
        }
        fs::remove_file(&dest_sidecar)
            .map_err(|e| format!("could not remove the old {}: {e}", log_name(&dest_sidecar)))?;
    }
    Ok(())
}

/// Renames from to to, plus any companion sharing from's stem, as one unit.
///
/// Used by enable and disable, which move a mod between the active and disabled locations. A
/// companion left behind would split the mod across both, so the moves already made are put
/// back. The failure is reported either way: a move that had to be undone did not happen.
pub(super) fn rename_with_sidecars(
    from: &Path,
    to: &Path,
    main_ext: &str,
    companions: &[&str],
) -> Result<(), String> {
    fs::rename(from, to).map_err(|e| format!("could not move {}: {e}", log_name(from)))?;
    let mut moved = vec![(to.to_path_buf(), from.to_path_buf())];
    for ext in companions {
        let Some(sidecar) = sidecar_path(from, main_ext, ext) else {
            continue;
        };
        if !sidecar.exists() {
            continue;
        }
        let Some(to_sidecar) = sidecar_path(to, main_ext, ext) else {
            continue;
        };
        if let Err(e) = fs::rename(&sidecar, &to_sidecar) {
            let failed = format!("could not move {}: {e}", log_name(&sidecar));
            return Err(match put_back(&moved) {
                Ok(()) => failed,
                Err(undo) => format!("{failed}; and putting the mod back failed: {undo}"),
            });
        }
        moved.push((to_sidecar, sidecar));
    }
    Ok(())
}

/// Removes path, plus any companion sharing its stem. A file that is already gone counts as
/// removed, so a second attempt picks up whatever the first one left.
///
/// Deletion has no counterpart to undo it, so a companion that will not go is reported and
/// the caller decides what that means for the mod's record.
pub(super) fn remove_file_with_sidecars(
    path: &Path,
    main_ext: &str,
    companions: &[&str],
) -> Result<(), String> {
    let remove = |file: &Path| match fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(format!("could not remove {}: {e}", log_name(file)))
        }
        _ => Ok(()),
    };
    remove(path)?;
    let problems: Vec<String> = companions
        .iter()
        .filter_map(|ext| sidecar_path(path, main_ext, ext))
        .filter_map(|sidecar| remove(&sidecar).err())
        .collect();
    if problems.is_empty() {
        return Ok(());
    }
    Err(problems.join("; "))
}

pub(super) fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let dest = dst.join(entry.file_name());
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_dir_all(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), &dest).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
