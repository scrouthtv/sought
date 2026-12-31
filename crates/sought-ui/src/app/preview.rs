use super::dialogs::base_window_settings;
use super::message::Message;
use super::tasks::spawn_blocking;
use super::Sought;
use crate::gestures::GesturePlatform;
use iced::{window, Size, Task};
use sought_preview::{
    default_registry, PreviewAction, PreviewMessage, PreviewRegistry, Previewer,
};
use std::collections::HashMap;
use std::sync::Arc;

const PREVIEW_WINDOW_WIDTH: f32 = 900.0;
const PREVIEW_WINDOW_HEIGHT: f32 = 680.0;

pub struct QuickViewState {
    pub previewer: Previewer,
    pub focused: bool,
}

/// Grouped state for standalone `F3` preview windows and inline `Ctrl+Q` Quick View.
pub struct PreviewState {
    pub registry: Arc<PreviewRegistry>,
    pub gestures: Arc<dyn GesturePlatform>,
    pub windows: HashMap<window::Id, Previewer>,
    pub quick_view: Option<QuickViewState>,
}

impl PreviewState {
    pub fn new(gestures: Arc<dyn GesturePlatform>) -> Self {
        Self {
            registry: Arc::new(default_registry()),
            gestures,
            windows: HashMap::new(),
            quick_view: None,
        }
    }

    pub fn is_quick_view_active(&self) -> bool {
        self.quick_view.is_some()
    }

    pub fn is_quick_view_focused(&self) -> bool {
        self.quick_view.as_ref().is_some_and(|qv| qv.focused)
    }

    pub fn unfocus_quick_view(&mut self) {
        if let Some(qv) = &mut self.quick_view {
            qv.focused = false;
        }
    }

    pub fn contains_window(&self, id: window::Id) -> bool {
        self.windows.contains_key(&id)
    }
}

impl Sought {
    /// Open a new standalone `F3` preview window for the highlighted entry in the active panel.
    pub(super) fn open_preview_selected(&mut self) -> Task<Message> {
        let (entry, fs, has_grant) = {
            let panel = self.active_panel();
            let entry = panel.cursor_entry().cloned();
            let has_grant = entry
                .as_ref()
                .is_some_and(|e| panel.has_elevated_read_for(&e.path));
            (entry, Arc::clone(&panel.fs), has_grant)
        };
        let Some(entry) = entry else {
            return Task::none();
        };
        if entry.kind.is_dir_like() {
            return Task::none();
        }
        if fs.local_path(&entry.path).is_some() {
            // Always honor an existing elevated read grant first, even when elevated
            // listings report `entry.accessible == true`.
            if has_grant && let Some(elev_fs) = self.elevation.manager.active_elevated_fs() {
                return self.open_preview_entry(entry, elev_fs);
            }
            // Otherwise probe `open_read` off the UI thread so the actual read error
            // decides whether to prompt for elevation.
            let fs_ref = super::message::FsRef(Arc::clone(&fs));
            return spawn_blocking(move || {
                let error = fs.open_read(&entry.path).err();
                Message::PreviewPreflightFinished {
                    fs: fs_ref,
                    entry,
                    error,
                }
            });
        }
        self.open_preview_entry(entry, fs)
    }

    pub(super) fn handle_preview_preflight_finished(
        &mut self,
        fs: Arc<dyn sought_fs::FileSystem>,
        entry: sought_fs::FileEntry,
        error: Option<sought_fs::FsError>,
    ) -> Task<Message> {
        if let Some(err) = error
            && err.is_permission_denied()
        {
            let summary = format!("Opening '{}' requires elevated privileges.", entry.path.display());
            return self.prompt_elevation(
                super::elevation::PendingElevation::PreviewFile { entry },
                summary,
                &err,
            );
        }
        self.open_preview_entry(entry, fs)
    }

    pub(super) fn handle_preview_elevation_prompt_ready(
        &mut self,
        entry: sought_fs::FileEntry,
        detail: String,
    ) -> Task<Message> {
        let summary = format!("Opening '{}' requires elevated privileges.", entry.path.display());
        let err = sought_fs::FsError::permission_denied(
            sought_fs::FsAction::OpenRead,
            entry.path.clone(),
            None,
            detail,
            "Permission denied",
        );
        self.prompt_elevation(
            super::elevation::PendingElevation::PreviewFile { entry },
            summary,
            &err,
        )
    }

    pub(super) fn open_preview_entry(
        &mut self,
        entry: sought_fs::FileEntry,
        fs: Arc<dyn sought_fs::FileSystem>,
    ) -> Task<Message> {
        let (previewer, load_task) = Previewer::open(
            Arc::clone(&self.preview.registry),
            fs,
            entry,
            self.config.preview.clone(),
        );
        let settings = window::Settings {
            size: Size::new(PREVIEW_WINDOW_WIDTH, PREVIEW_WINDOW_HEIGHT),
            position: window::Position::Centered,
            resizable: true,
            ..base_window_settings()
        };
        let (id, open_task) = window::open(settings);
        self.windows.focused = Some(id);
        self.preview.windows.insert(id, previewer);
        let gestures_attach = Arc::clone(&self.preview.gestures);
        let focus_and_attach = open_task.then(move |opened_id| {
            let gain = window::gain_focus(opened_id);
            let gestures_attach = Arc::clone(&gestures_attach);
            let attach = window::run(opened_id, move |w| {
                let Ok(display) = w.display_handle() else {
                    return None;
                };
                let Ok(handle) = w.window_handle() else {
                    return None;
                };
                gestures_attach.attach_window(opened_id, display.as_raw(), handle.as_raw())
            })
            .then(|maybe_rx| {
                if let Some(rx) = maybe_rx {
                    Task::stream(rx).map(|ev| Message::PinchZoom {
                        window_id: ev.window_id,
                        factor: ev.factor,
                    })
                } else {
                    Task::none()
                }
            });
            Task::batch([gain, attach])
        });
        let mapped_load = load_task.map(move |m| Message::PreviewWindow(id, m));
        Task::batch([focus_and_attach, mapped_load])
    }

    /// Close a standalone `F3` preview window and cancel its in-flight reads.
    pub(super) fn close_preview_window(&mut self, id: window::Id) -> Task<Message> {
        if let Some(previewer) = self.preview.windows.remove(&id) {
            previewer.cancel();
            self.preview.gestures.detach_window(id);
            if self.windows.focused == Some(id) {
                self.windows.focused = Some(self.windows.main);
            }
            return window::close(id);
        }
        Task::none()
    }

    /// Toggle inline Quick View (`Ctrl+Q`) in the opposite panel.
    pub(super) fn toggle_quick_view(&mut self) -> Task<Message> {
        if let Some(qv) = self.preview.quick_view.take() {
            qv.previewer.cancel();
            return Task::none();
        }
        let (entry, fs) = {
            let panel = self.active_panel();
            (panel.cursor_entry().cloned(), Arc::clone(&panel.fs))
        };
        let Some(entry) = entry else {
            return Task::none();
        };
        let (previewer, load_task) = Previewer::open(
            Arc::clone(&self.preview.registry),
            fs,
            entry,
            self.config.preview.clone(),
        );
        self.preview.quick_view = Some(QuickViewState {
            previewer,
            focused: false,
        });
        load_task.map(Message::QuickView)
    }

    /// Keep inline Quick View synced with the active panel's cursor entry.
    pub(super) fn sync_quick_view(&mut self) -> Task<Message> {
        if self.preview.quick_view.is_none() {
            return Task::none();
        }
        let (entry, fs) = {
            let panel = self.active_panel();
            (panel.cursor_entry().cloned(), Arc::clone(&panel.fs))
        };
        let Some(entry) = entry else {
            return Task::none();
        };
        let config = self.config.preview.clone();
        if let Some(qv) = &mut self.preview.quick_view {
            return qv
                .previewer
                .set_entry(fs, entry, config)
                .map(Message::QuickView);
        }
        Task::none()
    }

    pub(super) fn handle_preview_window_message(
        &mut self,
        id: window::Id,
        msg: PreviewMessage,
    ) -> Task<Message> {
        let Some(previewer) = self.preview.windows.get_mut(&id) else {
            return Task::none();
        };
        let action = previewer.update(msg);
        match action {
            PreviewAction::None => Task::none(),
            PreviewAction::Task(t) => t.map(move |m| Message::PreviewWindow(id, m)),
            PreviewAction::Close => self.close_preview_window(id),
            PreviewAction::OpenUrl(url) => self.open_preview_url(url),
        }
    }

    pub(super) fn handle_quick_view_message(&mut self, msg: PreviewMessage) -> Task<Message> {
        let Some(qv) = &mut self.preview.quick_view else {
            return Task::none();
        };
        let action = qv.previewer.update(msg);
        match action {
            PreviewAction::None => Task::none(),
            PreviewAction::Task(t) => t.map(Message::QuickView),
            PreviewAction::Close => {
                if let Some(qv) = self.preview.quick_view.take() {
                    qv.previewer.cancel();
                }
                Task::none()
            }
            PreviewAction::OpenUrl(url) => self.open_preview_url(url),
        }
    }

    fn open_preview_url(&self, url: String) -> Task<Message> {
        let launcher = Arc::clone(&self.launcher);
        spawn_blocking(move || Message::LaunchFinished(launcher.view_file(std::path::Path::new(&url))))
    }
}
