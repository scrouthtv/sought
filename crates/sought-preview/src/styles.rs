use crate::registry::PreviewEvent;
use iced::widget::{button, column, container, row, text, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use sought_fs::format_size;
use sought_theme::AppPalette;

#[allow(dead_code)]
pub(crate) fn centered_message<'a>(
    msg: impl Into<String>,
    palette: AppPalette,
) -> Element<'a, PreviewEvent> {
    container(
        text(msg.into())
            .size(13)
            .color(to_color(palette.muted_fg)),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

#[allow(dead_code)]
pub(crate) fn too_large_view<'a>(
    file_size: u64,
    limit_bytes: u64,
    kind: &str,
    palette: AppPalette,
) -> Element<'a, PreviewEvent> {
    let load_btn = button(text("Load anyway").size(13))
        .padding(Padding::from([4, 12]))
        .style(control_button_style(palette))
        .on_press(PreviewEvent::ForceLoad);

    let text_btn = button(text("View as Text").size(13))
        .padding(Padding::from([4, 12]))
        .style(control_button_style(palette))
        .on_press(PreviewEvent::SwitchToText);

    let hex_btn = button(text("View as Hex").size(13))
        .padding(Padding::from([4, 12]))
        .style(control_button_style(palette))
        .on_press(PreviewEvent::SwitchToHex);

    container(
        column![
            text(format!(
                "This {kind} is {} (auto-load limit is {}).",
                format_size(file_size),
                format_size(limit_bytes)
            ))
            .size(13)
            .color(to_color(palette.view_fg)),
            row![load_btn, text_btn, hex_btn].spacing(8),
        ]
        .spacing(12)
        .align_x(Alignment::Center),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}

pub(crate) fn to_color(c: sought_theme::Rgb) -> Color {
    Color::from_rgb8(c.r, c.g, c.b)
}

pub(crate) fn toolbar_style(
    palette: AppPalette,
) -> impl Fn(&iced::Theme) -> container::Style + Copy {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.window_bg))),
        text_color: Some(to_color(palette.window_fg)),
        ..Default::default()
    }
}

pub(crate) fn divider_style(
    palette: AppPalette,
) -> impl Fn(&iced::Theme) -> container::Style + Copy {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.border))),
        ..Default::default()
    }
}

pub(crate) fn panel_frame_style(
    palette: AppPalette,
    focused: bool,
) -> impl Fn(&iced::Theme) -> container::Style + Copy {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.view_bg))),
        text_color: Some(to_color(palette.view_fg)),
        border: Border {
            color: to_color(if focused {
                palette.accent
            } else {
                palette.border
            }),
            width: if focused { 1.5 } else { 1.0 },
            radius: 4.0.into(),
        },
        ..Default::default()
    }
}

pub(crate) fn tab_button_style(
    palette: AppPalette,
    active: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        let bg = if active {
            Some(Background::Color(to_color(palette.accent).scale_alpha(0.22)))
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            Some(Background::Color(to_color(palette.accent).scale_alpha(0.12)))
        } else {
            None
        };
        let border_color = if active {
            to_color(palette.accent)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: bg,
            text_color: to_color(if active {
                palette.view_fg
            } else {
                palette.muted_fg
            }),
            border: Border {
                color: border_color,
                width: if active { 1.0 } else { 0.0 },
                radius: 3.0.into(),
            },
            ..Default::default()
        }
    }
}

pub(crate) fn control_button_style(
    palette: AppPalette,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style + Copy {
    move |_, status| {
        let (bg, border) = match status {
            button::Status::Hovered | button::Status::Pressed => {
                (to_color(palette.accent).scale_alpha(0.12), to_color(palette.accent))
            }
            button::Status::Disabled => (
                to_color(palette.button_bg).scale_alpha(0.5),
                to_color(palette.border).scale_alpha(0.5),
            ),
            button::Status::Active => (to_color(palette.button_bg), to_color(palette.border)),
        };
        let text_color = if matches!(status, button::Status::Disabled) {
            to_color(palette.muted_fg)
        } else {
            to_color(palette.button_fg)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color,
            border: Border {
                color: border,
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        }
    }
}

pub(crate) fn input_style(
    palette: AppPalette,
) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style + Copy {
    move |_, status| {
        let border_color = match status {
            text_input::Status::Focused { .. } => to_color(palette.accent),
            _ => to_color(palette.border),
        };
        text_input::Style {
            background: Background::Color(to_color(palette.view_bg)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 3.0.into(),
            },
            icon: to_color(palette.muted_fg),
            placeholder: to_color(palette.muted_fg),
            value: to_color(palette.view_fg),
            selection: to_color(palette.selection_bg),
        }
    }
}
