use super::{ExternalDragOutcome, ExternalInboundEvent};
use iced::futures::channel::mpsc;
use iced::Point;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
    E_NOINTERFACE, E_NOTIMPL, E_POINTER, GlobalFree, HGLOBAL, HWND, POINT, POINTL, S_FALSE, S_OK,
};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::Ole::{
    DoDragDrop, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP,
    DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};

// Minimal COM vtable implementation for IDropSource & IDataObject (CF_HDROP) using windows-sys.
// Note: Win32 mandates that DoDragDrop run on the STA thread owning the HWND. Zero file I/O
// runs here — only passing UTF-16 path strings in an HGLOBAL buffer.

const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010E_0000_0000_C000_000000000046);
const IID_IDROPSOURCE: GUID = GUID::from_u128(0x00000121_0000_0000_C000_000000000046);
const IID_IDROPTARGET: GUID = GUID::from_u128(0x00000122_0000_0000_C000_000000000046);
const MK_LBUTTON: u32 = 0x0001;
const MK_SHIFT: u32 = 0x0004;

fn guid_eq(a: GUID, b: GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

#[repr(C)]
struct DropSourceVtbl {
    query_interface:
        unsafe extern "system" fn(*mut DropSourceObj, *const GUID, *mut *mut core::ffi::c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut DropSourceObj) -> u32,
    release: unsafe extern "system" fn(*mut DropSourceObj) -> u32,
    query_continue_drag: unsafe extern "system" fn(*mut DropSourceObj, BOOL, u32) -> HRESULT,
    give_feedback: unsafe extern "system" fn(*mut DropSourceObj, u32) -> HRESULT,
}

#[repr(C)]
struct DropSourceObj {
    vtbl: *const DropSourceVtbl,
    refs: AtomicU32,
}

static DROP_SOURCE_VTBL: DropSourceVtbl = DropSourceVtbl {
    query_interface: ds_qi,
    add_ref: ds_add_ref,
    release: ds_release,
    query_continue_drag: ds_query_continue,
    give_feedback: ds_give_feedback,
};

unsafe extern "system" fn ds_qi(
    this: *mut DropSourceObj,
    riid: *const GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    unsafe {
        let id = *riid;
        if guid_eq(id, IID_IUNKNOWN) || guid_eq(id, IID_IDROPSOURCE) {
            *ppv = this.cast();
            ds_add_ref(this);
            S_OK
        } else {
            *ppv = ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn ds_add_ref(this: *mut DropSourceObj) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn ds_release(this: *mut DropSourceObj) -> u32 {
    unsafe {
        let prev = (*this).refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this));
        }
        prev - 1
    }
}

unsafe extern "system" fn ds_query_continue(
    _this: *mut DropSourceObj,
    f_escape_pressed: BOOL,
    grf_key_state: u32,
) -> HRESULT {
    if f_escape_pressed != 0 {
        return DRAGDROP_S_CANCEL;
    }
    if (grf_key_state & MK_LBUTTON) == 0 {
        return DRAGDROP_S_DROP;
    }
    S_OK
}

unsafe extern "system" fn ds_give_feedback(_this: *mut DropSourceObj, _effect: u32) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

#[repr(C)]
struct DataObjectVtbl {
    query_interface:
        unsafe extern "system" fn(*mut DataObjectObj, *const GUID, *mut *mut core::ffi::c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut DataObjectObj) -> u32,
    release: unsafe extern "system" fn(*mut DataObjectObj) -> u32,
    get_data: unsafe extern "system" fn(*mut DataObjectObj, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_data_here: unsafe extern "system" fn(*mut DataObjectObj, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    query_get_data: unsafe extern "system" fn(*mut DataObjectObj, *const FORMATETC) -> HRESULT,
    get_canonical_format_etc: unsafe extern "system" fn(*mut DataObjectObj, *const FORMATETC, *mut FORMATETC) -> HRESULT,
    set_data: unsafe extern "system" fn(*mut DataObjectObj, *const FORMATETC, *const STGMEDIUM, BOOL) -> HRESULT,
    enum_format_etc: unsafe extern "system" fn(*mut DataObjectObj, u32, *mut *mut core::ffi::c_void) -> HRESULT,
    d_advise: unsafe extern "system" fn(*mut DataObjectObj, *const FORMATETC, u32, *mut core::ffi::c_void, *mut u32) -> HRESULT,
    d_unadvise: unsafe extern "system" fn(*mut DataObjectObj, u32) -> HRESULT,
    enum_d_advise: unsafe extern "system" fn(*mut DataObjectObj, *mut *mut core::ffi::c_void) -> HRESULT,
}

#[repr(C)]
struct DataObjectObj {
    vtbl: *const DataObjectVtbl,
    refs: AtomicU32,
    paths: Vec<PathBuf>,
}

static DATA_OBJECT_VTBL: DataObjectVtbl = DataObjectVtbl {
    query_interface: do_qi,
    add_ref: do_add_ref,
    release: do_release,
    get_data: do_get_data,
    get_data_here: do_get_data_here,
    query_get_data: do_query_get_data,
    get_canonical_format_etc: do_get_canonical,
    set_data: do_set_data,
    enum_format_etc: do_enum_format_etc,
    d_advise: do_d_advise,
    d_unadvise: do_d_unadvise,
    enum_d_advise: do_enum_d_advise,
};

unsafe extern "system" fn do_qi(
    this: *mut DataObjectObj,
    riid: *const GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    unsafe {
        let id = *riid;
        if guid_eq(id, IID_IUNKNOWN) || guid_eq(id, IID_IDATAOBJECT) {
            *ppv = this.cast();
            do_add_ref(this);
            S_OK
        } else {
            *ppv = ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn do_add_ref(this: *mut DataObjectObj) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn do_release(this: *mut DataObjectObj) -> u32 {
    unsafe {
        let prev = (*this).refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this));
        }
        prev - 1
    }
}

unsafe extern "system" fn do_query_get_data(
    _this: *mut DataObjectObj,
    fmt: *const FORMATETC,
) -> HRESULT {
    if fmt.is_null() {
        return E_POINTER;
    }
    let f = unsafe { &*fmt };
    if f.cfFormat == CF_HDROP
        && (f.tymed & (TYMED_HGLOBAL as u32)) != 0
        && f.dwAspect == DVASPECT_CONTENT
    {
        S_OK
    } else {
        DV_E_FORMATETC
    }
}

unsafe extern "system" fn do_get_data(
    this: *mut DataObjectObj,
    fmt: *const FORMATETC,
    medium: *mut STGMEDIUM,
) -> HRESULT {
    if fmt.is_null() || medium.is_null() {
        return E_POINTER;
    }
    unsafe {
        if do_query_get_data(this, fmt) != S_OK {
            return DV_E_FORMATETC;
        }
        let hglobal = build_hdrop(&(*this).paths);
        if hglobal.is_null() {
            return DV_E_FORMATETC;
        }
        (*medium).tymed = TYMED_HGLOBAL as u32;
        (*medium).u.hGlobal = hglobal;
        (*medium).pUnkForRelease = ptr::null_mut();
    }
    S_OK
}

unsafe extern "system" fn do_get_data_here(
    _this: *mut DataObjectObj,
    _fmt: *const FORMATETC,
    _medium: *mut STGMEDIUM,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn do_get_canonical(
    _this: *mut DataObjectObj,
    _fmt_in: *const FORMATETC,
    fmt_out: *mut FORMATETC,
) -> HRESULT {
    if !fmt_out.is_null() {
        unsafe {
            (*fmt_out).ptd = ptr::null_mut();
        }
    }
    S_FALSE
}

unsafe extern "system" fn do_set_data(
    _this: *mut DataObjectObj,
    _fmt: *const FORMATETC,
    _medium: *const STGMEDIUM,
    _release: BOOL,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn do_enum_format_etc(
    _this: *mut DataObjectObj,
    _dir: u32,
    _pp: *mut *mut core::ffi::c_void,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn do_d_advise(
    _this: *mut DataObjectObj,
    _fmt: *const FORMATETC,
    _advf: u32,
    _sink: *mut core::ffi::c_void,
    _conn: *mut u32,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn do_d_unadvise(_this: *mut DataObjectObj, _conn: u32) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn do_enum_d_advise(
    _this: *mut DataObjectObj,
    _pp: *mut *mut core::ffi::c_void,
) -> HRESULT {
    E_NOTIMPL
}

unsafe fn build_hdrop(paths: &[PathBuf]) -> HGLOBAL {
    let mut wide_list: Vec<u16> = Vec::new();
    for path in paths {
        wide_list.extend(OsStr::new(path).encode_wide());
        wide_list.push(0);
    }
    wide_list.push(0); // double-null terminator

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide_list.len() * std::mem::size_of::<u16>();

    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, total_bytes);
        if hglobal.is_null() {
            return ptr::null_mut();
        }
        let ptr = GlobalLock(hglobal) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hglobal);
            return ptr::null_mut();
        }

        let dropfiles = ptr as *mut DROPFILES;
        (*dropfiles).pFiles = header_size as u32;
        (*dropfiles).pt.x = 0;
        (*dropfiles).pt.y = 0;
        (*dropfiles).fNC = 0;
        (*dropfiles).fWide = 1;

        let dest = ptr.add(header_size) as *mut u16;
        ptr::copy_nonoverlapping(wide_list.as_ptr(), dest, wide_list.len());

        GlobalUnlock(hglobal);
        hglobal
    }
}

pub fn start_outbound_drag(
    _hwnd: isize,
    paths: Vec<PathBuf>,
    _prefer_move: bool,
) -> ExternalDragOutcome {
    unsafe {
        let _ = OleInitialize(ptr::null_mut());

        let data_obj = Box::into_raw(Box::new(DataObjectObj {
            vtbl: &DATA_OBJECT_VTBL,
            refs: AtomicU32::new(1),
            paths,
        }));
        let drop_source = Box::into_raw(Box::new(DropSourceObj {
            vtbl: &DROP_SOURCE_VTBL,
            refs: AtomicU32::new(1),
        }));

        let mut effect: u32 = 0;
        let hr = DoDragDrop(
            data_obj.cast(),
            drop_source.cast(),
            DROPEFFECT_COPY | DROPEFFECT_MOVE,
            &mut effect,
        );

        do_release(data_obj);
        ds_release(drop_source);

        if hr == DRAGDROP_S_DROP {
            if (effect & DROPEFFECT_MOVE) != 0 {
                ExternalDragOutcome::Moved
            } else {
                ExternalDragOutcome::Copied
            }
        } else {
            ExternalDragOutcome::Cancelled
        }
    }
}

#[repr(C)]
struct DropTargetVtbl {
    query_interface: unsafe extern "system" fn(
        *mut DropTargetObj,
        *const GUID,
        *mut *mut core::ffi::c_void,
    ) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut DropTargetObj) -> u32,
    release: unsafe extern "system" fn(*mut DropTargetObj) -> u32,
    drag_enter: unsafe extern "system" fn(
        *mut DropTargetObj,
        *mut core::ffi::c_void,
        u32,
        POINTL,
        *mut u32,
    ) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut DropTargetObj, u32, POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut DropTargetObj) -> HRESULT,
    drop: unsafe extern "system" fn(
        *mut DropTargetObj,
        *mut core::ffi::c_void,
        u32,
        POINTL,
        *mut u32,
    ) -> HRESULT,
}

#[repr(C)]
struct DropTargetObj {
    vtbl: *const DropTargetVtbl,
    refs: AtomicU32,
    hwnd: HWND,
    inbound_tx: mpsc::UnboundedSender<ExternalInboundEvent>,
    has_files: bool,
}

static DROP_TARGET_VTBL: DropTargetVtbl = DropTargetVtbl {
    query_interface: dt_qi,
    add_ref: dt_add_ref,
    release: dt_release,
    drag_enter: dt_drag_enter,
    drag_over: dt_drag_over,
    drag_leave: dt_drag_leave,
    drop: dt_drop,
};

unsafe extern "system" fn dt_qi(
    this: *mut DropTargetObj,
    riid: *const GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    unsafe {
        let id = *riid;
        if guid_eq(id, IID_IUNKNOWN) || guid_eq(id, IID_IDROPTARGET) {
            *ppv = this.cast();
            dt_add_ref(this);
            S_OK
        } else {
            *ppv = ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn dt_add_ref(this: *mut DropTargetObj) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn dt_release(this: *mut DropTargetObj) -> u32 {
    unsafe {
        let prev = (*this).refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this));
        }
        prev - 1
    }
}

unsafe fn screen_to_logical(hwnd: HWND, pt: POINTL) -> Point {
    let mut client = POINT { x: pt.x, y: pt.y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut client);
        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        Point::new(client.x as f32 / scale, client.y as f32 / scale)
    }
}

unsafe fn extract_hdrop_paths(data_obj: *mut core::ffi::c_void) -> Option<Vec<PathBuf>> {
    if data_obj.is_null() {
        return None;
    }
    let fmt = FORMATETC {
        cfFormat: CF_HDROP,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT,
        lindex: -1,
        tymed: TYMED_HGLOBAL as u32,
    };
    let mut medium: STGMEDIUM = unsafe { std::mem::zeroed() };
    unsafe {
        let vtbl = *(data_obj as *const *const DataObjectVtbl);
        if ((*vtbl).get_data)(data_obj.cast(), &fmt, &mut medium) != S_OK {
            return None;
        }
        let hdrop = medium.u.hGlobal as HDROP;
        let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, ptr::null_mut(), 0);
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, ptr::null_mut(), 0);
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let written = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1);
            if written > 0 {
                let os = OsString::from_wide(&buf[..written as usize]);
                paths.push(PathBuf::from(os));
            }
        }
        ReleaseStgMedium(&mut medium);
        Some(paths)
    }
}

unsafe extern "system" fn dt_drag_enter(
    this: *mut DropTargetObj,
    data_obj: *mut core::ffi::c_void,
    key_state: u32,
    pt: POINTL,
    effect: *mut u32,
) -> HRESULT {
    unsafe {
        let obj = &mut *this;
        let paths = extract_hdrop_paths(data_obj);
        if let Some(paths) = paths {
            obj.has_files = true;
            let pos = screen_to_logical(obj.hwnd, pt);
            let is_move = (key_state & MK_SHIFT) != 0;
            let _ = obj
                .inbound_tx
                .unbounded_send(ExternalInboundEvent::Hovered {
                    paths,
                    pos: Some(pos),
                });
            let _ = obj
                .inbound_tx
                .unbounded_send(ExternalInboundEvent::ActionChanged { is_move });
            if !effect.is_null() {
                *effect = if is_move {
                    DROPEFFECT_MOVE
                } else {
                    DROPEFFECT_COPY
                };
            }
        } else {
            obj.has_files = false;
            if !effect.is_null() {
                *effect = DROPEFFECT_NONE;
            }
        }
    }
    S_OK
}

unsafe extern "system" fn dt_drag_over(
    this: *mut DropTargetObj,
    key_state: u32,
    pt: POINTL,
    effect: *mut u32,
) -> HRESULT {
    unsafe {
        let obj = &mut *this;
        if obj.has_files {
            let pos = screen_to_logical(obj.hwnd, pt);
            let is_move = (key_state & MK_SHIFT) != 0;
            let _ = obj
                .inbound_tx
                .unbounded_send(ExternalInboundEvent::Motion { pos });
            let _ = obj
                .inbound_tx
                .unbounded_send(ExternalInboundEvent::ActionChanged { is_move });
            if !effect.is_null() {
                *effect = if is_move {
                    DROPEFFECT_MOVE
                } else {
                    DROPEFFECT_COPY
                };
            }
        } else if !effect.is_null() {
            *effect = DROPEFFECT_NONE;
        }
    }
    S_OK
}

unsafe extern "system" fn dt_drag_leave(this: *mut DropTargetObj) -> HRESULT {
    unsafe {
        let obj = &mut *this;
        obj.has_files = false;
        let _ = obj.inbound_tx.unbounded_send(ExternalInboundEvent::Left);
    }
    S_OK
}

unsafe extern "system" fn dt_drop(
    this: *mut DropTargetObj,
    data_obj: *mut core::ffi::c_void,
    key_state: u32,
    pt: POINTL,
    effect: *mut u32,
) -> HRESULT {
    unsafe {
        let obj = &mut *this;
        obj.has_files = false;
        if let Some(paths) = extract_hdrop_paths(data_obj) {
            let pos = screen_to_logical(obj.hwnd, pt);
            let is_move = (key_state & MK_SHIFT) != 0;
            let _ = obj
                .inbound_tx
                .unbounded_send(ExternalInboundEvent::ActionChanged { is_move });
            let _ = obj
                .inbound_tx
                .unbounded_send(ExternalInboundEvent::Dropped {
                    paths,
                    pos: Some(pos),
                });
            if !effect.is_null() {
                *effect = if is_move {
                    DROPEFFECT_MOVE
                } else {
                    DROPEFFECT_COPY
                };
            }
        } else if !effect.is_null() {
            *effect = DROPEFFECT_NONE;
        }
    }
    S_OK
}

/// Register a custom COM `IDropTarget` on `hwnd` so inbound and self-drag OLE operations
/// deliver exact logical `(x, y)` coordinates for folder/tab/panel targeting.
pub fn attach_drop_target(hwnd: isize) -> Option<mpsc::UnboundedReceiver<ExternalInboundEvent>> {
    let hwnd = hwnd as HWND;
    let (tx, rx) = mpsc::unbounded();
    unsafe {
        let _ = OleInitialize(ptr::null_mut());
        let _ = RevokeDragDrop(hwnd);
        let target = Box::into_raw(Box::new(DropTargetObj {
            vtbl: &DROP_TARGET_VTBL,
            refs: AtomicU32::new(1),
            hwnd,
            inbound_tx: tx,
            has_files: false,
        }));
        let hr = RegisterDragDrop(hwnd, target.cast());
        dt_release(target);
        if hr == S_OK {
            Some(rx)
        } else {
            None
        }
    }
}
