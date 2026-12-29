use crate::common::{TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use sought_ui::app::{Message, Side};
use sought_ui::dnd::ExternalDragOutcome;
use std::path::PathBuf;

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
