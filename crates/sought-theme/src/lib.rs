use ini::Ini;
#[cfg(target_os = "linux")]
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

    /// Parse a 6-digit hexadecimal color string (`#RRGGBB` or `RRGGBB`, case-insensitive).
    pub fn from_hex(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    /// Format this color as an uppercase `#RRGGBB` string.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

/// Optional per-role color overrides applied on top of a base [`AppPalette`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PaletteOverrides {
    pub window_bg: Option<Rgb>,
    pub window_fg: Option<Rgb>,
    pub view_bg: Option<Rgb>,
    pub view_alt_bg: Option<Rgb>,
    pub view_fg: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub selection_bg: Option<Rgb>,
    pub selection_fg: Option<Rgb>,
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
    pub danger_fg: Rgb,
    pub warning_fg: Rgb,
    pub success_fg: Rgb,
    pub link_fg: Rgb,
    pub visited_fg: Rgb,
    pub active_fg: Rgb,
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
            danger_fg: Rgb::new(218, 68, 83),
            warning_fg: Rgb::new(246, 116, 0),
            success_fg: Rgb::new(39, 174, 96),
            link_fg: Rgb::new(41, 128, 185),
            visited_fg: Rgb::new(155, 89, 182),
            active_fg: selection_bg,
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
            danger_fg: Rgb::new(218, 68, 83),
            warning_fg: Rgb::new(246, 116, 0),
            success_fg: Rgb::new(39, 174, 96),
            link_fg: Rgb::new(41, 128, 185),
            visited_fg: Rgb::new(142, 68, 173),
            active_fg: Rgb::new(233, 84, 32),
        }
    }

    /// Return a copy of this palette with any set [`PaletteOverrides`] applied and
    /// dependent derived colors (`is_dark`, `border`, `muted_fg`, `active_fg`) updated.
    pub fn with_overrides(mut self, overrides: &PaletteOverrides) -> Self {
        let mut window_changed = false;
        let mut view_changed = false;

        if let Some(c) = overrides.window_bg {
            self.window_bg = c;
            self.is_dark = c.luminance() < 0.5;
            window_changed = true;
        }
        if let Some(c) = overrides.window_fg {
            self.window_fg = c;
            self.button_fg = c;
            window_changed = true;
        }
        if let Some(c) = overrides.view_bg {
            self.view_bg = c;
            view_changed = true;
        }
        if let Some(c) = overrides.view_alt_bg {
            self.view_alt_bg = c;
        }
        if let Some(c) = overrides.view_fg {
            self.view_fg = c;
            view_changed = true;
        }
        if let Some(c) = overrides.accent {
            self.accent = c;
            self.active_fg = c;
        }
        if let Some(c) = overrides.selection_bg {
            self.selection_bg = c;
        }
        if let Some(c) = overrides.selection_fg {
            self.selection_fg = c;
        }

        if window_changed {
            self.border = self.window_bg.blend(self.window_fg, 0.22);
        }
        if view_changed {
            self.muted_fg = self.view_fg.blend(self.view_bg, 0.45);
        }

        self
    }
}

/// Semantic syntax-highlighting color palette derived from [`AppPalette`].
///
/// Reuses OS-provided semantic roles (`view_fg`, `muted_fg`, `accent`, `link_fg`,
/// `visited_fg`, `active_fg`, `danger_fg`, `warning_fg`, `success_fg`) and supplies
/// curated dark/light hues where the host OS does not expose distinct chromatic colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxPalette {
    pub plain: Rgb,
    pub comment: Rgb,
    pub keyword: Rgb,
    pub string: Rgb,
    pub number: Rgb,
    pub constant: Rgb,
    pub type_name: Rgb,
    pub function: Rgb,
    pub operator: Rgb,
    pub attribute: Rgb,
    pub error: Rgb,
}

impl SyntaxPalette {
    /// Build a [`SyntaxPalette`] harmonized with `palette`.
    pub fn from_palette(palette: AppPalette) -> Self {
        let ensure_contrast = |c: Rgb| -> Rgb {
            let diff = (c.luminance() - palette.view_bg.luminance()).abs();
            if diff < 0.28 {
                c.blend(palette.view_fg, 0.45)
            } else {
                c
            }
        };

        let (type_fallback, operator_fallback, constant_fallback) = if palette.is_dark {
            (
                Rgb::new(229, 192, 123), // warm yellow-gold
                Rgb::new(86, 182, 194),  // soft cyan
                Rgb::new(209, 154, 102), // soft amber
            )
        } else {
            (
                Rgb::new(152, 104, 1),   // deep ochre
                Rgb::new(1, 132, 188),   // deep cyan-blue
                Rgb::new(176, 82, 16),   // deep amber
            )
        };

        Self {
            plain: palette.view_fg,
            comment: palette.muted_fg,
            keyword: ensure_contrast(palette.visited_fg),
            string: ensure_contrast(palette.success_fg),
            number: ensure_contrast(palette.warning_fg),
            constant: ensure_contrast(constant_fallback),
            type_name: ensure_contrast(type_fallback),
            function: ensure_contrast(palette.link_fg),
            operator: ensure_contrast(operator_fallback),
            attribute: ensure_contrast(palette.accent),
            error: ensure_contrast(palette.danger_fg),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeInfo {
    pub palette: AppPalette,
    pub icon_theme: Option<String>,
}

/// Detect the OS color palette and optional icon theme name.
pub fn detect_theme() -> ThemeInfo {
    #[cfg(target_os = "linux")]
    if let Some(mut info) = detect_kde_theme() {
        if info.icon_theme.is_none() {
            info.icon_theme = detect_gtk_icon_theme();
        }
        return info;
    }

    #[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_mut))]
    let mut palette = match dark_light::detect() {
        dark_light::Mode::Dark => AppPalette::default_dark(),
        _ => AppPalette::default_light(),
    };

    #[cfg(windows)]
    apply_windows_theme(&mut palette);

    #[cfg(target_os = "macos")]
    apply_macos_theme(&mut palette);

    #[cfg(target_os = "linux")]
    let icon_theme = detect_gtk_icon_theme();
    #[cfg(not(target_os = "linux"))]
    let icon_theme = None;

    ThemeInfo {
        palette,
        icon_theme,
    }
}

/// Convert a Windows `COLORREF` / DWM `AccentColor` DWORD (`0xAABBGGRR`) to [`Rgb`].
pub const fn abgr_dword_to_rgb(abgr: u32) -> Rgb {
    Rgb::new(
        (abgr & 0xFF) as u8,
        ((abgr >> 8) & 0xFF) as u8,
        ((abgr >> 16) & 0xFF) as u8,
    )
}

/// Apply a native OS accent color to `accent` and `selection_bg`, choosing a
/// contrasting `selection_fg` based on luminance.
pub fn apply_accent_color(palette: &mut AppPalette, accent: Rgb) {
    palette.accent = accent;
    palette.selection_bg = accent;
    palette.selection_fg = if accent.luminance() > 0.5 {
        Rgb::new(20, 20, 20)
    } else {
        Rgb::new(255, 255, 255)
    };
}

/// Parse `gtk-icon-theme-name` from a GTK `settings.ini` file's `[Settings]` section.
pub fn parse_gtk_icon_theme(content: &str) -> Option<String> {
    let ini = Ini::load_from_str_noescape(content).ok()?;
    ini.get_from(Some("Settings"), "gtk-icon-theme-name")
        .map(|s| s.trim().trim_matches('"').trim())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

#[cfg(target_os = "linux")]
fn detect_gtk_icon_theme() -> Option<String> {
    let config_dir = dirs::config_dir()?;
    for rel in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
        let path = config_dir.join(rel);
        if let Ok(content) = std::fs::read_to_string(path)
            && let Some(theme) = parse_gtk_icon_theme(&content)
        {
            return Some(theme);
        }
    }
    None
}

#[cfg(windows)]
fn apply_windows_theme(palette: &mut AppPalette) {
    use windows_sys::Win32::Graphics::Gdi::{
        COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT,
        COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
    };
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        dwFlags: 0,
        lpszDefaultScheme: std::ptr::null_mut(),
    };

    // SAFETY: `hc` is initialized with the correct `cbSize` and outlives the call.
    let hc_ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            (&mut hc as *mut HIGHCONTRASTW).cast(),
            0,
        )
    };
    if hc_ok != 0 && (hc.dwFlags & HCF_HIGHCONTRASTON) != 0 {
        // SAFETY: `GetSysColor` is safe to call with valid `COLOR_*` indices.
        unsafe {
            let window_bg = abgr_dword_to_rgb(GetSysColor(COLOR_WINDOW));
            let window_fg = abgr_dword_to_rgb(GetSysColor(COLOR_WINDOWTEXT));
            let highlight = abgr_dword_to_rgb(GetSysColor(COLOR_HIGHLIGHT));
            let highlight_fg = abgr_dword_to_rgb(GetSysColor(COLOR_HIGHLIGHTTEXT));
            let btn_bg = abgr_dword_to_rgb(GetSysColor(COLOR_BTNFACE));
            let btn_fg = abgr_dword_to_rgb(GetSysColor(COLOR_BTNTEXT));
            let hotlight = abgr_dword_to_rgb(GetSysColor(COLOR_HOTLIGHT));

            palette.is_dark = window_bg.luminance() < 0.5;
            palette.window_bg = window_bg;
            palette.window_fg = window_fg;
            palette.view_bg = window_bg;
            palette.view_alt_bg = window_bg;
            palette.view_fg = window_fg;
            palette.button_bg = btn_bg;
            palette.button_fg = btn_fg;
            palette.selection_bg = highlight;
            palette.selection_fg = highlight_fg;
            palette.accent = highlight;
            palette.border = window_fg;
            palette.muted_fg = window_fg.blend(window_bg, 0.35);
            palette.link_fg = hotlight;
            palette.visited_fg = hotlight;
            palette.active_fg = highlight;
        }
        return;
    }

    if let Some(accent) = read_windows_dwm_accent() {
        apply_accent_color(palette, accent);
    }
}

#[cfg(windows)]
fn read_windows_dwm_accent() -> Option<Rgb> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
    };

    fn read_dword(subkey: &str, value: &str) -> Option<u32> {
        let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        let value_w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        // SAFETY: Both strings are null-terminated UTF-16 and `data`/`size` are valid stack pointers.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                value_w.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut data as *mut u32).cast(),
                &mut size,
            )
        };
        if status == ERROR_SUCCESS {
            Some(data)
        } else {
            None
        }
    }

    const DWM_KEY: &str = "Software\\Microsoft\\Windows\\DWM";
    if let Some(abgr) = read_dword(DWM_KEY, "AccentColor") {
        return Some(abgr_dword_to_rgb(abgr));
    }
    // `ColorizationColor` is stored as `0xAARRGGBB`, so swap R and B.
    read_dword(DWM_KEY, "ColorizationColor").map(|argb| {
        Rgb::new(
            ((argb >> 16) & 0xFF) as u8,
            ((argb >> 8) & 0xFF) as u8,
            (argb & 0xFF) as u8,
        )
    })
}

#[cfg(target_os = "macos")]
fn apply_macos_theme(_palette: &mut AppPalette) {
    // Hook for macOS native semantic colors via AppKit `NSColor`:
    //   - `controlAccentColor` / `linkColor` -> `accent`, `link_fg`, `active_fg`
    //   - `systemRedColor` / `systemOrangeColor` / `systemGreenColor` -> `danger_fg` / `warning_fg` / `success_fg`
    //   - `systemPurpleColor` -> `visited_fg`
    // Intentionally left as a no-op here to avoid adding unverified `objc2-app-kit`
    // unsafe bindings without a macOS toolchain to compile-check them.
}

#[cfg(target_os = "linux")]
fn detect_kde_theme() -> Option<ThemeInfo> {
    let config_dir = dirs::config_dir()?;
    let kdeglobals_path = config_dir.join("kdeglobals");
    let content = std::fs::read_to_string(&kdeglobals_path).ok()?;
    let mut info = parse_kde_ini(&content)?;

    // If kdeglobals references a ColorScheme file, fill missing colors from it.
    if let Ok(ini) = Ini::load_from_str_noescape(&content) {
        if let Some(scheme_name) = ini.get_from(Some("General"), "ColorScheme")
            && let Some(scheme_path) = find_color_scheme_file(scheme_name)
                && let Ok(scheme_content) = std::fs::read_to_string(scheme_path)
                    && let Ok(scheme_ini) = Ini::load_from_str_noescape(&scheme_content) {
                        apply_ini_palette(&scheme_ini, &mut info.palette);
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
    if let Some(c) = get_rgb(ini, "Colors:View", "ForegroundNegative")
        .or_else(|| get_rgb(ini, "Colors:Window", "ForegroundNegative"))
    {
        palette.danger_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "ForegroundNeutral")
        .or_else(|| get_rgb(ini, "Colors:Window", "ForegroundNeutral"))
    {
        palette.warning_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "ForegroundPositive")
        .or_else(|| get_rgb(ini, "Colors:Window", "ForegroundPositive"))
    {
        palette.success_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "ForegroundLink")
        .or_else(|| get_rgb(ini, "Colors:Window", "ForegroundLink"))
    {
        palette.link_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "ForegroundVisited")
        .or_else(|| get_rgb(ini, "Colors:Window", "ForegroundVisited"))
    {
        palette.visited_fg = c;
    }
    if let Some(c) = get_rgb(ini, "Colors:View", "ForegroundActive")
        .or_else(|| get_rgb(ini, "Colors:Window", "ForegroundActive"))
    {
        palette.active_fg = c;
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

    #[test]
    fn parse_kde_ini_extracts_semantic_status_colors_with_window_fallback() {
        let sample = r#"
[Colors:Window]
BackgroundNormal=42,46,50
ForegroundNormal=252,252,252
ForegroundNegative=200,50,60
ForegroundNeutral=220,140,20
ForegroundPositive=40,180,90

[Colors:View]
BackgroundNormal=27,30,32
ForegroundNegative=230,70,80
"#;

        let info = parse_kde_ini(sample).expect("should parse sample kdeglobals");
        assert_eq!(info.palette.danger_fg, Rgb::new(230, 70, 80));
        assert_eq!(info.palette.warning_fg, Rgb::new(220, 140, 20));
        assert_eq!(info.palette.success_fg, Rgb::new(40, 180, 90));
    }

    #[test]
    fn parse_kde_ini_extracts_link_visited_active_colors() {
        let sample = r#"
[Colors:Window]
BackgroundNormal=42,46,50
ForegroundNormal=252,252,252
ForegroundLink=100,160,240
ForegroundVisited=160,110,220
ForegroundActive=250,150,60

[Colors:View]
BackgroundNormal=27,30,32
ForegroundLink=80,180,250
"#;

        let info = parse_kde_ini(sample).expect("should parse sample kdeglobals");
        assert_eq!(info.palette.link_fg, Rgb::new(80, 180, 250));
        assert_eq!(info.palette.visited_fg, Rgb::new(160, 110, 220));
        assert_eq!(info.palette.active_fg, Rgb::new(250, 150, 60));
    }

    #[test]
    fn syntax_palette_adapts_to_dark_and_light_and_lifts_low_contrast() {
        let dark = SyntaxPalette::from_palette(AppPalette::default_dark());
        assert_eq!(dark.plain, AppPalette::default_dark().view_fg);
        assert_eq!(dark.comment, AppPalette::default_dark().muted_fg);

        let light = SyntaxPalette::from_palette(AppPalette::default_light());
        assert_eq!(light.plain, AppPalette::default_light().view_fg);
        assert_eq!(light.comment, AppPalette::default_light().muted_fg);
        assert_ne!(dark.type_name, light.type_name);

        // A color identical to view_bg should be lifted toward view_fg for readability.
        let mut low_contrast = AppPalette::default_dark();
        low_contrast.visited_fg = low_contrast.view_bg;
        let lifted = SyntaxPalette::from_palette(low_contrast);
        assert_ne!(lifted.keyword, low_contrast.view_bg);
    }

    #[test]
    fn parse_gtk_icon_theme_extracts_name() {
        let ini = r#"
[Settings]
gtk-theme-name=Adwaita-dark
gtk-icon-theme-name=Papirus-Dark
"#;
        assert_eq!(
            parse_gtk_icon_theme(ini).as_deref(),
            Some("Papirus-Dark")
        );
        assert_eq!(
            parse_gtk_icon_theme("[Settings]\ngtk-icon-theme-name=  \n"),
            None
        );
        assert_eq!(
            parse_gtk_icon_theme("[Other]\ngtk-icon-theme-name=Papirus\n"),
            None
        );
    }

    #[test]
    fn abgr_dword_to_rgb_unpacks_channels() {
        assert_eq!(abgr_dword_to_rgb(0xFF_CC_BB_AA), Rgb::new(0xAA, 0xBB, 0xCC));
        assert_eq!(abgr_dword_to_rgb(0xFF_D4_78_00), Rgb::new(0, 120, 212));
    }

    #[test]
    fn apply_accent_color_picks_contrasting_selection_fg() {
        let mut palette = AppPalette::default_dark();

        let dark_accent = Rgb::new(0, 100, 200);
        apply_accent_color(&mut palette, dark_accent);
        assert_eq!(palette.accent, dark_accent);
        assert_eq!(palette.selection_bg, dark_accent);
        assert_eq!(palette.selection_fg, Rgb::new(255, 255, 255));

        let light_accent = Rgb::new(240, 220, 100);
        apply_accent_color(&mut palette, light_accent);
        assert_eq!(palette.accent, light_accent);
        assert_eq!(palette.selection_bg, light_accent);
        assert_eq!(palette.selection_fg, Rgb::new(20, 20, 20));
    }

    #[test]
    fn rgb_hex_round_trip_and_validation() {
        assert_eq!(Rgb::from_hex("#3daee9"), Some(Rgb::new(61, 174, 233)));
        assert_eq!(Rgb::from_hex("3DAEE9"), Some(Rgb::new(61, 174, 233)));
        assert_eq!(Rgb::from_hex("  #00ff0a  "), Some(Rgb::new(0, 255, 10)));
        assert_eq!(Rgb::new(61, 174, 233).to_hex(), "#3DAEE9");

        assert_eq!(Rgb::from_hex(""), None);
        assert_eq!(Rgb::from_hex("#fff"), None);
        assert_eq!(Rgb::from_hex("#gggggg"), None);
        assert_eq!(Rgb::from_hex("#1234567"), None);
    }

    #[test]
    fn palette_with_overrides_updates_roles_and_derived_colors() {
        let base = AppPalette::default_dark();
        let overrides = PaletteOverrides {
            window_bg: Some(Rgb::new(240, 240, 240)),
            accent: Some(Rgb::new(255, 128, 0)),
            selection_bg: Some(Rgb::new(10, 20, 30)),
            ..Default::default()
        };
        let customized = base.with_overrides(&overrides);
        assert!(!customized.is_dark);
        assert_eq!(customized.window_bg, Rgb::new(240, 240, 240));
        assert_eq!(customized.accent, Rgb::new(255, 128, 0));
        assert_eq!(customized.active_fg, Rgb::new(255, 128, 0));
        assert_eq!(customized.selection_bg, Rgb::new(10, 20, 30));
        assert_eq!(customized.view_bg, base.view_bg);
        assert_ne!(customized.border, base.border);
    }
}
