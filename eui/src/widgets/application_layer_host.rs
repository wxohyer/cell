//! Root-level application content and global overlay ownership.

use math::{Rect, Vec2};
use uuid::Uuid;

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
    bounds: Rect,
    dirty: bool,
}

impl ApplicationLayerHost {
    pub fn new(content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            overlays: Vec::new(),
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

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let bounds = Rect::from_min_max(origin, origin + max_size);
        self.content.arrange(bounds);
        for overlay in &mut self.overlays {
            if overlay.visibility().participates_in_layout() {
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
            if overlay.visibility().is_visible() {
                renderer.render_widget(overlay.as_ref());
            }
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
            || self.content.is_dirty()
            || self.overlays.iter().any(|overlay| overlay.is_dirty())
    }

    fn invalidation(&self) -> WidgetInvalidation {
        let mut invalidation = if self.dirty {
            WidgetInvalidation::Layout
        } else {
            self.content.invalidation()
        };
        for overlay in &self.overlays {
            invalidation = invalidation.max(overlay.invalidation());
        }
        invalidation
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.content.mark_clean();
        for overlay in &mut self.overlays {
            overlay.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
        for overlay in &self.overlays {
            if overlay.visibility().is_visible() {
                visitor(overlay.as_ref());
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
        for overlay in &mut self.overlays {
            if overlay.visibility().is_visible() {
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
}
