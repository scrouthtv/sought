use super::tasks::spawn_blocking;
use super::dialogs::base_window_settings;
use super::message::{Message, Side};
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
    pub(super) elevated_windows: std::collections::HashSet<window::Id>,
    pub(super) elevation_candidates: HashMap<window::Id, (Side, u64, u64, sought_fs::FileEntry)>,
}

impl PreviewState {
    pub fn new(gestures: Arc<dyn GesturePlatform>) -> Self {
        Self {
            registry: Arc::new(default_registry()),
            gestures,
            windows: HashMap::new(),
            quick_view: None,
            elevated_windows: std::collections::HashSet::new(),
            elevation_candidates: HashMap::new(),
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
        let side = self.active;
        let panel = self.active_panel();
        let Some(entry) = panel.cursor_entry().cloned() else {
            return Task::none();
        };
        if entry.kind.is_dir_like() {
            return Task::none();
        }
        let fs = Arc::clone(&panel.fs);
        let local = fs.local_path(&entry.path).as_deref() == Some(entry.path.as_path());
        if local && panel.has_elevated_read_for(&entry.path)
            && let Some(provider) = self.elevation.manager.active_elevated_fs()
        {
            return self.open_preview_entry(entry, provider);
        }
        let candidate = local.then(|| (side, panel.id, panel.nav_generation, entry.clone()));
        self.open_preview(entry, fs, candidate, false)
    }

    pub(super) fn open_preview_entry(
        &mut self,
        entry: sought_fs::FileEntry,
        fs: Arc<dyn sought_fs::FileSystem>,
    ) -> Task<Message> {
        self.open_preview(entry, fs, None, true)
    }

    fn open_preview(
        &mut self,
        entry: sought_fs::FileEntry,
        fs: Arc<dyn sought_fs::FileSystem>,
        candidate: Option<(Side, u64, u64, sought_fs::FileEntry)>,
        elevated: bool,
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
        if elevated {
            self.preview.elevated_windows.insert(id);
        }
        if let Some(candidate) = candidate {
            self.preview.elevation_candidates.insert(id, candidate);
        }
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
        self.preview.elevation_candidates.remove(&id);
        self.preview.elevated_windows.remove(&id);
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
        let (previewer, load_task) = Previewer::open_quick_view(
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
        if let PreviewMessage::SniffReady { result: Err(error), .. } = &msg
            && error.kind == sought_fs::LookupErrorKind::PermissionDenied
            && let Some((side, tab_id, generation, entry)) = self.preview.elevation_candidates.remove(&id)
            && self.panel_tabs(side).find_tab(tab_id).is_some_and(|tab| {
                tab.nav_generation == generation && tab.fs.local_path(&entry.path).as_deref() == Some(entry.path.as_path())
            })
        {
            let error = sought_fs::FsError::from_lookup(sought_fs::FsAction::OpenRead, &entry.path, error.clone());
            let summary = format!("Opening '{}' requires elevated privileges.", entry.path.display());
            return Task::batch([
                self.close_preview_window(id),
                self.prompt_elevation(super::elevation::PendingElevation::PreviewFile { side, tab_id, generation, entry }, summary, &error),
            ]);
        }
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
