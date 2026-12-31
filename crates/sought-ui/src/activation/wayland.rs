use iced::futures::channel::oneshot;
use sought_apps::LaunchContext;
use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::mpsc as std_mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use wayland_backend::client::ObjectId;
use wayland_backend::sys::client::Backend;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{
    self, XdgActivationTokenV1,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

const TOKEN_TIMEOUT: Duration = Duration::from_millis(250);

enum BridgeCommand {
    RequestToken {
        reply_tx: oneshot::Sender<LaunchContext>,
    },
    Shutdown,
}

/// Cloneable handle to the background Wayland `xdg_activation_v1` thread.
#[derive(Clone)]
pub struct WaylandActivationBridge {
    cmd_tx: std_mpsc::Sender<BridgeCommand>,
    wake_fd: Arc<OwnedFd>,
}

impl WaylandActivationBridge {
    /// Attach a secondary `wayland-client` `EventQueue` to `winit`'s `wl_display`
    /// to track the latest input serial/surface and request `xdg_activation_v1` tokens.
    pub fn attach(wl_display_ptr: *mut std::ffi::c_void) -> Result<Self, String> {
        let display_addr = wl_display_ptr as usize;
        let (wake_r, wake_w) = create_pipe()?;
        let wake_w = Arc::new(wake_w);
        let (cmd_tx, cmd_rx) = std_mpsc::channel();

        thread::Builder::new()
            .name("sought-wayland-activation".to_string())
            .spawn(move || {
                let backend = unsafe { Backend::from_foreign_display(display_addr as *mut _) };
                let conn = Connection::from_backend(backend);

                let mut event_queue: EventQueue<ActivationState> = conn.new_event_queue();
                let qh = event_queue.handle();
                let _registry = conn.display().get_registry(&qh, ());

                let mut state = ActivationState {
                    seat: None,
                    keyboard: None,
                    pointer: None,
                    touch: None,
                    activation: None,
                    keyboard_surface: None,
                    pointer_surface: None,
                    last_input: None,
                    pending: HashMap::new(),
                };

                if let Err(e) = event_queue.roundtrip(&mut state) {
                    eprintln!("Warning: Wayland activation registry roundtrip failed: {e}");
                    return;
                }
                state.ensure_bound(&qh);
                if let Err(e) = event_queue.roundtrip(&mut state) {
                    eprintln!("Warning: Wayland activation seat roundtrip failed: {e}");
                    return;
                }

                run_loop(&conn, &mut event_queue, &mut state, &qh, wake_r, cmd_rx);
            })
            .map_err(|e| format!("Failed to spawn Wayland activation thread: {e}"))?;

        Ok(Self {
            cmd_tx,
            wake_fd: wake_w,
        })
    }

    /// Request a fresh single-use `xdg_activation_v1` token asynchronously.
    pub fn request_token(&self) -> oneshot::Receiver<LaunchContext> {
        let (tx, rx) = oneshot::channel();
        if self
            .cmd_tx
            .send(BridgeCommand::RequestToken { reply_tx: tx })
            .is_ok()
        {
            wake_pipe(self.wake_fd.as_raw_fd());
        }
        rx
    }
}

impl Drop for WaylandActivationBridge {
    fn drop(&mut self) {
        if Arc::strong_count(&self.wake_fd) == 1 {
            let _ = self.cmd_tx.send(BridgeCommand::Shutdown);
            wake_pipe(self.wake_fd.as_raw_fd());
        }
    }
}

struct PendingToken {
    token_obj: XdgActivationTokenV1,
    reply_tx: oneshot::Sender<LaunchContext>,
    deadline: Instant,
}

struct ActivationState {
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    touch: Option<WlTouch>,
    activation: Option<XdgActivationV1>,
    keyboard_surface: Option<WlSurface>,
    pointer_surface: Option<WlSurface>,
    last_input: Option<(u32, Option<WlSurface>)>,
    pending: HashMap<ObjectId, PendingToken>,
}

impl ActivationState {
    fn ensure_bound(&mut self, _qh: &QueueHandle<Self>) {}

    fn request_token(
        &mut self,
        qh: &QueueHandle<Self>,
        reply_tx: oneshot::Sender<LaunchContext>,
    ) {
        let Some(activation) = self.activation.as_ref() else {
            let _ = reply_tx.send(LaunchContext::default());
            return;
        };

        let token_obj = activation.get_activation_token(qh, ());
        if let Some((serial, surface)) = &self.last_input
            && let Some(seat) = &self.seat
        {
            token_obj.set_serial(*serial, seat);
            if let Some(surface) = surface {
                token_obj.set_surface(surface);
            }
        }
        token_obj.commit();

        let id = token_obj.id();
        self.pending.insert(
            id,
            PendingToken {
                token_obj,
                reply_tx,
                deadline: Instant::now() + TOKEN_TIMEOUT,
            },
        );
    }

    fn expire_pending(&mut self) {
        let now = Instant::now();
        let expired: Vec<ObjectId> = self
            .pending
            .iter()
            .filter(|(_, p)| p.deadline <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            if let Some(pending) = self.pending.remove(&id) {
                pending.token_obj.destroy();
                let _ = pending.reply_tx.send(LaunchContext::default());
            }
        }
    }

    fn next_timeout_ms(&self) -> i32 {
        let now = Instant::now();
        self.pending
            .values()
            .map(|p| p.deadline.saturating_duration_since(now))
            .min()
            .map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as i32)
    }

    fn cancel_all(&mut self) {
        for (_, pending) in self.pending.drain() {
            pending.token_obj.destroy();
            let _ = pending.reply_tx.send(LaunchContext::default());
        }
    }
}

fn run_loop(
    conn: &Connection,
    event_queue: &mut EventQueue<ActivationState>,
    state: &mut ActivationState,
    qh: &QueueHandle<ActivationState>,
    wake_r: OwnedFd,
    cmd_rx: std_mpsc::Receiver<BridgeCommand>,
) {
    let wayland_fd = conn.as_fd().as_raw_fd();
    let wake_fd = wake_r.as_raw_fd();

    loop {
        let _ = event_queue.dispatch_pending(state);
        state.expire_pending();
        let _ = conn.flush();

        let read_guard = match event_queue.prepare_read() {
            Some(g) => g,
            None => {
                let _ = event_queue.dispatch_pending(state);
                continue;
            }
        };

        let mut pfds = [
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

        let timeout_ms = state.next_timeout_ms();
        let ret = unsafe { libc::poll(pfds.as_mut_ptr(), 2, timeout_ms) };
        if ret < 0 {
            drop(read_guard);
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }

        if (pfds[0].revents & libc::POLLIN) != 0 {
            if read_guard.read().is_err() {
                break;
            }
        } else {
            drop(read_guard);
        }

        if (pfds[1].revents & libc::POLLIN) != 0 {
            drain_pipe(wake_fd);
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    BridgeCommand::RequestToken { reply_tx } => {
                        state.request_token(qh, reply_tx);
                    }
                    BridgeCommand::Shutdown => {
                        state.cancel_all();
                        return;
                    }
                }
            }
        }
    }

    state.cancel_all();
}

impl Dispatch<WlRegistry, ()> for ActivationState {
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
                "xdg_activation_v1" if state.activation.is_none() => {
                    state.activation =
                        Some(registry.bind::<XdgActivationV1, _, _>(name, 1, qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for ActivationState {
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
        {
            if caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Touch) && state.touch.is_none() {
                state.touch = Some(seat.get_touch(qh, ()));
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for ActivationState {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => {
                state.keyboard_surface = Some(surface);
            }
            wl_keyboard::Event::Leave { .. } => {
                state.keyboard_surface = None;
            }
            wl_keyboard::Event::Key {
                serial,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                state.last_input = Some((serial, state.keyboard_surface.clone()));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for ActivationState {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { surface, .. } => {
                state.pointer_surface = Some(surface);
            }
            wl_pointer::Event::Leave { .. } => {
                state.pointer_surface = None;
            }
            wl_pointer::Event::Button {
                serial,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => {
                state.last_input = Some((serial, state.pointer_surface.clone()));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlTouch, ()> for ActivationState {
    fn event(
        state: &mut Self,
        _: &WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_touch::Event::Down {
            serial, surface, ..
        } = event
        {
            state.last_input = Some((serial, Some(surface)));
        }
    }
}

impl Dispatch<XdgActivationV1, ()> for ActivationState {
    fn event(
        _: &mut Self,
        _: &XdgActivationV1,
        _: wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for ActivationState {
    fn event(
        state: &mut Self,
        proxy: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event
            && let Some(pending) = state.pending.remove(&proxy.id())
        {
            pending.token_obj.destroy();
            let _ = pending.reply_tx.send(LaunchContext {
                activation_token: (!token.is_empty()).then_some(token),
                ..LaunchContext::default()
            });
        }
    }
}

fn create_pipe() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0 as RawFd; 2];
    let ret = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if ret != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    unsafe { Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
}

fn wake_pipe(fd: RawFd) {
    let byte = 1u8;
    let _ = unsafe { libc::write(fd, (&byte as *const u8).cast(), 1) };
}

fn drain_pipe(fd: RawFd) {
    let mut buf = [0u8; 64];
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
    }
}
