use crate::protocol::{decode_response, encode_request, read_frame, write_frame, Request, Response};
use sought_fs::FsError;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub trait ByteStream: Read + Write + Send {
    /// Non-blocking liveness check for the underlying peer process/transport.
    fn is_peer_alive(&self) -> bool {
        true
    }

    /// Configure a read timeout so idle sessions can wake up and expire cleanly.
    fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

impl ByteStream for Box<dyn ByteStream> {
    fn is_peer_alive(&self) -> bool {
        (**self).is_peer_alive()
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

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        std::os::unix::net::UnixStream::set_read_timeout(self, timeout)
    }
}

/// Shared thread-safe RPC client connected to an elevated helper session.
pub struct IpcClient {
    stream: Mutex<Option<Box<dyn ByteStream>>>,
    last_activity: Mutex<Instant>,
    idle_timeout: Duration,
    alive: Mutex<bool>,
}

impl IpcClient {
    pub fn new(stream: Box<dyn ByteStream>, idle_timeout: Duration) -> Self {
        Self {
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
            write_frame(stream, &encode_request(req))
                .map_err(|error| FsError::Other(format!("Elevated IPC write failed: {error}")))?;
            let bytes = read_frame(stream)
                .map_err(|error| FsError::Other(format!("Elevated IPC read failed: {error}")))?;
            decode_response(&bytes)
                .map_err(|error| FsError::Other(format!("Elevated IPC decode failed: {error}")))
        })();
        if let Ok(mut last) = self.last_activity.lock() {
            *last = Instant::now();
        }
        if let Ok(mut alive) = self.alive.lock()
            && (!*alive || response.is_err() || matches!(response, Ok(Response::Bye)))
        {
            *alive = false;
            guard.take();
        }
        response
    }

    pub fn close_handle(self: &Arc<Self>, handle: u64) {
        let client = Arc::clone(self);
        match sought_fs::spawn_worker(sought_fs::WorkerLane::SlowIo, move || {
            let _ = client.call(&Request::CloseHandle { handle });
        }) {
            Ok(job) => job.detach(),
            // Closing the session also closes its handles if the cleanup queue is full.
            Err(_) => self.revoke(),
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
        Some(self.idle_timeout.saturating_sub(elapsed))
    }

    pub fn revoke(&self) {
        if let Ok(mut alive) = self.alive.lock() {
            *alive = false;
        }
        if let Ok(mut stream) = self.stream.try_lock() {
            stream.take();
        }
    }

    pub fn into_arc(self) -> Arc<Self> {
        Arc::new(self)
    }
}
