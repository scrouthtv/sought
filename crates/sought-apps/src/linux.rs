use crate::{AppIconSource, AppInfo, LaunchContext, LaunchOutcome, mimeapps};
use gio::glib;
use gio::prelude::*;
use std::collections::HashSet;
use std::ffi::CString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn startup_id_quark() -> glib::ffi::GQuark {
    static QUARK: OnceLock<glib::ffi::GQuark> = OnceLock::new();
    *QUARK.get_or_init(|| unsafe {
        glib::ffi::g_quark_from_static_string(c"sought-startup-notify-id".as_ptr())
    })
}

unsafe extern "C" fn activation_context_class_init(
    klass: glib::ffi::gpointer,
    _data: glib::ffi::gpointer,
) {
    let launch_klass = unsafe { &mut *klass.cast::<gio::ffi::GAppLaunchContextClass>() };
    launch_klass.get_startup_notify_id = Some(activation_get_startup_notify_id);
}

unsafe extern "C" fn activation_get_startup_notify_id(
    context: *mut gio::ffi::GAppLaunchContext,
    _info: *mut gio::ffi::GAppInfo,
    _files: *mut glib::ffi::GList,
) -> *mut std::ffi::c_char {
    let ptr = unsafe { glib::gobject_ffi::g_object_get_qdata(context.cast(), startup_id_quark()) };
    if ptr.is_null() {
        std::ptr::null_mut()
    } else {
        unsafe { glib::ffi::g_strdup(ptr.cast()) }
    }
}

fn activation_launch_context_type() -> glib::ffi::GType {
    static GTYPE: OnceLock<glib::ffi::GType> = OnceLock::new();
    *GTYPE.get_or_init(|| unsafe {
        let parent_type = gio::ffi::g_app_launch_context_get_type();
        glib::gobject_ffi::g_type_register_static_simple(
            parent_type,
            c"SoughtActivationLaunchContext".as_ptr(),
            std::mem::size_of::<gio::ffi::GAppLaunchContextClass>() as u32,
            Some(activation_context_class_init),
            std::mem::size_of::<gio::ffi::GAppLaunchContext>() as u32,
            None,
            0,
        )
    })
}

fn build_launch_context(ctx: &LaunchContext) -> Option<gio::AppLaunchContext> {
    let activation_token = ctx
        .activation_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let startup_id = ctx
        .startup_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let preferred = activation_token.or(startup_id)?;

    let gtype = activation_launch_context_type();
    let obj = unsafe {
        glib::gobject_ffi::g_object_new(gtype, std::ptr::null::<std::ffi::c_char>())
            .cast::<gio::ffi::GAppLaunchContext>()
    };
    if obj.is_null() {
        return None;
    }

    if let Ok(c_tok) = CString::new(preferred) {
        unsafe {
            let dup = glib::ffi::g_strdup(c_tok.as_ptr());
            glib::gobject_ffi::g_object_set_qdata_full(
                obj.cast(),
                startup_id_quark(),
                dup.cast(),
                Some(glib::ffi::g_free),
            );
        }
    }

    let launch_ctx: gio::AppLaunchContext = unsafe { glib::translate::from_glib_full(obj) };
    if let Some(token) = activation_token {
        launch_ctx.setenv("XDG_ACTIVATION_TOKEN", token);
    }
    if let Some(id) = startup_id {
        launch_ctx.setenv("DESKTOP_STARTUP_ID", id);
    }
    Some(launch_ctx)
}

fn read_file_sample(path: &Path) -> Vec<u8> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Vec::new();
    };
    if !meta.file_type().is_file() && !meta.file_type().is_symlink() {
        return Vec::new();
    }
    let Ok(mut file) = fs::File::open(path) else {
        return Vec::new();
    };
    let mut buf = [0u8; 512];
    match file.read(&mut buf) {
        Ok(n) => buf[..n].to_vec(),
        Err(_) => Vec::new(),
    }
}

fn resolve_content_type(path: &Path, mime_type: Option<&str>) -> Option<String> {
    if let Some(m) = mime_type
        && !m.trim().is_empty()
    {
        return Some(m.trim().to_string());
    }

    let (guessed, uncertain) = gio::content_type_guess(Some(path), None);
    let ctype = if uncertain {
        let sample = read_file_sample(path);
        if !sample.is_empty() {
            gio::content_type_guess(Some(path), Some(sample.as_slice())).0
        } else {
            guessed
        }
    } else {
        guessed
    };

    if gio::content_type_is_unknown(&ctype) {
        None
    } else {
        Some(ctype.to_string())
    }
}

fn icon_source_from_gio(app: &gio::AppInfo) -> Option<AppIconSource> {
    let icon = app.icon()?;
    if let Some(themed) = icon.downcast_ref::<gio::ThemedIcon>() {
        return themed
            .names()
            .into_iter()
            .next()
            .map(|n| AppIconSource::NameOrPath(n.to_string()));
    }
    if let Some(file_icon) = icon.downcast_ref::<gio::FileIcon>() {
        return file_icon
            .file()
            .path()
            .map(|p| AppIconSource::NameOrPath(p.to_string_lossy().into_owned()));
    }
    IconExt::to_string(&icon).map(|s| AppIconSource::NameOrPath(s.to_string()))
}

fn gio_app_to_app_info(
    app: &gio::AppInfo,
    is_default: bool,
    is_recommended: bool,
) -> Option<AppInfo> {
    let id = app.id()?.to_string();
    let name = app.name().to_string();
    let command_hint = app.executable().and_then(|executable| {
        executable
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .or_else(|| {
                let s = executable.to_string_lossy();
                if s.is_empty() {
                    None
                } else {
                    Some(s.into_owned())
                }
            })
    });

    Some(AppInfo {
        id,
        name,
        command_hint,
        icon: icon_source_from_gio(app),
        is_default,
        is_recommended,
    })
}

pub fn apps_for_file(path: &Path, mime_type: Option<&str>) -> Vec<AppInfo> {
    let Some(ctype) = resolve_content_type(path, mime_type) else {
        return Vec::new();
    };

    let default_app = gio::AppInfo::default_for_type(&ctype, false);
    let default_id = default_app
        .as_ref()
        .and_then(|a| a.id().map(|id| id.to_string()));

    let mut apps = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_entries = HashSet::new();

    if let Some(def) = default_app
        && let Some(info) = gio_app_to_app_info(&def, true, true)
    {
        seen_ids.insert(info.id.clone());
        let cmd = def
            .commandline()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default();
        seen_entries.insert((info.name.clone(), cmd));
        apps.push(info);
    }

    for app in gio::AppInfo::all_for_type(&ctype) {
        let Some(id) = app.id().map(|s| s.to_string()) else {
            continue;
        };
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let is_default = default_id.as_deref() == Some(id.as_str());
        let cmd = app
            .commandline()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = app.name().to_string();
        if !seen_entries.insert((name, cmd)) && !is_default {
            continue;
        }
        if let Some(info) = gio_app_to_app_info(&app, is_default, true) {
            apps.push(info);
        }
    }

    apps
}

pub fn all_apps() -> Vec<AppInfo> {
    let mut apps = Vec::new();
    let mut seen_ids = HashSet::new();

    for app in gio::AppInfo::all() {
        if !app.should_show() {
            continue;
        }
        let Some(info) = gio_app_to_app_info(&app, false, false) else {
            continue;
        };
        if seen_ids.insert(info.id.clone()) {
            apps.push(info);
        }
    }

    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

pub fn launch_app(app_id: &str, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    let app = gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().as_deref() == Some(app_id))
        .ok_or_else(|| format!("Application '{app_id}' not found"))?;
    let file = gio::File::for_path(path);
    let launch_ctx = build_launch_context(ctx);
    app.launch(&[file], launch_ctx.as_ref())
        .map(|()| LaunchOutcome::default())
        .map_err(|err| format!("Cannot launch '{}': {err}", app.name()))
}

fn has_uri_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn path_or_uri_to_uri(path: &Path) -> String {
    if let Some(s) = path.to_str()
        && has_uri_scheme(s)
    {
        return s.to_string();
    }
    gio::File::for_path(path).uri().to_string()
}

pub fn open_default(path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    let uri = path_or_uri_to_uri(path);
    let launch_ctx = build_launch_context(ctx);
    gio::AppInfo::launch_default_for_uri(&uri, launch_ctx.as_ref())
        .map(|()| LaunchOutcome::default())
        .map_err(|err| format!("Cannot open '{}': {err}", path.display()))
}

pub fn set_default_app(app_id: &str, path: &Path, mime_type: Option<&str>) -> Result<(), String> {
    let mime = resolve_content_type(path, mime_type)
        .ok_or_else(|| format!("Cannot determine MIME type for '{}'", path.display()))?;

    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .ok_or_else(|| "Cannot determine XDG_CONFIG_HOME or ~/.config".to_string())?;
    let current_desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();

    mimeapps::write_default_in_config_home(
        &config_home,
        current_desktop.as_deref(),
        &mime,
        app_id,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_or_uri_preserves_uris_and_encodes_local_paths() {
        assert_eq!(
            path_or_uri_to_uri(Path::new("https://example.com/a?b=1")),
            "https://example.com/a?b=1"
        );
        assert_eq!(
            path_or_uri_to_uri(Path::new("mailto:test@example.com")),
            "mailto:test@example.com"
        );
        assert_eq!(
            path_or_uri_to_uri(Path::new("/tmp/my file #1.txt")),
            "file:///tmp/my%20file%20%231.txt"
        );
    }

    #[test]
    fn build_launch_context_returns_none_when_empty() {
        assert!(build_launch_context(&LaunchContext::default()).is_none());
        assert!(
            build_launch_context(&LaunchContext {
                activation_token: Some("   ".to_string()),
                startup_id: None,
                owner_hwnd: None,
            })
            .is_none()
        );
    }

    #[test]
    fn build_launch_context_propagates_wayland_token_and_startup_id() {
        let ctx = build_launch_context(&LaunchContext {
            activation_token: Some("wl-tok-123".to_string()),
            startup_id: Some("sought-1-2_TIME345".to_string()),
            owner_hwnd: None,
        })
        .expect("launch context");

        assert_eq!(
            ctx.startup_notify_id(gio::AppInfo::NONE, &[])
                .as_deref(),
            Some("wl-tok-123")
        );
        let env = ctx.environment();
        assert!(env.iter().any(|e| e == "XDG_ACTIVATION_TOKEN=wl-tok-123"));
        assert!(env.iter().any(|e| e == "DESKTOP_STARTUP_ID=sought-1-2_TIME345"));
    }

    #[test]
    fn build_launch_context_falls_back_to_x11_startup_id() {
        let ctx = build_launch_context(&LaunchContext {
            activation_token: None,
            startup_id: Some("sought-1-9_TIME999".to_string()),
            owner_hwnd: None,
        })
        .expect("launch context");

        assert_eq!(
            ctx.startup_notify_id(gio::AppInfo::NONE, &[])
                .as_deref(),
            Some("sought-1-9_TIME999")
        );
        let env = ctx.environment();
        assert!(env.iter().any(|e| e == "DESKTOP_STARTUP_ID=sought-1-9_TIME999"));
        assert!(!env.iter().any(|e| e.to_string_lossy().starts_with("XDG_ACTIVATION_TOKEN=")));
    }
}
