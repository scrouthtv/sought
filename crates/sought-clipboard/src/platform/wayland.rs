use crate::image_conv;
use crate::uri::{
    decode_gnome_copied_files, decode_uri_list, encode_gnome_copied_files, encode_uri_list,
};
use crate::{ClipboardContent, ClipboardData, ClipboardDataKind, ClipboardFiles, FileTransferKind};
use image::ImageFormat;
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use wayland_backend::sys::client::Backend;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::{
    event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_device_v1::{
    self, ExtDataControlDeviceV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_offer_v1::{
    self, ExtDataControlOfferV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_source_v1::{
    self, ExtDataControlSourceV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::{
    self, ZwlrDataControlDeviceV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::{
    self, ZwlrDataControlOfferV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_source_v1::{
    self, ZwlrDataControlSourceV1,
};

#[derive(Clone)]
enum OwnedPayload {
    Files {
        paths: Vec<PathBuf>,
        kind: FileTransferKind,
    },
    Text(String),
    ImagePng(Vec<u8>),
}

impl OwnedPayload {
    fn to_clipboard_content(&self) -> ClipboardContent {
        match self {
            Self::Files { paths, kind } => ClipboardContent::Files(ClipboardFiles {
                kind: *kind,
                paths: paths.clone(),
            }),
            Self::Text(text) => ClipboardContent::Data(ClipboardData::new(
                ClipboardDataKind::Text,
                text.as_bytes().to_vec(),
            )),
            Self::ImagePng(bytes) => ClipboardContent::Data(ClipboardData::new(
                ClipboardDataKind::Png,
                bytes.clone(),
            )),
        }
    }
}

enum ActiveSource {
    Ext(ExtDataControlSourceV1),
    Wlr(ZwlrDataControlSourceV1),
    Wl(WlDataSource),
}

impl ActiveSource {
    fn protocol_id(&self) -> u32 {
        match self {
            Self::Ext(s) => s.id().protocol_id(),
            Self::Wlr(s) => s.id().protocol_id(),
            Self::Wl(s) => s.id().protocol_id(),
        }
    }

    fn destroy(self) {
        match self {
            Self::Ext(s) => s.destroy(),
            Self::Wlr(s) => s.destroy(),
            Self::Wl(s) => s.destroy(),
        }
    }
}

enum Command {
    SetPayload(OwnedPayload, mpsc::Sender<Result<(), String>>),
    Clear(mpsc::Sender<Result<(), String>>),
    Read(mpsc::Sender<Result<ClipboardContent, String>>),
}

struct WorkerHandle {
    cmd_tx: mpsc::Sender<Command>,
    wake_fd: Arc<OwnedFd>,
}

/// Wayland clipboard backend supporting:
/// - `ext-data-control-v1` (modern wlroots, Cosmic, etc.)
/// - `zwlr-data-control-v1` (older wlroots compositors)
/// - `wl_data_device` on the attached `wl_display` with seat input serial tracking
///   (KDE Plasma/KWin, GNOME/Mutter, and all Wayland compositors)
pub struct WaylandClipboard {
    worker: Mutex<Option<WorkerHandle>>,
}

impl WaylandClipboard {
    pub fn new() -> Self {
        Self {
            worker: Mutex::new(None),
        }
    }

    pub fn attach_display(&self, display_ptr: *mut c_void) {
        let mut guard = self.worker.lock().unwrap();
        if guard.is_some() {
            return;
        }
        match spawn_worker(Some(display_ptr as usize)) {
            Ok(handle) => *guard = Some(handle),
            Err(err) => eprintln!("Warning: Wayland clipboard attach failed: {err}"),
        }
    }

    fn ensure_worker(&self) -> Result<WorkerHandle, String> {
        let mut guard = self.worker.lock().unwrap();
        if let Some(h) = &*guard {
            return Ok(WorkerHandle {
                cmd_tx: h.cmd_tx.clone(),
                wake_fd: Arc::clone(&h.wake_fd),
            });
        }
        let h = spawn_worker(None)?;
        let clone = WorkerHandle {
            cmd_tx: h.cmd_tx.clone(),
            wake_fd: Arc::clone(&h.wake_fd),
        };
        *guard = Some(h);
        Ok(clone)
    }

    pub fn set_files(&self, paths: &[PathBuf], kind: FileTransferKind) -> Result<(), String> {
        let worker = self.ensure_worker()?;
        let (tx, rx) = mpsc::channel();
        worker
            .cmd_tx
            .send(Command::SetPayload(
                OwnedPayload::Files {
                    paths: paths.to_vec(),
                    kind,
                },
                tx,
            ))
            .map_err(|_| "Wayland clipboard thread stopped".to_string())?;
        wake(&worker.wake_fd);
        rx.recv()
            .map_err(|_| "Wayland clipboard reply dropped".to_string())?
    }

    pub fn set_text(&self, text: &str) -> Result<(), String> {
        let worker = self.ensure_worker()?;
        let (tx, rx) = mpsc::channel();
        worker
            .cmd_tx
            .send(Command::SetPayload(OwnedPayload::Text(text.to_string()), tx))
            .map_err(|_| "Wayland clipboard thread stopped".to_string())?;
        wake(&worker.wake_fd);
        rx.recv()
            .map_err(|_| "Wayland clipboard reply dropped".to_string())?
    }

    pub fn set_image_png(&self, png_bytes: &[u8]) -> Result<(), String> {
        let worker = self.ensure_worker()?;
        let (tx, rx) = mpsc::channel();
        worker
            .cmd_tx
            .send(Command::SetPayload(
                OwnedPayload::ImagePng(png_bytes.to_vec()),
                tx,
            ))
            .map_err(|_| "Wayland clipboard thread stopped".to_string())?;
        wake(&worker.wake_fd);
        rx.recv()
            .map_err(|_| "Wayland clipboard reply dropped".to_string())?
    }

    pub fn read(&self) -> Result<ClipboardContent, String> {
        let worker = self.ensure_worker()?;
        let (tx, rx) = mpsc::channel();
        worker
            .cmd_tx
            .send(Command::Read(tx))
            .map_err(|_| "Wayland clipboard thread stopped".to_string())?;
        wake(&worker.wake_fd);
        rx.recv()
            .map_err(|_| "Wayland clipboard reply dropped".to_string())?
    }

    pub fn clear(&self) -> Result<(), String> {
        let worker = self.ensure_worker()?;
        let (tx, rx) = mpsc::channel();
        worker
            .cmd_tx
            .send(Command::Clear(tx))
            .map_err(|_| "Wayland clipboard thread stopped".to_string())?;
        wake(&worker.wake_fd);
        rx.recv()
            .map_err(|_| "Wayland clipboard reply dropped".to_string())?
    }
}

fn spawn_worker(display_addr: Option<usize>) -> Result<WorkerHandle, String> {
    let (wake_r, wake_w) = create_pipe(true)?;
    let wake_w = Arc::new(wake_w);
    let (cmd_tx, cmd_rx) = mpsc::channel();

    thread::Builder::new()
        .name("sought-wayland-clipboard".to_string())
        .spawn(move || {
            let conn = if let Some(addr) = display_addr {
                let backend = unsafe { Backend::from_foreign_display(addr as *mut _) };
                Connection::from_backend(backend)
            } else {
                match Connection::connect_to_env() {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("Warning: Wayland clipboard connect_to_env failed: {e}");
                        return;
                    }
                }
            };

            let mut eq: EventQueue<State> = conn.new_event_queue();
            let qh = eq.handle();
            let _registry = conn.display().get_registry(&qh, ());

            let mut state = State::default();
            if eq.roundtrip(&mut state).is_err() {
                return;
            }
            state.ensure_bound(&qh);
            if eq.roundtrip(&mut state).is_err() {
                return;
            }

            run_loop(&conn, &mut eq, &mut state, &qh, wake_r, cmd_rx);
        })
        .map_err(|e| format!("Failed to spawn Wayland clipboard thread: {e}"))?;

    Ok(WorkerHandle { cmd_tx, wake_fd: wake_w })
}

#[derive(Default)]
struct State {
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    last_serial: u32,

    ext_mgr: Option<ExtDataControlManagerV1>,
    wlr_mgr: Option<ZwlrDataControlManagerV1>,
    wl_mgr: Option<WlDataDeviceManager>,
    ext_dev: Option<ExtDataControlDeviceV1>,
    wlr_dev: Option<ZwlrDataControlDeviceV1>,
    wl_dev: Option<WlDataDevice>,

    ext_mimes: HashMap<u32, Vec<String>>,
    wlr_mimes: HashMap<u32, Vec<String>>,
    wl_mimes: HashMap<u32, Vec<String>>,

    current_ext_offer: Option<ExtDataControlOfferV1>,
    current_wlr_offer: Option<ZwlrDataControlOfferV1>,
    current_wl_offer: Option<WlDataOffer>,

    active_source: Option<ActiveSource>,
    active_payload: Option<OwnedPayload>,
}

impl State {
    fn ensure_bound(&mut self, qh: &QueueHandle<Self>) {
        let Some(seat) = self.seat.clone() else {
            return;
        };
        if self.ext_dev.is_none()
            && let Some(mgr) = &self.ext_mgr
        {
            self.ext_dev = Some(mgr.get_data_device(&seat, qh, ()));
        }
        if self.wlr_dev.is_none()
            && let Some(mgr) = &self.wlr_mgr
        {
            self.wlr_dev = Some(mgr.get_data_device(&seat, qh, ()));
        }
        if self.wl_dev.is_none()
            && let Some(mgr) = &self.wl_mgr
        {
            self.wl_dev = Some(mgr.get_data_device(&seat, qh, ()));
        }
    }

    fn set_payload(&mut self, payload: OwnedPayload, qh: &QueueHandle<Self>) -> Result<(), String> {
        let offered_mimes: Vec<&'static str> = match &payload {
            OwnedPayload::Files { .. } => vec![
                "text/uri-list",
                "x-special/gnome-copied-files",
                "application/x-kde-cutselection",
                "text/plain;charset=utf-8",
                "text/plain",
            ],
            OwnedPayload::Text(_) => vec!["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"],
            OwnedPayload::ImagePng(_) => vec!["image/png"],
        };

        // Destroy any previous source cleanly before installing the new one.
        if let Some(old) = self.active_source.take() {
            old.destroy();
        }
        self.active_payload = Some(payload);

        if let (Some(mgr), Some(dev)) = (&self.ext_mgr, &self.ext_dev) {
            let src = mgr.create_data_source(qh, ());
            for mime in &offered_mimes {
                src.offer((*mime).to_string());
            }
            dev.set_selection(Some(&src));
            self.active_source = Some(ActiveSource::Ext(src));
            return Ok(());
        }
        if let (Some(mgr), Some(dev)) = (&self.wlr_mgr, &self.wlr_dev) {
            let src = mgr.create_data_source(qh, ());
            for mime in &offered_mimes {
                src.offer((*mime).to_string());
            }
            dev.set_selection(Some(&src));
            self.active_source = Some(ActiveSource::Wlr(src));
            return Ok(());
        }
        if let (Some(mgr), Some(dev)) = (&self.wl_mgr, &self.wl_dev) {
            let src = mgr.create_data_source(qh, ());
            for mime in &offered_mimes {
                src.offer((*mime).to_string());
            }
            dev.set_selection(Some(&src), self.last_serial);
            self.active_source = Some(ActiveSource::Wl(src));
            return Ok(());
        }
        self.active_payload = None;
        Err("No Wayland clipboard manager available".to_string())
    }

    fn clear_selection(&mut self) {
        self.active_payload = None;
        if let Some(old) = self.active_source.take() {
            old.destroy();
        }
        if let Some(dev) = &self.ext_dev {
            dev.set_selection(None);
        } else if let Some(dev) = &self.wlr_dev {
            dev.set_selection(None);
        } else if let Some(dev) = &self.wl_dev {
            dev.set_selection(None, self.last_serial);
        }
    }

    fn on_source_cancelled(&mut self, cancelled_id: u32) {
        if self
            .active_source
            .as_ref()
            .is_some_and(|s| s.protocol_id() == cancelled_id)
        {
            if let Some(old) = self.active_source.take() {
                old.destroy();
            }
            self.active_payload = None;
        }
    }

    fn serve_send(&self, source_id: u32, mime: &str, fd: OwnedFd) {
        if !self
            .active_source
            .as_ref()
            .is_some_and(|s| s.protocol_id() == source_id)
        {
            return;
        }
        let Some(payload) = self.active_payload.clone() else {
            return;
        };
        let bytes = encode_payload_for_mime(&payload, mime);
        if bytes.is_empty() {
            return;
        }
        thread::spawn(move || {
            let mut file = std::fs::File::from(fd);
            let _ = file.write_all(&bytes);
        });
    }
}

fn encode_payload_for_mime(payload: &OwnedPayload, mime: &str) -> Vec<u8> {
    match payload {
        OwnedPayload::Files { paths, kind } => match mime {
            "text/uri-list" => encode_uri_list(paths).into_bytes(),
            "x-special/gnome-copied-files" => encode_gnome_copied_files(paths, *kind).into_bytes(),
            "application/x-kde-cutselection" => {
                if *kind == FileTransferKind::Cut {
                    b"1".to_vec()
                } else {
                    b"0".to_vec()
                }
            }
            "text/plain;charset=utf-8" | "text/plain" | "UTF8_STRING" => paths
                .iter()
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join("\n")
                .into_bytes(),
            _ => Vec::new(),
        },
        OwnedPayload::Text(text) => match mime {
            "text/plain;charset=utf-8" | "text/plain" | "UTF8_STRING" => text.as_bytes().to_vec(),
            _ => Vec::new(),
        },
        OwnedPayload::ImagePng(bytes) => match mime {
            "image/png" => bytes.clone(),
            _ => Vec::new(),
        },
    }
}

fn read_offer_bytes<F>(conn: &Connection, receive_fn: F) -> Option<Vec<u8>>
where
    F: FnOnce(OwnedFd),
{
    let (read_fd, write_fd) = create_pipe(false).ok()?;
    receive_fn(write_fd);
    let _ = conn.flush();

    let mut file = std::fs::File::from(read_fd);
    let mut buf = Vec::new();
    let _ = file.read_to_end(&mut buf);
    if buf.is_empty() { None } else { Some(buf) }
}

fn read_from_state(conn: &Connection, state: &State) -> ClipboardContent {
    // If we currently own the Wayland selection, return our payload directly instead of
    // blocking the Wayland dispatch thread trying to read a pipe from ourselves.
    if let Some(payload) = &state.active_payload {
        return payload.to_clipboard_content();
    }

    // Prefer data-control offer (works even when window isn't focused), then wl_data_device.
    if let Some(offer) = &state.current_ext_offer {
        let mimes = state
            .ext_mimes
            .get(&offer.id().protocol_id())
            .cloned()
            .unwrap_or_default();
        return read_mimes(conn, &mimes, |mime, fd| offer.receive(mime.to_string(), fd.as_fd()));
    }
    if let Some(offer) = &state.current_wlr_offer {
        let mimes = state
            .wlr_mimes
            .get(&offer.id().protocol_id())
            .cloned()
            .unwrap_or_default();
        return read_mimes(conn, &mimes, |mime, fd| offer.receive(mime.to_string(), fd.as_fd()));
    }
    if let Some(offer) = &state.current_wl_offer {
        let mimes = state
            .wl_mimes
            .get(&offer.id().protocol_id())
            .cloned()
            .unwrap_or_default();
        return read_mimes(conn, &mimes, |mime, fd| offer.receive(mime.to_string(), fd.as_fd()));
    }
    ClipboardContent::Empty
}

fn read_mimes<F>(conn: &Connection, mimes: &[String], receive: F) -> ClipboardContent
where
    F: Fn(&str, &OwnedFd),
{
    let has = |m: &str| mimes.iter().any(|x| x == m);
    let fetch = |m: &str| -> Option<Vec<u8>> {
        read_offer_bytes(conn, |fd| {
            receive(m, &fd);
        })
    };

    // 1. Files
    if has("x-special/gnome-copied-files")
        && let Some(bytes) = fetch("x-special/gnome-copied-files")
        && let Ok(raw) = String::from_utf8(bytes)
        && let Some((kind, paths)) = decode_gnome_copied_files(&raw)
    {
        return ClipboardContent::Files(ClipboardFiles { kind, paths });
    }

    if has("text/uri-list")
        && let Some(bytes) = fetch("text/uri-list")
        && let Ok(raw) = String::from_utf8(bytes)
    {
        let paths = decode_uri_list(&raw);
        if !paths.is_empty() {
            let kind = if has("application/x-kde-cutselection")
                && let Some(flag) = fetch("application/x-kde-cutselection")
                && flag.first() == Some(&b'1')
            {
                FileTransferKind::Cut
            } else {
                FileTransferKind::Copy
            };
            return ClipboardContent::Files(ClipboardFiles { kind, paths });
        }
    }

    // 2. Images
    for (mime, kind, convert_bmp) in [
        ("image/png", ClipboardDataKind::Png, false),
        ("image/jpeg", ClipboardDataKind::Jpeg, false),
        ("image/webp", ClipboardDataKind::Webp, false),
        ("image/svg+xml", ClipboardDataKind::Svg, false),
        ("image/bmp", ClipboardDataKind::Png, true),
    ] {
        if has(mime)
            && let Some(bytes) = fetch(mime)
        {
            if convert_bmp {
                if let Ok((png, dims)) = image_conv::bmp_or_tiff_to_png(&bytes, ImageFormat::Bmp) {
                    return ClipboardContent::Data(ClipboardData::with_dimensions(
                        ClipboardDataKind::Png,
                        png,
                        Some(dims),
                    ));
                }
            } else {
                return ClipboardContent::Data(ClipboardData::new(kind, bytes));
            }
        }
    }

    // 3. Text / HTML
    for mime in ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"] {
        if has(mime)
            && let Some(bytes) = fetch(mime)
        {
            return ClipboardContent::Data(ClipboardData::new(ClipboardDataKind::Text, bytes));
        }
    }
    if has("text/html")
        && let Some(bytes) = fetch("text/html")
    {
        return ClipboardContent::Data(ClipboardData::new(ClipboardDataKind::Html, bytes));
    }

    ClipboardContent::Empty
}

fn run_loop(
    conn: &Connection,
    eq: &mut EventQueue<State>,
    state: &mut State,
    qh: &QueueHandle<State>,
    wake_r: OwnedFd,
    cmd_rx: mpsc::Receiver<Command>,
) {
    let wl_fd = eq.as_fd().as_raw_fd();
    let wake_fd = wake_r.as_raw_fd();

    loop {
        let _ = eq.dispatch_pending(state);
        let _ = conn.flush();

        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                Command::SetPayload(payload, tx) => {
                    // Drain any pending wl_keyboard / wl_pointer events so `state.last_serial`
                    // reflects the triggering Ctrl+C / Ctrl+X / click serial.
                    let _ = eq.roundtrip(state);
                    let res = state.set_payload(payload, qh);
                    let _ = conn.flush();
                    let _ = tx.send(res);
                }
                Command::Clear(tx) => {
                    let _ = eq.roundtrip(state);
                    state.clear_selection();
                    let _ = conn.flush();
                    let _ = tx.send(Ok(()));
                }
                Command::Read(tx) => {
                    let _ = eq.roundtrip(state);
                    let content = read_from_state(conn, state);
                    let _ = tx.send(Ok(content));
                }
            }
        }

        let Some(guard) = eq.prepare_read() else {
            continue;
        };

        let mut fds = [
            libc::pollfd {
                fd: wl_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];

        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 100) };
        if rc > 0 && (fds[0].revents & libc::POLLIN) != 0 {
            let _ = guard.read();
        } else {
            drop(guard);
        }

        if rc > 0 && (fds[1].revents & libc::POLLIN) != 0 {
            let mut drain = [0u8; 64];
            unsafe {
                let _ = libc::read(wake_fd, drain.as_mut_ptr() as *mut _, drain.len());
            }
        }
        if rc < 0 {
            break;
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
    if unsafe { libc::pipe2(fds.as_mut_ptr(), flags) } != 0 {
        return Err("pipe2 failed".to_string());
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

fn wake(fd: &OwnedFd) {
    let b = [1u8];
    unsafe {
        let _ = libc::write(fd.as_raw_fd(), b.as_ptr() as *const _, 1);
    }
}

// --- Wayland Dispatch implementations ---

impl Dispatch<WlRegistry, ()> for State {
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
                "ext_data_control_manager_v1" if state.ext_mgr.is_none() => {
                    state.ext_mgr = Some(
                        registry.bind::<ExtDataControlManagerV1, _, _>(name, version.min(1), qh, ()),
                    );
                }
                "zwlr_data_control_manager_v1" if state.wlr_mgr.is_none() => {
                    state.wlr_mgr = Some(
                        registry.bind::<ZwlrDataControlManagerV1, _, _>(name, version.min(2), qh, ()),
                    );
                }
                "wl_data_device_manager" if state.wl_mgr.is_none() => {
                    state.wl_mgr = Some(
                        registry.bind::<WlDataDeviceManager, _, _>(name, version.min(3), qh, ()),
                    );
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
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
            if caps.contains(Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            if caps.contains(Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { serial, .. }
            | wl_keyboard::Event::Key { serial, .. }
            | wl_keyboard::Event::Modifiers { serial, .. } => {
                state.last_serial = serial;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { serial, .. } | wl_pointer::Event::Button { serial, .. } => {
                state.last_serial = serial;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDeviceManager, ()> for State {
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

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event {
            if let Some(old) = state.current_wl_offer.take() {
                state.wl_mimes.remove(&old.id().protocol_id());
                old.destroy();
            }
            state.current_wl_offer = id;
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state
                .wl_mimes
                .entry(offer.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = source.id().protocol_id();
        match event {
            wl_data_source::Event::Send { mime_type, fd } => state.serve_send(id, &mime_type, fd),
            wl_data_source::Event::Cancelled => state.on_source_cancelled(id),
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ExtDataControlManagerV1,
        _: wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_device_v1::Event::Selection { id } = event {
            if let Some(old) = state.current_ext_offer.take() {
                state.ext_mimes.remove(&old.id().protocol_id());
                old.destroy();
            }
            state.current_ext_offer = id;
        }
    }

    event_created_child!(State, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for State {
    fn event(
        state: &mut Self,
        offer: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            state
                .ext_mimes
                .entry(offer.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for State {
    fn event(
        state: &mut Self,
        source: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = source.id().protocol_id();
        match event {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                state.serve_send(id, &mime_type, fd)
            }
            ext_data_control_source_v1::Event::Cancelled => state.on_source_cancelled(id),
            _ => {}
        }
    }
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlManagerV1,
        _: wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_device_v1::Event::Selection { id } = event {
            if let Some(old) = state.current_wlr_offer.take() {
                state.wlr_mimes.remove(&old.id().protocol_id());
                old.destroy();
            }
            state.current_wlr_offer = id;
        }
    }

    event_created_child!(State, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for State {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            state
                .wlr_mimes
                .entry(offer.id().protocol_id())
                .or_default()
                .push(mime_type);
        }
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for State {
    fn event(
        state: &mut Self,
        source: &ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let id = source.id().protocol_id();
        match event {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                state.serve_send(id, &mime_type, fd)
            }
            zwlr_data_control_source_v1::Event::Cancelled => state.on_source_cancelled(id),
            _ => {}
        }
    }
}
