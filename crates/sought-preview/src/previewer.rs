use crate::registry::{
    is_likely_binary, PreviewContext, PreviewEvent, PreviewFonts, PreviewInstance, PreviewModule,
    PreviewRegistry,
};
use crate::stream::sniff_binary_sample;
use crate::styles::{divider_style, panel_frame_style, tab_button_style, to_color, toolbar_style};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::{button, column, container, row, text, Space};
use iced::{Background, Border, Element, Length, Padding, Task};
use sought_config::{PreviewConfig, PreviewFileSession, PreviewViewerState};
use sought_fs::{format_size, FileEntry, FileSystem};
use sought_theme::AppPalette;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static NEXT_SCROLL_ID: AtomicU64 = AtomicU64::new(1);
const COPIED_TOAST_DURATION: Duration = Duration::from_millis(1500);

/// Presentation mode of a [`Previewer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewHostMode {
    /// Separate native window opened via `F3`.
    Standalone,
    /// Embedded inline inside the opposite panel via `Ctrl+Q`.
    Inline { focused: bool },
}

/// Messages handled by [`Previewer`].
#[derive(Debug, Clone)]
pub enum PreviewMessage {
    /// Switch to the matching module at the given index.
    SelectModule(usize),
    /// Event emitted by the active viewer instance.
    Event(PreviewEvent),
    /// Binary-sniff completed for choosing the initial default viewer (Text vs Hex).
    SniffReady {
        generation: u64,
        binary: bool,
    },
    /// User requested closing the previewer (`Escape`, `Q`, or close button).
    Close,
}

/// Side effect returned by [`Previewer::update`] / [`Previewer::handle_key`] to the host app.
pub enum PreviewAction {
    None,
    Task(Task<PreviewMessage>),
    Close,
    OpenUrl(String),
    CopyText(String),
    CopyImagePng(Vec<u8>),
}

/// Self-contained, modular file previewer suitable for both standalone `F3` windows and
/// inline `Ctrl+Q` Quick View panels.
pub struct Previewer {
    registry: Arc<PreviewRegistry>,
    entry: FileEntry,
    ctx: PreviewContext,
    matching_modules: Vec<Arc<dyn PreviewModule>>,
    active_idx: usize,
    instance: Option<Box<dyn PreviewInstance>>,
    generation_counter: u64,
    base_scroll_id: String,
    pending_load: bool,
    copied_feedback: Option<(String, Instant)>,
    mode_states: BTreeMap<String, PreviewViewerState>,
    preferred_mode: Option<String>,
    dirty_config: bool,
}

impl Previewer {
    /// Create a new [`Previewer`] targeting `entry` on `fs`.
    /// Call [`Self::start`] (already called by [`Self::open`]) to begin background loading.
    pub fn open(
        registry: Arc<PreviewRegistry>,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
    ) -> (Self, Task<PreviewMessage>) {
        Self::open_with_session(registry, fs, entry, config, None)
    }

    /// Create a new [`Previewer`] targeting `entry` on `fs`, optionally seeding saved
    /// per-mode states and preferred viewer mode from `session`.
    pub fn open_with_session(
        registry: Arc<PreviewRegistry>,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
        session: Option<PreviewFileSession>,
    ) -> (Self, Task<PreviewMessage>) {
        let scroll_num = NEXT_SCROLL_ID.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let matching_modules = if entry.kind.is_dir_like() {
            Vec::new()
        } else {
            registry.matching_for(entry.mime_type.as_deref(), &entry)
        };
        let (mode_states, preferred_mode) = match session {
            Some(s) => (
                s.modes,
                (!s.active_mode.is_empty()).then_some(s.active_mode),
            ),
            None => (BTreeMap::new(), None),
        };
        let base_scroll_id = format!("sought-preview-scroll-{scroll_num}");
        let ctx = PreviewContext {
            fs,
            path: entry.path.clone(),
            mime: entry.mime_type.clone(),
            size_bytes: entry.size_bytes,
            modified: entry.modified,
            config,
            generation: 1,
            cancel,
            scroll_id: base_scroll_id.clone(),
        };
        let mut previewer = Self {
            registry,
            entry,
            ctx,
            matching_modules,
            active_idx: 0,
            instance: None,
            generation_counter: 1,
            base_scroll_id,
            pending_load: false,
            copied_feedback: None,
            mode_states,
            preferred_mode,
            dirty_config: false,
        };
        let task = previewer.start_initial_load();
        (previewer, task)
    }

    /// Replace the previewed entry immediately and start background loading.
    /// Returns `Task::none()` if the entry path, filesystem, and matched viewer modules are unchanged.
    pub fn set_entry(
        &mut self,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
    ) -> Task<PreviewMessage> {
        self.set_entry_with_session(fs, entry, config, None)
    }

    /// Replace the previewed entry immediately with an optional saved session.
    pub fn set_entry_with_session(
        &mut self,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
        session: Option<PreviewFileSession>,
    ) -> Task<PreviewMessage> {
        if !self.set_entry_deferred_with_session(fs, entry, config, session) {
            return Task::none();
        }
        self.start_pending_load()
    }

    /// Replace the previewed entry and cancel any in-flight load, deferring the new
    /// background load until [`Self::start_pending_load`] is called (used to debounce
    /// rapid cursor movement in inline Quick View).
    ///
    /// Returns `true` if a new background load is now pending, or `false` if the target
    /// and its matched viewer module list did not change.
    pub fn set_entry_deferred(
        &mut self,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
    ) -> bool {
        self.set_entry_deferred_with_session(fs, entry, config, None)
    }

    /// Deferred variant of [`Self::set_entry_with_session`].
    pub fn set_entry_deferred_with_session(
        &mut self,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
        session: Option<PreviewFileSession>,
    ) -> bool {
        let same_path = Arc::ptr_eq(&self.ctx.fs, &fs) && self.entry.path == entry.path;
        if same_path && self.entry.mime_type == entry.mime_type {
            self.ctx.config = config;
            return false;
        }
        let new_matching = if entry.kind.is_dir_like() {
            Vec::new()
        } else {
            self.registry
                .matching_for(entry.mime_type.as_deref(), &entry)
        };
        if same_path
            && new_matching.len() == self.matching_modules.len()
            && new_matching
                .iter()
                .zip(self.matching_modules.iter())
                .all(|(a, b)| Arc::ptr_eq(a, b))
        {
            // Background MIME sniffing completed without changing the set of matching viewers;
            // update metadata in place without cancelling or restarting the active viewer.
            self.entry = entry;
            self.ctx.mime = self.entry.mime_type.clone();
            self.ctx.size_bytes = self.entry.size_bytes;
            self.ctx.modified = self.entry.modified;
            self.ctx.config = config;
            return false;
        }
        self.cancel();
        self.generation_counter += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let (mode_states, preferred_mode) = match session {
            Some(s) => (
                s.modes,
                (!s.active_mode.is_empty()).then_some(s.active_mode),
            ),
            None => (BTreeMap::new(), None),
        };
        self.matching_modules = new_matching;
        self.ctx = PreviewContext {
            fs,
            path: entry.path.clone(),
            mime: entry.mime_type.clone(),
            size_bytes: entry.size_bytes,
            modified: entry.modified,
            config,
            generation: self.generation_counter,
            cancel,
            scroll_id: self.ctx.scroll_id.clone(),
        };
        self.entry = entry;
        self.active_idx = 0;
        self.instance = None;
        self.copied_feedback = None;
        self.mode_states = mode_states;
        self.preferred_mode = preferred_mode;
        self.dirty_config = false;
        self.pending_load = !self.entry.kind.is_dir_like() && !self.matching_modules.is_empty();
        self.pending_load
    }

    /// Returns `true` if a deferred background load is waiting for [`Self::start_pending_load`].
    pub fn has_pending_load(&self) -> bool {
        self.pending_load
    }

    /// Start the background load deferred by [`Self::set_entry_deferred`], if any.
    pub fn start_pending_load(&mut self) -> Task<PreviewMessage> {
        if !self.pending_load {
            return Task::none();
        }
        self.pending_load = false;
        self.start_initial_load()
    }

    /// Cancel all in-flight background loads for this previewer.
    pub fn cancel(&self) {
        self.ctx.cancel.store(true, Ordering::Release);
    }

    /// Current entry being previewed.
    pub fn entry(&self) -> &FileEntry {
        &self.entry
    }

    /// Window title for standalone `F3` preview windows.
    pub fn window_title(&self) -> String {
        format!("Preview — {}", self.entry.display_file_name())
    }

    /// Returns `true` if a text input inside the active viewer currently has focus.
    pub fn input_focused(&self) -> bool {
        self.instance.as_ref().is_some_and(|i| i.input_focused())
    }

    /// Returns `true` if the active viewer currently has a text, byte, or image selection.
    pub fn has_selection(&self) -> bool {
        self.instance.as_ref().is_some_and(|i| i.has_selection())
    }

    /// Clear any active selection inside the active viewer.
    pub fn clear_selection(&mut self) {
        if let Some(instance) = &mut self.instance {
            instance.clear_selection();
        }
    }

    /// Trigger a copy of the active viewer's current selection (used for Smart `Ctrl+C` in Quick View).
    pub fn copy_selection(&mut self) -> PreviewAction {
        if !self.has_selection() {
            return PreviewAction::None;
        }
        let primary = if cfg!(target_os = "macos") {
            Modifiers::COMMAND
        } else {
            Modifiers::CTRL
        };
        self.handle_key(Key::Character("c".into()), primary)
    }

    /// Returns `true` while the previewer or active viewer has a transient feedback toast
    /// that needs periodic timer ticks to expire.
    pub fn has_transient_feedback(&self) -> bool {
        self.copied_feedback.is_some()
            || self
                .instance
                .as_ref()
                .is_some_and(|i| i.has_transient_feedback())
    }

    /// Advance transient feedback timers in the previewer and active viewer.
    pub fn tick_transient_feedback(&mut self, now: std::time::Instant) {
        if let Some((_, expires_at)) = &self.copied_feedback
            && now >= *expires_at
        {
            self.copied_feedback = None;
        }
        if let Some(instance) = &mut self.instance {
            instance.tick_transient_feedback(now);
        }
    }

    /// Keep active viewer modifiers synced with the host window.
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        if let Some(instance) = &mut self.instance {
            instance.set_modifiers(modifiers);
        }
    }

    /// Apply extra vertical scroll delta (for touchpad scroll acceleration).
    pub fn scroll_by(&mut self, delta_y: f32) -> Task<PreviewMessage> {
        if let Some(instance) = &mut self.instance {
            instance.scroll_by(&self.ctx, delta_y).map(PreviewMessage::Event)
        } else {
            Task::none()
        }
    }

    /// Apply an incremental pinch-to-zoom factor (e.g. `1.04` to zoom in, `0.96` to zoom out).
    pub fn pinch_zoom(&mut self, factor: f32) -> Task<PreviewMessage> {
        let Some(clamped) = clamp_pinch_factor(factor) else {
            return Task::none();
        };
        if let Some(instance) = &mut self.instance {
            instance
                .update(
                    &self.ctx,
                    PreviewEvent::PanZoom(crate::pan_zoom::PanZoomEvent::ZoomBy {
                        factor: clamped,
                    }),
                )
                .map(PreviewMessage::Event)
        } else {
            Task::none()
        }
    }

    /// Number of matching viewer modules for the current file.
    pub fn matching_count(&self) -> usize {
        self.matching_modules.len()
    }

    /// Label of the currently active viewer module, if any.
    pub fn active_module_label(&self) -> Option<&'static str> {
        self.matching_modules.get(self.active_idx).map(|m| m.label())
    }

    /// Snapshot the current file's active mode and all saved per-mode states for persistence.
    pub fn snapshot_session(&self) -> Option<PreviewFileSession> {
        if self.entry.kind.is_dir_like() || self.matching_modules.is_empty() {
            return None;
        }
        let active_mode = self.active_module_label()?.to_string();
        let mut modes = self.mode_states.clone();
        if let Some(instance) = &self.instance
            && let Some(state) = instance.save_state()
        {
            modes.insert(active_mode.clone(), state);
        }
        Some(PreviewFileSession {
            path: self.entry.path.to_string_lossy().into_owned(),
            active_mode,
            modes,
        })
    }

    /// Apply an updated [`PreviewConfig`] to this previewer and its active viewer instance.
    pub fn set_config(&mut self, config: PreviewConfig) {
        self.ctx.config = config;
        if let Some(instance) = &mut self.instance {
            instance.apply_config(&self.ctx.config);
        }
    }

    /// Return the updated [`PreviewConfig`] if a viewer option was toggled since the last check.
    pub fn take_dirty_config(&mut self) -> Option<PreviewConfig> {
        if self.dirty_config {
            self.dirty_config = false;
            Some(self.ctx.config.clone())
        } else {
            None
        }
    }

    fn sync_dirty_config(&mut self) {
        if let Some(instance) = &self.instance
            && instance.export_config(&mut self.ctx.config)
        {
            self.dirty_config = true;
        }
    }

    fn save_active_mode_state(&mut self) {
        if let (Some(label), Some(instance)) =
            (self.active_module_label(), self.instance.as_ref())
            && let Some(state) = instance.save_state()
        {
            self.mode_states.insert(label.to_string(), state);
        }
    }

    fn start_initial_load(&mut self) -> Task<PreviewMessage> {
        if self.entry.kind.is_dir_like() || self.matching_modules.is_empty() {
            return Task::none();
        }
        // Prefer a saved session mode when it still matches this file.
        if let Some(preferred) = self.preferred_mode.take()
            && let Some(idx) = self
                .matching_modules
                .iter()
                .position(|m| m.label() == preferred)
        {
            return self.activate_module(idx);
        }
        // If a specialized viewer (priority > 10) matched, start it immediately without sniffing.
        if self.matching_modules[0].priority() > 10 {
            return self.activate_module(0);
        }
        // Otherwise sniff a small header off the UI thread to pick Text vs Hex.
        let fs = Arc::clone(&self.ctx.fs);
        let path = self.ctx.path.clone();
        let generation = self.ctx.generation;
        let cancel = Arc::clone(&self.ctx.cancel);
        crate::stream::run_on_worker(
            move || {
                if cancel.load(Ordering::Acquire) {
                    return PreviewMessage::SniffReady {
                        generation,
                        binary: false,
                    };
                }
                let binary = sniff_binary_sample(&fs, &path, 4096)
                    .map(|b| is_likely_binary(&b))
                    .unwrap_or(false);
                PreviewMessage::SniffReady { generation, binary }
            },
            move |_| PreviewMessage::SniffReady {
                generation,
                binary: false,
            },
        )
    }

    fn activate_module(&mut self, idx: usize) -> Task<PreviewMessage> {
        let Some(module) = self.matching_modules.get(idx).cloned() else {
            return Task::none();
        };
        self.save_active_mode_state();
        self.pending_load = false;
        self.ctx.cancel.store(true, Ordering::Release);
        self.generation_counter += 1;
        self.ctx.generation = self.generation_counter;
        self.ctx.cancel = Arc::new(AtomicBool::new(false));
        self.ctx.scroll_id = format!("{}-{}", self.base_scroll_id, module.label());
        self.active_idx = idx;
        let mut instance = module.create();
        let start_task = instance.start(&self.ctx).map(PreviewMessage::Event);
        let restore_task = if let Some(saved) = self.mode_states.get(module.label()).cloned() {
            instance
                .restore_state(&self.ctx, saved)
                .map(PreviewMessage::Event)
        } else {
            Task::none()
        };
        self.instance = Some(instance);
        Task::batch([start_task, restore_task])
    }

    /// Process a [`PreviewMessage`] and return any host [`PreviewAction`].
    pub fn update(&mut self, message: PreviewMessage) -> PreviewAction {
        match message {
            PreviewMessage::Close => {
                self.cancel();
                PreviewAction::Close
            }
            PreviewMessage::SniffReady { generation, binary } => {
                if generation != self.ctx.generation {
                    return PreviewAction::None;
                }
                let idx = self
                    .registry
                    .default_index(&self.matching_modules, binary);
                PreviewAction::Task(self.activate_module(idx))
            }
            PreviewMessage::SelectModule(idx) => {
                if idx == self.active_idx && self.instance.is_some() {
                    return PreviewAction::None;
                }
                PreviewAction::Task(self.activate_module(idx))
            }
            PreviewMessage::Event(PreviewEvent::OpenUrl(url)) => {
                if url.trim().starts_with('#') {
                    if let Some(inst) = &mut self.instance {
                        let task = inst.update(&self.ctx, PreviewEvent::OpenUrl(url));
                        return PreviewAction::Task(task.map(PreviewMessage::Event));
                    }
                    return PreviewAction::None;
                }
                PreviewAction::OpenUrl(url)
            }
            PreviewMessage::Event(PreviewEvent::CopyText(text)) => {
                self.copied_feedback =
                    Some(("Copied".to_string(), Instant::now() + COPIED_TOAST_DURATION));
                PreviewAction::CopyText(text)
            }
            PreviewMessage::Event(PreviewEvent::CopyImagePng(png)) => {
                self.copied_feedback = Some((
                    "Copied image".to_string(),
                    Instant::now() + COPIED_TOAST_DURATION,
                ));
                PreviewAction::CopyImagePng(png)
            }
            PreviewMessage::Event(PreviewEvent::SwitchToText) => {
                if let Some(idx) = self
                    .matching_modules
                    .iter()
                    .position(|m| m.label() == "Text")
                {
                    return PreviewAction::Task(self.activate_module(idx));
                }
                PreviewAction::None
            }
            PreviewMessage::Event(PreviewEvent::SwitchToHex) => {
                if let Some(idx) = self
                    .matching_modules
                    .iter()
                    .position(|m| m.prefers_binary())
                {
                    return PreviewAction::Task(self.activate_module(idx));
                }
                PreviewAction::None
            }
            PreviewMessage::Event(PreviewEvent::ApplyScroll { generation, x, y }) => {
                if generation == self.ctx.generation {
                    let task = iced::widget::operation::scroll_to(
                        iced::widget::Id::from(self.ctx.scroll_id.clone()),
                        iced::widget::operation::AbsoluteOffset { x, y },
                    )
                    .map(PreviewMessage::Event);
                    PreviewAction::Task(task)
                } else {
                    PreviewAction::None
                }
            }
            PreviewMessage::Event(ev) => {
                if let Some(instance) = &mut self.instance {
                    let task = instance.update(&self.ctx, ev).map(PreviewMessage::Event);
                    self.sync_dirty_config();
                    PreviewAction::Task(task)
                } else {
                    PreviewAction::None
                }
            }
        }
    }

    /// Handle a key press identically in both standalone `F3` windows and focused inline Quick View.
    pub fn handle_key(&mut self, key: Key, modifiers: Modifiers) -> PreviewAction {
        if let Some(instance) = &mut self.instance {
            let (handled, task) = instance.handle_key(&self.ctx, &key, modifiers);
            if handled {
                self.sync_dirty_config();
                return PreviewAction::Task(task.map(PreviewMessage::Event));
            }
        }

        if self.input_focused() {
            return PreviewAction::None;
        }

        if modifiers.is_empty() {
            match &key {
                Key::Named(Named::Escape) => {
                    self.cancel();
                    return PreviewAction::Close;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("q") => {
                    self.cancel();
                    return PreviewAction::Close;
                }
                Key::Character(c) if c.len() == 1 => {
                    if let Some(digit) = c.chars().next().and_then(|ch| ch.to_digit(10))
                        && (1..=9).contains(&digit)
                    {
                        let idx = (digit - 1) as usize;
                        if idx < self.matching_modules.len() && idx != self.active_idx {
                            return PreviewAction::Task(self.activate_module(idx));
                        }
                    }
                }
                _ => {}
            }
        }

        PreviewAction::None
    }

    /// Render the previewer with its compact top bar, active viewer body, and footer status.
    pub fn view(
        &self,
        palette: AppPalette,
        mode: PreviewHostMode,
        fonts: PreviewFonts<'_>,
    ) -> Element<'_, PreviewMessage> {
        let font_size = fonts.toolbar.clamped_size() as f32;
        let ui_font = crate::resolve_optional_font(fonts.toolbar);
        let mut header_name = text(self.entry.display_file_name())
            .size(font_size)
            .color(to_color(palette.window_fg));
        if let Some(f) = ui_font {
            header_name = header_name.font(f);
        }
        let mut header_row = row![header_name]
            .spacing(8)
            .align_y(Vertical::Center);

        if let Some(size) = self.entry.size_bytes {
            let mut size_text = text(format_size(size))
                .size((font_size - 1.0).max(8.0))
                .color(to_color(palette.muted_fg));
            if let Some(f) = ui_font {
                size_text = size_text.font(f);
            }
            header_row = header_row.push(size_text);
        }

        if let Some(mime) = &self.entry.mime_type {
            let mut mime_text = text(mime)
                .size((font_size - 1.0).max(8.0))
                .color(to_color(palette.muted_fg));
            if let Some(f) = ui_font {
                mime_text = mime_text.font(f);
            }
            header_row = header_row.push(mime_text);
        }

        if let Some((feedback, _)) = &self.copied_feedback {
            let toast = container(
                text(feedback.as_str())
                    .size((font_size - 2.0).max(10.0))
                    .color(to_color(palette.accent)),
            )
            .padding(Padding::from([1, 7]))
            .style(move |_| container::Style {
                background: Some(Background::Color(
                    to_color(palette.accent).scale_alpha(0.16),
                )),
                border: Border {
                    color: to_color(palette.accent).scale_alpha(0.55),
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            });
            header_row = header_row.push(toast);
        }

        header_row = header_row.push(Space::new().width(Length::Fill));

        for (idx, module) in self.matching_modules.iter().enumerate() {
            let active = idx == self.active_idx;
            let label = if idx < 9 {
                format!("[{}] {}", idx + 1, module.label())
            } else {
                module.label().to_string()
            };
            let mut btn_label = text(label).size((font_size - 1.0).max(8.0));
            if let Some(f) = ui_font {
                btn_label = btn_label.font(f);
            }
            let btn = button(btn_label)
                .padding(Padding::from([2, 8]))
                .style(tab_button_style(palette, active))
                .on_press(PreviewMessage::SelectModule(idx));
            header_row = header_row.push(btn);
        }

        let header = container(header_row)
            .width(Length::Fill)
            .padding(Padding::from([5, 10]))
            .style(toolbar_style(palette));

        let body: Element<'_, PreviewMessage> = if self.entry.kind.is_dir_like() {
            container(
                column![
                    text(self.entry.display_file_name())
                        .size(14)
                        .color(to_color(palette.view_fg)),
                    text("Directory — select a file to preview.")
                        .size(13)
                        .color(to_color(palette.muted_fg)),
                ]
                .spacing(6)
                .align_x(iced::Alignment::Center),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if let Some(instance) = &self.instance {
            instance.view(palette, fonts).map(PreviewMessage::Event)
        } else {
            container(
                text("Loading preview...")
                    .size(13)
                    .color(to_color(palette.muted_fg)),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        };

        let content = column![
            header,
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            container(body).width(Length::Fill).height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        match mode {
            PreviewHostMode::Standalone => container(content)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(panel_frame_style(palette, false))
                .into(),
            PreviewHostMode::Inline { focused } => container(content)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(panel_frame_style(palette, focused))
                .into(),
        }
    }
}

fn clamp_pinch_factor(factor: f32) -> Option<f32> {
    if !factor.is_finite() || factor <= 0.0 {
        return None;
    }
    Some(factor.clamp(0.5, 2.0))
}

#[cfg(test)]
mod tests {
    use super::clamp_pinch_factor;

    #[test]
    fn clamp_pinch_factor_guards_invalid_and_extreme_values() {
        assert_eq!(clamp_pinch_factor(f32::NAN), None);
        assert_eq!(clamp_pinch_factor(f32::INFINITY), None);
        assert_eq!(clamp_pinch_factor(0.0), None);
        assert_eq!(clamp_pinch_factor(-1.5), None);
        assert_eq!(clamp_pinch_factor(0.1), Some(0.5));
        assert_eq!(clamp_pinch_factor(5.0), Some(2.0));
        assert_eq!(clamp_pinch_factor(1.25), Some(1.25));
    }
}
