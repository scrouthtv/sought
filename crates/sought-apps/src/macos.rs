use crate::{AppIconSource, AppInfo};
use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSError, NSString, NSURL};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

fn url_to_path(url: &NSURL) -> Option<PathBuf> {
    let p = url.path()?;
    Some(PathBuf::from(p.to_string()))
}

fn app_info_from_bundle(bundle: PathBuf, is_default: bool, is_recommended: bool) -> AppInfo {
    let name = bundle
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| bundle.to_string_lossy().into_owned());
    let id = bundle.to_string_lossy().into_owned();
    AppInfo {
        id,
        name,
        command_hint: None,
        icon: Some(AppIconSource::BundlePath(bundle)),
        is_default,
        is_recommended,
    }
}

pub fn apps_for_file(path: &Path) -> Vec<AppInfo> {
    let Some(path_str) = path.to_str() else {
        return Vec::new();
    };
    let ns_path = NSString::from_str(path_str);
    let file_url = NSURL::fileURLWithPath(&ns_path);
    let ws = NSWorkspace::sharedWorkspace();

    let default_path = ws.URLForApplicationToOpenURL(&file_url).and_then(|u| url_to_path(&u));
    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    if let Some(def) = &default_path {
        if seen.insert(def.clone()) {
            apps.push(app_info_from_bundle(def.clone(), true, true));
        }
    }

    let urls = ws.URLsForApplicationsToOpenURL(&file_url);
    for url in urls.iter() {
        if let Some(app_path) = url_to_path(&url)
            && seen.insert(app_path.clone())
        {
            apps.push(app_info_from_bundle(app_path, false, true));
        }
    }

    apps
}

fn collect_app_bundles(dir: &Path, depth: usize, seen: &mut HashSet<PathBuf>, out: &mut Vec<AppInfo>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            if seen.insert(p.clone()) {
                out.push(app_info_from_bundle(p, false, false));
            }
        } else if p.is_dir() {
            collect_app_bundles(&p, depth - 1, seen, out);
        }
    }
}

pub fn all_apps() -> Vec<AppInfo> {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
    ];
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Applications"));
    }
    for root in roots {
        collect_app_bundles(&root, 2, &mut seen, &mut apps);
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

pub fn launch_app(app_id: &str, path: &Path) -> Result<(), String> {
    Command::new("open")
        .arg("-a")
        .arg(app_id)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Cannot launch '{app_id}': {err}"))
}

pub fn set_default_app(app_id: &str, path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .ok_or_else(|| "Cannot set default application for a file without an extension".to_string())?;
    let ns_ext = NSString::from_str(ext);
    let ut_type: *mut AnyObject =
        unsafe { msg_send![class!(UTType), typeWithFilenameExtension: &*ns_ext] };
    if ut_type.is_null() {
        return Err(format!("Cannot determine UTType for extension '.{ext}'"));
    }

    let ns_app = NSString::from_str(app_id);
    let app_url = NSURL::fileURLWithPath(&ns_app);
    let ws = NSWorkspace::sharedWorkspace();

    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    let block = RcBlock::new(move |err: *mut NSError| {
        let res = if err.is_null() {
            Ok(())
        } else {
            let msg = unsafe { (*err).localizedDescription().to_string() };
            Err(msg)
        };
        let _ = tx.send(res);
    });

    unsafe {
        let _: () = msg_send![
            &*ws,
            setDefaultApplicationAtURL: &*app_url,
            toOpenContentType: ut_type,
            completionHandler: &*block,
        ];
    }

    rx.recv()
        .map_err(|_| "Default application update handler did not complete".to_string())?
}
