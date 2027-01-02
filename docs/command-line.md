# Command Line

`sought` includes an interactive command line bar at the bottom of the main window for running third-party programs and built-in commands directly in the active panel's working directory.

---

## 1. Architecture (`crates/sought-console` & `crates/sought-ui`)

GUI-free console logic lives in the dedicated `crates/sought-console` crate (zero `iced`/GUI dependencies):

- **`struct Console`**: Encapsulates input text, focus state, deduplicated command history (capped at `MAX_COMMAND_HISTORY = 200`), history navigation cursor/draft, session-scoped `env` (`BTreeMap<String, String>`), current `ConsoleOutput`, and a generation `run_id` to ignore stale completions.
- **Tokenizer & parser**: `tokenize_command` (single quotes, double quotes, backslash escapes) and `parse_command` → `ParsedCommand`. Shell chaining/redirection operators (`|`, `;`, `>`, `<`, `&&`) fall through to the OS shell as `ParsedCommand::External`.
- **Built-in help metadata**: `BUILTIN_HELP` provides the canonical list of built-in names, usage strings, and descriptions rendered in the native **Command Line Help** popup window (`command_help_window`).
- **`cd` resolution**: `resolve_cd_target` handles bare `cd` (home directory), `~` / `~/...`, `-` (previous directory per tab), and relative/absolute paths without touching the host OS filesystem. `parse_cd_history_offset` parses `-1`, `-2`, ... to jump backward in the active tab's directory history without truncating forward history.
- **Shell & terminal helpers**: Pure cross-platform builders (`build_shell_invocation`, `build_terminal_command_wrapper`, `shell_escape_posix`) reused by `crates/sought-ui/src/launcher.rs`.

The `iced` integration layer lives in `crates/sought-ui/src/app/command.rs`, `crates/sought-ui/src/ui/chrome.rs` (`view_console_bar`, `view_command_help_window`), and `crates/sought-ui/src/launcher.rs` (`Launcher::run_command`, `Launcher::run_command_in_terminal`).

---

## 2. Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `>` | Focus the command line (normalized from `modified_key`/`text` so layouts like German QWERTZ `Shift+<` and US `Shift+.` work consistently). |
| Any ASCII letter (`a-z` / `A-Z`) | Controlled by `[file_browsing].direct_typing_action`: `"none"` (default) does nothing; `"command_prompt"` focuses the command line and inserts that letter; `"quick_search_filter"` opens quick filtering and inserts that letter. Quick filtering always takes priority when active. |
| `Enter` | Submit the current command and return focus to the active panel. |
| `Escape` | Return focus to the active panel (or close the **Command Line Help** popup when focused). |
| `Up` / `Down` | Navigate command history, preserving any unsaved draft text when stepping back to the bottom. |

---

## 3. Built-in Commands

| Command | Usage | Description |
| --- | --- | --- |
| `cd` | `cd [path \| ~ \| - \| -N]` | Change the active panel directory (works on non-local `FileSystem` backends too; bare `cd` goes home on local backends; `-1`, `-2`, ... move backward in the active tab's directory history without truncating forward entries). |
| `pwd` | `pwd` | Print the active panel working directory in the inline output strip. |
| `export` | `export [KEY=VALUE]` | List or set session-scoped environment variables passed to commands executed from the command line. |
| `unset` | `unset KEY` | Remove a session-scoped environment variable. |
| `refresh` / `reload` | `refresh \| reload` | Reload the active panel directory. |
| `history` | `history` | Show numbered recent command history in the inline output strip. |
| `clear` / `cls` | `clear \| cls` | Dismiss the inline output strip. |
| `help` | `help` | Open the native **Command Line Help** popup window. |
| `exit` / `quit` | `exit \| quit` | Close `sought`. |

---

## 4. Executing Third-Party Programs

Commands that are not built-ins (or contain shell operators such as `|`, `;`, `>`, `<`, `&&`) are executed via the OS shell:

- **Unix (Linux / macOS)**: `$SHELL -c <command>` (falling back to `/bin/sh -c`).
- **Windows**: `cmd /C <command>`.

All external command execution is:
- **Guarded by `fs.local_path(&cwd)`**: On non-local `FileSystem` backends, `sought` displays `"External commands require a local filesystem"` without invoking `Launcher`.
- **Dispatched off the UI thread** via `spawn_blocking` and abstracted behind `Launcher` (`SystemLauncher` in production, `MockLauncher` in hermetic E2E tests).

### Inline Output Strip (`execution_mode = "inline"`, default)
Captures stdout, stderr, and exit code and displays them in a scrollable monospace strip directly above the command bar. Matching panels (`Arc::ptr_eq(&tab.fs, &reload_fs) && tab.cwd == reload_cwd`) auto-reload when the command finishes.

The inline output strip (and any unsaved command line input) clears automatically when:
- Clicking the dismiss (`×`) button or running `clear` / `cls` (clears output).
- Changing directories (`cd`, `Enter`, `Backspace`, single/double click, breadcrumbs).
- Switching the active panel side (`Tab`, clicking the opposite panel).
- Starting a file operation (copy/move progress window clears output).

### External Terminal (`execution_mode = "external_terminal"`)
Opens a new terminal emulator in the active panel's `cwd` with session `env` variables applied and keeps the terminal open after the command exits so output remains readable. A brief status line confirms the launch in the command bar strip.

---

## 5. Configuration & Session Persistence

Configured under `[command_line]` in `config.toml` (see [Configuration](configuration.md)):

```toml
[command_line]
execution_mode = "inline"   # "inline" | "external_terminal"
```

Direct-typing behavior in an active panel is configured under `[file_browsing].direct_typing_action` (`"none"` | `"command_prompt"` | `"quick_search_filter"`).

Command history is persisted under `command_history` in `session.toml` (deduplicated move-to-end, capped at 200 entries).

Mounted tabs resolve relative `cd` using the provider's components and separator. `cd ..` at a layer root returns to the backing directory, and `cd -` and history offsets can cross mount boundaries. Directory checks and saved-location resolution run on a worker and apply to the originating tab and generation.

- A relative mounted path starts at the active directory's saved components.
- A leading provider separator starts at the current namespace root.
- A failed resolution leaves the panel on its current directory and reports the error in the command output.
- External commands still require the selected provider to expose a usable native directory.

Parent segments can leave an archive layer within a longer path. For example, from a folder one level below an archive root, `cd ../..` returns to the backing directory. If resolving the backing directory fails, the error appears in the console.
