#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "linux")]
pub use linux::SystemDriveManager;
#[cfg(target_os = "macos")]
pub use macos::SystemDriveManager;
#[cfg(windows)]
pub use windows::SystemDriveManager;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod fallback {
    use crate::{
        home_drive_entry, DriveChangeEvent, DriveId, DriveInfo, DriveListOptions, DriveManager,
        DriveWatcher,
    };
    use std::path::PathBuf;

    #[derive(Debug, Default, Clone, Copy)]
    pub struct SystemDriveManager;

    impl SystemDriveManager {
        pub fn new() -> Self {
            Self
        }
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
            Ok(out)
        }

        fn mount(&self, _id: &DriveId) -> Result<PathBuf, String> {
            Err("Mounting drives is not supported on this platform".to_string())
        }

        fn unmount(&self, _id: &DriveId) -> Result<(), String> {
            Err("Unmounting drives is not supported on this platform".to_string())
        }

        fn eject(&self, _id: &DriveId) -> Result<(), String> {
            Err("Ejecting drives is not supported on this platform".to_string())
        }

        fn watch(
            &self,
            _on_change: Box<dyn Fn(DriveChangeEvent) + Send + Sync>,
        ) -> Result<Option<Box<dyn DriveWatcher>>, String> {
            Ok(None)
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub use fallback::SystemDriveManager;
