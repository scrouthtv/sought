use crate::common::{primary_mod, TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::Size;
use sought_ui::app::{Message, Side};
use sought_ui::ui::options::CategoryId;

#[test]
fn standalone_preview_window_and_quick_view_shortcuts() {
    let mut h = TestHarness::new_with_fixture();
    h.fs.add_file("/home/alex/projects/sought/binary.bin", vec![0u8, 1, 2, 3, 255]);
    h.press_char_with_mods("r", primary_mod());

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
    h.press_char_with_mods("q", primary_mod());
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
    h.press_char_with_mods("r", primary_mod());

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
    h.press_char_with_mods("r", primary_mod());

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
    h.press_char_with_mods("r", primary_mod());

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
fn one_shot_preview_reuses_the_sniff_reader_across_chunks() {
    let mut h = TestHarness::new_with_fixture();
    let stream = sought_fs::MockSequentialFile::default().with_max_read(3071);
    let path = "/home/alex/projects/sought/one-shot.bin";
    h.fs.add_sequential_file(path, vec![0; 2 * 1024 * 1024], stream.clone());
    h.press_char_with_mods("r", primary_mod());
    let index = h.cursor_index_of(Side::Left, "one-shot.bin");
    h.update(Message::RowClicked(Side::Left, index));
    h.press_named(Named::F3);
    let window = *h.app.preview.windows.keys().next().unwrap();
    assert_eq!(
        h.app.preview.windows[&window].active_module_label(),
        Some("Hex")
    );
    let first = stream.bytes_read();
    assert!(first > 4096);
    h.update(Message::PreviewWindow(
        window,
        sought_preview::PreviewMessage::Event(sought_preview::PreviewEvent::LoadMore),
    ));
    assert!(stream.bytes_read() > first);
    assert_eq!(stream.open_count(), 1);
    h.assert_window_renders(window, Size::new(900.0, 680.0));
}

#[test]
fn automatic_quick_view_leaves_expensive_and_special_entries_unopened() {
    use sought_fs::{AccessCost, MockSequentialFile, Residency, SpecialKind};

    let mut h = TestHarness::new_with_fixture();
    let expensive = MockSequentialFile::default();
    let special = MockSequentialFile::default();
    let expensive_path = "/home/alex/projects/sought/cold-placeholder";
    let special_path = "/home/alex/projects/sought/named-pipe";
    h.fs.add_sequential_file(expensive_path, vec![b'a'; 128], expensive.clone());
    h.fs.add_sequential_file(special_path, vec![b'a'; 128], special.clone());
    h.fs.set_preview_access(
        expensive_path,
        AccessCost::Expensive,
        Residency::Partial,
        None,
    );
    h.fs.set_preview_access(
        special_path,
        AccessCost::Cheap,
        Residency::Resident,
        Some(SpecialKind::Fifo),
    );
    h.press_char_with_mods("r", primary_mod());
    h.update(Message::SetOpenFolderOnSingleClick(true));
    let index = h.cursor_index_of(Side::Left, "cold-placeholder");
    h.update(Message::RowClicked(Side::Left, index));
    h.update(Message::ToggleQuickView);
    assert_eq!(expensive.open_count(), 0);
    h.update(Message::ToggleQuickView);
    let readme = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, readme));
    h.update(Message::ToggleQuickView);
    for (name, y) in [("cold-placeholder", 240.0), ("named-pipe", 280.0)] {
        let index = h.cursor_index_of(Side::Left, name);
        h.update(Message::CursorMoved(iced::Point::new(120.0, y)));
        h.update(Message::RowHovered(Side::Left, index));
        assert_eq!(
            h.app
                .preview
                .quick_view
                .as_ref()
                .unwrap()
                .previewer
                .entry()
                .display_file_name(),
            name,
        );
    }
    assert_eq!(expensive.open_count(), 0);
    assert_eq!(special.open_count(), 0);

    let index = h.cursor_index_of(Side::Left, "cold-placeholder");
    h.update(Message::RowClicked(Side::Left, index));
    h.press_named(Named::F3);
    assert_eq!(expensive.open_count(), 1);
    assert_eq!(special.open_count(), 0);
}


#[test]
fn unknown_length_document_pauses_and_resumes_its_one_shot_reader() {
    use sought_fs::{MockSequentialFile, SizeHint};
    use sought_preview::{PreviewEvent, PreviewMessage};
    use std::path::Path;

    let mut h = TestHarness::new_with_fixture();
    h.update(Message::SetPreviewMaxAutoLoadMb(1));
    let path = "/home/alex/projects/sought/stream.md";
    let data = b"short paragraph

".repeat(65_536);
    let stream = MockSequentialFile::default();
    h.fs.add_sequential_file(path, data.clone(), stream.clone());
    h.fs.set_metadata_size_hint(Path::new(path), SizeHint::Unknown);
    h.press_char_with_mods("r", primary_mod());
    let index = h.cursor_index_of(Side::Left, "stream.md");
    h.update(Message::RowClicked(Side::Left, index));
    h.press_named(Named::F3);
    let window = *h.app.preview.windows.keys().next().unwrap();
    assert_eq!(h.app.preview.windows[&window].active_module_label(), Some("Markdown"));
    assert_eq!(stream.open_count(), 1);
    assert_eq!(stream.bytes_read(), 1024 * 1024 + 1);
    h.update(Message::PreviewWindow(window, PreviewMessage::Event(PreviewEvent::ForceLoad)));
    assert_eq!(stream.open_count(), 1);
    assert_eq!(stream.bytes_read(), data.len() as u64);
}
