# Architecture & Developer Guide

This document describes `sought`'s workspace architecture, filesystem abstraction, asynchronous file operations, external application launcher, multi-window UI model, and dev build configuration.

See also:
- [Async Operations & UI Threading](async-operations.md) — background `Task` helpers, two-phase MIME/icon resolution, cancellation, and serialized persistence
- [Command Line](command-line.md) — `sought-console`, built-ins, shortcuts, inline vs external execution, and history persistence
- [Configuration](configuration.md) — `config.toml` schema, persistence, and adding new options
- [Conflict Resolution](conflict-resolution.md) — interactive copy/move conflict protocol, auto-rename rules, and dialog UI
- [Context Menu](context-menu.md) — right-click hold trigger, overlay rendering, and adding menu options
- [Drag and Drop](drag-and-drop.md) — in-app and cross-platform (Wayland, X11, Windows, macOS) DnD architecture
- [Drives & Drive Bar](drives.md) — `sought-drives`, UDisks2/Win32/macOS backends, UUID labeling, and `[drives]` config
- [OS Icon Retrieval](icons.md) — cross-platform icon lookup, MIME detection, and caching
- [Permissions & Privilege Elevation](permissions-and-elevation.md) — `FsError` diagnostics, `sought-elevate` helper security model, interactive elevation flows, and `[elevation]` config
- [File Previewer](previewer.md) — modular streaming `sought-preview` crate (`F3` windows & `Ctrl+Q` Quick View)
- [Tabs & Session Persistence](tabs.md) — per-panel tab bars, `TabGroup`, shortcuts, and `session.toml` persistence
- [Testing & Screenshots](testing-and-screenshots.md) — hermetic `MockFs` E2E tests and automated headless screenshot generation
- [Windows & Dialogs](windows-and-dialogs.md) — secondary window lifecycle, focus/select-all, and dialog styling conventions

---

## 1. Workspace Structure

`sought` is organized as a multi-crate Cargo workspace (`resolver = "2"`, Rust Edition 2024) so core domain logic remains independent of the GUI toolkit and future backends (e.g. `sought-remote`, `sought-packer`) can be added as sibling crates:

| Crate | Path | Responsibility |
| --- | --- | --- |
| `sought-clipboard` | `crates/sought-clipboard` | Toolkit-agnostic `Clipboard` trait, `MockClipboard`, `SystemClipboard` (Linux Wayland `wl_data_device` + `ext-data-control-v1`/`zwlr-data-control-v1`, X11 `x11rb`, macOS `NSPasteboard`, Windows Win32), URI list & GNOME/KDE cut codecs, DIB/BMP/TIFF → PNG conversion. Zero GUI dependencies. |
| `sought-fs` | `crates/sought-fs` | `FileSystem` trait, `LocalFs`, `FileEntry`, sorting, wildcard (`*`, `?`) & regex filtering, MIME sniffing, formatting (`humansize`, `timeago`, `unix_mode`), shared `sought-worker-*` pool (`worker.rs`), and background copy/move (`ops`). Zero GUI dependencies. |
| `sought-preview` | `crates/sought-preview` | Modular, streaming file previewer (`struct Previewer`, `PreviewRegistry`, Text, Hex, feature-gated Image/SVG, Markdown, and pure-Rust `hayro` PDF viewers). |
| `sought-config` | `crates/sought-config` | TOML configuration schema, `ConfigStore` & `SessionStore` persistence traits (`config.toml` and `session.toml`), unknown-key validation. |
| `sought-console` | `crates/sought-console` | GUI-free command line state (`Console`), quote-aware tokenizer, built-in parser & help metadata, `cd` path resolution, and shell/terminal invocation builders. |
| `sought-drives` | `crates/sought-drives` | GUI-free `DriveManager` trait, `MockDriveManager`, UUID-aware labeling (`sought_fs::format_size`), and platform backends (Linux UDisks2 + `/proc/self/mountinfo`, Windows Win32 + `WM_DEVICECHANGE`, macOS `diskutil` + `/Volumes` watcher). |
| `sought-elevate` | `crates/sought-elevate` | GUI-free elevated helper daemon (`sought-helper` + `sought --elevated-helper`), allowlisted binary IPC protocol, OS-native caller authentication (Linux Polkit/`SO_PEERCRED`, Windows secured Named Pipe, macOS XPC/`LOCAL_PEERCRED`), `ElevatedFs`, `ElevationManager`, and `MockElevationManager`. See [Permissions & Privilege Elevation](permissions-and-elevation.md). |
| `sought-theme` | `crates/sought-theme` | Toolkit-agnostic `AppPalette` (including semantic `danger_fg` / `warning_fg` / `success_fg`), KDE `kdeglobals`/`.colors` parsing (`rust-ini`), GTK `settings.ini` icon-theme fallback, Windows DWM accent / High Contrast detection, and `dark-light` fallback. |
| `sought-ui` | `crates/sought-ui` | `iced` 0.14 multi-window desktop binary (`sought`), panels, menus, dialogs, context menu, icons, and external launcher. |

### Dev Build Profile

Root `Cargo.toml` sets:

```toml
[profile.dev.package."*"]
opt-level = 2
```

GUI rendering crates (`iced`, `wgpu`, `tiny-skia`, `cosmic-text`, `resvg`) have significant per-frame overhead at `opt-level = 0`. Compiling third-party dependencies at `opt-level = 2` keeps dev UI responsiveness near release speed while keeping incremental rebuilds of `sought-*` crates fast.

---

## 2. Filesystem Abstraction (`crates/sought-fs`)

### The `FileSystem` Trait

Every panel owns an `Arc<dyn FileSystem>` (`crates/sought-fs/src/lib.rs`). Implementing a new backend (for example, SFTP, S3, or archive browsing) requires implementing `FileSystem: Send + Sync`:

- **Listing & metadata**: `read_directory`, `read_directory_unsorted`, `exists`, `is_dir`, `file_size`, `get_mode`, `stat_owner`, `stat_entry` (returning `Result<_, FsError>` for fallible operations; `FileEntry` includes `mode`, `readonly`, and `accessible`).
- **Mutations & streams**: `create_dir`, `create_file`, `open_read`, `open_read_seek`, `create_write`, `remove_file`, `remove_dir_all`, `set_permissions`, `set_readonly`.
- **Optional hooks**:
  - `try_rename(&self, src, dest) -> Result<bool, FsError>`: fast intra-FS move (e.g. `std::fs::rename`). Return `Ok(true)` if handled, or `Ok(false)` to fall back to streaming copy + delete (used by `LocalFs` on cross-device `EXDEV` errors).
  - `try_copy_file(&self, src, dest) -> Result<Option<u64>, FsError>`: optional intra-FS fast single-file copy (e.g. `std::fs::copy` on `LocalFs` for files up to 64 MiB). Defaults to `Ok(None)` (streaming copy).
  - `set_permissions(&self, path, mode)` / `set_readonly(&self, path, readonly)`: mutate Unix permission bits or cross-platform read-only flags (used by Properties and copy mode preservation).
  - `get_mode(&self, path) -> Option<u32>` / `stat_owner(&self, path) -> Option<(String, String)>`: read Unix mode bits and lazy `(user, group)` display names (called only in Properties, never during directory listing).
  - `canonicalize(&self, path) -> Option<PathBuf>`: resolves symlinks/relative paths for intra-FS self-descendant safety checks.
  - `local_path(&self, path) -> Option<PathBuf>`: returns `Some(path)` only for host-backed filesystems (`LocalFs`). Guards OS per-path icon extraction, XDG `special_dirs` matching, external app/terminal launching (`Enter`/`F4`/`F9`/`Open with...`), and outbound `file://` drag-and-drop.
  - `path_separator(&self) -> &'static str` and `breadcrumbs(&self, path) -> Vec<(String, PathBuf)>`: backend-defined path display separator and breadcrumb splitting.
  - `detect_mime(&self, path, raw_name, is_dir, is_executable) -> Option<String>`: defaults to zero-I/O filename/extension lookup; overridden by `LocalFs` and `MockFs` for 512-byte magic sniffing.
  - `watch_directory(&self, path, on_event) -> Result<Option<Box<dyn DirWatcher>>, String>`: optional non-recursive directory watcher. `LocalFs` uses `notify` (`inotify` on Linux, `ReadDirectoryChangesW` on Windows, `FSEvents` on macOS) ignoring read-only `Access` events; `MockFs` fires in-memory events on mutations for hermetic tests.
  - `stat_entry(&self, path) -> Result<FileEntry, FsError>`: builds a metadata entry for conflict prompts. The default implementation supplies basic name, kind, and size information; `LocalFs`, `MockFs`, and `SafeElevatedFs` provide richer backend-specific metadata.

> [!WARNING]
> **Never assume `FileEntry::path` or `panel.cwd` is a local OS path.**
> - Always route filesystem access, MIME detection, and path formatting through the `FileSystem` trait (`fs.detect_mime(...)`, `fs.path_separator()`, `fs.breadcrumbs(...)`) — never call `std::fs::*` or rely on `std::path::MAIN_SEPARATOR` directly outside `LocalFs`.
> - Guard any host-OS operation (external launchers, terminal cwd, Windows/macOS shell icon APIs, XDG `special_dirs`, outbound `file://` DnD) behind `fs.local_path(&path)`.
> - Compare paths for identity, self-descendant, or same-parent checks (e.g. drag-and-drop validation, copy/move guards) **only** when `Arc::ptr_eq(&src_fs, &dst_fs)`.

`MockFs` in `crates/sought-fs/src/mock.rs` demonstrates implementing `FileSystem` in memory for deterministic unit and E2E tests.

### Asynchronous File Operations (`crates/sought-fs/src/ops.rs`)

`start_copy`, `start_move`, and `start_delete_interactive` (along with the `*_interactive` copy/move variants) share a common background worker lifecycle (`spawn_op_with_runner`) and return a lightweight, cloneable `FileOperation` handle immediately so the UI never blocks.

Key design guarantees:
1. **Intra-FS vs. Inter-FS detection**: Compares `Arc::ptr_eq(&src_fs, &dst_fs)`.
   - When moving within the same `FileSystem` instance, `ops` attempts `try_rename_noreplace` first (preserving any newly arrived destination). If it returns `Ok(false)` (e.g. cross-device move), it falls back transparently to staged copy + source removal.
   - Files are written via `begin_staged_write` / `StagedWrite::commit` (using `StagedWrite::try_copy_from` for intra-FS files up to 64 MiB when available, otherwise streaming in **1 MiB chunks** with atomic byte-progress updates).
2. **Best-effort pre-scan & live progress**: Before streaming, `ops` walks source trees to estimate `files_total` and `bytes_total`, ignoring `PermissionDenied` errors during pre-scan so unreadable subtrees are deferred to the transfer phase for interactive elevation/skip handling. Items handled by a successful intra-FS `try_rename` are counted as completed moves rather than scanned for bytes. `FileOperation::progress()` returns a snapshot (`FileOpProgress`) with `current_item`, `files_done`, `files_total`, `bytes_done`, `bytes_total`, `conflict`, `permission_prompt`, and `FileOpState`.
3. **Safety, staged overwrites, and interactive prompts**:
   - The non-interactive `start_copy` / `start_move` functions return a failed operation if a destination exists; they do not silently overwrite it.
   - The UI uses `start_copy_interactive`, `start_move_interactive`, and `start_delete_interactive`, which pause on collisions (`FileConflict`) and permission failures (`PermissionPrompt` with `ElevateSingle`, `ElevateAllForOp`, `Skip`, `Cancel` resolved via `resolve_permission_for(prompt_id, ...)`). Interactive directory-vs-directory merges continue recursively when possible so nested conflicts are reported individually.
   - **Staged overwrites**: Overwriting an existing file stages via `begin_staged_write` (inside a private sibling staging directory on `LocalFs`) and validates the expected destination revision before `StagedWrite::commit` publishes it, preserving the original destination on permission denial, write error, skip, or cancel.
   - **Self-descendant guard**: For intra-FS directory operations, canonicalized source and destination paths are checked so a directory cannot be copied or moved into itself or one of its descendants.
4. **Cancellation**: Calling `FileOperation::cancel()` sets an `Arc<AtomicBool>` checked between files, during directory traversal, on every 1 MiB chunk, and immediately wakes any paused conflict or permission prompt. For streaming move and copy work, a partially written or staged destination file is removed when cancellation is observed; source files and overwritten destinations are preserved. The state transitions to `FileOpState::Cancelled`.

---

## 3. External Application & Terminal Launcher (`crates/sought-ui/src/launcher.rs`)

Spawned `Command` tools are detached with `stdin`/`stdout`/`stderr` redirected to `Stdio::null()` so child processes do not block or pollute `sought`. OS-default actions delegated to `open::that_detached` use that crate's platform-specific launch behavior.

| Function | Trigger | Resolution Order |
| --- | --- | --- |
| `view_file` | `Enter` | Cross-platform OS default via `open::that_detached` (`xdg-open` on Linux, `open` on macOS, ShellExecute on Windows). |
| `open_with` | Context menu → `Open with...` | Splits the user command string on whitespace, creates `Command::new(program)`, adds the remaining arguments, appends the target path, and redirects the process streams. |
| `edit_file` | `F4`, `Shift+F4` | `$VISUAL` → `$EDITOR` → platform fallback (`kate` → `kwrite` → `open::that_detached` on Linux; `notepad` on Windows; `open -t` on macOS). |
| `open_terminal` | `F9` | Linux: `$TERMINAL` → `konsole` → `x-terminal-emulator` → `alacritty` → `kitty` → `wezterm` → `gnome-terminal` → `xterm`, with `cwd` set as the terminal's working directory. Windows: `wt -d <cwd>` → `cmd /C start cmd`. macOS: `open -a Terminal <cwd>`; other platforms return unsupported. |

**TUI editor wrapping**: If `$VISUAL` or `$EDITOR` resolves to a terminal-based editor (`vi`, `vim`, `nvim`, `nano`, `hx`, `helix`, `micro`, `emacs`, `joe`, `ne`), `edit_file` automatically launches it inside a terminal emulator so it opens visibly rather than silently exiting: `<terminal> -e <editor> <path>` on Linux, `wt -- <editor> <path>` (falling back to `cmd /C start "" <editor> <path>`) on Windows, and `osascript` targeting `Terminal` with POSIX/AppleScript-escaped arguments on macOS.

---

## 4. Multi-Window `iced::daemon` Architecture (`crates/sought-ui`)

`crates/sought-ui/src/main.rs` uses `iced::daemon` rather than single-window `iced::application` so secondary dialogs and utilities open as real, native OS windows managed by the window manager:

- **`main_window: window::Id`**: Opened maximized on startup.
- **`about_window: Option<window::Id>`**: Singleton About window (`Help → About`).
- **`command_help_window: Option<window::Id>`**: Singleton Command Line Help popup (`help` built-in command).
- **`options_window: Option<window::Id>`**: Singleton Options window (`Configuration → Options`).
- **`properties_window: Option<(window::Id, FileEntry)>`**: Entry metadata, owner/group, and interactive permissions editor window (context menu → `Properties`).
- **`dialog: Option<(window::Id, Dialog)>`**: Active prompt/confirmation window (`CreateDir`, `CreateFile`, `CreateFromClipboard`, `Copy`, `Move`, `Rename`, `CopyToName`, `OpenWith`, `Delete`, `LockedTabNotice`, `ElevationConfirm`).
- **`active_op: Option<ActiveOp>`**: Live progress window (`440 × 160`) with a **Cancel** button; a collision transitions it to a `620 × 290` conflict window and a permission failure transitions it to a `620 × 260` **Permission denied** window by opening the new window and closing the previous one. Closing the window requests cancellation of the background operation and invalidates any pending elevation requests for that op.

`Sought::title(window)`, `Sought::view(window)`, and `Message::WindowClosed(id)` dispatch by `window::Id`. Closing `main_window` exits the daemon (`iced::exit()`); closing any secondary window cleans up only its own state.

### Background Tasks & UI Responsiveness

`crates/sought-ui/src/app/` splits state and handlers across focused modules (`mod.rs`, `state.rs`, `command.rs`, `directory.rs`, `navigation.rs`, `tasks.rs`, `dialogs.rs`, `elevation.rs`, `panel.rs`, `keyboard.rs`, `pointer.rs`, `dnd.rs`, `clipboard.rs`, `drives.rs`, `preview.rs`, `watch.rs`, `message.rs`, `view.rs`). Related state is grouped onto dedicated structs on `Sought` (`windows: WindowState`, `elevation: ElevationState`, `dnd: DndState`, `clipboard: ClipboardState`, `drives: DriveState`, `preview: PreviewState`, `menus: MenuState`, `watch: WatchState`, `pointer: PointerState`, `appearance: Appearance`, and `CoalescedWriter<S>`) with public accessors placed directly on those structs (e.g. `sought.windows.options_window()`, `sought.menus.open_menu()`, `sought.dnd.active_drag()`). Future features should extend the matching struct — or introduce a new cohesive struct — instead of adding flat fields directly to `struct Sought`. All blocking work — directory reads, two-phase MIME sniffing and OS icon resolution, file creation/deletion/renaming, config/session persistence, command execution, and external process launching — is dispatched off the UI thread via `spawn_blocking` (bounded worker pool) / `spawn_blocking_stream` (dedicated thread) in `app/tasks.rs` with generation and cancellation guards. Panel file lists are also virtualized in `ui/panel.rs` so only visible rows are built per frame. See [Async Operations & UI Threading](async-operations.md) for the full design and MVU / UI-threading guidelines.

### Quick Search & Quick Filter (`sought-fs::filter`, `app/panel.rs`, `ui/panel.rs`)

A single bar docked below the active panel's file list supports both **Quick Search** (Total Commander style, default: keeps all entries visible, dims non-matches, jumps the cursor to matching entries, and constrains `Up`/`Down`, `PageUp`/`PageDown`, `Home`/`End`, and `Ctrl+Up`/`Ctrl+Down` to matching entries) and **Quick Filter** (hides non-matching entries).

- **Shortcuts & Menu**: `Ctrl+S` (`⌘S` on macOS) opens the bar using `[file_browsing].quick_filter_hide_non_matching` (`false` by default) and toggles between Search and Filter while already open (persisting the updated boolean to `config.toml`). `Ctrl+Shift+S` (`⌘⇧S`) opens the opposite mode ephemerally without overwriting config. `/` opens the bar in the configured default mode when the panel is focused. Both actions are also available under **Mark → Quick Search / Quick Filter** with dynamic shortcut labels.
- **Matching**: Every wildcard pattern has an implicit trailing `*` (`do` matches `Downloads`, `a?c` matches `abcd.txt`, `*test` matches `a_test_b`, with `*` = 0+ chars and `?` = any 1 char). Toggling `.*` switches to unanchored `regex` matching (where `$` can anchor to the end); invalid in-progress regexes keep the last valid results and highlight the input border with an error tooltip without losing focus.
- **Inline Toggles**: `[Search]`/`[Filter]` persists to `quick_filter_hide_non_matching`; `[.*]` (regex) and `[aa]`/`[Aa]`/`[AA]` (3-state `Insensitive` / `Smart` / `Sensitive` case sensitivity) are ephemeral per bar session and reset to `config.toml` defaults when closed (`Escape` or `×`).

### Command Line & Built-ins (`crates/sought-console`, `app/command.rs`)

Press `>` to focus the command line (`Escape` returns focus to the active panel; `Up`/`Down` navigate persistent history stored in `session.toml`, capped at 200 deduplicated entries). Direct typing of an ASCII letter in an active panel is controlled by `[file_browsing].direct_typing_action` (`"none"`, `"command_prompt"`, or `"quick_search_filter"`; quick filtering always takes priority when active). The inline output strip automatically clears when changing directories or starting a file operation.

- **Built-ins**: `cd [path | ~ | -]` (works on non-local `FileSystem` backends too), `pwd`, `export [KEY=VALUE]`, `unset KEY`, `refresh` / `reload`, `history`, `clear` / `cls`, `help` (opens `command_help_window`), and `exit` / `quit`.
- **External commands**: Guarded by `fs.local_path(&cwd)` and executed off the UI thread via `Launcher::run_command` (default inline output strip above the bar, auto-reloading matching panels) or `Launcher::run_command_in_terminal` (external terminal kept open after exit), controlled by `[command_line].execution_mode`.

### Event Subscriptions & Idle Overhead

`Sought::subscription()` avoids unnecessary background timers when idle:
- `time::every(50ms)` (`PollActiveOp`) is subscribed **only** while `active_op` is running and neither `conflict` nor `permission_prompt` is active (paused while waiting on user input).
- `time::every(1s)` (`ElevationStatusTick`) is subscribed **only** while `elevation.is_active()` to refresh the toolbar countdown and detect helper expiry off the UI thread.
- Left-drag release/cursor-leave listeners are subscribed while an in-app drag candidate or active drag exists.
- `time::every(50ms)` (`DragTabHoverTick`) is subscribed while an active drag is hovering a tab.
- `time::every(33ms)` (`RightHoldTick`) and right-button release/unfocus listeners are subscribed while `right_drag.is_some()`; the hold tick itself is subscribed only until movement is detected.
- Column resize cursor-movement, left-release, and unfocus listeners are subscribed **only** while `col_resize.is_some()`.

### Keyboard Shortcuts & Modifier Matching

> [!WARNING]
> **Always match the full modifier state in `Sought::handle_key`** (`crates/sought-ui/src/app/keyboard.rs`).
>
> Checking only positive modifiers (e.g. `modifiers.control()` without excluding `alt`, `shift`, and `logo`) or matching `Key::Named(...)` without checking `modifiers.is_empty()` causes subtle shortcut collisions:
> - Broad `Ctrl+<key>` checks can intercept `Ctrl+Alt+<letter>` quick-filter triggers or `Ctrl+Shift+<key>` variants.
> - Unchecked `match key` arms (such as `Tab`, `F4`, `Home`, `End`, `Enter`) will fire on OS/WM chords like `Alt+Tab`, `Alt+F4`, or text-selection chords like `Shift+Home`.
>
> Prefer exact modifier equality (e.g. `modifiers == primary_modifier()`, `modifiers == (primary_modifier() | Modifiers::SHIFT)`, `modifiers.is_empty()`) or an explicit helper for every new keybinding (`primary_modifier()` returns `Modifiers::COMMAND` on macOS and `Modifiers::CTRL` elsewhere), and explicitly allow `Shift` only where intended (such as case-sensitive quick filter triggers).

Function-key bindings in the main file browser (`modifiers.is_empty()` unless noted):

| Key | Action |
| --- | --- |
| `F2` / `Shift+F6` | Rename current entry (`Dialog::Rename`) |
| `F3` | Open standalone file preview |
| `F4` / `Shift+F4` | Edit file in external editor / Create new file |
| `F5` / `Shift+F5` | Copy to opposite panel / Copy to name in current directory |
| `F6` | Move to opposite panel |
| `F7` | Create directory (`Dialog::CreateDir`) |
| `F8` / `Delete` | Delete marked or current entries (`Dialog::Delete`) |
| `F9` | Open terminal in active panel `cwd` (local filesystems only) |

### Provider metadata and request context

- **Streams** use `open_read`. Mutation methods default to unsupported so read-only providers and restricted wrappers can omit them.
- **Typed metadata** uses `lookup_metadata(path, context)`. `Ok(None)` means confirmed absence, including neither a regular entry nor a dangling link at that path. Denial, disconnection and unsupported lookup have distinct error kinds. Existing providers may keep using the legacy methods until they implement lookup. A wrapper explicitly chooses which operations it forwards.
- **Lookup results** carry typed entry flags, size hints, optional identity and revision, timestamp precision, and access hints. A revision hint alone cannot guard a write. Preview reads use exact sizes when available and confirm EOF by reading when the length is unknown. A local path still may involve expensive I/O.
- **Request context** shares cancellation, progress reporting and optional work limits across cloned contexts. Charge work before starting it and check cancellation between blocking steps. Providers run off the UI thread. The private transfer `ops::OpContext` continues to manage interactive conflicts.

### Provider Registry and Live Mounts

`MountRegistry` in `sought-fs` owns the ordinary local namespace and registered `VfsProvider`s. Providers can discover root locators or open a namespace from one backing entry and optional sibling volumes. An explicit layer pipeline can apply byte transforms before its final namespace. Providers receive a stream interface with optional bounded ranges. A probe sees the source name and shared samples on demand, with byte and read budgets. A sequential-only source can answer a prefix probe and report that an offset probe needs more data. Until the byte-source capability is available, this adapter uses the provider's `open_read_seek`. Providers must leave that optional method absent if they would implement seeking through sequential discard. Directory listing has no probing side effects.

A live `Location` carries a mount and a provider path. `EntryRef` adds an entry ID and revision. `SavedLocation::resolve_live` looks up providers, decodes path components and checks any saved backing identity. Each resolution uses ordinary access. The existing panel startup keeps its unavailable-tab behavior until a UI flow explicitly resolves and binds live mounts on a worker.

Providers with custom path encodings supply both path resolution and parent/name splitting. Layer probing and sibling lookups use the backing namespace's path rules. Reads that encounter cancellation or grant expiry preserve those typed outcomes across the stream boundary.

Live mounts pin backing mounts. The graph only references previously opened mounts. The registry rejects repeated sibling references and reentrant opens that would wait on another reservation, caps pipeline depth and checks all backing revisions before reuse. A change to any volume makes the existing mount stale. Mount reuse is keyed by provider, root locator, options, snapshot, backing entries and revisions, principal and access grant. The reservation coordinates concurrent opens for the same key. Provider callbacks and file I/O run outside the registry and reservation locks, and weak references let indexes go when the last consumer drops a mount. A provider returning a namespace must preserve access isolation in its handles and any private caches.

An approval token partitions live access scopes and invalidates dependent mount validations and retained backing reads when it is revoked, expires or is dropped. A layered open supplies its scope explicitly and it must match the backing namespace. The token carries no authority to open host files. The permission authorizer and its scoped operation boundary are documented in [Permissions & Privilege Elevation](permissions-and-elevation.md). Existing ordinary `FileSystem` consumers cannot acquire approved handles through this registry.

The local panel roots and host imports share one injected `FileSystem` instance. Existing same-namespace path checks still use `Arc::ptr_eq`. Future transfer compatibility can cover different mounts without making their paths comparable. Root discovery and opening may block and belong on workers. This registry has no codec, remote transport or plugin ABI.
