use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::{Path, PathBuf};

const LOCATION_VERSION: u32 = 1;

/// A session locator contains provider references and path data, never live handles or grants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedLocation {
    Local(NativePath),
    Mounted {
        root: SavedRoot,
        layers: Vec<SavedLayer>,
        path: SavedPath,
    },
    /// Preserves the one unavailable slot even when a record cannot be interpreted here.
    Unavailable(UnavailableLocation),
}

/// Preserves a future record for migration without making it resolvable on this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnavailableLocation {
    pub version: Option<u32>,
    future_record: Option<Box<str>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SavedRoot {
    Local {
        path: NativePath,
    },
    Remote {
        provider: String,
        connection_id: String,
    },
    Device {
        provider: String,
        device_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedLayer {
    pub provider: String,
    pub source: SavedPath,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<Vec<u8>>,
}

/// Components are provider-specific bytes. A slash or backslash is data here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SavedPath {
    pub components: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "encoding",
    content = "units",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum NativePath {
    Text(String),
    UnixBytes(Vec<u8>),
    WindowsWide(Vec<u16>),
}

impl NativePath {
    pub fn from_path(path: &Path) -> Self {
        if let Some(text) = path.to_str() {
            return Self::Text(text.to_owned());
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self::UnixBytes(path.as_os_str().as_bytes().to_vec())
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            Self::WindowsWide(path.as_os_str().encode_wide().collect())
        }
        #[cfg(not(any(unix, windows)))]
        Self::Text(path.to_string_lossy().into_owned())
    }

    pub fn to_path(&self) -> Option<PathBuf> {
        match self {
            Self::Text(text) if !text.is_empty() && !text.contains('\0') => Some(text.into()),
            #[cfg(unix)]
            Self::UnixBytes(bytes) if !bytes.is_empty() && !bytes.contains(&0) => {
                use std::os::unix::ffi::OsStringExt;
                Some(std::ffi::OsString::from_vec(bytes.clone()).into())
            }
            #[cfg(windows)]
            Self::WindowsWide(units) if !units.is_empty() && !units.contains(&0) => {
                use std::os::windows::ffi::OsStringExt;
                Some(std::ffi::OsString::from_wide(units).into())
            }
            _ => None,
        }
    }
}

impl From<PathBuf> for SavedLocation {
    fn from(path: PathBuf) -> Self {
        Self::local(&path)
    }
}

impl SavedLocation {
    pub fn local(path: &Path) -> Self {
        Self::Local(NativePath::from_path(path))
    }

    pub fn local_path(&self) -> Option<PathBuf> {
        match self {
            Self::Local(path) => path.to_path(),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Record {
    Local {
        version: u32,
        path: NativePath,
    },
    Mounted {
        version: u32,
        root: SavedRoot,
        layers: Vec<SavedLayer>,
        path: SavedPath,
    },
    Unavailable {
        version: u32,
    },
}

impl Serialize for SavedLocation {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let version = LOCATION_VERSION;
        match self {
            Self::Local(NativePath::Text(path)) => serializer.serialize_str(path),
            Self::Local(path) => Record::Local {
                version,
                path: path.clone(),
            }
            .serialize(serializer),
            Self::Mounted { root, layers, path } => Record::Mounted {
                version,
                root: root.clone(),
                layers: layers.clone(),
                path: path.clone(),
            }
            .serialize(serializer),
            Self::Unavailable(unavailable) => {
                if let Some(record) = &unavailable.future_record {
                    let table: toml::Table =
                        toml::from_str(record).map_err(serde::ser::Error::custom)?;
                    return table.serialize(serializer);
                }
                Record::Unavailable {
                    version: unavailable.version.unwrap_or_default(),
                }
                .serialize(serializer)
            }
        }
    }
}

impl<'de> Deserialize<'de> for SavedLocation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = toml::Value::deserialize(deserializer)?;
        if let Some(text) = value.as_str() {
            return Ok(Self::Local(NativePath::Text(text.to_owned())));
        }
        let version = value
            .get("version")
            .and_then(toml::Value::as_integer)
            .and_then(|version| u32::try_from(version).ok());
        let unavailable = |version, future_record| {
            Self::Unavailable(UnavailableLocation {
                version,
                future_record,
            })
        };
        if version != Some(LOCATION_VERSION) {
            let future_record = if version.is_some_and(|version| version > LOCATION_VERSION) {
                value
                    .as_table()
                    .and_then(|table| toml::to_string(table).ok())
                    .map(String::into_boxed_str)
            } else {
                None
            };
            return Ok(unavailable(
                version.filter(|version| *version != 0),
                future_record,
            ));
        }
        match value.try_into::<Record>() {
            Ok(Record::Local { path, .. }) => Ok(Self::Local(path)),
            Ok(Record::Mounted {
                root, layers, path, ..
            }) => Ok(Self::Mounted { root, layers, path }),
            _ => Ok(unavailable(version, None)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemorySessionStore, SessionState, SessionStore};

    #[test]
    fn legacy_nested_and_unavailable_records_keep_their_slots() {
        let mut session: SessionState = toml::from_str(
            r#"[left]
active = 2
locked = [1]
tabs = ["/local", { kind = "mounted", version = 99, extra_locator = "future-id" }, "/other"]
"#,
        )
        .unwrap();
        let same_name = SavedPath {
            components: vec![b"same:/@\\name.zip".to_vec()],
        };
        let nested = SavedLocation::Mounted {
            root: SavedRoot::Remote {
                provider: "sftp".into(),
                connection_id: "saved-connection".into(),
            },
            layers: [1, 2]
                .map(|id| SavedLayer {
                    provider: "zip".into(),
                    source: same_name.clone(),
                    entry_id: Some(vec![id]),
                })
                .to_vec(),
            path: SavedPath::default(),
        };
        session.left.tabs.insert(2, nested.clone());
        session.left.history.push(crate::TabHistorySession {
            entries: vec![session.left.tabs[0].clone(), nested],
            index: 1,
        });

        let output = toml::to_string_pretty(&session).unwrap();
        for field in ["password", "auth_token", "grant", "mount_id"] {
            assert!(!output.contains(field), "{output}");
        }
        assert!(output.contains("future-id"));
        let restored: SessionState = toml::from_str(&output).unwrap();
        assert_eq!(restored, session);
        assert!(restored.left.tabs[1].local_path().is_none());
        let store = MemorySessionStore::with_session(restored);
        assert_eq!(store.load().unwrap(), Some(session));
    }

    #[cfg(unix)]
    #[test]
    fn unix_paths_round_trip_without_utf8_decoding() {
        use std::os::unix::ffi::OsStringExt;
        let path = PathBuf::from(std::ffi::OsString::from_vec(b"/tmp/name-\xff".to_vec()));
        let mut session = SessionState::default();
        session.left.tabs.push(SavedLocation::local(&path));
        let output = toml::to_string(&session).unwrap();
        let restored: SessionState = toml::from_str(&output).unwrap();
        assert_eq!(restored.left.tabs[0].local_path(), Some(path));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_round_trip_unpaired_surrogates() {
        use std::os::windows::ffi::OsStringExt;
        let mut units: Vec<u16> = r"\\server\share\".encode_utf16().collect();
        units.push(0xd800);
        let path = PathBuf::from(std::ffi::OsString::from_wide(&units));
        let mut session = SessionState::default();
        session.left.tabs.push(SavedLocation::local(&path));
        let output = toml::to_string(&session).unwrap();
        let restored: SessionState = toml::from_str(&output).unwrap();
        assert_eq!(restored.left.tabs[0].local_path(), Some(path));
    }
}
