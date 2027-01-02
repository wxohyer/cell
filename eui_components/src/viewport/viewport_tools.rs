//! Ordinary local overlays that keep image/content input separate from tool input.

use eui::WidgetSurface;
use eui::layout::{
    Align, AnchorPanel, AnchorSlot, LayoutError, LayoutSupport, MeasureInput, OverlayPanel,
    OverlaySlot,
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
    secondary_panels: Vec<WidgetId>,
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
            secondary_panels: Vec::new(),
            content_id,
            transform_generation: 0,
            last_error: None,
        })
    }
    /// Uses the application's declared AnchorPanel as the sole interaction layer.
    /// The first FloatingToolPanel supplies the primary toolbar; additional named
    /// floating panels retain independent placement. All
    /// other children keep their declared anchor slots and input behavior.
    pub fn from_tool_layer(content: WidgetRef, layer: WidgetRef) -> Result<Self, LayoutError> {
        if content.layout_support() != LayoutSupport::Slot {
            return Err(LayoutError::new(
                "content",
                "ViewportTools requires exact slot arrangement",
            ));
        }
        let (panel_id, secondary_panels) = {
            let anchor = layer
                .as_any()
                .downcast_ref::<AnchorPanel>()
                .ok_or_else(|| LayoutError::new("tool-layer", "requires an AnchorPanel"))?;
            let mut panels = anchor
                .children()
                .filter(|child| child.as_any().is::<FloatingToolPanel>());
            let panel_id = panels
                .next()
                .ok_or_else(|| LayoutError::new("tool-layer", "missing FloatingToolPanel"))?
                .id();
            (panel_id, panels.map(|panel| panel.id()).collect::<Vec<_>>())
        };
        let content_id = content.id();
        let layer_id = layer.id();
        let mut overlay = OverlayPanel::new();
        let fill = OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        };
        overlay.add_child(content, fill)?;
        overlay.add_child(layer, fill)?;
        Ok(Self {
            overlay,
            layer_id,
            panel_id,
            secondary_panels,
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
    /// Adds an ordinary fixed tool region above the content. The caller owns its command
    /// semantics; this wrapper only owns layout, clipping and input separation. The original
    /// floating panel and its snapshot remain unchanged for existing hosts.
    pub fn add_anchored_tool(
        &mut self,
        tool: WidgetRef,
        slot: AnchorSlot,
    ) -> Result<WidgetId, LayoutError> {
        self.layer_mut().add_child(tool, slot)
    }
    /// Actual arranged bounds of visible tool regions, for host drag/drop exclusion.
    pub fn tool_region_bounds(&self) -> Vec<Rect> {
        self.layer()
            .children()
            .filter(|widget| widget.widget_state().visibility.is_visible())
            .map(|widget| widget.bounds())
            .filter(|bounds| bounds.width() > 0. && bounds.height() > 0.)
            .collect()
    }
    /// Read an anchored tool placement without invalidating its retained layer.
    pub fn tool_slot(&self, id: WidgetId) -> Option<&AnchorSlot> {
        self.layer().slot(id)
    }
    pub fn set_tool_slot(&mut self, id: WidgetId, slot: AnchorSlot) -> Result<bool, LayoutError> {
        if id == self.panel_id {
            return Err(LayoutError::new(
                "tool",
                "use floating panel placement for the primary toolbar",
            ));
        }
        if self.layer().slot(id) == Some(&slot) {
            return Ok(false);
        }
        self.layer_mut().set_slot(id, slot)
    }
    fn layer(&self) -> &AnchorPanel {
        self.overlay
            .children()
            .find(|widget| widget.id() == self.layer_id)
            .and_then(|widget| widget.as_any().downcast_ref())
            .expect("ViewportTools invariant: owned tool AnchorPanel missing")
    }
    fn layer_mut(&mut self) -> &mut AnchorPanel {
        self.overlay
            .child_mut(self.layer_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut())
            .expect("ViewportTools invariant: owned tool AnchorPanel missing")
    }
    pub fn panel(&self) -> &FloatingToolPanel {
        self.layer()
            .children()
            .find(|widget| widget.id() == self.panel_id)
            .and_then(|widget| widget.as_any().downcast_ref())
            .expect("ViewportTools invariant: primary FloatingToolPanel missing")
    }
    pub fn panel_mut(&mut self) -> &mut FloatingToolPanel {
        let id = self.panel_id;
        self.layer_mut()
            .child_mut(id)
            .and_then(|widget| widget.as_any_mut().downcast_mut())
            .expect("ViewportTools invariant: primary FloatingToolPanel missing")
    }
    pub fn secondary_panel(&self, id: WidgetId) -> Option<&FloatingToolPanel> {
        if !self.secondary_panels.contains(&id) {
            return None;
        }
        self.layer()
            .children()
            .find(|w| w.id() == id)?
            .as_any()
            .downcast_ref()
    }
    pub fn secondary_panel_mut(&mut self, id: WidgetId) -> Option<&mut FloatingToolPanel> {
        if !self.secondary_panels.contains(&id) {
            return None;
        }
        self.layer_mut().child_mut(id)?.as_any_mut().downcast_mut()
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
        if self.panel().snapshot().direction != direction {
            self.panel_mut().set_direction(direction);
        }
    }
    pub fn set_corner(&mut self, corner: FloatingToolCorner) {
        if self.panel().snapshot().corner != corner {
            self.panel_mut().set_corner(corner);
        }
    }
    /// Change only when the viewport's coordinate transform changes, never for a tool move.
    pub fn set_transform_generation(&mut self, generation: u64) {
        if self.transform_generation != generation {
            self.transform_generation = generation;
            let bounds = self.bounds();
            let content = self.content_id;
            // Existing bounds have already passed positioned-layout validation.
            let _ = self.panel_mut().set_viewport(content, bounds, generation);
            for id in self.secondary_panels.clone() {
                if let Some(panel) = self.secondary_panel_mut(id) {
                    let _ = panel.set_viewport(content, bounds, generation);
                }
            }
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
        for id in self.secondary_panels.clone() {
            let Some(panel) = self.secondary_panel_mut(id) else {
                continue;
            };
            panel.set_viewport(content_id, rect, generation)?;
            let slot = panel.anchor_slot();
            self.layer_mut().set_slot(id, slot)?;
        }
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
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + max_size));
    }
    fn bounds(&self) -> Rect {
        self.overlay.bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        self.overlay.render(renderer);
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.overlay.apply_theme(theme);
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
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            hit_test_behavior: HitTestBehavior::ChildrenOnly,
            blocks_disabled_descendants: true,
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

impl eui::WidgetSurface for ViewportTools {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        self.overlay.measure_with(input)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if let Err(error) = self.arrange_checked(rect) {
            self.last_error = Some(error);
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.overlay.content_rect())
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.overlay.visit_all_children(visitor);
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.overlay.visit_all_children_mut(visitor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_audit_same_floating_preferences_do_not_dirty_the_retained_layers() {
        let content = ImageViewport::new(cell_graphics::paint_image::ExternalImageId::new());
        let content_id = content.id();
        let tools =
            ViewportTools::new(Box::new(content), Box::new(eui::Button::new("Tools"))).unwrap();
        let id = tools.id();
        let panel_id = tools.panel_id();
        let current = tools.snapshot();
        let mut scene = UiScene::new(tools);
        let size = Vec2::new(640., 300.);
        scene.update(size, UiInput::default());
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let tools = widget.as_any_mut().downcast_mut::<ViewportTools>().unwrap();
            tools.set_direction(current.direction);
            tools.set_corner(current.corner);
        });
        let same = scene.update(size, UiInput::default());
        assert_eq!(same.timings.layout_passes, 0);
        assert!(same.timings.base_mesh_reused);
        let before = scene.with_widget(panel_id, Widget::bounds).unwrap();
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ViewportTools>()
                .unwrap()
                .set_direction(FloatingToolDirection::Vertical);
        });
        let changed = scene.update(size, UiInput::default());
        assert_eq!(changed.timings.layout_passes, 1);
        assert_ne!(
            scene.with_widget(panel_id, Widget::bounds).unwrap().size(),
            before.size()
        );
        assert_eq!(
            scene
                .with_widget(content_id, Widget::bounds)
                .unwrap()
                .size(),
            size
        );
    }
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

    #[test]
    fn anchored_tool_tracks_right_edge_without_changing_content_or_intercepting_blank_space() {
        use eui::layout::{AnchorAxis, ItemLayout, LayoutLength, LayoutSize};
        let content = ImageViewport::new(ExternalImageId::new());
        let image = content.id();
        let mut tools =
            ViewportTools::new(Box::new(content), Box::new(Button::new("commands"))).unwrap();
        let mut button = Button::new("view tool");
        button.set_enabled(false);
        let button_id = button.id();
        tools
            .add_anchored_tool(
                Box::new(button),
                AnchorSlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Pixels(36.),
                            height: LayoutLength::Pixels(36.),
                        },
                        ..Default::default()
                    },
                    x: AnchorAxis::Point {
                        at: 1.,
                        offset: -14.,
                    },
                    y: AnchorAxis::Point {
                        at: 0.,
                        offset: 144.,
                    },
                    pivot: Vec2::new(1., 0.),
                },
            )
            .unwrap();
        let mut scene = UiScene::new(tools);
        for width in [500., 720.] {
            let size = Vec2::new(width, 300.);
            scene.update(size, UiInput::default());
            let bounds = scene.with_widget(button_id, |w| w.bounds()).unwrap();
            assert_eq!(bounds.max.x, width - 14.);
            assert_eq!(
                scene.with_widget(image, |w| w.bounds().size()).unwrap(),
                size
            );
            let center = (bounds.min + bounds.max) * 0.5;
            let first = scene.update(size, pointer(center, true, false));
            let moved = scene.update(size, pointer(center + Vec2::new(20., 0.), false, false));
            let last = scene.update(size, pointer(center, false, true));
            assert!(
                first
                    .actions
                    .iter()
                    .chain(&moved.actions)
                    .chain(&last.actions)
                    .all(|a| ImageViewportAction::from_ui(a, image).is_none())
            );
            let blank = Vec2::new(350., 250.);
            scene.update(size, pointer(blank, true, false));
            let moved = scene.update(size, pointer(blank + Vec2::new(20., 0.), false, false));
            assert!(moved.actions.iter().any(|a| matches!(
                ImageViewportAction::from_ui(a, image),
                Some(ImageViewportAction::PrimaryDrag(_))
            )));
            scene.update(size, pointer(blank, false, true));
        }
    }
}
