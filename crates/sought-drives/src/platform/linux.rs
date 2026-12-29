use crate::{
    disambiguate_labels, format_drive_label, home_drive_entry, sort_drives, DriveChangeEvent,
    DriveId, DriveInfo, DriveKind, DriveListOptions, DriveManager, DriveState, DriveTarget,
    DriveWatcher,
};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::MatchRule;

const UDISKS_BUS: &str = "org.freedesktop.UDisks2";
const UDISKS_PATH: &str = "/org/freedesktop/UDisks2";
const OBJ_MANAGER_IFACE: &str = "org.freedesktop.DBus.ObjectManager";
const BLOCK_IFACE: &str = "org.freedesktop.UDisks2.Block";
const FS_IFACE: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE_IFACE: &str = "org.freedesktop.UDisks2.Drive";

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

/// Linux drive manager backed by UDisks2 over D-Bus (`zbus`) merged with `/proc/self/mountinfo`.
/// Gracefully falls back to `/proc/self/mountinfo` when `udisksd` is not available.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemDriveManager;

impl SystemDriveManager {
    pub fn new() -> Self {
        Self
    }
}

/// Parsed entry from `/proc/self/mountinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountInfoEntry {
    pub mount_point: PathBuf,
    pub fs_type: String,
    pub source: String,
}

/// Decode octal escape sequences used in `/proc/self/mountinfo` (e.g. `\040` -> `' '`).
fn unescape_mountinfo(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && let Ok(oct) = std::str::from_utf8(&bytes[i + 1..i + 4])
            && let Ok(val) = u8::from_str_radix(oct, 8)
        {
            out.push(val);
            i += 4;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Pure parser for `/proc/self/mountinfo` contents.
pub fn parse_mountinfo(contents: &str) -> Vec<MountInfoEntry> {
    let mut out = Vec::new();
    for line in contents.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let left_fields: Vec<&str> = left.split(' ').collect();
        let right_fields: Vec<&str> = right.split(' ').collect();
        if left_fields.len() < 5 || right_fields.len() < 2 {
            continue;
        }
        let mount_point = PathBuf::from(unescape_mountinfo(left_fields[4]));
        let fs_type = right_fields[0].to_string();
        let source = unescape_mountinfo(right_fields[1]);
        out.push(MountInfoEntry {
            mount_point,
            fs_type,
            source,
        });
    }
    out
}

fn is_network_fs(fs_type: &str) -> bool {
    matches!(
        fs_type,
        "nfs"
            | "nfs4"
            | "cifs"
            | "smb3"
            | "smbfs"
            | "fuse.sshfs"
            | "fuse.rclone"
            | "fuse.gvfsd-fuse"
            | "davfs"
            | "9p"
            | "virtiofs"
            | "glusterfs"
            | "ceph"
    )
}

fn is_pseudo_fs(fs_type: &str, mount_point: &Path) -> bool {
    if matches!(
        fs_type,
        "proc"
            | "sysfs"
            | "tmpfs"
            | "devtmpfs"
            | "devpts"
            | "securityfs"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "efivarfs"
            | "bpf"
            | "autofs"
            | "hugetlbfs"
            | "mqueue"
            | "debugfs"
            | "tracefs"
            | "fusectl"
            | "configfs"
            | "ramfs"
            | "rpc_pipefs"
            | "overlay"
            | "squashfs"
            | "nsfs"
            | "binfmt_misc"
            | "fuse.portal"
            | "fuse.lxcfs"
    ) {
        return true;
    }

    let mp = mount_point.to_string_lossy();
    mp.starts_with("/snap/")
        || mp.starts_with("/var/lib/docker/")
        || mp.starts_with("/var/lib/containers/")
        || mp.starts_with("/sys/")
        || mp.starts_with("/proc/")
        || mp.starts_with("/dev/")
}

fn statvfs_space(path: &Path) -> (Option<u64>, Option<u64>) {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (None, None);
    };
    let mut buf = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c_path` is a valid NUL-terminated path and `buf` points to writable stack memory.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return (None, None);
    }
    // SAFETY: `statvfs` returned 0 so `buf` is fully initialized.
    let stat = unsafe { buf.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    #[allow(clippy::unnecessary_cast)]
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    #[allow(clippy::unnecessary_cast)]
    let avail = (stat.f_bavail as u64).saturating_mul(frsize);
    (Some(total), Some(avail))
}

fn prop_str(props: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let val = props.get(key)?;
    match &**val {
        Value::Str(s) => {
            let s = s.to_string();
            if s.is_empty() { None } else { Some(s) }
        }
        _ => None,
    }
}

fn prop_bool(props: &HashMap<String, OwnedValue>, key: &str) -> bool {
    props
        .get(key)
        .and_then(|v| bool::try_from(&**v).ok())
        .unwrap_or(false)
}

fn prop_u64(props: &HashMap<String, OwnedValue>, key: &str) -> Option<u64> {
    props.get(key).and_then(|v| u64::try_from(&**v).ok())
}

fn prop_obj_path(props: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let val = props.get(key)?;
    match &**val {
        Value::ObjectPath(p) => {
            let s = p.as_str();
            if s.is_empty() || s == "/" {
                None
            } else {
                Some(s.to_string())
            }
        }
        _ => None,
    }
}

fn decode_c_bytes(bytes: &[u8]) -> Option<String> {
    let trimmed = match bytes.iter().position(|&b| b == 0) {
        Some(pos) => &bytes[..pos],
        None => bytes,
    };
    if trimmed.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(trimmed).into_owned())
}

fn prop_byte_string(props: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let val = props.get(key)?;
    let bytes: Vec<u8> = Vec::try_from(val.clone()).ok()?;
    decode_c_bytes(&bytes)
}

fn prop_mount_points(props: &HashMap<String, OwnedValue>) -> Vec<PathBuf> {
    let Some(val) = props.get("MountPoints") else {
        return Vec::new();
    };
    let Ok(list) = Vec::<Vec<u8>>::try_from(val.clone()) else {
        return Vec::new();
    };
    list.into_iter()
        .filter_map(|b| decode_c_bytes(&b).map(PathBuf::from))
        .collect()
}

fn empty_options() -> HashMap<&'static str, Value<'static>> {
    HashMap::new()
}

fn list_udisks_drives(opts: &DriveListOptions) -> Result<Vec<DriveInfo>, String> {
    let conn = Connection::system().map_err(|e| format!("D-Bus connect failed: {e}"))?;
    let proxy = Proxy::new(&conn, UDISKS_BUS, UDISKS_PATH, OBJ_MANAGER_IFACE)
        .map_err(|e| format!("UDisks2 proxy failed: {e}"))?;
    let objects: ManagedObjects = proxy
        .call("GetManagedObjects", &())
        .map_err(|e| format!("GetManagedObjects failed: {e}"))?;

    let mut drives_meta: HashMap<String, &HashMap<String, OwnedValue>> = HashMap::new();
    for (path, ifaces) in &objects {
        if let Some(d_props) = ifaces.get(DRIVE_IFACE) {
            drives_meta.insert(path.as_str().to_string(), d_props);
        }
    }

    let mut out = Vec::new();
    for (path, ifaces) in &objects {
        let Some(fs_props) = ifaces.get(FS_IFACE) else {
            continue;
        };
        let Some(block_props) = ifaces.get(BLOCK_IFACE) else {
            continue;
        };

        let hint_ignore = prop_bool(block_props, "HintIgnore");
        if hint_ignore && !opts.show_ignored {
            continue;
        }

        let fs_type = prop_str(block_props, "IdType");
        if fs_type.as_deref() == Some("swap") {
            continue;
        }

        let device = prop_byte_string(block_props, "Device");
        let volume_label = prop_str(block_props, "IdLabel");
        let total_bytes = prop_u64(block_props, "Size").filter(|&s| s > 0);
        let mount_points = prop_mount_points(fs_props);
        let mount_point = mount_points.first().cloned();

        if mount_point.is_none() && !opts.show_unmounted {
            continue;
        }

        let drive_path = prop_obj_path(block_props, "Drive");
        let d_props = drive_path.as_deref().and_then(|p| drives_meta.get(p).copied());
        let removable = d_props.is_some_and(|p| prop_bool(p, "Removable"));
        let ejectable = d_props.is_some_and(|p| prop_bool(p, "Ejectable"));
        let can_power_off = d_props.is_some_and(|p| prop_bool(p, "CanPowerOff"));
        let optical = d_props.is_some_and(|p| prop_bool(p, "Optical"));
        let conn_bus = d_props.and_then(|p| prop_str(p, "ConnectionBus"));

        let kind = if optical {
            DriveKind::Optical
        } else if removable || conn_bus.as_deref() == Some("usb") {
            DriveKind::Removable
        } else {
            DriveKind::Internal
        };

        let (state, target, available_bytes, final_total, can_mount, can_unmount) =
            if let Some(ref mp) = mount_point {
                let (st_total, st_avail) = statvfs_space(mp);
                let is_root = mp == Path::new("/");
                (
                    DriveState::Mounted {
                        mount_point: mp.clone(),
                    },
                    Some(DriveTarget::Local(mp.clone())),
                    st_avail,
                    st_total.or(total_bytes),
                    false,
                    !is_root,
                )
            } else {
                (DriveState::Unmounted, None, None, total_bytes, true, false)
            };

        let label = format_drive_label(
            kind,
            mount_point.as_deref(),
            volume_label.as_deref(),
            device.as_deref(),
            final_total,
        );

        let info = DriveInfo {
            id: DriveId(path.as_str().to_string()),
            label,
            volume_label,
            kind,
            state,
            target,
            device,
            fs_type,
            total_bytes: final_total,
            available_bytes,
            is_removable: removable || optical,
            can_mount,
            can_unmount,
            can_eject: ejectable || can_power_off || optical,
            hint_ignore,
        };

        if !info.is_hidden_by(&opts.hidden_mounts) {
            out.push(info);
        }
    }

    Ok(out)
}

/// Merge parsed `/proc/self/mountinfo` entries into `drives`, skipping mountpoints already present.
pub fn merge_mountinfo_entries(
    drives: &mut Vec<DriveInfo>,
    entries: &[MountInfoEntry],
    opts: &DriveListOptions,
    with_statvfs: bool,
) {
    let mut seen_mounts: HashSet<PathBuf> = drives
        .iter()
        .filter_map(|d| d.state.mount_point().cloned())
        .collect();

    for entry in entries {
        if seen_mounts.contains(&entry.mount_point) {
            continue;
        }
        let network = is_network_fs(&entry.fs_type);
        if !network && is_pseudo_fs(&entry.fs_type, &entry.mount_point) {
            continue;
        }

        let is_root = entry.mount_point == Path::new("/");
        let kind = if network {
            DriveKind::Network
        } else {
            DriveKind::Internal
        };

        let (total_bytes, available_bytes) = if with_statvfs {
            statvfs_space(&entry.mount_point)
        } else {
            (None, None)
        };

        let label = format_drive_label(
            kind,
            Some(&entry.mount_point),
            None,
            Some(&entry.source),
            total_bytes,
        );

        let info = DriveInfo {
            id: DriveId(format!("mount:{}", entry.mount_point.to_string_lossy())),
            label,
            volume_label: None,
            kind,
            state: DriveState::Mounted {
                mount_point: entry.mount_point.clone(),
            },
            target: Some(DriveTarget::Local(entry.mount_point.clone())),
            device: if entry.source.is_empty() {
                None
            } else {
                Some(entry.source.clone())
            },
            fs_type: Some(entry.fs_type.clone()),
            total_bytes,
            available_bytes,
            is_removable: false,
            can_mount: false,
            can_unmount: !is_root && !network,
            can_eject: false,
            hint_ignore: false,
        };

        if !info.is_hidden_by(&opts.hidden_mounts) {
            seen_mounts.insert(entry.mount_point.clone());
            drives.push(info);
        }
    }
}

struct LinuxDriveWatcher {
    stop: Arc<AtomicBool>,
    _handle: Option<thread::JoinHandle<()>>,
}

impl Drop for LinuxDriveWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl DriveWatcher for LinuxDriveWatcher {}

impl DriveManager for SystemDriveManager {
    fn list_drives(&self, opts: &DriveListOptions) -> Result<Vec<DriveInfo>, String> {
        let mut drives = Vec::new();
        if opts.show_home
            && let Some(home) = home_drive_entry()
            && !home.is_hidden_by(&opts.hidden_mounts)
        {
            drives.push(home);
        }

        // UDisks2 gives unmounted disks, labels, removable/eject metadata, and HintIgnore.
        // Fall back silently to /proc/self/mountinfo if udisksd is absent.
        if let Ok(udisks) = list_udisks_drives(opts) {
            drives.extend(udisks);
        }

        if let Ok(raw) = std::fs::read_to_string("/proc/self/mountinfo") {
            let entries = parse_mountinfo(&raw);
            merge_mountinfo_entries(&mut drives, &entries, opts, true);
        }

        disambiguate_labels(&mut drives);
        sort_drives(&mut drives);
        Ok(drives)
    }

    fn mount(&self, id: &DriveId) -> Result<PathBuf, String> {
        if !id.0.starts_with(UDISKS_PATH) {
            return Err("Mount is only supported for UDisks2 block devices".to_string());
        }
        let conn = Connection::system().map_err(|e| format!("D-Bus connect failed: {e}"))?;
        let obj_path =
            ObjectPath::try_from(id.0.as_str()).map_err(|e| format!("Invalid object path: {e}"))?;
        let proxy = Proxy::new(&conn, UDISKS_BUS, obj_path, FS_IFACE)
            .map_err(|e| format!("UDisks2 Filesystem proxy failed: {e}"))?;
        let mount_path: String = proxy
            .call("Mount", &(empty_options(),))
            .map_err(|e| format!("Failed to mount drive: {e}"))?;
        Ok(PathBuf::from(mount_path))
    }

    fn unmount(&self, id: &DriveId) -> Result<(), String> {
        if !id.0.starts_with(UDISKS_PATH) {
            return Err("Unmount is only supported for UDisks2 block devices".to_string());
        }
        let conn = Connection::system().map_err(|e| format!("D-Bus connect failed: {e}"))?;
        let obj_path =
            ObjectPath::try_from(id.0.as_str()).map_err(|e| format!("Invalid object path: {e}"))?;
        let proxy = Proxy::new(&conn, UDISKS_BUS, obj_path, FS_IFACE)
            .map_err(|e| format!("UDisks2 Filesystem proxy failed: {e}"))?;
        let _: () = proxy
            .call("Unmount", &(empty_options(),))
            .map_err(|e| format!("Failed to unmount drive: {e}"))?;
        Ok(())
    }

    fn eject(&self, id: &DriveId) -> Result<(), String> {
        if !id.0.starts_with(UDISKS_PATH) {
            return Err("Eject is only supported for UDisks2 block devices".to_string());
        }
        let conn = Connection::system().map_err(|e| format!("D-Bus connect failed: {e}"))?;
        let obj_path =
            ObjectPath::try_from(id.0.as_str()).map_err(|e| format!("Invalid object path: {e}"))?;

        let om = Proxy::new(&conn, UDISKS_BUS, UDISKS_PATH, OBJ_MANAGER_IFACE)
            .map_err(|e| format!("UDisks2 ObjectManager failed: {e}"))?;
        let objects: ManagedObjects = om
            .call("GetManagedObjects", &())
            .map_err(|e| format!("GetManagedObjects failed: {e}"))?;

        let ifaces = objects
            .get(&OwnedObjectPath::from(obj_path.clone()))
            .ok_or_else(|| "Drive no longer present".to_string())?;

        // Unmount first if currently mounted.
        if let Some(fs_props) = ifaces.get(FS_IFACE)
            && !prop_mount_points(fs_props).is_empty()
        {
            let fs_proxy = Proxy::new(&conn, UDISKS_BUS, obj_path.clone(), FS_IFACE)
                .map_err(|e| format!("UDisks2 Filesystem proxy failed: {e}"))?;
            let _: () = fs_proxy
                .call("Unmount", &(empty_options(),))
                .map_err(|e| format!("Failed to unmount before eject: {e}"))?;
        }

        let drive_path = ifaces
            .get(BLOCK_IFACE)
            .and_then(|b| prop_obj_path(b, "Drive"))
            .ok_or_else(|| "No parent drive object for device".to_string())?;

        let d_obj = ObjectPath::try_from(drive_path.as_str())
            .map_err(|e| format!("Invalid drive path: {e}"))?;
        let d_props = objects
            .get(&OwnedObjectPath::from(d_obj.clone()))
            .and_then(|i| i.get(DRIVE_IFACE));
        let ejectable = d_props.is_some_and(|p| prop_bool(p, "Ejectable"));
        let can_power_off = d_props.is_some_and(|p| prop_bool(p, "CanPowerOff"));

        let drive_proxy = Proxy::new(&conn, UDISKS_BUS, d_obj, DRIVE_IFACE)
            .map_err(|e| format!("UDisks2 Drive proxy failed: {e}"))?;

        if ejectable {
            let _: () = drive_proxy
                .call("Eject", &(empty_options(),))
                .map_err(|e| format!("Failed to eject drive: {e}"))?;
        } else if can_power_off {
            let _: () = drive_proxy
                .call("PowerOff", &(empty_options(),))
                .map_err(|e| format!("Failed to power off drive: {e}"))?;
        }

        Ok(())
    }

    fn watch(
        &self,
        on_change: Box<dyn Fn(DriveChangeEvent) + Send + Sync>,
    ) -> Result<Option<Box<dyn DriveWatcher>>, String> {
        let conn = match Connection::system() {
            Ok(c) => c,
            Err(_) => return Ok(None),
        };

        let rule_added = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(UDISKS_BUS)
            .and_then(|b| b.interface(OBJ_MANAGER_IFACE))
            .and_then(|b| b.member("InterfacesAdded"))
            .map_err(|e| format!("MatchRule error: {e}"))?
            .build();
        let rule_removed = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(UDISKS_BUS)
            .and_then(|b| b.interface(OBJ_MANAGER_IFACE))
            .and_then(|b| b.member("InterfacesRemoved"))
            .map_err(|e| format!("MatchRule error: {e}"))?
            .build();
        let rule_props = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(UDISKS_BUS)
            .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
            .and_then(|b| b.member("PropertiesChanged"))
            .map_err(|e| format!("MatchRule error: {e}"))?
            .build();

        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn)
            .map_err(|e| format!("DBusProxy error: {e}"))?;
        let _ = dbus.add_match_rule(rule_added);
        let _ = dbus.add_match_rule(rule_removed);
        let _ = dbus.add_match_rule(rule_props);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);

        let handle = thread::Builder::new()
            .name("sought-drives-watch".to_string())
            .spawn(move || {
                let iter = MessageIterator::from(&conn);
                for msg in iter {
                    if stop_thread.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(msg) = msg
                        && msg.header().message_type() == zbus::message::Type::Signal
                        && msg.header().sender().is_some_and(|s| s.as_str() == UDISKS_BUS || msg.header().path().is_some_and(|p| p.as_str().starts_with(UDISKS_PATH)))
                    {
                        on_change(DriveChangeEvent::Changed);
                    }
                }
            })
            .ok();

        Ok(Some(Box::new(LinuxDriveWatcher {
            stop,
            _handle: handle,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_MOUNTINFO: &str = "\
24 1 259:2 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
25 24 0:21 / /proc rw,nosuid,nodev,noexec,relatime shared:12 - proc proc rw
26 24 0:22 / /sys rw,nosuid,nodev,noexec,relatime shared:13 - sysfs sysfs rw
27 24 0:23 / /tmp rw,nosuid,nodev shared:14 - tmpfs tmpfs rw
28 24 259:3 / /data rw,relatime shared:15 - btrfs /dev/nvme0n1p3 rw
29 24 0:42 / /mnt/My\\040NAS rw,relatime shared:16 - nfs4 192.168.1.10:/media rw
30 24 0:43 / /mnt/sshbox rw,relatime shared:17 - fuse.sshfs user@host:/srv rw
31 24 7:0 / /snap/core22/100 ro,nodev,relatime shared:18 - squashfs /dev/loop0 ro
";

    #[test]
    fn parse_mountinfo_unescapes_spaces_and_extracts_fields() {
        let entries = parse_mountinfo(SAMPLE_MOUNTINFO);
        assert_eq!(entries.len(), 8);
        assert_eq!(entries[0].mount_point, PathBuf::from("/"));
        assert_eq!(entries[0].fs_type, "ext4");
        assert_eq!(entries[0].source, "/dev/nvme0n1p2");
        assert_eq!(entries[5].mount_point, PathBuf::from("/mnt/My NAS"));
        assert_eq!(entries[5].fs_type, "nfs4");
        assert_eq!(entries[6].fs_type, "fuse.sshfs");
    }

    #[test]
    fn merge_mountinfo_filters_pseudo_and_deduplicates() {
        let entries = parse_mountinfo(SAMPLE_MOUNTINFO);
        let mut drives = vec![DriveInfo {
            id: DriveId("/org/freedesktop/UDisks2/block_devices/nvme0n1p3".into()),
            label: "data".into(),
            volume_label: None,
            kind: DriveKind::Internal,
            state: DriveState::Mounted {
                mount_point: PathBuf::from("/data"),
            },
            target: Some(DriveTarget::Local(PathBuf::from("/data"))),
            device: Some("/dev/nvme0n1p3".into()),
            fs_type: Some("btrfs".into()),
            total_bytes: None,
            available_bytes: None,
            is_removable: false,
            can_mount: false,
            can_unmount: true,
            can_eject: false,
            hint_ignore: false,
        }];

        let opts = DriveListOptions {
            show_home: false,
            hidden_mounts: vec!["/mnt/sshbox".into()],
            ..Default::default()
        };
        merge_mountinfo_entries(&mut drives, &entries, &opts, false);

        let mounts: Vec<_> = drives
            .iter()
            .filter_map(|d| d.state.mount_point().map(|p| p.to_string_lossy().into_owned()))
            .collect();
        assert_eq!(mounts, vec!["/data", "/", "/mnt/My NAS"]);
        assert_eq!(drives[2].kind, DriveKind::Network);
        assert_eq!(drives[2].label, "My NAS");
    }
}
