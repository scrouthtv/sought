use iced::widget::{button, container, overlay, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector};
use sought_theme::{AppPalette, Rgb};

pub fn to_color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

pub fn to_color_alpha(rgb: Rgb, a: f32) -> Color {
    Color::from_rgba8(rgb.r, rgb.g, rgb.b, a)
}

pub fn build_iced_theme(palette: AppPalette) -> Theme {
    Theme::custom(
        "sought-os".to_string(),
        iced::theme::Palette {
            background: to_color(palette.window_bg),
            text: to_color(palette.window_fg),
            primary: to_color(palette.accent),
            success: to_color(palette.success_fg),
            warning: to_color(palette.warning_fg),
            danger: to_color(palette.danger_fg),
        },
    )
}

pub fn toolbar_style(palette: AppPalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.window_bg))),
        border: Border {
            color: to_color(palette.border),
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(to_color(palette.window_fg)),
        ..Default::default()
    }
}

pub fn panel_frame_style(
    palette: AppPalette,
    active: bool,
    is_drop_target: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if is_drop_target {
            to_color_alpha(palette.accent, if palette.is_dark { 0.08 } else { 0.06 })
        } else {
            to_color(palette.view_bg)
        })),
        border: Border {
            color: if is_drop_target || active {
                to_color(palette.accent)
            } else {
                to_color(palette.border)
            },
            width: if is_drop_target {
                2.5
            } else if active {
                2.0
            } else {
                1.0
            },
            radius: 2.0.into(),
        },
        text_color: Some(to_color(palette.view_fg)),
        ..Default::default()
    }
}

pub fn panel_header_style(
    palette: AppPalette,
    active: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if active {
            to_color_alpha(palette.selection_bg, if palette.is_dark { 0.35 } else { 0.22 })
        } else {
            to_color(palette.window_bg)
        })),
        border: Border {
            color: to_color(palette.border),
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(to_color(palette.window_fg)),
        ..Default::default()
    }
}

pub fn tab_bar_style(palette: AppPalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.window_bg))),
        border: Border::default(),
        text_color: Some(to_color(palette.window_fg)),
        ..Default::default()
    }
}

pub fn tab_item_style(
    palette: AppPalette,
    is_active_tab: bool,
    is_active_panel: bool,
    is_drag_hovered: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let bg = if is_drag_hovered {
            to_color_alpha(palette.accent, if palette.is_dark { 0.35 } else { 0.22 })
        } else if is_active_tab {
            if is_active_panel {
                to_color_alpha(palette.selection_bg, if palette.is_dark { 0.42 } else { 0.26 })
            } else {
                to_color(palette.button_bg)
            }
        } else {
            to_color_alpha(palette.button_bg, if palette.is_dark { 0.45 } else { 0.55 })
        };
        let border_color = if is_drag_hovered || (is_active_tab && is_active_panel) {
            to_color(palette.accent)
        } else {
            to_color(palette.border)
        };
        container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: border_color,
                width: if is_drag_hovered { 1.5 } else { 1.0 },
                radius: 3.0.into(),
            },
            text_color: Some(if is_active_tab || is_drag_hovered {
                to_color(palette.window_fg)
            } else {
                to_color(palette.muted_fg)
            }),
            ..Default::default()
        }
    }
}

pub fn col_header_style(palette: AppPalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.button_bg))),
        border: Border {
            color: to_color(palette.border),
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(to_color(palette.button_fg)),
        ..Default::default()
    }
}

pub fn divider_style(palette: AppPalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.border))),
        ..Default::default()
    }
}

pub fn row_container_style(
    palette: AppPalette,
    selected: bool,
    marked: bool,
    active_panel: bool,
    alt: bool,
    is_drop_target: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let marked_fg = if palette.is_dark {
            Color::from_rgb8(246, 185, 59)
        } else {
            Color::from_rgb8(184, 72, 0)
        };

        let bg = if is_drop_target {
            to_color_alpha(palette.accent, if palette.is_dark { 0.30 } else { 0.20 })
        } else if selected {
            if active_panel {
                to_color(palette.selection_bg)
            } else {
                to_color_alpha(palette.selection_bg, if palette.is_dark { 0.30 } else { 0.20 })
            }
        } else if marked {
            Color::from_rgba(
                marked_fg.r,
                marked_fg.g,
                marked_fg.b,
                if palette.is_dark { 0.14 } else { 0.10 },
            )
        } else if alt {
            to_color(palette.view_alt_bg)
        } else {
            to_color(palette.view_bg)
        };

        let text_color = if is_drop_target {
            to_color(palette.view_fg)
        } else if selected && active_panel {
            if marked {
                marked_fg
            } else {
                to_color(palette.selection_fg)
            }
        } else if marked {
            marked_fg
        } else {
            to_color(palette.view_fg)
        };

        container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(text_color),
            border: if is_drop_target {
                Border {
                    color: to_color(palette.accent),
                    width: 1.5,
                    radius: 2.0.into(),
                }
            } else {
                Border::default()
            },
            ..Default::default()
        }
    }
}

pub fn row_button_style(
    palette: AppPalette,
    selected: bool,
    marked: bool,
    active_panel: bool,
    alt: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let marked_fg = if palette.is_dark {
            Color::from_rgb8(246, 185, 59)
        } else {
            Color::from_rgb8(184, 72, 0)
        };

        let bg = if selected {
            if active_panel {
                to_color(palette.selection_bg)
            } else {
                to_color_alpha(palette.selection_bg, if palette.is_dark { 0.30 } else { 0.20 })
            }
        } else if marked {
            Color::from_rgba(
                marked_fg.r,
                marked_fg.g,
                marked_fg.b,
                if palette.is_dark { 0.14 } else { 0.10 },
            )
        } else if matches!(status, button::Status::Hovered) {
            to_color_alpha(palette.accent, if palette.is_dark { 0.16 } else { 0.10 })
        } else if alt {
            to_color(palette.view_alt_bg)
        } else {
            to_color(palette.view_bg)
        };

        let text_color = if selected && active_panel {
            if marked {
                marked_fg
            } else {
                to_color(palette.selection_fg)
            }
        } else if marked {
            marked_fg
        } else {
            to_color(palette.view_fg)
        };

        button::Style {
            background: Some(Background::Color(bg)),
            text_color,
            border: Border::default(),
            ..Default::default()
        }
    }
}

pub fn flat_button_style(palette: AppPalette) -> impl Fn(&Theme, button::Status) -> button::Style {
    menu_bar_button_style(palette, false)
}

pub fn menu_bar_button_style(
    palette: AppPalette,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Pressed => {
                Some(Background::Color(to_color_alpha(palette.accent, 0.35)))
            }
            button::Status::Hovered => {
                Some(Background::Color(to_color_alpha(palette.accent, 0.20)))
            }
            _ if active => Some(Background::Color(to_color_alpha(palette.accent, 0.25))),
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: to_color(palette.window_fg),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn dialog_button_style(palette: AppPalette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, border_color) = match status {
            button::Status::Hovered => (
                to_color_alpha(palette.accent, if palette.is_dark { 0.28 } else { 0.18 }),
                to_color(palette.accent),
            ),
            button::Status::Pressed => (
                to_color_alpha(palette.accent, if palette.is_dark { 0.42 } else { 0.30 }),
                to_color(palette.accent),
            ),
            _ => (to_color(palette.button_bg), to_color(palette.border)),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: to_color(palette.button_fg),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn dialog_primary_button_style(
    palette: AppPalette,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => {
                to_color_alpha(palette.accent, if palette.is_dark { 0.40 } else { 0.28 })
            }
            button::Status::Pressed => {
                to_color_alpha(palette.accent, if palette.is_dark { 0.52 } else { 0.38 })
            }
            _ => to_color_alpha(palette.accent, if palette.is_dark { 0.28 } else { 0.18 }),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: to_color(palette.button_fg),
            border: Border {
                color: to_color(palette.accent),
                width: 1.5,
                radius: 3.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn menu_dropdown_style(palette: AppPalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.window_bg))),
        border: Border {
            color: to_color(palette.border),
            width: 1.0,
            radius: 3.0.into(),
        },
        text_color: Some(to_color(palette.window_fg)),
        ..Default::default()
    }
}

pub fn pick_list_menu_style(
    palette: AppPalette,
) -> impl Fn(&Theme) -> overlay::menu::Style {
    move |theme| {
        let mut style = overlay::menu::default(theme);
        style.shadow = Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, if palette.is_dark { 0.45 } else { 0.22 }),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        };
        style
    }
}

pub fn drive_bar_style(palette: AppPalette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(to_color(palette.window_bg))),
        border: Border {
            color: to_color(palette.border),
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(to_color(palette.window_fg)),
        ..Default::default()
    }
}

pub fn drive_button_style(
    palette: AppPalette,
    is_active: bool,
    is_mounted: bool,
    is_busy: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if is_active {
            to_color_alpha(palette.accent, if palette.is_dark { 0.28 } else { 0.18 })
        } else if hovered {
            to_color_alpha(palette.accent, if palette.is_dark { 0.16 } else { 0.10 })
        } else if is_mounted {
            to_color(palette.button_bg)
        } else {
            Color::TRANSPARENT
        };
        let border_color = if is_active {
            to_color(palette.accent)
        } else if hovered {
            to_color_alpha(palette.accent, 0.7)
        } else if is_mounted {
            to_color(palette.border)
        } else {
            to_color_alpha(palette.border, 0.6)
        };
        let text_color = if is_busy || !is_mounted {
            to_color(palette.muted_fg)
        } else {
            to_color(palette.window_fg)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        }
    }
}

pub fn console_input_style(
    palette: AppPalette,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    filter_input_style(palette, false)
}

pub fn filter_input_style(
    palette: AppPalette,
    has_error: bool,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_color = if has_error {
            to_color(palette.danger_fg)
        } else if matches!(status, text_input::Status::Focused { .. }) {
            to_color(palette.accent)
        } else {
            to_color(palette.border)
        };
        text_input::Style {
            background: Background::Color(to_color(palette.view_bg)),
            border: Border {
                color: border_color,
                width: if has_error { 1.5 } else { 1.0 },
                radius: 2.0.into(),
            },
            icon: to_color(palette.muted_fg),
            placeholder: to_color(palette.muted_fg),
            value: to_color(palette.view_fg),
            selection: to_color(palette.selection_bg),
        }
    }
}

pub fn filter_toggle_button_style(
    palette: AppPalette,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered);
        let pressed = matches!(status, button::Status::Pressed);
        let bg = if pressed {
            to_color_alpha(palette.accent, if palette.is_dark { 0.42 } else { 0.30 })
        } else if active {
            to_color_alpha(palette.accent, if palette.is_dark { 0.28 } else { 0.20 })
        } else if hovered {
            to_color_alpha(palette.accent, if palette.is_dark { 0.16 } else { 0.12 })
        } else {
            to_color(palette.button_bg)
        };
        let border_color = if active || hovered || pressed {
            to_color(palette.accent)
        } else {
            to_color(palette.border)
        };
        let text_color = if active {
            to_color(palette.window_fg)
        } else {
            to_color(palette.muted_fg)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_list_menu_style_adds_shadow_for_dark_and_light_palettes() {
        for palette in [AppPalette::default_dark(), AppPalette::default_light()] {
            let theme = build_iced_theme(palette);
            let style = pick_list_menu_style(palette)(&theme);
            assert!(style.shadow.color.a > 0.0);
            assert!(style.shadow.blur_radius > 0.0);
            assert!(style.shadow.offset.y > 0.0);
        }
    }
}
