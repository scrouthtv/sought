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
        Press["RowLeftPressed(side, idx)"] -->|"move >= 6 px"| Active["ActiveDrag (in-app)"]
        Active -->|"hover row / panel / tab"| Visual["Floating badge + target highlight + tab dwell"]
        Active -->|"Left release inside window"| InAppDrop["start_file_op_between(src_fs, dst_fs, Copy/Move)"]
        Active -->|"CursorMoved outside bounds OR CursorLeft"| Handoff["handoff_outbound_drag()"]
        ExtEvent["ExternalInboundEvent"] --> ExtHover["ExternalHoverState (badge + panel highlight)"]
        ExtEvent -->|"Dropped"| ExtDrop["start_file_op_between(LocalFs, dst_fs, Copy/Move)"]
    end

    subgraph Platform["crates/sought-ui/src/dnd/"]
        Handoff --> Wayland["wayland.rs: wl_data_device.start_drag"]
        Handoff --> X11["x11.rs: x11rb XDnD v5 source"]
        Handoff --> Win["windows.rs: OLE DoDragDrop (CF_HDROP)"]
        Handoff --> Mac["macos.rs: NSView beginDraggingSessionWithItems"]
        WaylandIn["wayland.rs: wl_data_device enter/motion/drop + hover peek"] --> ExtEvent
        WinitIn["X11 / Windows / macOS: iced::window::Event"] --> ExtEvent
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
| **Outbound handoff** | Starts as an in-app drag inside `sought`. When `CursorMoved` crosses the window boundary (`x <= 0`, `y <= 0`, `x >= width - 1`, `y >= height - 1` — critical under Wayland implicit grabs where `CursorLeft` does not fire) or `CursorLeft` arrives, `handoff_outbound_drag()` clears the in-app badge and invokes `DndPlatform::start_outbound_drag`. |
| **External action & refresh** | Advertises **Copy + Move**. If an external target completes a **Move**, `ExternalDragFinished(ExternalDragOutcome::Moved)` reloads all tabs. |
| **Cancel** | Pressing `Escape` cancels an active in-app drag or pending drag candidate. |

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
- **Inbound hover hint**: On `Enter`, spawns a background thread (`sought-wayland-hover-read`) to peek `text/uri-list` and send `ExternalInboundEvent::PathsResolved` if the source app serves data eagerly. Falls back to `"Copy files"` / `"Move files"` if unavailable. Exact `(x, y)` coordinates from `Enter`/`Motion` drive both panel targeting and the floating badge.
- **Implicit grab boundary handoff**: Because Wayland compositors hold an implicit pointer grab while dragging and keep delivering out-of-bounds `CursorMoved` events instead of `CursorLeft`, `app/dnd.rs` detects crossing the window border in `handle_cursor_moved`.

### Linux X11 (`x11.rs`)
- Inbound drops use `iced::window::Event::{FileHovered, FileDropped, FilesHoveredLeft}` (which provide file paths but not cursor coordinates, so the badge anchors near the top-center of the active panel).
- Outbound drags spawn `sought-x11-xdnd`, create an unmapped helper window to own `XdndSelection`, grab the pointer, walk the window tree for `XdndAware` / `XdndProxy`, and speak XDnD v5 (`XdndEnter`, `XdndPosition`, `XdndStatus`, `XdndDrop`, `SelectionRequest` for `text/uri-list` and `text/plain`, `XdndFinished`).

### Windows (`windows.rs`)
- Inbound drops use `iced::window::Event`.
- Outbound drags build an `HGLOBAL` `DROPFILES` buffer (`fWide = 1`, UTF-16 double-null-terminated paths) and pass minimal COM `IDataObject` and `IDropSource` vtable implementations (with explicit `unsafe` blocks per Rust Edition 2024) to `OleInitialize` + `DoDragDrop`.

### macOS (`macos.rs`)
- Inbound drops use `iced::window::Event`.
- Outbound drags wrap each path in `NSURL::fileURLWithPath` → `NSDraggingItem` (`AnyThread`), instantiate `SoughtDragSource` (`MainThreadOnly` `NSDraggingSource` advertising `Copy | Move`), and call `NSView::beginDraggingSessionWithItems_event_source`, sending completion back over a `oneshot::Sender`.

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
