use std::collections::HashMap;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

#[cfg(target_os = "linux")]
use std::io::Read;

#[cfg(target_os = "linux")]
fn mime_db() -> &'static xdg_mime::SharedMimeInfo {
    static DB: OnceLock<xdg_mime::SharedMimeInfo> = OnceLock::new();
    DB.get_or_init(xdg_mime::SharedMimeInfo::new)
}

/// Extract a normalized extension cache key for filename-based MIME lookup.
/// Returns `None` for extensionless files and single-dot dotfiles like `.bashrc`.
fn extension_key(raw_name: &str) -> Option<String> {
    let dot_idx = raw_name.rfind('.')?;
    if dot_idx == 0 || dot_idx + 1 >= raw_name.len() {
        return None;
    }

    let ext = &raw_name[dot_idx + 1..];
    // Preserve common compound archive extensions (e.g. `.tar.gz`, `.tar.xz`).
    let prefix = &raw_name[..dot_idx];
    if let Some(prev_dot) = prefix.rfind('.') {
        if prev_dot > 0 && prefix[prev_dot + 1..].eq_ignore_ascii_case("tar") {
            let mut key = String::with_capacity(4 + ext.len());
            key.push_str("tar.");
            for ch in ext.chars() {
                for lc in ch.to_lowercase() {
                    key.push(lc);
                }
            }
            return Some(key);
        }
    }

    Some(ext.to_lowercase())
}

fn known_extensionless_mime(raw_name: &str) -> Option<&'static str> {
    match raw_name {
        "Makefile" | "GNUmakefile" | "makefile" => Some("text/x-makefile"),
        "Dockerfile" => Some("text/x-dockerfile"),
        "README" | "LICENSE" | "COPYING" | "AUTHORS" | "INSTALL" | "NEWS" | "TODO"
        | "ChangeLog" | "CHANGELOG" => Some("text/plain"),
        _ => None,
    }
}

/// Fast, cached filename-only MIME lookup (zero filesystem I/O after the first lookup per extension).
fn lookup_mime_by_name(raw_name: &str) -> Option<String> {
    if let Some(known) = known_extensionless_mime(raw_name) {
        return Some(known.to_string());
    }

    let ext = extension_key(raw_name)?;

    static EXT_CACHE: OnceLock<RwLock<HashMap<String, Option<String>>>> = OnceLock::new();
    let cache = EXT_CACHE.get_or_init(|| RwLock::new(HashMap::new()));

    if let Ok(guard) = cache.read() {
        if let Some(cached) = guard.get(&ext) {
            return cached.clone();
        }
    }

    let resolved = resolve_mime_for_extension(&ext);

    if let Ok(mut guard) = cache.write() {
        guard.insert(ext, resolved.clone());
    }

    resolved
}

fn resolve_mime_for_extension(ext: &str) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let probe = format!("a.{ext}");
        let by_name = mime_db().get_mime_types_from_file_name(&probe);
        if let Some(mime) = by_name.first() {
            let s = mime.to_string();
            if s != "application/octet-stream" {
                return Some(s);
            }
        }
    }

    if let Some(guess) = mime_guess::from_ext(ext).first_raw() {
        if guess != "application/octet-stream" {
            return Some(guess.to_string());
        }
    }

    None
}

#[cfg(target_os = "linux")]
fn sniff_mime_from_sample(sample: &[u8]) -> Option<String> {
    if sample.is_empty() {
        return None;
    }
    if let Some((mime, _)) = mime_db().get_mime_type_for_data(sample) {
        let s = mime.to_string();
        if s != "application/octet-stream" {
            return Some(s);
        }
    }
    None
}

/// Detect the MIME type for a file entry without touching the local filesystem.
/// - Returns `None` for directories.
/// - Uses cached extension-based MIME lookup (`xdg-mime` on Linux, `mime_guess` fallback),
///   then optional in-memory byte sniffing on `sample`, plus executable bit promotion.
pub fn detect_mime_from_bytes(
    raw_name: &str,
    sample: Option<&[u8]>,
    is_dir: bool,
    is_executable: bool,
) -> Option<String> {
    if is_dir {
        return None;
    }

    // 1. Fast cached filename/extension lookup (zero I/O).
    if let Some(mime) = lookup_mime_by_name(raw_name) {
        return Some(mime);
    }

    // 2. Optional in-memory content sniffing.
    #[cfg(target_os = "linux")]
    if let Some(bytes) = sample {
        if let Some(mime) = sniff_mime_from_sample(bytes) {
            return Some(mime);
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = sample;

    if is_executable {
        return Some("application/x-executable".to_string());
    }

    None
}

/// Detect the MIME type for a local file entry, optionally sniffing up to 512 bytes
/// for extensionless regular files on Linux.
///
/// Never opens special files (FIFOs, sockets, device nodes) or directories, so calling
/// this on paths like `/tmp/mpd.fifo` or `/dev/*` will never block.
pub fn detect_mime(
    path: &Path,
    raw_name: &str,
    is_dir: bool,
    is_executable: bool,
) -> Option<String> {
    if is_dir {
        return None;
    }

    // Fast path: check cached filename/extension lookup before touching the disk.
    if let Some(mime) = lookup_mime_by_name(raw_name) {
        return Some(mime);
    }

    #[cfg(target_os = "linux")]
    {
        // Only sniff regular files; opening a FIFO (named pipe) blocks indefinitely
        // and opening device nodes can hang or trigger side effects.
        let is_regular_file = std::fs::metadata(path)
            .map(|m| m.is_file())
            .unwrap_or(false);
        if is_regular_file {
            let mut buf = [0u8; 512];
            if let Some(sample) = std::fs::File::open(path)
                .ok()
                .and_then(|mut file| file.read(&mut buf).ok())
                .filter(|&n| n > 0)
                .map(|n| &buf[..n])
            {
                if let Some(mime) = sniff_mime_from_sample(sample) {
                    return Some(mime);
                }
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = path;

    if is_executable {
        return Some("application/x-executable".to_string());
    }

    None
}

/// Return ordered Freedesktop icon name candidates for a MIME type (most specific -> generic).
pub fn icon_candidates_for_mime(mime: &str) -> Vec<String> {
    let mut names = Vec::new();
    let push_unique = |list: &mut Vec<String>, s: String| {
        if !s.is_empty() && !list.contains(&s) {
            list.push(s);
        }
    };

    #[cfg(target_os = "linux")]
    {
        let db = mime_db();
        if let Ok(parsed) = mime.parse::<mime_guess::mime::Mime>() {
            for icon in db.lookup_icon_names(&parsed) {
                push_unique(&mut names, icon);
            }
            if let Some(generic) = db.lookup_generic_icon_name(&parsed) {
                push_unique(&mut names, generic);
            }
        }
    }

    // Standard Freedesktop mapping: "type/subtype" -> "type-subtype"
    push_unique(&mut names, mime.replace('/', "-"));

    // Category fallbacks
    if let Some((top, sub)) = mime.split_once('/') {
        match top {
            "image" => push_unique(&mut names, "image-x-generic".to_string()),
            "audio" => push_unique(&mut names, "audio-x-generic".to_string()),
            "video" => push_unique(&mut names, "video-x-generic".to_string()),
            "font" => push_unique(&mut names, "font-x-generic".to_string()),
            "text" => {
                if sub.contains("html") {
                    push_unique(&mut names, "text-html".to_string());
                } else if sub.contains("shell") || sub.contains("python") || sub.contains("script") {
                    push_unique(&mut names, "text-x-script".to_string());
                }
                push_unique(&mut names, "text-x-generic".to_string());
            }
            "application" => {
                if sub == "pdf" {
                    push_unique(&mut names, "application-pdf".to_string());
                } else if sub.contains("zip")
                    || sub.contains("tar")
                    || sub.contains("gzip")
                    || sub.contains("xz")
                    || sub.contains("bzip")
                    || sub.contains("7z")
                    || sub.contains("zstd")
                    || sub.contains("archive")
                    || sub.contains("compressed")
                {
                    push_unique(&mut names, "package-x-generic".to_string());
                } else if sub.contains("executable") || sub.contains("sharedlib") {
                    push_unique(&mut names, "application-x-executable".to_string());
                } else if sub.contains("shellscript") {
                    push_unique(&mut names, "text-x-script".to_string());
                } else if sub.contains("json") || sub.contains("xml") || sub.contains("toml") {
                    push_unique(&mut names, "text-x-generic".to_string());
                }
                push_unique(&mut names, "application-octet-stream".to_string());
            }
            _ => {}
        }
    }

    push_unique(&mut names, "text-x-generic".to_string());
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn detect_mime_by_extension_and_directory() {
        assert_eq!(detect_mime(Path::new("/a/dir"), "dir", true, false), None);
        assert_eq!(
            detect_mime(Path::new("/a/report.pdf"), "report.pdf", false, false).as_deref(),
            Some("application/pdf")
        );
        assert_eq!(
            detect_mime(Path::new("/a/photo.png"), "photo.png", false, false).as_deref(),
            Some("image/png")
        );
    }

    #[test]
    fn icon_candidates_include_specific_and_generic() {
        let pdf = icon_candidates_for_mime("application/pdf");
        assert!(pdf.contains(&"application-pdf".to_string()));

        let png = icon_candidates_for_mime("image/png");
        assert!(png.contains(&"image-png".to_string()));
        assert!(png.contains(&"image-x-generic".to_string()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detect_mime_sniffs_extensionless_shell_script() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("sought-sniff-{nonce}"));
        std::fs::write(&path, b"#!/bin/sh\necho hello\n").unwrap();

        let mime = detect_mime(&path, "myscript", false, true);
        let _ = std::fs::remove_file(&path);

        assert!(
            matches!(
                mime.as_deref(),
                Some("application/x-shellscript") | Some("text/x-shellscript")
            ),
            "unexpected shell script mime: {mime:?}"
        );
    }

    #[test]
    fn detect_mime_handles_compound_and_known_extensionless_names() {
        assert_eq!(
            detect_mime_from_bytes("Makefile", None, false, false).as_deref(),
            Some("text/x-makefile")
        );
        assert_eq!(
            detect_mime_from_bytes("README", None, false, false).as_deref(),
            Some("text/plain")
        );
        let tar_gz = detect_mime_from_bytes("archive.tar.gz", None, false, false);
        assert!(
            matches!(
                tar_gz.as_deref(),
                Some("application/x-compressed-tar") | Some("application/gzip")
            ),
            "unexpected tar.gz mime: {tar_gz:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn detect_mime_and_read_directory_do_not_block_on_fifo() {
        use crate::{FileSystem, LocalFs};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("sought-fifo-test-{nonce}"));
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("test.fifo");

        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo should be available on unix");
        assert!(status.success(), "mkfifo failed");

        // Must return immediately without blocking on the named pipe.
        assert_eq!(detect_mime(&fifo, "test.fifo", false, false), None);

        let entries = LocalFs.read_directory(&dir).expect("read_directory with fifo");
        assert!(entries.iter().any(|e| e.display_file_name() == "test.fifo"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
