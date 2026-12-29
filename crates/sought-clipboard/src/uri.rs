use crate::FileTransferKind;
use std::path::{Path, PathBuf};

/// Encode local file paths as an RFC 2483 `text/uri-list` (`file://...` lines terminated with `\r\n`).
pub fn encode_uri_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in paths {
        out.push_str(&encode_file_uri(path));
        out.push_str("\r\n");
    }
    out
}

/// Encode a single local file path as an RFC 8089 `file://` URI with percent-encoding.
pub fn encode_file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes()
    };
    #[cfg(not(unix))]
    let raw = {
        let s = path.to_string_lossy().replace('\\', "/");
        if !s.starts_with('/') {
            format!("/{s}")
        } else {
            s
        }
    };
    #[cfg(not(unix))]
    let bytes = raw.as_bytes();

    for &b in bytes {
        if is_uri_unreserved_or_slash(b) {
            uri.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(uri, "%{b:02X}");
        }
    }
    uri
}

fn is_uri_unreserved_or_slash(b: u8) -> bool {
    matches!(
        b,
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/'
    )
}

/// Decode an RFC 2483 `text/uri-list` string into local `PathBuf`s.
/// Ignores blank lines, `#` comment lines, and non-`file:` URIs.
pub fn decode_uri_list(uri_list: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for raw_line in uri_list.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(path) = decode_file_uri(line) {
            paths.push(path);
        }
    }
    paths
}

fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = if rest.starts_with('/') {
        rest
    } else {
        let _ = rest.strip_prefix("localhost/")?;
        // Keep the leading slash.
        &rest["localhost".len()..]
    };

    let bytes = percent_decode(path_part.as_bytes());
    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(OsString::from_vec(bytes)))
    }
    #[cfg(not(unix))]
    {
        let s = String::from_utf8(bytes).ok()?;
        // Strip the leading `/` only for Windows drive-letter URIs like `/C:/foo`.
        let stripped = match s.as_bytes() {
            [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => &s[1..],
            _ => &s,
        };
        Some(PathBuf::from(stripped))
    }
}

fn percent_decode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%'
            && i + 2 < input.len()
            && let (Some(hi), Some(lo)) = (hex_val(input[i + 1]), hex_val(input[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Encode `x-special/gnome-copied-files` payload (`copy\nfile:///...` or `cut\nfile:///...`).
pub fn encode_gnome_copied_files(paths: &[PathBuf], kind: FileTransferKind) -> String {
    let verb = match kind {
        FileTransferKind::Copy => "copy",
        FileTransferKind::Cut => "cut",
    };
    let mut out = String::from(verb);
    for path in paths {
        out.push('\n');
        out.push_str(&encode_file_uri(path));
    }
    out
}

/// Decode an `x-special/gnome-copied-files` payload into `(kind, paths)`.
pub fn decode_gnome_copied_files(raw: &str) -> Option<(FileTransferKind, Vec<PathBuf>)> {
    let mut lines = raw.lines();
    let first = lines.next()?.trim();
    let kind = match first {
        "copy" => FileTransferKind::Copy,
        "cut" => FileTransferKind::Cut,
        _ => return None,
    };
    let rest: String = lines.collect::<Vec<_>>().join("\n");
    let paths = decode_uri_list(&rest);
    if paths.is_empty() {
        None
    } else {
        Some((kind, paths))
    }
}

/// Extract the HTML fragment from a Windows `"HTML Format"` clipboard payload.
/// Falls back to returning `raw` unchanged if no `StartFragment`/`EndFragment` headers exist.
pub fn extract_cf_html_fragment(raw: &str) -> String {
    let mut start: Option<usize> = None;
    let mut end: Option<usize> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("StartHTML:") {
            if start.is_none() {
                start = val.trim().parse::<usize>().ok();
            }
        } else if let Some(val) = trimmed.strip_prefix("EndHTML:") {
            if end.is_none() {
                end = val.trim().parse::<usize>().ok();
            }
        } else if let Some(val) = trimmed.strip_prefix("StartFragment:") {
            if let Ok(parsed) = val.trim().parse::<usize>() {
                start = Some(parsed);
            }
        } else if let Some(val) = trimmed.strip_prefix("EndFragment:")
            && let Ok(parsed) = val.trim().parse::<usize>()
        {
            end = Some(parsed);
        }
    }

    if let (Some(s), Some(e)) = (start, end)
        && s < e
        && e <= raw.len()
        && raw.is_char_boundary(s)
        && raw.is_char_boundary(e)
    {
        return raw[s..e].trim().to_string();
    }
    raw.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_round_trip_special_chars_and_unicode() {
        let paths = vec![
            PathBuf::from("/home/alex/simple.txt"),
            PathBuf::from("/home/alex/my folder/report #1?.pdf"),
            PathBuf::from("/home/alex/100%_done/über.png"),
        ];
        let encoded = encode_uri_list(&paths);
        assert!(encoded.contains("file:///home/alex/simple.txt\r\n"));
        assert!(encoded.contains("file:///home/alex/my%20folder/report%20%231%3F.pdf\r\n"));
        assert!(encoded.contains("file:///home/alex/100%25_done/%C3%BCber.png\r\n"));

        let decoded = decode_uri_list(&encoded);
        assert_eq!(decoded, paths);
    }

    #[test]
    fn decode_uri_list_ignores_comments_blanks_and_non_file_schemes() {
        let input = "\
# comment line\r\n\
\r\n\
https://example.com/file.txt\n\
file://localhost/tmp/hello%20world.txt\r\n\
file:///tmp/plain.rs\n\
";
        assert_eq!(
            decode_uri_list(input),
            vec![
                PathBuf::from("/tmp/hello world.txt"),
                PathBuf::from("/tmp/plain.rs"),
            ]
        );
    }

    #[test]
    fn gnome_copied_files_round_trip_copy_and_cut() {
        let paths = vec![
            PathBuf::from("/home/alex/file one.txt"),
            PathBuf::from("/home/alex/dir/notes.md"),
        ];
        let copy_enc = encode_gnome_copied_files(&paths, FileTransferKind::Copy);
        assert!(copy_enc.starts_with("copy\n"));
        assert_eq!(
            decode_gnome_copied_files(&copy_enc),
            Some((FileTransferKind::Copy, paths.clone()))
        );

        let cut_enc = encode_gnome_copied_files(&paths, FileTransferKind::Cut);
        assert!(cut_enc.starts_with("cut\n"));
        assert_eq!(
            decode_gnome_copied_files(&cut_enc),
            Some((FileTransferKind::Cut, paths))
        );

        assert_eq!(decode_gnome_copied_files("invalid\nfile:///a"), None);
    }

    #[test]
    fn cf_html_extracts_fragment() {
        let html = "Version:0.9\r\nStartHTML:00000097\r\nEndHTML:00000147\r\nStartFragment:00000112\r\nEndFragment:00000130\r\n<html><body><!--StartFragment--><b>Hello</b><!--EndFragment--></body></html>";
        // Construct exact indices dynamically to test real header parsing.
        let body = "<html><body><!--StartFragment--><b>Hello World</b><!--EndFragment--></body></html>";
        let start_frag_marker = "<!--StartFragment-->";
        let end_frag_marker = "<!--EndFragment-->";
        let header_placeholder =
            "Version:0.9\r\nStartHTML:00000000\r\nEndHTML:00000000\r\nStartFragment:00000000\r\nEndFragment:00000000\r\n";
        let start_html = header_placeholder.len();
        let end_html = start_html + body.len();
        let start_frag = start_html + body.find(start_frag_marker).unwrap() + start_frag_marker.len();
        let end_frag = start_html + body.find(end_frag_marker).unwrap();
        let payload = format!(
            "Version:0.9\r\nStartHTML:{start_html:08}\r\nEndHTML:{end_html:08}\r\nStartFragment:{start_frag:08}\r\nEndFragment:{end_frag:08}\r\n{body}"
        );
        assert_eq!(extract_cf_html_fragment(&payload), "<b>Hello World</b>");
        assert_eq!(extract_cf_html_fragment("<p>plain</p>"), "<p>plain</p>");
        let _ = html;
    }
}
