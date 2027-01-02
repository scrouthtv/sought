use super::load_cursor_pos;
use super::dialogs::Dialog;
use super::message::{Message, Side};
use super::Sought;
use crate::ui::panel::row_height_for_font_size;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::{window, Point, Task};
use sought_config::ResizableColumn;
use sought_config::RightClickMode;
use sought_fs::{EntryKind, FileEntry};
use std::time::{Duration, Instant};

const TOUCHPAD_SCROLL_MULTIPLIER: f32 = 3.0;
pub(super) const RIGHT_HOLD_TICK: Duration = Duration::from_millis(33);
pub(super) const LAUNCH_CURSOR_GRACE: Duration = Duration::from_millis(1200);
pub(super) const LAUNCH_CURSOR_TICK: Duration = Duration::from_millis(100);

fn double_click_window() -> Duration {
    #[cfg(windows)]
    {
        let ms = unsafe {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime()
        };
        if ms > 0 {
            return Duration::from_millis((ms as u64).clamp(100, 2000));
        }
    }
    Duration::from_millis(400)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RightDragState {
    pub(super) side: Side,
    pub(super) mark: bool,
    pub(super) last_idx: usize,
    pub(super) started_at: Instant,
    pub(super) hold_progress: f32,
    pub(super) moved: bool,
    pub(super) instant_menu: bool,
}

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub side: Side,
    pub position: Point,
    pub target_entry: Option<FileEntry>,
    pub new_submenu_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabContextMenuState {
    pub side: Side,
    pub tab_idx: usize,
    pub position: Point,
    pub locked: bool,
    pub can_close: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ColResizeState {
    col: ResizableColumn,
    dir: f32,
    start_x: Option<f32>,
    start_width: u32,
}

pub(super) struct PointerState {
    pub(super) last_click: Option<(Side, usize, Instant)>,
    pub(super) last_tab_click: Option<(Side, usize, Instant)>,
    pub(super) right_drag: Option<RightDragState>,
    pub(super) col_resize: Option<ColResizeState>,
    pub(super) last_cursor_pos: Point,
    pub(super) last_cursor_seq: u64,
    pub(super) hover_suppressed_at: Option<Point>,
    pending_launches: usize,
    launch_cursor_until: Option<Instant>,
}

impl PointerState {
    pub(super) fn new() -> Self {
        Self {
            last_click: None,
            last_tab_click: None,
            right_drag: None,
            col_resize: None,
            last_cursor_pos: Point::ORIGIN,
            last_cursor_seq: 0,
            hover_suppressed_at: None,
            pending_launches: 0,
            launch_cursor_until: None,
        }
    }

    pub(super) fn is_opening_file(&self) -> bool {
        self.pending_launches > 0
            || self
                .launch_cursor_until
                .is_some_and(|until| Instant::now() < until)
    }

    pub(super) fn begin_launch(&mut self) {
        self.pending_launches = self.pending_launches.saturating_add(1);
        self.launch_cursor_until = None;
    }

    pub(super) fn finish_launch(&mut self, succeeded: bool) {
        self.pending_launches = self.pending_launches.saturating_sub(1);
        if self.pending_launches == 0 {
            self.launch_cursor_until = succeeded.then(|| Instant::now() + LAUNCH_CURSOR_GRACE);
        }
    }

    pub(super) fn clear_launch_cursor_grace(&mut self) {
        self.launch_cursor_until = None;
    }

    pub(super) fn has_launch_cursor_grace(&self) -> bool {
        self.launch_cursor_until.is_some()
    }

    pub(super) fn tick_launch_cursor(&mut self) {
        if self
            .launch_cursor_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.launch_cursor_until = None;
        }
    }

    pub(super) fn sync_cursor(&mut self, main_window: window::Id) {
        if let Some((pos, seq)) = load_cursor_pos(main_window)
            && seq != self.last_cursor_seq
        {
            self.last_cursor_seq = seq;
            self.last_cursor_pos = pos;
        }
    }

    pub(super) fn suppress_hover(&mut self, main_window: window::Id) {
        self.sync_cursor(main_window);
        self.hover_suppressed_at = Some(self.last_cursor_pos);
    }
}

impl Sought {
    pub(super) fn handle_row_click(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.active = side;
        self.dismiss_transient_ui();

        let has_entry = {
            let panel = self.active_panel_mut();
            if idx < panel.entry_count() {
                panel.cursor = idx;
            }
            panel.cursor_entry().is_some()
        };

        if self.config.file_browsing.open_on_single_click && has_entry {
            self.pointer.last_click = None;
            return self.enter_selected();
        }

        let now = Instant::now();
        let is_double_click = self
            .pointer
            .last_click
            .map(|(s, i, t)| {
                s == side && i == idx && now.duration_since(t) <= double_click_window()
            })
            .unwrap_or(false);

        if is_double_click {
            self.pointer.last_click = None;
            return self.enter_selected();
        } else {
            self.pointer.last_click = Some((side, idx, now));
        }

        self.sync_quick_view()
    }

    pub(super) fn handle_row_middle_clicked(&mut self, side: Side, idx: usize) -> Task<Message> {
        let entry = self
            .panel_tabs(side)
            .active_tab()
            .entry(idx)
            .cloned();
        if let Some(entry) = entry
            && entry.kind.is_dir_like() {
                return self.open_path_in_new_tab(side, entry.path);
            }
        Task::none()
    }

    pub(super) fn handle_row_right_clicked(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.sync_cursor_pos();
        self.active = side;
        self.dismiss_transient_ui();

        let instant_menu =
            self.config.file_browsing.right_click_mode == RightClickMode::InstantMenu;
        let panel = self.active_panel_mut();
        if idx < panel.entry_count() {
            panel.cursor = idx;
            let mark = if instant_menu {
                // Defer marking until the pointer actually moves to another row, so a
                // plain right-click opens the context menu without mutating selection.
                let entry = panel.entry(idx).expect("idx checked in bounds");
                entry.kind == EntryKind::Parent || !panel.marked.contains(&entry.path)
            } else {
                panel.toggle_mark(idx).unwrap_or(true)
            };
            self.pointer.right_drag = Some(RightDragState {
                side,
                mark,
                last_idx: idx,
                started_at: Instant::now(),
                hold_progress: 0.0,
                moved: false,
                instant_menu,
            });
        }
        Task::none()
    }

    pub(super) fn handle_right_drag_ended(&mut self) -> Task<Message> {
        let Some(drag) = self.pointer.right_drag.take() else {
            return Task::none();
        };
        if drag.instant_menu && !drag.moved {
            self.sync_cursor_pos();
            let target_entry = self
                .panel_tabs(drag.side)
                .active_tab()
                .entry(drag.last_idx)
                .cloned();
            self.menus.context = Some(ContextMenuState {
                side: drag.side,
                position: self.pointer.last_cursor_pos,
                target_entry,
                new_submenu_open: false,
            });
        }
        Task::none()
    }

    pub(super) fn handle_row_hovered(&mut self, side: Side, idx: usize) -> Task<Message> {
        if self.handle_drag_row_hover(side, idx) {
            return Task::none();
        }

        if let Some(mut drag) = self.pointer.right_drag {
            if drag.side != side {
                return Task::none();
            }
            let panel = self.panel_tabs_mut(side).active_tab_mut();
            if idx < panel.entry_count() {
                if idx != drag.last_idx {
                    drag.moved = true;
                    drag.hold_progress = 0.0;
                }
                panel.cursor = idx;
                if drag.moved {
                    panel.set_mark_range(drag.last_idx, idx, drag.mark);
                }
                drag.last_idx = idx;
                self.pointer.right_drag = Some(drag);
            }
            return Task::none();
        }

        if self.config.file_browsing.open_on_single_click
            && side == self.active
            && self.menus.open.is_none()
            && self.menus.context.is_none()
            && self.dialog.is_none()
            && self.active_op.is_none()
        {
            self.sync_cursor_pos();
            if let Some(suppressed_pos) = self.pointer.hover_suppressed_at {
                if (self.pointer.last_cursor_pos.x - suppressed_pos.x).abs() < 1.0
                    && (self.pointer.last_cursor_pos.y - suppressed_pos.y).abs() < 1.0
                {
                    return Task::none();
                }
                self.pointer.hover_suppressed_at = None;
            }
            let prev_cursor = self.active_panel().cursor;
            let panel = self.active_panel_mut();
            if idx < panel.entry_count() {
                panel.cursor = idx;
                if idx != prev_cursor && self.config.preview.quick_view_follow_hover {
                    return self.sync_quick_view();
                }
            }
        }
        Task::none()
    }

    pub(super) fn handle_touchpad_scrolled(&mut self, id: window::Id, delta_y: f32) -> Task<Message> {
        if delta_y.abs() < f32::EPSILON {
            return Task::none();
        }
        let extra = -(TOUCHPAD_SCROLL_MULTIPLIER - 1.0) * delta_y;
        if let Some(previewer) = self.preview.windows.get_mut(&id) {
            return previewer
                .scroll_by(extra)
                .map(move |m| Message::PreviewWindow(id, m));
        }
        if id != self.windows.main {
            return Task::none();
        }
        self.sync_cursor_pos();
        let side = if self.pointer.last_cursor_pos.x < self.windows.width * 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        if self.preview.is_quick_view_active() && side != self.active {
            if let Some(qv) = &mut self.preview.quick_view {
                return qv.previewer.scroll_by(extra).map(Message::QuickView);
            }
            return Task::none();
        }
        let fallback_h = self.fallback_viewport_height();
        let row_h = row_height_for_font_size(self.config.fonts.file_list.clamped_size());
        let panel = self.panel_tabs_mut(side).active_tab_mut();
        let view_h = if panel.viewport_height > 0.0 {
            panel.viewport_height
        } else {
            fallback_h
        };
        let max_scroll = (panel.entry_count() as f32 * row_h - view_h).max(0.0);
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

    pub(super) fn handle_right_hold_tick(&mut self) -> Task<Message> {
        let Some(mut drag) = self.pointer.right_drag else {
            return Task::none();
        };
        if drag.moved {
            return Task::none();
        }
        let hold_duration =
            Duration::from_millis(self.config.file_browsing.clamped_right_click_hold_ms() as u64);
        let progress = (drag.started_at.elapsed().as_secs_f32()
            / hold_duration.as_secs_f32())
        .clamp(0.0, 1.0);
        if progress >= 1.0 {
            let panel = self.panel_tabs_mut(drag.side).active_tab_mut();
            // Undo the quick-click mark toggle since the user held for the context menu.
            let target_entry = panel.entry(drag.last_idx).cloned();
            if target_entry
                .as_ref()
                .is_some_and(|e| e.kind != EntryKind::Parent)
            {
                panel.set_mark(drag.last_idx, !drag.mark);
            }
            self.pointer.right_drag = None;
            self.menus.context = Some(ContextMenuState {
                side: drag.side,
                position: self.pointer.last_cursor_pos,
                target_entry,
                new_submenu_open: false,
            });
        } else {
            drag.hold_progress = progress;
            self.pointer.right_drag = Some(drag);
        }
        Task::none()
    }

    pub(super) fn handle_tab_selected(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.active = side;
        self.dismiss_transient_ui();

        let now = Instant::now();
        let is_double_click = self
            .pointer
            .last_tab_click
            .map(|(s, i, t)| {
                s == side && i == idx && now.duration_since(t) <= double_click_window()
            })
            .unwrap_or(false);

        if is_double_click {
            self.pointer.last_tab_click = None;
            return self.handle_tab_close(side, idx);
        }

        self.pointer.last_tab_click = Some((side, idx, now));
        if self.panel_tabs_mut(side).select(idx) {
            let mime_task = self.on_tab_activated(side);
            let save_task = self.persist_session();
            let scroll_task = self.restore_tab_scroll(side);
            let qv_task = self.sync_quick_view();
            return Task::batch([scroll_task, mime_task, save_task, qv_task]);
        }
        Task::none()
    }

    pub(super) fn handle_tab_close(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.dismiss_transient_ui();
        if self.panel_tabs_mut(side).close(idx) {
            let mime_task = self.on_tab_activated(side);
            let save_task = self.persist_session();
            let scroll_task = self.restore_tab_scroll(side);
            return Task::batch([scroll_task, mime_task, save_task]);
        }
        Task::none()
    }

    pub(super) fn handle_tab_right_clicked(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.sync_cursor_pos();
        self.dismiss_transient_ui();
        let tabs = self.panel_tabs(side);
        let Some(tab) = tabs.tabs.get(idx) else {
            return Task::none();
        };
        self.menus.tab_context = Some(TabContextMenuState {
            side,
            tab_idx: idx,
            position: self.pointer.last_cursor_pos,
            locked: tab.locked,
            can_close: tabs.tabs.len() > 1 && !tab.locked,
        });
        Task::none()
    }

    pub(super) fn handle_tab_context_close(&mut self) -> Task<Message> {
        let Some(menu) = self.menus.tab_context.take() else {
            return Task::none();
        };
        self.handle_tab_close(menu.side, menu.tab_idx)
    }

    pub(super) fn handle_tab_context_toggle_lock(&mut self) -> Task<Message> {
        let Some(menu) = self.menus.tab_context.take() else {
            return Task::none();
        };
        if self.panel_tabs_mut(menu.side).toggle_lock(menu.tab_idx).is_some() {
            return self.persist_session();
        }
        Task::none()
    }

    pub(super) fn handle_context_open_in_new_tab(&mut self) -> Task<Message> {
        let Some(menu) = self.menus.context.take() else {
            return Task::none();
        };
        if let Some(entry) = menu.target_entry
            && entry.kind.is_dir_like() {
                return self.open_path_in_new_tab(menu.side, entry.path);
            }
        Task::none()
    }

    pub(super) fn handle_context_open_with(&mut self) -> Task<Message> {
        let Some(menu) = self.menus.context.take() else {
            return Task::none();
        };
        if let Some(entry) = menu.target_entry
            && entry.kind != EntryKind::Parent {
                return self.open_dialog(Dialog::OpenWith {
                    path: entry.path,
                    app: String::new(),
                });
            }
        Task::none()
    }

    pub(super) fn handle_context_delete(&mut self) -> Task<Message> {
        let Some(menu) = self.menus.context.take() else {
            return Task::none();
        };
        self.active = menu.side;
        let targets = self.active_panel().operation_targets();
        if targets.is_empty() {
            if let Some(entry) = menu.target_entry
                && entry.kind != EntryKind::Parent {
                    return self.open_dialog(Dialog::Delete {
                        targets: vec![entry.path],
                    });
                }
            return Task::none();
        }
        self.open_dialog(Dialog::Delete { targets })
    }

    pub(super) fn handle_context_properties(&mut self) -> Task<Message> {
        let Some(menu) = self.menus.context.take() else {
            return Task::none();
        };
        let Some(entry) = menu.target_entry else {
            return Task::none();
        };
        self.open_properties(menu.side, entry)
    }

    pub(super) fn handle_column_resize_start(
        &mut self,
        col: ResizableColumn,
        dir: f32,
    ) -> Task<Message> {
        let start_width = self.config.file_browsing.column_widths.get(col);
        self.pointer.col_resize = Some(ColResizeState {
            col,
            dir,
            start_x: None,
            start_width,
        });
        Task::none()
    }

    pub(super) fn handle_column_resize_move(&mut self, x: f32) -> Task<Message> {
        if let Some(state) = &mut self.pointer.col_resize {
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

    pub(super) fn handle_column_resize_end(&mut self) -> Task<Message> {
        if self.pointer.col_resize.take().is_some() {
            return self.persist_config();
        }
        Task::none()
    }
}
