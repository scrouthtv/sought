use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// Abstract external application and terminal launcher so E2E tests can verify
/// launch actions without spawning real OS processes.
pub trait Launcher: Send + Sync {
    fn view_file(&self, path: &Path) -> Result<(), String>;
    fn open_with(&self, app: &str, path: &Path) -> Result<(), String>;
    fn edit_file(&self, path: &Path) -> Result<(), String>;
    fn open_terminal(&self, cwd: &Path) -> Result<(), String>;
}

/// Production launcher that delegates to OS applications and terminals.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemLauncher;

impl Launcher for SystemLauncher {
    fn view_file(&self, path: &Path) -> Result<(), String> {
        view_file(path)
    }

    fn open_with(&self, app: &str, path: &Path) -> Result<(), String> {
        open_with(app, path)
    }

    fn edit_file(&self, path: &Path) -> Result<(), String> {
        edit_file(path)
    }

    fn open_terminal(&self, cwd: &Path) -> Result<(), String> {
        open_terminal(cwd)
    }
}

/// Recorded launch invocation captured by [`MockLauncher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchEvent {
    View(PathBuf),
    OpenWith { app: String, path: PathBuf },
    Edit(PathBuf),
    Terminal(PathBuf),
}

/// In-memory [`Launcher`] for tests that records calls without spawning processes.
#[derive(Debug, Clone, Default)]
pub struct MockLauncher {
    events: Arc<Mutex<Vec<LaunchEvent>>>,
}

impl MockLauncher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> Vec<LaunchEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn take_events(&self) -> Vec<LaunchEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

impl Launcher for MockLauncher {
    fn view_file(&self, path: &Path) -> Result<(), String> {
        self.events
            .lock()
            .unwrap()
            .push(LaunchEvent::View(path.to_path_buf()));
        Ok(())
    }

    fn open_with(&self, app: &str, path: &Path) -> Result<(), String> {
        if app.trim().is_empty() {
            return Err("No application command specified".to_string());
        }
        self.events.lock().unwrap().push(LaunchEvent::OpenWith {
            app: app.to_string(),
            path: path.to_path_buf(),
        });
        Ok(())
    }

    fn edit_file(&self, path: &Path) -> Result<(), String> {
        self.events
            .lock()
            .unwrap()
            .push(LaunchEvent::Edit(path.to_path_buf()));
        Ok(())
    }

    fn open_terminal(&self, cwd: &Path) -> Result<(), String> {
        self.events
            .lock()
            .unwrap()
            .push(LaunchEvent::Terminal(cwd.to_path_buf()));
        Ok(())
    }
}

/// Open a file using the OS default application (`Enter`).
pub fn view_file(path: &Path) -> Result<(), String> {
    open::that_detached(path).map_err(|err| format!("Cannot view '{}': {err}", path.display()))
}

/// Open a path using a user-specified application command (`Open with`).
pub fn open_with(app: &str, path: &Path) -> Result<(), String> {
    let mut parts = app.split_whitespace();
    let Some(program) = parts.next() else {
        return Err("No application command specified".to_string());
    };
    let mut cmd = Command::new(program);
    for arg in parts {
        cmd.arg(arg);
    }
    cmd.arg(path);
    spawn_detached(&mut cmd).map_err(|err| format!("Cannot launch '{program}': {err}"))
}

/// Open a file in the user's configured or platform default editor (`F4` / `Shift+F4`).
pub fn edit_file(path: &Path) -> Result<(), String> {
    if let Some(editor) = std::env::var_os("VISUAL")
        .or_else(|| std::env::var_os("EDITOR"))
        .and_then(|v| {
            let s = v.to_string_lossy().trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        })
    {
        if is_tui_editor(&editor) {
            return spawn_editor_in_terminal(&editor, path);
        }
        return spawn_detached(Command::new(&editor).arg(path))
            .map_err(|err| format!("Cannot launch editor '{editor}': {err}"));
    }

    #[cfg(target_os = "linux")]
    {
        for candidate in ["kate", "kwrite"] {
            if spawn_detached(Command::new(candidate).arg(path)).is_ok() {
                return Ok(());
            }
        }
        open::that_detached(path).map_err(|err| format!("Cannot edit '{}': {err}", path.display()))
    }

    #[cfg(target_os = "windows")]
    {
        spawn_detached(Command::new("notepad").arg(path))
            .map_err(|err| format!("Cannot launch notepad: {err}"))
    }

    #[cfg(target_os = "macos")]
    {
        spawn_detached(Command::new("open").arg("-t").arg(path))
            .map_err(|err| format!("Cannot open editor: {err}"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        open::that_detached(path).map_err(|err| format!("Cannot edit '{}': {err}", path.display()))
    }
}

/// Open a terminal emulator in `cwd` (`F9`).
pub fn open_terminal(cwd: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let mut candidates: Vec<String> = Vec::new();
        if let Some(term) = std::env::var_os("TERMINAL") {
            let s = term.to_string_lossy().trim().to_string();
            if !s.is_empty() {
                candidates.push(s);
            }
        }
        for name in [
            "konsole",
            "x-terminal-emulator",
            "alacritty",
            "kitty",
            "wezterm",
            "gnome-terminal",
            "xterm",
        ] {
            candidates.push(name.to_string());
        }

        for term in candidates {
            let mut cmd = Command::new(&term);
            cmd.current_dir(cwd);
            if spawn_detached(&mut cmd).is_ok() {
                return Ok(());
            }
        }
        Err("No supported terminal emulator found".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        if spawn_detached(Command::new("wt").arg("-d").arg(cwd)).is_ok() {
            return Ok(());
        }
        spawn_detached(Command::new("cmd").args(["/C", "start", "cmd"]).current_dir(cwd))
            .map_err(|err| format!("Cannot launch terminal: {err}"))
    }

    #[cfg(target_os = "macos")]
    {
        spawn_detached(Command::new("open").args(["-a", "Terminal"]).arg(cwd))
            .map_err(|err| format!("Cannot launch Terminal: {err}"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        Err("Opening a terminal is not supported on this platform".to_string())
    }
}

fn is_tui_editor(editor: &str) -> bool {
    let bin = Path::new(editor)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(editor);
    matches!(
        bin,
        "vi" | "vim" | "nvim" | "nano" | "hx" | "helix" | "micro" | "emacs" | "joe" | "ne"
    )
}

fn spawn_editor_in_terminal(editor: &str, path: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let mut candidates: Vec<String> = Vec::new();
        if let Some(term) = std::env::var_os("TERMINAL") {
            let s = term.to_string_lossy().trim().to_string();
            if !s.is_empty() {
                candidates.push(s);
            }
        }
        for name in [
            "konsole",
            "x-terminal-emulator",
            "alacritty",
            "kitty",
            "xterm",
        ] {
            candidates.push(name.to_string());
        }

        for term in candidates {
            let mut cmd = Command::new(&term);
            cmd.arg("-e").arg(editor).arg(path);
            if spawn_detached(&mut cmd).is_ok() {
                return Ok(());
            }
        }
        Err(format!("No terminal found to launch '{editor}'"))
    }

    #[cfg(not(target_os = "linux"))]
    {
        spawn_detached(Command::new(editor).arg(path))
            .map_err(|err| format!("Cannot launch editor '{editor}': {err}"))
    }
}

fn spawn_detached(cmd: &mut Command) -> std::io::Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}
