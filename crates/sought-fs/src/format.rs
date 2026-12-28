use humansize::{BINARY, FormatSizeOptions, format_size as hs_format_size};
use std::fs;
use std::time::SystemTime;

/// Split a filename into `(name, ext)`.
/// Directories never have an extension (e.g. `.config` -> `(".config", "")`).
/// Dotfiles without another dot (e.g. `.bashrc`) also have an empty extension.
pub fn split_name_ext(file_name: &str, is_dir: bool) -> (String, String) {
    if is_dir || file_name == ".." || file_name == "." {
        return (file_name.to_string(), String::new());
    }

    match file_name.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < file_name.len() => (
            file_name[..idx].to_string(),
            file_name[idx + 1..].to_string(),
        ),
        _ => (file_name.to_string(), String::new()),
    }
}

/// Format byte sizes in compact 1024-based form (e.g. `0B`, `512B`, `4.2K`, `2.6M`, `1.1G`).
pub fn format_size(bytes: u64) -> String {
    let opts = FormatSizeOptions::from(BINARY)
        .space_after_value(false)
        .decimal_places(1);
    let formatted = hs_format_size(bytes, opts);
    formatted
        .replace("KiB", "K")
        .replace("MiB", "M")
        .replace("GiB", "G")
        .replace("TiB", "T")
        .replace("PiB", "P")
        .replace("EiB", "E")
}

struct ShortEnglish;

impl timeago::Language for ShortEnglish {
    fn clone_boxed(&self) -> timeago::BoxedLanguage {
        Box::new(ShortEnglish)
    }

    fn too_low(&self) -> &'static str {
        "just now"
    }

    fn too_high(&self) -> &'static str {
        "old"
    }

    fn ago(&self) -> &'static str {
        "ago"
    }

    fn get_word(&self, tu: timeago::TimeUnit, _x: u64) -> &'static str {
        use timeago::TimeUnit::*;
        match tu {
            Nanoseconds => "ns",
            Microseconds => "us",
            Milliseconds => "ms",
            Seconds => "s",
            Minutes => "m",
            Hours => "h",
            Days => "d",
            Weeks => "w",
            Months => "mo",
            Years => "y",
        }
    }

    fn place_ago_before(&self) -> bool {
        false
    }
}

/// Format a modification timestamp relative to `now` in compact form (e.g. `"6d ago"`, `"1y ago"`).
pub fn format_relative_date(modified: SystemTime, now: SystemTime) -> String {
    match now.duration_since(modified) {
        Ok(elapsed) => {
            if elapsed.as_secs() < 10 {
                "just now".to_string()
            } else {
                let mut formatter = timeago::Formatter::with_language(ShortEnglish);
                formatter.num_items(1);
                let raw = formatter.convert(elapsed);
                if let Some((num_unit, rest)) = raw.split_once(' ') {
                    if let Some((unit, ago)) = rest.split_once(' ') {
                        return format!("{num_unit}{unit} {ago}");
                    }
                }
                raw
            }
        }
        Err(_) => "in future".to_string(),
    }
}

/// Format file attributes/permissions.
#[cfg(unix)]
pub fn format_attr(metadata: &fs::Metadata) -> String {
    use std::os::unix::fs::PermissionsExt;
    unix_mode::to_string(metadata.permissions().mode())
}

#[cfg(windows)]
pub fn format_attr(metadata: &fs::Metadata) -> String {
    use std::os::windows::fs::MetadataExt;
    let attrs = metadata.file_attributes();
    let d = if metadata.is_dir() { 'd' } else { '-' };
    let r = if attrs & 0x01 != 0 { 'r' } else { '-' };
    let h = if attrs & 0x02 != 0 { 'h' } else { '-' };
    let s = if attrs & 0x04 != 0 { 's' } else { '-' };
    format!("{d}{r}{h}{s}")
}

#[cfg(not(any(unix, windows)))]
pub fn format_attr(metadata: &fs::Metadata) -> String {
    if metadata.is_dir() {
        "d".to_string()
    } else if metadata.permissions().readonly() {
        "-r".to_string()
    } else {
        "--".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn split_name_ext_normal_files() {
        assert_eq!(
            split_name_ext("report.pdf", false),
            ("report".into(), "pdf".into())
        );
        assert_eq!(
            split_name_ext("archive.tar.gz", false),
            ("archive.tar".into(), "gz".into())
        );
        assert_eq!(
            split_name_ext("README", false),
            ("README".into(), "".into())
        );
    }

    #[test]
    fn split_name_ext_dotfiles() {
        assert_eq!(
            split_name_ext(".bashrc", false),
            (".bashrc".into(), "".into())
        );
        assert_eq!(
            split_name_ext(".env.local", false),
            (".env".into(), "local".into())
        );
        assert_eq!(
            split_name_ext("trailing.", false),
            ("trailing.".into(), "".into())
        );
    }

    #[test]
    fn split_name_ext_directories_never_have_extension() {
        assert_eq!(
            split_name_ext(".config", true),
            (".config".into(), "".into())
        );
        assert_eq!(
            split_name_ext("my.project.dir", true),
            ("my.project.dir".into(), "".into())
        );
        assert_eq!(
            split_name_ext("..", true),
            ("..".into(), "".into())
        );
    }

    #[test]
    fn format_size_abbreviated() {
        assert_eq!(format_size(0), "0B");
        assert_eq!(format_size(512), "512B");
        assert_eq!(format_size(1024), "1K");
        assert_eq!(format_size(4301), "4.2K");
        assert_eq!(format_size(2 * 1024 * 1024 + 614 * 1024), "2.6M");
        assert_eq!(format_size(1024 * 1024 * 1024), "1G");
    }

    #[test]
    fn format_relative_date_ranges() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000_000);
        assert_eq!(format_relative_date(now - Duration::from_secs(2), now), "just now");
        assert_eq!(
            format_relative_date(now - Duration::from_secs(3 * 60), now),
            "3m ago"
        );
        assert_eq!(
            format_relative_date(now - Duration::from_secs(6 * 24 * 3600), now),
            "6d ago"
        );
        assert_eq!(
            format_relative_date(now - Duration::from_secs(400 * 24 * 3600), now),
            "1y ago"
        );
        assert_eq!(
            format_relative_date(now + Duration::from_secs(60), now),
            "in future"
        );
    }
}
