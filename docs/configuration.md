# Configuration

`sought` stores user settings in a human-readable TOML file managed by the `sought-config` crate.

> Open browsing tabs and active tab indices are stored separately in `session.toml` alongside `config.toml`; see [Tabs & Session Persistence](tabs.md).

---

## 1. The Configuration File

### Location

The file path is resolved via `dirs::config_dir()` (`TomlFileStore::default_path()`):

| Platform | Path |
| --- | --- |
| **Linux** | `$XDG_CONFIG_HOME/sought/config.toml` (defaults to `~/.config/sought/config.toml`) |
| **macOS** | `~/Library/Application Support/sought/config.toml` |
| **Windows** | `%APPDATA%\sought\config.toml` |

### Session locations

Session storage supports versioned VFS location records alongside the existing local path strings. Saved roots contain connection or device references. Providers keep credentials and live access grants outside `session.toml`. See [Tabs](tabs.md#typed-saved-locations) for restore behavior.

### Lifecycle & Error Handling

- **First launch**: If `config.toml` does not exist yet, `sought` automatically creates parent directories and writes the default configuration file.
- **Changes via UI**: Changes made in `Configuration → Options` apply immediately and are persisted straight back to `config.toml`.
- **Missing keys**: Every configuration struct uses `#[serde(default)]`. Omitting a section or key is valid and falls back to its default value.
- **Unknown keys**: Unknown top-level tables or section keys do **not** prevent loading. `sought` emits warnings to `stderr` and displays a warning summary in the bottom bar of the **Options** window.
- **Corrupt / invalid TOML**: If the file cannot be parsed or read, or a recognized value has an invalid type or enum value, `sought` falls back to default values in memory, reports the error in the **Options** window, and does **not** overwrite the existing file.

### Schema & Available Options

Each configuration category is a top-level TOML table:

```toml
[color]
theme_mode = "system"
# Optional hex overrides (#RRGGBB); omit to inherit from theme_mode:
# window_bg = "#2A2E32"
# window_fg = "#FCFCFC"
# view_bg = "#1B1E20"
# view_alt_bg = "#232629"
# view_fg = "#FCFCFC"
# accent = "#3DAEE9"
# selection_bg = "#3DAEE9"
# selection_fg = "#FFFFFF"

[command_line]
execution_mode = "inline"

[drives]
show_drive_bar = true
show_home = true
show_unmounted = true
show_ignored = false
click_behavior = "root"
hidden_mounts = []

[file_browsing]
open_folder_on_single_click = false
advance_cursor_on_select = false
auto_refresh = true
direct_typing_action = "none"
quick_filter_hide_non_matching = false
quick_filter_case_sensitivity = "insensitive"
quick_filter_shortcut = "ctrl_alt"
sort_ignore_leading_dot = false
prevent_locked_tab_navigation = false
breadcrumb_separator = "chevron"

[file_browsing.column_widths]
icon = 26
ext = 72
size = 76
date = 74
attr = 94

[file_operations]

[fonts.file_list]
size = 13
# family = "Inter"

[fonts.toolbar]
size = 13
# family = "Inter"

[fonts.previewer]
size = 13
# family = "JetBrains Mono"

[fonts.previewer_code]
size = 13
# family = "Fira Code"

[fonts.previewer_prose]
size = 13
# family = "Inter"
```

#### `[drives]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `show_drive_bar` | `bool` | `true` | Show the drive shortcut bar above each panel's tab row. |
| `show_home` | `bool` | `true` | Include the synthetic `Home` shortcut button. |
| `show_unmounted` | `bool` | `true` | Show unmounted block devices (e.g. newly inserted USB sticks) in a dimmed style. |
| `show_ignored` | `bool` | `false` | Override OS `HintIgnore` flags so hidden/system volumes are also shown. |
| `click_behavior` | `"root"` \| `"last_visited"` | `"root"` | Navigate to the drive's root mountpoint or restore the last visited directory on that drive. |
| `hidden_mounts` | `Vec<String>` | `[]` | Mountpoints, drive IDs, or device paths to hide from the drive bar. |

See [Drives & Drive Bar](drives.md) for backend and interaction details.

#### `[color]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `theme_mode` | `"system"` \| `"light"` \| `"dark"` | `"system"` | Base color theme. `"system"` follows the OS palette detected at startup (`kdeglobals`/`.colors` on KDE, native accents on Windows, light/dark fallback elsewhere); `"light"` and `"dark"` switch immediately to the built-in light or dark palette without restarting. |
| `window_bg` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for window, menu bar, toolbar, and status bar backgrounds (also updates `is_dark` and derived border color). |
| `window_fg` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for window and button text. |
| `view_bg` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for file panel background (also updates derived muted text color). |
| `view_alt_bg` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for alternating file row background. |
| `view_fg` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for file panel text. |
| `accent` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for accent and active focus indicators. |
| `selection_bg` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for cursor/selection highlight background. |
| `selection_fg` | `Option<String>` (`#RRGGBB`) | unset | Optional hex override for cursor/selection highlight text. |

All `[color]` settings can be changed live under **Configuration → Options → Appearance** (including per-slot **Reset** and **Reset all** controls).

![Color configuration options (dark and light)](screenshots/color-options-split.png)

#### `[fonts]`

Independent typeface and size settings for five UI areas, configured under **Configuration → Options → Appearance**:

- `[fonts.file_list]` — file panel rows (row height and icon size scale automatically with font size)
- `[fonts.toolbar]` — menu bar, icon bar, toolbar tooltips, and previewer header chrome (filename, size, MIME, mode tabs)
- `[fonts.previewer]` — monospace font for Text and Hex (binary) preview modes (line height scales automatically with font size)
- `[fonts.previewer_code]` — code font for Code mode and inline code / code blocks in Markdown & HTML
- `[fonts.previewer_prose]` — proportional font for Markdown & HTML prose, headings, lists, tables, and image fallback labels

Each subtable accepts:

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `family` | `Option<String>` | unset | Optional typeface/family name (e.g. `"Inter"`, `"JetBrains Mono"`). Omit or leave blank to use the area's built-in default font. |
| `size` | `u16` | `13` | Font size in logical pixels (`8..=32`). |

#### `[command_line]`
| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `execution_mode` | `"inline"` \| `"external_terminal"` | `"inline"` | Controls how third-party commands entered on the command line are executed. `"inline"` runs via the OS shell in the background and shows captured stdout/stderr and exit code above the bar. `"external_terminal"` opens a new terminal window kept open after the command exits. |

Command history (capped at 200 deduplicated entries) is persisted under `command_history` in `session.toml`.

#### `[file_browsing]`
| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `open_folder_on_single_click` | `bool` | `false` | When `true`, clicking a folder or `..` once enters it immediately, and the cursor follows mouse hover in the active panel. When `false`, double-click is required to open folders. |
| `advance_cursor_on_select` | `bool` | `false` | When `true`, pressing `Space` to toggle selection advances the cursor to the next row. When `false`, the cursor stays on the current row. |
| `auto_refresh` | `bool` | `true` | When `true`, `sought` watches the currently visible folders (debounced non-recursively) and automatically refreshes panels when external changes occur, even while unfocused. |
| `direct_typing_action` | `"none"` \| `"command_prompt"` \| `"quick_search_filter"` | `"none"` | Action taken when typing any ASCII letter (with no modifiers or `Shift`) directly in an active panel while no text input is focused. `"none"` does nothing (use explicit shortcuts); `"command_prompt"` focuses the command line and inserts the character; `"quick_search_filter"` opens the quick search/filter bar (using `quick_filter_hide_non_matching`) and inserts the character. |
| `quick_filter_hide_non_matching` | `bool` | `false` | Controls whether the quick search/filter bar hides non-matching entries by default (`false` = Quick Search: keeps all entries visible, dims non-matches, and jumps the cursor across matching entries; `true` = Quick Filter: hides non-matching entries). Toggling via `Ctrl+S` (`⌘S`) or the inline `[Search]`/`[Filter]` button persists this setting; `Ctrl+Shift+S` (`⌘⇧S`) opens the opposite mode ephemerally. |
| `quick_filter_case_sensitivity` | `"insensitive"` \| `"sensitive"` \| `"smart"` | `"insensitive"` | Default case-sensitivity mode for the quick search/filter bar (can also be cycled ephemerally per bar session via the inline `aa`/`Aa`/`AA` button). `"smart"` is case-insensitive when the query is all lowercase and case-sensitive as soon as any uppercase character is typed. |
| `quick_filter_shortcut` | `"ctrl_alt"` \| `"alt"` \| `"none"` | `"ctrl_alt"` | Modifier shortcut combined with `[a-z]` to start quick search/filtering in the active panel. `"ctrl_alt"` matches exactly `Ctrl+Alt`; `"alt"` matches exactly `Alt`. `Shift` may also be held so the started character is uppercase. `"none"` disables the keyboard trigger. |
| `sort_ignore_leading_dot` | `bool` | `false` | When `true`, ignore a single leading `.` when sorting entries by filename (e.g. `.dotfiles` sorts between `Documents` and `Downloads`). |
| `prevent_locked_tab_navigation` | `bool` | `false` | When `true`, locked tabs cannot change directory (navigation, `..`, breadcrumbs, history, and `cd` show a notice popup instead). Reloading the current directory and opening folders in new tabs remain allowed. |
| `breadcrumb_separator` | `"chevron"` \| `"os_specific"` | `"chevron"` | Separator displayed between breadcrumb path segments: `"chevron"` renders `>`, and `"os_specific"` renders the active backend/OS path separator (`/` on Linux/macOS, `\` on Windows). |
| `right_click_mode` | `"hold_for_menu"` \| `"instant_menu"` | `"hold_for_menu"` | `"hold_for_menu"` uses commander-style right-click tap/drag selection with a stationary hold for the context menu; `"instant_menu"` opens the context menu immediately without toggling selection. |
| `right_click_hold_ms` | `u32` | `400` | Stationary right-click hold duration in milliseconds (clamped to `150..=2000`) before opening the context menu in `"hold_for_menu"` mode. |

#### `[file_browsing.column_widths]`
Fixed-width columns in logical pixels; values changed through the Options sliders or by dragging separators are clamped to `24..=400`. `Name` always fills the remaining space. Width values loaded directly from TOML are not automatically re-clamped; keep them within the supported range.

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `icon` | `u32` | `20` | Width of the icon column (minimum `16` px; expands automatically to fit larger file-list icons). |
| `ext` | `u32` | `72` | Width of the extension column. |
| `size` | `u32` | `76` | Width of the size column. |
| `date` | `u32` | `74` | Width of the date column. |
| `attr` | `u32` | `94` | Width of the attributes column. |

#### `[file_operations]`
Currently reserved (no options yet).

#### `[preview]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `max_auto_load_mb` | `u32` | `50` | Maximum file size (in MiB, clamped to `1..=512`) auto-loaded by full-document viewers (Image, PDF, Markdown, HTML). |
| `chunk_size_kb` | `u32` | `256` | Chunk size (in KiB, clamped to `16..=4096`) read per streaming step by Text and Hex viewers. |
| `quick_view_tab_behavior` | `"swap_side"` \| `"focus_preview"` | `"swap_side"` | Action performed when pressing `Tab` while inline Quick View is active. |
| `quick_view_follow_hover` | `bool` | `true` | Update inline Quick View when hovering over entries (with single-click cursor-follows-mouse). |
| `text_word_wrap` | `bool` | `false` | Enable soft word wrap by default in the Text previewer (synced live when toggling `Wrap` / `W`). |
| `code_word_wrap` | `bool` | `false` | Enable soft word wrap by default in the Code previewer (synced live when toggling `Wrap` / `W`). |
| `hex_inspector_signed` | `bool` | `true` | Default Signed (`true`) vs. Unsigned (`false`) mode in the Hex Data Inspector (synced live when toggled). |
| `hex_inspector_big_endian` | `bool` | `false` | Default Big-endian (`true`) vs. Little-endian (`false`) mode in the Hex Data Inspector (synced live when toggled). |
| `persist_sessions` | `"never"` \| `"until_close"` \| `"permanently"` | `"never"` | Controls lifetime of per-file previewer state (selected mode, scroll position, cursor, and selection): `"never"` discards on previewer close, `"until_close"` keeps in memory until `sought` exits, and `"permanently"` persists under `preview_sessions` in `session.toml` (LRU-capped at 100 files). |

---

## 2. Implementing New Configuration Options in Rust

Configuration is split between two crates:
- **`crates/sought-config`**: data structures, TOML serialization/deserialization, unknown-key validation, and the `ConfigStore` persistence trait.
- **`crates/sought-ui`**: the **Options** window (`src/ui/options.rs`) and runtime wiring (`src/app/mod.rs`, `src/app/message.rs`).

### Adding an Option to an Existing Category

Example: adding `show_hidden_files: bool` (default `true`) to `[file_browsing]`.

#### Step 1: Add the field in `crates/sought-config/src/lib.rs`

Update the category struct and implement `Default` if the default differs from Rust's built-in `Default` (e.g. `true` for a `bool`, or a non-empty `String`):

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileBrowsingConfig {
    pub open_folder_on_single_click: bool,
    pub show_hidden_files: bool,
}

impl Default for FileBrowsingConfig {
    fn default() -> Self {
        Self {
            open_folder_on_single_click: false,
            show_hidden_files: true,
        }
    }
}
```

#### Step 2: Register the key for unknown-key validation

In `collect_unknown_keys()` inside `crates/sought-config/src/lib.rs`, add the new key name to the section's known-keys slice:

```rust
"file_browsing" => check_section_keys(
    "file_browsing",
    value,
    &["open_folder_on_single_click", "show_hidden_files"],
    &mut warnings,
),
```

> If you skip this step, valid configs containing the new key will emit an `"Unknown configuration key"` warning.

#### Step 3: Add a message and handler in `crates/sought-ui/src/app/message.rs` and `src/app/mod.rs`

1. Add a variant to `Message`:
   ```rust
   SetShowHiddenFiles(bool),
   ```
2. Handle it in `Sought::update` (applying immediately and saving asynchronously via `persist_config`):
   ```rust
   Message::SetShowHiddenFiles(enabled) => {
       self.config.file_browsing.show_hidden_files = enabled;
       self.persist_config()
   }
   ```
   The resulting `Message::ConfigSaved(result)` handler stores any save error in `self.config_error`.
3. Read `self.config.file_browsing.show_hidden_files` wherever the behavior is needed.

#### Step 4: Expose the control in `crates/sought-ui/src/ui/options.rs`

In `view_options_window`, add the widget inside the matching `CategoryId` arm:

```rust
CategoryId::FileBrowsing => column![
    checkbox(config.file_browsing.open_folder_on_single_click)
        .label("Open folders with single-click")
        .on_toggle(Message::SetOpenFolderOnSingleClick)
        .size(16)
        .text_size(13),
    checkbox(config.file_browsing.show_hidden_files)
        .label("Show hidden files")
        .on_toggle(Message::SetShowHiddenFiles)
        .size(16)
        .text_size(13),
]
.spacing(10)
.into(),
```

#### Step 5: Add unit tests

In `crates/sought-config/src/lib.rs`, update or add tests covering:
- Round-trip TOML serialization/deserialization.
- Default fallback when the new key is omitted.
- No warning emitted when the new key is present.

Run:
```bash
cargo test -p sought-config --quiet
```

---

### Adding a New Category (or Subcategory)

1. **`crates/sought-config/src/lib.rs`**:
   - Define a new `#[serde(default)]` struct (e.g. `pub struct TerminalConfig { ... }`).
   - Add it as a field on `Config` (the field name becomes the top-level TOML table name).
   - Add a matching arm in `collect_unknown_keys()`.
2. **`crates/sought-ui/src/ui/options.rs`**:
   - Add a variant to `CategoryId` and its display label in `CategoryId::title`.
   - Insert a `CategoryNode` into `CATEGORY_TREE` (either at the top level or inside a parent node's `children` slice for a nested subcategory).
   - Render its controls in the `match selected` block of `view_options_window`.

---

### Testing with a Mock Store

`ConfigStore` abstracts disk I/O so startup and persistence logic can be tested without touching `~/.config`:

```rust
pub trait ConfigStore: Send + Sync {
    fn load(&self) -> Result<Option<LoadedConfig>, String>;
    fn save(&self, config: &Config) -> Result<(), String>;
}
```

Pass a custom `ConfigStore` implementation to `load_or_init(&store)` (see `MockConfigStore` in `crates/sought-config/src/lib.rs`).
