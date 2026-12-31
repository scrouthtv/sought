use crate::cursor::{
    is_word_char, primary_modifier, SelectableSpansWidget, StyledRun, TextCursorState, TextPos,
};
use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{load_document_task, search_utf8_stream};
use crate::styles::{divider_style, to_color};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{column, container, markdown, scrollable, text, Id, Space};
use iced::{Element, Font, Length, Padding, Task};
use sought_fs::{format_size, FileEntry};
use sought_theme::AppPalette;
use std::cell::{Cell, RefCell};

/// Built-in Markdown viewer accepting `text/markdown`, `text/x-markdown`, and `.md`/`.markdown` files.
pub struct MarkdownModule;

impl PreviewModule for MarkdownModule {
    fn label(&self) -> &'static str {
        "Markdown"
    }

    fn priority(&self) -> u8 {
        70
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["text/markdown", "text/x-markdown"]
    }

    fn matches(&self, mime: Option<&str>, entry: &FileEntry) -> bool {
        if self
            .accepted_mimes()
            .iter()
            .any(|p| crate::registry::mime_matches(p, mime))
        {
            return true;
        }
        matches!(
            entry.ext.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "mdown" | "mkd"
        )
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(MarkdownInstance::default())
    }

    fn supports_search(&self, _mime: Option<&str>, _entry: &FileEntry) -> bool {
        true
    }

    fn search_text(
        &self,
        fs: &dyn sought_fs::FileSystem,
        entry: &FileEntry,
        query: &SearchQuery,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<SearchOutcome, String> {
        search_utf8_stream(fs, &entry.path, query, cancel)
    }
}

#[derive(Default)]
enum MarkdownState {
    #[default]
    Loading,
    Progress {
        loaded: u64,
        total: Option<u64>,
    },
    TooLarge {
        file_size: u64,
        limit_bytes: u64,
    },
    Ready {
        items: Vec<markdown::Item>,
        blocks: Vec<String>,
    },
    Error(String),
}

#[derive(Default)]
struct MarkdownInstance {
    state: MarkdownState,
    bytes_len: u64,
    scroll_id: String,
    scroll_y: f32,
    viewport_height: f32,
    content_height: f32,
    cursor: TextCursorState,
}

fn spans_to_plain(md_text: &markdown::Text, style: markdown::Style) -> String {
    md_text
        .spans(style)
        .iter()
        .map(|s| s.text.as_ref())
        .collect()
}

pub(crate) fn collect_markdown_blocks(items: &[markdown::Item], style: markdown::Style) -> Vec<String> {
    struct BlockCollector {
        blocks: RefCell<Vec<String>>,
    }

    impl<'a> markdown::Viewer<'a, PreviewEvent> for BlockCollector {
        fn on_link_click(url: markdown::Uri) -> PreviewEvent {
            PreviewEvent::OpenUrl(url.to_string())
        }

        fn heading(
            &self,
            settings: markdown::Settings,
            _level: &'a markdown::HeadingLevel,
            md_text: &'a markdown::Text,
            _index: usize,
        ) -> Element<'a, PreviewEvent> {
            self.blocks
                .borrow_mut()
                .push(spans_to_plain(md_text, settings.style));
            Space::new().into()
        }

        fn paragraph(
            &self,
            settings: markdown::Settings,
            md_text: &markdown::Text,
        ) -> Element<'a, PreviewEvent> {
            self.blocks
                .borrow_mut()
                .push(spans_to_plain(md_text, settings.style));
            Space::new().into()
        }

        fn code_block(
            &self,
            settings: markdown::Settings,
            _language: Option<&'a str>,
            _code: &'a str,
            lines: &'a [markdown::Text],
        ) -> Element<'a, PreviewEvent> {
            let mut blocks = self.blocks.borrow_mut();
            for line in lines {
                blocks.push(spans_to_plain(line, settings.style));
            }
            Space::new().into()
        }
    }

    let settings = markdown::Settings::with_text_size(14, style);
    let collector = BlockCollector {
        blocks: RefCell::new(Vec::new()),
    };
    let _ = markdown::view_with(items, settings, &collector);
    collector.blocks.into_inner()
}

#[cfg(feature = "image")]
pub(crate) enum LocalImageHandle {
    Raster(iced::widget::image::Handle),
    Svg(iced::widget::svg::Handle),
}

pub(crate) struct SelectableMarkdownViewer<'b> {
    pub(crate) palette: AppPalette,
    pub(crate) cursor: &'b TextCursorState,
    pub(crate) block_lens: Vec<usize>,
    pub(crate) next_idx: Cell<usize>,
    #[cfg(feature = "image")]
    pub(crate) local_images: Option<&'b std::collections::HashMap<String, LocalImageHandle>>,
}

impl<'b> SelectableMarkdownViewer<'b> {
    fn render_block<'a>(
        &self,
        md_text: &markdown::Text,
        settings: markdown::Settings,
        default_size: f32,
        default_font: Font,
        bold: bool,
    ) -> Element<'a, PreviewEvent> {
        let idx = self.next_idx.get();
        self.next_idx.set(idx + 1);
        let spans = md_text.spans(settings.style);
        let mut runs: Vec<StyledRun> = Vec::with_capacity(spans.len());
        let mut plain_chars = 0usize;
        for sp in spans.iter() {
            let mut font = sp.font.unwrap_or(default_font);
            if bold {
                font.weight = iced::font::Weight::Bold;
            }
            let size = sp.size.map(|p| p.0).unwrap_or(default_size);
            let color = sp.color.unwrap_or_else(|| to_color(self.palette.view_fg));
            let link = sp.link.as_ref().map(|u| u.to_string());
            plain_chars += sp.text.chars().count();
            runs.push(StyledRun {
                text: sp.text.as_ref().to_string(),
                font,
                size,
                color,
                link,
            });
        }
        let line_len = self.block_lens.get(idx).copied().unwrap_or(plain_chars);
        let is_current = idx == self.cursor.cursor.line;
        let cursor_col = is_current.then_some(self.cursor.cursor.col);
        let sel_range = self.cursor.selection_char_range_for_line(idx, line_len);
        let line_h = (default_size * 1.45).max(18.0);
        SelectableSpansWidget::new(
            idx,
            runs,
            default_font,
            default_size,
            line_h,
            text::Wrapping::WordOrGlyph,
            self.palette,
            cursor_col,
            sel_range,
            is_current,
            self.cursor.dragging,
            self.cursor.modifiers,
        )
        .into()
    }
}

impl<'a> markdown::Viewer<'a, PreviewEvent> for SelectableMarkdownViewer<'a> {
    fn on_link_click(url: markdown::Uri) -> PreviewEvent {
        PreviewEvent::OpenUrl(url.to_string())
    }

    fn image(
        &self,
        settings: markdown::Settings,
        url: &'a markdown::Uri,
        title: &'a str,
        alt: &markdown::Text,
    ) -> Element<'a, PreviewEvent> {
        #[cfg(feature = "image")]
        if let Some(images) = self.local_images
            && let Some(handle) = images.get(url.as_str())
        {
            return match handle {
                LocalImageHandle::Raster(h) => iced::widget::image(h.clone())
                    .content_fit(iced::ContentFit::Contain)
                    .width(Length::Shrink)
                    .height(Length::Shrink)
                    .into(),
                LocalImageHandle::Svg(h) => iced::widget::svg(h.clone())
                    .content_fit(iced::ContentFit::Contain)
                    .width(Length::Shrink)
                    .height(Length::Shrink)
                    .into(),
            };
        }
        let alt_plain = spans_to_plain(alt, settings.style);
        let label = if !alt_plain.trim().is_empty() {
            format!("[Image: {alt_plain}]")
        } else if !title.trim().is_empty() {
            format!("[Image: {title}]")
        } else {
            format!("[Image: {url}]")
        };
        container(
            text(label)
                .size(settings.text_size.0 * 0.9)
                .color(to_color(self.palette.muted_fg)),
        )
        .padding(Padding::from([4, 8]))
        .into()
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        level: &'a markdown::HeadingLevel,
        md_text: &'a markdown::Text,
        _index: usize,
    ) -> Element<'a, PreviewEvent> {
        let base = settings.text_size.0;
        let size = match level {
            markdown::HeadingLevel::H1 => base * 2.0,
            markdown::HeadingLevel::H2 => base * 1.6,
            markdown::HeadingLevel::H3 => base * 1.35,
            markdown::HeadingLevel::H4 => base * 1.15,
            _ => base * 1.05,
        };
        self.render_block(md_text, settings, size, Font::DEFAULT, true)
    }

    fn paragraph(
        &self,
        settings: markdown::Settings,
        md_text: &markdown::Text,
    ) -> Element<'a, PreviewEvent> {
        self.render_block(md_text, settings, settings.text_size.0, Font::DEFAULT, false)
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        _language: Option<&'a str>,
        _code: &'a str,
        lines: &'a [markdown::Text],
    ) -> Element<'a, PreviewEvent> {
        let mut col = column![].spacing(1).width(Length::Fill);
        for line in lines {
            col = col.push(self.render_block(
                line,
                settings,
                settings.text_size.0 * 0.92,
                Font::MONOSPACE,
                false,
            ));
        }
        container(col)
            .width(Length::Fill)
            .padding(Padding::from([8, 12]))
            .style(iced::widget::container::rounded_box)
            .into()
    }
}

impl MarkdownInstance {
    fn blocks(&self) -> &[String] {
        match &self.state {
            MarkdownState::Ready { blocks, .. } => blocks.as_slice(),
            _ => &[],
        }
    }

    fn block_len(&self, idx: usize) -> usize {
        self.blocks()
            .get(idx)
            .map(|s| s.chars().count())
            .unwrap_or(0)
    }

    fn ensure_cursor_visible(&self) -> Task<PreviewEvent> {
        let count = self.blocks().len();
        if count == 0 || self.content_height <= 0.0 {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let approx_y =
            (self.cursor.cursor.line as f32 / count.max(1) as f32) * self.content_height;
        let max_scroll = (self.content_height - vp_h).max(0.0);
        let new_y = if approx_y < self.scroll_y {
            approx_y.clamp(0.0, max_scroll)
        } else if approx_y + 30.0 > self.scroll_y + vp_h {
            (approx_y + 30.0 - vp_h).clamp(0.0, max_scroll)
        } else {
            return Task::none();
        };
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        )
    }

    fn move_cursor(&mut self, target: TextPos, extend: bool) -> Task<PreviewEvent> {
        let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
        self.cursor
            .move_to(target, extend, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
        self.ensure_cursor_visible()
    }

    fn step_left(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if !extend && let Some((start, _)) = self.cursor.selection_range() {
            self.cursor.clear_selection();
            self.cursor.cursor = start;
            return self.ensure_cursor_visible();
        }
        let next = if self.cursor.cursor.col > 0 {
            TextPos {
                line: self.cursor.cursor.line,
                col: self.cursor.cursor.col - 1,
            }
        } else if self.cursor.cursor.line > 0 {
            let prev = self.cursor.cursor.line - 1;
            TextPos {
                line: prev,
                col: self.block_len(prev),
            }
        } else {
            self.cursor.cursor
        };
        self.move_cursor(next, extend)
    }

    fn step_right(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if !extend && let Some((_, end)) = self.cursor.selection_range() {
            self.cursor.clear_selection();
            self.cursor.cursor = end;
            return self.ensure_cursor_visible();
        }
        let count = self.blocks().len();
        if count == 0 {
            return Task::none();
        }
        let line_len = self.block_len(self.cursor.cursor.line);
        let next = if self.cursor.cursor.col < line_len {
            TextPos {
                line: self.cursor.cursor.line,
                col: self.cursor.cursor.col + 1,
            }
        } else if self.cursor.cursor.line + 1 < count {
            TextPos {
                line: self.cursor.cursor.line + 1,
                col: 0,
            }
        } else {
            self.cursor.cursor
        };
        self.move_cursor(next, extend)
    }

    fn step_word_left(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        if self.cursor.cursor.col == 0 {
            return self.step_left(extend);
        }
        let chars: Vec<char> = self.blocks()[self.cursor.cursor.line].chars().collect();
        let mut col = self.cursor.cursor.col.min(chars.len());
        while col > 0 && !is_word_char(chars[col - 1]) {
            col -= 1;
        }
        while col > 0 && is_word_char(chars[col - 1]) {
            col -= 1;
        }
        self.move_cursor(
            TextPos {
                line: self.cursor.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_word_right(&mut self, extend: bool) -> Task<PreviewEvent> {
        self.cursor.preferred_col = None;
        let line_len = self.block_len(self.cursor.cursor.line);
        if self.cursor.cursor.col >= line_len {
            return self.step_right(extend);
        }
        let chars: Vec<char> = self.blocks()[self.cursor.cursor.line].chars().collect();
        let mut col = self.cursor.cursor.col.min(chars.len());
        while col < chars.len() && is_word_char(chars[col]) {
            col += 1;
        }
        while col < chars.len() && !is_word_char(chars[col]) {
            col += 1;
        }
        self.move_cursor(
            TextPos {
                line: self.cursor.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_vertical(&mut self, delta: isize, extend: bool) -> Task<PreviewEvent> {
        let count = self.blocks().len();
        if count == 0 {
            return Task::none();
        }
        let desired_col = self.cursor.preferred_col.unwrap_or(self.cursor.cursor.col);
        self.cursor.preferred_col = Some(desired_col);
        let target_line = if delta < 0 {
            self.cursor.cursor.line.saturating_sub(delta.unsigned_abs())
        } else {
            self.cursor.cursor.line.saturating_add(delta as usize).min(count - 1)
        };
        let target_col = desired_col.min(self.block_len(target_line));
        self.move_cursor(
            TextPos {
                line: target_line,
                col: target_col,
            },
            extend,
        )
    }
}

impl PreviewInstance for MarkdownInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.state = MarkdownState::Loading;
        self.cursor.reset();
        load_document_task(ctx, false)
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.cursor.modifiers = modifiers;
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::DocumentProgress {
                generation,
                bytes_loaded,
                total_size,
            } if generation == ctx.generation => {
                self.state = MarkdownState::Progress {
                    loaded: bytes_loaded,
                    total: total_size,
                };
                Task::none()
            }
            PreviewEvent::DocumentTooLarge {
                generation,
                file_size,
                limit_bytes,
            } if generation == ctx.generation => {
                self.state = MarkdownState::TooLarge {
                    file_size,
                    limit_bytes,
                };
                Task::none()
            }
            PreviewEvent::DocumentLoaded { generation, bytes } if generation == ctx.generation => {
                self.bytes_len = bytes.len() as u64;
                let source = String::from_utf8_lossy(&bytes);
                let items: Vec<markdown::Item> = markdown::parse(&source).collect();
                let style = markdown::Style::from_palette(iced::Theme::Dark.palette());
                let blocks = collect_markdown_blocks(&items, style);
                self.cursor.reset();
                self.state = MarkdownState::Ready { items, blocks };
                Task::none()
            }
            PreviewEvent::TextCursorPress { line, col, extend } => {
                let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
                self.cursor
                    .press(line, col, extend, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
                Task::none()
            }
            PreviewEvent::TextCursorDrag { line, col } => {
                let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
                self.cursor
                    .drag(line, col, lens.len(), |i| lens.get(i).copied().unwrap_or(0));
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                self.cursor.drag_end();
                Task::none()
            }
            PreviewEvent::LoadError {
                generation,
                message,
            } if generation == ctx.generation => {
                if message != "Cancelled" {
                    self.state = MarkdownState::Error(message);
                }
                Task::none()
            }
            PreviewEvent::ForceLoad => {
                self.state = MarkdownState::Loading;
                load_document_task(ctx, true)
            }
            PreviewEvent::Scrolled(vp) => {
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_height = vp.bounds().height;
                self.content_height = vp.content_bounds().height;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, _ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let max_scroll = (self.content_height - vp_h).max(0.0);
        let new_y = if max_scroll > 0.0 {
            (self.scroll_y + delta_y).clamp(0.0, max_scroll)
        } else {
            (self.scroll_y + delta_y).max(0.0)
        };
        self.scroll_y = new_y;
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        )
    }

    fn handle_key(
        &mut self,
        _ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        if self.blocks().is_empty() {
            return (false, Task::none());
        }
        let primary = primary_modifier();

        if modifiers.is_empty() {
            match key {
                Key::Named(Named::Escape) => {
                    if self.cursor.has_selection() {
                        self.cursor.clear_selection();
                        return (true, Task::none());
                    }
                    return (false, Task::none());
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(false)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(-1, false)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(1, false)),
                Key::Named(Named::PageUp) => return (true, self.step_vertical(-5, false)),
                Key::Named(Named::PageDown) => return (true, self.step_vertical(5, false)),
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(target, false));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: self.block_len(self.cursor.cursor.line),
                    };
                    return (true, self.move_cursor(target, false));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(true)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(-1, true)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(1, true)),
                Key::Named(Named::PageUp) => return (true, self.step_vertical(-5, true)),
                Key::Named(Named::PageDown) => return (true, self.step_vertical(5, true)),
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(target, true));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.cursor.line,
                        col: self.block_len(self.cursor.cursor.line),
                    };
                    return (true, self.move_cursor(target, true));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == primary || modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    return (true, self.move_cursor(TextPos::default(), false));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = self.blocks().len().saturating_sub(1);
                    let target = TextPos {
                        line: last,
                        col: self.block_len(last),
                    };
                    return (true, self.move_cursor(target, false));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(false)),
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    let lens: Vec<usize> = self.blocks().iter().map(|s| s.chars().count()).collect();
                    self.cursor
                        .select_all(lens.len(), |i| lens.get(i).copied().unwrap_or(0));
                    return (true, Task::none());
                }
                Key::Character(c) if c.eq_ignore_ascii_case("c") && modifiers == primary => {
                    if let Some(selected) = self
                        .cursor
                        .selected_text(self.blocks().len(), |i| self.blocks()[i].as_str())
                    {
                        return (true, Task::done(PreviewEvent::CopyText(selected)));
                    }
                    return (true, Task::none());
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == (primary | Modifiers::SHIFT)
            || modifiers == (Modifiers::CTRL | Modifiers::SHIFT)
        {
            match key {
                Key::Named(Named::Home) => {
                    self.cursor.preferred_col = None;
                    return (true, self.move_cursor(TextPos::default(), true));
                }
                Key::Named(Named::End) => {
                    self.cursor.preferred_col = None;
                    let last = self.blocks().len().saturating_sub(1);
                    let target = TextPos {
                        line: last,
                        col: self.block_len(last),
                    };
                    return (true, self.move_cursor(target, true));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(true)),
                _ => return (false, Task::none()),
            }
        }

        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, _font: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        match &self.state {
            MarkdownState::Loading => container(
                text("Loading markdown...")
                    .size(13)
                    .color(to_color(palette.muted_fg)),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into(),
            MarkdownState::Progress { loaded, total } => {
                let msg = match total {
                    Some(t) => format!(
                        "Loading markdown... {} / {}",
                        format_size(*loaded),
                        format_size(*t)
                    ),
                    None => format!("Loading markdown... {}", format_size(*loaded)),
                };
                container(text(msg).size(13).color(to_color(palette.muted_fg)))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            }
            MarkdownState::TooLarge {
                file_size,
                limit_bytes,
            } => {
                let msg = format!(
                    "This markdown file is {} (auto-load limit is {}).",
                    format_size(*file_size),
                    format_size(*limit_bytes)
                );
                column![
                    container(text(msg).size(13).color(to_color(palette.view_fg))).padding(12),
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                ]
                .into()
            }
            MarkdownState::Error(err) => container(
                text(err)
                    .size(13)
                    .color(to_color(palette.danger_fg)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
            MarkdownState::Ready { items, blocks } => {
                let md_theme = if palette.is_dark {
                    iced::Theme::Dark
                } else {
                    iced::Theme::Light
                };
                let style = markdown::Style::from_palette(md_theme.palette());
                let settings = markdown::Settings::with_text_size(14, style);
                let viewer = SelectableMarkdownViewer {
                    palette,
                    cursor: &self.cursor,
                    block_lens: blocks.iter().map(|s| s.chars().count()).collect(),
                    next_idx: Cell::new(0),
                    #[cfg(feature = "image")]
                    local_images: None,
                };
                let content = markdown::view_with(items, settings, &viewer);
                scrollable(container(content).padding(Padding::from([12, 16])).width(Length::Fill))
                    .id(self.scroll_id.clone())
                    .on_scroll(PreviewEvent::Scrolled)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            }
        }
    }

    fn status_text(&self) -> String {
        let base = if self.bytes_len > 0 {
            format_size(self.bytes_len)
        } else {
            String::new()
        };
        if self.blocks().is_empty() {
            return base;
        }
        let pos = format!(
            "Blk {}, Col {}",
            self.cursor.cursor.line + 1,
            self.cursor.cursor.col + 1
        );
        if self.cursor.has_selection() {
            let sel = self.cursor.selected_char_count(|i| self.block_len(i));
            format!("{base}  |  {pos}  |  Sel {sel} chars")
        } else {
            format!("{base}  |  {pos}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> PreviewContext {
        let fs: std::sync::Arc<dyn sought_fs::FileSystem> =
            std::sync::Arc::new(sought_fs::MockFs::new(true));
        PreviewContext {
            fs,
            path: std::path::PathBuf::from("/README.md"),
            mime: Some("text/markdown".to_string()),
            size_bytes: Some(64),
            config: sought_config::PreviewConfig::default(),
            generation: 1,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            scroll_id: "md-test-scroll".to_string(),
        }
    }

    #[test]
    fn markdown_block_extraction_selection_and_escape() {
        let mut inst = MarkdownInstance::default();
        let ctx = test_ctx();
        let source = b"# Heading\n\nParagraph with [link](https://example.com) text.\n\n- First item\n- Second item\n";
        let _ = inst.update(
            &ctx,
            PreviewEvent::DocumentLoaded {
                generation: 1,
                bytes: source.to_vec(),
            },
        );
        assert!(inst.blocks().len() >= 4);
        assert_eq!(inst.blocks()[0], "Heading");

        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::SHIFT);
        assert_eq!(
            inst.cursor
                .selected_text(inst.blocks().len(), |i| inst.blocks()[i].as_str())
                .as_deref(),
            Some("Heading")
        );

        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(handled);
        assert!(!inst.cursor.has_selection());
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(!handled);
    }
}
