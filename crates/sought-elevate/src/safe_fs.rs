//! Race-resistant, symlink- and junction-safe [`FileSystem`] backend used exclusively
//! inside the elevated helper process.
//!
//! # Protections
//! - **Unix**: Component-by-component directory traversal via `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`
//!   so no intermediate symlink can redirect an elevated operation. Every leaf operation runs
//!   relative to the pinned parent `dirfd` (`openat` with `O_NOFOLLOW`, `fstat` on the opened FD,
//!   `fchmod` on the opened FD, `mkdirat`, `unlinkat`, `renameat`, and recursive `remove_dir_all`
//!   using `fdopendir` + `fstatat(AT_SYMLINK_NOFOLLOW)` without ever recursing into symlinks).
//! - **Windows**: Rejects relative/UNC/device paths and non-canonical `.`/`..` components,
//!   pins every ancestor directory from drive root via `NtCreateFile` with
//!   `OBJECT_ATTRIBUTES.RootDirectory` and `FILE_OPEN_REPARSE_POINT`, verifies
//!   `FILE_ATTRIBUTE_REPARSE_POINT` is unset on every handle, and keeps the parent handle
//!   open while performing every read, metadata query, enumeration, and mutation through
//!   handle-relative / handle-bound primitives (`NtCreateFile(RootDirectory)`,
//!   `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)`,
//!   `SetFileInformationByHandle` for `FileDispositionInfoEx`/`FileDispositionInfo`,
//!   `FileRenameInfo` with `RootDirectory`, and `FileBasicInfo`). No path is ever reopened
//!   after validation.

/// Hardened local filesystem backend executed inside the elevated helper.
#[derive(Debug, Default, Clone, Copy)]
pub struct SafeElevatedFs;

#[cfg(unix)]
mod unix_impl {
    use sought_fs::{
        format_relative_date, format_size, sort_entries, split_name_ext, EntryKind, FileEntry,
        FileSystem, FsAction, FsError, ReadSeek,
    };
    use std::ffi::{CStr, CString, OsStr, OsString};
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[allow(clippy::unnecessary_cast)]
    fn mode_to_u32(mode: libc::mode_t) -> u32 {
        mode as u32
    }

    fn os_str_to_cstring(s: &OsStr, path: &Path) -> Result<CString, FsError> {
        CString::new(s.as_bytes()).map_err(|_| {
            FsError::Other(format!(
                "Path contains interior NUL byte: '{}'",
                path.display()
            ))
        })
    }

    fn map_open_err(action: FsAction, path: &Path, secondary: Option<&Path>, err: io::Error) -> FsError {
        if err.raw_os_error() == Some(libc::ELOOP) {
            return FsError::Other(format!(
                "Refusing elevated {} on symlink or symlink component: '{}'",
                action.label(),
                path.display()
            ));
        }
        FsError::from_io(action, path, secondary, err)
    }

    /// Walk every directory component of an absolute path using `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`.
    fn open_dir_nofollow(path: &Path, action: FsAction) -> Result<OwnedFd, FsError> {
        if !path.is_absolute() {
            return Err(FsError::Other(format!(
                "Elevated {} requires an absolute path: '{}'",
                action.label(),
                path.display()
            )));
        }

        let root_c = CString::new("/").unwrap();
        let root_fd = unsafe {
            libc::open(
                root_c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if root_fd < 0 {
            return Err(map_open_err(action, path, None, io::Error::last_os_error()));
        }
        let mut cur = unsafe { OwnedFd::from_raw_fd(root_fd) };

        for comp in path.components() {
            match comp {
                Component::RootDir => {}
                Component::Normal(seg) => {
                    let seg_c = os_str_to_cstring(seg, path)?;
                    let next_fd = unsafe {
                        libc::openat(
                            cur.as_raw_fd(),
                            seg_c.as_ptr(),
                            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                        )
                    };
                    if next_fd < 0 {
                        return Err(map_open_err(action, path, None, io::Error::last_os_error()));
                    }
                    cur = unsafe { OwnedFd::from_raw_fd(next_fd) };
                }
                Component::ParentDir | Component::CurDir | Component::Prefix(_) => {
                    return Err(FsError::Other(format!(
                        "Refusing non-canonical path component in '{}'",
                        path.display()
                    )));
                }
            }
        }
        Ok(cur)
    }

    /// Pin the parent directory FD (with zero symlink traversal) and return `(parent_fd, leaf_name)`.
    fn open_parent_and_leaf(path: &Path, action: FsAction) -> Result<(OwnedFd, CString), FsError> {
        if !path.is_absolute() {
            return Err(FsError::Other(format!(
                "Elevated {} requires an absolute path: '{}'",
                action.label(),
                path.display()
            )));
        }
        let mut normals: Vec<&OsStr> = Vec::new();
        for comp in path.components() {
            match comp {
                Component::RootDir => {}
                Component::Normal(seg) => normals.push(seg),
                Component::ParentDir | Component::CurDir | Component::Prefix(_) => {
                    return Err(FsError::Other(format!(
                        "Refusing non-canonical path component in '{}'",
                        path.display()
                    )));
                }
            }
        }
        let Some((leaf, parents)) = normals.split_last() else {
            return Err(FsError::Other(format!(
                "Cannot perform {} on root directory '/'",
                action.label()
            )));
        };

        let root_c = CString::new("/").unwrap();
        let root_fd = unsafe {
            libc::open(
                root_c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if root_fd < 0 {
            return Err(map_open_err(action, path, None, io::Error::last_os_error()));
        }
        let mut cur = unsafe { OwnedFd::from_raw_fd(root_fd) };
        for seg in parents {
            let seg_c = os_str_to_cstring(seg, path)?;
            let next_fd = unsafe {
                libc::openat(
                    cur.as_raw_fd(),
                    seg_c.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if next_fd < 0 {
                return Err(map_open_err(action, path, None, io::Error::last_os_error()));
            }
            cur = unsafe { OwnedFd::from_raw_fd(next_fd) };
        }
        let leaf_c = os_str_to_cstring(leaf, path)?;
        Ok((cur, leaf_c))
    }

    fn fstat_fd(fd: RawFd) -> io::Result<libc::stat> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::fstat(fd, &mut st) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(st)
    }

    fn fstatat_nofollow(parent_fd: RawFd, leaf: &CStr) -> io::Result<libc::stat> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            libc::fstatat(parent_fd, leaf.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW)
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(st)
    }

    fn clear_nonblock(fd: RawFd) -> io::Result<()> {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if (flags & libc::O_NONBLOCK) != 0 {
            let rc = unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) };
            if rc < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    fn open_regular_read_nofollow(path: &Path) -> Result<File, FsError> {
        let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::OpenRead)?;
        // O_NOFOLLOW rejects leaf symlinks atomically; O_NONBLOCK prevents blocking on FIFOs/devices.
        let raw_fd = unsafe {
            libc::openat(
                parent_fd.as_raw_fd(),
                leaf.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw_fd < 0 {
            return Err(map_open_err(
                FsAction::OpenRead,
                path,
                None,
                io::Error::last_os_error(),
            ));
        }
        let owned = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let st = fstat_fd(owned.as_raw_fd())
            .map_err(|e| FsError::from_io(FsAction::Stat, path, None, e))?;
        if (st.st_mode & libc::S_IFMT) != libc::S_IFREG {
            return Err(FsError::Other(format!(
                "Refusing elevated read on non-regular file '{}'",
                path.display()
            )));
        }
        clear_nonblock(owned.as_raw_fd())
            .map_err(|e| FsError::from_io(FsAction::OpenRead, path, None, e))?;
        Ok(File::from(owned))
    }

    fn stat_to_entry(entry_path: PathBuf, raw_name: &str, st: &libc::stat, now: SystemTime) -> FileEntry {
        let ft = st.st_mode & libc::S_IFMT;
        let is_symlink = ft == libc::S_IFLNK;
        let is_dir = ft == libc::S_IFDIR;
        let kind = match (is_symlink, is_dir) {
            (true, _) => EntryKind::SymlinkFile,
            (false, true) => EntryKind::Dir,
            (false, false) => EntryKind::File,
        };
        let (name, ext) = split_name_ext(raw_name, kind.is_dir_like());
        let (size_bytes, size_text) = if kind.is_dir_like() {
            (None, "<DIR>".to_string())
        } else {
            let bytes = st.st_size.max(0) as u64;
            (Some(bytes), format_size(bytes))
        };
        let modified = if st.st_mtime >= 0 {
            Some(UNIX_EPOCH + Duration::from_secs(st.st_mtime as u64))
        } else {
            None
        };
        let date_text = modified
            .map(|m| format_relative_date(m, now))
            .unwrap_or_default();
        let mode_raw = mode_to_u32(st.st_mode);
        let attr_text = unix_mode::to_string(mode_raw);
        let readonly = (mode_raw & 0o222) == 0;

        FileEntry {
            name,
            ext,
            path: entry_path,
            kind,
            size_bytes,
            size_text,
            date_text,
            attr_text,
            modified,
            mime_type: None,
            mode: Some(mode_raw & 0o7777),
            readonly,
            accessible: true,
        }
    }

    /// Recursively remove directory contents relative to `dir_fd` using `fstatat(AT_SYMLINK_NOFOLLOW)`
    /// and `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`. Symlinks are unlinked directly and
    /// NEVER traversed.
    fn remove_dir_contents_nofollow(dir_fd: OwnedFd, path_for_err: &Path) -> Result<(), FsError> {
        let dir_ptr = unsafe { libc::fdopendir(dir_fd.into_raw_fd()) };
        if dir_ptr.is_null() {
            return Err(FsError::from_io(
                FsAction::RemoveDir,
                path_for_err,
                None,
                io::Error::last_os_error(),
            ));
        }

        struct DirGuard(*mut libc::DIR);
        impl Drop for DirGuard {
            fn drop(&mut self) {
                unsafe {
                    libc::closedir(self.0);
                }
            }
        }
        let guard = DirGuard(dir_ptr);
        let raw_dir_fd = unsafe { libc::dirfd(guard.0) };

        let mut child_names: Vec<CString> = Vec::new();
        loop {
            let entry = unsafe { libc::readdir(guard.0) };
            if entry.is_null() {
                break;
            }
            let name_c = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            let bytes = name_c.to_bytes();
            if bytes == b"." || bytes == b".." {
                continue;
            }
            child_names.push(name_c.to_owned());
        }

        for child in child_names {
            let st = match fstatat_nofollow(raw_dir_fd, &child) {
                Ok(s) => s,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    return Err(FsError::from_io(FsAction::RemoveDir, path_for_err, None, e));
                }
            };
            let ft = st.st_mode & libc::S_IFMT;
            if ft == libc::S_IFDIR {
                // Real directory: open with O_NOFOLLOW | O_DIRECTORY and recurse.
                let sub_fd = unsafe {
                    libc::openat(
                        raw_dir_fd,
                        child.as_ptr(),
                        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    )
                };
                if sub_fd < 0 {
                    return Err(map_open_err(
                        FsAction::RemoveDir,
                        path_for_err,
                        None,
                        io::Error::last_os_error(),
                    ));
                }
                let sub_owned = unsafe { OwnedFd::from_raw_fd(sub_fd) };
                let sub_path = path_for_err.join(OsString::from_vec(child.as_bytes().to_vec()));
                remove_dir_contents_nofollow(sub_owned, &sub_path)?;
                let rc = unsafe { libc::unlinkat(raw_dir_fd, child.as_ptr(), libc::AT_REMOVEDIR) };
                if rc != 0 {
                    return Err(FsError::from_io(
                        FsAction::RemoveDir,
                        &sub_path,
                        None,
                        io::Error::last_os_error(),
                    ));
                }
            } else {
                // File, symlink, FIFO, etc.: unlink directly without ever following symlinks.
                let rc = unsafe { libc::unlinkat(raw_dir_fd, child.as_ptr(), 0) };
                if rc != 0 {
                    let sub_path = path_for_err.join(OsString::from_vec(child.as_bytes().to_vec()));
                    return Err(FsError::from_io(
                        FsAction::RemoveFile,
                        &sub_path,
                        None,
                        io::Error::last_os_error(),
                    ));
                }
            }
        }
        Ok(())
    }

    impl FileSystem for super::SafeElevatedFs {
        fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            let mut entries = self.read_directory_unsorted(path)?;
            sort_entries(&mut entries);
            Ok(entries)
        }

        fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            let dir_fd = open_dir_nofollow(path, FsAction::ReadDir)?;
            let dir_ptr = unsafe { libc::fdopendir(dir_fd.into_raw_fd()) };
            if dir_ptr.is_null() {
                return Err(FsError::from_io(
                    FsAction::ReadDir,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            struct DirGuard(*mut libc::DIR);
            impl Drop for DirGuard {
                fn drop(&mut self) {
                    unsafe { libc::closedir(self.0) };
                }
            }
            let guard = DirGuard(dir_ptr);
            let raw_dir_fd = unsafe { libc::dirfd(guard.0) };

            let now = SystemTime::now();
            let mut entries = Vec::new();
            if let Some(parent) = path.parent() {
                entries.push(FileEntry::parent(parent.to_path_buf()));
            }

            loop {
                let entry = unsafe { libc::readdir(guard.0) };
                if entry.is_null() {
                    break;
                }
                let name_c = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
                let bytes = name_c.to_bytes();
                if bytes == b"." || bytes == b".." {
                    continue;
                }
                let os_name = OsString::from_vec(bytes.to_vec());
                let raw_name = os_name.to_string_lossy().into_owned();
                let entry_path = path.join(&os_name);
                if let Ok(st) = fstatat_nofollow(raw_dir_fd, name_c) {
                    entries.push(stat_to_entry(entry_path, &raw_name, &st, now));
                }
            }
            Ok(entries)
        }

        fn exists(&self, path: &Path) -> bool {
            if path == Path::new("/") {
                return true;
            }
            let Ok((parent_fd, leaf)) = open_parent_and_leaf(path, FsAction::Stat) else {
                return false;
            };
            fstatat_nofollow(parent_fd.as_raw_fd(), &leaf).is_ok()
        }

        fn is_dir(&self, path: &Path) -> bool {
            if path == Path::new("/") {
                return true;
            }
            let Ok((parent_fd, leaf)) = open_parent_and_leaf(path, FsAction::Stat) else {
                return false;
            };
            fstatat_nofollow(parent_fd.as_raw_fd(), &leaf)
                .map(|st| (st.st_mode & libc::S_IFMT) == libc::S_IFDIR)
                .unwrap_or(false)
        }

        fn file_size(&self, path: &Path) -> Result<u64, FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::Stat)?;
            let st = fstatat_nofollow(parent_fd.as_raw_fd(), &leaf)
                .map_err(|e| FsError::from_io(FsAction::Stat, path, None, e))?;
            Ok(st.st_size.max(0) as u64)
        }

        fn create_dir(&self, path: &Path) -> Result<(), FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::CreateDir)?;
            let rc = unsafe { libc::mkdirat(parent_fd.as_raw_fd(), leaf.as_ptr(), 0o755) };
            if rc != 0 {
                return Err(FsError::from_io(
                    FsAction::CreateDir,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            Ok(())
        }

        fn create_file(&self, path: &Path) -> Result<(), FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::CreateFile)?;
            let fd = unsafe {
                libc::openat(
                    parent_fd.as_raw_fd(),
                    leaf.as_ptr(),
                    libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    0o600,
                )
            };
            if fd < 0 {
                return Err(map_open_err(
                    FsAction::CreateFile,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            let _owned = unsafe { OwnedFd::from_raw_fd(fd) };
            Ok(())
        }

        fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
            Ok(Box::new(open_regular_read_nofollow(path)?))
        }

        fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
            Ok(Some(Box::new(open_regular_read_nofollow(path)?)))
        }

        fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::CreateWrite)?;
            let fd = unsafe {
                libc::openat(
                    parent_fd.as_raw_fd(),
                    leaf.as_ptr(),
                    libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                    0o600,
                )
            };
            if fd < 0 {
                return Err(map_open_err(
                    FsAction::CreateWrite,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            let owned = unsafe { OwnedFd::from_raw_fd(fd) };
            Ok(Box::new(File::from(owned)))
        }

        fn remove_file(&self, path: &Path) -> Result<(), FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::RemoveFile)?;
            let rc = unsafe { libc::unlinkat(parent_fd.as_raw_fd(), leaf.as_ptr(), 0) };
            if rc != 0 {
                return Err(FsError::from_io(
                    FsAction::RemoveFile,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            Ok(())
        }

        fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::RemoveDir)?;
            let target_fd = unsafe {
                libc::openat(
                    parent_fd.as_raw_fd(),
                    leaf.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if target_fd < 0 {
                return Err(map_open_err(
                    FsAction::RemoveDir,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            let target_owned = unsafe { OwnedFd::from_raw_fd(target_fd) };
            remove_dir_contents_nofollow(target_owned, path)?;
            let rc = unsafe {
                libc::unlinkat(parent_fd.as_raw_fd(), leaf.as_ptr(), libc::AT_REMOVEDIR)
            };
            if rc != 0 {
                return Err(FsError::from_io(
                    FsAction::RemoveDir,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            Ok(())
        }

        fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
            let (src_parent, src_leaf) = open_parent_and_leaf(src, FsAction::Rename)?;
            let (dst_parent, dst_leaf) = open_parent_and_leaf(dest, FsAction::Rename)?;
            let rc = unsafe {
                libc::renameat(
                    src_parent.as_raw_fd(),
                    src_leaf.as_ptr(),
                    dst_parent.as_raw_fd(),
                    dst_leaf.as_ptr(),
                )
            };
            if rc == 0 {
                return Ok(true);
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EXDEV) {
                return Ok(false);
            }
            Err(FsError::from_io(FsAction::Rename, src, Some(dest), err))
        }

        fn try_copy_file(&self, _src: &Path, _dest: &Path) -> Result<Option<u64>, FsError> {
            // Always fall back to `open_read` (O_NOFOLLOW + fstat) -> `create_write` (O_CREAT|O_EXCL|O_NOFOLLOW)
            // -> `set_permissions` (O_NOFOLLOW + fchmod) so symlinks and overwrites can never be exploited.
            Ok(None)
        }

        fn set_permissions(&self, path: &Path, mode: u32) -> Result<(), FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::SetPermissions)?;
            let fd = unsafe {
                libc::openat(
                    parent_fd.as_raw_fd(),
                    leaf.as_ptr(),
                    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                return Err(map_open_err(
                    FsAction::SetPermissions,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            let owned = unsafe { OwnedFd::from_raw_fd(fd) };
            let st = fstat_fd(owned.as_raw_fd())
                .map_err(|e| FsError::from_io(FsAction::SetPermissions, path, None, e))?;
            if (st.st_mode & libc::S_IFMT) == libc::S_IFLNK {
                return Err(FsError::Other(format!(
                    "Refusing elevated chmod on symlink '{}'",
                    path.display()
                )));
            }
            let rc = unsafe { libc::fchmod(owned.as_raw_fd(), (mode & 0o7777) as libc::mode_t) };
            if rc != 0 {
                return Err(FsError::from_io(
                    FsAction::SetPermissions,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            Ok(())
        }

        fn set_readonly(&self, path: &Path, readonly: bool) -> Result<(), FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::SetPermissions)?;
            let fd = unsafe {
                libc::openat(
                    parent_fd.as_raw_fd(),
                    leaf.as_ptr(),
                    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                return Err(map_open_err(
                    FsAction::SetPermissions,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            let owned = unsafe { OwnedFd::from_raw_fd(fd) };
            let st = fstat_fd(owned.as_raw_fd())
                .map_err(|e| FsError::from_io(FsAction::SetPermissions, path, None, e))?;
            let current = mode_to_u32(st.st_mode) & 0o7777;
            let next = if readonly {
                current & !0o222
            } else {
                current | 0o200
            };
            let rc = unsafe { libc::fchmod(owned.as_raw_fd(), next as libc::mode_t) };
            if rc != 0 {
                return Err(FsError::from_io(
                    FsAction::SetPermissions,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            Ok(())
        }

        fn get_mode(&self, path: &Path) -> Option<u32> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::Stat).ok()?;
            let st = fstatat_nofollow(parent_fd.as_raw_fd(), &leaf).ok()?;
            Some(mode_to_u32(st.st_mode) & 0o7777)
        }

        fn stat_owner(&self, path: &Path) -> Option<(String, String)> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::Stat).ok()?;
            let st = fstatat_nofollow(parent_fd.as_raw_fd(), &leaf).ok()?;
            // Resolve UID/GID safely via LocalFs or numeric fallback.
            Some((st.st_uid.to_string(), st.st_gid.to_string()))
        }

        fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
            let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::Stat)?;
            let st = fstatat_nofollow(parent_fd.as_raw_fd(), &leaf)
                .map_err(|e| FsError::from_io(FsAction::Stat, path, None, e))?;
            let raw_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            Ok(stat_to_entry(path.to_path_buf(), &raw_name, &st, SystemTime::now()))
        }

        fn local_path(&self, path: &Path) -> Option<PathBuf> {
            Some(path.to_path_buf())
        }
    }
}

/// Parse and validate a canonical local Windows drive path (`C:\...`).
///
/// Rejects relative paths, UNC paths (`\\server\share`), device paths (`\\.\...`, `\\?\...`),
/// forward slashes, interior NULs, and `.`/`..` components.
/// Returns `(drive_root, normal_components)` where `drive_root` is e.g. `C:\`.
#[cfg(any(windows, test))]
pub(crate) fn parse_local_drive_path(
    path: &std::path::Path,
    action: sought_fs::FsAction,
) -> Result<(String, Vec<String>), sought_fs::FsError> {
    let raw = path.to_str().ok_or_else(|| {
        sought_fs::FsError::Other(format!(
            "Elevated {} path must be valid Unicode: '{}'",
            action.label(),
            path.display()
        ))
    })?;
    if raw.starts_with(r"\\") {
        return Err(sought_fs::FsError::Other(format!(
            "Refusing elevated {} on UNC or device path: '{}'",
            action.label(),
            path.display()
        )));
    }
    let bytes = raw.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Err(sought_fs::FsError::Other(format!(
            "Elevated {} requires an absolute local drive path: '{}'",
            action.label(),
            path.display()
        )));
    }
    let drive_root = raw[..3].to_string();
    let rest = &raw[3..];
    let mut parts = Vec::new();
    for seg in rest.split('\\') {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." || seg.contains('/') || seg.contains('\0') {
            return Err(sought_fs::FsError::Other(format!(
                "Refusing non-canonical path component in '{}'",
                path.display()
            )));
        }
        parts.push(seg.to_string());
    }
    Ok((drive_root, parts))
}

#[cfg(windows)]
mod windows_impl {
    use super::parse_local_drive_path;
    use sought_fs::{
        format_relative_date, format_size, sort_entries, split_name_ext, EntryKind, FileEntry,
        FileSystem, FsAction, FsError, ReadSeek,
    };
    use std::ffi::{c_void, OsStr};
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_PARAMETER, ERROR_NOT_SAME_DEVICE, ERROR_NO_MORE_FILES,
        GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx,
        FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx, SetFileInformationByHandle,
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE,
        FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
        FILE_WRITE_ATTRIBUTES, OPEN_EXISTING, SYNCHRONIZE,
    };

    const OBJ_CASE_INSENSITIVE: u32 = 0x0000_0040;
    const FILE_OPEN: u32 = 0x0000_0001;
    const FILE_CREATE: u32 = 0x0000_0002;
    const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
    const FILE_NON_DIRECTORY_FILE: u32 = 0x0000_0040;
    const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x0000_0020;
    const FILE_RENAME_INFORMATION: u32 = 10;

    const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    const WINDOWS_TO_UNIX_EPOCH_100NS: i64 = 116_444_736_000_000_000;

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *mut u16,
    }

    #[repr(C)]
    struct ObjectAttributes {
        length: u32,
        root_directory: HANDLE,
        object_name: *const UnicodeString,
        attributes: u32,
        security_descriptor: *const c_void,
        security_quality_of_service: *const c_void,
    }

    #[repr(C)]
    union IoStatusBlockStatus {
        status: i32,
        pointer: *mut c_void,
    }

    #[repr(C)]
    struct IoStatusBlock {
        status: IoStatusBlockStatus,
        information: usize,
    }

    #[repr(C)]
    struct DispositionInfo {
        delete_file: u8,
    }

    #[repr(C)]
    struct DispositionInfoEx {
        flags: u32,
    }

    #[repr(C)]
    struct RenameInfoLayout {
        replace_if_exists: u8,
        root_directory: HANDLE,
        file_name_length: u32,
        file_name: [u16; 1],
    }

    #[repr(C)]
    struct FileIdBothDirInfo {
        next_entry_offset: u32,
        file_index: u32,
        creation_time: i64,
        last_access_time: i64,
        last_write_time: i64,
        change_time: i64,
        end_of_file: i64,
        allocation_size: i64,
        file_attributes: u32,
        file_name_length: u32,
        ea_size: u32,
        short_name_length: u8,
        short_name: [u16; 12],
        file_id: i64,
        file_name: [u16; 1],
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtCreateFile(
            file_handle: *mut HANDLE,
            desired_access: u32,
            object_attributes: *const ObjectAttributes,
            io_status_block: *mut IoStatusBlock,
            allocation_size: *const i64,
            file_attributes: u32,
            share_access: u32,
            create_disposition: u32,
            create_options: u32,
            ea_buffer: *const c_void,
            ea_length: u32,
        ) -> i32;

        fn NtSetInformationFile(
            file_handle: HANDLE,
            io_status_block: *mut IoStatusBlock,
            file_information: *const c_void,
            length: u32,
            file_information_class: u32,
        ) -> i32;

        fn RtlNtStatusToDosError(status: i32) -> u32;
    }

    /// RAII wrapper around a Win32/NT `HANDLE`.
    struct OwnedHandle(HANDLE);

    impl OwnedHandle {
        fn new(raw: HANDLE) -> Self {
            Self(raw)
        }

        fn as_raw(&self) -> HANDLE {
            self.0
        }

        fn into_file(self) -> File {
            let raw = self.0;
            std::mem::forget(self);
            // SAFETY: `raw` is a valid, exclusively owned synchronous file handle.
            unsafe { File::from_raw_handle(raw) }
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide_nul(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn ntstatus_to_io_error(status: i32) -> io::Error {
        let win32 = unsafe { RtlNtStatusToDosError(status) };
        io::Error::from_raw_os_error(win32 as i32)
    }

    fn open_root_handle(drive_root: &str, action: FsAction) -> Result<OwnedHandle, FsError> {
        let wide = to_wide_nul(OsStr::new(drive_root));
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Err(FsError::from_io(
                action,
                Path::new(drive_root),
                None,
                io::Error::last_os_error(),
            ));
        }
        let owned = OwnedHandle::new(h);
        check_handle_not_reparse(&owned, Path::new(drive_root), action)?;
        Ok(owned)
    }

    /// Open or create a single path component strictly relative to the pinned `root` directory handle.
    fn nt_create_relative(
        root: &OwnedHandle,
        name_utf16: &[u16],
        desired_access: u32,
        share_access: u32,
        create_disposition: u32,
        create_options: u32,
    ) -> io::Result<OwnedHandle> {
        let byte_len = name_utf16
            .len()
            .checked_mul(2)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Component name too long"))?;
        let mut unicode = UnicodeString {
            length: byte_len,
            maximum_length: byte_len,
            buffer: name_utf16.as_ptr() as *mut u16,
        };
        let obj_attr = ObjectAttributes {
            length: std::mem::size_of::<ObjectAttributes>() as u32,
            root_directory: root.as_raw(),
            object_name: &mut unicode,
            attributes: OBJ_CASE_INSENSITIVE,
            security_descriptor: std::ptr::null(),
            security_quality_of_service: std::ptr::null(),
        };
        let mut io_status = IoStatusBlock {
            status: IoStatusBlockStatus { status: 0 },
            information: 0,
        };
        let mut out_handle: HANDLE = std::ptr::null_mut();
        let status = unsafe {
            NtCreateFile(
                &mut out_handle,
                desired_access,
                &obj_attr,
                &mut io_status,
                std::ptr::null(),
                0,
                share_access,
                create_disposition,
                create_options,
                std::ptr::null(),
                0,
            )
        };
        if status < 0 {
            return Err(ntstatus_to_io_error(status));
        }
        Ok(OwnedHandle::new(out_handle))
    }

    fn query_handle_info(h: &OwnedHandle) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(h.as_raw(), &mut info) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    }

    fn check_handle_not_reparse(
        h: &OwnedHandle,
        path: &Path,
        action: FsAction,
    ) -> Result<BY_HANDLE_FILE_INFORMATION, FsError> {
        let info = query_handle_info(h).map_err(|e| FsError::from_io(action, path, None, e))?;
        if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err(FsError::Other(format!(
                "Refusing elevated {} through symlink or NTFS junction: '{}'",
                action.label(),
                path.display()
            )));
        }
        Ok(info)
    }

    /// Pin every ancestor directory from the drive root down to `path.parent()` using
    /// `NtCreateFile(RootDirectory, ..., FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT)`.
    /// Returns the live pinned `parent_handle` and leaf component name (UTF-16, no NUL).
    fn open_parent_and_leaf(path: &Path, action: FsAction) -> Result<(OwnedHandle, Vec<u16>), FsError> {
        let (drive_root, parts) = parse_local_drive_path(path, action)?;
        let Some((leaf, parents)) = parts.split_last() else {
            return Err(FsError::Other(format!(
                "Cannot perform {} on drive root '{}'",
                action.label(),
                drive_root
            )));
        };

        let mut cur = open_root_handle(&drive_root, action)?;
        let mut accum = PathBuf::from(&drive_root);
        for seg in parents {
            accum.push(seg);
            let seg_w = to_wide(seg);
            let next = nt_create_relative(
                &cur,
                &seg_w,
                FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(action, &accum, None, e))?;
            check_handle_not_reparse(&next, &accum, action)?;
            cur = next;
        }
        Ok((cur, to_wide(leaf)))
    }

    /// Pin every directory component including the leaf directory itself.
    fn open_dir_handle(path: &Path, action: FsAction) -> Result<OwnedHandle, FsError> {
        let (drive_root, parts) = parse_local_drive_path(path, action)?;
        let mut cur = open_root_handle(&drive_root, action)?;
        let mut accum = PathBuf::from(&drive_root);
        for seg in parts {
            accum.push(&seg);
            let seg_w = to_wide(&seg);
            let next = nt_create_relative(
                &cur,
                &seg_w,
                FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(action, &accum, None, e))?;
            check_handle_not_reparse(&next, &accum, action)?;
            cur = next;
        }
        Ok(cur)
    }

    fn delete_by_handle(h: &OwnedHandle, path: &Path, action: FsAction) -> Result<(), FsError> {
        let disp_ex = DispositionInfoEx {
            flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
        };
        let ok = unsafe {
            SetFileInformationByHandle(
                h.as_raw(),
                FileDispositionInfoEx,
                (&disp_ex as *const DispositionInfoEx).cast(),
                std::mem::size_of::<DispositionInfoEx>() as u32,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            // Fallback for filesystems that do not support POSIX delete semantics (e.g. FAT32).
            let disp = DispositionInfo { delete_file: 1 };
            let ok2 = unsafe {
                SetFileInformationByHandle(
                    h.as_raw(),
                    FileDispositionInfo,
                    (&disp as *const DispositionInfo).cast(),
                    std::mem::size_of::<DispositionInfo>() as u32,
                )
            };
            if ok2 != 0 {
                return Ok(());
            }
            return Err(FsError::from_io(action, path, None, io::Error::last_os_error()));
        }
        Err(FsError::from_io(action, path, None, err))
    }

    struct DirItem {
        name_utf16: Vec<u16>,
        name: String,
        attrs: u32,
        size_bytes: u64,
        last_write_time: i64,
    }

    /// Enumerate directory entries strictly from the open `dir_handle` via `GetFileInformationByHandleEx`.
    fn list_dir_by_handle(dir_handle: &OwnedHandle, path: &Path, action: FsAction) -> Result<Vec<DirItem>, FsError> {
        let mut buf = vec![0u64; 8 * 1024]; // 64 KiB, 8-byte aligned
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let class = if first {
                first = false;
                FileIdBothDirectoryRestartInfo
            } else {
                FileIdBothDirectoryInfo
            };
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    dir_handle.as_raw(),
                    class,
                    buf.as_mut_ptr().cast(),
                    (buf.len() * std::mem::size_of::<u64>()) as u32,
                )
            };
            if ok == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                    break;
                }
                return Err(FsError::from_io(action, path, None, err));
            }
            let base = buf.as_ptr().cast::<u8>();
            let mut offset = 0usize;
            loop {
                let info = unsafe { &*base.add(offset).cast::<FileIdBothDirInfo>() };
                let name_units = (info.file_name_length as usize) / 2;
                let name_ptr = unsafe {
                    base.add(offset + std::mem::offset_of!(FileIdBothDirInfo, file_name))
                        .cast::<u16>()
                };
                let slice = unsafe { std::slice::from_raw_parts(name_ptr, name_units) };
                let name = String::from_utf16_lossy(slice);
                if name != "." && name != ".." {
                    items.push(DirItem {
                        name_utf16: slice.to_vec(),
                        name,
                        attrs: info.file_attributes,
                        size_bytes: info.end_of_file.max(0) as u64,
                        last_write_time: info.last_write_time,
                    });
                }
                if info.next_entry_offset == 0 {
                    break;
                }
                offset += info.next_entry_offset as usize;
            }
        }
        Ok(items)
    }

    fn filetime_to_system_time(ticks: i64) -> Option<SystemTime> {
        if ticks <= 0 {
            return None;
        }
        let delta = ticks - WINDOWS_TO_UNIX_EPOCH_100NS;
        if delta >= 0 {
            let secs = (delta / 10_000_000) as u64;
            let nanos = ((delta % 10_000_000) * 100) as u32;
            UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
        } else {
            let abs = (-delta) as u64;
            let secs = abs / 10_000_000;
            let nanos = ((abs % 10_000_000) * 100) as u32;
            UNIX_EPOCH.checked_sub(Duration::new(secs, nanos))
        }
    }

    fn win_attr_string(attrs: u32) -> String {
        let mut s = String::with_capacity(4);
        s.push(if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 { 'd' } else { '-' });
        s.push(if (attrs & FILE_ATTRIBUTE_READONLY) != 0 { 'r' } else { 'w' });
        s.push(if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 { 'l' } else { '-' });
        s
    }

    fn item_to_entry(
        entry_path: PathBuf,
        raw_name: &str,
        attrs: u32,
        size: u64,
        last_write_time: i64,
        now: SystemTime,
    ) -> FileEntry {
        let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
        let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
        let kind = match (is_reparse, is_dir) {
            (true, true) => EntryKind::SymlinkDir,
            (true, false) => EntryKind::SymlinkFile,
            (false, true) => EntryKind::Dir,
            (false, false) => EntryKind::File,
        };
        let (name, ext) = split_name_ext(raw_name, kind.is_dir_like());
        let (size_bytes, size_text) = if kind.is_dir_like() {
            (None, "<DIR>".to_string())
        } else {
            (Some(size), format_size(size))
        };
        let modified = filetime_to_system_time(last_write_time);
        let date_text = modified
            .map(|m| format_relative_date(m, now))
            .unwrap_or_default();
        let readonly = (attrs & FILE_ATTRIBUTE_READONLY) != 0;
        FileEntry {
            name,
            ext,
            path: entry_path,
            kind,
            size_bytes,
            size_text,
            date_text,
            attr_text: win_attr_string(attrs),
            modified,
            mime_type: None,
            mode: None,
            readonly,
            accessible: true,
        }
    }

    fn by_handle_filetime_to_i64(ft: &windows_sys::Win32::Foundation::FILETIME) -> i64 {
        ((ft.dwHighDateTime as i64) << 32) | (ft.dwLowDateTime as u32 as i64)
    }

    fn by_handle_size_to_u64(info: &BY_HANDLE_FILE_INFORMATION) -> u64 {
        ((info.nFileSizeHigh as u64) << 32) | (info.nFileSizeLow as u64)
    }

    /// Recursively remove directory contents using only handle-relative `NtCreateFile` and
    /// `GetFileInformationByHandleEx`. Reparse points (symlinks/junctions) are deleted directly
    /// by handle and NEVER traversed.
    fn remove_dir_contents_by_handle(dir_handle: &OwnedHandle, path_for_err: &Path) -> Result<(), FsError> {
        let items = list_dir_by_handle(dir_handle, path_for_err, FsAction::RemoveDir)?;
        for item in items {
            let child_path = path_for_err.join(&item.name);
            let child_is_reparse = (item.attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            let child_is_dir = (item.attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;

            let open_opts = if child_is_dir {
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT
            } else {
                FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT
            };
            let access = if child_is_dir && !child_is_reparse {
                FILE_LIST_DIRECTORY | DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
            } else {
                DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
            };
            let child_handle = nt_create_relative(
                dir_handle,
                &item.name_utf16,
                access,
                SHARE_ALL,
                FILE_OPEN,
                open_opts,
            )
            .map_err(|e| FsError::from_io(FsAction::RemoveDir, &child_path, None, e))?;

            let info = query_handle_info(&child_handle)
                .map_err(|e| FsError::from_io(FsAction::RemoveDir, &child_path, None, e))?;
            let actual_reparse = (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            let actual_dir = (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;

            if actual_dir && !actual_reparse {
                remove_dir_contents_by_handle(&child_handle, &child_path)?;
                delete_by_handle(&child_handle, &child_path, FsAction::RemoveDir)?;
            } else {
                let action = if actual_dir {
                    FsAction::RemoveDir
                } else {
                    FsAction::RemoveFile
                };
                delete_by_handle(&child_handle, &child_path, action)?;
            }
        }
        Ok(())
    }

    impl FileSystem for super::SafeElevatedFs {
        fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            let mut entries = self.read_directory_unsorted(path)?;
            sort_entries(&mut entries);
            Ok(entries)
        }

        fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            let dir_handle = open_dir_handle(path, FsAction::ReadDir)?;
            let items = list_dir_by_handle(&dir_handle, path, FsAction::ReadDir)?;
            let now = SystemTime::now();
            let mut entries = Vec::with_capacity(items.len() + 1);
            if let Some(parent) = path.parent() {
                entries.push(FileEntry::parent(parent.to_path_buf()));
            }
            for item in items {
                let entry_path = path.join(&item.name);
                entries.push(item_to_entry(
                    entry_path,
                    &item.name,
                    item.attrs,
                    item.size_bytes,
                    item.last_write_time,
                    now,
                ));
            }
            Ok(entries)
        }

        fn exists(&self, path: &Path) -> bool {
            let Ok((drive_root, parts)) = parse_local_drive_path(path, FsAction::Stat) else {
                return false;
            };
            if parts.is_empty() {
                return open_root_handle(&drive_root, FsAction::Stat).is_ok();
            }
            let Ok((parent, leaf_w)) = open_parent_and_leaf(path, FsAction::Stat) else {
                return false;
            };
            nt_create_relative(
                &parent,
                &leaf_w,
                FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .is_ok()
        }

        fn is_dir(&self, path: &Path) -> bool {
            let Ok((drive_root, parts)) = parse_local_drive_path(path, FsAction::Stat) else {
                return false;
            };
            if parts.is_empty() {
                return open_root_handle(&drive_root, FsAction::Stat).is_ok();
            }
            let Ok((parent, leaf_w)) = open_parent_and_leaf(path, FsAction::Stat) else {
                return false;
            };
            let Ok(h) = nt_create_relative(
                &parent,
                &leaf_w,
                FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            ) else {
                return false;
            };
            query_handle_info(&h)
                .map(|info| {
                    let a = info.dwFileAttributes;
                    (a & FILE_ATTRIBUTE_DIRECTORY) != 0 && (a & FILE_ATTRIBUTE_REPARSE_POINT) == 0
                })
                .unwrap_or(false)
        }

        fn file_size(&self, path: &Path) -> Result<u64, FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::Stat)?;
            let h = nt_create_relative(
                &parent,
                &leaf_w,
                FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::Stat, path, None, e))?;
            let info = check_handle_not_reparse(&h, path, FsAction::Stat)?;
            Ok(by_handle_size_to_u64(&info))
        }

        fn create_dir(&self, path: &Path) -> Result<(), FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::CreateDir)?;
            let _created = nt_create_relative(
                &parent,
                &leaf_w,
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_CREATE,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::CreateDir, path, None, e))?;
            Ok(())
        }

        fn create_file(&self, path: &Path) -> Result<(), FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::CreateFile)?;
            let _created = nt_create_relative(
                &parent,
                &leaf_w,
                GENERIC_WRITE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_CREATE,
                FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::CreateFile, path, None, e))?;
            Ok(())
        }

        fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::OpenRead)?;
            let h = nt_create_relative(
                &parent,
                &leaf_w,
                GENERIC_READ | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::OpenRead, path, None, e))?;
            let info = check_handle_not_reparse(&h, path, FsAction::OpenRead)?;
            if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                return Err(FsError::Other(format!(
                    "Refusing elevated read on directory '{}'",
                    path.display()
                )));
            }
            Ok(Box::new(h.into_file()))
        }

        fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::OpenRead)?;
            let h = nt_create_relative(
                &parent,
                &leaf_w,
                GENERIC_READ | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::OpenRead, path, None, e))?;
            let info = check_handle_not_reparse(&h, path, FsAction::OpenRead)?;
            if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                return Ok(None);
            }
            Ok(Some(Box::new(h.into_file())))
        }

        fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::CreateWrite)?;
            let h = nt_create_relative(
                &parent,
                &leaf_w,
                GENERIC_WRITE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_CREATE,
                FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::CreateWrite, path, None, e))?;
            check_handle_not_reparse(&h, path, FsAction::CreateWrite)?;
            Ok(Box::new(h.into_file()))
        }

        fn remove_file(&self, path: &Path) -> Result<(), FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::RemoveFile)?;
            let h = nt_create_relative(
                &parent,
                &leaf_w,
                DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::RemoveFile, path, None, e))?;
            delete_by_handle(&h, path, FsAction::RemoveFile)
        }

        fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::RemoveDir)?;
            let dir_handle = nt_create_relative(
                &parent,
                &leaf_w,
                FILE_LIST_DIRECTORY | DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::RemoveDir, path, None, e))?;
            check_handle_not_reparse(&dir_handle, path, FsAction::RemoveDir)?;
            remove_dir_contents_by_handle(&dir_handle, path)?;
            delete_by_handle(&dir_handle, path, FsAction::RemoveDir)
        }

        fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
            let (src_parent, src_leaf_w) = open_parent_and_leaf(src, FsAction::Rename)?;
            let (dst_parent, dst_leaf_w) = open_parent_and_leaf(dest, FsAction::Rename)?;
            let src_handle = nt_create_relative(
                &src_parent,
                &src_leaf_w,
                DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::Rename, src, Some(dest), e))?;

            let name_bytes = dst_leaf_w
                .len()
                .checked_mul(2)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| FsError::Other("Destination filename too long".into()))?;
            let header_size = std::mem::offset_of!(RenameInfoLayout, file_name);
            let total_bytes = header_size + name_bytes as usize;
            let words = total_bytes.div_ceil(std::mem::size_of::<u64>());
            let mut buf = vec![0u64; words];
            let raw_ptr = buf.as_mut_ptr().cast::<u8>();
            unsafe {
                let header = raw_ptr.cast::<RenameInfoLayout>();
                (*header).replace_if_exists = 0;
                (*header).root_directory = dst_parent.as_raw();
                (*header).file_name_length = name_bytes;
                std::ptr::copy_nonoverlapping(
                    dst_leaf_w.as_ptr(),
                    raw_ptr.add(header_size).cast::<u16>(),
                    dst_leaf_w.len(),
                );
            }
            // Use `NtSetInformationFile(FileRenameInformation)` because Win32
            // `SetFileInformationByHandle(FileRenameInfo)` rejects non-null `RootDirectory`.
            let mut io_status = IoStatusBlock {
                status: IoStatusBlockStatus { status: 0 },
                information: 0,
            };
            let status = unsafe {
                NtSetInformationFile(
                    src_handle.as_raw(),
                    &mut io_status,
                    buf.as_ptr().cast(),
                    total_bytes as u32,
                    FILE_RENAME_INFORMATION,
                )
            };
            if status >= 0 {
                return Ok(true);
            }
            let err = ntstatus_to_io_error(status);
            if err.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE as i32) {
                return Ok(false);
            }
            Err(FsError::from_io(FsAction::Rename, src, Some(dest), err))
        }

        fn try_copy_file(&self, _src: &Path, _dest: &Path) -> Result<Option<u64>, FsError> {
            // Always fall back to handle-pinned `open_read` -> `create_write` -> `set_readonly`.
            Ok(None)
        }

        fn set_readonly(&self, path: &Path, readonly: bool) -> Result<(), FsError> {
            let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::SetPermissions)?;
            let h = nt_create_relative(
                &parent,
                &leaf_w,
                FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE,
                SHARE_ALL,
                FILE_OPEN,
                FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::SetPermissions, path, None, e))?;
            let info = check_handle_not_reparse(&h, path, FsAction::SetPermissions)?;
            let new_attrs = if readonly {
                info.dwFileAttributes | FILE_ATTRIBUTE_READONLY
            } else {
                info.dwFileAttributes & !FILE_ATTRIBUTE_READONLY
            };
            let mut basic: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
            basic.FileAttributes = new_attrs;
            let ok = unsafe {
                SetFileInformationByHandle(
                    h.as_raw(),
                    FileBasicInfo,
                    (&basic as *const FILE_BASIC_INFO).cast(),
                    std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                )
            };
            if ok == 0 {
                return Err(FsError::from_io(
                    FsAction::SetPermissions,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            Ok(())
        }

        fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
            let (drive_root, parts) = parse_local_drive_path(path, FsAction::Stat)?;
            let h = if parts.is_empty() {
                open_root_handle(&drive_root, FsAction::Stat)?
            } else {
                let (parent, leaf_w) = open_parent_and_leaf(path, FsAction::Stat)?;
                nt_create_relative(
                    &parent,
                    &leaf_w,
                    FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                    SHARE_ALL,
                    FILE_OPEN,
                    FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
                )
                .map_err(|e| FsError::from_io(FsAction::Stat, path, None, e))?
            };
            let info = query_handle_info(&h)
                .map_err(|e| FsError::from_io(FsAction::Stat, path, None, e))?;
            let raw_name = parts.last().map(String::as_str).unwrap_or(&drive_root);
            Ok(item_to_entry(
                path.to_path_buf(),
                raw_name,
                info.dwFileAttributes,
                by_handle_size_to_u64(&info),
                by_handle_filetime_to_i64(&info.ftLastWriteTime),
                SystemTime::now(),
            ))
        }

        fn local_path(&self, path: &Path) -> Option<PathBuf> {
            Some(path.to_path_buf())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_local_drive_path;
    use sought_fs::FsAction;
    use std::path::Path;

    #[test]
    fn parse_local_drive_path_accepts_canonical_paths() {
        assert_eq!(
            parse_local_drive_path(Path::new(r"C:\"), FsAction::Stat).unwrap(),
            (r"C:\".to_string(), Vec::<String>::new())
        );
        assert_eq!(
            parse_local_drive_path(Path::new(r"D:\dir\sub\file.txt"), FsAction::CreateWrite)
                .unwrap(),
            (
                r"D:\".to_string(),
                vec!["dir".to_string(), "sub".to_string(), "file.txt".to_string()]
            )
        );
        assert_eq!(
            parse_local_drive_path(Path::new(r"C:\folder\"), FsAction::ReadDir).unwrap(),
            (r"C:\".to_string(), vec!["folder".to_string()])
        );
    }

    #[test]
    fn parse_local_drive_path_rejects_unsafe_paths() {
        assert!(parse_local_drive_path(Path::new(r"relative\path"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new(r"C:relative"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new(r"\\server\share\file"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new(r"\\.\C:\file"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new(r"\\?\C:\file"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new(r"C:\a\..\b"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new(r"C:\a\.\b"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new(r"C:\a/b"), FsAction::Stat).is_err());
        assert!(parse_local_drive_path(Path::new("C:\\a\0b"), FsAction::Stat).is_err());
    }
}
