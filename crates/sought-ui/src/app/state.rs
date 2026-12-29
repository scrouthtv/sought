use super::drives::DriveContextMenuState;
use super::message::TopMenu;
use super::pointer::{ContextMenuState, TabContextMenuState};
use crate::icons::IconSet;
use crate::theme::build_iced_theme;
use crate::ui::options::CategoryId;
use crate::ui::panel::ROW_HEIGHT;
use iced::{window, Size, Theme};
use sought_fs::FileEntry;
use sought_theme::AppPalette;
use std::collections::HashSet;

const CHROME_HEIGHT_ESTIMATE: f32 = 220.0;

pub struct OptionsState {
    pub(super) window: Option<window::Id>,
    pub(super) category: CategoryId,
    pub(super) expanded_categories: HashSet<CategoryId>,
}

impl OptionsState {
    fn new() -> Self {
        Self {
            window: None,
            category: CategoryId::FileBrowsing,
            expanded_categories: HashSet::new(),
        }
    }
}

pub struct WindowState {
    pub(super) main: window::Id,
    pub(super) focused: Option<window::Id>,
    pub(super) about: Option<window::Id>,
    pub(super) command_help: Option<window::Id>,
    pub(super) properties: Option<(window::Id, FileEntry)>,
    pub(super) options: OptionsState,
    pub(super) width: f32,
    pub(super) height: f32,
}

impl WindowState {
    pub(super) fn new(main: window::Id, size: Size) -> Self {
        Self {
            main,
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
    pub(super) palette: AppPalette,
    pub(super) theme: Theme,
    pub(super) icons: IconSet,
}

impl Appearance {
    pub(super) fn new(palette: AppPalette, icons: IconSet) -> Self {
        Self {
            palette,
            theme: build_iced_theme(palette),
            icons,
        }
    }
}
