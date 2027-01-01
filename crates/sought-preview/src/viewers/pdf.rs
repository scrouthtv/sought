use crate::cursor::primary_modifier;
use crate::pan_zoom::{PanZoomState, ZoomMode};
use crate::registry::{
    PreviewContext, PreviewEvent, PreviewInstance, PreviewModule, SearchOutcome, SearchQuery,
};
use crate::stream::{load_document_task, search_in_str};
use crate::styles::{centered_message, control_button_style, divider_style, to_color};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::mouse;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{button, column, container, image as iced_image, row, scrollable, text, Id, Space};
use iced::{
    Alignment, Background, Border, ContentFit, Element, Event, Length, Padding, Point, Rectangle,
    Shadow, Size, Task,
};
use sought_fs::format_size;
use sought_theme::AppPalette;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

const LOW_RES_SCALE: f32 = 0.5;
const MAX_FULL_RES_PAGES: usize = 10;
const LOW_RES_PREFETCH_CAP: usize = 64;
const PAGE_GAP: f32 = 12.0;
const PAGE_PADDING: f32 = 16.0;
const DEFAULT_PDF_SEARCH_MAX_BYTES: u64 = 50 * 1024 * 1024;

/// Built-in pure-Rust PDF viewer powered by `hayro 0.10` with a persistent `RenderCache`.
///
/// Loads PDF bytes off the UI thread in cancellable chunks (since PDFs store their `xref` table
/// at EOF), parses once, and uses a two-tier rendering pipeline:
/// 1. Low-resolution (`0.5×`) thumbnails pre-rendered asynchronously for instant page flipping.
/// 2. Full-resolution LRU cache (up to 10 pages) with adjacent-page (`±1`) prefetching.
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

    fn supports_search(&self, _mime: Option<&str>, _entry: &sought_fs::FileEntry) -> bool {
        true
    }

    fn search_text(
        &self,
        fs: &dyn sought_fs::FileSystem,
        entry: &sought_fs::FileEntry,
        query: &SearchQuery,
        cancel: &AtomicBool,
    ) -> Result<SearchOutcome, String> {
        if query.text.is_empty() || query.max_matches == 0 {
            return Ok(SearchOutcome::Matches {
                matches: Vec::new(),
                truncated: false,
            });
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".to_string());
        }

        let max_bytes = query.max_bytes.unwrap_or(DEFAULT_PDF_SEARCH_MAX_BYTES);
        if let Ok(size) = fs.file_size(&entry.path)
            && size > max_bytes
        {
            return Ok(SearchOutcome::Matches {
                matches: Vec::new(),
                truncated: true,
            });
        }

        let mut reader = fs.open_read(&entry.path)?;
        let mut bytes = Vec::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("Cancelled".to_string());
            }
            let n = std::io::Read::read(&mut reader, &mut buf)
                .map_err(|err| format!("Read error: {err}"))?;
            if n == 0 {
                break;
            }
            if bytes.len() as u64 + n as u64 > max_bytes {
                return Ok(SearchOutcome::Matches {
                    matches: Vec::new(),
                    truncated: true,
                });
            }
            bytes.extend_from_slice(&buf[..n]);
        }

        search_pdf_bytes(&bytes, query, cancel)
    }
}

struct TextExtractDevice {
    text: String,
}

impl TextExtractDevice {
    fn new() -> Self {
        Self {
            text: String::new(),
        }
    }
}

impl<'a> hayro::hayro_interpret::Device<'a> for TextExtractDevice {
    fn draw_path(
        &mut self,
        _: &hayro::vello_cpu::kurbo::BezPath,
        _: hayro::hayro_interpret::DrawProps<'a>,
        _: &hayro::hayro_interpret::DrawMode,
    ) {
    }

    fn push_clip_path(&mut self, _: &hayro::hayro_interpret::ClipPath) {}

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<hayro::hayro_interpret::SoftMask<'a>>,
        _: hayro::hayro_interpret::BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(
        &mut self,
        glyph_run: &hayro::hayro_interpret::font::GlyphRun<'_, 'a>,
        _: hayro::hayro_interpret::DrawProps<'a>,
        _: &hayro::hayro_interpret::DrawMode,
    ) {
        let mut last_y: Option<f64> = None;
        for glyph in glyph_run.glyphs() {
            let y = glyph.transform().as_coeffs()[5];
            if let Some(ly) = last_y
                && (y - ly).abs() > 2.0
                && !self.text.ends_with('\n')
            {
                self.text.push('\n');
            }
            last_y = Some(y);

            if let Some(unicode) = glyph.as_unicode() {
                match unicode {
                    hayro::hayro_interpret::hayro_cmap::BfString::Char(c) => self.text.push(c),
                    hayro::hayro_interpret::hayro_cmap::BfString::String(s) => {
                        self.text.push_str(&s);
                    }
                }
            }
        }
        if !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    fn draw_image(
        &mut self,
        _: hayro::hayro_interpret::Image<'a, '_>,
        _: hayro::hayro_interpret::ImageDrawProps<'a>,
    ) {
    }

    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn search_pdf_bytes(
    bytes: &[u8],
    query: &SearchQuery,
    cancel: &AtomicBool,
) -> Result<SearchOutcome, String> {
    let pdf = hayro::hayro_syntax::Pdf::new(Arc::new(bytes.to_vec()))
        .map_err(|_| "Cannot parse PDF document.".to_string())?;
    let pages = pdf.pages();
    let cache = hayro::hayro_interpret::InterpreterCache::new();
    let settings = hayro::hayro_interpret::InterpreterSettings::default();
    let xref = pdf.xref();

    let mut matches = Vec::new();
    let mut truncated = false;

    for (idx, page) in pages.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err("Cancelled".to_string());
        }
        let bbox = page.render_dimensions();
        let rect = hayro::vello_cpu::kurbo::Rect::new(0.0, 0.0, bbox.0 as f64, bbox.1 as f64);
        let mut ctx = hayro::hayro_interpret::Context::new(
            hayro::vello_cpu::kurbo::Affine::IDENTITY,
            rect,
            &cache,
            xref,
            settings.clone(),
        );
        let mut device = TextExtractDevice::new();
        hayro::hayro_interpret::interpret_page(page, &mut ctx, &mut device);
        if search_in_str(&device.text, query, Some(idx + 1), &mut matches) {
            truncated = true;
            break;
        }
    }

    Ok(SearchOutcome::Matches { matches, truncated })
}

/// Raw unpremultiplied RGBA bitmap returned by a [`PdfBackend`].
struct RenderedBitmap {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// Abstraction over PDF rendering engines so alternative backends (e.g. an optional
/// `pdfium-render` backend) can be plugged in without changing UI or caching logic.
#[cfg_attr(not(test), allow(dead_code))]
trait PdfBackend: Send + Sync {
    fn page_count(&self) -> usize;
    fn render_page(&self, page_index: usize, scale: f32) -> Result<RenderedBitmap, String>;
}

/// Render helper used by `HayroBackend` and the persistent per-PDF render thread.
fn render_hayro_page<'a>(
    pages: &'a [hayro::hayro_syntax::page::Page<'a>],
    cache: &hayro::RenderCache<'a>,
    page_index: usize,
    scale: f32,
) -> Result<RenderedBitmap, String> {
    let Some(page) = pages.get(page_index) else {
        return Err(format!("PDF page {} out of range", page_index + 1));
    };
    let interpreter_settings = hayro::hayro_interpret::InterpreterSettings::default();
    let render_settings = hayro::RenderSettings::default();
    let pixmap_settings = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };
    let pixmap = hayro::render(
        page,
        cache,
        &interpreter_settings,
        &render_settings,
        &pixmap_settings,
    );
    let width = pixmap.width() as u32;
    let height = pixmap.height() as u32;
    let rgba = pixmap.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::Alpha);
    Ok(RenderedBitmap {
        width,
        height,
        rgba,
    })
}

/// Stateless `PdfBackend` wrapper around `hayro 0.10`.
/// For interactive viewing, [`PdfRenderSession`] keeps a single `RenderCache` alive on a
/// dedicated thread across all renders of a document for warm glyph/font/outline reuse.
#[cfg_attr(not(test), allow(dead_code))]
struct HayroBackend {
    pdf: hayro::hayro_syntax::Pdf,
    page_count: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
impl HayroBackend {
    fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        let pdf = hayro::hayro_syntax::Pdf::new(Arc::new(bytes))
            .map_err(|err| format!("Failed to parse PDF: {err:?}"))?;
        let page_count = pdf.pages().len();
        Ok(Self { pdf, page_count })
    }
}

impl PdfBackend for HayroBackend {
    fn page_count(&self) -> usize {
        self.page_count
    }

    fn render_page(&self, page_index: usize, scale: f32) -> Result<RenderedBitmap, String> {
        let pages = self.pdf.pages();
        let cache = hayro::RenderCache::new();
        render_hayro_page(pages, &cache, page_index, scale)
    }
}

enum RenderCommand {
    RequestFull { page_index: usize, scale: f32, seq: u64 },
    PrefetchFull { page_index: usize, scale: f32 },
    EnsureLowResAround { center: usize },
}

struct RenderedPage {
    page_index: usize,
    scale_key: u32,
    is_low_res: bool,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// Handle to the per-PDF background render thread that owns a warm `hayro::RenderCache`.
struct PdfRenderSession {
    page_count: usize,
    page_sizes: Vec<(f32, f32)>,
    tx: mpsc::Sender<RenderCommand>,
    active_seq: Arc<AtomicU64>,
}

impl PdfRenderSession {
    fn request_full(&self, page_index: usize, scale: f32) -> u64 {
        let seq = self.active_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(RenderCommand::RequestFull {
            page_index,
            scale,
            seq,
        });
        seq
    }

    fn prefetch_full(&self, page_index: usize, scale: f32) {
        if page_index < self.page_count {
            let _ = self.tx.send(RenderCommand::PrefetchFull { page_index, scale });
        }
    }

    fn ensure_low_res_around(&self, center: usize) {
        let _ = self.tx.send(RenderCommand::EnsureLowResAround { center });
    }
}

/// Normalized `[0.0..1.0]` glyph bounding box in top-left Y-down screen coordinates.
#[derive(Debug, Clone)]
struct PdfGlyphBox {
    text: String,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    space_before: bool,
    line_break_before: bool,
}

#[derive(Debug, Clone, Default)]
struct PageTextLayout {
    glyphs: Vec<PdfGlyphBox>,
}

impl PageTextLayout {
    /// Return the glyph index closest to normalized point `(nx, ny)` within `[0..1]`.
    fn hit_test(&self, nx: f32, ny: f32) -> Option<usize> {
        if self.glyphs.is_empty() {
            return None;
        }
        // Prefer direct containment first.
        for (idx, g) in self.glyphs.iter().enumerate() {
            if nx >= g.x0 && nx <= g.x1 && ny >= g.y0 && ny <= g.y1 {
                return Some(idx);
            }
        }
        // Otherwise pick the nearest glyph within a reasonable distance.
        let mut best: Option<(usize, f32)> = None;
        for (idx, g) in self.glyphs.iter().enumerate() {
            let cx = (g.x0 + g.x1) * 0.5;
            let cy = (g.y0 + g.y1) * 0.5;
            let dx = nx - cx;
            let dy = (ny - cy) * 1.6;
            let d2 = dx * dx + dy * dy;
            if best.is_none_or(|(_, bd2)| d2 < bd2) {
                best = Some((idx, d2));
            }
        }
        best.filter(|(_, d2)| *d2 < 0.08 * 0.08).map(|(i, _)| i)
    }

    fn is_over_text(&self, nx: f32, ny: f32) -> bool {
        self.glyphs
            .iter()
            .any(|g| nx >= g.x0 && nx <= g.x1 && ny >= g.y0 && ny <= g.y1)
    }
}

struct TextLayoutDevice {
    page_w: f64,
    page_h: f64,
    glyphs: Vec<PdfGlyphBox>,
    last_y: Option<f64>,
    last_x1: Option<f64>,
}

impl TextLayoutDevice {
    fn new(page_w: f64, page_h: f64) -> Self {
        Self {
            page_w: page_w.max(1.0),
            page_h: page_h.max(1.0),
            glyphs: Vec::new(),
            last_y: None,
            last_x1: None,
        }
    }
}

impl<'a> hayro::hayro_interpret::Device<'a> for TextLayoutDevice {
    fn draw_path(
        &mut self,
        _: &hayro::vello_cpu::kurbo::BezPath,
        _: hayro::hayro_interpret::DrawProps<'a>,
        _: &hayro::hayro_interpret::DrawMode,
    ) {
    }

    fn push_clip_path(&mut self, _: &hayro::hayro_interpret::ClipPath) {}

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<hayro::hayro_interpret::SoftMask<'a>>,
        _: hayro::hayro_interpret::BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(
        &mut self,
        glyph_run: &hayro::hayro_interpret::font::GlyphRun<'_, 'a>,
        props: hayro::hayro_interpret::DrawProps<'a>,
        _: &hayro::hayro_interpret::DrawMode,
    ) {
        for glyph in glyph_run.glyphs() {
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let text = match unicode {
                hayro::hayro_interpret::hayro_cmap::BfString::Char(c) => c.to_string(),
                hayro::hayro_interpret::hayro_cmap::BfString::String(s) => s,
            };
            if text.is_empty() {
                continue;
            }
            // `glyph.transform()` already includes `1.0 / UNITS_PER_EM` (1/1000) and places the
            // glyph in text space; `props.transform` carries the CTM + `page.initial_transform(true)`
            // (Y-inversion, crop-box, and page rotation). Composing both maps font-em units
            // directly to top-left Y-down page coordinates.
            let m = props.transform * glyph.transform();
            let advance_units = match &**glyph {
                hayro::hayro_interpret::font::Glyph::Outline(g) => {
                    g.advance_width().unwrap_or(500.0) as f64
                }
                hayro::hayro_interpret::font::Glyph::Type3(g) => {
                    g.advance_width().unwrap_or(500.0) as f64
                }
            }
            .max(250.0);

            use hayro::vello_cpu::kurbo::Point as KPoint;
            let origin = m * KPoint::new(0.0, 0.0);
            let corners = [
                m * KPoint::new(0.0, -200.0),
                m * KPoint::new(advance_units, -200.0),
                m * KPoint::new(0.0, 850.0),
                m * KPoint::new(advance_units, 850.0),
            ];
            let gx0 = corners.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let gx1 = corners.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
            let gy0 = corners.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
            let gy1 = corners.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
            let gh = (gy1 - gy0).max(2.0);
            let baseline_y = origin.y;

            let line_break_before = self
                .last_y
                .is_some_and(|ly| (baseline_y - ly).abs() > gh * 0.5);
            let space_before = !line_break_before
                && self
                    .last_x1
                    .is_some_and(|lx1| gx0 - lx1 > gh * 0.18);

            self.last_y = Some(baseline_y);
            self.last_x1 = Some(gx1);

            self.glyphs.push(PdfGlyphBox {
                text,
                x0: (gx0 / self.page_w).clamp(0.0, 1.0) as f32,
                y0: (gy0 / self.page_h).clamp(0.0, 1.0) as f32,
                x1: (gx1 / self.page_w).clamp(0.0, 1.0) as f32,
                y1: (gy1 / self.page_h).clamp(0.0, 1.0) as f32,
                space_before,
                line_break_before,
            });
        }
    }

    fn draw_image(
        &mut self,
        _: hayro::hayro_interpret::Image<'a, '_>,
        _: hayro::hayro_interpret::ImageDrawProps<'a>,
    ) {
    }

    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn extract_page_text_layout<'a>(
    page: &'a hayro::hayro_syntax::page::Page<'a>,
    cache: &hayro::hayro_interpret::InterpreterCache<'a>,
    settings: &hayro::hayro_interpret::InterpreterSettings,
) -> PageTextLayout {
    let bbox = page.render_dimensions();
    let w = bbox.0 as f64;
    let h = bbox.1 as f64;
    let target = hayro::vello_cpu::kurbo::Rect::new(0.0, 0.0, w, h);
    let transform = {
        let t = page.initial_transform(true);
        hayro::vello_cpu::kurbo::Affine::new(t.as_coeffs())
    };
    let mut ctx = hayro::hayro_interpret::Context::new(
        transform,
        target,
        cache,
        page.xref(),
        settings.clone(),
    );
    let mut device = TextLayoutDevice::new(w, h);
    hayro::hayro_interpret::interpret_page(page, &mut ctx, &mut device);
    PageTextLayout {
        glyphs: device.glyphs,
    }
}

fn extract_selected_pdf_text(
    cache: &HashMap<usize, Arc<PageTextLayout>>,
    start: (usize, usize),
    end: (usize, usize),
) -> Option<String> {
    let mut out = String::new();
    for page_idx in start.0..=end.0 {
        let Some(layout) = cache.get(&page_idx) else {
            continue;
        };
        if layout.glyphs.is_empty() {
            continue;
        }
        if page_idx > start.0 && !out.is_empty() {
            out.push('\n');
        }
        let g_start = if page_idx == start.0 {
            start.1.min(layout.glyphs.len().saturating_sub(1))
        } else {
            0
        };
        let g_end = if page_idx == end.0 {
            end.1.min(layout.glyphs.len().saturating_sub(1))
        } else {
            layout.glyphs.len() - 1
        };
        if g_start > g_end {
            continue;
        }
        for (i, g) in layout.glyphs[g_start..=g_end].iter().enumerate() {
            if i > 0 {
                if g.line_break_before {
                    out.push('\n');
                } else if g.space_before && !out.ends_with(' ') && !out.ends_with('\n') {
                    out.push(' ');
                }
            }
            out.push_str(&g.text);
        }
    }
    (!out.is_empty()).then_some(out)
}

struct PdfPageOverlay<'a> {
    content: Element<'a, PreviewEvent>,
    page_idx: usize,
    width: f32,
    height: f32,
    text_layout: Option<Arc<PageTextLayout>>,
    sel_range: Option<(usize, usize)>,
    caret_glyph: Option<usize>,
    dragging: bool,
    modifiers: Modifiers,
    palette: AppPalette,
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for PdfPageOverlay<'_> {
    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.width), Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        let fixed = Size::new(self.width, self.height);
        let child_limits = layout::Limits::new(fixed, fixed);
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &child_limits);
        layout::Node::with_children(fixed, vec![child])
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
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }

        let bounds = layout.bounds();
        let hit_glyph = |pos: Point| -> Option<usize> {
            let tl = self.text_layout.as_ref()?;
            let nx = ((pos.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            let ny = ((pos.y - bounds.y) / bounds.height.max(1.0)).clamp(0.0, 1.0);
            tl.hit_test(nx, ny)
        };

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds)
                    && let Some(glyph_idx) = hit_glyph(pos)
                {
                    shell.publish(PreviewEvent::PdfCursorPress {
                        page: self.page_idx,
                        glyph_idx,
                        extend: self.modifiers.shift(),
                    });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if self.dragging
                    && bounds.contains(*position)
                    && let Some(glyph_idx) = hit_glyph(*position)
                {
                    shell.publish(PreviewEvent::PdfCursorDrag {
                        page: self.page_idx,
                        glyph_idx,
                    });
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.dragging => {
                shell.publish(PreviewEvent::CursorDragEnd);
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
        let bounds = layout.bounds();
        if let Some(pos) = cursor.position_over(bounds)
            && let Some(tl) = &self.text_layout
        {
            let nx = ((pos.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            let ny = ((pos.y - bounds.y) / bounds.height.max(1.0)).clamp(0.0, 1.0);
            if tl.is_over_text(nx, ny) {
                return mouse::Interaction::Text;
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
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }
        let Some(tl) = &self.text_layout else {
            return;
        };
        use iced::advanced::Renderer as _;

        // Draw selection/caret in a higher layer so `iced_wgpu` composites them ON TOP OF
        // the PDF page raster image (within a single layer, quads render underneath images).
        renderer.with_layer(bounds, |renderer| {
            if let Some((start, end)) = self.sel_range {
                let sel_bg =
                    Background::Color(to_color(self.palette.selection_bg).scale_alpha(0.38));
                let s = start.min(tl.glyphs.len());
                let e = end.min(tl.glyphs.len().saturating_sub(1));
                if s <= e && !tl.glyphs.is_empty() {
                    for g in &tl.glyphs[s..=e] {
                        let gx = bounds.x + g.x0 * bounds.width;
                        let gy = bounds.y + g.y0 * bounds.height;
                        let gw = ((g.x1 - g.x0) * bounds.width).max(1.0);
                        let gh = ((g.y1 - g.y0) * bounds.height).max(2.0);
                        renderer.fill_quad(
                            Quad {
                                bounds: Rectangle::new(Point::new(gx, gy), Size::new(gw, gh)),
                                border: Border::default(),
                                shadow: Shadow::default(),
                                snap: true,
                            },
                            sel_bg,
                        );
                    }
                }
            } else if let Some(idx) = self.caret_glyph
                && let Some(g) = tl.glyphs.get(idx)
            {
                let gx = bounds.x + g.x0 * bounds.width;
                let gy = bounds.y + g.y0 * bounds.height;
                let gh = ((g.y1 - g.y0) * bounds.height).max(6.0);
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(Point::new(gx, gy), Size::new(2.0, gh)),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Background::Color(to_color(self.palette.accent)),
                );
            }
        });
    }
}

impl<'a> From<PdfPageOverlay<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: PdfPageOverlay<'a>) -> Self {
        Element::new(widget)
    }
}

/// Lightweight passive wrapper that records viewport-local pointer coordinates into a shared
/// `Cell` without emitting Iced messages on every hover pixel.
struct PassiveCursorTracker<'a> {
    content: Element<'a, PreviewEvent>,
    last_cursor: Rc<Cell<Option<(f32, f32)>>>,
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for PassiveCursorTracker<'_> {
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
        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
            let bounds = layout.bounds();
            if bounds.contains(*position) {
                self.last_cursor.set(Some((
                    (position.x - bounds.x).clamp(0.0, bounds.width),
                    (position.y - bounds.y).clamp(0.0, bounds.height),
                )));
            }
        }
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
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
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
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
}

impl<'a> From<PassiveCursorTracker<'a>> for Element<'a, PreviewEvent> {
    fn from(widget: PassiveCursorTracker<'a>) -> Self {
        Element::new(widget)
    }
}

enum PdfPayload {
    SessionStarted {
        page_count: usize,
        page_sizes: Vec<(f32, f32)>,
        tx: mpsc::Sender<RenderCommand>,
        active_seq: Arc<AtomicU64>,
    },
    PageRendered(Mutex<Option<RenderedPage>>),
    PageTextExtracted {
        page_index: usize,
        layout: Arc<PageTextLayout>,
    },
}

struct CachedFullPage {
    scale_key: u32,
    handle: iced_image::Handle,
    last_used: u64,
}

#[derive(Default)]
#[allow(clippy::large_enum_variant)]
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
        session: Arc<PdfRenderSession>,
        page_index: usize,
        scroll_id: String,
        scroll_x: f32,
        scroll_y: f32,
        viewport_width: f32,
        viewport_height: f32,
        last_cursor: Rc<Cell<Option<(f32, f32)>>>,
        upgrading_full: bool,
        target_scale_key: u32,
        lru_clock: u64,
        full_res_cache: HashMap<usize, CachedFullPage>,
        low_res_cache: HashMap<usize, iced_image::Handle>,
        page_text_cache: HashMap<usize, Arc<PageTextLayout>>,
        selection_anchor: Option<(usize, usize)>,
        selection_cursor: Option<(usize, usize)>,
        dragging_selection: bool,
    },
    Error(String),
}

fn zoom_debounce(
    generation: u64,
    seq: u64,
    cancel: Arc<AtomicBool>,
) -> Task<PreviewEvent> {
    crate::stream::run_on_worker(
        move || {
            if !cancel.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            PreviewEvent::PdfZoomSettled { generation, seq }
        },
        move |_| PreviewEvent::PdfZoomSettled { generation, seq },
    )
}

#[derive(Default)]
struct PdfInstance {
    state: PdfState,
    bytes_len: u64,
    pan_zoom: PanZoomState,
    zoom_debounce_seq: u64,
    zoom_timer_active: bool,
}

fn scale_key(scale: f32) -> u32 {
    (scale * 100.0).round() as u32
}

/// Insert a full-res page into the LRU cache, evicting the least-recently-used entry if over cap.
fn insert_full_res_lru(
    cache: &mut HashMap<usize, CachedFullPage>,
    page_index: usize,
    scale_key: u32,
    handle: iced_image::Handle,
    lru_clock: &mut u64,
    max_pages: usize,
) {
    *lru_clock += 1;
    cache.insert(
        page_index,
        CachedFullPage {
            scale_key,
            handle,
            last_used: *lru_clock,
        },
    );
    while cache.len() > max_pages {
        let Some((&evict_key, _)) = cache.iter().min_by_key(|(_, v)| v.last_used) else {
            break;
        };
        cache.remove(&evict_key);
    }
}

/// Select the best available bitmap handle for immediate display without blanking the viewport.
fn pick_display_handle<'a>(
    full_res_cache: &'a HashMap<usize, CachedFullPage>,
    low_res_cache: &'a HashMap<usize, iced_image::Handle>,
    page_index: usize,
    _target_scale_key: u32,
) -> Option<&'a iced_image::Handle> {
    if let Some(full) = full_res_cache.get(&page_index) {
        return Some(&full.handle);
    }
    low_res_cache.get(&page_index)
}

fn page_display_size(raw: (f32, f32), viewport_width: f32, zoom_mode: ZoomMode) -> (f32, f32) {
    let raw_w = raw.0.max(1.0);
    let raw_h = raw.1.max(1.0);
    let aspect = raw_h / raw_w;
    let width = match zoom_mode {
        ZoomMode::Fit => (viewport_width - PAGE_PADDING * 2.0).max(120.0),
        ZoomMode::Manual(z) => (raw_w * z.max(0.1)).max(40.0),
    };
    (width, (width * aspect).max(40.0))
}

/// Compute `(top_y, width, height)` for each page in the vertical scroll stack and total content height.
fn compute_page_layout(
    page_sizes: &[(f32, f32)],
    viewport_width: f32,
    zoom_mode: ZoomMode,
) -> (Vec<(f32, f32, f32)>, f32) {
    let mut layout = Vec::with_capacity(page_sizes.len());
    let mut y = PAGE_PADDING;
    for (idx, &raw) in page_sizes.iter().enumerate() {
        let (w, h) = page_display_size(raw, viewport_width, zoom_mode);
        layout.push((y, w, h));
        y += h;
        if idx + 1 < page_sizes.len() {
            y += PAGE_GAP;
        }
    }
    y += PAGE_PADDING;
    (layout, y)
}

/// Return `(first, last_exclusive)` page indices visible in `[scroll_y, scroll_y + viewport_height]`
/// with 1 page of overscan above and below.
fn visible_page_range(
    layout: &[(f32, f32, f32)],
    scroll_y: f32,
    viewport_height: f32,
) -> (usize, usize) {
    if layout.is_empty() {
        return (0, 0);
    }
    let vp_bottom = scroll_y + viewport_height.max(1.0);
    let mut first = 0;
    for (i, &(top, _, h)) in layout.iter().enumerate() {
        if top + h >= scroll_y {
            first = i;
            break;
        }
        first = i;
    }
    let mut last = first;
    for (i, &(top, _, _)) in layout.iter().enumerate().skip(first) {
        if top > vp_bottom {
            break;
        }
        last = i + 1;
    }
    (first.saturating_sub(1), (last + 1).min(layout.len()))
}

/// Return the page index covering the vertical midpoint of the viewport.
fn active_page_at(
    layout: &[(f32, f32, f32)],
    scroll_y: f32,
    viewport_height: f32,
) -> usize {
    if layout.is_empty() {
        return 0;
    }
    let mid = scroll_y + viewport_height.max(1.0) * 0.5;
    for (i, &(top, _, h)) in layout.iter().enumerate() {
        if mid <= top + h + PAGE_GAP * 0.5 {
            return i;
        }
    }
    layout.len() - 1
}

/// Compute total scrollable content width so the page stack stays horizontally centered
/// when narrower than the viewport.
fn content_width_for(layout: &[(f32, f32, f32)], viewport_width: f32) -> f32 {
    let max_page_w = layout.iter().map(|&(_, w, _)| w).fold(0.0f32, f32::max);
    (max_page_w + PAGE_PADDING * 2.0).max(viewport_width)
}

/// Compute the new `(scroll_x, scroll_y)` when zooming so the document point under `anchor`
/// (in viewport-local coordinates) stays pinned under the cursor.
#[allow(clippy::too_many_arguments)]
fn compute_zoom_scroll(
    page_sizes: &[(f32, f32)],
    old_zoom: ZoomMode,
    new_zoom: ZoomMode,
    scroll_x: f32,
    scroll_y: f32,
    viewport_width: f32,
    viewport_height: f32,
    anchor: (f32, f32),
) -> (f32, f32) {
    let (old_layout, old_h) = compute_page_layout(page_sizes, viewport_width, old_zoom);
    let (new_layout, new_h) = compute_page_layout(page_sizes, viewport_width, new_zoom);
    let old_cw = content_width_for(&old_layout, viewport_width);
    let new_cw = content_width_for(&new_layout, viewport_width);
    let old_max_w = old_layout.iter().map(|&(_, w, _)| w).fold(1.0f32, f32::max);
    let new_max_w = new_layout.iter().map(|&(_, w, _)| w).fold(1.0f32, f32::max);

    let (ax, ay) = anchor;
    let doc_ratio_y = ((scroll_y + ay) / old_h.max(1.0)).clamp(0.0, 1.0);
    let new_y = (doc_ratio_y * new_h - ay).clamp(0.0, (new_h - viewport_height).max(0.0));

    let dx_from_center = (scroll_x + ax) - old_cw * 0.5;
    let scaled_dx = dx_from_center * (new_max_w / old_max_w);
    let new_x = (new_cw * 0.5 + scaled_dx - ax).clamp(0.0, (new_cw - viewport_width).max(0.0));
    (new_x, new_y)
}

fn start_pdf_render_stream(
    bytes: Vec<u8>,
    generation: u64,
    initial_scale: f32,
    cancel: Arc<AtomicBool>,
) -> Task<PreviewEvent> {
    let (out_tx, out_rx) = iced::futures::channel::mpsc::unbounded();
    let (cmd_tx, cmd_rx) = mpsc::channel::<RenderCommand>();
    let active_seq = Arc::new(AtomicU64::new(0));
    let active_seq_worker = Arc::clone(&active_seq);

    std::thread::Builder::new()
        .name("sought-pdf-render".to_string())
        .spawn(move || {
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let pdf = match hayro::hayro_syntax::Pdf::new(Arc::new(bytes)) {
                Ok(pdf) => pdf,
                Err(err) => {
                    let _ = out_tx.unbounded_send(PreviewEvent::LoadError {
                        generation,
                        message: format!("Failed to parse PDF: {err:?}"),
                    });
                    return;
                }
            };
            let pages = pdf.pages();
            let page_count = pages.len();
            if page_count == 0 {
                let _ = out_tx.unbounded_send(PreviewEvent::LoadError {
                    generation,
                    message: "PDF has no pages.".to_string(),
                });
                return;
            }

            let page_sizes: Vec<(f32, f32)> =
                pages.iter().map(|p| p.render_dimensions()).collect();
            let cache = hayro::RenderCache::new();
            let text_cache = hayro::hayro_interpret::InterpreterCache::new();
            let text_settings = hayro::hayro_interpret::InterpreterSettings::default();
            let mut text_extracted = vec![false; page_count];
            let _ = out_tx.unbounded_send(PreviewEvent::Opaque {
                generation,
                payload: Arc::new(PdfPayload::SessionStarted {
                    page_count,
                    page_sizes,
                    tx: cmd_tx,
                    active_seq: active_seq_worker,
                }),
            });

            // Extract text layout for the initial pages right away so mouse selection works immediately.
            for (idx, page) in pages.iter().enumerate().take(4) {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let layout = Arc::new(extract_page_text_layout(
                    page,
                    &text_cache,
                    &text_settings,
                ));
                text_extracted[idx] = true;
                let _ = out_tx.unbounded_send(PreviewEvent::Opaque {
                    generation,
                    payload: Arc::new(PdfPayload::PageTextExtracted {
                        page_index: idx,
                        layout,
                    }),
                });
            }

            let mut full_pending: Option<(usize, f32, u64)> = Some((0, initial_scale, 0));
            let mut prefetch_queue: VecDeque<(usize, f32)> = VecDeque::new();
            let mut low_res_queue: VecDeque<usize> = VecDeque::new();
            let mut low_res_scheduled = vec![false; page_count];

            let enqueue_low_res_window =
                |center: usize, queue: &mut VecDeque<usize>, scheduled: &mut [bool]| {
                    let cap = LOW_RES_PREFETCH_CAP.min(page_count);
                    let half = cap / 2;
                    let start = center.saturating_sub(half);
                    let end = (start + cap).min(page_count);
                    let start = end.saturating_sub(cap);
                    // Schedule outward from center so nearby pages arrive first.
                    for dist in 0..=cap {
                        for candidate in [center.checked_add(dist), center.checked_sub(dist)]
                            .into_iter()
                            .flatten()
                        {
                            if candidate >= start && candidate < end && !scheduled[candidate] {
                                scheduled[candidate] = true;
                                queue.push_back(candidate);
                            }
                        }
                    }
                };

            enqueue_low_res_window(0, &mut low_res_queue, &mut low_res_scheduled);

            loop {
                if cancel.load(Ordering::Acquire) {
                    break;
                }

                // Drain any pending commands without blocking while we have work queued.
                let has_work = full_pending.is_some()
                    || !prefetch_queue.is_empty()
                    || !low_res_queue.is_empty();
                if has_work {
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        match cmd {
                            RenderCommand::RequestFull {
                                page_index,
                                scale,
                                seq,
                            } => {
                                full_pending = Some((page_index, scale, seq));
                            }
                            RenderCommand::PrefetchFull { page_index, scale } => {
                                if !prefetch_queue.iter().any(|(p, _)| *p == page_index) {
                                    prefetch_queue.push_back((page_index, scale));
                                    while prefetch_queue.len() > 2 {
                                        prefetch_queue.pop_front();
                                    }
                                }
                            }
                            RenderCommand::EnsureLowResAround { center } => {
                                enqueue_low_res_window(
                                    center,
                                    &mut low_res_queue,
                                    &mut low_res_scheduled,
                                );
                            }
                        }
                    }
                } else {
                    match cmd_rx.recv() {
                        Ok(RenderCommand::RequestFull {
                            page_index,
                            scale,
                            seq,
                        }) => {
                            full_pending = Some((page_index, scale, seq));
                        }
                        Ok(RenderCommand::PrefetchFull { page_index, scale }) => {
                            if !prefetch_queue.iter().any(|(p, _)| *p == page_index) {
                                prefetch_queue.push_back((page_index, scale));
                            }
                        }
                        Ok(RenderCommand::EnsureLowResAround { center }) => {
                            enqueue_low_res_window(
                                center,
                                &mut low_res_queue,
                                &mut low_res_scheduled,
                            );
                        }
                        Err(_) => break,
                    }
                    continue;
                }

                if cancel.load(Ordering::Acquire) {
                    break;
                }

                // Priority 1: Active page full-res render (and immediate text extraction for selection).
                if let Some((page_index, scale, seq)) = full_pending.take() {
                    if seq != 0 && seq < active_seq.load(Ordering::Acquire) {
                        continue;
                    }
                    if !text_extracted[page_index]
                        && let Some(page) = pages.get(page_index)
                    {
                        let layout = Arc::new(extract_page_text_layout(
                            page,
                            &text_cache,
                            &text_settings,
                        ));
                        text_extracted[page_index] = true;
                        if out_tx
                            .unbounded_send(PreviewEvent::Opaque {
                                generation,
                                payload: Arc::new(PdfPayload::PageTextExtracted {
                                    page_index,
                                    layout,
                                }),
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    if let Ok(bitmap) = render_hayro_page(pages, &cache, page_index, scale)
                        && out_tx
                            .unbounded_send(PreviewEvent::Opaque {
                                generation,
                                payload: Arc::new(PdfPayload::PageRendered(Mutex::new(Some(
                                    RenderedPage {
                                        page_index,
                                        scale_key: scale_key(scale),
                                        is_low_res: false,
                                        width: bitmap.width,
                                        height: bitmap.height,
                                        rgba: bitmap.rgba,
                                    },
                                )))),
                            })
                            .is_err()
                    {
                        break;
                    }
                    continue;
                }

                // Priority 2: Adjacent (±1) full-res prefetch.
                if let Some((page_index, scale)) = prefetch_queue.pop_front() {
                    if let Ok(bitmap) = render_hayro_page(pages, &cache, page_index, scale)
                        && out_tx
                            .unbounded_send(PreviewEvent::Opaque {
                                generation,
                                payload: Arc::new(PdfPayload::PageRendered(Mutex::new(Some(
                                    RenderedPage {
                                        page_index,
                                        scale_key: scale_key(scale),
                                        is_low_res: false,
                                        width: bitmap.width,
                                        height: bitmap.height,
                                        rgba: bitmap.rgba,
                                    },
                                )))),
                            })
                            .is_err()
                    {
                        break;
                    }
                    continue;
                }

                // Priority 3: Low-res background thumbnail pre-render.
                if let Some(page_index) = low_res_queue.pop_front() {
                    if !text_extracted[page_index]
                        && let Some(page) = pages.get(page_index)
                    {
                        let layout = Arc::new(extract_page_text_layout(
                            page,
                            &text_cache,
                            &text_settings,
                        ));
                        text_extracted[page_index] = true;
                        if out_tx
                            .unbounded_send(PreviewEvent::Opaque {
                                generation,
                                payload: Arc::new(PdfPayload::PageTextExtracted {
                                    page_index,
                                    layout,
                                }),
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    if let Ok(bitmap) =
                        render_hayro_page(pages, &cache, page_index, LOW_RES_SCALE)
                        && out_tx
                            .unbounded_send(PreviewEvent::Opaque {
                                generation,
                                payload: Arc::new(PdfPayload::PageRendered(Mutex::new(Some(
                                    RenderedPage {
                                        page_index,
                                        scale_key: scale_key(LOW_RES_SCALE),
                                        is_low_res: true,
                                        width: bitmap.width,
                                        height: bitmap.height,
                                        rgba: bitmap.rgba,
                                    },
                                )))),
                            })
                            .is_err()
                    {
                        break;
                    }
                }
            }
        })
        .ok();

    Task::stream(out_rx)
}

impl PdfInstance {
    fn current_render_scale(&self) -> f32 {
        (self.pan_zoom.zoom_factor() * 1.5).clamp(0.75, 4.0)
    }

    fn request_active_and_prefetch(&mut self, next_page: usize) {
        let target_scale = self.current_render_scale();
        let target_key = scale_key(target_scale);
        if let PdfState::Ready {
            session,
            page_index,
            upgrading_full,
            target_scale_key,
            lru_clock,
            full_res_cache,
            ..
        } = &mut self.state
            && next_page < session.page_count
        {
            *page_index = next_page;
            *target_scale_key = target_key;
            session.ensure_low_res_around(next_page);

            let has_matching_full = full_res_cache
                .get_mut(&next_page)
                .is_some_and(|entry| {
                    *lru_clock += 1;
                    entry.last_used = *lru_clock;
                    entry.scale_key.abs_diff(target_key) < 40
                });

            if has_matching_full {
                *upgrading_full = false;
            } else {
                *upgrading_full = true;
                session.request_full(next_page, target_scale);
            }

            // Prefetch adjacent pages at full resolution.
            for adj in [next_page.checked_add(1), next_page.checked_sub(1)]
                .into_iter()
                .flatten()
            {
                let already_fresh = full_res_cache
                    .get(&adj)
                    .is_some_and(|entry| entry.scale_key.abs_diff(target_key) < 40);
                if adj < session.page_count && !already_fresh {
                    session.prefetch_full(adj, target_scale);
                }
            }
        }
    }

    fn navigate_to(&mut self, next_page: usize) -> Task<PreviewEvent> {
        let zoom_mode = self.pan_zoom.zoom_mode;
        let scroll_target = if let PdfState::Ready {
            session,
            scroll_id,
            viewport_width,
            ..
        } = &self.state
            && next_page < session.page_count
        {
            let (layout, _) =
                compute_page_layout(&session.page_sizes, *viewport_width, zoom_mode);
            layout
                .get(next_page)
                .map(|&(top, _, _)| (scroll_id.clone(), (top - PAGE_PADDING).max(0.0)))
        } else {
            None
        };
        self.request_active_and_prefetch(next_page);
        if let Some((scroll_id, y)) = scroll_target {
            if let PdfState::Ready { scroll_y, .. } = &mut self.state {
                *scroll_y = y;
            }
            return operation::scroll_to(Id::from(scroll_id), AbsoluteOffset { x: 0.0, y });
        }
        Task::none()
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
                let initial_scale = self.current_render_scale();
                start_pdf_render_stream(
                    bytes,
                    generation,
                    initial_scale,
                    Arc::clone(&ctx.cancel),
                )
            }
            PreviewEvent::Opaque {
                generation,
                payload,
            } if generation == ctx.generation => {
                let Some(pdf_payload) = payload.downcast_ref::<PdfPayload>() else {
                    return Task::none();
                };
                match pdf_payload {
                    PdfPayload::SessionStarted {
                        page_count,
                        page_sizes,
                        tx,
                        active_seq,
                    } => {
                        let initial_key = scale_key(self.current_render_scale());
                        self.state = PdfState::Ready {
                            session: Arc::new(PdfRenderSession {
                                page_count: *page_count,
                                page_sizes: page_sizes.clone(),
                                tx: tx.clone(),
                                active_seq: Arc::clone(active_seq),
                            }),
                            page_index: 0,
                            scroll_id: ctx.scroll_id.clone(),
                            scroll_x: 0.0,
                            scroll_y: 0.0,
                            viewport_width: 800.0,
                            viewport_height: 600.0,
                            last_cursor: Rc::new(Cell::new(None)),
                            upgrading_full: true,
                            target_scale_key: initial_key,
                            lru_clock: 0,
                            full_res_cache: HashMap::new(),
                            low_res_cache: HashMap::new(),
                            page_text_cache: HashMap::new(),
                            selection_anchor: None,
                            selection_cursor: None,
                            dragging_selection: false,
                        };
                        Task::none()
                    }
                    PdfPayload::PageTextExtracted { page_index, layout } => {
                        if let PdfState::Ready {
                            page_text_cache, ..
                        } = &mut self.state
                        {
                            page_text_cache.insert(*page_index, Arc::clone(layout));
                        }
                        Task::none()
                    }
                    PdfPayload::PageRendered(rendered_cell) => {
                        let Some(rendered) = rendered_cell
                            .lock()
                            .ok()
                            .and_then(|mut g| g.take())
                        else {
                            return Task::none();
                        };
                        let initial_scale = self.current_render_scale();
                        if let PdfState::Ready {
                            session,
                            page_index,
                            upgrading_full,
                            target_scale_key,
                            lru_clock,
                            full_res_cache,
                            low_res_cache,
                            ..
                        } = &mut self.state
                        {
                            let handle = iced_image::Handle::from_rgba(
                                rendered.width,
                                rendered.height,
                                rendered.rgba,
                            );
                            if rendered.is_low_res {
                                low_res_cache.entry(rendered.page_index).or_insert(handle);
                            } else {
                                let is_active_page = rendered.page_index == *page_index;
                                let matches_target =
                                    rendered.scale_key.abs_diff(*target_scale_key) < 40;
                                let has_any_full = full_res_cache.contains_key(page_index);

                                // For the active page, keep the currently displayed bitmap
                                // untouched during rapid zooming — only replace it once the
                                // render matching the latest target scale finishes (or if we
                                // have no full-res bitmap for this page yet).
                                let should_store = if is_active_page {
                                    matches_target || !has_any_full
                                } else {
                                    true
                                };

                                if should_store {
                                    insert_full_res_lru(
                                        full_res_cache,
                                        rendered.page_index,
                                        rendered.scale_key,
                                        handle,
                                        lru_clock,
                                        MAX_FULL_RES_PAGES,
                                    );
                                }

                                if is_active_page && matches_target {
                                    *upgrading_full = false;
                                    // Trigger ±1 full-res prefetch after active page completes.
                                    for adj in
                                        [page_index.checked_add(1), page_index.checked_sub(1)]
                                            .into_iter()
                                            .flatten()
                                    {
                                        let fresh = full_res_cache.get(&adj).is_some_and(|e| {
                                            e.scale_key.abs_diff(*target_scale_key) < 40
                                        });
                                        if adj < session.page_count && !fresh {
                                            session.prefetch_full(adj, initial_scale);
                                        }
                                    }
                                }
                            }
                        }
                        Task::none()
                    }
                }
            }
            PreviewEvent::PdfCursorPress {
                page,
                glyph_idx,
                extend,
            } => {
                if let PdfState::Ready {
                    selection_anchor,
                    selection_cursor,
                    dragging_selection,
                    ..
                } = &mut self.state
                {
                    *dragging_selection = true;
                    if extend {
                        if selection_anchor.is_none() {
                            *selection_anchor = *selection_cursor;
                        }
                    } else {
                        *selection_anchor = Some((page, glyph_idx));
                    }
                    *selection_cursor = Some((page, glyph_idx));
                }
                Task::none()
            }
            PreviewEvent::PdfCursorDrag { page, glyph_idx } => {
                if let PdfState::Ready {
                    selection_anchor,
                    selection_cursor,
                    dragging_selection,
                    ..
                } = &mut self.state
                    && *dragging_selection
                {
                    if selection_anchor.is_none() {
                        *selection_anchor = *selection_cursor;
                    }
                    *selection_cursor = Some((page, glyph_idx));
                }
                Task::none()
            }
            PreviewEvent::CursorDragEnd => {
                if let PdfState::Ready {
                    selection_anchor,
                    selection_cursor,
                    dragging_selection,
                    ..
                } = &mut self.state
                {
                    *dragging_selection = false;
                    if *selection_anchor == *selection_cursor {
                        *selection_anchor = None;
                    }
                }
                Task::none()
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
                if let PdfState::Ready { page_index, .. } = &self.state
                    && *page_index > 0
                {
                    let target = *page_index - 1;
                    return self.navigate_to(target);
                }
                Task::none()
            }
            PreviewEvent::PdfNextPage => {
                if let PdfState::Ready {
                    session,
                    page_index,
                    ..
                } = &self.state
                    && *page_index + 1 < session.page_count
                {
                    let target = *page_index + 1;
                    return self.navigate_to(target);
                }
                Task::none()
            }
            PreviewEvent::CursorMoved(point) => {
                if let PdfState::Ready {
                    last_cursor,
                    viewport_width,
                    viewport_height,
                    ..
                } = &self.state
                {
                    let x = point.x.clamp(0.0, *viewport_width);
                    let y = point.y.clamp(0.0, *viewport_height);
                    last_cursor.set(Some((x, y)));
                }
                Task::none()
            }
            PreviewEvent::Scrolled(vp) => {
                let zoom_mode = self.pan_zoom.zoom_mode;
                let next_active = if let PdfState::Ready {
                    session,
                    page_index,
                    scroll_x,
                    scroll_y,
                    viewport_width,
                    viewport_height,
                    ..
                } = &mut self.state
                {
                    *scroll_x = vp.absolute_offset().x;
                    *scroll_y = vp.absolute_offset().y;
                    *viewport_width = vp.bounds().width.max(120.0);
                    *viewport_height = vp.bounds().height.max(120.0);
                    let (layout, _) =
                        compute_page_layout(&session.page_sizes, *viewport_width, zoom_mode);
                    let center = active_page_at(&layout, *scroll_y, *viewport_height);
                    (center != *page_index).then_some(center)
                } else {
                    None
                };
                if let Some(center) = next_active {
                    self.request_active_and_prefetch(center);
                }
                Task::none()
            }
            PreviewEvent::PanZoom(ev) => {
                let is_zoom = !matches!(
                    ev,
                    crate::pan_zoom::PanZoomEvent::PanBy { .. }
                        | crate::pan_zoom::PanZoomEvent::ResetPan
                );
                let old_zoom = self.pan_zoom.zoom_mode;
                self.pan_zoom.apply(ev);
                if !is_zoom {
                    return Task::none();
                }
                let new_zoom = self.pan_zoom.zoom_mode;
                let next_scale = self.current_render_scale();
                let next_key = scale_key(next_scale);
                let mut scroll_task = Task::none();
                if let PdfState::Ready {
                    session,
                    page_index,
                    scroll_id,
                    scroll_x,
                    scroll_y,
                    viewport_width,
                    viewport_height,
                    last_cursor,
                    upgrading_full,
                    target_scale_key,
                    full_res_cache,
                    ..
                } = &mut self.state
                {
                    if new_zoom != old_zoom {
                        let anchor = last_cursor
                            .get()
                            .unwrap_or((*viewport_width * 0.5, *viewport_height * 0.5));
                        let (nx, ny) = compute_zoom_scroll(
                            &session.page_sizes,
                            old_zoom,
                            new_zoom,
                            *scroll_x,
                            *scroll_y,
                            *viewport_width,
                            *viewport_height,
                            anchor,
                        );
                        *scroll_x = nx;
                        *scroll_y = ny;
                        scroll_task = operation::scroll_to(
                            Id::from(scroll_id.clone()),
                            AbsoluteOffset { x: nx, y: ny },
                        );
                    }
                    let current_key = full_res_cache
                        .get(page_index)
                        .map(|e| e.scale_key)
                        .unwrap_or(0);
                    if next_key.abs_diff(current_key) < 40 {
                        // Zoomed back to the already-cached crisp bitmap; no re-render needed.
                        self.zoom_debounce_seq = self.zoom_debounce_seq.wrapping_add(1);
                        *target_scale_key = current_key;
                        *upgrading_full = false;
                        return scroll_task;
                    }
                    // Debounce rapid zoom updates so the existing bitmap stays smoothly
                    // GPU-scaled without swapping/flickering mid-gesture.
                    // Keep at most one timer job in flight on the shared worker pool.
                    self.zoom_debounce_seq = self.zoom_debounce_seq.wrapping_add(1);
                    if self.zoom_timer_active {
                        return scroll_task;
                    }
                    self.zoom_timer_active = true;
                    let seq = self.zoom_debounce_seq;
                    let generation = ctx.generation;
                    let cancel = Arc::clone(&ctx.cancel);
                    let timer_task = zoom_debounce(generation, seq, cancel);
                    return Task::batch([scroll_task, timer_task]);
                }
                scroll_task
            }
            PreviewEvent::PdfZoomSettled { generation, seq }
                if generation == ctx.generation =>
            {
                if ctx.cancel.load(Ordering::Acquire) {
                    self.zoom_timer_active = false;
                    return Task::none();
                }
                if seq != self.zoom_debounce_seq {
                    // User kept zooming while the timer was sleeping; wait one more interval.
                    let next_seq = self.zoom_debounce_seq;
                    let cancel = Arc::clone(&ctx.cancel);
                    return zoom_debounce(generation, next_seq, cancel);
                }
                self.zoom_timer_active = false;
                let next_scale = self.current_render_scale();
                let next_key = scale_key(next_scale);
                if let PdfState::Ready {
                    session,
                    page_index,
                    upgrading_full,
                    target_scale_key,
                    full_res_cache,
                    ..
                } = &mut self.state
                {
                    let current_key = full_res_cache
                        .get(page_index)
                        .map(|e| e.scale_key)
                        .unwrap_or(0);
                    if next_key.abs_diff(current_key) >= 40 {
                        *target_scale_key = next_key;
                        *upgrading_full = true;
                        session.request_full(*page_index, next_scale);
                    }
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.pan_zoom.modifiers = modifiers;
    }

    fn has_selection(&self) -> bool {
        matches!(
            &self.state,
            PdfState::Ready {
                selection_anchor: Some(a),
                selection_cursor: Some(c),
                ..
            } if a != c
        )
    }

    fn clear_selection(&mut self) {
        if let PdfState::Ready {
            selection_anchor,
            selection_cursor,
            dragging_selection,
            ..
        } = &mut self.state
        {
            *selection_anchor = None;
            *selection_cursor = None;
            *dragging_selection = false;
        }
    }

    fn scroll_by(&mut self, _ctx: &PreviewContext, delta_y: f32) -> Task<PreviewEvent> {
        let zoom_mode = self.pan_zoom.zoom_mode;
        let (scroll_task, next_active) = if let PdfState::Ready {
            session,
            page_index,
            scroll_id,
            scroll_x,
            scroll_y,
            viewport_width,
            viewport_height,
            ..
        } = &mut self.state
        {
            let (layout, total_height) =
                compute_page_layout(&session.page_sizes, *viewport_width, zoom_mode);
            let max_scroll = (total_height - *viewport_height).max(0.0);
            let new_y = (*scroll_y + delta_y).clamp(0.0, max_scroll);
            *scroll_y = new_y;
            let center = active_page_at(&layout, new_y, *viewport_height);
            let task = operation::scroll_to(
                Id::from(scroll_id.clone()),
                AbsoluteOffset {
                    x: *scroll_x,
                    y: new_y,
                },
            );
            (task, (center != *page_index).then_some(center))
        } else {
            return Task::none();
        };
        if let Some(center) = next_active {
            self.request_active_and_prefetch(center);
        }
        scroll_task
    }

    fn handle_key(
        &mut self,
        ctx: &PreviewContext,
        key: &Key,
        modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        let primary = primary_modifier();
        if modifiers == primary && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("c")) {
            if let PdfState::Ready {
                page_text_cache,
                selection_anchor: Some(anchor),
                selection_cursor: Some(cursor),
                ..
            } = &self.state
                && anchor != cursor
            {
                let (start, end) = if anchor < cursor {
                    (*anchor, *cursor)
                } else {
                    (*cursor, *anchor)
                };
                if let Some(selected) = extract_selected_pdf_text(page_text_cache, start, end) {
                    return (true, Task::done(PreviewEvent::CopyText(selected)));
                }
            }
            return (false, Task::none());
        }
        if modifiers.is_empty() && matches!(key, Key::Named(Named::Escape)) {
            if let PdfState::Ready {
                selection_anchor,
                selection_cursor,
                dragging_selection,
                ..
            } = &mut self.state
                && (selection_anchor.is_some() || selection_cursor.is_some())
            {
                *selection_anchor = None;
                *selection_cursor = None;
                *dragging_selection = false;
                return (true, Task::none());
            }
            return (false, Task::none());
        }
        if modifiers.is_empty() {
            match key {
                Key::Named(Named::ArrowUp) => {
                    if matches!(self.pan_zoom.zoom_mode, crate::pan_zoom::ZoomMode::Manual(_)) {
                        self.pan_zoom
                            .apply(crate::pan_zoom::PanZoomEvent::PanBy { dx: 0.0, dy: 48.0 });
                        return (true, Task::none());
                    }
                    return (true, self.update(ctx, PreviewEvent::PdfPrevPage));
                }
                Key::Named(Named::ArrowDown) => {
                    if matches!(self.pan_zoom.zoom_mode, crate::pan_zoom::ZoomMode::Manual(_)) {
                        self.pan_zoom
                            .apply(crate::pan_zoom::PanZoomEvent::PanBy { dx: 0.0, dy: -48.0 });
                        return (true, Task::none());
                    }
                    return (true, self.update(ctx, PreviewEvent::PdfNextPage));
                }
                Key::Named(Named::ArrowLeft) | Key::Named(Named::PageUp) => {
                    return (true, self.update(ctx, PreviewEvent::PdfPrevPage));
                }
                Key::Named(Named::ArrowRight) | Key::Named(Named::PageDown) => {
                    return (true, self.update(ctx, PreviewEvent::PdfNextPage));
                }
                Key::Named(Named::Home) => {
                    return (true, self.navigate_to(0));
                }
                Key::Named(Named::End) => {
                    let last = match &self.state {
                        PdfState::Ready { session, .. } => Some(session.page_count.saturating_sub(1)),
                        _ => None,
                    };
                    if let Some(last) = last {
                        return (true, self.navigate_to(last));
                    }
                    return (true, Task::none());
                }
                Key::Character(c) if c == "-" => {
                    return (
                        true,
                        self.update(
                            ctx,
                            PreviewEvent::PanZoom(crate::pan_zoom::PanZoomEvent::ZoomOut),
                        ),
                    );
                }
                Key::Character(c) if c == "0" => {
                    return (
                        true,
                        self.update(
                            ctx,
                            PreviewEvent::PanZoom(crate::pan_zoom::PanZoomEvent::Fit),
                        ),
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
                self.update(
                    ctx,
                    PreviewEvent::PanZoom(crate::pan_zoom::PanZoomEvent::ZoomIn),
                ),
            );
        }
        (false, Task::none())
    }

    fn view(&self, palette: AppPalette, _font: &sought_config::FontSpec) -> Element<'_, PreviewEvent> {
        match &self.state {
            PdfState::Loading => centered_message("Loading PDF...", palette),
            PdfState::Parsing => centered_message("Parsing PDF...", palette),
            PdfState::Progress { loaded, total } => {
                let msg = match total {
                    Some(t) => format!(
                        "Loading PDF... {} / {}",
                        format_size(*loaded),
                        format_size(*t)
                    ),
                    None => format!("Loading PDF... {}", format_size(*loaded)),
                };
                centered_message(msg, palette)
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
                session,
                page_index,
                scroll_id,
                scroll_y,
                viewport_width,
                viewport_height,
                last_cursor,
                upgrading_full,
                target_scale_key,
                full_res_cache,
                low_res_cache,
                page_text_cache,
                selection_anchor,
                selection_cursor,
                dragging_selection,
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
                        (*page_index + 1 < session.page_count).then_some(PreviewEvent::PdfNextPage),
                    );
                let page_label = text(format!(
                    "Page {} / {}{}",
                    page_index + 1,
                    session.page_count,
                    if *upgrading_full { " (HQ…)" } else { "" }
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

                let (layout, total_height) = compute_page_layout(
                    &session.page_sizes,
                    *viewport_width,
                    self.pan_zoom.zoom_mode,
                );
                let content_width = content_width_for(&layout, *viewport_width);
                let (first, last) = visible_page_range(&layout, *scroll_y, *viewport_height);

                let top_space = layout
                    .get(first)
                    .map(|&(top, _, _)| top)
                    .unwrap_or(PAGE_PADDING);
                let bottom_space = if last < layout.len() {
                    (total_height - layout[last].0).max(0.0)
                } else {
                    PAGE_PADDING
                };

                let mut pages_col = column![]
                    .align_x(Alignment::Center)
                    .width(Length::Fixed(content_width));
                if top_space > 0.0 {
                    pages_col = pages_col.push(Space::new().height(top_space));
                }

                for (idx, &(_, w, h)) in layout.iter().enumerate().take(last).skip(first) {
                    let page_card: Element<'_, PreviewEvent> = if let Some(handle) =
                        pick_display_handle(
                            full_res_cache,
                            low_res_cache,
                            idx,
                            *target_scale_key,
                        )
                    {
                        container(
                            iced_image(handle.clone())
                                .content_fit(ContentFit::Contain)
                                .width(Length::Fixed(w))
                                .height(Length::Fixed(h)),
                        )
                        .width(Length::Fixed(w))
                        .height(Length::Fixed(h))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(iced::Color::WHITE)),
                            border: Border {
                                color: to_color(palette.border),
                                width: 1.0,
                                radius: 2.0.into(),
                            },
                            ..Default::default()
                        })
                        .into()
                    } else {
                        container(
                            text(format!("Page {}", idx + 1))
                                .size(13)
                                .color(to_color(palette.muted_fg)),
                        )
                        .width(Length::Fixed(w))
                        .height(Length::Fixed(h))
                        .center_x(Length::Fixed(w))
                        .center_y(Length::Fixed(h))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(iced::Color::WHITE)),
                            border: Border {
                                color: to_color(palette.border),
                                width: 1.0,
                                radius: 2.0.into(),
                            },
                            ..Default::default()
                        })
                        .into()
                    };
                    let page_sel: Option<(usize, usize)> =
                        if let (Some(a), Some(c)) = (*selection_anchor, *selection_cursor)
                            && a != c
                        {
                            let (start, end) = if a < c { (a, c) } else { (c, a) };
                            if idx < start.0 || idx > end.0 {
                                None
                            } else {
                                let g_start = if idx == start.0 { start.1 } else { 0 };
                                let g_end = if idx == end.0 {
                                    end.1
                                } else {
                                    usize::MAX
                                };
                                Some((g_start, g_end))
                            }
                        } else {
                            None
                        };
                    let caret_glyph = if page_sel.is_none() {
                        selection_cursor
                            .filter(|(p, _)| *p == idx)
                            .map(|(_, g)| g)
                    } else {
                        None
                    };
                    let wrapped_page = PdfPageOverlay {
                        content: page_card,
                        page_idx: idx,
                        width: w,
                        height: h,
                        text_layout: page_text_cache.get(&idx).cloned(),
                        sel_range: page_sel,
                        caret_glyph,
                        dragging: *dragging_selection,
                        modifiers: self.pan_zoom.modifiers,
                        palette,
                    };
                    pages_col = pages_col.push(wrapped_page);
                    if idx + 1 < last {
                        pages_col = pages_col.push(Space::new().height(PAGE_GAP));
                    }
                }

                if bottom_space > 0.0 {
                    pages_col = pages_col.push(Space::new().height(bottom_space));
                }

                let content = PassiveCursorTracker {
                    content: scrollable(pages_col)
                        .id(Id::from(scroll_id.clone()))
                        .direction(scrollable::Direction::Both {
                            vertical: scrollable::Scrollbar::default(),
                            horizontal: scrollable::Scrollbar::default(),
                        })
                        .on_scroll(PreviewEvent::Scrolled)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .into(),
                    last_cursor: Rc::clone(last_cursor),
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
                session,
                page_index,
                ..
            } => format!(
                "{} • Page {}/{}",
                format_size(self.bytes_len),
                page_index + 1,
                session.page_count
            ),
            _ if self.bytes_len > 0 => format_size(self.bytes_len),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid 3-page PDF in memory with proper byte offsets in `xref`.
    fn minimal_three_page_pdf() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];
        let mut add_obj = |id: usize, body: &[u8]| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        add_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");
        add_obj(2, b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>");
        add_obj(3, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>");
        add_obj(4, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>");
        add_obj(5, b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>");

        let xref_pos = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets[1..] {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn hayro_backend_renders_low_and_full_res_pages() {
        let backend = HayroBackend::parse(minimal_three_page_pdf()).expect("parse 3-page PDF");
        assert_eq!(backend.page_count(), 3);

        let low = backend.render_page(0, LOW_RES_SCALE).expect("render low res");
        let full = backend.render_page(0, 1.5).expect("render full res");
        assert!(low.width > 0 && low.height > 0);
        assert!(full.width > low.width && full.height > low.height);
        assert_eq!(low.rgba.len(), (low.width * low.height * 4) as usize);
        assert_eq!(full.rgba.len(), (full.width * full.height * 4) as usize);
    }

    #[test]
    fn full_res_lru_evicts_oldest_page() {
        let mut cache = HashMap::new();
        let mut clock = 0u64;
        for page in 0..12 {
            let handle = iced_image::Handle::from_rgba(1, 1, vec![255, 255, 255, 255]);
            insert_full_res_lru(&mut cache, page, 150, handle, &mut clock, MAX_FULL_RES_PAGES);
        }
        assert_eq!(cache.len(), MAX_FULL_RES_PAGES);
        assert!(!cache.contains_key(&0));
        assert!(!cache.contains_key(&1));
        assert!(cache.contains_key(&11));
    }

    #[test]
    fn display_handle_prefers_full_res_and_falls_back_to_low_res() {
        let mut full = HashMap::new();
        let mut low = HashMap::new();
        let low_handle = iced_image::Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
        let full_handle = iced_image::Handle::from_rgba(2, 2, vec![255; 16]);
        low.insert(1, low_handle);

        assert!(pick_display_handle(&full, &low, 1, 150).is_some());
        assert!(pick_display_handle(&full, &low, 2, 150).is_none());

        let mut clock = 0;
        insert_full_res_lru(&mut full, 1, 150, full_handle, &mut clock, MAX_FULL_RES_PAGES);
        assert!(pick_display_handle(&full, &low, 1, 150).is_some());
    }

    #[test]
    fn continuous_scroll_layout_visibility_and_active_page() {
        let sizes = vec![(200.0, 400.0), (200.0, 400.0), (200.0, 400.0), (200.0, 400.0)];
        let (layout, total) = compute_page_layout(&sizes, 232.0, ZoomMode::Fit);
        assert_eq!(layout.len(), 4);
        assert!((layout[0].1 - 200.0).abs() < 0.01);
        assert!((layout[0].2 - 400.0).abs() < 0.01);
        assert!(total > 1600.0);

        assert_eq!(active_page_at(&layout, 0.0, 400.0), 0);
        assert_eq!(active_page_at(&layout, 420.0, 400.0), 1);
        assert_eq!(active_page_at(&layout, 1400.0, 400.0), 3);

        let (first, last) = visible_page_range(&layout, 0.0, 400.0);
        assert_eq!(first, 0);
        assert!((2..=4).contains(&last));
    }

    #[test]
    fn zoom_scroll_keeps_cursor_anchor_and_centers_narrow_pages() {
        let sizes = vec![(400.0, 600.0), (400.0, 600.0)];
        let (narrow_layout, _) = compute_page_layout(&sizes, 1000.0, ZoomMode::Manual(1.0));
        assert_eq!(content_width_for(&narrow_layout, 1000.0), 1000.0);

        let (nx, ny) = compute_zoom_scroll(
            &sizes,
            ZoomMode::Manual(1.0),
            ZoomMode::Manual(2.0),
            0.0,
            100.0,
            800.0,
            600.0,
            (400.0, 300.0),
        );
        // Zooming in 2x around viewport center (400, 300) scrolls down significantly
        // instead of pinning at top-left (0, 0).
        assert!(ny > 300.0);
        assert!((nx - 16.0).abs() < 20.0);
    }

    fn minimal_text_pdf(text: &str) -> Vec<u8> {
        let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
        let objs = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n".to_string(),
            "4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
            format!(
                "5 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n",
                stream.len()
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0usize];
        for obj in &objs {
            offsets.push(out.len());
            out.extend_from_slice(obj.as_bytes());
        }
        let xref_pos = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in &offsets[1..] {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn pdf_search_finds_text_on_page_and_respects_cancellation() {
        let bytes = minimal_text_pdf("Hello Sought PDF Search");
        let cancel = AtomicBool::new(false);
        let q = SearchQuery::new("sought pdf");

        match search_pdf_bytes(&bytes, &q, &cancel).unwrap() {
            SearchOutcome::Matches { matches, truncated } => {
                assert!(!truncated);
                assert_eq!(matches.len(), 1);
                assert_eq!(matches[0].location, Some(1));
                assert!(matches[0].snippet.contains("Sought PDF"));
            }
            SearchOutcome::Unsupported => panic!("expected matches"),
        }

        let cancelled = AtomicBool::new(true);
        assert_eq!(search_pdf_bytes(&bytes, &q, &cancelled).unwrap_err(), "Cancelled");
    }

    #[test]
    fn pdf_text_layout_maps_top_of_page_coordinates_and_extracts_selection() {
        // Text placed at PDF (72, 720) in a 612x792 page should appear near the TOP of the
        // screen (ny ~ 0.09), NOT upside-down near the bottom (ny ~ 0.91).
        let bytes = minimal_text_pdf("Hello PDF");
        let pdf = hayro::hayro_syntax::Pdf::new(Arc::new(bytes)).expect("parse pdf");
        let cache = hayro::hayro_interpret::InterpreterCache::new();
        let settings = hayro::hayro_interpret::InterpreterSettings::default();
        let layout = extract_page_text_layout(&pdf.pages()[0], &cache, &settings);

        assert!(layout.glyphs.len() >= 9);
        let first = &layout.glyphs[0];
        let last = layout.glyphs.last().unwrap();
        // Top of page in normalized Y-down screen coordinates.
        assert!(
            first.y0 < 0.15 && first.y1 < 0.15,
            "expected top-of-page glyph y in [0..0.15], got y0={} y1={}",
            first.y0,
            first.y1
        );
        // Non-degenerate width across the word (no double 1/1000 scaling).
        assert!(
            last.x1 - first.x0 > 0.05,
            "expected realistic word width, got {}..{}",
            first.x0,
            last.x1
        );

        // Hit-testing directly over the first glyph succeeds.
        let hit = layout.hit_test((first.x0 + first.x1) * 0.5, (first.y0 + first.y1) * 0.5);
        assert_eq!(hit, Some(0));

        let mut cache_map = HashMap::new();
        cache_map.insert(0usize, Arc::new(layout));
        let extracted = extract_selected_pdf_text(&cache_map, (0, 0), (0, 8)).unwrap();
        assert!(extracted.contains("Hello") && extracted.contains("PDF"));
    }
}
