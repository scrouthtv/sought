use super::message::{LoadMode, Message};
use crate::ui::panel::ROW_HEIGHT;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::Id;
use iced::Task;
use sought_config::{PanelSession, QuickFilterCase};
use sought_fs::{
    sort_entries_by, CompiledFilter, EntryKind, FileEntry, FileSystem, SortKey, SortOrder,
    SortSpec,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);
const SCROLL_LOOKAHEAD_ROWS: f32 = 3.0;

fn next_tab_id() -> u64 {
    NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed)
}

pub struct PanelState {
    pub id: u64,
    pub fs: Arc<dyn FileSystem>,
    pub cwd: PathBuf,
    pub(super) all_entries: Vec<FileEntry>,
    pub entries: Vec<FileEntry>,
    pub filter: String,
    pub filter_active: bool,
    pub cursor: usize,
    pub marked: HashSet<PathBuf>,
    pub sort: SortSpec,
    pub error: Option<String>,
    pub loading: bool,
    pub(crate) generation: u64,
    pub(super) mime_cancel: Arc<AtomicBool>,
    pub(super) sniffed_paths: HashSet<PathBuf>,
    pub(super) stale: bool,
    pub(crate) cached_breadcrumbs: Vec<(String, PathBuf)>,
    pub(super) cached_filtered_count: usize,
    pub(super) cached_total_count: usize,
    pub scroll_id: Id,
    pub(crate) scroll_y: f32,
    pub(crate) viewport_height: f32,
}

impl PanelState {
    fn new_empty(fs: Arc<dyn FileSystem>, initial_path: PathBuf, scroll_id: &'static str) -> Self {
        let cached_breadcrumbs = fs.breadcrumbs(&initial_path);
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
            sniffed_paths: HashSet::new(),
            stale: false,
            cached_breadcrumbs,
            cached_filtered_count: 0,
            cached_total_count: 0,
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
            sniffed_paths: other.sniffed_paths.clone(),
            stale: false,
            cached_breadcrumbs: other.cached_breadcrumbs.clone(),
            cached_filtered_count: other.cached_total_count,
            cached_total_count: other.cached_total_count,
            scroll_id: Id::new(scroll_id),
            scroll_y: 0.0,
            viewport_height: other.viewport_height,
        }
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
            self.entries
                .iter()
                .filter(|e| e.kind != EntryKind::Parent)
                .count()
        };
    }

    fn cancel_background_mime(&self) {
        self.mime_cancel.store(true, Ordering::Relaxed);
    }

    pub(super) fn begin_load(&mut self) -> u64 {
        self.cancel_background_mime();
        self.mime_cancel = Arc::new(AtomicBool::new(false));
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    pub(super) fn apply_loaded(
        &mut self,
        target: PathBuf,
        entries: Vec<FileEntry>,
        mode: LoadMode,
        case_mode: QuickFilterCase,
    ) {
        self.loading = false;
        self.stale = false;
        match mode {
            LoadMode::Navigate => {
                self.error = None;
                self.cwd = target;
                self.cached_breadcrumbs = self.fs.breadcrumbs(&self.cwd);
                self.sniffed_paths.clear();
                self.all_entries = entries.clone();
                self.entries = entries;
                self.filter.clear();
                self.filter_active = false;
                self.cursor = 0;
                self.marked.clear();
                self.refresh_counts();
            }
            LoadMode::GoUp { select_name } => {
                self.error = None;
                self.cwd = target;
                self.cached_breadcrumbs = self.fs.breadcrumbs(&self.cwd);
                self.sniffed_paths.clear();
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
                let prev_name = select_name
                    .or_else(|| self.entries.get(self.cursor).map(|e| e.display_file_name()));
                let existing: HashSet<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
                self.marked.retain(|p| existing.contains(p));
                self.sniffed_paths.retain(|p| existing.contains(p));
                self.all_entries = entries;
                self.apply_filter(case_mode);
                if let Some(name) = prev_name {
                    self.select_by_name(&name);
                }
            }
        }
    }

    pub(super) fn mark_sniffed(&mut self, paths: &[PathBuf]) {
        for p in paths {
            self.sniffed_paths.insert(p.clone());
        }
    }

    pub(super) fn apply_mime_updates(&mut self, mimes: &HashMap<PathBuf, String>) {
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

    pub(super) fn set_sort(&mut self, key: SortKey, case_mode: QuickFilterCase) {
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
        let prev_path = self.entries.get(self.cursor).map(|e| e.path.clone());
        if self.filter.is_empty() {
            self.entries = self.all_entries.clone();
        } else {
            let case_sensitive = case_mode.is_case_sensitive(&self.filter);
            let compiled = CompiledFilter::new(&self.filter, case_sensitive);
            self.entries = self
                .all_entries
                .iter()
                .filter(|e| {
                    e.kind == EntryKind::Parent
                        || compiled.matches_chars(
                            e.name
                                .chars()
                                .chain((!e.ext.is_empty()).then_some('.'))
                                .chain(e.ext.chars()),
                        )
                })
                .cloned()
                .collect();
        }
        self.cursor = prev_path
            .and_then(|path| self.entries.iter().position(|e| e.path == path))
            .unwrap_or(0)
            .min(self.entries.len().saturating_sub(1));
        self.refresh_counts();
    }

    pub fn set_filter(&mut self, query: String, case_mode: QuickFilterCase) {
        self.filter = query;
        self.apply_filter(case_mode);
    }

    pub fn clear_filter(&mut self) {
        let prev_path = self.entries.get(self.cursor).map(|e| e.path.clone());
        self.filter.clear();
        self.filter_active = false;
        self.entries = self.all_entries.clone();
        self.cursor = prev_path
            .and_then(|path| self.entries.iter().position(|e| e.path == path))
            .unwrap_or(0)
            .min(self.entries.len().saturating_sub(1));
        self.refresh_counts();
    }

    pub fn filtered_count(&self) -> usize {
        if self.cached_filtered_count == 0 && !self.entries.is_empty() && self.filter.is_empty() {
            return self
                .entries
                .iter()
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

    pub(super) fn scroll_cursor_into_view(&mut self, fallback_view_h: f32) -> Task<Message> {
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

    pub(super) fn scroll_to_top(&mut self) -> Task<Message> {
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
        fn open_read(
            &self,
            _path: &std::path::Path,
        ) -> Result<Box<dyn std::io::Read + Send>, String> {
            Err("unused".into())
        }
        fn create_write(
            &self,
            _path: &std::path::Path,
        ) -> Result<Box<dyn std::io::Write + Send>, String> {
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
        let mut p =
            PanelState::new_empty(Arc::new(DummyFs), PathBuf::from("/test"), "test-scroll");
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
