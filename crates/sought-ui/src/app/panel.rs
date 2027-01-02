use super::directory::{DirectoryLoad, ListingStatus};
use super::message::{LoadMode, Message};
use crate::ui::panel::ROW_HEIGHT;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::Id;
use iced::Task;
use sought_config::{PanelSession, QuickFilterCase, SavedLocation, TabHistorySession, TabSortSession};
use sought_fs::{
    compare_entries, CompiledFilter, EntryKind, FileEntry, FileSystem, SortKey, SortOrder,
    SortSpec,
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);
const SCROLL_LOOKAHEAD_ROWS: f32 = 3.0;
pub const MAX_TAB_HISTORY: usize = 50;

/// Per-tab back/forward directory navigation history.
/// Maintains the invariant `entries.len() >= 1` and `index < entries.len()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirHistory {
    pub entries: Vec<SavedLocation>,
    pub index: usize,
}

impl DirHistory {
    pub fn new(initial: PathBuf) -> Self {
        Self {
            entries: vec![initial.into()],
            index: 0,
        }
    }

    pub fn from_session(saved: Option<&TabHistorySession>, cwd: &Path) -> Self {
        Self::from_saved_location(saved, SavedLocation::local(cwd))
    }

    fn from_saved_location(saved: Option<&TabHistorySession>, location: SavedLocation) -> Self {
        if let Some(saved) = saved
            && !saved.entries.is_empty()
        {
            let mut entries = saved.entries.clone();
            let mut index = saved.index.min(entries.len() - 1);
            if entries[index] != location {
                return Self { entries: vec![location], index: 0 };
            }
            if entries.len() > MAX_TAB_HISTORY {
                let overflow = entries.len() - MAX_TAB_HISTORY;
                if index >= overflow {
                    entries.drain(0..overflow);
                    index -= overflow;
                } else {
                    entries.truncate(MAX_TAB_HISTORY);
                }
            }
            return Self { entries, index };
        }
        Self { entries: vec![location], index: 0 }
    }

    pub fn push(&mut self, path: PathBuf) {
        self.push_saved(path.into());
    }

    fn push_saved(&mut self, path: SavedLocation) {
        if self.entries.get(self.index) == Some(&path) {
            return;
        }
        self.entries.truncate(self.index + 1);
        self.entries.push(path);
        if self.entries.len() > MAX_TAB_HISTORY {
            let overflow = self.entries.len() - MAX_TAB_HISTORY;
            self.entries.drain(0..overflow);
        }
        self.index = self.entries.len() - 1;
    }

    pub(super) fn saved_entry(&self, idx: usize) -> Option<&SavedLocation> {
        self.entries.get(idx).filter(|entry| !matches!(entry, SavedLocation::Unavailable(_)))
    }

    pub(super) fn saved_back(&self) -> Option<usize> {
        (0..self.index).rev().find(|&index| self.saved_entry(index).is_some())
    }

    pub(super) fn saved_forward(&self) -> Option<usize> {
        (self.index + 1..self.entries.len()).find(|&index| self.saved_entry(index).is_some())
    }

    pub fn can_go_back(&self) -> bool {
        self.saved_back().is_some()
    }

    pub fn can_go_forward(&self) -> bool {
        self.saved_forward().is_some()
    }

    pub fn back_by(&self, steps: usize) -> Option<(usize, PathBuf)> {
        if steps == 0 || steps > self.index {
            return None;
        }
        let idx = self.index - steps;
        self.entry_target(idx).map(|path| (idx, path))
    }

    pub fn back_target(&self) -> Option<(usize, PathBuf)> {
        (0..self.index).rev().find_map(|idx| self.entry_target(idx).map(|path| (idx, path)))
    }

    pub fn forward_target(&self) -> Option<(usize, PathBuf)> {
        ((self.index + 1)..self.entries.len())
            .find_map(|idx| self.entry_target(idx).map(|path| (idx, path)))
    }

    pub fn entry_target(&self, idx: usize) -> Option<PathBuf> {
        self.entries.get(idx).and_then(SavedLocation::local_path)
    }

    pub fn jump_to(&mut self, idx: usize, expected: &Path) {
        if self.entry_target(idx).as_deref() == Some(expected) {
            self.index = idx;
        } else {
            self.push(expected.to_path_buf());
        }
    }

    pub fn to_session(&self) -> TabHistorySession {
        TabHistorySession {
            entries: self.entries.clone(),
            index: self.index,
        }
    }
}

fn next_tab_id() -> u64 {
    NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, PartialEq, Eq)]
enum CategoryKey {
    Parent,
    Group {
        is_file: bool,
        bucket: CategoryBucket,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum CategoryBucket {
    NameChar(String),
    Ext(String),
    SizeClass(u8),
    Date(String),
    Attr(String),
}

fn entry_category(entry: &FileEntry, sort_key: SortKey) -> CategoryKey {
    if entry.kind == EntryKind::Parent {
        return CategoryKey::Parent;
    }
    let is_file = !entry.kind.is_dir_like();
    let bucket = match sort_key {
        SortKey::Name => {
            let first = entry
                .name
                .chars()
                .next()
                .map(|c| c.to_lowercase().to_string())
                .unwrap_or_default();
            CategoryBucket::NameChar(first)
        }
        SortKey::Ext => CategoryBucket::Ext(entry.ext.to_lowercase()),
        SortKey::Size => {
            let class = match entry.size_bytes {
                None => 0,
                Some(0) => 1,
                Some(b) if b < 1024 => 2,
                Some(b) if b < 1024 * 1024 => 3,
                Some(b) if b < 1024 * 1024 * 1024 => 4,
                Some(b) if b < 1024 * 1024 * 1024 * 1024 => 5,
                Some(_) => 6,
            };
            CategoryBucket::SizeClass(class)
        }
        SortKey::Date => CategoryBucket::Date(entry.date_text.clone()),
        SortKey::Attr => CategoryBucket::Attr(entry.attr_text.clone()),
    };
    CategoryKey::Group { is_file, bucket }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LastPageMove {
    to: usize,
    step: usize,
    down: bool,
}

/// A sorted directory listing and its lookup table, prepared together on the load worker.
#[derive(Debug, Clone)]
pub struct LoadedDirectory {
    entries: Vec<Arc<FileEntry>>,
    indices_by_path: HashMap<PathBuf, usize>,
}

impl From<Vec<FileEntry>> for LoadedDirectory {
    fn from(entries: Vec<FileEntry>) -> Self {
        Self::new(entries.into_iter().map(Arc::new).collect())
    }
}

impl LoadedDirectory {
    pub(super) fn new(entries: Vec<Arc<FileEntry>>) -> Self {
        let indices_by_path = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.path.clone(), index))
            .collect();
        Self {
            entries,
            indices_by_path,
        }
    }

    pub(super) fn add_parent_if_missing(&mut self, root: &Path) {
        if self.entries.first().is_none_or(|entry| entry.kind != EntryKind::Parent) {
            let path = root.join("..");
            self.entries.insert(0, Arc::new(FileEntry::parent(path.clone())));
            self.indices_by_path.values_mut().for_each(|index| *index += 1);
            self.indices_by_path.insert(path, 0);
        }
    }

}

#[derive(Default)]
pub(super) struct PanelIconWork {
    pub cancel: Arc<AtomicBool>,
    pub in_flight: bool,
    pub checked_viewport: Option<Range<usize>>,
    pub sniffed_paths: HashSet<PathBuf>,
}

/// Active mode for the panel's quick search/filter bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuickFilterMode {
    /// Jump cursor to matching entries without hiding non-matches (Total Commander style).
    #[default]
    Search,
    /// Hide non-matching entries in the active panel.
    Filter,
}

impl QuickFilterMode {
    pub fn from_hide_non_matching(hide: bool) -> Self {
        if hide {
            Self::Filter
        } else {
            Self::Search
        }
    }

    pub fn is_filter(self) -> bool {
        matches!(self, Self::Filter)
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Search => Self::Filter,
            Self::Filter => Self::Search,
        }
    }
}

pub struct PanelState {
    pub id: u64,
    pub fs: Arc<dyn FileSystem>,
    pub cwd: PathBuf,
    pub prev_cwd: Option<PathBuf>,
    unavailable_location: Option<SavedLocation>,
    pub history: DirHistory,
    pub(crate) navigation: super::navigation::TabNavigation,
    all_entries: Vec<Arc<FileEntry>>,
    indices_by_path: HashMap<PathBuf, usize>,
    visible_indices: Vec<usize>,
    pub filter: String,
    pub filter_active: bool,
    pub filter_mode: QuickFilterMode,
    pub filter_regex: bool,
    pub filter_case_mode: QuickFilterCase,
    pub filter_regex_error: Option<String>,
    pub search_matches: Vec<usize>,
    pub cursor: usize,
    pub marked: HashSet<PathBuf>,
    pub sort: SortSpec,
    pub error: Option<String>,
    pub loading: bool,
    pub locked: bool,
    pub(crate) generation: u64,
    pub(crate) nav_generation: u64,
    pub(super) icon_work: PanelIconWork,
    pub(super) elevated_read_roots: Vec<PathBuf>,
    pub(super) protected_listing: bool,
    pub(super) stale: bool,
    pub listing_status: ListingStatus,
    pub(super) listing_revision: u64,
    pub(super) directory_load: Option<DirectoryLoad>,
    pub(crate) cached_breadcrumbs: Vec<(String, PathBuf)>,
    pub(super) cached_filtered_count: usize,
    pub(super) cached_total_count: usize,
    pub scroll_id: Id,
    pub(crate) scroll_y: f32,
    pub(crate) viewport_height: f32,
    pub row_height: f32,
    last_page_move: Option<LastPageMove>,
}

impl PanelState {
    pub(super) fn has_unavailable_location(&self) -> bool {
        self.unavailable_location.is_some()
    }

    fn new_empty(fs: Arc<dyn FileSystem>, initial_path: PathBuf, scroll_id: &'static str) -> Self {
        let cached_breadcrumbs = fs.breadcrumbs(&initial_path);
        let history = DirHistory::new(initial_path.clone());
        Self {
            id: next_tab_id(),
            fs,
            cwd: initial_path,
            prev_cwd: None,
            unavailable_location: None,
            history,
            navigation: Default::default(),
            all_entries: Vec::new(),
            indices_by_path: HashMap::new(),
            visible_indices: Vec::new(),
            filter: String::new(),
            filter_active: false,
            filter_mode: QuickFilterMode::default(),
            filter_regex: false,
            filter_case_mode: QuickFilterCase::default(),
            filter_regex_error: None,
            search_matches: Vec::new(),
            cursor: 0,
            marked: HashSet::new(),
            sort: SortSpec::default(),
            error: None,
            loading: false,
            locked: false,
            generation: 0,
            nav_generation: 0,
            icon_work: PanelIconWork::default(),
            elevated_read_roots: Vec::new(),
            protected_listing: false,
            stale: false,
            listing_status: ListingStatus::Incomplete,
            listing_revision: 0,
            directory_load: None,
            cached_breadcrumbs,
            cached_filtered_count: 0,
            cached_total_count: 0,
            scroll_id: Id::new(scroll_id),
            scroll_y: 0.0,
            viewport_height: 0.0,
            row_height: ROW_HEIGHT,
            last_page_move: None,
        }
    }

    fn duplicate_from(other: &Self, scroll_id: &'static str) -> Self {
        let protected = other.protected_listing;
        let mut duplicate = Self {
            id: next_tab_id(),
            fs: Arc::clone(&other.fs),
            cwd: other.cwd.clone(),
            prev_cwd: other.prev_cwd.clone(),
            unavailable_location: other.unavailable_location.clone(),
            history: other.history.clone(),
            navigation: other.navigation.duplicate(),
            all_entries: other.all_entries.clone(),
            indices_by_path: other.indices_by_path.clone(),
            visible_indices: (0..other.all_entries.len()).collect(),
            filter: String::new(),
            filter_active: false,
            filter_mode: QuickFilterMode::default(),
            filter_regex: false,
            filter_case_mode: QuickFilterCase::default(),
            filter_regex_error: None,
            search_matches: Vec::new(),
            cursor: 0,
            marked: HashSet::new(),
            sort: other.sort,
            error: None,
            loading: false,
            locked: false,
            generation: 0,
            nav_generation: 0,
            icon_work: PanelIconWork {
                sniffed_paths: other.icon_work.sniffed_paths.clone(),
                ..PanelIconWork::default()
            },
            elevated_read_roots: Vec::new(),
            protected_listing: false,
            stale: false,
            listing_status: if other.listing_status == ListingStatus::Partial {
                ListingStatus::Incomplete
            } else {
                other.listing_status
            },
            listing_revision: 0,
            directory_load: None,
            cached_breadcrumbs: other.cached_breadcrumbs.clone(),
            cached_filtered_count: other.cached_total_count,
            cached_total_count: other.cached_total_count,
            scroll_id: Id::new(scroll_id),
            scroll_y: 0.0,
            viewport_height: other.viewport_height,
            row_height: other.row_height,
            last_page_move: None,
        };
        if protected {
            duplicate.clear_protected_listing();
            duplicate.listing_status = ListingStatus::Unavailable;
        }
        duplicate
    }

    /// Persist the current location, including unresolved or mounted layers.
    pub fn saved_location(&self) -> SavedLocation {
        self.navigation.current.as_ref().map(|location| location.saved.clone())
            .or_else(|| self.unavailable_location.clone())
            .unwrap_or_else(|| SavedLocation::local(&self.cwd))
    }

    pub(super) fn select_by_path(&mut self, path: &Path) -> bool {
        if let Some(index) = self.indices_by_path.get(path)
            && let Ok(row) = self.visible_indices.binary_search(index)
        {
            self.cursor = row;
            return true;
        }
        false
    }

    /// Number of currently visible (filtered) entries in this panel.
    pub fn entry_count(&self) -> usize {
        self.visible_indices.len()
    }

    /// Returns `true` if there are no visible entries in this panel.
    pub fn is_empty(&self) -> bool {
        self.visible_indices.is_empty()
    }

    /// Returns the visible entry at `idx`, if in bounds.
    pub fn entry(&self, idx: usize) -> Option<&FileEntry> {
        self.visible_indices
            .get(idx)
            .and_then(|&all_idx| self.all_entries.get(all_idx))
            .map(Arc::as_ref)
    }

    /// Returns the entry currently under the cursor, if any.
    pub fn cursor_entry(&self) -> Option<&FileEntry> {
        self.entry(self.cursor)
    }

    /// Iterator over all currently visible entries in display order.
    pub fn visible_entries(
        &self,
    ) -> impl ExactSizeIterator<Item = &FileEntry> + DoubleEndedIterator + '_ {
        self.visible_indices
            .iter()
            .map(|&all_idx| self.all_entries[all_idx].as_ref())
    }

    pub(crate) fn viewport_rows(&self, fallback_height: f32) -> Range<usize> {
        let row_height = self.row_height.max(1.0);
        let height = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            fallback_height
        };
        let row_count = (height / row_height).ceil().max(1.0) as usize;
        let first = ((self.scroll_y / row_height).floor().max(0.0) as usize)
            .min(self.entry_count().saturating_sub(row_count));
        let end = first
            .saturating_add(row_count)
            .saturating_add(1)
            .min(self.entry_count());
        first..end
    }

    pub(super) fn resize_viewport(&mut self, height: f32) -> Task<Message> {
        self.viewport_height = height;
        let content_height = self.entry_count() as f32 * self.row_height;
        let max_scroll = (content_height - height).max(0.0);
        if self.scroll_y <= max_scroll {
            return Task::none();
        }

        self.scroll_y = max_scroll;
        operation::scroll_to(
            self.scroll_id.clone(),
            AbsoluteOffset {
                x: 0.0,
                y: max_scroll,
            },
        )
    }

    fn refresh_counts(&mut self) {
        self.cached_total_count = self
            .all_entries
            .iter()
            .filter(|e| e.kind != EntryKind::Parent)
            .count();
        self.cached_filtered_count = if self.filter.is_empty() {
            self.cached_total_count
        } else {
            self.visible_entries()
                .filter(|e| e.kind != EntryKind::Parent)
                .count()
        };
    }

    fn cancel_background_mime(&self) {
        self.icon_work.cancel.store(true, Ordering::Relaxed);
    }

    pub(super) fn begin_load(&mut self) -> u64 {
        self.directory_load = None;
        self.navigation.pending = None;
        self.cancel_background_mime();
        self.icon_work = PanelIconWork {
            sniffed_paths: std::mem::take(&mut self.icon_work.sniffed_paths),
            ..PanelIconWork::default()
        };
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    pub(super) fn clear_protected_listing(&mut self) {
        self.protected_listing = false;
        self.generation = self.generation.wrapping_add(1);
        self.nav_generation = self.nav_generation.wrapping_add(1);
        self.listing_revision = self.listing_revision.wrapping_add(1);
        self.cancel_background_mime();
        self.icon_work = PanelIconWork::default();
        self.all_entries.clear();
        self.indices_by_path.clear();
        self.visible_indices.clear();
        self.search_matches.clear();
        self.marked.clear();
        self.cursor = 0;
        self.refresh_counts();
    }

    pub(super) fn cancel_directory_load(&mut self) {
        let listing = self.directory_load.take().is_some();
        let resolving = self.navigation.pending.take().is_some();
        if listing || resolving {
            self.stop_directory_work();
        }
    }

    pub(super) fn invalidate_directory_load(&mut self) {
        if let Some(load) = &mut self.directory_load {
            load.invalidate();
            self.stop_directory_work();
        }
    }

    fn stop_directory_work(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.cancel_background_mime();
        self.icon_work.in_flight = false;
        self.icon_work.checked_viewport = None;
        self.loading = false;
    }

    pub(super) fn has_listed_rows(&self) -> bool {
        !self.all_entries.is_empty()
    }

    /// The top visible row and sub-row offset survive insertions above the viewport.
    pub(super) fn scroll_anchor(&self) -> Option<(PathBuf, f32)> {
        let height = self.row_height.max(1.0);
        let row = (self.scroll_y / height) as usize;
        self.entry(row).map(|entry| (entry.path.clone(), self.scroll_y % height))
    }

    pub(super) fn restore_scroll_anchor(
        &mut self,
        anchor: Option<(PathBuf, f32)>,
        fallback_height: f32,
    ) -> Task<Message> {
        let height = self.row_height.max(1.0);
        let viewport = if self.viewport_height > 0.0 { self.viewport_height } else { fallback_height };
        let maximum = (self.visible_indices.len() as f32 * height - viewport).max(0.0);
        let y = anchor
            .and_then(|(path, offset)| {
                let index = self.indices_by_path.get(&path)?;
                let row = self.visible_indices.binary_search(index).ok()?;
                Some(row as f32 * height + offset)
            })
            .unwrap_or(self.scroll_y)
            .clamp(0.0, maximum);
        if (self.scroll_y - y).abs() < 0.5 {
            return Task::none();
        }
        self.scroll_y = y;
        operation::scroll_to(self.scroll_id.clone(), AbsoluteOffset { x: 0.0, y })
    }

    pub(super) fn apply_loaded(
        &mut self,
        target: PathBuf,
        listing: LoadedDirectory,
        mode: LoadMode,
        case_mode: QuickFilterCase,
        complete: bool,
    ) {
        let leaving_unavailable = self.unavailable_location.take().is_some();
        self.listing_revision = self.listing_revision.wrapping_add(1);
        self.stale = false;
        self.last_page_move = None;
        self.icon_work.checked_viewport = None;
        let LoadedDirectory {
            mut entries,
            indices_by_path,
        } = listing;
        match mode {
            LoadMode::Navigate => {
                self.error = None;
                if self.cwd != target && !leaving_unavailable {
                    self.prev_cwd = Some(self.cwd.clone());
                }
                self.cwd = target;
                self.history.push_saved(self.saved_location());
                self.cached_breadcrumbs = self.fs.breadcrumbs(&self.cwd);
                self.icon_work.sniffed_paths.clear();
                self.visible_indices = (0..entries.len()).collect();
                self.all_entries = entries;
                self.indices_by_path = indices_by_path;
                self.reset_filter_state();
                self.cursor = 0;
                self.marked.clear();
                self.refresh_counts();
            }
            LoadMode::GoUp { select_name } => {
                self.error = None;
                if self.cwd != target && !leaving_unavailable {
                    self.prev_cwd = Some(self.cwd.clone());
                }
                self.cwd = target;
                self.history.push_saved(self.saved_location());
                self.cached_breadcrumbs = self.fs.breadcrumbs(&self.cwd);
                self.icon_work.sniffed_paths.clear();
                self.visible_indices = (0..entries.len()).collect();
                self.all_entries = entries;
                self.indices_by_path = indices_by_path;
                self.reset_filter_state();
                self.marked.clear();
                self.cursor = select_name
                    .and_then(|name| {
                        self.visible_entries()
                            .position(|e| e.display_file_name() == name)
                    })
                    .unwrap_or(0);
                self.refresh_counts();
            }
            LoadMode::History { index } => {
                self.error = None;
                if self.cwd != target && !leaving_unavailable {
                    self.prev_cwd = Some(self.cwd.clone());
                }
                self.cwd = target;
                let saved = self.saved_location();
                if self.history.saved_entry(index) == Some(&saved) {
                    self.history.index = index;
                } else {
                    self.history.push_saved(saved);
                }
                self.cached_breadcrumbs = self.fs.breadcrumbs(&self.cwd);
                self.icon_work.sniffed_paths.clear();
                self.visible_indices = (0..entries.len()).collect();
                self.all_entries = entries;
                self.indices_by_path = indices_by_path;
                self.reset_filter_state();
                self.cursor = 0;
                self.marked.clear();
                self.refresh_counts();
            }
            LoadMode::Reload {
                select_name,
                preserve_error,
                ..
            } => {
                if !preserve_error {
                    self.error = None;
                }
                let previous_path = self.cursor_entry().map(|entry| entry.path.clone());
                let mut unchanged_sniffed = HashSet::new();
                for entry in &mut entries {
                    if let Some(&index) = self.indices_by_path.get(&entry.path) {
                        let previous = &self.all_entries[index];
                        if previous.size_bytes == entry.size_bytes
                            && previous.modified == entry.modified
                        {
                            if entry.mime_type.is_none()
                                && let Some(mime) = &previous.mime_type
                            {
                                Arc::make_mut(entry).mime_type = Some(mime.clone());
                            }
                            if let Some(path) = self.icon_work.sniffed_paths.take(&entry.path) {
                                unchanged_sniffed.insert(path);
                            }
                        }
                    }
                }
                if complete {
                    self.marked.retain(|path| indices_by_path.contains_key(path));
                }
                self.icon_work.sniffed_paths = unchanged_sniffed;
                self.all_entries = entries;
                self.indices_by_path = indices_by_path;
                self.visible_indices = (0..self.all_entries.len()).collect();
                self.search_matches.clear();
                self.cursor = previous_path
                    .as_ref()
                    .and_then(|path| self.indices_by_path.get(path))
                    .copied()
                    .unwrap_or(0);
                self.rebuild_filter(case_mode, previous_path.as_deref());
                if self.filter_regex_error.is_some() {
                    self.refresh_counts();
                }
                if let Some(name) = select_name {
                    self.select_by_name(&name);
                }
            }
        }
    }

    pub(super) fn mark_sniffed(&mut self, paths: Vec<PathBuf>) {
        self.icon_work.sniffed_paths.extend(paths);
    }

    /// Apply only the entries present in the batch, including files hidden by the current filter.
    pub(super) fn apply_mime_updates(&mut self, updates: Vec<(PathBuf, String)>) {
        for (path, mime) in updates {
            if let Some(&index) = self.indices_by_path.get(&path) {
                Arc::make_mut(&mut self.all_entries[index]).mime_type = Some(mime);
            }
        }
    }

    pub(super) fn resort_entries(&mut self, case_mode: QuickFilterCase) {
        let previous_path = self.cursor_entry().map(|entry| entry.path.clone());
        self.all_entries.sort_by(|a, b| compare_entries(a, b, self.sort));
        for (index, entry) in self.all_entries.iter().enumerate() {
            *self
                .indices_by_path
                .get_mut(&entry.path)
                .expect("entry is indexed") = index;
        }
        self.rebuild_filter(case_mode, previous_path.as_deref());
    }

    pub(super) fn change_sort(&mut self, key: SortKey) {
        if self.sort.key == key {
            self.sort.order = self.sort.order.toggle();
        } else {
            self.sort.key = key;
            self.sort.order = SortOrder::Asc;
        }
    }

    pub(super) fn entries_for_sort(&self, threshold: usize) -> Option<Vec<Arc<FileEntry>>> {
        (self.all_entries.len() > threshold).then(|| self.all_entries.clone())
    }

    #[cfg(test)]
    fn set_sort(&mut self, key: SortKey, case_mode: QuickFilterCase) {
        self.change_sort(key);
        self.resort_entries(case_mode);
    }

    pub(super) fn set_sort_ignore_leading_dot(
        &mut self,
        ignore: bool,
        case_mode: QuickFilterCase,
    ) {
        self.sort.ignore_leading_dot = ignore;
        self.resort_entries(case_mode);
    }

    fn reset_filter_state(&mut self) {
        self.filter.clear();
        self.filter_active = false;
        self.filter_regex = false;
        self.filter_regex_error = None;
        self.search_matches.clear();
    }

    pub fn open_filter(
        &mut self,
        mode: QuickFilterMode,
        case_mode: QuickFilterCase,
        initial_query: String,
    ) {
        self.filter_active = true;
        self.filter_mode = mode;
        self.filter_regex = false;
        self.filter_case_mode = case_mode;
        self.filter_regex_error = None;
        self.filter = initial_query;
        self.apply_filter(case_mode);
    }

    pub fn apply_filter(&mut self, default_case_mode: QuickFilterCase) {
        let previous_path = self.cursor_entry().map(|entry| entry.path.clone());
        self.rebuild_filter(default_case_mode, previous_path.as_deref());
    }

    fn rebuild_filter(&mut self, default_case_mode: QuickFilterCase, previous_path: Option<&Path>) {
        let case_mode = if self.filter_active {
            self.filter_case_mode
        } else {
            default_case_mode
        };
        if self.filter.is_empty() {
            self.icon_work.checked_viewport = None;
            self.filter_regex_error = None;
            self.search_matches.clear();
            self.visible_indices = (0..self.all_entries.len()).collect();
            self.cursor = previous_path
                .and_then(|path| self.indices_by_path.get(path))
                .and_then(|index| self.visible_indices.binary_search(index).ok())
                .unwrap_or(0);
            self.refresh_counts();
            return;
        }

        let case_sensitive = case_mode.is_case_sensitive(&self.filter);
        let compiled = if self.filter_regex {
            match CompiledFilter::new_regex(&self.filter, case_sensitive) {
                Ok(c) => {
                    self.filter_regex_error = None;
                    c
                }
                Err(err) => {
                    self.filter_regex_error = Some(err);
                    return;
                }
            }
        } else {
            self.filter_regex_error = None;
            CompiledFilter::new(&self.filter, case_sensitive)
        };

        self.icon_work.checked_viewport = None;
        let entry_matches = |e: &FileEntry| {
            compiled.matches_chars(
                e.name
                    .chars()
                    .chain((!e.ext.is_empty()).then_some('.'))
                    .chain(e.ext.chars()),
            )
        };

        match self.filter_mode {
            QuickFilterMode::Filter => {
                self.search_matches.clear();
                self.visible_indices = self
                    .all_entries
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, e)| {
                        let matched = e.kind == EntryKind::Parent || entry_matches(e);
                        matched.then_some(idx)
                    })
                    .collect();
                self.cursor = previous_path
                    .and_then(|path| self.indices_by_path.get(path))
                    .and_then(|index| self.visible_indices.binary_search(index).ok())
                    .unwrap_or(0);
                if self
                    .cursor_entry()
                    .is_some_and(|e| e.kind == EntryKind::Parent)
                    && self.visible_indices.len() > 1
                {
                    self.cursor += 1;
                }
            }
            QuickFilterMode::Search => {
                self.visible_indices = (0..self.all_entries.len()).collect();
                self.search_matches = self
                    .all_entries
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, e)| {
                        (e.kind != EntryKind::Parent && entry_matches(e)).then_some(idx)
                    })
                    .collect();
                self.cursor = previous_path
                    .and_then(|path| self.indices_by_path.get(path))
                    .copied()
                    .unwrap_or(0)
                    .min(self.visible_indices.len().saturating_sub(1));
                if !self.search_matches.is_empty() && !self.is_search_match(self.cursor) {
                    self.cursor = self.search_matches[0];
                }
            }
        }
        self.refresh_counts();
    }

    pub fn set_filter(&mut self, query: String, case_mode: QuickFilterCase) {
        self.filter = query;
        self.apply_filter(case_mode);
    }

    pub fn is_search_match(&self, idx: usize) -> bool {
        self.search_matches.binary_search(&idx).is_ok()
    }

    pub fn next_search_match(&mut self) -> bool {
        if self.search_matches.is_empty() {
            return false;
        }
        let next = self
            .search_matches
            .iter()
            .copied()
            .find(|&idx| idx > self.cursor)
            .unwrap_or(self.search_matches[0]);
        if next != self.cursor {
            self.cursor = next;
            true
        } else {
            false
        }
    }

    pub fn prev_search_match(&mut self) -> bool {
        if self.search_matches.is_empty() {
            return false;
        }
        let prev = self
            .search_matches
            .iter()
            .rev()
            .copied()
            .find(|&idx| idx < self.cursor)
            .unwrap_or(*self.search_matches.last().unwrap());
        if prev != self.cursor {
            self.cursor = prev;
            true
        } else {
            false
        }
    }

    pub fn first_search_match(&mut self) -> bool {
        let Some(&first) = self.search_matches.first() else {
            return false;
        };
        if first != self.cursor {
            self.cursor = first;
            true
        } else {
            false
        }
    }

    pub fn last_search_match(&mut self) -> bool {
        let Some(&last) = self.search_matches.last() else {
            return false;
        };
        if last != self.cursor {
            self.cursor = last;
            true
        } else {
            false
        }
    }

    pub fn page_up_search_match(&mut self, fallback_view_h: f32) -> bool {
        if self.search_matches.is_empty() {
            return false;
        }
        let (step, _) = self.effective_page_step(fallback_view_h, false);
        let target = self.cursor.saturating_sub(step);
        let mut next = self
            .search_matches
            .iter()
            .rev()
            .copied()
            .find(|&idx| idx <= target)
            .unwrap_or(self.search_matches[0]);
        if next >= self.cursor
            && let Some(&prev) = self
                .search_matches
                .iter()
                .rev()
                .find(|&&idx| idx < self.cursor)
        {
            next = prev;
        }
        if next != self.cursor {
            self.cursor = next;
            true
        } else {
            false
        }
    }

    pub fn page_down_search_match(&mut self, fallback_view_h: f32) -> bool {
        if self.search_matches.is_empty() {
            return false;
        }
        let (step, _) = self.effective_page_step(fallback_view_h, true);
        let target = self.cursor.saturating_add(step);
        let mut next = self
            .search_matches
            .iter()
            .copied()
            .find(|&idx| idx >= target)
            .unwrap_or(*self.search_matches.last().unwrap());
        if next <= self.cursor
            && let Some(&after) = self.search_matches.iter().find(|&&idx| idx > self.cursor)
        {
            next = after;
        }
        if next != self.cursor {
            self.cursor = next;
            true
        } else {
            false
        }
    }

    pub fn next_category_search_match(&mut self) -> bool {
        let Some(cur_entry) = self.cursor_entry() else {
            return false;
        };
        let cur_cat = entry_category(cur_entry, self.sort.key);
        for &idx in &self.search_matches {
            if idx > self.cursor
                && entry_category(&self.all_entries[idx], self.sort.key) != cur_cat
            {
                self.cursor = idx;
                return true;
            }
        }
        false
    }

    pub fn prev_category_search_match(&mut self) -> bool {
        let Some(cur_entry) = self.cursor_entry() else {
            return false;
        };
        let cur_cat = entry_category(cur_entry, self.sort.key);
        let Some(end_pos) = self.search_matches.iter().rposition(|&idx| {
            idx < self.cursor && entry_category(&self.all_entries[idx], self.sort.key) != cur_cat
        }) else {
            return false;
        };
        let prev_cat = entry_category(&self.all_entries[self.search_matches[end_pos]], self.sort.key);
        let mut start_pos = end_pos;
        while start_pos > 0
            && entry_category(
                &self.all_entries[self.search_matches[start_pos - 1]],
                self.sort.key,
            ) == prev_cat
        {
            start_pos -= 1;
        }
        self.cursor = self.search_matches[start_pos];
        true
    }

    /// Returns `(1-based current match index, total matches)` for the Search mode counter.
    pub fn search_match_position(&self) -> (usize, usize) {
        let total = self.search_matches.len();
        if total == 0 {
            return (0, 0);
        }
        match self.search_matches.binary_search(&self.cursor) {
            Ok(pos) => (pos + 1, total),
            Err(_) => (0, total),
        }
    }

    pub fn clear_filter(&mut self) {
        self.reset_filter_state();
        self.apply_filter(QuickFilterCase::default());
    }

    pub fn filtered_count(&self) -> usize {
        if self.cached_filtered_count == 0
            && !self.visible_indices.is_empty()
            && self.filter.is_empty()
        {
            return self
                .visible_entries()
                .filter(|e| e.kind != EntryKind::Parent)
                .count();
        }
        self.cached_filtered_count
    }

    pub fn total_count(&self) -> usize {
        if self.cached_total_count == 0 && !self.all_entries.is_empty() {
            return self
                .all_entries
                .iter()
                .filter(|e| e.kind != EntryKind::Parent)
                .count();
        }
        self.cached_total_count
    }

    pub(super) fn select_by_name(&mut self, name: &str) -> bool {
        let found = self
            .visible_entries()
            .position(|e| e.display_file_name() == name);
        if let Some(idx) = found {
            self.cursor = idx;
        }
        found.is_some()
    }

    pub fn toggle_mark(&mut self, idx: usize) -> Option<bool> {
        let entry = self.entry(idx)?;
        if entry.kind == EntryKind::Parent {
            return None;
        }
        let path = entry.path.clone();
        if self.marked.remove(&path) {
            Some(false)
        } else {
            self.marked.insert(path);
            Some(true)
        }
    }

    pub fn set_mark(&mut self, idx: usize, marked: bool) {
        let Some(entry) = self.entry(idx) else {
            return;
        };
        if entry.kind == EntryKind::Parent {
            return;
        }
        let path = entry.path.clone();
        if marked {
            self.marked.insert(path);
        } else {
            self.marked.remove(&path);
        }
    }

    pub fn set_mark_range(&mut self, from: usize, to: usize, marked: bool) {
        if self.visible_indices.is_empty() {
            return;
        }
        let max_idx = self.visible_indices.len() - 1;
        let start = from.min(to).min(max_idx);
        let end = from.max(to).min(max_idx);
        for idx in start..=end {
            self.set_mark(idx, marked);
        }
    }

    pub fn select_all(&mut self) {
        self.marked.clear();
        for &all_idx in &self.visible_indices {
            let entry = &self.all_entries[all_idx];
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
        let Some(cursor_entry) = self.cursor_entry() else {
            return;
        };
        if cursor_entry.kind.is_dir_like() || cursor_entry.ext.is_empty() {
            return;
        }
        let target_ext = cursor_entry.ext.to_lowercase();
        for &all_idx in &self.visible_indices {
            let entry = &self.all_entries[all_idx];
            if !entry.kind.is_dir_like() && entry.ext.to_lowercase() == target_ext {
                self.marked.insert(entry.path.clone());
            }
        }
    }

    /// Marked items in display order, or the single cursor item if nothing is marked.
    pub fn operation_targets(&self) -> Vec<PathBuf> {
        if !self.marked.is_empty() {
            return self
                .visible_entries()
                .filter(|e| e.kind != EntryKind::Parent && self.marked.contains(&e.path))
                .map(|e| e.path.clone())
                .collect();
        }
        match self.cursor_entry() {
            Some(e) if e.kind != EntryKind::Parent => vec![e.path.clone()],
            _ => Vec::new(),
        }
    }

    pub(super) fn page_step(&self, fallback_view_h: f32) -> usize {
        let view_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            fallback_view_h
        };
        ((view_h / self.row_height.max(1.0)).floor() as usize)
            .saturating_sub(1)
            .max(1)
    }

    fn effective_page_step(&mut self, fallback_view_h: f32, down: bool) -> (usize, bool) {
        let current_step = self.page_step(fallback_view_h);
        if let Some(last) = self.last_page_move
            && last.to == self.cursor
            && last.down != down
            && current_step != last.step
        {
            return (last.step, true);
        }
        (current_step, false)
    }

    pub fn move_cursor_page_up(&mut self, fallback_view_h: f32) -> bool {
        if self.visible_indices.is_empty() {
            return false;
        }
        let (step, used_last) = self.effective_page_step(fallback_view_h, false);
        let next = self.cursor.saturating_sub(step);
        if next != self.cursor {
            self.cursor = next;
            self.last_page_move = if used_last {
                None
            } else {
                Some(LastPageMove {
                    to: next,
                    step,
                    down: false,
                })
            };
            true
        } else {
            false
        }
    }

    pub fn move_cursor_page_down(&mut self, fallback_view_h: f32) -> bool {
        if self.visible_indices.is_empty() {
            return false;
        }
        let (step, used_last) = self.effective_page_step(fallback_view_h, true);
        let next = (self.cursor + step).min(self.visible_indices.len() - 1);
        if next != self.cursor {
            self.cursor = next;
            self.last_page_move = if used_last {
                None
            } else {
                Some(LastPageMove {
                    to: next,
                    step,
                    down: true,
                })
            };
            true
        } else {
            false
        }
    }

    pub fn move_cursor_next_category(&mut self) -> bool {
        let Some(cur_entry) = self.cursor_entry() else {
            return false;
        };
        let cur_cat = entry_category(cur_entry, self.sort.key);
        for idx in (self.cursor + 1)..self.visible_indices.len() {
            if entry_category(&self.all_entries[self.visible_indices[idx]], self.sort.key)
                != cur_cat
            {
                self.cursor = idx;
                return true;
            }
        }
        false
    }

    pub fn move_cursor_prev_category(&mut self) -> bool {
        let Some(cur_entry) = self.cursor_entry() else {
            return false;
        };
        let cur_cat = entry_category(cur_entry, self.sort.key);
        let mut prev_end = None;
        for idx in (0..self.cursor).rev() {
            if entry_category(&self.all_entries[self.visible_indices[idx]], self.sort.key)
                != cur_cat
            {
                prev_end = Some(idx);
                break;
            }
        }
        let Some(end_idx) = prev_end else {
            return false;
        };
        let prev_cat =
            entry_category(&self.all_entries[self.visible_indices[end_idx]], self.sort.key);
        let mut start_idx = end_idx;
        while start_idx > 0
            && entry_category(
                &self.all_entries[self.visible_indices[start_idx - 1]],
                self.sort.key,
            ) == prev_cat
        {
            start_idx -= 1;
        }
        self.cursor = start_idx;
        true
    }

    pub(super) fn scroll_cursor_into_view(&mut self, fallback_view_h: f32) -> Task<Message> {
        let view_h = if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            fallback_view_h
        };
        let row_h = self.row_height.max(1.0);
        let content_h = self.visible_indices.len() as f32 * row_h;
        let max_scroll = (content_h - view_h).max(0.0);

        let margin = SCROLL_LOOKAHEAD_ROWS * row_h;
        let row_top = self.cursor as f32 * row_h;
        let row_bottom = row_top + row_h;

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

    pub(super) fn scroll_to_top(&mut self) -> Task<Message> {
        self.scroll_y = 0.0;
        operation::scroll_to(
            self.scroll_id.clone(),
            AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    pub(super) fn grant_elevated_read_root(&mut self, root: PathBuf) {
        if !self.elevated_read_roots.iter().any(|r| r == &root) {
            self.elevated_read_roots.push(root);
        }
    }

    pub fn has_elevated_read_for(&self, path: &Path) -> bool {
        !path.components().any(|part| part == std::path::Component::ParentDir)
            && self.elevated_read_roots.iter().any(|root| path.starts_with(root))
    }

    pub(super) fn clear_elevated_read_roots(&mut self) {
        let protected = self.protected_listing;
        if self.directory_load.as_ref().is_some_and(|load| load.is_elevated()) {
            self.cancel_directory_load();
        }
        self.elevated_read_roots.clear();
        if protected {
            self.clear_protected_listing();
            self.listing_status = ListingStatus::Unavailable;
        }
    }
}

/// No OS paths or mutations are available while a saved provider is unresolved.
struct UnavailableFs;

const UNAVAILABLE_LOCATION: &str = "Saved location unavailable";

fn unavailable<T>() -> Result<T, sought_fs::FsError> {
    Err(UNAVAILABLE_LOCATION.into())
}

impl FileSystem for UnavailableFs {
    fn read_directory(&self, _path: &Path) -> Result<Vec<FileEntry>, sought_fs::FsError> { unavailable() }
    fn exists(&self, _path: &Path) -> bool { false }
    fn is_dir(&self, _path: &Path) -> bool { false }
    fn file_size(&self, _path: &Path) -> Result<u64, sought_fs::FsError> { unavailable() }
    fn open_read(&self, _path: &Path) -> Result<Box<dyn std::io::Read + Send>, sought_fs::FsError> { unavailable() }
    fn create_dir(&self, _path: &Path) -> Result<(), sought_fs::FsError> { unavailable() }
    fn create_file(&self, _path: &Path) -> Result<(), sought_fs::FsError> { unavailable() }
    fn create_write(&self, _path: &Path) -> Result<Box<dyn std::io::Write + Send>, sought_fs::FsError> { unavailable() }
    fn remove_file(&self, _path: &Path) -> Result<(), sought_fs::FsError> { unavailable() }
    fn remove_dir_all(&self, _path: &Path) -> Result<(), sought_fs::FsError> { unavailable() }
}

/// Collection of open tabs belonging to a single browsing panel (left or right).
/// Always maintains at least one tab and a valid `active` index.
pub struct TabGroup {
    local_fs: Arc<dyn FileSystem>,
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
        let (paths, active, locked, saved_history, saved_sort) = match session {
            Some(s) if !s.tabs.is_empty() => (
                s.tabs.clone(),
                s.active,
                s.locked.as_slice(),
                s.history.as_slice(),
                s.sort.as_slice(),
            ),
            _ => (vec![default_path.into()], 0, &[][..], &[][..], &[][..]),
        };
        let mut tabs: Vec<PanelState> = paths
            .into_iter()
            .enumerate()
            .map(|(i, location)| {
                let mut tab = match location.local_path() {
                    Some(path) => PanelState::new_empty(Arc::clone(&fs), path, scroll_id),
                    None => {
                        let mut tab = PanelState::new_empty(
                            Arc::new(UnavailableFs),
                            PathBuf::from(UNAVAILABLE_LOCATION),
                            scroll_id,
                        );
                        tab.unavailable_location = Some(location.clone());
                        tab.error = Some(UNAVAILABLE_LOCATION.into());
                        tab.listing_status = ListingStatus::Unavailable;
                        tab
                    }
                };
                tab.history = DirHistory::from_saved_location(saved_history.get(i), location);
                if let Some(sort) = saved_sort.get(i) {
                    tab.sort.key = sort.key.into();
                    tab.sort.order = sort.order.into();
                }
                tab
            })
            .collect();
        for &idx in locked {
            if let Some(tab) = tabs.get_mut(idx) {
                tab.locked = true;
            }
        }
        let active = active.min(tabs.len().saturating_sub(1));
        Self { local_fs: fs, tabs, active }
    }

    pub(super) fn local_fs(&self) -> Arc<dyn FileSystem> {
        Arc::clone(&self.local_fs)
    }

    pub fn active_tab(&self) -> &PanelState {
        &self.tabs[self.active]
    }

    pub fn active_tab_mut(&mut self) -> &mut PanelState {
        &mut self.tabs[self.active]
    }

    pub(super) fn find_tab(&self, tab_id: u64) -> Option<&PanelState> {
        self.tabs.iter().find(|t| t.id == tab_id)
    }

    pub(super) fn find_tab_mut(&mut self, tab_id: u64) -> Option<&mut PanelState> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    /// Open a new tab at `path` sharing the active tab's filesystem,
    /// inserted right after the active tab and immediately focused.
    /// Returns the new tab's ID so the caller can trigger an async directory load.
    pub fn open_path(&mut self, path: PathBuf, scroll_id: &'static str) -> u64 {
        let active = self.active_tab();
        let fs = if active.has_unavailable_location() {
            self.local_fs()
        } else {
            Arc::clone(&active.fs)
        };
        let mounted = active.navigation.current.as_ref().and_then(|location| location.at(&path).ok());
        self.insert_path_tab(path, scroll_id, fs, mounted)
    }

    pub(super) fn open_local_path(&mut self, path: PathBuf, scroll_id: &'static str) -> u64 {
        self.insert_path_tab(path, scroll_id, self.local_fs(), None)
    }

    fn insert_path_tab(
        &mut self,
        path: PathBuf,
        scroll_id: &'static str,
        fs: Arc<dyn FileSystem>,
        mounted: Option<super::navigation::MountedLocation>,
    ) -> u64 {
        let active = self.active_tab();
        let mut tab = PanelState::new_empty(fs, path, scroll_id);
        tab.navigation.current = mounted;
        tab.history = DirHistory::from_saved_location(None, tab.saved_location());
        tab.sort.ignore_leading_dot = active.sort.ignore_leading_dot;
        tab.row_height = active.row_height;
        let tab_id = tab.id;
        let insert_idx = self.active + 1;
        self.tabs.insert(insert_idx, tab);
        self.active = insert_idx;
        tab_id
    }

    pub(super) fn open_saved(&mut self, saved: SavedLocation, scroll_id: &'static str) -> u64 {
        let mut tab = PanelState::new_empty(Arc::new(UnavailableFs), UNAVAILABLE_LOCATION.into(), scroll_id);
        tab.history = DirHistory::from_saved_location(None, saved.clone());
        tab.unavailable_location = Some(saved);
        tab.listing_status = ListingStatus::Unavailable;
        tab.row_height = self.active_tab().row_height;
        let id = tab.id;
        self.tabs.insert(self.active + 1, tab);
        self.active += 1;
        id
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

    /// Close the tab at `idx`. No-op if only one tab remains or if the tab is locked.
    /// Returns `true` if closed.
    pub fn close(&mut self, idx: usize) -> bool {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() || self.tabs[idx].locked {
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

    /// Toggle the locked state of the tab at `idx`. Returns the new lock state, or `None` if out of bounds.
    pub fn toggle_lock(&mut self, idx: usize) -> Option<bool> {
        let tab = self.tabs.get_mut(idx)?;
        tab.locked = !tab.locked;
        Some(tab.locked)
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
            tab.filter_case_mode = case_mode;
            tab.apply_filter(case_mode);
        }
    }

    pub fn apply_sort_ignore_leading_dot_all(&mut self, ignore: bool, case_mode: QuickFilterCase) {
        for tab in &mut self.tabs {
            tab.set_sort_ignore_leading_dot(ignore, case_mode);
        }
    }

    pub fn to_session(&self) -> PanelSession {
        let locked = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.locked.then_some(i))
            .collect();
        PanelSession {
            active: self.active,
            tabs: self.tabs.iter().map(|tab| {
                tab.saved_location()
            }).collect(),
            locked,
            history: self.tabs.iter().map(|t| t.history.to_session()).collect(),
            sort: self
                .tabs
                .iter()
                .map(|t| TabSortSession::from(t.sort))
                .collect(),
        }
    }

    pub(super) fn clear_all_elevated_read_roots(&mut self) {
        for tab in &mut self.tabs {
            tab.clear_elevated_read_roots();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sought_fs::{split_name_ext, FsError};

    struct DummyFs;
    impl FileSystem for DummyFs {
        fn read_directory(&self, _path: &std::path::Path) -> Result<Vec<FileEntry>, FsError> {
            Ok(Vec::new())
        }
        fn exists(&self, _path: &std::path::Path) -> bool {
            false
        }
        fn is_dir(&self, _path: &std::path::Path) -> bool {
            false
        }
        fn file_size(&self, _path: &std::path::Path) -> Result<u64, FsError> {
            Ok(0)
        }
        fn create_dir(&self, _path: &std::path::Path) -> Result<(), FsError> {
            Ok(())
        }
        fn create_file(&self, _path: &std::path::Path) -> Result<(), FsError> {
            Ok(())
        }
        fn open_read(
            &self,
            _path: &std::path::Path,
        ) -> Result<Box<dyn std::io::Read + Send>, FsError> {
            Err(FsError::Other("unused".into()))
        }
        fn create_write(
            &self,
            _path: &std::path::Path,
        ) -> Result<Box<dyn std::io::Write + Send>, FsError> {
            Err(FsError::Other("unused".into()))
        }
        fn remove_file(&self, _path: &std::path::Path) -> Result<(), FsError> {
            Ok(())
        }
        fn remove_dir_all(&self, _path: &std::path::Path) -> Result<(), FsError> {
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
            flags: sought_fs::EntryFlags::default(),
            size_bytes: None,
            size_text: String::new(),
            date_text: String::new(),
            attr_text: String::new(),
            modified: None,
            mime_type: None,
            mode: None,
            readonly: false,
            accessible: true,
        }
    }

    fn index_test_entries(panel: &mut PanelState) {
        let listing = LoadedDirectory::new(std::mem::take(&mut panel.all_entries));
        panel.all_entries = listing.entries;
        panel.indices_by_path = listing.indices_by_path;
        panel.visible_indices = (0..panel.all_entries.len()).collect();
    }

    fn test_panel() -> PanelState {
        let mut p =
            PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
        p.all_entries = vec![
            FileEntry::parent(PathBuf::from("/")),
            make_entry("dir.rs", EntryKind::Dir),
            make_entry("a.rs", EntryKind::File),
            make_entry("b.RS", EntryKind::File),
            make_entry("README", EntryKind::File),
            make_entry("c.txt", EntryKind::File),
        ].into_iter().map(Arc::new).collect();
        index_test_entries(&mut p);
        p
    }

    #[test]
    fn mime_batches_update_the_correct_path_after_a_resort_and_filter() {
        let mut panel = test_panel();
        panel.set_sort(SortKey::Name, QuickFilterCase::Insensitive);
        panel.set_filter("c".to_owned(), QuickFilterCase::Insensitive);

        panel.apply_mime_updates(vec![
            (PathBuf::from("/test/a.rs"), "text/x-rust".to_owned()),
            (
                PathBuf::from("/test/missing"),
                "application/unknown".to_owned(),
            ),
        ]);
        assert_eq!(panel.cursor_entry().unwrap().mime_type, None);

        panel.clear_filter();
        let mime = |name| {
            panel
                .visible_entries()
                .find(|entry| entry.path.ends_with(name))
                .unwrap()
                .mime_type
                .as_deref()
        };
        assert_eq!(mime("a.rs"), Some("text/x-rust"));
        assert_eq!(mime("b.RS"), None);
    }

    #[test]
    fn quick_filter_keeps_parent_and_restores_all_entries() {
        let mut p = test_panel();
        p.all_entries.push(make_entry("Downloads", EntryKind::Dir).into());
        p.all_entries.push(make_entry("Documents", EntryKind::Dir).into());
        p.all_entries.push(make_entry("Desktop", EntryKind::Dir).into());
        index_test_entries(&mut p);

        p.filter_active = true;
        p.filter_mode = QuickFilterMode::Filter;
        p.filter_case_mode = QuickFilterCase::Insensitive;
        assert_eq!(p.cursor, 0);
        p.set_filter("do".to_string(), QuickFilterCase::Insensitive);
        let names: Vec<String> = p
            .visible_entries()
            .map(|e| e.display_file_name())
            .collect();
        assert_eq!(names, vec!["..", "Downloads", "Documents"]);
        // Cursor was on `..` (index 0) and should move down to the first matching entry.
        assert_eq!(p.cursor, 1);
        assert_eq!(p.cursor_entry().unwrap().display_file_name(), "Downloads");
        assert_eq!(p.filtered_count(), 2);
        assert_eq!(p.total_count(), 8);

        // Cursor on a matching entry stays on that entry when refining the filter.
        p.cursor = 2;
        p.set_filter("doc".to_string(), QuickFilterCase::Insensitive);
        assert_eq!(p.cursor, 1);
        assert_eq!(p.cursor_entry().unwrap().display_file_name(), "Documents");

        // Reset to `do` for smart case checks.
        p.cursor = 0;
        p.filter_case_mode = QuickFilterCase::Smart;
        p.set_filter("do".to_string(), QuickFilterCase::Smart);
        assert_eq!(p.filtered_count(), 2);
        assert_eq!(p.cursor, 1);
        p.set_filter("Do".to_string(), QuickFilterCase::Smart);
        assert_eq!(p.filtered_count(), 2);
        p.set_filter("dO".to_string(), QuickFilterCase::Smart);
        assert_eq!(p.filtered_count(), 0);
        // With only `..` remaining, cursor stays at 0.
        assert_eq!(p.cursor, 0);

        p.clear_filter();
        assert!(!p.filter_active);
        assert!(p.filter.is_empty());
        assert_eq!(p.entry_count(), p.all_entries.len());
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

        // Closing a locked tab is a no-op even when multiple tabs are open.
        assert_eq!(group.toggle_lock(0), Some(true));
        assert!(group.tabs[0].locked);
        assert!(!group.close(0));
        assert_eq!(group.tabs.len(), 3);
        assert_eq!(group.toggle_lock(0), Some(false));
        assert!(!group.tabs[0].locked);
        assert_eq!(group.toggle_lock(99), None);

        // Session export & restore preserves order, locked indices, and active index.
        assert_eq!(group.toggle_lock(0), Some(true));
        let session = group.to_session();
        assert_eq!(session.locked, vec![0]);
        let restored = TabGroup::from_session(
            Arc::clone(&fs),
            Some(&PanelSession {
                active: 99,
                tabs: session.tabs.clone(),
                locked: vec![0, 99],
                history: Vec::new(),
                sort: Vec::new(),
            }),
            PathBuf::from("/fallback"),
            "test-scroll",
        );
        assert!(restored.tabs[0].locked);
        assert!(!restored.tabs[1].locked);
        assert!(!restored.tabs[2].locked);
        assert_eq!(restored.tabs.len(), 3);
        assert_eq!(restored.active, 2);
        assert_eq!(session.active, 2);
        assert_eq!(session.tabs.len(), 3);

        // Unlock tab 0 before testing that closing an earlier tab shifts active index left.
        assert_eq!(group.toggle_lock(0), Some(false));
        assert!(group.close(0));
        assert_eq!(group.active, 1);
        assert_eq!(group.active_tab().cwd, PathBuf::from("/beta"));

        // Opening a specific folder path inserts right after active and focuses it.
        group.open_path(PathBuf::from("/delta"), "test-scroll");
        assert_eq!(group.active, 2);
        assert_eq!(group.active_tab().cwd, PathBuf::from("/delta"));
    }

    #[test]
    fn listing_update_restores_the_top_row_and_subrow_offset() {
        let mut panel = PanelState::new_empty(Arc::new(DummyFs), "/test".into(), "test-scroll");
        panel.all_entries = (0..20)
            .map(|i| Arc::new(make_entry(&format!("file_{i:02}.txt"), EntryKind::File)))
            .collect();
        index_test_entries(&mut panel);
        let height = panel.row_height;
        panel.viewport_height = height * 5.0;
        panel.scroll_y = height * 3.0 + 2.0;
        let anchor = panel.scroll_anchor();
        let mut rows = vec![Arc::new(make_entry("earlier.txt", EntryKind::File))];
        rows.extend(panel.all_entries.iter().cloned());
        panel.apply_loaded(
            panel.cwd.clone(),
            LoadedDirectory::new(rows),
            LoadMode::Reload {
                select_name: None,
                scroll_into_view: false,
                preserve_error: true,
            },
            QuickFilterCase::default(),
            false,
        );
        let _ = panel.restore_scroll_anchor(anchor.clone(), panel.viewport_height);
        assert_eq!(panel.scroll_anchor(), anchor);
        assert_eq!(panel.scroll_y, height * 4.0 + 2.0);
    }

    #[test]
    fn page_navigation_steps_and_clamps() {
        let mut p =
            PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
        p.all_entries = (0..30)
            .map(|i| make_entry(&format!("file_{i:02}.txt"), EntryKind::File))
            .map(Arc::new)
            .collect();
        index_test_entries(&mut p);
        p.viewport_height = ROW_HEIGHT * 10.0; // step = 9

        assert!(!p.move_cursor_page_up(400.0));
        assert_eq!(p.cursor, 0);

        assert!(p.move_cursor_page_down(400.0));
        assert_eq!(p.cursor, 9);

        assert!(p.move_cursor_page_down(400.0));
        assert_eq!(p.cursor, 18);

        assert!(p.move_cursor_page_down(400.0));
        assert_eq!(p.cursor, 27);

        assert!(p.move_cursor_page_down(400.0));
        assert_eq!(p.cursor, 29);

        assert!(!p.move_cursor_page_down(400.0));
        assert_eq!(p.cursor, 29);

        assert!(p.move_cursor_page_up(400.0));
        assert_eq!(p.cursor, 20);
    }

    #[test]
    fn page_down_then_up_does_not_drift_when_viewport_height_arrives() {
        let mut p =
            PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
        p.all_entries = (0..60)
            .map(|i| make_entry(&format!("file_{i:02}.txt"), EntryKind::File))
            .map(Arc::new)
            .collect();
        index_test_entries(&mut p);
        // Before the first scroll event, viewport_height is 0.0 so PageDown uses fallback_view_h.
        let fallback_h = ROW_HEIGHT * 12.0; // step = 11
        assert_eq!(p.viewport_height, 0.0);
        assert!(p.move_cursor_page_down(fallback_h));
        assert_eq!(p.cursor, 11);

        // Simulate PanelScrolled reporting a smaller real viewport height.
        p.viewport_height = ROW_HEIGHT * 9.0; // step = 8
        assert!(p.move_cursor_page_up(fallback_h));
        assert_eq!(p.cursor, 0);

        // Subsequent page moves use the real viewport height symmetrically.
        assert!(p.move_cursor_page_down(fallback_h));
        assert_eq!(p.cursor, 8);
        assert!(p.move_cursor_page_up(fallback_h));
        assert_eq!(p.cursor, 0);
    }

    #[test]
    fn category_navigation_by_name_and_extension() {
        let mut p =
            PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
        p.all_entries = vec![
            FileEntry::parent(PathBuf::from("/")),
            make_entry("alpha_dir", EntryKind::Dir),
            make_entry("beta_dir", EntryKind::Dir),
            make_entry("apple.rs", EntryKind::File),
            make_entry("Apricot.txt", EntryKind::File),
            make_entry("banana.md", EntryKind::File),
            make_entry("berry.RS", EntryKind::File),
            make_entry("cherry.txt", EntryKind::File),
        ].into_iter().map(Arc::new).collect();
        p.all_entries.sort_by(|a, b| compare_entries(a, b, p.sort));
        index_test_entries(&mut p);

        // Sorted by Name Asc: .. | alpha_dir | beta_dir | apple.rs, Apricot.txt | banana.md, berry.RS | cherry.txt
        let mut visited_down = vec![p.cursor_entry().unwrap().display_file_name()];
        while p.move_cursor_next_category() {
            visited_down.push(p.cursor_entry().unwrap().display_file_name());
        }
        assert_eq!(
            visited_down,
            vec!["..", "alpha_dir", "beta_dir", "apple.rs", "banana.md", "cherry.txt"]
        );

        let mut visited_up = vec![p.cursor_entry().unwrap().display_file_name()];
        while p.move_cursor_prev_category() {
            visited_up.push(p.cursor_entry().unwrap().display_file_name());
        }
        assert_eq!(
            visited_up,
            vec!["cherry.txt", "banana.md", "apple.rs", "beta_dir", "alpha_dir", ".."]
        );

        // Middle of category ('Apricot.txt') -> Ctrl+Up jumps to previous category start ('beta_dir').
        let apricot_idx = p
            .visible_entries()
            .position(|e| e.display_file_name() == "Apricot.txt")
            .unwrap();
        p.cursor = apricot_idx;
        assert!(p.move_cursor_prev_category());
        assert_eq!(p.cursor_entry().unwrap().display_file_name(), "beta_dir");

        // Sort by Ext Asc: .. | alpha_dir, beta_dir (ext "") | banana.md | apple.rs, berry.RS | Apricot.txt, cherry.txt
        p.set_sort(SortKey::Ext, QuickFilterCase::Smart);
        p.cursor = 0;
        let mut ext_down = vec![p.cursor_entry().unwrap().display_file_name()];
        while p.move_cursor_next_category() {
            ext_down.push(p.cursor_entry().unwrap().display_file_name());
        }
        assert_eq!(
            ext_down,
            vec!["..", "alpha_dir", "banana.md", "apple.rs", "Apricot.txt"]
        );
    }

    #[test]
    fn category_navigation_by_size_date_and_attr() {
        let mut p =
            PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
        let make_rich = |name: &str, size: u64, date: &str, attr: &str| {
            let mut e = make_entry(name, EntryKind::File);
            e.size_bytes = Some(size);
            e.date_text = date.to_string();
            e.attr_text = attr.to_string();
            e
        };
        p.all_entries = vec![
            make_rich("a.bin", 0, "1m ago", "-rw-r--r--"),
            make_rich("b.bin", 512, "1m ago", "-rw-r--r--"),
            make_rich("c.bin", 4096, "2d ago", "-rwxr-xr-x"),
            make_rich("d.bin", 2 * 1024 * 1024, "1y ago", "-rwxr-xr-x"),
        ].into_iter().map(Arc::new).collect();
        index_test_entries(&mut p);

        // Size categories: 0B -> Bytes -> KiB -> MiB
        p.set_sort(SortKey::Size, QuickFilterCase::Smart);
        p.cursor = 0;
        let mut sizes = vec![p.cursor_entry().unwrap().display_file_name()];
        while p.move_cursor_next_category() {
            sizes.push(p.cursor_entry().unwrap().display_file_name());
        }
        assert_eq!(sizes, vec!["a.bin", "b.bin", "c.bin", "d.bin"]);

        // Date categories: "1m ago" (a, b) -> "2d ago" (c) -> "1y ago" (d)
        p.sort = SortSpec {
            key: SortKey::Date,
            order: SortOrder::Asc,
            ignore_leading_dot: false,
        };
        p.cursor = 0;
        let mut dates = vec![p.cursor_entry().unwrap().display_file_name()];
        while p.move_cursor_next_category() {
            dates.push(p.cursor_entry().unwrap().display_file_name());
        }
        assert_eq!(dates, vec!["a.bin", "c.bin", "d.bin"]);

        // Attr categories: "-rw-r--r--" (a, b) -> "-rwxr-xr-x" (c, d)
        p.set_sort(SortKey::Attr, QuickFilterCase::Smart);
        p.cursor = 0;
        let mut attrs = vec![p.cursor_entry().unwrap().display_file_name()];
        while p.move_cursor_next_category() {
            attrs.push(p.cursor_entry().unwrap().display_file_name());
        }
        assert_eq!(attrs, vec!["a.bin", "c.bin"]);
    }

    #[test]
    fn reload_preserves_mime_for_unchanged_and_resniffs_changed_entries() {
        let mut p =
            PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
        let mut a = make_entry("a.txt", EntryKind::File);
        a.size_bytes = Some(10);
        a.mime_type = Some("text/plain".into());
        let mut b = make_entry("b.bin", EntryKind::File);
        b.size_bytes = Some(20);
        b.mime_type = Some("application/octet-stream".into());

        p.icon_work.sniffed_paths.insert(a.path.clone());
        p.icon_work.sniffed_paths.insert(b.path.clone());
        p.all_entries = vec![a.clone(), b.clone()].into_iter().map(Arc::new).collect();
        index_test_entries(&mut p);

        // Reload returns fresh entries with mime_type: None; b.bin changed size.
        let mut a_new = make_entry("a.txt", EntryKind::File);
        a_new.size_bytes = Some(10);
        let mut b_new = make_entry("b.bin", EntryKind::File);
        b_new.size_bytes = Some(99);
        let mut c_new = make_entry("c.txt", EntryKind::File);
        c_new.size_bytes = Some(5);

        p.apply_loaded(
            PathBuf::from("/test"),
            vec![a_new, b_new, c_new].into(),
            LoadMode::Reload {
                select_name: None,
                scroll_into_view: false,
                preserve_error: false,
            },
            QuickFilterCase::Smart,
            true,
        );

        assert_eq!(p.entry(0).unwrap().mime_type.as_deref(), Some("text/plain"));
        assert!(p.icon_work.sniffed_paths.contains(&a.path));

        assert_eq!(p.entry(1).unwrap().mime_type, None);
        assert!(!p.icon_work.sniffed_paths.contains(&b.path));

        assert_eq!(p.entry(2).unwrap().mime_type, None);
        assert!(
            !p.icon_work
                .sniffed_paths
                .contains(&p.entry(2).unwrap().path)
        );
    }

    #[test]
    fn dir_history_push_truncates_forward_and_caps_size() {
        let mut h = DirHistory::new(PathBuf::from("/a"));
        assert!(!h.can_go_back());
        assert!(!h.can_go_forward());

        h.push(PathBuf::from("/a")); // duplicate current is ignored
        assert_eq!(h.entries.len(), 1);

        h.push(PathBuf::from("/b"));
        h.push(PathBuf::from("/c"));
        assert_eq!(h.index, 2);
        assert_eq!(h.back_target(), Some((1, PathBuf::from("/b"))));
        assert_eq!(h.back_by(1), Some((1, PathBuf::from("/b"))));
        assert_eq!(h.back_by(2), Some((0, PathBuf::from("/a"))));
        assert_eq!(h.back_by(3), None);
        assert_eq!(h.back_by(0), None);
        assert_eq!(h.forward_target(), None);

        h.jump_to(1, Path::new("/b"));
        assert!(h.can_go_back());
        assert!(h.can_go_forward());
        assert_eq!(h.forward_target(), Some((2, PathBuf::from("/c"))));

        // Pushing a new path truncates forward history (/c).
        h.push(PathBuf::from("/d"));
        assert_eq!(
            h.entries,
            ["/a", "/b", "/d"].map(|path| SavedLocation::local(Path::new(path)))
        );
        assert_eq!(h.index, 2);
        assert!(!h.can_go_forward());

        // Pushing beyond MAX_TAB_HISTORY drops the oldest entries.
        for i in 0..MAX_TAB_HISTORY + 10 {
            h.push(PathBuf::from(format!("/dir-{i}")));
        }
        assert_eq!(h.entries.len(), MAX_TAB_HISTORY);
        assert_eq!(h.index, MAX_TAB_HISTORY - 1);
    }

    #[test]
    fn dir_history_from_session_validates_against_cwd() {
        let saved = TabHistorySession {
            entries: vec![
                PathBuf::from("/a").into(),
                PathBuf::from("/b").into(),
                PathBuf::from("/c").into(),
            ],
            index: 1,
        };
        let restored = DirHistory::from_session(Some(&saved), Path::new("/b"));
        assert_eq!(restored.entries, saved.entries);
        assert_eq!(restored.index, 1);

        // If cwd disagrees with saved entry at index, reset cleanly to cwd.
        let mismatched = DirHistory::from_session(Some(&saved), Path::new("/elsewhere"));
        assert_eq!(mismatched.entries, vec![SavedLocation::local(Path::new("/elsewhere"))]);
        assert_eq!(mismatched.index, 0);
    }
}
