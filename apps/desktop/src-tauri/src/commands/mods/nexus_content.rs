//! Recognises an installed mod by comparing its own files with the archives on Nexus.
//!
//! Nexus has no search by a member's hash. It can search members by name and size, and it
//! publishes each archive's manifest, which lists every member with its hash. So the search
//! only finds candidates, and a mod is linked only to an archive whose manifest holds the
//! same bytes.

use super::bundle;
use super::engine::{ModUnit, ScanTarget};
use super::identify::collect_relative_files;
use super::identity::IdentityEvidence;
use super::naming::{published_names, sidecar_path};
use super::paths::{active_mod_path, disabled_mod_path};
use super::state::get_folder_path;
use super::types::{InstalledMod, ModFolder, UpdateStatus};
use crate::commands::nexus::{self, ContentHit, ContentKey, ManifestFile};
use chrono::Utc;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

// Three agreeing files already tell nearly every upload apart, and each one costs a search.
const SEARCHED_FILES: usize = 3;

/// One file an installed mod owns.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalFile {
    key: ContentKey,
    /// Where the file sits, from the mod's own folder down, slash separated.
    rel: String,
    path: PathBuf,
}

/// The files of one installed mod that tell which upload it came from. The first few are
/// searched and hashed, the rest only confirm that the upload covers the whole mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContentQuery {
    files: Vec<LocalFile>,
}

impl ContentQuery {
    // Settings, logs and notes change after an install, so they speak for a mod only when it
    // has nothing else.
    fn new(files: Vec<LocalFile>) -> Option<Self> {
        let files: Vec<_> = files.into_iter().filter(|f| f.key.size > 0).collect();
        let (mut files, edited): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|f| !is_often_rewritten(&f.rel));
        if files.is_empty() {
            files = edited;
        }
        files.sort_by(|a, b| (Reverse(a.key.size), &a.rel).cmp(&(Reverse(b.key.size), &b.rel)));
        (!files.is_empty()).then_some(Self { files })
    }

    fn searched(&self) -> &[LocalFile] {
        &self.files[..self.files.len().min(SEARCHED_FILES)]
    }
}

fn is_often_rewritten(rel: &str) -> bool {
    let extension = rel.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| {
        [
            "txt", "md", "log", "ini", "cfg", "json", "yaml", "yml", "toml", "db", "sqlite3",
            "bak", "tmp",
        ]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

fn local_file(names: Vec<String>, rel: String, path: PathBuf) -> Result<Option<LocalFile>, String> {
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => Ok(Some(LocalFile {
            key: ContentKey {
                names,
                size: meta.len(),
            },
            rel,
            path,
        })),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn last_part(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn local_files(
    game_path: &str,
    folders: &[ModFolder],
    target: &ScanTarget,
    m: &InstalledMod,
) -> Result<Vec<LocalFile>, String> {
    if target.is_bundle() {
        let files = bundle::current_files(game_path, target, m)?
            .into_iter()
            .map(|(rel, path)| local_file(vec![last_part(&rel).to_string()], rel, path))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(files.into_iter().flatten().collect());
    }

    let folder = get_folder_path(folders, m.folder_id.as_deref());
    let active = active_mod_path(game_path, &m.filename, folder.as_deref(), target);
    let path = if active.exists() {
        active
    } else {
        disabled_mod_path(game_path, &m.filename, folder.as_deref(), target)
    };
    match &target.unit {
        ModUnit::File {
            extension,
            disabled_suffix,
            priority_prefix,
            ..
        } => pak_files(
            &path,
            extension,
            target.companions,
            disabled_suffix,
            *priority_prefix,
            m.archive_member.as_deref(),
        ),
        ModUnit::Directory { .. } => folder_files(&path),
        ModUnit::Bundle { .. } => Ok(Vec::new()),
    }
}

fn pak_files(
    path: &Path,
    extension: &str,
    companions: &[&str],
    disabled_suffix: &str,
    priority_prefix: bool,
    archive_member: Option<&str>,
) -> Result<Vec<LocalFile>, String> {
    let mut files = Vec::new();
    for ext in std::iter::once(&extension).chain(companions) {
        let Some(path) = sidecar_path(path, extension, ext) else {
            continue;
        };
        let Some(on_disk) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let mut names = published_names(on_disk, disabled_suffix, priority_prefix);
        // Installing can rename a pak after its mod. The record keeps the name it had.
        if let Some(original) = archive_member
            .map(last_part)
            .and_then(|name| sidecar_path(Path::new(name), extension, ext))
            .and_then(|name| name.to_str().map(String::from))
        {
            if !names.contains(&original) {
                names.push(original);
            }
        }
        let rel = names[0].clone();
        files.extend(local_file(names, rel, path)?);
    }
    Ok(files)
}

fn folder_files(dir: &Path) -> Result<Vec<LocalFile>, String> {
    let Some(folder) = dir.file_name().and_then(|name| name.to_str()) else {
        return Ok(Vec::new());
    };
    let mut relative = Vec::new();
    collect_relative_files(dir, "", &mut relative);
    let files = relative
        .into_iter()
        .map(|rel| {
            local_file(
                vec![last_part(&rel).to_string()],
                format!("{folder}/{rel}"),
                dir.join(&rel),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(files.into_iter().flatten().collect())
}

/// What attempting Nexus content identification for one installed mod produced.
#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NexusContentIdentifyOutcome {
    /// Already identified, or none of its files could be found on disk. Nothing was
    /// attempted, so nothing was recorded.
    Skipped,
    NotFound,
    /// Several mods hold the same files, so only the user can tell. The list is empty when
    /// Nexus has more of them than it shows at once.
    Ambiguous {
        matches: Vec<NexusMatch>,
    },
    Identified {
        name: String,
    },
}

/// One of several mods an installed mod's files could have come from.
#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NexusMatch {
    pub mod_id: u32,
    pub file_id: u32,
    pub name: String,
    pub author: String,
}

/// The files to ask Nexus about for one unidentified mod, or None when it is already
/// identified or has no files on disk. It reads only local files, so the caller runs it
/// under the game's state lock and asks Nexus after releasing it.
pub(crate) fn content_query(
    game_path: &str,
    folders: &[ModFolder],
    target: &ScanTarget,
    m: &InstalledMod,
) -> Result<Option<ContentQuery>, String> {
    // A pack inside another mod's folder has no target of its own to find its files by.
    let in_host_mod = m
        .location
        .as_deref()
        .is_some_and(|l| l.starts_with("host:"));
    if m.remote_id.is_some() || in_host_mod {
        return Ok(None);
    }
    Ok(ContentQuery::new(local_files(
        game_path, folders, target, m,
    )?))
}

#[derive(Debug)]
pub(crate) enum ContentMatch {
    None,
    Several(Vec<NexusMatch>),
    One {
        mod_id: u32,
        /// The upload's file id and version, or None when the installed files are not quite
        /// any upload's.
        release: Option<(u32, String)>,
        detail: Box<crate::commands::domain::ModDetail>,
    },
}

/// Mod id by file id. File ids are unique within a game.
type Uploads = BTreeMap<u32, u32>;

/// The uploads that hold most of the searched files, or None when every search had more hits
/// than Nexus shows at once.
fn candidates(answers: &[Option<Vec<ContentHit>>]) -> Option<Uploads> {
    let complete: Vec<_> = answers.iter().flatten().collect();
    if complete.is_empty() {
        return None;
    }
    let mut votes: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for hits in &complete {
        let uploads: BTreeSet<_> = hits.iter().map(|hit| (hit.file_id, hit.mod_id)).collect();
        for upload in uploads {
            *votes.entry(upload).or_default() += 1;
        }
    }
    Some(
        votes
            .into_iter()
            .filter(|(_, count)| count * 2 > complete.len())
            .map(|(upload, _)| upload)
            .collect(),
    )
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    None,
    Several(Vec<Upload>),
    One(Upload),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Upload {
    mod_id: u32,
    file_id: u32,
    /// Every searched file has this upload's bytes. Otherwise the files tell the mod but not
    /// the release, because releases share the files that did not change between them.
    exact: bool,
}

struct Scored<'a> {
    upload: Upload,
    manifest: &'a [ManifestFile],
    same_bytes: usize,
    same_size: usize,
    /// The installed files are most of what the upload holds.
    mostly_installed: bool,
}

/// Picks the upload whose manifest holds the mod's own bytes. md5s belongs to the searched
/// files, in order.
fn verify(
    query: &ContentQuery,
    md5s: &[String],
    uploads: &Uploads,
    manifests: &[(u32, Vec<ManifestFile>)],
) -> Verdict {
    let only_rewritten = query.files.iter().all(|f| is_often_rewritten(&f.rel));
    let mut scored: Vec<Scored> = manifests
        .iter()
        .filter_map(|(file_id, manifest)| {
            let mut by_name: HashMap<&str, Vec<&ManifestFile>> = HashMap::new();
            for member in manifest {
                by_name.entry(member.name()).or_default().push(member);
            }
            let holds = |file: &LocalFile, same: &dyn Fn(&ManifestFile) -> bool| {
                file.key
                    .names
                    .iter()
                    .filter_map(|name| by_name.get(name.as_str()))
                    .flatten()
                    .any(|member| member.size == file.key.size && same(member))
            };
            let same_bytes = query
                .searched()
                .iter()
                .zip(md5s)
                .filter(|(file, md5)| holds(file, &|member| member.md5.eq_ignore_ascii_case(md5)))
                .count();
            let same_size = query
                .files
                .iter()
                .filter(|file| holds(file, &|_| true))
                .count();
            // A folder can hold a small add-on or a shared library of another mod. Neither
            // says what the folder is unless it accounts for most of it.
            let enough =
                same_bytes * 2 > query.searched().len() && same_size * 2 > query.files.len();
            let telling = manifest
                .iter()
                .filter(|m| m.size > 0 && (only_rewritten || !is_often_rewritten(&m.path)))
                .count();
            enough.then_some(Scored {
                upload: Upload {
                    mod_id: *uploads.get(file_id)?,
                    file_id: *file_id,
                    exact: same_bytes == query.searched().len(),
                },
                manifest,
                same_bytes,
                same_size,
                mostly_installed: same_size * 2 > telling,
            })
        })
        .collect();

    let Some(best) = scored.iter().map(|s| (s.same_bytes, s.same_size)).max() else {
        return Verdict::None;
    };
    scored.retain(|s| (s.same_bytes, s.same_size) == best);
    // Several mods can hold the same files. The same files can sit in differently named
    // folders, and a modpack holds far more than the one mod it includes.
    let in_place = |s: &Scored| {
        query.searched().iter().all(|file| {
            s.manifest.iter().any(|member| {
                member.path == file.rel || member.path.ends_with(&format!("/{}", file.rel))
            })
        })
    };
    prefer(&mut scored, in_place);
    prefer(&mut scored, |s| s.mostly_installed);
    let best = best_of_each_mod(&scored);
    match best.as_slice() {
        [upload] => Verdict::One(*upload),
        _ => Verdict::Several(best),
    }
}

/// Drops the uploads that fail a rule while several mods are left, unless all of them fail it.
fn prefer(scored: &mut Vec<Scored>, rule: impl Fn(&Scored) -> bool) {
    let several = scored
        .iter()
        .any(|s| s.upload.mod_id != scored[0].upload.mod_id);
    if several && scored.iter().any(&rule) {
        scored.retain(rule);
    }
}

/// One upload for each mod. Versions that share every file the user has are equally right.
/// The one with the least the user does not have fits best, and of those the newest has
/// nothing left to update.
fn best_of_each_mod(scored: &[Scored]) -> Vec<Upload> {
    let mut best: BTreeMap<u32, &Scored> = BTreeMap::new();
    let fit = |s: &Scored| (s.manifest.len(), Reverse(s.upload.file_id));
    for s in scored {
        let held = best.entry(s.upload.mod_id).or_insert(s);
        if fit(s) < fit(held) {
            *held = s;
        }
    }
    best.into_values().map(|s| s.upload).collect()
}

/// Asks Nexus which upload a mod's files came from. Rate limits can hold this for a minute,
/// which is why it never runs under a state lock. chosen_file is the user's answer when an
/// earlier lookup found several mods, and counts only while its files still match.
pub(crate) async fn look_up_content(
    app: &AppHandle,
    game_id: &str,
    query: ContentQuery,
    chosen_file: Option<u32>,
) -> Result<ContentMatch, String> {
    let keys: Vec<_> = query.searched().iter().map(|f| f.key.clone()).collect();
    let Some(uploads) = candidates(&nexus::nexus_search_content(app, game_id, &keys).await?) else {
        return Ok(ContentMatch::Several(Vec::new()));
    };
    if uploads.is_empty() {
        return Ok(ContentMatch::None);
    }

    let file_ids: Vec<_> = uploads.keys().copied().collect();
    let manifests = nexus::nexus_archive_manifests(app, game_id, &file_ids).await?;
    let mut md5s = Vec::new();
    for file in query.searched() {
        md5s.push(super::compute_md5(&file.path).await?);
    }
    let verdict = match verify(&query, &md5s, &uploads, &manifests) {
        Verdict::Several(found) => found
            .iter()
            .find(|upload| Some(upload.file_id) == chosen_file)
            .map_or(Verdict::Several(found.clone()), |upload| {
                Verdict::One(*upload)
            }),
        verdict => verdict,
    };
    match verdict {
        Verdict::One(Upload {
            mod_id,
            file_id,
            exact,
        }) => {
            let (detail, version) =
                nexus::nexus_upload_detail(app, game_id, mod_id, file_id).await?;
            Ok(ContentMatch::One {
                mod_id,
                release: exact.then_some((file_id, version)),
                detail: Box::new(detail),
            })
        }
        Verdict::Several(found) => Ok(ContentMatch::Several(
            name_matches(app, game_id, &found).await?,
        )),
        // An upload without a manifest could still be the right one, so this is no answer.
        Verdict::None if manifests.len() < uploads.len() => {
            Err("nexus: a possible match has no file list yet".into())
        }
        Verdict::None => Ok(ContentMatch::None),
    }
}

async fn name_matches(
    app: &AppHandle,
    game_id: &str,
    found: &[Upload],
) -> Result<Vec<NexusMatch>, String> {
    let mod_ids = found.iter().map(|upload| upload.mod_id).collect();
    let pages = nexus::nexus_installed_mods(app.clone(), game_id.to_string(), mod_ids).await?;
    Ok(found
        .iter()
        .filter_map(|upload| {
            let page = pages.iter().find(|p| p.id == i64::from(upload.mod_id))?;
            Some(NexusMatch {
                mod_id: upload.mod_id,
                file_id: upload.file_id,
                name: page.name.clone(),
                author: page.user.name.clone(),
            })
        })
        .collect())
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

// A miss is recorded with its time, so the same mod is not asked again on every refresh but
// is asked again later. Nexus lists a new upload hours after it appears.
fn apply_content_match(m: &mut InstalledMod, found: ContentMatch) -> NexusContentIdentifyOutcome {
    let (mod_id, release, detail) = match found {
        ContentMatch::None => {
            m.nexus_missed_at = Some(Utc::now().to_rfc3339());
            return NexusContentIdentifyOutcome::NotFound;
        }
        ContentMatch::Several(matches) => {
            m.nexus_missed_at = Some(Utc::now().to_rfc3339());
            return NexusContentIdentifyOutcome::Ambiguous { matches };
        }
        ContentMatch::One {
            mod_id,
            release,
            detail,
        } => (mod_id, release, detail),
    };
    m.attach_catalog("nexus", mod_id.to_string(), IdentityEvidence::CatalogHash);
    m.name = detail.name;
    (m.update_status, m.file_id, m.file_remote_id, m.version) = match release {
        Some((file_id, version)) => (
            UpdateStatus::Known,
            Some(file_id.into()),
            Some(file_id.to_string()),
            version,
        ),
        None => (UpdateStatus::Unknown, None, None, String::new()),
    };
    m.author = Some(detail.user.name);
    m.thumbnail_url = detail.thumbnail.map(|t| t.file);
    m.nexus_missed_at = None;
    NexusContentIdentifyOutcome::Identified {
        name: m.name.clone(),
    }
}

#[cfg(test)]
#[path = "nexus_content_tests.rs"]
mod tests;
