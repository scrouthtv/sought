use ini::Ini;
use std::path::{Path, PathBuf};

/// Toolkit-agnostic RGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Approximate perceived luminance (0.0 dark .. 1.0 light).
    pub fn luminance(self) -> f32 {
        (0.299 * self.r as f32 + 0.587 * self.g as f32 + 0.114 * self.b as f32) / 255.0
    }

    pub fn blend(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let lerp = |a: u8, b: u8| -> u8 { (a as f32 + (b as f32 - a as f32) * t).round() as u8 };
        Self {
            r: lerp(self.r, other.r),
            g: lerp(self.g, other.g),
            b: lerp(self.b, other.b),
        }
    }
}

/// Semantic color palette mapped from OS theme (KDE `kdeglobals` or light/dark fallback).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppPalette {
    pub is_dark: bool,
    pub window_bg: Rgb,
    pub window_fg: Rgb,
    pub view_bg: Rgb,
    pub view_alt_bg: Rgb,
    pub view_fg: Rgb,
    pub button_bg: Rgb,
    pub button_fg: Rgb,
    pub selection_bg: Rgb,
    pub selection_fg: Rgb,
    pub accent: Rgb,
    pub border: Rgb,
    pub muted_fg: Rgb,
}

impl AppPalette {
    pub fn default_dark() -> Self {
        let window_bg = Rgb::new(42, 46, 50);
        let window_fg = Rgb::new(252, 252, 252);
        let view_bg = Rgb::new(27, 30, 32);
        let view_alt_bg = Rgb::new(35, 38, 41);
        let selection_bg = Rgb::new(61, 174, 233);
        Self {
            is_dark: true,
            window_bg,
            window_fg,
            view_bg,
            view_alt_bg,
            view_fg: window_fg,
            button_bg: Rgb::new(49, 54, 59),
            button_fg: window_fg,
            selection_bg,
            selection_fg: Rgb::new(255, 255, 255),
            accent: selection_bg,
            border: window_bg.blend(window_fg, 0.22),
            muted_fg: window_fg.blend(window_bg, 0.45),
        }
    }

    pub fn default_light() -> Self {
        let window_bg = Rgb::new(239, 240, 241);
        let window_fg = Rgb::new(35, 38, 41);
        let view_bg = Rgb::new(255, 255, 255);
        let view_alt_bg = Rgb::new(247, 247, 247);
        let selection_bg = Rgb::new(61, 174, 233);
        Self {
            is_dark: false,
            window_bg,
            window_fg,
            view_bg,
            view_alt_bg,
            view_fg: window_fg,
            button_bg: Rgb::new(239, 240, 241),
            button_fg: window_fg,
            selection_bg,
            selection_fg: Rgb::new(255, 255, 255),
            accent: selection_bg,
            border: window_bg.blend(window_fg, 0.22),
            muted_fg: window_fg.blend(window_bg, 0.45),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeInfo {
    pub palette: AppPalette,
    pub icon_theme: Option<String>,
}

/// Detect the OS color palette and optional KDE icon theme name.
pub fn detect_theme() -> ThemeInfo {
    #[cfg(target_os = "linux")]
    if let Some(info) = detect_kde_theme() {
        return info;
    }

    let palette = match dark_light::detect() {
        dark_light::Mode::Dark => AppPalette::default_dark(),
        _ => AppPalette::default_light(),
    };

    ThemeInfo {
        palette,
        icon_theme: None,
    }
}

#[cfg(target_os = "linux")]
fn detect_kde_theme() -> Option<ThemeInfo> {
    let config_dir = dirs::config_dir()?;
    let kdeglobals_path = config_dir.join("kdeglobals");
    let content = std::fs::read_to_string(&kdeglobals_path).ok()?;
    let mut info = parse_kde_ini(&content)?;

    // If kdeglobals references a ColorScheme file, fill missing colors from it.
    if let Ok(ini) = Ini::load_from_str_noescape(&content) {
        if let Some(scheme_name) = ini.get_from(Some("General"), "ColorScheme") {
            if let Some(scheme_path) = find_color_scheme_file(scheme_name) {
                if let Ok(scheme_content) = std::fs::read_to_string(scheme_path) {
                    if let Ok(scheme_ini) = Ini::load_from_str_noescape(&scheme_content) {
                        apply_ini_palette(&scheme_ini, &mut info.palette);
                    }
                }
            }
        }
        // Re-apply kdeglobals on top so user overrides take precedence.
        apply_ini_palette(&ini, &mut info.palette);
    }

    Some(info)
}

#[cfg(target_os = "linux")]
fn find_color_scheme_file(scheme_name: &str) -> Option<PathBuf> {
    let file_name = format!("{scheme_name}.colors");
    let mut candidates = Vec::new();
    if let Some(data_dir) = dirs::data_dir() {
        candidates.push(data_dir.join("color-schemes").join(&file_name));
    }
    candidates.push(Path::new("/usr/share/color-schemes").join(&file_name));
    candidates.into_iter().find(|p| p.is_file())
}

/// Parse a KDE INI document (`kdeglobals` or `.colors`) into `ThemeInfo`.
pub fn parse_kde_ini(content: &str) -> Option<ThemeInfo> {
    let ini = Ini::load_from_str_noescape(content).ok()?;

    // Check if there is at least one Colors:* section or Icons section.
    let has_colors = ini.section(Some("Colors:Window")).is_some()
        || ini.section(Some("Colors:View")).is_some()
        || ini.section(Some("Colors:Selection")).is_some();

    let icon_theme = ini
        .get_from(Some("Icons"), "Theme")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    if !has_colors && icon_theme.is_none() {
        return None;
    }

    let mut palette = if let Some(bg) = get_rgb(&ini, "Colors:Window", "BackgroundNormal") {
        if bg.luminance() < 0.5 {
            AppPalette::default_dark()
        } else {
            AppPalette::default_light()
        }
    } else {
        match dark_light::detect() {
            dark_light::Mode::Dark => AppPalette::default_dark(),
            _ => AppPalette::default_light(),
        }
    };

    apply_ini_palette(&ini, &mut palette);

    Some(ThemeInfo {
        palette,
        icon_theme,
    })
}

fn apply_ini_palette(ini: &Ini, palette: &mut AppPalette) {
    if let Some(c) = get_rgb(ini, "Colors:Window", "BackgroundNormal") {
        palette.window_bg = c;
        palette.is_dark = c.luminance() < 0.5;
    }
    if let Some(c) = get_rgb(ini, "Colors:Window", "ForegroundNormal") {
        palette.window_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "BackgroundNormal") {
        palette.view_bg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "BackgroundAlternate") {
        palette.view_alt_bg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "ForegroundNormal") {
        palette.view_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:Button", "BackgroundNormal") {
        palette.button_bg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:Button", "ForegroundNormal") {
        palette.button_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:Selection", "BackgroundNormal") {
        palette.selection_bg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:Selection", "ForegroundNormal") {
        palette.selection_fg = c;
    }

    palette.accent = get_rgb(ini, "Colors:View", "DecorationFocus")
        .or_else(|| get_rgb(ini, "Colors:Selection", "BackgroundNormal"))
        .unwrap_or(palette.selection_bg);

    palette.border = palette.window_bg.blend(palette.window_fg, 0.22);
    palette.muted_fg = palette.view_fg.blend(palette.view_bg, 0.45);
}

fn get_rgb(ini: &Ini, section: &str, key: &str) -> Option<Rgb> {
    let raw = ini.get_from(Some(section), key)?;
    let mut parts = raw.split(',').map(|p| p.trim().parse::<u8>().ok());
    let r = parts.next()??;
    let g = parts.next()??;
    let b = parts.next()??;
    Some(Rgb::new(r, g, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_kde_ini_extracts_palette_and_icon_theme() {
        let sample = r#"
[Colors:Window]
BackgroundNormal=42,46,50
ForegroundNormal=252,252,252

[Colors:View]
BackgroundNormal=27,30,32
BackgroundAlternate=35,38,41
ForegroundNormal=250,250,250
DecorationFocus=61,174,233

[Colors:Selection]
BackgroundNormal=61,174,233
ForegroundNormal=255,255,255

[Icons]
Theme=breeze-dark
"#;

        let info = parse_kde_ini(sample).expect("should parse sample kdeglobals");
        assert!(info.palette.is_dark);
        assert_eq!(info.palette.window_bg, Rgb::new(42, 46, 50));
        assert_eq!(info.palette.view_bg, Rgb::new(27, 30, 32));
        assert_eq!(info.palette.accent, Rgb::new(61, 174, 233));
        assert_eq!(info.icon_theme.as_deref(), Some("breeze-dark"));
    }

    #[test]
    fn parse_kde_ini_returns_none_without_theme_sections() {
        assert!(parse_kde_ini("[General]\nName=Foo\n").is_none());
    }
}
