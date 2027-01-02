use iced::keyboard::{Key, Modifiers};
use iced::widget::scrollable;
use iced::{Element, Task};
use sought_config::{FontSpec, PreviewConfig};
use sought_fs::{FileEntry, FileSystem, RequestIntent};
use sought_theme::AppPalette;
use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Message emitted by a [`PreviewInstance`] and routed back to it by [`crate::Previewer`].
#[derive(Debug, Clone)]
pub enum PreviewEvent {
    /// Initial or subsequent streaming chunk returned for Text/Hex viewers.
    ChunkLoaded {
        generation: u64,
        offset: u64,
        bytes: Vec<u8>,
        total_size: Option<u64>,
        eof: bool,
        seekable: bool,
    },
    /// Chunked full-document load progress update (Image, Markdown, PDF).
    DocumentProgress {
        generation: u64,
        bytes_loaded: u64,
        total_size: Option<u64>,
    },
    /// Full-document bytes finished loading (Image, Markdown, PDF).
    DocumentLoaded {
        generation: u64,
        bytes: Vec<u8>,
    },
    /// Full-document file exceeded `max_auto_load_mb` without override.
    DocumentTooLarge {
        generation: u64,
        file_size: u64,
        limit_bytes: u64,
    },
    /// Typed failure while opening or using a byte source. Hosts can handle permission
    /// denials on explicit preview without running a separate open preflight.
    SourceError {
        generation: u64,
        error: sought_fs::LookupError,
    },
    /// Error from a background worker or decode job.
    LoadError {
        generation: u64,
        message: String,
    },
    /// Request loading more data (e.g. scrolled near bottom of Text/Hex).
    LoadMore,
    /// User clicked "Load anyway" on an oversized document prompt.
    ForceLoad,
    /// Viewer scrolled (for virtualized Text/Hex rendering).
    Scrolled(scrollable::Viewport),
    /// Pointer moved within the preview viewport (used for cursor-anchored zooming).
    CursorMoved(iced::Point),
    /// Hex viewer offset jump input text changed.
    JumpInputChanged(String),
    /// Hex viewer offset jump submitted.
    JumpSubmit,
    /// Pan/zoom control event shared by Image and PDF viewers.
    PanZoom(crate::pan_zoom::PanZoomEvent),
    /// PDF page navigation event.
    PdfPrevPage,
    PdfNextPage,
    /// Fired after a brief idle delay following rapid zooming so PDF re-renders once at the final scale.
    PdfZoomSettled {
        generation: u64,
        seq: u64,
    },
    /// Background PDF parse / rasterize completed (payload is viewer-internal via `Arc<dyn Any>`).
    Opaque {
        generation: u64,
        payload: Arc<dyn Any + Send + Sync>,
    },
    /// Link clicked in Markdown viewer.
    OpenUrl(String),
    /// Request switching to another matching module by index (e.g. from oversized prompt).
    SwitchToText,
    /// Request switching to the Hex viewer.
    SwitchToHex,
}

/// Shared context passed when starting or updating a [`PreviewInstance`].
#[derive(Clone)]
pub struct PreviewContext {
    pub fs: Arc<dyn FileSystem>,
    pub path: PathBuf,
    pub mime: Option<String>,
    pub size_bytes: Option<u64>,
    pub config: PreviewConfig,
    pub generation: u64,
    pub cancel: Arc<AtomicBool>,
    pub scroll_id: String,
    pub(crate) intent: RequestIntent,
    pub(crate) session: Arc<std::sync::Mutex<crate::stream::ReadSession>>,
}

/// Active stateful viewer instance created by a [`PreviewModule`].
pub trait PreviewInstance {
    /// Start initial background loading for `ctx`.
    fn start(&mut self, ctx: &PreviewContext) -> Task<PreviewEvent>;
    /// Handle an incoming [`PreviewEvent`].
    fn update(&mut self, ctx: &PreviewContext, event: PreviewEvent) -> Task<PreviewEvent>;
    /// Handle a keyboard press when the previewer is focused.
    /// Returns `(handled, task)`.
    fn handle_key(
        &mut self,
        _ctx: &PreviewContext,
        _key: &Key,
        _modifiers: Modifiers,
    ) -> (bool, Task<PreviewEvent>) {
        (false, Task::none())
    }
    /// Scroll the viewer vertically by `delta_y` logical pixels (used for touchpad acceleration).
    fn scroll_by(&mut self, _ctx: &PreviewContext, _delta_y: f32) -> Task<PreviewEvent> {
        Task::none()
    }
    /// Sync current host keyboard modifiers (so Ctrl+Wheel zoom works reliably).
    fn set_modifiers(&mut self, _modifiers: Modifiers) {}
    /// Render the viewer body.
    fn view(&self, palette: AppPalette, font: &FontSpec) -> Element<'_, PreviewEvent>;
    /// Optional status summary shown in the previewer footer.
    fn status_text(&self) -> String {
        String::new()
    }
    /// Returns `true` if a text input inside this viewer currently has focus
    /// (so `Escape` / `Q` / `1..9` won't close or switch the previewer while typing).
    fn input_focused(&self) -> bool {
        false
    }
}

/// Extensible factory trait for a file preview module.
///
/// Modules are registered as `Arc<dyn PreviewModule>` and compared by pointer identity
/// (`Arc::ptr_eq`) rather than a closed enum, so new viewers can be added without modifying
/// core types.
pub trait PreviewModule: Send + Sync {
    /// Short human-readable label displayed in the viewer switcher bar (e.g. `"Text"`, `"Hex"`).
    fn label(&self) -> &'static str;
    /// Priority used to pick the default viewer among matching modules (higher wins).
    fn priority(&self) -> u8;
    /// MIME type patterns accepted by this module (`*/*`, `image/*`, `application/pdf`, etc.).
    fn accepted_mimes(&self) -> &'static [&'static str];
    /// Whether this module should be preferred over generic text viewers when the initial
    /// sample bytes look binary (used by `HexModule`).
    fn prefers_binary(&self) -> bool {
        false
    }
    /// Returns `true` if this module can preview `entry` with detected MIME `mime`.
    fn matches(&self, mime: Option<&str>, entry: &FileEntry) -> bool {
        let _ = entry;
        self.accepted_mimes()
            .iter()
            .any(|pattern| mime_matches(pattern, mime))
    }
    /// Instantiate a fresh stateful viewer instance.
    fn create(&self) -> Box<dyn PreviewInstance>;
}

/// Match a single MIME pattern (`*/*`, `type/*`, or exact `type/subtype`) against `mime`.
pub fn mime_matches(pattern: &str, mime: Option<&str>) -> bool {
    if pattern == "*/*" {
        return true;
    }
    let Some(raw) = mime else {
        return false;
    };
    let clean = raw.split(';').next().unwrap_or(raw).trim();
    if let Some(prefix) = pattern.strip_suffix("/*") {
        clean
            .split_once('/')
            .is_some_and(|(kind, _)| kind.eq_ignore_ascii_case(prefix))
    } else {
        clean.eq_ignore_ascii_case(pattern)
    }
}

/// Heuristic check for whether a byte sample looks like binary data rather than UTF-8 text.
pub fn is_likely_binary(sample: &[u8]) -> bool {
    if sample.is_empty() {
        return false;
    }
    let check_len = sample.len().min(4096);
    let slice = &sample[..check_len];
    if slice.contains(&0) {
        return true;
    }
    let control_count = slice
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C))
        .count();
    control_count * 100 > check_len * 15
}

/// Registry of available [`PreviewModule`] implementations.
#[derive(Clone, Default)]
pub struct PreviewRegistry {
    modules: Vec<Arc<dyn PreviewModule>>,
}

impl PreviewRegistry {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
        }
    }

    pub fn register(&mut self, module: Arc<dyn PreviewModule>) {
        self.modules.push(module);
    }

    pub fn modules(&self) -> &[Arc<dyn PreviewModule>] {
        &self.modules
    }

    /// Return all modules matching `entry` / `mime`, ordered by descending priority.
    pub fn matching_for(&self, mime: Option<&str>, entry: &FileEntry) -> Vec<Arc<dyn PreviewModule>> {
        let mut matched: Vec<Arc<dyn PreviewModule>> = self
            .modules
            .iter()
            .filter(|m| m.matches(mime, entry))
            .cloned()
            .collect();
        matched.sort_by_key(|a| std::cmp::Reverse(a.priority()));
        matched
    }

    /// Pick the index of the best default module within `matched`.
    /// When the top match is generic (priority <= 10) and `binary_hint` is `true`,
    /// prefers a module whose `prefers_binary()` returns `true` (e.g. Hex).
    pub fn default_index(&self, matched: &[Arc<dyn PreviewModule>], binary_hint: bool) -> usize {
        if matched.is_empty() {
            return 0;
        }
        if matched[0].priority() > 10 {
            return 0;
        }
        if binary_hint
            && let Some(idx) = matched.iter().position(|m| m.prefers_binary())
        {
            return idx;
        }
        if !binary_hint
            && let Some(idx) = matched.iter().position(|m| !m.prefers_binary())
        {
            return idx;
        }
        0
    }
}

/// Build the default registry containing all preview modules enabled by Cargo features.
pub fn default_registry() -> PreviewRegistry {
    let mut reg = PreviewRegistry::new();
    #[cfg(feature = "pdf")]
    reg.register(Arc::new(crate::viewers::pdf::PdfModule));
    #[cfg(feature = "image")]
    reg.register(Arc::new(crate::viewers::image::ImageModule));
    #[cfg(feature = "markdown")]
    reg.register(Arc::new(crate::viewers::markdown::MarkdownModule));
    #[cfg(feature = "code")]
    reg.register(Arc::new(crate::viewers::code::CodeModule));
    reg.register(Arc::new(crate::viewers::text::TextModule));
    reg.register(Arc::new(crate::viewers::hex::HexModule));
    reg
}

#[cfg(test)]
mod tests {
    use super::*;
    use sought_fs::EntryKind;
    use std::path::PathBuf;

    fn make_entry(name: &str, ext: &str, mime: Option<&str>) -> FileEntry {
        FileEntry {
            name: name.to_string(),
            ext: ext.to_string(),
            path: PathBuf::from(if ext.is_empty() {
                format!("/{name}")
            } else {
                format!("/{name}.{ext}")
            }),
            kind: EntryKind::File,
            flags: sought_fs::EntryFlags::default(),
            size_bytes: Some(128),
            size_text: "128 B".to_string(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: mime.map(str::to_string),
            mode: None,
            readonly: false,
            accessible: true,
        }
    }

    #[test]
    fn mime_matching_supports_exact_prefix_and_wildcard() {
        assert!(mime_matches("*/*", None));
        assert!(mime_matches("*/*", Some("application/octet-stream")));
        assert!(mime_matches("image/*", Some("image/png")));
        assert!(mime_matches("image/*", Some("IMAGE/SVG+XML; charset=utf-8")));
        assert!(!mime_matches("image/*", Some("text/plain")));
        assert!(mime_matches("application/pdf", Some("application/pdf")));
        assert!(!mime_matches("application/pdf", Some("text/plain")));
    }

    #[test]
    fn binary_detection_distinguishes_text_and_binary() {
        assert!(!is_likely_binary(b"Hello, world!\nLine 2\tindented\r\n"));
        assert!(is_likely_binary(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"));
        assert!(is_likely_binary(&[0x01u8; 64]));
        assert!(!is_likely_binary(b""));
    }

    #[test]
    fn registry_selects_expected_default_module() {
        let reg = default_registry();

        let txt = make_entry("notes", "txt", Some("text/plain"));
        let txt_matches = reg.matching_for(txt.mime_type.as_deref(), &txt);
        assert_eq!(txt_matches[reg.default_index(&txt_matches, false)].label(), "Text");
        assert_eq!(txt_matches[reg.default_index(&txt_matches, true)].label(), "Hex");

        #[cfg(feature = "code")]
        {
            let rs = make_entry("main", "rs", Some("text/plain"));
            let rs_matches = reg.matching_for(rs.mime_type.as_deref(), &rs);
            assert_eq!(rs_matches[0].label(), "Code");
        }

        #[cfg(feature = "markdown")]
        {
            let md = make_entry("README", "md", Some("text/plain"));
            let md_matches = reg.matching_for(md.mime_type.as_deref(), &md);
            assert_eq!(md_matches[0].label(), "Markdown");
        }

        #[cfg(feature = "image")]
        {
            let img = make_entry("photo", "png", Some("image/png"));
            let img_matches = reg.matching_for(img.mime_type.as_deref(), &img);
            assert_eq!(img_matches[0].label(), "Image");
        }

        #[cfg(feature = "pdf")]
        {
            let pdf = make_entry("doc", "pdf", Some("application/pdf"));
            let pdf_matches = reg.matching_for(pdf.mime_type.as_deref(), &pdf);
            assert_eq!(pdf_matches[0].label(), "PDF");
        }
    }
}
