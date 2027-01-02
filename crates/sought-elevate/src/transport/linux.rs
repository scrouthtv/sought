pub use super::{bind_private_listener, set_cloexec};
use super::{accept_with_child_wait, private_socket_dir};
use crate::client::ByteStream;
use crate::safe_fs::SafeElevatedFs;
use crate::server;
use crate::ElevationError;
use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

const HELPER_BUS_NAME: &str = "org.sought.Helper";
const HELPER_OBJECT_PATH: &str = "/org/sought/Helper";
const POLKIT_ACTION_ID: &str = "org.sought.helper.fs";
const POLKIT_ALLOW_USER_INTERACTION: u32 = 1;
const DBUS_SYSTEM_SERVICE_FILE: &str = "/usr/share/dbus-1/system-services/org.sought.Helper.service";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerCred {
    pub pid: i32,
    pub uid: u32,
}

pub fn peer_cred(stream: &UnixStream) -> Result<PeerCred, String> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: valid fd, valid ucred buffer and length pointer.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(format!(
            "SO_PEERCRED failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(PeerCred {
        pid: cred.pid,
        uid: cred.uid,
    })
}

/// Create an anonymous `AF_UNIX` `SOCK_STREAM | SOCK_CLOEXEC` socketpair.
///
/// Note: `SO_PEERCRED` on a `socketpair` reflects the credentials at creation time,
/// not the credentials of a later holder after FD passing. Do **not** use `SO_PEERCRED`
/// on a passed socketpair for authentication; bind authorization directly to the D-Bus
/// `header.sender()` Polkit check that created and returned this socketpair.
pub fn create_cloexec_socketpair() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [-1 as RawFd; 2];
    // SAFETY: valid 2-element array passed to socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0).
    let rc = unsafe {
        libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC,
            0,
            fds.as_mut_ptr(),
        )
    };
    if rc != 0 {
        return Err(format!(
            "socketpair(SOCK_STREAM | SOCK_CLOEXEC) failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: socketpair succeeded and returned two newly owned file descriptors.
    unsafe { Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
}

/// Read field 22 (`starttime`, in clock ticks since boot) from `/proc/<pid>/stat`.
///
/// Correctly handles process names (`comm`) containing spaces or parentheses by
/// splitting after the last `')'`.
pub fn read_proc_starttime(pid: u32) -> Option<u64> {
    let content = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat_starttime(&content)
}

pub(crate) fn parse_proc_stat_starttime(stat: &str) -> Option<u64> {
    let rparen = stat.rfind(')')?;
    let after = stat.get(rparen + 2..)?;
    // Field 3 (`state`) is index 0 after `") "`, so field 22 (`starttime`) is index 19.
    after.split_whitespace().nth(19)?.parse::<u64>().ok()
}

/// Open a Linux `pidfd` for `parent_pid` and verify its `/proc/<pid>/stat` start time
/// **after** opening the `pidfd` to eliminate PID-reuse races.
///
/// Spawns a watchdog thread polling `pidfd` (`POLLIN`) that exits the helper immediately
/// if the parent process dies.
fn attach_parent_pidfd_watchdog(
    parent_pid: u32,
    expected_starttime: Option<u64>,
) -> Result<(), String> {
    if parent_pid == 0 {
        return Ok(());
    }

    // SAFETY: pidfd_open(pid, 0) syscall; returns a new fd or -1 on error (e.g. ENOSYS on < 5.3).
    let raw_pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, parent_pid as libc::pid_t, 0u32) };
    if raw_pidfd < 0 {
        let err = std::io::Error::last_os_error();
        // If the kernel predates pidfd_open (ENOSYS), still verify starttime if provided.
        if err.raw_os_error() == Some(libc::ENOSYS) {
            if let Some(expected) = expected_starttime {
                let actual = read_proc_starttime(parent_pid).ok_or_else(|| {
                    format!("Parent process {parent_pid} no longer exists")
                })?;
                if actual != expected {
                    return Err(format!(
                        "Parent PID {parent_pid} was reused (starttime {actual} != {expected})"
                    ));
                }
            }
            return Ok(());
        }
        return Err(format!("pidfd_open({parent_pid}) failed: {err}"));
    }

    let pidfd = unsafe { OwnedFd::from_raw_fd(raw_pidfd as RawFd) };
    set_cloexec(pidfd.as_raw_fd())?;

    // Verify start time *after* acquiring pidfd so the pidfd is guaranteed to pin the exact
    // process instance (immune to PID reuse).
    if let Some(expected) = expected_starttime {
        let actual = read_proc_starttime(parent_pid)
            .ok_or_else(|| format!("Parent process {parent_pid} exited during handshake"))?;
        if actual != expected {
            return Err(format!(
                "Parent PID {parent_pid} was reused (starttime {actual} != {expected})"
            ));
        }
    }

    std::thread::spawn(move || {
        let mut pfd = libc::pollfd {
            fd: pidfd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            // SAFETY: valid single pollfd struct; blocks until parent process exits.
            let rc = unsafe { libc::poll(&mut pfd, 1, -1) };
            if rc < 0 {
                if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                break;
            }
            if rc > 0 {
                // Parent process has exited — terminate helper immediately.
                std::process::exit(0);
            }
        }
    });

    Ok(())
}

// --- Primary path: System D-Bus Polkit Service (`org.sought.Helper`) ---

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PolkitAttemptError {
    /// Service is not installed / not activatable / system bus unavailable -> safe to fall back.
    ServiceUnavailable(String),
    /// User dismissed or cancelled the Polkit prompt -> NEVER fall back to pkexec.
    Cancelled,
    /// Polkit explicitly denied authorization -> NEVER fall back to pkexec.
    Denied(String),
    /// IPC / FD handling error after authorization -> do not silently mask with pkexec.
    IpcError(String),
}

/// Strictly decide whether a Polkit D-Bus failure may fall back to `pkexec`.
///
/// - **Never** falls back when Polkit denied authorization, the user cancelled, or IPC failed.
/// - **Never** falls back in release builds if the system Polkit D-Bus service manifest is
///   already installed on disk.
pub(crate) fn should_fallback_to_pkexec_with_installed(
    err: &PolkitAttemptError,
    service_manifest_installed: bool,
    is_debug: bool,
) -> bool {
    if !matches!(err, PolkitAttemptError::ServiceUnavailable(_)) {
        return false;
    }
    if !is_debug && service_manifest_installed {
        return false;
    }
    true
}

pub(crate) fn should_fallback_to_pkexec(err: &PolkitAttemptError) -> bool {
    let installed = Path::new(DBUS_SYSTEM_SERVICE_FILE).is_file();
    should_fallback_to_pkexec_with_installed(err, installed, cfg!(debug_assertions))
}

const MAX_SESSIONS: usize = 16;
const MAX_PENDING_PER_SENDER: usize = 4;
const POLKIT_AUTH_TIMEOUT: Duration = Duration::from_secs(120);

struct SessionPermit(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for SessionPermit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

struct SenderPendingPermit {
    counts: Arc<std::sync::Mutex<HashMap<String, usize>>>,
    sender: String,
}

impl Drop for SenderPendingPermit {
    fn drop(&mut self) {
        let mut counts = self.counts.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = counts.get_mut(&self.sender) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&self.sender);
            }
        }
    }
}

struct PolkitHelperService {
    conn: zbus::Connection,
    sessions: Arc<std::sync::atomic::AtomicUsize>,
    pending_authorization: Arc<std::sync::atomic::AtomicUsize>,
    pending_by_sender: Arc<std::sync::Mutex<HashMap<String, usize>>>,
}

#[zbus::interface(name = "org.sought.Helper")]
impl PolkitHelperService {
    /// Authorize the actual D-Bus caller via Polkit (`system-bus-name` subject from
    /// `header.sender()`, never a client-supplied PID/UID) and return one end of a fresh
    /// `SOCK_CLOEXEC` socketpair bound exclusively to this authorized session.
    async fn open_session(
        &self,
        idle_timeout_secs: u64,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
        let sender = header
            .sender()
            .ok_or_else(|| zbus::fdo::Error::AuthFailed("Missing D-Bus sender".into()))?;

        let sender_key = sender.as_str().to_owned();
        {
            let mut by_sender = self.pending_by_sender.lock().unwrap_or_else(|e| e.into_inner());
            let entry = by_sender.entry(sender_key.clone()).or_insert(0);
            if *entry >= MAX_PENDING_PER_SENDER {
                return Err(zbus::fdo::Error::LimitsExceeded("Too many pending elevation requests for caller".into()));
            }
            *entry += 1;
        }
        let _sender_permit = SenderPendingPermit {
            counts: Arc::clone(&self.pending_by_sender),
            sender: sender_key,
        };

        use std::sync::atomic::Ordering;
        self.pending_authorization.try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
            (count < MAX_SESSIONS).then_some(count + 1)
        }).map_err(|_| zbus::fdo::Error::LimitsExceeded("Too many pending elevation requests".into()))?;
        let authorization = SessionPermit(Arc::clone(&self.pending_authorization));

        // Call org.freedesktop.PolicyKit1.Authority.CheckAuthorization using the kernel-verified
        // D-Bus unique bus name (`system-bus-name`).
        let mut subject_details: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        subject_details.insert("name", zbus::zvariant::Value::from(sender.as_str()));
        let subject = ("system-bus-name", subject_details);
        let details: HashMap<&str, &str> = HashMap::new();

        let reply = self
            .conn
            .call_method(
                Some("org.freedesktop.PolicyKit1"),
                "/org/freedesktop/PolicyKit1/Authority",
                Some("org.freedesktop.PolicyKit1.Authority"),
                "CheckAuthorization",
                &(
                    subject,
                    POLKIT_ACTION_ID,
                    details,
                    POLKIT_ALLOW_USER_INTERACTION,
                    "",
                ),
            )
            .await
            .map_err(|e| {
                zbus::fdo::Error::Failed(format!("Polkit CheckAuthorization call failed: {e}"))
            })?;

        let (is_authorized, _is_challenge, auth_details): (bool, bool, HashMap<String, String>) =
            reply.body().deserialize().map_err(|e| {
                zbus::fdo::Error::Failed(format!("Failed to decode Polkit response: {e}"))
            })?;

        if !is_authorized {
            if auth_details
                .get("polkit.dismissed")
                .is_some_and(|v| v == "true")
            {
                return Err(zbus::fdo::Error::AuthFailed("polkit.dismissed".into()));
            }
            return Err(zbus::fdo::Error::AccessDenied(
                "Polkit authorization denied".into(),
            ));
        }

        drop(authorization);
        self.sessions
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_SESSIONS).then_some(count + 1)
            })
            .map_err(|_| zbus::fdo::Error::LimitsExceeded("Too many elevation sessions".into()))?;
        let permit = SessionPermit(Arc::clone(&self.sessions));

        // Authorization succeeded: create a fresh CLOEXEC socketpair bound strictly to this
        // single session and serve LocalFs exclusively on the server end.
        let (server_fd, client_fd) = create_cloexec_socketpair()
            .map_err(|e| zbus::fdo::Error::Failed(format!("socketpair failed: {e}")))?;

        let server_stream = unsafe { UnixStream::from_raw_fd(server_fd.into_raw_fd()) };
        let idle_timeout = server::clamp_idle_timeout(idle_timeout_secs);
        std::thread::Builder::new().name("sought-elevated-session".into()).spawn(move || {
            let _permit = permit;
            server::serve_connection(server_stream, Arc::new(SafeElevatedFs), idle_timeout);
        }).map_err(|error| zbus::fdo::Error::Failed(format!("Could not start elevation session: {error}")))?;

        Ok(zbus::zvariant::OwnedFd::from(client_fd))
    }
}

pub fn run_polkit_dbus_service() -> Result<(), String> {
    let conn = zbus::blocking::connection::Builder::system()
        .and_then(|builder| builder.method_timeout(POLKIT_AUTH_TIMEOUT).build())
        .map_err(|e| format!("Failed to connect to system D-Bus: {e}"))?;
    let service = PolkitHelperService {
        conn: conn.inner().clone(),
        sessions: Default::default(),
        pending_authorization: Default::default(),
        pending_by_sender: Default::default(),
    };
    conn.object_server()
        .at(HELPER_OBJECT_PATH, service)
        .map_err(|e| format!("Failed to export {HELPER_OBJECT_PATH}: {e}"))?;
    conn.request_name(HELPER_BUS_NAME)
        .map_err(|e| format!("Failed to acquire bus name {HELPER_BUS_NAME}: {e}"))?;

    // The object server dispatches requests on its executor. Observe connection
    // termination here so the service can be activated again by D-Bus.
    for message in zbus::blocking::MessageIterator::from(&conn) {
        message.map_err(|error| format!("System D-Bus connection failed: {error}"))?;
    }
    Err("System D-Bus connection closed".into())
}

fn try_open_polkit_session(idle_timeout: Duration) -> Result<Box<dyn ByteStream>, PolkitAttemptError> {
    let conn = zbus::blocking::connection::Builder::system()
        .and_then(|builder| builder.method_timeout(POLKIT_AUTH_TIMEOUT + Duration::from_secs(5)).build())
        .map_err(|e| PolkitAttemptError::ServiceUnavailable(format!("System D-Bus unavailable: {e}")))?;

    let reply = conn
        .call_method(
            Some(HELPER_BUS_NAME),
            HELPER_OBJECT_PATH,
            Some(HELPER_BUS_NAME),
            "OpenSession",
            &(idle_timeout.as_secs(),),
        )
        .map_err(|err| classify_dbus_error(&err))?;

    let owned_fd: zbus::zvariant::OwnedFd = reply
        .body()
        .deserialize()
        .map_err(|e| PolkitAttemptError::IpcError(format!("Failed to receive session FD: {e}")))?;

    let std_fd: OwnedFd = owned_fd.into();
    set_cloexec(std_fd.as_raw_fd()).map_err(PolkitAttemptError::IpcError)?;
    let stream = unsafe { UnixStream::from_raw_fd(std_fd.into_raw_fd()) };
    Ok(Box::new(stream))
}

fn classify_dbus_error(err: &zbus::Error) -> PolkitAttemptError {
    if let zbus::Error::MethodError(name, detail, _) = err {
        let name_str = name.as_str();
        let detail_str = detail.as_deref().unwrap_or("");
        if name_str == "org.freedesktop.DBus.Error.ServiceUnknown"
            || name_str == "org.freedesktop.DBus.Error.NameHasNoOwner"
            || name_str == "org.freedesktop.DBus.Error.Spawn.ServiceNotFound"
        {
            return PolkitAttemptError::ServiceUnavailable(format!("{name_str}: {detail_str}"));
        }
        if name_str == "org.freedesktop.DBus.Error.AuthFailed"
            && detail_str.contains("polkit.dismissed")
        {
            return PolkitAttemptError::Cancelled;
        }
        if name_str == "org.freedesktop.DBus.Error.AccessDenied"
            || name_str == "org.freedesktop.DBus.Error.AuthFailed"
            || name_str == "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired"
            || name_str.starts_with("org.freedesktop.PolicyKit1.")
        {
            return PolkitAttemptError::Denied(if detail_str.is_empty() {
                format!("Polkit authorization denied ({name_str})")
            } else {
                detail_str.to_string()
            });
        }
        // Any other method error (e.g. Failed, NoReply, Timeout) after reaching the service
        // must NOT trigger a downgrade fallback to pkexec.
        return PolkitAttemptError::IpcError(format!("{name_str}: {detail_str}"));
    }
    // Non-MethodError after connecting to the system bus must NOT downgrade to pkexec.
    PolkitAttemptError::IpcError(err.to_string())
}

// --- Fallback path (portable / cargo run): `pkexec` + `SO_PEERCRED` + `pidfd_open` ---

pub fn connect_as_helper(
    endpoint: &str,
    parent_pid: u32,
    parent_starttime: Option<u64>,
) -> Result<Box<dyn ByteStream>, String> {
    let starttime = parent_starttime.filter(|time| *time > 0)
        .ok_or_else(|| "Missing or invalid parent start time".to_string())?;
    if parent_pid == 0 {
        return Err("Missing parent PID".into());
    }
    let stream = UnixStream::connect(endpoint)
        .map_err(|e| format!("Failed to connect to '{endpoint}': {e}"))?;
    set_cloexec(stream.as_raw_fd())?;

    let cred = peer_cred(&stream)?;
    if let Some(raw) = std::env::var_os("PKEXEC_UID") {
        let expected = raw.to_str().and_then(|value| value.parse::<u32>().ok())
            .ok_or_else(|| "Invalid PKEXEC_UID".to_string())?;
        if cred.uid != expected {
            return Err(format!("Peer UID mismatch (got {}, expected {expected})", cred.uid));
        }
    }
    if cred.pid <= 0 || cred.pid as u32 != parent_pid {
        return Err(format!(
            "Peer PID mismatch (got {}, expected {parent_pid})",
            cred.pid
        ));
    }

    // Pin the exact parent process lifetime via pidfd_open + /proc/<pid>/stat starttime check
    // so PID reuse cannot spoof the parent and the helper exits immediately if sought dies.
    attach_parent_pidfd_watchdog(parent_pid, Some(starttime))?;

    Ok(Box::new(stream))
}

pub fn spawn_and_connect(
    idle_timeout: Duration,
) -> Result<Box<dyn ByteStream>, ElevationError> {
    // 1. Primary path: System D-Bus Polkit service (`org.sought.Helper`).
    match try_open_polkit_session(idle_timeout) {
        Ok(stream) => return Ok(stream),
        Err(err) if should_fallback_to_pkexec(&err) => {
            // System D-Bus helper is not installed (e.g. `cargo run` / portable binary) -> pkexec fallback.
        }
        Err(PolkitAttemptError::Cancelled) => return Err(ElevationError::Cancelled),
        Err(PolkitAttemptError::Denied(msg)) => return Err(ElevationError::AuthFailed(msg)),
        Err(PolkitAttemptError::IpcError(msg)) => return Err(ElevationError::IpcError(msg)),
        Err(PolkitAttemptError::ServiceUnavailable(msg)) => {
            return Err(ElevationError::Unavailable(msg));
        }
    }

    // 2. Portable fallback: `pkexec` + `0600` CLOEXEC Unix socket + `SO_PEERCRED` + `pidfd_open`.
    let (helper_bin, extra_args) = crate::resolve_helper_invocation()?;
    spawn_via_pkexec(&helper_bin, &extra_args, idle_timeout)
}

/// Verify an accepted helper peer on the un-elevated `sought` listener side.
///
/// Rejects any peer whose kernel-verified UID does not match `expected_uid` (normally `0` / root).
pub fn verify_accepted_helper_peer(
    stream: &UnixStream,
    expected_uid: u32,
) -> Result<PeerCred, ElevationError> {
    let cred = peer_cred(stream).map_err(ElevationError::IpcError)?;
    if cred.uid != expected_uid {
        return Err(ElevationError::AuthFailed(format!(
            "Elevated helper connected with unauthorized UID {} (expected {expected_uid})",
            cred.uid
        )));
    }
    Ok(cred)
}

fn spawn_via_pkexec(
    helper_bin: &Path,
    extra_args: &[&str],
    idle_timeout: Duration,
) -> Result<Box<dyn ByteStream>, ElevationError> {
    let socket_dir = private_socket_dir()?;
    let sock_path = socket_dir.path().join("ipc");

    let listener = bind_private_listener(&sock_path)?;
    listener
        .set_nonblocking(true)
        .map_err(|e| ElevationError::IpcError(format!("Failed to set nonblocking socket: {e}")))?;

    let my_pid = std::process::id();
    let my_starttime = read_proc_starttime(my_pid)
        .ok_or_else(|| ElevationError::IpcError("Unable to identify the calling process".into()))?;

    let pkexec_bin = ["/usr/bin/pkexec", "/bin/pkexec"]
        .into_iter().find(|candidate| Path::new(candidate).is_file())
        .ok_or_else(|| ElevationError::Unavailable("Polkit pkexec is not installed".into()))?;
    let mut cmd = Command::new(pkexec_bin);
    // Strip dynamic-linker and shell-injection env vars as defense-in-depth.
    for var in [
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "LD_AUDIT",
        "LD_ORIGIN_PATH",
        "GCONV_PATH",
        "IFS",
    ] {
        cmd.env_remove(var);
    }
    cmd.arg(helper_bin);
    for arg in extra_args {
        cmd.arg(arg);
    }
    cmd.arg("--ipc")
        .arg(&sock_path)
        .arg("--parent-pid")
        .arg(my_pid.to_string());
    cmd.arg("--parent-starttime").arg(my_starttime.to_string());
    cmd.arg("--idle-timeout")
        .arg(idle_timeout.as_secs().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let mut child = cmd.spawn().map_err(|e| {
        ElevationError::Unavailable(format!("Could not invoke pkexec (Polkit): {e}"))
    })?;

    let stream = accept_with_child_wait(
        &listener,
        &mut child,
        Duration::from_secs(120),
        |status| {
            Some(match status.code() {
                Some(126) => ElevationError::Cancelled,
                Some(127) => ElevationError::AuthFailed(
                    "Polkit authentication failed or helper was rejected".into(),
                ),
                other => ElevationError::AuthFailed(format!(
                    "Elevated helper exited before connecting (code: {other:?})"
                )),
            })
        },
    );
    let stream = stream?;
    super::reap_child(child)?;
    verify_accepted_helper_peer(&stream, 0)?;
    Ok(Box::new(stream))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloexec_socketpair_sets_fd_cloexec_on_both_ends() {
        let (a, b) = create_cloexec_socketpair().expect("socketpair");
        for fd in [a.as_raw_fd(), b.as_raw_fd()] {
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            assert!(flags >= 0, "F_GETFD should succeed");
            assert_ne!(
                flags & libc::FD_CLOEXEC,
                0,
                "FD_CLOEXEC must be set on socketpair fd"
            );
        }
    }

    #[test]
    fn proc_stat_starttime_handles_spaces_and_parens_in_comm() {
        let sample = "1234 (my (weird) proc) S 1 1234 1234 0 -1 4194304 100 0 0 0 10 20 0 0 20 0 1 0 987654 12345 100 18446744073709551615";
        assert_eq!(parse_proc_stat_starttime(sample), Some(987654));
        assert!(read_proc_starttime(std::process::id()).is_some());
    }

    #[test]
    fn never_falls_back_to_pkexec_on_polkit_denial_or_cancel() {
        assert!(!should_fallback_to_pkexec_with_installed(
            &PolkitAttemptError::Cancelled,
            false,
            true
        ));
        assert!(!should_fallback_to_pkexec_with_installed(
            &PolkitAttemptError::Denied("denied".into()),
            false,
            true
        ));
        assert!(!should_fallback_to_pkexec_with_installed(
            &PolkitAttemptError::IpcError("fd err".into()),
            false,
            true
        ));
        assert!(should_fallback_to_pkexec_with_installed(
            &PolkitAttemptError::ServiceUnavailable("ServiceUnknown".into()),
            false,
            true
        ));
        // Release build with installed system service must NEVER downgrade to pkexec.
        assert!(!should_fallback_to_pkexec_with_installed(
            &PolkitAttemptError::ServiceUnavailable("ServiceUnknown".into()),
            true,
            false
        ));
    }
}
