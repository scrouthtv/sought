//! macOS privilege elevation transport.
//!
//! # Production path (XPC + Security.framework)
//! - Connects to the `SMAppService` privileged XPC Mach service (`org.sought.helper`).
//! - **Mutual code-signing authentication**: both client and helper enforce
//!   `xpc_connection_set_peer_code_signing_requirement` verifying **both** the exact
//!   application/helper bundle identifier and the Apple Developer Team ID (`subject.OU`).
//! - **Authorization Services**: the client authorizes the dedicated right
//!   `org.sought.helper.fs` via `AuthorizationCopyRights`, serializes the `AuthorizationRef`
//!   using `AuthorizationMakeExternalForm` (32-byte value, never a raw pointer), and sends it
//!   over XPC. The helper reconstructs the `AuthorizationRef` via
//!   `AuthorizationCreateFromExternalForm` and validates `org.sought.helper.fs` through
//!   `AuthorizationCopyRights` before returning a dedicated `SOCK_STREAM` session FD.
//!
//! # Local development fallback (`#[cfg(debug_assertions)]` only)
//! - Compiled out completely in release/production builds (`#[cfg(not(debug_assertions))]`).
//! - In debug builds only, if the signed XPC service is not installed locally, falls back to
//!   `osascript ... with administrator privileges` over a `0600` Unix socket with mutual
//!   `LOCAL_PEERCRED` + `LOCAL_PEERPID` checks. Never falls back if authorization was denied
//!   or cancelled.

use crate::client::ByteStream;
use crate::macos_policy::{
    app_bundle_id, build_code_signing_requirement, helper_service_id,
    should_fallback_to_dev_osascript, team_id, AUTHORIZATION_EXTERNAL_FORM_LEN, AUTH_RIGHT_NAME,
};
use crate::safe_fs::SafeElevatedFs;
use crate::ElevationError;
use std::ffi::{c_char, c_int, c_void, CString};
use super::set_cloexec;
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
#[cfg(debug_assertions)]
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

// --- Security.framework & XPC FFI bindings ---

type OSStatus = i32;
type AuthorizationRef = *mut c_void;
type AuthorizationFlags = u32;
type XpcObject = *mut c_void;
type XpcConnection = *mut c_void;
type DispatchQueue = *mut c_void;

const ERR_AUTHORIZATION_SUCCESS: OSStatus = 0;
const ERR_AUTHORIZATION_CANCELED: OSStatus = -60006;

const K_AUTHORIZATION_FLAG_DEFAULTS: AuthorizationFlags = 0;
const K_AUTHORIZATION_FLAG_INTERACTION_ALLOWED: AuthorizationFlags = 1 << 0;
const K_AUTHORIZATION_FLAG_EXTEND_RIGHTS: AuthorizationFlags = 1 << 1;
const K_AUTHORIZATION_FLAG_DESTROY_RIGHTS: AuthorizationFlags = 1 << 3;
const K_AUTHORIZATION_FLAG_PRE_AUTHORIZE: AuthorizationFlags = 1 << 4;

const XPC_CONNECTION_MACH_SERVICE_LISTENER: u64 = 1 << 0;
const XPC_CONNECTION_MACH_SERVICE_PRIVILEGED: u64 = 1 << 1;

#[repr(C)]
struct AuthorizationItem {
    name: *const c_char,
    value_length: usize,
    value: *mut c_void,
    flags: u32,
}

#[repr(C)]
struct AuthorizationItemSet {
    count: u32,
    items: *mut AuthorizationItem,
}

#[repr(C)]
struct AuthorizationExternalForm {
    bytes: [u8; AUTHORIZATION_EXTERNAL_FORM_LEN],
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn AuthorizationCreate(
        rights: *const AuthorizationItemSet,
        environment: *const AuthorizationItemSet,
        flags: AuthorizationFlags,
        authorization: *mut AuthorizationRef,
    ) -> OSStatus;

    fn AuthorizationCopyRights(
        authorization: AuthorizationRef,
        rights: *const AuthorizationItemSet,
        environment: *const AuthorizationItemSet,
        flags: AuthorizationFlags,
        authorized_rights: *mut *mut AuthorizationItemSet,
    ) -> OSStatus;

    fn AuthorizationMakeExternalForm(
        authorization: AuthorizationRef,
        ext_form: *mut AuthorizationExternalForm,
    ) -> OSStatus;

    fn AuthorizationCreateFromExternalForm(
        ext_form: *const AuthorizationExternalForm,
        authorization: *mut AuthorizationRef,
    ) -> OSStatus;

    fn AuthorizationRightGet(right_name: *const c_char, definition: *mut *const c_void) -> OSStatus;
    fn AuthorizationFree(authorization: AuthorizationRef, flags: AuthorizationFlags) -> OSStatus;
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> DispatchQueue;
    fn dispatch_release(object: *mut c_void);
    fn dispatch_main() -> !;

    fn xpc_connection_create_mach_service(
        name: *const c_char,
        targetq: DispatchQueue,
        flags: u64,
    ) -> XpcConnection;
    fn xpc_connection_set_peer_code_signing_requirement(
        connection: XpcConnection,
        requirement: *const c_char,
    ) -> c_int;
    static _NSConcreteGlobalBlock: c_void;

    fn xpc_connection_set_event_handler(connection: XpcConnection, handler: *const c_void);
    fn xpc_connection_resume(connection: XpcConnection);
    fn xpc_connection_cancel(connection: XpcConnection);
    fn xpc_connection_send_message_with_reply_sync(
        connection: XpcConnection,
        message: XpcObject,
    ) -> XpcObject;
    fn xpc_connection_send_message(connection: XpcConnection, message: XpcObject);

    fn xpc_dictionary_create(
        keys: *const *const c_char,
        values: *const XpcObject,
        count: usize,
    ) -> XpcObject;
    fn xpc_dictionary_create_reply(original: XpcObject) -> XpcObject;
    fn xpc_dictionary_set_data(
        xdict: XpcObject,
        key: *const c_char,
        bytes: *const c_void,
        length: usize,
    );
    fn xpc_dictionary_get_data(
        xdict: XpcObject,
        key: *const c_char,
        length_out: *mut usize,
    ) -> *const c_void;
    fn xpc_dictionary_set_uint64(xdict: XpcObject, key: *const c_char, value: u64);
    fn xpc_dictionary_get_uint64(xdict: XpcObject, key: *const c_char) -> u64;
    fn xpc_dictionary_set_string(xdict: XpcObject, key: *const c_char, value: *const c_char);
    fn xpc_dictionary_get_string(xdict: XpcObject, key: *const c_char) -> *const c_char;
    fn xpc_dictionary_set_fd(xdict: XpcObject, key: *const c_char, fd: RawFd);
    fn xpc_dictionary_dup_fd(xdict: XpcObject, key: *const c_char) -> RawFd;
    fn xpc_dictionary_get_remote_connection(xdict: XpcObject) -> XpcConnection;

    fn xpc_get_type(object: XpcObject) -> *const c_void;
    fn xpc_release(object: XpcObject);

    static _xpc_type_dictionary: c_void;
    static _xpc_type_connection: c_void;
    static _xpc_type_error: c_void;
}

struct AuthRefGuard(AuthorizationRef, AuthorizationFlags);
impl Drop for AuthRefGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                AuthorizationFree(self.0, self.1);
            }
        }
    }
}

struct XpcGuard(XpcObject);
impl Drop for XpcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { xpc_release(self.0) };
        }
    }
}

fn copy_helper_rights(auth_ref: AuthorizationRef, flags: AuthorizationFlags) -> OSStatus {
    let right_c = CString::new(AUTH_RIGHT_NAME).unwrap();
    let mut item = AuthorizationItem {
        name: right_c.as_ptr(),
        value_length: 0,
        value: std::ptr::null_mut(),
        flags: 0,
    };
    let rights = AuthorizationItemSet {
        count: 1,
        items: &mut item,
    };
    unsafe {
        AuthorizationCopyRights(
            auth_ref,
            &rights,
            std::ptr::null(),
            flags,
            std::ptr::null_mut(),
        )
    }
}

/// Client-side: interactively authorize `org.sought.helper.fs` and serialize into a 32-byte
/// `AuthorizationExternalForm` via `AuthorizationMakeExternalForm`.
fn create_external_authorization_form() -> Result<(AuthRefGuard, [u8; AUTHORIZATION_EXTERNAL_FORM_LEN]), ElevationError> {
    let mut auth_ref: AuthorizationRef = std::ptr::null_mut();
    let status = unsafe {
        AuthorizationCreate(
            std::ptr::null(),
            std::ptr::null(),
            K_AUTHORIZATION_FLAG_DEFAULTS,
            &mut auth_ref,
        )
    };
    if status != ERR_AUTHORIZATION_SUCCESS || auth_ref.is_null() {
        return Err(ElevationError::AuthFailed(format!(
            "AuthorizationCreate failed (OSStatus {status})"
        )));
    }
    let guard = AuthRefGuard(auth_ref, K_AUTHORIZATION_FLAG_DESTROY_RIGHTS);

    let flags = K_AUTHORIZATION_FLAG_INTERACTION_ALLOWED
        | K_AUTHORIZATION_FLAG_EXTEND_RIGHTS
        | K_AUTHORIZATION_FLAG_PRE_AUTHORIZE;
    let copy_status = copy_helper_rights(auth_ref, flags);
    if copy_status == ERR_AUTHORIZATION_CANCELED {
        return Err(ElevationError::Cancelled);
    }
    if copy_status != ERR_AUTHORIZATION_SUCCESS {
        return Err(ElevationError::AuthFailed(format!(
            "AuthorizationCopyRights('{}') failed (OSStatus {copy_status})",
            AUTH_RIGHT_NAME
        )));
    }

    let mut ext_form = AuthorizationExternalForm {
        bytes: [0u8; AUTHORIZATION_EXTERNAL_FORM_LEN],
    };
    let ext_status = unsafe { AuthorizationMakeExternalForm(auth_ref, &mut ext_form) };
    if ext_status != ERR_AUTHORIZATION_SUCCESS {
        return Err(ElevationError::AuthFailed(format!(
            "AuthorizationMakeExternalForm failed (OSStatus {ext_status})"
        )));
    }
    Ok((guard, ext_form.bytes))
}

/// Helper-side: reconstruct `AuthorizationRef` from the 32-byte `AuthorizationExternalForm`
/// via `AuthorizationCreateFromExternalForm` and verify the dedicated right `org.sought.helper.fs`
/// via `AuthorizationCopyRights`.
fn verify_external_authorization_form(
    bytes: &[u8],
) -> Result<(), String> {
    if bytes.len() != AUTHORIZATION_EXTERNAL_FORM_LEN {
        return Err(format!(
            "Invalid AuthorizationExternalForm length: {} (expected {})",
            bytes.len(),
            AUTHORIZATION_EXTERNAL_FORM_LEN
        ));
    }
    let mut ext_form = AuthorizationExternalForm {
        bytes: [0u8; AUTHORIZATION_EXTERNAL_FORM_LEN],
    };
    ext_form.bytes.copy_from_slice(bytes);

    let mut auth_ref: AuthorizationRef = std::ptr::null_mut();
    let create_status = unsafe { AuthorizationCreateFromExternalForm(&ext_form, &mut auth_ref) };
    if create_status != ERR_AUTHORIZATION_SUCCESS || auth_ref.is_null() {
        return Err(format!(
            "AuthorizationCreateFromExternalForm failed (OSStatus {create_status})"
        ));
    }
    let _guard = AuthRefGuard(auth_ref, K_AUTHORIZATION_FLAG_DEFAULTS);

    let copy_status = copy_helper_rights(auth_ref, K_AUTHORIZATION_FLAG_EXTEND_RIGHTS);
    if copy_status != ERR_AUTHORIZATION_SUCCESS {
        return Err(format!(
            "AuthorizationCopyRights('{}') denied (OSStatus {copy_status})",
            AUTH_RIGHT_NAME
        ));
    }
    Ok(())
}

const BLOCK_IS_GLOBAL: c_int = 1 << 28;

#[repr(C)]
struct GlobalBlockDescriptor {
    reserved: usize,
    size: usize,
}

#[repr(C)]
struct XpcEventBlock {
    isa: *const c_void,
    flags: c_int,
    reserved: c_int,
    invoke: extern "C" fn(*const c_void, XpcObject),
    descriptor: *const GlobalBlockDescriptor,
}

// SAFETY: `XpcEventBlock` is immutable and represents a stateless `_NSConcreteGlobalBlock`
// with no captured environment.
unsafe impl Sync for XpcEventBlock {}

static XPC_EVENT_BLOCK_DESCRIPTOR: GlobalBlockDescriptor = GlobalBlockDescriptor {
    reserved: 0,
    size: std::mem::size_of::<XpcEventBlock>(),
};

macro_rules! register_xpc_event_handler {
    ($conn:expr, $handler:path) => {{
        static BLOCK: XpcEventBlock = XpcEventBlock {
            isa: std::ptr::addr_of!(_NSConcreteGlobalBlock),
            flags: BLOCK_IS_GLOBAL,
            reserved: 0,
            invoke: $handler,
            descriptor: std::ptr::addr_of!(XPC_EVENT_BLOCK_DESCRIPTOR),
        };
        unsafe { xpc_connection_set_event_handler($conn, std::ptr::addr_of!(BLOCK).cast()) };
    }};
}

extern "C" fn noop_client_event_handler(_block: *const c_void, _event: XpcObject) {}

/// Connect to the privileged `org.sought.helper` XPC Mach service with mutual code-signing
/// verification and `AuthorizationExternalForm` transfer.
fn spawn_and_connect_xpc(idle_timeout: Duration) -> Result<Box<dyn ByteStream>, ElevationError> {
    let Some(tid) = team_id() else {
        return Err(ElevationError::Unavailable(
            "SOUGHT_MACOS_TEAM_ID was not configured at build time for XPC code-signing verification"
                .into(),
        ));
    };
    let helper_req = build_code_signing_requirement(helper_service_id(), tid)
        .map_err(ElevationError::Unavailable)?;

    let service_c = CString::new(helper_service_id())
        .map_err(|e| ElevationError::Unavailable(e.to_string()))?;
    let req_c = CString::new(helper_req)
        .map_err(|e| ElevationError::Unavailable(e.to_string()))?;
    let q_label = CString::new("org.sought.app.xpc.client").unwrap();

    let queue = unsafe { dispatch_queue_create(q_label.as_ptr(), std::ptr::null()) };
    if queue.is_null() {
        return Err(ElevationError::IpcError("dispatch_queue_create failed".into()));
    }

    let conn = unsafe {
        xpc_connection_create_mach_service(
            service_c.as_ptr(),
            queue,
            XPC_CONNECTION_MACH_SERVICE_PRIVILEGED,
        )
    };
    unsafe { dispatch_release(queue) };
    if conn.is_null() {
        return Err(ElevationError::Unavailable(
            "Failed to create XPC Mach service connection".into(),
        ));
    }

    // Mutual authentication (client verifies helper's Team ID + helper identifier).
    let req_rc = unsafe { xpc_connection_set_peer_code_signing_requirement(conn, req_c.as_ptr()) };
    if req_rc != 0 {
        unsafe {
            xpc_connection_cancel(conn);
            xpc_release(conn);
        }
        return Err(ElevationError::AuthFailed(format!(
            "xpc_connection_set_peer_code_signing_requirement failed ({req_rc})"
        )));
    }

    register_xpc_event_handler!(conn, noop_client_event_handler);
    unsafe {
        xpc_connection_resume(conn);
    }

    // Reach the signed service before asking the user for credentials.
    let probe = unsafe { xpc_dictionary_create(std::ptr::null(), std::ptr::null(), 0) };
    if probe.is_null() {
        unsafe { xpc_connection_cancel(conn); xpc_release(conn); }
        return Err(ElevationError::IpcError("Could not allocate XPC readiness request".into()));
    }
    let _probe_guard = XpcGuard(probe);
    let key = c"elevation_protocol";
    unsafe { xpc_dictionary_set_uint64(probe, key.as_ptr(), u64::from(crate::protocol::PROTOCOL_VERSION)) };
    let ready = unsafe { xpc_connection_send_message_with_reply_sync(conn, probe) };
    let _ready_guard = XpcGuard(ready);
    if ready.is_null() || unsafe { xpc_get_type(ready) } != unsafe { &_xpc_type_dictionary as *const c_void }
        || unsafe { xpc_dictionary_get_uint64(ready, key.as_ptr()) } != u64::from(crate::protocol::PROTOCOL_VERSION)
    {
        unsafe { xpc_connection_cancel(conn); xpc_release(conn); }
        return Err(ElevationError::AuthFailed("Signed XPC helper is unavailable or uses an incompatible protocol".into()));
    }
    let right = CString::new(AUTH_RIGHT_NAME).expect("static authorization right");
    if unsafe { AuthorizationRightGet(right.as_ptr(), std::ptr::null_mut()) } != 0 {
        unsafe { xpc_connection_cancel(conn); xpc_release(conn); }
        return Err(ElevationError::AuthFailed("The dedicated macOS elevation right is not installed".into()));
    }

    // Authorize dedicated right and serialize AuthorizationRef via AuthorizationMakeExternalForm.
    let (_authorization, ext_form) = match create_external_authorization_form() {
        Ok(f) => f,
        Err(err) => {
            unsafe {
                xpc_connection_cancel(conn);
                xpc_release(conn);
            }
            return Err(err);
        }
    };

    let msg = unsafe { xpc_dictionary_create(std::ptr::null(), std::ptr::null(), 0) };
    if msg.is_null() {
        unsafe {
            xpc_connection_cancel(conn);
            xpc_release(conn);
        }
        return Err(ElevationError::IpcError(
            "Failed to allocate XPC request dictionary".into(),
        ));
    }
    let _msg_guard = XpcGuard(msg);
    let k_auth = CString::new("auth_external_form").unwrap();
    let k_idle = CString::new("idle_timeout_secs").unwrap();
    unsafe {
        xpc_dictionary_set_data(
            msg,
            k_auth.as_ptr(),
            ext_form.as_ptr().cast(),
            ext_form.len(),
        );
        xpc_dictionary_set_uint64(msg, k_idle.as_ptr(), idle_timeout.as_secs());
    }

    let reply = unsafe { xpc_connection_send_message_with_reply_sync(conn, msg) };
    unsafe {
        xpc_connection_cancel(conn);
        xpc_release(conn);
    }

    if reply.is_null() {
        return Err(ElevationError::IpcError(
            "XPC helper returned null reply".into(),
        ));
    }
    let _reply_guard = XpcGuard(reply);

    let reply_type = unsafe { xpc_get_type(reply) };
    if reply_type == unsafe { &_xpc_type_error as *const c_void } {
        // After configuring peer code-signing requirements and authenticating, an XPC error
        // (such as XPC_ERROR_CONNECTION_INVALID on signature mismatch) MUST fail closed as
        // AuthFailed and never fall back to a weaker path.
        return Err(ElevationError::AuthFailed(
            "XPC helper rejected connection (peer code-signing verification failed or helper unavailable)"
                .into(),
        ));
    }

    let k_err = CString::new("error").unwrap();
    let err_ptr = unsafe { xpc_dictionary_get_string(reply, k_err.as_ptr()) };
    if !err_ptr.is_null() {
        let msg = unsafe { std::ffi::CStr::from_ptr(err_ptr) }
            .to_string_lossy()
            .into_owned();
        return Err(ElevationError::AuthFailed(msg));
    }

    let k_fd = CString::new("session_fd").unwrap();
    let fd = unsafe { xpc_dictionary_dup_fd(reply, k_fd.as_ptr()) };
    if fd < 0 {
        return Err(ElevationError::IpcError(
            "XPC helper reply missing session_fd".into(),
        ));
    }

    // SAFETY: xpc_dictionary_dup_fd returns a freshly duplicated owned FD.
    let stream = unsafe { UnixStream::from_raw_fd(fd) };
    set_cloexec(stream.as_raw_fd()).map_err(ElevationError::IpcError)?;
    Ok(Box::new(stream))
}

const MAX_SESSIONS: usize = 16;
static ACTIVE_SESSIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct SessionPermit;

impl SessionPermit {
    fn acquire() -> Option<Self> {
        use std::sync::atomic::Ordering;
        ACTIVE_SESSIONS.try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
            (count < MAX_SESSIONS).then_some(count + 1)
        }).ok().map(|_| Self)
    }
}

impl Drop for SessionPermit {
    fn drop(&mut self) {
        ACTIVE_SESSIONS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

extern "C" fn xpc_peer_message_handler(_block: *const c_void, event: XpcObject) {
    let event_type = unsafe { xpc_get_type(event) };
    if event_type != unsafe { &_xpc_type_dictionary as *const c_void } {
        return;
    }

    let peer = unsafe { xpc_dictionary_get_remote_connection(event) };
    let reply = unsafe { xpc_dictionary_create_reply(event) };
    if reply.is_null() {
        return;
    }
    let _reply_guard = XpcGuard(reply);
    let protocol = c"elevation_protocol";
    if unsafe { xpc_dictionary_get_uint64(event, protocol.as_ptr()) } != 0 {
        unsafe {
            xpc_dictionary_set_uint64(reply, protocol.as_ptr(), u64::from(crate::protocol::PROTOCOL_VERSION));
            xpc_connection_send_message(peer, reply);
        }
        return;
    }
    let right = CString::new(AUTH_RIGHT_NAME).expect("static authorization right");
    if unsafe { AuthorizationRightGet(right.as_ptr(), std::ptr::null_mut()) } != 0 {
        unsafe {
            xpc_dictionary_set_string(reply, c"error".as_ptr(), c"The dedicated macOS elevation right is not installed".as_ptr());
            xpc_connection_send_message(peer, reply);
        }
        return;
    }


    let k_auth = CString::new("auth_external_form").unwrap();
    let k_idle = CString::new("idle_timeout_secs").unwrap();
    let k_err = CString::new("error").unwrap();
    let k_fd = CString::new("session_fd").unwrap();

    let mut auth_len: usize = 0;
    let auth_ptr = unsafe { xpc_dictionary_get_data(event, k_auth.as_ptr(), &mut auth_len) };
    let auth_result = if auth_ptr.is_null() {
        Err("Missing auth_external_form".to_string())
    } else {
        let slice = unsafe { std::slice::from_raw_parts(auth_ptr.cast::<u8>(), auth_len) };
        verify_external_authorization_form(slice)
    };

    if let Err(err_msg) = auth_result {
        if let Ok(c_err) = CString::new(err_msg) {
            unsafe { xpc_dictionary_set_string(reply, k_err.as_ptr(), c_err.as_ptr()) };
        }
        unsafe { xpc_connection_send_message(peer, reply) };
        return;
    }

    let idle_secs = unsafe { xpc_dictionary_get_uint64(event, k_idle.as_ptr()) };
    match UnixStream::pair() {
        Ok((client_end, server_end)) => {
            if let Err(err) = set_cloexec(client_end.as_raw_fd())
                .and_then(|()| set_cloexec(server_end.as_raw_fd()))
            {
                if let Ok(c_err) = CString::new(format!("FD_CLOEXEC failed: {err}")) {
                    unsafe { xpc_dictionary_set_string(reply, k_err.as_ptr(), c_err.as_ptr()) };
                }
                unsafe { xpc_connection_send_message(peer, reply) };
                return;
            }
            let Some(permit) = SessionPermit::acquire() else {
                let error = c"Too many active elevation sessions";
                unsafe {
                    xpc_dictionary_set_string(reply, k_err.as_ptr(), error.as_ptr());
                    xpc_connection_send_message(peer, reply);
                }
                return;
            };
            let idle_timeout = crate::server::clamp_idle_timeout(idle_secs);
            match std::thread::Builder::new().name("sought-elevated-session".into()).spawn(move || {
                let _permit = permit;
                crate::server::serve_connection(server_end, Arc::new(SafeElevatedFs), idle_timeout);
            }) {
                Ok(_) => unsafe { xpc_dictionary_set_fd(reply, k_fd.as_ptr(), client_end.as_raw_fd()) },
                Err(_) => unsafe { xpc_dictionary_set_string(reply, k_err.as_ptr(), c"Unable to start elevation session".as_ptr()) },
            }
            unsafe { xpc_connection_send_message(peer, reply) };
        }
        Err(err) => {
            if let Ok(c_err) = CString::new(format!("socketpair failed: {err}")) {
                unsafe { xpc_dictionary_set_string(reply, k_err.as_ptr(), c_err.as_ptr()) };
            }
            unsafe { xpc_connection_send_message(peer, reply) };
        }
    }
}

extern "C" fn xpc_listener_event_handler(_block: *const c_void, peer: XpcObject) {
    let peer_type = unsafe { xpc_get_type(peer) };
    if peer_type != unsafe { &_xpc_type_connection as *const c_void } {
        return;
    }

    let Some(tid) = team_id() else {
        unsafe { xpc_connection_cancel(peer) };
        return;
    };
    let Ok(app_req) = build_code_signing_requirement(app_bundle_id(), tid) else {
        unsafe { xpc_connection_cancel(peer) };
        return;
    };
    let Ok(req_c) = CString::new(app_req) else {
        unsafe { xpc_connection_cancel(peer) };
        return;
    };

    // Mutual authentication (helper verifies client's Team ID + app bundle identifier).
    let rc = unsafe { xpc_connection_set_peer_code_signing_requirement(peer, req_c.as_ptr()) };
    if rc != 0 {
        unsafe { xpc_connection_cancel(peer) };
        return;
    }

    register_xpc_event_handler!(peer, xpc_peer_message_handler);
    unsafe {
        xpc_connection_resume(peer);
    }
}

/// Run the privileged macOS `launchd` / `SMAppService` XPC Mach service (`org.sought.helper`).
pub fn run_xpc_service() -> Result<(), String> {
    let Some(tid) = team_id() else {
        return Err(
            "SOUGHT_MACOS_TEAM_ID must be set at build time for mutual XPC code-signing verification"
                .into(),
        );
    };
    // Validate both requirements eagerly at service startup.
    let _ = build_code_signing_requirement(app_bundle_id(), tid)?;
    let _ = build_code_signing_requirement(helper_service_id(), tid)?;

    let service_c = CString::new(helper_service_id()).map_err(|e| e.to_string())?;
    let q_label = CString::new("org.sought.helper.xpc.listener").unwrap();
    let queue = unsafe { dispatch_queue_create(q_label.as_ptr(), std::ptr::null()) };
    if queue.is_null() {
        return Err("dispatch_queue_create failed".into());
    }

    let listener = unsafe {
        xpc_connection_create_mach_service(
            service_c.as_ptr(),
            queue,
            XPC_CONNECTION_MACH_SERVICE_LISTENER,
        )
    };
    unsafe { dispatch_release(queue) };
    if listener.is_null() {
        return Err("xpc_connection_create_mach_service(LISTENER) failed".into());
    }

    register_xpc_event_handler!(listener, xpc_listener_event_handler);
    unsafe {
        xpc_connection_resume(listener);
        dispatch_main();
    }
}

// --- Local development-only osascript fallback (compiled OUT of release/production builds) ---

#[cfg(debug_assertions)]
mod dev_osascript {
    use super::*;
    use std::process::Command;

    const LOCAL_PEERPID: libc::c_int = 0x002;

    fn peer_pid(stream: &UnixStream) -> Result<u32, String> {
        let mut pid: libc::pid_t = 0;
        let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                0, // SOL_LOCAL
                LOCAL_PEERPID,
                (&mut pid as *mut libc::pid_t).cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return Err(format!(
                "LOCAL_PEERPID failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(pid as u32)
    }

    fn peer_uid(stream: &UnixStream) -> Result<u32, String> {
        let mut uid: libc::uid_t = 0;
        let mut gid: libc::gid_t = 0;
        let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        if rc != 0 {
            return Err(format!(
                "getpeereid failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(uid)
    }

    fn attach_parent_exit_watchdog(parent_pid: u32) -> Result<(), String> {
        if parent_pid == 0 {
            return Ok(());
        }
        let kq = unsafe { libc::kqueue() };
        if kq < 0 {
            return Err(format!("kqueue failed: {}", std::io::Error::last_os_error()));
        }
        use std::os::fd::OwnedFd;
        let kq = unsafe { OwnedFd::from_raw_fd(kq) };
        set_cloexec(kq.as_raw_fd())?;
        let kev = libc::kevent {
            ident: parent_pid as usize,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_EXIT,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        let rc = unsafe { libc::kevent(kq.as_raw_fd(), &kev, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if rc < 0 {
            return Err(format!(
                "kevent(NOTE_EXIT, {parent_pid}) failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        std::thread::Builder::new().name("sought-parent-watchdog".into()).spawn(move || {
            let mut out: libc::kevent = unsafe { std::mem::zeroed() };
            loop {
                let rc = unsafe {
                    libc::kevent(kq.as_raw_fd(), std::ptr::null(), 0, &mut out, 1, std::ptr::null())
                };
                if rc < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                if rc > 0 {
                    std::process::exit(0);
                }
                break;
            }
        }).map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn connect_as_helper(endpoint: &str, parent_pid: u32) -> Result<Box<dyn ByteStream>, String> {
        let stream = UnixStream::connect(endpoint)
            .map_err(|e| format!("Failed to connect to '{endpoint}': {e}"))?;
        set_cloexec(stream.as_raw_fd())?;
        let pid = peer_pid(&stream)?;
        if parent_pid == 0 || pid != parent_pid {
            return Err(format!("Peer PID mismatch (got {pid}, expected {parent_pid})"));
        }
        attach_parent_exit_watchdog(parent_pid)?;
        Ok(Box::new(stream))
    }

    fn validate_safe_arg(s: &str, label: &str) -> Result<(), ElevationError> {
        if s.is_empty() || s.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err(ElevationError::IpcError(format!(
                "Invalid control characters in {label}"
            )));
        }
        Ok(())
    }

    pub fn spawn_and_connect(
        helper_bin: &Path,
        extra_args: &[&str],
        idle_timeout: Duration,
    ) -> Result<Box<dyn ByteStream>, ElevationError> {
        let socket_dir = crate::transport::private_socket_dir()?;
        let sock_path = socket_dir.path().join("ipc");

        let listener = crate::transport::bind_private_listener(&sock_path)?;
        listener.set_nonblocking(true).map_err(|e| {
            ElevationError::IpcError(format!("Failed to set nonblocking socket: {e}"))
        })?;

        let helper_str = helper_bin.to_string_lossy().into_owned();
        let sock_str = sock_path.to_string_lossy().into_owned();
        validate_safe_arg(&helper_str, "helper_bin")?;
        validate_safe_arg(&sock_str, "sock_path")?;

        // Pass all arguments via `osascript` argv and quote using AppleScript's native
        // `quoted form of` so no path is ever interpolated into script source.
        let script = r#"on run argv
            set cmd to quoted form of (item 1 of argv)
            repeat with i from 2 to count of argv
                set cmd to cmd & " " & quoted form of (item i of argv)
            end repeat
            do shell script (cmd & " >/dev/null 2>&1 &") with administrator privileges
        end run"#;

        let mut osascript = Command::new("/usr/bin/osascript");
        osascript
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        osascript.arg("-e").arg(script).arg("--").arg(&helper_str);
        for arg in extra_args {
            validate_safe_arg(arg, "extra_arg")?;
            osascript.arg(arg);
        }
        osascript
            .arg("--ipc")
            .arg(&sock_str)
            .arg("--parent-pid")
            .arg(std::process::id().to_string())
            .arg("--idle-timeout")
            .arg(idle_timeout.as_secs().to_string());

        let mut child = osascript
            .spawn()
            .map_err(|e| ElevationError::Unavailable(format!("Could not invoke osascript: {e}")))?;

        let stream = crate::transport::accept_with_child_wait(
            &listener,
            &mut child,
            Duration::from_secs(120),
            |status| (!status.success()).then_some(ElevationError::Cancelled),
        );
        let stream = stream?;
        crate::transport::reap_child(child)?;
        let uid = peer_uid(&stream).map_err(ElevationError::IpcError)?;
        if uid != 0 {
            return Err(ElevationError::AuthFailed(format!(
                "Elevated helper connected with non-root UID {uid}"
            )));
        }
        Ok(Box::new(stream))
    }
}

pub fn connect_as_helper(endpoint: &str, parent_pid: u32) -> Result<Box<dyn ByteStream>, String> {
    #[cfg(debug_assertions)]
    {
        dev_osascript::connect_as_helper(endpoint, parent_pid)
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (endpoint, parent_pid);
        Err("Direct socket helper mode is disabled in production macOS builds; use --xpc".into())
    }
}

pub fn spawn_and_connect(
    idle_timeout: Duration,
) -> Result<Box<dyn ByteStream>, ElevationError> {
    match spawn_and_connect_xpc(idle_timeout) {
        Ok(stream) => Ok(stream),
        Err(xpc_err) => {
            if should_fallback_to_dev_osascript(&xpc_err, cfg!(debug_assertions)) {
                #[cfg(debug_assertions)]
                {
                    let (helper_bin, extra_args) = crate::resolve_helper_invocation()?;
                    return dev_osascript::spawn_and_connect(&helper_bin, &extra_args, idle_timeout);
                }
            }
            Err(xpc_err)
        }
    }
}
