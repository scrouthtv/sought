use crate::common::{primary_mod, TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::Size;
use sought_ui::app::{Message, Side};
use std::path::{Path, PathBuf};

#[test]
fn clipboard_copy_paste_same_dir_and_different_dir_conflict() {
    use sought_clipboard::{ClipboardContent, ClipboardFiles, FileTransferKind};

    let mut h = TestHarness::new_with_local_mock_fixture();
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::RowClicked(Side::Left, notes_idx));

    // Ctrl+C copies local paths to the OS MockClipboard.
    h.press_char_with_mods("c", primary_mod());
    assert_eq!(
        h.clipboard.snapshot(),
        ClipboardContent::Files(ClipboardFiles {
            kind: FileTransferKind::Copy,
            paths: vec![PathBuf::from("/home/alex/projects/sought/notes.txt")],
        })
    );

    // Ctrl+V in the same directory auto-renames using conflict numbering ("notes (1).txt").
    h.press_char_with_mods("v", primary_mod());
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/projects/sought/notes (1).txt"));

    // Switch to right panel (/home/alex/Documents) and paste -> copies cleanly.
    h.press_named(Named::Tab);
    h.press_char_with_mods("v", primary_mod());
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));

    // Pasting again into a *different* directory collides and opens the interactive conflict dialog.
    h.press_char_with_mods("v", primary_mod());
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
    h.press_char_with_mods("x", primary_mod());
    let cut_paths = h
        .app
        .clipboard
        .cut_paths_for(&h.app.left_tabs().active_tab().fs)
        .expect("cut state should be set for matching fs");
    assert!(cut_paths.contains(&PathBuf::from("/home/alex/projects/sought/notes.txt")));

    // Paste into right panel moves the file and clears cut state + OS clipboard.
    h.press_named(Named::Tab);
    h.press_char_with_mods("v", primary_mod());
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
    h.press_char_with_mods("c", primary_mod());
    assert_eq!(h.clipboard.snapshot(), ClipboardContent::Empty);

    // In-app paste still works via internal_clipboard streaming through FileSystem.
    h.press_named(Named::Tab);
    h.press_char_with_mods("v", primary_mod());
    h.wait_for_active_op();
    assert!(h.fs_exists("/home/alex/Documents/notes.txt"));

    // Ctrl+Shift+C copies path strings even on non-local backends.
    h.press_named(Named::Tab);
    h.press_char_with_mods("c", primary_mod() | Modifiers::SHIFT);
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
    h.press_char_with_mods("v", primary_mod());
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
    h.press_char_with_mods("v", primary_mod());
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
    h.press_char_with_mods("c", primary_mod());
    assert_eq!(
        h.clipboard.snapshot(),
        sought_clipboard::ClipboardContent::Empty
    );
}

#[test]
fn external_clipboard_cannot_copy_the_current_folder_into_itself() {
    use sought_clipboard::{Clipboard, FileTransferKind};

    let mut h = TestHarness::new_with_local_mock_fixture();
    let folder = h.app.active_panel().cwd.clone();
    h.clipboard.set_files(&[folder], FileTransferKind::Copy).unwrap();
    assert!(h.app.clipboard.internal.is_none());

    h.press_char_with_mods("v", primary_mod());
    h.wait_for_active_op();

    let error = h.app.active_panel().error.as_deref().unwrap();
    assert!(error.contains("into itself or a subfolder"), "{error}");
    assert!(!h.fs_exists("/home/alex/projects/sought/sought"));
}
