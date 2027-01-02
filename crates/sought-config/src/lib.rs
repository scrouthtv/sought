mod saved_location;
pub use saved_location::{NativePath, SavedLayer, SavedLocation, SavedPath, SavedRoot, UnavailableLocation};
pub mod session;
pub use session::{
    MemorySessionStore, NullSessionStore, PanelSession, PreviewFileSession, PreviewViewerState,
    SessionState, SessionStore, TabHistorySession, TabSortKey, TabSortOrder, TabSortSession,
    TomlSessionStore, MAX_PREVIEW_SESSIONS,
};

use serde::{Deserialize, Serialize};
use sought_fs::{FileSystem, LocalFs};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Top-level application configuration. Each field maps to a top-level TOML table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub color: ColorConfig,
    pub command_line: CommandLineConfig,
    pub drives: DrivesConfig,
    pub file_browsing: FileBrowsingConfig,
    pub file_operations: FileOperationsConfig,
    pub fonts: FontsConfig,
    pub preview: PreviewConfig,
}

/// Navigation target when left-clicking an already-mounted drive button.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveClickBehavior {
    /// Always navigate to the drive's root mountpoint (e.g. `C:\`, `/data`).
    #[default]
    Root,
    /// Restore the last visited directory on that drive in the panel; clicking the
    /// already-active drive returns to its root mountpoint.
    LastVisited,
}

impl DriveClickBehavior {
    /// All selectable modes in display order.
    pub const ALL: &'static [Self] = &[Self::Root, Self::LastVisited];
}

impl fmt::Display for DriveClickBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root => f.write_str("Root mountpoint"),
            Self::LastVisited => f.write_str("Last visited directory"),
        }
    }
}

/// `[drives]` configuration section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrivesConfig {
    /// Show the drive shortcut bar above each panel's tab row.
    pub show_drive_bar: bool,
    /// Include the synthetic `Home` shortcut button.
    pub show_home: bool,
    /// Show unmounted block devices (e.g. newly inserted USB sticks).
    pub show_unmounted: bool,
    /// Override OS `HintIgnore` flags so hidden/system volumes are also shown.
    pub show_ignored: bool,
    /// Action when left-clicking a mounted drive button.
    pub click_behavior: DriveClickBehavior,
    /// Mountpoints, drive IDs, or device paths to hide from the drive bar.
    pub hidden_mounts: Vec<String>,
}

impl Default for DrivesConfig {
    fn default() -> Self {
        Self {
            show_drive_bar: true,
            show_home: true,
            show_unmounted: true,
            show_ignored: false,
            click_behavior: DriveClickBehavior::Root,
            hidden_mounts: Vec::new(),
        }
    }
}

/// Execution mode for third-party commands entered on the command line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandExecutionMode {
    /// Run via OS shell in the background and show captured output inline above the bar.
    #[default]
    Inline,
    /// Run in a new external terminal window kept open after the command exits.
    ExternalTerminal,
}

impl CommandExecutionMode {
    /// All selectable modes in display order.
    pub const ALL: &'static [Self] = &[Self::Inline, Self::ExternalTerminal];
}

impl fmt::Display for CommandExecutionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inline => f.write_str("Inline output"),
            Self::ExternalTerminal => f.write_str("External terminal"),
        }
    }
}

/// `[command_line]` configuration section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommandLineConfig {
    pub execution_mode: CommandExecutionMode,
}

/// Base color theme selection under `[color]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// Follow the operating system's detected theme and palette (default).
    #[default]
    System,
    /// Use the built-in light palette.
    Light,
    /// Use the built-in dark palette.
    Dark,
}

impl ThemeMode {
    /// All selectable theme modes in display order.
    pub const ALL: &'static [Self] = &[Self::System, Self::Light, Self::Dark];
}

impl fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System => f.write_str("System"),
            Self::Light => f.write_str("Light"),
            Self::Dark => f.write_str("Dark"),
        }
    }
}

/// Customizable color roles under `[color]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CustomColorSlot {
    WindowBg,
    WindowFg,
    ViewBg,
    ViewAltBg,
    ViewFg,
    Accent,
    SelectionBg,
    SelectionFg,
}

impl CustomColorSlot {
    /// All customizable color slots in display order.
    pub const ALL: &'static [Self] = &[
        Self::WindowBg,
        Self::WindowFg,
        Self::ViewBg,
        Self::ViewAltBg,
        Self::ViewFg,
        Self::Accent,
        Self::SelectionBg,
        Self::SelectionFg,
    ];

    /// Human-readable label shown in Options → Color.
    pub fn label(self) -> &'static str {
        match self {
            Self::WindowBg => "Window background",
            Self::WindowFg => "Window text",
            Self::ViewBg => "Panel background",
            Self::ViewAltBg => "Alternate row background",
            Self::ViewFg => "Panel text",
            Self::Accent => "Accent color",
            Self::SelectionBg => "Selection background",
            Self::SelectionFg => "Selection text",
        }
    }
}

/// `[color]` configuration section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorConfig {
    /// Base theme mode (`system`, `light`, or `dark`).
    pub theme_mode: ThemeMode,
    /// Optional hex color override (`#RRGGBB`) for window/chrome background.
    pub window_bg: Option<String>,
    /// Optional hex color override (`#RRGGBB`) for window/chrome text.
    pub window_fg: Option<String>,
    /// Optional hex color override (`#RRGGBB`) for file panel background.
    pub view_bg: Option<String>,
    /// Optional hex color override (`#RRGGBB`) for alternating row background.
    pub view_alt_bg: Option<String>,
    /// Optional hex color override (`#RRGGBB`) for file panel text.
    pub view_fg: Option<String>,
    /// Optional hex color override (`#RRGGBB`) for accent / focus color.
    pub accent: Option<String>,
    /// Optional hex color override (`#RRGGBB`) for selection highlight background.
    pub selection_bg: Option<String>,
    /// Optional hex color override (`#RRGGBB`) for selection highlight text.
    pub selection_fg: Option<String>,
}

impl ColorConfig {
    pub fn get_custom(&self, slot: CustomColorSlot) -> Option<&str> {
        match slot {
            CustomColorSlot::WindowBg => self.window_bg.as_deref(),
            CustomColorSlot::WindowFg => self.window_fg.as_deref(),
            CustomColorSlot::ViewBg => self.view_bg.as_deref(),
            CustomColorSlot::ViewAltBg => self.view_alt_bg.as_deref(),
            CustomColorSlot::ViewFg => self.view_fg.as_deref(),
            CustomColorSlot::Accent => self.accent.as_deref(),
            CustomColorSlot::SelectionBg => self.selection_bg.as_deref(),
            CustomColorSlot::SelectionFg => self.selection_fg.as_deref(),
        }
    }

    pub fn set_custom(&mut self, slot: CustomColorSlot, value: Option<String>) {
        match slot {
            CustomColorSlot::WindowBg => self.window_bg = value,
            CustomColorSlot::WindowFg => self.window_fg = value,
            CustomColorSlot::ViewBg => self.view_bg = value,
            CustomColorSlot::ViewAltBg => self.view_alt_bg = value,
            CustomColorSlot::ViewFg => self.view_fg = value,
            CustomColorSlot::Accent => self.accent = value,
            CustomColorSlot::SelectionBg => self.selection_bg = value,
            CustomColorSlot::SelectionFg => self.selection_fg = value,
        }
    }

    pub fn has_custom_colors(&self) -> bool {
        CustomColorSlot::ALL
            .iter()
            .any(|&slot| self.get_custom(slot).is_some())
    }

    pub fn clear_custom_colors(&mut self) {
        for &slot in CustomColorSlot::ALL {
            self.set_custom(slot, None);
        }
    }
}

/// Minimum allowed font size in logical pixels.
pub const MIN_FONT_SIZE: u16 = 8;
/// Maximum allowed font size in logical pixels.
pub const MAX_FONT_SIZE: u16 = 32;
/// Default font size for the file list area.
pub const DEFAULT_FILE_LIST_FONT_SIZE: u16 = 13;
/// Default font size for the toolbar / menu bar area.
pub const DEFAULT_TOOLBAR_FONT_SIZE: u16 = 13;
/// Default font size for the previewer area (Text / Hex monospace).
pub const DEFAULT_PREVIEWER_FONT_SIZE: u16 = 13;
/// Default font size for the previewer code area (Code mode & Markdown/HTML code blocks).
pub const DEFAULT_PREVIEWER_CODE_FONT_SIZE: u16 = 13;
/// Default font size for the previewer prose area (Markdown / HTML prose & headings).
pub const DEFAULT_PREVIEWER_PROSE_FONT_SIZE: u16 = 13;

/// Selectable UI area for independent font configuration under `[fonts]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontArea {
    FileList,
    Toolbar,
    Previewer,
    PreviewerCode,
    PreviewerProse,
}

impl FontArea {
    /// All configurable font areas in display order.
    pub const ALL: &'static [Self] = &[
        Self::FileList,
        Self::Toolbar,
        Self::Previewer,
        Self::PreviewerCode,
        Self::PreviewerProse,
    ];

    /// Human-readable label shown in Options → Appearance.
    pub fn label(self) -> &'static str {
        match self {
            Self::FileList => "File List",
            Self::Toolbar => "Toolbar",
            Self::Previewer => "Previewer (Text / Hex)",
            Self::PreviewerCode => "Previewer (Code)",
            Self::PreviewerProse => "Markdown / HTML",
        }
    }

    /// Default font size for this area.
    pub fn default_size(self) -> u16 {
        match self {
            Self::FileList => DEFAULT_FILE_LIST_FONT_SIZE,
            Self::Toolbar => DEFAULT_TOOLBAR_FONT_SIZE,
            Self::Previewer => DEFAULT_PREVIEWER_FONT_SIZE,
            Self::PreviewerCode => DEFAULT_PREVIEWER_CODE_FONT_SIZE,
            Self::PreviewerProse => DEFAULT_PREVIEWER_PROSE_FONT_SIZE,
        }
    }
}

/// Typeface and size configuration for a single UI area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSpec {
    /// Optional typeface/family name (e.g. `"Inter"`, `"JetBrains Mono"`).
    /// When `None` or blank, uses the area's built-in default font.
    pub family: Option<String>,
    /// Font size in logical pixels (clamped to `MIN_FONT_SIZE..=MAX_FONT_SIZE`).
    pub size: u16,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self {
            family: None,
            size: DEFAULT_FILE_LIST_FONT_SIZE,
        }
    }
}

impl FontSpec {
    /// Create a default font spec with the given size and no custom family.
    pub fn with_size(size: u16) -> Self {
        Self {
            family: None,
            size: size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
        }
    }

    /// Return `size` clamped to `MIN_FONT_SIZE..=MAX_FONT_SIZE`.
    pub fn clamped_size(&self) -> u16 {
        self.size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
    }

    /// Return the trimmed custom family name if non-empty.
    pub fn trimmed_family(&self) -> Option<&str> {
        self.family
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Whether this spec differs from the built-in default for `area`.
    pub fn is_custom_for(&self, area: FontArea) -> bool {
        self.trimmed_family().is_some() || self.clamped_size() != area.default_size()
    }
}

/// `[fonts]` configuration section with independent font settings per UI area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontsConfig {
    pub file_list: FontSpec,
    pub toolbar: FontSpec,
    pub previewer: FontSpec,
    pub previewer_code: FontSpec,
    pub previewer_prose: FontSpec,
}

impl Default for FontsConfig {
    fn default() -> Self {
        Self {
            file_list: FontSpec::with_size(DEFAULT_FILE_LIST_FONT_SIZE),
            toolbar: FontSpec::with_size(DEFAULT_TOOLBAR_FONT_SIZE),
            previewer: FontSpec::with_size(DEFAULT_PREVIEWER_FONT_SIZE),
            previewer_code: FontSpec::with_size(DEFAULT_PREVIEWER_CODE_FONT_SIZE),
            previewer_prose: FontSpec::with_size(DEFAULT_PREVIEWER_PROSE_FONT_SIZE),
        }
    }
}

impl FontsConfig {
    /// Borrow the font spec for `area`.
    pub fn get(&self, area: FontArea) -> &FontSpec {
        match area {
            FontArea::FileList => &self.file_list,
            FontArea::Toolbar => &self.toolbar,
            FontArea::Previewer => &self.previewer,
            FontArea::PreviewerCode => &self.previewer_code,
            FontArea::PreviewerProse => &self.previewer_prose,
        }
    }

    /// Mutably borrow the font spec for `area`.
    pub fn get_mut(&mut self, area: FontArea) -> &mut FontSpec {
        match area {
            FontArea::FileList => &mut self.file_list,
            FontArea::Toolbar => &mut self.toolbar,
            FontArea::Previewer => &mut self.previewer,
            FontArea::PreviewerCode => &mut self.previewer_code,
            FontArea::PreviewerProse => &mut self.previewer_prose,
        }
    }

    /// Reset `area` to its built-in default family and size.
    pub fn reset(&mut self, area: FontArea) {
        *self.get_mut(area) = FontSpec::with_size(area.default_size());
    }
}

/// Action performed when pressing `Tab` while inline Quick View is active.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickViewTabBehavior {
    /// Swap which side is the active file panel and which side shows the previewer.
    #[default]
    SwapSide,
    /// Keep panels in place and toggle keyboard focus between the active panel and Quick View.
    FocusPreview,
}

impl QuickViewTabBehavior {
    /// All selectable modes in display order.
    pub const ALL: &'static [Self] = &[Self::SwapSide, Self::FocusPreview];
}

impl fmt::Display for QuickViewTabBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SwapSide => f.write_str("Swap preview side"),
            Self::FocusPreview => f.write_str("Focus previewer"),
        }
    }
}

/// Minimum allowed auto-load size limit (in MiB) for full-document previewers.
pub const MIN_MAX_AUTO_LOAD_MB: u32 = 1;
/// Maximum allowed auto-load size limit (in MiB) for full-document previewers.
pub const MAX_MAX_AUTO_LOAD_MB: u32 = 512;
/// Minimum allowed streaming chunk size (in KiB) for Text and Hex previewers.
pub const MIN_CHUNK_SIZE_KB: u32 = 16;
/// Maximum allowed streaming chunk size (in KiB) for Text and Hex previewers.
pub const MAX_CHUNK_SIZE_KB: u32 = 4096;

/// Lifetime of saved per-file previewer sessions (active mode, scroll position, cursor, selection).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewSessionPersistence {
    /// Do not save or restore previewer state across previewer restarts.
    #[default]
    Never,
    /// Keep previewer state in memory while `sought` is running; discard when `sought` exits.
    UntilClose,
    /// Persist previewer state in `session.toml` across `sought` restarts.
    Permanently,
}

impl PreviewSessionPersistence {
    /// All selectable modes in display order.
    pub const ALL: &'static [Self] = &[Self::Never, Self::UntilClose, Self::Permanently];

    /// Whether previewer sessions should be kept in memory across previewer restarts.
    pub fn keep_in_memory(self) -> bool {
        matches!(self, Self::UntilClose | Self::Permanently)
    }

    /// Whether previewer sessions should be persisted to `session.toml` across app restarts.
    pub fn persist_to_disk(self) -> bool {
        matches!(self, Self::Permanently)
    }
}

impl fmt::Display for PreviewSessionPersistence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Never => f.write_str("Never"),
            Self::UntilClose => f.write_str("Until sought is closed"),
            Self::Permanently => f.write_str("Permanently"),
        }
    }
}

/// `[preview]` configuration section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewConfig {
    /// Maximum file size (in MiB) auto-loaded by full-document viewers (Image, PDF, Markdown).
    /// Larger files display a prompt with a "Load anyway" override or fallback to Text/Hex.
    pub max_auto_load_mb: u32,
    /// Chunk size (in KiB) read per streaming step by Text and Hex viewers.
    pub chunk_size_kb: u32,
    /// Action performed when pressing `Tab` while inline Quick View is active.
    pub quick_view_tab_behavior: QuickViewTabBehavior,
    /// Update inline Quick View when hovering over entries (with single-click cursor-follows-mouse).
    pub quick_view_follow_hover: bool,
    /// Soft word wrap in the Text previewer (`W` / Wrap button).
    pub text_word_wrap: bool,
    /// Soft word wrap in the Code previewer (`W` / Wrap button).
    pub code_word_wrap: bool,
    /// Signed (`true`) vs. unsigned (`false`) interpretation in Hex Data Inspector.
    pub hex_inspector_signed: bool,
    /// Big-endian (`true`) vs. little-endian (`false`) interpretation in Hex Data Inspector.
    pub hex_inspector_big_endian: bool,
    /// How long to retain per-file previewer sessions (`never`, `until_close`, or `permanently`).
    pub persist_sessions: PreviewSessionPersistence,
}

impl Default for PreviewConfig {
    fn default() -> Self {
        Self {
            max_auto_load_mb: 50,
            chunk_size_kb: 256,
            quick_view_tab_behavior: QuickViewTabBehavior::SwapSide,
            quick_view_follow_hover: true,
            text_word_wrap: false,
            code_word_wrap: false,
            hex_inspector_signed: true,
            hex_inspector_big_endian: false,
            persist_sessions: PreviewSessionPersistence::Never,
        }
    }
}

impl PreviewConfig {
    /// Returns `max_auto_load_mb` clamped to `[MIN_MAX_AUTO_LOAD_MB, MAX_MAX_AUTO_LOAD_MB]`.
    pub fn clamped_max_auto_load_mb(&self) -> u32 {
        self.max_auto_load_mb
            .clamp(MIN_MAX_AUTO_LOAD_MB, MAX_MAX_AUTO_LOAD_MB)
    }

    /// Returns `chunk_size_kb` clamped to `[MIN_CHUNK_SIZE_KB, MAX_CHUNK_SIZE_KB]`.
    pub fn clamped_chunk_size_kb(&self) -> u32 {
        self.chunk_size_kb
            .clamp(MIN_CHUNK_SIZE_KB, MAX_CHUNK_SIZE_KB)
    }
}

/// Case-sensitivity mode for live quick filtering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickFilterCase {
    /// Always match case-sensitively.
    Sensitive,
    /// Always match case-insensitively (default).
    #[default]
    Insensitive,
    /// Case-insensitive while the filter is all lowercase; case-sensitive once any uppercase letter is typed.
    Smart,
}

impl QuickFilterCase {
    /// All selectable modes in display order.
    pub const ALL: &'static [Self] = &[Self::Insensitive, Self::Sensitive, Self::Smart];

    /// Cycle through `Insensitive -> Smart -> Sensitive -> Insensitive`.
    pub fn cycle(self) -> Self {
        match self {
            Self::Insensitive => Self::Smart,
            Self::Smart => Self::Sensitive,
            Self::Sensitive => Self::Insensitive,
        }
    }

    /// Resolve whether `pattern` should be matched case-sensitively under this mode.
    pub fn is_case_sensitive(self, pattern: &str) -> bool {
        match self {
            Self::Sensitive => true,
            Self::Insensitive => false,
            Self::Smart => pattern.chars().any(|c| c.is_uppercase()),
        }
    }
}

impl fmt::Display for QuickFilterCase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sensitive => f.write_str("Case-sensitive"),
            Self::Insensitive => f.write_str("Case-insensitive"),
            Self::Smart => f.write_str("Smart (sensitive if uppercase)"),
        }
    }
}

/// Modifier shortcut combined with `[a-z]` to start quick filtering in the active panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickFilterShortcut {
    /// `Ctrl+Alt + letter` (default).
    #[default]
    CtrlAlt,
    /// `Alt + letter`.
    Alt,
    /// Disable the keyboard trigger.
    None,
}

impl QuickFilterShortcut {
    /// All selectable shortcuts in display order.
    pub const ALL: &'static [Self] = &[Self::CtrlAlt, Self::Alt, Self::None];
}

impl fmt::Display for QuickFilterShortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CtrlAlt => f.write_str("Ctrl+Alt + letter"),
            Self::Alt => f.write_str("Alt + letter"),
            Self::None => f.write_str("None (disabled)"),
        }
    }
}

/// Minimum allowed width (in logical pixels) for a fixed-width file list column.
pub const MIN_COLUMN_WIDTH: u32 = 24;
/// Minimum allowed width (in logical pixels) for the icon column.
pub const MIN_ICON_COLUMN_WIDTH: u32 = 16;
/// Maximum allowed width (in logical pixels) for a fixed-width file list column.
pub const MAX_COLUMN_WIDTH: u32 = 400;

/// Non-expanding columns whose fixed width can be customized (`Name` always fills remaining space).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResizableColumn {
    Icon,
    Ext,
    Size,
    Date,
    Attr,
}

impl ResizableColumn {
    /// All resizable columns in display order.
    pub const ALL: &'static [Self] = &[Self::Icon, Self::Ext, Self::Size, Self::Date, Self::Attr];

    /// Human-readable column header label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Icon => "Icon",
            Self::Ext => "Ext",
            Self::Size => "Size",
            Self::Date => "Date",
            Self::Attr => "Attr",
        }
    }

    /// Minimum allowed width (in logical pixels) for this column.
    pub fn min_width(self) -> u32 {
        match self {
            Self::Icon => MIN_ICON_COLUMN_WIDTH,
            Self::Ext | Self::Size | Self::Date | Self::Attr => MIN_COLUMN_WIDTH,
        }
    }
}

/// Persisted widths (in logical pixels) for each non-expanding file panel column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnWidthsConfig {
    pub icon: u32,
    pub ext: u32,
    pub size: u32,
    pub date: u32,
    pub attr: u32,
}

impl Default for ColumnWidthsConfig {
    fn default() -> Self {
        Self {
            icon: 20,
            ext: 72,
            size: 76,
            date: 74,
            attr: 94,
        }
    }
}

impl ColumnWidthsConfig {
    pub fn get(&self, col: ResizableColumn) -> u32 {
        match col {
            ResizableColumn::Icon => self.icon,
            ResizableColumn::Ext => self.ext,
            ResizableColumn::Size => self.size,
            ResizableColumn::Date => self.date,
            ResizableColumn::Attr => self.attr,
        }
    }

    pub fn set(&mut self, col: ResizableColumn, width: u32) {
        let clamped = width.clamp(col.min_width(), MAX_COLUMN_WIDTH);
        match col {
            ResizableColumn::Icon => self.icon = clamped,
            ResizableColumn::Ext => self.ext = clamped,
            ResizableColumn::Size => self.size = clamped,
            ResizableColumn::Date => self.date = clamped,
            ResizableColumn::Attr => self.attr = clamped,
        }
    }
}

/// Separator character displayed between breadcrumb path segments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BreadcrumbSeparator {
    /// Chevron separator `>` (default).
    #[default]
    Chevron,
    /// Backend/OS-specific path separator (`/` on Linux/macOS, `\` on Windows).
    OsSpecific,
}

impl BreadcrumbSeparator {
    /// All selectable separator styles in display order.
    pub const ALL: &'static [Self] = &[Self::Chevron, Self::OsSpecific];
}

impl fmt::Display for BreadcrumbSeparator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Chevron => f.write_str("> (default)"),
            Self::OsSpecific => f.write_str("OS-specific (/ or \\)"),
        }
    }
}

/// Action taken when typing an ASCII letter directly in the active panel
/// (with no modifiers or `Shift`) while no text input is focused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectTypingAction {
    /// Typing does nothing; explicit shortcuts are used instead (default).
    #[default]
    None,
    /// Immediately focus the command line and insert the typed character.
    CommandPrompt,
    /// Immediately open the configured default search/filter mode and insert the typed character.
    QuickSearchFilter,
}

impl DirectTypingAction {
    /// All selectable actions in display order.
    pub const ALL: &'static [Self] = &[Self::None, Self::CommandPrompt, Self::QuickSearchFilter];
}

impl fmt::Display for DirectTypingAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::CommandPrompt => f.write_str("Command prompt"),
            Self::QuickSearchFilter => f.write_str("Quick search / filter"),
        }
    }
}

/// Behavior when right-clicking a file or folder row in a panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RightClickMode {
    /// Commander-style: tap/drag right-click to mark items; hold briefly to open the context menu (default).
    #[default]
    HoldForMenu,
    /// Standard OS-style: right-click opens the context menu immediately without toggling selection.
    InstantMenu,
}

impl RightClickMode {
    /// All selectable right-click modes in display order.
    pub const ALL: &'static [Self] = &[Self::HoldForMenu, Self::InstantMenu];
}

impl fmt::Display for RightClickMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HoldForMenu => f.write_str("Hold for menu (right-drag selects)"),
            Self::InstantMenu => f.write_str("Instant context menu"),
        }
    }
}

/// Default right-click hold duration (in milliseconds) to open the context menu in `HoldForMenu` mode.
pub const DEFAULT_RIGHT_CLICK_HOLD_MS: u32 = 400;
/// Minimum supported right-click hold duration (in milliseconds).
pub const MIN_RIGHT_CLICK_HOLD_MS: u32 = 150;
/// Maximum supported right-click hold duration (in milliseconds).
pub const MAX_RIGHT_CLICK_HOLD_MS: u32 = 2000;

/// `[file_browsing]` configuration section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileBrowsingConfig {
    pub open_folder_on_single_click: bool,
    pub advance_cursor_on_select: bool,
    pub auto_refresh: bool,
    pub direct_typing_action: DirectTypingAction,
    /// Hide non-matching entries in the quick search/filter bar (`false` = Quick Search, `true` = Quick Filter).
    pub quick_filter_hide_non_matching: bool,
    pub quick_filter_case_sensitivity: QuickFilterCase,
    pub quick_filter_shortcut: QuickFilterShortcut,
    pub sort_ignore_leading_dot: bool,
    pub prevent_locked_tab_navigation: bool,
    pub breadcrumb_separator: BreadcrumbSeparator,
    pub right_click_mode: RightClickMode,
    pub right_click_hold_ms: u32,
    pub column_widths: ColumnWidthsConfig,
}

impl FileBrowsingConfig {
    /// Return `right_click_hold_ms` clamped to [`MIN_RIGHT_CLICK_HOLD_MS`]..=[`MAX_RIGHT_CLICK_HOLD_MS`].
    pub fn clamped_right_click_hold_ms(&self) -> u32 {
        self.right_click_hold_ms
            .clamp(MIN_RIGHT_CLICK_HOLD_MS, MAX_RIGHT_CLICK_HOLD_MS)
    }
}

impl Default for FileBrowsingConfig {
    fn default() -> Self {
        Self {
            open_folder_on_single_click: false,
            advance_cursor_on_select: false,
            auto_refresh: true,
            direct_typing_action: DirectTypingAction::default(),
            quick_filter_hide_non_matching: false,
            quick_filter_case_sensitivity: QuickFilterCase::default(),
            quick_filter_shortcut: QuickFilterShortcut::default(),
            sort_ignore_leading_dot: false,
            prevent_locked_tab_navigation: false,
            breadcrumb_separator: BreadcrumbSeparator::default(),
            right_click_mode: RightClickMode::default(),
            right_click_hold_ms: DEFAULT_RIGHT_CLICK_HOLD_MS,
            column_widths: ColumnWidthsConfig::default(),
        }
    }
}

/// `[file_operations]` configuration section (currently reserved).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileOperationsConfig {}

/// Result of parsing a configuration document, including any non-fatal warnings
/// (such as unknown keys).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedConfig {
    pub config: Config,
    pub warnings: Vec<String>,
}

/// Abstract configuration persistence backend (allows mock stores in unit tests).
pub trait ConfigStore: Send + Sync {
    fn load(&self) -> Result<Option<LoadedConfig>, String>;
    fn save(&self, config: &Config) -> Result<(), String>;
}

/// In-memory fallback store used when no OS config directory is available.
#[derive(Debug, Default)]
pub struct NullConfigStore;

impl ConfigStore for NullConfigStore {
    fn load(&self) -> Result<Option<LoadedConfig>, String> {
        Ok(None)
    }

    fn save(&self, _config: &Config) -> Result<(), String> {
        Err("No platform configuration directory available".to_string())
    }
}

/// Fully in-memory [`ConfigStore`] for hermetic tests and headless rendering.
#[derive(Debug, Clone, Default)]
pub struct MemoryConfigStore {
    inner: Arc<Mutex<Option<Config>>>,
}

impl MemoryConfigStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_config(config: Config) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(config))),
        }
    }

    pub fn current(&self) -> Option<Config> {
        self.inner.lock().unwrap().clone()
    }
}

impl ConfigStore for MemoryConfigStore {
    fn load(&self) -> Result<Option<LoadedConfig>, String> {
        Ok(self.inner.lock().unwrap().clone().map(|config| LoadedConfig {
            config,
            warnings: Vec::new(),
        }))
    }

    fn save(&self, config: &Config) -> Result<(), String> {
        *self.inner.lock().unwrap() = Some(config.clone());
        Ok(())
    }
}

/// Persistent TOML file store located at `<config_dir>/sought/config.toml`.
#[derive(Clone)]
pub struct TomlFileStore {
    path: PathBuf,
    fs: Arc<dyn FileSystem>,
}

impl fmt::Debug for TomlFileStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TomlFileStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl TomlFileStore {
    pub fn new(path: PathBuf) -> Self {
        Self::with_fs(path, Arc::new(LocalFs))
    }

    pub fn with_fs(path: PathBuf, fs: Arc<dyn FileSystem>) -> Self {
        Self { path, fs }
    }

    /// Resolve the default cross-platform configuration path:
    /// - Linux: `$XDG_CONFIG_HOME/sought/config.toml` (`~/.config/sought/config.toml`)
    /// - macOS: `~/Library/Application Support/sought/config.toml`
    /// - Windows: `%APPDATA%\sought\config.toml`
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("sought").join("config.toml"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl ConfigStore for TomlFileStore {
    fn load(&self) -> Result<Option<LoadedConfig>, String> {
        let Some(content) = read_to_string_opt(self.fs.as_ref(), &self.path)? else {
            return Ok(None);
        };

        let loaded = parse_config_toml(&content)
            .map_err(|err| format!("Failed to parse config '{}': {err}", self.path.display()))?;

        for warning in &loaded.warnings {
            eprintln!("Warning ({}): {warning}", self.path.display());
        }

        Ok(Some(loaded))
    }

    fn save(&self, config: &Config) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            ensure_parent_dirs(self.fs.as_ref(), parent).map_err(|err| {
                format!(
                    "Failed to create config directory '{}': {err}",
                    parent.display()
                )
            })?;
        }

        let content = toml::to_string_pretty(config)
            .map_err(|err| format!("Failed to serialize config: {err}"))?;

        atomic_write(self.fs.as_ref(), &self.path, content.as_bytes())
            .map_err(|err| format!("Failed to write config '{}': {err}", self.path.display()))
    }
}

pub(crate) fn ensure_parent_dirs(fs: &dyn FileSystem, dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() || fs.exists(dir) {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut cur = dir;
    while !cur.as_os_str().is_empty() && !fs.exists(cur) {
        missing.push(cur);
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    for ancestor in missing.into_iter().rev() {
        fs.create_dir(ancestor)?;
    }
    Ok(())
}

pub(crate) fn read_to_string_opt(
    fs: &dyn FileSystem,
    path: &Path,
) -> Result<Option<String>, String> {
    if !fs.exists(path) {
        return Ok(None);
    }
    let mut reader = fs.open_read(path)?;
    let mut content = String::new();
    reader
        .read_to_string(&mut content)
        .map_err(|err| format!("Failed to read '{}': {err}", path.display()))?;
    Ok(Some(content))
}

/// Atomically write `content` to `path` via a uniquely named sibling temp file,
/// flushing and renaming it into place so interrupted or concurrent writes never
/// leave a torn target file.
pub(crate) fn atomic_write(fs: &dyn FileSystem, path: &Path, content: &[u8]) -> Result<(), String> {
    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_else(|| std::borrow::Cow::Borrowed("file"));
    let pid = std::process::id();

    let (mut tmp_file, tmp_path) = loop {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));
        if fs.exists(&candidate) {
            continue;
        }
        match fs.create_write(&candidate) {
            Ok(file) => break (file, candidate),
            Err(err) => {
                if fs.exists(&candidate) {
                    continue;
                }
                return Err(err);
            }
        }
    };

    let result = (|| {
        tmp_file
            .write_all(content)
            .map_err(|err| format!("Failed to write temp file '{}': {err}", tmp_path.display()))?;
        tmp_file
            .flush()
            .map_err(|err| format!("Failed to flush temp file '{}': {err}", tmp_path.display()))?;
        drop(tmp_file);
        let renamed = fs.try_rename(&tmp_path, path)?;
        if !renamed {
            return Err(format!(
                "Filesystem backend does not support atomic rename to '{}'",
                path.display()
            ));
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = fs.remove_file(&tmp_path);
    }

    result
}

/// Parse TOML text into `Config`, collecting warnings for any unknown sections or keys
/// while still applying all recognized settings and defaults for missing keys.
pub fn parse_config_toml(content: &str) -> Result<LoadedConfig, String> {
    let table: toml::Table =
        toml::from_str(content).map_err(|err| format!("Invalid TOML: {err}"))?;

    let warnings = collect_unknown_keys(&table);

    let config: Config = table
        .try_into()
        .map_err(|err: toml::de::Error| format!("Invalid config value: {err}"))?;

    Ok(LoadedConfig { config, warnings })
}

fn collect_unknown_keys(root: &toml::Table) -> Vec<String> {
    let mut warnings = Vec::new();

    for (key, value) in root {
        match key.as_str() {
            "color" => {
                check_section_keys(
                    "color",
                    value,
                    &[
                        "theme_mode",
                        "window_bg",
                        "window_fg",
                        "view_bg",
                        "view_alt_bg",
                        "view_fg",
                        "accent",
                        "selection_bg",
                        "selection_fg",
                    ],
                    &mut warnings,
                );
            }
            "command_line" => {
                check_section_keys("command_line", value, &["execution_mode"], &mut warnings);
            }
            "drives" => {
                check_section_keys(
                    "drives",
                    value,
                    &[
                        "show_drive_bar",
                        "show_home",
                        "show_unmounted",
                        "show_ignored",
                        "click_behavior",
                        "hidden_mounts",
                    ],
                    &mut warnings,
                );
            }
            "file_browsing" => {
                check_section_keys(
                    "file_browsing",
                    value,
                    &[
                        "open_folder_on_single_click",
                        "advance_cursor_on_select",
                        "auto_refresh",
                        "direct_typing_action",
                        "quick_filter_hide_non_matching",
                        "quick_filter_case_sensitivity",
                        "quick_filter_shortcut",
                        "sort_ignore_leading_dot",
                        "prevent_locked_tab_navigation",
                        "breadcrumb_separator",
                        "right_click_mode",
                        "right_click_hold_ms",
                        "column_widths",
                    ],
                    &mut warnings,
                );
                if let Some(col_widths) = value.as_table().and_then(|t| t.get("column_widths")) {
                    check_section_keys(
                        "file_browsing.column_widths",
                        col_widths,
                        &["icon", "ext", "size", "date", "attr"],
                        &mut warnings,
                    );
                }
            }
            "file_operations" => check_section_keys("file_operations", value, &[], &mut warnings),
            "fonts" => {
                check_section_keys(
                    "fonts",
                    value,
                    &[
                        "file_list",
                        "toolbar",
                        "previewer",
                        "previewer_code",
                        "previewer_prose",
                    ],
                    &mut warnings,
                );
                for sub in [
                    "file_list",
                    "toolbar",
                    "previewer",
                    "previewer_code",
                    "previewer_prose",
                ] {
                    if let Some(sub_val) = value.as_table().and_then(|t| t.get(sub)) {
                        check_section_keys(
                            &format!("fonts.{sub}"),
                            sub_val,
                            &["family", "size"],
                            &mut warnings,
                        );
                    }
                }
            }
            "preview" => {
                check_section_keys(
                    "preview",
                    value,
                    &[
                        "max_auto_load_mb",
                        "chunk_size_kb",
                        "quick_view_tab_behavior",
                        "quick_view_follow_hover",
                        "text_word_wrap",
                        "code_word_wrap",
                        "hex_inspector_signed",
                        "hex_inspector_big_endian",
                        "persist_sessions",
                    ],
                    &mut warnings,
                );
            }
            other => warnings.push(format!("Unknown configuration key '{other}'")),
        }
    }

    warnings
}

fn check_section_keys(
    section: &str,
    value: &toml::Value,
    known_keys: &[&str],
    warnings: &mut Vec<String>,
) {
    if let Some(table) = value.as_table() {
        for key in table.keys() {
            if !known_keys.contains(&key.as_str()) {
                warnings.push(format!("Unknown configuration key '{section}.{key}'"));
            }
        }
    }
}

/// Load the configuration from `store`, creating and saving default values immediately
/// if the config file does not exist yet.
///
/// If loading fails (e.g. corrupt TOML), returns `Config::default()` together with the
/// error message without overwriting the existing file.
pub fn load_or_init(store: &dyn ConfigStore) -> (Config, Vec<String>, Option<String>) {
    match store.load() {
        Ok(Some(loaded)) => (loaded.config, loaded.warnings, None),
        Ok(None) => {
            let defaults = Config::default();
            let save_err = store.save(&defaults).err();
            (defaults, Vec::new(), save_err)
        }
        Err(err) => (Config::default(), Vec::new(), Some(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockConfigStore {
        load_result: Result<Option<LoadedConfig>, String>,
        saved: Mutex<Vec<Config>>,
    }

    impl MockConfigStore {
        fn missing() -> Self {
            Self {
                load_result: Ok(None),
                saved: Mutex::new(Vec::new()),
            }
        }

        fn existing(config: Config, warnings: Vec<String>) -> Self {
            Self {
                load_result: Ok(Some(LoadedConfig { config, warnings })),
                saved: Mutex::new(Vec::new()),
            }
        }

        fn corrupt(err: &str) -> Self {
            Self {
                load_result: Err(err.to_string()),
                saved: Mutex::new(Vec::new()),
            }
        }
    }

    impl ConfigStore for MockConfigStore {
        fn load(&self) -> Result<Option<LoadedConfig>, String> {
            self.load_result.clone()
        }

        fn save(&self, config: &Config) -> Result<(), String> {
            self.saved.lock().unwrap().push(config.clone());
            Ok(())
        }
    }

    #[test]
    fn round_trip_toml_contains_top_level_category_tables() {
        let mut config = Config::default();
        config.command_line.execution_mode = CommandExecutionMode::ExternalTerminal;
        config.file_browsing.open_folder_on_single_click = true;
        config.file_browsing.advance_cursor_on_select = true;
        config.file_browsing.direct_typing_action = DirectTypingAction::QuickSearchFilter;
        config.file_browsing.quick_filter_hide_non_matching = true;
        config.file_browsing.quick_filter_case_sensitivity = QuickFilterCase::Smart;
        config.file_browsing.quick_filter_shortcut = QuickFilterShortcut::Alt;
        config.file_browsing.sort_ignore_leading_dot = true;
        config.file_browsing.prevent_locked_tab_navigation = true;
        config.file_browsing.breadcrumb_separator = BreadcrumbSeparator::OsSpecific;
        config.file_browsing.column_widths.ext = 110;
        config.file_browsing.column_widths.attr = 120;

        let toml_text = toml::to_string_pretty(&config).expect("serialize config");
        assert!(toml_text.contains("[color]"));
        assert!(toml_text.contains("[command_line]"));
        assert!(toml_text.contains("execution_mode = \"external_terminal\""));
        assert!(!toml_text.contains("focus_on_type"));
        assert!(toml_text.contains("[file_browsing]"));
        assert!(toml_text.contains("[file_browsing.column_widths]"));
        assert!(toml_text.contains("[file_operations]"));
        assert!(toml_text.contains("open_folder_on_single_click = true"));
        assert!(toml_text.contains("advance_cursor_on_select = true"));
        assert!(toml_text.contains("direct_typing_action = \"quick_search_filter\""));
        assert!(toml_text.contains("quick_filter_hide_non_matching = true"));
        assert!(toml_text.contains("quick_filter_case_sensitivity = \"smart\""));
        assert!(toml_text.contains("quick_filter_shortcut = \"alt\""));
        assert!(toml_text.contains("sort_ignore_leading_dot = true"));
        assert!(toml_text.contains("prevent_locked_tab_navigation = true"));
        assert!(toml_text.contains("breadcrumb_separator = \"os_specific\""));
        assert!(toml_text.contains("ext = 110"));
        assert!(toml_text.contains("attr = 120"));

        let loaded = parse_config_toml(&toml_text).expect("parse config");
        assert_eq!(loaded.config, config);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn quick_filter_case_smart_rules() {
        assert!(!QuickFilterCase::Insensitive.is_case_sensitive("Doc"));
        assert!(QuickFilterCase::Sensitive.is_case_sensitive("doc"));
        assert!(!QuickFilterCase::Smart.is_case_sensitive("doc"));
        assert!(QuickFilterCase::Smart.is_case_sensitive("Doc"));
        assert!(QuickFilterCase::Smart.is_case_sensitive("DOC"));
    }

    #[test]
    fn partial_toml_uses_defaults() {
        let loaded = parse_config_toml("[file_browsing]\n").expect("parse partial");
        assert!(!loaded.config.file_browsing.open_folder_on_single_click);
        assert!(!loaded.config.file_browsing.advance_cursor_on_select);
        assert_eq!(
            loaded.config.file_browsing.direct_typing_action,
            DirectTypingAction::None
        );
        assert!(!loaded.config.file_browsing.quick_filter_hide_non_matching);
        assert_eq!(
            loaded.config.file_browsing.quick_filter_case_sensitivity,
            QuickFilterCase::Insensitive
        );
        assert_eq!(
            loaded.config.file_browsing.quick_filter_shortcut,
            QuickFilterShortcut::CtrlAlt
        );
        assert!(!loaded.config.file_browsing.sort_ignore_leading_dot);
        assert_eq!(
            loaded.config.file_browsing.breadcrumb_separator,
            BreadcrumbSeparator::Chevron
        );
        assert_eq!(
            loaded.config.file_browsing.column_widths,
            ColumnWidthsConfig::default()
        );
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn column_widths_clamp_and_warn_on_unknown_keys() {
        let mut widths = ColumnWidthsConfig::default();
        widths.set(ResizableColumn::Ext, 5);
        assert_eq!(widths.get(ResizableColumn::Ext), MIN_COLUMN_WIDTH);
        widths.set(ResizableColumn::Icon, 4);
        assert_eq!(widths.get(ResizableColumn::Icon), MIN_ICON_COLUMN_WIDTH);
        widths.set(ResizableColumn::Ext, 999);
        assert_eq!(widths.get(ResizableColumn::Ext), MAX_COLUMN_WIDTH);

        let raw = "[file_browsing.column_widths]\next = 88\nunknown_col = 50\n";
        let loaded = parse_config_toml(raw).expect("parse column widths");
        assert_eq!(loaded.config.file_browsing.column_widths.ext, 88);
        assert_eq!(loaded.config.file_browsing.column_widths.size, 76);
        assert_eq!(loaded.warnings.len(), 1);
        assert!(loaded.warnings[0].contains("file_browsing.column_widths.unknown_col"));
    }

    #[test]
    fn unknown_keys_produce_warnings_without_failing_load() {
        let raw = r#"
extra_top = 123

[color]
theme = "breeze"

[file_browsing]
open_folder_on_single_click = true
bogus_flag = false

[file_operations]
confirm_delete = true
"#;

        let loaded = parse_config_toml(raw).expect("unknown keys should not error");
        assert!(loaded.config.file_browsing.open_folder_on_single_click);
        assert_eq!(loaded.warnings.len(), 4);
        assert!(loaded
            .warnings
            .iter()
            .any(|w| w.contains("extra_top")));
        assert!(loaded
            .warnings
            .iter()
            .any(|w| w.contains("color.theme")));
        assert!(loaded
            .warnings
            .iter()
            .any(|w| w.contains("file_browsing.bogus_flag")));
        assert!(loaded
            .warnings
            .iter()
            .any(|w| w.contains("file_operations.confirm_delete")));
    }

    #[test]
    fn load_or_init_saves_defaults_when_missing() {
        let store = MockConfigStore::missing();
        let (cfg, warnings, err) = load_or_init(&store);
        assert_eq!(cfg, Config::default());
        assert!(warnings.is_empty());
        assert!(err.is_none());
        assert_eq!(store.saved.lock().unwrap().len(), 1);
    }

    #[test]
    fn load_or_init_does_not_overwrite_existing_or_corrupt() {
        let mut custom = Config::default();
        custom.file_browsing.open_folder_on_single_click = true;
        let existing_store = MockConfigStore::existing(custom.clone(), vec!["warn".into()]);
        let (cfg, warnings, err) = load_or_init(&existing_store);
        assert_eq!(cfg, custom);
        assert_eq!(warnings, vec!["warn"]);
        assert!(err.is_none());
        assert!(existing_store.saved.lock().unwrap().is_empty());

        let corrupt_store = MockConfigStore::corrupt("bad toml");
        let (cfg, warnings, err) = load_or_init(&corrupt_store);
        assert_eq!(cfg, Config::default());
        assert!(warnings.is_empty());
        assert_eq!(err.as_deref(), Some("bad toml"));
        assert!(corrupt_store.saved.lock().unwrap().is_empty());
    }

    #[test]
    fn toml_file_store_write_and_reload() {
        let mock_fs = Arc::new(sought_fs::MockFs::new(true));
        let path = PathBuf::from("/mock/sought/config.toml");

        let store = TomlFileStore::with_fs(path.clone(), mock_fs.clone());
        assert!(store.load().unwrap().is_none());

        let mut cfg = Config::default();
        cfg.file_browsing.open_folder_on_single_click = true;
        store.save(&cfg).expect("save config");

        let raw = mock_fs
            .read_file_bytes(&path)
            .expect("config bytes should exist in mock fs");
        let parsed = parse_config_toml(&String::from_utf8(raw).unwrap()).expect("valid toml");
        assert_eq!(parsed.config, cfg);
        assert!(parsed.warnings.is_empty());

        let loaded = store.load().unwrap().expect("config should exist");
        assert_eq!(loaded.config, cfg);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn toml_file_store_overwrite_is_clean_and_leaves_no_tmp_files() {
        let mock_fs = Arc::new(sought_fs::MockFs::new(true));
        let dir = PathBuf::from("/mock/sought");
        let path = dir.join("config.toml");

        let store = TomlFileStore::with_fs(path.clone(), mock_fs.clone());

        let mut first = Config::default();
        first.file_browsing.open_folder_on_single_click = true;
        first.file_browsing.column_widths.ext = 111;
        store.save(&first).expect("save first config");

        let mut second = Config::default();
        second.file_browsing.open_folder_on_single_click = false;
        second.file_browsing.column_widths.ext = 222;
        store.save(&second).expect("overwrite config");

        let raw = mock_fs
            .read_file_bytes(&path)
            .expect("overwritten config bytes should exist in mock fs");
        let parsed = parse_config_toml(&String::from_utf8(raw).unwrap()).expect("valid toml");
        assert_eq!(parsed.config, second);
        assert!(parsed.warnings.is_empty());

        let loaded = store.load().unwrap().expect("config should exist");
        assert_eq!(loaded.config, second);
        assert!(loaded.warnings.is_empty());

        let entries: Vec<_> = mock_fs
            .read_directory(&dir)
            .expect("read mock config dir")
            .into_iter()
            .filter(|e| e.kind != sought_fs::EntryKind::Parent)
            .map(|e| e.display_file_name())
            .collect();
        assert_eq!(entries, vec!["config.toml".to_string()]);
    }

    #[test]
    fn preview_config_round_trip_and_unknown_key_validation() {
        let toml = r#"
[preview]
max_auto_load_mb = 128
chunk_size_kb = 512
quick_view_tab_behavior = "focus_preview"
quick_view_follow_hover = false
"#;
        let parsed = parse_config_toml(toml).expect("valid preview toml");
        assert!(parsed.warnings.is_empty(), "unexpected warnings: {:?}", parsed.warnings);
        assert_eq!(parsed.config.preview.max_auto_load_mb, 128);
        assert_eq!(parsed.config.preview.chunk_size_kb, 512);
        assert_eq!(
            parsed.config.preview.quick_view_tab_behavior,
            QuickViewTabBehavior::FocusPreview
        );
        assert!(!parsed.config.preview.quick_view_follow_hover);
        assert!(Config::default().preview.quick_view_follow_hover);

        let unknown = parse_config_toml("[preview]\nbogus = 1\n").expect("valid toml");
        assert!(unknown
            .warnings
            .iter()
            .any(|w| w.contains("preview.bogus")));
    }

    #[test]
    fn drives_config_defaults_round_trip_and_unknown_key_validation() {
        let def = Config::default().drives;
        assert!(def.show_drive_bar);
        assert!(def.show_home);
        assert!(def.show_unmounted);
        assert!(!def.show_ignored);
        assert_eq!(def.click_behavior, DriveClickBehavior::Root);
        assert!(def.hidden_mounts.is_empty());

        let toml = r#"
[drives]
show_drive_bar = false
show_home = false
show_unmounted = true
show_ignored = true
click_behavior = "last_visited"
hidden_mounts = ["/boot/efi", "/mnt/backup"]
"#;
        let parsed = parse_config_toml(toml).expect("valid drives toml");
        assert!(parsed.warnings.is_empty(), "unexpected warnings: {:?}", parsed.warnings);
        assert!(!parsed.config.drives.show_drive_bar);
        assert!(!parsed.config.drives.show_home);
        assert!(parsed.config.drives.show_unmounted);
        assert!(parsed.config.drives.show_ignored);
        assert_eq!(parsed.config.drives.click_behavior, DriveClickBehavior::LastVisited);
        assert_eq!(parsed.config.drives.hidden_mounts, vec!["/boot/efi", "/mnt/backup"]);

        let unknown = parse_config_toml("[drives]\nbogus = true\n").expect("valid toml");
        assert!(unknown
            .warnings
            .iter()
            .any(|w| w.contains("drives.bogus")));
    }

    #[test]
    fn auto_refresh_defaults_true_and_parses_without_warnings() {
        assert!(Config::default().file_browsing.auto_refresh);

        let parsed = parse_config_toml("[file_browsing]\nauto_refresh = false\n")
            .expect("valid file_browsing toml");
        assert!(
            parsed.warnings.is_empty(),
            "unexpected warnings: {:?}",
            parsed.warnings
        );
        assert!(!parsed.config.file_browsing.auto_refresh);
    }

    #[test]
    fn color_config_defaults_round_trip_and_unknown_key_validation() {
        let def = Config::default().color;
        assert_eq!(def.theme_mode, ThemeMode::System);
        assert!(!def.has_custom_colors());

        let toml = r##"
[color]
theme_mode = "dark"
window_bg = "#1E1E2E"
window_fg = "#CDD6F4"
view_bg = "#181825"
view_alt_bg = "#1F1F2F"
view_fg = "#CDD6F4"
accent = "#89B4FA"
selection_bg = "#45475A"
selection_fg = "#FFFFFF"
"##;
        let parsed = parse_config_toml(toml).expect("valid color toml");
        assert!(
            parsed.warnings.is_empty(),
            "unexpected warnings: {:?}",
            parsed.warnings
        );
        assert_eq!(parsed.config.color.theme_mode, ThemeMode::Dark);
        assert!(parsed.config.color.has_custom_colors());
        assert_eq!(
            parsed.config.color.get_custom(CustomColorSlot::Accent),
            Some("#89B4FA")
        );

        let serialized = toml::to_string_pretty(&parsed.config).expect("serialize");
        let reparsed = parse_config_toml(&serialized).expect("reparse");
        assert!(reparsed.warnings.is_empty());
        assert_eq!(reparsed.config.color, parsed.config.color);

        let unknown = parse_config_toml("[color]\nbogus = \"#ffffff\"\n").expect("valid toml");
        assert!(unknown
            .warnings
            .iter()
            .any(|w| w.contains("color.bogus")));
    }

    #[test]
    fn fonts_config_defaults_round_trip_and_unknown_key_validation() {
        let def = FontsConfig::default();
        for &area in FontArea::ALL {
            assert_eq!(def.get(area).trimmed_family(), None);
            assert_eq!(def.get(area).clamped_size(), area.default_size());
            assert!(!def.get(area).is_custom_for(area));
        }

        let toml = r#"
[fonts.file_list]
family = "Inter"
size = 15

[fonts.toolbar]
size = 11

[fonts.previewer]
family = "JetBrains Mono"
size = 16

[fonts.previewer_code]
family = "Fira Code"
size = 14

[fonts.previewer_prose]
family = "Noto Serif"
size = 17
"#;
        let parsed = parse_config_toml(toml).expect("valid fonts toml");
        assert!(
            parsed.warnings.is_empty(),
            "unexpected warnings: {:?}",
            parsed.warnings
        );
        assert_eq!(parsed.config.fonts.file_list.trimmed_family(), Some("Inter"));
        assert_eq!(parsed.config.fonts.file_list.clamped_size(), 15);
        assert_eq!(parsed.config.fonts.toolbar.trimmed_family(), None);
        assert_eq!(parsed.config.fonts.toolbar.clamped_size(), 11);
        assert_eq!(
            parsed.config.fonts.previewer.trimmed_family(),
            Some("JetBrains Mono")
        );
        assert_eq!(parsed.config.fonts.previewer.clamped_size(), 16);
        assert_eq!(
            parsed.config.fonts.previewer_code.trimmed_family(),
            Some("Fira Code")
        );
        assert_eq!(parsed.config.fonts.previewer_code.clamped_size(), 14);
        assert_eq!(
            parsed.config.fonts.previewer_prose.trimmed_family(),
            Some("Noto Serif")
        );
        assert_eq!(parsed.config.fonts.previewer_prose.clamped_size(), 17);

        let serialized = toml::to_string_pretty(&parsed.config).expect("serialize");
        let reparsed = parse_config_toml(&serialized).expect("reparse");
        assert!(reparsed.warnings.is_empty());
        assert_eq!(reparsed.config.fonts, parsed.config.fonts);

        // Size clamping bounds.
        assert_eq!(FontSpec::with_size(2).clamped_size(), MIN_FONT_SIZE);
        assert_eq!(FontSpec::with_size(99).clamped_size(), MAX_FONT_SIZE);

        let unknown = parse_config_toml(
            "[fonts]\nextra = 1\n[fonts.file_list]\nbogus = true\n[fonts.previewer_code]\nbad = 2\n[fonts.previewer_prose]\nfoo = 3\n",
        )
        .expect("valid toml");
        assert!(unknown.warnings.iter().any(|w| w.contains("fonts.extra")));
        assert!(unknown
            .warnings
            .iter()
            .any(|w| w.contains("fonts.file_list.bogus")));
        assert!(unknown
            .warnings
            .iter()
            .any(|w| w.contains("fonts.previewer_code.bad")));
        assert!(unknown
            .warnings
            .iter()
            .any(|w| w.contains("fonts.previewer_prose.foo")));
    }

    #[test]
    fn preview_options_round_trip_without_warnings() {
        let raw = r#"
[preview]
max_auto_load_mb = 64
chunk_size_kb = 512
quick_view_tab_behavior = "focus_preview"
quick_view_follow_hover = false
text_word_wrap = true
code_word_wrap = true
hex_inspector_signed = false
hex_inspector_big_endian = true
persist_sessions = "permanently"
"#;
        let parsed = parse_config_toml(raw).expect("valid preview config");
        assert!(
            parsed.warnings.is_empty(),
            "unexpected warnings: {:?}",
            parsed.warnings
        );
        assert!(parsed.config.preview.text_word_wrap);
        assert!(parsed.config.preview.code_word_wrap);
        assert!(!parsed.config.preview.hex_inspector_signed);
        assert!(parsed.config.preview.hex_inspector_big_endian);
        assert_eq!(
            parsed.config.preview.persist_sessions,
            PreviewSessionPersistence::Permanently
        );

        let serialized = toml::to_string_pretty(&parsed.config).expect("serialize");
        let reparsed = parse_config_toml(&serialized).expect("reparse");
        assert!(reparsed.warnings.is_empty());
        assert_eq!(reparsed.config.preview, parsed.config.preview);

        // Omitting new keys falls back to defaults (persist_sessions defaults to Never).
        let defaults = parse_config_toml("[preview]\n").expect("defaults");
        assert!(!defaults.config.preview.text_word_wrap);
        assert!(!defaults.config.preview.code_word_wrap);
        assert!(defaults.config.preview.hex_inspector_signed);
        assert!(!defaults.config.preview.hex_inspector_big_endian);
        assert_eq!(
            defaults.config.preview.persist_sessions,
            PreviewSessionPersistence::Never
        );

        let until_close = parse_config_toml("[preview]\npersist_sessions = \"until_close\"\n")
            .expect("until_close");
        assert!(until_close.warnings.is_empty());
        assert_eq!(
            until_close.config.preview.persist_sessions,
            PreviewSessionPersistence::UntilClose
        );
        assert!(until_close.config.preview.persist_sessions.keep_in_memory());
        assert!(!until_close.config.preview.persist_sessions.persist_to_disk());
    }
}
