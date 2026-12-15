//! Retained navigation chrome composed above the real Blueprint canvas.
use eui::{Breadcrumb, BreadcrumbItem, Button, Renderer, Widget, WidgetId, WidgetRef};
use math::{Rect, Vec2};
pub(crate) struct BlueprintNavigationView {
    id: WidgetId,
    bounds: Rect,
    pub breadcrumb: Breadcrumb,
    pub open: Button,
    canvas: WidgetRef,
    dirty: bool,
}
impl BlueprintNavigationView {
    pub fn wrap(canvas: WidgetRef) -> WidgetRef {
        Box::new(Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            breadcrumb: Breadcrumb::new(Vec::new()),
            open: Button::new("打开所选引用 / 实现"),
            canvas,
            dirty: true,
        })
    }
    pub fn sync(&mut self, items: Vec<BreadcrumbItem>, enabled: bool) {
        self.breadcrumb.set_items(items);
        self.open.set_enabled(enabled);
    }
}
impl Widget for BlueprintNavigationView {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        self.canvas.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        let height = 32_f32.min(size.y.max(0.));
        let button = 184_f32.min(size.x.max(0.));
        self.breadcrumb
            .layout(origin, Vec2::new((size.x - button).max(0.), height));
        self.open.layout(
            origin + Vec2::new((size.x - button).max(0.), 0.),
            Vec2::new(button, height),
        );
        self.canvas.arrange_in_slot(Rect::from_min_max(
            origin + Vec2::new(0., height),
            origin + size,
        ));
        self.dirty = true;
    }
    fn render(&self, renderer: &mut Renderer) {
        self.visit_children(&mut |child| renderer.render_widget(child));
    }
    fn visit_children(&self, visit: &mut dyn FnMut(&dyn Widget)) {
        visit(&self.breadcrumb);
        visit(&self.open);
        visit(self.canvas.as_ref());
    }
    fn visit_children_mut(&mut self, visit: &mut dyn FnMut(&mut dyn Widget)) {
        visit(&mut self.breadcrumb);
        visit(&mut self.open);
        visit(self.canvas.as_mut());
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // The scene visits child invalidations independently. A panned canvas
        // changes paint, not this chrome's preferred size or arranged slot.
        if self.dirty {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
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
            hit_test_behavior: eui::HitTestBehavior::ChildrenOnly,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for BlueprintNavigationView {
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(3)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        match index {
            0 => Some(&self.breadcrumb),
            1 => Some(&self.open),
            2 => Some(self.canvas.as_ref()),
            _ => None,
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        match index {
            0 => Some(&mut self.breadcrumb),
            1 => Some(&mut self.open),
            2 => Some(self.canvas.as_mut()),
            _ => None,
        }
    }
}

impl eui::WidgetSurface for BlueprintNavigationView {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    struct PaintCanvas {
        id: WidgetId,
        bounds: Rect,
        dirty: Rc<Cell<bool>>,
    }
    impl Widget for PaintCanvas {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(400., 240.)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn render(&self, _: &mut Renderer) {}
        fn invalidation(&self) -> eui::WidgetInvalidation {
            if self.dirty.get() {
                eui::WidgetInvalidation::Paint
            } else {
                eui::WidgetInvalidation::Clean
            }
        }
        fn mark_clean(&mut self) {
            self.dirty.set(false);
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    #[test]
    fn canvas_paint_does_not_invalidate_navigation_layout() {
        let dirty = Rc::new(Cell::new(true));
        let mut view = BlueprintNavigationView::wrap(Box::new(PaintCanvas {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: dirty.clone(),
        }));
        let slot = Rect::from_min_max(Vec2::new(20., 40.), Vec2::new(520., 340.));
        view.arrange_in_slot(slot);
        view.mark_clean();
        dirty.set(true);
        // The scene visits the canvas independently of its clean parent.
        assert_eq!(view.invalidation(), eui::WidgetInvalidation::Clean);
        let mut dirty_children = Vec::new();
        view.visit_children(&mut |child| {
            if child.is_dirty() {
                dirty_children.push(child.id());
            }
        });
        assert_eq!(view.bounds(), slot);
        assert_eq!(view.layout_support(), eui::layout::LayoutSupport::Slot);
        let navigation = view
            .as_any()
            .downcast_ref::<BlueprintNavigationView>()
            .unwrap();
        assert_eq!(dirty_children, [navigation.canvas.id()]);
        assert_eq!(
            navigation.canvas.bounds().min,
            slot.min + Vec2::new(0., 32.)
        );
        assert_eq!(navigation.canvas.bounds().max, slot.max);
        assert_eq!(
            navigation.canvas.invalidation(),
            eui::WidgetInvalidation::Paint
        );
    }
}
