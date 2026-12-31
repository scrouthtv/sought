use crate::{Clipboard, ClipboardContent, FileTransferKind};
use std::ffi::c_void;
use std::path::PathBuf;

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// Production OS/session-dispatched clipboard implementation.
pub struct SystemClipboard {
    #[cfg(target_os = "linux")]
    inner: LinuxClipboard,
}

#[cfg(target_os = "linux")]
enum LinuxClipboard {
    Wayland(wayland::WaylandClipboard),
    X11(x11::X11Clipboard),
}

impl SystemClipboard {
    pub fn new() -> Self {
        #[cfg(target_os = "linux")]
        {
            let use_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
            let inner = if use_wayland {
                LinuxClipboard::Wayland(wayland::WaylandClipboard::new())
            } else {
                LinuxClipboard::X11(x11::X11Clipboard::new())
            };
            Self { inner }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Self {}
        }
    }
}

impl Default for SystemClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Clipboard for SystemClipboard {
    fn attach_wayland_display(&self, display_ptr: *mut c_void) {
        #[cfg(target_os = "linux")]
        {
            if let LinuxClipboard::Wayland(wl) = &self.inner {
                wl.attach_display(display_ptr);
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = display_ptr;
        }
    }

    fn set_files(&self, paths: &[PathBuf], kind: FileTransferKind) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            match &self.inner {
                LinuxClipboard::Wayland(wl) => wl.set_files(paths, kind),
                LinuxClipboard::X11(x) => x.set_files(paths, kind),
            }
        }
        #[cfg(target_os = "macos")]
        {
            macos::set_files(paths, kind)
        }
        #[cfg(windows)]
        {
            windows::set_files(paths, kind)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            let _ = (paths, kind);
            Err("Clipboard is not supported on this platform".to_string())
        }
    }

    fn set_text(&self, text: &str) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            match &self.inner {
                LinuxClipboard::Wayland(wl) => wl.set_text(text),
                LinuxClipboard::X11(x) => x.set_text(text),
            }
        }
        #[cfg(target_os = "macos")]
        {
            macos::set_text(text)
        }
        #[cfg(windows)]
        {
            windows::set_text(text)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            let _ = text;
            Err("Clipboard is not supported on this platform".to_string())
        }
    }

    fn set_image_png(&self, png_bytes: &[u8]) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            match &self.inner {
                LinuxClipboard::Wayland(wl) => wl.set_image_png(png_bytes),
                LinuxClipboard::X11(x) => x.set_image_png(png_bytes),
            }
        }
        #[cfg(target_os = "macos")]
        {
            macos::set_image_png(png_bytes)
        }
        #[cfg(windows)]
        {
            windows::set_image_png(png_bytes)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            let _ = png_bytes;
            Err("Clipboard is not supported on this platform".to_string())
        }
    }

    fn read(&self) -> Result<ClipboardContent, String> {
        #[cfg(target_os = "linux")]
        {
            match &self.inner {
                LinuxClipboard::Wayland(wl) => wl.read(),
                LinuxClipboard::X11(x) => x.read(),
            }
        }
        #[cfg(target_os = "macos")]
        {
            macos::read()
        }
        #[cfg(windows)]
        {
            windows::read()
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            Ok(ClipboardContent::Empty)
        }
    }

    fn clear(&self) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            match &self.inner {
                LinuxClipboard::Wayland(wl) => wl.clear(),
                LinuxClipboard::X11(x) => x.clear(),
            }
        }
        #[cfg(target_os = "macos")]
        {
            macos::clear()
        }
        #[cfg(windows)]
        {
            windows::clear()
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            Ok(())
        }
    }
}
