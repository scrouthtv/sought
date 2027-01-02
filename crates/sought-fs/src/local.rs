use crate::format::{format_attr, format_relative_date, format_size, split_name_ext};
use crate::{
    detect_mime_from_bytes, sort_entries, watch, DirWatcher, EntryKind, FileEntry, FileSystem,
    FsAction, FsError,
    DirectoryBatch, DirectoryCursor, ListingFields, LookupError, RequestContext, ReadSeek, WatchCallback,
};

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::num::NonZeroUsize;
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
fn cached_unix_id_name(
    cache_cell: &'static std::sync::OnceLock<std::sync::RwLock<std::collections::HashMap<u32, String>>>,
    id: u32,
    resolve: impl FnOnce(u32, &mut [libc::c_char]) -> Option<String>,
) -> String {
    use std::collections::HashMap;
    use std::sync::RwLock;

    let cache = cache_cell.get_or_init(|| RwLock::new(HashMap::new()));
    if let Ok(guard) = cache.read()
        && let Some(name) = guard.get(&id)
    {
        return name.clone();
    }

    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let resolved = resolve(id, &mut buf).unwrap_or_else(|| id.to_string());

    if let Ok(mut guard) = cache.write() {
        guard.insert(id, resolved.clone());
    }
    resolved
}

#[cfg(unix)]
fn lookup_unix_user_name(uid: u32) -> String {
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::sync::{OnceLock, RwLock};

    static CACHE: OnceLock<RwLock<HashMap<u32, String>>> = OnceLock::new();
    cached_unix_id_name(&CACHE, uid, |id, buf| unsafe {
        let mut pwd = std::mem::zeroed::<libc::passwd>();
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let rc = libc::getpwuid_r(id, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result);
        (rc == 0 && !result.is_null() && !pwd.pw_name.is_null())
            .then(|| CStr::from_ptr(pwd.pw_name).to_string_lossy().into_owned())
    })
}

#[cfg(unix)]
fn lookup_unix_group_name(gid: u32) -> String {
    use std::collections::HashMap;
    use std::ffi::CStr;
    use std::sync::{OnceLock, RwLock};

    static CACHE: OnceLock<RwLock<HashMap<u32, String>>> = OnceLock::new();
    cached_unix_id_name(&CACHE, gid, |id, buf| unsafe {
        let mut grp = std::mem::zeroed::<libc::group>();
        let mut result: *mut libc::group = std::ptr::null_mut();
        let rc = libc::getgrgid_r(id, &mut grp, buf.as_mut_ptr(), buf.len(), &mut result);
        (rc == 0 && !result.is_null() && !grp.gr_name.is_null())
            .then(|| CStr::from_ptr(grp.gr_name).to_string_lossy().into_owned())
    })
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

fn local_size_hint(stat_size: u64) -> crate::SizeHint {
    if stat_size == 0 {
        crate::SizeHint::Estimated(0)
    } else {
        crate::SizeHint::Exact(stat_size)
    }
}

fn entry_flags(
    name: &str,
    node: Option<&fs::Metadata>,
    target: Option<&fs::Metadata>,
) -> crate::EntryFlags {
    let mut flags = crate::EntryFlags {
        hidden: name.starts_with('.'),
        readonly: target.is_some_and(|meta| meta.permissions().readonly()),
        ..crate::EntryFlags::default()
    };
    #[cfg(not(windows))]
    let _ = node;

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        flags.hidden |= node.is_some_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0);
    }
    if let Some(meta) = target {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{FileTypeExt, PermissionsExt};
            use crate::SpecialKind;

            flags.executable = meta.is_file() && meta.permissions().mode() & 0o111 != 0;
            let file_type = meta.file_type();
            flags.special = if file_type.is_fifo() {
                Some(SpecialKind::Fifo)
            } else if file_type.is_socket() {
                Some(SpecialKind::Socket)
            } else if file_type.is_block_device() {
                Some(SpecialKind::BlockDevice)
            } else if file_type.is_char_device() {
                Some(SpecialKind::CharacterDevice)
            } else {
                None
            };
        }
        if !meta.is_file() && !meta.is_dir() && !meta.is_symlink() && flags.special.is_none() {
            flags.special = Some(crate::SpecialKind::Other);
        }
    }
    flags
}

/// Windows cloud placeholders expose recall attributes without requesting their data.
#[cfg(windows)]
fn is_local_placeholder(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    };
    metadata.file_attributes()
        & (FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN)
        != 0
}

#[cfg(not(windows))]
fn is_local_placeholder(_metadata: &fs::Metadata) -> bool {
    false
}

fn local_entry(dir_entry: fs::DirEntry, fields: ListingFields, now: SystemTime) -> FileEntry {
    let entry_path = dir_entry.path();
    let raw_name = dir_entry.file_name().to_string_lossy().into_owned();
    let sym_meta = if fields == ListingFields::Panel {
        dir_entry.metadata().ok()
    } else {
        None
    };
    let file_type = dir_entry.file_type().ok().or_else(|| sym_meta.as_ref().map(fs::Metadata::file_type));
    let is_symlink = file_type.as_ref().is_some_and(fs::FileType::is_symlink);
    let (target_meta, missing_target) = if is_symlink {
        match fs::metadata(&entry_path) {
            Ok(metadata) => (Some(metadata), false),
            Err(error) => (None, error.kind() == std::io::ErrorKind::NotFound),
        }
    } else {
        (sym_meta.clone(), false)
    };
    let is_dir = target_meta.as_ref().map_or_else(
        || file_type.as_ref().is_some_and(fs::FileType::is_dir),
        fs::Metadata::is_dir,
    );
    let kind = match (is_symlink, is_dir) {
        (true, true) => EntryKind::SymlinkDir,
        (true, false) => EntryKind::SymlinkFile,
        (false, true) => EntryKind::Dir,
        (false, false) => EntryKind::File,
    };
    let meta_for_display = sym_meta.or(target_meta.clone());
    let (name, ext) = split_name_ext(&raw_name, kind.is_dir_like());
    if fields == ListingFields::Names {
        return FileEntry {
            name,
            ext,
            path: entry_path,
            kind,
            flags: entry_flags(&raw_name, meta_for_display.as_ref(), target_meta.as_ref()),
            size_bytes: None,
            size_text: String::new(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: None,
            mode: None,
            readonly: false,
            accessible: true,
        };
    }

    let modified = target_meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .or_else(|| meta_for_display.as_ref().and_then(|m| m.modified().ok()));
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
    FileEntry {
        name,
        ext,
        path: entry_path,
        kind,
        flags: entry_flags(&raw_name, meta_for_display.as_ref(), target_meta.as_ref()),
        size_bytes,
        size_text,
        date_text,
        attr_text,
        modified,
        // MIME detection runs asynchronously in the UI layer so directory listing
        // never blocks on MIME DB initialization, globbing, or content sniffing.
        mime_type: None,
        mode: target_meta.as_ref().and_then(extract_mode),
        readonly: target_meta.as_ref().is_some_and(|meta| meta.permissions().readonly()),
        accessible: missing_target || target_meta.as_ref().is_some_and(|meta| is_accessible_meta(meta, is_dir)),
    }
}

struct LocalDirectory {
    entries: fs::ReadDir,
    parent: Option<FileEntry>,
    fields: ListingFields,
    now: SystemTime,
}

impl DirectoryCursor for LocalDirectory {
    fn next_batch(&mut self, limit: NonZeroUsize, context: &RequestContext) -> DirectoryBatch {
        let mut entries = Vec::new();
        let mut end = None;
        while entries.len() < limit.get() {
            if let Err(error) = context.check_cancelled() {
                end = Some(Err(error));
                break;
            }
            let entry = if let Some(parent) = self.parent.take() {
                context.charge(0, 1).map(|()| parent)
            } else {
                match self.entries.next() {
                    Some(Ok(entry)) => context.charge(0, 1)
                        .map(|()| local_entry(entry, self.fields, self.now)),
                    Some(Err(error)) => {
                        end = Some(Err(LookupError::from_io(error)));
                        break;
                    }
                    None => {
                        end = Some(Ok(()));
                        break;
                    }
                }
            };
            match entry {
                Ok(entry) => entries.push(entry),
                Err(error) => {
                    end = Some(Err(error));
                    break;
                }
            }
        }
        DirectoryBatch { entries, end }
    }
}

impl crate::ScratchStore for LocalFs {
    fn open(&self) -> Result<Box<dyn crate::ScratchFile>, crate::LookupError> {
        tempfile::tempfile().map(|file| Box::new(file) as Box<dyn crate::ScratchFile>)
            .map_err(|error| crate::LookupError::new(crate::LookupError::from_io(error).kind, "Cannot open private scratch storage"))
    }
}

pub(crate) fn directory_link_is_cyclic(
    root: &Path,
    link: &Path,
    canonicalize: impl Fn(&Path) -> Option<PathBuf>,
) -> bool {
    let Some(target) = canonicalize(link) else {
        return false;
    };
    link.ancestors()
        .skip(1)
        .take_while(|ancestor| ancestor.starts_with(root))
        .any(|ancestor| canonicalize(ancestor).as_ref() == Some(&target))
}

fn local_permission_detail(action: FsAction, path: &Path, error: LookupError) -> LookupError {
    if error.kind == crate::LookupErrorKind::PermissionDenied {
        return LookupError::new(error.kind, crate::error::diagnose_permission_denied(action, path, None));
    }
    error
}

impl FileSystem for LocalFs {
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let mut entries = self.read_directory_unsorted(path)?;
        sort_entries(&mut entries);
        Ok(entries)
    }

    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let context = RequestContext::default();
        let mut cursor = self.open_directory(path, ListingFields::Panel, &context)
            .map_err(|error| FsError::from_lookup(FsAction::ReadDir, path, error))?;
        let mut entries = Vec::new();
        loop {
            let batch = cursor.next_batch(NonZeroUsize::new(512).unwrap(), &context);
            entries.extend(batch.entries);
            if let Some(result) = batch.end {
                return result.map(|()| entries).map_err(|error| FsError::from_lookup(FsAction::ReadDir, path, error));
            }
        }
    }

    fn open_directory(
        &self,
        path: &Path,
        fields: ListingFields,
        context: &RequestContext,
    ) -> Result<Box<dyn DirectoryCursor>, LookupError> {
        context.check_cancelled()?;
        let entries = fs::read_dir(path).map_err(|error| {
            let error = LookupError::from_io(error);
            local_permission_detail(FsAction::ReadDir, path, LookupError::new(error.kind, format!("Cannot open '{}': {error}", path.display())))
        })?;
        context.check_cancelled()?;
        Ok(Box::new(LocalDirectory {
            entries,
            parent: path.parent().map(|path| FileEntry::parent(path.to_path_buf())),
            fields,
            now: SystemTime::now(),
        }))
    }

    fn scan_totals_cancellable(
        &self,
        path: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, u64)>, String> {
        fn count_path(
            path: PathBuf,
            root: &Path,
            directories: &mut Vec<PathBuf>,
            totals: &mut (usize, u64),
        ) -> Result<(), String> {
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {
                    if path != root
                        && directory_link_is_cyclic(root, &path, |entry| fs::canonicalize(entry).ok())
                    {
                        return Err(format!(
                            "Directory link '{}' points back to an ancestor",
                            path.display()
                        ));
                    }
                    directories.push(path);
                }
                metadata => {
                    totals.0 += 1;
                    totals.1 += metadata.map_or(0, |metadata| metadata.len());
                }
            }
            Ok(())
        }

        if cancelled() {
            return Ok(None);
        }
        let mut directories = Vec::new();
        let mut totals = (0, 0);
        count_path(path.to_path_buf(), path, &mut directories, &mut totals)?;
        while let Some(dir) = directories.pop() {
            if cancelled() {
                return Ok(None);
            }
            // Finish scanning this directory before opening a child so deep trees need one handle.
            let mut entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) if crate::error::is_io_permission_denied(&error) => continue,
                Err(error) => return Err(format!("Cannot open '{}': {error}", dir.display())),
            };
            loop {
                if cancelled() {
                    return Ok(None);
                }
                let Some(entry) = entries.next() else {
                    break;
                };
                let Ok(entry) = entry else {
                    continue;
                };
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => directories.push(entry.path()),
                    Ok(kind) if kind.is_file() => {
                        totals.0 += 1;
                        totals.1 += entry.metadata().map_or(0, |metadata| metadata.len());
                    }
                    _ => count_path(entry.path(), path, &mut directories, &mut totals)?,
                }
            }
        }
        Ok((!cancelled()).then_some(totals))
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

    fn inspect_write_destination(
        &self,
        path: &Path,
        context: &crate::RequestContext,
    ) -> Result<crate::WriteDestination, crate::LookupError> {
        context.charge(0, 1)?;
        crate::local_staged_write::inspect(path).map_err(|error| local_permission_detail(FsAction::Stat, path, error))
    }

    fn begin_staged_write(
        &self,
        path: &Path,
        context: &crate::RequestContext,
    ) -> Result<Box<dyn crate::StagedWrite>, crate::LookupError> {
        context.check_cancelled()?;
        crate::local_staged_write::begin(path, context).map_err(|error| local_permission_detail(FsAction::CreateWrite, path, error))
    }

    fn try_rename_noreplace(&self, src: &Path, dest: &Path) -> Result<bool, crate::LookupError> {
        crate::local_staged_write::rename_noreplace(src, dest)
            .map_err(crate::local_staged_write::publication_error)
            .map_err(|error| {
                if error.kind == crate::LookupErrorKind::PermissionDenied {
                    crate::LookupError::new(
                        error.kind,
                        crate::error::diagnose_permission_denied(FsAction::Rename, src, Some(dest)),
                    )
                } else {
                    error
                }
            })
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            if let Ok(meta) = fs::symlink_metadata(path)
                && (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY) != 0
                && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            {
                return fs::remove_dir(path)
                    .map_err(|err| FsError::from_io(FsAction::RemoveFile, path, None, err));
            }
        }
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = perms.mode();
            perms.set_mode(if readonly { mode & !0o222 } else { mode | 0o200 });
        }
        #[cfg(not(unix))]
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
            let meta = fs::metadata(path).ok()?;
            format_uid_gid(&meta)
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            None
        }
    }

    fn lookup_metadata(
        &self,
        path: &Path,
        context: &crate::RequestContext,
    ) -> Result<Option<crate::EntryMetadata>, crate::LookupError> {
        use std::io::ErrorKind;

        context.charge(0, 1)?;
        let node = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(crate::LookupError::from_io(error)),
        };
        let is_link = node.is_symlink();
        let followed = if is_link {
            context.check_cancelled()?;
            // The link was found. Following it only supplies target hints.
            fs::metadata(path).ok()
        } else {
            None
        };
        context.check_cancelled()?;
        let target = if is_link { followed.as_ref() } else { Some(&node) };
        let kind = match (is_link, target.is_some_and(fs::Metadata::is_dir)) {
            (true, true) => EntryKind::SymlinkDir,
            (true, false) => EntryKind::SymlinkFile,
            (false, true) => EntryKind::Dir,
            (false, false) => EntryKind::File,
        };
        let mut metadata = crate::EntryMetadata::new(kind);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        metadata.flags = entry_flags(&name, Some(&node), target);
        // Some virtual kernel files are regular files with a reported length of zero.
        metadata.size = target
            .filter(|meta| meta.is_file())
            .map_or(crate::SizeHint::Unknown, |meta| local_size_hint(meta.len()));
        if let Some(target) = target.filter(|meta| meta.is_file()) {
            if is_local_placeholder(target) {
                metadata.open_cost = crate::AccessCost::Expensive;
                metadata.residency = crate::Residency::Partial;
            } else if !is_accessible_meta(target, false) {
                metadata.open_cost = crate::AccessCost::Expensive;
            } else {
                metadata.open_cost = crate::AccessCost::Cheap;
            }
        }
        metadata.modified = target.unwrap_or(&node).modified().ok();
        Ok(Some(metadata))
    }

    fn open_byte_source(
        &self,
        path: &Path,
        metadata: Option<&crate::EntryMetadata>,
        context: &crate::RequestContext,
    ) -> Result<crate::ByteSource, crate::LookupError> {
        context.check_cancelled()?;
        if metadata.is_none() {
            // Metadata lookup may already have returned an error. Recheck the node type
            // before opening to avoid blocking on an unclassified special file.
            let node = fs::metadata(path).map_err(crate::LookupError::from_io)?;
            if !node.is_file() {
                return Err(crate::LookupError::new(
                    crate::LookupErrorKind::Unsupported,
                    "Source is not a regular file",
                ));
            }
            if matches!(context.intent(), crate::RequestIntent::Hover | crate::RequestIntent::Background)
                && is_local_placeholder(&node)
            {
                return Err(crate::LookupError::new(crate::LookupErrorKind::Unsupported, "Source requires an explicit open"));
            }
        } else if metadata.is_some_and(|entry| !entry.allows_preview_content(context.intent())) {
            return Err(crate::LookupError::new(
                crate::LookupErrorKind::Unsupported,
                "Source is unavailable for this read",
            ));
        }
        context.check_cancelled()?;
        let file = File::open(path)
            .map_err(crate::LookupError::from_io)
            .map_err(|error| local_permission_detail(FsAction::OpenRead, path, error))?;
        let mut hints = metadata.map_or_else(
            crate::ByteSourceHints::default,
            crate::ByteSourceHints::from,
        );
        let opened = file.metadata().map_err(crate::LookupError::from_io)?;
        if !opened.is_file() {
            return Err(crate::LookupError::new(
                crate::LookupErrorKind::Unsupported,
                "Source is not a regular file",
            ));
        }
        hints.length = local_size_hint(opened.len());
        hints.reopenability = crate::Reopenability::Reopenable;
        context.check_cancelled()?;
        let ordinary_file = hints.length.exact().is_some();
        let source = crate::ByteSource::legacy_seekable(Box::new(file), hints);
        Ok(if ordinary_file { source.with_efficient_seek() } else { source })
    }

    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        fs::canonicalize(path).ok()
    }

    fn list_move_source(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let map_error = |error| FsError::from_io(FsAction::ReadDir, path, None, error);
        let listing = fs::read_dir(path).map_err(map_error)?;
        listing
            .map(|entry| {
                let entry = entry.map_err(map_error)?;
                self.stat_entry(&entry.path())
            })
            .collect()
    }

    fn move_source_stamp(&self, path: &Path) -> Result<Option<crate::MoveSourceStamp>, FsError> {
        match local_move_stamp(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            result => result.map_err(|error| FsError::from_io(FsAction::Stat, path, None, error)),
        }
    }

    fn remove_copied_source(&self, path: &Path, expected: &crate::MoveSourceStamp) -> Result<(), FsError> {
        let current = self.move_source_stamp(path)?;
        // Removing the copied children changes their parent directory's revision.
        // Match its identity here and let the empty-only removal check its contents.
        if !current.as_ref().is_some_and(|stamp| {
            stamp.identity == expected.identity && stamp.directory == expected.directory
                && (expected.directory || stamp.revision == expected.revision)
        }) {
            return Err(format!("Source changed: '{}'", path.display()).into());
        }
        let result = if expected.directory { fs::remove_dir(path) } else { fs::remove_file(path) };
        result.map_err(|error| FsError::from_io(if expected.directory { FsAction::RemoveDir } else { FsAction::RemoveFile }, path, None, error))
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
            // Only sniff regular files; opening a FIFO (named pipe) blocks indefinitely
            // and opening device nodes can hang or trigger side effects.
            let is_regular_file =
                fs::metadata(path).is_ok_and(|m| m.is_file() && is_accessible_meta(&m, false));
            if is_regular_file {
                let mut buf = [0u8; 512];
                use std::os::unix::fs::OpenOptionsExt;
                if let Some(sample) = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK)
                    .open(path).ok()
                    .filter(|file| file.metadata().is_ok_and(|metadata| metadata.is_file()))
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
        let (target_meta, missing_target) = if is_symlink {
            match fs::metadata(path) {
                Ok(metadata) => (Some(metadata), false),
                Err(error) => (None, error.kind() == std::io::ErrorKind::NotFound),
            }
        } else {
            (Some(sym_meta.clone()), false)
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
            .unwrap_or(missing_target);

        Ok(FileEntry {
            name,
            ext,
            path: path.to_path_buf(),
            kind,
            flags: entry_flags(&raw_name, Some(&sym_meta), target_meta.as_ref()),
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

#[cfg(unix)]
pub(crate) fn local_move_stamp(path: &Path) -> std::io::Result<Option<crate::MoveSourceStamp>> {
    Ok(stamp_from_metadata(&fs::symlink_metadata(path)?))
}

#[cfg(unix)]
pub(crate) fn local_open_stamp(file: &File) -> std::io::Result<Option<crate::MoveSourceStamp>> {
    Ok(stamp_from_metadata(&file.metadata()?))
}

#[cfg(unix)]
pub(crate) fn stamp_from_metadata(metadata: &fs::Metadata) -> Option<crate::MoveSourceStamp> {
    use std::os::unix::fs::MetadataExt;
    if !metadata.is_file() && !metadata.is_dir() {
        return None;
    }
    Some(crate::MoveSourceStamp {
        identity: vec![metadata.dev(), metadata.ino()],
        revision: vec![
            metadata.size(),
            metadata.mtime() as u64,
            metadata.mtime_nsec() as u64,
            metadata.ctime() as u64,
            metadata.ctime_nsec() as u64,
        ],
        directory: metadata.is_dir(),
    })
}

#[cfg(windows)]
pub(crate) fn local_move_stamp(path: &Path) -> std::io::Result<Option<crate::MoveSourceStamp>> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    local_open_stamp(&file)
}

#[cfg(windows)]
pub(crate) fn local_open_stamp(file: &File) -> std::io::Result<Option<crate::MoveSourceStamp>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        GetFileInformationByHandle,
    };
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The open file keeps the handle valid. The API initializes info on success.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let info = unsafe { info.assume_init() };
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.nFileIndexHigh == 0 && info.nFileIndexLow == 0)
    {
        return Ok(None);
    }
    let combine = |high, low| (u64::from(high) << 32) | u64::from(low);
    let time = |value: windows_sys::Win32::Foundation::FILETIME| {
        combine(value.dwHighDateTime, value.dwLowDateTime)
    };
    Ok(Some(crate::MoveSourceStamp {
        identity: vec![
            u64::from(info.dwVolumeSerialNumber),
            combine(info.nFileIndexHigh, info.nFileIndexLow),
            time(info.ftCreationTime),
        ],
        revision: vec![
            combine(info.nFileSizeHigh, info.nFileSizeLow),
            time(info.ftLastWriteTime),
        ],
        directory: info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
    }))
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn local_move_stamp(_path: &Path) -> std::io::Result<Option<crate::MoveSourceStamp>> {
    Ok(None)
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn local_open_stamp(_file: &File) -> std::io::Result<Option<crate::MoveSourceStamp>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_from_a_local_stat_preserves_the_value_without_promising_eof() {
        assert_eq!(local_size_hint(0), crate::SizeHint::Estimated(0));
        assert_eq!(local_size_hint(12), crate::SizeHint::Exact(12));
    }


    #[test]
    fn only_a_link_to_an_ancestor_in_the_source_is_cyclic() {
        let root = Path::new("tree");
        let canonicalize = |path: &Path| {
            [
                ("tree", "actual/tree"),
                ("tree/alias", "actual/outside"),
                ("tree/alias/back", "actual/tree"),
                ("tree/alias/again", "actual/outside"),
                ("tree/another_alias", "actual/outside"),
            ]
            .into_iter()
            .find_map(|(name, target)| (Path::new(name) == path).then(|| PathBuf::from(target)))
        };

        for link in ["tree/alias/back", "tree/alias/again"] {
            assert!(directory_link_is_cyclic(root, Path::new(link), canonicalize));
        }
        for link in ["tree/alias", "tree/another_alias", "tree/broken"] {
            assert!(!directory_link_is_cyclic(root, Path::new(link), canonicalize));
        }
    }

}
