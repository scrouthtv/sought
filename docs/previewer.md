# File Previewer (`sought-preview`)

`sought-preview` provides a modular, Total Commander Lister–inspired file previewer that runs either in standalone native windows (`F3`) or embedded inline in the opposite panel (`Ctrl+Q` / **Quick View** toolbar button).

---

## 1. Architecture & Extensibility

The crate exposes a self-contained `struct Previewer` backed by an open `PreviewRegistry`:

- **`PreviewModule` trait** (`crates/sought-preview/src/registry.rs`): factory trait implemented by each viewer. Modules declare `label()`, `priority()`, `accepted_mimes()`, optional `prefers_binary()`, optional `matches(...)`, and `create() -> Box<dyn PreviewInstance>`.
- **No closed `ViewerId` enum**: registered modules are stored as `Arc<dyn PreviewModule>` and compared by pointer identity (`Arc::ptr_eq`).
- **Grouped host state**: `sought-ui` stores all preview state in `PreviewState` (`crates/sought-ui/src/app/preview.rs`):
  - `registry: Arc<PreviewRegistry>`
  - `windows: HashMap<window::Id, Previewer>` (multiple independent `F3` windows)
  - `quick_view: Option<QuickViewState>` (inline `Ctrl+Q` previewer + `focused` flag)

---

## 2. Built-In Viewers & Cargo Feature Flags

| Viewer | Accepted MIME / Extension | Priority | Feature Flag | Notes |
| --- | --- | --- | --- | --- |
| **Text** | `*/*` | `10` | *(always enabled)* | Virtualized monospace lines, on-demand chunked streaming, control/bidi sanitization |
| **Hex** | `*/*` | `10` (`prefers_binary`) | *(always enabled)* | Virtualized 16-byte offset/hex/ASCII view, seekable offset jump |
| **Markdown** | `text/markdown`, `text/x-markdown`, `.md`/`.markdown`/`.mdown`/`.mkd` | `70` | `markdown` (default on) | Rendered via `iced::widget::markdown` |
| **Image** | `image/*` | `80` | `image` (default on) | Raster (`iced::widget::image`) + SVG (`iced::widget::svg`) with pan/zoom |
| **PDF** | `application/pdf` | `90` | `pdf` (default on) | Pure-Rust `hayro 0.10` + `RenderCache`, two-tier low-res pre-render + full-res LRU cache & ±1 prefetch |

For slim binaries with only **Text** and **Hex**, build with `--no-default-features`:

```bash
cargo build -p sought-ui --no-default-features
```

---

## 3. Streaming, Large Files & Worker Pool

- All preview I/O goes strictly through `Arc<dyn FileSystem>` (zero direct `std::fs` calls).
- One-shot Text/Hex chunk reads reuse the **single process-wide `sought-worker-*` pool** (`sought_fs::spawn_worker`).
- **Text & Hex** stream on demand in `[preview].chunk_size_kb` chunks (default `256 KiB`), loading the next chunk as you scroll near the bottom or click **Load more**. Text sanitizes control/bidi-paragraph-separator characters (bare `\r`, `0x00`–`0x1F`, `U+0085`, `U+2028`/`U+2029`, bidi controls) to `'·'` and wraps lines at 2048 characters so binary files never panic `cosmic-text`. When the backend supports `FileSystem::open_read_seek` (`LocalFs`, `MockFs`), Hex exposes a **Go to offset** input (`0x...` or decimal).
- **Image, Markdown & PDF** read off the UI thread in cancellable `64 KiB` chunks with progress updates and a `[preview].max_auto_load_mb` safety cap (default `50 MiB`), offering a **Load anyway** override or one-click switch to Text/Hex. Image (raster + SVG) and PDF share `PanZoomArea`, which lays out manually zoomed content at `viewport × zoom` with 2D panning offset clipped to viewport bounds.
- **PDF** documents must be read through EOF (the `xref`/trailer table lives at the end of the file), so `PdfViewer` loads bytes asynchronously with cancellation and parses once on a dedicated per-PDF `sought-pdf-render` thread that keeps a warm `hayro::RenderCache` (which is `!Send`) alive across every page render. Rendering uses a **two-tier progressive pipeline** behind a `PdfBackend` trait (`HayroBackend` by default, keeping future optional backends like `pdfium-render` easy to add):
  1. **Priority 1 — Active page full-res**: renders the active page at the current zoom scale; stale queued requests are skipped via `active_seq`.
  2. **Priority 2 — Adjacent `±1` full-res prefetch**: caches the 10 most recently viewed full-res pages (LRU) and prefetches `page ± 1` right after the active page completes.
  3. **Priority 3 — Low-resolution pre-render (`0.5×`)**: pre-renders up to 64 pages outward from the active page in the background so page flipping never blanks the viewport.
  4. **Zero-copy RGBA output**: uses `hayro 0.10`'s `Pixmap::take_rgba8(ImageAlphaType::Alpha)` with an opaque white page background.

---

## 4. Keyboard Shortcuts & Configuration

Both standalone `F3` windows and a focused inline Quick View share the same shortcuts:

- **`1`–`9`**: switch among matching viewers for the current file.
- **`Escape` / `Q`**: close the standalone window or exit Quick View.
- **`ArrowLeft` / `ArrowRight` / `PageUp` / `PageDown` / `Home` / `End`**: previous/next/first/last PDF page.
- **`+` / `-` / `0`**: zoom in, zoom out, reset to Fit (Image & PDF).
- **Mouse / trackpad gestures (Image & PDF)**: two-finger scroll pans 2D, pinch-to-zoom works natively on all platforms via `GesturePlatform` (`crates/sought-ui/src/gestures/`), plus `Ctrl`/`Cmd` + wheel zoom and left-drag pan.

### Native Pinch-to-Zoom (`GesturePlatform`)

Because `iced_winit` 0.14 does not forward `winit::event::WindowEvent::PinchGesture` as an `iced::Event`, `sought-ui` injects a `GesturePlatform` trait via `AppDeps` (`NoopGesturePlatform` in hermetic tests/screenshots, `SystemGesturePlatform` in production):

- **Linux Wayland**: binds `zwp_pointer_gestures_v1` / `zwp_pointer_gesture_pinch_v1` on a secondary `EventQueue` attached to `winit`'s `wl_display`.
- **Linux X11**: subscribes to XInput 2.4 `XI_GesturePinchBegin`/`Update`/`End` via `x11rb`.
- **macOS**: installs an AppKit `NSEvent` local monitor for `NSEventMaskMagnify`.
- **Windows**: handles `WM_GESTURE` (`GID_ZOOM`) via `SetWindowSubclass` (alongside Precision Touchpad `Ctrl + WM_MOUSEWHEEL`).

### `[preview]` in `config.toml`

```toml
[preview]
max_auto_load_mb = 50
chunk_size_kb = 256
quick_view_tab_behavior = "swap_side" # or "focus_preview"
quick_view_follow_hover = true
```
