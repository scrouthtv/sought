use iced::futures::channel::oneshot;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
pub use sought_apps::{LaunchContext, LaunchOutcome};
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "macos")]
mod macos;

/// Platform abstraction for forwarding foreground-activation hints when launching
/// external applications (so already-running apps come to the foreground instead of
/// opening silently in the background).
pub trait LaunchActivation: Send + Sync {
    /// Attach platform hooks to the main window (Wayland queue, X11 window ID, Windows HWND).
    fn attach_window(&self, display: RawDisplayHandle, window: RawWindowHandle);

    /// Prepare a [`LaunchContext`] before closing any secondary dialog or dispatching
    /// work to a background thread.
    ///
    /// - On **Windows**, grants `AllowSetForegroundWindow(ASFW_ANY)` immediately while
    ///   `sought` is still foreground.
    /// - On **Linux Wayland**, requests an `xdg_activation_v1` token asynchronously on
    ///   the dedicated activation thread using the most recent user-input serial/surface.
    /// - Never blocks the UI thread.
    fn prepare_launch_context(&self) -> oneshot::Receiver<LaunchContext>;

    /// Complete any context lookup that performs blocking OS/socket I/O (e.g. X11
    /// timestamp retrieval). Always called on a `spawn_blocking` worker thread.
    fn finalize_in_worker(&self, ctx: &mut LaunchContext) {
        let _ = ctx;
    }

    /// Perform any post-launch activation that must run on the main UI thread
    /// (e.g. macOS 14+ cooperative `yieldActivationToApplication:`).
    fn activate_after_launch(&self, outcome: &LaunchOutcome) {
        let _ = outcome;
    }
}

/// Immediate resolved `oneshot::Receiver` helper.
pub fn ready_context(ctx: LaunchContext) -> oneshot::Receiver<LaunchContext> {
    let (tx, rx) = oneshot::channel();
    let _ = tx.send(ctx);
    rx
}

/// No-op implementation for headless E2E tests and screenshot generation.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopLaunchActivation;

impl LaunchActivation for NoopLaunchActivation {
    fn attach_window(&self, _display: RawDisplayHandle, _window: RawWindowHandle) {}

    fn prepare_launch_context(&self) -> oneshot::Receiver<LaunchContext> {
        ready_context(LaunchContext::default())
    }
}

/// Configurable mock [`LaunchActivation`] for hermetic E2E tests.
#[derive(Debug, Clone, Default)]
pub struct MockLaunchActivation {
    inner: Arc<Mutex<MockLaunchActivationInner>>,
}

#[derive(Debug, Default)]
struct MockLaunchActivationInner {
    next_context: LaunchContext,
    prepare_count: usize,
    activated_outcomes: Vec<LaunchOutcome>,
}

impl MockLaunchActivation {
    pub fn new(ctx: LaunchContext) -> Self {
        Self {
            inner: Arc::new(Mutex::new(MockLaunchActivationInner {
                next_context: ctx,
                prepare_count: 0,
                activated_outcomes: Vec::new(),
            })),
        }
    }

    pub fn prepare_count(&self) -> usize {
        self.inner.lock().unwrap().prepare_count
    }

    pub fn activated_outcomes(&self) -> Vec<LaunchOutcome> {
        self.inner.lock().unwrap().activated_outcomes.clone()
    }
}

impl LaunchActivation for MockLaunchActivation {
    fn attach_window(&self, _display: RawDisplayHandle, _window: RawWindowHandle) {}

    fn prepare_launch_context(&self) -> oneshot::Receiver<LaunchContext> {
        let mut guard = self.inner.lock().unwrap();
        guard.prepare_count += 1;
        ready_context(guard.next_context.clone())
    }

    fn activate_after_launch(&self, outcome: &LaunchOutcome) {
        self.inner
            .lock()
            .unwrap()
            .activated_outcomes
            .push(outcome.clone());
    }
}

/// Production platform activation bridge.
#[derive(Default)]
pub struct SystemLaunchActivation {
    #[cfg(target_os = "linux")]
    wayland: Mutex<Option<wayland::WaylandActivationBridge>>,
    #[cfg(target_os = "linux")]
    x11_window: std::sync::atomic::AtomicU32,
    #[cfg(windows)]
    owner_hwnd: std::sync::atomic::AtomicIsize,
}

impl SystemLaunchActivation {
    pub fn new() -> Self {
        Self::default()
    }
}

impl LaunchActivation for SystemLaunchActivation {
    fn attach_window(&self, display: RawDisplayHandle, window: RawWindowHandle) {
        #[cfg(target_os = "linux")]
        match (display, window) {
            (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(_)) => {
                match wayland::WaylandActivationBridge::attach(d.display.as_ptr()) {
                    Ok(bridge) => {
                        *self.wayland.lock().unwrap() = Some(bridge);
                    }
                    Err(err) => {
                        eprintln!("Warning: Wayland activation bridge unavailable: {err}");
                    }
                }
            }
            (_, RawWindowHandle::Xlib(x)) => {
                if let Ok(win) = u32::try_from(x.window) {
                    self.x11_window
                        .store(win, std::sync::atomic::Ordering::Release);
                }
            }
            (_, RawWindowHandle::Xcb(x)) => {
                self.x11_window
                    .store(x.window.get(), std::sync::atomic::Ordering::Release);
            }
            _ => {}
        }

        #[cfg(windows)]
        {
            let _ = display;
            if let RawWindowHandle::Win32(win32) = window {
                self.owner_hwnd
                    .store(win32.hwnd.get(), std::sync::atomic::Ordering::Release);
            }
        }

        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = (display, window);
        }
    }

    fn prepare_launch_context(&self) -> oneshot::Receiver<LaunchContext> {
        #[cfg(target_os = "linux")]
        {
            if let Some(bridge) = self.wayland.lock().unwrap().clone() {
                return bridge.request_token();
            }
            ready_context(LaunchContext::default())
        }

        #[cfg(windows)]
        {
            let hwnd = self.owner_hwnd.load(std::sync::atomic::Ordering::Acquire);
            windows::prepare_foreground_handoff();
            ready_context(LaunchContext {
                owner_hwnd: (hwnd != 0).then_some(hwnd),
                ..LaunchContext::default()
            })
        }

        #[cfg(not(any(target_os = "linux", windows)))]
        {
            ready_context(LaunchContext::default())
        }
    }

    fn finalize_in_worker(&self, ctx: &mut LaunchContext) {
        #[cfg(target_os = "linux")]
        {
            let is_wayland = self.wayland.lock().unwrap().is_some();
            if !is_wayland && ctx.startup_id.is_none() {
                let win = self.x11_window.load(std::sync::atomic::Ordering::Acquire);
                let win_opt = (win != 0).then_some(win);
                ctx.startup_id = x11::build_desktop_startup_id(win_opt);
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = ctx;
        }
    }

    fn activate_after_launch(&self, outcome: &LaunchOutcome) {
        #[cfg(target_os = "macos")]
        macos::activate_after_launch(outcome);
        #[cfg(not(target_os = "macos"))]
        let _ = outcome;
    }
}
