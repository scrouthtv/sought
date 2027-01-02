# Drives & Drive Bar (`sought-drives`)

`sought` displays a compact **drive shortcut bar** above each panel's tab row, backed by the GUI-free `crates/sought-drives` crate.

---

## 1. Architecture & `DriveManager` Trait

`DriveManager` (`crates/sought-drives/src/lib.rs`) abstracts drive discovery, mounting, unmounting, ejecting, and hotplug watching:

- `list_drives(&DriveListOptions) -> Result<Vec<DriveInfo>, String>`
- `mount(&DriveId) -> Result<PathBuf, String>`
- `unmount(&DriveId) -> Result<(), String>`
- `eject(&DriveId) -> Result<(), String>`
- `watch(on_change) -> Result<Option<Box<dyn DriveWatcher>>, String>`

Every `DriveInfo` carries a `DriveTarget`:
- `DriveTarget::Local(PathBuf)` — local or OS-mounted network volume.
- `DriveTarget::Remote { uri, display_host }` — extensible hook for future `sought-remote` backends.

### Platform Backends (`SystemDriveManager`)

| Platform | Discovery | Mount / Unmount / Eject | Hotplug |
| --- | --- | --- | --- |
| Linux | UDisks2 over D-Bus (`zbus::blocking`) merged with `/proc/self/mountinfo` (falls back gracefully when `udisksd` is unavailable) | UDisks2 `Filesystem.Mount` / `Unmount`, `Drive.Eject` / `PowerOff` | D-Bus `InterfacesAdded`, `InterfacesRemoved`, `PropertiesChanged` signals |
| Windows | `GetLogicalDrives`, `GetDriveTypeW`, `GetVolumeInformationW`, `GetDiskFreeSpaceExW`, plus unmounted volumes via `FindFirstVolumeW` | `DeviceIoControl` (`FSCTL_LOCK_VOLUME`, `FSCTL_DISMOUNT_VOLUME`, `IOCTL_STORAGE_EJECT_MEDIA`) | Hidden `HWND_MESSAGE` window listening for `WM_DEVICECHANGE` |
| macOS | Root `/` + `/Volumes/*` with `statvfs` (system helper volumes tagged `hint_ignore`) | `diskutil mount` / `unmount` / `eject` | `notify` watcher on `/Volumes` |

### Hermetic Testing (`MockDriveManager`)

`MockDriveManager` (`crates/sought-drives/src/mock.rs`) implements `DriveManager` entirely in memory with hotplug simulation (`simulate_hotplug()`), call recording (`take_calls()`), and error injection. It is injected into `AppDeps::drive_manager` for E2E tests and headless screenshot generation.

---

## 2. Clean Labeling & UUID Handling (`label.rs`)

Desktop environments often mount removable disks under raw UUID or serial paths (e.g. `/run/media/user/5A3E-91F2`). `format_drive_label` resolves button labels in priority order:

1. `Home` shortcut → `"Home"`
2. Windows drive letter (`C:\`) → `"C:"`
3. Unix root (`/`) → `"/"`
4. Non-empty, non-UUID `volume_label`
5. Meaningful mountpoint basename when not UUID-like (e.g. `/data` → `"data"`)
6. Network share basename (e.g. `//nas/media` → `"media"`)
7. Fallback compact size via `sought_fs::format_size` (e.g. `"32G"`) or short device name (`"sdb1"`). Duplicate fallback labels are disambiguated with the device name (`"32G (sdb1)"`).

Hovering any drive button displays a tooltip with the full mount path (or `"Unmounted — click to mount"`), device, filesystem type, and free/total space formatted with `sought_fs::format_size`.

---

## 3. UI Interaction

- **Left-click (mounted)**: navigates to the drive's root mountpoint or its last visited directory (controlled by `[drives].click_behavior`), respecting locked tabs.
- **Left-click (unmounted)**: marks the button busy, mounts asynchronously off the UI thread, refreshes the drive list, and navigates into the newly mounted path.
- **Middle-click**: opens the drive in a new tab.
- **Right-click**: opens a context menu with **Open**, **Open in New Tab** / **Mount**, **Unmount**, **Safely Eject**, and **Refresh Drives**. Unmounting or ejecting a drive currently open in any tab safely navigates that tab back to `Home` (or `/`).

---

## 4. Configuration (`[drives]`)

```toml
[drives]
show_drive_bar = true
show_home = true
show_unmounted = true
show_ignored = false
click_behavior = "root" # "root" | "last_visited"
hidden_mounts = []
```

- `show_drive_bar`: toggle the drive bar above each panel's tab row.
- `show_home`: include the synthetic `Home` shortcut button.
- `show_unmounted`: show unmounted block devices (dimmed style).
- `show_ignored`: override OS `HintIgnore` flags to display hidden/system volumes.
- `click_behavior`: `"root"` (always go to mountpoint root) or `"last_visited"` (restore last visited directory on that drive; clicking the already-active drive returns to its root).
- `hidden_mounts`: list of mountpoints, drive IDs, or device paths to hide from the drive bar.

Remote drive targets carry a typed provider root. Clicking one resolves it through the mount registry, using the current tab or a new tab according to the click action. OS drive mounting continues to return native mount paths.
