use crate::app::{Message, PanelState, Side};
use crate::icons::IconSet;
use crate::theme::{
    col_header_style, divider_style, panel_frame_style, panel_header_style, row_button_style,
    to_color,
};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button, column, container, mouse_area, row, scrollable, svg, text, Space};
use iced::{Element, Length, Padding};
use sought_fs::EntryKind;
use sought_theme::AppPalette;

pub const ROW_HEIGHT: f32 = 24.0;
const ICON_COL_W: f32 = 26.0;
const EXT_COL_W: f32 = 72.0;
const SIZE_COL_W: f32 = 76.0;
const DATE_COL_W: f32 = 116.0;
const ATTR_COL_W: f32 = 94.0;
const FONT_SIZE: f32 = 13.0;

pub fn view_panel<'a>(
    side: Side,
    panel: &'a PanelState,
    active: bool,
    palette: AppPalette,
    icons: &'a IconSet,
) -> Element<'a, Message> {
    let path_label = text(panel.cwd.to_string_lossy().into_owned())
        .size(FONT_SIZE)
        .wrapping(text::Wrapping::None);

    let path_bar = container(path_label)
        .width(Length::Fill)
        .padding(Padding::from([5, 8]))
        .style(panel_header_style(palette, active));

    let col_headers = container(
        row![
            Space::new().width(ICON_COL_W),
            text("Name")
                .size(FONT_SIZE - 1.0)
                .width(Length::Fill)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None),
            text("Date")
                .size(FONT_SIZE - 1.0)
                .width(DATE_COL_W)
                .align_x(Horizontal::Right)
                .wrapping(text::Wrapping::None),
            text("Ext")
                .size(FONT_SIZE - 1.0)
                .width(EXT_COL_W)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None),
            text("Size")
                .size(FONT_SIZE - 1.0)
                .width(SIZE_COL_W)
                .align_x(Horizontal::Right)
                .wrapping(text::Wrapping::None),
            text("Attr")
                .size(FONT_SIZE - 1.0)
                .width(ATTR_COL_W)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(6)
        .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([4, 6]))
    .style(col_header_style(palette));

    let divider = container(Space::new().width(Length::Fill).height(1))
        .style(divider_style(palette));

    let mut rows = column![].spacing(0).width(Length::Fill);

    if let Some(err) = &panel.error {
        rows = rows.push(
            container(
                text(err.as_str())
                    .size(FONT_SIZE)
                    .color(iced::Color::from_rgb8(218, 68, 83)),
            )
            .padding(Padding::from([6, 8]))
            .width(Length::Fill),
        );
    }

    for (idx, entry) in panel.entries.iter().enumerate() {
        let icon_handle = match entry.kind {
            EntryKind::Parent => icons.parent.clone(),
            EntryKind::Dir => icons.folder.clone(),
            EntryKind::File => icons.file.clone(),
            EntryKind::SymlinkDir | EntryKind::SymlinkFile => icons.symlink.clone(),
        };

        let is_selected = idx == panel.cursor;
        let is_alt = idx % 2 == 1;

        let line = row![
            container(svg(icon_handle).width(16).height(16))
                .width(ICON_COL_W)
                .align_x(Horizontal::Center)
                .align_y(Vertical::Center),
            text(entry.name.as_str())
                .size(FONT_SIZE)
                .width(Length::Fill)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None),
            text(entry.date_text.as_str())
                .size(FONT_SIZE)
                .width(DATE_COL_W)
                .align_x(Horizontal::Right)
                .wrapping(text::Wrapping::None),
            text(entry.ext.as_str())
                .size(FONT_SIZE)
                .width(EXT_COL_W)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None),
            text(entry.size_text.as_str())
                .size(FONT_SIZE)
                .width(SIZE_COL_W)
                .align_x(Horizontal::Right)
                .wrapping(text::Wrapping::None),
            text(entry.attr_text.as_str())
                .size(FONT_SIZE)
                .width(ATTR_COL_W)
                .align_x(Horizontal::Left)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(6)
        .align_y(Vertical::Center);

        let row_btn = button(line)
            .width(Length::Fill)
            .height(ROW_HEIGHT)
            .padding(Padding::from([0, 6]))
            .on_press(Message::RowClicked(side, idx))
            .style(row_button_style(palette, is_selected, active, is_alt));

        rows = rows.push(row_btn);
    }

    let list = scrollable(rows)
        .id(panel.scroll_id.clone())
        .width(Length::Fill)
        .height(Length::Fill)
        .on_scroll(move |viewport| Message::PanelScrolled(side, viewport));

    let status_text = format!("{} items", panel.entries.len());
    let footer = container(
        text(status_text)
            .size(FONT_SIZE - 1.5)
            .color(to_color(palette.muted_fg)),
    )
    .width(Length::Fill)
    .padding(Padding::from([3, 8]))
    .style(col_header_style(palette));

    let body = column![
        path_bar,
        divider,
        col_headers,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        list,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        footer,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let framed = container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(2)
        .style(panel_frame_style(palette, active));

    mouse_area(framed)
        .on_press(Message::PanelFocused(side))
        .into()
}
