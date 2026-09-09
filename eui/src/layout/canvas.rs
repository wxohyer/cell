//! 可平移、可缩放的二维画布容器，适合编辑器工作区和大尺寸设计稿。

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::layout::{LayoutSupport, MeasureInput};
use crate::renderer::Renderer;
use crate::widgets::widget::{
    EventContext, LayoutConstraints, PointerEvent, PointerEventKind, UiEvent, UiEventKind,
    UiEventPhase, Widget, WidgetId, WidgetRef,
};

/// Encapsulates the current view configuration applied by a [`Canvas`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasTransform {
    /// Viewport rectangle in screen space where the canvas content is visible.
    pub viewport: Rect,
    /// Top-left corner of the visible region expressed in content space.
    pub view_origin: Vec2,
    /// Scale factor from content space to screen space.
    pub zoom: f32,
}

impl CanvasTransform {
    fn safe_zoom(&self) -> f32 {
        if self.zoom <= f32::EPSILON {
            1.0
        } else {
            self.zoom
        }
    }

    /// 将画布坐标转换为屏幕逻辑像素坐标。
    pub fn canvas_to_screen(&self, point: Vec2) -> Vec2 {
        let zoom = self.safe_zoom();
        Vec2::new(
            self.viewport.min.x + (point.x - self.view_origin.x) * zoom,
            self.viewport.min.y + (point.y - self.view_origin.y) * zoom,
        )
    }

    /// 将屏幕坐标转换回画布坐标，用于以指针位置为中心缩放。
    pub fn screen_to_canvas(&self, point: Vec2) -> Vec2 {
        let zoom = self.safe_zoom();
        Vec2::new(
            (point.x - self.viewport.min.x) / zoom + self.view_origin.x,
            (point.y - self.viewport.min.y) / zoom + self.view_origin.y,
        )
    }

    /// Rectangle describing the currently visible region in content space.
    pub fn visible_canvas_rect(&self) -> Rect {
        let zoom = self.safe_zoom();
        let size = self.viewport.size() / zoom;
        Rect::from_min_max(self.view_origin, self.view_origin + size)
    }
}

/// 面向大型二维工作区的可滚动、可缩放容器。
///
/// Canvas 维护虚拟内容尺寸，并在布局和绘制子控件时应用平移加缩放变换；
/// 调用方可以使用 setter 修改视图，也可以拖动画布空白区域完成平移。
pub struct Canvas {
    id: WidgetId,
    content: Option<WidgetRef>,
    bounds: Rect,
    viewport: Rect,
    content_rect: Rect,
    explicit_content_size: Option<Vec2>,
    auto_content_size: Vec2,
    view_origin: Vec2,
    zoom: f32,
    min_zoom: f32,
    max_zoom: f32,
    padding: Vec2,
    dirty: bool,
    in_layout: bool,
    slot_layout: bool,
    panning: bool,
    last_pointer_position: Vec2,
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas {
    /// Construct an empty canvas with default configuration.
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            content: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            explicit_content_size: None,
            auto_content_size: Vec2::ZERO,
            view_origin: Vec2::ZERO,
            zoom: 1.0,
            min_zoom: 0.25,
            max_zoom: 4.0,
            padding: Vec2::splat(12.0),
            dirty: true,
            in_layout: false,
            slot_layout: false,
            panning: false,
            last_pointer_position: Vec2::ZERO,
        }
    }

    /// Construct a canvas with an initial child widget.
    pub fn with_content(content: WidgetRef) -> Self {
        let mut canvas = Self::new();
        canvas.content = Some(content);
        canvas
    }

    /// Unique identifier for the widget.
    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// Immutable access to the wrapped content widget, if any.
    pub fn content(&self) -> Option<&WidgetRef> {
        self.content.as_ref()
    }

    /// Mutable access to the wrapped content widget, if any.
    pub fn content_mut(&mut self) -> Option<&mut WidgetRef> {
        self.content.as_mut()
    }

    /// Replace the content widget.
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = Some(content);
        self.dirty = true;
        self.relayout_if_possible();
    }

    /// Remove the content widget.
    pub fn clear_content(&mut self) {
        if self.content.take().is_some() {
            self.dirty = true;
            self.relayout_if_possible();
        }
    }

    /// Current padding applied between the outer bounds and the viewport.
    pub fn padding(&self) -> Vec2 {
        self.padding
    }

    /// Configure the canvas padding. Values are clamped to be non-negative.
    pub fn set_padding(&mut self, padding: Vec2) {
        let clamped = Vec2::new(padding.x.max(0.0), padding.y.max(0.0));
        if (self.padding.x - clamped.x).abs() > f32::EPSILON
            || (self.padding.y - clamped.y).abs() > f32::EPSILON
        {
            self.padding = clamped;
            self.dirty = true;
            self.relayout_if_possible();
        }
    }

    /// Virtual size of the content in canvas space.
    pub fn content_size(&self) -> Vec2 {
        self.explicit_content_size.unwrap_or(self.auto_content_size)
    }

    /// Update the virtual content size.
    pub fn set_content_size(&mut self, size: Vec2) {
        let normalized = Vec2::new(size.x.max(0.0), size.y.max(0.0));
        let changed = match self.explicit_content_size {
            Some(current) => (current - normalized).length_squared() > f32::EPSILON,
            None => true,
        };
        if changed {
            self.explicit_content_size = Some(normalized);
            self.dirty = true;
            self.clamp_view_origin_in_place();
            self.relayout_if_possible();
        }
    }

    /// Remove any manual content size override, allowing the child widget to define its bounds.
    pub fn clear_content_size_override(&mut self) {
        if self.explicit_content_size.take().is_some() {
            self.dirty = true;
            self.clamp_view_origin_in_place();
            self.relayout_if_possible();
        }
    }

    /// Current view origin in content space.
    pub fn view_origin(&self) -> Vec2 {
        self.view_origin
    }

    /// Update the view origin, clamping it to the valid range.
    pub fn set_view_origin(&mut self, origin: Vec2) {
        let clamped = self.clamp_view_origin(origin);
        if (self.view_origin.x - clamped.x).abs() > f32::EPSILON
            || (self.view_origin.y - clamped.y).abs() > f32::EPSILON
        {
            self.view_origin = clamped;
            self.dirty = true;
            self.relayout_if_possible();
        }
    }

    /// Current zoom factor.
    pub fn view_zoom(&self) -> f32 {
        self.zoom
    }

    /// Update the zoom factor, clamping to the configured limits.
    pub fn set_view_zoom(&mut self, zoom: f32) {
        let clamped = zoom.clamp(self.min_zoom, self.max_zoom);
        if (self.zoom - clamped).abs() > f32::EPSILON {
            self.zoom = clamped;
            self.dirty = true;
            self.clamp_view_origin_in_place();
            self.relayout_if_possible();
        }
    }

    /// Retrieve the configured zoom limits (min, max).
    pub fn zoom_limits(&self) -> (f32, f32) {
        (self.min_zoom, self.max_zoom)
    }

    /// Configure zoom limits. Values are normalized to ensure `min > 0` and `max >= min`.
    pub fn set_zoom_limits(&mut self, min_zoom: f32, max_zoom: f32) {
        let normalized_min = min_zoom.max(0.01);
        let normalized_max = max_zoom.max(normalized_min);
        if (self.min_zoom - normalized_min).abs() > f32::EPSILON
            || (self.max_zoom - normalized_max).abs() > f32::EPSILON
        {
            self.min_zoom = normalized_min;
            self.max_zoom = normalized_max;
            self.set_view_zoom(self.zoom);
        }
    }

    /// Rectangle describing the content bounds after the view transform has been applied.
    pub fn content_rect(&self) -> Rect {
        self.content_rect
    }

    /// Visible viewport rectangle in screen space.
    pub fn viewport_rect(&self) -> Rect {
        self.viewport
    }

    /// Access the current view transform.
    pub fn view_transform(&self) -> CanvasTransform {
        CanvasTransform {
            viewport: self.viewport,
            view_origin: self.view_origin,
            zoom: self.zoom.max(self.min_zoom.min(self.max_zoom)),
        }
    }

    fn current_zoom(&self) -> f32 {
        if self.zoom <= f32::EPSILON {
            1.0
        } else {
            self.zoom
        }
    }

    fn viewport_canvas_size(&self) -> Vec2 {
        let zoom = self.current_zoom();
        if zoom <= f32::EPSILON {
            Vec2::ZERO
        } else {
            self.viewport.size() / zoom
        }
    }

    fn effective_content_size(&self) -> Vec2 {
        let viewport = self.viewport_canvas_size();
        let content = self.content_size();
        Vec2::new(content.x.max(viewport.x), content.y.max(viewport.y))
    }

    fn clamp_view_origin(&self, origin: Vec2) -> Vec2 {
        let viewport = self.viewport_canvas_size();
        let content = self.effective_content_size();
        let max_origin = Vec2::new(
            (content.x - viewport.x).max(0.0),
            (content.y - viewport.y).max(0.0),
        );
        Vec2::new(
            origin.x.clamp(0.0, max_origin.x),
            origin.y.clamp(0.0, max_origin.y),
        )
    }

    fn clamp_view_origin_in_place(&mut self) {
        let clamped = self.clamp_view_origin(self.view_origin);
        if (self.view_origin.x - clamped.x).abs() > f32::EPSILON
            || (self.view_origin.y - clamped.y).abs() > f32::EPSILON
        {
            self.view_origin = clamped;
            self.dirty = true;
        }
    }

    fn relayout_if_possible(&mut self) {
        if self.in_layout {
            return;
        }
        let size = self.bounds.size();
        if size.x > 0.0 && size.y > 0.0 {
            if self.slot_layout {
                self.arrange_in_slot(self.bounds);
            } else {
                self.layout(self.bounds.min, size);
            }
        }
    }

    fn content_measure_input(&self) -> MeasureInput {
        // The virtual document has its own coordinate space. A definite viewport
        // does not turn an unconstrained virtual content axis into a percentage basis.
        self.explicit_content_size.map_or_else(
            || MeasureInput::loose(Vec2::splat(f32::INFINITY)),
            MeasureInput::tight,
        )
    }

    fn layout_rect(&mut self, new_bounds: Rect, slot: bool) {
        self.slot_layout = slot;
        self.in_layout = true;

        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let viewport_min = Vec2::new(
            self.bounds.min.x + self.padding.x,
            self.bounds.min.y + self.padding.y,
        );
        let viewport_max = Vec2::new(
            self.bounds.max.x - self.padding.x,
            self.bounds.max.y - self.padding.y,
        );
        let viewport_width = (viewport_max.x - viewport_min.x).max(0.0);
        let viewport_height = (viewport_max.y - viewport_min.y).max(0.0);
        let viewport = Rect::from_min_max(
            viewport_min,
            Vec2::new(
                viewport_min.x + viewport_width,
                viewport_min.y + viewport_height,
            ),
        );
        if self.viewport.min != viewport.min || self.viewport.max != viewport.max {
            self.viewport = viewport;
            self.dirty = true;
        }

        let child_preferred = self
            .content
            .as_ref()
            .map(|child| {
                if slot {
                    child.measure_with(self.content_measure_input())
                } else {
                    child.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
                }
            })
            .unwrap_or(Vec2::ZERO);
        let normalized_preferred =
            Vec2::new(child_preferred.x.max(0.0), child_preferred.y.max(0.0));
        if (self.auto_content_size - normalized_preferred).length_squared() > f32::EPSILON {
            self.auto_content_size = normalized_preferred;
            self.dirty = true;
        }

        self.clamp_view_origin_in_place();

        let effective_content = self.effective_content_size();
        let zoom = self.current_zoom();
        let scaled_size = effective_content * zoom;
        let content_origin = Vec2::new(
            self.viewport.min.x - self.view_origin.x * zoom,
            self.viewport.min.y - self.view_origin.y * zoom,
        );

        if let Some(content) = &mut self.content {
            let assigned = Rect::from_min_max(content_origin, content_origin + scaled_size);
            if slot {
                content.arrange_in_slot(assigned);
            } else {
                content.arrange(assigned);
            }
            let bounds = content.bounds();
            self.content_rect = bounds;
            let natural_size = bounds.size() / zoom.max(f32::EPSILON);
            if !slot && (self.auto_content_size - natural_size).length_squared() > f32::EPSILON {
                self.auto_content_size =
                    Vec2::new(natural_size.x.max(0.0), natural_size.y.max(0.0));
                self.dirty = true;
                if self.explicit_content_size.is_none() {
                    self.clamp_view_origin_in_place();
                }
            }
        } else {
            let rect = Rect::from_min_max(
                content_origin,
                Vec2::new(
                    content_origin.x + scaled_size.x,
                    content_origin.y + scaled_size.y,
                ),
            );
            self.content_rect = rect;
            if !slot && self.explicit_content_size.is_none() {
                let natural = scaled_size / zoom.max(f32::EPSILON);
                if (self.auto_content_size - natural).length_squared() > f32::EPSILON {
                    self.auto_content_size = Vec2::new(natural.x.max(0.0), natural.y.max(0.0));
                    self.dirty = true;
                    self.clamp_view_origin_in_place();
                }
            }
        }

        self.in_layout = false;
    }

    fn handle_pointer_event(&mut self, pointer: PointerEvent) -> bool {
        match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Leave => {}
            PointerEventKind::Down => {
                if pointer.pressed {
                    self.panning = true;
                    self.last_pointer_position = pointer.position;
                    return true;
                }
            }
            PointerEventKind::Move => {
                if self.panning && pointer.pressed {
                    let delta = pointer.position - self.last_pointer_position;
                    self.last_pointer_position = pointer.position;
                    if delta.length_squared() > 0.0 {
                        let origin = self.view_origin - delta / self.current_zoom();
                        self.set_view_origin(origin);
                        return true;
                    }
                } else {
                    let changed = self.panning;
                    self.panning = false;
                    return changed;
                }
            }
            PointerEventKind::Up => {
                let changed = self.panning;
                self.panning = false;
                return changed;
            }
            PointerEventKind::Cancel => {
                let changed = self.panning;
                self.panning = false;
                return changed;
            }
        }
        false
    }
}

impl Widget for Canvas {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let child_preferred = self
            .content
            .as_ref()
            .map(|child| child.preferred_size())
            .unwrap_or(Vec2::new(320.0, 240.0));
        let explicit = self.explicit_content_size.unwrap_or(child_preferred);
        let width = if explicit.x > 0.0 {
            explicit.x * self.zoom
        } else {
            child_preferred.x
        };
        let height = if explicit.y > 0.0 {
            explicit.y * self.zoom
        } else {
            child_preferred.y
        };
        Vec2::new(width + self.padding.x * 2.0, height + self.padding.y * 2.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_rect(Rect::from_min_max(origin, origin + max_size), false);
    }

    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let intrinsic = self
            .content
            .as_ref()
            .map_or(Vec2::new(320.0, 240.0), |child| {
                child.measure_with(self.content_measure_input())
            });
        let content = self.explicit_content_size.unwrap_or(intrinsic);
        let desired = content * self.current_zoom() + self.padding * 2.0;
        input.constraints.constrain(Vec2::new(
            input.known_outer_size[0].unwrap_or(desired.x),
            input.known_outer_size[1].unwrap_or(desired.y),
        ))
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout_rect(rect, true);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(content) = &self.content {
            let viewport = self.viewport;
            let width = viewport.width();
            let height = viewport.height();
            if width > 0.0 && height > 0.0 {
                renderer.push_clip(viewport);
                renderer.render_widget(content.as_ref());
                renderer.pop_clip();
            } else {
                renderer.render_widget(content.as_ref());
            }
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.content
            .as_ref()
            .map(|child| child.is_dirty())
            .unwrap_or(false)
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        if let Some(content) = &mut self.content {
            content.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = &self.content {
            visitor(child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = &mut self.content {
            visitor(child.as_mut());
        }
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.viewport_rect())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        if !rect_contains(self.viewport, pointer.position) && !self.panning {
            return;
        }
        if self.handle_pointer_event(*pointer) {
            match pointer.kind {
                PointerEventKind::Enter | PointerEventKind::Leave => ctx.request_paint(),
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Move => ctx.request_layout(),
                PointerEventKind::Up => ctx.release_pointer(),
                PointerEventKind::Cancel => {
                    ctx.release_pointer();
                    ctx.request_paint();
                }
            }
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_canvas_uses_virtual_content_extent_and_keeps_slot_path_after_zoom_changes() {
        use crate::Button;
        use crate::layout::{AnchorPanel, AnchorSlot, ItemLayout, LayoutLength, LayoutSize};

        let mut content = AnchorPanel::new();
        content
            .push(
                Button::new("Half of virtual content"),
                AnchorSlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Percent(0.5),
                            height: LayoutLength::Pixels(24.0),
                        },
                        ..ItemLayout::default()
                    },
                    ..AnchorSlot::default()
                },
            )
            .unwrap();
        let mut canvas = Canvas::with_content(Box::new(content));
        canvas.set_padding(Vec2::ZERO);
        canvas.set_content_size(Vec2::new(1000.0, 800.0));
        let slot = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(410.0, 320.0));
        canvas.arrange_in_slot(slot);
        let child_width = |canvas: &Canvas| {
            canvas
                .content()
                .unwrap()
                .as_any()
                .downcast_ref::<AnchorPanel>()
                .unwrap()
                .children()
                .next()
                .unwrap()
                .bounds()
                .width()
        };
        assert_eq!(canvas.bounds(), slot);
        assert_eq!(child_width(&canvas), 500.0);
        canvas.set_view_zoom(2.0);
        assert_eq!(canvas.bounds(), slot);
        assert_eq!(canvas.content_size(), Vec2::new(1000.0, 800.0));
        assert_eq!(child_width(&canvas), 1000.0);
        canvas.set_view_origin(Vec2::new(100.0, 50.0));
        assert_eq!(child_width(&canvas), 1000.0);
        assert_eq!(canvas.viewport_rect(), slot);
        assert_eq!(
            canvas.content_rect().min,
            slot.min - Vec2::new(200.0, 100.0)
        );
    }

    struct TestWidget {
        id: WidgetId,
        bounds: Rect,
        preferred: Vec2,
        dirty: bool,
    }

    impl TestWidget {
        fn new(preferred: Vec2) -> Self {
            Self {
                id: Uuid::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                preferred,
                dirty: true,
            }
        }
    }

    impl Widget for TestWidget {
        fn id(&self) -> WidgetId {
            self.id
        }

        fn preferred_size(&self) -> Vec2 {
            self.preferred
        }

        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + max_size);
        }

        fn bounds(&self) -> Rect {
            self.bounds
        }

        fn render(&self, _renderer: &mut Renderer) {}

        fn is_dirty(&self) -> bool {
            self.dirty
        }

        fn mark_clean(&mut self) {
            self.dirty = false;
        }

        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    #[test]
    fn layout_clamps_view_origin() {
        let child = Box::new(TestWidget::new(Vec2::new(800.0, 600.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.set_content_size(Vec2::new(1000.0, 800.0));
        let requested = Vec2::new(900.0, 400.0);
        canvas.set_view_origin(requested);
        canvas.layout(Vec2::ZERO, Vec2::new(400.0, 300.0));
        let viewport = canvas.viewport_rect();
        let expected_max = Vec2::new(
            (canvas.content_size().x - viewport.width() / canvas.view_zoom()).max(0.0),
            (canvas.content_size().y - viewport.height() / canvas.view_zoom()).max(0.0),
        );
        let origin = canvas.view_origin();
        let expected_origin = Vec2::new(
            requested.x.clamp(0.0, expected_max.x),
            requested.y.clamp(0.0, expected_max.y),
        );
        let diff_x = (origin.x - expected_origin.x).abs();
        let diff_y = (origin.y - expected_origin.y).abs();
        assert!(diff_x < 1.0e-3, "diff_x={diff_x}");
        assert!(diff_y < 1.0e-3, "diff_y={diff_y}");
    }

    #[test]
    fn pan_updates_view_origin() {
        let child = Box::new(TestWidget::new(Vec2::new(1200.0, 900.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.set_content_size(Vec2::new(1600.0, 1200.0));
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        let down = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: Default::default(),
                position: Vec2::new(100.0, 100.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let path = [canvas.id()];
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &down);

        let move_event = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Move,
                button: Default::default(),
                position: Vec2::new(80.0, 120.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &move_event);

        assert!((canvas.view_origin().x - 20.0).abs() < 1.0e-3);
        assert!((canvas.view_origin().y - 0.0).abs() < 1.0e-3);
    }

    #[test]
    fn pointer_cancel_ends_an_active_pan() {
        let child = Box::new(TestWidget::new(Vec2::new(1200.0, 900.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        let canvas_id = canvas.id();
        let path = [canvas_id];
        let down = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: Default::default(),
                position: Vec2::new(100.0, 100.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas_id,
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas_id, canvas_id, &path);
        canvas.handle_event(&mut ctx, &down);
        assert!(canvas.panning);

        let cancel = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Cancel,
                button: Default::default(),
                position: Vec2::new(900.0, 900.0),
                pressed: false,
                modifiers: Default::default(),
            }),
            target: canvas_id,
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas_id, canvas_id, &path);
        canvas.handle_event(&mut ctx, &cancel);

        assert!(!canvas.panning);
    }

    #[test]
    fn auto_content_size_allows_panning() {
        let child = Box::new(TestWidget::new(Vec2::new(1200.0, 900.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));

        let size = canvas.content_size();
        assert!((size.x - 1200.0).abs() < 1.0e-3);
        assert!((size.y - 900.0).abs() < 1.0e-3);

        let path = [canvas.id()];
        let down = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: Default::default(),
                position: Vec2::new(150.0, 150.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &down);

        let move_event = UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Move,
                button: Default::default(),
                position: Vec2::new(100.0, 150.0),
                pressed: true,
                modifiers: Default::default(),
            }),
            target: canvas.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, canvas.id(), canvas.id(), &path);
        canvas.handle_event(&mut ctx, &move_event);

        assert!(canvas.view_origin().x > 0.0);
    }

    #[test]
    fn clearing_content_size_override_reverts_to_child_bounds() {
        let child = Box::new(TestWidget::new(Vec2::new(640.0, 480.0)));
        let mut canvas = Canvas::with_content(child);
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        canvas.set_content_size(Vec2::new(1024.0, 768.0));
        canvas.layout(Vec2::ZERO, Vec2::new(600.0, 400.0));
        let overridden = canvas.content_size();
        assert!((overridden.x - 1024.0).abs() < 1.0e-3);
        assert!((overridden.y - 768.0).abs() < 1.0e-3);

        canvas.clear_content_size_override();
        let natural = canvas.content_size();
        assert!((natural.x - 640.0).abs() < 1.0e-3);
        assert!((natural.y - 480.0).abs() < 1.0e-3);
    }

    #[test]
    fn transform_conversions_are_consistent() {
        let mut canvas = Canvas::new();
        canvas.layout(Vec2::ZERO, Vec2::new(400.0, 300.0));
        canvas.set_view_origin(Vec2::new(50.0, 20.0));
        canvas.set_view_zoom(2.0);
        let transform = canvas.view_transform();
        let canvas_point = Vec2::new(75.0, 60.0);
        let screen = transform.canvas_to_screen(canvas_point);
        let roundtrip = transform.screen_to_canvas(screen);
        assert!((roundtrip.x - canvas_point.x).abs() < 1.0e-3);
        assert!((roundtrip.y - canvas_point.y).abs() < 1.0e-3);
    }
}
