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
| **Text** | `*/*` | `10` | *(always enabled)* | Virtualized monospace lines, contiguous buffer + worker-thread decoding, control/bidi sanitization |
| **Hex** | `*/*` | `10` (`prefers_binary`) | *(always enabled)* | Virtualized 16-byte offset/hex/ASCII view, dual-column Hex & ASCII selection, Data Inspector with `"Copied"` toast, seekable offset jump |
| **Code** | `*/*` (recognized source/config files) | `50` | `code` (default on) | Pure-Rust `two-face` / `syntect` (`fancy-regex`) syntax highlighting, O(1) static file matcher, line numbers, theme-adaptive `SyntaxPalette` |
| **Markdown** | `text/markdown`, `text/x-markdown`, `.md`/`.markdown`/`.mdown`/`.mkd` | `70` | `markdown` (default on) | Off-UI-thread parsing + virtualized block rendering via `MarkdownDocView` (`iced::widget::markdown`); fenced code blocks show a language label pill and reuse `code.rs` highlighting when `code` is enabled |
| **Image** | `image/*` | `80` | `image` (default on) | Single-pass worker-thread raster decode (`Handle::from_rgba`) + SVG (`iced::widget::svg`) with pan/zoom & rectangular selection copy |
| **PDF** | `application/pdf` | `90` | `pdf` (default on) | Pure-Rust `hayro 0.10` + `RenderCache`, two-tier low-res pre-render + full-res LRU cache & ±1 prefetch, selectable text layer |
| **HTML** | `text/html`, `application/xhtml+xml`, `.html`/`.htm`/`.xhtml` | `90` | `html` (default on, enables `markdown`) | Safe non-interactive HTML via `htmd` (`html5ever`) → off-UI-thread `MarkdownDocView`; base-dir-contained local media & `<iframe>` via `FileSystem`, zero scripts/remote fetches |

For slim binaries with only **Text** and **Hex**, build with `--no-default-features`:

```bash
cargo build -p sought-ui --no-default-features
```

---

## 3. Streaming, Large Files & Worker Pool

- All preview I/O goes strictly through `Arc<dyn FileSystem>` (zero direct `std::fs` calls).
- One-shot preview I/O, UTF-8 decoding, syntax lexing, raster image decoding, and Markdown/HTML parsing run on the bounded `sought-slow-io-*` worker lane (`sought_fs::spawn_worker(WorkerLane::SlowIo, ...)`) with panic and error propagation (`run_preview_worker` / `run_on_worker`).
- **Quick View adaptive debouncing**: single cursor taps and clicks update Quick View immediately, while rapid cursor sweeps (such as holding `ArrowDown`) cancel stale loads and update the header filename immediately while debouncing heavy background load startup (`~90 ms`) so file navigation never stutters.
- **Text & Hex (Total Commander Lister–style sliding window + byte-mapped virtual scrollbar)**:
  - **Small/medium seekable files** (Hex `<= 512 KiB`, Text `<= 2 MiB`): load into a contiguous buffer with exact line numbers (`Ln 1..N`) and full-file `Ctrl+A`.
  - **Large seekable files** (Hex `> 512 KiB`, Text `> 2 MiB`, e.g. 100 MB–10 GB+): automatically switch to a bounded sliding byte window (**128 KiB** + 64 KiB LRU `BlockCache` in Hex; **64 KiB** + 16-slot pre-decoded `DecodedWindowCache` in Text, ~1 MiB max RAM for 0 ms cached scrubbing) paired with a custom byte-mapped **`VirtualScrollbar`** (`0..total_size`). The scrollbar thumb reflects the full file size from frame 1 (never jumping or shrinking), dragging the thumb seeks directly to any percentage (snapping to `\n` + UTF-8 boundaries in Text or 16-byte rows in Hex), and scrolling near either edge slides the window seamlessly.
  - **Single-widget virtualized viewports (Hex, unwrapped Text, unwrapped Code)**: instead of pushing per-line widgets into a positional `column![]` (which would thrash Iced's positional widget state cache on every scrolled line), `VirtualHexViewport`, `VirtualTextViewport`, and `VirtualCodeViewport` each render visible lines inside a single custom `Widget` owning a **192-slot keyed `Paragraph` LRU cache**, so scrolling by 1 line only shapes the 1 newly revealed line with `cosmic-text` while the other ~35 visible lines hit the cache in O(1).
  - **Non-seekable / streaming-only filesystems**: stream forward with a **4 MiB RAM cap**, trimming the oldest half of rows/lines if exceeded so unbounded streams never OOM.
  - Text preserves multi-byte UTF-8 across chunk boundaries (`Utf8ChunkDecoder`), automatically switches binary files (`is_likely_binary`) into a pure-ASCII safe mode (`0x20..=0x7E` verbatim, other bytes rendered as `.`) so binary content never triggers slow Unicode font-fallback scans or BiDi selection reordering, sanitizes control/bidi-paragraph-separator characters to `'·'`, hard-splits lines at 2048 characters, and caches shaped `Paragraph`s + selection geometry (`Shaping::Basic` for pure ASCII, `Alignment::Default` + `Shaping::Auto` for UTF-8) so RTL/binary files never panic `cosmic-text`. Long lines support **horizontal scrolling** by default (`scrollable::Direction::Both`) and optional **soft word wrap** (`text::Wrapping::WordOrGlyph`) toggled via the **Wrap** button or `W`. When the backend supports `FileSystem::open_read_seek`, Hex exposes a **Go to offset** input (`0x...` or decimal) with single-`Escape` unfocusing.
- **Code** matches recognized source/config files via a zero-allocation static table (and queries `SYNTAX_SET.get()` directly in O(1) after a one-shot background warmup on `WorkerLane::SlowIo`), decouples raw-line indexing from syntax tokenization (inspired by VS Code: reads up to **4 MiB** into `Arc<Vec<String>>` in one fast pass so the scrollbar size is **100% exact from frame 1 and never jumps**, immediately highlights the first 800 lines for instant first paint, and incrementally lexes remaining lines in 1,500-line background batches while unlexed lines render immediately as plain text; files `> 4 MiB` offer a one-click **View full file in Text** switch). Syntax lexing uses `two-face` (`syntect-default-fancy`, zero C/Oniguruma dependency), checks cancellation every 32 lines, and matches scopes via precomputed `Scope::is_prefix_of` matchers (zero per-token heap allocations). Highlighted spans store semantic `SyntaxRole` values colored at render time via `sought_theme::SyntaxPalette::from_palette(palette)`, so OS dark/light theme changes re-color instantaneously without re-lexing. Control/bidi sanitization and 2048-character hard splitting are shared with Text, and lines longer than 2048 characters skip regex lexing for fast rendering. Each line includes a right-aligned line-number gutter (aligned to the top line when word wrap is enabled). Like Text, Code supports **horizontal scrolling** by default and toggleable **soft word wrap** via the footer **Wrap** button or `W`.
- **Image, Markdown, HTML & PDF** read off the UI thread in cancellable `512 KiB` chunks with pre-allocated buffers, non-blocking progress updates, and a `[preview].max_auto_load_mb` safety cap (default `50 MiB`), offering a **Load anyway** override or one-click switch to Text/Hex. Raster images stream and decode in a single background worker: large JPEGs paint their embedded EXIF thumbnail on the first chunk (`< 5 ms`) while the full image loads, full-resolution RGBA buffers are shared zero-copy (`Handle::Rgba`) for pixel-exact `Ctrl+C` cropping, and display textures wider/taller than `4096 px` use a fast O(output_pixels) integer stride downscaler (`< 5 ms`) on the worker thread to avoid huge GPU uploads. Markdown/HTML parse off the UI thread and render through the shared virtualized `MarkdownDocView` (only constructing widgets for visible blocks + overscan). Image (raster + SVG) and PDF share `PanZoomArea`, which lays out manually zoomed content at `viewport × zoom` with 2D panning offset clipped to viewport bounds.
- **PDF** documents must be read through EOF (the `xref`/trailer table lives at the end of the file), so `PdfViewer` loads bytes asynchronously with cancellation and parses once on a dedicated per-PDF `sought-pdf-render` thread that keeps a warm `hayro::RenderCache` (which is `!Send`) alive across every page render. Rendering uses a **two-tier progressive pipeline** behind a `PdfBackend` trait (`HayroBackend` by default, keeping future optional backends like `pdfium-render` easy to add):
  1. **Priority 1 — Active page full-res + text layer**: renders the active page at the current zoom scale and extracts its selectable text layer (`props.transform * glyph.transform()`) before background work; stale queued requests are skipped via `active_seq`.
  2. **Priority 2 — Adjacent `±1` full-res prefetch**: caches the 10 most recently viewed full-res pages (LRU) and prefetches `page ± 1` right after the active page completes.
  3. **Priority 3 — Low-resolution pre-render (`0.5×`)**: pre-renders up to 64 pages outward from the active page in the background so page flipping never blanks the viewport.
  4. **Zero-copy RGBA handoff**: uses `hayro 0.10`'s `Pixmap::take_rgba8(ImageAlphaType::Alpha)` with an opaque white page background and moves the pixel buffer via `Mutex<Option<RenderedPage>>` without cloning on the UI thread.

---

## 4. Keyboard Shortcuts & Configuration

Both standalone `F3` windows and a focused inline Quick View share the same shortcuts:

- **`1`–`9`**: switch among matching viewers for the current file.
- **`W`**: toggle soft word wrap vs. horizontal scrolling (Text & Code).
- **`ArrowLeft` / `ArrowRight` / `ArrowUp` / `ArrowDown`**: move the read-only cursor (Text & Code: per char/line with sticky column; Markdown: per char/block; Hex: per byte/16-byte row); or previous/next PDF page.
- **`Shift` + movement keys / `Shift` + click / left-click drag**: select text (Text, Code, Markdown, HTML, PDF mouse-only) or bytes (Hex — in **both** the Hex column and the ASCII column, with horizontal drag clamping across rows). **Double-click** selects a word and **triple-click** selects a full line/block in Text, Code, Markdown, and HTML.
- **`Tab` (standalone Hex window)**: toggles the active Hex column between **Hex** and **ASCII**.
- **Markdown / HTML links**: `Ctrl+Click` (`Cmd+Click` on macOS) on an external link opens the URL (enforcing a strict `http://`, `https://`, `mailto:` allowlist on the host side as well); bare `http://`/`https://` URLs in Markdown prose are automatically linked (ignoring code spans and code blocks). In-document heading anchors (`#heading-slug`, GitHub slug rules with `-1`/`-2` deduplication) are intercepted inside the previewer to scroll directly to the target heading and move the cursor there. Hovering displays the URL tooltip, and plain clicking or dragging places the cursor or selects text without opening the link.
- **`Ctrl+ArrowLeft` / `Ctrl+ArrowRight`**: jump by word (Text, Code, Markdown, HTML) or half-row `±8` bytes (Hex).
- **`Ctrl+Home` / `Ctrl+End`**: jump to start/end of loaded file (Text, Code, Markdown, HTML, Hex).
- **`Ctrl+A` / `Ctrl+C`**: select all loaded content (Text, Code, Markdown, HTML, Hex) / copy selection to clipboard (Text, Code, Markdown, HTML, Hex, PDF, Image) and display a transient `"Copied"` / `"Copied image"` toast pill in the previewer header. In inline **Quick View (`Ctrl+Q`)**, drag-selecting inside the preview pane keeps keyboard focus on the file list (`ArrowUp`/`ArrowDown` keep navigating files), while `Ctrl+C` automatically copies the active preview selection (and copies the file(s) when no preview selection is active; `Escape` clears the preview selection). In **Hex**, `Ctrl+C` copies uppercase space-separated hex bytes when the Hex column is active, or decoded ASCII/UTF-8 text when the ASCII column is active (non-whitespace control bytes sanitized to `.`). In **Image**, `Ctrl+C` copies the cropped PNG image to the native clipboard on Linux (Wayland & X11), Windows (`PNG` + `CF_DIB`), and macOS (`NSPasteboardTypePNG`).
- **`Escape`**: unfocuses the Hex offset input if focused, otherwise clears the active selection first (Text, Code, Markdown, HTML, Hex, PDF, Image), closing the previewer on the second `Escape`; when nothing is focused or selected, closes immediately on the first `Escape`. **`Q`** also closes immediately (when no text input is focused).
- **`PageUp` / `PageDown` / `Home` / `End`**: move by page / line, block, or row bounds (Text, Code, Markdown, HTML, Hex), or previous/next/first/last PDF page (PDF keyboard shortcuts remain navigation-only; selection in PDF is mouse-driven).
- **Hex Data Inspector**: bottom frame inside the Hex viewer displaying the bytes at the current cursor position interpreted as `int8`/`uint8`, `int16`/`uint16`, `int32`/`uint32`, `int64`/`uint64`, `int128`/`uint128`, `float32`, `float64`, and UTF-8 `char` (switching to a lossy UTF-8 `string` inspector when a selection is active), with **Signed / Unsigned** and **LE / BE** (endianness) toggles. Clicking any populated value copies it to the clipboard and displays a transient `"Copied <type>"` toast pill in the Data Inspector header; insufficient trailing bytes render as `—`.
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
text_word_wrap = false
code_word_wrap = false
hex_inspector_signed = true
hex_inspector_big_endian = false
persist_sessions = "never" # or "until_close" / "permanently"
```

- **Mode-switch state preservation**: switching between viewers for the same file (e.g. Markdown ↔ Code ↔ Text ↔ Hex) saves and restores each mode's scroll position, cursor, and selection using per-module scroll IDs and deferred post-layout scroll restoration.
- **Font configuration (`[fonts]`)**: configured under **Configuration → Options → Appearance** with zero hardcoded family names:
  - `[fonts.toolbar]` — previewer header chrome (filename, size, MIME, mode tabs)
  - `[fonts.previewer]` — monospace font for **Text** and **Hex** (default: `Font::MONOSPACE`)
  - `[fonts.previewer_code]` — code font for **Code** mode and inline code / code blocks in **Markdown** & **HTML** (default: `Font::MONOSPACE`)
  - `[fonts.previewer_prose]` — proportional font for **Markdown** & **HTML** prose, headings, lists, tables, and image fallbacks (default: `Font::DEFAULT`)
- **Persistent viewer options**: toggling `Wrap` (`W`) in Text or Code and `Signed`/`Unsigned` or `LE`/`BE` in Hex persists immediately to `config.toml` and propagates across open previewers.
- **Session persistence**: `persist_sessions` supports `"never"` (default), `"until_close"` (kept in memory until `sought` exits), and `"permanently"` (stored in `session.toml`, LRU-capped at 100 files, across `sought` restarts).
- **Code syntax cache**: `Code` stores compact 12-byte `u32` byte-range spans referencing sanitized display lines (zero per-token heap `String` allocations) and caches completed documents in an in-memory **24 MiB** LRU cache (**8 MiB** max per entry, keyed by path, size, and modification time).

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

- **Stripped / never executed**: `<script>`, `<style>`, `<noscript>`, `<object>`, `<embed>`, `<applet>`, `<form>`, `<input>`, `<button>`, `<select>`, `<textarea>`, `<canvas>`, `<template>`, `<video>`, `<audio>`, `<source>`, `<meta>`, `<link>` (`<head>` is traversed solely to extract `<title>` via the DOM parser, ignoring HTML comments and decoding entities).
- **Zero remote network I/O**: `http://`, `https://`, `//`, and `data:` URLs are never fetched (`<img>` falls back to `[Image: alt]`, remote `<iframe>` is dropped).
- **Contained local media & local `<iframe>` via `FileSystem`**: Relative paths are normalized and strictly verified to remain inside the previewed HTML file's parent directory (blocking `file://`, absolute paths, Windows drive prefixes, and `..` directory traversal), local disk paths reject non-regular files (FIFOs/device nodes), and iframes enforce `MAX_IFRAME_DEPTH = 3` plus a visited-path cycle guard.
- **Anti-injection placeholders**: Internal `<img>` and `<iframe>` substitution uses per-conversion unique nonces backed by indexed side tables and Markdown escaping so untrusted HTML cannot forge placeholders or inject raw Markdown links.
- **Strict link scheme allowlist (defense in depth)**: Only `http://`, `https://`, and `mailto:` links are clickable in HTML conversion (`javascript:`, `file:`, `data:`, and `vbscript:` links are neutralized to plain text), and `sought-ui::open_preview_url` enforces the same allowlist before invoking the OS launcher.
- **Bidi / control sanitization**: Unsafe display characters are stripped before rendering.

---

## 8. Visual Regression Tests (Markdown)

`crates/sought-preview/tests/markdown_visual/` provides isolated, pixel-perfect visual regression tests for `MarkdownInstance::view()` (without `Previewer` chrome or `sought-ui`):

- `main.rs` — declares the `FIXTURES` list and runs each fixture in a loop (collecting failures across all fixtures).
- `harness.rs` — shared font loading, `MockFs`/`MarkdownModule` setup, task draining, height measurement, RGBA capture, and golden diff/update helpers.
- `interactions.rs` — interactive visual tests (e.g. link-hover tooltip overlay).

- **Fixtures & golden PNGs**: Sample `.md` files and their committed reference images live in `crates/sought-preview/tests/fixtures/markdown/` (`markdown_basic_syntax_test.md`, `markdown_extended_syntax_test.md`, and `TEST.md`, each with `-dark.png` and `-light.png`).
- **Both themes, full document**: Each fixture is rendered with `AppPalette::default_dark()` and `AppPalette::default_light()` at a fixed logical width (`860 px`) and dynamically measured full-document height (`set_viewport_height` disables virtualization so every item is rendered).
- **Cross-OS deterministic fonts**: CI (Linux, macOS, Windows) and local runs use pinned **DejaVu 2.37** fonts (`DejaVu Sans` / `DejaVu Sans Mono`, all 4 faces each), fetched into the gitignored `crates/sought-preview/tests/fixtures/fonts/` directory and verified by SHA-256:

```bash
python3 scripts/fetch-test-fonts.py
```

- **Running & updating baselines**:

```bash
# Strict pixel-for-pixel comparison (writes actual & diff PNGs to target/visual-diffs/markdown/ on mismatch)
cargo test -p sought-preview --test markdown_visual

# Regenerate / bless golden PNGs after intentional rendering changes
UPDATE_SNAPSHOTS=1 cargo test -p sought-preview --test markdown_visual
```

---

## 9. Markdown Parser Limitations & Future Extensions

`sought-preview` does not depend on a Markdown parser directly. Its `markdown` feature enables `iced/markdown` (`iced_widget 0.14.2`), which wraps **`pulldown-cmark 0.12.2`** with a **hardcoded set of `Options`** and a **closed AST**:

- Enabled flags in `iced_widget-0.14.2`: `ENABLE_TABLES`, `ENABLE_STRIKETHROUGH`, `ENABLE_TASKLISTS`, `ENABLE_YAML_STYLE_METADATA_BLOCKS`, `ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS`.
- No public API exists in `iced 0.14` to pass extra `pulldown_cmark::Options` flags.
- `markdown::Item` / `markdown::Span` drop `Tag::Heading { id, .. }`, ignore `Event::Html` / `Event::InlineHtml`, and ignore `CodeBlockKind::Indented`.

As a result, `sought-preview` only adds lightweight, robust extensions outside the parser (bare-URL autolinking at the post-parse span layer, GitHub-compatible `#heading-slug` TOC navigation, and targeted `preprocess_markdown` normalization for `<br>`, indented code blocks, and HTML placeholders), and intentionally leaves out features that cannot be implemented cleanly on top of `iced::widget::markdown::parse`:

| Feature | Why It Is Currently Unsupported | How It Could Be Implemented |
| --- | --- | --- |
| **Footnotes (`[^1]` / `[^1]:`)** | Supported by `pulldown-cmark 0.12` (`ENABLE_FOOTNOTES`), but not enabled or exposed by `iced_widget::markdown`. Emulating multi-paragraph footnotes in `preprocess_markdown` would be fragile. | Replace `iced::widget::markdown::parse` with a direct `pulldown-cmark` adapter enabling `ENABLE_FOOTNOTES` and rendering footnote definitions/backlinks. |
| **Custom heading IDs (`{#id}`)** | Supported by `pulldown-cmark 0.12` (`ENABLE_HEADING_ATTRIBUTES`), but `iced_widget::markdown` drops `Tag::Heading { id, .. }`. (Also not part of the GitHub.com GFM spec.) | Enable `ENABLE_HEADING_ATTRIBUTES` in a direct `pulldown-cmark` adapter and register the explicit ID in `heading_anchors` (or strip `{#id}` in `preprocess_markdown`). |
| **GFM alerts (`[!NOTE]`, `[!WARNING]`, ...)** | Supported by `pulldown-cmark 0.12` (`ENABLE_GFM`), but not enabled by `iced_widget::markdown`. | Enable `ENABLE_GFM` in a direct `pulldown-cmark` adapter and style matching blockquotes. |
| **Subscript (`~sub~`) & superscript (`^sup^`)** | Not in GFM or `pulldown-cmark 0.12` (added in `0.13`), and `iced` / `cosmic-text` has no baseline-shift span attribute. Unicode glyph substitution is incomplete and breaks `Ctrl+C` copy. | Upgrade to `pulldown-cmark 0.13+` (or direct parser) and wait for / contribute baseline-shift support in `iced` / `cosmic-text`. |
| **Emoji shortcodes (`:rocket:`)** | Non-standard GitHub web filter, not in `pulldown-cmark` or `iced`. | Add an optional shortcode lookup crate (e.g. `emojis`) behind a feature flag, paired with color-emoji font fallback handling. |

### Recommended Future Path

`pulldown-cmark 0.12.2` is already present in `Cargo.lock` (via `iced_widget`). If native **footnotes**, **heading attributes**, or **GFM alerts** become a priority, the cleanest approach is to replace `iced::widget::markdown::parse` with a small direct `pulldown-cmark` → `ParsedMarkdownDoc` adapter (~300–400 LOC) rather than adding more regex/string preprocessing. Doing so would also allow removing the `preprocess_markdown` workarounds for `<br>` tags and indented code blocks.
