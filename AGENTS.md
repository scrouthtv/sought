# AGENTS.md

Guidance for coding agents working in `sought` — a cross-platform, keyboard-centered dual-panel file browser built in Rust (Edition 2024) with `iced` 0.14.

---

## Workspace Layout

Keep core domain crates GUI-free and cross-platform (Linux Wayland/X11, Windows, macOS):

| Crate | Responsibility |
| --- | --- |
| `crates/sought-fs` | `FileSystem` trait, `LocalFs`, `MockFs`, sorting, wildcard filtering, MIME detection, formatting, background `ops`. Zero GUI dependencies. |
| `crates/sought-config` | TOML `Config` / `SessionState` schemas, `ConfigStore` / `SessionStore` traits, `Memory*Store`, unknown-key validation. Zero GUI dependencies. |
| `crates/sought-theme` | Toolkit-agnostic `AppPalette`, KDE `kdeglobals`/`.colors` parsing, `dark-light` fallback. Zero GUI dependencies. |
| `crates/sought-elevate` | Hardened elevated helper (`sought-helper`), allowlisted binary IPC, `SafeElevatedFs`, `ElevatedFs`, `ElevationManager`, `MockElevationManager`. Zero GUI dependencies. |
| `crates/sought-ui` | `iced` 0.14 multi-window daemon (`sought`), library target (`lib.rs`), panels, menus, dialogs, context menu, icons, launcher, DnD bridge, E2E tests, screenshot generator. |

When introducing new features that don't match an existing crate, consider creating a new crate.

---

## Commands

`.cargo/config.toml` sets `ICED_TEST_BACKEND = "tiny-skia"` so headless `iced_test` rendering runs on CPU without X11/Wayland or a GPU.

```bash
# Required before finishing any task (run only on our workspace crates via --workspace)
cargo test --workspace --quiet --message-format=short
cargo clippy --workspace --quiet --all-targets --no-deps

# Regenerate main-screen screenshots (dark + light) after UI changes
cargo run -p sought-ui --quiet --example screenshots --features papirus-icons

# Run the desktop app (use release mode for smooth UI performance)
cargo run -r -p sought-ui --quiet
```

---

## Git & GitHub Workflow

- **Use `gh` CLI**: Always use `gh` for GitHub operations (issues, comments, PRs, labels, CI runs, repo metadata) instead of curling the GitHub API directly — `gh` authentication is already configured and more reliable.
- **Branch Naming**: Branch from `main` using a short, descriptive prefixed name:
  - `feat/<topic>` — new features or enhancements
  - `fix/<topic>` — bug fixes
  - `docs/<topic>` — documentation, templates, or `AGENTS.md` updates
  - `ci/<topic>` — CI workflows and repo automation
  - `refactor/<topic>` — internal refactors with no behavior change
- **Commit Messages**: Use imperative mood with a concise, capitalized subject line describing *what* changed (and *why* in the body when helpful), referencing the relevant issue number (`(#12)` or `Fixes #12` in the PR description).
  - Write messages that make sense in `git log` without opening the PR: summarize the actual behavioral or structural change, not the trigger for the commit.
  - **Good**: `Fix menu bar single-click and hover switching (#9)`, `Validate parent path before overwriting symlink target (#12)`
  - **Bad**: `Address PR review`, `Address feedback`, `Fix review comments`, `Apply requested changes`
  - When a commit addresses multiple distinct review items, list each change in the commit body or split them into separate commits.
- **Focused Pull Requests**: Keep each PR strictly focused and on-topic. Do not bundle unrelated bugs, clippy warnings, or cleanups noticed along the way into the same PR — open a separate PR or file an issue instead.

---

## Hard Rules & Gotchas

### 1. Hermetic Tests — Never Touch Host Files or Spawn OS Processes
- `cargo test` must **never** read/write the user's local filesystem (`~/.config/sought`, real directories, disk MIME sniffing, OS icon lookups) or spawn external processes.
- Any new OS/IO integration must live behind a trait injected via `AppDeps` (`crates/sought-ui/src/app/mod.rs`) with a matching in-memory mock/noop implementation (`MockFs`, `MemoryConfigStore`, `MemorySessionStore`, `MockLauncher`, `NoopDndPlatform`, `MockElevationManager`, `IconSet::embedded`).
- In non-local/mock code paths, call `fs.detect_mime(...)` (via `FileSystem::detect_mime`) or `sought_fs::detect_mime_from_bytes` — never perform direct `std::fs` MIME sniffing outside `LocalFs`.

### 2. Docs and Screenshots
- For all new or changed behavior add or update unit tests and hermetic E2E in `crates/sought-ui/tests/e2e/`.
- Always run `cargo test --workspace --quiet` and `cargo clippy --workspace --quiet --all-targets --no-deps` before finishing (limiting tests and clippy to our workspace crates).
- Always update the relevant `docs/*.md` file when architecture, config, or behavior changes
- Regenerate screenshots as required.

### 3. Exact Modifier Matching in Keybindings (`Sought::handle_key`)
- Always match the **full** `Modifiers` state (`modifiers == Modifiers::CTRL`, `modifiers == (Modifiers::CTRL | Modifiers::SHIFT)`, `modifiers.is_empty()`).
- Never check only a positive modifier (e.g. `modifiers.control()`) or match `Key::Named(...)` without guarding modifiers — otherwise `Ctrl+R`/`Ctrl+A` hijack `Ctrl+Alt+<letter>` quick filtering, `Alt+Tab` toggles panels, `Alt+F4` launches the editor, and `Shift+Home` hijacks filter text selection.
- Explicitly allow `Shift` only where intended (e.g. case-sensitive quick-filter triggers).

### 4. Configuration Changes (`sought-config`)
- Every config struct must derive/use `#[serde(default)]`.
- Register every new section and key in `collect_unknown_keys()` (`crates/sought-config/src/lib.rs`), or valid configs will emit false `"Unknown configuration key"` warnings.

### 5. UI Responsiveness & Threading
- Never block the UI thread (`update()`, `handle_key()`, or `view()`) with filesystem I/O, MIME sniffing, OS icon lookups, config/session persistence, or external process launching. Dispatch blocking work off the UI thread via `spawn_blocking` / `spawn_blocking_stream` (`crates/sought-ui/src/app/tasks.rs`) with generation/cancellation guards (or `sought-fs::ops` for progress-tracked transfers). See [`docs/async-operations.md`](docs/async-operations.md).
- Never call `std::thread::spawn` directly for one-shot background jobs — route them through `spawn_blocking` so they run on the bounded shared worker pool (`2..=8` named `sought-worker-*` threads with `catch_unwind`). Only long-running, streaming, `Condvar`-blocking, or event-loop work (e.g. `spawn_blocking_stream`, `sought-fs::ops`, DnD loops/pipe reads) should use a dedicated thread.
- Resolve OS icons asynchronously via `IconResolver` → `IconSet::apply_resolved` so `IconSet::icon_for` in `view()` stays O(1) with zero disk I/O.
- Keep `Sought::subscription()` idle-free: only subscribe timers and drag/resize listeners while the corresponding state is active.
- Keep file operations (`sought-fs::ops`) and platform DnD loops off the UI thread.

### 6. Cross-Platform, Dependencies & Feature Flags
- Gate OS-specific code cleanly with `#[cfg(...)]` so Linux (Wayland + X11), Windows, and macOS all stay healthy.
- Minimize new dependencies and keep optional bundled assets behind feature flags (e.g. `papirus-icons`).

### 7. Never Assume a Local Filesystem (`FileSystem` Abstraction)
- Never assume `FileEntry::path` or `panel.cwd` lives on the host OS disk. Route filesystem operations, MIME detection, path separators, and breadcrumbs through `FileSystem` (`fs.detect_mime`, `fs.path_separator`, `fs.breadcrumbs`) — never call `std::fs::*` or use `std::path::MAIN_SEPARATOR` outside `LocalFs`.
- Guard host-OS integrations (Windows/macOS shell icon APIs, XDG `special_dirs`, external launchers `Enter`/`F4`/`F9`/`Open with...`, outbound `file://` DnD) with `fs.local_path(&path)`.
- Only compare paths for identity/self-descendant/same-parent checks when `Arc::ptr_eq(&src_fs, &dst_fs)`.


### 8. Windows & Dialogs
- Use `dialog_button_style` for secondary/neutral dialog and window footer buttons and `dialog_primary_button_style` for the default Enter-activated confirm button — never `flat_button_style`.
- Always chain `window::gain_focus` (and `operation::focus` + `operation::select_all` for text-input dialogs) **after** `window::open` completes via `open_task.then(...)`, never in parallel inside `Task::batch`.
- **Single-`Escape` dismissal for `text_input` widgets**: `iced::widget::text_input` captures `Escape` (`event::Status::Captured`), so `iced::keyboard::listen()` never receives the first press. Every state that can hold a focused `text_input` (dialogs, quick filter, command line, and any future text-input overlay/window) **must** be included in the captured-`Escape` `event::listen_with` branch in `Sought::subscription()`, and clearing an app-side `*_focused` flag must also return `command::unfocus_all()` (or close the window) so a single `Escape` exits cleanly (`iced` 0.14 does not re-export `operation::unfocus()`).
- See [`docs/windows-and-dialogs.md`](docs/windows-and-dialogs.md) for lifecycle, resizing, keyboard, and styling conventions.

### 9. Group Concerns in `struct Sought`
- Do **not** add new flat fields directly to `struct Sought` (`crates/sought-ui/src/app/mod.rs`) when they belong to a cohesive subsystem.
- Place new state and its public accessors on the matching grouped struct instead — `windows: WindowState` (including `options: OptionsState`), `elevation: ElevationState`, `dnd: DndState`, `menus: MenuState`, `pointer: PointerState`, `appearance: Appearance`, or `CoalescedWriter<S>` — or introduce a new focused struct when adding a distinct concern.

---

## Where to Look

| Topic | Documentation |
| --- | --- |
| Workspace, `FileSystem`, `ops`, launcher, multi-window daemon, keybindings | [`docs/architecture.md`](docs/architecture.md) |
| Background `Task`s, async MIME/icons, cancellation, coalesced saves | [`docs/async-operations.md`](docs/async-operations.md) |
| Command line, `sought-console`, built-ins, shortcuts, history | [`docs/command-line.md`](docs/command-line.md) |
| `config.toml` schema, persistence, adding options/categories | [`docs/configuration.md`](docs/configuration.md) |
| Right-click hold trigger, floating overlay, adding context menu items | [`docs/context-menu.md`](docs/context-menu.md) |
| In-app & cross-app DnD (Wayland, X11, Windows, macOS) | [`docs/drag-and-drop.md`](docs/drag-and-drop.md) |
| Cross-platform OS icon lookup, MIME detection, `papirus-icons` | [`docs/icons.md`](docs/icons.md) |
| Structured `FsError`, `sought-elevate` helper security model, interactive elevation UI | [`docs/permissions-and-elevation.md`](docs/permissions-and-elevation.md) |
| Secondary window lifecycle, focus/select-all, dialog button styles, Enter/Escape | [`docs/windows-and-dialogs.md`](docs/windows-and-dialogs.md) |
