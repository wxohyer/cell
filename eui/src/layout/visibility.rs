//! Structural visibility wrapper. The child keeps its identity and its exact slot.
use super::{LayoutSupport, MeasureInput};
use crate::{LayoutConstraints, Renderer, Widget, WidgetId, WidgetRef, WidgetVisibility};
use math::{Rect, Vec2};
use uuid::Uuid;

pub struct Visibility {
    id: WidgetId,
    child: Option<WidgetRef>,
    state: WidgetVisibility,
    bounds: Rect,
    dirty: bool,
}
impl Visibility {
    pub fn new(state: WidgetVisibility) -> Self {
        Self {
            id: Uuid::new_v4(),
            child: None,
            state,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }
    pub fn set_child(&mut self, child: WidgetRef) {
        self.child = Some(child);
        self.dirty = true;
    }
    pub fn set_visibility(&mut self, state: WidgetVisibility) {
        if self.state != state {
            self.state = state;
            self.dirty = true;
        }
    }
}
impl Widget for Visibility {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn visibility(&self) -> WidgetVisibility {
        self.state
    }
    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        if !self.state.participates_in_layout() {
            return Vec2::ZERO;
        }
        self.child
            .as_ref()
            .filter(|c| c.visibility().participates_in_layout())
            .map(|c| c.measure(constraints))
            .unwrap_or(Vec2::ZERO)
    }
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() || !self.state.participates_in_layout() {
            return Vec2::ZERO;
        }
        self.child
            .as_ref()
            .filter(|c| c.visibility().participates_in_layout())
            .map(|c| c.measure_with(input))
            .unwrap_or(Vec2::ZERO)
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.measure(LayoutConstraints::loose(max_size));
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        if self.state.participates_in_layout() {
            if let Some(child) = self
                .child
                .as_mut()
                .filter(|c| c.visibility().participates_in_layout())
            {
                child.arrange_in_slot(rect);
            }
        }
        self.dirty = false;
    }
    fn hit_test_behavior(&self) -> crate::HitTestBehavior {
        crate::HitTestBehavior::ChildrenOnly
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.state.is_visible() {
            if let Some(child) = self
                .child
                .as_ref()
                .filter(|child| child.visibility().is_visible())
            {
                renderer.render_widget(child.as_ref());
            }
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.child.as_ref().is_some_and(|c| c.is_dirty())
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_ancestor_suppresses_semantics_and_focus_but_keeps_lookup() {
        let child = crate::Button::new("Action");
        let id = child.id();
        let mut wrapper = Visibility::new(WidgetVisibility::Hidden);
        wrapper.set_child(Box::new(child));
        let mut scene = crate::UiScene::new(wrapper);
        scene.set_root_slot_layout(true);
        scene.update(Vec2::new(200.0, 80.0), crate::UiInput::default());
        assert!(scene.with_widget(id, |_| ()).is_some());
        assert!(scene.semantics_tree().is_none());
        scene.request_focus(id);
        scene.update(Vec2::new(200.0, 80.0), crate::UiInput::default());
        assert_eq!(scene.focused_widget(), None);
    }

    #[test]
    fn hidden_retains_child_identity_and_slot_while_collapsed_measures_zero() {
        let child = crate::Button::new("Action");
        let id = child.id();
        let mut wrapper = Visibility::new(WidgetVisibility::Hidden);
        wrapper.set_child(Box::new(child));
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(130.0, 60.0));
        wrapper.arrange_in_slot(rect);
        wrapper.visit_children(&mut |child| {
            assert_eq!(child.id(), id);
            assert_eq!(child.bounds(), rect);
        });
        assert_eq!(wrapper.bounds(), rect);
        assert!(
            wrapper
                .measure(LayoutConstraints::loose(Vec2::splat(200.0)))
                .x
                > 0.0
        );
        wrapper.set_visibility(WidgetVisibility::Collapsed);
        assert_eq!(
            wrapper.measure(LayoutConstraints::loose(Vec2::splat(200.0))),
            Vec2::ZERO
        );
        let mut count = 0;
        wrapper.visit_all_children(&mut |child| {
            assert_eq!(child.id(), id);
            count += 1;
        });
        assert_eq!(count, 1);
    }
}
