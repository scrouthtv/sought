use crate::{
    disambiguate_labels, sort_drives, DriveChangeEvent, DriveId, DriveInfo, DriveListOptions,
    DriveManager, DriveState, DriveTarget, DriveWatcher,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type ChangeCallback = Arc<dyn Fn(DriveChangeEvent) + Send + Sync>;

struct MockState {
    drives: Vec<DriveInfo>,
    calls: Vec<String>,
    mount_target: Option<PathBuf>,
    next_error: Option<String>,
    watchers: Vec<ChangeCallback>,
}

struct MockWatcher;
impl DriveWatcher for MockWatcher {}

/// In-memory, thread-safe [`DriveManager`] for hermetic unit/E2E tests and screenshot generation.
#[derive(Clone)]
pub struct MockDriveManager {
    inner: Arc<Mutex<MockState>>,
}

impl Default for MockDriveManager {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl MockDriveManager {
    pub fn new(drives: Vec<DriveInfo>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(MockState {
                drives,
                calls: Vec::new(),
                mount_target: None,
                next_error: None,
                watchers: Vec::new(),
            })),
        }
    }

    pub fn set_drives(&self, drives: Vec<DriveInfo>) {
        if let Ok(mut state) = self.inner.lock() {
            state.drives = drives;
        }
    }

    pub fn set_next_error(&self, err: impl Into<String>) {
        if let Ok(mut state) = self.inner.lock() {
            state.next_error = Some(err.into());
        }
    }

    pub fn set_mount_target(&self, path: PathBuf) {
        if let Ok(mut state) = self.inner.lock() {
            state.mount_target = Some(path);
        }
    }

    pub fn take_calls(&self) -> Vec<String> {
        self.inner
            .lock()
            .map(|mut s| std::mem::take(&mut s.calls))
            .unwrap_or_default()
    }

    pub fn simulate_hotplug(&self) {
        let watchers = self
            .inner
            .lock()
            .map(|s| s.watchers.clone())
            .unwrap_or_default();
        for cb in watchers {
            cb(DriveChangeEvent::Changed);
        }
    }
}

impl DriveManager for MockDriveManager {
    fn list_drives(&self, opts: &DriveListOptions) -> Result<Vec<DriveInfo>, String> {
        let state = self.inner.lock().map_err(|_| "mock lock poisoned")?;
        let mut out: Vec<DriveInfo> = state
            .drives
            .iter()
            .filter(|d| {
                if d.kind == crate::DriveKind::Home && !opts.show_home {
                    return false;
                }
                if !d.state.is_mounted() && !opts.show_unmounted {
                    return false;
                }
                if d.hint_ignore && !opts.show_ignored {
                    return false;
                }
                if d.is_hidden_by(&opts.hidden_mounts) {
                    return false;
                }
                true
            })
            .cloned()
            .collect();
        disambiguate_labels(&mut out);
        sort_drives(&mut out);
        Ok(out)
    }

    fn mount(&self, id: &DriveId) -> Result<PathBuf, String> {
        let (mount_path, watchers) = {
            let mut state = self.inner.lock().map_err(|_| "mock lock poisoned")?;
            state.calls.push(format!("mount:{}", id.0));
            if let Some(err) = state.next_error.take() {
                return Err(err);
            }
            let override_mp = state.mount_target.take();
            let drive = state
                .drives
                .iter_mut()
                .find(|d| &d.id == id)
                .ok_or_else(|| format!("Unknown drive: {}", id.0))?;
            if let Some(mp) = drive.state.mount_point().cloned() {
                return Ok(mp);
            }
            let mp = override_mp.unwrap_or_else(|| PathBuf::from(format!("/run/media/mock/{}", drive.label)));
            drive.state = DriveState::Mounted {
                mount_point: mp.clone(),
            };
            drive.target = Some(DriveTarget::Local(mp.clone()));
            drive.can_mount = false;
            drive.can_unmount = true;
            (mp, state.watchers.clone())
        };
        for cb in watchers {
            cb(DriveChangeEvent::Changed);
        }
        Ok(mount_path)
    }

    fn unmount(&self, id: &DriveId) -> Result<(), String> {
        let watchers = {
            let mut state = self.inner.lock().map_err(|_| "mock lock poisoned")?;
            state.calls.push(format!("unmount:{}", id.0));
            if let Some(err) = state.next_error.take() {
                return Err(err);
            }
            let drive = state
                .drives
                .iter_mut()
                .find(|d| &d.id == id)
                .ok_or_else(|| format!("Unknown drive: {}", id.0))?;
            drive.state = DriveState::Unmounted;
            drive.target = None;
            drive.available_bytes = None;
            drive.can_mount = true;
            drive.can_unmount = false;
            state.watchers.clone()
        };
        for cb in watchers {
            cb(DriveChangeEvent::Changed);
        }
        Ok(())
    }

    fn eject(&self, id: &DriveId) -> Result<(), String> {
        let watchers = {
            let mut state = self.inner.lock().map_err(|_| "mock lock poisoned")?;
            state.calls.push(format!("eject:{}", id.0));
            if let Some(err) = state.next_error.take() {
                return Err(err);
            }
            state.drives.retain(|d| &d.id != id);
            state.watchers.clone()
        };
        for cb in watchers {
            cb(DriveChangeEvent::Changed);
        }
        Ok(())
    }

    fn watch(
        &self,
        on_change: Box<dyn Fn(DriveChangeEvent) + Send + Sync>,
    ) -> Result<Option<Box<dyn DriveWatcher>>, String> {
        let mut state = self.inner.lock().map_err(|_| "mock lock poisoned")?;
        state.watchers.push(Arc::from(on_change));
        Ok(Some(Box::new(MockWatcher)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DriveKind;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn sample_drives() -> Vec<DriveInfo> {
        vec![
            DriveInfo {
                id: DriveId("home".into()),
                label: "Home".into(),
                volume_label: None,
                kind: DriveKind::Home,
                state: DriveState::Mounted {
                    mount_point: PathBuf::from("/home/alex"),
                },
                target: Some(DriveTarget::Local(PathBuf::from("/home/alex"))),
                device: None,
                fs_type: None,
                total_bytes: None,
                available_bytes: None,
                is_removable: false,
                can_mount: false,
                can_unmount: false,
                can_eject: false,
                hint_ignore: false,
            },
            DriveInfo {
                id: DriveId("usb".into()),
                label: "USB".into(),
                volume_label: Some("USB".into()),
                kind: DriveKind::Removable,
                state: DriveState::Unmounted,
                target: None,
                device: Some("/dev/sdb1".into()),
                fs_type: Some("vfat".into()),
                total_bytes: Some(32 * 1024 * 1024 * 1024),
                available_bytes: None,
                is_removable: true,
                can_mount: true,
                can_unmount: false,
                can_eject: true,
                hint_ignore: false,
            },
            DriveInfo {
                id: DriveId("efi".into()),
                label: "EFI".into(),
                volume_label: Some("EFI".into()),
                kind: DriveKind::Internal,
                state: DriveState::Mounted {
                    mount_point: PathBuf::from("/boot/efi"),
                },
                target: Some(DriveTarget::Local(PathBuf::from("/boot/efi"))),
                device: Some("/dev/nvme0n1p1".into()),
                fs_type: Some("vfat".into()),
                total_bytes: Some(512 * 1024 * 1024),
                available_bytes: Some(400 * 1024 * 1024),
                is_removable: false,
                can_mount: false,
                can_unmount: true,
                can_eject: false,
                hint_ignore: true,
            },
        ]
    }

    #[test]
    fn filters_home_unmounted_ignored_and_hidden() {
        let mgr = MockDriveManager::new(sample_drives());
        let def = mgr.list_drives(&DriveListOptions::default()).unwrap();
        assert_eq!(def.len(), 2);

        let all = mgr
            .list_drives(&DriveListOptions {
                show_ignored: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(all.len(), 3);

        let minimal = mgr
            .list_drives(&DriveListOptions {
                show_home: false,
                show_unmounted: false,
                show_ignored: true,
                hidden_mounts: vec!["/boot/efi".into()],
            })
            .unwrap();
        assert!(minimal.is_empty());
    }

    #[test]
    fn mount_unmount_eject_and_hotplug_notify() {
        let mgr = MockDriveManager::new(sample_drives());
        let events = Arc::new(AtomicUsize::new(0));
        let events_cb = Arc::clone(&events);
        let _w = mgr
            .watch(Box::new(move |_| {
                events_cb.fetch_add(1, Ordering::Relaxed);
            }))
            .unwrap();

        let mp = mgr.mount(&DriveId("usb".into())).unwrap();
        assert_eq!(mp, PathBuf::from("/run/media/mock/USB"));
        assert_eq!(events.load(Ordering::Relaxed), 1);

        mgr.unmount(&DriveId("usb".into())).unwrap();
        assert_eq!(events.load(Ordering::Relaxed), 2);

        mgr.eject(&DriveId("usb".into())).unwrap();
        assert_eq!(events.load(Ordering::Relaxed), 3);

        mgr.simulate_hotplug();
        assert_eq!(events.load(Ordering::Relaxed), 4);
        assert_eq!(
            mgr.take_calls(),
            vec!["mount:usb", "unmount:usb", "eject:usb"]
        );
    }
}
