use crate::format::{format_attr, format_relative_date, format_size, split_name_ext};
use crate::{
    detect_mime_from_bytes, sort_entries, watch, DirWatcher, EntryKind, FileEntry, FileSystem,
    FsAction, FsError, ReadSeek, WatchCallback,
};

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Standard local OS filesystem implementation.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFs;

#[cfg(unix)]
struct UnixCreds {
    euid: u32,
    egid: u32,
    groups: Vec<u32>,
}

#[cfg(unix)]
fn current_unix_creds() -> &'static UnixCreds {
    use std::sync::OnceLock;
    static CREDS: OnceLock<UnixCreds> = OnceLock::new();
    CREDS.get_or_init(|| {
        // SAFETY: geteuid/getegid/getgroups are standard POSIX calls with valid buffers.
        unsafe {
            let euid = libc::geteuid();
            let egid = libc::getegid();
            let ngroups = libc::getgroups(0, std::ptr::null_mut());
            let mut groups = if ngroups > 0 {
                let mut buf = vec![0 as libc::gid_t; ngroups as usize];
                let got = libc::getgroups(ngroups, buf.as_mut_ptr());
                if got > 0 {
                    buf.truncate(got as usize);
                    buf
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            if !groups.contains(&egid) {
                groups.push(egid);
            }
            UnixCreds { euid, egid, groups }
        }
    })
}

/// Fast best-effort accessibility check computed strictly from metadata with zero extra syscalls.
/// For directories, checks both read (0o4) and execute/traverse (0o1) bits; for files, checks read (0o4).
#[cfg(unix)]
fn is_accessible_meta(metadata: &fs::Metadata, is_dir: bool) -> bool {
    use std::os::unix::fs::MetadataExt;
    let creds = current_unix_creds();
    if creds.euid == 0 {
        return true;
    }
    let mode = metadata.mode();
    let required = if is_dir { 0o5 } else { 0o4 };
    let bits = if metadata.uid() == creds.euid {
        (mode >> 6) & 0o7
    } else if metadata.gid() == creds.egid || creds.groups.contains(&metadata.gid()) {
        (mode >> 3) & 0o7
    } else {
        mode & 0o7
    };
    (bits & required) == required
}

#[cfg(not(unix))]
fn is_accessible_meta(_metadata: &fs::Metadata, _is_dir: bool) -> bool {
    true
}

#[cfg(unix)]
fn lookup_unix_user_name(uid: u32) -> String {
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::sync::{OnceLock, RwLock};

    static CACHE: OnceLock<RwLock<HashMap<u32, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Ok(guard) = cache.read()
        && let Some(name) = guard.get(&uid)
    {
        return name.clone();
    }

    let resolved = unsafe {
        let mut pwd = std::mem::zeroed::<libc::passwd>();
        let mut buf = vec![0 as libc::c_char; 16 * 1024];
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let rc = libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result);
        if rc == 0 && !result.is_null() && !pwd.pw_name.is_null() {
            CStr::from_ptr(pwd.pw_name).to_string_lossy().into_owned()
        } else {
            uid.to_string()
        }
    };

    if let Ok(mut guard) = cache.write() {
        guard.insert(uid, resolved.clone());
    }
    resolved
}

#[cfg(unix)]
fn lookup_unix_group_name(gid: u32) -> String {
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::sync::{OnceLock, RwLock};

    static CACHE: OnceLock<RwLock<HashMap<u32, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Ok(guard) = cache.read()
        && let Some(name) = guard.get(&gid)
    {
        return name.clone();
    }

    let resolved = unsafe {
        let mut grp = std::mem::zeroed::<libc::group>();
        let mut buf = vec![0 as libc::c_char; 16 * 1024];
        let mut result: *mut libc::group = std::ptr::null_mut();
        let rc = libc::getgrgid_r(gid, &mut grp, buf.as_mut_ptr(), buf.len(), &mut result);
        if rc == 0 && !result.is_null() && !grp.gr_name.is_null() {
            CStr::from_ptr(grp.gr_name).to_string_lossy().into_owned()
        } else {
            gid.to_string()
        }
    };

    if let Ok(mut guard) = cache.write() {
        guard.insert(gid, resolved.clone());
    }
    resolved
}

#[cfg(unix)]
pub(crate) fn format_uid_gid(metadata: &fs::Metadata) -> Option<(String, String)> {
    use std::os::unix::fs::MetadataExt;
    Some((
        lookup_unix_user_name(metadata.uid()),
        lookup_unix_group_name(metadata.gid()),
    ))
}

#[cfg(unix)]
fn extract_mode(metadata: &fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(metadata.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn extract_mode(_metadata: &fs::Metadata) -> Option<u32> {
    None
}

impl FileSystem for LocalFs {
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let mut entries = self.read_directory_unsorted(path)?;
        sort_entries(&mut entries);
        Ok(entries)
    }

    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let read_dir = fs::read_dir(path)
            .map_err(|err| FsError::from_io(FsAction::ReadDir, path, None, err))?;

        let now = SystemTime::now();
        let mut entries = Vec::new();

        if let Some(parent) = path.parent() {
            entries.push(FileEntry::parent(parent.to_path_buf()));
        }

        for dir_entry in read_dir {
            let Ok(dir_entry) = dir_entry else {
                continue;
            };
            let entry_path = dir_entry.path();
            let raw_name = dir_entry.file_name().to_string_lossy().into_owned();

            let sym_meta = dir_entry.metadata();
            let is_symlink = dir_entry
                .file_type()
                .map(|ft| ft.is_symlink())
                .unwrap_or_else(|_| {
                    sym_meta
                        .as_ref()
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(false)
                });

            let target_meta = if is_symlink {
                fs::metadata(&entry_path).ok()
            } else {
                sym_meta.as_ref().ok().cloned()
            };

            let is_dir = target_meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let kind = match (is_symlink, is_dir) {
                (true, true) => EntryKind::SymlinkDir,
                (true, false) => EntryKind::SymlinkFile,
                (false, true) => EntryKind::Dir,
                (false, false) => EntryKind::File,
            };

            let meta_for_display = sym_meta.ok().or(target_meta.clone());
            let modified = target_meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .or_else(|| meta_for_display.as_ref().and_then(|m| m.modified().ok()));

            let (name, ext) = split_name_ext(&raw_name, kind.is_dir_like());
            let (size_bytes, size_text) = if kind.is_dir_like() {
                (None, "<DIR>".to_string())
            } else if let Some(bytes) = target_meta.as_ref().map(|m| m.len()) {
                (Some(bytes), format_size(bytes))
            } else {
                (None, "?".to_string())
            };

            let date_text = modified
                .map(|m| format_relative_date(m, now))
                .unwrap_or_default();

            let attr_text = meta_for_display
                .as_ref()
                .map(format_attr)
                .unwrap_or_else(|| "??????????".to_string());

            let mode = target_meta
                .as_ref()
                .or(meta_for_display.as_ref())
                .and_then(extract_mode);
            let readonly = target_meta
                .as_ref()
                .or(meta_for_display.as_ref())
                .map(|m| m.permissions().readonly())
                .unwrap_or(false);
            let accessible = target_meta
                .as_ref()
                .map(|m| is_accessible_meta(m, kind.is_dir_like()))
                .unwrap_or(false);

            entries.push(FileEntry {
                name,
                ext,
                path: entry_path,
                kind,
                size_bytes,
                size_text,
                date_text,
                attr_text,
                modified,
                // MIME detection runs asynchronously in the UI layer so directory listing
                // never blocks on MIME DB initialization, globbing, or content sniffing.
                mime_type: None,
                mode,
                readonly,
                accessible,
            });
        }

        Ok(entries)
    }

    fn exists(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok()
    }

    fn is_dir(&self, path: &Path) -> bool {
        fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
    }

    fn file_size(&self, path: &Path) -> Result<u64, FsError> {
        fs::metadata(path)
            .map(|m| m.len())
            .map_err(|err| FsError::from_io(FsAction::Stat, path, None, err))
    }

    fn create_dir(&self, path: &Path) -> Result<(), FsError> {
        fs::create_dir(path)
            .map_err(|err| FsError::from_io(FsAction::CreateDir, path, None, err))
    }

    fn create_file(&self, path: &Path) -> Result<(), FsError> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(|_| ())
            .map_err(|err| FsError::from_io(FsAction::CreateFile, path, None, err))
    }

    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
        let file = File::open(path)
            .map_err(|err| FsError::from_io(FsAction::OpenRead, path, None, err))?;
        Ok(Box::new(file))
    }

    fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            use std::os::unix::fs::OpenOptionsExt;

            // Open first with O_NONBLOCK so FIFOs/devices cannot block, then fstat the
            // opened descriptor (eliminating metadata->open TOCTOU).
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)
                .map_err(|err| FsError::from_io(FsAction::OpenRead, path, None, err))?;
            let meta = file
                .metadata()
                .map_err(|err| FsError::from_io(FsAction::Stat, path, None, err))?;
            if !meta.is_file() {
                return Ok(None);
            }
            let fd = file.as_raw_fd();
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags >= 0 && (flags & libc::O_NONBLOCK) != 0 {
                let _ = unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) };
            }
            Ok(Some(Box::new(file)))
        }
        #[cfg(not(unix))]
        {
            let file = File::open(path)
                .map_err(|err| FsError::from_io(FsAction::OpenRead, path, None, err))?;
            let meta = file
                .metadata()
                .map_err(|err| FsError::from_io(FsAction::Stat, path, None, err))?;
            if !meta.is_file() {
                return Ok(None);
            }
            Ok(Some(Box::new(file)))
        }
    }

    fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|err| FsError::from_io(FsAction::CreateWrite, path, None, err))?;
        Ok(Box::new(file))
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        fs::remove_file(path)
            .map_err(|err| FsError::from_io(FsAction::RemoveFile, path, None, err))
    }

    fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
        fs::remove_dir_all(path)
            .map_err(|err| FsError::from_io(FsAction::RemoveDir, path, None, err))
    }

    fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
        match fs::rename(src, dest) {
            Ok(()) => Ok(true),
            Err(err) => {
                // EXDEV (cross-device link): fall back to streaming copy + delete.
                #[cfg(unix)]
                if err.raw_os_error() == Some(18) {
                    return Ok(false);
                }
                #[cfg(windows)]
                if err.raw_os_error() == Some(17) {
                    return Ok(false);
                }
                Err(FsError::from_io(FsAction::Rename, src, Some(dest), err))
            }
        }
    }

    fn try_copy_file(&self, src: &Path, dest: &Path) -> Result<Option<u64>, FsError> {
        fs::copy(src, dest)
            .map(Some)
            .map_err(|err| FsError::from_io(FsAction::CopyFile, src, Some(dest), err))
    }

    fn set_permissions(&self, path: &Path, mode: u32) -> Result<(), FsError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(mode & 0o7777);
            fs::set_permissions(path, perms)
                .map_err(|err| FsError::from_io(FsAction::SetPermissions, path, None, err))
        }
        #[cfg(not(unix))]
        {
            let _ = mode;
            Err(FsError::Other(format!(
                "Unix mode bits are not supported on '{}'",
                path.display()
            )))
        }
    }

    fn set_readonly(&self, path: &Path, readonly: bool) -> Result<(), FsError> {
        let mut perms = fs::metadata(path)
            .map_err(|err| FsError::from_io(FsAction::Stat, path, None, err))?
            .permissions();
        perms.set_readonly(readonly);
        fs::set_permissions(path, perms)
            .map_err(|err| FsError::from_io(FsAction::SetPermissions, path, None, err))
    }

    fn get_mode(&self, path: &Path) -> Option<u32> {
        fs::metadata(path).ok().and_then(|m| extract_mode(&m))
    }

    fn stat_owner(&self, path: &Path) -> Option<(String, String)> {
        #[cfg(unix)]
        {
            let meta = fs::symlink_metadata(path).ok()?;
            format_uid_gid(&meta)
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            None
        }
    }

    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        fs::canonicalize(path).ok()
    }

    fn local_path(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }

    fn watch_directory(
        &self,
        path: &Path,
        on_event: WatchCallback,
    ) -> Result<Option<Box<dyn DirWatcher>>, String> {
        watch::start_local_watch(path, on_event).map(Some)
    }

    fn detect_mime(
        &self,
        path: &Path,
        raw_name: &str,
        is_dir: bool,
        is_executable: bool,
    ) -> Option<String> {
        if is_dir {
            return None;
        }

        // Fast path: check cached filename/extension lookup before touching the disk.
        if let Some(mime) = detect_mime_from_bytes(raw_name, None, false, false) {
            return Some(mime);
        }

        #[cfg(target_os = "linux")]
        {
            // Only sniff regular, readable files; opening a FIFO (named pipe) blocks indefinitely
            // and opening device nodes can hang or trigger side effects. Background sniffing never
            // triggers elevation prompts.
            let is_readable_regular_file = fs::metadata(path)
                .map(|m| m.is_file() && is_accessible_meta(&m, false))
                .unwrap_or(false);
            if is_readable_regular_file {
                let mut buf = [0u8; 512];
                if let Some(sample) = File::open(path)
                    .ok()
                    .and_then(|mut file| file.read(&mut buf).ok())
                    .filter(|&n| n > 0)
                    .map(|n| &buf[..n])
                {
                    return detect_mime_from_bytes(raw_name, Some(sample), false, is_executable);
                }
            }
        }

        #[cfg(not(target_os = "linux"))]
        let _ = path;

        detect_mime_from_bytes(raw_name, None, false, is_executable)
    }

    fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
        let sym_meta = fs::symlink_metadata(path)
            .map_err(|err| FsError::from_io(FsAction::Stat, path, None, err))?;
        let is_symlink = sym_meta.file_type().is_symlink();
        let target_meta = if is_symlink {
            fs::metadata(path).ok()
        } else {
            Some(sym_meta.clone())
        };
        let is_dir = target_meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let kind = match (is_symlink, is_dir) {
            (true, true) => EntryKind::SymlinkDir,
            (true, false) => EntryKind::SymlinkFile,
            (false, true) => EntryKind::Dir,
            (false, false) => EntryKind::File,
        };
        let raw_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let (name, ext) = split_name_ext(&raw_name, kind.is_dir_like());
        let (size_bytes, size_text) = if kind.is_dir_like() {
            (None, "<DIR>".to_string())
        } else if let Some(bytes) = target_meta.as_ref().map(|m| m.len()) {
            (Some(bytes), format_size(bytes))
        } else {
            (None, "?".to_string())
        };
        let modified = target_meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .or_else(|| sym_meta.modified().ok());
        let date_text = modified
            .map(|m| format_relative_date(m, SystemTime::now()))
            .unwrap_or_default();
        let attr_text = format_attr(&sym_meta);
        let mode = target_meta
            .as_ref()
            .or(Some(&sym_meta))
            .and_then(extract_mode);
        let readonly = target_meta
            .as_ref()
            .map(|m| m.permissions().readonly())
            .unwrap_or_else(|| sym_meta.permissions().readonly());
        let accessible = target_meta
            .as_ref()
            .map(|m| is_accessible_meta(m, kind.is_dir_like()))
            .unwrap_or(false);

        Ok(FileEntry {
            name,
            ext,
            path: path.to_path_buf(),
            kind,
            size_bytes,
            size_text,
            date_text,
            attr_text,
            modified,
            mime_type: None,
            mode,
            readonly,
            accessible,
        })
    }
}
