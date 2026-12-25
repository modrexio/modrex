use super::{
    ArchiveFormat, copy_7z_entry, copy_capped, crimeboss_pak_dir, detect_archive, entry_key,
    extract_budget, open_7z, safe_dest, without_root,
};
use crate::commands::mods::decisions::{EntryStaging, entry_staging};
use crate::commands::mods::engine::{ModEngineConfig, ScanTarget};
use crate::commands::mods::staging_tokens::{
    ArchiveEntryId, PreparingCache, StagedEntry, StagedEntrySource,
};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

#[cfg(test)]
std::thread_local! {
    pub(in crate::commands::mods) static DECODE_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(in crate::commands::mods) static TEST_SPACE: std::cell::RefCell<Option<(u64, u64, PathBuf)>> = const { std::cell::RefCell::new(None) };
}

pub(in crate::commands::mods) fn cache_slot(
    cache: &Path,
    id: ArchiveEntryId,
    cfg: &ModEngineConfig,
    target: &ScanTarget,
    cb_dir_entry: bool,
) -> PathBuf {
    cache
        .join(cfg.game_id)
        .join(target.tag)
        .join(format!("{}-{cb_dir_entry}", id.0))
}

pub(in crate::commands::mods) fn staged_source(
    slot: &Path,
    cfg: &ModEngineConfig,
    target: &ScanTarget,
    cb_dir_entry: bool,
    entry_filename: &str,
) -> Result<PathBuf, String> {
    match entry_staging(cfg, target, cb_dir_entry) {
        EntryStaging::CrimeBossSkeleton => Ok(slot.to_path_buf()),
        EntryStaging::DirectoryUnderNewParent => guarded_path(slot, entry_filename),
        EntryStaging::SingleTempFile => guarded_path(
            slot,
            &format!("entry.{}", target.content_extension().unwrap_or("bin")),
        ),
    }
}

fn guarded_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    safe_dest(root, relative)
        .ok_or_else(|| "archive entry escapes extraction directory".to_string())
}

fn temp_free_space(cache: &Path) -> Result<(u64, u64), String> {
    #[cfg(test)]
    if let Some(space) = TEST_SPACE.with(|space| {
        let mut space = space.borrow_mut();
        let (free, block_size, path) = space.as_mut()?;
        *path = cache.to_owned();
        Some((*free, *block_size))
    }) {
        return Ok(space);
    }
    #[cfg(windows)]
    let space = {
        use std::{os::windows::ffi::OsStrExt, ptr::null_mut as null};
        use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDiskFreeSpaceW};
        let path = cache.as_os_str();
        let wide: Vec<_> = path.encode_wide().chain([b'\\'.into(), 0]).collect();
        let (mut free, mut sectors, mut bytes) = (0, 0, 0);
        // SAFETY: wide ends in a null, the outputs are locals, and null skips an output.
        unsafe {
            (GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, null(), null()) != 0
                && GetDiskFreeSpaceW(wide.as_ptr(), &mut sectors, &mut bytes, null(), null()) != 0)
                .then_some((free, u64::from(sectors) * u64::from(bytes)))
        }
    };
    #[cfg(unix)]
    let space = {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let path = CString::new(cache.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: statfs holds only integers, so zero is a valid value for all of it.
        #[cfg(target_os = "linux")]
        let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
        // Tmpfs pages are memory.
        // SAFETY: path ends in a null and fs is a local of the type the call fills.
        #[cfg(target_os = "linux")]
        if unsafe { libc::statfs(path.as_ptr(), &mut fs) } != 0 || fs.f_type == libc::TMPFS_MAGIC {
            return Err("temporary filesystem is tmpfs or its type could not be checked".into());
        }
        // SAFETY: statvfs holds only integers, so zero is a valid value for all of it.
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: path ends in a null and stats is a local of the type the call fills.
        (unsafe { libc::statvfs(path.as_ptr(), &mut stats) } == 0).then_some((
            u64::saturating_mul(stats.f_bavail as _, stats.f_frsize as _),
            stats.f_frsize as _,
        ))
    };
    space
        .filter(|&(_, block_size)| block_size != 0)
        .ok_or_else(|| "could not query temporary disk space and block size".into())
}

pub(in crate::commands::mods) fn prepare_entries<'a>(
    archive: &Path,
    cfg: &ModEngineConfig,
    cb_dir_entry: bool,
    entries: &[(ArchiveEntryId, StagedEntry, &ScanTarget)],
    claim_cache: impl FnOnce() -> Result<PreparingCache<'a>, String>,
) -> Result<(), String> {
    decode_entries(archive, || {
        PreparedWrites::new(archive, claim_cache()?, cfg, cb_dir_entry, entries)
    })
}

fn decode_entries<'a>(
    archive: &Path,
    initialize: impl FnOnce() -> Result<PreparedWrites<'a>, String>,
) -> Result<(), String> {
    let writes = match detect_archive(archive) {
        Some(ArchiveFormat::SevenZip) => {
            let mut reader = open_7z(archive)?;
            if !reader.archive().is_solid {
                return Ok(());
            }
            let mut writes = initialize()?;
            writes.extract_7z(&mut reader)?;
            writes
        }
        Some(ArchiveFormat::TarGz) => {
            let file = File::open(archive).map_err(|e| e.to_string())?;
            let mut writes = initialize()?;
            writes.extract_tar(flate2::read::GzDecoder::new(file))?;
            writes
        }
        Some(ArchiveFormat::TarXz) => {
            let file = File::open(archive).map_err(|e| e.to_string())?;
            let mut writes = initialize()?;
            writes.extract_tar(xz2::read::XzDecoder::new(file))?;
            writes
        }
        _ => return Ok(()),
    };
    if !writes.files.is_empty() {
        return Err("a selected archive entry was not found during preparation".to_string());
    }
    Ok(())
}

struct PreparedWrites<'a> {
    cache: PreparingCache<'a>,
    files: HashMap<u32, Vec<PathBuf>>,
    companions: HashMap<(String, String), Vec<PathBuf>>,
    directories: Vec<(String, PathBuf)>,
    budget: u64,
    disk_space: (u64, u64),
    entry_bytes: HashMap<std::ffi::OsString, u64>,
}

impl<'a> PreparedWrites<'a> {
    fn new(
        archive: &Path,
        cache: PreparingCache<'a>,
        cfg: &ModEngineConfig,
        cb_dir_entry: bool,
        entries: &[(ArchiveEntryId, StagedEntry, &ScanTarget)],
    ) -> Result<Self, String> {
        let mut writes = Self {
            disk_space: temp_free_space(cache.root())?,
            cache,
            files: HashMap::new(),
            companions: HashMap::new(),
            directories: Vec::new(),
            budget: extract_budget(archive),
            entry_bytes: HashMap::new(),
        };
        for (id, entry, target) in entries {
            let slot = cache_slot(writes.cache.root(), *id, cfg, target, cb_dir_entry);
            let (_, filename) = crate::commands::mods::entry_names(&entry.display_name);
            let source = staged_source(&slot, cfg, target, cb_dir_entry, &filename)?;
            let staging = entry_staging(cfg, target, cb_dir_entry);
            match (&entry.source, staging) {
                (
                    StagedEntrySource::Directory { prefix },
                    EntryStaging::DirectoryUnderNewParent,
                ) => {
                    guarded_path(writes.cache.root(), prefix)?;
                    writes.cache.create_dir(&source)?;
                    let prefix = if prefix.is_empty() {
                        String::new()
                    } else {
                        format!("{prefix}/")
                    };
                    writes.directories.push((prefix, source));
                }
                (StagedEntrySource::File { index }, EntryStaging::SingleTempFile) => {
                    writes.add_file(*index, entry, source, target.companions);
                }
                (StagedEntrySource::File { index }, EntryStaging::CrimeBossSkeleton) => {
                    let pak = guarded_path(&crimeboss_pak_dir(&source), &filename)?;
                    writes.add_file(*index, entry, pak, cfg.primary().companions);
                }
                _ => {
                    return Err(
                        "the selected archive entry does not match its install target".to_string(),
                    );
                }
            }
        }
        Ok(writes)
    }

    fn add_file(&mut self, index: u32, entry: &StagedEntry, path: PathBuf, companions: &[&str]) {
        for ext in companions {
            self.companions
                .entry((entry_key(&entry.display_name), (*ext).to_string()))
                .or_default()
                .push(path.with_extension(ext));
        }
        self.files.entry(index).or_default().push(path);
    }

    fn extract_7z(
        &mut self,
        archive: &mut sevenz_rust2::ArchiveReader<File>,
    ) -> Result<(), String> {
        #[cfg(test)]
        DECODE_PASSES.with(|count| count.set(count.get() + 1));
        // Stopping a block skips its remaining callbacks, so it changes the positions
        // reported for later blocks. Early exit is safe when every required file is found.
        let can_stop_early = archive.archive().blocks.len() == 1 && self.directories.is_empty();
        if can_stop_early && !self.companions.is_empty() {
            let present: HashSet<_> = archive
                .archive()
                .files
                .iter()
                .filter(|entry| !entry.is_directory())
                .filter_map(|entry| companion_key(&entry.name().replace('\\', "/")))
                .collect();
            self.companions.retain(|key, _| present.contains(key));
        }
        let mut position = 0;
        archive
            .for_each_entries(|entry, reader| {
                if can_stop_early && self.files.is_empty() && self.companions.is_empty() {
                    return Ok(false);
                }
                let name = entry.name().replace('\\', "/");
                let index = position;
                position += 1;
                let member = (entry.is_directory(), entry.size());
                self.write_member(index, &name, member, |out, budget| {
                    copy_7z_entry(entry, reader, out, budget)
                })
                .map_err(|e| sevenz_rust2::Error::Other(e.into()))?;
                Ok(true)
            })
            .map_err(|e| e.to_string())
    }

    fn extract_tar(&mut self, reader: impl Read) -> Result<(), String> {
        #[cfg(test)]
        DECODE_PASSES.with(|count| count.set(count.get() + 1));
        let mut archive = tar::Archive::new(reader);
        for (index, entry) in archive.entries().map_err(|e| e.to_string())?.enumerate() {
            let mut entry = entry.map_err(|e| e.to_string())?;
            let name = entry
                .path()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            self.write_member(
                index as u32,
                &name,
                (entry.header().entry_type().is_dir(), entry.size()),
                |out, budget| copy_capped(&mut entry, out, budget),
            )?;
        }
        Ok(())
    }

    fn write_member(
        &mut self,
        index: u32,
        name: &str,
        (directory, size): (bool, u64),
        copy: impl FnOnce(&mut File, &mut u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut destinations = Vec::new();
        for (prefix, root) in &self.directories {
            if let Some(relative) = without_root(name, prefix) {
                destinations.push(guarded_path(root, relative)?);
            }
        }
        if directory {
            for path in destinations {
                self.cache.create_dir(&path)?;
            }
            return Ok(());
        }
        if let Some(paths) = self.files.remove(&index) {
            destinations.extend(paths);
        }
        if let Some(paths) = companion_key(name).and_then(|key| self.companions.remove(&key)) {
            destinations.extend(paths);
        }
        let Some((first, copies)) = destinations.split_first() else {
            return Ok(());
        };
        guarded_path(Path::new("."), name)?;
        let slot_index = self.cache.root().iter().count() + 2;
        let (free_space, block_size) = &mut self.disk_space;
        let size = size.div_ceil(*block_size).saturating_mul(*block_size);
        for path in &destinations {
            let slot = path.iter().nth(slot_index).expect("cache slot");
            let entry_bytes = self.entry_bytes.entry(slot.to_owned()).or_default();
            *entry_bytes = entry_bytes.saturating_add(size);
            *free_space = free_space.saturating_sub(size);
        }
        if self.entry_bytes.values().max() > Some(free_space) {
            return Err("insufficient temporary disk space for an install copy".into());
        }
        copy(&mut self.cache.create_file(first)?, &mut self.budget)?;
        for path in copies {
            let mut source = File::open(first).map_err(|e| e.to_string())?;
            copy_capped(
                &mut source,
                &mut self.cache.create_file(path)?,
                &mut self.budget,
            )?;
        }
        Ok(())
    }
}

fn companion_key(name: &str) -> Option<(String, String)> {
    let (_, ext) = name.rsplit_once('.')?;
    Some((entry_key(name), ext.to_ascii_lowercase()))
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn temporary_space_queries_reject_tmpfs() {
    let cache = tempfile::tempdir_in("/dev/shm").unwrap();
    assert!(temp_free_space(cache.path()).is_err());
}
