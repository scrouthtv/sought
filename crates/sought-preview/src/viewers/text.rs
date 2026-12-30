use crate::registry::{PreviewContext, PreviewEvent, PreviewInstance, PreviewModule};
use crate::stream::read_chunk_task;
use crate::styles::{control_button_style, divider_style, to_color};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{button, column, container, row, scrollable, text, Id, Space};
use iced::{Element, Font, Length, Padding, Task};
use sought_fs::format_size;
use sought_theme::AppPalette;

const LINE_HEIGHT: f32 = 18.0;
const OVERSCAN_LINES: usize = 20;
const MAX_DISPLAY_LINE_CHARS: usize = 2048;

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
    scroll_y: f32,
    viewport_height: f32,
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
            PreviewEvent::Scrolled(vp) => {
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_height = vp.bounds().height;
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
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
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
            Key::Named(Named::PageUp) => (true, self.scroll_by(ctx, -page)),
            Key::Named(Named::PageDown) => (true, self.scroll_by(ctx, page)),
            Key::Named(Named::Home) => {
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

        let first = ((self.scroll_y / line_h).floor() as usize).saturating_sub(OVERSCAN_LINES);
        let visible_count = ((vp_h / line_h).ceil() as usize) + OVERSCAN_LINES * 2;
        let last = (first + visible_count).min(total_lines);

        let top_space = first as f32 * line_h;
        let bottom_space = (total_lines.saturating_sub(last)) as f32 * line_h;

        let mut list = column![].width(Length::Fill).padding(Padding::from([6, 10]));
        if top_space > 0.0 {
            list = list.push(Space::new().height(top_space));
        }

        for idx in first..last {
            let line_str = if idx < self.lines.len() {
                self.lines[idx].as_str()
            } else {
                self.partial_line.as_str()
            };
            let display = if line_str.is_empty() { " " } else { line_str };
            list = list.push(
                container(
                    text(display)
                        .font(font)
                        .size(font_size)
                        .color(to_color(palette.view_fg))
                        .wrapping(text::Wrapping::None),
                )
                .height(line_h)
                .align_y(Vertical::Center),
            );
        }

        if bottom_space > 0.0 {
            list = list.push(Space::new().height(bottom_space));
        }

        let body = scrollable(list)
            .id(self.scroll_id.clone())
            .on_scroll(PreviewEvent::Scrolled)
            .width(Length::Fill)
            .height(Length::Fill);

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

            let bar = container(
                row![
                    text(self.status_text())
                        .size(12)
                        .color(to_color(palette.muted_fg)),
                    Space::new().width(Length::Fill),
                    load_btn,
                ]
                .align_y(Vertical::Center)
                .spacing(8),
            )
            .padding(Padding::from([4, 10]))
            .width(Length::Fill);

            return column![
                body,
                container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
                bar,
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        }

        body.into()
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
}
