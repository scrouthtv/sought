use super::message::{FsRef, LoadMode, Message, Side};
use super::tasks::spawn_blocking;
use super::Sought;
use iced::Task;
use sought_clipboard::ClipboardData;
use sought_elevate::{ElevationError, ElevationManager, ElevationStatus};
use sought_fs::{FileEntry, FileSystem, FsError, PermissionResolution};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    ActiveOpSingle {
        op_id: u64,
        prompt_id: u64,
        item_path: PathBuf,
    },
    ActiveOpAll {
        op_id: u64,
        prompt_id: u64,
        item_path: PathBuf,
    },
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
            Self::ActiveOpSingle { .. } => "Elevate this item",
            Self::ActiveOpAll { .. } => "Elevate entire operation",
        }
    }

    pub fn active_op_binding(&self) -> Option<(u64, u64, &Path)> {
        match self {
            Self::ActiveOpSingle {
                op_id,
                prompt_id,
                item_path,
            }
            | Self::ActiveOpAll {
                op_id,
                prompt_id,
                item_path,
            } => Some((*op_id, *prompt_id, item_path.as_path())),
            _ => None,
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
    next_request_id: u64,
    in_flight: HashMap<u64, PendingElevation>,
    status_refresh_in_flight: bool,
    pub properties_meta: PropertiesMetaState,
}

impl ElevationState {
    pub fn new(manager: Arc<dyn ElevationManager>) -> Self {
        let status = manager.status();
        Self {
            manager,
            status,
            pending: None,
            next_request_id: 1,
            in_flight: HashMap::new(),
            status_refresh_in_flight: false,
            properties_meta: PropertiesMetaState::default(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.status.active
    }

    pub fn is_authorizing(&self) -> bool {
        !self.in_flight.is_empty()
    }

    pub fn apply_status(&mut self, status: ElevationStatus) {
        self.status = status;
    }

    pub(super) fn invalidate_op(&mut self, op_id: u64) {
        if self
            .pending
            .as_ref()
            .and_then(PendingElevation::active_op_binding)
            .is_some_and(|(id, _, _)| id == op_id)
        {
            self.pending = None;
        }
        self.in_flight
            .retain(|_, req| req.active_op_binding().is_none_or(|(id, _, _)| id != op_id));
    }

    pub(super) fn invalidate_prompt(&mut self, op_id: u64, prompt_id: u64) {
        if self
            .pending
            .as_ref()
            .and_then(PendingElevation::active_op_binding)
            .is_some_and(|(id, pid, _)| id == op_id && pid == prompt_id)
        {
            self.pending = None;
        }
        self.in_flight.retain(|_, req| {
            req.active_op_binding()
                .is_none_or(|(id, pid, _)| !(id == op_id && pid == prompt_id))
        });
    }

    pub(super) fn invalidate_all(&mut self) {
        self.pending = None;
        self.in_flight.clear();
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
        let request_id = self.elevation.next_request_id;
        self.elevation.next_request_id += 1;
        self.elevation.in_flight.insert(request_id, pending);
        let mgr = Arc::clone(&self.elevation.manager);
        let timeout = self.elevation_idle_timeout();
        spawn_blocking(move || {
            let res = mgr.ensure_elevated_fs(timeout).map(FsRef);
            let status = mgr.status();
            Message::ElevationAuthFinished {
                request_id,
                result: res,
                status,
            }
        })
    }

    pub(super) fn handle_elevation_auth_finished(
        &mut self,
        request_id: u64,
        result: Result<Arc<dyn FileSystem>, ElevationError>,
        status: ElevationStatus,
    ) -> Task<Message> {
        let was_active = self.elevation.status.active;
        self.elevation.apply_status(status);
        if was_active && !status.active {
            for side in [Side::Left, Side::Right] {
                self.panel_tabs_mut(side).clear_all_elevated_read_roots();
            }
        }
        let Some(pending) = self.elevation.in_flight.remove(&request_id) else {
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
                if let Some((op_id, prompt_id, item_path)) = pending.active_op_binding()
                    && let Some(active) = &self.active_op
                    && active.op.id() == op_id
                    && active
                        .progress
                        .permission_prompt
                        .as_ref()
                        .is_some_and(|p| p.id == prompt_id && p.path == item_path)
                {
                    active
                        .op
                        .resolve_permission_for(prompt_id, PermissionResolution::Cancel);
                }
                return Task::none();
            }
        };

        match pending {
            PendingElevation::ActiveOpSingle {
                op_id,
                prompt_id,
                item_path,
            } => {
                let delivered = if let Some(active) = &mut self.active_op
                    && active.op.id() == op_id
                    && active
                        .progress
                        .permission_prompt
                        .as_ref()
                        .is_some_and(|p| p.id == prompt_id && p.path == item_path)
                {
                    if active.op.resolve_permission_for(
                        prompt_id,
                        PermissionResolution::ElevateSingle(elev_fs),
                    ) {
                        active.progress.permission_prompt = None;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if delivered {
                    self.reopen_progress_window_after_prompt()
                } else {
                    Task::none()
                }
            }
            PendingElevation::ActiveOpAll {
                op_id,
                prompt_id,
                item_path,
            } => {
                let delivered = if let Some(active) = &mut self.active_op
                    && active.op.id() == op_id
                    && active
                        .progress
                        .permission_prompt
                        .as_ref()
                        .is_some_and(|p| p.id == prompt_id && p.path == item_path)
                {
                    if active.op.resolve_permission_for(
                        prompt_id,
                        PermissionResolution::ElevateAllForOp(elev_fs),
                    ) {
                        active.progress.permission_prompt = None;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if delivered {
                    self.reopen_progress_window_after_prompt()
                } else {
                    Task::none()
                }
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
        self.elevation.status_refresh_in_flight = false;
        self.elevation.invalidate_all();
        let mgr = Arc::clone(&self.elevation.manager);
        spawn_blocking(move || {
            mgr.drop_privileges();
            Message::ElevationStatusRefreshed(mgr.status())
        })
    }

    pub(super) fn handle_elevation_status_tick(&mut self) -> Task<Message> {
        if self.elevation.status_refresh_in_flight {
            return Task::none();
        }
        self.elevation.status_refresh_in_flight = true;
        let mgr = Arc::clone(&self.elevation.manager);
        spawn_blocking(move || Message::ElevationStatusRefreshed(mgr.refresh_status()))
    }

    pub(super) fn handle_elevation_status_refreshed(
        &mut self,
        status: ElevationStatus,
    ) -> Task<Message> {
        self.elevation.status_refresh_in_flight = false;
        let was_active = self.elevation.status.active;
        self.elevation.apply_status(status);
        if was_active && !status.active {
            // Helper exited (idle timeout or external termination): revoke tab-scoped read grants.
            for side in [Side::Left, Side::Right] {
                self.panel_tabs_mut(side).clear_all_elevated_read_roots();
            }
        }
        Task::none()
    }
}
