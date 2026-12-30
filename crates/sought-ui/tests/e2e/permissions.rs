use crate::common::{build_fixture_fs, TestHarness};
use sought_config::{MemoryConfigStore, MemorySessionStore};
use sought_fs::FileSystem;
use sought_ui::app::{Dialog, Message, Side};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn create_dir_permission_denied_prompts_and_elevates() {
    let fs = Arc::new(build_fixture_fs());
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
    let fs = Arc::new(build_fixture_fs());
    fs.add_dir("/root");
    fs.add_dir("/root/sub");
    fs.add_file("/root/sub/notes.txt", b"secret".as_slice());
    fs.deny_read("/root");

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
    let fs = Arc::new(build_fixture_fs());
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
