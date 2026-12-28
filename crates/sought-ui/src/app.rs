use crate::icons::IconSet;
use crate::launcher;
use crate::theme::build_iced_theme;
use crate::ui::chrome::{
    view_about_window, view_configuration_dropdown, view_console_bar, view_dialog_window,
    view_help_dropdown, view_icon_bar, view_mark_dropdown, view_menu_bar, view_progress_window,
};
use crate::ui::context_menu::{
    view_context_menu, view_hold_indicator, view_properties_window,
};
use crate::ui::options::{view_options_window, CategoryId};
use crate::ui::panel::{view_panel, ROW_HEIGHT};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{self, Key, Location, Modifiers};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::scrollable;
use iced::widget::{column, row, stack, Id};
use iced::{
    event, mouse, time, window, Element, Event, Length, Padding, Point, Size, Subscription, Task,
    Theme,
};
use sought_config::{
    load_or_init, Config, ConfigStore, NullConfigStore, QuickFilterCase, QuickFilterShortcut,
    ResizableColumn, TomlFileStore,
};
use sought_fs::{
    matches_filter_with_case, sort_entries_by, start_copy, start_move, EntryKind, FileEntry,
    FileOpKind, FileOpProgress, FileOpState, FileOperation, FileSystem, LocalFs, SortKey,
    SortOrder, SortSpec,
};
use sought_theme::{detect_theme, AppPalette};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const CONSOLE_INPUT_ID: &str = "sought-console-input";
pub const DIALOG_INPUT_ID: &str = "sought-dialog-input";
pub const FILTER_INPUT_ID: &str = "sought-filter-input";
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);
const RIGHT_HOLD_DURATION: Duration = Duration::from_secs(1);
const RIGHT_HOLD_TICK: Duration = Duration::from_millis(33);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopMenu {
    Mark,
    Configuration,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RightDragState {
    side: Side,
    mark: bool,
    last_idx: usize,
    started_at: Instant,
    hold_progress: f32,
    moved: bool,
}

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub side: Side,
    pub position: Point,
    pub target_entry: Option<FileEntry>,
    pub new_submenu_open: bool,
}

#[derive(Debug, Clone)]
pub enum Dialog {
    CreateDir { input: String },
    CreateFile { input: String },
    Copy { sources: Vec<PathBuf>, dest: String },
    Move { sources: Vec<PathBuf>, dest: String },
    OpenWith { path: PathBuf, app: String },
    Delete { targets: Vec<PathBuf> },
}

pub struct PanelState {
    pub fs: Arc<dyn FileSystem>,
    pub cwd: PathBuf,
    all_entries: Vec<FileEntry>,
    pub entries: Vec<FileEntry>,
    pub filter: String,
    pub filter_active: bool,
    pub cursor: usize,
    pub marked: HashSet<PathBuf>,
    pub sort: SortSpec,
    pub error: Option<String>,
    pub scroll_id: Id,
    scroll_y: f32,
    viewport_height: f32,
}

impl PanelState {
    fn new(fs: Arc<dyn FileSystem>, initial_path: PathBuf, scroll_id: &'static str) -> Self {
        let mut state = Self {
            fs,
            cwd: initial_path.clone(),
            all_entries: Vec::new(),
            entries: Vec::new(),
            filter: String::new(),
            filter_active: false,
            cursor: 0,
            marked: HashSet::new(),
            sort: SortSpec::default(),
            error: None,
            scroll_id: Id::new(scroll_id),
            scroll_y: 0.0,
            viewport_height: 0.0,
        };
        state.load(initial_path);
        state
    }

    fn load(&mut self, target: PathBuf) {
        match self.fs.read_directory(&target) {
            Ok(mut entries) => {
                sort_entries_by(&mut entries, self.sort);
                self.cwd = target;
                self.all_entries = entries.clone();
                self.entries = entries;
                self.filter.clear();
                self.filter_active = false;
                self.cursor = 0;
                self.marked.clear();
                self.error = None;
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn reload(&mut self, case_mode: QuickFilterCase) {
        let prev_name = self.entries.get(self.cursor).map(|e| e.display_file_name());
        let target = self.cwd.clone();
        match self.fs.read_directory(&target) {
            Ok(mut entries) => {
                sort_entries_by(&mut entries, self.sort);
                let existing: HashSet<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
                self.marked.retain(|p| existing.contains(p));
                self.all_entries = entries;
                self.error = None;
                self.apply_filter(case_mode);
                if let Some(name) = prev_name {
                    self.select_by_name(&name);
                }
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn set_sort(&mut self, key: SortKey, case_mode: QuickFilterCase) {
        if self.sort.key == key {
            self.sort.order = self.sort.order.toggle();
        } else {
            self.sort.key = key;
            self.sort.order = SortOrder::Asc;
        }
        let prev_name = self.entries.get(self.cursor).map(|e| e.display_file_name());
        sort_entries_by(&mut self.all_entries, self.sort);
        self.apply_filter(case_mode);
        if let Some(name) = prev_name {
            self.select_by_name(&name);
        }
    }

    pub fn apply_filter(&mut self, case_mode: QuickFilterCase) {
        let prev_name = self.entries.get(self.cursor).map(|e| e.display_file_name());
        if self.filter.is_empty() {
            self.entries = self.all_entries.clone();
        } else {
            let query = self.filter.as_str();
            let case_sensitive = case_mode.is_case_sensitive(query);
            self.entries = self
                .all_entries
                .iter()
                .filter(|e| {
                    e.kind == EntryKind::Parent
                        || matches_filter_with_case(query, &e.display_file_name(), case_sensitive)
                })
                .cloned()
                .collect();
        }
        self.cursor = prev_name
            .and_then(|name| {
                self.entries
                    .iter()
                    .position(|e| e.display_file_name() == name)
            })
            .unwrap_or(0)
            .min(self.entries.len().saturating_sub(1));
    }

    pub fn set_filter(&mut self, query: String, case_mode: QuickFilterCase) {
        self.filter = query;
        self.apply_filter(case_mode);
    }

    pub fn clear_filter(&mut self) {
        let prev_name = self.entries.get(self.cursor).map(|e| e.display_file_name());
        self.filter.clear();
        self.filter_active = false;
        self.entries = self.all_entries.clone();
        self.cursor = prev_name
            .and_then(|name| {
                self.entries
                    .iter()
                    .position(|e| e.display_file_name() == name)
            })
            .unwrap_or(0)
            .min(self.entries.len().saturating_sub(1));
    }

    pub fn filtered_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind != EntryKind::Parent)
            .count()
    }

    pub fn total_count(&self) -> usize {
        self.all_entries
            .iter()
            .filter(|e| e.kind != EntryKind::Parent)
            .count()
    }

    fn select_by_name(&mut self, name: &str) {
        if let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.display_file_name() == name)
        {
            self.cursor = idx;
        }
    }

    fn go_up(&mut self) {
        let Some(parent) = self.cwd.parent().map(PathBuf::from) else {
            return;
        };
        let prev_dir_name = self
            .cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        match self.fs.read_directory(&parent) {
            Ok(mut entries) => {
                sort_entries_by(&mut entries, self.sort);
                self.cwd = parent;
                self.all_entries = entries.clone();
                self.entries = entries;
                self.filter.clear();
                self.filter_active = false;
                self.marked.clear();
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

    pub fn toggle_mark(&mut self, idx: usize) -> Option<bool> {
        let entry = self.entries.get(idx)?;
        if entry.kind == EntryKind::Parent {
            return None;
        }
        if self.marked.remove(&entry.path) {
            Some(false)
        } else {
            self.marked.insert(entry.path.clone());
            Some(true)
        }
    }

    pub fn set_mark(&mut self, idx: usize, marked: bool) {
        let Some(entry) = self.entries.get(idx) else {
            return;
        };
        if entry.kind == EntryKind::Parent {
            return;
        }
        if marked {
            self.marked.insert(entry.path.clone());
        } else {
            self.marked.remove(&entry.path);
        }
    }

    pub fn set_mark_range(&mut self, from: usize, to: usize, marked: bool) {
        if self.entries.is_empty() {
            return;
        }
        let max_idx = self.entries.len() - 1;
        let start = from.min(to).min(max_idx);
        let end = from.max(to).min(max_idx);
        for idx in start..=end {
            self.set_mark(idx, marked);
        }
    }

    pub fn select_all(&mut self) {
        self.marked.clear();
        for entry in &self.entries {
            if entry.kind != EntryKind::Parent {
                self.marked.insert(entry.path.clone());
            }
        }
    }

    pub fn select_none(&mut self) {
        self.marked.clear();
    }

    /// Match files with the same non-empty extension (case-insensitive).
    /// No-op on directories or extensionless files.
    pub fn select_same_extension(&mut self) {
        let Some(cursor_entry) = self.entries.get(self.cursor) else {
            return;
        };
        if cursor_entry.kind.is_dir_like() || cursor_entry.ext.is_empty() {
            return;
        }
        let target_ext = cursor_entry.ext.to_lowercase();
        for entry in &self.entries {
            if !entry.kind.is_dir_like() && entry.ext.to_lowercase() == target_ext {
                self.marked.insert(entry.path.clone());
            }
        }
    }

    /// Marked items in display order, or the single cursor item if nothing is marked.
    pub fn operation_targets(&self) -> Vec<PathBuf> {
        if !self.marked.is_empty() {
            return self
                .entries
                .iter()
                .filter(|e| e.kind != EntryKind::Parent && self.marked.contains(&e.path))
                .map(|e| e.path.clone())
                .collect();
        }
        match self.entries.get(self.cursor) {
            Some(e) if e.kind != EntryKind::Parent => vec![e.path.clone()],
            _ => Vec::new(),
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
    RowRightClicked(Side, usize),
    RowHovered(Side, usize),
    RightDragEnded,
    RightHoldTick,
    CursorMoved(Point),
    CloseContextMenu,
    ContextToggleNewSubmenu,
    ContextShowNewSubmenu,
    ContextOpenWith,
    ContextDelete,
    ContextProperties,
    ContextNewFolder,
    ContextNewFile,
    CloseProperties,
    SortColumnClicked(Side, SortKey),
    BreadcrumbClicked(Side, PathBuf),
    PanelFocused(Side),
    PanelScrolled(Side, scrollable::Viewport),
    WindowResized(window::Id, f32, f32),
    WindowClosed(window::Id),
    ConsoleChanged(String),
    ConsoleFocused,
    FilterChanged(String),
    FilterClose,
    ToggleMenu(TopMenu),
    CloseMenus,
    SelectAll,
    SelectNone,
    SelectSameExtension,
    OpenOptions,
    CloseOptions,
    SelectOptionsCategory(CategoryId),
    SetOpenFolderOnSingleClick(bool),
    SetQuickFilterCase(QuickFilterCase),
    SetQuickFilterShortcut(QuickFilterShortcut),
    SetColumnWidth(ResizableColumn, u32),
    ColumnResizeStart(ResizableColumn, f32),
    ColumnResizeMove(f32),
    ColumnResizeEnd,
    OpenAbout,
    CloseAbout,
    DialogInputChanged(String),
    DialogConfirm,
    DialogCancel,
    PollActiveOp,
    CancelActiveOp,
    ReloadActive,
    KeyPressed(Key, Physical, Location, Modifiers),
}

#[derive(Debug, Clone, Copy)]
struct ColResizeState {
    col: ResizableColumn,
    dir: f32,
    start_x: Option<f32>,
    start_width: u32,
}

pub struct Sought {
    main_window: window::Id,
    about_window: Option<window::Id>,
    properties_window: Option<(window::Id, FileEntry)>,
    options_window: Option<window::Id>,
    options_category: CategoryId,
    expanded_categories: HashSet<CategoryId>,
    config_store: Box<dyn ConfigStore>,
    config: Config,
    config_warnings: Vec<String>,
    config_error: Option<String>,
    dialog: Option<(window::Id, Dialog)>,
    active_op: Option<(window::Id, FileOperation, FileOpProgress)>,
    left: PanelState,
    right: PanelState,
    active: Side,
    console_input: String,
    console_focused: bool,
    open_menu: Option<TopMenu>,
    palette: AppPalette,
    theme: Theme,
    icons: IconSet,
    last_click: Option<(Side, usize, Instant)>,
    right_drag: Option<RightDragState>,
    context_menu: Option<ContextMenuState>,
    last_cursor_pos: Point,
    col_resize: Option<ColResizeState>,
    window_width: f32,
    window_height: f32,
}

impl Sought {
    pub fn new() -> (Self, Task<Message>) {
        let theme_info = detect_theme();
        let palette = theme_info.palette;
        let theme = build_iced_theme(palette);
        let mut icons = IconSet::load(theme_info.icon_theme.as_deref(), palette.is_dark);

        let config_store: Box<dyn ConfigStore> = match TomlFileStore::default_path() {
            Some(path) => Box::new(TomlFileStore::new(path)),
            None => Box::new(NullConfigStore),
        };
        let (config, config_warnings, config_error) = load_or_init(config_store.as_ref());

        let left_fs: Arc<dyn FileSystem> = Arc::new(LocalFs);
        let right_fs: Arc<dyn FileSystem> = Arc::clone(&left_fs);
        let fallback_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let left_start = dirs::home_dir().unwrap_or_else(|| fallback_cwd.clone());
        let right_start = root_dir().unwrap_or(fallback_cwd);

        let left = PanelState::new(left_fs, left_start, "panel-left-scroll");
        let right = PanelState::new(right_fs, right_start, "panel-right-scroll");
        icons.warm_cache(&left.entries);
        icons.warm_cache(&right.entries);

        let (main_window, open_main) = window::open(window::Settings {
            maximized: true,
            ..Default::default()
        });

        let app = Self {
            main_window,
            about_window: None,
            properties_window: None,
            options_window: None,
            options_category: CategoryId::FileBrowsing,
            expanded_categories: HashSet::new(),
            config_store,
            config,
            config_warnings,
            config_error,
            dialog: None,
            active_op: None,
            left,
            right,
            active: Side::Left,
            console_input: String::new(),
            console_focused: false,
            open_menu: None,
            palette,
            theme,
            icons,
            last_click: None,
            right_drag: None,
            context_menu: None,
            last_cursor_pos: Point::ORIGIN,
            col_resize: None,
            window_width: 1280.0,
            window_height: 768.0,
        };

        (app, open_main.discard())
    }

    pub fn title(&self, window: window::Id) -> String {
        if Some(window) == self.about_window {
            return "About sought".to_string();
        }
        if let Some((id, entry)) = &self.properties_window {
            if window == *id {
                return format!("Properties - {}", entry.display_file_name());
            }
        }
        if Some(window) == self.options_window {
            return "Options".to_string();
        }
        if let Some((id, dialog)) = &self.dialog {
            if window == *id {
                return match dialog {
                    Dialog::CreateDir { .. } => "Create folder",
                    Dialog::CreateFile { .. } => "Create & edit file",
                    Dialog::Copy { .. } => "Copy",
                    Dialog::Move { .. } => "Move",
                    Dialog::OpenWith { .. } => "Open with",
                    Dialog::Delete { .. } => "Confirm delete",
                }
                .to_string();
            }
        }
        if let Some((id, _, prog)) = &self.active_op {
            if window == *id {
                return match prog.kind {
                    FileOpKind::Copy => "Copying...",
                    FileOpKind::Move => "Moving...",
                }
                .to_string();
            }
        }
        "sought".to_string()
    }

    pub fn theme(&self, _window: window::Id) -> Theme {
        self.theme.clone()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key,
                physical_key,
                location,
                modifiers,
                ..
            } => Some(Message::KeyPressed(key, physical_key, location, modifiers)),
            _ => None,
        });

        let resizes = window::resize_events()
            .map(|(id, size)| Message::WindowResized(id, size.width, size.height));
        let closes = window::close_events().map(Message::WindowClosed);
        let cursor = event::listen_with(|evt, _status, _id| match evt {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                Some(Message::CursorMoved(position))
            }
            _ => None,
        });

        let mut subs = vec![keys, resizes, closes, cursor];
        if self.active_op.is_some() {
            subs.push(time::every(Duration::from_millis(50)).map(|_| Message::PollActiveOp));
        }
        if let Some(drag) = self.right_drag {
            subs.push(event::listen_with(|evt, _status, _id| match evt {
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))
                | Event::Window(window::Event::Unfocused) => Some(Message::RightDragEnded),
                _ => None,
            }));
            if !drag.moved {
                subs.push(time::every(RIGHT_HOLD_TICK).map(|_| Message::RightHoldTick));
            }
        }
        if self.col_resize.is_some() {
            subs.push(event::listen_with(|evt, _status, _id| match evt {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::ColumnResizeMove(position.x))
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | Event::Window(window::Event::Unfocused) => Some(Message::ColumnResizeEnd),
                _ => None,
            }));
        }
        Subscription::batch(subs)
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

    fn inactive_panel(&self) -> &PanelState {
        match self.active {
            Side::Left => &self.right,
            Side::Right => &self.left,
        }
    }

    fn warm_active_icons(&mut self) {
        let entries = match self.active {
            Side::Left => &self.left.entries,
            Side::Right => &self.right.entries,
        };
        self.icons.warm_cache(entries);
    }

    fn enter_selected(&mut self) -> Task<Message> {
        let fallback_h = self.fallback_viewport_height();
        let panel = self.active_panel_mut();

        let Some(entry) = panel.entries.get(panel.cursor).cloned() else {
            return Task::none();
        };

        if entry.kind == EntryKind::Parent {
            panel.go_up();
            let task = panel.scroll_cursor_into_view(fallback_h);
            self.warm_active_icons();
            return task;
        } else if entry.kind.is_dir_like() {
            panel.load(entry.path);
            let task = panel.scroll_to_top();
            self.warm_active_icons();
            return task;
        }

        Task::none()
    }

    fn open_dialog(&mut self, dialog: Dialog) -> Task<Message> {
        self.open_menu = None;
        if let Some((old_id, _)) = self.dialog.take() {
            let (id, open_task) = window::open(window::Settings {
                size: Size::new(460.0, 150.0),
                resizable: false,
                position: window::Position::Centered,
                ..Default::default()
            });
            self.dialog = Some((id, dialog));
            return Task::batch([
                window::close(old_id),
                open_task.discard(),
                operation::focus(Id::new(DIALOG_INPUT_ID)),
            ]);
        }

        let (id, open_task) = window::open(window::Settings {
            size: Size::new(460.0, 150.0),
            resizable: false,
            position: window::Position::Centered,
            ..Default::default()
        });
        self.dialog = Some((id, dialog));
        Task::batch([
            open_task.discard(),
            operation::focus(Id::new(DIALOG_INPUT_ID)),
        ])
    }

    fn close_dialog(&mut self) -> Task<Message> {
        if let Some((id, _)) = self.dialog.take() {
            window::close(id)
        } else {
            Task::none()
        }
    }

    fn start_file_op(&mut self, kind: FileOpKind, sources: Vec<PathBuf>, dest_dir: PathBuf) -> Task<Message> {
        if sources.is_empty() || self.active_op.is_some() {
            return Task::none();
        }

        let src_fs = Arc::clone(&self.active_panel().fs);
        let dst_fs = Arc::clone(&self.inactive_panel().fs);
        let op = match kind {
            FileOpKind::Copy => start_copy(src_fs, dst_fs, sources, dest_dir),
            FileOpKind::Move => start_move(src_fs, dst_fs, sources, dest_dir),
        };
        let initial_progress = op.progress();

        let (id, open_task) = window::open(window::Settings {
            size: Size::new(440.0, 160.0),
            resizable: false,
            position: window::Position::Centered,
            ..Default::default()
        });
        self.active_op = Some((id, op, initial_progress));
        open_task.discard()
    }

    fn confirm_dialog(&mut self) -> Task<Message> {
        let Some((win_id, dialog)) = self.dialog.take() else {
            return Task::none();
        };
        let close_task = window::close(win_id);

        match dialog {
            Dialog::CreateDir { input } => {
                let name = input.trim();
                if !name.is_empty() {
                    let target = self.active_panel().cwd.join(name);
                    let fallback_h = self.fallback_viewport_height();
                    match self.active_panel().fs.create_dir(&target) {
                        Ok(()) => {
                            let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                            let panel = self.active_panel_mut();
                            panel.reload(case_mode);
                            panel.select_by_name(name);
                            let scroll_task = panel.scroll_cursor_into_view(fallback_h);
                            self.warm_active_icons();
                            return Task::batch([close_task, scroll_task]);
                        }
                        Err(err) => {
                            self.active_panel_mut().error = Some(err);
                        }
                    }
                }
                close_task
            }
            Dialog::CreateFile { input } => {
                let name = input.trim();
                if !name.is_empty() {
                    let target = self.active_panel().cwd.join(name);
                    let fallback_h = self.fallback_viewport_height();
                    match self.active_panel().fs.create_file(&target) {
                        Ok(()) => {
                            let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                            let panel = self.active_panel_mut();
                            panel.reload(case_mode);
                            panel.select_by_name(name);
                            if let Err(err) = launcher::edit_file(&target) {
                                panel.error = Some(err);
                            }
                            let scroll_task = panel.scroll_cursor_into_view(fallback_h);
                            self.warm_active_icons();
                            return Task::batch([close_task, scroll_task]);
                        }
                        Err(err) => {
                            self.active_panel_mut().error = Some(err);
                        }
                    }
                }
                close_task
            }
            Dialog::Copy { sources, dest } => {
                let dest_dir = PathBuf::from(dest.trim());
                let op_task = self.start_file_op(FileOpKind::Copy, sources, dest_dir);
                Task::batch([close_task, op_task])
            }
            Dialog::Move { sources, dest } => {
                let dest_dir = PathBuf::from(dest.trim());
                let op_task = self.start_file_op(FileOpKind::Move, sources, dest_dir);
                Task::batch([close_task, op_task])
            }
            Dialog::OpenWith { path, app } => {
                let cmd = app.trim();
                if !cmd.is_empty() {
                    if let Err(err) = launcher::open_with(cmd, &path) {
                        self.active_panel_mut().error = Some(err);
                    }
                }
                close_task
            }
            Dialog::Delete { targets } => {
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                let fs = Arc::clone(&self.active_panel().fs);
                let mut last_err = None;
                for target in targets {
                    let res = if fs.is_dir(&target) {
                        fs.remove_dir_all(&target)
                    } else {
                        fs.remove_file(&target)
                    };
                    if let Err(err) = res {
                        last_err = Some(err);
                        break;
                    }
                }
                self.left.reload(case_mode);
                self.right.reload(case_mode);
                self.active_panel_mut().select_none();
                if let Some(err) = last_err {
                    self.active_panel_mut().error = Some(err);
                }
                self.warm_active_icons();
                close_task
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::PanelFocused(side) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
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
            Message::WindowResized(id, width, height) => {
                if id == self.main_window {
                    self.window_width = width;
                    self.window_height = height;
                }
                Task::none()
            }
            Message::WindowClosed(id) => {
                if Some(id) == self.about_window {
                    self.about_window = None;
                    Task::none()
                } else if self.properties_window.as_ref().map(|(w, _)| *w) == Some(id) {
                    self.properties_window = None;
                    Task::none()
                } else if Some(id) == self.options_window {
                    self.options_window = None;
                    Task::none()
                } else if self.dialog.as_ref().map(|(w, _)| *w) == Some(id) {
                    self.dialog = None;
                    Task::none()
                } else if self.active_op.as_ref().map(|(w, _, _)| *w) == Some(id) {
                    if let Some((_, op, _)) = &self.active_op {
                        op.cancel();
                    }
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
                self.open_menu = None;

                let is_dir_like = {
                    let panel = self.active_panel_mut();
                    if idx < panel.entries.len() {
                        panel.cursor = idx;
                    }
                    panel
                        .entries
                        .get(panel.cursor)
                        .map(|e| e.kind.is_dir_like())
                        .unwrap_or(false)
                };

                if self.config.file_browsing.open_folder_on_single_click && is_dir_like {
                    self.last_click = None;
                    return self.enter_selected();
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
            Message::RowRightClicked(side, idx) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
                self.context_menu = None;

                let panel = self.active_panel_mut();
                if idx < panel.entries.len() {
                    panel.cursor = idx;
                    let mark = panel.toggle_mark(idx).unwrap_or(true);
                    self.right_drag = Some(RightDragState {
                        side,
                        mark,
                        last_idx: idx,
                        started_at: Instant::now(),
                        hold_progress: 0.0,
                        moved: false,
                    });
                }
                Task::none()
            }
            Message::RowHovered(side, idx) => {
                if let Some(mut drag) = self.right_drag {
                    if drag.side != side {
                        return Task::none();
                    }
                    let panel = match side {
                        Side::Left => &mut self.left,
                        Side::Right => &mut self.right,
                    };
                    if idx < panel.entries.len() {
                        if idx != drag.last_idx {
                            drag.moved = true;
                            drag.hold_progress = 0.0;
                        }
                        panel.cursor = idx;
                        if drag.moved {
                            panel.set_mark_range(drag.last_idx, idx, drag.mark);
                        }
                        drag.last_idx = idx;
                        self.right_drag = Some(drag);
                    }
                    return Task::none();
                }

                if self.config.file_browsing.open_folder_on_single_click
                    && side == self.active
                    && self.open_menu.is_none()
                    && self.context_menu.is_none()
                    && self.dialog.is_none()
                    && self.active_op.is_none()
                {
                    let panel = self.active_panel_mut();
                    if idx < panel.entries.len() {
                        panel.cursor = idx;
                    }
                }
                Task::none()
            }
            Message::RightDragEnded => {
                self.right_drag = None;
                Task::none()
            }
            Message::CursorMoved(position) => {
                self.last_cursor_pos = position;
                Task::none()
            }
            Message::RightHoldTick => {
                let Some(mut drag) = self.right_drag else {
                    return Task::none();
                };
                if drag.moved {
                    return Task::none();
                }
                let progress =
                    (drag.started_at.elapsed().as_secs_f32() / RIGHT_HOLD_DURATION.as_secs_f32())
                        .clamp(0.0, 1.0);
                if progress >= 1.0 {
                    let panel = match drag.side {
                        Side::Left => &mut self.left,
                        Side::Right => &mut self.right,
                    };
                    // Undo the quick-click mark toggle since the user held for the context menu.
                    let target_entry = panel.entries.get(drag.last_idx).cloned();
                    if target_entry
                        .as_ref()
                        .is_some_and(|e| e.kind != EntryKind::Parent)
                    {
                        panel.set_mark(drag.last_idx, !drag.mark);
                    }
                    self.right_drag = None;
                    self.context_menu = Some(ContextMenuState {
                        side: drag.side,
                        position: self.last_cursor_pos,
                        target_entry,
                        new_submenu_open: false,
                    });
                } else {
                    drag.hold_progress = progress;
                    self.right_drag = Some(drag);
                }
                Task::none()
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
                Task::none()
            }
            Message::ContextToggleNewSubmenu => {
                if let Some(menu) = &mut self.context_menu {
                    menu.new_submenu_open = !menu.new_submenu_open;
                }
                Task::none()
            }
            Message::ContextShowNewSubmenu => {
                if let Some(menu) = &mut self.context_menu {
                    menu.new_submenu_open = true;
                }
                Task::none()
            }
            Message::ContextOpenWith => {
                let Some(menu) = self.context_menu.take() else {
                    return Task::none();
                };
                if let Some(entry) = menu.target_entry {
                    if entry.kind != EntryKind::Parent {
                        return self.open_dialog(Dialog::OpenWith {
                            path: entry.path,
                            app: String::new(),
                        });
                    }
                }
                Task::none()
            }
            Message::ContextDelete => {
                let Some(menu) = self.context_menu.take() else {
                    return Task::none();
                };
                self.active = menu.side;
                let targets = self.active_panel().operation_targets();
                if targets.is_empty() {
                    if let Some(entry) = menu.target_entry {
                        if entry.kind != EntryKind::Parent {
                            return self.open_dialog(Dialog::Delete {
                                targets: vec![entry.path],
                            });
                        }
                    }
                    return Task::none();
                }
                self.open_dialog(Dialog::Delete { targets })
            }
            Message::ContextProperties => {
                let Some(menu) = self.context_menu.take() else {
                    return Task::none();
                };
                let Some(entry) = menu.target_entry else {
                    return Task::none();
                };
                if let Some((old_id, _)) = self.properties_window.take() {
                    let (id, open_task) = window::open(window::Settings {
                        size: Size::new(460.0, 260.0),
                        resizable: false,
                        position: window::Position::Centered,
                        ..Default::default()
                    });
                    self.properties_window = Some((id, entry));
                    return Task::batch([window::close(old_id), open_task.discard()]);
                }
                let (id, open_task) = window::open(window::Settings {
                    size: Size::new(460.0, 260.0),
                    resizable: false,
                    position: window::Position::Centered,
                    ..Default::default()
                });
                self.properties_window = Some((id, entry));
                open_task.discard()
            }
            Message::ContextNewFolder => {
                if let Some(menu) = self.context_menu.take() {
                    self.active = menu.side;
                    return self.open_dialog(Dialog::CreateDir {
                        input: String::new(),
                    });
                }
                Task::none()
            }
            Message::ContextNewFile => {
                if let Some(menu) = self.context_menu.take() {
                    self.active = menu.side;
                    return self.open_dialog(Dialog::CreateFile {
                        input: String::new(),
                    });
                }
                Task::none()
            }
            Message::CloseProperties => {
                if let Some((id, _)) = self.properties_window.take() {
                    window::close(id)
                } else {
                    Task::none()
                }
            }
            Message::SortColumnClicked(side, key) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
                let fallback_h = self.fallback_viewport_height();
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                let panel = self.active_panel_mut();
                panel.set_sort(key, case_mode);
                panel.scroll_cursor_into_view(fallback_h)
            }
            Message::BreadcrumbClicked(side, target) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
                let panel = self.active_panel_mut();
                panel.load(target);
                let task = panel.scroll_to_top();
                self.warm_active_icons();
                task
            }
            Message::ConsoleChanged(value) => {
                self.console_input = value;
                Task::none()
            }
            Message::ConsoleFocused => {
                self.console_focused = true;
                self.open_menu = None;
                Task::none()
            }
            Message::FilterChanged(value) => {
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                let panel = self.active_panel_mut();
                panel.set_filter(value, case_mode);
                panel.scroll_to_top()
            }
            Message::FilterClose => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                panel.clear_filter();
                panel.scroll_cursor_into_view(fallback_h)
            }
            Message::ToggleMenu(menu) => {
                self.open_menu = if self.open_menu == Some(menu) {
                    None
                } else {
                    Some(menu)
                };
                Task::none()
            }
            Message::CloseMenus => {
                self.open_menu = None;
                Task::none()
            }
            Message::SelectAll => {
                self.open_menu = None;
                self.active_panel_mut().select_all();
                Task::none()
            }
            Message::SelectNone => {
                self.open_menu = None;
                self.active_panel_mut().select_none();
                Task::none()
            }
            Message::SelectSameExtension => {
                self.open_menu = None;
                self.active_panel_mut().select_same_extension();
                Task::none()
            }
            Message::OpenOptions => {
                self.open_menu = None;
                if let Some(id) = self.options_window {
                    window::gain_focus(id)
                } else {
                    let (id, task) = window::open(window::Settings {
                        size: Size::new(680.0, 460.0),
                        position: window::Position::Centered,
                        ..Default::default()
                    });
                    self.options_window = Some(id);
                    task.discard()
                }
            }
            Message::CloseOptions => {
                if let Some(id) = self.options_window.take() {
                    window::close(id)
                } else {
                    Task::none()
                }
            }
            Message::SelectOptionsCategory(category) => {
                self.options_category = category;
                if !self.expanded_categories.insert(category) {
                    self.expanded_categories.remove(&category);
                }
                Task::none()
            }
            Message::SetOpenFolderOnSingleClick(enabled) => {
                self.config.file_browsing.open_folder_on_single_click = enabled;
                self.config_error = self.config_store.save(&self.config).err();
                Task::none()
            }
            Message::SetQuickFilterCase(mode) => {
                self.config.file_browsing.quick_filter_case_sensitivity = mode;
                self.left.apply_filter(mode);
                self.right.apply_filter(mode);
                self.config_error = self.config_store.save(&self.config).err();
                Task::none()
            }
            Message::SetQuickFilterShortcut(shortcut) => {
                self.config.file_browsing.quick_filter_shortcut = shortcut;
                self.config_error = self.config_store.save(&self.config).err();
                Task::none()
            }
            Message::SetColumnWidth(col, width) => {
                self.config.file_browsing.column_widths.set(col, width);
                self.config_error = self.config_store.save(&self.config).err();
                Task::none()
            }
            Message::ColumnResizeStart(col, dir) => {
                let start_width = self.config.file_browsing.column_widths.get(col);
                self.col_resize = Some(ColResizeState {
                    col,
                    dir,
                    start_x: None,
                    start_width,
                });
                Task::none()
            }
            Message::ColumnResizeMove(x) => {
                if let Some(state) = &mut self.col_resize {
                    let start_x = *state.start_x.get_or_insert(x);
                    let delta = ((x - start_x) * state.dir).round() as i32;
                    let new_width = (state.start_width as i32 + delta).max(0) as u32;
                    self.config
                        .file_browsing
                        .column_widths
                        .set(state.col, new_width);
                }
                Task::none()
            }
            Message::ColumnResizeEnd => {
                if self.col_resize.take().is_some() {
                    self.config_error = self.config_store.save(&self.config).err();
                }
                Task::none()
            }
            Message::OpenAbout => {
                self.open_menu = None;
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
            Message::DialogInputChanged(value) => {
                if let Some((_, dialog)) = &mut self.dialog {
                    match dialog {
                        Dialog::CreateDir { input } | Dialog::CreateFile { input } => {
                            *input = value;
                        }
                        Dialog::Copy { dest, .. } | Dialog::Move { dest, .. } => {
                            *dest = value;
                        }
                        Dialog::OpenWith { app, .. } => {
                            *app = value;
                        }
                        Dialog::Delete { .. } => {}
                    }
                }
                Task::none()
            }
            Message::DialogConfirm => self.confirm_dialog(),
            Message::DialogCancel => self.close_dialog(),
            Message::PollActiveOp => {
                let Some((win_id, op, _)) = self.active_op.as_mut() else {
                    return Task::none();
                };
                let prog = op.progress();
                if prog.is_finished() {
                    let close_id = *win_id;
                    self.active_op = None;
                    let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                    self.left.reload(case_mode);
                    self.right.reload(case_mode);
                    self.icons.warm_cache(&self.left.entries);
                    self.icons.warm_cache(&self.right.entries);
                    match prog.state {
                        FileOpState::Completed => {
                            self.active_panel_mut().select_none();
                        }
                        FileOpState::Failed(err) => {
                            self.active_panel_mut().error = Some(err);
                        }
                        FileOpState::Cancelled | FileOpState::Running => {}
                    }
                    return window::close(close_id);
                } else if let Some((_, _, cached)) = &mut self.active_op {
                    *cached = prog;
                }
                Task::none()
            }
            Message::CancelActiveOp => {
                if let Some((_, op, _)) = &self.active_op {
                    op.cancel();
                }
                Task::none()
            }
            Message::ReloadActive => {
                self.open_menu = None;
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                self.active_panel_mut().reload(case_mode);
                self.warm_active_icons();
                Task::none()
            }
            Message::KeyPressed(key, physical_key, location, modifiers) => {
                self.handle_key(key, physical_key, location, modifiers)
            }
        }
    }

    fn handle_key(
        &mut self,
        key: Key,
        physical_key: Physical,
        location: Location,
        modifiers: Modifiers,
    ) -> Task<Message> {
        if matches!(key, Key::Named(Named::Escape)) {
            if self.dialog.is_some() {
                return self.close_dialog();
            }
            if let Some(id) = self.about_window.take() {
                return window::close(id);
            }
            if let Some((id, _)) = self.properties_window.take() {
                return window::close(id);
            }
            if let Some(id) = self.options_window.take() {
                return window::close(id);
            }
            if self.context_menu.take().is_some() {
                return Task::none();
            }
            if self.active_panel().filter_active {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                panel.clear_filter();
                return panel.scroll_cursor_into_view(fallback_h);
            }
            self.open_menu = None;
            self.console_focused = false;
            return Task::none();
        }

        // Ignore main-window shortcuts while a modal dialog or progress window is active.
        if self.dialog.is_some() || self.active_op.is_some() {
            return Task::none();
        }

        if modifiers.control() && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("r")) {
            let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
            self.active_panel_mut().reload(case_mode);
            self.warm_active_icons();
            return Task::none();
        }

        if self.console_focused {
            return Task::none();
        }

        // Quick filter trigger shortcut (configurable: Ctrl+Alt, Alt, or None).
        let trigger_matches = match self.config.file_browsing.quick_filter_shortcut {
            QuickFilterShortcut::CtrlAlt => modifiers.control() && modifiers.alt(),
            QuickFilterShortcut::Alt => modifiers.alt() && !modifiers.control(),
            QuickFilterShortcut::None => false,
        };
        if trigger_matches {
            if let Key::Character(c) = &key {
                if c.len() == 1 && c.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic()) {
                    let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                    let letter = if case_mode == QuickFilterCase::Insensitive {
                        c.to_ascii_lowercase()
                    } else if modifiers.shift() {
                        c.to_ascii_uppercase()
                    } else {
                        c.to_ascii_lowercase()
                    };
                    let panel = self.active_panel_mut();
                    if !panel.filter_active {
                        panel.filter_active = true;
                        panel.set_filter(letter, case_mode);
                        return Task::batch([
                            panel.scroll_to_top(),
                            operation::focus(Id::new(FILTER_INPUT_ID)),
                        ]);
                    }
                    return operation::focus(Id::new(FILTER_INPUT_ID));
                }
            }
        }

        // While the quick filter overlay is open, keep text input working naturally
        // while still allowing list navigation and Enter to open the highlighted item.
        if self.active_panel().filter_active {
            let fallback_h = self.fallback_viewport_height();
            match key {
                Key::Named(Named::ArrowUp) => {
                    let panel = self.active_panel_mut();
                    if panel.cursor > 0 {
                        panel.cursor -= 1;
                        return panel.scroll_cursor_into_view(fallback_h);
                    }
                }
                Key::Named(Named::ArrowDown) => {
                    let panel = self.active_panel_mut();
                    if panel.cursor + 1 < panel.entries.len() {
                        panel.cursor += 1;
                        return panel.scroll_cursor_into_view(fallback_h);
                    }
                }
                Key::Named(Named::Home) => {
                    let panel = self.active_panel_mut();
                    panel.cursor = 0;
                    return panel.scroll_to_top();
                }
                Key::Named(Named::End) => {
                    let panel = self.active_panel_mut();
                    if !panel.entries.is_empty() {
                        panel.cursor = panel.entries.len() - 1;
                        return panel.scroll_cursor_into_view(fallback_h);
                    }
                }
                Key::Named(Named::Enter) => return self.enter_selected(),
                _ => {}
            }
            return Task::none();
        }

        // Ctrl+Shift+A: Select None; Ctrl+A: Select All.
        if modifiers.control() && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("a")) {
            if modifiers.shift() {
                self.active_panel_mut().select_none();
            } else {
                self.active_panel_mut().select_all();
            }
            return Task::none();
        }

        // Ctrl+Numpad Plus only: Select all with same extension.
        let is_numpad_plus = matches!(physical_key, Physical::Code(Code::NumpadAdd))
            || (location == Location::Numpad && matches!(&key, Key::Character(c) if c == "+"));
        if modifiers.control() && is_numpad_plus {
            self.active_panel_mut().select_same_extension();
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
            Key::Named(Named::Space) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                let idx = panel.cursor;
                panel.toggle_mark(idx);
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
                let panel = self.active_panel_mut();
                panel.go_up();
                let task = panel.scroll_cursor_into_view(fallback_h);
                self.warm_active_icons();
                task
            }
            Key::Named(Named::F3) => {
                let entry = self
                    .active_panel()
                    .entries
                    .get(self.active_panel().cursor)
                    .cloned();
                if let Some(entry) = entry {
                    if !entry.kind.is_dir_like() {
                        if let Err(err) = launcher::view_file(&entry.path) {
                            self.active_panel_mut().error = Some(err);
                        }
                    }
                }
                Task::none()
            }
            Key::Named(Named::F4) => {
                if modifiers.shift() {
                    self.open_dialog(Dialog::CreateFile {
                        input: String::new(),
                    })
                } else {
                    let entry = self
                        .active_panel()
                        .entries
                        .get(self.active_panel().cursor)
                        .cloned();
                    if let Some(entry) = entry {
                        if !entry.kind.is_dir_like() {
                            if let Err(err) = launcher::edit_file(&entry.path) {
                                self.active_panel_mut().error = Some(err);
                            }
                        }
                    }
                    Task::none()
                }
            }
            Key::Named(Named::F5) => {
                let sources = self.active_panel().operation_targets();
                if sources.is_empty() {
                    return Task::none();
                }
                let dest = self.inactive_panel().cwd.to_string_lossy().into_owned();
                self.open_dialog(Dialog::Copy { sources, dest })
            }
            Key::Named(Named::F6) => {
                let sources = self.active_panel().operation_targets();
                if sources.is_empty() {
                    return Task::none();
                }
                let dest = self.inactive_panel().cwd.to_string_lossy().into_owned();
                self.open_dialog(Dialog::Move { sources, dest })
            }
            Key::Named(Named::F7) => self.open_dialog(Dialog::CreateDir {
                input: String::new(),
            }),
            Key::Named(Named::F9) => {
                let cwd = self.active_panel().cwd.clone();
                if let Err(err) = launcher::open_terminal(&cwd) {
                    self.active_panel_mut().error = Some(err);
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub fn view(&self, window: window::Id) -> Element<'_, Message> {
        if Some(window) == self.about_window {
            return view_about_window(self.palette);
        }
        if let Some((id, entry)) = &self.properties_window {
            if window == *id {
                return view_properties_window(entry, self.palette);
            }
        }
        if Some(window) == self.options_window {
            return view_options_window(
                self.options_category,
                &self.expanded_categories,
                &self.config,
                &self.config_warnings,
                self.config_error.as_deref(),
                self.palette,
            );
        }
        if let Some((id, dialog)) = &self.dialog {
            if window == *id {
                return view_dialog_window(dialog, self.palette);
            }
        }
        if let Some((id, _, prog)) = &self.active_op {
            if window == *id {
                return view_progress_window(prog, self.palette);
            }
        }

        let menu_bar = view_menu_bar(self.palette);
        let icon_bar = view_icon_bar(self.palette, &self.icons);

        let widths = &self.config.file_browsing.column_widths;
        let left_panel = view_panel(
            Side::Left,
            &self.left,
            self.active == Side::Left,
            self.palette,
            &self.icons,
            widths,
        );
        let right_panel = view_panel(
            Side::Right,
            &self.right,
            self.active == Side::Right,
            self.palette,
            &self.icons,
            widths,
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

        let win_size = Size::new(self.window_width, self.window_height);

        let with_menu: Element<'_, Message> = match self.open_menu {
            Some(TopMenu::Mark) => stack![base, view_mark_dropdown(self.palette)].into(),
            Some(TopMenu::Configuration) => {
                stack![base, view_configuration_dropdown(self.palette)].into()
            }
            Some(TopMenu::Help) => stack![base, view_help_dropdown(self.palette)].into(),
            None => base,
        };

        if let Some(menu) = &self.context_menu {
            stack![with_menu, view_context_menu(menu, win_size, self.palette)].into()
        } else if let Some(drag) = self.right_drag {
            if !drag.moved && drag.hold_progress > 0.0 {
                stack![
                    with_menu,
                    view_hold_indicator(
                        self.last_cursor_pos,
                        drag.hold_progress,
                        win_size,
                        self.palette
                    )
                ]
                .into()
            } else {
                with_menu
            }
        } else {
            with_menu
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

#[cfg(test)]
mod tests {
    use super::*;
    use sought_fs::split_name_ext;

    struct DummyFs;
    impl FileSystem for DummyFs {
        fn read_directory(&self, _path: &std::path::Path) -> Result<Vec<FileEntry>, String> {
            Ok(Vec::new())
        }
        fn exists(&self, _path: &std::path::Path) -> bool {
            false
        }
        fn is_dir(&self, _path: &std::path::Path) -> bool {
            false
        }
        fn file_size(&self, _path: &std::path::Path) -> Result<u64, String> {
            Ok(0)
        }
        fn create_dir(&self, _path: &std::path::Path) -> Result<(), String> {
            Ok(())
        }
        fn create_file(&self, _path: &std::path::Path) -> Result<(), String> {
            Ok(())
        }
        fn open_read(&self, _path: &std::path::Path) -> Result<Box<dyn std::io::Read + Send>, String> {
            Err("unused".into())
        }
        fn create_write(&self, _path: &std::path::Path) -> Result<Box<dyn std::io::Write + Send>, String> {
            Err("unused".into())
        }
        fn remove_file(&self, _path: &std::path::Path) -> Result<(), String> {
            Ok(())
        }
        fn remove_dir_all(&self, _path: &std::path::Path) -> Result<(), String> {
            Ok(())
        }
    }

    fn make_entry(name: &str, kind: EntryKind) -> FileEntry {
        let (stem, ext) = split_name_ext(name, kind.is_dir_like());
        FileEntry {
            name: stem,
            ext,
            path: PathBuf::from(format!("/test/{name}")),
            kind,
            size_bytes: None,
            size_text: String::new(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: None,
        }
    }

    fn test_panel() -> PanelState {
        let mut p = PanelState::new(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
        p.all_entries = vec![
            FileEntry::parent(PathBuf::from("/")),
            make_entry("dir.rs", EntryKind::Dir),
            make_entry("a.rs", EntryKind::File),
            make_entry("b.RS", EntryKind::File),
            make_entry("README", EntryKind::File),
            make_entry("c.txt", EntryKind::File),
        ];
        p.entries = p.all_entries.clone();
        p
    }

    #[test]
    fn quick_filter_keeps_parent_and_restores_all_entries() {
        let mut p = test_panel();
        p.all_entries.push(make_entry("Downloads", EntryKind::Dir));
        p.all_entries.push(make_entry("Documents", EntryKind::Dir));
        p.all_entries.push(make_entry("Desktop", EntryKind::Dir));
        p.entries = p.all_entries.clone();

        p.filter_active = true;
        p.set_filter("do".to_string(), QuickFilterCase::Insensitive);
        let names: Vec<String> = p.entries.iter().map(|e| e.display_file_name()).collect();
        assert_eq!(names, vec!["..", "Downloads", "Documents"]);
        assert_eq!(p.filtered_count(), 2);
        assert_eq!(p.total_count(), 8);

        // Smart case: all-lowercase is insensitive, uppercase triggers sensitive matching.
        p.set_filter("do".to_string(), QuickFilterCase::Smart);
        assert_eq!(p.filtered_count(), 2);
        p.set_filter("Do".to_string(), QuickFilterCase::Smart);
        assert_eq!(p.filtered_count(), 2);
        p.set_filter("dO".to_string(), QuickFilterCase::Smart);
        assert_eq!(p.filtered_count(), 0);

        p.clear_filter();
        assert!(!p.filter_active);
        assert!(p.filter.is_empty());
        assert_eq!(p.entries.len(), p.all_entries.len());
    }

    #[test]
    fn marking_skips_parent_and_select_all_works() {
        let mut p = test_panel();
        p.toggle_mark(0);
        assert!(p.marked.is_empty());

        p.toggle_mark(2);
        assert_eq!(p.marked.len(), 1);

        p.select_all();
        assert_eq!(p.marked.len(), 5);
        assert!(!p.marked.contains(&PathBuf::from("/")));

        p.select_none();
        assert!(p.marked.is_empty());
    }

    #[test]
    fn select_same_extension_rules() {
        let mut p = test_panel();
        // No-op on directory even if it contains a dot.
        p.cursor = 1;
        p.select_same_extension();
        assert!(p.marked.is_empty());

        // No-op on extensionless file.
        p.cursor = 4;
        p.select_same_extension();
        assert!(p.marked.is_empty());

        // Case-insensitive match on files with non-empty extension.
        p.cursor = 2;
        p.select_same_extension();
        assert!(p.marked.contains(&PathBuf::from("/test/a.rs")));
        assert!(p.marked.contains(&PathBuf::from("/test/b.RS")));
        assert!(!p.marked.contains(&PathBuf::from("/test/dir.rs")));
        assert!(!p.marked.contains(&PathBuf::from("/test/c.txt")));
    }

    #[test]
    fn set_mark_range_selects_and_deselects_skipping_parent() {
        let mut p = test_panel();
        // Forward range starting at parent (idx 0) should skip parent and mark 1..=3.
        p.set_mark_range(0, 3, true);
        assert!(!p.marked.contains(&PathBuf::from("/")));
        assert!(p.marked.contains(&PathBuf::from("/test/dir.rs")));
        assert!(p.marked.contains(&PathBuf::from("/test/a.rs")));
        assert!(p.marked.contains(&PathBuf::from("/test/b.RS")));
        assert_eq!(p.marked.len(), 3);

        // Backward range should deselect 3..=2, leaving only dir.rs marked.
        p.set_mark_range(3, 2, false);
        assert!(p.marked.contains(&PathBuf::from("/test/dir.rs")));
        assert!(!p.marked.contains(&PathBuf::from("/test/a.rs")));
        assert!(!p.marked.contains(&PathBuf::from("/test/b.RS")));
        assert_eq!(p.marked.len(), 1);
    }

    #[test]
    fn operation_targets_falls_back_to_cursor() {
        let mut p = test_panel();
        p.cursor = 0; // ..
        assert!(p.operation_targets().is_empty());

        p.cursor = 2;
        assert_eq!(p.operation_targets(), vec![PathBuf::from("/test/a.rs")]);

        p.toggle_mark(5);
        assert_eq!(p.operation_targets(), vec![PathBuf::from("/test/c.txt")]);
    }
}
