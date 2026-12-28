<p align="center">
  <img src="docs/sought.svg" alt="sought icon" width="96" height="96" />
</p>

<h1 align="center">sought</h1>

<p align="center">
  A cross-platform, keyboard-centered dual-panel file browser built in Rust with <code>iced</code>.
</p>

## Screenshots

![Main dual-panel view](docs/screenshots/main-split.png)

## Core Principles

- **Dual-panel, keyboard-first workflow** — Navigate, mark, filter, and operate on files side by side without leaving the keyboard (`F3` view, `F4` edit, `F5` copy, `F6` move, `F7` new folder, `Shift+F4` new file, `F9` terminal, `Space` / right-click mark).
- **Non-blocking and safe file operations** — Copy and move run on background threads with streaming progress and cancellation. Operations refuse to silently overwrite existing files and guard against copying or moving a directory into itself.
- **Native desktop feel** — Follows the host theme and retrieves native OS file/folder icons on Linux (Freedesktop/KDE), Windows (`SHGetFileInfoW`), and macOS (`NSWorkspace`), with real OS windows for dialogs, options, properties, and progress.
- **Cleanly decoupled architecture** — Filesystem access (`sought-fs`), configuration (`sought-config`), and theming (`sought-theme`) are independent of the GUI crate (`sought-ui`), making new backends and tests straightforward.
- **Human-readable configuration** — Settings live in a simple TOML file (`config.toml`) with sensible defaults and non-fatal validation for unknown keys.

## Building & Running

Make sure to run in release mode for performance reasons:
```bash
cargo run -r -p sought-ui
```

The app tries to retrieve file icons from the OS first.
If that fails, it may use bundled icons from [papirus-icon-theme](https://github.com/PapirusDevelopmentTeam/papirus-icon-theme).
To reduce executable size, bundling the icon pack is optional:
```bash
cargo run -p sought-ui --features papirus-icons
```

## Testing & Screenshots

Run the full unit and end-to-end test suite (runs completely in memory against `MockFs` without touching local files):

```bash
cargo test --workspace
```

Regenerate the main-screen screenshots (`docs/screenshots/main-dark.png` and `docs/screenshots/main-light.png`):

```bash
cargo run -p sought-ui --example screenshots --features papirus-icons
```

## Documentation

- [Architecture & Developer Guide](docs/architecture.md)
- [Configuration](docs/configuration.md)
- [OS Icon Retrieval](docs/icons.md)

