use crate::dnd::{DndPlatform, ExternalDragOutcome, ExternalInboundEvent, SystemDndPlatform};
use crate::icons::{IconSet, ResolvedIcons, APP_ICON_PNG};
use crate::launcher::{Launcher, SystemLauncher};
use crate::theme::build_iced_theme;
use crate::ui::chrome::{
    view_about_window, view_configuration_dropdown, view_conflict_window, view_console_bar,
    view_dialog_window, view_help_dropdown, view_icon_bar, view_mark_dropdown, view_menu_bar,
    view_progress_window,
};
use crate::ui::context_menu::{
    view_context_menu, view_drag_badge, view_hold_indicator, view_properties_window,
};
use crate::ui::options::{view_options_window, CategoryId};
use crate::ui::panel::{view_panel, DragViewState, ROW_HEIGHT};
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
    load_or_init, Config, ConfigStore, NullConfigStore, NullSessionStore, PanelSession,
    QuickFilterCase, QuickFilterShortcut, ResizableColumn, SessionState, SessionStore,
    TomlFileStore, TomlSessionStore,
};
use sought_fs::{
    detect_mime, detect_mime_from_bytes, matches_filter_with_case, sort_entries_by,
    start_copy_interactive, start_move_interactive, ConflictResolution, EntryKind, FileEntry,
    FileOpKind, FileOpProgress, FileOpState, FileOperation, FileSystem, LocalFs, SortKey,
    SortOrder, SortSpec,
};
use sought_theme::{detect_theme, AppPalette};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);

fn next_tab_id() -> u64 {
    NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed)
}

fn spawn_blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    Task::future(async move {
        let (tx, rx) = iced::futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.await.expect("background task thread panicked")
    })
}

fn spawn_blocking_stream<T: Send + 'static>(
    f: impl FnOnce(iced::futures::channel::mpsc::UnboundedSender<T>) + Send + 'static,
) -> Task<T> {
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        f(tx);
    });
    Task::stream(rx)
}

pub const CONSOLE_INPUT_ID: &str = "sought-console-input";
const TOUCHPAD_SCROLL_MULTIPLIER: f32 = 3.0;
pub const DIALOG_INPUT_ID: &str = "sought-dialog-input";
pub const FILTER_INPUT_ID: &str = "sought-filter-input";
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);
const RIGHT_HOLD_DURATION: Duration = Duration::from_secs(1);
const RIGHT_HOLD_TICK: Duration = Duration::from_millis(33);
const DRAG_THRESHOLD_PX: f32 = 6.0;
const TAB_HOVER_DWELL: Duration = Duration::from_millis(350);
const TAB_HOVER_TICK: Duration = Duration::from_millis(50);
const SCROLL_LOOKAHEAD_ROWS: f32 = 3.0;
const CHROME_HEIGHT_ESTIMATE: f32 = 150.0;

fn base_window_settings() -> window::Settings {
    #[allow(unused_mut)]
    let mut settings = window::Settings {
        icon: window::icon::from_file_data(APP_ICON_PNG, None).ok(),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    {
        settings.platform_specific.application_id = "sought".to_string();
    }
    settings
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropTarget {
    Row {
        side: Side,
        idx: usize,
        dest_dir: PathBuf,
    },
    Panel {
        side: Side,
        dest_dir: PathBuf,
    },
}

impl DropTarget {
    pub fn dest_dir(&self) -> &PathBuf {
        match self {
            Self::Row { dest_dir, .. } | Self::Panel { dest_dir, .. } => dest_dir,
        }
    }

    pub fn side(&self) -> Side {
        match self {
            Self::Row { side, .. } | Self::Panel { side, .. } => *side,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DragCandidate {
    pub side: Side,
    pub idx: usize,
    pub origin: Point,
}

#[derive(Clone)]
pub struct ActiveDrag {
    pub source_side: Side,
    pub source_fs: Arc<dyn FileSystem>,
    pub sources: Vec<PathBuf>,
    pub label: String,
    pub hover_target: Option<DropTarget>,
    pub hovered_tab: Option<(Side, usize, Instant)>,
}

#[derive(Debug, Clone)]
pub struct ExternalHoverState {
    pub paths: Vec<PathBuf>,
    pub label: String,
    pub target_side: Side,
    pub pos: Option<Point>,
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

#[derive(Debug, Clone)]
pub enum LoadMode {
    Navigate,
    GoUp {
        select_name: Option<String>,
    },
    Reload {
        select_name: Option<String>,
        scroll_into_view: bool,
        preserve_error: bool,
    },
}

pub struct PanelState {
    pub id: u64,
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
    pub loading: bool,
    pub(crate) generation: u64,
    mime_cancel: Arc<AtomicBool>,
    pub scroll_id: Id,
    pub(crate) scroll_y: f32,
    pub(crate) viewport_height: f32,
}

impl PanelState {
    fn new_empty(fs: Arc<dyn FileSystem>, initial_path: PathBuf, scroll_id: &'static str) -> Self {
        Self {
            id: next_tab_id(),
            fs,
            cwd: initial_path,
            all_entries: Vec::new(),
            entries: Vec::new(),
            filter: String::new(),
            filter_active: false,
            cursor: 0,
            marked: HashSet::new(),
            sort: SortSpec::default(),
            error: None,
            loading: false,
            generation: 0,
            mime_cancel: Arc::new(AtomicBool::new(false)),
            scroll_id: Id::new(scroll_id),
            scroll_y: 0.0,
            viewport_height: 0.0,
        }
    }

    fn duplicate_from(other: &Self, scroll_id: &'static str) -> Self {
        Self {
            id: next_tab_id(),
            fs: Arc::clone(&other.fs),
            cwd: other.cwd.clone(),
            all_entries: other.all_entries.clone(),
            entries: other.all_entries.clone(),
            filter: String::new(),
            filter_active: false,
            cursor: 0,
            marked: HashSet::new(),
            sort: other.sort,
            error: None,
            loading: false,
            generation: 0,
            mime_cancel: Arc::new(AtomicBool::new(false)),
            scroll_id: Id::new(scroll_id),
            scroll_y: 0.0,
            viewport_height: other.viewport_height,
        }
    }

    fn cancel_background_mime(&self) {
        self.mime_cancel.store(true, Ordering::Relaxed);
    }

    fn begin_load(&mut self) -> u64 {
        self.cancel_background_mime();
        self.mime_cancel = Arc::new(AtomicBool::new(false));
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    fn apply_loaded(
        &mut self,
        target: PathBuf,
        entries: Vec<FileEntry>,
        mode: LoadMode,
        case_mode: QuickFilterCase,
    ) {
        self.loading = false;
        match mode {
            LoadMode::Navigate => {
                self.error = None;
                self.cwd = target;
                self.all_entries = entries.clone();
                self.entries = entries;
                self.filter.clear();
                self.filter_active = false;
                self.cursor = 0;
                self.marked.clear();
            }
            LoadMode::GoUp { select_name } => {
                self.error = None;
                self.cwd = target;
                self.all_entries = entries.clone();
                self.entries = entries;
                self.filter.clear();
                self.filter_active = false;
                self.marked.clear();
                self.cursor = select_name
                    .and_then(|name| {
                        self.entries
                            .iter()
                            .position(|e| e.display_file_name() == name)
                    })
                    .unwrap_or(0);
            }
            LoadMode::Reload {
                select_name,
                preserve_error,
                ..
            } => {
                if !preserve_error {
                    self.error = None;
                }
                let prev_name = select_name
                    .or_else(|| self.entries.get(self.cursor).map(|e| e.display_file_name()));
                let existing: HashSet<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
                self.marked.retain(|p| existing.contains(p));
                self.all_entries = entries;
                self.apply_filter(case_mode);
                if let Some(name) = prev_name {
                    self.select_by_name(&name);
                }
            }
        }
    }

    fn apply_mime_updates(&mut self, mimes: &HashMap<PathBuf, String>) {
        if mimes.is_empty() {
            return;
        }
        for entry in &mut self.all_entries {
            if let Some(mime) = mimes.get(&entry.path) {
                entry.mime_type = Some(mime.clone());
            }
        }
        for entry in &mut self.entries {
            if let Some(mime) = mimes.get(&entry.path) {
                entry.mime_type = Some(mime.clone());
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

/// Collection of open tabs belonging to a single browsing panel (left or right).
/// Always maintains at least one tab and a valid `active` index.
pub struct TabGroup {
    pub tabs: Vec<PanelState>,
    pub active: usize,
}

impl TabGroup {
    pub fn from_session(
        fs: Arc<dyn FileSystem>,
        session: Option<&PanelSession>,
        default_path: PathBuf,
        scroll_id: &'static str,
    ) -> Self {
        let (paths, active) = match session {
            Some(s) if !s.tabs.is_empty() => (s.tabs.clone(), s.active),
            _ => (vec![default_path], 0),
        };
        let tabs: Vec<PanelState> = paths
            .into_iter()
            .map(|p| PanelState::new_empty(Arc::clone(&fs), p, scroll_id))
            .collect();
        let active = active.min(tabs.len().saturating_sub(1));
        Self { tabs, active }
    }

    pub fn active_tab(&self) -> &PanelState {
        &self.tabs[self.active]
    }

    pub fn active_tab_mut(&mut self) -> &mut PanelState {
        &mut self.tabs[self.active]
    }

    fn find_tab(&self, tab_id: u64) -> Option<&PanelState> {
        self.tabs.iter().find(|t| t.id == tab_id)
    }

    fn find_tab_mut(&mut self, tab_id: u64) -> Option<&mut PanelState> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    /// Open a new tab at `path` sharing the active tab's filesystem,
    /// inserted right after the active tab and immediately focused.
    /// Returns the new tab's ID so the caller can trigger an async directory load.
    pub fn open_path(&mut self, path: PathBuf, scroll_id: &'static str) -> u64 {
        let fs = Arc::clone(&self.active_tab().fs);
        let tab = PanelState::new_empty(fs, path, scroll_id);
        let tab_id = tab.id;
        let insert_idx = self.active + 1;
        self.tabs.insert(insert_idx, tab);
        self.active = insert_idx;
        tab_id
    }

    /// Open a new tab duplicating the active tab's filesystem, current directory, and entries,
    /// inserted right after the active tab and immediately focused.
    /// Returns the new tab's ID so the caller can optionally refresh it asynchronously.
    pub fn open_duplicate(&mut self, scroll_id: &'static str) -> u64 {
        let tab = PanelState::duplicate_from(self.active_tab(), scroll_id);
        let tab_id = tab.id;
        let insert_idx = self.active + 1;
        self.tabs.insert(insert_idx, tab);
        self.active = insert_idx;
        tab_id
    }

    /// Select the tab at `idx`. Returns `true` if the active tab changed.
    pub fn select(&mut self, idx: usize) -> bool {
        if idx < self.tabs.len() && idx != self.active {
            self.active = idx;
            true
        } else {
            false
        }
    }

    /// Close the tab at `idx`. No-op if only one tab remains. Returns `true` if closed.
    pub fn close(&mut self, idx: usize) -> bool {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return false;
        }
        let removed = self.tabs.remove(idx);
        removed.cancel_background_mime();
        if idx < self.active {
            self.active -= 1;
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        true
    }

    /// Cycle to the next tab (wrapping around). Returns `true` if the active tab changed.
    pub fn cycle_next(&mut self) -> bool {
        if self.tabs.len() <= 1 {
            return false;
        }
        self.active = (self.active + 1) % self.tabs.len();
        true
    }

    /// Cycle to the previous tab (wrapping around). Returns `true` if the active tab changed.
    pub fn cycle_prev(&mut self) -> bool {
        if self.tabs.len() <= 1 {
            return false;
        }
        self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        true
    }

    pub fn apply_filter_all(&mut self, case_mode: QuickFilterCase) {
        for tab in &mut self.tabs {
            tab.apply_filter(case_mode);
        }
    }

    pub fn to_session(&self) -> PanelSession {
        PanelSession {
            active: self.active,
            tabs: self.tabs.iter().map(|t| t.cwd.clone()).collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    RowClicked(Side, usize),
    RowLeftPressed(Side, usize),
    LeftPointerReleased,
    RowMiddleClicked(Side, usize),
    RowRightClicked(Side, usize),
    RowHovered(Side, usize),
    RowHoverLeft(Side, usize),
    PanelBodyHovered(Side),
    PanelBodyHoverLeft(Side),
    TabDragHover(Side, usize),
    TabDragLeave(Side, usize),
    DragTabHoverTick,
    DragCursorLeftWindow,
    ExternalDragFinished(ExternalDragOutcome),
    ExternalInbound(ExternalInboundEvent),
    ModifiersChanged(Modifiers),
    RightDragEnded,
    RightHoldTick,
    CursorMoved(Point),
    TouchpadScrolled(window::Id, f32),
    CloseContextMenu,
    ContextToggleNewSubmenu,
    ContextShowNewSubmenu,
    ContextOpenInNewTab,
    ContextOpenWith,
    ContextDelete,
    ContextProperties,
    ContextNewFolder,
    ContextNewFile,
    CloseProperties,
    SortColumnClicked(Side, SortKey),
    BreadcrumbClicked(Side, PathBuf),
    TabSelected(Side, usize),
    TabNew(Side),
    TabClose(Side, usize),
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
    ResolveConflict(ConflictResolution),
    CancelActiveOp,
    ReloadActive,
    KeyPressed(Key, Physical, Location, Modifiers),
    // Background task completion messages (never block the UI thread).
    DirectoryLoaded {
        side: Side,
        tab_id: u64,
        generation: u64,
        target: PathBuf,
        mode: LoadMode,
        result: Result<Vec<FileEntry>, String>,
    },
    MimeAndIconsReady {
        side: Side,
        tab_id: u64,
        generation: u64,
        mimes: Vec<(PathBuf, String)>,
        icons: ResolvedIcons,
    },
    PropertiesMimeReady {
        path: PathBuf,
        mime: Option<String>,
    },
    CreateDirFinished {
        side: Side,
        tab_id: u64,
        name: String,
        result: Result<(), String>,
    },
    CreateFileFinished {
        side: Side,
        tab_id: u64,
        target: PathBuf,
        name: String,
        result: Result<(), String>,
    },
    DeleteFinished {
        error: Option<String>,
    },
    ConfigSaved(Result<(), String>),
    SessionSaved(Result<(), String>),
    LaunchFinished(Result<(), String>),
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
    config_store: Arc<dyn ConfigStore>,
    session_store: Arc<dyn SessionStore>,
    launcher: Arc<dyn Launcher>,
    dnd: Arc<dyn DndPlatform>,
    config: Config,
    config_warnings: Vec<String>,
    config_error: Option<String>,
    dialog: Option<(window::Id, Dialog)>,
    active_op: Option<(window::Id, FileOperation, FileOpProgress)>,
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
        self.active_op.as_ref().map(|(id, _, _)| *id)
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
                if prog.conflict.is_some() {
                    return "File conflict".to_string();
                }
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
        let touchpad_scroll = event::listen_with(|evt, status, id| match evt {
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { y, .. },
            }) if matches!(status, event::Status::Captured) => {
                Some(Message::TouchpadScrolled(id, y))
            }
            _ => None,
        });

        let mod_changes = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::ModifiersChanged(mods) => Some(Message::ModifiersChanged(mods)),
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

    fn load_all_initial_tabs(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        for side in [Side::Left, Side::Right] {
            let tab_targets: Vec<(u64, PathBuf)> = self
                .panel_tabs(side)
                .tabs
                .iter()
                .map(|t| (t.id, t.cwd.clone()))
                .collect();
            for (tab_id, target) in tab_targets {
                tasks.push(self.start_load_tab(side, tab_id, target, LoadMode::Navigate));
            }
        }
        Task::batch(tasks)
    }

    fn reload_all_tabs(&mut self, preserve_error: bool) -> Task<Message> {
        let mut tasks = Vec::new();
        for side in [Side::Left, Side::Right] {
            let tab_targets: Vec<(u64, PathBuf)> = self
                .panel_tabs(side)
                .tabs
                .iter()
                .map(|t| (t.id, t.cwd.clone()))
                .collect();
            for (tab_id, target) in tab_targets {
                tasks.push(self.start_load_tab(
                    side,
                    tab_id,
                    target,
                    LoadMode::Reload {
                        select_name: None,
                        scroll_into_view: false,
                        preserve_error,
                    },
                ));
            }
        }
        Task::batch(tasks)
    }

    fn start_load_tab(
        &mut self,
        side: Side,
        tab_id: u64,
        target: PathBuf,
        mode: LoadMode,
    ) -> Task<Message> {
        let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
            return Task::none();
        };
        let generation = tab.begin_load();
        let fs = Arc::clone(&tab.fs);
        let sort = tab.sort;

        spawn_blocking(move || {
            let result = fs.read_directory(&target).map(|mut entries| {
                sort_entries_by(&mut entries, sort);
                entries
            });
            Message::DirectoryLoaded {
                side,
                tab_id,
                generation,
                target,
                mode,
                result,
            }
        })
    }

    fn start_load_active(&mut self, side: Side, target: PathBuf, mode: LoadMode) -> Task<Message> {
        let tab_id = self.panel_tabs(side).active_tab().id;
        self.start_load_tab(side, tab_id, target, mode)
    }

    fn start_mime_and_icons_task(&self, side: Side, tab_id: u64) -> Task<Message> {
        let Some(tab) = self.panel_tabs(side).find_tab(tab_id) else {
            return Task::none();
        };
        let generation = tab.generation;
        let cancel = Arc::clone(&tab.mime_cancel);
        let is_local = tab.fs.is_local();
        let entries = tab.all_entries.clone();
        let mut resolver = self.icons.resolver();

        spawn_blocking_stream(move |tx| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }

            // Phase 1: fast filename/extension/executable MIME detection + OS icon resolution.
            let mut icons = resolver.resolve_platform_entries(&entries);
            let mut phase1_mimes: Vec<(PathBuf, String)> = Vec::new();
            let mut phase1_mime_names: Vec<String> = Vec::new();
            let mut sniff_candidates: Vec<(PathBuf, String, bool)> = Vec::new();

            for entry in &entries {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if entry.kind.is_dir_like() {
                    continue;
                }

                if let Some(existing) = &entry.mime_type {
                    phase1_mime_names.push(existing.clone());
                    continue;
                }

                let raw_name = entry.display_file_name();
                let is_exec = entry.attr_text.starts_with('-') && entry.attr_text.contains('x');
                let by_name = detect_mime_from_bytes(&raw_name, None, false, false);

                if let Some(mime) = by_name {
                    phase1_mime_names.push(mime.clone());
                    phase1_mimes.push((entry.path.clone(), mime));
                } else {
                    if is_exec {
                        let exec_mime = "application/x-executable".to_string();
                        phase1_mime_names.push(exec_mime.clone());
                        phase1_mimes.push((entry.path.clone(), exec_mime));
                    }
                    if is_local {
                        sniff_candidates.push((entry.path.clone(), raw_name, is_exec));
                    }
                }
            }

            let resolved_phase1 = resolver.resolve_mimes(&phase1_mime_names);
            icons.mime_icons.extend(resolved_phase1.mime_icons);
            icons.icon_names.extend(resolved_phase1.icon_names);

            if !cancel.load(Ordering::Relaxed)
                && (!phase1_mimes.is_empty()
                    || !icons.mime_icons.is_empty()
                    || !icons.path_icons.is_empty()
                    || !icons.icon_names.is_empty())
            {
                let _ = tx.unbounded_send(Message::MimeAndIconsReady {
                    side,
                    tab_id,
                    generation,
                    mimes: phase1_mimes,
                    icons,
                });
            }

            // Phase 2: async content sniffing (512-byte magic) for extensionless local regular files.
            if !is_local || sniff_candidates.is_empty() {
                return;
            }

            let mut phase2_mimes: Vec<(PathBuf, String)> = Vec::new();
            let mut phase2_mime_names: Vec<String> = Vec::new();

            for (path, raw_name, is_exec) in sniff_candidates {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(mime) = detect_mime(&path, &raw_name, false, is_exec) {
                    if !(is_exec && mime == "application/x-executable") {
                        phase2_mime_names.push(mime.clone());
                        phase2_mimes.push((path, mime));
                    }
                }
            }

            if cancel.load(Ordering::Relaxed) || phase2_mimes.is_empty() {
                return;
            }

            let phase2_icons = resolver.resolve_mimes(&phase2_mime_names);
            if !cancel.load(Ordering::Relaxed) {
                let _ = tx.unbounded_send(Message::MimeAndIconsReady {
                    side,
                    tab_id,
                    generation,
                    mimes: phase2_mimes,
                    icons: phase2_icons,
                });
            }
        })
    }

    fn persist_session(&self) -> Task<Message> {
        let store = Arc::clone(&self.session_store);
        let session = SessionState {
            left: self.left.to_session(),
            right: self.right.to_session(),
        };
        spawn_blocking(move || Message::SessionSaved(store.save(&session)))
    }

    fn persist_config(&self) -> Task<Message> {
        let store = Arc::clone(&self.config_store);
        let config = self.config.clone();
        spawn_blocking(move || Message::ConfigSaved(store.save(&config)))
    }

    fn restore_tab_scroll(&self, side: Side) -> Task<Message> {
        let tab = self.panel_tabs(side).active_tab();
        operation::scroll_to(
            tab.scroll_id.clone(),
            AbsoluteOffset {
                x: 0.0,
                y: tab.scroll_y,
            },
        )
    }

    fn open_path_in_new_tab(&mut self, side: Side, path: PathBuf) -> Task<Message> {
        self.active = side;
        self.console_focused = false;
        self.open_menu = None;
        self.context_menu = None;
        let scroll_id = Self::scroll_id_for(side);
        let tab_id = self.panel_tabs_mut(side).open_path(path.clone(), scroll_id);
        let scroll_task = self.panel_tabs_mut(side).active_tab_mut().scroll_to_top();
        let load_task = self.start_load_tab(side, tab_id, path, LoadMode::Navigate);
        let save_task = self.persist_session();
        Task::batch([scroll_task, load_task, save_task])
    }

    fn go_up_active(&mut self) -> Task<Message> {
        let side = self.active;
        let panel = self.active_panel();
        let Some(parent) = panel.cwd.parent().map(PathBuf::from) else {
            return Task::none();
        };
        let select_name = panel
            .cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        self.start_load_active(side, parent, LoadMode::GoUp { select_name })
    }

    fn enter_selected(&mut self) -> Task<Message> {
        let side = self.active;
        let panel = self.active_panel();

        let Some(entry) = panel.entries.get(panel.cursor).cloned() else {
            return Task::none();
        };

        if entry.kind == EntryKind::Parent {
            return self.go_up_active();
        } else if entry.kind.is_dir_like() {
            return self.start_load_active(side, entry.path, LoadMode::Navigate);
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
                ..base_window_settings()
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
            ..base_window_settings()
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
        let src_fs = Arc::clone(&self.active_panel().fs);
        let dst_fs = Arc::clone(&self.inactive_panel().fs);
        self.start_file_op_between(src_fs, dst_fs, kind, sources, dest_dir)
    }

    fn start_file_op_between(
        &mut self,
        src_fs: Arc<dyn FileSystem>,
        dst_fs: Arc<dyn FileSystem>,
        kind: FileOpKind,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
    ) -> Task<Message> {
        if sources.is_empty() || self.active_op.is_some() {
            return Task::none();
        }

        let op = match kind {
            FileOpKind::Copy => start_copy_interactive(src_fs, dst_fs, sources, dest_dir),
            FileOpKind::Move => start_move_interactive(src_fs, dst_fs, sources, dest_dir),
        };
        let initial_progress = op.progress();

        let (id, open_task) = window::open(window::Settings {
            size: Size::new(440.0, 160.0),
            resizable: false,
            position: window::Position::Centered,
            ..base_window_settings()
        });
        self.active_op = Some((id, op, initial_progress));
        open_task.discard()
    }

    fn handoff_outbound_drag(&mut self) -> Task<Message> {
        let Some(drag) = self.active_drag.take() else {
            return Task::none();
        };
        let dnd = Arc::clone(&self.dnd);
        let paths = drag.sources;
        let prefer_move = self.modifiers.shift();
        window::run(self.main_window, move |w| {
            let (Ok(display), Ok(handle)) = (w.display_handle(), w.window_handle()) else {
                return None;
            };
            Some(dnd.start_outbound_drag(
                display.as_raw(),
                handle.as_raw(),
                paths,
                prefer_move,
            ))
        })
        .then(|maybe_rx| {
            if let Some(rx) = maybe_rx {
                Task::future(async move {
                    Message::ExternalDragFinished(
                        rx.await.unwrap_or(ExternalDragOutcome::Cancelled),
                    )
                })
            } else {
                Task::none()
            }
        })
    }

    fn is_valid_drop_target(sources: &[PathBuf], dest_dir: &PathBuf) -> bool {
        if sources.is_empty() {
            return false;
        }
        // Reject dropping an item onto itself or into the directory it already lives in.
        for src in sources {
            if src == dest_dir {
                return false;
            }
            if dest_dir.starts_with(src) {
                return false;
            }
        }
        !sources.iter().all(|src| src.parent() == Some(dest_dir.as_path()))
    }

    fn handle_row_click(&mut self, side: Side, idx: usize) -> Task<Message> {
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

    fn confirm_dialog(&mut self) -> Task<Message> {
        let Some((win_id, dialog)) = self.dialog.take() else {
            return Task::none();
        };
        let close_task = window::close(win_id);

        match dialog {
            Dialog::CreateDir { input } => {
                let name = input.trim().to_string();
                if !name.is_empty() {
                    let side = self.active;
                    let tab_id = self.active_panel().id;
                    let fs = Arc::clone(&self.active_panel().fs);
                    let target = self.active_panel().cwd.join(&name);
                    let create_task = spawn_blocking(move || Message::CreateDirFinished {
                        side,
                        tab_id,
                        name,
                        result: fs.create_dir(&target),
                    });
                    return Task::batch([close_task, create_task]);
                }
                close_task
            }
            Dialog::CreateFile { input } => {
                let name = input.trim().to_string();
                if !name.is_empty() {
                    let side = self.active;
                    let tab_id = self.active_panel().id;
                    let fs = Arc::clone(&self.active_panel().fs);
                    let target = self.active_panel().cwd.join(&name);
                    let create_task = spawn_blocking(move || {
                        let result = fs.create_file(&target);
                        Message::CreateFileFinished {
                            side,
                            tab_id,
                            target,
                            name,
                            result,
                        }
                    });
                    return Task::batch([close_task, create_task]);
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
                let cmd = app.trim().to_string();
                if !cmd.is_empty() {
                    let launcher = Arc::clone(&self.launcher);
                    let launch_task = spawn_blocking(move || {
                        Message::LaunchFinished(launcher.open_with(&cmd, &path))
                    });
                    return Task::batch([close_task, launch_task]);
                }
                close_task
            }
            Dialog::Delete { targets } => {
                let fs = Arc::clone(&self.active_panel().fs);
                let delete_task = spawn_blocking(move || {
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
                    Message::DeleteFinished { error: last_err }
                });
                Task::batch([close_task, delete_task])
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
            Message::RowClicked(side, idx) => self.handle_row_click(side, idx),
            Message::RowLeftPressed(side, idx) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
                self.context_menu = None;

                let panel = self.active_panel_mut();
                if idx < panel.entries.len() {
                    panel.cursor = idx;
                }
                self.drag_candidate = Some(DragCandidate {
                    side,
                    idx,
                    origin: self.last_cursor_pos,
                });
                Task::none()
            }
            Message::LeftPointerReleased => {
                if let Some(candidate) = self.drag_candidate.take() {
                    return self.handle_row_click(candidate.side, candidate.idx);
                }
                if let Some(drag) = self.active_drag.take() {
                    if let Some(target) = drag.hover_target {
                        let dest_dir = target.dest_dir().clone();
                        if Self::is_valid_drop_target(&drag.sources, &dest_dir) {
                            let dst_fs = Arc::clone(&self.panel_tabs(target.side()).active_tab().fs);
                            let kind = if self.modifiers.shift() {
                                FileOpKind::Move
                            } else {
                                FileOpKind::Copy
                            };
                            return self.start_file_op_between(
                                drag.source_fs,
                                dst_fs,
                                kind,
                                drag.sources,
                                dest_dir,
                            );
                        }
                    }
                }
                Task::none()
            }
            Message::RowHoverLeft(side, idx) => {
                if let Some(drag) = &mut self.active_drag {
                    if matches!(&drag.hover_target, Some(DropTarget::Row { side: s, idx: i, .. }) if *s == side && *i == idx)
                    {
                        drag.hover_target = None;
                    }
                }
                Task::none()
            }
            Message::PanelBodyHovered(side) => {
                if let Some(source_side) = self.active_drag.as_ref().map(|d| d.source_side) {
                    if side != source_side {
                        let dest_dir = self.panel_tabs(side).active_tab().cwd.clone();
                        if let Some(drag) = &mut self.active_drag {
                            if !matches!(&drag.hover_target, Some(DropTarget::Row { side: s, .. }) if *s == side)
                            {
                                drag.hover_target = Some(DropTarget::Panel { side, dest_dir });
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::PanelBodyHoverLeft(side) => {
                if let Some(drag) = &mut self.active_drag {
                    if matches!(&drag.hover_target, Some(DropTarget::Panel { side: s, .. }) if *s == side)
                    {
                        drag.hover_target = None;
                    }
                }
                Task::none()
            }
            Message::TabDragHover(side, idx) => {
                let is_active_tab = self.panel_tabs(side).active == idx;
                if !is_active_tab {
                    if let Some(drag) = &mut self.active_drag {
                        let already_same =
                            matches!(drag.hovered_tab, Some((s, i, _)) if s == side && i == idx);
                        if !already_same {
                            drag.hovered_tab = Some((side, idx, Instant::now()));
                        }
                    }
                }
                Task::none()
            }
            Message::TabDragLeave(side, idx) => {
                if let Some(drag) = &mut self.active_drag {
                    if matches!(drag.hovered_tab, Some((s, i, _)) if s == side && i == idx) {
                        drag.hovered_tab = None;
                    }
                }
                Task::none()
            }
            Message::DragTabHoverTick => {
                let switch_to = self.active_drag.as_ref().and_then(|d| {
                    let (side, idx, started) = d.hovered_tab?;
                    if started.elapsed() >= TAB_HOVER_DWELL {
                        Some((side, idx))
                    } else {
                        None
                    }
                });
                if let Some((side, idx)) = switch_to {
                    if let Some(drag) = &mut self.active_drag {
                        drag.hovered_tab = None;
                        drag.hover_target = None;
                    }
                    let changed = self.panel_tabs_mut(side).select(idx);
                    if changed {
                        let tab = self.panel_tabs(side).active_tab();
                        let tab_id = tab.id;
                        let target = tab.cwd.clone();
                        return self.start_load_tab(
                            side,
                            tab_id,
                            target,
                            LoadMode::Reload {
                                select_name: None,
                                scroll_into_view: false,
                                preserve_error: false,
                            },
                        );
                    }
                }
                Task::none()
            }
            Message::DragCursorLeftWindow => self.handoff_outbound_drag(),
            Message::ExternalDragFinished(outcome) => {
                if matches!(outcome, ExternalDragOutcome::Moved) {
                    return self.reload_all_tabs(false);
                }
                Task::none()
            }
            Message::ExternalInbound(evt) => match evt {
                ExternalInboundEvent::Hovered { paths, pos } => {
                    let target_side = match pos {
                        Some(p) if p.x >= self.window_width * 0.5 => Side::Right,
                        Some(_) => Side::Left,
                        None => self.active,
                    };
                    if let Some(hover) = &mut self.external_hover {
                        for p in paths {
                            if !hover.paths.contains(&p) {
                                hover.paths.push(p);
                            }
                        }
                        hover.label = format_external_hover_label(&hover.paths);
                        if pos.is_some() {
                            hover.pos = pos;
                            hover.target_side = target_side;
                        }
                    } else {
                        let label = format_external_hover_label(&paths);
                        self.external_hover = Some(ExternalHoverState {
                            paths,
                            label,
                            target_side,
                            pos,
                        });
                    }
                    Task::none()
                }
                ExternalInboundEvent::Motion { pos } => {
                    if let Some(hover) = &mut self.external_hover {
                        hover.pos = Some(pos);
                        hover.target_side = if pos.x >= self.window_width * 0.5 {
                            Side::Right
                        } else {
                            Side::Left
                        };
                    }
                    Task::none()
                }
                ExternalInboundEvent::PathsResolved { paths } => {
                    if let Some(hover) = &mut self.external_hover {
                        hover.label = format_external_hover_label(&paths);
                        hover.paths = paths;
                    }
                    Task::none()
                }
                ExternalInboundEvent::Left => {
                    self.external_hover = None;
                    Task::none()
                }
                ExternalInboundEvent::Dropped { paths, pos } => {
                    self.external_hover = None;
                    let target_side = match pos {
                        Some(p) if p.x >= self.window_width * 0.5 => Side::Right,
                        Some(_) => Side::Left,
                        None => self.active,
                    };
                    let was_empty = self.pending_external_drops.is_empty();
                    self.pending_external_drops.extend(paths);
                    self.pending_external_drop_side = Some(target_side);
                    if was_empty && !self.pending_external_drops.is_empty() {
                        let dropped = std::mem::take(&mut self.pending_external_drops);
                        let side = self.pending_external_drop_side.take().unwrap_or(self.active);
                        let dest_dir = self.panel_tabs(side).active_tab().cwd.clone();
                        let dst_fs = Arc::clone(&self.panel_tabs(side).active_tab().fs);
                        let kind = if self.modifiers.shift() {
                            FileOpKind::Move
                        } else {
                            FileOpKind::Copy
                        };
                        return self.start_file_op_between(
                            Arc::new(LocalFs),
                            dst_fs,
                            kind,
                            dropped,
                            dest_dir,
                        );
                    }
                    Task::none()
                }
            },
            Message::ModifiersChanged(mods) => {
                self.modifiers = mods;
                Task::none()
            }
            Message::RowMiddleClicked(side, idx) => {
                let entry = self
                    .panel_tabs(side)
                    .active_tab()
                    .entries
                    .get(idx)
                    .cloned();
                if let Some(entry) = entry {
                    if entry.kind.is_dir_like() {
                        return self.open_path_in_new_tab(side, entry.path);
                    }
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
                if let Some(source_side) = self.active_drag.as_ref().map(|d| d.source_side) {
                    let target = {
                        let panel = self.panel_tabs(side).active_tab();
                        panel.entries.get(idx).and_then(|entry| {
                            if entry.kind.is_dir_like() {
                                Some(DropTarget::Row {
                                    side,
                                    idx,
                                    dest_dir: entry.path.clone(),
                                })
                            } else if side != source_side {
                                Some(DropTarget::Panel {
                                    side,
                                    dest_dir: panel.cwd.clone(),
                                })
                            } else {
                                None
                            }
                        })
                    };
                    if let Some(drag) = &mut self.active_drag {
                        drag.hover_target = target;
                    }
                    return Task::none();
                }

                if let Some(mut drag) = self.right_drag {
                    if drag.side != side {
                        return Task::none();
                    }
                    let panel = self.panel_tabs_mut(side).active_tab_mut();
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
                if self.active_drag.is_some() {
                    // On Wayland, holding the mouse button creates an implicit grab so the
                    // compositor keeps sending motion events outside the window bounds instead
                    // of `CursorLeft`. Detect crossing the window boundary here so outbound
                    // OS drag handoff triggers reliably across all compositors.
                    let outside = position.x <= 0.0
                        || position.y <= 0.0
                        || (self.window_width > 0.0 && position.x >= self.window_width - 1.0)
                        || (self.window_height > 0.0 && position.y >= self.window_height - 1.0);
                    if outside {
                        return self.handoff_outbound_drag();
                    }
                    return Task::none();
                }
                if let Some(candidate) = self.drag_candidate {
                    let dx = position.x - candidate.origin.x;
                    let dy = position.y - candidate.origin.y;
                    if (dx * dx + dy * dy).sqrt() >= DRAG_THRESHOLD_PX {
                        self.drag_candidate = None;
                        let panel = self.panel_tabs(candidate.side).active_tab();
                        if let Some(entry) = panel.entries.get(candidate.idx) {
                            if entry.kind != EntryKind::Parent {
                                let (sources, label) = if panel.marked.contains(&entry.path) {
                                    let list: Vec<PathBuf> = panel
                                        .entries
                                        .iter()
                                        .filter(|e| {
                                            e.kind != EntryKind::Parent
                                                && panel.marked.contains(&e.path)
                                        })
                                        .map(|e| e.path.clone())
                                        .collect();
                                    let lbl = if list.len() == 1 {
                                        entry.display_file_name()
                                    } else {
                                        format!("{} items", list.len())
                                    };
                                    (list, lbl)
                                } else {
                                    (vec![entry.path.clone()], entry.display_file_name())
                                };
                                if !sources.is_empty() {
                                    self.active_drag = Some(ActiveDrag {
                                        source_side: candidate.side,
                                        source_fs: Arc::clone(&panel.fs),
                                        sources,
                                        label,
                                        hover_target: None,
                                        hovered_tab: None,
                                    });
                                }
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::TouchpadScrolled(id, delta_y) => {
                if id != self.main_window || delta_y.abs() < f32::EPSILON {
                    return Task::none();
                }
                let side = if self.last_cursor_pos.x < self.window_width * 0.5 {
                    Side::Left
                } else {
                    Side::Right
                };
                let fallback_h = self.fallback_viewport_height();
                let panel = self.panel_tabs_mut(side).active_tab_mut();
                let view_h = if panel.viewport_height > 0.0 {
                    panel.viewport_height
                } else {
                    fallback_h
                };
                let max_scroll = (panel.entries.len() as f32 * ROW_HEIGHT - view_h).max(0.0);
                let extra = -(TOUCHPAD_SCROLL_MULTIPLIER - 1.0) * delta_y;
                let new_y = (panel.scroll_y + extra).clamp(0.0, max_scroll);
                if (new_y - panel.scroll_y).abs() < 0.5 {
                    return Task::none();
                }
                panel.scroll_y = new_y;
                operation::scroll_to(
                    panel.scroll_id.clone(),
                    AbsoluteOffset { x: 0.0, y: new_y },
                )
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
                    let panel = self.panel_tabs_mut(drag.side).active_tab_mut();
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
            Message::ContextOpenInNewTab => {
                let Some(menu) = self.context_menu.take() else {
                    return Task::none();
                };
                if let Some(entry) = menu.target_entry {
                    if entry.kind.is_dir_like() {
                        return self.open_path_in_new_tab(menu.side, entry.path);
                    }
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
                let is_local = self.panel_tabs(menu.side).active_tab().fs.is_local();
                let sniff_task = if is_local
                    && !entry.kind.is_dir_like()
                    && entry.mime_type.is_none()
                {
                    let path = entry.path.clone();
                    let raw_name = entry.display_file_name();
                    let is_exec = entry.attr_text.starts_with('-') && entry.attr_text.contains('x');
                    spawn_blocking(move || {
                        let mime = detect_mime(&path, &raw_name, false, is_exec);
                        Message::PropertiesMimeReady { path, mime }
                    })
                } else {
                    Task::none()
                };

                if let Some((old_id, _)) = self.properties_window.take() {
                    let (id, open_task) = window::open(window::Settings {
                        size: Size::new(460.0, 260.0),
                        resizable: false,
                        position: window::Position::Centered,
                        ..base_window_settings()
                    });
                    self.properties_window = Some((id, entry));
                    return Task::batch([window::close(old_id), open_task.discard(), sniff_task]);
                }
                let (id, open_task) = window::open(window::Settings {
                    size: Size::new(460.0, 260.0),
                    resizable: false,
                    position: window::Position::Centered,
                    ..base_window_settings()
                });
                self.properties_window = Some((id, entry));
                Task::batch([open_task.discard(), sniff_task])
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
                self.start_load_active(side, target, LoadMode::Navigate)
            }
            Message::TabSelected(side, idx) => {
                self.active = side;
                self.console_focused = false;
                self.open_menu = None;
                if self.panel_tabs_mut(side).select(idx) {
                    let tab_id = self.panel_tabs(side).active_tab().id;
                    let mime_task = self.start_mime_and_icons_task(side, tab_id);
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
                    let tab_id = self.panel_tabs(side).active_tab().id;
                    let mime_task = self.start_mime_and_icons_task(side, tab_id);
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
            Message::OpenOptions => {
                self.open_menu = None;
                if let Some(id) = self.options_window {
                    window::gain_focus(id)
                } else {
                    let (id, task) = window::open(window::Settings {
                        size: Size::new(680.0, 460.0),
                        position: window::Position::Centered,
                        ..base_window_settings()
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
                    return self.persist_config();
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
                        ..base_window_settings()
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
                let Some((win_id, op, prev)) = self.active_op.as_ref() else {
                    return Task::none();
                };
                let old_id = *win_id;
                let had_conflict = prev.conflict.is_some();
                let prog = op.progress();
                if prog.is_finished() {
                    self.active_op = None;
                    let has_err = matches!(prog.state, FileOpState::Failed(_));
                    match prog.state {
                        FileOpState::Completed => {
                            self.active_panel_mut().select_none();
                        }
                        FileOpState::Failed(err) => {
                            self.active_panel_mut().error = Some(err);
                        }
                        FileOpState::Cancelled | FileOpState::Running => {}
                    }
                    let reload_task = self.reload_all_tabs(has_err);
                    return Task::batch([window::close(old_id), reload_task]);
                }

                let mut tasks = Vec::new();
                if prog.conflict.is_some() && !had_conflict {
                    if let Some(conflict) = &prog.conflict {
                        let entries = [conflict.src.clone(), conflict.dst.clone()];
                        self.icons.warm_cache(&entries);
                    }
                    let op_clone = op.clone();
                    let (new_id, open_task) = window::open(window::Settings {
                        size: Size::new(560.0, 290.0),
                        resizable: false,
                        position: window::Position::Centered,
                        ..base_window_settings()
                    });
                    self.active_op = Some((new_id, op_clone, prog));
                    tasks.push(window::close(old_id));
                    tasks.push(open_task.discard());
                } else if prog.conflict.is_none() && had_conflict {
                    let op_clone = op.clone();
                    let (new_id, open_task) = window::open(window::Settings {
                        size: Size::new(440.0, 160.0),
                        resizable: false,
                        position: window::Position::Centered,
                        ..base_window_settings()
                    });
                    self.active_op = Some((new_id, op_clone, prog));
                    tasks.push(window::close(old_id));
                    tasks.push(open_task.discard());
                } else if let Some((_, _, cached)) = &mut self.active_op {
                    *cached = prog;
                }
                Task::batch(tasks)
            }
            Message::ResolveConflict(resolution) => {
                let Some((old_id, op, mut cached)) = self.active_op.take() else {
                    return Task::none();
                };
                op.resolve_conflict(resolution);
                cached.conflict = None;
                let (new_id, open_task) = window::open(window::Settings {
                    size: Size::new(440.0, 160.0),
                    resizable: false,
                    position: window::Position::Centered,
                    ..base_window_settings()
                });
                self.active_op = Some((new_id, op, cached));
                Task::batch([window::close(old_id), open_task.discard()])
            }
            Message::CancelActiveOp => {
                if let Some((_, op, _)) = &self.active_op {
                    op.cancel();
                }
                Task::none()
            }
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
            } => {
                let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
                let fallback_h = self.fallback_viewport_height();
                let is_active_tab = self.panel_tabs(side).active_tab().id == tab_id;

                let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) else {
                    return Task::none();
                };
                if tab.generation != generation {
                    return Task::none();
                }

                match result {
                    Ok(entries) => {
                        let cwd_changed = matches!(mode, LoadMode::Navigate | LoadMode::GoUp { .. });
                        let scroll_kind = match &mode {
                            LoadMode::Navigate => 1u8,
                            LoadMode::GoUp { .. } => 2u8,
                            LoadMode::Reload {
                                scroll_into_view: true,
                                ..
                            } => 2u8,
                            LoadMode::Reload {
                                scroll_into_view: false,
                                ..
                            } => 0u8,
                        };
                        tab.apply_loaded(target, entries, mode, case_mode);
                        let scroll_task = if is_active_tab {
                            match scroll_kind {
                                1 => tab.scroll_to_top(),
                                2 => tab.scroll_cursor_into_view(fallback_h),
                                _ => Task::none(),
                            }
                        } else {
                            Task::none()
                        };

                        let mut tasks = vec![scroll_task, self.start_mime_and_icons_task(side, tab_id)];
                        if cwd_changed {
                            tasks.push(self.persist_session());
                        }
                        Task::batch(tasks)
                    }
                    Err(err) => {
                        tab.loading = false;
                        tab.error = Some(err);
                        Task::none()
                    }
                }
            }
            Message::MimeAndIconsReady {
                side,
                tab_id,
                generation,
                mimes,
                icons,
            } => {
                self.icons.apply_resolved(icons);
                if !mimes.is_empty() {
                    let mime_map: HashMap<PathBuf, String> = mimes.into_iter().collect();
                    if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) {
                        if tab.generation == generation {
                            tab.apply_mime_updates(&mime_map);
                        }
                    }
                    if let Some((_, prop_entry)) = &mut self.properties_window {
                        if let Some(mime) = mime_map.get(&prop_entry.path) {
                            prop_entry.mime_type = Some(mime.clone());
                        }
                    }
                }
                Task::none()
            }
            Message::PropertiesMimeReady { path, mime } => {
                if let Some((_, prop_entry)) = &mut self.properties_window {
                    if prop_entry.path == path && prop_entry.mime_type.is_none() {
                        prop_entry.mime_type = mime;
                    }
                }
                Task::none()
            }
            Message::CreateDirFinished {
                side,
                tab_id,
                name,
                result,
            } => match result {
                Ok(()) => {
                    let Some(target) = self
                        .panel_tabs(side)
                        .find_tab(tab_id)
                        .map(|t| t.cwd.clone())
                    else {
                        return Task::none();
                    };
                    self.start_load_tab(
                        side,
                        tab_id,
                        target,
                        LoadMode::Reload {
                            select_name: Some(name),
                            scroll_into_view: true,
                            preserve_error: false,
                        },
                    )
                }
                Err(err) => {
                    if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) {
                        tab.error = Some(err);
                    }
                    Task::none()
                }
            },
            Message::CreateFileFinished {
                side,
                tab_id,
                target,
                name,
                result,
            } => match result {
                Ok(()) => {
                    let launcher = Arc::clone(&self.launcher);
                    let edit_task = spawn_blocking(move || {
                        Message::LaunchFinished(launcher.edit_file(&target))
                    });
                    let reload_task = if let Some(cwd) = self
                        .panel_tabs(side)
                        .find_tab(tab_id)
                        .map(|t| t.cwd.clone())
                    {
                        self.start_load_tab(
                            side,
                            tab_id,
                            cwd,
                            LoadMode::Reload {
                                select_name: Some(name),
                                scroll_into_view: true,
                                preserve_error: true,
                            },
                        )
                    } else {
                        Task::none()
                    };
                    Task::batch([edit_task, reload_task])
                }
                Err(err) => {
                    if let Some(tab) = self.panel_tabs_mut(side).find_tab_mut(tab_id) {
                        tab.error = Some(err);
                    }
                    Task::none()
                }
            },
            Message::DeleteFinished { error } => {
                self.active_panel_mut().select_none();
                let has_err = error.is_some();
                if let Some(err) = error {
                    self.active_panel_mut().error = Some(err);
                }
                self.reload_all_tabs(has_err)
            }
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

    fn handle_key(
        &mut self,
        key: Key,
        physical_key: Physical,
        location: Location,
        modifiers: Modifiers,
    ) -> Task<Message> {
        self.modifiers = modifiers;
        if matches!(key, Key::Named(Named::Escape)) && modifiers.is_empty() {
            if self.active_drag.take().is_some() || self.drag_candidate.take().is_some() {
                return Task::none();
            }
            if self.dialog.is_some() {
                return self.close_dialog();
            }
            if let Some((_, op, prog)) = &self.active_op {
                if prog.conflict.is_some() {
                    op.cancel();
                    return Task::none();
                }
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

        if matches!(key, Key::Named(Named::Enter)) && modifiers.is_empty() {
            if self.dialog.is_some() {
                return self.confirm_dialog();
            }
            if let Some(id) = self.about_window.take() {
                return window::close(id);
            }
            if let Some((id, _)) = self.properties_window.take() {
                return window::close(id);
            }
        }

        // Ignore main-window shortcuts while a modal dialog or progress window is active.
        if self.dialog.is_some() || self.active_op.is_some() {
            return Task::none();
        }

        if modifiers == Modifiers::CTRL
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("r"))
        {
            let side = self.active;
            let target = self.active_panel().cwd.clone();
            return self.start_load_active(
                side,
                target,
                LoadMode::Reload {
                    select_name: None,
                    scroll_into_view: false,
                    preserve_error: false,
                },
            );
        }

        if self.console_focused {
            return Task::none();
        }

        // Tab shortcuts: Ctrl+Tab / Ctrl+Shift+Tab cycle tabs, Ctrl+T opens new tab, Ctrl+W closes tab.
        if matches!(key, Key::Named(Named::Tab))
            && (modifiers == Modifiers::CTRL || modifiers == (Modifiers::CTRL | Modifiers::SHIFT))
        {
            let side = self.active;
            let changed = if modifiers.shift() {
                self.panel_tabs_mut(side).cycle_prev()
            } else {
                self.panel_tabs_mut(side).cycle_next()
            };
            if changed {
                let tab_id = self.panel_tabs(side).active_tab().id;
                let mime_task = self.start_mime_and_icons_task(side, tab_id);
                let save_task = self.persist_session();
                let scroll_task = self.restore_tab_scroll(side);
                return Task::batch([scroll_task, mime_task, save_task]);
            }
            return Task::none();
        }
        if modifiers == Modifiers::CTRL
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("t"))
        {
            let side = self.active;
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
            return Task::batch([scroll_task, load_task, save_task]);
        }
        if modifiers == Modifiers::CTRL
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("w"))
        {
            let side = self.active;
            let idx = self.panel_tabs(side).active;
            if self.panel_tabs_mut(side).close(idx) {
                let tab_id = self.panel_tabs(side).active_tab().id;
                let mime_task = self.start_mime_and_icons_task(side, tab_id);
                let save_task = self.persist_session();
                let scroll_task = self.restore_tab_scroll(side);
                return Task::batch([scroll_task, mime_task, save_task]);
            }
            return Task::none();
        }

        // Quick filter trigger shortcut (configurable: Ctrl+Alt, Alt, or None; Shift allowed for uppercase).
        let trigger_matches = match self.config.file_browsing.quick_filter_shortcut {
            QuickFilterShortcut::CtrlAlt => {
                let base = Modifiers::CTRL | Modifiers::ALT;
                modifiers == base || modifiers == (base | Modifiers::SHIFT)
            }
            QuickFilterShortcut::Alt => {
                modifiers == Modifiers::ALT || modifiers == (Modifiers::ALT | Modifiers::SHIFT)
            }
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
        // while still allowing unmodified list navigation and Enter to open the highlighted item.
        if self.active_panel().filter_active {
            if modifiers.is_empty() {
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
            }
            return Task::none();
        }

        // Ctrl+Shift+A: Select None; Ctrl+A: Select All.
        if matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("a")) {
            if modifiers == Modifiers::CTRL {
                self.active_panel_mut().select_all();
                return Task::none();
            }
            if modifiers == (Modifiers::CTRL | Modifiers::SHIFT) {
                self.active_panel_mut().select_none();
                return Task::none();
            }
        }

        // Ctrl+Numpad Plus only: Select all with same extension.
        let is_numpad_plus = matches!(physical_key, Physical::Code(Code::NumpadAdd))
            || (location == Location::Numpad && matches!(&key, Key::Character(c) if c == "+"));
        if modifiers == Modifiers::CTRL && is_numpad_plus {
            self.active_panel_mut().select_same_extension();
            return Task::none();
        }

        if modifiers == Modifiers::SHIFT && matches!(key, Key::Named(Named::F4)) {
            return self.open_dialog(Dialog::CreateFile {
                input: String::new(),
            });
        }

        if !modifiers.is_empty() {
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
            Key::Named(Named::Backspace) => self.go_up_active(),
            Key::Named(Named::F3) => {
                let entry = self
                    .active_panel()
                    .entries
                    .get(self.active_panel().cursor)
                    .cloned();
                if let Some(entry) = entry {
                    if !entry.kind.is_dir_like() {
                        let launcher = Arc::clone(&self.launcher);
                        return spawn_blocking(move || {
                            Message::LaunchFinished(launcher.view_file(&entry.path))
                        });
                    }
                }
                Task::none()
            }
            Key::Named(Named::F4) => {
                let entry = self
                    .active_panel()
                    .entries
                    .get(self.active_panel().cursor)
                    .cloned();
                if let Some(entry) = entry {
                    if !entry.kind.is_dir_like() {
                        let launcher = Arc::clone(&self.launcher);
                        return spawn_blocking(move || {
                            Message::LaunchFinished(launcher.edit_file(&entry.path))
                        });
                    }
                }
                Task::none()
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
            Key::Named(Named::Delete) => {
                let targets = self.active_panel().operation_targets();
                if targets.is_empty() {
                    return Task::none();
                }
                self.open_dialog(Dialog::Delete { targets })
            }
            Key::Named(Named::F9) => {
                let cwd = self.active_panel().cwd.clone();
                let launcher = Arc::clone(&self.launcher);
                spawn_blocking(move || Message::LaunchFinished(launcher.open_terminal(&cwd)))
            }
            _ => Task::none(),
        }
    }

    pub fn view(&self, window: window::Id) -> Element<'_, Message> {
        if Some(window) == self.about_window {
            return view_about_window(self.palette, &self.icons);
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
                if let Some(conflict) = &prog.conflict {
                    return view_conflict_window(conflict, self.palette, &self.icons);
                }
                return view_progress_window(prog, self.palette);
            }
        }

        let menu_bar = view_menu_bar(self.palette);
        let icon_bar = view_icon_bar(self.palette, &self.icons);

        let widths = &self.config.file_browsing.column_widths;
        let drag_view_for = |side: Side| {
            let hovered_row_target = self.active_drag.as_ref().and_then(|d| match &d.hover_target {
                Some(DropTarget::Row { side: s, idx, dest_dir })
                    if *s == side && Self::is_valid_drop_target(&d.sources, dest_dir) =>
                {
                    Some(*idx)
                }
                _ => None,
            });
            let is_panel_drop_target = self.active_drag.as_ref().is_some_and(|d| {
                matches!(&d.hover_target, Some(DropTarget::Panel { side: s, dest_dir }) if *s == side && Self::is_valid_drop_target(&d.sources, dest_dir))
            }) || self
                .external_hover
                .as_ref()
                .is_some_and(|h| h.target_side == side);
            let hovered_tab = self.active_drag.as_ref().and_then(|d| match d.hovered_tab {
                Some((s, idx, _)) if s == side => Some(idx),
                _ => None,
            });
            DragViewState {
                is_dragging: self.active_drag.is_some(),
                hovered_row_target,
                is_panel_drop_target,
                hovered_tab,
            }
        };
        let left_panel = view_panel(
            Side::Left,
            &self.left,
            self.active == Side::Left,
            self.palette,
            &self.icons,
            widths,
            drag_view_for(Side::Left),
        );
        let right_panel = view_panel(
            Side::Right,
            &self.right,
            self.active == Side::Right,
            self.palette,
            &self.icons,
            widths,
            drag_view_for(Side::Right),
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
        } else if let Some(drag) = &self.active_drag {
            let valid_target = drag
                .hover_target
                .as_ref()
                .is_some_and(|t| Self::is_valid_drop_target(&drag.sources, t.dest_dir()));
            stack![
                with_menu,
                view_drag_badge(
                    self.last_cursor_pos,
                    &drag.label,
                    self.modifiers.shift(),
                    valid_target,
                    win_size,
                    self.palette,
                )
            ]
            .into()
        } else if let Some(hover) = &self.external_hover {
            let badge_pos = hover.pos.unwrap_or_else(|| {
                let x = match hover.target_side {
                    Side::Left => (win_size.width * 0.25 - 90.0).max(8.0),
                    Side::Right => (win_size.width * 0.75 - 90.0).max(8.0),
                };
                Point::new(x, 96.0)
            });
            stack![
                with_menu,
                view_drag_badge(
                    badge_pos,
                    &hover.label,
                    self.modifiers.shift(),
                    true,
                    win_size,
                    self.palette,
                )
            ]
            .into()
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

fn format_external_hover_label(paths: &[PathBuf]) -> String {
    match paths {
        [] => "files".to_string(),
        [single] => single
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| single.to_string_lossy().into_owned()),
        many => format!("{} items", many.len()),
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
        let mut p = PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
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

    #[test]
    fn tab_group_open_close_cycle_and_session_round_trip() {
        let fs: Arc<dyn FileSystem> = Arc::new(DummyFs);
        let mut group = TabGroup::from_session(
            Arc::clone(&fs),
            None,
            PathBuf::from("/alpha"),
            "test-scroll",
        );
        assert_eq!(group.tabs.len(), 1);
        assert_eq!(group.active, 0);
        // Closing the last remaining tab is a no-op.
        assert!(!group.close(0));
        assert_eq!(group.tabs.len(), 1);

        // Opening duplicates inserts right after the active tab and focuses it.
        group.open_duplicate("test-scroll");
        group.active_tab_mut().cwd = PathBuf::from("/beta");
        assert_eq!(group.tabs.len(), 2);
        assert_eq!(group.active, 1);

        group.select(0);
        group.open_duplicate("test-scroll");
        group.active_tab_mut().cwd = PathBuf::from("/gamma");
        let cwds: Vec<&PathBuf> = group.tabs.iter().map(|t| &t.cwd).collect();
        assert_eq!(
            cwds,
            vec![
                &PathBuf::from("/alpha"),
                &PathBuf::from("/gamma"),
                &PathBuf::from("/beta"),
            ]
        );
        assert_eq!(group.active, 1);

        // Cycle forward and backward with wrap-around.
        assert!(group.cycle_next());
        assert_eq!(group.active, 2);
        assert!(group.cycle_next());
        assert_eq!(group.active, 0);
        assert!(group.cycle_prev());
        assert_eq!(group.active, 2);

        // Session export & restore preserves order and active index (clamping out-of-bounds).
        let session = group.to_session();
        assert_eq!(session.active, 2);
        assert_eq!(session.tabs.len(), 3);
        let restored = TabGroup::from_session(
            Arc::clone(&fs),
            Some(&PanelSession {
                active: 99,
                tabs: session.tabs.clone(),
            }),
            PathBuf::from("/fallback"),
            "test-scroll",
        );
        assert_eq!(restored.tabs.len(), 3);
        assert_eq!(restored.active, 2);

        // Closing an earlier tab shifts active index left.
        assert!(group.close(0));
        assert_eq!(group.active, 1);
        assert_eq!(group.active_tab().cwd, PathBuf::from("/beta"));

        // Opening a specific folder path inserts right after active and focuses it.
        group.open_path(PathBuf::from("/delta"), "test-scroll");
        assert_eq!(group.active, 2);
        assert_eq!(group.active_tab().cwd, PathBuf::from("/delta"));
    }
}
