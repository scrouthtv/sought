use crate::common::{build_fixture_fs, primary_mod, TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use sought_config::{MemoryConfigStore, MemorySessionStore};
use sought_fs::FileSystem;
use sought_palette::{FolderSource, MockFolderIndexer, PaletteCategory};
use sought_ui::app::{Message, PaletteAction, PaletteEntry};
use sought_ui::dnd::NoopDndPlatform;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[test]
fn shortcuts_category_cycling_toolbar_and_single_escape() {
    let mut h = TestHarness::new_with_fixture();
    assert!(!h.app.palette.is_open());

    // Ctrl+Shift+P (Cmd+Shift+P on macOS) opens Actions.
    h.press_char_with_mods("p", primary_mod() | Modifiers::SHIFT);
    assert!(h.app.palette.is_open());
    assert_eq!(h.app.palette.category(), PaletteCategory::Actions);

    // Single Escape closes the palette cleanly.
    h.press_named(Named::Escape);
    assert!(!h.app.palette.is_open());

    // Ctrl+Space opens Folders.
    h.press_named_with_mods(Named::Space, Modifiers::CTRL);
    assert!(h.app.palette.is_open());
    assert_eq!(h.app.palette.category(), PaletteCategory::Folders);

    // Tab cycles Folders -> Actions -> All -> Folders; Shift+Tab reverses.
    h.press_named(Named::Tab);
    assert_eq!(h.app.palette.category(), PaletteCategory::Actions);
    h.press_named(Named::Tab);
    assert_eq!(h.app.palette.category(), PaletteCategory::All);
    h.press_named(Named::Tab);
    assert_eq!(h.app.palette.category(), PaletteCategory::Folders);
    h.press_named_with_mods(Named::Tab, Modifiers::SHIFT);
    assert_eq!(h.app.palette.category(), PaletteCategory::All);

    // Close and open via toolbar button ("Command Palette" opens All).
    h.press_named(Named::Escape);
    assert!(!h.app.palette.is_open());
    let main_win = h.main_window();
    h.click_window(main_win, TEST_WINDOW_SIZE, "Command Palette");
    assert!(h.app.palette.is_open());
    assert_eq!(h.app.palette.category(), PaletteCategory::All);
}

#[test]
fn disabled_actions_are_shown_and_skipped_by_cursor() {
    let mut h = TestHarness::new_with_fixture();
    // Cursor starts at index 0 (".."), single tab, no history -> Rename/Delete/CloseTab/HistoryBack disabled.
    h.press_char_with_mods("p", primary_mod() | Modifiers::SHIFT);
    assert!(h.app.palette.is_open());

    let items = h.app.palette.items();
    let disabled_indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_enabled())
        .map(|(i, _)| i)
        .collect();
    assert!(
        !disabled_indices.is_empty(),
        "expected unavailable actions to remain visible as disabled items"
    );
    assert!(
        items.iter().any(|e| matches!(
            e,
            PaletteEntry::Action {
                action: PaletteAction::RenameSelected,
                enabled: false,
                ..
            }
        )),
        "Rename should be shown as disabled when cursor is on '..'"
    );

    // Initial cursor must be on an enabled item.
    assert!(items[h.app.palette.cursor()].is_enabled());
    let item_count = items.len();

    // Step through the entire list forward and backward: cursor must never land on a disabled item.
    for _ in 0..item_count {
        h.press_named(Named::ArrowDown);
        assert!(
            h.app.palette.items()[h.app.palette.cursor()].is_enabled(),
            "ArrowDown landed on a disabled action"
        );
    }
    h.press_named(Named::End);
    assert!(h.app.palette.items()[h.app.palette.cursor()].is_enabled());

    for _ in 0..item_count {
        h.press_named(Named::ArrowUp);
        assert!(
            h.app.palette.items()[h.app.palette.cursor()].is_enabled(),
            "ArrowUp landed on a disabled action"
        );
    }
    h.press_named(Named::Home);
    assert!(h.app.palette.items()[h.app.palette.cursor()].is_enabled());

    // Attempting to click/activate a disabled item is a no-op and keeps the palette open.
    let disabled_idx = disabled_indices[0];
    h.update(Message::PaletteActivate {
        index: disabled_idx,
        new_tab: false,
    });
    assert!(h.app.palette.is_open());
}

#[test]
fn action_fuzzy_search_executes_and_ranks_by_frecency() {
    let mut h = TestHarness::new_with_fixture();
    assert!(!h.app.preview.is_quick_view_active());

    h.press_char_with_mods("p", primary_mod() | Modifiers::SHIFT);
    h.update(Message::PaletteQueryChanged("quick view".into()));

    let first = &h.app.palette.items()[h.app.palette.cursor()];
    assert!(matches!(
        first,
        PaletteEntry::Action {
            action: PaletteAction::ToggleQuickView,
            enabled: true,
            ..
        }
    ));

    // Press Enter to execute Toggle Quick View.
    h.press_named(Named::Enter);
    assert!(!h.app.palette.is_open());
    assert!(h.app.preview.is_quick_view_active());

    // Action frecency should be recorded and persisted to SessionStore.
    let saved = h
        .session_store
        .current()
        .expect("session should be persisted after action execution");
    assert!(
        saved
            .action_frecency
            .iter()
            .any(|r| r.key == PaletteAction::ToggleQuickView.id() && r.rank >= 1.0),
        "expected ToggleQuickView in persisted action_frecency"
    );

    // Reopen Actions with empty query: ToggleQuickView should now be ranked first by frecency.
    h.press_char_with_mods("p", primary_mod() | Modifiers::SHIFT);
    assert!(matches!(
        h.app.palette.items().first(),
        Some(PaletteEntry::Action {
            action: PaletteAction::ToggleQuickView,
            ..
        })
    ));
}

#[test]
fn folder_activation_active_panel_and_new_tab() {
    let mut h = TestHarness::new_with_fixture();
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );
    assert_eq!(h.app.left_tabs().tabs.len(), 1);

    // Open Folders palette and jump to /home/alex/Documents in the active panel with Enter.
    h.press_named_with_mods(Named::Space, Modifiers::CTRL);
    h.update(Message::PaletteQueryChanged("Documents".into()));
    h.press_named(Named::Enter);

    assert!(!h.app.palette.is_open());
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex/Documents"));
    assert_eq!(h.app.left_tabs().tabs.len(), 1);

    // Open Folders palette and open /home/alex/projects/sought in a new tab with Ctrl+Enter (Cmd+Enter).
    h.press_named_with_mods(Named::Space, Modifiers::CTRL);
    h.update(Message::PaletteQueryChanged("sought".into()));
    h.press_named_with_mods(Named::Enter, primary_mod());

    assert!(!h.app.palette.is_open());
    assert_eq!(h.app.left_tabs().tabs.len(), 2);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );

    // Middle-click (PaletteActivate { new_tab: true }) also opens in a new tab.
    h.press_named_with_mods(Named::Space, Modifiers::CTRL);
    h.update(Message::PaletteQueryChanged("Documents".into()));
    let idx = h.app.palette.cursor();
    h.update(Message::PaletteActivate {
        index: idx,
        new_tab: true,
    });
    assert!(!h.app.palette.is_open());
    assert_eq!(h.app.left_tabs().tabs.len(), 3);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex/Documents"));
}

#[test]
fn mock_os_indexer_merges_and_ranks_below_visited_folders() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    let _ = fs.create_dir(std::path::Path::new("/opt"));
    let _ = fs.create_dir(std::path::Path::new("/opt/archive"));
    let _ = fs.create_dir(std::path::Path::new("/opt/archive/sought-backup"));

    let indexer = Arc::new(MockFolderIndexer::new([
        PathBuf::from("/opt/archive/sought-backup"),
        PathBuf::from("/home/alex/projects/sought"),
    ]));

    let mut h = TestHarness::with_fs_stores_dnd_and_indexer(
        fs,
        PathBuf::from("/home/alex/projects/sought"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
        Arc::new(NoopDndPlatform),
        Arc::clone(&indexer) as Arc<dyn sought_palette::FolderIndexer>,
    );

    // Visit /home/alex/projects/sought so it is in the Visited tier.
    h.app
        .palette
        .record_folder_visit(std::path::Path::new("/home/alex/projects/sought"));

    h.press_named_with_mods(Named::Space, Modifiers::CTRL);
    h.update(Message::PaletteQueryChanged("sought".into()));
    assert!(h.app.palette.has_pending_indexer_query());

    // Wait past the 140ms debounce and fire the indexer tick.
    thread::sleep(Duration::from_millis(160));
    h.update(Message::PaletteIndexerTick);

    assert_eq!(indexer.recorded_queries(), vec!["sought".to_string()]);
    let items = h.app.palette.items();
    let visited_pos = items
        .iter()
        .position(|e| {
            matches!(
                e,
                PaletteEntry::Folder {
                    path,
                    source: FolderSource::Visited,
                    ..
                } if path == std::path::Path::new("/home/alex/projects/sought")
            )
        })
        .expect("visited folder should appear");
    let indexed_pos = items
        .iter()
        .position(|e| {
            matches!(
                e,
                PaletteEntry::Folder {
                    path,
                    source: FolderSource::Indexer,
                    ..
                } if path == std::path::Path::new("/opt/archive/sought-backup")
            )
        })
        .expect("indexed folder should appear after debounce");

    assert!(
        visited_pos < indexed_pos,
        "visited folder (pos {visited_pos}) must rank above OS indexer hit (pos {indexed_pos})"
    );
}

#[test]
fn headless_render_command_palette_overlay() {
    let mut h = TestHarness::new_with_fixture();
    let main_win = h.main_window();

    // Render All, Folders, and Actions views headlessly.
    h.update(Message::PaletteOpen(PaletteCategory::All));
    h.assert_window_renders(main_win, TEST_WINDOW_SIZE);

    h.update(Message::PaletteSelectCategory(PaletteCategory::Folders));
    h.assert_window_renders(main_win, TEST_WINDOW_SIZE);

    h.update(Message::PaletteSelectCategory(PaletteCategory::Actions));
    h.assert_window_renders(main_win, TEST_WINDOW_SIZE);
}
