//! Cross-process security integration tests for `sought-elevate`.
//!
//! Runs completely unprivileged (no root, no `pkexec`, no OS auth UI) using isolated
//! temporary directories and the workspace's own `sought-helper` binary.

#![cfg(target_os = "linux")]

use sought_elevate::protocol::Request;
use sought_elevate::safe_fs::SafeElevatedFs;
use sought_elevate::transport::linux::{
    bind_private_listener, create_cloexec_socketpair, read_proc_starttime,
    verify_accepted_helper_peer,
};
use sought_elevate::{
    server, verify_admin_protected_binary, ElevatedFs, ElevationError, IpcClient,
};
use sought_fs::{FileSystem, MockFs};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::net::UnixStream;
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

const HELPER_BIN: &str = env!("CARGO_BIN_EXE_sought-helper");

/// 1. Inactivity expiry: an elevated session MUST actively close on its own after
///    `idle_timeout` even when the client keeps the socket open and sends zero frames.
#[test]
fn elevated_session_expires_after_inactivity_without_new_requests() {
    let mock = Arc::new(MockFs::new(true));
    let (client_sock, server_sock) = UnixStream::pair().expect("socketpair");

    let start = Instant::now();
    let server_thread = std::thread::spawn(move || {
        server::serve_connection(server_sock, mock, Duration::from_millis(150));
    });

    let client = IpcClient::new(Box::new(client_sock), Duration::from_millis(150)).into_arc();
    assert!(client.call(&Request::Ping).is_ok());

    // Remain completely silent while keeping the socket open.
    server_thread.join().expect("server thread exited cleanly");
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_millis(120) && elapsed < Duration::from_secs(3),
        "expected idle expiry around 150ms, elapsed: {elapsed:?}"
    );

    // Client detects disconnection and subsequent RPC fails.
    assert!(!client.is_alive());
    assert!(client.call(&Request::Ping).is_err());
}

/// 2. Disconnection termination + non-inheritable IPC handles across `execve`:
///    Spawns a real `sought-helper` child process, verifies IPC works, verifies the parent's
///    IPC FDs were NOT inherited into `/proc/<child>/fd/`, and verifies `sought-helper` exits
///    immediately when the parent disconnects without sending `Shutdown`.
#[test]
fn helper_terminates_on_disconnect_and_does_not_inherit_ipc_fds() {
    let tmp = TempDir::new("disconnect");
    let sock_path = tmp.path().join("helper.sock");
    let listener = bind_private_listener(&sock_path).expect("bind private listener");
    let (extra_a, extra_b) = create_cloexec_socketpair().expect("cloexec socketpair");

    let my_pid = std::process::id();
    let my_starttime = read_proc_starttime(my_pid).expect("proc starttime");

    let mut child = Command::new(HELPER_BIN)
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

    // Verify none of our CLOEXEC IPC socket inodes were inherited across execve by the child
    // process. Compare `/proc/<pid>/fd/*` symlink targets (e.g. `socket:[12345]`) rather than
    // raw integer FD numbers, because the child allocates its own independent FDs at low numbers.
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
    if let Ok(entries) = std::fs::read_dir(&child_fd_dir) {
        for entry in entries.flatten() {
            if let Ok(child_target) = std::fs::read_link(entry.path()) {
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
    }

    // Verify live cross-process RPC succeeds.
    let probe_file = tmp.path().join("probe.txt");
    std::fs::write(&probe_file, b"ok").unwrap();
    let client = IpcClient::new(Box::new(stream), Duration::from_secs(60)).into_arc();
    let elev = ElevatedFs::new(Arc::clone(&client));
    assert!(elev.exists(&probe_file));

    // Abruptly disconnect without sending Request::Shutdown.
    drop(elev);
    drop(client);

    // Helper must detect EOF and exit promptly (well before the 60s idle timeout).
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

/// 3. Unauthorized connection from another process running as the SAME user:
///    A separate OS process running as the same user connects to our listener,
///    and `verify_accepted_helper_peer` MUST reject it when it does not carry
///    the required privileged UID (e.g. UID 0).
#[test]
fn listener_rejects_unauthorized_same_user_process() {
    let tmp = TempDir::new("unauth-client");
    let sock_path = tmp.path().join("sought.sock");
    let listener = bind_private_listener(&sock_path).expect("bind listener");

    // Pick a required UID different from the current process's UID (normally 0 when unprivileged).
    let current_uid = unsafe { libc::geteuid() };
    let required_uid = if current_uid == 0 { 65534 } else { 0 };

    // Spawn a SEPARATE OS process running as the SAME user attempting to connect to our socket.
    let my_pid = std::process::id();
    let mut attacker = Command::new(HELPER_BIN)
        .arg("--ipc")
        .arg(&sock_path)
        .arg("--parent-pid")
        .arg(my_pid.to_string())
        .arg("--idle-timeout")
        .arg("5")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn same-user process");

    let (stream, _) = listener.accept().expect("accept connection from same-user process");
    let res = verify_accepted_helper_peer(&stream, required_uid);
    assert!(
        matches!(res, Err(ElevationError::AuthFailed(_))),
        "expected AuthFailed rejecting same-user process, got: {res:?}"
    );
    drop(stream);

    let _ = attacker.wait();
}

/// 4. Unauthorized peer impersonation from another process running as the SAME user:
///    Our listener (running as the same user!) has PID `P1`, while `sought-helper` is told
///    to trust only a DIFFERENT PID (`parent_pid != P1`). Even though the listener runs as
///    the exact same user, `sought-helper` MUST reject it via kernel `SO_PEERCRED` PID check
///    and exit with non-zero status without serving any RPC.
#[test]
fn helper_rejects_same_user_impersonator_with_wrong_pid() {
    let tmp = TempDir::new("unauth-server");
    let sock_path = tmp.path().join("impersonator.sock");
    let listener = bind_private_listener(&sock_path).expect("bind impersonator socket");

    // PID 1 (init) is guaranteed to differ from our test process's PID.
    let wrong_expected_pid = 1u32;
    assert_ne!(std::process::id(), wrong_expected_pid);

    let helper = Command::new(HELPER_BIN)
        .arg("--ipc")
        .arg(&sock_path)
        .arg("--parent-pid")
        .arg(wrong_expected_pid.to_string())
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

    // Even if the impersonator tries to send an RPC frame, the helper has already closed it.
    let client = IpcClient::new(Box::new(stream), Duration::from_secs(5));
    assert!(client.call(&Request::Ping).is_err());
}

/// 5. Symlink and TOCTOU race protections in `SafeElevatedFs`:
///    Verifies symlinks on leaf and intermediate path components are rejected for read,
///    write, mkdir, rename, chmod, and never followed during recursive `remove_dir_all`.
#[test]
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

    // Refuses reading a leaf symlink or through a symlinked directory.
    assert!(fs.open_read(&file_link).is_err());
    assert!(fs.open_read(&dir_link.join("secret.txt")).is_err());

    // Refuses writing/creating through a symlinked directory or over a symlink.
    assert!(fs.create_write(&dir_link.join("pwned.txt")).is_err());
    assert!(!outside.join("pwned.txt").exists());
    assert!(fs.create_file(&file_link).is_err());
    assert!(fs.create_dir(&dir_link.join("evil_dir")).is_err());
    assert!(!outside.join("evil_dir").exists());

    // Refuses chmod on a symlink and leaves the symlink target's mode untouched.
    assert!(fs.set_permissions(&file_link, 0o666).is_err());
    let mode_after = std::fs::metadata(&secret).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode_after, 0o600, "symlink target mode must not be altered");

    // Refuses rename through a symlinked parent.
    assert!(fs.try_rename(&dir_link.join("secret.txt"), &work.join("stolen.txt")).is_err());
    assert!(secret.exists());

    // Refuses non-canonical `..` traversal components.
    assert!(fs.open_read(&work.join("../outside/secret.txt")).is_err());

    // Legitimate non-symlink file operations succeed cleanly.
    let legit = work.join("normal.txt");
    {
        let mut w = fs.create_write(&legit).expect("create normal file");
        w.write_all(b"hello").unwrap();
        w.flush().unwrap();
    }
    fs.set_permissions(&legit, 0o640).expect("chmod normal file");
    assert_eq!(fs.get_mode(&legit), Some(0o640));

    // Recursive `remove_dir_all` on `work` removes the symlinks themselves WITHOUT deleting
    // anything inside `outside`!
    fs.remove_dir_all(&work).expect("remove work dir");
    assert!(!work.exists());
    assert!(secret.exists(), "remove_dir_all must NEVER follow dir symlinks");
    assert_eq!(std::fs::read(&secret).unwrap(), b"confidential");
}

/// 6. Administrator-protected helper binary verification rejects user-owned, writable,
///    and symlinked helper paths.
#[test]
fn verify_admin_protected_binary_rejects_unprotected_paths() {
    let tmp = TempDir::new("admin-check");
    let fake_bin = tmp.path().join("sought-helper");
    std::fs::write(&fake_bin, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&fake_bin, std::fs::Permissions::from_mode(0o777)).unwrap();

    // World-writable (and non-root-owned when unprivileged) must be rejected.
    assert!(
        verify_admin_protected_binary(&fake_bin).is_err(),
        "writable / user-owned helper must be rejected"
    );

    // Symlink to a binary must be rejected.
    let link_bin = tmp.path().join("link-helper");
    symlink(&fake_bin, &link_bin).unwrap();
    assert!(
        verify_admin_protected_binary(&link_bin).is_err(),
        "symlinked helper must be rejected"
    );

    // Relative paths must be rejected.
    assert!(verify_admin_protected_binary(Path::new("sought-helper")).is_err());
}
