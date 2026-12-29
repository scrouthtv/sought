use crate::{
    disambiguate_labels, format_drive_label, home_drive_entry, sort_drives, DriveChangeEvent,
    DriveId, DriveInfo, DriveKind, DriveListOptions, DriveManager, DriveState, DriveTarget,
    DriveWatcher,
};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDiskFreeSpaceExW,
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, GetVolumePathNamesForVolumeNameW,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_STORAGE_EJECT_MEDIA,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW,
    RegisterClassW, TranslateMessage, HWND_MESSAGE, MSG, WM_DEVICECHANGE, WM_QUIT, WNDCLASSW,
};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;
const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemDriveManager;

impl SystemDriveManager {
    pub fn new() -> Self {
        Self
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end])
        .to_string_lossy()
        .into_owned()
}

fn query_volume_info(root: &str) -> (Option<String>, Option<String>) {
    let wide = to_wide(root);
    let mut vol_name = [0u16; 260];
    let mut fs_name = [0u16; 260];
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            vol_name.as_mut_ptr(),
            vol_name.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    };
    if ok == 0 {
        return (None, None);
    }
    let vl = from_wide(&vol_name);
    let fs = from_wide(&fs_name);
    (
        if vl.is_empty() { None } else { Some(vl) },
        if fs.is_empty() { None } else { Some(fs) },
    )
}

fn query_disk_space(root: &str) -> (Option<u64>, Option<u64>) {
    let wide = to_wide(root);
    let mut avail = 0u64;
    let mut total = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut avail,
            &mut total,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        (None, None)
    } else {
        (Some(total), Some(avail))
    }
}

struct WinDriveWatcher {
    stop: Arc<AtomicBool>,
    hwnd: isize,
}

impl Drop for WinDriveWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if self.hwnd != 0 {
            unsafe {
                PostMessageW(self.hwnd as _, WM_QUIT, 0, 0);
            }
        }
    }
}

impl DriveWatcher for WinDriveWatcher {}

type WatchCallback = Box<dyn Fn(DriveChangeEvent) + Send + Sync>;

static GLOBAL_WATCH_CB: std::sync::Mutex<Option<WatchCallback>> = std::sync::Mutex::new(None);

unsafe extern "system" fn wnd_proc(
    hwnd: *mut std::ffi::c_void,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DEVICECHANGE
        && (wparam == DBT_DEVICEARRIVAL || wparam == DBT_DEVICEREMOVECOMPLETE)
        && let Ok(guard) = GLOBAL_WATCH_CB.lock()
        && let Some(ref cb) = *guard
    {
        cb(DriveChangeEvent::Changed);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

impl DriveManager for SystemDriveManager {
    fn list_drives(&self, opts: &DriveListOptions) -> Result<Vec<DriveInfo>, String> {
        let mut out = Vec::new();
        if opts.show_home
            && let Some(home) = home_drive_entry()
            && !home.is_hidden_by(&opts.hidden_mounts)
        {
            out.push(home);
        }

        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let root = format!("{letter}:\\");
            let wide = to_wide(&root);
            let dtype = unsafe { GetDriveTypeW(wide.as_ptr()) };
            let kind = match dtype {
                DRIVE_REMOVABLE => DriveKind::Removable,
                DRIVE_FIXED => DriveKind::Internal,
                DRIVE_REMOTE => DriveKind::Network,
                DRIVE_CDROM => DriveKind::Optical,
                DRIVE_RAMDISK => DriveKind::Virtual,
                _ => continue,
            };
            let (volume_label, fs_type) = query_volume_info(&root);
            let (total_bytes, available_bytes) = query_disk_space(&root);
            let mp = PathBuf::from(&root);
            let label = format_drive_label(
                kind,
                Some(&mp),
                volume_label.as_deref(),
                None,
                total_bytes,
            );
            let removable = matches!(kind, DriveKind::Removable | DriveKind::Optical);
            let info = DriveInfo {
                id: DriveId(root.clone()),
                label,
                volume_label,
                kind,
                state: DriveState::Mounted {
                    mount_point: mp.clone(),
                },
                target: Some(DriveTarget::Local(mp)),
                device: Some(format!("{letter}:")),
                fs_type,
                total_bytes,
                available_bytes,
                is_removable: removable,
                can_mount: false,
                can_unmount: false,
                can_eject: removable,
                hint_ignore: false,
            };
            if !info.is_hidden_by(&opts.hidden_mounts) {
                out.push(info);
            }
        }

        // Unmounted volumes (no assigned drive letter or mount path)
        if opts.show_unmounted {
            let mut vol_buf = [0u16; 260];
            let handle = unsafe { FindFirstVolumeW(vol_buf.as_mut_ptr(), vol_buf.len() as u32) };
            if handle != INVALID_HANDLE_VALUE {
                loop {
                    let vol_name = from_wide(&vol_buf);
                    let wide_vol = to_wide(&vol_name);
                    let mut path_names = [0u16; 512];
                    let mut ret_len = 0u32;
                    let ok = unsafe {
                        GetVolumePathNamesForVolumeNameW(
                            wide_vol.as_ptr(),
                            path_names.as_mut_ptr(),
                            path_names.len() as u32,
                            &mut ret_len,
                        )
                    };
                    if ok != 0 && path_names[0] == 0 {
                        let (volume_label, fs_type) = query_volume_info(&vol_name);
                        let label = format_drive_label(
                            DriveKind::Internal,
                            None,
                            volume_label.as_deref(),
                            Some(&vol_name),
                            None,
                        );
                        let info = DriveInfo {
                            id: DriveId(vol_name.clone()),
                            label,
                            volume_label,
                            kind: DriveKind::Internal,
                            state: DriveState::Unmounted,
                            target: None,
                            device: Some(vol_name),
                            fs_type,
                            total_bytes: None,
                            available_bytes: None,
                            is_removable: false,
                            can_mount: false,
                            can_unmount: false,
                            can_eject: false,
                            hint_ignore: false,
                        };
                        if !info.is_hidden_by(&opts.hidden_mounts) {
                            out.push(info);
                        }
                    }
                    let next = unsafe {
                        FindNextVolumeW(handle, vol_buf.as_mut_ptr(), vol_buf.len() as u32)
                    };
                    if next == 0 {
                        break;
                    }
                }
                unsafe {
                    FindVolumeClose(handle);
                }
            }
        }

        disambiguate_labels(&mut out);
        sort_drives(&mut out);
        Ok(out)
    }

    fn mount(&self, _id: &DriveId) -> Result<PathBuf, String> {
        Err("Mounting unlettered volumes requires administrator privileges on Windows".to_string())
    }

    fn unmount(&self, id: &DriveId) -> Result<(), String> {
        self.eject(id)
    }

    fn eject(&self, id: &DriveId) -> Result<(), String> {
        let letter = id
            .0
            .chars()
            .next()
            .filter(|c| c.is_ascii_alphabetic())
            .ok_or_else(|| "Invalid drive letter for eject".to_string())?;
        let dev_path = to_wide(&format!("\\\\.\\{letter}:"));
        let handle = unsafe {
            CreateFileW(
                dev_path.as_ptr(),
                0x8000_0000 | 0x4000_0000, // GENERIC_READ | GENERIC_WRITE
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(format!("Cannot open {letter}: for eject"));
        }
        let mut bytes = 0u32;
        unsafe {
            DeviceIoControl(
                handle,
                FSCTL_LOCK_VOLUME,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes,
                std::ptr::null_mut(),
            );
            DeviceIoControl(
                handle,
                FSCTL_DISMOUNT_VOLUME,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes,
                std::ptr::null_mut(),
            );
            let ok = DeviceIoControl(
                handle,
                IOCTL_STORAGE_EJECT_MEDIA,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes,
                std::ptr::null_mut(),
            );
            CloseHandle(handle);
            if ok == 0 {
                return Err(format!("Failed to eject {letter}:"));
            }
        }
        Ok(())
    }

    fn watch(
        &self,
        on_change: Box<dyn Fn(DriveChangeEvent) + Send + Sync>,
    ) -> Result<Option<Box<dyn DriveWatcher>>, String> {
        if let Ok(mut guard) = GLOBAL_WATCH_CB.lock() {
            *guard = Some(on_change);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel::<isize>();

        thread::Builder::new()
            .name("sought-drives-watch".to_string())
            .spawn(move || unsafe {
                let class_name = to_wide("SoughtDriveWatchClass");
                let hinst = GetModuleHandleW(std::ptr::null());
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: hinst,
                    lpszClassName: class_name.as_ptr(),
                    ..std::mem::zeroed()
                };
                RegisterClassW(&wc);
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null(),
                );
                let _ = tx.send(hwnd as isize);
                if hwnd.is_null() {
                    return;
                }
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .map_err(|e| format!("Failed to spawn drive watcher: {e}"))?;

        let hwnd = rx.recv().unwrap_or(0);
        Ok(Some(Box::new(WinDriveWatcher { stop, hwnd })))
    }
}
