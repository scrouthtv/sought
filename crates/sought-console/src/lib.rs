use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Maximum number of deduplicated commands persisted in history.
pub const MAX_COMMAND_HISTORY: usize = 200;

/// Raw output captured from an executed external command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Output/status entry displayed in the inline strip above the command bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleOutput {
    pub command: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub running: bool,
    pub in_terminal: bool,
}

impl ConsoleOutput {
    /// Build a running placeholder output for an in-flight command.
    pub fn running(command: String, in_terminal: bool) -> Self {
        Self {
            command,
            stdout: String::new(),
            stderr: String::new(),
            exit_code: None,
            error: None,
            running: true,
            in_terminal,
        }
    }

    /// Build a completed informational output (e.g. from `pwd`, `history`, `export`).
    pub fn info(command: impl Into<String>, stdout: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            stdout: stdout.into(),
            stderr: String::new(),
            exit_code: Some(0),
            error: None,
            running: false,
            in_terminal: false,
        }
    }

    /// Build an error output (e.g. parse error, invalid `cd` target, non-local backend).
    pub fn err(command: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            stdout: String::new(),
            stderr: String::new(),
            exit_code: None,
            error: Some(message.into()),
            running: false,
            in_terminal: false,
        }
    }

    /// Build a status output confirming launch in an external terminal.
    pub fn launched_external(command: impl Into<String>) -> Self {
        let cmd = command.into();
        let message = format!("Launched in external terminal: {cmd}");
        Self {
            command: cmd,
            stdout: message,
            stderr: String::new(),
            exit_code: Some(0),
            error: None,
            running: false,
            in_terminal: true,
        }
    }
}

/// Metadata describing a built-in command for help popups and docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinHelpEntry {
    pub name: &'static str,
    pub usage: &'static str,
    pub description: &'static str,
}

/// Canonical list of built-in commands supported by the command line.
pub const BUILTIN_HELP: &[BuiltinHelpEntry] = &[
    BuiltinHelpEntry {
        name: "cd",
        usage: "cd [path | ~ | - | -N]",
        description: "Change the active panel directory (no argument goes home; -N moves N steps back in history).",
    },
    BuiltinHelpEntry {
        name: "pwd",
        usage: "pwd",
        description: "Show the active panel working directory.",
    },
    BuiltinHelpEntry {
        name: "export",
        usage: "export [KEY=VALUE]",
        description: "List or set session environment variables for commands.",
    },
    BuiltinHelpEntry {
        name: "unset",
        usage: "unset KEY",
        description: "Remove a session environment variable.",
    },
    BuiltinHelpEntry {
        name: "refresh",
        usage: "refresh | reload",
        description: "Reload the active panel directory.",
    },
    BuiltinHelpEntry {
        name: "history",
        usage: "history",
        description: "Show recent command history.",
    },
    BuiltinHelpEntry {
        name: "clear",
        usage: "clear | cls",
        description: "Clear the command output strip.",
    },
    BuiltinHelpEntry {
        name: "help",
        usage: "help",
        description: "Open this built-in command reference window.",
    },
    BuiltinHelpEntry {
        name: "exit",
        usage: "exit | quit",
        description: "Close sought.",
    },
];

/// Result of parsing a raw command line string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedCommand {
    Empty,
    Cd(Option<String>),
    Pwd,
    Exit,
    Clear,
    Help,
    Export {
        name: Option<String>,
        value: Option<String>,
    },
    Unset(String),
    Refresh,
    History,
    External(String),
}

/// Encapsulated GUI-free state for the interactive command line.
#[derive(Debug, Clone, Default)]
pub struct Console {
    pub input: String,
    pub focused: bool,
    pub history: Vec<String>,
    history_index: Option<usize>,
    draft: String,
    pub env: BTreeMap<String, String>,
    pub output: Option<ConsoleOutput>,
    run_id: u64,
}

impl Console {
    /// Create a new [`Console`] seeded with persisted command history.
    pub fn new(history: Vec<String>) -> Self {
        let mut console = Self::default();
        console.set_history(history);
        console
    }

    /// Replace history with a deduplicated, capped list.
    pub fn set_history(&mut self, history: Vec<String>) {
        self.history.clear();
        for entry in history {
            self.record_history(&entry);
        }
        self.reset_history_nav();
    }

    /// Record a command in history, deduplicating (moving it to the end) and capping length.
    pub fn record_history(&mut self, command: &str) {
        let trimmed = command.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(pos) = self.history.iter().position(|h| h == trimmed) {
            self.history.remove(pos);
        }
        self.history.push(trimmed.to_string());
        if self.history.len() > MAX_COMMAND_HISTORY {
            let overflow = self.history.len() - MAX_COMMAND_HISTORY;
            self.history.drain(0..overflow);
        }
    }

    /// Reset history browsing cursor and draft.
    pub fn reset_history_nav(&mut self) {
        self.history_index = None;
        self.draft.clear();
    }

    /// Step backward (older) in command history, preserving the current input as draft.
    pub fn history_up(&mut self) -> bool {
        if self.history.is_empty() {
            return false;
        }
        let next_idx = match self.history_index {
            None => {
                self.draft = self.input.clone();
                self.history.len() - 1
            }
            Some(0) => return false,
            Some(idx) => idx - 1,
        };
        self.history_index = Some(next_idx);
        self.input = self.history[next_idx].clone();
        true
    }

    /// Step forward (newer) in command history, restoring the saved draft at the end.
    pub fn history_down(&mut self) -> bool {
        let Some(idx) = self.history_index else {
            return false;
        };
        if idx + 1 < self.history.len() {
            let next_idx = idx + 1;
            self.history_index = Some(next_idx);
            self.input = self.history[next_idx].clone();
        } else {
            self.history_index = None;
            self.input = std::mem::take(&mut self.draft);
        }
        true
    }

    /// Current session environment variables as `(key, value)` pairs.
    pub fn env_pairs(&self) -> Vec<(String, String)> {
        self.env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Format numbered command history for the `history` built-in.
    pub fn format_history(&self) -> String {
        if self.history.is_empty() {
            return "(history is empty)".to_string();
        }
        self.history
            .iter()
            .enumerate()
            .map(|(i, cmd)| format!("{:>3}  {cmd}", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Format session environment variables for bare `export`.
    pub fn format_env(&self) -> String {
        if self.env.is_empty() {
            return "(no session variables set)".to_string();
        }
        self.env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Mark a new external command as running and return its generation id.
    pub fn start_run(&mut self, command: String, in_terminal: bool) -> u64 {
        self.run_id = self.run_id.wrapping_add(1);
        self.output = Some(ConsoleOutput::running(command, in_terminal));
        self.run_id
    }

    /// Apply completion result if `id` matches the active run. Returns `true` if applied.
    pub fn finish_run(
        &mut self,
        id: u64,
        command: String,
        result: Result<CommandOutput, String>,
        in_terminal: bool,
    ) -> bool {
        if id != self.run_id {
            return false;
        }
        self.output = Some(match result {
            Ok(_) if in_terminal => ConsoleOutput::launched_external(command),
            Ok(out) => ConsoleOutput {
                command,
                stdout: out.stdout,
                stderr: out.stderr,
                exit_code: out.exit_code,
                error: None,
                running: false,
                in_terminal: false,
            },
            Err(err) => ConsoleOutput::err(command, err),
        });
        true
    }

    /// Clear the inline output/status strip.
    pub fn clear_output(&mut self) {
        self.output = None;
    }

    /// Clear input text, history navigation state, and inline output (e.g. when changing
    /// directories or switching the active panel side).
    pub fn clear_context(&mut self) {
        self.input.clear();
        self.reset_history_nav();
        self.output = None;
    }

    /// Set the inline output directly (used for built-ins and screenshots).
    pub fn set_output(&mut self, output: ConsoleOutput) {
        self.output = Some(output);
    }
}

/// Split a command line string into tokens respecting single quotes, double quotes,
/// and backslash escapes.
pub fn tokenize_command(input: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            ' ' | '\t' => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            '\'' => {
                in_token = true;
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '\'' {
                        closed = true;
                        break;
                    }
                    current.push(c);
                }
                if !closed {
                    return Err("Unterminated single quote".to_string());
                }
            }
            '"' => {
                in_token = true;
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => match chars.peek().copied() {
                            Some(next @ ('"' | '\\' | '$' | '`')) => {
                                current.push(next);
                                chars.next();
                            }
                            Some(next) => {
                                current.push('\\');
                                current.push(next);
                                chars.next();
                            }
                            None => {
                                return Err("Trailing backslash inside double quotes".to_string());
                            }
                        },
                        other => current.push(other),
                    }
                }
                if !closed {
                    return Err("Unterminated double quote".to_string());
                }
            }
            '\\' => {
                in_token = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                } else {
                    return Err("Trailing backslash".to_string());
                }
            }
            other => {
                in_token = true;
                current.push(other);
            }
        }
    }

    if in_token {
        tokens.push(current);
    }

    Ok(tokens)
}

/// Parse a raw command line into a built-in command or an external shell command.
pub fn parse_command(input: &str) -> Result<ParsedCommand, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(ParsedCommand::Empty);
    }

    let tokens = match tokenize_command(trimmed) {
        Ok(tokens) => tokens,
        Err(err) => {
            // Only surface quoting errors for known built-ins; let the OS shell handle
            // arbitrary shell syntax on external commands.
            let first = trimmed.split_whitespace().next().unwrap_or("");
            if is_builtin_name(first) {
                return Err(err);
            }
            return Ok(ParsedCommand::External(trimmed.to_string()));
        }
    };

    let Some(head) = tokens.first().map(String::as_str) else {
        return Ok(ParsedCommand::Empty);
    };

    // Shell chaining/redirection operators mean the user wants the OS shell to run it.
    if has_shell_operator(trimmed) {
        return Ok(ParsedCommand::External(trimmed.to_string()));
    }

    match head {
        "cd" => Ok(ParsedCommand::Cd(tokens.get(1).cloned())),
        "pwd" => Ok(ParsedCommand::Pwd),
        "exit" | "quit" => Ok(ParsedCommand::Exit),
        "clear" | "cls" => Ok(ParsedCommand::Clear),
        "help" => Ok(ParsedCommand::Help),
        "refresh" | "reload" => Ok(ParsedCommand::Refresh),
        "history" => Ok(ParsedCommand::History),
        "export" => match tokens.get(1) {
            None => Ok(ParsedCommand::Export {
                name: None,
                value: None,
            }),
            Some(arg) => {
                if let Some((name, value)) = arg.split_once('=') {
                    if !is_valid_env_name(name) {
                        return Err(format!("export: invalid variable name '{name}'"));
                    }
                    Ok(ParsedCommand::Export {
                        name: Some(name.to_string()),
                        value: Some(value.to_string()),
                    })
                } else {
                    if !is_valid_env_name(arg) {
                        return Err(format!("export: invalid variable name '{arg}'"));
                    }
                    Ok(ParsedCommand::Export {
                        name: Some(arg.to_string()),
                        value: None,
                    })
                }
            }
        },
        "unset" => match tokens.get(1) {
            Some(name) if is_valid_env_name(name) => Ok(ParsedCommand::Unset(name.to_string())),
            Some(name) => Err(format!("unset: invalid variable name '{name}'")),
            None => Err("unset: missing variable name".to_string()),
        },
        _ => Ok(ParsedCommand::External(trimmed.to_string())),
    }
}

fn is_builtin_name(name: &str) -> bool {
    matches!(
        name,
        "cd" | "pwd"
            | "exit"
            | "quit"
            | "clear"
            | "cls"
            | "help"
            | "refresh"
            | "reload"
            | "history"
            | "export"
            | "unset"
    )
}

fn is_valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn has_shell_operator(input: &str) -> bool {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if escaped {
            escaped = false;
            continue;
        }
        if !in_single && c == '\\' {
            escaped = true;
            continue;
        }
        if !in_double && c == '\'' {
            in_single = !in_single;
            continue;
        }
        if !in_single && c == '"' {
            in_double = !in_double;
            continue;
        }
        if !in_single && !in_double {
            match c {
                '|' | ';' | '>' | '<' => return true,
                '&' if chars.peek() == Some(&'&') => return true,
                _ => {}
            }
        }
    }
    false
}

/// Parse a relative backward history offset like `"-1"` or `"-2"` into a positive step count.
/// Returns `None` for non-offset arguments (such as `"-"`, `"-0"`, paths, or non-digits).
pub fn parse_cd_history_offset(arg: &str) -> Option<usize> {
    let digits = arg.strip_prefix('-')?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let steps: usize = digits.parse().ok()?;
    (steps > 0).then_some(steps)
}

/// Resolve the target directory for `cd` without touching the host OS filesystem.
///
/// Supports:
/// - `None` (bare `cd`) → `home`
/// - `"-"` → `prev_cwd`
/// - `"~"` / `"~/..."` / `"~\\..."` → expanded against `home`
/// - Relative and absolute paths joined/normalized against `cwd` using `sep`.
pub fn resolve_cd_target(
    arg: Option<&str>,
    cwd: &Path,
    prev_cwd: Option<&Path>,
    home: Option<&Path>,
    sep: &str,
) -> Result<PathBuf, String> {
    let Some(raw) = arg else {
        return home
            .map(Path::to_path_buf)
            .ok_or_else(|| "cd: home directory is not available".to_string());
    };

    if raw == "-" {
        return prev_cwd
            .map(Path::to_path_buf)
            .ok_or_else(|| "cd: previous directory is not set".to_string());
    }

    if raw == "~" {
        return home
            .map(Path::to_path_buf)
            .ok_or_else(|| "cd: home directory is not available".to_string());
    }

    if let Some(rest) = raw
        .strip_prefix("~/")
        .or_else(|| raw.strip_prefix("~\\"))
    {
        let base = home.ok_or_else(|| "cd: home directory is not available".to_string())?;
        return Ok(normalize_path_with_sep(&base.join(rest), sep));
    }

    let raw_path = Path::new(raw);
    let joined = if raw_path.is_absolute() || (sep == "/" && raw.starts_with('/')) {
        raw_path.to_path_buf()
    } else {
        cwd.join(raw_path)
    };
    Ok(normalize_path_with_sep(&joined, sep))
}

fn normalize_path_with_sep(path: &Path, sep: &str) -> PathBuf {
    let s = path.to_string_lossy();
    let is_abs_posix = sep == "/" && s.starts_with('/');
    let mut parts: Vec<String> = Vec::new();
    let mut prefix: Option<String> = None;

    for comp in path.components() {
        match comp {
            std::path::Component::Prefix(p) => {
                prefix = Some(p.as_os_str().to_string_lossy().into_owned());
            }
            std::path::Component::RootDir => {}
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(name) => {
                parts.push(name.to_string_lossy().into_owned());
            }
        }
    }

    let mut out = String::new();
    if let Some(p) = prefix {
        out.push_str(&p);
        out.push_str(sep);
    } else if is_abs_posix || path.is_absolute() {
        out.push_str(sep);
    }
    out.push_str(&parts.join(sep));
    if out.is_empty() {
        PathBuf::from(sep)
    } else {
        PathBuf::from(out)
    }
}

/// Build the platform shell executable and arguments to run `command`.
pub fn build_shell_invocation(command: &str) -> (String, Vec<String>) {
    #[cfg(target_os = "windows")]
    {
        ("cmd".to_string(), vec!["/C".to_string(), command.to_string()])
    }
    #[cfg(not(target_os = "windows"))]
    {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/sh".to_string());
        (shell, vec!["-c".to_string(), command.to_string()])
    }
}

/// Wrap a command so a Unix terminal emulator stays open after the command exits.
pub fn build_terminal_command_wrapper(command: &str) -> String {
    format!("{command}; printf '\\n[Press Enter to close]'; read _ </dev/tty")
}

/// Escape a string for safe single-quoted POSIX shell embedding.
pub fn shell_escape_posix(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_handles_quotes_and_escapes() {
        assert_eq!(
            tokenize_command(r#"cd "my folder" 'it has spaces' a\ b"#).unwrap(),
            vec!["cd", "my folder", "it has spaces", "a b"]
        );
        assert!(tokenize_command("cd \"unterminated").is_err());
        assert!(tokenize_command("cd 'unterminated").is_err());
        assert!(tokenize_command("cd trailing\\").is_err());
    }

    #[test]
    fn parse_recognizes_all_builtins_and_external_fallback() {
        assert_eq!(parse_command("   ").unwrap(), ParsedCommand::Empty);
        assert_eq!(parse_command("cd").unwrap(), ParsedCommand::Cd(None));
        assert_eq!(
            parse_command("cd \"foo bar\"").unwrap(),
            ParsedCommand::Cd(Some("foo bar".into()))
        );
        assert_eq!(parse_command("pwd").unwrap(), ParsedCommand::Pwd);
        assert_eq!(parse_command("exit").unwrap(), ParsedCommand::Exit);
        assert_eq!(parse_command("quit").unwrap(), ParsedCommand::Exit);
        assert_eq!(parse_command("clear").unwrap(), ParsedCommand::Clear);
        assert_eq!(parse_command("cls").unwrap(), ParsedCommand::Clear);
        assert_eq!(parse_command("help").unwrap(), ParsedCommand::Help);
        assert_eq!(parse_command("refresh").unwrap(), ParsedCommand::Refresh);
        assert_eq!(parse_command("reload").unwrap(), ParsedCommand::Refresh);
        assert_eq!(parse_command("history").unwrap(), ParsedCommand::History);
        assert_eq!(
            parse_command("export").unwrap(),
            ParsedCommand::Export {
                name: None,
                value: None
            }
        );
        assert_eq!(
            parse_command("export FOO=bar").unwrap(),
            ParsedCommand::Export {
                name: Some("FOO".into()),
                value: Some("bar".into())
            }
        );
        assert_eq!(
            parse_command("unset FOO").unwrap(),
            ParsedCommand::Unset("FOO".into())
        );
        assert_eq!(
            parse_command("touch test.txt").unwrap(),
            ParsedCommand::External("touch test.txt".into())
        );
        assert_eq!(
            parse_command("cd /tmp && ls").unwrap(),
            ParsedCommand::External("cd /tmp && ls".into())
        );
        assert_eq!(
            parse_command("echo hi > out.txt").unwrap(),
            ParsedCommand::External("echo hi > out.txt".into())
        );
    }

    #[test]
    fn resolve_cd_target_handles_home_prev_tilde_and_relative() {
        let cwd = Path::new("/home/alex/projects");
        let prev = Path::new("/tmp");
        let home = Path::new("/home/alex");

        assert_eq!(
            resolve_cd_target(None, cwd, Some(prev), Some(home), "/").unwrap(),
            PathBuf::from("/home/alex")
        );
        assert_eq!(
            resolve_cd_target(Some("-"), cwd, Some(prev), Some(home), "/").unwrap(),
            PathBuf::from("/tmp")
        );
        assert!(resolve_cd_target(Some("-"), cwd, None, Some(home), "/").is_err());
        assert_eq!(
            resolve_cd_target(Some("~"), cwd, Some(prev), Some(home), "/").unwrap(),
            PathBuf::from("/home/alex")
        );
        assert_eq!(
            resolve_cd_target(Some("~/docs/sub"), cwd, Some(prev), Some(home), "/").unwrap(),
            PathBuf::from("/home/alex/docs/sub")
        );
        assert_eq!(
            resolve_cd_target(Some("../docs"), cwd, Some(prev), Some(home), "/").unwrap(),
            PathBuf::from("/home/alex/docs")
        );
        assert_eq!(
            resolve_cd_target(Some("/var/log"), cwd, Some(prev), Some(home), "/").unwrap(),
            PathBuf::from("/var/log")
        );
    }

    #[test]
    fn parse_cd_history_offset_handles_positive_integers_only() {
        assert_eq!(parse_cd_history_offset("-1"), Some(1));
        assert_eq!(parse_cd_history_offset("-2"), Some(2));
        assert_eq!(parse_cd_history_offset("-12"), Some(12));
        assert_eq!(parse_cd_history_offset("-"), None);
        assert_eq!(parse_cd_history_offset("-0"), None);
        assert_eq!(parse_cd_history_offset("-abc"), None);
        assert_eq!(parse_cd_history_offset("1"), None);
        assert_eq!(parse_cd_history_offset(".."), None);
        assert_eq!(parse_cd_history_offset("/tmp"), None);
        assert_eq!(parse_cd_history_offset("-1foo"), None);
    }

    #[test]
    fn console_history_dedup_cap_and_draft_navigation() {
        let mut c = Console::new(vec!["one".into(), "two".into(), "one".into()]);
        assert_eq!(c.history, vec!["two", "one"]);

        c.input = "draft".into();
        assert!(c.history_up());
        assert_eq!(c.input, "one");
        assert!(c.history_up());
        assert_eq!(c.input, "two");
        assert!(!c.history_up());
        assert!(c.history_down());
        assert_eq!(c.input, "one");
        assert!(c.history_down());
        assert_eq!(c.input, "draft");
        assert!(!c.history_down());

        for i in 0..(MAX_COMMAND_HISTORY + 25) {
            c.record_history(&format!("cmd-{i}"));
        }
        assert_eq!(c.history.len(), MAX_COMMAND_HISTORY);
        assert_eq!(
            c.history.last().map(String::as_str),
            Some(format!("cmd-{}", MAX_COMMAND_HISTORY + 24).as_str())
        );
    }

    #[test]
    fn console_run_id_ignores_stale_completion() {
        let mut c = Console::default();
        let id1 = c.start_run("first".into(), false);
        let id2 = c.start_run("second".into(), false);

        assert!(!c.finish_run(
            id1,
            "first".into(),
            Ok(CommandOutput {
                exit_code: Some(0),
                stdout: "stale".into(),
                stderr: String::new(),
            }),
            false,
        ));
        assert!(c.finish_run(
            id2,
            "second".into(),
            Ok(CommandOutput {
                exit_code: Some(0),
                stdout: "fresh".into(),
                stderr: String::new(),
            }),
            false,
        ));
        assert_eq!(c.output.as_ref().unwrap().stdout, "fresh");
    }

    #[test]
    fn console_clear_context_resets_input_nav_and_output() {
        let mut c = Console::new(vec!["pwd".into()]);
        c.input = "draft".into();
        c.history_up();
        c.set_output(ConsoleOutput::info("pwd", "/tmp"));
        c.clear_context();
        assert!(c.input.is_empty());
        assert!(c.output.is_none());
        assert!(!c.history_down());
    }

    #[test]
    fn shell_and_terminal_helpers_wrap_commands() {
        let (shell, args) = build_shell_invocation("echo ok");
        assert!(!shell.is_empty());
        assert_eq!(args.last().map(String::as_str), Some("echo ok"));

        let wrapped = build_terminal_command_wrapper("wget example.com");
        assert!(wrapped.contains("wget example.com"));
        assert!(wrapped.contains("Press Enter to close"));

        assert_eq!(shell_escape_posix("it's"), "'it'\\''s'");
    }
}
