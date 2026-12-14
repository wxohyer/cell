use std::collections::{BTreeMap, BTreeSet};

use eui::widgets::{PanelStyle, ScrollView};
use eui::{IconRef, TreeNode, TreeNodeIcon, TreeView, TreeViewStyle, UiActionValue, UiSelectionKey};
use math::{CornerRadii, Rect, Vec2};

use super::types::{
    ProjectExplorerItem, ProjectExplorerItemKind, ProjectExplorerItemState,
    ProjectExplorerModelError,
};

pub(super) fn build_roots(
    items: &BTreeMap<String, ProjectExplorerItem>,
) -> Result<Vec<TreeNode>, ProjectExplorerModelError> {
    let mut children = BTreeMap::<Option<String>, Vec<String>>::new();
    for item in items.values() {
        children
            .entry(item.parent_key.clone())
            .or_default()
            .push(item.key.clone());
    }
    for keys in children.values_mut() {
        keys.sort_by(|left, right| item_sort_key(&items[left]).cmp(&item_sort_key(&items[right])));
    }
    let mut visiting = BTreeSet::new();
    let mut completed = BTreeSet::new();
    let mut roots = Vec::new();
    for key in children.get(&None).cloned().unwrap_or_default() {
        roots.push(build_node(
            &key,
            items,
            &children,
            &mut visiting,
            &mut completed,
        )?);
    }
    if completed.len() != items.len() {
        let unresolved = items
            .keys()
            .find(|key| !completed.contains(*key))
            .cloned()
            .unwrap_or_else(|| "unknown".into());
        return Err(ProjectExplorerModelError::Cycle(unresolved));
    }
    Ok(roots)
}

pub(super) fn build_node(
    key: &str,
    items: &BTreeMap<String, ProjectExplorerItem>,
    children: &BTreeMap<Option<String>, Vec<String>>,
    visiting: &mut BTreeSet<String>,
    completed: &mut BTreeSet<String>,
) -> Result<TreeNode, ProjectExplorerModelError> {
    if !visiting.insert(key.to_owned()) {
        return Err(ProjectExplorerModelError::Cycle(key.to_owned()));
    }
    let item = &items[key];
    let mut node = TreeNode::new(item.label.clone())
        .with_key(item.key.clone())
        .with_icon(item_icon(&item.kind));
    if matches!(item.kind, ProjectExplorerItemKind::Folder) {
        node.expanded_icon = Some(TreeNodeIcon::Ref(IconRef::from_static(
            "cell/navigation/folder-open",
        )));
    }
    node.enabled = item.capabilities.select;
    node.secondary = item.secondary.clone();
    node.tooltip = item.tooltip.clone();
    node.badge = item_badge(item.state).map(str::to_owned);
    for child in children
        .get(&Some(key.to_owned()))
        .cloned()
        .unwrap_or_default()
    {
        node.add_child(build_node(&child, items, children, visiting, completed)?);
    }
    visiting.remove(key);
    completed.insert(key.to_owned());
    Ok(node)
}

pub(super) fn item_sort_key(item: &ProjectExplorerItem) -> (u8, String, &str) {
    let rank = match item.kind {
        ProjectExplorerItemKind::ProjectRoot => 0,
        ProjectExplorerItemKind::Folder => 1,
        _ => 2,
    };
    (rank, item.label.to_lowercase(), item.key.as_str())
}

pub(super) fn item_icon(kind: &ProjectExplorerItemKind) -> TreeNodeIcon {
    if let Some(icon) = item_icon_ref(kind) {
        return TreeNodeIcon::Ref(icon);
    }
    TreeNodeIcon::glyph(drag_icon_glyph(kind))
}

pub(super) fn item_icon_ref(kind: &ProjectExplorerItemKind) -> Option<IconRef> {
    Some(IconRef::from_static(match kind {
        ProjectExplorerItemKind::ProjectRoot => "cell/resources/project-identity-thumbnail",
        ProjectExplorerItemKind::Folder => "cell/navigation/folder",
        ProjectExplorerItemKind::Blueprint => "cell/resources/blueprint-scene",
        ProjectExplorerItemKind::UiDocument => "cell/resources/ui-scene",
        ProjectExplorerItemKind::Scene => "cell/resources/scene-3d",
        ProjectExplorerItemKind::Model => "cell/resources/model",
        ProjectExplorerItemKind::Prefab => "cell/resources/prefab",
        ProjectExplorerItemKind::Custom(kind) if kind == "cell.effect" => {
            "cell/resources/particle-system"
        }
        _ => return None,
    }))
}

pub(super) fn drag_icon_bounds(bounds: Rect) -> Rect {
    Rect::from_min_max(
        bounds.min + Vec2::new(8.0, 6.0),
        bounds.min + Vec2::new(24.0, 22.0),
    )
}

pub(super) fn drag_icon_glyph(kind: &ProjectExplorerItemKind) -> &'static str {
    match kind {
        ProjectExplorerItemKind::ProjectRoot => "▣",
        ProjectExplorerItemKind::Folder
        | ProjectExplorerItemKind::Blueprint
        | ProjectExplorerItemKind::UiDocument
        | ProjectExplorerItemKind::Scene
        | ProjectExplorerItemKind::Model
        | ProjectExplorerItemKind::Prefab => "",
        ProjectExplorerItemKind::Code => "</>",
        ProjectExplorerItemKind::Material => "M",
        ProjectExplorerItemKind::Texture | ProjectExplorerItemKind::Image => "I",
        ProjectExplorerItemKind::Font => "F",
        ProjectExplorerItemKind::Audio => "A",
        ProjectExplorerItemKind::Animation => "▶",
        ProjectExplorerItemKind::Document => "D",
        ProjectExplorerItemKind::Binary => "•",
        ProjectExplorerItemKind::Custom(_) => "C",
        ProjectExplorerItemKind::Loading => "…",
        ProjectExplorerItemKind::Error => "!",
    }
}

pub(super) fn item_badge(state: ProjectExplorerItemState) -> Option<&'static str> {
    match state {
        ProjectExplorerItemState::Clean => None,
        ProjectExplorerItemState::Dirty => Some("●"),
        ProjectExplorerItemState::ReadOnly => Some("R"),
        ProjectExplorerItemState::Missing => Some("?"),
        ProjectExplorerItemState::Conflict => Some("!"),
        ProjectExplorerItemState::Generated => Some("G"),
        ProjectExplorerItemState::Loading => Some("…"),
        ProjectExplorerItemState::Error => Some("!"),
        ProjectExplorerItemState::Pending => Some("…"),
    }
}

pub(super) fn is_openable(kind: &ProjectExplorerItemKind) -> bool {
    !matches!(
        kind,
        ProjectExplorerItemKind::ProjectRoot
            | ProjectExplorerItemKind::Folder
            | ProjectExplorerItemKind::Loading
            | ProjectExplorerItemKind::Error
    )
}

pub(super) fn selection_key(value: &UiActionValue) -> Option<String> {
    match value {
        UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } => Some(key.clone()),
        _ => None,
    }
}

pub(super) fn finite_point(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

pub(super) fn rect_intersects(left: Rect, right: Rect) -> bool {
    left.max.x >= right.min.x
        && left.min.x <= right.max.x
        && left.max.y >= right.min.y
        && left.min.y <= right.max.y
}

pub(super) fn configure_tree_style(tree: &mut TreeView, theme: &eui::Theme) {
    let style = tree.style_mut();
    *style = TreeViewStyle::compact_from_theme(theme);
    style.corner_radii = CornerRadii::ZERO;
    style.focus_ring_width = 0.0;
    style.min_width = 0.0;
}

pub(super) fn configure_scroll_style(scroll: &mut ScrollView, theme: &eui::Theme) {
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    scroll.set_allow_vertical_scroll(true);
    let style = scroll.style_mut();
    *style = PanelStyle::from_theme(theme);
    style.background = None;
    style.border_color = None;
    style.border_width = 0.0;
    style.corner_radii = CornerRadii::ZERO;
    style.shadow = None;
    style.scrollbar.overlay = true;
}

pub(super) fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

