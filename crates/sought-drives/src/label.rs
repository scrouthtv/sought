use crate::{DriveInfo, DriveKind, DriveState};
use sought_fs::format_size;
use std::collections::HashMap;
use std::path::Path;

const MAX_LABEL_CHARS: usize = 16;

/// Returns `true` if `name` looks like a machine-generated UUID, FAT volume serial,
/// NTFS 16-hex-char identifier, or long hex-only string that shouldn't be shown raw on a button.
pub fn is_uuid_like(name: &str) -> bool {
    let s = name.trim();
    if s.is_empty() {
        return false;
    }

    // Standard hyphenated UUID: 8-4-4-4-12
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 5
        && parts[0].len() == 8
        && parts[1].len() == 4
        && parts[2].len() == 4
        && parts[3].len() == 4
        && parts[4].len() == 12
        && parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return true;
    }

    // FAT32/exFAT volume serial: XXXX-XXXX
    if parts.len() == 2
        && parts[0].len() == 4
        && parts[1].len() == 4
        && parts
            .iter()
            .all(|p| p.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return true;
    }

    // NTFS / long pure-hex IDs (>= 12 hex digits, no separators)
    if s.len() >= 12 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }

    false
}

/// Truncate a drive label to `MAX_LABEL_CHARS` using an ellipsis.
fn clamp_label(raw: &str) -> String {
    let s = raw.trim();
    if s.chars().count() <= MAX_LABEL_CHARS {
        s.to_string()
    } else {
        let head: String = s.chars().take(MAX_LABEL_CHARS - 1).collect();
        format!("{head}…")
    }
}

/// Extract a Windows drive letter prefix like `"C:"` from paths such as `"C:\"`, `"c:/"`, or `"C:"`.
fn windows_drive_letter(path: &Path) -> Option<String> {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || (bytes.len() == 3 && (bytes[2] == b'\\' || bytes[2] == b'/')))
    {
        return Some(format!("{}:", (bytes[0] as char).to_ascii_uppercase()));
    }
    None
}

/// Extract the short device name (e.g. `"/dev/sdb1"` -> `"sdb1"`).
pub fn short_device_name(device: &str) -> &str {
    device.rsplit('/').next().unwrap_or(device)
}

/// Compute a concise, human-friendly button label for a drive.
///
/// Priority order:
/// 1. `Home` → `"Home"`
/// 2. Windows drive root (`C:\`) → `"C:"`
/// 3. Unix root (`/`) → `"/"`
/// 4. Non-empty, non-UUID `volume_label`
/// 5. Meaningful mountpoint basename if not UUID-like (e.g. `/data` → `"data"`)
/// 6. Network share basename (e.g. `//nas/media` → `"media"`)
/// 7. Fallback: compact size via [`sought_fs::format_size`] (e.g. `"29.8G"`) or device short name
pub fn format_drive_label(
    kind: DriveKind,
    mount_point: Option<&Path>,
    volume_label: Option<&str>,
    device: Option<&str>,
    total_bytes: Option<u64>,
) -> String {
    if kind == DriveKind::Home {
        return "Home".to_string();
    }

    if let Some(mp) = mount_point {
        if let Some(letter) = windows_drive_letter(mp) {
            return letter;
        }
        if mp.to_string_lossy() == "/" {
            return "/".to_string();
        }
    }

    if let Some(vl) = volume_label
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_uuid_like(s))
    {
        return clamp_label(vl);
    }

    if let Some(mp) = mount_point
        && let Some(base) = mp.file_name().map(|n| n.to_string_lossy())
        && !base.is_empty()
        && !is_uuid_like(&base)
    {
        return clamp_label(&base);
    }

    if kind == DriveKind::Network
        && let Some(dev) = device
        && let Some(share) = dev.trim_end_matches('/').rsplit('/').next()
        && !share.is_empty()
    {
        return clamp_label(share);
    }

    if let Some(bytes) = total_bytes
        && bytes > 0
    {
        return format_size(bytes);
    }

    if let Some(dev) = device {
        let short = short_device_name(dev);
        if !short.is_empty() {
            return clamp_label(short);
        }
    }

    "Drive".to_string()
}

/// If two or more drives share the exact same fallback label (e.g. two unlabeled `"29.8G"`
/// USB sticks), append the short device name to disambiguate them (`"29.8G (sdb1)"`).
pub fn disambiguate_labels(drives: &mut [DriveInfo]) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for d in drives.iter() {
        *counts.entry(d.label.clone()).or_insert(0) += 1;
    }

    for d in drives.iter_mut() {
        if counts.get(&d.label).copied().unwrap_or(0) > 1
            && let Some(ref dev) = d.device
        {
            let short = short_device_name(dev);
            if !short.is_empty() && !d.label.contains(short) {
                d.label = format!("{} ({short})", d.label);
            }
        }
    }
}

/// Build a multi-line tooltip with full details for a drive button.
pub fn format_drive_tooltip(drive: &DriveInfo) -> String {
    let mut lines = Vec::new();

    if let Some(ref vl) = drive.volume_label
        && !vl.trim().is_empty()
    {
        lines.push(vl.trim().to_string());
    } else if drive.kind == DriveKind::Home {
        lines.push("Home directory".to_string());
    }

    match &drive.state {
        DriveState::Mounted { mount_point } => {
            lines.push(format!("Path: {}", mount_point.to_string_lossy()));
        }
        DriveState::Unmounted => {
            lines.push("Unmounted — click to mount".to_string());
        }
    }

    if let Some(ref dev) = drive.device
        && !dev.is_empty()
    {
        lines.push(format!("Device: {dev}"));
    }

    if let Some(ref fs) = drive.fs_type
        && !fs.is_empty()
    {
        lines.push(format!("Type: {fs}"));
    }

    match (drive.available_bytes, drive.total_bytes) {
        (Some(avail), Some(total)) if total > 0 => {
            lines.push(format!(
                "Space: {} free / {}",
                format_size(avail),
                format_size(total)
            ));
        }
        (None, Some(total)) if total > 0 => {
            lines.push(format!("Size: {}", format_size(total)));
        }
        _ => {}
    }

    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DriveId, DriveTarget};
    use std::path::PathBuf;

    #[test]
    fn uuid_detection_catches_common_formats() {
        assert!(is_uuid_like("550e8400-e29b-41d4-a716-446655440000"));
        assert!(is_uuid_like("5A3E-91F2"));
        assert!(is_uuid_like("01D4E5F6A7B8C9D0"));
        assert!(is_uuid_like("deadbeef1234"));

        assert!(!is_uuid_like("Backup"));
        assert!(!is_uuid_like("data"));
        assert!(!is_uuid_like("USB_DRIVE"));
        assert!(!is_uuid_like("cafe"));
        assert!(!is_uuid_like(""));
    }

    #[test]
    fn label_priority_order() {
        assert_eq!(
            format_drive_label(DriveKind::Home, Some(Path::new("/home/alex")), None, None, None),
            "Home"
        );
        assert_eq!(
            format_drive_label(
                DriveKind::Internal,
                Some(Path::new("C:\\")),
                Some("Windows"),
                None,
                Some(500 * 1024 * 1024 * 1024)
            ),
            "C:"
        );
        assert_eq!(
            format_drive_label(
                DriveKind::Internal,
                Some(Path::new("/")),
                Some("root"),
                Some("/dev/nvme0n1p2"),
                None
            ),
            "/"
        );
        assert_eq!(
            format_drive_label(
                DriveKind::Removable,
                Some(Path::new("/run/media/alex/5A3E-91F2")),
                Some("Backup"),
                Some("/dev/sdb1"),
                Some(32 * 1024 * 1024 * 1024)
            ),
            "Backup"
        );
        assert_eq!(
            format_drive_label(
                DriveKind::Internal,
                Some(Path::new("/data")),
                None,
                Some("/dev/nvme0n1p3"),
                None
            ),
            "data"
        );
        assert_eq!(
            format_drive_label(
                DriveKind::Network,
                Some(Path::new("/mnt/550e8400-e29b-41d4-a716-446655440000")),
                None,
                Some("//nas/media"),
                None
            ),
            "media"
        );
        assert_eq!(
            format_drive_label(
                DriveKind::Removable,
                Some(Path::new("/run/media/alex/5A3E-91F2")),
                None,
                Some("/dev/sdb1"),
                Some(32 * 1024 * 1024 * 1024)
            ),
            "32G"
        );
        assert_eq!(
            format_drive_label(
                DriveKind::Removable,
                None,
                None,
                Some("/dev/sdc1"),
                None
            ),
            "sdc1"
        );
    }

    #[test]
    fn duplicate_labels_are_disambiguated_with_device() {
        let make = |id: &str, dev: &str| DriveInfo {
            id: DriveId(id.into()),
            label: "32G".into(),
            volume_label: None,
            kind: DriveKind::Removable,
            state: DriveState::Unmounted,
            target: None,
            device: Some(dev.into()),
            fs_type: Some("vfat".into()),
            total_bytes: Some(32 * 1024 * 1024 * 1024),
            available_bytes: None,
            is_removable: true,
            can_mount: true,
            can_unmount: false,
            can_eject: true,
            hint_ignore: false,
        };
        let mut drives = vec![make("1", "/dev/sdb1"), make("2", "/dev/sdc1")];
        disambiguate_labels(&mut drives);
        assert_eq!(drives[0].label, "32G (sdb1)");
        assert_eq!(drives[1].label, "32G (sdc1)");
    }

    #[test]
    fn tooltip_formats_mounted_and_unmounted() {
        let mounted = DriveInfo {
            id: DriveId("data".into()),
            label: "data".into(),
            volume_label: Some("Data".into()),
            kind: DriveKind::Internal,
            state: DriveState::Mounted {
                mount_point: PathBuf::from("/data"),
            },
            target: Some(DriveTarget::Local(PathBuf::from("/data"))),
            device: Some("/dev/nvme0n1p3".into()),
            fs_type: Some("ext4".into()),
            total_bytes: Some(100 * 1024 * 1024 * 1024),
            available_bytes: Some(60 * 1024 * 1024 * 1024),
            is_removable: false,
            can_mount: false,
            can_unmount: true,
            can_eject: false,
            hint_ignore: false,
        };
        let tip = format_drive_tooltip(&mounted);
        assert!(tip.contains("Data"));
        assert!(tip.contains("Path: /data"));
        assert!(tip.contains("Device: /dev/nvme0n1p3"));
        assert!(tip.contains("Type: ext4"));
        assert!(tip.contains("60G free / 100G"));

        let unmounted = DriveInfo {
            state: DriveState::Unmounted,
            available_bytes: None,
            ..mounted
        };
        let utip = format_drive_tooltip(&unmounted);
        assert!(utip.contains("Unmounted — click to mount"));
        assert!(utip.contains("Size: 100G"));
    }
}
