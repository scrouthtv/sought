use serde::{Deserialize, Serialize};
use sought_fs::{FileSystem, LocalFs};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Persisted tab state for a single browsing panel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSession {
    pub active: usize,
    pub tabs: Vec<PathBuf>,
}

/// Persisted session state across both browsing panels.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub left: PanelSession,
    pub right: PanelSession,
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
                tabs: vec![PathBuf::from("/home/user"), PathBuf::from("/home/user/work")],
            },
            right: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/"), PathBuf::from("/tmp")],
            },
        };

        let raw = toml::to_string_pretty(&session).expect("serialize session");
        assert!(raw.contains("[left]"));
        assert!(raw.contains("[right]"));
        let parsed: SessionState = toml::from_str(&raw).expect("parse session");
        assert_eq!(parsed, session);
    }

    #[test]
    fn partial_session_toml_uses_defaults() {
        let parsed: SessionState = toml::from_str("[left]\ntabs = [\"/tmp\"]\n").unwrap();
        assert_eq!(parsed.left.active, 0);
        assert_eq!(parsed.left.tabs, vec![PathBuf::from("/tmp")]);
        assert_eq!(parsed.right.active, 0);
        assert!(parsed.right.tabs.is_empty());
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
                tabs: vec![PathBuf::from("/a"), PathBuf::from("/b")],
            },
            right: PanelSession {
                active: 1,
                tabs: vec![PathBuf::from("/c"), PathBuf::from("/d")],
            },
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
                tabs: vec![PathBuf::from("/one")],
            },
            right: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/two")],
            },
        };
        store.save(&first).expect("save first session");

        let second = SessionState {
            left: PanelSession {
                active: 1,
                tabs: vec![PathBuf::from("/three"), PathBuf::from("/four")],
            },
            right: PanelSession {
                active: 0,
                tabs: vec![PathBuf::from("/five")],
            },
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
