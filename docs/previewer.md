# File Previewer (`sought-preview`)

`sought-preview` provides a modular, Total Commander Lister–inspired file previewer that runs either in standalone native windows (`F3`) or embedded inline in the opposite panel (`Ctrl+Q` / **Quick View** toolbar button).

| Standalone `F3` Image Preview (dark) | Standalone `F3` Image Preview (light) |
| --- | --- |
| ![Standalone image preview (dark)](screenshots/preview-image-dark.png) | ![Standalone image preview (light)](screenshots/preview-image-light.png) |

| Standalone `F3` Hex Preview (dark) | Standalone `F3` Hex Preview (light) |
| --- | --- |
| ![Standalone hex preview (dark)](screenshots/preview-hex-dark.png) | ![Standalone hex preview (light)](screenshots/preview-hex-light.png) |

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
| **HTML** | `text/html`, `application/xhtml+xml`, `.html`/`.htm`/`.xhtml` | `90` | `html` (default on, enables `markdown`) | Safe non-interactive HTML via `htmd` (`html5ever`) → `SelectableMarkdownViewer`; local media & local `<iframe>` via `FileSystem`, zero scripts/remote fetches |

For slim binaries with only **Text** and **Hex**, build with `--no-default-features`:

```bash
cargo build -p sought-ui --no-default-features
```

---

## 3. Streaming, Large Files & Worker Pool

- All preview I/O goes strictly through `Arc<dyn FileSystem>` (zero direct `std::fs` calls).
- One-shot Text/Hex chunk reads reuse the **single process-wide `sought-worker-*` pool** (`sought_fs::spawn_worker`).
- **Text & Hex** stream on demand in `[preview].chunk_size_kb` chunks (default `256 KiB`), loading the next chunk as you scroll near the bottom or click **Load more**. Text sanitizes control/bidi-paragraph-separator characters (bare `\r`, `0x00`–`0x1F`, `U+0085`, `U+2028`/`U+2029`, bidi controls) to `'·'` and hard-splits lines at 2048 characters so binary files never panic `cosmic-text`. Long lines support **horizontal scrolling** by default (`scrollable::Direction::Both`) and optional **soft word wrap** (`text::Wrapping::WordOrGlyph`) toggled via the **Wrap** button in the footer bar or the `W` key. When the backend supports `FileSystem::open_read_seek` (`LocalFs`, `MockFs`), Hex exposes a **Go to offset** input (`0x...` or decimal).
- **Code** streams on demand using the same chunked worker-pool pipeline, lexing incrementally on `sought-worker-*` threads with `two-face` (`syntect-default-fancy`, zero C/Oniguruma dependency) so multi-line comments and strings stay highlighted across chunk boundaries. Highlighted spans store semantic `SyntaxRole` values colored at render time via `sought_theme::SyntaxPalette::from_palette(palette)`, so OS dark/light theme changes re-color instantaneously without re-lexing. Control/bidi sanitization and 2048-character hard splitting are shared with Text, and lines longer than 2048 characters skip regex lexing for fast rendering. Each line includes a right-aligned line-number gutter (aligned to the top line when word wrap is enabled). Like Text, Code supports **horizontal scrolling** by default and toggleable **soft word wrap** via the footer **Wrap** button or `W`.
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
- **`W`**: toggle soft word wrap vs. horizontal scrolling (Text & Code).
- **`ArrowLeft` / `ArrowRight` / `ArrowUp` / `ArrowDown`**: move the read-only cursor (Text & Code: per char/line with sticky column; Markdown: per char/block; Hex: per byte/16-byte row); or previous/next PDF page.
- **`Shift` + movement keys / `Shift` + click / left-click drag**: select text (Text, Code, Markdown, PDF mouse-only) or bytes (Hex) of any length across virtualized lines/rows/blocks/pages.
- **Markdown links**: a simple unmodified click on a link opens the URL; dragging across a link or `Shift+Click` selects text without opening it.
- **`Ctrl+ArrowLeft` / `Ctrl+ArrowRight`**: jump by word (Text, Code, Markdown) or half-row `±8` bytes (Hex).
- **`Ctrl+Home` / `Ctrl+End`**: jump to start/end of loaded file (Text, Code, Markdown, Hex).
- **`Ctrl+A` / `Ctrl+C`**: select all loaded content (Text, Code, Markdown, Hex) / copy selection to clipboard (Text, Code, Markdown, Hex, PDF; Hex copies uppercase space-separated hex bytes, or the byte at the cursor when nothing is selected).
- **`Escape`**: clears the active selection first (Text, Code, Markdown, Hex, PDF), closing the previewer on the second `Escape`; when nothing is selected, closes immediately on the first `Escape`. **`Q`** also closes immediately.
- **`PageUp` / `PageDown` / `Home` / `End`**: move by page / line, block, or row bounds (Text, Code, Markdown, Hex), or previous/next/first/last PDF page (PDF keyboard shortcuts remain navigation-only; selection in PDF is mouse-driven).
- **Hex Data Inspector**: bottom frame inside the Hex viewer displaying the bytes at the current cursor position interpreted as `int8`/`uint8`, `int16`/`uint16`, `int32`/`uint32`, `int64`/`uint64`, `int128`/`uint128`, `float32`, `float64`, and UTF-8 `char` (switching to a lossy UTF-8 `string` inspector when a selection is active), with **Signed / Unsigned** and **LE / BE** (endianness) toggles. Every populated value is clickable to copy to the clipboard; insufficient trailing bytes render as `—`.
- **`+` / `-` / `0`**: zoom in, zoom out, reset to Fit (Image & PDF).
- **Mouse / trackpad gestures (Image & PDF)**: two-finger scroll pans 2D, pinch-to-zoom works natively on all platforms via `GesturePlatform` (`crates/sought-ui/src/gestures/`), and `Ctrl`/`Cmd` + wheel zooms. For **SVG & PDF**, left-drag pans; for **raster images**, plain left-drag always draws a pixel-exact rectangular selection (`Ctrl+A` selects full image, `Ctrl+C` copies the cropped PNG image to clipboard, `Escape` clears selection before closing on second press), while panning uses arrow keys, `PageUp`/`PageDown`, and trackpad/touch gestures.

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
- **Incremental background lexing:** Reads and tokenizes chunks on the shared `sought-worker-*` pool via `stream::read_chunk_sync`, preserving `ParseState` and `ScopeStack` across chunk boundaries so multi-line comments and strings stay highlighted seamlessly.
- **Theme-adaptive semantic roles:** Spans store `SyntaxRole` (`Plain`, `Comment`, `Keyword`, `String`, `Number`, `Constant`, `Type`, `Function`, `Operator`, `Attribute`, `Error`) plus `bold`/`italic` flags rather than baked RGB values. At render time, colors come from `sought_theme::SyntaxPalette::from_palette(palette)`, so OS dark/light theme changes re-color instantaneously without re-lexing.
- **OS semantic color integration (`sought-theme`):**
  - **Linux (KDE):** Reads `ForegroundLink`, `ForegroundVisited`, and `ForegroundActive` from `kdeglobals`/`.colors` (`[Colors:View]` with `[Colors:Window]` fallback) alongside positive/neutral/negative status colors.
  - **Windows (High Contrast):** Reads `COLOR_HOTLIGHT` for `link_fg`/`visited_fg` and maps `COLOR_HIGHLIGHT` to `active_fg`.
  - **macOS:** Stubbed hook documented in `sought-theme` for future `NSColor` system color mapping.
  - Colors that lack sufficient contrast against `view_bg` are automatically lifted toward `view_fg`.
- **Markdown & diff scopes:** In addition to standard programming-language scopes, `classify_scope` maps `markup.heading`/`entity.name.section`, `markup.bold`, `markup.italic`, `markup.raw.inline`/`markup.inline.raw`, `markup.underline.link`/`meta.link`/`string.other.link`, `markup.quote`, `markup.list`/`punctuation.definition.*`, `markup.inserted`, and `markup.deleted` so `.md` source files highlight prose structure as well as fenced code blocks.
- **Safety & layout:** Shares control/bidi character sanitization (`text::is_unsafe_display_char`) and `2048`-character line wrapping with `Text`, skips regex lexing for oversized minified lines, and renders a right-aligned line-number gutter using `palette.muted_fg`.
- **Default priority:** Recognized code files open in `Code` (priority `50`), while `.md` files default to rendered `Markdown` (`70`), images to `Image` (`80`), and PDFs to `PDF` (`90`). Press `1`–`9` to switch between `Code`, `Text`, and `Hex` at any time.

---

## 6. Headless Content Search (`PreviewModule::search_text`)

To support future file discovery by contents without instantiating GUI widgets or `iced::Task`s, `PreviewModule` exposes two optional headless methods (re-exported from `sought-preview` alongside `SearchQuery`, `SearchMatch`, and `SearchOutcome`):

- `supports_search(&self, mime: Option<&str>, entry: &FileEntry) -> bool` (defaults to `false`)
- `search_text(&self, fs: &dyn FileSystem, entry: &FileEntry, query: &SearchQuery, cancel: &AtomicBool) -> Result<SearchOutcome, String>` (defaults to `Ok(SearchOutcome::Unsupported)`)

`PreviewRegistry::search_file(...)` selects only the **highest-priority matching module** where `supports_search` returns `true`:

| Module | `supports_search` | Implementation |
| --- | --- | --- |
| **Text** | `true` | Sniffs the first 4 KiB with `is_likely_binary` (returning `Unsupported` for binary files); otherwise uses streaming chunked `stream::search_utf8_stream`. |
| **Code** | `true` | Uses `stream::search_utf8_stream` directly (skips `syntect` regex lexing). |
| **Markdown** | `true` | Uses `stream::search_utf8_stream` over the raw Markdown source. |
| **Image** | SVG only (`image/svg+xml` / `.svg`) | Uses `stream::search_utf8_stream` for SVG text; raster images return `Unsupported` (OCR deferred). |
| **PDF** | `true` | Parses via `hayro` and extracts text page-by-page with a headless `Device` (no rasterization), reporting 1-based page numbers in `SearchMatch::location`. |
| **HTML** | `true` | Converts HTML through `htmd` with scripts/styles/forms stripped, then searches visible document text with `stream::search_in_str`. |
| **Hex** | `false` | Not searchable (`SearchOutcome::Unsupported`). |

---

## 7. HTML Viewer (`html` Feature) & Crate Choice

`HtmlModule` (`crates/sought-preview/src/viewers/html.rs`, priority `90`) provides a safe, non-interactive preview for `.html`, `.htm`, and `.xhtml` files by converting WHATWG-parsed HTML5 to Markdown via **`htmd` (`0.8`, pure-Rust `html5ever` + `ego-tree`)** and rendering it through the shared `SelectableMarkdownViewer`.

### Why `htmd` (and Alternatives Considered)

- **`htmd` (chosen)**: Minimal pure-Rust dependency tree (13 crates total), spec-compliant `html5ever` parsing, built-in `skip_tags(...)`, custom element handlers for links/images/iframes, and direct reuse of `SelectableMarkdownViewer` (dark/light theming, read-only cursor, selection, `Ctrl+C`, and two-step `Escape`).
- **`scraper` / raw `html5ever` + custom Iced renderer**: Would require maintaining a full custom HTML-to-Iced layout & table widget (~600–1000 LOC) without adding CSS layout.
- **`tl`**: Very fast zero-copy parser, but not WHATWG spec-compliant and fragile on malformed real-world HTML.
- **`blitz-dom` + `blitz-paint`**: Full HTML/CSS layout engine (Stylo + Taffy + Parley + ICU4X), but brings ~150+ crates, pixel-buffer rendering (losing native Iced text selection/theming), and much heavier compile times than needed for a lightweight file previewer.

### Security Model

- **Stripped / never executed**: `<script>`, `<style>`, `<noscript>`, `<object>`, `<embed>`, `<applet>`, `<form>`, `<input>`, `<button>`, `<select>`, `<textarea>`, `<canvas>`, `<template>`, `<head>`, `<video>`, `<audio>`, `<source>`, `<meta>`, `<link>`.
- **Zero remote network I/O**: `http://`, `https://`, `//`, and `data:` URLs are never fetched (`<img>` falls back to `[Image: alt]`, remote `<iframe>` is dropped).
- **Local media & local `<iframe>` via `FileSystem`**: Relative paths resolve against the previewed HTML file's parent directory using `Arc<dyn FileSystem>` (with `MAX_IFRAME_DEPTH = 3` and a visited-path cycle guard).
- **Strict link scheme allowlist**: Only `http://`, `https://`, and `mailto:` links are clickable; `javascript:`, `file:`, `data:`, and `vbscript:` links are neutralized to plain text.
- **Bidi / control sanitization**: Unsafe display characters are stripped before rendering.
