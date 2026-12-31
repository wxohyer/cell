//! A focusable, captured-input surface over a host-owned image. No camera or resource ownership.

use cell_graphics::paint_image::ExternalImageId;
use eui::WidgetExt;
use eui::layout::MeasureInput;
use eui::widgets::{ContextMenu, UiPropertyValue};
use eui::{
    EventContext, ExternalImage, FocusPolicy, LayoutConstraints, PointerButton, PointerEventKind,
    Renderer, SemanticsActionKind, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventKind,
    UiEventPhase, UiFocusEventKind, UiInputKey, UiKey, UiModifiers, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics,
};
use math::{Color32, Rect, Vec2};

mod navigation;
pub use navigation::{ViewportDirection, ViewportNavigationAction};

const PRIMARY: &str = "image-viewport.primary-drag";
const SECONDARY: &str = "image-viewport.secondary-drag";
const ORBIT: &str = "image-viewport.orbit";
const PAN: &str = "image-viewport.pan";
const WHEEL: &str = "image-viewport.wheel";
const ACTIVATE: &str = "image-viewport.activate";
const ACTIVATE_TOGGLE: &str = "image-viewport.activate-toggle";
const ACTIVATE_ADD: &str = "image-viewport.activate-add";
const GESTURE_HOVER: &str = "image-viewport.gesture.hover";
const GESTURE_PRIMARY: &str = "image-viewport.gesture.primary";
const GESTURE_SECONDARY: &str = "image-viewport.gesture.secondary";
const GESTURE_MIDDLE: &str = "image-viewport.gesture.middle";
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
    Orbit(Vec2),
    Pan(Vec2),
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
            Self::PrimaryDrag(value) | Self::Orbit(value) => ViewportIntent::Orbit(value),
            Self::SecondaryDrag(value) | Self::Pan(value) => ViewportIntent::Pan(value),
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
            (UiActionKind::Moved, ORBIT) => Some(Self::Orbit(delta)),
            (UiActionKind::Moved, PAN) => Some(Self::Pan(delta)),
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
            Self::Orbit(value) => (UiActionKind::Moved, ORBIT, value),
            Self::Pan(value) => (UiActionKind::Moved, PAN, value),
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
            GESTURE_MIDDLE => PointerButton::Middle,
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
            Some(PointerButton::Middle) => GESTURE_MIDDLE,
            Some(PointerButton::Back | PointerButton::Forward) | None => GESTURE_HOVER,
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
    navigation: Option<DragNavigation>,
    immediate: bool,
    secondary_context: bool,
}

#[derive(Clone, Copy)]
enum DragNavigation {
    Orbit,
    Pan,
    Zoom,
}

impl DragNavigation {
    fn with_modifiers(modifiers: UiModifiers) -> Self {
        if modifiers.control || modifiers.command {
            Self::Zoom
        } else if modifiers.shift {
            Self::Pan
        } else {
            Self::Orbit
        }
    }

    fn action(self, delta: Vec2, legacy: bool) -> ImageViewportAction {
        match self {
            Self::Orbit if legacy => ImageViewportAction::PrimaryDrag(delta),
            Self::Pan if legacy => ImageViewportAction::SecondaryDrag(delta),
            Self::Orbit => ImageViewportAction::Orbit(delta),
            Self::Pan => ImageViewportAction::Pan(delta),
            Self::Zoom => ImageViewportAction::Wheel(Vec2::new(0., delta.y)),
        }
    }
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
    emit_transform_keys: bool,
    blender_navigation: bool,
    emulate_middle_button: bool,
    navigation_menu: Option<ContextMenu>,
    last_pointer: Option<Vec2>,
    secondary_policy: ImageViewportSecondaryPolicy,
    image_aspect_ratio: Option<f32>,
    theme: eui::Theme,
    theme_background: Option<fn(&eui::Theme) -> Color32>,
    checkerboard: bool,
    image_fit_dirty: bool,
    guides: Vec<ViewportGuide>,
}

impl ImageViewport {
    pub fn new(image_id: ExternalImageId) -> Self {
        Self {
            image: ExternalImage::new(image_id),
            press: None,
            emit_gestures: false,
            emit_transform_keys: false,
            blender_navigation: false,
            emulate_middle_button: false,
            navigation_menu: None,
            last_pointer: None,
            secondary_policy: ImageViewportSecondaryPolicy::Pan,
            image_aspect_ratio: None,
            theme: eui::Theme::default(),
            theme_background: None,
            checkerboard: false,
            image_fit_dirty: false,
            guides: Vec::new(),
        }
    }
    /// Optional backing for transparent image content, independent of the producer.
    pub fn set_theme_background(&mut self, background: Option<fn(&eui::Theme) -> Color32>) {
        let previous = self.background();
        self.theme_background = background;
        self.image_fit_dirty |= previous != self.background();
    }

    /// Optional checkerboard backing behind transparent viewport images.
    pub fn set_checkerboard(&mut self, enabled: bool) {
        if self.checkerboard != enabled {
            self.checkerboard = enabled;
            self.image_fit_dirty = true;
        }
    }

    pub fn checkerboard(&self) -> bool {
        self.checkerboard
    }

    pub fn background(&self) -> Option<Color32> {
        self.theme_background.map(|color| color(&self.theme))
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

    /// 启用中键导航、精确触控板手势与视口快捷键。当前捕获维持开始时的映射。
    pub fn set_blender_navigation(&mut self, enabled: bool) {
        self.blender_navigation = enabled;
        if enabled {
            let id = self.id();
            self.navigation_menu
                .get_or_insert_with(|| navigation::view_menu(id));
        } else if let Some(menu) = &mut self.navigation_menu {
            menu.set_visible(false);
        }
    }

    /// 视口无物体变换能力时保持关闭。
    pub fn set_emit_transform_keys(&mut self, enabled: bool) {
        self.emit_transform_keys = enabled;
    }

    /// 在 Blender 导航模式下允许通过 Alt／Option 与主键组合模拟中键。
    pub fn set_emulate_middle_button(&mut self, enabled: bool) {
        self.emulate_middle_button = enabled;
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

    fn emit_navigation(&self, ctx: &mut EventContext<'_>, action: ViewportNavigationAction) {
        let action = action.to_ui(self.id());
        ctx.emit_action_value(action.kind, action.value);
        ctx.stop_propagation();
    }

    fn open_view_menu(&mut self, ctx: &mut EventContext<'_>) {
        let bounds = self.bounds();
        let anchor = self
            .last_pointer
            .unwrap_or(bounds.min + bounds.size() * 0.5);
        if let Some(menu) = &mut self.navigation_menu
            && menu.open_at(anchor, bounds)
        {
            ctx.request_layout();
            ctx.stop_propagation();
        }
    }

    fn emit_transform(&self, ctx: &mut EventContext<'_>, action: crate::ViewportTransformAction) {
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
        press.dragging |= if press.immediate {
            distance != Vec2::ZERO
        } else {
            distance.length_squared() >= DRAG_SLOP_SQUARED
        };
        let delta = position
            - if was_dragging {
                press.last
            } else {
                press.origin
            };
        press.last = position;
        if press.dragging
            && delta != Vec2::ZERO
            && let Some(mode) = press.navigation
        {
            // macOS 的 Blender 中键操作按观察方向移动；缩放和滚动手势有独立映射。
            let delta = if eui::is_macos_host()
                && press.immediate
                && matches!(mode, DragNavigation::Orbit | DragNavigation::Pan)
            {
                -delta
            } else {
                delta
            };
            let action = mode.action(delta, !press.immediate);
            self.emit(ctx, action);
        }
    }

    fn navigation_press(
        &self,
        button: PointerButton,
        modifiers: UiModifiers,
    ) -> Option<DragNavigation> {
        if self.blender_navigation {
            let emulated =
                self.emulate_middle_button && button == PointerButton::Primary && modifiers.alt;
            return (button == PointerButton::Middle || emulated)
                .then(|| DragNavigation::with_modifiers(modifiers));
        }
        match button {
            PointerButton::Primary => Some(DragNavigation::Orbit),
            PointerButton::Secondary
                if self.secondary_policy == ImageViewportSecondaryPolicy::Pan
                    || modifiers.shift =>
            {
                Some(DragNavigation::Pan)
            }
            _ => None,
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
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(menu) = &self.navigation_menu {
            visitor(menu);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(menu) = &mut self.navigation_menu {
            visitor(menu);
        }
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        let previous = self.background();
        self.theme = *theme;
        self.image_fit_dirty |= previous != self.background();
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.checkerboard {
            let bounds = self.bounds();
            let dark = self.theme.palette.canvas.r() < 128;
            let (c0, c1) = if dark {
                (Color32::from_rgb(38, 40, 44), Color32::from_rgb(52, 55, 60))
            } else {
                (Color32::from_rgb(214, 218, 224), Color32::from_rgb(236, 239, 244))
            };
            renderer.draw_rect(bounds, Some(c0), None);
            let tile = 16.0_f32;
            let cols = ((bounds.width() / tile).ceil() as i32).max(0);
            let rows = ((bounds.height() / tile).ceil() as i32).max(0);
            renderer.push_clip(bounds);
            for row in 0..rows {
                let y0 = bounds.min.y + row as f32 * tile;
                let y1 = (y0 + tile).min(bounds.max.y);
                let start_col = if row % 2 == 0 { 1 } else { 0 };
                let mut col = start_col;
                while col < cols {
                    let x0 = bounds.min.x + col as f32 * tile;
                    let x1 = (x0 + tile).min(bounds.max.x);
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x1, y1)),
                        Some(c1),
                        None,
                    );
                    col += 2;
                }
            }
            renderer.pop_clip();
        } else if let Some(background) = self.background() {
            renderer.draw_rect(self.bounds(), Some(background), None);
        }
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
        if let Some(menu) = &mut self.navigation_menu {
            menu.mark_clean();
        }
        self.image_fit_dirty = false;
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if self.emit_transform_keys {
            crate::viewport_transform_input::emit_transform_key(event, ctx, self.id());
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
                self.last_pointer = (pointer.kind != PointerEventKind::Leave
                    && rect_contains(self.bounds(), pointer.position))
                .then_some(pointer.position);
                if (self.emit_gestures || self.press.is_some_and(|press| press.emit_gestures))
                    && !finite(local)
                {
                    self.cancel(ctx, false);
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down if self.press.is_some() => ctx.stop_propagation(),
                    PointerEventKind::Down if rect_contains(self.bounds(), pointer.position) => {
                        let navigation = self.navigation_press(pointer.button, pointer.modifiers);
                        let blender_drag = self.blender_navigation && navigation.is_some();
                        if pointer.button == PointerButton::Middle && !blender_drag {
                            return;
                        }
                        let emit_gestures = self.emit_gestures && !blender_drag;
                        self.press = Some(Press {
                            selection: if pointer.modifiers.control || pointer.modifiers.command {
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
                            emit_gestures,
                            navigation,
                            immediate: blender_drag,
                            secondary_context: pointer.button == PointerButton::Secondary
                                && (self.blender_navigation
                                    || self.secondary_policy
                                        == ImageViewportSecondaryPolicy::ContextMenuShiftPan
                                        && !pointer.modifiers.shift),
                        });
                        if emit_gestures {
                            self.emit_gesture(
                                ctx,
                                ImageViewportGestureAction::Begin {
                                    button: pointer.button,
                                    position: local,
                                },
                            );
                        }
                        if self.emit_transform_keys && pointer.button == PointerButton::Secondary {
                            self.emit_transform(ctx, crate::ViewportTransformAction::Cancel);
                        }
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Move if let Some(press) = self.press => {
                        // The captured press owns the gesture, including motion outside bounds.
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
                        let Some(press) = self.press.take() else {
                            return;
                        };
                        ctx.release_pointer();
                        if self.emit_transform_keys
                            && press.button == PointerButton::Primary
                            && !press.immediate
                        {
                            if press.emit_gestures {
                                self.emit_gesture(
                                    ctx,
                                    ImageViewportGestureAction::Update {
                                        button: press.button,
                                        position: local,
                                    },
                                );
                            }
                            self.emit_transform(ctx, crate::ViewportTransformAction::Confirm);
                        }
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
                            && !press.immediate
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
            UiEventKind::TouchpadScroll {
                position,
                delta,
                modifiers,
            } if rect_contains(self.bounds(), *position) => {
                if self.press.is_none() && finite(*delta) && *delta != Vec2::ZERO {
                    let navigation = DragNavigation::with_modifiers(*modifiers);
                    // EUI 滚动量表示浏览方向，环绕和平移需要画面跟随的位移方向。
                    let displacement = match navigation {
                        DragNavigation::Orbit | DragNavigation::Pan => -*delta,
                        DragNavigation::Zoom => *delta,
                    };
                    self.emit(ctx, navigation.action(displacement, false));
                }
                ctx.stop_propagation();
            }
            UiEventKind::Zoom { position, factor }
                if rect_contains(self.bounds(), *position)
                    && factor.is_finite()
                    && *factor > 0. =>
            {
                // OrbitCamera 把逻辑像素变换为对数缩放，保持捏合的方向一致。
                self.emit(
                    ctx,
                    ImageViewportAction::Wheel(Vec2::new(0., -factor.ln() as f32 * 100.)),
                );
                ctx.stop_propagation();
            }
            UiEventKind::Keypad {
                key,
                modifiers,
                repeat,
            } if self.blender_navigation && self.press.is_none() && ctx.is_focused() => {
                if let Some(action) =
                    ViewportNavigationAction::from_keypad(*key, *modifiers, *repeat)
                {
                    self.emit_navigation(ctx, action);
                }
            }
            UiEventKind::KeyState {
                key: UiInputKey::Character(key),
                pressed: true,
                repeat: false,
                modifiers:
                    UiModifiers {
                        control: false,
                        shift: false,
                        alt: false,
                        command: false,
                    },
            } if self.blender_navigation
                && self.press.is_none()
                && ctx.is_focused()
                && key == "`" =>
            {
                self.open_view_menu(ctx);
            }
            UiEventKind::Key(key) if ctx.is_focused() => match key.key {
                UiKey::Escape => self.cancel(ctx, true),
                UiKey::Home
                    if self.blender_navigation
                        && self.press.is_none()
                        && key.modifiers == UiModifiers::default() =>
                {
                    self.emit_navigation(ctx, ViewportNavigationAction::FrameAll);
                }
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
            accepts_middle_pointer: self.blender_navigation,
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
            description: Some(if self.blender_navigation {
                "3D 视口。中键环绕，Shift 与中键平移，滚轮缩放，反引号打开视角菜单。".into()
            } else {
                "Image viewport. Drag to interact; Enter or Space to activate; Escape to cancel."
                    .into()
            }),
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
    fn theme_backing_only_invalidates_paint_and_can_be_removed() {
        let mut view = ImageViewport::new(ExternalImageId::new());
        view.apply_theme(&eui::Theme::dark());
        view.mark_clean();
        assert_eq!(view.background(), None);
        view.set_theme_background(Some(|theme| theme.palette.field));
        assert_eq!(view.invalidation(), WidgetInvalidation::Paint);
        view.mark_clean();
        view.apply_theme(&eui::Theme::light());
        assert_eq!(view.background(), Some(eui::Theme::light().palette.field));
        assert_eq!(view.invalidation(), WidgetInvalidation::Paint);
        view.mark_clean();
        view.apply_theme(&eui::Theme::light());
        assert_eq!(view.invalidation(), WidgetInvalidation::Clean);
        view.set_theme_background(None);
        assert_eq!(view.background(), None);
        assert_eq!(view.invalidation(), WidgetInvalidation::Paint);
    }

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

    #[test]
    fn blender_navigation_captures_middle_and_keeps_primary_and_secondary_for_editing() {
        let mut viewport = ImageViewport::new(ExternalImageId::new());
        viewport.set_blender_navigation(true);
        viewport.set_emit_gestures(true);
        let id = viewport.id();
        let mut runtime = eui::UiRuntime::new(UiScene::new(viewport));
        let mut input = input::UiInputCollector::default();
        let start = Vec2::new(20., 20.);
        let delta = Vec2::new(2., 3.);
        let navigation_delta = if cfg!(target_os = "macos") {
            -delta
        } else {
            delta
        };
        for (modifiers, expected) in [
            (
                UiModifiers::default(),
                ImageViewportAction::Orbit(navigation_delta),
            ),
            (
                UiModifiers {
                    shift: true,
                    ..Default::default()
                },
                ImageViewportAction::Pan(navigation_delta),
            ),
            (
                UiModifiers {
                    control: true,
                    ..Default::default()
                },
                ImageViewportAction::Wheel(Vec2::new(0., 3.)),
            ),
        ] {
            input.pointer_moved(start);
            input.modifiers_input(modifiers);
            input.middle_button(true);
            input.modifiers_input(UiModifiers::default());
            input.pointer_moved(start + delta);
            input.middle_button(false);
            let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
            assert_eq!(
                frame
                    .actions
                    .iter()
                    .filter_map(|action| ImageViewportAction::from_ui(action, id))
                    .collect::<Vec<_>>(),
                [expected]
            );
            assert!(
                frame
                    .actions
                    .iter()
                    .filter_map(|action| ImageViewportGestureAction::from_ui(action, id))
                    .all(|gesture| matches!(gesture, ImageViewportGestureAction::Hover(_)))
            );
        }
        input.pointer_moved(start);
        input.primary_pressed();
        input.pointer_moved(start + Vec2::new(20., 0.));
        input.primary_released();
        input.secondary_pressed();
        input.pointer_moved(start);
        input.secondary_released();
        let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
        assert!(
            frame
                .actions
                .iter()
                .all(|action| ImageViewportAction::from_ui(action, id).is_none())
        );
        assert!(frame.actions.iter().any(|action| matches!(
            ImageViewportGestureAction::from_ui(action, id),
            Some(ImageViewportGestureAction::End {
                button: PointerButton::Primary,
                ..
            })
        )));
        assert_eq!(runtime.scene().focused_widget(), Some(id));
    }

    #[test]
    fn blender_trackpad_and_wheel_route_once_with_each_modifier() {
        let mut viewport = ImageViewport::new(ExternalImageId::new());
        viewport.set_blender_navigation(true);
        let id = viewport.id();
        let mut runtime = eui::UiRuntime::new(UiScene::new(viewport));
        let mut input = input::UiInputCollector::default();
        let delta = Vec2::new(20., 30.);
        input.pointer_moved(Vec2::new(40., 40.));
        input.touchpad_scroll(delta);
        input.modifiers_input(UiModifiers {
            shift: true,
            ..Default::default()
        });
        input.touchpad_scroll(delta);
        input.modifiers_input(UiModifiers {
            command: true,
            ..Default::default()
        });
        input.touchpad_scroll(delta);
        input.modifiers_input(UiModifiers::default());
        input.scroll(delta);
        let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
        assert!(frame.wheel_consumed);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter_map(|action| ImageViewportAction::from_ui(action, id)
                    .map(ImageViewportAction::intent))
                .collect::<Vec<_>>(),
            [
                ViewportIntent::Orbit(-delta),
                ViewportIntent::Pan(-delta),
                ViewportIntent::Zoom(Vec2::new(0., 30.)),
                ViewportIntent::Zoom(delta)
            ],
        );
        assert_eq!(runtime.scene().focused_widget(), None);
    }

    #[test]
    fn retained_navigation_menu_does_not_invalidate_idle_viewport() {
        let mut viewport = ImageViewport::new(ExternalImageId::new());
        viewport.set_blender_navigation(true);
        let mut scene = UiScene::new(viewport);
        let size = Vec2::new(420., 360.);
        scene.update(size, UiInput::default());
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
    }

    #[test]
    fn blender_focused_view_has_keypad_and_keyboard_menu_navigation() {
        let mut viewport = ImageViewport::new(ExternalImageId::new());
        viewport.set_blender_navigation(true);
        let id = viewport.id();
        let size = Vec2::new(420., 360.);
        let mut runtime = eui::UiRuntime::new(UiScene::new(viewport));
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(Vec2::new(30., 30.));
        input.middle_button(true);
        input.middle_button(false);
        input.key_input(UiInputKey::Home, true, false);
        let frame = runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.0));
        assert!(
            frame
                .actions
                .iter()
                .any(|action| ViewportNavigationAction::from_ui(action, id)
                    == Some(ViewportNavigationAction::FrameAll))
        );
        let frame = runtime.scene_mut().update_with_event(
            size,
            UiInput::default(),
            UiEventKind::Keypad {
                key: eui::UiKeypadKey::Digit(1),
                modifiers: UiModifiers {
                    control: true,
                    ..Default::default()
                },
                repeat: false,
            },
        );
        assert!(
            frame
                .actions
                .iter()
                .any(|action| ViewportNavigationAction::from_ui(action, id)
                    == Some(ViewportNavigationAction::LookFrom(ViewportDirection::Back)))
        );
        input.key_input(UiInputKey::Character("`".into()), true, false);
        input.key_input(UiInputKey::ArrowDown, true, false);
        input.key_input(UiInputKey::Enter, true, false);
        let frame = runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.0));
        assert!(
            frame
                .actions
                .iter()
                .any(|action| ViewportNavigationAction::from_ui(action, id)
                    == Some(ViewportNavigationAction::FrameSelection)),
            "{:?}",
            frame.actions
        );
        assert_eq!(runtime.scene().focused_widget(), Some(id));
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
