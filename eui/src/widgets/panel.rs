use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::button::Button;
use super::widget::{Widget, WidgetId, WidgetRef};
use crate::renderer::{Renderer, StrokeStyle};

/// 面板容器：按垂直方向排布子控件，可设置 padding / spacing
pub struct Panel {
    id: WidgetId,
    children: Vec<WidgetRef>,
    style: PanelStyle,
    padding: f32,
    spacing: f32,
    bounds: Rect,
}

impl Panel {
    pub fn new(style: PanelStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            style,
            padding: 12.0,
            spacing: 8.0,
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        id
    }

    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        id
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }

    pub fn child_button_mut(&mut self, id: WidgetId) -> Option<&mut Button> {
        self.child_mut(id)?.as_any_mut().downcast_mut::<Button>()
    }

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<WidgetRef> {
        &mut self.children
    }

    pub fn style(&self) -> &PanelStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut PanelStyle {
        &mut self.style
    }

    pub fn set_padding(&mut self, padding: f32) {
        self.padding = padding;
    }

    pub fn set_spacing(&mut self, spacing: f32) {
        self.spacing = spacing;
    }
}

impl Widget for Panel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.children.is_empty() {
            return Vec2::new(self.padding * 2.0, self.padding * 2.0);
        }

        let mut total_height = self.padding * 2.0;
        let mut max_width: f32 = 0.0;
        for (index, child) in self.children.iter().enumerate() {
            let size = child.preferred_size();
            total_height += size.y;
            if index + 1 < self.children.len() {
                total_height += self.spacing;
            }
            max_width = max_width.max(size.x);
        }

        Vec2::new(max_width + self.padding * 2.0, total_height)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let available_width = (max_size.x - self.padding * 2.0).max(0.0);
        let child_count = self.children.len();
        let mut cursor_y = origin.y + self.padding;
        let mut max_child_width: f32 = 0.0;

        for (index, child) in self.children.iter_mut().enumerate() {
            let preferred = child.preferred_size();
            child.layout(
                Vec2::new(origin.x + self.padding, cursor_y),
                Vec2::new(preferred.x.max(available_width), preferred.y),
            );
            let bounds = child.bounds();
            let width = bounds.max.x - bounds.min.x;
            max_child_width = max_child_width.max(width);
            cursor_y = bounds.max.y;
            if index + 1 < child_count {
                cursor_y += self.spacing;
            }
        }

        let total_width = max_size.x;
        let total_height = max_size.y;

        self.bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + total_width, origin.y + total_height),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(
            self.bounds,
            self.style.background,
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
        );

        for child in &self.children {
            child.render(renderer);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// 面板外观相关参数
#[derive(Clone, Copy, Debug)]
pub struct PanelStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for PanelStyle {
    fn default() -> Self {
        Self {
            background: Some(Color32::from_rgb(32, 32, 36)),
            border_color: Some(Color32::from_rgb(64, 64, 72)),
            border_width: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::button::Button;
    use super::super::text::{Text, TextStyle};
    use super::*;
    use math::Vec2;

    #[test]
    fn panel_preferred_size_empty_and_with_children() {
        let mut panel = Panel::new(PanelStyle::default());
        let empty_pref = panel.preferred_size();
        // when empty, preferred should be padding * 2
        assert!(empty_pref.x > 0.0 && empty_pref.y > 0.0);

        // add a text and a button and verify preferred grows
        panel.push(Text::new("Hi", TextStyle::default()));
        panel.push(Button::new("Launch"));
        let pref = panel.preferred_size();
        assert!(pref.y > empty_pref.y);
        assert!(pref.x >= empty_pref.x);
    }

    #[test]
    fn panel_layout_positions_children() {
        let mut panel = Panel::new(PanelStyle::default());
        let id_text = panel.push(Text::new("One", TextStyle::default()));
        let id_btn = panel.push(Button::new("Two"));

        panel.layout(Vec2::new(0.0, 0.0), Vec2::new(300.0, 200.0));

        // children should have bounds within panel bounds and stacked vertically
        let text_bounds = panel.child_mut(id_text).unwrap().bounds();
        let btn_bounds = panel.child_mut(id_btn).unwrap().bounds();
        assert!(text_bounds.min.y < btn_bounds.min.y);
    }
}
