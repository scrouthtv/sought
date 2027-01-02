use super::dialogs::base_window_settings;
use super::message::{FsRef, LoadMode, Message, Side, CONSOLE_INPUT_ID};
use super::tasks::spawn_blocking_with_failure;
use super::Sought;
use iced::widget::operation;
use iced::widget::Id;
use iced::{window, Size, Task};
use sought_config::CommandExecutionMode;
use sought_console::{
    parse_cd_history_offset, parse_command, resolve_cd_target, CommandOutput, ConsoleOutput,
    ParsedCommand,
};
use sought_fs::FileSystem;
use std::path::PathBuf;
use std::sync::Arc;

/// Unfocus every focusable widget. `iced` 0.14's `widget::operation` does not
/// re-export `iced_core::widget::operation::focusable::unfocus`, while
/// `operation::focus(id)` calls `state.unfocus()` on every non-matching widget.
pub(super) fn unfocus_all() -> Task<Message> {
    operation::focus(Id::new("__sought_unfocus__"))
}

impl Sought {
    pub(super) fn focus_console(&mut self) -> Task<Message> {
        self.console.focused = true;
        self.filter_focused = false;
        self.menus.open = None;
        operation::focus(Id::new(CONSOLE_INPUT_ID))
    }

    pub(super) fn focus_console_with_char(&mut self, ch: String) -> Task<Message> {
        self.console.focused = true;
        self.filter_focused = false;
        self.menus.open = None;
        self.console.reset_history_nav();
        self.console.input.push_str(&ch);
        Task::batch([
            operation::focus(Id::new(CONSOLE_INPUT_ID)),
            operation::move_cursor_to_end(Id::new(CONSOLE_INPUT_ID)),
        ])
    }

    pub(super) fn handle_console_submit(&mut self) -> Task<Message> {
        let raw = self.console.input.trim().to_string();
        self.console.input.clear();
        self.console.reset_history_nav();

        if raw.is_empty() {
            return Task::none();
        }

        // Return focus to the file browser after running any command (including parse errors).
        self.console.focused = false;
        let unfocus_task = unfocus_all();

        let parsed = match parse_command(&raw) {
            Ok(cmd) => cmd,
            Err(err) => {
                self.console.record_history(&raw);
                self.console.set_output(ConsoleOutput::err(raw, err));
                return Task::batch([unfocus_task, self.persist_session()]);
            }
        };

        if matches!(parsed, ParsedCommand::Empty) {
            return unfocus_task;
        }

        // Record all non-empty commands (except bare `history`? Actually recording it
        // matches typical shells and keeps `Up` intuitive).
        self.console.record_history(&raw);
        let save_task = self.persist_session();

        let action_task = match parsed {
            ParsedCommand::Empty => Task::none(),
            ParsedCommand::Cd(arg) => self.handle_console_cd(raw, arg),
            ParsedCommand::Pwd => {
                let cwd = self.active_panel().cwd.to_string_lossy().into_owned();
                self.console.set_output(ConsoleOutput::info(raw, cwd));
                Task::none()
            }
            ParsedCommand::Exit => return iced::exit(),
            ParsedCommand::Clear => {
                self.console.clear_output();
                Task::none()
            }
            ParsedCommand::Help => self.open_command_help(),
            ParsedCommand::Refresh => {
                let side = self.active;
                let target = self.active_panel().cwd.clone();
                self.start_load_active(
                    side,
                    target,
                    LoadMode::Reload {
                        select_name: None,
                        scroll_into_view: false,
                        preserve_error: false,
                    },
                )
            }
            ParsedCommand::History => {
                let listing = self.console.format_history();
                self.console.set_output(ConsoleOutput::info(raw, listing));
                Task::none()
            }
            ParsedCommand::Export { name, value } => {
                match (name, value) {
                    (None, _) => {
                        let listing = self.console.format_env();
                        self.console.set_output(ConsoleOutput::info(raw, listing));
                    }
                    (Some(k), Some(v)) => {
                        self.console.env.insert(k.clone(), v.clone());
                        self.console
                            .set_output(ConsoleOutput::info(raw, format!("Set {k}={v}")));
                    }
                    (Some(k), None) => {
                        if let Some(existing) = self.console.env.get(&k) {
                            self.console
                                .set_output(ConsoleOutput::info(raw, format!("{k}={existing}")));
                        } else if let Ok(host_val) = std::env::var(&k) {
                            self.console.env.insert(k.clone(), host_val.clone());
                            self.console
                                .set_output(ConsoleOutput::info(raw, format!("{k}={host_val}")));
                        } else {
                            self.console.set_output(ConsoleOutput::err(
                                raw,
                                format!("export: '{k}' is not set"),
                            ));
                        }
                    }
                }
                Task::none()
            }
            ParsedCommand::Unset(name) => {
                self.console.env.remove(&name);
                self.console.set_output(ConsoleOutput::info(
                    raw,
                    format!("Unset {name}"),
                ));
                Task::none()
            }
            ParsedCommand::External(command) => self.handle_console_external(command),
        };

        Task::batch([unfocus_task, save_task, action_task])
    }

    fn handle_console_cd(&mut self, raw: String, arg: Option<String>) -> Task<Message> {
        use super::navigation::{NavigationOutcome, ResolvedNavigation, pop_saved_layer, resolve_saved};
        use sought_config::SavedLocation;
        use sought_fs::mounts::{MountError, MountErrorKind};

        let side = self.active;
        let panel = self.active_panel();
        let locked = panel.locked;
        let cwd = panel.cwd.clone();
        let previous = panel.navigation.previous.clone();
        let prev_cwd = panel.prev_cwd.clone();
        let fs = panel.fs.clone();
        let registry = self.mounts.clone();
        let local = self.panel_tabs(side).local_fs();

        let mut mode = LoadMode::Navigate;
        let mut saved = None;
        let mut selection = None;
        let history_steps = arg.as_deref().and_then(parse_cd_history_offset);
        if let Some(steps) = history_steps {
            let max_back = panel.history.index;
            let Some((index, target)) = max_back.checked_sub(steps)
                .and_then(|index| panel.history.saved_entry(index).cloned().map(|target| (index, target)))
            else {
                let msg = if max_back == 0 {
                    "cd: no earlier directory in history".to_string()
                } else if steps <= max_back {
                    format!("cd: history entry -{steps} is unavailable")
                } else {
                    format!("cd: history offset -{steps} out of range (max -{max_back})")
                };
                self.console.set_output(ConsoleOutput::err(raw, msg));
                return Task::none();
            };
            mode = LoadMode::History { index };
            saved = Some(target);
        } else if arg.as_deref() == Some("-") {
            saved = previous;
        } else if let Some(mounted) = &panel.navigation.current {
            let mut location = mounted.saved.clone();
            let Some(arg) = arg.as_deref() else {
                self.console.set_output(ConsoleOutput::err(raw, "cd: home directory is not available"));
                return Task::none();
            };
            let separator = fs.path_separator();
            if arg.starts_with(separator)
                && let SavedLocation::Mounted { path, .. } = &mut location
            {
                path.components.clear();
            }
            for component in arg.split(separator) {
                let SavedLocation::Mounted { path, layers, root } = &mut location else { unreachable!() };
                match component {
                    "" | "." => (),
                    ".." => {
                        selection = None;
                        if path.components.pop().is_none() {
                            if !layers.is_empty() {
                                selection = pop_saved_layer(&mut location);
                            } else if matches!(root, sought_config::SavedRoot::Local { .. }) {
                                self.console.set_output(ConsoleOutput::err(raw, "cd: path goes above the saved root"));
                                return Task::none();
                            }
                        }
                    }
                    name => {
                        selection = None;
                        path.components.push(name.as_bytes().to_vec());
                    }
                }
            }
            if selection.is_some() {
                mode = LoadMode::GoUp { select_name: None };
            }
            saved = Some(location);
        }
        if locked && self.config.file_browsing.prevent_locked_tab_navigation {
            return self.open_dialog(super::Dialog::LockedTabNotice);
        }

        self.resolve_navigation(side, mode, Some(raw), move |context| {
            let invalid = |message| MountError::new(MountErrorKind::InvalidPath, message);
            let resolved = if let Some(saved) = saved {
                resolve_saved(&registry, saved, local, selection, context).map_err(|error| {
                    if let Some(steps) = history_steps {
                        invalid(format!("cd: history entry -{steps} is unavailable: {error}"))
                    } else { error }
                })?
            } else {
                let home = fs.local_path(&cwd).and_then(|_| dirs::home_dir());
                let path = resolve_cd_target(arg.as_deref(), &cwd, prev_cwd.as_deref(), home.as_deref(), fs.path_separator()).map_err(invalid)?;
                ResolvedNavigation { fs, path, mounted: None, selection: None }
            };
            if !resolved.fs.is_dir(&resolved.path) {
                return Err(invalid(format!("cd: directory not found: {}", resolved.path.display())));
            }
            Ok(NavigationOutcome::Directory(resolved))
        })
    }

    fn handle_console_external(&mut self, command: String) -> Task<Message> {
        let panel = self.active_panel();
        let cwd = panel.cwd.clone();
        let fs = Arc::clone(&panel.fs);

        let Some(local_cwd) = fs.local_path(&cwd) else {
            self.console.set_output(ConsoleOutput::err(
                command,
                "External commands require a local filesystem",
            ));
            return Task::none();
        };

        let in_terminal =
            self.config.command_line.execution_mode == CommandExecutionMode::ExternalTerminal;
        let env = self.console.env_pairs();
        let launcher = Arc::clone(&self.launcher);
        let run_id = self.console.start_run(command.clone(), in_terminal);
        let cmd_for_task = command.clone();

        let failed_cwd = cwd.clone();
        let failed_fs = Arc::clone(&fs);
        spawn_blocking_with_failure(move || {
            let result = if in_terminal {
                launcher
                    .run_command_in_terminal(&cmd_for_task, &local_cwd, &env)
                    .map(|()| CommandOutput {
                        exit_code: Some(0),
                        stdout: String::new(),
                        stderr: String::new(),
                    })
            } else {
                launcher.run_command(&cmd_for_task, &local_cwd, &env)
            };
            Message::ConsoleCommandFinished {
                id: run_id,
                command: cmd_for_task,
                result,
                reload_cwd: cwd,
                reload_fs: FsRef(fs),
                in_terminal,
            }
        }, move |error| Message::ConsoleCommandFinished {
            id: run_id,
            command,
            result: Err(error.to_string()),
            reload_cwd: failed_cwd,
            reload_fs: FsRef(failed_fs),
            in_terminal,
        })
    }

    pub(super) fn handle_console_command_finished(
        &mut self,
        id: u64,
        command: String,
        result: Result<CommandOutput, String>,
        reload_cwd: PathBuf,
        reload_fs: Arc<dyn FileSystem>,
        in_terminal: bool,
    ) -> Task<Message> {
        let applied = self.console.finish_run(id, command, result, in_terminal);
        if !applied {
            return Task::none();
        }
        // Only auto-reload when running inline; external terminals are interactive and
        // may still be running.
        if in_terminal {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for side in [Side::Left, Side::Right] {
            let tab = self.panel_tabs(side).active_tab();
            if Arc::ptr_eq(&tab.fs, &reload_fs) && tab.cwd == reload_cwd {
                tasks.push(self.start_load_active(
                    side,
                    reload_cwd.clone(),
                    LoadMode::Reload {
                        select_name: None,
                        scroll_into_view: false,
                        preserve_error: false,
                    },
                ));
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn open_command_help(&mut self) -> Task<Message> {
        self.menus.open = None;
        if let Some(id) = self.windows.command_help {
            self.windows.focused = Some(id);
            window::gain_focus(id)
        } else {
            let (id, task) = window::open(window::Settings {
                size: Size::new(560.0, 420.0),
                resizable: true,
                position: window::Position::Centered,
                ..base_window_settings()
            });
            self.windows.command_help = Some(id);
            self.windows.focused = Some(id);
            task.then(window::gain_focus)
        }
    }

    pub(super) fn close_command_help(&mut self) -> Task<Message> {
        if let Some(id) = self.windows.command_help.take() {
            if self.windows.focused == Some(id) {
                self.windows.focused = Some(self.windows.main);
            }
            window::close(id)
        } else {
            Task::none()
        }
    }
}
