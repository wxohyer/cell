//! 垂直线性布局的公开包装类型。

use math::{Rect, Vec2};

use crate::{
    layout::{
        linear::{LinearPanel, Orientation},
        linear_slot::{LinearDistribution, LinearSlot},
        slot::{LayoutError, LayoutSupport, MeasureInput},
    },
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, Widget, WidgetId, WidgetRef},
};

#[cfg(test)]
#[path = "vbox_viewport_tests.rs"]
mod viewport_tests;

/// 沿垂直方向依次排列子节点的容器。
pub struct VBox {
    inner: LinearPanel,
    viewport_culling: bool,
    paint_dirty: bool,
}

impl VBox {
    /// 创建空垂直流式容器，子节点与父侧 Slot 由共享线性内核拥有。
    pub fn new() -> Self {
        Self {
            inner: LinearPanel::new(Orientation::Vertical),
            viewport_culling: false,
            paint_dirty: false,
        }
    }

    /// 跳过当前源坐标裁剪及其 32px 余量外的流式行绘制。
    /// 仅在行绘制不超出该余量时启用；任意溢出保留默认路径。
    /// 布局、Widget 身份、输入与脱离正文的浮层仍保留；控件网格导出绘制全部行。
    pub fn set_viewport_culling(&mut self, enabled: bool) {
        if self.viewport_culling != enabled {
            self.viewport_culling = enabled;
            self.paint_dirty = true;
        }
    }

    /// 包装 typed 控件并交给统一子节点添加入口。
    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        self.inner.push(widget)
    }

    /// 接管动态控件并使线性布局失效。
    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        self.inner.add_child(widget)
    }

    /// 添加子节点，并校验由父容器拥有的流式布局策略。
    pub fn add_child_with_slot(
        &mut self,
        widget: WidgetRef,
        slot: LinearSlot,
    ) -> Result<WidgetId, LayoutError> {
        self.inner.add_child_with_slot(widget, slot)
    }

    /// 先校验父侧 Slot，再替换指定项策略；失败保留已有布局。
    pub fn set_slot(&mut self, id: WidgetId, slot: LinearSlot) -> Result<bool, LayoutError> {
        self.inner.set_slot(id, slot)
    }

    pub fn slot(&self, id: WidgetId) -> Option<&LinearSlot> {
        self.inner.slot(id)
    }

    /// 设置主轴剩余空间的分配位置并使布局失效。
    pub fn set_distribution(&mut self, distribution: LinearDistribution) {
        self.inner.set_distribution(distribution);
    }

    pub fn distribution(&self) -> LinearDistribution {
        self.inner.distribution()
    }

    /// 按共享线性求解器先验证完整计划，再统一排列子节点。
    pub fn arrange_checked(&mut self, rect: Rect) -> Result<(), LayoutError> {
        self.inner.arrange_checked(rect)
    }

    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.inner.last_layout_error()
    }

    pub fn children(&self) -> &[WidgetRef] {
        self.inner.children()
    }

    /// 取得子集合可变借用并使结构/布局失效；高频纯值修改应走 Scene 保留结构入口。
    pub fn children_mut(&mut self) -> &mut [WidgetRef] {
        self.inner.children_mut()
    }

    /// 移出指定控件及其 Slot，成功时使布局失效。
    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        self.inner.remove_child(id)
    }

    /// 调整行顺序，保留每个 Widget 及局部编辑状态。
    /// 顺序必须恰好列出每个当前子节点一次。
    pub fn reorder_children(&mut self, order: &[WidgetId]) -> Result<bool, LayoutError> {
        self.inner.reorder_children(order)
    }

    /// 移出最后一个控件及对应 Slot，成功时请求重新布局。
    pub fn pop(&mut self) -> Option<WidgetRef> {
        self.inner.pop()
    }

    /// 移除全部子控件与父侧策略，变化时请求重新布局。
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    pub fn padding(&self) -> Vec2 {
        self.inner.padding()
    }

    /// 归一化兼容留白，变化时使布局失效。
    pub fn set_padding(&mut self, padding: Vec2) {
        self.inner.set_padding(padding);
    }

    /// 显式四边留白启用 Slot 布局路径。
    pub fn set_padding_insets(&mut self, padding: crate::Insets) -> Result<(), crate::LayoutError> {
        self.inner.set_padding_insets(padding)
    }

    pub fn padding_insets(&self) -> crate::Insets {
        self.inner.padding_insets()
    }

    pub fn spacing(&self) -> f32 {
        self.inner.spacing()
    }

    /// 验证有限非负主轴间距后设置，非法值保留此前间距。
    pub fn set_gap(&mut self, gap: f32) -> Result<(), crate::LayoutError> {
        if !gap.is_finite() || gap < 0.0 {
            return Err(crate::LayoutError::new(
                "gap",
                "must be finite and nonnegative",
            ));
        }
        self.inner.set_spacing(gap);
        Ok(())
    }

    /// 兼容入口归一化主轴间距，变化时请求重新布局。
    pub fn set_spacing(&mut self, spacing: f32) {
        self.inner.set_spacing(spacing);
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.inner.child_mut(id)
    }
}

impl Default for VBox {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for VBox {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.inner.preferred_size()
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.inner.measure(constraints)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.inner.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.inner.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.inner
            .render_with_viewport_culling(renderer, self.viewport_culling);
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.inner.own_dirty() {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else if self.paint_dirty {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.paint_dirty = false;
        self.inner.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in self.inner.children() {
            visitor(child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in self.inner.children_mut_untracked() {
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

impl crate::widgets::widget::BoundedSemanticsWidget for VBox {

    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<crate::WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(crate::WidgetSemantics::default())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.inner.children().len())
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.inner.children().get(index).map(|child| child.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if let Some(child) = self.inner.children_mut_untracked().get_mut(index) {
            Some(child.as_mut())
        } else {
            None
        }
    }
}

impl crate::widgets::widget::WidgetSurface for VBox {

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.inner.measure_with(input)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.inner.arrange_in_slot(rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Label, TextInput, UiScene, WidgetInvalidation};

    #[test]
    fn scene_style_mutable_traversal_does_not_invalidate_layout() {
        let mut box_layout = VBox::new();
        box_layout.push(Label::new("child"));
        box_layout.layout(Vec2::ZERO, Vec2::new(200.0, 80.0));
        box_layout.mark_clean();

        box_layout.visit_children_mut(&mut |_child| {});

        assert_eq!(box_layout.invalidation(), WidgetInvalidation::Clean);
    }

    #[test]
    fn keyed_row_reorder_preserves_focused_text_editor_and_rejects_bad_order() {
        let mut root = VBox::new();
        let first = root.push(Label::new("first"));
        let mut input = TextInput::new();
        input.set_text("hello");
        input.set_cursor(2);
        let editor = root.push(input);
        let last = root.push(Label::new("last"));
        let root_id = root.id();
        let mut scene = UiScene::new(root);
        let size = Vec2::new(300., 200.);
        scene.update(size, Default::default());
        scene.request_focus(editor);
        scene.update(size, Default::default());
        assert_eq!(scene.focused_widget(), Some(editor));
        scene.with_widget_mut(root_id, |widget| {
            let root = widget.as_any_mut().downcast_mut::<VBox>().unwrap();
            assert!(root.reorder_children(&[editor, first, last]).unwrap());
            assert!(root.reorder_children(&[editor, editor, last]).is_err());
            assert_eq!(
                root.children()
                    .iter()
                    .map(|child| child.id())
                    .collect::<Vec<_>>(),
                [editor, first, last]
            );
        });
        scene.update(size, Default::default());
        assert_eq!(scene.focused_widget(), Some(editor));
        assert_eq!(
            scene.with_widget(editor, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .unwrap()
                    .cursor()
            }),
            Some(2)
        );
        assert!(scene.duplicate_widget_ids().next().is_none());
    }
}
