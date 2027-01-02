pub mod client;
pub mod elevated_fs;
pub mod macos_policy;
pub mod protocol;
pub mod safe_fs;
pub mod server;
pub mod transport;

pub use client::IpcClient;
pub use elevated_fs::ElevatedFs;

use sought_fs::FileSystem;
#[cfg(any(target_os = "linux", windows, all(target_os = "macos", debug_assertions)))]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Errors returned when attempting to start or connect to an elevated helper session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElevationError {
    /// The user dismissed or cancelled the OS authorization prompt.
    Cancelled,
    /// OS authorization failed (wrong password, denied policy, peer mismatch).
    AuthFailed(String),
    /// Elevation mechanism is unavailable on this system.
    Unavailable(String),
    /// IPC setup or communication failed.
    IpcError(String),
}

impl std::fmt::Display for ElevationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Elevation cancelled by user."),
            Self::AuthFailed(msg) => write!(f, "Authorization failed: {msg}"),
            Self::Unavailable(msg) => write!(f, "Elevation unavailable: {msg}"),
            Self::IpcError(msg) => write!(f, "Elevated helper IPC error: {msg}"),
        }
    }
}

impl std::error::Error for ElevationError {}

/// Live status snapshot of the elevated helper session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ElevationStatus {
    pub active: bool,
    pub idle_remaining: Option<Duration>,
}

impl ElevationStatus {
    /// Whether a cached (reusable, non-one-shot) elevated session is active.
    pub fn has_cached_session(&self) -> bool {
        self.active && self.idle_remaining.is_some()
    }
}

/// Abstract manager for obtaining, monitoring, and dropping an elevated `FileSystem` session.
///
/// Injected via `AppDeps` so UI tests remain 100% hermetic (never invoking `pkexec`, UAC, or `osascript`).
pub trait ElevationManager: Send + Sync {
    /// Return an active elevated `FileSystem`, launching the OS-authorized helper if needed.
    fn ensure_elevated_fs(&self, idle_timeout: Duration) -> Result<Arc<dyn FileSystem>, ElevationError>;
    /// Return the currently warm elevated `FileSystem`, if any, without triggering OS authorization.
    fn active_elevated_fs(&self) -> Option<Arc<dyn FileSystem>>;
    /// Return the cached session status without performing I/O, IPC, or shutdown RPCs.
    fn status(&self) -> ElevationStatus;
    /// Probe live session state (intended for background workers only), evicting and shutting
    /// down any disconnected session outside the session lock, and update the cached status.
    fn refresh_status(&self) -> ElevationStatus {
        self.status()
    }
    /// Immediately terminate the helper session and drop elevated privileges.
    fn drop_privileges(&self);
}

/// Verify that `path` and every ancestor directory up to the filesystem root are
/// administrator-protected (root-owned and non-group/world-writable on Unix; owned by
/// `BUILTIN\Administrators` or `NT AUTHORITY\SYSTEM` on Windows) with no symlinks.
pub fn verify_admin_protected_binary(path: &std::path::Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!(
            "Helper binary path must be absolute: '{}'",
            path.display()
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::{ffi::OsStrExt, fs::{MetadataExt, PermissionsExt}};
        if path.as_os_str().as_bytes().split(|byte| *byte == b'/').any(|part| matches!(part, b"." | b"..")) {
            return Err("The helper path must have canonical components".into());
        }

        let meta = std::fs::symlink_metadata(path)
            .map_err(|e| format!("Cannot stat helper '{}': {e}", path.display()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(format!(
                "Helper '{}' must be a regular non-symlink binary",
                path.display()
            ));
        }
        if meta.uid() != 0 {
            return Err(format!(
                "Helper '{}' is owned by UID {} (must be root / UID 0)",
                path.display(),
                meta.uid()
            ));
        }
        if (meta.permissions().mode() & 0o022) != 0 {
            return Err(format!(
                "Helper '{}' is group- or world-writable (mode {:04o})",
                path.display(),
                meta.permissions().mode() & 0o7777
            ));
        }

        #[cfg(target_os = "macos")]
        crate::safe_fs::verify_macos_acl(path)?;

        // Verify every ancestor directory up to `/` is also root-owned, non-symlink,
        // and not group- or world-writable.
        let mut cur = path.parent();
        while let Some(dir) = cur {
            let dmeta = std::fs::symlink_metadata(dir)
                .map_err(|e| format!("Cannot stat helper ancestor '{}': {e}", dir.display()))?;
            if dmeta.file_type().is_symlink() || !dmeta.is_dir() {
                return Err(format!(
                    "Helper ancestor '{}' must be a real directory (not a symlink)",
                    dir.display()
                ));
            }
            if dmeta.uid() != 0 {
                return Err(format!(
                    "Helper ancestor '{}' is owned by UID {} (must be root / UID 0)",
                    dir.display(),
                    dmeta.uid()
                ));
            }
            let mode = dmeta.permissions().mode();
            #[cfg(target_os = "macos")]
            let administrator_writable = dir == std::path::Path::new("/Applications") && dmeta.gid() == 80;
            #[cfg(not(target_os = "macos"))]
            let administrator_writable = false;
            if mode & 0o002 != 0 || (mode & 0o020 != 0 && !administrator_writable) {
                return Err(format!(
                    "Helper ancestor '{}' is group- or world-writable (mode {:04o})",
                    dir.display(),
                    dmeta.permissions().mode() & 0o7777
                ));
            }
            #[cfg(target_os = "macos")]
            crate::safe_fs::verify_macos_acl(dir)?;
            cur = dir.parent().filter(|p| *p != dir);
        }
        Ok(())
    }

    #[cfg(windows)]
    {
        transport::verify_windows_admin_protected_binary(path)
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err("Admin-protected helper verification is not implemented on this platform".into())
    }
}

/// Resolve the helper binary location:
/// - **Production (`!debug_assertions`)**: checks administrator-installed system paths first
///   (`/usr/libexec/sought-helper`, `/usr/lib/sought/sought-helper` on Linux) and **requires**
///   [`verify_admin_protected_binary`] to pass before invoking any helper binary (rejecting
///   user-writable sibling binaries or directories).
/// - **Development (`debug_assertions`)**: allows local `cargo run` sibling or self-re-exec
///   (`current_exe() --elevated-helper`) binaries.
#[cfg(any(target_os = "linux", windows, all(target_os = "macos", debug_assertions)))]
pub(crate) fn resolve_helper_invocation() -> Result<(PathBuf, Vec<&'static str>), ElevationError> {
    let exe = std::env::current_exe()
        .map_err(|e| ElevationError::Unavailable(format!("Cannot locate current executable: {e}")))?;
    let bin_name = if cfg!(windows) {
        "sought-helper.exe"
    } else {
        "sought-helper"
    };

    #[cfg(all(target_os = "linux", not(debug_assertions)))]
    let mut candidate_err: Option<String> = None;

    #[cfg(all(target_os = "linux", not(debug_assertions)))]
    for candidate in ["/usr/libexec/sought-helper", "/usr/lib/sought/sought-helper"] {
        let p = PathBuf::from(candidate);
        if p.symlink_metadata().is_ok_and(|m| m.is_file()) {
            match verify_admin_protected_binary(&p) {
                Ok(()) => return Ok((p, Vec::new())),
                Err(err) => {
                    candidate_err.get_or_insert(err);
                }
            }
        }
    }

    if let Some(dir) = exe.parent() {
        let sibling = dir.join(bin_name);
        if sibling.symlink_metadata().is_ok_and(|m| m.is_file()) {
            if !cfg!(debug_assertions) {
                verify_admin_protected_binary(&sibling).map_err(ElevationError::AuthFailed)?;
            }
            return Ok((sibling, Vec::new()));
        }
    }

    if !cfg!(debug_assertions)
        && let Err(err) = verify_admin_protected_binary(&exe)
    {
        #[cfg(all(target_os = "linux", not(debug_assertions)))]
        let err = candidate_err.unwrap_or(err);
        return Err(ElevationError::AuthFailed(err));
    }

    Ok((exe, vec!["--elevated-helper"]))
}

#[derive(Default)]
struct SessionSlot {
    active: Option<(Arc<IpcClient>, Arc<dyn FileSystem>)>,
    one_shots: Vec<std::sync::Weak<IpcClient>>,
    generation: u64,
    status: ElevationStatus,
}

/// Production elevation sessions backed by OS authorization.
#[derive(Default)]
pub struct SystemElevationManager {
    session: Mutex<SessionSlot>,
    authorization: Mutex<()>,
}

impl SystemElevationManager {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SystemElevationManager {
    fn warm_session(&self, generation: u64) -> Result<Option<Arc<dyn FileSystem>>, ElevationError> {
        let lock_error = |_| ElevationError::IpcError("Elevation state is unavailable".into());
        let Some((client, fs)) = ({
            let session = self.session.lock().map_err(lock_error)?;
            if session.generation != generation {
                return Err(ElevationError::Cancelled);
            }
            session.active.clone()
        }) else {
            return Ok(None);
        };
        let alive = client.is_alive();
        let session = self.session.lock().map_err(lock_error)?;
        if session.generation != generation {
            return Err(ElevationError::Cancelled);
        }
        Ok((alive && session.active.as_ref().is_some_and(|(current, _)| Arc::ptr_eq(current, &client))).then_some(fs))
    }
}

impl ElevationManager for SystemElevationManager {
    fn ensure_elevated_fs(&self, idle_timeout: Duration) -> Result<Arc<dyn FileSystem>, ElevationError> {
        let start_generation = self.session.lock()
            .map_err(|_| ElevationError::IpcError("Elevation state is unavailable".into()))?.generation;
        let idle_timeout = idle_timeout.min(Duration::from_secs(crate::server::MAX_IDLE_TIMEOUT_SECS));
        if !idle_timeout.is_zero() && let Some(fs) = self.warm_session(start_generation)? {
            return Ok(fs);
        }
        let _authorization = self.authorization.lock()
            .map_err(|_| ElevationError::IpcError("Elevation authorization is unavailable".into()))?;
        if !idle_timeout.is_zero() {
            if let Some(fs) = self.warm_session(start_generation)? {
                return Ok(fs);
            }
        } else {
            let session = self.session.lock()
                .map_err(|_| ElevationError::IpcError("Elevation state is unavailable".into()))?;
            if session.generation != start_generation {
                return Err(ElevationError::Cancelled);
            }
        }

        let stream = transport::spawn_and_connect(idle_timeout)?;
        let client = IpcClient::new(stream, idle_timeout).into_arc();
        let fs: Arc<dyn FileSystem> = Arc::new(ElevatedFs::new(Arc::clone(&client)));
        let mut session = self.session.lock().map_err(|_| ElevationError::IpcError("Elevation state is unavailable".into()))?;
        if session.generation != start_generation {
            return Err(ElevationError::Cancelled);
        }
        if idle_timeout.is_zero() {
            session.one_shots.retain(|client| client.strong_count() > 0);
            session.one_shots.push(Arc::downgrade(&client));
            session.status.active = true;
        } else {
            session.active = Some((client, Arc::clone(&fs)));
            session.status = ElevationStatus {
                active: true,
                idle_remaining: Some(idle_timeout),
            };
        }
        Ok(fs)
    }

    fn active_elevated_fs(&self) -> Option<Arc<dyn FileSystem>> {
        let session = self.session.lock().ok()?;
        session.active.as_ref().and_then(|(client, fs)| client.is_usable_cached().then(|| Arc::clone(fs)))
    }

    fn status(&self) -> ElevationStatus {
        self.session.lock().map(|session| session.status).unwrap_or_default()
    }

    fn refresh_status(&self) -> ElevationStatus {
        let (existing, one_shots) = match self.session.lock() {
            Ok(session) => (
                session.active.as_ref().map(|(client, _)| Arc::clone(client)),
                session
                    .one_shots
                    .iter()
                    .filter_map(|client| client.upgrade())
                    .collect::<Vec<_>>(),
            ),
            Err(_) => return ElevationStatus::default(),
        };
        if let Some(client) = existing.as_ref() {
            client.flush_pending_closes();
        }
        for client in &one_shots {
            client.flush_pending_closes();
        }
        let idle_remaining = existing.as_ref().and_then(|client| client.idle_remaining());
        let Ok(mut session) = self.session.lock() else {
            return ElevationStatus::default();
        };
        let same_cached_session = match (&existing, &session.active) {
            (Some(old), Some((current, _))) => Arc::ptr_eq(old, current),
            (None, None) => true,
            _ => false,
        };
        session.one_shots.retain(|client| client.upgrade().is_some_and(|client| client.is_usable_cached()));
        if same_cached_session {
            if idle_remaining.is_none() {
                session.active = None;
            }
            session.status = ElevationStatus {
                active: idle_remaining.is_some() || !session.one_shots.is_empty(),
                idle_remaining,
            };
        }
        session.status
    }

    fn drop_privileges(&self) {
        let mut session = self.session.lock().unwrap_or_else(|err| err.into_inner());
        session.generation = session.generation.wrapping_add(1);
        session.status = ElevationStatus::default();
        if let Some((client, _)) = session.active.take() {
            client.revoke();
        }
        for client in session.one_shots.drain(..).filter_map(|client| client.upgrade()) {
            client.revoke();
        }
    }
}

/// Deterministic in-memory [`ElevationManager`] for hermetic unit and E2E tests.
pub struct MockElevationManager {
    elevated_fs: Arc<dyn FileSystem>,
    active: Mutex<bool>,
    idle_remaining: Mutex<Option<Duration>>,
}

impl MockElevationManager {
    pub fn new(elevated_fs: Arc<dyn FileSystem>) -> Self {
        Self {
            elevated_fs,
            active: Mutex::new(false),
            idle_remaining: Mutex::new(None),
        }
    }
}

impl ElevationManager for MockElevationManager {
    fn ensure_elevated_fs(&self, idle_timeout: Duration) -> Result<Arc<dyn FileSystem>, ElevationError> {
        if !idle_timeout.is_zero() {
            *self.active.lock().unwrap() = true;
            *self.idle_remaining.lock().unwrap() = Some(idle_timeout);
        }
        Ok(Arc::clone(&self.elevated_fs))
    }

    fn active_elevated_fs(&self) -> Option<Arc<dyn FileSystem>> {
        self.active
            .lock()
            .unwrap()
            .then(|| Arc::clone(&self.elevated_fs))
    }

    fn status(&self) -> ElevationStatus {
        let active = *self.active.lock().unwrap();
        ElevationStatus {
            active,
            idle_remaining: if active {
                *self.idle_remaining.lock().unwrap()
            } else {
                None
            },
        }
    }

    fn drop_privileges(&self) {
        let mut active = self.active.lock().unwrap();
        if *active {
            *active = false;
            *self.idle_remaining.lock().unwrap() = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use sought_fs::MockFs;
    #[cfg(unix)]
    use std::io::{Read, Write};
    #[cfg(unix)]
    use std::path::Path;

    #[cfg(unix)]
    fn socket_pair() -> (std::os::unix::net::UnixStream, std::os::unix::net::UnixStream) {
        std::os::unix::net::UnixStream::pair().expect("unix socketpair")
    }

    #[cfg(unix)]
    #[test]
    fn elevated_fs_roundtrip_over_ipc() {
        let mock = Arc::new(MockFs::new(true));
        mock.add_file("/secret/hello.txt", b"hello elevated".as_slice());
        mock.deny_read("/secret");
        mock.deny_write("/secret");
        let server_fs = mock.bypass_permissions_clone();

        let (client_sock, server_sock) = socket_pair();
        let server_thread = std::thread::spawn(move || {
            server::serve_connection(server_sock, server_fs, Duration::from_secs(10));
        });

        let client = IpcClient::new(Box::new(client_sock), Duration::from_secs(10)).into_arc();
        let elev = ElevatedFs::new(Arc::clone(&client));

        // Directory listing
        let entries = elev.read_directory(Path::new("/secret")).unwrap();
        assert!(entries.iter().any(|e| e.display_file_name() == "hello.txt"));

        // Streaming read
        let mut buf = Vec::new();
        elev.open_read(Path::new("/secret/hello.txt"))
            .unwrap()
            .read_to_end(&mut buf)
            .unwrap();
        assert_eq!(buf, b"hello elevated");

        let mut reader = elev.open_read_seek(Path::new("/secret/hello.txt")).unwrap().unwrap();
        assert_eq!(reader.seek(std::io::SeekFrom::End(-8)).unwrap(), 6);
        assert_eq!(reader.seek(std::io::SeekFrom::Current(-1)).unwrap(), 5);
        let mut suffix = Vec::new();
        reader.read_to_end(&mut suffix).unwrap();
        assert_eq!(suffix, b" elevated");

        // Streaming write
        let mut w = elev.create_write(Path::new("/secret/out.txt")).unwrap();
        w.write_all(b"written").unwrap();
        w.flush().unwrap();
        drop(w);
        assert_eq!(mock.read_file_bytes(Path::new("/secret/out.txt")).as_deref(), Some(b"written".as_slice()));

        // Chmod
        elev.set_permissions(Path::new("/secret/out.txt"), 0o640).unwrap();
        assert_eq!(elev.get_mode(Path::new("/secret/out.txt")), Some(0o640));

        let source = Path::new("/secret/out.txt");
        let taken = Path::new("/secret/hello.txt");
        assert!(elev.try_rename_noreplace(source, taken).is_err());
        assert_eq!(mock.read_file_bytes(taken).unwrap(), b"hello elevated");
        let destination = Path::new("/secret/renamed.txt");
        assert!(elev.try_rename_noreplace(source, destination).unwrap());
        assert_eq!(mock.read_file_bytes(destination).unwrap(), b"written");

        // Shutdown cleanly
        client.call(&protocol::Request::Shutdown).unwrap();
        server_thread.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn revoking_a_session_wakes_an_in_flight_rpc() {
        let (client_socket, mut server_socket) = socket_pair();
        let client = IpcClient::new(Box::new(client_socket), Duration::from_secs(10)).into_arc();
        let (ready, request_received) = std::sync::mpsc::channel();
        let (release, server_released) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let frame = protocol::read_frame(&mut server_socket).unwrap();
            assert_eq!(protocol::decode_request(&frame).unwrap(), protocol::Request::Ping);
            ready.send(()).unwrap();
            server_released.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let (completed, result) = std::sync::mpsc::channel();
        let worker_client = Arc::clone(&client);
        let worker = std::thread::spawn(move || {
            completed.send(worker_client.call(&protocol::Request::Ping)).unwrap();
        });

        request_received.recv_timeout(Duration::from_secs(5)).unwrap();
        client.revoke();
        let response = result.recv_timeout(Duration::from_secs(2));
        release.send(()).unwrap();
        server.join().unwrap();
        worker.join().unwrap();
        assert!(response.unwrap().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn elevated_rpc_stages_then_rechecks_move_source() {
        use sought_fs::{CommitOutcome, ExpectedDestination, RequestContext, WriteDestination};

        let mock = Arc::new(MockFs::new(true));
        let source = Path::new("/source");
        let target = Path::new("/target");
        mock.add_file(source, b"source");
        mock.add_file(target, b"old");
        let (client_socket, server_socket) = socket_pair();
        let server_fs = Arc::clone(&mock);
        let server = std::thread::spawn(move || {
            server::serve_connection(server_socket, server_fs, Duration::from_secs(10));
        });
        let client = IpcClient::new(Box::new(client_socket), Duration::from_secs(10)).into_arc();
        let elevated = ElevatedFs::new(Arc::clone(&client));
        let context = RequestContext::default();
        let source_stamp = elevated.move_source_stamp(source).unwrap().unwrap();
        let WriteDestination::File(Some(revision)) = elevated.inspect_write_destination(target, &context).unwrap() else {
            panic!("expected destination revision");
        };
        let expected = ExpectedDestination::Replace(revision);
        let mut stage = elevated.begin_staged_write(target, &context).unwrap();
        stage.write_all(b"discard").unwrap();
        stage.abort().unwrap();
        assert_eq!(mock.read_file_bytes(target).unwrap(), b"old");
        let mut stage = elevated.begin_staged_write(target, &context).unwrap();
        stage.write_all(b"source").unwrap();
        assert!(matches!(stage.commit(&expected, &context), CommitOutcome::Committed { .. }));
        assert_eq!(mock.read_file_bytes(target).unwrap(), b"source");

        mock.add_file(source, b"replacement");
        assert!(elevated.remove_copied_source(source, &source_stamp).is_err());
        let current = elevated.move_source_stamp(source).unwrap().unwrap();
        elevated.remove_copied_source(source, &current).unwrap();
        assert!(!mock.exists(source));
        let source_fs = Arc::new(MockFs::new(false));
        source_fs.add_file("/input", b"streamed through the transfer operation");
        let target_fs = Arc::new(elevated);
        let copied = sought_fs::start_copy_to(
            source_fs, target_fs.clone(), Path::new("/input").to_path_buf(),
            Path::new("/copied").to_path_buf(),
        ).wait();
        assert_eq!(copied.state, sought_fs::FileOpState::Completed);
        assert_eq!(mock.read_file_bytes(Path::new("/copied")).unwrap(), b"streamed through the transfer operation");
        for index in 0..300 {
            mock.add_file(format!("/directory/{index}"), b"");
        }
        let entries = target_fs.read_directory_unsorted(Path::new("/directory")).unwrap();
        assert_eq!(entries.iter().filter(|entry| entry.kind == sought_fs::EntryKind::File).count(), 300);
        client.call(&protocol::Request::Shutdown).unwrap();
        server.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_shot_mode_serves_multi_request_preview_and_exits_on_drop() {
        let mock = Arc::new(MockFs::new(true));
        mock.add_file("/a.txt", b"preview-body".as_slice());

        let (client_sock, server_sock) = socket_pair();
        let server_thread = std::thread::spawn(move || {
            server::serve_connection(server_sock, mock, Duration::ZERO);
        });

        let client = IpcClient::new(Box::new(client_sock), Duration::ZERO).into_arc();
        let elev = ElevatedFs::new(Arc::clone(&client));

        // Multi-request preview workflow: file_size -> open_read -> read -> close -> follow-up stat.
        assert_eq!(elev.file_size(Path::new("/a.txt")).unwrap(), 12);
        let mut reader = elev.open_read(Path::new("/a.txt")).unwrap();
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).unwrap();
        assert_eq!(buf, b"preview-body");
        drop(reader);
        assert!(elev.exists(Path::new("/a.txt")));

        // Dropping the last handle closes the client transport.
        drop(elev);
        drop(client);
        server_thread.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_shot_mode_exits_after_explicit_shutdown() {
        let mock = Arc::new(MockFs::new(true));
        mock.add_file("/a.txt", b"one".as_slice());

        let (client_sock, server_sock) = socket_pair();
        let server_thread = std::thread::spawn(move || {
            server::serve_connection(server_sock, mock, Duration::ZERO);
        });

        let client = IpcClient::new(Box::new(client_sock), Duration::ZERO).into_arc();
        let elev = ElevatedFs::new(Arc::clone(&client));

        // Multiple RPCs within the same user operation succeed.
        assert!(elev.exists(Path::new("/a.txt")));
        elev.create_file(Path::new("/b.txt")).unwrap();

        // Explicit shutdown ends the one-shot session immediately.
        client.call(&protocol::Request::Shutdown).unwrap();
        assert!(elev.create_file(Path::new("/c.txt")).is_err());

        server_thread.join().unwrap();
    }

    #[test]
    fn helper_args_parse_idle_timeout_zero() {
        let args = server::HelperArgs::parse([
            "--ipc".to_string(),
            "/tmp/test.sock".to_string(),
            "--parent-pid".to_string(),
            "42".to_string(),
            "--idle-timeout".to_string(),
            "0".to_string(),
        ])
        .unwrap();
        assert_eq!(args.ipc_endpoint, "/tmp/test.sock");
        assert_eq!(args.parent_pid, 42);
        assert_eq!(args.idle_timeout_secs, 0);
    }

    #[test]
    fn helper_mode_parses_xpc_flag() {
        let mode = server::HelperMode::parse(["--xpc".to_string()]).unwrap();
        assert_eq!(mode, server::HelperMode::Xpc);
    }

    #[test]
    fn system_manager_drop_increments_generation_and_clears_cached_status() {
        let mgr = SystemElevationManager::new();
        mgr.session.lock().unwrap().status = ElevationStatus {
            active: true,
            idle_remaining: Some(Duration::from_secs(30)),
        };
        assert_eq!(mgr.session.lock().unwrap().generation, 0);

        mgr.drop_privileges();

        assert_eq!(mgr.session.lock().unwrap().generation, 1);
        assert_eq!(mgr.status(), ElevationStatus::default());
    }

    #[cfg(unix)]
    #[test]
    fn system_manager_refresh_status_evicts_disconnected_session() {
        let (client_sock, server_sock) = socket_pair();
        drop(server_sock);

        let client = IpcClient::new(Box::new(client_sock), Duration::from_secs(30)).into_arc();
        let mgr = SystemElevationManager::new();
        {
            let mut guard = mgr.session.lock().unwrap();
            guard.active = Some((Arc::clone(&client), Arc::new(ElevatedFs::new(client))));
        }
        mgr.session.lock().unwrap().status = ElevationStatus {
            active: true,
            idle_remaining: Some(Duration::from_secs(30)),
        };

        // Cached status stays unchanged until a worker calls `refresh_status()`.
        assert!(mgr.status().active);
        assert_eq!(mgr.refresh_status(), ElevationStatus::default());
        assert!(!mgr.status().active);
        assert!(mgr.session.lock().unwrap().active.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn elevated_session_expires_after_inactivity_without_new_requests() {
        let mock = Arc::new(MockFs::new(true));
        let (client_sock, server_sock) = socket_pair();

        let start = std::time::Instant::now();
        let server_thread = std::thread::spawn(move || {
            server::serve_connection(server_sock, mock, Duration::from_millis(150));
        });

        let client = IpcClient::new(Box::new(client_sock), Duration::from_millis(150)).into_arc();
        assert!(client.call(&protocol::Request::Ping).is_ok());

        // Remain completely silent while keeping the socket open.
        server_thread.join().expect("server thread exited cleanly");
        let elapsed = start.elapsed();
        assert!(
            elapsed >= Duration::from_millis(120) && elapsed < Duration::from_secs(3),
            "expected idle expiry around 150ms, elapsed: {elapsed:?}"
        );

        // Client detects disconnection and subsequent RPC fails.
        assert!(!client.is_alive());
        assert!(client.call(&protocol::Request::Ping).is_err());
    }
}
