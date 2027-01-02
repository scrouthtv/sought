use crate::client::ByteStream;
use crate::ElevationError;
use std::time::Duration;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

/// Connect to the parent's authenticated IPC endpoint from inside the elevated helper.
pub fn connect_as_helper(
    endpoint: &str,
    parent_pid: u32,
    parent_starttime: Option<u64>,
) -> Result<Box<dyn ByteStream>, String> {
    #[cfg(target_os = "linux")]
    return linux::connect_as_helper(endpoint, parent_pid, parent_starttime);
    #[cfg(target_os = "macos")]
    {
        let _ = parent_starttime;
        macos::connect_as_helper(endpoint, parent_pid)
    }
    #[cfg(windows)]
    {
        windows::connect_as_helper(endpoint, parent_pid, parent_starttime)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (endpoint, parent_pid, parent_starttime);
        Err("Privilege elevation is not supported on this platform".into())
    }
}

/// Harden Windows DLL search order on helper startup.
#[cfg(windows)]
pub(crate) fn harden_windows_dll_search() {
    windows::harden_dll_search_order();
}

/// Verify a helper binary and its parent directories are administrator-protected on Windows.
#[cfg(windows)]
pub(crate) fn verify_windows_admin_protected_binary(path: &std::path::Path) -> Result<(), String> {
    windows::verify_admin_protected_binary(path)
}

/// Run the Linux system D-Bus Polkit helper service (`org.sought.Helper`).
#[cfg(target_os = "linux")]
pub fn run_polkit_dbus_service() -> Result<(), String> {
    linux::run_polkit_dbus_service()
}

/// Run the macOS privileged XPC Mach service (`org.sought.helper`).
#[cfg(target_os = "macos")]
pub fn run_xpc_service() -> Result<(), String> {
    macos::run_xpc_service()
}

/// Spawn or connect to the elevated helper using OS-native authorization and return an authenticated stream.
pub fn spawn_and_connect(
    idle_timeout: Duration,
) -> Result<Box<dyn ByteStream>, ElevationError> {
    #[cfg(target_os = "linux")]
    return linux::spawn_and_connect(idle_timeout);
    #[cfg(target_os = "macos")]
    return macos::spawn_and_connect(idle_timeout);
    #[cfg(windows)]
    {
        let (helper_bin, extra_args) = crate::resolve_helper_invocation()?;
        windows::spawn_and_connect(&helper_bin, &extra_args, idle_timeout)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = idle_timeout;
        Err(ElevationError::Unavailable(
            "Privilege elevation is not supported on this platform".into(),
        ))
    }
}

/// Ensure `FD_CLOEXEC` is set on `fd` so child processes cannot inherit the IPC channel.
#[cfg(unix)]
pub fn set_cloexec(fd: std::os::unix::io::RawFd) -> Result<(), String> {
    // SAFETY: valid fcntl F_GETFD / F_SETFD calls on an open file descriptor.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 {
        return Err(format!(
            "fcntl(F_GETFD) failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    if (flags & libc::FD_CLOEXEC) == 0 {
        let rc = unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
        if rc < 0 {
            return Err(format!(
                "fcntl(F_SETFD, FD_CLOEXEC) failed: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

#[cfg(any(target_os = "linux", all(target_os = "macos", debug_assertions)))]
pub(crate) fn private_socket_dir() -> Result<tempfile::TempDir, ElevationError> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .prefix("sought-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .map_err(|error| ElevationError::IpcError(format!("Create private socket directory: {error}")))
}

/// Bind a non-inheritable Unix listener in a caller-owned private directory.
#[cfg(any(target_os = "linux", all(target_os = "macos", debug_assertions)))]
pub fn bind_private_listener(
    sock_path: &std::path::Path,
) -> Result<std::os::unix::net::UnixListener, ElevationError> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::io::AsRawFd;

    let listener = std::os::unix::net::UnixListener::bind(sock_path)
        .map_err(|e| ElevationError::IpcError(format!("Failed to bind socket: {e}")))?;
    set_cloexec(listener.as_raw_fd()).map_err(ElevationError::IpcError)?;
    std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| ElevationError::IpcError(format!("Failed to chmod socket: {e}")))?;
    Ok(listener)
}

#[cfg(any(target_os = "linux", all(target_os = "macos", debug_assertions)))]
pub(crate) fn reap_child(child: std::process::Child) -> Result<(), ElevationError> {
    use std::sync::{Arc, Mutex};
    let child = Arc::new(Mutex::new(Some(child)));
    let child_to_reap = Arc::clone(&child);
    if let Err(error) = std::thread::Builder::new().name("sought-helper-reaper".into()).spawn(move || {
        if let Some(mut child) = child_to_reap.lock().unwrap().take() {
            let _ = child.wait();
        }
    }) {
        if let Some(mut child) = child.lock().unwrap().take() && child.kill().is_ok() {
            let _ = child.wait();
        }
        return Err(ElevationError::IpcError(format!("Cannot schedule helper cleanup: {error}")));
    }
    Ok(())
}

#[cfg(any(target_os = "linux", all(target_os = "macos", debug_assertions)))]
pub(crate) fn accept_with_child_wait(
    listener: &std::os::unix::net::UnixListener,
    child: &mut std::process::Child,
    timeout: Duration,
    on_child_exit: impl Fn(std::process::ExitStatus) -> Option<ElevationError>,
) -> Result<std::os::unix::net::UnixStream, ElevationError> {
    use std::os::unix::io::AsRawFd;
    use std::time::Instant;

    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                set_cloexec(stream.as_raw_fd()).map_err(ElevationError::IpcError)?;
                let _ = stream.set_nonblocking(false);
                return Ok(stream);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted && Instant::now() < deadline => continue,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                if let Ok(Some(status)) = child.try_wait()
                    && let Some(err) = on_child_exit(status)
                {
                    return Err(err);
                }
                if Instant::now() >= deadline {
                    if child.kill().is_ok() {
                        let _ = child.wait();
                    }
                    return Err(ElevationError::AuthFailed(
                        "Timed out waiting for elevated helper".into(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
                return Err(ElevationError::IpcError(format!("Accept failed: {err}")));
            }
        }
    }
}
