use super::ExternalDragOutcome;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
    E_NOINTERFACE, E_NOTIMPL, E_POINTER, GlobalFree, HGLOBAL, S_FALSE, S_OK,
};
use windows_sys::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::Ole::{
    DoDragDrop, OleInitialize, CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_MOVE,
};
use windows_sys::Win32::UI::Shell::DROPFILES;

// Minimal COM vtable implementation for IDropSource & IDataObject (CF_HDROP) using windows-sys.
// Note: Win32 mandates that DoDragDrop run on the STA thread owning the HWND. Zero file I/O
// runs here — only passing UTF-16 path strings in an HGLOBAL buffer.

const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010E_0000_0000_C000_000000000046);
const IID_IDROPSOURCE: GUID = GUID::from_u128(0x00000121_0000_0000_C000_000000000046);
const MK_LBUTTON: u32 = 0x0001;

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
