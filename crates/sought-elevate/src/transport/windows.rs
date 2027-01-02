use crate::client::ByteStream;
use crate::ElevationError;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, SetHandleInformation, ERROR_ACCESS_DENIED, ERROR_CANCELLED,
    ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, FILETIME, GENERIC_READ, HANDLE, HANDLE_FLAG_INHERIT,
    INVALID_HANDLE_VALUE, LUID, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
    GetSecurityInfo, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, AdjustTokenPrivileges, DACL_SECURITY_INFORMATION,
    EqualSid, GetAce, IsWellKnownSid, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_SHARE_DELETE, FILE_WRITE_ATTRIBUTES,
    FILE_WRITE_DATA, FILE_APPEND_DATA, FILE_WRITE_EA, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
    ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::LibraryLoader::{
    SetDefaultDllDirectories, SetDllDirectoryW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetProcessId, GetProcessTimes, OpenProcess, OpenProcessToken,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

const SDDL_REVISION_1: u32 = 1;
const CONNECT_TIMEOUT_MS: u32 = 120_000;
const INFINITE_MS: u32 = u32::MAX;

pub(crate) fn to_wide_nul(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn to_wide(s: &str) -> Vec<u16> {
    to_wide_nul(std::ffi::OsStr::new(s))
}

/// Harden DLL search order on helper startup so user-writable directories / CWD can never
/// hijack DLL loading into the elevated process.
pub(crate) fn harden_dll_search_order() {
    let empty = [0u16; 1];
    // SAFETY: standard Win32 process-wide DLL search hardening calls.
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        SetDllDirectoryW(empty.as_ptr());
    }
}

struct LocalAllocation(*mut std::ffi::c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

fn trusted_sid(sid: PSID, installer: PSID) -> bool {
    !sid.is_null()
        && unsafe {
            IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
                || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                || EqualSid(sid, installer) != 0
        }
}

/// Check the installed executable and the directories that control its pathname.
pub(crate) fn verify_admin_protected_binary(path: &Path) -> Result<(), String> {
    verify_protected_path(path, Some(false), false)
}

pub(crate) fn verify_protected_directory(path: &Path) -> Result<(), String> {
    verify_protected_path(path, Some(true), false)
}

pub(crate) fn verify_protected_entry(path: &Path) -> Result<(), String> {
    verify_protected_path(path, None, false)
}

pub(crate) fn verify_private_stage_parent(path: &Path) -> Result<(), String> {
    verify_protected_path(path, Some(true), true)
}

fn verify_protected_path(path: &Path, leaf_directory: Option<bool>, private_stage_parent: bool) -> Result<(), String> {
    use std::path::{Component, Prefix};
    if !matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    ) {
        return Err("Administrator-protected paths require a local Windows volume".into());
    }
    if !path.is_absolute() {
        return Err(format!("Helper binary path must be absolute: '{}'", path.display()));
    }
    if path.components().any(|c| matches!(c, Component::CurDir | Component::ParentDir)) {
        return Err("The helper path must have canonical components".into());
    }
    let installer_name = to_wide("S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464");
    let mut installer = LocalAllocation(std::ptr::null_mut());
    if unsafe { ConvertStringSidToSidW(installer_name.as_ptr(), &mut installer.0) } == 0 {
        return Err(format!("Could not resolve TrustedInstaller SID: {}", io::Error::last_os_error()));
    }

    let components: Vec<_> = path.ancestors().filter(|part| !part.as_os_str().is_empty()).collect();
    let mut handles = Vec::with_capacity(components.len());
    for part in components.into_iter().rev() {
        let handle = OpenOptions::new()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(part)
            .map_err(|error| format!("Open helper path component '{}': {error}", part.display()))?;
        let info = handle.metadata().map_err(|error| error.to_string())?;
        if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || if part == path { leaf_directory.is_some_and(|directory| info.is_dir() != directory) } else { !info.is_dir() } {
            return Err(format!("Unexpected helper path component '{}'", part.display()));
        }
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = LocalAllocation(std::ptr::null_mut());
        // Owner and DACL point into the returned descriptor, which stays alive for the checks.
        let result = unsafe {
            GetSecurityInfo(
                handle.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor.0,
            )
        };
        if result != 0 {
            return Err(format!("Read security of '{}': Win32 error {result}", part.display()));
        }
        if !trusted_sid(owner, installer.0) || dacl.is_null() {
            return Err(format!("Helper path component '{}' has an untrusted owner or unrestricted ACL", part.display()));
        }
        // Creating a subdirectory beside an existing protected path is allowed at ancestors.
        // File creation, deletion and metadata changes can affect the protected pathname.
        let mut mutation = DELETE | FILE_DELETE_CHILD | FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES | FILE_WRITE_EA
            | WRITE_DAC | WRITE_OWNER | 0x1000_0000 | 0x4000_0000; // GENERIC_ALL | GENERIC_WRITE
        if part == path {
            mutation |= FILE_APPEND_DATA;
        }
        for index in 0..unsafe { (*dacl).AceCount } {
            let mut raw = std::ptr::null_mut();
            if unsafe { GetAce(dacl, u32::from(index), &mut raw) } == 0 || raw.is_null() {
                return Err(format!("Read ACL entry of '{}': {}", part.display(), io::Error::last_os_error()));
            }
            let header = unsafe { &*raw.cast::<ACE_HEADER>() };
            // The stage inherits its parent's ACL on Windows. Include inheritable
            // rights even when the ACE does not apply to the parent itself.
            let inherited_by_stage = private_stage_parent && part == path && header.AceFlags & 0x03 != 0;
            if !inherited_by_stage && header.AceFlags & 0x08 != 0 {
                continue;
            }
            let unsafe_access = match header.AceType {
                0 if usize::from(header.AceSize) >= std::mem::size_of::<ACCESS_ALLOWED_ACE>() => {
                    let ace = unsafe { &*raw.cast::<ACCESS_ALLOWED_ACE>() };
                    let dangerous_rights = if inherited_by_stage {
                        mutation | FILE_APPEND_DATA | windows_sys::Win32::Storage::FileSystem::FILE_READ_DATA | GENERIC_READ
                    } else {
                        mutation
                    };
                    ace.Mask & dangerous_rights != 0
                        && !trusted_sid(std::ptr::addr_of!(ace.SidStart).cast_mut().cast(), installer.0)
                }
                1 | 6 | 10 | 12 => false, // Access-denied ACE variants grant no access.
                _ => true, // Fail closed on allow formats this verifier cannot interpret.
            };
            if unsafe_access {
                return Err(format!("Helper path component '{}' grants unsafe access", part.display()));
            }
        }
        handles.push(handle);
    }
    Ok(())
}

/// Explicitly clear `HANDLE_FLAG_INHERIT` so handles can never leak into child processes.
fn set_non_inheritable(handle: HANDLE) -> Result<(), String> {
    // SAFETY: `handle` is a valid Win32 kernel handle.
    let ok = unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    if ok == 0 {
        return Err(format!(
            "SetHandleInformation(HANDLE_FLAG_INHERIT=0) failed: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// Generate a cryptographically random 128-bit pipe name per session using `BCryptGenRandom`.
fn generate_random_pipe_name() -> Result<String, ElevationError> {
    let mut bytes = [0u8; 16];
    // SAFETY: `BCRYPT_USE_SYSTEM_PREFERRED_RNG` requires a null algorithm handle and valid buffer.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(ElevationError::IpcError(format!(
            "BCryptGenRandom failed with NTSTATUS {status:#x}"
        )));
    }
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(format!(r"\\.\pipe\sought-elev-{}-{hex}", std::process::id()))
}

pub(crate) struct OwnedHandle(pub(crate) HANDLE);

// SAFETY: Win32 pipe, event, file, and process handles are safe to transfer across threads.
unsafe impl Send for OwnedHandle {}

impl OwnedHandle {
    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }

    pub(crate) fn into_file(self) -> std::fs::File {
        use std::os::windows::io::FromRawHandle;
        let raw = self.0;
        std::mem::forget(self);
        // SAFETY: `raw` is a valid, exclusively owned synchronous file handle.
        unsafe { std::fs::File::from_raw_handle(raw) }
    }
}

fn cancel_overlapped(handle: HANDLE, overlapped: &OVERLAPPED) -> Option<usize> {
    let mut dummy: u32 = 0;
    // SAFETY: waits for cancellation completion before `overlapped` leaves the stack.
    unsafe {
        CancelIoEx(handle, overlapped);
        (GetOverlappedResult(handle, overlapped, &mut dummy, 1) != 0).then_some(dummy as usize)
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: handle is owned exclusively by this wrapper.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn create_manual_reset_event() -> Result<OwnedHandle, ElevationError> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: 0,
    };
    // SAFETY: valid SECURITY_ATTRIBUTES, manual-reset, initially non-signaled, unnamed event.
    let h = unsafe { CreateEventW(&sa, 1, 0, std::ptr::null()) };
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return Err(ElevationError::IpcError(format!(
            "CreateEventW failed: {}",
            io::Error::last_os_error()
        )));
    }
    let owned = OwnedHandle(h);
    set_non_inheritable(owned.raw()).map_err(ElevationError::IpcError)?;
    Ok(owned)
}

/// Overlapped Windows named pipe stream retaining a non-inheritable handle to the peer process
/// so both sides detect peer termination immediately and enforce read timeouts for idle expiry.
struct WindowsPipeStream {
    pipe: OwnedHandle,
    io_event: OwnedHandle,
    peer_process: OwnedHandle,
    abort_event: Arc<std::os::windows::io::OwnedHandle>,
    read_timeout_ms: AtomicU32,
    write_timeout_ms: AtomicU32,
}

impl WindowsPipeStream {
    fn new(pipe: OwnedHandle, io_event: OwnedHandle, peer_process: OwnedHandle) -> Result<Self, ElevationError> {
        let abort_event = create_manual_reset_event()?;
        let raw = abort_event.raw();
        std::mem::forget(abort_event);
        let abort_event = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(raw) };
        Ok(Self {
            pipe,
            io_event,
            peer_process,
            abort_event: Arc::new(abort_event),
            read_timeout_ms: AtomicU32::new(INFINITE_MS),
            write_timeout_ms: AtomicU32::new(INFINITE_MS),
        })
    }

    fn wait_for_io(&self, overlapped: &OVERLAPPED, timeout_ms: u32) -> io::Result<usize> {
        let wait_handles = [self.io_event.raw(), self.peer_process.raw(), self.abort_event.as_raw_handle()];
        let wait = unsafe { WaitForMultipleObjects(wait_handles.len() as u32, wait_handles.as_ptr(), 0, timeout_ms) };
        if wait == WAIT_OBJECT_0 {
            let mut transferred = 0;
            if unsafe { GetOverlappedResult(self.pipe.raw(), overlapped, &mut transferred, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            return Ok(transferred as usize);
        }
        let wait_error = io::Error::last_os_error();
        if let Some(count) = cancel_overlapped(self.pipe.raw(), overlapped) {
            return Ok(count);
        }
        match wait {
            WAIT_TIMEOUT => Err(io::Error::new(io::ErrorKind::TimedOut, "Elevated pipe I/O timed out")),
            code if code == WAIT_OBJECT_0 + 1 || code == WAIT_OBJECT_0 + 2 => {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "Elevated pipe session ended"))
            }
            _ => Err(wait_error),
        }
    }

    fn is_peer_running(&self) -> bool {
        // SAFETY: `peer_process` is a valid process handle retained for the session lifetime.
        unsafe { WaitForSingleObject(self.peer_process.raw(), 0) == WAIT_TIMEOUT }
    }
}

impl Read for WindowsPipeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = self.io_event.raw();
        let to_read = buf.len().min(u32::MAX as usize) as u32;
        let ok = unsafe {
            ReadFile(
                self.pipe.raw(),
                buf.as_mut_ptr(),
                to_read,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        if ok != 0 {
            let mut bytes_read: u32 = 0;
            let got = unsafe {
                GetOverlappedResult(self.pipe.raw(), &overlapped, &mut bytes_read, 0)
            };
            if got == 0 {
                return Err(io::Error::last_os_error());
            }
            return Ok(bytes_read as usize);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(err);
        }

        self.wait_for_io(&overlapped, self.read_timeout_ms.load(Ordering::Relaxed))
    }
}

impl Write for WindowsPipeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = self.io_event.raw();
        let to_write = buf.len().min(u32::MAX as usize) as u32;
        let ok = unsafe {
            WriteFile(
                self.pipe.raw(),
                buf.as_ptr(),
                to_write,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        if ok != 0 {
            let mut bytes_written: u32 = 0;
            let got = unsafe {
                GetOverlappedResult(self.pipe.raw(), &overlapped, &mut bytes_written, 0)
            };
            if got == 0 {
                return Err(io::Error::last_os_error());
            }
            return Ok(bytes_written as usize);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(err);
        }
        self.wait_for_io(&overlapped, self.write_timeout_ms.load(Ordering::Relaxed))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ByteStream for WindowsPipeStream {
    fn is_peer_alive(&self) -> bool {
        self.is_peer_running()
    }

    fn abort_handle(&self) -> Option<crate::client::TransportAbort> {
        let event = Arc::clone(&self.abort_event);
        Some(Box::new(move || { unsafe { SetEvent(event.as_raw_handle()) }; }))
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout_ms.store(timeout_ms(timeout), Ordering::Relaxed);
        Ok(())
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout_ms.store(timeout_ms(timeout), Ordering::Relaxed);
        Ok(())
    }
}

fn timeout_ms(timeout: Option<Duration>) -> u32 {
    timeout.map_or(INFINITE_MS, |duration| duration.as_millis().clamp(1, (u32::MAX - 1) as u128) as u32)
}

fn process_starttime(process: HANDLE) -> io::Result<u64> {
    let mut created: FILETIME = unsafe { std::mem::zeroed() };
    let mut exited = created;
    let mut kernel = created;
    let mut user = created;
    if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// Temporarily toggle `SeDebugPrivilege` on the current process token so an elevated
/// administrator helper can open a standard-user parent process under Over-the-Shoulder UAC.
fn set_debug_privilege(enable: bool) -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let _token = OwnedHandle(token);
    let mut luid = LUID { LowPart: 0, HighPart: 0 };
    let name = to_wide("SeDebugPrivilege");
    if unsafe { LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) } == 0 {
        return false;
    }
    let tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: if enable { SE_PRIVILEGE_ENABLED } else { 0 },
        }],
    };
    unsafe {
        AdjustTokenPrivileges(
            token,
            0,
            &tp,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) != 0 && io::Error::last_os_error().raw_os_error() == Some(0)
    }
}

fn open_parent_process(parent_pid: u32) -> Result<OwnedHandle, String> {
    let access = SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    let raw = unsafe { OpenProcess(access, 0, parent_pid) };
    if !raw.is_null() && raw != INVALID_HANDLE_VALUE {
        return Ok(OwnedHandle(raw));
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) && set_debug_privilege(true) {
        let retry = unsafe { OpenProcess(access, 0, parent_pid) };
        let retry_err = io::Error::last_os_error();
        set_debug_privilege(false);
        if !retry.is_null() && retry != INVALID_HANDLE_VALUE {
            return Ok(OwnedHandle(retry));
        }
        return Err(format!("OpenProcess({parent_pid}) failed: {retry_err}"));
    }
    Err(format!("OpenProcess({parent_pid}) failed: {err}"))
}

pub fn connect_as_helper(endpoint: &str, parent_pid: u32, parent_starttime: Option<u64>) -> Result<Box<dyn ByteStream>, String> {
    if parent_pid == 0 {
        return Err("Refusing to connect without a valid parent PID".into());
    }
    let prefix = format!(r"\\.\pipe\sought-elev-{parent_pid}-");
    if endpoint.strip_prefix(&prefix).is_none_or(|suffix| {
        suffix.len() != 32 || !suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) {
        return Err("Invalid local helper pipe name".into());
    }

    let parent_process = open_parent_process(parent_pid)?;
    let expected = parent_starttime.ok_or_else(|| "Missing parent process creation time".to_string())?;
    let actual = process_starttime(parent_process.raw()).map_err(|error| error.to_string())?;
    if expected != actual {
        return Err("Parent process creation time differs from the caller".into());
    }

    // Open with FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION so the
    // server cannot impersonate our elevated token and read timeouts / parent death work cleanly.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
        .open(endpoint)
        .map_err(|e| format!("Failed to open named pipe '{endpoint}': {e}"))?;

    let raw_handle = file.as_raw_handle() as HANDLE;
    set_non_inheritable(raw_handle)?;


    set_non_inheritable(parent_process.raw())?;

    let mut server_pid: u32 = 0;
    let ok = unsafe { GetNamedPipeServerProcessId(raw_handle, &mut server_pid) };
    if ok == 0 || server_pid == 0 {
        return Err(format!(
            "GetNamedPipeServerProcessId failed: {}",
            io::Error::last_os_error()
        ));
    }
    if server_pid != parent_pid {
        return Err(format!(
            "Named pipe server PID mismatch (got {server_pid}, expected {parent_pid})"
        ));
    }

    let io_event = create_manual_reset_event().map_err(|e| e.to_string())?;
    let pipe = OwnedHandle(file.into_raw_handle() as HANDLE);

    Ok(Box::new(WindowsPipeStream::new(
        pipe,
        io_event,
        parent_process,
    ).map_err(|error| error.to_string())?))
}

pub fn spawn_and_connect(
    helper_bin: &Path,
    extra_args: &[&str],
    idle_timeout: Duration,
) -> Result<Box<dyn ByteStream>, ElevationError> {
    let name = generate_random_pipe_name()?;
    let name_w = to_wide(&name);

    // Restrict pipe access strictly to BUILTIN\Administrators (BA) and LOCAL SYSTEM (SY).
    let sddl_w = to_wide("D:(A;;GA;;;BA)(A;;GA;;;SY)");
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(ElevationError::IpcError(
            "Failed to construct named pipe security descriptor".into(),
        ));
    }

    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };

    let pipe_raw = unsafe {
        CreateNamedPipeW(
            name_w.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1, // nMaxInstances = 1
            64 * 1024,
            64 * 1024,
            0,
            &sa,
        )
    };

    unsafe {
        LocalFree(sd as _);
    }

    if pipe_raw == INVALID_HANDLE_VALUE || pipe_raw.is_null() {
        return Err(ElevationError::IpcError(format!(
            "CreateNamedPipeW failed: {}",
            io::Error::last_os_error()
        )));
    }
    let pipe = OwnedHandle(pipe_raw);
    set_non_inheritable(pipe.raw()).map_err(ElevationError::IpcError)?;

    let io_event = create_manual_reset_event()?;

    let prefix = match extra_args {
        [] => "",
        ["--elevated-helper"] => "--elevated-helper ",
        _ => return Err(ElevationError::IpcError("Unexpected helper arguments".into())),
    };
    let parent_starttime = process_starttime(unsafe { GetCurrentProcess() })
        .map_err(|error| ElevationError::IpcError(format!("Cannot verify caller creation time: {error}")))?;
    let params = format!(
        r#"{prefix}--ipc "{name}" --parent-pid {} --parent-starttime {parent_starttime} --idle-timeout {}"#,
        std::process::id(),
        idle_timeout.as_secs()
    );

    let mut dir_w = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(dir_w.as_mut_ptr(), dir_w.len() as u32) } as usize;
    if len == 0 || len >= dir_w.len() {
        return Err(ElevationError::IpcError("Could not locate the Windows system directory".into()));
    }
    let verb_w = to_wide("runas");
    let file_w = to_wide_nul(helper_bin.as_os_str());
    let params_w = to_wide(&params);

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb_w.as_ptr();
    sei.lpFile = file_w.as_ptr();
    sei.lpParameters = params_w.as_ptr();
    sei.lpDirectory = dir_w.as_ptr();
    sei.nShow = SW_HIDE;

    let launched = unsafe { ShellExecuteExW(&mut sei) };
    if launched == 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_CANCELLED as i32) {
            return Err(ElevationError::Cancelled);
        }
        return Err(ElevationError::AuthFailed(format!(
            "ShellExecuteExW(runas) failed: {err}"
        )));
    }

    // Reject missing process handles — we require an explicit handle to verify PID and monitor lifetime.
    if sei.hProcess.is_null() || sei.hProcess == INVALID_HANDLE_VALUE {
        return Err(ElevationError::AuthFailed(
            "ShellExecuteExW(runas) did not return a helper process handle".into(),
        ));
    }
    let child_process = OwnedHandle(sei.hProcess);
    set_non_inheritable(child_process.raw()).map_err(ElevationError::IpcError)?;

    let child_pid = unsafe { GetProcessId(child_process.raw()) };
    if child_pid == 0 {
        return Err(ElevationError::AuthFailed(format!(
            "GetProcessId failed for elevated helper: {}",
            io::Error::last_os_error()
        )));
    }

    // Wait for either the helper to connect OR the helper process to exit unexpectedly.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    overlapped.hEvent = io_event.raw();
    let connected = unsafe { ConnectNamedPipe(pipe.raw(), &mut overlapped) };
    if connected == 0 {
        let err = io::Error::last_os_error();
        match err.raw_os_error().map(|c| c as u32) {
            Some(ERROR_PIPE_CONNECTED) => {}
            Some(ERROR_IO_PENDING) => {
                let wait_handles = [io_event.raw(), child_process.raw()];
                let wait = unsafe {
                    WaitForMultipleObjects(
                        wait_handles.len() as u32,
                        wait_handles.as_ptr(),
                        0,
                        CONNECT_TIMEOUT_MS,
                    )
                };
                if wait == WAIT_OBJECT_0 {
                    let mut dummy: u32 = 0;
                    let res = unsafe { GetOverlappedResult(pipe.raw(), &overlapped, &mut dummy, 0) };
                    if res == 0 {
                        return Err(ElevationError::IpcError(format!(
                            "ConnectNamedPipe completion failed: {}",
                            io::Error::last_os_error()
                        )));
                    }
                } else if wait == WAIT_OBJECT_0 + 1 {
                    let _ = cancel_overlapped(pipe.raw(), &overlapped);
                    return Err(ElevationError::AuthFailed(
                        "Elevated helper exited before connecting to named pipe".into(),
                    ));
                } else {
                    let _ = cancel_overlapped(pipe.raw(), &overlapped);
                    return Err(ElevationError::AuthFailed(
                        "Timed out waiting for elevated helper to connect".into(),
                    ));
                }
            }
            _ => {
                return Err(ElevationError::IpcError(format!(
                    "ConnectNamedPipe failed: {err}"
                )));
            }
        }
    }

    // Verify connecting peer's kernel PID matches the exact launched helper process.
    let mut client_pid: u32 = 0;
    let got_pid = unsafe { GetNamedPipeClientProcessId(pipe.raw(), &mut client_pid) };
    if got_pid == 0 || client_pid == 0 {
        return Err(ElevationError::AuthFailed(format!(
            "GetNamedPipeClientProcessId failed: {}",
            io::Error::last_os_error()
        )));
    }
    if client_pid != child_pid {
        return Err(ElevationError::AuthFailed(format!(
            "Named pipe client PID mismatch (got {client_pid}, expected {child_pid})"
        )));
    }

    Ok(Box::new(WindowsPipeStream::new(
        pipe,
        io_event,
        child_process,
    )?))
}
