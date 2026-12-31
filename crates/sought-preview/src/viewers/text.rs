use crate::registry::{
    is_likely_binary, PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome,
    SearchQuery,
};
use crate::stream::{read_chunk_task, search_utf8_stream, sniff_binary_sample_ref};
use crate::styles::{control_button_style, divider_style, tab_button_style, to_color};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self as adv_text, Paragraph as _, Text as AdvText};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::mouse;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{button, column, container, row, scrollable, text, Id, Space};
use iced::{
    Background, Border, Element, Event, Font, Length, Padding, Point, Rectangle, Shadow, Size, Task,
};
use sought_fs::format_size;
use sought_theme::AppPalette;

const LINE_HEIGHT: f32 = 18.0;
const OVERSCAN_LINES: usize = 20;
const MAX_DISPLAY_LINE_CHARS: usize = 2048;
/// Approximate monospace advance width relative to font size for virtualization estimates.
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
const CONTENT_H_PADDING: f32 = 20.0;

fn primary_modifier() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct TextPos {
    pub(crate) line: usize,
    pub(crate) col: usize,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn char_idx_to_byte_idx(s: &str, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn byte_idx_to_char_idx(s: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(s.len());
    // Find the nearest valid UTF-8 char boundary <= clamped.
    let mut b = clamped;
    while b > 0 && !s.is_char_boundary(b) {
        b -= 1;
    }
    s[..b].chars().count()
}

/// Built-in plain-text viewer accepting all MIME types (`*/*`) with virtualized rendering
/// and on-demand chunked streaming.
pub struct TextModule;

impl PreviewModule for TextModule {
    fn label(&self) -> &'static str {
        "Text"
    }

    fn priority(&self) -> u8 {
        10
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["*/*"]
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(TextInstance::default())
    }

    fn supports_search(&self, _mime: Option<&str>, _entry: &sought_fs::FileEntry) -> bool {
        true
    }

    fn search_text(
        &self,
        fs: &dyn sought_fs::FileSystem,
        entry: &sought_fs::FileEntry,
        query: &SearchQuery,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<SearchOutcome, String> {
        if let Some(sample) = sniff_binary_sample_ref(fs, &entry.path, 4096)
            && is_likely_binary(&sample)
        {
            return Ok(SearchOutcome::Unsupported);
        }
        search_utf8_stream(fs, &entry.path, query, cancel)
    }
}

#[derive(Default)]
struct TextInstance {
    bytes_loaded: u64,
    total_size: Option<u64>,
    eof: bool,
    loading: bool,
    error: Option<String>,
    lines: Vec<String>,
    partial_line: String,
    partial_line_chars: usize,
    pending_cr: bool,
    scroll_x: f32,
    scroll_y: f32,
    viewport_width: f32,
    viewport_height: f32,
    content_width: f32,
    word_wrap: bool,
    scroll_id: String,
    cursor: TextPos,
    anchor: Option<TextPos>,
    preferred_col: Option<usize>,
    dragging: bool,
    modifiers: Modifiers,
}

pub(crate) fn is_unsafe_display_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}'
                | '\u{2029}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
        )
}

pub(crate) fn text_scrollable_direction(word_wrap: bool) -> scrollable::Direction {
    if word_wrap {
        scrollable::Direction::Vertical(scrollable::Scrollbar::default())
    } else {
        scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        }
    }
}

pub(crate) fn chars_per_row(available_width: f32, font_size: f32) -> usize {
    let char_w = (font_size * MONO_CHAR_WIDTH_RATIO).max(4.0);
    (available_width.max(char_w) / char_w).floor().max(1.0) as usize
}

pub(crate) fn estimate_visual_rows(char_len: usize, chars_per_row: usize) -> usize {
    if chars_per_row == 0 {
        return 1;
    }
    char_len.max(1).div_ceil(chars_per_row)
}

/// Compute `(first, last, top_space, bottom_space)` for a virtualized word-wrapped list.
pub(crate) fn wrapped_visible_range<F>(
    total_lines: usize,
    scroll_y: f32,
    vp_h: f32,
    line_h: f32,
    chars_per_row: usize,
    line_chars: F,
) -> (usize, usize, f32, f32)
where
    F: Fn(usize) -> usize,
{
    if total_lines == 0 {
        return (0, 0, 0.0, 0.0);
    }
    let start_y = (scroll_y - OVERSCAN_LINES as f32 * line_h).max(0.0);
    let end_y = scroll_y + vp_h + OVERSCAN_LINES as f32 * line_h;

    let mut y = 0.0;
    let mut first = 0usize;
    let mut first_y = 0.0;
    let mut found_first = false;
    let mut last = total_lines;
    let mut last_y = 0.0;
    let mut found_last = false;

    for idx in 0..total_lines {
        let h = estimate_visual_rows(line_chars(idx), chars_per_row) as f32 * line_h;
        if !found_first && y + h > start_y {
            first = idx;
            first_y = y;
            found_first = true;
        }
        y += h;
        if found_first && !found_last && y >= end_y {
            last = idx + 1;
            last_y = y;
            found_last = true;
        }
    }

    if !found_first {
        first = total_lines;
        first_y = y;
        last = total_lines;
        last_y = y;
    } else if !found_last {
        last = total_lines;
        last_y = y;
    }

    let bottom_space = (y - last_y).max(0.0);
    (first, last, first_y, bottom_space)
}

pub(crate) fn wrap_toggle_button(palette: AppPalette, active: bool) -> Element<'static, PreviewEvent> {
    button(text("Wrap").size(12))
        .padding(Padding::from([2, 8]))
        .style(tab_button_style(palette, active))
        .on_press(PreviewEvent::ToggleWordWrap)
        .into()
}

impl TextInstance {
    fn flush_partial(&mut self) {
        self.lines.push(std::mem::take(&mut self.partial_line));
        self.partial_line_chars = 0;
    }

    fn push_display_char(&mut self, c: char) {
        self.partial_line.push(c);
        self.partial_line_chars += 1;
        if self.partial_line_chars >= MAX_DISPLAY_LINE_CHARS {
            self.flush_partial();
        }
    }

    fn append_bytes(&mut self, chunk: &[u8]) {
        let text = String::from_utf8_lossy(chunk);
        for c in text.chars() {
            if self.pending_cr {
                self.pending_cr = false;
                if c == '\n' {
                    self.flush_partial();
                    continue;
                }
                // Bare CR (not followed by LF): sanitize so cosmic-text never sees a
                // multi-paragraph bidi split inside a single line.
                self.push_display_char('·');
            }

            match c {
                '\n' => self.flush_partial(),
                '\r' => self.pending_cr = true,
                '\t' => {
                    for _ in 0..4 {
                        self.push_display_char(' ');
                    }
                }
                c if is_unsafe_display_char(c) => self.push_display_char('·'),
                c => self.push_display_char(c),
            }
        }
    }

    fn displayed_line_count(&self) -> usize {
        self.lines.len() + usize::from(!self.partial_line.is_empty())
    }

    fn line_at(&self, idx: usize) -> &str {
        if idx < self.lines.len() {
            self.lines[idx].as_str()
        } else {
            self.partial_line.as_str()
        }
    }

    fn line_char_len(&self, idx: usize) -> usize {
        if idx >= self.displayed_line_count() {
            0
        } else {
            self.line_at(idx).chars().count()
        }
    }

    fn end_pos(&self) -> TextPos {
        let count = self.displayed_line_count();
        if count == 0 {
            TextPos::default()
        } else {
            let last = count - 1;
            TextPos {
                line: last,
                col: self.line_char_len(last),
            }
        }
    }

    fn clamp_pos(&self, pos: TextPos) -> TextPos {
        let count = self.displayed_line_count();
        if count == 0 {
            return TextPos::default();
        }
        let line = pos.line.min(count - 1);
        let col = pos.col.min(self.line_char_len(line));
        TextPos { line, col }
    }

    fn selection_range(&self) -> Option<(TextPos, TextPos)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    fn selection_char_range_for_line(&self, line: usize) -> Option<(usize, usize)> {
        let (start, end) = self.selection_range()?;
        if line < start.line || line > end.line {
            return None;
        }
        let line_len = self.line_char_len(line);
        let s = if line == start.line {
            start.col.min(line_len)
        } else {
            0
        };
        let e = if line == end.line {
            end.col.min(line_len)
        } else {
            line_len
        };
        Some((s, e))
    }

    fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        if self.displayed_line_count() == 0 {
            return None;
        }
        let mut out = String::new();
        for line_idx in start.line..=end.line {
            if line_idx > start.line {
                out.push('\n');
            }
            let s = self.line_at(line_idx);
            let sc = if line_idx == start.line { start.col } else { 0 };
            let ec = if line_idx == end.line {
                end.col
            } else {
                s.chars().count()
            };
            let sb = char_idx_to_byte_idx(s, sc);
            let eb = char_idx_to_byte_idx(s, ec);
            if sb <= eb && eb <= s.len() {
                out.push_str(&s[sb..eb]);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn selected_char_count(&self) -> usize {
        let Some((start, end)) = self.selection_range() else {
            return 0;
        };
        if start.line == end.line {
            return end.col.saturating_sub(start.col);
        }
        let mut total = self.line_char_len(start.line).saturating_sub(start.col) + 1;
        for line in (start.line + 1)..end.line {
            total += self.line_char_len(line) + 1;
        }
        total + end.col
    }

    fn move_cursor(&mut self, ctx: &PreviewContext, target: TextPos, extend: bool) -> Task<PreviewEvent> {
        let target = self.clamp_pos(target);
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = target;
        self.ensure_cursor_visible(ctx)
    }

    fn step_left(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.preferred_col = None;
        if !extend && let Some((start, _)) = self.selection_range() {
            self.anchor = None;
            self.cursor = start;
            return self.ensure_cursor_visible(ctx);
        }
        let next = if self.cursor.col > 0 {
            TextPos {
                line: self.cursor.line,
                col: self.cursor.col - 1,
            }
        } else if self.cursor.line > 0 {
            let prev = self.cursor.line - 1;
            TextPos {
                line: prev,
                col: self.line_char_len(prev),
            }
        } else {
            self.cursor
        };
        self.move_cursor(ctx, next, extend)
    }

    fn step_right(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.preferred_col = None;
        if !extend && let Some((_, end)) = self.selection_range() {
            self.anchor = None;
            self.cursor = end;
            return self.ensure_cursor_visible(ctx);
        }
        let count = self.displayed_line_count();
        if count == 0 {
            return Task::none();
        }
        let line_len = self.line_char_len(self.cursor.line);
        let next = if self.cursor.col < line_len {
            TextPos {
                line: self.cursor.line,
                col: self.cursor.col + 1,
            }
        } else if self.cursor.line + 1 < count {
            TextPos {
                line: self.cursor.line + 1,
                col: 0,
            }
        } else {
            self.cursor
        };
        self.move_cursor(ctx, next, extend)
    }

    fn step_word_left(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.preferred_col = None;
        if self.cursor.col == 0 {
            return self.step_left(ctx, extend);
        }
        let chars: Vec<char> = self.line_at(self.cursor.line).chars().collect();
        let mut col = self.cursor.col.min(chars.len());
        while col > 0 && !is_word_char(chars[col - 1]) {
            col -= 1;
        }
        while col > 0 && is_word_char(chars[col - 1]) {
            col -= 1;
        }
        self.move_cursor(
            ctx,
            TextPos {
                line: self.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_word_right(&mut self, ctx: &PreviewContext, extend: bool) -> Task<PreviewEvent> {
        self.preferred_col = None;
        let line_len = self.line_char_len(self.cursor.line);
        if self.cursor.col >= line_len {
            return self.step_right(ctx, extend);
        }
        let chars: Vec<char> = self.line_at(self.cursor.line).chars().collect();
        let mut col = self.cursor.col.min(chars.len());
        while col < chars.len() && is_word_char(chars[col]) {
            col += 1;
        }
        while col < chars.len() && !is_word_char(chars[col]) {
            col += 1;
        }
        self.move_cursor(
            ctx,
            TextPos {
                line: self.cursor.line,
                col,
            },
            extend,
        )
    }

    fn step_vertical(&mut self, ctx: &PreviewContext, delta: isize, extend: bool) -> Task<PreviewEvent> {
        let count = self.displayed_line_count();
        if count == 0 {
            return Task::none();
        }
        let desired_col = self.preferred_col.unwrap_or(self.cursor.col);
        self.preferred_col = Some(desired_col);
        let target_line = if delta < 0 {
            self.cursor.line.saturating_sub(delta.unsigned_abs())
        } else {
            self.cursor.line.saturating_add(delta as usize).min(count - 1)
        };
        let target_col = desired_col.min(self.line_char_len(target_line));
        self.move_cursor(
            ctx,
            TextPos {
                line: target_line,
                col: target_col,
            },
            extend,
        )
    }

    fn ensure_cursor_visible(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        let count = self.displayed_line_count();
        if count == 0 {
            return Task::none();
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let vp_w = if self.viewport_width > 0.0 {
            self.viewport_width
        } else {
            800.0
        };
        let top_pad = 6.0;
        let line_top = if self.word_wrap {
            let font_size = 13.0;
            let cpr = chars_per_row(vp_w - CONTENT_H_PADDING, font_size);
            let mut y = top_pad;
            for idx in 0..self.cursor.line {
                y += estimate_visual_rows(self.line_char_len(idx), cpr) as f32 * LINE_HEIGHT;
            }
            let sub_row = self.cursor.col / cpr.max(1);
            y + sub_row as f32 * LINE_HEIGHT
        } else {
            top_pad + self.cursor.line as f32 * LINE_HEIGHT
        };
        let line_bottom = line_top + LINE_HEIGHT;

        let mut new_y = self.scroll_y;
        if line_top < new_y {
            new_y = (line_top - top_pad).max(0.0);
        } else if line_bottom > new_y + vp_h {
            new_y = (line_bottom - vp_h + top_pad).max(0.0);
        }

        let mut new_x = if self.word_wrap { 0.0 } else { self.scroll_x };
        if !self.word_wrap {
            let char_w = 13.0 * MONO_CHAR_WIDTH_RATIO;
            let caret_x = 10.0 + self.cursor.col as f32 * char_w;
            if caret_x < new_x + 10.0 {
                new_x = (caret_x - 20.0).max(0.0);
            } else if caret_x > new_x + vp_w - 20.0 {
                new_x = (caret_x - vp_w + 30.0).max(0.0);
            }
            let max_scroll_x = (self.content_width - vp_w).max(0.0);
            if max_scroll_x > 0.0 {
                new_x = new_x.min(max_scroll_x);
            }
        }

        self.scroll_x = new_x;
        self.scroll_y = new_y;
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: new_x, y: new_y },
        );

        let near_bottom = self.cursor.line + 40 >= count;
        if near_bottom && !self.loading && !self.eof {
            self.loading = true;
            let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
            return Task::batch([scroll_task, read_chunk_task(ctx, self.bytes_loaded, chunk_bytes)]);
        }
        scroll_task
    }

    fn toggle_word_wrap(&mut self) -> Task<PreviewEvent> {
        self.word_wrap = !self.word_wrap;
        self.scroll_x = 0.0;
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset {
                x: 0.0,
                y: self.scroll_y,
            },
        )
    }
}

struct TextLineWidget<'a> {
    line_idx: usize,
    content: &'a str,
    font: Font,
    font_size: f32,
    line_height: f32,
    wrapping: text::Wrapping,
    palette: AppPalette,
    cursor_col: Option<usize>,
    sel_range: Option<(usize, usize)>,
    is_current_line: bool,
    dragging: bool,
    modifiers: Modifiers,
}

#[derive(Default)]
struct TextLineState {
    paragraph: adv_text::paragraph::Plain<<iced::Renderer as adv_text::Renderer>::Paragraph>,
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for TextLineWidget<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<TextLineState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(TextLineState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            if matches!(self.wrapping, text::Wrapping::None) {
                Length::Shrink
            } else {
                Length::Fill
            },
            Length::Shrink,
        )
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<TextLineState>();
        let display = if self.content.is_empty() {
            " "
        } else {
            self.content
        };
        let bounds = if matches!(self.wrapping, text::Wrapping::None) {
            Size::new(f32::INFINITY, self.line_height)
        } else {
            Size::new(limits.max().width, f32::INFINITY)
        };
        state.paragraph.update(AdvText {
            content: display,
            bounds,
            size: self.font_size.into(),
            line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
            font: self.font,
            align_x: adv_text::Alignment::Left,
            align_y: Vertical::Top,
            shaping: adv_text::Shaping::Advanced,
            wrapping: self.wrapping,
        });
        let min = state.paragraph.min_bounds();
        let width = if matches!(self.wrapping, text::Wrapping::None) {
            min.width.max(1.0)
        } else {
            limits.max().width
        };
        let height = min.height.max(self.line_height);
        layout::Node::new(Size::new(width, height))
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, PreviewEvent>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let hit_col = |pos: Point| -> usize {
            if self.content.is_empty() {
                return 0;
            }
            let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
            if local.x <= 0.0 && local.y <= self.line_height {
                return 0;
            }
            let state = tree.state.downcast_ref::<TextLineState>();
            let raw = state.paragraph.raw();
            match raw.hit_test(local) {
                Some(hit) => byte_idx_to_char_idx(self.content, hit.cursor()),
                None => {
                    if local.y < 0.0 {
                        0
                    } else {
                        self.content.chars().count()
                    }
                }
            }
        };

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds) {
                    let col = hit_col(pos);
                    shell.publish(PreviewEvent::TextCursorPress {
                        line: self.line_idx,
                        col,
                        extend: self.modifiers.shift(),
                    });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if self.dragging && bounds.contains(*position) {
                    let col = hit_col(*position);
                    shell.publish(PreviewEvent::TextCursorDrag {
                        line: self.line_idx,
                        col,
                    });
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.dragging => {
                shell.publish(PreviewEvent::CursorDragEnd);
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }
        let state = tree.state.downcast_ref::<TextLineState>();
        use iced::advanced::Renderer as _;

        // Subtle current-line highlight.
        if self.is_current_line {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(to_color(self.palette.accent).scale_alpha(0.08)),
            );
        }

        // Draw selection highlight using span_bounds when a selection intersects this line.
        if let Some((sel_start, sel_end)) = self.sel_range {
            let sel_color = Background::Color(to_color(self.palette.selection_bg).scale_alpha(0.5));
            if self.content.is_empty() {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(bounds.position(), Size::new(6.0, self.line_height)),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    sel_color,
                );
            } else if sel_start < sel_end {
                let sb = char_idx_to_byte_idx(self.content, sel_start);
                let eb = char_idx_to_byte_idx(self.content, sel_end);
                let spans = [
                    adv_text::Span::new(&self.content[..sb]),
                    adv_text::Span::new(&self.content[sb..eb]),
                    adv_text::Span::new(&self.content[eb..]),
                ];
                let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(AdvText {
                    content: &spans,
                    bounds: bounds.size(),
                    size: self.font_size.into(),
                    line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
                    font: self.font,
                    align_x: adv_text::Alignment::Left,
                    align_y: Vertical::Top,
                    shaping: adv_text::Shaping::Advanced,
                    wrapping: self.wrapping,
                });
                for rect in p.span_bounds(1) {
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle::new(
                                Point::new(bounds.x + rect.x, bounds.y + rect.y),
                                rect.size(),
                            ),
                            border: Border::default(),
                            shadow: Shadow::default(),
                            snap: true,
                        },
                        sel_color,
                    );
                }
            }
        }

        // Draw the text itself.
        adv_text::Renderer::fill_paragraph(
            renderer,
            state.paragraph.raw(),
            bounds.position(),
            to_color(self.palette.view_fg),
            *viewport,
        );

        // Draw read-only caret bar.
        if let Some(col) = self.cursor_col {
            let caret_pos = if self.content.is_empty() {
                Point::new(bounds.x, bounds.y)
            } else {
                let byte_idx = char_idx_to_byte_idx(self.content, col);
                let raw = state.paragraph.raw();
                if let Some(pt) = raw.grapheme_position(0, byte_idx) {
                    Point::new(bounds.x + pt.x, bounds.y + pt.y)
                } else {
                    // End of line or wrapped fallback using span bounds.
                    let spans = [
                        adv_text::Span::new(&self.content[..byte_idx]),
                        adv_text::Span::new(&self.content[byte_idx..]),
                    ];
                    let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(
                        AdvText {
                            content: &spans,
                            bounds: bounds.size(),
                            size: self.font_size.into(),
                            line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
                            font: self.font,
                            align_x: adv_text::Alignment::Left,
                            align_y: Vertical::Top,
                            shaping: adv_text::Shaping::Advanced,
                            wrapping: self.wrapping,
                        },
                    );
                    if let Some(last) = p.span_bounds(0).last() {
                        Point::new(bounds.x + last.x + last.width, bounds.y + last.y)
                    } else if let Some(first) = p.span_bounds(1).first() {
                        Point::new(bounds.x + first.x, bounds.y + first.y)
                    } else {
                        Point::new(bounds.x + raw.min_bounds().width, bounds.y)
                    }
                }
            };
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(caret_pos, Size::new(2.0, self.line_height)),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(to_color(self.palette.accent)),
            );
        }
    }
}

impl<'a> From<TextLineWidget<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: TextLineWidget<'a>) -> Self {
        Element::new(widget)
    }
}

impl PreviewInstance for TextInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.loading = true;
        self.error = None;
        self.bytes_loaded = 0;
        self.eof = false;
        self.lines.clear();
        self.partial_line.clear();
        self.partial_line_chars = 0;
        self.pending_cr = false;
        self.cursor = TextPos::default();
        self.anchor = None;
        self.preferred_col = None;
        self.dragging = false;
        let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
        read_chunk_task(ctx, 0, chunk_bytes)
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::ChunkLoaded {
                generation,
                offset,
                bytes,
                total_size,
                eof,
                ..
            } if generation == ctx.generation => {
                self.loading = false;
                if offset == 0 {
                    self.lines.clear();
                    self.partial_line.clear();
                    self.partial_line_chars = 0;
                    self.pending_cr = false;
                    self.bytes_loaded = 0;
                    self.cursor = TextPos::default();
                    self.anchor = None;
                    self.preferred_col = None;
                    self.dragging = false;
                }
                self.bytes_loaded = offset + bytes.len() as u64;
                self.total_size = total_size;
                self.eof = eof;
                self.append_bytes(&bytes);
                Task::none()
            }
            PreviewEvent::LoadError {
                generation,
                message,
            } if generation == ctx.generation => {
                self.loading = false;
                if message != "Cancelled" {
                    self.error = Some(message);
                }
                Task::none()
            }
            PreviewEvent::LoadMore => {
                if self.loading || self.eof {
                    return Task::none();
                }
                self.loading = true;
                let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                read_chunk_task(ctx, self.bytes_loaded, chunk_bytes)
            }
            PreviewEvent::ToggleWordWrap => self.toggle_word_wrap(),
            PreviewEvent::TextCursorPress { line, col, extend } => {
                self.preferred_col = None;
                self.dragging = true;
                let pos = self.clamp_pos(TextPos { line, col });
                if extend {
                    if self.anchor.is_none() {
                        self.anchor = Some(self.cursor);
                    }
                } else {
                    self.anchor = Some(pos);
                }
                self.cursor = pos;
                Task::none()
            }
            PreviewEvent::TextCursorDrag { line, col } => {
                if !self.dragging {
                    return Task::none();
                }
                let pos = self.clamp_pos(TextPos { line, col });
                if self.anchor.is_none() {
                    self.anchor = Some(self.cursor);
                }
                self.cursor = pos;
                self.preferred_col = None;
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                self.dragging = false;
                if self.anchor == Some(self.cursor) {
                    self.anchor = None;
                }
                Task::none()
            }
            PreviewEvent::Scrolled(vp) => {
                self.scroll_x = vp.absolute_offset().x;
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_width = vp.bounds().width;
                self.viewport_height = vp.bounds().height;
                self.content_width = vp.content_bounds().width;
                let content_h = vp.content_bounds().height;
                let near_bottom =
                    content_h > 0.0 && self.scroll_y + self.viewport_height >= content_h * 0.85;
                if near_bottom && !self.loading && !self.eof {
                    self.loading = true;
                    let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                    return read_chunk_task(ctx, self.bytes_loaded, chunk_bytes);
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let total_lines = self.displayed_line_count();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let max_scroll = (total_lines as f32 * LINE_HEIGHT + 12.0 - vp_h).max(0.0);
        let new_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
        self.scroll_y = new_y;
        let x = if self.word_wrap { 0.0 } else { self.scroll_x };
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x, y: new_y },
        );
        let near_bottom = max_scroll > 0.0 && new_y >= max_scroll * 0.85;
        if near_bottom && !self.loading && !self.eof {
            self.loading = true;
            let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
            return Task::batch([scroll_task, read_chunk_task(ctx, self.bytes_loaded, chunk_bytes)]);
        }
        scroll_task
    }

    fn handle_key(
        &mut self,
        ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        let primary = primary_modifier();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let page_lines = ((vp_h / LINE_HEIGHT).floor() as isize).saturating_sub(2).max(1);

        if modifiers.is_empty() {
            match key {
                Key::Named(Named::Escape) => {
                    if self.has_selection() {
                        self.anchor = None;
                        self.dragging = false;
                        return (true, Task::none());
                    }
                    return (false, Task::none());
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(ctx, false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(ctx, false)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(ctx, -1, false)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(ctx, 1, false)),
                Key::Named(Named::PageUp) => {
                    return (true, self.step_vertical(ctx, -page_lines, false));
                }
                Key::Named(Named::PageDown) => {
                    return (true, self.step_vertical(ctx, page_lines, false));
                }
                Key::Named(Named::Home) => {
                    self.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(ctx, target, false));
                }
                Key::Named(Named::End) => {
                    self.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.line,
                        col: self.line_char_len(self.cursor.line),
                    };
                    return (true, self.move_cursor(ctx, target, false));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                    return (true, self.toggle_word_wrap());
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::ArrowLeft) => return (true, self.step_left(ctx, true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_right(ctx, true)),
                Key::Named(Named::ArrowUp) => return (true, self.step_vertical(ctx, -1, true)),
                Key::Named(Named::ArrowDown) => return (true, self.step_vertical(ctx, 1, true)),
                Key::Named(Named::PageUp) => {
                    return (true, self.step_vertical(ctx, -page_lines, true));
                }
                Key::Named(Named::PageDown) => {
                    return (true, self.step_vertical(ctx, page_lines, true));
                }
                Key::Named(Named::Home) => {
                    self.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.line,
                        col: 0,
                    };
                    return (true, self.move_cursor(ctx, target, true));
                }
                Key::Named(Named::End) => {
                    self.preferred_col = None;
                    let target = TextPos {
                        line: self.cursor.line,
                        col: self.line_char_len(self.cursor.line),
                    };
                    return (true, self.move_cursor(ctx, target, true));
                }
                _ => return (false, Task::none()),
            }
        }

        if modifiers == primary || modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::Home) => {
                    self.preferred_col = None;
                    return (true, self.move_cursor(ctx, TextPos::default(), false));
                }
                Key::Named(Named::End) => {
                    self.preferred_col = None;
                    let end = self.end_pos();
                    return (true, self.move_cursor(ctx, end, false));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(ctx, false)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(ctx, false)),
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers == primary => {
                    let end = self.end_pos();
                    self.anchor = Some(TextPos::default());
                    self.cursor = end;
                    self.preferred_col = None;
                    return (true, Task::none());
                }
                Key::Character(c) if c.eq_ignore_ascii_case("c") && modifiers == primary => {
                    if let Some(selected) = self.selected_text() {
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
                    self.preferred_col = None;
                    return (true, self.move_cursor(ctx, TextPos::default(), true));
                }
                Key::Named(Named::End) => {
                    self.preferred_col = None;
                    let end = self.end_pos();
                    return (true, self.move_cursor(ctx, end, true));
                }
                Key::Named(Named::ArrowLeft) => return (true, self.step_word_left(ctx, true)),
                Key::Named(Named::ArrowRight) => return (true, self.step_word_right(ctx, true)),
                _ => return (false, Task::none()),
            }
        }

        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, font_spec: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        let font = crate::resolve_font(font_spec, Font::MONOSPACE);
        let font_size = font_spec.clamped_size() as f32;
        let line_h = crate::line_height_for_font_size(font_spec.clamped_size());
        if let Some(err) = &self.error {
            return container(
                text(err)
                    .size(13)
                    .color(to_color(palette.danger_fg)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        }

        let total_lines = self.displayed_line_count();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };

        let (first, last, top_space, bottom_space) = if self.word_wrap {
            let vp_w = if self.viewport_width > 0.0 {
                self.viewport_width
            } else {
                800.0
            };
            let cpr = chars_per_row(vp_w - CONTENT_H_PADDING, font_size);
            wrapped_visible_range(total_lines, self.scroll_y, vp_h, line_h, cpr, |idx| {
                self.line_at(idx).chars().count()
            })
        } else {
            let first = ((self.scroll_y / line_h).floor() as usize).saturating_sub(OVERSCAN_LINES);
            let visible_count = ((vp_h / line_h).ceil() as usize) + OVERSCAN_LINES * 2;
            let last = (first + visible_count).min(total_lines);
            let top_space = first as f32 * line_h;
            let bottom_space = (total_lines.saturating_sub(last)) as f32 * line_h;
            (first, last, top_space, bottom_space)
        };

        let mut list = column![]
            .width(if self.word_wrap {
                Length::Fill
            } else {
                Length::Shrink
            })
            .padding(Padding::from([6, 10]));
        if top_space > 0.0 {
            list = list.push(Space::new().height(top_space));
        }

        let wrapping = if self.word_wrap {
            text::Wrapping::WordOrGlyph
        } else {
            text::Wrapping::None
        };

        for idx in first..last {
            let line_str = self.line_at(idx);
            let is_current = idx == self.cursor.line;
            let cursor_col = is_current.then_some(self.cursor.col);
            let sel_range = self.selection_char_range_for_line(idx);
            let line_widget = TextLineWidget {
                line_idx: idx,
                content: line_str,
                font,
                font_size,
                line_height: line_h,
                wrapping,
                palette,
                cursor_col,
                sel_range,
                is_current_line: is_current,
                dragging: self.dragging,
                modifiers: self.modifiers,
            };
            list = list.push(line_widget);
        }

        if bottom_space > 0.0 {
            list = list.push(Space::new().height(bottom_space));
        }

        let body = scrollable(list)
            .id(self.scroll_id.clone())
            .direction(text_scrollable_direction(self.word_wrap))
            .on_scroll(PreviewEvent::Scrolled)
            .width(Length::Fill)
            .height(Length::Fill);

        let mut bar_row = row![
            text(self.status_text())
                .size(12)
                .color(to_color(palette.muted_fg)),
            Space::new().width(Length::Fill),
            wrap_toggle_button(palette, self.word_wrap),
        ]
        .align_y(Vertical::Center)
        .spacing(8);

        if !self.eof {
            let load_btn = button(
                text(if self.loading {
                    "Loading..."
                } else {
                    "Load more"
                })
                .size(12),
            )
            .padding(Padding::from([2, 8]))
            .style(control_button_style(palette))
            .on_press_maybe((!self.loading).then_some(PreviewEvent::LoadMore));
            bar_row = bar_row.push(load_btn);
        }

        let bar = container(bar_row)
            .padding(Padding::from([4, 10]))
            .width(Length::Fill);

        column![
            body,
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            bar,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn status_text(&self) -> String {
        let loaded = format_size(self.bytes_loaded);
        let base = match self.total_size {
            Some(total) if !self.eof => format!("Loaded {loaded} / {}", format_size(total)),
            Some(total) => format!("{} ({} lines)", format_size(total), self.displayed_line_count()),
            None => format!("{loaded} ({} lines)", self.displayed_line_count()),
        };
        let pos = format!("Ln {}, Col {}", self.cursor.line + 1, self.cursor.col + 1);
        if self.has_selection() {
            format!("{base}  |  {pos}  |  Sel {} chars", self.selected_char_count())
        } else {
            format!("{base}  |  {pos}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_bytes_sanitizes_control_and_bidi_paragraph_separators() {
        let mut inst = TextInstance::default();
        // Mix RTL Hebrew text with bare CR, ASCII RS (0x1E), NEL (U+0085), and U+2029
        // — bytes that otherwise crash cosmic-text's single-paragraph bidi assertion.
        let payload = "שלום\x1Ehello\rworld\u{0085}test\u{2029}end\r\nsecond\tline\n";
        inst.append_bytes(payload.as_bytes());

        assert_eq!(inst.lines.len(), 2);
        assert_eq!(inst.lines[0], "שלום·hello·world·test·end");
        assert_eq!(inst.lines[1], "second    line");
        assert!(inst
            .lines
            .iter()
            .all(|l| !l.chars().any(is_unsafe_display_char)));
    }

    #[test]
    fn append_bytes_wraps_very_long_binary_lines() {
        let mut inst = TextInstance::default();
        let blob = vec![b'A'; MAX_DISPLAY_LINE_CHARS * 2 + 5];
        inst.append_bytes(&blob);
        assert_eq!(inst.lines.len(), 2);
        assert_eq!(inst.partial_line.len(), 5);
    }

    #[test]
    fn wrapped_visible_range_estimates_multiline_offsets() {
        let lengths = [20usize, 100, 10, 50];
        let (first, last, top, bottom) =
            wrapped_visible_range(lengths.len(), 0.0, 500.0, 18.0, 20, |i| lengths[i]);
        assert_eq!(first, 0);
        assert_eq!(last, 4);
        assert_eq!(top, 0.0);
        assert_eq!(bottom, 0.0);

        // Single lines: 1, 5, 1, 3 rows (total 10 rows).
        assert_eq!(estimate_visual_rows(0, 20), 1);
        assert_eq!(estimate_visual_rows(20, 20), 1);
        assert_eq!(estimate_visual_rows(21, 20), 2);
        assert_eq!(estimate_visual_rows(100, 20), 5);
    }

    fn test_ctx() -> PreviewContext {
        let fs: std::sync::Arc<dyn sought_fs::FileSystem> =
            std::sync::Arc::new(sought_fs::MockFs::new(true));
        PreviewContext {
            fs,
            path: std::path::PathBuf::from("/long.txt"),
            mime: Some("text/plain".to_string()),
            size_bytes: Some(100),
            config: sought_config::PreviewConfig::default(),
            generation: 1,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            scroll_id: "test-scroll".to_string(),
        }
    }

    #[test]
    fn word_wrap_toggle_resets_horizontal_scroll() {
        let mut inst = TextInstance {
            scroll_x: 120.0,
            viewport_width: 400.0,
            content_width: 900.0,
            ..Default::default()
        };
        let ctx = test_ctx();

        let (handled, _) =
            inst.handle_key(&ctx, &Key::Character("w".into()), Modifiers::empty());
        assert!(handled);
        assert!(inst.word_wrap);
        assert_eq!(inst.scroll_x, 0.0);

        // Cursor navigation works in word-wrap mode as well.
        inst.append_bytes(b"hello world");
        let (handled, _) =
            inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::empty());
        assert!(handled);
        assert_eq!(inst.cursor, TextPos { line: 0, col: 1 });
    }

    #[test]
    fn text_cursor_movement_selection_and_escape() {
        let mut inst = TextInstance::default();
        inst.append_bytes(b"hello world\nhi\nthird line here");
        let ctx = test_ctx();

        // Right/Left & word jump
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::empty());
        assert_eq!(inst.cursor, TextPos { line: 0, col: 1 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::CTRL);
        assert_eq!(inst.cursor, TextPos { line: 0, col: 6 });

        // Sticky preferred_col across shorter line
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowDown), Modifiers::empty());
        assert_eq!(inst.cursor, TextPos { line: 1, col: 2 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowDown), Modifiers::empty());
        assert_eq!(inst.cursor, TextPos { line: 2, col: 6 });

        // Home/End & Ctrl+Home/Ctrl+End
        let _ = inst.handle_key(&ctx, &Key::Named(Named::Home), Modifiers::empty());
        assert_eq!(inst.cursor, TextPos { line: 2, col: 0 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::empty());
        assert_eq!(inst.cursor, TextPos { line: 2, col: 15 });
        let _ = inst.handle_key(&ctx, &Key::Named(Named::Home), Modifiers::CTRL);
        assert_eq!(inst.cursor, TextPos { line: 0, col: 0 });

        // Shift selection across multiple lines
        let _ = inst.handle_key(&ctx, &Key::Named(Named::End), Modifiers::SHIFT);
        assert_eq!(inst.selected_text().as_deref(), Some("hello world"));
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::SHIFT);
        let _ = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::SHIFT);
        assert_eq!(inst.selected_text().as_deref(), Some("hello world\nh"));

        // First Escape clears selection and is consumed; second Escape is NOT consumed.
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(handled);
        assert!(!inst.has_selection());
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(!handled);

        // Ctrl+A selects all loaded text
        let (handled, _) =
            inst.handle_key(&ctx, &Key::Character("a".into()), primary_modifier());
        assert!(handled);
        assert_eq!(
            inst.selected_text().as_deref(),
            Some("hello world\nhi\nthird line here")
        );

        // Mouse press, drag, release
        let _ = inst.update(
            &ctx,
            PreviewEvent::TextCursorPress {
                line: 0,
                col: 1,
                extend: false,
            },
        );
        let _ = inst.update(&ctx, PreviewEvent::TextCursorDrag { line: 0, col: 5 });
        let _ = inst.update(&ctx, PreviewEvent::CursorDragEnd);
        assert_eq!(inst.selected_text().as_deref(), Some("ello"));
    }
}
