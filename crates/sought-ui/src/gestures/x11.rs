use super::{delta_scale, PinchZoomEvent};
use iced::futures::channel::mpsc;
use iced::window;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _, EventMask, XIEventMask};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// Background X11 XInput 2.4 bridge listening for `XI_GesturePinch*` events on registered windows.
#[derive(Clone)]
pub struct X11GestureBridge {
    windows: Arc<Mutex<HashMap<u32, window::Id>>>,
    cmd_tx: std::sync::mpsc::Sender<(u32, bool)>,
}

impl X11GestureBridge {
    pub fn attach(
        window_id: window::Id,
        xwindow: u32,
    ) -> Result<(Self, mpsc::UnboundedReceiver<PinchZoomEvent>), String> {
        let (conn, _screen_num) = RustConnection::connect(None)
            .map_err(|e| format!("X11 connect failed: {e}"))?;
        let ver = conn
            .xinput_xi_query_version(2, 4)
            .map_err(|e| format!("XIQueryVersion request failed: {e}"))?
            .reply()
            .map_err(|e| format!("XIQueryVersion reply failed: {e}"))?;
        if (ver.major_version, ver.minor_version) < (2, 4) {
            return Err(format!(
                "XInput {}.{} < 2.4 (gesture pinch unsupported)",
                ver.major_version, ver.minor_version
            ));
        }

        let windows = Arc::new(Mutex::new(HashMap::new()));
        windows.lock().unwrap().insert(xwindow, window_id);
        let windows_thread = Arc::clone(&windows);
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<(u32, bool)>();
        let (event_tx, event_rx) = mpsc::unbounded();

        select_pinch_events(&conn, xwindow, true)?;
        let _ = conn.flush();

        thread::Builder::new()
            .name("sought-x11-gestures".to_string())
            .spawn(move || {
                let mut last_scales: HashMap<u32, f64> = HashMap::new();
                loop {
                    while let Ok((xwin, enable)) = cmd_rx.try_recv() {
                        let _ = select_pinch_events(&conn, xwin, enable);
                        let _ = conn.flush();
                    }
                    let event = match conn.poll_for_event() {
                        Ok(Some(ev)) => ev,
                        Ok(None) => {
                            thread::sleep(std::time::Duration::from_millis(8));
                            continue;
                        }
                        Err(_) => break,
                    };
                    match event {
                        Event::XinputGesturePinchBegin(ev) => {
                            last_scales.insert(ev.event, 1.0);
                        }
                        Event::XinputGesturePinchUpdate(ev) => {
                            let scale = ev.scale as f64 / 65536.0;
                            let prev = last_scales.get(&ev.event).copied().unwrap_or(1.0);
                            if let Some(factor) = delta_scale(prev, scale) {
                                last_scales.insert(ev.event, scale);
                                if let Ok(map) = windows_thread.lock()
                                    && let Some(&win_id) = map.get(&ev.event)
                                {
                                    let _ = event_tx.unbounded_send(PinchZoomEvent {
                                        window_id: win_id,
                                        factor,
                                    });
                                }
                            }
                        }
                        Event::XinputGesturePinchEnd(ev) => {
                            last_scales.remove(&ev.event);
                        }
                        _ => {}
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn X11 gesture thread: {e}"))?;

        Ok((Self { windows, cmd_tx }, event_rx))
    }

    pub fn register_window(&self, window_id: window::Id, xwindow: u32) {
        if let Ok(mut map) = self.windows.lock() {
            map.insert(xwindow, window_id);
        }
        let _ = self.cmd_tx.send((xwindow, true));
    }

    pub fn unregister_window(&self, window_id: window::Id) {
        let mut removed = Vec::new();
        if let Ok(mut map) = self.windows.lock() {
            map.retain(|&xwin, &mut w| {
                if w == window_id {
                    removed.push(xwin);
                    false
                } else {
                    true
                }
            });
        }
        for xwin in removed {
            let _ = self.cmd_tx.send((xwin, false));
        }
    }
}

fn select_pinch_events(conn: &RustConnection, xwindow: u32, enable: bool) -> Result<(), String> {
    let mask = if enable {
        XIEventMask::from(
            (1u32 << xinput::GESTURE_PINCH_BEGIN_EVENT)
                | (1u32 << xinput::GESTURE_PINCH_UPDATE_EVENT)
                | (1u32 << xinput::GESTURE_PINCH_END_EVENT),
        )
    } else {
        XIEventMask::from(0u32)
    };
    let events = [EventMask {
        deviceid: xinput::Device::ALL_MASTER.into(),
        mask: vec![mask],
    }];
    conn.xinput_xi_select_events(xwindow, &events)
        .map_err(|e| format!("XISelectEvents failed: {e}"))?;
    Ok(())
}
