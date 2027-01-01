use crate::common::{TestHarness, TEST_WINDOW_SIZE};
use iced::futures::channel::{mpsc, oneshot};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::{Point, Rectangle};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use sought_ui::app::{DropTarget, DropZones, Message, Side};
use sought_ui::dnd::{DndPlatform, ExternalDragOutcome, ExternalInboundEvent};
use std::path::PathBuf;
use std::sync::Arc;

struct MockNativeDndPlatform;

impl DndPlatform for MockNativeDndPlatform {
    fn supports_native_drag(&self) -> bool {
        true
    }

    fn attach_window(
        &self,
        _display: RawDisplayHandle,
        _window: RawWindowHandle,
    ) -> Option<mpsc::UnboundedReceiver<ExternalInboundEvent>> {
        None
    }

    fn start_outbound_drag(
        &self,
        _display: RawDisplayHandle,
        _window: RawWindowHandle,
        _paths: Vec<PathBuf>,
        _prefer_move: bool,
    ) -> oneshot::Receiver<ExternalDragOutcome> {
        let (_tx, rx) = oneshot::channel();
        rx
    }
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

    // Focus loss during a non-native in-app drag cancels it so it never lingers as a zombie.
    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    h.update(Message::CursorMoved(iced::Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, notes_idx));
    h.update(Message::CursorMoved(iced::Point::new(120.0, 200.0)));
    assert!(h.app.dnd.active_drag().is_some());
    let main_win = h.main_window();
    h.update(Message::WindowUnfocused(main_win));
    assert!(h.app.dnd.active_drag().is_none());
}

#[test]
fn native_first_drag_survives_alt_tab_and_supports_self_drop_with_drop_zones() {
    let mut h = TestHarness::new_with_local_mock_and_dnd(Arc::new(MockNativeDndPlatform));
    let main_win = h.main_window();

    // Open a second tab on the right panel so we can test coordinate-based tab hover switching.
    h.update(Message::TabNew(Side::Right));
    assert_eq!(h.app.right_tabs().active, 1);

    let row_h = h.app.left_tabs().active_tab().row_height;
    let zones = DropZones {
        left_list: Some(Rectangle::new(Point::new(10.0, 120.0), iced::Size::new(600.0, 500.0))),
        right_list: Some(Rectangle::new(Point::new(660.0, 120.0), iced::Size::new(600.0, 500.0))),
        tabs: vec![
            (Side::Right, 0, Rectangle::new(Point::new(660.0, 60.0), iced::Size::new(100.0, 24.0))),
            (Side::Right, 1, Rectangle::new(Point::new(766.0, 60.0), iced::Size::new(100.0, 24.0))),
        ],
    };
    h.update(Message::DropZonesMeasured(zones));

    let notes_idx = h.cursor_index_of(Side::Left, "notes.txt");
    let docs_idx = h.cursor_index_of(Side::Left, "docs");
    let archive_idx = h.cursor_index_of(Side::Right, "Archive");

    // Crossing the 6 px threshold immediately starts a native-first drag.
    h.update(Message::CursorMoved(Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, notes_idx));
    h.update(Message::CursorMoved(Point::new(120.0, 200.0)));
    let drag = h.app.dnd.active_drag().expect("native drag should be active");
    assert!(drag.native_started);
    assert!(drag.over_self);

    // Coordinate-based motion over `docs` highlights that exact folder row.
    let docs_y = 120.0 + (docs_idx as f32 + 0.5) * row_h;
    h.update(Message::ExternalInbound(ExternalInboundEvent::Motion {
        pos: Point::new(100.0, docs_y),
    }));
    assert_eq!(
        h.app.dnd.active_drag().and_then(|d| d.hover_target.clone()),
        Some(DropTarget::Row {
            side: Side::Left,
            idx: docs_idx,
            dest_dir: PathBuf::from("/home/alex/projects/sought/docs"),
        })
    );
    h.assert_window_renders(main_win, TEST_WINDOW_SIZE);

    // Hovering inactive right tab 0 via coordinates switches to it after dwell.
    h.update(Message::ExternalInbound(ExternalInboundEvent::Motion {
        pos: Point::new(700.0, 72.0),
    }));
    std::thread::sleep(std::time::Duration::from_millis(380));
    h.update(Message::DragTabHoverTick);
    assert_eq!(h.app.right_tabs().active, 0);

    // Simulate Alt+Tab to another window (Leave + WindowUnfocused):
    // native drag MUST remain alive while the in-app floating badge hides (`over_self == false`).
    h.update(Message::ExternalInbound(ExternalInboundEvent::Left));
    h.update(Message::WindowUnfocused(main_win));
    let drag = h
        .app
        .dnd
        .active_drag()
        .expect("native drag must survive Alt+Tab / focus loss");
    assert!(drag.native_started);
    assert!(!drag.over_self);
    assert!(drag.hover_target.is_none());
    h.assert_window_renders(main_win, TEST_WINDOW_SIZE);

    // Dragging back into sought restores `over_self` and Move action from platform.
    let archive_y = 120.0 + (archive_idx as f32 + 0.5) * row_h;
    h.update(Message::ExternalInbound(ExternalInboundEvent::Hovered {
        paths: Vec::new(),
        pos: Some(Point::new(700.0, archive_y)),
    }));
    h.update(Message::ExternalInbound(
        ExternalInboundEvent::ActionChanged { is_move: true },
    ));
    let drag = h.app.dnd.active_drag().expect("drag still active");
    assert!(drag.over_self);
    assert_eq!(drag.native_is_move, Some(true));

    // Self-drop onto `Archive` executes the Move via sought's in-app file op.
    h.update(Message::ExternalInbound(ExternalInboundEvent::Dropped {
        paths: Vec::new(),
        pos: Some(Point::new(700.0, archive_y)),
    }));
    h.wait_for_active_op();
    assert!(!h.fs_exists("/home/alex/projects/sought/notes.txt"));
    assert!(h.fs_exists("/home/alex/Documents/Archive/notes.txt"));

    // Subsequent ExternalDragFinished cleans up cleanly.
    h.update(Message::ExternalDragFinished(ExternalDragOutcome::Moved));
    assert!(h.app.dnd.active_drag().is_none());

    // Unsupported native backend falls back cleanly to in-app drag instead of cancelling.
    let alpha_idx = h.cursor_index_of(Side::Left, "alpha.rs");
    h.update(Message::CursorMoved(Point::new(100.0, 200.0)));
    h.update(Message::RowLeftPressed(Side::Left, alpha_idx));
    h.update(Message::CursorMoved(Point::new(120.0, 200.0)));
    assert!(h.app.dnd.active_drag().is_some_and(|d| d.native_started));
    h.update(Message::ExternalDragFinished(
        ExternalDragOutcome::Unsupported("no serial".to_string()),
    ));
    let drag = h
        .app
        .dnd
        .active_drag()
        .expect("drag should fall back to in-app on Unsupported");
    assert!(!drag.native_started);
    assert!(drag.over_self);
    h.press_named(Named::Escape);
    assert!(h.app.dnd.active_drag().is_none());
}

#[test]
fn external_inbound_drop_targets_specific_folder_and_tab_with_drop_zones() {
    let mut h = TestHarness::new_with_fixture();
    h.update(Message::TabNew(Side::Right));
    assert_eq!(h.app.right_tabs().active, 1);

    let row_h = h.app.left_tabs().active_tab().row_height;
    let docs_idx = h.cursor_index_of(Side::Left, "docs");
    let zones = DropZones {
        left_list: Some(Rectangle::new(Point::new(10.0, 120.0), iced::Size::new(600.0, 500.0))),
        right_list: Some(Rectangle::new(Point::new(660.0, 120.0), iced::Size::new(600.0, 500.0))),
        tabs: vec![(
            Side::Right,
            0,
            Rectangle::new(Point::new(660.0, 60.0), iced::Size::new(100.0, 24.0)),
        )],
    };
    h.update(Message::DropZonesMeasured(zones));

    // External drag hovering the `docs` folder row highlights `docs`.
    let docs_y = 120.0 + (docs_idx as f32 + 0.5) * row_h;
    h.update(Message::ExternalInbound(ExternalInboundEvent::Hovered {
        paths: vec![PathBuf::from("/tmp/ext.txt")],
        pos: Some(Point::new(100.0, docs_y)),
    }));
    assert_eq!(
        h.app
            .dnd
            .external_hover()
            .and_then(|eh| eh.hover_target.clone()),
        Some(DropTarget::Row {
            side: Side::Left,
            idx: docs_idx,
            dest_dir: PathBuf::from("/home/alex/projects/sought/docs"),
        })
    );

    // External drag hovering inactive right tab 0 switches to tab 0 after dwell.
    h.update(Message::ExternalInbound(ExternalInboundEvent::Motion {
        pos: Point::new(700.0, 72.0),
    }));
    std::thread::sleep(std::time::Duration::from_millis(380));
    h.update(Message::DragTabHoverTick);
    assert_eq!(h.app.right_tabs().active, 0);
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
fn external_drop_cannot_copy_the_current_folder_into_itself() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    let folder = h.app.active_panel().cwd.clone();

    h.update(Message::ExternalInbound(ExternalInboundEvent::Dropped {
        paths: vec![folder],
        pos: None,
    }));
    h.wait_for_active_op();

    let error = h.app.active_panel().error.as_deref().unwrap();
    assert!(error.contains("into itself or a subfolder"), "{error}");
    assert!(!h.fs_exists("/home/alex/projects/sought/sought"));
}
