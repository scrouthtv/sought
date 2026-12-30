use crate::pan_zoom::{PanZoomArea, PanZoomState};
use crate::registry::{PreviewContext, PreviewEvent, PreviewInstance, PreviewModule};
use crate::stream::load_document_task;
use crate::styles::{control_button_style, divider_style, to_color};
use iced::alignment::Vertical;
use iced::keyboard::{Key, Modifiers};
use iced::widget::{button, column, container, image as iced_image, row, svg, text, Space};
use iced::{ContentFit, Element, Length, Padding, Task};
use sought_fs::format_size;
use sought_theme::AppPalette;

/// Built-in image viewer accepting `image/*` (including raster formats and SVG).
pub struct ImageModule;

impl PreviewModule for ImageModule {
    fn label(&self) -> &'static str {
        "Image"
    }

    fn priority(&self) -> u8 {
        80
    }

    fn accepted_mimes(&self) -> &'static [&'static str] {
        &["image/*"]
    }

    fn create(&self) -> Box<dyn PreviewInstance> {
        Box::new(ImageInstance::default())
    }
}

#[derive(Default)]
enum ImageState {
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
    Raster(iced_image::Handle),
    Svg(svg::Handle),
    Error(String),
}

#[derive(Default)]
struct ImageInstance {
    state: ImageState,
    is_svg: bool,
    bytes_len: u64,
    pan_zoom: PanZoomState,
}

impl PreviewInstance for ImageInstance {
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent> {
        self.is_svg = ctx
            .mime
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("image/svg+xml"))
            || ctx
                .path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        self.state = ImageState::Loading;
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
                self.state = ImageState::Progress {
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
                self.state = ImageState::TooLarge {
                    file_size,
                    limit_bytes,
                };
                Task::none()
            }
            PreviewEvent::DocumentLoaded { generation, bytes } if generation == ctx.generation => {
                self.bytes_len = bytes.len() as u64;
                if self.is_svg {
                    self.state = ImageState::Svg(svg::Handle::from_memory(bytes));
                } else {
                    self.state = ImageState::Raster(iced_image::Handle::from_bytes(bytes));
                }
                Task::none()
            }
            PreviewEvent::LoadError {
                generation,
                message,
            } if generation == ctx.generation => {
                if message != "Cancelled" {
                    self.state = ImageState::Error(message);
                }
                Task::none()
            }
            PreviewEvent::ForceLoad => {
                self.state = ImageState::Loading;
                load_document_task(ctx, true)
            }
            PreviewEvent::PanZoom(ev) => {
                self.pan_zoom.apply(ev);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.pan_zoom.modifiers = modifiers;
    }

    fn handle_key(
        &mut self,
        _ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        use crate::pan_zoom::{PanZoomEvent, ZoomMode};
        use iced::keyboard::key::Named;
        if modifiers.is_empty() && matches!(self.pan_zoom.zoom_mode, ZoomMode::Manual(_)) {
            const PAN_STEP: f32 = 48.0;
            match key {
                Key::Named(Named::ArrowUp) => {
                    self.pan_zoom.apply(PanZoomEvent::PanBy { dx: 0.0, dy: PAN_STEP });
                    return (true, Task::none());
                }
                Key::Named(Named::ArrowDown) => {
                    self.pan_zoom.apply(PanZoomEvent::PanBy { dx: 0.0, dy: -PAN_STEP });
                    return (true, Task::none());
                }
                Key::Named(Named::ArrowLeft) => {
                    self.pan_zoom.apply(PanZoomEvent::PanBy { dx: PAN_STEP, dy: 0.0 });
                    return (true, Task::none());
                }
                Key::Named(Named::ArrowRight) => {
                    self.pan_zoom.apply(PanZoomEvent::PanBy { dx: -PAN_STEP, dy: 0.0 });
                    return (true, Task::none());
                }
                Key::Named(Named::PageUp) => {
                    self.pan_zoom.apply(PanZoomEvent::PanBy { dx: 0.0, dy: PAN_STEP * 5.0 });
                    return (true, Task::none());
                }
                Key::Named(Named::PageDown) => {
                    self.pan_zoom.apply(PanZoomEvent::PanBy { dx: 0.0, dy: -PAN_STEP * 5.0 });
                    return (true, Task::none());
                }
                _ => {}
            }
        }
        if modifiers.is_empty() || modifiers == Modifiers::SHIFT {
            match key {
                Key::Character(c) if c == "+" || c == "=" => {
                    self.pan_zoom.apply(PanZoomEvent::ZoomIn);
                    return (true, Task::none());
                }
                Key::Character(c) if c == "-" => {
                    self.pan_zoom.apply(PanZoomEvent::ZoomOut);
                    return (true, Task::none());
                }
                Key::Character(c) if c == "0" => {
                    self.pan_zoom.apply(PanZoomEvent::Fit);
                    return (true, Task::none());
                }
                _ => {}
            }
        }
        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, _font: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        match &self.state {
            ImageState::Loading => centered_message("Loading image...", palette),
            ImageState::Progress { loaded, total } => {
                let msg = match total {
                    Some(t) => format!("Loading image... {} / {}", format_size(*loaded), format_size(*t)),
                    None => format!("Loading image... {}", format_size(*loaded)),
                };
                centered_message(msg, palette)
            }
            ImageState::TooLarge {
                file_size,
                limit_bytes,
            } => too_large_view(*file_size, *limit_bytes, "image", palette),
            ImageState::Error(err) => container(text(err).size(13).color(to_color(palette.danger_fg)))
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            ImageState::Raster(handle) => {
                let img = iced_image(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fill);
                wrap_pan_zoom(img, &self.pan_zoom, palette)
            }
            ImageState::Svg(handle) => {
                let widget = svg(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fill);
                wrap_pan_zoom(widget, &self.pan_zoom, palette)
            }
        }
    }

    fn status_text(&self) -> String {
        if self.bytes_len > 0 {
            format!(
                "{} • {}",
                format_size(self.bytes_len),
                self.pan_zoom.label()
            )
        } else {
            String::new()
        }
    }
}

fn wrap_pan_zoom<'a>(
    content: impl Into<Element<'a, PreviewEvent>>,
    pan_zoom: &PanZoomState,
    palette: AppPalette,
) -> Element<'a, PreviewEvent> {
    let toolbar = container(
        row![
            Space::new().width(Length::Fill),
            pan_zoom.controls(palette, PreviewEvent::PanZoom),
        ]
        .align_y(Vertical::Center),
    )
    .padding(Padding::from([4, 10]))
    .width(Length::Fill);

    let area = PanZoomArea::new(content, pan_zoom, PreviewEvent::PanZoom);

    column![
        toolbar,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        area,
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

pub(crate) fn centered_message<'a>(
    msg: impl Into<String>,
    palette: AppPalette,
) -> Element<'a, PreviewEvent> {
    container(
        text(msg.into())
            .size(13)
            .color(to_color(palette.muted_fg)),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

pub(crate) fn too_large_view<'a>(
    file_size: u64,
    limit_bytes: u64,
    kind: &str,
    palette: AppPalette,
) -> Element<'a, PreviewEvent> {
    let load_btn = button(text("Load anyway").size(13))
        .padding(Padding::from([4, 12]))
        .style(control_button_style(palette))
        .on_press(PreviewEvent::ForceLoad);

    let text_btn = button(text("View as Text").size(13))
        .padding(Padding::from([4, 12]))
        .style(control_button_style(palette))
        .on_press(PreviewEvent::SwitchToText);

    let hex_btn = button(text("View as Hex").size(13))
        .padding(Padding::from([4, 12]))
        .style(control_button_style(palette))
        .on_press(PreviewEvent::SwitchToHex);

    container(
        column![
            text(format!(
                "This {kind} is {} (auto-load limit is {}).",
                format_size(file_size),
                format_size(limit_bytes)
            ))
            .size(13)
            .color(to_color(palette.view_fg)),
            row![load_btn, text_btn, hex_btn].spacing(8),
        ]
        .spacing(12)
        .align_x(iced::Alignment::Center),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}
