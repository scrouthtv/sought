use super::dnd::DropTarget;
use super::message::{Message, Side, TopMenu};
use super::Sought;
use crate::ui::chrome::{
    view_about_window, view_configuration_dropdown, view_conflict_window, view_console_bar,
    view_dialog_window, view_help_dropdown, view_icon_bar, view_mark_dropdown, view_menu_bar,
    view_progress_window,
};
use crate::ui::context_menu::{
    view_context_menu, view_drag_badge, view_hold_indicator, view_properties_window,
};
use crate::ui::options::view_options_window;
use crate::ui::panel::{view_panel, DragViewState};
use iced::widget::{column, row, stack};
use iced::{window, Element, Length, Padding, Point, Size};

impl Sought {
    pub fn view(&self, window: window::Id) -> Element<'_, Message> {
        if Some(window) == self.about_window {
            return view_about_window(self.palette, &self.icons);
        }
        if let Some((id, entry)) = &self.properties_window
            && window == *id {
                return view_properties_window(entry, self.palette);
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
        if let Some((id, dialog)) = &self.dialog
            && window == *id {
                return view_dialog_window(dialog, self.palette);
            }
        if let Some(active) = &self.active_op
            && window == active.window_id
        {
            if let Some(conflict) = &active.progress.conflict {
                return view_conflict_window(conflict, self.palette, &self.icons);
            }
            return view_progress_window(&active.progress, self.palette);
        }

        let menu_bar = view_menu_bar(self.palette);
        let icon_bar = view_icon_bar(self.palette, &self.icons);

        let widths = &self.config.file_browsing.column_widths;
        let drag_view_for = |side: Side| {
            let panel_fs = &self.panel_tabs(side).active_tab().fs;
            let hovered_row_target = self.active_drag.as_ref().and_then(|d| match &d.hover_target {
                Some(DropTarget::Row { side: s, idx, dest_dir })
                    if *s == side
                        && Self::is_valid_drop_target(&d.source_fs, panel_fs, &d.sources, dest_dir) =>
                {
                    Some(*idx)
                }
                _ => None,
            });
            let is_panel_drop_target = self.active_drag.as_ref().is_some_and(|d| {
                matches!(&d.hover_target, Some(DropTarget::Panel { side: s, dest_dir }) if *s == side && Self::is_valid_drop_target(&d.source_fs, panel_fs, &d.sources, dest_dir))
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
                track_row_hover: self.active_drag.is_some()
                    || self.right_drag.is_some()
                    || self.config.file_browsing.open_folder_on_single_click,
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
            let valid_target = drag.hover_target.as_ref().is_some_and(|t| {
                let dst_fs = &self.panel_tabs(t.side()).active_tab().fs;
                Self::is_valid_drop_target(&drag.source_fs, dst_fs, &drag.sources, t.dest_dir())
            });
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
