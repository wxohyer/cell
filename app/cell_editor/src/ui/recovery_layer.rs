//! Application-global recovery mounting slot. Only the installed Modal owns a portal,
//! backdrop and focus scope; this layer never captures input independently.
use eui::WidgetSurface;
use std::any::Any;

use eui::{
    DeclarativeError, HitTestBehavior, LayoutConstraints, LayoutParticipation, OverlayPanel,
    OverlaySlot, Theme, Widget, WidgetFactoryRegistry, WidgetId, WidgetInvalidation, WidgetRef,
    WidgetVisibility,
};
use math::{Rect, Vec2};

pub struct RecoveryLayer {
    panel: OverlayPanel,
}

impl Default for RecoveryLayer {
    fn default() -> Self {
        Self::new()
    }
}
impl RecoveryLayer {
    pub fn new() -> Self {
        Self {
            panel: OverlayPanel::new(),
        }
    }

    /// Register unconditionally before parsing the shell XML, including non-memory builds.
    pub fn register(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
        registry.register("RecoveryLayer", |_, _| Ok(Box::new(Self::new())))?;
        registry.register_layout_descriptor(
            "RecoveryLayer",
            eui::WidgetLayoutDescriptor {
                capability: eui::WidgetLayoutCapability::Slot,
                participation: Some(LayoutParticipation::Overlay),
                ..Default::default()
            },
        )
    }

    #[cfg(test)]
    pub fn inner_panel(&self) -> &OverlayPanel {
        &self.panel
    }

    /// Replace the old root only after validation. The prompt already returns a Modal;
    /// do not wrap it in another Modal or assign a fixed/stretch Slot to its legacy layout.
    pub fn install_root(&mut self, root: WidgetRef) -> Result<WidgetId, eui::LayoutError> {
        if root.layout_participation() != LayoutParticipation::Overlay {
            return Err(eui::LayoutError::new(
                "recovery.root",
                "recovery root must participate as an Overlay",
            ));
        }
        let id = self.panel.add_child(root, OverlaySlot::default())?;
        let old = self
            .panel
            .children()
            .map(|child| child.id())
            .filter(|old| *old != id)
            .collect::<Vec<_>>();
        for old in old {
            self.panel.remove_child(old);
        }
        self.arrange_roots(self.panel.bounds());
        Ok(id)
    }
    #[cfg(test)]
    pub fn clear(&mut self) {
        let old = self
            .panel
            .children()
            .map(|child| child.id())
            .collect::<Vec<_>>();
        for old in old {
            self.panel.remove_child(old);
        }
    }
    fn arrange_roots(&mut self, viewport: Rect) {
        self.panel.arrange_in_slot(viewport);
        // PositionedPanel intentionally skips Overlay children in its normal Slot pass.
        // Recovery roots instead receive the same full viewport as a direct GlobalOverlay.
        self.panel.visit_children_mut(&mut |child| {
            if child.visibility().participates_in_layout() {
                child.arrange(viewport);
            }
        });
    }
}

impl Widget for RecoveryLayer {
    fn id(&self) -> WidgetId {
        self.panel.id()
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(Vec2::ZERO)
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.arrange_roots(Rect::from_min_max(origin, origin + max_size));
    }
    fn bounds(&self) -> Rect {
        self.panel.bounds()
    }
    fn render(&self, renderer: &mut eui::Renderer) {
        self.panel.render(renderer);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.panel.invalidation()
    }
    fn mark_clean(&mut self) {
        self.panel.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.panel.visit_children(visitor);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.panel.visit_children_mut(visitor);
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.panel
            .visit_all_children_mut(&mut |child| child.apply_theme(theme));
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            layout_participation: LayoutParticipation::Overlay,
            visibility: {
                if self
                    .panel
                    .children()
                    .any(|child| child.visibility().is_visible())
                {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                }
            },
            hit_test_behavior: HitTestBehavior::ChildrenOnly,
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

impl eui::WidgetSurface for RecoveryLayer {
    fn measure_with(&self, input: eui::layout::MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            Vec2::ZERO
        } else {
            input.constraints.constrain(Vec2::ZERO)
        }
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange_roots(rect);
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        self.panel.hit_test_children_clip()
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.panel.visit_all_children(visitor);
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.panel.visit_all_children_mut(visitor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{ApplicationLayerHost, Button, Modal, UiInput, UiScene, WidgetExt};

    #[test]
    fn declarative_global_overlays_accept_registered_recovery_layer() {
        let mut registry = WidgetFactoryRegistry::new();
        RecoveryLayer::register(&mut registry).unwrap();
        assert_eq!(
            registry
                .layout_descriptor("RecoveryLayer")
                .unwrap()
                .participation,
            Some(LayoutParticipation::Overlay)
        );
        let document = eui::UiDocument::parse(r#"<ApplicationLayerHost><Content><Button text="Background"/></Content><GlobalOverlays><RecoveryLayer id="recovery"/></GlobalOverlays></ApplicationLayerHost>"#).unwrap();
        document
            .build_with_theme(&eui::StyleSheet::default(), &registry, &Theme::default())
            .unwrap();
    }

    #[test]
    fn empty_hidden_and_cleared_layers_do_not_capture_background() {
        let background = Button::new("Background");
        let background_id = background.id();
        let layer = RecoveryLayer::new();
        let layer_id = layer.id();
        let mut host = ApplicationLayerHost::new(Box::new(background));
        host.add_global_overlay(Box::new(layer)).unwrap();
        let mut scene = UiScene::new(host);
        let size = Vec2::new(800., 600.);
        let point = Vec2::new(2., 2.);
        scene.update(size, UiInput::default());
        assert_eq!(scene.hit_test_widget(point), Some(background_id));
        scene
            .with_widget_mut(layer_id, |widget| {
                let layer = widget.as_any_mut().downcast_mut::<RecoveryLayer>().unwrap();
                let mut hidden = Modal::new(Box::new(Button::new("Hidden")));
                hidden.set_visible(false);
                layer.install_root(Box::new(hidden)).unwrap();
                assert!((layer as &dyn Widget).overlay_descriptor().is_none());
                assert_eq!(layer.visibility(), WidgetVisibility::Collapsed);
            })
            .unwrap();
        scene.update(size, UiInput::default());
        assert_eq!(scene.hit_test_widget(point), Some(background_id));
        scene
            .with_widget_mut(layer_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<RecoveryLayer>()
                    .unwrap()
                    .clear()
            })
            .unwrap();
        scene.update(size, UiInput::default());
        assert_eq!(scene.hit_test_widget(point), Some(background_id));
        assert!(scene.duplicate_widget_ids().next().is_none());
    }

    #[test]
    fn installed_modal_gets_full_viewport_and_is_the_only_input_fence() {
        let layer = RecoveryLayer::new();
        let layer_id = layer.id();
        let mut host = ApplicationLayerHost::new(Box::new(Button::new("Background")));
        host.add_global_overlay(Box::new(layer)).unwrap();
        let mut scene = UiScene::new(host);
        let size = Vec2::new(800., 600.);
        scene.update(size, UiInput::default());
        let modal = Modal::new(Box::new(Button::new("Restore")));
        let modal_id = modal.id();
        scene
            .with_widget_mut(layer_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<RecoveryLayer>()
                    .unwrap()
                    .install_root(Box::new(modal))
                    .unwrap();
            })
            .unwrap();
        scene.update(size, UiInput::default());
        assert_eq!(
            scene
                .with_widget(modal_id, |widget| widget.bounds().size())
                .unwrap(),
            size
        );
        assert_eq!(scene.hit_test_widget(Vec2::new(2., 2.)), Some(modal_id));
        assert!(
            scene
                .with_widget(layer_id, |widget| widget.overlay_descriptor().is_none())
                .unwrap()
        );
        assert!(scene.duplicate_widget_ids().next().is_none());
    }

    #[test]
    fn invalid_root_keeps_the_existing_modal_and_layer_identity() {
        let mut layer = RecoveryLayer::new();
        let layer_id = layer.id();
        let modal = Modal::new(Box::new(Button::new("Restore")));
        let modal_id = layer.install_root(Box::new(modal)).unwrap();
        assert!(
            layer
                .install_root(Box::new(Button::new("Invalid flow root")))
                .is_err()
        );
        assert_eq!(layer.id(), layer_id);
        assert_eq!(
            layer.inner_panel().children().next().unwrap().id(),
            modal_id
        );
    }

    #[test]
    fn actual_cell_editor_constructs_with_registered_recovery_layer() {
        let mut app = crate::ui::CellEditor::new();
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(Vec2::new(1200., 800.), UiInput::default());
        fn count(widget: &dyn Widget) -> usize {
            let mut total = usize::from(widget.as_any().is::<RecoveryLayer>());
            widget.visit_all_children(&mut |child| total += count(child));
            total
        }
        for name in ["session-recovery-panel", "function-library-panel"] {
            let id = app.declarative.output().id(name).unwrap();
            assert_eq!(
                app.declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |widget| { widget.as_any().is::<RecoveryLayer>() }),
                Some(true),
                "{name} must use the registered overlay widget"
            );
        }
        assert_eq!(count(app.declarative.runtime().scene().root()), 2);
    }
}
