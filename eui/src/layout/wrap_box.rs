//! 自动换行布局：主轴空间不足时将子节点放到下一行或下一列。

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    layout::metrics,
    renderer::Renderer,
    widgets::widget::{LayoutConstraints, LayoutParticipation, Widget, WidgetId, WidgetRef},
};

/// 根据可用空间自动换行的容器。
pub struct WrapBox {
    id: WidgetId,
    children: Vec<WidgetRef>,
    padding: Vec2,
    spacing: Vec2,
    bounds: Rect,
    dirty: bool,
}

impl WrapBox {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            children: Vec::new(),
            padding: Vec2::splat(12.0),
            spacing: Vec2::new(8.0, 8.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn push<W: Widget + 'static>(&mut self, widget: W) -> WidgetId {
        let id = widget.id();
        self.children.push(Box::new(widget));
        self.dirty = true;
        id
    }

    pub fn add_child(&mut self, widget: WidgetRef) -> WidgetId {
        let id = widget.id();
        self.children.push(widget);
        self.dirty = true;
        id
    }

    pub fn children(&self) -> &[WidgetRef] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut [WidgetRef] {
        self.dirty = true;
        &mut self.children
    }

    /// Removes and returns the last child, invalidating layout when one existed.
    pub fn pop(&mut self) -> Option<WidgetRef> {
        let child = self.children.pop();
        if child.is_some() {
            self.dirty = true;
        }
        child
    }

    /// Removes every child and invalidates layout when the collection changed.
    pub fn clear(&mut self) {
        if !self.children.is_empty() {
            self.children.clear();
            self.dirty = true;
        }
    }

    pub fn remove_child(&mut self, id: WidgetId) -> Option<WidgetRef> {
        let index = self.children.iter().position(|child| child.id() == id)?;
        self.dirty = true;
        Some(self.children.remove(index))
    }

    pub fn padding(&self) -> Vec2 {
        self.padding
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

    pub fn spacing(&self) -> Vec2 {
        self.spacing
    }

    pub fn set_spacing(&mut self, spacing: Vec2) {
        let spacing = metrics::size(spacing);
        if (self.spacing.x - spacing.x).abs() > f32::EPSILON
            || (self.spacing.y - spacing.y).abs() > f32::EPSILON
        {
            self.spacing = spacing;
            self.dirty = true;
        }
    }

    pub fn child_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        self.dirty = true;
        self.children
            .iter_mut()
            .find(|child| child.id() == id)
            .map(|child| child.as_mut())
    }
}

impl Default for WrapBox {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for WrapBox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if self.children.is_empty() {
            return constraints.constrain(Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0));
        }

        let content = constraints.deflate(self.padding);
        let line_limit = content.max.x;
        let mut line_width = 0.0_f32;
        let mut line_height = 0.0_f32;
        let mut used_width = 0.0_f32;
        let mut used_height = 0.0_f32;
        let mut lines = 0_usize;

        for child in &self.children {
            if !child.visibility().participates_in_layout()
                || child.layout_participation() == LayoutParticipation::Overlay
            {
                continue;
            }
            let pref = child.measure(LayoutConstraints::loose(content.max));
            let required = if line_width > 0.0 {
                line_width + self.spacing.x + pref.x
            } else {
                pref.x
            };
            if line_width > 0.0 && required > line_limit {
                used_width = used_width.max(line_width);
                used_height += line_height;
                lines += 1;
                line_width = pref.x.min(line_limit);
                line_height = pref.y;
            } else {
                line_width = required.min(line_limit);
                line_height = line_height.max(pref.y);
            }
        }
        if lines == 0 && line_width == 0.0 && line_height == 0.0 {
            return constraints.constrain(Vec2::new(self.padding.x * 2.0, self.padding.y * 2.0));
        }
        used_width = used_width.max(line_width);
        used_height += line_height;
        lines += 1;
        used_height += self.spacing.y * lines.saturating_sub(1) as f32;

        constraints.constrain(Vec2::new(
            used_width + self.padding.x * 2.0,
            used_height + self.padding.y * 2.0,
        ))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let max_size = metrics::size(max_size);
        let content_origin = Vec2::new(origin.x + self.padding.x, origin.y + self.padding.y);
        let max_line_width = (max_size.x - self.padding.x * 2.0).max(0.0);
        let mut cursor = content_origin;
        let mut line_height: f32 = 0.0;
        let mut max_x = content_origin.x;
        let mut max_y = content_origin.y;

        for child in self.children.iter_mut() {
            if !child.visibility().participates_in_layout() {
                continue;
            }
            if child.layout_participation() == LayoutParticipation::Overlay {
                child.arrange(Rect::from_min_max(origin, origin + max_size));
                continue;
            }
            let pref = child.measure(LayoutConstraints::loose(Vec2::new(
                max_line_width,
                max_size.y,
            )));
            let line_limit = if max_line_width > 0.0 {
                max_line_width
            } else {
                pref.x
            };
            if cursor.x > content_origin.x && cursor.x + pref.x > content_origin.x + line_limit {
                cursor.x = content_origin.x;
                cursor.y += line_height + self.spacing.y;
                line_height = 0.0;
            }

            let child_width = pref.x.min(line_limit);
            let child_height = pref.y;
            let child_size = Vec2::new(child_width, child_height);
            child.arrange(Rect::from_min_max(cursor, cursor + child_size));
            let bounds = child.bounds();
            cursor.x = bounds.max.x + self.spacing.x;
            line_height = line_height.max(bounds.height());
            max_x = max_x.max(bounds.max.x);
            max_y = max_y.max(bounds.max.y);
        }

        let width = (max_x - content_origin.x + self.padding.x).clamp(0.0, max_size.x);
        let height = (max_y - content_origin.y + self.padding.y).clamp(0.0, max_size.y);
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Flow
        }) {
            renderer.render_widget(child.as_ref());
        }
        for child in self.children.iter().filter(|child| {
            child.visibility().is_visible()
                && child.layout_participation() == LayoutParticipation::Overlay
        }) {
            renderer.render_widget(child.as_ref());
        }
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.children.iter().any(|child| child.is_dirty())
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
        for child in &mut self.children {
            child.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visitor(child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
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
    fn pop_and_clear_invalidate_dynamic_children() {
        let mut wrap = WrapBox::new();
        wrap.push(Label::new("A"));
        wrap.push(Label::new("B"));
        wrap.mark_clean();

        assert!(wrap.pop().is_some());
        assert_eq!(wrap.children().len(), 1);
        assert_eq!(wrap.invalidation(), WidgetInvalidation::Layout);

        wrap.mark_clean();
        wrap.clear();
        assert!(wrap.children().is_empty());
        assert_eq!(wrap.invalidation(), WidgetInvalidation::Layout);
    }

    #[test]
    fn constrained_measure_accounts_for_wrapped_line_height() {
        let mut wrap = WrapBox::new();
        wrap.set_padding(Vec2::ZERO);
        wrap.set_spacing(Vec2::new(4.0, 6.0));
        wrap.push(crate::widgets::SizeBox::new().with_child(Label::new("AAAAAAAA")));
        wrap.push(crate::widgets::SizeBox::new().with_child(Label::new("BBBBBBBB")));

        let wide = wrap.measure(LayoutConstraints::loose(Vec2::new(400.0, 400.0)));
        let narrow = wrap.measure(LayoutConstraints::loose(Vec2::new(90.0, 400.0)));
        assert!(narrow.y > wide.y);
        assert!(narrow.x <= 90.0);
    }
}
