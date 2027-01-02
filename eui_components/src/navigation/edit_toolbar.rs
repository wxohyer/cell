//! Width-constrained application-neutral toolbar body for floating editor tools.
use eui::WidgetSurface;
use eui::{Widget, WidgetId, WidgetRef};
use math::{Rect, Vec2};
pub struct EditToolbar {
    id: WidgetId,
    body: WidgetRef,
    width: f32,
    dirty: bool,
}
impl EditToolbar {
    pub fn new(body: WidgetRef) -> Self {
        Self {
            id: WidgetId::new_v4(),
            body,
            width: 640.,
            dirty: true,
        }
    }
    /// Current width constraint used to pack the toolbar body.
    pub fn width(&self) -> f32 {
        self.width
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
impl Widget for EditToolbar {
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
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut eui::Renderer) {
        renderer.render_widget(self.body.as_ref());
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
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
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for EditToolbar {
    fn arrange_in_slot(&mut self, bounds: Rect) {
        self.body.arrange_in_slot(bounds);
    }
}

/// The compact icon button used by floating editor toolbars.
pub fn edit_toolbar_button(label: &str, icon: &'static str) -> eui::Button {
    edit_toolbar_button_with_icon_ref(label, eui::IconRef::from_static(icon))
}

/// The same compact button style with an already parsed declarative icon.
pub fn edit_toolbar_button_with_icon_ref(label: &str, icon: eui::IconRef) -> eui::Button {
    let mut button = eui::Button::new(label).with_icon_ref(icon);
    button.set_theme_style(|theme, style| {
        style.font_size = 11.;
        style.padding = Vec2::new(8., 5.);
        style.min_size = Vec2::new(28., 28.);
        style.border_width = 0.;
        style.shadow = None;
        style.normal.background = math::Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        style.disabled.background = style.normal.background;
        style.hover.background = theme.palette.elevated;
        style.pressed.background = theme.palette.selection_surface();
    });
    button
}

#[test]
fn toolbar_button_keeps_compact_layout_and_follows_theme() {
    let mut button = edit_toolbar_button("适应场景", "cell/editor/axis");
    for theme in [eui::Theme::light(), eui::Theme::dark()] {
        theme.apply_to_subtree(&mut button);
        let style = button.style();
        assert_eq!(style.normal.text_color, theme.palette.text);
        assert_eq!(style.disabled.text_color, theme.palette.muted);
        assert_eq!(style.normal.background.a(), 0);
        assert_eq!(style.min_size, Vec2::splat(28.));
    }
}
