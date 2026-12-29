use crate::app::Message;
use crate::theme::{
    dialog_button_style, divider_style, row_button_style, to_color, toolbar_style,
};
use iced::alignment::Vertical;
use iced::widget::{
    button, checkbox, column, container, pick_list, row, scrollable, slider, text, text_input,
    Space,
};
use iced::{Element, Length, Padding};
use sought_config::{
    BreadcrumbSeparator, CommandExecutionMode, Config, DirectTypingAction, DriveClickBehavior,
    QuickFilterCase, QuickFilterShortcut, QuickViewTabBehavior, ResizableColumn, MAX_CHUNK_SIZE_KB,
    MAX_COLUMN_WIDTH, MAX_MAX_AUTO_LOAD_MB, MIN_CHUNK_SIZE_KB, MIN_COLUMN_WIDTH,
    MIN_MAX_AUTO_LOAD_MB,
};
use sought_theme::AppPalette;
use std::collections::HashSet;

/// Identifier for a settings category in the Options window tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CategoryId {
    Color,
    Columns,
    CommandLine,
    Drives,
    FileBrowsing,
    FileOperations,
    Preview,
}

impl CategoryId {
    /// Display title shown in the right-hand pane header.
    pub fn title(self) -> &'static str {
        match self {
            Self::Color => "Color",
            Self::Columns => "Columns",
            Self::CommandLine => "Command Line",
            Self::Drives => "Drives",
            Self::FileBrowsing => "File Browsing",
            Self::FileOperations => "File Operations",
            Self::Preview => "Preview",
        }
    }
}

/// Static node describing a category (and optional subcategories) in [`CATEGORY_TREE`].
pub struct CategoryNode {
    pub id: CategoryId,
    pub label: &'static str,
    pub children: &'static [CategoryNode],
}

/// Hierarchical category list rendered in the left sidebar of the Options window.
pub const CATEGORY_TREE: &[CategoryNode] = &[
    CategoryNode {
        id: CategoryId::Color,
        label: "Color",
        children: &[],
    },
    CategoryNode {
        id: CategoryId::Columns,
        label: "Columns",
        children: &[],
    },
    CategoryNode {
        id: CategoryId::CommandLine,
        label: "Command Line",
        children: &[],
    },
    CategoryNode {
        id: CategoryId::Drives,
        label: "Drives",
        children: &[],
    },
    CategoryNode {
        id: CategoryId::FileBrowsing,
        label: "File Browsing",
        children: &[],
    },
    CategoryNode {
        id: CategoryId::FileOperations,
        label: "File Operations",
        children: &[],
    },
    CategoryNode {
        id: CategoryId::Preview,
        label: "Preview",
        children: &[],
    },
];

const TREE_PANE_WIDTH: f32 = 210.0;

/// Render the native Options window with a category tree on the left, active settings
/// controls on the right, and a bottom status/close bar for config warnings or errors.
pub fn view_options_window<'a>(
    selected: CategoryId,
    expanded: &'a HashSet<CategoryId>,
    config: &'a Config,
    config_warnings: &'a [String],
    config_error: Option<&'a str>,
    palette: AppPalette,
) -> Element<'a, Message> {
    let mut tree_col = column![].spacing(1).width(Length::Fill);
    render_tree_nodes(
        CATEGORY_TREE,
        0,
        selected,
        expanded,
        palette,
        &mut tree_col,
    );

    let tree_pane = container(
        scrollable(tree_col)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(TREE_PANE_WIDTH)
    .height(Length::Fill)
    .padding(Padding::from([6, 4]))
    .style(move |_| iced::widget::container::Style {
        background: Some(iced::Background::Color(to_color(palette.view_bg))),
        text_color: Some(to_color(palette.view_fg)),
        ..Default::default()
    });

    let v_divider = container(Space::new().width(1).height(Length::Fill))
        .style(divider_style(palette));

    let settings_body: Element<'a, Message> = match selected {
        CategoryId::Color => text("No color options available yet.")
            .size(13)
            .color(to_color(palette.muted_fg))
            .into(),
        CategoryId::Columns => column![
            text("Column widths (px)").size(14),
            column(
                ResizableColumn::ALL.iter().map(|&col| {
                    let val = config.file_browsing.column_widths.get(col);
                    row![
                        text(format!("{}:", col.label())).size(13).width(80),
                        slider(
                            MIN_COLUMN_WIDTH..=MAX_COLUMN_WIDTH,
                            val,
                            move |v| Message::SetColumnWidth(col, v),
                        )
                        .on_release(Message::PersistConfig)
                        .width(200),
                        text(format!("{val} px")).size(13).width(60),
                    ]
                    .spacing(10)
                    .align_y(Vertical::Center)
                    .into()
                })
            )
            .spacing(6),
        ]
        .spacing(10)
        .into(),
        CategoryId::CommandLine => column![
            row![
                text("Command execution:").size(13).width(220),
                pick_list(
                    CommandExecutionMode::ALL,
                    Some(config.command_line.execution_mode),
                    Message::SetCommandExecutionMode,
                )
                .text_size(13)
                .padding(Padding::from([4, 8])),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(10)
        .into(),
        CategoryId::Drives => {
            let hidden_str = config.drives.hidden_mounts.join(", ");
            column![
                checkbox(config.drives.show_drive_bar)
                    .label("Show drive bar above each tab row")
                    .on_toggle(Message::SetShowDriveBar)
                    .size(16)
                    .text_size(13),
                checkbox(config.drives.show_home)
                    .label("Show Home shortcut button")
                    .on_toggle(Message::SetShowHomeDrive)
                    .size(16)
                    .text_size(13),
                checkbox(config.drives.show_unmounted)
                    .label("Show unmounted drives")
                    .on_toggle(Message::SetShowUnmountedDrives)
                    .size(16)
                    .text_size(13),
                checkbox(config.drives.show_ignored)
                    .label("Show ignored/system drives (override HintIgnore)")
                    .on_toggle(Message::SetShowIgnoredDrives)
                    .size(16)
                    .text_size(13),
                Space::new().height(4),
                row![
                    text("Clicking a mounted drive:").size(13).width(220),
                    pick_list(
                        DriveClickBehavior::ALL,
                        Some(config.drives.click_behavior),
                        Message::SetDriveClickBehavior,
                    )
                    .text_size(13)
                    .padding(Padding::from([4, 8])),
                ]
                .spacing(8)
                .align_y(Vertical::Center),
                row![
                    text("Hidden mounts (comma-separated):")
                        .size(13)
                        .width(220),
                    text_input("/boot/efi, /mnt/backup", &hidden_str)
                        .on_input(Message::SetHiddenMountsInput)
                        .size(13)
                        .padding(Padding::from([4, 8]))
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Vertical::Center),
            ]
            .spacing(10)
            .into()
        }
        CategoryId::FileBrowsing => column![
            checkbox(config.file_browsing.open_folder_on_single_click)
                .label("Open folders with single-click")
                .on_toggle(Message::SetOpenFolderOnSingleClick)
                .size(16)
                .text_size(13),
            checkbox(config.file_browsing.advance_cursor_on_select)
                .label("Advance cursor when selecting with Space")
                .on_toggle(Message::SetAdvanceCursorOnSelect)
                .size(16)
                .text_size(13),
            checkbox(config.file_browsing.auto_refresh)
                .label("Auto-refresh folders on external changes")
                .on_toggle(Message::SetAutoRefresh)
                .size(16)
                .text_size(13),
            checkbox(config.file_browsing.sort_ignore_leading_dot)
                .label("Ignore leading \".\" when sorting by filename")
                .on_toggle(Message::SetSortIgnoreLeadingDot)
                .size(16)
                .text_size(13),
            checkbox(config.file_browsing.prevent_locked_tab_navigation)
                .label("Prevent changing directory in locked tabs")
                .on_toggle(Message::SetPreventLockedTabNavigation)
                .size(16)
                .text_size(13),
            Space::new().height(4),
            row![
                text("Breadcrumb separator:").size(13).width(220),
                pick_list(
                    BreadcrumbSeparator::ALL,
                    Some(config.file_browsing.breadcrumb_separator),
                    Message::SetBreadcrumbSeparator,
                )
                .text_size(13)
                .padding(Padding::from([4, 8])),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Direct typing in panel:").size(13).width(220),
                pick_list(
                    DirectTypingAction::ALL,
                    Some(config.file_browsing.direct_typing_action),
                    Message::SetDirectTypingAction,
                )
                .text_size(13)
                .padding(Padding::from([4, 8])),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Quick filter case sensitivity:").size(13).width(220),
                pick_list(
                    QuickFilterCase::ALL,
                    Some(config.file_browsing.quick_filter_case_sensitivity),
                    Message::SetQuickFilterCase,
                )
                .text_size(13)
                .padding(Padding::from([4, 8])),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Quick filter shortcut:").size(13).width(220),
                pick_list(
                    QuickFilterShortcut::ALL,
                    Some(config.file_browsing.quick_filter_shortcut),
                    Message::SetQuickFilterShortcut,
                )
                .text_size(13)
                .padding(Padding::from([4, 8])),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        ]
        .spacing(10)
        .into(),
        CategoryId::FileOperations => text("No file operation options available yet.")
            .size(13)
            .color(to_color(palette.muted_fg))
            .into(),
        CategoryId::Preview => {
            let max_mb = config.preview.clamped_max_auto_load_mb();
            let chunk_kb = config.preview.clamped_chunk_size_kb();
            column![
                row![
                    text("Quick View Tab key:")
                        .size(13)
                        .color(to_color(palette.window_fg)),
                    pick_list(
                        QuickViewTabBehavior::ALL,
                        Some(config.preview.quick_view_tab_behavior),
                        Message::SetQuickViewTabBehavior,
                    )
                    .text_size(13),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
                checkbox(config.preview.quick_view_follow_hover)
                    .label("Quick View follows mouse hover")
                    .on_toggle(Message::SetQuickViewFollowHover)
                    .size(16)
                    .text_size(13),
                row![
                    text(format!("Max auto-load size: {max_mb} MiB"))
                        .size(13)
                        .color(to_color(palette.window_fg))
                        .width(Length::Fixed(210.0)),
                    slider(
                        MIN_MAX_AUTO_LOAD_MB..=MAX_MAX_AUTO_LOAD_MB,
                        max_mb,
                        Message::SetPreviewMaxAutoLoadMb,
                    )
                    .on_release(Message::PersistConfig)
                    .width(Length::Fixed(200.0)),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
                row![
                    text(format!("Streaming chunk size: {chunk_kb} KiB"))
                        .size(13)
                        .color(to_color(palette.window_fg))
                        .width(Length::Fixed(210.0)),
                    slider(
                        MIN_CHUNK_SIZE_KB..=MAX_CHUNK_SIZE_KB,
                        chunk_kb,
                        Message::SetPreviewChunkSizeKb,
                    )
                    .on_release(Message::PersistConfig)
                    .width(Length::Fixed(200.0)),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
            ]
            .spacing(12)
            .into()
        }
    };

    let right_pane = container(
        column![
            text(selected.title()).size(18),
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            Space::new().height(4),
            settings_body,
        ]
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(16)
    .style(toolbar_style(palette));

    let main_area = row![tree_pane, v_divider, right_pane]
        .width(Length::Fill)
        .height(Length::Fill);

    let status_element: Element<'a, Message> = if let Some(err) = config_error {
        text(err)
            .size(12)
            .color(to_color(palette.danger_fg))
            .into()
    } else if !config_warnings.is_empty() {
        let summary = if config_warnings.len() == 1 {
            config_warnings[0].clone()
        } else {
            format!("{} config warnings (see stderr)", config_warnings.len())
        };
        text(summary)
            .size(12)
            .color(to_color(palette.warning_fg))
            .into()
    } else {
        Space::new().width(Length::Fill).into()
    };

    let close_btn = button(text("Close").size(13))
        .padding(Padding::from([6, 16]))
        .style(dialog_button_style(palette))
        .on_press(Message::CloseOptions);

    let bottom_bar = container(
        row![
            container(status_element).width(Length::Fill),
            close_btn,
        ]
        .spacing(12)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([8, 12]))
    .style(toolbar_style(palette));

    column![
        main_area,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        bottom_bar,
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn render_tree_nodes<'a>(
    nodes: &'static [CategoryNode],
    depth: usize,
    selected: CategoryId,
    expanded: &HashSet<CategoryId>,
    palette: AppPalette,
    out: &mut iced::widget::Column<'a, Message>,
) {
    for node in nodes {
        let has_children = !node.children.is_empty();
        let is_expanded = expanded.contains(&node.id);
        let is_selected = node.id == selected;
        let indent = (depth as f32) * 14.0;

        let prefix = if has_children {
            if is_expanded { "▾ " } else { "▸ " }
        } else {
            "  "
        };

        let label = row![
            Space::new().width(indent),
            text(prefix).size(12),
            text(node.label).size(13),
        ]
        .align_y(Vertical::Center);

        let item = button(label)
            .width(Length::Fill)
            .padding(Padding::from([5, 8]))
            .style(row_button_style(palette, is_selected, false, true, false))
            .on_press(Message::SelectOptionsCategory(node.id));

        *out = std::mem::replace(out, column![]).push(item);

        if has_children && is_expanded {
            render_tree_nodes(node.children, depth + 1, selected, expanded, palette, out);
        }
    }
}
