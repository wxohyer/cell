use super::*;
use crate::{SemanticsAction, SemanticsActionKind, SemanticsActionRequest, UiActionKind};

impl UiScene {
    pub(super) fn build_semantics_tree(&self) -> Option<SemanticsNode> {
        let scope_paths = self.focus.active_roots().map(|roots| {
            roots
                .iter()
                .filter_map(|root| self.widget_index.active_path(*root))
                .collect::<Vec<_>>()
        });
        build_tree(
            self.root(),
            self.window_focused.then(|| self.focused_widget()).flatten(),
            true,
            Vec2::ZERO,
            scope_paths.as_deref(),
        )
    }

    pub(super) fn collect_matching_semantics(
        &self,
        node: &SemanticsNode,
        query: &crate::SemanticsQuery<'_>,
        out: &mut Vec<SemanticsNode>,
    ) {
        let test_id_ok = query
            .test_id
            .is_none_or(|expected| self.test_id_for(node.id) == Some(expected));
        let role_ok = query
            .role
            .is_none_or(|expected| node.semantics.role == expected);
        let label_ok = query.label_contains.is_none_or(|needle| {
            node.semantics
                .label
                .as_deref()
                .is_some_and(|label| label.contains(needle))
        });
        let value_ok = query
            .value_equals
            .is_none_or(|expected| node.semantics.value.as_deref() == Some(expected));
        let enabled_ok = !query.enabled_only || node.enabled;
        if test_id_ok && role_ok && label_ok && value_ok && enabled_ok {
            out.push(node.clone());
        }
        for child in &node.children {
            self.collect_matching_semantics(child, query, out);
        }
    }

    pub(super) fn semantics_node_to_json(&self, node: &SemanticsNode) -> serde_json::Value {
        let actions = node
            .semantics
            .actions
            .iter()
            .map(|action| format!("{action:?}"))
            .collect::<Vec<_>>();
        let children = node
            .children
            .iter()
            .map(|child| self.semantics_node_to_json(child))
            .collect::<Vec<_>>();
        serde_json::json!({
            "id": node.id.to_string(),
            "test_id": self.test_id_for(node.id),
            "role": format!("{:?}", node.semantics.role),
            "label": node.semantics.label,
            "description": node.semantics.description,
            "value": node.semantics.value,
            "checked": node.semantics.checked.map(|checked| format!("{checked:?}")),
            "selected": node.semantics.selected,
            "expanded": node.semantics.expanded,
            "read_only": node.semantics.read_only,
            "enabled": node.enabled,
            "focused": node.focused,
            "clips_children": node.clips_children,
            "bounds": {
                "x": node.bounds.min.x,
                "y": node.bounds.min.y,
                "width": node.bounds.width(),
                "height": node.bounds.height(),
            },
            "actions": actions,
            "children": children,
        })
    }

    fn scroll_semantics_into_view(
        &mut self,
        target: WidgetId,
        path: &[WidgetId],
        _frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        let mut tree = self.build_semantics_tree();
        for len in (1..=path.len()).rev() {
            let ancestor_has_clip = visit_widget_on_path(self.root(), &path[..len], |widget| {
                widget.hit_test_children_clip().is_some()
            })
            .unwrap_or(false);
            if !ancestor_has_clip {
                continue;
            }
            let Some(current_tree) = tree.as_ref() else {
                return;
            };
            let (Some(node), Some(parent)) =
                (current_tree.find(target), current_tree.find(path[len - 1]))
            else {
                continue;
            };
            let target_bounds = node.bounds;
            let parent_origin = parent.bounds.min;
            let changed = visit_widget_mut_on_path(self.root.as_mut(), &path[..len], |widget| {
                let Some(clip) = widget.hit_test_children_clip() else {
                    return false;
                };
                let clip = translated(clip, parent_origin - widget.bounds().min);
                let axis = |min: f32, max: f32, clip_min: f32, clip_max: f32| {
                    if min < clip_min {
                        min - clip_min
                    } else if max > clip_max {
                        max - clip_max
                    } else {
                        0.0
                    }
                };
                widget.handle_scroll(Vec2::new(
                    axis(
                        target_bounds.min.x,
                        target_bounds.max.x,
                        clip.min.x,
                        clip.max.x,
                    ),
                    axis(
                        target_bounds.min.y,
                        target_bounds.max.y,
                        clip.min.y,
                        clip.max.y,
                    ),
                ))
            })
            .unwrap_or(false);
            if changed {
                self.dirty = true;
                scratch.event_paint_requested = true;
                tree = self.build_semantics_tree();
            }
        }
    }

    pub(super) fn dispatch_accessibility(
        &mut self,
        request: &SemanticsActionRequest,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
        announced_focus: &mut Option<WidgetId>,
    ) {
        let Some(node) = self
            .build_semantics_tree()
            .and_then(|tree| tree.find(request.target).cloned())
        else {
            return;
        };
        if !node.enabled || !node.semantics.actions.contains(&request.action.kind()) {
            return;
        }
        let Some(path) = self.widget_index.active_path(node.owner).map(<[_]>::to_vec) else {
            return;
        };
        if !self.focus.accepts_path(&path) {
            return;
        }
        self.dispatch_resolved_accessibility(
            request,
            &node,
            &path,
            None,
            frame,
            scratch,
            announced_focus,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_resolved_accessibility(
        &mut self,
        request: &SemanticsActionRequest,
        node: &SemanticsNode,
        path: &[WidgetId],
        bounded_route: Option<super::bounded_semantics::BoundedRoute<'_>>,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
        announced_focus: &mut Option<WidgetId>,
    ) -> bool {
        let bounded_slots = bounded_route.as_ref().map(|route| route.slots);
        // 嵌入场景可暴露虚拟后代，其实际滚动拥有者位于内部场景。
        // 先把相同语义动作交给保留拥有者；不处理该动作的普通虚拟行
        // 继续使用原来的外层祖先滚动行为。
        if request.target != node.owner && request.action == SemanticsAction::ScrollIntoView {
            let output =
                visit_semantics_widget_mut(self.root.as_mut(), path, bounded_slots, |widget| {
                    widget.perform_semantics_action(request.target, &request.action)
                })
                .flatten();
            if let Some(output) = output {
                merge_widget_update(frame, scratch, output, node.owner);
                scratch.event_paint_requested = true;
                self.dirty = true;
                return true;
            }
        }
        if matches!(
            request.action,
            SemanticsAction::ScrollIntoView
                | SemanticsAction::Focus
                | SemanticsAction::Activate
                | SemanticsAction::ShowContextMenu
        ) {
            if let Some(route) = &bounded_route {
                self.scroll_bounded_semantics_into_view(route, scratch);
            } else {
                self.scroll_semantics_into_view(request.target, path, frame, scratch);
            }
            if request.action == SemanticsAction::ScrollIntoView {
                return true;
            }
        }
        let preserve_activation = request.action == SemanticsAction::Activate
            && preserves_activation_focus(&self.widget_index, path);
        let redirected_focus =
            visit_semantics_widget_mut(self.root.as_mut(), path, bounded_slots, |widget| {
                widget.semantics_focus_target()
            })
            .flatten();
        if matches!(
            request.action,
            SemanticsAction::Focus
                | SemanticsAction::Activate
                | SemanticsAction::SetValue(_)
                | SemanticsAction::SetTextSelection { .. }
        ) && redirected_focus.is_none()
            && !preserve_activation
        {
            scratch.event_focus_request = Some(node.owner);
            self.dirty |= commit_event_focus_request(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.focus,
                self.window_focused,
                announced_focus,
                frame,
                scratch,
            );
        }
        let output =
            visit_semantics_widget_mut(self.root.as_mut(), path, bounded_slots, |widget| {
                widget.perform_semantics_action(request.target, &request.action)
            })
            .flatten();
        if let Some(output) = output {
            let mut output = output;
            let descendant_cleared = output
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Cleared);
            let descendant_value_edited = matches!(request.action, SemanticsAction::SetValue(_))
                || output.actions.iter().any(|action| {
                    matches!(
                        action.kind,
                        UiActionKind::ValueChanged
                            | UiActionKind::SelectionChanged
                            | UiActionKind::Cleared
                    )
                });
            if preserve_activation {
                output.focus_requested = false;
            }
            merge_widget_update(frame, scratch, output, node.owner);
            if let Some(target) = redirected_focus.filter(|_| !preserve_activation) {
                // 启用保留输入并聚焦它构成同一个语义动作。
                self.rebuild_widget_index();
                scratch.event_focus_request = self
                    .widget_index
                    .active_path(target)
                    .filter(|target_path| target_path.starts_with(path))
                    .filter(|target_path| self.focus.accepts_path(target_path))
                    .and_then(|_| self.widget_index.active_state(target))
                    .filter(|state| state.accepts_programmatic_focus())
                    .map(|_| target);
            }

            if descendant_value_edited {
                for len in (1..path.len()).rev() {
                    if let Some(output) = visit_semantics_widget_mut(
                        self.root.as_mut(),
                        &path[..len],
                        bounded_slots.map(|slots| &slots[..len - 1]),
                        |widget| {
                            if descendant_cleared {
                                widget.descendant_semantics_cleared(node.owner)
                            } else {
                                widget.descendant_semantics_edited(node.owner)
                            }
                        },
                    ) {
                        merge_widget_update(frame, scratch, output, path[len - 1]);
                    }
                }
            }

            scratch.event_paint_requested = true;
            self.dirty = true;
        } else if request.target == node.owner && request.action == SemanticsAction::Activate {
            scratch.semantic_activation_target = Some(node.owner);
            let before_events = frame.ui_events.len();
            let handled = dispatch_event_along_path(
                self.root.as_mut(),
                path,
                &UiEvent {
                    target: node.owner,
                    kind: UiEventKind::Key(super::super::widget::UiKeyEvent {
                        key: super::super::widget::UiKey::Enter,
                        repeat_count: 1,
                        modifiers: Default::default(),
                    }),
                },
                frame,
                scratch,
            );
            scratch.semantic_activation_target = None;
            return handled
                && frame.ui_events[before_events..].iter().any(|event| {
                    event.widget == node.owner
                        && event.phase == UiEventPhase::Target
                        && event.propagation_stopped
                });
        } else {
            return request.action == SemanticsAction::Focus;
        }
        true
    }
}

fn build_tree(
    widget: &dyn Widget,
    focused: Option<WidgetId>,
    ancestors_enabled: bool,
    translation: Vec2,
    scope_paths: Option<&[&[WidgetId]]>,
) -> Option<SemanticsNode> {
    let mut state = widget.widget_state();
    if !state.visibility.is_visible() {
        return None;
    }
    state.enabled &= ancestors_enabled;
    let scope_paths =
        scope_paths.filter(|paths| !paths.iter().any(|path| path.last() == Some(&state.id)));
    let mut children = if scope_paths.is_none() {
        widget.semantics_children()
    } else {
        Vec::new()
    };
    for child in &mut children {
        translate_virtual(child, translation, state.enabled, focused == Some(state.id));
    }
    let child_translation = translation + widget.children_translation();
    widget.visit_children(&mut |child| {
        if scope_paths.is_none_or(|paths| paths.iter().any(|path| path.contains(&child.id())))
            && let Some(child) = build_tree(
                child,
                focused,
                state.enabled,
                child_translation,
                scope_paths,
            )
        {
            children.push(child);
        }
    });
    if state.focus_policy.accepts_programmatic()
        && !state
            .semantics
            .actions
            .contains(&SemanticsActionKind::Focus)
    {
        state.semantics.actions.push(SemanticsActionKind::Focus);
    }
    state
        .semantics
        .actions
        .push(SemanticsActionKind::ScrollIntoView);
    let virtual_focused = children
        .iter()
        .any(|child| child.owner == state.id && has_focus(child));
    Some(SemanticsNode {
        id: state.id,
        owner: state.id,
        clips_children: widget.hit_test_children_clip().is_some(),
        bounds: translated(state.bounds, translation),
        enabled: state.enabled,
        focused: state.enabled && focused == Some(state.id) && !virtual_focused,
        semantics: state.semantics,
        children,
    })
}
fn has_focus(node: &SemanticsNode) -> bool {
    node.focused || node.children.iter().any(has_focus)
}
fn translated(rect: Rect, delta: Vec2) -> Rect {
    Rect::from_min_max(rect.min + delta, rect.max + delta)
}
fn translate_virtual(
    node: &mut SemanticsNode,
    translation: Vec2,
    enabled: bool,
    owner_focused: bool,
) {
    node.semantics
        .actions
        .push(SemanticsActionKind::ScrollIntoView);
    node.bounds = translated(node.bounds, translation);
    node.enabled &= enabled;
    node.focused &= owner_focused && node.enabled;
    for child in &mut node.children {
        // 虚拟层级表达语义关系，不是保留 Widget 的输入祖先链。
        // 条目禁用是否传递由 owner 的条目模型决定；这里只统一施加真实 owner
        // 及其结构祖先的硬门禁，避免禁用 Tree 父条目改变启用子条目的能力。
        translate_virtual(child, translation, enabled, owner_focused);
    }
}

#[cfg(test)]
mod redirect_tests {
    use crate::*;
    use math::{Rect, Vec2};

    struct RedirectOwner {
        id: WidgetId,
        child: TextInput,
        target: WidgetId,
        enable_child: bool,
        bounds: Rect,
    }
    impl Widget for RedirectOwner {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(200., 40.)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
            self.child.layout(origin, size);
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, _: &mut Renderer) {}
        fn mark_clean(&mut self) {}
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.child);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.child);
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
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
                ..crate::widgets::widget::WidgetPolicy::DEFAULT
            }
        }
        fn as_bounded_semantics(
            &self,
        ) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
            Some(self)
        }
        fn as_bounded_semantics_mut(
            &mut self,
        ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
            Some(self)
        }
    }

    impl crate::widgets::widget::BoundedSemanticsWidget for RedirectOwner {
        fn semantics(&self) -> WidgetSemantics {
            WidgetSemantics {
                actions: vec![SemanticsActionKind::Activate],
                ..Default::default()
            }
        }
        fn semantics_focus_target(&self) -> Option<WidgetId> {
            Some(self.target)
        }
        fn perform_semantics_action(
            &mut self,
            _: WidgetId,
            _: &SemanticsAction,
        ) -> Option<WidgetUpdate> {
            self.child.set_enabled(self.enable_child);
            Some(WidgetUpdate {
                focus_requested: true,
                layout_requested: true,
                ..Default::default()
            })
        }
    }
    #[test]
    fn semantic_focus_redirect_accepts_enabled_descendant_and_rejects_disabled_or_unrelated() {
        for mode in 0..3 {
            let mut child = TextInput::new();
            child.set_enabled(false);
            let child_id = child.id();
            let sibling = Button::new("Unrelated");
            let sibling_id = sibling.id();
            let owner = RedirectOwner {
                id: WidgetId::new_v4(),
                child,
                target: if mode == 2 { sibling_id } else { child_id },
                enable_child: mode != 1,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            };
            let owner_id = owner.id;
            let mut root = Panel::new();
            root.push(owner);
            root.push(sibling);
            let mut runtime = UiRuntime::new(UiScene::new(root));
            runtime.update(Vec2::new(400., 200.));
            runtime.perform_semantics_action(SemanticsActionRequest {
                target: owner_id,
                action: SemanticsAction::Activate,
            });
            runtime.update(Vec2::new(400., 200.));
            assert_eq!(
                runtime.scene().focused_widget(),
                if mode == 0 { Some(child_id) } else { None }
            );
        }
    }
}

#[cfg(test)]
mod embedded_scroll_tests {
    use crate::*;
    use math::{Rect, Vec2};
    use std::{cell::Cell, rc::Rc};
    struct Owner {
        id: WidgetId,
        target: WidgetId,
        bounds: Rect,
        handles: bool,
        delegated: Rc<Cell<usize>>,
        outer: Rc<Cell<usize>>,
    }
    impl Widget for Owner {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(100., 80.)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn render(&self, _: &mut Renderer) {}
        fn mark_clean(&mut self) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if false {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
        fn as_bounded_semantics(
            &self,
        ) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
            Some(self)
        }
        fn as_bounded_semantics_mut(
            &mut self,
        ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
            Some(self)
        }
        fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
            Some(self)
        }
        fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
            Some(self)
        }
    }

    impl crate::widgets::widget::BoundedSemanticsWidget for Owner {
        fn semantics_children(&self) -> Vec<SemanticsNode> {
            vec![SemanticsNode {
                id: self.target,
                owner: self.id,
                clips_children: false,
                bounds: Rect::from_min_max(Vec2::new(0., 200.), Vec2::new(80., 220.)),
                enabled: true,
                focused: false,
                semantics: WidgetSemantics {
                    role: SemanticsRole::Text,
                    actions: vec![SemanticsActionKind::ScrollIntoView],
                    ..Default::default()
                },
                children: vec![],
            }]
        }
        fn perform_semantics_action(
            &mut self,
            target: WidgetId,
            action: &SemanticsAction,
        ) -> Option<WidgetUpdate> {
            if self.handles && target == self.target && *action == SemanticsAction::ScrollIntoView {
                self.delegated.set(self.delegated.get() + 1);
                Some(Default::default())
            } else {
                None
            }
        }
    }

    impl crate::widgets::widget::WidgetSurface for Owner {
        fn hit_test_children_clip(&self) -> Option<Rect> {
            Some(self.bounds)
        }
        fn handle_scroll(&mut self, delta: Vec2) -> bool {
            if delta != Vec2::ZERO {
                self.outer.set(self.outer.get() + 1);
                true
            } else {
                false
            }
        }
    }
    #[test]
    fn virtual_scroll_delegates_to_embedded_owner_or_preserves_outer_fallback() {
        for handles in [true, false] {
            let id = WidgetId::new_v4();
            let target = virtual_semantics_id(id, "inner");
            let delegated = Rc::new(Cell::new(0));
            let outer = Rc::new(Cell::new(0));
            let mut scene = UiScene::new(Owner {
                id,
                target,
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                handles,
                delegated: delegated.clone(),
                outer: outer.clone(),
            });
            scene.update(Vec2::new(100., 80.), UiInput::default());
            scene.update_with_semantics_action(
                Vec2::new(100., 80.),
                UiInput::default(),
                SemanticsActionRequest {
                    target,
                    action: SemanticsAction::ScrollIntoView,
                },
            );
            assert_eq!(delegated.get(), usize::from(handles));
            assert_eq!(outer.get(), usize::from(!handles));
        }
    }
}

fn visit_semantics_widget_mut<R>(
    root: &mut dyn Widget,
    path: &[WidgetId],
    slots: Option<&[usize]>,
    visitor: impl FnOnce(&mut dyn Widget) -> R,
) -> Option<R> {
    match slots {
        Some(slots) => super::bounded_semantics::at_slots_mut(root, slots)
            .filter(|widget| path.last() == Some(&widget.id()))
            .map(visitor),
        None => visit_widget_mut_on_path(root, path, visitor),
    }
}

#[cfg(test)]
mod descendant_clear_tests {
    use crate::*;
    use math::{Rect, Vec2};
    use std::{cell::RefCell, rc::Rc};

    // 此祖先有意只实现旧编辑钩子；
    // 清除仍须经新钩子的默认实现通知它。
    struct LegacyOwner {
        id: WidgetId,
        child: TextInput,
        edited: Rc<RefCell<Vec<WidgetId>>>,
    }
    impl Widget for LegacyOwner {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(200.0, 40.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.child.layout(origin, size);
        }
        fn bounds(&self) -> Rect {
            self.child.bounds()
        }
        fn render(&self, _: &mut Renderer) {}
        fn mark_clean(&mut self) {
            self.child.mark_clean();
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.child);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.child);
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if self.child.is_dirty() {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
        fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
            Some(self)
        }
        fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
            Some(self)
        }
    }

    impl crate::widgets::widget::ClipboardWidget for LegacyOwner {
        fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
            self.edited.borrow_mut().push(source);
            WidgetUpdate::default()
        }
    }
    struct ClearAwareOwner {
        id: WidgetId,
        child: LegacyOwner,
        edited: Rc<RefCell<Vec<WidgetId>>>,
        cleared: Rc<RefCell<Vec<WidgetId>>>,
    }
    impl Widget for ClearAwareOwner {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            self.child.preferred_size()
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.child.layout(origin, size);
        }
        fn bounds(&self) -> Rect {
            self.child.bounds()
        }
        fn render(&self, _: &mut Renderer) {}
        fn mark_clean(&mut self) {
            self.child.mark_clean();
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.child);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.child);
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if self.child.is_dirty() {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
        fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
            Some(self)
        }
        fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
            Some(self)
        }
    }

    impl crate::widgets::widget::ClipboardWidget for ClearAwareOwner {
        fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
            self.edited.borrow_mut().push(source);
            WidgetUpdate::default()
        }
        fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
            self.cleared.borrow_mut().push(source);
            WidgetUpdate::default()
        }
    }

    #[test]
    fn semantic_descendant_clear_preserves_intent_and_legacy_notification_once() {
        run(true);
    }
    #[test]
    fn semantic_descendant_empty_set_value_keeps_edit_intent() {
        run(false);
    }
    fn run(clear: bool) {
        let legacy_edits = Rc::new(RefCell::new(Vec::new()));
        let aware_edits = Rc::new(RefCell::new(Vec::new()));
        let aware_clears = Rc::new(RefCell::new(Vec::new()));
        let mut input = TextInput::new();
        input.set_text("12:34:56");
        input.set_allow_clear(true);
        let input_id = input.id();
        let mut scene = UiScene::new(ClearAwareOwner {
            id: WidgetId::new_v4(),
            child: LegacyOwner {
                id: WidgetId::new_v4(),
                child: input,
                edited: legacy_edits.clone(),
            },
            edited: aware_edits.clone(),
            cleared: aware_clears.clone(),
        });
        let size = Vec2::new(300.0, 100.0);
        scene.update(size, UiInput::default());
        let clear_id = scene
            .widget(input_id)
            .unwrap()
            .semantics_children()
            .into_iter()
            .find(|node| node.semantics.label.as_deref() == Some("清除文本"))
            .expect("real TextInput exposes its clear decoration")
            .id;
        let frame = scene.update_with_semantics_action(
            size,
            UiInput::default(),
            SemanticsActionRequest {
                target: if clear { clear_id } else { input_id },
                action: if clear {
                    SemanticsAction::Activate
                } else {
                    SemanticsAction::SetValue(String::new())
                },
            },
        );
        assert_eq!(
            scene
                .widget(input_id)
                .unwrap()
                .as_any()
                .downcast_ref::<TextInput>()
                .unwrap()
                .text(),
            ""
        );
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == input_id && action.kind == UiActionKind::Cleared)
                .count(),
            usize::from(clear)
        );
        let expected_source = [input_id];
        assert_eq!(&*legacy_edits.borrow(), &expected_source);
        assert_eq!(
            &*aware_edits.borrow(),
            if clear { &[][..] } else { &expected_source[..] }
        );
        assert_eq!(
            &*aware_clears.borrow(),
            if clear { &expected_source[..] } else { &[][..] }
        );
    }

    #[test]
    fn test_id_selectors_and_json_dump_reflect_declarative_ids() {
        use crate::declarative::{DeclarativeUi, WidgetFactoryRegistry};
        use crate::font::FontAtlas;
        let xml = r#"<VBox id="root_box"><Button id="ok_btn" text="确认"/><Label id="hint">提示</Label></VBox>"#;
        let registry = WidgetFactoryRegistry::new();
        let mut ui = DeclarativeUi::new(
            xml,
            "",
            &registry,
            std::collections::BTreeMap::new(),
            math::Color32::from_rgb(16, 18, 24),
            FontAtlas::default(),
        )
        .unwrap();
        ui.runtime_mut().update(Vec2::new(320.0, 200.0));

        let ok_id = ui.output().id("ok_btn").unwrap();
        assert_eq!(ui.runtime().widget_by_test_id("ok_btn"), Some(ok_id));
        let ok_node = ui
            .runtime()
            .find_semantics_by_test_id("ok_btn")
            .expect("ok_btn should appear in semantics tree");
        assert_eq!(ok_node.id, ok_id);
        assert_eq!(ok_node.semantics.role, SemanticsRole::Button);

        let buttons = ui.runtime().query_semantics(&crate::SemanticsQuery {
            role: Some(SemanticsRole::Button),
            label_contains: Some("确"),
            enabled_only: true,
            ..Default::default()
        });
        assert_eq!(buttons.len(), 1);
        assert_eq!(buttons[0].id, ok_id);

        let json = ui
            .runtime()
            .dump_semantics_json()
            .expect("semantics json should be present");
        let serialized = json.to_string();
        assert!(serialized.contains("\"test_id\":\"ok_btn\""));
        assert!(serialized.contains("\"test_id\":\"root_box\""));

        // Registry agent schema & markdown export include core widgets.
        let schema = registry.export_agent_schema_json();
        assert!(schema["widget_count"].as_u64().unwrap_or(0) >= 50);
        let md = registry.export_agent_markdown();
        assert!(md.contains("| `Button` |"));
        assert!(md.contains("| `TextInput` |"));
    }
}
