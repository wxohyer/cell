//! Ordinary local overlays that keep image/content input separate from tool input.

use eui::layout::{
    Align, AnchorPanel, LayoutError, LayoutSupport, MeasureInput, OverlayPanel, OverlaySlot,
};
use eui::{
    HitTestBehavior, LayoutConstraints, Renderer, Widget, WidgetId, WidgetInvalidation, WidgetRef,
};
use math::{Rect, Vec2};

use crate::{FloatingToolCorner, FloatingToolDirection, FloatingToolPanel, FloatingToolPanelState};

/// A transparent wrapper around one OverlayPanel ID. Content retains its original ID;
/// an AnchorPanel and FloatingToolPanel form an independent sibling subtree above it.
/// The component owns no image, camera, domain document, or preference persistence.
pub struct ViewportTools {
    overlay: OverlayPanel,
    layer_id: WidgetId,
    panel_id: WidgetId,
    content_id: WidgetId,
    transform_generation: u64,
    last_error: Option<LayoutError>,
}
impl ViewportTools {
    /// Content must implement exact slot arrangement. Tools remain ordinary body widgets.
    pub fn new(content: WidgetRef, tools_body: WidgetRef) -> Result<Self, LayoutError> {
        if content.layout_support() != LayoutSupport::Slot {
            return Err(LayoutError::new(
                "content",
                "ViewportTools requires exact slot arrangement",
            ));
        }
        let content_id = content.id();
        let panel = FloatingToolPanel::new(tools_body);
        let panel_id = panel.id();
        let initial_slot = panel.anchor_slot();
        let mut layer = AnchorPanel::new();
        let layer_id = layer.id();
        layer.push(panel, initial_slot)?;
        let mut overlay = OverlayPanel::new();
        let fill = OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        };
        overlay.add_child(content, fill)?;
        overlay.push(layer, fill)?;
        Ok(Self {
            overlay,
            layer_id,
            panel_id,
            content_id,
            transform_generation: 0,
            last_error: None,
        })
    }
    pub fn content_id(&self) -> WidgetId {
        self.content_id
    }
    /// FloatingToolPanelAction source; use this ID when decoding emitted actions.
    pub fn panel_id(&self) -> WidgetId {
        self.panel_id
    }
    fn layer(&self) -> &AnchorPanel {
        self.overlay
            .children()
            .find(|widget| widget.id() == self.layer_id)
            .unwrap()
            .as_any()
            .downcast_ref()
            .unwrap()
    }
    fn layer_mut(&mut self) -> &mut AnchorPanel {
        self.overlay
            .child_mut(self.layer_id)
            .unwrap()
            .as_any_mut()
            .downcast_mut()
            .unwrap()
    }
    pub fn panel(&self) -> &FloatingToolPanel {
        self.layer()
            .children()
            .find(|widget| widget.id() == self.panel_id)
            .unwrap()
            .as_any()
            .downcast_ref()
            .unwrap()
    }
    pub fn panel_mut(&mut self) -> &mut FloatingToolPanel {
        let id = self.panel_id;
        self.layer_mut()
            .child_mut(id)
            .unwrap()
            .as_any_mut()
            .downcast_mut()
            .unwrap()
    }
    pub fn snapshot(&self) -> FloatingToolPanelState {
        self.panel().snapshot()
    }
    pub fn restore(&mut self, state: &FloatingToolPanelState) -> Result<(), LayoutError> {
        self.panel_mut().restore(state)
    }
    pub fn reset(&mut self) {
        self.panel_mut().reset();
    }
    /// Changes handle placement. The host configures its tools body HBox/VBox separately.
    pub fn set_direction(&mut self, direction: FloatingToolDirection) {
        self.panel_mut().set_direction(direction);
    }
    pub fn set_corner(&mut self, corner: FloatingToolCorner) {
        self.panel_mut().set_corner(corner);
    }
    /// Change only when the viewport's coordinate transform changes, never for a tool move.
    pub fn set_transform_generation(&mut self, generation: u64) {
        if self.transform_generation != generation {
            self.transform_generation = generation;
            let bounds = self.bounds();
            let content = self.content_id;
            // Existing bounds have already passed positioned-layout validation.
            let _ = self.panel_mut().set_viewport(content, bounds, generation);
        }
    }
    pub fn last_layout_error(&self) -> Option<&LayoutError> {
        self.last_error.as_ref()
    }
    pub fn arrange_checked(&mut self, rect: Rect) -> Result<(), LayoutError> {
        let content_id = self.content_id;
        let generation = self.transform_generation;
        let panel_id = self.panel_id;
        let panel = self.panel_mut();
        panel.set_viewport(content_id, rect, generation)?;
        let slot = panel.anchor_slot();
        self.layer_mut().set_slot(panel_id, slot)?;
        self.overlay.arrange_checked(rect)?;
        self.last_error = None;
        Ok(())
    }
}
impl Widget for ViewportTools {
    fn id(&self) -> WidgetId {
        self.overlay.id()
    }
    fn preferred_size(&self) -> Vec2 {
        self.overlay.preferred_size()
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.overlay.measure(constraints)
    }
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.overlay.measure_with(input)
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + max_size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if let Err(error) = self.arrange_checked(rect) {
            self.last_error = Some(error);
        }
    }
    fn bounds(&self) -> Rect {
        self.overlay.bounds()
    }
    fn hit_test_behavior(&self) -> HitTestBehavior {
        HitTestBehavior::ChildrenOnly
    }
    fn blocks_disabled_descendants(&self) -> bool {
        true
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.overlay.content_rect())
    }
    fn render(&self, renderer: &mut Renderer) {
        self.overlay.render(renderer);
    }
    fn is_dirty(&self) -> bool {
        self.overlay.is_dirty()
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.overlay.invalidation()
    }
    fn mark_clean(&mut self) {
        self.overlay.mark_clean();
    }
    // The wrapped OverlayPanel is represented by this node; visit its children directly.
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.overlay.visit_children(visitor);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.overlay.visit_children_mut(visitor);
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
    use crate::{FloatingToolPanelAction, ImageViewport, ImageViewportAction};
    use cell_graphics::paint_image::ExternalImageId;
    use eui::{Button, PointerState, UiAction, UiActionKind, UiInput, UiScene};
    const SIZE: Vec2 = Vec2::new(500.0, 300.0);
    fn pointer(position: Vec2, down: bool, up: bool) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: !up,
                released: up,
            }),
            pointer_pressed: down,
            ..Default::default()
        }
    }
    fn scene() -> (UiScene, WidgetId, WidgetId, WidgetId, WidgetId) {
        let content = ImageViewport::new(ExternalImageId::new());
        let image_id = content.id();
        let button = Button::new("Move");
        let button_id = button.id();
        let tools = ViewportTools::new(Box::new(content), Box::new(button)).unwrap();
        let root_id = tools.id();
        let panel_id = tools.panel_id();
        let mut scene = UiScene::new(tools);
        scene.update(SIZE, UiInput::default());
        assert_eq!(scene.duplicate_widget_ids().count(), 0);
        assert_eq!(
            scene
                .with_widget(image_id, |widget| widget.bounds())
                .unwrap(),
            Rect::from_min_max(Vec2::ZERO, SIZE)
        );
        (scene, root_id, panel_id, image_id, button_id)
    }
    fn actions(scene: &mut UiScene, input: UiInput) -> Vec<UiAction> {
        scene.update(SIZE, input).actions
    }
    #[test]
    fn tool_button_and_handle_never_emit_camera_actions_and_blank_space_does() {
        let (mut scene, _, panel, image, button) = scene();
        let bounds = scene.with_widget(button, |widget| widget.bounds()).unwrap();
        let point = (bounds.min + bounds.max) * 0.5;
        let mut output = actions(&mut scene, pointer(point, true, false));
        output.extend(actions(&mut scene, pointer(point, false, true)));
        assert!(
            output
                .iter()
                .any(|action| action.source == button && action.kind == UiActionKind::Activated)
        );
        assert!(
            !output
                .iter()
                .any(|action| ImageViewportAction::from_ui(action, image).is_some())
        );
        assert!(
            !output
                .iter()
                .any(|action| FloatingToolPanelAction::from_ui(action, panel).is_some())
        );

        let handle = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .handle_bounds()
            })
            .unwrap();
        let start = (handle.min + handle.max) * 0.5;
        let mut output = actions(&mut scene, pointer(start, true, false));
        output.extend(actions(
            &mut scene,
            pointer(start + Vec2::new(30.0, 20.0), false, false),
        ));
        let moved = scene.with_widget(panel, |widget| widget.bounds()).unwrap();
        output.extend(actions(
            &mut scene,
            pointer(start + Vec2::new(60.0, 40.0), false, false),
        ));
        let moved_again = scene.with_widget(panel, |widget| widget.bounds()).unwrap();
        assert_eq!(moved_again.min - moved.min, Vec2::new(30.0, 20.0));
        output.extend(actions(
            &mut scene,
            pointer(start + Vec2::new(60.0, 40.0), false, true),
        ));
        assert!(
            !output
                .iter()
                .any(|action| ImageViewportAction::from_ui(action, image).is_some())
        );
        assert_eq!(
            output
                .iter()
                .filter(|action| matches!(
                    FloatingToolPanelAction::from_ui(action, panel),
                    Some(FloatingToolPanelAction::Committed(_))
                ))
                .count(),
            1
        );

        let blank = Vec2::new(450.0, 250.0);
        actions(&mut scene, pointer(blank, true, false));
        let camera = actions(
            &mut scene,
            pointer(blank + Vec2::new(20.0, 0.0), false, false),
        );
        assert!(camera.iter().any(|action| matches!(
            ImageViewportAction::from_ui(action, image),
            Some(ImageViewportAction::PrimaryDrag(_))
        )));
    }
    #[test]
    fn resize_cancels_live_tool_drag_without_saving_and_restores_after_grow() {
        let (mut scene, root, panel, image, _) = scene();
        let original = scene
            .with_widget(root, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ViewportTools>()
                    .unwrap()
                    .snapshot()
            })
            .unwrap();
        let handle = scene
            .with_widget(panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<FloatingToolPanel>()
                    .unwrap()
                    .handle_bounds()
            })
            .unwrap();
        let start = (handle.min + handle.max) * 0.5;
        actions(&mut scene, pointer(start, true, false));
        actions(
            &mut scene,
            pointer(start + Vec2::new(50.0, 30.0), false, false),
        );
        let output = scene
            .update(
                Vec2::new(80.0, 40.0),
                pointer(start + Vec2::new(60.0, 40.0), false, false),
            )
            .actions;
        assert!(!output.iter().any(|action| matches!(
            FloatingToolPanelAction::from_ui(action, panel),
            Some(FloatingToolPanelAction::Committed(_))
        )));
        assert!(
            !output
                .iter()
                .any(|action| ImageViewportAction::from_ui(action, image).is_some())
        );
        assert_eq!(
            scene
                .with_widget(root, |widget| widget
                    .as_any()
                    .downcast_ref::<ViewportTools>()
                    .unwrap()
                    .snapshot())
                .unwrap(),
            original
        );
        scene.update(SIZE, UiInput::default());
        assert_eq!(
            scene
                .with_widget(panel, |widget| widget.bounds().min)
                .unwrap(),
            Vec2::from(original.offset)
        );
    }
}
