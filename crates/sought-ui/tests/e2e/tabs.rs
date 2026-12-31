use crate::common::{primary_mod, TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use sought_config::{
    MemoryConfigStore, MemorySessionStore,
};
use sought_fs::{FileSystem, SortKey, SortOrder};
use sought_ui::app::{Dialog, Message, Side};
use std::path::PathBuf;

#[test]
fn tabs_and_session_persistence_round_trip() {
    let mut h = TestHarness::new_with_fixture();

    // Open a duplicate tab via Ctrl+T and navigate it to `/home/alex/projects/sought/docs`.
    h.press_char_with_mods("t", primary_mod());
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
    h.press_char_with_mods("w", primary_mod());
    assert_eq!(h.app.left_tabs().tabs.len(), 1);
    h.press_char_with_mods("w", primary_mod());
    assert_eq!(h.app.left_tabs().tabs.len(), 1);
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
    h.press_char_with_mods("w", primary_mod());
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
fn tab_directory_history_keyboard_dropdown_and_session_persistence() {
    use sought_config::TabHistorySession;

    let primary = if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    };

    let mut h = TestHarness::new_with_fixture();
    let start = h.app.active_panel().cwd.clone();
    assert_eq!(h.app.active_panel().history.entries, vec![sought_config::SavedLocation::from(start.clone())]);
    assert_eq!(h.app.active_panel().history.index, 0);

    // Navigate via breadcrumb up to parent, then to root.
    let parent = start.parent().unwrap().to_path_buf();
    let root = PathBuf::from("/");
    h.update(Message::BreadcrumbClicked(Side::Left, parent.clone()));
    h.update(Message::BreadcrumbClicked(Side::Left, root.clone()));
    assert_eq!(h.app.active_panel().cwd, root);
    assert_eq!(
        h.app.active_panel().history.entries,
        [start.clone(), parent.clone(), root.clone()].map(sought_config::SavedLocation::from)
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
            entries: [start.clone(), parent.clone(), root.clone()].map(sought_config::SavedLocation::from).to_vec(),
            index: 2,
        }
    );

    // Restoring from a session store preserves each tab's history and index.
    let mut saved_mid = saved.clone();
    saved_mid.left.tabs[0] = parent.clone().into();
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
        [start, parent, root].map(sought_config::SavedLocation::from)
    );
}

#[test]
fn tab_sort_order_persists_in_session() {
    use sought_config::{TabSortKey, TabSortOrder, TabSortSession};

    let mut h = TestHarness::new_with_fixture();

    // Open a second tab on the left panel.
    h.press_char_with_mods("t", primary_mod());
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

    h.press_named_with_mods(Named::ArrowLeft, primary_mod());
    assert_eq!(h.app.active_panel().cwd, crates_dir);
    assert!(matches!(h.app.dialog(), Some((_, Dialog::LockedTabNotice))));
    h.update(Message::DialogConfirm);
    assert!(h.app.dialog().is_none());

    // Reloading the current directory still works.
    h.fs.add_file(crates_dir.join("reload_check.txt"), b"ok");
    h.press_char_with_mods("r", primary_mod());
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

fn unavailable_tab_fixture() -> (TestHarness, sought_config::SavedLocation) {
    use sought_config::{SavedLocation, SavedPath, SavedRoot};
    let fixture = TestHarness::new_with_fixture();
    let local = fixture.app.active_panel().cwd.clone();
    let mut session = sought_config::SessionState::default();
    let mounted = SavedLocation::Mounted {
        root: SavedRoot::Device {
            provider: "mtp".into(),
            device_id: "device".into(),
        },
        layers: Vec::new(),
        path: SavedPath::default(),
    };
    session.left.tabs = vec![mounted.clone(), SavedLocation::local(&local)];
    session.left.history = vec![sought_config::TabHistorySession {
        entries: vec![
            SavedLocation::local(&local),
            PathBuf::from("/missing").into(),
            mounted.clone(),
        ],
        index: 2,
    }];
    let h = TestHarness::with_fs_and_stores(
        fixture.fs.clone(),
        local.clone(),
        local,
        MemoryConfigStore::new(),
        MemorySessionStore::with_session(session),
    );
    (h, mounted)
}

#[test]
fn unavailable_tab_can_open_a_local_drive_without_losing_its_locator() {
    let (mut h, mounted) = unavailable_tab_fixture();
    let panel = h.app.active_panel();
    assert!(panel.fs.local_path(&panel.cwd).is_none());
    assert!(panel.error.is_some());

    h.update(Message::DriveMiddleClicked(Side::Left, sought_drives::DriveId("home".into())));
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex"));
    assert!(h.app.active_panel().error.is_none());
    assert_eq!(h.app.left_tabs().tabs.len(), 3);
    assert_eq!(h.app.left_tabs().to_session().tabs[0], mounted);

    h.update(Message::TabSelected(Side::Left, 2));
    assert!(h.app.active_panel().error.is_none());
    assert!(h.app.active_panel().entry_count() > 0);

    h.update(Message::TabSelected(Side::Left, 0));
    h.update(Message::DriveClicked(Side::Left, sought_drives::DriveId("home".into())));
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex"));
    assert!(h.app.active_panel().error.is_none());
    let saved = h.session_store.current().unwrap();
    assert_eq!(saved.left.tabs[0].local_path(), Some(PathBuf::from("/home/alex")));
    assert!(saved.left.history[0].entries.contains(&mounted));
}

#[test]
fn unavailable_tab_uses_a_local_history_entry_only_when_loading_succeeds() {
    let (mut h, mounted) = unavailable_tab_fixture();
    let local = h.app.left_tabs().tabs[1].cwd.clone();

    h.update(Message::HistoryEntryClicked(Side::Left, 1));
    assert!(h.app.active_panel().error.is_some());
    assert_eq!(h.app.left_tabs().to_session().tabs[0], mounted);

    h.update(Message::ToggleHistoryDropdown(Side::Left));
    let mut ui = iced_test::Simulator::with_size(
        iced::Settings::default(),
        TEST_WINDOW_SIZE,
        h.app.view(h.app.windows.main_window_id()),
    );
    assert!(ui.find(local.to_string_lossy().as_ref()).is_ok());
    drop(ui);

    h.update(Message::HistoryEntryClicked(Side::Left, 0));
    assert_eq!(h.app.active_panel().cwd, local);
    assert!(h.app.active_panel().error.is_none());
    assert_eq!(h.app.active_panel().history.index, 0);
    assert_eq!(h.session_store.current().unwrap().left.tabs[0].local_path(), Some(local));
}

#[test]
fn console_cd_distinguishes_unavailable_history_from_an_invalid_offset() {
    let (mut h, _) = unavailable_tab_fixture();
    h.update(Message::HistoryEntryClicked(Side::Left, 0));
    h.update(Message::DriveClicked(Side::Left, sought_drives::DriveId("home".into())));
    // Restore a local tab with a non-local location between it and a previous local entry.
    let mut session = h.session_store.current().unwrap();
    let local = session.left.tabs[0].clone();
    session.left.history[0].entries = vec![
        local.clone(),
        sought_config::SavedLocation::Mounted {
            root: sought_config::SavedRoot::Device {
                provider: "mtp".into(),
                device_id: "remembered".into(),
            },
            layers: Vec::new(),
            path: sought_config::SavedPath::default(),
        },
        local,
    ];
    session.left.history[0].index = 2;
    let fallback = h.app.active_panel().cwd.clone();
    let mut restored = TestHarness::with_fs_and_stores(
        h.fs,
        fallback.clone(),
        fallback,
        MemoryConfigStore::new(),
        MemorySessionStore::with_session(session),
    );
    restored.update(Message::ConsoleChanged("cd -1".into()));
    restored.update(Message::ConsoleSubmit);
    let output = restored.app.console().output.as_ref().unwrap();
    assert!(output.error.as_deref().is_some_and(|error| error.contains("history entry -1 is unavailable")));
}
