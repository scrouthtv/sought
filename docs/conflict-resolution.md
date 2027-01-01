# Conflict Resolution & Dialog

This document describes how `sought` detects and resolves destination collisions during copy and move operations, as well as the design of the interactive **File conflict** dialog.

![File conflict dialog (dark mode)](screenshots/conflict-dark.png)

![File conflict dialog (light mode)](screenshots/conflict-light.png)

---

## 1. Architecture Overview

Conflict handling is split cleanly between the headless filesystem crate (`sought-fs`) and the GUI (`sought-ui`):

| File | Responsibility |
| --- | --- |
| `crates/sought-fs/src/lib.rs` | Defines `FileSystem::stat_entry(&self, path)` to fetch preview metadata for colliding entries. |
| `crates/sought-fs/src/local.rs` | `LocalFs::stat_entry` using `symlink_metadata`/`metadata`. |
| `crates/sought-fs/src/mock.rs` | `MockFs::stat_entry` using in-memory `MockState` for deterministic tests and screenshots. |
| `crates/sought-fs/src/ops.rs` | Defines `ConflictResolution`, `FileConflict`, `auto_rename_path`, `start_copy_interactive`, `start_move_interactive`, and the `Condvar`-based pause/resume protocol. |
| `crates/sought-ui/src/ui/chrome.rs` | Renders `view_conflict_window` with side-by-side entry cards and action buttons. |
| `crates/sought-ui/src/theme.rs` | Defines `dialog_button_style` so action buttons render with a visible background and border. |
| `crates/sought-ui/src/app.rs` | Starts interactive ops, polls `FileOpProgress::conflict`, warms preview icons, manages the `560×290` conflict window, and dispatches `Message::ResolveConflict`. |

### Interactive vs. Non-Interactive Operations

`sought-fs::ops` exposes two pairs of entry points:

- **`start_copy` / `start_move`** (non-interactive): fail immediately with `"Destination already exists: ..."` on collision. Useful for library callers and tests that call `op.wait()` directly without a UI resolver loop.
- **`start_copy_interactive` / `start_move_interactive`** (used by `sought-ui`): pause the background worker thread on collision, publish `FileConflict` in `FileOpProgress::conflict`, and wait for the UI to call `FileOperation::resolve_conflict(...)` or `FileOperation::cancel()`.

---

## 2. Worker ↔ UI Synchronization Protocol

```mermaid
sequenceDiagram
    participant UI as UI Thread (Sought)
    participant Worker as Worker Thread (ops.rs)

    UI->>Worker: start_copy_interactive / start_move_interactive
    Note over UI: Opens 440×160 progress window<br/>Polls PollActiveOp every 50ms
    Worker->>Worker: Detects dst_fs.exists(&dest)
    Worker->>Worker: Calls stat_entry() on src & dst
    Worker-->>Worker: Stores FileConflict in progress.conflict<br/>Blocks on Condvar
    UI->>Worker: PollActiveOp sees conflict: Some(...)
    Note over UI: Warms icon cache for src & dst<br/>Reopens window at 560×290 ("File conflict")
    UI->>Worker: ResolveConflict(res) -> op.resolve_conflict(res)
    Note over UI: Reopens window at 440×160 ("Copying..."/"Moving...")
    Note over Worker: Wakes from Condvar and applies resolution
```

- **Cancellation safety**: Calling `FileOperation::cancel()` (e.g. pressing `Escape`, clicking **Cancel**, or closing the window) sets the `AtomicBool` cancelled flag and calls `cvar.notify_all()` so a worker blocked on a conflict prompt wakes up immediately and exits cleanly as `FileOpState::Cancelled`.
- **Policy memory**: `OverwriteAll` and `SkipAll` store `Overwrite` / `Skip` in `OpContext::policy` for the remainder of the current operation so subsequent conflicts are resolved automatically without re-prompting.

---

## 3. Resolution Actions

| Action | `ConflictResolution` | Effect |
| --- | --- | --- |
| **Overwrite** | `Overwrite` | Removes the existing destination entry (`remove_file` / `remove_dir_all`) and writes/renames the incoming entry in its place. |
| **Overwrite Older** | `OverwriteOlder` | Replaces the existing destination entry only if its modification time is strictly older than the incoming entry; otherwise skips it. |
| **Overwrite All** | `OverwriteAll` | Applies **Overwrite** to the current conflict and all remaining conflicts in this operation. |
| **Skip** | `Skip` | Leaves the existing destination untouched and skips the incoming item (on move, the source file is preserved). |
| **Skip All** | `SkipAll` | Applies **Skip** to the current conflict and all remaining conflicts in this operation. |
| **Auto-Rename** | `AutoRename` | Computes a free destination name via `auto_rename_path` and copies/moves the incoming item under that name while keeping the existing file intact. |
| **Cancel** | `Cancel` | Aborts the entire operation immediately (also triggered by `Escape` or closing the dialog window). |

### Directories & Moves

- **Folder-into-folder merging**: In interactive mode, when both source and destination are directories, `sought` merges them recursively instead of replacing the entire destination folder, so each conflicting child file goes through conflict resolution individually.
- **Preserving skipped sources on move**: `copy_dir_recursive` tracks a `skipped_any` flag. If any file inside a moved folder is skipped, `src_fs.remove_dir_all(&src)` is not called so skipped source files are never deleted.
- **File ↔ folder mismatch**: If a file collides with a directory (or vice versa), the conflict dialog is shown as usual and **Overwrite** removes the existing entry before creating the new one.

---

## 4. Auto-Rename Numbering Rules

`auto_rename_path(dst_fs, dest, is_dir)` uses `split_name_ext` and increments a trailing ` (N)` suffix on the stem until a non-existing path is found:

| Existing Name | Resulting Name |
| --- | --- |
| `report.txt` | `report (1).txt` |
| `report (1).txt` | `report (2).txt` |
| `report.txt` (when `report (1).txt` also exists) | `report (2).txt` |
| `README` (no extension) | `README (1)` |
| `my.folder` (directory) | `my.folder (1)` |

Only a space followed by digits in parentheses (`" (N)"`) at the end of the stem is incremented, so unrelated parenthesized names such as `draft(v2).txt` become `draft(v2) (1).txt`.

---

## 5. The Conflict Dialog UI

- **Side-by-side comparison**: `view_conflict_window` displays two cards—**Existing file** (`conflict.dst`) and **File to add** (`conflict.src`)—each showing:
  - Preview icon (`icons.icon_for(entry, false).view(28.0)`, resolved asynchronously via `IconResolver` when the conflict appears)
  - Full filename (`entry.display_file_name()`)
  - Date modified (`entry.date_text`, or `"Unknown date"` if unavailable)
  - File size (`entry.size_text`, or `"-"` if unavailable)
- **Window sizing across WMs**: Because some window managers (such as KWin on Wayland) ignore `window::resize` on fixed-size (`resizable: false`) windows, `Sought` opens a fresh window at the target size whenever transitioning between progress (`440×160`) and conflict (`620×290`) and closes the previous one. Since `self.active_op` already holds the new `window::Id` before `window::close(old_id)` finishes, the resulting `Message::WindowClosed(old_id)` does not cancel the operation.
- **Button styling & keyboard selection**: **Overwrite** is pre-selected when the dialog opens (`dialog_primary_button_style(palette)`), while the other six options use `dialog_button_style(palette)` (visible `button_bg` fill and 1 px `border`, accent highlight on hover/press). Pressing `Tab` / `Shift+Tab` or the arrow keys (`Left`/`Right`/`Up`/`Down`) moves the selection across the two button rows (**Overwrite → Overwrite Older → Overwrite All → Auto-Rename → Skip → Skip All → Cancel**), and `Enter` activates the selected option. Direct single-letter shortcuts are underlined on the buttons: `w` (**Overwrite**), `o` (**Overwrite Older**), `r` (**Auto-Rename**), `s` (**Skip**), and `a` (**Skip All**). `Escape` cancels.

---

## 6. Testing & Screenshots

- **Unit tests** (`crates/sought-fs/src/ops.rs`):
  - `auto_rename_increments_and_skips_existing`
  - `interactive_copy_overwrite_skip_autorename_and_cancel`
- **E2E test** (`crates/sought-ui/tests/e2e/file_ops.rs`):
  - `file_operations_create_copy_move_delete_and_collision_guard` triggers a copy collision, asserts the conflict dialog opens and renders headlessly, clicks **Auto-Rename**, and verifies both `notes.txt` and `notes (1).txt` exist.
- **Automated screenshots** (`crates/sought-ui/examples/screenshots.rs`):
  - `capture_conflict_dialog` generates `docs/screenshots/conflict-dark.png` and `docs/screenshots/conflict-light.png` via:
    ```bash
    cargo run -p sought-ui --example screenshots --features papirus-icons --quiet
    ```

### Source cleanup when a move falls back to copying

The transfer verifies the source tree before copying and checks recorded identities and revisions before cleanup. An incomplete listing, skipped item, cancellation or unverifiable source retains the affected tree. Directories are removed from the leaves upward using an empty-only operation, so a newly arrived child survives. A skipped conflict reports retained sources separately from I/O and verification errors. Streaming moves skip symbolic links instead of copying their targets and then attempting cleanup. A successful native rename keeps its existing behavior. Explicit Delete still has its own recursive semantics.
