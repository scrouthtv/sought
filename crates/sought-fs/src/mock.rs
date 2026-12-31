use crate::error::diagnose_permission_denied_with;
use crate::{
    detect_mime_from_bytes, format_size, sort_entries, split_name_ext, DirWatchEvent, DirWatcher,
    EntryKind, FileEntry, FileSystem, FsAction, FsError, ReadSeek, WatchCallback,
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
    pub mode: Option<u32>,
    pub readonly: bool,
    pub owner: Option<(String, String)>,
}

#[derive(Default)]
struct MockState {
    dirs: HashSet<PathBuf>,
    files: HashMap<PathBuf, Vec<u8>>,
    meta: HashMap<PathBuf, MockMeta>,
    rename_calls: usize,
    denied_read: HashSet<PathBuf>,
    denied_write: HashSet<PathBuf>,
    denied_delete: HashSet<PathBuf>,
    denied_chmod: HashSet<PathBuf>,
}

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
    let callbacks: Vec<Arc<WatchCallback>> = watchers
        .lock()
        .map(|list| {
            list.iter()
                .filter(|(_, dir, _)| dir == changed_dir)
                .map(|(_, _, cb)| Arc::clone(cb))
                .collect()
        })
        .unwrap_or_default();
    for cb in callbacks {
        cb(DirWatchEvent::Changed(changed_dir.to_path_buf()));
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
    elevated: bool,
    directory_read_hook: Option<Arc<DirectoryReadHook>>,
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
            elevated: false,
            directory_read_hook: None,
        }
    }

    /// Return a handle sharing the exact same in-memory state with permission checks bypassed,
    /// simulating an elevated helper acting on the same filesystem in hermetic tests.
    pub fn bypass_permissions_clone(&self) -> Arc<MockFs> {
        Arc::new(Self {
            state: Arc::clone(&self.state),
            watchers: Arc::clone(&self.watchers),
            allow_rename: self.allow_rename,
            expose_local_paths: self.expose_local_paths,
            elevated: true,
            directory_read_hook: self.directory_read_hook.clone(),
        })
    }

    /// Deny reading/listing `path` until accessed through an elevated clone.
    pub fn deny_read(&self, path: impl Into<PathBuf>) {
        self.state.lock().unwrap().denied_read.insert(path.into());
    }

    /// Deny creating/writing inside directory `path` (or overwriting file `path`).
    pub fn deny_write(&self, path: impl Into<PathBuf>) {
        self.state.lock().unwrap().denied_write.insert(path.into());
    }

    /// Deny deleting `path`.
    pub fn deny_delete(&self, path: impl Into<PathBuf>) {
        self.state.lock().unwrap().denied_delete.insert(path.into());
    }

    /// Deny changing permissions on `path`.
    pub fn deny_chmod(&self, path: impl Into<PathBuf>) {
        self.state.lock().unwrap().denied_chmod.insert(path.into());
    }

    /// Set simulated Unix mode bits for `path`.
    pub fn set_mock_mode(&self, path: impl Into<PathBuf>, mode: u32) {
        let path = path.into();
        let mut state = self.state.lock().unwrap();
        let entry = state.meta.entry(path).or_default();
        entry.mode = Some(mode & 0o7777);
    }

    /// Set simulated `(owner, group)` names for `path`.
    pub fn set_mock_owner(
        &self,
        path: impl Into<PathBuf>,
        user: impl Into<String>,
        group: impl Into<String>,
    ) {
        let path = path.into();
        let mut state = self.state.lock().unwrap();
        let entry = state.meta.entry(path).or_default();
        entry.owner = Some((user.into(), group.into()));
    }

    fn denied(
        state: &MockState,
        action: FsAction,
        path: &Path,
        secondary: Option<&Path>,
    ) -> FsError {
        let detail = diagnose_permission_denied_with(action, path, secondary, |p| {
            let Some(meta) = state.meta.get(p) else {
                return String::new();
            };
            #[cfg(unix)]
            let mode_str = meta.mode.map(unix_mode::to_string);
            #[cfg(not(unix))]
            let mode_str = meta.mode.map(|m| format!("{m:04o}"));
            match (mode_str, &meta.owner) {
                (Some(mode), Some((u, g))) => format!(" (mode {mode}, owned by {u}:{g})"),
                (Some(mode), None) => format!(" (mode {mode})"),
                (None, Some((u, g))) => format!(" (owned by {u}:{g})"),
                (None, None) => String::new(),
            }
        });
        FsError::permission_denied(
            action,
            path.to_path_buf(),
            secondary.map(Path::to_path_buf),
            detail,
            "Permission denied (mock)",
        )
    }

    /// Control whether [`FileSystem::local_path`] returns `Some(path)` for this mock backend.
    /// Defaults to `false` so non-local guards are exercised unless a test explicitly simulates
    /// a local filesystem with a mock launcher.
    pub fn with_local_paths(mut self, expose: bool) -> Self {
        self.expose_local_paths = expose;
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

    pub fn add_dir(&self, path: impl Into<PathBuf>) {
        let path = path.into();
        let mut state = self.state.lock().unwrap();
        let mut added_parents = Vec::new();
        let mut cur = path.as_path();
        loop {
            if state.dirs.insert(cur.to_path_buf())
                && let Some(parent) = cur.parent()
                && parent != cur
            {
                added_parents.push(parent.to_path_buf());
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
        self.state
            .lock()
            .unwrap()
            .files
            .insert(path.clone(), content.into());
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
        self.state
            .lock()
            .unwrap()
            .files
            .insert(self.path.clone(), self.buf.clone());
        if let Some(parent) = self.path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl FileSystem for MockFs {
    fn path_separator(&self) -> &'static str {
        "/"
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        let mut entries = self.read_directory_unsorted(path)?;
        sort_entries(&mut entries);
        Ok(entries)
    }

    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        if let Some(hook) = &self.directory_read_hook {
            hook(path);
        }
        let state = self.state.lock().unwrap();
        if !self.elevated && state.denied_read.contains(path) {
            return Err(Self::denied(&state, FsAction::ReadDir, path, None));
        }
        if !state.dirs.contains(path) {
            return Err(FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("not found: {}", path.display()),
            });
        }

        let mut entries = Vec::new();
        if let Some(parent) = path.parent()
            && parent != path
        {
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
                let accessible = self.elevated || !state.denied_read.contains(dir);
                entries.push(FileEntry {
                    name: stem,
                    ext,
                    path: dir.clone(),
                    kind,
                    size_bytes: None,
                    size_text: "<DIR>".to_string(),
                    date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                    attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                    modified: meta.and_then(|m| m.modified),
                    mime_type: None,
                    mode: meta.and_then(|m| m.mode),
                    readonly: meta.is_some_and(|m| m.readonly),
                    accessible,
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
                let accessible = self.elevated || !state.denied_read.contains(file);
                entries.push(FileEntry {
                    name: stem,
                    ext,
                    path: file.clone(),
                    kind,
                    size_bytes: Some(len),
                    size_text: format_size(len),
                    date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                    attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                    modified: meta.and_then(|m| m.modified),
                    // Match LocalFs: MIME detection runs asynchronously in the UI layer.
                    mime_type: None,
                    mode: meta.and_then(|m| m.mode),
                    readonly: meta.is_some_and(|m| m.readonly),
                    accessible,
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

    fn file_size(&self, path: &Path) -> Result<u64, FsError> {
        self.state
            .lock()
            .unwrap()
            .files
            .get(path)
            .map(|b| b.len() as u64)
            .ok_or_else(|| FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("missing file: {}", path.display()),
            })
    }

    fn create_dir(&self, path: &Path) -> Result<(), FsError> {
        let mut state = self.state.lock().unwrap();
        if !self.elevated
            && (state.denied_write.contains(path)
                || path.parent().is_some_and(|p| state.denied_write.contains(p)))
        {
            return Err(Self::denied(&state, FsAction::CreateDir, path, None));
        }
        if state.dirs.contains(path) || state.files.contains_key(path) {
            return Err(FsError::AlreadyExists {
                path: path.to_path_buf(),
                message: format!("already exists: {}", path.display()),
            });
        }
        state.dirs.insert(path.to_path_buf());
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(())
    }

    fn create_file(&self, path: &Path) -> Result<(), FsError> {
        let mut state = self.state.lock().unwrap();
        if !self.elevated
            && (state.denied_write.contains(path)
                || path.parent().is_some_and(|p| state.denied_write.contains(p)))
        {
            return Err(Self::denied(&state, FsAction::CreateFile, path, None));
        }
        if state.dirs.contains(path) || state.files.contains_key(path) {
            return Err(FsError::AlreadyExists {
                path: path.to_path_buf(),
                message: format!("already exists: {}", path.display()),
            });
        }
        state.files.insert(path.to_path_buf(), Vec::new());
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(())
    }

    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
        let state = self.state.lock().unwrap();
        if !self.elevated && state.denied_read.contains(path) {
            return Err(Self::denied(&state, FsAction::OpenRead, path, None));
        }
        let data = state
            .files
            .get(path)
            .cloned()
            .ok_or_else(|| FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("missing file: {}", path.display()),
            })?;
        Ok(Box::new(Cursor::new(data)))
    }

    fn open_read_seek(&self, path: &Path) -> Result<Option<Box<dyn ReadSeek>>, FsError> {
        let state = self.state.lock().unwrap();
        if !self.elevated && state.denied_read.contains(path) {
            return Err(Self::denied(&state, FsAction::OpenRead, path, None));
        }
        let data = state
            .files
            .get(path)
            .cloned()
            .ok_or_else(|| FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("missing file: {}", path.display()),
            })?;
        Ok(Some(Box::new(Cursor::new(data))))
    }

    fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
        let mut state = self.state.lock().unwrap();
        if !self.elevated
            && (state.denied_write.contains(path)
                || path.parent().is_some_and(|p| state.denied_write.contains(p)))
        {
            return Err(Self::denied(&state, FsAction::CreateWrite, path, None));
        }
        if state.dirs.contains(path) || state.files.contains_key(path) {
            return Err(FsError::AlreadyExists {
                path: path.to_path_buf(),
                message: format!("already exists: {}", path.display()),
            });
        }
        state.files.insert(path.to_path_buf(), Vec::new());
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

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        let mut state = self.state.lock().unwrap();
        if !self.elevated
            && (state.denied_delete.contains(path)
                || path.parent().is_some_and(|p| state.denied_delete.contains(p)))
        {
            return Err(Self::denied(&state, FsAction::RemoveFile, path, None));
        }
        state.meta.remove(path);
        let removed = state
            .files
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("missing file: {}", path.display()),
            });
        drop(state);
        if removed.is_ok()
            && let Some(parent) = path.parent()
        {
            notify_watchers(&self.watchers, parent);
        }
        removed
    }

    fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
        let mut state = self.state.lock().unwrap();
        if !self.elevated
            && (state.denied_delete.contains(path)
                || path.parent().is_some_and(|p| state.denied_delete.contains(p)))
        {
            return Err(Self::denied(&state, FsAction::RemoveDir, path, None));
        }
        if !state.dirs.contains(path) {
            return Err(FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("missing dir: {}", path.display()),
            });
        }
        state.dirs.retain(|d| !d.starts_with(path));
        state.files.retain(|f, _| !f.starts_with(path));
        state.meta.retain(|p, _| !p.starts_with(path));
        drop(state);
        if let Some(parent) = path.parent() {
            notify_watchers(&self.watchers, parent);
        }
        Ok(())
    }

    fn set_permissions(&self, path: &Path, mode: u32) -> Result<(), FsError> {
        let mut state = self.state.lock().unwrap();
        if !self.elevated && state.denied_chmod.contains(path) {
            return Err(Self::denied(&state, FsAction::SetPermissions, path, None));
        }
        if !state.dirs.contains(path) && !state.files.contains_key(path) {
            return Err(FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("missing entry: {}", path.display()),
            });
        }
        let entry = state.meta.entry(path.to_path_buf()).or_default();
        entry.mode = Some(mode & 0o7777);
        Ok(())
    }

    fn set_readonly(&self, path: &Path, readonly: bool) -> Result<(), FsError> {
        let mut state = self.state.lock().unwrap();
        if !self.elevated && state.denied_chmod.contains(path) {
            return Err(Self::denied(&state, FsAction::SetPermissions, path, None));
        }
        if !state.dirs.contains(path) && !state.files.contains_key(path) {
            return Err(FsError::NotFound {
                path: path.to_path_buf(),
                message: format!("missing entry: {}", path.display()),
            });
        }
        let entry = state.meta.entry(path.to_path_buf()).or_default();
        entry.readonly = readonly;
        Ok(())
    }

    fn get_mode(&self, path: &Path) -> Option<u32> {
        self.state.lock().unwrap().meta.get(path).and_then(|m| m.mode)
    }

    fn stat_owner(&self, path: &Path) -> Option<(String, String)> {
        self.state
            .lock()
            .unwrap()
            .meta
            .get(path)
            .and_then(|m| m.owner.clone())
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
        if !self.elevated && state.denied_read.contains(path) {
            return None;
        }
        let sample = state
            .files
            .get(path)
            .map(|bytes| bytes[..bytes.len().min(512)].to_vec());
        drop(state);
        detect_mime_from_bytes(raw_name, sample.as_deref(), false, is_executable)
    }

    fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
        if !self.allow_rename {
            return Ok(false);
        }
        let mut state = self.state.lock().unwrap();
        if !self.elevated
            && (state.denied_write.contains(dest)
                || dest.parent().is_some_and(|p| state.denied_write.contains(p))
                || state.denied_delete.contains(src)
                || src.parent().is_some_and(|p| state.denied_delete.contains(p)))
        {
            return Err(Self::denied(&state, FsAction::Rename, src, Some(dest)));
        }
        state.rename_calls += 1;

        if let Some(bytes) = state.files.remove(src) {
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
                state.dirs.insert(dest.join(rel));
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
                state.files.insert(dest.join(rel), b);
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
        Err(FsError::NotFound {
            path: src.to_path_buf(),
            message: format!("missing source: {}", src.display()),
        })
    }

    fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
        let state = self.state.lock().unwrap();
        let raw_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let meta = state.meta.get(path);
        let is_symlink = meta.is_some_and(|m| m.is_symlink);
        let accessible = self.elevated || !state.denied_read.contains(path);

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
                size_bytes: None,
                size_text: "<DIR>".to_string(),
                date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                modified: meta.and_then(|m| m.modified),
                mime_type: None,
                mode: meta.and_then(|m| m.mode),
                readonly: meta.is_some_and(|m| m.readonly),
                accessible,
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
                size_bytes: Some(len),
                size_text: format_size(len),
                date_text: meta.map(|m| m.date_text.clone()).unwrap_or_default(),
                attr_text: meta.map(|m| m.attr_text.clone()).unwrap_or_default(),
                modified: meta.and_then(|m| m.modified),
                mime_type: None,
                mode: meta.and_then(|m| m.mode),
                readonly: meta.is_some_and(|m| m.readonly),
                accessible,
            });
        }
        Err(FsError::NotFound {
            path: path.to_path_buf(),
            message: format!("missing entry: {}", path.display()),
        })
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

    #[test]
    fn mock_fs_permission_denial_and_elevated_bypass() {
        let fs = Arc::new(MockFs::new(true));
        fs.add_file("/secret/data.txt", b"top-secret".as_slice());
        fs.deny_read("/secret");
        fs.deny_write("/secret");
        fs.deny_delete("/secret/data.txt");
        fs.deny_chmod("/secret/data.txt");
        fs.set_mock_mode("/secret/data.txt", 0o600);
        fs.set_mock_owner("/secret/data.txt", "root", "root");

        assert!(fs.read_directory(Path::new("/secret")).unwrap_err().is_permission_denied());
        assert!(fs.create_file(Path::new("/secret/new.txt")).unwrap_err().is_permission_denied());
        assert!(fs.remove_file(Path::new("/secret/data.txt")).unwrap_err().is_permission_denied());
        assert!(fs.set_permissions(Path::new("/secret/data.txt"), 0o644).unwrap_err().is_permission_denied());

        let elevated = fs.bypass_permissions_clone();
        assert!(elevated.read_directory(Path::new("/secret")).is_ok());
        assert!(elevated.create_file(Path::new("/secret/new.txt")).is_ok());
        assert!(elevated.set_permissions(Path::new("/secret/data.txt"), 0o644).is_ok());
        assert_eq!(fs.get_mode(Path::new("/secret/data.txt")), Some(0o644));
        assert_eq!(
            fs.stat_owner(Path::new("/secret/data.txt")),
            Some(("root".into(), "root".into()))
        );
    }

    #[test]
    fn mock_fs_denied_never_reads_host_metadata() {
        let fs = MockFs::new(true);
        // "/" exists on every Unix host with real mode/owner metadata; MockFs must NOT probe it.
        fs.deny_read("/");
        let err = fs.read_directory(Path::new("/")).unwrap_err();
        let detail = match err {
            FsError::PermissionDenied { detail, .. } => detail,
            other => panic!("expected PermissionDenied, got {other:?}"),
        };
        assert!(
            !detail.contains("owned by") && !detail.contains("mode "),
            "MockFs::denied leaked host metadata: {detail}"
        );

        // When mock metadata is configured, MockFs::denied reports only the simulated values.
        fs.set_mock_mode("/", 0o700);
        fs.set_mock_owner("/", "mockuser", "mockgroup");
        let err2 = fs.read_directory(Path::new("/")).unwrap_err();
        let detail2 = match err2 {
            FsError::PermissionDenied { detail, .. } => detail,
            other => panic!("expected PermissionDenied, got {other:?}"),
        };
        assert!(
            detail2.contains("mockuser:mockgroup"),
            "expected simulated mock owner in detail, got: {detail2}"
        );
    }
}
