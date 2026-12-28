use crate::app::{ContextMenuState, Message};
use crate::theme::{
    divider_style, flat_button_style, menu_dropdown_style, to_color, toolbar_style,
};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, mouse_area, progress_bar, row, text, Space};
use iced::{Element, Length, Padding, Point, Size};
use sought_fs::{detect_mime_from_bytes, format_size, EntryKind, FileEntry};
use sought_theme::AppPalette;

const MENU_WIDTH: f32 = 176.0;
const SUBMENU_WIDTH: f32 = 140.0;
const MENU_HEIGHT_ESTIMATE: f32 = 132.0;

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
        iced::Color::from_rgb8(246, 116, 0)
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

/// Floating context menu opened by holding right-click for 1 second.
pub fn view_context_menu<'a>(
    menu: &'a ContextMenuState,
    window_size: Size,
    palette: AppPalette,
) -> Element<'a, Message> {
    let has_target = menu.target_entry.is_some();
    let is_dir = menu
        .target_entry
        .as_ref()
        .is_some_and(|e| e.kind.is_dir_like());

    let open_with_btn: Element<'a, Message> = if has_target {
        context_item("Open with...", palette, Message::ContextOpenWith)
    } else {
        container(
            text("Open with...")
                .size(13)
                .color(to_color(palette.muted_fg)),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 12]))
        .into()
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

    let mut menu_items = column![].spacing(1);
    if is_dir {
        menu_items = menu_items.push(context_item(
            "Open in new tab",
            palette,
            Message::ContextOpenInNewTab,
        ));
    }
    menu_items = menu_items
        .push(open_with_btn)
        .push(delete_btn)
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(properties_btn)
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(new_item);

    let main_menu = container(menu_items)
        .width(MENU_WIDTH)
        .padding(2)
        .style(menu_dropdown_style(palette));

    let menu_height = if is_dir {
        MENU_HEIGHT_ESTIMATE + 28.0
    } else {
        MENU_HEIGHT_ESTIMATE
    };
    let submenu_top = if is_dir { 120 } else { 92 };

    let left = menu
        .position
        .x
        .clamp(4.0, (window_size.width - MENU_WIDTH - 4.0).max(4.0));
    let top = menu
        .position
        .y
        .clamp(4.0, (window_size.height - menu_height - 4.0).max(4.0));

    let menu_widget: Element<'a, Message> = if menu.new_submenu_open {
        let submenu = container(
            column![
                context_item("Folder...", palette, Message::ContextNewFolder),
                context_item("File...", palette, Message::ContextNewFile),
            ]
            .spacing(1),
        )
        .width(SUBMENU_WIDTH)
        .padding(2)
        .style(menu_dropdown_style(palette));

        let open_left = left + MENU_WIDTH + SUBMENU_WIDTH + 6.0 > window_size.width;
        if open_left {
            let sub_left = (left - SUBMENU_WIDTH - 2.0).max(4.0);
            return mouse_area(
                container(
                    row![
                        container(column![Space::new().height(submenu_top), submenu])
                            .width(SUBMENU_WIDTH),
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
    let mime_str = entry
        .mime_type
        .clone()
        .or_else(|| {
            detect_mime_from_bytes(&display_name, None, entry.kind.is_dir_like(), false)
        })
        .unwrap_or_else(|| {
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
                    .style(flat_button_style(palette))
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
