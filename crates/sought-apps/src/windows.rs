use crate::{AppIconSource, AppInfo, LaunchContext, LaunchOutcome};
use std::collections::HashSet;
use std::ffi::c_void;
use std::iter::once;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject, COINIT_APARTMENTTHREADED,
    COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    AssocQueryStringW, FOLDERID_AppsFolder, IAssocHandler, IEnumAssocHandlers, IEnumShellItems,
    IShellItem, SHAssocEnumHandlers, SHCreateDataObject, SHGetKnownFolderItem, SHOpenWithDialog,
    ShellExecuteExW, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE,
    ASSOCSTR_FRIENDLYAPPNAME, ASSOC_FILTER_NONE, BHID_EnumItems, ILCreateFromPathW, ILFree,
    KF_FLAG_DEFAULT, OAIF_EXEC, OPENASINFO, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SIGDN_NORMALDISPLAY, SIGDN_PARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ASFW_ANY, SW_SHOWNORMAL,
};

/// Hint Windows that the launched (or already-running) target process is allowed
/// to bring its window to the foreground.
pub(crate) fn allow_foreground_handoff() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// STA COM initialization guard for Shell API calls executed on worker threads.
struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Self {
        let hr = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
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

/// RAII guard for an `ITEMIDLIST` allocated by `ILCreateFromPathW`.
struct PidlGuard(*mut ITEMIDLIST);

impl Drop for PidlGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ILFree(Some(self.0.cast_const()));
            }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(once(0)).collect()
}

fn path_to_wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(once(0)).collect()
}

/// Take ownership of a COM-allocated `PWSTR`, convert to `String`, and free it.
unsafe fn pwstr_to_string(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { ptr.to_string().ok() };
    unsafe {
        CoTaskMemFree(Some(ptr.0.cast::<c_void>()));
    }
    s
}

fn strip_outer_quotes(s: &str) -> &str {
    s.trim().trim_matches('"')
}

fn expand_env_vars(s: &str) -> String {
    let cleaned = strip_outer_quotes(s);
    if !cleaned.contains('%') {
        return cleaned.to_string();
    }
    let src = to_wide(cleaned);
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), None) };
    if needed == 0 {
        return cleaned.to_string();
    }
    let mut buf = vec![0u16; needed as usize];
    let written = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf)) };
    if written == 0 {
        return cleaned.to_string();
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Derive a short command hint for an app ID. Returns `None` for MSIX/UWP AUMIDs.
fn command_hint_for_id(id: &str) -> Option<String> {
    if id.contains('!') {
        return None;
    }
    let p = Path::new(id);
    if p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        p.file_name().map(|n| n.to_string_lossy().into_owned())
    } else {
        None
    }
}

fn is_same_handler(id: &str, default_exe: Option<&str>, default_app_id: Option<&str>) -> bool {
    if let Some(def_id) = default_app_id
        && id.eq_ignore_ascii_case(def_id)
    {
        return true;
    }
    if let Some(def_exe) = default_exe
        && id.eq_ignore_ascii_case(def_exe)
    {
        return true;
    }
    false
}

fn assoc_query(ext: &str, assoc_str: ASSOCSTR) -> Option<String> {
    let ext_w = to_wide(ext);
    let mut len: u32 = 0;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            assoc_str,
            PCWSTR(ext_w.as_ptr()),
            PCWSTR::null(),
            None,
            &mut len,
        )
    };
    if hr.is_err() || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            assoc_str,
            PCWSTR(ext_w.as_ptr()),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
    };
    if hr.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn read_reg_string_from_key(hkey: HKEY, value_name: Option<&str>) -> Option<String> {
    let val_w = value_name.map(to_wide);
    let val_ptr = val_w
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let mut size: u32 = 0;
    let mut kind = REG_VALUE_TYPE::default();
    let status = unsafe {
        RegQueryValueExW(hkey, val_ptr, None, Some(&mut kind), None, Some(&mut size))
    };
    if status.is_err() || size == 0 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            val_ptr,
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr().cast::<u8>()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn read_reg_string(root: HKEY, subkey: &str, value_name: Option<&str>) -> Option<String> {
    let subkey_w = to_wide(subkey);
    let mut hkey = HKEY::default();
    let status =
        unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), 0, KEY_READ, &mut hkey) };
    if status.is_err() {
        return None;
    }
    let val = read_reg_string_from_key(hkey, value_name);
    let _ = unsafe { RegCloseKey(hkey) };
    val
}

fn app_info_from_exe(
    exe: PathBuf,
    friendly_name: Option<String>,
    is_default: bool,
    is_recommended: bool,
) -> AppInfo {
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| exe.to_string_lossy().into_owned());
    let name = friendly_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stem);
    let hint = exe.file_name().map(|s| s.to_string_lossy().into_owned());
    AppInfo {
        id: exe.to_string_lossy().into_owned(),
        name,
        command_hint: hint,
        icon: Some(AppIconSource::WindowsResource {
            path: exe,
            index: 0,
        }),
        is_default,
        is_recommended,
    }
}

fn resolve_app_path(exe_name: &str) -> Option<PathBuf> {
    let subkey = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe_name}");
    read_reg_string(HKEY_CURRENT_USER, &subkey, None)
        .or_else(|| read_reg_string(HKEY_LOCAL_MACHINE, &subkey, None))
        .map(|raw| PathBuf::from(expand_env_vars(&raw)))
}

fn handler_to_app_info(
    handler: &IAssocHandler,
    default_exe: Option<&str>,
    default_app_id: Option<&str>,
) -> Option<AppInfo> {
    let id = unsafe { handler.GetName().ok().and_then(|p| pwstr_to_string(p)) }?;
    if id.trim().is_empty() {
        return None;
    }
    let ui_name = unsafe { handler.GetUIName().ok().and_then(|p| pwstr_to_string(p)) }
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            Path::new(&id)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| id.clone())
        });

    let icon = unsafe {
        let mut icon_path = PWSTR::null();
        let mut icon_index: i32 = 0;
        if handler
            .GetIconLocation(&mut icon_path, &mut icon_index)
            .is_ok()
        {
            pwstr_to_string(icon_path).map(|p| AppIconSource::WindowsResource {
                path: PathBuf::from(expand_env_vars(&p)),
                index: icon_index,
            })
        } else {
            None
        }
    }
    .or_else(|| {
        if id.contains('!') {
            None
        } else {
            Some(AppIconSource::WindowsResource {
                path: PathBuf::from(&id),
                index: 0,
            })
        }
    });

    let is_default = is_same_handler(&id, default_exe, default_app_id);
    let is_recommended = is_default || unsafe { handler.IsRecommended() == S_OK };
    let command_hint = command_hint_for_id(&id);

    Some(AppInfo {
        id,
        name: ui_name,
        command_hint,
        icon,
        is_default,
        is_recommended,
    })
}

fn apps_from_open_with_list(
    dot_ext: &str,
    default_exe: Option<String>,
    default_name: Option<String>,
) -> Vec<AppInfo> {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    if let Some(exe) = default_exe {
        let key = exe.to_lowercase();
        if seen.insert(key) {
            apps.push(app_info_from_exe(
                PathBuf::from(exe),
                default_name,
                true,
                true,
            ));
        }
    }

    let open_with_key = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{dot_ext}\OpenWithList"
    );
    let subkey_w = to_wide(&open_with_key);
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    }
    .is_ok()
    {
        if let Some(mru) = read_reg_string_from_key(hkey, Some("MRUList")) {
            for ch in mru.chars() {
                let name = ch.to_string();
                if let Some(exe_name) = read_reg_string_from_key(hkey, Some(&name)) {
                    let full = resolve_app_path(&exe_name)
                        .unwrap_or_else(|| PathBuf::from(expand_env_vars(&exe_name)));
                    let key = full.to_string_lossy().to_lowercase();
                    if seen.insert(key) {
                        apps.push(app_info_from_exe(full, None, false, true));
                    }
                }
            }
        }
        let _ = unsafe { RegCloseKey(hkey) };
    }

    apps
}

/// Enumerate all registered handlers for `path`'s extension using `SHAssocEnumHandlers`
/// with `ASSOC_FILTER_NONE` (including both Win32 and MSIX/UWP apps).
pub fn apps_for_file(path: &Path) -> Vec<AppInfo> {
    let _com = ComGuard::init();

    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return Vec::new();
    };
    let dot_ext = format!(".{ext}");
    let default_exe = assoc_query(&dot_ext, ASSOCSTR_EXECUTABLE);
    let default_app_id = assoc_query(&dot_ext, ASSOCSTR_APPID);
    let default_name = assoc_query(&dot_ext, ASSOCSTR_FRIENDLYAPPNAME);

    let dot_ext_w = to_wide(&dot_ext);
    let enum_res: windows::core::Result<IEnumAssocHandlers> =
        unsafe { SHAssocEnumHandlers(PCWSTR(dot_ext_w.as_ptr()), ASSOC_FILTER_NONE) };

    if let Ok(enumerator) = enum_res {
        let mut apps = Vec::new();
        let mut seen = HashSet::new();
        let mut fetched = 0u32;
        let mut slot: [Option<IAssocHandler>; 1] = [None];

        while unsafe { enumerator.Next(&mut slot, Some(&mut fetched)) == S_OK } && fetched > 0 {
            if let Some(handler) = slot[0].take()
                && let Some(info) =
                    handler_to_app_info(&handler, default_exe.as_deref(), default_app_id.as_deref())
            {
                let key = info.id.to_lowercase();
                if seen.insert(key) {
                    apps.push(info);
                }
            }
            fetched = 0;
        }

        if !apps.is_empty() {
            // Ensure default handler is first, then recommended handlers, then others.
            apps.sort_by(|a, b| {
                b.is_default
                    .cmp(&a.is_default)
                    .then_with(|| b.is_recommended.cmp(&a.is_recommended))
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            return apps;
        }
    }

    apps_from_open_with_list(&dot_ext, default_exe, default_name)
}

fn collect_apps_folder(seen: &mut HashSet<String>, out: &mut Vec<AppInfo>) {
    let Ok(folder): windows::core::Result<IShellItem> =
        (unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) })
    else {
        return;
    };
    let Ok(enumerator): windows::core::Result<IEnumShellItems> =
        (unsafe { folder.BindToHandler(None, &BHID_EnumItems) })
    else {
        return;
    };

    let mut fetched = 0u32;
    let mut slot: [Option<IShellItem>; 1] = [None];
    while unsafe { enumerator.Next(&mut slot, Some(&mut fetched)) == S_OK } && fetched > 0 {
        if let Some(item) = slot[0].take() {
            let name = unsafe {
                item.GetDisplayName(SIGDN_NORMALDISPLAY)
                    .ok()
                    .and_then(|p| pwstr_to_string(p))
            };
            let id = unsafe {
                item.GetDisplayName(SIGDN_PARSING)
                    .ok()
                    .and_then(|p| pwstr_to_string(p))
            };
            if let (Some(name), Some(id)) = (name, id)
                && !name.trim().is_empty()
                && !id.trim().is_empty()
            {
                let key = id.to_lowercase();
                if seen.insert(key) {
                    let command_hint = command_hint_for_id(&id);
                    let icon = if id.contains('!') {
                        None
                    } else {
                        Some(AppIconSource::WindowsResource {
                            path: PathBuf::from(&id),
                            index: 0,
                        })
                    };
                    out.push(AppInfo {
                        id,
                        name,
                        command_hint,
                        icon,
                        is_default: false,
                        is_recommended: false,
                    });
                }
            }
        }
        fetched = 0;
    }
}

/// Enumerate all installed desktop and MSIX/UWP applications via `FOLDERID_AppsFolder`,
/// merged with `App Paths` registry entries for CLI/portable tools.
pub fn all_apps() -> Vec<AppInfo> {
    let _com = ComGuard::init();

    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    collect_apps_folder(&mut seen, &mut apps);

    let subkey = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
    let subkey_w = to_wide(subkey);

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut hkey = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), 0, KEY_READ, &mut hkey) }
            .is_err()
        {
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
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            if status.is_err() {
                break;
            }
            index += 1;
            let exe_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let entry_key = format!(r"{subkey}\{exe_name}");
            if let Some(exe_path) = read_reg_string(root, &entry_key, None) {
                let cleaned = expand_env_vars(&exe_path);
                let key = cleaned.to_lowercase();
                if seen.insert(key) {
                    apps.push(app_info_from_exe(PathBuf::from(cleaned), None, false, false));
                }
            }
        }
        let _ = unsafe { RegCloseKey(hkey) };
    }

    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// Open a file or URL using Win32 `ShellExecuteExW` directly (avoiding intermediate shells).
pub fn open_default(path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    let _com = ComGuard::init();
    allow_foreground_handoff();

    let file_w = path_to_wide(path);
    let dir_w = path.parent().map(path_to_wide);

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: ctx
            .owner_hwnd
            .map_or(HWND::default(), |h| HWND(h as *mut c_void)),
        lpVerb: w!("open"),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpDirectory: dir_w
            .as_ref()
            .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };

    unsafe { ShellExecuteExW(&mut sei) }
        .map_err(|err| format!("Cannot open '{}': {err}", path.display()))?;
    if !sei.hProcess.is_invalid() && !sei.hProcess.0.is_null() {
        let _ = unsafe { CloseHandle(sei.hProcess) };
    }
    Ok(LaunchOutcome::default())
}

fn invoke_assoc_handler(app_id: &str, path: &Path) -> Option<Result<(), String>> {
    let ext = path.extension().and_then(|e| e.to_str())?;
    let dot_ext_w = to_wide(&format!(".{ext}"));
    let enumerator: IEnumAssocHandlers =
        unsafe { SHAssocEnumHandlers(PCWSTR(dot_ext_w.as_ptr()), ASSOC_FILTER_NONE) }.ok()?;

    let mut fetched = 0u32;
    let mut slot: [Option<IAssocHandler>; 1] = [None];
    while unsafe { enumerator.Next(&mut slot, Some(&mut fetched)) == S_OK } && fetched > 0 {
        if let Some(handler) = slot[0].take() {
            let name = unsafe { handler.GetName().ok().and_then(|p| pwstr_to_string(p)) };
            if name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(app_id))
            {
                let path_w = path_to_wide(path);
                let pidl = unsafe { ILCreateFromPathW(PCWSTR(path_w.as_ptr())) };
                if pidl.is_null() {
                    return Some(Err(format!(
                        "Cannot create shell item ID for '{}'",
                        path.display()
                    )));
                }
                let _pidl_guard = PidlGuard(pidl);
                let pidls = [pidl.cast_const()];
                let data_obj: IDataObject =
                    match unsafe { SHCreateDataObject(None, Some(&pidls), None) } {
                        Ok(obj) => obj,
                        Err(err) => {
                            return Some(Err(format!(
                                "Cannot prepare file '{}' for launch: {err}",
                                path.display()
                            )));
                        }
                    };
                let res = unsafe { handler.Invoke(&data_obj) }
                    .map_err(|err| format!("Cannot launch '{app_id}': {err}"));
                return Some(res);
            }
        }
        fetched = 0;
    }

    None
}

/// Launch `path` using `app_id`. Prefers `IAssocHandler::Invoke` (supporting Win32, DDE,
/// and MSIX/UWP handlers) and falls back to spawning an executable directly.
pub fn launch_app(app_id: &str, path: &Path, _ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    let _com = ComGuard::init();
    allow_foreground_handoff();

    if let Some(res) = invoke_assoc_handler(app_id, path) {
        return res.map(|()| LaunchOutcome::default());
    }

    let resolved = expand_env_vars(app_id);
    let mut cmd = Command::new(&resolved);
    cmd.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(parent) = path.parent() {
        cmd.current_dir(parent);
    }
    cmd.spawn()
        .map(|_| LaunchOutcome::default())
        .map_err(|err| format!("Cannot launch '{app_id}': {err}"))
}

/// Open the native Windows "Open with" chooser dialog, parented to `owner_hwnd` if provided.
pub fn open_system_default_chooser(path: &Path, owner_hwnd: Option<isize>) -> Result<(), String> {
    let _com = ComGuard::init();

    let wide = path_to_wide(path);
    let info = OPENASINFO {
        pcszFile: PCWSTR(wide.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_EXEC,
    };
    let hwnd = owner_hwnd.map_or(HWND::default(), |h| HWND(h as *mut c_void));
    if let Err(err) = unsafe { SHOpenWithDialog(hwnd, &info) }
        && err.code() != ERROR_CANCELLED.to_hresult()
    {
        return Err(format!("Cannot open Windows chooser: {err}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_outer_quotes_trims_whitespace_and_quotes() {
        assert_eq!(strip_outer_quotes(r#" "C:\App\foo.exe" "#), r"C:\App\foo.exe");
        assert_eq!(strip_outer_quotes(r"C:\App\foo.exe"), r"C:\App\foo.exe");
    }

    #[test]
    fn command_hint_for_id_skips_aumids() {
        assert_eq!(
            command_hint_for_id("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"),
            None
        );
        assert_eq!(
            command_hint_for_id(r"C:\Program Files\App\editor.exe"),
            Some("editor.exe".to_string())
        );
    }

    #[test]
    fn is_same_handler_matches_case_insensitively() {
        assert!(is_same_handler(
            r"C:\Windows\notepad.exe",
            Some(r"c:\windows\NOTEPAD.EXE"),
            None
        ));
        assert!(is_same_handler(
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
            None,
            Some("microsoft.windowsnotepad_8wekyb3d8bbwe!app")
        ));
        assert!(!is_same_handler(
            r"C:\Windows\notepad.exe",
            Some(r"C:\Windows\write.exe"),
            None
        ));
    }
}
