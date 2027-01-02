use crate::common::{primary_mod, TestHarness, TEST_WINDOW_SIZE};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use iced::Size;
use sought_config::{
    BreadcrumbSeparator, MemoryConfigStore, MemorySessionStore,
};
use sought_fs::{MockFs, SortKey};
use sought_ui::app::{Message, Side};
use sought_ui::ui::options::CategoryId;
use std::path::PathBuf;
use std::sync::Arc;

#[test]
fn startup_navigation_breadcrumbs_and_reload() {
    let mut h = TestHarness::new_with_fixture();

    assert_eq!(h.app.active_side(), Side::Left);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );
    assert_eq!(
        h.app.inactive_panel().cwd,
        PathBuf::from("/home/alex/Documents")
    );

    // Switch active panel with Tab.
    h.press_named(Named::Tab);
    assert_eq!(h.app.active_side(), Side::Right);
    h.press_named(Named::Tab);
    assert_eq!(h.app.active_side(), Side::Left);

    // Navigate with ArrowDown, End, Home.
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, 1);
    h.press_named(Named::End);
    assert_eq!(
        h.app.active_panel().cursor,
        h.app.active_panel().entry_count() - 1
    );
    h.press_named(Named::Home);
    assert_eq!(h.app.active_panel().cursor, 0);

    // Enter `crates` folder via Enter, then go back up via Backspace (restoring cursor on `crates`).
    let crates_idx = h.cursor_index_of(Side::Left, "crates");
    for _ in 0..crates_idx {
        h.press_named(Named::ArrowDown);
    }
    h.press_named(Named::Enter);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought/crates")
    );
    assert!(h.active_entry_names().contains(&"lib.rs".to_string()));

    h.press_named(Named::Backspace);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );
    assert_eq!(
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "crates"
    );

    // Breadcrumb click jumps directly to `/home/alex`.
    h.update(Message::BreadcrumbClicked(
        Side::Left,
        PathBuf::from("/home/alex"),
    ));
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex"));

    // Single-click folder opening when enabled in config.
    h.update(Message::SetOpenOnSingleClick(true));
    let docs_idx = h.cursor_index_of(Side::Left, "Documents");
    h.update(Message::RowClicked(Side::Left, docs_idx));
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/Documents")
    );

    // External MockFs mutation picked up by Ctrl+R reload.
    h.fs.add_file("/home/alex/Documents/fresh.txt", b"hi".as_slice());
    h.press_char_with_mods("r", primary_mod());
    assert!(h.active_entry_names().contains(&"fresh.txt".to_string()));
}

#[test]
fn single_click_opens_files_and_sets_launch_cursor() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    let readme_idx = h.cursor_index_of(Side::Left, "README.md");

    // With single-click disabled, a single click only selects the file.
    assert!(!h.app.config().file_browsing.open_on_single_click);
    assert!(!h.app.is_opening_file());
    h.update(Message::RowClicked(Side::Left, readme_idx));
    assert!(h.launcher.take_events().is_empty());
    assert!(!h.app.is_opening_file());

    // With single-click enabled, a single click opens the file via Launcher::view_file.
    h.update(Message::SetOpenOnSingleClick(true));
    h.update(Message::RowClicked(Side::Left, readme_idx));
    assert_eq!(
        h.launcher.take_events(),
        vec![sought_ui::launcher::LaunchEvent::View(PathBuf::from(
            "/home/alex/projects/sought/README.md"
        ))]
    );
    // Successful launch keeps the Progress cursor grace period active until unfocused.
    assert!(h.app.is_opening_file());
    let main_win = h.main_window();
    h.update(Message::WindowUnfocused(main_win));
    assert!(!h.app.is_opening_file());

    // Failed launch clears the Progress cursor immediately.
    h.update(Message::LaunchFinished(Err("boom".into())));
    assert!(!h.app.is_opening_file());
    assert_eq!(h.app.active_panel().error.as_deref(), Some("boom"));
}

#[test]
fn page_up_down_and_ctrl_category_navigation() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_dir("/work");
    for i in 0..25 {
        let prefix = match i {
            0..=7 => "alpha",
            8..=15 => "beta",
            _ => "gamma",
        };
        let ext = match i % 3 {
            0 => "md",
            1 => "rs",
            _ => "txt",
        };
        fs.add_file(format!("/work/{prefix}_{i:02}.{ext}"), b"data".as_slice());
    }
    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/work"),
        PathBuf::from("/work"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );

    // PageDown moves cursor down by a page; PageUp moves it back up.
    assert_eq!(h.app.active_panel().cursor, 0);
    h.press_named(Named::PageDown);
    let after_page_down = h.app.active_panel().cursor;
    assert!(after_page_down > 1);
    h.press_named(Named::PageUp);
    assert_eq!(h.app.active_panel().cursor, 0);

    // Ctrl+Down / Ctrl+Up jump between starting-letter categories when sorted by Name.
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "alpha_00.md"
    );
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "beta_08.txt"
    );
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "gamma_16.rs"
    );
    h.press_named_with_mods(Named::ArrowUp, Modifiers::CTRL);
    assert_eq!(
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "beta_08.txt"
    );

    // Sort by Extension: Ctrl+Down jumps between extensions (.. -> md -> rs -> txt).
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Ext));
    h.press_named(Named::Home);
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().name, "..");
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().ext, "md");
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().ext, "rs");
    h.press_named_with_mods(Named::ArrowDown, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().ext, "txt");
    h.press_named_with_mods(Named::ArrowUp, Modifiers::CTRL);
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().ext, "rs");
}

#[test]
fn backspace_go_up_preserves_cursor_against_synthetic_hover() {
    let fs = Arc::new(MockFs::new(true));
    for i in 0..45 {
        fs.add_dir(format!("/home/test/dir_{i:02}"));
    }
    fs.add_dir("/home/test/Videos");
    fs.add_file("/home/test/Videos/clip.mp4", b"video".as_slice());

    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/home/test/Videos"),
        PathBuf::from("/home/test"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );
    h.update(Message::SetOpenOnSingleClick(true));
    assert!(h.app.config().file_browsing.open_on_single_click);

    // Go up via Backspace: cursor should land on `Videos` (well past the first page).
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/test"));
    let videos_idx = h.cursor_index_of(Side::Left, "Videos");
    assert!(videos_idx > 20);
    assert_eq!(h.app.active_panel().cursor, videos_idx);

    // A synthetic RowHovered fired by scroll_to while the mouse stays still must NOT steal cursor.
    h.update(Message::RowHovered(Side::Left, 30));
    assert_eq!(h.app.active_panel().cursor, videos_idx);

    // Once the mouse actually moves, hover selection resumes normally.
    h.update(Message::CursorMoved(iced::Point::new(120.0, 240.0)));
    h.update(Message::RowHovered(Side::Left, 30));
    assert_eq!(h.app.active_panel().cursor, 30);
}

#[test]
fn breadcrumb_separator_option_renders_and_persists() {
    let mut h = TestHarness::new_with_fixture();
    let win = h.main_window();

    assert_eq!(
        h.app.config().file_browsing.breadcrumb_separator,
        BreadcrumbSeparator::Chevron
    );
    h.interact_window(win, TEST_WINDOW_SIZE, |ui| {
        assert!(ui.find(">").is_ok());
    });

    h.update(Message::SetBreadcrumbSeparator(BreadcrumbSeparator::OsSpecific));
    assert_eq!(
        h.app.config().file_browsing.breadcrumb_separator,
        BreadcrumbSeparator::OsSpecific
    );
    assert_eq!(
        h.config_store
            .current()
            .unwrap()
            .file_browsing
            .breadcrumb_separator,
        BreadcrumbSeparator::OsSpecific
    );
    h.interact_window(win, TEST_WINDOW_SIZE, |ui| {
        assert!(ui.find(">").is_err());
        assert!(ui.find("/").is_ok());
    });
}

#[test]
fn drive_bar_navigation_mount_unmount_hotplug_and_options() {
    let mut h = TestHarness::new_with_local_mock_fixture();
    let main_id = h.main_window();

    // Default fixture hides `efi` (hint_ignore = true) and shows Home, /, data, and unmounted USB.
    let labels: Vec<String> = h.app.drives.drives().iter().map(|d| d.label.clone()).collect();
    assert!(labels.contains(&"Home".to_string()));
    assert!(labels.contains(&"/".to_string()));
    assert!(labels.contains(&"data".to_string()));
    assert!(labels.contains(&"USB".to_string()));
    assert!(!labels.contains(&"EFI".to_string()));
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);

    // Enabling show_ignored reveals the EFI volume and persists config.
    h.update(Message::SetShowIgnoredDrives(true));
    assert!(h.app.drives.drives().iter().any(|d| d.label == "EFI"));
    assert!(h.config_store.current().expect("saved config").drives.show_ignored);

    // Left-click mounted `data` drive navigates to `/data`.
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/data"));

    // Enter `/data/backups`, switch to `/`, then test LastVisited vs Root behavior.
    h.update(Message::BreadcrumbClicked(
        Side::Left,
        PathBuf::from("/data/backups"),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/data/backups")
    );

    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("root".into()),
    ));
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/"));

    // In default Root mode, clicking `data` returns to `/data`.
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/data"));

    // In LastVisited mode, switching away and back restores `/data/backups`.
    h.update(Message::SetDriveClickBehavior(
        sought_config::DriveClickBehavior::LastVisited,
    ));
    h.update(Message::BreadcrumbClicked(
        Side::Left,
        PathBuf::from("/data/backups"),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/data/backups")
    );
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("root".into()),
    ));
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/data/backups")
    );

    // Left-click unmounted USB mounts asynchronously and navigates into it.
    h.update(Message::DriveClicked(
        Side::Left,
        sought_drives::DriveId("usb".into()),
    ));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/run/media/mock/USB")
    );
    assert!(h.drives.take_calls().contains(&"mount:usb".to_string()));

    // Middle-clicking a drive opens it in a new tab.
    let tabs_before = h.app.left_tabs().tabs.len();
    h.update(Message::DriveMiddleClicked(
        Side::Left,
        sought_drives::DriveId("data".into()),
    ));
    assert_eq!(h.app.left_tabs().tabs.len(), tabs_before + 1);
    assert_eq!(h.app.left_tabs().active_tab().cwd, PathBuf::from("/data"));

    // Right-click context menu renders and unmounting the active USB drive falls back to Home.
    h.update(Message::TabSelected(Side::Left, 0));
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/run/media/mock/USB")
    );
    h.update(Message::DriveRightClicked(
        Side::Left,
        sought_drives::DriveId("usb".into()),
    ));
    assert!(h.app.menus.drive_context_menu().is_some());
    h.assert_window_renders(main_id, TEST_WINDOW_SIZE);
    h.update(Message::DriveContextUnmount);
    assert_eq!(
        h.app.left_tabs().active_tab().cwd,
        PathBuf::from("/home/alex")
    );
    assert!(h.drives.take_calls().contains(&"unmount:usb".to_string()));

    // Ejecting a drive removes it on hotplug refresh.
    h.update(Message::DriveRightClicked(
        Side::Left,
        sought_drives::DriveId("usb".into()),
    ));
    h.update(Message::DriveContextEject);
    assert!(!h.app.drives.drives().iter().any(|d| d.label == "USB"));

    // Hotplug event reloads updated drive list.
    let mut updated = crate::common::build_fixture_drives();
    updated.retain(|d| d.id.0 != "data");
    h.drives.set_drives(updated);
    h.update(Message::DriveHotplugChanged);
    assert!(!h.app.drives.drives().iter().any(|d| d.label == "data"));

    // Options → Drives category renders cleanly.
    h.update(Message::OpenOptions);
    h.update(Message::SelectOptionsCategory(CategoryId::Drives));
    let opts_id = h.app.windows.options_window().expect("options window open");
    h.assert_window_renders(opts_id, Size::new(720.0, 480.0));
}

struct ArchiveFixture;

impl sought_fs::mounts::VfsProvider for ArchiveFixture {
    fn id(&self) -> &str {
        "fixture-archive"
    }

    fn open_by_default(&self) -> bool {
        true
    }

    fn probe(&self, data: &sought_fs::mounts::ProbeData<'_>) -> sought_fs::mounts::ProbeResult {
        use sought_fs::mounts::ProbeResult;
        match data.name.to_str() {
            Some(name) if name.ends_with(".zip") => ProbeResult::Match,
            _ => ProbeResult::NoMatch,
        }
    }

    fn open_layer(
        &self,
        primary: Arc<dyn sought_fs::mounts::LayerBytes>,
        _: &[Arc<dyn sought_fs::mounts::LayerBytes>],
        _: &[u8],
        _: &sought_fs::mounts::AccessScope,
        context: &sought_fs::RequestContext,
    ) -> sought_fs::mounts::MountResult<sought_fs::mounts::LayerOutput> {
        use sought_fs::mounts::{LayerOutput, MountError, MountErrorKind, MountNamespace};
        use std::io::Read;
        let mut bytes = String::new();
        primary.open(context)?.read_to_string(&mut bytes)?;
        let fs = MockFs::new(false);
        fs.add_dir("/dir");
        fs.add_file("/same.txt", b"virtual");
        match bytes.as_str() {
            "outer" => fs.add_file("/inner.zip", b"inner"),
            "inner" => fs.add_file("/dir/inner.txt", b"nested"),
            _ => return Err(MountError::new(MountErrorKind::Corrupt, "Invalid archive fixture")),
        }
        Ok(LayerOutput::Namespace(MountNamespace { fs: Arc::new(fs), root: "/".into() }))
    }
}

fn archive_fixture(session: MemorySessionStore) -> TestHarness {
    let fs = Arc::new(MockFs::new(false).with_local_paths(true));
    fs.add_dir("/left");
    fs.add_dir("/right");
    fs.add_file("/left/outer.zip", b"outer");
    fs.add_file("/left/same.txt", b"local");
    fs.add_file("/left/broken.zip", b"broken");
    let mut registry = sought_fs::mounts::MountRegistry::new(fs.clone());
    registry.register(Arc::new(ArchiveFixture)).unwrap();
    TestHarness::with_registry(
        fs,
        "/left".into(),
        "/right".into(),
        MemoryConfigStore::new(),
        session,
        Arc::new(sought_ui::dnd::NoopDndPlatform),
        Arc::new(registry),
    )
}

fn enter_archive_fixture(h: &mut TestHarness, name: &str) {
    let index = h.cursor_index_of(Side::Left, name);
    h.update(Message::RowClicked(Side::Left, index));
    h.press_named(Named::Enter);
}

#[test]
fn nested_archive_navigation_uses_typed_history_and_reselects_the_source() {
    use sought_config::{SavedLocation, SessionStore};

    let mut h = archive_fixture(MemorySessionStore::new());
    enter_archive_fixture(&mut h, "outer.zip");
    let outer = h.app.active_panel().saved_location();
    enter_archive_fixture(&mut h, "inner.zip");
    let inner = h.app.active_panel().saved_location();
    assert!(matches!(&inner, SavedLocation::Mounted { layers, .. } if layers.len() == 2), "{inner:?} {:?}", h.app.active_panel().error);
    assert_ne!(outer, inner);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/"));
    h.update(Message::ConsoleChanged("cd dir".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/dir"));
    assert!(h.active_entry_names().contains(&"inner.txt".into()));

    let session = h.session_store.load().unwrap().unwrap();
    let restored = archive_fixture(MemorySessionStore::with_session(session));
    assert_eq!(restored.app.active_panel().saved_location(), h.app.active_panel().saved_location());
    assert_eq!(restored.app.active_panel().cwd, PathBuf::from("/dir"));
    assert!(restored.active_entry_names().contains(&"inner.txt".into()));

    h.update(Message::MountedBreadcrumbClicked(Side::Left, inner.clone()));
    assert_eq!(h.app.active_panel().saved_location(), inner);
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().saved_location(), outer);
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().display_file_name(), "inner.zip");

    h.update(Message::HistoryEntryClicked(Side::Left, h.app.active_panel().history.index - 1));
    assert_eq!(h.app.active_panel().saved_location(), inner);
    h.update(Message::MountedBreadcrumbClicked(Side::Left, outer));
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/left"));
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().display_file_name(), "outer.zip");
    assert!(h.launcher.take_events().is_empty());
}

#[test]
fn a_failed_container_open_keeps_the_old_tab_without_launching() {
    let mut h = archive_fixture(MemorySessionStore::new());
    enter_archive_fixture(&mut h, "broken.zip");
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/left"));
    assert_eq!(h.app.active_panel().error.as_deref(), Some("Invalid archive fixture"));
    assert!(h.launcher.take_events().is_empty());
}

#[test]
fn closing_the_origin_tab_disarms_a_resolved_mount() {
    use iced::futures::{StreamExt, executor::block_on};
    use sought_config::{NativePath, SavedLayer, SavedLocation, SavedPath, SavedRoot};

    let mut h = archive_fixture(MemorySessionStore::new());
    h.update(Message::TabNew(Side::Left));
    let locator = SavedLocation::Mounted {
        root: SavedRoot::Local { path: NativePath::from_path(std::path::Path::new("/left")) },
        layers: vec![SavedLayer {
            provider: "fixture-archive".into(),
            transforms: vec![],
            source: SavedPath { components: vec![b"outer.zip".to_vec()] },
            entry_id: None,
        }],
        path: SavedPath::default(),
    };
    let task = h.app.update(Message::MountedBreadcrumbClicked(Side::Left, locator));
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    let result = block_on(async {
        while let Some(action) = stream.next().await {
            if let iced_runtime::Action::Output(message @ Message::NavigationResolved { .. }) = action {
                return message;
            }
        }
        panic!("mount resolution did not produce an outcome")
    });
    h.update(Message::TabClose(Side::Left, 1));
    h.update(result);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/left"));
    assert!(matches!(h.app.active_panel().saved_location(), SavedLocation::Local(_)));
}

#[test]
fn an_ordinary_duplicate_keeps_its_mount_when_the_original_tab_leaves() {
    let mut h = archive_fixture(MemorySessionStore::new());
    enter_archive_fixture(&mut h, "outer.zip");
    let mounted = h.app.active_panel().saved_location();
    h.update(Message::TabNew(Side::Left));
    assert_eq!(h.app.active_panel().saved_location(), mounted);
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/left"));
    h.update(Message::TabSelected(Side::Left, 0));
    assert_eq!(h.app.active_panel().saved_location(), mounted);
    h.update(Message::SetPreventLockedTabNavigation(true));
    h.update(Message::TabRightClicked(Side::Left, 0));
    h.update(Message::TabContextToggleLock);
    h.press_named(Named::Backspace);
    assert_eq!(h.app.active_panel().saved_location(), mounted);
    assert!(h.app.active_panel().locked);
}

#[test]
fn local_drive_opens_a_persisted_local_tab_from_an_archive() {
    use sought_config::SavedLocation;
    use sought_drives::DriveId;

    let mut h = archive_fixture(MemorySessionStore::new());
    h.fs.add_dir("/home/alex");
    h.update(Message::SetSortIgnoreLeadingDot(true));
    enter_archive_fixture(&mut h, "outer.zip");
    assert!(matches!(h.app.active_panel().saved_location(), SavedLocation::Mounted { .. }));
    // Inspect the tab before polling the queued directory and persistence work.
    let load = h.app.update(Message::DriveMiddleClicked(Side::Left, DriveId("home".into())));
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex"));
    assert!(h.app.active_panel().sort.ignore_leading_dot);
    assert_eq!(h.app.active_panel().fs.local_path(std::path::Path::new("/home/alex")), Some("/home/alex".into()));
    h.run_task(load);
    let session = h.session_store.current().unwrap();
    assert_eq!(session.left.tabs.len(), 2);
    assert_eq!(session.left.tabs[1].local_path(), Some("/home/alex".into()));
}

fn submit_cd(h: &mut TestHarness, text: &str) {
    h.update(Message::ConsoleChanged(text.into()));
    h.update(Message::ConsoleSubmit);
}

#[test]
fn console_parent_paths_cross_layers_and_clear_old_output() {
    use std::{io::Read, path::Path};

    let mut h = archive_fixture(MemorySessionStore::new());
    enter_archive_fixture(&mut h, "outer.zip");
    let mut text = String::new();
    h.app.active_panel().fs.open_read(Path::new("/same.txt")).unwrap()
        .read_to_string(&mut text).unwrap();
    assert_eq!(text, "virtual");

    submit_cd(&mut h, "cd dir");
    submit_cd(&mut h, "cd missing");
    assert!(h.app.console().output.as_ref().unwrap().error.is_some());
    submit_cd(&mut h, "cd ../..");
    assert!(h.app.console().output.is_none());
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/left"));
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().display_file_name(), "outer.zip");
    text.clear();
    h.app.active_panel().fs.open_read(Path::new("/left/same.txt")).unwrap()
        .read_to_string(&mut text).unwrap();
    assert_eq!(text, "local");
    submit_cd(&mut h, "cd -");
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/dir"));
}

#[test]
fn console_mount_pop_failure_report_stays_in_the_console() {
    use sought_fs::FileSystem;

    let mut h = archive_fixture(MemorySessionStore::new());
    enter_archive_fixture(&mut h, "outer.zip");
    enter_archive_fixture(&mut h, "inner.zip");
    let previous = h.app.active_panel().saved_location();
    h.fs.remove_file(std::path::Path::new("/left/outer.zip")).unwrap();
    submit_cd(&mut h, "cd ..");
    let output = h.app.console().output.as_ref().unwrap();
    assert!(output.error.as_deref().is_some_and(|message| message.contains("missing")));
    assert_eq!(h.app.active_panel().saved_location(), previous);
    assert!(h.app.active_panel().error.is_none());
}

#[test]
fn inactive_saved_mount_activates_lazily_and_can_retry_when_its_source_arrives() {
    use sought_config::{NativePath, PanelSession, SavedLayer, SavedLocation, SavedPath, SavedRoot, SessionState};

    let saved = SavedLocation::Mounted {
        root: SavedRoot::Local { path: NativePath::from_path(std::path::Path::new("/left")) },
        layers: vec![SavedLayer {
            provider: "fixture-archive".into(),
            transforms: vec![],
            source: SavedPath { components: vec![b"late.zip".to_vec()] },
            entry_id: None,
        }],
        path: SavedPath::default(),
    };
    let session = SessionState {
        left: PanelSession { tabs: vec![SavedLocation::local(std::path::Path::new("/left")), saved.clone()], ..Default::default() },
        ..Default::default()
    };
    let mut h = archive_fixture(MemorySessionStore::with_session(session));
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/left"));
    assert!(h.app.active_panel().error.is_none());

    h.update(Message::TabSelected(Side::Left, 1));
    assert_eq!(h.app.active_panel().saved_location(), saved);
    assert_eq!(h.app.active_panel().listing_status, sought_ui::app::ListingStatus::Unavailable);
    assert!(h.app.active_panel().error.as_deref().is_some_and(|error| error.contains("missing")));
    h.fs.add_file("/left/late.zip", b"outer");
    h.update(Message::ReloadActive);
    assert_eq!(h.app.active_panel().saved_location(), saved);
    assert!(h.active_entry_names().contains(&"inner.zip".into()));
}
