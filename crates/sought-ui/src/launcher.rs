pub use sought_apps::{LaunchContext, LaunchOutcome};
pub use sought_console::CommandOutput;
#[cfg(any(target_os = "macos", test))]
use sought_console::shell_escape_posix;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// Abstract external application and terminal launcher so E2E tests can verify
/// launch actions without spawning real OS processes.
pub trait Launcher: Send + Sync {
    fn view_file(&self, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String>;
    fn open_with(
        &self,
        app: &str,
        path: &Path,
        ctx: &LaunchContext,
    ) -> Result<LaunchOutcome, String>;
    fn edit_file(&self, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String>;
    fn open_terminal(&self, cwd: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String>;
    fn run_command(
        &self,
        command: &str,
        cwd: &Path,
        env: &[(String, String)],
    ) -> Result<CommandOutput, String>;
    fn run_command_in_terminal(
        &self,
        command: &str,
        cwd: &Path,
        env: &[(String, String)],
    ) -> Result<(), String>;
}

/// Production launcher that delegates to OS applications and terminals.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemLauncher;

impl Launcher for SystemLauncher {
    fn view_file(&self, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
        view_file(path, ctx)
    }

    fn open_with(
        &self,
        app: &str,
        path: &Path,
        ctx: &LaunchContext,
    ) -> Result<LaunchOutcome, String> {
        open_with(app, path, ctx)
    }

    fn edit_file(&self, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
        edit_file(path, ctx)
    }

    fn open_terminal(&self, cwd: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
        open_terminal(cwd, ctx)
    }

    fn run_command(
        &self,
        command: &str,
        cwd: &Path,
        env: &[(String, String)],
    ) -> Result<CommandOutput, String> {
        run_command(command, cwd, env)
    }

    fn run_command_in_terminal(
        &self,
        command: &str,
        cwd: &Path,
        env: &[(String, String)],
    ) -> Result<(), String> {
        run_command_in_terminal(command, cwd, env)
    }
}

/// Recorded launch invocation captured by [`MockLauncher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchEvent {
    View(PathBuf),
    OpenWith { app: String, path: PathBuf },
    Edit(PathBuf),
    Terminal(PathBuf),
    RunCommand {
        command: String,
        cwd: PathBuf,
        env: Vec<(String, String)>,
    },
    RunCommandInTerminal {
        command: String,
        cwd: PathBuf,
        env: Vec<(String, String)>,
    },
}

/// In-memory [`Launcher`] for tests that records calls without spawning processes.
#[derive(Debug, Clone, Default)]
pub struct MockLauncher {
    events: Arc<Mutex<Vec<LaunchEvent>>>,
    contexts: Arc<Mutex<Vec<LaunchContext>>>,
    next_command_result: Arc<Mutex<Option<Result<CommandOutput, String>>>>,
    next_outcome: Arc<Mutex<LaunchOutcome>>,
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

    pub fn contexts(&self) -> Vec<LaunchContext> {
        self.contexts.lock().unwrap().clone()
    }

    pub fn set_next_outcome(&self, outcome: LaunchOutcome) {
        *self.next_outcome.lock().unwrap() = outcome;
    }

    /// Configure the result returned by the next [`Launcher::run_command`] call.
    pub fn set_next_command_result(&self, result: Result<CommandOutput, String>) {
        *self.next_command_result.lock().unwrap() = Some(result);
    }
}

impl Launcher for MockLauncher {
    fn view_file(&self, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
        self.events
            .lock()
            .unwrap()
            .push(LaunchEvent::View(path.to_path_buf()));
        self.contexts.lock().unwrap().push(ctx.clone());
        Ok(self.next_outcome.lock().unwrap().clone())
    }

    fn open_with(
        &self,
        app: &str,
        path: &Path,
        ctx: &LaunchContext,
    ) -> Result<LaunchOutcome, String> {
        if app.trim().is_empty() {
            return Err("No application command specified".to_string());
        }
        self.events.lock().unwrap().push(LaunchEvent::OpenWith {
            app: app.to_string(),
            path: path.to_path_buf(),
        });
        self.contexts.lock().unwrap().push(ctx.clone());
        Ok(self.next_outcome.lock().unwrap().clone())
    }

    fn edit_file(&self, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
        self.events
            .lock()
            .unwrap()
            .push(LaunchEvent::Edit(path.to_path_buf()));
        self.contexts.lock().unwrap().push(ctx.clone());
        Ok(self.next_outcome.lock().unwrap().clone())
    }

    fn open_terminal(&self, cwd: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
        self.events
            .lock()
            .unwrap()
            .push(LaunchEvent::Terminal(cwd.to_path_buf()));
        self.contexts.lock().unwrap().push(ctx.clone());
        Ok(self.next_outcome.lock().unwrap().clone())
    }

    fn run_command(
        &self,
        command: &str,
        cwd: &Path,
        env: &[(String, String)],
    ) -> Result<CommandOutput, String> {
        self.events.lock().unwrap().push(LaunchEvent::RunCommand {
            command: command.to_string(),
            cwd: cwd.to_path_buf(),
            env: env.to_vec(),
        });
        if let Some(res) = self.next_command_result.lock().unwrap().take() {
            return res;
        }
        Ok(CommandOutput {
            exit_code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    }

    fn run_command_in_terminal(
        &self,
        command: &str,
        cwd: &Path,
        env: &[(String, String)],
    ) -> Result<(), String> {
        self.events
            .lock()
            .unwrap()
            .push(LaunchEvent::RunCommandInTerminal {
                command: command.to_string(),
                cwd: cwd.to_path_buf(),
                env: env.to_vec(),
            });
        Ok(())
    }
}

fn apply_launch_context(cmd: &mut Command, ctx: &LaunchContext) {
    #[cfg(target_os = "linux")]
    {
        if let Some(token) = ctx
            .activation_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.env("XDG_ACTIVATION_TOKEN", token);
        }
        if let Some(startup_id) = ctx
            .startup_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.env("DESKTOP_STARTUP_ID", startup_id);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (cmd, ctx);
}

#[cfg(windows)]
fn allow_windows_foreground_handoff() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Open a file using the OS default application (`Enter`).
pub fn view_file(path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    sought_apps::open_default_with_context(path, ctx)
}

/// Open a path using a user-specified application command (`Open with`).
pub fn open_with(app: &str, path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    let mut parts = app.split_whitespace();
    let Some(program) = parts.next() else {
        return Err("No application command specified".to_string());
    };
    let mut cmd = Command::new(program);
    for arg in parts {
        cmd.arg(arg);
    }
    cmd.arg(path);
    apply_launch_context(&mut cmd, ctx);
    #[cfg(windows)]
    allow_windows_foreground_handoff();
    spawn_detached_with_outcome(&mut cmd)
        .map_err(|err| format!("Cannot launch '{program}': {err}"))
}

/// Open a file in the user's configured or platform default editor (`F4` / `Shift+F4`).
pub fn edit_file(path: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
    if let Some(editor) = std::env::var_os("VISUAL")
        .or_else(|| std::env::var_os("EDITOR"))
        .and_then(|v| {
            let s = v.to_string_lossy().trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        })
    {
        if is_tui_editor(&editor) {
            return spawn_editor_in_terminal(&editor, path, ctx);
        }
        let mut cmd = Command::new(&editor);
        cmd.arg(path);
        apply_launch_context(&mut cmd, ctx);
        #[cfg(windows)]
        allow_windows_foreground_handoff();
        return spawn_detached_with_outcome(&mut cmd)
            .map_err(|err| format!("Cannot launch editor '{editor}': {err}"));
    }

    #[cfg(target_os = "linux")]
    {
        for candidate in ["kate", "kwrite"] {
            let mut cmd = Command::new(candidate);
            cmd.arg(path);
            apply_launch_context(&mut cmd, ctx);
            if let Ok(outcome) = spawn_detached_with_outcome(&mut cmd) {
                return Ok(outcome);
            }
        }
        sought_apps::open_default_with_context(path, ctx)
            .map_err(|err| format!("Cannot edit '{}': {err}", path.display()))
    }

    #[cfg(target_os = "windows")]
    {
        allow_windows_foreground_handoff();
        spawn_detached_with_outcome(Command::new("notepad").arg(path))
            .map_err(|err| format!("Cannot launch notepad: {err}"))
    }

    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        spawn_detached_with_outcome(Command::new("open").arg("-t").arg(path))
            .map_err(|err| format!("Cannot open editor: {err}"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        sought_apps::open_default_with_context(path, ctx)
            .map_err(|err| format!("Cannot edit '{}': {err}", path.display()))
    }
}

/// Open a terminal emulator in `cwd` (`F9`).
pub fn open_terminal(cwd: &Path, ctx: &LaunchContext) -> Result<LaunchOutcome, String> {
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
            apply_launch_context(&mut cmd, ctx);
            if let Ok(outcome) = spawn_detached_with_outcome(&mut cmd) {
                return Ok(outcome);
            }
        }
        Err("No supported terminal emulator found".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = ctx;
        allow_windows_foreground_handoff();
        if let Ok(outcome) = spawn_detached_with_outcome(Command::new("wt").arg("-d").arg(cwd)) {
            return Ok(outcome);
        }
        spawn_detached_with_outcome(Command::new("cmd").args(["/C", "start", "cmd"]).current_dir(cwd))
            .map_err(|err| format!("Cannot launch terminal: {err}"))
    }

    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        spawn_detached_with_outcome(Command::new("open").args(["-a", "Terminal"]).arg(cwd))
            .map_err(|err| format!("Cannot launch Terminal: {err}"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = ctx;
        Err("Opening a terminal is not supported on this platform".to_string())
    }
}

/// Execute a command via the platform shell, capturing stdout, stderr, and exit code.
pub fn run_command(
    command: &str,
    cwd: &Path,
    env: &[(String, String)],
) -> Result<CommandOutput, String> {
    let (shell, args) = sought_console::build_shell_invocation(command);
    let mut cmd = Command::new(&shell);
    cmd.args(&args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let output = cmd
        .output()
        .map_err(|err| format!("Cannot run '{command}' via '{shell}': {err}"))?;
    Ok(CommandOutput {
        exit_code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Launch a command in a new external terminal emulator, keeping it open after exit.
pub fn run_command_in_terminal(
    command: &str,
    cwd: &Path,
    env: &[(String, String)],
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let wrapped = sought_console::build_terminal_command_wrapper(command);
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
            cmd.current_dir(cwd).args(["-e", "/bin/sh", "-c", &wrapped]);
            for (k, v) in env {
                cmd.env(k, v);
            }
            if spawn_detached(&mut cmd).is_ok() {
                return Ok(());
            }
        }
        Err("No supported terminal emulator found".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        let mut wt = Command::new("wt");
        wt.arg("-d").arg(cwd).args(["cmd", "/K", command]);
        for (k, v) in env {
            wt.env(k, v);
        }
        if spawn_detached(&mut wt).is_ok() {
            return Ok(());
        }
        let mut fallback = Command::new("cmd");
        fallback
            .args(["/C", "start", "cmd", "/K", command])
            .current_dir(cwd);
        for (k, v) in env {
            fallback.env(k, v);
        }
        spawn_detached(&mut fallback)
            .map_err(|err| format!("Cannot launch terminal for '{command}': {err}"))
    }

    #[cfg(target_os = "macos")]
    {
        let _ = env;
        let cd_part = format!("cd {} && ", shell_escape_posix(&cwd.to_string_lossy()));
        let shell_cmd = format!("{cd_part}{command}");
        let script = format!(
            "tell application \"Terminal\"\n  do script \"{}\"\n  activate\nend tell",
            applescript_escape(&shell_cmd)
        );
        spawn_detached(Command::new("osascript").arg("-e").arg(script))
            .map_err(|err| format!("Cannot launch Terminal for '{command}': {err}"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = (command, cwd, env);
        Err("Running commands in a terminal is not supported on this platform".to_string())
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

fn spawn_editor_in_terminal(
    editor: &str,
    path: &Path,
    ctx: &LaunchContext,
) -> Result<LaunchOutcome, String> {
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
            apply_launch_context(&mut cmd, ctx);
            if let Ok(outcome) = spawn_detached_with_outcome(&mut cmd) {
                return Ok(outcome);
            }
        }
        Err(format!("No terminal found to launch '{editor}'"))
    }

    #[cfg(target_os = "windows")]
    {
        let _ = ctx;
        allow_windows_foreground_handoff();
        if let Ok(outcome) =
            spawn_detached_with_outcome(Command::new("wt").args(windows_wt_editor_args(editor, path)))
        {
            return Ok(outcome);
        }
        spawn_detached_with_outcome(
            Command::new("cmd").args(windows_cmd_editor_args(editor, path)),
        )
        .map_err(|err| format!("Cannot launch editor '{editor}': {err}"))
    }

    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        let script = macos_terminal_editor_script(editor, path);
        spawn_detached_with_outcome(Command::new("osascript").arg("-e").arg(script))
            .map_err(|err| format!("Cannot launch editor '{editor}' in Terminal: {err}"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = ctx;
        Err(format!(
            "No terminal integration available to launch '{editor}'"
        ))
    }
}

#[cfg(any(target_os = "windows", test))]
fn windows_wt_editor_args(editor: &str, path: &Path) -> Vec<std::ffi::OsString> {
    vec!["--".into(), editor.into(), path.as_os_str().to_os_string()]
}

#[cfg(any(target_os = "windows", test))]
fn windows_cmd_editor_args(editor: &str, path: &Path) -> Vec<std::ffi::OsString> {
    vec![
        "/C".into(),
        "start".into(),
        "".into(),
        editor.into(),
        path.as_os_str().to_os_string(),
    ]
}

#[cfg(any(target_os = "macos", test))]
fn applescript_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(any(target_os = "macos", test))]
fn macos_terminal_editor_script(editor: &str, path: &Path) -> String {
    let shell_cmd = format!(
        "{} {}",
        shell_escape_posix(editor),
        shell_escape_posix(&path.to_string_lossy())
    );
    format!(
        "tell application \"Terminal\"\n  do script \"{}\"\n  activate\nend tell",
        applescript_escape(&shell_cmd)
    )
}

fn spawn_detached(cmd: &mut Command) -> std::io::Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

fn spawn_detached_with_outcome(cmd: &mut Command) -> std::io::Result<LaunchOutcome> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|child| {
            #[cfg(target_os = "macos")]
            let target_pid = i32::try_from(child.id()).ok();
            #[cfg(not(target_os = "macos"))]
            let target_pid = {
                let _ = child;
                None
            };
            LaunchOutcome { target_pid }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_escape_posix_quotes_plain_and_special_strings() {
        assert_eq!(shell_escape_posix(""), "''");
        assert_eq!(shell_escape_posix("nvim"), "'nvim'");
        assert_eq!(
            shell_escape_posix("/tmp/my file.txt"),
            "'/tmp/my file.txt'"
        );
        assert_eq!(shell_escape_posix("it's"), "'it'\\''s'");
        assert_eq!(
            shell_escape_posix("a'b'c"),
            "'a'\\''b'\\''c'"
        );
    }

    #[test]
    fn applescript_escape_escapes_backslashes_and_quotes() {
        assert_eq!(applescript_escape("simple"), "simple");
        assert_eq!(applescript_escape(r#"say "hi""#), r#"say \"hi\""#);
        assert_eq!(applescript_escape(r"a\b"), r"a\\b");
        assert_eq!(
            applescript_escape(r#"'it'\''s'"#),
            r#"'it'\\''s'"#
        );
    }

    #[test]
    fn macos_terminal_editor_script_escapes_shell_and_applescript() {
        let script = macos_terminal_editor_script("nvim", Path::new("/tmp/it's a \"test\".txt"));
        assert!(script.contains("tell application \"Terminal\""));
        assert!(script.contains("activate"));
        assert!(script.contains(r#"do script "'nvim' '/tmp/it'\\''s a \"test\".txt'""#));
    }

    #[test]
    fn windows_editor_args_build_expected_wt_and_cmd_invocations() {
        let path = Path::new("/tmp/notes.txt");
        let wt = windows_wt_editor_args("nvim", path);
        assert_eq!(
            wt,
            vec![
                std::ffi::OsString::from("--"),
                std::ffi::OsString::from("nvim"),
                path.as_os_str().to_os_string(),
            ]
        );

        let cmd = windows_cmd_editor_args("nvim", path);
        assert_eq!(
            cmd,
            vec![
                std::ffi::OsString::from("/C"),
                std::ffi::OsString::from("start"),
                std::ffi::OsString::from(""),
                std::ffi::OsString::from("nvim"),
                path.as_os_str().to_os_string(),
            ]
        );
    }
}
