# OS Icon Retrieval

`sought` retrieves native file, folder, and toolbar icons from the host operating system on Linux, Windows, and macOS, with an optional bundled Papirus-style SVG fallback and minimal inline SVG defaults.

---

## 1. Architecture & Caching

Icon retrieval is split between two crates:
- **`crates/sought-fs`** (`src/mime.rs`, `src/lib.rs`, `src/local.rs`, `src/mock.rs`): MIME type detection (`FileSystem::detect_mime` / `detect_mime_from_bytes`) and Freedesktop icon candidate generation (`icon_candidates_for_mime`).
- **`crates/sought-ui`** (`src/icons.rs`, `src/icons_win.rs`, `src/icons_mac.rs`, `src/papirus.rs`): platform-specific icon extraction, caching, and rendering.

```mermaid
flowchart LR
    LocalFs["sought-fs::FileSystem\n(detect_mime)"] --> Entry["FileEntry { mime_type, path, ext, kind }"]
    Entry --> Tasks["app/tasks.rs: background MIME & icon resolution"]
    Tasks --> Linux["Linux: freedesktop-icons (SVG)"]
    Tasks --> Win["Windows: SHGetFileInfoW (RGBA)"]
    Tasks --> Mac["macOS: NSWorkspace iconForFile (RGBA)"]
    Tasks --> Fallback["Fallback: papirus-icons (optional) / inline SVG"]
    Dialogs["app/dialogs.rs: async IconResolver for conflicts"] --> Linux
    Dialogs --> Win
    Dialogs --> Mac
    Linux --> Handle["IconHandle::Svg | IconHandle::Rgba"]
    Win --> Handle
    Mac --> Handle
    Fallback --> Handle
    Handle --> View["panel.rs: IconSet::icon_for(entry, is_local) (O(1))"]
```

### Unified Handle

`IconHandle` abstracts over vector and raster icons so the UI treats all platforms uniformly:

```rust
pub enum IconHandle {
    Svg(svg::Handle),
    Rgba(image::Handle),
}
```

`IconHandle::view(size)` renders either an `iced::widget::svg` or an `iced::widget::image` at the requested logical size (`16.0` in file rows, `18.0` in the reload toolbar button, `28.0` in tab icons, `9.0` for the symlink badge).

### Two-Phase Caching

To avoid disk I/O or OS shell calls during rendering, `IconSet` separates loading from lookup:
1. **`IconSet::warm_cache(&mut self, entries: &[FileEntry])`**: synchronous cache population helper kept for unit tests and direct callers. File panels and conflict dialogs resolve icons asynchronously via `IconResolver` on background threads (`spawn_blocking` / `spawn_blocking_stream`) and merge results with `IconSet::apply_resolved`.
2. **Background resolution**: `app/tasks.rs` creates an `IconResolver` snapshot and runs MIME plus platform icon resolution in a blocking stream when the directory listing or MIME information changes. Its `ResolvedIcons` result is merged into `IconSet` with `apply_resolved`.
3. **`IconSet::icon_for(&self, entry: &FileEntry, is_local: bool) -> IconHandle`**: pure `O(1)` `HashMap` lookup during `view()`. `is_local` prevents host XDG `special_dirs` from being applied to remote or mock entries whose paths happen to collide with host paths.

| Cache Field | Key | Used For |
| --- | --- | --- |
| `special_dirs` | `PathBuf` | Linux XDG user directories (`Desktop`, `Documents`, `Downloads`, `Music`, `Pictures`, `Videos`, `Home`), populated once in `IconSet::load`. |
| `path_cache` | `PathBuf` | Per-path icons on Windows (folders, `.exe`, `.ico`, `.lnk`, `.cur`) and macOS (directories, `.app`); also receives resolved per-path entries from the background task. |
| `mime_cache` | `String` | Linux MIME strings (e.g. `application/pdf`), Windows extensions (`win-ext:<ext>`), macOS extensions (`mac-ext:<ext>`). |

> **Note:** `warm_cache` stores the resolved handle (or the generic file handle on failure) in `mime_cache`, preventing repeated misses for that MIME key during the same session. Linux name lookup additionally caches negative entries in `icon_name_cache`.

---

## 2. Linux (KDE / Freedesktop)

### Theme Selection

The preferred icon theme name comes from `sought-theme` reading `[Icons] Theme=` in `kdeglobals`, falling back to `gtk-icon-theme-name` in `$XDG_CONFIG_HOME/gtk-3.0/settings.ini` or `gtk-4.0/settings.ini` on non-KDE desktops. `IconSet::load` builds an ordered fallback list without duplicates:
- **Dark mode**: `[preferred, "breeze-dark", "breeze", "Adwaita", "hicolor"]`
- **Light mode**: `[preferred, "breeze", "breeze-dark", "Adwaita", "hicolor"]`

On Linux, `filter_existing_themes` then removes theme names that are not found beneath `$XDG_DATA_HOME/icons`, `~/.icons`, `/usr/local/share/icons`, or `/usr/share/icons`. If none of the names exist, it deliberately retains the original fallback list.

### MIME Type Detection (`crates/sought-fs/src/mime.rs`)

`FileSystem::detect_mime(&self, path, raw_name, is_dir, is_executable)` returns `None` for directories. Its default implementation delegates to `detect_mime_from_bytes(raw_name, None, is_dir, is_executable)` (zero I/O, suitable for remote backends). `LocalFs` and `MockFs` override it to sniff up to 512 bytes for ambiguous regular files. In order, detection runs:
1. **Known filename / extension lookup**: known extensionless names (`Makefile`, `Dockerfile`, `README`, and similar) plus a cached extension key are checked first. Compound `.tar.gz`/`.tar.xz` names use a compound key.
2. **Linux shared MIME database** (`xdg-mime`): on Linux, lazily loads the shared database once via `OnceLock<SharedMimeInfo>`, checks filename/extension probes, and ignores `application/octet-stream`.
3. **In-memory or local content sniffing** (up to 512 bytes): `LocalFs` reads only regular local files; `MockFs` reads from its in-memory file map. Linux passes the sample to `SharedMimeInfo::get_mime_type_for_data`; files outside the Linux build use the executable/content fallbacks below.
4. **Executable bit promotion**: if the file still has no specific MIME type and `is_executable` (`mode & 0o111 != 0`) is true, returns `Some("application/x-executable")`.
5. **Cross-platform fallback**: after Linux filename lookup and in-memory sniffing, `mime_guess::from_ext(ext).first_raw()` supplies an extension guess on all platforms. For compound extensions such as `.tar.gz`, non-Linux platforms fall back to the trailing extension (`gz`) when `mime_guess` has no compound entry.

### Icon Name Resolution

`icon_candidates_for_mime(mime)` builds a deduplicated, most-specific-first list:
1. `xdg-mime` database lookups (`lookup_icon_names`, then `lookup_generic_icon_name`).
2. Standard Freedesktop conversion: `mime.replace('/', "-")` (e.g. `application/pdf` → `application-pdf`).
3. Category fallbacks (`image-x-generic`, `audio-x-generic`, `video-x-generic`, `font-x-generic`, `text-html`, `text-x-script`, `package-x-generic`, `application-x-executable`, `application-octet-stream`, `text-x-generic`).

`resolve_candidates` queries each `(theme, name)` pair using:

```rust
freedesktop_icons::lookup(name)
    .with_theme(theme)
    .with_size(22)
    .with_cache()
    .force_svg()
    .find()
```

If found, the SVG bytes are read immediately on the calling (background) thread and wrapped in `IconHandle::Svg(svg::Handle::from_memory(bytes))`, so rendering never performs disk I/O even after cache eviction.

### Special XDG User Folders

`build_special_dirs` maps `dirs::*_dir()` results to Freedesktop place icons at startup:

| `dirs` helper | Candidate icons |
| --- | --- |
| `dirs::desktop_dir()` | `user-desktop`, `folder-desktop` |
| `dirs::document_dir()` | `folder-documents` |
| `dirs::download_dir()` | `folder-download`, `folder-downloads` |
| `dirs::audio_dir()` | `folder-music`, `folder-sound` |
| `dirs::picture_dir()` | `folder-pictures`, `folder-images` |
| `dirs::video_dir()` | `folder-videos` |
| `dirs::home_dir()` | `user-home` |

### Linux Troubleshooting

- **All files show the generic icon**: check that `xdg-mime` can read `/usr/share/mime` and that an SVG icon theme (e.g. `breeze` or `breeze-dark`) exists under `/usr/share/icons/`.
- **Wrong light/dark icons**: verify `[Icons] Theme=` in `~/.config/kdeglobals` (or `$XDG_CONFIG_HOME/kdeglobals`).
- **PNG-only icon themes**: `force_svg()` intentionally skips `.png` icons. If a theme only ships raster icons for a MIME type, it will fall through to the next theme in `themes` or the fallback SVG.
- **Wrong MIME type for an extensionless file**: check the first 512 bytes of the file and test against the system MIME database (e.g. `xdg-mime query filetype <path>`).
- **Named icons used by the UI**: `folder`, `go-up` / `folder-up`, `text-x-generic` / `application-octet-stream`, `emblem-symbolic-link`, `view-refresh` / `reload`.

---

## 3. Windows (`crates/sought-ui/src/icons_win.rs`)

On Windows (including Windows 11), `extract_shell_icon(path)` queries the Shell API directly, so both file associations and special folders (`Documents`, `Downloads`, `OneDrive`, custom `desktop.ini` folders, etc.) get native icons automatically without a manual special-folder list.

### Extraction Pipeline

1. Initialize COM on the calling worker thread via an RAII `ComGuard` (`CoInitializeEx` with `COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE`, calling `CoUninitialize` on drop when `S_OK`/`S_FALSE`).
2. Encode `path` as null-terminated UTF-16 (`encode_wide().chain(once(0))`).
3. Call `SHGetFileInfoW(wide, 0, &mut shfi, size, SHGFI_ICON | SHGFI_LARGEICON)` to obtain a 32×32 `HICON` (crisp on HiDPI displays, matching macOS).
4. Call `GetIconInfo(h_icon, &mut info)` to get `hbmMask` and `hbmColor` (`HBITMAP`). Both are wrapped in `GdiObjectGuard` so `DeleteObject` always runs on return.
5. Select `hbmColor` (or `hbmMask` for monochrome icons, halving `bmHeight` because mask icons stack AND/XOR bitmaps vertically).
6. Query bitmap dimensions with `GetObjectW` into `BITMAP`.
7. Call `GetDIBits` with a **negative `biHeight`** (`-height`) to request a **32-bit top-down** `BI_RGB` DIB buffer in BGRA byte order.
8. Release `hdc` (`DeleteDC`) and `h_icon` (`DestroyIcon`).
9. Swap R and B channels (`chunk.swap(0, 2)`) to convert BGRA → RGBA.
10. Return `image::Handle::from_rgba(width, height, bgra)`.

### Caching Strategy

- **Per-path (`path_cache`)**: directories and entries with extensions `exe`, `ico`, `lnk`, `cur` (each instance can have its own unique icon).
- **Per-extension (`mime_cache`)**: all other files are keyed as `"win-ext:<lowercase_ext>"`.

### Windows Troubleshooting

- **Extensionless files all share one icon**: because regular files are cached under `win-ext:`, all extensionless files share `"win-ext:"`. If a file has no extension and needs per-file shell lookup, add it to the `per_path` condition in `IconSet::warm_cache`.
- **Transparency glitches on legacy monochrome icons**: when `info.hbmColor.is_null()`, `extract_shell_icon` currently reads `hbmMask` directly without applying the separate AND/XOR mask to punch out alpha.
- **Resource leaks**: ensure every early return after `SHGetFileInfoW` calls `DestroyIcon(h_icon)` and every `CreateCompatibleDC` has a matching `DeleteDC`.
- **Blurry icons on high-DPI displays**: `SHGFI_SMALLICON` requests the system small icon (typically 16×16). Switching to `SHGFI_LARGEICON` (32×32) or `SHGetImageList` gives sharper downscaled icons if needed.
- **Symlink/broken path errors**: `SHGetFileInfoW` returns `0` if the path cannot be queried; `IconSet::icon_for` falls back to `self.folder` or `self.file`.

---

## 4. macOS (`crates/sought-ui/src/icons_mac.rs`)

On macOS, `extract_nsworkspace_icon(path)` uses AppKit via `objc2`, `objc2-foundation`, and `objc2-app-kit` to retrieve native icons for files, `.app` bundles, and special folders (`Desktop`, `Documents`, `Downloads`, `Applications`, `iCloud Drive`, custom folder icons).

### Extraction Pipeline

1. Convert `path` to UTF-8 via `path.to_str()?` and wrap in `NSString::from_str`.
2. Call `NSWorkspace::sharedWorkspace().iconForFile(&ns_path)` to get an `NSImage`.
3. Allocate a `32×32` `NSBitmapImageRep` (8 bits per sample, 4 samples per pixel, alpha enabled, non-planar, `NSCalibratedRGBColorSpace`, `bytesPerRow = 32 * 4`, 32 bpp).
4. Create an `NSGraphicsContext` targeting the bitmap rep, save/set the current graphics context, draw the `NSImage` with `NSCompositingOperation::Copy` into `(0, 0, 32, 32)`, and restore the graphics context.
5. Copy `size * size * 4` bytes from `bitmap_rep.bitmapData()`.
6. **Unpremultiply alpha**: Cocoa stores premultiplied RGBA; for pixels with `0 < a < 255`, divide R, G, B by `a / 255` and clamp to `255` so `iced` renders clean edges.
7. Return `image::Handle::from_rgba(32, 32, rgba)`.

### Caching Strategy

- **Per-path (`path_cache`)**: directories and `.app` bundles.
- **Per-extension (`mime_cache`)**: all other files are keyed as `"mac-ext:<lowercase_ext>"`.

### macOS Troubleshooting

- **Dark fringes / halos around semi-transparent edges**: caused by premultiplied vs straight alpha mismatch. Check the unpremultiplication loop in `icons_mac.rs`.
- **Non-UTF-8 paths return fallback icon**: `path.to_str()?` returns `None` for invalid UTF-8 paths.
- **Extensionless files share one icon**: cached under `"mac-ext:"`, same tradeoff as Windows.
- **Crashing or empty context**: AppKit drawing (`NSGraphicsContext::setCurrentContext`) is performed by `extract_nsworkspace_icon`. The directory task currently calls `resolve_platform_entries` from a blocking stream, so if AppKit requires main-thread use in a future runtime configuration, this extraction must be moved or dispatched back to the UI/main thread.
- **Crispness on Retina displays**: `size` is hardcoded to `32` pixels, which provides 2× supersampling when rendered at `16.0` logical pixels.

---

## 5. Fallbacks, Symlinks & Optional `papirus-icons` Feature

### Optional `papirus-icons` Feature

`crates/sought-ui/Cargo.toml` defines a disabled-by-default feature flag:

```toml
[features]
default = []
papirus-icons = []
```

When enabled (`cargo build -p sought-ui --features papirus-icons`), `resolve_candidates` falls back to curated Papirus-style category SVGs in `crates/sought-ui/src/papirus.rs` (PDF, image, audio, video, archive, executable, script, code, text, and special folders) whenever no OS theme icon matches. When disabled, it falls back directly to the minimal inline SVG constants in `icons.rs`.

### Symlink Overlay Badge

In `crates/sought-ui/src/ui/panel.rs`, `EntryKind::SymlinkDir` and `EntryKind::SymlinkFile` render their underlying icon (folder or MIME icon) inside an `18×18` container and overlay `icons.symlink_badge.view(9.0)` aligned bottom-right using `iced::widget::stack!`. The badge itself is loaded from `emblem-symbolic-link` with an inline SVG arrow fallback (`FALLBACK_SYMLINK_BADGE_SVG`).

---

## 6. Application Icon Integration (`app_icon.rs` & `build.rs`)

[`docs/sought.svg`](sought.svg) is the single source of truth for the application icon:

- **Compile-time rasterization (`crates/sought-ui/build.rs`)**: Rasterizes `docs/sought.svg` via `resvg` into a 256×256 PNG (`OUT_DIR/sought.png`) with no duplicate PNG committed to git. On Windows, it also wraps the PNG into a Vista+ `.ico` and embeds it as a PE icon resource in `sought.exe` (for File Explorer, Task Manager, Taskbar pinning, and Alt+Tab).
- **All platforms**: Every window (main, Options, About, Properties, Progress, Preview, Command Help, and dialogs) is opened via `base_window_settings()`, which attaches `app_icon::window_icon()` and sets Linux `application_id = "sought"`. The About window renders `docs/sought.svg` directly as an SVG.
- **Linux (Wayland & X11)**: Because Wayland compositors ignore `set_window_icon` and resolve icons via `.desktop` entries matching `app_id`, `app_icon::ensure_linux_desktop_integration()` (gated behind the default `desktop-integration` Cargo feature so package maintainers can disable it at compile time) runs once at production startup (`Sought::new()`, never in tests) before opening the main window. Unless a system-wide or user `sought.desktop` already exists, it installs `sought.desktop` and `hicolor/scalable/apps/sought.svg` into `$XDG_DATA_HOME` and refreshes `kbuildsycoca6` when present.
- **Windows**: `app_icon::apply_windows_window_icon()` also sends `WM_SETICON` for both `ICON_BIG` and `ICON_SMALL` to the main `HWND`.
- **macOS**: `app_icon::apply_macos_app_icon()` sets `NSApplication::sharedApplication().setApplicationIconImage(...)` on the main thread at startup so the Dock and Cmd+Tab switcher display the icon even when running unbundled (`cargo run`).

---

## 7. Source File Reference

| File | Responsibility |
| --- | --- |
| [`crates/sought-fs/src/mime.rs`](../crates/sought-fs/src/mime.rs) | `detect_mime_from_bytes` (Linux `xdg-mime` + optional in-memory sniffing + `+x` bit, `mime_guess` fallback) and `icon_candidates_for_mime` |
| [`crates/sought-fs/src/local.rs`](../crates/sought-fs/src/local.rs) | Lists local entries with `mime_type: None` (populated asynchronously via `FileSystem::detect_mime`) and guards regular files so FIFOs/devices never block |
| [`crates/sought-ui/src/app_icon.rs`](../crates/sought-ui/src/app_icon.rs) | Cross-platform application icon (`window_icon`, Linux XDG desktop/SVG registration, Windows `WM_SETICON`, macOS `NSApplication` icon) |
| [`crates/sought-ui/build.rs`](../crates/sought-ui/build.rs) | Rasterizes `docs/sought.svg` to `OUT_DIR/sought.png` and embeds `sought.ico` as a Win32 PE resource in `sought.exe` on Windows |
| [`crates/sought-ui/src/icons.rs`](../crates/sought-ui/src/icons.rs) | `IconHandle`, `IconSet`, caching (`warm_cache` / `icon_for`), Linux theme lookup, special XDG folders, inline SVG fallbacks |
| [`crates/sought-ui/src/icons_win.rs`](../crates/sought-ui/src/icons_win.rs) | Windows `SHGetFileInfoW` → RGBA extraction |
| [`crates/sought-ui/src/icons_mac.rs`](../crates/sought-ui/src/icons_mac.rs) | macOS `NSWorkspace::iconForFile` → RGBA extraction |
| [`crates/sought-ui/src/papirus.rs`](../crates/sought-ui/src/papirus.rs) | Optional bundled Papirus-style category SVGs (`--features papirus-icons`) |
| [`crates/sought-ui/src/ui/panel.rs`](../crates/sought-ui/src/ui/panel.rs) | Icon rendering (`16.0`), vertical centering, and symlink badge overlay (`stack!`) |
| [`crates/sought-ui/src/app/tasks.rs`](../crates/sought-ui/src/app/tasks.rs) | Runs background MIME & platform icon resolution for startup and directory updates, then sends `ResolvedIcons` back to the UI |
| [`crates/sought-ui/src/app/dialogs.rs`](../crates/sought-ui/src/app/dialogs.rs) | Resolves file conflict dialog icons asynchronously via `IconResolver` and `Message::ConflictIconsReady` |
