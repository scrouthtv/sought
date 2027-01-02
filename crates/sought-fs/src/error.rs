use std::fmt;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// Filesystem action that failed, used to produce thorough permission diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FsAction {
    ReadDir,
    Stat,
    OpenRead,
    CreateDir,
    CreateFile,
    CreateWrite,
    Overwrite,
    RemoveFile,
    RemoveDir,
    Rename,
    CopyFile,
    SetPermissions,
}

impl FsAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadDir => "open folder",
            Self::Stat => "inspect entry",
            Self::OpenRead => "read file",
            Self::CreateDir => "create folder",
            Self::CreateFile => "create file",
            Self::CreateWrite => "write file",
            Self::Overwrite => "overwrite existing file",
            Self::RemoveFile => "delete file",
            Self::RemoveDir => "delete folder",
            Self::Rename => "move/rename",
            Self::CopyFile => "copy file",
            Self::SetPermissions => "change permissions",
        }
    }
}

/// Structured filesystem error that distinguishes permission denials from other failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsError {
    PermissionDenied {
        path: PathBuf,
        secondary_path: Option<PathBuf>,
        action: FsAction,
        detail: String,
        os_message: String,
    },
    NotFound {
        path: PathBuf,
        message: String,
    },
    AlreadyExists {
        path: PathBuf,
        message: String,
    },
    Other(String),
}

impl FsError {
    /// Construct a [`FsError::PermissionDenied`] with an explicit diagnostic message.
    pub fn permission_denied(
        action: FsAction,
        path: impl Into<PathBuf>,
        secondary_path: Option<PathBuf>,
        detail: impl Into<String>,
        os_message: impl Into<String>,
    ) -> Self {
        Self::PermissionDenied {
            path: path.into(),
            secondary_path,
            action,
            detail: detail.into(),
            os_message: os_message.into(),
        }
    }

    /// Returns `true` if this error represents a permission/access denial.
    pub fn is_permission_denied(&self) -> bool {
        matches!(self, Self::PermissionDenied { .. })
    }

    /// Convert a [`std::io::Error`] into a structured [`FsError`] with context-aware diagnostics.
    ///
    /// Note: When `err` is a permission error, this inspects the host OS filesystem via
    /// `std::fs::symlink_metadata` to produce actionable owner/mode diagnostics. Only call
    /// this from local-OS backends (`LocalFs` / elevated local helpers); non-local or mock
    /// providers must construct [`FsError::PermissionDenied`] without touching the host disk.
    pub fn from_io(
        action: FsAction,
        path: &Path,
        secondary_path: Option<&Path>,
        err: io::Error,
    ) -> Self {
        Self::from_io_with(action, path, secondary_path, err, |action, path, secondary| {
            diagnose_permission_denied(action, path, secondary)
        })
    }

    fn from_io_with(
        action: FsAction,
        path: &Path,
        secondary_path: Option<&Path>,
        err: io::Error,
        diagnose: impl FnOnce(FsAction, &Path, Option<&Path>) -> String,
    ) -> Self {
        if is_io_permission_denied(&err) {
            let detail = diagnose(action, path, secondary_path);
            return Self::PermissionDenied {
                path: path.to_path_buf(),
                secondary_path: secondary_path.map(Path::to_path_buf),
                action,
                detail,
                os_message: err.to_string(),
            };
        }

        let formatted = match secondary_path {
            Some(sec) => format!(
                "Cannot {} '{}' -> '{}': {err}",
                action.label(),
                path.display(),
                sec.display()
            ),
            None => format!("Cannot {} '{}': {err}", action.label(), path.display()),
        };

        match err.kind() {
            ErrorKind::NotFound => Self::NotFound {
                path: path.to_path_buf(),
                message: formatted,
            },
            ErrorKind::AlreadyExists => Self::AlreadyExists {
                path: path.to_path_buf(),
                message: formatted,
            },
            _ => Self::Other(formatted),
        }
    }
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PermissionDenied { detail, .. } => f.write_str(detail),
            Self::NotFound { message, .. } => f.write_str(message),
            Self::AlreadyExists { message, .. } => f.write_str(message),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for FsError {}

impl From<String> for FsError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<&str> for FsError {
    fn from(message: &str) -> Self {
        Self::Other(message.into())
    }
}

impl From<FsError> for crate::LookupError {
    fn from(error: FsError) -> Self {
        let kind = if error.is_permission_denied() {
            crate::LookupErrorKind::PermissionDenied
        } else {
            crate::LookupErrorKind::Other
        };
        Self::new(kind, error.to_string())
    }
}

impl FsError {
    pub fn from_lookup(action: FsAction, path: &Path, error: crate::LookupError) -> Self {
        if error.kind == crate::LookupErrorKind::PermissionDenied {
            Self::permission_denied(action, path, None, error.detail, "Permission denied")
        } else {
            Self::Other(error.detail)
        }
    }
}

impl From<FsError> for String {
    fn from(err: FsError) -> Self {
        err.to_string()
    }
}

/// Returns `true` for OS errors that represent insufficient permissions.
pub(crate) fn is_io_permission_denied(err: &io::Error) -> bool {
    if err.kind() == ErrorKind::PermissionDenied {
        return true;
    }
    #[cfg(unix)]
    if matches!(err.raw_os_error(), Some(libc::EACCES | libc::EPERM)) {
        return true;
    }
    #[cfg(windows)]
    if matches!(err.raw_os_error(), Some(5 | 1314)) {
        // ERROR_ACCESS_DENIED (5), ERROR_PRIVILEGE_NOT_HELD (1314)
        return true;
    }
    false
}

/// Build a thorough, human-readable explanation of why a permission error occurred.
///
/// Metadata probing here is strictly best-effort and non-fatal so it can never block
/// or fail error reporting.
pub(crate) fn diagnose_permission_denied(
    action: FsAction,
    path: &Path,
    secondary_path: Option<&Path>,
) -> String {
    diagnose_permission_denied_with(action, path, secondary_path, |p| {
        #[cfg(unix)]
        {
            if let Ok(m) = std::fs::symlink_metadata(p) {
                use std::os::unix::fs::PermissionsExt;
                let mode = unix_mode::to_string(m.permissions().mode());
                let owner = crate::local::format_uid_gid(&m);
                return match owner {
                    Some((u, g)) => format!(" (mode {mode}, owned by {u}:{g})"),
                    None => format!(" (mode {mode})"),
                };
            }
        }
        let _ = p;
        String::new()
    })
}

/// Pure, host-I/O-free permission-denied explanation formatter.
///
/// Callers supply `meta_note` to attach backend-appropriate metadata (e.g. `MockFs` reads only
/// in-memory `MockMeta`, while `LocalFs` probes the host OS via `diagnose_permission_denied`).
pub(crate) fn diagnose_permission_denied_with(
    action: FsAction,
    path: &Path,
    secondary_path: Option<&Path>,
    meta_note: impl Fn(&Path) -> String,
) -> String {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let sec_parent = secondary_path
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty());

    match action {
        FsAction::ReadDir => format!(
            "No read or traverse permission on folder '{}'{}.",
            path.display(),
            meta_note(path)
        ),
        FsAction::Stat => format!(
            "No permission to inspect '{}'{}.",
            path.display(),
            meta_note(path)
        ),
        FsAction::OpenRead => format!(
            "No read permission on source file '{}'{}.",
            path.display(),
            meta_note(path)
        ),
        FsAction::CreateDir => match parent {
            Some(p) => format!(
                "No write permission on destination folder '{}' to create '{}'{}.",
                p.display(),
                path.display(),
                meta_note(p)
            ),
            None => format!("No write permission to create folder '{}'.", path.display()),
        },
        FsAction::CreateFile | FsAction::CreateWrite => match parent {
            Some(p) => format!(
                "No write permission on destination folder '{}' to create '{}'{}.",
                p.display(),
                path.display(),
                meta_note(p)
            ),
            None => format!("No write permission to create file '{}'.", path.display()),
        },
        FsAction::Overwrite => format!(
            "No write or delete permission on existing file '{}' to overwrite it{}.",
            path.display(),
            meta_note(path)
        ),
        FsAction::RemoveFile | FsAction::RemoveDir => match parent {
            Some(p) => format!(
                "No delete permission on '{}' (requires write permission on parent folder '{}'{})",
                path.display(),
                p.display(),
                meta_note(p)
            ) + ".",
            None => format!(
                "No delete permission on '{}'{}.",
                path.display(),
                meta_note(path)
            ),
        },
        FsAction::Rename => {
            let dst = secondary_path.unwrap_or(path);
            let src_p = parent.unwrap_or(path);
            let dst_p = sec_parent.unwrap_or(dst);
            format!(
                "No move/rename permission from '{}'{} to '{}'{} (requires write permission on '{}' and '{}').",
                path.display(),
                meta_note(path),
                dst.display(),
                meta_note(dst_p),
                src_p.display(),
                dst_p.display()
            )
        }
        FsAction::CopyFile => {
            let dst = secondary_path.unwrap_or(path);
            let dst_p = sec_parent.unwrap_or(dst);
            format!(
                "Permission denied copying '{}'{} to '{}'{} (check read permission on source and write permission on '{}').",
                path.display(),
                meta_note(path),
                dst.display(),
                meta_note(dst_p),
                dst_p.display()
            )
        }
        FsAction::SetPermissions => format!(
            "Not permitted to change permissions on '{}'{} (only the owner or an administrator can modify permissions).",
            path.display(),
            meta_note(path)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagnose_in_memory(action: FsAction, path: &Path, secondary: Option<&Path>) -> String {
        diagnose_permission_denied_with(action, path, secondary, |_| String::new())
    }

    #[test]
    fn from_io_classifies_permission_denied_with_detail() {
        let err = FsError::from_io_with(
            FsAction::OpenRead,
            Path::new("/nonexistent/secret.key"),
            None,
            io::Error::from(ErrorKind::PermissionDenied),
            diagnose_in_memory,
        );
        assert!(err.is_permission_denied());
        let msg = err.to_string();
        assert!(
            msg.contains("No read permission on source file"),
            "unexpected detail: {msg}"
        );
    }

    #[test]
    fn from_io_classifies_overwrite_and_create_write() {
        let ow = FsError::from_io_with(
            FsAction::Overwrite,
            Path::new("/etc/hosts"),
            None,
            io::Error::from(ErrorKind::PermissionDenied),
            diagnose_in_memory,
        );
        assert!(ow.to_string().contains("overwrite"));

        let cw = FsError::from_io_with(
            FsAction::CreateWrite,
            Path::new("/etc/new.conf"),
            None,
            io::Error::from(ErrorKind::PermissionDenied),
            diagnose_in_memory,
        );
        assert!(cw.to_string().contains("destination folder"));
    }

    #[test]
    fn from_io_classifies_not_found_and_already_exists() {
        let nf = FsError::from_io_with(
            FsAction::OpenRead,
            Path::new("/missing"),
            None,
            io::Error::from(ErrorKind::NotFound),
            diagnose_in_memory,
        );
        assert!(matches!(nf, FsError::NotFound { .. }));
        assert!(!nf.is_permission_denied());

        let ae = FsError::from_io_with(
            FsAction::CreateDir,
            Path::new("/existing"),
            None,
            io::Error::from(ErrorKind::AlreadyExists),
            diagnose_in_memory,
        );
        assert!(matches!(ae, FsError::AlreadyExists { .. }));
    }
}
