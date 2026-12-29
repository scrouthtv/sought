use crate::{
    disambiguate_labels, format_drive_label, home_drive_entry, sort_drives, DriveChangeEvent,
    DriveId, DriveInfo, DriveKind, DriveListOptions, DriveManager, DriveState, DriveTarget,
    DriveWatcher,
};
use notify::{Event, RecursiveMode, Watcher};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemDriveManager;

impl SystemDriveManager {
    pub fn new() -> Self {
        Self
    }
}

struct MacDriveWatcher {
    _watcher: notify::RecommendedWatcher,
}

impl DriveWatcher for MacDriveWatcher {}

fn statvfs_space(path: &Path) -> (Option<u64>, Option<u64>) {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (None, None);
    };
    let mut buf = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return (None, None);
    }
    let stat = unsafe { buf.assume_init() };
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    let avail = (stat.f_bavail as u64).saturating_mul(frsize);
    (Some(total), Some(avail))
}

fn is_system_helper_volume(name: &str) -> bool {
    matches!(
        name,
        "Preboot" | "VM" | "Recovery" | "Update" | "Hardware" | "xART" | "iSCPreboot"
    )
}

impl DriveManager for SystemDriveManager {
    fn list_drives(&self, opts: &DriveListOptions) -> Result<Vec<DriveInfo>, String> {
        let mut out = Vec::new();
        if opts.show_home
            && let Some(home) = home_drive_entry()
            && !home.is_hidden_by(&opts.hidden_mounts)
        {
            out.push(home);
        }

        // Root volume
        let root = PathBuf::from("/");
        let (total, avail) = statvfs_space(&root);
        let root_info = DriveInfo {
            id: DriveId("/".to_string()),
            label: "/".to_string(),
            volume_label: None,
            kind: DriveKind::Internal,
            state: DriveState::Mounted {
                mount_point: root.clone(),
            },
            target: Some(DriveTarget::Local(root)),
            device: None,
            fs_type: None,
            total_bytes: total,
            available_bytes: avail,
            is_removable: false,
            can_mount: false,
            can_unmount: false,
            can_eject: false,
            hint_ignore: false,
        };
        if !root_info.is_hidden_by(&opts.hidden_mounts) {
            out.push(root_info);
        }

        // Mounted volumes under /Volumes
        if let Ok(read_dir) = std::fs::read_dir("/Volumes") {
            for entry in read_dir.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                let hint_ignore = is_system_helper_volume(&name);
                if hint_ignore && !opts.show_ignored {
                    continue;
                }
                if std::fs::symlink_metadata(&path)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
                {
                    continue;
                }
                let (total_bytes, available_bytes) = statvfs_space(&path);
                let label = format_drive_label(
                    DriveKind::Removable,
                    Some(&path),
                    Some(&name),
                    None,
                    total_bytes,
                );
                let info = DriveInfo {
                    id: DriveId(path.to_string_lossy().into_owned()),
                    label,
                    volume_label: Some(name),
                    kind: DriveKind::Removable,
                    state: DriveState::Mounted {
                        mount_point: path.clone(),
                    },
                    target: Some(DriveTarget::Local(path)),
                    device: None,
                    fs_type: None,
                    total_bytes,
                    available_bytes,
                    is_removable: true,
                    can_mount: false,
                    can_unmount: true,
                    can_eject: true,
                    hint_ignore,
                };
                if !info.is_hidden_by(&opts.hidden_mounts) {
                    out.push(info);
                }
            }
        }

        disambiguate_labels(&mut out);
        sort_drives(&mut out);
        Ok(out)
    }

    fn mount(&self, id: &DriveId) -> Result<PathBuf, String> {
        let output = Command::new("diskutil")
            .args(["mount", &id.0])
            .output()
            .map_err(|e| format!("diskutil mount failed: {e}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
        Ok(PathBuf::from(&id.0))
    }

    fn unmount(&self, id: &DriveId) -> Result<(), String> {
        let output = Command::new("diskutil")
            .args(["unmount", &id.0])
            .output()
            .map_err(|e| format!("diskutil unmount failed: {e}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
        Ok(())
    }

    fn eject(&self, id: &DriveId) -> Result<(), String> {
        let output = Command::new("diskutil")
            .args(["eject", &id.0])
            .output()
            .map_err(|e| format!("diskutil eject failed: {e}"))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
        Ok(())
    }

    fn watch(
        &self,
        on_change: Box<dyn Fn(DriveChangeEvent) + Send + Sync>,
    ) -> Result<Option<Box<dyn DriveWatcher>>, String> {
        let mut watcher =
            notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
                if res.is_ok() {
                    on_change(DriveChangeEvent::Changed);
                }
            })
            .map_err(|e| format!("Failed to create /Volumes watcher: {e}"))?;

        watcher
            .watch(Path::new("/Volumes"), RecursiveMode::NonRecursive)
            .map_err(|e| format!("Failed to watch /Volumes: {e}"))?;

        Ok(Some(Box::new(MacDriveWatcher { _watcher: watcher })))
    }
}
