use crate::common::{primary_mod, TestHarness};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use sought_config::{
    MemoryConfigStore, MemorySessionStore, QuickFilterCase,
    QuickFilterShortcut, ResizableColumn,
};
use sought_fs::{MockFs, SortKey, SortOrder};
use sought_ui::app::{Message, Side, TopMenu};
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn sorting_and_column_resizing_persist_config() {
    let mut h = TestHarness::new_with_fixture();

    // Click "Size" header via Simulator on main window.
    h.click_main("Size");
    assert_eq!(h.app.active_panel().sort.key, SortKey::Size);
    assert_eq!(h.app.active_panel().sort.order, SortOrder::Asc);
    // Parent `..` stays first, directories stay above files.
    assert_eq!(h.active_entry_names()[0], "..");

    // Clicking Size again flips to descending.
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Size));
    assert_eq!(h.app.active_panel().sort.order, SortOrder::Desc);

    // Sort by Date and Attr as well.
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Date));
    assert_eq!(h.app.active_panel().sort.key, SortKey::Date);
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Attr));
    assert_eq!(h.app.active_panel().sort.key, SortKey::Attr);

    // Column resize drag updates config and saves to MemoryConfigStore.
    let initial_ext = h.app.config().file_browsing.column_widths.ext;
    h.update(Message::ColumnResizeStart(ResizableColumn::Ext, 1.0));
    h.update(Message::ColumnResizeMove(100.0));
    h.update(Message::ColumnResizeMove(125.0));
    h.update(Message::ColumnResizeEnd);
    assert_eq!(
        h.app.config().file_browsing.column_widths.ext,
        initial_ext + 25
    );
    assert_eq!(
        h.saved_config()
            .expect("config should be saved")
            .file_browsing
            .column_widths
            .ext,
        initial_ext + 25
    );
}

#[test]
fn sort_ignore_leading_dot_option_resorts_and_persists() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_dir("/home/test/Documents");
    fs.add_dir("/home/test/Downloads");
    fs.add_dir("/home/test/.dotfiles");
    fs.add_file("/home/test/alpha.txt", b"a".as_slice());
    fs.add_file("/home/test/.beta", b"b".as_slice());
    fs.add_file("/home/test/gamma.txt", b"g".as_slice());

    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/home/test"),
        PathBuf::from("/home/test"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );
    let names = |h: &TestHarness| -> Vec<String> {
        h.app
            .active_panel()
            .entries
            .iter()
            .map(|e| e.display_file_name())
            .collect()
    };

    assert!(!h.app.config().file_browsing.sort_ignore_leading_dot);
    assert_eq!(
        names(&h),
        vec!["..", ".dotfiles", "Documents", "Downloads", ".beta", "alpha.txt", "gamma.txt"]
    );

    h.update(Message::SetSortIgnoreLeadingDot(true));
    assert!(h.app.config().file_browsing.sort_ignore_leading_dot);
    assert_eq!(
        names(&h),
        vec!["..", "Documents", ".dotfiles", "Downloads", "alpha.txt", ".beta", "gamma.txt"]
    );
    assert!(
        h.config_store
            .current()
            .unwrap()
            .file_browsing
            .sort_ignore_leading_dot
    );

    // Turning it back off restores dot-first ordering.
    h.update(Message::SetSortIgnoreLeadingDot(false));
    assert!(!h.app.config().file_browsing.sort_ignore_leading_dot);
    assert_eq!(
        names(&h),
        vec!["..", ".dotfiles", "Documents", "Downloads", ".beta", "alpha.txt", "gamma.txt"]
    );
}

#[test]
fn marking_selection_menus_and_right_drag() {
    let mut h = TestHarness::new_with_fixture();

    // By default (`advance_cursor_on_select = false`), Space does not advance the cursor.
    assert!(!h.app.config().file_browsing.advance_cursor_on_select);
    h.press_named(Named::Space);
    assert!(h.app.active_panel().marked.is_empty());
    assert_eq!(h.app.active_panel().cursor, 0);

    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, 1);
    h.press_named(Named::Space);
    assert_eq!(h.app.active_panel().marked.len(), 1);
    assert_eq!(h.app.active_panel().cursor, 1);

    // Enabling `advance_cursor_on_select` persists config and makes Space advance the cursor.
    h.update(Message::SetAdvanceCursorOnSelect(true));
    assert!(h.app.config().file_browsing.advance_cursor_on_select);
    assert!(
        h.saved_config()
            .expect("config should be saved")
            .file_browsing
            .advance_cursor_on_select
    );
    h.press_named(Named::Space); // unmarks index 1 and advances to 2
    assert!(h.app.active_panel().marked.is_empty());
    assert_eq!(h.app.active_panel().cursor, 2);
    h.press_named(Named::Space); // marks index 2 and advances to 3
    assert_eq!(h.app.active_panel().marked.len(), 1);
    assert_eq!(h.app.active_panel().cursor, 3);

    // Use top menu `Mark` -> `Select All` via Simulator clicks!
    h.click_main("Mark");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Mark));
    h.click_main("Select All");
    assert_eq!(h.app.menus.open_menu(), None);
    assert_eq!(
        h.app.active_panel().marked.len(),
        h.app.active_panel().entries.len() - 1 // excludes `..`
    );

    // Ctrl+Shift+A selects none.
    h.press_char_with_mods("a", primary_mod() | Modifiers::SHIFT);
    assert!(h.app.active_panel().marked.is_empty());

    // Ctrl+Numpad+ on `alpha.rs` selects both `alpha.rs` and `beta.RS`.
    let alpha_idx = h.cursor_index_of(Side::Left, "alpha.rs");
    h.update(Message::RowClicked(Side::Left, alpha_idx));
    h.press_numpad_plus_ctrl();
    assert!(h
        .app
        .active_panel()
        .marked
        .contains(&PathBuf::from("/home/alex/projects/sought/alpha.rs")));
    assert!(h
        .app
        .active_panel()
        .marked
        .contains(&PathBuf::from("/home/alex/projects/sought/beta.RS")));
    assert_eq!(h.app.active_panel().marked.len(), 2);

    // Right-click drag range marks rows 1..=3.
    h.update(Message::SelectNone);
    h.update(Message::RowRightClicked(Side::Left, 1));
    h.update(Message::RowHovered(Side::Left, 3));
    h.update(Message::RightDragEnded);
    assert_eq!(h.app.active_panel().marked.len(), 3);
}

#[test]
fn quick_filter_and_case_sensitivity_modes() {
    let mut h = TestHarness::new_with_fixture();

    // Trigger quick filter via Ctrl+Alt+r.
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::ALT);
    assert!(h.app.active_panel().filter_active);
    assert_eq!(h.app.active_panel().filter, "r");
    // Should keep `..`, match `README.md` (case-insensitive by default), and move cursor off `..`.
    let names = h.active_entry_names();
    assert_eq!(names[0], "..");
    assert!(names.contains(&"README.md".to_string()));
    assert!(!names.contains(&"Cargo.toml".to_string()));
    assert_eq!(h.app.active_panel().cursor, 1);

    // Smart case: uppercase letter triggers case-sensitive match.
    h.update(Message::SetQuickFilterCase(QuickFilterCase::Smart));
    h.update(Message::FilterChanged("Re".to_string()));
    assert!(!h.active_entry_names().contains(&"README.md".to_string()));
    h.update(Message::FilterChanged("RE".to_string()));
    assert!(h.active_entry_names().contains(&"README.md".to_string()));
    assert_eq!(h.app.active_panel().cursor, 1);

    // Escape clears quick filter and restores all entries.
    h.press_named(Named::Escape);
    assert!(!h.app.active_panel().filter_active);
    assert!(h.active_entry_names().contains(&"Cargo.toml".to_string()));

    // Unfocusing the filter input (e.g. clicking empty panel space) stops key capture
    // while keeping the filter active until Escape/close or navigation.
    let start_cwd = h.app.active_panel().cwd.clone();
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::ALT);
    assert!(h.app.active_panel().filter_active);
    // While focused, Backspace must not move up one folder.
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().cwd, start_cwd);
    assert!(h.app.active_panel().filter_active);
    // Clicking empty space in the panel unfocuses the filter input.
    h.update(Message::PanelFocused(Side::Left));
    assert!(h.app.active_panel().filter_active);
    // Escape still clears the filter even when unfocused.
    h.press_named(Named::Escape);
    assert!(!h.app.active_panel().filter_active);
    // Start again, unfocus, re-focus via FilterFocusChecked(true), confirm Backspace is captured again.
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::ALT);
    h.update(Message::PanelFocused(Side::Left));
    h.update(Message::FilterFocusChecked(true));
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().cwd, start_cwd);
    // Now unfocus again and confirm Backspace moves up one folder!
    h.update(Message::PanelFocused(Side::Left));
    h.press_named(Named::Backspace);
    assert_eq!(
        h.app.active_panel().cwd,
        start_cwd.parent().unwrap().to_path_buf()
    );
    assert!(!h.app.active_panel().filter_active);

    // Switching shortcut to Alt works with Alt+<letter>, and None disables trigger.
    h.update(Message::SetQuickFilterShortcut(QuickFilterShortcut::Alt));
    h.press_char_with_mods("c", Modifiers::ALT);
    assert!(h.app.active_panel().filter_active);
    h.update(Message::FilterClose);
    assert!(!h.app.active_panel().filter_active);

    h.update(Message::SetQuickFilterShortcut(QuickFilterShortcut::None));
    h.press_char_with_mods("c", Modifiers::ALT);
    assert!(!h.app.active_panel().filter_active);
}

#[test]
fn right_click_instant_mode_and_configurable_hold_duration() {
    use iced::Size;
    use sought_config::{RightClickMode, DEFAULT_RIGHT_CLICK_HOLD_MS};
    use sought_ui::ui::options::CategoryId;

    let mut h = TestHarness::new_with_fixture();
    assert_eq!(
        h.app.config().file_browsing.right_click_mode,
        RightClickMode::HoldForMenu
    );
    assert_eq!(
        h.app.config().file_browsing.right_click_hold_ms,
        DEFAULT_RIGHT_CLICK_HOLD_MS
    );

    // Hold mode: right-click toggles selection and does not open the context menu immediately.
    h.update(Message::RowRightClicked(Side::Left, 1));
    assert_eq!(h.app.active_panel().marked.len(), 1);
    assert!(h.app.menus.context_menu().is_none());
    h.update(Message::RightDragEnded);
    h.update(Message::SelectNone);

    // Switch to InstantMenu and verify persistence.
    h.update(Message::SetRightClickMode(RightClickMode::InstantMenu));
    h.update(Message::SetRightClickHoldMs(300));
    let saved = h.saved_config().expect("config should be saved");
    assert_eq!(saved.file_browsing.right_click_mode, RightClickMode::InstantMenu);
    assert_eq!(saved.file_browsing.right_click_hold_ms, 300);

    // Instant mode: a right-click without dragging opens the context menu on release
    // without marking the row.
    h.update(Message::RowRightClicked(Side::Left, 1));
    assert!(h.app.active_panel().marked.is_empty());
    assert!(h.app.menus.context_menu().is_none());
    h.update(Message::RightDragEnded);
    assert!(h.app.active_panel().marked.is_empty());
    let menu = h
        .app
        .menus
        .context_menu()
        .expect("context menu should open on right-click release in InstantMenu mode");
    assert_eq!(menu.side, Side::Left);
    assert!(menu.target_entry.is_some());
    h.update(Message::CloseContextMenu);

    // Instant mode: right-dragging across rows selects the range instead of opening the menu.
    h.update(Message::RowRightClicked(Side::Left, 1));
    h.update(Message::RowHovered(Side::Left, 3));
    h.update(Message::RightDragEnded);
    assert!(h.app.menus.context_menu().is_none());
    assert_eq!(h.app.active_panel().marked.len(), 3);
    h.update(Message::SelectNone);

    // Options -> File Browsing renders cleanly with the new controls.
    h.update(Message::OpenOptions);
    h.update(Message::SelectOptionsCategory(CategoryId::FileBrowsing));
    let opts_id = h.app.windows.options_window().expect("options window open");
    h.assert_window_renders(opts_id, Size::new(680.0, 460.0));
}
