use iced::widget::svg;

const FALLBACK_FOLDER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#3daee9"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z"/></svg>"##;
const FALLBACK_PARENT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5V20"/></svg>"##;
const FALLBACK_FILE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#9ca3af" stroke-width="1.8" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/></svg>"##;
const FALLBACK_SYMLINK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#3daee9" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>"##;
const FALLBACK_RELOAD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#7f8c8d" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg>"##;

#[derive(Clone)]
pub struct IconSet {
    pub folder: svg::Handle,
    pub parent: svg::Handle,
    pub file: svg::Handle,
    pub symlink: svg::Handle,
    pub reload: svg::Handle,
}

impl IconSet {
    pub fn load(preferred_theme: Option<&str>, is_dark: bool) -> Self {
        Self {
            folder: load_icon(&["folder"], preferred_theme, is_dark, FALLBACK_FOLDER_SVG),
            parent: load_icon(
                &["go-up", "folder-up"],
                preferred_theme,
                is_dark,
                FALLBACK_PARENT_SVG,
            ),
            file: load_icon(
                &["text-x-generic", "application-octet-stream"],
                preferred_theme,
                is_dark,
                FALLBACK_FILE_SVG,
            ),
            symlink: load_icon(
                &["inode-symlink", "emblem-symbolic-link"],
                preferred_theme,
                is_dark,
                FALLBACK_SYMLINK_SVG,
            ),
            reload: load_icon(
                &["view-refresh", "reload"],
                preferred_theme,
                is_dark,
                FALLBACK_RELOAD_SVG,
            ),
        }
    }
}

#[cfg(target_os = "linux")]
fn load_icon(
    names: &[&str],
    preferred_theme: Option<&str>,
    is_dark: bool,
    fallback: &'static [u8],
) -> svg::Handle {
    let mut themes: Vec<&str> = Vec::new();
    if let Some(t) = preferred_theme {
        themes.push(t);
    }
    if is_dark {
        themes.extend(["breeze-dark", "breeze", "Adwaita", "hicolor"]);
    } else {
        themes.extend(["breeze", "breeze-dark", "Adwaita", "hicolor"]);
    }

    for theme in themes {
        for name in names {
            if let Some(path) = freedesktop_icons::lookup(name)
                .with_theme(theme)
                .with_size(22)
                .force_svg()
                .find()
            {
                return svg::Handle::from_path(path);
            }
        }
    }

    svg::Handle::from_memory(fallback)
}

#[cfg(not(target_os = "linux"))]
fn load_icon(
    _names: &[&str],
    _preferred_theme: Option<&str>,
    _is_dark: bool,
    fallback: &'static [u8],
) -> svg::Handle {
    svg::Handle::from_memory(fallback)
}
