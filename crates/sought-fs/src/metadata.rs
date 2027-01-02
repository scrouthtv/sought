use crate::EntryKind;
use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

/// Opaque identifier within a provider's namespace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntryId(pub Box<[u8]>);

/// A provider-scoped content validator. A hint alone cannot guard a write.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Revision {
    Validator(Box<[u8]>),
    Hint(Box<[u8]>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SizeHint {
    Exact(u64),
    Estimated(u64),
    #[default]
    Unknown,
}

impl SizeHint {
    pub fn exact(self) -> Option<u64> {
        match self {
            Self::Exact(size) => Some(size),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialKind {
    Fifo,
    Socket,
    BlockDevice,
    CharacterDevice,
    Other,
}

/// Facts about an entry that do not depend on how its attributes are displayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EntryFlags {
    /// Describes the target of a resolved symbolic link.
    pub executable: bool,
    /// Describes the entry's own name or hidden attribute.
    pub hidden: bool,
    /// Describes the target of a resolved symbolic link.
    pub readonly: bool,
    /// Describes the node, or the target for a resolved symbolic link.
    pub special: Option<SpecialKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccessCost {
    #[default]
    Unknown,
    Cheap,
    Expensive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Residency {
    #[default]
    Unknown,
    Resident,
    Partial,
    Remote,
}

/// Presentation-independent metadata returned by a provider lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryMetadata {
    pub kind: EntryKind,
    pub flags: EntryFlags,
    pub size: SizeHint,
    pub modified: Option<SystemTime>,
    pub modified_precision: Option<Duration>,
    pub id: Option<EntryId>,
    pub revision: Option<Revision>,
    pub open_cost: AccessCost,
    pub residency: Residency,
}

impl EntryMetadata {
    pub fn new(kind: EntryKind) -> Self {
        Self {
            kind,
            flags: EntryFlags::default(),
            size: SizeHint::Unknown,
            modified: None,
            modified_precision: None,
            id: None,
            revision: None,
            open_cost: AccessCost::Unknown,
            residency: Residency::Unknown,
        }
    }

    /// Preview only regular, file-like entries. Automatic reads avoid known expensive
    /// or nonresident sources while explicit preview respects the user's request.
    pub fn allows_preview_content(&self, intent: RequestIntent) -> bool {
        !self.kind.is_dir_like()
            && self.flags.special.is_none()
            && (!matches!(intent, RequestIntent::Background | RequestIntent::Hover)
                || (self.open_cost != AccessCost::Expensive
                    && !matches!(self.residency, Residency::Partial | Residency::Remote)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupErrorKind {
    PermissionDenied,
    Unsupported,
    ReadOnly,
    Offline,
    AuthenticationRequired,
    SourceChanged,
    Corrupt,
    LimitExceeded,
    Cancelled,
    Other,
}

/// Error for the additive lookup interface. Legacy operations keep their own error contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupError {
    pub kind: LookupErrorKind,
    pub detail: String,
    pub challenge: Option<Box<crate::auth::AuthChallenge>>,
}

impl LookupError {
    pub fn new(kind: LookupErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            challenge: None,
        }
    }

    pub fn authentication(challenge: crate::auth::AuthChallenge) -> Self {
        Self {
            kind: LookupErrorKind::AuthenticationRequired,
            detail: "Provider authentication required".into(),
            challenge: Some(Box::new(challenge)),
        }
    }

    pub(crate) fn from_io(error: io::Error) -> Self {
        if let Some(lookup) = error.get_ref().and_then(|inner| inner.downcast_ref::<Self>()) {
            return lookup.clone();
        }
        let kind = match error.kind() {
            io::ErrorKind::PermissionDenied => LookupErrorKind::PermissionDenied,
            io::ErrorKind::Unsupported => LookupErrorKind::Unsupported,
            io::ErrorKind::ReadOnlyFilesystem => LookupErrorKind::ReadOnly,
            io::ErrorKind::NotConnected
            | io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::HostUnreachable
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::TimedOut => LookupErrorKind::Offline,
            _ => LookupErrorKind::Other,
        };
        Self::new(kind, error.to_string())
    }
}

impl fmt::Display for LookupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.detail)
    }
}

impl std::error::Error for LookupError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RequestIntent {
    Background,
    Hover,
    #[default]
    Interactive,
    Transfer,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ResourceLimits {
    pub bytes: Option<u64>,
    pub entries: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WorkProgress {
    pub bytes: u64,
    pub entries: u64,
}

type ProgressSink = Arc<dyn Fn(WorkProgress) + Send + Sync>;

/// Shared cancellation, limit accounting and optional progress reporting for one request.
/// Clones share both counters and cancellation, including work delegated to another provider.
#[derive(Clone, Default)]
pub struct RequestContext {
    intent: RequestIntent,
    limits: ResourceLimits,
    cancelled: Arc<AtomicBool>,
    work: Arc<std::sync::Mutex<WorkProgress>>,
    progress: Option<ProgressSink>,
}

impl RequestContext {
    pub fn new(intent: RequestIntent, limits: ResourceLimits) -> Self {
        Self {
            intent,
            limits,
            ..Self::default()
        }
    }

    /// Set the progress listener for this context and clones made from it afterward.
    pub fn with_progress(mut self, sink: impl Fn(WorkProgress) + Send + Sync + 'static) -> Self {
        self.progress = Some(Arc::new(sink));
        self
    }

    /// Use the caller's existing cancellation flag. Attach this before sharing the context.
    pub fn with_cancellation(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cancelled = flag;
        self
    }

    pub fn intent(&self) -> RequestIntent {
        self.intent
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn check_cancelled(&self) -> Result<(), LookupError> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(LookupError::new(
                LookupErrorKind::Cancelled,
                "Request cancelled",
            ));
        }
        Ok(())
    }

    /// Charge work before starting it. The sink runs without the accounting lock.
    /// Concurrent reporters may deliver progress in a different order than they charge it.
    pub fn charge(&self, bytes: u64, entries: u64) -> Result<(), LookupError> {
        self.check_cancelled()?;
        let limit_error =
            || LookupError::new(LookupErrorKind::LimitExceeded, "Request limit exceeded");
        let total = {
            let mut work = self.work.lock().unwrap();
            let bytes = work.bytes.checked_add(bytes).ok_or_else(limit_error)?;
            let entries = work.entries.checked_add(entries).ok_or_else(limit_error)?;
            if self.limits.bytes.is_some_and(|max| bytes > max)
                || self.limits.entries.is_some_and(|max| entries > max)
            {
                return Err(limit_error());
            }
            *work = WorkProgress { bytes, entries };
            *work
        };
        if let Some(sink) = &self.progress {
            sink(total);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileEntry, FileSystem, MockFs, MockMeta};
    use std::io::{Cursor, Read};
    use std::path::Path;

    #[test]
    fn lookup_distinguishes_absence_from_denial_and_disconnection() {
        let fs = MockFs::new(false);
        let context = RequestContext::default();
        let executable = Path::new("/.binary");
        let denied = Path::new("/denied");
        let offline = Path::new("/offline");
        fs.add_file_with_meta(
            executable,
            vec![],
            MockMeta {
                is_executable: true,
                readonly: true,
                attr_text: "unrelated".into(),
                ..MockMeta::default()
            },
        );
        fs.set_metadata_lookup_error(
            denied,
            LookupError::new(LookupErrorKind::PermissionDenied, "denied"),
        );
        fs.set_metadata_lookup_error(
            offline,
            LookupError::new(LookupErrorKind::Offline, "disconnected"),
        );

        assert_eq!(fs.lookup_metadata(Path::new("/absent"), &context), Ok(None));
        assert_eq!(
            fs.lookup_metadata(denied, &context).unwrap_err().kind,
            LookupErrorKind::PermissionDenied
        );
        assert_eq!(
            fs.lookup_metadata(offline, &context).unwrap_err().kind,
            LookupErrorKind::Offline
        );
        let entry = fs.lookup_metadata(executable, &context).unwrap().unwrap();
        assert_eq!(entry.size, SizeHint::Exact(0));
        assert!(entry.flags.executable && entry.flags.hidden && entry.flags.readonly);
        assert_eq!(fs.metadata_lookup_count(), 4);
    }

    #[test]
    fn delegates_share_cancellation_and_budget() {
        let context = RequestContext::new(
            RequestIntent::Transfer,
            ResourceLimits {
                bytes: Some(12),
                entries: Some(2),
            },
        );
        assert_eq!(context.intent(), RequestIntent::Transfer);
        let nested = context.clone();
        context.charge(4, 1).unwrap();
        nested.charge(8, 1).unwrap();
        assert_eq!(
            context.charge(1, 0).unwrap_err().kind,
            LookupErrorKind::LimitExceeded
        );
        nested.cancel();
        assert_eq!(
            context.check_cancelled().unwrap_err().kind,
            LookupErrorKind::Cancelled
        );
    }

    struct ReadOnlyView(MockFs);

    impl FileSystem for ReadOnlyView {
        fn lookup_metadata(
            &self,
            path: &Path,
            context: &RequestContext,
        ) -> Result<Option<EntryMetadata>, LookupError> {
            self.0.lookup_metadata(path, context)
        }

        fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, String> {
            self.0.read_directory(path)
        }

        fn exists(&self, path: &Path) -> bool {
            self.0.exists(path)
        }

        fn is_dir(&self, path: &Path) -> bool {
            self.0.is_dir(path)
        }

        fn file_size(&self, path: &Path) -> Result<u64, String> {
            self.0.file_size(path)
        }

        fn open_read(&self, _path: &Path) -> Result<Box<dyn Read + Send>, String> {
            Ok(Box::new(Cursor::new(b"readable")))
        }
    }

    #[test]
    fn read_only_wrapper_does_not_inherit_mutations() {
        let inner = MockFs::new(true);
        let file = Path::new("/example");
        inner.add_file(file, b"readable".to_vec());
        let view = ReadOnlyView(inner.clone());

        assert!(
            view.lookup_metadata(file, &RequestContext::default())
                .unwrap()
                .is_some()
        );
        assert!(view.open_read(file).is_ok());
        assert!(view.remove_file(file).is_err());
        assert!(view.create_write(Path::new("/new")).is_err());
        assert!(!view.try_rename(file, Path::new("/new")).unwrap());
        assert!(inner.exists(file));
    }
}
