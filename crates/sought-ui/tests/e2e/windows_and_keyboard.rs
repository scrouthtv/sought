use crate::common::{TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::Size;
use sought_config::QuickFilterShortcut;
use sought_ui::app::{Message, Side, TopMenu};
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

    // Context menu -> Open with ▸ -> More options... records MockLauncher::OpenWith for custom command.
    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("More options...");
    let (dlg_id, _) = h.app.dialog().expect("OpenWith dialog should open");
    h.update(Message::DialogInputChanged("code --wait".to_string()));
    h.click_window(dlg_id, Size::new(460.0, 480.0), "Open");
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
        "Open folders with single-click",
    );
    assert!(h.app.config().file_browsing.open_folder_on_single_click);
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

fn sample_recommended_apps() -> Vec<sought_apps::AppInfo> {
    vec![
        sought_apps::AppInfo {
            id: "org.kde.kate.desktop".to_string(),
            name: "Kate".to_string(),
            command_hint: Some("kate".to_string()),
            icon: Some(sought_apps::AppIconSource::NameOrPath(
                "org.kde.kate".to_string(),
            )),
            is_default: true,
            is_recommended: true,
        },
        sought_apps::AppInfo {
            id: "code.desktop".to_string(),
            name: "VS Code".to_string(),
            command_hint: Some("code".to_string()),
            icon: Some(sought_apps::AppIconSource::NameOrPath("code".to_string())),
            is_default: false,
            is_recommended: true,
        },
    ]
}

fn sample_all_apps() -> Vec<sought_apps::AppInfo> {
    let mut apps = sample_recommended_apps();
    apps.push(sought_apps::AppInfo {
        id: "org.gimp.GIMP.desktop".to_string(),
        name: "GIMP".to_string(),
        command_hint: Some("gimp".to_string()),
        icon: Some(sought_apps::AppIconSource::NameOrPath("gimp".to_string())),
        is_default: false,
        is_recommended: false,
    });
    apps
}

#[test]
fn open_with_submenu_hidden_for_dirs_parent_and_non_local() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    let parent_idx = 0;
    h.open_context_menu_on(Side::Left, parent_idx);
    assert!(
        h.app
            .menus
            .context_menu()
            .expect("menu open")
            .open_with
            .is_none(),
        "Open with must be hidden on .."
    );
    h.update(Message::CloseContextMenu);

    let dir_idx = h
        .app
        .active_panel()
        .visible_entries()
        .position(|e| e.kind.is_dir_like() && e.display_file_name() != "..")
        .expect("fixture dir");
    h.open_context_menu_on(Side::Left, dir_idx);
    assert!(
        h.app
            .menus
            .context_menu()
            .expect("menu open")
            .open_with
            .is_none(),
        "Open with must be hidden on directories"
    );

    // Non-local MockFs must also hide Open with.
    let mut remote = TestHarness::new_with_fixture();
    let file_idx = remote
        .app
        .active_panel()
        .visible_entries()
        .position(|e| e.display_file_name() == "README.md")
        .expect("README.md");
    remote.open_context_menu_on(Side::Left, file_idx);
    assert!(
        remote
            .app
            .menus
            .context_menu()
            .expect("menu open")
            .open_with
            .is_none(),
        "Open with must be hidden on non-local filesystems"
    );
}

#[test]
fn open_with_submenu_launch_and_shift_always_open() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    h.app_registry.set_recommended_apps(sample_recommended_apps());
    h.app_registry.set_all_apps(sample_all_apps());

    let readme_idx = h
        .app
        .active_panel()
        .visible_entries()
        .position(|e| e.display_file_name() == "README.md")
        .expect("README.md");

    // Normal click launches without setting default.
    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("VS Code");
    assert_eq!(
        h.app_registry.take_events(),
        vec![sought_apps::AppRegistryEvent::LaunchApp {
            app_id: "code.desktop".to_string(),
            path: PathBuf::from("/home/alex/projects/sought/README.md"),
            launch_context: sought_apps::LaunchContext::default(),
        }]
    );

    // Holding Shift switches label to "Always open with" and sets default before launching.
    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ModifiersChanged(Modifiers::SHIFT));
    let main_id = h.main_window();
    let win_size = h.window_size;
    h.interact_window(main_id, win_size, |ui| {
        assert!(ui.find("Always open with").is_ok());
    });
    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("VS Code");
    assert_eq!(
        h.app_registry.take_events(),
        vec![
            sought_apps::AppRegistryEvent::SetDefaultApp {
                app_id: "code.desktop".to_string(),
                path: PathBuf::from("/home/alex/projects/sought/README.md"),
                mime_type: Some("text/markdown".to_string()),
            },
            sought_apps::AppRegistryEvent::LaunchApp {
                app_id: "code.desktop".to_string(),
                path: PathBuf::from("/home/alex/projects/sought/README.md"),
                launch_context: sought_apps::LaunchContext::default(),
            },
        ]
    );

    // Shift + "More options..." pre-checks "Always open files of this type with this application".
    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("More options...");
    match h.app.dialog().map(|(_, d)| d) {
        Some(sought_ui::app::Dialog::OpenWith(state)) => {
            assert!(state.always_use);
            assert_eq!(state.all_apps.len(), 3);
        }
        other => panic!("expected Dialog::OpenWith, got {other:?}"),
    }
    h.update(Message::ModifiersChanged(Modifiers::empty()));
}

#[test]
fn open_with_dialog_filter_and_default_checkbox() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    h.app_registry.set_recommended_apps(sample_recommended_apps());
    h.app_registry.set_all_apps(sample_all_apps());

    let readme_idx = h
        .app
        .active_panel()
        .visible_entries()
        .position(|e| e.display_file_name() == "README.md")
        .expect("README.md");

    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("More options...");
    let (dlg_id, _) = h.app.dialog().expect("OpenWith dialog open");
    h.assert_window_renders(dlg_id, Size::new(460.0, 480.0));

    // Filter down to GIMP in "All Applications", enable "Always open...", and confirm.
    h.update(Message::DialogInputChanged("gimp".to_string()));
    h.update(Message::OpenWithToggleAlwaysUse(true));
    h.click_window(dlg_id, Size::new(460.0, 480.0), "Open");

    assert_eq!(
        h.app_registry.take_events(),
        vec![
            sought_apps::AppRegistryEvent::SetDefaultApp {
                app_id: "org.gimp.GIMP.desktop".to_string(),
                path: PathBuf::from("/home/alex/projects/sought/README.md"),
                mime_type: Some("text/markdown".to_string()),
            },
            sought_apps::AppRegistryEvent::LaunchApp {
                app_id: "org.gimp.GIMP.desktop".to_string(),
                path: PathBuf::from("/home/alex/projects/sought/README.md"),
                launch_context: sought_apps::LaunchContext::default(),
            },
        ]
    );
}

#[test]
fn open_with_default_ini_error_surfaces_and_aborts_launch() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    h.app_registry.set_recommended_apps(sample_recommended_apps());
    let expected_err = "Invalid INI file '/home/alex/.config/kde-mimeapps.list' (2 errors):\n  Line 1:1: unclosed section\n  Line 3:1: missing '='".to_string();
    h.app_registry.set_next_default_error(expected_err.clone());

    let readme_idx = h
        .app
        .active_panel()
        .visible_entries()
        .position(|e| e.display_file_name() == "README.md")
        .expect("README.md");

    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("More options...");
    let (dlg_id, _) = h.app.dialog().expect("OpenWith dialog open");
    h.update(Message::OpenWithToggleAlwaysUse(true));
    h.click_window(dlg_id, Size::new(460.0, 480.0), "Open");

    assert_eq!(
        h.app.active_panel().error.as_deref(),
        Some(expected_err.as_str())
    );
    let events = h.app_registry.take_events();
    assert_eq!(events.len(), 1, "launch must not run after set_default_app fails: {events:?}");
    assert!(matches!(
        events[0],
        sought_apps::AppRegistryEvent::SetDefaultApp { .. }
    ));
}

#[test]
fn open_with_windows_system_chooser_mode() {
    use std::sync::Arc;
    let fs = Arc::new(crate::common::build_fixture_fs().with_local_paths(true));
    let app_registry = sought_apps::MockAppRegistry::new()
        .with_default_support(sought_apps::DefaultAppSupport::SystemChooser)
        .with_recommended_apps(sample_recommended_apps());
    let fs_dyn: Arc<dyn sought_fs::FileSystem> = Arc::clone(&fs) as Arc<dyn sought_fs::FileSystem>;
    let (app, init_task) = sought_ui::app::Sought::with_deps(sought_ui::app::AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(sought_config::MemoryConfigStore::new()),
        session_store: Arc::new(sought_config::MemorySessionStore::new()),
        launcher: Arc::new(sought_ui::launcher::MockLauncher::new()),
        app_registry: Arc::new(app_registry.clone()),
        dnd: Arc::new(sought_ui::dnd::NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(sought_clipboard::MockClipboard::new()),
        drive_manager: Arc::new(sought_drives::MockDriveManager::new(
            crate::common::build_fixture_drives(),
        )),
        palette: sought_theme::AppPalette::default_dark(),
        icons: sought_ui::icons::IconSet::embedded(true),
        window_size: crate::common::TEST_WINDOW_SIZE,
    });
    let mut h = TestHarness {
        app,
        fs,
        config_store: sought_config::MemoryConfigStore::new(),
        session_store: sought_config::MemorySessionStore::new(),
        launcher: sought_ui::launcher::MockLauncher::new(),
        app_registry: app_registry.clone(),
        clipboard: sought_clipboard::MockClipboard::new(),
        drives: Arc::new(sought_drives::MockDriveManager::new(
            crate::common::build_fixture_drives(),
        )),
        window_size: crate::common::TEST_WINDOW_SIZE,
    };
    h.run_task(init_task);

    let readme_idx = h
        .app
        .active_panel()
        .visible_entries()
        .position(|e| e.display_file_name() == "README.md")
        .expect("README.md");

    // Shift must NOT switch label to "Always open with" when SystemChooser is required.
    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ModifiersChanged(Modifiers::SHIFT));
    let main_id = h.main_window();
    let win_size = h.window_size;
    h.interact_window(main_id, win_size, |ui| {
        assert!(ui.find("Open with").is_ok());
        assert!(ui.find("Always open with").is_err());
    });

    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("More options...");
    let (dlg_id, _) = h.app.dialog().expect("OpenWith dialog open");
    h.click_window(dlg_id, Size::new(460.0, 480.0), "Change default in Windows...");
    assert_eq!(
        app_registry.take_events(),
        vec![sought_apps::AppRegistryEvent::OpenSystemChooser {
            path: PathBuf::from("/home/alex/projects/sought/README.md"),
        }]
    );
}

#[test]
fn launch_actions_forward_activation_context_and_trigger_post_activation() {
    use std::sync::Arc;
    let expected_ctx = sought_apps::LaunchContext {
        activation_token: Some("wl-tok-e2e".to_string()),
        startup_id: Some("sought-1-2_TIME345".to_string()),
        owner_hwnd: Some(0x1234),
    };
    let expected_outcome = sought_apps::LaunchOutcome {
        target_pid: Some(4242),
    };
    let activation = sought_ui::activation::MockLaunchActivation::new(expected_ctx.clone());
    let launcher = sought_ui::launcher::MockLauncher::new();
    launcher.set_next_outcome(expected_outcome.clone());
    let app_registry = sought_apps::MockAppRegistry::new()
        .with_recommended_apps(sample_recommended_apps());
    let fs = Arc::new(crate::common::build_fixture_fs().with_local_paths(true));
    let fs_dyn: Arc<dyn sought_fs::FileSystem> = Arc::clone(&fs) as Arc<dyn sought_fs::FileSystem>;
    let (app, init_task) = sought_ui::app::Sought::with_deps(sought_ui::app::AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(sought_config::MemoryConfigStore::new()),
        session_store: Arc::new(sought_config::MemorySessionStore::new()),
        launcher: Arc::new(launcher.clone()),
        app_registry: Arc::new(app_registry.clone()),
        dnd: Arc::new(sought_ui::dnd::NoopDndPlatform),
        activation: Arc::new(activation.clone()),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(sought_clipboard::MockClipboard::new()),
        drive_manager: Arc::new(sought_drives::MockDriveManager::new(
            crate::common::build_fixture_drives(),
        )),
        palette: sought_theme::AppPalette::default_dark(),
        icons: sought_ui::icons::IconSet::embedded(true),
        window_size: crate::common::TEST_WINDOW_SIZE,
    });
    let mut h = TestHarness {
        app,
        fs,
        config_store: sought_config::MemoryConfigStore::new(),
        session_store: sought_config::MemorySessionStore::new(),
        launcher: launcher.clone(),
        app_registry: app_registry.clone(),
        clipboard: sought_clipboard::MockClipboard::new(),
        drives: Arc::new(sought_drives::MockDriveManager::new(
            crate::common::build_fixture_drives(),
        )),
        window_size: crate::common::TEST_WINDOW_SIZE,
    };
    h.run_task(init_task);

    let readme_idx = h
        .app
        .active_panel()
        .visible_entries()
        .position(|e| e.display_file_name() == "README.md")
        .expect("README.md");

    // 1. Enter (view_file)
    h.update(Message::RowClicked(Side::Left, readme_idx));
    h.press_named(Named::Enter);
    // 2. F4 (edit_file)
    h.press_named(Named::F4);
    // 3. F9 (open_terminal)
    h.press_named(Named::F9);
    // 4. Context menu Open with > VS Code
    h.open_context_menu_on(Side::Left, readme_idx);
    h.update(Message::ContextShowOpenWithSubmenu);
    h.click_main("VS Code");

    assert_eq!(launcher.contexts(), vec![expected_ctx.clone(); 3]);
    assert_eq!(
        app_registry.take_events(),
        vec![sought_apps::AppRegistryEvent::LaunchApp {
            app_id: "code.desktop".to_string(),
            path: PathBuf::from("/home/alex/projects/sought/README.md"),
            launch_context: expected_ctx,
        }]
    );
    assert_eq!(activation.prepare_count(), 4);
    assert_eq!(
        activation.activated_outcomes(),
        vec![
            expected_outcome.clone(),
            expected_outcome.clone(),
            expected_outcome,
            sought_apps::LaunchOutcome::default(),
        ]
    );
}
