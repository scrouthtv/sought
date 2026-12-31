use iced::widget::{image, svg};
use iced::Element;
use sought_fs::{icon_candidates_for_mime, EntryKind, FileEntry};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

const FALLBACK_FOLDER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#3daee9"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/></svg>"##;
const FALLBACK_PARENT_LIGHT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#4b5563" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5V20"/></svg>"##;
const FALLBACK_PARENT_DARK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#d1d5db" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5V20"/></svg>"##;
const FALLBACK_FILE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9ca3af" stroke-width="1.8" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/></svg>"##;
const FALLBACK_SYMLINK_BADGE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="1" y="1" width="14" height="14" rx="3" fill="#232629" stroke="#3daee9" stroke-width="1.5"/><path d="M5 11L11 5M6.5 5H11v4.5" fill="none" stroke="#ffffff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const FALLBACK_RELOAD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#7f8c8d" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg>"##;
const FALLBACK_DRIVE_HOME_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#3daee9" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5L12 3l9 7.5"/><path d="M5 9.5V20h5v-6h4v6h5V9.5"/></svg>"##;
const FALLBACK_DRIVE_INTERNAL_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#7f8c8d" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2"/><line x1="3" y1="14" x2="21" y2="14"/><circle cx="7" cy="16.5" r="0.8" fill="#7f8c8d"/></svg>"##;
const FALLBACK_DRIVE_REMOVABLE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#2ecc71" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="7" y="9" width="10" height="12" rx="2"/><path d="M9 9V4h6v5"/><line x1="11" y1="6.5" x2="11" y2="6.6"/><line x1="13" y1="6.5" x2="13" y2="6.6"/></svg>"##;
const FALLBACK_DRIVE_OPTICAL_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9ca3af" stroke-width="2"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/></svg>"##;
const FALLBACK_DRIVE_NETWORK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#3daee9" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="3" width="14" height="7" rx="1.5"/><path d="M12 10v6"/><path d="M4 16h16"/><circle cx="12" cy="19" r="2"/></svg>"##;
pub const APP_ICON_SVG: &[u8] = include_bytes!("../../../docs/sought.svg");
pub const APP_ICON_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sought.png"));

#[derive(Clone)]
pub enum IconHandle {
    Svg(svg::Handle),
    #[allow(dead_code)]
    Rgba(image::Handle),
}

impl fmt::Debug for IconHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Svg(_) => f.write_str("IconHandle::Svg(..)"),
            Self::Rgba(_) => f.write_str("IconHandle::Rgba(..)"),
        }
    }
}

/// Maximum number of per-path platform icon handles retained in [`IconSet::path_cache`].
pub const MAX_PATH_CACHE_ENTRIES: usize = 2048;

/// Standard Freedesktop SVG icon size buckets available in common Linux themes (Breeze, Adwaita, Papirus).
pub const LINUX_ICON_BUCKETS: &[u16] = &[16, 22, 24, 32, 48, 64];
/// Windows Shell icon size buckets (`SHGFI_LARGEICON`, `SHIL_EXTRALARGE`, `SHIL_JUMBO`).
#[allow(dead_code)]
pub const WINDOWS_ICON_BUCKETS: &[u16] = &[32, 48, 256];
/// macOS `NSWorkspace` raster supersampling buckets (multi-rep `.icns`).
#[allow(dead_code)]
pub const MACOS_ICON_BUCKETS: &[u16] = &[32, 64, 128, 256];

/// Choose the smallest size in `available` that is `>= desired_px`,
/// falling back to the largest available bucket if `desired_px` exceeds all of them.
pub fn next_icon_bucket(desired_px: u16, available: &[u16]) -> u16 {
    available
        .iter()
        .copied()
        .find(|&s| s >= desired_px)
        .or_else(|| available.last().copied())
        .unwrap_or(desired_px)
}

/// Platform-specific lookup bucket for a rendered logical icon size.
///
/// - **Linux**: selects the next larger SVG theme bucket for the logical size.
/// - **Windows / macOS**: targets `2×` HiDPI supersampling from the highest available raster buckets.
pub fn platform_icon_bucket(logical_px: u16) -> u16 {
    #[cfg(target_os = "linux")]
    {
        next_icon_bucket(logical_px, LINUX_ICON_BUCKETS)
    }
    #[cfg(windows)]
    {
        next_icon_bucket(logical_px.saturating_mul(2), WINDOWS_ICON_BUCKETS)
    }
    #[cfg(target_os = "macos")]
    {
        next_icon_bucket(logical_px.saturating_mul(2), MACOS_ICON_BUCKETS)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        next_icon_bucket(logical_px, LINUX_ICON_BUCKETS)
    }
}

/// Newly resolved icon handles produced by [`IconResolver`] on a background thread
/// and merged into [`IconSet`] on the UI thread.
#[derive(Debug, Clone, Default)]
pub struct ResolvedIcons {
    pub mime_icons: Vec<(String, IconHandle)>,
    pub path_icons: Vec<(PathBuf, IconHandle)>,
    pub icon_names: Vec<((usize, String), Option<IconHandle>)>,
}

impl ResolvedIcons {
    pub(crate) fn is_empty(&self) -> bool {
        self.mime_icons.is_empty() && self.path_icons.is_empty() && self.icon_names.is_empty()
    }
}

/// Optional icon lookup callback used by offline/mock [`IconSet`] instances (tests & screenshots).
pub type IconFallbackFn = fn(&[String]) -> Option<&'static [u8]>;

/// Thread-safe snapshot of [`IconSet`] lookup state used to resolve OS icons off the UI thread.
#[derive(Clone)]
pub struct IconResolver {
    file_fallback: IconHandle,
    themes: Vec<String>,
    icon_size: u16,
    known_mimes: HashSet<String>,
    #[allow(dead_code)]
    known_paths: HashSet<PathBuf>,
    icon_name_cache: HashMap<(usize, String), Option<IconHandle>>,
    offline: bool,
    offline_lookup: Option<IconFallbackFn>,
}

impl IconResolver {
    /// Resolve icons for newly discovered MIME types off the UI thread.
    pub fn resolve_mimes(&mut self, mimes: &[String]) -> ResolvedIcons {
        let mut out = ResolvedIcons::default();
        if mimes.iter().all(|mime| self.known_mimes.contains(mime)) {
            return out;
        }
        let initial_name_keys: HashSet<(usize, String)> =
            self.icon_name_cache.keys().cloned().collect();

        for mime in mimes {
            if self.known_mimes.contains(mime) {
                continue;
            }
            let candidates = icon_candidates_for_mime(mime);
            let handle = if self.offline {
                resolve_offline_candidates(&candidates, self.offline_lookup)
                    .unwrap_or_else(|| self.file_fallback.clone())
            } else {
                resolve_candidates(
                    &candidates,
                    &self.themes,
                    self.icon_size,
                    &mut self.icon_name_cache,
                )
                .unwrap_or_else(|| self.file_fallback.clone())
            };
            self.known_mimes.insert(mime.clone());
            out.mime_icons.push((mime.clone(), handle));
        }

        for (k, v) in &self.icon_name_cache {
            if !initial_name_keys.contains(k) {
                out.icon_names.push((k.clone(), v.clone()));
            }
        }

        out
    }

    /// Resolve 16 px native icons for discovered applications off the UI thread.
    pub fn resolve_app_icons(
        &mut self,
        apps: &[sought_apps::AppInfo],
    ) -> HashMap<String, IconHandle> {
        let mut out = HashMap::new();
        if self.offline {
            for app in apps {
                let handle = match &app.icon {
                    Some(sought_apps::AppIconSource::NameOrPath(spec)) => {
                        let candidates = vec![spec.to_lowercase()];
                        resolve_offline_candidates(&candidates, self.offline_lookup)
                    }
                    _ => None,
                }
                .unwrap_or_else(|| self.file_fallback.clone());
                out.insert(app.id.clone(), handle);
            }
            return out;
        }

        #[cfg(target_os = "linux")]
        {
            for app in apps {
                let handle = match &app.icon {
                    Some(sought_apps::AppIconSource::NameOrPath(spec)) => {
                        resolve_linux_app_icon(spec, &self.themes, 24)
                    }
                    _ => None,
                };
                if let Some(h) = handle {
                    out.insert(app.id.clone(), h);
                }
            }
        }

        #[cfg(windows)]
        {
            for app in apps {
                if let Some(sought_apps::AppIconSource::WindowsResource { path, index }) =
                    &app.icon
                    && let Some(h) = crate::icons_win::extract_resource_icon(path, *index, 32)
                {
                    out.insert(app.id.clone(), IconHandle::Rgba(h));
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            let mut ids = Vec::new();
            let mut paths = Vec::new();
            for app in apps {
                if let Some(sought_apps::AppIconSource::BundlePath(path)) = &app.icon {
                    ids.push(app.id.clone());
                    paths.push(path.clone());
                }
            }
            for (id, handle_opt) in
                ids.into_iter()
                    .zip(crate::icons_mac::extract_nsworkspace_icons_batch(paths, 32))
            {
                if let Some(h) = handle_opt {
                    out.insert(id, IconHandle::Rgba(h));
                }
            }
        }

        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        let _ = apps;

        out
    }

    /// Resolve per-path / extension platform icons (Windows/macOS) off the UI thread.
    pub fn resolve_platform_entries(
        &mut self,
        entries: &[FileEntry],
        fs: &dyn sought_fs::FileSystem,
    ) -> ResolvedIcons {
        #[allow(unused_mut)]
        let mut out = ResolvedIcons::default();
        if self.offline {
            return out;
        }

        #[cfg(windows)]
        for entry in entries {
            if entry.kind == EntryKind::Parent {
                continue;
            }
            let Some(local_path) = fs.local_path(&entry.path) else {
                continue;
            };
            if platform_icon_is_per_path(entry) {
                if self.known_paths.insert(entry.path.clone())
                    && let Some(handle) =
                        crate::icons_win::extract_shell_icon(&local_path, self.icon_size)
                {
                    out.path_icons
                        .push((entry.path.clone(), IconHandle::Rgba(handle)));
                }
                continue;
            }
            let ext_key = platform_extension_key(entry);
            if self.known_mimes.insert(ext_key.clone())
                && let Some(handle) =
                    crate::icons_win::extract_shell_icon(&local_path, self.icon_size)
            {
                out.mime_icons.push((ext_key, IconHandle::Rgba(handle)));
            }
        }

        #[cfg(target_os = "macos")]
        {
            enum MacIconSlot {
                Path(PathBuf),
                Ext(String),
            }
            let mut slots = Vec::new();
            let mut local_paths = Vec::new();
            for entry in entries {
                if entry.kind == EntryKind::Parent {
                    continue;
                }
                let Some(local_path) = fs.local_path(&entry.path) else {
                    continue;
                };
                if platform_icon_is_per_path(entry) {
                    if self.known_paths.insert(entry.path.clone()) {
                        slots.push(MacIconSlot::Path(entry.path.clone()));
                        local_paths.push(local_path);
                    }
                    continue;
                }
                let ext_key = platform_extension_key(entry);
                if self.known_mimes.insert(ext_key.clone()) {
                    slots.push(MacIconSlot::Ext(ext_key));
                    local_paths.push(local_path);
                }
            }
            for (slot, handle_opt) in slots.into_iter().zip(
                crate::icons_mac::extract_nsworkspace_icons_batch(local_paths, self.icon_size),
            ) {
                if let Some(handle) = handle_opt {
                    match slot {
                        MacIconSlot::Path(path) => {
                            out.path_icons.push((path, IconHandle::Rgba(handle)));
                        }
                        MacIconSlot::Ext(ext_key) => {
                            out.mime_icons.push((ext_key, IconHandle::Rgba(handle)));
                        }
                    }
                }
            }
        }

        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = (entries, fs);

        out
    }
}

impl IconHandle {
    pub fn view<'a, M: 'a>(&self, size: f32) -> Element<'a, M> {
        match self {
            Self::Svg(handle) => svg(handle.clone()).width(size).height(size).into(),
            Self::Rgba(handle) => image(handle.clone()).width(size).height(size).into(),
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn platform_icon_is_per_path(entry: &FileEntry) -> bool {
    #[cfg(windows)]
    let special = ["exe", "ico", "lnk", "cur"];
    #[cfg(target_os = "macos")]
    let special = ["app"];

    entry.kind.is_dir_like()
        || special
            .iter()
            .any(|ext| entry.ext.eq_ignore_ascii_case(ext))
}

#[cfg(any(windows, target_os = "macos"))]
fn platform_extension_key(entry: &FileEntry) -> String {
    #[cfg(windows)]
    let prefix = "win-ext";
    #[cfg(target_os = "macos")]
    let prefix = "mac-ext";

    format!("{prefix}:{}", entry.ext.to_lowercase())
}

#[derive(Debug, Clone)]
struct CachedPathIcon {
    handle: IconHandle,
    last_used: u64,
}

#[derive(Debug, Clone)]
pub struct IconSet {
    pub app_icon: IconHandle,
    pub folder: IconHandle,
    pub parent: IconHandle,
    pub file: IconHandle,
    pub symlink_badge: IconHandle,
    pub reload: IconHandle,
    drive_home: IconHandle,
    drive_internal: IconHandle,
    drive_removable: IconHandle,
    drive_optical: IconHandle,
    drive_network: IconHandle,
    #[allow(dead_code)]
    themes: Vec<String>,
    preferred_theme: Option<String>,
    is_dark: bool,
    icon_size: u16,
    special_dirs: HashMap<PathBuf, IconHandle>,
    mime_cache: HashMap<String, IconHandle>,
    icon_name_cache: HashMap<(usize, String), Option<IconHandle>>,
    #[allow(dead_code)]
    path_cache: HashMap<PathBuf, CachedPathIcon>,
    path_cache_clock: u64,
    offline: bool,
    offline_lookup: Option<IconFallbackFn>,
}

impl IconSet {
    /// Load icons exclusively from compiled-in inline SVG fallbacks, never reading from
    /// the local OS filesystem or invoking platform shell icon APIs.
    pub fn embedded(is_dark: bool) -> Self {
        Self::embedded_internal(is_dark, None)
    }

    /// Load icons exclusively from compiled-in inline SVG fallbacks plus an optional
    /// mock lookup callback (used by E2E tests and the screenshot generator).
    pub fn embedded_with_lookup(is_dark: bool, lookup: IconFallbackFn) -> Self {
        Self::embedded_internal(is_dark, Some(lookup))
    }

    fn embedded_internal(is_dark: bool, offline_lookup: Option<IconFallbackFn>) -> Self {
        let parent_svg = if is_dark {
            FALLBACK_PARENT_DARK_SVG
        } else {
            FALLBACK_PARENT_LIGHT_SVG
        };
        Self {
            app_icon: IconHandle::Svg(svg::Handle::from_memory(APP_ICON_SVG)),
            folder: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_FOLDER_SVG)),
            parent: IconHandle::Svg(svg::Handle::from_memory(parent_svg)),
            file: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_FILE_SVG)),
            symlink_badge: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_SYMLINK_BADGE_SVG)),
            reload: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_RELOAD_SVG)),
            drive_home: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_DRIVE_HOME_SVG)),
            drive_internal: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_DRIVE_INTERNAL_SVG)),
            drive_removable: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_DRIVE_REMOVABLE_SVG)),
            drive_optical: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_DRIVE_OPTICAL_SVG)),
            drive_network: IconHandle::Svg(svg::Handle::from_memory(FALLBACK_DRIVE_NETWORK_SVG)),
            themes: Vec::new(),
            preferred_theme: None,
            is_dark,
            icon_size: platform_icon_bucket(18),
            special_dirs: HashMap::new(),
            mime_cache: HashMap::new(),
            icon_name_cache: HashMap::new(),
            path_cache: HashMap::new(),
            path_cache_clock: 0,
            offline: true,
            offline_lookup,
        }
    }

    pub fn load(preferred_theme: Option<&str>, is_dark: bool, icon_size: u16) -> Self {
        let mut themes: Vec<String> = Vec::new();
        if let Some(t) = preferred_theme {
            themes.push(t.to_string());
        }
        let defaults = if is_dark {
            ["breeze-dark", "breeze", "Adwaita", "hicolor"]
        } else {
            ["breeze", "breeze-dark", "Adwaita", "hicolor"]
        };
        for t in defaults {
            if !themes.iter().any(|existing| existing == t) {
                themes.push(t.to_string());
            }
        }

        #[cfg(target_os = "linux")]
        let themes = filter_existing_themes(themes);

        let mut icon_name_cache = HashMap::new();
        let app_icon = IconHandle::Svg(svg::Handle::from_memory(APP_ICON_SVG));
        let folder = load_named_icon(
            &["folder"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_FOLDER_SVG,
        );
        let parent_fallback = if is_dark {
            FALLBACK_PARENT_DARK_SVG
        } else {
            FALLBACK_PARENT_LIGHT_SVG
        };
        let parent = load_named_icon(
            &["go-up", "folder-up"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            parent_fallback,
        );
        let file = load_named_icon(
            &["text-x-generic", "application-octet-stream"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_FILE_SVG,
        );
        let symlink_badge = load_named_icon(
            &["emblem-symbolic-link"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_SYMLINK_BADGE_SVG,
        );
        let reload = load_named_icon(
            &["view-refresh", "reload"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_RELOAD_SVG,
        );
        let drive_home = load_named_icon(
            &["user-home", "go-home"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_DRIVE_HOME_SVG,
        );
        let drive_internal = load_named_icon(
            &["drive-harddisk"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_DRIVE_INTERNAL_SVG,
        );
        let drive_removable = load_named_icon(
            &["drive-removable-media-usb", "drive-removable-media"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_DRIVE_REMOVABLE_SVG,
        );
        let drive_optical = load_named_icon(
            &["media-optical", "drive-optical"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_DRIVE_OPTICAL_SVG,
        );
        let drive_network = load_named_icon(
            &["folder-remote", "network-server", "network-workgroup"],
            &themes,
            icon_size,
            &mut icon_name_cache,
            FALLBACK_DRIVE_NETWORK_SVG,
        );

        let special_dirs = build_special_dirs(&themes, icon_size, &mut icon_name_cache);

        Self {
            app_icon,
            folder,
            parent,
            file,
            symlink_badge,
            reload,
            drive_home,
            drive_internal,
            drive_removable,
            drive_optical,
            drive_network,
            themes,
            preferred_theme: preferred_theme.map(str::to_string),
            is_dark,
            icon_size,
            special_dirs,
            mime_cache: HashMap::new(),
            icon_name_cache,
            path_cache: HashMap::new(),
            path_cache_clock: 0,
            offline: false,
            offline_lookup: None,
        }
    }

    /// Active platform lookup icon size bucket.
    pub fn icon_size(&self) -> u16 {
        self.icon_size
    }

    /// Theme name preferred at startup (for background reloads).
    pub fn preferred_theme(&self) -> Option<&str> {
        self.preferred_theme.as_deref()
    }

    /// Whether this icon set was created for dark mode.
    pub fn is_dark(&self) -> bool {
        self.is_dark
    }

    /// Whether this icon set is offline (embedded-only, zero OS lookups).
    pub fn is_offline(&self) -> bool {
        self.offline
    }

    /// Update the active icon size bucket and clear cached icon lookups.
    pub fn reset_for_size(&mut self, new_size: u16) {
        self.icon_size = new_size;
        self.mime_cache.clear();
        self.path_cache.clear();
        self.icon_name_cache.clear();
    }

    /// Return the pre-loaded icon handle for a drive classification (O(1), zero disk I/O).
    pub fn drive_icon(&self, kind: sought_drives::DriveKind) -> &IconHandle {
        match kind {
            sought_drives::DriveKind::Home => &self.drive_home,
            sought_drives::DriveKind::Internal | sought_drives::DriveKind::Virtual => {
                &self.drive_internal
            }
            sought_drives::DriveKind::Removable => &self.drive_removable,
            sought_drives::DriveKind::Optical => &self.drive_optical,
            sought_drives::DriveKind::Network | sought_drives::DriveKind::Remote => {
                &self.drive_network
            }
        }
    }

    /// Create a snapshot for resolving OS icons off the UI thread.
    pub fn resolver(&self) -> IconResolver {
        let mut resolver = self.viewport_resolver();
        resolver.known_paths = self.path_cache.keys().cloned().collect();
        resolver
    }

    /// The caller already filtered per-path cache hits from viewport jobs.
    pub(crate) fn viewport_resolver(&self) -> IconResolver {
        IconResolver {
            file_fallback: self.file.clone(),
            themes: self.themes.clone(),
            icon_size: self.icon_size,
            known_mimes: self.mime_cache.keys().cloned().collect(),
            known_paths: HashSet::new(),
            icon_name_cache: self.icon_name_cache.clone(),
            offline: self.offline,
            offline_lookup: self.offline_lookup,
        }
    }

    /// Returns `true` if an icon for `mime` is already cached.
    pub fn has_mime(&self, mime: &str) -> bool {
        self.mime_cache.contains_key(mime)
    }

    /// Check whether this entry still needs native extraction on a platform that supports it.
    pub(crate) fn needs_platform_icon(&self, entry: &FileEntry) -> bool {
        #[cfg(any(windows, target_os = "macos"))]
        {
            !self.offline
                && entry.kind != EntryKind::Parent
                && if platform_icon_is_per_path(entry) {
                    !self.path_cache.contains_key(&entry.path)
                } else {
                    !self.mime_cache.contains_key(&platform_extension_key(entry))
                }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = entry;
            false
        }
    }

    /// Refresh the recency of native icons used or prefetched by either visible panel.
    pub(crate) fn touch_path_icons<'a>(&mut self, paths: impl Iterator<Item = &'a Path>) {
        self.path_cache_clock += 1;
        for path in paths {
            if let Some(icon) = self.path_cache.get_mut(path) {
                icon.last_used = self.path_cache_clock;
            }
        }
    }

    /// Merge icons resolved on a background thread, evicting only the least recently used paths.
    pub fn apply_resolved(&mut self, resolved: ResolvedIcons) {
        self.mime_cache.extend(resolved.mime_icons);
        self.icon_name_cache.extend(resolved.icon_names);

        if resolved.path_icons.is_empty() {
            return;
        }

        // A viewport chunk is small. A caller supplying a bulk batch still has a bounded cache.
        for (path, handle) in resolved.path_icons.into_iter().take(MAX_PATH_CACHE_ENTRIES) {
            self.path_cache_clock += 1;
            self.path_cache.insert(
                path,
                CachedPathIcon {
                    handle,
                    last_used: self.path_cache_clock,
                },
            );
        }
        let excess = self.path_cache.len().saturating_sub(MAX_PATH_CACHE_ENTRIES);
        if excess > 0 {
            let mut candidates: Vec<_> = self.path_cache.iter().collect();
            let (oldest, _, _) =
                candidates.select_nth_unstable_by_key(excess, |(_, icon)| icon.last_used);
            let evicted: Vec<_> = oldest.iter().map(|(path, _)| (*path).clone()).collect();
            for path in evicted {
                self.path_cache.remove(&path);
            }
        }
    }

    /// O(1) cached icon lookup used during `view()`.
    ///
    /// Pass `is_local = true` only when the entry belongs to the host OS filesystem so
    /// local XDG `special_dirs` icons are never applied to colliding remote/mock paths.
    pub fn icon_for(&self, entry: &FileEntry, is_local: bool) -> IconHandle {
        match entry.kind {
            EntryKind::Parent => self.parent.clone(),
            EntryKind::Dir | EntryKind::SymlinkDir => {
                if let Some(icon) = self.path_cache.get(&entry.path) {
                    return icon.handle.clone();
                }
                if is_local
                    && let Some(handle) = self.special_dirs.get(&entry.path)
                {
                    return handle.clone();
                }
                self.folder.clone()
            }
            EntryKind::File | EntryKind::SymlinkFile => {
                if let Some(icon) = self.path_cache.get(&entry.path) {
                    return icon.handle.clone();
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(handle) = self.mime_cache.get(&platform_extension_key(entry)) {
                    return handle.clone();
                }
                if let Some(mime) = &entry.mime_type
                    && let Some(handle) = self.mime_cache.get(mime) {
                        return handle.clone();
                    }
                self.file.clone()
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn filter_existing_themes(themes: Vec<String>) -> Vec<String> {
    let mut search_roots = Vec::new();
    if let Some(data_dir) = dirs::data_local_dir() {
        search_roots.push(data_dir.join("icons"));
    }
    if let Some(home) = dirs::home_dir() {
        search_roots.push(home.join(".icons"));
    }
    search_roots.push(PathBuf::from("/usr/local/share/icons"));
    search_roots.push(PathBuf::from("/usr/share/icons"));

    let existing: Vec<String> = themes
        .iter()
        .filter(|theme| search_roots.iter().any(|root| root.join(theme).is_dir()))
        .cloned()
        .collect();

    if existing.is_empty() {
        themes
    } else {
        existing
    }
}

fn build_special_dirs(
    themes: &[String],
    icon_size: u16,
    icon_name_cache: &mut HashMap<(usize, String), Option<IconHandle>>,
) -> HashMap<PathBuf, IconHandle> {
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut map = HashMap::new();

    #[cfg(target_os = "linux")]
    {
        let pairs: [(Option<PathBuf>, &[&str]); 7] = [
            (dirs::desktop_dir(), &["user-desktop", "folder-desktop"]),
            (dirs::document_dir(), &["folder-documents"]),
            (dirs::download_dir(), &["folder-download", "folder-downloads"]),
            (dirs::audio_dir(), &["folder-music", "folder-sound"]),
            (dirs::picture_dir(), &["folder-pictures", "folder-images"]),
            (dirs::video_dir(), &["folder-videos"]),
            (dirs::home_dir(), &["user-home"]),
        ];

        for (dir_opt, names) in pairs {
            if let Some(dir) = dir_opt {
                let candidates: Vec<String> = names.iter().map(|s| s.to_string()).collect();
                if let Some(handle) =
                    resolve_candidates(&candidates, themes, icon_size, icon_name_cache)
                {
                    map.insert(dir, handle);
                }
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = (themes, icon_size, icon_name_cache);

    map
}

fn load_named_icon(
    names: &[&str],
    themes: &[String],
    icon_size: u16,
    icon_name_cache: &mut HashMap<(usize, String), Option<IconHandle>>,
    fallback: &'static [u8],
) -> IconHandle {
    let candidates: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    resolve_candidates(&candidates, themes, icon_size, icon_name_cache)
        .unwrap_or_else(|| IconHandle::Svg(svg::Handle::from_memory(fallback)))
}

fn resolve_candidates(
    candidates: &[String],
    themes: &[String],
    icon_size: u16,
    icon_name_cache: &mut HashMap<(usize, String), Option<IconHandle>>,
) -> Option<IconHandle> {
    #[cfg(target_os = "linux")]
    {
        for (theme_idx, theme) in themes.iter().enumerate() {
            for name in candidates {
                let key = (theme_idx, name.clone());
                if let Some(cached) = icon_name_cache.get(&key) {
                    if let Some(handle) = cached {
                        return Some(handle.clone());
                    }
                    continue;
                }

                let found = freedesktop_icons::lookup(name)
                    .with_theme(theme)
                    .with_size(icon_size)
                    .with_cache()
                    .force_svg()
                    .find()
                    .and_then(|path| std::fs::read(&path).ok())
                    .map(|bytes| IconHandle::Svg(svg::Handle::from_memory(bytes)));

                icon_name_cache.insert(key, found.clone());
                if found.is_some() {
                    return found;
                }
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = (themes, icon_size, icon_name_cache);

    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    let _ = (themes, icon_size, icon_name_cache);

    None
}

#[cfg(target_os = "linux")]
fn resolve_linux_app_icon(spec: &str, themes: &[String], size: u16) -> Option<IconHandle> {
    let load_path = |path: &std::path::Path| -> Option<IconHandle> {
        let bytes = std::fs::read(path).ok()?;
        let is_svg = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz"));
        if is_svg {
            Some(IconHandle::Svg(svg::Handle::from_memory(bytes)))
        } else {
            Some(IconHandle::Rgba(image::Handle::from_bytes(bytes)))
        }
    };

    let spec_path = std::path::Path::new(spec);
    if spec_path.is_absolute() && spec_path.is_file() {
        return load_path(spec_path);
    }

    // Prefer SVG across themes for crispness.
    for theme in themes {
        if let Some(path) = freedesktop_icons::lookup(spec)
            .with_theme(theme)
            .with_size(size)
            .with_cache()
            .force_svg()
            .find()
            && let Some(handle) = load_path(&path)
        {
            return Some(handle);
        }
    }

    // Fallback to raster (PNG/XPM) icons in themes and hicolor.
    for theme in themes {
        if let Some(path) = freedesktop_icons::lookup(spec)
            .with_theme(theme)
            .with_size(size)
            .with_cache()
            .find()
            && let Some(handle) = load_path(&path)
        {
            return Some(handle);
        }
    }

    // Final fallback: /usr/share/pixmaps/<spec>.{svg,png}
    for ext in ["svg", "png"] {
        let pixmap = std::path::PathBuf::from(format!("/usr/share/pixmaps/{spec}.{ext}"));
        if pixmap.is_file()
            && let Some(handle) = load_path(&pixmap)
        {
            return Some(handle);
        }
    }

    None
}

fn resolve_offline_candidates(
    candidates: &[String],
    offline_lookup: Option<IconFallbackFn>,
) -> Option<IconHandle> {
    if let Some(lookup) = offline_lookup
        && let Some(bytes) = lookup(candidates)
    {
        return Some(IconHandle::Svg(svg::Handle::from_memory(bytes)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolver_populates_mime_icons_offline() {
        let mut icons = IconSet::embedded(true);
        let mut resolver = icons.resolver();
        let resolved = resolver.resolve_mimes(&["application/pdf".to_string()]);
        assert_eq!(resolved.mime_icons.len(), 1);

        icons.apply_resolved(resolved);
        assert!(icons.has_mime("application/pdf"));
        assert!(!icons.has_mime("application/x-nonexistent"));
    }

    #[test]
    fn path_cache_keeps_recent_paths_and_evicts_only_the_overflow() {
        let mut icons = IconSet::embedded(true);
        let handle = icons.file.clone();

        let batch1: Vec<(PathBuf, IconHandle)> = (0..MAX_PATH_CACHE_ENTRIES)
            .map(|i| (PathBuf::from(format!("/mock/file_{i}")), handle.clone()))
            .collect();
        icons.apply_resolved(ResolvedIcons {
            path_icons: batch1,
            ..Default::default()
        });
        assert_eq!(icons.path_cache.len(), MAX_PATH_CACHE_ENTRIES);

        let hot = Path::new("/mock/file_0");
        let cold = Path::new("/mock/file_1");
        let new_path = Path::new("/mock/overflow");
        icons.touch_path_icons(std::iter::once(hot));
        icons.apply_resolved(ResolvedIcons {
            path_icons: vec![(new_path.to_path_buf(), handle.clone())],
            ..Default::default()
        });
        assert_eq!(icons.path_cache.len(), MAX_PATH_CACHE_ENTRIES);
        assert!(icons.path_cache.contains_key(new_path));
        assert!(icons.path_cache.contains_key(hot));
        assert!(!icons.path_cache.contains_key(cold));

        // Replacing an existing entry does not consume any capacity.
        let other = Path::new("/mock/file_2");
        icons.apply_resolved(ResolvedIcons {
            path_icons: vec![(hot.to_path_buf(), handle)],
            ..Default::default()
        });
        assert_eq!(icons.path_cache.len(), MAX_PATH_CACHE_ENTRIES);
        assert!(icons.path_cache.contains_key(other));
    }

    #[test]
    fn next_icon_bucket_selects_next_larger_or_max() {
        assert_eq!(next_icon_bucket(12, LINUX_ICON_BUCKETS), 16);
        assert_eq!(next_icon_bucket(16, LINUX_ICON_BUCKETS), 16);
        assert_eq!(next_icon_bucket(18, LINUX_ICON_BUCKETS), 22);
        assert_eq!(next_icon_bucket(22, LINUX_ICON_BUCKETS), 22);
        assert_eq!(next_icon_bucket(23, LINUX_ICON_BUCKETS), 24);
        assert_eq!(next_icon_bucket(30, LINUX_ICON_BUCKETS), 32);
        assert_eq!(next_icon_bucket(36, LINUX_ICON_BUCKETS), 48);
        assert_eq!(next_icon_bucket(96, LINUX_ICON_BUCKETS), 64);

        assert_eq!(next_icon_bucket(24, WINDOWS_ICON_BUCKETS), 32);
        assert_eq!(next_icon_bucket(40, WINDOWS_ICON_BUCKETS), 48);
        assert_eq!(next_icon_bucket(64, WINDOWS_ICON_BUCKETS), 256);

        assert_eq!(next_icon_bucket(32, MACOS_ICON_BUCKETS), 32);
        assert_eq!(next_icon_bucket(40, MACOS_ICON_BUCKETS), 64);
        assert_eq!(next_icon_bucket(72, MACOS_ICON_BUCKETS), 128);
        assert_eq!(next_icon_bucket(200, MACOS_ICON_BUCKETS), 256);
    }
}
