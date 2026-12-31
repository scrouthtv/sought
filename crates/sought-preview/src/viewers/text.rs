use crate::registry::{
    is_likely_binary, PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome,
    SearchQuery,
};
use crate::stream::{read_chunk_task, search_utf8_stream, sniff_binary_sample_ref};
use crate::styles::{control_button_style, divider_style, tab_button_style, to_color};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{button, column, container, row, scrollable, text, Id, Space};
use iced::{Element, Font, Length, Padding, Task};
use sought_fs::format_size;
use sought_theme::AppPalette;

const LINE_HEIGHT: f32 = 18.0;
const H_SCROLL_STEP: f32 = 40.0;
const OVERSCAN_LINES: usize = 20;
const MAX_DISPLAY_LINE_CHARS: usize = 2048;
/// Approximate monospace advance width relative to font size for virtualization estimates.
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
const CONTENT_H_PADDING: f32 = 20.0;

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

    fn scroll_horizontally(&mut self, delta_x: f32) -> Task<PreviewEvent> {
        if self.word_wrap {
            return Task::none();
        }
        let max_scroll_x = (self.content_width - self.viewport_width).max(0.0);
        let new_x = if max_scroll_x > 0.0 {
            (self.scroll_x + delta_x).clamp(0.0, max_scroll_x)
        } else {
            (self.scroll_x + delta_x).max(0.0)
        };
        self.scroll_x = new_x;
        operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset {
                x: new_x,
                y: self.scroll_y,
            },
        )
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
        let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
        read_chunk_task(ctx, 0, chunk_bytes)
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
        if !modifiers.is_empty() {
            return (false, Task::none());
        }
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let page = (vp_h - LINE_HEIGHT * 2.0).max(LINE_HEIGHT * 4.0);
        match key {
            Key::Named(Named::ArrowUp) => (true, self.scroll_by(ctx, -LINE_HEIGHT * 3.0)),
            Key::Named(Named::ArrowDown) => (true, self.scroll_by(ctx, LINE_HEIGHT * 3.0)),
            Key::Named(Named::ArrowLeft) if !self.word_wrap => {
                (true, self.scroll_horizontally(-H_SCROLL_STEP))
            }
            Key::Named(Named::ArrowRight) if !self.word_wrap => {
                (true, self.scroll_horizontally(H_SCROLL_STEP))
            }
            Key::Named(Named::PageUp) => (true, self.scroll_by(ctx, -page)),
            Key::Named(Named::PageDown) => (true, self.scroll_by(ctx, page)),
            Key::Named(Named::Home) => {
                self.scroll_x = 0.0;
                self.scroll_y = 0.0;
                (
                    true,
                    operation::scroll_to(
                        Id::from(self.scroll_id.clone()),
                        AbsoluteOffset { x: 0.0, y: 0.0 },
                    ),
                )
            }
            Key::Named(Named::End) => {
                let total_lines = self.displayed_line_count();
                let max_scroll = (total_lines as f32 * LINE_HEIGHT + 12.0 - vp_h).max(0.0);
                (true, self.scroll_by(ctx, max_scroll - self.scroll_y))
            }
            Key::Character(c) if c.eq_ignore_ascii_case("w") => (true, self.toggle_word_wrap()),
            _ => (false, Task::none()),
        }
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
            let display = if line_str.is_empty() { " " } else { line_str };
            let line_el = container(
                text(display)
                    .font(font)
                    .size(font_size)
                    .color(to_color(palette.view_fg))
                    .wrapping(wrapping),
            );
            let line_el = if self.word_wrap {
                line_el.width(Length::Fill).align_y(Vertical::Top)
            } else {
                line_el.height(line_h).align_y(Vertical::Center)
            };
            list = list.push(line_el);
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
        match self.total_size {
            Some(total) if !self.eof => format!("Loaded {loaded} / {}", format_size(total)),
            Some(total) => format!("{} ({} lines)", format_size(total), self.displayed_line_count()),
            None => format!("{loaded} ({} lines)", self.displayed_line_count()),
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

    #[test]
    fn word_wrap_toggle_resets_horizontal_scroll_and_guards_arrows() {
        let mut inst = TextInstance {
            scroll_x: 120.0,
            viewport_width: 400.0,
            content_width: 900.0,
            ..Default::default()
        };
        let fs: std::sync::Arc<dyn sought_fs::FileSystem> =
            std::sync::Arc::new(sought_fs::MockFs::new(true));
        let ctx = PreviewContext {
            fs,
            path: std::path::PathBuf::from("/long.txt"),
            mime: Some("text/plain".to_string()),
            size_bytes: Some(100),
            config: sought_config::PreviewConfig::default(),
            generation: 1,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            scroll_id: "test-scroll".to_string(),
        };

        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::empty());
        assert!(handled);
        assert_eq!(inst.scroll_x, 160.0);

        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::ArrowLeft), Modifiers::empty());
        assert!(handled);
        assert_eq!(inst.scroll_x, 120.0);

        let (handled, _) =
            inst.handle_key(&ctx, &Key::Character("w".into()), Modifiers::empty());
        assert!(handled);
        assert!(inst.word_wrap);
        assert_eq!(inst.scroll_x, 0.0);

        // In word-wrap mode, ArrowLeft/ArrowRight are no longer consumed for horizontal scroll.
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::ArrowRight), Modifiers::empty());
        assert!(!handled);
    }
}
