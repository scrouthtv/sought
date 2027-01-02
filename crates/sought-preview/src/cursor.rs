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
    para_w_bits: u32,
    para_h_bits: u32,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_plain_overlays(
    plain_text: &str,
    font: Font,
    font_size: f32,
    line_height: f32,
    wrapping: text::Wrapping,
    para_bounds: Size,
    sel_range: Option<(usize, usize)>,
    cursor_col: Option<usize>,
    fallback_end_x: f32,
    sel_rects: &mut Vec<Rectangle>,
    caret_offset: &mut Option<Point>,
) {
    let run = StyledRun {
        text: plain_text.to_string(),
        font,
        size: font_size,
        color: Color::WHITE,
        link: None,
    };
    compute_styled_overlays(
        std::slice::from_ref(&run),
        plain_text,
        font,
        font_size,
        Color::WHITE,
        line_height,
        wrapping,
        para_bounds,
        sel_range,
        cursor_col,
        fallback_end_x,
        sel_rects,
        caret_offset,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_styled_overlays(
    runs: &[StyledRun],
    plain_text: &str,
    default_font: Font,
    default_size: f32,
    default_color: Color,
    line_height: f32,
    wrapping: text::Wrapping,
    para_bounds: Size,
    sel_range: Option<(usize, usize)>,
    cursor_col: Option<usize>,
    fallback_end_x: f32,
    sel_rects: &mut Vec<Rectangle>,
    caret_offset: &mut Option<Point>,
) {
    sel_rects.clear();
    *caret_offset = None;

    if plain_text.is_empty() {
        if sel_range.is_some() {
            sel_rects.push(Rectangle::new(Point::ORIGIN, Size::new(6.0, line_height)));
        }
        if cursor_col.is_some() {
            *caret_offset = Some(Point::ORIGIN);
        }
        return;
    }

    let sel_bytes = sel_range.and_then(|(s, e)| {
        if s < e {
            let sb = char_idx_to_byte_idx(plain_text, s);
            let eb = char_idx_to_byte_idx(plain_text, e);
            (sb < eb).then_some((sb, eb))
        } else {
            None
        }
    });
    let caret_byte = cursor_col.map(|col| char_idx_to_byte_idx(plain_text, col));

    if sel_bytes.is_none() && caret_byte.is_none() {
        return;
    }

    let mut cuts = Vec::with_capacity(3);
    if let Some((sb, eb)) = sel_bytes {
        cuts.push(sb);
        cuts.push(eb);
    }
    if let Some(cb) = caret_byte {
        cuts.push(cb);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut pieces: Vec<(usize, usize, adv_text::Span<'_, (), Font>)> =
        Vec::with_capacity(runs.len() + cuts.len());
    let mut byte_offset = 0usize;
    for r in runs {
        let r_start = byte_offset;
        let r_end = byte_offset + r.text.len();
        byte_offset = r_end;
        if r.text.is_empty() {
            continue;
        }
        let mut local_start = r_start;
        for &cut in &cuts {
            if cut > local_start && cut < r_end {
                let slice = &r.text[(local_start - r_start)..(cut - r_start)];
                pieces.push((
                    local_start,
                    cut,
                    adv_text::Span::new(slice)
                        .font(r.font)
                        .size(r.size)
                        .color(r.color),
                ));
                local_start = cut;
            }
        }
        if local_start < r_end {
            let slice = &r.text[(local_start - r_start)..];
            pieces.push((
                local_start,
                r_end,
                adv_text::Span::new(slice)
                    .font(r.font)
                    .size(r.size)
                    .color(r.color),
            ));
        }
    }

    if pieces.is_empty() {
        if cursor_col.is_some() {
            *caret_offset = Some(Point::ORIGIN);
        }
        let _ = default_color;
        return;
    }

    let spans: Vec<adv_text::Span<'_, (), Font>> =
        pieces.iter().map(|(_, _, sp)| sp.clone()).collect();
    let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(AdvText {
        content: &spans,
        bounds: para_bounds,
        size: default_size.into(),
        line_height: adv_text::LineHeight::Absolute(line_height.into()),
        font: default_font,
        align_x: adv_text::Alignment::Default,
        align_y: Vertical::Top,
        shaping: adv_text::Shaping::Auto,
        wrapping,
    });

    if let Some((sb, eb)) = sel_bytes {
        for (i, &(ps, pe, _)) in pieces.iter().enumerate() {
            if ps >= sb && pe <= eb {
                for rect in p.span_bounds(i) {
                    if let Some(last) = sel_rects.last_mut()
                        && (last.y - rect.y).abs() < 0.5
                        && rect.x <= last.x + last.width + 1.5
                        && rect.x + rect.width >= last.x - 1.5
                    {
                        let right = (last.x + last.width).max(rect.x + rect.width);
                        let left = last.x.min(rect.x);
                        last.x = left;
                        last.width = right - left;
                        last.height = last.height.max(rect.height);
                    } else {
                        sel_rects.push(rect);
                    }
                }
            }
        }
    }

    if let Some(cb) = caret_byte {
        let first_after = |cb: usize| -> Option<Point> {
            for (i, &(ps, _, _)) in pieces.iter().enumerate() {
                if ps >= cb
                    && let Some(first) = p.span_bounds(i).first()
                {
                    return Some(Point::new(first.x, first.y));
                }
            }
            None
        };
        let last_before = |cb: usize| -> Option<Rectangle> {
            for (i, &(_, pe, _)) in pieces.iter().enumerate().rev() {
                if pe <= cb
                    && let Some(last) = p.span_bounds(i).last().copied()
                {
                    return Some(last);
                }
            }
            None
        };

        let offset = if cb == 0 {
            first_after(0).unwrap_or(Point::ORIGIN)
        } else if cb >= plain_text.len() {
            if let Some(last) = last_before(plain_text.len()) {
                if plain_text.ends_with('\n') {
                    Point::new(0.0, last.y + line_height)
                } else {
                    Point::new(last.x + last.width, last.y)
                }
            } else {
                Point::new(fallback_end_x, 0.0)
            }
        } else if plain_text[cb..].starts_with('\n') {
            if let Some(last) = last_before(cb) {
                Point::new(last.x + last.width, last.y)
            } else {
                first_after(cb).unwrap_or(Point::new(fallback_end_x, 0.0))
            }
        } else if let Some(pt) = first_after(cb) {
            pt
        } else if let Some(last) = last_before(cb) {
            Point::new(last.x + last.width, last.y)
        } else {
            Point::new(fallback_end_x, 0.0)
        };
        *caret_offset = Some(offset);
    }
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
    pub(crate) shrink_width: bool,
    pub(crate) vertical_band_drag: bool,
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
            shrink_width: false,
            vertical_band_drag: true,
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

    #[allow(dead_code)]
    pub(crate) fn shrink_width(mut self, shrink_width: bool) -> Self {
        self.shrink_width = shrink_width;
        self
    }

    #[allow(dead_code)]
    pub(crate) fn vertical_band_drag(mut self, vertical_band_drag: bool) -> Self {
        self.vertical_band_drag = vertical_band_drag;
        self
    }

    fn build_adv_spans(&self) -> (Vec<adv_text::Span<'_, String, Font>>, Vec<usize>) {
        if self.runs.is_empty() {
            return (
                vec![adv_text::Span::new(" ")
                    .font(self.default_font)
                    .size(self.default_size)
                    .color(to_color(self.palette.view_fg))],
                vec![0],
            );
        }
        let mut out = Vec::with_capacity(self.runs.len() * 2);
        let mut map = Vec::with_capacity(self.runs.len() * 2);
        for (i, r) in self.runs.iter().enumerate() {
            // `cosmic-text` shapes whole words using the first glyph's font attributes, which
            // silently drops mid-word bold/italic (e.g. `Love**is**bold.`). Inserting a zero-width
            // space between adjacent non-whitespace runs with different font weight/style forces a
            // separate shaping run without altering `self.plain_text` (so copied text stays clean).
            if i > 0 {
                let prev = &self.runs[i - 1];
                let style_changed =
                    prev.font.weight != r.font.weight || prev.font.style != r.font.style;
                let mid_word = prev.text.chars().next_back().is_some_and(|c| !c.is_whitespace())
                    && r.text.chars().next().is_some_and(|c| !c.is_whitespace());
                if style_changed && mid_word {
                    out.push(
                        adv_text::Span::new("\u{200B}")
                            .font(r.font)
                            .size(r.size)
                            .color(r.color),
                    );
                    map.push(i);
                }
            }
            let mut sp = adv_text::Span::new(r.text.as_str())
                .font(r.font)
                .size(r.size)
                .color(r.color);
            if let Some(link) = &r.link {
                sp = sp.link(link.clone());
            }
            out.push(sp);
            map.push(i);
        }
        (out, map)
    }

    fn link_at(
        &self,
        state: &SelectableSpansState,
        bounds: Rectangle,
        pos: Point,
    ) -> Option<String> {
        let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
        let span_idx = state.paragraph.hit_span(local)?;
        let run_idx = state.span_to_run.get(span_idx).copied().unwrap_or(span_idx);
        self.runs.get(run_idx).and_then(|r| r.link.clone())
    }
}

#[derive(Default)]
struct SelectableSpansState {
    paragraph: <iced::Renderer as adv_text::Renderer>::Paragraph,
    para_key: Option<ParagraphCacheKey>,
    span_to_run: Vec<usize>,
    min_bounds: Size,
    overlay_key: Option<OverlayCacheKey>,
    sel_rects: Vec<Rectangle>,
    caret_offset: Option<Point>,
    pressed_link: Option<(String, Point)>,
    hovered_link: Option<(String, Point)>,
    last_click: Option<(Instant, Point, u8)>,
}

impl SelectableSpansState {
    fn ensure_overlays(&mut self, widget: &SelectableSpansWidget, para_bounds: Size) {
        let key = OverlayCacheKey {
            runs_hash: widget.runs_hash,
            sel_range: widget.sel_range,
            cursor_col: widget.cursor_col,
            para_w_bits: para_bounds.width.to_bits(),
            para_h_bits: para_bounds.height.to_bits(),
        };
        if self.overlay_key == Some(key) {
            return;
        }
        self.overlay_key = Some(key);
        compute_styled_overlays(
            &widget.runs,
            &widget.plain_text,
            widget.default_font,
            widget.default_size,
            to_color(widget.palette.view_fg),
            widget.line_height,
            widget.wrapping,
            para_bounds,
            widget.sel_range,
            widget.cursor_col,
            self.min_bounds.width,
            &mut self.sel_rects,
            &mut self.caret_offset,
        );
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
            if matches!(self.wrapping, text::Wrapping::None) || self.shrink_width {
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

        let para_bounds = if unwrapped {
            Size::new(f32::INFINITY, self.line_height)
        } else {
            Size::new(limits.max().width, f32::INFINITY)
        };
        if state.para_key != Some(key) {
            let (spans, span_to_run) = self.build_adv_spans();
            state.span_to_run = span_to_run;
            state.paragraph = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans(
                AdvText {
                    content: spans.as_slice(),
                    bounds: para_bounds,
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

        let width = if unwrapped || self.shrink_width || !limits.max().width.is_finite() {
            state.min_bounds.width.max(self.min_width).max(1.0)
        } else {
            limits.max().width
        };
        let height = state.min_bounds.height.max(self.line_height);
        let laid_out_size = Size::new(width, height);
        state.ensure_overlays(self, para_bounds);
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
                let mut local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
                if local.x <= 0.0 && (unwrapped || local.y <= self.line_height) {
                    return 0;
                }
                if !unwrapped && local.x < 0.0 {
                    local.x = 0.0;
                }
                if unwrapped && local.x >= text_width {
                    return self.plain_char_len;
                }
                match paragraph.hit_test(local) {
                    Some(hit) => byte_idx_to_char_idx(&self.plain_text, hit.cursor()),
                    None => {
                        if local.y < 0.0 || (unwrapped && local.x <= 0.0) {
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

                    state.pressed_link = if self.modifiers == primary_modifier() {
                        self.link_at(state, bounds, pos).map(|url| (url, pos))
                    } else {
                        None
                    };
                    if state.pressed_link.is_some() {
                        shell.capture_event();
                        return;
                    }
                    shell.publish(PreviewEvent::TextCursorPress {
                        line: self.line_idx,
                        col,
                        extend: self.modifiers.shift(),
                    });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let next_hover = if !self.dragging {
                    cursor
                        .position_over(bounds)
                        .and_then(|pos| self.link_at(state, bounds, pos).map(|url| (url, pos)))
                } else {
                    None
                };
                if state.hovered_link != next_hover {
                    let toggled = state.hovered_link.is_some() != next_hover.is_some()
                        || state
                            .hovered_link
                            .as_ref()
                            .zip(next_hover.as_ref())
                            .is_some_and(|((a, _), (b, _))| a != b);
                    state.hovered_link = next_hover;
                    if toggled {
                        shell.invalidate_layout();
                    }
                    shell.request_redraw();
                }
                if let Some((_, press_pos)) = &state.pressed_link {
                    let cur_pos = cursor.position().unwrap_or(*position);
                    let dx = cur_pos.x - press_pos.x;
                    let dy = cur_pos.y - press_pos.y;
                    if dx * dx + dy * dy > 16.0 {
                        state.pressed_link = None;
                    }
                }
                // Match on vertical band during drag so dragging to the right of shorter lines
                // (or over the line-number gutter) continues updating selection smoothly.
                // In table cells (`!vertical_band_drag`), also require the cursor to be within
                // the cell's horizontal bounds so sibling columns do not hijack the drag.
                let in_band = self.dragging
                    && position.y >= bounds.y
                    && position.y < bounds.y + bounds.height
                    && (self.vertical_band_drag
                        || (position.x >= bounds.x && position.x <= bounds.x + bounds.width));
                if in_band {
                    let col = if position.x <= bounds.x {
                        if unwrapped {
                            0
                        } else {
                            hit_col(&state.paragraph, Point::new(bounds.x, position.y))
                        }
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
            if self.modifiers == primary_modifier()
                && self.link_at(state, bounds, pos).is_some()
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

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        _layout: Layout<'b>,
        _renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, PreviewEvent, iced::Theme, iced::Renderer>> {
        let state = tree.state.downcast_ref::<SelectableSpansState>();
        let (url, cursor_pos) = state.hovered_link.as_ref()?;
        Some(iced::advanced::overlay::Element::new(Box::new(
            LinkTooltipOverlay {
                url: url.clone(),
                anchor: *cursor_pos + translation,
                viewport: *viewport,
                palette: self.palette,
                font: self.default_font,
            },
        )))
    }
}

struct LinkTooltipOverlay {
    url: String,
    anchor: Point,
    viewport: Rectangle,
    palette: AppPalette,
    font: Font,
}

impl iced::advanced::Overlay<PreviewEvent, iced::Theme, iced::Renderer> for LinkTooltipOverlay {
    fn layout(&mut self, _renderer: &iced::Renderer, _bounds: Size) -> layout::Node {
        let max_w = (self.viewport.width - 16.0).clamp(80.0, 520.0);
        let font_size = 11.5f32;
        let pad_x = 8.0f32;
        let pad_y = 4.0f32;
        let est_w = (self.url.chars().count() as f32 * (font_size * 0.62) + pad_x * 2.0)
            .min(max_w);
        let h = font_size * 1.4 + pad_y * 2.0;

        let mut x = self.anchor.x + 8.0;
        let mut y = self.anchor.y + 18.0;
        if x + est_w > self.viewport.x + self.viewport.width - 8.0 {
            x = (self.viewport.x + self.viewport.width - est_w - 8.0)
                .max(self.viewport.x + 8.0);
        }
        if y + h > self.viewport.y + self.viewport.height - 8.0 {
            y = (self.anchor.y - h - 6.0).max(self.viewport.y + 8.0);
        }

        layout::Node::new(Size::new(est_w, h)).move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
    ) {
        use iced::advanced::Renderer as _;
        let bounds = layout.bounds();
        let bg = to_color(self.palette.window_bg);
        let border_color = to_color(self.palette.border);
        let fg = to_color(self.palette.view_fg);

        renderer.fill_quad(
            Quad {
                bounds,
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: 4.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.28),
                    offset: iced::Vector::new(0.0, 2.0),
                    blur_radius: 6.0,
                },
                snap: true,
            },
            Background::Color(bg),
        );

        adv_text::Renderer::fill_text(
            renderer,
            AdvText {
                content: self.url.clone(),
                bounds: Size::new((bounds.width - 16.0).max(1.0), bounds.height - 8.0),
                size: 11.5.into(),
                line_height: adv_text::LineHeight::Relative(1.4),
                font: self.font,
                align_x: adv_text::Alignment::Default,
                align_y: Vertical::Center,
                shaping: adv_text::Shaping::Basic,
                wrapping: text::Wrapping::None,
            },
            Point::new(bounds.x + 8.0, bounds.y + bounds.height * 0.5),
            fg,
            bounds,
        );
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

    #[test]
    fn styled_overlays_match_caret_across_bold_code_utf8_and_wrap() {
        let bold = Font {
            weight: iced::font::Weight::Bold,
            ..Font::DEFAULT
        };
        let runs = vec![
            StyledRun {
                text: "Bullet — ".to_string(),
                font: Font::DEFAULT,
                size: 14.0,
                color: Color::WHITE,
                link: None,
            },
            StyledRun {
                text: "Bold heading".to_string(),
                font: bold,
                size: 14.0,
                color: Color::WHITE,
                link: None,
            },
            StyledRun {
                text: " and ".to_string(),
                font: Font::DEFAULT,
                size: 14.0,
                color: Color::WHITE,
                link: None,
            },
            StyledRun {
                text: "inline_code_identifier()".to_string(),
                font: Font::MONOSPACE,
                size: 14.0,
                color: Color::WHITE,
                link: None,
            },
            StyledRun {
                text: " → trailing wrapped text for multi-line check.".to_string(),
                font: Font::DEFAULT,
                size: 14.0,
                color: Color::WHITE,
                link: None,
            },
        ];
        let plain = build_plain_text(&runs);
        let char_len = plain.chars().count();
        let line_h = 20.3;

        // 1. Unwrapped mixed bold + monospace + multi-byte UTF-8:
        //    caret at sel_end must match the right edge of the last selection rect.
        let sel_start = 4;
        let sel_end = plain.chars().count() - 5;
        let mut sel_rects = Vec::new();
        let mut caret = None;
        compute_styled_overlays(
            &runs,
            &plain,
            Font::DEFAULT,
            14.0,
            Color::WHITE,
            line_h,
            text::Wrapping::None,
            Size::new(f32::INFINITY, line_h),
            Some((sel_start, sel_end)),
            Some(sel_end),
            0.0,
            &mut sel_rects,
            &mut caret,
        );
        let last_sel = sel_rects.last().expect("selection rects");
        let caret_pt = caret.expect("caret offset");
        assert!(
            (caret_pt.x - (last_sel.x + last_sel.width)).abs() <= 1.5,
            "caret x ({}) should match selection end ({})",
            caret_pt.x,
            last_sel.x + last_sel.width
        );
        assert!(
            (caret_pt.y - last_sel.y).abs() <= 1.5,
            "caret y ({}) should match selection y ({})",
            caret_pt.y,
            last_sel.y
        );

        // 2. Wrapped narrow layout: caret near the end must land on a wrapped line (y > 0)
        //    and sel_rects must span multiple visual lines.
        let wrap_bounds = Size::new(160.0, f32::INFINITY);
        compute_styled_overlays(
            &runs,
            &plain,
            Font::DEFAULT,
            14.0,
            Color::WHITE,
            line_h,
            text::Wrapping::WordOrGlyph,
            wrap_bounds,
            Some((2, char_len - 2)),
            Some(char_len - 2),
            160.0,
            &mut sel_rects,
            &mut caret,
        );
        assert!(
            sel_rects.len() >= 2,
            "expected wrapped selection across >=2 visual lines, got {}",
            sel_rects.len()
        );
        let wrapped_last = sel_rects.last().expect("wrapped last rect");
        let wrapped_caret = caret.expect("wrapped caret");
        assert!(
            wrapped_caret.y >= line_h * 0.5,
            "expected wrapped caret on line >= 1, got y={}",
            wrapped_caret.y
        );
        assert!(
            (wrapped_caret.x - (wrapped_last.x + wrapped_last.width)).abs() <= 1.5
                && (wrapped_caret.y - wrapped_last.y).abs() <= 1.5,
            "wrapped caret ({wrapped_caret:?}) should match selection end ({wrapped_last:?})"
        );
    }

    #[test]
    fn plain_overlays_utf8_and_table_widget_flags() {
        let content = "αβγ — arrow → end";
        let len = content.chars().count();
        let line_h = 20.0;
        let mut sel_rects = Vec::new();
        let mut caret = None;
        compute_plain_overlays(
            content,
            Font::MONOSPACE,
            13.0,
            line_h,
            text::Wrapping::None,
            Size::new(f32::INFINITY, line_h),
            Some((0, len - 2)),
            Some(len - 2),
            0.0,
            &mut sel_rects,
            &mut caret,
        );
        let last = sel_rects.last().expect("sel rect");
        let pt = caret.expect("caret");
        assert!(
            (pt.x - (last.x + last.width)).abs() <= 1.5,
            "UTF-8 plain caret x ({}) should match sel end ({})",
            pt.x,
            last.x + last.width
        );

        let w = SelectableSpansWidget::new(
            0,
            Vec::new(),
            Font::DEFAULT,
            14.0,
            line_h,
            text::Wrapping::WordOrGlyph,
            AppPalette::default_dark(),
            None,
            None,
            false,
            false,
            Modifiers::empty(),
        )
        .shrink_width(true)
        .vertical_band_drag(false);
        assert_eq!(w.size().width, Length::Shrink);
        assert!(!w.vertical_band_drag);
    }
}
