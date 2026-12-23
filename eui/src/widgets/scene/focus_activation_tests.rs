use super::*;

struct FocusNode {
    id: WidgetId,
    bounds: Rect,
    enabled: bool,
    hidden: bool,
    enable_on_event: bool,
    children: Vec<FocusNode>,
}
impl FocusNode {
    fn new() -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            enabled: true,
            hidden: false,
            enable_on_event: false,
            children: vec![],
        }
    }
}
impl Widget for FocusNode {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(100., 100.)
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        for child in &mut self.children {
            child.layout(origin + Vec2::new(50., 50.), Vec2::new(25., 25.));
        }
    }
    fn render(&self, _: &mut Renderer) {}
    fn mark_clean(&mut self) {}
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visitor(child);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visitor(child);
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && !self.children.is_empty()
            && matches!(&event.kind, UiEventKind::Pointer(p) if p.kind == PointerEventKind::Down)
        {
            if self.enable_on_event {
                self.children[0].enabled = true;
            }
            ctx.request_layout();
            ctx.request_focus_for(self.children[0].id);
        }
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if false {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if true {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            visibility: {
                if self.hidden {
                    crate::WidgetVisibility::Hidden
                } else {
                    crate::WidgetVisibility::Visible
                }
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
}
#[test]
fn same_transaction_child_activation_focus_checks_current_visibility_enabled_and_identity() {
    for (enable, hidden, duplicate, accepted) in [
        (true, false, false, true),
        (false, false, false, false),
        (true, true, false, false),
        (true, false, true, false),
    ] {
        let mut root = FocusNode::new();
        root.enable_on_event = enable;
        let mut child = FocusNode::new();
        child.enabled = false;
        child.hidden = hidden;
        let id = child.id;
        root.children.push(child);
        if duplicate {
            let mut other = FocusNode::new();
            other.id = id;
            root.children.push(other);
        }
        let mut scene = UiScene::new(root);
        let size = Vec2::new(100., 100.);
        scene.update(size, UiInput::default());
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: Vec2::new(10., 10.),
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(
            scene.focused_widget() == Some(id),
            accepted,
            "enable={enable} hidden={hidden} duplicate={duplicate}"
        );
        scene.update(size, UiInput::default());
        let idle = scene.update(size, UiInput::default());
        assert!(!idle.mesh_changed);
        assert_eq!(idle.timings.tree_nodes_visited, 0);
    }
}
