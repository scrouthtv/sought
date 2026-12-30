use crate::registry::{PreviewContext, PreviewEvent, PreviewInstance, PreviewModule};
use crate::stream::read_chunk_task;
use crate::styles::{control_button_style, divider_style, input_style, to_color};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{button, column, container, row, scrollable, text, text_input, Id, Space};
use iced::{Element, Font, Length, Padding, Task};
use sought_fs::format_size;
use sought_theme::AppPalette;

const BYTES_PER_ROW: usize = 16;
const ROW_HEIGHT: f32 = 18.0;
const OVERSCAN_ROWS: usize = 20;

/// Built-in hexadecimal viewer accepting all MIME types (`*/*`) with virtualized 16-byte rows,
/// streaming chunk loading, and seekable offset jumping.
pub struct HexModule;

impl PreviewModule for HexModule {
    fn label(&self) -> &'static str {
        "Hex"
    }

    fn priority(&self) -> u8 {
        10
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["*/*"]
    }

    fn prefers_binary(&self) -> bool {
        true
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(HexInstance::default())
    }
}

#[derive(Default)]
struct HexInstance {
    base_offset: u64,
    bytes: Vec<u8>,
    total_size: Option<u64>,
    eof: bool,
    seekable: bool,
    loading: bool,
    error: Option<String>,
    jump_input: String,
    jump_error: Option<String>,
    scroll_y: f32,
    viewport_height: f32,
    scroll_id: String,
}

impl HexInstance {
    fn row_count(&self) -> usize {
        self.bytes.len().div_ceil(BYTES_PER_ROW)
    }

    fn format_row(&self, row_idx: usize) -> String {
        let start = row_idx * BYTES_PER_ROW;
        let end = (start + BYTES_PER_ROW).min(self.bytes.len());
        let slice = &self.bytes[start..end];
        let offset = self.base_offset + start as u64;

        let mut out = String::with_capacity(80);
        use std::fmt::Write;
        let _ = write!(out, "{offset:08X}  ");
        for i in 0..BYTES_PER_ROW {
            if i == 8 {
                out.push(' ');
            }
            if let Some(&b) = slice.get(i) {
                let _ = write!(out, "{b:02X} ");
            } else {
                out.push_str("   ");
            }
        }
        out.push_str(" |");
        for &b in slice {
            if b.is_ascii_graphic() || b == b' ' {
                out.push(b as char);
            } else {
                out.push('.');
            }
        }
        for _ in slice.len()..BYTES_PER_ROW {
            out.push(' ');
        }
        out.push('|');
        out
    }

    fn parse_offset(input: &str) -> Option<u64> {
        let trimmed = input.trim();
        if let Some(hex) = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
        {
            u64::from_str_radix(hex, 16).ok()
        } else {
            trimmed.parse::<u64>().ok()
        }
    }
}

impl PreviewInstance for HexInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.base_offset = 0;
        self.bytes.clear();
        self.eof = false;
        self.loading = true;
        self.error = None;
        self.jump_error = None;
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
                seekable,
            } if generation == ctx.generation => {
                self.loading = false;
                self.total_size = total_size;
                self.eof = eof;
                self.seekable = seekable;
                if offset == self.base_offset + self.bytes.len() as u64 {
                    self.bytes.extend_from_slice(&bytes);
                } else {
                    // Fresh window from a jump
                    self.base_offset = offset;
                    self.bytes = bytes;
                    self.scroll_y = 0.0;
                }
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
                let next_offset = self.base_offset + self.bytes.len() as u64;
                let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                read_chunk_task(ctx, next_offset, chunk_bytes)
            }
            PreviewEvent::Scrolled(vp) => {
                self.scroll_y = vp.absolute_offset().y;
                self.viewport_height = vp.bounds().height;
                let content_h = vp.content_bounds().height;
                let near_bottom =
                    content_h > 0.0 && self.scroll_y + self.viewport_height >= content_h * 0.85;
                if near_bottom && !self.loading && !self.eof {
                    self.loading = true;
                    let next_offset = self.base_offset + self.bytes.len() as u64;
                    let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                    return read_chunk_task(ctx, next_offset, chunk_bytes);
                }
                Task::none()
            }
            PreviewEvent::JumpInputChanged(val) => {
                self.jump_input = val;
                self.jump_error = None;
                Task::none()
            }
            PreviewEvent::JumpSubmit => {
                if !self.seekable {
                    return Task::none();
                }
                match Self::parse_offset(&self.jump_input) {
                    Some(target) => {
                        let aligned = (target / BYTES_PER_ROW as u64) * BYTES_PER_ROW as u64;
                        self.loading = true;
                        self.error = None;
                        self.jump_error = None;
                        self.base_offset = aligned;
                        self.bytes.clear();
                        let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
                        read_chunk_task(ctx, aligned, chunk_bytes)
                    }
                    None => {
                        self.jump_error = Some("Invalid offset (use decimal or 0x...)".to_string());
                        Task::none()
                    }
                }
            }
            _ => Task::none(),
        }
    }

    fn scroll_by(&mut self, ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let total_rows = self.row_count();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let max_scroll = (total_rows as f32 * ROW_HEIGHT + 12.0 - vp_h).max(0.0);
        let new_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
        self.scroll_y = new_y;
        let scroll_task = operation::scroll_to(
            Id::from(self.scroll_id.clone()),
            AbsoluteOffset { x: 0.0, y: new_y },
        );
        let near_bottom = max_scroll > 0.0 && new_y >= max_scroll * 0.85;
        if near_bottom && !self.loading && !self.eof {
            self.loading = true;
            let next_offset = self.base_offset + self.bytes.len() as u64;
            let chunk_bytes = (ctx.config.clamped_chunk_size_kb() as usize) * 1024;
            return Task::batch([scroll_task, read_chunk_task(ctx, next_offset, chunk_bytes)]);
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
        let page = (vp_h - ROW_HEIGHT * 2.0).max(ROW_HEIGHT * 4.0);
        match key {
            Key::Named(Named::ArrowUp) => (true, self.scroll_by(ctx, -ROW_HEIGHT * 3.0)),
            Key::Named(Named::ArrowDown) => (true, self.scroll_by(ctx, ROW_HEIGHT * 3.0)),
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
                let total_rows = self.row_count();
                let max_scroll = (total_rows as f32 * ROW_HEIGHT + 12.0 - vp_h).max(0.0);
                (true, self.scroll_by(ctx, max_scroll - self.scroll_y))
            }
            _ => (false, Task::none()),
        }
    }

    fn view(&self, palette: AppPalette, font_spec: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        let font = crate::resolve_font(font_spec, Font::MONOSPACE);
        let font_size = font_spec.clamped_size() as f32;
        let row_h = crate::line_height_for_font_size(font_spec.clamped_size());
        let mut root = column![].width(Length::Fill).height(Length::Fill);

        if self.seekable {
            let jump_input = text_input("Offset (e.g. 0x1000)", &self.jump_input)
                .on_input(PreviewEvent::JumpInputChanged)
                .on_submit(PreviewEvent::JumpSubmit)
                .size(12)
                .width(Length::Fixed(180.0))
                .padding(Padding::from([2, 6]))
                .style(input_style(palette));

            let go_btn = button(text("Go").size(12))
                .padding(Padding::from([2, 8]))
                .style(control_button_style(palette))
                .on_press(PreviewEvent::JumpSubmit);

            let mut bar_row = row![
                text("Go to offset:")
                    .size(12)
                    .color(to_color(palette.muted_fg)),
                jump_input,
                go_btn,
            ]
            .spacing(6)
            .align_y(Vertical::Center);

            if let Some(err) = &self.jump_error {
                bar_row = bar_row.push(text(err).size(12).color(to_color(palette.danger_fg)));
            }

            bar_row = bar_row.push(Space::new().width(Length::Fill));

            root = root
                .push(container(bar_row).padding(Padding::from([4, 10])).width(Length::Fill))
                .push(
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                );
        }

        if let Some(err) = &self.error {
            return root
                .push(
                    container(text(err).size(13).color(to_color(palette.danger_fg)))
                        .padding(12),
                )
                .into();
        }

        let total_rows = self.row_count();
        let vp_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            600.0
        };
        let first = ((self.scroll_y / row_h).floor() as usize).saturating_sub(OVERSCAN_ROWS);
        let visible = ((vp_h / row_h).ceil() as usize) + OVERSCAN_ROWS * 2;
        let last = (first + visible).min(total_rows);

        let top_space = first as f32 * row_h;
        let bottom_space = (total_rows.saturating_sub(last)) as f32 * row_h;

        let mut list = column![].width(Length::Fill).padding(Padding::from([6, 10]));
        if top_space > 0.0 {
            list = list.push(Space::new().height(top_space));
        }

        for idx in first..last {
            list = list.push(
                container(
                    text(self.format_row(idx))
                        .font(font)
                        .size(font_size)
                        .color(to_color(palette.view_fg))
                        .wrapping(text::Wrapping::None),
                )
                .height(row_h)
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

        root = root.push(body);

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

            root = root
                .push(
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                )
                .push(
                    container(
                        row![
                            text(self.status_text())
                                .size(12)
                                .color(to_color(palette.muted_fg)),
                            Space::new().width(Length::Fill),
                            load_btn,
                        ]
                        .align_y(Vertical::Center),
                    )
                    .padding(Padding::from([4, 10]))
                    .width(Length::Fill),
                );
        }

        root.into()
    }

    fn status_text(&self) -> String {
        let end = self.base_offset + self.bytes.len() as u64;
        match self.total_size {
            Some(total) => format!(
                "0x{:X}–0x{:X} / {} ({})",
                self.base_offset,
                end,
                format_size(total),
                if self.seekable { "seekable" } else { "stream" }
            ),
            None => format!("0x{:X}–0x{:X}", self.base_offset, end),
        }
    }
}
