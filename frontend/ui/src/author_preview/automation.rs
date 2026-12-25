//! 嵌入预览的只读来源投影，以及受预算约束的基础辅助功能动作。
//! 执行动作前，Host 必须绑定项目、资产和视图归属，并校验当前为 Preview 模式。
use super::*;
use eui::{SemanticsAction, SemanticsActionKind, SemanticsActionRequest, WidgetSemantics};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

pub const PREVIEW_OBSERVATION_MAX_NODES: usize = 10_000;
pub const PREVIEW_OBSERVATION_MAX_TEXT_BYTES: usize = 1024 * 1024;
pub const PREVIEW_ACTION_MAX_TEXT_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq)]
/// 预览自动化可见的节点投影，关联作者来源、真实控件和脱敏语义。
pub struct PreviewAutomationNode {
    pub source: UiNodeId,
    pub parent: Option<UiNodeId>,
    pub target: WidgetId,
    pub author_name: Option<String>,
    pub tag: Option<String>,
    pub children_count: usize,
    /// 内层预览中的逻辑像素；外层平移和缩放变换由 Host 提供。
    pub bounds: Rect,
    pub clip: Rect,
    pub visible: bool,
    pub enabled: bool,
    pub focused: bool,
    /// 运行属性与支持的动作；已剔除受保护的值和文本选区。
    pub semantics: WidgetSemantics,
}
#[derive(Clone, Debug, PartialEq)]
/// 有预算的只读预览观察结果，携带整体租约和按来源顺序排列的节点。
pub struct PreviewAutomationObservation {
    /// 不透明租约，绑定预览实例、布局及脱敏后的交互状态。
    pub generation: String,
    pub document_revision: u64,
    pub viewport: Vec2,
    pub interaction_blocked: bool,
    /// 按保留树遍历顺序排列的来源层级，包含作者文档中的隐藏节点。
    pub nodes: Vec<PreviewAutomationNode>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
/// 自动化动作的精确目标，绑定观察租约、作者节点与实际控件身份。
pub struct PreviewAutomationTarget {
    pub generation: String,
    pub source: UiNodeId,
    pub target: WidgetId,
}

pub(super) enum PreviewInput {
    EmbeddedResize,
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
    // 一次保留树遍历即可避免为每个作者节点独立搜索兄弟节点或路径。
    let mut info = BTreeMap::new();
    widget_info(preview.scene.root(), &sources, &mut info, &mut 0)?;
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for context in &preview.display_contexts {
        if let Some(source) = sources.get(&context.widget)
            && seen.insert(*source)
        {
            order.push(*source);
        }
    }
    for source in preview.widgets.keys() {
        if seen.insert(*source) {
            order.push(*source);
        }
    }
    let mut children_counts: BTreeMap<UiNodeId, usize> = BTreeMap::new();
    for parent in preview.parents.values() {
        *children_counts.entry(*parent).or_insert(0) += 1;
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
            // 不观察或操作受保护选区，避免通过选区推断秘密文本长度。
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
        let (author_name, tag) = preview
            .node_meta
            .get(&source)
            .map(|(n, t)| {
                (
                    (!n.is_empty()).then(|| n.clone()),
                    (!t.is_empty()).then(|| t.clone()),
                )
            })
            .unwrap_or((None, None));
        let children_count = children_counts.get(&source).copied().unwrap_or(0);
        let node = PreviewAutomationNode {
            source,
            parent: preview.parents.get(&source).copied(),
            target: widget,
            author_name,
            tag,
            children_count,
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
        // 仅让脱敏投影参与计算，绝不哈希密码字节或偏移。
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
    // 所有已接受动作都会推进仅用于视图的租约，包括同值 SetValue。
    // 上文已排除受保护编辑修订，比较租约不会泄露秘密值是否相同。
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
