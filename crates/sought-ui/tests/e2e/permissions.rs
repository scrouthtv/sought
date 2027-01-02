use crate::common::{build_fixture_fs, primary_mod, TestHarness};
use sought_config::{MemoryConfigStore, MemorySessionStore};
use sought_fs::FileSystem;
use sought_ui::app::{Dialog, Message, Side};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn create_dir_permission_denied_prompts_and_elevates() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/locked");
    fs.deny_write("/locked");

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/locked"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::default(),
        MemorySessionStore::default(),
    );

    h.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::F7),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::F7),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    assert!(matches!(h.app.dialog(), Some((_, Dialog::CreateDir { .. }))));

    h.update(Message::DialogInputChanged("newdir".to_string()));
    h.update(Message::DialogConfirm);

    assert!(
        matches!(h.app.dialog(), Some((_, Dialog::ElevationConfirm { title, .. })) if title.contains("create folder")),
        "expected ElevationConfirm dialog, got {:?}",
        h.app.dialog()
    );
    assert!(!fs.exists(Path::new("/locked/newdir")));

    // Confirm elevation -> helper creates the folder and session becomes active.
    h.update(Message::DialogConfirm);
    assert!(fs.exists(Path::new("/locked/newdir")));
    assert!(h.app.elevation.is_active());

    // Dropping privileges clears active status.
    h.update(Message::DropElevatedPrivileges);
    assert!(!h.app.elevation.is_active());
}

#[test]
fn restricted_dir_browse_grants_tab_scoped_read_and_drop_revokes() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/root");
    fs.add_dir("/root/sub");
    fs.add_dir("/unrelated-private");
    fs.deny_read("/unrelated-private");
    fs.add_file("/root/sub/notes.txt", b"secret".as_slice());
    fs.deny_read("/root");
    fs.deny_read("/root/sub");

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::default(),
        MemorySessionStore::default(),
    );

    h.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/root")));
    assert!(
        matches!(h.app.dialog(), Some((_, Dialog::ElevationConfirm { title, .. })) if title.contains("open folder")),
        "expected ElevationConfirm for /root"
    );

    // Accept elevation -> /root loads and tab receives elevated read grant for /root subtree.
    h.update(Message::DialogConfirm);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/root"));
    assert!(
        h.app
            .active_panel()
            .has_elevated_read_for(Path::new("/root/sub"))
    );
    assert!(h.app.elevation.is_active());

    let index = h.cursor_index_of(Side::Left, "sub");
    h.update(Message::RowClicked(Side::Left, index));
    h.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Enter),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    assert!(h.app.dialog().is_none());
    assert_eq!(h.app.active_panel().cwd, Path::new("/root/sub"));
    assert!(h.active_entry_names().iter().any(|name| name == "notes.txt"));
    h.update(Message::ReloadActive);
    assert!(h.app.dialog().is_none());
    assert!(h.active_entry_names().iter().any(|name| name == "notes.txt"));

    h.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/unrelated-private")));
    assert!(matches!(h.app.dialog(), Some((_, Dialog::ElevationConfirm { .. }))));
    h.update(Message::DialogCancel);
    assert_eq!(h.app.active_panel().cwd, Path::new("/root/sub"));

    // Drop privileges revokes tab-scoped read grants across all tabs.
    h.update(Message::DropElevatedPrivileges);
    assert!(!h.app.elevation.is_active());
    assert!(
        !h.app
            .active_panel()
            .has_elevated_read_for(Path::new("/root/sub"))
    );
}

#[test]
fn properties_chmod_permission_denied_prompts_and_elevates() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_file("/etc/app.conf", b"key=val".as_slice());
    fs.set_mock_mode("/etc/app.conf", 0o600);
    fs.set_mock_owner("/etc/app.conf", "root", "root");
    fs.deny_chmod("/etc/app.conf");

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/etc"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::default(),
        MemorySessionStore::default(),
    );

    // Right-click app.conf (row 1 after `..`) and open Properties.
    let idx = h.cursor_index_of(Side::Left, "app.conf");
    h.open_context_menu_on(Side::Left, idx);
    h.update(Message::ContextProperties);
    assert_eq!(
        h.app.elevation.properties_meta.owner,
        Some(("root".to_string(), "root".to_string()))
    );
    assert_eq!(h.app.elevation.properties_meta.mode, Some(0o600));

    // Toggle Other Read (0o004) -> 0o604 and Apply.
    h.update(Message::PropertiesModeBitToggled(0o004));
    assert_eq!(h.app.elevation.properties_meta.mode, Some(0o604));
    h.update(Message::ApplyPropertiesPermissions);

    // Denied -> opens ElevationConfirm dialog.
    assert!(matches!(
        h.app.dialog(),
        Some((_, Dialog::ElevationConfirm { title, .. })) if title.contains("permissions")
    ));
    assert_eq!(fs.get_mode(Path::new("/etc/app.conf")), Some(0o600));

    // Confirm -> elevated helper applies chmod 0o604.
    h.update(Message::DialogConfirm);
    assert_eq!(fs.get_mode(Path::new("/etc/app.conf")), Some(0o604));
}

type AuthResult = Result<Arc<dyn FileSystem>, sought_elevate::ElevationError>;

/// Controllable mock `ElevationManager` that pauses each `ensure_elevated_fs` call
/// until the test explicitly releases it, enabling deterministic late-completion tests.
struct ControllableElevationManager {
    elevated_fs: Arc<dyn FileSystem>,
    started_tx: std::sync::Mutex<std::sync::mpsc::Sender<()>>,
    release_rx: std::sync::Mutex<std::collections::VecDeque<std::sync::mpsc::Receiver<AuthResult>>>,
    active: std::sync::Mutex<bool>,
}

impl ControllableElevationManager {
    fn new(
        elevated_fs: Arc<dyn FileSystem>,
    ) -> (Arc<Self>, std::sync::mpsc::Receiver<()>) {
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let mgr = Arc::new(Self {
            elevated_fs,
            started_tx: std::sync::Mutex::new(started_tx),
            release_rx: std::sync::Mutex::new(std::collections::VecDeque::new()),
            active: std::sync::Mutex::new(false),
        });
        (mgr, started_rx)
    }

    fn queue_gate(
        &self,
    ) -> std::sync::mpsc::Sender<Result<Arc<dyn FileSystem>, sought_elevate::ElevationError>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.release_rx.lock().unwrap().push_back(rx);
        tx
    }

    fn elevated_fs(&self) -> Arc<dyn FileSystem> {
        Arc::clone(&self.elevated_fs)
    }
}

impl sought_elevate::ElevationManager for ControllableElevationManager {
    fn ensure_elevated_fs(
        &self,
        _idle_timeout: std::time::Duration,
    ) -> Result<Arc<dyn FileSystem>, sought_elevate::ElevationError> {
        let rx = self
            .release_rx
            .lock()
            .unwrap()
            .pop_front()
            .expect("test must call queue_gate before ensure_elevated_fs");
        let _ = self.started_tx.lock().unwrap().send(());
        let res = rx.recv().expect("gate sender dropped");
        if res.is_ok() {
            *self.active.lock().unwrap() = true;
        }
        res
    }

    fn active_elevated_fs(&self) -> Option<Arc<dyn FileSystem>> {
        self.active
            .lock()
            .unwrap()
            .then(|| Arc::clone(&self.elevated_fs))
    }

    fn status(&self) -> sought_elevate::ElevationStatus {
        sought_elevate::ElevationStatus {
            active: *self.active.lock().unwrap(),
            idle_remaining: None,
        }
    }

    fn drop_privileges(&self) {
        *self.active.lock().unwrap() = false;
    }
}

fn spawn_task_messages(task: iced::Task<Message>) -> std::sync::mpsc::Receiver<Message> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use iced::futures::StreamExt;
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        iced::futures::executor::block_on(async move {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(msg) = action {
                    let _ = tx.send(msg);
                }
            }
        });
    });
    rx
}

fn build_controllable_app(
    fs: Arc<sought_fs::MockFs>,
    left_start: PathBuf,
    right_start: PathBuf,
) -> (
    sought_ui::app::Sought,
    Arc<ControllableElevationManager>,
    std::sync::mpsc::Receiver<()>,
) {
    let (elev_mgr, started_rx) = ControllableElevationManager::new(fs.bypass_permissions_clone());
    let fs_dyn: Arc<dyn FileSystem> = Arc::clone(&fs) as Arc<dyn FileSystem>;
    let (mut app, init_task) = sought_ui::app::Sought::with_deps(sought_ui::app::AppDeps {
        mounts: Arc::new(sought_fs::mounts::MountRegistry::new(Arc::clone(&fs_dyn))),
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start,
        right_start,
        config_store: Arc::new(MemoryConfigStore::default()),
        session_store: Arc::new(MemorySessionStore::default()),
        launcher: Arc::new(sought_ui::launcher::MockLauncher::new()),
        dnd: Arc::new(sought_ui::dnd::NoopDndPlatform),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(sought_clipboard::MockClipboard::new()),
        drive_manager: Arc::new(sought_drives::MockDriveManager::new(Vec::new())),
        elevation_manager: Arc::clone(&elev_mgr) as Arc<dyn sought_elevate::ElevationManager>,
        palette: sought_theme::AppPalette::default_dark(),
        icons: sought_ui::icons::IconSet::embedded(true),
        window_size: iced::Size::new(1024.0, 720.0),
    });
    let init_rx = spawn_task_messages(init_task);
    while let Ok(msg) = init_rx.recv() {
        let _ = app.update(msg);
    }
    (app, elev_mgr, started_rx)
}

fn wait_for_active_op_prompt(
    app: &mut sought_ui::app::Sought,
) -> sought_fs::PermissionPrompt {
    for _ in 0..200 {
        let _ = app.update(Message::PollActiveOp);
        if let Some(prompt) = app.active_op_permission_prompt() {
            return prompt.clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out waiting for active op permission prompt");
}

#[test]
fn late_elevation_auth_after_skip_does_not_apply_to_next_prompt() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/protected");
    fs.add_file("/protected/a.txt", b"aaa".as_slice());
    fs.add_file("/protected/b.txt", b"bbb".as_slice());
    fs.deny_delete("/protected/a.txt");
    fs.deny_delete("/protected/b.txt");

    let (mut app, mgr, started_rx) =
        build_controllable_app(Arc::clone(&fs), PathBuf::from("/protected"), PathBuf::from("/"));

    // Select both a.txt and b.txt and start Delete via F8 -> DialogConfirm.
    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Character("a".into()),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyA),
        iced::keyboard::Location::Standard,
        primary_mod(),
    ));
    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Delete),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Delete),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    assert!(matches!(app.dialog(), Some((_, Dialog::Delete { .. }))));
    let _ = app.update(Message::DialogConfirm);

    let p1 = wait_for_active_op_prompt(&mut app);
    assert_eq!(p1.path, PathBuf::from("/protected/a.txt"));

    // Start OS auth for prompt #1 and wait until ensure_elevated_fs blocks.
    let gate1 = mgr.queue_gate();
    let auth1_task = app.update(Message::ResolvePermissionSingle);
    let auth1_rx = spawn_task_messages(auth1_task);
    started_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert!(app.elevation.is_authorizing());

    // User clicks Skip on prompt #1 while auth #1 is still in flight.
    let _ = app.update(Message::ResolvePermissionSkip);
    assert!(!app.elevation.is_authorizing());

    // Operation advances to prompt #2 on b.txt.
    let p2 = wait_for_active_op_prompt(&mut app);
    assert_eq!(p2.path, PathBuf::from("/protected/b.txt"));
    assert_ne!(p2.id, p1.id);

    // Release late auth #1 and deliver its ElevationAuthFinished message.
    gate1.send(Ok(mgr.elevated_fs())).unwrap();
    let auth1_msg = auth1_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let _ = app.update(auth1_msg);

    // Prompt #2 must still be waiting and b.txt must NOT have been deleted.
    assert_eq!(app.active_op_permission_prompt().map(|p| p.id), Some(p2.id));
    assert!(fs.exists(Path::new("/protected/a.txt")));
    assert!(fs.exists(Path::new("/protected/b.txt")));

    // Cleanly cancel the operation.
    let _ = app.update(Message::ResolvePermissionCancel);
}

#[test]
fn late_elevation_auth_after_cancel_is_ignored() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/protected");
    fs.add_file("/protected/a.txt", b"aaa".as_slice());
    fs.deny_delete("/protected/a.txt");

    let (mut app, mgr, started_rx) =
        build_controllable_app(Arc::clone(&fs), PathBuf::from("/protected"), PathBuf::from("/"));

    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Character("a".into()),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyA),
        iced::keyboard::Location::Standard,
        primary_mod(),
    ));
    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Delete),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Delete),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    let _ = app.update(Message::DialogConfirm);

    let p1 = wait_for_active_op_prompt(&mut app);
    assert_eq!(p1.path, PathBuf::from("/protected/a.txt"));

    let gate = mgr.queue_gate();
    let auth_rx = spawn_task_messages(app.update(Message::ResolvePermissionSingle));
    started_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert!(app.elevation.is_authorizing());

    // Cancel while auth is in flight -> invalidates the in-flight request.
    let _ = app.update(Message::ResolvePermissionCancel);
    assert!(!app.elevation.is_authorizing());

    // Wait for op to finish cleanly.
    for _ in 0..200 {
        let _ = app.update(Message::PollActiveOp);
        if app.active_op_window().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // Late completion arrives and must be ignored without deleting a.txt.
    gate.send(Ok(mgr.elevated_fs())).unwrap();
    let auth_msg = auth_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let _ = app.update(auth_msg);

    assert!(fs.exists(Path::new("/protected/a.txt")));
}

#[test]
fn late_elevation_auth_after_drop_does_not_execute_stale_request() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/locked");
    fs.deny_write("/locked");

    let (mut app, mgr, started_rx) =
        build_controllable_app(Arc::clone(&fs), PathBuf::from("/locked"), PathBuf::from("/"));

    // Trigger CreateDir -> ElevationConfirm dialog.
    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::F7),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::F7),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    let _ = app.update(Message::DialogInputChanged("stale".to_string()));
    let create_task = app.update(Message::DialogConfirm);
    let create_rx = spawn_task_messages(create_task);
    let denied_msg = create_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let _ = app.update(denied_msg);
    assert!(matches!(app.dialog(), Some((_, Dialog::ElevationConfirm { .. }))));

    // Confirm elevation (blocks in mock ensure_elevated_fs).
    let gate = mgr.queue_gate();
    let auth_task = app.update(Message::DialogConfirm);
    let auth_rx = spawn_task_messages(auth_task);
    started_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert!(app.elevation.is_authorizing());

    // User drops elevated privileges while auth is in flight.
    let drop_task = app.update(Message::DropElevatedPrivileges);
    let drop_rx = spawn_task_messages(drop_task);
    while let Ok(msg) = drop_rx.recv() {
        let _ = app.update(msg);
    }
    assert!(!app.elevation.is_authorizing());

    // Release late auth and deliver it -> must be ignored.
    gate.send(Ok(mgr.elevated_fs())).unwrap();
    let auth_msg = auth_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let follow_up = app.update(auth_msg);
    let follow_rx = spawn_task_messages(follow_up);
    while let Ok(msg) = follow_rx.recv() {
        let _ = app.update(msg);
    }

    assert!(!fs.exists(Path::new("/locked/stale")));
}

#[test]
fn late_elevation_auth_does_not_hijack_newer_pending_dialog() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/locked");
    fs.deny_write("/locked");

    let (mut app, mgr, started_rx) =
        build_controllable_app(Arc::clone(&fs), PathBuf::from("/locked"), PathBuf::from("/"));

    // Prompt #1: CreateDir "first".
    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::F7),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::F7),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    let _ = app.update(Message::DialogInputChanged("first".to_string()));
    let rx1 = spawn_task_messages(app.update(Message::DialogConfirm));
    let _ = app.update(rx1.recv_timeout(std::time::Duration::from_secs(2)).unwrap());

    let gate1 = mgr.queue_gate();
    let auth1_rx = spawn_task_messages(app.update(Message::DialogConfirm));
    started_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();

    // Prompt #2: CreateDir "second" opens while auth #1 is still in flight.
    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::F7),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::F7),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    let _ = app.update(Message::DialogInputChanged("second".to_string()));
    let rx2 = spawn_task_messages(app.update(Message::DialogConfirm));
    let _ = app.update(rx2.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
    assert!(matches!(app.dialog(), Some((_, Dialog::ElevationConfirm { .. }))));

    // Auth #1 completes -> creates ONLY "first", leaving "second" dialog untouched!
    gate1.send(Ok(mgr.elevated_fs())).unwrap();
    let auth1_msg = auth1_rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    let follow1_rx = spawn_task_messages(app.update(auth1_msg));
    while let Ok(msg) = follow1_rx.recv() {
        let _ = app.update(msg);
    }

    assert!(fs.exists(Path::new("/locked/first")));
    assert!(!fs.exists(Path::new("/locked/second")));
    assert!(matches!(app.dialog(), Some((_, Dialog::ElevationConfirm { .. }))));
}

#[test]
fn f3_preview_honors_existing_elevated_read_grant_when_entry_accessible() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/root");
    fs.add_file("/root/secret.txt", b"secret-contents".as_slice());
    fs.deny_read("/root");
    fs.deny_read("/root/secret.txt");

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::default(),
        MemorySessionStore::default(),
    );

    // Browse /root and confirm elevation so the tab holds an elevated read grant.
    h.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/root")));
    assert!(matches!(
        h.app.dialog(),
        Some((_, Dialog::ElevationConfirm { title, .. })) if title.contains("open folder")
    ));
    h.update(Message::DialogConfirm);
    assert!(h.app.elevation.is_active());
    assert!(h.app.active_panel().has_elevated_read_for(Path::new("/root/secret.txt")));

    // Move cursor to secret.txt (listed with accessible == true under the elevated listing)
    // and press F3 -> must honor the existing grant without prompting again.
    let idx = h.cursor_index_of(Side::Left, "secret.txt");
    h.update(Message::RowClicked(Side::Left, idx));
    assert!(h.app.active_panel().cursor_entry().unwrap().accessible);
    h.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::F3),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::F3),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));

    assert!(h.app.dialog().is_none(), "should not re-prompt for F3 in authorized tab");
    assert_eq!(h.app.preview.windows.len(), 1);
}

#[test]
fn f3_preview_prompts_on_actual_read_denial_even_when_entry_accessible() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/dir");
    fs.add_file("/dir/note.txt", b"hello".as_slice());

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/dir"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::default(),
        MemorySessionStore::default(),
    );

    let idx = h.cursor_index_of(Side::Left, "note.txt");
    h.update(Message::RowClicked(Side::Left, idx));
    assert!(h.app.active_panel().cursor_entry().unwrap().accessible);

    // Deny read after listing so entry.accessible is stale (true).
    fs.deny_read("/dir/note.txt");

    h.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::F3),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::F3),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));

    assert!(
        matches!(
            h.app.dialog(),
            Some((_, Dialog::ElevationConfirm { title, .. })) if title.contains("preview file")
        ),
        "expected ElevationConfirm for actual OpenRead denial, got {:?}",
        h.app.dialog()
    );
    assert!(h.app.preview.windows.is_empty());

    // Confirming elevation opens the preview window.
    h.update(Message::DialogConfirm);
    assert_eq!(h.app.preview.windows.len(), 1);
}

/// Counting `ElevationManager` to assert `status()` is not polled synchronously by ticks
/// and `active_elevated_fs()` is looked up at most once per action.
struct CountingElevationManager {
    elevated_fs: Arc<dyn FileSystem>,
    active: std::sync::atomic::AtomicBool,
    refresh_calls: std::sync::atomic::AtomicUsize,
    active_fs_lookups: std::sync::atomic::AtomicUsize,
}

impl CountingElevationManager {
    fn new(elevated_fs: Arc<dyn FileSystem>) -> Self {
        Self {
            elevated_fs,
            active: std::sync::atomic::AtomicBool::new(true),
            refresh_calls: std::sync::atomic::AtomicUsize::new(0),
            active_fs_lookups: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl sought_elevate::ElevationManager for CountingElevationManager {
    fn ensure_elevated_fs(
        &self,
        _idle_timeout: std::time::Duration,
    ) -> Result<Arc<dyn FileSystem>, sought_elevate::ElevationError> {
        self.active.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(Arc::clone(&self.elevated_fs))
    }

    fn active_elevated_fs(&self) -> Option<Arc<dyn FileSystem>> {
        self.active_fs_lookups
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.active
            .load(std::sync::atomic::Ordering::SeqCst)
            .then(|| Arc::clone(&self.elevated_fs))
    }

    fn status(&self) -> sought_elevate::ElevationStatus {
        sought_elevate::ElevationStatus {
            active: self.active.load(std::sync::atomic::Ordering::SeqCst),
            idle_remaining: Some(std::time::Duration::from_secs(60)),
        }
    }

    fn refresh_status(&self) -> sought_elevate::ElevationStatus {
        self.refresh_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let active = self.active.load(std::sync::atomic::Ordering::SeqCst);
        sought_elevate::ElevationStatus {
            active,
            idle_remaining: active.then_some(std::time::Duration::from_secs(59)),
        }
    }

    fn drop_privileges(&self) {
        self.active.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[test]
fn elevation_status_tick_refreshes_async_and_revokes_grants() {
    let fs = Arc::new(sought_fs::MockFs::new(true).with_local_paths(true));
    fs.add_dir("/secret");
    fs.add_file("/secret/file.txt", b"data".as_slice());
    fs.deny_read("/secret");
    let mgr = Arc::new(CountingElevationManager::new(fs.bypass_permissions_clone()));
    let fs_dyn: Arc<dyn FileSystem> = Arc::clone(&fs) as Arc<dyn FileSystem>;
    let (mut app, init_task) = sought_ui::app::Sought::with_deps(sought_ui::app::AppDeps {
        mounts: Arc::new(sought_fs::mounts::MountRegistry::new(Arc::clone(&fs_dyn))),
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/"),
        right_start: PathBuf::from("/"),
        config_store: Arc::new(MemoryConfigStore::default()),
        session_store: Arc::new(MemorySessionStore::default()),
        launcher: Arc::new(sought_ui::launcher::MockLauncher::new()),
        dnd: Arc::new(sought_ui::dnd::NoopDndPlatform),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(sought_clipboard::MockClipboard::new()),
        drive_manager: Arc::new(sought_drives::MockDriveManager::new(Vec::new())),
        elevation_manager: Arc::clone(&mgr) as Arc<dyn sought_elevate::ElevationManager>,
        palette: sought_theme::AppPalette::default_dark(),
        icons: sought_ui::icons::IconSet::embedded(true),
        window_size: iced::Size::new(1024.0, 720.0),
    });
    let init_rx = spawn_task_messages(init_task);
    while let Ok(msg) = init_rx.recv() {
        let _ = app.update(msg);
    }

    // Browse denied /secret and accept elevation so the tab receives an elevated read grant.
    let browse_rx = spawn_task_messages(
        app.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/secret"))),
    );
    while let Ok(msg) = browse_rx.recv() {
        let _ = app.update(msg);
    }
    let confirm_rx = spawn_task_messages(app.update(Message::DialogConfirm));
    while let Ok(msg) = confirm_rx.recv() {
        let follow_rx = spawn_task_messages(app.update(msg));
        while let Ok(fmsg) = follow_rx.recv() {
            let _ = app.update(fmsg);
        }
    }
    assert!(app.elevation.is_active());
    assert!(app
        .active_panel()
        .has_elevated_read_for(Path::new("/secret/file.txt")));

    // Tick schedules background refresh without mutating status synchronously.
    mgr.active.store(false, std::sync::atomic::Ordering::SeqCst);
    let rx = spawn_task_messages(app.update(Message::ElevationStatusTick));
    assert!(app.elevation.is_active(), "tick must not block synchronously");
    let refreshed_msg = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert!(matches!(refreshed_msg, Message::ElevationStatusRefreshed(_, _)));
    assert_eq!(mgr.refresh_calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    let _ = app.update(refreshed_msg);
    assert!(!app.elevation.is_active());
    assert!(
        !app.active_panel()
            .has_elevated_read_for(Path::new("/secret/file.txt")),
        "losing active session must revoke tab-scoped elevated read grants"
    );

    // Reloading uses at most one active_elevated_fs() lookup per action (and zero without grant).
    let before = mgr
        .active_fs_lookups
        .load(std::sync::atomic::Ordering::SeqCst);
    let _ = app.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/")));
    let after = mgr
        .active_fs_lookups
        .load(std::sync::atomic::Ordering::SeqCst);
    assert!(after - before <= 1);
}

#[test]
fn f3_inaccessible_file_prompts_after_the_byte_source_open_fails() {
    let fs = Arc::new(sought_fs::MockFs::new(true).with_local_paths(true));
    fs.add_file("/dir/locked.txt", b"secret".as_slice());
    fs.deny_read("/dir/locked.txt");

    let (mut app, _mgr, _rx) =
        build_controllable_app(Arc::clone(&fs), PathBuf::from("/dir"), PathBuf::from("/dir"));
    let _ = app.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowDown),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::ArrowDown),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));

    let rx = spawn_task_messages(app.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::F3),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::F3),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    )));
    // Dialog is NOT opened synchronously before the background diagnostic completes.
    assert!(app.dialog().is_none());

    let msg = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert!(matches!(
        msg,
        Message::PreviewWindow(_, sought_preview::PreviewMessage::SniffReady {
            result: Err(ref err),
            ..
        }) if err.kind == sought_fs::LookupErrorKind::PermissionDenied
    ));
    let _ = app.update(msg);
    assert!(matches!(
        app.dialog(),
        Some((_, Dialog::ElevationConfirm { title, .. })) if title.contains("preview")
    ));
}

#[test]
fn properties_window_handles_captured_escape_while_octal_input_focused() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_file("/etc/app.conf", b"key=val".as_slice());
    fs.set_mock_mode("/etc/app.conf", 0o600);

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/etc"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::default(),
        MemorySessionStore::default(),
    );

    assert!(!h.app.listens_for_captured_escape());

    // Open Properties on app.conf and simulate editing/focusing the octal text_input.
    let idx = h.cursor_index_of(Side::Left, "app.conf");
    h.open_context_menu_on(Side::Left, idx);
    h.update(Message::ContextProperties);
    assert!(h.app.windows.properties_window().is_some());
    assert!(h.app.listens_for_captured_escape());

    let prop_win = h.app.windows.properties_window().unwrap().0;
    h.update(Message::PropertiesOctalChanged("0644".to_string()));
    assert_eq!(h.app.elevation.properties_meta.octal_input, "0644");

    // Verify a captured Escape event (as emitted when text_input consumes the first Escape)
    // is routed to Close via Message::KeyPressed and dismisses Properties cleanly.
    let mut sim = iced_test::Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(480.0, 390.0),
        h.app.view(prop_win),
    );
    let _ = sim.click("0644");
    drop(sim);
    h.update(Message::KeyPressed(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
        iced::keyboard::Location::Standard,
        iced::keyboard::Modifiers::empty(),
    ));
    assert!(h.app.windows.properties_window().is_none());
    assert!(!h.app.listens_for_captured_escape());
}

#[test]
fn one_shot_browse_dir_listing_survives_status_refresh_completion() {
    struct OneShotStatusManager {
        elevated_fs: Arc<dyn FileSystem>,
        status: std::sync::Mutex<sought_elevate::ElevationStatus>,
        refreshes: std::sync::Mutex<std::collections::VecDeque<sought_elevate::ElevationStatus>>,
    }

    impl sought_elevate::ElevationManager for OneShotStatusManager {
        fn ensure_elevated_fs(
            &self,
            _idle_timeout: std::time::Duration,
        ) -> Result<Arc<dyn FileSystem>, sought_elevate::ElevationError> {
            *self.status.lock().unwrap() = sought_elevate::ElevationStatus {
                active: true,
                idle_remaining: None,
            };
            Ok(Arc::clone(&self.elevated_fs))
        }

        fn active_elevated_fs(&self) -> Option<Arc<dyn FileSystem>> {
            None
        }

        fn status(&self) -> sought_elevate::ElevationStatus {
            *self.status.lock().unwrap()
        }

        fn refresh_status(&self) -> sought_elevate::ElevationStatus {
            if let Some(next) = self.refreshes.lock().unwrap().pop_front() {
                *self.status.lock().unwrap() = next;
            }
            self.status()
        }

        fn drop_privileges(&self) {
            *self.status.lock().unwrap() = sought_elevate::ElevationStatus::default();
        }
    }

    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/root");
    fs.add_file("/root/secret.txt", b"top-secret".as_slice());
    fs.deny_read("/root");

    let mut cfg = sought_config::Config::default();
    cfg.elevation.idle_timeout_secs = 0;
    let config_store = MemoryConfigStore::default();
    sought_config::ConfigStore::save(&config_store, &cfg).unwrap();

    let elevated_fs: Arc<dyn FileSystem> = fs.bypass_permissions_clone();
    let mgr = Arc::new(OneShotStatusManager {
        elevated_fs,
        status: std::sync::Mutex::new(sought_elevate::ElevationStatus::default()),
        refreshes: std::sync::Mutex::new(std::collections::VecDeque::from([
            sought_elevate::ElevationStatus { active: true, idle_remaining: None },
            sought_elevate::ElevationStatus { active: false, idle_remaining: None },
        ])),
    });

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/"),
        PathBuf::from("/home/alex/Documents"),
        config_store,
        MemorySessionStore::default(),
    );
    h.app.elevation.manager = mgr;

    // Navigate into /root -> permission denied -> Dialog::ElevationConfirm
    h.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/root")));
    assert!(matches!(h.app.dialog(), Some((_, Dialog::ElevationConfirm { .. }))));

    // Confirm elevation (one-shot mode) -> /root loads and status is active (idle_remaining=None)
    h.update(Message::DialogConfirm);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/root"));
    assert!(h.active_entry_names().iter().any(|name| name == "secret.txt"));
    assert!(h.app.elevation.is_active());

    // Drive real ElevationStatusTick refreshes through the matching status_epoch:
    // active=true (idle_remaining=None) -> natural one-shot completion active=false.
    h.update(Message::ElevationStatusTick);
    assert!(h.app.elevation.is_active());
    h.update(Message::ElevationStatusTick);
    assert!(!h.app.elevation.is_active());

    // Listing must remain intact after one-shot completion.
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/root"));
    assert!(h.active_entry_names().iter().any(|name| name == "secret.txt"));
}

#[test]
fn background_reload_during_auth_does_not_drop_browse_dir() {
    let fs = Arc::new(build_fixture_fs().with_local_paths(true));
    fs.add_dir("/root");
    fs.add_file("/root/secret.txt", b"top-secret".as_slice());
    fs.deny_read("/root");

    let mut h = TestHarness::with_fs_and_stores(
        Arc::clone(&fs),
        PathBuf::from("/"),
        PathBuf::from("/home/alex/Documents"),
        MemoryConfigStore::default(),
        MemorySessionStore::default(),
    );

    h.update(Message::BreadcrumbClicked(Side::Left, PathBuf::from("/root")));
    assert!(matches!(h.app.dialog(), Some((_, Dialog::ElevationConfirm { .. }))));

    // Simulate a background directory reload (as triggered by FsWatchTick) while elevation is pending.
    h.update(Message::ReloadActive);

    // Confirming elevation must still open /root despite the reload bump to tab.generation.
    h.update(Message::DialogConfirm);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/root"));
    assert!(h.active_entry_names().iter().any(|name| name == "secret.txt"));
}
