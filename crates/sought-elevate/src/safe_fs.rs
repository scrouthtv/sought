//! Race-resistant, symlink- and junction-safe [`FileSystem`] backend used exclusively
//! inside the elevated helper process.
//!
//! # Protections
//! - **Unix**: Component-by-component directory traversal via `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`
//!   so no intermediate symlink can redirect an elevated operation. Every leaf operation runs
//!   relative to the pinned parent `dirfd` (`openat` with `O_NOFOLLOW`, `fstat` on the opened FD,
//!   `fchmod` on the opened FD, `mkdirat`, `unlinkat`, `renameat`, and recursive `remove_dir_all`
//!   using `fdopendir` + `fstatat(AT_SYMLINK_NOFOLLOW)` without ever recursing into symlinks).
//! - **Windows**: Rejects relative/UNC/device paths, walks every ancestor directory opening
//!   handles with `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT` and rejects any
//!   `FILE_ATTRIBUTE_REPARSE_POINT` (blocking both NTFS symlinks and directory junctions),
//!   opens leaf files with `FILE_FLAG_OPEN_REPARSE_POINT`, updates attributes by handle via
//!   `SetFileInformationByHandle`, and never recurses into junctions/symlinks on `remove_dir_all`.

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

#[cfg(windows)]
mod windows_impl {
    use sought_fs::{FileEntry, FileSystem, FsAction, FsError, LocalFs, ReadSeek};
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::{Component, Path, PathBuf};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FileBasicInfo, GetFileInformationByHandle, SetFileInformationByHandle,
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, OPEN_EXISTING,
    };

    fn to_wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn validate_local_absolute(path: &Path, action: FsAction) -> Result<(), FsError> {
        if !path.is_absolute() {
            return Err(FsError::Other(format!(
                "Elevated {} requires an absolute path: '{}'",
                action.label(),
                path.display()
            )));
        }
        let s = path.to_string_lossy();
        if s.starts_with(r"\\") {
            return Err(FsError::Other(format!(
                "Refusing elevated {} on UNC or device path: '{}'",
                action.label(),
                path.display()
            )));
        }
        for comp in path.components() {
            if matches!(comp, Component::ParentDir | Component::CurDir) {
                return Err(FsError::Other(format!(
                    "Refusing non-canonical path component in '{}'",
                    path.display()
                )));
            }
        }
        Ok(())
    }

    fn open_reparse_safe_handle(path: &Path, access: u32, is_dir: bool) -> io::Result<HANDLE> {
        let wide = to_wide(path.as_os_str());
        let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
        if is_dir {
            flags |= FILE_FLAG_BACKUP_SEMANTICS;
        }
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                flags,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(h)
    }

    fn check_handle_not_reparse(h: HANDLE, path: &Path, action: FsAction) -> Result<u32, FsError> {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(h, &mut info) };
        if ok == 0 {
            return Err(FsError::from_io(
                action,
                path,
                None,
                io::Error::last_os_error(),
            ));
        }
        if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Err(FsError::Other(format!(
                "Refusing elevated {} through symlink or NTFS junction: '{}'",
                action.label(),
                path.display()
            )));
        }
        Ok(info.dwFileAttributes)
    }

    /// Walk every ancestor directory of `path` (from drive root down to `path.parent()`),
    /// opening each with `FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS` and
    /// verifying none is an NTFS symlink or directory junction (`FILE_ATTRIBUTE_REPARSE_POINT`).
    fn verify_ancestors_no_reparse(path: &Path, action: FsAction) -> Result<(), FsError> {
        validate_local_absolute(path, action)?;
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        let mut accum = PathBuf::new();
        for comp in parent.components() {
            accum.push(comp.as_os_str());
            if matches!(comp, Component::Normal(_)) {
                let h = open_reparse_safe_handle(&accum, FILE_READ_ATTRIBUTES, true)
                    .map_err(|e| FsError::from_io(action, &accum, None, e))?;
                let res = check_handle_not_reparse(h, &accum, action);
                unsafe { CloseHandle(h) };
                res?;
            }
        }
        Ok(())
    }

    fn remove_dir_no_reparse(dir: &Path) -> Result<(), FsError> {
        let h = open_reparse_safe_handle(dir, FILE_READ_ATTRIBUTES, true)
            .map_err(|e| FsError::from_io(FsAction::RemoveDir, dir, None, e))?;
        let res = check_handle_not_reparse(h, dir, FsAction::RemoveDir);
        unsafe { CloseHandle(h) };
        res?;

        let read_dir = fs::read_dir(dir)
            .map_err(|e| FsError::from_io(FsAction::RemoveDir, dir, None, e))?;
        for entry in read_dir {
            let entry = entry.map_err(|e| FsError::from_io(FsAction::RemoveDir, dir, None, e))?;
            let child = entry.path();
            let meta = fs::symlink_metadata(&child)
                .map_err(|e| FsError::from_io(FsAction::RemoveDir, &child, None, e))?;
            let attrs = meta.file_attributes();
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
            if is_reparse {
                // Never recurse into symlinks or NTFS junctions; remove only the reparse entry itself.
                if is_dir {
                    fs::remove_dir(&child)
                        .map_err(|e| FsError::from_io(FsAction::RemoveDir, &child, None, e))?;
                } else {
                    fs::remove_file(&child)
                        .map_err(|e| FsError::from_io(FsAction::RemoveFile, &child, None, e))?;
                }
            } else if is_dir {
                remove_dir_no_reparse(&child)?;
            } else {
                fs::remove_file(&child)
                    .map_err(|e| FsError::from_io(FsAction::RemoveFile, &child, None, e))?;
            }
        }
        fs::remove_dir(dir).map_err(|e| FsError::from_io(FsAction::RemoveDir, dir, None, e))
    }

    impl FileSystem for super::SafeElevatedFs {
        fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            verify_ancestors_no_reparse(path, FsAction::ReadDir)?;
            if path.parent().is_some() {
                let h = open_reparse_safe_handle(path, FILE_READ_ATTRIBUTES, true)
                    .map_err(|e| FsError::from_io(FsAction::ReadDir, path, None, e))?;
                let res = check_handle_not_reparse(h, path, FsAction::ReadDir);
                unsafe { CloseHandle(h) };
                res?;
            }
            LocalFs.read_directory(path)
        }

        fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            verify_ancestors_no_reparse(path, FsAction::ReadDir)?;
            if path.parent().is_some() {
                let h = open_reparse_safe_handle(path, FILE_READ_ATTRIBUTES, true)
                    .map_err(|e| FsError::from_io(FsAction::ReadDir, path, None, e))?;
                let res = check_handle_not_reparse(h, path, FsAction::ReadDir);
                unsafe { CloseHandle(h) };
                res?;
            }
            LocalFs.read_directory_unsorted(path)
        }

        fn exists(&self, path: &Path) -> bool {
            verify_ancestors_no_reparse(path, FsAction::Stat).is_ok() && LocalFs.exists(path)
        }

        fn is_dir(&self, path: &Path) -> bool {
            if verify_ancestors_no_reparse(path, FsAction::Stat).is_err() {
                return false;
            }
            fs::symlink_metadata(path)
                .map(|m| {
                    let a = m.file_attributes();
                    (a & FILE_ATTRIBUTE_DIRECTORY) != 0 && (a & FILE_ATTRIBUTE_REPARSE_POINT) == 0
                })
                .unwrap_or(false)
        }

        fn file_size(&self, path: &Path) -> Result<u64, FsError> {
            verify_ancestors_no_reparse(path, FsAction::Stat)?;
            LocalFs.file_size(path)
        }

        fn create_dir(&self, path: &Path) -> Result<(), FsError> {
            verify_ancestors_no_reparse(path, FsAction::CreateDir)?;
            LocalFs.create_dir(path)
        }

        fn create_file(&self, path: &Path) -> Result<(), FsError> {
            verify_ancestors_no_reparse(path, FsAction::CreateFile)?;
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .map_err(|e| FsError::from_io(FsAction::CreateFile, path, None, e))?;
            check_handle_not_reparse(file.as_raw_handle() as HANDLE, path, FsAction::CreateFile)?;
            Ok(())
        }

        fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
            verify_ancestors_no_reparse(path, FsAction::OpenRead)?;
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .map_err(|e| FsError::from_io(FsAction::OpenRead, path, None, e))?;
            let attrs =
                check_handle_not_reparse(file.as_raw_handle() as HANDLE, path, FsAction::OpenRead)?;
            if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                return Err(FsError::Other(format!(
                    "Refusing elevated read on directory '{}'",
                    path.display()
                )));
            }
            Ok(Box::new(file))
        }

        fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
            verify_ancestors_no_reparse(path, FsAction::OpenRead)?;
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .map_err(|e| FsError::from_io(FsAction::OpenRead, path, None, e))?;
            let attrs =
                check_handle_not_reparse(file.as_raw_handle() as HANDLE, path, FsAction::OpenRead)?;
            if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                return Ok(None);
            }
            Ok(Some(Box::new(file)))
        }

        fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
            verify_ancestors_no_reparse(path, FsAction::CreateWrite)?;
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)
                .map_err(|e| FsError::from_io(FsAction::CreateWrite, path, None, e))?;
            check_handle_not_reparse(file.as_raw_handle() as HANDLE, path, FsAction::CreateWrite)?;
            Ok(Box::new(file))
        }

        fn remove_file(&self, path: &Path) -> Result<(), FsError> {
            verify_ancestors_no_reparse(path, FsAction::RemoveFile)?;
            LocalFs.remove_file(path)
        }

        fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
            verify_ancestors_no_reparse(path, FsAction::RemoveDir)?;
            remove_dir_no_reparse(path)
        }

        fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
            verify_ancestors_no_reparse(src, FsAction::Rename)?;
            verify_ancestors_no_reparse(dest, FsAction::Rename)?;
            LocalFs.try_rename(src, dest)
        }

        fn try_copy_file(&self, _src: &Path, _dest: &Path) -> Result<Option<u64>, FsError> {
            Ok(None)
        }

        fn set_readonly(&self, path: &Path, readonly: bool) -> Result<(), FsError> {
            verify_ancestors_no_reparse(path, FsAction::SetPermissions)?;
            let h = open_reparse_safe_handle(
                path,
                FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES,
                true,
            )
            .map_err(|e| FsError::from_io(FsAction::SetPermissions, path, None, e))?;
            let attrs = match check_handle_not_reparse(h, path, FsAction::SetPermissions) {
                Ok(a) => a,
                Err(e) => {
                    unsafe { CloseHandle(h) };
                    return Err(e);
                }
            };
            let new_attrs = if readonly {
                attrs | FILE_ATTRIBUTE_READONLY
            } else {
                attrs & !FILE_ATTRIBUTE_READONLY
            };
            let mut basic: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
            basic.FileAttributes = new_attrs;
            let ok = unsafe {
                SetFileInformationByHandle(
                    h,
                    FileBasicInfo,
                    (&basic as *const FILE_BASIC_INFO).cast(),
                    std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                )
            };
            unsafe { CloseHandle(h) };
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
            verify_ancestors_no_reparse(path, FsAction::Stat)?;
            LocalFs.stat_entry(path)
        }

        fn local_path(&self, path: &Path) -> Option<PathBuf> {
            Some(path.to_path_buf())
        }
    }
}
