# Context Menu

This document explains how the right-click context menu works in `sought` and how to add new context menu options.

---

## 1. Architecture Overview

The context menu spans three files in `crates/sought-ui`:

| File | Responsibility |
| --- | --- |
| `src/ui/panel.rs` | Captures right-click press/release and hover events on each file row (`RowRightClicked`, `RightDragEnded`, `RowHovered`). |
| `src/app/pointer.rs` | Manages the configurable right-click hold timer (`RightDragState`, defaulting to 400 ms) or instant right-click mode, stores `ContextMenuState`, handles `Message::Context*` actions (routed via `src/app/mod.rs`), and dismisses the menu on `Escape` (`src/app/keyboard.rs`) or outside click. |
| `src/ui/context_menu.rs` | Renders the hold progress indicator (`view_hold_indicator`), the floating menu & submenus (`view_context_menu`), and the Properties window (`view_properties_window`). |

### How the Menu Is Triggered

Right-click behavior is configurable via `[file_browsing].right_click_mode` (`"hold_for_menu"` | `"instant_menu"`) and `[file_browsing].right_click_hold_ms` (default `400`, clamped to `150..=2000`):

- **Hold for menu (`right_click_mode = "hold_for_menu"`, default — commander-style)**:
  1. Pressing right-click on a row emits `Message::RowRightClicked(side, idx)`, which immediately toggles marking on that row and initializes `Sought::pointer.right_drag: Option<RightDragState>` with `moved: false`.
  2. While `right_drag.is_some()` and `!drag.moved`, `Sought::subscription()` ticks every `33ms` (`Message::RightHoldTick`), updating `hold_progress` (`0.0..=1.0`) against `right_click_hold_ms` and rendering `view_hold_indicator` beside the cursor.
  3. If the cursor enters a different row before the hold delay elapses (`Message::RowHovered`), `drag.moved` becomes `true`, the hold timer stops, and right-drag range marking takes over.
  4. Once `hold_progress >= 1.0`, `RightHoldTick` reverts the initial mark toggle on the target row, clears `right_drag`, and opens `ContextMenuState`.
- **Instant context menu (`right_click_mode = "instant_menu"`)**:
  - Pressing right-click focuses the row and starts a `RightDragState` with `instant_menu: true` without toggling selection or running the hold timer.
  - Releasing on the same row without moving (`!drag.moved`) opens `ContextMenuState` immediately without marking the row.
  - Dragging onto a different row before releasing (`Message::RowHovered`) cancels the context menu and range-marks the dragged rows just like hold mode.

### State Model

```rust
pub struct ContextMenuState {
    pub side: Side,
    pub position: Point,
    pub target_entry: Option<FileEntry>,
    pub open_submenu: Option<ContextSubmenu>,
    pub open_with: Option<OpenWithMenuState>,
}
```

- `side`: Panel (`Left` or `Right`) where the menu was opened.
- `position`: Cursor coordinates (`Sought::last_cursor_pos`), clamped to the window bounds when rendering.
- `target_entry`: Cloned `FileEntry` under the cursor, used to enable/disable or conditionally show entry-specific options (for example, folder-only actions check `entry.kind.is_dir_like()`).
- `open_submenu`: Tracks whether the nested `New ▸` or `Open with ▸` submenu is currently open.
- `open_with`: `Some` only when `target_entry` is a local non-directory file (`fs.local_path(&entry.path).is_some()`). Eagerly kicks off a background `spawn_blocking` task via `AppRegistry::apps_for_file` + `IconResolver::resolve_app_icons` as soon as the context menu opens.

### Overlay & Dismissal

In `Sought::view()`, when `self.context_menu` is `Some`, `view_context_menu` is placed on top of the main layout using `iced::widget::stack!`. The menu is wrapped in a full-window `mouse_area` whose `.on_press(Message::CloseContextMenu)` dismisses the menu when clicking anywhere outside it. Pressing `Escape` also clears `self.context_menu` in `Sought::handle_key()`.

---

## 2. Current Menu Options

| Option | Visibility / Enabled Condition | Message | Behavior |
| --- | --- | --- | --- |
| **Open in new tab** | Shown only when `target_entry` is a directory (`kind.is_dir_like()`) | `ContextOpenInNewTab` | Opens the target directory in a new tab in the same panel (inserted right after the active tab and focused). |
| **Open with ▸** | Shown only for local files (hidden for directories, `..`, and non-local backends) | `ContextOpenWithApp` / `ContextOpenWith` | Hovering or clicking opens a second-level submenu listing recommended OS apps (with 16 px native icons and `(default)` badge) plus **More options...** to open the searchable `Dialog::OpenWith` window. On Linux/macOS (`DefaultAppSupport::Direct`), holding **Shift** switches the label to **Always open with ▸**, setting the chosen app as OS default before launching (or pre-checking the checkbox when opening **More options...**). See [Open With & OS Default Applications](open-with.md). |
| **Copy** | Enabled when `target_entry.is_some()` | `ContextCopy` | Copies marked items (or focused entry) to the clipboard (`Ctrl/Cmd+C`). |
| **Cut** | Enabled when `target_entry.is_some()` | `ContextCut` | Cuts marked items (or focused entry) and dims them in matching `FileSystem` panels (`Ctrl/Cmd+X`). |
| **Copy Path** | Enabled when `target_entry.is_some()` | `ContextCopyPaths` | Copies path string(s) as newline-separated plain text (`Ctrl/Cmd+Shift+C`). Works on non-local backends. |
| **Paste** | Always enabled | `ContextPaste` | Pastes files (auto-renaming same-dir copies; using the interactive conflict dialog for other collisions) or opens `Dialog::CreateFromClipboard` for image/text/HTML data (`Ctrl/Cmd+V`). |
| **Delete** | Enabled when `target_entry.is_some()` | `ContextDelete` | Opens `Dialog::Delete` for all marked items in `menu.side` (or `target_entry` if nothing is marked). |
| **Properties** | Enabled when `target_entry.is_some()` | `ContextProperties` | Opens the native Properties window displaying type, path, size, modified date, attributes, and MIME type (triggering an async single-file `fs.detect_mime` lookup if `mime_type` is not yet populated). |
| **New ▸ Folder...** | Always available | `ContextNewFolder` | Opens `Dialog::CreateDir` in `menu.side`. |
| **New ▸ File...** | Always available | `ContextNewFile` | Opens `Dialog::CreateFile` in `menu.side`. |
| **New ▸ From Clipboard...** | Always available | `ContextNewFromClipboard` | Opens `Dialog::CreateFromClipboard` to save image/text/HTML clipboard data as a new file. |

---

## 3. How to Add a New Context Menu Option

Follow these three steps to add a new option (for example, `"Copy path"`):

### Step 1: Add a `Message` variant in `crates/sought-ui/src/app/message.rs`

```rust
pub enum Message {
    // ...
    ContextCopyPath,
}
```

### Step 2: Render the item in `crates/sought-ui/src/ui/context_menu.rs`

Use the `context_item` helper inside `view_context_menu`:

```rust
let copy_path_btn = context_item("Copy path", palette, Message::ContextCopyPath);
```

- **Always-visible, conditionally disabled**: render a muted `text(...)` container when `target_entry` is `None` (matching `Open with...`, `Delete`, `Properties`).
- **Type-specific (e.g. folders or files only)**: conditionally push the item into the menu `column!` based on `menu.target_entry.as_ref().is_some_and(|e| ...)` (matching `Open in new tab`).
- If adding items above `New ▸`, update `submenu_top` and `menu_height_estimate` in `view_context_menu` so the `New ▸` submenu stays aligned and within window bounds.

### Step 3: Handle the message in `Sought::update` (`crates/sought-ui/src/app/mod.rs`)

Take ownership of `self.context_menu` via `.take()` so the menu closes immediately, then act on `menu.side` and `menu.target_entry`:

```rust
Message::ContextCopyPath => {
    let Some(menu) = self.context_menu.take() else {
        return Task::none();
    };
    if let Some(entry) = menu.target_entry {
        // Perform action using entry.path and menu.side
    }
    Task::none()
}
```
