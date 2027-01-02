//! Explicit Windows handle-bound `SafeElevatedFs` security integration runner.
//!
//! Kept under `examples/` instead of `tests/` so `cargo test --workspace` remains 100% hermetic
//! (never writing host temp directories or spawning `cmd /C mklink /J`).
//!
//! Run explicitly on Windows with:
//! ```powershell
//! cargo run -p sought-elevate --example windows_security_integration
//! ```

#[cfg(windows)]
mod windows_runner {
    use sought_elevate::safe_fs::SafeElevatedFs;
    use sought_fs::FileSystem;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "sought-elevate-win-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn create_junction(link: &Path, target: &Path) -> bool {
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn safe_elevated_fs_rejects_unsafe_windows_paths() {
        let fs = SafeElevatedFs;
        assert!(fs.create_dir(Path::new(r"relative\dir")).is_err());
        assert!(fs.open_read(Path::new(r"\\server\share\secret.txt")).is_err());
        assert!(fs
            .open_read(Path::new(r"\\.\C:\Windows\System32\cmd.exe"))
            .is_err());
        assert!(fs
            .open_read(Path::new(r"\\?\C:\Windows\System32\cmd.exe"))
            .is_err());
        assert!(fs.create_file(Path::new(r"C:\tmp\..\evil.txt")).is_err());
        assert!(fs.remove_file(Path::new(r"C:\tmp\.\evil.txt")).is_err());
    }

    fn safe_elevated_fs_blocks_junctions_and_protects_recursive_delete() {
        let tmp = TempDir::new("junction");
        let outside = tmp.path().join("outside");
        let work = tmp.path().join("work");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&work).unwrap();

        let secret = outside.join("secret.txt");
        std::fs::write(&secret, b"confidential").unwrap();

        let junction = work.join("dir_junction");
        assert!(
            create_junction(&junction, &outside),
            "failed to create NTFS directory junction via mklink /J"
        );

        let fs = SafeElevatedFs;

        assert!(fs.open_read(&junction.join("secret.txt")).is_err());
        assert!(fs.read_directory(&junction).is_err());
        assert!(fs.create_write(&junction.join("pwned.txt")).is_err());
        assert!(!outside.join("pwned.txt").exists());
        assert!(fs.create_file(&junction.join("pwned2.txt")).is_err());
        assert!(fs.create_dir(&junction.join("evil_dir")).is_err());
        assert!(!outside.join("evil_dir").exists());
        assert!(fs.remove_file(&junction.join("secret.txt")).is_err());
        assert!(secret.exists());
        assert!(fs
            .try_rename(&junction.join("secret.txt"), &work.join("stolen.txt"))
            .is_err());
        assert!(secret.exists());
        assert!(fs.set_readonly(&junction, true).is_err());
        assert!(fs.set_readonly(&junction.join("secret.txt"), true).is_err());

        fs.remove_dir_all(&work).expect("remove work dir");
        assert!(!work.exists());
        assert!(secret.exists(), "remove_dir_all must NEVER follow junctions");
        assert_eq!(std::fs::read(&secret).unwrap(), b"confidential");
    }

    fn safe_elevated_fs_handle_bound_operations_roundtrip() {
        let tmp = TempDir::new("roundtrip");
        let root = tmp.path();
        let fs = SafeElevatedFs;

        let sub = root.join("sub");
        fs.create_dir(&sub).expect("create_dir");
        assert!(fs.exists(&sub));
        assert!(fs.is_dir(&sub));

        let empty = sub.join("empty.txt");
        fs.create_file(&empty).expect("create_file");
        assert!(fs.exists(&empty));
        assert!(!fs.is_dir(&empty));
        assert_eq!(fs.file_size(&empty).unwrap(), 0);
        assert!(fs.create_file(&empty).is_err());

        let data_file = sub.join("data.txt");
        {
            let mut w = fs.create_write(&data_file).expect("create_write");
            w.write_all(b"hello handle-bound windows").unwrap();
            w.flush().unwrap();
        }
        assert_eq!(fs.file_size(&data_file).unwrap(), 26);

        let mut content = Vec::new();
        fs.open_read(&data_file)
            .expect("open_read")
            .read_to_end(&mut content)
            .unwrap();
        assert_eq!(content, b"hello handle-bound windows");

        let mut seekable = fs
            .open_read_seek(&data_file)
            .expect("open_read_seek")
            .expect("Some reader");
        seekable.seek(SeekFrom::Start(6)).unwrap();
        let mut tail = String::new();
        seekable.read_to_string(&mut tail).unwrap();
        assert_eq!(tail, "handle-bound windows");
        drop(seekable);

        let entry = fs.stat_entry(&data_file).expect("stat_entry");
        assert_eq!(entry.size_bytes, Some(26));
        assert!(!entry.readonly);

        let listed = fs.read_directory(&sub).expect("read_directory");
        assert!(listed.iter().any(|e| e.display_file_name() == "data.txt"));
        assert!(listed.iter().any(|e| e.display_file_name() == "empty.txt"));

        fs.set_readonly(&data_file, true).expect("set_readonly true");
        assert!(fs.stat_entry(&data_file).unwrap().readonly);
        fs.set_readonly(&data_file, false)
            .expect("set_readonly false");
        assert!(!fs.stat_entry(&data_file).unwrap().readonly);

        let renamed_dir = root.join("sub2");
        fs.create_dir(&renamed_dir).expect("create_dir sub2");
        let renamed = renamed_dir.join("moved.txt");
        assert!(fs.try_rename(&data_file, &renamed).unwrap());
        assert!(!fs.exists(&data_file));
        assert!(fs.exists(&renamed));

        fs.remove_file(&renamed).expect("remove_file");
        assert!(!fs.exists(&renamed));

        fs.remove_dir_all(&sub).expect("remove_dir_all sub");
        assert!(!fs.exists(&sub));
        fs.remove_dir_all(&renamed_dir).expect("remove_dir_all sub2");
        assert!(!fs.exists(&renamed_dir));
    }

    fn verify_admin_protected_binary_enforces_windows_acls() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let user_exe = tmp.path().join("user-helper.exe");
        std::fs::write(&user_exe, b"not-protected").expect("write user exe");

        assert!(
            sought_elevate::transport::windows::verify_admin_protected_binary(&user_exe).is_err(),
            "user-writable temp binary must be rejected"
        );
        assert!(
            sought_elevate::transport::windows::verify_admin_protected_binary(Path::new("relative\\helper.exe")).is_err(),
            "relative binary path must be rejected"
        );
        assert!(
            sought_elevate::transport::windows::verify_admin_protected_binary(Path::new(r"\\server\share\helper.exe")).is_err(),
            "UNC binary path must be rejected"
        );
        if let Some(sysroot) = std::env::var_os("SystemRoot") {
            let cmd = std::path::PathBuf::from(sysroot).join("System32").join("cmd.exe");
            if cmd.is_file() {
                sought_elevate::transport::windows::verify_admin_protected_binary(&cmd)
                    .expect("System32\\cmd.exe should pass admin-protected binary verification");
            }
        }
    }

    pub fn run() {
        let checks: [(&str, fn()); 4] = [
            (
                "safe_elevated_fs_rejects_unsafe_windows_paths",
                safe_elevated_fs_rejects_unsafe_windows_paths,
            ),
            (
                "safe_elevated_fs_blocks_junctions_and_protects_recursive_delete",
                safe_elevated_fs_blocks_junctions_and_protects_recursive_delete,
            ),
            (
                "safe_elevated_fs_handle_bound_operations_roundtrip",
                safe_elevated_fs_handle_bound_operations_roundtrip,
            ),
            (
                "verify_admin_protected_binary_enforces_windows_acls",
                verify_admin_protected_binary_enforces_windows_acls,
            ),
        ];

        for (name, check) in checks {
            check();
            println!("  PASS: {name}");
        }
        println!(
            "All {} Windows elevation security integration checks passed.",
            checks.len()
        );
    }
}

#[cfg(windows)]
fn main() {
    windows_runner::run();
}

#[cfg(not(windows))]
fn main() {
    println!("windows_security_integration example is Windows-only; skipping.");
}
