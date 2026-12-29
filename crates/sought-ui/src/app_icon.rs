//! Cross-platform application icon integration.
//!
//! Ensures the `sought` icon (generated from `docs/sought.svg`) is visible in Alt+Tab,
//! taskbars / docks, window titlebars, and secondary windows on Linux, Windows, and macOS.

use crate::icons::APP_ICON_PNG;
use iced::window;

/// Canonical application identifier (`application_id` on Wayland, `WM_CLASS` on X11,
/// and `.desktop` / `hicolor` icon basename on Linux).
pub const APP_ID: &str = "sought";

/// Decode the compile-time rasterized PNG into an `iced` window icon.
pub fn window_icon() -> Option<window::Icon> {
    window::icon::from_file_data(APP_ICON_PNG, None).ok()
}

/// On Linux/Wayland, compositors ignore `set_window_icon` and resolve icons from a `.desktop`
/// entry matching `application_id` (`"sought"`) plus a `hicolor` icon.
///
/// Called once at production startup (`Sought::new()`, never in tests) so unbundled runs
/// (`cargo run`) display the icon immediately without overwriting user or system installs.
#[cfg(target_os = "linux")]
pub fn ensure_linux_desktop_integration() {
    use crate::icons::APP_ICON_SVG;
    const DESKTOP_TEMPLATE: &str = include_str!("../assets/sought.desktop");

    let Some(data_home) = dirs::data_local_dir() else {
        return;
    };
    let system_installed = std::env::var_os("XDG_DATA_DIRS")
        .map(|v| std::env::split_paths(&v).collect::<Vec<_>>())
        .unwrap_or_else(|| vec!["/usr/local/share".into(), "/usr/share".into()])
        .into_iter()
        .any(|d| d.join("applications/sought.desktop").is_file());
    if system_installed {
        return;
    }

    let write_file = |path: &std::path::Path, bytes: &[u8]| {
        if let Some(parent) = path.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            eprintln!("sought: failed to create {}: {err}", parent.display());
            return;
        }
        if let Err(err) = std::fs::write(path, bytes) {
            eprintln!("sought: failed to write {}: {err}", path.display());
        }
    };

    let icon_path = data_home.join("icons/hicolor/scalable/apps/sought.svg");
    if std::fs::read(&icon_path).ok().as_deref() != Some(APP_ICON_SVG) {
        write_file(&icon_path, APP_ICON_SVG);
    }

    // Use the absolute icon path so KDE Plasma's taskbar bypasses stale theme icon caches.
    let desktop_entry = match icon_path.to_str() {
        Some(p) => DESKTOP_TEMPLATE.replace("Icon=sought", &format!("Icon={p}")),
        None => DESKTOP_TEMPLATE.to_string(),
    };
    let desktop_path = data_home.join("applications/sought.desktop");
    match std::fs::read_to_string(&desktop_path) {
        Ok(existing) if existing != DESKTOP_TEMPLATE => {}
        _ => write_file(&desktop_path, desktop_entry.as_bytes()),
    }
}

/// On Windows, `iced_winit` only sets `ICON_SMALL` (titlebar). Explicitly set both `ICON_BIG`
/// (Taskbar & Alt+Tab) and `ICON_SMALL` on the native `HWND`.
#[cfg(windows)]
pub fn apply_windows_window_icon(raw_handle: raw_window_handle::RawWindowHandle) {
    use std::sync::OnceLock;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, SendMessageW, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, WM_SETICON,
    };

    let raw_window_handle::RawWindowHandle::Win32(win32) = raw_handle else {
        return;
    };

    static CACHED_HICON: OnceLock<isize> = OnceLock::new();
    let hicon = *CACHED_HICON.get_or_init(|| unsafe {
        CreateIconFromResourceEx(
            APP_ICON_PNG.as_ptr(),
            APP_ICON_PNG.len() as u32,
            1,
            0x0003_0000,
            0,
            0,
            LR_DEFAULTCOLOR,
        ) as isize
    });
    if hicon == 0 {
        return;
    }

    let hwnd = win32.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    unsafe {
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, hicon);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, hicon);
    }
}

/// On macOS, set `NSApplication`'s icon from the rasterized PNG so the Dock and Cmd+Tab
/// switcher display the icon even when running unbundled (`cargo run`).
#[cfg(target_os = "macos")]
pub fn apply_macos_app_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(APP_ICON_PNG);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(mtm);
        unsafe {
            app.setApplicationIconImage(Some(&image));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_icon_decodes_generated_png() {
        assert!(
            window_icon().is_some(),
            "build-time rasterized sought.png must decode cleanly into an iced window::Icon"
        );
    }
}
