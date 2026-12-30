# Drag and Drop

`sought` supports both **in-app drag-and-drop** (moving/copying files and folders between folders, `..`, tabs, and panels) and **cross-application drag-and-drop** (dragging files out of `sought` to browsers/editors/file managers, and dropping files from external apps into `sought`).

Because `iced` 0.14 (`winit` 0.30.13) does not provide outbound drag-and-drop on any platform—and does not implement inbound drag-and-drop on Linux Wayland—`sought` uses a two-layer architecture:

1. **In-app drag layer (`app/dnd.rs`, `ui/panel.rs`, `ui/context_menu.rs`, `theme.rs`)** — Manages drag lifecycle, hit targets, hover-to-focus tabs, floating `Copy` / `Move` badge, modifier tracking, and background file operations via `sought-fs`.
2. **Platform bridge layer (`crates/sought-ui/src/dnd/`)** — Implements native OS drag-and-drop protocols behind the `DndPlatform` trait without blocking the UI thread for file I/O or protocol loops.

---

## Architecture Overview

```mermaid
flowchart TD
    subgraph UI["sought-ui (iced 0.14)"]
        Press["RowLeftPressed(side, idx)"] -->|"move >= 6 px"| Active["ActiveDrag (native-first for local paths)"]
        Active -->|"immediately starts OS drag + measures DropZones"| Native["start_native_outbound_drag()"]
        Active -->|"non-local FS / noop backend"| InApp["In-app mouse_area drag"]
        ExtEvent["ExternalInboundEvent (Hovered / Motion / ActionChanged / Left / Dropped)"] -->|"native self-drag"| SelfRoute["Hit-test DropZones -> folder / tab / panel + floating badge"]
        ExtEvent -->|"external app drag"| ExtHover["ExternalHoverState -> DropZones hit-test + badge"]
        SelfRoute -->|"Dropped inside sought"| InAppDrop["start_file_op_between(src_fs, dst_fs, Copy/Move)"]
        ExtHover -->|"Dropped"| ExtDrop["start_file_op_between(LocalFs, dst_fs, Copy/Move)"]
    end

    subgraph Platform["crates/sought-ui/src/dnd/"]
        Native --> Wayland["wayland.rs: wl_data_device.start_drag"]
        Native --> X11["x11.rs: x11rb XDnD v5 source + self-window coords"]
        Native --> Win["windows.rs: OLE DoDragDrop + COM IDropTarget"]
        Native --> Mac["macos.rs: NSView beginDraggingSessionWithItems"]
        WaylandIn["wayland.rs: wl_data_device enter/motion/action/drop"] --> ExtEvent
        X11In["x11.rs: self-window MotionNotify/ButtonRelease"] --> ExtEvent
        WinIn["windows.rs: COM IDropTarget (logical x, y)"] --> ExtEvent
        WinitIn["X11 / macOS external: iced::window::Event"] --> ExtEvent
    end
```

---

## File Map

| File | Responsibility |
| --- | --- |
| `crates/sought-ui/src/dnd/mod.rs` | Defines `DndPlatform`, `ExternalDragOutcome`, `ExternalInboundEvent`, `SystemDndPlatform`, `NoopDndPlatform`, and RFC 8089/2483 `file://` URI list encoding/decoding helpers (`encode_uri_list`, `decode_uri_list`). |
| `crates/sought-ui/src/dnd/wayland.rs` | Linux Wayland bridge. Attaches a secondary `wayland-client` `EventQueue` to `winit`'s `wl_display` on a dedicated background thread (`sought-wayland-dnd`) using `poll(2)` + a non-blocking wakeup pipe. Handles outbound `wl_data_device.start_drag` and inbound `wl_data_device` events (plus non-blocking hover filename peeking). |
| `crates/sought-ui/src/dnd/x11.rs` | Linux X11 outbound XDnD v5 source loop on a dedicated background thread (`sought-x11-xdnd`) with its own `x11rb::RustConnection`. |
| `crates/sought-ui/src/dnd/windows.rs` | Windows outbound OLE `DoDragDrop` using manual COM vtables for `IDataObject` (`CF_HDROP` UTF-16 `DROPFILES`) and `IDropSource` via `windows-sys`. |
| `crates/sought-ui/src/dnd/macos.rs` | macOS outbound AppKit `NSView::beginDraggingSessionWithItems_event_source` with `NSDraggingItem` (`NSURL`) and a `SoughtDragSource` `NSDraggingSource` subclass via `objc2`. |
| `crates/sought-ui/src/app/dnd.rs` | Owns `DragCandidate`, `ActiveDrag`, `DropTarget`, `ExternalHoverState`, `handoff_outbound_drag()`, and DnD event handlers (wired through `app/mod.rs` and `app/dialogs.rs`). |
| `crates/sought-ui/src/ui/panel.rs` | Exposes `DragViewState`, wraps rows in `mouse_area(container(...))`, wraps the scrollable list area for panel-body drops, and wires tab hover enter/exit messages. |
| `crates/sought-ui/src/ui/context_menu.rs` | Renders `view_drag_badge` (floating `Copy` / `Move` pill offset by `(28, 36)` px so it clears the pointer and OS drag emblem). |
| `crates/sought-ui/src/theme.rs` | Defines `row_container_style` drop-target highlighting and extends `panel_frame_style` and `tab_item_style` for drag/drop highlights. |
| `crates/sought-ui/tests/e2e/dnd.rs` | Hermetic E2E tests covering in-app copy/move, marked vs. unmarked payloads, `..` drops, click compatibility, tab hover-to-focus, outbound boundary handoff, and inbound external hover/badge rendering. |

---

## Core Behavior & Rules

| Behavior | Rule |
| --- | --- |
| **Default action** | **Copy** by default; hold **`Shift`** to **Move** (applies to both in-app and inbound external drops). |
| **Payload selection** | Dragging a **marked** row drags all marked items in that panel; dragging an **unmarked** row drags only that single item (preserving existing marks). The `..` parent row is never draggable. |
| **Click compatibility** | Pressing and releasing a row before moving `6 px` (`DRAG_THRESHOLD_PX`) dispatches `handle_row_click`, preserving normal selection, double-click, and `open_folder_on_single_click`. |
| **In-app drop targets** | Folder rows (including symlinked folders) in either panel, the `..` parent row in either panel, and the other panel's body (`cwd`). |
| **No-op safety** | Rejects dropping an item onto itself, into its own descendant, or into the directory it already resides in (`is_valid_drop_target`). |
| **Tab hover-to-focus** | Hovering an inactive tab during an active drag focuses that tab after a `350 ms` dwell (`TAB_HOVER_DWELL`) so you can drop directly into any open tab. |
| **Native-first start (`Alt+Tab` safe)** | As soon as the `6 px` drag threshold is crossed for `local_path()` entries, `sought` immediately starts the native OS/compositor drag (`DndPlatform::start_outbound_drag`) and measures `DropZones` (panel scrollable bounds and tab bounds via `iced::advanced::widget::operate`). Because the OS drag is active from the start, `Alt+Tab` / `Cmd+Tab` / Overview / taskbar hover carry the drag seamlessly to other windows. Leaving `sought` hides the floating in-app badge (`over_self = false`) while keeping the OS drag alive. Non-local `FileSystem` backends (or `Unsupported` / noop backends) fall back cleanly to in-app `mouse_area` dragging. |
| **Coordinate-based drop targeting** | Both native self-drags and coordinate-bearing external inbound drags hit-test `(x, y)` against measured `DropZones`, supporting specific folder rows, `..`, tab hover-to-focus (`350 ms`), and panel bodies. |
| **External action & refresh** | Advertises **Copy + Move**. Platform `ActionChanged` events sync the `Copy` / `Move` badge and operation kind with the OS/compositor. If an external target completes a **Move**, `ExternalDragFinished(ExternalDragOutcome::Moved)` reloads all tabs (skipped when a self-drop was already handled internally). |
| **Cancel & focus loss** | Pressing `Escape` cancels an active in-app drag or pending drag candidate. `WindowUnfocused` cancels non-native in-app drags so they never linger as zombies, while keeping native OS drags alive across window switches. |

---

## Threading & Non-Blocking Guarantees

| Action | Execution Thread | Blocks UI Thread? |
| --- | --- | --- |
| In-app Copy / Move | `sought-fs` background `std::thread` (`start_copy` / `start_move`) | No |
| Inbound external Copy / Move | `sought-fs` background `std::thread` (`start_copy` / `start_move`) | No |
| Post-Move panel reload | `spawn_blocking` background `std::thread` | No |
| Linux Wayland (outbound + inbound) | Dedicated `sought-wayland-dnd` thread polling `event_queue` + wakeup pipe; drop & hover URI reads run on short-lived reader threads | No |
| Linux X11 (outbound XDnD v5) | Dedicated `sought-x11-xdnd` thread with its own `x11rb::RustConnection` | No |
| macOS (outbound AppKit) | `beginDraggingSessionWithItems_event_source` called via `window::run` (returns immediately); completion arrives asynchronously via `oneshot` | No |
| Windows (outbound OLE) | Win32 `DoDragDrop` runs on the STA thread owning the `HWND` (OS requirement; zero file I/O, only passing `CF_HDROP` path strings) | Win32 modal loop only |

---

## Platform Implementation Details

### Linux Wayland (`wayland.rs`)
- Attaches once at startup via `window::run(main_window, ...)` to read the raw `wl_display` and `wl_surface` pointers from `raw_window_handle` 0.6.
- Binds `wl_seat` → `wl_pointer` to record the exact `WlSurface` and button-press `serial` required by the compositor's implicit grab for `wl_data_device.start_drag`.
- Binds `wl_data_device_manager` (v3) → `wl_data_device` for both outbound and inbound DnD.
- Implements `event_created_child!` on `Dispatch<WlDataDevice, ()>` for `EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())` and handles `Event::Selection` to clean up non-DnD clipboard offers.
- Polls `event_queue.prepare_read()` alongside a non-blocking `pipe2` wakeup FD so outbound drag requests wake the background thread immediately.
- **Inbound hover hint & self-drag fast path**: On `Enter`, skips redundant `text/uri-list` pipe reads for self-drags (`active_source.is_some()`), and for external drags spawns `sought-wayland-hover-read` to peek filenames. Tracks `wl_data_offer::Event::Action` (`ActionChanged`) so `Shift` Copy/Move stays synced with the compositor.
- **Native-first `Alt+Tab` support**: Starting `wl_data_device.start_drag` immediately at the `6 px` threshold guarantees a valid `last_press_serial` and active implicit grab before any `Alt+Tab` / Overview switch occurs.

### Linux X11 (`x11.rs`)
- External inbound drops use `iced::window::Event::{FileHovered, FileDropped, FilesHoveredLeft}`.
- Outbound drags start immediately at the `6 px` threshold on `sought-x11-xdnd`, create an unmapped helper window to own `XdndSelection`, grab the pointer, and walk the window tree for `XdndAware` / `XdndProxy`.
- When the pointer is over `sought`'s own window (`source_window`), `x11.rs` translates root coordinates to window-local `(x, y)` via `translate_coordinates` and emits `ExternalInboundEvent::{Hovered, Motion, ActionChanged, Dropped}` so in-app folder/tab/panel targeting works seamlessly. Updates `Shift` (Copy/Move) dynamically from `MotionNotify.state`.

### Windows (`windows.rs`)
- `attach_window` registers a minimal COM `IDropTarget` (`RevokeDragDrop` + `RegisterDragDrop`) on the main `HWND` that converts `POINTL` screen coordinates via `ScreenToClient` + `GetDpiForWindow` into logical `(x, y)` coordinates and emits `ExternalInboundEvent::{Hovered, Motion, ActionChanged, Left, Dropped}` for both external and self-drags.
- Outbound drags start immediately at the `6 px` threshold via `OleInitialize` + `DoDragDrop` (`CF_HDROP` UTF-16 `DROPFILES`), enabling native `Alt+Tab` and taskbar hover.

### macOS (`macos.rs`)
- Inbound drops use `iced::window::Event`.
- Outbound drags start immediately at the `6 px` threshold (while `NSApp.currentEvent` is the live mouse-drag `NSEvent`), wrapping each path in `NSURL::fileURLWithPath` → `NSDraggingItem` (`AnyThread`) and calling `NSView::beginDraggingSessionWithItems_event_source`, enabling native `Cmd+Tab` and Mission Control dragging.

---

## Testing

The `DndPlatform` trait is injected via `AppDeps` (`NoopDndPlatform` in tests and screenshot generation), keeping tests completely hermetic:

- **Unit tests (`crates/sought-ui/src/dnd/mod.rs`)**:
  - `uri_list_round_trip_special_chars_and_unicode`
  - `decode_uri_list_ignores_comments_blanks_and_non_file_schemes`
- **E2E tests (`crates/sought-ui/tests/e2e/dnd.rs`)**:
  - `drag_and_drop_copy_default_and_shift_move_in_app`
  - `drag_marked_vs_unmarked_items_and_parent_row`
  - `drag_safety_parent_not_draggable_and_click_compatibility`
  - `drag_hover_tab_switches_focus_and_external_move_reloads`
  - `external_inbound_hover_tracks_pos_paths_and_renders_badge`
