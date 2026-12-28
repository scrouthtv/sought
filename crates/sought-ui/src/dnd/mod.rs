use iced::futures::channel::{mpsc, oneshot};
use iced::Point;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "macos")]
mod macos;

/// Result of an outbound cross-application drag-and-drop operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalDragOutcome {
    Copied,
    Moved,
    Cancelled,
    Unsupported(String),
}

/// Inbound cross-application drag-and-drop event delivered by a platform bridge
/// (used directly on Linux Wayland, where `winit` 0.30 does not implement inbound DnD).
#[derive(Debug, Clone)]
pub enum ExternalInboundEvent {
    Hovered {
        paths: Vec<PathBuf>,
        pos: Option<Point>,
    },
    Motion {
        pos: Point,
    },
    PathsResolved {
        paths: Vec<PathBuf>,
    },
    Left,
    Dropped {
        paths: Vec<PathBuf>,
        pos: Option<Point>,
    },
}

/// Platform abstraction for cross-application drag-and-drop.
///
/// Implementations must avoid blocking the UI thread for file I/O or protocol loops:
/// `start_outbound_drag` returns a `oneshot::Receiver` that resolves asynchronously once
/// the OS drag session finishes. (On Windows, Win32's `DoDragDrop` is an OS-mandated STA
/// modal loop that runs on the HWND-owning thread with zero file I/O.)
pub trait DndPlatform: Send + Sync {
    /// Attach platform hooks to the main window (e.g. Wayland secondary event queue for
    /// button-press serial tracking and inbound `wl_data_device` events).
    /// Returns an optional stream of inbound events when the platform provides them outside `winit`.
    fn attach_window(
        &self,
        display: RawDisplayHandle,
        window: RawWindowHandle,
    ) -> Option<mpsc::UnboundedReceiver<ExternalInboundEvent>>;

    /// Start an outbound native OS drag carrying `paths`.
    /// When `prefer_move` is true, Move is hinted as the preferred action alongside Copy.
    fn start_outbound_drag(
        &self,
        display: RawDisplayHandle,
        window: RawWindowHandle,
        paths: Vec<PathBuf>,
        prefer_move: bool,
    ) -> oneshot::Receiver<ExternalDragOutcome>;
}

/// No-op implementation for headless E2E tests and screenshot generation.
pub struct NoopDndPlatform;

impl DndPlatform for NoopDndPlatform {
    fn attach_window(
        &self,
        _display: RawDisplayHandle,
        _window: RawWindowHandle,
    ) -> Option<mpsc::UnboundedReceiver<ExternalInboundEvent>> {
        None
    }

    fn start_outbound_drag(
        &self,
        _display: RawDisplayHandle,
        _window: RawWindowHandle,
        _paths: Vec<PathBuf>,
        _prefer_move: bool,
    ) -> oneshot::Receiver<ExternalDragOutcome> {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(ExternalDragOutcome::Cancelled);
        rx
    }
}

/// Production platform drag-and-drop implementation.
pub struct SystemDndPlatform {
    #[cfg(target_os = "linux")]
    wayland_bridge: std::sync::Mutex<Option<wayland::WaylandDndBridge>>,
}

impl SystemDndPlatform {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            wayland_bridge: std::sync::Mutex::new(None),
        }
    }
}

impl Default for SystemDndPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl DndPlatform for SystemDndPlatform {
    fn attach_window(
        &self,
        display: RawDisplayHandle,
        window: RawWindowHandle,
    ) -> Option<mpsc::UnboundedReceiver<ExternalInboundEvent>> {
        #[cfg(target_os = "linux")]
        {
            if let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) = (display, window) {
                match wayland::WaylandDndBridge::attach(d.display.as_ptr(), w.surface.as_ptr()) {
                    Ok((bridge, rx)) => {
                        if let Ok(mut slot) = self.wayland_bridge.lock() {
                            *slot = Some(bridge);
                        }
                        return Some(rx);
                    }
                    Err(err) => {
                        eprintln!("Warning: Wayland DnD bridge unavailable: {err}");
                        return None;
                    }
                }
            }
            None
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (display, window);
            None
        }
    }

    fn start_outbound_drag(
        &self,
        display: RawDisplayHandle,
        window: RawWindowHandle,
        paths: Vec<PathBuf>,
        prefer_move: bool,
    ) -> oneshot::Receiver<ExternalDragOutcome> {
        let (tx, rx) = oneshot::channel();
        if paths.is_empty() {
            let _ = tx.send(ExternalDragOutcome::Cancelled);
            return rx;
        }

        #[cfg(target_os = "linux")]
        {
            match (display, window) {
                (RawDisplayHandle::Wayland(_), RawWindowHandle::Wayland(_)) => {
                    let bridge = self.wayland_bridge.lock().ok().and_then(|g| g.clone());
                    if let Some(bridge) = bridge {
                        bridge.start_outbound_drag(paths, prefer_move, tx);
                    } else {
                        let _ = tx.send(ExternalDragOutcome::Unsupported(
                            "Wayland DnD bridge is not attached".to_string(),
                        ));
                    }
                }
                (RawDisplayHandle::Xlib(_), RawWindowHandle::Xlib(w)) => {
                    x11::start_outbound_drag(w.window as u32, paths, prefer_move, tx);
                }
                (RawDisplayHandle::Xcb(_), RawWindowHandle::Xcb(w)) => {
                    x11::start_outbound_drag(w.window.get(), paths, prefer_move, tx);
                }
                _ => {
                    let _ = tx.send(ExternalDragOutcome::Unsupported(
                        "Unsupported Linux display backend".to_string(),
                    ));
                }
            }
            return rx;
        }

        #[cfg(windows)]
        {
            let _ = display;
            if let RawWindowHandle::Win32(w) = window {
                let outcome = windows::start_outbound_drag(w.hwnd.get(), paths, prefer_move);
                let _ = tx.send(outcome);
            } else {
                let _ = tx.send(ExternalDragOutcome::Unsupported(
                    "Unsupported Windows window handle".to_string(),
                ));
            }
            return rx;
        }

        #[cfg(target_os = "macos")]
        {
            let _ = display;
            if let RawWindowHandle::AppKit(w) = window {
                macos::start_outbound_drag(w.ns_view.as_ptr(), paths, prefer_move, tx);
            } else {
                let _ = tx.send(ExternalDragOutcome::Unsupported(
                    "Unsupported macOS window handle".to_string(),
                ));
            }
            return rx;
        }

        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            let _ = (display, window, paths, prefer_move);
            let _ = tx.send(ExternalDragOutcome::Unsupported(
                "Outbound drag-and-drop is not supported on this platform".to_string(),
            ));
            rx
        }
    }
}

/// Encode local file paths as an RFC 2483 `text/uri-list` (`file://...` lines terminated with `\r\n`).
pub fn encode_uri_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in paths {
        out.push_str(&encode_file_uri(path));
        out.push_str("\r\n");
    }
    out
}

/// Encode a single local file path as an RFC 8089 `file://` URI with percent-encoding.
pub fn encode_file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes()
    };
    #[cfg(not(unix))]
    let raw = {
        let s = path.to_string_lossy().replace('\\', "/");
        if !s.starts_with('/') {
            format!("/{s}")
        } else {
            s
        }
    };
    #[cfg(not(unix))]
    let bytes = raw.as_bytes();

    for &b in bytes {
        if is_uri_unreserved_or_slash(b) {
            uri.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(uri, "%{b:02X}");
        }
    }
    uri
}

fn is_uri_unreserved_or_slash(b: u8) -> bool {
    matches!(
        b,
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/'
    )
}

/// Decode an RFC 2483 `text/uri-list` string into local `PathBuf`s.
/// Ignores blank lines, `#` comment lines, and non-`file:` URIs.
pub fn decode_uri_list(uri_list: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for raw_line in uri_list.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(path) = decode_file_uri(line) {
            paths.push(path);
        }
    }
    paths
}

fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = if rest.starts_with('/') {
        rest
    } else if let Some(after_host) = rest.strip_prefix("localhost/") {
        // Keep the leading slash.
        &rest["localhost".len()..rest.len() - after_host.len() + after_host.len()]
    } else {
        return None;
    };

    let bytes = percent_decode(path_part.as_bytes());
    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(OsString::from_vec(bytes)))
    }
    #[cfg(not(unix))]
    {
        let s = String::from_utf8(bytes).ok()?;
        let s = s.strip_prefix('/').unwrap_or(&s);
        Some(PathBuf::from(s))
    }
}

fn percent_decode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' && i + 2 < input.len() {
            if let (Some(hi), Some(lo)) = (hex_val(input[i + 1]), hex_val(input[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_round_trip_special_chars_and_unicode() {
        let paths = vec![
            PathBuf::from("/home/alex/simple.txt"),
            PathBuf::from("/home/alex/my folder/report #1?.pdf"),
            PathBuf::from("/home/alex/100%_done/über.png"),
        ];
        let encoded = encode_uri_list(&paths);
        assert!(encoded.contains("file:///home/alex/simple.txt\r\n"));
        assert!(encoded.contains("file:///home/alex/my%20folder/report%20%231%3F.pdf\r\n"));
        assert!(encoded.contains("file:///home/alex/100%25_done/%C3%BCber.png\r\n"));

        let decoded = decode_uri_list(&encoded);
        assert_eq!(decoded, paths);
    }

    #[test]
    fn decode_uri_list_ignores_comments_blanks_and_non_file_schemes() {
        let input = "\
# comment line\r\n\
\r\n\
https://example.com/file.txt\n\
file://localhost/tmp/hello%20world.txt\r\n\
file:///tmp/plain.rs\n\
";
        assert_eq!(
            decode_uri_list(input),
            vec![
                PathBuf::from("/tmp/hello world.txt"),
                PathBuf::from("/tmp/plain.rs"),
            ]
        );
    }
}
