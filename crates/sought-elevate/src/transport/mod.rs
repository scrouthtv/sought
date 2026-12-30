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
        let _ = parent_starttime;
        windows::connect_as_helper(endpoint, parent_pid)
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
    helper_bin: &std::path::Path,
    extra_args: &[&str],
    idle_timeout: Duration,
) -> Result<Box<dyn ByteStream>, ElevationError> {
    #[cfg(target_os = "linux")]
    return linux::spawn_and_connect(helper_bin, extra_args, idle_timeout);
    #[cfg(target_os = "macos")]
    return macos::spawn_and_connect(helper_bin, extra_args, idle_timeout);
    #[cfg(windows)]
    return windows::spawn_and_connect(helper_bin, extra_args, idle_timeout);
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (helper_bin, extra_args, idle_timeout);
        Err(ElevationError::Unavailable(
            "Privilege elevation is not supported on this platform".into(),
        ))
    }
}
