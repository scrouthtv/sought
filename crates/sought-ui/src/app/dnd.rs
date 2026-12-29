use super::message::{LoadMode, Message, Side};
use super::Sought;
use crate::dnd::{DndPlatform, ExternalDragOutcome, ExternalInboundEvent};
use iced::{window, Point, Task};
use sought_fs::{EntryKind, FileOpKind, FileSystem, LocalFs};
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

pub struct DndState {
    pub(super) platform: Arc<dyn DndPlatform>,
    pub(super) candidate: Option<DragCandidate>,
    pub(super) active: Option<ActiveDrag>,
    pub(super) external_hover: Option<ExternalHoverState>,
    pub(super) pending_external_drops: Vec<PathBuf>,
    pub(super) pending_external_drop_side: Option<Side>,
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
        }
    }

    pub fn active_drag(&self) -> Option<&ActiveDrag> {
        self.active.as_ref()
    }

    pub fn external_hover(&self) -> Option<&ExternalHoverState> {
        self.external_hover.as_ref()
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.candidate.is_some() || self.active.is_some()
    }

    pub(super) fn has_hovered_tab(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|d| d.hovered_tab.is_some())
    }

    pub(super) fn cancel(&mut self) {
        self.candidate = None;
        self.active = None;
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

    pub(super) fn handoff_outbound_drag(&mut self) -> Task<Message> {
        let Some(drag) = self.dnd.active.take() else {
            return Task::none();
        };
        let Some(paths): Option<Vec<PathBuf>> = drag
            .sources
            .iter()
            .map(|p| drag.source_fs.local_path(p))
            .collect()
        else {
            return Task::none();
        };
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

    pub(super) fn handle_row_left_pressed(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.sync_cursor_pos();
        self.active = side;
        self.dismiss_transient_ui();

        let panel = self.active_panel_mut();
        if idx < panel.entries.len() {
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
        if let Some(drag) = self.dnd.active.take()
            && let Some(target) = drag.hover_target {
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
            && side != source_side {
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
            && let Some(drag) = &mut self.dnd.active {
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
            && matches!(drag.hovered_tab, Some((s, i, _)) if s == side && i == idx) {
                drag.hovered_tab = None;
            }
        Task::none()
    }

    pub(super) fn handle_drag_tab_hover_tick(&mut self) -> Task<Message> {
        let switch_to = self.dnd.active.as_ref().and_then(|d| {
            let (side, idx, started) = d.hovered_tab?;
            if started.elapsed() >= TAB_HOVER_DWELL {
                Some((side, idx))
            } else {
                None
            }
        });
        if let Some((side, idx)) = switch_to {
            if let Some(drag) = &mut self.dnd.active {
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

    pub(super) fn handle_cursor_moved(&mut self, position: Point) -> Task<Message> {
        self.pointer.last_cursor_pos = position;
        if self.dnd.active.is_some() {
            // On Wayland, holding the mouse button creates an implicit grab so the
            // compositor keeps sending motion events outside the window bounds instead
            // of `CursorLeft`. Detect crossing the window boundary here so outbound
            // OS drag handoff triggers reliably across all compositors.
            let outside = position.x <= 0.0
                || position.y <= 0.0
                || (self.windows.width > 0.0 && position.x >= self.windows.width - 1.0)
                || (self.windows.height > 0.0 && position.y >= self.windows.height - 1.0);
            if outside {
                return self.handoff_outbound_drag();
            }
            return Task::none();
        }
        if let Some(candidate) = self.dnd.candidate {
            let dx = position.x - candidate.origin.x;
            let dy = position.y - candidate.origin.y;
            if (dx * dx + dy * dy).sqrt() >= DRAG_THRESHOLD_PX {
                self.dnd.candidate = None;
                let panel = self.panel_tabs(candidate.side).active_tab();
                if let Some(entry) = panel.entries.get(candidate.idx)
                    && entry.kind != EntryKind::Parent {
                        let (sources, label) = if panel.marked.contains(&entry.path) {
                            let list: Vec<PathBuf> = panel
                                .entries
                                .iter()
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
                        if !sources.is_empty() {
                            self.dnd.active = Some(ActiveDrag {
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
        Task::none()
    }

    pub(super) fn handle_external_drag_finished(
        &mut self,
        outcome: ExternalDragOutcome,
    ) -> Task<Message> {
        if matches!(outcome, ExternalDragOutcome::Moved) {
            return self.reload_all_tabs(false, None);
        }
        Task::none()
    }

    pub(super) fn handle_external_inbound(&mut self, evt: ExternalInboundEvent) -> Task<Message> {
        match evt {
            ExternalInboundEvent::Hovered { paths, pos } => {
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
                    });
                }
                Task::none()
            }
            ExternalInboundEvent::Motion { pos } => {
                if let Some(hover) = &mut self.dnd.external_hover {
                    hover.pos = Some(pos);
                    hover.target_side = if pos.x >= self.windows.width * 0.5 {
                        Side::Right
                    } else {
                        Side::Left
                    };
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
                self.dnd.external_hover = None;
                let target_side = match pos {
                    Some(p) if p.x >= self.windows.width * 0.5 => Side::Right,
                    Some(_) => Side::Left,
                    None => self.active,
                };
                let was_empty = self.dnd.pending_external_drops.is_empty();
                self.dnd.pending_external_drops.extend(paths);
                self.dnd.pending_external_drop_side = Some(target_side);
                if was_empty && !self.dnd.pending_external_drops.is_empty() {
                    let dropped = std::mem::take(&mut self.dnd.pending_external_drops);
                    let side = self.dnd.pending_external_drop_side.take().unwrap_or(self.active);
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
        }
    }
}
