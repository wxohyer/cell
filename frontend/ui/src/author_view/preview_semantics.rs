//! Native accessibility proxy for basic controls in the retained inner preview.
use super::*;
use crate::author_preview::automation::{PreviewAutomationNode, PreviewAutomationTarget};
use std::collections::BTreeMap;

fn virtual_id(
    view: &AuthorView,
    state: &State,
    generation: PreviewGeneration,
    node: &PreviewAutomationNode,
) -> WidgetId {
    // Native AX objects survive focus-only remeasurement: LayoutPreview's sequence also
    // changes on layout passes with identical bounds. Bind the actual geometry instead.
    // The instance/source/author identity still retires rebuilt or genuinely moved targets;
    // MCP actions continue to require the stricter complete observation lease.
    let mut key = format!(
        "preview:{}:{}:{}:{}:{}",
        generation.instance_id(),
        state.revision,
        state.canvas_interaction_generation,
        node.source,
        node.target
    );
    for value in [
        view.bounds.min.x,
        view.bounds.min.y,
        view.bounds.max.x,
        view.bounds.max.y,
        state.pan.x,
        state.pan.y,
        state.zoom,
        node.bounds.min.x,
        node.bounds.min.y,
        node.bounds.max.x,
        node.bounds.max.y,
        node.clip.min.x,
        node.clip.min.y,
        node.clip.max.x,
        node.clip.max.y,
    ] {
        key.push_str(&format!(":{:08x}", value.to_bits()));
    }
    eui::virtual_semantics_id(view.id, &key)
}
fn intersect(a: Rect, b: Rect) -> Rect {
    let min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Vec2::new(
        a.max.x.min(b.max.x).max(min.x),
        a.max.y.min(b.max.y).max(min.y),
    );
    Rect::from_min_max(min, max)
}
fn projected(rect: Rect, view: &AuthorView, state: &State) -> Rect {
    Rect::from_min_max(
        view.bounds.min + state.pan + rect.min * state.zoom,
        view.bounds.min + state.pan + rect.max * state.zoom,
    )
}

pub(super) fn children(view: &AuthorView) -> Vec<eui::SemanticsNode> {
    let state = view.state.borrow();
    if !matches!(view.kind, Kind::Canvas)
        || state.mode != UiAuthorMode::Preview
        || state.document.is_none()
        || state.error.is_some()
        || state.host_error.is_some()
    {
        return vec![];
    }
    let Some(preview) = &state.preview else {
        return vec![];
    };
    let Some(geometry) = preview.geometry() else {
        return vec![];
    };
    if geometry.document_revision != state.revision {
        return vec![];
    }
    let Ok(observation) = preview.observe_automation() else {
        return vec![];
    };
    let mut nodes = BTreeMap::new();
    let mut links: BTreeMap<Option<UiNodeId>, Vec<UiNodeId>> = BTreeMap::new();
    for node in &observation.nodes {
        if !geometry
            .nodes
            .get(&node.source)
            .is_some_and(|node| node.visible)
        {
            continue;
        }
        let mut semantics = node.semantics.clone();
        if !state.preview_host_window_focused {
            semantics.actions.clear();
        }
        // AXFrame covers only visible pixels; off-screen entries retain ScrollIntoView.
        let clip = intersect(projected(node.clip, view, &state), view.bounds);
        let bounds = intersect(projected(node.bounds, view, &state), clip);
        links.entry(node.parent).or_default().push(node.source);
        nodes.insert(
            node.source,
            eui::SemanticsNode {
                id: virtual_id(view, &state, geometry.generation, node),
                owner: view.id,
                clips_children: true,
                bounds,
                enabled: node.enabled
                    && state.preview_host_window_focused
                    && !observation.interaction_blocked,
                focused: node.focused && state.preview_focused,
                semantics,
                children: vec![],
            },
        );
    }
    fn take(
        source: UiNodeId,
        nodes: &mut BTreeMap<UiNodeId, eui::SemanticsNode>,
        links: &BTreeMap<Option<UiNodeId>, Vec<UiNodeId>>,
    ) -> Option<eui::SemanticsNode> {
        let mut node = nodes.remove(&source)?;
        for child in links.get(&Some(source)).into_iter().flatten() {
            if let Some(child) = take(*child, nodes, links) {
                node.children.push(child);
            }
        }
        Some(node)
    }
    links
        .get(&None)
        .into_iter()
        .flatten()
        .filter_map(|source| take(*source, &mut nodes, &links))
        .collect()
}

pub(super) fn perform(
    view: &mut AuthorView,
    target: WidgetId,
    action: &eui::SemanticsAction,
) -> Option<eui::WidgetUpdate> {
    let shared = view.state.clone();
    let mut state = shared.borrow_mut();
    if !matches!(view.kind, Kind::Canvas)
        || state.mode != UiAuthorMode::Preview
        || !state.preview_host_window_focused
        || state.document.is_none()
        || state.error.is_some()
        || state.host_error.is_some()
    {
        return None;
    }
    let preview = state.preview.as_ref()?;
    let geometry = preview.geometry()?;
    if geometry.document_revision != state.revision {
        return None;
    }
    let observation = preview.observe_automation().ok()?;
    let node = observation
        .nodes
        .iter()
        .find(|node| virtual_id(view, &state, geometry.generation, node) == target)?;
    if !node.enabled || !node.semantics.actions.contains(&action.kind()) {
        return None;
    }
    let target = PreviewAutomationTarget {
        generation: observation.generation,
        source: node.source,
        target: node.target,
    };
    let frame = state
        .preview
        .as_mut()?
        .perform_automation_with_host_focus(&target, action.clone(), true)
        .ok()?;
    state.collect_platform(frame);
    if !matches!(action, eui::SemanticsAction::ScrollIntoView) {
        state.preview_focused = true;
    }
    state.epoch = state.epoch.wrapping_add(1);
    view.local_dirty = true;
    Some(eui::WidgetUpdate {
        focus_requested: !matches!(action, eui::SemanticsAction::ScrollIntoView),
        ..Default::default()
    })
}

#[cfg(test)]
#[path = "preview_semantics_tests.rs"]
mod tests;
