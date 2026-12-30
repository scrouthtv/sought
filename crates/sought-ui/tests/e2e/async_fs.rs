use crate::common::TestHarness;
#[cfg(target_os = "linux")]
use crate::common::TEST_WINDOW_SIZE;
#[cfg(target_os = "linux")]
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
        result: Ok(Vec::new()),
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

#[cfg(target_os = "linux")]
#[test]
fn batched_phase2_mime_sniffing_populates_many_extensionless_files() {
    use sought_fs::{FileSystem, MockFs};
    use sought_theme::AppPalette;
    use sought_ui::app::{AppDeps, Sought};
    use sought_ui::icons::IconSet;
    use sought_ui::launcher::MockLauncher;
    use std::sync::Arc;

    let dir = PathBuf::from("/mock/many_scripts");
    let mock_fs = Arc::new(MockFs::new(true));
    // Exceeds PHASE2_SNIFF_BATCH_SIZE (64) to exercise incremental batch flushing.
    let count = 150usize;
    for i in 0..count {
        mock_fs.add_file(
            dir.join(format!("script_{i:03}")),
            b"#!/bin/sh\necho ok\n".as_slice(),
        );
    }

    let fs: Arc<dyn FileSystem> = mock_fs.clone();
    let clipboard = sought_clipboard::MockClipboard::new();
    let drives = Arc::new(sought_drives::MockDriveManager::new(
        crate::common::build_fixture_drives(),
    ));
    let (app, init_task) = Sought::with_deps(AppDeps {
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

    let sniffed_count = h
        .app
        .active_panel()
        .visible_entries()
        .filter(|e| {
            matches!(
                e.mime_type.as_deref(),
                Some("application/x-shellscript") | Some("text/x-shellscript")
            )
        })
        .count();
    assert_eq!(sniffed_count, count);
}
