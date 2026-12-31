pub mod image_conv;
mod platform;
pub mod uri;

pub use platform::SystemClipboard;

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Whether clipboard files are marked for copy or cut (move).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTransferKind {
    Copy,
    Cut,
}

/// File paths read from the OS clipboard alongside copy/cut intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFiles {
    pub kind: FileTransferKind,
    pub paths: Vec<PathBuf>,
}

/// Supported non-file clipboard payload formats that can be saved as a new file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardDataKind {
    Png,
    Jpeg,
    Webp,
    Svg,
    Html,
    Text,
}

impl ClipboardDataKind {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Svg => "svg",
            Self::Html => "html",
            Self::Text => "txt",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG image",
            Self::Jpeg => "JPEG image",
            Self::Webp => "WebP image",
            Self::Svg => "SVG image",
            Self::Html => "HTML document",
            Self::Text => "Plain text",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Svg => "image/svg+xml",
            Self::Html => "text/html",
            Self::Text => "text/plain;charset=utf-8",
        }
    }
}

/// Non-file clipboard payload ready to be written to disk via `FileSystem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardData {
    pub kind: ClipboardDataKind,
    pub bytes: Vec<u8>,
    pub dimensions: Option<(u32, u32)>,
}

impl ClipboardData {
    pub fn new(kind: ClipboardDataKind, bytes: Vec<u8>) -> Self {
        let dimensions = image_conv::inspect_image_dimensions(kind, &bytes);
        Self {
            kind,
            bytes,
            dimensions,
        }
    }

    pub fn with_dimensions(
        kind: ClipboardDataKind,
        bytes: Vec<u8>,
        dimensions: Option<(u32, u32)>,
    ) -> Self {
        Self {
            kind,
            bytes,
            dimensions,
        }
    }
}

/// Contents retrieved from the clipboard.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ClipboardContent {
    #[default]
    Empty,
    Files(ClipboardFiles),
    Data(ClipboardData),
}

/// Cross-platform clipboard abstraction injected via `AppDeps` so tests remain hermetic.
pub trait Clipboard: Send + Sync {
    /// Attach a raw Wayland `wl_display*` handle from the windowing toolkit so `wl_data_device`
    /// works on compositors without `ext-data-control-v1` (e.g. GNOME/Mutter).
    fn attach_wayland_display(&self, _display_ptr: *mut c_void) {}

    /// Place local OS file paths on the clipboard with copy or cut semantics.
    fn set_files(&self, paths: &[PathBuf], kind: FileTransferKind) -> Result<(), String>;

    /// Place plain UTF-8 text on the clipboard.
    fn set_text(&self, text: &str) -> Result<(), String>;

    /// Place PNG image bytes on the clipboard.
    fn set_image_png(&self, _png_bytes: &[u8]) -> Result<(), String> {
        Err("Image clipboard copy is not implemented on this platform".to_string())
    }

    /// Read the current clipboard contents using priority: Files > Images > Text/HTML.
    fn read(&self) -> Result<ClipboardContent, String>;

    /// Clear the clipboard.
    fn clear(&self) -> Result<(), String>;
}

/// In-memory hermetic clipboard implementation for unit and E2E tests.
#[derive(Clone, Default)]
pub struct MockClipboard {
    content: Arc<Mutex<ClipboardContent>>,
}

impl MockClipboard {
    pub fn new() -> Self {
        Self {
            content: Arc::new(Mutex::new(ClipboardContent::Empty)),
        }
    }

    pub fn snapshot(&self) -> ClipboardContent {
        self.content.lock().unwrap().clone()
    }

    pub fn set_content(&self, content: ClipboardContent) {
        *self.content.lock().unwrap() = content;
    }

    pub fn set_data(&self, data: ClipboardData) {
        *self.content.lock().unwrap() = ClipboardContent::Data(data);
    }
}

impl Clipboard for MockClipboard {
    fn set_files(&self, paths: &[PathBuf], kind: FileTransferKind) -> Result<(), String> {
        *self.content.lock().unwrap() = ClipboardContent::Files(ClipboardFiles {
            kind,
            paths: paths.to_vec(),
        });
        Ok(())
    }

    fn set_text(&self, text: &str) -> Result<(), String> {
        *self.content.lock().unwrap() =
            ClipboardContent::Data(ClipboardData::new(ClipboardDataKind::Text, text.as_bytes().to_vec()));
        Ok(())
    }

    fn set_image_png(&self, png_bytes: &[u8]) -> Result<(), String> {
        *self.content.lock().unwrap() = ClipboardContent::Data(ClipboardData::new(
            ClipboardDataKind::Png,
            png_bytes.to_vec(),
        ));
        Ok(())
    }

    fn read(&self) -> Result<ClipboardContent, String> {
        Ok(self.content.lock().unwrap().clone())
    }

    fn clear(&self) -> Result<(), String> {
        *self.content.lock().unwrap() = ClipboardContent::Empty;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_clipboard_copy_cut_text_data_and_clear() {
        let cb = MockClipboard::new();
        assert_eq!(cb.read().unwrap(), ClipboardContent::Empty);

        let files = vec![PathBuf::from("/tmp/a.txt"), PathBuf::from("/tmp/b.rs")];
        cb.set_files(&files, FileTransferKind::Copy).unwrap();
        assert_eq!(
            cb.read().unwrap(),
            ClipboardContent::Files(ClipboardFiles {
                kind: FileTransferKind::Copy,
                paths: files.clone(),
            })
        );

        cb.set_files(&files, FileTransferKind::Cut).unwrap();
        assert_eq!(
            cb.read().unwrap(),
            ClipboardContent::Files(ClipboardFiles {
                kind: FileTransferKind::Cut,
                paths: files,
            })
        );

        cb.set_text("/tmp/a.txt\n/tmp/b.rs").unwrap();
        assert_eq!(
            cb.read().unwrap(),
            ClipboardContent::Data(ClipboardData::new(
                ClipboardDataKind::Text,
                b"/tmp/a.txt\n/tmp/b.rs".to_vec(),
            ))
        );

        let png = ClipboardData::with_dimensions(ClipboardDataKind::Png, vec![1, 2, 3], Some((10, 20)));
        cb.set_data(png.clone());
        assert_eq!(cb.read().unwrap(), ClipboardContent::Data(png));

        cb.clear().unwrap();
        assert_eq!(cb.read().unwrap(), ClipboardContent::Empty);
    }
}
