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
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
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
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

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
            if (dmeta.permissions().mode() & 0o022) != 0 {
                return Err(format!(
                    "Helper ancestor '{}' is group- or world-writable (mode {:04o})",
                    dir.display(),
                    dmeta.permissions().mode() & 0o7777
                ));
            }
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
pub fn resolve_helper_invocation() -> Result<(PathBuf, Vec<&'static str>), ElevationError> {
    let exe = std::env::current_exe()
        .map_err(|e| ElevationError::Unavailable(format!("Cannot locate current executable: {e}")))?;
    let bin_name = if cfg!(windows) {
        "sought-helper.exe"
    } else {
        "sought-helper"
    };

    #[cfg(target_os = "linux")]
    for candidate in ["/usr/libexec/sought-helper", "/usr/lib/sought/sought-helper"] {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            if !cfg!(debug_assertions) {
                verify_admin_protected_binary(&p).map_err(ElevationError::AuthFailed)?;
            }
            return Ok((p, Vec::new()));
        }
    }

    if let Some(dir) = exe.parent() {
        let sibling = dir.join(bin_name);
        if sibling.is_file() {
            if !cfg!(debug_assertions) {
                verify_admin_protected_binary(&sibling).map_err(ElevationError::AuthFailed)?;
            }
            return Ok((sibling, Vec::new()));
        }
    }

    if !cfg!(debug_assertions) {
        verify_admin_protected_binary(&exe).map_err(ElevationError::AuthFailed)?;
    }

    Ok((exe, vec!["--elevated-helper"]))
}

#[derive(Default)]
struct SessionSlot {
    client: Option<Arc<IpcClient>>,
    /// Incremented on every `drop_privileges()` call so an in-flight `ensure_elevated_fs()`
    /// never resurrects a session that was dropped while OS authorization was running.
    generation: u64,
}

/// Production [`ElevationManager`] backed by OS-native caller authentication and the elevated helper.
#[derive(Default)]
pub struct SystemElevationManager {
    session: Mutex<SessionSlot>,
    cached_status: Mutex<ElevationStatus>,
}

impl SystemElevationManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn set_cached_status(&self, status: ElevationStatus) {
        *self.cached_status.lock().unwrap() = status;
    }

    fn clear_if_same(&self, target: &Arc<IpcClient>) -> Option<Arc<IpcClient>> {
        let mut guard = self.session.lock().unwrap();
        if guard
            .client
            .as_ref()
            .is_some_and(|cur| Arc::ptr_eq(cur, target))
        {
            let stale = guard.client.take();
            self.set_cached_status(ElevationStatus::default());
            stale
        } else {
            None
        }
    }
}

impl ElevationManager for SystemElevationManager {
    fn ensure_elevated_fs(&self, idle_timeout: Duration) -> Result<Arc<dyn FileSystem>, ElevationError> {
        if idle_timeout.is_zero() {
            // One-shot mode is strictly scoped to a single user operation: never cache or
            // share it across operations. Dropping the returned handle shuts down the helper.
            let (helper_bin, extra_args) = resolve_helper_invocation()?;
            let stream = transport::spawn_and_connect(&helper_bin, &extra_args, idle_timeout)?;
            let client = IpcClient::new(stream, idle_timeout).into_arc();
            return Ok(Arc::new(ElevatedFs::new(client)));
        }

        // Snapshot existing session and generation under a short lock; perform all I/O,
        // shutdown RPCs, helper validation, and OS authorization outside the lock.
        let (start_gen, existing) = {
            let guard = self.session.lock().unwrap();
            (guard.generation, guard.client.as_ref().map(Arc::clone))
        };

        if let Some(client) = existing {
            if client.is_alive() {
                self.set_cached_status(ElevationStatus {
                    active: true,
                    idle_remaining: client.idle_remaining(),
                });
                return Ok(Arc::new(ElevatedFs::new(client)));
            }
            if let Some(stale) = self.clear_if_same(&client) {
                stale.shutdown();
            }
        }

        let (helper_bin, extra_args) = resolve_helper_invocation()?;
        let stream = transport::spawn_and_connect(&helper_bin, &extra_args, idle_timeout)?;
        let client = IpcClient::new(stream, idle_timeout).into_arc();

        let cancelled = {
            let mut guard = self.session.lock().unwrap();
            if guard.generation != start_gen {
                true
            } else {
                guard.client = Some(Arc::clone(&client));
                self.set_cached_status(ElevationStatus {
                    active: true,
                    idle_remaining: Some(idle_timeout),
                });
                false
            }
        };

        if cancelled {
            client.shutdown();
            return Err(ElevationError::Cancelled);
        }

        Ok(Arc::new(ElevatedFs::new(client)))
    }

    fn active_elevated_fs(&self) -> Option<Arc<dyn FileSystem>> {
        let client = {
            let guard = self.session.lock().unwrap();
            guard.client.as_ref().map(Arc::clone)?
        };
        if client.is_alive() {
            Some(Arc::new(ElevatedFs::new(client)))
        } else {
            None
        }
    }

    fn status(&self) -> ElevationStatus {
        *self.cached_status.lock().unwrap()
    }

    fn refresh_status(&self) -> ElevationStatus {
        let client = {
            let guard = self.session.lock().unwrap();
            guard.client.as_ref().map(Arc::clone)
        };
        let Some(client) = client else {
            let status = ElevationStatus::default();
            self.set_cached_status(status);
            return status;
        };
        if client.is_alive() {
            let status = ElevationStatus {
                active: true,
                idle_remaining: client.idle_remaining(),
            };
            self.set_cached_status(status);
            status
        } else {
            if let Some(stale) = self.clear_if_same(&client) {
                stale.shutdown();
            }
            ElevationStatus::default()
        }
    }

    fn drop_privileges(&self) {
        let stale = {
            let mut guard = self.session.lock().unwrap();
            guard.generation = guard.generation.wrapping_add(1);
            self.set_cached_status(ElevationStatus::default());
            guard.client.take()
        };
        if let Some(client) = stale {
            client.shutdown();
        }
    }
}

/// Deterministic in-memory [`ElevationManager`] for hermetic unit and E2E tests.
pub struct MockElevationManager {
    elevated_fs: Arc<dyn FileSystem>,
    next_error: Mutex<Option<ElevationError>>,
    active: Mutex<bool>,
    idle_remaining: Mutex<Option<Duration>>,
    spawn_count: AtomicUsize,
    drop_count: AtomicUsize,
}

impl MockElevationManager {
    pub fn new(elevated_fs: Arc<dyn FileSystem>) -> Self {
        Self {
            elevated_fs,
            next_error: Mutex::new(None),
            active: Mutex::new(false),
            idle_remaining: Mutex::new(None),
            spawn_count: AtomicUsize::new(0),
            drop_count: AtomicUsize::new(0),
        }
    }

    /// Force the next call to `ensure_elevated_fs` to fail with `err`.
    pub fn fail_next_with(&self, err: ElevationError) {
        *self.next_error.lock().unwrap() = Some(err);
    }

    pub fn spawn_count(&self) -> usize {
        self.spawn_count.load(Ordering::SeqCst)
    }

    pub fn drop_count(&self) -> usize {
        self.drop_count.load(Ordering::SeqCst)
    }
}

impl ElevationManager for MockElevationManager {
    fn ensure_elevated_fs(&self, idle_timeout: Duration) -> Result<Arc<dyn FileSystem>, ElevationError> {
        if let Some(err) = self.next_error.lock().unwrap().take() {
            return Err(err);
        }
        let mut active = self.active.lock().unwrap();
        if !*active {
            self.spawn_count.fetch_add(1, Ordering::SeqCst);
            *active = true;
        }
        *self.idle_remaining.lock().unwrap() = Some(idle_timeout);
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
            self.drop_count.fetch_add(1, Ordering::SeqCst);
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

        // Streaming write
        let mut w = elev.create_write(Path::new("/secret/out.txt")).unwrap();
        w.write_all(b"written").unwrap();
        w.flush().unwrap();
        drop(w);
        assert_eq!(mock.read_file_bytes(Path::new("/secret/out.txt")).as_deref(), Some(b"written".as_slice()));

        // Chmod
        elev.set_permissions(Path::new("/secret/out.txt"), 0o640).unwrap();
        assert_eq!(elev.get_mode(Path::new("/secret/out.txt")), Some(0o640));

        // Shutdown cleanly
        client.shutdown();
        server_thread.join().unwrap();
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

        // Dropping the last handle for this user operation automatically sends Shutdown.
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
        client.shutdown();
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
    fn system_manager_status_returns_cached_value_without_locking_session() {
        let mgr = SystemElevationManager::new();
        let expected = ElevationStatus {
            active: true,
            idle_remaining: Some(Duration::from_secs(42)),
        };
        mgr.set_cached_status(expected);

        // Hold the session mutex to prove `status()` never touches it or performs IPC.
        let _guard = mgr.session.lock().unwrap();
        assert_eq!(mgr.status(), expected);
    }

    #[test]
    fn system_manager_drop_increments_generation_and_clears_cached_status() {
        let mgr = SystemElevationManager::new();
        mgr.set_cached_status(ElevationStatus {
            active: true,
            idle_remaining: Some(Duration::from_secs(30)),
        });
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
            guard.client = Some(client);
        }
        mgr.set_cached_status(ElevationStatus {
            active: true,
            idle_remaining: Some(Duration::from_secs(30)),
        });

        // Cached status stays unchanged until a worker calls `refresh_status()`.
        assert!(mgr.status().active);
        assert_eq!(mgr.refresh_status(), ElevationStatus::default());
        assert!(!mgr.status().active);
        assert!(mgr.session.lock().unwrap().client.is_none());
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
