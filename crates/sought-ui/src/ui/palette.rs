use crate::app::{
    Message, PaletteEntry, PaletteState, PALETTE_INPUT_ID, PALETTE_LIST_HEIGHT, PALETTE_ROW_HEIGHT,
    PALETTE_SCROLL_ID,
};
use crate::icons::IconSet;
use crate::theme::{console_input_style, divider_style, to_color};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, text, text_input, Space,
};
use iced::{font, Background, Border, Color, Element, Font, Length, Padding, Shadow, Size, Vector};
use sought_palette::{FileSource, FolderSource, PaletteCategory};
use sought_theme::AppPalette;

const PALETTE_MAX_WIDTH: f32 = 640.0;
const PALETTE_TOP_OFFSET: f32 = 52.0;
const PALETTE_KEY_COL_WIDTH: f32 = 72.0;
const PALETTE_COL_SPACING: f32 = 8.0;

/// Floating top-centered Command Palette / Quick Run overlay rendered above the main window.
pub fn view_command_palette<'a>(
    palette_state: &'a PaletteState,
    window_size: Size,
    palette: AppPalette,
    icons: &'a IconSet,
) -> Element<'a, Message> {
    let card_width = PALETTE_MAX_WIDTH.min((window_size.width - 32.0).max(320.0));
    let category = palette_state.category();

    // Category pill tabs (All | Folders | Actions)
    let mut tabs = row![].spacing(4).align_y(Vertical::Center);
    for cat in PaletteCategory::ALL {
        let active = cat == category;
        let pill = button(text(cat.label()).size(12).color(if active {
            to_color(palette.selection_fg)
        } else {
            to_color(palette.window_fg)
        }))
        .padding(Padding::from([4, 10]))
        .style(move |_, status| {
            let bg = if active {
                to_color(palette.accent)
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                to_color(palette.button_bg)
            } else {
                Color::TRANSPARENT
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: if active {
                    to_color(palette.selection_fg)
                } else {
                    to_color(palette.window_fg)
                },
                border: Border {
                    color: if active {
                        to_color(palette.accent)
                    } else {
                        to_color(palette.border)
                    },
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(Message::PaletteSelectCategory(cat));
        tabs = tabs.push(pill);
    }

    let header_bar = row![
        tabs,
        Space::new().width(Length::Fill),
        text("Tab cycle • Esc close")
            .size(11)
            .color(to_color(palette.muted_fg)),
    ]
    .spacing(8)
    .align_y(Vertical::Center)
    .width(Length::Fill);

    let placeholder = match category {
        PaletteCategory::All => "Search folders, files, and actions...",
        PaletteCategory::Folders => "Search folders...",
        PaletteCategory::Files => "Search files...",
        PaletteCategory::Actions => "Search actions...",
    };

    let search_input = text_input(placeholder, palette_state.query())
        .id(PALETTE_INPUT_ID)
        .on_input(Message::PaletteQueryChanged)
        .on_submit(Message::PaletteSubmit { new_tab: false })
        .size(14)
        .padding(Padding::from([7, 10]))
        .style(console_input_style(palette));

    let items = palette_state.items();
    let cursor = palette_state.cursor();

    let list_body: Element<'a, Message> = if items.is_empty() {
        container(
            text(if palette_state.is_indexer_loading() {
                "Searching..."
            } else {
                "No matching results"
            })
            .size(13)
            .color(to_color(palette.muted_fg)),
        )
        .width(Length::Fill)
        .padding(Padding::from([18, 12]))
        .align_x(Horizontal::Center)
        .into()
    } else {
        let mut rows_col = column![].spacing(1).width(Length::Fill);
        for (idx, entry) in items.iter().enumerate() {
            let selected = idx == cursor && entry.is_enabled();
            rows_col = rows_col.push(view_palette_row(idx, entry, selected, palette, icons));
        }
        let natural_h = (items.len() as f32) * (PALETTE_ROW_HEIGHT + 1.0) + 4.0;
        let list_h = natural_h.min(PALETTE_LIST_HEIGHT);
        let padded_rows = container(rows_col)
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: 14.0,
                bottom: 0.0,
                left: 0.0,
            });
        scrollable(padded_rows)
            .id(Id::new(PALETTE_SCROLL_ID))
            .width(Length::Fill)
            .height(Length::Fixed(list_h))
            .into()
    };

    let selected_item = items.get(cursor).filter(|e| e.is_enabled());
    let footer_hint = if palette_state.is_indexer_loading() {
        "Searching OS path index..."
    } else if selected_item.is_some_and(PaletteEntry::is_folder) {
        if cfg!(target_os = "macos") {
            "Enter / Click open  •  ⌘Enter / Middle-click new tab"
        } else {
            "Enter / Click open  •  Ctrl+Enter / Middle-click new tab"
        }
    } else if selected_item.is_some_and(PaletteEntry::is_file) {
        if cfg!(target_os = "macos") {
            "Enter open  •  F3 preview  •  ⌘Enter / Middle-click reveal in new tab"
        } else {
            "Enter open  •  F3 preview  •  Ctrl+Enter / Middle-click reveal in new tab"
        }
    } else {
        "Enter / Click run  •  ↑/↓ navigate"
    };

    let footer = row![
        text(footer_hint)
            .size(11)
            .color(to_color(palette.muted_fg)),
        Space::new().width(Length::Fill),
        text(format!("{} results", items.len()))
            .size(11)
            .color(to_color(palette.muted_fg)),
    ]
    .align_y(Vertical::Center)
    .width(Length::Fill);

    let card_content = column![
        header_bar,
        search_input,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        list_body,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        footer,
    ]
    .spacing(8)
    .width(Length::Fill);

    // Swallow clicks inside the card so they don't propagate to the backdrop dismiss handler.
    let card = mouse_area(
        container(card_content)
            .width(card_width)
            .padding(Padding::from([10, 12]))
            .style(move |_| container::Style {
                background: Some(Background::Color(to_color(palette.window_bg))),
                text_color: Some(to_color(palette.window_fg)),
                border: Border {
                    color: to_color(palette.border),
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow {
                    color: Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: if palette.is_dark { 0.45 } else { 0.22 },
                    },
                    offset: Vector::new(0.0, 8.0),
                    blur_radius: 22.0,
                },
                ..Default::default()
            }),
    )
    .on_press(Message::PaletteNoop);

    let backdrop_alpha = if palette.is_dark { 0.35 } else { 0.18 };
    let overlay = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Top)
        .padding(Padding {
            top: PALETTE_TOP_OFFSET,
            left: 16.0,
            right: 16.0,
            bottom: 16.0,
        })
        .style(move |_| container::Style {
            background: Some(Background::Color(Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: backdrop_alpha,
            })),
            ..Default::default()
        });

    mouse_area(overlay).on_press(Message::PaletteClose).into()
}

fn view_palette_row<'a>(
    index: usize,
    entry: &'a PaletteEntry,
    selected: bool,
    palette: AppPalette,
    icons: &'a IconSet,
) -> Element<'a, Message> {
    let fg = if selected {
        to_color(palette.selection_fg)
    } else if entry.is_enabled() {
        to_color(palette.view_fg)
    } else {
        to_color(palette.muted_fg)
    };
    let sub_fg = if selected {
        Color { a: 0.82, ..fg }
    } else {
        to_color(palette.muted_fg)
    };

    let row_content: Element<'a, Message> = match entry {
        PaletteEntry::Folder {
            display_name,
            parent_text,
            name_match_indices,
            parent_match_indices,
            source,
            ..
        } => {
            let folder_icon = container(icons.folder.view(16.0))
                .padding(Padding::from([2, 3]))
                .style(move |_| container::Style {
                    background: if selected {
                        Some(Background::Color(Color {
                            a: 0.9,
                            ..to_color(palette.selection_fg)
                        }))
                    } else {
                        None
                    },
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            let key_cell = container(folder_icon)
                .width(Length::Fixed(PALETTE_KEY_COL_WIDTH))
                .align_x(Horizontal::Left)
                .align_y(Vertical::Center);

            let mut value_row =
                row![view_highlighted_text(display_name, name_match_indices, 13.0, fg, fg)]
                    .spacing(8)
                    .align_y(Vertical::Center);

            if !parent_text.is_empty() {
                value_row = value_row.push(view_highlighted_text(
                    parent_text,
                    parent_match_indices,
                    12.0,
                    sub_fg,
                    fg,
                ));
            }

            let left = row![key_cell, value_row]
                .spacing(PALETTE_COL_SPACING)
                .align_y(Vertical::Center);

            let mut full_row = row![container(left).width(Length::Fill).clip(true)]
                .spacing(8)
                .align_y(Vertical::Center)
                .width(Length::Fill);

            if *source == FolderSource::Indexer {
                full_row = full_row.push(view_badge("indexed", selected, palette));
            }
            full_row.into()
        }
        PaletteEntry::File {
            display_name,
            parent_text,
            name_match_indices,
            parent_match_indices,
            source,
            ..
        } => {
            let file_icon = container(icons.file.view(16.0))
                .padding(Padding::from([2, 3]))
                .style(move |_| container::Style {
                    background: if selected {
                        Some(Background::Color(Color {
                            a: 0.9,
                            ..to_color(palette.selection_fg)
                        }))
                    } else {
                        None
                    },
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            let key_cell = container(file_icon)
                .width(Length::Fixed(PALETTE_KEY_COL_WIDTH))
                .align_x(Horizontal::Left)
                .align_y(Vertical::Center);

            let mut value_row =
                row![view_highlighted_text(display_name, name_match_indices, 13.0, fg, fg)]
                    .spacing(8)
                    .align_y(Vertical::Center);

            if !parent_text.is_empty() {
                value_row = value_row.push(view_highlighted_text(
                    parent_text,
                    parent_match_indices,
                    12.0,
                    sub_fg,
                    fg,
                ));
            }

            let left = row![key_cell, value_row]
                .spacing(PALETTE_COL_SPACING)
                .align_y(Vertical::Center);

            let mut full_row = row![container(left).width(Length::Fill).clip(true)]
                .spacing(8)
                .align_y(Vertical::Center)
                .width(Length::Fill);

            if *source == FileSource::Indexer {
                full_row = full_row.push(view_badge("indexed", selected, palette));
            }
            full_row.into()
        }
        PaletteEntry::Action {
            action,
            enabled,
            group_match_indices,
            title_match_indices,
            ..
        } => {
            let title_fg = if *enabled {
                fg
            } else {
                Color {
                    a: 0.55,
                    ..to_color(palette.muted_fg)
                }
            };
            let group_fg = if selected {
                Color { a: 0.78, ..fg }
            } else if *enabled {
                to_color(palette.muted_fg)
            } else {
                Color {
                    a: 0.45,
                    ..to_color(palette.muted_fg)
                }
            };

            let bold_fg = if *enabled {
                title_fg
            } else {
                Color {
                    a: 0.85,
                    ..to_color(palette.muted_fg)
                }
            };
            let key_cell = container(view_highlighted_text(
                action.group(),
                group_match_indices,
                11.0,
                group_fg,
                bold_fg,
            ))
            .width(Length::Fixed(PALETTE_KEY_COL_WIDTH))
            .align_x(Horizontal::Left)
            .align_y(Vertical::Center);

            let left = row![
                key_cell,
                view_highlighted_text(
                    action.title(),
                    title_match_indices,
                    13.0,
                    title_fg,
                    bold_fg
                ),
            ]
            .spacing(PALETTE_COL_SPACING)
            .align_y(Vertical::Center);

            let mut full_row = row![container(left).width(Length::Fill).clip(true)]
                .spacing(8)
                .align_y(Vertical::Center)
                .width(Length::Fill);

            if let Some(shortcut) = action.shortcut() {
                full_row = full_row.push(view_shortcut_pill(shortcut, selected, *enabled, palette));
            }
            full_row.into()
        }
    };

    let row_box = container(row_content)
        .width(Length::Fill)
        .height(Length::Fixed(PALETTE_ROW_HEIGHT))
        .padding(Padding::from([0, 10]))
        .align_y(Vertical::Center)
        .style(move |_| container::Style {
            background: if selected {
                Some(Background::Color(to_color(palette.selection_bg)))
            } else {
                None
            },
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });

    if !entry.is_enabled() {
        return row_box.into();
    }

    let area = mouse_area(row_box)
        .on_press(Message::PaletteActivate {
            index,
            new_tab: false,
        });

    if entry.is_folder() || entry.is_file() {
        area.on_middle_press(Message::PaletteActivate {
            index,
            new_tab: true,
        })
        .into()
    } else {
        area.into()
    }
}

fn view_shortcut_pill<'a>(
    shortcut: &'static str,
    selected: bool,
    enabled: bool,
    palette: AppPalette,
) -> Element<'a, Message> {
    let text_color = if selected {
        to_color(palette.selection_fg)
    } else if enabled {
        to_color(palette.window_fg)
    } else {
        Color {
            a: 0.5,
            ..to_color(palette.muted_fg)
        }
    };
    let bg = if selected {
        Color {
            a: 0.18,
            ..to_color(palette.selection_fg)
        }
    } else {
        to_color(palette.button_bg)
    };
    let border_color = if selected {
        Color {
            a: 0.35,
            ..to_color(palette.selection_fg)
        }
    } else {
        to_color(palette.border)
    };

    container(text(shortcut).size(11).font(Font::MONOSPACE).color(text_color))
        .padding(Padding::from([2, 6]))
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn view_badge<'a>(label: &'static str, selected: bool, palette: AppPalette) -> Element<'a, Message> {
    let text_color = if selected {
        Color {
            a: 0.85,
            ..to_color(palette.selection_fg)
        }
    } else {
        to_color(palette.muted_fg)
    };
    container(text(label).size(10).color(text_color))
        .padding(Padding::from([1, 5]))
        .style(move |_| container::Style {
            border: Border {
                color: to_color(palette.border),
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn view_highlighted_text<'a>(
    value: &'a str,
    indices: &[usize],
    size: f32,
    normal_color: Color,
    bold_color: Color,
) -> Element<'a, Message> {
    if indices.is_empty() {
        return text(value)
            .size(size)
            .color(normal_color)
            .wrapping(text::Wrapping::None)
            .into();
    }

    let bold_font = Font {
        weight: font::Weight::Bold,
        ..Font::DEFAULT
    };
    let mut parts = row![].spacing(0).align_y(Vertical::Center);
    let mut match_pos = 0usize;
    let mut run_start = 0usize;
    let mut run_bold: Option<bool> = None;

    for (char_idx, (byte_idx, _)) in value.char_indices().enumerate() {
        let is_match = match_pos < indices.len() && indices[match_pos] == char_idx;
        if is_match {
            match_pos += 1;
        }
        match run_bold {
            Some(prev_bold) if prev_bold == is_match => {}
            Some(prev_bold) => {
                let slice = &value[run_start..byte_idx];
                parts = parts.push(if prev_bold {
                    text(slice)
                        .size(size)
                        .font(bold_font)
                        .color(bold_color)
                        .wrapping(text::Wrapping::None)
                } else {
                    text(slice)
                        .size(size)
                        .color(normal_color)
                        .wrapping(text::Wrapping::None)
                });
                run_start = byte_idx;
                run_bold = Some(is_match);
            }
            None => {
                run_start = byte_idx;
                run_bold = Some(is_match);
            }
        }
    }

    if let Some(prev_bold) = run_bold {
        let slice = &value[run_start..];
        parts = parts.push(if prev_bold {
            text(slice)
                .size(size)
                .font(bold_font)
                .color(bold_color)
                .wrapping(text::Wrapping::None)
        } else {
            text(slice)
                .size(size)
                .color(normal_color)
                .wrapping(text::Wrapping::None)
        });
    }

    parts.into()
}

use iced::widget::Id;
