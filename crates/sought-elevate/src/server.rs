use crate::client::ByteStream;
use crate::protocol::{
    decode_request, encode_response, read_frame_idle_aware, write_frame, Request, Response,
};
use sought_fs::{FileSystem, FsError, ReadSeek};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Upper bound on server-side idle session lifetime so a caller cannot request an infinite session.
pub const MAX_IDLE_TIMEOUT_SECS: u64 = 3600;
/// Maximum time a one-shot helper will wait without any activity before terminating.
const ONE_SHOT_STALL_TIMEOUT: Duration = Duration::from_secs(300);
const ONE_SHOT_MAX_LIFETIME: Duration = Duration::from_secs(3600);
/// Maximum polling slice for `set_read_timeout` so parent-death and expiry checks stay responsive.
const IDLE_POLL_SLICE: Duration = Duration::from_secs(1);

/// Harden the elevated helper process environment immediately on startup.
pub(crate) fn harden_helper_process() {
    #[cfg(unix)]
    unsafe {
        // Restrict newly created files/dirs by default to owner-only until explicit mode is set.
        libc::umask(0o077);
    }
    #[cfg(windows)]
    crate::transport::harden_windows_dll_search();
}

/// Clamp caller-requested idle timeout to `[0, MAX_IDLE_TIMEOUT_SECS]`.
pub fn clamp_idle_timeout(secs: u64) -> Duration {
    Duration::from_secs(secs.min(MAX_IDLE_TIMEOUT_SECS))
}

enum OpenHandle {
    Read(Box<dyn Read + Send>),
    ReadSeek(Box<dyn ReadSeek>),
    Write(Box<dyn Write + Send>),
    Stage(Box<dyn sought_fs::StagedWrite>),
    Directory(Box<dyn sought_fs::DirectoryCursor>),
}

/// Parsed command-line options for the elevated helper process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperMode {
    /// Direct authenticated IPC connection (Windows Named Pipe, Linux `pkexec` fallback, macOS fallback).
    Ipc {
        ipc_endpoint: String,
        parent_pid: u32,
        /// Optional Linux `/proc/<pid>/stat` start time (field 22) for race-free `pidfd_open` tracking.
        parent_starttime: Option<u64>,
        /// Idle lifetime in seconds (`0` = one-shot mode).
        idle_timeout_secs: u64,
    },
    /// System D-Bus Polkit service (`org.sought.Helper`) on Linux.
    PolkitDbus,
    /// Privileged XPC Mach service (`org.sought.helper`) on macOS.
    Xpc,
}

/// Parsed command-line options for the elevated helper process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperArgs {
    pub ipc_endpoint: String,
    pub parent_pid: u32,
    pub parent_starttime: Option<u64>,
    /// Idle lifetime in seconds. When `0`, the helper operates in **one-shot mode**:
    /// it stays alive for the lifetime of a single user operation (which may issue multiple
    /// RPCs and streaming handles), then exits immediately upon explicit `Shutdown`, peer
    /// disconnect, or `ONE_SHOT_STALL_TIMEOUT` without being reused across operations.
    pub idle_timeout_secs: u64,
}

impl HelperMode {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let collected: Vec<String> = args.into_iter().collect();
        if collected.len() == 1 && collected[0] == "--polkit-dbus" {
            return Ok(Self::PolkitDbus);
        }
        if collected.len() == 1 && collected[0] == "--xpc" {
            return Ok(Self::Xpc);
        }
        let parsed = HelperArgs::parse(collected)?;
        Ok(Self::Ipc {
            ipc_endpoint: parsed.ipc_endpoint,
            parent_pid: parsed.parent_pid,
            parent_starttime: parsed.parent_starttime,
            idle_timeout_secs: parsed.idle_timeout_secs,
        })
    }
}

impl HelperArgs {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut iter = args.into_iter();
        let mut ipc_endpoint: Option<String> = None;
        let mut parent_pid: Option<u32> = None;
        let mut parent_starttime: Option<u64> = None;
        let mut idle_timeout_secs: u64 = 300;

        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--ipc" => {
                    ipc_endpoint = iter.next();
                }
                "--parent-pid" => {
                    let raw = iter
                        .next()
                        .ok_or_else(|| "--parent-pid requires a value".to_string())?;
                    parent_pid = Some(
                        raw.parse::<u32>()
                            .map_err(|e| format!("Invalid --parent-pid '{raw}': {e}"))?,
                    );
                }
                "--parent-starttime" => {
                    let raw = iter
                        .next()
                        .ok_or_else(|| "--parent-starttime requires a value".to_string())?;
                    parent_starttime = Some(
                        raw.parse::<u64>()
                            .map_err(|e| format!("Invalid --parent-starttime '{raw}': {e}"))?,
                    );
                }
                "--idle-timeout" => {
                    let raw = iter
                        .next()
                        .ok_or_else(|| "--idle-timeout requires a value".to_string())?;
                    idle_timeout_secs = raw
                        .parse::<u64>()
                        .map_err(|e| format!("Invalid --idle-timeout '{raw}': {e}"))?;
                }
                other => {
                    return Err(format!("Unknown helper argument: {other}"));
                }
            }
        }

        let ipc_endpoint =
            ipc_endpoint.ok_or_else(|| "Missing required --ipc argument".to_string())?;
        let parent_pid =
            parent_pid.ok_or_else(|| "Missing required --parent-pid argument".to_string())?;

        if parent_pid == 0 {
            return Err("--parent-pid must be positive".into());
        }

        Ok(Self {
            ipc_endpoint,
            parent_pid,
            parent_starttime,
            idle_timeout_secs,
        })
    }
}

/// Shared entry point used by **both** `sought-helper` binary and `sought --elevated-helper`.
pub fn run_helper_from_args(args: impl IntoIterator<Item = String>) -> ExitCode {
    harden_helper_process();

    let mode = match HelperMode::parse(args) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("sought-helper: {err}");
            return ExitCode::FAILURE;
        }
    };

    match mode {
        HelperMode::PolkitDbus => {
            #[cfg(target_os = "linux")]
            {
                if let Err(err) = crate::transport::run_polkit_dbus_service() {
                    eprintln!("sought-helper: Polkit D-Bus service error: {err}");
                    return ExitCode::FAILURE;
                }
                ExitCode::SUCCESS
            }
            #[cfg(not(target_os = "linux"))]
            {
                eprintln!("sought-helper: --polkit-dbus is only supported on Linux");
                ExitCode::FAILURE
            }
        }
        HelperMode::Xpc => {
            #[cfg(target_os = "macos")]
            {
                if let Err(err) = crate::transport::run_xpc_service() {
                    eprintln!("sought-helper: XPC service error: {err}");
                    return ExitCode::FAILURE;
                }
                ExitCode::SUCCESS
            }
            #[cfg(not(target_os = "macos"))]
            {
                eprintln!("sought-helper: --xpc is only supported on macOS");
                ExitCode::FAILURE
            }
        }
        HelperMode::Ipc {
            ipc_endpoint,
            parent_pid,
            parent_starttime,
            idle_timeout_secs,
        } => {
            let stream = match crate::transport::connect_as_helper(
                &ipc_endpoint,
                parent_pid,
                parent_starttime,
            ) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("sought-helper: IPC authentication failed: {err}");
                    return ExitCode::FAILURE;
                }
            };

            let idle_timeout = clamp_idle_timeout(idle_timeout_secs);
            serve_connection(stream, Arc::new(crate::safe_fs::SafeElevatedFs), idle_timeout);
            ExitCode::SUCCESS
        }
    }
}

/// Serve allowlisted `FileSystem` RPC requests on an already-authenticated byte stream.
///
/// - When `idle_timeout` is `Duration::ZERO` (one-shot mode), stays alive for the lifetime
///   of a single user operation (including multiple metadata RPCs and streaming handles) and
///   exits immediately on `Request::Shutdown`, peer disconnect, or `ONE_SHOT_STALL_TIMEOUT`.
/// - When `idle_timeout` is non-zero, enforces real read timeouts on `stream` so inactive
///   sessions actively expire and close even when the peer sends nothing, and terminates
///   immediately upon peer disconnection (EOF / broken pipe / peer process exit).
pub fn serve_connection<S: ByteStream>(
    mut stream: S,
    fs: Arc<dyn FileSystem>,
    idle_timeout: Duration,
) {
    let one_shot = idle_timeout.is_zero();
    let effective_timeout = if one_shot {
        ONE_SHOT_STALL_TIMEOUT
    } else {
        idle_timeout.min(Duration::from_secs(MAX_IDLE_TIMEOUT_SECS))
    };
    let mut handles: HashMap<u64, OpenHandle> = HashMap::new();
    let mut next_handle: u64 = 1;
    let started = Instant::now();
    let mut last_activity = started;
    let _ = stream.set_write_timeout(Some(crate::client::RPC_TIMEOUT));

    loop {
        if !stream.is_peer_alive() {
            break;
        }
        let elapsed = last_activity.elapsed();
        if elapsed >= effective_timeout {
            break;
        }

        let mut remaining = effective_timeout.saturating_sub(elapsed);
        if one_shot {
            remaining = remaining.min(ONE_SHOT_MAX_LIFETIME.saturating_sub(started.elapsed()));
            if remaining.is_zero() { break; }
        }
        let slice = remaining.min(IDLE_POLL_SLICE).max(Duration::from_millis(1));
        let _ = stream.set_read_timeout(Some(slice));
        let frame_timeout = if one_shot {
            Duration::from_secs(30).min(ONE_SHOT_MAX_LIFETIME.saturating_sub(started.elapsed()))
        } else {
            Duration::from_secs(30)
        };

        let frame = match read_frame_idle_aware(&mut stream, frame_timeout) {
            Ok(Some(f)) => f,
            Ok(None) => {
                // Clean read timeout before any bytes of the next frame arrived.
                if last_activity.elapsed() >= effective_timeout || !stream.is_peer_alive() {
                    break;
                }
                continue;
            }
            Err(_) => break,
        };

        let req = match decode_request(&frame) {
            Ok(r) => r,
            Err(err) => {
                let _ = write_frame(
                    &mut stream,
                    &encode_response(&Response::Err(FsError::Other(err.to_string()))),
                );
                break;
            }
        };

        let is_shutdown = matches!(req, Request::Shutdown);
        let is_probe = matches!(req, Request::Ping | Request::CloseHandle { .. });

        let resp = dispatch_request(
            req,
            &*fs,
            &mut handles,
            &mut next_handle,
            if one_shot { Duration::ZERO } else { effective_timeout },
            last_activity,
        );

        let payload = encode_response(&resp);
        let payload = if payload.len() > crate::protocol::MAX_FRAME_LEN {
            encode_response(&Response::Err(FsError::Other("Elevated response exceeds the frame limit".into())))
        } else {
            payload
        };
        if write_frame(&mut stream, &payload).is_err() {
            break;
        }

        if !is_probe {
            last_activity = Instant::now();
        }
        if is_shutdown {
            break;
        }
    }
}

fn dispatch_request(
    req: Request,
    fs: &dyn FileSystem,
    handles: &mut HashMap<u64, OpenHandle>,
    next_handle: &mut u64,
    idle_timeout: Duration,
    last_activity: Instant,
) -> Response {
    const MAX_OPEN_HANDLES: usize = 256;
    if handles.len() >= MAX_OPEN_HANDLES {
        if matches!(req, Request::OpenDir { .. } | Request::BeginStage { .. }) {
            return Response::LookupError(sought_fs::LookupError::new(
                sought_fs::LookupErrorKind::LimitExceeded,
                "Too many elevated handles",
            ));
        }
        if matches!(req, Request::OpenRead { .. } | Request::OpenReadSeek { .. } | Request::CreateWrite { .. }) {
            return Response::Err(FsError::Other("Too many elevated handles".into()));
        }
    }
    match req {
        Request::OpenDir { path } => match fs.open_directory(&path, sought_fs::ListingFields::Panel, &Default::default()) {
            Ok(cursor) => {
                let id = *next_handle;
                *next_handle = next_handle.wrapping_add(1);
                handles.insert(id, OpenHandle::Directory(cursor));
                Response::Handle(id)
            }
            Err(error) => Response::LookupError(error),
        },
        Request::ReadDirBatch { handle, limit } => match handles.get_mut(&handle) {
            Some(OpenHandle::Directory(cursor)) => {
                let limit = std::num::NonZeroUsize::new(limit.clamp(1, 128) as usize).unwrap();
                let batch = cursor.next_batch(limit, &Default::default());
                if batch.end.is_some() {
                    handles.remove(&handle);
                }
                Response::DirectoryBatch { entries: batch.entries, end: batch.end }
            }
            _ => Response::Err(FsError::Other("Invalid directory handle".into())),
        },
        Request::Stat { path } => match fs.stat_entry(&path) {
            Ok(e) => Response::Entry(e),
            Err(e) => Response::Err(e),
        },
        Request::Exists { path } => Response::Bool(fs.exists(&path)),
        Request::IsDir { path } => Response::Bool(fs.is_dir(&path)),
        Request::FileSize { path } => match fs.file_size(&path) {
            Ok(n) => Response::U64(n),
            Err(e) => Response::Err(e),
        },
        Request::GetMode { path } => Response::OptU32(fs.get_mode(&path)),
        Request::StatOwner { path } => Response::OptOwner(fs.stat_owner(&path)),
        Request::CreateDir { path } => match fs.create_dir(&path) {
            Ok(()) => Response::Unit,
            Err(e) => Response::Err(e),
        },
        Request::CreateFile { path } => match fs.create_file(&path) {
            Ok(()) => Response::Unit,
            Err(e) => Response::Err(e),
        },
        Request::RemoveFile { path } => match fs.remove_file(&path) {
            Ok(()) => Response::Unit,
            Err(e) => Response::Err(e),
        },
        Request::RemoveDirAll { path } => match fs.remove_dir_all(&path) {
            Ok(()) => Response::Unit,
            Err(e) => Response::Err(e),
        },
        Request::RenameNoReplace { src, dest } => match fs.try_rename_noreplace(&src, &dest) {
            Ok(value) => Response::Bool(value),
            Err(error) => Response::LookupError(error),
        },
        Request::TryRename { src, dest } => match fs.try_rename(&src, &dest) {
            Ok(b) => Response::Bool(b),
            Err(e) => Response::Err(e),
        },
        Request::SetPermissions { path, mode } => match fs.set_permissions(&path, mode) {
            Ok(()) => Response::Unit,
            Err(e) => Response::Err(e),
        },
        Request::SetReadonly { path, readonly } => match fs.set_readonly(&path, readonly) {
            Ok(()) => Response::Unit,
            Err(e) => Response::Err(e),
        },
        Request::OpenRead { path } => match fs.open_read(&path) {
            Ok(r) => {
                let id = *next_handle;
                *next_handle = next_handle.wrapping_add(1);
                handles.insert(id, OpenHandle::Read(r));
                Response::Handle(id)
            }
            Err(e) => Response::Err(e),
        },
        Request::OpenReadSeek { path } => match fs.open_read_seek(&path) {
            Ok(Some(r)) => {
                let id = *next_handle;
                *next_handle = next_handle.wrapping_add(1);
                handles.insert(id, OpenHandle::ReadSeek(r));
                Response::OptHandle(Some(id))
            }
            Ok(None) => Response::OptHandle(None),
            Err(e) => Response::Err(e),
        },
        Request::ReadChunk { handle, max_bytes } => {
            let max = (max_bytes as usize).min(1024 * 1024);
            let mut buf = vec![0u8; max];
            let res = loop {
                let read = match handles.get_mut(&handle) {
                    Some(OpenHandle::Read(r)) => r.read(&mut buf),
                    Some(OpenHandle::ReadSeek(r)) => r.read(&mut buf),
                    _ => return Response::Err(FsError::Other("Invalid read handle".into())),
                };
                match read {
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    result => break result,
                }
            };
            match res {
                Ok(n) => {
                    buf.truncate(n);
                    Response::Bytes(buf)
                }
                Err(e) => Response::Err(FsError::Other(e.to_string())),
            }
        }
        Request::SeekRead { handle, position } => match handles.get_mut(&handle) {
            Some(OpenHandle::ReadSeek(r)) => match r.seek(position) {
                Ok(p) => Response::U64(p),
                Err(e) => Response::Err(FsError::Other(e.to_string())),
            },
            _ => Response::Err(FsError::Other("Invalid seekable read handle".into())),
        },
        Request::CreateWrite { path } => match fs.create_write(&path) {
            Ok(w) => {
                let id = *next_handle;
                *next_handle = next_handle.wrapping_add(1);
                handles.insert(id, OpenHandle::Write(w));
                Response::Handle(id)
            }
            Err(e) => Response::Err(e),
        },
        Request::WriteChunk { handle, data } => {
            let result = match handles.get_mut(&handle) {
                Some(OpenHandle::Write(writer)) => writer.write_all(&data),
                Some(OpenHandle::Stage(writer)) => writer.write_all(&data),
                _ => return Response::Err(FsError::Other("Invalid write handle".into())),
            };
            result.map_or_else(|error| Response::Err(error.to_string().into()), |()| Response::U64(data.len() as u64))
        }
        Request::FlushHandle { handle } => {
            let result = match handles.get_mut(&handle) {
                Some(OpenHandle::Write(writer)) => writer.flush(),
                Some(OpenHandle::Stage(writer)) => writer.flush(),
                _ => return Response::Err(FsError::Other("Invalid write handle".into())),
            };
            result.map_or_else(|error| Response::Err(error.to_string().into()), |()| Response::Unit)
        }
        Request::InspectDestination { path } => fs.inspect_write_destination(&path, &Default::default())
            .map_or_else(Response::LookupError, Response::Destination),
        Request::BeginStage { path } => match fs.begin_staged_write(&path, &Default::default()) {
            Ok(writer) => {
                let id = *next_handle;
                *next_handle = next_handle.wrapping_add(1);
                handles.insert(id, OpenHandle::Stage(writer));
                Response::Handle(id)
            }
            Err(error) => Response::LookupError(error),
        },
        Request::StageMode { handle, mode } => match handles.get_mut(&handle) {
            Some(OpenHandle::Stage(writer)) => writer.set_unix_mode(mode)
                .map_or_else(Response::LookupError, |()| Response::Unit),
            _ => Response::Err(FsError::Other("Invalid staged writer".into())),
        },
        Request::CommitStage { handle, expected } => match handles.remove(&handle) {
            Some(OpenHandle::Stage(writer)) => Response::Commit(writer.commit(&expected, &Default::default())),
            _ => Response::Err(FsError::Other("Invalid staged writer".into())),
        },
        Request::AbortStage { handle } => match handles.remove(&handle) {
            Some(OpenHandle::Stage(writer)) => writer.abort().map_or_else(Response::LookupError, |()| Response::Unit),
            _ => Response::Err(FsError::Other("Invalid staged writer".into())),
        },
        Request::MoveStamp { path } => fs.move_source_stamp(&path).map_or_else(Response::Err, Response::MoveStamp),
        Request::RemoveCopied { path, expected } => fs.remove_copied_source(&path, &expected)
            .map_or_else(Response::Err, |()| Response::Unit),
        Request::CloseHandle { handle } => {
            handles.remove(&handle);
            Response::Unit
        }
        Request::Ping => {
            let rem = if idle_timeout.is_zero() {
                0
            } else {
                idle_timeout.saturating_sub(last_activity.elapsed()).as_secs()
            };
            Response::Pong {
                idle_remaining_secs: rem,
            }
        }
        Request::Shutdown => Response::Bye,
    }
}
