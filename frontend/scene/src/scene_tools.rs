//! Scene-local tool regions. Buttons retain EUI focus/actions; tooltips also describe disabled tools.
use editor_ui_shared::input_intent as editor_input;
use eui::layout::{AnchorAxis, AnchorSlot, ItemLayout, LayoutLength, LayoutSize, LayoutSupport};
use eui::{
    Button, EventContext, HitTestBehavior, OverlayDescriptor, OverlayDismissPolicy, OverlayKind,
    OverlayPointerPolicy, Renderer, StrokeStyle, UiEvent, UiEventPhase, Widget, WidgetId,
    WidgetRef, WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};

struct ToolButton {
    button: Button,
    label: &'static str,
    icon: eui::IconRef,
    icon_size: f32,
    selected: bool,
}
impl ToolButton {
    fn icon_rect(&self) -> Rect {
        Rect::from_center_size(
            (self.bounds().min + self.bounds().max) * 0.5,
            Vec2::splat(self.icon_size),
        )
    }
}
impl Widget for ToolButton {
    fn id(&self) -> WidgetId {
        self.button.id()
    }
    fn bounds(&self) -> Rect {
        self.button.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.button.preferred_size()
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.button
            .arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.button.arrange_in_slot(rect);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.button.render(renderer);
        if self.selected {
            renderer.draw_rounded_rect(
                self.bounds(),
                CornerRadii::same(4.),
                Some(Color32::from_rgba_unmultiplied(40, 117, 150, 90)),
                Some(StrokeStyle::new(
                    self.button
                        .style()
                        .focus
                        .border_color
                        .unwrap_or(self.button.style().normal.text_color),
                    2.,
                )),
            );
        }
        let visual = if self.button.is_enabled() {
            self.button.style().normal
        } else {
            self.button.style().disabled
        };
        renderer.draw_icon(&self.icon, self.icon_rect(), visual.text_color);
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        collector.request(&self.icon, self.icon_rect());
    }
    fn focus_policy(&self) -> eui::FocusPolicy {
        self.button.focus_policy()
    }
    fn is_focusable(&self) -> bool {
        self.button.is_focusable()
    }
    fn is_enabled(&self) -> bool {
        self.button.is_enabled()
    }
    fn semantics(&self) -> WidgetSemantics {
        let mut semantics = self.button.semantics();
        semantics.label = Some(self.label.into());
        semantics.selected = Some(self.selected);
        semantics
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.button.handle_event(ctx, event);
    }
    fn update_frame(&mut self, seconds: f32, motion: eui::MotionTheme) -> WidgetUpdate {
        self.button.update_frame(seconds, motion)
    }
    fn is_dirty(&self) -> bool {
        self.button.is_dirty()
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        self.button.invalidation()
    }
    fn mark_clean(&mut self) {
        self.button.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct SceneToolStrip {
    id: WidgetId,
    buttons: Vec<ToolButton>,
    bounds: Rect,
    viewport: Rect,
    size: Vec2,
    hovered: Option<usize>,
    background: Color32,
    border: Color32,
    text: Color32,
    dirty: bool,
}
impl SceneToolStrip {
    pub fn set_transform_state(&mut self, enabled: bool, tool: crate::scene_gizmo::Tool) {
        use crate::scene_gizmo::Tool;
        let selected = match tool {
            Tool::Move => 0,
            Tool::Rotate => 1,
            Tool::Scale => 2,
            Tool::Universal => 3,
        };
        for (i, button) in self.buttons.iter_mut().enumerate() {
            if button.button.is_enabled() != enabled || button.selected != (i == selected) {
                button.button.set_enabled(enabled);
                button.selected = i == selected;
                self.dirty = true;
            }
        }
    }

    fn new(
        entries: &[(&'static str, &'static str, &'static str)],
        size: Vec2,
        commands: &mut Vec<(WidgetId, &'static str)>,
    ) -> Self {
        let buttons = entries
            .iter()
            .map(|&(label, icon, command)| {
                let mut button = eui_components::edit_toolbar_button("", icon);
                button.set_icon_ref(None);
                button.set_enabled(false);
                button.style_mut().padding = Vec2::splat(6.);
                commands.push((button.id(), command));
                ToolButton {
                    button,
                    selected: false,
                    label,
                    icon: eui::IconRef::from_static(icon),
                    icon_size: if size.x > 40. { 26. } else { 20. },
                }
            })
            .collect();
        let palette = eui::Theme::default().palette;
        Self {
            id: WidgetId::new_v4(),
            buttons,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            size,
            hovered: None,
            background: palette.surface,
            border: palette.border,
            text: palette.text,
            dirty: true,
        }
    }
    fn tooltip(&self) -> Option<(Rect, String)> {
        let button = self.buttons.get(self.hovered?)?;
        let label = if button.is_enabled() {
            button.label.to_owned()
        } else {
            format!(
                "{} · {}",
                button.label,
                if self.size.x > 40. {
                    "请选择可编辑对象"
                } else {
                    "暂未接入"
                }
            )
        };
        let width = (label.chars().count() as f32 * 12. + 20.).min(280.);
        let height = 32.;
        let mut position = Vec2::new(self.bounds.max.x + 6., button.bounds().min.y);
        if position.x + width > self.viewport.max.x {
            position.x = self.bounds.min.x - width - 6.;
        }
        position.x = position.x.max(self.viewport.min.x);
        position.y = position
            .y
            .min((self.viewport.max.y - height).max(self.viewport.min.y));
        Some((
            Rect::from_min_max(position, position + Vec2::new(width, height)),
            label,
        ))
    }
}
impl Widget for SceneToolStrip {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.size
    }
    fn layout_support(&self) -> LayoutSupport {
        LayoutSupport::Slot
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.hovered = None;
            self.dirty = true;
        }
        self.bounds = rect;
        let row = rect.height() / self.buttons.len().max(1) as f32;
        for (i, button) in self.buttons.iter_mut().enumerate() {
            let min = Vec2::new(rect.min.x, rect.min.y + row * i as f32);
            button.arrange_in_slot(Rect::from_min_max(min, min + Vec2::new(rect.width(), row)));
        }
    }
    fn hit_test_behavior(&self) -> HitTestBehavior {
        HitTestBehavior::SelfAndChildren
    }
    fn blocks_disabled_descendants(&self) -> bool {
        true
    }
    fn captures_pointer_before_children(&self, point: Vec2) -> bool {
        // Disabled descendants otherwise produce a blocked hit with no hover target. Capture
        // just their region at the enabled strip so its explanatory tooltip remains reachable.
        self.buttons.iter().any(|button| {
            let rect = button.bounds();
            !button.is_enabled()
                && point.x >= rect.min.x
                && point.x < rect.max.x
                && point.y >= rect.min.y
                && point.y < rect.max.y
        })
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Capture {
            return;
        }
        if let Some(pointer) = editor_input::pointer(event) {
            let hovered = if matches!(
                pointer.phase,
                editor_input::PointerPhase::Leave | editor_input::PointerPhase::Cancel
            ) {
                None
            } else {
                self.buttons.iter().position(|b| {
                    let r = b.bounds();
                    let p = pointer.position;
                    p.x >= r.min.x && p.x < r.max.x && p.y >= r.min.y && p.y < r.max.y
                })
            };
            if self.hovered != hovered {
                self.hovered = hovered;
                self.dirty = true;
                ctx.request_paint();
            }
            ctx.stop_propagation();
        }
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rounded_rect(
            self.bounds,
            CornerRadii::same(5.),
            Some(self.background),
            Some(StrokeStyle::new(self.border, 1.)),
        );
        for button in &self.buttons {
            renderer.render_widget(button);
        }
    }
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let (bounds, _) = self.tooltip()?;
        Some(OverlayDescriptor {
            kind: OverlayKind::CustomTransient,
            bounds,
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if let Some((bounds, label)) = self.tooltip() {
            renderer.draw_rounded_rect(
                bounds,
                CornerRadii::same(4.),
                Some(self.background),
                Some(StrokeStyle::new(self.border, 1.)),
            );
            renderer.draw_text(
                bounds.min + Vec2::new(10., 8.),
                &label,
                self.text,
                12.,
                Some(bounds.width() - 20.),
            );
        }
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.background = theme.palette.surface;
        self.border = theme.palette.border;
        self.text = theme.palette.text;
        self.dirty = true;
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for button in &self.buttons {
            visitor(button);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for button in &mut self.buttons {
            visitor(button);
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.buttons.iter().any(Widget::is_dirty)
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        for button in &mut self.buttons {
            button.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub fn fixed_slot(size: Vec2, right: bool, top: f32) -> AnchorSlot {
    AnchorSlot {
        item: ItemLayout {
            size: LayoutSize {
                width: LayoutLength::Pixels(size.x),
                height: LayoutLength::Pixels(size.y),
            },
            ..Default::default()
        },
        x: AnchorAxis::Point {
            at: if right { 1. } else { 0. },
            offset: if right { -14. } else { 12. },
        },
        y: AnchorAxis::Point {
            at: 0.,
            offset: top,
        },
        pivot: Vec2::new(if right { 1. } else { 0. }, 0.),
    }
}

pub fn add_strips(
    tools: &mut eui_components::ViewportTools,
    commands: &mut Vec<(WidgetId, &'static str)>,
) -> WidgetId {
    let size = Vec2::new(44., 180.);
    let transforms = SceneToolStrip::new(
        &[
            ("平移", "cell/editor/move", "scene-tool-move"),
            ("旋转", "cell/editor/rotate", "scene-tool-rotate"),
            ("缩放", "cell/editor/scale", "scene-tool-scale"),
            ("通用变换", "cell/editor/transform", "scene-tool-universal"),
        ],
        size,
        commands,
    );
    let id = transforms.id();
    tools
        .add_anchored_tool(Box::new(transforms), fixed_slot(size, false, 64.))
        .expect("valid transform strip");
    let size = Vec2::new(36., 152.);
    let view = SceneToolStrip::new(
        &[
            ("缩放视图", "cell/navigation/zoom-in", "scene-view-zoom"),
            ("平移视图", "cell/editor/pan", "scene-view-pan"),
            ("显示网格", "cell/navigation/layout-grid", "scene-view-grid"),
            ("相机视角", "cell/resources/camera", "scene-view-camera"),
        ],
        size,
        commands,
    );
    tools
        .add_anchored_tool(Box::new(view) as WidgetRef, fixed_slot(size, true, 144.))
        .expect("valid view strip");
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{PointerState, UiInput, UiScene};
    use eui_components::{ImageViewport, ImageViewportAction, ViewportTools};
    #[test]
    fn disabled_scene_tool_has_label_tooltip_and_does_not_start_camera_drag() {
        let image = ImageViewport::new(cell_graphics::paint_image::ExternalImageId::new());
        let image_id = image.id();
        let mut tools =
            ViewportTools::new(Box::new(image), Box::new(Button::new("commands"))).unwrap();
        let mut commands = Vec::new();
        let strip = add_strips(&mut tools, &mut commands);
        let button = commands[0].0;
        let mut scene = UiScene::new(tools);
        let size = Vec2::new(600., 400.);
        scene.update(size, UiInput::default());
        assert_eq!(
            scene.with_widget(button, |w| (w.is_enabled(), w.semantics().label)),
            Some((false, Some("平移".into())))
        );
        let point = scene
            .with_widget(button, |w| (w.bounds().min + w.bounds().max) * 0.5)
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        let tooltip = scene
            .with_widget(strip, |w| {
                w.as_any()
                    .downcast_ref::<SceneToolStrip>()
                    .unwrap()
                    .tooltip()
                    .map(|(_, text)| text)
            })
            .flatten();
        assert_eq!(tooltip.as_deref(), Some("平移 · 请选择可编辑对象"));
        let first = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        let moved = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: point + Vec2::new(20., 0.),
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert!(
            first
                .actions
                .iter()
                .chain(&moved.actions)
                .all(|a| ImageViewportAction::from_ui(a, image_id).is_none())
        );
        assert!(scene.duplicate_widget_ids().next().is_none());
    }
}

/// Map the camera's authoritative basis into a render-independent UI presentation.
pub fn navigation_model(
    orbit: &render::three_d::OrbitCamera,
) -> eui_components::ViewNavigationModel {
    use eui_components::NavigationAxis as A;
    use render::three_d::{CameraProjection, StandardView as V};
    let basis = orbit.basis();
    eui_components::ViewNavigationModel {
        right: basis.right.map(|v| v as f32),
        up: basis.up.map(|v| v as f32),
        back: basis.back.map(|v| v as f32),
        orthographic: orbit.projection() == CameraProjection::Orthographic,
        selected: orbit.standard_view().map(|view| match view {
            V::Right => A::PositiveX,
            V::Left => A::NegativeX,
            V::Top => A::PositiveY,
            V::Bottom => A::NegativeY,
            V::Front => A::PositiveZ,
            V::Back => A::NegativeZ,
        }),
    }
}
pub fn navigate(
    orbit: &mut render::three_d::OrbitCamera,
    action: eui_components::ViewNavigationAction,
) {
    use eui_components::{NavigationAxis as A, ViewNavigationAction as Action};
    use render::three_d::StandardView as V;
    match action {
        Action::ToggleProjection => orbit.toggle_projection(),
        Action::SelectAxis(axis) => {
            let view = match axis {
                A::PositiveX => V::Right,
                A::NegativeX => V::Left,
                A::PositiveY => V::Top,
                A::NegativeY => V::Bottom,
                A::PositiveZ => V::Front,
                A::NegativeZ => V::Back,
            };
            orbit.set_standard_view(if orbit.standard_view() == Some(view) {
                view.opposite()
            } else {
                view
            });
        }
    }
}
