use iced::futures::channel::{mpsc, oneshot};
use iced::Point;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
pub use sought_clipboard::uri::{decode_uri_list, encode_file_uri, encode_uri_list};
use std::path::PathBuf;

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
        }

        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            let _ = (display, window, paths, prefer_move);
            let _ = tx.send(ExternalDragOutcome::Unsupported(
                "Outbound drag-and-drop is not supported on this platform".to_string(),
            ));
        }

        rx
    }
}

