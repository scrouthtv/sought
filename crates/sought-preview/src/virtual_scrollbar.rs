//! Custom byte-offset–mapped vertical scrollbar for large seekable files.
//!
//! Standard `iced::widget::scrollable` sizes its scrollbar thumb from currently loaded widget
//! height, which causes the thumb to jump and shrink as chunks stream in. This widget renders a
//! thin, theme-matched scrollbar driven directly by `(position, thumb_ratio)` in `0.0..=1.0`
//! (e.g. `top_byte / total_size`), enabling O(1)-RAM Total Commander Lister–style sliding-window
//! scrolling and instant thumb-drag seeking to any byte offset in multi-gigabyte files.

use crate::registry::PreviewEvent;
use crate::styles::to_color;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::mouse;
use iced::{Background, Border, Element, Event, Length, Point, Rectangle, Shadow, Size};
use sought_theme::AppPalette;

const SCROLLBAR_WIDTH: f32 = 12.0;
const THUMB_INSET_X: f32 = 2.0;
const THUMB_INSET_Y: f32 = 2.0;
const MIN_THUMB_HEIGHT: f32 = 28.0;

#[derive(Debug, Default)]
struct VirtualScrollbarState {
    dragging: bool,
    drag_grab_offset: f32,
}

/// Pure geometry helper: returns `(thumb_y_offset, thumb_height)` within a track of `track_h` px.
pub(crate) fn compute_thumb_geometry(track_h: f32, position: f32, thumb_ratio: f32) -> (f32, f32) {
    let usable_h = (track_h - THUMB_INSET_Y * 2.0).max(1.0);
    let ratio = thumb_ratio.clamp(0.0, 1.0);
    let thumb_h = (usable_h * ratio).clamp(MIN_THUMB_HEIGHT.min(usable_h), usable_h);
    let travel = (usable_h - thumb_h).max(0.0);
    let pos = position.clamp(0.0, 1.0);
    let thumb_y = THUMB_INSET_Y + pos * travel;
    (thumb_y, thumb_h)
}

/// Pure inverse helper: maps a thumb top `local_y` inside a track of `track_h` px back to `0.0..=1.0`.
pub(crate) fn thumb_y_to_ratio(track_h: f32, thumb_h: f32, thumb_top_y: f32) -> f32 {
    let usable_h = (track_h - THUMB_INSET_Y * 2.0).max(1.0);
    let travel = (usable_h - thumb_h).max(0.0);
    if travel <= 0.0 {
        return 0.0;
    }
    ((thumb_top_y - THUMB_INSET_Y) / travel).clamp(0.0, 1.0)
}

pub(crate) struct VirtualScrollbar {
    position: f32,
    thumb_ratio: f32,
    palette: AppPalette,
}

impl VirtualScrollbar {
    pub(crate) fn new(position: f32, thumb_ratio: f32, palette: AppPalette) -> Self {
        Self {
            position: position.clamp(0.0, 1.0),
            thumb_ratio: thumb_ratio.clamp(0.0, 1.0),
            palette,
        }
    }
}

impl Widget<PreviewEvent, iced::Theme, iced::Renderer> for VirtualScrollbar {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<VirtualScrollbarState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(VirtualScrollbarState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(SCROLLBAR_WIDTH), Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(SCROLLBAR_WIDTH, limits.max().height.max(1.0)))
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, PreviewEvent>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<VirtualScrollbarState>();
        let (thumb_y, thumb_h) =
            compute_thumb_geometry(bounds.height, self.position, self.thumb_ratio);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_over(bounds) {
                    let local_y = pos.y - bounds.y;
                    state.dragging = true;
                    if local_y >= thumb_y && local_y <= thumb_y + thumb_h {
                        // Grabbed existing thumb — preserve grab offset to prevent jump.
                        state.drag_grab_offset = local_y - thumb_y;
                    } else {
                        // Clicked on track — center thumb on click position and seek immediately.
                        state.drag_grab_offset = thumb_h * 0.5;
                        let ratio =
                            thumb_y_to_ratio(bounds.height, thumb_h, local_y - thumb_h * 0.5);
                        shell.publish(PreviewEvent::VirtualScrollTo(ratio));
                    }
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.dragging => {
                let local_y = position.y - bounds.y;
                let ratio =
                    thumb_y_to_ratio(bounds.height, thumb_h, local_y - state.drag_grab_offset);
                shell.publish(PreviewEvent::VirtualScrollTo(ratio));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<VirtualScrollbarState>();
        if state.dragging || cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }
        let state = tree.state.downcast_ref::<VirtualScrollbarState>();
        let hovered = state.dragging || cursor.is_over(bounds);
        let (thumb_y, thumb_h) =
            compute_thumb_geometry(bounds.height, self.position, self.thumb_ratio);
        use iced::advanced::Renderer as _;

        // Subtle track background with left hairline border.
        renderer.fill_quad(
            Quad {
                bounds,
                border: Border::default(),
                shadow: Shadow::default(),
                snap: true,
            },
            Background::Color(to_color(self.palette.window_bg).scale_alpha(0.55)),
        );
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(bounds.position(), Size::new(1.0, bounds.height)),
                border: Border::default(),
                shadow: Shadow::default(),
                snap: true,
            },
            Background::Color(to_color(self.palette.border).scale_alpha(0.6)),
        );

        let thumb_color = if state.dragging {
            to_color(self.palette.accent).scale_alpha(0.85)
        } else if hovered {
            to_color(self.palette.muted_fg).scale_alpha(0.75)
        } else {
            to_color(self.palette.muted_fg).scale_alpha(0.45)
        };
        let thumb_w = (bounds.width - THUMB_INSET_X * 2.0).max(4.0);
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(
                    Point::new(bounds.x + THUMB_INSET_X, bounds.y + thumb_y),
                    Size::new(thumb_w, thumb_h),
                ),
                border: Border {
                    color: iced::Color::TRANSPARENT,
                    width: 0.0,
                    radius: (thumb_w * 0.5).into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
            Background::Color(thumb_color),
        );
    }
}

impl From<VirtualScrollbar> for Element<'_, PreviewEvent> {
    fn from(widget: VirtualScrollbar) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_geometry_clamps_minimum_size_and_round_trips_ratio() {
        // Huge 10 GB file: tiny thumb_ratio clamps to MIN_THUMB_HEIGHT.
        let (y0, h) = compute_thumb_geometry(500.0, 0.0, 0.00001);
        assert_eq!(h, MIN_THUMB_HEIGHT);
        assert!((y0 - THUMB_INSET_Y).abs() < 1e-4);

        let (y_mid, h_mid) = compute_thumb_geometry(500.0, 0.5, 0.00001);
        assert!((thumb_y_to_ratio(500.0, h_mid, y_mid) - 0.5).abs() < 1e-4);

        let (y_end, h_end) = compute_thumb_geometry(500.0, 1.0, 0.00001);
        assert!((thumb_y_to_ratio(500.0, h_end, y_end) - 1.0).abs() < 1e-4);
        assert!((y_end + h_end - (500.0 - THUMB_INSET_Y)).abs() < 1e-4);
    }
}
