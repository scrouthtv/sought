use iced::futures::StreamExt;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Location, Modifiers};
use iced::{window, Point, Settings, Size, Task};
use iced_test::simulator::Simulator;
use sought_clipboard::MockClipboard;
use sought_config::{Config, MemoryConfigStore, MemorySessionStore};
use sought_drives::{DriveId, DriveInfo, DriveKind, DriveState, DriveTarget, MockDriveManager};
use sought_fs::{FileSystem, MockFs, MockMeta};
use sought_theme::AppPalette;
use sought_ui::app::{AppDeps, Message, Side, Sought};
use sought_ui::dnd::{DndPlatform, NoopDndPlatform};
use sought_ui::icons::IconSet;
use sought_ui::launcher::{LaunchEvent, MockLauncher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

pub const TEST_WINDOW_SIZE: Size = Size::new(1280.0, 768.0);

/// Platform primary shortcut modifier (`Command` on macOS, `Ctrl` elsewhere).
pub fn primary_mod() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    }
}

/// Hermetic E2E test harness wrapping [`Sought`] with in-memory filesystem, config,
/// session, launcher, and embedded icons — never touching the host filesystem or spawning processes.
pub struct TestHarness {
    pub app: Sought,
    pub fs: Arc<MockFs>,
    pub config_store: MemoryConfigStore,
    pub session_store: MemorySessionStore,
    pub launcher: MockLauncher,
    pub clipboard: MockClipboard,
    pub drives: Arc<MockDriveManager>,
    pub window_size: Size,
}

impl TestHarness {
    pub fn new_with_fixture() -> Self {
        let fs = Arc::new(build_fixture_fs());
        Self::with_fs_and_stores(
            fs,
            PathBuf::from("/home/alex/projects/sought"),
            PathBuf::from("/home/alex/Documents"),
            MemoryConfigStore::new(),
            MemorySessionStore::new(),
        )
    }

    /// Fixture whose `MockFs` reports `local_path() == Some(path)` so launcher integration
    /// can be exercised hermetically with `MockLauncher`.
    pub fn new_with_local_mock_fixture() -> Self {
        let fs = Arc::new(build_fixture_fs().with_local_paths(true));
        Self::with_fs_and_stores(
            fs,
            PathBuf::from("/home/alex/projects/sought"),
            PathBuf::from("/home/alex/Documents"),
            MemoryConfigStore::new(),
            MemorySessionStore::new(),
        )
    }

    /// Fixture with `local_path() == Some(path)` and a custom `DndPlatform` for testing
    /// native-first drag-and-drop lifecycles hermetically.
    pub fn new_with_local_mock_and_dnd(dnd: Arc<dyn DndPlatform>) -> Self {
        let fs = Arc::new(build_fixture_fs().with_local_paths(true));
        Self::with_fs_stores_and_dnd(
            fs,
            PathBuf::from("/home/alex/projects/sought"),
            PathBuf::from("/home/alex/Documents"),
            MemoryConfigStore::new(),
            MemorySessionStore::new(),
            dnd,
        )
    }

    pub fn with_fs_and_stores(
        fs: Arc<MockFs>,
        left_start: PathBuf,
        right_start: PathBuf,
        config_store: MemoryConfigStore,
        session_store: MemorySessionStore,
    ) -> Self {
        Self::with_fs_stores_and_dnd(
            fs,
            left_start,
            right_start,
            config_store,
            session_store,
            Arc::new(NoopDndPlatform),
        )
    }

    pub fn with_fs_stores_and_dnd(
        fs: Arc<MockFs>,
        left_start: PathBuf,
        right_start: PathBuf,
        config_store: MemoryConfigStore,
        session_store: MemorySessionStore,
        dnd: Arc<dyn DndPlatform>,
    ) -> Self {
        let local: Arc<dyn FileSystem> = fs.clone();
        let mounts = Arc::new(sought_fs::mounts::MountRegistry::new(local));
        Self::with_registry(fs, left_start, right_start, config_store, session_store, dnd, mounts)
    }

    pub fn with_registry(
        fs: Arc<MockFs>,
        left_start: PathBuf,
        right_start: PathBuf,
        config_store: MemoryConfigStore,
        session_store: MemorySessionStore,
        dnd: Arc<dyn DndPlatform>,
        mounts: Arc<sought_fs::mounts::MountRegistry>,
    ) -> Self {
        let launcher = MockLauncher::new();
        let clipboard = MockClipboard::new();
        let drives = Arc::new(MockDriveManager::new(build_fixture_drives()));
        let fs_dyn: Arc<dyn FileSystem> = Arc::clone(&fs) as Arc<dyn FileSystem>;
        let (app, init_task) = Sought::with_deps(AppDeps {
            mounts,
            left_fs: Arc::clone(&fs_dyn),
            right_fs: fs_dyn,
            left_start,
            right_start,
            config_store: Arc::new(config_store.clone()),
            session_store: Arc::new(session_store.clone()),
            launcher: Arc::new(launcher.clone()),
            dnd,
            gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
            clipboard: Arc::new(clipboard.clone()),
            drive_manager: Arc::clone(&drives) as Arc<dyn sought_drives::DriveManager>,
            elevation_manager: Arc::new(sought_elevate::MockElevationManager::new(
                fs.bypass_permissions_clone(),
            )),
            palette: AppPalette::default_dark(),
            icons: IconSet::embedded(true),
            window_size: TEST_WINDOW_SIZE,
        });

        let mut harness = Self {
            app,
            fs,
            config_store,
            session_store,
            launcher,
            clipboard,
            drives,
            window_size: TEST_WINDOW_SIZE,
        };
        harness.run_task(init_task);
        harness
    }

    pub fn main_window(&self) -> window::Id {
        self.app.windows.main_window_id()
    }

    /// Execute any background `Task<Message>` outputs synchronously so E2E tests exercise
    /// the real async directory-load, MIME, persistence, and file-op message paths.
    pub fn run_task(&mut self, task: Task<Message>) {
        let mut queue = vec![task];
        while let Some(current) = queue.pop() {
            let Some(mut stream) = iced_runtime::task::into_stream(current) else {
                continue;
            };
            let messages: Vec<Message> = iced::futures::executor::block_on(async {
                let mut out = Vec::new();
                while let Some(action) = stream.next().await {
                    if let iced_runtime::Action::Output(msg) = action {
                        out.push(msg);
                    }
                }
                out
            });
            for msg in messages {
                let next = self.app.update(msg);
                queue.push(next);
            }
        }
    }

    pub fn update(&mut self, msg: Message) {
        let task = self.app.update(msg);
        self.run_task(task);
    }

    /// Build a headless `iced_test::Simulator` for `win_id`, run `interact`, and dispatch
    /// every resulting `Message` into `Sought::update`.
    pub fn interact_window<F>(&mut self, win_id: window::Id, size: Size, interact: F)
    where
        F: FnOnce(&mut Simulator<'_, Message>),
    {
        let messages: Vec<Message> = {
            let mut ui = Simulator::with_size(Settings::default(), size, self.app.view(win_id));
            interact(&mut ui);
            ui.into_messages().collect()
        };
        for msg in messages {
            self.update(msg);
        }
    }

    /// Click a visible widget matching `label` in the main window.
    pub fn click_main(&mut self, label: &str) {
        let win = self.main_window();
        let size = self.window_size;
        self.interact_window(win, size, |ui| {
            ui.click(label)
                .unwrap_or_else(|err| panic!("failed to click '{label}' in main window: {err:?}"));
        });
    }

    /// Move the mouse cursor over a visible widget matching `label` in the main window.
    pub fn hover_main(&mut self, label: &str) {
        let win = self.main_window();
        let size = self.window_size;
        self.interact_window(win, size, |ui| {
            let target = ui
                .find(label)
                .unwrap_or_else(|err| panic!("failed to find '{label}' in main window: {err:?}"));
            let center = target
                .visible_bounds()
                .unwrap_or_else(|| panic!("'{label}' has no visible bounds"))
                .center();
            ui.point_at(center);
            let _ = ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: center,
            })]);
        });
    }

    /// Click an arbitrary point in the main window.
    pub fn click_main_point(&mut self, position: iced::Point) {
        let win = self.main_window();
        let size = self.window_size;
        self.interact_window(win, size, |ui| {
            ui.point_at(position);
            let _ = ui.simulate([
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                    iced::mouse::Button::Left,
                )),
            ]);
        });
    }

    /// Click a visible widget matching `label` in a secondary window (dialog, options, about, etc.).
    pub fn click_window(&mut self, win_id: window::Id, size: Size, label: &str) {
        self.interact_window(win_id, size, |ui| {
            ui.click(label)
                .unwrap_or_else(|err| panic!("failed to click '{label}' in window: {err:?}"));
        });
    }

    /// Verify a window builds, lays out, and rasterizes cleanly in memory (zero disk writes).
    pub fn assert_window_renders(&self, win_id: window::Id, size: Size) {
        let mut ui = Simulator::with_size(Settings::default(), size, self.app.view(win_id));
        let theme = self.app.theme(win_id);
        ui.snapshot(&theme)
            .expect("headless snapshot should render without error");
    }

    /// Send a key press event matching `Sought::subscription()`.
    pub fn press_named(&mut self, named: Named) {
        self.press_key(
            Key::Named(named),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Location::Standard,
            Modifiers::empty(),
        );
    }

    pub fn press_named_with_mods(&mut self, named: Named, mods: Modifiers) {
        self.press_key(
            Key::Named(named),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Location::Standard,
            mods,
        );
    }

    pub fn press_char(&mut self, ch: &str) {
        self.press_char_with_mods(ch, Modifiers::empty());
    }

    pub fn press_char_with_mods(&mut self, ch: &str, mods: Modifiers) {
        self.press_key(
            Key::Character(ch.into()),
            Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            Location::Standard,
            mods,
        );
    }

    pub fn press_numpad_plus_ctrl(&mut self) {
        self.press_key(
            Key::Character("+".into()),
            Physical::Code(Code::NumpadAdd),
            Location::Numpad,
            primary_mod(),
        );
    }

    pub fn press_key(
        &mut self,
        key: Key,
        physical: Physical,
        location: Location,
        modifiers: Modifiers,
    ) {
        self.update(Message::KeyPressed(key, physical, location, modifiers));
    }

    /// Poll `Message::PollActiveOp` until the background `FileOperation` completes.
    pub fn wait_for_active_op(&mut self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while self.app.active_op_window().is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for background file operation to finish"
            );
            self.update(Message::PollActiveOp);
            if self.app.active_op_window().is_some() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Trigger a right-click hold long enough to open the floating context menu.
    pub fn open_context_menu_on(&mut self, side: Side, idx: usize) {
        self.update(Message::CursorMoved(Point::new(260.0, 220.0)));
        self.update(Message::RowRightClicked(side, idx));
        std::thread::sleep(Duration::from_millis(1020));
        self.update(Message::RightHoldTick);
    }

    pub fn active_entry_names(&self) -> Vec<String> {
        self.app
            .active_panel()
            .visible_entries()
            .map(|e| e.display_file_name())
            .collect()
    }

    pub fn saved_config(&self) -> Option<Config> {
        self.config_store.current()
    }

    pub fn launch_events(&self) -> Vec<LaunchEvent> {
        self.launcher.events()
    }

    pub fn cursor_index_of(&self, side: Side, name: &str) -> usize {
        let panel = match side {
            Side::Left => self.app.left_tabs().active_tab(),
            Side::Right => self.app.right_tabs().active_tab(),
        };
        panel
            .visible_entries()
            .position(|e| e.display_file_name() == name)
            .unwrap_or_else(|| panic!("entry '{name}' not found in {side:?} panel"))
    }

    pub fn fs_exists(&self, path: &str) -> bool {
        self.fs.exists(Path::new(path))
    }
}

/// Deterministic in-memory mock directory tree shared across E2E tests.
pub fn build_fixture_fs() -> MockFs {
    let fs = MockFs::new(true);
    let base = UNIX_EPOCH + Duration::from_secs(1_700_000_000);

    let meta = |date: &str, attr: &str, offset_secs: u64| MockMeta {
        date_text: date.to_string(),
        attr_text: attr.to_string(),
        modified: Some(base + Duration::from_secs(offset_secs)),
        is_symlink: false,
        is_executable: attr.contains('x'),
        ..MockMeta::default()
    };

    // Left workspace: /home/alex/projects/sought
    fs.add_dir_with_meta("/home/alex/projects/sought/.github", meta("3d ago", "drwxr-xr-x", 100));
    fs.add_dir_with_meta("/home/alex/projects/sought/crates", meta("1h ago", "drwxr-xr-x", 500));
    fs.add_dir_with_meta("/home/alex/projects/sought/docs", meta("2h ago", "drwxr-xr-x", 400));
    fs.add_file_with_meta(
        "/home/alex/projects/sought/crates/lib.rs",
        b"pub fn hello() {}\n".as_slice(),
        meta("1h ago", "-rw-r--r--", 510),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/docs/architecture.md",
        b"# Architecture\n".as_slice(),
        meta("2h ago", "-rw-r--r--", 410),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/Cargo.toml",
        b"[workspace]\nmembers = []\n".as_slice(),
        meta("10m ago", "-rw-r--r--", 900),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/README.md",
        b"# sought\nDual-panel file browser.\n".as_slice(),
        meta("30m ago", "-rw-r--r--", 800),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/alpha.rs",
        vec![b'a'; 1200],
        meta("1d ago", "-rw-r--r--", 200),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/beta.RS",
        vec![b'b'; 3400],
        meta("4h ago", "-rwxr-xr-x", 300),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/notes.txt",
        b"remember to test everything\n".as_slice(),
        meta("5d ago", "-rw-------", 50),
    );

    // Right workspace: /home/alex/Documents
    fs.add_dir_with_meta("/home/alex/Documents/Archive", meta("1w ago", "drwxr-xr-x", 20));
    fs.add_file_with_meta(
        "/home/alex/Documents/report.pdf",
        vec![0u8; 42_000],
        meta("2d ago", "-rw-r--r--", 150),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/photo.png",
        vec![0u8; 18_500],
        meta("6h ago", "-rw-r--r--", 250),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/existing.txt",
        b"do not overwrite".as_slice(),
        meta("3d ago", "-rw-r--r--", 120),
    );

    // Extra mount target dirs for drive tests.
    fs.add_dir_with_meta("/data", meta("1w ago", "drwxr-xr-x", 10));
    fs.add_dir_with_meta("/data/backups", meta("2d ago", "drwxr-xr-x", 12));
    fs.add_dir_with_meta("/run/media/mock/USB", meta("1h ago", "drwxr-xr-x", 15));
    fs.add_file_with_meta(
        "/run/media/mock/USB/usb-note.txt",
        b"hello from usb\n".as_slice(),
        meta("1h ago", "-rw-r--r--", 16),
    );

    fs
}

pub fn build_fixture_drives() -> Vec<DriveInfo> {
    vec![
        DriveInfo {
            id: DriveId("home".into()),
            label: "Home".into(),
            volume_label: None,
            kind: DriveKind::Home,
            state: DriveState::Mounted {
                mount_point: PathBuf::from("/home/alex"),
            },
            target: Some(DriveTarget::Local(PathBuf::from("/home/alex"))),
            device: None,
            fs_type: None,
            total_bytes: None,
            available_bytes: None,
            is_removable: false,
            can_mount: false,
            can_unmount: false,
            can_eject: false,
            hint_ignore: false,
        },
        DriveInfo {
            id: DriveId("root".into()),
            label: "/".into(),
            volume_label: None,
            kind: DriveKind::Internal,
            state: DriveState::Mounted {
                mount_point: PathBuf::from("/"),
            },
            target: Some(DriveTarget::Local(PathBuf::from("/"))),
            device: Some("/dev/nvme0n1p2".into()),
            fs_type: Some("ext4".into()),
            total_bytes: Some(256 * 1024 * 1024 * 1024),
            available_bytes: Some(120 * 1024 * 1024 * 1024),
            is_removable: false,
            can_mount: false,
            can_unmount: false,
            can_eject: false,
            hint_ignore: false,
        },
        DriveInfo {
            id: DriveId("data".into()),
            label: "data".into(),
            volume_label: Some("Data".into()),
            kind: DriveKind::Internal,
            state: DriveState::Mounted {
                mount_point: PathBuf::from("/data"),
            },
            target: Some(DriveTarget::Local(PathBuf::from("/data"))),
            device: Some("/dev/nvme0n1p3".into()),
            fs_type: Some("btrfs".into()),
            total_bytes: Some(1024 * 1024 * 1024 * 1024),
            available_bytes: Some(640 * 1024 * 1024 * 1024),
            is_removable: false,
            can_mount: false,
            can_unmount: true,
            can_eject: false,
            hint_ignore: false,
        },
        DriveInfo {
            id: DriveId("usb".into()),
            label: "USB".into(),
            volume_label: Some("USB".into()),
            kind: DriveKind::Removable,
            state: DriveState::Unmounted,
            target: None,
            device: Some("/dev/sdb1".into()),
            fs_type: Some("vfat".into()),
            total_bytes: Some(32 * 1024 * 1024 * 1024),
            available_bytes: None,
            is_removable: true,
            can_mount: true,
            can_unmount: false,
            can_eject: true,
            hint_ignore: false,
        },
        DriveInfo {
            id: DriveId("efi".into()),
            label: "EFI".into(),
            volume_label: Some("EFI".into()),
            kind: DriveKind::Internal,
            state: DriveState::Mounted {
                mount_point: PathBuf::from("/boot/efi"),
            },
            target: Some(DriveTarget::Local(PathBuf::from("/boot/efi"))),
            device: Some("/dev/nvme0n1p1".into()),
            fs_type: Some("vfat".into()),
            total_bytes: Some(512 * 1024 * 1024),
            available_bytes: Some(400 * 1024 * 1024),
            is_removable: false,
            can_mount: false,
            can_unmount: true,
            can_eject: false,
            hint_ignore: true,
        },
    ]
}
