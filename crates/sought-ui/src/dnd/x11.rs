use super::{encode_uri_list, ExternalDragOutcome, ExternalInboundEvent};
use iced::futures::channel::{mpsc, oneshot};
use iced::Point;
use std::path::PathBuf;
use std::thread;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    self, Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ConnectionExt, CreateWindowAux,
    EventMask, GrabMode, GrabStatus, KeyButMask, PropMode, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;

const XDND_VERSION: u32 = 5;

struct XdndAtoms {
    xdnd_aware: Atom,
    xdnd_proxy: Atom,
    xdnd_enter: Atom,
    xdnd_position: Atom,
    xdnd_status: Atom,
    xdnd_leave: Atom,
    xdnd_drop: Atom,
    xdnd_finished: Atom,
    xdnd_action_copy: Atom,
    xdnd_action_move: Atom,
    xdnd_selection: Atom,
    text_uri_list: Atom,
    text_plain: Atom,
}

impl XdndAtoms {
    fn intern(conn: &RustConnection) -> Result<Self, String> {
        let one = |name: &[u8]| -> Result<Atom, String> {
            xproto::intern_atom(conn, false, name)
                .map_err(|e| e.to_string())?
                .reply()
                .map(|r| r.atom)
                .map_err(|e| e.to_string())
        };
        Ok(Self {
            xdnd_aware: one(b"XdndAware")?,
            xdnd_proxy: one(b"XdndProxy")?,
            xdnd_enter: one(b"XdndEnter")?,
            xdnd_position: one(b"XdndPosition")?,
            xdnd_status: one(b"XdndStatus")?,
            xdnd_leave: one(b"XdndLeave")?,
            xdnd_drop: one(b"XdndDrop")?,
            xdnd_finished: one(b"XdndFinished")?,
            xdnd_action_copy: one(b"XdndActionCopy")?,
            xdnd_action_move: one(b"XdndActionMove")?,
            xdnd_selection: one(b"XdndSelection")?,
            text_uri_list: one(b"text/uri-list")?,
            text_plain: one(b"text/plain")?,
        })
    }
}

/// Run an outbound XDnD v5 source drag loop on a dedicated background thread
/// using its own `x11rb::RustConnection` so `winit`'s X11 event loop is never blocked.
/// When the pointer is over `source_window`, window-local coordinates are forwarded via
/// `inbound_tx` so in-app folder/tab/panel targeting works seamlessly during native-first drags.
pub fn start_outbound_drag(
    source_window: u32,
    paths: Vec<PathBuf>,
    prefer_move: bool,
    outcome_tx: oneshot::Sender<ExternalDragOutcome>,
    inbound_tx: Option<mpsc::UnboundedSender<ExternalInboundEvent>>,
) {
    let _ = thread::Builder::new()
        .name("sought-x11-xdnd".to_string())
        .spawn(move || {
            let outcome = match run_xdnd_source(source_window, paths, prefer_move, inbound_tx) {
                Ok(o) => o,
                Err(err) => ExternalDragOutcome::Unsupported(err),
            };
            let _ = outcome_tx.send(outcome);
        });
}

fn run_xdnd_source(
    source_window: u32,
    paths: Vec<PathBuf>,
    prefer_move: bool,
    inbound_tx: Option<mpsc::UnboundedSender<ExternalInboundEvent>>,
) -> Result<ExternalDragOutcome, String> {
    let (conn, screen_num) = RustConnection::connect(None).map_err(|e| e.to_string())?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    let atoms = XdndAtoms::intern(&conn)?;

    let uri_list = encode_uri_list(&paths);
    let plain_list = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");

    let helper_win = conn.generate_id().map_err(|e| e.to_string())?;
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        helper_win,
        root,
        -1,
        -1,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .map_err(|e| e.to_string())?;

    conn.set_selection_owner(helper_win, atoms.xdnd_selection, x11rb::CURRENT_TIME)
        .map_err(|e| e.to_string())?;

    let grab = conn
        .grab_pointer(
            false,
            root,
            EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
            x11rb::NONE,
            x11rb::NONE,
            x11rb::CURRENT_TIME,
        )
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;

    if grab.status != GrabStatus::SUCCESS {
        let _ = conn.destroy_window(helper_win);
        return Err("Failed to grab X11 pointer for XDnD".to_string());
    }

    let mut current_target: Option<u32> = None;
    let mut target_accepts = false;
    let mut accepted_action = if prefer_move {
        atoms.xdnd_action_move
    } else {
        atoms.xdnd_action_copy
    };
    let mut waiting_for_finish = false;
    let mut over_self = false;
    let mut last_is_move: Option<bool> = None;
    let mut outcome = ExternalDragOutcome::Cancelled;

    let types = [atoms.text_uri_list, atoms.text_plain];

    let _ = conn.flush();

    while let Ok(event) = conn.wait_for_event() {
        match event {
            Event::MotionNotify(ev) => {
                let is_move = ev.state.contains(KeyButMask::SHIFT);
                let action_atom = if is_move {
                    atoms.xdnd_action_move
                } else {
                    atoms.xdnd_action_copy
                };
                let target = find_xdnd_target(&conn, root, ev.root_x, ev.root_y, &atoms);
                if target == Some(source_window) {
                    if let Some(prev) = current_target.take() {
                        send_xdnd_leave(&conn, helper_win, prev, &atoms);
                        target_accepts = false;
                    }
                    if let Some(tx) = &inbound_tx {
                        let pos = translate_to_window(&conn, root, source_window, ev.root_x, ev.root_y);
                        if let Some(pos) = pos {
                            if !over_self {
                                let _ = tx.unbounded_send(ExternalInboundEvent::Hovered {
                                    paths: Vec::new(),
                                    pos: Some(pos),
                                });
                            } else {
                                let _ = tx.unbounded_send(ExternalInboundEvent::Motion { pos });
                            }
                        }
                        if last_is_move != Some(is_move) {
                            let _ = tx.unbounded_send(ExternalInboundEvent::ActionChanged { is_move });
                            last_is_move = Some(is_move);
                        }
                    }
                    over_self = true;
                    let _ = conn.flush();
                    continue;
                }

                if over_self {
                    over_self = false;
                    last_is_move = None;
                    if let Some(tx) = &inbound_tx {
                        let _ = tx.unbounded_send(ExternalInboundEvent::Left);
                    }
                }

                if target != current_target {
                    if let Some(prev) = current_target.take() {
                        send_xdnd_leave(&conn, helper_win, prev, &atoms);
                    }
                    target_accepts = false;
                    if let Some(new_t) = target {
                        send_xdnd_enter(&conn, helper_win, new_t, &atoms, &types);
                        current_target = Some(new_t);
                    }
                }
                if let Some(t) = current_target {
                    send_xdnd_position(
                        &conn,
                        helper_win,
                        t,
                        ev.root_x,
                        ev.root_y,
                        ev.time,
                        action_atom,
                        &atoms,
                    );
                }
                let _ = conn.flush();
            }
            Event::ButtonRelease(ev) => {
                let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
                if over_self {
                    if let Some(tx) = &inbound_tx {
                        let pos =
                            translate_to_window(&conn, root, source_window, ev.root_x, ev.root_y);
                        let _ = tx.unbounded_send(ExternalInboundEvent::Dropped {
                            paths: Vec::new(),
                            pos,
                        });
                    }
                    outcome = ExternalDragOutcome::Copied;
                    break;
                }
                if let Some(t) = current_target {
                    if target_accepts {
                        send_xdnd_drop(&conn, helper_win, t, ev.time, &atoms);
                        let _ = conn.flush();
                        waiting_for_finish = true;
                        continue;
                    } else {
                        send_xdnd_leave(&conn, helper_win, t, &atoms);
                        let _ = conn.flush();
                    }
                }
                break;
            }
            Event::ClientMessage(ev) => {
                let data = ev.data.as_data32();
                if ev.type_ == atoms.xdnd_status {
                    target_accepts = (data[1] & 1) != 0;
                    if data[4] != 0 {
                        accepted_action = data[4];
                    }
                } else if ev.type_ == atoms.xdnd_finished && waiting_for_finish {
                    let ok = (data[1] & 1) != 0;
                    if ok {
                        let used_action = if data[2] != 0 { data[2] } else { accepted_action };
                        outcome = if used_action == atoms.xdnd_action_move {
                            ExternalDragOutcome::Moved
                        } else {
                            ExternalDragOutcome::Copied
                        };
                    }
                    break;
                }
            }
            Event::SelectionRequest(ev) => {
                let prop = if ev.property == 0 {
                    ev.target
                } else {
                    ev.property
                };
                let bytes = if ev.target == atoms.text_uri_list {
                    Some(uri_list.as_bytes())
                } else if ev.target == atoms.text_plain {
                    Some(plain_list.as_bytes())
                } else {
                    None
                };
                let notify_prop = if let Some(payload) = bytes {
                    let _ = conn.change_property8(
                        PropMode::REPLACE,
                        ev.requestor,
                        prop,
                        ev.target,
                        payload,
                    );
                    prop
                } else {
                    0
                };
                let notify = xproto::SelectionNotifyEvent {
                    response_type: xproto::SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: ev.time,
                    requestor: ev.requestor,
                    selection: ev.selection,
                    target: ev.target,
                    property: notify_prop,
                };
                let _ = conn.send_event(false, ev.requestor, EventMask::NO_EVENT, notify);
                let _ = conn.flush();
            }
            _ => {}
        }
    }

    let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
    let _ = conn.destroy_window(helper_win);
    let _ = conn.flush();
    Ok(outcome)
}

fn translate_to_window(
    conn: &RustConnection,
    root: u32,
    window: u32,
    root_x: i16,
    root_y: i16,
) -> Option<Point> {
    let reply = conn
        .translate_coordinates(root, window, root_x, root_y)
        .ok()?
        .reply()
        .ok()?;
    Some(Point::new(reply.dst_x as f32, reply.dst_y as f32))
}

fn find_xdnd_target(
    conn: &RustConnection,
    root: u32,
    root_x: i16,
    root_y: i16,
    atoms: &XdndAtoms,
) -> Option<u32> {
    let mut current = root;
    for _ in 0..16 {
        let reply = conn.query_pointer(current).ok()?.reply().ok()?;
        let child = reply.child;
        if child == 0 {
            return None;
        }
        if let Some(proxy) = get_window_prop_u32(conn, child, atoms.xdnd_proxy, AtomEnum::WINDOW.into())
            && proxy != 0 {
                return Some(proxy);
            }
        if get_window_prop_u32(conn, child, atoms.xdnd_aware, AtomEnum::ATOM.into()).is_some() {
            return Some(child);
        }
        let _ = (root_x, root_y);
        current = child;
    }
    None
}

fn get_window_prop_u32(conn: &RustConnection, win: u32, prop: Atom, type_: Atom) -> Option<u32> {
    let reply = conn
        .get_property(false, win, prop, type_, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    reply.value32()?.next()
}

fn send_client_msg(conn: &RustConnection, target: u32, type_: Atom, data: [u32; 5]) {
    let ev = ClientMessageEvent {
        response_type: xproto::CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: target,
        type_,
        data: ClientMessageData::from(data),
    };
    let _ = conn.send_event(false, target, EventMask::NO_EVENT, ev);
}

fn send_xdnd_enter(
    conn: &RustConnection,
    source: u32,
    target: u32,
    atoms: &XdndAtoms,
    types: &[Atom],
) {
    let t0 = types.first().copied().unwrap_or(0);
    let t1 = types.get(1).copied().unwrap_or(0);
    let t2 = types.get(2).copied().unwrap_or(0);
    send_client_msg(
        conn,
        target,
        atoms.xdnd_enter,
        [source, XDND_VERSION << 24, t0, t1, t2],
    );
}

#[allow(clippy::too_many_arguments)]
fn send_xdnd_position(
    conn: &RustConnection,
    source: u32,
    target: u32,
    root_x: i16,
    root_y: i16,
    time: u32,
    action: Atom,
    atoms: &XdndAtoms,
) {
    let xy = ((root_x as u16 as u32) << 16) | (root_y as u16 as u32);
    send_client_msg(
        conn,
        target,
        atoms.xdnd_position,
        [source, 0, xy, time, action],
    );
}

fn send_xdnd_leave(conn: &RustConnection, source: u32, target: u32, atoms: &XdndAtoms) {
    send_client_msg(conn, target, atoms.xdnd_leave, [source, 0, 0, 0, 0]);
}

fn send_xdnd_drop(conn: &RustConnection, source: u32, target: u32, time: u32, atoms: &XdndAtoms) {
    send_client_msg(conn, target, atoms.xdnd_drop, [source, 0, time, 0, 0]);
}
