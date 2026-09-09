//! Width-constrained toolbar body for the shared floating ViewportTools host.
use eui::{Widget, WidgetId, WidgetRef};
use math::{Rect, Vec2};
pub struct EditorToolbar {
    id: WidgetId,
    body: WidgetRef,
    width: f32,
    dirty: bool,
}
impl EditorToolbar {
    pub fn new(body: WidgetRef) -> Self {
        Self {
            id: WidgetId::new_v4(),
            body,
            width: 640.,
            dirty: true,
        }
    }
    pub fn set_width(&mut self, width: f32) -> bool {
        let width = width.max(0.);
        if (self.width - width).abs() < 0.5 {
            return false;
        }
        self.width = width;
        self.dirty = true;
        true
    }
}
impl Widget for EditorToolbar {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.body.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.body.measure(eui::LayoutConstraints::loose(Vec2::new(
            self.width,
            f32::INFINITY,
        )))
    }
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, bounds: Rect) {
        self.body.arrange_in_slot(bounds);
    }
    fn render(&self, renderer: &mut eui::Renderer) {
        renderer.render_widget(self.body.as_ref());
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.body.is_dirty()
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.body.mark_clean();
    }
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        f(self.body.as_ref());
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(self.body.as_mut());
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.body.apply_theme(theme);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
pub fn button(label: &str, icon: &'static str) -> eui::Button {
    let mut button = eui::Button::new(label).with_icon_ref(eui::IconRef::from_static(icon));
    let style = button.style_mut();
    style.font_size = 11.;
    style.padding = Vec2::new(8., 5.);
    style.min_size = Vec2::new(28., 28.);
    style.border_width = 0.;
    style.shadow = None;
    style.normal.background = math::Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    style.disabled.background = style.normal.background;
    button
}
