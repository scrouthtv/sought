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
| **Text** | `*/*` | `10` | *(always enabled)* | Virtualized monospace lines, on-demand chunked streaming |
| **Hex** | `*/*` | `10` (`prefers_binary`) | *(always enabled)* | Virtualized 16-byte offset/hex/ASCII view, seekable offset jump |
| **Markdown** | `text/markdown`, `text/x-markdown`, `.md`/`.markdown`/`.mdown`/`.mkd` | `70` | `markdown` (default on) | Rendered via `iced::widget::markdown` |
| **Image** | `image/*` | `80` | `image` (default on) | Raster (`iced::widget::image`) + SVG (`iced::widget::svg`) with pan/zoom |
| **PDF** | `application/pdf` | `90` | `pdf` (default on) | Pure-Rust `hayro` rasterizer, lazy per-page rendering with pan/zoom |

For slim binaries with only **Text** and **Hex**, build with `--no-default-features`:

```bash
cargo build -p sought-ui --no-default-features
```

---

## 3. Streaming, Large Files & Worker Pool

- All preview I/O goes strictly through `Arc<dyn FileSystem>` (zero direct `std::fs` calls).
- One-shot chunk reads and PDF parsing/rasterization reuse the **single process-wide `sought-worker-*` pool** (`sought_fs::spawn_worker`).
- **Text & Hex** stream on demand in `[preview].chunk_size_kb` chunks (default `256 KiB`), loading the next chunk as you scroll near the bottom or click **Load more**. When the backend supports `FileSystem::open_read_seek` (`LocalFs`, `MockFs`), Hex exposes a **Go to offset** input (`0x...` or decimal).
- **Image, Markdown & PDF** read off the UI thread in cancellable `64 KiB` chunks with progress updates and a `[preview].max_auto_load_mb` safety cap (default `50 MiB`), offering a **Load anyway** override or one-click switch to Text/Hex.
- **PDF** documents must be read through EOF (the `xref`/trailer table lives at the end of the file), so `PdfViewer` loads bytes asynchronously with cancellation, parses once into `Arc<Pdf>`, and lazily rasterizes **only the active page** on demand.

---

## 4. Keyboard Shortcuts & Configuration

Both standalone `F3` windows and a focused inline Quick View share the same shortcuts:

- **`1`–`9`**: switch among matching viewers for the current file.
- **`Escape` / `Q`**: close the standalone window or exit Quick View.
- **`ArrowLeft` / `ArrowRight` / `PageUp` / `PageDown`**: previous/next PDF page.
- **`+` / `-` / `0`**: zoom in, zoom out, reset to Fit (Image & PDF).
- **Mouse / trackpad gestures (Image & PDF)**: two-finger scroll pans 2D, `Ctrl + Wheel` (pinch) zooms, left-drag pans.

### `[preview]` in `config.toml`

```toml
[preview]
max_auto_load_mb = 50
chunk_size_kb = 256
quick_view_tab_behavior = "swap_side" # or "focus_preview"
```
