use crate::styles::{control_button_style, to_color};
use iced::alignment::Vertical;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::Modifiers;
use iced::mouse;
use iced::widget::{button, row, text, Space};
use iced::{Element, Event, Length, Padding, Point, Rectangle, Size, Vector};
use sought_theme::AppPalette;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;
const ZOOM_STEP: f32 = 1.25;
const TOUCHPAD_PAN_MULTIPLIER: f32 = 2.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ZoomMode {
    Fit,
    Manual(f32),
}

#[derive(Debug, Clone)]
pub enum PanZoomEvent {
    Fit,
    ActualSize,
    ZoomIn,
    ZoomOut,
    ZoomBy { factor: f32 },
    PanBy { dx: f32, dy: f32 },
    ResetPan,
}

#[derive(Debug, Clone)]
pub struct PanZoomState {
    pub zoom_mode: ZoomMode,
    pub offset: Vector<f32>,
    pub modifiers: Modifiers,
}

impl Default for PanZoomState {
    fn default() -> Self {
        Self {
            zoom_mode: ZoomMode::Fit,
            offset: Vector::ZERO,
            modifiers: Modifiers::empty(),
        }
    }
}

impl PanZoomState {
    pub fn zoom_factor(&self) -> f32 {
        match self.zoom_mode {
            ZoomMode::Fit => 1.0,
            ZoomMode::Manual(z) => z,
        }
    }

    pub fn label(&self) -> String {
        match self.zoom_mode {
            ZoomMode::Fit => "Fit".to_string(),
            ZoomMode::Manual(z) => format!("{:.0}%", z * 100.0),
        }
    }

    pub fn apply(&mut self, event: PanZoomEvent) {
        match event {
            PanZoomEvent::Fit => {
                self.zoom_mode = ZoomMode::Fit;
                self.offset = Vector::ZERO;
            }
            PanZoomEvent::ActualSize => {
                self.zoom_mode = ZoomMode::Manual(1.0);
                self.offset = Vector::ZERO;
            }
            PanZoomEvent::ZoomIn => {
                let next = (self.zoom_factor() * ZOOM_STEP).clamp(MIN_ZOOM, MAX_ZOOM);
                self.zoom_mode = ZoomMode::Manual(next);
            }
            PanZoomEvent::ZoomOut => {
                let next = (self.zoom_factor() / ZOOM_STEP).clamp(MIN_ZOOM, MAX_ZOOM);
                self.zoom_mode = ZoomMode::Manual(next);
            }
            PanZoomEvent::ZoomBy { factor } => {
                let next = (self.zoom_factor() * factor).clamp(MIN_ZOOM, MAX_ZOOM);
                self.zoom_mode = ZoomMode::Manual(next);
            }
            PanZoomEvent::PanBy { dx, dy } => {
                self.offset.x += dx;
                self.offset.y += dy;
            }
            PanZoomEvent::ResetPan => {
                self.offset = Vector::ZERO;
            }
        }
    }

    /// Build the compact zoom control buttons (`Fit`, `1:1`, `-`, `100%`, `+`).
    pub fn controls<'a, M: Clone + 'a>(
        &self,
        palette: AppPalette,
        wrap: fn(PanZoomEvent) -> M,
    ) -> Element<'a, M> {
        let fit_btn = button(text("Fit").size(12))
            .padding(Padding::from([2, 8]))
            .style(control_button_style(palette))
            .on_press(wrap(PanZoomEvent::Fit));

        let actual_btn = button(text("1:1").size(12))
            .padding(Padding::from([2, 8]))
            .style(control_button_style(palette))
            .on_press(wrap(PanZoomEvent::ActualSize));

        let out_btn = button(text("−").size(12))
            .padding(Padding::from([2, 8]))
            .style(control_button_style(palette))
            .on_press(wrap(PanZoomEvent::ZoomOut));

        let zoom_label = text(self.label())
            .size(12)
            .color(to_color(palette.muted_fg));

        let in_btn = button(text("+").size(12))
            .padding(Padding::from([2, 8]))
            .style(control_button_style(palette))
            .on_press(wrap(PanZoomEvent::ZoomIn));

        row![fit_btn, actual_btn, out_btn, zoom_label, in_btn, Space::new().width(4)]
            .spacing(4)
            .align_y(Vertical::Center)
            .into()
    }
}

/// Interactive viewport wrapper supporting:
/// - Scaled layout when [`ZoomMode::Manual`] is active (clips to viewport bounds)
/// - Two-finger trackpad scroll (`ScrollDelta::Pixels { x, y }`) → 2D pan
/// - Pinch-to-zoom (`Ctrl + WheelScrolled`) → smooth zoom
/// - Left-click drag → 2D pan
pub struct PanZoomArea<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    zoom_mode: ZoomMode,
    offset: Vector<f32>,
    host_modifiers: Modifiers,
    pan_drag_enabled: bool,
    on_event: Box<dyn Fn(PanZoomEvent) -> Message + 'a>,
}

impl<'a, Message, Theme, Renderer> PanZoomArea<'a, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    pub fn new(
        content: impl Into<Element<'a, Message, Theme, Renderer>>,
        state: &PanZoomState,
        on_event: impl Fn(PanZoomEvent) -> Message + 'a,
    ) -> Self {
        Self {
            content: content.into(),
            zoom_mode: state.zoom_mode,
            offset: state.offset,
            host_modifiers: state.modifiers,
            pan_drag_enabled: true,
            on_event: Box::new(on_event),
        }
    }

    pub fn pan_drag_enabled(mut self, enabled: bool) -> Self {
        self.pan_drag_enabled = enabled;
        self
    }
}

#[derive(Default)]
struct DragState {
    dragging: bool,
    last_pos: Option<Point>,
    modifiers: Modifiers,
    touches: Vec<(iced::touch::Finger, Point)>,
    last_pinch_dist: Option<f32>,
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for PanZoomArea<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<DragState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(DragState::default())
    }

    fn children(&self) -> Vec<widget::Tree> {
        vec![widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max = limits.max();
        let (target_size, pan_offset) = match self.zoom_mode {
            ZoomMode::Fit => (max, Vector::ZERO),
            ZoomMode::Manual(z) => {
                let scale = z.clamp(MIN_ZOOM, MAX_ZOOM);
                (
                    Size::new(max.width * scale, max.height * scale),
                    self.offset,
                )
            }
        };
        let child_limits = layout::Limits::new(target_size, target_size);
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &child_limits);
        let node_size = child.size();
        let origin = Point::new(
            (max.width - node_size.width) * 0.5 + pan_offset.x,
            (max.height - node_size.height) * 0.5 + pan_offset.y,
        );
        layout::Node::with_children(max, vec![child.move_to(origin)])
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DragState>();
        let bounds = layout.bounds();

        match event {
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(mods)) => {
                state.modifiers = *mods;
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if self.pan_drag_enabled && cursor.is_over(bounds) {
                    state.dragging = true;
                    state.last_pos = cursor.position();
                    shell.capture_event();
                    return;
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.dragging {
                    state.dragging = false;
                    state.last_pos = None;
                    shell.capture_event();
                    return;
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if state.dragging {
                    if let Some(prev) = state.last_pos {
                        let dx = position.x - prev.x;
                        let dy = position.y - prev.y;
                        if dx.abs() > 0.01 || dy.abs() > 0.01 {
                            shell.publish((self.on_event)(PanZoomEvent::PanBy { dx, dy }));
                        }
                    }
                    state.last_pos = Some(*position);
                    shell.capture_event();
                    return;
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let effective_mods = state.modifiers | self.host_modifiers;
                let (dx, dy, is_pixels) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (*x * 48.0, *y * 48.0, false),
                    mouse::ScrollDelta::Pixels { x, y } => (
                        *x * TOUCHPAD_PAN_MULTIPLIER,
                        *y * TOUCHPAD_PAN_MULTIPLIER,
                        true,
                    ),
                };
                if effective_mods.control() || effective_mods.logo() {
                    // Pinch-to-zoom (synthesized as Ctrl+Wheel by Linux/Windows toolkits)
                    let zoom_delta = if is_pixels { dy * 0.006 } else { dy * 0.004 };
                    let factor = (1.0 + zoom_delta).clamp(0.5, 2.0);
                    shell.publish((self.on_event)(PanZoomEvent::ZoomBy { factor }));
                } else if is_pixels || dx.abs() > 0.01 {
                    // Two-finger trackpad scroll → 2D pan
                    shell.publish((self.on_event)(PanZoomEvent::PanBy { dx, dy }));
                } else {
                    // Standard mouse wheel → zoom
                    let factor = if dy > 0.0 { 1.15 } else { 1.0 / 1.15 };
                    shell.publish((self.on_event)(PanZoomEvent::ZoomBy { factor }));
                }
                shell.capture_event();
                return;
            }
            Event::Touch(touch_ev) => {
                match touch_ev {
                    iced::touch::Event::FingerPressed { id, position }
                        if cursor.is_over(bounds) || bounds.contains(*position) =>
                    {
                        state.touches.retain(|(fid, _)| fid != id);
                        state.touches.push((*id, *position));
                        if state.touches.len() == 2 {
                            let a = state.touches[0].1;
                            let b = state.touches[1].1;
                            state.last_pinch_dist = Some(a.distance(b));
                        }
                    }
                    iced::touch::Event::FingerMoved { id, position } => {
                        if let Some(entry) = state.touches.iter_mut().find(|(fid, _)| fid == id) {
                            let prev = entry.1;
                            entry.1 = *position;
                            if state.touches.len() == 2 {
                                let a = state.touches[0].1;
                                let b = state.touches[1].1;
                                let dist = a.distance(b);
                                if let Some(prev_dist) = state.last_pinch_dist
                                    && prev_dist > 1.0
                                    && dist > 1.0
                                {
                                    let factor = (dist / prev_dist).clamp(0.5, 2.0);
                                    shell.publish((self.on_event)(PanZoomEvent::ZoomBy { factor }));
                                }
                                state.last_pinch_dist = Some(dist);
                                shell.capture_event();
                                return;
                            } else if state.touches.len() == 1 {
                                let dx = position.x - prev.x;
                                let dy = position.y - prev.y;
                                if dx.abs() > 0.01 || dy.abs() > 0.01 {
                                    shell.publish((self.on_event)(PanZoomEvent::PanBy { dx, dy }));
                                }
                                shell.capture_event();
                                return;
                            }
                        }
                    }
                    iced::touch::Event::FingerLifted { id, .. }
                    | iced::touch::Event::FingerLost { id, .. } => {
                        state.touches.retain(|(fid, _)| fid != id);
                        if state.touches.len() < 2 {
                            state.last_pinch_dist = None;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if !self.pan_drag_enabled {
            if let Some(child_layout) = layout.children().next() {
                return self.content.as_widget().mouse_interaction(
                    &tree.children[0],
                    child_layout,
                    cursor,
                    viewport,
                    renderer,
                );
            }
            return mouse::Interaction::default();
        }
        let state = tree.state.downcast_ref::<DragState>();
        if state.dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if let Some(child_layout) = layout.children().next() {
            renderer.with_layer(bounds, |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    child_layout,
                    cursor,
                    &bounds,
                );
            });
        }
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        if let Some(child_layout) = layout.children().next() {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                child_layout,
                renderer,
                operation,
            );
        }
    }
}

impl<'a, Message, Theme, Renderer> From<PanZoomArea<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(area: PanZoomArea<'a, Message, Theme, Renderer>) -> Self {
        Self::new(area)
    }
}
