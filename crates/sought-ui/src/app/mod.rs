mod clipboard;
mod command;
mod dialogs;
mod directory;
mod dnd;
mod drives;
mod elevation;
mod keyboard;
mod message;
mod navigation;
mod panel;
mod pointer;
mod preview;
mod state;
mod tasks;
mod view;
mod watch;

pub use clipboard::ClipboardState;
pub use dialogs::{ActiveOp, Dialog};
pub use directory::{DirectorySort, DirectoryUpdate, ListingStatus};
pub use dnd::{ActiveDrag, DndState, DragCandidate, DropTarget, DropZones, ExternalHoverState};
pub use drives::{DriveContextMenuState, DriveState};
pub use elevation::{ElevationState, PendingElevation, PropertiesMetaState};
pub use message::{
    CONSOLE_INPUT_ID, DIALOG_INPUT_ID, FILTER_INPUT_ID, FsRef, LoadMode, Message, Side, TopMenu,
};
pub use panel::{
    DirHistory, LoadedDirectory, MAX_TAB_HISTORY, PanelState, QuickFilterMode, TabGroup,
};
pub use pointer::{ContextMenuState, TabContextMenuState};
pub use preview::{PreviewState, QuickViewState};
pub use state::{Appearance, MenuState, OptionsState, WindowState};
pub use watch::{
    WatchState, WATCH_CREATE_DEBOUNCE, WATCH_CREATE_TICK, WATCH_EVENT_DEBOUNCE,
    WATCH_EVENT_MAX_WAIT, WATCH_EVENT_TICK,
};

use crate::dnd::{DndPlatform, ExternalInboundEvent, SystemDndPlatform};
use crate::gestures::{GesturePlatform, SystemGesturePlatform};
use crate::icons::IconSet;
use crate::launcher::{Launcher, SystemLauncher};
use dialogs::base_window_settings;
use dnd::TAB_HOVER_TICK;
use iced::keyboard::Modifiers;
use iced::widget::{operation, Id};
use iced::{event, mouse, time, window, Event, Point, Size, Subscription, Task, Theme};
use pointer::{PointerState, RIGHT_HOLD_TICK};
use sought_clipboard::{Clipboard, SystemClipboard};
use sought_config::{
    load_or_init, Config, ConfigStore, NullConfigStore, NullSessionStore, SessionStore,
    TomlFileStore, TomlSessionStore,
};
use sought_console::Console;
use sought_drives::{DriveManager, SystemDriveManager};
use sought_elevate::{ElevationManager, SystemElevationManager};
use sought_fs::mounts::MountRegistry;
use sought_fs::{FileOpKind, FileSystem, LocalFs};
use sought_theme::{detect_theme, AppPalette, Rgb};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tasks::CoalescedWriter;

fn cursor_positions() -> &'static Mutex<HashMap<window::Id, (Point, u64)>> {
    static MAP: OnceLock<Mutex<HashMap<window::Id, (Point, u64)>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn record_cursor_pos(id: window::Id, pos: Point) {
    if let Ok(mut map) = cursor_positions().lock() {
        let next_seq = map.get(&id).map_or(1, |(_, seq)| seq.wrapping_add(1));
        map.insert(id, (pos, next_seq));
    }
}

fn load_cursor_pos(id: window::Id) -> Option<(Point, u64)> {
    cursor_positions().lock().ok()?.get(&id).copied()
}

pub(super) fn remove_cursor_pos(id: window::Id) {
    if let Ok(mut map) = cursor_positions().lock() {
        map.remove(&id);
    }
}

pub struct Sought {
    pub windows: WindowState,
    pub preview: PreviewState,
    pub dnd: DndState,
    pub clipboard: ClipboardState,
    pub drives: DriveState,
    pub elevation: ElevationState,
    pub menus: MenuState,
    pub watch: WatchState,
    pointer: PointerState,
    appearance: Appearance,
    config_writer: CoalescedWriter<dyn ConfigStore>,
    session_writer: CoalescedWriter<dyn SessionStore>,
    launcher: Arc<dyn Launcher>,
    mounts: Arc<MountRegistry>,
    config: Config,
    config_warnings: Vec<String>,
    config_error: Option<String>,
    dialog: Option<(window::Id, Dialog)>,
    active_op: Option<ActiveOp>,
    left: TabGroup,
    right: TabGroup,
    active: Side,
    console: Console,
    filter_focused: bool,
    history_dropdown: Option<(Side, f32)>,
    modifiers: Modifiers,
}

/// Injected dependencies for constructing [`Sought`] in production, E2E tests,
/// or headless screenshot generation without touching the local filesystem or OS.
pub struct AppDeps {
    pub mounts: Arc<MountRegistry>,
    pub left_fs: Arc<dyn FileSystem>,
    pub right_fs: Arc<dyn FileSystem>,
    pub left_start: PathBuf,
    pub right_start: PathBuf,
    pub config_store: Arc<dyn ConfigStore>,
    pub session_store: Arc<dyn SessionStore>,
    pub launcher: Arc<dyn Launcher>,
    pub dnd: Arc<dyn DndPlatform>,
    pub gestures: Arc<dyn GesturePlatform>,
    pub clipboard: Arc<dyn Clipboard>,
    pub drive_manager: Arc<dyn DriveManager>,
    pub elevation_manager: Arc<dyn ElevationManager>,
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
        let (config, config_warnings, config_error) = load_or_init(deps.config_store.as_ref());

        let saved_session = match deps.session_store.load() {
            Ok(session) => session,
            Err(err) => {
                eprintln!("Warning: {err}");
                None
            }
        };

        let mut left = TabGroup::from_session(
            deps.left_fs,
            saved_session.as_ref().map(|s| &s.left),
            deps.left_start,
            "panel-left-scroll",
        );
        let mut right = TabGroup::from_session(
            deps.right_fs,
            saved_session.as_ref().map(|s| &s.right),
            deps.right_start,
            "panel-right-scroll",
        );
        let ignore_dot = config.file_browsing.sort_ignore_leading_dot;
        let case_mode = config.file_browsing.quick_filter_case_sensitivity;
        left.apply_sort_ignore_leading_dot_all(ignore_dot, case_mode);
        right.apply_sort_ignore_leading_dot_all(ignore_dot, case_mode);

        let command_history = saved_session
            .as_ref()
            .map(|s| s.command_history.clone())
            .unwrap_or_default();

        let mut appearance = Appearance::new(deps.palette, deps.icons);
        appearance.apply_color_config(&config.color);

        let mut app = Self {
            windows: WindowState::new(main_window, deps.window_size),
            preview: PreviewState::new(deps.gestures),
            dnd: DndState::new(deps.dnd),
            clipboard: ClipboardState::new(deps.clipboard),
            drives: DriveState::new(deps.drive_manager),
            elevation: ElevationState::new(deps.elevation_manager),
            menus: MenuState::new(),
            watch: WatchState::new(),
            pointer: PointerState::new(),
            appearance,
            config_writer: CoalescedWriter::new(deps.config_store),
            session_writer: CoalescedWriter::new(deps.session_store),
            launcher: deps.launcher,
            mounts: deps.mounts,
            config,
            config_warnings,
            config_error,
            dialog: None,
            active_op: None,
            left,
            right,
            active: Side::Left,
            console: Console::new(command_history),
            filter_focused: false,
            history_dropdown: None,
            modifiers: Modifiers::empty(),
        };

        let initial_loads = app.load_all_initial_tabs();
        app.sync_panel_row_heights();
        let initial_drives = app.refresh_drives();
        app.sync_watches();
        (app, Task::batch([initial_loads, initial_drives]))
    }

    pub fn new() -> (Self, Task<Message>) {
        let theme_info = detect_theme();
        let palette = theme_info.palette;
        let config_store: Arc<dyn ConfigStore> = match TomlFileStore::default_path() {
            Some(path) => Arc::new(TomlFileStore::new(path)),
            None => Arc::new(NullConfigStore),
        };
        let (startup_config, _, _) = sought_config::load_or_init(config_store.as_ref());
        let startup_icon_px =
            crate::ui::panel::icon_size_for_font_size(startup_config.fonts.file_list.clamped_size())
                as u16;
        let icon_bucket = crate::icons::platform_icon_bucket(startup_icon_px);
        let icons = IconSet::load(
            theme_info.icon_theme.as_deref(),
            palette.is_dark,
            icon_bucket,
        );

        let session_store: Arc<dyn SessionStore> = match TomlSessionStore::default_path() {
            Some(path) => Arc::new(TomlSessionStore::new(path)),
            None => Arc::new(NullSessionStore),
        };

        let mounts = Arc::new(MountRegistry::new(Arc::new(LocalFs)).with_scratch_store(Arc::new(LocalFs)));
        let left_fs = Arc::clone(mounts.local_fs());
        let right_fs = Arc::clone(mounts.local_fs());
        let fallback_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let left_start = dirs::home_dir().unwrap_or_else(|| fallback_cwd.clone());
        let right_start = root_dir().unwrap_or(fallback_cwd);

        #[cfg(all(target_os = "linux", feature = "desktop-integration"))]
        crate::app_icon::ensure_linux_desktop_integration();

        let (main_window, open_main) = window::open(window::Settings {
            maximized: true,
            ..base_window_settings()
        });

        let dnd: Arc<dyn DndPlatform> = Arc::new(SystemDndPlatform::new());
        let dnd_attach = Arc::clone(&dnd);
        let gestures: Arc<dyn GesturePlatform> = Arc::new(SystemGesturePlatform::new());
        let gestures_attach = Arc::clone(&gestures);
        let clipboard: Arc<dyn Clipboard> = Arc::new(SystemClipboard::new());
        let clipboard_attach = Arc::clone(&clipboard);
        let (app, initial_loads) = Self::from_deps(
            AppDeps {
                mounts,
                left_fs,
                right_fs,
                left_start,
                right_start,
                config_store,
                session_store,
                launcher: Arc::new(SystemLauncher),
                dnd,
                gestures,
                clipboard,
                drive_manager: Arc::new(SystemDriveManager::new()),
                elevation_manager: Arc::new(SystemElevationManager::new()),
                palette,
                icons,
                window_size: Size::new(1280.0, 768.0),
            },
            main_window,
        );

        let attach_task = window::run(main_window, move |w| {
            #[cfg(target_os = "macos")]
            crate::app_icon::apply_macos_app_icon();

            let Ok(display) = w.display_handle() else {
                return (None, None);
            };
            let Ok(handle) = w.window_handle() else {
                return (None, None);
            };
            #[cfg(windows)]
            crate::app_icon::apply_windows_window_icon(handle.as_raw());
            #[cfg(target_os = "linux")]
            if let raw_window_handle::RawDisplayHandle::Wayland(d) = display.as_raw() {
                clipboard_attach.attach_wayland_display(d.display.as_ptr());
            }
            let _ = &clipboard_attach;
            let dnd_rx = dnd_attach.attach_window(display.as_raw(), handle.as_raw());
            let gesture_rx =
                gestures_attach.attach_window(main_window, display.as_raw(), handle.as_raw());
            (dnd_rx, gesture_rx)
        })
        .then(|(dnd_rx, gesture_rx)| {
            let mut tasks = Vec::new();
            if let Some(rx) = dnd_rx {
                tasks.push(Task::stream(rx).map(Message::ExternalInbound));
            }
            if let Some(rx) = gesture_rx {
                tasks.push(Task::stream(rx).map(|ev| Message::PinchZoom {
                    window_id: ev.window_id,
                    factor: ev.factor,
                }));
            }
            Task::batch(tasks)
        });

        (
            app,
            Task::batch([open_main.discard(), initial_loads, attach_task]),
        )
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

    pub fn palette(&self) -> AppPalette {
        self.appearance.palette
    }

    pub fn config_warnings(&self) -> &[String] {
        &self.config_warnings
    }

    pub fn config_error(&self) -> Option<&str> {
        self.config_error.as_deref()
    }

    pub fn dialog(&self) -> Option<(window::Id, &Dialog)> {
        self.dialog.as_ref().map(|(id, d)| (*id, d))
    }

    pub fn active_op_window(&self) -> Option<window::Id> {
        self.active_op.as_ref().map(|a| a.window_id)
    }

    pub fn active_op_permission_prompt(&self) -> Option<&sought_fs::PermissionPrompt> {
        self.active_op
            .as_ref()
            .and_then(|a| a.progress.permission_prompt.as_ref())
    }

    pub fn listens_for_captured_escape(&self) -> bool {
        self.dialog.is_some()
            || self.windows.options.window.is_some()
            || self.windows.properties.is_some()
            || (self.active_panel().filter_active && self.filter_focused)
            || self.console.focused
    }

    pub fn has_active_conflict(&self) -> bool {
        self.active_op
            .as_ref()
            .is_some_and(|a| a.progress.conflict.is_some())
    }

    pub fn console(&self) -> &Console {
        &self.console
    }

    pub fn console_mut(&mut self) -> &mut Console {
        &mut self.console
    }

    pub fn history_dropdown(&self) -> Option<Side> {
        self.history_dropdown.map(|(side, _)| side)
    }

    pub fn title(&self, window: window::Id) -> String {
        if let Some(title) = self.windows.title_for(window) {
            return title;
        }
        if let Some(previewer) = self.preview.windows.get(&window) {
            return previewer.window_title();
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
                    Dialog::CreateFromClipboard { .. } => "New file from clipboard",
                    Dialog::OpenWith { .. } => "Open with",
                    Dialog::Delete { .. } => "Confirm delete",
                    Dialog::LockedTabNotice => "Tab is locked",
                    Dialog::ElevationConfirm { title, .. } => title.as_str(),
                }
                .to_string();
            }
        if let Some(active) = &self.active_op
            && window == active.window_id
        {
            if active.progress.permission_prompt.is_some() {
                return "Permission denied".to_string();
            }
            if active.progress.conflict.is_some() {
                return "File conflict".to_string();
            }
            return match active.progress.kind {
                FileOpKind::Copy => "Copying...",
                FileOpKind::Move => "Moving...",
                FileOpKind::Delete => "Deleting...",
            }
            .to_string();
        }
        "sought".to_string()
    }

    pub fn theme(&self, _window: window::Id) -> Theme {
        self.appearance.theme.clone()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let keyboard = iced::keyboard::listen().filter_map(|event| match event {
            iced::keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                location,
                modifiers,
                text,
                ..
            } => {
                // On layouts like German QWERTZ, `>` is produced with Shift+<, where `key` is
                // the unmodified `<` while `modified_key`/`text` is `>`. Normalize it so `>`
                // works across keyboard layouts.
                let effective_key = if text.as_deref() == Some(">")
                    || matches!(&modified_key, iced::keyboard::Key::Character(c) if c == ">")
                {
                    iced::keyboard::Key::Character(">".into())
                } else {
                    key
                };
                Some(Message::KeyPressed(
                    effective_key,
                    physical_key,
                    location,
                    modifiers,
                ))
            }
            iced::keyboard::Event::ModifiersChanged(mods) => Some(Message::ModifiersChanged(mods)),
            _ => None,
        });

        let resizes = window::resize_events()
            .map(|(id, size)| Message::WindowResized(id, size.width, size.height));
        let closes = window::close_events().map(Message::WindowClosed);

        let global_events = event::listen_with(|evt, status, id| match evt {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                record_cursor_pos(id, position);
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { y, .. },
            }) if matches!(status, event::Status::Captured) => {
                Some(Message::TouchpadScrolled(id, y))
            }
            Event::Window(window::Event::Focused) => Some(Message::WindowFocused(id)),
            Event::Window(window::Event::Unfocused) => Some(Message::WindowUnfocused(id)),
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

        let mut subs = vec![keyboard, resizes, closes, global_events];
        if self.listens_for_captured_escape() {
            subs.push(event::listen_with(|evt, status, _id| match evt {
                Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    physical_key,
                    location,
                    modifiers,
                    ..
                }) if modifiers.is_empty() && matches!(status, event::Status::Captured) => {
                    Some(Message::KeyPressed(
                        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                        physical_key,
                        location,
                        modifiers,
                    ))
                }
                _ => None,
            }));
        }
        if self
            .active_op
            .as_ref()
            .is_some_and(|op| {
                op.progress.conflict.is_none() && op.progress.permission_prompt.is_none()
            })
        {
            subs.push(time::every(Duration::from_millis(50)).map(|_| Message::PollActiveOp));
        }
        if self.elevation.is_active() {
            subs.push(time::every(Duration::from_secs(1)).map(|_| Message::ElevationStatusTick));
        }
        if self.dnd.is_dragging() {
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
        if self.dnd.has_hovered_tab() {
            subs.push(time::every(TAB_HOVER_TICK).map(|_| Message::DragTabHoverTick));
        }
        if let Some(drag) = self.pointer.right_drag {
            subs.push(event::listen_with(|evt, _status, _id| match evt {
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))
                | Event::Window(window::Event::Unfocused) => Some(Message::RightDragEnded),
                _ => None,
            }));
            if !drag.moved && !drag.instant_menu {
                subs.push(time::every(RIGHT_HOLD_TICK).map(|_| Message::RightHoldTick));
            }
        }
        if self.console.focused || (self.active_panel().filter_active && !self.filter_focused) {
            subs.push(event::listen_with(|evt, _status, id| match evt {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    Some(Message::CheckInputFocus(id))
                }
                _ => None,
            }));
        }
        if self.pointer.col_resize.is_some() {
            subs.push(event::listen_with(|evt, _status, _id| match evt {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::ColumnResizeMove(position.x))
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | Event::Window(window::Event::Unfocused) => Some(Message::ColumnResizeEnd),
                _ => None,
            }));
        }
        if self.config.file_browsing.auto_refresh {
            subs.push(self.watch.subscription());
        }
        if self.watch.has_pending_events() {
            subs.push(time::every(WATCH_EVENT_TICK).map(|_| Message::FsWatchTick));
        } else if self.config.file_browsing.auto_refresh && self.watch.has_pending_creates() {
            subs.push(time::every(WATCH_CREATE_TICK).map(|_| Message::FsWatchTick));
        }
        subs.push(self.drives.subscription());
        Subscription::batch(subs)
    }

    pub(super) fn sync_cursor_pos(&mut self) {
        self.pointer.sync_cursor(self.windows.main);
    }

    pub(super) fn dismiss_transient_ui(&mut self) {
        self.console.focused = false;
        self.filter_focused = false;
        self.preview.unfocus_quick_view();
        self.menus.close_all();
        self.history_dropdown = None;
    }

    pub(super) fn suppress_hover_cursor(&mut self) {
        self.pointer.suppress_hover(self.windows.main);
    }

    fn fallback_viewport_height(&self) -> f32 {
        self.windows.fallback_viewport_height()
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

    pub(super) fn set_active_side(&mut self, side: Side) {
        if self.active != side {
            self.active = side;
            self.console.clear_context();
        }
    }

    pub fn active_panel(&self) -> &PanelState {
        self.panel_tabs(self.active).active_tab()
    }

    pub fn inactive_panel(&self) -> &PanelState {
        self.panel_tabs(self.active.toggle()).active_tab()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.update_message(message);
        // Programmatic scrolling, filtering, and tab switches change the viewport as well.
        let left_icons = self.update_viewport_icons(Side::Left);
        let right_icons = self.update_viewport_icons(Side::Right);
        if left_icons.units() == 0 && right_icons.units() == 0 {
            task
        } else {
            Task::batch([task, left_icons, right_icons])
        }
    }

    fn update_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::BackgroundTaskFailed(error) => {
                self.active_panel_mut().error = Some(error.to_string());
                Task::none()
            }

            Message::PanelFocused(side) => {
                self.set_active_side(side);
                self.dismiss_transient_ui();
                Task::none()
            }
            Message::PanelScrolled(side, viewport) => {
                let panel = self.panel_tabs_mut(side).active_tab_mut();
                panel.scroll_y = viewport.absolute_offset().y;
                panel.viewport_height = viewport.bounds().height;
                Task::none()
            }
            Message::PanelViewportResized {
                side,
                tab_id,
                height,
            } => {
                let panel = self.panel_tabs_mut(side).active_tab_mut();
                if panel.id == tab_id {
                    panel.resize_viewport(height)
                } else {
                    Task::none()
                }
            }
            Message::WindowResized(id, width, height) => {
                self.windows.on_resized(id, width, height);
                Task::none()
            }
            Message::WindowFocused(id) => {
                self.windows.on_focused(id);
                Task::none()
            }
            Message::WindowUnfocused(id) => {
                self.windows.on_unfocused(id);
                if id == self.windows.main {
                    self.dnd.on_main_window_unfocused();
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
            Message::DragCursorLeftWindow => self.handle_drag_cursor_left_window(),
            Message::DropZonesMeasured(zones) => self.handle_drop_zones_measured(zones),
            Message::ExternalDragFinished(outcome) => self.handle_external_drag_finished(outcome),
            Message::ExternalInbound(evt) => self.handle_external_inbound(evt),
            Message::ModifiersChanged(mods) => {
                self.modifiers = mods;
                for previewer in self.preview.windows.values_mut() {
                    previewer.set_modifiers(mods);
                }
                if let Some(qv) = &mut self.preview.quick_view {
                    qv.previewer.set_modifiers(mods);
                }
                Task::none()
            }
            Message::RowMiddleClicked(side, idx) => self.handle_row_middle_clicked(side, idx),
            Message::RowRightClicked(side, idx) => self.handle_row_right_clicked(side, idx),
            Message::RowHovered(side, idx) => self.handle_row_hovered(side, idx),
            Message::RightDragEnded => self.handle_right_drag_ended(),
            Message::CursorMoved(position) => self.handle_cursor_moved(position),
            Message::TouchpadScrolled(id, delta_y) => self.handle_touchpad_scrolled(id, delta_y),
            Message::RightHoldTick => self.handle_right_hold_tick(),
            Message::CloseContextMenu => {
                self.menus.context = None;
                Task::none()
            }
            Message::ContextToggleNewSubmenu => {
                if let Some(menu) = &mut self.menus.context {
                    menu.new_submenu_open = !menu.new_submenu_open;
                }
                Task::none()
            }
            Message::ContextShowNewSubmenu => {
                if let Some(menu) = &mut self.menus.context {
                    menu.new_submenu_open = true;
                }
                Task::none()
            }
            Message::ContextOpenInNewTab => self.handle_context_open_in_new_tab(),
            Message::ContextOpenWith => self.handle_context_open_with(),
            Message::ContextPreview => {
                self.menus.context = None;
                self.open_preview_selected()
            }
            Message::ContextDelete => self.handle_context_delete(),
            Message::ContextProperties => self.handle_context_properties(),
            Message::ContextCopy => {
                if let Some(menu) = self.menus.context.take() {
                    self.active = menu.side;
                    return self.handle_clipboard_copy();
                }
                Task::none()
            }
            Message::ContextCut => {
                if let Some(menu) = self.menus.context.take() {
                    self.active = menu.side;
                    return self.handle_clipboard_cut();
                }
                Task::none()
            }
            Message::ContextCopyPaths => {
                if let Some(menu) = self.menus.context.take() {
                    self.active = menu.side;
                    return self.handle_clipboard_copy_paths();
                }
                Task::none()
            }
            Message::ContextPaste => {
                if let Some(menu) = self.menus.context.take() {
                    self.active = menu.side;
                    return self.handle_clipboard_paste(false);
                }
                Task::none()
            }
            Message::ContextNewFromClipboard => {
                if let Some(menu) = self.menus.context.take() {
                    self.active = menu.side;
                    return self.handle_clipboard_paste(true);
                }
                Task::none()
            }
            Message::ContextNewFolder => {
                if let Some(menu) = self.menus.context.take() {
                    self.active = menu.side;
                    return self.open_dialog(Dialog::CreateDir {
                        input: String::new(),
                    });
                }
                Task::none()
            }
            Message::ContextNewFile => {
                if let Some(menu) = self.menus.context.take() {
                    self.active = menu.side;
                    return self.open_dialog(Dialog::CreateFile {
                        input: String::new(),
                    });
                }
                Task::none()
            }
            Message::CloseProperties => self.close_properties(),
            Message::PropertiesOwnerReady { path, owner } => {
                if let Some((_, prop_entry)) = &self.windows.properties
                    && prop_entry.path == path
                {
                    self.elevation.properties_meta.owner = owner;
                }
                Task::none()
            }
            Message::PropertiesModeBitToggled(bit) => {
                if let Some(m) = self.elevation.properties_meta.mode.as_mut() {
                    *m ^= bit;
                    self.elevation.properties_meta.sync_octal_from_mode();
                    self.elevation.properties_meta.status_message = None;
                }
                Task::none()
            }
            Message::PropertiesOctalChanged(raw) => {
                self.elevation.properties_meta.octal_input = raw.clone();
                if let Ok(parsed) = u32::from_str_radix(raw.trim(), 8)
                    && parsed <= 0o7777
                {
                    self.elevation.properties_meta.mode = Some(parsed);
                    self.elevation.properties_meta.status_message = None;
                }
                Task::none()
            }
            Message::PropertiesReadonlyToggled(val) => {
                self.elevation.properties_meta.readonly = val;
                self.elevation.properties_meta.status_message = None;
                Task::none()
            }
            Message::ApplyPropertiesPermissions => {
                let (Some((window, entry)), Some(fs)) = (&self.windows.properties, &self.elevation.properties_fs) else {
                    return Task::none();
                };
                let path = entry.path.clone();
                let window = *window;
                let mode = if entry.mode.is_some() {
                    let parsed = u32::from_str_radix(self.elevation.properties_meta.octal_input.trim(), 8);
                    let Some(mode) = parsed.ok().filter(|mode| *mode <= 0o7777) else {
                        self.elevation.properties_meta.status_message = Some("Enter an octal mode between 0000 and 7777.".into());
                        return Task::none();
                    };
                    Some(mode)
                } else {
                    None
                };
                let readonly = self.elevation.properties_meta.readonly;
                let fs = Arc::clone(fs);
                tasks::spawn_blocking(move || {
                    let res = if let Some(m) = mode {
                        fs.set_permissions(&path, m)
                    } else {
                        fs.set_readonly(&path, readonly)
                    };
                    let attributes = res.as_ref().ok().and_then(|_| fs.stat_entry(&path).ok()).map(|entry| entry.attr_text);
                    Message::ApplyPropertiesPermissionsFinished {
                        window,
                        elevated: false,
                        path,
                        mode,
                        readonly,
                        attributes,
                        error: res.err(),
                    }
                })
            }
            Message::ApplyPropertiesPermissionsFinished {
                window,
                elevated,
                path,
                mode,
                readonly,
                attributes,
                error,
            } => {
                let Some((id, entry)) = self.windows.properties.as_mut() else {
                    return Task::none();
                };
                if *id != window || entry.path != path {
                    return Task::none();
                }
                if let Some(err) = error {
                    if !elevated && err.is_permission_denied()
                        && self.elevation.properties_fs.as_ref().is_some_and(|fs| fs.local_path(&path).as_deref() == Some(path.as_path()))
                    {
                        let summary = format!(
                            "Changing permissions on '{}' requires elevated privileges.",
                            path.display()
                        );
                        return self.prompt_elevation(
                            PendingElevation::SetPermissions {
                                window,
                                path,
                                mode,
                                readonly,
                            },
                            summary,
                            &err,
                        );
                    }
                    self.elevation.properties_meta.status_message = Some(err.to_string());
                    return Task::none();
                }
                entry.mode = mode;
                entry.readonly = mode.map_or(readonly, |mode| mode & 0o222 == 0);
                entry.flags.readonly = entry.readonly;
                if let Some(attributes) = attributes {
                    entry.attr_text = attributes;
                }
                self.elevation.properties_meta.status_message =
                    Some("Permissions updated.".to_string());
                self.reload_all_tabs(false, None)
            }
            Message::ElevationAuthFinished {
                request_id,
                result,
                status,
            } => self.handle_elevation_auth_finished(request_id, result.map(|r| r.0), status),
            Message::ElevationStatusTick => self.handle_elevation_status_tick(),
            Message::ElevationStatusRefreshed(epoch, status) => {
                self.handle_elevation_status_refreshed(epoch, status)
            }
            Message::DropElevatedPrivileges => self.handle_drop_elevated_privileges(),
            Message::ResolvePermissionSingle => self.start_active_op_elevation(false),
            Message::ResolvePermissionAllForOp => self.start_active_op_elevation(true),
            Message::ResolvePermissionSkip => self.handle_resolve_permission_skip(),
            Message::ResolvePermissionCancel => self.handle_resolve_permission_cancel(),
            Message::SortColumnClicked(side, key) => {
                self.active = side;
                self.dismiss_transient_ui();
                let scroll_task = self.sort_directory(side, key);
                let save_task = self.persist_session();
                Task::batch([scroll_task, save_task])
            }
            Message::NavigationResolved { side, tab_id, generation, mode, outcome } => {
                self.handle_navigation_resolved(side, tab_id, generation, mode, outcome)
            }
            Message::MountedBreadcrumbClicked(side, saved) => {
                self.active = side;
                self.dismiss_transient_ui();
                self.start_saved_navigation(side, saved, LoadMode::Navigate)
            }
            Message::OpenAsArchive => {
                let Some(menu) = self.menus.context.take() else { return Task::none() };
                self.active = menu.side;
                menu.target_entry.map_or_else(Task::none, |entry| self.open_entry_layer(entry.path, true))
            }
            Message::BreadcrumbClicked(side, target) => {
                self.active = side;
                self.dismiss_transient_ui();
                self.start_load_active(side, target, LoadMode::Navigate)
            }
            Message::ToggleHistoryDropdown(side) => {
                self.sync_cursor_pos();
                self.active = side;
                let was_open = self.history_dropdown.map(|(s, _)| s) == Some(side);
                self.dismiss_transient_ui();
                if !was_open {
                    let y = if self.pointer.last_cursor_pos.y > 0.0 {
                        self.pointer.last_cursor_pos.y + 12.0
                    } else {
                        126.0
                    };
                    self.history_dropdown = Some((side, y));
                }
                Task::none()
            }
            Message::CloseHistoryDropdown => {
                self.history_dropdown = None;
                Task::none()
            }
            Message::HistoryEntryClicked(side, idx) => {
                self.active = side;
                self.dismiss_transient_ui();
                self.history_jump(side, idx)
            }
            Message::TabSelected(side, idx) => self.handle_tab_selected(side, idx),
            Message::TabNew(side) => {
                self.active = side;
                self.dismiss_transient_ui();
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
            Message::TabClose(side, idx) => self.handle_tab_close(side, idx),
            Message::TabRightClicked(side, idx) => self.handle_tab_right_clicked(side, idx),
            Message::TabContextClose => self.handle_tab_context_close(),
            Message::TabContextToggleLock => self.handle_tab_context_toggle_lock(),
            Message::CloseTabContextMenu => {
                self.menus.tab_context = None;
                Task::none()
            }
            Message::DrivesLoaded { generation, result } => {
                self.handle_drives_loaded(generation, result)
            }
            Message::DriveHotplugChanged => self.refresh_drives(),
            Message::DriveClicked(side, id) => self.handle_drive_clicked(side, id, false),
            Message::DriveMiddleClicked(side, id) => self.handle_drive_clicked(side, id, true),
            Message::DriveRightClicked(side, id) => self.handle_drive_right_clicked(side, id),
            Message::DriveMountFinished {
                side,
                id,
                open_new_tab,
                result,
            } => self.handle_drive_mount_finished(side, id, open_new_tab, result),
            Message::DriveUnmountFinished {
                id,
                mount_point,
                result,
            } => self.handle_drive_unmount_finished(id, mount_point, result),
            Message::DriveEjectFinished {
                id,
                mount_point,
                result,
            } => self.handle_drive_eject_finished(id, mount_point, result),
            Message::DriveContextOpen => {
                let Some(menu) = self.menus.drive_context.take() else {
                    return Task::none();
                };
                self.handle_drive_clicked(menu.side, menu.drive_id, false)
            }
            Message::DriveContextOpenNewTab => {
                let Some(menu) = self.menus.drive_context.take() else {
                    return Task::none();
                };
                self.handle_drive_clicked(menu.side, menu.drive_id, true)
            }
            Message::DriveContextMount => {
                let Some(menu) = self.menus.drive_context.take() else {
                    return Task::none();
                };
                self.handle_drive_clicked(menu.side, menu.drive_id, false)
            }
            Message::DriveContextUnmount => {
                let Some(menu) = self.menus.drive_context.take() else {
                    return Task::none();
                };
                self.handle_drive_unmount(menu.drive_id)
            }
            Message::DriveContextEject => {
                let Some(menu) = self.menus.drive_context.take() else {
                    return Task::none();
                };
                self.handle_drive_eject(menu.drive_id)
            }
            Message::DriveContextRefresh => {
                self.menus.drive_context = None;
                self.refresh_drives()
            }
            Message::CloseDriveContextMenu => {
                self.menus.drive_context = None;
                Task::none()
            }
            Message::SetShowDriveBar(enabled) => {
                self.config.drives.show_drive_bar = enabled;
                self.persist_config()
            }
            Message::SetShowHomeDrive(enabled) => {
                self.config.drives.show_home = enabled;
                let save = self.persist_config();
                let refresh = self.refresh_drives();
                Task::batch([save, refresh])
            }
            Message::SetShowUnmountedDrives(enabled) => {
                self.config.drives.show_unmounted = enabled;
                let save = self.persist_config();
                let refresh = self.refresh_drives();
                Task::batch([save, refresh])
            }
            Message::SetShowIgnoredDrives(enabled) => {
                self.config.drives.show_ignored = enabled;
                let save = self.persist_config();
                let refresh = self.refresh_drives();
                Task::batch([save, refresh])
            }
            Message::SetDriveClickBehavior(mode) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.drives.click_behavior = mode;
                self.persist_config()
            }
            Message::SetHiddenMountsInput(raw) => {
                self.config.drives.hidden_mounts = raw
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                let save = self.persist_config();
                let refresh = self.refresh_drives();
                Task::batch([save, refresh])
            }
            Message::ConsoleChanged(value) => {
                self.console.input = value;
                self.console.reset_history_nav();
                Task::none()
            }
            Message::ConsoleFocused => {
                self.console.focused = true;
                self.filter_focused = false;
                self.menus.open = None;
                Task::none()
            }
            Message::ConsoleFocusChecked(focused) => {
                self.console.focused = focused;
                Task::none()
            }
            Message::ConsoleSubmit => self.handle_console_submit(),
            Message::ConsoleClearOutput => {
                self.console.clear_output();
                Task::none()
            }
            Message::ConsoleCommandFinished {
                id,
                command,
                result,
                reload_cwd,
                reload_fs,
                in_terminal,
            } => self.handle_console_command_finished(
                id,
                command,
                result,
                reload_cwd,
                reload_fs.0,
                in_terminal,
            ),
            Message::CloseCommandHelp => self.close_command_help(),
            Message::OpenQuickFilter(mode) => {
                self.menus.open = None;
                self.open_quick_filter(mode)
            }
            Message::FilterChanged(value) => {
                self.filter_focused = true;
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                panel.set_filter(value, case_mode);
                let scroll = match panel.filter_mode {
                    QuickFilterMode::Filter => panel.scroll_to_top(),
                    QuickFilterMode::Search => panel.scroll_cursor_into_view(fallback_h),
                };
                let qv = self.sync_quick_view();
                Task::batch([scroll, qv])
            }
            Message::FilterToggleMode => self.toggle_quick_filter_mode(),
            Message::FilterToggleRegex => {
                self.filter_focused = true;
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                panel.filter_regex = !panel.filter_regex;
                panel.apply_filter(case_mode);
                let scroll = panel.scroll_cursor_into_view(fallback_h);
                let qv = self.sync_quick_view();
                Task::batch([scroll, qv, operation::focus(Id::new(FILTER_INPUT_ID))])
            }
            Message::FilterCycleCase => {
                self.filter_focused = true;
                let default_case = self.config.file_browsing.quick_filter_case_sensitivity;
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                panel.filter_case_mode = panel.filter_case_mode.cycle();
                panel.apply_filter(default_case);
                let scroll = panel.scroll_cursor_into_view(fallback_h);
                let qv = self.sync_quick_view();
                Task::batch([scroll, qv, operation::focus(Id::new(FILTER_INPUT_ID))])
            }
            Message::FilterClose => {
                self.filter_focused = false;
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                panel.clear_filter();
                panel.scroll_cursor_into_view(fallback_h)
            }
            Message::CheckInputFocus(id) => {
                if id != self.windows.main {
                    return Task::none();
                }
                let mut tasks = Vec::new();
                if self.active_panel().filter_active && !self.filter_focused {
                    tasks.push(
                        operation::is_focused(Id::new(FILTER_INPUT_ID))
                            .map(Message::FilterFocusChecked),
                    );
                }
                if self.console.focused {
                    tasks.push(
                        operation::is_focused(Id::new(CONSOLE_INPUT_ID))
                            .map(Message::ConsoleFocusChecked),
                    );
                }
                Task::batch(tasks)
            }
            Message::FilterFocusChecked(focused) => {
                self.filter_focused = self.active_panel().filter_active && focused;
                Task::none()
            }
            Message::ToggleMenu(menu) => {
                self.menus.open = if self.menus.open == Some(menu) {
                    None
                } else {
                    Some(menu)
                };
                Task::none()
            }
            Message::HoverMenu(menu) => {
                if self.menus.open.is_some() {
                    self.menus.open = Some(menu);
                }
                Task::none()
            }
            Message::CloseMenus => {
                self.menus.open = None;
                Task::none()
            }
            Message::SelectAll => {
                self.menus.open = None;
                self.active_panel_mut().select_all();
                Task::none()
            }
            Message::SelectNone => {
                self.menus.open = None;
                self.active_panel_mut().select_none();
                Task::none()
            }
            Message::SelectSameExtension => {
                self.menus.open = None;
                self.active_panel_mut().select_same_extension();
                Task::none()
            }
            Message::ClipboardCopy => {
                self.menus.open = None;
                self.handle_clipboard_copy()
            }
            Message::ClipboardCut => {
                self.menus.open = None;
                self.handle_clipboard_cut()
            }
            Message::ClipboardCopyPaths => {
                self.menus.open = None;
                self.handle_clipboard_copy_paths()
            }
            Message::ClipboardPaste => {
                self.menus.open = None;
                self.handle_clipboard_paste(false)
            }
            Message::ClipboardNewFromClipboard => {
                self.menus.open = None;
                self.handle_clipboard_paste(true)
            }
            Message::ClipboardReadFinished {
                side,
                tab_id,
                dest_dir,
                dst_fs,
                result,
                force_new_file,
            } => self.handle_clipboard_read_finished(
                side,
                tab_id,
                dest_dir,
                dst_fs.0,
                result,
                force_new_file,
            ),
            Message::ClipboardFileWritten {
                side,
                tab_id,
                name,
                result,
            } => self.handle_clipboard_file_written(side, tab_id, name, result),
            Message::ClipboardWriteFinished { error } => {
                if let Some(err) = error {
                    self.active_panel_mut().error = Some(err);
                }
                Task::none()
            }
            Message::OpenOptions => self.open_options(),
            Message::CloseOptions => self.close_options(),
            Message::OptionsDropdownOpened => {
                self.windows.options.open_dropdown_count =
                    self.windows.options.open_dropdown_count.saturating_add(1);
                Task::none()
            }
            Message::OptionsDropdownClosed => {
                self.windows.options.open_dropdown_count =
                    self.windows.options.open_dropdown_count.saturating_sub(1);
                Task::none()
            }
            Message::SelectOptionsCategory(category) => {
                self.windows.options.open_dropdown_count = 0;
                self.windows.options.category = category;
                if !self.windows.options.expanded_categories.insert(category) {
                    self.windows.options.expanded_categories.remove(&category);
                }
                Task::none()
            }
            Message::SetThemeMode(mode) => {
                self.config.color.theme_mode = mode;
                self.appearance.apply_color_config(&self.config.color);
                self.persist_config()
            }
            Message::SetCustomColorInput(slot, value) => {
                if value.trim().is_empty() {
                    self.windows.options.color_inputs.remove(&slot);
                    if self.config.color.get_custom(slot).is_some() {
                        self.config.color.set_custom(slot, None);
                        self.appearance.apply_color_config(&self.config.color);
                        return self.persist_config();
                    }
                    return Task::none();
                }
                self.windows.options.color_inputs.insert(slot, value.clone());
                if let Some(rgb) = Rgb::from_hex(&value) {
                    let normalized = rgb.to_hex();
                    if self.config.color.get_custom(slot) != Some(normalized.as_str()) {
                        self.config.color.set_custom(slot, Some(normalized));
                        self.appearance.apply_color_config(&self.config.color);
                        return self.persist_config();
                    }
                }
                Task::none()
            }
            Message::ResetCustomColor(slot) => {
                self.windows.options.color_inputs.remove(&slot);
                if self.config.color.get_custom(slot).is_some() {
                    self.config.color.set_custom(slot, None);
                    self.appearance.apply_color_config(&self.config.color);
                    return self.persist_config();
                }
                Task::none()
            }
            Message::ResetAllCustomColors => {
                self.windows.options.color_inputs.clear();
                if self.config.color.has_custom_colors() {
                    self.config.color.clear_custom_colors();
                    self.appearance.apply_color_config(&self.config.color);
                    return self.persist_config();
                }
                Task::none()
            }
            Message::SetFontFamily(area, value) => {
                let normalized = {
                    let trimmed = value.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                };
                let spec = self.config.fonts.get_mut(area);
                if spec.family != normalized {
                    spec.family = normalized;
                    return self.persist_config();
                }
                Task::none()
            }
            Message::SetFontSize(area, size) => {
                let clamped =
                    size.clamp(sought_config::MIN_FONT_SIZE, sought_config::MAX_FONT_SIZE);
                let spec = self.config.fonts.get_mut(area);
                if spec.size != clamped {
                    spec.size = clamped;
                    let save_task = self.persist_config();
                    if area == sought_config::FontArea::FileList {
                        let reload_task = self.sync_file_list_font_metrics(clamped);
                        return Task::batch([save_task, reload_task]);
                    }
                    return save_task;
                }
                Task::none()
            }
            Message::ResetFont(area) => {
                if self.config.fonts.get(area).is_custom_for(area) {
                    self.config.fonts.reset(area);
                    let save_task = self.persist_config();
                    if area == sought_config::FontArea::FileList {
                        let clamped = self.config.fonts.file_list.clamped_size();
                        let reload_task = self.sync_file_list_font_metrics(clamped);
                        return Task::batch([save_task, reload_task]);
                    }
                    return save_task;
                }
                Task::none()
            }
            Message::BaseIconsReloaded(new_icons) => {
                // Ignore stale reloads if the user already moved to another bucket.
                if new_icons.icon_size() != self.appearance.icons.icon_size() {
                    return Task::none();
                }
                self.appearance.icons = *new_icons;
                self.invalidate_icon_viewports();
                Task::none()
            }
            Message::SetOpenFolderOnSingleClick(enabled) => {
                self.config.file_browsing.open_folder_on_single_click = enabled;
                self.persist_config()
            }
            Message::SetAdvanceCursorOnSelect(enabled) => {
                self.config.file_browsing.advance_cursor_on_select = enabled;
                self.persist_config()
            }
            Message::SetAutoRefresh(enabled) => {
                self.config.file_browsing.auto_refresh = enabled;
                self.sync_watches();
                self.persist_config()
            }
            Message::SetQuickFilterHideNonMatching(hide) => {
                self.config.file_browsing.quick_filter_hide_non_matching = hide;
                self.persist_config()
            }
            Message::SetQuickFilterCase(mode) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.file_browsing.quick_filter_case_sensitivity = mode;
                self.left.apply_filter_all(mode);
                self.right.apply_filter_all(mode);
                self.persist_config()
            }
            Message::SetQuickFilterShortcut(shortcut) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.file_browsing.quick_filter_shortcut = shortcut;
                self.persist_config()
            }
            Message::SetSortIgnoreLeadingDot(ignore) => {
                self.config.file_browsing.sort_ignore_leading_dot = ignore;
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                self.left.apply_sort_ignore_leading_dot_all(ignore, case_mode);
                self.right.apply_sort_ignore_leading_dot_all(ignore, case_mode);
                self.persist_config()
            }
            Message::SetPreventLockedTabNavigation(enabled) => {
                self.config.file_browsing.prevent_locked_tab_navigation = enabled;
                self.persist_config()
            }
            Message::SetBreadcrumbSeparator(separator) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.file_browsing.breadcrumb_separator = separator;
                self.persist_config()
            }
            Message::SetRightClickMode(mode) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.file_browsing.right_click_mode = mode;
                self.persist_config()
            }
            Message::SetRightClickHoldMs(ms) => {
                self.config.file_browsing.right_click_hold_ms =
                    ms.clamp(sought_config::MIN_RIGHT_CLICK_HOLD_MS, sought_config::MAX_RIGHT_CLICK_HOLD_MS);
                self.persist_config()
            }
            Message::SetColumnWidth(col, width) => {
                self.config.file_browsing.column_widths.set(col, width);
                Task::none()
            }
            Message::SetCommandExecutionMode(mode) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.command_line.execution_mode = mode;
                self.persist_config()
            }
            Message::SetDirectTypingAction(action) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.file_browsing.direct_typing_action = action;
                self.persist_config()
            }
            Message::SetPreviewMaxAutoLoadMb(mb) => {
                self.config.preview.max_auto_load_mb = mb;
                Task::none()
            }
            Message::SetPreviewChunkSizeKb(kb) => {
                self.config.preview.chunk_size_kb = kb;
                Task::none()
            }
            Message::SetQuickViewTabBehavior(behavior) => {
                self.windows.options.open_dropdown_count = 0;
                self.config.preview.quick_view_tab_behavior = behavior;
                self.persist_config()
            }
            Message::SetQuickViewFollowHover(enabled) => {
                self.config.preview.quick_view_follow_hover = enabled;
                self.persist_config()
            }
            Message::ToggleQuickView => self.toggle_quick_view(),
            Message::QuickViewFocused => {
                if let Some(qv) = &mut self.preview.quick_view {
                    qv.focused = true;
                }
                self.console.focused = false;
                self.filter_focused = false;
                self.menus.close_all();
                Task::none()
            }
            Message::QuickView(msg) => self.handle_quick_view_message(msg),
            Message::PreviewWindow(id, msg) => self.handle_preview_window_message(id, msg),
            Message::PinchZoom { window_id, factor } => {
                if let Some(previewer) = self.preview.windows.get_mut(&window_id) {
                    return previewer
                        .pinch_zoom(factor)
                        .map(move |m| Message::PreviewWindow(window_id, m));
                }
                if window_id == self.windows.main && self.preview.is_quick_view_active() {
                    self.sync_cursor_pos();
                    let side = if self.pointer.last_cursor_pos.x < self.windows.width * 0.5 {
                        Side::Left
                    } else {
                        Side::Right
                    };
                    if (side != self.active || self.preview.is_quick_view_focused())
                        && let Some(qv) = &mut self.preview.quick_view
                    {
                        return qv.previewer.pinch_zoom(factor).map(Message::QuickView);
                    }
                }
                Task::none()
            }
            Message::PersistConfig => self.persist_config(),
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
                self.menus.open = None;
                let side = self.active;
                if self.active_panel().has_unavailable_location() {
                    return self.start_saved_navigation(side, self.active_panel().saved_location(), LoadMode::History { index: self.active_panel().history.index });
                }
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
                self.suppress_hover_cursor();
                self.handle_key(key, physical_key, location, modifiers)
            }
            Message::DirectoryPage { side, tab_id, generation, update } => {
                self.handle_directory_page(side, tab_id, generation, update)
            }
            Message::DirectorySorted(request, result) => self.apply_directory_sort(request, result),
            Message::MimeAndIconsReady {
                side,
                tab_id,
                generation,
                mimes,
                sniffed,
                icon_size,
                icons,
            } => {
                let tabs = match side {
                    Side::Left => &mut self.left,
                    Side::Right => &mut self.right,
                };
                let active_tab = tabs.active_tab().id == tab_id;
                let Some(tab) = tabs.find_tab_mut(tab_id) else {
                    return Task::none();
                };
                if tab.generation != generation {
                    return Task::none();
                }
                if let Some((_, entry)) = &mut self.windows.properties
                    && let Some((_, mime)) = mimes.iter().find(|(path, _)| path == &entry.path)
                {
                    entry.mime_type = Some(mime.clone());
                }
                tab.mark_sniffed(sniffed);
                tab.apply_mime_updates(mimes);
                if icon_size == self.appearance.icons.icon_size() {
                    self.apply_resolved_icons(icons);
                }
                if active_tab && side == self.active && self.preview.is_quick_view_active() {
                    self.sync_quick_view()
                } else {
                    Task::none()
                }
            }
            Message::ViewportIconsFailed { side, tab_id, generation, error } => {
                if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id)
                    && tab.generation == generation
                {
                    tab.icon_work.in_flight = false;
                    tab.icon_work.checked_viewport = None;
                    eprintln!("Viewport icon work failed: {error}");
                }
                Task::none()
            }
            Message::ViewportIconsFinished {
                side,
                tab_id,
                generation,
            } => {
                let active = self.panel_tabs(side).active_tab().id == tab_id;
                if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id)
                    && tab.generation == generation
                {
                    tab.icon_work.in_flight = false;
                    if active && tab.icon_work.checked_viewport.is_none() {
                        return self.update_viewport_icons(side);
                    }
                }
                Task::none()
            }
            Message::PropertiesMimeReady { path, mime } => {
                if let Some((_, prop_entry)) = &mut self.windows.properties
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
                self.apply_resolved_icons(icons);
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
            Message::CreateDirFinished { origin, elevated, side, tab_id, target, name, result } => self.handle_create_dir_finished(side, tab_id, target, name, (origin, elevated, result)),
            Message::CreateFileFinished {
                origin,
                elevated,
                side,
                tab_id,
                target,
                name,
                result,
            } => self.handle_create_file_finished(side, tab_id, target, name, (origin, elevated, result)),
            Message::ConfigSaved(result) => {
                if result.is_ok() {
                    self.config_warnings.clear();
                }
                self.config_error = result.err();
                Task::none()
            }
            Message::ConfigWarningsRefreshed { warnings, error } => {
                self.config_warnings = warnings;
                self.config_error = error;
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
            Message::FsWatchTick => self.handle_fs_watch_tick(),
            Message::FsWatchStarted {
                watch_id,
                key,
                result,
            } => self.handle_fs_watch_started(watch_id, key, result),
            Message::FsWatchEvent { watch_id, event } => self.handle_fs_watch_event(watch_id, event),
        }
    }

    fn sync_panel_row_heights(&mut self) {
        let row_h = crate::ui::panel::row_height_for_font_size(
            self.config.fonts.file_list.clamped_size(),
        );
        for tab in &mut self.left.tabs {
            tab.row_height = row_h;
        }
        for tab in &mut self.right.tabs {
            tab.row_height = row_h;
        }
    }

    fn invalidate_icon_viewports(&mut self) {
        for tab in self.left.tabs.iter_mut().chain(&mut self.right.tabs) {
            tab.icon_work.checked_viewport = None;
        }
    }

    fn sync_file_list_font_metrics(&mut self, font_size: u16) -> Task<Message> {
        self.sync_panel_row_heights();
        let icon_px = crate::ui::panel::icon_size_for_font_size(font_size) as u16;
        let new_bucket = crate::icons::platform_icon_bucket(icon_px);
        if new_bucket == self.appearance.icons.icon_size() {
            return Task::none();
        }
        self.appearance.icons.reset_for_size(new_bucket);
        self.invalidate_icon_viewports();
        if self.appearance.icons.is_offline() {
            return Task::none();
        }
        let preferred = self.appearance.icons.preferred_theme().map(str::to_string);
        let is_dark = self.appearance.icons.is_dark();
        tasks::spawn_blocking(move || {
            let reloaded = IconSet::load(preferred.as_deref(), is_dark, new_bucket);
            Message::BaseIconsReloaded(Box::new(reloaded))
        })
    }
}

#[cfg(any(windows, test))]
fn normalize_windows_drive(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    let letter = chars.next()?;
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    match chars.as_str() {
        ":" | ":\\" | ":/" => Some(PathBuf::from(format!("{letter}:\\"))),
        _ => None,
    }
}

fn root_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("SystemDrive")
            .and_then(|v| v.to_str().and_then(normalize_windows_drive))
            .or_else(|| Some(PathBuf::from("C:\\")))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_windows_drive_ensures_trailing_backslash() {
        assert_eq!(normalize_windows_drive("D:"), Some(PathBuf::from("D:\\")));
        assert_eq!(normalize_windows_drive("C:\\"), Some(PathBuf::from("C:\\")));
        assert_eq!(normalize_windows_drive("e:/"), Some(PathBuf::from("e:\\")));
        assert_eq!(normalize_windows_drive("  D:  "), Some(PathBuf::from("D:\\")));
        assert_eq!(normalize_windows_drive(""), None);
        assert_eq!(normalize_windows_drive("1:"), None);
        assert_eq!(normalize_windows_drive("D:\\Windows"), None);
    }
}
