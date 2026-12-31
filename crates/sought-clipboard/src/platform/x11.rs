use crate::image_conv;
use crate::uri::{
    decode_gnome_copied_files, decode_uri_list, encode_gnome_copied_files, encode_uri_list,
};
use crate::{ClipboardContent, ClipboardData, ClipboardDataKind, ClipboardFiles, FileTransferKind};
use image::ImageFormat;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, PropertyNotifyEvent,
    SelectionNotifyEvent, SelectionRequestEvent, WindowClass, SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;
use x11rb::COPY_DEPTH_FROM_PARENT;

const READ_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone)]
enum OwnedPayload {
    Files {
        paths: Vec<PathBuf>,
        kind: FileTransferKind,
    },
    Text(String),
    ImagePng(Vec<u8>),
}

struct OwnerState {
    generation: u64,
    payload: Option<OwnedPayload>,
}

/// X11 clipboard backend backed by an `x11rb` owner thread for pull-based selection serving.
pub struct X11Clipboard {
    owner: Arc<Mutex<OwnerState>>,
}

impl X11Clipboard {
    pub fn new() -> Self {
        Self {
            owner: Arc::new(Mutex::new(OwnerState {
                generation: 0,
                payload: None,
            })),
        }
    }

    pub fn set_files(&self, paths: &[PathBuf], kind: FileTransferKind) -> Result<(), String> {
        let payload = OwnedPayload::Files {
            paths: paths.to_vec(),
            kind,
        };
        self.spawn_owner(payload)
    }

    pub fn set_text(&self, text: &str) -> Result<(), String> {
        self.spawn_owner(OwnedPayload::Text(text.to_string()))
    }

    pub fn set_image_png(&self, png_bytes: &[u8]) -> Result<(), String> {
        self.spawn_owner(OwnedPayload::ImagePng(png_bytes.to_vec()))
    }

    pub fn clear(&self) -> Result<(), String> {
        let generation = {
            let mut guard = self.owner.lock().unwrap();
            guard.generation = guard.generation.wrapping_add(1);
            guard.payload = None;
            guard.generation
        };
        let _ = generation;
        if let Ok((conn, _)) = RustConnection::connect(None)
            && let Ok(clipboard) = intern(&conn, "CLIPBOARD")
        {
            let _ = conn.set_selection_owner(x11rb::NONE, clipboard, x11rb::CURRENT_TIME);
            let _ = conn.flush();
        }
        Ok(())
    }

    pub fn read(&self) -> Result<ClipboardContent, String> {
        let (conn, screen_num) =
            RustConnection::connect(None).map_err(|e| format!("X11 connect failed: {e}"))?;
        let screen = &conn.setup().roots[screen_num];
        let win = conn
            .generate_id()
            .map_err(|e| format!("X11 generate_id failed: {e}"))?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            win,
            screen.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .map_err(|e| format!("X11 create_window failed: {e}"))?;
        conn.flush()
            .map_err(|e| format!("X11 flush failed: {e}"))?;

        let result = read_from_x11(&conn, win);
        let _ = conn.destroy_window(win);
        let _ = conn.flush();
        result
    }

    fn spawn_owner(&self, payload: OwnedPayload) -> Result<(), String> {
        let generation = {
            let mut guard = self.owner.lock().unwrap();
            guard.generation = guard.generation.wrapping_add(1);
            guard.payload = Some(payload.clone());
            guard.generation
        };
        let owner = Arc::clone(&self.owner);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();

        thread::Builder::new()
            .name("sought-x11-clipboard".to_string())
            .spawn(move || {
                if let Err(err) = run_owner_loop(owner, generation, payload, ready_tx) {
                    eprintln!("Warning: X11 clipboard owner stopped: {err}");
                }
            })
            .map_err(|e| format!("Failed to spawn X11 clipboard thread: {e}"))?;

        ready_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| "Timed out initializing X11 clipboard owner".to_string())?
    }
}

fn intern(conn: &RustConnection, name: &str) -> Result<Atom, String> {
    conn.intern_atom(false, name.as_bytes())
        .map_err(|e| format!("X11 intern_atom({name}) failed: {e}"))?
        .reply()
        .map(|r| r.atom)
        .map_err(|e| format!("X11 intern_atom({name}) reply failed: {e}"))
}

fn run_owner_loop(
    owner: Arc<Mutex<OwnerState>>,
    generation: u64,
    payload: OwnedPayload,
    ready_tx: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let (conn, screen_num) = match RustConnection::connect(None) {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("X11 connect failed: {e}");
            let _ = ready_tx.send(Err(msg.clone()));
            return Err(msg);
        }
    };
    let screen = &conn.setup().roots[screen_num];
    let win = conn
        .generate_id()
        .map_err(|e| format!("X11 generate_id failed: {e}"))?;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        screen.root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        screen.root_visual,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .map_err(|e| format!("X11 create_window failed: {e}"))?;

    let clipboard = intern(&conn, "CLIPBOARD")?;
    let targets = intern(&conn, "TARGETS")?;
    let utf8_string = intern(&conn, "UTF8_STRING")?;
    let text_plain_utf8 = intern(&conn, "text/plain;charset=utf-8")?;
    let text_plain = intern(&conn, "text/plain")?;
    let uri_list = intern(&conn, "text/uri-list")?;
    let gnome_copied = intern(&conn, "x-special/gnome-copied-files")?;
    let kde_cut = intern(&conn, "application/x-kde-cutselection")?;
    let image_png = intern(&conn, "image/png")?;

    conn.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME)
        .map_err(|e| format!("X11 set_selection_owner failed: {e}"))?;
    conn.flush()
        .map_err(|e| format!("X11 flush failed: {e}"))?;
    let _ = ready_tx.send(Ok(()));

    loop {
        if owner.lock().unwrap().generation != generation {
            break;
        }
        let event = match conn.wait_for_event() {
            Ok(ev) => ev,
            Err(_) => break,
        };
        if owner.lock().unwrap().generation != generation {
            break;
        }
        match event {
            Event::SelectionClear(ev) if ev.selection == clipboard => break,
            Event::SelectionRequest(req) if req.selection == clipboard => {
                serve_request(
                    &conn,
                    &req,
                    &payload,
                    targets,
                    utf8_string,
                    text_plain_utf8,
                    text_plain,
                    uri_list,
                    gnome_copied,
                    kde_cut,
                    image_png,
                );
                let _ = conn.flush();
            }
            _ => {}
        }
    }

    let _ = conn.destroy_window(win);
    let _ = conn.flush();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn offered_targets(
    payload: &OwnedPayload,
    targets: Atom,
    utf8_string: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    uri_list: Atom,
    gnome_copied: Atom,
    kde_cut: Atom,
    image_png: Atom,
) -> Vec<Atom> {
    match payload {
        OwnedPayload::Files { .. } => vec![
            targets,
            utf8_string,
            text_plain_utf8,
            text_plain,
            uri_list,
            gnome_copied,
            kde_cut,
        ],
        OwnedPayload::Text(_) => vec![targets, utf8_string, text_plain_utf8, text_plain],
        OwnedPayload::ImagePng(_) => vec![targets, image_png],
    }
}

#[allow(clippy::too_many_arguments)]
fn serve_request(
    conn: &RustConnection,
    req: &SelectionRequestEvent,
    payload: &OwnedPayload,
    targets: Atom,
    utf8_string: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    uri_list: Atom,
    gnome_copied: Atom,
    kde_cut: Atom,
    image_png: Atom,
) {
    let prop = if req.property == x11rb::NONE {
        req.target
    } else {
        req.property
    };

    let mut fulfilled = false;
    if req.target == targets {
        let offered = offered_targets(
            payload,
            targets,
            utf8_string,
            text_plain_utf8,
            text_plain,
            uri_list,
            gnome_copied,
            kde_cut,
            image_png,
        );
        if conn
            .change_property32(PropMode::REPLACE, req.requestor, prop, AtomEnum::ATOM, &offered)
            .is_ok()
        {
            fulfilled = true;
        }
    } else {
        let data: Option<(Atom, Vec<u8>)> = match payload {
            OwnedPayload::Files { paths, kind } => {
                if req.target == uri_list {
                    Some((uri_list, encode_uri_list(paths).into_bytes()))
                } else if req.target == gnome_copied {
                    Some((
                        gnome_copied,
                        encode_gnome_copied_files(paths, *kind).into_bytes(),
                    ))
                } else if req.target == kde_cut {
                    let flag = if *kind == FileTransferKind::Cut {
                        b"1"
                    } else {
                        b"0"
                    };
                    Some((kde_cut, flag.to_vec()))
                } else if req.target == utf8_string
                    || req.target == text_plain_utf8
                    || req.target == text_plain
                {
                    let text = paths
                        .iter()
                        .map(|p| p.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("\n");
                    Some((req.target, text.into_bytes()))
                } else {
                    None
                }
            }
            OwnedPayload::Text(text) => {
                if req.target == utf8_string
                    || req.target == text_plain_utf8
                    || req.target == text_plain
                {
                    Some((req.target, text.as_bytes().to_vec()))
                } else {
                    None
                }
            }
            OwnedPayload::ImagePng(bytes) => {
                if req.target == image_png {
                    Some((req.target, bytes.clone()))
                } else {
                    None
                }
            }
        };

        if let Some((ty, bytes)) = data
            && conn
                .change_property8(PropMode::REPLACE, req.requestor, prop, ty, &bytes)
                .is_ok()
        {
            fulfilled = true;
        }
    }

    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: req.time,
        requestor: req.requestor,
        selection: req.selection,
        target: req.target,
        property: if fulfilled { prop } else { x11rb::NONE },
    };
    let _ = conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify);
}

fn read_from_x11(conn: &RustConnection, win: u32) -> Result<ClipboardContent, String> {
    let clipboard = intern(conn, "CLIPBOARD")?;
    let prop = intern(conn, "SOUGHT_CLIP_READ")?;
    let targets_atom = intern(conn, "TARGETS")?;
    let incr_atom = intern(conn, "INCR")?;

    let targets_bytes = match request_selection(conn, win, clipboard, targets_atom, prop, incr_atom)?
    {
        Some(b) => b,
        None => return Ok(ClipboardContent::Empty),
    };
    let offered: Vec<Atom> = targets_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_ne_bytes(*c))
        .collect();

    let has = |atom: Atom| offered.contains(&atom);

    // 1. Files (GNOME, URI list + optional KDE cut atom)
    let gnome_atom = intern(conn, "x-special/gnome-copied-files")?;
    if has(gnome_atom)
        && let Some(bytes) = request_selection(conn, win, clipboard, gnome_atom, prop, incr_atom)?
        && let Ok(raw) = String::from_utf8(bytes)
        && let Some((kind, paths)) = decode_gnome_copied_files(&raw)
    {
        return Ok(ClipboardContent::Files(ClipboardFiles { kind, paths }));
    }

    let uri_atom = intern(conn, "text/uri-list")?;
    if has(uri_atom)
        && let Some(bytes) = request_selection(conn, win, clipboard, uri_atom, prop, incr_atom)?
        && let Ok(raw) = String::from_utf8(bytes)
    {
        let paths = decode_uri_list(&raw);
        if !paths.is_empty() {
            let kde_atom = intern(conn, "application/x-kde-cutselection")?;
            let kind = if has(kde_atom)
                && let Some(flag) =
                    request_selection(conn, win, clipboard, kde_atom, prop, incr_atom)?
                && flag.first() == Some(&b'1')
            {
                FileTransferKind::Cut
            } else {
                FileTransferKind::Copy
            };
            return Ok(ClipboardContent::Files(ClipboardFiles { kind, paths }));
        }
    }

    // 2. Images (PNG > JPEG > WebP > SVG > BMP -> PNG)
    let image_candidates = [
        ("image/png", ClipboardDataKind::Png, false),
        ("image/jpeg", ClipboardDataKind::Jpeg, false),
        ("image/webp", ClipboardDataKind::Webp, false),
        ("image/svg+xml", ClipboardDataKind::Svg, false),
        ("image/bmp", ClipboardDataKind::Png, true),
    ];
    for (mime, kind, convert_bmp) in image_candidates {
        let atom = intern(conn, mime)?;
        if has(atom)
            && let Some(bytes) = request_selection(conn, win, clipboard, atom, prop, incr_atom)?
            && !bytes.is_empty()
        {
            if convert_bmp {
                if let Ok((png, dims)) = image_conv::bmp_or_tiff_to_png(&bytes, ImageFormat::Bmp) {
                    return Ok(ClipboardContent::Data(ClipboardData::with_dimensions(
                        ClipboardDataKind::Png,
                        png,
                        Some(dims),
                    )));
                }
            } else {
                return Ok(ClipboardContent::Data(ClipboardData::new(kind, bytes)));
            }
        }
    }

    // 3. Text / HTML
    let text_candidates = [
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "STRING",
    ];
    for mime in text_candidates {
        let atom = intern(conn, mime)?;
        if has(atom)
            && let Some(bytes) = request_selection(conn, win, clipboard, atom, prop, incr_atom)?
            && !bytes.is_empty()
        {
            return Ok(ClipboardContent::Data(ClipboardData::new(
                ClipboardDataKind::Text,
                bytes,
            )));
        }
    }

    let html_atom = intern(conn, "text/html")?;
    if has(html_atom)
        && let Some(bytes) = request_selection(conn, win, clipboard, html_atom, prop, incr_atom)?
        && !bytes.is_empty()
    {
        return Ok(ClipboardContent::Data(ClipboardData::new(
            ClipboardDataKind::Html,
            bytes,
        )));
    }

    Ok(ClipboardContent::Empty)
}

fn request_selection(
    conn: &RustConnection,
    win: u32,
    selection: Atom,
    target: Atom,
    prop: Atom,
    incr_atom: Atom,
) -> Result<Option<Vec<u8>>, String> {
    let _ = conn.delete_property(win, prop);
    conn.convert_selection(win, selection, target, prop, x11rb::CURRENT_TIME)
        .map_err(|e| format!("X11 convert_selection failed: {e}"))?;
    conn.flush()
        .map_err(|e| format!("X11 flush failed: {e}"))?;

    let deadline = Instant::now() + READ_TIMEOUT;
    loop {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        let Some(event) = conn
            .poll_for_event()
            .map_err(|e| format!("X11 poll_for_event failed: {e}"))?
        else {
            thread::sleep(Duration::from_millis(5));
            continue;
        };
        if let Event::SelectionNotify(ev) = event
            && ev.selection == selection
            && ev.target == target
        {
            if ev.property == x11rb::NONE {
                return Ok(None);
            }
            let reply = conn
                .get_property(true, win, prop, AtomEnum::ANY, 0, u32::MAX / 4)
                .map_err(|e| format!("X11 get_property failed: {e}"))?
                .reply()
                .map_err(|e| format!("X11 get_property reply failed: {e}"))?;
            if reply.type_ == incr_atom {
                return read_incr(conn, win, prop, deadline).map(Some);
            }
            return Ok(Some(reply.value));
        }
    }
}

fn read_incr(
    conn: &RustConnection,
    win: u32,
    prop: Atom,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    loop {
        if Instant::now() >= deadline {
            break;
        }
        let Some(event) = conn
            .poll_for_event()
            .map_err(|e| format!("X11 poll_for_event failed: {e}"))?
        else {
            thread::sleep(Duration::from_millis(5));
            continue;
        };
        if let Event::PropertyNotify(PropertyNotifyEvent {
            window,
            atom,
            state,
            ..
        }) = event
            && window == win
            && atom == prop
            && state == x11rb::protocol::xproto::Property::NEW_VALUE
        {
            let reply = conn
                .get_property(true, win, prop, AtomEnum::ANY, 0, u32::MAX / 4)
                .map_err(|e| format!("X11 INCR get_property failed: {e}"))?
                .reply()
                .map_err(|e| format!("X11 INCR get_property reply failed: {e}"))?;
            if reply.value.is_empty() {
                break;
            }
            buf.extend_from_slice(&reply.value);
        }
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_targets_advertises_image_png_only_for_png_payload() {
        let offered = offered_targets(
            &OwnedPayload::ImagePng(vec![0x89, b'P', b'N', b'G']),
            1,
            2,
            3,
            4,
            5,
            6,
            7,
            8,
        );
        assert_eq!(offered, vec![1, 8]);

        let text_offered = offered_targets(
            &OwnedPayload::Text("hi".to_string()),
            1,
            2,
            3,
            4,
            5,
            6,
            7,
            8,
        );
        assert_eq!(text_offered, vec![1, 2, 3, 4]);
    }
}
