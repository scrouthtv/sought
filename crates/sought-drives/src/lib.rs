pub mod label;
pub mod mock;
pub mod platform;

pub use label::{disambiguate_labels, format_drive_label, format_drive_tooltip, is_uuid_like};
pub use mock::MockDriveManager;
pub use platform::SystemDriveManager;

use std::path::PathBuf;

/// Stable opaque identifier for a drive or shortcut (UDisks2 object path, mountpoint,
/// Windows drive/volume ID, macOS BSD name, or `"home"`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DriveId(pub String);

impl DriveId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Visual and functional classification of a drive button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DriveKind {
    Home,
    Internal,
    Removable,
    Optical,
    Network,
    Remote,
    Virtual,
}

/// Whether a drive is currently mounted in the OS namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveState {
    Mounted { mount_point: PathBuf },
    Unmounted,
}

impl DriveState {
    pub fn is_mounted(&self) -> bool {
        matches!(self, Self::Mounted { .. })
    }

    pub fn mount_point(&self) -> Option<&PathBuf> {
        match self {
            Self::Mounted { mount_point } => Some(mount_point),
            Self::Unmounted => None,
        }
    }
}

/// Navigation target when activating a mounted drive.
/// Extensible for future `sought-remote` backends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveTarget {
    Local(PathBuf),
    Remote { root: sought_config::SavedRoot, display_host: String },
}

/// Metadata describing a single drive or shortcut button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    pub id: DriveId,
    pub label: String,
    pub volume_label: Option<String>,
    pub kind: DriveKind,
    pub state: DriveState,
    pub target: Option<DriveTarget>,
    pub device: Option<String>,
    pub fs_type: Option<String>,
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
    pub is_removable: bool,
    pub can_mount: bool,
    pub can_unmount: bool,
    pub can_eject: bool,
    pub hint_ignore: bool,
}

impl DriveInfo {
    /// Returns the local mount path if this drive is mounted locally.
    pub fn local_mount_point(&self) -> Option<&PathBuf> {
        match (&self.state, &self.target) {
            (DriveState::Mounted { mount_point }, Some(DriveTarget::Local(_))) => Some(mount_point),
            (DriveState::Mounted { mount_point }, None) => Some(mount_point),
            _ => None,
        }
    }

    /// Returns `true` if this drive is hidden by any of the configured `hidden_mounts` entries.
    pub fn is_hidden_by(&self, hidden_mounts: &[String]) -> bool {
        if hidden_mounts.is_empty() {
            return false;
        }
        let mount_str = self
            .state
            .mount_point()
            .map(|p| p.to_string_lossy().into_owned());
        hidden_mounts.iter().any(|pattern| {
            let trimmed = pattern.trim();
            if trimmed.is_empty() {
                return false;
            }
            if trimmed == self.id.0 {
                return true;
            }
            if let Some(ref mp) = mount_str
                && (mp == trimmed || mp.eq_ignore_ascii_case(trimmed))
            {
                return true;
            }
            if let Some(ref dev) = self.device
                && dev == trimmed
            {
                return true;
            }
            false
        })
    }
}

/// Filter options passed to [`DriveManager::list_drives`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveListOptions {
    pub show_unmounted: bool,
    pub show_home: bool,
    pub show_ignored: bool,
    pub hidden_mounts: Vec<String>,
}

impl Default for DriveListOptions {
    fn default() -> Self {
        Self {
            show_unmounted: true,
            show_home: true,
            show_ignored: false,
            hidden_mounts: Vec::new(),
        }
    }
}

/// Notification emitted when drives are added, removed, mounted, or unmounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveChangeEvent {
    Changed,
}

/// RAII handle for an active drive hotplug watcher.
/// Dropping the handle stops the background listener thread cleanly.
pub trait DriveWatcher: Send + Sync {}

/// Toolkit-agnostic interface for discovering, mounting, unmounting, ejecting,
/// and watching drives across platforms (or via [`MockDriveManager`] in tests).
pub trait DriveManager: Send + Sync {
    fn list_drives(&self, opts: &DriveListOptions) -> Result<Vec<DriveInfo>, String>;
    fn mount(&self, id: &DriveId) -> Result<PathBuf, String>;
    fn unmount(&self, id: &DriveId) -> Result<(), String>;
    fn eject(&self, id: &DriveId) -> Result<(), String>;
    fn watch(
        &self,
        on_change: Box<dyn Fn(DriveChangeEvent) + Send + Sync>,
    ) -> Result<Option<Box<dyn DriveWatcher>>, String>;
}

/// Build the synthetic `Home` shortcut entry using the user's home directory, if known.
pub fn home_drive_entry() -> Option<DriveInfo> {
    let home = dirs::home_dir()?;
    Some(DriveInfo {
        id: DriveId("home".to_string()),
        label: "Home".to_string(),
        volume_label: None,
        kind: DriveKind::Home,
        state: DriveState::Mounted {
            mount_point: home.clone(),
        },
        target: Some(DriveTarget::Local(home)),
        device: None,
        fs_type: None,
        total_bytes: None,
        available_bytes: None,
        is_removable: false,
        can_mount: false,
        can_unmount: false,
        can_eject: false,
        hint_ignore: false,
    })
}

/// Sort drives in a predictable order: `Home` first, then root/internal mounted,
/// removable/optical mounted, network/remote mounted, virtual, and unmounted last.
pub fn sort_drives(drives: &mut [DriveInfo]) {
    drives.sort_by(|a, b| {
        drive_sort_rank(a)
            .cmp(&drive_sort_rank(b))
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            .then_with(|| a.id.0.cmp(&b.id.0))
    });
}

fn drive_sort_rank(d: &DriveInfo) -> (u8, u8) {
    let mounted_rank = if d.state.is_mounted() { 0 } else { 1 };
    let kind_rank = match d.kind {
        DriveKind::Home => 0,
        DriveKind::Internal => {
            if d.state.mount_point().is_some_and(|p| p.to_string_lossy() == "/") {
                1
            } else {
                2
            }
        }
        DriveKind::Removable => 3,
        DriveKind::Optical => 4,
        DriveKind::Network => 5,
        DriveKind::Remote => 6,
        DriveKind::Virtual => 7,
    };
    (mounted_rank, kind_rank)
}
