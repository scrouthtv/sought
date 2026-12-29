use super::dialogs::Dialog;
use super::message::{Message, Side};
use super::Sought;
use crate::ui::panel::ROW_HEIGHT;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::{window, Point, Task};
use sought_config::ResizableColumn;
use sought_fs::{EntryKind, FileEntry};
use std::time::{Duration, Instant};

const TOUCHPAD_SCROLL_MULTIPLIER: f32 = 3.0;
const RIGHT_HOLD_DURATION: Duration = Duration::from_secs(1);
pub(super) const RIGHT_HOLD_TICK: Duration = Duration::from_millis(33);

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
}

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub side: Side,
    pub position: Point,
    pub target_entry: Option<FileEntry>,
    pub new_submenu_open: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ColResizeState {
    col: ResizableColumn,
    dir: f32,
    start_x: Option<f32>,
    start_width: u32,
}

impl Sought {
    pub(super) fn handle_row_click(&mut self, side: Side, idx: usize) -> Task<Message> {
        self.active = side;
        self.dismiss_transient_ui();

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
            .map(|(s, i, t)| {
                s == side && i == idx && now.duration_since(t) <= double_click_window()
            })
            .unwrap_or(false);

        if is_double_click {
            self.last_click = None;
            return self.enter_selected();
        } else {
            self.last_click = Some((side, idx, now));
        }

        Task::none()
    }

    pub(super) fn handle_row_middle_clicked(&mut self, side: Side, idx: usize) -> Task<Message> {
        let entry = self
            .panel_tabs(side)
            .active_tab()
            .entries
            .get(idx)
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

    pub(super) fn handle_row_hovered(&mut self, side: Side, idx: usize) -> Task<Message> {
        if self.handle_drag_row_hover(side, idx) {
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
            self.sync_cursor_pos();
            if let Some(suppressed_pos) = self.hover_suppressed_at {
                if (self.last_cursor_pos.x - suppressed_pos.x).abs() < 1.0
                    && (self.last_cursor_pos.y - suppressed_pos.y).abs() < 1.0
                {
                    return Task::none();
                }
                self.hover_suppressed_at = None;
            }
            let panel = self.active_panel_mut();
            if idx < panel.entries.len() {
                panel.cursor = idx;
            }
        }
        Task::none()
    }

    pub(super) fn handle_touchpad_scrolled(&mut self, id: window::Id, delta_y: f32) -> Task<Message> {
        if id != self.main_window || delta_y.abs() < f32::EPSILON {
            return Task::none();
        }
        self.sync_cursor_pos();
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

    pub(super) fn handle_right_hold_tick(&mut self) -> Task<Message> {
        let Some(mut drag) = self.right_drag else {
            return Task::none();
        };
        if drag.moved {
            return Task::none();
        }
        let progress = (drag.started_at.elapsed().as_secs_f32()
            / RIGHT_HOLD_DURATION.as_secs_f32())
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

    pub(super) fn handle_context_open_in_new_tab(&mut self) -> Task<Message> {
        let Some(menu) = self.context_menu.take() else {
            return Task::none();
        };
        if let Some(entry) = menu.target_entry
            && entry.kind.is_dir_like() {
                return self.open_path_in_new_tab(menu.side, entry.path);
            }
        Task::none()
    }

    pub(super) fn handle_context_open_with(&mut self) -> Task<Message> {
        let Some(menu) = self.context_menu.take() else {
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
        let Some(menu) = self.context_menu.take() else {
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
        let Some(menu) = self.context_menu.take() else {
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
        self.col_resize = Some(ColResizeState {
            col,
            dir,
            start_x: None,
            start_width,
        });
        Task::none()
    }

    pub(super) fn handle_column_resize_move(&mut self, x: f32) -> Task<Message> {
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

    pub(super) fn handle_column_resize_end(&mut self) -> Task<Message> {
        if self.col_resize.take().is_some() {
            return self.persist_config();
        }
        Task::none()
    }
}
