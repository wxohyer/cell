//! 对单个子节点施加宽高、最小尺寸和最大尺寸约束的容器。

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::{LayoutSupport, MeasureInput, metrics},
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
    /// 创建空尺寸约束包装器，默认由正文测量尺寸加留白决定外框。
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

    /// 安装 typed 正文并返回包装器，沿用同一子节点所有权入口。
    pub fn with_child<W: Widget + 'static>(mut self, widget: W) -> Self {
        self.set_child(Box::new(widget));
        self
    }

    /// 替换唯一正文并使布局失效。
    pub fn set_child(&mut self, widget: WidgetRef) {
        self.child = Some(widget);
        self.dirty = true;
    }

    /// 清除正文并使布局失效。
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

    /// 归一化横纵留白，变化时重新测量正文与外框。
    pub fn set_padding(&mut self, padding: Vec2) {
        let padding = metrics::size(padding);
        if (self.padding.x - padding.x).abs() > f32::EPSILON
            || (self.padding.y - padding.y).abs() > f32::EPSILON
        {
            self.padding = padding;
            self.dirty = true;
        }
    }

    /// 设置可选逻辑宽度；None 恢复由正文测量，变化时使布局失效。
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

    /// 设置可选逻辑高度；None 恢复由正文测量，变化时使布局失效。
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

    /// 归一化可选最小宽度并使变化后的布局失效。
    pub fn set_min_width(&mut self, min_width: Option<f32>) {
        let min_width = metrics::optional_extent(min_width);
        if self.min_width != min_width {
            self.min_width = min_width;
            self.dirty = true;
        }
    }

    /// 归一化可选最小高度并使变化后的布局失效。
    pub fn set_min_height(&mut self, min_height: Option<f32>) {
        let min_height = metrics::optional_extent(min_height);
        if self.min_height != min_height {
            self.min_height = min_height;
            self.dirty = true;
        }
    }

    /// 归一化可选最大宽度并使变化后的布局失效。
    pub fn set_max_width(&mut self, max_width: Option<f32>) {
        let max_width = metrics::optional_extent(max_width);
        if self.max_width != max_width {
            self.max_width = max_width;
            self.dirty = true;
        }
    }

    /// 归一化可选最大高度并使变化后的布局失效。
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

    // 兼容测量与排列都须按包装器实际分配的宽度，
    // 向可换行子节点查询高度。
    fn child_measure_max(&self, mut available: Vec2) -> Vec2 {
        if self.width.is_some() || self.max_width.is_some() {
            available.x = Self::resolve_dimension(
                self.max_width.unwrap_or(available.x),
                self.width,
                self.min_width,
                self.max_width,
                available.x,
            );
        }
        available
    }

    // Slot 限制作用于内容框。与旧解析器不同，它可能要求子节点大于外部分配框；
    // 包装器自身仍遵守父容器给定的最终矩形。
    fn resolve_slot_dimension(
        preferred: f32,
        specified: Option<f32>,
        min: Option<f32>,
        max: Option<f32>,
    ) -> f32 {
        let lower = min.unwrap_or(0.0);
        let upper = max.unwrap_or(f32::INFINITY).max(lower);
        specified.unwrap_or(preferred).max(lower).min(upper)
    }

    fn slot_content_input(&self, input: MeasureInput) -> MeasureInput {
        let available = input.constraints.deflate(self.padding);
        let specified = [self.width, self.height];
        let minimum = [self.min_width, self.min_height];
        let maximum = [self.max_width, self.max_height];
        let mut child_input = MeasureInput::loose(available.max);
        for axis in 0..2 {
            let known =
                input.known_outer_size[axis].map(|size| (size - self.padding[axis] * 2.0).max(0.0));
            let lower = minimum[axis].unwrap_or(0.0);
            let upper = maximum[axis].unwrap_or(f32::INFINITY).max(lower);
            if let Some(size) = specified[axis].or(known) {
                let size = size.clamp(lower, upper);
                child_input.constraints.min[axis] = size;
                child_input.constraints.max[axis] = size;
                child_input.known_outer_size[axis] = Some(size);
            } else {
                child_input.constraints.min[axis] = lower;
                child_input.constraints.max[axis] = available.max[axis].min(upper).max(lower);
            }
        }
        child_input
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
        let child_max = self.child_measure_max(content_constraints.max);
        let child_pref = self
            .child
            .as_ref()
            .filter(|child| child.visibility().participates_in_layout())
            .map(|child| child.measure(LayoutConstraints::loose(child_max)))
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
            .map(|child| child.measure(LayoutConstraints::loose(self.child_measure_max(available))))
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
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for SizeBox {

    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<crate::WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(crate::WidgetSemantics::default())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.child.is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 {
            self.child.as_deref()
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0
            && let Some(child) = &mut self.child
        {
            return Some(child.as_mut());
        }
        None
    }
}

impl crate::widgets::widget::WidgetSurface for SizeBox {

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let child_input = self.slot_content_input(input);
        let preferred = self
            .child
            .as_ref()
            .filter(|child| child.visibility().participates_in_layout())
            .map(|child| child.measure_with(child_input))
            .unwrap_or(Vec2::ZERO);
        let content = Vec2::new(
            Self::resolve_slot_dimension(preferred.x, self.width, self.min_width, self.max_width),
            Self::resolve_slot_dimension(
                preferred.y,
                self.height,
                self.min_height,
                self.max_height,
            ),
        );
        let desired = content + self.padding * 2.0;
        Vec2::new(
            input.known_outer_size[0]
                .unwrap_or(desired.x)
                .max(input.constraints.min.x),
            input.known_outer_size[1]
                .unwrap_or(desired.y)
                .max(input.constraints.min.y),
        )
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        let available = Vec2::new(
            (rect.width() - self.padding.x * 2.0).max(0.0),
            (rect.height() - self.padding.y * 2.0).max(0.0),
        );
        let size = Vec2::new(
            Self::resolve_slot_dimension(available.x, self.width, self.min_width, self.max_width),
            Self::resolve_slot_dimension(
                available.y,
                self.height,
                self.min_height,
                self.max_height,
            ),
        );
        if let Some(child) = self
            .child
            .as_mut()
            .filter(|child| child.visibility().participates_in_layout())
        {
            let origin = rect.min + self.padding;
            child.arrange_in_slot(Rect::from_min_max(origin, origin + size));
        }
        self.dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::WidgetSurface;
    use super::*;
    use crate::Button;

    #[test]
    fn slot_minimum_overflows_content_without_resizing_the_parent_allocated_box() {
        let button = Button::new("OK");
        let button_width = button.preferred_size().x;
        let mut size_box = SizeBox::new().with_child(button);
        size_box.set_min_width(Some(200.0));
        let available = Vec2::new(100.0, 80.0);
        let legacy_size = size_box.measure(LayoutConstraints::loose(available));
        assert_eq!(
            size_box.measure(LayoutConstraints::loose(available)).x,
            100.0
        );
        assert_eq!(
            size_box.measure_with(MeasureInput::loose(available)).x,
            216.0
        );

        let slot = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(110.0, 100.0));
        size_box.arrange_in_slot(slot);
        assert_eq!(size_box.bounds(), slot);
        let child = size_box.child().unwrap();
        assert_eq!(child.bounds().min, slot.min + Vec2::splat(8.0));
        assert_eq!(child.bounds().width(), 200.0);
        assert!(child.bounds().max.x > slot.max.x);

        size_box.layout(slot.min, available);
        let actual_bounds = size_box.bounds();
        let expected_bounds = Rect::from_min_max(slot.min, slot.min + legacy_size);
        assert!(
            (actual_bounds.min.x - expected_bounds.min.x).abs() < 1e-3
                && (actual_bounds.min.y - expected_bounds.min.y).abs() < 1e-3
                && (actual_bounds.max.x - expected_bounds.max.x).abs() < 1e-3
                && (actual_bounds.max.y - expected_bounds.max.y).abs() < 1e-3,
            "expected {expected_bounds:?}, got {actual_bounds:?}"
        );
        assert!(
            (size_box.child().unwrap().bounds().width() - button_width).abs() < 1e-3,
            "expected {button_width}, got {}",
            size_box.child().unwrap().bounds().width()
        );
    }
}
