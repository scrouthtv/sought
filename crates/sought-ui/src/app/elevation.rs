use super::message::{FsRef, LoadMode, Message, Side};
use super::tasks::spawn_blocking;
use super::Sought;
use iced::Task;
use sought_clipboard::ClipboardData;
use sought_elevate::{ElevationError, ElevationManager, ElevationStatus};
use sought_fs::{FileEntry, FileSystem, FsError, PermissionResolution};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Single operation awaiting explicit user confirmation before elevation.
#[derive(Debug, Clone)]
pub enum PendingElevation {
    CreateDir {
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
    },
    CreateFile {
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
    },
    CreateFromClipboard {
        side: Side,
        tab_id: u64,
        target: PathBuf,
        filename: String,
        data: ClipboardData,
    },
    BrowseDir {
        side: Side,
        tab_id: u64,
        target: PathBuf,
        mode: LoadMode,
    },
    PreviewFile {
        entry: FileEntry,
    },
    SetPermissions {
        path: PathBuf,
        mode: Option<u32>,
        readonly: bool,
    },
    ActiveOpSingle,
    ActiveOpAll,
}

impl PendingElevation {
    pub fn title(&self) -> &'static str {
        match self {
            Self::CreateDir { .. } => "Elevate to create folder",
            Self::CreateFile { .. } => "Elevate to create file",
            Self::CreateFromClipboard { .. } => "Elevate to save clipboard file",
            Self::BrowseDir { .. } => "Elevate to open folder",
            Self::PreviewFile { .. } => "Elevate to preview file",
            Self::SetPermissions { .. } => "Elevate to change permissions",
            Self::ActiveOpSingle => "Elevate this item",
            Self::ActiveOpAll => "Elevate entire operation",
        }
    }
}

/// Interactive owner/group & permissions state for the Properties window.
#[derive(Debug, Clone, Default)]
pub struct PropertiesMetaState {
    pub owner: Option<(String, String)>,
    pub mode: Option<u32>,
    pub octal_input: String,
    pub readonly: bool,
    pub status_message: Option<String>,
}

impl PropertiesMetaState {
    pub fn from_entry(entry: &FileEntry) -> Self {
        let octal_input = entry
            .mode
            .map(|m| format!("{:04o}", m & 0o7777))
            .unwrap_or_default();
        Self {
            owner: None,
            mode: entry.mode,
            octal_input,
            readonly: entry.readonly,
            status_message: None,
        }
    }

    pub fn sync_octal_from_mode(&mut self) {
        if let Some(m) = self.mode {
            self.octal_input = format!("{:04o}", m & 0o7777);
        }
    }
}

/// Grouped privilege-elevation subsystem state stored on [`Sought`].
pub struct ElevationState {
    pub manager: Arc<dyn ElevationManager>,
    pub status: ElevationStatus,
    pub pending: Option<PendingElevation>,
    pub authorizing: bool,
    pub properties_meta: PropertiesMetaState,
}

impl ElevationState {
    pub fn new(manager: Arc<dyn ElevationManager>) -> Self {
        let status = manager.status();
        Self {
            manager,
            status,
            pending: None,
            authorizing: false,
            properties_meta: PropertiesMetaState::default(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.status.active
    }

    pub fn refresh_status(&mut self) {
        self.status = self.manager.status();
    }
}

impl Sought {
    pub(super) fn elevation_idle_timeout(&self) -> Duration {
        Duration::from_secs(self.config.elevation.idle_timeout_secs)
    }

    pub(super) fn prompt_elevation(
        &mut self,
        pending: PendingElevation,
        summary: String,
        err: &FsError,
    ) -> Task<Message> {
        let (detail, os_message) = match err {
            FsError::PermissionDenied {
                detail, os_message, ..
            } => (detail.clone(), os_message.clone()),
            other => (other.to_string(), String::new()),
        };
        let title = pending.title().to_string();
        self.elevation.pending = Some(pending);
        self.open_dialog(super::dialogs::Dialog::ElevationConfirm {
            title,
            summary,
            detail,
            os_message,
        })
    }

    pub(super) fn start_elevation_auth(&mut self, pending: PendingElevation) -> Task<Message> {
        self.elevation.pending = Some(pending);
        self.elevation.authorizing = true;
        let mgr = Arc::clone(&self.elevation.manager);
        let timeout = self.elevation_idle_timeout();
        spawn_blocking(move || {
            let res = mgr.ensure_elevated_fs(timeout).map(FsRef);
            Message::ElevationAuthFinished { result: res }
        })
    }

    pub(super) fn handle_elevation_auth_finished(
        &mut self,
        result: Result<Arc<dyn FileSystem>, ElevationError>,
    ) -> Task<Message> {
        self.elevation.authorizing = false;
        self.elevation.refresh_status();
        let Some(pending) = self.elevation.pending.take() else {
            return Task::none();
        };

        let elev_fs = match result {
            Ok(fs) => fs,
            Err(ElevationError::Cancelled) => {
                // If an active op was paused waiting for elevation, leave it paused so user can choose Skip/Cancel.
                return Task::none();
            }
            Err(err) => {
                self.active_panel_mut().error = Some(err.to_string());
                if matches!(pending, PendingElevation::ActiveOpSingle | PendingElevation::ActiveOpAll)
                    && let Some(active) = &self.active_op
                {
                    active.op.resolve_permission(PermissionResolution::Cancel);
                }
                return Task::none();
            }
        };

        match pending {
            PendingElevation::ActiveOpSingle => {
                if let Some(active) = &mut self.active_op {
                    active.progress.permission_prompt = None;
                    active
                        .op
                        .resolve_permission(PermissionResolution::ElevateSingle(elev_fs));
                }
                self.reopen_progress_window_after_prompt()
            }
            PendingElevation::ActiveOpAll => {
                if let Some(active) = &mut self.active_op {
                    active.progress.permission_prompt = None;
                    active
                        .op
                        .resolve_permission(PermissionResolution::ElevateAllForOp(elev_fs));
                }
                self.reopen_progress_window_after_prompt()
            }
            PendingElevation::CreateDir {
                side,
                tab_id,
                target,
                name,
            } => spawn_blocking(move || Message::CreateDirFinished {
                side,
                tab_id,
                name,
                result: elev_fs.create_dir(&target),
            }),
            PendingElevation::CreateFile {
                side,
                tab_id,
                target,
                name,
            } => spawn_blocking(move || Message::CreateFileFinished {
                side,
                tab_id,
                target: target.clone(),
                name,
                result: elev_fs.create_file(&target),
            }),
            PendingElevation::CreateFromClipboard {
                side,
                tab_id,
                target,
                filename,
                data,
            } => {
                let bytes = data.bytes;
                spawn_blocking(move || {
                    let res = elev_fs.create_write(&target).and_then(|mut w| {
                        use std::io::Write;
                        w.write_all(&bytes)
                            .and_then(|()| w.flush())
                            .map_err(|e| FsError::Other(e.to_string()))
                    });
                    Message::CreateFileFinished {
                        side,
                        tab_id,
                        target,
                        name: filename,
                        result: res,
                    }
                })
            }
            PendingElevation::BrowseDir {
                side,
                tab_id,
                target,
                mode,
            } => {
                if let Some(tab) = self.panel_tabs_mut(side).tab_by_id_mut(tab_id) {
                    tab.grant_elevated_read_root(target.clone());
                }
                self.start_load_tab_with_fs(side, tab_id, elev_fs, target, mode)
            }
            PendingElevation::PreviewFile { entry } => {
                self.open_preview_entry(entry, elev_fs)
            }
            PendingElevation::SetPermissions {
                path,
                mode,
                readonly,
            } => spawn_blocking(move || {
                let res = if let Some(m) = mode {
                    elev_fs.set_permissions(&path, m)
                } else {
                    elev_fs.set_readonly(&path, readonly)
                };
                Message::ApplyPropertiesPermissionsFinished {
                    path,
                    mode,
                    readonly,
                    error: res.err(),
                }
            }),
        }
    }

    pub(super) fn handle_drop_elevated_privileges(&mut self) -> Task<Message> {
        for side in [Side::Left, Side::Right] {
            self.panel_tabs_mut(side).clear_all_elevated_read_roots();
        }
        self.elevation.status = ElevationStatus::default();
        self.elevation.pending = None;
        let mgr = Arc::clone(&self.elevation.manager);
        spawn_blocking(move || {
            mgr.drop_privileges();
            Message::ElevationStatusTick
        })
    }

    pub(super) fn handle_elevation_status_tick(&mut self) -> Task<Message> {
        let was_active = self.elevation.status.active;
        self.elevation.refresh_status();
        if was_active && !self.elevation.status.active {
            // Helper exited (idle timeout or external termination): revoke tab-scoped read grants.
            for side in [Side::Left, Side::Right] {
                self.panel_tabs_mut(side).clear_all_elevated_read_roots();
            }
        }
        Task::none()
    }
}
