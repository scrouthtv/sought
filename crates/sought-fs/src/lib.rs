pub mod error;
mod seekable;
pub use seekable::{BackingCursor, MemoryScratch, ScratchFile, ScratchStore, SeekPolicy, SeekableBacking};
mod local_staged_write;
mod staged_write;
pub use staged_write::{CommitOutcome, ExpectedDestination, StagedWrite, WriteDestination};
mod bytes;
pub use bytes::{ByteReader, ByteSource, ByteSourceHints, ReadAt, Reopenability};
mod move_source;
pub use move_source::MoveSourceStamp;
pub mod filter;
pub mod format;
mod listing;
pub use listing::{DirectoryBatch, DirectoryCursor, ListingFields};
pub mod local;
pub mod metadata;
pub mod mime;
pub mod mock;
mod mock_sequential;
pub use mock_sequential::MockSequentialFile;
pub mod mounts;
pub mod ops;
pub mod watch;
pub mod worker;

pub use error::{FsAction, FsError};
pub use filter::{CompiledFilter, matches_filter, matches_filter_with_case};

pub use format::{format_attr, format_relative_date, format_size, split_name_ext};
pub use local::LocalFs;
pub use metadata::{
    AccessCost, EntryFlags, EntryId, EntryMetadata, LookupError, LookupErrorKind, RequestContext,
    RequestIntent, Residency, ResourceLimits, Revision, SizeHint, SpecialKind, WorkProgress,
};
pub use mime::{detect_mime_from_bytes, icon_candidates_for_mime};
pub use mock::{MockFs, MockMeta, MockWriteFault, MockWritePhase};
pub use ops::{
    auto_rename_path, start_copy, start_copy_interactive, start_copy_to, start_copy_to_interactive,
    start_delete_interactive, start_move, start_move_interactive, start_move_to,
    start_move_to_interactive, start_paste_copy_interactive, ConflictResolution, FileConflict,
    FileOpKind, FileOpProgress, FileOpState, FileOperation, PermissionPrompt, PermissionResolution,
};
pub use watch::{DirWatchEvent, DirWatcher, WatchCallback};
pub use worker::{WorkerError, WorkerJob, WorkerLane, run_worker_job, spawn_worker};

use std::io::{Read, Seek, Write};

/// Marker supertrait for random-access readable streams returned by [`FileSystem::open_read_seek`].
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Classification of a directory entry shown in a file panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// Synthetic `..` entry pointing to the parent directory.
    Parent,
    /// Regular directory.
    Dir,
    /// Regular file.
    File,
    /// Symbolic link resolving to a directory.
    SymlinkDir,
    /// Symbolic link resolving to a file (or a broken symlink).
    SymlinkFile,
}

impl EntryKind {
    /// Returns `true` for `Parent`, `Dir`, and `SymlinkDir`.
    pub fn is_dir_like(self) -> bool {
        matches!(self, Self::Parent | Self::Dir | Self::SymlinkDir)
    }
}

/// Pre-formatted metadata for a single row in a file panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub ext: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub flags: EntryFlags,
    pub size_bytes: Option<u64>,
    pub size_text: String,
    pub date_text: String,
    pub attr_text: String,
    pub modified: Option<SystemTime>,
    pub mime_type: Option<String>,
    /// Unix permission bits (`st_mode & 0o7777`), or `None` on non-Unix backends.
    pub mode: Option<u32>,
    /// Cross-platform read-only attribute flag.
    pub readonly: bool,
    /// Best-effort indicator of whether the current un-elevated process can access/read this entry.
    pub accessible: bool,
}

impl FileEntry {
    /// Returns the full file name (`name` or `name.ext` when `ext` is non-empty).
    pub fn display_file_name(&self) -> String {
        if self.ext.is_empty() {
            self.name.clone()
        } else {
            format!("{}.{}", self.name, self.ext)
        }
    }

    pub fn parent(path: PathBuf) -> Self {
        Self {
            name: "..".to_string(),
            ext: String::new(),
            path,
            kind: EntryKind::Parent,
            flags: EntryFlags::default(),
            size_bytes: None,
            size_text: "<UP>".to_string(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: None,
            mode: None,
            readonly: false,
            accessible: true,
        }
    }
}

/// Abstract filesystem backend used by panels and background file operations.
///
/// Implementations must be `Send + Sync` so they can be shared across panels via
/// `Arc<dyn FileSystem>` and used from background worker threads in [`ops`].
pub trait FileSystem: Send + Sync {
    /// Look up the entry itself, including dangling links. Only confirmed absence returns
    /// `Ok(None)`. Providers without typed lookup can retain their legacy methods for now.
    fn lookup_metadata(
        &self,
        _path: &Path,
        context: &RequestContext,
    ) -> Result<Option<EntryMetadata>, LookupError> {
        context.check_cancelled()?;
        Err(LookupError::new(LookupErrorKind::Unsupported, "Metadata lookup unsupported"))
    }

    /// List all entries in `path`, including a synthetic `..` entry when `path` has a parent.
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError>;
    /// List all entries in `path` without guaranteeing sort order.
    /// Backends may override this to skip redundant sorting when the caller sorts immediately.
    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        self.read_directory(path)
    }
    /// Open a cancellable, pull-based directory listing for display.
    ///
    /// The compatibility adapter must finish its legacy vector read before the first
    /// page. Native cursors can emit earlier and interrupt work inside a page.
    /// This API does not provide authoritative transfer or absence checks.
    fn open_directory(
        &self,
        path: &Path,
        _fields: ListingFields,
        context: &RequestContext,
    ) -> Result<Box<dyn DirectoryCursor>, LookupError> {
        listing::vector_cursor(|| self.read_directory_unsorted(path), context)
    }
    /// Recursively count files and bytes for transfer progress estimation.
    fn scan_totals(&self, path: &Path) -> Result<(usize, u64), String> {
        self.scan_totals_cancellable(path, &|| false)?
            .ok_or_else(|| "Transfer scan cancelled".to_owned())
    }
    /// Walk a source tree for transfer totals, returning `None` if cancelled.
    ///
    /// The default checks cancellation between entries read by
    /// [`Self::read_directory_unsorted`]. Backends with streaming directory reads can
    /// override it to check before reading each entry.
    fn scan_totals_cancellable(
        &self,
        path: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<(usize, u64)>, String> {
        let mut totals = (0, 0);
        let completed = scan_totals_default(self, path, cancelled, &mut totals)?;
        Ok((completed && !cancelled()).then_some(totals))
    }
    /// Returns `true` if `path` exists (including symlinks).
    fn exists(&self, path: &Path) -> bool;
    /// Returns `true` if `path` is a directory (or symlink to a directory).
    fn is_dir(&self, path: &Path) -> bool;
    /// Returns the size in bytes of the file at `path`.
    fn file_size(&self, path: &Path) -> Result<u64, FsError>;

    /// Create a single new directory at `path`, failing if it already exists.
    fn create_dir(&self, _path: &Path) -> Result<(), FsError> {
        Err("Filesystem mutation unsupported".into())
    }
    /// Create a new empty file at `path`, failing if it already exists.
    fn create_file(&self, _path: &Path) -> Result<(), FsError> {
        Err("Filesystem mutation unsupported".into())
    }
    /// Open an existing file for streaming reads.
    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError>;
    /// Optional seekable read handle for random-access file previewing (e.g. Hex offset jumps).
    /// Returns `Ok(None)` if this backend only supports sequential streaming via [`Self::open_read`].
    /// Callers may seek to arbitrary offsets, so providers must not implement this by sequential discard.
    fn open_read_seek(&self, _path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
        Ok(None)
    }
    /// Open a byte source using metadata the caller already has. Legacy providers retain
    /// their cursor for the lifetime of the source. Returning no seek handle must leave
    /// the provider's streaming open available.
    fn open_byte_source(
        &self,
        path: &Path,
        metadata: Option<&EntryMetadata>,
        context: &RequestContext,
    ) -> Result<ByteSource, LookupError> {
        context.check_cancelled()?;
        let hints = metadata.map_or_else(ByteSourceHints::default, ByteSourceHints::from);
        let source = if let Some(reader) = self.open_read_seek(path).map_err(LookupError::from)? {
            ByteSource::legacy_seekable(reader, hints)
        } else {
            context.check_cancelled()?;
            ByteSource::legacy(self.open_read(path).map_err(LookupError::from)?, hints)
        };
        context.check_cancelled()?;
        Ok(source)
    }

    /// Create a new file for streaming writes, failing if it already exists.
    fn create_write(&self, _path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
        Err("Filesystem mutation unsupported".into())
    }
    /// Inspect a destination without following the final path component through a symlink.
    fn inspect_write_destination(
        &self,
        path: &Path,
        context: &RequestContext,
    ) -> Result<WriteDestination, LookupError> {
        Ok(self
            .lookup_metadata(path, context)?
            .map_or(WriteDestination::Absent, Into::into))
    }

    /// Begin an unpublished write to this exact destination. Providers with scoped access
    /// must keep the same authorization throughout staging and publication.
    fn begin_staged_write(
        &self,
        _path: &Path,
        _context: &RequestContext,
    ) -> Result<Box<dyn StagedWrite>, LookupError> {
        Err(staged_write::unsupported())
    }

    /// Optional native move with an atomic no-clobber guarantee. A provider returning
    /// `Ok(false)` confirms that it did not move the item and streaming may proceed.
    fn try_rename_noreplace(&self, _src: &Path, _dest: &Path) -> Result<bool, LookupError> {
        Ok(false)
    }

    /// Delete a single file or symlink at `path`.
    fn remove_file(&self, _path: &Path) -> Result<(), FsError> {
        Err("Filesystem mutation unsupported".into())
    }
    /// Recursively delete a directory and all of its contents.
    fn remove_dir_all(&self, _path: &Path) -> Result<(), FsError> {
        Err("Filesystem mutation unsupported".into())
    }

    /// Optional native rename for callers that allow the provider to replace the target.
    /// Returns `Ok(true)` if handled and `Ok(false)` if native rename is unavailable.
    fn try_rename(&self, _src: &Path, _dest: &Path) -> Result<bool, FsError> {
        Ok(false)
    }

    /// Optional direct native file copy. Callers must account for the provider's replacement
    /// semantics. Use `StagedWrite::try_copy_from` for unpublished data.
    /// Returns `Ok(Some(bytes_copied))` if handled or `Ok(None)` when unavailable.
    fn try_copy_file(&self, _src: &Path, _dest: &Path) -> Result<Option<u64>, FsError> {
        Ok(None)
    }

    /// Set Unix permission mode bits (`0o7777`) on `path`.
    fn set_permissions(&self, path: &Path, _mode: u32) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "Changing permissions is not supported on '{}'",
            path.display()
        )))
    }

    /// Set the cross-platform read-only flag on `path`.
    fn set_readonly(&self, path: &Path, _readonly: bool) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "Changing read-only flag is not supported on '{}'",
            path.display()
        )))
    }

    /// Return the Unix mode bits (`st_mode & 0o7777`) for `path`, if supported.
    fn get_mode(&self, _path: &Path) -> Option<u32> {
        None
    }

    /// Return `(owner, group)` display names for `path`, if supported.
    /// Called lazily (e.g. Properties window), never during directory listing.
    fn stat_owner(&self, _path: &Path) -> Option<(String, String)> {
        None
    }

    /// Optional canonicalization used for intra-FS self-descendant safety checks.
    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }

    /// Enumerate a source for copy-then-delete. A successful result must be complete.
    fn list_move_source(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        self.read_directory_unsorted(path)
    }

    /// Observe the identity and revision of a source. Unknown identities prevent cleanup.
    fn move_source_stamp(&self, _path: &Path) -> Result<Option<MoveSourceStamp>, FsError> {
        Ok(None)
    }

    /// Remove the same source if it still matches. Directories must be empty.
    /// Providers without a safe implementation refuse cleanup.
    fn remove_copied_source(&self, _path: &Path, _expected: &MoveSourceStamp) -> Result<(), FsError> {
        Err("Checked move-source removal unsupported".into())
    }

    /// Returns the local OS filesystem path corresponding to `path`, if this backend is backed
    /// by the host filesystem (used to guard OS icon APIs, external launchers, and `file://` DnD).
    fn local_path(&self, _path: &Path) -> Option<PathBuf> {
        None
    }

    /// Start watching `path` (non-recursively) for directory entry changes.
    ///
    /// Returns `Ok(None)` if this backend does not support event-based watching.
    /// Dropping the returned [`DirWatcher`] stops the watch.
    fn watch_directory(
        &self,
        _path: &Path,
        _on_event: WatchCallback,
    ) -> Result<Option<Box<dyn DirWatcher>>, String> {
        Ok(None)
    }

    /// Path separator used when displaying paths and breadcrumbs for this backend.
    fn path_separator(&self) -> &'static str {
        std::path::MAIN_SEPARATOR_STR
    }

    /// Split `path` into `(label, target_path)` breadcrumb segments for display.
    fn breadcrumbs(&self, path: &Path) -> Vec<(String, PathBuf)> {
        use std::path::Component;

        let mut crumbs = Vec::new();
        let mut accum = PathBuf::new();
        let sep = self.path_separator();

        for comp in path.components() {
            accum.push(comp.as_os_str());
            let label = match comp {
                Component::Prefix(p) => p.as_os_str().to_string_lossy().into_owned(),
                Component::RootDir => sep.to_string(),
                Component::CurDir => ".".to_string(),
                Component::ParentDir => "..".to_string(),
                Component::Normal(n) => n.to_string_lossy().into_owned(),
            };
            crumbs.push((label, accum.clone()));
        }

        if crumbs.is_empty() {
            let s = path.to_string_lossy().into_owned();
            crumbs.push((s, path.to_path_buf()));
        }

        crumbs
    }

    /// Detect the MIME type for a file entry using this backend.
    ///
    /// The default implementation performs cached filename/extension lookup (zero I/O),
    /// suitable for remote backends where reading file contents would be expensive.
    /// Backends like [`LocalFs`] and [`MockFs`] override this to sniff up to 512 bytes
    /// for extensionless files.
    fn detect_mime(
        &self,
        _path: &Path,
        raw_name: &str,
        is_dir: bool,
        is_executable: bool,
    ) -> Option<String> {
        detect_mime_from_bytes(raw_name, None, is_dir, is_executable)
    }

    /// Background content sniffing requires a provider's metadata to indicate a cheap
    /// read. The name-only fallback never opens the file or asks for credentials.
    fn detect_mime_background(
        &self,
        path: &Path,
        raw_name: &str,
        is_executable: bool,
        context: &RequestContext,
    ) -> Option<String> {
        if let Some(mime) = detect_mime_from_bytes(raw_name, None, false, false) {
            return Some(mime);
        }
        let metadata = self.lookup_metadata(path, context).ok().flatten();
        if metadata.is_some_and(|entry| {
            entry.open_cost == AccessCost::Cheap
                && entry.allows_preview_content(RequestIntent::Background)
        }) && context.check_cancelled().is_ok()
        {
            return self.detect_mime(path, raw_name, false, is_executable);
        }
        detect_mime_from_bytes(raw_name, None, false, is_executable)
    }

    /// Returns a [`FileEntry`] describing a single path (used by conflict dialogs).
    fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
        let raw_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let is_dir = self.is_dir(path);
        let kind = if is_dir { EntryKind::Dir } else { EntryKind::File };
        let (name, ext) = split_name_ext(&raw_name, is_dir);
        let (size_bytes, size_text) = if is_dir {
            (None, "<DIR>".to_string())
        } else {
            match self.file_size(path) {
                Ok(bytes) => (Some(bytes), format_size(bytes)),
                Err(_) => (None, "?".to_string()),
            }
        };
        Ok(FileEntry {
            name,
            ext,
            path: path.to_path_buf(),
            kind,
            flags: EntryFlags::default(),
            size_bytes,
            size_text,
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: None,
            mode: self.get_mode(path),
            readonly: false,
            accessible: true,
        })
    }
}

/// Column used to sort entries within a file panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Ext,
    Size,
    Date,
    Attr,
}

/// Sort direction for a [`SortSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

impl SortOrder {
    /// Flip between [`SortOrder::Asc`] and [`SortOrder::Desc`].
    pub fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

/// Active sort column, direction, and options for a panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortSpec {
    pub key: SortKey,
    pub order: SortOrder,
    /// When `true`, ignore a single leading `.` when comparing filenames
    /// (e.g. `.dotfiles` sorts between `Documents` and `Downloads`).
    pub ignore_leading_dot: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            order: SortOrder::Asc,
            ignore_leading_dot: false,
        }
    }
}

/// Sort entries using the default spec (`Name`, ascending).
pub fn sort_entries(entries: &mut [FileEntry]) {
    sort_entries_by(entries, SortSpec::default());
}

/// Zero-allocation iterator over `entry.display_file_name()` characters.
fn entry_name_chars(
    entry: &FileEntry,
    ignore_leading_dot: bool,
) -> impl Iterator<Item = char> + '_ {
    let name = if ignore_leading_dot {
        entry.name.strip_prefix('.').unwrap_or(&entry.name)
    } else {
        entry.name.as_str()
    };
    name.chars()
        .chain((!entry.ext.is_empty()).then_some('.'))
        .chain(entry.ext.chars())
}

fn cmp_chars_ci(
    mut a: impl Iterator<Item = char>,
    mut b: impl Iterator<Item = char>,
) -> std::cmp::Ordering {
    loop {
        match (a.next(), b.next()) {
            (Some(ca), Some(cb)) => {
                if ca.is_ascii() && cb.is_ascii() {
                    let ord = ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase());
                    if ord != std::cmp::Ordering::Equal {
                        return ord;
                    }
                } else {
                    return ca
                        .to_lowercase()
                        .chain(a.flat_map(char::to_lowercase))
                        .cmp(cb.to_lowercase().chain(b.flat_map(char::to_lowercase)));
                }
            }
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
        }
    }
}

/// Sort entries: `..` first, then folders, then files.
/// Within each group, sort according to `spec` (hidden files mixed with normal files).
pub fn sort_entries_by(entries: &mut [FileEntry], spec: SortSpec) {
    entries.sort_by(|a, b| compare_entries(a, b, spec));
}

/// Compare two rows using the same ordering as a complete directory sort.
pub fn compare_entries(a: &FileEntry, b: &FileEntry, spec: SortSpec) -> std::cmp::Ordering {
    let rank = |kind: EntryKind| match kind {
        EntryKind::Parent => 0u8,
        EntryKind::Dir | EntryKind::SymlinkDir => 1u8,
        EntryKind::File | EntryKind::SymlinkFile => 2u8,
    };

    let ra = rank(a.kind);
    let rb = rank(b.kind);
    if ra != rb {
        return ra.cmp(&rb);
    }

    let cmp_name = || {
        cmp_chars_ci(
            entry_name_chars(a, spec.ignore_leading_dot),
            entry_name_chars(b, spec.ignore_leading_dot),
        )
        .then_with(|| {
            entry_name_chars(a, spec.ignore_leading_dot)
                .cmp(entry_name_chars(b, spec.ignore_leading_dot))
        })
        .then_with(|| entry_name_chars(a, false).cmp(entry_name_chars(b, false)))
    };

    let ord = match spec.key {
        SortKey::Name => cmp_name(),
        SortKey::Ext => cmp_chars_ci(a.ext.chars(), b.ext.chars()).then_with(cmp_name),
        SortKey::Size => a
            .size_bytes
            .unwrap_or(0)
            .cmp(&b.size_bytes.unwrap_or(0))
            .then_with(cmp_name),
        SortKey::Date => a.modified.cmp(&b.modified).then_with(cmp_name),
        SortKey::Attr => a.attr_text.cmp(&b.attr_text).then_with(cmp_name),
    };

    match spec.order {
        SortOrder::Asc => ord,
        SortOrder::Desc => ord.reverse(),
    }
}

fn scan_totals_default<F: FileSystem + ?Sized>(
    fs: &F,
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    totals: &mut (usize, u64),
) -> Result<bool, String> {
    if cancelled() {
        return Ok(false);
    }
    if fs.is_dir(path) {
        let entries = match fs.read_directory_unsorted(path) {
            Ok(entries) => entries,
            Err(error) if error.is_permission_denied() => return Ok(true),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            if entry.kind != EntryKind::Parent
                && !scan_totals_default(fs, &entry.path, cancelled, totals)?
            {
                return Ok(false);
            }
        }
    } else {
        totals.0 += 1;
        totals.1 += fs.file_size(path).unwrap_or(0);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_fs_sorts_parent_dirs_and_files_with_hidden_mixed() {
        let fs = MockFs::new(true);
        fs.add_dir("/mock/src");
        fs.add_dir("/mock/.config");
        fs.add_dir("/mock/Docs");
        fs.add_file("/mock/zebra.txt", b"z".as_slice());
        fs.add_file("/mock/.bashrc", b"b".as_slice());
        fs.add_file("/mock/alpha.rs", b"a".as_slice());

        let entries = fs.read_directory(Path::new("/mock")).unwrap();
        let names: Vec<String> = entries.iter().map(|e| e.display_file_name()).collect();

        assert_eq!(
            names,
            vec![
                "..",
                ".config",
                "Docs",
                "src",
                ".bashrc",
                "alpha.rs",
                "zebra.txt",
            ]
        );
        // Ensure .config directory did not get turned into an extension.
        assert_eq!(entries[1].name, ".config");
        assert_eq!(entries[1].ext, "");
    }

    #[test]
    fn mock_fs_returns_error_for_missing_dir() {
        let fs = MockFs::new(true);
        assert!(fs.read_directory(Path::new("/missing")).is_err());
    }

    #[test]
    fn sort_entries_by_all_keys_and_reverse() {
        use std::time::Duration;

        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut entries = vec![
            FileEntry::parent(PathBuf::from("/")),
            FileEntry {
                name: "b".into(),
                ext: "txt".into(),
                path: PathBuf::from("/b.txt"),
                kind: EntryKind::File,
                flags: EntryFlags::default(),
                size_bytes: Some(200),
                size_text: "200B".into(),
                date_text: String::new(),
                attr_text: "-rw-r--r--".into(),
                modified: Some(base + Duration::from_secs(10)),
                mime_type: None,
                mode: None,
                readonly: false,
                accessible: true,
            },
            FileEntry {
                name: "a".into(),
                ext: "rs".into(),
                path: PathBuf::from("/a.rs"),
                kind: EntryKind::File,
                flags: EntryFlags::default(),
                size_bytes: Some(500),
                size_text: "500B".into(),
                date_text: String::new(),
                attr_text: "-rwxr-xr-x".into(),
                modified: Some(base + Duration::from_secs(30)),
                mime_type: None,
                mode: None,
                readonly: false,
                accessible: true,
            },
            FileEntry {
                name: "c".into(),
                ext: "md".into(),
                path: PathBuf::from("/c.md"),
                kind: EntryKind::File,
                flags: EntryFlags::default(),
                size_bytes: Some(100),
                size_text: "100B".into(),
                date_text: String::new(),
                attr_text: "-rw-------".into(),
                modified: Some(base + Duration::from_secs(20)),
                mime_type: None,
                mode: None,
                readonly: false,
                accessible: true,
            },
        ];

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Size,
                order: SortOrder::Asc,
                ignore_leading_dot: false,
            },
        );
        assert_eq!(entries[0].name, "..");
        assert_eq!(
            entries[1..].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["c", "b", "a"]
        );

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Size,
                order: SortOrder::Desc,
                ignore_leading_dot: false,
            },
        );
        assert_eq!(
            entries[1..].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Ext,
                order: SortOrder::Asc,
                ignore_leading_dot: false,
            },
        );
        assert_eq!(
            entries[1..].iter().map(|e| e.ext.as_str()).collect::<Vec<_>>(),
            vec!["md", "rs", "txt"]
        );

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Date,
                order: SortOrder::Desc,
                ignore_leading_dot: false,
            },
        );
        assert_eq!(
            entries[1..].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["a", "c", "b"]
        );

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Attr,
                order: SortOrder::Asc,
                ignore_leading_dot: false,
            },
        );
        assert_eq!(
            entries[1..].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["c", "b", "a"]
        );
    }

    #[test]
    fn sort_entries_ignore_leading_dot() {
        let fs = MockFs::new(true);
        fs.add_dir("/mock/Documents");
        fs.add_dir("/mock/Downloads");
        fs.add_dir("/mock/.dotfiles");
        fs.add_file("/mock/alpha.txt", b"a".as_slice());
        fs.add_file("/mock/.beta", b"b".as_slice());
        fs.add_file("/mock/beta", b"b".as_slice());
        fs.add_file("/mock/gamma.txt", b"g".as_slice());

        let mut entries = fs.read_directory_unsorted(Path::new("/mock")).unwrap();
        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Name,
                order: SortOrder::Asc,
                ignore_leading_dot: false,
            },
        );
        let names_default: Vec<String> = entries.iter().map(|e| e.display_file_name()).collect();
        assert_eq!(
            names_default,
            vec!["..", ".dotfiles", "Documents", "Downloads", ".beta", "alpha.txt", "beta", "gamma.txt"]
        );

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Name,
                order: SortOrder::Asc,
                ignore_leading_dot: true,
            },
        );
        let names_ignored: Vec<String> = entries.iter().map(|e| e.display_file_name()).collect();
        assert_eq!(
            names_ignored,
            vec!["..", "Documents", ".dotfiles", "Downloads", "alpha.txt", ".beta", "beta", "gamma.txt"]
        );

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Name,
                order: SortOrder::Desc,
                ignore_leading_dot: true,
            },
        );
        let names_desc: Vec<String> = entries.iter().map(|e| e.display_file_name()).collect();
        assert_eq!(
            names_desc,
            vec!["..", "Downloads", ".dotfiles", "Documents", "gamma.txt", "beta", ".beta", "alpha.txt"]
        );
    }

    #[test]
    fn cmp_chars_ci_matches_unicode_lowercase_for_ascii_and_unicode() {
        let pairs = [
            ("alpha", "ALPHA"),
            ("alpha", "beta"),
            ("alpha", "alpha1"),
            ("README.md", "readme.MD"),
            ("Äpfel", "äpfel"),
            ("Über", "uber"),
            ("straße", "STRASSE"),
            ("café", "CAFÉ"),
        ];
        for (a, b) in pairs {
            let expected = a
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(b.chars().flat_map(char::to_lowercase));
            assert_eq!(
                cmp_chars_ci(a.chars(), b.chars()),
                expected,
                "mismatch for ({a:?}, {b:?})"
            );
            assert_eq!(
                cmp_chars_ci(b.chars(), a.chars()),
                expected.reverse(),
                "reverse mismatch for ({b:?}, {a:?})"
            );
        }
    }

    #[test]
    fn scan_totals_can_stop_inside_a_single_source_tree() {
        let fs = MockFs::new(true);
        for index in 0..32 {
            fs.add_file(format!("/mock/tree/nested/{index}.txt"), b"hello");
        }
        let checks = std::cell::Cell::new(0);
        let cancelled = || {
            checks.set(checks.get() + 1);
            checks.get() >= 5
        };
        let source = Path::new("/mock/tree");

        let mut totals = (0, 0);
        assert!(!scan_totals_default(&fs, source, &cancelled, &mut totals).unwrap());
        assert_eq!(checks.get(), 5);

        let mut full_totals = (0, 0);
        assert!(scan_totals_default(&fs, source, &|| false, &mut full_totals).unwrap());
        assert_eq!(full_totals, (32, 160));

        let mut local_totals = (0, 0);
        assert!(!scan_totals_default(&LocalFs, source, &|| true, &mut local_totals).unwrap());
    }

    #[test]
    fn scan_totals_counts_nested_files_and_bytes() {
        let fs = MockFs::new(true);
        fs.add_dir("/mock/tree");
        fs.add_dir("/mock/tree/empty");
        fs.add_dir("/mock/tree/sub");
        fs.add_file("/mock/tree/a.txt", b"hello".as_slice());
        fs.add_file("/mock/tree/sub/b.bin", vec![0u8; 128]);

        let scan = |p: &str| {
            let mut totals = (0, 0);
            assert!(scan_totals_default(&fs, Path::new(p), &|| false, &mut totals).unwrap());
            totals
        };

        assert_eq!(scan("/mock/tree"), (2, 133));
        assert_eq!(scan("/mock/tree/empty"), (0, 0));
        assert_eq!(scan("/mock/tree/a.txt"), (1, 5));
    }
}
