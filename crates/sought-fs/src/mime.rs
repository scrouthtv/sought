use std::path::Path;

#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::sync::OnceLock;

#[cfg(target_os = "linux")]
fn mime_db() -> &'static xdg_mime::SharedMimeInfo {
    static DB: OnceLock<xdg_mime::SharedMimeInfo> = OnceLock::new();
    DB.get_or_init(xdg_mime::SharedMimeInfo::new)
}

/// Detect the MIME type for a file entry.
/// - Returns `None` for directories.
/// - On Linux, uses `/usr/share/mime` (`xdg-mime`) filename globbing first, then 512-byte
///   content sniffing for extensionless local files, plus executable bit promotion.
/// - Falls back to `mime_guess` cross-platform.
pub fn detect_mime(
    path: &Path,
    raw_name: &str,
    is_dir: bool,
    is_executable: bool,
) -> Option<String> {
    if is_dir {
        return None;
    }

    #[cfg(target_os = "linux")]
    {
        let db = mime_db();

        // 1. Fast filename globbing (zero I/O).
        let by_name = db.get_mime_types_from_file_name(raw_name);
        if let Some(mime) = by_name.first() {
            let s = mime.to_string();
            if s != "application/octet-stream" {
                return Some(s);
            }
        }

        // 2. Content sniffing (first 512 bytes) for extensionless / unknown local files.
        if let Ok(mut file) = std::fs::File::open(path) {
            let mut buf = [0u8; 512];
            if let Ok(n) = file.read(&mut buf) {
                if n > 0 {
                    if let Some((mime, _)) = db.get_mime_type_for_data(&buf[..n]) {
                        let s = mime.to_string();
                        if s != "application/octet-stream" {
                            return Some(s);
                        }
                    }
                }
            }
        }

        if is_executable {
            return Some("application/x-executable".to_string());
        }
    }

    #[cfg(not(target_os = "linux"))]
    let _ = (path, is_executable);

    if let Some(guess) = mime_guess::from_path(raw_name).first_raw() {
        return Some(guess.to_string());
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
}
