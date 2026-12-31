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

## 2. Linux (Freedesktop / XDG via GIO)

Implementations: [`crates/sought-apps/src/linux.rs`](../crates/sought-apps/src/linux.rs) and [`crates/sought-apps/src/mimeapps.rs`](../crates/sought-apps/src/mimeapps.rs).

### Discovering Available Openers

1. **Content type resolution (`resolve_content_type`)**:
   - Uses the entry's already-detected `mime_type` when available; otherwise queries `gio::content_type_guess` by filename and, when uncertain, sniffs up to 512 bytes from regular files/symlinks (skipping FIFOs/devices).
2. **Recommended & default openers (`apps_for_file`)**:
   - Queries `gio::AppInfo::default_for_type(&ctype, false)` and `gio::AppInfo::all_for_type(&ctype)`.
   - Places the current default first (`is_default = true`) and deduplicates by desktop ID and `(name, commandline)`.
   - Honors full Freedesktop specs (inheritance, `mimeapps.list` including desktop-specific lists, `OnlyShowIn`/`NotShowIn`, `TryExec`, localization, and `mimeinfo.cache`).
3. **All Applications (`all_apps`)**:
   - Queries `gio::AppInfo::all()`, filters with `app.should_show()`, deduplicates by ID, and sorts alphabetically by `Name`.

### Launching & App Icons

- **Default open (`sought_apps::open_default_with_context`)**: Cross-platform entry point used by `sought-ui` (with `open_default` kept as a convenience wrapper). On Linux, converts local paths to `file://` URIs via `gio::File::for_path` (preserving existing URI schemes such as `https://` or `mailto:`) and invokes `gio::AppInfo::launch_default_for_uri` with a custom `GAppLaunchContext` subclass when activation hints are present. On non-Linux platforms, delegates to `open::that_detached`.
- **Launch specific app (`launch_app`)**: Finds the matching `gio::AppInfo` by `id` from `gio::AppInfo::all()` and calls `app.launch(&[gio::File::for_path(path)], launch_ctx.as_ref())`, letting GIO handle `Exec=` parsing, field-code expansion, URI encoding, `DBusActivatable`, `Path`, and `Terminal=true`.
- **Foreground activation hints (`crates/sought-ui/src/activation/`)**:
  - **Wayland**: A dedicated secondary `wayland-client` queue (`sought-wayland-activation`) binds `wl_seat` + `xdg_activation_v1`, tracks the latest keyboard/pointer/touch `serial` + `wl_surface`, and requests a single-use token (250 ms timeout) *before* closing dialogs or spawning the launch task.
  - **X11**: On the worker thread, `x11rb` reads `_NET_WM_USER_TIME` on the main window (falling back to an ICCCM zero-length `ChangeProperty` server timestamp) and formats `DESKTOP_STARTUP_ID` as `sought-<pid>-<seq>_TIME<timestamp>`.
  - **Delivery**: `sought-apps` registers a lightweight `GAppLaunchContext` subclass overriding `get_startup_notify_id` (so `DBusActivatable=true` apps receive `activation-token` / `desktop-startup-id` in D-Bus `platform_data`) and also sets `XDG_ACTIVATION_TOKEN` / `DESKTOP_STARTUP_ID` via `setenv` for standard `Exec=` launches. Custom commands (`open_with`, `edit_file`, `open_terminal`) receive the same environment variables.
- **Icons (`resolve_linux_app_icon` in `icons.rs`)**: Reads `app.icon()` (`gio::ThemedIcon` name, `gio::FileIcon` path, or `IconExt::to_string`), then resolves it asynchronously via `freedesktop_icons::lookup` and `/usr/share/pixmaps/<icon>.{svg,png}`.

### Persistently Setting the Default Opener

- **`DefaultAppSupport::Direct`** ([`mimeapps.rs`](../crates/sought-apps/src/mimeapps.rs)):
  - **Spec-ordered target selection**: Checks user-writable candidates in [Freedesktop MIME Apps Spec `#file`](https://specifications.freedesktop.org/mime-apps/latest-single/#file) order:
    1. `$XDG_CONFIG_HOME/$desktop-mimeapps.list` (for each lowercased, deduplicated entry in `$XDG_CURRENT_DESKTOP`, e.g. `kde-mimeapps.list`, `gnome-mimeapps.list`).
    2. `$XDG_CONFIG_HOME/mimeapps.list`.
  - Writes to the **first existing file** so desktop-specific overrides like `kde-mimeapps.list` are never shadowed/skipped. Falls back to creating `$XDG_CONFIG_HOME/mimeapps.list` only if none exist yet. Non-`NotFound` metadata/read errors (including permission errors or non-UTF-8 files) are surfaced immediately without modifying anything.
  - **Strict INI validation & format-preserving editing (`ini-edit`)**: Parses the existing file with `ini_edit::parse_with` (`allow_no_value: false`, `inline_comments: false`). If any parse errors exist, returns an **exhaustive multi-line error** listing the file path and every reported `Line <line>:<col>: <message> ("<snippet>")` without modifying or replacing the file. When valid, updates `[Default Applications]` with `ini_edit::editor::Editor` (`SeparatorSpacing::Compact`), preserving comments, ordering, blank lines, and all other sections/keys, then writes atomically via a sibling `.tmp` file + `rename`.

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

- **Open default (`open_default`)**: Calls `AllowSetForegroundWindow(ASFW_ANY)` (also called synchronously on the UI thread before closing dialogs / spawning workers via `LaunchActivation::prepare_launch_context`) and invokes Win32 `ShellExecuteExW` directly (`hwnd = owner_hwnd`, `lpVerb = "open"`, `SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI`, parent directory as `lpDirectory`), avoiding intermediate shells and reporting real Win32 errors.
- **Launch (`launch_app`)**: Calls `AllowSetForegroundWindow(ASFW_ANY)`, matches `app_id` against `SHAssocEnumHandlers(dot_ext, ASSOC_FILTER_NONE)` and invokes `IAssocHandler::Invoke` with a `SHCreateDataObject` PIDL (supporting Win32, DDE, and MSIX/UWP handlers). Falls back to spawning the env-expanded executable with the file's parent directory as `current_dir`. Custom commands (`open_with`, `edit_file`, `open_terminal`) also grant `AllowSetForegroundWindow(ASFW_ANY)` before spawning.
- **Icons**: Uses `icons_win::extract_resource_icon(path, index, 32)` (`SHDefExtractIconW`, supporting both zero-based indices and negative resource IDs returned by `IAssocHandler::GetIconLocation`), falling back to `extract_shell_icon`.

### Persistently Setting the Default Opener

- **`DefaultAppSupport::SystemChooser`**:
  - Windows 10 and Windows 11 protect `HKCU\...\FileExts\.ext\UserChoice` with a cryptographic hash (and the UserChoice Protection Driver on modern Windows 11). Programmatic default-app overrides (`OAIF_ALLOW_REGISTRATION`, direct registry edits) are ignored or blocked by the OS.
  - Because of this, `sought` does **not** attempt to write `UserChoice` or show the Shift-hold **"Always open with"** label on Windows.
  - Instead, the `Open With` dialog displays a **"Change default in Windows..."** button that passes the main window's native `HWND` to `SHOpenWithDialog(hwnd, &OPENASINFO { pcszFile, pcszClass: NULL, oaifInFlags: OAIF_EXEC })` so the chooser stays modal above `sought` and lets the user click **Always** in Windows' trusted system UI.

---

## 4. macOS (12+)

Implementation: [`crates/sought-apps/src/macos.rs`](../crates/sought-apps/src/macos.rs).

### Discovering Available Openers

1. **Recommended openers (`apps_for_file`)**:
   - Converts the file path to `NSURL::fileURLWithPath` and queries `NSWorkspace::sharedWorkspace()`.
   - `URLForApplicationToOpenURL` identifies the current default `.app` bundle (placed first with `is_default = true`), honoring per-file Finder overrides (`com.apple.LaunchServices.OpenWith`).
   - `URLsForApplicationsToOpenURL` lists all Launch Services–registered applications capable of opening the file.
   - Deduplicates bundles by canonicalized path (avoiding duplicate entries for symlinked/Cryptex apps such as Safari) and uses `NSFileManager::displayNameAtPath:` for localized display names.
2. **All Applications (`all_apps`)**:
   - Scans `/Applications`, `/System/Applications`, `/System/Library/CoreServices/Applications`, and `~/Applications` (depth 2, deduplicated by canonical bundle path) for `.app` bundles, sorted alphabetically.

### Launching & App Icons

- **Open default (`open_default`)**: Calls `NSWorkspace::sharedWorkspace().openURL_configuration_completionHandler` with `activates = true` (supporting both local paths and URIs without spawning `/usr/bin/open`), awaits the completion handler on the worker thread to surface `NSError::localizedDescription()` on failure, and returns `LaunchOutcome { target_pid }`.
- **Launch (`launch_app`)**: Calls `NSWorkspace::sharedWorkspace().openURLs_withApplicationAtURL_configuration_completionHandler` with `activates = true` (no subprocess spawn), reports Launch Services errors directly to the UI, and returns `LaunchOutcome { target_pid }`.
- **Post-launch cooperative activation (macOS 14+ Sonoma/Sequoia)**: On `Message::LaunchFinished(Ok(outcome))`, `LaunchActivation::activate_after_launch` runs on the main UI thread, looks up `NSRunningApplication::runningApplicationWithProcessIdentifier(pid)`, yields activation via `NSApp.yieldActivationToApplication:` (checked dynamically with `respondsToSelector:`), and calls `activateWithOptions:`.
- **Icons**: Batches `AppIconSource::BundlePath` entries through `icons_mac::extract_nsworkspace_icons_batch` at 32 px (2× HiDPI for 16 logical px).

### Persistently Setting the Default Opener

- **`DefaultAppSupport::Direct`** (macOS 12+):
  - Resolves the file's content type via `NSURLContentTypeKey` (`getResourceValue:forKey:error:`), handling extensionless files as well as regular extensions, and falls back to `objc2_uniform_type_identifiers::UTType::typeWithFilenameExtension:`.
  - Calls `NSWorkspace::sharedWorkspace().setDefaultApplicationAtURL:toOpenContentType:completionHandler:` and waits on a one-shot `mpsc` channel inside the worker thread for the completion handler result.
  - Updates Launch Services OS-wide (macOS may display a system confirmation prompt depending on OS version/entitlements).

---

## 5. Summary Comparison

| Platform | Recommended Openers | All Applications | Set OS-Wide Default | `DefaultAppSupport` |
| --- | --- | --- | --- | --- |
| **Linux** | `gio::AppInfo::default_for_type` + `all_for_type` (`content_type_guess`) | `gio::AppInfo::all` (`should_show`) | Spec-ordered `$desktop-mimeapps.list` / `mimeapps.list` via `ini-edit` (exhaustive errors, atomic write) | `Direct` |
| **Windows** | `SHAssocEnumHandlers(ASSOC_FILTER_NONE)` + `AssocQueryStringW` (Win32 + MSIX/UWP, `OpenWithList` fallback) | `FOLDERID_AppsFolder` + `App Paths` (env-expanded) | `SHOpenWithDialog(hwnd, OAIF_EXEC)` native chooser (due to `UserChoice` hash/UCPD) | `SystemChooser` |
| **macOS 12+** | `NSWorkspace` `URLForApplicationToOpenURL` / `URLsForApplicationsToOpenURL` (localized names, canonical dedup) | `/Applications`, `/System/Applications`, `/System/Library/CoreServices/Applications`, `~/Applications` (depth 2) | `NSWorkspace` `setDefaultApplicationAtURL:toOpenContentType:completionHandler:` (`NSURLContentTypeKey` + `UTType` fallback) | `Direct` |
