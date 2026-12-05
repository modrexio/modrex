//! Movie replacement using the format and destinations a game package declares.
//!
//! Destinations are the movie files the declared directory and its subfolders hold, named by
//! their path below it with forward slashes. Archive entry names identify payloads and never
//! decide a destination. The user maps each payload to a movie of the same format.

use super::resource_state::{
    hash_live_resource, live_content, open_live_resource, Content, Deployment, DeploymentBody,
    Manifest, MovieBaseline, MovieSlot, ResourceStore, Step,
};
use crate::commands::file_stamp::FileStamp;
use crate::commands::games::game_spec;
use crate::game_package::{MovieFormat, MovieReplacement};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

fn replacement(game_id: &str) -> Result<&'static MovieReplacement, String> {
    game_spec(game_id)
        .ok_or_else(|| format!("unknown game id '{game_id}'"))?
        .movie_replacement
        .ok_or_else(|| format!("movie replacement is not supported for '{game_id}'"))
}

/// The canonical Movies folder of the selected install.
///
/// The install root is canonicalized so a store or prefix symlink above it keeps working,
/// then the Movies folder must canonicalize to somewhere inside that root: a link that points
/// the folder elsewhere would hand Modrex write access outside the game.
pub(crate) fn movies_dir(
    game_id: &str,
    game_path: &str,
    launcher: Option<&str>,
) -> Result<PathBuf, String> {
    movies_dir_for(replacement(game_id)?, game_path, launcher)
}

fn movies_dir_for(
    replacement: &MovieReplacement,
    game_path: &str,
    launcher: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(store) =
        launcher.filter(|store| crate::commands::launchers::is_store_launcher(store))
    {
        if !replacement
            .storefronts
            .iter()
            .any(|allowed| allowed.provider() == store)
        {
            return Err(format!(
                "movie replacement is not verified for {store} installs yet"
            ));
        }
    }
    let sub = replacement.directory.join("/");
    let root = Path::new(game_path)
        .canonicalize()
        .map_err(|e| format!("the game folder could not be resolved: {e}"))?;
    let dir = root
        .join(&sub)
        .canonicalize()
        .map_err(|_| format!("this install has no {sub} folder"))?;
    if !dir.starts_with(&root) {
        return Err(format!(
            "{sub} links outside the game folder; Modrex will not write there"
        ));
    }
    Ok(dir)
}

/// The slots this install offers, sorted.
pub(crate) fn slot_inventory(game_id: &str, dir: &Path) -> Result<Vec<String>, String> {
    slot_inventory_for(replacement(game_id)?, dir)
}

fn slot_inventory_for(replacement: &MovieReplacement, dir: &Path) -> Result<Vec<String>, String> {
    let slots = listed_slots(replacement, dir)?;
    if slots.is_empty() {
        let extensions: Vec<_> = replacement
            .formats
            .iter()
            .map(|format| format!(".{}", format.extension()))
            .collect();
        return Err(format!(
            "{} has no {} movies. Verify the game files in your launcher to restore them, then try again",
            dir.display(),
            extensions.join(" or ")
        ));
    }
    Ok(slots)
}

/// The slots an existing pack may use. A pack keeps its own slots even when their files are
/// gone, because turning it off deletes a movie that did not exist before the pack wrote it.
pub(crate) fn pack_inventory(
    game_id: &str,
    dir: &Path,
    own: &[MovieSlot],
) -> Result<Vec<String>, String> {
    let replacement = replacement(game_id)?;
    let mut slots = listed_slots(replacement, dir)?;
    for slot in own {
        if !is_plain_slot(&slot.slot) {
            return Err(format!("{} is not a movie slot of this install", slot.slot));
        }
        let listed = slots
            .iter()
            .try_fold(false, |found, existing| -> Result<bool, String> {
                Ok(found || same_slot_name(existing, &slot.slot)?)
            })?;
        if !listed {
            slots.push(slot.slot.clone());
        }
    }
    Ok(slots)
}

fn listed_slots(replacement: &MovieReplacement, dir: &Path) -> Result<Vec<String>, String> {
    let mut slots = Vec::new();
    collect_slots(replacement, dir, "", &mut slots)?;
    for (index, slot) in slots.iter().enumerate() {
        for other in &slots[..index] {
            if same_slot_name(slot, other)? {
                return Err("The movie folder contains filenames that differ only in case. Resolve that conflict before replacing movies".into());
            }
        }
    }
    slots.sort();
    Ok(slots)
}

/// file_type does not follow links, so a linked subfolder is never entered.
fn collect_slots(
    replacement: &MovieReplacement,
    dir: &Path,
    prefix: &str,
    slots: &mut Vec<String>,
) -> Result<(), String> {
    for entry in
        std::fs::read_dir(dir).map_err(|e| format!("could not list {}: {e}", dir.display()))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        let slot = format!("{prefix}{name}");
        if file_type.is_dir() {
            collect_slots(replacement, &entry.path(), &format!("{slot}/"), slots)?;
            continue;
        }
        if file_type.is_file() && replacement.format_of(&name).is_some() {
            slots.push(slot);
        }
    }
    Ok(())
}

/// A slot is relative plain names joined by forward slashes. Its format is not checked, so a
/// recorded slot whose format the game does not declare can still be turned off.
fn is_plain_slot(slot: &str) -> bool {
    slot.split('/').all(|part| {
        let mut components = Path::new(part).components();
        matches!(
            (components.next(), components.next()),
            (Some(std::path::Component::Normal(name)), None) if name == part
        )
    })
}

fn same_slot_name(left: &str, right: &str) -> Result<bool, String> {
    if left.eq_ignore_ascii_case(right) {
        return Ok(true);
    }
    super::native_files::paths_equal(Path::new(left), Path::new(right))
}

pub(crate) fn has_movie_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// Validates a payload as the format of the movie it replaces, so a .bk2 file can never land in
/// an .mp4 slot. The name is a slot or a file name carrying the format's extension.
pub(crate) fn validate_payload(game_id: &str, name: &str, path: &Path) -> Result<(), String> {
    validate_payload_for(replacement(game_id)?, name, path)
}

pub(crate) fn validate_payload_for(
    replacement: &MovieReplacement,
    name: &str,
    path: &Path,
) -> Result<(), String> {
    match replacement
        .format_of(name)
        .ok_or_else(|| format!("{name} is not a movie format this game plays"))?
    {
        MovieFormat::Bink => validate_bink(path).map(|_| ()),
        MovieFormat::Mp4 => super::mp4::validate_mp4(path).map(|_| ()),
    }
}

/// What a movie shows, so a user can tell its slot from the others by length, size and sound.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MovieDetails {
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub sound: bool,
}

/// Reads a slot's movie through the same validator a payload for it must pass.
pub(crate) fn slot_details(game_id: &str, dir: &Path, slot: &str) -> Result<MovieDetails, String> {
    let mut path = dir.to_path_buf();
    path.extend(slot.split('/'));
    match replacement(game_id)?
        .format_of(slot)
        .ok_or_else(|| format!("{slot} is not a movie format this game plays"))?
    {
        MovieFormat::Bink => validate_bink(&path).map(|movie| movie.details),
        MovieFormat::Mp4 => super::mp4::validate_mp4(&path),
    }
}

/// Resolves a chosen slot, refusing symbolic links and Unix hard-link aliases.
pub(crate) fn slot_destination(
    dir: &Path,
    slot: &str,
    inventory: &[String],
) -> Result<PathBuf, String> {
    if !inventory.iter().any(|s| s == slot) {
        return Err(format!("{slot} is not a movie slot of this install"));
    }
    let mut dest = dir.to_path_buf();
    dest.extend(slot.split('/'));
    let parent = dest
        .parent()
        .expect("a slot names a file below the movie folder");
    if parent
        .canonicalize()
        .map_err(|e| format!("could not resolve the folder of {slot}: {e}"))?
        != parent
    {
        return Err(format!(
            "{slot} is inside a linked folder; Modrex will not write there"
        ));
    }
    let meta = match std::fs::symlink_metadata(&dest) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(dest),
        Err(e) => return Err(format!("could not inspect {}: {e}", dest.display())),
    };
    if !meta.file_type().is_file() {
        return Err(format!(
            "{slot} is not a regular file; Modrex will not replace it"
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() > 1 {
            return Err(format!(
                "{slot} is hard-linked elsewhere; replacing it would change another copy"
            ));
        }
    }
    Ok(dest)
}

/// Which Bink generation a payload's container declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinkGeneration {
    Bink1,
    Bink2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BinkMovie {
    pub generation: BinkGeneration,
    pub details: MovieDetails,
}

const BINK_MAX_WIDTH: u32 = 7680;
const BINK_MAX_HEIGHT: u32 = 4800;
const BINK_MAX_AUDIO_TRACKS: u32 = 256;
const BINK_MAX_FRAMES: u32 = 1_000_000;

/// Validates a Bink container, following FFmpeg's libavformat/bink.c probe and read_header.
///
/// Header, little-endian u32 fields: 0 signature (BIK or KB2 plus a revision byte), 4 file
/// size minus 8, 8 frame count, 12 largest frame size, 16 unused, 20 width, 24 height,
/// 28 fps numerator, 32 fps denominator, 36 video flags, 40 audio track count. BIK revision k
/// and KB2 revisions i, j, k and n carry one more u32. Each audio track then has a u32 max
/// decoded size, a u16 sample rate and u16 flags, and a u32 track id. The frame index follows
/// with one u32 per frame (bit 0 is the keyframe flag). The last frame ends at the file size.
///
/// FFmpeg does not know KB2n. Its layout was verified against the movies PAYDAY 3 ships since
/// its Unreal Engine 5.5 update.
///
/// This proves a structurally complete container, not that the game can play it: a zero-byte
/// or truncated file fails here, a valid 1-frame skip video passes.
pub(crate) fn validate_bink(path: &Path) -> Result<BinkMovie, String> {
    let mut file = File::open(path).map_err(|e| format!("could not read the movie: {e}"))?;
    let actual_len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut header = [0u8; 44];
    file.read_exact(&mut header)
        .map_err(|_| "the movie is empty or truncated".to_string())?;
    let u32_at = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let (generation, extra_field) = match (&header[0..3], header[3]) {
        (b"BIK", rev @ (b'b' | b'f' | b'g' | b'h' | b'i' | b'k')) => {
            (BinkGeneration::Bink1, rev == b'k')
        }
        (b"KB2", rev @ (b'a' | b'd' | b'f' | b'g' | b'h' | b'i' | b'j' | b'k' | b'n')) => (
            BinkGeneration::Bink2,
            matches!(rev, b'i' | b'j' | b'k' | b'n'),
        ),
        _ => return Err("the file is not a Bink 1 or Bink 2 movie".to_string()),
    };
    let file_size = u64::from(u32_at(&header, 4)) + 8;
    let frames = u32_at(&header, 8);
    let largest_frame = u64::from(u32_at(&header, 12));
    let (width, height) = (u32_at(&header, 20), u32_at(&header, 24));
    let (fps_num, fps_den) = (u32_at(&header, 28), u32_at(&header, 32));
    let audio_tracks = u32_at(&header, 40);
    if frames == 0 || frames > BINK_MAX_FRAMES {
        return Err("the movie declares an impossible frame count".to_string());
    }
    if width == 0 || width > BINK_MAX_WIDTH || height == 0 || height > BINK_MAX_HEIGHT {
        return Err("the movie declares an impossible frame size".to_string());
    }
    if fps_num == 0 || fps_den == 0 {
        return Err("the movie declares no frame rate".to_string());
    }
    if audio_tracks > BINK_MAX_AUDIO_TRACKS {
        return Err("the movie declares too many audio tracks".to_string());
    }
    if largest_frame > file_size {
        return Err("the movie's largest frame is bigger than the file".to_string());
    }
    if actual_len != file_size {
        return Err("the movie's declared length does not match its bytes".to_string());
    }
    let tail_len =
        u64::from(extra_field) * 4 + u64::from(audio_tracks) * 12 + u64::from(frames) * 4;
    let mut tail = vec![0u8; tail_len as usize];
    file.read_exact(&mut tail)
        .map_err(|_| "the movie is truncated inside its frame index".to_string())?;
    let index = &tail[(tail_len - u64::from(frames) * 4) as usize..];
    let index_end = 44 + tail_len;
    let mut pos = u64::from(u32_at(index, 0) & !1);
    if pos < index_end {
        return Err("the movie's first frame overlaps its header".to_string());
    }
    for i in 0..frames as usize {
        let next = if i + 1 == frames as usize {
            file_size
        } else {
            u64::from(u32_at(index, (i + 1) * 4) & !1)
        };
        if next <= pos || next > file_size {
            return Err("the movie's frame index is invalid".to_string());
        }
        pos = next;
    }
    Ok(BinkMovie {
        generation,
        details: MovieDetails {
            seconds: f64::from(frames) * f64::from(fps_den) / f64::from(fps_num),
            width,
            height,
            sound: audio_tracks > 0,
        },
    })
}

/// What a destination should hold right now, from Modrex's own records.
fn expected_live(manifest: &Manifest, destination: &str, skip: &[&str]) -> Option<Content> {
    if let Some((_, slot)) = enabled_owner(manifest, destination, skip) {
        return Some(Content::Present {
            sha256: slot.payload_sha256.clone(),
            size: slot.payload_size,
        });
    }
    manifest
        .movie_baselines
        .iter()
        .find(|b| b.destination == destination)
        .map(|b| b.prior.clone())
}

fn enabled_owner<'a>(
    manifest: &'a Manifest,
    destination: &str,
    skip: &[&str],
) -> Option<(&'a Deployment, &'a MovieSlot)> {
    manifest
        .deployments
        .iter()
        .filter(|d| d.enabled && !skip.contains(&d.id.as_str()))
        .find_map(|d| match &d.body {
            DeploymentBody::Movie { slots } => slots
                .iter()
                .find(|s| s.destination == destination)
                .map(|s| (d, s)),
            DeploymentBody::Ini { .. } => None,
        })
}

pub(super) fn slots_of(d: &Deployment) -> &[MovieSlot] {
    match &d.body {
        DeploymentBody::Movie { slots } => slots,
        DeploymentBody::Ini { .. } => &[],
    }
}

fn baseline_prior(manifest: &Manifest, destination: &str) -> Option<Content> {
    manifest
        .movie_baselines
        .iter()
        .find(|b| b.destination == destination)
        .map(|b| b.prior.clone())
}

/// A planned movie operation: the file steps plus the manifest edit committing them.
pub(crate) struct MoviePlan {
    pub steps: Vec<Step>,
    pub new_baselines: Vec<MovieBaseline>,
    /// Enabled packs this operation disables because they overlap the one being applied.
    pub switched_off: Vec<String>,
    pub already_current: Vec<String>,
}

/// Plans a pack switch, preserving the first previous setup and refusing external changes.
/// movies_tests.rs enforces that preexisting equal files require neither writes nor baselines.
pub(crate) fn plan_apply(
    store: &ResourceStore,
    manifest: &Manifest,
    pack: &Deployment,
    replacing: Option<&str>,
) -> Result<MoviePlan, String> {
    let new_slots = slots_of(pack);
    let mut switched_off: Vec<String> = Vec::new();
    for slot in new_slots {
        if let Some((owner, _)) = enabled_owner(manifest, &slot.destination, &[pack.id.as_str()]) {
            if Some(owner.id.as_str()) != replacing && !switched_off.contains(&owner.id) {
                switched_off.push(owner.id.clone());
            }
        }
    }
    let mut leaving: Vec<&str> = switched_off.iter().map(String::as_str).collect();
    if let Some(old) = replacing {
        leaving.push(old);
    }

    let mut steps = Vec::new();
    let mut new_baselines = Vec::new();
    let mut already_current = Vec::new();
    let new_dests: HashSet<&str> = new_slots.iter().map(|s| s.destination.as_str()).collect();
    for id in &leaving {
        let Some(old) = manifest
            .deployments
            .iter()
            .find(|d| d.id == *id && d.enabled)
        else {
            continue;
        };
        for slot in slots_of(old) {
            if new_dests.contains(slot.destination.as_str()) {
                continue;
            }
            steps.push(restore_step(manifest, slot)?);
        }
    }
    for slot in new_slots {
        let dest = Path::new(&slot.destination);
        let live = live_content(dest)?;
        let after = Content::Present {
            sha256: slot.payload_sha256.clone(),
            size: slot.payload_size,
        };
        if expected_live(manifest, &slot.destination, &[pack.id.as_str()]).is_none()
            && live == after
        {
            already_current.push(slot.destination.clone());
            continue;
        }
        let before = match expected_live(manifest, &slot.destination, &[pack.id.as_str()]) {
            Some(expected) if expected == live => expected,
            Some(_) => return Err(diverged(&slot.slot)),
            None => {
                let captured = store.capture(dest)?;
                if captured != live {
                    return Err(diverged(&slot.slot));
                }
                new_baselines.push(MovieBaseline {
                    destination: slot.destination.clone(),
                    game_id: pack.game_id.clone(),
                    prior: captured.clone(),
                    captured_at: chrono::Utc::now().to_rfc3339(),
                });
                captured
            }
        };
        steps.push(Step {
            destination: dest.to_path_buf(),
            before,
            after,
        });
    }
    Ok(MoviePlan {
        steps,
        new_baselines,
        switched_off,
        already_current,
    })
}

/// Plans returning an enabled pack's slots to the previous setup.
pub(crate) fn plan_restore(manifest: &Manifest, pack: &Deployment) -> Result<Vec<Step>, String> {
    slots_of(pack)
        .iter()
        .map(|slot| restore_step(manifest, slot))
        .collect()
}

fn restore_step(manifest: &Manifest, slot: &MovieSlot) -> Result<Step, String> {
    let applied = Content::Present {
        sha256: slot.payload_sha256.clone(),
        size: slot.payload_size,
    };
    let dest = Path::new(&slot.destination);
    if live_content(dest)? != applied {
        return Err(diverged(&slot.slot));
    }
    let prior = baseline_prior(manifest, &slot.destination).ok_or_else(|| {
        format!(
            "Modrex has no saved previous setup for {}; nothing was changed",
            slot.slot
        )
    })?;
    Ok(Step {
        destination: dest.to_path_buf(),
        before: applied,
        after: prior,
    })
}

fn diverged(slot: &str) -> String {
    format!(
        "{slot} was changed outside Modrex (a store repair, game update or another tool); its current bytes were kept and nothing was written"
    )
}

/// Drops baselines no deployment references any more. Those destinations are back at
/// their previous setup by the time this runs.
pub(crate) fn prune_baselines(manifest: &mut Manifest) {
    let referenced: HashSet<String> = manifest
        .deployments
        .iter()
        .flat_map(|d| slots_of(d).iter().map(|s| s.destination.clone()))
        .collect();
    manifest
        .movie_baselines
        .retain(|b| referenced.contains(&b.destination));
}

#[derive(PartialEq, Eq, Hash)]
struct MovieStatusKey {
    destination: PathBuf,
    payload_sha256: String,
    payload_size: u64,
    stamp: FileStamp,
}

const MAX_MOVIE_STATUS_ENTRIES: usize = 256;
static MOVIE_STATUS_CONTENT: LazyLock<Mutex<HashMap<MovieStatusKey, Content>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// Only status can reuse a hash. A rewrite can preserve the stamp, so mutation checks read the bytes.
fn movie_status_content(dest: &Path, slot: &MovieSlot) -> Result<Content, String> {
    let Some(mut file) = open_live_resource(dest)? else {
        return Ok(Content::Absent);
    };
    let stamp = match file
        .metadata()
        .and_then(|meta| FileStamp::from_metadata(&meta))
    {
        Ok(stamp) => stamp,
        Err(error) => {
            log::debug!(
                "movies: status cache unavailable for {}: {error}",
                dest.display()
            );
            return hash_live_resource(dest, &mut file);
        }
    };
    let key = MovieStatusKey {
        destination: dest.to_owned(),
        payload_sha256: slot.payload_sha256.clone(),
        payload_size: slot.payload_size,
        stamp,
    };
    if let Some(content) = MOVIE_STATUS_CONTENT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&key)
        .cloned()
    {
        return Ok(content);
    }

    let content = hash_live_resource(dest, &mut file)?;
    match FileStamp::read(dest) {
        Ok(stamp) if stamp == key.stamp => {
            let mut cache = MOVIE_STATUS_CONTENT
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if cache.len() >= MAX_MOVIE_STATUS_ENTRIES {
                cache.clear();
            }
            cache.insert(key, content.clone());
        }
        Ok(_) => {}
        Err(error) => {
            log::debug!(
                "movies: could not refresh status stamp for {}: {error}",
                dest.display()
            );
        }
    }
    Ok(content)
}

/// Whether an enabled pack's slots still hold its payloads. Compares sizes before hashing so
/// a refresh after a store repair does not hash a whole stock movie.
pub(crate) fn pack_diverged(pack: &Deployment) -> Result<bool, String> {
    for slot in slots_of(pack) {
        let dest = Path::new(&slot.destination);
        match std::fs::metadata(dest) {
            Ok(meta) if meta.len() != slot.payload_size => return Ok(true),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(e) => return Err(format!("could not inspect {}: {e}", dest.display())),
        }
        let expected = Content::Present {
            sha256: slot.payload_sha256.clone(),
            size: slot.payload_size,
        };
        if movie_status_content(dest, slot)? != expected {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
#[path = "movies_tests.rs"]
mod tests;
