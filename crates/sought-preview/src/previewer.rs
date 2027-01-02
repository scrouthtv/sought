use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, PreviewRegistry,
};
use crate::stream::{new_session, sniff_binary_sample};
use crate::styles::{divider_style, panel_frame_style, tab_button_style, to_color, toolbar_style};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Element, Length, Padding, Task};
use sought_config::{FontSpec, PreviewConfig};
use sought_fs::{FileEntry, FileSystem, format_size};
use sought_theme::AppPalette;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static NEXT_SCROLL_ID: AtomicU64 = AtomicU64::new(1);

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
        result: Result<bool, sought_fs::LookupError>,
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
    initial_error: Option<sought_fs::LookupError>,
    generation_counter: u64,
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
        Self::open_with_intent(
            registry,
            fs,
            entry,
            config,
            sought_fs::RequestIntent::Interactive,
        )
    }

    pub fn open_quick_view(
        registry: Arc<PreviewRegistry>,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
    ) -> (Self, Task<PreviewMessage>) {
        Self::open_with_intent(registry, fs, entry, config, sought_fs::RequestIntent::Hover)
    }

    fn open_with_intent(
        registry: Arc<PreviewRegistry>,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
        intent: sought_fs::RequestIntent,
    ) -> (Self, Task<PreviewMessage>) {
        let scroll_num = NEXT_SCROLL_ID.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let matching_modules = if entry.kind.is_dir_like() {
            Vec::new()
        } else {
            registry.matching_for(entry.mime_type.as_deref(), &entry)
        };
        let ctx = PreviewContext {
            fs,
            path: entry.path.clone(),
            mime: entry.mime_type.clone(),
            size_bytes: entry.size_bytes,
            config,
            generation: 1,
            cancel,
            intent,
            session: new_session(),
            scroll_id: format!("sought-preview-scroll-{scroll_num}"),
        };
        let mut previewer = Self {
            registry,
            entry,
            ctx,
            matching_modules,
            active_idx: 0,
            instance: None,
            initial_error: None,
            generation_counter: 1,
        };
        let task = previewer.start_initial_load();
        (previewer, task)
    }

    /// Replace the previewed entry (used by inline Quick View when the active panel cursor moves).
    /// Returns immediately with `Task::none()` if the entry path and filesystem are unchanged.
    pub fn set_entry(
        &mut self,
        fs: Arc<dyn FileSystem>,
        entry: FileEntry,
        config: PreviewConfig,
    ) -> Task<PreviewMessage> {
        let same_target = Arc::ptr_eq(&self.ctx.fs, &fs)
            && self.entry.path == entry.path
            && self.entry.modified == entry.modified
            && self.entry.size_bytes == entry.size_bytes
            && self.entry.kind == entry.kind;
        if same_target {
            self.ctx.config = config;
            let mime_changed = self.entry.mime_type != entry.mime_type;
            self.entry = entry;
            if !mime_changed || self.entry.kind.is_dir_like() {
                return Task::none();
            }
            // MIME enrichment is still the same source. Keep its replay prefix and cursor,
            // including when a MIME update makes a new viewer available.
            self.ctx.mime = self.entry.mime_type.clone();
            let current = self.matching_modules.get(self.active_idx).cloned();
            self.matching_modules = self
                .registry
                .matching_for(self.ctx.mime.as_deref(), &self.entry);
            if let Some(idx) = self.matching_modules.iter().position(|module| {
                current
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, module))
            }) && self.instance.is_some()
            {
                self.active_idx = idx;
                return Task::none();
            }
            self.cancel();
            self.generation_counter += 1;
            self.ctx.generation = self.generation_counter;
            self.ctx.cancel = Arc::new(AtomicBool::new(false));
            self.active_idx = 0;
            self.instance = None;
            self.initial_error = None;
            return self.start_initial_load();
        }
        self.cancel();
        self.generation_counter += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.matching_modules = if entry.kind.is_dir_like() {
            Vec::new()
        } else {
            self.registry
                .matching_for(entry.mime_type.as_deref(), &entry)
        };
        self.ctx = PreviewContext {
            fs,
            path: entry.path.clone(),
            mime: entry.mime_type.clone(),
            size_bytes: entry.size_bytes,
            config,
            generation: self.generation_counter,
            cancel,
            intent: sought_fs::RequestIntent::Hover,
            session: new_session(),
            scroll_id: self.ctx.scroll_id.clone(),
        };
        self.entry = entry;
        self.active_idx = 0;
        self.instance = None;
        self.initial_error = None;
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

    /// Keep active viewer modifiers synced with the host window.
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        if let Some(instance) = &mut self.instance {
            instance.set_modifiers(modifiers);
        }
    }

    /// Apply extra vertical scroll delta (for touchpad scroll acceleration).
    pub fn scroll_by(&mut self, delta_y: f32) -> Task<PreviewMessage> {
        if let Some(instance) = &mut self.instance {
            instance
                .scroll_by(&self.ctx, delta_y)
                .map(PreviewMessage::Event)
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
        self.matching_modules
            .get(self.active_idx)
            .map(|m| m.label())
    }

    fn start_initial_load(&mut self) -> Task<PreviewMessage> {
        if self.entry.kind.is_dir_like() || self.matching_modules.is_empty() {
            return Task::none();
        }
        // If a specialized viewer (priority > 10) matched, start it immediately without sniffing.
        if self.matching_modules[0].priority() > 10 {
            return self.activate_module(0);
        }
        // Otherwise sniff a small header off the UI thread to pick Text vs Hex.
        let ctx = self.ctx.clone();
        let generation = ctx.generation;
        crate::stream::run_on_worker(
            move || PreviewMessage::SniffReady {
                generation,
                result: sniff_binary_sample(&ctx),
            },
            move |error| PreviewMessage::SniffReady {
                generation,
                result: Err(sought_fs::LookupError::new(
                    sought_fs::LookupErrorKind::Other,
                    error.to_string(),
                )),
            },
        )
    }

    fn activate_module(&mut self, idx: usize) -> Task<PreviewMessage> {
        let Some(module) = self.matching_modules.get(idx).cloned() else {
            return Task::none();
        };
        self.ctx.cancel.store(true, Ordering::Release);
        self.generation_counter += 1;
        self.ctx.generation = self.generation_counter;
        self.ctx.cancel = Arc::new(AtomicBool::new(false));
        self.active_idx = idx;
        self.initial_error = None;
        let mut instance = module.create();
        let task = instance.start(&self.ctx).map(PreviewMessage::Event);
        self.instance = Some(instance);
        task
    }

    /// Process a [`PreviewMessage`] and return any host [`PreviewAction`].
    pub fn update(&mut self, message: PreviewMessage) -> PreviewAction {
        match message {
            PreviewMessage::Close => {
                self.cancel();
                PreviewAction::Close
            }
            PreviewMessage::SniffReady { generation, result } => {
                if generation != self.ctx.generation {
                    return PreviewAction::None;
                }
                let binary = match result {
                    Ok(binary) => binary,
                    Err(error) if error.kind == sought_fs::LookupErrorKind::Cancelled => {
                        return PreviewAction::None;
                    }
                    Err(error) => {
                        self.initial_error = Some(error);
                        return PreviewAction::None;
                    }
                };
                let idx = self.registry.default_index(&self.matching_modules, binary);
                PreviewAction::Task(self.activate_module(idx))
            }
            PreviewMessage::SelectModule(idx) => {
                if idx == self.active_idx && self.instance.is_some() {
                    return PreviewAction::None;
                }
                PreviewAction::Task(self.activate_module(idx))
            }
            PreviewMessage::Event(PreviewEvent::OpenUrl(url)) => PreviewAction::OpenUrl(url),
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
            PreviewMessage::Event(PreviewEvent::SourceError { generation, error }) => {
                if generation != self.ctx.generation
                    || error.kind == sought_fs::LookupErrorKind::Cancelled
                {
                    return PreviewAction::None;
                }
                self.update(PreviewMessage::Event(PreviewEvent::LoadError {
                    generation,
                    message: error.to_string(),
                }))
            }
            PreviewMessage::Event(ev) => {
                if let Some(instance) = &mut self.instance {
                    let task = instance.update(&self.ctx, ev).map(PreviewMessage::Event);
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
        font: &FontSpec,
    ) -> Element<'_, PreviewMessage> {
        let font_size = font.clamped_size() as f32;
        let ui_font = crate::resolve_optional_font(font);
        let mut header_name = text(self.entry.display_file_name())
            .size(font_size)
            .color(to_color(palette.window_fg));
        if let Some(f) = ui_font {
            header_name = header_name.font(f);
        }
        let mut header_row = row![header_name].spacing(8).align_y(Vertical::Center);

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
            instance.view(palette, font).map(PreviewMessage::Event)
        } else {
            container(
                text(
                    self.initial_error
                        .as_ref()
                        .map_or("Loading preview...", |error| error.detail.as_str()),
                )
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
    use super::*;

    #[test]
    fn old_sniff_result_cannot_start_a_viewer_for_the_new_entry() {
        let fs = sought_fs::MockFs::new(true);
        fs.add_file("/old", vec![0; 8000]);
        fs.add_file("/new", vec![b'a'; 8000]);
        let fs: Arc<dyn FileSystem> = Arc::new(fs);
        let old = fs.stat_entry(std::path::Path::new("/old")).unwrap();
        let new = fs.stat_entry(std::path::Path::new("/new")).unwrap();
        let (mut previewer, _old_task) = Previewer::open(
            Arc::new(crate::default_registry()),
            Arc::clone(&fs),
            old,
            PreviewConfig::default(),
        );
        let old_context = previewer.ctx.clone();
        let _new_task = previewer.set_entry(fs, new, PreviewConfig::default());
        assert!(old_context.cancel.load(Ordering::Acquire));
        assert!(matches!(
            previewer.update(PreviewMessage::SniffReady {
                generation: old_context.generation,
                result: Ok(true),
            }),
            PreviewAction::None
        ));
        assert!(previewer.instance.is_none());
        assert_eq!(previewer.entry().display_file_name(), "new");
    }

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
