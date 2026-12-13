//! Scene 局部工具区。按钮复用 EUI 焦点与动作；禁用工具也有说明提示。
use eui::{WidgetExt, WidgetSurface};
use editor_ui_shared::input_intent as editor_input;
use eui::layout::{AnchorAxis, AnchorSlot, ItemLayout, LayoutLength, LayoutSize, LayoutSupport};
use eui::{
    Button, EventContext, HitTestBehavior, OverlayDescriptor, OverlayDismissPolicy, OverlayKind,
    OverlayPointerPolicy, Renderer, StrokeStyle, UiEvent, UiEventPhase, Widget, WidgetId,
    WidgetRef, WidgetSemantics,
};
use math::{Color32, CornerRadii, Rect, Vec2};

/// 单个工具按钮的显示、图标、命令和选择状态，复用 EUI 按钮交互。
struct ToolButton {
    button: Button,
    label: String,
    command: &'static str,
    icon: eui::IconRef,
    icon_size: f32,
    selected: bool,
}
impl ToolButton {
    fn new(label: String, icon: eui::IconRef, command: &'static str, icon_size: f32) -> Self {
        let mut button = eui_components::edit_toolbar_button_with_icon_ref("", icon.clone());
        button.set_icon_ref(None);
        button.set_enabled(false);
        Self {
            button,
            label,
            command,
            icon,
            icon_size,
            selected: false,
        }
    }
    fn icon_rect(&self) -> Rect {
        Rect::from_center_size(
            (self.bounds().min + self.bounds().max) * 0.5,
            Vec2::splat(self.icon_size),
        )
    }
}
impl Widget for ToolButton {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.button.apply_theme(theme);
    }
    fn id(&self) -> WidgetId {
        self.button.id()
    }
    fn bounds(&self) -> Rect {
        self.button.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.button.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.button
            .arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        self.button.render(renderer);
        if self.selected {
            renderer.draw_rounded_rect(
                self.bounds(),
                CornerRadii::same(4.),
                Some(self.button.style().pressed.background),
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
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.button.handle_event(ctx, event);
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
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: self.button.focus_policy(),
            layout_support: LayoutSupport::Slot,
            enabled: self.button.is_enabled(),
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

impl eui::BoundedSemanticsWidget for ToolButton {
    fn semantics(&self) -> WidgetSemantics {
        let mut semantics = self.button.semantics();
        semantics.label = Some(self.label.clone());
        semantics.selected = Some(self.selected);
        semantics
    }
}

impl eui::WidgetSurface for ToolButton {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.button.arrange_in_slot(rect);
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        collector.request(&self.icon, self.icon_rect());
    }
}

/// 保留一组 Scene 工具按钮及悬停提示，负责区域布局，不解释领域命令。
pub struct SceneToolStrip {
    id: WidgetId,
    buttons: Vec<WidgetRef>,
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
            Tool::Move => "scene-tool-move",
            Tool::Rotate => "scene-tool-rotate",
            Tool::Scale => "scene-tool-scale",
            Tool::Universal => "scene-tool-universal",
        };
        for widget in &mut self.buttons {
            let button = widget
                .as_any_mut()
                .downcast_mut::<ToolButton>()
                .expect("validated Scene tool");
            if button.button.is_enabled() != enabled
                || button.selected != (button.command == selected)
            {
                button.button.set_enabled(enabled);
                button.selected = button.command == selected;
                self.dirty = true;
            }
        }
    }

    fn new(buttons: Vec<WidgetRef>, size: Vec2) -> Self {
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
        let button = self
            .buttons
            .get(self.hovered?)?
            .as_any()
            .downcast_ref::<ToolButton>()?;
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
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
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
            renderer.render_widget(button.as_ref());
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
            visitor(button.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for button in &mut self.buttons {
            visitor(button.as_mut());
        }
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
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty || self.buttons.iter().any(|button| button.is_dirty()) {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            hit_test_behavior: HitTestBehavior::SelfAndChildren,
            blocks_disabled_descendants: true,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for SceneToolStrip {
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
}

impl eui::WidgetSurface for SceneToolStrip {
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
    fn captures_pointer_before_children(&self, point: Vec2) -> bool {
        // 禁用子控件原本会阻断命中且没有悬停目标；
        // 只在启用的工具条接管其区域，使禁用原因提示仍可到达。
        self.buttons.iter().any(|button| {
            let rect = button.bounds();
            !button.is_enabled()
                && point.x >= rect.min.x
                && point.x < rect.max.x
                && point.y >= rect.min.y
                && point.y < rect.max.y
        })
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

pub(crate) fn register_strip_factories(
    factories: &mut eui::WidgetFactoryRegistry,
    commands: std::rc::Rc<std::cell::RefCell<Vec<(WidgetId, &'static str)>>>,
) -> Result<(), eui::DeclarativeError> {
    let invalid = |message: &str| eui::DeclarativeError::Build {
        tag: "SceneTool".into(),
        message: message.into(),
    };
    let mut descriptor = eui::WidgetDescriptor::custom("SceneTool");
    descriptor.properties = ["text", "icon-ref", "icon-size"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    factories.register_composite_descriptor(descriptor, move |_, element, _| {
        let label = element
            .attribute("text")
            .ok_or_else(|| invalid("missing text"))?;
        let icon = element
            .attribute("icon-ref")
            .ok_or_else(|| invalid("missing icon-ref"))?;
        let icon = eui::IconRef::parse(icon).map_err(|error| invalid(&error.to_string()))?;
        let icon_size = element
            .attribute("icon-size")
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|size| size.is_finite() && *size > 0. && *size <= 64.)
            .ok_or_else(|| invalid("icon-size must be 0..64"))?;
        let command = [
            "scene-tool-move",
            "scene-tool-rotate",
            "scene-tool-scale",
            "scene-tool-universal",
            "scene-view-zoom",
            "scene-view-pan",
            "scene-view-grid",
            "scene-view-camera",
        ]
        .into_iter()
        .find(|command| Some(*command) == element.attribute("on-click"))
        .ok_or_else(|| invalid("unknown Scene tool command"))?;
        let button = ToolButton::new(label.into(), icon, command, icon_size);
        commands.borrow_mut().push((button.id(), command));
        Ok(Box::new(button))
    })?;
    for (tag, size) in [
        ("SceneTransformStrip", Vec2::new(44., 180.)),
        ("SceneViewStrip", Vec2::new(36., 152.)),
    ] {
        let mut descriptor = eui::WidgetDescriptor::custom(tag);
        descriptor.child_policy = eui::WidgetChildPolicy::Multiple;
        factories.register_composite_descriptor(descriptor, move |context, element, _| {
            if element.children.is_empty()
                || element.children.len() > 16
                || element
                    .children
                    .iter()
                    .any(|child| child.tag != "SceneTool")
            {
                return Err(invalid("strip requires 1..16 SceneTool children"));
            }
            let buttons = element
                .children
                .iter()
                .map(|child| context.build_widget(child))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Box::new(SceneToolStrip::new(buttons, size)))
        })?;
    }
    for tag in ["SceneTool", "SceneTransformStrip", "SceneViewStrip"] {
        factories.register_layout_descriptor(
            tag,
            eui::WidgetLayoutDescriptor {
                capability: eui::WidgetLayoutCapability::Slot,
                participation: Some(eui::LayoutParticipation::Flow),
                ..Default::default()
            },
        )?;
    }
    Ok(())
}

/// 将相机权威基底映射为不依赖渲染器的 UI 展示。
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

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{PointerState, UiInput, UiScene};
    use eui_components::ImageViewportAction;
    #[test]
    fn declared_tool_order_does_not_change_semantic_selection_or_command_identity() {
        let document = eui::UiDocument::parse(r#"<SceneTransformStrip>
          <SceneTool id="rotate" text="Rotate first" icon-ref="cell/editor/rotate" icon-size="26" on-click="scene-tool-rotate"/>
          <SceneTool id="move" text="Move second" icon-ref="cell/editor/move" icon-size="26" on-click="scene-tool-move"/>
        </SceneTransformStrip>"#).unwrap();
        let mut factories = eui::WidgetFactoryRegistry::new();
        let commands = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        register_strip_factories(&mut factories, commands.clone()).unwrap();
        let mut output = document
            .build_with_theme(&eui::StyleSheet::default(), &factories, &eui::Theme::dark())
            .unwrap();
        let move_id = output.id("move").unwrap();
        let rotate_id = output.id("rotate").unwrap();
        assert_eq!(
            output.commands().command_for(move_id),
            Some("scene-tool-move")
        );
        let mut root = output.take_root();
        root.as_any_mut()
            .downcast_mut::<SceneToolStrip>()
            .unwrap()
            .set_transform_state(true, crate::scene_gizmo::Tool::Move);
        let scene = UiScene::from_boxed(root);
        assert_eq!(
            scene.with_widget(move_id, |button| button.semantics().selected),
            Some(Some(true))
        );
        assert_eq!(
            scene.with_widget(rotate_id, |button| button.semantics().selected),
            Some(Some(false))
        );
        assert_eq!(commands.borrow()[0], (rotate_id, "scene-tool-rotate"));
    }

    #[test]
    fn disabled_scene_tool_has_label_tooltip_and_does_not_start_camera_drag() {
        let document = crate::scene_document_view::SceneViewParts::new();
        let image_id = document.ids.viewport;
        let strip = document.ids.transform_tools;
        let button = document
            .commands
            .iter()
            .find(|(_, command)| *command == "scene-tool-move")
            .unwrap()
            .0;
        let mut scene = UiScene::from_boxed(document.root);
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
