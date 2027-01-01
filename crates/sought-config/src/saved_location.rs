use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::{Path, PathBuf};

const LOCATION_VERSION: u32 = 1;
const TRANSFORM_LOCATION_VERSION: u32 = 2;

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
    // Canonical TOML keeps future records lossless while allowing structural Eq.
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transforms: Vec<String>,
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
    fn is_valid(&self) -> bool {
        match self {
            Self::Text(text) => !text.is_empty() && !text.contains('\0'),
            Self::UnixBytes(bytes) => !bytes.is_empty() && !bytes.contains(&0),
            Self::WindowsWide(units) => !units.is_empty() && !units.contains(&0),
        }
    }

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
        if !self.is_valid() {
            return None;
        }
        match self {
            Self::Text(text) => Some(text.into()),
            #[cfg(unix)]
            Self::UnixBytes(bytes) => {
                use std::os::unix::ffi::OsStringExt;
                Some(std::ffi::OsString::from_vec(bytes.clone()).into())
            }
            #[cfg(windows)]
            Self::WindowsWide(units) => {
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

fn valid_reference(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

impl SavedRoot {
    fn is_valid(&self) -> bool {
        match self {
            Self::Local { path } => path.is_valid(),
            Self::Remote {
                provider,
                connection_id,
            } => valid_reference(provider) && valid_reference(connection_id),
            Self::Device {
                provider,
                device_id,
            } => valid_reference(provider) && valid_reference(device_id),
        }
    }
}

impl SavedPath {
    fn is_valid(&self) -> bool {
        self.components
            .iter()
            .all(|component| !component.is_empty())
    }
}

impl SavedLayer {
    fn is_valid(&self) -> bool {
        valid_reference(&self.provider)
            && self
                .transforms
                .iter()
                .all(|provider| valid_reference(provider))
            && !self.source.components.is_empty()
            && self.source.is_valid()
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
                version: if layers.iter().any(|layer| !layer.transforms.is_empty()) {
                    TRANSFORM_LOCATION_VERSION
                } else {
                    version
                },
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
        if let Some(text) = value.as_str() {
            let path = NativePath::Text(text.to_owned());
            return Ok(if path.is_valid() {
                Self::Local(path)
            } else {
                unavailable(None, None)
            });
        }
        if !matches!(version, Some(LOCATION_VERSION | TRANSFORM_LOCATION_VERSION)) {
            let future_record =
                if version.is_some_and(|version| version > TRANSFORM_LOCATION_VERSION) {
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
            Ok(Record::Local { path, .. })
                if version == Some(LOCATION_VERSION) && path.is_valid() =>
            {
                Ok(Self::Local(path))
            }
            Ok(Record::Mounted {
                root, layers, path, ..
            }) if root.is_valid()
                && path.is_valid()
                && layers.iter().all(SavedLayer::is_valid)
                && (version == Some(TRANSFORM_LOCATION_VERSION)
                    || layers.iter().all(|layer| layer.transforms.is_empty())) =>
            {
                Ok(Self::Mounted { root, layers, path })
            }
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
            components: vec![b"same:/@\\name-\xff.zip".to_vec()],
        };
        let nested = SavedLocation::Mounted {
            root: SavedRoot::Remote {
                provider: "sftp".into(),
                connection_id: "saved-connection".into(),
            },
            layers: [1, 2]
                .map(|id| SavedLayer {
                    provider: "zip".into(),
                    transforms: vec!["test-transform".into()],
                    source: same_name.clone(),
                    entry_id: Some(vec![id, 0xff]),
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
        assert!(output.contains("version = 2"));
        let restored: SessionState = toml::from_str(&output).unwrap();
        assert_eq!(restored, session);
        assert!(restored.left.tabs[1].local_path().is_none());
        let store = MemorySessionStore::with_session(restored);
        assert_eq!(store.load().unwrap(), Some(session));
    }

    #[test]
    fn only_mounted_transform_records_use_version_two() {
        let mut session = SessionState::default();
        let mut location = SavedLocation::Mounted {
            root: SavedRoot::Remote {
                provider: "sftp".into(),
                connection_id: "fixture".into(),
            },
            layers: vec![SavedLayer {
                provider: "zip".into(),
                transforms: vec![],
                source: SavedPath {
                    components: vec![b"archive".to_vec()],
                },
                entry_id: None,
            }],
            path: SavedPath::default(),
        };
        session.left.tabs = vec![location.clone()];
        let legacy = toml::to_string(&session).unwrap();
        assert!(legacy.contains("version = 1"));
        assert_eq!(toml::from_str::<SessionState>(&legacy).unwrap(), session);

        let SavedLocation::Mounted { layers, .. } = &mut location else {
            unreachable!()
        };
        layers[0].transforms.push("fixture-transform".into());
        session.left.tabs = vec![location];
        let pipeline = toml::to_string(&session).unwrap();
        assert!(pipeline.contains("version = 2"));
        for malformed in [
            pipeline.replace("version = 2", "version = 1"),
            pipeline.replace("fixture-transform", ""),
            r#"[left]
tabs = [{ version = 2, kind = "local", path = { encoding = "text", units = "/tmp" } }]
"#
            .into(),
        ] {
            let restored: SessionState = toml::from_str(&malformed).unwrap();
            assert!(matches!(
                restored.left.tabs[0],
                SavedLocation::Unavailable(_)
            ));
        }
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

#[cfg(test)]
mod validation_tests {
    use super::*;
    use crate::SessionState;

    #[test]
    fn invalid_records_keep_their_slots_between_valid_tabs() {
        let session: SessionState = toml::from_str(r#"
[left]
active = 2
tabs = [
  "/first",
  "",
  "a\u0000b",
  42,
  { kind = "local", version = 1, path = { encoding = "unix_bytes", units = [0] } },
  { kind = "local", version = 1, path = { encoding = "text", units = "/no" }, extra = true },
  { kind = "mounted", version = 1, root = { kind = "remote", provider = "", connection_id = "ref" }, layers = [], path = {} },
  { kind = "mounted", version = 1, root = { kind = "device", provider = "mtp", device_id = "" }, layers = [], path = {} },
  { kind = "mounted", version = 1, root = { kind = "local", path = { encoding = "text", units = "" } }, layers = [], path = {} },
  { kind = "mounted", version = 1, root = { kind = "remote", provider = "sftp", connection_id = "ref" }, layers = [{ provider = "zip", source = {} }], path = {} },
  { kind = "mounted", version = 1, root = { kind = "device", provider = "mtp", device_id = "device" } },
  "/last",
]
"#).unwrap();
        assert_eq!(session.left.active, 2);
        let tabs = &session.left.tabs;
        assert_eq!(tabs.first().unwrap().local_path(), Some("/first".into()));
        assert_eq!(tabs.last().unwrap().local_path(), Some("/last".into()));
        assert!(
            tabs[1..tabs.len() - 1]
                .iter()
                .all(|tab| matches!(tab, SavedLocation::Unavailable(_)))
        );
        let written = toml::to_string(&session).unwrap();
        assert_eq!(toml::from_str::<SessionState>(&written).unwrap(), session);
    }

    #[test]
    fn foreign_encodings_and_windows_prefixes_survive_any_host() {
        let mut session = SessionState::default();
        for path in [r"C:\", r"\\?\C:\non-standard", r"\\server\share\"] {
            let mut wide: Vec<u16> = path.encode_utf16().collect();
            wide.push(0xd800);
            session
                .left
                .tabs
                .push(SavedLocation::Local(NativePath::WindowsWide(wide)));
        }
        session
            .left
            .tabs
            .push(SavedLocation::Local(NativePath::UnixBytes(vec![
                b'/', 0x80,
            ])));
        let output = toml::to_string(&session).unwrap();
        let reread: SessionState = toml::from_str(&output).unwrap();
        assert_eq!(reread, session);

        #[cfg(not(windows))]
        assert!(
            reread.left.tabs[..3]
                .iter()
                .all(|tab| tab.local_path().is_none())
        );
        #[cfg(not(unix))]
        assert!(reread.left.tabs[3].local_path().is_none());
    }
}
