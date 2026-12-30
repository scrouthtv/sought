# Command Palette / Quick Run

The Command Palette is a top-centered, in-window floating overlay for fast keyboard-first folder navigation and action execution, with live fuzzy filtering, fasd-inspired frecency ranking, and discoverable keybinding hints.

---

## 1. Shortcuts & Interactions

| Trigger | Behavior |
| --- | --- |
| `Ctrl+Shift+P` (`⌘⇧P` on macOS) | Open palette in **Actions** category (or switch to Actions if already open) |
| `Ctrl+Space` (all platforms) | Open palette in **Folders** category (or switch to Folders if already open) |
| Toolbar **Command Palette** button | Open palette in **All** category |
| `Tab` / `Shift+Tab` | Cycle categories (`All` ↔ `Folders` ↔ `Actions`) |
| `↑` / `↓` / `PageUp` / `PageDown` / `Home` / `End` | Navigate enabled results (unavailable actions are automatically skipped) |
| `Enter` / Left-click | Execute action, or open folder in the active panel |
| `Ctrl+Enter` (`⌘Enter` on macOS) / Middle-click | Open folder in a new tab in the active panel |
| `Escape` / Click outside backdrop | Dismiss palette in a single keypress and return focus to the active panel |

---

## 2. Categories & Action Availability

- **All**: Interleaves matching folders and actions; visited folders and actions share the top tier above OS indexer hits.
- **Folders**: Shows visited folders, seeded folders (open tabs, tab history, mounted drives, and OS user dirs on local filesystems), and asynchronous OS indexer hits.
- **Actions**: Lists built-in `sought` actions across File, Edit, Mark, Navigation, Tabs, View, Sort, and App groups, each displaying its platform-accurate keybinding hint pill when bound.
  - Context-dependent actions that are currently unavailable (e.g. `Rename...` or `Delete...` when the cursor is on `..`, `Close Tab` with a single tab, or `Navigate Back` with no back history) remain visible in a dimmed/disabled state so users can still learn their shortcuts, and are skipped by keyboard cursor navigation.

---

## 3. Frecency & Fuzzy Matching (`crates/sought-palette`)

Core matching, ranking, and OS folder indexing live in the GUI-free `sought-palette` crate:

- **fasd-style Frecency (`frecency.rs`)**: Tracks `(rank, last_accessed)` for both visited folders (capped at 500) and executed actions (capped at 128).
  - Score = `rank × age_weight`, where `age_weight` is `4.0` (`< 1h`), `2.0` (`< 1d`), `0.5` (`< 1w`), and `0.25` (older).
  - When total rank exceeds `9000.0`, all ranks age by `× 0.9` and entries below `1.0` are dropped.
  - Persisted automatically in `session.toml` (`[[folder_frecency]]` and `[[action_frecency]]`) via `CoalescedWriter<dyn SessionStore>`.
  - Directory visits are recorded on `Navigate`, `GoUp`, and `History` loads (not `Reload`, so refreshes do not inflate folder rank).
- **Fuzzy Matcher (`fuzzy.rs`)**: Case-insensitive multi-token + subsequence matcher rewarding exact matches, prefixes, path/word boundaries, consecutive character runs, and basename hits.
- **Tiered Folder Ranking**: `Visited > Seeded > Indexer`, ensuring folders you have actually visited always outrank unvisited OS indexer matches.

---

## 4. Cross-Platform OS Folder Indexer (`FolderIndexer`)

Unvisited folders on local filesystems are discovered asynchronously off the UI thread (`spawn_blocking`) after a 140 ms debounce for queries of 2+ characters, guarded by generation and `Arc<AtomicBool>` cancellation:

| Platform | Backend |
| --- | --- |
| Linux | `plocate` (`--ignore-case --existing`), falling back to `mlocate` / `locate`, filtered to directories |
| macOS | Spotlight `mdfind` (`kMDItemContentType == "public.folder"`) |
| Windows | Everything CLI (`es.exe /ad -i`) when available on `PATH` |

The indexer is injected through `AppDeps::folder_indexer` (`SystemFolderIndexer` in production, `NoopFolderIndexer` / `MockFolderIndexer` in hermetic tests and screenshots) and is only queried when `fs.local_path(&cwd).is_some()`.
