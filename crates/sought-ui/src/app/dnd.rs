use super::message::{LoadMode, Message, Side};
use super::Sought;
use crate::dnd::{DndPlatform, ExternalDragOutcome, ExternalInboundEvent};
use crate::ui::panel::tab_widget_id;
use iced::advanced::widget::operation::{self, Operation, Outcome};
use iced::widget::Id;
use iced::{window, Point, Rectangle, Task, Vector};
use sought_fs::{EntryKind, FileOpKind, FileSystem};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const DRAG_THRESHOLD_PX: f32 = 6.0;
const TAB_HOVER_DWELL: Duration = Duration::from_millis(350);
pub(super) const TAB_HOVER_TICK: Duration = Duration::from_millis(50);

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

/// Measured layout rectangles for coordinate-based DnD hit-testing during native OS drags
/// (when `winit`/`iced` does not deliver normal pointer motion to `mouse_area` widgets).
#[derive(Debug, Clone, Default)]
pub struct DropZones {
    pub left_list: Option<Rectangle>,
    pub right_list: Option<Rectangle>,
    pub tabs: Vec<(Side, usize, Rectangle)>,
}

struct CollectDropZones {
    left_scroll_id: Id,
    right_scroll_id: Id,
    tab_ids: Vec<(Side, usize, Id)>,
    zones: DropZones,
}

impl CollectDropZones {
    fn new(left_scroll_id: Id, right_scroll_id: Id, left_tabs: usize, right_tabs: usize) -> Self {
        let mut tab_ids = Vec::with_capacity(left_tabs + right_tabs);
        for idx in 0..left_tabs {
            tab_ids.push((Side::Left, idx, tab_widget_id(Side::Left, idx)));
        }
        for idx in 0..right_tabs {
            tab_ids.push((Side::Right, idx, tab_widget_id(Side::Right, idx)));
        }
        Self {
            left_scroll_id,
            right_scroll_id,
            tab_ids,
            zones: DropZones::default(),
        }
    }
}

impl Operation<DropZones> for CollectDropZones {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<DropZones>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        let Some(id) = id else { return };
        for (side, idx, tab_id) in &self.tab_ids {
            if id == tab_id {
                self.zones.tabs.push((*side, *idx, bounds));
                return;
            }
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        let Some(id) = id else { return };
        if id == &self.left_scroll_id {
            self.zones.left_list = Some(bounds);
        } else if id == &self.right_scroll_id {
            self.zones.right_list = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<DropZones> {
        Outcome::Some(self.zones.clone())
    }
}

enum HitResult {
    Tab(Side, usize),
    Target(DropTarget),
    None,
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
    /// True once a native OS/compositor drag session has been started for this drag.
    pub native_started: bool,
    /// True while the cursor is over `sought`'s main window (controls floating badge visibility).
    pub over_self: bool,
    /// Platform-reported Copy/Move state during a native drag, if available.
    pub native_is_move: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct ExternalHoverState {
    pub paths: Vec<PathBuf>,
    pub label: String,
    pub target_side: Side,
    pub pos: Option<Point>,
    pub hover_target: Option<DropTarget>,
    pub hovered_tab: Option<(Side, usize, Instant)>,
    pub native_is_move: Option<bool>,
}

pub struct DndState {
    pub(super) platform: Arc<dyn DndPlatform>,
    pub(super) candidate: Option<DragCandidate>,
    pub(super) active: Option<ActiveDrag>,
    pub(super) external_hover: Option<ExternalHoverState>,
    pub(super) pending_external_drops: Vec<PathBuf>,
    pub(super) pending_external_drop_side: Option<Side>,
    pub(super) drop_zones: DropZones,
    pub(super) self_drop_handled: bool,
}

impl DndState {
    pub(super) fn new(platform: Arc<dyn DndPlatform>) -> Self {
        Self {
            platform,
            candidate: None,
            active: None,
            external_hover: None,
            pending_external_drops: Vec::new(),
            pending_external_drop_side: None,
            drop_zones: DropZones::default(),
            self_drop_handled: false,
        }
    }

    pub fn active_drag(&self) -> Option<&ActiveDrag> {
        self.active.as_ref()
    }

    pub fn external_hover(&self) -> Option<&ExternalHoverState> {
        self.external_hover.as_ref()
    }

    pub fn drop_zones(&self) -> &DropZones {
        &self.drop_zones
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.candidate.is_some() || self.active.is_some()
    }

    pub(super) fn has_hovered_tab(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|d| d.hovered_tab.is_some())
            || self
                .external_hover
                .as_ref()
                .is_some_and(|h| h.hovered_tab.is_some())
    }

    pub(super) fn cancel(&mut self) {
        self.candidate = None;
        self.active = None;
        self.self_drop_handled = false;
    }

    /// Handle main-window focus loss: cancel any non-native in-app drag so it cannot
    /// linger as a zombie, while keeping native OS drags alive across `Alt+Tab` / window switches.
    pub(super) fn on_main_window_unfocused(&mut self) {
        self.candidate = None;
        if let Some(drag) = &mut self.active {
            if drag.native_started {
                drag.over_self = false;
                drag.hover_target = None;
                drag.hovered_tab = None;
            } else {
                self.active = None;
            }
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

impl Sought {
    pub(super) fn is_valid_drop_target(
        src_fs: &Arc<dyn FileSystem>,
        dst_fs: &Arc<dyn FileSystem>,
        sources: &[PathBuf],
        dest_dir: &PathBuf,
    ) -> bool {
        if sources.is_empty() {
            return false;
        }
        // Only apply path-identity / self-descendant / same-parent checks within the same backend.
        if !Arc::ptr_eq(src_fs, dst_fs) {
            return true;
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
        !sources
            .iter()
            .all(|src| src.parent() == Some(dest_dir.as_path()))
    }

    pub(super) fn measure_drop_zones(&self) -> Task<Message> {
        let left_scroll_id = self.left.active_tab().scroll_id.clone();
        let right_scroll_id = self.right.active_tab().scroll_id.clone();
        let left_tabs = self.left.tabs.len();
        let right_tabs = self.right.tabs.len();
        iced::advanced::widget::operate(CollectDropZones::new(
            left_scroll_id,
            right_scroll_id,
            left_tabs,
            right_tabs,
        ))
        .map(Message::DropZonesMeasured)
    }

    pub(super) fn handle_drop_zones_measured(&mut self, zones: DropZones) -> Task<Message> {
        self.dnd.drop_zones = zones;
        Task::none()
    }

    fn hit_test_drop_target(&self, pos: Point, source_side: Option<Side>) -> HitResult {
        for &(side, idx, rect) in &self.dnd.drop_zones.tabs {
            if rect.contains(pos) {
                return HitResult::Tab(side, idx);
            }
        }

        let lists = [
            (Side::Left, self.dnd.drop_zones.left_list),
            (Side::Right, self.dnd.drop_zones.right_list),
        ];
        let mut any_list_measured = false;
        for (side, maybe_rect) in lists {
            let Some(rect) = maybe_rect else { continue };
            any_list_measured = true;
            if rect.contains(pos) {
                let panel = self.panel_tabs(side).active_tab();
                let local_y = (pos.y - rect.y) + panel.scroll_y;
                if local_y >= 0.0 && panel.row_height > 0.0 && panel.error.is_none() {
                    let row_idx = (local_y / panel.row_height).floor() as usize;
                    if let Some(entry) = panel.visible_entries().nth(row_idx) {
                        if entry.kind.is_dir_like() {
                            return HitResult::Target(DropTarget::Row {
                                side,
                                idx: row_idx,
                                dest_dir: entry.path.clone(),
                            });
                        } else if source_side.is_none_or(|src| src != side) {
                            return HitResult::Target(DropTarget::Panel {
                                side,
                                dest_dir: panel.cwd.clone(),
                            });
                        } else {
                            return HitResult::None;
                        }
                    }
                }
                if source_side.is_none_or(|src| src != side) {
                    return HitResult::Target(DropTarget::Panel {
                        side,
                        dest_dir: panel.cwd.clone(),
                    });
                }
                return HitResult::None;
            }
        }

        if !any_list_measured {
            let side = if pos.x >= self.windows.width * 0.5 {
                Side::Right
            } else {
                Side::Left
            };
            if source_side.is_none_or(|src| src != side) {
                let dest_dir = self.panel_tabs(side).active_tab().cwd.clone();
                return HitResult::Target(DropTarget::Panel { side, dest_dir });
            }
        }

        HitResult::None
    }

    fn start_native_outbound_drag(&self, paths: Vec<PathBuf>) -> Task<Message> {
        let dnd = Arc::clone(&self.dnd.platform);
        let prefer_move = self.modifiers.shift();
        window::run(self.windows.main, move |w| {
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

    pub(super) fn handle_drag_cursor_left_window(&mut self) -> Task<Message> {
        // Under native-first DnD, the OS drag is already active; `ExternalInboundEvent::Left`
        // hides the floating badge when leaving the window. For non-native drags, keep state
        // intact until pointer release or focus loss.
        if let Some(drag) = &mut self.dnd.active
            && drag.native_started
        {
            drag.over_self = false;
            drag.hover_target = None;
            drag.hovered_tab = None;
        }
        Task::none()
    }

    pub(super) fn handle_row_left_pressed(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.sync_cursor_pos();
        self.active = side;
        self.dismiss_transient_ui();

        let panel = self.active_panel_mut();
        if idx < panel.entry_count() {
            panel.cursor = idx;
        }
        self.dnd.candidate = Some(DragCandidate {
            side,
            idx,
            origin: self.pointer.last_cursor_pos,
        });
        Task::none()
    }

    pub(super) fn handle_left_pointer_released(&mut self) -> Task<Message> {
        if let Some(candidate) = self.dnd.candidate.take() {
            return self.handle_row_click(candidate.side, candidate.idx);
        }
        if self.dnd.active.as_ref().is_some_and(|d| d.native_started) {
            // Native OS drags complete via `ExternalInboundEvent::Dropped` (self-drop) or
            // `ExternalDragFinished` (external drop / cancel).
            return Task::none();
        }
        if let Some(drag) = self.dnd.active.take()
            && let Some(target) = drag.hover_target
        {
            let dest_dir = target.dest_dir().clone();
            let dst_fs = Arc::clone(&self.panel_tabs(target.side()).active_tab().fs);
            if Self::is_valid_drop_target(&drag.source_fs, &dst_fs, &drag.sources, &dest_dir) {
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
        Task::none()
    }

    pub(super) fn handle_drag_row_hover(&mut self, side: Side, idx: usize) -> bool {
        let Some(source_side) = self.dnd.active.as_ref().map(|d| d.source_side) else {
            return false;
        };
        let target = {
            let panel = self.panel_tabs(side).active_tab();
            panel.visible_entries().nth(idx).and_then(|entry| {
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
        if let Some(drag) = &mut self.dnd.active {
            drag.hover_target = target;
        }
        true
    }

    pub(super) fn handle_row_hover_left(&mut self, side: Side, idx: usize) -> Task<Message> {
        if let Some(drag) = &mut self.dnd.active
            && matches!(&drag.hover_target, Some(DropTarget::Row { side: s, idx: i, .. }) if *s == side && *i == idx)
        {
            drag.hover_target = None;
        }
        Task::none()
    }

    pub(super) fn handle_panel_body_hovered(&mut self, side: Side) -> Task<Message> {
        if let Some(source_side) = self.dnd.active.as_ref().map(|d| d.source_side)
            && side != source_side
        {
            let dest_dir = self.panel_tabs(side).active_tab().cwd.clone();
            if let Some(drag) = &mut self.dnd.active
                && !matches!(&drag.hover_target, Some(DropTarget::Row { side: s, .. }) if *s == side)
            {
                drag.hover_target = Some(DropTarget::Panel { side, dest_dir });
            }
        }
        Task::none()
    }

    pub(super) fn handle_panel_body_hover_left(&mut self, side: Side) -> Task<Message> {
        if let Some(drag) = &mut self.dnd.active
            && matches!(&drag.hover_target, Some(DropTarget::Panel { side: s, .. }) if *s == side)
        {
            drag.hover_target = None;
        }
        Task::none()
    }

    pub(super) fn handle_tab_drag_hover(&mut self, side: Side, idx: usize) -> Task<Message> {
        let is_active_tab = self.panel_tabs(side).active == idx;
        if !is_active_tab
            && let Some(drag) = &mut self.dnd.active
        {
            let already_same =
                matches!(drag.hovered_tab, Some((s, i, _)) if s == side && i == idx);
            if !already_same {
                drag.hovered_tab = Some((side, idx, Instant::now()));
            }
        }
        Task::none()
    }

    pub(super) fn handle_tab_drag_leave(&mut self, side: Side, idx: usize) -> Task<Message> {
        if let Some(drag) = &mut self.dnd.active
            && matches!(drag.hovered_tab, Some((s, i, _)) if s == side && i == idx)
        {
            drag.hovered_tab = None;
        }
        Task::none()
    }

    pub(super) fn handle_drag_tab_hover_tick(&mut self) -> Task<Message> {
        let switch_from_active = self.dnd.active.as_ref().and_then(|d| {
            let (side, idx, started) = d.hovered_tab?;
            (started.elapsed() >= TAB_HOVER_DWELL).then_some((side, idx))
        });
        let switch_from_external = self.dnd.external_hover.as_ref().and_then(|h| {
            let (side, idx, started) = h.hovered_tab?;
            (started.elapsed() >= TAB_HOVER_DWELL).then_some((side, idx))
        });
        let Some((side, idx)) = switch_from_active.or(switch_from_external) else {
            return Task::none();
        };

        if let Some(drag) = &mut self.dnd.active {
            drag.hovered_tab = None;
            drag.hover_target = None;
        }
        if let Some(hover) = &mut self.dnd.external_hover {
            hover.hovered_tab = None;
            hover.hover_target = None;
        }
        let changed = self.panel_tabs_mut(side).select(idx);
        if changed {
            let tab = self.panel_tabs(side).active_tab();
            let tab_id = tab.id;
            let target = tab.cwd.clone();
            let reload = self.start_load_tab(
                side,
                tab_id,
                target,
                LoadMode::Reload {
                    select_name: None,
                    scroll_into_view: false,
                    preserve_error: false,
                },
            );
            return Task::batch([reload, self.measure_drop_zones()]);
        }
        Task::none()
    }

    pub(super) fn handle_cursor_moved(&mut self, position: Point) -> Task<Message> {
        self.pointer.last_cursor_pos = position;
        if self.dnd.active.is_some() {
            return Task::none();
        }
        if let Some(candidate) = self.dnd.candidate {
            let dx = position.x - candidate.origin.x;
            let dy = position.y - candidate.origin.y;
            if (dx * dx + dy * dy).sqrt() >= DRAG_THRESHOLD_PX {
                self.dnd.candidate = None;
                let (panel_fs, sources, label) = {
                    let panel = self.panel_tabs(candidate.side).active_tab();
                    let Some(entry) = panel.visible_entries().nth(candidate.idx) else {
                        return Task::none();
                    };
                    if entry.kind == EntryKind::Parent {
                        return Task::none();
                    }
                    let (sources, label) = if panel.marked.contains(&entry.path) {
                        let list: Vec<PathBuf> = panel
                            .visible_entries()
                            .filter(|e| {
                                e.kind != EntryKind::Parent && panel.marked.contains(&e.path)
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
                    (Arc::clone(&panel.fs), sources, label)
                };
                if !sources.is_empty() {
                    let local_paths: Option<Vec<PathBuf>> =
                        if self.dnd.platform.supports_native_drag() {
                            sources.iter().map(|p| panel_fs.local_path(p)).collect()
                        } else {
                            None
                        };
                    let native_started = local_paths.is_some();
                    self.dnd.self_drop_handled = false;
                    self.dnd.active = Some(ActiveDrag {
                        source_side: candidate.side,
                        source_fs: panel_fs,
                        sources,
                        label,
                        hover_target: None,
                        hovered_tab: None,
                        native_started,
                        over_self: true,
                        native_is_move: None,
                    });
                    if let Some(paths) = local_paths {
                        let measure = self.measure_drop_zones();
                        let start = self.start_native_outbound_drag(paths);
                        return Task::batch([measure, start]);
                    }
                }
            }
        }
        Task::none()
    }

    pub(super) fn handle_external_drag_finished(
        &mut self,
        outcome: ExternalDragOutcome,
    ) -> Task<Message> {
        let self_handled = std::mem::take(&mut self.dnd.self_drop_handled);
        if matches!(outcome, ExternalDragOutcome::Unsupported(_)) {
            if let Some(drag) = &mut self.dnd.active
                && drag.native_started
            {
                // Platform backend could not start a native drag; fall back cleanly to in-app drag.
                drag.native_started = false;
                drag.over_self = true;
            }
            return Task::none();
        }
        self.dnd.active = None;
        if !self_handled && matches!(outcome, ExternalDragOutcome::Moved) {
            return self.reload_all_tabs(false, None);
        }
        Task::none()
    }

    fn apply_hit_to_active_drag(&mut self, pos: Point) {
        let Some(source_side) = self.dnd.active.as_ref().map(|d| d.source_side) else {
            return;
        };
        let hit = self.hit_test_drop_target(pos, Some(source_side));
        let is_active_tab = match hit {
            HitResult::Tab(side, idx) => self.panel_tabs(side).active == idx,
            _ => false,
        };
        if let Some(drag) = &mut self.dnd.active {
            drag.over_self = true;
            match hit {
                HitResult::Tab(side, idx) => {
                    drag.hover_target = None;
                    if !is_active_tab {
                        let already_same =
                            matches!(drag.hovered_tab, Some((s, i, _)) if s == side && i == idx);
                        if !already_same {
                            drag.hovered_tab = Some((side, idx, Instant::now()));
                        }
                    } else {
                        drag.hovered_tab = None;
                    }
                }
                HitResult::Target(target) => {
                    drag.hover_target = Some(target);
                    drag.hovered_tab = None;
                }
                HitResult::None => {
                    drag.hover_target = None;
                    drag.hovered_tab = None;
                }
            }
        }
    }

    fn apply_hit_to_external_hover(&mut self, pos: Point) {
        let hit = self.hit_test_drop_target(pos, None);
        let is_active_tab = match hit {
            HitResult::Tab(side, idx) => self.panel_tabs(side).active == idx,
            _ => false,
        };
        let fallback_side = if pos.x >= self.windows.width * 0.5 {
            Side::Right
        } else {
            Side::Left
        };
        if let Some(hover) = &mut self.dnd.external_hover {
            hover.pos = Some(pos);
            match hit {
                HitResult::Tab(side, idx) => {
                    hover.target_side = side;
                    hover.hover_target = None;
                    if !is_active_tab {
                        let already_same =
                            matches!(hover.hovered_tab, Some((s, i, _)) if s == side && i == idx);
                        if !already_same {
                            hover.hovered_tab = Some((side, idx, Instant::now()));
                        }
                    } else {
                        hover.hovered_tab = None;
                    }
                }
                HitResult::Target(target) => {
                    hover.target_side = target.side();
                    hover.hover_target = Some(target);
                    hover.hovered_tab = None;
                }
                HitResult::None => {
                    hover.target_side = fallback_side;
                    hover.hover_target = None;
                    hover.hovered_tab = None;
                }
            }
        }
    }

    pub(super) fn handle_external_inbound(&mut self, evt: ExternalInboundEvent) -> Task<Message> {
        // Native-first self-drag: route inbound events from our own OS drag back into
        // `ActiveDrag` so folder/tab/panel targeting and the floating badge stay seamless.
        if self.dnd.active.as_ref().is_some_and(|d| d.native_started) {
            match evt {
                ExternalInboundEvent::Hovered { pos, .. } => {
                    if let Some(p) = pos {
                        self.pointer.last_cursor_pos = p;
                        self.apply_hit_to_active_drag(p);
                    } else if let Some(drag) = &mut self.dnd.active {
                        drag.over_self = true;
                    }
                    return Task::none();
                }
                ExternalInboundEvent::Motion { pos } => {
                    self.pointer.last_cursor_pos = pos;
                    self.apply_hit_to_active_drag(pos);
                    return Task::none();
                }
                ExternalInboundEvent::ActionChanged { is_move } => {
                    if let Some(drag) = &mut self.dnd.active {
                        drag.native_is_move = Some(is_move);
                    }
                    return Task::none();
                }
                ExternalInboundEvent::PathsResolved { .. } => {
                    return Task::none();
                }
                ExternalInboundEvent::Left => {
                    if let Some(drag) = &mut self.dnd.active {
                        drag.over_self = false;
                        drag.hover_target = None;
                        drag.hovered_tab = None;
                    }
                    return Task::none();
                }
                ExternalInboundEvent::Dropped { pos, .. } => {
                    let Some(drag) = self.dnd.active.take() else {
                        return Task::none();
                    };
                    self.dnd.self_drop_handled = true;
                    let resolved_target = pos
                        .and_then(|p| match self.hit_test_drop_target(p, Some(drag.source_side)) {
                            HitResult::Target(t) => Some(t),
                            _ => None,
                        })
                        .or(drag.hover_target);
                    if let Some(target) = resolved_target {
                        let dest_dir = target.dest_dir().clone();
                        let dst_fs = Arc::clone(&self.panel_tabs(target.side()).active_tab().fs);
                        if Self::is_valid_drop_target(
                            &drag.source_fs,
                            &dst_fs,
                            &drag.sources,
                            &dest_dir,
                        ) {
                            let is_move = drag
                                .native_is_move
                                .unwrap_or_else(|| self.modifiers.shift());
                            let kind = if is_move {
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
                    return Task::none();
                }
            }
        }

        // Genuine external inbound drag from another application.
        match evt {
            ExternalInboundEvent::Hovered { paths, pos } => {
                let is_new = self.dnd.external_hover.is_none();
                let target_side = match pos {
                    Some(p) if p.x >= self.windows.width * 0.5 => Side::Right,
                    Some(_) => Side::Left,
                    None => self.active,
                };
                if let Some(hover) = &mut self.dnd.external_hover {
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
                    self.dnd.external_hover = Some(ExternalHoverState {
                        paths,
                        label,
                        target_side,
                        pos,
                        hover_target: None,
                        hovered_tab: None,
                        native_is_move: None,
                    });
                }
                if let Some(p) = pos {
                    self.apply_hit_to_external_hover(p);
                }
                if is_new {
                    self.measure_drop_zones()
                } else {
                    Task::none()
                }
            }
            ExternalInboundEvent::Motion { pos } => {
                self.apply_hit_to_external_hover(pos);
                Task::none()
            }
            ExternalInboundEvent::ActionChanged { is_move } => {
                if let Some(hover) = &mut self.dnd.external_hover {
                    hover.native_is_move = Some(is_move);
                }
                Task::none()
            }
            ExternalInboundEvent::PathsResolved { paths } => {
                if let Some(hover) = &mut self.dnd.external_hover {
                    hover.label = format_external_hover_label(&paths);
                    hover.paths = paths;
                }
                Task::none()
            }
            ExternalInboundEvent::Left => {
                self.dnd.external_hover = None;
                Task::none()
            }
            ExternalInboundEvent::Dropped { paths, pos } => {
                let prev_hover = self.dnd.external_hover.take();
                let resolved_target = pos
                    .and_then(|p| match self.hit_test_drop_target(p, None) {
                        HitResult::Target(t) => Some(t),
                        _ => None,
                    })
                    .or_else(|| prev_hover.as_ref().and_then(|h| h.hover_target.clone()));
                let target_side = resolved_target
                    .as_ref()
                    .map(DropTarget::side)
                    .unwrap_or_else(|| match pos {
                        Some(p) if p.x >= self.windows.width * 0.5 => Side::Right,
                        Some(_) => Side::Left,
                        None => prev_hover
                            .as_ref()
                            .map(|h| h.target_side)
                            .unwrap_or(self.active),
                    });
                let was_empty = self.dnd.pending_external_drops.is_empty();
                self.dnd.pending_external_drops.extend(paths);
                self.dnd.pending_external_drop_side = Some(target_side);
                if was_empty && !self.dnd.pending_external_drops.is_empty() {
                    let dropped = std::mem::take(&mut self.dnd.pending_external_drops);
                    let side = self
                        .dnd
                        .pending_external_drop_side
                        .take()
                        .unwrap_or(self.active);
                    let dest_dir = resolved_target
                        .map(|t| t.dest_dir().clone())
                        .unwrap_or_else(|| self.panel_tabs(side).active_tab().cwd.clone());
                    let dst_fs = Arc::clone(&self.panel_tabs(side).active_tab().fs);
                    let is_move = prev_hover
                        .and_then(|h| h.native_is_move)
                        .unwrap_or_else(|| self.modifiers.shift());
                    let kind = if is_move {
                        FileOpKind::Move
                    } else {
                        FileOpKind::Copy
                    };
                    return self.start_file_op_between(
                        Arc::clone(self.mounts.local_fs()),
                        dst_fs,
                        kind,
                        dropped,
                        dest_dir,
                    );
                }
                Task::none()
            }
        }
    }
}
