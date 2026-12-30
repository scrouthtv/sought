use crate::{AppIconSource, AppInfo};
use std::collections::HashSet;
use std::iter::once;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows_sys::Win32::UI::Shell::{
    AssocQueryStringW, SHOpenWithDialog, ASSOCF_NONE, ASSOCSTR_EXECUTABLE,
    ASSOCSTR_FRIENDLYAPPNAME, OAIF_EXEC, OPENASINFO,
};

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(once(0)).collect()
}

fn assoc_query(ext: &str, assoc_str: i32) -> Option<String> {
    let ext_w = to_wide(ext);
    let mut len: u32 = 0;
    let hr = unsafe { AssocQueryStringW(ASSOCF_NONE, assoc_str, ext_w.as_ptr(), std::ptr::null(), std::ptr::null_mut(), &mut len) };
    if hr < 0 || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let hr = unsafe { AssocQueryStringW(ASSOCF_NONE, assoc_str, ext_w.as_ptr(), std::ptr::null(), buf.as_mut_ptr(), &mut len) };
    if hr < 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn read_reg_string(root: HKEY, subkey: &str, value_name: Option<&str>) -> Option<String> {
    let subkey_w = to_wide(subkey);
    let mut hkey: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) } != 0 {
        return None;
    }
    let val_w = value_name.map(to_wide);
    let val_ptr = val_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
    let mut size: u32 = 0;
    let mut kind: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            val_ptr,
            std::ptr::null(),
            &mut kind,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status != 0 || size == 0 {
        unsafe { RegCloseKey(hkey) };
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            val_ptr,
            std::ptr::null(),
            &mut kind,
            buf.as_mut_ptr() as *mut u8,
            &mut size,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if status != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn app_info_from_exe(exe: PathBuf, friendly_name: Option<String>, is_default: bool, is_recommended: bool) -> AppInfo {
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| exe.to_string_lossy().into_owned());
    let name = friendly_name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| stem.clone());
    let hint = exe.file_name().map(|s| s.to_string_lossy().into_owned());
    AppInfo {
        id: exe.to_string_lossy().into_owned(),
        name,
        command_hint: hint,
        icon: Some(AppIconSource::WindowsResource { path: exe, index: 0 }),
        is_default,
        is_recommended,
    }
}

pub fn apps_for_file(path: &Path) -> Vec<AppInfo> {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return Vec::new();
    };
    let dot_ext = format!(".{ext}");
    let default_exe = assoc_query(&dot_ext, ASSOCSTR_EXECUTABLE);
    let default_name = assoc_query(&dot_ext, ASSOCSTR_FRIENDLYAPPNAME);

    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    if let Some(exe) = default_exe {
        let key = exe.to_lowercase();
        if seen.insert(key) {
            apps.push(app_info_from_exe(PathBuf::from(exe), default_name, true, true));
        }
    }

    let open_with_key = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{dot_ext}\OpenWithList"
    );
    let subkey_w = to_wide(&open_with_key);
    let mut hkey: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) } == 0 {
        if let Some(mru) = read_reg_string(HKEY_CURRENT_USER, &open_with_key, Some("MRUList")) {
            for ch in mru.chars() {
                let name = ch.to_string();
                if let Some(exe_name) = read_reg_string(HKEY_CURRENT_USER, &open_with_key, Some(&name)) {
                    let full = resolve_app_path(&exe_name).unwrap_or_else(|| PathBuf::from(&exe_name));
                    let key = full.to_string_lossy().to_lowercase();
                    if seen.insert(key) {
                        apps.push(app_info_from_exe(full, None, false, true));
                    }
                }
            }
        }
        unsafe { RegCloseKey(hkey) };
    }

    apps
}

fn resolve_app_path(exe_name: &str) -> Option<PathBuf> {
    let subkey = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe_name}");
    read_reg_string(HKEY_CURRENT_USER, &subkey, None)
        .or_else(|| read_reg_string(HKEY_LOCAL_MACHINE, &subkey, None))
        .map(PathBuf::from)
}

pub fn all_apps() -> Vec<AppInfo> {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    let subkey = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
    let subkey_w = to_wide(subkey);

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut hkey: HKEY = std::ptr::null_mut();
        if unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) } != 0 {
            continue;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status != 0 {
                break;
            }
            index += 1;
            let exe_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let entry_key = format!(r"{subkey}\{exe_name}");
            if let Some(exe_path) = read_reg_string(root, &entry_key, None) {
                let cleaned = exe_path.trim_matches('"').to_string();
                let key = cleaned.to_lowercase();
                if seen.insert(key) {
                    apps.push(app_info_from_exe(PathBuf::from(cleaned), None, false, false));
                }
            }
        }
        unsafe { RegCloseKey(hkey) };
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

pub fn launch_app(app_id: &str, path: &Path) -> Result<(), String> {
    Command::new(app_id)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Cannot launch '{app_id}': {err}"))
}

pub fn open_system_default_chooser(path: &Path) -> Result<(), String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(once(0)).collect();
    let info = OPENASINFO {
        pcszFile: wide.as_ptr(),
        pcszClass: std::ptr::null(),
        oaifInFlags: OAIF_EXEC,
    };
    let hr = unsafe { SHOpenWithDialog(std::ptr::null_mut(), &info) };
    // ERROR_CANCELLED (0x800704C7) is normal when the user dismisses the dialog.
    if hr < 0 && hr != -2147023673 {
        return Err(format!("Cannot open Windows chooser (HRESULT 0x{hr:08X})"));
    }
    Ok(())
}
