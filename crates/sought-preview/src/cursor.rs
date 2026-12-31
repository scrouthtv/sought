use crate::registry::PreviewEvent;
use crate::styles::to_color;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self as adv_text, Paragraph as _, Text as AdvText};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::keyboard::Modifiers;
use iced::mouse;
use iced::widget::text;
use iced::{
    Background, Border, Color, Element, Event, Font, Length, Point, Rectangle, Shadow, Size,
};
use sought_theme::AppPalette;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

const MULTI_CLICK_WINDOW: Duration = Duration::from_millis(400);
const MULTI_CLICK_MAX_DIST_SQ: f32 = 36.0;

/// Platform primary shortcut modifier (`Command` on macOS, `Ctrl` elsewhere).
pub(crate) fn primary_modifier() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    }
}

pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub(crate) fn char_idx_to_byte_idx(s: &str, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

pub(crate) fn byte_idx_to_char_idx(s: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(s.len());
    let mut b = clamped;
    while b > 0 && !s.is_char_boundary(b) {
        b -= 1;
    }
    s[..b].chars().count()
}

/// Incremental UTF-8 chunk decoder that carries incomplete trailing multi-byte sequences
/// across fixed-size chunk boundaries so characters straddling a boundary are never
/// corrupted into `U+FFFD`.
#[derive(Debug, Default, Clone)]
pub(crate) struct Utf8ChunkDecoder {
    pending: [u8; 4],
    pending_len: usize,
}

impl Utf8ChunkDecoder {
    pub(crate) fn reset(&mut self) {
        self.pending_len = 0;
    }

    /// Decode `chunk` (combining with any pending bytes from the previous chunk) and push
    /// UTF-8 text into `out`. When `eof` is `true`, any remaining incomplete trailing bytes
    /// are emitted as `U+FFFD`.
    pub(crate) fn decode(&mut self, chunk: &[u8], eof: bool, out: &mut String) {
        if self.pending_len == 0 {
            self.decode_slice(chunk, eof, out);
            return;
        }
        let mut combined = Vec::with_capacity(self.pending_len + chunk.len());
        combined.extend_from_slice(&self.pending[..self.pending_len]);
        combined.extend_from_slice(chunk);
        self.pending_len = 0;
        self.decode_slice(&combined, eof, out);
    }

    fn decode_slice(&mut self, mut bytes: &[u8], eof: bool, out: &mut String) {
        while !bytes.is_empty() {
            match std::str::from_utf8(bytes) {
                Ok(valid) => {
                    out.push_str(valid);
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        // SAFETY: guaranteed valid UTF-8 up to `valid_up_to`.
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&bytes[..valid_up_to]) });
                    }
                    let rest = &bytes[valid_up_to..];
                    match err.error_len() {
                        Some(bad_len) => {
                            out.push(char::REPLACEMENT_CHARACTER);
                            bytes = &rest[bad_len..];
                        }
                        None => {
                            // Incomplete multi-byte sequence at end of chunk.
                            if eof {
                                out.push(char::REPLACEMENT_CHARACTER);
                            } else {
                                let n = rest.len().min(self.pending.len());
                                self.pending[..n].copy_from_slice(&rest[..n]);
                                self.pending_len = n;
                            }
                            break;
                        }
                    }
                }
            }
        }
    }
}

/// Ordered `(line, char_col)` position used by Text, Code, Markdown, and HTML read-only cursors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct TextPos {
    pub(crate) line: usize,
    pub(crate) col: usize,
}

/// Shared read-only cursor & arbitrary-length selection state for line/block text viewers.
#[derive(Debug, Clone, Default)]
pub(crate) struct TextCursorState {
    pub(crate) cursor: TextPos,
    pub(crate) anchor: Option<TextPos>,
    pub(crate) preferred_col: Option<usize>,
    pub(crate) dragging: bool,
    pub(crate) modifiers: Modifiers,
}

impl TextCursorState {
    pub(crate) fn reset(&mut self) {
        self.cursor = TextPos::default();
        self.anchor = None;
        self.preferred_col = None;
        self.dragging = false;
    }

    pub(crate) fn selection_range(&self) -> Option<(TextPos, TextPos)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    pub(crate) fn clear_selection(&mut self) {
        self.anchor = None;
        self.dragging = false;
    }

    pub(crate) fn selection_char_range_for_line(
        &self,
        line: usize,
        line_char_len: usize,
    ) -> Option<(usize, usize)> {
        let (start, end) = self.selection_range()?;
        if line < start.line || line > end.line {
            return None;
        }
        let s = if line == start.line {
            start.col.min(line_char_len)
        } else {
            0
        };
        let e = if line == end.line {
            end.col.min(line_char_len)
        } else {
            line_char_len
        };
        Some((s, e))
    }

    pub(crate) fn selected_char_count<F>(&self, line_len: F) -> usize
    where
        F: Fn(usize) -> usize,
    {
        let Some((start, end)) = self.selection_range() else {
            return 0;
        };
        if start.line == end.line {
            return end.col.saturating_sub(start.col);
        }
        let mut total = line_len(start.line).saturating_sub(start.col) + 1;
        for line in (start.line + 1)..end.line {
            total += line_len(line) + 1;
        }
        total + end.col
    }

    pub(crate) fn selected_text<'a, F>(&self, line_count: usize, line_at: F) -> Option<String>
    where
        F: Fn(usize) -> &'a str,
    {
        let (start, end) = self.selection_range()?;
        if line_count == 0 {
            return None;
        }
        let max_line = line_count - 1;
        let end_line = end.line.min(max_line);
        let start_line = start.line.min(end_line);
        let mut out = String::new();
        for line_idx in start_line..=end_line {
            if line_idx > start_line {
                out.push('\n');
            }
            let s = line_at(line_idx);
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

    pub(crate) fn clamp_pos<F>(&self, pos: TextPos, line_count: usize, line_len: F) -> TextPos
    where
        F: Fn(usize) -> usize,
    {
        if line_count == 0 {
            return TextPos::default();
        }
        let line = pos.line.min(line_count - 1);
        let col = pos.col.min(line_len(line));
        TextPos { line, col }
    }

    pub(crate) fn move_to<F>(
        &mut self,
        target: TextPos,
        extend: bool,
        line_count: usize,
        line_len: F,
    ) where
        F: Fn(usize) -> usize,
    {
        let target = self.clamp_pos(target, line_count, line_len);
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = target;
    }

    pub(crate) fn step_left<F>(&mut self, extend: bool, line_count: usize, line_len: F)
    where
        F: Fn(usize) -> usize,
    {
        self.preferred_col = None;
        if !extend && let Some((start, _)) = self.selection_range() {
            self.clear_selection();
            self.cursor = start;
            return;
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
                col: line_len(prev),
            }
        } else {
            self.cursor
        };
        self.move_to(next, extend, line_count, line_len);
    }

    pub(crate) fn step_right<F>(&mut self, extend: bool, line_count: usize, line_len: F)
    where
        F: Fn(usize) -> usize,
    {
        self.preferred_col = None;
        if !extend && let Some((_, end)) = self.selection_range() {
            self.clear_selection();
            self.cursor = end;
            return;
        }
        if line_count == 0 {
            return;
        }
        let cur_len = line_len(self.cursor.line);
        let next = if self.cursor.col < cur_len {
            TextPos {
                line: self.cursor.line,
                col: self.cursor.col + 1,
            }
        } else if self.cursor.line + 1 < line_count {
            TextPos {
                line: self.cursor.line + 1,
                col: 0,
            }
        } else {
            self.cursor
        };
        self.move_to(next, extend, line_count, line_len);
    }

    pub(crate) fn step_word_left<F>(
        &mut self,
        extend: bool,
        line_count: usize,
        cur_line_text: &str,
        line_len: F,
    ) where
        F: Fn(usize) -> usize,
    {
        self.preferred_col = None;
        if self.cursor.col == 0 {
            self.step_left(extend, line_count, line_len);
            return;
        }
        let chars: Vec<char> = cur_line_text.chars().collect();
        let mut col = self.cursor.col.min(chars.len());
        while col > 0 && !is_word_char(chars[col - 1]) {
            col -= 1;
        }
        while col > 0 && is_word_char(chars[col - 1]) {
            col -= 1;
        }
        self.move_to(
            TextPos {
                line: self.cursor.line,
                col,
            },
            extend,
            line_count,
            line_len,
        );
    }

    pub(crate) fn step_word_right<F>(
        &mut self,
        extend: bool,
        line_count: usize,
        cur_line_text: &str,
        line_len: F,
    ) where
        F: Fn(usize) -> usize,
    {
        self.preferred_col = None;
        let cur_len = line_len(self.cursor.line);
        if self.cursor.col >= cur_len {
            self.step_right(extend, line_count, line_len);
            return;
        }
        let chars: Vec<char> = cur_line_text.chars().collect();
        let mut col = self.cursor.col.min(chars.len());
        while col < chars.len() && is_word_char(chars[col]) {
            col += 1;
        }
        while col < chars.len() && !is_word_char(chars[col]) {
            col += 1;
        }
        self.move_to(
            TextPos {
                line: self.cursor.line,
                col,
            },
            extend,
            line_count,
            line_len,
        );
    }

    pub(crate) fn step_vertical<F>(
        &mut self,
        delta: isize,
        extend: bool,
        line_count: usize,
        line_len: F,
    ) where
        F: Fn(usize) -> usize,
    {
        if line_count == 0 {
            return;
        }
        let desired_col = self.preferred_col.unwrap_or(self.cursor.col);
        self.preferred_col = Some(desired_col);
        let target_line = if delta < 0 {
            self.cursor.line.saturating_sub(delta.unsigned_abs())
        } else {
            self.cursor
                .line
                .saturating_add(delta as usize)
                .min(line_count - 1)
        };
        let target_col = desired_col.min(line_len(target_line));
        self.move_to(
            TextPos {
                line: target_line,
                col: target_col,
            },
            extend,
            line_count,
            line_len,
        );
    }

    pub(crate) fn select_all<F>(&mut self, line_count: usize, line_len: F)
    where
        F: Fn(usize) -> usize,
    {
        if line_count == 0 {
            self.reset();
            return;
        }
        let last = line_count - 1;
        self.anchor = Some(TextPos::default());
        self.cursor = TextPos {
            line: last,
            col: line_len(last),
        };
        self.preferred_col = None;
    }

    /// Select the word around `(line, col)` on double-click (`clicks == 2`), or the entire
    /// line/block on triple-click (`clicks >= 3`).
    pub(crate) fn select_multi_click(
        &mut self,
        line: usize,
        col: usize,
        clicks: u8,
        line_count: usize,
        line_text: &str,
    ) {
        if line_count == 0 || line >= line_count {
            return;
        }
        self.preferred_col = None;
        self.dragging = false;
        let chars: Vec<char> = line_text.chars().collect();
        let len = chars.len();
        if clicks >= 3 {
            self.anchor = Some(TextPos { line, col: 0 });
            self.cursor = TextPos { line, col: len };
            return;
        }
        if len == 0 {
            self.anchor = None;
            self.cursor = TextPos { line, col: 0 };
            return;
        }
        let pivot = col.min(len - 1);
        let classify = |c: char| -> u8 {
            if is_word_char(c) {
                0
            } else if c.is_whitespace() {
                1
            } else {
                2
            }
        };
        let kind = classify(chars[pivot]);
        let mut start = pivot;
        while start > 0 && classify(chars[start - 1]) == kind {
            start -= 1;
        }
        let mut end = pivot + 1;
        while end < len && classify(chars[end]) == kind {
            end += 1;
        }
        self.anchor = Some(TextPos { line, col: start });
        self.cursor = TextPos { line, col: end };
    }

    pub(crate) fn press<F>(
        &mut self,
        line: usize,
        col: usize,
        extend: bool,
        line_count: usize,
        line_len: F,
    ) where
        F: Fn(usize) -> usize,
    {
        self.preferred_col = None;
        self.dragging = true;
        let pos = self.clamp_pos(TextPos { line, col }, line_count, line_len);
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = Some(pos);
        }
        self.cursor = pos;
    }

    pub(crate) fn drag<F>(&mut self, line: usize, col: usize, line_count: usize, line_len: F)
    where
        F: Fn(usize) -> usize,
    {
        if !self.dragging {
            return;
        }
        let pos = self.clamp_pos(TextPos { line, col }, line_count, line_len);
        if self.anchor.is_none() {
            self.anchor = Some(self.cursor);
        }
        self.cursor = pos;
        self.preferred_col = None;
    }

    pub(crate) fn drag_end(&mut self) {
        self.dragging = false;
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }
}

/// A single styled text run for [`SelectableSpansWidget`].
#[derive(Debug, Clone)]
pub(crate) struct StyledRun {
    pub(crate) text: String,
    pub(crate) font: Font,
    pub(crate) size: f32,
    pub(crate) color: Color,
    pub(crate) link: Option<String>,
}

#[allow(dead_code)]
fn build_plain_text(runs: &[StyledRun]) -> String {
    let total: usize = runs.iter().map(|r| r.text.len()).sum();
    let mut out = String::with_capacity(total);
    for r in runs {
        out.push_str(&r.text);
    }
    out
}

#[allow(dead_code)]
fn hash_runs(runs: &[StyledRun]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    runs.len().hash(&mut hasher);
    for r in runs {
        r.text.hash(&mut hasher);
        r.font.hash(&mut hasher);
        r.size.to_bits().hash(&mut hasher);
        r.color.r.to_bits().hash(&mut hasher);
        r.color.g.to_bits().hash(&mut hasher);
        r.color.b.to_bits().hash(&mut hasher);
        r.color.a.to_bits().hash(&mut hasher);
        r.link.hash(&mut hasher);
    }
    hasher.finish()
}

fn wrapping_tag(w: text::Wrapping) -> u8 {
    match w {
        text::Wrapping::None => 0,
        text::Wrapping::Word => 1,
        text::Wrapping::Glyph => 2,
        text::Wrapping::WordOrGlyph => 3,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParagraphCacheKey {
    runs_hash: u64,
    default_font: Font,
    default_size_bits: u32,
    line_height_bits: u32,
    wrapping: u8,
    layout_width_bits: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayCacheKey {
    runs_hash: u64,
    sel_range: Option<(usize, usize)>,
    cursor_col: Option<usize>,
    bounds_w_bits: u32,
    bounds_h_bits: u32,
}

/// Reusable read-only selectable multi-span text widget backed by `iced::advanced::text::Paragraph`.
///
/// - Uses `Alignment::Default` and `Shaping::Auto` so single-line RTL text never triggers the
///   `cosmic-text` infinite-width overflow bug and pure-ASCII lines take the fast shaping path.
/// - Caches shaped paragraphs, selection highlight rectangles, and caret position across frames
///   so `draw()` performs zero text shaping.
/// - Supports full-viewport-width hit boxes and vertical-band drag clamping when unwrapped,
///   plus double-click (word) and triple-click (line/block) selection.
pub(crate) struct SelectableSpansWidget {
    pub(crate) line_idx: usize,
    pub(crate) runs: Vec<StyledRun>,
    pub(crate) plain_text: String,
    pub(crate) plain_char_len: usize,
    pub(crate) runs_hash: u64,
    pub(crate) default_font: Font,
    pub(crate) default_size: f32,
    pub(crate) line_height: f32,
    pub(crate) wrapping: text::Wrapping,
    pub(crate) min_width: f32,
    pub(crate) palette: AppPalette,
    pub(crate) cursor_col: Option<usize>,
    pub(crate) sel_range: Option<(usize, usize)>,
    pub(crate) is_current_line: bool,
    pub(crate) dragging: bool,
    pub(crate) modifiers: Modifiers,
}

impl SelectableSpansWidget {
    #[allow(clippy::too_many_arguments, dead_code)]
    pub(crate) fn new(
        line_idx: usize,
        runs: Vec<StyledRun>,
        default_font: Font,
        default_size: f32,
        line_height: f32,
        wrapping: text::Wrapping,
        palette: AppPalette,
        cursor_col: Option<usize>,
        sel_range: Option<(usize, usize)>,
        is_current_line: bool,
        dragging: bool,
        modifiers: Modifiers,
    ) -> Self {
        let plain_text = build_plain_text(&runs);
        let plain_char_len = plain_text.chars().count();
        let runs_hash = hash_runs(&runs);
        Self {
            line_idx,
            runs,
            plain_text,
            plain_char_len,
            runs_hash,
            default_font,
            default_size,
            line_height,
            wrapping,
            min_width: 1.0,
            palette,
            cursor_col,
            sel_range,
            is_current_line,
            dragging,
            modifiers,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = min_width.max(1.0);
        self
    }

    fn build_adv_spans(&self) -> Vec<adv_text::Span<'_, String, Font>> {
        if self.runs.is_empty() {
            return vec![adv_text::Span::new(" ")
                .font(self.default_font)
                .size(self.default_size)
                .color(to_color(self.palette.view_fg))];
        }
        self.runs
            .iter()
            .map(|r| {
                let mut sp = adv_text::Span::new(r.text.as_str())
                    .font(r.font)
                    .size(r.size)
                    .color(r.color);
                if let Some(link) = &r.link {
                    sp = sp.link(link.clone());
                }
                sp
            })
            .collect()
    }
}

#[derive(Default)]
struct SelectableSpansState {
    paragraph: <iced::Renderer as adv_text::Renderer>::Paragraph,
    para_key: Option<ParagraphCacheKey>,
    min_bounds: Size,
    overlay_key: Option<OverlayCacheKey>,
    sel_rects: Vec<Rectangle>,
    caret_offset: Option<Point>,
    pressed_link: Option<(String, Point)>,
    last_click: Option<(Instant, Point, u8)>,
}

impl SelectableSpansState {
    fn ensure_overlays(&mut self, widget: &SelectableSpansWidget, laid_out_size: Size) {
        let key = OverlayCacheKey {
            runs_hash: widget.runs_hash,
            sel_range: widget.sel_range,
            cursor_col: widget.cursor_col,
            bounds_w_bits: laid_out_size.width.to_bits(),
            bounds_h_bits: laid_out_size.height.to_bits(),
        };
        if self.overlay_key == Some(key) {
            return;
        }
        self.overlay_key = Some(key);
        self.sel_rects.clear();
        self.caret_offset = None;

        // Compute selection highlight rectangles once per state/layout change.
        if let Some((sel_start, sel_end)) = widget.sel_range {
            if widget.plain_text.is_empty() {
                self.sel_rects.push(Rectangle::new(
                    Point::ORIGIN,
                    Size::new(6.0, widget.line_height),
                ));
            } else if sel_start < sel_end {
                let sb = char_idx_to_byte_idx(&widget.plain_text, sel_start);
                let eb = char_idx_to_byte_idx(&widget.plain_text, sel_end);
                let spans = [
                    adv_text::Span::new(&widget.plain_text[..sb]),
                    adv_text::Span::new(&widget.plain_text[sb..eb]),
                    adv_text::Span::new(&widget.plain_text[eb..]),
                ];
                let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(
                    AdvText {
                        content: &spans,
                        bounds: laid_out_size,
                        size: widget.default_size.into(),
                        line_height: adv_text::LineHeight::Absolute(widget.line_height.into()),
                        font: widget.default_font,
                        align_x: adv_text::Alignment::Default,
                        align_y: Vertical::Top,
                        shaping: adv_text::Shaping::Auto,
                        wrapping: widget.wrapping,
                    },
                );
                self.sel_rects.extend(p.span_bounds(1));
            }
        }

        // Compute caret offset once per state/layout change.
        if let Some(col) = widget.cursor_col {
            let offset = if widget.plain_text.is_empty() {
                Point::ORIGIN
            } else {
                let byte_idx = char_idx_to_byte_idx(&widget.plain_text, col);
                if let Some(pt) = self.paragraph.grapheme_position(0, byte_idx) {
                    pt
                } else {
                    let spans = [
                        adv_text::Span::new(&widget.plain_text[..byte_idx]),
                        adv_text::Span::new(&widget.plain_text[byte_idx..]),
                    ];
                    let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(
                        AdvText {
                            content: &spans,
                            bounds: laid_out_size,
                            size: widget.default_size.into(),
                            line_height: adv_text::LineHeight::Absolute(widget.line_height.into()),
                            font: widget.default_font,
                            align_x: adv_text::Alignment::Default,
                            align_y: Vertical::Top,
                            shaping: adv_text::Shaping::Auto,
                            wrapping: widget.wrapping,
                        },
                    );
                    if let Some(last) = p.span_bounds(0).last() {
                        Point::new(last.x + last.width, last.y)
                    } else if let Some(first) = p.span_bounds(1).first() {
                        Point::new(first.x, first.y)
                    } else {
                        Point::new(self.min_bounds.width, 0.0)
                    }
                }
            };
            self.caret_offset = Some(offset);
        }
    }
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for SelectableSpansWidget {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<SelectableSpansState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(SelectableSpansState::default())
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
        let state = tree.state.downcast_mut::<SelectableSpansState>();
        let unwrapped = matches!(self.wrapping, text::Wrapping::None);
        let layout_width = if unwrapped {
            f32::INFINITY
        } else {
            limits.max().width
        };
        let key = ParagraphCacheKey {
            runs_hash: self.runs_hash,
            default_font: self.default_font,
            default_size_bits: self.default_size.to_bits(),
            line_height_bits: self.line_height.to_bits(),
            wrapping: wrapping_tag(self.wrapping),
            layout_width_bits: layout_width.to_bits(),
        };

        if state.para_key != Some(key) {
            let bounds = if unwrapped {
                Size::new(f32::INFINITY, self.line_height)
            } else {
                Size::new(limits.max().width, f32::INFINITY)
            };
            let spans = self.build_adv_spans();
            state.paragraph = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans(
                AdvText {
                    content: spans.as_slice(),
                    bounds,
                    size: self.default_size.into(),
                    line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
                    font: self.default_font,
                    align_x: adv_text::Alignment::Default,
                    align_y: Vertical::Top,
                    shaping: adv_text::Shaping::Auto,
                    wrapping: self.wrapping,
                },
            );
            state.min_bounds = state.paragraph.min_bounds();
            state.para_key = Some(key);
            state.overlay_key = None;
        }

        let width = if unwrapped {
            state.min_bounds.width.max(self.min_width).max(1.0)
        } else {
            limits.max().width
        };
        let height = state.min_bounds.height.max(self.line_height);
        let laid_out_size = Size::new(width, height);
        state.ensure_overlays(self, laid_out_size);
        layout::Node::new(laid_out_size)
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
        let state = tree.state.downcast_mut::<SelectableSpansState>();
        let unwrapped = matches!(self.wrapping, text::Wrapping::None);
        let text_width = state.min_bounds.width;
        let hit_col =
            |paragraph: &<iced::Renderer as adv_text::Renderer>::Paragraph, pos: Point| -> usize {
                if self.plain_text.is_empty() {
                    return 0;
                }
                let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
                if local.x <= 0.0 && (unwrapped || local.y <= self.line_height) {
                    return 0;
                }
                if unwrapped && local.x >= text_width {
                    return self.plain_char_len;
                }
                match paragraph.hit_test(local) {
                    Some(hit) => byte_idx_to_char_idx(&self.plain_text, hit.cursor()),
                    None => {
                        if local.y < 0.0 || local.x <= 0.0 {
                            0
                        } else {
                            self.plain_char_len
                        }
                    }
                }
            };

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds) {
                    let now = Instant::now();
                    let clicks = if let Some((prev_t, prev_pos, prev_count)) = state.last_click
                        && now.duration_since(prev_t) <= MULTI_CLICK_WINDOW
                        && {
                            let dx = pos.x - prev_pos.x;
                            let dy = pos.y - prev_pos.y;
                            dx * dx + dy * dy <= MULTI_CLICK_MAX_DIST_SQ
                        } {
                        if prev_count >= 3 { 1 } else { prev_count + 1 }
                    } else {
                        1
                    };
                    state.last_click = Some((now, pos, clicks));

                    let col = hit_col(&state.paragraph, pos);
                    if clicks >= 2 && self.modifiers.is_empty() {
                        state.pressed_link = None;
                        shell.publish(PreviewEvent::TextCursorMultiClick {
                            line: self.line_idx,
                            col,
                            clicks,
                        });
                        shell.capture_event();
                        return;
                    }

                    let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
                    state.pressed_link = if self.modifiers.is_empty() {
                        state
                            .paragraph
                            .hit_span(local)
                            .and_then(|idx| self.runs.get(idx))
                            .and_then(|r| r.link.clone())
                            .map(|url| (url, pos))
                    } else {
                        None
                    };
                    shell.publish(PreviewEvent::TextCursorPress {
                        line: self.line_idx,
                        col,
                        extend: self.modifiers.shift(),
                    });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some((_, press_pos)) = &state.pressed_link {
                    let dx = position.x - press_pos.x;
                    let dy = position.y - press_pos.y;
                    if dx * dx + dy * dy > 16.0 {
                        state.pressed_link = None;
                    }
                }
                // Match on vertical band during drag so dragging to the right of shorter lines
                // (or over the line-number gutter) continues updating selection smoothly.
                if self.dragging
                    && position.y >= bounds.y
                    && position.y < bounds.y + bounds.height
                {
                    let col = if position.x <= bounds.x {
                        0
                    } else if unwrapped && position.x >= bounds.x + text_width {
                        self.plain_char_len
                    } else {
                        hit_col(&state.paragraph, *position)
                    };
                    shell.publish(PreviewEvent::TextCursorDrag {
                        line: self.line_idx,
                        col,
                    });
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some((url, _)) = state.pressed_link.take()
                    && self.sel_range.is_none()
                    && cursor.is_over(bounds)
                {
                    shell.publish(PreviewEvent::OpenUrl(url));
                }
                if self.dragging {
                    shell.publish(PreviewEvent::CursorDragEnd);
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        if let Some(pos) = cursor.position_over(bounds) {
            let state = tree.state.downcast_ref::<SelectableSpansState>();
            let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
            if state
                .paragraph
                .hit_span(local)
                .and_then(|idx| self.runs.get(idx))
                .is_some_and(|r| r.link.is_some())
            {
                return mouse::Interaction::Pointer;
            }
            return mouse::Interaction::Text;
        }
        mouse::Interaction::default()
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
        let state = tree.state.downcast_ref::<SelectableSpansState>();
        use iced::advanced::Renderer as _;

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

        if !state.sel_rects.is_empty() {
            let sel_color =
                Background::Color(to_color(self.palette.selection_bg).scale_alpha(0.5));
            for rect in &state.sel_rects {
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

        adv_text::Renderer::fill_paragraph(
            renderer,
            &state.paragraph,
            bounds.position(),
            to_color(self.palette.view_fg),
            *viewport,
        );

        if let Some(offset) = state.caret_offset {
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + offset.x, bounds.y + offset.y),
                        Size::new(2.0, self.line_height),
                    ),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(to_color(self.palette.accent)),
            );
        }
    }
}

impl<'a> From<SelectableSpansWidget> for Element<'a, PreviewEvent> {
    fn from(widget: SelectableSpansWidget) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cursor_state_selection_drag_and_multi_click() {
        let lines = ["hello world", "hi", "third line"];
        let len_fn = |i: usize| lines.get(i).map(|s| s.chars().count()).unwrap_or(0);
        let at_fn = |i: usize| lines[i];

        let mut st = TextCursorState::default();
        st.move_to(TextPos { line: 0, col: 6 }, true, lines.len(), len_fn);
        assert_eq!(st.selected_text(lines.len(), at_fn).as_deref(), Some("hello "));

        st.move_to(TextPos { line: 2, col: 5 }, true, lines.len(), len_fn);
        assert_eq!(
            st.selected_text(lines.len(), at_fn).as_deref(),
            Some("hello world\nhi\nthird")
        );

        st.clear_selection();
        assert!(!st.has_selection());

        st.press(1, 0, false, lines.len(), len_fn);
        st.drag(1, 2, lines.len(), len_fn);
        st.drag_end();
        assert_eq!(st.selected_text(lines.len(), at_fn).as_deref(), Some("hi"));

        // Double-click selects word; triple-click selects entire line.
        st.select_multi_click(0, 7, 2, lines.len(), lines[0]);
        assert_eq!(st.selected_text(lines.len(), at_fn).as_deref(), Some("world"));
        st.select_multi_click(0, 7, 3, lines.len(), lines[0]);
        assert_eq!(
            st.selected_text(lines.len(), at_fn).as_deref(),
            Some("hello world")
        );
    }

    #[test]
    fn utf8_chunk_decoder_preserves_multibyte_chars_across_boundaries() {
        let src = "hello € world 🚀 end";
        let bytes = src.as_bytes();
        // Split right in the middle of the 3-byte '€' and 4-byte '🚀'.
        let mut dec = Utf8ChunkDecoder::default();
        let mut out = String::new();
        for chunk in bytes.chunks(2) {
            dec.decode(chunk, false, &mut out);
        }
        dec.decode(&[], true, &mut out);
        assert_eq!(out, src);
    }
}
