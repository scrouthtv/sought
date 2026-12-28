pub mod format;
pub mod local;

pub use format::{format_attr, format_relative_date, format_size, split_name_ext};
pub use local::LocalFs;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Parent,
    Dir,
    File,
    SymlinkDir,
    SymlinkFile,
}

impl EntryKind {
    pub fn is_dir_like(self) -> bool {
        matches!(self, Self::Parent | Self::Dir | Self::SymlinkDir)
    }
}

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
}

impl FileEntry {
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
        }
    }
}

pub trait FileSystem {
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, String>;
}

/// Sort entries: `..` first, then folders, then files.
/// Within each group, sort case-insensitively by full file name (hidden files mixed with normal files).
pub fn sort_entries(entries: &mut [FileEntry]) {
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
        na.to_lowercase()
            .cmp(&nb.to_lowercase())
            .then_with(|| na.cmp(&nb))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct MockFs {
        dirs: HashMap<PathBuf, Vec<FileEntry>>,
    }

    impl FileSystem for MockFs {
        fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, String> {
            let mut entries = self
                .dirs
                .get(path)
                .cloned()
                .ok_or_else(|| format!("not found: {}", path.display()))?;
            sort_entries(&mut entries);
            Ok(entries)
        }
    }

    fn make_entry(name: &str, kind: EntryKind) -> FileEntry {
        let (stem, ext) = split_name_ext(name, kind.is_dir_like());
        FileEntry {
            name: stem,
            ext,
            path: PathBuf::from(format!("/mock/{name}")),
            kind,
            size_bytes: None,
            size_text: String::new(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
        }
    }

    #[test]
    fn mock_fs_sorts_parent_dirs_and_files_with_hidden_mixed() {
        let mut dirs = HashMap::new();
        dirs.insert(
            PathBuf::from("/mock"),
            vec![
                make_entry("zebra.txt", EntryKind::File),
                make_entry(".bashrc", EntryKind::File),
                make_entry("alpha.rs", EntryKind::File),
                make_entry("src", EntryKind::Dir),
                make_entry(".config", EntryKind::Dir),
                make_entry("Docs", EntryKind::Dir),
                FileEntry::parent(PathBuf::from("/")),
            ],
        );

        let fs = MockFs { dirs };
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
        let fs = MockFs {
            dirs: HashMap::new(),
        };
        assert!(fs.read_directory(Path::new("/missing")).is_err());
    }
}
