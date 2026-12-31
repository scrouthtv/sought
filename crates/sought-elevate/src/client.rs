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

impl ByteStream for std::fs::File {}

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
    stream: Mutex<Box<dyn ByteStream>>,
    last_activity: Mutex<Instant>,
    idle_timeout: Duration,
    alive: Mutex<bool>,
}

impl IpcClient {
    pub fn new(stream: Box<dyn ByteStream>, idle_timeout: Duration) -> Self {
        Self {
            stream: Mutex::new(stream),
            last_activity: Mutex::new(Instant::now()),
            idle_timeout,
            alive: Mutex::new(true),
        }
    }

    pub fn call(&self, req: &Request) -> Result<Response, FsError> {
        let mut guard = self
            .stream
            .lock()
            .map_err(|_| FsError::Other("Elevated IPC lock poisoned".into()))?;
        let payload = encode_request(req);
        if let Err(err) = write_frame(&mut *guard, &payload) {
            if let Ok(mut a) = self.alive.lock() {
                *a = false;
            }
            return Err(FsError::Other(format!("Elevated IPC write failed: {err}")));
        }
        let resp_bytes = match read_frame(&mut *guard) {
            Ok(b) => b,
            Err(err) => {
                if let Ok(mut a) = self.alive.lock() {
                    *a = false;
                }
                return Err(FsError::Other(format!("Elevated IPC read failed: {err}")));
            }
        };
        if let Ok(mut last) = self.last_activity.lock() {
            *last = Instant::now();
        }
        let resp = decode_response(&resp_bytes)
            .map_err(|err| FsError::Other(format!("Elevated IPC decode failed: {err}")))?;
        if matches!(resp, Response::Bye)
            && let Ok(mut a) = self.alive.lock()
        {
            *a = false;
        }
        Ok(resp)
    }

    pub fn is_alive(&self) -> bool {
        let alive = self.alive.lock().map(|g| *g).unwrap_or(false);
        if !alive {
            return false;
        }
        if let Ok(guard) = self.stream.try_lock()
            && !guard.is_peer_alive()
        {
            if let Ok(mut a) = self.alive.lock() {
                *a = false;
            }
            return false;
        }
        if !self.idle_timeout.is_zero()
            && let Ok(last) = self.last_activity.lock()
            && last.elapsed() >= self.idle_timeout
        {
            if let Ok(mut a) = self.alive.lock() {
                *a = false;
            }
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
        let last = self.last_activity.lock().ok()?;
        let elapsed = last.elapsed();
        Some(self.idle_timeout.saturating_sub(elapsed))
    }

    pub fn shutdown(&self) {
        let _ = self.call(&Request::Shutdown);
        if let Ok(mut a) = self.alive.lock() {
            *a = false;
        }
    }

    pub fn into_arc(self) -> Arc<Self> {
        Arc::new(self)
    }
}

impl Drop for IpcClient {
    fn drop(&mut self) {
        if self.idle_timeout.is_zero()
            && self.alive.lock().map(|g| *g).unwrap_or(false)
        {
            let _ = self.call(&Request::Shutdown);
            if let Ok(mut a) = self.alive.lock() {
                *a = false;
            }
        }
    }
}
