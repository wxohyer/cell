//! Budgeted subtree resolution. Never invokes a widget's allocating legacy tree API.
use super::*;
use crate::{
    BoundedSemanticsNode, BoundedSemanticsSnapshot, SemanticsBudget, SemanticsLimits,
    SemanticsSnapshotError as Error,
};

#[derive(Clone, Copy)]
struct Inherited {
    enabled: bool,
    translation: Vec2,
    clip: Option<Rect>,
}
fn finite(rect: Rect) -> bool {
    [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
        .into_iter()
        .all(f32::is_finite)
}
fn shifted(rect: Rect, translation: Vec2) -> Result<Rect, Error> {
    let rect = Rect::from_min_max(rect.min + translation, rect.max + translation);
    if finite(rect) {
        Ok(rect)
    } else {
        Err(Error::InvalidGeometry)
    }
}
fn clipped(a: Option<Rect>, b: Rect) -> Rect {
    match a {
        None => b,
        Some(a) => {
            let min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
            let max = Vec2::new(
                a.max.x.min(b.max.x).max(min.x),
                a.max.y.min(b.max.y).max(min.y),
            );
            Rect::from_min_max(min, max)
        }
    }
}
fn descend(widget: &dyn Widget, slot: usize, inherited: Inherited) -> Result<Inherited, Error> {
    if !widget.visibility().is_visible() {
        return Err(Error::RootUnavailable);
    }
    let mut clip = widget
        .hit_test_children_clip()
        .map(|clip| shifted(clip, inherited.translation))
        .transpose()?
        .map(|clip| clipped(inherited.clip, clip))
        .or(inherited.clip);
    if let Some(extra) = widget.bounded_semantics_child_clip(slot) {
        clip = Some(clipped(clip, shifted(extra, inherited.translation)?));
    }
    let translation = inherited.translation + widget.children_translation();
    if !translation.x.is_finite() || !translation.y.is_finite() {
        return Err(Error::InvalidGeometry);
    }
    Ok(Inherited {
        enabled: inherited.enabled && widget.is_enabled(),
        translation,
        clip,
    })
}
fn children(widget: &dyn Widget, budget: &mut SemanticsBudget) -> Result<usize, Error> {
    let count = widget
        .bounded_semantics_child_count()
        .ok_or(Error::UnsupportedWidget)?;
    SemanticsBudget::reserve(&mut budget.children, count, budget.limits.scanned_children)?;
    Ok(count)
}
impl UiScene {
    /// Reads a known active widget through bounded structural indices only.
    /// This does not inspect its semantics or repair a dirty/global index.
    pub fn with_widget_bounded<R>(
        &self,
        id: WidgetId,
        limits: SemanticsLimits,
        visitor: impl FnOnce(&dyn Widget) -> R,
    ) -> Result<R, Error> {
        limits.validate()?;
        if self.widget_index_dirty {
            return Err(Error::RootUnavailable);
        }
        let path = self
            .widget_index
            .active_path(id)
            .ok_or(Error::RootUnavailable)?;
        if path.len() > limits.depth
            || self
                .focus
                .active_roots()
                .is_some_and(|roots| roots.len() > limits.depth)
        {
            return Err(Error::BudgetExceeded);
        }
        if !self.focus.accepts_path(path) {
            return Err(Error::FocusScopeBlocked);
        }
        let mut budget = SemanticsBudget::new(limits);
        let edges = self.bounded_path_edges(path, &mut budget)?;
        SemanticsBudget::reserve(&mut budget.children, edges.len(), limits.scanned_children)?;
        let mut widget = self.root();
        for (parent, child, slot) in edges {
            if widget.id() != parent || !widget.visibility().is_visible() {
                return Err(Error::RootUnavailable);
            }
            widget = widget
                .bounded_semantics_child(slot)
                .ok_or(Error::UnsupportedWidget)?;
            if widget.id() != child {
                return Err(Error::RootUnavailable);
            }
        }
        if !widget.visibility().is_visible() {
            return Err(Error::RootUnavailable);
        }
        Ok(visitor(widget))
    }

    /// A complete, bounded observation of an explicitly registered retained root.
    /// An incomplete/dirty index or unsupported widget fails closed; this method
    /// never repairs the index by traversing an arbitrary entire widget tree.
    pub fn semantics_subtree_bounded(
        &self,
        root: WidgetId,
        limits: SemanticsLimits,
    ) -> Result<BoundedSemanticsSnapshot, Error> {
        self.semantics_subtree_with_budget(root, &mut SemanticsBudget::new(limits))
    }
    fn semantics_subtree_with_budget(
        &self,
        root: WidgetId,
        budget: &mut SemanticsBudget,
    ) -> Result<BoundedSemanticsSnapshot, Error> {
        let limits = budget.limits;
        limits.validate()?;
        if self.widget_index_dirty {
            return Err(Error::RootUnavailable);
        }
        let path = self
            .widget_index
            .active_path(root)
            .ok_or(Error::RootUnavailable)?;
        if path.len() > limits.depth || path.is_empty() {
            return Err(Error::BudgetExceeded);
        }
        if self
            .focus
            .active_roots()
            .is_some_and(|roots| roots.len() > limits.depth)
        {
            return Err(Error::BudgetExceeded);
        }
        if !self.focus.accepts_path(path) {
            return Err(Error::FocusScopeBlocked);
        }
        let mut inherited = Inherited {
            enabled: true,
            translation: Vec2::ZERO,
            clip: None,
        };
        let mut widget = self.root();
        let mut slots = Vec::new();
        if path[0] != widget.id() {
            return Err(Error::RootUnavailable);
        }
        for id in &path[1..] {
            let count = children(widget, budget)?;
            let mut selected = None;
            for index in 0..count {
                let Some(child) = widget.bounded_semantics_child(index) else {
                    continue;
                };
                if child.id() == *id {
                    selected = Some((index, child));
                    break;
                }
            }
            let (index, child) = selected.ok_or(Error::RootUnavailable)?;
            inherited = descend(widget, index, inherited)?;
            slots.push(index);
            widget = child;
        }
        if !widget.visibility().is_visible() {
            return Err(Error::RootUnavailable);
        }
        let mut result = BoundedSemanticsSnapshot {
            root,
            window_focused: self.window_focused,
            nodes: Vec::new(),
            options: Vec::new(),
            paths: Vec::new(),
        };
        collect(
            widget,
            None,
            inherited,
            self.window_focused.then(|| self.focused_widget()).flatten(),
            &mut slots,
            budget,
            &mut result,
        )?;
        Ok(result)
    }
}
fn collect(
    widget: &dyn Widget,
    parent: Option<WidgetId>,
    inherited: Inherited,
    focused: Option<WidgetId>,
    slots: &mut Vec<usize>,
    budget: &mut SemanticsBudget,
    result: &mut BoundedSemanticsSnapshot,
) -> Result<(), Error> {
    if !widget.visibility().is_visible() {
        return Ok(());
    }
    if slots.len() >= budget.limits.depth {
        return Err(Error::BudgetExceeded);
    }
    budget.node()?;
    let id = widget.id();
    if result.nodes.iter().any(|node| node.id == id) {
        return Err(Error::RootUnavailable);
    }
    let mut semantics = widget.bounded_semantics(budget)?;
    if semantics.sensitive {
        semantics.value = None;
        semantics.text_selection = None;
    }
    if widget.focus_policy().accepts_programmatic()
        && !semantics
            .actions
            .contains(&crate::SemanticsActionKind::Focus)
    {
        semantics.actions.push(crate::SemanticsActionKind::Focus);
    }
    semantics
        .actions
        .push(crate::SemanticsActionKind::ScrollIntoView);
    let enabled = inherited.enabled && widget.is_enabled();
    let options = if semantics.sensitive {
        Vec::new()
    } else {
        widget.bounded_select_options(budget)?
    };
    result.options.extend(options.into_iter().map(|mut option| {
        option.enabled &= enabled;
        option
    }));
    result.nodes.push(BoundedSemanticsNode {
        id,
        owner: id,
        parent,
        bounds: shifted(widget.bounds(), inherited.translation)?,
        clip: inherited.clip,
        enabled,
        focused: enabled && focused == Some(id),
        semantics,
    });
    result.paths.push(slots.clone());
    let count = children(widget, budget)?;
    for index in 0..count {
        let Some(child) = widget.bounded_semantics_child(index) else {
            continue;
        };
        slots.push(index);
        collect(
            child,
            Some(id),
            descend(widget, index, inherited)?,
            focused,
            slots,
            budget,
            result,
        )?;
        slots.pop();
    }
    Ok(())
}

pub(super) fn at_slots_mut<'a>(
    mut widget: &'a mut dyn Widget,
    slots: &[usize],
) -> Option<&'a mut dyn Widget> {
    for slot in slots {
        widget = widget.bounded_semantics_child_mut(*slot)?;
    }
    Some(widget)
}

fn snapshot_rejection(error: Error) -> crate::SemanticsRejection {
    use crate::SemanticsRejection as R;
    match error {
        Error::FocusScopeBlocked => R::FocusScopeBlocked,
        Error::BudgetExceeded => R::BudgetExceeded,
        Error::UnsupportedWidget => R::UnsupportedAction,
        Error::RootUnavailable | Error::InvalidGeometry => R::TargetUnavailable,
    }
}
impl UiScene {
    pub(super) fn dispatch_queued_accessibility(
        &mut self,
        queued: &crate::semantics::QueuedSemanticsAction,
        frame: &mut UiFrame,
        announced_focus: &mut Option<WidgetId>,
    ) {
        use crate::{
            SemanticsAction as A, SemanticsDispatchStatus as Status, SemanticsRejection as R,
            SemanticsRole,
        };
        let Some((guard, ticket)) = &queued.guarded else {
            self.dispatch_accessibility(&queued.request, frame, announced_focus);
            return;
        };
        frame.semantics_dispatch = Some(ticket.clone());
        if !matches!(ticket.status(), Status::Pending) {
            return;
        }
        let result = (|| {
            (guard.validate)(self)?;
            let mut budget = SemanticsBudget::new(guard.limits);
            let mut snapshot = self
                .semantics_subtree_with_budget(guard.root, &mut budget)
                .map_err(snapshot_rejection)?;
            if snapshot != guard.expected_snapshot {
                return Err(R::SnapshotChanged);
            }
            let index = snapshot
                .nodes
                .iter()
                .position(|node| node.id == queued.request.target)
                .ok_or(R::TargetUnavailable)?;
            let target = snapshot.nodes.remove(index);
            if !target.enabled {
                return Err(R::Disabled);
            }
            if target.semantics.sensitive {
                return Err(R::PermissionDenied);
            }
            if !target
                .semantics
                .actions
                .contains(&queued.request.action.kind())
            {
                return Err(R::UnsupportedAction);
            }
            match &queued.request.action {
                A::Focus => {}
                A::Activate if target.semantics.role == SemanticsRole::Button => {}
                A::SetValue(key) if target.semantics.role == SemanticsRole::ComboBox => {
                    let mut choices = snapshot
                        .options
                        .iter()
                        .filter(|option| option.owner == target.owner && &option.key == key);
                    if !choices.next().is_some_and(|option| option.enabled)
                        || choices.next().is_some()
                    {
                        return Err(R::Unhandled);
                    }
                }
                _ => return Err(R::UnsupportedAction),
            }
            let ids = self
                .widget_index
                .active_path(target.owner)
                .ok_or(R::TargetUnavailable)?;
            if ids.len() > guard.limits.depth {
                return Err(R::BudgetExceeded);
            }
            let path = ids.to_vec();
            let slots = &snapshot.paths[index];
            // All scroll queries are direct indexed paths. Reserve their whole
            // worst-case path work before any focus/scroll/widget side effect.
            let depth = slots.len();
            let mut routing_depth = depth;
            let mut edges: Vec<_> = path
                .windows(2)
                .zip(slots)
                .map(|(ids, slot)| (ids[0], ids[1], *slot))
                .collect();
            if let Some(previous) = *announced_focus
                && previous != target.owner
                && let Some(previous_path) = self.widget_index.all_path(previous)
            {
                routing_depth += previous_path.len();
                let extra = self
                    .bounded_path_edges(previous_path, &mut budget)
                    .map_err(snapshot_rejection)?;
                for edge in extra {
                    if !edges.contains(&edge) {
                        edges.push(edge);
                    }
                }
            }
            // Conservative bound for repeated indexed scroll geometry, ancestor
            // edit notifications, owner accesses and capture/target/bubble focus.
            let work = depth
                .checked_mul(depth + 1)
                .and_then(|n| n.checked_mul(2))
                .and_then(|n| n.checked_add(routing_depth * 8))
                .ok_or(R::BudgetExceeded)?;
            SemanticsBudget::reserve(&mut budget.children, work, guard.limits.scanned_children)
                .map_err(snapshot_rejection)?;
            frame.bounded_semantics_edges = Some(edges);
            let node = SemanticsNode {
                id: target.id,
                owner: target.owner,
                clips_children: false,
                bounds: target.bounds,
                enabled: target.enabled,
                focused: target.focused,
                semantics: target.semantics,
                children: Vec::new(),
            };
            if !self.dispatch_resolved_accessibility(
                &queued.request,
                &node,
                &path,
                Some(slots),
                frame,
                announced_focus,
            ) {
                return Err(R::Unhandled);
            }
            Ok(Status::Dispatched {
                target: target.id,
                owner: target.owner,
                action: queued.request.action.kind(),
            })
        })();
        ticket.finish(result.unwrap_or_else(Status::Rejected));
    }

    fn bounded_path_edges(
        &self,
        path: &[WidgetId],
        budget: &mut SemanticsBudget,
    ) -> Result<Vec<(WidgetId, WidgetId, usize)>, Error> {
        if path.is_empty() || path.len() > budget.limits.depth {
            return Err(Error::BudgetExceeded);
        }
        let mut widget = self.root();
        let mut edges = Vec::new();
        if path[0] != widget.id() {
            return Err(Error::RootUnavailable);
        }
        for id in &path[1..] {
            let count = children(widget, budget)?;
            let mut found = None;
            for slot in 0..count {
                let Some(child) = widget.bounded_semantics_child(slot) else {
                    continue;
                };
                if child.id() == *id {
                    found = Some((slot, child));
                    break;
                }
            }
            let (slot, child) = found.ok_or(Error::RootUnavailable)?;
            edges.push((widget.id(), *id, slot));
            widget = child;
        }
        Ok(edges)
    }

    pub(super) fn scroll_bounded_semantics_into_view(
        &mut self,
        slots: &[usize],
        frame: &mut UiFrame,
    ) {
        for depth in (0..=slots.len()).rev() {
            let Some((target, parent_clip)) = bounded_scroll_geometry(self.root(), slots, depth)
            else {
                return;
            };
            let Some(clip) = parent_clip else {
                continue;
            };
            let axis = |min: f32, max: f32, clip_min: f32, clip_max: f32| {
                if min < clip_min {
                    min - clip_min
                } else if max > clip_max {
                    max - clip_max
                } else {
                    0.
                }
            };
            let delta = Vec2::new(
                axis(target.min.x, target.max.x, clip.min.x, clip.max.x),
                axis(target.min.y, target.max.y, clip.min.y, clip.max.y),
            );
            let changed = at_slots_mut(self.root.as_mut(), &slots[..depth])
                .is_some_and(|widget| widget.handle_scroll(delta));
            if changed {
                self.dirty = true;
                frame.event_paint_requested = true;
            }
        }
    }
}
fn bounded_scroll_geometry(
    mut widget: &dyn Widget,
    slots: &[usize],
    parent_depth: usize,
) -> Option<(Rect, Option<Rect>)> {
    let mut inherited = Inherited {
        enabled: true,
        translation: Vec2::ZERO,
        clip: None,
    };
    let mut viewport = None;
    for depth in 0..=slots.len() {
        if depth == parent_depth {
            // Only this widget's own viewport can request scrolling. An
            // enclosing body clip is not a new scroll container.
            viewport = widget
                .hit_test_children_clip()
                .map(|clip| shifted(clip, inherited.translation))
                .transpose()
                .ok()?;
            inherited.clip = None;
        }
        if depth == slots.len() {
            let bounds = shifted(widget.bounds(), inherited.translation).ok()?;
            let target = clipped(inherited.clip, bounds);
            return (target.width() > 0. && target.height() > 0.).then_some((target, viewport));
        }
        let slot = slots[depth];
        let mut next = descend(widget, slot, inherited).ok()?;
        if depth == parent_depth {
            // Keep the target's intervening clips, but exclude the viewport
            // we are trying to scroll into and all clips outside it.
            next.clip = widget
                .bounded_semantics_child_clip(slot)
                .map(|clip| shifted(clip, inherited.translation))
                .transpose()
                .ok()?;
        }
        inherited = next;
        widget = widget.bounded_semantics_child(slot)?;
    }
    None
}

#[cfg(test)]
#[path = "bounded_semantics_tests.rs"]
mod tests;
