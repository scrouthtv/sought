use crate::protocol::{decode_response, encode_request, read_frame, write_frame, Request, Response};
use sought_fs::FsError;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type TransportAbort = Box<dyn Fn() + Send + Sync>;
pub(crate) const RPC_TIMEOUT: Duration = Duration::from_secs(120);

pub trait ByteStream: Read + Write + Send {
    /// Non-blocking liveness check for the underlying peer process/transport.
    fn is_peer_alive(&self) -> bool {
        true
    }

    fn abort_handle(&self) -> Option<TransportAbort> { None }

    fn set_write_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> { Ok(()) }

    /// Configure a read timeout so idle sessions can wake up and expire cleanly.
    fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl ByteStream for Box<dyn ByteStream> {
    fn is_peer_alive(&self) -> bool {
        (**self).is_peer_alive()
    }

    fn abort_handle(&self) -> Option<TransportAbort> { (**self).abort_handle() }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_write_timeout(timeout)
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_read_timeout(timeout)
    }
}

#[cfg(unix)]
impl ByteStream for std::os::unix::net::UnixStream {
    fn is_peer_alive(&self) -> bool {
        use std::os::fd::AsRawFd;
        let mut byte: u8 = 0;
        // SAFETY: non-blocking 1-byte peek on a valid socket fd.
        let rc = unsafe {
            libc::recv(
                self.as_raw_fd(),
                (&mut byte as *mut u8).cast(),
                1,
                libc::MSG_PEEK | libc::MSG_DONTWAIT,
            )
        };
        if rc > 0 {
            return true;
        }
        if rc == 0 {
            // Peer closed connection cleanly (EOF).
            return false;
        }
        let err = io::Error::last_os_error();
        matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
        )
    }

    fn abort_handle(&self) -> Option<TransportAbort> {
        let abort_socket = self.try_clone().ok()?;
        Some(Box::new(move || { let _ = abort_socket.shutdown(std::net::Shutdown::Both); }))
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        std::os::unix::net::UnixStream::set_write_timeout(self, timeout)
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        std::os::unix::net::UnixStream::set_read_timeout(self, timeout)
    }
}

/// Shared thread-safe RPC client connected to an elevated helper session.
pub struct IpcClient {
    stream: Mutex<Option<Box<dyn ByteStream>>>,
    abort: Option<TransportAbort>,
    pending_closes: Mutex<Vec<u64>>,
    last_activity: Mutex<Instant>,
    idle_timeout: Duration,
    alive: Mutex<bool>,
}

impl IpcClient {
    pub fn new(stream: Box<dyn ByteStream>, idle_timeout: Duration) -> Self {
        let _ = stream.set_read_timeout(Some(RPC_TIMEOUT));
        let _ = stream.set_write_timeout(Some(RPC_TIMEOUT));
        Self {
            abort: stream.abort_handle(),
            pending_closes: Mutex::new(Vec::new()),
            stream: Mutex::new(Some(stream)),
            last_activity: Mutex::new(Instant::now()),
            idle_timeout,
            alive: Mutex::new(true),
        }
    }

    pub fn call(&self, req: &Request) -> Result<Response, FsError> {
        let mut guard = self.stream.lock()
            .map_err(|_| FsError::Other("Elevated IPC lock poisoned".into()))?;
        if !self.alive.lock().map(|alive| *alive).unwrap_or(false) {
            guard.take();
            return Err(FsError::Other("Elevated session ended".into()));
        }
        let stream = guard.as_mut()
            .ok_or_else(|| FsError::Other("Elevated session ended".into()))?;
        let response = (|| {
            let closes = std::mem::take(&mut *self.pending_closes.lock()
                .map_err(|_| FsError::Other("Elevated handle queue poisoned".into()))?);
            for handle in closes {
                exchange(stream, &Request::CloseHandle { handle })?;
            }
            exchange(stream, req)
        })();
        if !matches!(req, Request::Ping) && let Ok(mut last) = self.last_activity.lock() {
            *last = Instant::now();
        }
        if let Ok(mut alive) = self.alive.lock()
            && (!*alive || response.is_err() || matches!(response, Ok(Response::Bye)))
        {
            *alive = false;
            if let Some(abort) = self.abort.as_ref() { abort(); }
            guard.take();
        }
        response
    }

    pub fn close_handle(&self, handle: u64) {
        // Keep drops nonblocking on the UI. Before any subsequent request (or on
        // background status refresh), the server releases previously dropped
        // handles under the same stream lock.
        if let Ok(mut pending) = self.pending_closes.lock() {
            pending.push(handle);
        }
    }

    /// Best-effort flush of deferred `CloseHandle` requests when the stream is idle.
    pub fn flush_pending_closes(&self) {
        let Ok(mut pending) = self.pending_closes.lock() else {
            return;
        };
        if pending.is_empty() {
            return;
        }
        let closes = std::mem::take(&mut *pending);
        drop(pending);

        let Ok(mut guard) = self.stream.try_lock() else {
            if let Ok(mut pending) = self.pending_closes.lock() {
                pending.extend(closes);
            }
            return;
        };
        if !self.alive.lock().map(|alive| *alive).unwrap_or(false) {
            guard.take();
            return;
        }
        let Some(stream) = guard.as_mut() else {
            return;
        };
        for handle in closes {
            if exchange(stream, &Request::CloseHandle { handle }).is_err() {
                if let Ok(mut alive) = self.alive.lock() {
                    *alive = false;
                }
                if let Some(abort) = self.abort.as_ref() {
                    abort();
                }
                guard.take();
                break;
            }
        }
    }

    pub fn is_usable_cached(&self) -> bool {
        if !self.alive.lock().map(|alive| *alive).unwrap_or(false) {
            return false;
        }
        match self.stream.try_lock() {
            Ok(stream) => stream.is_some()
                && (self.idle_timeout.is_zero() || self.last_activity.lock()
                    .is_ok_and(|last| last.elapsed() < self.idle_timeout)),
            Err(std::sync::TryLockError::WouldBlock) => true,
            Err(std::sync::TryLockError::Poisoned(_)) => false,
        }
    }

    pub fn is_alive(&self) -> bool {
        let alive = self.alive.lock().map(|g| *g).unwrap_or(false);
        if !alive {
            return false;
        }
        let mut guard = match self.stream.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::WouldBlock) => return true,
            Err(std::sync::TryLockError::Poisoned(_)) => return false,
        };
        if guard.as_ref().is_none_or(|stream| !stream.is_peer_alive()) {
            if let Ok(mut alive) = self.alive.lock() {
                *alive = false;
            }
            guard.take();
            return false;
        }
        if !self.idle_timeout.is_zero()
            && let Ok(last) = self.last_activity.lock()
            && last.elapsed() >= self.idle_timeout
        {
            if let Ok(mut a) = self.alive.lock() {
                *a = false;
            }
            guard.take();
            return false;
        }
        true
    }

    pub fn idle_remaining(&self) -> Option<Duration> {
        if !self.is_alive() {
            return None;
        }
        if self.idle_timeout.is_zero() {
            return Some(Duration::ZERO);
        }
        if matches!(self.stream.try_lock(), Err(std::sync::TryLockError::WouldBlock)) {
            return Some(self.idle_timeout);
        }
        let last = self.last_activity.lock().ok()?;
        let elapsed = last.elapsed();
        let remaining = self.idle_timeout.saturating_sub(elapsed);
        (!remaining.is_zero()).then_some(remaining)
    }

    pub fn revoke(&self) {
        if let Ok(mut alive) = self.alive.lock() {
            *alive = false;
        }
        if let Some(abort) = self.abort.as_ref() {
            abort();
        }
        if let Ok(mut stream) = self.stream.try_lock() {
            stream.take();
        }
    }

    pub fn into_arc(self) -> Arc<Self> {
        Arc::new(self)
    }
}


fn exchange(stream: &mut Box<dyn ByteStream>, request: &Request) -> Result<Response, FsError> {
    write_frame(stream, &encode_request(request))
        .map_err(|error| FsError::Other(format!("Elevated IPC write failed: {error}")))?;
    let bytes = read_frame(stream)
        .map_err(|error| FsError::Other(format!("Elevated IPC read failed: {error}")))?;
    decode_response(&bytes)
        .map_err(|error| FsError::Other(format!("Elevated IPC decode failed: {error}")))
}
