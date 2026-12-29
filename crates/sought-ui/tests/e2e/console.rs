use crate::common::{primary_mod, TestHarness};
use iced::keyboard::key::Named;
use iced::keyboard::Modifiers;
use sought_config::DirectTypingAction;
use sought_ui::app::{Message, Side};
use std::path::PathBuf;

#[test]
fn console_focus_blocks_shortcuts_and_releases_on_focus_check() {
    let mut h = TestHarness::new_with_fixture();

    h.update(Message::ConsoleFocused);
    let before_cursor = h.app.active_panel().cursor;
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, before_cursor);

    // Ctrl+R is also suppressed while the console input has focus.
    h.fs.add_file("/home/alex/projects/sought/console_new.txt", b"hi".as_slice());
    h.press_char_with_mods("r", primary_mod());
    assert!(!h.active_entry_names().contains(&"console_new.txt".to_string()));

    // Once focus check reports the console input lost focus, shortcuts resume.
    h.update(Message::ConsoleFocusChecked(false));
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.active_panel().cursor, before_cursor + 1);
    h.press_char_with_mods("r", primary_mod());
    assert!(h.active_entry_names().contains(&"console_new.txt".to_string()));
}

#[test]
fn console_focus_shortcut_builtins_and_history_navigation() {
    let mut h = TestHarness::new_with_fixture();

    // `>` (with or without Shift) focuses the command line.
    h.press_char_with_mods(">", Modifiers::SHIFT);
    assert!(h.app.console().focused);

    // `pwd` displays active panel cwd.
    h.update(Message::ConsoleChanged("pwd".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(
        h.app.console().output.as_ref().unwrap().stdout,
        "/home/alex/projects/sought"
    );

    // `cd ..` and `cd -` navigate on MockFs.
    h.update(Message::ConsoleChanged("cd ..".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, PathBuf::from("/home/alex/projects"));

    h.update(Message::ConsoleChanged("cd -".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(
        h.app.active_panel().cwd,
        PathBuf::from("/home/alex/projects/sought")
    );

    // `export` and `unset` manage session env vars.
    h.update(Message::ConsoleChanged("export MY_VAR=hello".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(
        h.app.console().env.get("MY_VAR").map(String::as_str),
        Some("hello")
    );
    h.update(Message::ConsoleChanged("unset MY_VAR".into()));
    h.update(Message::ConsoleSubmit);
    assert!(!h.app.console().env.contains_key("MY_VAR"));

    // `history` displays recorded commands.
    h.update(Message::ConsoleChanged("history".into()));
    h.update(Message::ConsoleSubmit);
    let hist_out = h.app.console().output.as_ref().unwrap().stdout.clone();
    assert!(hist_out.contains("pwd"));
    assert!(hist_out.contains("cd .."));

    // `clear` removes the output strip.
    h.update(Message::ConsoleChanged("clear".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.console().output.is_none());

    // `refresh` reloads the active panel.
    h.fs.add_file("/home/alex/projects/sought/refreshed.txt", b"x".as_slice());
    h.update(Message::ConsoleChanged("refresh".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.active_entry_names().contains(&"refreshed.txt".to_string()));

    // `help` opens the native popup window and Escape closes it.
    h.update(Message::ConsoleChanged("help".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.windows.command_help_window().is_some());
    h.press_named(Named::Escape);
    assert!(h.app.windows.command_help_window().is_none());

    // Up/Down history navigation preserves draft text.
    h.update(Message::ConsoleFocused);
    h.update(Message::ConsoleChanged("partial draft".into()));
    h.press_named(Named::ArrowUp);
    assert_eq!(h.app.console().input, "help");
    h.press_named(Named::ArrowDown);
    assert_eq!(h.app.console().input, "partial draft");

    // Escape returns focus to the active panel.
    h.press_named(Named::Escape);
    assert!(!h.app.console().focused);

    // Persisted command_history is saved in MemorySessionStore.
    let saved = h
        .session_store
        .current()
        .expect("session should be persisted after running commands");
    assert!(saved.command_history.contains(&"pwd".to_string()));
    assert!(saved.command_history.contains(&"help".to_string()));
}

#[test]
fn console_external_commands_respect_execution_mode_and_local_guard() {
    use sought_config::CommandExecutionMode;
    use sought_console::CommandOutput;
    use sought_ui::launcher::LaunchEvent;

    // Non-local MockFs blocks external commands with an inline error.
    let mut non_local = TestHarness::new_with_fixture();
    non_local.update(Message::ConsoleChanged("touch nope.txt".into()));
    non_local.update(Message::ConsoleSubmit);
    assert!(non_local.launcher.take_events().is_empty());
    let err = non_local
        .app
        .console()
        .output
        .as_ref()
        .and_then(|o| o.error.as_deref())
        .unwrap_or("");
    assert!(err.contains("local filesystem"));

    // Local-path MockFs in Inline mode runs via MockLauncher::RunCommand and passes env.
    let mut local = TestHarness::new_with_local_mock_fixture();
    local.launcher.set_next_command_result(Ok(CommandOutput {
        exit_code: Some(0),
        stdout: "142 budget-2026.csv\n".into(),
        stderr: String::new(),
    }));
    local.update(Message::ConsoleChanged("export MODE=fast".into()));
    local.update(Message::ConsoleSubmit);
    local
        .update(Message::ConsoleChanged("wc -l budget-2026.csv".into()));
    local.update(Message::ConsoleSubmit);

    let events = local.launcher.take_events();
    assert_eq!(
        events,
        vec![LaunchEvent::RunCommand {
            command: "wc -l budget-2026.csv".into(),
            cwd: PathBuf::from("/home/alex/projects/sought"),
            env: vec![("MODE".into(), "fast".into())],
        }]
    );
    let out = local.app.console().output.as_ref().unwrap();
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(out.stdout, "142 budget-2026.csv\n");

    // ExternalTerminal mode runs via MockLauncher::RunCommandInTerminal.
    local.update(Message::SetCommandExecutionMode(
        CommandExecutionMode::ExternalTerminal,
    ));
    local.update(Message::ConsoleChanged("wget example.com".into()));
    local.update(Message::ConsoleSubmit);
    let events = local.launcher.take_events();
    assert_eq!(
        events,
        vec![LaunchEvent::RunCommandInTerminal {
            command: "wget example.com".into(),
            cwd: PathBuf::from("/home/alex/projects/sought"),
            env: vec![("MODE".into(), "fast".into())],
        }]
    );
    let ext_out = local.app.console().output.as_ref().unwrap();
    assert!(ext_out.in_terminal);
    assert!(ext_out.stdout.contains("wget example.com"));
}

#[test]
fn console_output_clears_on_dir_change_and_file_op_and_direct_typing_actions() {
    let mut h = TestHarness::new_with_fixture();

    // Directory change via Backspace clears inline output.
    h.update(Message::ConsoleChanged("pwd".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.console().output.is_some());
    h.press_named(Named::Backspace);
    assert!(h.app.console().output.is_none());

    // Starting a file operation (Copy) clears inline output.
    h.update(Message::ConsoleChanged("pwd".into()));
    h.update(Message::ConsoleSubmit);
    assert!(h.app.console().output.is_some());
    let file_idx = h
        .app
        .active_panel()
        .entries
        .iter()
        .position(|e| e.kind == sought_fs::EntryKind::File)
        .unwrap_or(1);
    h.update(Message::RowClicked(Side::Left, file_idx));
    h.press_named(Named::F5);
    assert!(h.app.dialog().is_some());
    h.press_named(Named::Enter);
    assert!(h.app.console().output.is_none());
    // Cancel and poll until the active operation window closes so main-window keys are active.
    if h.app.active_op_window().is_some() {
        h.update(Message::CancelActiveOp);
        for _ in 0..200 {
            h.update(Message::PollActiveOp);
            if h.app.active_op_window().is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    assert!(h.app.active_op_window().is_none());

    // With direct_typing_action = None (default), typing a letter does nothing.
    h.press_char_with_mods("g", Modifiers::empty());
    assert!(!h.app.console().focused);
    assert!(!h.app.active_panel().filter_active);

    // With direct_typing_action = CommandPrompt, typing a letter focuses the console and inserts it.
    h.update(Message::SetDirectTypingAction(
        DirectTypingAction::CommandPrompt,
    ));
    h.press_char_with_mods("l", Modifiers::empty());
    assert!(h.app.console().focused);
    assert_eq!(h.app.console().input, "l");
    h.press_named(Named::Escape);
    assert!(!h.app.console().focused);

    // Quick filtering takes priority when active even with CommandPrompt enabled.
    h.update(Message::ConsoleChanged(String::new()));
    h.press_char_with_mods("r", Modifiers::CTRL | Modifiers::ALT);
    assert!(h.app.active_panel().filter_active);
    h.press_char_with_mods("x", Modifiers::empty());
    assert!(!h.app.console().focused);
    assert!(h.app.console().input.is_empty());
    h.press_named(Named::Escape);
    assert!(!h.app.active_panel().filter_active);

    // With direct_typing_action = QuickSearchFilter, typing a letter starts quick filter.
    h.update(Message::SetDirectTypingAction(
        DirectTypingAction::QuickSearchFilter,
    ));
    h.press_char_with_mods("d", Modifiers::empty());
    assert!(h.app.active_panel().filter_active);
    assert_eq!(h.app.active_panel().filter, "d");
    assert!(!h.app.console().focused);
}

#[test]
fn cd_history_offset_moves_back_without_truncating_forward() {
    let mut h = TestHarness::new_with_fixture();
    let start = h.app.active_panel().cwd.clone();
    let parent = start.parent().unwrap().to_path_buf();
    let grandparent = parent.parent().unwrap().to_path_buf();
    let root = PathBuf::from("/");

    h.update(Message::BreadcrumbClicked(Side::Left, parent.clone()));
    h.update(Message::BreadcrumbClicked(Side::Left, grandparent.clone()));
    h.update(Message::BreadcrumbClicked(Side::Left, root.clone()));
    assert_eq!(
        h.app.active_panel().history.entries,
        vec![
            start.clone(),
            parent.clone(),
            grandparent.clone(),
            root.clone()
        ]
    );
    assert_eq!(h.app.active_panel().history.index, 3);

    // `cd -1` steps back one directory without truncating forward history.
    h.update(Message::ConsoleChanged("cd -1".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, grandparent);
    assert_eq!(h.app.active_panel().history.index, 2);
    assert_eq!(h.app.active_panel().history.entries.len(), 4);

    // `cd -2` steps back two more directories (to `start`).
    h.update(Message::ConsoleChanged("cd -2".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, start);
    assert_eq!(h.app.active_panel().history.index, 0);
    assert_eq!(h.app.active_panel().history.entries.len(), 4);

    // Out-of-range offset reports an error and leaves cwd/history unchanged.
    h.update(Message::ConsoleChanged("cd -1".into()));
    h.update(Message::ConsoleSubmit);
    assert_eq!(h.app.active_panel().cwd, start);
    let err = h
        .app
        .console()
        .output
        .as_ref()
        .and_then(|o| o.error.as_deref())
        .unwrap_or("");
    assert!(err.contains("no earlier directory"));

    // Forward history is still intact after `cd -N`.
    let primary = if cfg!(target_os = "macos") {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL
    };
    h.press_named_with_mods(Named::ArrowRight, primary);
    assert_eq!(h.app.active_panel().cwd, parent);
    assert_eq!(h.app.active_panel().history.index, 1);
}
