use super::dialogs::base_window_settings;
use super::message::Message;
use super::tasks::spawn_blocking;
use super::Sought;
use crate::gestures::GesturePlatform;
use iced::{window, Size, Task};
use sought_config::{PreviewFileSession, MAX_PREVIEW_SESSIONS};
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
    pub sessions: Vec<PreviewFileSession>,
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
            sessions: Vec::new(),
            last_quick_view_sync: None,
            quick_view_due: None,
        }
    }

    pub fn lookup_session(&self, path: &std::path::Path) -> Option<PreviewFileSession> {
        let key = path.to_string_lossy();
        self.sessions.iter().find(|s| s.path == key).cloned()
    }

    pub fn record_session(&mut self, session: PreviewFileSession) {
        self.sessions.retain(|s| s.path != session.path);
        self.sessions.insert(0, session);
        if self.sessions.len() > MAX_PREVIEW_SESSIONS {
            self.sessions.truncate(MAX_PREVIEW_SESSIONS);
        }
    }

    pub fn propagate_config(&mut self, config: &sought_config::PreviewConfig) {
        for previewer in self.windows.values_mut() {
            previewer.set_config(config.clone());
        }
        if let Some(qv) = &mut self.quick_view {
            qv.previewer.set_config(config.clone());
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
        let saved = if self.config.preview.persist_sessions.keep_in_memory() {
            self.preview.lookup_session(&entry.path)
        } else {
            None
        };
        let (previewer, load_task) = Previewer::open_with_session(
            Arc::clone(&self.preview.registry),
            fs,
            entry,
            self.config.preview.clone(),
            saved,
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
            let persist_task = if self.config.preview.persist_sessions.keep_in_memory()
                && let Some(snap) = previewer.snapshot_session()
            {
                self.preview.record_session(snap);
                if self.config.preview.persist_sessions.persist_to_disk() {
                    self.persist_session()
                } else {
                    Task::none()
                }
            } else {
                Task::none()
            };
            previewer.cancel();
            self.preview.gestures.detach_window(id);
            if self.windows.focused == Some(id) {
                self.windows.focused = Some(self.windows.main);
            }
            return Task::batch([persist_task, window::close(id)]);
        }
        Task::none()
    }

    /// Close inline Quick View, cancel any in-flight loads, and clear debounce state.
    pub(super) fn close_quick_view(&mut self) -> Task<Message> {
        self.preview.quick_view_due = None;
        self.preview.last_quick_view_sync = None;
        if let Some(qv) = self.preview.quick_view.take() {
            let persist_task = if self.config.preview.persist_sessions.keep_in_memory()
                && let Some(snap) = qv.previewer.snapshot_session()
            {
                self.preview.record_session(snap);
                if self.config.preview.persist_sessions.persist_to_disk() {
                    self.persist_session()
                } else {
                    Task::none()
                }
            } else {
                Task::none()
            };
            qv.previewer.cancel();
            return persist_task;
        }
        Task::none()
    }

    /// Toggle inline Quick View (`Ctrl+Q`) in the opposite panel.
    pub(super) fn toggle_quick_view(&mut self) -> Task<Message> {
        if self.preview.quick_view.is_some() {
            return self.close_quick_view();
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
        let saved = if self.config.preview.persist_sessions.keep_in_memory() {
            self.preview.lookup_session(&entry.path)
        } else {
            None
        };
        let (previewer, load_task) = Previewer::open_with_session(
            Arc::clone(&self.preview.registry),
            fs,
            entry,
            self.config.preview.clone(),
            saved,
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
        let saved = if self.config.preview.persist_sessions.keep_in_memory() {
            self.preview.lookup_session(&entry.path)
        } else {
            None
        };
        let rapid = self
            .preview
            .last_quick_view_sync
            .is_some_and(|prev| now.saturating_duration_since(prev) < QUICK_VIEW_RAPID_THRESHOLD);
        let mut outgoing_session = None;
        let mut load_task = Task::none();
        if let Some(qv) = &mut self.preview.quick_view {
            if self.config.preview.persist_sessions.keep_in_memory()
                && qv.previewer.entry().path != entry.path
            {
                outgoing_session = qv.previewer.snapshot_session();
            }
            if rapid {
                let pending = qv
                    .previewer
                    .set_entry_deferred_with_session(fs, entry, config, saved);
                if pending {
                    self.preview.quick_view_due = Some(now + QUICK_VIEW_DEBOUNCE_DELAY);
                } else if !qv.previewer.has_pending_load() {
                    self.preview.quick_view_due = None;
                }
                self.preview.last_quick_view_sync = Some(now);
            } else {
                self.preview.quick_view_due = None;
                self.preview.last_quick_view_sync = Some(now);
                load_task = qv
                    .previewer
                    .set_entry_with_session(fs, entry, config, saved)
                    .map(Message::QuickView);
            }
        }
        if let Some(snap) = outgoing_session {
            self.preview.record_session(snap);
            if self.config.preview.persist_sessions.persist_to_disk() {
                return Task::batch([self.persist_session(), load_task]);
            }
        }
        load_task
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

    pub(super) fn apply_dirty_preview_config(
        &mut self,
        dirty: Option<sought_config::PreviewConfig>,
    ) -> Task<Message> {
        let Some(cfg) = dirty else {
            return Task::none();
        };
        self.config.preview = cfg.clone();
        self.preview.propagate_config(&cfg);
        self.persist_config()
    }

    pub(super) fn handle_preview_window_message(
        &mut self,
        id: window::Id,
        msg: PreviewMessage,
    ) -> Task<Message> {
        let mode_switched = matches!(msg, PreviewMessage::SelectModule(_));
        let (action, dirty_cfg, session_snap) = {
            let Some(previewer) = self.preview.windows.get_mut(&id) else {
                return Task::none();
            };
            let action = previewer.update(msg);
            let dirty = previewer.take_dirty_config();
            let snap = if mode_switched && self.config.preview.persist_sessions.keep_in_memory() {
                previewer.snapshot_session()
            } else {
                None
            };
            (action, dirty, snap)
        };
        let cfg_task = self.apply_dirty_preview_config(dirty_cfg);
        let sess_task = if let Some(s) = session_snap {
            self.preview.record_session(s);
            if self.config.preview.persist_sessions.persist_to_disk() {
                self.persist_session()
            } else {
                Task::none()
            }
        } else {
            Task::none()
        };
        let action_task = match action {
            PreviewAction::None => Task::none(),
            PreviewAction::Task(t) => t.map(move |m| Message::PreviewWindow(id, m)),
            PreviewAction::Close => self.close_preview_window(id),
            PreviewAction::OpenUrl(url) => self.open_preview_url(url),
            PreviewAction::CopyText(text) => self.copy_preview_text(text),
            PreviewAction::CopyImagePng(png) => self.copy_preview_image_png(png),
        };
        Task::batch([cfg_task, sess_task, action_task])
    }

    pub(super) fn handle_quick_view_message(&mut self, msg: PreviewMessage) -> Task<Message> {
        let mode_switched = matches!(msg, PreviewMessage::SelectModule(_));
        let (action, dirty_cfg, session_snap) = {
            let Some(qv) = &mut self.preview.quick_view else {
                return Task::none();
            };
            let action = qv.previewer.update(msg);
            let dirty = qv.previewer.take_dirty_config();
            let snap = if mode_switched && self.config.preview.persist_sessions.keep_in_memory() {
                qv.previewer.snapshot_session()
            } else {
                None
            };
            (action, dirty, snap)
        };
        let cfg_task = self.apply_dirty_preview_config(dirty_cfg);
        let sess_task = if let Some(s) = session_snap {
            self.preview.record_session(s);
            if self.config.preview.persist_sessions.persist_to_disk() {
                self.persist_session()
            } else {
                Task::none()
            }
        } else {
            Task::none()
        };
        let action_task = self.handle_quick_view_action(action);
        Task::batch([cfg_task, sess_task, action_task])
    }

    pub(super) fn handle_quick_view_action(&mut self, action: PreviewAction) -> Task<Message> {
        match action {
            PreviewAction::None => Task::none(),
            PreviewAction::Task(t) => t.map(Message::QuickView),
            PreviewAction::Close => self.close_quick_view(),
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
