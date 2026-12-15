/// Replaces the .{main_ext} component of path's filename with .{sidecar_ext}, preserving
/// anything after it. Plain Path::with_extension is unsafe here: a disabled File-unit mod's
/// filename is Foo.pak.disabled (disabled_suffix appended on top of the real extension), and
/// with_extension would replace the trailing disabled component instead of pak.
/// The final component of a path, for a log line. Modrex logs are attached to public bug
/// reports, and every directory these paths sit in is either under the user's profile or a game
/// folder the user chose, so only the mod or file name itself is safe to record.
pub fn log_name(path: &std::path::Path) -> std::borrow::Cow<'_, str> {
    match path.file_name() {
        Some(name) => name.to_string_lossy(),
        None => std::borrow::Cow::Borrowed("(unnamed)"),
    }
}

pub fn sidecar_path(
    path: &std::path::Path,
    main_ext: &str,
    sidecar_ext: &str,
) -> Option<std::path::PathBuf> {
    let name = path.file_name()?.to_str()?;
    let pat = format!(".{main_ext}");
    let idx = name.rfind(&pat)?;
    let mut new_name = String::with_capacity(name.len() - main_ext.len() + sidecar_ext.len());
    new_name.push_str(&name[..idx]);
    new_name.push('.');
    new_name.push_str(sidecar_ext);
    new_name.push_str(&name[idx + pat.len()..]);
    Some(path.with_file_name(new_name))
}

pub fn strip_priority_prefix(filename: &str) -> &str {
    let bytes = filename.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i < bytes.len() && bytes[i] == b'_' {
        &filename[i + 1..]
    } else {
        filename
    }
}

pub fn apply_priority_prefix(filename: &str, priority: i64) -> String {
    format!("{:03}_{}", priority, strip_priority_prefix(filename))
}

fn sanitize(mod_name: &str) -> String {
    let trimmed = mod_name.trim();
    let mut result = String::new();
    let mut last_sep = false;
    for c in trimmed.chars() {
        if c.is_alphanumeric() || c == '_' || c == '.' || c == '-' {
            result.push(c);
            last_sep = false;
        } else if !last_sep {
            result.push('_');
            last_sep = true;
        }
    }
    result.trim_matches('_').to_string()
}

/// Folder name for a Crime Boss mod installed under CrimeBoss/Mods/<name>/, using the same
/// sanitization as unit_filename without an extension.
pub fn mod_folder_name(mod_name: &str) -> String {
    sanitize(mod_name)
}

/// Filename for a file-unit mod, carrying the extension its target declares.
pub fn unit_filename(mod_name: &str, extension: &str) -> String {
    format!("{}.{extension}", sanitize(mod_name))
}

pub fn hash_filename(filename: &str) -> i64 {
    let mut h: i32 = 0;
    for c in filename.chars() {
        h = 31i32.wrapping_mul(h).wrapping_add(c as u32 as i32);
    }
    if h == 0 {
        -1
    } else {
        -(h.unsigned_abs() as i64)
    }
}

pub fn make_uid(file_id: Option<i64>, filename: &str) -> String {
    match file_id {
        Some(id) => id.to_string(),
        None => strip_priority_prefix(filename).to_string(),
    }
}

/// The ModWorkshop file id a record's uid was minted from: the file id alone, or the file id
/// and the archive entry. A record keeps its uid for life, so this outlasts later changes to
/// its other fields.
pub fn install_file_id(uid: &str) -> Option<i64> {
    let digits = uid.split('_').next()?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|id| *id > 0)
}

/// The names an author may have published a File-unit mod's file under. Modrex renames the
/// file on disk, with a numeric priority prefix and a suffix while it is off. An author can
/// use a numeric prefix too, so both readings are returned where Modrex adds one.
pub fn published_names(
    on_disk_name: &str,
    disabled_suffix: &str,
    priority_prefix: bool,
) -> Vec<String> {
    let name = on_disk_name
        .strip_suffix(disabled_suffix)
        .unwrap_or(on_disk_name);
    let stripped = strip_priority_prefix(name);
    if !priority_prefix || stripped == name {
        return vec![name.to_string()];
    }
    vec![stripped.to_string(), name.to_string()]
}
