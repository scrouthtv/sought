use crate::{AppIconSource, AppInfo, LaunchOutcome};
use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{
    NSArray, NSError, NSFileManager, NSString, NSURLContentTypeKey, NSURL,
};
use objc2_uniform_type_identifiers::UTType;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

fn url_to_path(url: &NSURL) -> Option<PathBuf> {
    let p = url.path()?;
    Some(PathBuf::from(p.to_string()))
}

fn has_uri_scheme(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else {
        return false;
    };
    if scheme.is_empty() || rest.is_empty() {
        return false;
    }
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn url_from_path_or_uri(path: &Path) -> Option<Retained<NSURL>> {
    let s = path.to_str()?;
    let ns_s = NSString::from_str(s);
    if has_uri_scheme(s)
        && let Some(url) = NSURL::URLWithString(&ns_s)
    {
        return Some(url);
    }
    Some(NSURL::fileURLWithPath(&ns_s))
}

fn strip_app_extension(name: &str) -> &str {
    if name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(".app") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

fn canonical_bundle_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn display_name_for_bundle(bundle: &Path) -> String {
    if let Some(path_str) = bundle.to_str() {
        let ns_path = NSString::from_str(path_str);
        let display = NSFileManager::defaultManager().displayNameAtPath(&ns_path);
        let trimmed = strip_app_extension(&display.to_string()).trim().to_string();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    bundle
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| bundle.to_string_lossy().into_owned())
}

fn app_info_from_bundle(bundle: PathBuf, is_default: bool, is_recommended: bool) -> AppInfo {
    let name = display_name_for_bundle(&bundle);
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

fn format_ns_error(err: *mut NSError) -> String {
    if err.is_null() {
        "Unknown macOS Launch Services error".to_string()
    } else {
        unsafe { (*err).localizedDescription().to_string() }
    }
}

fn wait_for_open_completion(
    label: &str,
    launch: impl FnOnce(&RcBlock<dyn Fn(*mut NSRunningApplication, *mut NSError)>),
) -> Result<LaunchOutcome, String> {
    let (tx, rx) = mpsc::sync_channel::<Result<LaunchOutcome, String>>(1);
    let completion = RcBlock::new(move |app: *mut NSRunningApplication, err: *mut NSError| {
        let res = if err.is_null() {
            let target_pid = if app.is_null() {
                None
            } else {
                let pid = unsafe { (*app).processIdentifier() };
                (pid > 0).then_some(pid)
            };
            Ok(LaunchOutcome { target_pid })
        } else {
            Err(format_ns_error(err))
        };
        let _ = tx.send(res);
    });
    launch(&completion);
    rx.recv()
        .map_err(|_| format!("{label} did not complete"))?
        .map_err(|err| format!("{label}: {err}"))
}

pub fn apps_for_file(path: &Path) -> Vec<AppInfo> {
    let Some(path_str) = path.to_str() else {
        return Vec::new();
    };
    let ns_path = NSString::from_str(path_str);
    let file_url = NSURL::fileURLWithPath(&ns_path);
    let ws = NSWorkspace::sharedWorkspace();

    let default_path = ws
        .URLForApplicationToOpenURL(&file_url)
        .and_then(|u| url_to_path(&u));
    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    if let Some(def) = &default_path
        && seen.insert(canonical_bundle_key(def))
    {
        apps.push(app_info_from_bundle(def.clone(), true, true));
    }

    let urls = ws.URLsForApplicationsToOpenURL(&file_url);
    for url in urls.iter() {
        if let Some(app_path) = url_to_path(&url)
            && seen.insert(canonical_bundle_key(&app_path))
        {
            apps.push(app_info_from_bundle(app_path, false, true));
        }
    }

    apps
}

fn collect_app_bundles(
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<AppInfo>,
) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            if seen.insert(canonical_bundle_key(&p)) {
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
        PathBuf::from("/System/Library/CoreServices/Applications"),
    ];
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Applications"));
    }
    for root in roots {
        collect_app_bundles(&root, 2, &mut seen, &mut apps);
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// Open a local file or URI using macOS Launch Services (`NSWorkspace`).
pub fn open_default(path: &Path) -> Result<LaunchOutcome, String> {
    let url = url_from_path_or_uri(path)
        .ok_or_else(|| format!("Cannot convert '{}' to a URL", path.display()))?;
    let ws = NSWorkspace::sharedWorkspace();
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(true);

    wait_for_open_completion(&format!("Cannot view '{}'", path.display()), |completion| {
        ws.openURL_configuration_completionHandler(&url, &config, Some(completion));
    })
}

/// Open `path` with the application bundle at `app_id` using `NSWorkspace`.
pub fn launch_app(app_id: &str, path: &Path) -> Result<LaunchOutcome, String> {
    let file_url = url_from_path_or_uri(path)
        .ok_or_else(|| format!("Cannot convert '{}' to a URL", path.display()))?;
    let ns_app = NSString::from_str(app_id);
    let app_url = NSURL::fileURLWithPath(&ns_app);
    let urls = NSArray::from_retained_slice(&[file_url]);
    let ws = NSWorkspace::sharedWorkspace();
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(true);

    wait_for_open_completion(&format!("Cannot launch '{app_id}'"), |completion| {
        ws.openURLs_withApplicationAtURL_configuration_completionHandler(
            &urls,
            &app_url,
            &config,
            Some(completion),
        );
    })
}

fn content_type_for_file_url(file_url: &NSURL) -> Option<Retained<UTType>> {
    let mut value: *mut AnyObject = std::ptr::null_mut();
    let mut error: *mut NSError = std::ptr::null_mut();
    let ok: bool = unsafe {
        msg_send![
            file_url,
            getResourceValue: &mut value,
            forKey: NSURLContentTypeKey,
            error: &mut error,
        ]
    };
    if !ok || value.is_null() {
        return None;
    }
    let retained = unsafe { Retained::retain(value) }?;
    retained.downcast::<UTType>().ok()
}

fn resolve_content_type(file_url: &NSURL, path: &Path) -> Option<Retained<UTType>> {
    if let Some(ut) = content_type_for_file_url(file_url) {
        return Some(ut);
    }
    let ext = path.extension().and_then(|e| e.to_str())?;
    let ns_ext = NSString::from_str(ext);
    UTType::typeWithFilenameExtension(&ns_ext)
}

/// Set `app_id` as the macOS-wide default handler for `path`'s content type (requires macOS 12+).
pub fn set_default_app(app_id: &str, path: &Path) -> Result<(), String> {
    let path_str = path
        .to_str()
        .ok_or_else(|| format!("Cannot convert '{}' to UTF-8 path", path.display()))?;
    let ns_path = NSString::from_str(path_str);
    let file_url = NSURL::fileURLWithPath(&ns_path);
    let ut_type = resolve_content_type(&file_url, path)
        .ok_or_else(|| format!("Cannot determine UTType for '{}'", path.display()))?;

    let ns_app = NSString::from_str(app_id);
    let app_url = NSURL::fileURLWithPath(&ns_app);
    let ws = NSWorkspace::sharedWorkspace();

    let (tx, rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let block = RcBlock::new(move |err: *mut NSError| {
        let res = if err.is_null() {
            Ok(())
        } else {
            Err(format_ns_error(err))
        };
        let _ = tx.send(res);
    });

    unsafe {
        let _: () = msg_send![
            &*ws,
            setDefaultApplicationAtURL: &*app_url,
            toOpenContentType: &*ut_type,
            completionHandler: &*block,
        ];
    }

    rx.recv()
        .map_err(|_| "Default application update handler did not complete".to_string())?
}
