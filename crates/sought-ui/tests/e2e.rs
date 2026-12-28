mod common;

use common::{TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::Size;
use sought_config::{
    MemoryConfigStore, MemorySessionStore, QuickFilterCase, QuickFilterShortcut, ResizableColumn,
};
use sought_fs::{SortKey, SortOrder};
use sought_ui::app::{Dialog, Message, Side, TopMenu};
use sought_ui::launcher::LaunchEvent;
use sought_ui::ui::options::CategoryId;
use std::path::{Path, PathBuf};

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

    // Space on `..` (index 0) does not mark `..`, but advances cursor to 1.
    h.press_named(Named::Space);
    assert!(h.app.active_panel().marked.is_empty());
    assert_eq!(h.app.active_panel().cursor, 1);

    // Space on index 1 marks it and advances cursor.
    h.press_named(Named::Space);
    assert_eq!(h.app.active_panel().marked.len(), 1);
    assert_eq!(h.app.active_panel().cursor, 2);

    // Use top menu `Mark` -> `Select All` via Simulator clicks!
    h.click_main("Mark");
    assert_eq!(h.app.open_menu(), Some(TopMenu::Mark));
    h.click_main("Select All");
    assert_eq!(h.app.open_menu(), None);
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
    // Should keep `..` and match `README.md` (case-insensitive by default).
    let names = h.active_entry_names();
    assert_eq!(names[0], "..");
    assert!(names.contains(&"README.md".to_string()));
    assert!(!names.contains(&"Cargo.toml".to_string()));

    // Smart case: uppercase letter triggers case-sensitive match.
    h.update(Message::SetQuickFilterCase(QuickFilterCase::Smart));
    h.update(Message::FilterChanged("Re".to_string()));
    assert!(!h.active_entry_names().contains(&"README.md".to_string()));
    h.update(Message::FilterChanged("RE".to_string()));
    assert!(h.active_entry_names().contains(&"README.md".to_string()));

    // Escape clears quick filter and restores all entries.
    h.press_named(Named::Escape);
    assert!(!h.app.active_panel().filter_active);
    assert!(h.active_entry_names().contains(&"Cargo.toml".to_string()));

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
    let mut h = TestHarness::new_with_fixture();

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
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Copy");
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));
    assert!(h.fs_exists("/home/alex/projects/sought/notes.txt"));
    assert_eq!(
        h.fs.read_file_bytes(Path::new("/home/alex/Documents/notes.txt"))
            .as_deref(),
        Some(b"remember to test everything\n".as_slice())
    );

    // 4. Copy collision guard: copying `notes.txt` again fails cleanly without overwriting.
    h.press_named(Named::F5);
    h.update(Message::DialogConfirm);
    h.wait_for_active_op();
    assert!(h.app.active_panel().error.is_some());

    // 5. F6 -> Move `scratch.txt` from Left to Right (`/home/alex/Documents`)
    let scratch_idx = h.cursor_index_of(Side::Left, "scratch.txt");
    h.update(Message::RowClicked(Side::Left, scratch_idx));
    h.press_named(Named::F6);
    let (dlg_id, dlg) = h.app.dialog().expect("Move dialog should open");
    assert!(matches!(dlg, Dialog::Move { .. }));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Move");
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/scratch.txt"));
    assert!(!h.fs_exists("/home/alex/projects/sought/scratch.txt"));

    // 6. Context menu -> Delete removes `new_folder` from MockFs.
    let folder_idx = h.cursor_index_of(Side::Left, "new_folder");
    h.update(Message::RowClicked(Side::Left, folder_idx));
    h.open_context_menu_on(Side::Left, folder_idx);
    assert!(h.app.context_menu().is_some());
    h.click_main("Delete");
    let (dlg_id, dlg) = h.app.dialog().expect("Delete dialog should open");
    assert!(matches!(dlg, Dialog::Delete { .. }));
    h.click_window(dlg_id, Size::new(460.0, 150.0), "Delete");
    assert!(!h.fs_exists("/home/alex/projects/sought/new_folder"));
}

#[test]
fn context_menu_properties_options_and_about_windows() {
    let mut h = TestHarness::new_with_fixture();

    // Right-click hold opens context menu on `README.md` and undoes initial mark toggle.
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.open_context_menu_on(Side::Left, readme_idx);
    assert!(h.app.context_menu().is_some());
    assert!(h.app.active_panel().marked.is_empty());

    // Context menu -> Properties opens Properties window and renders without disk I/O.
    h.click_main("Properties");
    let (prop_id, entry) = h
        .app
        .properties_window()
        .expect("Properties window should open");
    assert_eq!(entry.display_file_name(), "README.md");
    h.assert_window_renders(prop_id, Size::new(460.0, 260.0));
    h.click_window(prop_id, Size::new(460.0, 260.0), "Close");
    assert!(h.app.properties_window().is_none());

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
    let opt_id = h.app.options_window().expect("Options window should open");
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));
    h.click_window(
        opt_id,
        Size::new(680.0, 460.0),
        "Open folders with single-click",
    );
    assert!(h.app.config().file_browsing.open_folder_on_single_click);
    h.update(Message::SelectOptionsCategory(CategoryId::Color));
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));
    h.click_window(opt_id, Size::new(680.0, 460.0), "Close");
    assert!(h.app.options_window().is_none());

    // Help -> About opens About window and closes via Escape.
    h.click_main("Help");
    h.click_main("About");
    let about_id = h.app.about_window().expect("About window should open");
    h.assert_window_renders(about_id, Size::new(400.0, 190.0));
    h.press_named(Named::Escape);
    assert!(h.app.about_window().is_none());
}

#[test]
fn external_launchers_record_without_spawning_processes() {
    let mut h = TestHarness::new_with_fixture();

    // F3 and F4 on a directory are no-ops.
    let crates_idx = h.cursor_index_of(Side::Left, "crates");
    h.update(Message::RowClicked(Side::Left, crates_idx));
    h.press_named(Named::F3);
    h.press_named(Named::F4);
    assert!(h.launch_events().is_empty());

    // F3 and F4 on a file record View and Edit.
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, readme_idx));
    h.press_named(Named::F3);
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
    assert_eq!(h.app.open_menu(), Some(TopMenu::Mark));
    h.press_named_with_mods(Named::Escape, Modifiers::ALT);
    assert_eq!(h.app.open_menu(), Some(TopMenu::Mark));
    h.press_named(Named::Escape);
    assert_eq!(h.app.open_menu(), None);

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
fn async_local_mime_sniffing_populates_extensionless_script() {
    use sought_fs::{FileSystem, LocalFs};
    use sought_theme::AppPalette;
    use sought_ui::app::{AppDeps, Sought};
    use sought_ui::icons::IconSet;
    use sought_ui::launcher::MockLauncher;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sought-async-mime-{nonce}"));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("myscript");
    std::fs::write(&script, b"#!/bin/sh\necho hi\n").unwrap();

    // 1. LocalFs::read_directory itself does NOT run MIME detection synchronously.
    let raw_entries = LocalFs.read_directory(&dir).unwrap();
    let raw_script = raw_entries
        .iter()
        .find(|e| e.display_file_name() == "myscript")
        .expect("myscript should be listed");
    assert_eq!(raw_script.mime_type, None);

    // 2. Sought loads the directory and resolves MIME types asynchronously via background Tasks.
    let fs: Arc<dyn FileSystem> = Arc::new(LocalFs);
    let (app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs),
        right_fs: fs,
        left_start: dir.clone(),
        right_start: dir.clone(),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::new()),
        launcher: Arc::new(MockLauncher::new()),
        palette: AppPalette::default_dark(),
        icons: IconSet::embedded(true),
        window_size: TEST_WINDOW_SIZE,
    });

    let mut h = TestHarness {
        app,
        fs: Arc::new(sought_fs::MockFs::new(true)),
        config_store: MemoryConfigStore::new(),
        session_store: MemorySessionStore::new(),
        launcher: MockLauncher::new(),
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

    let _ = std::fs::remove_dir_all(&dir);
}
