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
mod types;

#[cfg(test)]
mod tests;

pub use types::{
    ImageViewportAction, ImageViewportGestureAction, ImageViewportSecondaryPolicy, ViewportGuide,
    ViewportIntent,
};
use types::{ActivationSelection, DragNavigation, Press};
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
use crate::support::finite_point as finite;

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
            crate::viewport::viewport_transform_input::emit_transform_key(event, ctx, self.id());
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

use crate::support::rect_contains;

