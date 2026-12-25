use std::io;
use std::path::Path;
use std::time::SystemTime;

#[derive(PartialEq, Eq, Hash)]
pub(super) struct FileStamp {
    len: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    changed: (i64, i64),
    #[cfg(unix)]
    inode: u64,
}

impl FileStamp {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        Self::from_file(&std::fs::File::open(path)?)
    }

    pub(super) fn from_file(file: &std::fs::File) -> io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        let metadata = file.metadata()?;
        #[cfg(unix)]
        let changed = (metadata.ctime(), metadata.ctime_nsec());
        #[cfg(windows)]
        let changed = {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem as win;
            let mut info = win::FILE_BASIC_INFO::default();
            let (ptr, len) = ((&raw mut info).cast(), size_of_val(&info) as u32);
            let query = win::GetFileInformationByHandleEx;
            // SAFETY: the handle belongs to an open File, and ptr and len describe info, which
            // is the structure FileBasicInfo fills.
            match unsafe { query(file.as_raw_handle(), win::FileBasicInfo, ptr, len) } {
                0 => return Err(io::Error::last_os_error()),
                // The FAT driver leaves ChangeTime unset.
                _ if info.ChangeTime == 0 => return Err(io::ErrorKind::Unsupported.into()),
                _ => (info.ChangeTime, 0),
            }
        };
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            created: metadata.created().ok(),
            changed,
            #[cfg(unix)]
            inode: metadata.ino(),
        })
    }
}
