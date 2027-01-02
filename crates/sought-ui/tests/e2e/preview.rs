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
fn text_and_code_preview_horizontal_scroll_and_word_wrap_toggle_render() {
    let mut h = TestHarness::new_with_fixture();
    let long_line = format!("pub fn very_long_function_name() -> &'static str {{ \"{}\" }}\n", "x".repeat(260));
    h.fs.add_file("/home/alex/projects/sought/long.txt", long_line.as_bytes().to_vec());
    h.fs.add_file("/home/alex/projects/sought/long.rs", long_line.as_bytes().to_vec());
    h.press_char_with_mods("r", primary_mod());

    // Open long.txt in standalone preview: default horizontal scroll mode, ArrowRight scrolls, `w` wraps.
    let txt_idx = h.cursor_index_of(Side::Left, "long.txt");
    h.update(Message::RowClicked(Side::Left, txt_idx));
    h.press_named(Named::F3);
    let win_id = *h.app.preview.windows.keys().next().expect("preview window open");
    h.assert_window_renders(win_id, Size::new(640.0, 480.0));
    h.press_named(Named::ArrowRight);
    h.press_char("w");
    h.assert_window_renders(win_id, Size::new(640.0, 480.0));
    h.press_char("q");

    // Open long.rs in Code viewer (when enabled) and verify both modes render cleanly.
    #[cfg(feature = "preview-code")]
    {
        let rs_idx = h.cursor_index_of(Side::Left, "long.rs");
        h.update(Message::RowClicked(Side::Left, rs_idx));
        h.press_named(Named::F3);
        let win_id = *h.app.preview.windows.keys().next().expect("preview window open");
        assert_eq!(
            h.app.preview.windows.get(&win_id).unwrap().active_module_label(),
            Some("Code")
        );
        h.assert_window_renders(win_id, Size::new(640.0, 480.0));
        h.press_named(Named::ArrowRight);
        h.press_char("w");
        h.assert_window_renders(win_id, Size::new(640.0, 480.0));
        h.press_char("q");
    }
}

#[test]
fn text_and_hex_cursor_selection_escape_and_inspector_render() {
    use iced::keyboard::Modifiers;
    use sought_preview::{PreviewEvent, PreviewMessage};

    let mut h = TestHarness::new_with_fixture();
    h.fs.add_file(
        "/home/alex/projects/sought/cursor.txt",
        b"alpha beta\ngamma delta\n".to_vec(),
    );
    h.fs.add_file(
        "/home/alex/projects/sought/inspector.bin",
        b"\x00\x01\x02\x03\x41\x42\x43\x44\x00\x00\x00\x00\xFF\xFE\xFD\xFC\x10\x20".to_vec(),
    );
    h.press_char_with_mods("r", primary_mod());

    // Text preview: load chunk, select with Shift+End, Escape clears selection then closes.
    let txt_idx = h.cursor_index_of(Side::Left, "cursor.txt");
    h.update(Message::RowClicked(Side::Left, txt_idx));
    h.press_named(Named::F3);
    let win_id = *h.app.preview.windows.keys().next().expect("text preview open");
    h.update(Message::PreviewWindow(
        win_id,
        PreviewMessage::SniffReady {
            generation: 1,
            binary: false,
        },
    ));
    h.update(Message::PreviewWindow(
        win_id,
        PreviewMessage::Event(PreviewEvent::ChunkLoaded {
            generation: 2,
            offset: 0,
            bytes: b"alpha beta\ngamma delta\n".to_vec(),
            total_size: Some(23),
            eof: true,
            seekable: true,
        }),
    ));
    h.assert_window_renders(win_id, Size::new(720.0, 480.0));

    h.press_named_with_mods(Named::End, Modifiers::SHIFT);
    h.assert_window_renders(win_id, Size::new(720.0, 480.0));

    // First Escape clears selection and keeps preview window open.
    h.press_named(Named::Escape);
    assert_eq!(h.app.preview.windows.len(), 1);
    // Second Escape closes the preview window.
    h.press_named(Named::Escape);
    assert!(h.app.preview.windows.is_empty());

    // Hex preview: load bytes, render Data Inspector, toggle Signed/Unsigned & LE/BE, test Escape.
    let bin_idx = h.cursor_index_of(Side::Left, "inspector.bin");
    h.update(Message::RowClicked(Side::Left, bin_idx));
    h.press_named(Named::F3);
    let hex_id = *h.app.preview.windows.keys().next().expect("hex preview open");
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::SniffReady {
            generation: 1,
            binary: true,
        },
    ));
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::ChunkLoaded {
            generation: 2,
            offset: 0,
            bytes: b"\x00\x01\x02\x03\x41\x42\x43\x44\x00\x00\x00\x00\xFF\xFE\xFD\xFC\x10\x20"
                .to_vec(),
            total_size: Some(18),
            eof: true,
            seekable: true,
        }),
    ));
    h.assert_window_renders(hex_id, Size::new(760.0, 520.0));

    // Toggle Unsigned + BE and re-render.
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::HexSetSigned(false)),
    ));
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::HexSetBigEndian(true)),
    ));
    h.press_named_with_mods(Named::ArrowRight, Modifiers::SHIFT);
    h.press_named_with_mods(Named::ArrowRight, Modifiers::SHIFT);
    h.assert_window_renders(hex_id, Size::new(760.0, 520.0));

    // First Escape clears byte selection; second Escape closes.
    h.press_named(Named::Escape);
    assert_eq!(h.app.preview.windows.len(), 1);
    h.press_named(Named::Escape);
    assert!(h.app.preview.windows.is_empty());
}

#[cfg(feature = "preview-markdown")]
#[test]
fn markdown_preview_cursor_selection_and_escape_render() {
    use iced::keyboard::Modifiers;
    use sought_preview::{PreviewEvent, PreviewMessage};

    let mut h = TestHarness::new_with_fixture();
    let md_bytes = b"# Title with **bold** heading\n\n\
Paragraph with [link](https://example.com), `inline_code()`, and an em-dash \xe2\x80\x94 wrapped across lines when the viewport is narrow enough.\n\n\
- **First bullet** with `code` \xe2\x86\x92 details\n\
- Second bullet with plain text\n\n\
1. First numbered item\n\
2. Second numbered item\n\n\
> Quoted text with **emphasis**.\n\n\
| Col A | Col B |\n\
| --- | --- |\n\
| Left cell | Right cell |\n";
    h.fs.add_file("/home/alex/projects/sought/notes.md", md_bytes.to_vec());
    h.press_char_with_mods("r", primary_mod());

    let idx = h.cursor_index_of(Side::Left, "notes.md");
    h.update(Message::RowClicked(Side::Left, idx));
    h.press_named(Named::F3);
    let win_id = *h.app.preview.windows.keys().next().expect("markdown preview open");
    h.update(Message::PreviewWindow(
        win_id,
        PreviewMessage::Event(PreviewEvent::DocumentLoaded {
            generation: 2,
            bytes: md_bytes.to_vec(),
        }),
    ));
    h.assert_window_renders(win_id, Size::new(720.0, 480.0));

    // Select heading with Shift+End, then Escape clears selection before closing on second press.
    h.press_named_with_mods(Named::End, Modifiers::SHIFT);
    h.assert_window_renders(win_id, Size::new(720.0, 480.0));
    h.press_named(Named::Escape);
    assert_eq!(h.app.preview.windows.len(), 1);
    h.press_named(Named::Escape);
    assert!(h.app.preview.windows.is_empty());
}

#[cfg(feature = "preview-html")]
#[test]
fn html_preview_defaults_renders_and_switches_to_code() {
    let mut h = TestHarness::new_with_fixture();
    let html_bytes = b"<html><head><title>Page</title></head><body><h1>Hello HTML</h1><script>alert(1)</script><p>Safe text.</p></body></html>";
    h.fs.add_file("/home/alex/projects/sought/index.html", html_bytes.to_vec());
    h.press_char_with_mods("r", primary_mod());

    let idx = h.cursor_index_of(Side::Left, "index.html");
    h.update(Message::RowClicked(Side::Left, idx));
    h.press_named(Named::F3);
    let win_id = *h.app.preview.windows.keys().next().expect("html preview open");
    assert_eq!(
        h.app.preview.windows.get(&win_id).unwrap().active_module_label(),
        Some("HTML")
    );
    h.assert_window_renders(win_id, Size::new(720.0, 480.0));
    h.press_char("q");
    assert!(h.app.preview.windows.is_empty());
}

#[cfg(feature = "preview-markdown")]
#[test]
fn preview_mode_switch_options_and_session_persistence() {
    use iced::keyboard::Modifiers;
    use sought_preview::{PreviewEvent, PreviewMessage};

    let mut h = TestHarness::new_with_fixture();
    h.update(Message::SetPreviewPersistSessions(
        sought_config::PreviewSessionPersistence::UntilClose,
    ));
    assert_eq!(
        h.app.config().preview.persist_sessions,
        sought_config::PreviewSessionPersistence::UntilClose
    );

    let md_bytes = b"# Title\n\nSecond line with text.\n\nThird line.\n";
    let path = "/home/alex/projects/sought/persist.md";
    h.fs.add_file(path, md_bytes.to_vec());
    h.press_char_with_mods("r", primary_mod());

    let idx = h.cursor_index_of(Side::Left, "persist.md");
    h.update(Message::RowClicked(Side::Left, idx));
    h.press_named(Named::F3);
    let win_id = *h.app.preview.windows.keys().next().expect("preview open");
    h.update(Message::PreviewWindow(
        win_id,
        PreviewMessage::Event(PreviewEvent::DocumentLoaded {
            generation: 2,
            bytes: md_bytes.to_vec(),
        }),
    ));
    h.assert_window_renders(win_id, Size::new(720.0, 480.0));

    // Select heading in Markdown mode, then switch to Code mode (key `2`).
    h.press_named_with_mods(Named::End, Modifiers::SHIFT);
    h.press_char("2");
    assert_eq!(
        h.app.preview.windows.get(&win_id).unwrap().active_module_label(),
        Some("Code")
    );
    // Toggle Code word wrap with `W` and verify config reflects code_word_wrap independently.
    h.press_char("w");
    assert!(h.app.config().preview.code_word_wrap);
    assert!(!h.app.config().preview.text_word_wrap);

    // Close previewer — session snapshot should be recorded with active_mode = "Code"
    // and saved Markdown selection state.
    h.press_char("q");
    assert!(h.app.preview.windows.is_empty());
    let saved = h
        .app
        .preview
        .lookup_session(std::path::Path::new(path))
        .expect("saved preview session");
    assert_eq!(saved.active_mode, "Code");
    let md_state = saved.modes.get("Markdown").expect("saved Markdown mode state");
    assert_eq!(md_state.cursor_line, Some(0));
    assert!(md_state.cursor_col.unwrap_or(0) > 0);
    assert!(md_state.anchor_line.is_some());

    // Reopen previewer — should restore active_mode = "Code" immediately.
    h.press_named(Named::F3);
    let win_id2 = *h.app.preview.windows.keys().next().expect("preview reopened");
    assert_eq!(
        h.app.preview.windows.get(&win_id2).unwrap().active_module_label(),
        Some("Code")
    );
    h.press_char("q");
}

#[test]
fn hex_ascii_selection_copy_inspector_toast_and_jump_input_escape() {
    use sought_clipboard::{ClipboardContent, ClipboardData, ClipboardDataKind};
    use sought_preview::{HexColumn, PreviewEvent, PreviewMessage};
    use std::time::{Duration, Instant};

    let mut h = TestHarness::new_with_fixture();
    h.fs.add_file(
        "/home/alex/projects/sought/sample.bin",
        b"Hello\x00World!1234".to_vec(),
    );
    h.press_char_with_mods("r", primary_mod());

    let bin_idx = h.cursor_index_of(Side::Left, "sample.bin");
    h.update(Message::RowClicked(Side::Left, bin_idx));
    h.press_named(Named::F3);
    let hex_id = *h.app.preview.windows.keys().next().expect("hex window open");
    assert_eq!(
        h.app.preview.windows.get(&hex_id).unwrap().active_module_label(),
        Some("Hex")
    );

    // Select "Hello" in the ASCII column and press Ctrl+C -> copies ASCII text.
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::HexCursorPress {
            byte_idx: 0,
            column: HexColumn::Ascii,
            extend: false,
        }),
    ));
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::HexCursorDrag { byte_idx: 4 }),
    ));
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::CursorDragEnd),
    ));
    h.press_char_with_mods("c", primary_mod());
    assert_eq!(
        h.clipboard.snapshot(),
        ClipboardContent::Data(ClipboardData::new(
            ClipboardDataKind::Text,
            b"Hello".to_vec()
        ))
    );

    // Tab switches active column to Hex, so Ctrl+C copies uppercase hex bytes instead.
    h.press_named(Named::Tab);
    h.press_char_with_mods("c", primary_mod());
    assert_eq!(
        h.clipboard.snapshot(),
        ClipboardContent::Data(ClipboardData::new(
            ClipboardDataKind::Text,
            b"48 65 6C 6C 6F".to_vec()
        ))
    );

    // Clicking a Data Inspector value copies it, activates the "Copied" toast, and renders cleanly.
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::HexCopyInspectorValue {
            label: "int8",
            value: "72".to_string(),
        }),
    ));
    assert_eq!(
        h.clipboard.snapshot(),
        ClipboardContent::Data(ClipboardData::new(
            ClipboardDataKind::Text,
            b"72".to_vec()
        ))
    );
    assert!(h.app.preview.any_transient_feedback());
    h.assert_window_renders(hex_id, Size::new(760.0, 520.0));
    h.app
        .preview
        .tick_transient_feedback(Instant::now() + Duration::from_secs(2));
    assert!(!h.app.preview.any_transient_feedback());

    // Focusing jump_input isolates 'q' and lets a single Escape unfocus without closing.
    h.update(Message::PreviewWindow(
        hex_id,
        PreviewMessage::Event(PreviewEvent::JumpInputFocused(true)),
    ));
    assert!(h.app.preview.any_input_focused());
    h.press_char("q");
    assert_eq!(h.app.preview.windows.len(), 1);
    h.press_named(Named::Escape);
    assert!(!h.app.preview.any_input_focused());
    assert_eq!(h.app.preview.windows.len(), 1);

    h.press_char("q");
    assert!(h.app.preview.windows.is_empty());
}

#[test]
fn quick_view_rapid_sweep_debounces_background_load() {
    use std::time::{Duration, Instant};

    let mut h = TestHarness::new_with_fixture();
    h.fs.add_file("/home/alex/projects/sought/one.txt", b"first file\n".to_vec());
    h.fs.add_file("/home/alex/projects/sought/two.txt", b"second file\n".to_vec());
    h.press_char_with_mods("r", primary_mod());

    h.update(Message::ToggleQuickView);
    assert!(h.app.preview.is_quick_view_active());

    let one_idx = h.cursor_index_of(Side::Left, "one.txt");
    let two_idx = h.cursor_index_of(Side::Left, "two.txt");

    // First selection after toggle starts immediately (no pending debounce).
    h.update(Message::RowClicked(Side::Left, one_idx));
    assert!(!h.app.preview.has_pending_quick_view());

    // Rapid second move (<120ms later) updates header immediately and defers heavy loading.
    h.update(Message::RowClicked(Side::Left, two_idx));
    assert!(h.app.preview.has_pending_quick_view());
    assert_eq!(
        h.app
            .preview
            .quick_view
            .as_ref()
            .unwrap()
            .previewer
            .entry()
            .display_file_name(),
        "two.txt"
    );

    // Flushing once the debounce interval elapses starts the deferred load.
    let flush = h
        .app
        .flush_quick_view_debounce_at(Instant::now() + Duration::from_millis(200));
    h.run_task(flush);
    assert!(!h.app.preview.has_pending_quick_view());
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);
}

#[test]
fn preview_open_url_enforces_scheme_allowlist() {
    use sought_preview::{PreviewEvent, PreviewMessage};

    let mut h = TestHarness::new_with_local_mock_fixture();
    let idx = h.cursor_index_of(Side::Left, "README.md");
    h.update(Message::RowClicked(Side::Left, idx));
    h.press_named(Named::F3);
    let win_id = *h.app.preview.windows.keys().next().expect("preview open");

    for blocked in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "/bin/sh",
    ] {
        h.update(Message::PreviewWindow(
            win_id,
            PreviewMessage::Event(PreviewEvent::OpenUrl(blocked.to_string())),
        ));
    }
    assert!(
        h.launch_events().is_empty(),
        "unsafe URL schemes must never reach OS launcher"
    );

    h.update(Message::PreviewWindow(
        win_id,
        PreviewMessage::Event(PreviewEvent::OpenUrl("https://example.com".to_string())),
    ));
    assert_eq!(h.launch_events().len(), 1);
}

#[test]
fn quick_view_smart_copy_keeps_panel_focus_and_copies_preview_selection() {
    use sought_clipboard::{ClipboardContent, ClipboardData, ClipboardDataKind, ClipboardFiles, FileTransferKind};
    use sought_preview::{PreviewEvent, PreviewMessage};
    use std::path::PathBuf;

    let mut h = TestHarness::new_with_local_mock_fixture();
    h.fs.add_file(
        "/home/alex/projects/sought/snippet.txt",
        b"hello quick view\nsecond line\n".to_vec(),
    );
    h.press_char_with_mods("r", primary_mod());

    let idx = h.cursor_index_of(Side::Left, "snippet.txt");
    h.update(Message::RowClicked(Side::Left, idx));
    h.update(Message::ToggleQuickView);
    assert!(h.app.preview.is_quick_view_active());
    assert!(!h.app.preview.is_quick_view_focused());

    // Drag-select "hello" inside the unfocused Quick View pane.
    h.update(Message::QuickView(PreviewMessage::Event(
        PreviewEvent::TextCursorPress {
            line: 0,
            col: 0,
            extend: false,
        },
    )));
    h.update(Message::QuickView(PreviewMessage::Event(
        PreviewEvent::TextCursorDrag { line: 0, col: 5 },
    )));
    h.update(Message::QuickView(PreviewMessage::Event(
        PreviewEvent::CursorDragEnd,
    )));
    assert!(!h.app.preview.is_quick_view_focused());
    assert!(h.app.preview.quick_view.as_ref().unwrap().previewer.has_selection());

    // Ctrl+C copies the Quick View text selection (not the file) and shows the "Copied" toast.
    h.press_char_with_mods("c", primary_mod());
    assert_eq!(
        h.clipboard.snapshot(),
        ClipboardContent::Data(ClipboardData::new(
            ClipboardDataKind::Text,
            b"hello".to_vec()
        ))
    );
    assert!(h.app.preview.any_transient_feedback());
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);

    // Escape clears the Quick View selection while keeping Quick View open; next Ctrl+C copies the file.
    h.press_named(Named::Escape);
    assert!(h.app.preview.is_quick_view_active());
    assert!(!h.app.preview.quick_view.as_ref().unwrap().previewer.has_selection());
    h.press_char_with_mods("c", primary_mod());
    assert_eq!(
        h.clipboard.snapshot(),
        ClipboardContent::Files(ClipboardFiles {
            kind: FileTransferKind::Copy,
            paths: vec![PathBuf::from("/home/alex/projects/sought/snippet.txt")],
        })
    );

    // ArrowUp still navigates the file list immediately because panel focus never left.
    let before = h.app.active_panel().cursor;
    h.press_named(Named::ArrowUp);
    assert_ne!(h.app.active_panel().cursor, before);
}
