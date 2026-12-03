//! A read-only hierarchy of the currently authorized model. View preferences belong to its tab.
use cell_3d::asset::{LocalId, ModelAsset};
use eui::widgets::ScrollView;
use eui::{
    DockItem, DockPanel, DockSize, IconRef, Label, TextInput, TreeNode, TreeNodeIcon, TreeView,
    TreeViewStyle, UiAction, UiActionKind, UiActionValue, UiScene, UiSelectionKey, Widget,
    WidgetId, WidgetRef,
};
use math::{Color32, Vec2};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelHierarchyState {
    pub query: String,
    pub expanded: Option<BTreeSet<String>>,
    pub filtered_expanded: Option<BTreeSet<String>>,
    pub selected: Option<LocalId>,
    /// Only explicit overrides. Descendants also inherit an invisible parent.
    pub hidden: BTreeSet<LocalId>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ModelHierarchyAction {
    Select(LocalId),
    ClearSelection,
    ToggleVisibility(LocalId),
    SetQuery(String),
    SetExpanded(BTreeSet<String>),
    Handled,
}

pub struct ModelHierarchyPanel {
    tree: WidgetId,
    search: WidgetId,
    scroll: WidgetId,
    footer: WidgetId,
    model: Weak<ModelAsset>,
    last_state: ModelHierarchyState,
    empty_status: String,
}

impl ModelHierarchyPanel {
    pub fn new() -> (WidgetRef, Self) {
        let tree = TreeView::with_style(TreeViewStyle::compact_from_theme(&eui::Theme::default()));
        let tree_id = tree.id();
        let mut scroll = ScrollView::with_content(Box::new(tree));
        scroll.set_allow_horizontal_scroll(false);
        scroll.set_padding(Vec2::ZERO);
        let scroll_style = scroll.style_mut();
        scroll_style.background = None;
        scroll_style.border_color = None;
        scroll_style.border_width = 0.;
        scroll_style.shadow = None;
        scroll_style.scrollbar.overlay = true;
        let mut search = TextInput::new();
        search.set_placeholder("搜索节点");
        search.set_enabled(false);
        search.set_prefix_icon(Some(IconRef::from_static("cell/navigation/search")));
        let mut footer = Label::new("没有模型节点");
        footer.style_mut().font_size = 11.;
        let panel = Self {
            tree: tree_id,
            search: search.id(),
            scroll: scroll.id(),
            footer: footer.id(),
            model: Weak::new(),
            last_state: ModelHierarchyState::default(),
            empty_status: String::new(),
        };
        let mut dock = DockPanel::new();
        let dock_style = &mut dock.style_mut().container;
        dock_style.background = None;
        dock_style.border_color = None;
        dock.set_padding(eui::layout::Insets {
            left: 6.,
            right: 6.,
            top: 6.,
            bottom: 2.,
        })
        .expect("hierarchy inset");
        dock.set_top(DockItem::new(search, DockSize::Pixels(30.)));
        dock.set_center(scroll);
        dock.set_bottom(DockItem::new(footer, DockSize::Pixels(24.)));
        (Box::new(dock), panel)
    }

    pub fn tree_id(&self) -> WidgetId {
        self.tree
    }
    pub fn search_id(&self) -> WidgetId {
        self.search
    }

    pub fn sync(
        &mut self,
        scene: &mut UiScene,
        model: Option<&Arc<ModelAsset>>,
        state: &ModelHierarchyState,
        empty_status: &str,
    ) {
        let incoming = model.map_or_else(Weak::new, Arc::downgrade);
        let changed = !incoming.ptr_eq(&self.model);
        if !changed && state == &self.last_state && self.empty_status == empty_status {
            return;
        }
        let query_changed = self.last_state.query != state.query;
        if changed || query_changed {
            scene.with_widget_mut_preserving_structure(self.search, |widget| {
                if let Some(search) = widget.as_any_mut().downcast_mut::<TextInput>() {
                    search.set_enabled(model.is_some_and(|m| !m.nodes.is_empty()));
                    if changed {
                        search.retire_edit_session(true);
                    }
                    if search.text() != state.query {
                        search.set_text_silent(&state.query);
                    }
                }
            });
            scene.with_widget_mut_preserving_structure(self.scroll, |widget| {
                if let Some(scroll) = widget.as_any_mut().downcast_mut::<ScrollView>() {
                    scroll.set_scroll_offset(Vec2::ZERO);
                }
            });
        }
        if changed
            || query_changed
            || self.last_state.expanded != state.expanded
            || self.last_state.filtered_expanded != state.filtered_expanded
            || self.last_state.hidden != state.hidden
            || self.empty_status != empty_status
        {
            let (roots, text) = model.map_or_else(
                || (Vec::new(), empty_status.to_owned()),
                |model| project_rows(self.tree, model, state),
            );
            scene.with_widget_mut_preserving_structure(self.tree, |widget| {
                if let Some(tree) = widget.as_any_mut().downcast_mut::<TreeView>() {
                    tree.set_roots(roots);
                }
            });
            scene.with_widget_mut_preserving_structure(self.footer, |widget| {
                if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                    label.set_text(text);
                }
            });
        }
        scene.with_widget_mut_preserving_structure(self.tree, |widget| {
            if let Some(tree) = widget.as_any_mut().downcast_mut::<TreeView>() {
                if let Some(id) = &state.selected {
                    let key = id.as_str().to_owned();
                    tree.set_selected_keys(std::slice::from_ref(&key), Some(&key));
                } else {
                    tree.clear_selection();
                }
            }
        });
        self.model = incoming;
        self.last_state.clone_from(state);
        self.empty_status = empty_status.to_owned();
    }

    pub fn action(&self, scene: &UiScene, action: &UiAction) -> Option<ModelHierarchyAction> {
        if action.source == self.search {
            return Some(match (&action.kind, &action.value) {
                (UiActionKind::ValueChanged, UiActionValue::Text(text)) => {
                    ModelHierarchyAction::SetQuery(text.clone())
                }
                _ => ModelHierarchyAction::Handled,
            });
        }
        if action.source != self.tree {
            return None;
        }
        match action.kind {
            UiActionKind::Expanded | UiActionKind::Collapsed => scene
                .with_widget(self.tree, |w| {
                    w.as_any().downcast_ref::<TreeView>().map(|tree| {
                        ModelHierarchyAction::SetExpanded(
                            tree.state().expanded_keys.into_iter().collect(),
                        )
                    })
                })
                .flatten(),
            UiActionKind::SelectionChanged
                if matches!(action.value, UiActionValue::Selection { key: None, .. }) =>
            {
                Some(ModelHierarchyAction::ClearSelection)
            }
            UiActionKind::SelectionChanged | UiActionKind::Custom => {
                let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } = &action.value
                else {
                    return Some(ModelHierarchyAction::Handled);
                };
                let id = LocalId::new(key.clone()).ok()?;
                Some(if action.kind == UiActionKind::Custom {
                    ModelHierarchyAction::ToggleVisibility(id)
                } else {
                    ModelHierarchyAction::Select(id)
                })
            }
            _ => Some(ModelHierarchyAction::Handled),
        }
    }
}

fn project_rows(
    owner: WidgetId,
    model: &ModelAsset,
    state: &ModelHierarchyState,
) -> (Vec<TreeNode>, String) {
    let nodes = &model.nodes;
    let ids: BTreeMap<_, _> = nodes.iter().enumerate().map(|(i, n)| (&n.id, i)).collect();
    let mut children = vec![Vec::new(); nodes.len()];
    let mut top = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if let Some(parent) = n.parent.as_ref().and_then(|p| ids.get(p)) {
            children[*parent].push(i);
        } else {
            top.push(i);
        }
    }
    let has_children: Vec<_> = children.iter().map(|c| !c.is_empty()).collect();
    for group in children.iter_mut().chain(std::iter::once(&mut top)) {
        group.sort_by_key(|&i| !has_children[i]);
    }
    let query = state.query.trim().to_lowercase();
    let mut keep: Vec<_> = nodes
        .iter()
        .map(|n| query.is_empty() || n.name.to_lowercase().contains(&query))
        .collect();
    // Match the preview renderer's hierarchy depth. Beyond it, only that branch's
    // descendants share their last display parent; filtering and visibility still
    // walk each original parent. TreeView can thus use bounded recursive layout.
    const MAX_TREE_DEPTH: usize = 256;
    let mut compressed = false;
    let mut ordered = Vec::with_capacity(nodes.len());
    let mut stack: Vec<_> = top
        .iter()
        .rev()
        .map(|&i| (i, 0usize, false, None))
        .collect();
    while let Some((index, depth, parent_hidden, display_parent)) = stack.pop() {
        let hidden = parent_hidden || state.hidden.contains(&nodes[index].id);
        compressed |= depth > MAX_TREE_DEPTH;
        ordered.push((index, depth, parent_hidden, hidden, display_parent));
        let next_parent = if depth < MAX_TREE_DEPTH {
            Some(index)
        } else {
            display_parent
        };
        stack.extend(
            children[index]
                .iter()
                .rev()
                .map(|&child| (child, depth + 1, hidden, next_parent)),
        );
    }
    let mut rows: Vec<Vec<TreeNode>> = (0..nodes.len()).map(|_| Vec::new()).collect();
    let mut roots = Vec::new();
    for (index, depth, parent_hidden, hidden, display_parent) in ordered.into_iter().rev() {
        if !keep[index] {
            continue;
        }
        let n = &nodes[index];
        let parent = n.parent.as_ref().and_then(|id| ids.get(id)).copied();
        if let Some(p) = parent {
            keep[p] = true;
        }
        let mut row = TreeNode::new(&n.name)
            .with_id(eui::virtual_semantics_id(owner, n.id.as_str()))
            .with_key(n.id.as_str())
            .with_tooltip(n.name.clone())
            .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                if n.mesh.is_some() {
                    "cell/editor/model-mesh-node"
                } else {
                    "cell/resources/mesh-box"
                },
            )))
            .with_row_action(
                IconRef::from_static(if hidden {
                    "cell/actions/hidden"
                } else {
                    "cell/actions/visibility"
                }),
                format!(
                    "{} {}",
                    if parent_hidden {
                        "父节点已隐藏"
                    } else if hidden {
                        "显示"
                    } else {
                        "隐藏"
                    },
                    n.name
                ),
                !parent_hidden,
            );
        row.icon_color = Some(match (hidden, n.mesh.is_some()) {
            (true, _) => Color32::from_rgb(118, 132, 147),
            (false, true) => Color32::from_rgb(90, 176, 154),
            (false, false) => Color32::from_rgb(215, 156, 82),
        });
        if has_children[index] {
            row.secondary = Some(children[index].len().to_string());
            row.expanded = if query.is_empty() {
                state
                    .expanded
                    .as_ref()
                    .map_or(depth == 0, |keys| keys.contains(n.id.as_str()))
            } else {
                state
                    .filtered_expanded
                    .as_ref()
                    .is_none_or(|keys| keys.contains(n.id.as_str()))
            };
        }
        row.children = std::mem::take(&mut rows[index]);
        row.children.reverse();
        if let Some(p) = display_parent {
            rows[p].push(row);
        } else {
            roots.push(row);
        }
    }
    roots.reverse();
    let text = if nodes.is_empty() {
        "没有模型节点".into()
    } else if roots.is_empty() {
        "无匹配节点".into()
    } else {
        let mesh = nodes.iter().filter(|n| n.mesh.is_some()).count();
        format!(
            "{} 个节点 · {mesh} 个网格节点{}",
            nodes.len(),
            if compressed {
                " · 超过 256 层的后代同层显示"
            } else {
                ""
            }
        )
    };
    (roots, text)
}
