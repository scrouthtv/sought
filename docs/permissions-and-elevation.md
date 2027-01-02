# Permissions & Privilege Elevation

`sought` always runs **un-elevated**. When a filesystem operation fails due to insufficient permissions, `sought` surfaces a detailed diagnosis and asks the user to confirm before delegating **only** the approved operation to a short-lived elevated helper process.

---

## 1. Structured Permission Errors (`sought-fs::error`)

All `FileSystem` operations return `Result<T, FsError>`. When an OS error reports `PermissionDenied` (`EACCES`/`EPERM` on Unix, `ERROR_ACCESS_DENIED`/`ERROR_PRIVILEGE_NOT_HELD` on Windows), `FsError::from_io` builds a detailed, context-aware explanation describing the exact failure:

- `OpenRead`: *"No read permission on source file `<path>` (mode ..., owned by `user:group`)."*
- `ReadDir`: *"No read or traverse permission on folder `<path>`."*
- `CreateDir` / `CreateFile` / `CreateWrite`: *"No write permission on destination folder `<parent>`."*
- `Overwrite`: *"No write or delete permission on existing file `<path>` to overwrite it."*
- `RemoveFile` / `RemoveDir`: *"No delete permission on `<path>` (requires write permission on parent folder `<parent>`)."*
- `Rename`: *"No move/rename permission between `<src_parent>` and `<dst_parent>`."*
- `SetPermissions`: *"Not permitted to change permissions on `<path>`."*

Background MIME magic sniffing (`LocalFs::detect_mime`) and directory watching (`sought-fs::watch`) remain strictly un-elevated and never prompt.

---

## 2. Elevated Helper Security Model (`crates/sought-elevate`)

`sought-elevate` is a GUI-free crate implementing a strictly allowlisted binary `FileSystem` RPC server (zero shell execution, zero arbitrary process spawning, zero temp-file tokens).

### Security Invariants Across All Backends

1. **Active Inactivity Expiration & Disconnect Termination**:
   - `server::serve_connection` enforces real read timeouts (`set_read_timeout` via `SO_RCVTIMEO` on Unix and overlapped `WaitForMultipleObjects([io_event, peer_process], timeout)` on Windows) so idle sessions actively expire and close even when the peer sends nothing.
   - Server-side idle timeout is clamped to `MAX_IDLE_TIMEOUT_SECS = 3600`, and `--idle-timeout 0` runs in strict **one-shot mode**: the helper stays alive for the lifetime of a single user operation (allowing multi-RPC workflows such as preview `file_size` + `open_read` + `ReadChunk` or reading a protected source for a copy), is never cached or shared across operations, and exits when the final transport handle closes or the session reaches `ONE_SHOT_STALL_TIMEOUT`.
   - Sessions terminate immediately on peer EOF/disconnect and via OS parent-death watchdogs (`pidfd_open` + `/proc/<pid>/stat` starttime on Linux, `OpenProcess(SYNCHRONIZE)` on Windows, `kqueue(EVFILT_PROC, NOTE_EXIT)` on macOS).
2. **No Downgrade Fallback on Authentication Failures**:
   - **Linux**: `org.sought.Helper` Polkit D-Bus errors only fall back to `pkexec` when the D-Bus service is genuinely uninstalled (`ServiceUnknown` / `NameHasNoOwner` / `Spawn.ServiceNotFound`) and (in release builds) no system service manifest exists on disk. `Cancelled`, `Denied`, `Failed`, `NoReply`, and `IpcError` never fall back.
   - **macOS**: Production builds use XPC + `Security.framework` (`AuthorizationExternalForm`) exclusively (`dev_osascript` is compiled out in release builds). Even in debug builds, `should_fallback_to_dev_osascript` never falls back on `Cancelled`, `AuthFailed` (including peer code-signing failures), or `IpcError`.
   - **Windows**: Single UAC + Secured Named Pipe path with no weaker fallback.
3. **Non-Inheritable IPC Handles by Default**:
   - **Linux & macOS**: Every socketpair (`SOCK_CLOEXEC`), listener, accepted/connected stream, received FD, `pidfd`, and `kqueue` FD has `FD_CLOEXEC` explicitly enforced.
   - **Windows**: Every named pipe, overlapped event, and process handle is created with `bInheritHandle = 0` and explicitly cleared with `SetHandleInformation(..., HANDLE_FLAG_INHERIT, 0)`.
4. **Administrator-Protected Installations & Dependencies**:
   - Production builds (`!debug_assertions`) check system admin-installed helper locations first and require `verify_admin_protected_binary` on the binary and every ancestor directory up to the root (root-owned, non-symlink, `mode & 0o022 == 0` on Unix; owned by Administrators, SYSTEM, or TrustedInstaller with protected ACLs on Windows).
   - Linux strips `LD_PRELOAD`/`LD_LIBRARY_PATH`/`LD_AUDIT`/`GCONV_PATH`/`IFS` and invokes `/usr/bin/pkexec`; Windows calls `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` + `SetDllDirectoryW("")` and spawns with `lpDirectory = %SystemRoot%\System32`; macOS ships Hardened Runtime (`packaging/macos/entitlements.plist`) with mutual `xpc_connection_set_peer_code_signing_requirement` (Team ID + identifier).
   - Reference system manifests live under `packaging/polkit/org.sought.helper.policy`, `packaging/dbus/org.sought.Helper.service`, `packaging/dbus/org.sought.Helper.conf`, `packaging/macos/org.sought.helper.plist`, `packaging/macos/fs-authorization-right.plist`, and `packaging/macos/entitlements.plist`.
5. **Symlink, Junction, and TOCTOU Race Protection (`safe_fs::SafeElevatedFs`)**:
   - Every elevated RPC runs through `SafeElevatedFs` (not raw `LocalFs`):
     - **Unix**: Component-by-component `openat(..., O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)` parent pinning, `openat(..., O_NOFOLLOW | O_NONBLOCK)` + `fstat` regular-file verification, `O_CREAT | O_EXCL | O_NOFOLLOW` atomic creation, `fchmod` on opened FDs, `renameat`/`mkdirat`/`unlinkat`, and `fdopendir` + `fstatat(AT_SYMLINK_NOFOLLOW)` recursive delete that never recurses into symlinks.
     - **Windows**: Rejects relative/UNC/device paths and non-canonical `.`/`..` components, pins every ancestor directory from the drive root via `NtCreateFile` with `OBJECT_ATTRIBUTES.RootDirectory` and `FILE_OPEN_REPARSE_POINT`, rejects any `FILE_ATTRIBUTE_REPARSE_POINT` (blocking both NTFS symlinks and directory junctions), and keeps the validated parent handle open across every read, metadata query, enumeration, and mutation (`NtCreateFile(RootDirectory)`, `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)`, `NtSetInformationFile(FileRenameInformation)` with `RootDirectory`, and `SetFileInformationByHandle` for `FileDispositionInfoEx`/`FileDispositionInfo` and `FileBasicInfo`). No path is ever reopened after validation, and `remove_dir_all` never recurses into junctions or symlinks.
6. **Zero Privileged File Paths in Shell Commands**:
   - All target filesystem paths travel strictly inside length-prefixed binary RPC frames over the authenticated IPC stream — never on `argv` or interpolated into shell commands.
7. **Explicit Cross-Process Integration Checks (Keeping `cargo test` Hermetic)**:
   - Host-touching and process-spawning checks live under `crates/sought-elevate/examples/` rather than `tests/` so `cargo test --workspace` remains 100% hermetic while `cargo clippy --workspace --all-targets` continues to compile-check and lint them:
     - **Linux**: `cargo build -p sought-elevate --bin sought-helper && cargo run -p sought-elevate --example security_integration` (verifies `SO_PEERCRED` PID/UID rejection, disconnect termination, `FD_CLOEXEC` non-inheritance across `execve`, `SafeElevatedFs` symlink/TOCTOU blocking, and admin-protected path validation).
     - **Windows**: `cargo run -p sought-elevate --example windows_security_integration` (verifies unsafe path rejection, NTFS directory junction blocking, junction-safe `remove_dir_all`, and handle-bound operation roundtrips).
   - Both run explicitly in the dedicated `elevation-integration` CI job in `.github/workflows/ci.yml`.
   - `MockFs::denied` uses the pure `diagnose_permission_denied_with` formatter and reads only in-memory `MockMeta`, never probing real host metadata.
8. **Non-Blocking Session Management & Off-Thread Diagnostics**:
   - `ElevationManager::status()` always returns a cached `ElevationStatus` with zero I/O, IPC, or `shutdown()` RPCs; live liveness probes and stale-session eviction run only via `ElevationManager::refresh_status()` on background workers (coalesced by `status_refresh_in_flight`).
   - `SystemElevationManager` never holds its `session` mutex across helper path validation, OS authorization prompts, or `shutdown()` RPCs, and tracks a `generation` counter so an in-flight `ensure_elevated_fs()` never resurrects a session dropped by `drop_privileges()`.
   - Folder navigation, file creation, permissions changes, and standalone F3 previews can offer elevation for a permission denial from the originating local provider. The preview uses its byte-source open to detect denial. Background reads and Quick View keep using ordinary access.

---

## 3. Interactive UI Flows & Session Controls (`crates/sought-ui`)

All elevation state lives in `ElevationState` (`crates/sought-ui/src/app/elevation.rs`), injected with `Arc<dyn ElevationManager>` via `AppDeps` (`SystemElevationManager` in production, `MockElevationManager` in hermetic tests).

### Single-Action Confirmation (`Dialog::ElevationConfirm`)
- Triggered when a user-initiated action fails with `FsError::PermissionDenied`:
  - **Browsing a folder** (`PendingElevation::BrowseDir`): grants tab-scoped elevated read access to that directory subtree (`PanelState::elevated_read_roots`).
  - **`F3` file preview** (`PendingElevation::PreviewFile`): opens the preview window backed by `ElevatedFs` when the byte source fails to open with permission denied.
  - **Creating a folder or file** (`PendingElevation::CreateDir` / `PendingElevation::CreateFile`).
  - **Applying permissions in Properties** (`PendingElevation::SetPermissions`).
- Displays the action summary, structured permission diagnosis, and raw OS error in a `540 × 230` modal window with **Cancel** and **Elevate & Retry**.

### Mid-Operation Permission Prompt (Copy, Move & Delete)
- Copy (`start_copy_interactive`), move (`start_move_interactive`), and delete (`start_delete_interactive`) defer pre-scan permission denials to the transfer phase and pause on a `Condvar` when any item fails with `PermissionDenied`, reopening the `active_op` window at `620 × 260` (**Permission denied**):
  - **Elevate this item** (`PermissionResolution::ElevateSingle`): elevates only the failing item.
  - **Elevate entire operation** (`PermissionResolution::ElevateAllForOp`): reuses authorization for subsequent denials in the same scope. Source reads, destination writes, and native renames have separate approval scopes.
  - **Skip** (`PermissionResolution::Skip`): leaves the item untouched (and preserves destinations on staged overwrites) and continues.
  - **Cancel** (`PermissionResolution::Cancel`): aborts the operation cleanly.
- **Stale-completion binding**: In-flight authorization requests bind `(request_id, op_id, prompt_id, item_path)` and deliver results via `FileOperation::resolve_permission_for(prompt_id, ...)`. Cancelling, skipping, or finishing an operation invalidates pending/in-flight elevation requests so a late auth completion can never resolve a different prompt or operation.

Same-filesystem Move and Rename can retry a denied native move through the helper. The helper uses a no-replacement operation, so a newly arrived destination is preserved. A streaming transfer opens the source before preparing its destination stage. The helper binds a stage to the approved destination and checks its revision again at publication. It can stage replacements and remove verified move sources under administrator-controlled paths. Privileged staging and checked deletion reject paths whose ancestry, volume, or permissions cannot be verified. Windows staging also checks the ACL inherited by new files and folders. On macOS, the verified startup Data volume is supported and ACL grants are checked alongside mode bits. A shared sticky directory is rejected for privileged staging and only allows checked removal of an existing administrator-protected entry. An unconfirmed commit or unverified cleanup retains the source.

### Tab-Scoped Read Grants & Toolbar Session Indicator
- Confirming elevation to enter an unreadable directory records that path in `PanelState::elevated_read_roots` for **that tab only**. Subsequent navigation into child directories and `F3` previews within that subtree reuse the active elevated session without re-prompting.
- While an elevated session is active, the toolbar (`view_icon_bar`) displays an **`Elevated (MM:SS)`** badge and a **Drop** button, updated once per second via `Message::ElevationStatusTick` (unsubscribed when inactive).
- Clicking **Drop** (`Message::DropElevatedPrivileges`) — or helper exit/idle timeout detected by `ElevationStatusRefreshed` — immediately revokes all tab-scoped read roots across both panels and closes elevated previews and listings; **Drop** additionally invalidates in-flight auth requests and closes any open `ElevationConfirm` dialog. Revocation prevents further requests through retained handles.

### Inaccessible Entry Indicator & Properties Permissions Editor
- When `[elevation].show_inaccessible_indicator = true`, panel rows with `FileEntry::accessible == false` prefix `!` to their attributes column in `palette.warning_fg`.
- Opening **Properties** (`480 × 390`) asynchronously resolves `(user, group)` via `FileSystem::stat_owner` (`Message::PropertiesOwnerReady`) and exposes an interactive permissions editor (Unix Owner/Group/Other `Read`/`Write`/`Exec` checkboxes synced with an octal `text_input`, or a Windows **Read-only** checkbox) with **Apply** (`set_permissions` / `set_readonly`, prompting for elevation on `PermissionDenied`).

---

## 4. Configuration (`[elevation]`)

```toml
[elevation]
idle_timeout_secs = 300
show_inaccessible_indicator = true
```

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `idle_timeout_secs` | `u64` | `300` | Inactivity timeout in seconds before the elevated helper exits automatically (clamped server-side to `3600`). Set to `0` for strict **one-shot mode** (helper lives only for a single user operation and is never cached across operations). |
| `show_inaccessible_indicator` | `bool` | `true` | Prefix `!` in warning color on file-list entries that the un-elevated process cannot read or traverse. |


### Native installation verification

Verify the release helper on a clean Windows install under the actual installer directory, including UAC approval, cancellation, and session expiry. On Windows and Linux, exercise native moves and streaming replacement in an administrator-controlled directory, then confirm a denied cleanup or failed publish leaves the source in place. On macOS, sign both binaries with the release Team ID, install and approve the bundled daemon through `SMAppService`, and verify the configured authorization right and mutual XPC signing checks. Exercise approval, cancellation, and an expired session from the installed app.

Use the production Team ID when building the helper and the app. Sign the standalone helper with the identifier expected by XPC, then sign the containing app using its own bundle identifier:

```sh
codesign --force --options runtime --timestamp \
  --entitlements packaging/macos/entitlements.plist \
  --identifier org.sought.helper --sign "$SIGNING_IDENTITY" "$HELPER_BINARY"
codesign --force --options runtime --timestamp \
  --entitlements packaging/macos/entitlements.plist \
  --sign "$SIGNING_IDENTITY" "$APP_BUNDLE"
```

Release macOS packaging is responsible for registering the daemon with `SMAppService` and provisioning `org.sought.helper.fs` from `packaging/macos/fs-authorization-right.plist`. Confirm that an absent service or right fails before a credentials prompt and that a fresh operation after Drop requests OS authorization. The app connects to the registered service. Its XPC authorization reference is freed with rights destruction after the handshake. Linux packaged Polkit requests use `auth_admin`, while the app manages the lifetime of the resulting session.

Helper builds must match the app's elevation protocol version. Directory pages are bounded and the helper limits open handles. One-shot sessions are never reused and have a five-minute inactivity limit and a one-hour lifetime limit. Dropping privileges wakes blocked transport I/O. Any already submitted mutation must be reconciled if its reply was lost.
