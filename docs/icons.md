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
    Entry --> Warm["IconSet::warm_cache(entries)"]
    Warm --> Linux["Linux: freedesktop-icons (SVG)"]
    Warm --> Win["Windows: SHGetFileInfoW (RGBA)"]
    Warm --> Mac["macOS: NSWorkspace iconForFile (RGBA)"]
    Warm --> Fallback["Fallback: papirus-icons (optional) / inline SVG"]
    Linux --> Handle["IconHandle::Svg | IconHandle::Rgba"]
    Win --> Handle
    Mac --> Handle
    Fallback --> Handle
    Handle --> View["panel.rs: IconSet::icon_for(entry) (O(1))"]
```

### Unified Handle

`IconHandle` abstracts over vector and raster icons so the UI treats all platforms uniformly:

```rust
pub enum IconHandle {
    Svg(svg::Handle),
    Rgba(image::Handle),
}
```

`IconHandle::view(size)` renders either an `iced::widget::svg` or an `iced::widget::image` at the requested logical size (`16.0` in file rows, `18.0` in the icon toolbar, `9.0` for the symlink badge).

### Two-Phase Caching

To avoid disk I/O or OS shell calls during rendering, `IconSet` separates loading from lookup:
1. **`IconSet::warm_cache(&mut self, entries: &[FileEntry])`**: called in `app/dialogs.rs` on file conflicts, with background icon resolution triggered in `app/tasks.rs` on startup and directory updates.
2. **`IconSet::icon_for(&self, entry: &FileEntry) -> IconHandle`**: pure `O(1)` `HashMap` lookup during `view()`.

| Cache Field | Key | Used For |
| --- | --- | --- |
| `special_dirs` | `PathBuf` | Linux XDG user directories (`Desktop`, `Documents`, `Downloads`, `Music`, `Pictures`, `Videos`, `Home`), populated once in `IconSet::load`. |
| `path_cache` | `PathBuf` | Per-path icons on Windows (folders, `.exe`, `.ico`, `.lnk`, `.cur`) and macOS (folders, `.app`). |
| `mime_cache` | `String` | Linux MIME strings (e.g. `application/pdf`), Windows extensions (`win-ext:<ext>`), macOS extensions (`mac-ext:<ext>`). |

> **Note:** On `warm_cache` misses, Linux inserts `self.file.clone()` into `mime_cache` so missing MIME icons are only queried once per session.

---

## 2. Linux (KDE / Freedesktop)

### Theme Selection

The preferred icon theme name comes from `sought-theme` reading `[Icons] Theme=` in `kdeglobals`. `IconSet::load` builds an ordered fallback list without duplicates:
- **Dark mode**: `[preferred, "breeze-dark", "breeze", "Adwaita", "hicolor"]`
- **Light mode**: `[preferred, "breeze", "breeze-dark", "Adwaita", "hicolor"]`

### MIME Type Detection (`crates/sought-fs/src/mime.rs`)

`FileSystem::detect_mime(&self, path, raw_name, is_dir, is_executable)` returns `None` for directories. Its default implementation delegates to `detect_mime_from_bytes(raw_name, None, is_dir, is_executable)` (zero I/O, suitable for remote backends). `LocalFs` and `MockFs` override it to sniff up to 512 bytes for extensionless regular files. In order, detection runs:
1. **Shared MIME database** (`xdg-mime`): lazily loads `/usr/share/mime` once via `OnceLock<SharedMimeInfo>`.
2. **Filename globbing** (zero I/O): calls `db.get_mime_types_from_file_name(raw_name)`. Returns the first match unless it is `application/octet-stream`.
3. **Content sniffing** (512-byte read): for extensionless or ambiguous files, reads up to 512 bytes from `path` and calls `db.get_mime_type_for_data(&buf[..n])`. Ignores `application/octet-stream`.
4. **Executable bit promotion**: if the file still has no specific MIME type and `is_executable` (`mode & 0o111 != 0`) is true, returns `Some("application/x-executable")`.
5. **Cross-platform fallback**: `mime_guess::from_path(raw_name).first_raw()`.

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

If found, the path is wrapped in `IconHandle::Svg(svg::Handle::from_path(path))`.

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

1. Encode `path` as null-terminated UTF-16 (`encode_wide().chain(once(0))`).
2. Call `SHGetFileInfoW(wide, 0, &mut shfi, size, SHGFI_ICON | SHGFI_SMALLICON)` to obtain an `HICON`.
3. Call `GetIconInfo(h_icon, &mut info)` to get `hbmMask` and `hbmColor` (`HBITMAP`). Both are wrapped in `GdiObjectGuard` so `DeleteObject` always runs on return.
4. Select `hbmColor` (or `hbmMask` for monochrome icons, halving `bmHeight` because mask icons stack AND/XOR bitmaps vertically).
5. Query bitmap dimensions with `GetObjectW` into `BITMAP`.
6. Call `GetDIBits` with a **negative `biHeight`** (`-height`) to request a **32-bit top-down** `BI_RGB` DIB buffer in BGRA byte order.
7. Release `hdc` (`DeleteDC`) and `h_icon` (`DestroyIcon`).
8. Swap R and B channels (`chunk.swap(0, 2)`) to convert BGRA → RGBA.
9. Return `image::Handle::from_rgba(width, height, bgra)`.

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
- **Crashing or empty context on background threads**: AppKit drawing (`NSGraphicsContext::setCurrentContext`) should stay on the main thread (currently guaranteed because `warm_cache` runs inside `Sought::new` / `Sought::update`).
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

## 6. Source File Reference

| File | Responsibility |
| --- | --- |
| [`crates/sought-fs/src/mime.rs`](../crates/sought-fs/src/mime.rs) | `detect_mime_from_bytes` (Linux `xdg-mime` + optional in-memory sniffing + `+x` bit, `mime_guess` fallback) and `icon_candidates_for_mime` |
| [`crates/sought-fs/src/local.rs`](../crates/sought-fs/src/local.rs) | Populates `FileEntry::mime_type` and computes Unix executable bit |
| [`crates/sought-ui/src/icons.rs`](../crates/sought-ui/src/icons.rs) | `IconHandle`, `IconSet`, caching (`warm_cache` / `icon_for`), Linux theme lookup, special XDG folders, inline SVG fallbacks |
| [`crates/sought-ui/src/icons_win.rs`](../crates/sought-ui/src/icons_win.rs) | Windows `SHGetFileInfoW` → RGBA extraction |
| [`crates/sought-ui/src/icons_mac.rs`](../crates/sought-ui/src/icons_mac.rs) | macOS `NSWorkspace::iconForFile` → RGBA extraction |
| [`crates/sought-ui/src/papirus.rs`](../crates/sought-ui/src/papirus.rs) | Optional bundled Papirus-style category SVGs (`--features papirus-icons`) |
| [`crates/sought-ui/src/ui/panel.rs`](../crates/sought-ui/src/ui/panel.rs) | Icon rendering (`16.0`), vertical centering, and symlink badge overlay (`stack!`) |
| [`crates/sought-ui/src/app/tasks.rs`](../crates/sought-ui/src/app/tasks.rs) | Runs background MIME & icon resolution on startup and directory updates |
| [`crates/sought-ui/src/app/dialogs.rs`](../crates/sought-ui/src/app/dialogs.rs) | Triggers `IconSet::warm_cache` for file conflict dialogs |
