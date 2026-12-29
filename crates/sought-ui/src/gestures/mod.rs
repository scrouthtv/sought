use iced::futures::channel::mpsc;
use iced::window;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "macos")]
mod macos;

/// Native pinch-to-zoom event emitted by a platform gesture bridge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinchZoomEvent {
    pub window_id: window::Id,
    /// Incremental zoom multiplier (`> 1.0` zoom in, `< 1.0` zoom out).
    pub factor: f32,
}

/// Compute an incremental zoom ratio between consecutive absolute gesture scales.
/// Returns `None` if either scale is invalid or non-positive.
pub fn delta_scale(prev: f64, next: f64) -> Option<f32> {
    if !prev.is_finite() || !next.is_finite() || prev <= 0.0 || next <= 0.0 {
        return None;
    }
    let ratio = (next / prev) as f32;
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    Some(ratio.clamp(0.5, 2.0))
}

/// Platform abstraction for native trackpad pinch-to-zoom gestures that `iced_winit` 0.14
/// does not forward as `iced::Event` values.
pub trait GesturePlatform: Send + Sync {
    /// Attach native pinch-to-zoom tracking to a window.
    ///
    /// Returns a stream receiver on the first successful attachment (for single-thread backends
    /// serving all windows) or per window; subsequent attachments may return `None` while still
    /// emitting events for `window_id` over the existing stream.
    fn attach_window(
        &self,
        window_id: window::Id,
        display: RawDisplayHandle,
        window: RawWindowHandle,
    ) -> Option<mpsc::UnboundedReceiver<PinchZoomEvent>>;

    /// Unregister a window when it closes so OS handles/surfaces are released.
    fn detach_window(&self, window_id: window::Id);
}

/// No-op implementation for hermetic E2E tests and headless screenshot generation.
pub struct NoopGesturePlatform;

impl GesturePlatform for NoopGesturePlatform {
    fn attach_window(
        &self,
        _window_id: window::Id,
        _display: RawDisplayHandle,
        _window: RawWindowHandle,
    ) -> Option<mpsc::UnboundedReceiver<PinchZoomEvent>> {
        None
    }

    fn detach_window(&self, _window_id: window::Id) {}
}

/// Production platform gesture implementation.
pub struct SystemGesturePlatform {
    #[cfg(target_os = "linux")]
    wayland: std::sync::Mutex<Option<wayland::WaylandGestureBridge>>,
    #[cfg(target_os = "linux")]
    x11: std::sync::Mutex<Option<x11::X11GestureBridge>>,
    #[cfg(target_os = "macos")]
    macos: std::sync::Mutex<Option<macos::MacosGestureBridge>>,
    #[cfg(windows)]
    windows: std::sync::Mutex<Option<windows::WindowsGestureBridge>>,
}

impl SystemGesturePlatform {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            wayland: std::sync::Mutex::new(None),
            #[cfg(target_os = "linux")]
            x11: std::sync::Mutex::new(None),
            #[cfg(target_os = "macos")]
            macos: std::sync::Mutex::new(None),
            #[cfg(windows)]
            windows: std::sync::Mutex::new(None),
        }
    }
}

impl Default for SystemGesturePlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl GesturePlatform for SystemGesturePlatform {
    fn attach_window(
        &self,
        window_id: window::Id,
        display: RawDisplayHandle,
        window: RawWindowHandle,
    ) -> Option<mpsc::UnboundedReceiver<PinchZoomEvent>> {
        #[cfg(target_os = "linux")]
        {
            match (display, window) {
                (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) => {
                    let mut slot = self.wayland.lock().ok()?;
                    if let Some(bridge) = slot.as_ref() {
                        bridge.register_surface(window_id, w.surface.as_ptr());
                        return None;
                    }
                    match wayland::WaylandGestureBridge::attach(
                        d.display.as_ptr(),
                        window_id,
                        w.surface.as_ptr(),
                    ) {
                        Ok((bridge, rx)) => {
                            *slot = Some(bridge);
                            Some(rx)
                        }
                        Err(err) => {
                            eprintln!("Warning: Wayland pinch gestures unavailable: {err}");
                            None
                        }
                    }
                }
                (RawDisplayHandle::Xlib(_), RawWindowHandle::Xlib(w)) => {
                    let mut slot = self.x11.lock().ok()?;
                    if let Some(bridge) = slot.as_ref() {
                        bridge.register_window(window_id, w.window as u32);
                        return None;
                    }
                    match x11::X11GestureBridge::attach(window_id, w.window as u32) {
                        Ok((bridge, rx)) => {
                            *slot = Some(bridge);
                            Some(rx)
                        }
                        Err(err) => {
                            eprintln!("Warning: X11 pinch gestures unavailable: {err}");
                            None
                        }
                    }
                }
                (RawDisplayHandle::Xcb(_), RawWindowHandle::Xcb(w)) => {
                    let mut slot = self.x11.lock().ok()?;
                    if let Some(bridge) = slot.as_ref() {
                        bridge.register_window(window_id, w.window.get());
                        return None;
                    }
                    match x11::X11GestureBridge::attach(window_id, w.window.get()) {
                        Ok((bridge, rx)) => {
                            *slot = Some(bridge);
                            Some(rx)
                        }
                        Err(err) => {
                            eprintln!("Warning: X11 pinch gestures unavailable: {err}");
                            None
                        }
                    }
                }
                _ => None,
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = display;
            if let RawWindowHandle::AppKit(w) = window {
                let mut slot = self.macos.lock().ok()?;
                if let Some(bridge) = slot.as_ref() {
                    bridge.register_view(window_id, w.ns_view.as_ptr() as usize);
                    return None;
                }
                match macos::MacosGestureBridge::attach(window_id, w.ns_view.as_ptr() as usize) {
                    Ok((bridge, rx)) => {
                        *slot = Some(bridge);
                        return Some(rx);
                    }
                    Err(err) => {
                        eprintln!("Warning: macOS pinch gestures unavailable: {err}");
                        return None;
                    }
                }
            }
            None
        }
        #[cfg(windows)]
        {
            let _ = display;
            if let RawWindowHandle::Win32(w) = window {
                let mut slot = self.windows.lock().ok()?;
                if let Some(bridge) = slot.as_ref() {
                    bridge.register_hwnd(window_id, w.hwnd.get() as isize);
                    return None;
                }
                match windows::WindowsGestureBridge::attach(window_id, w.hwnd.get() as isize) {
                    Ok((bridge, rx)) => {
                        *slot = Some(bridge);
                        return Some(rx);
                    }
                    Err(err) => {
                        eprintln!("Warning: Windows pinch gestures unavailable: {err}");
                        return None;
                    }
                }
            }
            None
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            let _ = (window_id, display, window);
            None
        }
    }

    fn detach_window(&self, window_id: window::Id) {
        #[cfg(target_os = "linux")]
        {
            if let Ok(slot) = self.wayland.lock()
                && let Some(bridge) = slot.as_ref()
            {
                bridge.unregister_window(window_id);
            }
            if let Ok(slot) = self.x11.lock()
                && let Some(bridge) = slot.as_ref()
            {
                bridge.unregister_window(window_id);
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Ok(slot) = self.macos.lock()
                && let Some(bridge) = slot.as_ref()
            {
                bridge.unregister_window(window_id);
            }
        }
        #[cfg(windows)]
        {
            if let Ok(slot) = self.windows.lock()
                && let Some(bridge) = slot.as_ref()
            {
                bridge.unregister_window(window_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_scale_handles_valid_and_invalid_inputs() {
        assert_eq!(delta_scale(0.0, 1.0), None);
        assert_eq!(delta_scale(1.0, 0.0), None);
        assert_eq!(delta_scale(f64::NAN, 1.0), None);
        assert_eq!(delta_scale(1.0, f64::INFINITY), None);
        assert_eq!(delta_scale(-1.0, 1.0), None);

        let up = delta_scale(1.0, 1.2).unwrap();
        assert!((up - 1.2).abs() < 1e-5);
        let down = delta_scale(1.2, 1.0).unwrap();
        assert!((down - (1.0 / 1.2)).abs() < 1e-5);
        assert_eq!(delta_scale(1.0, 10.0), Some(2.0));
        assert_eq!(delta_scale(10.0, 1.0), Some(0.5));
    }

    #[test]
    fn noop_gesture_platform_returns_none() {
        let p = NoopGesturePlatform;
        p.detach_window(window::Id::unique());
    }
}
