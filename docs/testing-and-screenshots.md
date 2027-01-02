# End-to-End Testing & Automated Screenshot Generation

This guide explains how `sought`'s hermetic end-to-end (E2E) test suite works and how contributors can add new E2E tests and auto-generated screenshots without touching the host filesystem or requiring a display server.

See also:
- [Architecture & Developer Guide](architecture.md) — workspace layout, `FileSystem` trait, `ops`, and `iced::daemon` multi-window model
- [OS Icon Retrieval](icons.md) — `IconSet::embedded` and optional `papirus-icons` fallback
- [Conflict Resolution](conflict-resolution.md) — interactive copy/move conflict dialog covered by both E2E tests and screenshots

---

## 1. Overview & Commands

`.cargo/config.toml` sets:

```toml
[env]
ICED_TEST_BACKEND = "tiny-skia"
```

This makes `iced_test::simulator::Simulator` render on CPU via `tiny-skia`, so both E2E tests and screenshot generation run cleanly in headless environments (CI, containers, SSH) with no X11/Wayland display or GPU.

```bash
# Run all unit tests + hermetic E2E tests
cargo test --workspace --quiet

# Run only the E2E integration test suite
cargo test -p sought-ui --test e2e --quiet

# Run with the bundled Papirus-style SVG icon fallback enabled
cargo test --workspace --features sought-ui/papirus-icons --quiet

# Regenerate all screenshots (dark + light) into docs/screenshots/
cargo run -p sought-ui --example screenshots --features papirus-icons --quiet
```

> [!IMPORTANT]
> **`cargo test` shall never write to disk.**
> E2E tests call `Simulator::snapshot(&theme)` purely in memory to verify layout and rasterization. PNG files are written to `docs/screenshots/` **only** when explicitly running the `screenshots` example binary.

---

## 2. Hermetic Isolation Architecture (`AppDeps`)

`sought-ui` exposes a library target (`crates/sought-ui/src/lib.rs`) alongside the thin `sought` binary (`src/main.rs`). Production code constructs `Sought` via `Sought::new()`, while E2E tests and the screenshot generator inject in-memory doubles via `Sought::with_deps(AppDeps)` (which returns `(Sought, Task<Message>)` and uses a synthetic `window::Id::unique()` instead of calling `window::open`).

| Dependency | Production (`Sought::new`) | Tests & Screenshots (`Sought::with_deps`) |
| --- | --- | --- |
| Filesystem (`left_fs`, `right_fs`) | `Arc<LocalFs>` | `Arc<MockFs>` (`crates/sought-fs/src/mock.rs`) — fully in-memory, zero disk I/O |
| Config persistence (`config_store`) | `Arc<TomlFileStore>` | `Arc<MemoryConfigStore>` (`crates/sought-config/src/lib.rs`) |
| Session persistence (`session_store`) | `Arc<TomlSessionStore>` | `Arc<MemorySessionStore>` (`crates/sought-config/src/session.rs`) |
| External launchers (`launcher`) | `Arc<SystemLauncher>` | `Arc<MockLauncher>` (`crates/sought-ui/src/launcher.rs`) — records `View`, `OpenWith`, `Edit`, `Terminal` |
| Platform drag-and-drop (`dnd`) | Platform backend | `Arc<NoopDndPlatform>` (`crates/sought-ui/src/dnd.rs`) |
| Privilege elevation (`elevation_manager`) | `Arc<SystemElevationManager>` | `Arc<MockElevationManager>` (`crates/sought-elevate/src/lib.rs`) — in-memory, never spawns helpers or prompts OS auth |
| Theme palette (`palette`) | `detect_theme()` | `AppPalette::default_dark()` / `AppPalette::default_light()` |
| Icons (`icons`) | `IconSet::load(...)` | `IconSet::embedded(is_dark)` — compiled-in SVGs (+ `papirus-icons` when enabled), zero OS icon lookups |

### `MockFs` Details

`MockFs` (`crates/sought-fs/src/mock.rs`) implements `FileSystem` entirely in memory:
- `add_dir` / `add_file`: quick fixture builders.
- `add_dir_with_meta` / `add_file_with_meta`: attach `MockMeta` (`date_text`, `attr_text`, `modified`, `is_symlink`, `is_executable`) for deterministic sorting and realistic screenshots.
- `read_file_bytes`: assert transferred file contents after copy/move operations.
- `with_local_paths(true)`: opt-in flag so `local_path()` returns `Some(path)`. Use this **only** in tests that need to exercise host-guarded paths (such as `Enter`/`F4`/`F9`/`Open with...` with `MockLauncher`). By default `local_path()` returns `None`, matching non-local backends like SFTP or archives.
- Permission simulation helpers (`deny_read`, `deny_write`, `deny_delete`, `deny_chmod`, `bypass_permissions_clone`, `set_mock_mode`, `set_mock_owner`): exercise `FsError::PermissionDenied`, mid-op elevation prompts, and Properties chmod/owner flows purely in memory without touching real host permissions.
- MIME detection uses `detect_mime_from_bytes` on the in-memory byte slice, never `std::fs::File::open`.

---

## 3. End-to-End Testing (`crates/sought-ui/tests/`)

The E2E suite lives in:
- `crates/sought-ui/tests/common/mod.rs` — reusable `TestHarness` and `build_fixture_fs()`.
- `crates/sought-ui/tests/e2e/` — integration tests split by concern into a single `e2e` test binary (`main.rs` + 11 submodules: `async_fs.rs`, `clipboard.rs`, `console.rs`, `dnd.rs`, `file_ops.rs`, `navigation.rs`, `permissions.rs`, `preview.rs`, `sorting_and_filtering.rs`, `tabs.rs`, `windows_and_keyboard.rs`). Filter by module with e.g. `cargo test --quiet -p sought-ui --test e2e permissions::`.

### How `TestHarness` Works

`TestHarness` wraps `Sought` together with handles to the `Arc<MockFs>`, `MemoryConfigStore`, `MemorySessionStore`, and `MockLauncher`:

| Helper | Purpose |
| --- | --- |
| `TestHarness::new_with_fixture()` | Standard non-local `MockFs` fixture (`/home/alex/projects/sought` left, `/home/alex/Documents` right). |
| `TestHarness::new_with_local_mock_fixture()` | Same fixture with `.with_local_paths(true)` for hermetic `MockLauncher` tests. |
| `TestHarness::with_fs_and_stores(...)` | Custom `MockFs`, start paths, config store, and session store (e.g. session restore tests). |
| `run_task(task)` / `update(msg)` | Calls `app.update(msg)` and synchronously drains any returned `Task<Message>` outputs via `iced_runtime::task::into_stream`, exercising real async directory loads, MIME sniffing, and persistence paths. |
| `click_main(label)` / `click_window(id, size, label)` | Builds a headless `iced_test::Simulator`, clicks a widget by text selector, and dispatches every produced `Message` through `update()`. |
| `interact_window(id, size, \|ui\| ...)` | Lower-level access to `Simulator` for custom interactions (hover, `typewrite`, `tap_key`, `find`). |
| `assert_window_renders(id, size)` | Lays out and rasterizes a window into an in-memory `Snapshot` to catch layout/rendering panics without writing PNGs. |
| `press_named` / `press_named_with_mods` / `press_char_with_mods` / `press_numpad_plus_ctrl` | Dispatches `Message::KeyPressed` with exact `Modifiers`, matching `Sought::subscription()`. |
| `wait_for_active_op()` | Polls `Message::PollActiveOp` until a background `FileOperation` finishes (5 s timeout guard). |
| `open_context_menu_on(side, idx)` | Simulates the 1-second right-click hold trigger (`RowRightClicked` + `RightHoldTick`). |

### Writing a New E2E Test

Add a `#[test]` function to the matching submodule under `crates/sought-ui/tests/e2e/` (e.g. `navigation.rs`, `file_ops.rs`, `clipboard.rs`):

```rust
#[test]
fn my_new_workflow() {
    let mut h = TestHarness::new_with_fixture();

    // Mutate the mock filesystem or interact via Simulator / keyboard
    h.fs.add_file("/home/alex/projects/sought/demo.txt", b"hello".as_slice());
    h.press_char_with_mods("r", Modifiers::CTRL);

    // Click UI elements by visible text
    h.click_main("Mark");
    h.click_main("Select All");

    // Verify state and in-memory rendering
    assert!(h.active_entry_names().contains(&"demo.txt".to_string()));
    h.assert_window_renders(h.main_window(), TEST_WINDOW_SIZE);
}
```

### Currently Covered Areas in `tests/e2e/`

- **`navigation.rs`** (5 tests): startup, dual-panel navigation (`Tab`, arrows, `PageUp`/`PageDown`, `Ctrl+Up`/`Ctrl+Down` category jumps, `Home`/`End`, `Enter`, `Backspace` cursor preservation), breadcrumbs & separator options, single-click folder opening, reload (`Ctrl+R`), and drive bar navigation / mount / unmount / hotplug
- **`tabs.rs`** (5 tests): tabs (`Ctrl+T`, `Ctrl+Tab`, `Ctrl+W`, double-click close, locking & locked-tab navigation guard), directory history dropdown & persistence, per-tab sort order, and `SessionState` persistence/restore round-trip
- **`sorting_and_filtering.rs`** (4 tests): sorting (`Name`, `Ext`, `Size`, `Date`, `Attr`, ignore leading dot), column resize config persistence, marking (`Space`, `Mark → Select All`, `Ctrl+Shift+A`, `Ctrl+NumpadAdd`, right-click drag range selection), and quick filter (`Ctrl+Alt+<letter>`, `Insensitive`/`Smart` case modes, `Alt`/`None` shortcuts, `Escape`)
- **`file_ops.rs`** (3 tests): file operations (`F7` create dir, `Shift+F4` create file, `F5` copy + collision guard, `Shift+F5` copy to new name, `F6` move, `Shift+F6` rename, context menu delete) and filesystem watch debouncing/reload
- **`dnd.rs`** (5 tests): in-app drag-and-drop (copy default, `Shift` move, marked vs. unmarked items, parent row safety, tab hover switch) and external inbound DnD hover/badge rendering
- **`windows_and_keyboard.rs`** (6 tests): headless main-screen rendering, context menu, `Properties`, `Options`, and `About` windows, focused-window `Enter`/`Escape` routing, exact modifier matching (`extra_modifiers_do_not_trigger_shortcuts`), external launcher recording (`Enter`, `F4`, `F9`, `Open with...`), and non-local FS blocking of OS launchers
- **`console.rs`** (5 tests): command line focus gating & release, built-ins & history navigation, `cd -<n>` history offset, external execution mode / local guard, and output clearing on directory change or file ops
- **`preview.rs`** (5 tests): standalone `F3` preview window & inline Quick View shortcuts, Rust code viewer default, image-to-text viewer switching, hover-driven Quick View in single-click mode, and native pinch-to-zoom routing
- **`clipboard.rs`** (5 tests): copy/paste (same-dir duplicate & conflict), cut dimming & clear-on-paste, non-local FS virtual path safety & copy paths, create file from PNG/text clipboard data, and edit/context menu rendering with text-input isolation
- **`async_fs.rs`** (2 tests): stale async directory-load / MIME-update cancellation and async local MIME sniffing
- **`permissions.rs`**: interactive elevation confirmation, mid-op Delete permission prompts (Skip/Cancel), stale auth-completion binding, one-shot `BrowseDir` persistence, background reload during auth, tab-scoped elevated read grants & revocation on drop/expiry, `F3` preview byte-source denial & grant reuse, Properties owner & chmod apply, and Properties single-`Escape` dismissal

### Common Pitfalls

- **Always drain `Task<Message>`**: Use `h.update(msg)` instead of calling `h.app.update(msg)` directly, or async directory loads and saves won't complete.
- **Keep tests hermetic**: Never read/write `~/.config/sought`, real user directories, or spawn external processes. Always inject mocks through `AppDeps`.
- **Match exact modifiers**: When testing keyboard shortcuts, pass the exact `Modifiers` combination expected by `Sought::handle_key` (`crates/sought-ui/src/app/keyboard.rs`).

---

## 4. Automated Screenshot Generation

The screenshot generator lives in `crates/sought-ui/examples/screenshots.rs`. Running:

```bash
cargo run -p sought-ui --quiet --example screenshots --features papirus-icons
```

renders screenshots headlessly using `MockFs`, `MemoryConfigStore`, `MemorySessionStore`, `MockLauncher`, `NoopDndPlatform`, and `IconSet::embedded` into `docs/screenshots/`:

| Output file | Function | Size |
| --- | --- | --- |
| `docs/screenshots/main-dark.png` | `capture_main_screen(AppPalette::default_dark(), ...)` | `1280 × 768` (rendered at 2× scale by `iced_test`) |
| `docs/screenshots/main-light.png` | `capture_main_screen(AppPalette::default_light(), ...)` | `1280 × 768` (rendered at 2× scale by `iced_test`) |
| `docs/screenshots/conflict-dark.png` | `capture_conflict_dialog(AppPalette::default_dark(), ...)` | `1280 × 768` (composite: `620 × 290` modal dialog over main window) |
| `docs/screenshots/conflict-light.png` | `capture_conflict_dialog(AppPalette::default_light(), ...)` | `1280 × 768` (composite: `620 × 290` modal dialog over main window) |
| `docs/screenshots/console-inline-dark.png` | `capture_console_screenshot(AppPalette::default_dark(), ...)` | `1280 × 768` (rendered at 2× scale by `iced_test`) |
| `docs/screenshots/console-inline-light.png` | `capture_console_screenshot(AppPalette::default_light(), ...)` | `1280 × 768` (rendered at 2× scale by `iced_test`) |
| `docs/screenshots/quick-view-code-dark.png` | `capture_quick_view_code(AppPalette::default_dark(), ...)` | `1280 × 768` (rendered at 2× scale by `iced_test`) |
| `docs/screenshots/quick-view-code-light.png` | `capture_quick_view_code(AppPalette::default_light(), ...)` | `1280 × 768` (rendered at 2× scale by `iced_test`) |
| `docs/screenshots/color-options-dark.png` | `capture_options_color_window(AppPalette::default_dark(), ...)` | `1280 × 768` (composite: `680 × 460` Options window over main window) |
| `docs/screenshots/color-options-light.png` | `capture_options_color_window(AppPalette::default_light(), ...)` | `1280 × 768` (composite: `680 × 460` Options window over main window) |
| `docs/screenshots/preview-image-dark.png` | `capture_preview_image_window(AppPalette::default_dark(), ...)` | `1280 × 768` (composite: `860 × 640` `F3` preview over main window; skipped if gitignored asset is absent) |
| `docs/screenshots/preview-image-light.png` | `capture_preview_image_window(AppPalette::default_light(), ...)` | `1280 × 768` (composite: `860 × 640` `F3` preview over main window; skipped if gitignored asset is absent) |

### Compositing Multiple Windows, Dialogs & Popups

`examples/screenshots.rs` provides native `iced` widget-level compositing (`render_composite_snapshot`) that stacks arbitrary secondary windows, dialogs, and popups on top of a parent window inside a single `iced::widget::stack!` and renders them in one `Simulator` pass (zero extra dependencies, native `tiny-skia` SDF blurred drop shadows, and 2× HiDPI synthetic title bars):

```rust
let snapshot = render_composite_snapshot(
    &app,
    palette,
    app.windows.main_window_id(),
    SCREENSHOT_SIZE,
    &[OverlayLayer {
        window_id: dialog_id,
        size: DIALOG_SIZE,
        placement: WindowPlacement::Centered, // or CenterOffset { dx, dy } / At { x, y }
        chrome: WindowChrome::Titled(app.title(dialog_id)), // or WindowChrome::Frameless
        backdrop_alpha: MODAL_BACKDROP_ALPHA, // 0.28 for modal dialogs, 0.0 for non-modal windows
    }],
);
save_snapshot(snapshot, output_path);
```

- **`WindowPlacement`**: `Centered`, `CenterOffset { dx, dy }` (for cascading multiple windows), or explicit `At { x, y }`.
- **`WindowChrome`**: `Titled(String)` (OS-neutral `28 px` themed title bar, `1 px` border, rounded corners, and soft drop shadow) or `Frameless` (border + drop shadow only, suitable for popups).
- **`backdrop_alpha`**: optional dark scrim drawn directly beneath a layer (`0.28` for modal dialogs, `0.0` for non-modal windows like the `F3` previewer).

### How `save_snapshot` Works

`iced_test::simulator::Snapshot::matches_image(path)` automatically appends `-<renderer>` to the filename stem (e.g. `foo-tiny-skia.png`) when writing a new PNG. `save_snapshot` in `examples/screenshots.rs` handles this cleanly by:
1. Writing to a staged `.tmp-<stem>.png` path inside `docs/screenshots/`.
2. Finding the generated `.tmp-<stem>-<renderer>.png` file.
3. Replacing the final deterministic path (e.g. `docs/screenshots/main-dark.png`).

Because `iced_test` uses `tiny-skia` on CPU at a fixed `scale_factor = 2.0`, output dimensions and appearance are deterministic across machines without a GPU.

### How to Add Your Own Auto-Generated Screenshot

Follow these steps in `crates/sought-ui/examples/screenshots.rs` to capture a new screen, menu, overlay, or dialog:

1. **Define a window size constant** matching the window's logical dimensions in `app`:
   ```rust
   const OPTIONS_WINDOW_SIZE: Size = Size::new(820.0, 520.0);
   ```

2. **Write a `capture_<name>(palette: AppPalette, output_path: &Path)` function**:
   - Build a `MockFs` using `build_showcase_fs()` (or add scenario-specific entries with `add_file_with_meta` / `add_dir_with_meta`).
   - Construct the app with `Sought::with_deps(AppDeps { ... })` and call `drain_task(&mut app, init_task)`.
   - Drive the app into the desired UI state by dispatching `Message` values (and calling `drain_task` on each returned `Task<Message>` if the message triggers async work):
     ```rust
     fn capture_options_window(palette: AppPalette, output_path: &Path) {
         let fs_dyn: Arc<dyn FileSystem> = Arc::new(build_showcase_fs());
         let (mut app, init_task) = Sought::with_deps(AppDeps {
             left_fs: Arc::clone(&fs_dyn),
             right_fs: fs_dyn,
             left_start: PathBuf::from("/home/alex/projects/sought"),
             right_start: PathBuf::from("/home/alex/Documents"),
             config_store: Arc::new(MemoryConfigStore::new()),
             session_store: Arc::new(MemorySessionStore::new()),
             launcher: Arc::new(MockLauncher::new()),
             dnd: Arc::new(NoopDndPlatform),
             palette,
             icons: IconSet::embedded(palette.is_dark),
             window_size: SCREENSHOT_SIZE,
         });
         drain_task(&mut app, init_task);

         let task = app.update(Message::OpenOptions);
         drain_task(&mut app, task);

         let win = app.options_window().expect("options window should open");
         let theme = app.theme(win);
         let mut ui = Simulator::with_size(
             Settings::default(),
             OPTIONS_WINDOW_SIZE,
             app.view(win),
         );
         let snapshot = ui.snapshot(&theme).expect("render options snapshot");
         drop(ui); // release immutable borrow of `app` before any further updates
         save_snapshot(snapshot, output_path);
     }
     ```
   - For dialogs or overlays rendered inside the main window (menus, context menu, quick filter, DnD badge), render `app.main_window_id()` at `SCREENSHOT_SIZE`.
   - For secondary OS windows (`Options`, `About`, `Properties`, `Dialog`, conflict/progress window), pass that window's `window::Id` and logical `Size`.
   - For states driven by background threads (like `capture_conflict_dialog`), poll `Message::PollActiveOp` in a bounded loop until the expected window/title appears, and remember to call `drop(ui)` before sending cleanup messages like `Message::CancelActiveOp`.

3. **Register dark and light calls in `main()`**:
   ```rust
   capture_options_window(
       AppPalette::default_dark(),
       &out_dir.join("options-dark.png"),
   );
   capture_options_window(
       AppPalette::default_light(),
       &out_dir.join("options-light.png"),
   );
   ```

4. **Run and visually inspect**:
   ```bash
   cargo run -p sought-ui --quiet --example screenshots --features papirus-icons
   ```
   Commit the generated PNGs under `docs/screenshots/` and reference them from `README.md` or the relevant `docs/*.md` guide.

### Combining Dark & Light Screenshots (Optional)

`docs/screenshots/combine.py` (Python + Pillow) composites every `*-dark.png` / `*-light.png` pair in `docs/screenshots/` into a matching `*-split.png` showcase image with an oblique center split (`--slant 0.1` by default):

```bash
python3 docs/screenshots/combine.py
```

You can also pass `--dark`, `--light`, and optionally `--output` to combine a single pair, or override `--dir`, `--slant`, `--line-width`, and `--line-color`.

---

## 3. Continuous Integration (`.github/workflows/ci.yml`)

GitHub Actions runs on every push to `main` and every pull request:

- **Cross-platform Test & Clippy (`ubuntu-latest`, `macos-latest`, `windows-latest`)**: runs `cargo test --workspace --quiet` and `cargo clippy --workspace --quiet --all-targets --no-deps -- -D warnings`.
  - E2E tests use `primary_mod()` (`tests/common/mod.rs`) so primary shortcuts send `Command` on macOS and `Ctrl` on Linux/Windows.
  - `MockFs` overrides `FileSystem::path_separator()` to `"/"` so POSIX-style virtual test paths behave identically on Windows.
- **Elevation security integration (`elevation-integration`, Linux & Windows)**: explicitly builds and runs the host-touching security examples outside `cargo test` (`cargo run -p sought-elevate --example security_integration` on Linux and `cargo run -p sought-elevate --example windows_security_integration` on Windows).
- **Screenshot freshness (Linux)**: runs `python3 docs/screenshots/verify.py`, which regenerates screenshots via `cargo run -p sought-ui --quiet --example screenshots --features papirus-icons` and `docs/screenshots/combine.py`, then compares generated PNGs against the committed ones using Pillow (allowing minor cross-distro font-hinting drift while failing on real UI/dimension/missing-file changes and uploading generated PNGs as an artifact on failure).
- **Documentation metric (PRs)**: verifies that at least 2% of changed non-lockfile, non-test/example text lines touch documentation (`docs/`, `*.md`, or Rust `//` comments). Can be bypassed for pure internal refactors or trivial bug fixes via the `skip-docs-metric` PR label.
