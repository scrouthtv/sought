use super::command::unfocus_all;
use super::dialogs::Dialog;
use super::message::{LoadMode, Message, Side, PALETTE_INPUT_ID, PALETTE_SCROLL_ID};
use super::tasks::spawn_blocking;
use super::Sought;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::Id;
use iced::Task;
use sought_config::FrecencyRecord;
use sought_drives::DriveTarget;
use sought_fs::{EntryKind, SortKey};
use sought_palette::{
    combined_score, file_rank_key, folder_rank_key, fuzzy_match, now_epoch_secs, FileSource,
    FolderSource, FrecencyEntry, FrecencyTable, IndexScope, IndexedPath, PaletteCategory,
    PathIndexer, DEFAULT_MAX_ACTIONS, DEFAULT_MAX_FILES, DEFAULT_MAX_FOLDERS,
};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Approximate row height in the Command Palette result list (used for keyboard auto-scroll).
pub const PALETTE_ROW_HEIGHT: f32 = 38.0;
/// Visible viewport height of the Command Palette result list.
pub const PALETTE_LIST_HEIGHT: f32 = 360.0;
/// Debounce interval before dispatching an async OS folder indexer query.
const INDEXER_DEBOUNCE: Duration = Duration::from_millis(140);
/// Minimum query length before querying the OS folder indexer.
const INDEXER_MIN_QUERY_LEN: usize = 2;
/// Maximum number of paths requested from the OS path indexer per query.
const INDEXER_LIMIT: usize = 40;
/// Maximum number of seen files kept in the in-memory LRU cache (never persisted).
const MAX_SEEN_FILES: usize = 5_000;
/// Maximum number of rendered results in the Command Palette list.
const MAX_DISPLAY_RESULTS: usize = 100;

/// Built-in executable application actions surfaced in the Command Palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaletteAction {
    // File operations
    PreviewSelected,
    EditSelected,
    NewFile,
    CopyToOtherPanel,
    CopyToName,
    MoveToOtherPanel,
    RenameSelected,
    NewFolder,
    DeleteSelected,
    OpenTerminal,
    OpenWith,
    Properties,

    // Edit / Clipboard
    ClipboardCopy,
    ClipboardCut,
    ClipboardPaste,
    ClipboardCopyPaths,
    NewFileFromClipboard,

    // Selection
    SelectAll,
    SelectNone,
    SelectSameExtension,

    // Navigation
    ReloadActive,
    GoUp,
    HistoryBack,
    HistoryForward,
    SwitchPanel,
    FocusCommandLine,

    // Tabs
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    ToggleLockTab,

    // View & Sorting
    ToggleQuickView,
    SortByName,
    SortByExt,
    SortBySize,
    SortByDate,
    SortByAttr,

    // Application
    OpenOptions,
    OpenCommandHelp,
    OpenAbout,
    Quit,
}

impl PaletteAction {
    pub const ALL: &'static [Self] = &[
        Self::PreviewSelected,
        Self::EditSelected,
        Self::NewFile,
        Self::CopyToOtherPanel,
        Self::CopyToName,
        Self::MoveToOtherPanel,
        Self::RenameSelected,
        Self::NewFolder,
        Self::DeleteSelected,
        Self::OpenTerminal,
        Self::OpenWith,
        Self::Properties,
        Self::ClipboardCopy,
        Self::ClipboardCut,
        Self::ClipboardPaste,
        Self::ClipboardCopyPaths,
        Self::NewFileFromClipboard,
        Self::SelectAll,
        Self::SelectNone,
        Self::SelectSameExtension,
        Self::ReloadActive,
        Self::GoUp,
        Self::HistoryBack,
        Self::HistoryForward,
        Self::SwitchPanel,
        Self::FocusCommandLine,
        Self::NewTab,
        Self::CloseTab,
        Self::NextTab,
        Self::PrevTab,
        Self::ToggleLockTab,
        Self::ToggleQuickView,
        Self::SortByName,
        Self::SortByExt,
        Self::SortBySize,
        Self::SortByDate,
        Self::SortByAttr,
        Self::OpenOptions,
        Self::OpenCommandHelp,
        Self::OpenAbout,
        Self::Quit,
    ];

    /// Stable identifier stored in `session.toml` for fasd-style action frecency.
    pub fn id(self) -> &'static str {
        match self {
            Self::PreviewSelected => "file.preview",
            Self::EditSelected => "file.edit",
            Self::NewFile => "file.new_file",
            Self::CopyToOtherPanel => "file.copy",
            Self::CopyToName => "file.copy_to_name",
            Self::MoveToOtherPanel => "file.move",
            Self::RenameSelected => "file.rename",
            Self::NewFolder => "file.new_folder",
            Self::DeleteSelected => "file.delete",
            Self::OpenTerminal => "file.open_terminal",
            Self::OpenWith => "file.open_with",
            Self::Properties => "file.properties",
            Self::ClipboardCopy => "edit.copy",
            Self::ClipboardCut => "edit.cut",
            Self::ClipboardPaste => "edit.paste",
            Self::ClipboardCopyPaths => "edit.copy_paths",
            Self::NewFileFromClipboard => "edit.new_from_clipboard",
            Self::SelectAll => "mark.select_all",
            Self::SelectNone => "mark.select_none",
            Self::SelectSameExtension => "mark.select_same_ext",
            Self::ReloadActive => "nav.reload",
            Self::GoUp => "nav.go_up",
            Self::HistoryBack => "nav.history_back",
            Self::HistoryForward => "nav.history_forward",
            Self::SwitchPanel => "nav.switch_panel",
            Self::FocusCommandLine => "nav.focus_console",
            Self::NewTab => "tab.new",
            Self::CloseTab => "tab.close",
            Self::NextTab => "tab.next",
            Self::PrevTab => "tab.prev",
            Self::ToggleLockTab => "tab.toggle_lock",
            Self::ToggleQuickView => "view.toggle_quick_view",
            Self::SortByName => "sort.name",
            Self::SortByExt => "sort.ext",
            Self::SortBySize => "sort.size",
            Self::SortByDate => "sort.date",
            Self::SortByAttr => "sort.attr",
            Self::OpenOptions => "app.options",
            Self::OpenCommandHelp => "app.command_help",
            Self::OpenAbout => "app.about",
            Self::Quit => "app.quit",
        }
    }

    pub fn group(self) -> &'static str {
        match self {
            Self::PreviewSelected
            | Self::EditSelected
            | Self::NewFile
            | Self::CopyToOtherPanel
            | Self::CopyToName
            | Self::MoveToOtherPanel
            | Self::RenameSelected
            | Self::NewFolder
            | Self::DeleteSelected
            | Self::OpenTerminal
            | Self::OpenWith
            | Self::Properties => "File",
            Self::ClipboardCopy
            | Self::ClipboardCut
            | Self::ClipboardPaste
            | Self::ClipboardCopyPaths
            | Self::NewFileFromClipboard => "Edit",
            Self::SelectAll | Self::SelectNone | Self::SelectSameExtension => "Mark",
            Self::ReloadActive
            | Self::GoUp
            | Self::HistoryBack
            | Self::HistoryForward
            | Self::SwitchPanel
            | Self::FocusCommandLine => "Navigation",
            Self::NewTab | Self::CloseTab | Self::NextTab | Self::PrevTab | Self::ToggleLockTab => {
                "Tabs"
            }
            Self::ToggleQuickView => "View",
            Self::SortByName
            | Self::SortByExt
            | Self::SortBySize
            | Self::SortByDate
            | Self::SortByAttr => "Sort",
            Self::OpenOptions | Self::OpenCommandHelp | Self::OpenAbout | Self::Quit => "App",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::PreviewSelected => "Preview Selected File",
            Self::EditSelected => "Edit Selected File",
            Self::NewFile => "New File...",
            Self::CopyToOtherPanel => "Copy to Other Panel...",
            Self::CopyToName => "Copy to New Name...",
            Self::MoveToOtherPanel => "Move to Other Panel...",
            Self::RenameSelected => "Rename...",
            Self::NewFolder => "New Folder...",
            Self::DeleteSelected => "Delete...",
            Self::OpenTerminal => "Open Terminal Here",
            Self::OpenWith => "Open With...",
            Self::Properties => "Properties",
            Self::ClipboardCopy => "Copy to Clipboard",
            Self::ClipboardCut => "Cut to Clipboard",
            Self::ClipboardPaste => "Paste from Clipboard",
            Self::ClipboardCopyPaths => "Copy Path(s)",
            Self::NewFileFromClipboard => "New File from Clipboard...",
            Self::SelectAll => "Select All",
            Self::SelectNone => "Select None",
            Self::SelectSameExtension => "Select All with Same Extension",
            Self::ReloadActive => "Reload Active Panel",
            Self::GoUp => "Go to Parent Folder",
            Self::HistoryBack => "Navigate Back",
            Self::HistoryForward => "Navigate Forward",
            Self::SwitchPanel => "Switch Active Panel",
            Self::FocusCommandLine => "Focus Command Line",
            Self::NewTab => "New Tab",
            Self::CloseTab => "Close Tab",
            Self::NextTab => "Next Tab",
            Self::PrevTab => "Previous Tab",
            Self::ToggleLockTab => "Toggle Lock Current Tab",
            Self::ToggleQuickView => "Toggle Quick View",
            Self::SortByName => "Sort by Name",
            Self::SortByExt => "Sort by Extension",
            Self::SortBySize => "Sort by Size",
            Self::SortByDate => "Sort by Date",
            Self::SortByAttr => "Sort by Attributes",
            Self::OpenOptions => "Open Options",
            Self::OpenCommandHelp => "Command Line Help",
            Self::OpenAbout => "About sought",
            Self::Quit => "Quit sought",
        }
    }

    /// Platform-accurate keybinding hint displayed in the Command Palette result row.
    pub fn shortcut(self) -> Option<&'static str> {
        let mac = cfg!(target_os = "macos");
        match self {
            Self::PreviewSelected => Some("F3"),
            Self::EditSelected => Some("F4"),
            Self::NewFile => Some("Shift+F4"),
            Self::CopyToOtherPanel => Some("F5"),
            Self::CopyToName => Some("Shift+F5"),
            Self::MoveToOtherPanel => Some("F6"),
            Self::RenameSelected => Some("Shift+F6"),
            Self::NewFolder => Some("F7"),
            Self::DeleteSelected => Some("Del"),
            Self::OpenTerminal => Some("F9"),
            Self::OpenWith | Self::Properties => None,
            Self::ClipboardCopy => Some(if mac { "⌘C" } else { "Ctrl+C" }),
            Self::ClipboardCut => Some(if mac { "⌘X" } else { "Ctrl+X" }),
            Self::ClipboardPaste => Some(if mac { "⌘V" } else { "Ctrl+V" }),
            Self::ClipboardCopyPaths => Some(if mac { "⌘⇧C" } else { "Ctrl+Shift+C" }),
            Self::NewFileFromClipboard => None,
            Self::SelectAll => Some(if mac { "⌘A" } else { "Ctrl+A" }),
            Self::SelectNone => Some(if mac { "⌘⇧A" } else { "Ctrl+Shift+A" }),
            Self::SelectSameExtension => Some(if mac { "⌘Num+" } else { "Ctrl+Num+" }),
            Self::ReloadActive => Some(if mac { "⌘R" } else { "Ctrl+R" }),
            Self::GoUp => Some("Backspace"),
            Self::HistoryBack => Some(if mac { "⌘←" } else { "Ctrl+Left" }),
            Self::HistoryForward => Some(if mac { "⌘→" } else { "Ctrl+Right" }),
            Self::SwitchPanel => Some("Tab"),
            Self::FocusCommandLine => Some(">"),
            Self::NewTab => Some(if mac { "⌘T" } else { "Ctrl+T" }),
            Self::CloseTab => Some(if mac { "⌘W" } else { "Ctrl+W" }),
            Self::NextTab => Some("Ctrl+Tab"),
            Self::PrevTab => Some("Ctrl+Shift+Tab"),
            Self::ToggleLockTab => None,
            Self::ToggleQuickView => Some(if mac { "⌘Q" } else { "Ctrl+Q" }),
            Self::SortByName
            | Self::SortByExt
            | Self::SortBySize
            | Self::SortByDate
            | Self::SortByAttr
            | Self::OpenOptions
            | Self::OpenCommandHelp
            | Self::OpenAbout
            | Self::Quit => None,
        }
    }
}

/// A single rendered row in the Command Palette results list.
#[derive(Debug, Clone)]
pub enum PaletteEntry {
    Folder {
        path: PathBuf,
        display_name: String,
        parent_text: String,
        name_match_indices: Vec<usize>,
        parent_match_indices: Vec<usize>,
        source: FolderSource,
        score: f64,
    },
    File {
        path: PathBuf,
        display_name: String,
        parent_text: String,
        name_match_indices: Vec<usize>,
        parent_match_indices: Vec<usize>,
        source: FileSource,
        score: f64,
    },
    Action {
        action: PaletteAction,
        enabled: bool,
        group_match_indices: Vec<usize>,
        title_match_indices: Vec<usize>,
        score: f64,
    },
}

impl PaletteEntry {
    pub fn is_enabled(&self) -> bool {
        match self {
            Self::Folder { .. } | Self::File { .. } => true,
            Self::Action { enabled, .. } => *enabled,
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }

    pub fn is_file(&self) -> bool {
        matches!(self, Self::File { .. })
    }
}

/// Grouped Command Palette state owned by `Sought`.
pub struct PaletteState {
    open: bool,
    category: PaletteCategory,
    query: String,
    cursor: usize,
    items: Vec<PaletteEntry>,
    folder_frecency: FrecencyTable,
    file_frecency: FrecencyTable,
    action_frecency: FrecencyTable,
    seen_files: VecDeque<PathBuf>,
    seen_files_set: HashSet<PathBuf>,
    indexer: Arc<dyn PathIndexer>,
    indexer_folders: Vec<PathBuf>,
    indexer_files: Vec<PathBuf>,
    indexer_gen: u64,
    indexer_cancel: Arc<AtomicBool>,
    indexer_loading: bool,
    indexer_pending_since: Option<Instant>,
    indexer_last_query: String,
    indexer_last_scope: Option<IndexScope>,
}

impl PaletteState {
    pub(super) fn new(
        indexer: Arc<dyn PathIndexer>,
        folder_records: &[FrecencyRecord],
        file_records: &[FrecencyRecord],
        action_records: &[FrecencyRecord],
    ) -> Self {
        let to_table = |max: usize, records: &[FrecencyRecord]| {
            FrecencyTable::from_entries(
                max,
                records.iter().map(|r| {
                    (
                        r.key.clone(),
                        FrecencyEntry {
                            rank: r.rank,
                            last_accessed: r.last_accessed,
                        },
                    )
                }),
            )
        };
        let folder_frecency = to_table(DEFAULT_MAX_FOLDERS, folder_records);
        let file_frecency = to_table(DEFAULT_MAX_FILES, file_records);
        let action_frecency = to_table(DEFAULT_MAX_ACTIONS, action_records);
        Self {
            open: false,
            category: PaletteCategory::All,
            query: String::new(),
            cursor: 0,
            items: Vec::new(),
            folder_frecency,
            file_frecency,
            action_frecency,
            seen_files: VecDeque::new(),
            seen_files_set: HashSet::new(),
            indexer,
            indexer_folders: Vec::new(),
            indexer_files: Vec::new(),
            indexer_gen: 0,
            indexer_cancel: Arc::new(AtomicBool::new(false)),
            indexer_loading: false,
            indexer_pending_since: None,
            indexer_last_query: String::new(),
            indexer_last_scope: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn category(&self) -> PaletteCategory {
        self.category
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn items(&self) -> &[PaletteEntry] {
        &self.items
    }

    pub fn is_indexer_loading(&self) -> bool {
        self.indexer_loading
    }

    pub fn has_pending_indexer_query(&self) -> bool {
        self.open && self.indexer_pending_since.is_some()
    }

    pub fn folder_frecency_count(&self) -> usize {
        self.folder_frecency.len()
    }

    pub fn file_frecency_count(&self) -> usize {
        self.file_frecency.len()
    }

    pub fn seen_files_count(&self) -> usize {
        self.seen_files.len()
    }

    pub fn action_frecency_count(&self) -> usize {
        self.action_frecency.len()
    }

    pub fn folder_frecency_records(&self) -> Vec<FrecencyRecord> {
        self.folder_frecency
            .to_sorted_vec()
            .into_iter()
            .map(|(key, entry)| FrecencyRecord {
                key,
                rank: entry.rank,
                last_accessed: entry.last_accessed,
            })
            .collect()
    }

    pub fn file_frecency_records(&self) -> Vec<FrecencyRecord> {
        self.file_frecency
            .to_sorted_vec()
            .into_iter()
            .map(|(key, entry)| FrecencyRecord {
                key,
                rank: entry.rank,
                last_accessed: entry.last_accessed,
            })
            .collect()
    }

    pub fn action_frecency_records(&self) -> Vec<FrecencyRecord> {
        self.action_frecency
            .to_sorted_vec()
            .into_iter()
            .map(|(key, entry)| FrecencyRecord {
                key,
                rank: entry.rank,
                last_accessed: entry.last_accessed,
            })
            .collect()
    }

    pub fn record_folder_visit(&mut self, path: &Path) {
        let key = path.to_string_lossy().into_owned();
        if !key.is_empty() {
            self.folder_frecency.record(key, now_epoch_secs());
        }
    }

    pub fn record_file_open(&mut self, path: &Path) {
        let key = path.to_string_lossy().into_owned();
        if !key.is_empty() {
            self.file_frecency.record(key, now_epoch_secs());
        }
    }

    /// Record files seen while browsing into the bounded in-memory LRU cache (never persisted).
    pub fn record_seen_files(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            if path.as_os_str().is_empty() {
                continue;
            }
            if self.seen_files_set.contains(&path) {
                if let Some(pos) = self.seen_files.iter().position(|p| p == &path) {
                    self.seen_files.remove(pos);
                }
                self.seen_files.push_front(path);
            } else {
                self.seen_files_set.insert(path.clone());
                self.seen_files.push_front(path);
                while self.seen_files.len() > MAX_SEEN_FILES {
                    if let Some(evicted) = self.seen_files.pop_back() {
                        self.seen_files_set.remove(&evicted);
                    }
                }
            }
        }
    }

    pub fn record_action_use(&mut self, action: PaletteAction) {
        self.action_frecency.record(action.id(), now_epoch_secs());
    }

    fn cancel_indexer(&mut self) {
        self.indexer_cancel.store(true, Ordering::Relaxed);
        self.indexer_cancel = Arc::new(AtomicBool::new(false));
        self.indexer_gen = self.indexer_gen.wrapping_add(1);
        self.indexer_loading = false;
        self.indexer_pending_since = None;
    }

    fn first_enabled_index(&self) -> Option<usize> {
        self.items.iter().position(PaletteEntry::is_enabled)
    }

    fn last_enabled_index(&self) -> Option<usize> {
        self.items.iter().rposition(PaletteEntry::is_enabled)
    }

    fn snap_cursor_to_enabled(&mut self) {
        if let Some(first) = self.first_enabled_index() {
            self.cursor = first;
        } else {
            self.cursor = 0;
        }
    }

    /// Move cursor by `delta` enabled items (skipping disabled actions).
    fn move_cursor(&mut self, delta: i32) -> bool {
        if self.items.is_empty() || delta == 0 {
            return false;
        }
        let step_count = delta.unsigned_abs() as usize;
        let forward = delta > 0;
        let mut idx = self.cursor.min(self.items.len() - 1);
        let mut moved = false;

        for _ in 0..step_count {
            let next = if forward {
                ((idx + 1)..self.items.len()).find(|&i| self.items[i].is_enabled())
            } else {
                (0..idx).rev().find(|&i| self.items[i].is_enabled())
            };
            if let Some(n) = next {
                idx = n;
                moved = true;
            } else {
                break;
            }
        }

        if moved {
            self.cursor = idx;
        } else if !self.items[self.cursor].is_enabled()
            && let Some(first) = self.first_enabled_index()
        {
            self.cursor = first;
            return true;
        }
        moved
    }

    fn move_cursor_home(&mut self) -> bool {
        if let Some(first) = self.first_enabled_index()
            && self.cursor != first
        {
            self.cursor = first;
            return true;
        }
        false
    }

    fn move_cursor_end(&mut self) -> bool {
        if let Some(last) = self.last_enabled_index()
            && self.cursor != last
        {
            self.cursor = last;
            return true;
        }
        false
    }

    fn scroll_cursor_into_view(&self) -> Task<Message> {
        let top = (self.cursor as f32) * PALETTE_ROW_HEIGHT;
        let target_y = (top - PALETTE_LIST_HEIGHT * 0.4).max(0.0);
        operation::scroll_to(Id::new(PALETTE_SCROLL_ID), AbsoluteOffset { x: 0.0, y: target_y })
    }

    fn scroll_to_top(&self) -> Task<Message> {
        operation::scroll_to(Id::new(PALETTE_SCROLL_ID), AbsoluteOffset { x: 0.0, y: 0.0 })
    }
}

fn placeholder_file_entry(path: &Path) -> sought_fs::FileEntry {
    let raw_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (name, ext) = sought_fs::split_name_ext(&raw_name, false);
    sought_fs::FileEntry {
        name,
        ext,
        path: path.to_path_buf(),
        kind: EntryKind::File,
        size_bytes: None,
        size_text: String::new(),
        date_text: String::new(),
        attr_text: String::new(),
        modified: None,
        mime_type: None,
        flags: sought_fs::EntryFlags::default(),
    }
}

fn split_folder_display(path: &Path) -> (String, String) {
    let full = path.to_string_lossy().into_owned();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| full.clone());
    let parent = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    (name, parent)
}

impl Sought {
    pub(super) fn open_palette(&mut self, category: PaletteCategory) -> Task<Message> {
        self.dismiss_transient_ui();
        self.console.focused = false;
        self.filter_focused = false;

        let already_open = self.palette.open;
        self.palette.open = true;
        self.palette.category = category;
        if !already_open {
            self.palette.query.clear();
            self.palette.indexer_folders.clear();
            self.palette.indexer_files.clear();
            self.palette.indexer_last_query.clear();
            self.palette.indexer_last_scope = None;
            self.palette.cancel_indexer();
        }
        self.rebuild_palette_items();
        self.schedule_indexer_if_needed();
        let highlight_task = self.sync_palette_file_highlight();

        Task::batch([
            operation::focus(Id::new(PALETTE_INPUT_ID)),
            self.palette.scroll_to_top(),
            highlight_task,
        ])
    }

    pub(super) fn close_palette(&mut self) -> Task<Message> {
        if !self.palette.open {
            return Task::none();
        }
        self.palette.open = false;
        self.palette.query.clear();
        self.palette.items.clear();
        self.palette.indexer_folders.clear();
        self.palette.indexer_files.clear();
        self.palette.indexer_last_query.clear();
        self.palette.indexer_last_scope = None;
        self.palette.cancel_indexer();
        unfocus_all()
    }

    pub(super) fn handle_palette_query_changed(&mut self, value: String) -> Task<Message> {
        if !self.palette.open {
            return Task::none();
        }
        self.palette.query = value;
        if self.palette.query.trim().len() < INDEXER_MIN_QUERY_LEN {
            self.palette.indexer_folders.clear();
            self.palette.indexer_files.clear();
            self.palette.indexer_last_query.clear();
            self.palette.indexer_last_scope = None;
            self.palette.cancel_indexer();
        } else {
            self.schedule_indexer_if_needed();
        }
        self.rebuild_palette_items();
        let highlight_task = self.sync_palette_file_highlight();
        Task::batch([self.palette.scroll_to_top(), highlight_task])
    }

    pub(super) fn handle_palette_select_category(
        &mut self,
        category: PaletteCategory,
    ) -> Task<Message> {
        if !self.palette.open {
            return Task::none();
        }
        self.palette.category = category;
        self.rebuild_palette_items();
        self.schedule_indexer_if_needed();
        let highlight_task = self.sync_palette_file_highlight();
        Task::batch([
            operation::focus(Id::new(PALETTE_INPUT_ID)),
            self.palette.scroll_to_top(),
            highlight_task,
        ])
    }

    pub(super) fn handle_palette_cycle_category(&mut self, forward: bool) -> Task<Message> {
        let next = if forward {
            self.palette.category.next()
        } else {
            self.palette.category.prev()
        };
        self.handle_palette_select_category(next)
    }

    pub(super) fn handle_palette_move_cursor(&mut self, delta: i32) -> Task<Message> {
        if !self.palette.open {
            return Task::none();
        }
        if self.palette.move_cursor(delta) {
            let highlight_task = self.sync_palette_file_highlight();
            return Task::batch([self.palette.scroll_cursor_into_view(), highlight_task]);
        }
        Task::none()
    }

    pub(super) fn handle_palette_move_home(&mut self) -> Task<Message> {
        if self.palette.open && self.palette.move_cursor_home() {
            let highlight_task = self.sync_palette_file_highlight();
            return Task::batch([self.palette.scroll_to_top(), highlight_task]);
        }
        Task::none()
    }

    pub(super) fn handle_palette_move_end(&mut self) -> Task<Message> {
        if self.palette.open && self.palette.move_cursor_end() {
            let highlight_task = self.sync_palette_file_highlight();
            return Task::batch([self.palette.scroll_cursor_into_view(), highlight_task]);
        }
        Task::none()
    }

    /// When the palette cursor lands on a File, search open tabs (preferring the active tab on
    /// the active panel, then active tab on the inactive panel, then background tabs) and bring
    /// that tab forward with the file highlighted without closing the palette.
    pub(super) fn sync_palette_file_highlight(&mut self) -> Task<Message> {
        let Some(PaletteEntry::File { path, .. }) = self.palette.items.get(self.palette.cursor)
        else {
            return Task::none();
        };
        let target = path.clone();
        let active_side = self.active;
        let other_side = active_side.toggle();

        let order = [
            (active_side, true),
            (other_side, true),
            (active_side, false),
            (other_side, false),
        ];

        let mut found: Option<(Side, usize, usize)> = None;
        for (side, only_active) in order {
            let tabs = self.panel_tabs(side);
            let active_idx = tabs.active;
            for (tab_idx, tab) in tabs.tabs.iter().enumerate() {
                if only_active && tab_idx != active_idx {
                    continue;
                }
                if !only_active && tab_idx == active_idx {
                    continue;
                }
                if let Some(row_idx) = tab
                    .visible_entries()
                    .position(|e| !e.kind.is_dir_like() && e.path == target)
                {
                    found = Some((side, tab_idx, row_idx));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }

        let Some((side, tab_idx, row_idx)) = found else {
            return Task::none();
        };

        let fallback_h = self.fallback_viewport_height();
        let mut tasks = Vec::new();
        if self.panel_tabs(side).active != tab_idx {
            self.panel_tabs_mut(side).select(tab_idx);
            tasks.push(self.on_tab_activated(side));
            tasks.push(self.restore_tab_scroll(side));
        }
        let panel = self.panel_tabs_mut(side).active_tab_mut();
        panel.cursor = row_idx;
        tasks.push(panel.scroll_cursor_into_view(fallback_h));
        Task::batch(tasks)
    }

    pub(super) fn handle_palette_submit(&mut self, new_tab: bool) -> Task<Message> {
        if !self.palette.open {
            return Task::none();
        }
        let idx = self.palette.cursor;
        self.handle_palette_activate(idx, new_tab)
    }

    pub(super) fn handle_palette_preview_selected(&mut self) -> Task<Message> {
        if !self.palette.open {
            return Task::none();
        }
        let Some(PaletteEntry::File { path, .. }) =
            self.palette.items.get(self.palette.cursor).cloned()
        else {
            return Task::none();
        };
        let close_task = self.close_palette();
        let fs = Arc::clone(&self.active_panel().fs);
        let entry = fs
            .stat_entry(&path)
            .unwrap_or_else(|_| placeholder_file_entry(&path));
        let preview_task = self.open_preview_entry(entry, fs);
        Task::batch([close_task, preview_task])
    }

    pub(super) fn handle_palette_activate(&mut self, index: usize, new_tab: bool) -> Task<Message> {
        if !self.palette.open {
            return Task::none();
        }
        let Some(entry) = self.palette.items.get(index).cloned() else {
            return Task::none();
        };
        if !entry.is_enabled() {
            return Task::none();
        }

        let close_task = self.close_palette();

        let action_task = match entry {
            PaletteEntry::Folder { path, .. } => {
                self.palette.record_folder_visit(&path);
                let side = self.active;
                if new_tab {
                    let scroll_id = Self::scroll_id_for(side);
                    let tab_id = self.panel_tabs_mut(side).open_path(path.clone(), scroll_id);
                    let load = self.start_load_tab(side, tab_id, path, LoadMode::Navigate);
                    let save = self.persist_session();
                    Task::batch([load, save])
                } else {
                    let load = self.start_load_active(side, path, LoadMode::Navigate);
                    let save = self.persist_session();
                    Task::batch([load, save])
                }
            }
            PaletteEntry::File { path, .. } => {
                self.palette.record_file_open(&path);
                let side = self.active;
                if new_tab {
                    // Ctrl+Enter / Middle-click: reveal file in a new tab on the active panel.
                    let parent = path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| self.active_panel().cwd.clone());
                    let file_name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned());
                    let scroll_id = Self::scroll_id_for(side);
                    let tab_id = self.panel_tabs_mut(side).open_path(parent.clone(), scroll_id);
                    let load = self.start_load_tab(
                        side,
                        tab_id,
                        parent,
                        LoadMode::Reload {
                            select_name: file_name,
                            scroll_into_view: true,
                            preserve_error: false,
                        },
                    );
                    let save = self.persist_session();
                    Task::batch([load, save])
                } else {
                    let fs = Arc::clone(&self.active_panel().fs);
                    let save = self.persist_session();
                    if let Some(local_path) = fs.local_path(&path) {
                        let launcher = Arc::clone(&self.launcher);
                        let launch = spawn_blocking(move || {
                            Message::LaunchFinished(launcher.view_file(&local_path))
                        });
                        Task::batch([save, launch])
                    } else {
                        let file_entry = fs
                            .stat_entry(&path)
                            .unwrap_or_else(|_| placeholder_file_entry(&path));
                        let preview = self.open_preview_entry(file_entry, fs);
                        Task::batch([save, preview])
                    }
                }
            }
            PaletteEntry::Action { action, .. } => {
                self.palette.record_action_use(action);
                let save = self.persist_session();
                let exec = self.execute_palette_action(action);
                Task::batch([exec, save])
            }
        };

        Task::batch([close_task, action_task])
    }

    fn desired_index_scope(&self) -> Option<IndexScope> {
        match self.palette.category {
            PaletteCategory::All => Some(IndexScope::Both),
            PaletteCategory::Folders => Some(IndexScope::Folders),
            PaletteCategory::Files => Some(IndexScope::Files),
            PaletteCategory::Actions => None,
        }
    }

    fn schedule_indexer_if_needed(&mut self) {
        let Some(scope) = self.desired_index_scope() else {
            self.palette.indexer_pending_since = None;
            return;
        };
        let trimmed = self.palette.query.trim();
        let active_is_local = {
            let panel = self.active_panel();
            panel.fs.local_path(&panel.cwd).is_some()
        };

        if !active_is_local || trimmed.len() < INDEXER_MIN_QUERY_LEN {
            self.palette.indexer_pending_since = None;
            return;
        }
        if trimmed == self.palette.indexer_last_query
            && self.palette.indexer_last_scope == Some(scope)
        {
            return;
        }
        self.palette.indexer_pending_since = Some(Instant::now());
    }

    pub(super) fn handle_palette_indexer_tick(&mut self) -> Task<Message> {
        let Some(since) = self.palette.indexer_pending_since else {
            return Task::none();
        };
        if since.elapsed() < INDEXER_DEBOUNCE {
            return Task::none();
        }
        self.dispatch_palette_indexer_now()
    }

    /// Immediately dispatch any pending OS path indexer query (also usable in tests).
    pub(super) fn dispatch_palette_indexer_now(&mut self) -> Task<Message> {
        self.palette.indexer_pending_since = None;
        let Some(scope) = self.desired_index_scope() else {
            return Task::none();
        };
        let query = self.palette.query.trim().to_string();
        if !self.palette.open || query.len() < INDEXER_MIN_QUERY_LEN {
            return Task::none();
        }
        let active_is_local = {
            let panel = self.active_panel();
            panel.fs.local_path(&panel.cwd).is_some()
        };
        if !active_is_local {
            return Task::none();
        }

        self.palette.cancel_indexer();
        self.palette.indexer_loading = true;
        self.palette.indexer_last_query = query.clone();
        self.palette.indexer_last_scope = Some(scope);

        let generation = self.palette.indexer_gen;
        let cancel = Arc::clone(&self.palette.indexer_cancel);
        let indexer = Arc::clone(&self.palette.indexer);

        spawn_blocking(move || {
            let paths = indexer.search(&query, scope, INDEXER_LIMIT, &cancel);
            Message::PaletteIndexerResults { generation, paths }
        })
    }

    pub(super) fn handle_palette_indexer_results(
        &mut self,
        generation: u64,
        paths: Vec<IndexedPath>,
    ) -> Task<Message> {
        if !self.palette.open || generation != self.palette.indexer_gen {
            return Task::none();
        }
        self.palette.indexer_loading = false;
        self.palette.indexer_folders.clear();
        self.palette.indexer_files.clear();
        for item in paths {
            if item.is_dir {
                self.palette.indexer_folders.push(item.path);
            } else {
                self.palette.indexer_files.push(item.path);
            }
        }
        self.rebuild_palette_items();
        self.sync_palette_file_highlight()
    }

    fn is_action_enabled(&self, action: PaletteAction) -> bool {
        let panel = self.active_panel();
        let selected = panel.cursor_entry();
        let has_real_entry = selected.is_some_and(|e| e.kind != EntryKind::Parent);
        let has_file_entry = selected.is_some_and(|e| !e.kind.is_dir_like());
        let has_targets = !panel.operation_targets().is_empty();
        let is_local = panel.fs.local_path(&panel.cwd).is_some();

        match action {
            PaletteAction::PreviewSelected => has_file_entry,
            PaletteAction::EditSelected => has_file_entry && is_local,
            PaletteAction::CopyToOtherPanel
            | PaletteAction::MoveToOtherPanel
            | PaletteAction::DeleteSelected => has_targets,
            PaletteAction::CopyToName | PaletteAction::RenameSelected => has_real_entry,
            PaletteAction::OpenWith => has_real_entry && is_local,
            PaletteAction::Properties => has_real_entry,
            PaletteAction::OpenTerminal => is_local,
            PaletteAction::ClipboardCopy
            | PaletteAction::ClipboardCut
            | PaletteAction::ClipboardCopyPaths => has_targets,
            PaletteAction::GoUp => panel.cwd.parent().is_some(),
            PaletteAction::HistoryBack => panel.history.can_go_back(),
            PaletteAction::HistoryForward => panel.history.can_go_forward(),
            PaletteAction::CloseTab => self.panel_tabs(self.active).tabs.len() > 1,
            PaletteAction::NextTab | PaletteAction::PrevTab => {
                self.panel_tabs(self.active).tabs.len() > 1
            }
            PaletteAction::NewFile
            | PaletteAction::NewFolder
            | PaletteAction::ClipboardPaste
            | PaletteAction::NewFileFromClipboard
            | PaletteAction::SelectAll
            | PaletteAction::SelectNone
            | PaletteAction::SelectSameExtension
            | PaletteAction::ReloadActive
            | PaletteAction::SwitchPanel
            | PaletteAction::FocusCommandLine
            | PaletteAction::NewTab
            | PaletteAction::ToggleLockTab
            | PaletteAction::ToggleQuickView
            | PaletteAction::SortByName
            | PaletteAction::SortByExt
            | PaletteAction::SortBySize
            | PaletteAction::SortByDate
            | PaletteAction::SortByAttr
            | PaletteAction::OpenOptions
            | PaletteAction::OpenCommandHelp
            | PaletteAction::OpenAbout
            | PaletteAction::Quit => true,
        }
    }

    fn execute_palette_action(&mut self, action: PaletteAction) -> Task<Message> {
        match action {
            PaletteAction::PreviewSelected => self.open_preview_selected(),
            PaletteAction::EditSelected => {
                let (entry, fs) = {
                    let panel = self.active_panel();
                    (panel.cursor_entry().cloned(), Arc::clone(&panel.fs))
                };
                if let Some(entry) = entry
                    && !entry.kind.is_dir_like()
                    && let Some(local_path) = fs.local_path(&entry.path)
                {
                    let launcher = Arc::clone(&self.launcher);
                    return spawn_blocking(move || {
                        Message::LaunchFinished(launcher.edit_file(&local_path))
                    });
                }
                Task::none()
            }
            PaletteAction::NewFile => self.open_dialog(Dialog::CreateFile {
                input: String::new(),
            }),
            PaletteAction::CopyToOtherPanel => {
                let sources = self.active_panel().operation_targets();
                if sources.is_empty() {
                    return Task::none();
                }
                let dest = self.inactive_panel().cwd.to_string_lossy().into_owned();
                self.open_dialog(Dialog::Copy { sources, dest })
            }
            PaletteAction::CopyToName => {
                let entry = {
                    let panel = self.active_panel();
                    panel.cursor_entry().cloned()
                };
                if let Some(entry) = entry
                    && entry.kind != EntryKind::Parent
                {
                    return self.open_dialog(Dialog::CopyToName {
                        source: entry.path.clone(),
                        input: entry.display_file_name(),
                    });
                }
                Task::none()
            }
            PaletteAction::MoveToOtherPanel => {
                let sources = self.active_panel().operation_targets();
                if sources.is_empty() {
                    return Task::none();
                }
                let dest = self.inactive_panel().cwd.to_string_lossy().into_owned();
                self.open_dialog(Dialog::Move { sources, dest })
            }
            PaletteAction::RenameSelected => {
                let entry = {
                    let panel = self.active_panel();
                    panel.cursor_entry().cloned()
                };
                if let Some(entry) = entry
                    && entry.kind != EntryKind::Parent
                {
                    return self.open_dialog(Dialog::Rename {
                        source: entry.path.clone(),
                        input: entry.display_file_name(),
                    });
                }
                Task::none()
            }
            PaletteAction::NewFolder => self.open_dialog(Dialog::CreateDir {
                input: String::new(),
            }),
            PaletteAction::DeleteSelected => {
                let targets = self.active_panel().operation_targets();
                if targets.is_empty() {
                    return Task::none();
                }
                self.open_dialog(Dialog::Delete { targets })
            }
            PaletteAction::OpenTerminal => {
                let (cwd, fs) = {
                    let panel = self.active_panel();
                    (panel.cwd.clone(), Arc::clone(&panel.fs))
                };
                if let Some(local_cwd) = fs.local_path(&cwd) {
                    let launcher = Arc::clone(&self.launcher);
                    return spawn_blocking(move || {
                        Message::LaunchFinished(launcher.open_terminal(&local_cwd))
                    });
                }
                Task::none()
            }
            PaletteAction::OpenWith => {
                let entry = {
                    let panel = self.active_panel();
                    panel.cursor_entry().cloned()
                };
                if let Some(entry) = entry
                    && entry.kind != EntryKind::Parent
                {
                    return self.open_dialog(Dialog::OpenWith {
                        path: entry.path,
                        app: String::new(),
                    });
                }
                Task::none()
            }
            PaletteAction::Properties => {
                let entry = {
                    let panel = self.active_panel();
                    panel.cursor_entry().cloned()
                };
                if let Some(entry) = entry
                    && entry.kind != EntryKind::Parent
                {
                    return self.open_properties(self.active, entry);
                }
                Task::none()
            }
            PaletteAction::ClipboardCopy => self.handle_clipboard_copy(),
            PaletteAction::ClipboardCut => self.handle_clipboard_cut(),
            PaletteAction::ClipboardPaste => self.handle_clipboard_paste(false),
            PaletteAction::ClipboardCopyPaths => self.handle_clipboard_copy_paths(),
            PaletteAction::NewFileFromClipboard => self.handle_clipboard_paste(true),
            PaletteAction::SelectAll => {
                self.active_panel_mut().select_all();
                Task::none()
            }
            PaletteAction::SelectNone => {
                self.active_panel_mut().select_none();
                Task::none()
            }
            PaletteAction::SelectSameExtension => {
                self.active_panel_mut().select_same_extension();
                Task::none()
            }
            PaletteAction::ReloadActive => {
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
            PaletteAction::GoUp => self.go_up_active(),
            PaletteAction::HistoryBack => self.history_back(self.active),
            PaletteAction::HistoryForward => self.history_forward(self.active),
            PaletteAction::SwitchPanel => {
                self.set_active_side(self.active.toggle());
                Task::none()
            }
            PaletteAction::FocusCommandLine => self.focus_console(),
            PaletteAction::NewTab => {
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
                Task::batch([scroll_task, load_task, save_task])
            }
            PaletteAction::CloseTab => {
                let side = self.active;
                let idx = self.panel_tabs(side).active;
                if self.panel_tabs_mut(side).close(idx) {
                    let mime_task = self.on_tab_activated(side);
                    let save_task = self.persist_session();
                    let scroll_task = self.restore_tab_scroll(side);
                    return Task::batch([scroll_task, mime_task, save_task]);
                }
                Task::none()
            }
            PaletteAction::NextTab => {
                let side = self.active;
                if self.panel_tabs_mut(side).cycle_next() {
                    let mime_task = self.on_tab_activated(side);
                    let save_task = self.persist_session();
                    let scroll_task = self.restore_tab_scroll(side);
                    return Task::batch([scroll_task, mime_task, save_task]);
                }
                Task::none()
            }
            PaletteAction::PrevTab => {
                let side = self.active;
                if self.panel_tabs_mut(side).cycle_prev() {
                    let mime_task = self.on_tab_activated(side);
                    let save_task = self.persist_session();
                    let scroll_task = self.restore_tab_scroll(side);
                    return Task::batch([scroll_task, mime_task, save_task]);
                }
                Task::none()
            }
            PaletteAction::ToggleLockTab => {
                let side = self.active;
                let idx = self.panel_tabs(side).active;
                self.panel_tabs_mut(side).toggle_lock(idx);
                self.persist_session()
            }
            PaletteAction::ToggleQuickView => self.toggle_quick_view(),
            PaletteAction::SortByName => self.apply_sort_column(self.active, SortKey::Name),
            PaletteAction::SortByExt => self.apply_sort_column(self.active, SortKey::Ext),
            PaletteAction::SortBySize => self.apply_sort_column(self.active, SortKey::Size),
            PaletteAction::SortByDate => self.apply_sort_column(self.active, SortKey::Date),
            PaletteAction::SortByAttr => self.apply_sort_column(self.active, SortKey::Attr),
            PaletteAction::OpenOptions => self.open_options(),
            PaletteAction::OpenCommandHelp => self.open_command_help(),
            PaletteAction::OpenAbout => self.open_about(),
            PaletteAction::Quit => iced::exit(),
        }
    }

    fn apply_sort_column(&mut self, side: Side, key: SortKey) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        let panel = self.panel_tabs_mut(side).active_tab_mut();
        panel.set_sort(key, case_mode);
        let scroll = panel.scroll_cursor_into_view(fallback_h);
        let save = self.persist_session();
        Task::batch([scroll, save])
    }

    fn collect_folder_candidates(&self) -> Vec<(PathBuf, FolderSource, f64)> {
        let now = now_epoch_secs();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut out = Vec::new();

        // 1. Visited folders from the fasd frecency database (highest tier).
        for (key, entry) in self.palette.folder_frecency.iter() {
            let path = PathBuf::from(key);
            if seen.insert(path.clone()) {
                out.push((path, FolderSource::Visited, entry.score(now)));
            }
        }

        // 2. Seeded folders: open tabs, tab history, mounted drives, and OS user dirs (for local FS).
        let mut push_seeded = |path: PathBuf| {
            if !path.as_os_str().is_empty() && seen.insert(path.clone()) {
                out.push((path, FolderSource::Seeded, 0.0));
            }
        };

        for tab in self.left.tabs.iter().chain(&self.right.tabs) {
            push_seeded(tab.cwd.clone());
            for hist in &tab.history.entries {
                if let Some(path) = hist.local_path() {
                    push_seeded(path);
                }
            }
        }

        for drive in &self.drives.list {
            if let Some(DriveTarget::Local(root)) = &drive.target {
                push_seeded(root.clone());
            }
        }

        let active_is_local = {
            let panel = self.active_panel();
            panel.fs.local_path(&panel.cwd).is_some()
        };
        if active_is_local {
            for special in [
                dirs::home_dir(),
                dirs::desktop_dir(),
                dirs::document_dir(),
                dirs::download_dir(),
                dirs::picture_dir(),
                dirs::audio_dir(),
                dirs::video_dir(),
            ]
            .into_iter()
            .flatten()
            {
                push_seeded(special);
            }
        }

        // 3. Async OS indexer results (lowest tier, never duplicates visited/seeded).
        for path in &self.palette.indexer_folders {
            if seen.insert(path.clone()) {
                out.push((path.clone(), FolderSource::Indexer, 0.0));
            }
        }

        out
    }

    fn collect_file_candidates(&self) -> Vec<(PathBuf, FileSource, f64)> {
        let now = now_epoch_secs();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut out = Vec::new();

        // 1. Opened files from the fasd frecency database (highest tier).
        for (key, entry) in self.palette.file_frecency.iter() {
            let path = PathBuf::from(key);
            if seen.insert(path.clone()) {
                out.push((path, FileSource::Opened, entry.score(now)));
            }
        }

        // 2. Seen files: currently open tabs across both panels + in-memory LRU cache.
        for tab in self.left.tabs.iter().chain(&self.right.tabs) {
            for entry in tab.visible_entries() {
                if !entry.kind.is_dir_like() && seen.insert(entry.path.clone()) {
                    out.push((entry.path.clone(), FileSource::Seen, 0.0));
                }
            }
        }
        for path in &self.palette.seen_files {
            if seen.insert(path.clone()) {
                out.push((path.clone(), FileSource::Seen, 0.0));
            }
        }

        // 3. Async OS indexer file results (lowest tier).
        for path in &self.palette.indexer_files {
            if seen.insert(path.clone()) {
                out.push((path.clone(), FileSource::Indexer, 0.0));
            }
        }

        out
    }

    pub(super) fn rebuild_palette_items(&mut self) {
        let query = self.palette.query.trim();
        let query_empty = query.is_empty();
        let now = now_epoch_secs();

        let include_folders = matches!(
            self.palette.category,
            PaletteCategory::All | PaletteCategory::Folders
        );
        let include_files = matches!(
            self.palette.category,
            PaletteCategory::All | PaletteCategory::Files
        );
        let include_actions = matches!(
            self.palette.category,
            PaletteCategory::All | PaletteCategory::Actions
        );

        let mut ranked: Vec<((u8, f64), usize, PaletteEntry)> = Vec::new();

        let split_match_indices = |parent_text: &str, indices: Vec<usize>| {
            let parent_len = parent_text.chars().count();
            let name_start = if parent_len == 0 {
                0
            } else if parent_text.ends_with(['/', '\\']) {
                parent_len
            } else {
                parent_len + 1
            };
            let mut parent_match_indices = Vec::new();
            let mut name_match_indices = Vec::new();
            for idx in indices {
                if idx < parent_len {
                    parent_match_indices.push(idx);
                } else if idx >= name_start {
                    name_match_indices.push(idx - name_start);
                }
            }
            (name_match_indices, parent_match_indices)
        };

        if include_folders {
            let candidates = self.collect_folder_candidates();
            for (ord, (path, source, frecency)) in candidates.into_iter().enumerate() {
                let path_str = path.to_string_lossy();
                let Some(m) = fuzzy_match(query, &path_str) else {
                    continue;
                };
                let (tier, score) = folder_rank_key(source, m.score, frecency, query_empty);
                let (display_name, parent_text) = split_folder_display(&path);
                let (name_match_indices, parent_match_indices) =
                    split_match_indices(&parent_text, m.indices);
                ranked.push((
                    (tier, score),
                    ord,
                    PaletteEntry::Folder {
                        path,
                        display_name,
                        parent_text,
                        name_match_indices,
                        parent_match_indices,
                        source,
                        score,
                    },
                ));
            }
        }

        if include_files {
            let candidates = self.collect_file_candidates();
            for (ord, (path, source, frecency)) in candidates.into_iter().enumerate() {
                let path_str = path.to_string_lossy();
                let Some(m) = fuzzy_match(query, &path_str) else {
                    continue;
                };
                let (tier, score) = file_rank_key(source, m.score, frecency, query_empty);
                let (display_name, parent_text) = split_folder_display(&path);
                let (name_match_indices, parent_match_indices) =
                    split_match_indices(&parent_text, m.indices);
                ranked.push((
                    (tier, score),
                    5_000 + ord,
                    PaletteEntry::File {
                        path,
                        display_name,
                        parent_text,
                        name_match_indices,
                        parent_match_indices,
                        source,
                        score,
                    },
                ));
            }
        }

        if include_actions {
            for (ord, &action) in PaletteAction::ALL.iter().enumerate() {
                let search_haystack = format!("{} {}", action.group(), action.title());
                let Some(m) = fuzzy_match(query, &search_haystack) else {
                    continue;
                };
                let enabled = self.is_action_enabled(action);
                let frecency = self.palette.action_frecency.score(action.id(), now);
                let score = combined_score(m.score, frecency, query_empty);
                let group_len = action.group().chars().count();
                let mut group_match_indices = Vec::new();
                let mut title_match_indices = Vec::new();
                for idx in m.indices {
                    if idx < group_len {
                        group_match_indices.push(idx);
                    } else if idx > group_len {
                        title_match_indices.push(idx - group_len - 1);
                    }
                }
                // Actions share the top tier (2) with visited folders so they interleave naturally
                // in `All` mode while staying above OS indexer hits (tier 0).
                ranked.push((
                    (2, score),
                    10_000 + ord,
                    PaletteEntry::Action {
                        action,
                        enabled,
                        group_match_indices,
                        title_match_indices,
                        score,
                    },
                ));
            }
        }

        ranked.sort_by(|a, b| {
            b.0.0
                .cmp(&a.0.0)
                .then_with(|| b.0.1.total_cmp(&a.0.1))
                .then_with(|| a.1.cmp(&b.1))
        });

        self.palette.items = ranked
            .into_iter()
            .take(MAX_DISPLAY_RESULTS)
            .map(|(_, _, entry)| entry)
            .collect();

        self.palette.snap_cursor_to_enabled();
    }
}
