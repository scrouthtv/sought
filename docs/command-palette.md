# Command Palette / Quick Run

The Command Palette is a top-centered, in-window floating overlay for fast keyboard-first folder navigation, file search, and action execution, with live fuzzy filtering, exact bold match highlighting, fasd-inspired frecency ranking, and discoverable keybinding hints.

---

## 1. Shortcuts & Interactions

| Trigger | Behavior |
| --- | --- |
| `Ctrl+P` (`⌘P` on macOS) | Open palette in **Files** category (or switch to Files if already open) |
| `Ctrl+Shift+P` (`⌘⇧P` on macOS) | Open palette in **Actions** category (or switch to Actions if already open) |
| `Ctrl+Space` (all platforms) | Open palette in **Folders** category (or switch to Folders if already open) |
| Toolbar **Command Palette** button | Open palette in **All** category |
| `Tab` / `Shift+Tab` | Cycle categories (`All` ↔ `Folders` ↔ `Files` ↔ `Actions`) |
| `↑` / `↓` / `PageUp` / `PageDown` / `Home` / `End` | Navigate enabled results (unavailable actions are automatically skipped); highlighting a file that exists in any open tab brings that tab up and selects it live |
| `Enter` / Left-click | Execute action, open folder in active panel, or open file with default viewer (falls back to previewer on non-local FS) |
| `F3` | Preview the highlighted file result in `sought`'s built-in previewer |
| `Ctrl+Enter` (`⌘Enter` on macOS) / Middle-click | Open folder in a new tab, or reveal a file in a new tab on the active panel |
| `Escape` / Click outside backdrop | Dismiss palette in a single keypress and return focus to the active panel |

---

## 2. Categories & Ranking

- **All**: Interleaves matching folders, files, and actions; visited folders, opened files, and actions share the top tier above OS indexer hits.
- **Folders**: Visited folders (`folder_frecency`) → seeded folders (open tabs, tab history, mounted drives, OS user dirs on local FS) → OS indexer hits.
- **Files**: Opened files (`file_frecency`) → seen files (open tabs + in-memory 5,000-entry LRU cache, never persisted) → OS indexer hits.
- **Actions**: Lists built-in `sought` actions across File, Edit, Mark, Navigation, Tabs, View, Sort, and App groups, each displaying its platform-accurate keybinding hint pill when bound. Unavailable actions remain visible in a dimmed/disabled state and are skipped by keyboard cursor navigation.

---

## 3. Frecency & Fuzzy Matching (`crates/sought-palette`)

- **fasd-style Frecency (`frecency.rs`)**: Tracks `(rank, last_accessed)` for visited folders (capped at 500), opened files (capped at 500), and executed actions (capped at 128).
  - Score = `rank × age_weight`, where `age_weight` is `4.0` (`< 1h`), `2.0` (`< 1d`), `0.5` (`< 1w`), and `0.25` (older).
  - When total rank exceeds `9000.0`, all ranks age by `× 0.9` and entries below `1.0` are dropped.
  - Persisted automatically in `session.toml` (`[[folder_frecency]]`, `[[file_frecency]]`, `[[action_frecency]]`) via `CoalescedWriter<dyn SessionStore>`.
  - Directory visits are recorded on `Navigate`, `GoUp`, and `History` loads (not `Reload`).
  - File opens are recorded on `Enter`, `F3` preview, `F4` edit, `Open with...`, and Command Palette file activation.
- **Fuzzy Matcher (`fuzzy.rs`)**: Case-insensitive multi-token + subsequence matcher rewarding exact matches, prefixes, path/word boundaries, consecutive character runs, and basename hits.
- **Tiered Ranking**: `Visited/Opened > Seeded/Seen > Indexer`.

---

## 4. Cross-Platform OS Path Indexer (`PathIndexer`)

Unvisited folders and files on local filesystems are discovered asynchronously off the UI thread (`spawn_blocking`) after a 140 ms debounce for queries of 2+ characters, guarded by generation and `Arc<AtomicBool>` cancellation:

| Platform | Backend |
| --- | --- |
| Linux | `plocate` (`--ignore-case --existing`), falling back to `mlocate` / `locate` (single pass for `IndexScope::Both`) |
| macOS | Spotlight `mdfind` |
| Windows | Everything CLI (`es.exe`) when available on `PATH` |

Injected through `AppDeps::path_indexer` (`SystemPathIndexer` in production, `NoopPathIndexer` / `MockPathIndexer` in hermetic tests and screenshots) and only queried when `fs.local_path(&cwd).is_some()`.
