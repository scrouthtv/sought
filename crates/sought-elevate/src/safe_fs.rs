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
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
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

    fn collect_normal_components(path: &Path, action: FsAction) -> Result<Vec<&OsStr>, FsError> {
        if !path.is_absolute() {
            return Err(FsError::Other(format!(
                "Elevated {} requires an absolute path: '{}'",
                action.label(),
                path.display()
            )));
        }
        let mut normals = Vec::new();
        for segment in path.as_os_str().as_bytes().split(|byte| *byte == b'/') {
            match segment {
                b"" => {}
                b"." | b".." => return Err(FsError::Other(format!(
                    "Refusing non-canonical path component in '{}'", path.display()
                ))),
                segment => normals.push(OsStr::from_bytes(segment)),
            }
        }
        Ok(normals)
    }

    fn walk_dirs_nofollow(segments: &[&OsStr], path: &Path, action: FsAction) -> Result<OwnedFd, FsError> {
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
        for seg in segments {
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
        Ok(cur)
    }

    /// Walk every directory component of an absolute path using `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`.
    fn open_dir_nofollow(path: &Path, action: FsAction) -> Result<OwnedFd, FsError> {
        let normals = collect_normal_components(path, action)?;
        walk_dirs_nofollow(&normals, path, action)
    }

    /// Pin the parent directory FD (with zero symlink traversal) and return `(parent_fd, leaf_name)`.
    fn open_parent_and_leaf(path: &Path, action: FsAction) -> Result<(OwnedFd, CString), FsError> {
        let normals = collect_normal_components(path, action)?;
        let Some((leaf, parents)) = normals.split_last() else {
            return Err(FsError::Other(format!(
                "Cannot perform {} on root directory '/'",
                action.label()
            )));
        };
        let cur = walk_dirs_nofollow(parents, path, action)?;
        let leaf_c = os_str_to_cstring(leaf, path)?;
        Ok((cur, leaf_c))
    }

    struct DirGuard(*mut libc::DIR);
    impl Drop for DirGuard {
        fn drop(&mut self) {
            unsafe {
                libc::closedir(self.0);
            }
        }
    }

    fn open_create_excl_nofollow(path: &Path, action: FsAction) -> Result<OwnedFd, FsError> {
        let (parent_fd, leaf) = open_parent_and_leaf(path, action)?;
        let fd = unsafe {
            libc::openat(
                parent_fd.as_raw_fd(),
                leaf.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(map_open_err(action, path, None, io::Error::last_os_error()));
        }
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn open_and_fchmod(
        path: &Path,
        compute_mode: impl FnOnce(&libc::stat) -> Result<u32, FsError>,
    ) -> Result<(), FsError> {
        let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::SetPermissions)?;
        let (owned, st) = open_checked_node(parent_fd.as_raw_fd(), &leaf, path, FsAction::SetPermissions, true)?;
        let target_mode = compute_mode(&st)?;
        let rc = unsafe { libc::fchmod(owned.as_raw_fd(), (target_mode & 0o7777) as libc::mode_t) };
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

    fn fstat_fd(fd: RawFd) -> io::Result<libc::stat> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::fstat(fd, &mut st) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(st)
    }

    fn read_dirent(dir: &DirGuard) -> io::Result<Option<&CStr>> {
        errno::set_errno(errno::Errno(0));
        let entry = unsafe { libc::readdir(dir.0) };
        if entry.is_null() {
            let code = errno::errno().0;
            return if code == 0 { Ok(None) } else { Err(io::Error::from_raw_os_error(code)) };
        }
        // The name remains valid until another read of this directory.
        Ok(Some(unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }))
    }

    fn stat_nofollow(path: &Path) -> Result<libc::stat, FsError> {
        if path == Path::new("/") {
            let root = walk_dirs_nofollow(&[], path, FsAction::Stat)?;
            return fstat_fd(root.as_raw_fd()).map_err(|error| FsError::from_io(FsAction::Stat, path, None, error));
        }
        let (parent, leaf) = open_parent_and_leaf(path, FsAction::Stat)?;
        fstatat_nofollow(parent.as_raw_fd(), &leaf)
            .map_err(|error| FsError::from_io(FsAction::Stat, path, None, error))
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

    fn open_checked_node(
        parent: RawFd, leaf: &CStr, path: &Path, action: FsAction, directory_allowed: bool,
    ) -> Result<(OwnedFd, libc::stat), FsError> {
        let validate = |stat: &libc::stat| {
            let kind = stat.st_mode & libc::S_IFMT;
            if kind == libc::S_IFREG || (directory_allowed && kind == libc::S_IFDIR) {
                Ok(())
            } else {
                Err(FsError::Other(format!("Unsupported node for elevated access: '{}'", path.display())))
            }
        };
        let open = |base, name: &CStr, flags| {
            let fd = unsafe { libc::openat(base, name.as_ptr(), flags) };
            if fd < 0 {
                Err(map_open_err(action, path, None, io::Error::last_os_error()))
            } else {
                Ok(unsafe { OwnedFd::from_raw_fd(fd) })
            }
        };
        let stat = |file: &OwnedFd| fstat_fd(file.as_raw_fd())
            .map_err(|error| FsError::from_io(action, path, None, error));
        let read_flags = libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOCTTY;
        #[cfg(target_os = "linux")]
        let (file, before) = {
            // O_PATH pins the node for type checking without invoking a device's open handler.
            let reference = open(parent, leaf, libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC)?;
            let info = stat(&reference)?;
            validate(&info)?;
            let fd_directory = open(libc::AT_FDCWD, c"/proc/self/fd", libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC)?;
            let mut filesystem = std::mem::MaybeUninit::<libc::statfs>::uninit();
            let rc = unsafe { libc::fstatfs(fd_directory.as_raw_fd(), filesystem.as_mut_ptr()) };
            if rc != 0 || unsafe { filesystem.assume_init() }.f_type != libc::PROC_SUPER_MAGIC {
                return Err(FsError::Other("A trusted procfs is required for elevated file opens".into()));
            }
            let fd_name = CString::new(reference.as_raw_fd().to_string()).unwrap();
            (open(fd_directory.as_raw_fd(), &fd_name, read_flags)?, info)
        };
        #[cfg(not(target_os = "linux"))]
        let (file, before) = {
            let info = fstatat_nofollow(parent, leaf).map_err(|error| FsError::from_io(action, path, None, error))?;
            validate(&info)?;
            (open(parent, leaf, read_flags | libc::O_NOFOLLOW)?, info)
        };
        let after = stat(&file)?;
        validate(&after)?;
        if after.st_dev != before.st_dev || after.st_ino != before.st_ino {
            return Err(FsError::Other(format!("Entry changed before elevated access: '{}'", path.display())));
        }
        Ok((file, after))
    }

    fn open_regular_read_nofollow(path: &Path) -> Result<File, FsError> {
        let (parent_fd, leaf) = open_parent_and_leaf(path, FsAction::OpenRead)?;
        let (owned, _) = open_checked_node(parent_fd.as_raw_fd(), &leaf, path, FsAction::OpenRead, false)?;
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
        let nanos = st.st_mtime_nsec.clamp(0, 999_999_999) as u32;
        #[allow(clippy::useless_conversion)]
        let modified = if st.st_mtime >= 0 {
            UNIX_EPOCH.checked_add(Duration::new(u64::from(st.st_mtime.unsigned_abs()), nanos))
        } else {
            UNIX_EPOCH
                .checked_sub(Duration::from_secs(u64::from(st.st_mtime.unsigned_abs())))
                .and_then(|base| base.checked_add(Duration::from_nanos(u64::from(nanos))))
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
            flags: sought_fs::EntryFlags {
                readonly,
                executable: kind == EntryKind::File && mode_raw & 0o111 != 0,
                hidden: raw_name.starts_with('.'),
                special: match ft {
                    libc::S_IFIFO => Some(sought_fs::SpecialKind::Fifo),
                    libc::S_IFSOCK => Some(sought_fs::SpecialKind::Socket),
                    libc::S_IFBLK => Some(sought_fs::SpecialKind::BlockDevice),
                    libc::S_IFCHR => Some(sought_fs::SpecialKind::CharacterDevice),
                    _ => None,
                },
            },
            mode: Some(mode_raw & 0o7777),
            readonly,
            accessible: true,
        }
    }

    /// Recursively remove directory contents relative to `dir_fd` using `fstatat(AT_SYMLINK_NOFOLLOW)`
    /// and `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`. Symlinks are unlinked directly and
    /// NEVER traversed.
    fn remove_dir_contents_nofollow(dir_fd: OwnedFd, path_for_err: &Path, depth: usize) -> Result<(), FsError> {
        if depth >= 128 {
            return Err(FsError::Other(format!("Elevated directory removal depth exceeded at '{}'", path_for_err.display())));
        }
        let dir_ptr = unsafe { libc::fdopendir(dir_fd.as_raw_fd()) };
        if dir_ptr.is_null() {
            return Err(FsError::from_io(
                FsAction::RemoveDir,
                path_for_err,
                None,
                io::Error::last_os_error(),
            ));
        }

        std::mem::forget(dir_fd); // fdopendir owns the descriptor only on success.
        let guard = DirGuard(dir_ptr);
        let raw_dir_fd = unsafe { libc::dirfd(guard.0) };

        let mut child_names: Vec<CString> = Vec::new();
        while let Some(name_c) = read_dirent(&guard)
            .map_err(|error| FsError::from_io(FsAction::RemoveDir, path_for_err, None, error))?
        {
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
                remove_dir_contents_nofollow(sub_owned, &sub_path, depth + 1)?;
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
        fn inspect_write_destination(&self, path: &Path, context: &sought_fs::RequestContext) -> Result<sought_fs::WriteDestination, sought_fs::LookupError> {
            use sought_fs::WriteDestination;
            context.check_cancelled()?;
            if super::trusted_destination(path).is_ok() {
                return sought_fs::LocalFs.inspect_write_destination(path, context);
            }
            // Native no-replace moves also work in directories that do not support staging.
            match self.stat_entry(path) {
                Ok(entry) => match entry.kind {
                    EntryKind::Dir => Ok(WriteDestination::Directory),
                    EntryKind::File if entry.flags.special.is_none() => Ok(WriteDestination::File(None)),
                    _ => Ok(WriteDestination::Other),
                },
                Err(FsError::NotFound { .. }) => Ok(WriteDestination::Absent),
                Err(error) => Err(error.into()),
            }
        }

        fn begin_staged_write(&self, path: &Path, context: &sought_fs::RequestContext) -> Result<Box<dyn sought_fs::StagedWrite>, sought_fs::LookupError> {
            context.check_cancelled()?;
            super::trusted_destination(path)?;
            let writer = sought_fs::LocalFs.begin_staged_write(path, context)?;
            Ok(Box::new(super::ProtectedStage { path: path.to_path_buf(), writer }))
        }

        fn move_source_stamp(&self, path: &Path) -> Result<Option<sought_fs::MoveSourceStamp>, FsError> {
            super::trusted_move_source(path).map_err(|error| FsError::Other(error.to_string()))?;
            sought_fs::LocalFs.move_source_stamp(path)
        }

        fn remove_copied_source(&self, path: &Path, expected: &sought_fs::MoveSourceStamp) -> Result<(), FsError> {
            super::trusted_move_source(path).map_err(|error| FsError::Other(error.to_string()))?;
            sought_fs::LocalFs.remove_copied_source(path, expected)
        }

        fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            let mut entries = self.read_directory_unsorted(path)?;
            sort_entries(&mut entries);
            Ok(entries)
        }

        fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
            let dir_fd = open_dir_nofollow(path, FsAction::ReadDir)?;
            let dir_ptr = unsafe { libc::fdopendir(dir_fd.as_raw_fd()) };
            if dir_ptr.is_null() {
                return Err(FsError::from_io(
                    FsAction::ReadDir,
                    path,
                    None,
                    io::Error::last_os_error(),
                ));
            }
            std::mem::forget(dir_fd);
            let guard = DirGuard(dir_ptr);
            let raw_dir_fd = unsafe { libc::dirfd(guard.0) };

            let now = SystemTime::now();
            let mut entries = Vec::new();
            if let Some(parent) = path.parent() {
                entries.push(FileEntry::parent(parent.to_path_buf()));
            }

            while let Some(name_c) = read_dirent(&guard)
                .map_err(|error| FsError::from_io(FsAction::ReadDir, path, None, error))?
            {
                let bytes = name_c.to_bytes();
                if bytes == b"." || bytes == b".." {
                    continue;
                }
                let os_name = OsString::from_vec(bytes.to_vec());
                let raw_name = os_name.to_string_lossy().into_owned();
                let entry_path = path.join(&os_name);
                match fstatat_nofollow(raw_dir_fd, name_c) {
                    Ok(st) => entries.push(stat_to_entry(entry_path, &raw_name, &st, now)),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(FsError::from_io(FsAction::ReadDir, &entry_path, None, error)),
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
            Ok(stat_nofollow(path)?.st_size.max(0) as u64)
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
            let _owned = open_create_excl_nofollow(path, FsAction::CreateFile)?;
            Ok(())
        }

        fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
            Ok(Box::new(open_regular_read_nofollow(path)?))
        }

        fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
            Ok(Some(Box::new(open_regular_read_nofollow(path)?)))
        }

        fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
            let owned = open_create_excl_nofollow(path, FsAction::CreateWrite)?;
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
            remove_dir_contents_nofollow(target_owned, path, 0)?;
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

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        fn try_rename_noreplace(&self, src: &Path, dest: &Path) -> Result<bool, sought_fs::LookupError> {
            let (src_parent, src_leaf) = open_parent_and_leaf(src, FsAction::Rename)?;
            let (dst_parent, dst_leaf) = open_parent_and_leaf(dest, FsAction::Rename)?;
            #[cfg(target_os = "linux")]
            let result = unsafe {
                libc::renameat2(src_parent.as_raw_fd(), src_leaf.as_ptr(), dst_parent.as_raw_fd(), dst_leaf.as_ptr(), libc::RENAME_NOREPLACE)
            };
            #[cfg(target_os = "macos")]
            let result = unsafe {
                libc::renameatx_np(src_parent.as_raw_fd(), src_leaf.as_ptr(), dst_parent.as_raw_fd(), dst_leaf.as_ptr(), libc::RENAME_EXCL)
            };
            if result == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EXDEV | libc::ENOSYS | libc::EOPNOTSUPP | libc::EINVAL) => Ok(false),
                #[cfg(target_os = "macos")]
                Some(libc::ENOTSUP) => Ok(false),
                #[cfg(target_os = "linux")]
                Some(libc::EIO | libc::ESTALE | libc::EREMOTEIO) => Err(sought_fs::LookupError::new(
                    sought_fs::LookupErrorKind::Offline,
                    error.to_string(),
                )),
                #[cfg(target_os = "macos")]
                Some(libc::EIO | libc::ESTALE) => Err(sought_fs::LookupError::new(
                    sought_fs::LookupErrorKind::Offline,
                    error.to_string(),
                )),
                _ => Err(FsError::from_io(FsAction::Rename, src, Some(dest), error).into()),
            }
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

        fn set_permissions(&self, path: &Path, mode: u32) -> Result<(), FsError> {
            open_and_fchmod(path, |_| Ok(mode))
        }

        fn set_readonly(&self, path: &Path, readonly: bool) -> Result<(), FsError> {
            open_and_fchmod(path, |st| {
                let current = mode_to_u32(st.st_mode) & 0o7777;
                Ok(if readonly {
                    current & !0o222
                } else {
                    current | 0o200
                })
            })
        }

        fn get_mode(&self, path: &Path) -> Option<u32> {
            let st = stat_nofollow(path).ok()?;
            Some(mode_to_u32(st.st_mode) & 0o7777)
        }

        fn stat_owner(&self, path: &Path) -> Option<(String, String)> {
            let st = stat_nofollow(path).ok()?;
            // Resolve UID/GID safely via LocalFs or numeric fallback.
            Some((st.st_uid.to_string(), st.st_gid.to_string()))
        }

        fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
            let st = stat_nofollow(path)?;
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

// Delegate to the ordinary staged-write and revision implementation only where
// an unprivileged process cannot replace path components or mutate the target.
fn trusted_destination(path: &std::path::Path) -> Result<(), sought_fs::LookupError> {
    trusted_path(path, true)
}

fn trusted_move_source(path: &std::path::Path) -> Result<(), sought_fs::LookupError> {
    trusted_path(path, false)
}

#[cfg(target_os = "macos")]
pub(crate) fn verify_macos_acl(path: &std::path::Path) -> Result<(), String> {
    use std::{ffi::{CString, c_char, c_int, c_void}, os::unix::ffi::OsStrExt};

    unsafe extern "C" {
        fn acl_get_link_np(path: *const c_char, acl_type: c_int) -> *mut c_void;
        fn acl_get_entry(acl: *mut c_void, selector: c_int, entry: *mut *mut c_void) -> c_int;
        fn acl_get_tag_type(entry: *mut c_void, tag: *mut c_int) -> c_int;
        fn acl_free(acl: *mut c_void) -> c_int;
    }
    const ACL_TYPE_EXTENDED: c_int = 0x100;
    const ACL_FIRST_ENTRY: c_int = 0;
    const ACL_NEXT_ENTRY: c_int = -1;
    const ACL_EXTENDED_DENY: c_int = 2;

    struct Acl(*mut c_void);
    impl Drop for Acl {
        fn drop(&mut self) {
            unsafe { acl_free(self.0) };
        }
    }

    let encoded = CString::new(path.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
    let acl = unsafe { acl_get_link_np(encoded.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        let error = std::io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ENOENT) { Ok(()) } else { Err(error.to_string()) };
    }
    let acl = Acl(acl);
    let mut selector = ACL_FIRST_ENTRY;
    loop {
        let mut entry = std::ptr::null_mut();
        if unsafe { acl_get_entry(acl.0, selector, &mut entry) } != 0 {
            let error = std::io::Error::last_os_error();
            return if error.raw_os_error() == Some(libc::EINVAL) { Ok(()) } else { Err(error.to_string()) };
        }
        let mut tag = 0;
        if unsafe { acl_get_tag_type(entry, &mut tag) } != 0 || tag != ACL_EXTENDED_DENY {
            return Err(format!("Extended ACL on '{}' is outside the protected staging policy", path.display()));
        }
        selector = ACL_NEXT_ENTRY;
    }
}

#[cfg(target_os = "macos")]
fn macos_data_volume() -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    let mut device = None;
    for component in ["/System", "/System/Volumes", "/System/Volumes/Data"] {
        let path = std::path::Path::new(component);
        let info = std::fs::symlink_metadata(path).ok()?;
        if !info.is_dir() || info.uid() != 0 || info.mode() & 0o022 != 0 {
            return None;
        }
        verify_macos_acl(path).ok()?;
        device = Some(info.dev());
    }
    device
}

fn trusted_path(path: &std::path::Path, may_be_missing: bool) -> Result<(), sought_fs::LookupError> {
    use sought_fs::{LookupError, LookupErrorKind};
    let verify = || -> Result<(), String> {
        let parent = path.parent().ok_or_else(|| "A parent directory is required".to_string())?;
        if path.file_name().is_none() {
            return Err("An entry name is required".into());
        }
        #[cfg(unix)]
        {
            use std::{os::unix::ffi::OsStrExt, os::unix::fs::MetadataExt};
            if !path.is_absolute() || path.as_os_str().as_bytes().split(|byte| *byte == b'/')
                .any(|component| matches!(component, b"." | b".."))
            {
                return Err("A canonical absolute path is required".into());
            }
            let parents: Vec<_> = parent.ancestors().collect();
            let mut device = None;
            #[cfg(target_os = "macos")]
            let data_device = macos_data_volume();
            #[cfg(not(target_os = "macos"))]
            let data_device = None;
            for component in parents.into_iter().rev() {
                let info = std::fs::symlink_metadata(component).map_err(|error| error.to_string())?;
                let sticky_parent = !may_be_missing && component == parent && info.mode() & 0o1000 != 0;
                if !info.is_dir() || info.uid() != 0 || (info.mode() & 0o022 != 0 && !sticky_parent)
                    || device.is_some_and(|previous| previous != info.dev() && data_device != Some(info.dev())) {
                    return Err(format!("Directory '{}' is not administrator-protected", component.display()));
                }
                #[cfg(target_os = "macos")]
                verify_macos_acl(component)?;
                device = Some(info.dev());
            }
            match std::fs::symlink_metadata(path) {
                Ok(info) if (info.is_file() || info.is_dir()) && info.uid() == 0 && info.mode() & 0o022 == 0 && device == Some(info.dev()) => {
                    #[cfg(target_os = "macos")]
                    verify_macos_acl(path)?;
                    Ok(())
                },
                Ok(_) => Err("The existing entry is not administrator-protected".into()),
                Err(error) if may_be_missing && error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        }
        #[cfg(windows)]
        {
            let (drive, _) = parse_local_drive_path(path, sought_fs::FsAction::Stat).map_err(|error| error.to_string())?;
            let physical_root = std::fs::canonicalize(&drive).map_err(|error| error.to_string())?;
            if !physical_root.as_os_str().to_string_lossy().eq_ignore_ascii_case(&format!(r"\\?\{drive}")) {
                return Err("Administrator-protected staging requires an unsubstituted local volume".into());
            }
            if may_be_missing {
                crate::transport::windows::verify_private_stage_parent(parent)?;
            } else {
                crate::transport::windows::verify_protected_directory(parent)?;
            }
            match std::fs::symlink_metadata(path) {
                Ok(_) => crate::transport::windows::verify_protected_entry(path),
                Err(error) if may_be_missing && error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (parent, may_be_missing);
            Err("Administrator-protected publication is unavailable".into())
        }
    };
    verify().map_err(|detail| LookupError::new(LookupErrorKind::Unsupported, detail))
}

struct ProtectedStage {
    path: std::path::PathBuf,
    writer: Box<dyn sought_fs::StagedWrite>,
}

impl std::io::Write for ProtectedStage {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.writer.write(data)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

impl sought_fs::StagedWrite for ProtectedStage {
    fn set_unix_mode(&mut self, mode: u32) -> Result<(), sought_fs::LookupError> {
        self.writer.set_unix_mode(mode & 0o755)
    }

    fn commit(
        self: Box<Self>,
        expected: &sought_fs::ExpectedDestination,
        context: &sought_fs::RequestContext,
    ) -> sought_fs::CommitOutcome {
        if let Err(error) = trusted_destination(&self.path) {
            let _ = self.writer.abort();
            return sought_fs::CommitOutcome::Failed(error);
        }
        self.writer.commit(expected, context)
    }

    fn abort(self: Box<Self>) -> Result<(), sought_fs::LookupError> {
        self.writer.abort()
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
        if seg == "." || seg == ".." || seg.contains('/') || seg.contains(':') || seg.contains('\0') {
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
    use crate::transport::windows::{to_wide_nul, OwnedHandle};
    use sought_fs::{
        format_relative_date, format_size, sort_entries, split_name_ext, EntryKind, FileEntry,
        FileSystem, FsAction, FsError, ReadSeek,
    };
    use std::ffi::{c_void, OsStr};
    use std::io::{self, Read, Write};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, ERROR_NOT_SAME_DEVICE, ERROR_NO_MORE_FILES, GENERIC_READ,
        GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx,
        FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx, SetFileInformationByHandle,
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE,
        FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_FLAG_BACKUP_SEMANTICS,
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

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn ntstatus_to_io_error(status: i32) -> io::Error {
        let win32 = unsafe { RtlNtStatusToDosError(status) };
        io::Error::from_raw_os_error(win32 as i32)
    }

    fn open_root_handle(drive_root: &str, action: FsAction) -> Result<OwnedHandle, FsError> {
        // Pin a physical volume by kernel device name. A DOS alias can point
        // through a substituted path or a network redirector.
        use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
        let drive = to_wide_nul(OsStr::new(drive_root.trim_end_matches('\\')));
        let mut target = [0u16; 512];
        if unsafe { QueryDosDeviceW(drive.as_ptr(), target.as_mut_ptr(), target.len() as u32) } == 0 {
            return Err(FsError::from_io(action, Path::new(drive_root), None, io::Error::last_os_error()));
        }
        let name = String::from_utf16_lossy(&target[..target.iter().position(|unit| *unit == 0).unwrap_or(target.len())]);
        let volume = name.strip_prefix(r"\Device\HarddiskVolume").or_else(|| name.strip_prefix(r"\Device\CdRom"));
        if volume.is_none_or(|number| number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit())) {
            return Err(FsError::Other(format!("Elevated access requires a physical local volume: '{drive_root}'")));
        }
        let wide = to_wide_nul(OsStr::new(&format!(r"\\?\GLOBALROOT{name}\")));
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
        let owned = OwnedHandle(h);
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
            root_directory: root.raw(),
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
        Ok(OwnedHandle(out_handle))
    }

    fn query_handle_info(h: &OwnedHandle) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(h.raw(), &mut info) };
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

    fn walk_dir_handles(
        drive_root: &str,
        segments: &[String],
        action: FsAction,
    ) -> Result<OwnedHandle, FsError> {
        let mut cur = open_root_handle(drive_root, action)?;
        let mut accum = PathBuf::from(drive_root);
        for seg in segments {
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
        Ok(cur)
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
        let cur = walk_dir_handles(&drive_root, parents, action)?;
        Ok((cur, to_wide(leaf)))
    }

    /// Pin every directory component including the leaf directory itself.
    fn open_dir_handle(path: &Path, action: FsAction) -> Result<OwnedHandle, FsError> {
        let (drive_root, parts) = parse_local_drive_path(path, action)?;
        walk_dir_handles(&drive_root, &parts, action)
    }

    fn open_attr_handle(path: &Path) -> Result<(OwnedHandle, String, Vec<String>), FsError> {
        let (drive_root, parts) = parse_local_drive_path(path, FsAction::Stat)?;
        let h = match parts.split_last() {
            None => open_root_handle(&drive_root, FsAction::Stat)?,
            Some((leaf, parents)) => {
                let parent = walk_dir_handles(&drive_root, parents, FsAction::Stat)?;
                let leaf_w = to_wide(leaf);
                nt_create_relative(
                    &parent,
                    &leaf_w,
                    FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                    SHARE_ALL,
                    FILE_OPEN,
                    FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
                )
                .map_err(|e| FsError::from_io(FsAction::Stat, path, None, e))?
            }
        };
        Ok((h, drive_root, parts))
    }

    fn open_regular_read_nofollow(path: &Path) -> Result<(OwnedHandle, BY_HANDLE_FILE_INFORMATION), FsError> {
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
        Ok((h, info))
    }

    fn delete_by_handle(h: &OwnedHandle, path: &Path, action: FsAction) -> Result<(), FsError> {
        let disp_ex = DispositionInfoEx {
            flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        };
        let ok = unsafe {
            SetFileInformationByHandle(
                h.raw(),
                FileDispositionInfoEx,
                (&disp_ex as *const DispositionInfoEx).cast(),
                std::mem::size_of::<DispositionInfoEx>() as u32,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error().is_some_and(|code| matches!(code as u32, ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION)) {
            // Fallback for filesystems that do not support POSIX delete semantics (e.g. FAT32).
            let disp = DispositionInfo { delete_file: 1 };
            let ok2 = unsafe {
                SetFileInformationByHandle(
                    h.raw(),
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
                    dir_handle.raw(),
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
            let capacity = std::mem::size_of_val(buf.as_slice());
            let name_offset = std::mem::offset_of!(FileIdBothDirInfo, file_name);
            let malformed = || FsError::Other(format!("Invalid directory record for '{}'", path.display()));
            let mut offset = 0usize;
            loop {
                if !offset.is_multiple_of(std::mem::align_of::<FileIdBothDirInfo>())
                    || capacity.saturating_sub(offset) < std::mem::size_of::<FileIdBothDirInfo>()
                {
                    return Err(malformed());
                }
                let info = unsafe { &*base.add(offset).cast::<FileIdBothDirInfo>() };
                let record_size = match info.next_entry_offset {
                    0 => capacity - offset,
                    size => size as usize,
                };
                let name_bytes = info.file_name_length as usize;
                if record_size > capacity - offset
                    || !name_bytes.is_multiple_of(2)
                    || name_bytes == 0
                    || name_bytes > record_size.saturating_sub(name_offset)
                {
                    return Err(malformed());
                }
                let name_units = name_bytes / 2;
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
            flags: sought_fs::EntryFlags {
                readonly,
                hidden: attrs & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN != 0,
                ..Default::default()
            },
            mode: None,
            readonly,
            accessible: true,
        }
    }

    fn by_handle_filetime_to_i64(ft: &windows_sys::Win32::Foundation::FILETIME) -> i64 {
        ((ft.dwHighDateTime as i64) << 32) | (ft.dwLowDateTime as i64)
    }

    fn by_handle_size_to_u64(info: &BY_HANDLE_FILE_INFORMATION) -> u64 {
        ((info.nFileSizeHigh as u64) << 32) | (info.nFileSizeLow as u64)
    }

    /// Recursively remove directory contents using only handle-relative `NtCreateFile` and
    /// `GetFileInformationByHandleEx`. Reparse points (symlinks/junctions) are deleted directly
    /// by handle and NEVER traversed.
    fn remove_dir_contents_by_handle(dir_handle: &OwnedHandle, path_for_err: &Path, depth: usize) -> Result<(), FsError> {
        if depth >= 128 {
            return Err(FsError::Other(format!("Elevated directory removal depth exceeded at '{}'", path_for_err.display())));
        }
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
            let access = if child_is_dir {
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
                remove_dir_contents_by_handle(&child_handle, &child_path, depth + 1)?;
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

    fn rename_by_handle(src: &Path, dest: &Path, replace: bool) -> Result<bool, FsError> {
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
        let total_bytes = (header_size + name_bytes as usize).max(std::mem::size_of::<RenameInfoLayout>());
        let words = total_bytes.div_ceil(std::mem::size_of::<u64>());
        let mut buf = vec![0u64; words];
        let raw_ptr = buf.as_mut_ptr().cast::<u8>();
        unsafe {
            let header = raw_ptr.cast::<RenameInfoLayout>();
            (*header).replace_if_exists = u8::from(replace);
            (*header).root_directory = dst_parent.raw();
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
                src_handle.raw(),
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

    impl FileSystem for super::SafeElevatedFs {
        fn inspect_write_destination(&self, path: &Path, context: &sought_fs::RequestContext) -> Result<sought_fs::WriteDestination, sought_fs::LookupError> {
            use sought_fs::WriteDestination;
            context.check_cancelled()?;
            if super::trusted_destination(path).is_ok() {
                return sought_fs::LocalFs.inspect_write_destination(path, context);
            }
            // Native no-replace moves also work in directories that do not support staging.
            match self.stat_entry(path) {
                Ok(entry) => match entry.kind {
                    EntryKind::Dir => Ok(WriteDestination::Directory),
                    EntryKind::File if entry.flags.special.is_none() => Ok(WriteDestination::File(None)),
                    _ => Ok(WriteDestination::Other),
                },
                Err(FsError::NotFound { .. }) => Ok(WriteDestination::Absent),
                Err(error) => Err(error.into()),
            }
        }

        fn begin_staged_write(&self, path: &Path, context: &sought_fs::RequestContext) -> Result<Box<dyn sought_fs::StagedWrite>, sought_fs::LookupError> {
            context.check_cancelled()?;
            super::trusted_destination(path)?;
            let writer = sought_fs::LocalFs.begin_staged_write(path, context)?;
            Ok(Box::new(super::ProtectedStage { path: path.to_path_buf(), writer }))
        }

        fn move_source_stamp(&self, path: &Path) -> Result<Option<sought_fs::MoveSourceStamp>, FsError> {
            super::trusted_move_source(path).map_err(|error| FsError::Other(error.to_string()))?;
            sought_fs::LocalFs.move_source_stamp(path)
        }

        fn remove_copied_source(&self, path: &Path, expected: &sought_fs::MoveSourceStamp) -> Result<(), FsError> {
            super::trusted_move_source(path).map_err(|error| FsError::Other(error.to_string()))?;
            sought_fs::LocalFs.remove_copied_source(path, expected)
        }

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
                use std::os::windows::ffi::OsStringExt;
                let entry_path = path.join(std::ffi::OsString::from_wide(&item.name_utf16));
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
            open_attr_handle(path).is_ok()
        }

        fn is_dir(&self, path: &Path) -> bool {
            let Ok((h, _, parts)) = open_attr_handle(path) else {
                return false;
            };
            if parts.is_empty() {
                return true;
            }
            query_handle_info(&h)
                .map(|info| {
                    let a = info.dwFileAttributes;
                    (a & FILE_ATTRIBUTE_DIRECTORY) != 0 && (a & FILE_ATTRIBUTE_REPARSE_POINT) == 0
                })
                .unwrap_or(false)
        }

        fn file_size(&self, path: &Path) -> Result<u64, FsError> {
            let (h, _, _) = open_attr_handle(path)?;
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
            let (h, info) = open_regular_read_nofollow(path)?;
            if (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                return Err(FsError::Other(format!(
                    "Refusing elevated read on directory '{}'",
                    path.display()
                )));
            }
            Ok(Box::new(h.into_file()))
        }

        fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
            let (h, info) = open_regular_read_nofollow(path)?;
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
                FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            )
            .map_err(|e| FsError::from_io(FsAction::RemoveFile, path, None, e))?;
            let info = query_handle_info(&h).map_err(|error| FsError::from_io(FsAction::RemoveFile, path, None, error))?;
            if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0
                && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
            {
                return Err(FsError::Other("Remove-file requires a file or a reparse point".into()));
            }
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
            let info = query_handle_info(&dir_handle).map_err(|error| FsError::from_io(FsAction::RemoveDir, path, None, error))?;
            if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                remove_dir_contents_by_handle(&dir_handle, path, 0)?;
            }
            delete_by_handle(&dir_handle, path, FsAction::RemoveDir)
        }

        fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
            rename_by_handle(src, dest, true)
        }

        fn try_rename_noreplace(&self, src: &Path, dest: &Path) -> Result<bool, sought_fs::LookupError> {
            rename_by_handle(src, dest, false).map_err(Into::into)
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
            basic.FileAttributes = if new_attrs == 0 { windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL } else { new_attrs };
            let ok = unsafe {
                SetFileInformationByHandle(
                    h.raw(),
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
            let (h, drive_root, parts) = open_attr_handle(path)?;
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
