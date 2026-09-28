//! Read-only source projections and bounded basic accessibility actions for an embedded preview.
//! The Host must bind project/asset/view ownership and require Preview mode before performing.
use super::*;
use eui::{SemanticsAction, SemanticsActionKind, SemanticsActionRequest, WidgetSemantics};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

pub const PREVIEW_OBSERVATION_MAX_NODES: usize = 10_000;
pub const PREVIEW_OBSERVATION_MAX_TEXT_BYTES: usize = 1024 * 1024;
pub const PREVIEW_ACTION_MAX_TEXT_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewAutomationNode {
    pub source: UiNodeId,
    pub parent: Option<UiNodeId>,
    pub target: WidgetId,
    /// Logical pixels in the inner preview; the Host supplies the outer pan/zoom transform.
    pub bounds: Rect,
    pub clip: Rect,
    pub visible: bool,
    pub enabled: bool,
    pub focused: bool,
    /// Runtime attributes and supported actions, with protected values/selection removed.
    pub semantics: WidgetSemantics,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewAutomationObservation {
    /// Opaque lease, bound to the preview instance, layout and sanitized interaction state.
    pub generation: String,
    pub document_revision: u64,
    pub viewport: Vec2,
    pub interaction_blocked: bool,
    /// Source hierarchy in retained traversal order, including hidden authored nodes.
    pub nodes: Vec<PreviewAutomationNode>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewAutomationTarget {
    pub generation: String,
    pub source: UiNodeId,
    pub target: WidgetId,
}

pub(super) enum PreviewInput {
    Event(eui::UiEventKind),
    Accessibility(SemanticsActionRequest),
}
fn failure(code: &str, message: &str) -> LayoutError {
    LayoutError::new(format!("preview.automation.{code}"), message)
}
fn basic_action(kind: SemanticsActionKind) -> bool {
    matches!(
        kind,
        SemanticsActionKind::Focus
            | SemanticsActionKind::Activate
            | SemanticsActionKind::SetValue
            | SemanticsActionKind::SetTextSelection
            | SemanticsActionKind::ScrollIntoView
    )
}
fn hash_rect(rect: Rect, hash: &mut impl Hasher) {
    for value in [rect.min.x, rect.min.y, rect.max.x, rect.max.y] {
        value.to_bits().hash(hash);
    }
}

type WidgetInfo = (WidgetSemantics, bool, Option<u64>);
fn widget_info(
    widget: &dyn eui::Widget,
    sources: &BTreeMap<WidgetId, UiNodeId>,
    output: &mut BTreeMap<WidgetId, WidgetInfo>,
    visited: &mut usize,
) -> Result<(), LayoutError> {
    *visited += 1;
    if *visited > PREVIEW_OBSERVATION_MAX_NODES * 4 {
        return Err(failure("budget", "retained preview node budget exceeded"));
    }
    if sources.contains_key(&widget.id()) {
        let semantics = widget.semantics();
        let edit_revision = if semantics.sensitive {
            None
        } else {
            widget
                .clipboard_snapshot()
                .map(|snapshot| snapshot.edit_revision)
        };
        output.insert(
            widget.id(),
            (
                semantics,
                widget.as_any().is::<eui::Label>()
                    || widget.as_any().is::<eui::Button>()
                    || widget.as_any().is::<eui::TextInput>(),
                edit_revision,
            ),
        );
    }
    let mut error = None;
    widget.visit_all_children(&mut |child| {
        if error.is_none() {
            error = widget_info(child, sources, output, visited).err();
        }
    });
    error.map_or(Ok(()), Err)
}

pub(super) fn observe(
    preview: &LayoutPreview,
) -> Result<PreviewAutomationObservation, LayoutError> {
    let geometry = preview
        .geometry
        .as_ref()
        .ok_or_else(|| failure("unavailable", "preview is not arranged"))?;
    if preview.widgets.len() > PREVIEW_OBSERVATION_MAX_NODES {
        return Err(failure("budget", "preview node budget exceeded"));
    }
    let blocked = !preview.scene.overlay_manager().entries().is_empty();
    let tree = preview
        .scene
        .semantics_tree()
        .ok_or_else(|| failure("unavailable", "preview semantics unavailable"))?;
    let mut semantics = BTreeMap::new();
    let mut pending = vec![&tree];
    let mut count = 0;
    while let Some(node) = pending.pop() {
        count += 1;
        if count > PREVIEW_OBSERVATION_MAX_NODES * 4 {
            return Err(failure("budget", "runtime semantics node budget exceeded"));
        }
        semantics.insert(node.id, node);
        pending.extend(&node.children);
    }
    let sources: BTreeMap<_, _> = preview
        .widgets
        .iter()
        .map(|(source, widget)| (*widget, *source))
        .collect();
    // One retained walk avoids an independent sibling/path search for every authored node.
    let mut info = BTreeMap::new();
    widget_info(preview.scene.root(), &sources, &mut info, &mut 0)?;
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for context in &preview.display_contexts {
        if let Some(source) = sources.get(&context.widget) {
            if seen.insert(*source) {
                order.push(*source);
            }
        }
    }
    for source in preview.widgets.keys() {
        if seen.insert(*source) {
            order.push(*source);
        }
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    preview.automation_epoch.hash(&mut hash);
    let mut text_bytes = 0usize;
    let mut nodes = Vec::with_capacity(order.len());
    for source in order {
        let widget = preview.widgets[&source];
        let display = geometry
            .nodes
            .get(&source)
            .ok_or_else(|| failure("unavailable", "preview geometry incomplete"))?;
        let (fallback, supported, edit_revision) = info
            .remove(&widget)
            .ok_or_else(|| failure("unavailable", "preview source is no longer retained"))?;
        let semantic = semantics.get(&widget);
        let mut attributes = semantic.map_or(fallback, |node| node.semantics.clone());
        let enabled = semantic.is_some_and(|node| node.enabled);
        let focused = semantic.is_some_and(|node| node.focused);
        if !supported || !enabled || blocked || !display.visible {
            attributes.actions.clear();
        } else {
            attributes.actions.retain(|action| basic_action(*action));
        }
        if attributes.sensitive {
            attributes.value = None;
            attributes.text_selection = None;
            // Protected selection is neither observed nor manipulable as a length oracle.
            attributes
                .actions
                .retain(|action| *action != SemanticsActionKind::SetTextSelection);
        }
        for text in [
            &attributes.label,
            &attributes.description,
            &attributes.value,
        ]
        .into_iter()
        .flatten()
        {
            text_bytes = text_bytes
                .checked_add(text.len())
                .filter(|n| *n <= PREVIEW_OBSERVATION_MAX_TEXT_BYTES)
                .ok_or_else(|| failure("budget", "preview observation text budget exceeded"))?;
        }
        let visible = display.visible
            && display.actual_bounds.max.x > display.clip_rect.min.x
            && display.actual_bounds.min.x < display.clip_rect.max.x
            && display.actual_bounds.max.y > display.clip_rect.min.y
            && display.actual_bounds.min.y < display.clip_rect.max.y
            && display.actual_bounds.width() > 0.
            && display.actual_bounds.height() > 0.;
        let node = PreviewAutomationNode {
            source,
            parent: preview.parents.get(&source).copied(),
            target: widget,
            bounds: display.actual_bounds,
            clip: display.clip_rect,
            visible,
            enabled,
            focused,
            semantics: attributes,
        };
        source.hash(&mut hash);
        node.parent.hash(&mut hash);
        widget.hash(&mut hash);
        edit_revision.hash(&mut hash);
        hash_rect(node.bounds, &mut hash);
        hash_rect(node.clip, &mut hash);
        node.visible.hash(&mut hash);
        node.enabled.hash(&mut hash);
        node.focused.hash(&mut hash);
        // Only the sanitized projection participates; password bytes and offsets are never hashed.
        format!("{:?}", node.semantics).hash(&mut hash);
        nodes.push(node);
    }
    blocked.hash(&mut hash);
    geometry.document_revision.hash(&mut hash);
    Ok(PreviewAutomationObservation {
        generation: format!(
            "{}:{}:{:016x}",
            geometry.generation.epoch,
            geometry.generation.sequence,
            hash.finish()
        ),
        document_revision: geometry.document_revision,
        viewport: geometry.viewport,
        interaction_blocked: blocked,
        nodes,
    })
}

pub(super) fn perform(
    preview: &mut LayoutPreview,
    target: &PreviewAutomationTarget,
    action: SemanticsAction,
    host_focus: Option<bool>,
) -> Result<UiFrame, LayoutError> {
    if host_focus == Some(false) {
        return Err(failure("unavailable", "host window is not focused"));
    }
    let observation = observe(preview)?;
    if target.generation.len() > 256 || target.generation != observation.generation {
        return Err(failure("stale", "preview observation is stale"));
    }
    if observation.interaction_blocked {
        return Err(failure(
            "unsupported",
            "nested preview overlays are not supported",
        ));
    }
    let node = observation
        .nodes
        .iter()
        .find(|node| node.source == target.source && node.target == target.target)
        .ok_or_else(|| failure("target", "preview source and target do not match"))?;
    if !node.enabled || !node.semantics.actions.contains(&action.kind()) {
        return Err(failure(
            "unsupported",
            "preview action is unavailable for this source",
        ));
    }
    match &action {
        SemanticsAction::SetValue(text) if text.len() > PREVIEW_ACTION_MAX_TEXT_BYTES => {
            return Err(failure("budget", "preview input text budget exceeded"));
        }
        SemanticsAction::SetTextSelection { anchor, focus } => {
            let text = node
                .semantics
                .value
                .as_deref()
                .ok_or_else(|| failure("unsupported", "text selection unavailable"))?;
            if !text.is_char_boundary(*anchor) || !text.is_char_boundary(*focus) {
                return Err(failure(
                    "value",
                    "selection offsets must be valid UTF-8 boundaries",
                ));
            }
        }
        _ => {}
    }
    let input_focus = if action == SemanticsAction::ScrollIntoView {
        None
    } else {
        host_focus
    };
    // All accepted actions advance the view-only lease, including same-value SetValue.
    // Protected edit revisions are excluded above, so comparison cannot reveal secret equality.
    preview.automation_epoch = preview
        .automation_epoch
        .checked_add(1)
        .ok_or_else(|| failure("unavailable", "automation action epoch exhausted"))?;
    preview.update_inner(
        observation.viewport,
        UiInput {
            window_focused: input_focus,
            ..Default::default()
        },
        Some(PreviewInput::Accessibility(SemanticsActionRequest {
            target: target.target,
            action,
        })),
    )
}

#[cfg(test)]
#[path = "automation_tests.rs"]
mod tests;
