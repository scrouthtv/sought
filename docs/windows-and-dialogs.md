# Windows & Dialogs

This document defines how secondary windows and dialogs are implemented in `sought` (`iced` 0.14 multi-window daemon) so styling, focus, keyboard handling, and lifecycle behavior remain consistent across Linux (Wayland/X11), Windows, and macOS.

---

## 1. Window Lifecycle

All secondary windows are managed by `Sought` in `crates/sought-ui/src/app/dialogs.rs` and routed by `window::Id` in `view()`, `title()`, and `handle_window_closed()`.

- **Shared window settings**: Always construct `window::Settings` from `base_window_settings()`, which sets `app_icon::window_icon()` and Linux `application_id` (`"sought"`). See [`docs/icons.md`](icons.md#6-application-icon-integration-app_iconrs--buildrs) for OS-specific taskbar, Dock, and Alt+Tab icon integration.
- **Centered placement**: Secondary windows open with `position: window::Position::Centered`.
- **Resizing fixed-size windows**: Some window managers (e.g. KWin on Wayland) ignore `window::resize` on `resizable: false` windows. When a window needs to change size (such as progress `440×160` ↔ conflict `620×290` or permission prompt `620×260`), open a new window at the target size, store the new `window::Id` in state **first**, and then emit `window::close(old_id)`.
- **Closing safely**: `handle_window_closed(id)` must match against the currently stored `window::Id`. Because the new ID is stored before closing the old window, a late `WindowClosed(old_id)` event will not clear active state or cancel an ongoing operation.
- **No direct OS exit from secondary windows**: Only closing `self.main_window` calls `iced::exit()`.

---

## 2. Focus & Text Pre-Selection

In `iced` 0.14, widget operations (`operation::focus`, `operation::select_all`) run against the currently built widget tree. Calling them in `Task::batch` alongside `window::open` executes them **before** the new window exists, so focus is silently dropped.

Always chain focus operations **after** `open_task` resolves:

```rust
let (id, open_task) = window::open(settings);
self.dialog = Some((id, dialog));

let focus_task = open_task.then(move |opened_id| {
    if has_input {
        Task::batch([
            window::gain_focus(opened_id),
            operation::focus(Id::new(DIALOG_INPUT_ID)),
            operation::select_all(Id::new(DIALOG_INPUT_ID)),
        ])
    } else {
        window::gain_focus(opened_id)
    }
});
```

Rules:
- **Every secondary window** must call `window::gain_focus(opened_id)` inside `open_task.then(...)` (and when bringing an already-open singleton window like **Options** or **About** to the front).
- **Text-input dialogs** must also call `operation::focus(Id::new(DIALOG_INPUT_ID))` and pre-select the value:
  - For **`Dialog::Rename`** and **`Dialog::CopyToName`**, select the filename stem *without* the extension via `sought_fs::split_name_ext` and `operation::select_range(Id::new(DIALOG_INPUT_ID), 0, stem.chars().count())` (falling back to `select_all` for directories, dotfiles, and extensionless names).
  - For other text-input dialogs (`Copy`, `Move`, `CreateDir`, `CreateFile`, `OpenWith`), call `operation::select_all(Id::new(DIALOG_INPUT_ID))` so typing immediately replaces any pre-filled value and the focused accent border is visible right away.
- **Non-input dialogs** (e.g. `Dialog::Delete`) must **not** emit `operation::focus(DIALOG_INPUT_ID)` because the widget does not exist.

---

## 3. Button Styling Conventions

All action buttons live in `crates/sought-ui/src/theme.rs`. Never use `flat_button_style` for dialog or window footer buttons — without a hover state, flat buttons look like plain floating text with no border or background.

| Style helper | Appearance | Where to use |
| --- | --- | --- |
| `dialog_primary_button_style(palette)` | Accent-tinted fill, 1.5 px `accent` border, `button_fg` text | The **default / Enter-activated** affirmative action button in a prompt dialog alongside Cancel (**Copy**, **Move**, **Create**, **Create & Edit**, **Open**, **Rename**, **Delete**). |
| `dialog_button_style(palette)` | `button_bg` fill, 1 px `border`, accent highlight on hover/press | Secondary buttons (**Cancel**), neutral standalone footer buttons (**Close** in About/Properties/Options, **Cancel** in Progress), and multi-choice dialogs with no default button (**File conflict**). |
| `flat_button_style(palette)` | Transparent until hovered | Top menu bar, toolbar icons, dropdown/context menu items, and inline chrome buttons only — **never** dialog/window footer buttons. |

---

## 4. Keyboard Handling

All keyboard shortcuts are handled in `Sought::handle_key` (`crates/sought-ui/src/app/keyboard.rs`) with **exact** `Modifiers` matching:

- **`Escape`** (`modifiers.is_empty()`):
  - Closes active modal `Dialog`, `About`, `Properties`, or `Options`.
  - **Why double-Escape happens & how to prevent it**: `iced::widget::text_input` captures `Escape` (returning `event::Status::Captured`) to unfocus itself, so `iced::keyboard::listen()` never receives the first press. Therefore:
    1. `Sought::subscription()` **must** include every state that can hold a focused `text_input` (`self.dialog.is_some()`, `self.windows.options.window.is_some()`, `self.windows.properties.is_some()`, `self.active_panel().filter_active && self.filter_focused`, `self.console.focused`, and any future text-input overlay/window — centralized in `Sought::listens_for_captured_escape()`) in its `event::listen_with` listener forwarding **captured** unmodified `Escape` presses to `Message::KeyPressed`.
    2. Clearing an app-side `*_focused = false` flag alone does **not** release focus inside `iced`; the `Escape` handler must also return `command::unfocus_all()` (since `iced` 0.14 does not re-export `operation::unfocus()`, targeting a non-matching `Id` via `operation::focus` unfocuses every widget) or close the window containing the input.
  - Cancels an active conflict or permission prompt (while leaving a running non-prompted progress window guarded against accidental dismissal).
- **`Enter`** (`modifiers.is_empty()`):
  - Confirms active `Dialog` (both via `text_input::on_submit(Message::DialogConfirm)` and via `handle_key` so non-input dialogs like `Delete` also confirm on Enter).
  - Activates the currently selected option in the **File conflict** dialog (**Overwrite** is pre-selected; `Tab` / `Shift+Tab` cycles through all six options).
  - Closes `About` (and Command Help); applies permissions in `Properties`.
- **Modal gating & focused-window routing**: `Sought` tracks `focused_window: Option<window::Id>` via `window::Event::Focused` / `Unfocused` (and keeps it synced on open/close).
  - While a modal dialog (`self.dialog.is_some()`), progress window (`self.active_op.is_some()`), or a focused non-modal secondary window (`About`, `Properties`, `Options`) is active, main-window navigation and action shortcuts are ignored.
  - Non-modal `Escape` only closes `About`, `Properties`, or `Options` when that window actually has focus (`Enter` closes `About`, applies in `Properties`, and is a no-op in `Options`) — pressing `Enter` or `Escape` in the main window acts on the main window.
  - While `self.console.focused` is active, main-window shortcuts (including `Ctrl+R`) are suppressed; left-clicks in the main window (captured or uncaptured) check `operation::is_focused` so clicking empty chrome never leaves `console.focused` stuck.

---

## 5. Current Window Inventory

| Window / Dialog | View function | Size | Buttons | Enter | Escape |
| --- | --- | --- | --- | --- | --- |
| Text-input dialogs (`CreateDir`, `CreateFile`, `Copy`, `CopyToName`, `Move`, `Rename`, `OpenWith`) | `view_dialog_window` (`ui/chrome.rs`) | `460×150` (fixed) | Cancel (`dialog_button_style`), Confirm (`dialog_primary_button_style`) | Confirms | Closes |
| `Dialog::CreateFromClipboard` | `view_dialog_window` (`ui/chrome.rs`) | `460×175` (fixed) | Cancel (`dialog_button_style`), Save (`dialog_primary_button_style`) | Confirms | Closes |
| `Dialog::Delete` | `view_dialog_window` (`ui/chrome.rs`) | `460×150` (fixed) | Cancel (`dialog_button_style`), Delete (`dialog_primary_button_style`) | Confirms | Closes |
| `Dialog::ElevationConfirm` | `view_dialog_window` (`ui/chrome.rs`) | `540×230` (fixed) | Cancel (`dialog_button_style`), Elevate & Retry (`dialog_primary_button_style`) | Confirms (starts auth) | Closes (clears pending elevation) |
| File conflict | `view_conflict_window` (`ui/chrome.rs`) | `620×290` (fixed) | Selected action (`dialog_primary_button_style`, default **Overwrite**), other 6 actions (`dialog_button_style`); underlined shortcuts `w`/`o`/`r`/`s`/`a` | Activates selected (`Tab`/`Shift+Tab`/arrow keys move; `w`/`o`/`r`/`s`/`a` act directly) | Cancels op |
| Permission denied (mid-op) | `view_permission_prompt_window` (`ui/chrome.rs`) | `620×260` (fixed) | Elevate This Item / Elevate Entire Operation / Skip / Cancel (`dialog_button_style`) | No-op | Cancels op |
| Progress | `view_progress_window` (`ui/chrome.rs`) | `440×160` (fixed) | Cancel (`dialog_button_style`) | No-op | No-op (close window or click Cancel) |
| About | `view_about_window` (`ui/chrome.rs`) | `400×190` (fixed) | Close (`dialog_button_style`) | Closes | Closes |
| Properties | `view_properties_window` (`ui/context_menu.rs`) | `480×390` (fixed) | Apply (`dialog_primary_button_style`), Close (`dialog_button_style`) | Applies | Closes (even when octal `text_input` is focused) |
| Options | `view_options_window` (`ui/options.rs`) | `820×520` (resizable) | Close (`dialog_button_style`) | No-op | Closes open dropdown, else closes |
| Preview (`F3`) | `Previewer::view` (`sought-preview`) | `900×680` (resizable) | Viewer tabs (`1`–`9`), viewer controls | Viewer-defined | Closes |

---

## 6. Native Pinch-to-Zoom (`GesturePlatform`)

`iced_winit` 0.14 does not convert `winit::event::WindowEvent::PinchGesture` into an `iced::Event`. To support native trackpad pinch-to-zoom across both the main window (for inline Quick View) and standalone `F3` preview windows, `sought-ui` injects a `GesturePlatform` trait via `AppDeps` (`crates/sought-ui/src/gestures/`):

| Platform | Mechanism |
| --- | --- |
| **Linux Wayland** | Binds `zwp_pointer_gestures_v1` / `zwp_pointer_gesture_pinch_v1` on a secondary `EventQueue` attached to `winit`'s `wl_display` |
| **Linux X11** | Subscribes to XInput 2.4 `GESTURE_PINCH_BEGIN`/`UPDATE`/`END` via `x11rb` (`1u32 << xinput::GESTURE_PINCH_*_EVENT`) |
| **macOS** | Installs an AppKit `NSEvent` local monitor for `NSEventMaskMagnify` |
| **Windows** | Subclasses attached `HWND`s via `SetWindowSubclass` for `WM_GESTURE` (`GID_ZOOM`), alongside Precision Touchpad `Ctrl + WM_MOUSEWHEEL` |

**Window lifecycle rules:**
- Attach after `window::open` resolves using `open_task.then(|opened_id| window::run(opened_id, ...))` (never in parallel inside `Task::batch`), streaming emitted `PinchZoomEvent`s into `Message::PinchZoom { window_id, factor }`.
- Always call `self.preview.gestures.detach_window(id)` in both `close_preview_window(id)` and `handle_window_closed(id)` so native surface/HWND registrations are released cleanly.
- Use `NoopGesturePlatform` in hermetic E2E tests and headless screenshot generation.
- See [File Previewer](previewer.md) for how `Previewer::pinch_zoom` and PDF zoom-settle debouncing consume these events.

---

## 7. Testing Checklist

When adding or modifying any window or dialog:
- Add headless render coverage in `crates/sought-ui/tests/e2e/windows_and_keyboard.rs` using `h.assert_window_renders(win_id, size)`.
- Verify button interactions with `h.click_window(win_id, size, "<label>")`.
- Never call `std::fs` or spawn OS processes when opening or rendering a dialog — route through `FileSystem` / `AppDeps`.
