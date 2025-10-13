use math::{Rect, Vec2};

use crate::{
    layout::{
        container::ContainerStyle,
        linear::{LinearPanel, Orientation},
    },
    renderer::Renderer,
    widgets::widget::{Widget, WidgetId, WidgetRef},
};

pub struct HBox {
    inner: LinearPanel,
}

impl HBox {
    pub fn new(style: ContainerStyle) -> Self {
        Self {
            inner: LinearPanel::new(Orientation::Horizontal, style),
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

    pub fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        self.inner.children_mut()
    }

    pub fn style(&self) -> &ContainerStyle {
        self.inner.style()
    }

    pub fn style_mut(&mut self) -> &mut ContainerStyle {
        self.inner.style_mut()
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

impl Default for HBox {
    fn default() -> Self {
        Self::new(ContainerStyle::default())
    }
}

impl Widget for HBox {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.inner.preferred_size()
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

    fn mark_clean(&mut self) {
        self.inner.mark_clean();
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
