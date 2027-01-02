use crate::{
    detect_mime_from_bytes, format_size, sort_entries, split_name_ext, DirWatchEvent, DirWatcher,
    EntryKind, FileEntry, FileSystem, ReadSeek, WatchCallback,
};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Optional display metadata attached to a [`MockFs`] entry.
#[derive(Debug, Clone, Default)]
pub struct MockMeta {
    pub date_text: String,
    pub attr_text: String,
    pub modified: Option<SystemTime>,
    pub is_symlink: bool,
    pub is_executable: bool,
    pub readonly: bool,
}

#[derive(Default)]
struct MockState {
    revisions: HashMap<PathBuf, u64>,
    next_revision: u64,
    failed_move_listings: HashSet<PathBuf>,
    dirs: HashSet<PathBuf>,
    files: HashMap<PathBuf, Vec<u8>>,
    metadata_calls: usize,
    metadata_errors: HashMap<PathBuf, crate::LookupError>,
    metadata_size_hints: HashMap<PathBuf, crate::SizeHint>,
    preview_access: HashMap<
        PathBuf,
        (
            crate::AccessCost,
            crate::Residency,
            Option<crate::SpecialKind>,
        ),
    >,
    sequential_files: HashMap<PathBuf, crate::MockSequentialFile>,
    meta: HashMap<PathBuf, MockMeta>,
    rename_calls: usize,
}

/// Checkpoint for an injected staged-write failure or a concurrent test action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockWritePhase {
    Begin,
    Write,
    Commit,
}

#[derive(Debug, Clone)]
pub enum MockWriteFault {
    ShortWrite(usize),
    Fail(crate::LookupError),
    LoseCommitReply,
}

type MockWriteHook = dyn Fn(&Path, MockWritePhase) -> Option<MockWriteFault> + Send + Sync;

impl MockState {
    fn touch(&mut self, path: &Path) {
        self.next_revision += 1;
        self.revisions.insert(path.to_path_buf(), self.next_revision);
    }

    fn stamp(&self, path: &Path) -> Option<crate::MoveSourceStamp> {
        let directory = self.dirs.contains(path);
        if (!directory && !self.files.contains_key(path))
            || self.meta.get(path).is_some_and(|meta| meta.is_symlink)
        {
            return None;
        }
        let revision = self.revisions.get(path).copied().unwrap_or_default();
        Some(crate::MoveSourceStamp {
            identity: vec![revision],
            revision: vec![revision],
            directory,
        })
    }
}

type DirectoryOpen = Result<Box<dyn crate::DirectoryCursor>, crate::LookupError>;
type DirectoryCursorHook = dyn Fn(&Path, &crate::RequestContext) -> Option<DirectoryOpen> + Send + Sync;
type DirectoryReadHook = dyn Fn(&Path) + Send + Sync;

type WatcherList = Arc<Mutex<Vec<(u64, PathBuf, Arc<WatchCallback>)>>>;

struct MockDirWatcher {
    id: u64,
    watchers: WatcherList,
}

impl DirWatcher for MockDirWatcher {}

impl Drop for MockDirWatcher {
    fn drop(&mut self) {
        if let Ok(mut list) = self.watchers.lock() {
            list.retain(|(id, _, _)| *id != self.id);
        }
    }
}

fn next_mock_watch_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn notify_watchers(watchers: &WatcherList, changed_dir: &Path) {
    emit_watch_event(watchers, changed_dir, DirWatchEvent::Changed(changed_dir.to_path_buf()));
}

fn emit_watch_event(watchers: &WatcherList, path: &Path, event: DirWatchEvent) {
    let callbacks: Vec<Arc<WatchCallback>> = watchers
        .lock()
        .map(|list| {
            list.iter()
                .filter(|(_, dir, _)| dir == path)
                .map(|(_, _, cb)| Arc::clone(cb))
                .collect()
        })
        .unwrap_or_default();
    for cb in callbacks {
        cb(event.clone());
    }
}

/// Fully in-memory [`FileSystem`] implementation for deterministic unit tests,
/// end-to-end UI tests, and headless screenshot generation.
///
/// Never reads or writes files on the host filesystem.
#[derive(Clone, Default)]
pub struct MockFs {
    state: Arc<Mutex<MockState>>,
    watchers: WatcherList,
    allow_rename: bool,
    expose_local_paths: bool,
    directory_read_hook: Option<Arc<DirectoryReadHook>>,
    write_hook: Option<Arc<MockWriteHook>>,
    directory_cursor_hook: Option<Arc<DirectoryCursorHook>>,
}

impl MockFs {
    pub fn new(allow_rename: bool) -> Self {
        let mut state = MockState::default();
        state.dirs.insert(PathBuf::from("/"));
        Self {
            state: Arc::new(Mutex::new(state)),
            watchers: Arc::new(Mutex::new(Vec::new())),
            allow_rename,
            expose_local_paths: false,
            directory_read_hook: None,
            write_hook: None,
            directory_cursor_hook: None,
        }
    }

    /// Control whether [`FileSystem::local_path`] returns `Some(path)` for this mock backend.
    /// Defaults to `false` so non-local guards are exercised unless a test explicitly simulates
    /// a local filesystem with a mock launcher.
    pub fn with_local_paths(mut self, expose: bool) -> Self {
        self.expose_local_paths = expose;
        self
    }

    /// Inject write faults or coordinate a race before the mock acquires its state lock.
    pub fn with_staged_write_hook(
        mut self,
        hook: impl Fn(&Path, MockWritePhase) -> Option<MockWriteFault> + Send + Sync + 'static,
    ) -> Self {
        self.write_hook = Some(Arc::new(hook));
        self
    }

    /// Observe or pause a directory read before the mock acquires its state lock.
    pub fn with_directory_read_hook(
        mut self,
        hook: impl Fn(&Path) + Send + Sync + 'static,
    ) -> Self {
        self.directory_read_hook = Some(Arc::new(hook));
        self
    }

    pub fn add_sequential_file(
        &self,
        path: impl Into<PathBuf>,
        data: Vec<u8>,
        settings: crate::MockSequentialFile,
    ) {
        let path = path.into();
        self.add_file(path.clone(), data);
        self.state
            .lock()
            .unwrap()
            .sequential_files
            .insert(path, settings);
    }

    pub fn set_preview_access(
        &self,
        path: impl Into<PathBuf>,
        open_cost: crate::AccessCost,
        residency: crate::Residency,
        special: Option<crate::SpecialKind>,
    ) {
        self.state
            .lock()
            .unwrap()
            .preview_access
            .insert(path.into(), (open_cost, residency, special));
    }

    /// Script a native cursor for selected paths, falling back to the normal mock for others.
    pub fn with_directory_cursor(
        mut self,
        open: impl Fn(&Path, &crate::RequestContext) -> Option<DirectoryOpen> + Send + Sync + 'static,
    ) -> Self {
        self.directory_cursor_hook = Some(Arc::new(open));
        self
    }

    /// Simulate a watch gap or failure without a host watcher.
    pub fn emit_directory_watch_event(&self, path: &Path, event: DirWatchEvent) {
        emit_watch_event(&self.watchers, path, event);
    }

    pub fn add_dir(&self, path: impl Into<PathBuf>) {
        let path = path.into();
        let mut state = self.state.lock().unwrap();
        let mut added_parents = Vec::new();
        let mut cur = path.as_path();
        loop {
            if state.dirs.insert(cur.to_path_buf()) {
                state.touch(cur);
                if let Some(parent) = cur.parent().filter(|parent| *parent != cur) {
                    added_parents.push(parent.to_path_buf());
                }
            }
            match cur.parent() {
                Some(p) if p != cur => cur = p,
                _ => break,
            }
        }
        drop(state);
        for parent in added_parents {
            notify_watchers(&self.watchers, &parent);
        }
    }

    pub fn add_dir_with_meta(&self, path: impl Into<PathBuf>, meta: MockMeta) {
        let path = path.into();
        self.add_dir(&path);
        self.state.lock().unwrap().meta.insert(path.clone(), meta);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
    }

    pub fn add_file(&self, path: impl Into<PathBuf>, content: impl Into<Vec<u8>>) {
        let path = path.into();
        if let Some(parent) = path.parent() {
            self.add_dir(parent);
        }
        let mut state = self.state.lock().unwrap();
        state.files.insert(path.clone(), content.into());
        state.touch(&path);
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
    }

    pub fn add_file_with_meta(
        &self,
        path: impl Into<PathBuf>,
        content: impl Into<Vec<u8>>,
        meta: MockMeta,
    ) {
        let path = path.into();
        self.add_file(&path, content);
        self.state.lock().unwrap().meta.insert(path.clone(), meta);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
    }

    pub fn read_file_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        self.state.lock().unwrap().files.get(path).cloned()
    }

    pub fn fail_move_listing(&self, path: impl Into<PathBuf>) {
        self.state.lock().unwrap().failed_move_listings.insert(path.into());
    }

    fn rename(&self, src: &Path, dest: &Path, no_replace: bool) -> Result<bool, String> {
        if !self.allow_rename {
            return Ok(false);
        }
        let mut state = self.state.lock().unwrap();
        if no_replace && (state.files.contains_key(dest) || state.dirs.contains(dest)) {
            return Err(format!("Destination changed: '{}'", dest.display()));
        }
        state.rename_calls += 1;

        if let Some(bytes) = state.files.remove(src) {
            state.revisions.remove(src);
            state.touch(dest);
            state.files.insert(dest.to_path_buf(), bytes);
            if let Some(m) = state.meta.remove(src) {
                state.meta.insert(dest.to_path_buf(), m);
            }
            drop(state);
            if let Some(parent) = src.parent() {
                notify_watchers(&self.watchers, parent);
            }
            if let Some(parent) = dest.parent()
                && dest.parent() != src.parent()
            {
                notify_watchers(&self.watchers, parent);
            }
            return Ok(true);
        }
        if state.dirs.contains(src) {
            let moved_dirs: Vec<PathBuf> = state
                .dirs
                .iter()
                .filter(|d| d.starts_with(src))
                .cloned()
                .collect();
            for d in moved_dirs {
                state.dirs.remove(&d);
                let rel = d.strip_prefix(src).unwrap();
                let target = dest.join(rel);
                state.dirs.insert(target.clone());
                state.revisions.remove(&d);
                state.touch(&target);
            }
            let moved_files: Vec<(PathBuf, Vec<u8>)> = state
                .files
                .iter()
                .filter(|(f, _)| f.starts_with(src))
                .map(|(f, b)| (f.clone(), b.clone()))
                .collect();
            for (f, b) in moved_files {
                state.files.remove(&f);
                let rel = f.strip_prefix(src).unwrap();
                let target = dest.join(rel);
                state.files.insert(target.clone(), b);
                state.revisions.remove(&f);
                state.touch(&target);
            }
            let moved_meta: Vec<(PathBuf, MockMeta)> = state
                .meta
                .iter()
                .filter(|(p, _)| p.starts_with(src))
                .map(|(p, m)| (p.clone(), m.clone()))
                .collect();
            for (p, m) in moved_meta {
                state.meta.remove(&p);
                let rel = p.strip_prefix(src).unwrap();
                state.meta.insert(dest.join(rel), m);
            }
            drop(state);
            if let Some(parent) = src.parent() {
                notify_watchers(&self.watchers, parent);
            }
            if let Some(parent) = dest.parent()
                && dest.parent() != src.parent()
            {
                notify_watchers(&self.watchers, parent);
            }
            return Ok(true);
        }
        Err(format!("missing source: {}", src.display()))
    }

    pub fn rename_calls(&self) -> usize {
        self.state.lock().unwrap().rename_calls
    }

    /// Number of active watchers currently registered on this mock filesystem.
    pub fn active_watch_count(&self) -> usize {
        self.watchers.lock().unwrap().len()
    }

    /// Directories currently watched on this mock filesystem.
    pub fn watched_dirs(&self) -> Vec<PathBuf> {
        self.watchers
            .lock()
            .unwrap()
            .iter()
            .map(|(_, p, _)| p.clone())
            .collect()
    }
}

struct MockWriter {
    state: Arc<Mutex<MockState>>,
    watchers: WatcherList,
    path: PathBuf,
    buf: Vec<u8>,
}

impl Write for MockWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        let mut state = self.state.lock().unwrap();
        state.files.insert(self.path.clone(), self.buf.clone());
        state.touch(&self.path);
        drop(state);
        if let Some(parent) = self.path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MockFs {
    pub fn metadata_lookup_count(&self) -> usize {
        self.state.lock().unwrap().metadata_calls
    }

    pub fn set_metadata_lookup_error(&self, path: impl Into<PathBuf>, error: crate::LookupError) {
        self.state.lock().unwrap().metadata_errors.insert(path.into(), error);
    }

    pub fn set_metadata_size_hint(&self, path: impl Into<PathBuf>, hint: crate::SizeHint) {
        self.state.lock().unwrap().metadata_size_hints.insert(path.into(), hint);
    }
}

fn mock_revision(revision: u64) -> crate::Revision {
    crate::Revision::Validator(revision.to_le_bytes().into())
}

struct MockStagedWrite {
    fs: MockFs,
    path: PathBuf,
    buf: Vec<u8>,
}

impl MockStagedWrite {
    fn fault(&self, phase: MockWritePhase) -> Option<MockWriteFault> {
        self.fs
            .write_hook
            .as_ref()
            .and_then(|hook| hook(&self.path, phase))
    }
}

impl Write for MockStagedWrite {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let count = match self.fault(MockWritePhase::Write) {
            Some(MockWriteFault::Fail(error)) => return Err(std::io::Error::other(error)),
            Some(MockWriteFault::ShortWrite(limit)) => data.len().min(limit),
            _ => data.len(),
        };
        self.buf.extend_from_slice(&data[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::StagedWrite for MockStagedWrite {
    fn commit(
        self: Box<Self>,
        expected: &crate::ExpectedDestination,
        context: &crate::RequestContext,
    ) -> crate::CommitOutcome {
        use crate::{CommitOutcome, WriteDestination};
        let fault = self.fault(MockWritePhase::Commit);
        if context.check_cancelled().is_err() {
            return CommitOutcome::Aborted;
        }
        if let Some(MockWriteFault::Fail(error)) = fault {
            return CommitOutcome::Failed(error);
        }

        let Self { fs, path, buf } = *self;
        let mut state = fs.state.lock().unwrap();
        let destination = if state.meta.get(&path).is_some_and(|meta| meta.is_symlink) {
            WriteDestination::Other
        } else if state.dirs.contains(&path) {
            WriteDestination::Directory
        } else if state.files.contains_key(&path) {
            WriteDestination::File(state.revisions.get(&path).copied().map(mock_revision))
        } else {
            WriteDestination::Absent
        };
        if !expected.matches(&destination) {
            return CommitOutcome::Conflict;
        }
        if context.check_cancelled().is_err() {
            return CommitOutcome::Aborted;
        }
        state.files.insert(path.clone(), buf);
        state.meta.remove(&path);
        state.touch(&path);
        let revision = mock_revision(state.next_revision);
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&fs.watchers, parent);
        }
        if matches!(fault, Some(MockWriteFault::LoseCommitReply)) {
            CommitOutcome::Unknown(crate::LookupError::new(
                crate::LookupErrorKind::Offline,
                "Commit acknowledgement lost",
            ))
        } else {
            CommitOutcome::Committed {
                revision: Some(revision),
            }
        }
    }

    fn abort(self: Box<Self>) -> Result<(), crate::LookupError> {
        Ok(())
    }
}

fn mock_flags(name: &str, meta: Option<&MockMeta>) -> crate::EntryFlags {
    crate::EntryFlags {
        executable: meta.is_some_and(|meta| meta.is_executable),
        readonly: meta.is_some_and(|meta| meta.readonly),
        hidden: name.starts_with('.'),
        special: None
    }
}

impl FileSystem for MockFs {
    fn lookup_metadata(
        &self,
        path: &Path,
        context: &crate::RequestContext,
    ) -> Result<Option<crate::EntryMetadata>, crate::LookupError> {
        context.charge(0, 1)?;
        let mut state = self.state.lock().unwrap();
        state.metadata_calls += 1;
        if let Some(error) = state.metadata_errors.get(path) {
            return Err(error.clone());
        }
        let is_dir = state.dirs.contains(path);
        let file = state.files.get(path);
        if !is_dir && file.is_none() {
            return Ok(None);
        }
        let mock = state.meta.get(path);
        let kind = match (mock.is_some_and(|meta| meta.is_symlink), is_dir) {
            (true, true) => EntryKind::SymlinkDir,
            (true, false) => EntryKind::SymlinkFile,
            (false, true) => EntryKind::Dir,
            (false, false) => EntryKind::File,
        };
        let mut metadata = crate::EntryMetadata::new(kind);
        metadata.flags = mock_flags(
            &path.file_name().unwrap_or_default().to_string_lossy(),
            mock,
        );
        metadata.size = state
            .metadata_size_hints
            .get(path)
            .copied()
            .unwrap_or_else(|| {
                file.map_or(crate::SizeHint::Unknown, |bytes| {
                    crate::SizeHint::Exact(bytes.len() as u64)
                })
            });
        metadata.revision = state.revisions.get(path).copied().map(mock_revision);
        metadata.modified = mock.and_then(|meta| meta.modified);
        metadata.open_cost = crate::AccessCost::Cheap;
        metadata.residency = crate::Residency::Resident;
        if let Some(&(cost, residency, special)) = state.preview_access.get(path) {
            metadata.open_cost = cost;
            metadata.residency = residency;
            metadata.flags.special = special;
        }
        Ok(Some(metadata))
    }

    fn path_separator(&self) -> &'static str {
        "/"
    }

    fn open_directory(
        &self,
        path: &Path,
        _fields: crate::ListingFields,
        context: &crate::RequestContext,
    ) -> DirectoryOpen {
        context.check_cancelled()?;
        if let Some(result) = self.directory_cursor_hook.as_ref().and_then(|open| open(path, context)) {
            return result;
        }
        crate::listing::vector_cursor(|| self.read_directory_unsorted(path), context)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, String> {
        let mut entries = self.read_directory_unsorted(path)?;
        sort_entries(&mut entries);
        Ok(entries)
    }

    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, String> {
        if let Some(hook) = &self.directory_read_hook {
            hook(path);
        }
        let state = self.state.lock().unwrap();
        if !state.dirs.contains(path) {
            return Err(format!("not found: {}", path.display()));
        }

        let mut entries = Vec::new();
        if let Some(parent) = path.parent()
            && parent != path {
                entries.push(FileEntry::parent(parent.to_path_buf()));
            }

        for dir in &state.dirs {
            if dir.parent() == Some(path) && dir != path {
                let name = dir
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                let (stem, ext) = split_name_ext(&name, true);
                let meta = state.meta.get(dir);
                let kind = if meta.is_some_and(|m| m.is_symlink) {
                    EntryKind::SymlinkDir
                } else {
                    EntryKind::Dir
                };
                entries.push(FileEntry {
                    name: stem,
                    ext,
                    path: dir.clone(),
                    kind,
                    flags: mock_flags(&name, meta),
                    size_bytes: None,
                    size_text: "<DIR>".to_string(),
                    date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                    attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                    modified: meta.and_then(|m| m.modified),
                    mime_type: None,
                });
            }
        }

        for (file, bytes) in &state.files {
            if file.parent() == Some(path) {
                let name = file
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                let (stem, ext) = split_name_ext(&name, false);
                let len = bytes.len() as u64;
                let meta = state.meta.get(file);
                let kind = if meta.is_some_and(|m| m.is_symlink) {
                    EntryKind::SymlinkFile
                } else {
                    EntryKind::File
                };
                entries.push(FileEntry {
                    name: stem,
                    ext,
                    path: file.clone(),
                    kind,
                    flags: mock_flags(&name, meta),
                    size_bytes: Some(len),
                    size_text: format_size(len),
                    date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                    attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                    modified: meta.and_then(|m| m.modified),
                    // Match LocalFs: MIME detection runs asynchronously in the UI layer.
                    mime_type: None,
                });
            }
        }

        Ok(entries)
    }

    fn exists(&self, path: &Path) -> bool {
        let state = self.state.lock().unwrap();
        state.dirs.contains(path) || state.files.contains_key(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.state.lock().unwrap().dirs.contains(path)
    }

    fn file_size(&self, path: &Path) -> Result<u64, String> {
        self.state
            .lock()
            .unwrap()
            .files
            .get(path)
            .map(|b| b.len() as u64)
            .ok_or_else(|| format!("missing file: {}", path.display()))
    }

    fn create_dir(&self, path: &Path) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if state.dirs.contains(path) || state.files.contains_key(path) {
            return Err(format!("already exists: {}", path.display()));
        }
        state.dirs.insert(path.to_path_buf());
        state.touch(path);
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(())
    }

    fn create_file(&self, path: &Path) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if state.dirs.contains(path) || state.files.contains_key(path) {
            return Err(format!("already exists: {}", path.display()));
        }
        state.files.insert(path.to_path_buf(), Vec::new());
        state.touch(path);
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(())
    }

    fn open_byte_source(
        &self,
        path: &Path,
        metadata: Option<&crate::EntryMetadata>,
        context: &crate::RequestContext,
    ) -> Result<crate::ByteSource, crate::LookupError> {
        context.check_cancelled()?;
        let mut hints = metadata.map_or_else(
            crate::ByteSourceHints::default,
            crate::ByteSourceHints::from,
        );
        let state = self.state.lock().unwrap();
        let data = state.files.get(path).cloned().ok_or_else(|| {
            crate::LookupError::new(
                crate::LookupErrorKind::Other,
                format!("missing file: {}", path.display()),
            )
        })?;
        if let Some(settings) = state.sequential_files.get(path) {
            return settings.open(data, hints);
        }
        hints.reopenability = crate::Reopenability::Reopenable;
        Ok(crate::ByteSource::legacy_seekable(
            Box::new(Cursor::new(data)),
            hints,
        ))
    }

    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, String> {
        let state = self.state.lock().unwrap();
        if state.sequential_files.contains_key(path) {
            return Err("Use the byte-source interface for a one-shot mock stream".into());
        }
        let data = state
            .files
            .get(path)
            .cloned()
            .ok_or_else(|| format!("missing file: {}", path.display()))?;
        Ok(Box::new(Cursor::new(data)))
    }

    fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, String> {
        let state = self.state.lock().unwrap();
        if state.sequential_files.contains_key(path) {
            return Ok(None);
        }
        let data = state
            .files
            .get(path)
            .cloned()
            .ok_or_else(|| format!("missing file: {}", path.display()))?;
        Ok(Some(Box::new(Cursor::new(data))))
    }

    fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, String> {
        let mut state = self.state.lock().unwrap();
        if state.dirs.contains(path) || state.files.contains_key(path) {
            return Err(format!("already exists: {}", path.display()));
        }
        state.files.insert(path.to_path_buf(), Vec::new());
        state.touch(path);
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(Box::new(MockWriter {
            state: Arc::clone(&self.state),
            watchers: Arc::clone(&self.watchers),
            path: path.to_path_buf(),
            buf: Vec::new(),
        }))
    }

    fn begin_staged_write(
        &self,
        path: &Path,
        context: &crate::RequestContext,
    ) -> Result<Box<dyn crate::StagedWrite>, crate::LookupError> {
        context.check_cancelled()?;
        if let Some(MockWriteFault::Fail(error)) = self
            .write_hook
            .as_ref()
            .and_then(|hook| hook(path, MockWritePhase::Begin))
        {
            return Err(error);
        }
        Ok(Box::new(MockStagedWrite {
            fs: self.clone(),
            path: path.to_path_buf(),
            buf: Vec::new(),
        }))
    }

    fn remove_file(&self, path: &Path) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        state.meta.remove(path);
        state.revisions.remove(path);
        let removed = state
            .files
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| format!("missing file: {}", path.display()));
        drop(state);
        if removed.is_ok()
            && let Some(parent) = path.parent()
        {
            notify_watchers(&self.watchers, parent);
        }
        removed
    }

    fn remove_dir_all(&self, path: &Path) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if !state.dirs.contains(path) {
            return Err(format!("missing dir: {}", path.display()));
        }
        state.dirs.retain(|d| !d.starts_with(path));
        state.files.retain(|f, _| !f.starts_with(path));
        state.meta.retain(|p, _| !p.starts_with(path));
        state.revisions.retain(|p, _| !p.starts_with(path));
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(())
    }

    fn list_move_source(&self, path: &Path) -> Result<Vec<FileEntry>, String> {
        if self.state.lock().unwrap().failed_move_listings.contains(path) {
            return Err("Mock move listing interrupted".into());
        }
        self.read_directory_unsorted(path)
    }

    fn move_source_stamp(&self, path: &Path) -> Result<Option<crate::MoveSourceStamp>, String> {
        Ok(self.state.lock().unwrap().stamp(path))
    }

    fn remove_copied_source(&self, path: &Path, expected: &crate::MoveSourceStamp) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if state.stamp(path).as_ref() != Some(expected) {
            return Err(format!("Source changed: '{}'", path.display()));
        }
        if expected.directory {
            if state.dirs.iter().chain(state.files.keys()).any(|child| {
                child != path && child.starts_with(path)
            }) {
                return Err(format!("Source directory is no longer empty: '{}'", path.display()));
            }
            state.dirs.remove(path);
        } else {
            state.files.remove(path);
        }
        state.meta.remove(path);
        state.revisions.remove(path);
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(())
    }

    fn local_path(&self, path: &Path) -> Option<PathBuf> {
        self.expose_local_paths.then(|| path.to_path_buf())
    }

    fn watch_directory(
        &self,
        path: &Path,
        on_event: WatchCallback,
    ) -> Result<Option<Box<dyn DirWatcher>>, String> {
        let id = next_mock_watch_id();
        self.watchers
            .lock()
            .unwrap()
            .push((id, path.to_path_buf(), Arc::new(on_event)));
        Ok(Some(Box::new(MockDirWatcher {
            id,
            watchers: Arc::clone(&self.watchers),
        })))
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
        if let Some(mime) = detect_mime_from_bytes(raw_name, None, false, false) {
            return Some(mime);
        }
        let state = self.state.lock().unwrap();
        let sample = (!state.sequential_files.contains_key(path))
            .then(|| state.files.get(path))
            .flatten()
            .map(|bytes| &bytes[..bytes.len().min(512)]);
        detect_mime_from_bytes(raw_name, sample, false, is_executable)
    }

    fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, String> {
        self.rename(src, dest, false)
    }

    fn try_rename_noreplace(&self, src: &Path, dest: &Path) -> Result<bool, crate::LookupError> {
        self.rename(src, dest, true)
            .map_err(|detail| crate::LookupError::new(crate::LookupErrorKind::Other, detail))
    }
    fn stat_entry(&self, path: &Path) -> Result<FileEntry, String> {
        let state = self.state.lock().unwrap();
        let raw_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let meta = state.meta.get(path);
        let is_symlink = meta.is_some_and(|m| m.is_symlink);

        if state.dirs.contains(path) {
            let kind = if is_symlink {
                EntryKind::SymlinkDir
            } else {
                EntryKind::Dir
            };
            let (name, ext) = split_name_ext(&raw_name, true);
            return Ok(FileEntry {
                name,
                ext,
                path: path.to_path_buf(),
                kind,
                flags: mock_flags(&raw_name, meta),
                size_bytes: None,
                size_text: "<DIR>".to_string(),
                date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                modified: meta.and_then(|m| m.modified),
                mime_type: None,
            });
        }
        if let Some(bytes) = state.files.get(path) {
            let kind = if is_symlink {
                EntryKind::SymlinkFile
            } else {
                EntryKind::File
            };
            let (name, ext) = split_name_ext(&raw_name, false);
            let len = bytes.len() as u64;
            return Ok(FileEntry {
                name,
                ext,
                path: path.to_path_buf(),
                kind,
                flags: mock_flags(&raw_name, meta),
                size_bytes: Some(len),
                size_text: format_size(len),
                date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                modified: meta.and_then(|m| m.modified),
                mime_type: None,
            });
        }
        Err(format!("missing entry: {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn mock_fs_watch_fires_on_mutations_and_unregisters_on_drop() {
        let fs = MockFs::new(true);
        fs.add_dir("/watched");
        fs.add_dir("/other");

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_cb = Arc::clone(&hits);
        let watcher = fs
            .watch_directory(
                Path::new("/watched"),
                Box::new(move |evt| {
                    if matches!(evt, DirWatchEvent::Changed(p) if p == Path::new("/watched")) {
                        hits_cb.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            )
            .expect("watch should succeed")
            .expect("mock fs supports watching");

        assert_eq!(fs.active_watch_count(), 1);

        // Mutation in another folder must not notify /watched.
        fs.add_file("/other/ignore.txt", b"x");
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Create, rename, remove in /watched should each notify.
        fs.create_file(Path::new("/watched/a.txt")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        fs.try_rename(Path::new("/watched/a.txt"), Path::new("/watched/b.txt"))
            .unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        fs.remove_file(Path::new("/watched/b.txt")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 3);

        // Dropping the handle unregisters the watcher cleanly.
        drop(watcher);
        assert_eq!(fs.active_watch_count(), 0);
        fs.create_file(Path::new("/watched/c.txt")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }
}
