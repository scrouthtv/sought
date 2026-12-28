mod dialogs;
mod dnd;
mod keyboard;
mod message;
mod panel;
mod pointer;
mod tasks;
mod view;

pub use dialogs::{ActiveOp, Dialog};
pub use dnd::{ActiveDrag, DragCandidate, DropTarget, ExternalHoverState};
pub use message::{LoadMode, Message, Side, TopMenu, CONSOLE_INPUT_ID, DIALOG_INPUT_ID, FILTER_INPUT_ID};
pub use panel::{PanelState, TabGroup};
pub use pointer::ContextMenuState;

use crate::dnd::{DndPlatform, ExternalInboundEvent, SystemDndPlatform};
use crate::icons::IconSet;
use crate::launcher::{Launcher, SystemLauncher};
use crate::theme::build_iced_theme;
use crate::ui::options::CategoryId;
use crate::ui::panel::ROW_HEIGHT;
use dialogs::base_window_settings;
use dnd::TAB_HOVER_TICK;
use iced::keyboard::Modifiers;
use iced::{event, mouse, time, window, Event, Point, Size, Subscription, Task, Theme};
use pointer::{ColResizeState, RightDragState, RIGHT_HOLD_TICK};
use sought_config::{
    load_or_init, Config, ConfigStore, NullConfigStore, NullSessionStore, SessionStore,
    TomlFileStore, TomlSessionStore,
};
use sought_fs::{FileEntry, FileOpKind, FileSystem, LocalFs};
use sought_theme::{detect_theme, AppPalette};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CHROME_HEIGHT_ESTIMATE: f32 = 150.0;

static LAST_CURSOR_BITS: AtomicU64 = AtomicU64::new(0);
static LAST_CURSOR_SEQ: AtomicU64 = AtomicU64::new(0);

fn record_cursor_pos(pos: Point) {
    let bits = (u64::from(pos.x.to_bits()) << 32) | u64::from(pos.y.to_bits());
    LAST_CURSOR_BITS.store(bits, Ordering::Relaxed);
    LAST_CURSOR_SEQ.fetch_add(1, Ordering::Release);
}

fn load_cursor_pos() -> Point {
    let bits = LAST_CURSOR_BITS.load(Ordering::Relaxed);
    let x = f32::from_bits((bits >> 32) as u32);
    let y = f32::from_bits(bits as u32);
    Point::new(x, y)
}

pub struct Sought {
    main_window: window::Id,
    about_window: Option<window::Id>,
    properties_window: Option<(window::Id, FileEntry)>,
    options_window: Option<window::Id>,
    options_category: CategoryId,
    expanded_categories: HashSet<CategoryId>,
    config_store: Arc<dyn ConfigStore>,
    session_store: Arc<dyn SessionStore>,
    config_save_lock: Arc<Mutex<()>>,
    config_save_seq: Arc<AtomicU64>,
    session_save_lock: Arc<Mutex<()>>,
    session_save_seq: Arc<AtomicU64>,
    launcher: Arc<dyn Launcher>,
    dnd: Arc<dyn DndPlatform>,
    config: Config,
    config_warnings: Vec<String>,
    config_error: Option<String>,
    dialog: Option<(window::Id, Dialog)>,
    active_op: Option<ActiveOp>,
    left: TabGroup,
    right: TabGroup,
    active: Side,
    console_input: String,
    console_focused: bool,
    open_menu: Option<TopMenu>,
    palette: AppPalette,
    theme: Theme,
    icons: IconSet,
    last_click: Option<(Side, usize, Instant)>,
    right_drag: Option<RightDragState>,
    drag_candidate: Option<DragCandidate>,
    active_drag: Option<ActiveDrag>,
    external_hover: Option<ExternalHoverState>,
    pending_external_drops: Vec<PathBuf>,
    pending_external_drop_side: Option<Side>,
    modifiers: Modifiers,
    context_menu: Option<ContextMenuState>,
    last_cursor_pos: Point,
    last_cursor_seq: u64,
    col_resize: Option<ColResizeState>,
    window_width: f32,
    window_height: f32,
}

/// Injected dependencies for constructing [`Sought`] in production, E2E tests,
/// or headless screenshot generation without touching the local filesystem or OS.
pub struct AppDeps {
    pub left_fs: Arc<dyn FileSystem>,
    pub right_fs: Arc<dyn FileSystem>,
    pub left_start: PathBuf,
    pub right_start: PathBuf,
    pub config_store: Arc<dyn ConfigStore>,
    pub session_store: Arc<dyn SessionStore>,
    pub launcher: Arc<dyn Launcher>,
    pub dnd: Arc<dyn DndPlatform>,
    pub palette: AppPalette,
    pub icons: IconSet,
    pub window_size: Size,
}

impl Sought {
    /// Construct [`Sought`] with explicit injected dependencies and a synthetic main window ID
    /// (for headless E2E tests and screenshot generation — does not call `window::open`).
    /// Returns the initial async directory-load [`Task`]s.
    pub fn with_deps(deps: AppDeps) -> (Self, Task<Message>) {
        Self::from_deps(deps, window::Id::unique())
    }

    fn from_deps(deps: AppDeps, main_window: window::Id) -> (Self, Task<Message>) {
        let theme = build_iced_theme(deps.palette);
        let (config, config_warnings, config_error) = load_or_init(deps.config_store.as_ref());

        let saved_session = match deps.session_store.load() {
            Ok(session) => session,
            Err(err) => {
                eprintln!("Warning: {err}");
                None
            }
        };

        let left = TabGroup::from_session(
            deps.left_fs,
            saved_session.as_ref().map(|s| &s.left),
            deps.left_start,
            "panel-left-scroll",
        );
        let right = TabGroup::from_session(
            deps.right_fs,
            saved_session.as_ref().map(|s| &s.right),
            deps.right_start,
            "panel-right-scroll",
        );

        let mut app = Self {
            main_window,
            about_window: None,
            properties_window: None,
            options_window: None,
            options_category: CategoryId::FileBrowsing,
            expanded_categories: HashSet::new(),
            config_store: deps.config_store,
            session_store: deps.session_store,
            config_save_lock: Arc::new(Mutex::new(())),
            config_save_seq: Arc::new(AtomicU64::new(0)),
            session_save_lock: Arc::new(Mutex::new(())),
            session_save_seq: Arc::new(AtomicU64::new(0)),
            launcher: deps.launcher,
            dnd: deps.dnd,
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
            palette: deps.palette,
            theme,
            icons: deps.icons,
            last_click: None,
            right_drag: None,
            drag_candidate: None,
            active_drag: None,
            external_hover: None,
            pending_external_drops: Vec::new(),
            pending_external_drop_side: None,
            modifiers: Modifiers::empty(),
            context_menu: None,
            last_cursor_pos: Point::ORIGIN,
            last_cursor_seq: 0,
            col_resize: None,
            window_width: deps.window_size.width,
            window_height: deps.window_size.height,
        };

        let initial_loads = app.load_all_initial_tabs();
        (app, initial_loads)
    }

    pub fn new() -> (Self, Task<Message>) {
        let theme_info = detect_theme();
        let palette = theme_info.palette;
        let icons = IconSet::load(theme_info.icon_theme.as_deref(), palette.is_dark);

        let config_store: Arc<dyn ConfigStore> = match TomlFileStore::default_path() {
            Some(path) => Arc::new(TomlFileStore::new(path)),
            None => Arc::new(NullConfigStore),
        };

        let session_store: Arc<dyn SessionStore> = match TomlSessionStore::default_path() {
            Some(path) => Arc::new(TomlSessionStore::new(path)),
            None => Arc::new(NullSessionStore),
        };

        let left_fs: Arc<dyn FileSystem> = Arc::new(LocalFs);
        let right_fs: Arc<dyn FileSystem> = Arc::clone(&left_fs);
        let fallback_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let left_start = dirs::home_dir().unwrap_or_else(|| fallback_cwd.clone());
        let right_start = root_dir().unwrap_or(fallback_cwd);

        let (main_window, open_main) = window::open(window::Settings {
            maximized: true,
            ..base_window_settings()
        });

        let dnd: Arc<dyn DndPlatform> = Arc::new(SystemDndPlatform::new());
        let dnd_attach = Arc::clone(&dnd);
        let (app, initial_loads) = Self::from_deps(
            AppDeps {
                left_fs,
                right_fs,
                left_start,
                right_start,
                config_store,
                session_store,
                launcher: Arc::new(SystemLauncher),
                dnd,
                palette,
                icons,
                window_size: Size::new(1280.0, 768.0),
            },
            main_window,
        );

        let attach_task = window::run(main_window, move |w| {
            let Ok(display) = w.display_handle() else {
                return None;
            };
            let Ok(handle) = w.window_handle() else {
                return None;
            };
            dnd_attach.attach_window(display.as_raw(), handle.as_raw())
        })
        .then(|maybe_rx| {
            if let Some(rx) = maybe_rx {
                Task::stream(rx).map(Message::ExternalInbound)
            } else {
                Task::none()
            }
        });

        (
            app,
            Task::batch([open_main.discard(), initial_loads, attach_task]),
        )
    }

    pub fn main_window_id(&self) -> window::Id {
        self.main_window
    }

    pub fn active_side(&self) -> Side {
        self.active
    }

    pub fn left_tabs(&self) -> &TabGroup {
        &self.left
    }

    pub fn right_tabs(&self) -> &TabGroup {
        &self.right
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn dialog(&self) -> Option<(window::Id, &Dialog)> {
        self.dialog.as_ref().map(|(id, d)| (*id, d))
    }

    pub fn active_op_window(&self) -> Option<window::Id> {
        self.active_op.as_ref().map(|a| a.window_id)
    }

    pub fn options_window(&self) -> Option<window::Id> {
        self.options_window
    }

    pub fn about_window(&self) -> Option<window::Id> {
        self.about_window
    }

    pub fn properties_window(&self) -> Option<(window::Id, &FileEntry)> {
        self.properties_window.as_ref().map(|(id, e)| (*id, e))
    }

    pub fn context_menu(&self) -> Option<&ContextMenuState> {
        self.context_menu.as_ref()
    }

    pub fn active_drag(&self) -> Option<&ActiveDrag> {
        self.active_drag.as_ref()
    }

    pub fn external_hover(&self) -> Option<&ExternalHoverState> {
        self.external_hover.as_ref()
    }

    pub fn open_menu(&self) -> Option<TopMenu> {
        self.open_menu
    }

    pub fn title(&self, window: window::Id) -> String {
        if Some(window) == self.about_window {
            return "About sought".to_string();
        }
        if let Some((id, entry)) = &self.properties_window
            && window == *id {
                return format!("Properties - {}", entry.display_file_name());
            }
        if Some(window) == self.options_window {
            return "Options".to_string();
        }
        if let Some((id, dialog)) = &self.dialog
            && window == *id {
                return match dialog {
                    Dialog::CreateDir { .. } => "Create folder",
                    Dialog::CreateFile { .. } => "Create & edit file",
                    Dialog::Copy { .. } => "Copy",
                    Dialog::Move { .. } => "Move",
                    Dialog::Rename { .. } => "Rename",
                    Dialog::CopyToName { .. } => "Copy",
                    Dialog::OpenWith { .. } => "Open with",
                    Dialog::Delete { .. } => "Confirm delete",
                }
                .to_string();
            }
        if let Some(active) = &self.active_op
            && window == active.window_id
        {
            if active.progress.conflict.is_some() {
                return "File conflict".to_string();
            }
            return match active.progress.kind {
                FileOpKind::Copy => "Copying...",
                FileOpKind::Move => "Moving...",
            }
            .to_string();
        }
        "sought".to_string()
    }

    pub fn theme(&self, _window: window::Id) -> Theme {
        self.theme.clone()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let keys = iced::keyboard::listen().filter_map(|event| match event {
            iced::keyboard::Event::KeyPressed {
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
        let cursor = event::listen_with(|evt, _status, _id| {
            if let Event::Mouse(mouse::Event::CursorMoved { position }) = evt {
                record_cursor_pos(position);
            }
            None
        });
        let touchpad_scroll = event::listen_with(|evt, status, id| match evt {
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { y, .. },
            }) if matches!(status, event::Status::Captured) => {
                Some(Message::TouchpadScrolled(id, y))
            }
            _ => None,
        });

        let mod_changes = iced::keyboard::listen().filter_map(|event| match event {
            iced::keyboard::Event::ModifiersChanged(mods) => Some(Message::ModifiersChanged(mods)),
            _ => None,
        });
        let ext_drops = event::listen_with(|evt, _status, _id| match evt {
            Event::Window(window::Event::FileHovered(path)) => {
                Some(Message::ExternalInbound(ExternalInboundEvent::Hovered {
                    paths: vec![path],
                    pos: None,
                }))
            }
            Event::Window(window::Event::FilesHoveredLeft) => {
                Some(Message::ExternalInbound(ExternalInboundEvent::Left))
            }
            Event::Window(window::Event::FileDropped(path)) => {
                Some(Message::ExternalInbound(ExternalInboundEvent::Dropped {
                    paths: vec![path],
                    pos: None,
                }))
            }
            _ => None,
        });

        let mut subs = vec![
            keys,
            mod_changes,
            resizes,
            closes,
            cursor,
            touchpad_scroll,
            ext_drops,
        ];
        if self.active_op.is_some() {
            subs.push(time::every(Duration::from_millis(50)).map(|_| Message::PollActiveOp));
        }
        if self.drag_candidate.is_some() || self.active_drag.is_some() {
            subs.push(event::listen_with(|evt, _status, _id| match evt {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::CursorMoved(position))
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    Some(Message::LeftPointerReleased)
                }
                Event::Mouse(mouse::Event::CursorLeft) => Some(Message::DragCursorLeftWindow),
                _ => None,
            }));
        }
        if self
            .active_drag
            .as_ref()
            .is_some_and(|d| d.hovered_tab.is_some())
        {
            subs.push(time::every(TAB_HOVER_TICK).map(|_| Message::DragTabHoverTick));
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

    pub(super) fn sync_cursor_pos(&mut self) {
        let seq = LAST_CURSOR_SEQ.load(Ordering::Acquire);
        if seq != self.last_cursor_seq {
            self.last_cursor_seq = seq;
            self.last_cursor_pos = load_cursor_pos();
        }
    }

    fn fallback_viewport_height(&self) -> f32 {
        (self.window_height - CHROME_HEIGHT_ESTIMATE).max(ROW_HEIGHT * 4.0)
    }

    fn scroll_id_for(side: Side) -> &'static str {
        match side {
            Side::Left => "panel-left-scroll",
            Side::Right => "panel-right-scroll",
        }
    }

    fn panel_tabs(&self, side: Side) -> &TabGroup {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn panel_tabs_mut(&mut self, side: Side) -> &mut TabGroup {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    fn active_panel_mut(&mut self) -> &mut PanelState {
        self.panel_tabs_mut(self.active).active_tab_mut()
    }

    pub fn active_panel(&self) -> &PanelState {
        self.panel_tabs(self.active).active_tab()
    }

    pub fn inactive_panel(&self) -> &PanelState {
        self.panel_tabs(self.active.toggle()).active_tab()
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
                let panel = self.panel_tabs_mut(side).active_tab_mut();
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
            Message::WindowClosed(id) => self.handle_window_closed(id),
            Message::RowClicked(side, idx) => self.handle_row_click(side, idx),
            Message::RowLeftPressed(side, idx) => self.handle_row_left_pressed(side, idx),
            Message::LeftPointerReleased => self.handle_left_pointer_released(),
            Message::RowHoverLeft(side, idx) => self.handle_row_hover_left(side, idx),
            Message::PanelBodyHovered(side) => self.handle_panel_body_hovered(side),
            Message::PanelBodyHoverLeft(side) => self.handle_panel_body_hover_left(side),
            Message::TabDragHover(side, idx) => self.handle_tab_drag_hover(side, idx),
            Message::TabDragLeave(side, idx) => self.handle_tab_drag_leave(side, idx),
            Message::DragTabHoverTick => self.handle_drag_tab_hover_tick(),
            Message::DragCursorLeftWindow => self.handoff_outbound_drag(),
            Message::ExternalDragFinished(outcome) => self.handle_external_drag_finished(outcome),
            Message::ExternalInbound(evt) => self.handle_external_inbound(evt),
            Message::ModifiersChanged(mods) => {
                self.modifiers = mods;
                Task::none()
            }
            Message::RowMiddleClicked(side, idx) => self.handle_row_middle_clicked(side, idx),
            Message::RowRightClicked(side, idx) => self.handle_row_right_clicked(side, idx),
            Message::RowHovered(side, idx) => self.handle_row_hovered(side, idx),
            Message::RightDragEnded => {
                self.right_drag = None;
                Task::none()
            }
            Message::CursorMoved(position) => self.handle_cursor_moved(position),
            Message::TouchpadScrolled(id, delta_y) => self.handle_touchpad_scrolled(id, delta_y),
            Message::RightHoldTick => self.handle_right_hold_tick(),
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
            Message::ContextOpenInNewTab => self.handle_context_open_in_new_tab(),
            Message::ContextOpenWith => self.handle_context_open_with(),
            Message::ContextDelete => self.handle_context_delete(),
            Message::ContextProperties => self.handle_context_properties(),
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
            Message::CloseProperties => self.close_properties(),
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
                self.start_load_active(side, target, LoadMode::Navigate)
            }
            Message::TabSelected(side, idx) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
                if self.panel_tabs_mut(side).select(idx) {
                    let mime_task = self.on_tab_activated(side);
                    let save_task = self.persist_session();
                    let scroll_task = self.restore_tab_scroll(side);
                    return Task::batch([scroll_task, mime_task, save_task]);
                }
                Task::none()
            }
            Message::TabNew(side) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
                let scroll_id = Self::scroll_id_for(side);
                let tab_id = self.panel_tabs_mut(side).open_duplicate(scroll_id);
                let target = self.panel_tabs(side).active_tab().cwd.clone();
                let scroll_task = self.panel_tabs_mut(side).active_tab_mut().scroll_to_top();
                let load_task = self.start_load_tab(
                    side,
                    tab_id,
                    target,
                    LoadMode::Reload {
                        select_name: None,
                        scroll_into_view: false,
                        preserve_error: false,
                    },
                );
                let save_task = self.persist_session();
                Task::batch([scroll_task, load_task, save_task])
            }
            Message::TabClose(side, idx) => {
                self.console_focused = false;
                self.open_menu = None;
                if self.panel_tabs_mut(side).close(idx) {
                    let mime_task = self.on_tab_activated(side);
                    let save_task = self.persist_session();
                    let scroll_task = self.restore_tab_scroll(side);
                    return Task::batch([scroll_task, mime_task, save_task]);
                }
                Task::none()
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
            Message::OpenOptions => self.open_options(),
            Message::CloseOptions => self.close_options(),
            Message::SelectOptionsCategory(category) => {
                self.options_category = category;
                if !self.expanded_categories.insert(category) {
                    self.expanded_categories.remove(&category);
                }
                Task::none()
            }
            Message::SetOpenFolderOnSingleClick(enabled) => {
                self.config.file_browsing.open_folder_on_single_click = enabled;
                self.persist_config()
            }
            Message::SetQuickFilterCase(mode) => {
                self.config.file_browsing.quick_filter_case_sensitivity = mode;
                self.left.apply_filter_all(mode);
                self.right.apply_filter_all(mode);
                self.persist_config()
            }
            Message::SetQuickFilterShortcut(shortcut) => {
                self.config.file_browsing.quick_filter_shortcut = shortcut;
                self.persist_config()
            }
            Message::SetColumnWidth(col, width) => {
                self.config.file_browsing.column_widths.set(col, width);
                self.persist_config()
            }
            Message::ColumnResizeStart(col, dir) => self.handle_column_resize_start(col, dir),
            Message::ColumnResizeMove(x) => self.handle_column_resize_move(x),
            Message::ColumnResizeEnd => self.handle_column_resize_end(),
            Message::OpenAbout => self.open_about(),
            Message::CloseAbout => self.close_about(),
            Message::DialogInputChanged(value) => self.handle_dialog_input_changed(value),
            Message::DialogConfirm => self.confirm_dialog(),
            Message::DialogCancel => self.close_dialog(),
            Message::PollActiveOp => self.handle_poll_active_op(),
            Message::ResolveConflict(resolution) => self.handle_resolve_conflict(resolution),
            Message::CancelActiveOp => self.cancel_active_op(),
            Message::ReloadActive => {
                self.open_menu = None;
                let side = self.active;
                let target = self.active_panel().cwd.clone();
                self.start_load_active(
                    side,
                    target,
                    LoadMode::Reload {
                        select_name: None,
                        scroll_into_view: false,
                        preserve_error: false,
                    },
                )
            }
            Message::KeyPressed(key, physical_key, location, modifiers) => {
                self.handle_key(key, physical_key, location, modifiers)
            }
            Message::DirectoryLoaded {
                side,
                tab_id,
                generation,
                target,
                mode,
                result,
            } => self.handle_directory_loaded(side, tab_id, generation, target, mode, result),
            Message::MimeAndIconsReady {
                side,
                tab_id,
                generation,
                mimes,
                sniffed,
                icons,
            } => self.handle_mime_and_icons_ready(side, tab_id, generation, mimes, sniffed, icons),
            Message::PropertiesMimeReady { path, mime } => {
                if let Some((_, prop_entry)) = &mut self.properties_window
                    && prop_entry.path == path && prop_entry.mime_type.is_none() {
                        prop_entry.mime_type = mime;
                    }
                Task::none()
            }
            Message::ConflictIconsReady {
                src_path,
                src_mime,
                dst_path,
                dst_mime,
                icons,
            } => {
                self.icons.apply_resolved(icons);
                if let Some(active) = &mut self.active_op
                    && let Some(conflict) = &mut active.progress.conflict
                {
                    if conflict.src.path == src_path && conflict.src.mime_type.is_none() {
                        conflict.src.mime_type = src_mime;
                    }
                    if conflict.dst.path == dst_path && conflict.dst.mime_type.is_none() {
                        conflict.dst.mime_type = dst_mime;
                    }
                }
                Task::none()
            }
            Message::CreateDirFinished {
                side,
                tab_id,
                name,
                result,
            } => self.handle_create_dir_finished(side, tab_id, name, result),
            Message::CreateFileFinished {
                side,
                tab_id,
                target,
                name,
                result,
            } => self.handle_create_file_finished(side, tab_id, target, name, result),
            Message::DeleteFinished { error } => self.handle_delete_finished(error),
            Message::ConfigSaved(result) => {
                self.config_error = result.err();
                Task::none()
            }
            Message::SessionSaved(result) => {
                if let Err(err) = result {
                    eprintln!("Warning: {err}");
                }
                Task::none()
            }
            Message::LaunchFinished(result) => {
                if let Err(err) = result {
                    self.active_panel_mut().error = Some(err);
                }
                Task::none()
            }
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
