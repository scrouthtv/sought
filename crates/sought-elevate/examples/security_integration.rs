//! Explicit cross-process Linux security integration runner for `sought-elevate`.
//!
//! Kept under `examples/` instead of `tests/` so `cargo test --workspace` remains 100% hermetic
//! (never spawning helper OS processes or writing host temp directories).
//!
//! Run explicitly with:
//! ```bash
//! cargo build -p sought-elevate --bin sought-helper
//! cargo run -p sought-elevate --example security_integration
//! ```

#[cfg(target_os = "linux")]
mod linux_runner {
    use sought_elevate::protocol::Request;
    use sought_elevate::safe_fs::SafeElevatedFs;
    use sought_elevate::transport::linux::{
        bind_private_listener, create_cloexec_socketpair, read_proc_starttime,
        verify_accepted_helper_peer,
    };
    use sought_elevate::{verify_admin_protected_binary, ElevatedFs, ElevationError, IpcClient};
    use sought_fs::FileSystem;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "sought-elevate-sec-{label}-{}-{n}",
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

    fn resolve_helper_bin() -> PathBuf {
        if let Some(explicit) = std::env::var_os("SOUGHT_HELPER_BIN") {
            return PathBuf::from(explicit);
        }
        let exe = std::env::current_exe().expect("locate current example executable");
        let candidate = exe
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("sought-helper"))
            .expect("resolve target dir for sought-helper");
        assert!(
            candidate.is_file(),
            "sought-helper binary not found at '{}'; run `cargo build -p sought-elevate --bin sought-helper` first",
            candidate.display()
        );
        candidate
    }

    fn helper_terminates_on_disconnect_and_does_not_inherit_ipc_fds(helper_bin: &Path) {
        let tmp = TempDir::new("disconnect");
        let sock_path = tmp.path().join("helper.sock");
        let listener = bind_private_listener(&sock_path).expect("bind private listener");
        let (extra_a, extra_b) = create_cloexec_socketpair().expect("cloexec socketpair");

        let my_pid = std::process::id();
        let my_starttime = read_proc_starttime(my_pid).expect("proc starttime");

        let mut child = Command::new(helper_bin)
            .arg("--ipc")
            .arg(&sock_path)
            .arg("--parent-pid")
            .arg(my_pid.to_string())
            .arg("--parent-starttime")
            .arg(my_starttime.to_string())
            .arg("--idle-timeout")
            .arg("60")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn sought-helper");

        let (stream, _) = listener.accept().expect("accept helper");
        let child_pid = child.id();

        let parent_targets: Vec<(i32, PathBuf)> = [
            listener.as_raw_fd(),
            extra_a.as_raw_fd(),
            extra_b.as_raw_fd(),
        ]
        .into_iter()
        .map(|fd| {
            let target = std::fs::read_link(format!("/proc/self/fd/{fd}"))
                .expect("readlink parent fd");
            (fd, target)
        })
        .collect();

        let child_fd_dir = format!("/proc/{child_pid}/fd");
        let entries = std::fs::read_dir(&child_fd_dir).expect("read child /proc/<pid>/fd");
        let mut inspected = 0usize;
        for entry in entries.flatten() {
            if let Ok(child_target) = std::fs::read_link(entry.path()) {
                inspected += 1;
                for (fd, parent_target) in &parent_targets {
                    assert_ne!(
                        &child_target,
                        parent_target,
                        "Parent IPC FD {fd} ({parent_target:?}) leaked into child process at {:?}",
                        entry.path()
                    );
                }
            }
        }
        assert!(inspected > 0, "expected to inspect at least one child fd in {child_fd_dir}");

        let probe_file = tmp.path().join("probe.txt");
        std::fs::write(&probe_file, b"ok").unwrap();
        let client = IpcClient::new(Box::new(stream), Duration::from_secs(60)).into_arc();
        let elev = ElevatedFs::new(Arc::clone(&client));
        assert!(elev.exists(&probe_file));

        drop(elev);
        drop(client);

        let deadline = Instant::now() + Duration::from_secs(3);
        let status = loop {
            if let Some(st) = child.try_wait().expect("try_wait") {
                break st;
            }
            assert!(
                Instant::now() < deadline,
                "sought-helper failed to terminate after peer disconnection"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "helper exit status after EOF: {status}");
        drop((extra_a, extra_b));
    }

    fn listener_rejects_unauthorized_same_user_process(helper_bin: &Path) {
        let tmp = TempDir::new("unauth-client");
        let sock_path = tmp.path().join("sought.sock");
        let listener = bind_private_listener(&sock_path).expect("bind listener");

        let current_uid = unsafe { libc::geteuid() };
        let required_uid = if current_uid == 0 { 65534 } else { 0 };

        let my_pid = std::process::id();
        let mut attacker = Command::new(helper_bin)
            .arg("--ipc")
            .arg(&sock_path)
            .arg("--parent-pid")
            .arg(my_pid.to_string())
            .arg("--parent-starttime")
            .arg(read_proc_starttime(my_pid).expect("parent start time").to_string())
            .arg("--idle-timeout")
            .arg("5")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn same-user process");

        let (stream, _) = listener
            .accept()
            .expect("accept connection from same-user process");
        let res = verify_accepted_helper_peer(&stream, required_uid);
        assert!(
            matches!(res, Err(ElevationError::AuthFailed(_))),
            "expected AuthFailed rejecting same-user process, got: {res:?}"
        );
        drop(stream);

        let _ = attacker.wait();
    }

    fn helper_rejects_same_user_impersonator_with_wrong_pid(helper_bin: &Path) {
        let tmp = TempDir::new("unauth-server");
        let sock_path = tmp.path().join("impersonator.sock");
        let listener = bind_private_listener(&sock_path).expect("bind impersonator socket");

        let wrong_expected_pid = 1u32;
        assert_ne!(std::process::id(), wrong_expected_pid);

        let helper = Command::new(helper_bin)
            .arg("--ipc")
            .arg(&sock_path)
            .arg("--parent-pid")
            .arg(wrong_expected_pid.to_string())
            .arg("--parent-starttime")
            .arg(read_proc_starttime(std::process::id()).expect("caller start time").to_string())
            .arg("--idle-timeout")
            .arg("5")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn sought-helper");

        let (stream, _) = listener.accept().expect("accept helper connect");
        let output = helper.wait_with_output().expect("wait helper");
        assert!(
            !output.status.success(),
            "sought-helper MUST fail when peer PID does not match parent_pid"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("Peer PID mismatch"),
            "expected Peer PID mismatch in stderr, got: {stderr}"
        );

        let client = IpcClient::new(Box::new(stream), Duration::from_secs(5));
        assert!(client.call(&Request::Ping).is_err());
    }

    fn safe_elevated_fs_blocks_symlinks_and_protects_recursive_delete() {
        let tmp = TempDir::new("safefs");
        let outside = tmp.path().join("outside");
        let work = tmp.path().join("work");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&work).unwrap();

        let secret = outside.join("secret.txt");
        std::fs::write(&secret, b"confidential").unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();

        let file_link = work.join("file_link");
        let dir_link = work.join("dir_link");
        symlink(&secret, &file_link).unwrap();
        symlink(&outside, &dir_link).unwrap();

        let fs = SafeElevatedFs;

        assert!(fs.open_read(&file_link).is_err());
        assert!(fs.open_read(&dir_link.join("secret.txt")).is_err());
        assert!(fs.create_write(&dir_link.join("pwned.txt")).is_err());
        assert!(!outside.join("pwned.txt").exists());
        assert!(fs.create_file(&file_link).is_err());
        assert!(fs.create_dir(&dir_link.join("evil_dir")).is_err());
        assert!(!outside.join("evil_dir").exists());

        assert!(fs.set_permissions(&file_link, 0o666).is_err());
        let mode_after = std::fs::metadata(&secret).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode_after, 0o600, "symlink target mode must not be altered");

        assert!(fs
            .try_rename(&dir_link.join("secret.txt"), &work.join("stolen.txt"))
            .is_err());
        assert!(secret.exists());
        assert!(fs.open_read(&work.join("../outside/secret.txt")).is_err());

        let legit = work.join("normal.txt");
        {
            let mut w = fs.create_write(&legit).expect("create normal file");
            w.write_all(b"hello").unwrap();
            w.flush().unwrap();
        }
        fs.set_permissions(&legit, 0o640)
            .expect("chmod normal file");
        assert_eq!(fs.get_mode(&legit), Some(0o640));

        fs.remove_dir_all(&work).expect("remove work dir");
        assert!(!work.exists());
        assert!(secret.exists(), "remove_dir_all must NEVER follow dir symlinks");
        assert_eq!(std::fs::read(&secret).unwrap(), b"confidential");
    }

    fn verify_admin_protected_binary_rejects_unprotected_paths() {
        let tmp = TempDir::new("admin-check");
        let fake_bin = tmp.path().join("sought-helper");
        std::fs::write(&fake_bin, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&fake_bin, std::fs::Permissions::from_mode(0o777)).unwrap();

        assert!(
            verify_admin_protected_binary(&fake_bin).is_err(),
            "writable / user-owned helper must be rejected"
        );

        let link_bin = tmp.path().join("link-helper");
        symlink(&fake_bin, &link_bin).unwrap();
        assert!(
            verify_admin_protected_binary(&link_bin).is_err(),
            "symlinked helper must be rejected"
        );

        assert!(verify_admin_protected_binary(Path::new("sought-helper")).is_err());
    }

    pub fn run() {
        let helper_bin = resolve_helper_bin();
        println!("Using sought-helper: {}", helper_bin.display());

        type Check<'a> = (&'static str, Box<dyn FnOnce() + 'a>);
        let checks: Vec<Check<'_>> = vec![
            (
                "helper_terminates_on_disconnect_and_does_not_inherit_ipc_fds",
                Box::new(|| {
                    helper_terminates_on_disconnect_and_does_not_inherit_ipc_fds(&helper_bin)
                }),
            ),
            (
                "listener_rejects_unauthorized_same_user_process",
                Box::new(|| listener_rejects_unauthorized_same_user_process(&helper_bin)),
            ),
            (
                "helper_rejects_same_user_impersonator_with_wrong_pid",
                Box::new(|| helper_rejects_same_user_impersonator_with_wrong_pid(&helper_bin)),
            ),
            (
                "safe_elevated_fs_blocks_symlinks_and_protects_recursive_delete",
                Box::new(safe_elevated_fs_blocks_symlinks_and_protects_recursive_delete),
            ),
            (
                "verify_admin_protected_binary_rejects_unprotected_paths",
                Box::new(verify_admin_protected_binary_rejects_unprotected_paths),
            ),
        ];

        let total = checks.len();
        for (name, check) in checks {
            check();
            println!("  PASS: {name}");
        }
        println!("All {total} Linux elevation security integration checks passed.");
    }
}

#[cfg(target_os = "linux")]
fn main() {
    linux_runner::run();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("security_integration example is Linux-only; skipping.");
}
