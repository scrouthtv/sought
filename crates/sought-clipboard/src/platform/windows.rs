use crate::image_conv;
use crate::uri::extract_cf_html_fragment;
use crate::{ClipboardContent, ClipboardData, ClipboardDataKind, ClipboardFiles, FileTransferKind};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::ptr;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows_sys::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};

const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> Result<Self, String> {
        for _ in 0..10 {
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                return Ok(Self);
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err("Failed to open Windows clipboard".to_string())
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn register_format(name: &str) -> u32 {
    let w = wide_null(name);
    unsafe { RegisterClipboardFormatW(w.as_ptr()) }
}

fn alloc_hglobal(bytes: &[u8]) -> Result<HGLOBAL, String> {
    let h = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
    if h.is_null() {
        return Err("GlobalAlloc failed".to_string());
    }
    let ptr = unsafe { GlobalLock(h) } as *mut u8;
    if ptr.is_null() {
        return Err("GlobalLock failed".to_string());
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        GlobalUnlock(h);
    }
    Ok(h)
}

fn read_hglobal(handle: HANDLE) -> Option<Vec<u8>> {
    if handle.is_null() {
        return None;
    }
    let size = unsafe { GlobalSize(handle as HGLOBAL) };
    if size == 0 {
        return None;
    }
    let ptr = unsafe { GlobalLock(handle as HGLOBAL) } as *const u8;
    if ptr.is_null() {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, size).to_vec() };
    unsafe {
        GlobalUnlock(handle as HGLOBAL);
    }
    Some(bytes)
}

pub fn set_files(paths: &[PathBuf], kind: FileTransferKind) -> Result<(), String> {
    let _guard = ClipboardGuard::open()?;
    unsafe {
        EmptyClipboard();
    }

    let header_len = std::mem::size_of::<DROPFILES>();
    let mut wide_paths = Vec::new();
    for p in paths {
        wide_paths.extend(p.as_os_str().encode_wide());
        wide_paths.push(0);
    }
    wide_paths.push(0);

    let mut buf = vec![0u8; header_len + wide_paths.len() * 2];
    let header = DROPFILES {
        pFiles: header_len as u32,
        pt: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
        fNC: 0,
        fWide: 1,
    };
    unsafe {
        ptr::write_unaligned(buf.as_mut_ptr() as *mut DROPFILES, header);
        ptr::copy_nonoverlapping(
            wide_paths.as_ptr() as *const u8,
            buf.as_mut_ptr().add(header_len),
            wide_paths.len() * 2,
        );
    }

    let hdrop = alloc_hglobal(&buf)?;
    if unsafe { SetClipboardData(CF_HDROP as u32, hdrop as HANDLE) }.is_null() {
        return Err("SetClipboardData(CF_HDROP) failed".to_string());
    }

    let drop_effect_fmt = register_format("Preferred DropEffect");
    let effect = if kind == FileTransferKind::Cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    let h_effect = alloc_hglobal(&effect.to_le_bytes())?;
    unsafe {
        SetClipboardData(drop_effect_fmt, h_effect as HANDLE);
    }

    Ok(())
}

pub fn set_text(text: &str) -> Result<(), String> {
    let _guard = ClipboardGuard::open()?;
    unsafe {
        EmptyClipboard();
    }
    let wide = wide_null(text);
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let h = alloc_hglobal(bytes)?;
    if unsafe { SetClipboardData(CF_UNICODETEXT as u32, h as HANDLE) }.is_null() {
        unsafe {
            GlobalFree(h);
        }
        return Err("SetClipboardData(CF_UNICODETEXT) failed".to_string());
    }
    Ok(())
}

pub fn set_image_png(png_bytes: &[u8]) -> Result<(), String> {
    let dib_bytes = image_conv::png_to_dib(png_bytes).ok();
    let _guard = ClipboardGuard::open()?;
    unsafe {
        EmptyClipboard();
    }

    let mut wrote_any = false;
    let png_fmt = register_format("PNG");
    if png_fmt != 0 {
        let h_png = alloc_hglobal(png_bytes)?;
        if !unsafe { SetClipboardData(png_fmt, h_png as HANDLE) }.is_null() {
            wrote_any = true;
        } else {
            unsafe {
                GlobalFree(h_png);
            }
        }
    }

    if let Some(dib) = dib_bytes {
        let h_dib = alloc_hglobal(&dib)?;
        if !unsafe { SetClipboardData(CF_DIB as u32, h_dib as HANDLE) }.is_null() {
            wrote_any = true;
        } else {
            unsafe {
                GlobalFree(h_dib);
            }
        }
    }

    if !wrote_any {
        return Err("SetClipboardData(PNG/CF_DIB) failed".to_string());
    }
    Ok(())
}

pub fn clear() -> Result<(), String> {
    let _guard = ClipboardGuard::open()?;
    unsafe {
        EmptyClipboard();
    }
    Ok(())
}

pub fn read() -> Result<ClipboardContent, String> {
    let _guard = ClipboardGuard::open()?;

    // 1. Files (CF_HDROP + Preferred DropEffect)
    if unsafe { IsClipboardFormatAvailable(CF_HDROP as u32) } != 0 {
        let handle = unsafe { GetClipboardData(CF_HDROP as u32) };
        if !handle.is_null() {
            let hdrop = handle as HDROP;
            let count = unsafe { DragQueryFileW(hdrop, u32::MAX, ptr::null_mut(), 0) };
            let mut paths = Vec::with_capacity(count as usize);
            for i in 0..count {
                let len = unsafe { DragQueryFileW(hdrop, i, ptr::null_mut(), 0) };
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                unsafe { DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1) };
                paths.push(PathBuf::from(OsString::from_wide(&buf[..len as usize])));
            }
            if !paths.is_empty() {
                let drop_effect_fmt = register_format("Preferred DropEffect");
                let kind = if unsafe { IsClipboardFormatAvailable(drop_effect_fmt) } != 0
                    && let Some(bytes) = read_hglobal(unsafe { GetClipboardData(drop_effect_fmt) })
                    && bytes.len() >= 4
                    && (u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) & DROPEFFECT_MOVE) != 0
                {
                    FileTransferKind::Cut
                } else {
                    FileTransferKind::Copy
                };
                return Ok(ClipboardContent::Files(ClipboardFiles { kind, paths }));
            }
        }
    }

    // 2. Images ("PNG" > CF_DIBV5 > CF_DIB)
    let png_fmt = register_format("PNG");
    if unsafe { IsClipboardFormatAvailable(png_fmt) } != 0
        && let Some(bytes) = read_hglobal(unsafe { GetClipboardData(png_fmt) })
        && !bytes.is_empty()
    {
        return Ok(ClipboardContent::Data(ClipboardData::new(
            ClipboardDataKind::Png,
            bytes,
        )));
    }
    for fmt in [CF_DIBV5 as u32, CF_DIB as u32] {
        if unsafe { IsClipboardFormatAvailable(fmt) } != 0
            && let Some(bytes) = read_hglobal(unsafe { GetClipboardData(fmt) })
            && let Ok((png, dims)) = image_conv::dib_to_png(&bytes)
        {
            return Ok(ClipboardContent::Data(ClipboardData::with_dimensions(
                ClipboardDataKind::Png,
                png,
                Some(dims),
            )));
        }
    }

    // 3. Text / HTML
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) } != 0
        && let Some(bytes) = read_hglobal(unsafe { GetClipboardData(CF_UNICODETEXT as u32) })
        && bytes.len() >= 2
    {
        let u16s: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .take_while(|&c| c != 0)
            .collect();
        let text = String::from_utf16_lossy(&u16s);
        if !text.is_empty() {
            return Ok(ClipboardContent::Data(ClipboardData::new(
                ClipboardDataKind::Text,
                text.into_bytes(),
            )));
        }
    }

    let html_fmt = register_format("HTML Format");
    if unsafe { IsClipboardFormatAvailable(html_fmt) } != 0
        && let Some(bytes) = read_hglobal(unsafe { GetClipboardData(html_fmt) })
    {
        let raw = String::from_utf8_lossy(&bytes);
        let fragment = extract_cf_html_fragment(raw.trim_end_matches('\0'));
        if !fragment.is_empty() {
            return Ok(ClipboardContent::Data(ClipboardData::new(
                ClipboardDataKind::Html,
                fragment.into_bytes(),
            )));
        }
    }

    Ok(ClipboardContent::Empty)
}
