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
use std::time::{Duration, Instant};

const PREVIEW_WINDOW_WIDTH: f32 = 900.0;
const PREVIEW_WINDOW_HEIGHT: f32 = 680.0;
const QUICK_VIEW_RAPID_THRESHOLD: Duration = Duration::from_millis(120);
const QUICK_VIEW_DEBOUNCE_DELAY: Duration = Duration::from_millis(90);
pub(super) const QUICK_VIEW_DEBOUNCE_TICK: Duration = Duration::from_millis(30);
pub(super) const PREVIEW_FEEDBACK_TICK: Duration = Duration::from_millis(200);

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
    last_quick_view_sync: Option<Instant>,
    quick_view_due: Option<Instant>,
}

impl PreviewState {
    pub fn new(gestures: Arc<dyn GesturePlatform>) -> Self {
        Self {
            registry: Arc::new(default_registry()),
            gestures,
            windows: HashMap::new(),
            quick_view: None,
            last_quick_view_sync: None,
            quick_view_due: None,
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

    pub fn has_pending_quick_view(&self) -> bool {
        self.quick_view_due.is_some()
    }

    pub fn any_input_focused(&self) -> bool {
        self.windows.values().any(Previewer::input_focused)
            || self
                .quick_view
                .as_ref()
                .is_some_and(|qv| qv.focused && qv.previewer.input_focused())
    }

    pub fn any_transient_feedback(&self) -> bool {
        self.windows.values().any(Previewer::has_transient_feedback)
            || self
                .quick_view
                .as_ref()
                .is_some_and(|qv| qv.previewer.has_transient_feedback())
    }

    pub fn tick_transient_feedback(&mut self, now: Instant) {
        for previewer in self.windows.values_mut() {
            previewer.tick_transient_feedback(now);
        }
        if let Some(qv) = &mut self.quick_view {
            qv.previewer.tick_transient_feedback(now);
        }
    }
}

impl Sought {
    /// Open a new standalone `F3` preview window for the highlighted entry in the active panel.
    pub(super) fn open_preview_selected(&mut self) -> Task<Message> {
        let (entry, fs) = {
            let panel = self.active_panel();
            (panel.cursor_entry().cloned(), Arc::clone(&panel.fs))
        };
        let Some(entry) = entry else {
            return Task::none();
        };
        if entry.kind.is_dir_like() {
            return Task::none();
        }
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

    /// Close inline Quick View, cancel any in-flight loads, and clear debounce state.
    pub(super) fn close_quick_view(&mut self) {
        self.preview.quick_view_due = None;
        self.preview.last_quick_view_sync = None;
        if let Some(qv) = self.preview.quick_view.take() {
            qv.previewer.cancel();
        }
    }

    /// Toggle inline Quick View (`Ctrl+Q`) in the opposite panel.
    pub(super) fn toggle_quick_view(&mut self) -> Task<Message> {
        if self.preview.quick_view.is_some() {
            self.close_quick_view();
            return Task::none();
        }
        self.preview.quick_view_due = None;
        self.preview.last_quick_view_sync = None;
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
        self.sync_quick_view_at(Instant::now())
    }

    /// Keep inline Quick View synced at `now`, debouncing background load startup during
    /// rapid cursor sweeps (e.g. holding `ArrowDown`) while still updating the displayed
    /// entry metadata immediately and cancelling stale loads.
    pub fn sync_quick_view_at(&mut self, now: Instant) -> Task<Message> {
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
        let rapid = self
            .preview
            .last_quick_view_sync
            .is_some_and(|prev| now.saturating_duration_since(prev) < QUICK_VIEW_RAPID_THRESHOLD);
        if let Some(qv) = &mut self.preview.quick_view {
            if rapid {
                let pending = qv.previewer.set_entry_deferred(fs, entry, config);
                if pending {
                    self.preview.quick_view_due = Some(now + QUICK_VIEW_DEBOUNCE_DELAY);
                } else if !qv.previewer.has_pending_load() {
                    self.preview.quick_view_due = None;
                }
                self.preview.last_quick_view_sync = Some(now);
                return Task::none();
            }
            self.preview.quick_view_due = None;
            self.preview.last_quick_view_sync = Some(now);
            return qv
                .previewer
                .set_entry(fs, entry, config)
                .map(Message::QuickView);
        }
        Task::none()
    }

    /// Start any debounced Quick View load whose quiet period has elapsed at `now`.
    pub fn flush_quick_view_debounce_at(&mut self, now: Instant) -> Task<Message> {
        let Some(due) = self.preview.quick_view_due else {
            return Task::none();
        };
        if now < due {
            return Task::none();
        }
        self.preview.quick_view_due = None;
        if let Some(qv) = &mut self.preview.quick_view {
            return qv.previewer.start_pending_load().map(Message::QuickView);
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
            PreviewAction::CopyText(text) => self.copy_preview_text(text),
            PreviewAction::CopyImagePng(png) => self.copy_preview_image_png(png),
        }
    }

    pub(super) fn handle_quick_view_message(&mut self, msg: PreviewMessage) -> Task<Message> {
        let Some(qv) = &mut self.preview.quick_view else {
            return Task::none();
        };
        let action = qv.previewer.update(msg);
        self.handle_quick_view_action(action)
    }

    pub(super) fn handle_quick_view_action(&mut self, action: PreviewAction) -> Task<Message> {
        match action {
            PreviewAction::None => Task::none(),
            PreviewAction::Task(t) => t.map(Message::QuickView),
            PreviewAction::Close => {
                self.close_quick_view();
                Task::none()
            }
            PreviewAction::OpenUrl(url) => self.open_preview_url(url),
            PreviewAction::CopyText(text) => self.copy_preview_text(text),
            PreviewAction::CopyImagePng(png) => self.copy_preview_image_png(png),
        }
    }

    pub(super) fn copy_preview_text(&self, text: String) -> Task<Message> {
        let platform = Arc::clone(&self.clipboard.platform);
        spawn_blocking(move || Message::ClipboardWriteFinished {
            error: platform.set_text(&text).err(),
        })
    }

    pub(super) fn copy_preview_image_png(&self, png_bytes: Vec<u8>) -> Task<Message> {
        let platform = Arc::clone(&self.clipboard.platform);
        spawn_blocking(move || Message::ClipboardWriteFinished {
            error: platform.set_image_png(&png_bytes).err(),
        })
    }

    pub(super) fn open_preview_url(&self, url: String) -> Task<Message> {
        let trimmed = url.trim();
        let lower = trimmed.to_ascii_lowercase();
        let allowed = lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:");
        if !allowed {
            return Task::none();
        }
        let safe_url = trimmed.to_string();
        let launcher = Arc::clone(&self.launcher);
        spawn_blocking(move || {
            Message::LaunchFinished(launcher.view_file(std::path::Path::new(&safe_url)))
        })
    }
}
