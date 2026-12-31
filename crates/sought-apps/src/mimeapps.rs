use ini_edit::ParseOptions;
use ini_edit::editor::{EditOptions, Editor, SeparatorSpacing};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Return user-writable `mimeapps.list` candidates in Freedesktop spec precedence order:
/// 1. `$XDG_CONFIG_HOME/$desktop-mimeapps.list` (for each lowercased entry in `$XDG_CURRENT_DESKTOP`)
/// 2. `$XDG_CONFIG_HOME/mimeapps.list`
pub(crate) fn user_mimeapps_candidates(
    config_home: &Path,
    xdg_current_desktop: Option<&str>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    if let Some(desktops) = xdg_current_desktop {
        for raw in desktops.split(':') {
            let desktop = raw.trim().to_ascii_lowercase();
            if !desktop.is_empty() && seen.insert(desktop.clone()) {
                candidates.push(config_home.join(format!("{desktop}-mimeapps.list")));
            }
        }
    }

    candidates.push(config_home.join("mimeapps.list"));
    candidates
}

/// Choose the highest-precedence user-writable `mimeapps.list` path to update.
///
/// Selects the first existing candidate (honoring desktop-specific files like
/// `kde-mimeapps.list` or `gnome-mimeapps.list`). Non-`NotFound` metadata errors
/// are surfaced immediately instead of silently skipping the file. If no candidate
/// exists yet, falls back to `$XDG_CONFIG_HOME/mimeapps.list`.
pub(crate) fn select_write_target(
    config_home: &Path,
    xdg_current_desktop: Option<&str>,
) -> Result<PathBuf, String> {
    let candidates = user_mimeapps_candidates(config_home, xdg_current_desktop);
    for candidate in &candidates {
        match fs::symlink_metadata(candidate) {
            Ok(_) => return Ok(candidate.clone()),
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(format!(
                    "Cannot access '{}': {err}",
                    candidate.display()
                ));
            }
        }
    }

    Ok(config_home.join("mimeapps.list"))
}

fn format_parse_errors(path: &Path, content: &str, errors: &[ini_edit::ParseError]) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let count = errors.len();
    let noun = if count == 1 { "error" } else { "errors" };
    let mut out = format!(
        "Invalid INI file '{}' ({count} {noun}):",
        path.display()
    );
    for err in errors {
        let (line_no, col) = err.line_col(content);
        let snippet = lines.get(line_no.saturating_sub(1)).copied().unwrap_or("");
        out.push_str(&format!(
            "\n  Line {line_no}:{col}: {} (\"{snippet}\")",
            err.message
        ));
    }
    out
}

/// Validate `content` with `ini-edit` and update `[Default Applications]` for `mime`.
///
/// Returns an exhaustive error listing every parse diagnostic if `content` contains
/// syntax errors, without altering or replacing the file.
pub(crate) fn update_mimeapps_default(
    path: &Path,
    content: &str,
    mime: &str,
    app_id: &str,
) -> Result<String, String> {
    let parse_options = ParseOptions {
        allow_no_value: false,
        inline_comments: false,
    };
    let parsed = ini_edit::parse_with(content, &parse_options);
    let errors = parsed.errors();
    if !errors.is_empty() {
        return Err(format_parse_errors(path, content, errors));
    }

    let edit_options = EditOptions {
        separator_spacing: SeparatorSpacing::Compact,
    };
    let mut editor = Editor::new(content, &parse_options, &edit_options)
        .map_err(|err| format!("Cannot edit '{}': {err}", path.display()))?;
    let value = format!("{app_id};");
    editor
        .section_or_insert("Default Applications")
        .and_then(|mut section| section.set(mime, &value))
        .map_err(|err| format!("Cannot update '{}' for '{mime}': {err}", path.display()))?;

    Ok(editor.finish())
}

/// Persist `app_id` as the default handler for `mime` under `config_home`,
/// honoring Freedesktop `mimeapps.list` precedence and refusing to replace invalid files.
pub(crate) fn write_default_in_config_home(
    config_home: &Path,
    xdg_current_desktop: Option<&str>,
    mime: &str,
    app_id: &str,
) -> Result<PathBuf, String> {
    let target = select_write_target(config_home, xdg_current_desktop)?;
    let existing = match fs::read_to_string(&target) {
        Ok(content) => content,
        Err(err) if err.kind() == ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(format!(
                "Cannot read '{}' (refusing to overwrite): {err}",
                target.display()
            ));
        }
    };

    let updated = update_mimeapps_default(&target, &existing, mime, app_id)?;

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Cannot create '{}': {err}", parent.display()))?;
    }

    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_else(|| "mimeapps.list".into());
    let tmp_path = target.with_file_name(format!("{file_name}.tmp"));
    fs::write(&tmp_path, updated)
        .map_err(|err| format!("Cannot write '{}': {err}", tmp_path.display()))?;
    if let Err(err) = fs::rename(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "Cannot replace '{}': {err}",
            target.display()
        ));
    }

    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "sought-mimeapps-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn candidates_honor_desktop_order_and_deduplicate() {
        let cfg = Path::new("/cfg");
        let list = user_mimeapps_candidates(cfg, Some(":ubuntu:GNOME::gnome:"));
        assert_eq!(
            list,
            vec![
                PathBuf::from("/cfg/ubuntu-mimeapps.list"),
                PathBuf::from("/cfg/gnome-mimeapps.list"),
                PathBuf::from("/cfg/mimeapps.list"),
            ]
        );
    }

    #[test]
    fn select_target_prefers_existing_kde_mimeapps_list() {
        let dir = make_temp_dir("kde-precedence");
        let kde = dir.join("kde-mimeapps.list");
        let general = dir.join("mimeapps.list");
        fs::write(&kde, "[Default Applications]\n").unwrap();
        fs::write(&general, "[Default Applications]\n").unwrap();

        let written = write_default_in_config_home(&dir, Some("KDE"), "text/plain", "org.kde.kate.desktop").unwrap();
        assert_eq!(written, kde);
        assert!(fs::read_to_string(&kde).unwrap().contains("text/plain=org.kde.kate.desktop;"));
        assert!(!fs::read_to_string(&general).unwrap().contains("kate"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn select_target_falls_back_to_general_mimeapps_when_no_desktop_file_exists() {
        let dir = make_temp_dir("fallback-general");
        let written = write_default_in_config_home(&dir, Some("KDE"), "text/plain", "org.kde.kate.desktop").unwrap();
        assert_eq!(written, dir.join("mimeapps.list"));
        assert_eq!(
            fs::read_to_string(&written).unwrap(),
            "[Default Applications]\ntext/plain=org.kde.kate.desktop;\n"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn select_target_picks_first_existing_in_multi_desktop() {
        let dir = make_temp_dir("multi-desktop");
        let gnome = dir.join("gnome-mimeapps.list");
        let general = dir.join("mimeapps.list");
        fs::write(&gnome, "[Default Applications]\n").unwrap();
        fs::write(&general, "[Default Applications]\n").unwrap();

        let target = select_write_target(&dir, Some("ubuntu:GNOME")).unwrap();
        assert_eq!(target, gnome);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_preserves_comments_and_other_sections() {
        let input = "\
# user comment
[Default Applications]
image/png=gwenview.desktop;
text/plain=nano.desktop;

[Added Associations]
text/plain=code.desktop;
";
        let res = update_mimeapps_default(
            Path::new("/cfg/mimeapps.list"),
            input,
            "text/plain",
            "org.kde.kate.desktop",
        )
        .unwrap();
        assert!(res.contains("# user comment\n"));
        assert!(res.contains("image/png=gwenview.desktop;\n"));
        assert!(res.contains("text/plain=org.kde.kate.desktop;\n"));
        assert!(!res.contains("nano.desktop"));
        assert!(res.contains("[Added Associations]\ntext/plain=code.desktop;\n"));
    }

    #[test]
    fn invalid_ini_reports_all_errors_and_leaves_file_unchanged() {
        let dir = make_temp_dir("invalid-ini");
        let target = dir.join("kde-mimeapps.list");
        let bad = "[Default Applications\nbroken line\n[]\n=missing_key\n";
        fs::write(&target, bad).unwrap();

        let err = write_default_in_config_home(&dir, Some("KDE"), "text/plain", "kate.desktop")
            .unwrap_err();
        assert!(err.contains(&target.display().to_string()), "error: {err}");
        assert!(err.contains("Line 1:"), "error: {err}");
        assert!(err.contains("Line 2:"), "error: {err}");
        assert!(err.contains("Line 3:"), "error: {err}");
        assert!(err.contains("Line 4:"), "error: {err}");
        // File must remain byte-for-byte untouched.
        assert_eq!(fs::read_to_string(&target).unwrap(), bad);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_utf8_refuses_to_overwrite_file() {
        let dir = make_temp_dir("invalid-utf8");
        let target = dir.join("mimeapps.list");
        let raw = [0xffu8, 0xfe, 0x00, 0x61];
        fs::write(&target, raw).unwrap();

        let err = write_default_in_config_home(&dir, None, "text/plain", "kate.desktop")
            .unwrap_err();
        assert!(err.contains(&target.display().to_string()), "error: {err}");
        assert!(err.contains("refusing to overwrite"), "error: {err}");
        assert_eq!(fs::read(&target).unwrap(), raw);

        let _ = fs::remove_dir_all(&dir);
    }
}
