use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{load_document_task, search_utf8_stream};
use crate::styles::{divider_style, to_color};
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{column, container, markdown, scrollable, text, Id, Space};
use iced::{Element, Length, Padding, Task};
use sought_fs::{format_size, FileEntry};
use sought_theme::AppPalette;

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
    Ready(Vec<markdown::Item>),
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
}

impl PreviewInstance for MarkdownInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.scroll_id = ctx.scroll_id.clone();
        self.state = MarkdownState::Loading;
        load_document_task(ctx, false)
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
                let items = markdown::parse(&source).collect();
                self.state = MarkdownState::Ready(items);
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
        let page = (vp_h - 40.0).max(80.0);
        match key {
            Key::Named(Named::ArrowUp) => (true, self.scroll_by(ctx, -60.0)),
            Key::Named(Named::ArrowDown) => (true, self.scroll_by(ctx, 60.0)),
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
                let max_scroll = (self.content_height - vp_h).max(0.0);
                (true, self.scroll_by(ctx, max_scroll - self.scroll_y))
            }
            _ => (false, Task::none()),
        }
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
            MarkdownState::Ready(items) => {
                let md_theme = if palette.is_dark {
                    iced::Theme::Dark
                } else {
                    iced::Theme::Light
                };
                let style = markdown::Style::from_palette(md_theme.palette());
                let settings = markdown::Settings::with_text_size(14, style);
                let content = markdown::view(items, settings).map(|url| {
                    PreviewEvent::OpenUrl(url.to_string())
                });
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
        if self.bytes_len > 0 {
            format_size(self.bytes_len)
        } else {
            String::new()
        }
    }
}
