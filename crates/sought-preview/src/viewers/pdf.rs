use crate::pan_zoom::{PanZoomArea, PanZoomState};
use crate::registry::{PreviewContext, PreviewEvent, PreviewInstance, PreviewModule};
use crate::stream::{load_document_task, run_on_worker};
use crate::styles::{control_button_style, divider_style, to_color};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::{button, column, container, image as iced_image, row, text, Space};
use iced::{ContentFit, Element, Length, Padding, Task};
use sought_fs::format_size;
use sought_theme::AppPalette;
use std::sync::Arc;

/// Built-in pure-Rust PDF viewer powered by `hayro`.
///
/// Loads PDF bytes off the UI thread in cancellable chunks (since PDFs store their `xref` table
/// at EOF), parses once into `Arc<Pdf>`, and lazily rasterizes only the active page on demand.
pub struct PdfModule;

impl PreviewModule for PdfModule {
    fn label(&self) -> &'static str {
        "PDF"
    }

    fn priority(&self) -> u8 {
        90
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["application/pdf"]
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(PdfInstance::default())
    }
}

struct ParsedPdf {
    pdf: hayro::hayro_syntax::Pdf,
    page_count: usize,
}

struct RenderedPage {
    page_index: usize,
    scale_key: u32,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

enum PdfPayload {
    Parsed(Result<Arc<ParsedPdf>, String>),
    PageRendered(RenderedPage),
}

#[derive(Default)]
enum PdfState {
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
    Parsing,
    Ready {
        doc: Arc<ParsedPdf>,
        page_index: usize,
        rendering: bool,
        current_handle: Option<iced_image::Handle>,
        rendered_scale_key: u32,
    },
    Error(String),
}

#[derive(Default)]
struct PdfInstance {
    state: PdfState,
    bytes_len: u64,
    pan_zoom: PanZoomState,
}

impl PdfInstance {
    fn current_render_scale(&self) -> f32 {
        (self.pan_zoom.zoom_factor() * 1.5).clamp(0.75, 4.0)
    }

    fn scale_key(scale: f32) -> u32 {
        (scale * 100.0).round() as u32
    }

    fn spawn_render_page(
        ctx: &PreviewContext,
        doc: Arc<ParsedPdf>,
        page_index: usize,
        scale: f32,
    ) -> Task<PreviewEvent> {
        let generation = ctx.generation;
        let scale_key = Self::scale_key(scale);
        run_on_worker(move || {
            let pages = doc.pdf.pages();
            let Some(page) = pages.get(page_index) else {
                return PreviewEvent::LoadError {
                    generation,
                    message: format!("PDF page {} out of range", page_index + 1),
                };
            };
            let interpreter_settings = hayro::hayro_interpret::InterpreterSettings::default();
            let render_settings = hayro::RenderSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: hayro::vello_cpu::color::palette::css::WHITE,
                ..Default::default()
            };
            let pixmap = hayro::render(page, &interpreter_settings, &render_settings);
            let width = pixmap.width() as u32;
            let height = pixmap.height() as u32;
            let rgba: Vec<u8> = pixmap
                .take_unpremultiplied()
                .into_iter()
                .flat_map(|p| [p.r, p.g, p.b, p.a])
                .collect();
            PreviewEvent::Opaque {
                generation,
                payload: Arc::new(PdfPayload::PageRendered(RenderedPage {
                    page_index,
                    scale_key,
                    width,
                    height,
                    rgba,
                })),
            }
        })
    }
}

impl PreviewInstance for PdfInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.state = PdfState::Loading;
        self.pan_zoom = PanZoomState::default();
        load_document_task(ctx, false)
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::DocumentProgress {
                generation,
                bytes_loaded,
                total_size,
            } if generation == ctx.generation => {
                self.state = PdfState::Progress {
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
                self.state = PdfState::TooLarge {
                    file_size,
                    limit_bytes,
                };
                Task::none()
            }
            PreviewEvent::DocumentLoaded { generation, bytes } if generation == ctx.generation => {
                self.bytes_len = bytes.len() as u64;
                self.state = PdfState::Parsing;
                run_on_worker(move || {
                    let result = hayro::hayro_syntax::Pdf::new(Arc::new(bytes))
                        .map(|pdf| {
                            let page_count = pdf.pages().len();
                            Arc::new(ParsedPdf { pdf, page_count })
                        })
                        .map_err(|err| format!("Failed to parse PDF: {err:?}"));
                    PreviewEvent::Opaque {
                        generation,
                        payload: Arc::new(PdfPayload::Parsed(result)),
                    }
                })
            }
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                let Some(pdf_payload) = payload.downcast_ref::<PdfPayload>() else {
                    return Task::none();
                };
                match pdf_payload {
                    PdfPayload::Parsed(Ok(doc)) => {
                        if doc.page_count == 0 {
                            self.state = PdfState::Error("PDF has no pages.".to_string());
                            return Task::none();
                        }
                        let doc = Arc::clone(doc);
                        let scale = self.current_render_scale();
                        self.state = PdfState::Ready {
                            doc: Arc::clone(&doc),
                            page_index: 0,
                            rendering: true,
                            current_handle: None,
                            rendered_scale_key: 0,
                        };
                        Self::spawn_render_page(ctx, doc, 0, scale)
                    }
                    PdfPayload::Parsed(Err(err)) => {
                        self.state = PdfState::Error(err.clone());
                        Task::none()
                    }
                    PdfPayload::PageRendered(rendered) => {
                        if let PdfState::Ready {
                            page_index,
                            rendering,
                            current_handle,
                            rendered_scale_key,
                            ..
                        } = &mut self.state
                            && *page_index == rendered.page_index
                        {
                            *rendering = false;
                            *rendered_scale_key = rendered.scale_key;
                            *current_handle = Some(iced_image::Handle::from_rgba(
                                rendered.width,
                                rendered.height,
                                rendered.rgba.clone(),
                            ));
                        }
                        Task::none()
                    }
                }
            }
            PreviewEvent::LoadError {
                generation,
                message,
            } if generation == ctx.generation => {
                if message != "Cancelled" {
                    self.state = PdfState::Error(message);
                }
                Task::none()
            }
            PreviewEvent::ForceLoad => {
                self.state = PdfState::Loading;
                load_document_task(ctx, true)
            }
            PreviewEvent::PdfPrevPage => {
                let scale = self.current_render_scale();
                if let PdfState::Ready {
                    doc,
                    page_index,
                    rendering,
                    ..
                } = &mut self.state
                    && *page_index > 0
                {
                    *page_index -= 1;
                    *rendering = true;
                    let idx = *page_index;
                    let doc = Arc::clone(doc);
                    return Self::spawn_render_page(ctx, doc, idx, scale);
                }
                Task::none()
            }
            PreviewEvent::PdfNextPage => {
                let scale = self.current_render_scale();
                if let PdfState::Ready {
                    doc,
                    page_index,
                    rendering,
                    ..
                } = &mut self.state
                    && *page_index + 1 < doc.page_count
                {
                    *page_index += 1;
                    *rendering = true;
                    let idx = *page_index;
                    let doc = Arc::clone(doc);
                    return Self::spawn_render_page(ctx, doc, idx, scale);
                }
                Task::none()
            }
            PreviewEvent::PanZoom(ev) => {
                self.pan_zoom.apply(ev);
                let next_scale = self.current_render_scale();
                let next_key = Self::scale_key(next_scale);
                if let PdfState::Ready {
                    doc,
                    page_index,
                    rendering,
                    rendered_scale_key,
                    ..
                } = &mut self.state
                    && !*rendering
                    && next_key.abs_diff(*rendered_scale_key) >= 40
                {
                    *rendering = true;
                    let doc = Arc::clone(doc);
                    let idx = *page_index;
                    return Self::spawn_render_page(ctx, doc, idx, next_scale);
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn handle_key(
        &mut self,
        ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        if modifiers.is_empty() {
            match key {
                Key::Named(Named::ArrowLeft) | Key::Named(Named::PageUp) => {
                    return (true, self.update(ctx, PreviewEvent::PdfPrevPage));
                }
                Key::Named(Named::ArrowRight) | Key::Named(Named::PageDown) => {
                    return (true, self.update(ctx, PreviewEvent::PdfNextPage));
                }
                Key::Character(c) if c == "-" => {
                    return (
                        true,
                        self.update(ctx, PreviewEvent::PanZoom(crate::pan_zoom::PanZoomEvent::ZoomOut)),
                    );
                }
                Key::Character(c) if c == "0" => {
                    return (
                        true,
                        self.update(ctx, PreviewEvent::PanZoom(crate::pan_zoom::PanZoomEvent::Fit)),
                    );
                }
                _ => {}
            }
        }
        if (modifiers.is_empty() || modifiers == Modifiers::SHIFT)
            && matches!(key, Key::Character(c) if c == "+" || c == "=")
        {
            return (
                true,
                self.update(ctx, PreviewEvent::PanZoom(crate::pan_zoom::PanZoomEvent::ZoomIn)),
            );
        }
        (false, Task::none())
    }

    fn view(&self, palette: AppPalette) -> Element<'_, PreviewEvent> {
        match &self.state {
            PdfState::Loading => centered("Loading PDF...", palette),
            PdfState::Parsing => centered("Parsing PDF...", palette),
            PdfState::Progress { loaded, total } => {
                let msg = match total {
                    Some(t) => format!("Loading PDF... {} / {}", format_size(*loaded), format_size(*t)),
                    None => format!("Loading PDF... {}", format_size(*loaded)),
                };
                centered(msg, palette)
            }
            PdfState::TooLarge {
                file_size,
                limit_bytes,
            } => {
                let load_btn = button(text("Load anyway").size(13))
                    .padding(Padding::from([4, 12]))
                    .style(control_button_style(palette))
                    .on_press(PreviewEvent::ForceLoad);
                let hex_btn = button(text("View as Hex").size(13))
                    .padding(Padding::from([4, 12]))
                    .style(control_button_style(palette))
                    .on_press(PreviewEvent::SwitchToHex);
                container(
                    column![
                        text(format!(
                            "This PDF is {} (auto-load limit is {}).",
                            format_size(*file_size),
                            format_size(*limit_bytes)
                        ))
                        .size(13)
                        .color(to_color(palette.view_fg)),
                        row![load_btn, hex_btn].spacing(8),
                    ]
                    .spacing(12)
                    .align_x(iced::Alignment::Center),
                )
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
            }
            PdfState::Error(err) => container(text(err).size(13).color(to_color(palette.danger_fg)))
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            PdfState::Ready {
                doc,
                page_index,
                rendering,
                current_handle,
                ..
            } => {
                let prev_btn = button(text("Prev").size(12))
                    .padding(Padding::from([2, 8]))
                    .style(control_button_style(palette))
                    .on_press_maybe((*page_index > 0).then_some(PreviewEvent::PdfPrevPage));
                let next_btn = button(text("Next").size(12))
                    .padding(Padding::from([2, 8]))
                    .style(control_button_style(palette))
                    .on_press_maybe(
                        (*page_index + 1 < doc.page_count).then_some(PreviewEvent::PdfNextPage),
                    );
                let page_label = text(format!(
                    "Page {} / {}{}",
                    page_index + 1,
                    doc.page_count,
                    if *rendering { " (rendering…)" } else { "" }
                ))
                .size(12)
                .color(to_color(palette.muted_fg));

                let toolbar = container(
                    row![
                        prev_btn,
                        page_label,
                        next_btn,
                        Space::new().width(Length::Fill),
                        self.pan_zoom.controls(palette, PreviewEvent::PanZoom),
                    ]
                    .spacing(6)
                    .align_y(Vertical::Center),
                )
                .padding(Padding::from([4, 10]))
                .width(Length::Fill);

                let content: Element<'_, PreviewEvent> = if let Some(handle) = current_handle {
                    PanZoomArea::new(
                        iced_image(handle.clone())
                            .content_fit(ContentFit::Contain)
                            .width(Length::Fill)
                            .height(Length::Fill),
                        PreviewEvent::PanZoom,
                    )
                    .into()
                } else {
                    centered("Rendering page...", palette)
                };

                column![
                    toolbar,
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                    content,
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            }
        }
    }

    fn status_text(&self) -> String {
        match &self.state {
            PdfState::Ready {
                doc, page_index, ..
            } => format!(
                "{} • Page {}/{}",
                format_size(self.bytes_len),
                page_index + 1,
                doc.page_count
            ),
            _ if self.bytes_len > 0 => format_size(self.bytes_len),
            _ => String::new(),
        }
    }
}

fn centered<'a>(msg: impl Into<String>, palette: AppPalette) -> Element<'a, PreviewEvent> {
    container(text(msg.into()).size(13).color(to_color(palette.muted_fg)))
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
}
