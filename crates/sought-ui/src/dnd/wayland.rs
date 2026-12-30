use super::{decode_uri_list, encode_uri_list, ExternalDragOutcome, ExternalInboundEvent};
use iced::futures::channel::{mpsc, oneshot};
use iced::Point;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::sync::Arc;
use std::thread;
use wayland_backend::client::ObjectId;
use wayland_backend::sys::client::Backend;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};

enum BridgeCommand {
    StartOutboundDrag {
        paths: Vec<PathBuf>,
        prefer_move: bool,
        outcome_tx: oneshot::Sender<ExternalDragOutcome>,
    },
    Shutdown,
}

/// Cloneable handle to the background Wayland DnD thread.
#[derive(Clone)]
pub struct WaylandDndBridge {
    cmd_tx: std_mpsc::Sender<BridgeCommand>,
    wake_fd: Arc<OwnedFd>,
}

impl WaylandDndBridge {
    /// Attach a secondary `wayland-client` `EventQueue` to an existing `wl_display` / `wl_surface`
    /// owned by `winit`, running its protocol loop on a dedicated background thread.
    pub fn attach(
        wl_display_ptr: *mut std::ffi::c_void,
        wl_surface_ptr: *mut std::ffi::c_void,
    ) -> Result<(Self, mpsc::UnboundedReceiver<ExternalInboundEvent>), String> {
        let display_addr = wl_display_ptr as usize;
        let surface_addr = wl_surface_ptr as usize;

        let (wake_r, wake_w) = create_pipe(true)?;
        let wake_w = Arc::new(wake_w);
        let (cmd_tx, cmd_rx) = std_mpsc::channel();
        let (inbound_tx, inbound_rx) = mpsc::unbounded();

        thread::Builder::new()
            .name("sought-wayland-dnd".to_string())
            .spawn(move || {
                let backend = unsafe { Backend::from_foreign_display(display_addr as *mut _) };
                let conn = Connection::from_backend(backend);

                let origin_surface_id =
                    unsafe { ObjectId::from_ptr(WlSurface::interface(), surface_addr as *mut _) };
                let origin_surface = match origin_surface_id {
                    Ok(id) => match WlSurface::from_id(&conn, id) {
                        Ok(s) => s,
                        Err(e) => {
                            eprintln!("Warning: Wayland DnD invalid wl_surface id: {e}");
                            return;
                        }
                    },
                    Err(e) => {
                        eprintln!("Warning: Wayland DnD invalid wl_surface ptr: {e}");
                        return;
                    }
                };

                let mut event_queue: EventQueue<WaylandState> = conn.new_event_queue();
                let qh = event_queue.handle();
                let _registry = conn.display().get_registry(&qh, ());

                let mut state = WaylandState {
                    origin_surface,
                    seat: None,
                    pointer: None,
                    data_device_manager: None,
                    data_device: None,
                    last_pointer_surface: None,
                    last_press_serial: None,
                    active_source: None,
                    inbound_tx,
                    offer_mimes: HashMap::new(),
                    current_offer: None,
                    last_motion_pos: None,
                };

                if let Err(e) = event_queue.roundtrip(&mut state) {
                    eprintln!("Warning: Wayland DnD registry roundtrip failed: {e}");
                    return;
                }
                // Second roundtrip to receive wl_seat capabilities and create wl_pointer / wl_data_device.
                state.ensure_bound(&qh);
                if let Err(e) = event_queue.roundtrip(&mut state) {
                    eprintln!("Warning: Wayland DnD seat roundtrip failed: {e}");
                    return;
                }

                run_loop(&conn, &mut event_queue, &mut state, &qh, wake_r, cmd_rx);
            })
            .map_err(|e| format!("Failed to spawn Wayland DnD thread: {e}"))?;

        Ok((Self { cmd_tx, wake_fd: wake_w }, inbound_rx))
    }

    pub fn start_outbound_drag(
        &self,
        paths: Vec<PathBuf>,
        prefer_move: bool,
        outcome_tx: oneshot::Sender<ExternalDragOutcome>,
    ) {
        let _ = self.cmd_tx.send(BridgeCommand::StartOutboundDrag {
            paths,
            prefer_move,
            outcome_tx,
        });
        wake_pipe(self.wake_fd.as_raw_fd());
    }
}

impl Drop for WaylandDndBridge {
    fn drop(&mut self) {
        // Only signal shutdown if we're the last clone.
        if Arc::strong_count(&self.wake_fd) == 1 {
            let _ = self.cmd_tx.send(BridgeCommand::Shutdown);
            wake_pipe(self.wake_fd.as_raw_fd());
        }
    }
}

struct ActiveSource {
    _source: WlDataSource,
    uri_list: String,
    plain_list: String,
    selected_action: DndAction,
    outcome_tx: Option<oneshot::Sender<ExternalDragOutcome>>,
}

struct WaylandState {
    origin_surface: WlSurface,
    seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    data_device_manager: Option<WlDataDeviceManager>,
    data_device: Option<WlDataDevice>,
    last_pointer_surface: Option<WlSurface>,
    last_press_serial: Option<u32>,
    active_source: Option<ActiveSource>,
    inbound_tx: mpsc::UnboundedSender<ExternalInboundEvent>,
    offer_mimes: HashMap<ObjectId, Vec<String>>,
    current_offer: Option<WlDataOffer>,
    last_motion_pos: Option<Point>,
}

impl WaylandState {
    fn ensure_bound(&mut self, qh: &QueueHandle<Self>) {
        if let (Some(seat), Some(mgr), None) =
            (&self.seat, &self.data_device_manager, &self.data_device)
        {
            self.data_device = Some(mgr.get_data_device(seat, qh, ()));
        }
    }

    fn finish_active_source(&mut self, outcome: ExternalDragOutcome) {
        if let Some(mut active) = self.active_source.take() {
            if let Some(tx) = active.outcome_tx.take() {
                let _ = tx.send(outcome);
            }
            active._source.destroy();
        }
    }

    fn start_outbound_drag(
        &mut self,
        qh: &QueueHandle<Self>,
        paths: Vec<PathBuf>,
        prefer_move: bool,
        outcome_tx: oneshot::Sender<ExternalDragOutcome>,
    ) {
        // Cancel any lingering previous source.
        self.finish_active_source(ExternalDragOutcome::Cancelled);

        let (Some(mgr), Some(dev)) = (&self.data_device_manager, &self.data_device) else {
            let _ = outcome_tx.send(ExternalDragOutcome::Unsupported(
                "Wayland data device unavailable".to_string(),
            ));
            return;
        };
        let Some(serial) = self.last_press_serial else {
            let _ = outcome_tx.send(ExternalDragOutcome::Unsupported(
                "No Wayland pointer press serial captured".to_string(),
            ));
            return;
        };

        let uri_list = encode_uri_list(&paths);
        let plain_list = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\n");

        let source = mgr.create_data_source(qh, ());
        source.offer("text/uri-list".to_string());
        source.offer("text/plain;charset=utf-8".to_string());
        source.offer("text/plain".to_string());

        if mgr.version() >= 3 {
            source.set_actions(DndAction::Copy | DndAction::Move);
        }

        let initial_action = if prefer_move {
            DndAction::Move
        } else {
            DndAction::Copy
        };

        let origin = self
            .last_pointer_surface
            .as_ref()
            .unwrap_or(&self.origin_surface);
        dev.start_drag(Some(&source), origin, None, serial);

        self.active_source = Some(ActiveSource {
            _source: source,
            uri_list,
            plain_list,
            selected_action: initial_action,
            outcome_tx: Some(outcome_tx),
        });
    }
}

fn run_loop(
    conn: &Connection,
    event_queue: &mut EventQueue<WaylandState>,
    state: &mut WaylandState,
    qh: &QueueHandle<WaylandState>,
    wake_r: OwnedFd,
    cmd_rx: std_mpsc::Receiver<BridgeCommand>,
) {
    let wayland_fd = conn.as_fd().as_raw_fd();
    let wake_fd = wake_r.as_raw_fd();

    loop {
        let _ = event_queue.dispatch_pending(state);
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

        let ret = unsafe { libc::poll(pfds.as_mut_ptr(), 2, -1) };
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
                    BridgeCommand::StartOutboundDrag {
                        paths,
                        prefer_move,
                        outcome_tx,
                    } => {
                        state.start_outbound_drag(qh, paths, prefer_move, outcome_tx);
                    }
                    BridgeCommand::Shutdown => {
                        state.finish_active_source(ExternalDragOutcome::Cancelled);
                        return;
                    }
                }
            }
        }
    }

    state.finish_active_source(ExternalDragOutcome::Cancelled);
}

impl Dispatch<WlRegistry, ()> for WaylandState {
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
                    let seat = registry.bind::<WlSeat, _, _>(name, version.min(5), qh, ());
                    state.seat = Some(seat);
                    state.ensure_bound(qh);
                }
                "wl_data_device_manager" if state.data_device_manager.is_none() => {
                    let mgr =
                        registry.bind::<WlDataDeviceManager, _, _>(name, version.min(3), qh, ());
                    state.data_device_manager = Some(mgr);
                    state.ensure_bound(qh);
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for WaylandState {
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

impl Dispatch<WlPointer, ()> for WaylandState {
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
                state.last_pointer_surface = Some(surface);
            }
            wl_pointer::Event::Button {
                serial,
                state: btn_state,
                ..
            } => {
                if matches!(btn_state, WEnum::Value(wl_pointer::ButtonState::Pressed)) {
                    state.last_press_serial = Some(serial);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDeviceManager, ()> for WaylandState {
    fn event(
        _: &mut Self,
        _: &WlDataDeviceManager,
        _: wayland_client::protocol::wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataSource, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                if let Some(active) = &state.active_source {
                    let payload = if mime_type == "text/uri-list" {
                        active.uri_list.as_bytes()
                    } else {
                        active.plain_list.as_bytes()
                    };
                    let mut file = std::fs::File::from(fd);
                    let _ = file.write_all(payload);
                    // `file` closes the fd on drop.
                }
            }
            wl_data_source::Event::Action { dnd_action } => {
                if let (Some(active), WEnum::Value(action)) = (&mut state.active_source, dnd_action)
                {
                    active.selected_action = action;
                }
            }
            wl_data_source::Event::DndDropPerformed => {
                // Wait for DndFinished (or Cancelled) to know the final negotiated action.
            }
            wl_data_source::Event::DndFinished => {
                let outcome = state
                    .active_source
                    .as_ref()
                    .map(|a| {
                        if a.selected_action == DndAction::Move {
                            ExternalDragOutcome::Moved
                        } else {
                            ExternalDragOutcome::Copied
                        }
                    })
                    .unwrap_or(ExternalDragOutcome::Cancelled);
                state.finish_active_source(outcome);
            }
            wl_data_source::Event::Cancelled => {
                state.finish_active_source(ExternalDragOutcome::Cancelled);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataOffer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                state
                    .offer_mimes
                    .entry(offer.id())
                    .or_default()
                    .push(mime_type);
            }
            wl_data_offer::Event::Action { dnd_action } => {
                if state
                    .current_offer
                    .as_ref()
                    .is_some_and(|o| o.id() == offer.id())
                    && let WEnum::Value(action) = dnd_action
                {
                    let _ = state.inbound_tx.unbounded_send(
                        ExternalInboundEvent::ActionChanged {
                            is_move: action == DndAction::Move,
                        },
                    );
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for WaylandState {
    wayland_client::event_created_child!(WaylandState, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);

    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.offer_mimes.insert(id.id(), Vec::new());
            }
            wl_data_device::Event::Selection { id: Some(offer) } => {
                // Clipboard selection offer (not DnD); clean up our tracking entry and release proxy.
                state.offer_mimes.remove(&offer.id());
                offer.destroy();
            }
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                if surface.id() != state.origin_surface.id() {
                    return;
                }
                let Some(offer) = id else { return };
                let has_uri_list = state
                    .offer_mimes
                    .get(&offer.id())
                    .is_some_and(|m| m.iter().any(|s| s == "text/uri-list"));

                if has_uri_list {
                    let is_self_drag = state.active_source.is_some();
                    offer.accept(serial, Some("text/uri-list".to_string()));
                    if offer.version() >= 3 {
                        offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
                    }
                    let pos = Point::new(x as f32, y as f32);
                    state.last_motion_pos = Some(pos);
                    let _ = state.inbound_tx.unbounded_send(ExternalInboundEvent::Hovered {
                        paths: Vec::new(),
                        pos: Some(pos),
                    });
                    // For external drags, do a best-effort non-blocking peek of filenames during
                    // hover so the floating badge can show "Copy xyz.txt" / "Copy N items" when
                    // the source app serves `text/uri-list` eagerly before Drop. Skip for
                    // self-drags because `Sought` already holds the exact source paths and label.
                    if !is_self_drag
                        && let Ok((read_fd, write_fd)) = create_pipe(false)
                    {
                        offer.receive("text/uri-list".to_string(), write_fd.as_fd());
                        drop(write_fd);
                        let inbound_tx = state.inbound_tx.clone();
                        let _ = thread::Builder::new()
                            .name("sought-wayland-hover-read".to_string())
                            .spawn(move || {
                                let mut file = std::fs::File::from(read_fd);
                                let mut buf = String::new();
                                let _ = file.read_to_string(&mut buf);
                                let peeked = decode_uri_list(&buf);
                                if !peeked.is_empty() {
                                    let _ = inbound_tx.unbounded_send(
                                        ExternalInboundEvent::PathsResolved { paths: peeked },
                                    );
                                }
                            });
                    }
                    state.current_offer = Some(offer);
                } else {
                    offer.accept(serial, None);
                    offer.destroy();
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if state.current_offer.is_some() {
                    let pos = Point::new(x as f32, y as f32);
                    state.last_motion_pos = Some(pos);
                    let _ = state
                        .inbound_tx
                        .unbounded_send(ExternalInboundEvent::Motion { pos });
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(offer) = state.current_offer.take() {
                    state.offer_mimes.remove(&offer.id());
                    offer.destroy();
                }
                state.last_motion_pos = None;
                let _ = state.inbound_tx.unbounded_send(ExternalInboundEvent::Left);
            }
            wl_data_device::Event::Drop => {
                let Some(offer) = state.current_offer.take() else {
                    return;
                };
                let pos = state.last_motion_pos.take();
                if state.active_source.is_some() {
                    // Self-drop: `Sought` already has the exact `source_fs` and `sources`, so
                    // avoid piping `text/uri-list` back to ourselves.
                    let _ = state.inbound_tx.unbounded_send(ExternalInboundEvent::Dropped {
                        paths: Vec::new(),
                        pos,
                    });
                } else if let Ok((read_fd, write_fd)) = create_pipe(false) {
                    offer.receive("text/uri-list".to_string(), write_fd.as_fd());
                    drop(write_fd);
                    let inbound_tx = state.inbound_tx.clone();
                    // Read the pipe off the event-loop thread so we don't stall Wayland dispatch.
                    let _ = thread::Builder::new()
                        .name("sought-wayland-drop-read".to_string())
                        .spawn(move || {
                            let mut file = std::fs::File::from(read_fd);
                            let mut buf = String::new();
                            let _ = file.read_to_string(&mut buf);
                            let dropped = decode_uri_list(&buf);
                            if !dropped.is_empty() {
                                let _ = inbound_tx.unbounded_send(ExternalInboundEvent::Dropped {
                                    paths: dropped,
                                    pos,
                                });
                            }
                        });
                }
                if offer.version() >= 3 {
                    offer.finish();
                }
                state.offer_mimes.remove(&offer.id());
                offer.destroy();
            }
            _ => {}
        }
    }
}

fn create_pipe(nonblocking: bool) -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0 as RawFd; 2];
    let flags = if nonblocking {
        libc::O_CLOEXEC | libc::O_NONBLOCK
    } else {
        libc::O_CLOEXEC
    };
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), flags) };
    if rc != 0 {
        return Err(format!(
            "pipe2 failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Ok((read_fd, write_fd))
}

fn wake_pipe(fd: RawFd) {
    let byte = [1u8; 1];
    unsafe {
        let _ = libc::write(fd, byte.as_ptr().cast(), 1);
    }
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
