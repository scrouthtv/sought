use crate::registry::{PreviewContext, PreviewEvent, PreviewInstance, PreviewModule};
use crate::stream::read_chunk_task;
use crate::styles::{control_button_style, divider_style, to_color};
use iced::alignment::Vertical;
use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{Element, Font, Length, Padding, Task};
use sought_fs::format_size;
use sought_theme::AppPalette;

const LINE_HEIGHT: f32 = 18.0;
const OVERSCAN_LINES: usize = 20;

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
    scroll_y: f32,
    viewport_height: f32,
    scroll_id: String,
}

impl TextInstance {
    fn append_bytes(&mut self, chunk: &[u8]) {
        let text = String::from_utf8_lossy(chunk);
        self.partial_line.push_str(&text);
        while let Some(pos) = self.partial_line.find('\n') {
            let mut line = self.partial_line[..pos].to_string();
            if line.ends_with('\r') {
                line.pop();
            }
            self.lines.push(line);
            self.partial_line.drain(..=pos);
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

    fn view(&self, palette: AppPalette) -> Element<'_, PreviewEvent> {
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

        let first = ((self.scroll_y / LINE_HEIGHT).floor() as usize).saturating_sub(OVERSCAN_LINES);
        let visible_count = ((vp_h / LINE_HEIGHT).ceil() as usize) + OVERSCAN_LINES * 2;
        let last = (first + visible_count).min(total_lines);

        let top_space = first as f32 * LINE_HEIGHT;
        let bottom_space = (total_lines.saturating_sub(last)) as f32 * LINE_HEIGHT;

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
                        .font(Font::MONOSPACE)
                        .size(13)
                        .color(to_color(palette.view_fg))
                        .wrapping(text::Wrapping::None),
                )
                .height(LINE_HEIGHT)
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
