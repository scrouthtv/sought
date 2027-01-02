use crate::SavedLocation;
use serde::{Deserialize, Serialize};
use sought_fs::{FileSystem, LocalFs, SortKey, SortOrder, SortSpec};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Persisted sort column for a single tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabSortKey {
    #[default]
    Name,
    Ext,
    Size,
    Date,
    Attr,
}

impl From<SortKey> for TabSortKey {
    fn from(key: SortKey) -> Self {
        match key {
            SortKey::Name => Self::Name,
            SortKey::Ext => Self::Ext,
            SortKey::Size => Self::Size,
            SortKey::Date => Self::Date,
            SortKey::Attr => Self::Attr,
        }
    }
}

impl From<TabSortKey> for SortKey {
    fn from(key: TabSortKey) -> Self {
        match key {
            TabSortKey::Name => Self::Name,
            TabSortKey::Ext => Self::Ext,
            TabSortKey::Size => Self::Size,
            TabSortKey::Date => Self::Date,
            TabSortKey::Attr => Self::Attr,
        }
    }
}

/// Persisted sort direction for a single tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabSortOrder {
    #[default]
    Asc,
    Desc,
}

impl From<SortOrder> for TabSortOrder {
    fn from(order: SortOrder) -> Self {
        match order {
            SortOrder::Asc => Self::Asc,
            SortOrder::Desc => Self::Desc,
        }
    }
}

impl From<TabSortOrder> for SortOrder {
    fn from(order: TabSortOrder) -> Self {
        match order {
            TabSortOrder::Asc => Self::Asc,
            TabSortOrder::Desc => Self::Desc,
        }
    }
}

/// Persisted sort column and direction for a single tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSortSession {
    pub key: TabSortKey,
    pub order: TabSortOrder,
}

impl From<SortSpec> for TabSortSession {
    fn from(spec: SortSpec) -> Self {
        Self {
            key: spec.key.into(),
            order: spec.order.into(),
        }
    }
}

/// Persisted back/forward directory history for a single tab.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabHistorySession {
    pub entries: Vec<SavedLocation>,
    pub index: usize,
}

/// Persisted tab state for a single browsing panel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSession {
    pub active: usize,
    pub tabs: Vec<SavedLocation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<TabHistorySession>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<TabSortSession>,
}

/// Maximum number of per-file previewer sessions retained in `session.toml`.
pub const MAX_PREVIEW_SESSIONS: usize = 100;

/// Serializable per-viewer scroll, cursor, selection, and view state.
///
/// Scroll offsets and zoom use integer units (`px` / parts-per-million / permille)
/// so [`SessionState`] keeps deriving `Eq` cleanly across TOML round-trips.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewViewerState {
    pub scroll_x_px: i32,
    pub scroll_y_px: i32,
    pub scroll_rel_ppm: u32,
    pub byte_offset: Option<u64>,
    pub cursor_line: Option<usize>,
    pub cursor_col: Option<usize>,
    pub anchor_line: Option<usize>,
    pub anchor_col: Option<usize>,
    pub hex_cursor: Option<usize>,
    pub hex_anchor: Option<usize>,
    pub hex_ascii_column: Option<bool>,
    pub pdf_page: Option<usize>,
    pub zoom_permille: Option<u32>,
}

/// Persisted previewer session for a single file (active viewer mode + per-mode state).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewFileSession {
    pub path: String,
    pub active_mode: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modes: BTreeMap<String, PreviewViewerState>,
}

/// Persisted session state across both browsing panels.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub left: PanelSession,
    pub right: PanelSession,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub command_history: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_sessions: Vec<PreviewFileSession>,
}

/// Abstract session persistence backend (allows mock stores in unit tests).
pub trait SessionStore: Send + Sync {
    fn load(&self) -> Result<Option<SessionState>, String>;
    fn save(&self, session: &SessionState) -> Result<(), String>;
}

/// No-op fallback store used when no OS config directory is available.
#[derive(Debug, Default)]
pub struct NullSessionStore;

impl SessionStore for NullSessionStore {
    fn load(&self) -> Result<Option<SessionState>, String> {
        Ok(None)
    }

    fn save(&self, _session: &SessionState) -> Result<(), String> {
        Ok(())
    }
}

/// Fully in-memory [`SessionStore`] for hermetic tests and headless rendering.
#[derive(Debug, Clone, Default)]
pub struct MemorySessionStore {
    inner: Arc<Mutex<Option<SessionState>>>,
}

impl MemorySessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_session(session: SessionState) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(session))),
        }
    }

    pub fn current(&self) -> Option<SessionState> {
        self.inner.lock().unwrap().clone()
    }
}

impl SessionStore for MemorySessionStore {
    fn load(&self) -> Result<Option<SessionState>, String> {
        Ok(self.inner.lock().unwrap().clone())
    }

    fn save(&self, session: &SessionState) -> Result<(), String> {
        *self.inner.lock().unwrap() = Some(session.clone());
        Ok(())
    }
}

/// Persistent TOML session store located at `<config_dir>/sought/session.toml`.
#[derive(Clone)]
pub struct TomlSessionStore {
    path: PathBuf,
    fs: Arc<dyn FileSystem>,
}

impl fmt::Debug for TomlSessionStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TomlSessionStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl TomlSessionStore {
    pub fn new(path: PathBuf) -> Self {
        Self::with_fs(path, Arc::new(LocalFs))
    }

    pub fn with_fs(path: PathBuf, fs: Arc<dyn FileSystem>) -> Self {
        Self { path, fs }
    }

    /// Resolve the default cross-platform session path alongside `config.toml`:
    /// - Linux: `$XDG_CONFIG_HOME/sought/session.toml` (`~/.config/sought/session.toml`)
    /// - macOS: `~/Library/Application Support/sought/session.toml`
    /// - Windows: `%APPDATA%\sought\session.toml`
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("sought").join("session.toml"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl SessionStore for TomlSessionStore {
    fn load(&self) -> Result<Option<SessionState>, String> {
        let Some(content) = crate::read_to_string_opt(self.fs.as_ref(), &self.path)? else {
            return Ok(None);
        };

        let session: SessionState = toml::from_str(&content)
            .map_err(|err| format!("Failed to parse session '{}': {err}", self.path.display()))?;

        Ok(Some(session))
    }

    fn save(&self, session: &SessionState) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            crate::ensure_parent_dirs(self.fs.as_ref(), parent).map_err(|err| {
                format!(
                    "Failed to create session directory '{}': {err}",
                    parent.display()
                )
            })?;
        }

        let content = toml::to_string_pretty(session)
            .map_err(|err| format!("Failed to serialize session: {err}"))?;

        crate::atomic_write(self.fs.as_ref(), &self.path, content.as_bytes())
            .map_err(|err| format!("Failed to write session '{}': {err}", self.path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_session_toml() {
        let session = SessionState {
            left: PanelSession {
                active: 1,
                tabs: vec![PathBuf::from("/home/user").into(), PathBuf::from("/home/user/work").into()],
                locked: vec![0],
                history: vec![
                    TabHistorySession {
                        entries: vec![PathBuf::from("/").into(), PathBuf::from("/home/user").into()],
                        index: 1,
                    },
                    TabHistorySession {
                        entries: vec![
                            PathBuf::from("/home/user").into(),
                            PathBuf::from("/home/user/work").into(),
                            PathBuf::from("/home/user/docs").into(),
                        ],
                        index: 1,
                    },
                ],
                sort: vec![
                    TabSortSession {
                        key: TabSortKey::Name,
                        order: TabSortOrder::Asc,
                    },
                    TabSortSession {
                        key: TabSortKey::Size,
                        order: TabSortOrder::Desc,
                    },
                ],
            },
            right: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/").into(), PathBuf::from("/tmp").into()],
                locked: Vec::new(),
                history: Vec::new(),
                sort: Vec::new(),
            },
            command_history: vec!["cd ..".into(), "touch test.txt".into()],
            preview_sessions: Vec::new(),
        };

        let raw = toml::to_string_pretty(&session).expect("serialize session");
        assert!(raw.contains("[left]"));
        assert!(raw.contains("[right]"));
        assert!(raw.contains("locked = [0]"));
        assert!(raw.contains("[[left.history]]"));
        assert!(raw.contains("[[left.sort]]"));
        assert!(raw.contains("command_history = ["));
        let parsed: SessionState = toml::from_str(&raw).expect("parse session");
        assert_eq!(parsed, session);
    }

    #[test]
    fn partial_session_toml_uses_defaults() {
        let parsed: SessionState = toml::from_str("[left]\ntabs = [\"/tmp\"]\n").unwrap();
        assert_eq!(parsed.left.active, 0);
        assert_eq!(parsed.left.tabs, vec![SavedLocation::local(Path::new("/tmp"))]);
        assert!(parsed.left.locked.is_empty());
        assert!(parsed.left.history.is_empty());
        assert!(parsed.left.sort.is_empty());
        assert_eq!(parsed.right.active, 0);
        assert!(parsed.right.tabs.is_empty());
        assert!(parsed.right.locked.is_empty());
        assert!(parsed.right.history.is_empty());
        assert!(parsed.right.sort.is_empty());
        assert!(parsed.command_history.is_empty());
    }

    #[test]
    fn toml_session_store_write_and_reload() {
        let mock_fs = Arc::new(sought_fs::MockFs::new(true));
        let path = PathBuf::from("/mock/sought/session.toml");

        let store = TomlSessionStore::with_fs(path.clone(), mock_fs.clone());
        assert!(store.load().unwrap().is_none());

        let session = SessionState {
            left: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/a").into(), PathBuf::from("/b").into()],
                locked: vec![1],
                history: vec![
                    TabHistorySession {
                        entries: vec![PathBuf::from("/").into(), PathBuf::from("/a").into()],
                        index: 1,
                    },
                    TabHistorySession {
                        entries: vec![PathBuf::from("/b").into()],
                        index: 0,
                    },
                ],
                sort: vec![
                    TabSortSession {
                        key: TabSortKey::Date,
                        order: TabSortOrder::Desc,
                    },
                    TabSortSession::default(),
                ],
            },
            right: PanelSession {
                active: 1,
                tabs: vec![PathBuf::from("/c").into(), PathBuf::from("/d").into()],
                locked: Vec::new(),
                history: Vec::new(),
                sort: Vec::new(),
            },
            command_history: vec!["pwd".into(), "wc -l budget-2026.csv".into()],
            preview_sessions: Vec::new(),
        };
        store.save(&session).expect("save session");

        let raw = mock_fs
            .read_file_bytes(&path)
            .expect("session bytes should exist in mock fs");
        let parsed: SessionState =
            toml::from_str(&String::from_utf8(raw).unwrap()).expect("valid session toml");
        assert_eq!(parsed, session);

        let loaded = store.load().unwrap().expect("session should exist");
        assert_eq!(loaded, session);
    }

    #[test]
    fn toml_session_store_overwrite_is_clean_and_leaves_no_tmp_files() {
        let mock_fs = Arc::new(sought_fs::MockFs::new(true));
        let dir = PathBuf::from("/mock/sought");
        let path = dir.join("session.toml");

        let store = TomlSessionStore::with_fs(path.clone(), mock_fs.clone());

        let first = SessionState {
            left: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/one").into()],
                locked: Vec::new(),
                history: Vec::new(),
                sort: Vec::new(),
            },
            right: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/two").into()],
                locked: Vec::new(),
                history: Vec::new(),
                sort: Vec::new(),
            },
            command_history: Vec::new(),
            preview_sessions: Vec::new(),
        };
        store.save(&first).expect("save first session");

        let second = SessionState {
            left: PanelSession {
                active: 1,
                tabs: vec![PathBuf::from("/three").into(), PathBuf::from("/four").into()],
                locked: vec![0],
                history: vec![
                    TabHistorySession {
                        entries: vec![PathBuf::from("/three").into()],
                        index: 0,
                    },
                    TabHistorySession {
                        entries: vec![PathBuf::from("/three").into(), PathBuf::from("/four").into()],
                        index: 1,
                    },
                ],
                sort: vec![
                    TabSortSession {
                        key: TabSortKey::Ext,
                        order: TabSortOrder::Asc,
                    },
                    TabSortSession {
                        key: TabSortKey::Attr,
                        order: TabSortOrder::Desc,
                    },
                ],
            },
            right: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/five").into()],
                locked: Vec::new(),
                history: Vec::new(),
                sort: Vec::new(),
            },
            command_history: vec!["wget example.com".into()],
            preview_sessions: vec![PreviewFileSession {
                path: "/home/user/notes.md".to_string(),
                active_mode: "Code".to_string(),
                modes: BTreeMap::from([(
                    "Markdown".to_string(),
                    PreviewViewerState {
                        scroll_y_px: 120,
                        cursor_line: Some(3),
                        cursor_col: Some(5),
                        anchor_line: Some(3),
                        anchor_col: Some(1),
                        ..Default::default()
                    },
                )]),
            }],
        };
        store.save(&second).expect("overwrite session");

        let raw = mock_fs
            .read_file_bytes(&path)
            .expect("overwritten session bytes should exist in mock fs");
        let parsed: SessionState =
            toml::from_str(&String::from_utf8(raw).unwrap()).expect("valid session toml");
        assert_eq!(parsed, second);

        let loaded = store.load().unwrap().expect("session should exist");
        assert_eq!(loaded, second);

        let entries: Vec<_> = mock_fs
            .read_directory(&dir)
            .expect("read mock session dir")
            .into_iter()
            .filter(|e| e.kind != sought_fs::EntryKind::Parent)
            .map(|e| e.display_file_name())
            .collect();
        assert_eq!(entries, vec!["session.toml".to_string()]);
    }
}
