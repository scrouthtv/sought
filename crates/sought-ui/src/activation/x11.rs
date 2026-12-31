use std::sync::atomic::{AtomicU64, Ordering};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    self, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

static STARTUP_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn format_startup_id(pid: u32, seq: u64, timestamp: u32) -> String {
    format!("sought-{pid}-{seq}_TIME{timestamp}")
}

/// Build a Freedesktop `DESKTOP_STARTUP_ID` string with an X11 server timestamp
/// (`_TIME<ts>`) so WMs with focus-stealing prevention allow raising the target app.
///
/// Must be called on a worker thread (opens a short-lived X11 connection).
pub fn build_desktop_startup_id(main_window: Option<u32>) -> Option<String> {
    let (conn, screen_num) = RustConnection::connect(None).ok()?;
    let timestamp = main_window
        .and_then(|win| read_user_time(&conn, win))
        .or_else(|| fetch_server_timestamp(&conn, screen_num))?;
    let seq = STARTUP_SEQ.fetch_add(1, Ordering::Relaxed);
    Some(format_startup_id(std::process::id(), seq, timestamp))
}

fn read_user_time(conn: &RustConnection, window: u32) -> Option<u32> {
    let atom = xproto::intern_atom(conn, false, b"_NET_WM_USER_TIME")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let reply = conn
        .get_property(false, window, atom, AtomEnum::CARDINAL, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let val = reply.value32()?.next()?;
    (val != 0).then_some(val)
}

fn fetch_server_timestamp(conn: &RustConnection, screen_num: usize) -> Option<u32> {
    let screen = conn.setup().roots.get(screen_num)?;
    let win = conn.generate_id().ok()?;
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        win,
        screen.root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .ok()?;
    let _ = conn.change_property(
        PropMode::APPEND,
        win,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        8,
        0,
        &[],
    );
    let _ = conn.flush();

    let mut ts = None;
    for _ in 0..8 {
        match conn.poll_for_event() {
            Ok(Some(Event::PropertyNotify(ev))) => {
                if ev.window == win && ev.time != 0 {
                    ts = Some(ev.time);
                    break;
                }
            }
            Ok(Some(_)) => continue,
            Ok(None) => match conn.wait_for_event() {
                Ok(Event::PropertyNotify(ev)) if ev.window == win && ev.time != 0 => {
                    ts = Some(ev.time);
                    break;
                }
                Ok(_) => continue,
                Err(_) => break,
            },
            Err(_) => break,
        }
    }

    let _ = conn.destroy_window(win);
    let _ = conn.flush();
    ts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_startup_id_includes_time_suffix() {
        assert_eq!(format_startup_id(42, 7, 12345), "sought-42-7_TIME12345");
    }
}
