#[cfg(target_os = "linux")]
use crate::common::TEST_WINDOW_SIZE;
use crate::common::TestHarness;
use sought_config::{MemoryConfigStore, MemorySessionStore};
use sought_ui::app::{Message, Side};
#[cfg(target_os = "linux")]
use sought_ui::dnd::NoopDndPlatform;
use std::path::PathBuf;

#[test]
fn stale_directory_load_and_mime_updates_are_ignored() {
    use sought_ui::app::LoadMode;
    use sought_ui::icons::ResolvedIcons;

    let mut h = TestHarness::new_with_fixture();
    let initial_cwd = h.app.active_panel().cwd.clone();
    let initial_count = h.app.active_panel().entry_count();
    let tab_id = h.app.active_panel().id;

    // A stale DirectoryLoaded message with generation 0 must be ignored.
    h.update(Message::DirectoryLoaded {
        side: Side::Left,
        tab_id,
        generation: 0,
        target: PathBuf::from("/stale/path"),
        mode: LoadMode::Navigate,
        result: Ok(Vec::new().into()),
    });
    assert_eq!(h.app.active_panel().cwd, initial_cwd);
    assert_eq!(h.app.active_panel().entry_count(), initial_count);

    // A stale MimeAndIconsReady message with generation 0 must not overwrite entry MIME types.
    h.update(Message::MimeAndIconsReady {
        side: Side::Left,
        tab_id,
        generation: 0,
        mimes: vec![(
            PathBuf::from("/home/alex/projects/sought/README.md"),
            "application/x-stale-bogus".to_string(),
        )],
        sniffed: Vec::new(),
        icon_size: 16,
        icons: ResolvedIcons::default(),
    });
    let readme = h
        .app
        .active_panel()
        .visible_entries()
        .find(|e| e.display_file_name() == "README.md")
        .expect("README.md should exist");
    assert_ne!(
        readme.mime_type.as_deref(),
        Some("application/x-stale-bogus")
    );
}

#[cfg(target_os = "linux")]

#[test]
fn async_mime_sniffing_populates_extensionless_script() {
    use sought_fs::{FileSystem, MockFs};
    use sought_theme::AppPalette;
    use sought_ui::app::{AppDeps, Sought};
    use sought_ui::icons::IconSet;
    use sought_ui::launcher::MockLauncher;
    use std::sync::Arc;

    let dir = PathBuf::from("/mock/scripts");
    let mock_fs = Arc::new(MockFs::new(true));
    mock_fs.add_file(dir.join("myscript"), b"#!/bin/sh\necho hi\n".as_slice());

    // 1. MockFs::read_directory itself does NOT run MIME detection synchronously.
    let raw_entries = mock_fs.read_directory(&dir).unwrap();
    let raw_script = raw_entries
        .iter()
        .find(|e| e.display_file_name() == "myscript")
        .expect("myscript should be listed");
    assert_eq!(raw_script.mime_type, None);

    // 2. Sought loads the directory and resolves MIME types asynchronously via background Tasks.
    let fs: Arc<dyn FileSystem> = mock_fs.clone();
    let clipboard = sought_clipboard::MockClipboard::new();
    let drives = Arc::new(sought_drives::MockDriveManager::new(
        crate::common::build_fixture_drives(),
    ));
    let (app, init_task) = Sought::with_deps(AppDeps {
        mounts: Arc::new(sought_fs::mounts::MountRegistry::new(Arc::clone(&fs))),
        left_fs: Arc::clone(&fs),
        right_fs: fs,
        left_start: dir.clone(),
        right_start: dir.clone(),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::new()),
        launcher: Arc::new(MockLauncher::new()),
        dnd: Arc::new(NoopDndPlatform),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(clipboard.clone()),
        drive_manager: Arc::clone(&drives) as Arc<dyn sought_drives::DriveManager>,
        palette: AppPalette::default_dark(),
        icons: IconSet::embedded(true),
        window_size: TEST_WINDOW_SIZE,
    });

    let mut h = TestHarness {
        app,
        fs: mock_fs,
        config_store: MemoryConfigStore::new(),
        session_store: MemorySessionStore::new(),
        launcher: MockLauncher::new(),
        clipboard,
        drives,
        window_size: TEST_WINDOW_SIZE,
    };
    h.run_task(init_task);

    let loaded_script = h
        .app
        .active_panel()
        .visible_entries()
        .find(|e| e.display_file_name() == "myscript")
        .expect("myscript should be loaded");
    assert!(
        matches!(
            loaded_script.mime_type.as_deref(),
            Some("application/x-shellscript") | Some("text/x-shellscript")
        ),
        "expected async sniffed shell script mime, got {:?}",
        loaded_script.mime_type
    );
}

#[test]
fn executable_mime_uses_typed_flags_instead_of_display_attributes() {
    use sought_fs::{MockFs, MockMeta};
    use std::sync::Arc;

    let fs = Arc::new(MockFs::new(false));
    fs.add_file_with_meta(
        "/work/typed_binary",
        b"".to_vec(),
        MockMeta {
            attr_text: "custom display".into(),
            is_executable: true,
            ..MockMeta::default()
        },
    );
    fs.add_file_with_meta(
        "/work/ordinary",
        b"".to_vec(),
        MockMeta {
            attr_text: "-rwxr-xr-x".into(),
            ..MockMeta::default()
        },
    );
    let h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/work"),
        PathBuf::from("/work"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );

    let mime = |name| {
        h.app.active_panel().visible_entries()
            .find(|entry| entry.name == name)
            .unwrap()
            .mime_type.as_deref()
    };
    assert_eq!(mime("typed_binary"), Some("application/x-executable"));
    assert_eq!(mime("ordinary"), None);
}

#[test]
fn reload_after_deleting_the_cursor_row_uses_the_fallback() {
    use sought_fs::{FileSystem, MockFs};
    use std::path::Path;
    use std::sync::Arc;

    let fs = Arc::new(MockFs::new(true));
    for name in ["a.txt", "b.txt", "c.txt"] {
        fs.add_file(format!("/work/{name}"), b"content".as_slice());
    }
    fs.add_dir("/other");
    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/work"),
        PathBuf::from("/other"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );
    let index = h.cursor_index_of(Side::Left, "b.txt");
    h.update(Message::RowClicked(Side::Left, index));
    fs.remove_file(Path::new("/work/b.txt")).unwrap();
    h.press_char_with_mods("r", crate::common::primary_mod());

    assert_eq!(h.active_entry_names(), ["..", "a.txt", "c.txt"]);
    assert_eq!(h.app.active_panel().cursor, 0);
}

#[cfg(target_os = "linux")]
fn viewport_fixture(count: usize) -> TestHarness {
    use sought_fs::MockFs;
    use std::sync::Arc;

    let dir = PathBuf::from("/mock/scripts");
    let fs = Arc::new(MockFs::new(true));
    for index in 0..count {
        fs.add_file(
            dir.join(format!("script_{index:03}")),
            b"#!/bin/sh\necho ok\n",
        );
    }
    fs.add_dir("/other");
    TestHarness::with_fs_and_stores(
        fs,
        dir,
        PathBuf::from("/other"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    )
}

#[cfg(target_os = "linux")]
fn has_shell_mime(h: &TestHarness, name: &str) -> bool {
    let index = h.cursor_index_of(Side::Left, name);
    matches!(
        h.app
            .active_panel()
            .entry(index)
            .unwrap()
            .mime_type
            .as_deref(),
        Some("application/x-shellscript" | "text/x-shellscript")
    )
}

#[cfg(target_os = "linux")]
#[test]
fn extensionless_files_are_sniffed_when_scrolled_into_view() {
    use iced::keyboard::key::Named;

    let mut h = viewport_fixture(240);
    assert!(has_shell_mime(&h, "script_000"));
    assert!(!has_shell_mime(&h, "script_120"));
    assert!(!has_shell_mime(&h, "script_239"));

    h.press_named(Named::End);
    assert!(has_shell_mime(&h, "script_239"));
    assert!(!has_shell_mime(&h, "script_120"));

    h.update(Message::FilterChanged("script_120".into()));
    assert!(has_shell_mime(&h, "script_120"));
}

#[cfg(target_os = "linux")]
#[test]
fn viewport_changes_wait_for_the_in_flight_job_and_resolve_the_latest_rows() {
    let mut h = viewport_fixture(240);
    let first = h.app.update(Message::FilterChanged("script_120".into()));
    // Hold the first task's messages, as if its worker has not reported completion yet.
    h.update(Message::FilterChanged("script_160".into()));
    assert!(!has_shell_mime(&h, "script_160"));
    h.run_task(first);
    assert!(has_shell_mime(&h, "script_160"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_tall_viewport_delivers_content_sniff_results_in_bounded_batches() {
    use iced::futures::{StreamExt, executor::block_on};

    let mut h = viewport_fixture(240);
    let resize = h
        .app
        .update(Message::WindowResized(h.main_window(), 1024.0, 3200.0));
    let mut stream = iced_runtime::task::into_stream(resize).unwrap();
    let mut batches = 0;
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message) = action {
            if let Message::MimeAndIconsReady {
                side: Side::Left,
                sniffed,
                ..
            } = &message
                && !sniffed.is_empty()
            {
                assert!(sniffed.len() <= 64);
                batches += 1;
            }
            h.update(message);
        }
    }
    assert!(batches >= 2);
    assert!(has_shell_mime(&h, "script_100"));
    assert!(!has_shell_mime(&h, "script_239"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_resize_that_removes_the_scrollbar_measures_and_fills_the_whole_viewport() {
    use iced::{Event, Size, keyboard::key::Named, window};
    use std::time::Instant;

    fn redraw(h: &mut TestHarness, height: f32) {
        let id = h.main_window();
        h.update(Message::WindowResized(id, 1024.0, height));
        h.interact_window(id, Size::new(1024.0, height), |ui| {
            let _ = ui.simulate([Event::Window(window::Event::RedrawRequested(Instant::now()))]);
        });
    }

    let mut h = viewport_fixture(96);
    redraw(&mut h, 440.0);
    h.press_named(Named::End);
    assert!(has_shell_mime(&h, "script_095"));
    assert!(!has_shell_mime(&h, "script_055"));

    redraw(&mut h, 3200.0);
    assert!(has_shell_mime(&h, "script_055"));
    h.interact_window(h.main_window(), Size::new(1024.0, 3200.0), |ui| {
        for name in ["script_000", "script_055", "script_095"] {
            assert!(ui.find(name).unwrap().visible_bounds().is_some());
        }
    });
}

#[cfg(target_os = "linux")]
#[test]
fn a_small_viewport_change_reuses_icon_overscan() {
    let mut h = viewport_fixture(240);
    let tab_id = h.app.active_panel().id;
    let row_height = h.app.active_panel().row_height;
    let measure = |height| Message::PanelViewportResized {
        side: Side::Left,
        tab_id,
        height,
    };

    h.update(measure(1400.0));
    assert!(!has_shell_mime(&h, "script_080"));

    let from_one_extra_row = h.app.update(measure(1400.0 + row_height));
    assert_eq!(from_one_extra_row.units(), 0);
    assert!(!has_shell_mime(&h, "script_080"));

    h.update(measure(1400.0 + 9.0 * row_height));
    assert!(has_shell_mime(&h, "script_080"));
}

#[test]
fn directory_worker_panic_reports_an_error_and_clears_loading() {
    use sought_fs::MockFs;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let panic_next = Arc::new(AtomicBool::new(false));
    let armed = Arc::clone(&panic_next);
    let fs = Arc::new(MockFs::new(false).with_directory_read_hook(move |_| {
        assert!(!armed.swap(false, Ordering::SeqCst), "fixture worker panic");
    }));
    fs.add_dir("/a/sub");
    fs.add_dir("/b");
    let mut h = TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/a"),
        PathBuf::from("/b"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    );
    panic_next.store(true, Ordering::SeqCst);
    h.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/a/sub")));
    let active = h.app.active_panel();
    assert_eq!(active.cwd, PathBuf::from("/a"));
    assert!(!active.loading);
    assert!(active.error.as_deref().is_some_and(|error| error.contains("failed unexpectedly")));
}
