use crate::app::{DriveState, Message, QuickFilterMode, Side, TabGroup, FILTER_INPUT_ID};
use crate::icons::IconSet;
use crate::theme::{
    col_header_style, divider_style, drive_bar_style, drive_button_style, filter_input_style,
    filter_toggle_button_style, flat_button_style, menu_dropdown_style, panel_frame_style,
    panel_header_style, row_container_style, tab_bar_style, tab_item_style, to_color,
};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, sensor, stack, text, text_input, tooltip,
    Id, Space,
};
use iced::{font, mouse, Element, Font, Length, Padding};
use sought_config::{
    BreadcrumbSeparator, FileBrowsingConfig, FontSpec, QuickFilterCase, ResizableColumn,
    MAX_FONT_SIZE, MIN_FONT_SIZE,
};
use sought_drives::format_drive_tooltip;
use sought_fs::{EntryKind, SortKey, SortOrder, SortSpec};
use sought_theme::AppPalette;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Fixed height (in logical pixels) of each file row at default font size.
pub const ROW_HEIGHT: f32 = 22.0;

/// Compute file row height for a configured font size (22 px at default 13 px).
pub fn row_height_for_font_size(size: u16) -> f32 {
    (size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) as f32 + 9.0).max(18.0)
}

/// Compute file-list icon size for a configured font size (matches row height, 22 px at default 13 px).
pub fn icon_size_for_font_size(size: u16) -> f32 {
    row_height_for_font_size(size)
}

const SEP_W: f32 = 7.0;
const ROW_PAD_LEFT: f32 = 0.0;
const ROW_PAD_RIGHT: f32 = 4.0;
const FONT_SIZE: f32 = 13.0;
const TAB_MAX_WIDTH: f32 = 160.0;
const TAB_TITLE_MAX_CHARS: usize = 18;

/// Deterministic widget `Id` for a tab item so DnD hit-testing can query its layout bounds.
pub fn tab_widget_id(side: Side, idx: usize) -> Id {
    match side {
        Side::Left => Id::from(format!("sought-tab-left-{idx}")),
        Side::Right => Id::from(format!("sought-tab-right-{idx}")),
    }
}

/// Format a directory path as a tab title using its folder name (or full path for roots),
/// abbreviated with `"..."` if it exceeds `max_chars`.
pub fn tab_title(path: &Path, max_chars: usize) -> String {
    let raw = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());

    if raw.chars().count() <= max_chars {
        raw
    } else if max_chars <= 3 {
        ".".repeat(max_chars)
    } else {
        let truncated: String = raw.chars().take(max_chars - 3).collect();
        format!("{truncated}...")
    }
}

/// Visual drag-and-drop highlight state passed to [`view_panel`].
#[derive(Debug, Clone, Copy, Default)]
pub struct DragViewState {
    pub is_dragging: bool,
    pub hovered_row_target: Option<usize>,
    pub is_panel_drop_target: bool,
    pub hovered_tab: Option<usize>,
    pub track_row_hover: bool,
}

fn view_drive_bar<'a>(
    side: Side,
    drives: &'a DriveState,
    current_cwd: &'a Path,
    is_local_panel: bool,
    palette: AppPalette,
    icons: &'a IconSet,
) -> Element<'a, Message> {
    let active_id = drives.active_drive_for_path(current_cwd, is_local_panel);
    let mut items = row![].spacing(4).align_y(Vertical::Center);

    for drive in drives.drives() {
        let is_active = active_id == Some(&drive.id);
        let is_mounted = drive.state.is_mounted();
        let is_busy = drives.is_busy(&drive.id);
        let label = if is_busy {
            format!("{}…", drive.label)
        } else {
            drive.label.clone()
        };

        let icon = icons.drive_icon(drive.kind).view(14.0);
        let text_el = text(label)
            .size(FONT_SIZE - 1.5)
            .wrapping(text::Wrapping::None);

        let content = row![icon, text_el]
            .spacing(4)
            .align_y(Vertical::Center);

        let btn = button(content)
            .padding(Padding::from([2, 6]))
            .style(drive_button_style(palette, is_active, is_mounted, is_busy))
            .on_press(Message::DriveClicked(side, drive.id.clone()));

        let interactive = mouse_area(btn)
            .on_middle_press(Message::DriveMiddleClicked(side, drive.id.clone()))
            .on_right_press(Message::DriveRightClicked(side, drive.id.clone()));

        let tip_text = format_drive_tooltip(drive);
        let tip = container(text(tip_text).size(FONT_SIZE - 1.5))
            .padding(Padding::from([4, 8]))
            .style(menu_dropdown_style(palette));

        let with_tip = tooltip(interactive, tip, tooltip::Position::Bottom).gap(4.0);
        items = items.push(with_tip);
    }

    container(items.wrap().vertical_spacing(3.0))
        .width(Length::Fill)
        .padding(Padding::from([3, 6]))
        .style(drive_bar_style(palette))
        .into()
}

fn view_tab_bar<'a>(
    side: Side,
    tab_group: &'a TabGroup,
    active_panel: bool,
    palette: AppPalette,
    hovered_tab: Option<usize>,
) -> Element<'a, Message> {
    let show_close = tab_group.tabs.len() > 1;
    let mut tabs_row = row![].spacing(4).align_y(Vertical::Center);

    for (idx, tab) in tab_group.tabs.iter().enumerate() {
        let is_active_tab = idx == tab_group.active;
        let title = tab_title(&tab.cwd, TAB_TITLE_MAX_CHARS);

        let mut title_text = text(title)
            .size(FONT_SIZE - 1.0)
            .wrapping(text::Wrapping::None);
        if tab.locked {
            title_text = title_text.font(Font {
                weight: font::Weight::Bold,
                ..Font::DEFAULT
            });
        }

        let title_btn = button(title_text)
            .padding(Padding::from([2, 4]))
            .style(flat_button_style(palette))
            .on_press(Message::TabSelected(side, idx));

        let mut content = row![title_btn].spacing(2).align_y(Vertical::Center);
        if show_close && !tab.locked {
            let close_btn = button(
                text("×")
                    .size(FONT_SIZE - 1.0)
                    .wrapping(text::Wrapping::None),
            )
            .padding(Padding::from([1, 4]))
            .style(flat_button_style(palette))
            .on_press(Message::TabClose(side, idx));
            content = content.push(close_btn);
        }

        let tab_box = container(content)
            .id(tab_widget_id(side, idx))
            .max_width(TAB_MAX_WIDTH)
            .clip(true)
            .padding(Padding::from([1, 3]))
            .style(tab_item_style(
                palette,
                is_active_tab,
                active_panel,
                hovered_tab == Some(idx),
            ));

        let tab_interactive = mouse_area(tab_box)
            .on_double_click(Message::TabClose(side, idx))
            .on_middle_press(Message::TabClose(side, idx))
            .on_right_press(Message::TabRightClicked(side, idx))
            .on_enter(Message::TabDragHover(side, idx))
            .on_exit(Message::TabDragLeave(side, idx));
        tabs_row = tabs_row.push(tab_interactive);
    }

    let add_btn = button(
        text("+")
            .size(FONT_SIZE)
            .wrapping(text::Wrapping::None),
    )
    .padding(Padding::from([2, 6]))
    .style(flat_button_style(palette))
    .on_press(Message::TabNew(side));
    tabs_row = tabs_row.push(add_btn);

    let bar = container(tabs_row.wrap().vertical_spacing(3.0))
        .width(Length::Fill)
        .padding(Padding::from([3, 6]))
        .style(tab_bar_style(palette));

    mouse_area(bar)
        .on_double_click(Message::TabNew(side))
        .on_middle_press(Message::TabNew(side))
        .into()
}

fn col_header_button<'a>(
    label: &'a str,
    key: SortKey,
    sort: SortSpec,
    side: Side,
    width: Length,
    align: Horizontal,
    palette: AppPalette,
) -> Element<'a, Message> {
    let caption = if sort.key == key {
        let arrow = match sort.order {
            SortOrder::Asc => "▲",
            SortOrder::Desc => "▼",
        };
        format!("{label} {arrow}")
    } else {
        label.to_string()
    };

    button(
        text(caption)
            .size(FONT_SIZE - 1.0)
            .width(Length::Fill)
            .align_x(align)
            .wrapping(text::Wrapping::None),
    )
    .width(width)
    .padding(Padding::from([2, 2]))
    .style(flat_button_style(palette))
    .on_press(Message::SortColumnClicked(side, key))
    .into()
}

/// Draggable 1 px vertical divider with a wider hit target for resizing a column.
///
/// `dir` is `+1.0` when dragging right expands `col` (e.g. `Icon` on the left of `Name`),
/// or `-1.0` when dragging left expands `col` (columns to the right of `Name`).
fn col_separator<'a>(
    col: ResizableColumn,
    dir: f32,
    palette: AppPalette,
) -> Element<'a, Message> {
    let line = container(Space::new().width(1).height(16))
        .style(divider_style(palette));
    let hit = container(line)
        .width(SEP_W)
        .height(22)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center);

    mouse_area(hit)
        .on_press(Message::ColumnResizeStart(col, dir))
        .interaction(mouse::Interaction::ResizingHorizontally)
        .into()
}

/// Render a single tabular file browsing panel (tab bar, breadcrumbs, sortable & resizable column
/// headers, scrollable row list with optional bottom quick-filter overlay, and status footer).
#[allow(clippy::too_many_arguments)]
pub fn view_panel<'a>(
    side: Side,
    tab_group: &'a TabGroup,
    active: bool,
    palette: AppPalette,
    icons: &'a IconSet,
    browsing: &'a FileBrowsingConfig,
    show_drive_bar: bool,
    drives: &'a DriveState,
    drag_view: DragViewState,
    history_open: bool,
    cut_paths: Option<&'a HashSet<PathBuf>>,
    file_list_font: &FontSpec,
    show_inaccessible_indicator: bool,
) -> Element<'a, Message> {
    let list_font = sought_preview::resolve_optional_font(file_list_font);
    let attr_font = sought_preview::resolve_font(file_list_font, Font::MONOSPACE);
    let list_font_size = file_list_font.clamped_size() as f32;
    let icon_size = icon_size_for_font_size(file_list_font.clamped_size());
    let panel = tab_group.active_tab();
    let row_h = panel.row_height;
    let is_local_panel = panel.fs.local_path(&panel.cwd).is_some();
    let drive_bar = if show_drive_bar && !drives.drives().is_empty() {
        Some(view_drive_bar(
            side,
            drives,
            &panel.cwd,
            is_local_panel,
            palette,
            icons,
        ))
    } else {
        None
    };
    let tab_bar = view_tab_bar(side, tab_group, active, palette, drag_view.hovered_tab);
    let widths = &browsing.column_widths;
    let icon_w = (widths.icon as f32).max(icon_size);
    let ext_w = widths.ext as f32;
    let size_w = widths.size as f32;
    let date_w = widths.date as f32;
    let attr_w = widths.attr as f32;
    let crumbs = &panel.cached_breadcrumbs;
    let sep = match browsing.breadcrumb_separator {
        BreadcrumbSeparator::Chevron => ">",
        BreadcrumbSeparator::OsSpecific => panel.fs.path_separator(),
    };
    let mut crumb_row = row![].spacing(1).align_y(Vertical::Center);
    let mut mounted_segment = false;
    let separator = || text(sep).size(FONT_SIZE - 1.0).color(to_color(palette.muted_fg));
    if let Some(location) = &panel.navigation.current {
        for (label, target) in location.breadcrumbs() {
            if mounted_segment {
                crumb_row = crumb_row.push(separator());
            }
            crumb_row = crumb_row.push(
                button(text(label).size(FONT_SIZE).wrapping(text::Wrapping::None))
                    .padding(Padding::from([2, 4]))
                    .style(flat_button_style(palette))
                    .on_press(Message::MountedBreadcrumbClicked(side, target)),
            );
            mounted_segment = true;
        }
    }
    for (idx, (label, target)) in crumbs.iter().enumerate() {
        if panel.navigation.current.as_ref().is_some_and(|location| location.live.mount.root().path == *target) {
            continue;
        }
        if mounted_segment || idx > 1 {
            crumb_row = crumb_row.push(separator());
        }
        crumb_row = crumb_row.push(
            button(
                text(label.as_str())
                    .size(FONT_SIZE)
                    .wrapping(text::Wrapping::None),
            )
            .padding(Padding::from([2, 4]))
            .style(flat_button_style(palette))
            .on_press(Message::BreadcrumbClicked(side, target.clone())),
        );
    }

    let history_btn = button(
        text("▾")
            .size(FONT_SIZE)
            .color(to_color(if history_open {
                palette.accent
            } else if panel.history.entries.len() > 1 {
                palette.window_fg
            } else {
                palette.muted_fg
            })),
    )
    .padding(Padding::from([2, 6]))
    .style(flat_button_style(palette))
    .on_press(Message::ToggleHistoryDropdown(side));

    let path_bar = container(
        row![
            container(crumb_row).width(Length::Fill).clip(true),
            history_btn,
        ]
        .spacing(4)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([3, 6]))
    .style(panel_header_style(palette, active));

    let col_headers = container(
        row![
            Space::new().width(icon_w),
            col_separator(ResizableColumn::Icon, 1.0, palette),
            col_header_button(
                "Name",
                SortKey::Name,
                panel.sort,
                side,
                Length::Fill,
                Horizontal::Left,
                palette,
            ),
            col_separator(ResizableColumn::Ext, -1.0, palette),
            col_header_button(
                "Ext",
                SortKey::Ext,
                panel.sort,
                side,
                Length::Fixed(ext_w),
                Horizontal::Left,
                palette,
            ),
            col_separator(ResizableColumn::Size, -1.0, palette),
            col_header_button(
                "Size",
                SortKey::Size,
                panel.sort,
                side,
                Length::Fixed(size_w),
                Horizontal::Right,
                palette,
            ),
            col_separator(ResizableColumn::Date, -1.0, palette),
            col_header_button(
                "Date",
                SortKey::Date,
                panel.sort,
                side,
                Length::Fixed(date_w),
                Horizontal::Right,
                palette,
            ),
            col_separator(ResizableColumn::Attr, -1.0, palette),
            col_header_button(
                "Attr",
                SortKey::Attr,
                panel.sort,
                side,
                Length::Fixed(attr_w),
                Horizontal::Left,
                palette,
            ),
        ]
        .spacing(0)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 2.0,
        right: ROW_PAD_RIGHT,
        bottom: 2.0,
        left: ROW_PAD_LEFT,
    })
    .style(col_header_style(palette));

    let divider =
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette));

    let mut rows = column![].spacing(0).width(Length::Fill);

    if let Some(err) = &panel.error {
        rows = rows.push(
            container(
                text(err.as_str())
                    .size(FONT_SIZE)
                    .color(to_color(palette.danger_fg)),
            )
            .padding(Padding::from([6, 8]))
            .width(Length::Fill),
        );
    }

    const OVERSCAN_ROWS: usize = 12;
    let total_rows = panel.entry_count();
    let visible = panel.viewport_rows(1080.0);
    let start = visible.start.saturating_sub(OVERSCAN_ROWS);
    let end = visible.end.saturating_add(OVERSCAN_ROWS).min(total_rows);

    if start > 0 {
        rows = rows.push(Space::new().width(Length::Fill).height(start as f32 * row_h));
    }

    for (idx, entry) in panel
        .visible_entries()
        .enumerate()
        .skip(start)
        .take(end.saturating_sub(start))
    {
        let base_icon = icons.icon_for(entry, is_local_panel).view(icon_size);
        let icon_widget: Element<'_, Message> =
            if matches!(entry.kind, EntryKind::SymlinkDir | EntryKind::SymlinkFile) {
                let badge_box = icon_size;
                let badge_size = (icon_size * 0.45).round().clamp(8.0, 18.0);
                let badge = container(icons.symlink_badge.view(badge_size))
                    .width(badge_box)
                    .height(badge_box)
                    .align_x(Horizontal::Right)
                    .align_y(Vertical::Bottom);
                stack![
                    container(base_icon)
                        .width(badge_box)
                        .height(badge_box)
                        .align_x(Horizontal::Center)
                        .align_y(Vertical::Center),
                    badge,
                ]
                .into()
            } else {
                base_icon
            };

        let is_selected = idx == panel.cursor;
        let is_marked = panel.marked.contains(&entry.path);
        let is_cut = cut_paths.is_some_and(|set| set.contains(&entry.path));
        let is_search_dimmed = active
            && panel.filter_active
            && panel.filter_mode == QuickFilterMode::Search
            && !panel.filter.is_empty()
            && entry.kind != EntryKind::Parent
            && !panel.is_search_match(idx);
        let is_alt = idx % 2 == 1;
        let row_fg = if is_cut || is_search_dimmed {
            Some(to_color(palette.muted_fg))
        } else {
            None
        };

        let name_text = {
            let mut t = text(entry.name.as_str())
                .size(list_font_size)
                .width(Length::Fill)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None);
            if let Some(f) = list_font {
                t = t.font(f);
            }
            if let Some(fg) = row_fg { t.color(fg) } else { t }
        };
        let ext_text = {
            let mut t = text(entry.ext.as_str())
                .size(list_font_size)
                .width(ext_w)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None);
            if let Some(f) = list_font {
                t = t.font(f);
            }
            if let Some(fg) = row_fg { t.color(fg) } else { t }
        };
        let size_text = {
            let mut t = text(entry.size_text.as_str())
                .size(list_font_size)
                .width(size_w)
                .align_x(Horizontal::Right)
                .wrapping(text::Wrapping::None);
            if let Some(f) = list_font {
                t = t.font(f);
            }
            if let Some(fg) = row_fg { t.color(fg) } else { t }
        };
        let date_text = {
            let mut t = text(entry.date_text.as_str())
                .size(list_font_size)
                .width(date_w)
                .align_x(Horizontal::Right)
                .wrapping(text::Wrapping::None);
            if let Some(f) = list_font {
                t = t.font(f);
            }
            if let Some(fg) = row_fg { t.color(fg) } else { t }
        };
        let attr_text = {
            let show_lock = show_inaccessible_indicator && !entry.accessible;
            let label = if show_lock {
                format!("!{}", entry.attr_text)
            } else {
                entry.attr_text.clone()
            };
            let t = text(label)
                .font(attr_font)
                .size(list_font_size)
                .width(attr_w)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None);
            if show_lock && !is_selected {
                t.color(to_color(palette.warning_fg))
            } else if let Some(fg) = row_fg {
                t.color(fg)
            } else {
                t
            }
        };

        let icon_cell_w = icon_w + SEP_W * 0.5;
        let line = row![
            container(icon_widget)
                .width(icon_cell_w)
                .height(Length::Fill)
                .align_x(Horizontal::Center)
                .align_y(Vertical::Center),
            Space::new().width(SEP_W * 0.5),
            name_text,
            Space::new().width(SEP_W),
            ext_text,
            Space::new().width(SEP_W),
            size_text,
            Space::new().width(SEP_W),
            date_text,
            Space::new().width(SEP_W),
            attr_text,
        ]
        .spacing(0)
        .height(Length::Fill)
        .align_y(Vertical::Center);

        let is_drop_target = drag_view.hovered_row_target == Some(idx);
        let row_box = container(line)
            .width(Length::Fill)
            .height(row_h)
            .padding(Padding {
                top: 0.0,
                right: ROW_PAD_RIGHT,
                bottom: 0.0,
                left: ROW_PAD_LEFT,
            })
            .style(row_container_style(
                palette,
                is_selected,
                is_marked,
                active,
                is_alt,
                is_drop_target,
            ));

        let mut row_interactive = mouse_area(row_box)
            .on_press(Message::RowLeftPressed(side, idx))
            .on_right_press(Message::RowRightClicked(side, idx))
            .on_right_release(Message::RightDragEnded)
            .on_middle_press(Message::RowMiddleClicked(side, idx));
        if drag_view.track_row_hover {
            row_interactive = row_interactive
                .on_enter(Message::RowHovered(side, idx))
                .on_exit(Message::RowHoverLeft(side, idx));
        }

        rows = rows.push(row_interactive);
    }

    if end < total_rows {
        rows = rows.push(
            Space::new()
                .width(Length::Fill)
                .height((total_rows - end) as f32 * row_h),
        );
    }

    let tab_id = panel.id;
    let measure_viewport = move |size: iced::Size| Message::PanelViewportResized {
        side,
        tab_id,
        height: size.height,
    };
    // Scrollable's on_scroll stops reporting bounds when all content fits.
    let list = mouse_area(
        sensor(
            scrollable(rows)
                .id(panel.scroll_id.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .on_scroll(move |viewport| Message::PanelScrolled(side, viewport)),
        )
        .key(tab_id)
        .on_show(measure_viewport)
        .on_resize(measure_viewport),
    )
    .on_enter(Message::PanelBodyHovered(side))
    .on_exit(Message::PanelBodyHoverLeft(side));

    let filter_bar: Option<Element<'a, Message>> = if active && panel.filter_active {
        let is_search = panel.filter_mode == QuickFilterMode::Search;
        let placeholder = if panel.filter_regex {
            if is_search {
                "Search regex..."
            } else {
                "Filter regex..."
            }
        } else if is_search {
            "Type to search (*, ?)..."
        } else {
            "Type to filter (*, ?)..."
        };

        let raw_input = text_input(placeholder, &panel.filter)
            .id(FILTER_INPUT_ID)
            .on_input(Message::FilterChanged)
            .size(FONT_SIZE)
            .padding(Padding::from([3, 6]))
            .style(filter_input_style(palette, panel.filter_regex_error.is_some()));

        let input_widget: Element<'a, Message> = if let Some(err) = &panel.filter_regex_error {
            tooltip(
                raw_input,
                container(
                    text(format!("Invalid regex: {err}"))
                        .size(FONT_SIZE - 1.5)
                        .color(to_color(palette.danger_fg)),
                )
                .padding(Padding::from([4, 8]))
                .style(menu_dropdown_style(palette)),
                tooltip::Position::Top,
            )
            .into()
        } else {
            raw_input.into()
        };

        let shortcut_label = if cfg!(target_os = "macos") {
            "⌘S"
        } else {
            "Ctrl+S"
        };
        let (mode_label, mode_tip) = if is_search {
            ("Search", format!("Switch to Filter ({shortcut_label})"))
        } else {
            ("Filter", format!("Switch to Search ({shortcut_label})"))
        };
        let mode_btn = tooltip(
            button(text(mode_label).size(FONT_SIZE - 1.5))
                .padding(Padding::from([2, 6]))
                .style(filter_toggle_button_style(palette, !is_search))
                .on_press(Message::FilterToggleMode),
            container(text(mode_tip).size(FONT_SIZE - 1.5))
                .padding(Padding::from([4, 8]))
                .style(menu_dropdown_style(palette)),
            tooltip::Position::Top,
        );

        let regex_btn = tooltip(
            button(text(".*").size(FONT_SIZE - 1.5))
                .padding(Padding::from([2, 6]))
                .style(filter_toggle_button_style(palette, panel.filter_regex))
                .on_press(Message::FilterToggleRegex),
            container(
                text(if panel.filter_regex {
                    "Regular expression: On"
                } else {
                    "Regular expression: Off"
                })
                .size(FONT_SIZE - 1.5),
            )
            .padding(Padding::from([4, 8]))
            .style(menu_dropdown_style(palette)),
            tooltip::Position::Top,
        );

        let (case_label, case_tip, case_active) = match panel.filter_case_mode {
            QuickFilterCase::Insensitive => ("aa", "Case: Insensitive (click to cycle)", false),
            QuickFilterCase::Smart => ("Aa", "Case: Smart (click to cycle)", true),
            QuickFilterCase::Sensitive => ("AA", "Case: Sensitive (click to cycle)", true),
        };
        let case_btn = tooltip(
            button(text(case_label).size(FONT_SIZE - 1.5))
                .padding(Padding::from([2, 6]))
                .style(filter_toggle_button_style(palette, case_active))
                .on_press(Message::FilterCycleCase),
            container(text(case_tip).size(FONT_SIZE - 1.5))
                .padding(Padding::from([4, 8]))
                .style(menu_dropdown_style(palette)),
            tooltip::Position::Top,
        );

        let (count_label, no_matches) = if is_search {
            if panel.filter.is_empty() {
                (format!("{}", panel.total_count()), false)
            } else {
                let (cur, total) = panel.search_match_position();
                (format!("{cur}/{total}"), total == 0)
            }
        } else {
            let count = panel.filtered_count();
            (
                format!("{count}/{}", panel.total_count()),
                !panel.filter.is_empty() && count == 0,
            )
        };
        let count_color = if no_matches {
            to_color(palette.danger_fg)
        } else {
            to_color(palette.muted_fg)
        };

        let bar = container(
            row![
                input_widget,
                mode_btn,
                regex_btn,
                case_btn,
                text(count_label)
                    .size(FONT_SIZE - 1.5)
                    .color(count_color),
                button(text("×").size(FONT_SIZE))
                    .padding(Padding::from([2, 6]))
                    .style(flat_button_style(palette))
                    .on_press(Message::FilterClose),
            ]
            .spacing(5)
            .align_y(Vertical::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([4, 6]))
        .style(col_header_style(palette));

        Some(bar.into())
    } else {
        None
    };

    let status_text = if panel.loading {
        if panel.listing_status == crate::app::ListingStatus::Partial {
            format!("Loading… {} items so far", panel.entry_count())
        } else {
            "Loading…".to_string()
        }
    } else if panel.listing_status != crate::app::ListingStatus::Complete {
        let status = match panel.listing_status {
            crate::app::ListingStatus::Unavailable => "Unavailable",
            crate::app::ListingStatus::Stale => "Stale",
            _ => "Incomplete",
        };
        format!("{status} · {} items", panel.entry_count())
    } else if panel.marked.is_empty() {
        format!("{} items", panel.entry_count())
    } else {
        format!(
            "{} marked / {} items",
            panel.marked.len(),
            panel.entry_count()
        )
    };
    let footer = container(
        text(status_text)
            .size(FONT_SIZE - 1.5)
            .color(to_color(palette.muted_fg)),
    )
    .width(Length::Fill)
    .padding(Padding::from([3, 8]))
    .style(col_header_style(palette));

    let mut body = column![].width(Length::Fill).height(Length::Fill);
    if let Some(dbar) = drive_bar {
        body = body.push(dbar).push(
            container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        );
    }
    body = body
        .push(tab_bar)
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(path_bar)
        .push(divider)
        .push(col_headers)
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(list);
    if let Some(fbar) = filter_bar {
        body = body
            .push(
                container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
            )
            .push(fbar);
    }
    body = body
        .push(container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)))
        .push(footer);

    let framed = container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(2)
        .style(panel_frame_style(
            palette,
            active,
            drag_view.is_panel_drop_target,
        ));

    mouse_area(framed)
        .on_press(Message::PanelFocused(side))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_title_uses_folder_name_and_abbreviates_long_names() {
        assert_eq!(tab_title(Path::new("/home/lenni/projects"), 18), "projects");
        assert_eq!(tab_title(Path::new("/"), 18), "/");
        assert_eq!(
            tab_title(Path::new("/tmp/exactly18charslong"), 18),
            "exactly18charslong"
        );
        assert_eq!(
            tab_title(Path::new("/tmp/exactly19charslong!"), 18),
            "exactly19charsl..."
        );
        assert_eq!(
            tab_title(Path::new("/tmp/123456789012345678"), 18),
            "123456789012345678"
        );
        assert_eq!(
            tab_title(Path::new("/tmp/very-long-directory-name-here"), 18),
            "very-long-direc..."
        );
        // Unicode-safe truncation.
        assert_eq!(
            tab_title(Path::new("/tmp/äöüäöüäöüäöüäöüäöüä"), 18),
            "äöüäöüäöüäöüäöü..."
        );
    }

    #[test]
    fn row_height_and_icon_size_scale_with_font_size() {
        assert_eq!(row_height_for_font_size(8), 18.0);
        assert_eq!(row_height_for_font_size(13), ROW_HEIGHT);
        assert_eq!(row_height_for_font_size(32), 41.0);

        assert_eq!(icon_size_for_font_size(8), 18.0);
        assert_eq!(icon_size_for_font_size(13), 22.0);
        assert_eq!(icon_size_for_font_size(32), 41.0);
    }
}
