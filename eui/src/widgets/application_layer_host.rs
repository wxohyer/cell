//! Root-level application content and global overlay ownership.

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::layout::{LayoutSupport, MeasureInput};
use crate::renderer::Renderer;

use super::{
    LayoutConstraints, LayoutParticipation, Widget, WidgetId, WidgetInvalidation, WidgetRef,
};

/// Owns one full-viewport content tree plus application-global overlay owners.
///
/// This host does not maintain a second layer stack. Overlay children still register
/// their [`super::OverlayDescriptor`] with the scene-wide OverlayManager.
pub struct ApplicationLayerHost {
    id: WidgetId,
    content: WidgetRef,
    overlays: Vec<WidgetRef>,
    overlays_suspended: bool,
    bounds: Rect,
    dirty: bool,
}

impl ApplicationLayerHost {
    pub fn new(content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            overlays: Vec::new(),
            overlays_suspended: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }

    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.dirty = true;
        self.content.as_mut()
    }

    pub fn add_global_overlay(&mut self, overlay: WidgetRef) -> Result<WidgetId, &'static str> {
        if overlay.layout_participation() != LayoutParticipation::Overlay {
            return Err("global overlay widgets must use LayoutParticipation::Overlay");
        }
        let id = overlay.id();
        self.overlays.push(overlay);
        self.dirty = true;
        Ok(id)
    }

    /// Suspend covered global UI without discarding its state or authoritative update targets.
    pub fn set_global_overlays_suspended(&mut self, suspended: bool) {
        if self.overlays_suspended != suspended {
            self.overlays_suspended = suspended;
            self.dirty = true;
        }
    }
    pub fn global_overlays_suspended(&self) -> bool {
        self.overlays_suspended
    }

    pub fn global_overlays(&self) -> &[WidgetRef] {
        &self.overlays
    }
}

impl Widget for ApplicationLayerHost {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.content.preferred_size()
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.content.measure(constraints)
    }

    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.content.measure_with(input)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.content.arrange_in_slot(rect);
        for overlay in &mut self.overlays {
            if !self.overlays_suspended && overlay.visibility().participates_in_layout() {
                overlay.arrange_in_slot(rect);
            }
        }
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let bounds = Rect::from_min_max(origin, origin + max_size);
        self.content.arrange(bounds);
        for overlay in &mut self.overlays {
            if !self.overlays_suspended && overlay.visibility().participates_in_layout() {
                overlay.arrange(bounds);
            }
        }
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.content.visibility().is_visible() {
            renderer.render_widget(self.content.as_ref());
        }
        for overlay in &self.overlays {
            if !self.overlays_suspended && overlay.visibility().is_visible() {
                renderer.render_widget(overlay.as_ref());
            }
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
            || self.content.is_dirty()
            || (!self.overlays_suspended && self.overlays.iter().any(|overlay| overlay.is_dirty()))
    }

    fn invalidation(&self) -> WidgetInvalidation {
        let mut invalidation = if self.dirty {
            WidgetInvalidation::Layout
        } else {
            self.content.invalidation()
        };
        if !self.overlays_suspended {
            for overlay in &self.overlays {
                invalidation = invalidation.max(overlay.invalidation());
            }
        }
        invalidation
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.content.mark_clean();
        if !self.overlays_suspended {
            for overlay in &mut self.overlays {
                overlay.mark_clean();
            }
        }
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(
            1 + if self.overlays_suspended {
                0
            } else {
                self.overlays.len()
            },
        )
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 {
            Some(self.content.as_ref())
        } else if !self.overlays_suspended {
            self.overlays.get(index - 1).map(|child| child.as_ref())
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            Some(self.content.as_mut())
        } else if !self.overlays_suspended {
            if let Some(child) = self.overlays.get_mut(index - 1) {
                Some(child.as_mut())
            } else {
                None
            }
        } else {
            None
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
        for overlay in &self.overlays {
            if !self.overlays_suspended && overlay.visibility().is_visible() {
                visitor(overlay.as_ref());
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
        for overlay in &mut self.overlays {
            if !self.overlays_suspended && overlay.visibility().is_visible() {
                visitor(overlay.as_mut());
            }
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
        for overlay in &self.overlays {
            visitor(overlay.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
        for overlay in &mut self.overlays {
            visitor(overlay.as_mut());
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
    use crate::{Button, Modal, Panel};

    #[test]
    fn slot_percentage_uses_content_after_nested_frame_and_size_box_padding() {
        use crate::layout::{
            ItemLayout, LayoutLength, LayoutSize, OverlayPanel, OverlaySlot, SizeBox,
        };
        use crate::{Frame, FrameContainer, Margin};

        let mut overlay = OverlayPanel::new();
        overlay
            .push(
                Button::new("Half width"),
                OverlaySlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Percent(0.5),
                            height: LayoutLength::Pixels(24.0),
                        },
                        ..ItemLayout::default()
                    },
                    ..OverlaySlot::default()
                },
            )
            .unwrap();
        let mut sized = SizeBox::new().with_child(overlay);
        sized.set_padding(Vec2::splat(5.0));
        let frame = FrameContainer::new(
            Frame::none().with_inner_margin(Margin::same(10.0)),
            Box::new(sized),
        );
        let mut host = ApplicationLayerHost::new(Box::new(frame));
        let slot = Rect::from_min_max(Vec2::new(20.0, 30.0), Vec2::new(520.0, 230.0));
        host.arrange_in_slot(slot);
        let frame = host
            .content()
            .as_any()
            .downcast_ref::<FrameContainer>()
            .unwrap();
        let sized = frame.content().as_any().downcast_ref::<SizeBox>().unwrap();
        let overlay = sized
            .child()
            .unwrap()
            .as_any()
            .downcast_ref::<OverlayPanel>()
            .unwrap();
        let button = overlay.children().next().unwrap();
        assert_eq!(host.bounds(), slot);
        assert_eq!(frame.bounds(), slot);
        assert_eq!(overlay.bounds().width(), 470.0);
        assert_eq!(button.bounds().width(), 235.0);
        assert_eq!(button.bounds().height(), 24.0);
        assert_eq!(button.bounds().min, slot.min + Vec2::splat(15.0));
    }

    #[test]
    fn content_fills_viewport_and_global_overlay_does_not_change_measurement() {
        let content = Panel::new();
        let content_id = content.id();
        let modal = Modal::new(Box::new(Button::new("Confirm")));
        let modal_id = modal.id();
        let mut host = ApplicationLayerHost::new(Box::new(content));
        host.add_global_overlay(Box::new(modal)).unwrap();
        let viewport = Vec2::new(960.0, 720.0);
        host.layout(Vec2::ZERO, viewport);

        assert_eq!(host.bounds().size(), viewport);
        assert_eq!(host.content().id(), content_id);
        assert_eq!(host.content().bounds().size(), viewport);
        assert_eq!(host.global_overlays()[0].id(), modal_id);
        assert_eq!(host.global_overlays()[0].bounds().size(), viewport);
    }

    #[test]
    fn rejects_flow_widgets_from_the_global_overlay_slot() {
        let mut host = ApplicationLayerHost::new(Box::new(Panel::new()));
        assert!(
            host.add_global_overlay(Box::new(Button::new("Wrong")))
                .is_err()
        );
    }
    #[test]
    fn suspended_global_overlays_keep_identity_and_geometry_but_leave_active_tree() {
        let mut host = ApplicationLayerHost::new(Box::new(Panel::new()));
        let mut modal = Modal::new(Box::new(Button::new("inside")));
        modal.set_visible(true);
        let id = host.add_global_overlay(Box::new(modal)).unwrap();
        host.layout(Vec2::ZERO, Vec2::new(1000., 800.));
        let old = host.global_overlays()[0].bounds();
        host.set_global_overlays_suspended(true);
        host.layout(Vec2::ZERO, Vec2::new(1200., 900.));
        assert_eq!(host.global_overlays()[0].bounds(), old);
        let mut active = Vec::new();
        host.visit_children(&mut |w| active.push(w.id()));
        assert!(!active.contains(&id));
        let mut all = Vec::new();
        host.visit_all_children(&mut |w| all.push(w.id()));
        assert!(all.contains(&id));
        host.set_global_overlays_suspended(false);
        host.layout(Vec2::ZERO, Vec2::new(1200., 900.));
        active.clear();
        host.visit_children(&mut |w| active.push(w.id()));
        assert!(active.contains(&id));
        assert_eq!(host.global_overlays()[0].id(), id);
    }
}
