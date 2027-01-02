use crate::app::Message;
use crate::theme::{
    dialog_button_style, divider_style, pick_list_menu_style, row_button_style, to_color,
    toolbar_style,
};
use iced::alignment::Vertical;
use iced::widget::{
    button, checkbox, column, container, keyed_column, pick_list, row, scrollable, slider, text,
    text_input, Space,
};
use iced::{Element, Length, Padding, Size};
use sought_config::{
    BreadcrumbSeparator, CommandExecutionMode, Config, CustomColorSlot, DirectTypingAction,
    DriveClickBehavior, FontArea, QuickFilterCase, QuickFilterShortcut, QuickViewTabBehavior,
    ResizableColumn, RightClickMode, ThemeMode, MAX_CHUNK_SIZE_KB, MAX_COLUMN_WIDTH, MAX_FONT_SIZE,
    MAX_MAX_AUTO_LOAD_MB, MIN_CHUNK_SIZE_KB, MIN_FONT_SIZE, MIN_MAX_AUTO_LOAD_MB,
    MIN_RIGHT_CLICK_HOLD_MS,
};
use sought_theme::{AppPalette, Rgb};
use std::collections::{HashMap, HashSet};

/// Identifier for a settings category in the Options window tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CategoryId {
    Appearance,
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
            Self::Appearance => "Appearance",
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
        id: CategoryId::Appearance,
        label: "Appearance",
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

/// Default logical window size for the native Options window, wide enough that
/// the longest dropdown option (`"Hold for menu (right-drag selects)"`) fits
/// on a single line without wrapping.
pub const OPTIONS_WINDOW_SIZE: Size = Size::new(820.0, 520.0);

fn options_pick_list<'a, T>(
    options: &'a [T],
    selected: T,
    on_select: impl Fn(T) -> Message + 'a,
    palette: AppPalette,
) -> iced::widget::PickList<'a, T, &'a [T], T, Message>
where
    T: ToString + PartialEq + Clone + 'a,
{
    pick_list(options, Some(selected), on_select)
        .on_open(Message::OptionsDropdownOpened)
        .on_close(Message::OptionsDropdownClosed)
        .menu_style(pick_list_menu_style(palette))
        .text_size(13)
        .padding(Padding::from([4, 8]))
}

/// Borrowed inputs for rendering the native Options window.
pub struct OptionsViewState<'a> {
    pub selected: CategoryId,
    pub expanded: &'a HashSet<CategoryId>,
    pub color_inputs: &'a HashMap<CustomColorSlot, String>,
    pub dropdown_reset_gen: u64,
    pub config: &'a Config,
    pub config_warnings: &'a [String],
    pub config_error: Option<&'a str>,
    pub palette: AppPalette,
    pub base_palette: AppPalette,
}

/// Render the native Options window with a category tree on the left, active settings
/// controls on the right, and a bottom status/close bar for config warnings or errors.
pub fn view_options_window<'a>(state: OptionsViewState<'a>) -> Element<'a, Message> {
    let OptionsViewState {
        selected,
        expanded,
        color_inputs,
        dropdown_reset_gen,
        config,
        config_warnings,
        config_error,
        palette,
        base_palette,
    } = state;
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
        CategoryId::Appearance => {
            let mut custom_header = row![
                text("Custom colors (#RRGGBB)").size(14),
                Space::new().width(Length::Fill),
            ]
            .align_y(Vertical::Center);
            if config.color.has_custom_colors() || !color_inputs.is_empty() {
                custom_header = custom_header.push(
                    button(text("Reset all").size(12))
                        .on_press(Message::ResetAllCustomColors)
                        .padding(Padding::from([3, 10]))
                        .style(dialog_button_style(palette)),
                );
            }

            let color_rows = column(CustomColorSlot::ALL.iter().map(|&slot| {
                let effective_rgb = palette_color_for_slot(palette, slot);
                let base_hex = palette_color_for_slot(base_palette, slot).to_hex();
                let draft = color_inputs
                    .get(&slot)
                    .map(String::as_str)
                    .or_else(|| config.color.get_custom(slot))
                    .unwrap_or("");
                let is_invalid = !draft.trim().is_empty() && Rgb::from_hex(draft).is_none();
                let has_value = !draft.is_empty() || config.color.get_custom(slot).is_some();

                let swatch = container(Space::new().width(18).height(18)).style(move |_| {
                    iced::widget::container::Style {
                        background: Some(iced::Background::Color(to_color(effective_rgb))),
                        border: iced::Border {
                            color: to_color(palette.border),
                            width: 1.0,
                            radius: 3.0.into(),
                        },
                        ..Default::default()
                    }
                });

                let mut r = row![
                    swatch,
                    text(format!("{}:", slot.label())).size(13).width(175),
                    text_input(&base_hex, draft)
                        .on_input(move |v| Message::SetCustomColorInput(slot, v))
                        .size(13)
                        .padding(Padding::from([4, 8]))
                        .width(100),
                ]
                .spacing(8)
                .align_y(Vertical::Center);

                if is_invalid {
                    r = r.push(
                        text("Invalid hex")
                            .size(11)
                            .color(to_color(palette.danger_fg)),
                    );
                }
                if has_value {
                    r = r.push(
                        button(text("Reset").size(12))
                            .on_press(Message::ResetCustomColor(slot))
                            .padding(Padding::from([3, 8]))
                            .style(dialog_button_style(palette)),
                    );
                }
                r.into()
            }))
            .spacing(6);

            column![
                row![
                    text("Theme mode:").size(13).width(201),
                    pick_list(
                        ThemeMode::ALL,
                        Some(config.color.theme_mode),
                        Message::SetThemeMode,
                    )
                    .text_size(13)
                    .padding(Padding::from([4, 8])),
                ]
                .spacing(8)
                .align_y(Vertical::Center),
                Space::new().height(6),
                custom_header,
                text("Leave blank to inherit from the selected theme mode.")
                    .size(12)
                    .color(to_color(palette.muted_fg)),
                color_rows,
                Space::new().height(10),
                text("Fonts").size(14),
                text("Leave typeface blank to use the default font for each area.")
                    .size(12)
                    .color(to_color(palette.muted_fg)),
                column(FontArea::ALL.iter().map(|&area| {
                    let spec = config.fonts.get(area);
                    let family_val = spec.family.as_deref().unwrap_or("");
                    let size_val = spec.clamped_size();
                    let dec_size = size_val.saturating_sub(1).max(MIN_FONT_SIZE);
                    let inc_size = size_val.saturating_add(1).min(MAX_FONT_SIZE);
                    let placeholder = match area {
                        FontArea::Previewer | FontArea::PreviewerCode => "Default monospace",
                        FontArea::FileList | FontArea::Toolbar | FontArea::PreviewerProse => {
                            "Default UI font"
                        }
                    };

                    let mut r = row![
                        text(format!("{}:", area.label())).size(13).width(155),
                        text_input(placeholder, family_val)
                            .on_input(move |v| Message::SetFontFamily(area, v))
                            .size(13)
                            .padding(Padding::from([4, 8]))
                            .width(150),
                        button(text("-").size(13))
                            .on_press(Message::SetFontSize(area, dec_size))
                            .padding(Padding::from([3, 8]))
                            .style(dialog_button_style(palette)),
                        text(format!("{size_val} px")).size(13).width(44),
                        button(text("+").size(13))
                            .on_press(Message::SetFontSize(area, inc_size))
                            .padding(Padding::from([3, 8]))
                            .style(dialog_button_style(palette)),
                    ]
                    .spacing(6)
                    .align_y(Vertical::Center);

                    if spec.is_custom_for(area) {
                        r = r.push(
                            button(text("Reset").size(12))
                                .on_press(Message::ResetFont(area))
                                .padding(Padding::from([3, 8]))
                                .style(dialog_button_style(palette)),
                        );
                    }
                    r.into()
                }))
                .spacing(6),
            ]
            .spacing(8)
            .into()
        }
        CategoryId::Columns => column![
            text("Column widths (px)").size(14),
            column(
                ResizableColumn::ALL.iter().map(|&col| {
                    let val = config.file_browsing.column_widths.get(col);
                    row![
                        text(format!("{}:", col.label())).size(13).width(80),
                        slider(
                            col.min_width()..=MAX_COLUMN_WIDTH,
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
                options_pick_list(
                    CommandExecutionMode::ALL,
                    config.command_line.execution_mode,
                    Message::SetCommandExecutionMode,
                    palette,
                ),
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
                    options_pick_list(
                        DriveClickBehavior::ALL,
                        config.drives.click_behavior,
                        Message::SetDriveClickBehavior,
                        palette,
                    ),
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
            checkbox(config.file_browsing.quick_filter_hide_non_matching)
                .label("Hide non-matching entries in quick search/filter (Filter mode)")
                .on_toggle(Message::SetQuickFilterHideNonMatching)
                .size(16)
                .text_size(13),
            Space::new().height(4),
            row![
                text("Breadcrumb separator:").size(13).width(220),
                options_pick_list(
                    BreadcrumbSeparator::ALL,
                    config.file_browsing.breadcrumb_separator,
                    Message::SetBreadcrumbSeparator,
                    palette,
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Direct typing in panel:").size(13).width(220),
                options_pick_list(
                    DirectTypingAction::ALL,
                    config.file_browsing.direct_typing_action,
                    Message::SetDirectTypingAction,
                    palette,
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Quick filter case sensitivity:").size(13).width(220),
                options_pick_list(
                    QuickFilterCase::ALL,
                    config.file_browsing.quick_filter_case_sensitivity,
                    Message::SetQuickFilterCase,
                    palette,
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Quick filter shortcut:").size(13).width(220),
                options_pick_list(
                    QuickFilterShortcut::ALL,
                    config.file_browsing.quick_filter_shortcut,
                    Message::SetQuickFilterShortcut,
                    palette,
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            row![
                text("Right-click behavior:").size(13).width(220),
                options_pick_list(
                    RightClickMode::ALL,
                    config.file_browsing.right_click_mode,
                    Message::SetRightClickMode,
                    palette,
                ),
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            {
                let hold_ms = config.file_browsing.clamped_right_click_hold_ms();
                let mut r = row![
                    text("Right-click hold delay:").size(13).width(220),
                    slider(
                        MIN_RIGHT_CLICK_HOLD_MS..=1500,
                        hold_ms.min(1500),
                        Message::SetRightClickHoldMs,
                    )
                    .step(50u32)
                    .width(180),
                    text(format!("{hold_ms} ms"))
                        .size(13)
                        .color(to_color(palette.muted_fg)),
                ]
                .spacing(8)
                .align_y(Vertical::Center);
                if config.file_browsing.right_click_mode == RightClickMode::InstantMenu {
                    r = r.push(
                        text("(hold mode only)")
                            .size(11)
                            .color(to_color(palette.muted_fg)),
                    );
                }
                r
            },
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
                    options_pick_list(
                        QuickViewTabBehavior::ALL,
                        config.preview.quick_view_tab_behavior,
                        Message::SetQuickViewTabBehavior,
                        palette,
                    ),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
                checkbox(config.preview.quick_view_follow_hover)
                    .label("Quick View follows mouse hover")
                    .on_toggle(Message::SetQuickViewFollowHover)
                    .size(16)
                    .text_size(13),
                row![
                    text("Remember previewer sessions:")
                        .size(13)
                        .color(to_color(palette.window_fg)),
                    options_pick_list(
                        sought_config::PreviewSessionPersistence::ALL,
                        config.preview.persist_sessions,
                        Message::SetPreviewPersistSessions,
                        palette,
                    ),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
                checkbox(config.preview.text_word_wrap)
                    .label("Word wrap in Text previewer")
                    .on_toggle(Message::SetPreviewTextWordWrap)
                    .size(16)
                    .text_size(13),
                checkbox(config.preview.code_word_wrap)
                    .label("Word wrap in Code previewer")
                    .on_toggle(Message::SetPreviewCodeWordWrap)
                    .size(16)
                    .text_size(13),
                checkbox(config.preview.hex_inspector_signed)
                    .label("Hex Data Inspector: Signed integers")
                    .on_toggle(Message::SetPreviewHexSigned)
                    .size(16)
                    .text_size(13),
                checkbox(config.preview.hex_inspector_big_endian)
                    .label("Hex Data Inspector: Big-endian byte order")
                    .on_toggle(Message::SetPreviewHexBigEndian)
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

    // Alternate between a stateless `column` and a stateful `keyed_column` whenever
    // `dropdown_reset_gen` bumps. `iced`'s `Tree::diff` compares widget `Tag`s, so flipping
    // between the two guarantees the subtree is recreated and any open `pick_list` resets
    // `is_open` to `false` (whereas changing a single `keyed_column` entry's key alone
    // keeps the existing child `Tree` alive when child count is unchanged).
    let settings_wrapper: Element<'a, Message> = if dropdown_reset_gen.is_multiple_of(2) {
        column![settings_body].width(Length::Fill).into()
    } else {
        keyed_column([(0u64, settings_body)])
            .width(Length::Fill)
            .into()
    };

    let right_pane = container(
        column![
            text(selected.title()).size(18),
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            Space::new().height(4),
            scrollable(
                container(settings_wrapper)
                    .width(Length::Fill)
                    .padding(Padding {
                        top: 0.0,
                        right: 8.0,
                        bottom: 8.0,
                        left: 0.0,
                    }),
            )
            .height(Length::Fill),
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

fn palette_color_for_slot(palette: AppPalette, slot: CustomColorSlot) -> Rgb {
    match slot {
        CustomColorSlot::WindowBg => palette.window_bg,
        CustomColorSlot::WindowFg => palette.window_fg,
        CustomColorSlot::ViewBg => palette.view_bg,
        CustomColorSlot::ViewAltBg => palette.view_alt_bg,
        CustomColorSlot::ViewFg => palette.view_fg,
        CustomColorSlot::Accent => palette.accent,
        CustomColorSlot::SelectionBg => palette.selection_bg,
        CustomColorSlot::SelectionFg => palette.selection_fg,
    }
}
