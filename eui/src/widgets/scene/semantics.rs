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

    fn scroll_semantics_into_view(
        &mut self,
        target: WidgetId,
        path: &[WidgetId],
        frame: &mut UiFrame,
    ) {
        for len in (1..=path.len()).rev() {
            let Some(tree) = self.build_semantics_tree() else {
                return;
            };
            let (Some(node), Some(parent)) = (tree.find(target), tree.find(path[len - 1])) else {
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
                frame.event_paint_requested = true;
            }
        }
    }

    pub(super) fn dispatch_accessibility(
        &mut self,
        request: &SemanticsActionRequest,
        frame: &mut UiFrame,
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
        self.dispatch_resolved_accessibility(request, &node, &path, None, frame, announced_focus);
    }

    pub(super) fn dispatch_resolved_accessibility(
        &mut self,
        request: &SemanticsActionRequest,
        node: &SemanticsNode,
        path: &[WidgetId],
        bounded_slots: Option<&[usize]>,
        frame: &mut UiFrame,
        announced_focus: &mut Option<WidgetId>,
    ) -> bool {
        // An embedded scene may expose virtual descendants whose actual scroll owner lives
        // inside that scene. Give the retained owner the same semantic action first; ordinary
        // virtual rows that do not handle it keep the existing outer ancestor-scroll behavior.
        if request.target != node.owner && request.action == SemanticsAction::ScrollIntoView {
            let output =
                visit_semantics_widget_mut(self.root.as_mut(), path, bounded_slots, |widget| {
                    widget.perform_semantics_action(request.target, &request.action)
                })
                .flatten();
            if let Some(output) = output {
                merge_widget_update(frame, output, node.owner);
                frame.event_paint_requested = true;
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
            if let Some(slots) = bounded_slots {
                self.scroll_bounded_semantics_into_view(slots, frame);
            } else {
                self.scroll_semantics_into_view(request.target, path, frame);
            }
            if request.action == SemanticsAction::ScrollIntoView {
                return true;
            }
        }
        let preserve_activation = request.action == SemanticsAction::Activate
            && preserves_activation_focus(&self.widget_index, &path);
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
            frame.event_focus_request = Some(node.owner);
            self.dirty |= commit_event_focus_request(
                self.root.as_mut(),
                &self.widget_index,
                &mut self.focus,
                self.window_focused,
                announced_focus,
                frame,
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
            merge_widget_update(frame, output, node.owner);
            if let Some(target) = redirected_focus.filter(|_| !preserve_activation) {
                // Enabling a retained input and focusing it is one semantic action.
                self.rebuild_widget_index();
                frame.event_focus_request = self
                    .widget_index
                    .active_path(target)
                    .filter(|target_path| target_path.starts_with(&path))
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
                        merge_widget_update(frame, output, path[len - 1]);
                    }
                }
            }

            frame.event_paint_requested = true;
            self.dirty = true;
        } else if request.target == node.owner && request.action == SemanticsAction::Activate {
            frame.semantic_activation_target = Some(node.owner);
            let before_events = frame.ui_events.len();
            let handled = dispatch_event_along_path(
                self.root.as_mut(),
                &path,
                &UiEvent {
                    target: node.owner,
                    kind: UiEventKind::Key(super::super::widget::UiKeyEvent {
                        key: super::super::widget::UiKey::Enter,
                        repeat_count: 1,
                        modifiers: Default::default(),
                    }),
                },
                frame,
            );
            frame.semantic_activation_target = None;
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
        translate_virtual(child, translation, node.enabled, owner_focused);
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
        fn is_dirty(&self) -> bool {
            false
        }
        fn mark_clean(&mut self) {}
        fn is_focusable(&self) -> bool {
            true
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.child);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.child);
        }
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
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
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
        fn is_dirty(&self) -> bool {
            false
        }
        fn mark_clean(&mut self) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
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

    // This ancestor intentionally implements only the old edit hook. A clear
    // must continue to notify it through the new hook's default implementation.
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
        fn is_dirty(&self) -> bool {
            self.child.is_dirty()
        }
        fn mark_clean(&mut self) {
            self.child.mark_clean();
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.child);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.child);
        }
        fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
            self.edited.borrow_mut().push(source);
            WidgetUpdate::default()
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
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
        fn is_dirty(&self) -> bool {
            self.child.is_dirty()
        }
        fn mark_clean(&mut self) {
            self.child.mark_clean();
        }
        fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
            visitor(&self.child);
        }
        fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
            visitor(&mut self.child);
        }
        fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
            self.edited.borrow_mut().push(source);
            WidgetUpdate::default()
        }
        fn descendant_semantics_cleared(&mut self, source: WidgetId) -> WidgetUpdate {
            self.cleared.borrow_mut().push(source);
            WidgetUpdate::default()
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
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
}
