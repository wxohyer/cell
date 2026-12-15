//! 视野历史只记图坐标和分组作用域，不保存节点、选择或作品历史。
use super::*;
use blueprint_editor::{NodeProperty, PresentationId};
use std::collections::VecDeque;

const MAX_LOCATIONS: usize = 64;

pub(super) enum Direction {
    Back,
    Forward,
}

/// 仅由已取得焦点的画布目标调用。方向键按下经 EUI Key 分发。
pub(super) fn shortcut(event: &UiEvent) -> Option<Direction> {
    let UiEventKind::Key(key) = &event.kind else {
        return None;
    };
    let m = key.modifiers;
    if !m.alt || m.shift || m.control || m.command {
        return None;
    }
    match key.key {
        eui::UiKey::ArrowLeft => Some(Direction::Back),
        eui::UiKey::ArrowRight => Some(Direction::Forward),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Location {
    center: Vec2,
    scale: f32,
    scope: Option<PresentationId>,
}

impl Location {
    fn same_view(self, other: Self) -> bool {
        self.scope == other.scope
            && (self.scale / other.scale - 1.).abs() < 0.0001
            && self.center.distance(other.center) * self.scale < 0.5
    }
}

#[derive(Default)]
pub(super) struct ViewHistory {
    back: VecDeque<Location>,
    forward: VecDeque<Location>,
}

impl ViewHistory {
    fn push(stack: &mut VecDeque<Location>, location: Location) {
        if stack.back().is_some_and(|last| last.same_view(location)) {
            return;
        }
        if stack.len() == MAX_LOCATIONS {
            stack.pop_front();
        }
        stack.push_back(location);
    }
}

impl View {
    fn location(&self, document: &BlueprintEditor) -> Option<Location> {
        let state = self.state.borrow();
        let owner = state
            .author
            .context
            .or(state.author.author_context)?
            .view_key();
        if state.org.organization_layout.is_some()
            || self.bounds.width() <= 0.
            || self.bounds.height() <= 0.
            || self.camera.graph_view_key != Some(owner)
        {
            return None;
        }
        // 连续跳转时记下上一次缓动的目的地，避免逐帧记录中间位置。
        let (origin, scale) = self.transform(document);
        let ratio = self.camera.zoom_target.unwrap_or(self.camera.zoom) / self.camera.zoom;
        let pan = self.camera.pan_target.unwrap_or(self.camera.pan);
        let relative = (origin - self.bounds.min - self.camera.pan) * ratio + pan;
        let scale = scale * ratio;
        let center = (self.bounds.size() * 0.5 - relative) / scale;
        (scale.is_finite() && scale > 0. && center.x.is_finite() && center.y.is_finite()).then_some(
            Location {
                center,
                scale,
                scope: state.org.group_scope,
            },
        )
    }

    pub(super) fn remember_view(&mut self, document: &BlueprintEditor) {
        let Some(current) = self.location(document) else {
            return;
        };
        let history = &mut self.camera.navigation;
        history.forward.clear();
        ViewHistory::push(&mut history.back, current);
    }

    pub(super) fn restore_view(
        &mut self,
        document: &BlueprintEditor,
        direction: Direction,
    ) -> bool {
        if self.interaction.gesture.is_some()
            || self.interaction.drag.is_some()
            || self.interaction.marquee.is_some()
            || self.interaction.deferred_drag.is_some()
            || self.interaction.pin_effects_drag.is_some()
            || self.node_search.visible()
            || self.org.organization_point_draft.is_some()
            || self.org.organization_region_draft.is_some()
        {
            return false;
        }
        let Some(current) = self.location(document) else {
            return false;
        };
        let history = &mut self.camera.navigation;
        let (from, to) = match direction {
            Direction::Back => (&mut history.back, &mut history.forward),
            Direction::Forward => (&mut history.forward, &mut history.back),
        };
        let target = loop {
            let Some(candidate) = from.pop_back() else {
                return false;
            };
            if !candidate.same_view(current)
                && candidate
                    .scope
                    .is_none_or(|id| document.presentation.groups.contains_key(&id))
            {
                break candidate;
            }
        };
        ViewHistory::push(to, current);
        self.camera.cancel_animations();
        self.camera.focus_pulse = None;
        self.camera.hovered_return_pill = false;
        if current.scope != target.scope {
            self.state.borrow_mut().org.group_scope = target.scope;
            self.sync_organization_controls();
        }
        self.camera.pan = Vec2::ZERO;
        self.camera.zoom = 1.;
        let (base, scale) = self.transform(document);
        self.camera.zoom = target.scale / scale;
        self.camera.pan = self.bounds.size() * 0.5
            - target.center * target.scale
            - (base - self.bounds.min) * self.camera.zoom;
        self.clear_hover();
        self.dirty = true;
        let mut state = self.state.borrow_mut();
        state.viewport.geometry = None;
        state.viewport.requested_zoom = None;
        state.viewport.pending_focus_node = None;
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    pub(super) fn has_variable_declaration(node: &BlueprintNode) -> bool {
        matches!(
            node.property,
            NodeProperty::Variable(Some(_)) | NodeProperty::Local(Some(_))
        )
    }
}

impl BlueprintViews {
    /// 来源切换后丢弃未消费的跳转，防止用另一份图中的节点 ID 定位。
    pub fn take_variable_declaration(&self) -> Option<(BlueprintEditContext, NodeId)> {
        let mut state = self.state.borrow_mut();
        let (context, node) = state.variable_declaration.take()?;
        (state.author.context == Some(context)
            && View::has_variable_declaration(state.author.document.as_ref()?.node(node)?))
        .then_some((context, node))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::NodeTemplate;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use eui::{UiKey, UiKeyEvent, UiScene};

    const SIZE: Vec2 = Vec2::new(800., 600.);

    fn fixture() -> (
        BlueprintViews,
        UiScene,
        BlueprintEditContext,
        Arc<BlueprintEditor>,
        NodeId,
        NodeId,
    ) {
        let mut graph = BlueprintEditor::new();
        let a = graph.add_node(NodeTemplate::GetVariable, Vec2::new(20., 20.));
        graph.node_mut(a).unwrap().property =
            NodeProperty::Variable(Some(SystemIdGenerator.generate()));
        let b = graph.add_node(NodeTemplate::Float, Vec2::new(990., 420.));
        let graph = Arc::new(graph);
        let context = BlueprintEditContext {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            graph: GraphTarget::Definition {
                definition: SystemIdGenerator.generate(),
                graph: SystemIdGenerator.generate(),
            },
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        let views = BlueprintViews::new();
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(graph.clone(), context, None, String::new());
        let mut scene = UiScene::new(View::new(Kind::Canvas, views.state.clone()));
        scene.update(SIZE, Default::default());
        canvas(&scene).publish_geometry();
        (views, scene, context, graph, a, b)
    }

    fn canvas(scene: &UiScene) -> &View {
        scene.root().as_any().downcast_ref::<View>().unwrap()
    }

    fn navigate(scene: &mut UiScene, key: UiKey, alt: bool) {
        scene.update_with_event(
            SIZE,
            Default::default(),
            UiEventKind::Key(UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: eui::UiModifiers {
                    alt,
                    ..Default::default()
                },
            }),
        );
    }

    #[test]
    fn focused_canvas_restores_locations_and_discards_a_forward_branch_without_edits() {
        let (views, mut scene, context, document, a, b) = fixture();
        let display = views.state.borrow().author.document.clone().unwrap();
        let widget = canvas(&scene).id;
        scene.request_focus(widget);
        let location = |scene: &UiScene| canvas(scene).location(&document).unwrap();
        let start = location(&scene);
        assert!(views.focus_variable_reference(&mut scene, context, a));
        assert!(views.take_actions().is_empty());
        let first = location(&scene);
        assert!(views.focus_node(&mut scene, b));
        let second = location(&scene);
        assert!(!first.same_view(second));
        navigate(&mut scene, UiKey::ArrowLeft, false);
        assert!(location(&scene).same_view(second));
        navigate(&mut scene, UiKey::ArrowLeft, true);
        assert!(location(&scene).same_view(first));
        navigate(&mut scene, UiKey::ArrowLeft, true);
        assert!(location(&scene).same_view(start));
        navigate(&mut scene, UiKey::ArrowRight, true);
        assert!(location(&scene).same_view(first));
        views.fit_canvas(&mut scene);
        navigate(&mut scene, UiKey::ArrowRight, true);
        assert!(location(&scene).same_view(start));
        assert!(views.take_edit_actions().is_empty());
        assert!(Arc::ptr_eq(
            &display,
            views.state.borrow().author.document.as_ref().unwrap()
        ));
    }

    #[test]
    fn rapid_focus_restores_target_scale_after_resize_and_rejects_another_graph() {
        let (views, mut scene, context, document, a, b) = fixture();
        let id = canvas(&scene).id;
        scene
            .with_widget_mut(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
                assert!(view.smooth_focus_nodes(&document, &[a]));
                let first = view.location(&document).unwrap();
                assert!(view.smooth_focus_nodes(&document, &[b]));
                view.layout(Vec2::ZERO, Vec2::new(600., 480.));
                assert!(view.restore_view(&document, Direction::Back));
                assert!(first.same_view(view.location(&document).unwrap()));
                assert!(view.camera.zoom_target.is_none());
            })
            .unwrap();
        let changed = BlueprintEditContext {
            asset: SystemIdGenerator.generate(),
            ..context
        };
        views.set_edit_context(Some(changed), false, false);
        assert!(!views.focus_variable_reference(&mut scene, context, a));
        scene.with_widget_mut(id, |widget| {
            let view = widget.as_any_mut().downcast_mut::<View>().unwrap();
            view.sync_graph_navigation();
            assert!(!view.restore_view(&document, Direction::Forward));
        });
        assert!(views.take_edit_actions().is_empty());
    }

    #[test]
    fn variable_double_click_navigates_once_without_an_author_command() {
        let (views, mut scene, context, document, node, _) = fixture();
        let view = canvas(&scene);
        let (origin, scale) = view.transform(&document);
        let rect = view.node_rect(document.node(node).unwrap(), origin, scale);
        let position = (rect.min + rect.max) * 0.5;
        for expected in [None, Some((context, node))] {
            for kind in [eui::PointerEventKind::Down, eui::PointerEventKind::Up] {
                scene.update_with_event(
                    SIZE,
                    Default::default(),
                    UiEventKind::Pointer(eui::PointerEvent {
                        kind,
                        button: eui::PointerButton::Primary,
                        position,
                        pressed: kind == eui::PointerEventKind::Down,
                        modifiers: Default::default(),
                    }),
                );
            }
            assert_eq!(views.take_variable_declaration(), expected);
        }
        assert!(views.take_variable_declaration().is_none());
        assert!(views.take_edit_actions().is_empty());
    }
}
