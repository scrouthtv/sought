use super::drives::DriveContextMenuState;
use super::message::TopMenu;
use super::pointer::{ContextMenuState, TabContextMenuState};
use crate::activation::LaunchActivation;
use crate::icons::IconSet;
use std::sync::Arc;
use crate::theme::build_iced_theme;
use crate::ui::options::CategoryId;
use crate::ui::panel::ROW_HEIGHT;
use iced::{window, Size, Theme};
use sought_config::{ColorConfig, CustomColorSlot, ThemeMode};
use sought_fs::FileEntry;
use sought_theme::{AppPalette, PaletteOverrides, Rgb};
use std::collections::{HashMap, HashSet};

const CHROME_HEIGHT_ESTIMATE: f32 = 220.0;

pub struct OptionsState {
    pub(super) window: Option<window::Id>,
    pub(super) category: CategoryId,
    pub(super) expanded_categories: HashSet<CategoryId>,
    pub(super) color_inputs: HashMap<CustomColorSlot, String>,
    pub(super) open_dropdown_count: usize,
    pub(super) dropdown_reset_gen: u64,
}

impl OptionsState {
    fn new() -> Self {
        Self {
            window: None,
            category: CategoryId::FileBrowsing,
            expanded_categories: HashSet::new(),
            color_inputs: HashMap::new(),
            open_dropdown_count: 0,
            dropdown_reset_gen: 0,
        }
    }

    pub(super) fn sync_color_inputs(&mut self, color: &ColorConfig) {
        self.color_inputs.clear();
        for &slot in CustomColorSlot::ALL {
            if let Some(hex) = color.get_custom(slot) {
                self.color_inputs.insert(slot, hex.to_string());
            }
        }
    }
}

pub struct WindowState {
    pub(super) main: window::Id,
    pub(super) main_hwnd: Option<isize>,
    pub(super) activation: Arc<dyn LaunchActivation>,
    pub(super) focused: Option<window::Id>,
    pub(super) about: Option<window::Id>,
    pub(super) command_help: Option<window::Id>,
    pub(super) properties: Option<(window::Id, FileEntry)>,
    pub(super) options: OptionsState,
    pub(super) width: f32,
    pub(super) height: f32,
}

impl WindowState {
    pub(super) fn new(
        main: window::Id,
        size: Size,
        activation: Arc<dyn LaunchActivation>,
    ) -> Self {
        Self {
            main,
            main_hwnd: None,
            activation,
            focused: Some(main),
            about: None,
            command_help: None,
            properties: None,
            options: OptionsState::new(),
            width: size.width,
            height: size.height,
        }
    }

    pub fn main_window_id(&self) -> window::Id {
        self.main
    }

    pub fn focused_window(&self) -> Option<window::Id> {
        self.focused
    }

    pub fn options_window(&self) -> Option<window::Id> {
        self.options.window
    }

    pub fn options_dropdown_open(&self) -> bool {
        self.options.open_dropdown_count > 0
    }

    pub fn about_window(&self) -> Option<window::Id> {
        self.about
    }

    pub fn command_help_window(&self) -> Option<window::Id> {
        self.command_help
    }

    pub fn properties_window(&self) -> Option<(window::Id, &FileEntry)> {
        self.properties.as_ref().map(|(id, e)| (*id, e))
    }

    pub(super) fn fallback_viewport_height(&self) -> f32 {
        (self.height - CHROME_HEIGHT_ESTIMATE).max(ROW_HEIGHT * 4.0)
    }

    pub(super) fn on_focused(&mut self, id: window::Id) {
        self.focused = Some(id);
    }

    pub(super) fn on_unfocused(&mut self, id: window::Id) {
        if self.focused == Some(id) {
            self.focused = None;
        }
    }

    pub(super) fn on_resized(&mut self, id: window::Id, width: f32, height: f32) {
        if id == self.main {
            self.width = width;
            self.height = height;
        }
    }

    pub(super) fn title_for(&self, window: window::Id) -> Option<String> {
        if Some(window) == self.about {
            return Some("About sought".to_string());
        }
        if Some(window) == self.command_help {
            return Some("Command Line Help".to_string());
        }
        if let Some((id, entry)) = &self.properties
            && window == *id
        {
            return Some(format!("Properties - {}", entry.display_file_name()));
        }
        if Some(window) == self.options.window {
            return Some("Options".to_string());
        }
        None
    }
}

#[derive(Default)]
pub struct MenuState {
    pub(super) open: Option<TopMenu>,
    pub(super) context: Option<ContextMenuState>,
    pub(super) tab_context: Option<TabContextMenuState>,
    pub(super) drive_context: Option<DriveContextMenuState>,
    pub(super) open_with_gen: u64,
}

impl MenuState {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub fn open_menu(&self) -> Option<TopMenu> {
        self.open
    }

    pub fn context_menu(&self) -> Option<&ContextMenuState> {
        self.context.as_ref()
    }

    pub fn tab_context_menu(&self) -> Option<&TabContextMenuState> {
        self.tab_context.as_ref()
    }

    pub fn drive_context_menu(&self) -> Option<&DriveContextMenuState> {
        self.drive_context.as_ref()
    }

    pub(super) fn close_all(&mut self) {
        self.open = None;
        self.context = None;
        self.tab_context = None;
        self.drive_context = None;
    }
}

pub struct Appearance {
    pub(super) system_palette: AppPalette,
    pub(super) palette: AppPalette,
    pub(super) theme: Theme,
    pub(super) icons: IconSet,
}

impl Appearance {
    pub(super) fn new(system_palette: AppPalette, icons: IconSet) -> Self {
        Self {
            system_palette,
            palette: system_palette,
            theme: build_iced_theme(system_palette),
            icons,
        }
    }

    pub(super) fn base_palette(&self, mode: ThemeMode) -> AppPalette {
        match mode {
            ThemeMode::System => self.system_palette,
            ThemeMode::Light => AppPalette::default_light(),
            ThemeMode::Dark => AppPalette::default_dark(),
        }
    }

    pub(super) fn apply_color_config(&mut self, color: &ColorConfig) {
        let base = self.base_palette(color.theme_mode);
        let overrides = PaletteOverrides {
            window_bg: color.window_bg.as_deref().and_then(Rgb::from_hex),
            window_fg: color.window_fg.as_deref().and_then(Rgb::from_hex),
            view_bg: color.view_bg.as_deref().and_then(Rgb::from_hex),
            view_alt_bg: color.view_alt_bg.as_deref().and_then(Rgb::from_hex),
            view_fg: color.view_fg.as_deref().and_then(Rgb::from_hex),
            accent: color.accent.as_deref().and_then(Rgb::from_hex),
            selection_bg: color.selection_bg.as_deref().and_then(Rgb::from_hex),
            selection_fg: color.selection_fg.as_deref().and_then(Rgb::from_hex),
        };
        self.palette = base.with_overrides(&overrides);
        self.theme = build_iced_theme(self.palette);
    }
}
