use crate::app::{Dialog, Message, QuickFilterMode, TopMenu, CONSOLE_INPUT_ID, DIALOG_INPUT_ID};
use crate::icons::IconSet;
use crate::theme::{
    console_input_style, dialog_button_style, dialog_primary_button_style, divider_style,
    flat_button_style, menu_bar_button_style, menu_dropdown_style, to_color, toolbar_style,
};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{
    button, column, container, mouse_area, progress_bar, row, scrollable, text, text_input,
    tooltip, Space,
};
use iced::{Element, Font, Length, Padding};
use sought_config::{CommandExecutionMode, FontSpec, MIN_FONT_SIZE};
use sought_console::{Console, ConsoleOutput, BUILTIN_HELP};
use sought_elevate::ElevationStatus;
use sought_fs::{
    format_size, ConflictResolution, FileConflict, FileEntry, FileOpKind, FileOpProgress,
    PermissionPrompt,
};
use sought_theme::AppPalette;

#[cfg(target_os = "macos")]
const RELOAD_TOOLTIP: &str = "Reload (⌘R)";
#[cfg(not(target_os = "macos"))]
const RELOAD_TOOLTIP: &str = "Reload (Ctrl+R)";

#[cfg(target_os = "macos")]
const SHORTCUT_SELECT_ALL: &str = "⌘A";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SELECT_ALL: &str = "Ctrl+A";

#[cfg(target_os = "macos")]
const SHORTCUT_SELECT_NONE: &str = "⌘⇧A";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SELECT_NONE: &str = "Ctrl+Shift+A";

#[cfg(target_os = "macos")]
const SHORTCUT_SELECT_SAME_EXT: &str = "⌘Num+";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_SELECT_SAME_EXT: &str = "Ctrl+Num+";

#[cfg(target_os = "macos")]
const SHORTCUT_COPY: &str = "⌘C";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_COPY: &str = "Ctrl+C";

#[cfg(target_os = "macos")]
const SHORTCUT_CUT: &str = "⌘X";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_CUT: &str = "Ctrl+X";

#[cfg(target_os = "macos")]
const SHORTCUT_PASTE: &str = "⌘V";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_PASTE: &str = "Ctrl+V";

#[cfg(target_os = "macos")]
const SHORTCUT_COPY_PATHS: &str = "⌘⇧C";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_COPY_PATHS: &str = "Ctrl+Shift+C";

#[cfg(target_os = "macos")]
const SHORTCUT_QUICK_DEFAULT: &str = "⌘S";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_QUICK_DEFAULT: &str = "Ctrl+S";

#[cfg(target_os = "macos")]
const SHORTCUT_QUICK_ALT: &str = "⌘⇧S";
#[cfg(not(target_os = "macos"))]
const SHORTCUT_QUICK_ALT: &str = "Ctrl+Shift+S";

fn menu_bar_button<'a>(
    label: &'a str,
    menu: TopMenu,
    open_menu: Option<TopMenu>,
    palette: AppPalette,
    font: Option<Font>,
    font_size: f32,
) -> Element<'a, Message> {
    let label_text = match font {
        Some(f) => text(label).font(f).size(font_size),
        None => text(label).size(font_size),
    };
    let btn = button(label_text)
        .padding(Padding::from([4, 10]))
        .style(menu_bar_button_style(palette, open_menu == Some(menu)))
        .on_press(Message::ToggleMenu(menu));

    mouse_area(btn)
        .on_enter(Message::HoverMenu(menu))
        .into()
}

pub fn view_menu_bar<'a>(
    palette: AppPalette,
    open_menu: Option<TopMenu>,
    toolbar_font: &FontSpec,
) -> Element<'a, Message> {
    let font = sought_preview::resolve_optional_font(toolbar_font);
    let font_size = toolbar_font.clamped_size() as f32;
    let edit_btn = menu_bar_button("Edit", TopMenu::Edit, open_menu, palette, font, font_size);
    let mark_btn = menu_bar_button("Mark", TopMenu::Mark, open_menu, palette, font, font_size);
    let config_btn = menu_bar_button(
        "Configuration",
        TopMenu::Configuration,
        open_menu,
        palette,
        font,
        font_size,
    );
    let help_btn = menu_bar_button("Help", TopMenu::Help, open_menu, palette, font, font_size);

    let trailing_spacer: Element<'a, Message> = if open_menu.is_some() {
        mouse_area(Space::new().width(Length::Fill).height(24.0))
            .on_press(Message::CloseMenus)
            .into()
    } else {
        Space::new().width(Length::Fill).into()
    };

    let bar = container(
        row![edit_btn, mark_btn, config_btn, help_btn, trailing_spacer]
            .spacing(2)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([2, 6]))
    .style(toolbar_style(palette));

    column![
        bar,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
    ]
    .into()
}

pub fn view_icon_bar<'a>(
    palette: AppPalette,
    icons: &'a IconSet,
    quick_view_active: bool,
    elevation_status: ElevationStatus,
    toolbar_font: &FontSpec,
) -> Element<'a, Message> {
    let font = sought_preview::resolve_optional_font(toolbar_font);
    let item_size = (toolbar_font.clamped_size() as f32 - 1.0).max(MIN_FONT_SIZE as f32);
    let apply_font = |t: iced::widget::Text<'a>| match font {
        Some(f) => t.font(f),
        None => t,
    };
    let reload_btn = button(icons.reload.view(18.0))
        .padding(Padding::from([5, 7]))
        .style(flat_button_style(palette))
        .on_press(Message::ReloadActive);

    let reload_with_tip = tooltip(
        reload_btn,
        container(apply_font(text(RELOAD_TOOLTIP).size(item_size)))
            .padding(Padding::from([4, 8]))
            .style(menu_dropdown_style(palette)),
        tooltip::Position::Bottom,
    );

    let qv_btn = button(apply_font(
        text("Quick View")
            .size(item_size)
            .color(to_color(if quick_view_active {
                palette.accent
            } else {
                palette.window_fg
            })),
    ))
    .padding(Padding::from([5, 8]))
    .style(flat_button_style(palette))
    .on_press(Message::ToggleQuickView);

    let qv_with_tip = tooltip(
        qv_btn,
        container(apply_font(
            text(if cfg!(target_os = "macos") {
                "Quick View (⌘Q)"
            } else {
                "Quick View (Ctrl+Q)"
            })
            .size(item_size),
        ))
        .padding(Padding::from([4, 8]))
        .style(menu_dropdown_style(palette)),
        tooltip::Position::Bottom,
    );

    let mut bar_row = row![reload_with_tip, qv_with_tip, Space::new().width(Length::Fill)]
        .spacing(4)
        .align_y(Vertical::Center);

    if elevation_status.active {
        let label = match elevation_status.idle_remaining {
            Some(rem) if !rem.is_zero() => {
                let secs = rem.as_secs();
                format!("Elevated ({}:{:02})", secs / 60, secs % 60)
            }
            _ => "Elevated".to_string(),
        };
        let badge = container(
            row![
                apply_font(
                    text(label)
                        .size(item_size)
                        .color(to_color(palette.warning_fg)),
                ),
                button(apply_font(
                    text("Drop")
                        .size(item_size)
                        .color(to_color(palette.warning_fg)),
                ))
                .padding(Padding::from([2, 8]))
                .style(dialog_button_style(palette))
                .on_press(Message::DropElevatedPrivileges),
            ]
            .spacing(6)
            .align_y(Vertical::Center),
        )
        .padding(Padding::from([2, 6]))
        .style(menu_dropdown_style(palette));
        bar_row = bar_row.push(badge);
    }

    let bar = container(bar_row)
    .width(Length::Fill)
    .padding(Padding::from([3, 6]))
    .style(toolbar_style(palette));

    column![
        bar,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
    ]
    .into()
}

pub fn view_console_bar<'a>(
    cwd: &str,
    console: &'a Console,
    palette: AppPalette,
) -> Element<'a, Message> {
    let prompt = text(format!("{cwd} >"))
        .size(13)
        .color(to_color(palette.muted_fg))
        .wrapping(text::Wrapping::None);

    let input = text_input("Enter command...", &console.input)
        .id(CONSOLE_INPUT_ID)
        .on_input(Message::ConsoleChanged)
        .on_submit(Message::ConsoleSubmit)
        .size(13)
        .padding(Padding::from([4, 8]))
        .style(console_input_style(palette));

    let wrapped_input = mouse_area(input).on_press(Message::ConsoleFocused);

    let bar = container(
        row![prompt, wrapped_input]
            .spacing(8)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([5, 8]))
    .style(toolbar_style(palette));

    let mut col = column![
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
    ];

    if let Some(output) = &console.output {
        col = col.push(view_console_output(output, palette));
        col = col.push(
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        );
    }

    col.push(bar).into()
}

fn view_console_output<'a>(output: &'a ConsoleOutput, palette: AppPalette) -> Element<'a, Message> {
    let (badge_text, badge_color) = if output.running {
        ("running".to_string(), to_color(palette.warning_fg))
    } else if output.error.is_some() {
        ("error".to_string(), to_color(palette.danger_fg))
    } else if output.in_terminal {
        ("terminal".to_string(), to_color(palette.success_fg))
    } else if let Some(code) = output.exit_code {
        let color = if code == 0 {
            to_color(palette.success_fg)
        } else {
            to_color(palette.danger_fg)
        };
        (format!("exit {code}"), color)
    } else {
        ("done".to_string(), to_color(palette.muted_fg))
    };

    let close_btn = button(text("×").size(13))
        .padding(Padding::from([1, 6]))
        .style(flat_button_style(palette))
        .on_press(Message::ConsoleClearOutput);

    let header = row![
        text(format!("$ {}", output.command))
            .size(12)
            .font(Font::MONOSPACE)
            .color(to_color(palette.window_fg))
            .width(Length::Fill),
        text(badge_text).size(12).color(badge_color),
        close_btn,
    ]
    .spacing(8)
    .align_y(Vertical::Center);

    let mut body = column![].spacing(4).width(Length::Fill);

    if let Some(err) = &output.error {
        body = body.push(
            text(err)
                .size(12)
                .font(Font::MONOSPACE)
                .color(to_color(palette.danger_fg)),
        );
    }

    let stdout_trimmed = output.stdout.trim_end_matches(['\r', '\n']);
    if !stdout_trimmed.is_empty() {
        body = body.push(
            text(stdout_trimmed)
                .size(12)
                .font(Font::MONOSPACE)
                .color(to_color(palette.view_fg)),
        );
    }

    let stderr_trimmed = output.stderr.trim_end_matches(['\r', '\n']);
    if !stderr_trimmed.is_empty() {
        body = body.push(
            text(stderr_trimmed)
                .size(12)
                .font(Font::MONOSPACE)
                .color(to_color(palette.danger_fg)),
        );
    }

    let has_body = output.error.is_some()
        || !stdout_trimmed.is_empty()
        || !stderr_trimmed.is_empty();

    let mut content = column![header].spacing(4).width(Length::Fill);
    if has_body {
        content = content.push(
            scrollable(body)
                .width(Length::Fill)
                .height(Length::Shrink),
        );
    }

    container(content)
        .width(Length::Fill)
        .max_height(150.0)
        .padding(Padding::from([6, 10]))
        .style(move |_| iced::widget::container::Style {
            background: Some(iced::Background::Color(to_color(palette.view_bg))),
            text_color: Some(to_color(palette.view_fg)),
            ..Default::default()
        })
        .into()
}

pub fn view_command_help_window<'a>(
    execution_mode: CommandExecutionMode,
    palette: AppPalette,
) -> Element<'a, Message> {
    let mut list = column![].spacing(6).width(Length::Fill);
    for entry in BUILTIN_HELP {
        list = list.push(
            row![
                text(entry.usage)
                    .size(12)
                    .font(Font::MONOSPACE)
                    .color(to_color(palette.window_fg))
                    .width(190),
                text(entry.description)
                    .size(12)
                    .color(to_color(palette.muted_fg))
                    .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Vertical::Top),
        );
    }

    let close_btn = button(text("Close").size(13))
        .padding(Padding::from([6, 18]))
        .style(dialog_primary_button_style(palette))
        .on_press(Message::CloseCommandHelp);

    let header = column![
        text("Command Line Built-ins").size(16),
        text(format!(
            "Shortcuts: > focus  •  Escape return to panel  •  Up/Down history  •  Mode: {execution_mode}"
        ))
        .size(12)
        .color(to_color(palette.muted_fg)),
    ]
    .spacing(4);

    let footer = row![Space::new().width(Length::Fill), close_btn]
        .width(Length::Fill)
        .align_y(Vertical::Center);

    container(
        column![
            header,
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            scrollable(list)
                .width(Length::Fill)
                .height(Length::Fill),
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            footer,
        ]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(16)
    .style(toolbar_style(palette))
    .into()
}

fn menu_item_row<'a>(
    label: &'a str,
    shortcut: &'a str,
    width: f32,
    palette: AppPalette,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        row![
            text(label).size(13).width(Length::Fill),
            text(shortcut)
                .size(12)
                .color(to_color(palette.muted_fg))
                .align_x(Horizontal::Right),
        ]
        .spacing(12)
        .align_y(Vertical::Center),
    )
    .width(width)
    .padding(Padding::from([6, 12]))
    .style(flat_button_style(palette))
    .on_press(on_press)
    .into()
}

pub fn view_edit_dropdown<'a>(palette: AppPalette) -> Element<'a, Message> {
    let items = column![
        menu_item_row("Copy", SHORTCUT_COPY, 260.0, palette, Message::ClipboardCopy),
        menu_item_row("Cut", SHORTCUT_CUT, 260.0, palette, Message::ClipboardCut),
        menu_item_row("Paste", SHORTCUT_PASTE, 260.0, palette, Message::ClipboardPaste),
        menu_item_row(
            "Copy Path(s)",
            SHORTCUT_COPY_PATHS,
            260.0,
            palette,
            Message::ClipboardCopyPaths
        ),
        container(Space::new().width(260.0).height(1)).style(divider_style(palette)),
        menu_item_row(
            "New File from Clipboard...",
            "",
            260.0,
            palette,
            Message::ClipboardNewFromClipboard
        ),
    ];

    let menu = container(items).padding(2).style(menu_dropdown_style(palette));

    let overlay = container(menu)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            left: 6.0,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay).on_press(Message::CloseMenus).into()
}

pub fn view_mark_dropdown<'a>(
    palette: AppPalette,
    hide_non_matching: bool,
) -> Element<'a, Message> {
    let (search_shortcut, filter_shortcut) = if hide_non_matching {
        (SHORTCUT_QUICK_ALT, SHORTCUT_QUICK_DEFAULT)
    } else {
        (SHORTCUT_QUICK_DEFAULT, SHORTCUT_QUICK_ALT)
    };
    let items = column![
        menu_item_row(
            "Select All",
            SHORTCUT_SELECT_ALL,
            280.0,
            palette,
            Message::SelectAll
        ),
        menu_item_row(
            "Select None",
            SHORTCUT_SELECT_NONE,
            280.0,
            palette,
            Message::SelectNone
        ),
        menu_item_row(
            "Select all with same extension",
            SHORTCUT_SELECT_SAME_EXT,
            280.0,
            palette,
            Message::SelectSameExtension
        ),
        container(Space::new().width(280.0).height(1)).style(divider_style(palette)),
        menu_item_row(
            "Quick Search",
            search_shortcut,
            280.0,
            palette,
            Message::OpenQuickFilter(QuickFilterMode::Search)
        ),
        menu_item_row(
            "Quick Filter",
            filter_shortcut,
            280.0,
            palette,
            Message::OpenQuickFilter(QuickFilterMode::Filter)
        ),
    ];

    let menu = container(items).padding(2).style(menu_dropdown_style(palette));

    let overlay = container(menu)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            left: 52.0,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay).on_press(Message::CloseMenus).into()
}

pub fn view_configuration_dropdown<'a>(palette: AppPalette) -> Element<'a, Message> {
    let options_item = menu_item_row("Options", "", 160.0, palette, Message::OpenOptions);

    let menu = container(column![options_item])
        .padding(2)
        .style(menu_dropdown_style(palette));

    let overlay = container(menu)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            left: 104.0,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay).on_press(Message::CloseMenus).into()
}

pub fn view_help_dropdown<'a>(palette: AppPalette) -> Element<'a, Message> {
    let about_item = menu_item_row("About", "", 140.0, palette, Message::OpenAbout);

    let menu = container(column![about_item])
        .padding(2)
        .style(menu_dropdown_style(palette));

    let overlay = container(menu)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            left: 208.0,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay).on_press(Message::CloseMenus).into()
}

pub fn view_about_window<'a>(palette: AppPalette, icons: &'a IconSet) -> Element<'a, Message> {
    let icon = icons.app_icon.view(48.0);

    container(
        column![
            row![
                icon,
                column![
                    text("sought").size(22),
                    text(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .size(13)
                        .color(to_color(palette.muted_fg)),
                ]
                .spacing(2),
            ]
            .spacing(12)
            .align_y(Vertical::Center),
            Space::new().height(8),
            text("A cross-platform, keyboard-centered dual-panel file browser built in Rust with iced.")
                .size(13),
            Space::new().height(Length::Fill),
            row![
                Space::new().width(Length::Fill),
                button(text("Close").size(13))
                    .padding(Padding::from([6, 16]))
                    .style(dialog_button_style(palette))
                    .on_press(Message::CloseAbout),
            ],
        ]
        .spacing(6)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(20)
    .style(toolbar_style(palette))
    .into()
}

pub fn view_dialog_window<'a>(dialog: &'a Dialog, palette: AppPalette) -> Element<'a, Message> {
    if let Dialog::ElevationConfirm {
        title,
        summary,
        detail,
        os_message,
    } = dialog
    {
        let mut body = column![
            text(title.as_str())
                .size(14)
                .color(to_color(palette.warning_fg)),
            text(summary.as_str()).size(13),
            container(column![text(detail.as_str()).size(12)].spacing(4))
                .width(Length::Fill)
                .padding(10)
                .style(menu_dropdown_style(palette)),
        ]
        .spacing(8)
        .height(Length::Fill);

        if !os_message.is_empty() {
            body = body.push(
                text(format!("OS error: {os_message}"))
                    .size(11)
                    .color(to_color(palette.muted_fg)),
            );
        }

        body = body.push(Space::new().height(Length::Fill));
        body = body.push(
            row![
                Space::new().width(Length::Fill),
                button(text("Cancel").size(13))
                    .padding(Padding::from([6, 16]))
                    .style(dialog_button_style(palette))
                    .on_press(Message::DialogCancel),
                button(text("Elevate & Retry").size(13))
                    .padding(Padding::from([6, 16]))
                    .style(dialog_primary_button_style(palette))
                    .on_press(Message::DialogConfirm),
            ]
            .spacing(8),
        );

        return container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(18)
            .style(toolbar_style(palette))
            .into();
    }

    if matches!(dialog, Dialog::LockedTabNotice) {
        return container(
            column![
                text("Cannot change directory because this tab is locked.").size(13),
                text(
                    "Unlock the tab or disable \"Prevent changing directory in locked tabs\" in Options."
                )
                .size(12)
                .color(to_color(palette.muted_fg)),
                Space::new().height(Length::Fill),
                row![
                    Space::new().width(Length::Fill),
                    button(text("OK").size(13))
                        .padding(Padding::from([6, 16]))
                        .style(dialog_primary_button_style(palette))
                        .on_press(Message::DialogConfirm),
                ],
            ]
            .spacing(10)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(18)
        .style(toolbar_style(palette))
        .into();
    }

    if let Dialog::Delete { targets } = dialog {
        let prompt = if targets.len() == 1 {
            let name = targets[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| targets[0].to_string_lossy().into_owned());
            format!("Delete '{name}'?")
        } else {
            format!("Delete {} item(s)?", targets.len())
        };

        return container(
            column![
                text(prompt).size(13),
                text("This action cannot be undone.")
                    .size(12)
                    .color(to_color(palette.muted_fg)),
                Space::new().height(Length::Fill),
                row![
                    Space::new().width(Length::Fill),
                    button(text("Cancel").size(13))
                        .padding(Padding::from([6, 16]))
                        .style(dialog_button_style(palette))
                        .on_press(Message::DialogCancel),
                    button(text("Delete").size(13))
                        .padding(Padding::from([6, 16]))
                        .style(dialog_primary_button_style(palette))
                        .on_press(Message::DialogConfirm),
                ]
                .spacing(8),
            ]
            .spacing(10)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(18)
        .style(toolbar_style(palette))
        .into();
    }

    if let Dialog::CreateFromClipboard { filename, data } = dialog {
        let size_str = format_size(data.bytes.len() as u64);
        let summary = match data.dimensions {
            Some((w, h)) => format!("{} — {}×{} ({size_str})", data.kind.label(), w, h),
            None => format!("{} ({size_str})", data.kind.label()),
        };

        let input = text_input("File name", filename.as_str())
            .id(DIALOG_INPUT_ID)
            .on_input(Message::DialogInputChanged)
            .on_submit(Message::DialogConfirm)
            .size(13)
            .padding(Padding::from([6, 8]))
            .style(console_input_style(palette));

        return container(
            column![
                text("Save clipboard content as:").size(13),
                text(summary)
                    .size(12)
                    .color(to_color(palette.muted_fg)),
                input,
                Space::new().height(Length::Fill),
                row![
                    Space::new().width(Length::Fill),
                    button(text("Cancel").size(13))
                        .padding(Padding::from([6, 16]))
                        .style(dialog_button_style(palette))
                        .on_press(Message::DialogCancel),
                    button(text("Save").size(13))
                        .padding(Padding::from([6, 16]))
                        .style(dialog_primary_button_style(palette))
                        .on_press(Message::DialogConfirm),
                ]
                .spacing(8),
            ]
            .spacing(8)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(18)
        .style(toolbar_style(palette))
        .into();
    }

    let (label, placeholder, value, confirm_label) = match dialog {
        Dialog::CreateDir { input } => (
            "Enter new folder name:".to_string(),
            "Folder name",
            input.as_str(),
            "Create",
        ),
        Dialog::CreateFile { input } => (
            "Enter new file name:".to_string(),
            "File name",
            input.as_str(),
            "Create & Edit",
        ),
        Dialog::Copy { sources, dest } => (
            format!("Copy {} item(s) to:", sources.len()),
            "Destination directory",
            dest.as_str(),
            "Copy",
        ),
        Dialog::Move { sources, dest } => (
            format!("Move {} item(s) to:", sources.len()),
            "Destination directory",
            dest.as_str(),
            "Move",
        ),
        Dialog::Rename { source, input } => {
            let name = source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| source.to_string_lossy().into_owned());
            (
                format!("Rename '{name}' to:"),
                "New name",
                input.as_str(),
                "Rename",
            )
        }
        Dialog::CopyToName { source, input } => {
            let name = source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| source.to_string_lossy().into_owned());
            (
                format!("Copy '{name}' to:"),
                "New name",
                input.as_str(),
                "Copy",
            )
        }
        Dialog::OpenWith { path, app } => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            (
                format!("Open '{name}' with:"),
                "Application command (e.g. kate, code, gimp)",
                app.as_str(),
                "Open",
            )
        }
        Dialog::CreateFromClipboard { .. }
        | Dialog::Delete { .. }
        | Dialog::LockedTabNotice
        | Dialog::ElevationConfirm { .. } => {
            unreachable!()
        }
    };

    let input = text_input(placeholder, value)
        .id(DIALOG_INPUT_ID)
        .on_input(Message::DialogInputChanged)
        .on_submit(Message::DialogConfirm)
        .size(13)
        .padding(Padding::from([6, 8]))
        .style(console_input_style(palette));

    container(
        column![
            text(label).size(13),
            input,
            Space::new().height(Length::Fill),
            row![
                Space::new().width(Length::Fill),
                button(text("Cancel").size(13))
                    .padding(Padding::from([6, 16]))
                    .style(dialog_button_style(palette))
                    .on_press(Message::DialogCancel),
                button(text(confirm_label).size(13))
                    .padding(Padding::from([6, 16]))
                    .style(dialog_primary_button_style(palette))
                    .on_press(Message::DialogConfirm),
            ]
            .spacing(8),
        ]
        .spacing(10)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(18)
    .style(toolbar_style(palette))
    .into()
}

fn conflict_entry_card<'a>(
    heading: &'a str,
    entry: &'a FileEntry,
    palette: AppPalette,
    icons: &'a IconSet,
) -> Element<'a, Message> {
    let name = entry.display_file_name();
    let date = if entry.date_text.is_empty() {
        "Unknown date"
    } else {
        entry.date_text.as_str()
    };
    let size = if entry.size_text.is_empty() {
        "-"
    } else {
        entry.size_text.as_str()
    };

    container(
        column![
            text(heading)
                .size(11)
                .color(to_color(palette.muted_fg)),
            row![
                icons.icon_for(entry, false).view(28.0),
                column![
                    text(name)
                        .size(13)
                        .wrapping(text::Wrapping::None),
                    text(format!("Modified: {date}"))
                        .size(11)
                        .color(to_color(palette.muted_fg)),
                    text(format!("Size: {size}"))
                        .size(11)
                        .color(to_color(palette.muted_fg)),
                ]
                .spacing(2)
                .width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Vertical::Center),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .padding(Padding::from([10, 12]))
    .style(menu_dropdown_style(palette))
    .into()
}

fn mnemonic_label<'a>(
    prefix: &'a str,
    mnemonic: &'a str,
    suffix: &'a str,
    palette: AppPalette,
) -> Element<'a, Message> {
    let underline_color = to_color(palette.button_fg);
    let key_char = column![
        text(mnemonic).size(13).wrapping(text::Wrapping::None),
        container(Space::new().width(Length::Fill).height(1)).style(move |_| container::Style {
            background: Some(iced::Background::Color(underline_color)),
            ..Default::default()
        }),
    ]
    .width(Length::Shrink);

    let mut r = row![].spacing(0).align_y(Vertical::Top);
    if !prefix.is_empty() {
        r = r.push(text(prefix).size(13).wrapping(text::Wrapping::None));
    }
    r = r.push(key_char);
    if !suffix.is_empty() {
        r = r.push(text(suffix).size(13).wrapping(text::Wrapping::None));
    }
    r.into()
}

/// Interactive window shown when a copy/move operation encounters an existing destination path.
pub fn view_conflict_window<'a>(
    conflict: &'a FileConflict,
    selected: ConflictResolution,
    palette: AppPalette,
    icons: &'a IconSet,
) -> Element<'a, Message> {
    let verb = match conflict.kind {
        FileOpKind::Copy => "copying",
        FileOpKind::Move => "moving",
        FileOpKind::Delete => "deleting",
    };

    let btn_el = |content: Element<'a, Message>, res: ConflictResolution| {
        let mut b = button(content).padding(Padding::from([6, 14]));
        b = if res == selected {
            b.style(dialog_primary_button_style(palette))
        } else {
            b.style(dialog_button_style(palette))
        };
        b.on_press(Message::ResolveConflict(res))
    };

    let btn = |label: &'static str, res: ConflictResolution| {
        btn_el(text(label).size(13).into(), res)
    };

    let btn_mnemonic = |prefix: &'static str,
                        mnemonic: &'static str,
                        suffix: &'static str,
                        res: ConflictResolution| {
        btn_el(mnemonic_label(prefix, mnemonic, suffix, palette), res)
    };

    container(
        column![
            text(format!(
                "An item with the same name already exists when {verb}:"
            ))
            .size(13),
            row![
                conflict_entry_card("Existing file", &conflict.dst, palette, icons),
                conflict_entry_card("File to add", &conflict.src, palette, icons),
            ]
            .spacing(10)
            .width(Length::Fill),
            Space::new().height(Length::Fill),
            row![
                btn_mnemonic("Over", "w", "rite", ConflictResolution::Overwrite),
                btn_mnemonic(
                    "Overwrite ",
                    "O",
                    "lder",
                    ConflictResolution::OverwriteOlder
                ),
                btn("Overwrite All", ConflictResolution::OverwriteAll),
                btn_mnemonic("Auto-", "R", "ename", ConflictResolution::AutoRename),
            ]
            .spacing(8),
            row![
                btn_mnemonic("", "S", "kip", ConflictResolution::Skip),
                btn_mnemonic("Skip ", "A", "ll", ConflictResolution::SkipAll),
                Space::new().width(Length::Fill),
                btn("Cancel", ConflictResolution::Cancel),
            ]
            .spacing(8),
        ]
        .spacing(10)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(18)
    .style(toolbar_style(palette))
    .into()
}

/// Interactive mid-operation window shown when a copy, move, or delete hits a permission error.
pub fn view_permission_prompt_window<'a>(
    prompt: &'a PermissionPrompt,
    authorizing: bool,
    palette: AppPalette,
) -> Element<'a, Message> {
    let op_label = match prompt.op_kind {
        FileOpKind::Copy => "copy",
        FileOpKind::Move => "move",
        FileOpKind::Delete => "delete",
    };

    let mut body = column![
        text(format!("Permission denied during {op_label}"))
            .size(14)
            .color(to_color(palette.warning_fg)),
        container(
            column![
                text(prompt.detail.as_str()).size(12),
                text(format!("Action: {}", prompt.action.label()))
                    .size(11)
                    .color(to_color(palette.muted_fg)),
                text(format!("Path: {}", prompt.path.display()))
                    .size(11)
                    .color(to_color(palette.muted_fg)),
            ]
            .spacing(4),
        )
        .width(Length::Fill)
        .padding(10)
        .style(menu_dropdown_style(palette)),
    ]
    .spacing(8)
    .height(Length::Fill);

    if let Some(sec) = &prompt.secondary_path {
        body = body.push(
            text(format!("Target: {}", sec.display()))
                .size(11)
                .color(to_color(palette.muted_fg)),
        );
    }

    if authorizing {
        body = body.push(
            text("Waiting for OS authorization...")
                .size(12)
                .color(to_color(palette.accent)),
        );
    } else if !prompt.os_message.is_empty() {
        body = body.push(
            text(format!("OS error: {}", prompt.os_message))
                .size(11)
                .color(to_color(palette.muted_fg)),
        );
    }

    body = body.push(Space::new().height(Length::Fill));
    body = body.push(
        row![
            button(text("Elevate This Item").size(13))
                .padding(Padding::from([6, 12]))
                .style(dialog_button_style(palette))
                .on_press_maybe((!authorizing).then_some(Message::ResolvePermissionSingle)),
            button(text("Elevate Entire Operation").size(13))
                .padding(Padding::from([6, 12]))
                .style(dialog_button_style(palette))
                .on_press_maybe((!authorizing).then_some(Message::ResolvePermissionAllForOp)),
            button(text("Skip").size(13))
                .padding(Padding::from([6, 12]))
                .style(dialog_button_style(palette))
                .on_press(Message::ResolvePermissionSkip),
            Space::new().width(Length::Fill),
            button(text("Cancel").size(13))
                .padding(Padding::from([6, 12]))
                .style(dialog_button_style(palette))
                .on_press(Message::ResolvePermissionCancel),
        ]
        .spacing(8),
    );

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(18)
        .style(toolbar_style(palette))
        .into()
}

pub fn view_progress_window<'a>(
    prog: &'a FileOpProgress,
    palette: AppPalette,
) -> Element<'a, Message> {
    let verb = match prog.kind {
        FileOpKind::Copy => "Copying",
        FileOpKind::Move => "Moving",
        FileOpKind::Delete => "Deleting",
    };
    let current = if prog.current_item.is_empty() {
        "Preparing...".to_string()
    } else {
        prog.current_item.clone()
    };
    let files_line = format!("Files: {} / {}", prog.files_done, prog.files_total);
    let bytes_line = if prog.bytes_total > 0 {
        format!(
            "Size: {} / {}",
            format_size(prog.bytes_done),
            format_size(prog.bytes_total)
        )
    } else {
        String::new()
    };

    container(
        column![
            text(format!("{verb}: {current}"))
                .size(13)
                .wrapping(text::Wrapping::None),
            progress_bar(0.0..=1.0, prog.fraction()),
            row![
                text(files_line).size(12).color(to_color(palette.muted_fg)),
                Space::new().width(Length::Fill),
                text(bytes_line).size(12).color(to_color(palette.muted_fg)),
            ],
            Space::new().height(Length::Fill),
            row![
                Space::new().width(Length::Fill),
                button(text("Cancel").size(13))
                    .padding(Padding::from([6, 16]))
                    .style(dialog_button_style(palette))
                    .on_press(Message::CancelActiveOp),
            ],
        ]
        .spacing(10)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(18)
    .style(toolbar_style(palette))
    .into()
}
