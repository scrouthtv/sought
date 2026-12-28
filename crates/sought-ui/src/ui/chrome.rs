use crate::app::{Message, CONSOLE_INPUT_ID};
use crate::icons::IconSet;
use crate::theme::{
    console_input_style, divider_style, flat_button_style, menu_dropdown_style, to_color,
    toolbar_style,
};
use iced::alignment::Vertical;
use iced::widget::{
    button, column, container, mouse_area, row, svg, text, text_input, tooltip, Space,
};
use iced::{Element, Length, Padding};
use sought_theme::AppPalette;

pub fn view_menu_bar<'a>(palette: AppPalette) -> Element<'a, Message> {
    let help_btn = button(text("Help").size(13))
        .padding(Padding::from([4, 10]))
        .style(flat_button_style(palette))
        .on_press(Message::ToggleHelpMenu);

    let bar = container(row![help_btn, Space::new().width(Length::Fill)].align_y(Vertical::Center))
        .width(Length::Fill)
        .padding(Padding::from([2, 6]))
        .style(toolbar_style(palette));

    column![
        bar,
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
    ]
    .into()
}

pub fn view_icon_bar<'a>(palette: AppPalette, icons: &'a IconSet) -> Element<'a, Message> {
    let reload_btn = button(
        svg(icons.reload.clone())
            .width(18)
            .height(18),
    )
    .padding(Padding::from([5, 7]))
    .style(flat_button_style(palette))
    .on_press(Message::ReloadActive);

    let reload_with_tip = tooltip(
        reload_btn,
        container(text("Reload (Ctrl+R)").size(12))
            .padding(Padding::from([4, 8]))
            .style(menu_dropdown_style(palette)),
        tooltip::Position::Bottom,
    );

    let bar = container(
        row![reload_with_tip, Space::new().width(Length::Fill)]
            .spacing(4)
            .align_y(Vertical::Center),
    )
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
    value: &'a str,
    palette: AppPalette,
) -> Element<'a, Message> {
    let prompt = text(format!("{cwd} >"))
        .size(13)
        .color(to_color(palette.muted_fg))
        .wrapping(text::Wrapping::None);

    let input = text_input("Command line (placeholder)", value)
        .id(CONSOLE_INPUT_ID)
        .on_input(Message::ConsoleChanged)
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

    column![
        container(Space::new().width(Length::Fill).height(1)).style(divider_style(palette)),
        bar,
    ]
    .into()
}

pub fn view_help_dropdown<'a>(palette: AppPalette) -> Element<'a, Message> {
    let about_item = button(text("About").size(13))
        .width(140)
        .padding(Padding::from([6, 12]))
        .style(flat_button_style(palette))
        .on_press(Message::OpenAbout);

    let menu = container(column![about_item])
        .padding(2)
        .style(menu_dropdown_style(palette));

    // Position right beneath the Help button in the top-left corner.
    let overlay = container(menu)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 28.0,
            left: 6.0,
            right: 0.0,
            bottom: 0.0,
        });

    mouse_area(overlay)
        .on_press(Message::CloseHelpMenu)
        .into()
}

pub fn view_about_window<'a>(palette: AppPalette) -> Element<'a, Message> {
    container(
        column![
            text("sought").size(22),
            text(format!("Version {}", env!("CARGO_PKG_VERSION")))
                .size(13)
                .color(to_color(palette.muted_fg)),
            Space::new().height(8),
            text("A cross-platform, keyboard-centered dual-panel file browser built in Rust with iced.")
                .size(13),
            Space::new().height(Length::Fill),
            row![
                Space::new().width(Length::Fill),
                button(text("Close").size(13))
                    .padding(Padding::from([6, 16]))
                    .style(flat_button_style(palette))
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
