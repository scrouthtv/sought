use crate::icons::IconSet;
use crate::theme::build_iced_theme;
use crate::ui::chrome::{
    view_about_window, view_console_bar, view_help_dropdown, view_icon_bar, view_menu_bar,
};
use crate::ui::panel::{view_panel, ROW_HEIGHT};
use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::scrollable;
use iced::widget::{column, row, stack, Id};
use iced::{window, Element, Length, Padding, Size, Subscription, Task, Theme};
use sought_fs::{FileEntry, FileSystem, LocalFs};
use sought_theme::{detect_theme, AppPalette};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const CONSOLE_INPUT_ID: &str = "sought-console-input";
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);
const SCROLL_LOOKAHEAD_ROWS: f32 = 3.0;
const CHROME_HEIGHT_ESTIMATE: f32 = 150.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    fn toggle(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

pub struct PanelState {
    pub cwd: PathBuf,
    pub entries: Vec<FileEntry>,
    pub cursor: usize,
    pub error: Option<String>,
    pub scroll_id: Id,
    scroll_y: f32,
    viewport_height: f32,
}

impl PanelState {
    fn new(fs: &dyn FileSystem, initial_path: PathBuf, scroll_id: &'static str) -> Self {
        let mut state = Self {
            cwd: initial_path.clone(),
            entries: Vec::new(),
            cursor: 0,
            error: None,
            scroll_id: Id::new(scroll_id),
            scroll_y: 0.0,
            viewport_height: 0.0,
        };
        state.load(fs, initial_path);
        state
    }

    fn load(&mut self, fs: &dyn FileSystem, target: PathBuf) {
        match fs.read_directory(&target) {
            Ok(entries) => {
                self.cwd = target;
                self.entries = entries;
                self.cursor = 0;
                self.error = None;
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn reload(&mut self, fs: &dyn FileSystem) {
        let prev_name = self.entries.get(self.cursor).map(|e| e.display_file_name());
        let target = self.cwd.clone();
        match fs.read_directory(&target) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
                self.cursor = prev_name
                    .and_then(|name| {
                        self.entries
                            .iter()
                            .position(|e| e.display_file_name() == name)
                    })
                    .unwrap_or(0)
                    .min(self.entries.len().saturating_sub(1));
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn go_up(&mut self, fs: &dyn FileSystem) {
        let Some(parent) = self.cwd.parent().map(PathBuf::from) else {
            return;
        };
        let prev_dir_name = self
            .cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        match fs.read_directory(&parent) {
            Ok(entries) => {
                self.cwd = parent;
                self.entries = entries;
                self.error = None;
                self.cursor = prev_dir_name
                    .and_then(|name| {
                        self.entries
                            .iter()
                            .position(|e| e.display_file_name() == name)
                    })
                    .unwrap_or(0);
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn scroll_cursor_into_view(&mut self, fallback_view_h: f32) -> Task<Message> {
        let view_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            fallback_view_h
        };
        let content_h = self.entries.len() as f32 * ROW_HEIGHT;
        let max_scroll = (content_h - view_h).max(0.0);

        let margin = SCROLL_LOOKAHEAD_ROWS * ROW_HEIGHT;
        let row_top = self.cursor as f32 * ROW_HEIGHT;
        let row_bottom = row_top + ROW_HEIGHT;

        let new_y = if row_bottom > self.scroll_y + view_h - margin {
            (row_bottom - view_h + margin).clamp(0.0, max_scroll)
        } else if row_top < self.scroll_y + margin {
            (row_top - margin).clamp(0.0, max_scroll)
        } else {
            self.scroll_y
        };

        if (new_y - self.scroll_y).abs() < 0.5 {
            return Task::none();
        }

        self.scroll_y = new_y;
        operation::scroll_to(
            self.scroll_id.clone(),
            AbsoluteOffset { x: 0.0, y: new_y },
        )
    }

    fn scroll_to_top(&mut self) -> Task<Message> {
        self.scroll_y = 0.0;
        operation::scroll_to(
            self.scroll_id.clone(),
            AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    RowClicked(Side, usize),
    PanelFocused(Side),
    PanelScrolled(Side, scrollable::Viewport),
    WindowResized(window::Id, f32),
    WindowClosed(window::Id),
    ConsoleChanged(String),
    ConsoleFocused,
    ToggleHelpMenu,
    CloseHelpMenu,
    OpenAbout,
    CloseAbout,
    ReloadActive,
    KeyPressed(Key, Modifiers),
}

pub struct Sought {
    main_window: window::Id,
    about_window: Option<window::Id>,
    fs: Box<dyn FileSystem>,
    left: PanelState,
    right: PanelState,
    active: Side,
    console_input: String,
    console_focused: bool,
    help_menu_open: bool,
    palette: AppPalette,
    theme: Theme,
    icons: IconSet,
    last_click: Option<(Side, usize, Instant)>,
    window_height: f32,
}

impl Sought {
    pub fn new() -> (Self, Task<Message>) {
        let theme_info = detect_theme();
        let palette = theme_info.palette;
        let theme = build_iced_theme(palette);
        let icons = IconSet::load(theme_info.icon_theme.as_deref(), palette.is_dark);

        let fs: Box<dyn FileSystem> = Box::new(LocalFs);
        let fallback_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let left_start = dirs::home_dir().unwrap_or_else(|| fallback_cwd.clone());
        let right_start = root_dir().unwrap_or(fallback_cwd);

        let (main_window, open_main) = window::open(window::Settings {
            maximized: true,
            ..Default::default()
        });

        let app = Self {
            main_window,
            about_window: None,
            left: PanelState::new(fs.as_ref(), left_start, "panel-left-scroll"),
            right: PanelState::new(fs.as_ref(), right_start, "panel-right-scroll"),
            fs,
            active: Side::Left,
            console_input: String::new(),
            console_focused: false,
            help_menu_open: false,
            palette,
            theme,
            icons,
            last_click: None,
            window_height: 768.0,
        };

        (app, open_main.discard())
    }

    pub fn title(&self, window: window::Id) -> String {
        if Some(window) == self.about_window {
            "About sought".to_string()
        } else {
            "sought".to_string()
        }
    }

    pub fn theme(&self, _window: window::Id) -> Theme {
        self.theme.clone()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed { key, modifiers, .. } => {
                Some(Message::KeyPressed(key, modifiers))
            }
            _ => None,
        });

        let resizes =
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size.height));
        let closes = window::close_events().map(Message::WindowClosed);

        Subscription::batch([keys, resizes, closes])
    }

    fn fallback_viewport_height(&self) -> f32 {
        (self.window_height - CHROME_HEIGHT_ESTIMATE).max(ROW_HEIGHT * 4.0)
    }

    fn active_panel_mut(&mut self) -> &mut PanelState {
        match self.active {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    fn active_panel(&self) -> &PanelState {
        match self.active {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn enter_selected(&mut self) -> Task<Message> {
        let fallback_h = self.fallback_viewport_height();
        let fs = self.fs.as_ref();
        let panel = match self.active {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        };

        let Some(entry) = panel.entries.get(panel.cursor).cloned() else {
            return Task::none();
        };

        if entry.kind == sought_fs::EntryKind::Parent {
            panel.go_up(fs);
            return panel.scroll_cursor_into_view(fallback_h);
        } else if entry.kind.is_dir_like() {
            panel.load(fs, entry.path);
            return panel.scroll_to_top();
        }

        Task::none()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::PanelFocused(side) => {
                self.active = side;
                self.console_focused = false;
                self.help_menu_open = false;
                Task::none()
            }
            Message::PanelScrolled(side, viewport) => {
                let panel = match side {
                    Side::Left => &mut self.left,
                    Side::Right => &mut self.right,
                };
                panel.scroll_y = viewport.absolute_offset().y;
                panel.viewport_height = viewport.bounds().height;
                Task::none()
            }
            Message::WindowResized(id, height) => {
                if id == self.main_window {
                    self.window_height = height;
                }
                Task::none()
            }
            Message::WindowClosed(id) => {
                if Some(id) == self.about_window {
                    self.about_window = None;
                    Task::none()
                } else if id == self.main_window {
                    iced::exit()
                } else {
                    Task::none()
                }
            }
            Message::RowClicked(side, idx) => {
                self.active = side;
                self.console_focused = false;
                self.help_menu_open = false;

                let panel = self.active_panel_mut();
                if idx < panel.entries.len() {
                    panel.cursor = idx;
                }

                let now = Instant::now();
                let is_double_click = self
                    .last_click
                    .map(|(s, i, t)| s == side && i == idx && now.duration_since(t) <= DOUBLE_CLICK_WINDOW)
                    .unwrap_or(false);

                if is_double_click {
                    self.last_click = None;
                    return self.enter_selected();
                } else {
                    self.last_click = Some((side, idx, now));
                }

                Task::none()
            }
            Message::ConsoleChanged(value) => {
                self.console_input = value;
                Task::none()
            }
            Message::ConsoleFocused => {
                self.console_focused = true;
                self.help_menu_open = false;
                Task::none()
            }
            Message::ToggleHelpMenu => {
                self.help_menu_open = !self.help_menu_open;
                Task::none()
            }
            Message::CloseHelpMenu => {
                self.help_menu_open = false;
                Task::none()
            }
            Message::OpenAbout => {
                self.help_menu_open = false;
                if let Some(id) = self.about_window {
                    window::gain_focus(id)
                } else {
                    let (id, task) = window::open(window::Settings {
                        size: Size::new(400.0, 190.0),
                        resizable: false,
                        position: window::Position::Centered,
                        ..Default::default()
                    });
                    self.about_window = Some(id);
                    task.discard()
                }
            }
            Message::CloseAbout => {
                if let Some(id) = self.about_window.take() {
                    window::close(id)
                } else {
                    Task::none()
                }
            }
            Message::ReloadActive => {
                self.help_menu_open = false;
                let fs = self.fs.as_ref();
                match self.active {
                    Side::Left => self.left.reload(fs),
                    Side::Right => self.right.reload(fs),
                }
                Task::none()
            }
            Message::KeyPressed(key, modifiers) => self.handle_key(key, modifiers),
        }
    }

    fn handle_key(&mut self, key: Key, modifiers: Modifiers) -> Task<Message> {
        if matches!(key, Key::Named(Named::Escape)) {
            if let Some(id) = self.about_window.take() {
                return window::close(id);
            }
            self.help_menu_open = false;
            self.console_focused = false;
            return Task::none();
        }

        if modifiers.control() && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("r")) {
            let fs = self.fs.as_ref();
            match self.active {
                Side::Left => self.left.reload(fs),
                Side::Right => self.right.reload(fs),
            }
            return Task::none();
        }

        if self.console_focused {
            return Task::none();
        }

        match key {
            Key::Named(Named::Tab) => {
                self.active = self.active.toggle();
                Task::none()
            }
            Key::Named(Named::ArrowUp) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if panel.cursor > 0 {
                    panel.cursor -= 1;
                    return panel.scroll_cursor_into_view(fallback_h);
                }
                Task::none()
            }
            Key::Named(Named::ArrowDown) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if panel.cursor + 1 < panel.entries.len() {
                    panel.cursor += 1;
                    return panel.scroll_cursor_into_view(fallback_h);
                }
                Task::none()
            }
            Key::Named(Named::Home) => {
                let panel = self.active_panel_mut();
                if !panel.entries.is_empty() {
                    panel.cursor = 0;
                    return panel.scroll_to_top();
                }
                Task::none()
            }
            Key::Named(Named::End) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if !panel.entries.is_empty() {
                    panel.cursor = panel.entries.len() - 1;
                    return panel.scroll_cursor_into_view(fallback_h);
                }
                Task::none()
            }
            Key::Named(Named::Enter) => self.enter_selected(),
            Key::Named(Named::Backspace) => {
                let fallback_h = self.fallback_viewport_height();
                let fs = self.fs.as_ref();
                let panel = match self.active {
                    Side::Left => &mut self.left,
                    Side::Right => &mut self.right,
                };
                panel.go_up(fs);
                panel.scroll_cursor_into_view(fallback_h)
            }
            _ => Task::none(),
        }
    }

    pub fn view(&self, window: window::Id) -> Element<'_, Message> {
        if Some(window) == self.about_window {
            return view_about_window(self.palette);
        }

        let menu_bar = view_menu_bar(self.palette);
        let icon_bar = view_icon_bar(self.palette, &self.icons);

        let left_panel = view_panel(
            Side::Left,
            &self.left,
            self.active == Side::Left,
            self.palette,
            &self.icons,
        );
        let right_panel = view_panel(
            Side::Right,
            &self.right,
            self.active == Side::Right,
            self.palette,
            &self.icons,
        );

        let panels = row![left_panel, right_panel]
            .spacing(6)
            .padding(6)
            .width(Length::Fill)
            .height(Length::Fill);

        let active_cwd = self.active_panel().cwd.to_string_lossy().into_owned();
        let console_bar = view_console_bar(&active_cwd, &self.console_input, self.palette);

        let base: Element<'_, Message> = column![menu_bar, icon_bar, panels, console_bar]
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::ZERO)
            .into();

        if self.help_menu_open {
            stack![base, view_help_dropdown(self.palette)].into()
        } else {
            base
        }
    }
}

fn root_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(PathBuf::from("C:\\"))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from("/"))
    }
}
