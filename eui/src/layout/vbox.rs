//! 垂直线性布局的公开包装类型。

use math::{Rect, Vec2};

use crate::{
    layout::linear::{LinearPanel, Orientation},
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, Widget, WidgetId, WidgetRef},
};

/// 沿垂直方向依次排列子节点的容器。
pub struct VBox {
    inner: LinearPanel,
}

impl VBox {
    pub fn new() -> Self {
        Self {
            inner: LinearPanel::new(Orientation::Vertical),
        }
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        self.inner.push(widget)
    }

    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        self.inner.add_child(widget)
    }

    pub fn children(&self) -> &[WidgetRef] {
        self.inner.children()
    }

    pub fn children_mut(&mut self) -> &mut [WidgetRef] {
        self.inner.children_mut()
    }

    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        self.inner.remove_child(id)
    }

    pub fn pop(&mut self) -> Option<WidgetRef> {
        self.inner.pop()
    }

    pub fn clear(&mut self) {
        self.inner.clear();
    }

    pub fn padding(&self) -> Vec2 {
        self.inner.padding()
    }

    pub fn set_padding(&mut self, padding: Vec2) {
        self.inner.set_padding(padding);
    }

    pub fn spacing(&self) -> f32 {
        self.inner.spacing()
    }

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
        self.inner.render(renderer);
    }

    fn is_dirty(&self) -> bool {
        self.inner.is_dirty()
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.inner.own_dirty() {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Label, WidgetInvalidation};

    #[test]
    fn scene_style_mutable_traversal_does_not_invalidate_layout() {
        let mut box_layout = VBox::new();
        box_layout.push(Label::new("child"));
        box_layout.layout(Vec2::ZERO, Vec2::new(200.0, 80.0));
        box_layout.mark_clean();

        box_layout.visit_children_mut(&mut |_child| {});

        assert_eq!(box_layout.invalidation(), WidgetInvalidation::Clean);
    }
}
