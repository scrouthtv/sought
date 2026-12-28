use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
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
#[derive(Debug, Clone)]
pub struct TomlSessionStore {
    path: PathBuf,
}

impl TomlSessionStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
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
        let content = match fs::read_to_string(&self.path) {
            Ok(content) => content,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(format!(
                    "Failed to read session '{}': {err}",
                    self.path.display()
                ));
            }
        };

        let session: SessionState = toml::from_str(&content)
            .map_err(|err| format!("Failed to parse session '{}': {err}", self.path.display()))?;

        Ok(Some(session))
    }

    fn save(&self, session: &SessionState) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                format!(
                    "Failed to create session directory '{}': {err}",
                    parent.display()
                )
            })?;
        }

        let content = toml::to_string_pretty(session)
            .map_err(|err| format!("Failed to serialize session: {err}"))?;

        crate::atomic_write(&self.path, content.as_bytes())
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
        let temp_dir = std::env::temp_dir().join(format!(
            "sought-session-test-{}",
            std::process::id()
        ));
        let path = temp_dir.join("sought").join("session.toml");
        let _ = fs::remove_dir_all(&temp_dir);

        let store = TomlSessionStore::new(path);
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

        let loaded = store.load().unwrap().expect("session should exist");
        assert_eq!(loaded, session);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn toml_session_store_overwrite_is_clean_and_leaves_no_tmp_files() {
        let temp_dir = std::env::temp_dir().join(format!(
            "sought-session-atomic-test-{}",
            std::process::id()
        ));
        let dir = temp_dir.join("sought");
        let path = dir.join("session.toml");
        let _ = fs::remove_dir_all(&temp_dir);

        let store = TomlSessionStore::new(path);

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

        let loaded = store.load().unwrap().expect("session should exist");
        assert_eq!(loaded, second);

        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read session dir")
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["session.toml".to_string()]);

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
