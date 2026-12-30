use super::dialogs::Dialog;
use super::message::{LoadMode, Message, FILTER_INPUT_ID};
use super::panel::QuickFilterMode;
use super::tasks::spawn_blocking;
use super::Sought;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Location, Modifiers};
use iced::widget::{operation, Id};
use iced::Task;
use sought_config::{
    DirectTypingAction, QuickFilterCase, QuickFilterShortcut, QuickViewTabBehavior,
};
use sought_fs::EntryKind;
use sought_palette::PaletteCategory;
use sought_preview::PreviewAction;
use std::sync::Arc;

/// Platform primary shortcut modifier (`Command` on macOS, `Ctrl` elsewhere).
pub fn primary_modifier() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    }
}

impl Sought {
    pub(super) fn handle_key(
        &mut self,
        key: Key,
        physical_key: Physical,
        location: Location,
        modifiers: Modifiers,
    ) -> Task<Message> {
        self.modifiers = modifiers;

        // Route keys to a focused standalone F3 preview window first.
        if let Some(focused_id) = self.windows.focused
            && let Some(previewer) = self.preview.windows.get_mut(&focused_id)
        {
            return match previewer.handle_key(key, modifiers) {
                PreviewAction::None => Task::none(),
                PreviewAction::Task(t) => t.map(move |m| Message::PreviewWindow(focused_id, m)),
                PreviewAction::Close => self.close_preview_window(focused_id),
                PreviewAction::OpenUrl(url) => {
                    let launcher = Arc::clone(&self.launcher);
                    spawn_blocking(move || {
                        Message::LaunchFinished(launcher.view_file(std::path::Path::new(&url)))
                    })
                }
            };
        }

        // Ignore main-window shortcuts while a modal dialog, progress window, or non-modal
        // secondary window has focus — handle Escape/Enter for them first below.
        let secondary_focused = self.windows.focused.is_some_and(|w| {
            Some(w) == self.windows.about
                || Some(w) == self.windows.command_help
                || self.windows.properties.as_ref().is_some_and(|(id, _)| *id == w)
                || Some(w) == self.windows.options.window
        });
        if !secondary_focused
            && self.dialog.is_none()
            && self.active_op.is_none()
            && self.preview.is_quick_view_focused()
        {
            // Allow Tab to exit or swap inline Quick View according to config.
            if matches!(key, Key::Named(Named::Tab)) && modifiers.is_empty() {
                return self.handle_quick_view_tab();
            }
            // Allow Ctrl+Q to toggle Quick View off even while focused.
            if modifiers == primary_modifier()
                && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("q"))
            {
                return self.toggle_quick_view();
            }
            if let Some(qv) = &mut self.preview.quick_view {
                return match qv.previewer.handle_key(key, modifiers) {
                    PreviewAction::None => Task::none(),
                    PreviewAction::Task(t) => t.map(Message::QuickView),
                    PreviewAction::Close => {
                        if let Some(qv) = self.preview.quick_view.take() {
                            qv.previewer.cancel();
                        }
                        Task::none()
                    }
                    PreviewAction::OpenUrl(url) => {
                        let launcher = Arc::clone(&self.launcher);
                        spawn_blocking(move || {
                            Message::LaunchFinished(launcher.view_file(std::path::Path::new(&url)))
                        })
                    }
                };
            }
        }

        if matches!(key, Key::Named(Named::Escape)) && modifiers.is_empty() {
            if self.dnd.is_dragging() {
                self.dnd.cancel();
                return Task::none();
            }
            if self.dialog.is_some() {
                return self.close_dialog();
            }
            if self
                .active_op
                .as_ref()
                .is_some_and(|a| a.progress.conflict.is_some())
            {
                return self.cancel_active_op();
            }
            if self.windows.focused.is_some() && self.windows.focused == self.windows.about {
                return self.close_about();
            }
            if self.windows.focused.is_some() && self.windows.focused == self.windows.command_help {
                return self.close_command_help();
            }
            if self.windows.focused.is_some()
                && self.windows.focused == self.windows.properties.as_ref().map(|(id, _)| *id)
            {
                return self.close_properties();
            }
            if self.windows.focused.is_some() && self.windows.focused == self.windows.options.window {
                if self.windows.options.open_dropdown_count > 0 {
                    self.windows.options.open_dropdown_count = 0;
                    self.windows.options.dropdown_reset_gen =
                        self.windows.options.dropdown_reset_gen.wrapping_add(1);
                    return Task::none();
                }
                return self.close_options();
            }
            if self.palette.is_open() {
                return self.close_palette();
            }
            if self.menus.context.take().is_some()
                || self.menus.tab_context.take().is_some()
                || self.menus.drive_context.take().is_some()
                || self.history_dropdown.take().is_some()
            {
                return Task::none();
            }
            if self.active_panel().filter_active {
                self.filter_focused = false;
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                panel.clear_filter();
                return panel.scroll_cursor_into_view(fallback_h);
            }
            self.menus.open = None;
            if self.console.focused {
                self.console.focused = false;
                return super::command::unfocus_all();
            }
            return Task::none();
        }

        if matches!(key, Key::Named(Named::Enter)) && modifiers.is_empty() {
            if self.dialog.is_some() {
                return self.confirm_dialog();
            }
            if let Some(active) = &self.active_op
                && active.progress.conflict.is_some()
            {
                let res = super::dialogs::CONFLICT_OPTIONS[active.conflict_selected];
                return self.handle_resolve_conflict(res);
            }
            if self.windows.focused.is_some() && self.windows.focused == self.windows.about {
                return self.close_about();
            }
            if self.windows.focused.is_some() && self.windows.focused == self.windows.command_help {
                return self.close_command_help();
            }
            if self.windows.focused.is_some()
                && self.windows.focused == self.windows.properties.as_ref().map(|(id, _)| *id)
            {
                return self.close_properties();
            }
        }

        if self
            .active_op
            .as_ref()
            .is_some_and(|a| a.progress.conflict.is_some())
        {
            if matches!(key, Key::Named(Named::Tab))
                && (modifiers.is_empty() || modifiers == Modifiers::SHIFT)
            {
                self.cycle_conflict_selection(modifiers.is_empty());
                return Task::none();
            }
            if modifiers.is_empty() {
                match &key {
                    Key::Named(Named::ArrowRight) => {
                        self.cycle_conflict_selection(true);
                        return Task::none();
                    }
                    Key::Named(Named::ArrowLeft) => {
                        self.cycle_conflict_selection(false);
                        return Task::none();
                    }
                    Key::Named(Named::ArrowDown) => {
                        self.move_conflict_selection_vertical(true);
                        return Task::none();
                    }
                    Key::Named(Named::ArrowUp) => {
                        self.move_conflict_selection_vertical(false);
                        return Task::none();
                    }
                    Key::Character(c) => {
                        let res = match c.to_ascii_lowercase().as_str() {
                            "w" => Some(sought_fs::ConflictResolution::Overwrite),
                            "o" => Some(sought_fs::ConflictResolution::OverwriteOlder),
                            "r" => Some(sought_fs::ConflictResolution::AutoRename),
                            "s" => Some(sought_fs::ConflictResolution::Skip),
                            "a" => Some(sought_fs::ConflictResolution::SkipAll),
                            _ => None,
                        };
                        if let Some(res) = res {
                            return self.handle_resolve_conflict(res);
                        }
                    }
                    _ => {}
                }
            }
        }

        // Ignore main-window shortcuts while a modal dialog, progress window, or non-modal
        // secondary window (About / Properties / Options / Command Help) has focus.
        let non_modal_focused = self.windows.focused.is_some_and(|w| {
            Some(w) == self.windows.about
                || Some(w) == self.windows.command_help
                || self.windows.properties.as_ref().is_some_and(|(id, _)| *id == w)
                || Some(w) == self.windows.options.window
        });
        if self.dialog.is_some() || self.active_op.is_some() || non_modal_focused {
            return Task::none();
        }

        // Route all keyboard input to the Command Palette while it is open.
        if self.palette.is_open() {
            let primary = primary_modifier();
            if matches!(key, Key::Named(Named::Tab))
                && (modifiers.is_empty() || modifiers == Modifiers::SHIFT)
            {
                return self.handle_palette_cycle_category(modifiers.is_empty());
            }
            if modifiers == primary && matches!(key, Key::Named(Named::Enter)) {
                return self.handle_palette_submit(true);
            }
            if modifiers == (primary | Modifiers::SHIFT)
                && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("p"))
            {
                return self.handle_palette_select_category(PaletteCategory::Actions);
            }
            if modifiers == primary
                && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("p"))
            {
                return self.handle_palette_select_category(PaletteCategory::Files);
            }
            if modifiers == Modifiers::CTRL && matches!(key, Key::Named(Named::Space)) {
                return self.handle_palette_select_category(PaletteCategory::Folders);
            }
            if modifiers.is_empty() {
                match key {
                    Key::Named(Named::ArrowUp) => return self.handle_palette_move_cursor(-1),
                    Key::Named(Named::ArrowDown) => return self.handle_palette_move_cursor(1),
                    Key::Named(Named::PageUp) => return self.handle_palette_move_cursor(-8),
                    Key::Named(Named::PageDown) => return self.handle_palette_move_cursor(8),
                    Key::Named(Named::Home) => return self.handle_palette_move_home(),
                    Key::Named(Named::End) => return self.handle_palette_move_end(),
                    Key::Named(Named::Enter) => return self.handle_palette_submit(false),
                    Key::Named(Named::F3) => return self.handle_palette_preview_selected(),
                    _ => {}
                }
            }
            return Task::none();
        }

        if self.console.focused {
            if modifiers.is_empty() {
                match key {
                    Key::Named(Named::ArrowUp) => {
                        self.console.history_up();
                    }
                    Key::Named(Named::ArrowDown) => {
                        self.console.history_down();
                    }
                    _ => {}
                }
            }
            return Task::none();
        }

        let primary = primary_modifier();
        if modifiers == (primary | Modifiers::SHIFT)
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("p"))
        {
            return self.open_palette(PaletteCategory::Actions);
        }
        if modifiers == primary
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("p"))
        {
            return self.open_palette(PaletteCategory::Files);
        }
        if modifiers == Modifiers::CTRL && matches!(key, Key::Named(Named::Space)) {
            return self.open_palette(PaletteCategory::Folders);
        }
        if modifiers == primary
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("q"))
        {
            return self.toggle_quick_view();
        }
        if modifiers == primary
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
                self.filter_focused = false;
                let mime_task = self.on_tab_activated(side);
                let save_task = self.persist_session();
                let scroll_task = self.restore_tab_scroll(side);
                return Task::batch([scroll_task, mime_task, save_task]);
            }
            return Task::none();
        }
        if modifiers == primary
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("t"))
        {
            self.filter_focused = false;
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
        if modifiers == primary
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("w"))
        {
            let side = self.active;
            let idx = self.panel_tabs(side).active;
            if self.panel_tabs_mut(side).close(idx) {
                self.filter_focused = false;
                let mime_task = self.on_tab_activated(side);
                let save_task = self.persist_session();
                let scroll_task = self.restore_tab_scroll(side);
                return Task::batch([scroll_task, mime_task, save_task]);
            }
            return Task::none();
        }

        // Primary+S: open quick search/filter bar (in default mode), or toggle Search/Filter if already open (persists).
        // Primary+Shift+S: open bar directly in the non-default mode ephemerally (does not overwrite config).
        if matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("s")) {
            if modifiers == primary {
                if self.active_panel().filter_active {
                    return self.toggle_quick_filter_mode();
                }
                let default_mode = QuickFilterMode::from_hide_non_matching(
                    self.config.file_browsing.quick_filter_hide_non_matching,
                );
                return self.open_quick_filter(default_mode);
            }
            if modifiers == (primary | Modifiers::SHIFT) {
                let alt_mode = QuickFilterMode::from_hide_non_matching(
                    self.config.file_browsing.quick_filter_hide_non_matching,
                )
                .toggle();
                return self.open_quick_filter(alt_mode);
            }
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
        if trigger_matches
            && let Key::Character(c) = &key
            && c.len() == 1
            && c.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic())
        {
            return self.start_quick_filter_with_char(c, modifiers.shift());
        }

        // While the quick filter input is focused, keep text input working naturally
        // while still allowing list navigation and Enter to open the highlighted item.
        if self.active_panel().filter_active && self.filter_focused {
            let fallback_h = self.fallback_viewport_height();
            let search_active = self.active_panel().filter_mode == QuickFilterMode::Search
                && !self.active_panel().filter.is_empty();
            if modifiers == Modifiers::CTRL {
                match key {
                    Key::Named(Named::ArrowUp) => {
                        let panel = self.active_panel_mut();
                        let moved = if search_active {
                            panel.prev_category_search_match()
                        } else {
                            panel.move_cursor_prev_category()
                        };
                        if moved {
                            let scroll = panel.scroll_cursor_into_view(fallback_h);
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    Key::Named(Named::ArrowDown) => {
                        let panel = self.active_panel_mut();
                        let moved = if search_active {
                            panel.next_category_search_match()
                        } else {
                            panel.move_cursor_next_category()
                        };
                        if moved {
                            let scroll = panel.scroll_cursor_into_view(fallback_h);
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    _ => {}
                }
                return Task::none();
            }
            if modifiers.is_empty() {
                match key {
                    Key::Named(Named::ArrowUp) => {
                        let panel = self.active_panel_mut();
                        let moved = if search_active {
                            panel.prev_search_match()
                        } else if panel.cursor > 0 {
                            panel.cursor -= 1;
                            true
                        } else {
                            false
                        };
                        if moved {
                            let scroll = panel.scroll_cursor_into_view(fallback_h);
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    Key::Named(Named::ArrowDown) => {
                        let panel = self.active_panel_mut();
                        let moved = if search_active {
                            panel.next_search_match()
                        } else if panel.cursor + 1 < panel.entry_count() {
                            panel.cursor += 1;
                            true
                        } else {
                            false
                        };
                        if moved {
                            let scroll = panel.scroll_cursor_into_view(fallback_h);
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    Key::Named(Named::PageUp) => {
                        let panel = self.active_panel_mut();
                        let moved = if search_active {
                            panel.page_up_search_match(fallback_h)
                        } else {
                            panel.move_cursor_page_up(fallback_h)
                        };
                        if moved {
                            let scroll = panel.scroll_cursor_into_view(fallback_h);
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    Key::Named(Named::PageDown) => {
                        let panel = self.active_panel_mut();
                        let moved = if search_active {
                            panel.page_down_search_match(fallback_h)
                        } else {
                            panel.move_cursor_page_down(fallback_h)
                        };
                        if moved {
                            let scroll = panel.scroll_cursor_into_view(fallback_h);
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    Key::Named(Named::Home) => {
                        let panel = self.active_panel_mut();
                        if search_active {
                            if panel.first_search_match() {
                                let scroll = panel.scroll_cursor_into_view(fallback_h);
                                let qv = self.sync_quick_view();
                                return Task::batch([scroll, qv]);
                            }
                        } else {
                            panel.cursor = 0;
                            let scroll = panel.scroll_to_top();
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    Key::Named(Named::End) => {
                        let panel = self.active_panel_mut();
                        if search_active {
                            if panel.last_search_match() {
                                let scroll = panel.scroll_cursor_into_view(fallback_h);
                                let qv = self.sync_quick_view();
                                return Task::batch([scroll, qv]);
                            }
                        } else if !panel.is_empty() {
                            panel.cursor = panel.entry_count() - 1;
                            let scroll = panel.scroll_cursor_into_view(fallback_h);
                            let qv = self.sync_quick_view();
                            return Task::batch([scroll, qv]);
                        }
                    }
                    Key::Named(Named::Enter) => return self.enter_selected(),
                    _ => {}
                }
            }
            return Task::none();
        }

        // Primary+Left / Primary+Right: navigate backward / forward in the active tab's directory history.
        if modifiers == primary {
            match key {
                Key::Named(Named::ArrowLeft) => return self.history_back(self.active),
                Key::Named(Named::ArrowRight) => return self.history_forward(self.active),
                _ => {}
            }
        }

        // Ctrl+Up / Ctrl+Down: move cursor to previous / next category for the active sort column.
        // `>` focuses the command line (Shift is allowed since `>` is shifted on most layouts
        // such as US Shift+. and German QWERTZ Shift+<). Placed after quick-filter handling so
        // quick filtering always takes priority when active.
        if (modifiers.is_empty() || modifiers == Modifiers::SHIFT)
            && matches!(&key, Key::Character(c) if c == ">")
        {
            return self.focus_console();
        }

        // `/` opens the quick search/filter bar in the configured default mode (vim-style).
        // Shift is allowed since `/` is shifted on some layouts (e.g. German QWERTZ Shift+7).
        if (modifiers.is_empty() || modifiers == Modifiers::SHIFT)
            && matches!(&key, Key::Character(c) if c == "/")
        {
            let default_mode = QuickFilterMode::from_hide_non_matching(
                self.config.file_browsing.quick_filter_hide_non_matching,
            );
            return self.open_quick_filter(default_mode);
        }

        // Optional: typing any ASCII letter directly in the active panel triggers the
        // configured direct-typing action. Quick filtering takes priority whenever active.
        if !self.active_panel().filter_active
            && (modifiers.is_empty() || modifiers == Modifiers::SHIFT)
            && let Key::Character(c) = &key
            && c.len() == 1
            && c.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic())
        {
            match self.config.file_browsing.direct_typing_action {
                DirectTypingAction::None => {}
                DirectTypingAction::CommandPrompt => {
                    let ch = if modifiers.shift() {
                        c.to_ascii_uppercase()
                    } else {
                        c.to_ascii_lowercase()
                    };
                    return self.focus_console_with_char(ch);
                }
                DirectTypingAction::QuickSearchFilter => {
                    return self.start_quick_filter_with_char(c, modifiers.shift());
                }
            }
        }

        if modifiers == Modifiers::CTRL {
            match key {
                Key::Named(Named::ArrowUp) => {
                    let fallback_h = self.fallback_viewport_height();
                    let panel = self.active_panel_mut();
                    if panel.move_cursor_prev_category() {
                        return panel.scroll_cursor_into_view(fallback_h);
                    }
                    return Task::none();
                }
                Key::Named(Named::ArrowDown) => {
                    let fallback_h = self.fallback_viewport_height();
                    let panel = self.active_panel_mut();
                    if panel.move_cursor_next_category() {
                        return panel.scroll_cursor_into_view(fallback_h);
                    }
                    return Task::none();
                }
                _ => {}
            }
        }

        // Primary+Shift+C: Copy path(s); Primary+C: Copy files; Primary+X: Cut files; Primary+V: Paste.
        if matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("c")) {
            if modifiers == primary {
                return self.handle_clipboard_copy();
            }
            if modifiers == (primary | Modifiers::SHIFT) {
                return self.handle_clipboard_copy_paths();
            }
        }
        if modifiers == primary
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("x"))
        {
            return self.handle_clipboard_cut();
        }
        if modifiers == primary
            && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("v"))
        {
            return self.handle_clipboard_paste(false);
        }

        // Primary+Shift+A: Select None; Primary+A: Select All.
        if matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("a")) {
            if modifiers == primary {
                self.active_panel_mut().select_all();
                return Task::none();
            }
            if modifiers == (primary | Modifiers::SHIFT) {
                self.active_panel_mut().select_none();
                return Task::none();
            }
        }

        // Primary+Numpad Plus only: Select all with same extension.
        let is_numpad_plus = matches!(physical_key, Physical::Code(Code::NumpadAdd))
            || (location == Location::Numpad && matches!(&key, Key::Character(c) if c == "+"));
        if modifiers == primary && is_numpad_plus {
            self.active_panel_mut().select_same_extension();
            return Task::none();
        }

        if modifiers == Modifiers::SHIFT {
            match key {
                Key::Named(Named::F4) => {
                    return self.open_dialog(Dialog::CreateFile {
                        input: String::new(),
                    });
                }
                Key::Named(Named::F5) => {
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
                    return Task::none();
                }
                Key::Named(Named::F6) => {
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
                    return Task::none();
                }
                _ => {}
            }
        }

        if !modifiers.is_empty() {
            return Task::none();
        }

        match key {
            Key::Named(Named::Tab) => {
                if self.preview.is_quick_view_active() {
                    return self.handle_quick_view_tab();
                }
                self.set_active_side(self.active.toggle());
                Task::none()
            }
            Key::Named(Named::ArrowUp) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if panel.cursor > 0 {
                    panel.cursor -= 1;
                    let scroll = panel.scroll_cursor_into_view(fallback_h);
                    let qv = self.sync_quick_view();
                    return Task::batch([scroll, qv]);
                }
                Task::none()
            }
            Key::Named(Named::ArrowDown) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if panel.cursor + 1 < panel.entry_count() {
                    panel.cursor += 1;
                    let scroll = panel.scroll_cursor_into_view(fallback_h);
                    let qv = self.sync_quick_view();
                    return Task::batch([scroll, qv]);
                }
                Task::none()
            }
            Key::Named(Named::PageUp) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if panel.move_cursor_page_up(fallback_h) {
                    let scroll = panel.scroll_cursor_into_view(fallback_h);
                    let qv = self.sync_quick_view();
                    return Task::batch([scroll, qv]);
                }
                Task::none()
            }
            Key::Named(Named::PageDown) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if panel.move_cursor_page_down(fallback_h) {
                    let scroll = panel.scroll_cursor_into_view(fallback_h);
                    let qv = self.sync_quick_view();
                    return Task::batch([scroll, qv]);
                }
                Task::none()
            }
            Key::Named(Named::Space) => {
                let fallback_h = self.fallback_viewport_height();
                let advance = self.config.file_browsing.advance_cursor_on_select;
                let panel = self.active_panel_mut();
                let idx = panel.cursor;
                panel.toggle_mark(idx);
                if advance && panel.cursor + 1 < panel.entry_count() {
                    panel.cursor += 1;
                    let scroll = panel.scroll_cursor_into_view(fallback_h);
                    let qv = self.sync_quick_view();
                    return Task::batch([scroll, qv]);
                }
                Task::none()
            }
            Key::Named(Named::F3) => self.open_preview_selected(),
            Key::Named(Named::Home) => {
                let panel = self.active_panel_mut();
                if !panel.is_empty() {
                    panel.cursor = 0;
                    let scroll = panel.scroll_to_top();
                    let qv = self.sync_quick_view();
                    return Task::batch([scroll, qv]);
                }
                Task::none()
            }
            Key::Named(Named::End) => {
                let fallback_h = self.fallback_viewport_height();
                let panel = self.active_panel_mut();
                if !panel.is_empty() {
                    panel.cursor = panel.entry_count() - 1;
                    let scroll = panel.scroll_cursor_into_view(fallback_h);
                    let qv = self.sync_quick_view();
                    return Task::batch([scroll, qv]);
                }
                Task::none()
            }
            Key::Named(Named::Enter) => self.enter_selected(),
            Key::Named(Named::Backspace) => self.go_up_active(),
            Key::Named(Named::F4) => {
                let (entry, fs) = {
                    let panel = self.active_panel();
                    (panel.cursor_entry().cloned(), Arc::clone(&panel.fs))
                };
                if let Some(entry) = entry
                    && !entry.kind.is_dir_like()
                {
                    if let Some(local_path) = fs.local_path(&entry.path) {
                        self.palette.record_file_open(&entry.path);
                        let save_task = self.persist_session();
                        let launcher = Arc::clone(&self.launcher);
                        let launch_task = spawn_blocking(move || {
                            Message::LaunchFinished(launcher.edit_file(&local_path))
                        });
                        return Task::batch([save_task, launch_task]);
                    }
                    self.active_panel_mut().error =
                        Some("Editing files on a non-local filesystem is not supported yet".into());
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
                self.active_panel_mut().error =
                    Some("Opening a terminal on a non-local filesystem is not supported yet".into());
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub(super) fn open_quick_filter(&mut self, mode: QuickFilterMode) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        self.filter_focused = true;
        let panel = self.active_panel_mut();
        if panel.filter_active {
            if panel.filter_mode != mode {
                panel.filter_mode = mode;
                panel.apply_filter(case_mode);
            }
        } else {
            panel.open_filter(mode, case_mode, String::new());
        }
        let scroll = panel.scroll_cursor_into_view(fallback_h);
        let qv = self.sync_quick_view();
        Task::batch([scroll, qv, operation::focus(Id::new(FILTER_INPUT_ID))])
    }

    pub(super) fn toggle_quick_filter_mode(&mut self) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let fallback_h = self.fallback_viewport_height();
        self.filter_focused = true;
        let new_mode = {
            let panel = self.active_panel_mut();
            panel.filter_mode = panel.filter_mode.toggle();
            panel.apply_filter(case_mode);
            panel.filter_mode
        };
        self.config.file_browsing.quick_filter_hide_non_matching = new_mode.is_filter();
        let scroll = self.active_panel_mut().scroll_cursor_into_view(fallback_h);
        let qv = self.sync_quick_view();
        let save = self.persist_config();
        Task::batch([scroll, qv, save, operation::focus(Id::new(FILTER_INPUT_ID))])
    }

    fn start_quick_filter_with_char(&mut self, c: &str, shift: bool) -> Task<Message> {
        let case_mode = self.config.file_browsing.quick_filter_case_sensitivity;
        let default_mode = QuickFilterMode::from_hide_non_matching(
            self.config.file_browsing.quick_filter_hide_non_matching,
        );
        let fallback_h = self.fallback_viewport_height();
        let letter = if case_mode == QuickFilterCase::Insensitive {
            c.to_ascii_lowercase()
        } else if shift {
            c.to_ascii_uppercase()
        } else {
            c.to_ascii_lowercase()
        };
        self.filter_focused = true;
        let panel = self.active_panel_mut();
        if !panel.filter_active {
            panel.open_filter(default_mode, case_mode, letter);
            let scroll = match default_mode {
                QuickFilterMode::Filter => panel.scroll_to_top(),
                QuickFilterMode::Search => panel.scroll_cursor_into_view(fallback_h),
            };
            let qv = self.sync_quick_view();
            return Task::batch([scroll, qv, operation::focus(Id::new(FILTER_INPUT_ID))]);
        }
        operation::focus(Id::new(FILTER_INPUT_ID))
    }

    fn handle_quick_view_tab(&mut self) -> Task<Message> {
        match self.config.preview.quick_view_tab_behavior {
            QuickViewTabBehavior::FocusPreview => {
                if let Some(qv) = &mut self.preview.quick_view {
                    qv.focused = !qv.focused;
                }
                Task::none()
            }
            QuickViewTabBehavior::SwapSide => {
                self.preview.unfocus_quick_view();
                self.active = self.active.toggle();
                self.sync_quick_view()
            }
        }
    }
}
