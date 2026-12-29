mod common;

use common::{TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::Size;
use sought_config::{
    BreadcrumbSeparator, DirectTypingAction, MemoryConfigStore, MemorySessionStore,
    QuickFilterCase, QuickFilterShortcut, ResizableColumn,
};
use sought_fs::{FileSystem, MockFs, SortKey, SortOrder};
use sought_ui::app::{Dialog, Message, Side, TopMenu};
use sought_ui::dnd::{ExternalDragOutcome, NoopDndPlatform};
use sought_ui::launcher::LaunchEvent;
use sought_ui::ui::options::CategoryId;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn startup_navigation_breadcrumbs_and_reload() {
    let mut h = TestHarness::new_with_fixture();

    assert_eq!(h.app.active_side(), Side::Left);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );
    assert_eq!(
        h.app.inactive_panel().cwd,
        PathBuf::from("/home/alex/Documents")
    );

    // Switch active panel with Tab.
    h.press_named(Named::Tab);
    assert_eq!(h.app.active_side(), Side::Right);
    h.press_named(Named::Tab);
    assert_eq!(h.app.active_side(), Side::Left);

    // Navigate with ArrowDown, End, Home.
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, 1);
    h.press_named(Named::End);
    assert_eq!(
        h.app.active_panel().cursor,
        h.app.active_panel().entries.len() - 1
    );
    h.press_named(Named::Home);
    assert_eq!(h.app.active_panel().cursor, 0);

    // Enter `crates` folder via Enter, then go back up via Backspace (restoring cursor on `crates`).
    let crates_idx = h.cursor_index_of(Side::Left, "crates");
    for _ in 0..crates_idx {
        h.press_named(Named::ArrowDown);
    }
    h.press_named(Named::Enter);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought/crates")
    );
    assert!(h.active_entry_names().contains(&"lib.rs".to_string()));

    h.press_named(Named::Backspace);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );
    assert_eq!(
        h.app.active_panel().entries[h.app.active_panel().cursor].display_file_name(),
        "crates"
    );

    // Breadcrumb click jumps directly to `/home/alex`.
    h.update(Message::BreadcrumbClicked(
        Side::Left,
        PathBuf::from("/home/alex"),
    ));
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex"));

    // Single-click folder opening when enabled in config.
    h.update(Message::SetOpenFolderOnSingleClick(true));
    let docs_idx = h.cursor_index_of(Side::Left, "Documents");
    h.update(Message::RowClicked(Side::Left, docs_idx));
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/Documents")
    );

    // External MockFs mutation picked up by Ctrl+R reload.
    h.fs.add_file("/home/alex/Documents/fresh.txt", b"hi".as_slice());
    h.press_char_with_mods("r", Modifiers::CTRL);
    assert!(h.active_entry_names().contains(&"fresh.txt".to_string()));
}

#[test]
fn tabs_and_session_persistence_round_trip() {
    let mut h = TestHarness::new_with_fixture();

    // Open a duplicate tab via Ctrl+T and navigate it to `/home/alex/projects/sought/docs`.
    h.press_char_with_mods("t", Modifiers::CTRL);
    assert_eq!(h.app.left_tabs().tabs.len(), 2);
    assert_eq!(h.app.left_tabs().active, 1);

    let docs_idx = h.cursor_index_of(Side::Left, "docs");
    h.update(Message::RowClicked(Side::Left, docs_idx));
    h.press_named(Named::Enter);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought/docs")
    );

    // Cycle back to first tab with Ctrl+Tab.
    h.press_named_with_mods(Named::Tab, Modifiers::CTRL);
    assert_eq!(h.app.left_tabs().active, 0);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );

    // Verify MemorySessionStore captured both tabs and restore into a brand new Sought instance.
    let saved_session = h
        .session_store
        .current()
        .expect("session should be persisted in memory");
    assert_eq!(saved_session.left.tabs.len(), 2);
    assert_eq!(saved_session.left.active, 0);

    let restored = TestHarness::with_fs_and_stores(
        h.fs.clone(),
        PathBuf::from("/"),
        PathBuf::from("/"),
        MemoryConfigStore::new(),
        MemorySessionStore::with_session(saved_session),
    );
    assert_eq!(restored.app.left_tabs().tabs.len(), 2);
    assert_eq!(
        restored.app.left_tabs().tabs[1].cwd,
        PathBuf::from("/home/alex/projects/sought/docs")
    );

    // Close second tab with Ctrl+W, then verify last tab cannot be closed.
    h.update(Message::TabSelected(Side::Left, 1));
    h.press_char_with_mods("w", Modifiers::CTRL);
    assert_eq!(h.app.left_tabs().tabs.len(), 1);
    h.press_char_with_mods("w", Modifiers::CTRL);
    assert_eq!(h.app.left_tabs().tabs.len(), 1);
}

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
    h.press_char_with_mods("a", Modifiers::CTRL | Modifiers::SHIFT);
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
fn file_operations_create_copy_move_delete_and_collision_guard() {
    let mut h = TestHarness::new_with_local_mock_fixture();

    // 1. F7 -> CreateDir
    h.press_named(Named::F7);
    let (dlg_id, dlg) = h.app.dialog().expect("CreateDir dialog should open");
    assert!(matches!(dlg, Dialog::CreateDir { .. }));
    h.assert_window_renders(dlg_id, Size::new(460.0, 150.0));
    h.update(Message::DialogInputChanged("new_folder".to_string()));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Create");
    assert!(h.app.dialog().is_none());
    assert!(h.fs_exists("/home/alex/projects/sought/new_folder"));

    // 2. Shift+F4 -> CreateFile (creates in MockFs + invokes MockLauncher::Edit)
    h.press_named_with_mods(Named::F4, Modifiers::SHIFT);
    let (dlg_id, dlg) = h.app.dialog().expect("CreateFile dialog should open");
    assert!(matches!(dlg, Dialog::CreateFile { .. }));
    h.update(Message::DialogInputChanged("scratch.txt".to_string()));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Create & Edit");
    assert!(h.fs_exists("/home/alex/projects/sought/scratch.txt"));
    assert_eq!(
        h.launch_events(),
        vec![LaunchEvent::Edit(PathBuf::from(
            "/home/alex/projects/sought/scratch.txt"
        ))]
    );

    // 3. F5 -> Copy `notes.txt` from Left to Right (`/home/alex/Documents`)
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::RowClicked(Side::Left, notes_idx));
    h.press_named(Named::F5);
    let (dlg_id, dlg) = h.app.dialog().expect("Copy dialog should open");
    assert!(matches!(dlg, Dialog::Copy { .. }));
    h.assert_window_renders(dlg_id, Size::new(460.0, 150.0));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Copy");
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));
    assert!(h.fs_exists("/home/alex/projects/sought/notes.txt"));
    assert_eq!(
        h.fs.read_file_bytes(Path::new("/home/alex/Documents/notes.txt"))
            .as_deref(),
        Some(b"remember to test everything\n".as_slice())
    );

    // 4. Copy collision opens the interactive conflict dialog; test Auto-Rename and render.
    h.press_named(Named::F5);
    h.update(Message::DialogConfirm);
    let mut conflict_win = None;
    for _ in 0..200 {
        h.update(Message::PollActiveOp);
        if let Some(id) = h.app.active_op_window()
            && h.app.title(id) == "File conflict" {
                conflict_win = Some(id);
                break;
            }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let conflict_id = conflict_win.expect("conflict dialog should appear on collision");
    assert_eq!(
        h.app.selected_conflict_resolution(),
        Some(sought_fs::ConflictResolution::Overwrite)
    );
    h.assert_window_renders(conflict_id, Size::new(620.0, 290.0));
    h.press_named(Named::Tab);
    assert_eq!(
        h.app.selected_conflict_resolution(),
        Some(sought_fs::ConflictResolution::OverwriteOlder)
    );
    h.press_named(Named::ArrowRight);
    assert_eq!(
        h.app.selected_conflict_resolution(),
        Some(sought_fs::ConflictResolution::OverwriteAll)
    );
    h.press_named(Named::ArrowDown);
    assert_eq!(
        h.app.selected_conflict_resolution(),
        Some(sought_fs::ConflictResolution::Cancel)
    );
    h.press_named(Named::ArrowUp);
    assert_eq!(
        h.app.selected_conflict_resolution(),
        Some(sought_fs::ConflictResolution::AutoRename)
    );
    h.press_named(Named::ArrowLeft);
    assert_eq!(
        h.app.selected_conflict_resolution(),
        Some(sought_fs::ConflictResolution::OverwriteAll)
    );
    h.press_named_with_mods(Named::Tab, Modifiers::SHIFT);
    assert_eq!(
        h.app.selected_conflict_resolution(),
        Some(sought_fs::ConflictResolution::OverwriteOlder)
    );
    // Direct shortcut `r` triggers Auto-Rename immediately.
    h.press_char("r");
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));
    assert!(h.fs_exists("/home/alex/Documents/notes (1).txt"));

    // 5. F6 -> Move `scratch.txt` from Left to Right (`/home/alex/Documents`)
    let scratch_idx = h.cursor_index_of(Side::Left, "scratch.txt");
    h.update(Message::RowClicked(Side::Left, scratch_idx));
    h.press_named(Named::F6);
    let (dlg_id, dlg) = h.app.dialog().expect("Move dialog should open");
    assert!(matches!(dlg, Dialog::Move { .. }));
    h.assert_window_renders(dlg_id, Size::new(460.0, 150.0));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Move");
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/scratch.txt"));
    assert!(!h.fs_exists("/home/alex/projects/sought/scratch.txt"));

    // 6. Context menu -> Delete removes `new_folder` from MockFs.
    let folder_idx = h.cursor_index_of(Side::Left, "new_folder");
    h.update(Message::RowClicked(Side::Left, folder_idx));
    h.open_context_menu_on(Side::Left, folder_idx);
    assert!(h.app.menus.context_menu().is_some());
    h.click_main("Delete");
    let (dlg_id, dlg) = h.app.dialog().expect("Delete dialog should open");
    assert!(matches!(dlg, Dialog::Delete { .. }));
    h.assert_window_renders(dlg_id, Size::new(460.0, 150.0));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Delete");
    assert!(!h.fs_exists("/home/alex/projects/sought/new_folder"));
}

#[test]
fn context_menu_properties_options_and_about_windows() {
    let mut h = TestHarness::new_with_local_mock_fixture();

    // Right-click hold opens context menu on `README.md` and undoes initial mark toggle.
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.open_context_menu_on(Side::Left, readme_idx);
    assert!(h.app.menus.context_menu().is_some());
    assert!(h.app.active_panel().marked.is_empty());

    // Context menu -> Properties opens Properties window and renders without disk I/O.
    h.click_main("Properties");
    let (prop_id, entry) = h
        .app
        .windows
        .properties_window()
        .expect("Properties window should open");
    assert_eq!(entry.display_file_name(), "README.md");
    h.assert_window_renders(prop_id, Size::new(460.0, 260.0));
    h.click_window(prop_id, Size::new(460.0, 260.0), "Close");
    assert!(h.app.windows.properties_window().is_none());

    // Context menu -> Open with... records MockLauncher::OpenWith.
    h.open_context_menu_on(Side::Left, readme_idx);
    h.click_main("Open with...");
    let (dlg_id, _) = h.app.dialog().expect("OpenWith dialog should open");
    h.update(Message::DialogInputChanged("code --wait".to_string()));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Open");
    assert_eq!(
        h.launch_events(),
        vec![LaunchEvent::OpenWith {
            app: "code --wait".to_string(),
            path: PathBuf::from("/home/alex/projects/sought/README.md"),
        }]
    );

    // Configuration -> Options opens Options window, switches categories, and toggles setting.
    h.click_main("Configuration");
    h.click_main("Options");
    let opt_id = h.app.windows.options_window().expect("Options window should open");
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));
    h.click_window(
        opt_id,
        Size::new(680.0, 460.0),
        "Open folders with single-click",
    );
    assert!(h.app.config().file_browsing.open_folder_on_single_click);
    h.interact_window(opt_id, Size::new(680.0, 460.0), |ui| {
        assert!(ui.find("Column widths (px)").is_err());
    });
    h.click_window(opt_id, Size::new(680.0, 460.0), "Columns");
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));
    h.interact_window(opt_id, Size::new(680.0, 460.0), |ui| {
        assert!(ui.find("Column widths (px)").is_ok());
    });
    h.update(Message::SelectOptionsCategory(CategoryId::Color));
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));
    h.click_window(opt_id, Size::new(680.0, 460.0), "Close");
    assert!(h.app.windows.options_window().is_none());

    // Help -> About opens About window and closes via Escape.
    h.click_main("Help");
    h.click_main("About");
    let about_id = h.app.windows.about_window().expect("About window should open");
    h.assert_window_renders(about_id, Size::new(400.0, 190.0));
    h.press_named(Named::Escape);
    assert!(h.app.windows.about_window().is_none());
}

#[test]
fn external_launchers_record_without_spawning_processes() {
    let mut h = TestHarness::new_with_local_mock_fixture();

    // F3 and F4 on a directory are no-ops.
    let crates_idx = h.cursor_index_of(Side::Left, "crates");
    h.update(Message::RowClicked(Side::Left, crates_idx));
    h.press_named(Named::F3);
    h.press_named(Named::F4);
    assert!(h.launch_events().is_empty());

    // F3 on a file opens a standalone preview window (no OS launcher); close it before testing
    // Enter (OS default open), F4 (edit), and F9 (terminal).
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, readme_idx));
    h.press_named(Named::F3);
    assert_eq!(h.app.preview.windows.len(), 1);
    assert!(h.launch_events().is_empty());
    h.press_named(Named::Escape);
    assert!(h.app.preview.windows.is_empty());

    h.press_named(Named::Enter);
    h.press_named(Named::F4);
    // F9 opens terminal in active cwd.
    h.press_named(Named::F9);

    assert_eq!(
        h.launch_events(),
        vec![
            LaunchEvent::View(PathBuf::from("/home/alex/projects/sought/README.md")),
            LaunchEvent::Edit(PathBuf::from("/home/alex/projects/sought/README.md")),
            LaunchEvent::Terminal(PathBuf::from("/home/alex/projects/sought")),
        ]
    );
}

#[test]
fn non_local_fs_blocks_os_launchers_and_supports_breadcrumbs() {
    // Enter on a file must not invoke OS launcher on non-local MockFs and should surface an error.
    let mut h = TestHarness::new_with_fixture();
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, readme_idx));
    h.press_named(Named::Enter);
    assert!(h.launch_events().is_empty());
    assert!(h.app.active_panel().error.is_some());

    // F4 must not invoke OS launcher on non-local MockFs.
    let mut h = TestHarness::new_with_fixture();
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, readme_idx));
    h.press_named(Named::F4);
    assert!(h.launch_events().is_empty());
    assert!(h.app.active_panel().error.is_some());

    // F9 must not invoke OS terminal on non-local MockFs.
    let mut h = TestHarness::new_with_fixture();
    h.press_named(Named::F9);
    assert!(h.launch_events().is_empty());
    assert!(h.app.active_panel().error.is_some());

    // Breadcrumbs come from the backend trait.
    let crumbs = h.app.active_panel().fs.breadcrumbs(&h.app.active_panel().cwd);
    assert!(!crumbs.is_empty());
    assert_eq!(crumbs.last().unwrap().0, "sought");
}

#[test]
fn main_screen_renders_headlessly_in_memory() {
    let h = TestHarness::new_with_fixture();
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);
}

#[test]
fn extra_modifiers_do_not_trigger_shortcuts() {
    let mut h = TestHarness::new_with_fixture();

    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, readme_idx));

    // Alt+Tab must not switch panels; Alt+F4 must not launch editor.
    h.press_named_with_mods(Named::Tab, Modifiers::ALT);
    assert_eq!(h.app.active_side(), Side::Left);
    h.press_named_with_mods(Named::F4, Modifiers::ALT);
    assert!(h.launch_events().is_empty());

    // Shift+ArrowDown and Ctrl+Space must not move cursor or mark.
    let before_cursor = h.app.active_panel().cursor;
    h.press_named_with_mods(Named::ArrowDown, Modifiers::SHIFT);
    assert_eq!(h.app.active_panel().cursor, before_cursor);
    h.press_named_with_mods(Named::Space, Modifiers::CTRL);
    assert!(h.app.active_panel().marked.is_empty());

    // Ctrl+Alt+A (with quick filter set to None) must not select all.
    h.update(Message::SetQuickFilterShortcut(QuickFilterShortcut::None));
    h.press_char_with_mods("a", Modifiers::CTRL | Modifiers::ALT);
    assert!(h.app.active_panel().marked.is_empty());

    // Ctrl+Shift+T must not open a new tab; Ctrl+Shift+R must not reload external changes.
    h.press_char_with_mods("t", Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(h.app.left_tabs().tabs.len(), 1);
    h.fs.add_file("/home/alex/projects/sought/unseen.txt", b"x".as_slice());
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::SHIFT);
    assert!(!h.active_entry_names().contains(&"unseen.txt".to_string()));

    // Alt+Escape must not close an open menu.
    h.click_main("Mark");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Mark));
    h.press_named_with_mods(Named::Escape, Modifiers::ALT);
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Mark));
    h.press_named(Named::Escape);
    assert_eq!(h.app.menus.open_menu(), None);

    // Quick filter active: Shift+Home must not move the list cursor.
    h.update(Message::SetQuickFilterShortcut(QuickFilterShortcut::CtrlAlt));
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::ALT);
    assert!(h.app.active_panel().filter_active);
    h.press_named(Named::ArrowDown);
    let filtered_cursor = h.app.active_panel().cursor;
    assert_eq!(filtered_cursor, 1);
    h.press_named_with_mods(Named::Home, Modifiers::SHIFT);
    assert_eq!(h.app.active_panel().cursor, filtered_cursor);
}

#[test]
fn stale_directory_load_and_mime_updates_are_ignored() {
    use sought_ui::app::LoadMode;
    use sought_ui::icons::ResolvedIcons;

    let mut h = TestHarness::new_with_fixture();
    let initial_cwd = h.app.active_panel().cwd.clone();
    let initial_count = h.app.active_panel().entries.len();
    let tab_id = h.app.active_panel().id;

    // A stale DirectoryLoaded message with generation 0 must be ignored.
    h.update(Message::DirectoryLoaded {
        side: Side::Left,
        tab_id,
        generation: 0,
        target: PathBuf::from("/stale/path"),
        mode: LoadMode::Navigate,
        result: Ok(Vec::new()),
    });
    assert_eq!(h.app.active_panel().cwd, initial_cwd);
    assert_eq!(h.app.active_panel().entries.len(), initial_count);

    // A stale MimeAndIconsReady message with generation 0 must not overwrite entry MIME types.
    h.update(Message::MimeAndIconsReady {
        side: Side::Left,
        tab_id,
        generation: 0,
        mimes: vec![(
            PathBuf::from("/home/alex/projects/sought/README.md"),
            "application/x-stale-bogus".to_string(),
        )],
        sniffed: Vec::new(),
        icons: ResolvedIcons::default(),
    });
    let readme = h
        .app
        .active_panel()
        .entries
        .iter()
        .find(|e| e.display_file_name() == "README.md")
        .expect("README.md should exist");
    assert_ne!(
        readme.mime_type.as_deref(),
        Some("application/x-stale-bogus")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn async_mime_sniffing_populates_extensionless_script() {
    use sought_fs::{FileSystem, MockFs};
    use sought_theme::AppPalette;
    use sought_ui::app::{AppDeps, Sought};
    use sought_ui::icons::IconSet;
    use sought_ui::launcher::MockLauncher;
    use std::sync::Arc;

    let dir = PathBuf::from("/mock/scripts");
    let mock_fs = Arc::new(MockFs::new(true));
    mock_fs.add_file(dir.join("myscript"), b"#!/bin/sh\necho hi\n".as_slice());

    // 1. MockFs::read_directory itself does NOT run MIME detection synchronously.
    let raw_entries = mock_fs.read_directory(&dir).unwrap();
    let raw_script = raw_entries
        .iter()
        .find(|e| e.display_file_name() == "myscript")
        .expect("myscript should be listed");
    assert_eq!(raw_script.mime_type, None);

    // 2. Sought loads the directory and resolves MIME types asynchronously via background Tasks.
    let fs: Arc<dyn FileSystem> = mock_fs.clone();
    let clipboard = sought_clipboard::MockClipboard::new();
    let drives = Arc::new(sought_drives::MockDriveManager::new(
        common::build_fixture_drives(),
    ));
    let (app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs),
        right_fs: fs,
        left_start: dir.clone(),
        right_start: dir.clone(),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::new()),
        launcher: Arc::new(MockLauncher::new()),
        dnd: Arc::new(NoopDndPlatform),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(clipboard.clone()),
        drive_manager: Arc::clone(&drives) as Arc<dyn sought_drives::DriveManager>,
        palette: AppPalette::default_dark(),
        icons: IconSet::embedded(true),
        window_size: TEST_WINDOW_SIZE,
    });

    let mut h = TestHarness {
        app,
        fs: mock_fs,
        config_store: MemoryConfigStore::new(),
        session_store: MemorySessionStore::new(),
        launcher: MockLauncher::new(),
        clipboard,
        drives,
        window_size: TEST_WINDOW_SIZE,
    };
    h.run_task(init_task);

    let loaded_script = h
        .app
        .active_panel()
        .entries
        .iter()
        .find(|e| e.display_file_name() == "myscript")
        .expect("myscript should be loaded");
    assert!(
        matches!(
            loaded_script.mime_type.as_deref(),
            Some("application/x-shellscript") | Some("text/x-shellscript")
        ),
        "expected async sniffed shell script mime, got {:?}",
        loaded_script.mime_type
    );
}

#[test]
fn drag_and_drop_copy_default_and_shift_move_in_app() {
    let mut h = TestHarness::new_with_fixture();

    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    let docs_idx = h.cursor_index_of(Side::Left, "docs");

    // Start dragging `notes.txt` and drop onto `docs` in the same panel (Copy by default).
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, notes_idx));
    assert!(h.app.dnd.active_drag().is_none());

    // Moving past 6 px threshold promotes to active drag.
    h.update(Message::CursorMoved(iced::Point::new(120.0, 210.0)));
    assert_eq!(
        h.app.dnd.active_drag().map(|d| d.label.as_str()),
        Some("notes.txt")
    );
    // Verify the floating drag badge renders cleanly.
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);

    h.update(Message::RowHovered(Side::Left, docs_idx));
    h.update(Message::LeftPointerReleased);
    h.wait_for_active_op();

    assert!(h.fs_exists("/home/alex/projects/sought/notes.txt"));
    assert!(h.fs_exists("/home/alex/projects/sought/docs/notes.txt"));

    // Hold Shift and drag `alpha.rs` into the right panel body (Move).
    let alpha_idx = h.cursor_index_of(Side::Left, "alpha.rs");
    h.update(Message::ModifiersChanged(Modifiers::SHIFT));
    h.update(Message::CursorMoved(iced::Point::new(100.0, 220.0)));
    h.update(Message::RowLeftPressed(Side::Left, alpha_idx));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 220.0)));
    h.update(Message::PanelBodyHovered(Side::Right));
    h.update(Message::LeftPointerReleased);
    h.wait_for_active_op();

    assert!(!h.fs_exists("/home/alex/projects/sought/alpha.rs"));
    assert!(h.fs_exists("/home/alex/Documents/alpha.rs"));
}

#[test]
fn drag_marked_vs_unmarked_items_and_parent_row() {
    let mut h = TestHarness::new_with_fixture();

    let cargo_idx = h.cursor_index_of(Side::Left, "Cargo.toml");
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    let archive_idx = h.cursor_index_of(Side::Right, "Archive");

    // Mark Cargo.toml and README.md.
    h.update(Message::RowRightClicked(Side::Left, cargo_idx));
    h.update(Message::RightDragEnded);
    h.update(Message::RowRightClicked(Side::Left, readme_idx));
    h.update(Message::RightDragEnded);
    assert_eq!(h.app.left_tabs().active_tab().marked.len(), 2);

    // Dragging unmarked `notes.txt` drags ONLY `notes.txt` and preserves existing marks.
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, notes_idx));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 200.0)));
    assert_eq!(
        h.app.dnd.active_drag().map(|d| d.sources.len()),
        Some(1)
    );
    assert_eq!(h.app.left_tabs().active_tab().marked.len(), 2);
    // Escape cancels active drag cleanly.
    h.press_named(Named::Escape);
    assert!(h.app.dnd.active_drag().is_none());

    // Dragging marked `Cargo.toml` drags ALL marked items into right panel's `Archive` folder.
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, cargo_idx));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 200.0)));
    assert_eq!(h.app.dnd.active_drag().map(|d| d.sources.len()), Some(2));
    h.update(Message::RowHovered(Side::Right, archive_idx));
    h.update(Message::LeftPointerReleased);
    h.wait_for_active_op();

    assert!(h.fs_exists("/home/alex/Documents/Archive/Cargo.toml"));
    assert!(h.fs_exists("/home/alex/Documents/Archive/README.md"));

    // Dragging `notes.txt` onto `..` copies it into `/home/alex/projects`.
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    let parent_idx = h.cursor_index_of(Side::Left, "..");
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, notes_idx));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 200.0)));
    h.update(Message::RowHovered(Side::Left, parent_idx));
    h.update(Message::LeftPointerReleased);
    h.wait_for_active_op();

    assert!(h.fs_exists("/home/alex/projects/notes.txt"));
}

#[test]
fn drag_safety_parent_not_draggable_and_click_compatibility() {
    let mut h = TestHarness::new_with_fixture();

    // Dragging `..` never starts an active drag.
    let parent_idx = h.cursor_index_of(Side::Left, "..");
    h.update(Message::CursorMoved(iced::Point::new(100.0, 180.0)));
    h.update(Message::RowLeftPressed(Side::Left, parent_idx));
    h.update(Message::CursorMoved(iced::Point::new(140.0, 180.0)));
    assert!(h.app.dnd.active_drag().is_none());
    h.update(Message::LeftPointerReleased);

    // Pressing and releasing below 6 px still triggers normal selection / single-click open.
    h.update(Message::SetOpenFolderOnSingleClick(true));
    let docs_idx = h.cursor_index_of(Side::Left, "docs");
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, docs_idx));
    h.update(Message::CursorMoved(iced::Point::new(102.0, 201.0))); // 2.2 px < 6 px
    h.update(Message::LeftPointerReleased);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought/docs")
    );
}

#[test]
fn drag_hover_tab_switches_focus_and_external_move_reloads() {
    let mut h = TestHarness::new_with_fixture();

    // Open a second tab on the right panel (index 1 becomes active, index 0 is inactive).
    h.update(Message::TabNew(Side::Right));
    assert_eq!(h.app.right_tabs().tabs.len(), 2);
    assert_eq!(h.app.right_tabs().active, 1);

    // Start dragging `notes.txt` from left panel and hover inactive tab 0 on right panel.
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, notes_idx));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 200.0)));
    h.update(Message::TabDragHover(Side::Right, 0));
    std::thread::sleep(std::time::Duration::from_millis(380));
    h.update(Message::DragTabHoverTick);
    assert_eq!(h.app.right_tabs().active, 0);

    // Leaving tab without finishing dwell doesn't panic; Escape cancels.
    h.press_named(Named::Escape);
    assert!(h.app.dnd.active_drag().is_none());

    // Simulate external Move completion reloading panels after an external mutation.
    h.fs.add_file("/home/alex/projects/sought/after_move.txt", b"x".as_slice());
    h.update(Message::ExternalDragFinished(ExternalDragOutcome::Moved));
    assert!(h.active_entry_names().contains(&"after_move.txt".to_string()));

    // Moving cursor outside the window bounds during an active drag hands off to OS DnD
    // (clearing the in-app drag badge immediately, essential under Wayland implicit grabs).
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, notes_idx));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 200.0)));
    assert!(h.app.dnd.active_drag().is_some());
    h.update(Message::CursorMoved(iced::Point::new(-4.0, 200.0)));
    assert!(h.app.dnd.active_drag().is_none());
}

#[test]
fn external_inbound_hover_tracks_pos_paths_and_renders_badge() {
    use sought_ui::dnd::ExternalInboundEvent;

    let mut h = TestHarness::new_with_fixture();

    // Wayland-style hover with cursor coordinates before filenames arrive.
    h.update(Message::ExternalInbound(ExternalInboundEvent::Hovered {
        paths: Vec::new(),
        pos: Some(iced::Point::new(200.0, 300.0)),
    }));
    let hover = h.app.dnd.external_hover().expect("hover should be active");
    assert_eq!(hover.target_side, Side::Left);
    assert_eq!(hover.pos, Some(iced::Point::new(200.0, 300.0)));
    assert!(hover.paths.is_empty());
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);

    // Motion moves badge into right panel; PathsResolved upgrades the label.
    h.update(Message::ExternalInbound(ExternalInboundEvent::Motion {
        pos: iced::Point::new(900.0, 320.0),
    }));
    h.update(Message::ExternalInbound(
        ExternalInboundEvent::PathsResolved {
            paths: vec![PathBuf::from("/tmp/sample.txt")],
        },
    ));
    let hover = h.app.dnd.external_hover().expect("hover should still be active");
    assert_eq!(hover.target_side, Side::Right);
    assert_eq!(hover.pos, Some(iced::Point::new(900.0, 320.0)));
    assert_eq!(hover.paths, vec![PathBuf::from("/tmp/sample.txt")]);
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);

    // Leaving clears external hover state.
    h.update(Message::ExternalInbound(ExternalInboundEvent::Left));
    assert!(h.app.dnd.external_hover().is_none());

    // winit-style sequential FileHovered events without coordinates accumulate paths.
    h.update(Message::ExternalInbound(ExternalInboundEvent::Hovered {
        paths: vec![PathBuf::from("/tmp/a.txt")],
        pos: None,
    }));
    h.update(Message::ExternalInbound(ExternalInboundEvent::Hovered {
        paths: vec![PathBuf::from("/tmp/b.txt")],
        pos: None,
    }));
    let hover = h.app.dnd.external_hover().expect("hover should accumulate");
    assert_eq!(hover.paths.len(), 2);
    assert_eq!(hover.pos, None);
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);
}

#[test]
fn shift_f6_rename_and_shift_f5_copy_to_new_name_in_same_folder() {
    let mut h = TestHarness::new_with_fixture();

    // Shift+F6 and Shift+F5 on `..` are no-ops.
    assert_eq!(h.app.active_panel().cursor, 0);
    h.press_named_with_mods(Named::F6, Modifiers::SHIFT);
    assert!(h.app.dialog().is_none());
    h.press_named_with_mods(Named::F5, Modifiers::SHIFT);
    assert!(h.app.dialog().is_none());

    // Shift+F5 on `notes.txt` -> Escape closes the dialog.
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::RowClicked(Side::Left, notes_idx));
    h.press_named_with_mods(Named::F5, Modifiers::SHIFT);
    assert!(matches!(h.app.dialog(), Some((_, Dialog::CopyToName { .. }))));
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());

    // Normal F5 Copy dialog -> Escape closes the dialog.
    h.press_named(Named::F5);
    assert!(matches!(h.app.dialog(), Some((_, Dialog::Copy { .. }))));
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());

    // Shift+F5 on `notes.txt` -> copy to `notes_backup.txt` in the same folder.
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    assert!(
        h.app.active_panel().entries[notes_idx].mime_type.is_some(),
        "notes.txt should have a MIME type before Shift+F5"
    );
    assert!(
        h.app.active_panel().entries[readme_idx].mime_type.is_some(),
        "README.md should have a MIME type before Shift+F5"
    );
    h.update(Message::RowClicked(Side::Left, notes_idx));
    h.press_named_with_mods(Named::F5, Modifiers::SHIFT);
    let (dlg_win, dlg) = h.app.dialog().expect("CopyToName dialog should open");
    assert!(matches!(dlg, Dialog::CopyToName { input, .. } if input == "notes.txt"));
    h.assert_window_renders(dlg_win, Size::new(460.0, 150.0));
    h.update(Message::DialogInputChanged("notes_backup.txt".into()));
    h.press_named(Named::Enter);
    h.wait_for_active_op();
    assert!(h.fs.exists(Path::new("/home/alex/projects/sought/notes.txt")));
    assert!(h.fs.exists(Path::new("/home/alex/projects/sought/notes_backup.txt")));
    assert_eq!(
        h.app.active_panel().entries[h.app.active_panel().cursor].display_file_name(),
        "notes_backup.txt"
    );
    // Existing and newly copied files must retain/receive their MIME types after reload.
    for name in ["notes.txt", "README.md", "notes_backup.txt"] {
        let idx = h.cursor_index_of(Side::Left, name);
        assert!(
            h.app.active_panel().entries[idx].mime_type.is_some(),
            "{name} should retain its MIME type after Shift+F5 reload"
        );
    }

    // Shift+F6 on `notes_backup.txt` -> rename to `notes_renamed.txt` in the same folder.
    h.press_named_with_mods(Named::F6, Modifiers::SHIFT);
    let (dlg_win, dlg) = h.app.dialog().expect("Rename dialog should open");
    assert!(matches!(dlg, Dialog::Rename { input, .. } if input == "notes_backup.txt"));
    h.assert_window_renders(dlg_win, Size::new(460.0, 150.0));
    h.update(Message::DialogInputChanged("notes_renamed.txt".into()));
    h.press_named(Named::Enter);
    h.wait_for_active_op();
    assert!(!h.fs.exists(Path::new("/home/alex/projects/sought/notes_backup.txt")));
    assert!(h.fs.exists(Path::new("/home/alex/projects/sought/notes_renamed.txt")));
    assert_eq!(
        h.app.active_panel().entries[h.app.active_panel().cursor].display_file_name(),
        "notes_renamed.txt"
    );

    // Path separator in rename input is rejected with an error.
    h.press_named_with_mods(Named::F6, Modifiers::SHIFT);
    h.update(Message::DialogInputChanged("../escape.txt".into()));
    h.press_named(Named::Enter);
    assert!(h.app.active_panel().error.is_some());
    assert!(h.fs.exists(Path::new("/home/alex/projects/sought/notes_renamed.txt")));
}

#[test]
fn page_up_down_and_ctrl_category_navigation() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_dir("/work");
    for i in 0..25 {
        let prefix = match i {
            0..=7 => "alpha",
            8..=15 => "beta",
            _ => "gamma",
        };
        let ext = match i % 3 {
            0 => "md",
            1 => "rs",
            _ => "txt",
        };
        fs.add_file(format!("/work/{prefix}_{i:02}.{ext}"), b"data".as_slice());
    }
    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/work"),
        PathBuf::from("/work"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );

    // PageDown moves cursor down by a page; PageUp moves it back up.
    assert_eq!(h.app.active_panel().cursor, 0);
    h.press_named(Named::PageDown);
    let after_page_down = h.app.active_panel().cursor;
    assert!(after_page_down > 1);
    h.press_named(Named::PageUp);
    assert_eq!(h.app.active_panel().cursor, 0);

    // Ctrl+Down / Ctrl+Up jump between starting-letter categories when sorted by Name.
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(
        h.app.active_panel().entries[h.app.active_panel().cursor].display_file_name(),
        "alpha_00.md"
    );
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(
        h.app.active_panel().entries[h.app.active_panel().cursor].display_file_name(),
        "beta_08.txt"
    );
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(
        h.app.active_panel().entries[h.app.active_panel().cursor].display_file_name(),
        "gamma_16.rs"
    );
    h.press_named_with_mods(Named::ArrowUp, Modifiers::CTRL);
    assert_eq!(
        h.app.active_panel().entries[h.app.active_panel().cursor].display_file_name(),
        "beta_08.txt"
    );

    // Sort by Extension: Ctrl+Down jumps between extensions (.. -> md -> rs -> txt).
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Ext));
    h.press_named(Named::Home);
    assert_eq!(h.app.active_panel().entries[h.app.active_panel().cursor].name, "..");
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().entries[h.app.active_panel().cursor].ext, "md");
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().entries[h.app.active_panel().cursor].ext, "rs");
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().entries[h.app.active_panel().cursor].ext, "txt");
    h.press_named_with_mods(Named::ArrowUp, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().entries[h.app.active_panel().cursor].ext, "rs");
}

#[test]
fn backspace_go_up_preserves_cursor_against_synthetic_hover() {
    let fs = Arc::new(MockFs::new(true));
    for i in 0..45 {
        fs.add_dir(format!("/home/test/dir_{i:02}"));
    }
    fs.add_dir("/home/test/Videos");
    fs.add_file("/home/test/Videos/clip.mp4", b"video".as_slice());

    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/home/test/Videos"),
        PathBuf::from("/home/test"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );
    h.update(Message::SetOpenFolderOnSingleClick(true));
    assert!(h.app.config().file_browsing.open_folder_on_single_click);

    // Go up via Backspace: cursor should land on `Videos` (well past the first page).
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/test"));
    let videos_idx = h.cursor_index_of(Side::Left, "Videos");
    assert!(videos_idx > 20);
    assert_eq!(h.app.active_panel().cursor, videos_idx);

    // A synthetic RowHovered fired by scroll_to while the mouse stays still must NOT steal cursor.
    h.update(Message::RowHovered(Side::Left, 30));
    assert_eq!(h.app.active_panel().cursor, videos_idx);

    // Once the mouse actually moves, hover selection resumes normally.
    h.update(Message::CursorMoved(iced::Point::new(120.0, 240.0)));
    h.update(Message::RowHovered(Side::Left, 30));
    assert_eq!(h.app.active_panel().cursor, 30);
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
fn breadcrumb_separator_option_renders_and_persists() {
    let mut h = TestHarness::new_with_fixture();
    let win = h.main_window();

    assert_eq!(
        h.app.config().file_browsing.breadcrumb_separator,
        BreadcrumbSeparator::Chevron
    );
    h.interact_window(win, TEST_WINDOW_SIZE, |ui| {
        assert!(ui.find(">").is_ok());
    });

    h.update(Message::SetBreadcrumbSeparator(BreadcrumbSeparator::OsSpecific));
    assert_eq!(
        h.app.config().file_browsing.breadcrumb_separator,
        BreadcrumbSeparator::OsSpecific
    );
    assert_eq!(
        h.config_store
            .current()
            .unwrap()
            .file_browsing
            .breadcrumb_separator,
        BreadcrumbSeparator::OsSpecific
    );
    h.interact_window(win, TEST_WINDOW_SIZE, |ui| {
        assert!(ui.find(">").is_err());
        assert!(ui.find("/").is_ok());
    });
}

#[test]
fn focused_window_routes_enter_and_escape_without_hijacking() {
    let mut h = TestHarness::new_with_fixture();
    let main_id = h.main_window();

    // Open non-modal About window: it receives focus, so navigation keys are suppressed
    // and Enter closes About.
    h.click_main("Help");
    h.click_main("About");
    let about_id = h.app.windows.about_window().expect("About window should open");
    assert_eq!(h.app.windows.focused_window(), Some(about_id));
    let before_cursor = h.app.active_panel().cursor;
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, before_cursor);
    h.press_named(Named::Enter);
    assert!(h.app.windows.about_window().is_none());
    assert_eq!(h.app.windows.focused_window(), Some(main_id));

    // Re-open About, then focus the main window: Enter must enter the selected folder
    // instead of closing About, and Escape must dismiss main-window menus first.
    h.click_main("Help");
    h.click_main("About");
    assert!(h.app.windows.about_window().is_some());
    h.update(Message::WindowFocused(main_id));
    assert_eq!(h.app.windows.focused_window(), Some(main_id));

    h.click_main("Mark");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Mark));
    h.press_named(Named::Escape);
    assert_eq!(h.app.menus.open_menu(), None);
    assert!(h.app.windows.about_window().is_some());

    let crates_idx = h.cursor_index_of(Side::Left, "crates");
    h.update(Message::RowClicked(Side::Left, crates_idx));
    h.press_named(Named::Enter);
    assert!(h.app.windows.about_window().is_some());
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought/crates")
    );

    // Focusing About again lets Escape close it.
    let about_id = h.app.windows.about_window().unwrap();
    h.update(Message::WindowFocused(about_id));
    h.press_named(Named::Escape);
    assert!(h.app.windows.about_window().is_none());
}

#[test]
fn console_focus_blocks_shortcuts_and_releases_on_focus_check() {
    let mut h = TestHarness::new_with_fixture();

    h.update(Message::ConsoleFocused);
    let before_cursor = h.app.active_panel().cursor;
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, before_cursor);

    // Ctrl+R is also suppressed while the console input has focus.
    h.fs.add_file("/home/alex/projects/sought/console_new.txt", b"hi".as_slice());
    h.press_char_with_mods("r", Modifiers::CTRL);
    assert!(!h.active_entry_names().contains(&"console_new.txt".to_string()));

    // Once focus check reports the console input lost focus, shortcuts resume.
    h.update(Message::ConsoleFocusChecked(false));
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, before_cursor + 1);
    h.press_char_with_mods("r", Modifiers::CTRL);
    assert!(h.active_entry_names().contains(&"console_new.txt".to_string()));
}

#[test]
fn tab_double_click_closes_tab_and_context_menu_locks_tab() {
    let mut h = TestHarness::new_with_fixture();

    // Open a second tab in the left panel.
    h.update(Message::TabNew(Side::Left));
    assert_eq!(h.app.left_tabs().tabs.len(), 2);
    assert_eq!(h.app.left_tabs().active, 1);

    // Double-clicking a tab (two quick TabSelected messages on the same tab) closes it.
    h.update(Message::TabSelected(Side::Left, 1));
    h.update(Message::TabSelected(Side::Left, 1));
    assert_eq!(h.app.left_tabs().tabs.len(), 1);

    // Open a second tab again and test the right-click context menu.
    h.update(Message::TabNew(Side::Left));
    assert_eq!(h.app.left_tabs().tabs.len(), 2);

    h.update(Message::TabRightClicked(Side::Left, 1));
    let menu = h
        .app
        .menus
        .tab_context_menu()
        .expect("tab context menu should open");
    assert_eq!(menu.side, Side::Left);
    assert_eq!(menu.tab_idx, 1);
    assert!(!menu.locked);
    assert!(menu.can_close);

    // Lock the tab via the context menu and verify it persists in session.toml.
    h.click_main("Lock tab");
    assert!(h.app.menus.tab_context_menu().is_none());
    assert!(h.app.left_tabs().tabs[1].locked);

    let saved = h
        .session_store
        .current()
        .expect("session should be persisted after locking tab");
    assert_eq!(saved.left.locked, vec![1]);

    let restored = TestHarness::with_fs_and_stores(
        h.fs.clone(),
        PathBuf::from("/"),
        PathBuf::from("/"),
        MemoryConfigStore::new(),
        MemorySessionStore::with_session(saved),
    );
    assert!(!restored.app.left_tabs().tabs[0].locked);
    assert!(restored.app.left_tabs().tabs[1].locked);

    // Locked tab cannot be closed via Ctrl+W, TabClose, or double-click.
    h.press_char_with_mods("w", Modifiers::CTRL);
    assert_eq!(h.app.left_tabs().tabs.len(), 2);
    h.update(Message::TabClose(Side::Left, 1));
    assert_eq!(h.app.left_tabs().tabs.len(), 2);
    h.update(Message::TabSelected(Side::Left, 1));
    h.update(Message::TabSelected(Side::Left, 1));
    assert_eq!(h.app.left_tabs().tabs.len(), 2);

    // Re-open the context menu on the locked tab: Close tab is disabled, Unlock tab is shown.
    h.update(Message::TabRightClicked(Side::Left, 1));
    let menu = h
        .app
        .menus
        .tab_context_menu()
        .expect("tab context menu should reopen");
    assert!(menu.locked);
    assert!(!menu.can_close);
    h.update(Message::TabContextClose);
    assert_eq!(h.app.left_tabs().tabs.len(), 2);

    // Unlock the tab, then close it from the context menu.
    h.update(Message::TabRightClicked(Side::Left, 1));
    h.click_main("Unlock tab");
    assert!(!h.app.left_tabs().tabs[1].locked);

    h.update(Message::TabRightClicked(Side::Left, 1));
    h.click_main("Close tab");
    assert_eq!(h.app.left_tabs().tabs.len(), 1);
    assert!(h.app.menus.tab_context_menu().is_none());

    // Escape dismisses the tab context menu.
    h.update(Message::TabRightClicked(Side::Left, 0));
    assert!(h.app.menus.tab_context_menu().is_some());
    assert!(!h.app.menus.tab_context_menu().unwrap().can_close);
    h.press_named(Named::Escape);
    assert!(h.app.menus.tab_context_menu().is_none());
}

#[test]
fn console_focus_shortcut_builtins_and_history_navigation() {
    let mut h = TestHarness::new_with_fixture();

    // `>` (with or without Shift) focuses the command line.
    h.press_char_with_mods(">", Modifiers::SHIFT);
    assert!(h.app.console().focused);

    // `pwd` displays active panel cwd.
    h.update(Message::ConsoleChanged("pwd".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(
        h.app.console().output.as_ref().unwrap().stdout,
        "/home/alex/projects/sought"
    );

    // `cd ..` and `cd -` navigate on MockFs.
    h.update(Message::ConsoleChanged("cd ..".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex/projects"));

    h.update(Message::ConsoleChanged("cd -".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );

    // `export` and `unset` manage session env vars.
    h.update(Message::ConsoleChanged("export MY_VAR=hello".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(
        h.app.console().env.get("MY_VAR").map(String::as_str),
        Some("hello")
    );
    h.update(Message::ConsoleChanged("unset MY_VAR".into()));
    h.update(Message::ConsoleSubmit);
    assert!(!h.app.console().env.contains_key("MY_VAR"));

    // `history` displays recorded commands.
    h.update(Message::ConsoleChanged("history".into()));
    h.update(Message::ConsoleSubmit);
    let hist_out = h.app.console().output.as_ref().unwrap().stdout.clone();
    assert!(hist_out.contains("pwd"));
    assert!(hist_out.contains("cd .."));

    // `clear` removes the output strip.
    h.update(Message::ConsoleChanged("clear".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.console().output.is_none());

    // `refresh` reloads the active panel.
    h.fs.add_file("/home/alex/projects/sought/refreshed.txt", b"x".as_slice());
    h.update(Message::ConsoleChanged("refresh".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.active_entry_names().contains(&"refreshed.txt".to_string()));

    // `help` opens the native popup window and Escape closes it.
    h.update(Message::ConsoleChanged("help".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.windows.command_help_window().is_some());
    h.press_named(Named::Escape);
    assert!(h.app.windows.command_help_window().is_none());

    // Up/Down history navigation preserves draft text.
    h.update(Message::ConsoleFocused);
    h.update(Message::ConsoleChanged("partial draft".into()));
    h.press_named(Named::ArrowUp);
    assert_eq!(h.app.console().input, "help");
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.console().input, "partial draft");

    // Escape returns focus to the active panel.
    h.press_named(Named::Escape);
    assert!(!h.app.console().focused);

    // Persisted command_history is saved in MemorySessionStore.
    let saved = h
        .session_store
        .current()
        .expect("session should be persisted after running commands");
    assert!(saved.command_history.contains(&"pwd".to_string()));
    assert!(saved.command_history.contains(&"help".to_string()));
}

#[test]
fn console_external_commands_respect_execution_mode_and_local_guard() {
    use sought_config::CommandExecutionMode;
    use sought_console::CommandOutput;
    use sought_ui::launcher::LaunchEvent;

    // Non-local MockFs blocks external commands with an inline error.
    let mut non_local = TestHarness::new_with_fixture();
    non_local.update(Message::ConsoleChanged("touch nope.txt".into()));
    non_local.update(Message::ConsoleSubmit);
    assert!(non_local.launcher.take_events().is_empty());
    let err = non_local
        .app
        .console()
        .output
        .as_ref()
        .and_then(|o| o.error.as_deref())
        .unwrap_or("");
    assert!(err.contains("local filesystem"));

    // Local-path MockFs in Inline mode runs via MockLauncher::RunCommand and passes env.
    let mut local = TestHarness::new_with_local_mock_fixture();
    local.launcher.set_next_command_result(Ok(CommandOutput {
        exit_code: Some(0),
        stdout: "142 budget-2026.csv\n".into(),
        stderr: String::new(),
    }));
    local.update(Message::ConsoleChanged("export MODE=fast".into()));
    local.update(Message::ConsoleSubmit);
    local
        .update(Message::ConsoleChanged("wc -l budget-2026.csv".into()));
    local.update(Message::ConsoleSubmit);

    let events = local.launcher.take_events();
    assert_eq!(
        events,
        vec![LaunchEvent::RunCommand {
            command: "wc -l budget-2026.csv".into(),
            cwd: PathBuf::from("/home/alex/projects/sought"),
            env: vec![("MODE".into(), "fast".into())],
        }]
    );
    let out = local.app.console().output.as_ref().unwrap();
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(out.stdout, "142 budget-2026.csv\n");

    // ExternalTerminal mode runs via MockLauncher::RunCommandInTerminal.
    local.update(Message::SetCommandExecutionMode(
        CommandExecutionMode::ExternalTerminal,
    ));
    local.update(Message::ConsoleChanged("wget example.com".into()));
    local.update(Message::ConsoleSubmit);
    let events = local.launcher.take_events();
    assert_eq!(
        events,
        vec![LaunchEvent::RunCommandInTerminal {
            command: "wget example.com".into(),
            cwd: PathBuf::from("/home/alex/projects/sought"),
            env: vec![("MODE".into(), "fast".into())],
        }]
    );
    let ext_out = local.app.console().output.as_ref().unwrap();
    assert!(ext_out.in_terminal);
    assert!(ext_out.stdout.contains("wget example.com"));
}

#[test]
fn console_output_clears_on_dir_change_and_file_op_and_direct_typing_actions() {
    let mut h = TestHarness::new_with_fixture();

    // Directory change via Backspace clears inline output.
    h.update(Message::ConsoleChanged("pwd".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.console().output.is_some());
    h.press_named(Named::Backspace);
    assert!(h.app.console().output.is_none());

    // Starting a file operation (Copy) clears inline output.
    h.update(Message::ConsoleChanged("pwd".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.console().output.is_some());
    let file_idx = h
        .app
        .active_panel()
        .entries
        .iter()
        .position(|e| e.kind == sought_fs::EntryKind::File)
        .unwrap_or(1);
    h.update(Message::RowClicked(Side::Left, file_idx));
    h.press_named(Named::F5);
    assert!(h.app.dialog().is_some());
    h.press_named(Named::Enter);
    assert!(h.app.console().output.is_none());
    // Cancel and poll until the active operation window closes so main-window keys are active.
    if h.app.active_op_window().is_some() {
        h.update(Message::CancelActiveOp);
        for _ in 0..200 {
            h.update(Message::PollActiveOp);
            if h.app.active_op_window().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    assert!(h.app.active_op_window().is_none());

    // With direct_typing_action = None (default), typing a letter does nothing.
    h.press_char_with_mods("g", Modifiers::empty());
    assert!(!h.app.console().focused);
    assert!(!h.app.active_panel().filter_active);

    // With direct_typing_action = CommandPrompt, typing a letter focuses the console and inserts it.
    h.update(Message::SetDirectTypingAction(
        DirectTypingAction::CommandPrompt,
    ));
    h.press_char_with_mods("l", Modifiers::empty());
    assert!(h.app.console().focused);
    assert_eq!(h.app.console().input, "l");
    h.press_named(Named::Escape);
    assert!(!h.app.console().focused);

    // Quick filtering takes priority when active even with CommandPrompt enabled.
    h.update(Message::ConsoleChanged(String::new()));
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::ALT);
    assert!(h.app.active_panel().filter_active);
    h.press_char_with_mods("x", Modifiers::empty());
    assert!(!h.app.console().focused);
    assert!(h.app.console().input.is_empty());
    h.press_named(Named::Escape);
    assert!(!h.app.active_panel().filter_active);

    // With direct_typing_action = QuickSearchFilter, typing a letter starts quick filter.
    h.update(Message::SetDirectTypingAction(
        DirectTypingAction::QuickSearchFilter,
    ));
    h.press_char_with_mods("d", Modifiers::empty());
    assert!(h.app.active_panel().filter_active);
    assert_eq!(h.app.active_panel().filter, "d");
    assert!(!h.app.console().focused);
}

#[test]
fn tab_directory_history_keyboard_dropdown_and_session_persistence() {
    use sought_config::TabHistorySession;

    let primary = if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    };

    let mut h = TestHarness::new_with_fixture();
    let start = h.app.active_panel().cwd.clone();
    assert_eq!(h.app.active_panel().history.entries, vec![start.clone()]);
    assert_eq!(h.app.active_panel().history.index, 0);

    // Navigate via breadcrumb up to parent, then to root.
    let parent = start.parent().unwrap().to_path_buf();
    let root = PathBuf::from("/");
    h.update(Message::BreadcrumbClicked(Side::Left, parent.clone()));
    h.update(Message::BreadcrumbClicked(Side::Left, root.clone()));
    assert_eq!(h.app.active_panel().cwd, root);
    assert_eq!(
        h.app.active_panel().history.entries,
        vec![start.clone(), parent.clone(), root.clone()]
    );
    assert_eq!(h.app.active_panel().history.index, 2);

    // Ctrl/Cmd + Left moves backward in history.
    h.press_named_with_mods(Named::ArrowLeft, primary);
    assert_eq!(h.app.active_panel().cwd, parent);
    assert_eq!(h.app.active_panel().history.index, 1);

    // Ctrl/Cmd + Left again moves back to start.
    h.press_named_with_mods(Named::ArrowLeft, primary);
    assert_eq!(h.app.active_panel().cwd, start);
    assert_eq!(h.app.active_panel().history.index, 0);

    // Ctrl/Cmd + Right moves forward in history.
    h.press_named_with_mods(Named::ArrowRight, primary);
    assert_eq!(h.app.active_panel().cwd, parent);
    assert_eq!(h.app.active_panel().history.index, 1);

    // Extra modifier (Ctrl+Shift+Left) must not trigger history navigation.
    h.press_named_with_mods(Named::ArrowLeft, primary | Modifiers::SHIFT);
    assert_eq!(h.app.active_panel().cwd, parent);
    assert_eq!(h.app.active_panel().history.index, 1);

    // Toggle history dropdown, verify overlay renders, then click an entry to jump.
    h.update(Message::ToggleHistoryDropdown(Side::Left));
    assert_eq!(h.app.history_dropdown(), Some(Side::Left));
    let mut ui = iced_test::Simulator::with_size(
        iced::Settings::default(),
        TEST_WINDOW_SIZE,
        h.app.view(h.app.windows.main_window_id()),
    );
    let _ = ui
        .find("/")
        .expect("history dropdown should render root entry");
    drop(ui);

    // Escape closes the dropdown without changing cwd.
    h.press_named(Named::Escape);
    assert_eq!(h.app.history_dropdown(), None);
    assert_eq!(h.app.active_panel().cwd, parent);

    // Open dropdown again and select root (index 2).
    h.update(Message::ToggleHistoryDropdown(Side::Left));
    h.update(Message::HistoryEntryClicked(Side::Left, 2));
    assert_eq!(h.app.history_dropdown(), None);
    assert_eq!(h.app.active_panel().cwd, root);
    assert_eq!(h.app.active_panel().history.index, 2);

    // Session store persists per-tab history alongside tab paths.
    let saved = h
        .session_store
        .current()
        .expect("session should be persisted after navigation");
    assert_eq!(
        saved.left.history[0],
        TabHistorySession {
            entries: vec![start.clone(), parent.clone(), root.clone()],
            index: 2,
        }
    );

    // Restoring from a session store preserves each tab's history and index.
    let mut saved_mid = saved.clone();
    saved_mid.left.tabs[0] = parent.clone();
    saved_mid.left.history[0].index = 1;
    let restored = TestHarness::with_fs_and_stores(
        h.fs.clone(),
        start.clone(),
        root.clone(),
        MemoryConfigStore::new(),
        MemorySessionStore::with_session(saved_mid),
    );
    assert_eq!(restored.app.active_panel().cwd, parent);
    assert_eq!(restored.app.active_panel().history.index, 1);
    assert_eq!(
        restored.app.active_panel().history.entries,
        vec![start, parent, root]
    );
}

#[test]
fn cd_history_offset_moves_back_without_truncating_forward() {
    let mut h = TestHarness::new_with_fixture();
    let start = h.app.active_panel().cwd.clone();
    let parent = start.parent().unwrap().to_path_buf();
    let grandparent = parent.parent().unwrap().to_path_buf();
    let root = PathBuf::from("/");

    h.update(Message::BreadcrumbClicked(Side::Left, parent.clone()));
    h.update(Message::BreadcrumbClicked(Side::Left, grandparent.clone()));
    h.update(Message::BreadcrumbClicked(Side::Left, root.clone()));
    assert_eq!(
        h.app.active_panel().history.entries,
        vec![
            start.clone(),
            parent.clone(),
            grandparent.clone(),
            root.clone()
        ]
    );
    assert_eq!(h.app.active_panel().history.index, 3);

    // `cd -1` steps back one directory without truncating forward history.
    h.update(Message::ConsoleChanged("cd -1".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, grandparent);
    assert_eq!(h.app.active_panel().history.index, 2);
    assert_eq!(h.app.active_panel().history.entries.len(), 4);

    // `cd -2` steps back two more directories (to `start`).
    h.update(Message::ConsoleChanged("cd -2".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, start);
    assert_eq!(h.app.active_panel().history.index, 0);
    assert_eq!(h.app.active_panel().history.entries.len(), 4);

    // Out-of-range offset reports an error and leaves cwd/history unchanged.
    h.update(Message::ConsoleChanged("cd -1".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, start);
    let err = h
        .app
        .console()
        .output
        .as_ref()
        .and_then(|o| o.error.as_deref())
        .unwrap_or("");
    assert!(err.contains("no earlier directory"));

    // Forward history is still intact after `cd -N`.
    let primary = if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    };
    h.press_named_with_mods(Named::ArrowRight, primary);
    assert_eq!(h.app.active_panel().cwd, parent);
    assert_eq!(h.app.active_panel().history.index, 1);
}

#[test]
fn tab_sort_order_persists_in_session() {
    use sought_config::{TabSortKey, TabSortOrder, TabSortSession};

    let mut h = TestHarness::new_with_fixture();

    // Open a second tab on the left panel.
    h.press_char_with_mods("t", Modifiers::CTRL);
    assert_eq!(h.app.left_tabs().tabs.len(), 2);

    // Sort tab 0 by Size descending, tab 1 by Date ascending.
    h.update(Message::TabSelected(Side::Left, 0));
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Size));
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Size));
    assert_eq!(h.app.left_tabs().tabs[0].sort.key, SortKey::Size);
    assert_eq!(h.app.left_tabs().tabs[0].sort.order, SortOrder::Desc);

    h.update(Message::TabSelected(Side::Left, 1));
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Date));
    assert_eq!(h.app.left_tabs().tabs[1].sort.key, SortKey::Date);
    assert_eq!(h.app.left_tabs().tabs[1].sort.order, SortOrder::Asc);

    // Verify MemorySessionStore persisted each tab's sort independently.
    let saved = h
        .session_store
        .current()
        .expect("session should be persisted after sorting");
    assert_eq!(
        saved.left.sort,
        vec![
            TabSortSession {
                key: TabSortKey::Size,
                order: TabSortOrder::Desc,
            },
            TabSortSession {
                key: TabSortKey::Date,
                order: TabSortOrder::Asc,
            },
        ]
    );

    // Restoring from session restores each tab's sort key and order.
    let restored = TestHarness::with_fs_and_stores(
        h.fs.clone(),
        PathBuf::from("/"),
        PathBuf::from("/"),
        MemoryConfigStore::new(),
        MemorySessionStore::with_session(saved),
    );
    assert_eq!(restored.app.left_tabs().tabs[0].sort.key, SortKey::Size);
    assert_eq!(restored.app.left_tabs().tabs[0].sort.order, SortOrder::Desc);
    assert_eq!(restored.app.left_tabs().tabs[1].sort.key, SortKey::Date);
    assert_eq!(restored.app.left_tabs().tabs[1].sort.order, SortOrder::Asc);
}

#[test]
fn standalone_preview_window_and_quick_view_shortcuts() {
    let mut h = TestHarness::new_with_fixture();
    h.fs.add_file("/home/alex/projects/sought/binary.bin", vec![0u8, 1, 2, 3, 255]);
    h.press_char_with_mods("r", Modifiers::CTRL);

    // Move cursor to README.md and open standalone preview window via F3.
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, readme_idx));
    h.press_named(Named::F3);

    assert_eq!(h.app.preview.windows.len(), 1);
    let win_id = *h.app.preview.windows.keys().next().unwrap();
    assert!(h.app.title(win_id).contains("README.md"));
    h.assert_window_renders(win_id, Size::new(900.0, 680.0));

    // Switch viewer with `2` and close with `q`.
    h.press_char("2");
    assert_eq!(h.app.preview.windows.len(), 1);
    h.press_char("q");
    assert!(h.app.preview.windows.is_empty());

    // Open inline Quick View via Ctrl+Q, verify render, cursor tracking, and Tab swap.
    h.press_char_with_mods("q", Modifiers::CTRL);
    assert!(h.app.preview.is_quick_view_active());
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);

    let bin_idx = h.cursor_index_of(Side::Left, "binary.bin");
    h.update(Message::RowClicked(Side::Left, bin_idx));
    assert_eq!(
        h.app
            .preview
            .quick_view
            .as_ref()
            .unwrap()
            .previewer
            .entry()
            .display_file_name(),
        "binary.bin"
    );

    // Default Tab behavior is SwapSide.
    assert_eq!(h.app.active_side(), Side::Left);
    h.press_named(Named::Tab);
    assert_eq!(h.app.active_side(), Side::Right);

    // Switch Tab behavior to FocusPreview and verify Escape closes focused Quick View.
    h.update(Message::SetQuickViewTabBehavior(
        sought_config::QuickViewTabBehavior::FocusPreview,
    ));
    h.press_named(Named::Tab);
    assert!(h.app.preview.is_quick_view_focused());
    h.press_named(Named::Escape);
    assert!(!h.app.preview.is_quick_view_active());

    // Open Options -> Preview category and assert headless render.
    h.update(Message::OpenOptions);
    h.update(Message::SelectOptionsCategory(CategoryId::Preview));
    let opts_id = h.app.windows.options_window().expect("options window open");
    h.assert_window_renders(opts_id, Size::new(680.0, 460.0));
}

#[cfg(feature = "preview-code")]
#[test]
fn code_preview_viewer_defaults_for_rust_file_and_renders() {
    let mut h = TestHarness::new_with_fixture();
    h.fs.add_file(
        "/home/alex/projects/sought/sample.rs",
        b"/// Greeting helper\npub fn greet(name: &str) -> String {\n    format!(\"hello {name}\")\n}\n".to_vec(),
    );
    h.press_char_with_mods("r", Modifiers::CTRL);

    let rs_idx = h.cursor_index_of(Side::Left, "sample.rs");
    h.update(Message::RowClicked(Side::Left, rs_idx));
    h.press_named(Named::F3);

    assert_eq!(h.app.preview.windows.len(), 1);
    let win_id = *h.app.preview.windows.keys().next().unwrap();
    let previewer = h.app.preview.windows.get(&win_id).unwrap();
    assert_eq!(previewer.active_module_label(), Some("Code"));
    h.assert_window_renders(win_id, Size::new(900.0, 680.0));

    // Switch to plain Text via `2`, then back to Code via `1`, and close.
    h.press_char("2");
    assert_eq!(
        h.app.preview.windows.get(&win_id).unwrap().active_module_label(),
        Some("Text")
    );
    h.press_char("1");
    assert_eq!(
        h.app.preview.windows.get(&win_id).unwrap().active_module_label(),
        Some("Code")
    );
    h.press_char("q");
    assert!(h.app.preview.windows.is_empty());
}

#[test]
fn preview_image_switched_to_text_viewer_renders_without_cosmic_text_panic() {
    let mut h = TestHarness::new_with_fixture();
    // Valid 1x1 PNG followed by trailing bytes containing RTL UTF-8 + ASCII RS (0x1E)
    // + bare CR + NEL (U+0085) + U+2029, which previously caused cosmic-text::ShapeLine::build
    // to panic on mixed bidi paragraphs when switching to the Text viewer.
    let mut png_bytes: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
        0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, // IHDR chunk
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, // 1x1
        0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xDE,
        0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, // IDAT chunk
        0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00,
        0x18, 0xDD, 0x8D, 0xB0,
        0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, // IEND chunk
        0xAE, 0x42, 0x60, 0x82,
    ];
    png_bytes.extend_from_slice("שלום\x1Ehello\rworld\u{0085}abc\u{2029}xyz".as_bytes());
    h.fs.add_file("/home/alex/projects/sought/shot.png", png_bytes);
    h.press_char_with_mods("r", Modifiers::CTRL);

    let shot_idx = h.cursor_index_of(Side::Left, "shot.png");
    h.update(Message::RowClicked(Side::Left, shot_idx));
    h.press_named(Named::F3);

    let win_id = *h.app.preview.windows.keys().next().expect("preview window open");
    h.assert_window_renders(win_id, Size::new(900.0, 680.0));

    // Switch from Image (1) to Text (2) and verify rendering succeeds without panicking.
    h.press_char("2");
    assert_eq!(
        h.app.preview.windows.get(&win_id).unwrap().active_module_label(),
        Some("Text")
    );
    h.assert_window_renders(win_id, Size::new(900.0, 680.0));
}

#[test]
fn quick_view_follows_mouse_hover_when_single_click_mode_enabled() {
    let mut h = TestHarness::new_with_fixture();
    h.update(Message::SetOpenFolderOnSingleClick(true));
    h.update(Message::ToggleQuickView);
    assert!(h.app.preview.is_quick_view_active());

    let alpha_idx = h.cursor_index_of(Side::Left, "alpha.rs");
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");

    h.update(Message::CursorMoved(iced::Point::new(120.0, 240.0)));
    h.update(Message::RowHovered(Side::Left, alpha_idx));
    assert_eq!(
        h.app
            .preview
            .quick_view
            .as_ref()
            .unwrap()
            .previewer
            .entry()
            .display_file_name(),
        "alpha.rs"
    );

    h.update(Message::CursorMoved(iced::Point::new(120.0, 280.0)));
    h.update(Message::RowHovered(Side::Left, readme_idx));
    assert_eq!(
        h.app
            .preview
            .quick_view
            .as_ref()
            .unwrap()
            .previewer
            .entry()
            .display_file_name(),
        "README.md"
    );

    // When disabled, hovering moves the cursor without updating Quick View.
    h.update(Message::SetQuickViewFollowHover(false));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 320.0)));
    h.update(Message::RowHovered(Side::Left, alpha_idx));
    assert_eq!(h.app.active_panel().cursor, alpha_idx);
    assert_eq!(
        h.app
            .preview
            .quick_view
            .as_ref()
            .unwrap()
            .previewer
            .entry()
            .display_file_name(),
        "README.md"
    );
}

#[test]
fn native_pinch_zoom_routes_to_standalone_window_and_quick_view() {
    let mut h = TestHarness::new_with_fixture();
    let png_bytes: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
        0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
        0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xDE,
        0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54,
        0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00,
        0x18, 0xDD, 0x8D, 0xB0,
        0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
        0xAE, 0x42, 0x60, 0x82,
    ];
    h.fs.add_file("/home/alex/projects/sought/zoom.png", png_bytes);
    h.press_char_with_mods("r", Modifiers::CTRL);

    let idx = h.cursor_index_of(Side::Left, "zoom.png");
    h.update(Message::RowClicked(Side::Left, idx));
    h.press_named(Named::F3);

    let win_id = *h.app.preview.windows.keys().next().expect("preview window open");
    h.update(Message::PinchZoom {
        window_id: win_id,
        factor: 1.5,
    });
    h.assert_window_renders(win_id, Size::new(900.0, 680.0));

    // Close standalone window and test inline Quick View pinch routing.
    h.press_char("q");
    h.update(Message::ToggleQuickView);
    h.update(Message::CursorMoved(iced::Point::new(
        TEST_WINDOW_SIZE.width * 0.75,
        240.0,
    )));
    h.update(Message::PinchZoom {
        window_id: h.main_window(),
        factor: 1.25,
    });
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);
}

#[test]
fn fs_watch_debounces_listener_creation_and_reloads_active_panel() {
    use sought_ui::app::{WATCH_CREATE_DEBOUNCE, WATCH_EVENT_DEBOUNCE, WATCH_EVENT_MAX_WAIT};
    use std::time::{Duration, Instant};

    let mut h = TestHarness::new_with_fixture();
    let left_dir = PathBuf::from("/home/alex/projects/sought");
    let docs_dir = PathBuf::from("/home/alex/Documents");

    // Immediately after startup, watches are queued for creation — none created yet.
    assert_eq!(h.fs.active_watch_count(), 0);
    assert_eq!(h.app.watch.active_watch_count(), 0);
    assert_eq!(h.app.watch.pending_create_count(), 2);

    // Navigating away before the 1s debounce cancels the queued watch without touching the FS.
    let t0 = Instant::now();
    h.app.sync_watches_at(t0);
    let task = h.app.flush_watches_at(t0 + Duration::from_millis(500));
    h.run_task(task);
    assert_eq!(h.fs.active_watch_count(), 0);

    // Staying in the directory past WATCH_CREATE_DEBOUNCE creates both watches.
    let task = h
        .app
        .flush_watches_at(t0 + WATCH_CREATE_DEBOUNCE + Duration::from_millis(10));
    h.run_task(task);
    assert_eq!(h.fs.active_watch_count(), 2);
    assert_eq!(h.app.watch.active_watch_count(), 2);

    // Mutate the left directory externally; event is queued and debounced.
    let new_file = left_dir.join("external_new.txt");
    h.fs.add_file(&new_file, b"hello watch");
    let t_evt = t0 + WATCH_CREATE_DEBOUNCE + Duration::from_millis(50);
    h.app.drain_watch_notifications_for_test(t_evt);
    assert_eq!(h.app.watch.pending_event_count(), 1);
    assert!(!h.active_entry_names().contains(&"external_new.txt".to_string()));

    // Before the 150ms quiet window, no reload fires yet.
    let task = h.app.flush_watches_at(t_evt + Duration::from_millis(80));
    h.run_task(task);
    assert!(!h.active_entry_names().contains(&"external_new.txt".to_string()));

    // Sustained burst keeps pushing last_event forward, but flushes at WATCH_EVENT_MAX_WAIT (500ms).
    let second_file = left_dir.join("external_burst.txt");
    h.fs.add_file(&second_file, b"burst");
    h.app
        .drain_watch_notifications_for_test(t_evt + Duration::from_millis(450));
    let task = h
        .app
        .flush_watches_at(t_evt + WATCH_EVENT_MAX_WAIT + Duration::from_millis(1));
    h.run_task(task);
    let names = h.active_entry_names();
    assert!(names.contains(&"external_new.txt".to_string()));
    assert!(names.contains(&"external_burst.txt".to_string()));

    // Also verify quiet-window flush (150ms after a single event).
    let third_file = left_dir.join("external_single.txt");
    h.fs.add_file(&third_file, b"single");
    let t_single = t_evt + Duration::from_secs(1);
    h.app.drain_watch_notifications_for_test(t_single);
    let task = h
        .app
        .flush_watches_at(t_single + WATCH_EVENT_DEBOUNCE + Duration::from_millis(1));
    h.run_task(task);
    assert!(h.active_entry_names().contains(&"external_single.txt".to_string()));

    // Disabling auto_refresh drops all active watches immediately and suppresses updates.
    h.update(Message::SetAutoRefresh(false));
    assert_eq!(h.fs.active_watch_count(), 0);
    assert_eq!(h.app.watch.active_watch_count(), 0);
    assert!(!h.saved_config().unwrap().file_browsing.auto_refresh);

    // Re-enable and verify deduplication when both panels view the same directory.
    h.update(Message::SetAutoRefresh(true));
    h.update(Message::BreadcrumbClicked(Side::Right, left_dir.clone()));
    let t_dedup = Instant::now();
    h.app.sync_watches_at(t_dedup);
    let task = h
        .app
        .flush_watches_at(t_dedup + WATCH_CREATE_DEBOUNCE + Duration::from_millis(10));
    h.run_task(task);
    assert_eq!(
        h.fs.active_watch_count(),
        1,
        "left and right panels viewing the same dir should share one watch"
    );
    assert_ne!(left_dir, docs_dir);
    let shared_file = left_dir.join("shared_update.txt");
    h.fs.add_file(&shared_file, b"shared");
    let t_shared = t_dedup + WATCH_CREATE_DEBOUNCE + Duration::from_millis(20);
    h.app.drain_watch_notifications_for_test(t_shared);
    let task = h
        .app
        .flush_watches_at(t_shared + WATCH_EVENT_DEBOUNCE + Duration::from_millis(1));
    h.run_task(task);
    let left_names: Vec<String> = h
        .app
        .left_tabs()
        .active_tab()
        .entries
        .iter()
        .map(|e| e.display_file_name())
        .collect();
    let right_names: Vec<String> = h
        .app
        .right_tabs()
        .active_tab()
        .entries
        .iter()
        .map(|e| e.display_file_name())
        .collect();
    assert!(left_names.contains(&"shared_update.txt".to_string()));
    assert!(right_names.contains(&"shared_update.txt".to_string()));
}

#[test]
fn prevent_locked_tab_navigation_option_blocks_dir_changes() {
    let mut h = TestHarness::new_with_fixture();
    let start_dir = h.app.active_panel().cwd.clone();
    let crates_dir = start_dir.join("crates");
    assert!(h.fs.exists(&crates_dir));

    // Lock the active tab.
    h.update(Message::TabRightClicked(Side::Left, 0));
    h.click_main("Lock tab");
    assert!(h.app.left_tabs().tabs[0].locked);

    // With the option disabled (default), locked tabs can still navigate.
    assert!(!h.app.config().file_browsing.prevent_locked_tab_navigation);
    h.update(Message::BreadcrumbClicked(Side::Left, crates_dir.clone()));
    assert_eq!(h.app.active_panel().cwd, crates_dir);

    // Enable the option and verify it persists to config.
    h.update(Message::SetPreventLockedTabNavigation(true));
    assert!(h.app.config().file_browsing.prevent_locked_tab_navigation);
    let saved_cfg = h
        .config_store
        .current()
        .expect("config should be persisted");
    assert!(saved_cfg.file_browsing.prevent_locked_tab_navigation);

    // Navigation via breadcrumb, Backspace (go up), and history back are all blocked with a popup.
    h.update(Message::BreadcrumbClicked(Side::Left, start_dir.clone()));
    assert_eq!(h.app.active_panel().cwd, crates_dir);
    assert!(matches!(h.app.dialog(), Some((_, Dialog::LockedTabNotice))));
    h.press_named(Named::Enter);
    assert!(h.app.dialog().is_none());

    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().cwd, crates_dir);
    assert!(matches!(h.app.dialog(), Some((_, Dialog::LockedTabNotice))));
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());

    h.press_named_with_mods(Named::ArrowLeft, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().cwd, crates_dir);
    assert!(matches!(h.app.dialog(), Some((_, Dialog::LockedTabNotice))));
    h.update(Message::DialogConfirm);
    assert!(h.app.dialog().is_none());

    // Reloading the current directory still works.
    h.fs.add_file(crates_dir.join("reload_check.txt"), b"ok");
    h.press_char_with_mods("r", Modifiers::CTRL);
    assert!(h
        .active_entry_names()
        .contains(&"reload_check.txt".to_string()));

    // Unlocking the tab re-enables directory changes.
    h.update(Message::TabRightClicked(Side::Left, 0));
    h.click_main("Unlock tab");
    assert!(!h.app.left_tabs().tabs[0].locked);

    h.update(Message::BreadcrumbClicked(Side::Left, start_dir.clone()));
    assert_eq!(h.app.active_panel().cwd, start_dir);
}

#[test]
fn clipboard_copy_paste_same_dir_and_different_dir_conflict() {
    use sought_clipboard::{ClipboardContent, ClipboardFiles, FileTransferKind};

    let mut h = TestHarness::new_with_local_mock_fixture();
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::RowClicked(Side::Left, notes_idx));

    // Ctrl+C copies local paths to the OS MockClipboard.
    h.press_char_with_mods("c", Modifiers::CTRL);
    assert_eq!(
        h.clipboard.snapshot(),
        ClipboardContent::Files(ClipboardFiles {
            kind: FileTransferKind::Copy,
            paths: vec![PathBuf::from("/home/alex/projects/sought/notes.txt")],
        })
    );

    // Ctrl+V in the same directory auto-renames using conflict numbering ("notes (1).txt").
    h.press_char_with_mods("v", Modifiers::CTRL);
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/projects/sought/notes (1).txt"));

    // Switch to right panel (/home/alex/Documents) and paste -> copies cleanly.
    h.press_named(Named::Tab);
    h.press_char_with_mods("v", Modifiers::CTRL);
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));

    // Pasting again into a *different* directory collides and opens the interactive conflict dialog.
    h.press_char_with_mods("v", Modifiers::CTRL);
    let conflict_win = h
        .app
        .active_op_window()
        .expect("conflict dialog window should open");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !h.app.has_active_conflict() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for conflict");
        h.update(Message::PollActiveOp);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.assert_window_renders(conflict_win, Size::new(560.0, 290.0));
    h.update(Message::ResolveConflict(sought_fs::ConflictResolution::AutoRename));
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes (1).txt"));
}

#[test]
fn clipboard_cut_dims_source_and_clears_after_paste() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    let idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::RowClicked(Side::Left, idx));

    // Ctrl+X marks the item for cut and dims it only on the matching Arc<dyn FileSystem>.
    h.press_char_with_mods("x", Modifiers::CTRL);
    let cut_paths = h
        .app
        .clipboard
        .cut_paths_for(&h.app.left_tabs().active_tab().fs)
        .expect("cut state should be set for matching fs");
    assert!(cut_paths.contains(&PathBuf::from("/home/alex/projects/sought/notes.txt")));

    // Paste into right panel moves the file and clears cut state + OS clipboard.
    h.press_named(Named::Tab);
    h.press_char_with_mods("v", Modifiers::CTRL);
    h.wait_for_active_op();
    assert!(!h.fs_exists("/home/alex/projects/sought/notes.txt"));
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));
    assert!(h.app.clipboard.cut_state.is_none());
    assert_eq!(h.clipboard.snapshot(), sought_clipboard::ClipboardContent::Empty);
}

#[test]
fn clipboard_non_local_fs_never_leaks_virtual_paths_and_copy_paths_works() {
    use sought_clipboard::ClipboardContent;

    let mut h = TestHarness::new_with_fixture();
    let idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::RowClicked(Side::Left, idx));

    // Non-local MockFs must NOT write virtual paths to the OS MockClipboard.
    h.press_char_with_mods("c", Modifiers::CTRL);
    assert_eq!(h.clipboard.snapshot(), ClipboardContent::Empty);

    // In-app paste still works via internal_clipboard streaming through FileSystem.
    h.press_named(Named::Tab);
    h.press_char_with_mods("v", Modifiers::CTRL);
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));

    // Ctrl+Shift+C copies path strings even on non-local backends.
    h.press_named(Named::Tab);
    h.press_char_with_mods("c", Modifiers::CTRL | Modifiers::SHIFT);
    match h.clipboard.snapshot() {
        ClipboardContent::Data(data) => {
            assert_eq!(
                String::from_utf8(data.bytes).unwrap(),
                "/home/alex/projects/sought/notes.txt"
            );
        }
        other => panic!("expected text path on clipboard, got {other:?}"),
    }
}

#[test]
fn clipboard_create_file_from_png_and_text_data() {
    use sought_clipboard::{ClipboardData, ClipboardDataKind};

    let mut h = TestHarness::new_with_fixture();
    let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
    h.clipboard.set_data(ClipboardData::with_dimensions(
        ClipboardDataKind::Png,
        png_bytes.clone(),
        Some((128, 64)),
    ));

    // Ctrl+V with image data opens CreateFromClipboard dialog and renders cleanly.
    h.press_char_with_mods("v", Modifiers::CTRL);
    let (dlg_id, dlg) = h.app.dialog().expect("CreateFromClipboard dialog should open");
    match dlg {
        sought_ui::app::Dialog::CreateFromClipboard { filename, data } => {
            assert!(filename.ends_with(".png"));
            assert_eq!(data.dimensions, Some((128, 64)));
        }
        other => panic!("unexpected dialog: {other:?}"),
    }
    h.assert_window_renders(dlg_id, Size::new(460.0, 175.0));

    h.update(Message::DialogInputChanged("shot.png".to_string()));
    h.update(Message::DialogConfirm);
    assert_eq!(
        h.fs.read_file_bytes(Path::new("/home/alex/projects/sought/shot.png"))
            .as_deref(),
        Some(png_bytes.as_slice())
    );

    // Escape dismisses plain-text prompt without creating a file.
    h.clipboard.set_data(ClipboardData::new(
        ClipboardDataKind::Text,
        b"hello from clipboard".to_vec(),
    ));
    h.press_char_with_mods("v", Modifiers::CTRL);
    assert!(h.app.dialog().is_some());
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());
}

#[test]
fn clipboard_edit_menu_and_context_menu_render_and_text_inputs_isolated() {
    let mut h = TestHarness::new_with_fixture();
    let main_id = h.main_window();

    // Select a real entry (initial cursor is on `..`, which has no operation targets).
    let idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::RowClicked(Side::Left, idx));

    // Edit menu opens and renders cleanly.
    h.click_main("Edit");
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    h.click_main("Copy Path(s)");
    assert!(matches!(
        h.clipboard.snapshot(),
        sought_clipboard::ClipboardContent::Data(_)
    ));

    // Context menu renders with Copy / Cut / Copy Path / Paste and New -> From Clipboard...
    h.open_context_menu_on(Side::Left, idx);
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    h.update(Message::ContextShowNewSubmenu);
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    h.update(Message::CloseContextMenu);

    // While console is focused, Ctrl+C must not overwrite the clipboard with file paths.
    use sought_clipboard::Clipboard;
    h.clipboard.clear().unwrap();
    h.update(Message::ConsoleFocused);
    h.press_char_with_mods("c", Modifiers::CTRL);
    assert_eq!(
        h.clipboard.snapshot(),
        sought_clipboard::ClipboardContent::Empty
    );
}

#[test]
fn drive_bar_navigation_mount_unmount_hotplug_and_options() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    let main_id = h.main_window();

    // Default fixture hides `efi` (hint_ignore = true) and shows Home, /, data, and unmounted USB.
    let labels: Vec<String> = h.app.drives.drives().iter().map(|d| d.label.clone()).collect();
    assert!(labels.contains(&"Home".to_string()));
    assert!(labels.contains(&"/".to_string()));
    assert!(labels.contains(&"data".to_string()));
    assert!(labels.contains(&"USB".to_string()));
    assert!(!labels.contains(&"EFI".to_string()));
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);

    // Enabling show_ignored reveals the EFI volume and persists config.
    h.update(Message::SetShowIgnoredDrives(true));
    assert!(h.app.drives.drives().iter().any(|d| d.label == "EFI"));
    assert!(h.config_store.current().expect("saved config").drives.show_ignored);

    // Left-click mounted `data` drive navigates to `/data`.
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/data"));

    // Enter `/data/backups`, switch to `/`, then test LastVisited vs Root behavior.
    h.update(Message::BreadcrumbClicked(
        Side::Left,
        PathBuf::from("/data/backups"),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/data/backups")
    );

    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("root".into()),
    ));
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/"));

    // In default Root mode, clicking `data` returns to `/data`.
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/data"));

    // In LastVisited mode, switching away and back restores `/data/backups`.
    h.update(Message::SetDriveClickBehavior(
        sought_config::DriveClickBehavior::LastVisited,
    ));
    h.update(Message::BreadcrumbClicked(
        Side::Left,
        PathBuf::from("/data/backups"),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/data/backups")
    );
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("root".into()),
    ));
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/data/backups")
    );

    // Left-click unmounted USB mounts asynchronously and navigates into it.
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("usb".into()),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/run/media/mock/USB")
    );
    assert!(h.drives.take_calls().contains(&"mount:usb".to_string()));

    // Middle-clicking a drive opens it in a new tab.
    let tabs_before = h.app.left_tabs().tabs.len();
    h.update(Message::DriveMiddleClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(h.app.left_tabs().tabs.len(), tabs_before + 1);
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/data"));

    // Right-click context menu renders and unmounting the active USB drive falls back to Home.
    h.update(Message::TabSelected(Side::Left, 0));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/run/media/mock/USB")
    );
    h.update(Message::DriveRightClicked(
        Side::Left,
        sought_drives::DriveId("usb".into()),
    ));
    assert!(h.app.menus.drive_context_menu().is_some());
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    h.update(Message::DriveContextUnmount);
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/home/alex")
    );
    assert!(h.drives.take_calls().contains(&"unmount:usb".to_string()));

    // Ejecting a drive removes it on hotplug refresh.
    h.update(Message::DriveRightClicked(
        Side::Left,
        sought_drives::DriveId("usb".into()),
    ));
    h.update(Message::DriveContextEject);
    assert!(!h.app.drives.drives().iter().any(|d| d.label == "USB"));

    // Hotplug event reloads updated drive list.
    let mut updated = common::build_fixture_drives();
    updated.retain(|d| d.id.0 != "data");
    h.drives.set_drives(updated);
    h.update(Message::DriveHotplugChanged);
    assert!(!h.app.drives.drives().iter().any(|d| d.label == "data"));

    // Options → Drives category renders cleanly.
    h.update(Message::OpenOptions);
    h.update(Message::SelectOptionsCategory(CategoryId::Drives));
    let opts_id = h.app.windows.options_window().expect("options window open");
    h.assert_window_renders(opts_id, Size::new(720.0, 480.0));
}

#[test]
fn config_warnings_clear_on_save_and_refresh() {
    let mut h = TestHarness::new_with_fixture();
    assert!(h.app.config_warnings().is_empty());

    // Simulate a warning loaded from config.toml (e.g. an unknown key).
    h.update(Message::ConfigWarningsRefreshed {
        warnings: vec!["Unknown configuration key 'command_line.focus_on_type'".into()],
        error: None,
    });
    assert_eq!(h.app.config_warnings().len(), 1);
    h.update(Message::OpenOptions);
    let opts_id = h.app.windows.options_window().expect("options window open");
    h.assert_window_renders(opts_id, Size::new(680.0, 460.0));

    // Saving config clears stale warnings because sought writes the canonical schema.
    h.update(Message::ConfigSaved(Ok(())));
    assert!(h.app.config_warnings().is_empty());
    assert!(h.app.config_error().is_none());

    // Refreshing after external cleanup clears warnings and errors.
    h.update(Message::ConfigWarningsRefreshed {
        warnings: vec!["Unknown configuration key 'old_key'".into()],
        error: Some("parse error".into()),
    });
    assert_eq!(h.app.config_warnings().len(), 1);
    assert_eq!(h.app.config_error(), Some("parse error"));

    h.update(Message::ConfigWarningsRefreshed {
        warnings: Vec::new(),
        error: None,
    });
    assert!(h.app.config_warnings().is_empty());
    assert!(h.app.config_error().is_none());
}
