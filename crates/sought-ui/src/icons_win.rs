use iced::widget::image;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{S_FALSE, S_OK};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::UI::Controls::{ImageList_GetIcon, ILD_TRANSPARENT};
use windows_sys::Win32::UI::Shell::{
    SHDefExtractIconW, SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_JUMBO,
};
use windows_sys::core::GUID;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Self {
        let hr = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        Self {
            should_uninit: hr == S_OK || hr == S_FALSE,
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct GdiObjectGuard(HBITMAP);

impl Drop for GdiObjectGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0 as _);
            }
        }
    }
}

/// Extract an icon by path and index (or negative resource ID) via `SHDefExtractIconW`,
/// falling back to `extract_shell_icon` when extraction fails.
pub fn extract_resource_icon(path: &Path, index: i32, desired_px: u16) -> Option<image::Handle> {
    let _com_guard = ComGuard::init();
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut h_icon: HICON = std::ptr::null_mut();
    let size = u32::from(desired_px);
    let hr = unsafe {
        SHDefExtractIconW(
            wide.as_ptr(),
            index,
            0,
            &mut h_icon,
            std::ptr::null_mut(),
            size,
        )
    };
    if hr == S_OK && !h_icon.is_null() {
        return unsafe { hicon_to_rgba(h_icon) };
    }
    extract_shell_icon(path, desired_px)
}

unsafe fn hicon_to_rgba(h_icon: HICON) -> Option<image::Handle> {
    unsafe {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(h_icon, &mut info) == 0 {
            DestroyIcon(h_icon);
            return None;
        }
        let _mask_guard = GdiObjectGuard(info.hbmMask);
        let _color_guard = GdiObjectGuard(info.hbmColor);

        let target_bmp = if info.hbmColor.is_null() {
            info.hbmMask
        } else {
            info.hbmColor
        };

        let mut bmp: BITMAP = std::mem::zeroed();
        if GetObjectW(
            target_bmp as _,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bmp as *mut _ as *mut _,
        ) == 0
        {
            DestroyIcon(h_icon);
            return None;
        }

        let width = bmp.bmWidth;
        let height = if info.hbmColor.is_null() {
            (bmp.bmHeight / 2).abs()
        } else {
            bmp.bmHeight.abs()
        };
        if width <= 0 || height <= 0 {
            DestroyIcon(h_icon);
            return None;
        }

        let pixel_count = (width * height) as usize;
        let mut bgra = vec![0u8; pixel_count * 4];
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed(); 1],
        };

        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        if hdc.is_null() {
            DestroyIcon(h_icon);
            return None;
        }

        let ok = GetDIBits(
            hdc,
            target_bmp,
            0,
            height as u32,
            bgra.as_mut_ptr().cast(),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        DeleteDC(hdc);
        DestroyIcon(h_icon);

        if ok == 0 {
            return None;
        }

        // Convert BGRA -> RGBA.
        for chunk in bgra.as_chunks_mut::<4>().0 {
            chunk.swap(0, 2);
        }

        Some(image::Handle::from_rgba(width as u32, height as u32, bgra))
    }
}

/// Extract the native Windows Shell icon (including Windows 11 special folders like
/// Documents, Downloads, OneDrive, and file associations) as a 32-bit RGBA `image::Handle`.
///
/// Requests `SHIL_JUMBO` (256×256) when `desired_px > 48`, `SHIL_EXTRALARGE` (48×48) when
/// `desired_px > 32`, and `SHGFI_LARGEICON` (32×32) otherwise — falling back to
/// `SHGFI_LARGEICON` if `SHGetImageList` fails.
pub fn extract_shell_icon(path: &Path, desired_px: u16) -> Option<image::Handle> {
    let _com_guard = ComGuard::init();

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut h_icon = std::ptr::null_mut();

        if desired_px > 32 {
            let mut shfi: SHFILEINFOW = std::mem::zeroed();
            let res = SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &mut shfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX,
            );
            if res != 0 {
                // IID_IImageList: {46EB5926-582E-4017-9FDF-E8998DAA0950}
                const IID_IIMAGELIST: GUID = GUID::from_u128(0x46eb5926_582e_4017_9fdf_e8998daa0950);
                let shil = if desired_px > 48 {
                    SHIL_JUMBO
                } else {
                    SHIL_EXTRALARGE
                };
                let mut himl = std::ptr::null_mut();
                if SHGetImageList(shil as i32, &IID_IIMAGELIST, &mut himl) == S_OK
                    && !himl.is_null()
                {
                    h_icon = ImageList_GetIcon(himl as _, shfi.iIcon, ILD_TRANSPARENT);
                }
            }
        }

        if h_icon.is_null() {
            let mut shfi: SHFILEINFOW = std::mem::zeroed();
            let res = SHGetFileInfoW(
                wide.as_ptr(),
                0,
                &mut shfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if res == 0 || shfi.hIcon.is_null() {
                return None;
            }
            h_icon = shfi.hIcon;
        }
        hicon_to_rgba(h_icon)
    }
}
