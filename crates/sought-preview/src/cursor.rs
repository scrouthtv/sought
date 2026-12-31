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

/// Ordered `(line, char_col)` position used by Text, Code, and Markdown read-only cursors.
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

    pub(crate) fn move_to<F>(&mut self, target: TextPos, extend: bool, line_count: usize, line_len: F)
    where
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

    pub(crate) fn press<F>(&mut self, line: usize, col: usize, extend: bool, line_count: usize, line_len: F)
    where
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

/// Split styled runs around a character range `[sel_start, sel_end)` for painting exact
/// selection highlight rectangles while keeping every run's font, size, and color intact.
fn build_plain_text(runs: &[StyledRun]) -> String {
    let total: usize = runs.iter().map(|r| r.text.len()).sum();
    let mut out = String::with_capacity(total);
    for r in runs {
        out.push_str(&r.text);
    }
    out
}

/// Reusable read-only selectable multi-span text widget backed by `iced::advanced::text::Paragraph`.
/// Supports arbitrary font/color spans, wrapped and unwrapped layout, exact selection highlight
/// quads, caret rendering, mouse drag selection, and optional link clicks on unmodified non-drag release.
pub(crate) struct SelectableSpansWidget {
    pub(crate) line_idx: usize,
    pub(crate) runs: Vec<StyledRun>,
    pub(crate) plain_text: String,
    pub(crate) default_font: Font,
    pub(crate) default_size: f32,
    pub(crate) line_height: f32,
    pub(crate) wrapping: text::Wrapping,
    pub(crate) palette: AppPalette,
    pub(crate) cursor_col: Option<usize>,
    pub(crate) sel_range: Option<(usize, usize)>,
    pub(crate) is_current_line: bool,
    pub(crate) dragging: bool,
    pub(crate) modifiers: Modifiers,
}

impl SelectableSpansWidget {
    #[allow(clippy::too_many_arguments)]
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
        Self {
            line_idx,
            runs,
            plain_text,
            default_font,
            default_size,
            line_height,
            wrapping,
            palette,
            cursor_col,
            sel_range,
            is_current_line,
            dragging,
            modifiers,
        }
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
    pressed_link: Option<(String, Point)>,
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
        let bounds = if matches!(self.wrapping, text::Wrapping::None) {
            Size::new(f32::INFINITY, self.line_height)
        } else {
            Size::new(limits.max().width, f32::INFINITY)
        };
        let spans = self.build_adv_spans();
        state.paragraph = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans(AdvText {
            content: spans.as_slice(),
            bounds,
            size: self.default_size.into(),
            line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
            font: self.default_font,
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
        let state = tree.state.downcast_mut::<SelectableSpansState>();
        let hit_col = |paragraph: &<iced::Renderer as adv_text::Renderer>::Paragraph, pos: Point| -> usize {
            if self.plain_text.is_empty() {
                return 0;
            }
            let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
            if local.x <= 0.0 && local.y <= self.line_height {
                return 0;
            }
            match paragraph.hit_test(local) {
                Some(hit) => byte_idx_to_char_idx(&self.plain_text, hit.cursor()),
                None => {
                    if local.y < 0.0 {
                        0
                    } else {
                        self.plain_text.chars().count()
                    }
                }
            }
        };

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds) {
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
                    let col = hit_col(&state.paragraph, pos);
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
                if self.dragging && bounds.contains(*position) {
                    let col = hit_col(&state.paragraph, *position);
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

        if let Some((sel_start, sel_end)) = self.sel_range {
            let sel_color = Background::Color(to_color(self.palette.selection_bg).scale_alpha(0.5));
            if self.plain_text.is_empty() {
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
                let sb = char_idx_to_byte_idx(&self.plain_text, sel_start);
                let eb = char_idx_to_byte_idx(&self.plain_text, sel_end);
                let spans = [
                    adv_text::Span::new(&self.plain_text[..sb]),
                    adv_text::Span::new(&self.plain_text[sb..eb]),
                    adv_text::Span::new(&self.plain_text[eb..]),
                ];
                let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(AdvText {
                    content: &spans,
                    bounds: bounds.size(),
                    size: self.default_size.into(),
                    line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
                    font: self.default_font,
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

        adv_text::Renderer::fill_paragraph(
            renderer,
            &state.paragraph,
            bounds.position(),
            to_color(self.palette.view_fg),
            *viewport,
        );

        if let Some(col) = self.cursor_col {
            let caret_pos = if self.plain_text.is_empty() {
                Point::new(bounds.x, bounds.y)
            } else {
                let byte_idx = char_idx_to_byte_idx(&self.plain_text, col);
                if let Some(pt) = state.paragraph.grapheme_position(0, byte_idx) {
                    Point::new(bounds.x + pt.x, bounds.y + pt.y)
                } else {
                    let spans = [
                        adv_text::Span::new(&self.plain_text[..byte_idx]),
                        adv_text::Span::new(&self.plain_text[byte_idx..]),
                    ];
                    let p = <iced::Renderer as adv_text::Renderer>::Paragraph::with_spans::<()>(
                        AdvText {
                            content: &spans,
                            bounds: bounds.size(),
                            size: self.default_size.into(),
                            line_height: adv_text::LineHeight::Absolute(self.line_height.into()),
                            font: self.default_font,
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
                        Point::new(bounds.x + state.paragraph.min_bounds().width, bounds.y)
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

impl<'a> From<SelectableSpansWidget> for Element<'a, PreviewEvent> {
    fn from(widget: SelectableSpansWidget) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cursor_state_selection_and_drag() {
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
    }
}
