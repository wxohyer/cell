use super::*;
use crate::{SemanticsAction, SemanticsActionKind, SemanticsActionRequest};

impl UiScene {
    pub(super) fn build_semantics_tree(&self) -> Option<SemanticsNode> {
        let scope = self
            .focus
            .active_scope()
            .and_then(|owner| self.widget_index.active_path(owner));
        build_tree(
            self.root(),
            self.window_focused.then(|| self.focused_widget()).flatten(),
            true,
            Vec2::ZERO,
            scope,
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
        if matches!(
            request.action,
            SemanticsAction::ScrollIntoView | SemanticsAction::Focus | SemanticsAction::Activate
        ) {
            self.scroll_semantics_into_view(request.target, &path, frame);
            if request.action == SemanticsAction::ScrollIntoView {
                return;
            }
        }
        if matches!(
            request.action,
            SemanticsAction::Focus
                | SemanticsAction::Activate
                | SemanticsAction::SetValue(_)
                | SemanticsAction::SetTextSelection { .. }
        ) {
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
        let output = visit_widget_mut_on_path(self.root.as_mut(), &path, |widget| {
            widget.perform_semantics_action(request.target, &request.action)
        })
        .flatten();
        if let Some(output) = output {
            merge_widget_update(frame, output, node.owner);
            if matches!(request.action, SemanticsAction::SetValue(_)) {
                for len in (1..path.len()).rev() {
                    if let Some(output) =
                        visit_widget_mut_on_path(self.root.as_mut(), &path[..len], |widget| {
                            widget.descendant_semantics_edited(node.owner)
                        })
                    {
                        merge_widget_update(frame, output, path[len - 1]);
                    }
                }
            }

            frame.event_paint_requested = true;
            self.dirty = true;
        } else if request.target == node.owner && request.action == SemanticsAction::Activate {
            dispatch_event_along_path(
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
        }
    }
}

fn build_tree(
    widget: &dyn Widget,
    focused: Option<WidgetId>,
    ancestors_enabled: bool,
    translation: Vec2,
    scope_path: Option<&[WidgetId]>,
) -> Option<SemanticsNode> {
    let mut state = widget.widget_state();
    if !state.visibility.is_visible() {
        return None;
    }
    state.enabled &= ancestors_enabled;
    let scope_path = scope_path.filter(|path| path.last() != Some(&state.id));
    let mut children = if scope_path.is_none() {
        widget.semantics_children()
    } else {
        Vec::new()
    };
    for child in &mut children {
        translate_virtual(child, translation, state.enabled, focused == Some(state.id));
    }
    let child_translation = translation + widget.children_translation();
    widget.visit_children(&mut |child| {
        if scope_path.is_none_or(|path| path.contains(&child.id()))
            && let Some(child) =
                build_tree(child, focused, state.enabled, child_translation, scope_path)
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
