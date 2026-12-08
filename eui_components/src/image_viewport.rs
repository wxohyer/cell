//! A focusable, captured-input surface over a host-owned image. No camera or resource ownership.

use eui::WidgetExt;
use cell_graphics::paint_image::ExternalImageId;
use eui::layout::MeasureInput;
use eui::widgets::UiPropertyValue;
use eui::{
    EventContext, ExternalImage, FocusPolicy, LayoutConstraints, PointerButton, PointerEventKind,
    Renderer, SemanticsActionKind, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventKind,
    UiEventPhase, UiFocusEventKind, UiKey, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
};
use math::{Color32, Rect, Vec2};

const PRIMARY: &str = "image-viewport.primary-drag";
const SECONDARY: &str = "image-viewport.secondary-drag";
const WHEEL: &str = "image-viewport.wheel";
const ACTIVATE: &str = "image-viewport.activate";
const ACTIVATE_TOGGLE: &str = "image-viewport.activate-toggle";
const ACTIVATE_ADD: &str = "image-viewport.activate-add";
const GESTURE_HOVER: &str = "image-viewport.gesture.hover";
const GESTURE_PRIMARY: &str = "image-viewport.gesture.primary";
const GESTURE_SECONDARY: &str = "image-viewport.gesture.secondary";
const GESTURE_CANCEL: &str = "image-viewport.gesture.cancel";
const CONTEXT: &str = "image-viewport.context";
const DRAG_SLOP_SQUARED: f32 = 16.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ImageViewportSecondaryPolicy {
    /// Existing viewports continue to pan with an ordinary secondary drag.
    #[default]
    Pan,
    /// Scene authoring: secondary click requests a menu; Shift + secondary drag pans.
    ContextMenuShiftPan,
}

/// Input intent for a host-controlled image viewport.
///
/// Drag values are logical-pixel deltas; wheel values retain EUI's logical-pixel convention
/// (positive right/down). Activation is a local logical-pixel position, with keyboard activation
/// at the viewport center. These actions never contain a persistent or GPU resource identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageViewportAction {
    PrimaryDrag(Vec2),
    SecondaryDrag(Vec2),
    Wheel(Vec2),
    Activate(Vec2),
    ActivateToggle(Vec2),
    ActivateAdd(Vec2),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewportIntent {
    Orbit(Vec2),
    Pan(Vec2),
    Zoom(Vec2),
    Activate(Vec2),
    Cancel,
}

impl ImageViewportAction {
    pub fn intent(self) -> ViewportIntent {
        match self {
            Self::PrimaryDrag(value) => ViewportIntent::Orbit(value),
            Self::SecondaryDrag(value) => ViewportIntent::Pan(value),
            Self::Wheel(value) => ViewportIntent::Zoom(value),
            Self::Activate(value) | Self::ActivateToggle(value) | Self::ActivateAdd(value) => {
                ViewportIntent::Activate(value)
            }
            Self::Cancel => ViewportIntent::Cancel,
        }
    }
}

impl ImageViewportAction {
    pub fn activation_point(self) -> Option<Vec2> {
        match self {
            Self::Activate(point) | Self::ActivateToggle(point) | Self::ActivateAdd(point) => {
                Some(point)
            }
            _ => None,
        }
    }
    /// Decodes only this viewport's documented action kind and property payload.
    pub fn from_ui(action: &UiAction, viewport: WidgetId) -> Option<Self> {
        if action.source != viewport {
            return None;
        }
        if action.kind == UiActionKind::Cancelled && action.value == UiActionValue::None {
            return Some(Self::Cancel);
        }
        let UiActionValue::Property {
            key,
            value: UiPropertyValue::Vector2(value),
        } = &action.value
        else {
            return None;
        };
        let delta = Vec2::new(value[0] as f32, value[1] as f32);
        if !finite(delta) {
            return None;
        }
        match (action.kind, key.as_str()) {
            (UiActionKind::Moved, PRIMARY) => Some(Self::PrimaryDrag(delta)),
            (UiActionKind::Moved, SECONDARY) => Some(Self::SecondaryDrag(delta)),
            (UiActionKind::ValueChanged, WHEEL) => Some(Self::Wheel(delta)),
            (UiActionKind::Activated, ACTIVATE) => Some(Self::Activate(delta)),
            (UiActionKind::Activated, ACTIVATE_TOGGLE) => Some(Self::ActivateToggle(delta)),
            (UiActionKind::Activated, ACTIVATE_ADD) => Some(Self::ActivateAdd(delta)),
            _ => None,
        }
    }

    pub fn to_ui(self, viewport: WidgetId) -> UiAction {
        let (kind, key, value) = match self {
            Self::PrimaryDrag(value) => (UiActionKind::Moved, PRIMARY, value),
            Self::SecondaryDrag(value) => (UiActionKind::Moved, SECONDARY, value),
            Self::Wheel(value) => (UiActionKind::ValueChanged, WHEEL, value),
            Self::Activate(value) => (UiActionKind::Activated, ACTIVATE, value),
            Self::ActivateToggle(value) => (UiActionKind::Activated, ACTIVATE_TOGGLE, value),
            Self::ActivateAdd(value) => (UiActionKind::Activated, ACTIVATE_ADD, value),
            Self::Cancel => return UiAction::new(viewport, UiActionKind::Cancelled),
        };
        UiAction::new(viewport, kind).with_value(UiActionValue::Property {
            key: key.into(),
            value: UiPropertyValue::Vector2([f64::from(value.x), f64::from(value.y)]),
        })
    }
}

/// Optional detailed pointer intent, independent of [`ImageViewportAction`].
///
/// Positions are absolute logical pixels relative to the viewport's current top-left, not
/// deltas or normalized coordinates. Captured positions may be outside its bounds. Begin is
/// immediate, Update includes motion below the legacy drag threshold, and End contains the
/// matching release's final position. Cancel carries no potentially invalid position.
/// Leaving without a press also emits Cancel to clear host hover; captured drags retain ownership.
/// The host arbitrates these intents with the legacy camera/activation intents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageViewportGestureAction {
    Hover(Vec2),
    Begin {
        button: PointerButton,
        position: Vec2,
    },
    Update {
        button: PointerButton,
        position: Vec2,
    },
    End {
        button: PointerButton,
        position: Vec2,
    },
    Cancel,
}

impl ImageViewportGestureAction {
    pub fn from_ui(action: &UiAction, viewport: WidgetId) -> Option<Self> {
        if action.source != viewport {
            return None;
        }
        let UiActionValue::Property { key, value } = &action.value else {
            return None;
        };
        if action.kind == UiActionKind::Cancelled && key == GESTURE_CANCEL {
            return (*value == UiPropertyValue::Boolean(true)).then_some(Self::Cancel);
        }
        let UiPropertyValue::Vector2(value) = value else {
            return None;
        };
        let position = Vec2::new(value[0] as f32, value[1] as f32);
        if !finite(position) {
            return None;
        }
        if action.kind == UiActionKind::Moved && key == GESTURE_HOVER {
            return Some(Self::Hover(position));
        }
        let button = match key.as_str() {
            GESTURE_PRIMARY => PointerButton::Primary,
            GESTURE_SECONDARY => PointerButton::Secondary,
            _ => return None,
        };
        match action.kind {
            UiActionKind::Pressed => Some(Self::Begin { button, position }),
            UiActionKind::Moved => Some(Self::Update { button, position }),
            UiActionKind::Released => Some(Self::End { button, position }),
            _ => None,
        }
    }

    pub fn to_ui(self, viewport: WidgetId) -> UiAction {
        let (kind, button, position) = match self {
            Self::Hover(position) => (UiActionKind::Moved, None, position),
            Self::Begin { button, position } => (UiActionKind::Pressed, Some(button), position),
            Self::Update { button, position } => (UiActionKind::Moved, Some(button), position),
            Self::End { button, position } => (UiActionKind::Released, Some(button), position),
            Self::Cancel => {
                return UiAction::new(viewport, UiActionKind::Cancelled).with_value(
                    UiActionValue::Property {
                        key: GESTURE_CANCEL.into(),
                        value: UiPropertyValue::Boolean(true),
                    },
                );
            }
        };
        let key = match button {
            Some(PointerButton::Primary) => GESTURE_PRIMARY,
            Some(PointerButton::Secondary) => GESTURE_SECONDARY,
            None => GESTURE_HOVER,
        };
        UiAction::new(viewport, kind).with_value(UiActionValue::Property {
            key: key.into(),
            value: UiPropertyValue::Vector2([f64::from(position.x), f64::from(position.y)]),
        })
    }
}

#[derive(Clone, Copy)]
struct Press {
    selection: ActivationSelection,
    button: PointerButton,
    origin: Vec2,
    last: Vec2,
    dragging: bool,
    emit_gestures: bool,
    secondary_pan: bool,
    secondary_context: bool,
}

#[derive(Clone, Copy)]
enum ActivationSelection {
    Replace,
    Toggle,
    Add,
}

impl ActivationSelection {
    fn action(self, point: Vec2) -> ImageViewportAction {
        match self {
            Self::Replace => ImageViewportAction::Activate(point),
            Self::Toggle => ImageViewportAction::ActivateToggle(point),
            Self::Add => ImageViewportAction::ActivateAdd(point),
        }
    }
}

/// A wrapper around [`ExternalImage`] with one registered Widget ID.
///
/// The image is painted directly and is not registered as a second child. The parent provides
/// backgrounds and overlays; the host binds/replaces the transient image and consumes actions.
/// A press captures immediately. Motion starts at 4 logical pixels and continues outside bounds
/// until the matching release, pointer cancellation, or focus loss. Escape cancels; Enter/Space
/// activate the center. No interaction changes layout or rebuilds the image mesh.
/// 由宿主投影到视口局部坐标的叠加线。与图像共享绘制裁剪区域。
#[derive(Clone, Debug, PartialEq)]
pub struct ViewportGuide {
    pub points: Vec<Vec2>,
    pub color: Color32,
    pub width: f32,
}

pub struct ImageViewport {
    image: ExternalImage,
    press: Option<Press>,
    emit_gestures: bool,
    secondary_policy: ImageViewportSecondaryPolicy,
    image_aspect_ratio: Option<f32>,
    image_fit_dirty: bool,
    guides: Vec<ViewportGuide>,
}

impl ImageViewport {
    pub fn new(image_id: ExternalImageId) -> Self {
        Self {
            image: ExternalImage::new(image_id),
            press: None,
            emit_gestures: false,
            secondary_policy: ImageViewportSecondaryPolicy::Pan,
            image_aspect_ratio: None,
            image_fit_dirty: false,
            guides: Vec::new(),
        }
    }
    pub fn guides(&self) -> &[ViewportGuide] {
        &self.guides
    }

    pub fn set_guides(&mut self, guides: Vec<ViewportGuide>) -> bool {
        if self.guides == guides {
            return false;
        }
        self.guides = guides;
        self.image_fit_dirty = true;
        true
    }

    pub fn image_id(&self) -> ExternalImageId {
        self.image.image_id()
    }
    pub fn set_image_id(&mut self, image_id: ExternalImageId) {
        self.image.set_image_id(image_id);
    }
    pub fn alt(&self) -> &str {
        self.image.alt()
    }
    pub fn set_alt(&mut self, alt: impl Into<String>) {
        self.image.set_alt(alt);
    }

    /// Fits a fixed-size image inside the viewport without changing layout or
    /// input coordinates. None retains the existing fill behavior.
    pub fn set_image_aspect_ratio(&mut self, ratio: Option<f32>) -> Result<(), &'static str> {
        if ratio.is_some_and(|value| !value.is_finite() || value <= 0.) {
            return Err("image aspect ratio must be finite and positive");
        }
        if self.image_aspect_ratio != ratio {
            self.image_aspect_ratio = ratio;
            self.image_fit_dirty = true;
        }
        Ok(())
    }
    pub fn image_draw_bounds(&self) -> Rect {
        let bounds = self.image.bounds();
        let Some(ratio) = self.image_aspect_ratio else {
            return bounds;
        };
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            return bounds;
        }
        let fitted = if size.x / size.y >= ratio {
            Vec2::new(size.y * ratio, size.y)
        } else {
            Vec2::new(size.x, size.x / ratio)
        };
        let min = bounds.min + (size - fitted) * 0.5;
        Rect::from_min_max(min, min + fitted)
    }

    /// Enables detailed pointer actions in addition to the unchanged legacy actions.
    /// Defaults to false. A change takes effect for hover and the next press; an active press
    /// retains its original setting so its Begin is always paired with End or Cancel.
    pub fn set_emit_gestures(&mut self, emit: bool) {
        self.emit_gestures = emit;
    }

    /// Applies to the next press. The current press retains its captured mode.
    pub fn set_secondary_policy(&mut self, policy: ImageViewportSecondaryPolicy) {
        self.secondary_policy = policy;
    }

    pub fn context_position_from_ui(action: &UiAction, viewport: WidgetId) -> Option<Vec2> {
        if action.source != viewport || action.kind != UiActionKind::ContextRequested {
            return None;
        }
        let UiActionValue::Property {
            key,
            value: UiPropertyValue::Vector2(value),
        } = &action.value
        else {
            return None;
        };
        let position = Vec2::new(value[0] as f32, value[1] as f32);
        (key == CONTEXT && finite(position)).then_some(position)
    }

    fn emit_context(&self, ctx: &mut EventContext<'_>, position: Vec2) {
        ctx.emit_action_value(
            UiActionKind::ContextRequested,
            UiActionValue::Property {
                key: CONTEXT.into(),
                value: UiPropertyValue::Vector2([f64::from(position.x), f64::from(position.y)]),
            },
        );
    }

    fn emit_gesture(&self, ctx: &mut EventContext<'_>, action: ImageViewportGestureAction) {
        let action = action.to_ui(self.id());
        ctx.emit_action_value(action.kind, action.value);
    }

    fn emit(&self, ctx: &mut EventContext<'_>, action: ImageViewportAction) {
        let action = action.to_ui(self.id());
        ctx.emit_action_value(action.kind, action.value);
    }
    fn cancel(&mut self, ctx: &mut EventContext<'_>, always: bool) {
        let press = self.press.take();
        if press.map_or(self.emit_gestures, |press| press.emit_gestures) {
            self.emit_gesture(ctx, ImageViewportGestureAction::Cancel);
        }
        if press.is_some() || always {
            ctx.release_pointer();
            self.emit(ctx, ImageViewportAction::Cancel);
            ctx.stop_propagation();
        }
    }
    fn motion(&mut self, ctx: &mut EventContext<'_>, position: Vec2) {
        let Some(press) = self.press.as_mut() else {
            return;
        };
        let distance = position - press.origin;
        let was_dragging = press.dragging;
        press.dragging |= distance.length_squared() >= DRAG_SLOP_SQUARED;
        let delta = position
            - if was_dragging {
                press.last
            } else {
                press.origin
            };
        press.last = position;
        let action = if press.dragging && delta != Vec2::ZERO {
            Some(match press.button {
                PointerButton::Primary => ImageViewportAction::PrimaryDrag(delta),
                PointerButton::Secondary if press.secondary_pan => {
                    ImageViewportAction::SecondaryDrag(delta)
                }
                PointerButton::Secondary => return,
            })
        } else {
            None
        };
        if let Some(action) = action {
            self.emit(ctx, action);
        }
    }
}
fn finite(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}

impl Widget for ImageViewport {
    fn id(&self) -> WidgetId {
        self.image.id()
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(constraints.max)
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.image.layout(origin, max_size);
    }
    fn bounds(&self) -> Rect {
        self.image.bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.image_aspect_ratio.is_some() {
            renderer.draw_external_image(
                self.image_id(),
                self.image_draw_bounds(),
                self.image.tint(),
            );
        } else {
            self.image.render(renderer);
        }
        if !self.guides.is_empty() {
            let origin = self.bounds().min;
            renderer.push_clip(self.bounds());
            for guide in &self.guides {
                let points: Vec<_> = guide.points.iter().map(|point| origin + *point).collect();
                renderer.draw_polyline_aa(
                    &points,
                    eui::renderer::StrokeStyle::new(guide.color, guide.width),
                );
            }
            renderer.pop_clip();
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        match self.image.invalidation() {
            WidgetInvalidation::Clean if self.image_fit_dirty => WidgetInvalidation::Paint,
            other => other,
        }
    }
    fn mark_clean(&mut self) {
        self.image.mark_clean();
        self.image_fit_dirty = false;
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                if pointer.kind == PointerEventKind::Cancel {
                    self.cancel(ctx, false);
                    return;
                }
                if !finite(pointer.position) {
                    self.cancel(ctx, false);
                    return;
                }
                let local = pointer.position - self.bounds().min;
                if (self.emit_gestures || self.press.is_some_and(|press| press.emit_gestures))
                    && !finite(local)
                {
                    self.cancel(ctx, false);
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down if self.press.is_some() => ctx.stop_propagation(),
                    PointerEventKind::Down if rect_contains(self.bounds(), pointer.position) => {
                        if self.press.is_none() {
                            self.press = Some(Press {
                                selection: if pointer.modifiers.control || pointer.modifiers.command
                                {
                                    ActivationSelection::Toggle
                                } else if pointer.modifiers.shift {
                                    ActivationSelection::Add
                                } else {
                                    ActivationSelection::Replace
                                },
                                button: pointer.button,
                                origin: pointer.position,
                                last: pointer.position,
                                dragging: false,
                                emit_gestures: self.emit_gestures,
                                secondary_pan: pointer.button == PointerButton::Secondary
                                    && (self.secondary_policy == ImageViewportSecondaryPolicy::Pan
                                        || pointer.modifiers.shift),
                                secondary_context: pointer.button == PointerButton::Secondary
                                    && self.secondary_policy
                                        == ImageViewportSecondaryPolicy::ContextMenuShiftPan
                                    && !pointer.modifiers.shift,
                            });
                            if self.emit_gestures {
                                self.emit_gesture(
                                    ctx,
                                    ImageViewportGestureAction::Begin {
                                        button: pointer.button,
                                        position: local,
                                    },
                                );
                            }
                            ctx.capture_pointer();
                            ctx.request_focus();
                        }
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Move if self.press.is_some() => {
                        // The captured press owns the gesture, including motion outside bounds.
                        let press = self.press.unwrap();
                        if press.emit_gestures {
                            self.emit_gesture(
                                ctx,
                                ImageViewportGestureAction::Update {
                                    button: press.button,
                                    position: local,
                                },
                            );
                        }
                        self.motion(ctx, pointer.position);
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Up
                        if self
                            .press
                            .is_some_and(|press| press.button == pointer.button) =>
                    {
                        self.motion(ctx, pointer.position);
                        let press = self.press.take().unwrap();
                        ctx.release_pointer();
                        if press.emit_gestures {
                            self.emit_gesture(
                                ctx,
                                ImageViewportGestureAction::End {
                                    button: press.button,
                                    position: local,
                                },
                            );
                        }
                        if press.button == PointerButton::Primary
                            && !press.dragging
                            && rect_contains(self.bounds(), pointer.position)
                        {
                            self.emit(
                                ctx,
                                press.selection.action(pointer.position - self.bounds().min),
                            );
                        } else if press.secondary_context
                            && !press.dragging
                            && rect_contains(self.bounds(), pointer.position)
                        {
                            self.emit_context(ctx, press.origin - self.bounds().min);
                        }
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Up if self.press.is_some() => ctx.stop_propagation(),
                    PointerEventKind::Move
                        if self.emit_gestures && rect_contains(self.bounds(), pointer.position) =>
                    {
                        self.emit_gesture(ctx, ImageViewportGestureAction::Hover(local));
                    }
                    PointerEventKind::Leave if self.emit_gestures && self.press.is_none() => {
                        self.emit_gesture(ctx, ImageViewportGestureAction::Cancel);
                    }
                    _ => {}
                }
            }
            UiEventKind::Wheel(wheel)
                if rect_contains(self.bounds(), wheel.position)
                    && finite(wheel.position)
                    && finite(wheel.delta) =>
            {
                if wheel.delta != Vec2::ZERO {
                    self.emit(ctx, ImageViewportAction::Wheel(wheel.delta));
                }
                ctx.stop_propagation();
            }
            UiEventKind::Key(key) if ctx.is_focused() => match key.key {
                UiKey::Escape => self.cancel(ctx, true),
                UiKey::Enter | UiKey::Space => {
                    if self.press.is_none() && key.repeat_count <= 1 {
                        self.emit(
                            ctx,
                            ImageViewportAction::Activate(self.bounds().size() * 0.5),
                        );
                    }
                    ctx.stop_propagation();
                }
                _ => {}
            },
            UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out => {
                self.cancel(ctx, false)
            }
            _ => {}
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: FocusPolicy::Strong,
            layout_support: self.image.layout_support(),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for ImageViewport {
    fn semantics(&self) -> WidgetSemantics {
        // EUI has no Image role. A generic interactive surface avoids misrepresenting it as a button.
        WidgetSemantics {
            label: (!self.alt().is_empty()).then(|| self.alt().to_owned()),
            description: Some(
                "Image viewport. Drag to interact; Enter or Space to activate; Escape to cancel."
                    .into(),
            ),
            actions: vec![SemanticsActionKind::Focus, SemanticsActionKind::Activate],
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for ImageViewport {
    fn arrange(&mut self, rect: Rect) {
        self.image.arrange(rect);
    }
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.image.measure_with(input)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.image.arrange_in_slot(rect);
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use eui::WidgetSurface;

    #[test]
    fn fixed_image_fit_preserves_viewport_layout_and_only_invalidates_paint() {
        let mut viewport = ImageViewport::new(ExternalImageId::new());
        let bounds = Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(210., 120.));
        viewport.arrange_in_slot(bounds);
        viewport.mark_clean();
        assert_eq!(viewport.image_draw_bounds(), bounds);
        viewport.set_image_aspect_ratio(Some(1.)).unwrap();
        assert_eq!(viewport.bounds(), bounds);
        assert_eq!(
            viewport.image_draw_bounds(),
            Rect::from_min_max(Vec2::new(60., 20.), Vec2::new(160., 120.))
        );
        assert_eq!(viewport.invalidation(), WidgetInvalidation::Paint);
        viewport.mark_clean();
        viewport.set_image_aspect_ratio(Some(1.)).unwrap();
        assert_eq!(viewport.invalidation(), WidgetInvalidation::Clean);
        for invalid in [0., -1., f32::NAN, f32::INFINITY] {
            assert!(viewport.set_image_aspect_ratio(Some(invalid)).is_err());
            assert_eq!(viewport.invalidation(), WidgetInvalidation::Clean);
        }
        viewport.set_image_aspect_ratio(Some(4.)).unwrap();
        assert_eq!(
            viewport.image_draw_bounds(),
            Rect::from_min_max(Vec2::new(10., 45.), Vec2::new(210., 95.))
        );
        viewport.set_image_aspect_ratio(None).unwrap();
        assert_eq!(viewport.image_draw_bounds(), bounds);
    }
    use super::*;
    use cell_graphics::paint_image::{EXTERNAL_IMAGE_MODE, PaintImage};
    use eui::layout::LayoutSupport;
    use eui::{FontAtlas, PointerState, UiInput, UiScene};
    use math::Color32;

    const SIZE: Vec2 = Vec2::new(100., 80.);

    #[test]
    fn slot_viewport_preserves_image_identity_and_exact_interaction_bounds() {
        let source = ExternalImageId::new();
        let mut viewport = ImageViewport::new(source);
        let id = viewport.id();
        let size = Vec2::new(480.0, 320.0);
        assert_eq!(viewport.measure_with(MeasureInput::tight(size)), size);
        let slot = Rect::from_min_max(Vec2::new(24.0, 36.0), Vec2::new(24.0, 36.0) + size);
        viewport.arrange_in_slot(slot);
        assert_eq!(viewport.bounds(), slot);
        assert_eq!(viewport.id(), id);
        assert_eq!(viewport.image_id(), source);
        assert_eq!(viewport.layout_support(), LayoutSupport::Slot);
    }
    fn pointer(position: Vec2, pressed: bool, released: bool) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released,
            }),
            ..Default::default()
        }
    }
    fn actions(scene: &mut UiScene, id: WidgetId, input: UiInput) -> Vec<ImageViewportAction> {
        scene
            .update(SIZE, input)
            .actions
            .iter()
            .filter_map(|action| ImageViewportAction::from_ui(action, id))
            .collect()
    }
    fn scene() -> (UiScene, WidgetId) {
        let mut viewport = ImageViewport::new(ExternalImageId::new());
        viewport.set_alt("Preview");
        let id = viewport.id();
        let mut scene = UiScene::new(viewport);
        scene.update(SIZE, UiInput::default());
        assert_eq!(scene.duplicate_widget_ids().count(), 0);
        let semantics = scene.semantics_tree().unwrap();
        assert_eq!(semantics.id, id);
        assert!(semantics.children.is_empty());
        assert_eq!(semantics.semantics.label.as_deref(), Some("Preview"));
        (scene, id)
    }

    fn gesture_scene() -> (UiScene, WidgetId) {
        let mut viewport = ImageViewport::new(ExternalImageId::new());
        viewport.set_emit_gestures(true);
        let id = viewport.id();
        let mut parent = eui::SizeBox::new().with_child(viewport);
        parent.set_padding(Vec2::splat(10.));
        let mut scene = UiScene::new(parent);
        scene.update(SIZE, UiInput::default());
        (scene, id)
    }

    fn gestures(
        scene: &mut UiScene,
        id: WidgetId,
        input: UiInput,
    ) -> Vec<ImageViewportGestureAction> {
        scene
            .update(SIZE, input)
            .actions
            .iter()
            .filter_map(|action| ImageViewportGestureAction::from_ui(action, id))
            .collect()
    }

    #[test]
    fn detailed_gesture_local_coordinates_slop_matching_release_and_legacy_coexist() {
        use ImageViewportGestureAction as G;
        let (mut scene, id) = gesture_scene();
        let start = Vec2::new(30., 30.);
        assert_eq!(
            gestures(&mut scene, id, pointer(start, false, false)),
            vec![G::Hover(Vec2::new(20., 20.))]
        );
        let mut down = pointer(start, true, false);
        down.pointer_pressed = true;
        let output = gestures(&mut scene, id, down);
        assert_eq!(
            output.last(),
            Some(&G::Begin {
                button: PointerButton::Primary,
                position: Vec2::new(20., 20.)
            })
        );
        assert_eq!(scene.focused_widget(), Some(id));
        let frame = scene.update(SIZE, pointer(start + Vec2::new(2., 0.), true, false));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|a| G::from_ui(a, id))
                .collect::<Vec<_>>(),
            vec![G::Update {
                button: PointerButton::Primary,
                position: Vec2::new(22., 20.)
            }]
        );
        assert!(
            !frame
                .actions
                .iter()
                .any(|a| ImageViewportAction::from_ui(a, id).is_some())
        );
        let mut wrong_up = pointer(Vec2::new(140., 90.), true, false);
        wrong_up.secondary_pointer_released = true;
        let frame = scene.update(SIZE, wrong_up);
        assert!(frame.actions.is_empty());
        let frame = scene.update(SIZE, pointer(Vec2::new(141., 91.), true, false));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|a| G::from_ui(a, id))
                .collect::<Vec<_>>(),
            vec![G::Update {
                button: PointerButton::Primary,
                position: Vec2::new(131., 81.)
            }]
        );
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|a| ImageViewportAction::from_ui(a, id))
                .collect::<Vec<_>>(),
            vec![ImageViewportAction::PrimaryDrag(Vec2::new(111., 61.))]
        );
        let output = gestures(&mut scene, id, pointer(Vec2::new(150., 100.), false, true));
        assert_eq!(
            output.last(),
            Some(&G::End {
                button: PointerButton::Primary,
                position: Vec2::new(140., 90.)
            })
        );
        assert!(!output.iter().any(|a| matches!(a, G::Hover(_))));
        assert!(gestures(&mut scene, id, pointer(Vec2::new(160., 110.), false, false)).is_empty());
    }

    #[test]
    fn detailed_secondary_click_and_switch_changes_apply_to_next_press() {
        use ImageViewportGestureAction as G;
        let (mut scene, id) = gesture_scene();
        let start = Vec2::new(30., 30.);
        let mut down = pointer(start, false, false);
        down.secondary_pointer_pressed = true;
        assert!(gestures(&mut scene, id, down).contains(&G::Begin {
            button: PointerButton::Secondary,
            position: Vec2::new(20., 20.)
        }));
        scene.with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ImageViewport>()
                .unwrap()
                .set_emit_gestures(false)
        });
        let mut up = pointer(start + Vec2::new(1., 2.), false, false);
        up.secondary_pointer_released = true;
        let frame = scene.update(SIZE, up);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|a| G::from_ui(a, id))
                .next_back(),
            Some(G::End {
                button: PointerButton::Secondary,
                position: Vec2::new(21., 22.)
            })
        );
        assert!(
            !frame
                .actions
                .iter()
                .any(|a| ImageViewportAction::from_ui(a, id).is_some())
        );
        let mut down = pointer(start, true, false);
        down.pointer_pressed = true;
        assert!(gestures(&mut scene, id, down).is_empty());
        scene.with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ImageViewport>()
                .unwrap()
                .set_emit_gestures(true)
        });
        assert!(gestures(&mut scene, id, pointer(start, false, true)).is_empty());
    }

    #[test]
    fn detailed_hover_leave_clears_host_hover_without_ending_a_captured_drag() {
        use ImageViewportGestureAction as G;
        let (mut scene, id) = gesture_scene();
        let start = Vec2::new(30., 30.);
        assert_eq!(
            gestures(&mut scene, id, pointer(start, false, false)),
            vec![G::Hover(Vec2::new(20., 20.))]
        );
        let frame = scene.update(SIZE, pointer(Vec2::new(5., 5.), false, false));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|a| G::from_ui(a, id))
                .collect::<Vec<_>>(),
            vec![G::Cancel]
        );
        assert!(
            !frame
                .actions
                .iter()
                .any(|a| ImageViewportAction::from_ui(a, id).is_some())
        );
        let mut down = pointer(start, true, false);
        down.pointer_pressed = true;
        gestures(&mut scene, id, down);
        let output = gestures(&mut scene, id, pointer(Vec2::new(5., 5.), true, false));
        assert_eq!(
            output,
            vec![G::Update {
                button: PointerButton::Primary,
                position: Vec2::new(-5., -5.)
            }]
        );
        assert_eq!(
            gestures(&mut scene, id, pointer(Vec2::new(5., 5.), false, true)),
            vec![G::End {
                button: PointerButton::Primary,
                position: Vec2::new(-5., -5.)
            }]
        );
    }

    #[test]
    fn detailed_cancel_releases_without_end_or_activation() {
        use ImageViewportGestureAction as G;
        let start = Vec2::new(30., 30.);
        for cancellation in 0..4 {
            let (mut scene, id) = gesture_scene();
            let mut down = pointer(start, true, false);
            down.pointer_pressed = true;
            gestures(&mut scene, id, down);
            let mut cancel = pointer(start, true, false);
            match cancellation {
                0 => cancel.cancel = true,
                1 => cancel.window_focused = Some(false),
                2 => cancel.pointer = None,
                _ => cancel.pointer.as_mut().unwrap().position.x = f32::NAN,
            }
            let frame = scene.update(SIZE, cancel);
            let output: Vec<_> = frame
                .actions
                .iter()
                .filter_map(|a| G::from_ui(a, id))
                .collect();
            assert!(
                output.contains(&G::Cancel),
                "case {cancellation}: {output:?}"
            );
            assert!(!output.iter().any(|a| matches!(a, G::End { .. })));
            assert!(!frame.actions.iter().any(|a| matches!(
                ImageViewportAction::from_ui(a, id),
                Some(ImageViewportAction::Activate(_))
            )));
            assert!(
                !gestures(&mut scene, id, pointer(start, false, true))
                    .iter()
                    .any(|a| matches!(a, G::End { .. }))
            );
        }
    }

    #[test]
    fn detailed_decoder_is_strict_and_disjoint_from_legacy() {
        use ImageViewportGestureAction as G;
        let id = WidgetId::from_u128(7);
        let position = Vec2::new(-3., 150.);
        for value in [
            G::Hover(position),
            G::Begin {
                button: PointerButton::Primary,
                position,
            },
            G::Update {
                button: PointerButton::Secondary,
                position,
            },
            G::End {
                button: PointerButton::Primary,
                position,
            },
            G::Cancel,
        ] {
            let action = value.to_ui(id);
            assert_eq!(G::from_ui(&action, id), Some(value));
            assert_eq!(G::from_ui(&action, WidgetId::from_u128(8)), None);
            assert_eq!(ImageViewportAction::from_ui(&action, id), None);
            let mut wrong_kind = action.clone();
            wrong_kind.kind = UiActionKind::Custom;
            assert_eq!(G::from_ui(&wrong_kind, id), None);
        }
        assert_eq!(G::from_ui(&ImageViewportAction::Cancel.to_ui(id), id), None);
        assert_eq!(
            G::from_ui(&G::Hover(Vec2::new(f32::NAN, 0.)).to_ui(id), id),
            None
        );
        let overflow = UiAction::new(id, UiActionKind::Moved).with_value(UiActionValue::Property {
            key: GESTURE_PRIMARY.into(),
            value: UiPropertyValue::Vector2([f64::MAX, 0.]),
        });
        assert_eq!(G::from_ui(&overflow, id), None);
        let (mut scene, id) = scene();
        let mut down = pointer(Vec2::new(20., 20.), true, false);
        down.pointer_pressed = true;
        assert!(gestures(&mut scene, id, down).is_empty());
        assert!(gestures(&mut scene, id, pointer(Vec2::new(50., 30.), false, true)).is_empty());
    }

    #[test]
    fn routed_primary_slop_capture_outside_and_matching_release() {
        let (mut scene, id) = scene();
        let start = Vec2::new(20., 20.);
        let mut down = pointer(start, true, false);
        down.pointer_pressed = true;
        assert!(actions(&mut scene, id, down).is_empty());
        assert_eq!(scene.focused_widget(), Some(id));
        assert!(
            actions(
                &mut scene,
                id,
                pointer(start + Vec2::new(3., 0.), true, false)
            )
            .is_empty()
        );
        assert_eq!(
            actions(
                &mut scene,
                id,
                pointer(start + Vec2::new(4., 0.), true, false)
            ),
            vec![ImageViewportAction::PrimaryDrag(Vec2::new(4., 0.))]
        );
        assert_eq!(
            actions(&mut scene, id, pointer(Vec2::new(150., 90.), true, false)),
            vec![ImageViewportAction::PrimaryDrag(Vec2::new(126., 70.))]
        );
        assert_eq!(
            actions(&mut scene, id, pointer(Vec2::new(160., 100.), false, true)),
            vec![ImageViewportAction::PrimaryDrag(Vec2::new(10., 10.))]
        );
        assert!(actions(&mut scene, id, pointer(Vec2::new(170., 100.), false, false)).is_empty());
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .unwrap()
                    .press
                    .is_none())
                .unwrap()
        );
    }

    #[test]
    fn routed_secondary_capture_releases_outside_without_click_activation() {
        let (mut scene, id) = scene();
        let mut down = pointer(Vec2::new(20., 20.), false, false);
        down.secondary_pointer_pressed = true;
        assert!(actions(&mut scene, id, down).is_empty());
        assert_eq!(
            actions(&mut scene, id, pointer(Vec2::new(130., 90.), false, false)),
            vec![ImageViewportAction::SecondaryDrag(Vec2::new(110., 70.))]
        );
        let mut up = pointer(Vec2::new(135., 95.), false, false);
        up.secondary_pointer_released = true;
        assert_eq!(
            actions(&mut scene, id, up),
            vec![ImageViewportAction::SecondaryDrag(Vec2::new(5., 5.))]
        );
        assert!(actions(&mut scene, id, pointer(Vec2::new(20., 20.), false, false)).is_empty());
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .unwrap()
                    .press
                    .is_none())
                .unwrap()
        );
    }

    #[test]
    fn scene_secondary_click_requests_context_and_latched_shift_drag_only_pans() {
        let (mut scene, id) = scene();
        scene.with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ImageViewport>()
                .unwrap()
                .set_secondary_policy(ImageViewportSecondaryPolicy::ContextMenuShiftPan);
        });

        let start = Vec2::new(20., 20.);
        let mut down = pointer(start, false, false);
        down.secondary_pointer_pressed = true;
        assert!(actions(&mut scene, id, down).is_empty());
        let mut up = pointer(start, false, false);
        up.secondary_pointer_released = true;
        let frame = scene.update(SIZE, up);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|action| ImageViewport::context_position_from_ui(action, id))
                .collect::<Vec<_>>(),
            [start]
        );

        let mut down = pointer(start, false, false);
        down.secondary_pointer_pressed = true;
        scene.update(SIZE, down);
        assert!(actions(&mut scene, id, pointer(Vec2::new(40., 20.), false, false)).is_empty());
        let mut up = pointer(Vec2::new(40., 20.), false, false);
        up.secondary_pointer_released = true;
        let frame = scene.update(SIZE, up);
        assert!(frame.actions.iter().all(|action| {
            ImageViewport::context_position_from_ui(action, id).is_none()
                && ImageViewportAction::from_ui(action, id).is_none()
        }));

        let mut down = pointer(start, false, false);
        down.secondary_pointer_pressed = true;
        down.modifiers.shift = true;
        scene.update(SIZE, down);
        let moved = pointer(Vec2::new(40., 20.), false, false);
        assert_eq!(
            actions(&mut scene, id, moved),
            [ImageViewportAction::SecondaryDrag(Vec2::new(20., 0.))],
            "releasing Shift during the drag retains the pan selected at press"
        );
        let mut up = pointer(Vec2::new(40., 20.), false, false);
        up.secondary_pointer_released = true;
        let frame = scene.update(SIZE, up);
        assert!(
            frame
                .actions
                .iter()
                .all(|action| ImageViewport::context_position_from_ui(action, id).is_none())
        );

        let mut down = pointer(start, false, false);
        down.secondary_pointer_pressed = true;
        down.modifiers.shift = true;
        scene.update(SIZE, down);
        let mut up = pointer(start, false, false);
        up.secondary_pointer_released = true;
        let frame = scene.update(SIZE, up);
        assert!(frame.actions.iter().all(|action| {
            ImageViewport::context_position_from_ui(action, id).is_none()
                && ImageViewportAction::from_ui(action, id).is_none()
        }));

        let mut down = pointer(start, false, false);
        down.secondary_pointer_pressed = true;
        scene.update(SIZE, down);
        let mut moved = pointer(Vec2::new(40., 20.), false, false);
        moved.modifiers.shift = true;
        assert!(
            actions(&mut scene, id, moved).is_empty(),
            "pressing Shift after a context press cannot turn it into a pan"
        );
        let mut up = pointer(Vec2::new(40., 20.), false, false);
        up.secondary_pointer_released = true;
        let frame = scene.update(SIZE, up);
        assert!(
            frame
                .actions
                .iter()
                .all(|action| ImageViewport::context_position_from_ui(action, id).is_none())
        );
    }

    #[test]
    fn routed_click_wheel_keyboard_cancel_and_focus_loss() {
        let (mut scene, id) = scene();
        let start = Vec2::new(20., 20.);
        let mut down = pointer(start, true, false);
        down.pointer_pressed = true;
        actions(&mut scene, id, down.clone());
        assert_eq!(
            actions(
                &mut scene,
                id,
                pointer(start + Vec2::new(2., 1.), false, true)
            ),
            vec![ImageViewportAction::Activate(start + Vec2::new(2., 1.))]
        );
        let mut wheel = pointer(start, false, false);
        wheel.scroll_delta = Vec2::new(3., -12.);
        assert_eq!(
            actions(&mut scene, id, wheel.clone()),
            vec![ImageViewportAction::Wheel(wheel.scroll_delta)]
        );
        wheel.pointer.as_mut().unwrap().position = Vec2::new(120., 100.);
        assert!(actions(&mut scene, id, wheel).is_empty());
        let mut activate = pointer(start, false, false);
        activate.activate = true;
        assert_eq!(
            actions(&mut scene, id, activate),
            vec![ImageViewportAction::Activate(SIZE * 0.5)]
        );
        actions(&mut scene, id, down.clone());
        let mut cancel = pointer(start, true, false);
        cancel.cancel = true;
        assert_eq!(
            actions(&mut scene, id, cancel),
            vec![ImageViewportAction::Cancel]
        );
        assert!(actions(&mut scene, id, pointer(Vec2::new(50., 30.), true, false)).is_empty());
        actions(&mut scene, id, down.clone());
        assert_eq!(
            actions(&mut scene, id, UiInput::default()),
            vec![ImageViewportAction::Cancel]
        );
        actions(&mut scene, id, down);
        let mut unfocused = pointer(start, true, false);
        unfocused.window_focused = Some(false);
        assert_eq!(
            actions(&mut scene, id, unfocused),
            vec![ImageViewportAction::Cancel]
        );
        assert!(
            scene
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .unwrap()
                    .press
                    .is_none())
                .unwrap()
        );
    }

    #[test]
    fn activation_uses_local_pixels_inside_an_offset_parent() {
        let viewport = ImageViewport::new(ExternalImageId::new());
        let id = viewport.id();
        let mut parent = eui::SizeBox::new().with_child(viewport);
        parent.set_padding(Vec2::splat(10.));
        let mut scene = UiScene::new(parent);
        scene.update(SIZE, UiInput::default());
        assert_eq!(scene.duplicate_widget_ids().count(), 0);
        let bounds = scene.with_widget(id, |widget| widget.bounds()).unwrap();
        assert_eq!(bounds.min, Vec2::splat(10.));
        let position = bounds.min + Vec2::new(12., 15.);
        let mut down = pointer(position, true, false);
        down.pointer_pressed = true;
        actions(&mut scene, id, down);
        assert_eq!(
            actions(&mut scene, id, pointer(position, false, true)),
            vec![ImageViewportAction::Activate(Vec2::new(12., 15.))]
        );
    }

    #[test]
    fn resize_keeps_source_and_paints_between_parent_background_and_overlay() {
        let source = ExternalImageId::new();
        let mut viewport = ImageViewport::new(source);
        let id = viewport.id();
        assert_eq!(viewport.measure(LayoutConstraints::loose(SIZE)), SIZE);
        assert_eq!(
            viewport.measure(LayoutConstraints::new(
                Vec2::new(3., 4.),
                Vec2::splat(f32::INFINITY)
            )),
            Vec2::new(3., 4.)
        );
        for bounds in [
            Rect::from_min_max(Vec2::new(10., 20.), Vec2::new(110., 100.)),
            Rect::from_min_max(Vec2::new(30., 40.), Vec2::new(230., 200.)),
        ] {
            viewport.arrange(bounds);
            assert_eq!(viewport.bounds(), bounds);
            let mut font = FontAtlas::default();
            let mut paint = Renderer::new(&mut font, None);
            paint.draw_rect(bounds, Some(Color32::from_rgb(0, 0, 255)), None);
            viewport.render(&mut paint);
            paint.draw_rect(
                Rect::from_min_max(bounds.min, bounds.min + Vec2::splat(5.)),
                Some(Color32::from_rgb(0, 255, 0)),
                None,
            );
            let mesh = paint.into_mesh();
            assert!(
                matches!(mesh.paint_images.as_slice(), [PaintImage::External(image)] if *image == source)
            );
            let external: Vec<_> = mesh
                .vertices
                .iter()
                .filter(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE)
                .collect();
            assert_eq!(external.len(), 4);
            assert_eq!(external[0].pos, bounds.min);
            assert_eq!(external[2].pos, bounds.max);
            assert_ne!(mesh.vertices.first().unwrap().mode, EXTERNAL_IMAGE_MODE);
            assert_ne!(mesh.vertices.last().unwrap().mode, EXTERNAL_IMAGE_MODE);
            assert_eq!((viewport.id(), viewport.image_id()), (id, source));
            viewport.mark_clean();
        }
    }

    #[test]
    fn semantic_decoder_rejects_other_widgets_wrong_kinds_and_nonfinite_values() {
        let id = WidgetId::from_u128(7);
        for value in [
            ImageViewportAction::PrimaryDrag(Vec2::new(1., 2.)),
            ImageViewportAction::SecondaryDrag(Vec2::new(-1., 2.)),
            ImageViewportAction::Wheel(Vec2::new(0., 4.)),
            ImageViewportAction::Activate(Vec2::new(12., 8.)),
            ImageViewportAction::Cancel,
        ] {
            let action = value.to_ui(id);
            assert_eq!(ImageViewportAction::from_ui(&action, id), Some(value));
            assert_eq!(
                ImageViewportAction::from_ui(&action, WidgetId::from_u128(8)),
                None
            );
        }
        let mut action = ImageViewportAction::PrimaryDrag(Vec2::new(1., 0.)).to_ui(id);
        action.kind = UiActionKind::Activated;
        assert_eq!(ImageViewportAction::from_ui(&action, id), None);
        let action = UiAction::new(id, UiActionKind::Moved).with_value(UiActionValue::Property {
            key: PRIMARY.into(),
            value: UiPropertyValue::Vector2([f64::MAX, 0.]),
        });
        assert_eq!(ImageViewportAction::from_ui(&action, id), None);
    }
}
