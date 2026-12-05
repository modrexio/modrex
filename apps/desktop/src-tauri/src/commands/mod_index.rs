use sha2::Digest;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ResourceRecognition {
    Unavailable,
    NoMatch,
    Ambiguous,
    Matched {
        source: String,
        mod_remote_id: i64,
        mod_name: String,
    },
}

fn resource_table_present(conn: &rusqlite::Connection) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='resource_entries')",
        [],
        |row| row.get(0),
    )
    .map_err(|error| format!("Cannot inspect resource catalog schema: {error}"))
}

fn query_movie_hash(
    conn: &rusqlite::Connection,
    sha256: &str,
    game_name: &str,
) -> Result<ResourceRecognition, String> {
    if !resource_table_present(conn)? {
        return Ok(ResourceRecognition::Unavailable);
    }
    let mut statement = conn
        .prepare(
            "SELECT DISTINCT s.name, m.remote_id, m.name
         FROM resource_entries r
         JOIN mods m ON m.id=r.mod_id
         JOIN sources s ON s.id=m.source_id
         JOIN games g ON g.id=s.game_id
         WHERE r.sha256=?1 AND g.name=?2 AND r.resource_kind='movie'
         ORDER BY s.name, m.remote_id",
        )
        .map_err(|error| format!("Cannot read resource catalog: {error}"))?;
    let rows = statement
        .query_map(rusqlite::params![sha256, game_name], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|error| format!("Cannot query resource hash: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Invalid resource catalog row: {error}"))?;
    let Some((source, remote_id, name)) = rows.first() else {
        return Ok(ResourceRecognition::NoMatch);
    };
    if rows
        .iter()
        .any(|row| row.0 != *source || row.1 != *remote_id)
    {
        return Ok(ResourceRecognition::Ambiguous);
    }
    Ok(ResourceRecognition::Matched {
        source: source.clone(),
        mod_remote_id: *remote_id,
        mod_name: name.clone(),
    })
}

fn open_resource_index(
    app: &AppHandle,
    game_id: &str,
) -> Result<Option<rusqlite::Connection>, String> {
    for path in [index_path(app, game_id), legacy_index_path(app)] {
        if !path
            .try_exists()
            .map_err(|error| format!("Cannot inspect resource index: {error}"))?
        {
            continue;
        }
        return rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map(Some)
        .map_err(|error| format!("Cannot open resource index: {error}"));
    }
    Ok(None)
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MovieRecognition {
    pub path: String,
    pub sha256: Option<String>,
    pub recognition: ResourceRecognition,
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MovieRecognitionScan {
    pub checked_at: String,
    pub movies: Vec<MovieRecognition>,
}

#[tauri::command]
#[specta::specta]
pub async fn inspect_movie_resources(
    app: AppHandle,
    game_id: String,
) -> Result<MovieRecognitionScan, String> {
    let cfg = crate::commands::mods::engine_for_game(&game_id)?;
    crate::commands::games::game_spec(&game_id)
        .and_then(|game| game.movie_replacement)
        .ok_or("Movie replacement is not supported for this game.")?;
    let settings = crate::commands::settings::read_settings(&app);
    let install = crate::commands::settings::game_settings(&settings, &game_id)
        .and_then(|game| game.game_path.as_ref())
        .ok_or("Choose a game installation before checking movies.")?
        .clone();
    let launcher = crate::commands::settings::game_settings(&settings, &game_id)
        .and_then(|game| game.launcher.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let movies_root =
            crate::commands::mods::movies::movies_dir(&game_id, &install, launcher.as_deref())?;
        let conn = open_resource_index(&app, &game_id)?;
        let available = conn
            .as_ref()
            .map(resource_table_present)
            .transpose()?
            .unwrap_or(false);
        let sizes = match &conn {
            Some(conn) if available => {
                let mut statement = conn
                    .prepare(
                        "SELECT DISTINCT r.byte_length FROM resource_entries r
                     JOIN mods m ON m.id=r.mod_id JOIN sources s ON s.id=m.source_id
                     JOIN games g ON g.id=s.game_id WHERE g.name=?1 AND r.resource_kind='movie'",
                    )
                    .map_err(|error| format!("Cannot read movie catalog sizes: {error}"))?;
                let sizes = statement
                    .query_map([cfg.index_game_name], |row| row.get::<_, i64>(0))
                    .map_err(|error| format!("Cannot query movie catalog sizes: {error}"))?
                    .collect::<Result<HashSet<_>, _>>()
                    .map_err(|error| format!("Invalid movie catalog size: {error}"))?;
                if sizes.iter().any(|size| *size < 0) {
                    return Err("The movie catalog contains a negative byte length.".into());
                }
                sizes
            }
            _ => HashSet::new(),
        };
        let slots = crate::commands::mods::movies::slot_inventory(&game_id, &movies_root)?;
        let mut movies = Vec::new();
        for slot in slots {
            let mut path = movies_root.clone();
            path.extend(slot.split('/'));
            let physical = path
                .canonicalize()
                .map_err(|error| format!("Cannot resolve movie {}: {error}", path.display()))?;
            if !physical.starts_with(&movies_root) {
                return Err(format!(
                    "Movie {} points outside its resource folder.",
                    path.display()
                ));
            }
            let metadata = std::fs::metadata(&physical)
                .map_err(|error| format!("Cannot inspect movie {}: {error}", path.display()))?;
            if !metadata.is_file() {
                continue;
            }
            let size = i64::try_from(metadata.len())
                .map_err(|error| format!("Movie is too large to identify: {error}"))?;
            let hash = if available && sizes.contains(&size) {
                Some(
                    crate::commands::mods::hash_file(&physical)
                        .map_err(|error| format!("Cannot hash movie {}: {error}", path.display()))?
                        .ok_or("Movie disappeared while checking its content.")?,
                )
            } else {
                None
            };
            let recognition = match (&conn, &hash) {
                (Some(conn), Some(hash)) => query_movie_hash(conn, hash, cfg.index_game_name)?,
                _ if !available => ResourceRecognition::Unavailable,
                _ => ResourceRecognition::NoMatch,
            };
            movies.push(MovieRecognition {
                path: path.to_string_lossy().into_owned(),
                sha256: hash,
                recognition,
            });
        }
        Ok(MovieRecognitionScan {
            checked_at: chrono::Utc::now().to_rfc3339(),
            movies,
        })
    })
    .await
    .map_err(|error| format!("Movie recognition failed: {error}"))?
}

#[cfg(test)]
#[path = "mod_index_resource_tests.rs"]
mod resource_tests;

const INDEX_MANIFEST_URL: &str = "https://index.modrex.net/catalog/latest.json";
const INDEX_BASE_URL: &str = "https://index.modrex.net";

const INDEX_CHECK_INTERVAL: Duration = Duration::from_secs(30 * 60);
static INDEX_CHECK: tokio::sync::Mutex<IndexCheck> = tokio::sync::Mutex::const_new(IndexCheck {
    last_completed: None,
});

#[derive(Default)]
struct IndexCheck {
    last_completed: Option<Instant>,
}

impl IndexCheck {
    fn is_due(&self, at: Instant, force: bool) -> bool {
        force
            || self
                .last_completed
                .is_none_or(|completed| at.duration_since(completed) >= INDEX_CHECK_INTERVAL)
    }

    fn complete(&mut self, at: Instant, succeeded: bool) {
        self.last_completed = succeeded.then_some(at);
    }
}

#[derive(serde::Deserialize)]
struct IndexManifest {
    games: HashMap<String, IndexGeneration>,
}

#[derive(serde::Deserialize)]
struct IndexGeneration {
    key: String,
    sha256: String,
    size: u64,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct IndexCacheEntry {
    sha256: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexMatch {
    pub mod_remote_id: i64,
    pub mod_name: String,
    pub file_remote_id: i64,
    pub version: String,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct IndexModFile {
    pub file_remote_id: i64,
    pub entry_name: String,
}

pub(crate) fn legacy_index_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("failed to resolve app data dir")
        .join("mod-index.db")
}

pub fn index_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("failed to resolve app data dir")
        .join("indexes")
}

pub fn index_path(app: &AppHandle, game_id: &str) -> PathBuf {
    index_dir(app).join(format!("{game_id}.db"))
}

fn index_cache_path(app: &AppHandle, game_id: &str) -> PathBuf {
    index_dir(app).join(format!("{game_id}.json"))
}

pub async fn ensure_index(app: AppHandle) {
    check_index(app, true).await;
}

pub(super) async fn check_index(app: AppHandle, force: bool) {
    // A path change must check after any in-flight pass reads the old settings.
    // Focus calls can leave that work to the pass already holding the lock.
    let mut check = if force {
        INDEX_CHECK.lock().await
    } else {
        let Ok(check) = INDEX_CHECK.try_lock() else {
            return;
        };
        check
    };
    if !check.is_due(Instant::now(), force) {
        return;
    }

    let games = crate::commands::settings::read_settings(&app)
        .games
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(game_id, settings)| {
            settings
                .game_path
                .as_deref()
                .filter(|path| Path::new(path).exists())
                .and_then(|_| crate::commands::games::game_spec(&game_id))
                .map(|spec| spec.id)
        })
        .collect::<Vec<_>>();
    let (outcome, succeeded) = refresh_indexes(&app, &games).await;
    check.complete(Instant::now(), succeeded);
    crate::commands::analytics::track(
        &app,
        "index_refresh",
        serde_json::json!({ "outcome": outcome }),
    );
}

async fn refresh_indexes(app: &AppHandle, games: &[&str]) -> (&'static str, bool) {
    if games.is_empty() {
        return ("not_configured", true);
    }

    let manifest = match crate::commands::api::http_client()
        .get(INDEX_MANIFEST_URL)
        .header("User-Agent", crate::commands::api::user_agent(app))
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => {
            match response.json::<IndexManifest>().await {
                Ok(manifest) => manifest,
                Err(error) => {
                    log::warn!("mod_index: manifest decode failed: {error}");
                    return ("manifest_error", false);
                }
            }
        }
        Ok(response) => {
            log::warn!("mod_index: manifest failed: HTTP {}", response.status());
            return ("manifest_error", false);
        }
        Err(error) => {
            log::warn!(
                "mod_index: manifest request failed: {}",
                crate::commands::api::describe_request_error(&error)
            );
            return ("network_error", false);
        }
    };

    let mut updated = false;
    let mut succeeded = true;
    for game_id in games {
        let Some(generation) = manifest.games.get(*game_id) else {
            log::warn!("mod_index: manifest omitted {game_id}");
            succeeded = false;
            continue;
        };
        match refresh_game_index(app, game_id, generation).await {
            Ok(did_update) => updated |= did_update,
            Err(error) => {
                log::warn!("mod_index: {game_id} refresh failed: {error}");
                succeeded = false;
            }
        }
    }
    (if updated { "updated" } else { "cached" }, succeeded)
}

async fn refresh_game_index(
    app: &AppHandle,
    game_id: &str,
    generation: &IndexGeneration,
) -> Result<bool, String> {
    if !generation.key.starts_with("catalog/")
        || !generation.key.ends_with(&format!("/{game_id}.db"))
    {
        return Err("invalid manifest key".to_string());
    }
    let path = index_path(app, game_id);
    let cache_path = index_cache_path(app, game_id);
    if path.exists()
        && std::fs::read(&cache_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<IndexCacheEntry>(&bytes).ok())
            .is_some_and(|cache| cache.sha256 == generation.sha256)
    {
        return Ok(false);
    }

    let url = format!("{INDEX_BASE_URL}/{}", generation.key);
    let response = crate::commands::api::http_client()
        .get(url)
        .header("User-Agent", crate::commands::api::user_agent(app))
        .timeout(std::time::Duration::from_secs(300))
        .send()
        .await
        .map_err(|error| crate::commands::api::describe_request_error(&error))?;
    if !response.status().is_success() {
        return Err(format!("download returned HTTP {}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|error| error.to_string())?;
    if bytes.len() as u64 != generation.size {
        return Err("download size did not match manifest".to_string());
    }
    let sha256 = hex::encode(sha2::Sha256::digest(&bytes));
    if sha256 != generation.sha256 {
        return Err("download SHA-256 did not match manifest".to_string());
    }

    std::fs::create_dir_all(index_dir(app)).map_err(|error| error.to_string())?;
    let temporary_path = path.with_extension("db.tmp");
    std::fs::write(&temporary_path, &bytes).map_err(|error| error.to_string())?;
    std::fs::rename(&temporary_path, &path).map_err(|error| error.to_string())?;
    let temporary_cache_path = cache_path.with_extension("json.tmp");
    std::fs::write(
        &temporary_cache_path,
        serde_json::to_vec(&IndexCacheEntry {
            sha256: generation.sha256.clone(),
        })
        .map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    std::fs::rename(&temporary_cache_path, &cache_path).map_err(|error| error.to_string())?;
    Ok(true)
}

fn open_conn(path: &std::path::Path) -> Option<rusqlite::Connection> {
    rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
}

/// Opens the on-disk index once so a caller can run several queries against one connection
/// instead of reopening per lookup. Returns None when the index is absent.
pub(crate) fn open_index(app: &AppHandle, game_id: &str) -> Option<rusqlite::Connection> {
    let path = index_path(app, game_id);
    open_conn(&path).or_else(|| open_conn(&legacy_index_path(app)))
}

#[derive(PartialEq, Eq, Hash)]
struct IndexFileStamp {
    len: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    inode: u64,
}

impl IndexFileStamp {
    fn read(path: &Path) -> std::io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        let metadata = std::fs::metadata(path)?;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            created: metadata.created().ok(),
            #[cfg(unix)]
            inode: metadata.ino(),
        })
    }
}

#[derive(PartialEq, Eq, Hash)]
struct IndexSnapshot {
    path: PathBuf,
    stamp: IndexFileStamp,
    sha256: Option<String>,
}

#[derive(PartialEq, Eq, Hash)]
struct NameMiss {
    snapshot: Arc<IndexSnapshot>,
    name: String,
    game_name: String,
}

const MAX_NAME_MISSES: usize = 4096;
static NAME_MISSES: LazyLock<Mutex<HashSet<NameMiss>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub(crate) struct IdentificationIndex {
    pub(crate) conn: rusqlite::Connection,
    snapshot: Option<Arc<IndexSnapshot>>,
}

impl IdentificationIndex {
    fn open(path: &Path, cache_path: Option<&Path>) -> Option<Self> {
        let before = IndexFileStamp::read(path);
        let conn = open_conn(path)?;
        let snapshot = match index_snapshot(path, before, cache_path) {
            Ok(snapshot) => snapshot.map(Arc::new),
            Err(error) => {
                log::debug!(
                    "mod_index: name cache unavailable for {}: {error}",
                    path.display()
                );
                None
            }
        };
        Some(Self { conn, snapshot })
    }

    #[cfg(test)]
    pub(crate) fn from_connection(conn: rusqlite::Connection) -> Self {
        Self {
            conn,
            snapshot: None,
        }
    }
}

fn index_snapshot(
    path: &Path,
    before: std::io::Result<IndexFileStamp>,
    cache_path: Option<&Path>,
) -> std::io::Result<Option<IndexSnapshot>> {
    let stamp = before?;
    let sha256 = match cache_path.map(std::fs::read).transpose() {
        Ok(Some(bytes)) => Some(serde_json::from_slice::<IndexCacheEntry>(&bytes)?.sha256),
        Ok(None) => None,
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    // The database and its digest are renamed separately. The file stamp keeps those
    // generations apart, and a replacement while opening makes this connection uncached.
    if stamp != IndexFileStamp::read(path)? {
        return Ok(None);
    }
    Ok(Some(IndexSnapshot {
        path: path.to_owned(),
        stamp,
        sha256,
    }))
}

/// Opens the identification index with a snapshot key for name lookup misses.
pub(crate) fn open_identification_index(
    app: &AppHandle,
    game_id: &str,
) -> Option<IdentificationIndex> {
    open_identification_index_at(&index_path(app, game_id), &legacy_index_path(app))
}

pub(super) fn open_identification_index_at(
    shard: &Path,
    legacy: &Path,
) -> Option<IdentificationIndex> {
    IdentificationIndex::open(shard, Some(&shard.with_extension("json")))
        .or_else(|| IdentificationIndex::open(legacy, None))
}

/// Returns true when the index contains at least one mod entry for the given game name.
/// Used to gate index-gated scanning: if the game isn't indexed yet, we can't reliably
/// distinguish framework modules from user mods, so we show everything instead of nothing.
pub(crate) fn has_game(conn: &rusqlite::Connection, game_name: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM games WHERE name = ?1 LIMIT 1",
        rusqlite::params![game_name],
        |_| Ok(()),
    )
    .is_ok()
}

/// The mod a hash names, or None when it names more than one.
///
/// An Unreal container ships a pak that holds no content of its own, and the packager emits the
/// same bytes for every mod built that way: one such hash covers 24 mods in the PAYDAY 3
/// snapshot. Taking the first row hands 23 of them a stranger's name, so an ambiguous hash
/// answers nothing and the caller falls through to its other evidence. Rows differing only in
/// file are one mod with several downloads, not an ambiguity; the newest wins, matching the
/// order the file listing uses elsewhere.
pub(crate) fn query_sha256(
    conn: &rusqlite::Connection,
    sha256: &str,
    game_name: &str,
) -> Option<IndexMatch> {
    let mut stmt = conn
        .prepare(
            "SELECT m.remote_id, m.name, f.remote_id, f.version
             FROM files f
             JOIN mods m ON m.id = f.mod_id
             JOIN sources s ON s.id = m.source_id
             JOIN games g ON g.id = s.game_id
             WHERE f.sha256 = ?1 AND g.name = ?2
             ORDER BY f.id DESC",
        )
        .ok()?;
    let rows: Vec<IndexMatch> = stmt
        .query_map(rusqlite::params![sha256, game_name], |row| {
            Ok(IndexMatch {
                mod_remote_id: row.get(0)?,
                mod_name: row.get(1)?,
                file_remote_id: row.get(2)?,
                version: row.get(3)?,
            })
        })
        .ok()?
        .filter_map(|r| r.ok())
        .collect();
    let first = rows.first()?;
    rows.iter()
        .all(|r| r.mod_remote_id == first.mod_remote_id)
        .then(|| first.clone())
}

/// Resolves a modworkshop mod id to its name and current (latest indexed) file. Used to
/// enrich mods identified by an embedded AssetUpdates id. The index is append-only, so the
/// highest file id is the newest version.
pub(crate) fn query_mod_by_id(
    conn: &rusqlite::Connection,
    mod_remote_id: i64,
    game_name: &str,
) -> Option<IndexMatch> {
    conn.query_row(
        "SELECT m.remote_id, m.name, f.remote_id, f.version
         FROM files f
         JOIN mods m ON m.id = f.mod_id
         JOIN sources s ON s.id = m.source_id
         JOIN games g ON g.id = s.game_id
         WHERE m.remote_id = ?1 AND g.name = ?2
         ORDER BY f.id DESC
         LIMIT 1",
        rusqlite::params![mod_remote_id, game_name],
        |row| {
            Ok(IndexMatch {
                mod_remote_id: row.get(0)?,
                mod_name: row.get(1)?,
                file_remote_id: row.get(2)?,
                version: row.get(3)?,
            })
        },
    )
    .ok()
}

/// The mod a ModWorkshop file id belongs to, with that file's version.
pub(crate) fn query_file(
    conn: &rusqlite::Connection,
    file_remote_id: i64,
    game_name: &str,
) -> Option<IndexMatch> {
    conn.query_row(
        "SELECT m.remote_id, m.name, f.remote_id, f.version
         FROM files f
         JOIN mods m ON m.id = f.mod_id
         JOIN sources s ON s.id = m.source_id
         JOIN games g ON g.id = s.game_id
         WHERE f.remote_id = ?1 AND g.name = ?2
         LIMIT 1",
        rusqlite::params![file_remote_id, game_name],
        |row| {
            Ok(IndexMatch {
                mod_remote_id: row.get(0)?,
                mod_name: row.get(1)?,
                file_remote_id: row.get(2)?,
                version: row.get(3)?,
            })
        },
    )
    .ok()
}

/// A file the index recorded inside a published download, at its path there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PublishedEntry {
    pub mod_remote_id: i64,
    pub mod_name: String,
    pub file_remote_id: i64,
    pub entry_name: String,
}

pub(crate) enum EntryLookup<'a> {
    Sha256(&'a str),
    File(i64),
    Mod(i64),
}

/// For callers that need where in its archive a file was published, not only its mod.
pub(crate) fn query_published_entries(
    conn: &rusqlite::Connection,
    lookup: EntryLookup,
    game_name: &str,
) -> rusqlite::Result<Vec<PublishedEntry>> {
    let (column, value) = match lookup {
        EntryLookup::Sha256(sha256) => {
            ("f.sha256", rusqlite::types::Value::from(sha256.to_string()))
        }
        EntryLookup::File(file_remote_id) => {
            ("f.remote_id", rusqlite::types::Value::from(file_remote_id))
        }
        EntryLookup::Mod(mod_remote_id) => {
            ("m.remote_id", rusqlite::types::Value::from(mod_remote_id))
        }
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT m.remote_id, m.name, f.remote_id, f.entry_name
         FROM files f
         JOIN mods m ON m.id = f.mod_id
         JOIN sources s ON s.id = m.source_id
         JOIN games g ON g.id = s.game_id
         WHERE {column} = ?1 AND g.name = ?2"
    ))?;
    let rows = stmt.query_map(rusqlite::params![value, game_name], |row| {
        Ok(PublishedEntry {
            mod_remote_id: row.get(0)?,
            mod_name: row.get(1)?,
            file_remote_id: row.get(2)?,
            entry_name: row.get(3)?,
        })
    })?;
    rows.collect()
}

/// Hashes the index recorded for the companion entries of these files.
pub(crate) fn companion_hashes_for_files(
    conn: &rusqlite::Connection,
    file_remote_ids: &[i64],
    game_name: &str,
    companions: &[&str],
) -> rusqlite::Result<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT f.sha256, f.entry_name
         FROM files f
         JOIN mods m ON m.id = f.mod_id
         JOIN sources s ON s.id = m.source_id
         JOIN games g ON g.id = s.game_id
         WHERE f.remote_id = ?1 AND g.name = ?2",
    )?;
    let mut hashes = HashSet::new();
    for id in file_remote_ids {
        let rows = stmt.query_map(rusqlite::params![id, game_name], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (sha256, entry) = row?;
            let entry = entry.to_lowercase();
            if companions.iter().any(|c| entry.ends_with(&format!(".{c}"))) {
                hashes.insert(sha256);
            }
        }
    }
    Ok(hashes)
}

/// Whether needle sits in haystack without either end landing inside a word. LIKE has no
/// notion of a word, so "Bag Contour" matches the mod "Blue Bodybag Contour" and a real
/// PAYDAY 2 mod gets handed a stranger's identity. Partial matches themselves are wanted and
/// common ("Useful Bots" is published as "Useful Bots: Future Edition"), so the boundary is
/// what separates a shortened title from an accidental substring.
fn matches_at_word_boundary(needle: &str, haystack: &str) -> bool {
    let needle = needle.to_lowercase();
    let haystack = haystack.to_lowercase();
    if needle.is_empty() {
        return false;
    }
    let wordish = |c: char| c.is_alphanumeric();
    let mut from = 0;
    while let Some(rel) = haystack[from..].find(&needle) {
        let at = from + rel;
        let before = haystack[..at].chars().next_back();
        let after = haystack[at + needle.len()..].chars().next();
        if !before.is_some_and(wordish) && !after.is_some_and(wordish) {
            return true;
        }
        from = at + 1;
    }
    false
}

#[cfg(test)]
thread_local! {
    pub(super) static NAME_QUERY_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl IdentificationIndex {
    pub(crate) fn query_by_name(&self, name: &str, game_name: &str) -> Option<i64> {
        let miss = self.snapshot.as_ref().map(|snapshot| NameMiss {
            snapshot: Arc::clone(snapshot),
            name: name.to_owned(),
            game_name: game_name.to_owned(),
        });
        if miss.as_ref().is_some_and(|miss| {
            NAME_MISSES
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .contains(miss)
        }) {
            return None;
        }

        let rows = match query_name_rows(&self.conn, name, game_name) {
            Ok(rows) => rows,
            Err(error) => {
                log::debug!("mod_index: name query failed: {error}");
                return None;
            }
        };
        let mut candidates = rows.iter().filter_map(|row| row.as_ref().ok());
        // A boundary match can rule out the only candidate, never resolve an ambiguity.
        let hit = match (candidates.next(), candidates.next()) {
            (Some((remote_id, matched_name)), None)
                if matches_at_word_boundary(name, matched_name) =>
            {
                Some(*remote_id)
            }
            _ => None,
        };
        if hit.is_some() {
            return hit;
        }

        if let Some(error) = rows.iter().find_map(|row| row.as_ref().err()) {
            log::debug!("mod_index: name query returned an unreadable row: {error}");
            return None;
        }
        let miss = miss?;
        let mut misses = NAME_MISSES
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if misses.len() >= MAX_NAME_MISSES {
            misses.clear();
        }
        misses.insert(miss);
        None
    }
}

fn query_name_rows(
    conn: &rusqlite::Connection,
    name: &str,
    game_name: &str,
) -> rusqlite::Result<Vec<rusqlite::Result<(i64, String)>>> {
    // Escape LIKE metacharacters so a mod name that literally contains % or _ matches as
    // itself instead of as a wildcard. Escape the backslash first, or it would double-escape
    // the escapes added for % and _ on the following lines.
    let escaped = name
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{}%", escaped);
    // Join files so a name resolves only to a mod that actually has indexed content: a mod
    // with no files cannot be the source of an installed pak. DISTINCT collapses the one row
    // per file the join would otherwise produce, so a many-file mod still reads as a single
    // match instead of tripping the ambiguity guard below.
    let mut stmt = conn.prepare(
        "SELECT DISTINCT m.remote_id, m.name FROM mods m
             JOIN files f ON f.mod_id = m.id
             JOIN sources s ON s.id = m.source_id
             JOIN games g ON g.id = s.game_id
             WHERE m.name LIKE ?1 ESCAPE '\\' AND g.name = ?2
             LIMIT 2",
    )?;
    #[cfg(test)]
    NAME_QUERY_COUNT.with(|count| count.set(count.get() + 1));
    let rows = stmt.query_map(rusqlite::params![pattern, game_name], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect())
}

fn query_mod_files(
    conn: &rusqlite::Connection,
    mod_remote_id: i64,
    game_name: &str,
) -> Vec<IndexModFile> {
    let mut stmt = match conn.prepare(
        "SELECT f.remote_id, f.entry_name
         FROM files f
         JOIN mods m ON m.id = f.mod_id
         JOIN sources s ON s.id = m.source_id
         JOIN games g ON g.id = s.game_id
         WHERE m.remote_id = ?1 AND g.name = ?2 AND f.entry_name != ''
         ORDER BY f.id",
    ) {
        Ok(s) => s,
        // An index predating the entry_name column, still reachable through the legacy
        // fallback in open_index.
        Err(_) => return Vec::new(),
    };
    stmt.query_map(rusqlite::params![mod_remote_id, game_name], |row| {
        Ok(IndexModFile {
            file_remote_id: row.get(0)?,
            entry_name: row.get(1)?,
        })
    })
    .map(|rows| rows.filter_map(|r| r.ok()).collect())
    .unwrap_or_default()
}

pub fn lookup_mod_files(
    app: &AppHandle,
    mod_remote_id: i64,
    game_id: &str,
    game_name: &str,
) -> Vec<IndexModFile> {
    match open_index(app, game_id) {
        Some(conn) => query_mod_files(&conn, mod_remote_id, game_name),
        None => Vec::new(),
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_index_mod_files(
    app: AppHandle,
    mod_id: i64,
    game_id: String,
) -> Result<Vec<IndexModFile>, String> {
    let cfg = crate::commands::mods::engine_for_game(game_id.as_str())?;
    Ok(lookup_mod_files(
        &app,
        mod_id,
        cfg.game_id,
        cfg.index_game_name,
    ))
}

pub fn lookup_sha256(
    app: &AppHandle,
    sha256: &str,
    game_id: &str,
    game_name: &str,
) -> Option<IndexMatch> {
    let conn = open_index(app, game_id)?;
    query_sha256(&conn, sha256, game_name)
}

#[cfg(test)]
#[path = "mod_index_tests.rs"]
mod tests;
