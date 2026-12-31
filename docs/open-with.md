# Open With & OS Default Applications

This document explains how `sought` discovers installed applications ("openers"), launches files with them, and persistently updates OS-wide default file associations across Linux, Windows, and macOS via the GUI-free `crates/sought-apps` crate.

---

## 1. Architecture Overview

Application discovery, launching, and default-association management are isolated behind the [`AppRegistry`](../crates/sought-apps/src/lib.rs) trait in `crates/sought-apps` and injected into `sought-ui` through `AppDeps::app_registry`:

| Type | Role |
| --- | --- |
| `AppRegistry` | Trait with `default_app_support()`, `apps_for_file(path, mime_type)`, `all_apps()`, `launch_app(app_id, path)`, `set_default_app(app_id, path, mime_type)`, and `open_system_default_chooser(path)`. |
| `SystemAppRegistry` | Production implementation delegating to the OS-specific module (`linux.rs`, `windows.rs`, `macos.rs`). |
| `MockAppRegistry` | In-memory test double supporting configurable `DefaultAppSupport`, recommended/all app lists, and recorded `AppRegistryEvent` assertions. |
| `DefaultAppSupport` | `Direct` (Linux, macOS), `SystemChooser` (Windows 10/11), or `Unsupported`. |

All queries, icon lookups (`IconResolver::resolve_app_icons`), launches, and default-app updates run off the UI thread via `spawn_blocking` with a `MenuState::open_with_gen` generation guard so stale async results never overwrite a newer menu or dialog.

---

## 2. Linux (Freedesktop / XDG)

Implementation: [`crates/sought-apps/src/linux.rs`](../crates/sought-apps/src/linux.rs).

### Discovering Available Openers

1. **MIME type & parent inheritance chain**:
   - Uses the entry's already-detected `mime_type` when available; otherwise queries `xdg_mime::SharedMimeInfo` by filename and, if ambiguous, sniffs up to 512 bytes (skipping non-regular files such as FIFOs/devices).
   - Walks parent MIME types via `SharedMimeInfo::get_parents` (e.g. `text/x-rust` → `text/plain`), so editors registered for generic parent types automatically appear.
2. **Association precedence (`mimeapps.list`)**:
   - Reads `$XDG_CONFIG_HOME/<desktop>-mimeapps.list`, `$XDG_CONFIG_HOME/mimeapps.list`, `$XDG_CONFIG_DIRS/...`, and `applications/...` (highest precedence first, using `XDG_CURRENT_DESKTOP`).
   - Collects:
     - `[Default Applications]` — first matching entry per MIME type; the most specific MIME type in the inheritance chain wins and is marked `is_default = true`.
     - `[Added Associations]` — user/system-added openers.
     - `[Removed Associations]` — openers explicitly suppressed for the MIME type.
3. **Fast cache lookup (`mimeinfo.cache`)**:
   - Reads `mimeinfo.cache` (`[MIME Cache]`) from each XDG `applications/` directory (`$XDG_DATA_HOME/applications`, then `$XDG_DATA_DIRS/applications`).
   - Only parses the matched `.desktop` files instead of scanning all installed applications (typically ~1–5 ms cold).
4. **`.desktop` parsing**:
   - Extracts `Type`, `Name`, `Exec`, `Icon`, `Terminal`, `NoDisplay`, and `Hidden` from `[Desktop Entry]`.
   - Skips entries where `Type != Application` or `Hidden=true`. `apps_for_file()` **includes** `NoDisplay=true` entries that explicitly register for the MIME type in `mimeinfo.cache` / `[Added Associations]` (e.g. viewers like `mupdf.desktop`), while `all_apps()` still omits `NoDisplay=true` entries.
   - Maps hyphenated Flatpak/subdirectory desktop IDs (e.g. `org.kde.kate.desktop` or `kde4-kate.desktop`) by checking both direct and `-` → `/` relative paths.
5. **All Applications (`all_apps`)**:
   - Recursively scans XDG `applications/` directories (deduplicated by desktop ID, highest-precedence dir wins), filters out `NoDisplay`/`Hidden` entries, and sorts alphabetically by `Name`.

### Launching & App Icons

- **Launch (`launch_app`)**: Locates the `.desktop` file, splits `Exec` respecting quotes/escapes, expands Freedesktop field codes (`%f`/`%F` → file path, `%u`/`%U` → `file://` URI, `%%` → `%`, strips `%i`/`%c`/`%k`/etc.), wraps `Terminal=true` apps in `$TERMINAL` or a detected terminal emulator (`konsole`, `x-terminal-emulator`, `alacritty`, `kitty`, `wezterm`, `gnome-terminal`, `xterm`), and spawns detached with null stdio.
- **Icons (`resolve_linux_app_icon` in `icons.rs`)**: Loads absolute icon paths directly (SVG or raster), otherwise queries `freedesktop_icons::lookup` across the active icon themes (SVG first, then PNG/raster fallback), and finally checks `/usr/share/pixmaps/<icon>.{svg,png}`.

### Persistently Setting the Default Opener

- **`DefaultAppSupport::Direct`**: Writes atomically to `$XDG_CONFIG_HOME/mimeapps.list` (default `~/.config/mimeapps.list`) via a temporary file (`mimeapps.list.tmp`) + `rename`:
  - Replaces any existing `<mime>=...` line under `[Default Applications]` with `<mime>=<desktop_id>;`.
  - Creates `[Default Applications]` if missing while preserving all other sections (`[Added Associations]`, `[Removed Associations]`, comments, and unrelated MIME types).
  - Respected OS-wide by KDE, GNOME, XFCE, and `xdg-open`.

---

## 3. Windows

Implementation: [`crates/sought-apps/src/windows.rs`](../crates/sought-apps/src/windows.rs).

### Discovering Available Openers

1. **Current default & registered openers (`apps_for_file`)**:
   - Initializes COM STA (`CoInitializeEx`) for Shell API calls on worker threads.
   - Queries `AssocQueryStringW` for the file's `.ext` with `ASSOCSTR_EXECUTABLE`, `ASSOCSTR_APPID`, and `ASSOCSTR_FRIENDLYAPPNAME` to identify the default handler.
   - Enumerates all registered Win32 and MSIX/UWP handlers via `SHAssocEnumHandlers(dot_ext, ASSOC_FILTER_NONE)` (`IEnumAssocHandlers` / `IAssocHandler`), reading `GetName()`, `GetUIName()`, `GetIconLocation()` (preserving negative resource IDs), and `IsRecommended()`.
   - Orders the default handler first, followed by recommended handlers, then remaining registered handlers (alphabetically).
   - Falls back to `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.ext\OpenWithList` (with `App Paths` + environment-variable expansion) only if `SHAssocEnumHandlers` fails or returns empty.
2. **All Applications (`all_apps`)**:
   - Enumerates installed desktop and MSIX/UWP applications via `SHGetKnownFolderItem(&FOLDERID_AppsFolder)` (`IEnumShellItems` / `IShellItem`), using `SIGDN_NORMALDISPLAY` for localized display names and `SIGDN_PARSING` for launch IDs.
   - Merges `HKCU`/`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths` entries (expanding `%env%` variables and stripping quotes), deduplicated case-insensitively and sorted by display name.

### Launching & App Icons

- **Open default (`open_default`)**: Invokes Win32 `ShellExecuteExW` directly (`lpVerb = "open"`, `SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI`, parent directory as `lpDirectory`), avoiding intermediate shells and reporting real Win32 errors.
- **Launch (`launch_app`)**: Matches `app_id` against `SHAssocEnumHandlers(dot_ext, ASSOC_FILTER_NONE)` and invokes `IAssocHandler::Invoke` with a `SHCreateDataObject` PIDL (supporting Win32, DDE, and MSIX/UWP handlers). Falls back to spawning the env-expanded executable with the file's parent directory as `current_dir`.
- **Icons**: Uses `icons_win::extract_resource_icon(path, index, 32)` (`SHDefExtractIconW`, supporting both zero-based indices and negative resource IDs returned by `IAssocHandler::GetIconLocation`), falling back to `extract_shell_icon`.

### Persistently Setting the Default Opener

- **`DefaultAppSupport::SystemChooser`**:
  - Windows 10 and Windows 11 protect `HKCU\...\FileExts\.ext\UserChoice` with a cryptographic hash (and the UserChoice Protection Driver on modern Windows 11). Programmatic default-app overrides (`OAIF_ALLOW_REGISTRATION`, direct registry edits) are ignored or blocked by the OS.
  - Because of this, `sought` does **not** attempt to write `UserChoice` or show the Shift-hold **"Always open with"** label on Windows.
  - Instead, the `Open With` dialog displays a **"Change default in Windows..."** button that passes the main window's native `HWND` to `SHOpenWithDialog(hwnd, &OPENASINFO { pcszFile, pcszClass: NULL, oaifInFlags: OAIF_EXEC })` so the chooser stays modal above `sought` and lets the user click **Always** in Windows' trusted system UI.

---

## 4. macOS

Implementation: [`crates/sought-apps/src/macos.rs`](../crates/sought-apps/src/macos.rs).

### Discovering Available Openers

1. **Recommended openers (`apps_for_file`)**:
   - Converts the file path to `NSURL::fileURLWithPath` and queries `NSWorkspace::sharedWorkspace()`.
   - `URLForApplicationToOpenURL` identifies the current default `.app` bundle (placed first with `is_default = true`).
   - `URLsForApplicationsToOpenURL` lists all Launch Services–registered applications capable of opening the file.
2. **All Applications (`all_apps`)**:
   - Scans `/Applications`, `/System/Applications`, and `~/Applications` (depth 2, deduplicated by bundle path) for `.app` bundles, sorted alphabetically.

### Launching & App Icons

- **Launch (`launch_app`)**: Spawns detached `open -a <app_bundle_path> <file_path>`.
- **Icons**: Batches `AppIconSource::BundlePath` entries through `icons_mac::extract_nsworkspace_icons_batch` at 32 px (2× HiDPI for 16 logical px).

### Persistently Setting the Default Opener

- **`DefaultAppSupport::Direct`** (macOS 12+):
  - Resolves the file extension's uniform type identifier via `UTType::typeWithFilenameExtension:`.
  - Calls `NSWorkspace::sharedWorkspace().setDefaultApplicationAtURL:toOpenContentType:completionHandler:` and waits on an `mpsc` channel inside the worker thread for the completion handler result.
  - Updates Launch Services OS-wide (macOS may display a system confirmation prompt depending on OS version/entitlements).

---

## 5. Summary Comparison

| Platform | Recommended Openers | All Applications | Set OS-Wide Default | `DefaultAppSupport` |
| --- | --- | --- | --- | --- |
| **Linux** | `xdg-mime` parent chain + `mimeapps.list` + `mimeinfo.cache` + targeted `.desktop` files | Recursive XDG `applications/` scan | Atomic write to `$XDG_CONFIG_HOME/mimeapps.list` (`[Default Applications]`) | `Direct` |
| **Windows** | `SHAssocEnumHandlers(ASSOC_FILTER_NONE)` + `AssocQueryStringW` (Win32 + MSIX/UWP, `OpenWithList` fallback) | `FOLDERID_AppsFolder` + `App Paths` (env-expanded) | `SHOpenWithDialog(hwnd, OAIF_EXEC)` native chooser (due to `UserChoice` hash/UCPD) | `SystemChooser` |
| **macOS** | `NSWorkspace` `URLForApplicationToOpenURL` / `URLsForApplicationsToOpenURL` | `/Applications`, `/System/Applications`, `~/Applications` (depth 2) | `NSWorkspace` `setDefaultApplicationAtURL:toOpenContentType:completionHandler:` | `Direct` |
