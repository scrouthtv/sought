use super::dnd::DropTarget;
use super::message::{Message, Side, TopMenu};
use super::Sought;
use crate::ui::chrome::{
    view_about_window, view_command_help_window, view_configuration_dropdown, view_conflict_window,
    view_console_bar, view_dialog_window, view_edit_dropdown, view_help_dropdown, view_icon_bar,
    view_mark_dropdown, view_menu_bar, view_progress_window,
};
use crate::ui::context_menu::{
    view_context_menu, view_drag_badge, view_drive_context_menu, view_history_dropdown,
    view_hold_indicator, view_properties_window, view_tab_context_menu,
};
use crate::ui::options::{view_options_window, OptionsViewState};
use crate::ui::panel::{view_panel, DragViewState};
use iced::advanced::layout;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Layout, Shell};
use iced::widget::{column, mouse_area, row, stack};
use iced::{event, mouse, window, Element, Length, Padding, Point, Rectangle, Size, Vector};
use sought_preview::PreviewHostMode;

impl Sought {
    pub fn view(&self, window: window::Id) -> Element<'_, Message> {
        if Some(window) == self.windows.about {
            return view_about_window(self.appearance.palette, &self.appearance.icons);
        }
        if Some(window) == self.windows.command_help {
            return view_command_help_window(
                self.config.command_line.execution_mode,
                self.appearance.palette,
            );
        }
        if let Some((id, entry)) = &self.windows.properties
            && window == *id {
                return view_properties_window(entry, self.appearance.palette);
            }
        if Some(window) == self.windows.options.window {
            let base_palette = self
                .appearance
                .base_palette(self.config.color.theme_mode);
            return view_options_window(OptionsViewState {
                selected: self.windows.options.category,
                expanded: &self.windows.options.expanded_categories,
                color_inputs: &self.windows.options.color_inputs,
                dropdown_reset_gen: self.windows.options.dropdown_reset_gen,
                config: &self.config,
                config_warnings: &self.config_warnings,
                config_error: self.config_error.as_deref(),
                palette: self.appearance.palette,
                base_palette,
            });
        }
        if let Some((id, dialog)) = &self.dialog
            && window == *id {
                return view_dialog_window(dialog, self.appearance.palette);
            }
        if let Some(active) = &self.active_op
            && window == active.window_id
        {
            if let Some(conflict) = &active.progress.conflict {
                let selected = super::dialogs::CONFLICT_OPTIONS[active.conflict_selected];
                return view_conflict_window(
                    conflict,
                    selected,
                    self.appearance.palette,
                    &self.appearance.icons,
                );
            }
            return view_progress_window(&active.progress, self.appearance.palette);
        }
        if let Some(previewer) = self.preview.windows.get(&window) {
            return previewer
                .view(
                    self.appearance.palette,
                    PreviewHostMode::Standalone,
                    &self.config.fonts.previewer,
                )
                .map(move |m| Message::PreviewWindow(window, m));
        }

        let menu_bar = view_menu_bar(
            self.appearance.palette,
            self.menus.open,
            &self.config.fonts.toolbar,
        );
        let icon_bar = view_icon_bar(
            self.appearance.palette,
            &self.appearance.icons,
            self.preview.is_quick_view_active(),
            &self.config.fonts.toolbar,
        );

        let browsing = &self.config.file_browsing;
        let show_drive_bar = self.config.drives.show_drive_bar;
        let drag_view_for = |side: Side| {
            let panel_fs = &self.panel_tabs(side).active_tab().fs;
            let hovered_row_target = self
                .dnd
                .active
                .as_ref()
                .filter(|d| d.over_self)
                .and_then(|d| match &d.hover_target {
                    Some(DropTarget::Row { side: s, idx, dest_dir })
                        if *s == side
                            && Self::is_valid_drop_target(
                                &d.source_fs,
                                panel_fs,
                                &d.sources,
                                dest_dir,
                            ) =>
                    {
                        Some(*idx)
                    }
                    _ => None,
                })
                .or_else(|| {
                    self.dnd.external_hover.as_ref().and_then(|h| match &h.hover_target {
                        Some(DropTarget::Row { side: s, idx, .. }) if *s == side => Some(*idx),
                        _ => None,
                    })
                });
            let is_panel_drop_target = self.dnd.active.as_ref().is_some_and(|d| {
                d.over_self
                    && matches!(&d.hover_target, Some(DropTarget::Panel { side: s, dest_dir }) if *s == side && Self::is_valid_drop_target(&d.source_fs, panel_fs, &d.sources, dest_dir))
            }) || self.dnd.external_hover.as_ref().is_some_and(|h| {
                match &h.hover_target {
                    Some(DropTarget::Panel { side: s, .. }) => *s == side,
                    Some(DropTarget::Row { .. }) => false,
                    None => h.target_side == side,
                }
            });
            let hovered_tab = self
                .dnd
                .active
                .as_ref()
                .filter(|d| d.over_self)
                .and_then(|d| match d.hovered_tab {
                    Some((s, idx, _)) if s == side => Some(idx),
                    _ => None,
                })
                .or_else(|| {
                    self.dnd.external_hover.as_ref().and_then(|h| match h.hovered_tab {
                        Some((s, idx, _)) if s == side => Some(idx),
                        _ => None,
                    })
                });
            DragViewState {
                is_dragging: self.dnd.active.as_ref().is_some_and(|d| d.over_self),
                hovered_row_target,
                is_panel_drop_target,
                hovered_tab,
                track_row_hover: self.dnd.active.as_ref().is_some_and(|d| !d.native_started)
                    || self.pointer.right_drag.is_some()
                    || self.config.file_browsing.open_on_single_click,
            }
        };
        let qv_focused = self.preview.is_quick_view_focused();
        let left_slot: Element<'_, Message> = if let Some(qv) = &self.preview.quick_view
            && self.active == Side::Right
        {
            mouse_area(
                qv.previewer
                    .view(
                        self.appearance.palette,
                        PreviewHostMode::Inline { focused: qv.focused },
                        &self.config.fonts.previewer,
                    )
                    .map(Message::QuickView),
            )
            .on_press(Message::QuickViewFocused)
            .into()
        } else {
            view_panel(
                Side::Left,
                &self.left,
                self.active == Side::Left && !qv_focused,
                self.appearance.palette,
                &self.appearance.icons,
                browsing,
                show_drive_bar,
                &self.drives,
                drag_view_for(Side::Left),
                self.history_dropdown.map(|(s, _)| s) == Some(Side::Left),
                self.clipboard.cut_paths_for(&self.left.active_tab().fs),
                &self.config.fonts.file_list,
            )
        };
        let right_slot: Element<'_, Message> = if let Some(qv) = &self.preview.quick_view
            && self.active == Side::Left
        {
            mouse_area(
                qv.previewer
                    .view(
                        self.appearance.palette,
                        PreviewHostMode::Inline { focused: qv.focused },
                        &self.config.fonts.previewer,
                    )
                    .map(Message::QuickView),
            )
            .on_press(Message::QuickViewFocused)
            .into()
        } else {
            view_panel(
                Side::Right,
                &self.right,
                self.active == Side::Right && !qv_focused,
                self.appearance.palette,
                &self.appearance.icons,
                browsing,
                show_drive_bar,
                &self.drives,
                drag_view_for(Side::Right),
                self.history_dropdown.map(|(s, _)| s) == Some(Side::Right),
                self.clipboard.cut_paths_for(&self.right.active_tab().fs),
                &self.config.fonts.file_list,
            )
        };

        let panels = row![left_slot, right_slot]
            .spacing(6)
            .padding(6)
            .width(Length::Fill)
            .height(Length::Fill);

        let active_cwd = self.active_panel().cwd.to_string_lossy().into_owned();
        let console_bar = view_console_bar(&active_cwd, &self.console, self.appearance.palette);

        let content: Element<'_, Message> = column![icon_bar, panels, console_bar]
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::ZERO)
            .into();

        let win_size = Size::new(self.windows.width, self.windows.height);

        let content_with_menu: Element<'_, Message> = match self.menus.open {
            Some(TopMenu::Edit) => {
                stack![content, view_edit_dropdown(self.appearance.palette)].into()
            }
            Some(TopMenu::Mark) => stack![
                content,
                view_mark_dropdown(
                    self.appearance.palette,
                    self.config.file_browsing.quick_filter_hide_non_matching
                )
            ]
            .into(),
            Some(TopMenu::Configuration) => {
                stack![content, view_configuration_dropdown(self.appearance.palette)].into()
            }
            Some(TopMenu::Help) => {
                stack![content, view_help_dropdown(self.appearance.palette)].into()
            }
            None => content,
        };

        let with_menu: Element<'_, Message> = column![menu_bar, content_with_menu]
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding::ZERO)
            .into();

        let main_view: Element<'_, Message> = if let Some(menu) = &self.menus.context {
            stack![with_menu, view_context_menu(menu, win_size, self.appearance.palette, self.mounts.has_providers())].into()
        } else if let Some(menu) = &self.menus.tab_context {
            stack![
                with_menu,
                view_tab_context_menu(menu, win_size, self.appearance.palette)
            ]
            .into()
        } else if let Some(menu) = &self.menus.drive_context {
            stack![
                with_menu,
                view_drive_context_menu(menu, win_size, self.appearance.palette)
            ]
            .into()
        } else if let Some((side, top_y)) = self.history_dropdown {
            let history = &self.panel_tabs(side).active_tab().history;
            stack![
                with_menu,
                view_history_dropdown(side, history, top_y, win_size, self.appearance.palette)
            ]
            .into()
        } else if let Some(drag) = self.dnd.active.as_ref().filter(|d| d.over_self) {
            let valid_target = drag.hover_target.as_ref().is_some_and(|t| {
                let dst_fs = &self.panel_tabs(t.side()).active_tab().fs;
                Self::is_valid_drop_target(&drag.source_fs, dst_fs, &drag.sources, t.dest_dir())
            });
            let is_move = drag
                .native_is_move
                .unwrap_or_else(|| self.modifiers.shift());
            stack![
                with_menu,
                view_drag_badge(
                    self.pointer.last_cursor_pos,
                    &drag.label,
                    is_move,
                    valid_target,
                    win_size,
                    self.appearance.palette,
                )
            ]
            .into()
        } else if let Some(hover) = &self.dnd.external_hover {
            let badge_pos = hover.pos.unwrap_or_else(|| {
                let x = match hover.target_side {
                    Side::Left => (win_size.width * 0.25 - 90.0).max(8.0),
                    Side::Right => (win_size.width * 0.75 - 90.0).max(8.0),
                };
                Point::new(x, 96.0)
            });
            let is_move = hover
                .native_is_move
                .unwrap_or_else(|| self.modifiers.shift());
            stack![
                with_menu,
                view_drag_badge(
                    badge_pos,
                    &hover.label,
                    is_move,
                    true,
                    win_size,
                    self.appearance.palette,
                )
            ]
            .into()
        } else if let Some(drag) = self.pointer.right_drag {
            if !drag.moved && drag.hold_progress > 0.0 {
                stack![
                    with_menu,
                    view_hold_indicator(
                        self.pointer.last_cursor_pos,
                        drag.hold_progress,
                        win_size,
                        self.appearance.palette
                    )
                ]
                .into()
            } else {
                with_menu
            }
        } else {
            with_menu
        };

        if self.pointer.is_opening_file() {
            Element::new(CursorOverride::new(
                main_view,
                mouse::Interaction::Progress,
            ))
        } else {
            main_view
        }
    }
}

/// Transparent wrapper that overrides the window cursor without affecting
/// layout, rendering, or event hit-testing (unlike stacking a `mouse_area`,
/// which causes `stack::update` to levitate the cursor for lower children).
struct CursorOverride<'a, Message> {
    content: Element<'a, Message>,
    interaction: mouse::Interaction,
}

impl<'a, Message> CursorOverride<'a, Message> {
    fn new(content: Element<'a, Message>, interaction: mouse::Interaction) -> Self {
        Self {
            content,
            interaction,
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for CursorOverride<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<widget::Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut widget::Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &event::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            self.interaction
        } else {
            self.content
                .as_widget()
                .mouse_interaction(tree, layout, cursor, viewport, renderer)
        }
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}
