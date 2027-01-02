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
    use sought_ui::app::DirectoryUpdate;
    use sought_ui::icons::ResolvedIcons;

    let mut h = TestHarness::new_with_fixture();
    let initial_cwd = h.app.active_panel().cwd.clone();
    let initial_count = h.app.active_panel().entry_count();
    let tab_id = h.app.active_panel().id;

    // A stale directory page with generation 0 must be ignored.
    h.update(Message::DirectoryPage {
        side: Side::Left,
        tab_id,
        generation: 0,
        update: DirectoryUpdate {
            sequence: 1,
            sort: sought_fs::SortSpec::default(),
            listing: Some(Vec::new().into()),
            end: Some(Ok(())),
        },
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
        elevation_manager: Arc::new(sought_elevate::MockElevationManager::new(
            Arc::new(sought_fs::MockFs::new(true)),
        )),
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

fn directory_page_message(task: iced::Task<Message>) -> Message {
    use iced::futures::{StreamExt, executor::block_on};
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    block_on(async {
        while let Some(action) = stream.next().await {
            if let iced_runtime::Action::Output(message @ Message::DirectoryPage { .. }) = action {
                return message;
            }
        }
        panic!("directory task ended without a page");
    })
}

fn listed_file(name: &str) -> sought_fs::FileEntry {
    let (name, ext) = sought_fs::split_name_ext(name, false);
    sought_fs::FileEntry {
        path: PathBuf::from("/paged").join(format!("{name}.{ext}")),
        name,
        ext,
        kind: sought_fs::EntryKind::File,
        flags: sought_fs::EntryFlags::default(),
        size_bytes: Some(5),
        size_text: "5 B".into(),
        date_text: String::new(),
        attr_text: String::new(),
        modified: None,
        mime_type: None,
        mode: None,
        accessible: true,
        readonly: false,
    }
}

struct ScriptedDirectory {
    pages: std::collections::VecDeque<sought_fs::DirectoryBatch>,
    gate: Option<DirectoryGate>,
}

struct DirectoryGate {
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
    cancelled: std::sync::mpsc::Sender<bool>,
}

impl sought_fs::DirectoryCursor for ScriptedDirectory {
    fn next_batch(
        &mut self,
        limit: std::num::NonZeroUsize,
        context: &sought_fs::RequestContext,
    ) -> sought_fs::DirectoryBatch {
        if self.pages.len() == 1
            && let Some(gate) = self.gate.take()
        {
            gate.entered.send(()).unwrap();
            gate.release
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            gate.cancelled
                .send(context.check_cancelled().is_err())
                .unwrap();
        }
        let mut page = self.pages.pop_front().unwrap();
        assert!(page.entries.len() <= limit.get());
        if let Err(error) = context.charge(0, page.entries.len() as u64) {
            page.entries.clear();
            page.end = Some(Err(error));
        }
        page
    }
}

fn directory_fixture(fs: sought_fs::MockFs) -> TestHarness {
    let fs = std::sync::Arc::new(fs);
    fs.add_dir("/start");
    fs.add_dir("/other");
    fs.add_dir("/paged");
    TestHarness::with_fs_and_stores(
        fs,
        PathBuf::from("/start"),
        PathBuf::from("/other"),
        MemoryConfigStore::new(),
        MemorySessionStore::new(),
    )
}

#[test]
fn first_directory_page_is_usable_while_a_later_page_is_blocked_then_invalidated() {
    use iced::futures::{StreamExt, executor::block_on};
    use sought_fs::{DirWatchEvent, MockFs, RequestIntent};
    use sought_ui::app::{ListingStatus, WATCH_CREATE_DEBOUNCE, WATCH_EVENT_DEBOUNCE};
    use std::path::Path;
    use std::sync::{Mutex, mpsc};
    use std::time::{Duration, Instant};

    let (entered, waiting) = mpsc::channel();
    let (unblock, release) = mpsc::channel();
    let (cancelled, observed_cancel) = mpsc::channel();
    let gate = Mutex::new(Some(DirectoryGate {
        entered,
        release,
        cancelled,
    }));
    let fs = MockFs::new(false).with_directory_cursor(move |path, context| {
        if path != Path::new("/paged") {
            return None;
        }
        let gate = gate.lock().unwrap().take()?;
        assert_eq!(context.intent(), RequestIntent::Interactive);
        Some(Ok(Box::new(ScriptedDirectory {
            pages: [
                sought_fs::DirectoryBatch {
                    entries: vec![listed_file("first.txt")],
                    end: None,
                },
                sought_fs::DirectoryBatch {
                    entries: vec![listed_file("deleted.txt")],
                    end: Some(Ok(())),
                },
            ]
            .into(),
            gate: Some(gate),
        })))
    });
    let mut h = directory_fixture(fs);
    h.fs.add_file("/paged/first.txt", b"first");
    let start = h
        .app
        .update(Message::BreadcrumbClicked(Side::Left, "/paged".into()));
    let first = directory_page_message(start);
    let continuation = h.app.update(first.clone());
    assert_eq!(h.active_entry_names(), ["first.txt"]);
    assert_eq!(h.app.active_panel().listing_status, ListingStatus::Partial);
    assert!(h.app.active_panel().loading);

    let pending = std::thread::spawn(move || {
        let mut stream = iced_runtime::task::into_stream(continuation).unwrap();
        block_on(async { while stream.next().await.is_some() {} });
    });
    let timeout = Duration::from_secs(5);
    waiting.recv_timeout(timeout).unwrap();

    let watch_time = Instant::now() + WATCH_CREATE_DEBOUNCE;
    let start_watch = h.app.flush_watches_at(watch_time);
    h.run_task(start_watch);
    h.fs.emit_directory_watch_event(Path::new("/paged"), DirWatchEvent::Rescan);
    h.app.drain_watch_notifications_for_test(watch_time);
    assert_eq!(h.app.active_panel().listing_status, ListingStatus::Stale);
    assert!(!h.app.active_panel().loading);
    unblock.send(()).unwrap();
    assert!(observed_cancel.recv_timeout(timeout).unwrap());
    pending.join().unwrap();

    // A buffered delivery from the invalidated generation cannot overwrite the stale state.
    h.update(first);
    assert_eq!(h.app.active_panel().listing_status, ListingStatus::Stale);
    let refresh = h.app.flush_watches_at(watch_time + WATCH_EVENT_DEBOUNCE);
    h.run_task(refresh);
    assert_eq!(h.active_entry_names(), ["..", "first.txt"]);
    assert_eq!(h.app.active_panel().listing_status, ListingStatus::Complete);
    assert!(!h.app.active_panel().loading);
}

#[test]
fn a_new_sort_and_mark_survive_a_page_prepared_under_the_previous_sort() {
    use sought_fs::{DirectoryBatch, MockFs, SortKey};
    use sought_ui::app::ListingStatus;
    use std::path::Path;

    let fs = MockFs::new(false).with_directory_cursor(|path, _| {
        (path == Path::new("/paged")).then(|| {
            let cursor: Box<dyn sought_fs::DirectoryCursor> = Box::new(ScriptedDirectory {
                pages: [
                    DirectoryBatch {
                        entries: vec![listed_file("a.txt"), listed_file("z.rs")],
                        end: None,
                    },
                    DirectoryBatch {
                        entries: vec![listed_file("b.md"), listed_file("a.txt")],
                        end: Some(Ok(())),
                    },
                ]
                .into(),
                gate: None,
            });
            Ok(cursor)
        })
    });
    let mut h = directory_fixture(fs);
    let start = h
        .app
        .update(Message::BreadcrumbClicked(Side::Left, "/paged".into()));
    let first = directory_page_message(start);
    let remaining = h.app.update(first);
    let previous_order = directory_page_message(remaining);
    h.update(Message::RowClicked(Side::Left, 0));
    h.press_named(iced::keyboard::key::Named::Space);
    h.update(Message::SortColumnClicked(Side::Left, SortKey::Ext));
    h.update(Message::FilterChanged("a".into()));
    h.update(previous_order);
    assert_eq!(h.active_entry_names(), ["b.md", "z.rs", "a.txt"]);
    assert_eq!(
        h.app
            .active_panel()
            .cursor_entry()
            .unwrap()
            .display_file_name(),
        "a.txt"
    );
    assert!(
        h.app
            .active_panel()
            .marked
            .contains(&PathBuf::from("/paged/a.txt"))
    );
    assert_eq!(h.app.active_panel().filter, "a");
    assert_eq!(h.app.active_panel().listing_status, ListingStatus::Complete);
    assert_eq!(h.fs.metadata_lookup_count(), 0);
}

#[test]
fn terminal_errors_preserve_partial_rows_and_expired_access_clears_them() {
    use sought_fs::{DirectoryBatch, LookupError, LookupErrorKind, MockFs};
    use sought_ui::app::ListingStatus;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let attempts = AtomicUsize::new(0);
    let fs = MockFs::new(false).with_directory_cursor(move |path, _| {
        if path != Path::new("/paged") {
            return None;
        }
        if attempts.fetch_add(1, Ordering::SeqCst) != 0 {
            return Some(Err(LookupError::new(
                LookupErrorKind::PermissionDenied,
                "access expired",
            )));
        }
        Some(Ok(Box::new(ScriptedDirectory {
            pages: [
                DirectoryBatch {
                    entries: vec![listed_file("partial.txt")],
                    end: None,
                },
                DirectoryBatch {
                    entries: vec![listed_file("extra.txt")],
                    end: Some(Err(LookupError::new(
                        LookupErrorKind::Other,
                        "second page failed",
                    ))),
                },
            ]
            .into(),
            gate: None,
        })))
    });
    let mut h = directory_fixture(fs);
    h.update(Message::BreadcrumbClicked(Side::Left, "/paged".into()));
    assert_eq!(h.active_entry_names(), ["extra.txt", "partial.txt"]);
    assert_eq!(
        h.app.active_panel().error.as_deref(),
        Some("second page failed")
    );
    assert_eq!(
        h.app.active_panel().listing_status,
        ListingStatus::Incomplete
    );
    assert!(!h.app.active_panel().loading);
    h.update(Message::ReloadActive);
    assert_eq!(
        h.app.active_panel().error.as_deref(),
        Some("access expired")
    );
    assert_eq!(
        h.app.active_panel().listing_status,
        ListingStatus::Unavailable
    );
    assert!(h.active_entry_names().is_empty());
    assert!(!h.app.active_panel().loading);
}

#[test]
fn large_directory_uses_listing_metadata_without_per_entry_lookups() {
    let mut h = directory_fixture(sought_fs::MockFs::new(false));
    for n in 0..10_000 {
        h.fs.add_file(format!("/paged/{n:05}.txt"), b"file");
    }
    h.update(Message::BreadcrumbClicked(Side::Left, "/paged".into()));
    assert_eq!(h.app.active_panel().entry_count(), 10_001);
    h.update(Message::SortColumnClicked(
        Side::Left,
        sought_fs::SortKey::Name,
    ));
    assert_eq!(
        h.app.active_panel().entry(1).unwrap().display_file_name(),
        "09999.txt"
    );
    assert_eq!(h.fs.metadata_lookup_count(), 0);
}

#[test]
fn escape_keeps_the_first_page_and_discards_a_buffered_completion() {
    use sought_fs::{DirectoryBatch, MockFs};
    use sought_ui::app::ListingStatus;
    use std::path::Path;

    let fs = MockFs::new(false).with_directory_cursor(|path, _| {
        (path == Path::new("/paged")).then(|| {
            let cursor: Box<dyn sought_fs::DirectoryCursor> = Box::new(ScriptedDirectory {
                pages: [
                    DirectoryBatch {
                        entries: vec![listed_file("first.txt")],
                        end: None,
                    },
                    DirectoryBatch {
                        entries: vec![listed_file("second.txt")],
                        end: Some(Ok(())),
                    },
                ]
                .into(),
                gate: None,
            });
            Ok(cursor)
        })
    });
    let mut h = directory_fixture(fs);
    let load = h
        .app
        .update(Message::BreadcrumbClicked(Side::Left, "/paged".into()));
    let first = directory_page_message(load);
    let next = h.app.update(first);
    let buffered_completion = directory_page_message(next);

    h.press_named(iced::keyboard::key::Named::Escape);
    h.update(buffered_completion);
    assert_eq!(h.active_entry_names(), ["first.txt"]);
    assert_eq!(
        h.app.active_panel().listing_status,
        ListingStatus::Incomplete
    );
    assert!(!h.app.active_panel().loading);
}

#[test]
fn watch_restart_preserves_navigation_into_the_other_panels_directory() {
    use sought_fs::DirWatchEvent;
    use sought_ui::app::{WATCH_CREATE_DEBOUNCE, WATCH_EVENT_DEBOUNCE};
    use std::path::Path;
    use std::time::Instant;

    let mut h = directory_fixture(sought_fs::MockFs::new(false));
    h.fs.add_file("/other/old.txt", b"old");
    let now = Instant::now() + WATCH_CREATE_DEBOUNCE;
    let watches = h.app.flush_watches_at(now);
    h.run_task(watches);
    let load = h
        .app
        .update(Message::BreadcrumbClicked(Side::Left, "/other".into()));
    let old_page = directory_page_message(load);
    assert_eq!(h.app.active_panel().cwd, Path::new("/start"));

    h.fs.add_file("/other/new.txt", b"new");
    h.fs.emit_directory_watch_event(Path::new("/other"), DirWatchEvent::Rescan);
    h.app.drain_watch_notifications_for_test(now);
    h.update(old_page);
    assert_eq!(h.app.active_panel().cwd, Path::new("/start"));

    let refresh = h.app.flush_watches_at(now + WATCH_EVENT_DEBOUNCE);
    h.run_task(refresh);
    assert_eq!(h.app.active_panel().cwd, Path::new("/other"));
    assert_eq!(h.active_entry_names(), ["..", "new.txt", "old.txt"]);
}

#[test]
fn watch_restart_preserves_post_create_selection_and_clears_the_previous_error() {
    use sought_fs::DirWatchEvent;
    use sought_ui::app::{WATCH_CREATE_DEBOUNCE, WATCH_EVENT_DEBOUNCE};
    use std::path::Path;
    use std::time::Instant;

    let mut h = directory_fixture(sought_fs::MockFs::new(false));
    let now = Instant::now() + WATCH_CREATE_DEBOUNCE;
    let watches = h.app.flush_watches_at(now);
    h.run_task(watches);
    let tab_id = h.app.active_panel().id;
    let origin = sought_ui::app::FsRef(h.app.active_panel().fs.clone());
    let finished = |result| Message::CreateDirFinished {
        origin: origin.clone(),
        elevated: false,
        side: Side::Left,
        tab_id,
        target: Path::new("/start/new").to_path_buf(),
        name: "new".into(),
        result,
    };
    h.update(finished(Err("previous error".into())));
    h.fs.add_dir("/start/new");
    let reload = h.app.update(finished(Ok(())));
    let old_page = directory_page_message(reload);
    h.fs.emit_directory_watch_event(Path::new("/start"), DirWatchEvent::Rescan);
    h.app.drain_watch_notifications_for_test(now);
    h.update(old_page);

    // Turning off watching drops the watcher but still resumes the user's request.
    h.update(Message::SetAutoRefresh(false));
    let refresh = h.app.flush_watches_at(now + WATCH_EVENT_DEBOUNCE);
    h.run_task(refresh);
    assert_eq!(h.app.active_panel().cursor_entry().unwrap().name, "new");
    assert!(h.app.active_panel().error.is_none());
}

#[test]
fn failed_later_refresh_page_keeps_the_complete_snapshot() {
    use sought_fs::{DirectoryBatch, LookupError, LookupErrorKind, MockFs};
    use sought_ui::app::ListingStatus;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let attempts = AtomicUsize::new(0);
    let fs = MockFs::new(false).with_directory_cursor(move |path, _| {
        if path != Path::new("/paged") || attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            return None;
        }
        Some(Ok(Box::new(ScriptedDirectory {
            pages: [
                DirectoryBatch {
                    entries: vec![listed_file("replacement.txt")],
                    end: None,
                },
                DirectoryBatch {
                    entries: vec![],
                    end: Some(Err(LookupError::new(LookupErrorKind::Offline, "offline"))),
                },
            ]
            .into(),
            gate: None,
        })))
    });
    let mut h = directory_fixture(fs);
    h.fs.add_file("/paged/original.txt", b"original");
    h.update(Message::BreadcrumbClicked(Side::Left, "/paged".into()));
    let reload = h.app.update(Message::ReloadActive);
    let page = directory_page_message(reload);
    assert!(matches!(&page, Message::DirectoryPage { update, .. } if update.listing.is_none()));
    let next = h.app.update(page);
    assert_eq!(h.active_entry_names(), ["..", "original.txt"]);
    h.run_task(next);
    assert_eq!(h.active_entry_names(), ["..", "original.txt"]);
    assert_eq!(h.app.active_panel().listing_status, ListingStatus::Stale);
    assert_eq!(h.app.active_panel().error.as_deref(), Some("offline"));
}

#[test]
fn denial_after_a_visible_first_page_clears_protected_rows() {
    use sought_fs::{DirectoryBatch, LookupError, LookupErrorKind, MockFs};
    use sought_ui::app::ListingStatus;
    use std::path::Path;

    let fs = MockFs::new(false).with_directory_cursor(|path, _| {
        (path == Path::new("/paged")).then(|| {
            let cursor: Box<dyn sought_fs::DirectoryCursor> = Box::new(ScriptedDirectory {
                pages: [
                    DirectoryBatch {
                        entries: vec![listed_file("protected.txt")],
                        end: None,
                    },
                    DirectoryBatch {
                        entries: vec![],
                        end: Some(Err(LookupError::new(
                            LookupErrorKind::PermissionDenied,
                            "access expired",
                        ))),
                    },
                ]
                .into(),
                gate: None,
            });
            Ok(cursor)
        })
    });
    let mut h = directory_fixture(fs);
    let load = h
        .app
        .update(Message::BreadcrumbClicked(Side::Left, "/paged".into()));
    let next = h.app.update(directory_page_message(load));
    assert_eq!(h.active_entry_names(), ["protected.txt"]);
    h.run_task(next);
    assert!(h.active_entry_names().is_empty());
    assert_eq!(
        h.app.active_panel().listing_status,
        ListingStatus::Unavailable
    );
    assert_eq!(
        h.app.active_panel().error.as_deref(),
        Some("access expired")
    );
    assert!(!h.app.active_panel().loading);
}
