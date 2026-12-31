#[path = "../tests/common/papirus.rs"]
mod papirus;

use iced::alignment::{Horizontal, Vertical};
use iced::futures::StreamExt;
use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{Key, Location, Modifiers};
use iced::widget::{column, container, row, stack, text, Space};
use iced::{
    window, Background, Border, Color, Element, Length, Padding, Settings, Shadow, Size, Task,
    Vector,
};
use iced_test::simulator::Simulator;
use sought_apps::{AppIconSource, AppInfo, DefaultAppSupport, MockAppRegistry};
use sought_clipboard::MockClipboard;
use sought_config::{MemoryConfigStore, MemorySessionStore, PanelSession, SessionState};
use sought_console::{CommandOutput, ConsoleOutput};
use sought_drives::{
    DriveId, DriveInfo, DriveKind, DriveManager, DriveState, DriveTarget, MockDriveManager,
};
use sought_fs::{FileSystem, MockFs, MockMeta};
use sought_theme::{AppPalette, Rgb};
use sought_ui::app::{AppDeps, Message, Side, Sought};
use sought_ui::dnd::NoopDndPlatform;
use sought_ui::icons::IconSet;
use sought_ui::launcher::MockLauncher;
use sought_ui::ui::options::CategoryId;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

const SCREENSHOT_SIZE: Size = Size::new(1280.0, 768.0);
const CONFLICT_DIALOG_SIZE: Size = Size::new(620.0, 290.0);
const OPTIONS_WINDOW_SIZE: Size = Size::new(680.0, 460.0);
const PREVIEW_WINDOW_SIZE: Size = Size::new(860.0, 640.0);
const TITLE_BAR_HEIGHT: f32 = 28.0;
const MODAL_BACKDROP_ALPHA: f32 = 0.28;

fn main() {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("docs/screenshots");
    fs::create_dir_all(&out_dir).expect("create docs/screenshots directory");

    capture_main_screen(
        AppPalette::default_dark(),
        &out_dir.join("main-dark.png"),
    );
    capture_main_screen(
        AppPalette::default_light(),
        &out_dir.join("main-light.png"),
    );
    capture_conflict_dialog(
        AppPalette::default_dark(),
        &out_dir.join("conflict-dark.png"),
    );
    capture_conflict_dialog(
        AppPalette::default_light(),
        &out_dir.join("conflict-light.png"),
    );
    let console_sample = || ConsoleOutput {
        command: "wc -l budget-2026.csv".to_string(),
        stdout: "142 budget-2026.csv".to_string(),
        stderr: String::new(),
        exit_code: Some(0),
        error: None,
        running: false,
        in_terminal: false,
    };
    capture_console_screenshot(
        AppPalette::default_dark(),
        console_sample(),
        &out_dir.join("console-inline-dark.png"),
    );
    capture_console_screenshot(
        AppPalette::default_light(),
        console_sample(),
        &out_dir.join("console-inline-light.png"),
    );
    capture_quick_view_code(
        AppPalette::default_dark(),
        &out_dir.join("quick-view-code-dark.png"),
    );
    capture_quick_view_code(
        AppPalette::default_light(),
        &out_dir.join("quick-view-code-light.png"),
    );
    capture_options_color_window(
        AppPalette::default_dark(),
        &out_dir.join("color-options-dark.png"),
    );
    capture_options_color_window(
        AppPalette::default_light(),
        &out_dir.join("color-options-light.png"),
    );
    capture_open_with_submenu(
        AppPalette::default_dark(),
        &out_dir.join("open-with-submenu-dark.png"),
    );
    capture_open_with_submenu(
        AppPalette::default_light(),
        &out_dir.join("open-with-submenu-light.png"),
    );

    let sample_image_path = out_dir.join("assets/beach-fishing.jpg");
    if sample_image_path.is_file() {
        let image_bytes =
            fs::read(&sample_image_path).expect("read sample preview image from docs/screenshots/assets");
        capture_preview_image_window(
            AppPalette::default_dark(),
            image_bytes.clone(),
            &out_dir.join("preview-image-dark.png"),
        );
        capture_preview_image_window(
            AppPalette::default_light(),
            image_bytes,
            &out_dir.join("preview-image-light.png"),
        );
    } else {
        eprintln!(
            "  skipping preview-image screenshots (missing gitignored asset {})",
            sample_image_path.display()
        );
    }

    println!(
        "Generated screenshots in {}",
        out_dir.canonicalize().unwrap_or(out_dir).display()
    );
}

fn showcase_drive_manager() -> Arc<dyn DriveManager> {
    Arc::new(MockDriveManager::new(vec![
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
            available_bytes: Some(128 * 1024 * 1024 * 1024),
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
            id: DriveId("backup".into()),
            label: "Backup".into(),
            volume_label: Some("Backup".into()),
            kind: DriveKind::Removable,
            state: DriveState::Mounted {
                mount_point: PathBuf::from("/run/media/alex/Backup"),
            },
            target: Some(DriveTarget::Local(PathBuf::from("/run/media/alex/Backup"))),
            device: Some("/dev/sdb1".into()),
            fs_type: Some("exfat".into()),
            total_bytes: Some(128 * 1024 * 1024 * 1024),
            available_bytes: Some(82 * 1024 * 1024 * 1024),
            is_removable: true,
            can_mount: false,
            can_unmount: true,
            can_eject: true,
            hint_ignore: false,
        },
        DriveInfo {
            id: DriveId("usb".into()),
            label: "32G".into(),
            volume_label: None,
            kind: DriveKind::Removable,
            state: DriveState::Unmounted,
            target: None,
            device: Some("/dev/sdc1".into()),
            fs_type: Some("vfat".into()),
            total_bytes: Some(32 * 1024 * 1024 * 1024),
            available_bytes: None,
            is_removable: true,
            can_mount: true,
            can_unmount: false,
            can_eject: true,
            hint_ignore: false,
        },
    ]))
}

fn capture_main_screen(palette: AppPalette, output_path: &Path) {
    let fs = Arc::new(build_showcase_fs());
    let fs_dyn: Arc<dyn FileSystem> = fs as Arc<dyn FileSystem>;

    let session = SessionState {
        left: PanelSession {
            active: 0,
            tabs: vec![
                PathBuf::from("/home/alex/projects/sought"),
                PathBuf::from("/home/alex/projects/sought/crates"),
            ],
            locked: Vec::new(),
            history: Vec::new(),
            sort: Vec::new(),
        },
        right: PanelSession {
            active: 0,
            tabs: vec![
                PathBuf::from("/home/alex/Documents"),
                PathBuf::from("/home/alex/Downloads"),
            ],
            locked: Vec::new(),
            history: Vec::new(),
            sort: Vec::new(),
        },
        command_history: Vec::new(),
    };

    let (mut app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::with_session(session)),
        launcher: Arc::new(MockLauncher::new()),
        app_registry: Arc::new(MockAppRegistry::new()),
        dnd: Arc::new(NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(MockClipboard::new()),
        drive_manager: showcase_drive_manager(),
        palette,
        icons: IconSet::embedded_with_lookup(palette.is_dark, papirus::lookup),
        window_size: SCREENSHOT_SIZE,
    });
    drain_task(&mut app, init_task);

    // Highlight `README.md` on the active left panel and mark two items to showcase
    // both cursor selection and marked-row styling.
    let left_entries: Vec<_> = app
        .left_tabs()
        .active_tab()
        .visible_entries()
        .cloned()
        .collect();
    if let Some(idx) = left_entries
        .iter()
        .position(|e| e.display_file_name() == "Cargo.toml")
    {
        let _ = app.update(Message::RowRightClicked(Side::Left, idx));
        let _ = app.update(Message::RightDragEnded);
    }
    if let Some(idx) = left_entries
        .iter()
        .position(|e| e.display_file_name() == "release-0.1.0.tar.gz")
    {
        let _ = app.update(Message::RowRightClicked(Side::Left, idx));
        let _ = app.update(Message::RightDragEnded);
    }
    if let Some(idx) = left_entries
        .iter()
        .position(|e| e.display_file_name() == "README.md")
    {
        let _ = app.update(Message::RowClicked(Side::Left, idx));
    }

    let win = app.windows.main_window_id();
    let theme = app.theme(win);
    let mut ui = Simulator::with_size(Settings::default(), SCREENSHOT_SIZE, app.view(win));
    let snapshot = ui
        .snapshot(&theme)
        .expect("render main screen snapshot");
    save_snapshot(snapshot, output_path);
}

fn capture_console_screenshot(
    palette: AppPalette,
    console_output: ConsoleOutput,
    output_path: &Path,
) {
    let fs = Arc::new(build_showcase_fs());
    let fs_dyn: Arc<dyn FileSystem> = fs as Arc<dyn FileSystem>;

    let (mut app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::new()),
        launcher: Arc::new(MockLauncher::new()),
        app_registry: Arc::new(MockAppRegistry::new()),
        dnd: Arc::new(NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(MockClipboard::new()),
        drive_manager: showcase_drive_manager(),
        palette,
        icons: IconSet::embedded_with_lookup(palette.is_dark, papirus::lookup),
        window_size: SCREENSHOT_SIZE,
    });
    drain_task(&mut app, init_task);

    // Ensure unused-import warning doesn't trigger if CommandOutput is used later.
    let _ = CommandOutput {
        exit_code: console_output.exit_code,
        stdout: console_output.stdout.clone(),
        stderr: console_output.stderr.clone(),
    };
    app.console_mut().set_output(console_output);
    app.console_mut().focused = true;

    let win = app.windows.main_window_id();
    let theme = app.theme(win);
    let mut ui = Simulator::with_size(Settings::default(), SCREENSHOT_SIZE, app.view(win));
    let snapshot = ui
        .snapshot(&theme)
        .expect("render console screenshot snapshot");
    save_snapshot(snapshot, output_path);
}

fn capture_quick_view_code(palette: AppPalette, output_path: &Path) {
    let fs = Arc::new(build_showcase_fs());
    let fs_dyn: Arc<dyn FileSystem> = fs as Arc<dyn FileSystem>;

    let session = SessionState {
        left: PanelSession {
            active: 0,
            tabs: vec![
                PathBuf::from("/home/alex/projects/sought"),
                PathBuf::from("/home/alex/projects/sought/crates"),
            ],
            locked: Vec::new(),
            history: Vec::new(),
            sort: Vec::new(),
        },
        right: PanelSession {
            active: 0,
            tabs: vec![
                PathBuf::from("/home/alex/Documents"),
                PathBuf::from("/home/alex/Downloads"),
            ],
            locked: Vec::new(),
            history: Vec::new(),
            sort: Vec::new(),
        },
        command_history: Vec::new(),
    };

    let (mut app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::with_session(session)),
        launcher: Arc::new(MockLauncher::new()),
        app_registry: Arc::new(MockAppRegistry::new()),
        dnd: Arc::new(NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(MockClipboard::new()),
        drive_manager: showcase_drive_manager(),
        palette,
        icons: IconSet::embedded_with_lookup(palette.is_dark, papirus::lookup),
        window_size: SCREENSHOT_SIZE,
    });
    drain_task(&mut app, init_task);

    // Select `build.rs` in the left panel and toggle inline Quick View with Ctrl+Q.
    let left_entries: Vec<_> = app
        .left_tabs()
        .active_tab()
        .visible_entries()
        .cloned()
        .collect();
    let code_idx = left_entries
        .iter()
        .position(|e| e.display_file_name() == "build.rs")
        .expect("build.rs should exist in showcase fixture");
    let _ = app.update(Message::RowClicked(Side::Left, code_idx));
    let qv_task = app.update(Message::KeyPressed(
        Key::Character("q".into()),
        Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
        Location::Standard,
        Modifiers::CTRL,
    ));
    drain_task(&mut app, qv_task);

    let win = app.windows.main_window_id();
    let theme = app.theme(win);
    let mut ui = Simulator::with_size(Settings::default(), SCREENSHOT_SIZE, app.view(win));
    let snapshot = ui
        .snapshot(&theme)
        .expect("render quick view code snapshot");
    save_snapshot(snapshot, output_path);
}

fn capture_preview_image_window(palette: AppPalette, image_bytes: Vec<u8>, output_path: &Path) {
    let fs = build_showcase_fs();
    let base = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    fs.add_file_with_meta(
        "/home/alex/projects/sought/beach-fishing.jpg",
        image_bytes,
        MockMeta {
            date_text: "10m ago".to_string(),
            attr_text: "-rw-r--r--".to_string(),
            modified: Some(base + Duration::from_secs(920)),
            is_symlink: false,
            is_executable: false,
        },
    );
    let fs_dyn: Arc<dyn FileSystem> = Arc::new(fs);

    let (mut app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::new()),
        launcher: Arc::new(MockLauncher::new()),
        app_registry: Arc::new(MockAppRegistry::new()),
        dnd: Arc::new(NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(MockClipboard::new()),
        drive_manager: showcase_drive_manager(),
        palette,
        icons: IconSet::embedded_with_lookup(palette.is_dark, papirus::lookup),
        window_size: SCREENSHOT_SIZE,
    });
    drain_task(&mut app, init_task);

    // Select `beach-fishing.jpg` and open it in a standalone F3 preview window.
    let left_entries: Vec<_> = app
        .left_tabs()
        .active_tab()
        .visible_entries()
        .cloned()
        .collect();
    let img_idx = left_entries
        .iter()
        .position(|e| e.display_file_name() == "beach-fishing.jpg")
        .expect("beach-fishing.jpg should exist in showcase fixture");
    let _ = app.update(Message::RowClicked(Side::Left, img_idx));
    let f3_task = app.update(Message::KeyPressed(
        Key::Named(Named::F3),
        Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
        Location::Standard,
        Modifiers::empty(),
    ));
    drain_task(&mut app, f3_task);

    let preview_id = *app
        .preview
        .windows
        .keys()
        .next()
        .expect("standalone preview window should open");
    let preview_title = app.title(preview_id);
    let snapshot = render_composite_snapshot(
        &app,
        palette,
        app.windows.main_window_id(),
        SCREENSHOT_SIZE,
        &[OverlayLayer {
            window_id: preview_id,
            size: PREVIEW_WINDOW_SIZE,
            placement: WindowPlacement::Centered,
            chrome: WindowChrome::Titled(preview_title),
            backdrop_alpha: 0.0,
        }],
    );
    save_snapshot(snapshot, output_path);
}

fn capture_conflict_dialog(palette: AppPalette, output_path: &Path) {
    let fs = build_showcase_fs();
    let base = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    // Add a conflicting `README.md` in the right panel with different size and date.
    fs.add_file_with_meta(
        "/home/alex/Documents/README.md",
        vec![0u8; 1_240],
        MockMeta {
            date_text: "2h ago".to_string(),
            attr_text: "-rw-r--r--".to_string(),
            modified: Some(base + Duration::from_secs(500)),
            is_symlink: false,
            is_executable: false,
        },
    );
    let fs_dyn: Arc<dyn FileSystem> = Arc::new(fs);

    let (mut app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::new()),
        launcher: Arc::new(MockLauncher::new()),
        app_registry: Arc::new(MockAppRegistry::new()),
        dnd: Arc::new(NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(MockClipboard::new()),
        drive_manager: showcase_drive_manager(),
        palette,
        icons: IconSet::embedded_with_lookup(palette.is_dark, papirus::lookup),
        window_size: SCREENSHOT_SIZE,
    });
    drain_task(&mut app, init_task);

    // Select `README.md` and trigger F5 Copy -> Confirm to hit the conflict dialog.
    let left_entries: Vec<_> = app
        .left_tabs()
        .active_tab()
        .visible_entries()
        .cloned()
        .collect();
    let readme_idx = left_entries
        .iter()
        .position(|e| e.display_file_name() == "README.md")
        .expect("README.md should exist");
    let _ = app.update(Message::RowClicked(Side::Left, readme_idx));
    let _ = app.update(Message::KeyPressed(
        Key::Named(Named::F5),
        Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
        Location::Standard,
        Modifiers::empty(),
    ));
    let _ = app.update(Message::DialogConfirm);

    let mut conflict_win = None;
    for _ in 0..200 {
        let _ = app.update(Message::PollActiveOp);
        if let Some(id) = app.active_op_window()
            && app.title(id) == "File conflict" {
                conflict_win = Some(id);
                break;
            }
        std::thread::sleep(Duration::from_millis(5));
    }
    let conflict_id = conflict_win.expect("conflict window should open");
    let conflict_title = app.title(conflict_id);
    let snapshot = render_composite_snapshot(
        &app,
        palette,
        app.windows.main_window_id(),
        SCREENSHOT_SIZE,
        &[OverlayLayer {
            window_id: conflict_id,
            size: CONFLICT_DIALOG_SIZE,
            placement: WindowPlacement::Centered,
            chrome: WindowChrome::Titled(conflict_title),
            backdrop_alpha: MODAL_BACKDROP_ALPHA,
        }],
    );
    save_snapshot(snapshot, output_path);

    let _ = app.update(Message::CancelActiveOp);
}

fn capture_options_color_window(palette: AppPalette, output_path: &Path) {
    let fs_dyn: Arc<dyn FileSystem> = Arc::new(build_showcase_fs());
    let (mut app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs_dyn),
        right_fs: fs_dyn,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(MemoryConfigStore::new()),
        session_store: Arc::new(MemorySessionStore::new()),
        launcher: Arc::new(MockLauncher::new()),
        app_registry: Arc::new(MockAppRegistry::new()),
        dnd: Arc::new(NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(MockClipboard::new()),
        drive_manager: showcase_drive_manager(),
        palette,
        icons: IconSet::embedded_with_lookup(palette.is_dark, papirus::lookup),
        window_size: SCREENSHOT_SIZE,
    });
    drain_task(&mut app, init_task);

    let open_task = app.update(Message::OpenOptions);
    drain_task(&mut app, open_task);
    let select_task = app.update(Message::SelectOptionsCategory(CategoryId::Appearance));
    drain_task(&mut app, select_task);

    let options_id = app
        .windows
        .options_window()
        .expect("options window should open");
    let options_title = app.title(options_id);
    let snapshot = render_composite_snapshot(
        &app,
        palette,
        app.windows.main_window_id(),
        SCREENSHOT_SIZE,
        &[OverlayLayer {
            window_id: options_id,
            size: OPTIONS_WINDOW_SIZE,
            placement: WindowPlacement::Centered,
            chrome: WindowChrome::Titled(options_title),
            backdrop_alpha: 0.0,
        }],
    );
    save_snapshot(snapshot, output_path);
}

fn capture_open_with_submenu(palette: AppPalette, output_path: &Path) {
    let fs: Arc<dyn FileSystem> = Arc::new(build_showcase_fs().with_local_paths(true));
    let config_store = MemoryConfigStore::new();
    let session_store = MemorySessionStore::new();
    let app_registry = MockAppRegistry::new()
        .with_default_support(DefaultAppSupport::Direct)
        .with_recommended_apps(vec![
            AppInfo {
                id: "org.kde.kate.desktop".to_string(),
                name: "Kate".to_string(),
                command_hint: Some("kate".to_string()),
                icon: Some(AppIconSource::NameOrPath("org.kde.kate".to_string())),
                is_default: true,
                is_recommended: true,
            },
            AppInfo {
                id: "code.desktop".to_string(),
                name: "Visual Studio Code".to_string(),
                command_hint: Some("code".to_string()),
                icon: Some(AppIconSource::NameOrPath("code".to_string())),
                is_default: false,
                is_recommended: true,
            },
            AppInfo {
                id: "org.gnome.TextEditor.desktop".to_string(),
                name: "Text Editor".to_string(),
                command_hint: Some("gnome-text-editor".to_string()),
                icon: Some(AppIconSource::NameOrPath(
                    "org.gnome.TextEditor".to_string(),
                )),
                is_default: false,
                is_recommended: true,
            },
            AppInfo {
                id: "libreoffice-writer.desktop".to_string(),
                name: "LibreOffice Writer".to_string(),
                command_hint: Some("libreoffice".to_string()),
                icon: Some(AppIconSource::NameOrPath(
                    "libreoffice-writer".to_string(),
                )),
                is_default: false,
                is_recommended: true,
            },
        ]);

    let (mut app, init_task) = Sought::with_deps(AppDeps {
        left_fs: Arc::clone(&fs),
        right_fs: fs,
        left_start: PathBuf::from("/home/alex/projects/sought"),
        right_start: PathBuf::from("/home/alex/Documents"),
        config_store: Arc::new(config_store),
        session_store: Arc::new(session_store),
        launcher: Arc::new(MockLauncher::new()),
        app_registry: Arc::new(app_registry),
        dnd: Arc::new(NoopDndPlatform),
        activation: Arc::new(sought_ui::activation::NoopLaunchActivation),
        gestures: Arc::new(sought_ui::gestures::NoopGesturePlatform),
        clipboard: Arc::new(MockClipboard::new()),
        drive_manager: showcase_drive_manager(),
        palette,
        icons: IconSet::embedded_with_lookup(palette.is_dark, papirus::lookup),
        window_size: SCREENSHOT_SIZE,
    });
    drain_task(&mut app, init_task);

    let target_idx = app
        .active_panel()
        .visible_entries()
        .position(|e| e.display_file_name() == "Cargo.toml")
        .or_else(|| {
            app.active_panel()
                .visible_entries()
                .position(|e| !e.kind.is_dir_like() && e.display_file_name() != "..")
        })
        .expect("showcase file should exist");

    let t = app.update(Message::CursorMoved(iced::Point::new(220.0, 220.0)));
    drain_task(&mut app, t);
    let t = app.update(Message::RowRightClicked(Side::Left, target_idx));
    drain_task(&mut app, t);
    std::thread::sleep(Duration::from_millis(460));
    let t = app.update(Message::RightHoldTick);
    drain_task(&mut app, t);
    let t = app.update(Message::ContextShowOpenWithSubmenu);
    drain_task(&mut app, t);

    let main_id = app.windows.main_window_id();
    let mut sim = Simulator::with_settings(
        Settings::default(),
        app.view(main_id),
    );
    let snapshot = sim
        .snapshot(&app.theme(main_id))
        .expect("render open-with submenu screenshot snapshot");
    save_snapshot(snapshot, output_path);
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
enum WindowPlacement {
    /// Centered horizontally and vertically inside the canvas.
    Centered,
    /// Centered, then nudged by `(dx, dy)` logical pixels.
    CenterOffset { dx: f32, dy: f32 },
    /// Explicit top-left `(x, y)` logical coordinates inside the canvas.
    At { x: f32, y: f32 },
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum WindowChrome {
    /// OS-neutral synthetic title bar with the given title, border, and drop shadow.
    Titled(String),
    /// No title bar — only themed border and drop shadow.
    Frameless,
}

struct OverlayLayer {
    window_id: window::Id,
    size: Size,
    placement: WindowPlacement,
    chrome: WindowChrome,
    /// Optional dimmed backdrop drawn directly beneath this layer (`0.0` = none).
    backdrop_alpha: f32,
}

fn rgb_to_color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

fn render_composite_snapshot(
    app: &Sought,
    palette: AppPalette,
    base_window: window::Id,
    canvas_size: Size,
    overlays: &[OverlayLayer],
) -> iced_test::simulator::Snapshot {
    let theme = app.theme(base_window);
    let base_layer: Element<'_, Message> = container(app.view(base_window))
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    let mut layers: Vec<Element<'_, Message>> = Vec::with_capacity(1 + overlays.len() * 2);
    layers.push(base_layer);

    let border_color = rgb_to_color(palette.border);
    let window_bg = rgb_to_color(palette.window_bg);
    let title_bg = rgb_to_color(palette.button_bg);
    let title_fg = rgb_to_color(palette.window_fg);
    let muted_fg = rgb_to_color(palette.muted_fg);
    let shadow_alpha = if palette.is_dark { 0.55 } else { 0.30 };

    for layer in overlays {
        if layer.backdrop_alpha > 0.0 {
            let alpha = layer.backdrop_alpha.clamp(0.0, 1.0);
            layers.push(
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, alpha))),
                        ..Default::default()
                    })
                    .into(),
            );
        }

        let body: Element<'_, Message> = container(app.view(layer.window_id))
            .width(Length::Fixed(layer.size.width))
            .height(Length::Fixed(layer.size.height))
            .clip(true)
            .style(move |_| container::Style {
                background: Some(Background::Color(window_bg)),
                ..Default::default()
            })
            .into();

        let (frame_content, total_height): (Element<'_, Message>, f32) = match &layer.chrome {
            WindowChrome::Titled(title) => {
                let title_bar = container(
                    row![
                        text(title.clone())
                            .size(12)
                            .color(title_fg)
                            .width(Length::Fill)
                            .align_x(Horizontal::Left)
                            .wrapping(text::Wrapping::None),
                        text("×")
                            .size(14)
                            .color(muted_fg)
                            .align_x(Horizontal::Center)
                            .align_y(Vertical::Center),
                    ]
                    .spacing(8)
                    .align_y(Vertical::Center),
                )
                .width(Length::Fixed(layer.size.width))
                .height(Length::Fixed(TITLE_BAR_HEIGHT))
                .padding(Padding::from([0.0, 10.0]))
                .align_y(Vertical::Center)
                .style(move |_| container::Style {
                    background: Some(Background::Color(title_bg)),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: iced::border::Radius {
                            top_left: 5.0,
                            top_right: 5.0,
                            bottom_right: 0.0,
                            bottom_left: 0.0,
                        },
                    },
                    ..Default::default()
                });

                let separator = container(Space::new())
                    .width(Length::Fixed(layer.size.width))
                    .height(Length::Fixed(1.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(border_color)),
                        ..Default::default()
                    });

                (
                    column![title_bar, separator, body]
                        .width(Length::Fixed(layer.size.width))
                        .into(),
                    layer.size.height + TITLE_BAR_HEIGHT + 1.0,
                )
            }
            WindowChrome::Frameless => (body, layer.size.height),
        };

        let total_width = layer.size.width + 2.0;
        let total_height = total_height + 2.0;

        let framed = container(frame_content)
            .clip(true)
            .padding(1)
            .style(move |_| container::Style {
                background: Some(Background::Color(window_bg)),
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, shadow_alpha),
                    offset: Vector::new(0.0, 8.0),
                    blur_radius: 24.0,
                },
                ..Default::default()
            });

        let (left, top) = match layer.placement {
            WindowPlacement::Centered => (
                ((canvas_size.width - total_width) * 0.5).max(0.0),
                ((canvas_size.height - total_height) * 0.5).max(0.0),
            ),
            WindowPlacement::CenterOffset { dx, dy } => (
                ((canvas_size.width - total_width) * 0.5 + dx).max(0.0),
                ((canvas_size.height - total_height) * 0.5 + dy).max(0.0),
            ),
            WindowPlacement::At { x, y } => (x.max(0.0), y.max(0.0)),
        };

        layers.push(
            container(framed)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(Padding {
                    top,
                    left,
                    right: 0.0,
                    bottom: 0.0,
                })
                .into(),
        );
    }

    let composed: Element<'_, Message> = stack(layers).width(Length::Fill).height(Length::Fill).into();
    let mut ui = Simulator::with_size(Settings::default(), canvas_size, composed);
    ui.snapshot(&theme).expect("render composite snapshot")
}

fn save_snapshot(snapshot: iced_test::simulator::Snapshot, output_path: &Path) {
    // `Snapshot::matches_image` writes `<stem>-<renderer>.png` when the target does not exist.
    // Stage into a unique temporary prefix in the output directory, then rename to `output_path`.
    let parent = output_path.parent().expect("output path has parent");
    let tmp_stem = format!(
        ".tmp-{}",
        output_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("shot")
    );
    let tmp_base = parent.join(format!("{tmp_stem}.png"));

    // Clean any leftover staged files from an earlier interrupted run.
    for entry in fs::read_dir(parent).expect("read output dir").flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(&format!("{tmp_stem}-"))
        {
            let _ = fs::remove_file(entry.path());
        }
    }

    snapshot
        .matches_image(&tmp_base)
        .expect("write staged PNG snapshot");

    let generated = fs::read_dir(parent)
        .expect("read output dir")
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with(&format!("{tmp_stem}-")))
                .unwrap_or(false)
        })
        .expect("staged PNG file should exist");

    if output_path.exists() {
        fs::remove_file(output_path).expect("remove existing screenshot");
    }
    fs::rename(&generated, output_path).expect("move screenshot to final path");
    println!("  wrote {}", output_path.display());
}

fn drain_task(app: &mut Sought, task: Task<Message>) {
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
            queue.push(app.update(msg));
        }
    }
}

fn build_showcase_fs() -> MockFs {
    let fs = MockFs::new(true);
    let base = UNIX_EPOCH + Duration::from_secs(1_700_000_000);

    let meta = |date: &str, attr: &str, offset_secs: u64, is_symlink: bool| MockMeta {
        date_text: date.to_string(),
        attr_text: attr.to_string(),
        modified: Some(base + Duration::from_secs(offset_secs)),
        is_symlink,
        is_executable: attr.contains('x'),
    };

    // Left panel: /home/alex/projects/sought
    fs.add_dir_with_meta(
        "/home/alex/projects/sought/.github",
        meta("3d ago", "drwxr-xr-x", 100, false),
    );
    fs.add_dir_with_meta(
        "/home/alex/projects/sought/crates",
        meta("12m ago", "drwxr-xr-x", 900, false),
    );
    fs.add_dir_with_meta(
        "/home/alex/projects/sought/docs",
        meta("2h ago", "drwxr-xr-x", 700, false),
    );
    fs.add_dir_with_meta(
        "/home/alex/projects/sought/tests",
        meta("1h ago", "drwxr-xr-x", 800, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/build.rs",
        SAMPLE_RUST_CODE.as_bytes().to_vec(),
        meta("12m ago", "-rw-r--r--", 900, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/Cargo.toml",
        vec![0u8; 1_480],
        meta("18m ago", "-rw-r--r--", 880, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/Cargo.lock",
        vec![0u8; 94_200],
        meta("18m ago", "-rw-r--r--", 870, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/README.md",
        vec![0u8; 3_620],
        meta("5m ago", "-rw-r--r--", 950, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/LICENSE",
        vec![0u8; 1_080],
        meta("2w ago", "-rw-r--r--", 50, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/build.sh",
        b"#!/bin/sh\ncargo build --release\n".as_slice(),
        meta("1d ago", "-rwxr-xr-x", 400, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/architecture.pdf",
        vec![0u8; 248_000],
        meta("4d ago", "-rw-r--r--", 200, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/preview.png",
        vec![0u8; 186_400],
        meta("2h ago", "-rw-r--r--", 690, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/release-0.1.0.tar.gz",
        vec![0u8; 4_820_000],
        meta("6h ago", "-rw-r--r--", 500, false),
    );
    fs.add_file_with_meta(
        "/home/alex/projects/sought/latest-docs",
        vec![0u8; 32],
        meta("1d ago", "lrwxrwxrwx", 380, true),
    );

    // Right panel: /home/alex/Documents & /home/alex/Downloads
    fs.add_dir_with_meta(
        "/home/alex/Documents/Archive",
        meta("2w ago", "drwxr-xr-x", 60, false),
    );
    fs.add_dir_with_meta(
        "/home/alex/Documents/Invoices",
        meta("3d ago", "drwxr-xr-x", 220, false),
    );
    fs.add_dir_with_meta(
        "/home/alex/Documents/Notes",
        meta("4h ago", "drwxr-xr-x", 600, false),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/budget-2026.csv",
        vec![0u8; 18_900],
        meta("1d ago", "-rw-r--r--", 390, false),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/demo-recording.mp4",
        vec![0u8; 28_400_000],
        meta("5h ago", "-rw-r--r--", 540, false),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/diagram.png",
        vec![0u8; 312_000],
        meta("2d ago", "-rw-r--r--", 310, false),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/notes.md",
        vec![0u8; 6_450],
        meta("40m ago", "-rw-r--r--", 830, false),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/podcast-ep12.mp3",
        vec![0u8; 14_200_000],
        meta("6d ago", "-rw-r--r--", 120, false),
    );
    fs.add_file_with_meta(
        "/home/alex/Documents/project-plan.pdf",
        vec![0u8; 512_000],
        meta("3h ago", "-rw-r--r--", 640, false),
    );
    fs.add_file_with_meta(
        "/home/alex/Downloads/sought-linux-x86_64.tar.gz",
        vec![0u8; 5_100_000],
        meta("1h ago", "-rw-r--r--", 780, false),
    );

    fs
}

const SAMPLE_RUST_CODE: &str = r#"//! Example module previewed in Quick View.
use std::collections::HashMap;

/// Configuration for a preview session.
#[derive(Debug, Clone)]
pub struct PreviewOptions {
    pub chunk_size_kb: u32,
    pub show_line_numbers: bool,
    pub language: Option<String>,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        Self {
            chunk_size_kb: 256,
            show_line_numbers: true,
            language: Some("Rust".to_string()),
        }
    }
}

/// Format a summary label for the active viewer.
pub fn format_summary(name: &str, lines: usize, opts: &PreviewOptions) -> String {
    let mut stats = HashMap::new();
    stats.insert("lines", lines);
    // Keep status text compact for narrow panes.
    if opts.show_line_numbers && lines > 0 {
        format!("{name} — {lines} lines ({} KiB)", opts.chunk_size_kb)
    } else {
        format!("{name} (plain)")
    }
}
"#;
