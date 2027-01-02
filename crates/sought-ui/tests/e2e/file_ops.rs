use crate::common::TestHarness;
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::Size;
use sought_fs::FileSystem;
use sought_ui::app::{Dialog, Message, Side};
use sought_ui::launcher::LaunchEvent;
use std::path::{Path, PathBuf};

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
    h.wait_for_active_op();
    assert!(!h.fs_exists("/home/alex/projects/sought/new_folder"));
}

#[test]
fn cancelling_a_copy_stops_the_pre_scan_before_descending() {
    use sought_config::{MemoryConfigStore, MemorySessionStore};
    use sought_fs::MockFs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    let (scan_started, started) = mpsc::channel();
    let (resume, scan_resume) = mpsc::channel();
    let scan_resume = Mutex::new(scan_resume);
    let nested_reads = Arc::new(AtomicUsize::new(0));
    let observed_reads = Arc::clone(&nested_reads);
    let fs = Arc::new(MockFs::new(true).with_directory_read_hook(move |path| {
        if path == Path::new("/source/tree") {
            scan_started.send(()).unwrap();
            scan_resume
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .unwrap();
        } else if path == Path::new("/source/tree/nested") {
            observed_reads.fetch_add(1, Ordering::Relaxed);
        }
    }));
    fs.add_file("/source/tree/nested/item.txt", b"content");
    fs.add_dir("/destination");

    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/source"),
        PathBuf::from("/destination"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );
    let row = h.cursor_index_of(Side::Left, "tree");
    h.update(Message::RowClicked(Side::Left, row));
    h.press_named(Named::F5);
    h.update(Message::DialogConfirm);
    started.recv_timeout(Duration::from_secs(3)).unwrap();

    h.update(Message::CancelActiveOp);
    resume.send(()).unwrap();
    h.wait_for_active_op();

    assert_eq!(nested_reads.load(Ordering::Relaxed), 0);
    assert!(!h.fs_exists("/destination/tree"));
    assert!(h.fs_exists("/source/tree/nested/item.txt"));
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
        h.app
            .active_panel()
            .entry(notes_idx)
            .unwrap()
            .mime_type
            .is_some(),
        "notes.txt should have a MIME type before Shift+F5"
    );
    assert!(
        h.app
            .active_panel()
            .entry(readme_idx)
            .unwrap()
            .mime_type
            .is_some(),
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
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "notes_backup.txt"
    );
    // Existing and newly copied files must retain/receive their MIME types after reload.
    for name in ["notes.txt", "README.md", "notes_backup.txt"] {
        let idx = h.cursor_index_of(Side::Left, name);
        assert!(
            h.app.active_panel().entry(idx).unwrap().mime_type.is_some(),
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
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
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
        .visible_entries()
        .map(|e| e.display_file_name())
        .collect();
    let right_names: Vec<String> = h
        .app
        .right_tabs()
        .active_tab()
        .visible_entries()
        .map(|e| e.display_file_name())
        .collect();
    assert!(left_names.contains(&"shared_update.txt".to_string()));
    assert!(right_names.contains(&"shared_update.txt".to_string()));
}

#[test]
fn f6_keeps_source_tree_when_move_listing_fails() {
    let fs = std::sync::Arc::new(sought_fs::MockFs::new(false));
    fs.add_file("/left/selected/shown", b"shown".to_vec());
    fs.add_file("/left/selected/sub/missing", b"must survive".to_vec());
    fs.add_dir("/right");
    fs.fail_move_listing("/left/selected/sub");
    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/left"),
        PathBuf::from("/right"),
        sought_config::MemoryConfigStore::new(),
        sought_config::MemorySessionStore::new(),
    );
    let row = h.cursor_index_of(Side::Left, "selected");
    h.update(Message::RowClicked(Side::Left, row));
    h.press_named(Named::F6);
    h.update(Message::DialogConfirm);
    h.wait_for_active_op();
    assert!(h.fs_exists("/left/selected/shown"));
    assert!(h.fs_exists("/left/selected/sub/missing"));
    assert!(h.app.active_panel().error.as_deref().is_some_and(|error| error.contains("Source retained")));
}

#[test]
fn f6_skipped_descendant_retains_source_and_reports_skip() {
    check_f6_conflict_keeps_sources(sought_fs::ConflictResolution::Skip, true);
}

#[test]
fn f6_cancelled_descendant_retains_source() {
    check_f6_conflict_keeps_sources(sought_fs::ConflictResolution::Cancel, false);
}

fn check_f6_conflict_keeps_sources(resolution: sought_fs::ConflictResolution, expect_notice: bool) {
    let fs = std::sync::Arc::new(sought_fs::MockFs::new(false));
    fs.add_file("/left/selected/conflict", b"source".to_vec());
    fs.add_file("/left/selected/another", b"another".to_vec());
    fs.add_file("/right/selected/conflict", b"destination".to_vec());
    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/left"),
        PathBuf::from("/right"),
        sought_config::MemoryConfigStore::new(),
        sought_config::MemorySessionStore::new(),
    );
    let row = h.cursor_index_of(Side::Left, "selected");
    h.update(Message::RowClicked(Side::Left, row));
    h.press_named(Named::F6);
    h.update(Message::DialogConfirm);
    for _ in 0..200 {
        h.update(Message::PollActiveOp);
        if h.app.selected_conflict_resolution().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.app.selected_conflict_resolution().is_some());
    h.update(Message::ResolveConflict(resolution));
    h.wait_for_active_op();

    assert!(h.fs_exists("/left/selected/conflict"));
    assert!(h.fs_exists("/left/selected/another"));
    assert_eq!(
        h.fs.read_file_bytes(Path::new("/right/selected/conflict")).unwrap(),
        b"destination"
    );
    assert_eq!(
        h.app.active_panel().error.as_deref().is_some_and(|error| error.contains("skipped items")),
        expect_notice,
    );
}

#[test]
fn approved_overwrite_reports_denial_and_preserves_both_files() {
    check_f6_publication_failure(
        sought_fs::MockWriteFault::Fail(sought_fs::LookupError::new(
            sought_fs::LookupErrorKind::PermissionDenied,
            "Replacement authorization expired",
        )),
        b"old",
        "Replacement authorization expired",
    );
}

#[test]
fn unconfirmed_move_publication_preserves_source_and_reports_uncertainty() {
    check_f6_publication_failure(
        sought_fs::MockWriteFault::LoseCommitReply,
        b"incoming",
        "Check the destination before retrying",
    );
}

fn check_f6_publication_failure(
    fault: sought_fs::MockWriteFault,
    expected_dest: &[u8],
    notice: &str,
) {
    let destination = PathBuf::from("/right/file");
    let fs = sought_fs::MockFs::new(true).with_staged_write_hook({
        let destination = destination.clone();
        move |path, phase| {
            (path == destination && phase == sought_fs::MockWritePhase::Commit)
                .then(|| fault.clone())
        }
    });
    fs.add_file("/left/file", b"incoming");
    fs.add_file(&destination, b"old");
    let mut h = TestHarness::with_fs_and_stores(
        std::sync::Arc::new(fs),
        PathBuf::from("/left"),
        PathBuf::from("/right"),
        sought_config::MemoryConfigStore::new(),
        sought_config::MemorySessionStore::new(),
    );
    let row = h.cursor_index_of(Side::Left, "file");
    h.update(Message::RowClicked(Side::Left, row));
    h.press_named(Named::F6);
    h.update(Message::DialogConfirm);
    for _ in 0..200 {
        h.update(Message::PollActiveOp);
        if h.app.selected_conflict_resolution().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.app.selected_conflict_resolution().is_some());
    h.update(Message::ResolveConflict(
        sought_fs::ConflictResolution::Overwrite,
    ));
    h.wait_for_active_op();

    assert_eq!(
        h.fs.read_file_bytes(Path::new("/left/file")).unwrap(),
        b"incoming"
    );
    assert_eq!(h.fs.read_file_bytes(&destination).unwrap(), expected_dest);
    assert!(
        h.app
            .active_panel()
            .error
            .as_deref()
            .is_some_and(|error| error.contains(notice))
    );
}
