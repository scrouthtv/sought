use crate::app::{
    ContextMenuState, ContextSubmenu, DirHistory, DriveContextMenuState, Message, Side,
    TabContextMenuState,
};
use crate::theme::{
    dialog_button_style, divider_style, flat_button_style, menu_dropdown_style, to_color,
    toolbar_style,
};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{
    button, column, container, mouse_area, progress_bar, row, scrollable, text, Space,
};
use iced::{Element, Length, Padding, Point, Size};
use sought_fs::{format_size, EntryKind, FileEntry};
use sought_theme::AppPalette;

const MENU_WIDTH: f32 = 176.0;
const SUBMENU_WIDTH: f32 = 156.0;
const MENU_HEIGHT_ESTIMATE: f32 = 248.0;
const TAB_MENU_WIDTH: f32 = 148.0;
const TAB_MENU_HEIGHT_ESTIMATE: f32 = 64.0;
const HISTORY_MENU_WIDTH: f32 = 300.0;
const HISTORY_MENU_MAX_HEIGHT: f32 = 280.0;

/// Floating dropdown listing a tab's directory history (most recent at the top).
pub fn view_history_dropdown<'a>(
    side: Side,
    history: &'a DirHistory,
    top_y: f32,
    window_size: Size,
    palette: AppPalette,
) -> Element<'a, Message> {
    let menu_w = HISTORY_MENU_WIDTH.min((window_size.width - 16.0).max(160.0));
    let panel_w = (window_size.width - 18.0) * 0.5;
    let right_edge = match side {
        Side::Left => 6.0 + panel_w,
        Side::Right => window_size.width - 6.0,
    };
    let left = (right_edge - menu_w).clamp(4.0, (window_size.width - menu_w - 4.0).max(4.0));
    let top = top_y.clamp(4.0, (window_size.height - 64.0).max(4.0));

    let mut items = column![].spacing(1).width(Length::Fill);
    for (idx, path) in history.entries.iter().enumerate().rev() {
        let is_current = idx == history.index;
        let label = path.to_string_lossy().into_owned();
        let marker = if is_current { "●" } else { " " };
        let fg = if is_current {
            to_color(palette.accent)
        } else {
            to_color(palette.window_fg)
        };
        let marker_fg = if is_current {
            to_color(palette.accent)
        } else {
            to_color(palette.muted_fg)
        };
        let item = button(
            row![
                text(marker).size(10).color(marker_fg).width(12),
                text(label)
                    .size(13)
                    .color(fg)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(4)
            .align_y(Vertical::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([5, 10]))
        .style(flat_button_style(palette))
        .on_press(Message::HistoryEntryClicked(side, idx));

        items = items.push(container(item).width(Length::Fill).clip(true));
    }

    let list_height = ((history.entries.len() as f32) * 28.0 + 6.0).min(HISTORY_MENU_MAX_HEIGHT);
    let dropdown = container(scrollable(items).height(Length::Fixed(list_height)))
        .width(menu_w)
        .padding(2)
        .style(menu_dropdown_style(palette));

    let overlay = container(dropdown)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top,
            left,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay)
        .on_press(Message::CloseHistoryDropdown)
        .into()
}

/// Floating context menu opened by right-clicking a drive button.
pub fn view_drive_context_menu<'a>(
    menu: &'a DriveContextMenuState,
    window_size: Size,
    palette: AppPalette,
) -> Element<'a, Message> {
    let mut items = column![].spacing(1).width(Length::Fill);

    if menu.is_mounted {
        items = items.push(context_item("Open", palette, Message::DriveContextOpen));
        items = items.push(context_item(
            "Open in New Tab",
            palette,
            Message::DriveContextOpenNewTab,
        ));
    } else if menu.can_mount {
        items = items.push(context_item("Mount", palette, Message::DriveContextMount));
    } else {
        items = items.push(
            container(text("Mount").size(13).color(to_color(palette.muted_fg)))
                .width(Length::Fill)
                .padding(Padding::from([6, 12])),
        );
    }

    if menu.can_unmount || menu.can_eject {
        items = items.push(
            container(Space::new().width(Length::Fill).height(1))
                .padding(Padding::from([2, 6]))
                .style(divider_style(palette)),
        );
    }
    if menu.can_unmount {
        items = items.push(context_item("Unmount", palette, Message::DriveContextUnmount));
    }
    if menu.can_eject {
        items = items.push(context_item(
            "Safely Eject",
            palette,
            Message::DriveContextEject,
        ));
    }

    items = items.push(
        container(Space::new().width(Length::Fill).height(1))
            .padding(Padding::from([2, 6]))
            .style(divider_style(palette)),
    );
    items = items.push(context_item(
        "Refresh Drives",
        palette,
        Message::DriveContextRefresh,
    ));

    let menu_box = container(items)
        .width(TAB_MENU_WIDTH + 16.0)
        .padding(2)
        .style(menu_dropdown_style(palette));

    let left = menu
        .position
        .x
        .clamp(4.0, (window_size.width - TAB_MENU_WIDTH - 20.0).max(4.0));
    let top = menu
        .position
        .y
        .clamp(4.0, (window_size.height - 160.0).max(4.0));

    let overlay = container(menu_box)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top,
            left,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay)
        .on_press(Message::CloseDriveContextMenu)
        .into()
}

/// Floating context menu opened by right-clicking a tab.
pub fn view_tab_context_menu<'a>(
    menu: &'a TabContextMenuState,
    window_size: Size,
    palette: AppPalette,
) -> Element<'a, Message> {
    let close_btn: Element<'a, Message> = if menu.can_close {
        context_item("Close tab", palette, Message::TabContextClose)
    } else {
        container(
            text("Close tab")
                .size(13)
                .color(to_color(palette.muted_fg)),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 12]))
        .into()
    };

    let lock_label = if menu.locked {
        "Unlock tab"
    } else {
        "Lock tab"
    };
    let lock_btn = context_item(lock_label, palette, Message::TabContextToggleLock);

    let main_menu = container(column![close_btn, lock_btn].spacing(1))
        .width(TAB_MENU_WIDTH)
        .padding(2)
        .style(menu_dropdown_style(palette));

    let left = menu
        .position
        .x
        .clamp(4.0, (window_size.width - TAB_MENU_WIDTH - 4.0).max(4.0));
    let top = menu
        .position
        .y
        .clamp(4.0, (window_size.height - TAB_MENU_HEIGHT_ESTIMATE - 4.0).max(4.0));

    let overlay = container(main_menu)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top,
            left,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay)
        .on_press(Message::CloseTabContextMenu)
        .into()
}

/// Compact progress indicator shown next to the cursor while holding right-click.
pub fn view_hold_indicator<'a>(
    pos: Point,
    progress: f32,
    window_size: Size,
    palette: AppPalette,
) -> Element<'a, Message> {
    let indicator_w = 56.0;
    let indicator_h = 20.0;
    let left = (pos.x + 14.0).clamp(4.0, (window_size.width - indicator_w - 4.0).max(4.0));
    let top = (pos.y + 14.0).clamp(4.0, (window_size.height - indicator_h - 4.0).max(4.0));

    let pill = container(
        column![
            progress_bar(0.0..=1.0, progress.clamp(0.0, 1.0))
                .girth(Length::Fixed(5.0)),
        ]
        .align_x(Horizontal::Center),
    )
    .width(indicator_w)
    .padding(Padding::from([5, 6]))
    .style(menu_dropdown_style(palette));

    container(pill)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top,
            left,
            right: 0.0,
            bottom: 0.0,
        })
        .into()
}

/// Floating drag badge shown next to the cursor during an active in-app drag.
pub fn view_drag_badge<'a>(
    pos: Point,
    label: &'a str,
    is_move: bool,
    valid_target: bool,
    window_size: Size,
    palette: AppPalette,
) -> Element<'a, Message> {
    let badge_w = 180.0;
    let badge_h = 28.0;
    let offset_x = 28.0;
    let offset_y = 36.0;
    let left = (pos.x + offset_x).clamp(4.0, (window_size.width - badge_w - 4.0).max(4.0));
    let top = (pos.y + offset_y).clamp(4.0, (window_size.height - badge_h - 4.0).max(4.0));

    let action_label = if is_move { "Move" } else { "Copy" };
    let action_color = if is_move {
        to_color(palette.warning_fg)
    } else if valid_target {
        to_color(palette.accent)
    } else {
        to_color(palette.muted_fg)
    };

    let pill = container(
        row![
            text(action_label).size(12).color(action_color),
            text(label)
                .size(12)
                .wrapping(text::Wrapping::None)
                .color(to_color(palette.window_fg)),
        ]
        .spacing(6)
        .align_y(Vertical::Center),
    )
    .max_width(badge_w)
    .clip(true)
    .padding(Padding::from([5, 8]))
    .style(menu_dropdown_style(palette));

    container(pill)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top,
            left,
            right: 0.0,
            bottom: 0.0,
        })
        .into()
}

fn context_item<'a>(
    label: &'a str,
    palette: AppPalette,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        text(label)
            .size(13)
            .width(Length::Fill)
            .wrapping(text::Wrapping::None),
    )
    .width(Length::Fill)
    .padding(Padding::from([6, 12]))
    .style(flat_button_style(palette))
    .on_press(on_press)
    .into()
}

const OPEN_WITH_SUBMENU_WIDTH: f32 = 230.0;
const OPEN_WITH_NAME_MAX_CHARS: usize = 24;
const OPEN_WITH_DEFAULT_NAME_MAX_CHARS: usize = 18;

fn abbreviate_app_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    // Avoid leaving a dangling space right before the ellipsis.
    while out.ends_with(' ') {
        out.pop();
    }
    out.push('…');
    out
}

/// Floating context menu opened by holding right-click or instant right-click.
pub fn view_context_menu<'a>(
    menu: &'a ContextMenuState,
    always_open: bool,
    window_size: Size,
    palette: AppPalette,
) -> Element<'a, Message> {
    let has_target = menu.target_entry.is_some();
    let is_dir = menu
        .target_entry
        .as_ref()
        .is_some_and(|e| e.kind.is_dir_like());
    let has_open_with = menu.open_with.is_some();

    let open_with_label = if always_open {
        "Always open with"
    } else {
        "Open with"
    };
    let open_with_item: Option<Element<'a, Message>> = if has_open_with {
        Some(
            mouse_area(
                button(
                    row![
                        text(open_with_label)
                            .size(13)
                            .width(Length::Fill)
                            .wrapping(text::Wrapping::None),
                        text("▸").size(12).color(to_color(palette.muted_fg)),
                    ]
                    .align_y(Vertical::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([6, 12]))
                .style(flat_button_style(palette))
                .on_press(Message::ContextToggleOpenWithSubmenu),
            )
            .on_enter(Message::ContextShowOpenWithSubmenu)
            .into(),
        )
    } else {
        None
    };

    let delete_btn: Element<'a, Message> = if has_target {
        context_item("Delete", palette, Message::ContextDelete)
    } else {
        container(text("Delete").size(13).color(to_color(palette.muted_fg)))
            .width(Length::Fill)
            .padding(Padding::from([6, 12]))
            .into()
    };

    let properties_btn: Element<'a, Message> = if has_target {
        context_item("Properties", palette, Message::ContextProperties)
    } else {
        container(
            text("Properties")
                .size(13)
                .color(to_color(palette.muted_fg)),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 12]))
        .into()
    };

    let new_item = mouse_area(
        button(
            row![
                text("New").size(13).width(Length::Fill),
                text("▸").size(12).color(to_color(palette.muted_fg)),
            ]
            .align_y(Vertical::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 12]))
        .style(flat_button_style(palette))
        .on_press(Message::ContextToggleNewSubmenu),
    )
    .on_enter(Message::ContextShowNewSubmenu);

    let copy_btn: Element<'a, Message> = if has_target {
        context_item("Copy", palette, Message::ContextCopy)
    } else {
        container(text("Copy").size(13).color(to_color(palette.muted_fg)))
            .width(Length::Fill)
            .padding(Padding::from([6, 12]))
            .into()
    };

    let cut_btn: Element<'a, Message> = if has_target {
        context_item("Cut", palette, Message::ContextCut)
    } else {
        container(text("Cut").size(13).color(to_color(palette.muted_fg)))
            .width(Length::Fill)
            .padding(Padding::from([6, 12]))
            .into()
    };

    let copy_path_btn: Element<'a, Message> = if has_target {
        context_item("Copy Path", palette, Message::ContextCopyPaths)
    } else {
        container(
            text("Copy Path")
                .size(13)
                .color(to_color(palette.muted_fg)),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 12]))
        .into()
    };

    let paste_btn = context_item("Paste", palette, Message::ContextPaste);

    let mut menu_items = column![].spacing(1);
    if is_dir {
        menu_items = menu_items.push(context_item(
            "Open in new tab",
            palette,
            Message::ContextOpenInNewTab,
        ));
    } else if has_target {
        menu_items = menu_items.push(context_item(
            "Preview (F3)",
            palette,
            Message::ContextPreview,
        ));
    }
    if let Some(ow_item) = open_with_item {
        menu_items = menu_items.push(ow_item);
    }
    menu_items = menu_items
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(copy_btn)
        .push(cut_btn)
        .push(copy_path_btn)
        .push(paste_btn)
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(delete_btn)
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(properties_btn)
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(new_item);

    let main_menu = container(menu_items)
        .width(MENU_WIDTH)
        .padding(2)
        .style(menu_dropdown_style(palette));

    let base_top_offset = if has_target { 28.0 } else { 0.0 };
    let ow_offset = if has_open_with { 0.0 } else { -28.0 };
    let menu_height = MENU_HEIGHT_ESTIMATE + base_top_offset + ow_offset;
    let open_with_submenu_top = if has_target { 28.0 } else { 0.0 };
    let new_submenu_top = (216.0 + base_top_offset + ow_offset).max(0.0);

    let left = menu
        .position
        .x
        .clamp(4.0, (window_size.width - MENU_WIDTH - 4.0).max(4.0));
    let top = menu
        .position
        .y
        .clamp(4.0, (window_size.height - menu_height - 4.0).max(4.0));

    let active_submenu: Option<(f32, f32, Element<'a, Message>)> = match menu.open_submenu {
        Some(ContextSubmenu::New) => {
            let submenu = container(
                column![
                    context_item("Folder...", palette, Message::ContextNewFolder),
                    context_item("File...", palette, Message::ContextNewFile),
                    context_item(
                        "From Clipboard...",
                        palette,
                        Message::ContextNewFromClipboard,
                    ),
                ]
                .spacing(1),
            )
            .width(SUBMENU_WIDTH)
            .padding(2)
            .style(menu_dropdown_style(palette));
            Some((SUBMENU_WIDTH, new_submenu_top, submenu.into()))
        }
        Some(ContextSubmenu::OpenWith) => menu.open_with.as_ref().map(|ow| {
            let ow_width = OPEN_WITH_SUBMENU_WIDTH;
            let mut items = column![].spacing(1);
            if ow.loading {
                items = items.push(
                    container(
                        text("Loading...")
                            .size(13)
                            .color(to_color(palette.muted_fg)),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([6, 12])),
                );
            } else if ow.apps.is_empty() {
                items = items.push(
                    container(
                        text("No registered apps")
                            .size(13)
                            .color(to_color(palette.muted_fg)),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([6, 12])),
                );
            } else {
                for app in &ow.apps {
                    let mut r = row![].spacing(8).align_y(Vertical::Center);
                    if let Some(icon) = ow.icons.get(&app.id) {
                        r = r.push(icon.view(16.0));
                    } else {
                        r = r.push(Space::new().width(16).height(16));
                    }
                    let max_chars = if app.is_default {
                        OPEN_WITH_DEFAULT_NAME_MAX_CHARS
                    } else {
                        OPEN_WITH_NAME_MAX_CHARS
                    };
                    let display_name = abbreviate_app_name(&app.name, max_chars);
                    r = r.push(
                        text(display_name)
                            .size(13)
                            .width(Length::Fill)
                            .wrapping(text::Wrapping::None),
                    );
                    if app.is_default {
                        r = r.push(
                            text("(default)")
                                .size(11)
                                .color(to_color(palette.muted_fg)),
                        );
                    }
                    items = items.push(
                        button(r)
                            .width(Length::Fill)
                            .padding(Padding::from([6, 12]))
                            .style(flat_button_style(palette))
                            .on_press(Message::ContextOpenWithApp(app.id.clone())),
                    );
                }
            }
            items = items
                .push(
                    container(Space::new().width(Length::Fill).height(1))
                        .style(divider_style(palette)),
                )
                .push(context_item(
                    "More options...",
                    palette,
                    Message::ContextOpenWith,
                ));

            let body: Element<'a, Message> = if ow.apps.len() > 10 {
                scrollable(items).height(300.0).into()
            } else {
                items.into()
            };

            let submenu = container(body)
                .width(ow_width)
                .padding(2)
                .style(menu_dropdown_style(palette));
            (ow_width, open_with_submenu_top, submenu.into())
        }),
        None => None,
    };

    let menu_widget: Element<'a, Message> = if let Some((sub_w, submenu_top, submenu)) =
        active_submenu
    {
        let open_left = left + MENU_WIDTH + sub_w + 6.0 > window_size.width;
        if open_left {
            let sub_left = (left - sub_w - 2.0).max(4.0);
            return mouse_area(
                container(
                    row![
                        container(column![Space::new().height(submenu_top), submenu]).width(sub_w),
                        Space::new().width(2),
                        main_menu,
                    ]
                    .align_y(Vertical::Top),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(Padding {
                    top,
                    left: sub_left,
                    right: 0.0,
                    bottom: 0.0,
                }),
            )
            .on_press(Message::CloseContextMenu)
            .into();
        }

        row![
            main_menu,
            Space::new().width(2),
            container(column![Space::new().height(submenu_top), submenu]),
        ]
        .align_y(Vertical::Top)
        .into()
    } else {
        main_menu.into()
    };

    let overlay = container(menu_widget)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top,
            left,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay)
        .on_press(Message::CloseContextMenu)
        .into()
}

/// Native window showing metadata properties for a single entry.
pub fn view_properties_window<'a>(entry: &'a FileEntry, palette: AppPalette) -> Element<'a, Message> {
    let kind_str = match entry.kind {
        EntryKind::Parent => "Parent directory",
        EntryKind::Dir => "Directory",
        EntryKind::File => "File",
        EntryKind::SymlinkDir => "Symbolic link (directory)",
        EntryKind::SymlinkFile => "Symbolic link (file)",
    };

    let size_str = match entry.size_bytes {
        Some(bytes) => format!("{} ({bytes} bytes)", format_size(bytes)),
        None => entry.size_text.clone(),
    };

    let display_name = entry.display_file_name();
    let mime_str = entry.mime_type.clone().unwrap_or_else(|| {
        if entry.kind.is_dir_like() {
            "inode/directory".to_string()
        } else {
            "unknown".to_string()
        }
    });
    let full_path = entry.path.to_string_lossy().into_owned();

    let field_row = |label: &'static str, value: String| {
        row![
            text(label)
                .size(13)
                .color(to_color(palette.muted_fg))
                .width(100),
            text(value).size(13).width(Length::Fill),
        ]
        .spacing(8)
    };

    container(
        column![
            text(display_name).size(18),
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            field_row("Type:", kind_str.to_string()),
            field_row("Path:", full_path),
            field_row("Size:", size_str),
            field_row("Modified:", entry.date_text.clone()),
            field_row("Attributes:", entry.attr_text.clone()),
            field_row("MIME type:", mime_str),
            Space::new().height(Length::Fill),
            row![
                Space::new().width(Length::Fill),
                button(text("Close").size(13))
                    .padding(Padding::from([6, 16]))
                    .style(dialog_button_style(palette))
                    .on_press(Message::CloseProperties),
            ],
        ]
        .spacing(8)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(18)
    .style(toolbar_style(palette))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbreviate_app_name_keeps_short_names_and_truncates_long_ones() {
        assert_eq!(abbreviate_app_name("Kate", 24), "Kate");
        assert_eq!(
            abbreviate_app_name("Visual Studio Code", 24),
            "Visual Studio Code"
        );
        assert_eq!(
            abbreviate_app_name("GNU Image Manipulation Program", 24),
            "GNU Image Manipulation…"
        );
        assert_eq!(
            abbreviate_app_name("GNU Image Manipulation Program", 18),
            "GNU Image Manipul…"
        );
    }
}
