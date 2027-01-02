use crate::cursor::primary_modifier;
use crate::pan_zoom::{PanZoomArea, PanZoomState};
use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{run_preview_worker, search_utf8_stream};
use crate::styles::{centered_message, divider_style, to_color, too_large_view};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::keyboard::{Key, Modifiers};
use iced::mouse;
use iced::widget::{column, container, image as iced_image, row, stack, svg, text, Space};
use iced::{
    Background, Border, Color, ContentFit, Element, Event, Length, Padding, Point, Rectangle,
    Shadow, Size, Task,
};
use sought_fs::{format_size, spawn_worker, WorkerError, WorkerLane};
use sought_theme::AppPalette;
use std::io::Cursor;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Cap the GPU display texture's longest edge at 4096 px so giant 24–100 MP images upload a
/// crisp texture safely within GPU limits without stalling `wgpu`, while retaining the
/// full-resolution zero-copy RGBA buffer for pixel-exact `Ctrl+C` cropping.
const MAX_DISPLAY_DIM: u32 = 4096;
const IMAGE_READ_STEP: usize = 512 * 1024;
const IMAGE_PROGRESS_STEP: u64 = 2 * 1024 * 1024;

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

    fn supports_search(&self, mime: Option<&str>, entry: &sought_fs::FileEntry) -> bool {
        is_svg_entry(mime, &entry.path)
    }

    fn search_text(
        &self,
        fs: &dyn sought_fs::FileSystem,
        entry: &sought_fs::FileEntry,
        query: &SearchQuery,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<SearchOutcome, String> {
        if !is_svg_entry(entry.mime_type.as_deref(), &entry.path) {
            return Ok(SearchOutcome::Unsupported);
        }
        search_utf8_stream(fs, &entry.path, query, cancel)
    }
}

fn is_svg_entry(mime: Option<&str>, path: &std::path::Path) -> bool {
    mime.is_some_and(|m| {
        m.split(';')
            .next()
            .unwrap_or(m)
            .trim()
            .eq_ignore_ascii_case("image/svg+xml")
    }) || path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PixelRect {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

impl PixelRect {
    pub(crate) fn from_points(a: (u32, u32), b: (u32, u32)) -> Self {
        let x0 = a.0.min(b.0);
        let y0 = a.1.min(b.1);
        let x1 = a.0.max(b.0);
        let y1 = a.1.max(b.1);
        Self {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }
}

/// Compute the displayed sub-rectangle of an image fitted with `ContentFit::Contain`
/// inside `bounds`, avoiding letterbox drift at any aspect ratio or zoom level.
pub(crate) fn displayed_image_rect(bounds: Rectangle, img_w: u32, img_h: u32) -> Rectangle {
    if img_w == 0 || img_h == 0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width / img_w as f32).min(bounds.height / img_h as f32);
    let draw_w = img_w as f32 * scale;
    let draw_h = img_h as f32 * scale;
    let x = bounds.x + (bounds.width - draw_w) * 0.5;
    let y = bounds.y + (bounds.height - draw_h) * 0.5;
    Rectangle::new(Point::new(x, y), Size::new(draw_w, draw_h))
}

pub(crate) fn screen_to_pixel(
    pos: Point,
    displayed: Rectangle,
    img_w: u32,
    img_h: u32,
) -> (u32, u32) {
    let nx = ((pos.x - displayed.x) / displayed.width.max(1.0)).clamp(0.0, 1.0);
    let ny = ((pos.y - displayed.y) / displayed.height.max(1.0)).clamp(0.0, 1.0);
    let px = (nx * img_w as f32).round().clamp(0.0, img_w as f32) as u32;
    let py = (ny * img_h as f32).round().clamp(0.0, img_h as f32) as u32;
    (px, py)
}

fn pixel_rect_to_screen(rect: PixelRect, displayed: Rectangle, img_w: u32, img_h: u32) -> Rectangle {
    let sx = displayed.width / img_w.max(1) as f32;
    let sy = displayed.height / img_h.max(1) as f32;
    Rectangle::new(
        Point::new(displayed.x + rect.x as f32 * sx, displayed.y + rect.y as f32 * sy),
        Size::new(rect.w as f32 * sx, rect.h as f32 * sy),
    )
}

struct DecodedRgba {
    width: u32,
    height: u32,
    handle: iced_image::Handle,
}

fn crop_and_encode_png(rgba: &DecodedRgba, rect: PixelRect) -> Result<Vec<u8>, String> {
    let x = rect.x.min(rgba.width);
    let y = rect.y.min(rgba.height);
    let w = rect.w.min(rgba.width.saturating_sub(x));
    let h = rect.h.min(rgba.height.saturating_sub(y));
    if w == 0 || h == 0 {
        return Err("Selection is empty".to_string());
    }
    let src: &[u8] = match &rgba.handle {
        iced_image::Handle::Rgba { pixels, .. } => pixels.as_ref(),
        _ => return Err("Image buffer unavailable".to_string()),
    };
    let stride = rgba.width as usize * 4;
    let row_bytes = w as usize * 4;
    let mut cropped_raw = Vec::with_capacity(row_bytes * h as usize);
    for row in y..(y + h) {
        let start = row as usize * stride + x as usize * 4;
        let end = start + row_bytes;
        if end > src.len() {
            return Err("Image buffer truncated".to_string());
        }
        cropped_raw.extend_from_slice(&src[start..end]);
    }
    let cropped = image::RgbaImage::from_raw(w, h, cropped_raw)
        .ok_or_else(|| "Failed to construct cropped image".to_string())?;
    let mut buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(cropped)
        .write_to(&mut buf, image::ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(buf.into_inner())
}

/// Scan JPEG header segments in `bytes` for BOTH an embedded EXIF APP1 thumbnail
/// (`FF D8 ... FF D9`) and the main image's SOF dimensions `(full_w, full_h)` so the preview
/// thumbnail can be aspect-matched to the exact final layout rectangle (preventing black-bar
/// jumps, orientation flashes, and toolbar relayout flicker).
fn extract_exif_preview_and_dims(bytes: &[u8]) -> (Option<&[u8]>, Option<(u32, u32)>) {
    if bytes.len() < 20 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return (None, None);
    }
    let mut thumb: Option<&[u8]> = None;
    let mut full_dims: Option<(u32, u32)> = None;
    let mut pos = 2usize;
    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xFF {
            break;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        // Stop at Start of Scan (SOS) or EOI.
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if pos + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            break;
        }
        let seg_data = &bytes[pos + 2..pos + seg_len];
        if thumb.is_none() && marker == 0xE1 && seg_data.starts_with(b"Exif\0\0") {
            let exif = &seg_data[6..];
            if let Some(soi) = exif.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF])
                && let Some(rel_eoi) = exif[soi + 3..]
                    .windows(2)
                    .rposition(|w| w == [0xFF, 0xD9])
            {
                let end = soi + 3 + rel_eoi + 2;
                if end - soi >= 64 {
                    thumb = Some(&exif[soi..end]);
                }
            }
        } else if full_dims.is_none()
            && matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
            && seg_data.len() >= 5
        {
            let h = u16::from_be_bytes([seg_data[1], seg_data[2]]) as u32;
            let w = u16::from_be_bytes([seg_data[3], seg_data[4]]) as u32;
            if w > 0 && h > 0 {
                full_dims = Some((w, h));
            }
        }
        if thumb.is_some() && full_dims.is_some() {
            break;
        }
        pos += seg_len;
    }
    (thumb, full_dims)
}

/// Center-crop an EXIF thumbnail to match the full image's aspect ratio (stripping 4:3 letterbox
/// bars commonly baked into 160×120 camera thumbnails) so swapping to full-res never jumps.
fn crop_thumb_to_aspect(rgba: &image::RgbaImage, target_w: u32, target_h: u32) -> image::RgbaImage {
    let tw = rgba.width();
    let th = rgba.height();
    if tw == 0 || th == 0 || target_w == 0 || target_h == 0 {
        return rgba.clone();
    }
    let thumb_ar = tw as f64 / th as f64;
    let target_ar = target_w as f64 / target_h as f64;
    if (thumb_ar - target_ar).abs() / target_ar < 0.02 {
        return rgba.clone();
    }
    let (cw, ch) = if thumb_ar > target_ar {
        (((th as f64 * target_ar).round() as u32).clamp(1, tw), th)
    } else {
        (tw, ((tw as f64 / target_ar).round() as u32).clamp(1, th))
    };
    let x = (tw - cw) / 2;
    let y = (th - ch) / 2;
    image::imageops::crop_imm(rgba, x, y, cw, ch).to_image()
}

/// Fast O(output_pixels) integer nearest-stride downscaler for huge images (> 4096 px).
/// Runs in < 5 ms even on 50–100 MP images (including unoptimized debug builds), avoiding
/// multi-second `FilterType::Triangle` float resampling passes.
fn fast_downscale_rgba(src: &[u8], src_w: u32, src_h: u32, max_dim: u32) -> (u32, u32, Vec<u8>) {
    let scale = max_dim as f64 / src_w.max(src_h) as f64;
    let dst_w = ((src_w as f64 * scale).round() as u32).max(1);
    let dst_h = ((src_h as f64 * scale).round() as u32).max(1);
    let mut dst = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let src_stride = src_w as usize * 4;
    let dst_stride = dst_w as usize * 4;
    // Precompute source X byte offsets so the inner loop has zero divisions.
    let x_offsets: Vec<usize> = (0..dst_w as usize)
        .map(|dx| ((dx as u64 * src_w as u64) / dst_w as u64) as usize * 4)
        .collect();
    for dy in 0..dst_h as usize {
        let sy = ((dy as u64 * src_h as u64) / dst_h as u64) as usize;
        let src_row = &src[sy * src_stride..(sy + 1) * src_stride];
        let dst_row = &mut dst[dy * dst_stride..(dy + 1) * dst_stride];
        for (dx, &sx_off) in x_offsets.iter().enumerate() {
            let d = dx * 4;
            dst_row[d..d + 4].copy_from_slice(&src_row[sx_off..sx_off + 4]);
        }
    }
    (dst_w, dst_h, dst)
}

fn decode_raster_to_payload(bytes: &[u8]) -> ImagePayload {
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let orig_w = rgba.width();
            let orig_h = rgba.height();
            let raw = rgba.into_raw();
            let display_handle = if orig_w.max(orig_h) > MAX_DISPLAY_DIM {
                let (dw, dh, downscaled) = fast_downscale_rgba(&raw, orig_w, orig_h, MAX_DISPLAY_DIM);
                iced_image::Handle::from_rgba(dw, dh, downscaled)
            } else {
                // Zero-copy: share the underlying `Bytes` inside `Handle::Rgba` via O(1) clone.
                let full_handle = iced_image::Handle::from_rgba(orig_w, orig_h, raw);
                return ImagePayload::Decoded {
                    rgba: Arc::new(DecodedRgba {
                        width: orig_w,
                        height: orig_h,
                        handle: full_handle.clone(),
                    }),
                    handle: full_handle,
                    bytes_len: bytes.len() as u64,
                };
            };
            let full_handle = iced_image::Handle::from_rgba(orig_w, orig_h, raw);
            ImagePayload::Decoded {
                rgba: Arc::new(DecodedRgba {
                    width: orig_w,
                    height: orig_h,
                    handle: full_handle,
                }),
                handle: display_handle,
                bytes_len: bytes.len() as u64,
            }
        }
        Err(err) => ImagePayload::DecodeFailed(format!("Failed to decode image: {err}")),
    }
}

/// Stream, optionally paint an embedded EXIF thumbnail on chunk 1, and decode a raster or SVG
/// image in a single background worker without redundant UI-thread round-trips.
fn load_and_decode_image_task(
    ctx: &PreviewContext,
    is_svg: bool,
    force_override: bool,
) -> Task<PreviewEvent> {
    let fs = Arc::clone(&ctx.fs);
    let path = ctx.path.clone();
    let cancel = Arc::clone(&ctx.cancel);
    let generation = ctx.generation;
    let max_bytes = (ctx.config.clamped_max_auto_load_mb() as u64) * 1024 * 1024;

    use iced::futures::{executor::block_on, stream, SinkExt, StreamExt};

    let produce = move |mut tx: iced::futures::channel::mpsc::Sender<PreviewEvent>| {
        if cancel.load(Ordering::Acquire) || tx.is_closed() {
            return;
        }
        let total_size = fs.file_size(&path).ok();
        if !force_override
            && let Some(size) = total_size
            && size > max_bytes
        {
            let _ = block_on(tx.send(PreviewEvent::DocumentTooLarge {
                generation,
                file_size: size,
                limit_bytes: max_bytes,
            }));
            return;
        }

        let mut reader = match fs.open_read(&path) {
            Ok(r) => r,
            Err(message) => {
                let _ = block_on(tx.send(PreviewEvent::LoadError { generation, message }));
                return;
            }
        };

        let initial_cap = total_size
            .map(|s| (s.min(max_bytes) as usize).min(64 * 1024 * 1024))
            .unwrap_or(0);
        let mut bytes = Vec::with_capacity(initial_cap);
        let mut chunk = vec![0u8; IMAGE_READ_STEP];
        let mut last_report = 0u64;
        let mut checked_exif = is_svg;

        loop {
            if cancel.load(Ordering::Acquire) || tx.is_closed() {
                return;
            }
            let n = match reader.read(&mut chunk) {
                Ok(n) => n,
                Err(err) => {
                    let _ = block_on(tx.send(PreviewEvent::LoadError {
                        generation,
                        message: format!("Read error: {err}"),
                    }));
                    return;
                }
            };
            if n == 0 {
                break;
            }
            let next_len = bytes.len() as u64 + n as u64;
            if !force_override && next_len > max_bytes {
                let _ = block_on(tx.send(PreviewEvent::DocumentTooLarge {
                    generation,
                    file_size: total_size.unwrap_or(next_len),
                    limit_bytes: max_bytes,
                }));
                return;
            }
            bytes.extend_from_slice(&chunk[..n]);

            // For large JPEGs (> 512 KiB), paint the embedded EXIF thumbnail immediately while
            // the rest of the file finishes streaming and decoding, cropping it to the main
            // image's SOF aspect ratio so swapping to full-res never jumps or flickers.
            if !checked_exif && bytes.len() >= 64 * 1024 {
                checked_exif = true;
                if total_size.is_none_or(|s| s > 512 * 1024) {
                    let (maybe_thumb, full_dims) = extract_exif_preview_and_dims(&bytes);
                    if let Some(thumb) = maybe_thumb
                        && let Ok(img) = image::load_from_memory(thumb)
                    {
                        let rgba = img.to_rgba8();
                        let same_orient = full_dims.is_none_or(|(fw, fh)| {
                            (rgba.width() >= rgba.height()) == (fw >= fh)
                        });
                        if same_orient {
                            let matched = match full_dims {
                                Some((fw, fh)) => crop_thumb_to_aspect(&rgba, fw, fh),
                                None => rgba,
                            };
                            let handle = iced_image::Handle::from_rgba(
                                matched.width(),
                                matched.height(),
                                matched.into_raw(),
                            );
                            let _ = tx.try_send(PreviewEvent::Opaque {
                                generation,
                                payload: Arc::new(ImagePayload::Preview {
                                    handle,
                                    full_size: full_dims,
                                }),
                            });
                        }
                    }
                }
            }

            if next_len - last_report >= IMAGE_PROGRESS_STEP {
                last_report = next_len;
                let _ = tx.try_send(PreviewEvent::DocumentProgress {
                    generation,
                    bytes_loaded: next_len,
                    total_size,
                });
            }
        }

        if cancel.load(Ordering::Acquire) || tx.is_closed() {
            return;
        }
        if is_svg {
            let _ = block_on(tx.send(PreviewEvent::DocumentLoaded { generation, bytes }));
        } else {
            let payload = decode_raster_to_payload(&bytes);
            if !cancel.load(Ordering::Acquire) {
                let _ = block_on(tx.send(PreviewEvent::Opaque {
                    generation,
                    payload: Arc::new(payload),
                }));
            }
        }
    };

    let failed = move |error: WorkerError| PreviewEvent::LoadError {
        generation,
        message: error.to_string(),
    };
    Task::stream(stream::once(async move {
        let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
        match spawn_worker(WorkerLane::Stream, move || {
            let sender = tx.clone();
            if let Err(error) = sought_fs::run_worker_job(|| produce(sender)) {
                let _ = block_on(tx.send(failed(error)));
            }
        }) {
            Ok(job) => rx
                .map(move |event| {
                    let _keep_alive = &job;
                    event
                })
                .left_stream(),
            Err(error) => stream::once(async move { failed(error) }).right_stream(),
        }
    })
    .flatten())
}

enum ImagePayload {
    Preview {
        handle: iced_image::Handle,
        full_size: Option<(u32, u32)>,
    },
    Decoded {
        rgba: Arc<DecodedRgba>,
        handle: iced_image::Handle,
        bytes_len: u64,
    },
    DecodeFailed(String),
}

struct ImageSelectionOverlay<'a> {
    content: Element<'a, PreviewEvent>,
    img_size: Option<(u32, u32)>,
    selection: Option<PixelRect>,
    dragging: bool,
    palette: AppPalette,
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for ImageSelectionOverlay<'_> {
    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, PreviewEvent>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        let Some((img_w, img_h)) = self.img_size else {
            return;
        };
        let bounds = layout.bounds();
        let displayed = displayed_image_rect(bounds, img_w, img_h);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds) {
                    let (x, y) = screen_to_pixel(pos, displayed, img_w, img_h);
                    shell.publish(PreviewEvent::ImageSelectionStart { x, y });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if self.dragging => {
                let (x, y) = screen_to_pixel(*position, displayed, img_w, img_h);
                shell.publish(PreviewEvent::ImageSelectionUpdate { x, y });
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.dragging => {
                shell.publish(PreviewEvent::ImageSelectionEnd);
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if let Some((img_w, img_h)) = self.img_size
            && let Some(pos) = cursor.position_over(layout.bounds())
        {
            let displayed = displayed_image_rect(layout.bounds(), img_w, img_h);
            if displayed.contains(pos) {
                return mouse::Interaction::Crosshair;
            }
        }
        mouse::Interaction::default()
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );

        let Some((img_w, img_h)) = self.img_size else {
            return;
        };
        let Some(sel) = self.selection.filter(|r| !r.is_empty()) else {
            return;
        };

        let displayed = displayed_image_rect(layout.bounds(), img_w, img_h);
        let sr = pixel_rect_to_screen(sel, displayed, img_w, img_h);
        let scrim = Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.40));
        use iced::advanced::Renderer as _;

        // Draw scrim, selection border, and corner handles in a higher layer so `iced_wgpu`
        // composites them ON TOP OF the raster image (within a single layer, quads draw first).
        renderer.with_layer(layout.bounds(), |renderer| {
            // Top, bottom, left, right semi-transparent scrims outside the selection.
            let top_h = (sr.y - displayed.y).max(0.0);
            if top_h > 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            displayed.position(),
                            Size::new(displayed.width, top_h),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    scrim,
                );
            }
            let bot_y = sr.y + sr.height;
            let bot_h = (displayed.y + displayed.height - bot_y).max(0.0);
            if bot_h > 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(displayed.x, bot_y),
                            Size::new(displayed.width, bot_h),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    scrim,
                );
            }
            let left_w = (sr.x - displayed.x).max(0.0);
            if left_w > 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(displayed.x, sr.y),
                            Size::new(left_w, sr.height),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    scrim,
                );
            }
            let right_x = sr.x + sr.width;
            let right_w = (displayed.x + displayed.width - right_x).max(0.0);
            if right_w > 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(right_x, sr.y),
                            Size::new(right_w, sr.height),
                        ),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    scrim,
                );
            }

            // Crisp accent selection border.
            let accent = to_color(self.palette.accent);
            renderer.fill_quad(
                Quad {
                    bounds: sr,
                    border: Border {
                        color: accent,
                        width: 1.5,
                        radius: 0.0.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                },
                Background::Color(Color::TRANSPARENT),
            );

            // Corner handle indicators (6x6px).
            let hs = 6.0;
            let corners = [
                Point::new(sr.x - hs * 0.5, sr.y - hs * 0.5),
                Point::new(sr.x + sr.width - hs * 0.5, sr.y - hs * 0.5),
                Point::new(sr.x - hs * 0.5, sr.y + sr.height - hs * 0.5),
                Point::new(sr.x + sr.width - hs * 0.5, sr.y + sr.height - hs * 0.5),
            ];
            for c in corners {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(c, Size::new(hs, hs)),
                        border: Border {
                            color: Color::WHITE,
                            width: 1.0,
                            radius: 1.0.into(),
                        },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Background::Color(accent),
                );
            }
        });
    }
}

impl<'a> From<ImageSelectionOverlay<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: ImageSelectionOverlay<'a>) -> Self {
        Element::new(widget)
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
    preview_handle: Option<iced_image::Handle>,
    decoded_rgba: Option<Arc<DecodedRgba>>,
    img_size: Option<(u32, u32)>,
    sel_anchor: Option<(u32, u32)>,
    sel_cursor: Option<(u32, u32)>,
    dragging_selection: bool,
}

impl ImageInstance {
    fn active_selection(&self) -> Option<PixelRect> {
        let a = self.sel_anchor?;
        let b = self.sel_cursor?;
        let r = PixelRect::from_points(a, b);
        (!r.is_empty()).then_some(r)
    }

    fn clear_selection(&mut self) {
        self.sel_anchor = None;
        self.sel_cursor = None;
        self.dragging_selection = false;
    }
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
        self.preview_handle = None;
        self.decoded_rgba = None;
        self.img_size = None;
        self.clear_selection();
        load_and_decode_image_task(ctx, self.is_svg, false)
    }

    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent> {
        match event {
            PreviewEvent::DocumentProgress {
                generation,
                bytes_loaded,
                total_size,
            } if generation == ctx.generation => {
                // Keep showing an instant EXIF preview thumbnail if one is already on screen.
                if !matches!(self.state, ImageState::Raster(_)) {
                    self.state = ImageState::Progress {
                        loaded: bytes_loaded,
                        total: total_size,
                    };
                }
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
                self.decoded_rgba = None;
                self.img_size = None;
                self.clear_selection();
                if self.is_svg {
                    self.state = ImageState::Svg(svg::Handle::from_memory(bytes));
                    Task::none()
                } else {
                    let generation = ctx.generation;
                    run_preview_worker(generation, move || PreviewEvent::Opaque {
                        generation,
                        payload: Arc::new(decode_raster_to_payload(&bytes)),
                    })
                }
            }
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                if let Some(img_payload) = payload.downcast_ref::<ImagePayload>() {
                    match img_payload {
                        ImagePayload::Preview { handle, full_size } => {
                            if !matches!(self.state, ImageState::Raster(_)) {
                                self.preview_handle = Some(handle.clone());
                                if let Some(dims) = full_size {
                                    self.img_size = Some(*dims);
                                }
                                self.state = ImageState::Raster(handle.clone());
                            }
                        }
                        ImagePayload::Decoded {
                            rgba,
                            handle,
                            bytes_len,
                        } => {
                            self.bytes_len = *bytes_len;
                            self.img_size = Some((rgba.width, rgba.height));
                            self.decoded_rgba = Some(Arc::clone(rgba));
                            self.state = ImageState::Raster(handle.clone());
                        }
                        ImagePayload::DecodeFailed(msg) => {
                            self.state = ImageState::Error(msg.clone());
                        }
                    }
                }
                Task::none()
            }
            PreviewEvent::ImageSelectionStart { x, y } => {
                if let Some((w, h)) = self.img_size {
                    let pt = (x.min(w), y.min(h));
                    self.sel_anchor = Some(pt);
                    self.sel_cursor = Some(pt);
                    self.dragging_selection = true;
                }
                Task::none()
            }
            PreviewEvent::ImageSelectionUpdate { x, y } => {
                if self.dragging_selection
                    && let Some((w, h)) = self.img_size
                {
                    self.sel_cursor = Some((x.min(w), y.min(h)));
                }
                Task::none()
            }
            PreviewEvent::ImageSelectionEnd => {
                self.dragging_selection = false;
                if self.sel_anchor == self.sel_cursor {
                    self.clear_selection();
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
                load_and_decode_image_task(ctx, self.is_svg, true)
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

    fn has_selection(&self) -> bool {
        !self.is_svg && self.active_selection().is_some()
    }

    fn clear_selection(&mut self) {
        ImageInstance::clear_selection(self);
    }

    fn handle_key(
        &mut self,
        _ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        use crate::pan_zoom::{PanZoomEvent, ZoomMode};
        use iced::keyboard::key::Named;
        let primary = primary_modifier();
        if !self.is_svg {
            if modifiers.is_empty()
                && matches!(key, Key::Named(Named::Escape))
                && self.active_selection().is_some()
            {
                self.clear_selection();
                return (true, Task::none());
            }
            if modifiers == primary {
                match key {
                    Key::Character(c) if c.eq_ignore_ascii_case("a") => {
                        if let Some((w, h)) = self.img_size {
                            self.sel_anchor = Some((0, 0));
                            self.sel_cursor = Some((w, h));
                            self.dragging_selection = false;
                            return (true, Task::none());
                        }
                    }
                    Key::Character(c) if c.eq_ignore_ascii_case("c") => {
                        if let (Some(rgba), Some(rect)) =
                            (self.decoded_rgba.clone(), self.active_selection())
                        {
                            let task = run_preview_worker(0, move || match crop_and_encode_png(&rgba, rect) {
                                Ok(png) => PreviewEvent::CopyImagePng(png),
                                Err(_) => PreviewEvent::CursorDragEnd,
                            });
                            return (true, task);
                        }
                        return (true, Task::none());
                    }
                    _ => {}
                }
            }
        }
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

    fn view(&self, palette: AppPalette, _fonts: crate::PreviewFonts<'_>) -> Element<'_, PreviewEvent> {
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
                let full_img = iced_image(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fill);
                // Keep the already-uploaded EXIF preview underneath the full-res image (JPEGs
                // are opaque) so swapping handles never produces a 1-frame blank flicker.
                let img_el: Element<'_, PreviewEvent> = if let Some(prev) = &self.preview_handle
                    && self.decoded_rgba.is_some()
                {
                    let prev_img = iced_image(prev.clone())
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fill)
                        .height(Length::Fill);
                    stack![prev_img, full_img]
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into()
                } else {
                    full_img.into()
                };
                let overlay = ImageSelectionOverlay {
                    content: img_el,
                    img_size: self.img_size,
                    selection: self.active_selection(),
                    dragging: self.dragging_selection,
                    palette,
                };
                wrap_pan_zoom(overlay, &self.pan_zoom, palette, false, self.img_size, self.active_selection())
            }
            ImageState::Svg(handle) => {
                let widget = svg(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fill);
                wrap_pan_zoom(widget, &self.pan_zoom, palette, true, None, None)
            }
        }
    }

    fn status_text(&self) -> String {
        if self.bytes_len > 0 {
            let mut parts = vec![format_size(self.bytes_len), self.pan_zoom.label()];
            if let Some((w, h)) = self.img_size {
                parts.push(format!("{w}×{h} px"));
            }
            if let Some(sel) = self.active_selection() {
                parts.push(format!("Sel {}×{} at ({}, {})", sel.w, sel.h, sel.x, sel.y));
            }
            parts.join(" • ")
        } else {
            String::new()
        }
    }
}

fn wrap_pan_zoom<'a>(
    content: impl Into<Element<'a, PreviewEvent>>,
    pan_zoom: &PanZoomState,
    palette: AppPalette,
    pan_drag_enabled: bool,
    img_size: Option<(u32, u32)>,
    selection: Option<PixelRect>,
) -> Element<'a, PreviewEvent> {
    let mut tb = row![].spacing(10).align_y(Vertical::Center);
    if let Some((w, h)) = img_size {
        tb = tb.push(
            text(format!("{w}×{h} px"))
                .size(12)
                .color(to_color(palette.muted_fg)),
        );
    }
    if let Some(sel) = selection {
        tb = tb.push(
            text(format!("Sel {}×{} at ({}, {})", sel.w, sel.h, sel.x, sel.y))
                .size(12)
                .color(to_color(palette.view_fg)),
        );
    }
    tb = tb
        .push(Space::new().width(Length::Fill))
        .push(pan_zoom.controls(palette, PreviewEvent::PanZoom));

    let toolbar = container(tb)
        .padding(Padding::from([4, 10]))
        .width(Length::Fill);

    let area = PanZoomArea::new(content, pan_zoom, PreviewEvent::PanZoom)
        .pan_drag_enabled(pan_drag_enabled);

    column![
        toolbar,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        area,
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sought_fs::{EntryKind, FileEntry, MockFs};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    fn make_entry(name: &str, ext: &str, mime: &str) -> FileEntry {
        FileEntry {
            name: name.to_string(),
            ext: ext.to_string(),
            path: PathBuf::from(format!("/{name}.{ext}")),
            kind: EntryKind::File,
            flags: sought_fs::EntryFlags::default(),
            size_bytes: Some(64),
            size_text: "64 B".to_string(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: Some(mime.to_string()),
        }
    }

    #[test]
    fn image_module_searches_svg_only() {
        let fs = MockFs::new(true);
        fs.add_file(
            "/diagram.svg",
            b"<svg><title>Architecture Diagram</title><text>hello</text></svg>".to_vec(),
        );
        fs.add_file("/photo.png", vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
        let module = ImageModule;
        let cancel = AtomicBool::new(false);
        let query = SearchQuery::new("architecture");

        let svg = make_entry("diagram", "svg", "image/svg+xml");
        assert!(module.supports_search(svg.mime_type.as_deref(), &svg));
        match module.search_text(&fs, &svg, &query, &cancel).unwrap() {
            SearchOutcome::Matches { matches, truncated } => {
                assert!(!truncated);
                assert_eq!(matches.len(), 1);
                assert_eq!(matches[0].location, Some(1));
            }
            SearchOutcome::Unsupported => panic!("expected SVG to be searchable"),
        }

        let png = make_entry("photo", "png", "image/png");
        assert!(!module.supports_search(png.mime_type.as_deref(), &png));
        assert_eq!(
            module.search_text(&fs, &png, &query, &cancel).unwrap(),
            SearchOutcome::Unsupported
        );
    }

    #[test]
    fn pixel_rect_mapping_crop_and_escape() {
        // Wide image (200x100) inside square bounds (100x100) -> letterboxed vertically.
        let disp = displayed_image_rect(
            Rectangle::new(Point::new(0.0, 0.0), Size::new(100.0, 100.0)),
            200,
            100,
        );
        assert_eq!(disp.x, 0.0);
        assert_eq!(disp.y, 25.0);
        assert_eq!(disp.width, 100.0);
        assert_eq!(disp.height, 50.0);

        // Points in letterbox margins clamp to image edge pixels.
        assert_eq!(screen_to_pixel(Point::new(50.0, 0.0), disp, 200, 100), (100, 0));
        assert_eq!(screen_to_pixel(Point::new(50.0, 50.0), disp, 200, 100), (100, 50));
        assert_eq!(screen_to_pixel(Point::new(120.0, 99.0), disp, 200, 100), (200, 100));

        // Reverse drag normalization.
        assert_eq!(
            PixelRect::from_points((40, 30), (10, 5)),
            PixelRect {
                x: 10,
                y: 5,
                w: 30,
                h: 25
            }
        );

        // Crop & PNG encode round-trip.
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 128, 255]));
        let decoded_rgba = DecodedRgba {
            width: 16,
            height: 16,
            handle: iced_image::Handle::from_rgba(16, 16, img.into_raw()),
        };
        let png = crop_and_encode_png(
            &decoded_rgba,
            PixelRect {
                x: 2,
                y: 4,
                w: 6,
                h: 5,
            },
        )
        .expect("crop png");
        let decoded = image::load_from_memory(&png).expect("decode cropped png");
        assert_eq!((decoded.width(), decoded.height()), (6, 5));

        // Two-step Escape clears selection before closing.
        use iced::keyboard::key::Named;
        let fs: Arc<dyn sought_fs::FileSystem> = Arc::new(MockFs::new(true));
        let ctx = PreviewContext {
            fs,
            path: PathBuf::from("/photo.png"),
            mime: Some("image/png".to_string()),
            size_bytes: Some(128),
            modified: None,
            config: sought_config::PreviewConfig::default(),
            generation: 1,
            cancel: Arc::new(AtomicBool::new(false)),
            scroll_id: "img-test".to_string(),
        };
        let mut inst = ImageInstance {
            img_size: Some((16, 16)),
            sel_anchor: Some((1, 2)),
            sel_cursor: Some((8, 9)),
            ..Default::default()
        };
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(handled);
        assert!(inst.active_selection().is_none());
        let (handled, _) = inst.handle_key(&ctx, &Key::Named(Named::Escape), Modifiers::empty());
        assert!(!handled);
    }
}
