use crate::{
    CommitOutcome, ExpectedDestination, LookupError, LookupErrorKind, RequestContext, Revision,
    StagedWrite, WriteDestination,
};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A local path can be backed by a network filesystem. Transport and ambiguous I/O
/// failures from the publication syscall do not establish which namespace state won.
pub(crate) fn publication_error(error: io::Error) -> LookupError {
    let uncertain = matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionAborted | io::ErrorKind::Interrupted
    ) || ambiguous_os_error(&error);
    if uncertain {
        LookupError::new(LookupErrorKind::Offline, error.to_string())
    } else {
        LookupError::from_io(error)
    }
}

fn ambiguous_os_error(error: &io::Error) -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Some(errno) = error
        .raw_os_error()
        .map(rustix::io::Errno::from_raw_os_error)
    {
        use rustix::io::Errno;
        if matches!(errno, Errno::IO | Errno::STALE) {
            return true;
        }
        #[cfg(target_os = "linux")]
        if errno == Errno::REMOTEIO {
            return true;
        }
    }
    #[cfg(windows)]
    if let Some(code) = error.raw_os_error().map(|code| code as u32) {
        use windows_sys::Win32::Foundation::{
            ERROR_IO_DEVICE, ERROR_NETNAME_DELETED, ERROR_NETWORK_BUSY, ERROR_UNEXP_NET_ERR,
        };
        if matches!(
            code,
            ERROR_NETNAME_DELETED | ERROR_UNEXP_NET_ERR | ERROR_IO_DEVICE | ERROR_NETWORK_BUSY
        ) {
            return true;
        }
    }
    let _ = error;
    false
}

pub(crate) fn inspect(path: &Path) -> Result<WriteDestination, LookupError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(WriteDestination::Absent);
        }
        Err(error) => return Err(LookupError::from_io(error)),
    };
    if metadata.is_dir() {
        return Ok(WriteDestination::Directory);
    }
    if !metadata.is_file() {
        return Ok(WriteDestination::Other);
    }
    // Local file identity and stat times give a change detector. Even an atomic
    // rename cannot compare this token atomically on all supported systems.
    #[cfg(unix)]
    let stamp = crate::local::stamp_from_metadata(&metadata);
    #[cfg(not(unix))]
    let stamp = match crate::local::local_move_stamp(path) {
        Ok(stamp) => stamp,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(WriteDestination::Absent);
        }
        Err(error) => return Err(LookupError::from_io(error)),
    };
    Ok(WriteDestination::File(
        stamp.filter(|stamp| !stamp.directory).map(revision),
    ))
}

fn revision(stamp: crate::MoveSourceStamp) -> Revision {
    Revision::Hint(
        stamp
            .identity
            .into_iter()
            .chain(stamp.revision)
            .flat_map(u64::to_le_bytes)
            .collect(),
    )
}

struct Stage {
    directory: PathBuf,
    path: PathBuf,
    cleaned: bool,
    #[cfg(windows)]
    published_link: bool,
}

impl Stage {
    #[cfg_attr(
        windows,
        allow(
            clippy::permissions_set_readonly_false,
            reason = "The Windows-only cleanup clears the read-only attribute on the staged file"
        )
    )]
    fn cleanup(&mut self) -> io::Result<()> {
        if self.cleaned {
            return Ok(());
        }
        #[cfg(windows)]
        if !self.published_link
            && let Ok(metadata) = fs::symlink_metadata(&self.path)
            && metadata.is_file()
            && metadata.permissions().readonly()
        {
            let mut permissions = metadata.permissions();
            permissions.set_readonly(false);
            fs::set_permissions(&self.path, permissions)?;
        }
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        match fs::remove_dir(&self.directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        self.cleaned = true;
        Ok(())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}

struct LocalStagedWrite {
    // Close the writer before Stage::drop removes the directory on Windows.
    writer: File,
    stage: Stage,
    destination: PathBuf,
}

pub(crate) fn begin(
    destination: &Path,
    context: &RequestContext,
) -> Result<Box<dyn StagedWrite>, LookupError> {
    static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .ok_or_else(|| LookupError::new(LookupErrorKind::Other, "Invalid destination name"))?;
    let parent = fs::canonicalize(parent).map_err(LookupError::from_io)?;
    let destination = parent.join(name);
    let builder = DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    for _ in 0..64 {
        context.check_cancelled()?;
        let id = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
        let directory = parent.join(format!(".sought-stage-{}-{id}", std::process::id()));
        match builder.create(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(LookupError::from_io(error)),
        }
        let stage = Stage {
            path: directory.join("file"),
            directory,
            cleaned: false,
            #[cfg(windows)]
            published_link: false,
        };
        let writer = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stage.path)
            .map_err(LookupError::from_io)?;
        return Ok(Box::new(LocalStagedWrite {
            writer,
            stage,
            destination,
        }));
    }
    Err(LookupError::new(
        LookupErrorKind::Other,
        "Cannot reserve a staging directory",
    ))
}

impl Write for LocalStagedWrite {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.writer.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

impl StagedWrite for LocalStagedWrite {
    fn try_copy_from(&mut self, source: &Path) -> Result<Option<u64>, LookupError> {
        fs::copy(source, &self.stage.path)
            .map(Some)
            .map_err(LookupError::from_io)
    }

    fn set_unix_mode(&mut self, mode: u32) -> Result<(), LookupError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            self.writer
                .set_permissions(fs::Permissions::from_mode(mode & 0o7777))
                .map_err(LookupError::from_io)?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        Ok(())
    }

    fn commit(
        mut self: Box<Self>,
        expected: &ExpectedDestination,
        context: &RequestContext,
    ) -> CommitOutcome {
        let destination = &self.destination;
        if context.check_cancelled().is_err() {
            return CommitOutcome::Aborted;
        }
        if matches!(
            expected,
            ExpectedDestination::Replace(Revision::Validator(_))
        ) {
            return CommitOutcome::Failed(crate::staged_write::unsupported());
        }
        if let Err(error) = self.writer.sync_all() {
            return CommitOutcome::Failed(LookupError::from_io(error));
        }

        if matches!(expected, ExpectedDestination::Replace(_)) {
            match inspect(destination) {
                Ok(found) if expected.matches(&found) => {}
                Ok(_) => return CommitOutcome::Conflict,
                Err(error) => return CommitOutcome::Failed(error),
            }
        }
        if context.check_cancelled().is_err() {
            return CommitOutcome::Aborted;
        }

        let published = match expected {
            ExpectedDestination::Replace(_) => {
                fs::rename(&self.stage.path, destination).map(|()| false)
            }
            ExpectedDestination::Absent => rename_noreplace(&self.stage.path, destination)
                .and_then(|renamed| {
                    if renamed {
                        Ok(false)
                    } else {
                        fs::hard_link(&self.stage.path, destination).map(|()| true)
                    }
                }),
        };
        match published {
            Ok(linked) => {
                if linked {
                    #[cfg(windows)]
                    {
                        self.stage.published_link = true;
                    }
                    // Unlinking the private name changes ctime on Unix. A cleanup
                    // retry after returning must not make the reported stamp stale.
                    if self.stage.cleanup().is_err() {
                        return CommitOutcome::Committed { revision: None };
                    }
                }
                CommitOutcome::Committed {
                    revision: crate::local::local_open_stamp(&self.writer)
                        .ok()
                        .flatten()
                        .map(revision),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => CommitOutcome::Conflict,
            Err(error) => {
                let mut error = publication_error(error);
                if error.kind == LookupErrorKind::PermissionDenied {
                    let action = if matches!(expected, ExpectedDestination::Replace(_)) {
                        crate::FsAction::Overwrite
                    } else {
                        crate::FsAction::CreateWrite
                    };
                    error = LookupError::new(
                        error.kind,
                        crate::error::diagnose_permission_denied(action, destination, None),
                    );
                }
                if error.kind == LookupErrorKind::Offline {
                    CommitOutcome::Unknown(error)
                } else {
                    CommitOutcome::Failed(error)
                }
            }
        }
    }

    fn abort(self: Box<Self>) -> Result<(), LookupError> {
        let Self {
            writer, mut stage, ..
        } = *self;
        drop(writer);
        stage.cleanup().map_err(LookupError::from_io)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<bool> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    noreplace_result(renameat_with(
        CWD,
        source,
        CWD,
        destination,
        RenameFlags::NOREPLACE,
    ))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn noreplace_result(result: Result<(), rustix::io::Errno>) -> io::Result<bool> {
    use rustix::io::Errno;
    match result {
        Ok(()) => Ok(true),
        Err(Errno::XDEV | Errno::NOSYS | Errno::OPNOTSUPP | Errno::INVAL) => Ok(false),
        #[cfg(target_os = "macos")]
        Err(Errno::NOTSUP) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(windows)]
pub(crate) fn rename_noreplace(source: &Path, destination: &Path) -> io::Result<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let wide_path = |path: &Path| -> io::Result<Vec<u16>> {
        let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Path contains a NUL",
            ));
        }
        wide.push(0);
        Ok(wide)
    };
    let source = wide_path(source)?;
    let destination = wide_path(destination)?;
    // Both strings are NUL-terminated and valid for the duration of the call.
    if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0) } != 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(17) {
        Ok(false)
    } else {
        Err(error)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) fn rename_noreplace(_source: &Path, _destination: &Path) -> io::Result<bool> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_publication_errors_remain_distinct_from_definite_denial() {
        for kind in [
            io::ErrorKind::BrokenPipe,
            io::ErrorKind::ConnectionAborted,
            io::ErrorKind::Interrupted,
        ] {
            assert_eq!(
                publication_error(io::Error::from(kind)).kind,
                LookupErrorKind::Offline
            );
        }
        assert_eq!(
            publication_error(io::Error::from(io::ErrorKind::PermissionDenied)).kind,
            LookupErrorKind::PermissionDenied
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn unavailable_noreplace_support_falls_back_but_conflicts_do_not() {
        use rustix::io::Errno;
        assert!(noreplace_result(Ok(())).unwrap());
        for errno in [
            Errno::NOTSUP,
            Errno::OPNOTSUPP,
            Errno::XDEV,
            Errno::NOSYS,
            Errno::INVAL,
        ] {
            assert!(!noreplace_result(Err(errno)).unwrap());
        }
        assert_eq!(
            noreplace_result(Err(Errno::EXIST)).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            publication_error(Errno::STALE.into()).kind,
            LookupErrorKind::Offline
        );
    }
}
