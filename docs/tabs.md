# Tabs & Session Persistence

Both the left and right browsing panels in `sought` maintain independent tab bars. Open tab paths and active tab indices are persisted automatically to `session.toml` and restored on the next launch.

See also:
- [Architecture](architecture.md) — workspace structure, multi-window daemon, and exact modifier matching
- [Async Operations & UI Threading](async-operations.md) — background directory loads, cancellation, and coalesced session saves
- [Configuration](configuration.md) — `config.toml` schema (kept separate from `session.toml`)
- [Drag and Drop](drag-and-drop.md) — dragging items onto tab headers and auto-switching tabs

---

## 1. Tab Bar UI & Controls

The tab bar is rendered directly above the breadcrumb bar inside each panel (`view_tab_bar` in `crates/sought-ui/src/ui/panel.rs`) and is **always visible**, even when only one tab is open.

### Appearance & Truncation
- **Titles**: `tab_title(path, max_chars)` displays the folder name from `path.file_name()`, falling back to the full path string for root directories (such as `/` or `C:\`).
- **Abbreviation**: Titles longer than `TAB_TITLE_MAX_CHARS` (`18` Unicode characters) are truncated cleanly on a char boundary and suffixed with `...`.
- **Width & Wrapping**: Each tab is capped at `160 px` (`TAB_MAX_WIDTH`) with clipping enabled. When tabs exceed the panel width, `Row::wrap()` wraps them onto multiple rows.
- **Styling**: `tab_bar_style` and `tab_item_style` (`crates/sought-ui/src/theme.rs`) distinguish the active tab, whether its panel is focused, and drag-hover targets.

### Mouse & Keyboard Controls

| Action | Trigger |
| --- | --- |
| Switch to a tab | Left-click the tab title (also focuses that panel) |
| Open new tab (duplicate of active tab's folder) | Click `+`, middle-click or double-click empty tab bar space, or press `Ctrl+T` |
| Close a tab | Click `×` (shown when > 1 tab and unlocked), middle-click or double-click the tab, use the tab context menu, or press `Ctrl+W` |
| Open tab context menu | Right-click a tab (`Close tab`, `Lock tab` / `Unlock tab`) |
| Cycle to next tab (wraps) | `Ctrl+Tab` |
| Cycle to previous tab (wraps) | `Ctrl+Shift+Tab` |
| Navigate backward / forward in tab directory history | `Ctrl/Cmd+Left` / `Ctrl/Cmd+Right` (or `cd -1`, `cd -2`, ... in the command line) |
| Show tab directory history dropdown | Click `▾` at the right margin of the breadcrumb bar |
| Switch focus between left and right panels | Plain `Tab` |

Notes:
- New tabs are inserted immediately **after** the active tab (`active + 1`) and focused right away.
- The last remaining tab in a panel cannot be closed (`TabGroup::close` is a no-op when `tabs.len() <= 1`).
- Locking a tab renders its title in **bold**, hides its `×` button, and disables closing it via `Ctrl+W`, middle-click, double-click, or the context menu (`TabGroup::close` is a no-op when `locked` is `true`).
- When `[file_browsing] prevent_locked_tab_navigation = true` in `config.toml`, locked tabs also block directory changes (entering folders, `..`, breadcrumbs, history, and `cd`) and display a **Tab is locked** notice popup. Reloading the current directory and opening folders in new tabs remain allowed.
- Middle-clicks on a tab are captured by the tab's own `mouse_area`, so middle-clicking the sole remaining tab does not bubble up to open a new tab on the bar.
- Context menu items can also open a folder in a new tab via `Sought::open_path_in_new_tab`.
- During drag-and-drop, hovering over a tab emits `TabDragHover` / `TabDragLeave`; dwelling for `350 ms` (`TAB_HOVER_DWELL` in `crates/sought-ui/src/app/dnd.rs`) switches to that tab.

---

## 2. State Management (`crates/sought-ui/src/app/panel.rs`)

Each panel owns a `TabGroup`:

```rust
pub struct TabGroup {
    pub tabs: Vec<PanelState>,
    pub active: usize,
}
```

`TabGroup` maintains the invariant `tabs.len() >= 1` and `active < tabs.len()`.

Each tab is an independent `PanelState` with its own:
- Stable numeric `id` (used to route async directory loads and MIME/icon results to the right tab even after tabs are inserted or closed)
- Filesystem handle (`Arc<dyn FileSystem>`), `cwd`, entries (`all_entries`, `entries`), `sort`, `cursor`, `marked`, and quick-filter state (`filter`, `filter_active`)
- Directory navigation history (`DirHistory`: ordered `entries` capped at `MAX_TAB_HISTORY = 50` plus current `index`, duplicated when opening a duplicate tab and restored from `session.toml`)
- Directory request and listing status, viewport icon cancellation, error message (`error`), and scroll position (`scroll_y`, `viewport_height`)

Key operations on `TabGroup`:
- **`from_session(fs, session, default_path, scroll_id)`**: Creates one `PanelState` per saved path (or a single default tab if the session is missing or empty) and clamps `active` to a valid index.
- **`open_duplicate(scroll_id)`**: Clones the active tab's `fs`, `cwd`, `entries`, and `sort` into a new tab at `active + 1`, focuses it, and returns its `id` so the caller can trigger a background refresh.
- **`open_path(path, scroll_id)`**: Opens a new empty tab at `path` at `active + 1`, focuses it, and returns its `id` for async loading.
- **`close(idx)`**: Refuses to close the last tab or a locked tab; cancels any in-flight background MIME sniffing for the closed tab and adjusts `active` to stay in bounds.
- **`toggle_lock(idx)`**: Toggles a tab's `locked` flag (persisted to `session.toml`).
- **`cycle_next()` / `cycle_prev()`**: Moves `active` modulo `tabs.len()`.
- **`to_session()`**: Exports `{ active, tabs: cwds, locked, history, sort }` as a `PanelSession`.

Switching or closing tabs calls `restore_tab_scroll` to sync the panel's `scrollable` widget to the newly active tab's saved `scroll_y`.

---

## 3. Session Persistence (`crates/sought-config/src/session.rs`)

Open tabs are stored separately from user settings in `session.toml`, located alongside `config.toml`:

| Platform | Path |
| --- | --- |
| **Linux** | `$XDG_CONFIG_HOME/sought/session.toml` (defaults to `~/.config/sought/session.toml`) |
| **macOS** | `~/Library/Application Support/sought/session.toml` |
| **Windows** | `%APPDATA%\sought\session.toml` |

### Schema

```toml
[left]
active = 0
tabs = ["/home/user", "/home/user/projects"]
locked = [0]

[[left.history]]
entries = ["/home/user"]
index = 0

[[left.history]]
entries = ["/home/user", "/home/user/projects", "/home/user/docs"]
index = 1

[[left.sort]]
key = "name"
order = "asc"

[[left.sort]]
key = "size"
order = "desc"

[right]
active = 1
tabs = ["/", "/tmp"]
```

`locked` holds zero-based indices of locked tabs and is omitted when empty. `history` and `sort` are parallel to `tabs` (`history[i]` stores the visited directory list and current index for `tabs[i]`; `sort[i]` stores `key` — `"name"` | `"ext"` | `"size"` | `"date"` | `"attr"` — and `order` — `"asc"` | `"desc"` for `tabs[i]`) and are omitted when empty. If a saved history entry at `index` does not match the restored tab path, that tab's history resets cleanly to `[cwd]`. Missing `sort` entries default to `name` ascending. `SessionState`, `PanelSession`, `TabHistorySession`, and `TabSortSession` all derive `#[serde(default)]`, so missing or partial tables fall back to empty defaults cleanly.

### Typed saved locations

Existing local tab and history strings still load. The session can also store versioned records for a remote or device root and its sequence of mounted entries. Each saved layer has a provider ID, source path components and an optional entry disambiguator. Provider components use byte arrays so neither the native path parser nor a display label can change their meaning. Native names that cannot be represented as text use a tagged Unix byte or Windows UTF-16 record.

Mounted records require explicit `layers` and `path` fields. A layer with explicit byte transforms uses a version 2 record with those provider IDs in execution order. With no transforms, records still use version 1. An empty layer list and empty path record describe the provider root. An omitted or malformed field keeps the slot unavailable so an incomplete record cannot silently point to a different directory. Tables for newer versions are preserved as opaque data for future migration. Invalid version 1 records keep their slot and version, and other tabs retain their order and state.

Valid locators for unavailable providers stay in their tabs, and their display labels are never passed to the local filesystem. To leave one of these tabs, choose a local drive or local history entry. The current tab switches providers only after that directory loads successfully. Middle-clicking a local drive opens it in a new tab and preserves the unavailable tab. Navigation inside mounted providers is covered by #77.

### Storage Trait & Implementations

```rust
pub trait SessionStore: Send + Sync {
    fn load(&self) -> Result<Option<SessionState>, String>;
    fn save(&self, session: &SessionState) -> Result<(), String>;
}
```

| Implementation | Purpose |
| --- | --- |
| `TomlSessionStore` | Default production backend reading/writing `<config_dir>/sought/session.toml`. Returns `Ok(None)` if the file does not exist yet. |
| `MemorySessionStore` | Thread-safe in-memory store (`Arc<Mutex<Option<SessionState>>>`) injected via `AppDeps` in hermetic E2E tests and headless screenshot generation. |
| `NullSessionStore` | No-op fallback used when no OS config directory is available. |

### Save & Restore Lifecycle

- **Startup**: `Sought::from_deps` loads the saved session via `deps.session_store.load()`. If loading fails (for example, corrupt TOML), a warning is logged to `stderr` and default starting directories are used instead.
- **Initial loading**. Restored tabs read directories in bounded background pages. The first page becomes usable immediately. The footer reports the count so far while the directory is loading.
- **Refresh**. The tab keeps its current snapshot until a replacement listing completes. A failed refresh keeps the old rows and displays the provider error. A watch event marks that snapshot stale and cancels any in-flight listing for the same location before the debounced refresh. Hidden tabs refresh on activation.
- **Partial results**. A failed page leaves rows visible with an incomplete or stale status and the provider's error. Revoked access clears the listing and shows an unavailable state. Escape, when the panel has focus, cancels the load and leaves any published pages marked incomplete.
- **Sorting and selection**. Newly listed rows join the current sort. The cursor, marks and scroll anchor follow provider paths across pages. Search and filter settings remain active as more rows arrive.
- **Missing folders**: Restored tabs whose folders no longer exist on disk are **kept** rather than dropped or redirected; the read error is displayed inside that tab so the user can see what went missing or navigate elsewhere.
- **Auto-saving**: `Sought::persist_session()` snapshots both `TabGroup`s into a `SessionState` and writes it off the UI thread using `spawn_blocking`, reporting completion via `Message::SessionSaved`. It is triggered whenever tabs are opened, closed, switched, or cycled, and when a navigation first displays the new directory.

---

## 4. Testing

- **Unit tests**:
  - `crates/sought-config/src/session.rs`: TOML round-trip, partial TOML defaults, and `TomlSessionStore` write/reload in a temporary directory.
  - `crates/sought-ui/src/app/panel.rs`: `TabGroup` open/close/cycle, last-tab guard, index adjustment, and session export/restore (including out-of-bounds `active` clamping).
  - `crates/sought-ui/src/ui/panel.rs`: `tab_title` folder extraction, root paths, exact-length boundary, and Unicode-safe `...` truncation.
- **Hermetic E2E tests**: Inject `MemorySessionStore` via `AppDeps` so tests never touch `~/.config/sought/session.toml`.

### Mounted locations

A tab holds a live provider mount alongside its saved locator. Navigation resolves the locator on a worker and replaces the tab only after its directory opens successfully. The breadcrumb line includes the host or provider root, the archive boundaries, and the current folder. At an archive root, Backspace or the parent row returns to the backing directory and selects the source entry when its identity still matches.

Enter opens containers whose registered provider opts in. **Open as archive** explicitly requests mounting from the context menu. A failed container open reports the provider error in the original tab. The tab's history preserves mounted layers even when two directories have the same provider path.

The visible saved tabs resolve during startup. An inactive mounted tab resolves on activation. Reload retries an unavailable saved location. Restoration and ordinary navigation always use ordinary access.

| Action | Mounted-tab behavior |
| --- | --- |
| Enter on a container | Probes the selected entry and opens the namespace if the provider opts in. |
| Open as archive | Explicitly requests a mount, including files whose default action is to open locally. |
| Backspace at a layer root | Resolves the parent location and selects the archive entry by its saved identity if it still exists. |
| Click an earlier layer breadcrumb | Drops the layers after that boundary and opens the selected namespace root. |
| Previous or next directory | Resolves the saved history slot, even when its visible path is shared by another mount. |
| Duplicate tab | Shares the ordinary live mount and copies the locator and history. Navigation on either tab updates only that tab. |
| Reload an unavailable location | Tries the same saved locator again and surfaces the provider's error if it remains unavailable. |

A provider path is meaningful only in its namespace. Two archives can both expose a root named `/` and a file named `same.txt`. A history or breadcrumb target identifies the layer chain in addition to the provider path. Listing results are associated with the originating tab and generation, so resolving a location after its tab closes has no effect.
