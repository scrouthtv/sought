use crate::common::{TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::Size;
use sought_config::QuickFilterShortcut;
use sought_fs::EntryKind;
use sought_ui::app::{Dialog, Message, Side, TopMenu};
use sought_ui::launcher::LaunchEvent;
use sought_ui::ui::options::{CategoryId, OPTIONS_WINDOW_SIZE};
use std::path::PathBuf;

#[test]
fn main_screen_renders_headlessly_in_memory() {
    let h = TestHarness::new_with_fixture();
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);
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
        "Open files and folders with single-click",
    );
    assert!(h.app.config().file_browsing.open_on_single_click);
    h.interact_window(opt_id, Size::new(680.0, 460.0), |ui| {
        assert!(ui.find("Column widths (px)").is_err());
    });
    h.click_window(opt_id, Size::new(680.0, 460.0), "Columns");
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));
    h.interact_window(opt_id, Size::new(680.0, 460.0), |ui| {
        assert!(ui.find("Column widths (px)").is_ok());
    });
    h.update(Message::SelectOptionsCategory(CategoryId::Appearance));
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

    // Quick search/filter active: Shift+Home must not move the list cursor.
    h.update(Message::SetQuickFilterShortcut(QuickFilterShortcut::CtrlAlt));
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::ALT);
    assert!(h.app.active_panel().filter_active);
    h.press_named(Named::ArrowDown);
    let filtered_cursor = h.app.active_panel().cursor;
    assert_eq!(
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "README.md"
    );
    h.press_named_with_mods(Named::Home, Modifiers::SHIFT);
    assert_eq!(h.app.active_panel().cursor, filtered_cursor);
}

#[test]
fn f2_renames_and_f8_deletes_alongside_existing_bindings() {
    let mut h = TestHarness::new_with_fixture();

    // Navigate into a subdirectory so the parent entry `..` is at index 0.
    let crates_idx = h.cursor_index_of(Side::Left, "crates");
    h.update(Message::RowClicked(Side::Left, crates_idx));
    h.press_named(Named::Enter);

    // F2 on the parent entry `..` is a no-op.
    assert_eq!(
        h.app.active_panel().cursor_entry().map(|e| e.kind),
        Some(EntryKind::Parent)
    );
    h.press_named(Named::F2);
    assert!(h.app.dialog().is_none());

    // Return to the project root for file operations.
    h.press_named(Named::Backspace);
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");
    let readme_path = PathBuf::from("/home/alex/projects/sought/README.md");
    h.update(Message::RowClicked(Side::Left, readme_idx));

    // Modified F2 / F8 chords must not open Rename or Delete dialogs.
    h.press_named_with_mods(Named::F2, Modifiers::SHIFT);
    h.press_named_with_mods(Named::F2, Modifiers::ALT);
    h.press_named_with_mods(Named::F8, Modifiers::SHIFT);
    h.press_named_with_mods(Named::F8, Modifiers::ALT);
    assert!(h.app.dialog().is_none());

    // Unmodified F2 opens Rename for the current entry.
    h.press_named(Named::F2);
    assert!(matches!(
        h.app.dialog(),
        Some((_, Dialog::Rename { source, input }))
            if source == &readme_path && input == "README.md"
    ));
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());

    // Shift+F6 continues to open Rename.
    h.press_named_with_mods(Named::F6, Modifiers::SHIFT);
    assert!(matches!(
        h.app.dialog(),
        Some((_, Dialog::Rename { source, input }))
            if source == &readme_path && input == "README.md"
    ));
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());

    // Unmodified F8 opens Delete for the current entry.
    h.press_named(Named::F8);
    assert!(matches!(
        h.app.dialog(),
        Some((_, Dialog::Delete { targets }))
            if targets == &vec![readme_path.clone()]
    ));
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());

    // Delete key continues to open Delete.
    h.press_named(Named::Delete);
    assert!(matches!(
        h.app.dialog(),
        Some((_, Dialog::Delete { targets }))
            if targets == &vec![readme_path.clone()]
    ));
    h.press_named(Named::Escape);
    assert!(h.app.dialog().is_none());

    // Unmodified F8 uses marked entries when present.
    let cargo_idx = h.cursor_index_of(Side::Left, "Cargo.toml");
    let cargo_path = PathBuf::from("/home/alex/projects/sought/Cargo.toml");
    h.update(Message::RowClicked(Side::Left, cargo_idx));
    h.press_named(Named::Space);
    h.update(Message::RowClicked(Side::Left, readme_idx));
    h.press_named(Named::Space);
    h.press_named(Named::F8);
    match h.app.dialog() {
        Some((_, Dialog::Delete { targets })) => {
            assert_eq!(targets.len(), 2);
            assert!(targets.contains(&cargo_path));
            assert!(targets.contains(&readme_path));
        }
        other => panic!("expected Dialog::Delete for marked entries, got {other:?}"),
    }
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

#[test]
fn menu_bar_switches_on_single_click_and_hover() {
    let mut h = TestHarness::new_with_fixture();
    let main_id = h.main_window();

    // Hovering over a menu bar entry when no menu is open does not open it.
    h.hover_main("Mark");
    assert_eq!(h.app.menus.open_menu(), None);

    // Clicking Edit opens the Edit dropdown.
    h.click_main("Edit");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Edit));
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);

    // Hovering over Mark while Edit is open immediately switches to Mark.
    h.hover_main("Mark");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Mark));
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);

    // Clicking Configuration while Mark is open switches in a single click (no double-click needed).
    h.click_main("Configuration");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Configuration));
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);

    // Clicking the currently open menu closes it.
    h.click_main("Configuration");
    assert_eq!(h.app.menus.open_menu(), None);

    // Opening Help and clicking outside the menu bar & dropdown closes it.
    h.click_main("Help");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Help));
    h.click_main_point(iced::Point::new(500.0, 300.0));
    assert_eq!(h.app.menus.open_menu(), None);

    // Opening Edit and clicking empty space on the right of the menu bar also closes it.
    h.click_main("Edit");
    assert_eq!(h.app.menus.open_menu(), Some(TopMenu::Edit));
    h.click_main_point(iced::Point::new(700.0, 12.0));
    assert_eq!(h.app.menus.open_menu(), None);
}

#[test]
fn color_options_switch_theme_mode_and_apply_custom_colors_live() {
    use sought_config::{CustomColorSlot, ThemeMode};
    use sought_theme::{AppPalette, Rgb};
    use sought_ui::ui::options::CategoryId;

    let mut h = TestHarness::new_with_fixture();
    let main_id = h.main_window();

    // Default test harness uses default_dark() as the detected system palette.
    assert_eq!(h.app.config().color.theme_mode, ThemeMode::System);
    assert!(h.app.palette().is_dark);

    // Open Options and select the Color category.
    h.update(Message::OpenOptions);
    let opt_id = h.app.windows.options_window().expect("options window open");
    h.update(Message::SelectOptionsCategory(CategoryId::Appearance));
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));

    // Switch to Light mode live without restart.
    h.update(Message::SetThemeMode(ThemeMode::Light));
    assert_eq!(h.app.config().color.theme_mode, ThemeMode::Light);
    assert_eq!(h.app.palette(), AppPalette::default_light());
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));

    // Partial / invalid hex draft does not corrupt config or palette.
    h.update(Message::SetCustomColorInput(
        CustomColorSlot::Accent,
        "#ff8".into(),
    ));
    assert_eq!(h.app.config().color.accent, None);
    assert_eq!(h.app.palette().accent, AppPalette::default_light().accent);
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));

    // Valid hex applies live and persists normalized uppercase #RRGGBB.
    h.update(Message::SetCustomColorInput(
        CustomColorSlot::Accent,
        "#ff8800".into(),
    ));
    assert_eq!(h.app.config().color.accent.as_deref(), Some("#FF8800"));
    assert_eq!(h.app.palette().accent, Rgb::new(0xFF, 0x88, 0x00));
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);

    // Resetting all custom colors restores the active theme mode's base palette.
    h.update(Message::ResetAllCustomColors);
    assert!(!h.app.config().color.has_custom_colors());
    assert_eq!(h.app.palette(), AppPalette::default_light());

    // Switching back to System restores the original detected palette.
    h.update(Message::SetThemeMode(ThemeMode::System));
    assert_eq!(h.app.palette(), AppPalette::default_dark());
}

#[test]
fn font_options_configure_file_list_toolbar_and_previewer_independently() {
    use sought_config::{FontArea, MAX_FONT_SIZE, MIN_FONT_SIZE};
    use sought_ui::ui::options::CategoryId;

    let mut h = TestHarness::new_with_fixture();
    let main_id = h.main_window();

    // Open Options -> Appearance.
    h.update(Message::OpenOptions);
    let opt_id = h.app.windows.options_window().expect("options window open");
    h.update(Message::SelectOptionsCategory(CategoryId::Appearance));
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));

    // Configure independent family and size for each area.
    h.update(Message::SetFontFamily(FontArea::FileList, " Inter ".into()));
    h.update(Message::SetFontSize(FontArea::FileList, 16));
    h.update(Message::SetFontFamily(
        FontArea::Toolbar,
        "Noto Sans".into(),
    ));
    h.update(Message::SetFontSize(FontArea::Toolbar, 11));
    h.update(Message::SetFontFamily(
        FontArea::Previewer,
        "JetBrains Mono".into(),
    ));
    h.update(Message::SetFontSize(FontArea::Previewer, 18));

    assert_eq!(
        h.app.config().fonts.file_list.trimmed_family(),
        Some("Inter")
    );
    assert_eq!(h.app.config().fonts.file_list.clamped_size(), 16);
    assert_eq!(
        h.app.config().fonts.toolbar.trimmed_family(),
        Some("Noto Sans")
    );
    assert_eq!(h.app.config().fonts.toolbar.clamped_size(), 11);
    assert_eq!(
        h.app.config().fonts.previewer.trimmed_family(),
        Some("JetBrains Mono")
    );
    assert_eq!(h.app.config().fonts.previewer.clamped_size(), 18);

    // Out-of-bounds sizes clamp cleanly.
    h.update(Message::SetFontSize(FontArea::Toolbar, 1));
    assert_eq!(h.app.config().fonts.toolbar.size, MIN_FONT_SIZE);
    h.update(Message::SetFontSize(FontArea::Previewer, 100));
    assert_eq!(h.app.config().fonts.previewer.size, MAX_FONT_SIZE);

    // Main window, Appearance options, and Quick View previewer render cleanly.
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    h.assert_window_renders(opt_id, Size::new(680.0, 460.0));
    h.update(Message::ToggleQuickView);
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);

    // Resetting one area leaves the others untouched.
    h.update(Message::ResetFont(FontArea::FileList));
    assert!(!h
        .app
        .config()
        .fonts
        .file_list
        .is_custom_for(FontArea::FileList));
    assert_eq!(
        h.app.config().fonts.toolbar.trimmed_family(),
        Some("Noto Sans")
    );
    assert_eq!(
        h.app.config().fonts.previewer.trimmed_family(),
        Some("JetBrains Mono")
    );

    // Blank family clears the override back to default.
    h.update(Message::SetFontFamily(FontArea::Toolbar, "   ".into()));
    assert_eq!(h.app.config().fonts.toolbar.family, None);

    // Changing File List font size updates dynamic row height and renders cleanly
    // at minimum, default, and maximum sizes.
    for size in [MIN_FONT_SIZE, 13, MAX_FONT_SIZE] {
        h.update(Message::SetFontSize(FontArea::FileList, size));
        let expected_row_h = sought_ui::ui::panel::row_height_for_font_size(size);
        assert_eq!(h.app.left_tabs().active_tab().row_height, expected_row_h);
        h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    }
}

#[test]
fn options_dropdown_escape_closes_only_dropdown_and_longest_option_does_not_wrap() {
    let mut h = TestHarness::new_with_fixture();
    h.update(Message::OpenOptions);
    let opt_id = h.app.windows.options_window().expect("options window open");

    // Verify the Options window leaves ample horizontal room next to "Right-click behavior:"
    // so "Hold for menu (right-drag selects)" fits on a single line without wrapping, and
    // click the pick_list trigger directly to open the dropdown.
    let mut pick_list_click_pt = iced::Point::ORIGIN;
    h.interact_window(opt_id, OPTIONS_WINDOW_SIZE, |ui| {
        let label = ui
            .find("Right-click behavior:")
            .expect("right-click behavior label should be visible");
        let label_bounds = label.visible_bounds().expect("label bounds");
        let available_dropdown_width =
            OPTIONS_WINDOW_SIZE.width - (label_bounds.x + label_bounds.width + 8.0) - 16.0;
        assert!(
            available_dropdown_width >= 320.0,
            "expected >= 320px for right-click dropdown so longest option does not wrap, got {available_dropdown_width}"
        );
        pick_list_click_pt =
            iced::Point::new(label_bounds.x + label_bounds.width + 40.0, label_bounds.center_y());
        ui.point_at(pick_list_click_pt);
        let _ = ui.simulate([
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Left,
            )),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
        ]);
    });
    assert!(
        h.app.windows.options_dropdown_open(),
        "clicking pick_list at {pick_list_click_pt:?} should open the dropdown"
    );
    assert!(h.app.windows.options_window().is_some());

    // First Escape closes only the dropdown, keeping the Options window open.
    h.press_named(Named::Escape);
    assert!(!h.app.windows.options_dropdown_open());
    assert!(
        h.app.windows.options_window().is_some(),
        "first Escape must not close Options window while a dropdown is open"
    );

    // Switching directly from one open dropdown to another (B opens while A closes in
    // either message order) must still keep dropdown state open so Escape closes only B.
    h.update(Message::OptionsDropdownOpened);
    h.update(Message::OptionsDropdownOpened);
    h.update(Message::OptionsDropdownClosed);
    assert!(h.app.windows.options_dropdown_open());
    h.press_named(Named::Escape);
    assert!(!h.app.windows.options_dropdown_open());
    assert!(
        h.app.windows.options_window().is_some(),
        "Escape after switching dropdowns must close only the second dropdown"
    );

    // Second Escape closes the Options window itself.
    h.press_named(Named::Escape);
    assert!(h.app.windows.options_window().is_none());
}
