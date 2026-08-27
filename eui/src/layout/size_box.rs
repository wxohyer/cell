//! 对单个子节点施加宽高、最小尺寸和最大尺寸约束的容器。

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, Widget, WidgetId, WidgetRef},
};

/// 只包含一个子节点、用于施加尺寸约束的容器。
pub struct SizeBox {
    id: WidgetId,
    child: Option<WidgetRef>,
    padding: Vec2,
    width: Option<f32>,
    height: Option<f32>,
    min_width: Option<f32>,
    min_height: Option<f32>,
    max_width: Option<f32>,
    max_height: Option<f32>,
    bounds: Rect,
    dirty: bool,
}

impl SizeBox {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            child: None,
            padding: Vec2::splat(8.0),
            width: None,
            height: None,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn with_child<W: Widget + 'static>(mut self, widget: W) -> Self {
        self.set_child(Box::new(widget));
        self
    }

    pub fn set_child(&mut self, widget: WidgetRef) {
        self.child = Some(widget);
        self.dirty = true;
    }

    pub fn clear_child(&mut self) {
        self.child = None;
        self.dirty = true;
    }

    pub fn child(&self) -> Option<&WidgetRef> {
        self.child.as_ref()
    }

    pub fn child_mut(&mut self) -> Option<&mut WidgetRef> {
        self.child.as_mut()
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        let padding = metrics::size(padding);
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    pub fn set_width(&mut self, width: Option<f32>) {
        let width = metrics::optional_extent(width);
        if self.width != width {
            self.width = width;
            self.dirty = true;
        }
    }

    pub fn width(&self) -> Option<f32> {
        self.width
    }

    pub fn set_height(&mut self, height: Option<f32>) {
        let height = metrics::optional_extent(height);
        if self.height != height {
            self.height = height;
            self.dirty = true;
        }
    }

    pub fn height(&self) -> Option<f32> {
        self.height
    }

    pub fn set_min_width(&mut self, min_width: Option<f32>) {
        let min_width = metrics::optional_extent(min_width);
        if self.min_width != min_width {
            self.min_width = min_width;
            self.dirty = true;
        }
    }

    pub fn set_min_height(&mut self, min_height: Option<f32>) {
        let min_height = metrics::optional_extent(min_height);
        if self.min_height != min_height {
            self.min_height = min_height;
            self.dirty = true;
        }
    }

    pub fn set_max_width(&mut self, max_width: Option<f32>) {
        let max_width = metrics::optional_extent(max_width);
        if self.max_width != max_width {
            self.max_width = max_width;
            self.dirty = true;
        }
    }

    pub fn set_max_height(&mut self, max_height: Option<f32>) {
        let max_height = metrics::optional_extent(max_height);
        if self.max_height != max_height {
            self.max_height = max_height;
            self.dirty = true;
        }
    }

    fn resolve_dimension(
        preferred: f32,
        specified: Option<f32>,
        min: Option<f32>,
        max: Option<f32>,
        available: f32,
    ) -> f32 {
        let lower = min.unwrap_or(0.0).max(0.0);
        let upper = max.unwrap_or(f32::INFINITY).max(lower);
        let available = if available.is_nan() {
            0.0
        } else {
            available.max(0.0)
        };
        let requested = specified.unwrap_or(preferred);
        let requested = if requested.is_finite() {
            requested.max(0.0)
        } else {
            lower
        };
        requested.clamp(lower, upper).min(available)
    }
}

impl Default for SizeBox {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SizeBox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let content_constraints = constraints.deflate(self.padding);
        let child_pref = self
            .child
            .as_ref()
            .filter(|child| child.visibility().participates_in_layout())
            .map(|child| child.measure(LayoutConstraints::loose(content_constraints.max)))
            .unwrap_or(Vec2::ZERO);
        let width = Self::resolve_dimension(
            child_pref.x,
            self.width,
            self.min_width,
            self.max_width,
            content_constraints.max.x,
        );
        let height = Self::resolve_dimension(
            child_pref.y,
            self.height,
            self.min_height,
            self.max_height,
            content_constraints.max.y,
        );
        constraints.constrain(Vec2::new(
            width + self.padding.x * 2.0,
            height + self.padding.y * 2.0,
        ))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let max_size = metrics::size(max_size);
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let available = Vec2::new(
            (max_size.x - self.padding.x * 2.0).max(0.0),
            (max_size.y - self.padding.y * 2.0).max(0.0),
        );
        let child_pref = self
            .child
            .as_ref()
            .filter(|child| child.visibility().participates_in_layout())
            .map(|child| child.measure(LayoutConstraints::loose(available)))
            .unwrap_or(Vec2::ZERO);
        let width = Self::resolve_dimension(
            child_pref.x,
            self.width,
            self.min_width,
            self.max_width,
            available.x,
        );
        let height = Self::resolve_dimension(
            child_pref.y,
            self.height,
            self.min_height,
            self.max_height,
            available.y,
        );
        let size = Vec2::new(width + self.padding.x * 2.0, height + self.padding.y * 2.0);
        let final_width = size.x.min(max_size.x);
        let final_height = size.y.min(max_size.y);
        self.bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + final_width, origin.y + final_height),
        );
        if let Some(child) = self
            .child
            .as_mut()
            .filter(|child| child.visibility().participates_in_layout())
        {
            child.arrange(Rect::from_min_max(
                content_origin,
                content_origin + Vec2::new(width, height),
            ));
        }
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(child) = self
            .child
            .as_ref()
            .filter(|child| child.visibility().is_visible())
        {
            renderer.render_widget(child.as_ref());
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.child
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
        if let Some(child) = &mut self.child {
            child.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(child) = &self.child {
            visitor(child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = &mut self.child {
            visitor(child.as_mut());
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
