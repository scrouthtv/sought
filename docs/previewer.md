# File Previewer (`sought-preview`)

`sought-preview` provides a modular, Total Commander Lister–inspired file previewer that runs either in standalone native windows (`F3`) or embedded inline in the opposite panel (`Ctrl+Q` / **Quick View** toolbar button).

| Standalone `F3` Image Preview (dark) | Standalone `F3` Image Preview (light) |
| --- | --- |
| ![Standalone image preview (dark)](screenshots/preview-image-dark.png) | ![Standalone image preview (light)](screenshots/preview-image-light.png) |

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
| **Code** | `*/*` (recognized source/config files) | `50` | `code` (default on) | Pure-Rust `two-face` / `syntect` (`fancy-regex`) syntax highlighting, line numbers, theme-adaptive `SyntaxPalette` |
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
- Text, Code and Hex read on the bounded `sought-slow-io-*` lane. Each previewed entry owns one worker-side byte source. A generic preview reads at most 4 KiB to pick Text or Hex and replays those bytes as part of the first chunk. Scrolling forward keeps the same cursor, including on sources that can only be opened once. Short reads are accumulated and unknown lengths stay open until EOF.
- `FileSystem::open_byte_source` adapts existing streaming/seekable opens and lets a provider supply a cooperative `ByteReader`, its length/identity/reopenability hints, and an independent optional `ReadAt`. Legacy blocking readers observe cancellation between read calls. A provider with an active read grant can attach an access check to the source. It is checked on every I/O and before replaying retained bytes.
- Quick View follows the cursor without opening known expensive or nonresident entries or special nodes such as FIFOs and devices. F3 can open an expensive regular file explicitly and offer elevation if its local byte-source open is denied. Background MIME detection starts with the filename, then asks the provider to sniff content only when metadata indicates a cheap read. A local path alone does not qualify.
- **Text & Hex** stream on demand in `[preview].chunk_size_kb` chunks (default `256 KiB`), loading the next chunk as you scroll near the bottom or click **Load more**. Text sanitizes control/bidi-paragraph-separator characters (bare `\r`, `0x00`–`0x1F`, `U+0085`, `U+2028`/`U+2029`, bidi controls) to `'·'` and wraps lines at 2048 characters so binary files never panic `cosmic-text`. When the source supports positional reads or can seek its cursor, Hex exposes a **Go to offset** input (`0x...` or decimal).
- **Code** streams on demand using the same chunked worker-pool pipeline, lexing incrementally on `sought-slow-io-*` threads with `two-face` (`syntect-default-fancy`, zero C/Oniguruma dependency) so multi-line comments and strings stay highlighted across chunk boundaries. Highlighted spans store semantic `SyntaxRole` values colored at render time via `sought_theme::SyntaxPalette::from_palette(palette)`, so OS dark/light theme changes re-color instantaneously without re-lexing. Control/bidi sanitization and 2048-character wrapping are shared with Text, and lines longer than 2048 characters skip regex lexing for fast rendering. Each line includes a right-aligned line-number gutter.
- **Image, Markdown & PDF** read off the UI thread in cancellable `64 KiB` chunks with progress updates and a `[preview].max_auto_load_mb` safety cap (default `50 MiB`), offering a **Load anyway** override or one-click switch to Text/Hex. An unknown-length document pauses with its bytes at the cap so **Load anyway** resumes its existing cursor. If a viewer switch needs bytes the source can neither revisit nor replay, the new viewer reports that it is unavailable. Image (raster + SVG) and PDF share `PanZoomArea`, which lays out manually zoomed content at `viewport × zoom` with 2D panning offset clipped to viewport bounds.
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

---

## 5. Syntax Highlighting (`Code` Viewer)

The `Code` viewer (`crates/sought-preview/src/viewers/code.rs`, priority `50`) provides syntax highlighting for source code, configuration files, Markdown source, and diffs in both standalone `F3` windows and inline `Ctrl+Q` Quick View.

| Dark | Light |
| --- | --- |
| ![Quick View syntax highlighting (dark)](screenshots/quick-view-code-dark.png) | ![Quick View syntax highlighting (light)](screenshots/quick-view-code-light.png) |

### Key Design Points

- **Pure-Rust engine:** Uses `two-face` with `default-features = false` and `features = ["syntect-default-fancy"]` (`syntect` + `fancy-regex`), avoiding any C/Oniguruma build dependency while bundling 170+ grammars (Rust, TOML, TypeScript, Go, Python, Shell, Markdown, etc.).
- **Feature-gated:** Enabled by default via the `code` feature in `sought-preview` (`preview-code` in `sought-ui`). Slim builds (`--no-default-features`) exclude `two-face` and `syntect` completely.
- **Incremental background lexing:** Reads and tokenizes chunks on the bounded slow I/O lane via `stream::read_chunk_sync`, preserving `ParseState` and `ScopeStack` across chunk boundaries so multi-line comments and strings stay highlighted seamlessly.
- **Theme-adaptive semantic roles:** Spans store `SyntaxRole` (`Plain`, `Comment`, `Keyword`, `String`, `Number`, `Constant`, `Type`, `Function`, `Operator`, `Attribute`, `Error`) plus `bold`/`italic` flags rather than baked RGB values. At render time, colors come from `sought_theme::SyntaxPalette::from_palette(palette)`, so OS dark/light theme changes re-color instantaneously without re-lexing.
- **OS semantic color integration (`sought-theme`):**
  - **Linux (KDE):** Reads `ForegroundLink`, `ForegroundVisited`, and `ForegroundActive` from `kdeglobals`/`.colors` (`[Colors:View]` with `[Colors:Window]` fallback) alongside positive/neutral/negative status colors.
  - **Windows (High Contrast):** Reads `COLOR_HOTLIGHT` for `link_fg`/`visited_fg` and maps `COLOR_HIGHLIGHT` to `active_fg`.
  - **macOS:** Stubbed hook documented in `sought-theme` for future `NSColor` system color mapping.
  - Colors that lack sufficient contrast against `view_bg` are automatically lifted toward `view_fg`.
- **Markdown & diff scopes:** In addition to standard programming-language scopes, `classify_scope` maps `markup.heading`/`entity.name.section`, `markup.bold`, `markup.italic`, `markup.raw.inline`/`markup.inline.raw`, `markup.underline.link`/`meta.link`/`string.other.link`, `markup.quote`, `markup.list`/`punctuation.definition.*`, `markup.inserted`, and `markup.deleted` so `.md` source files highlight prose structure as well as fenced code blocks.
- **Safety & layout:** Shares control/bidi character sanitization (`text::is_unsafe_display_char`) and `2048`-character line wrapping with `Text`, skips regex lexing for oversized minified lines, and renders a right-aligned line-number gutter using `palette.muted_fg`.
- **Default priority:** Recognized code files open in `Code` (priority `50`), while `.md` files default to rendered `Markdown` (`70`), images to `Image` (`80`), and PDFs to `PDF` (`90`). Press `1`–`9` to switch viewers. A forward-only source can switch when the new viewer can replay retained bytes and continue at the current cursor. If an unknown-length document pauses at the load limit, the session keeps the bytes already read so the user can resume or switch to another viewer. MIME enrichment keeps an active viewer when it still supports the entry.
