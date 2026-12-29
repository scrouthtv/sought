use super::{delta_scale, PinchZoomEvent};
use iced::futures::channel::mpsc;
use iced::window;
use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::mpsc as std_mpsc;
use std::sync::Arc;
use std::thread;
use wayland_backend::client::ObjectId;
use wayland_backend::sys::client::Backend;
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{
    self, ZwpPointerGesturePinchV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::{
    self, ZwpPointerGesturesV1,
};

enum BridgeCommand {
    RegisterSurface {
        window_id: window::Id,
        surface_addr: usize,
    },
    UnregisterWindow(window::Id),
}

/// Background Wayland bridge binding `zwp_pointer_gesture_pinch_v1` on a secondary
/// `EventQueue` attached to `winit`'s `wl_display`.
#[derive(Clone)]
pub struct WaylandGestureBridge {
    cmd_tx: std_mpsc::Sender<BridgeCommand>,
    wake_fd: Arc<OwnedFd>,
}

impl WaylandGestureBridge {
    pub fn attach(
        wl_display_ptr: *mut std::ffi::c_void,
        window_id: window::Id,
        wl_surface_ptr: *mut std::ffi::c_void,
    ) -> Result<(Self, mpsc::UnboundedReceiver<PinchZoomEvent>), String> {
        let display_addr = wl_display_ptr as usize;
        let surface_addr = wl_surface_ptr as usize;

        let (wake_r, wake_w) = create_pipe()?;
        let wake_w = Arc::new(wake_w);
        let (cmd_tx, cmd_rx) = std_mpsc::channel();
        let (event_tx, event_rx) = mpsc::unbounded();

        thread::Builder::new()
            .name("sought-wayland-gestures".to_string())
            .spawn(move || {
                let backend = unsafe { Backend::from_foreign_display(display_addr as *mut _) };
                let conn = Connection::from_backend(backend);

                let mut event_queue: EventQueue<WaylandGestureState> = conn.new_event_queue();
                let qh = event_queue.handle();
                let _registry = conn.display().get_registry(&qh, ());

                let mut state = WaylandGestureState {
                    seat: None,
                    pointer: None,
                    gestures: None,
                    pinch: None,
                    surfaces: HashMap::new(),
                    active_window: None,
                    last_scale: 1.0,
                    event_tx,
                };

                state.register_raw_surface(&conn, window_id, surface_addr);

                if let Err(e) = event_queue.roundtrip(&mut state) {
                    eprintln!("Warning: Wayland gestures registry roundtrip failed: {e}");
                    return;
                }
                state.ensure_bound(&qh);
                if let Err(e) = event_queue.roundtrip(&mut state) {
                    eprintln!("Warning: Wayland gestures bind roundtrip failed: {e}");
                    return;
                }
                state.ensure_bound(&qh);
                if state.pinch.is_none() {
                    return;
                }

                run_loop(&conn, &mut event_queue, &mut state, wake_r, cmd_rx);
            })
            .map_err(|e| format!("Failed to spawn Wayland gesture thread: {e}"))?;

        Ok((Self { cmd_tx, wake_fd: wake_w }, event_rx))
    }

    pub fn register_surface(&self, window_id: window::Id, wl_surface_ptr: *mut std::ffi::c_void) {
        let _ = self.cmd_tx.send(BridgeCommand::RegisterSurface {
            window_id,
            surface_addr: wl_surface_ptr as usize,
        });
        wake_pipe(self.wake_fd.as_raw_fd());
    }

    pub fn unregister_window(&self, window_id: window::Id) {
        let _ = self.cmd_tx.send(BridgeCommand::UnregisterWindow(window_id));
        wake_pipe(self.wake_fd.as_raw_fd());
    }
}

struct WaylandGestureState {
    seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    gestures: Option<ZwpPointerGesturesV1>,
    pinch: Option<ZwpPointerGesturePinchV1>,
    surfaces: HashMap<ObjectId, window::Id>,
    active_window: Option<window::Id>,
    last_scale: f64,
    event_tx: mpsc::UnboundedSender<PinchZoomEvent>,
}

impl WaylandGestureState {
    fn register_raw_surface(
        &mut self,
        conn: &Connection,
        window_id: window::Id,
        surface_addr: usize,
    ) {
        let Ok(id) = (unsafe { ObjectId::from_ptr(WlSurface::interface(), surface_addr as *mut _) })
        else {
            return;
        };
        if WlSurface::from_id(conn, id.clone()).is_ok() {
            self.surfaces.insert(id, window_id);
        }
    }

    fn ensure_bound(&mut self, qh: &QueueHandle<Self>) {
        if let (Some(gestures), Some(pointer), None) = (&self.gestures, &self.pointer, &self.pinch)
        {
            self.pinch = Some(gestures.get_pinch_gesture(pointer, qh, ()));
        }
    }
}

fn run_loop(
    conn: &Connection,
    event_queue: &mut EventQueue<WaylandGestureState>,
    state: &mut WaylandGestureState,
    wake_r: OwnedFd,
    cmd_rx: std_mpsc::Receiver<BridgeCommand>,
) {
    let wayland_fd = conn.as_fd().as_raw_fd();
    let wake_fd = wake_r.as_raw_fd();

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                BridgeCommand::RegisterSurface {
                    window_id,
                    surface_addr,
                } => state.register_raw_surface(conn, window_id, surface_addr),
                BridgeCommand::UnregisterWindow(window_id) => {
                    state.surfaces.retain(|_, w| *w != window_id);
                    if state.active_window == Some(window_id) {
                        state.active_window = None;
                        state.last_scale = 1.0;
                    }
                }
            }
        }

        let _ = event_queue.dispatch_pending(state);
        if conn.flush().is_err() {
            break;
        }

        let Some(guard) = event_queue.prepare_read() else {
            continue;
        };

        let mut fds = [
            libc::pollfd {
                fd: wayland_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];

        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if ready < 0 {
            drop(guard);
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }

        if fds[0].revents & libc::POLLIN != 0 {
            if guard.read().is_err() {
                break;
            }
        } else {
            drop(guard);
        }

        if fds[1].revents & libc::POLLIN != 0 {
            drain_pipe(wake_fd);
        }
    }
}

impl Dispatch<WlRegistry, ()> for WaylandGestureState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind::<WlSeat, _, _>(name, version.min(5), qh, ()));
                }
                "zwp_pointer_gestures_v1" if state.gestures.is_none() => {
                    state.gestures = Some(registry.bind::<ZwpPointerGesturesV1, _, _>(
                        name,
                        version.min(3),
                        qh,
                        (),
                    ));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for WaylandGestureState {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
            && caps.contains(wl_seat::Capability::Pointer)
            && state.pointer.is_none()
        {
            state.pointer = Some(seat.get_pointer(qh, ()));
        }
    }
}

impl Dispatch<WlPointer, ()> for WaylandGestureState {
    fn event(
        _: &mut Self,
        _: &WlPointer,
        _: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpPointerGesturesV1, ()> for WaylandGestureState {
    fn event(
        _: &mut Self,
        _: &ZwpPointerGesturesV1,
        _: zwp_pointer_gestures_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for WaylandGestureState {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { surface, .. } => {
                state.active_window = state.surfaces.get(&surface.id()).copied();
                state.last_scale = 1.0;
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                if let Some(window_id) = state.active_window
                    && let Some(factor) = delta_scale(state.last_scale, scale)
                {
                    state.last_scale = scale;
                    let _ = state
                        .event_tx
                        .unbounded_send(PinchZoomEvent { window_id, factor });
                }
            }
            zwp_pointer_gesture_pinch_v1::Event::End { .. } => {
                state.active_window = None;
                state.last_scale = 1.0;
            }
            _ => {}
        }
    }
}

fn create_pipe() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0 as libc::c_int; 2];
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if rc != 0 {
        return Err(format!("pipe2 failed: {}", std::io::Error::last_os_error()));
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

fn wake_pipe(fd: RawFd) {
    let b: u8 = 1;
    let _ = unsafe { libc::write(fd, &b as *const u8 as *const _, 1) };
}

fn drain_pipe(fd: RawFd) {
    let mut buf = [0u8; 64];
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut _, buf.len()) };
        if n <= 0 {
            break;
        }
    }
}
