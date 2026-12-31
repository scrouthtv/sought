use crate::{AppIconSource, AppInfo, mimeapps};
use gio::prelude::*;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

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

pub fn launch_app(app_id: &str, path: &Path) -> Result<(), String> {
    let app = gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().as_deref() == Some(app_id))
        .ok_or_else(|| format!("Application '{app_id}' not found"))?;
    let file = gio::File::for_path(path);
    app.launch(&[file], gio::AppLaunchContext::NONE)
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

pub fn open_default(path: &Path) -> Result<(), String> {
    let uri = path_or_uri_to_uri(path);
    gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE)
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
}
