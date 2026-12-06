use super::engine::{
    join_subpath, legacy_backup_dir, set_aside_dir, ModEngineConfig, ModUnit, ScanTarget,
};
use super::moves::{folder_targets, Moves};
use super::naming::log_name;
use super::naming::{apply_priority_prefix, hash_filename, make_uid, strip_priority_prefix};
use super::paths::{
    active_mod_path, disabled_base, disabled_mod_path, host_pack_dir, host_pack_disabled_dir,
    mods_base,
};
use super::types::{InstalledMod, ModFolder, ModsState, UpdateStatus};
use super::ue4ss_modstxt;
use crate::commands::sources;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Modrex's own record of what it installed, kept inside the primary target's mods dir.
pub const STATE_FILENAME: &str = ".modrex.json";

/// Bump when a save holds data an older build would drop or misread.
const STATE_SCHEMA_VERSION: u32 = 1;

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionedState<'a> {
    schema_version: u32,
    #[serde(flatten)]
    state: &'a ModsState,
}

pub fn get_folder_path(folders: &[ModFolder], folder_id: Option<&str>) -> Option<String> {
    let mut folder_id = folder_id?;
    let mut visited = HashSet::new();
    let mut parts = Vec::new();
    loop {
        if !visited.insert(folder_id) {
            return None;
        }
        let Some(folder) = folders.iter().find(|folder| folder.id == folder_id) else {
            break;
        };
        parts.push(folder.disk_name.as_str());
        let Some(parent) = folder.parent_id.as_deref() else {
            break;
        };
        folder_id = parent;
    }
    if parts.is_empty() {
        return None;
    }
    parts.reverse();
    Some(parts.join("/"))
}

// State files written before update_status existed encoded these two states in the version
// string itself. Neither is a plausible real version, so a match is unambiguous. Clearing
// the version afterwards is what stops the sentinel being displayed or compared as one.
fn migrate_version_sentinels(m: &mut InstalledMod) {
    let migrated = match m.version.as_str() {
        "unknown" => UpdateStatus::Unknown,
        "outdated" => UpdateStatus::Outdated,
        _ => return,
    };
    m.update_status = migrated;
    m.version = String::new();
}

// State files can carry a catalog link no catalog serves: a dropped archive's placeholder id
// recorded as a ModWorkshop link, or a local shared package's uid read back as one. Such a
// record waits forever for metadata and is never identified, since a recorded link and the
// identity derived from it stop every identification pass.
fn drop_unservable_catalog_link(cfg: &ModEngineConfig, m: &mut InstalledMod) {
    let Some(remote_id) = m.remote_id.clone() else {
        return;
    };
    let servable = match m.source.as_str() {
        "modworkshop" => remote_id.parse::<u32>().is_ok_and(|id| id > 0),
        "local" => false,
        _ => true,
    };
    if servable {
        return;
    }
    if m.identity
        .as_ref()
        .is_some_and(|identity| identity.key == remote_id)
    {
        m.identity = None;
    }
    // The placeholder is the hash of the archive's name, which every entry was named after.
    if hash_filename(&m.name).to_string() == remote_id {
        let file = strip_priority_prefix(&m.filename);
        m.name = match &cfg.target_for(m.location.as_deref()).unit {
            ModUnit::File { extension, .. } => file
                .strip_suffix(&format!(".{extension}"))
                .unwrap_or(file)
                .to_string(),
            ModUnit::Directory { .. } | ModUnit::Bundle { .. } => file.to_string(),
        };
    }
    m.remote_id = None;
    m.file_remote_id = None;
    m.id = hash_filename(&m.filename);
    m.update_status = UpdateStatus::Unknown;
}

/// Why a state file could not be loaded.
///
/// The two cases need opposite handling and must not be collapsed. An unreadable file is
/// intact and often readable again moments later (a virus scanner or another process holding
/// it), so nothing may replace it and no recovery copy may be made. Invalid content will not
/// repair itself, but replacing it with a reconstruction still loses the folders, ordering and
/// per-mod metadata only that file holds. Either way the file stays exactly where it is.
///
/// Messages carry no path: they reach the interface through command errors.
#[derive(Debug)]
pub enum StateLoadError {
    Unreadable(std::io::Error),
    Invalid(String),
    Newer,
}

impl std::fmt::Display for StateLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(e) => write!(f, "the installed-mod list could not be read: {e}"),
            Self::Invalid(reason) => write!(f, "the installed-mod list is not valid: {reason}"),
            Self::Newer => write!(
                f,
                "the installed-mod list was saved by a newer version of Modrex; update Modrex to change it"
            ),
        }
    }
}

/// Deserializes one declared collection, rejecting the whole load if any element fails.
///
/// An absent key stays an empty list because a state file has always been allowed to omit
/// one. A present key that is not an array, or an element that does not fit the current
/// schema, invalidates the load: dropping the element instead would silently discard a mod
/// or a folder and the next save would persist that loss.
fn read_collection<T: serde::de::DeserializeOwned>(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Vec<T>, StateLoadError> {
    let Some(value) = object.get(key) else {
        return Ok(Vec::new());
    };
    let Some(array) = value.as_array() else {
        return Err(StateLoadError::Invalid(format!("'{key}' is not a list")));
    };
    array
        .iter()
        .enumerate()
        .map(|(i, v)| {
            serde_json::from_value(v.clone()).map_err(|e| {
                StateLoadError::Invalid(format!("{key} entry {} is not valid: {e}", i + 1))
            })
        })
        .collect()
}

// A file without the key predates versioning and reads as version 0.
fn check_schema_version(
    object: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), StateLoadError> {
    let Some(value) = object.get("schemaVersion") else {
        return Ok(());
    };
    let Some(version) = value.as_u64() else {
        return Err(StateLoadError::Invalid(
            "'schemaVersion' is not a number".to_string(),
        ));
    };
    if version > u64::from(STATE_SCHEMA_VERSION) {
        return Err(StateLoadError::Newer);
    }
    Ok(())
}

pub fn read_state(state_path: &Path) -> Result<ModsState, StateLoadError> {
    // Taken from the read itself rather than a separate exists() check, so a file appearing or
    // vanishing between the two cannot be mistaken for the other case.
    let content = match fs::read_to_string(state_path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ModsState::default()),
        Err(e) => return Err(StateLoadError::Unreadable(e)),
    };
    let parsed: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| StateLoadError::Invalid(e.to_string()))?;
    let Some(object) = parsed.as_object() else {
        return Err(StateLoadError::Invalid(
            "the top level is not a JSON object".to_string(),
        ));
    };
    check_schema_version(object)?;

    let folders = read_collection(object, "folders")?;
    let mut mods: Vec<InstalledMod> = read_collection(object, "mods")?;
    for m in mods.iter_mut() {
        if m.uid.is_empty() {
            m.uid = make_uid(m.file_id, &m.filename);
        }
        migrate_version_sentinels(m);
    }
    assign_legacy_install_ids(&mut mods);

    Ok(ModsState { folders, mods })
}

/// Gives every record written before install_id existed an id derived from its uid.
///
/// Derived rather than random, so the same file reads with the same ids every time even when
/// nothing saves it in between. Two rows can share a uid in a file that old, and the later
/// ones also take their position, or they would share an id. A record repeating an id an
/// earlier record holds gets a derived one as well, because a profile names a record by it.
fn assign_legacy_install_ids(mods: &mut [InstalledMod]) {
    let mut taken = HashSet::new();
    let keeps: Vec<bool> = mods
        .iter()
        .map(|m| !m.install_id.is_empty() && taken.insert(m.install_id.clone()))
        .collect();
    for (position, m) in mods.iter_mut().enumerate() {
        if keeps[position] {
            continue;
        }
        let mut id = legacy_install_id(&m.uid);
        if taken.contains(&id) {
            id = legacy_install_id(&format!("{}\0{position}", m.uid));
        }
        taken.insert(id.clone());
        m.install_id = id;
    }
}

// The namespace keeps these ids apart from any other value hashed the same way. Changing it
// gives every record from an older state file a new id on its next read.
const LEGACY_INSTALL_ID_NAMESPACE: &str = "modrex.install-id.v1";

fn legacy_install_id(uid: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::new()
        .chain_update(LEGACY_INSTALL_ID_NAMESPACE)
        .chain_update([0])
        .chain_update(uid)
        .finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_custom_bytes(bytes)
        .into_uuid()
        .to_string()
}

pub(super) fn read_state_for_game(
    game_path: &str,
    state_path: &Path,
    cfg: &ModEngineConfig,
) -> Result<ModsState, StateLoadError> {
    let mut state = read_state(state_path)?;
    for m in state.mods.iter_mut() {
        drop_unservable_catalog_link(cfg, m);
    }
    if !cfg
        .targets
        .iter()
        .any(|target| target.shared_paks.is_some())
    {
        return Ok(state);
    }
    let mut folders = HashMap::new();
    for (index, folder) in state.folders.iter().enumerate() {
        if folders.insert(folder.id.as_str(), index).is_some() {
            return Err(StateLoadError::Invalid("folder IDs are duplicated".into()));
        }
    }
    let mut parents = Vec::with_capacity(state.folders.len());
    for folder in &state.folders {
        let parent = folder
            .parent_id
            .as_deref()
            .map(|parent| {
                folders.get(parent).copied().ok_or_else(|| {
                    StateLoadError::Invalid("a folder references a missing parent".into())
                })
            })
            .transpose()?;
        parents.push(parent);
    }
    let mut complete = vec![false; parents.len()];
    let mut visiting = vec![false; parents.len()];
    let mut branch = Vec::new();
    for index in 0..parents.len() {
        let mut next = Some(index);
        while let Some(index) = next {
            if complete[index] {
                break;
            }
            if visiting[index] {
                return Err(StateLoadError::Invalid(
                    "folder parents contain a cycle".into(),
                ));
            }
            visiting[index] = true;
            branch.push(index);
            next = parents[index];
        }
        for index in branch.drain(..) {
            visiting[index] = false;
            complete[index] = true;
        }
    }
    for entry in &state.mods {
        if entry
            .folder_id
            .as_deref()
            .is_some_and(|id| !folders.contains_key(id))
        {
            return Err(StateLoadError::Invalid(
                "a mod references a missing folder".into(),
            ));
        }
    }
    if cfg.primary().shared_paks.is_some() {
        let root = mods_base(game_path, cfg.primary());
        for folder in &state.folders {
            let relative = get_folder_path(&state.folders, Some(&folder.id))
                .expect("the folder graph was validated above");
            check_shared_state_path(game_path, &root, &root.join(relative))?;
        }
    }
    let mut owned_paths = Vec::<PathBuf>::new();
    for entry in &state.mods {
        let target = cfg.target_for(entry.location.as_deref());
        if target.shared_paks.is_none() {
            continue;
        }
        let folder = get_folder_path(&state.folders, entry.folder_id.as_deref());
        let path = active_mod_path(game_path, &entry.filename, folder.as_deref(), target);
        check_shared_state_path(game_path, &mods_base(game_path, target), &path)?;
        let resolved = super::native_files::resolve_existing_ancestor(&path)
            .map_err(StateLoadError::Invalid)?;
        for owned in &owned_paths {
            if super::native_files::paths_equal(&resolved, owned)
                .map_err(StateLoadError::Invalid)?
            {
                return Err(StateLoadError::Invalid(
                    "multiple mods own the same Pak path".into(),
                ));
            }
        }
        owned_paths.push(resolved);
    }
    Ok(state)
}

fn check_shared_state_path(
    game_path: &str,
    root: &Path,
    path: &Path,
) -> Result<(), StateLoadError> {
    super::native_files::check_contained_path(Path::new(game_path), path)
        .map_err(StateLoadError::Invalid)?;
    if !path.starts_with(root) {
        return Err(StateLoadError::Invalid(
            "a mod path leaves its shared Paks directory".into(),
        ));
    }
    Ok(())
}

/// One wording for a failed persist, so the interface reads the same wherever it surfaces.
/// Carries no path, for the reason given on StateLoadError.
pub fn save_error(e: std::io::Error) -> String {
    format!("the installed-mod list could not be saved: {e}")
}

#[cfg(test)]
thread_local! {
    static STATE_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn save_state(state_path: &Path, state: &ModsState) -> std::io::Result<()> {
    write_state(state_path, &state_body(state)?)
}

fn state_body(state: &ModsState) -> std::io::Result<Vec<u8>> {
    serde_json::to_vec_pretty(&VersionedState {
        schema_version: STATE_SCHEMA_VERSION,
        state,
    })
    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn write_state(state_path: &Path, body: &[u8]) -> std::io::Result<()> {
    let parent = state_path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the mod list path has no parent directory",
        )
    })?;
    fs::create_dir_all(parent)?;
    let tmp = temporary_state_path(state_path);
    // Exclusive creation keeps a pre-existing link from redirecting the state write.
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let written = file.write_all(body);
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    if let Err(e) = fs::rename(&tmp, state_path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(test)]
    STATE_WRITES.with(|writes| writes.set(writes.get() + 1));
    Ok(())
}

pub(super) fn temporary_state_path(state_path: &Path) -> PathBuf {
    let mut tmp_name = state_path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("state"))
        .to_os_string();
    tmp_name.push(".tmp");
    state_path.with_file_name(tmp_name)
}

fn compact_folder_priorities(
    folders: &[ModFolder],
    game_path: &str,
    cfg: &ModEngineConfig,
    state_path: &Path,
    mods: &[InstalledMod],
) -> (Vec<ModFolder>, bool, bool) {
    let mut compacted = folders.to_vec();
    let mut any_changed = false;
    let mut checkpoint_current = false;

    let parent_ids: std::collections::BTreeSet<Option<String>> = {
        let mut ids = std::collections::BTreeSet::new();
        ids.insert(None);
        for f in folders {
            ids.insert(f.parent_id.clone());
        }
        ids
    };

    for parent_id in parent_ids {
        let mut siblings: Vec<(usize, i64)> = compacted
            .iter()
            .enumerate()
            .filter(|(_, f)| f.parent_id == parent_id)
            .map(|(i, f)| (i, f.priority))
            .collect();
        siblings.sort_by_key(|&(_, p)| p);

        for (rank, &(idx, _)) in siblings.iter().enumerate() {
            let new_priority = (rank + 1) as i64;
            let f = &compacted[idx];
            if f.priority == new_priority {
                continue;
            }
            let targets = match folder_targets(cfg, &compacted, mods, &f.id) {
                Ok(targets) => targets,
                Err(error) => {
                    log::warn!(
                        "compact_folder_priorities: {} folder {}: {error}",
                        cfg.game_id,
                        f.id
                    );
                    continue;
                }
            };
            if !cfg.primary().priority_prefix_enabled() || targets.is_empty() {
                compacted[idx].priority = new_priority;
                any_changed = true;
                checkpoint_current = false;
                continue;
            }

            let old_folder = f.clone();
            let old_disk_name = f.disk_name.clone();
            let new_disk_name =
                apply_priority_prefix(strip_priority_prefix(&old_disk_name), new_priority);
            let old_rel = get_folder_path(&compacted, Some(&compacted[idx].id))
                .expect("the folder graph was validated when reading state");
            compacted[idx].priority = new_priority;
            compacted[idx].disk_name = new_disk_name;
            let new_rel = get_folder_path(&compacted, Some(&compacted[idx].id))
                .expect("the folder graph was validated when reading state");
            let result = (|| {
                let mut moves = Moves::for_game(game_path, cfg)?;
                moves.folder(game_path, &targets, &old_rel, &new_rel)?;
                moves.run()?.save(
                    state_path,
                    &ModsState {
                        folders: compacted.clone(),
                        mods: mods.to_vec(),
                    },
                )
            })();
            if let Err(error) = result {
                log::warn!(
                    "compact_folder_priorities: {} folder {} from {} to {}: {error}",
                    cfg.game_id,
                    old_folder.id,
                    old_rel,
                    new_rel
                );
                compacted[idx] = old_folder;
                continue;
            }
            any_changed = true;
            checkpoint_current = true;
        }
    }

    (compacted, any_changed, checkpoint_current)
}

#[cfg(test)]
#[test]
fn compacting_metadata_preserves_author_folder_names_without_filename_ordering() {
    let temp = tempfile::TempDir::new().unwrap();
    let cfg = super::engine::engine_for_game("cb").unwrap();
    let active = mods_base(temp.path().to_str().unwrap(), cfg.primary());
    let manual = active.join("001_Manual");
    fs::create_dir_all(&manual).unwrap();
    fs::write(manual.join("Mod.pak"), b"manual mod").unwrap();
    fs::write(manual.join("settings.json"), b"author settings").unwrap();
    let folder = ModFolder {
        id: "manual".into(),
        display_name: "Manual".into(),
        disk_name: "001_Manual".into(),
        priority: 9,
        parent_id: None,
    };
    let (folders, changed, checkpoint_current) = compact_folder_priorities(
        &[folder],
        temp.path().to_str().unwrap(),
        cfg,
        &temp.path().join(STATE_FILENAME),
        &[],
    );
    assert!(changed);
    assert!(!checkpoint_current);
    assert_eq!(folders[0].priority, 1);
    assert_eq!(folders[0].disk_name, "001_Manual");
    assert_eq!(fs::read(manual.join("Mod.pak")).unwrap(), b"manual mod");
    assert_eq!(
        fs::read(manual.join("settings.json")).unwrap(),
        b"author settings"
    );
    assert!(!active.join("Manual").exists());
}

/// Permission to write the state file back, held only when it could be read.
///
/// A scan can always rebuild a mod list, but writing that rebuild over a file Modrex failed to
/// read would replace the folders, ordering and per-mod metadata that live only in the file.
/// Every writeback in get_installed goes through this rather than through a flag each exit has
/// to remember to check, so a new exit cannot persist a rebuild by omission.
#[derive(Clone, Copy, Debug)]
pub enum Writeback {
    Allowed,
    Unreadable,
    Newer,
}

impl Writeback {
    /// True when the state could not be used, which is what get_installed reports to the interface.
    pub fn blocked(self) -> bool {
        !matches!(self, Self::Allowed)
    }

    /// True when the block is a file saved by a newer version of Modrex.
    pub fn newer(self) -> bool {
        matches!(self, Self::Newer)
    }

    /// Saves changed state when the scan could read the state it started from.
    /// Save failures are logged so the scan result can still be shown.
    pub fn save(self, state_path: &Path, state: &ModsState, what: &str) {
        if self.blocked() {
            return;
        }
        let result = state_body(state).and_then(|body| {
            match fs::read(state_path) {
                Ok(on_disk) if on_disk == body => return Ok(()),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => log::warn!("get_installed: could not compare {what} with disk: {e}"),
            }
            write_state(state_path, &body)
        });
        if let Err(e) = result {
            log::warn!("get_installed: could not persist {what}: {e}");
        }
    }
}

/// Loads the state a scan starts from, degrading to an empty one that must not be written back.
pub fn load_for_scan(
    game_path: &str,
    state_path: &Path,
    cfg: &ModEngineConfig,
) -> (ModsState, Writeback) {
    match reconcile_state(game_path, state_path, cfg) {
        Ok(state) => (state, Writeback::Allowed),
        Err(e) => {
            log::warn!("get_installed: {e}");
            let writeback = match e {
                StateLoadError::Newer => Writeback::Newer,
                _ => Writeback::Unreadable,
            };
            (ModsState::default(), writeback)
        }
    }
}

/// Whether this record is the one tracking a mod of that name in that target.
fn claims(m: &InstalledMod, target: &ScanTarget, name: &str) -> bool {
    m.filename == name && m.location.as_deref() == Some(target.tag)
}

/// The given name, or the first numbered variant of it that nothing in dir holds.
fn free_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|candidate| !dir.join(candidate).exists())
        .expect("the range is unbounded")
}

/// Moves UE4SS sub-mods out of the folder beside the game executable and into the one the
/// loader's own directory holds, which is where UE4SS 3.x reads them from.
///
/// One-time and best effort. A mod left behind is not lost, but nothing reads it and nothing
/// scans for it either, so it would sit on disk belonging to no one. mods.txt is deliberately
/// not moved, because the loader ships its own with AllowModsMod enabled and an older copy
/// written over it would turn the pak-mod bypass off.
fn migrate_ue4ss_mods_folder(game_path: &str, cfg: &ModEngineConfig, mods: &mut [InstalledMod]) {
    let Some(target) = cfg.targets.iter().find(|t| t.tag == "ue4ss_mods") else {
        return;
    };
    // Only the layout this migration is about: a target sitting in the loader's own UE4SS
    // folder, whose previous home was the Mods folder one level up. Read off the declared path
    // rather than walked back from it, so a game whose target was never moved is untouched
    // instead of being handed a parent directory that means nothing.
    let Some(legacy) = legacy_ue4ss_mods_dir(game_path, target) else {
        return;
    };
    if !legacy.is_dir() {
        return;
    }
    let new_dir = mods_base(game_path, target);
    // With UE4SS.dll beside the game this is the folder UE4SS reads, not a legacy one.
    if same_dir(&legacy, &new_dir) {
        return;
    }
    let Ok(entries) = fs::read_dir(&legacy) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == "mods.txt" {
            continue;
        }
        // Two folders of one name, and only one of them can hold it. Comparing their
        // contents cannot settle which the record meant either: two mods routinely share a
        // bootstrap script, so equal bytes there prove nothing about the rest. So the mod
        // being moved takes a free name instead, and the record follows it. Nothing is
        // deleted, nothing is left where the scan cannot see it, and the mod already standing
        // at the destination keeps both its name and its files.
        let name = name.to_string_lossy().into_owned();
        let installed_as = free_name(&new_dir, &name);
        let to = new_dir.join(&installed_as);
        if let Err(e) = fs::create_dir_all(&new_dir) {
            log::warn!("migrate ue4ss mods: create_dir_all: {e}");
            return;
        }
        if let Err(e) = fs::rename(entry.path(), &to) {
            log::warn!("migrate ue4ss mods {}: {e}", log_name(&entry.path()));
            continue;
        }
        if installed_as == name {
            continue;
        }
        log::warn!(
            "migrate ue4ss mods: '{name}' was already taken at the new path, so the tracked one moved as '{installed_as}'"
        );
        // The loader reads a mod by its folder name, so a renamed folder needs its own entry
        // or it would stop loading until the next toggle wrote one.
        let enabled = mods.iter_mut().find(|m| claims(m, target, &name)).map(|m| {
            m.filename = installed_as.clone();
            m.enabled
        });
        if let Some(enabled) = enabled {
            if let Err(e) =
                ue4ss_modstxt::set_enabled(&new_dir.join("mods.txt"), &installed_as, enabled)
            {
                log::warn!("migrate ue4ss mods: recording '{installed_as}': {e}");
            }
        }
    }
}

fn legacy_ue4ss_mods_dir(game_path: &str, target: &ScanTarget) -> Option<PathBuf> {
    let [before @ .., "UE4SS", "Mods"] = target.mods_subpath else {
        return None;
    };
    Some(join_subpath(game_path, before).join("Mods"))
}

/// 0.15.2 kept UE4SS sub-mods in the declared default UE4SS/Mods whatever build and layout
/// was installed. A name already at the destination is never renamed beside it, because UE4SS
/// would load both: an identical copy is deleted and a differing one stays put.
fn migrate_to_live_ue4ss_mods(game_path: &str, cfg: &ModEngineConfig) {
    let Some(target) = cfg.targets.iter().find(|t| t.tag == "ue4ss_mods") else {
        return;
    };
    let old_mods = join_subpath(game_path, target.mods_subpath);
    let live = mods_base(game_path, target);
    if !old_mods.is_dir() || same_dir(&old_mods, &live) {
        return;
    }
    move_sub_mod_dirs(&old_mods, &live);
    if let (Some(old_backup), Some(live_backup)) = (
        target
            .legacy_backup_subpath
            .map(|subpath| join_subpath(game_path, subpath)),
        legacy_backup_dir(game_path, target),
    ) {
        move_sub_mod_dirs(&old_backup, &live_backup);
        remove_if_empty(&old_backup);
    }
    if let Some(legacy) = legacy_ue4ss_mods_dir(game_path, target) {
        if !same_dir(&legacy, &live) {
            remove_if_empty(&legacy);
        }
    }
    let game = Path::new(game_path);
    for dir in old_mods.ancestors().take_while(|dir| *dir != game) {
        if !remove_if_empty(dir) {
            break;
        }
    }
}

/// Canonical, so Windows casing cannot make one folder look like two.
fn same_dir(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn move_sub_mod_dirs(from: &Path, to: &Path) {
    let entries = match fs::read_dir(from) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            log::warn!("migrate ue4ss mods: read {}: {e}", log_name(from));
            return;
        }
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let dest = to.join(entry.file_name());
        if dest.exists() {
            drop_duplicate(&entry.path(), &dest);
            continue;
        }
        if let Err(e) = fs::create_dir_all(to) {
            log::warn!("migrate ue4ss mods: create {}: {e}", log_name(to));
            return;
        }
        if let Err(e) = fs::rename(entry.path(), &dest) {
            log::warn!("migrate ue4ss mods {}: {e}", log_name(&entry.path()));
        }
    }
}

fn drop_duplicate(stray: &Path, kept: &Path) {
    match same_tree(stray, kept) {
        Ok(true) => {
            if let Err(e) = fs::remove_dir_all(stray) {
                log::warn!("migrate ue4ss mods: remove {}: {e}", log_name(stray));
            }
        }
        Ok(false) => log::warn!(
            "migrate ue4ss mods: {} differs from the copy already in place, so it stays",
            log_name(stray)
        ),
        Err(e) => log::warn!("migrate ue4ss mods: compare {}: {e}", log_name(stray)),
    }
}

/// Anything but plain files and folders, links included, counts as a difference.
fn same_tree(a: &Path, b: &Path) -> std::io::Result<bool> {
    let names = |dir: &Path| -> std::io::Result<Vec<std::ffi::OsString>> {
        let mut names = fs::read_dir(dir)?
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<Result<Vec<_>, _>>()?;
        names.sort();
        Ok(names)
    };
    let entries = names(a)?;
    if entries != names(b)? {
        return Ok(false);
    }
    for name in entries {
        let (x, y) = (a.join(&name), b.join(&name));
        let (mx, my) = (fs::symlink_metadata(&x)?, fs::symlink_metadata(&y)?);
        let same = if mx.is_dir() && my.is_dir() {
            same_tree(&x, &y)?
        } else if mx.is_file() && my.is_file() {
            mx.len() == my.len() && fs::read(&x)? == fs::read(&y)?
        } else {
            false
        };
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

/// True when dir is gone afterwards, including when it never existed.
fn remove_if_empty(dir: &Path) -> bool {
    let mut entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
        Err(e) => {
            log::warn!("remove emptied ue4ss folder: read {}: {e}", log_name(dir));
            return false;
        }
    };
    if entries.next().is_some() {
        return false;
    }
    match fs::remove_dir(dir) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("remove emptied ue4ss folder {}: {e}", log_name(dir));
            false
        }
    }
}

/// Records of a mod at a path a newer file of the same mod also claims. Only one of them can
/// own the files there, and file ids grow with every upload. A bundle's filename is only its
/// mod's name, shared by every separate file of the mod, and bundle installs replace their
/// own predecessors by the files they share, so bundles are never matched here.
pub(crate) fn superseded_records(mods: &[InstalledMod]) -> HashSet<String> {
    mods.iter()
        .filter(|m| m.bundle.is_none())
        .filter(|m| {
            let (Some(_), Some(file_id)) = (m.remote_id.as_deref(), m.file_id) else {
                return false;
            };
            file_id > 0
                && mods.iter().any(|o| {
                    o.file_id.is_some_and(|newer| newer > file_id) && same_release_slot(m, o)
                })
        })
        .map(|m| m.uid.clone())
        .collect()
}

fn same_release_slot(a: &InstalledMod, b: &InstalledMod) -> bool {
    a.source == b.source
        && a.remote_id == b.remote_id
        && a.filename == b.filename
        && a.location == b.location
        && a.folder_id == b.folder_id
        && a.enabled == b.enabled
}

/// Gives the record that survives superseded_records the install_id of the oldest record it
/// supersedes. They are one installation recorded at several releases.
fn inherit_superseded_install_ids(mods: &mut [InstalledMod], superseded: &HashSet<String>) {
    let mut oldest: HashMap<usize, (i64, String)> = HashMap::new();
    for old in mods.iter().filter(|m| superseded.contains(&m.uid)) {
        let Some(heir) = mods
            .iter()
            .position(|m| !superseded.contains(&m.uid) && same_release_slot(old, m))
        else {
            continue;
        };
        let file_id = old
            .file_id
            .expect("superseded_records only returns records with a file id");
        let entry = oldest
            .entry(heir)
            .or_insert_with(|| (file_id, old.install_id.clone()));
        if file_id < entry.0 {
            *entry = (file_id, old.install_id.clone());
        }
    }
    for (heir, (_, install_id)) in oldest {
        mods[heir].install_id = install_id;
    }
}

/// Where the state file sits while mods are hidden for a launch. set_aside is the primary
/// target's folder from set_aside_dir.
pub fn hidden_state_path(set_aside: &Path, state_path: &Path, cfg: &ModEngineConfig) -> PathBuf {
    if cfg.primary().is_directory_unit() || cfg.primary().is_bundle() {
        // BLT: state file stays in mods/ because only user mod dirs were moved to backup.
        return state_path.to_path_buf();
    }
    // PD3: the entire mods folder was renamed, so the state file is inside the backup.
    set_aside.join(STATE_FILENAME)
}

// Nexus install UIDs carry both catalog IDs. A local shared package's uid has the same
// shape with a placeholder in it, so only Nexus uids are read. A positive Workshop record
// ID is the mod page ID. Other local keys cannot identify a download.
pub(super) fn restore_legacy_catalog_ids(m: &mut InstalledMod) -> bool {
    if m.remote_id.is_some() {
        return false;
    }
    if m.source == "modworkshop" && m.id > 0 {
        m.remote_id = Some(m.id.to_string());
        return true;
    }
    if m.source != "nexus" {
        return false;
    }
    let Some((mod_id, file_id)) = m
        .uid
        .strip_prefix("nexus:")
        .and_then(|ids| ids.split_once(':'))
    else {
        return false;
    };
    if mod_id.is_empty() || file_id.is_empty() {
        return false;
    }
    m.remote_id = Some(mod_id.to_string());
    m.file_remote_id = Some(file_id.to_string());
    true
}

pub fn reconcile_state(
    game_path: &str,
    state_path: &Path,
    cfg: &ModEngineConfig,
) -> Result<ModsState, StateLoadError> {
    let set_aside = cfg
        .primary()
        .shared_paks
        .is_none()
        .then(|| set_aside_dir(game_path, cfg.primary()))
        .flatten();
    if let Some(set_aside) = set_aside {
        return read_state_for_game(
            game_path,
            &hidden_state_path(&set_aside, state_path, cfg),
            cfg,
        );
    }

    let legacy = state_path.with_file_name(".pd3mm.json");
    let migrate_legacy = legacy.exists() && !state_path.exists();
    let mut state = read_state_for_game(
        game_path,
        if migrate_legacy { &legacy } else { state_path },
        cfg,
    )?;
    let native_guard = super::native_files::NativeGuard::load_for_scan(game_path, cfg)
        .map_err(StateLoadError::Invalid)?;
    native_guard
        .check_state_path(state_path)
        .map_err(StateLoadError::Invalid)?;
    if migrate_legacy {
        native_guard
            .check_path(&legacy)
            .map_err(StateLoadError::Invalid)?;
        fs::rename(&legacy, state_path).map_err(StateLoadError::Unreadable)?;
    }

    let mut protected = HashSet::new();
    for entry in &state.mods {
        let target = cfg.target_for(entry.location.as_deref());
        let folder = get_folder_path(&state.folders, entry.folder_id.as_deref());
        let active = active_mod_path(game_path, &entry.filename, folder.as_deref(), target);
        if native_guard
            .protects(&active)
            .map_err(StateLoadError::Invalid)?
        {
            protected.insert(entry.uid.clone());
            continue;
        }
        if target.shared_paks.is_some() {
            native_guard
                .check_file(&active)
                .map_err(StateLoadError::Invalid)?;
        }
    }
    state.mods.retain(|entry| !protected.contains(&entry.uid));

    // Identification by name can mark a mod outdated, so recover recorded IDs first.
    let mut identity_migrated = false;
    for m in state.mods.iter_mut() {
        identity_migrated |= restore_legacy_catalog_ids(m);
    }

    // A source-native entry's id must always be source_native_local_id(source, remote_id),
    // which is what a Nexus mod's card badge and its per-source update check both key off.
    // An entry whose id was reassigned to a cross-posted modworkshop listing stays stuck on
    // the wrong record: upgrade_negative_ids only looks at still-negative ids, so nothing
    // else notices. This repairs it on every load.
    let mut identity_id_repaired = false;
    for m in state.mods.iter_mut() {
        let Some(remote_id) = m.remote_id.as_deref() else {
            continue;
        };
        let expected = sources::source_native_local_id(&m.source, remote_id);
        if m.id != expected {
            m.id = expected;
            identity_id_repaired = true;
        }
    }
    let superseded = superseded_records(&state.mods);
    inherit_superseded_install_ids(&mut state.mods, &superseded);
    state.mods.retain(|m| !superseded.contains(&m.uid));
    let state = state;

    // Removes auto-discovered, never-installed entries whose directory has no scan_marker
    // file on disk, or whose name is on the target's excluded_names list. The first case
    // purges DAHM framework modules (base.lua, no mod.txt). The second purges UE4SS's
    // bundled framework sub-mods (e.g. ActorDumperMod), whose marker file is genuinely
    // present, so the first check alone never catches them. Entries with a file_id
    // (Modrex-installed) or a remote_id (identified against any source) are kept.
    let cleanup_removed: HashSet<String> = state
        .mods
        .iter()
        .filter(|m| {
            if m.file_id.is_some() || m.remote_id.is_some() {
                return false;
            }
            let target = cfg.target_for(m.location.as_deref());
            let ModUnit::Directory {
                scan_markers,
                excluded_names,
                ..
            } = &target.unit
            else {
                return false;
            };
            if excluded_names.contains(&m.filename.as_str()) {
                return true;
            }
            if scan_markers.is_empty() {
                return false;
            }
            // A disabled mod keeps its marker in the disabled folder, and dropping its record
            // there would bring it back as a new installation that no profile lists.
            let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
            let dirs = [
                active_mod_path(game_path, &m.filename, rel.as_deref(), target),
                disabled_mod_path(game_path, &m.filename, rel.as_deref(), target),
            ];
            !dirs
                .iter()
                .any(|dir| scan_markers.iter().any(|marker| dir.join(marker).exists()))
        })
        .map(|m| m.uid.clone())
        .collect();
    let cleanup_changed = !cleanup_removed.is_empty();
    let state = if cleanup_changed {
        let mods = state
            .mods
            .into_iter()
            .filter(|m| !cleanup_removed.contains(&m.uid))
            .collect();
        ModsState {
            mods,
            folders: state.folders,
        }
    } else {
        state
    };

    // Migrate legacy disabled paths: disabled/foo.pak becomes disabled/foo.pak.disabled
    let dis_dir = disabled_base(game_path, cfg.primary());
    let disabled_mods: Vec<InstalledMod> =
        state.mods.iter().filter(|m| !m.enabled).cloned().collect();
    for m in &disabled_mods {
        if cfg.target_for(m.location.as_deref()).shared_paks.is_some() {
            continue;
        }
        let folder_rel = get_folder_path(&state.folders, m.folder_id.as_deref());
        let new_path = disabled_mod_path(
            game_path,
            &m.filename,
            folder_rel.as_deref(),
            cfg.target_for(m.location.as_deref()),
        );
        let legacy = dis_dir.join(&m.filename);
        if !new_path.exists() && legacy.exists() {
            if let Some(rel) = &folder_rel {
                if let Err(e) = fs::create_dir_all(dis_dir.join(rel)) {
                    log::warn!("migrate legacy path: create_dir_all: {e}");
                }
            }
            if let Err(e) = fs::rename(&legacy, &new_path) {
                log::warn!("migrate legacy path {}: {e}", log_name(&legacy));
            }
        }
    }

    let mut state = state;
    migrate_ue4ss_mods_folder(game_path, cfg, &mut state.mods);
    migrate_to_live_ue4ss_mods(game_path, cfg);

    let checks: Vec<bool> = state
        .mods
        .iter()
        .map(|m| {
            // Host packs live inside another mod's folder (enabled) or our disabled area.
            if m.location
                .as_deref()
                .is_some_and(|l| l.starts_with("host:"))
            {
                let active = host_pack_dir(game_path, cfg, &state.mods, &state.folders, m)
                    .is_some_and(|p| p.exists());
                let disabled =
                    host_pack_disabled_dir(game_path, cfg, m).is_some_and(|p| p.exists());
                return active || disabled;
            }
            let target = cfg.target_for(m.location.as_deref());
            if target.is_bundle() {
                return super::bundle::is_complete(game_path, target, m);
            }
            let rel = get_folder_path(&state.folders, m.folder_id.as_deref());
            active_mod_path(game_path, &m.filename, rel.as_deref(), target).exists()
                || disabled_mod_path(game_path, &m.filename, rel.as_deref(), target).exists()
        })
        .collect();

    let reconciled: Vec<InstalledMod> = state
        .mods
        .iter()
        .zip(checks.iter())
        .map(|(m, &found)| {
            let mut m = m.clone();
            m.missing = if found { None } else { Some(true) };
            m
        })
        .collect();

    let state_changed = reconciled
        .iter()
        .zip(state.mods.iter())
        .any(|(r, o)| r.missing != o.missing);

    // Phantom: no mods, no child folders, and active directory absent.
    // Ignores the disabled directory so an empty leftover disabled/ subdir doesn't prevent cleanup.
    let phantom_ids: HashSet<String> = state
        .folders
        .iter()
        .filter(|f| {
            let has_mods = state
                .mods
                .iter()
                .any(|m| m.folder_id.as_deref() == Some(f.id.as_str()));
            let has_children = state
                .folders
                .iter()
                .any(|cf| cf.parent_id.as_deref() == Some(f.id.as_str()));
            if has_mods || has_children {
                return false;
            }
            get_folder_path(&state.folders, Some(f.id.as_str()))
                .map(|rel| {
                    cfg.targets
                        .iter()
                        .all(|target| !mods_base(game_path, target).join(&rel).exists())
                })
                .unwrap_or(true)
        })
        .map(|f| f.id.clone())
        .collect();

    let cleaned_folders: Vec<ModFolder> = if phantom_ids.is_empty() {
        state.folders.clone()
    } else {
        for f in state.folders.iter().filter(|f| phantom_ids.contains(&f.id)) {
            if let Some(rel) = get_folder_path(&state.folders, Some(f.id.as_str())) {
                for target in cfg.targets {
                    // remove_dir succeeds only on an empty directory.
                    let _ = fs::remove_dir(disabled_base(game_path, target).join(&rel));
                }
            }
        }
        state
            .folders
            .iter()
            .filter(|f| !phantom_ids.contains(&f.id))
            .cloned()
            .collect()
    };

    // Compact folder priorities to sequential (1, 2, 3, ...), repairing any gaps.
    let (final_folders, any_compacted, checkpoint_current) =
        compact_folder_priorities(&cleaned_folders, game_path, cfg, state_path, &reconciled);

    // A checkpoint includes the reconciled mods and all metadata changes before it.
    if !checkpoint_current
        && (state_changed
            || !protected.is_empty()
            || !phantom_ids.is_empty()
            || any_compacted
            || cleanup_changed
            || identity_migrated
            || identity_id_repaired
            || !superseded.is_empty())
    {
        native_guard
            .check_state_path(state_path)
            .map_err(StateLoadError::Invalid)?;
        // Folder path changes are persisted with rollback by compact_folder_priorities.
        // The remaining metadata is derived again on the next load.
        if let Err(e) = save_state(
            state_path,
            &ModsState {
                folders: final_folders.clone(),
                mods: reconciled.clone(),
            },
        ) {
            log::warn!("reconcile_state: could not persist the reconciled state: {e}");
        }
    }

    if reconciled.iter().any(|m| m.priority.is_none()) {
        let mut max_by_folder: HashMap<Option<String>, i64> = HashMap::new();
        for m in &reconciled {
            if let Some(p) = m.priority {
                let key = m.folder_id.clone();
                let entry = max_by_folder.entry(key).or_insert(0);
                *entry = (*entry).max(p);
            }
        }
        let migrated: Vec<InstalledMod> = reconciled
            .iter()
            .map(|m| {
                if m.priority.is_some() {
                    return m.clone();
                }
                let key = m.folder_id.clone();
                let entry = max_by_folder.entry(key).or_insert(0);
                *entry += 1;
                let mut m = m.clone();
                m.priority = Some(*entry);
                m
            })
            .collect();
        // Class C: the priority backfill recomputes identically on the next load.
        native_guard
            .check_state_path(state_path)
            .map_err(StateLoadError::Invalid)?;
        if let Err(e) = save_state(
            state_path,
            &ModsState {
                folders: final_folders.clone(),
                mods: migrated.clone(),
            },
        ) {
            log::warn!("reconcile_state: could not persist the priority backfill: {e}");
        }
        return Ok(ModsState {
            folders: final_folders,
            mods: migrated,
        });
    }

    Ok(ModsState {
        folders: final_folders,
        mods: reconciled,
    })
}

#[cfg(test)]
#[path = "shared_state_tests.rs"]
mod shared_state_tests;
