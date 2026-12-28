pub mod filter;
pub mod format;
pub mod local;
pub mod mime;
pub mod ops;

pub use filter::{matches_filter, matches_filter_with_case};

pub use format::{format_attr, format_relative_date, format_size, split_name_ext};
pub use local::LocalFs;
pub use mime::{detect_mime, icon_candidates_for_mime};
pub use ops::{start_copy, start_move, FileOpKind, FileOpProgress, FileOpState, FileOperation};

use std::io::{Read, Write};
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
    pub size_bytes: Option<u64>,
    pub size_text: String,
    pub date_text: String,
    pub attr_text: String,
    pub modified: Option<SystemTime>,
    pub mime_type: Option<String>,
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
            size_bytes: None,
            size_text: "<UP>".to_string(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: None,
        }
    }
}

/// Abstract filesystem backend used by panels and background file operations.
///
/// Implementations must be `Send + Sync` so they can be shared across panels via
/// `Arc<dyn FileSystem>` and used from background worker threads in [`ops`].
pub trait FileSystem: Send + Sync {
    /// List all entries in `path`, including a synthetic `..` entry when `path` has a parent.
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, String>;
    /// Returns `true` if `path` exists (including symlinks).
    fn exists(&self, path: &Path) -> bool;
    /// Returns `true` if `path` is a directory (or symlink to a directory).
    fn is_dir(&self, path: &Path) -> bool;
    /// Returns the size in bytes of the file at `path`.
    fn file_size(&self, path: &Path) -> Result<u64, String>;

    /// Create a single new directory at `path`, failing if it already exists.
    fn create_dir(&self, path: &Path) -> Result<(), String>;
    /// Create a new empty file at `path`, failing if it already exists.
    fn create_file(&self, path: &Path) -> Result<(), String>;
    /// Open an existing file for streaming reads.
    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, String>;
    /// Create a new file for streaming writes, failing if it already exists.
    fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, String>;
    /// Delete a single file or symlink at `path`.
    fn remove_file(&self, path: &Path) -> Result<(), String>;
    /// Recursively delete a directory and all of its contents.
    fn remove_dir_all(&self, path: &Path) -> Result<(), String>;

    /// Optional intra-FS fast move (e.g. `std::fs::rename`), used when `Arc::ptr_eq(&src_fs, &dst_fs)`.
    /// Returns `Ok(true)` if handled, `Ok(false)` to fall back to streaming copy + delete.
    fn try_rename(&self, _src: &Path, _dest: &Path) -> Result<bool, String> {
        Ok(false)
    }

    /// Optional canonicalization used for intra-FS self-descendant safety checks.
    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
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

/// Active sort column and direction for a panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortSpec {
    pub key: SortKey,
    pub order: SortOrder,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            order: SortOrder::Asc,
        }
    }
}

/// Sort entries using the default spec (`Name`, ascending).
pub fn sort_entries(entries: &mut [FileEntry]) {
    sort_entries_by(entries, SortSpec::default());
}

/// Sort entries: `..` first, then folders, then files.
/// Within each group, sort according to `spec` (hidden files mixed with normal files).
pub fn sort_entries_by(entries: &mut [FileEntry], spec: SortSpec) {
    entries.sort_by(|a, b| {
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

        let na = a.display_file_name();
        let nb = b.display_file_name();
        let cmp_name = || {
            na.to_lowercase()
                .cmp(&nb.to_lowercase())
                .then_with(|| na.cmp(&nb))
        };

        let ord = match spec.key {
            SortKey::Name => cmp_name(),
            SortKey::Ext => a
                .ext
                .to_lowercase()
                .cmp(&b.ext.to_lowercase())
                .then_with(cmp_name),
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
    });
}

#[cfg(test)]
pub(crate) mod test_utils {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MockState {
        dirs: HashSet<PathBuf>,
        files: HashMap<PathBuf, Vec<u8>>,
        rename_calls: usize,
    }

    #[derive(Clone, Default)]
    pub struct MockFs {
        state: Arc<Mutex<MockState>>,
        allow_rename: bool,
    }

    impl MockFs {
        pub fn new(allow_rename: bool) -> Self {
            let mut state = MockState::default();
            state.dirs.insert(PathBuf::from("/"));
            Self {
                state: Arc::new(Mutex::new(state)),
                allow_rename,
            }
        }

        pub fn add_dir(&self, path: impl Into<PathBuf>) {
            let path = path.into();
            let mut state = self.state.lock().unwrap();
            let mut cur = path.as_path();
            loop {
                state.dirs.insert(cur.to_path_buf());
                match cur.parent() {
                    Some(p) if p != cur => cur = p,
                    _ => break,
                }
            }
        }

        pub fn add_file(&self, path: impl Into<PathBuf>, content: impl Into<Vec<u8>>) {
            let path = path.into();
            if let Some(parent) = path.parent() {
                self.add_dir(parent);
            }
            self.state.lock().unwrap().files.insert(path, content.into());
        }

        pub fn read_file_bytes(&self, path: &Path) -> Option<Vec<u8>> {
            self.state.lock().unwrap().files.get(path).cloned()
        }

        pub fn rename_calls(&self) -> usize {
            self.state.lock().unwrap().rename_calls
        }
    }

    struct MockWriter {
        state: Arc<Mutex<MockState>>,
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
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl FileSystem for MockFs {
        fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, String> {
            let state = self.state.lock().unwrap();
            if !state.dirs.contains(path) {
                return Err(format!("not found: {}", path.display()));
            }

            let mut entries = Vec::new();
            if let Some(parent) = path.parent() {
                if parent != path {
                    entries.push(FileEntry::parent(parent.to_path_buf()));
                }
            }

            for dir in &state.dirs {
                if dir.parent() == Some(path) && dir != path {
                    let name = dir
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    let (stem, ext) = split_name_ext(&name, true);
                    entries.push(FileEntry {
                        name: stem,
                        ext,
                        path: dir.clone(),
                        kind: EntryKind::Dir,
                        size_bytes: None,
                        size_text: "<DIR>".to_string(),
                        date_text: String::new(),
                        attr_text: String::new(),
                        modified: None,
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
                    entries.push(FileEntry {
                        name: stem,
                        ext,
                        path: file.clone(),
                        kind: EntryKind::File,
                        size_bytes: Some(len),
                        size_text: format_size(len),
                        date_text: String::new(),
                        attr_text: String::new(),
                        modified: None,
                        mime_type: detect_mime(file, &name, false, false),
                    });
                }
            }

            sort_entries(&mut entries);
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
            Ok(())
        }

        fn create_file(&self, path: &Path) -> Result<(), String> {
            let mut state = self.state.lock().unwrap();
            if state.dirs.contains(path) || state.files.contains_key(path) {
                return Err(format!("already exists: {}", path.display()));
            }
            state.files.insert(path.to_path_buf(), Vec::new());
            Ok(())
        }

        fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, String> {
            let data = self
                .state
                .lock()
                .unwrap()
                .files
                .get(path)
                .cloned()
                .ok_or_else(|| format!("missing file: {}", path.display()))?;
            Ok(Box::new(Cursor::new(data)))
        }

        fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, String> {
            let mut state = self.state.lock().unwrap();
            if state.dirs.contains(path) || state.files.contains_key(path) {
                return Err(format!("already exists: {}", path.display()));
            }
            state.files.insert(path.to_path_buf(), Vec::new());
            drop(state);
            Ok(Box::new(MockWriter {
                state: Arc::clone(&self.state),
                path: path.to_path_buf(),
                buf: Vec::new(),
            }))
        }

        fn remove_file(&self, path: &Path) -> Result<(), String> {
            self.state
                .lock()
                .unwrap()
                .files
                .remove(path)
                .map(|_| ())
                .ok_or_else(|| format!("missing file: {}", path.display()))
        }

        fn remove_dir_all(&self, path: &Path) -> Result<(), String> {
            let mut state = self.state.lock().unwrap();
            if !state.dirs.contains(path) {
                return Err(format!("missing dir: {}", path.display()));
            }
            state.dirs.retain(|d| !d.starts_with(path));
            state.files.retain(|f, _| !f.starts_with(path));
            Ok(())
        }

        fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, String> {
            if !self.allow_rename {
                return Ok(false);
            }
            let mut state = self.state.lock().unwrap();
            state.rename_calls += 1;

            if let Some(bytes) = state.files.remove(src) {
                state.files.insert(dest.to_path_buf(), bytes);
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
                return Ok(true);
            }
            Err(format!("missing source: {}", src.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_utils::MockFs;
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
                size_bytes: Some(200),
                size_text: "200B".into(),
                date_text: String::new(),
                attr_text: "-rw-r--r--".into(),
                modified: Some(base + Duration::from_secs(10)),
                mime_type: None,
            },
            FileEntry {
                name: "a".into(),
                ext: "rs".into(),
                path: PathBuf::from("/a.rs"),
                kind: EntryKind::File,
                size_bytes: Some(500),
                size_text: "500B".into(),
                date_text: String::new(),
                attr_text: "-rwxr-xr-x".into(),
                modified: Some(base + Duration::from_secs(30)),
                mime_type: None,
            },
            FileEntry {
                name: "c".into(),
                ext: "md".into(),
                path: PathBuf::from("/c.md"),
                kind: EntryKind::File,
                size_bytes: Some(100),
                size_text: "100B".into(),
                date_text: String::new(),
                attr_text: "-rw-------".into(),
                modified: Some(base + Duration::from_secs(20)),
                mime_type: None,
            },
        ];

        sort_entries_by(
            &mut entries,
            SortSpec {
                key: SortKey::Size,
                order: SortOrder::Asc,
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
            },
        );
        assert_eq!(
            entries[1..].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["c", "b", "a"]
        );
    }
}
