//! Cross-platform application discovery, launching, and default-app association.
//!
//! Zero GUI dependencies. All OS-specific code is gated behind `#[cfg(...)]` and
//! injected into `sought-ui` through the [`AppRegistry`] trait so tests can run
//! hermetically with [`MockAppRegistry`].

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod mimeapps;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Platform-specific descriptor for locating an application's native icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppIconSource {
    /// Linux Freedesktop icon name (e.g. `"org.kde.kate"`) or absolute file path.
    NameOrPath(String),
    /// Windows icon resource path and index.
    WindowsResource { path: PathBuf, index: i32 },
    /// macOS `.app` bundle path (extracted via `NSWorkspace::iconForFile`).
    BundlePath(PathBuf),
}

/// Discovered desktop application metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    /// Stable OS identifier: `.desktop` ID on Linux, executable/handler path on Windows, `.app` path on macOS.
    pub id: String,
    /// Human-readable application name.
    pub name: String,
    /// Optional short subtitle or command hint (e.g. executable basename).
    pub command_hint: Option<String>,
    /// Platform icon lookup descriptor.
    pub icon: Option<AppIconSource>,
    /// True if this app is currently the OS default for the queried file.
    pub is_default: bool,
    /// True if this app is recommended/associated for the queried file type.
    pub is_recommended: bool,
}

/// Whether the host platform allows programmatic OS-wide default-app updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultAppSupport {
    /// OS allows programmatic default-app updates (Linux, macOS 12+).
    Direct,
    /// OS restricts programmatic overrides; launch the native OS chooser instead (Windows 10/11).
    SystemChooser,
    /// Platform does not support changing defaults.
    Unsupported,
}

/// Optional platform-specific foreground-activation hints passed from the UI layer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchContext {
    /// Wayland `xdg_activation_v1` token (Linux Wayland).
    pub activation_token: Option<String>,
    /// X11 Freedesktop Startup Notification ID with `_TIME<ts>` suffix (Linux X11).
    pub startup_id: Option<String>,
    /// Native owner window handle (`HWND` on Windows).
    pub owner_hwnd: Option<isize>,
}

/// Metadata returned after launching an external application.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOutcome {
    /// Target application PID reported by the OS (used on macOS for main-thread cooperative activation).
    pub target_pid: Option<i32>,
}

/// Trait for discovering applications, launching files with them, and managing
/// OS-wide default file associations.
pub trait AppRegistry: Send + Sync {
    fn default_app_support(&self) -> DefaultAppSupport;

    /// Fast lookup of recommended applications for a local file (default app first).
    fn apps_for_file(&self, path: &Path, mime_type: Option<&str>) -> Vec<AppInfo>;

    /// Full list of installed GUI applications (for the "Open With" dialog).
    fn all_apps(&self) -> Vec<AppInfo>;

    /// Launch `path` using a discovered application `app_id`, forwarding platform activation hints.
    fn launch_app(
        &self,
        app_id: &str,
        path: &Path,
        ctx: &LaunchContext,
    ) -> Result<LaunchOutcome, String>;

    /// Set `app_id` as the OS-wide default application for `path`'s type.
    fn set_default_app(
        &self,
        app_id: &str,
        path: &Path,
        mime_type: Option<&str>,
    ) -> Result<(), String>;

    /// Open the OS-native "Open with" / default-app chooser (used on Windows).
    /// `owner_hwnd` is an optional native parent window handle (`HWND` on Windows)
    /// so the chooser stays modal above the calling window.
    fn open_system_default_chooser(
        &self,
        path: &Path,
        owner_hwnd: Option<isize>,
    ) -> Result<(), String>;
}

/// Open a local file or URI with the platform's default application, forwarding
/// optional foreground-activation hints.
pub fn open_default_with_context(path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    #[cfg(target_os = "linux")]
    {
        linux::open_default(path, ctx)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        macos::open_default(path)
    }
    #[cfg(windows)]
    {
        windows::open_default(path, ctx)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = ctx;
        open::that_detached(path)
            .map(|()| LaunchOutcome::default())
            .map_err(|err| format!("Cannot view '{}': {err}", path.display()))
    }
}

/// Open a local file or URI with the platform's default application.
pub fn open_default(path: &Path) -> Result<(), String> {
    open_default_with_context(path, &LaunchContext::default()).map(|_| ())
}

/// Production [`AppRegistry`] backed by the host operating system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemAppRegistry;

impl AppRegistry for SystemAppRegistry {
    fn default_app_support(&self) -> DefaultAppSupport {
        #[cfg(target_os = "linux")]
        {
            DefaultAppSupport::Direct
        }
        #[cfg(windows)]
        {
            DefaultAppSupport::SystemChooser
        }
        #[cfg(target_os = "macos")]
        {
            DefaultAppSupport::Direct
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            DefaultAppSupport::Unsupported
        }
    }

    fn apps_for_file(&self, path: &Path, mime_type: Option<&str>) -> Vec<AppInfo> {
        #[cfg(target_os = "linux")]
        {
            linux::apps_for_file(path, mime_type)
        }
        #[cfg(windows)]
        {
            let _ = mime_type;
            windows::apps_for_file(path)
        }
        #[cfg(target_os = "macos")]
        {
            let _ = mime_type;
            macos::apps_for_file(path)
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            let _ = (path, mime_type);
            Vec::new()
        }
    }

    fn all_apps(&self) -> Vec<AppInfo> {
        #[cfg(target_os = "linux")]
        {
            linux::all_apps()
        }
        #[cfg(windows)]
        {
            windows::all_apps()
        }
        #[cfg(target_os = "macos")]
        {
            macos::all_apps()
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            Vec::new()
        }
    }

    fn launch_app(
        &self,
        app_id: &str,
        path: &Path,
        ctx: &LaunchContext,
    ) -> Result<LaunchOutcome, String> {
        #[cfg(target_os = "linux")]
        {
            linux::launch_app(app_id, path, ctx)
        }
        #[cfg(windows)]
        {
            windows::launch_app(app_id, path, ctx)
        }
        #[cfg(target_os = "macos")]
        {
            let _ = ctx;
            macos::launch_app(app_id, path)
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            let _ = (app_id, path, ctx);
            Err("Launching applications by ID is not supported on this platform".to_string())
        }
    }

    fn set_default_app(
        &self,
        app_id: &str,
        path: &Path,
        mime_type: Option<&str>,
    ) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            linux::set_default_app(app_id, path, mime_type)
        }
        #[cfg(windows)]
        {
            let _ = (app_id, path, mime_type);
            Err("Windows requires using the system chooser to change default apps".to_string())
        }
        #[cfg(target_os = "macos")]
        {
            let _ = mime_type;
            macos::set_default_app(app_id, path)
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        {
            let _ = (app_id, path, mime_type);
            Err("Setting default applications is not supported on this platform".to_string())
        }
    }

    fn open_system_default_chooser(
        &self,
        path: &Path,
        owner_hwnd: Option<isize>,
    ) -> Result<(), String> {
        #[cfg(windows)]
        {
            windows::open_system_default_chooser(path, owner_hwnd)
        }
        #[cfg(not(windows))]
        {
            let _ = (path, owner_hwnd);
            Err("System default chooser is only used on Windows".to_string())
        }
    }
}

/// Recorded operation captured by [`MockAppRegistry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppRegistryEvent {
    LaunchApp {
        app_id: String,
        path: PathBuf,
        launch_context: LaunchContext,
    },
    SetDefaultApp {
        app_id: String,
        path: PathBuf,
        mime_type: Option<String>,
    },
    OpenSystemChooser {
        path: PathBuf,
    },
}

#[derive(Debug, Clone)]
struct MockAppRegistryInner {
    support: DefaultAppSupport,
    recommended: Vec<AppInfo>,
    all: Vec<AppInfo>,
    events: Vec<AppRegistryEvent>,
    next_default_error: Option<String>,
}

/// In-memory [`AppRegistry`] for hermetic tests and screenshot generation.
#[derive(Debug, Clone)]
pub struct MockAppRegistry {
    inner: Arc<Mutex<MockAppRegistryInner>>,
}

impl Default for MockAppRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl MockAppRegistry {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(MockAppRegistryInner {
                support: DefaultAppSupport::Direct,
                recommended: Vec::new(),
                all: Vec::new(),
                events: Vec::new(),
                next_default_error: None,
            })),
        }
    }

    pub fn with_default_support(self, support: DefaultAppSupport) -> Self {
        self.inner.lock().unwrap().support = support;
        self
    }

    pub fn with_recommended_apps(self, apps: Vec<AppInfo>) -> Self {
        self.inner.lock().unwrap().recommended = apps;
        self
    }

    pub fn with_all_apps(self, apps: Vec<AppInfo>) -> Self {
        self.inner.lock().unwrap().all = apps;
        self
    }

    pub fn set_recommended_apps(&self, apps: Vec<AppInfo>) {
        self.inner.lock().unwrap().recommended = apps;
    }

    pub fn set_all_apps(&self, apps: Vec<AppInfo>) {
        self.inner.lock().unwrap().all = apps;
    }

    pub fn events(&self) -> Vec<AppRegistryEvent> {
        self.inner.lock().unwrap().events.clone()
    }

    pub fn take_events(&self) -> Vec<AppRegistryEvent> {
        std::mem::take(&mut self.inner.lock().unwrap().events)
    }

    /// Configure an error to be returned by the next [`AppRegistry::set_default_app`] call.
    pub fn set_next_default_error(&self, err: impl Into<String>) {
        self.inner.lock().unwrap().next_default_error = Some(err.into());
    }
}

impl AppRegistry for MockAppRegistry {
    fn default_app_support(&self) -> DefaultAppSupport {
        self.inner.lock().unwrap().support
    }

    fn apps_for_file(&self, _path: &Path, _mime_type: Option<&str>) -> Vec<AppInfo> {
        self.inner.lock().unwrap().recommended.clone()
    }

    fn all_apps(&self) -> Vec<AppInfo> {
        let guard = self.inner.lock().unwrap();
        if guard.all.is_empty() {
            guard.recommended.clone()
        } else {
            guard.all.clone()
        }
    }

    fn launch_app(
        &self,
        app_id: &str,
        path: &Path,
        ctx: &LaunchContext,
    ) -> Result<LaunchOutcome, String> {
        self.inner
            .lock()
            .unwrap()
            .events
            .push(AppRegistryEvent::LaunchApp {
                app_id: app_id.to_string(),
                path: path.to_path_buf(),
                launch_context: ctx.clone(),
            });
        Ok(LaunchOutcome::default())
    }

    fn set_default_app(
        &self,
        app_id: &str,
        path: &Path,
        mime_type: Option<&str>,
    ) -> Result<(), String> {
        let mut guard = self.inner.lock().unwrap();
        guard.events.push(AppRegistryEvent::SetDefaultApp {
            app_id: app_id.to_string(),
            path: path.to_path_buf(),
            mime_type: mime_type.map(ToOwned::to_owned),
        });
        if let Some(err) = guard.next_default_error.take() {
            return Err(err);
        }
        Ok(())
    }

    fn open_system_default_chooser(
        &self,
        path: &Path,
        _owner_hwnd: Option<isize>,
    ) -> Result<(), String> {
        self.inner
            .lock()
            .unwrap()
            .events
            .push(AppRegistryEvent::OpenSystemChooser {
                path: path.to_path_buf(),
            });
        Ok(())
    }
}
