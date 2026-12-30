use crate::{AppIconSource, AppInfo};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

fn mime_db() -> &'static xdg_mime::SharedMimeInfo {
    static DB: OnceLock<xdg_mime::SharedMimeInfo> = OnceLock::new();
    DB.get_or_init(xdg_mime::SharedMimeInfo::new)
}

#[derive(Debug, Clone)]
struct DesktopEntry {
    id: String,
    name: String,
    exec: String,
    icon: Option<String>,
    terminal: bool,
    #[allow(dead_code)]
    no_display: bool,
    hidden: bool,
}

/// Ordered XDG `applications` directories (highest precedence first).
fn application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(dirs::data_dir)
    {
        dirs.push(data_home.join("applications"));
    }

    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .map(|v| std::env::split_paths(&v).collect::<Vec<_>>())
        .unwrap_or_else(|| {
            vec![
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]
        });

    for dir in data_dirs {
        let apps = dir.join("applications");
        if !dirs.contains(&apps) {
            dirs.push(apps);
        }
    }
    dirs
}

/// Ordered XDG `mimeapps.list` paths (highest precedence first).
fn mimeapps_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let desktops: Vec<String> = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect();

    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir);
    if let Some(cfg) = config_home {
        for d in &desktops {
            paths.push(cfg.join(format!("{d}-mimeapps.list")));
        }
        paths.push(cfg.join("mimeapps.list"));
    }

    let config_dirs = std::env::var_os("XDG_CONFIG_DIRS")
        .map(|v| std::env::split_paths(&v).collect::<Vec<_>>())
        .unwrap_or_else(|| vec![PathBuf::from("/etc/xdg")]);
    for cfg in config_dirs {
        for d in &desktops {
            paths.push(cfg.join(format!("{d}-mimeapps.list")));
        }
        paths.push(cfg.join("mimeapps.list"));
    }

    for apps in application_dirs() {
        for d in &desktops {
            paths.push(apps.join(format!("{d}-mimeapps.list")));
        }
        paths.push(apps.join("mimeapps.list"));
    }

    paths
}

fn user_mimeapps_path() -> Result<PathBuf, String> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .ok_or_else(|| "Cannot determine XDG_CONFIG_HOME or ~/.config".to_string())?;
    Ok(config_home.join("mimeapps.list"))
}

fn read_file_sample(path: &Path) -> Vec<u8> {
    use std::io::Read;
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

fn resolve_mime_chain(path: &Path, mime_type: Option<&str>) -> Vec<String> {
    let primary = mime_type
        .map(ToOwned::to_owned)
        .filter(|m| !m.is_empty())
        .or_else(|| {
            let db = mime_db();
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && let Some(m) = db.get_mime_types_from_file_name(name).first()
            {
                let s = m.to_string();
                if s != "application/octet-stream" {
                    return Some(s);
                }
            }
            let sample = read_file_sample(path);
            if !sample.is_empty()
                && let Some((m, _)) = db.get_mime_type_for_data(&sample)
            {
                let s = m.to_string();
                if s != "application/octet-stream" {
                    return Some(s);
                }
            }
            None
        });

    let Some(primary) = primary else {
        return Vec::new();
    };

    let mut chain = vec![primary.clone()];
    let mut visited = HashSet::new();
    visited.insert(primary.clone());

    let db = mime_db();
    let mut queue = vec![primary];
    while let Some(curr) = queue.pop() {
        if let Ok(parsed) = curr.parse::<mime::Mime>()
            && let Some(parents) = db.get_parents(&parsed)
        {
            for parent in parents {
                let p = parent.to_string();
                if visited.insert(p.clone()) {
                    chain.push(p.clone());
                    queue.push(p);
                }
            }
        }
    }

    chain
}

fn parse_ini_list(value: &str) -> Vec<String> {
    value
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn read_mimeapps_for_chain(
    chain: &[String],
) -> (Option<String>, Vec<String>, HashSet<String>) {
    let wanted: HashSet<&str> = chain.iter().map(String::as_str).collect();
    let mut default_id: Option<String> = None;
    let mut added: Vec<String> = Vec::new();
    let mut removed: HashSet<String> = HashSet::new();
    let mut per_mime_default: HashMap<String, String> = HashMap::new();

    for file in mimeapps_paths() {
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        let mut section = "";
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = &line[1..line.len() - 1];
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if !wanted.contains(key) {
                continue;
            }
            let ids = parse_ini_list(val);
            match section {
                "Default Applications" => {
                    if let Some(first) = ids.into_iter().next() {
                        per_mime_default.entry(key.to_string()).or_insert(first);
                    }
                }
                "Added Associations" => {
                    for id in ids {
                        if !removed.contains(&id) && !added.contains(&id) {
                            added.push(id);
                        }
                    }
                }
                "Removed Associations" => {
                    for id in ids {
                        removed.insert(id);
                    }
                }
                _ => {}
            }
        }
    }

    for mime in chain {
        if let Some(id) = per_mime_default.get(mime) {
            default_id = Some(id.clone());
            break;
        }
    }

    (default_id, added, removed)
}

fn read_mimeinfo_cache_for_chain(chain: &[String], app_dirs: &[PathBuf]) -> Vec<String> {
    let wanted: HashSet<&str> = chain.iter().map(String::as_str).collect();
    let mut by_mime: HashMap<String, Vec<String>> = HashMap::new();
    let mut found_any_cache = false;

    for dir in app_dirs {
        let cache_path = dir.join("mimeinfo.cache");
        let Ok(content) = fs::read_to_string(&cache_path) else {
            continue;
        };
        found_any_cache = true;
        let mut in_cache = false;
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_cache = line == "[MIME Cache]";
                continue;
            }
            if !in_cache {
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if !wanted.contains(key) {
                continue;
            }
            let entry = by_mime.entry(key.to_string()).or_default();
            for id in parse_ini_list(val) {
                if !entry.contains(&id) {
                    entry.push(id);
                }
            }
        }
    }

    if !found_any_cache {
        return Vec::new();
    }

    let mut out = Vec::new();
    for mime in chain {
        if let Some(ids) = by_mime.get(mime) {
            for id in ids {
                if !out.contains(id) {
                    out.push(id.clone());
                }
            }
        }
    }
    out
}

fn desktop_id_to_rel_path(id: &str) -> Vec<PathBuf> {
    let mut candidates = vec![PathBuf::from(id)];
    if id.contains('-') {
        candidates.push(PathBuf::from(id.replace('-', "/")));
    }
    candidates
}

fn find_desktop_file(id: &str, app_dirs: &[PathBuf]) -> Option<PathBuf> {
    let rels = desktop_id_to_rel_path(id);
    for dir in app_dirs {
        for rel in &rels {
            let candidate = dir.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn parse_desktop_file(id: &str, path: &Path) -> Option<DesktopEntry> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_main = false;
    let mut entry_type = None;
    let mut name = None;
    let mut exec = None;
    let mut icon = None;
    let mut terminal = false;
    let mut no_display = false;
    let mut hidden = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if in_main {
                break;
            }
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let val = val.trim();
        match key.trim() {
            "Type" => entry_type = Some(val),
            "Name" => name = Some(val.to_string()),
            "Exec" => exec = Some(val.to_string()),
            "Icon" => {
                if !val.is_empty() {
                    icon = Some(val.to_string());
                }
            }
            "Terminal" => terminal = val.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if entry_type != Some("Application") || hidden {
        return None;
    }

    Some(DesktopEntry {
        id: id.to_string(),
        name: name?,
        exec: exec?,
        icon,
        terminal,
        no_display,
        hidden,
    })
}

fn entry_to_app_info(entry: DesktopEntry, is_default: bool, is_recommended: bool) -> AppInfo {
    let command_hint = entry
        .exec
        .split_whitespace()
        .next()
        .map(|bin| {
            Path::new(bin)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| bin.to_string())
        });
    AppInfo {
        id: entry.id,
        name: entry.name,
        command_hint,
        icon: entry.icon.map(AppIconSource::NameOrPath),
        is_default,
        is_recommended,
    }
}

pub fn apps_for_file(path: &Path, mime_type: Option<&str>) -> Vec<AppInfo> {
    let chain = resolve_mime_chain(path, mime_type);
    if chain.is_empty() {
        return Vec::new();
    }

    let app_dirs = application_dirs();
    let (default_id, added, removed) = read_mimeapps_for_chain(&chain);
    let cached = read_mimeinfo_cache_for_chain(&chain, &app_dirs);

    let mut ordered_ids = Vec::new();
    if let Some(def) = &default_id {
        ordered_ids.push(def.clone());
    }
    for id in added {
        if !ordered_ids.contains(&id) {
            ordered_ids.push(id);
        }
    }
    for id in cached {
        if !removed.contains(&id) && !ordered_ids.contains(&id) {
            ordered_ids.push(id);
        }
    }

    let mut apps = Vec::new();
    let mut seen_names = HashSet::new();
    for id in ordered_ids {
        let Some(desktop_path) = find_desktop_file(&id, &app_dirs) else {
            continue;
        };
        let Some(entry) = parse_desktop_file(&id, &desktop_path) else {
            continue;
        };
        let is_default = default_id.as_deref() == Some(id.as_str());
        // Include `NoDisplay=true` entries when they explicitly register for this MIME type
        // (e.g. viewers like `mupdf.desktop` hidden from app launchers); `Hidden=true` entries
        // are already skipped by `parse_desktop_file`.
        // Keep the first occurrence when duplicate desktop IDs or identical display entries exist.
        if !seen_names.insert((entry.name.clone(), entry.exec.clone())) && !is_default {
            continue;
        }
        apps.push(entry_to_app_info(entry, is_default, true));
    }

    apps
}

fn collect_desktop_files_recursive(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            let next_prefix = if prefix.is_empty() {
                file_name
            } else {
                format!("{prefix}-{file_name}")
            };
            collect_desktop_files_recursive(&path, &next_prefix, out);
        } else if file_name.ends_with(".desktop") {
            let id = if prefix.is_empty() {
                file_name
            } else {
                format!("{prefix}-{file_name}")
            };
            out.push((id, path));
        }
    }
}

pub fn all_apps() -> Vec<AppInfo> {
    let app_dirs = application_dirs();
    let mut seen_ids = HashSet::new();
    let mut apps = Vec::new();

    for dir in app_dirs {
        let mut files = Vec::new();
        collect_desktop_files_recursive(&dir, "", &mut files);
        for (id, path) in files {
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let Some(entry) = parse_desktop_file(&id, &path) else {
                continue;
            };
            if entry.no_display || entry.hidden {
                continue;
            }
            apps.push(entry_to_app_info(entry, false, false));
        }
    }

    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

fn split_exec_tokens(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = exec.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                if let Some(escaped) = chars.next() {
                    current.push(escaped);
                }
            }
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn expand_exec_args(exec: &str, path: &Path) -> Option<(String, Vec<String>)> {
    let raw_tokens = split_exec_tokens(exec);
    let mut iter = raw_tokens.into_iter();
    let program = iter.next()?;
    let path_str = path.to_string_lossy().into_owned();
    let file_uri = format!("file://{path_str}");

    let mut args = Vec::new();
    let mut used_path = false;
    for tok in iter {
        match tok.as_str() {
            "%f" | "%F" => {
                args.push(path_str.clone());
                used_path = true;
            }
            "%u" | "%U" => {
                args.push(file_uri.clone());
                used_path = true;
            }
            "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            other => {
                let expanded = other
                    .replace("%%", "%")
                    .replace("%f", &path_str)
                    .replace("%F", &path_str)
                    .replace("%u", &file_uri)
                    .replace("%U", &file_uri);
                if expanded != other {
                    used_path = true;
                }
                args.push(expanded);
            }
        }
    }
    if !used_path {
        args.push(path_str);
    }
    Some((program, args))
}

fn spawn_detached(cmd: &mut Command) -> Result<(), std::io::Error> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

pub fn launch_app(app_id: &str, path: &Path) -> Result<(), String> {
    let app_dirs = application_dirs();
    let desktop_path = find_desktop_file(app_id, &app_dirs)
        .ok_or_else(|| format!("Application '{app_id}' not found"))?;
    let entry = parse_desktop_file(app_id, &desktop_path)
        .ok_or_else(|| format!("Cannot parse desktop entry '{app_id}'"))?;
    let (program, args) = expand_exec_args(&entry.exec, path)
        .ok_or_else(|| format!("Empty Exec command in '{app_id}'"))?;

    if entry.terminal {
        let mut terminals = Vec::new();
        if let Ok(t) = std::env::var("TERMINAL")
            && !t.trim().is_empty()
        {
            terminals.push(t);
        }
        for t in [
            "konsole",
            "x-terminal-emulator",
            "alacritty",
            "kitty",
            "wezterm",
            "gnome-terminal",
            "xterm",
        ] {
            terminals.push(t.to_string());
        }
        for term in terminals {
            let mut cmd = Command::new(&term);
            cmd.arg("-e").arg(&program).args(&args);
            if spawn_detached(&mut cmd).is_ok() {
                return Ok(());
            }
        }
        return Err(format!("No terminal emulator found to launch '{entry_name}'", entry_name = entry.name));
    }

    let mut cmd = Command::new(&program);
    cmd.args(&args);
    spawn_detached(&mut cmd).map_err(|err| format!("Cannot launch '{}': {err}", entry.name))
}

pub fn set_default_app(app_id: &str, path: &Path, mime_type: Option<&str>) -> Result<(), String> {
    let mime = resolve_mime_chain(path, mime_type)
        .into_iter()
        .next()
        .ok_or_else(|| format!("Cannot determine MIME type for '{}'", path.display()))?;

    let target_path = user_mimeapps_path()?;
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Cannot create '{}': {err}", parent.display()))?;
    }

    let existing = fs::read_to_string(&target_path).unwrap_or_default();
    let updated = update_mimeapps_default(&existing, &mime, app_id);

    let tmp_path = target_path.with_extension("list.tmp");
    fs::write(&tmp_path, updated)
        .map_err(|err| format!("Cannot write '{}': {err}", tmp_path.display()))?;
    fs::rename(&tmp_path, &target_path)
        .map_err(|err| format!("Cannot replace '{}': {err}", target_path.display()))
}

fn update_mimeapps_default(content: &str, mime: &str, desktop_id: &str) -> String {
    let new_line = format!("{mime}={desktop_id};");
    let mut out = Vec::new();
    let mut in_default = false;
    let mut saw_default_section = false;
    let mut replaced = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_default && !replaced {
                out.push(new_line.clone());
                replaced = true;
            }
            in_default = trimmed == "[Default Applications]";
            if in_default {
                saw_default_section = true;
            }
            out.push(line.to_string());
            continue;
        }
        if in_default
            && !trimmed.starts_with('#')
            && let Some((key, _)) = trimmed.split_once('=')
            && key.trim() == mime
        {
            if !replaced {
                out.push(new_line.clone());
                replaced = true;
            }
            continue;
        }
        out.push(line.to_string());
    }

    if in_default && !replaced {
        out.push(new_line.clone());
    }

    if !saw_default_section {
        if !out.is_empty() && !out.last().is_some_and(|l| l.is_empty()) {
            out.push(String::new());
        }
        out.push("[Default Applications]".to_string());
        out.push(new_line);
    }

    let mut result = out.join("\n");
    result.push('\n');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_mimeapps_inserts_into_empty() {
        let res = update_mimeapps_default("", "text/plain", "org.kde.kate.desktop");
        assert_eq!(res, "[Default Applications]\ntext/plain=org.kde.kate.desktop;\n");
    }

    #[test]
    fn update_mimeapps_replaces_existing_and_preserves_other_sections() {
        let input = "\
[Default Applications]
image/png=gwenview.desktop;
text/plain=nano.desktop;

[Added Associations]
text/plain=code.desktop;
";
        let res = update_mimeapps_default(input, "text/plain", "org.kde.kate.desktop");
        assert!(res.contains("image/png=gwenview.desktop;\n"));
        assert!(res.contains("text/plain=org.kde.kate.desktop;\n"));
        assert!(!res.contains("nano.desktop"));
        assert!(res.contains("[Added Associations]\ntext/plain=code.desktop;\n"));
    }

    #[test]
    fn expand_exec_replaces_field_codes_and_strips_metadata() {
        let (prog, args) = expand_exec_args("/usr/bin/kate -b %U %i %c", Path::new("/tmp/a.txt")).unwrap();
        assert_eq!(prog, "/usr/bin/kate");
        assert_eq!(args, vec!["-b", "file:///tmp/a.txt"]);

        let (prog, args) = expand_exec_args("gimp", Path::new("/tmp/img.png")).unwrap();
        assert_eq!(prog, "gimp");
        assert_eq!(args, vec!["/tmp/img.png"]);
    }
}
