use iced::widget::{image, svg};
use iced::Element;
use sought_fs::{icon_candidates_for_mime, EntryKind, FileEntry};
use std::collections::HashMap;
use std::path::PathBuf;

const FALLBACK_FOLDER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#3daee9"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/></svg>"##;
const FALLBACK_PARENT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5V20"/></svg>"##;
const FALLBACK_FILE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9ca3af" stroke-width="1.8" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/></svg>"##;
const FALLBACK_SYMLINK_BADGE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="1" y="1" width="14" height="14" rx="3" fill="#232629" stroke="#3daee9" stroke-width="1.5"/><path d="M5 11L11 5M6.5 5H11v4.5" fill="none" stroke="#ffffff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const FALLBACK_RELOAD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#7f8c8d" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg>"##;

#[derive(Clone)]
pub enum IconHandle {
    Svg(svg::Handle),
    #[allow(dead_code)]
    Rgba(image::Handle),
}

impl IconHandle {
    pub fn view<'a, M: 'a>(&self, size: f32) -> Element<'a, M> {
        match self {
            Self::Svg(handle) => svg(handle.clone()).width(size).height(size).into(),
            Self::Rgba(handle) => image(handle.clone()).width(size).height(size).into(),
        }
    }
}

#[derive(Clone)]
pub struct IconSet {
    pub folder: IconHandle,
    pub parent: IconHandle,
    pub file: IconHandle,
    pub symlink_badge: IconHandle,
    pub reload: IconHandle,
    #[allow(dead_code)]
    themes: Vec<String>,
    special_dirs: HashMap<PathBuf, IconHandle>,
    mime_cache: HashMap<String, IconHandle>,
    #[allow(dead_code)]
    path_cache: HashMap<PathBuf, IconHandle>,
}

impl IconSet {
    pub fn load(preferred_theme: Option<&str>, is_dark: bool) -> Self {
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

        let folder = load_named_icon(&["folder"], &themes, FALLBACK_FOLDER_SVG);
        let parent = load_named_icon(&["go-up", "folder-up"], &themes, FALLBACK_PARENT_SVG);
        let file = load_named_icon(
            &["text-x-generic", "application-octet-stream"],
            &themes,
            FALLBACK_FILE_SVG,
        );
        let symlink_badge = load_named_icon(
            &["emblem-symbolic-link"],
            &themes,
            FALLBACK_SYMLINK_BADGE_SVG,
        );
        let reload = load_named_icon(&["view-refresh", "reload"], &themes, FALLBACK_RELOAD_SVG);

        let special_dirs = build_special_dirs(&themes);

        Self {
            folder,
            parent,
            file,
            symlink_badge,
            reload,
            themes,
            special_dirs,
            mime_cache: HashMap::new(),
            path_cache: HashMap::new(),
        }
    }

    /// Pre-populate cached OS icons for a panel's directory listing so `view()` stays O(1).
    pub fn warm_cache(&mut self, entries: &[FileEntry]) {
        for entry in entries {
            if entry.kind == EntryKind::Parent {
                continue;
            }

            #[cfg(windows)]
            {
                let per_path = entry.kind.is_dir_like()
                    || matches!(
                        entry.ext.to_lowercase().as_str(),
                        "exe" | "ico" | "lnk" | "cur"
                    );
                if per_path {
                    if !self.path_cache.contains_key(&entry.path) {
                        if let Some(handle) = crate::icons_win::extract_shell_icon(&entry.path) {
                            self.path_cache
                                .insert(entry.path.clone(), IconHandle::Rgba(handle));
                        }
                    }
                    continue;
                }
                let ext_key = format!("win-ext:{}", entry.ext.to_lowercase());
                if !self.mime_cache.contains_key(&ext_key) {
                    if let Some(handle) = crate::icons_win::extract_shell_icon(&entry.path) {
                        self.mime_cache.insert(ext_key, IconHandle::Rgba(handle));
                        continue;
                    }
                }
            }

            #[cfg(target_os = "macos")]
            {
                let per_path = entry.kind.is_dir_like() || entry.ext.eq_ignore_ascii_case("app");
                if per_path {
                    if !self.path_cache.contains_key(&entry.path) {
                        if let Some(handle) =
                            crate::icons_mac::extract_nsworkspace_icon(&entry.path)
                        {
                            self.path_cache
                                .insert(entry.path.clone(), IconHandle::Rgba(handle));
                        }
                    }
                    continue;
                }
                let ext_key = format!("mac-ext:{}", entry.ext.to_lowercase());
                if !self.mime_cache.contains_key(&ext_key) {
                    if let Some(handle) = crate::icons_mac::extract_nsworkspace_icon(&entry.path) {
                        self.mime_cache.insert(ext_key, IconHandle::Rgba(handle));
                        continue;
                    }
                }
            }

            if entry.kind.is_dir_like() {
                continue;
            }

            let Some(mime) = &entry.mime_type else {
                continue;
            };
            if self.mime_cache.contains_key(mime) {
                continue;
            }

            let candidates = icon_candidates_for_mime(mime);
            let handle = resolve_candidates(&candidates, &self.themes)
                .unwrap_or_else(|| self.file.clone());
            self.mime_cache.insert(mime.clone(), handle);
        }
    }

    /// O(1) cached icon lookup used during `view()`.
    pub fn icon_for(&self, entry: &FileEntry) -> IconHandle {
        match entry.kind {
            EntryKind::Parent => self.parent.clone(),
            EntryKind::Dir | EntryKind::SymlinkDir => {
                if let Some(handle) = self.path_cache.get(&entry.path) {
                    return handle.clone();
                }
                if let Some(handle) = self.special_dirs.get(&entry.path) {
                    return handle.clone();
                }
                self.folder.clone()
            }
            EntryKind::File | EntryKind::SymlinkFile => {
                if let Some(handle) = self.path_cache.get(&entry.path) {
                    return handle.clone();
                }
                #[cfg(windows)]
                {
                    let ext_key = format!("win-ext:{}", entry.ext.to_lowercase());
                    if let Some(handle) = self.mime_cache.get(&ext_key) {
                        return handle.clone();
                    }
                }
                #[cfg(target_os = "macos")]
                {
                    let ext_key = format!("mac-ext:{}", entry.ext.to_lowercase());
                    if let Some(handle) = self.mime_cache.get(&ext_key) {
                        return handle.clone();
                    }
                }
                if let Some(mime) = &entry.mime_type {
                    if let Some(handle) = self.mime_cache.get(mime) {
                        return handle.clone();
                    }
                }
                self.file.clone()
            }
        }
    }
}

fn build_special_dirs(themes: &[String]) -> HashMap<PathBuf, IconHandle> {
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
                if let Some(handle) = resolve_candidates(&candidates, themes) {
                    map.insert(dir, handle);
                }
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = themes;

    map
}

fn load_named_icon(names: &[&str], themes: &[String], fallback: &'static [u8]) -> IconHandle {
    let candidates: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    resolve_candidates(&candidates, themes)
        .unwrap_or_else(|| IconHandle::Svg(svg::Handle::from_memory(fallback)))
}

fn resolve_candidates(candidates: &[String], themes: &[String]) -> Option<IconHandle> {
    #[cfg(target_os = "linux")]
    {
        for theme in themes {
            for name in candidates {
                if let Some(path) = freedesktop_icons::lookup(name)
                    .with_theme(theme)
                    .with_size(22)
                    .with_cache()
                    .force_svg()
                    .find()
                {
                    return Some(IconHandle::Svg(svg::Handle::from_path(path)));
                }
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = themes;

    #[cfg(feature = "papirus-icons")]
    if let Some(bytes) = crate::papirus::lookup(candidates) {
        return Some(IconHandle::Svg(svg::Handle::from_memory(bytes)));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_cache_populates_mime_icons() {
        let mut icons = IconSet::load(None, true);
        let entry = FileEntry {
            name: "report".into(),
            ext: "pdf".into(),
            path: PathBuf::from("/tmp/report.pdf"),
            kind: EntryKind::File,
            size_bytes: Some(1024),
            size_text: "1K".into(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: Some("application/pdf".into()),
        };

        icons.warm_cache(&[entry.clone()]);
        assert!(icons.mime_cache.contains_key("application/pdf"));
        let _ = icons.icon_for(&entry);
    }
}
