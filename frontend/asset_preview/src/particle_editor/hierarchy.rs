//! 粒子资源编辑器的左侧结构浏览器（Hierarchy）与预览期显隐过滤。
use cell_3d::{
    asset::LocalId,
    effects::{EffectAsset, EffectFrame, MAX_PARTICLES, Motion, ResourceKind},
};
use eui::widgets::ScrollView;
use eui::{
    Align, DockItem, DockPanel, DockRegion, DockSize, IconRef, Insets, ItemLayout, Label,
    OverlaySlot, TextInput, TreeNode, TreeNodeIcon, TreeView, TreeViewStyle, UiAction,
    UiActionKind, UiActionValue, UiScene, UiSelectionKey, Widget, WidgetId, WidgetRef,
};
use math::{Color32, Vec2};
use std::collections::BTreeSet;

/// 粒子编辑器当前选中的结构节点。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ParticleSelection {
    #[default]
    Global,
    Emitter(usize),
    Path(usize),
    Anchor(usize),
    Surface(usize),
    Volume(usize),
    Resource(usize),
}

impl ParticleSelection {
    pub fn key(&self, asset: &EffectAsset) -> String {
        match *self {
            Self::Global => "global".into(),
            Self::Emitter(i) => asset
                .emitters
                .get(i)
                .map_or_else(|| "global".into(), |e| format!("emitter:{}", e.id.as_str())),
            Self::Path(i) => asset
                .paths
                .get(i)
                .map_or_else(|| "global".into(), |p| format!("path:{}", p.id.as_str())),
            Self::Anchor(i) => asset
                .anchors
                .get(i)
                .map_or_else(|| "global".into(), |a| format!("anchor:{}", a.id.as_str())),
            Self::Surface(i) => asset
                .surfaces
                .get(i)
                .map_or_else(|| "global".into(), |s| format!("surface:{}", s.id.as_str())),
            Self::Volume(i) => asset
                .volumes
                .get(i)
                .map_or_else(|| "global".into(), |v| format!("volume:{}", v.id.as_str())),
            Self::Resource(i) => asset
                .resources
                .get(i)
                .map_or_else(|| "global".into(), |r| format!("resource:{}", r.id.as_str())),
        }
    }

    pub fn from_key(key: &str, asset: &EffectAsset) -> Option<Self> {
        if key == "global" {
            return Some(Self::Global);
        }
        let (kind, id) = key.split_once(':')?;
        match kind {
            "emitter" => asset
                .emitters
                .iter()
                .position(|e| e.id.as_str() == id)
                .map(Self::Emitter),
            "path" => asset
                .paths
                .iter()
                .position(|p| p.id.as_str() == id)
                .map(Self::Path),
            "anchor" => asset
                .anchors
                .iter()
                .position(|a| a.id.as_str() == id)
                .map(Self::Anchor),
            "surface" => asset
                .surfaces
                .iter()
                .position(|s| s.id.as_str() == id)
                .map(Self::Surface),
            "volume" => asset
                .volumes
                .iter()
                .position(|v| v.id.as_str() == id)
                .map(Self::Volume),
            "resource" => asset
                .resources
                .iter()
                .position(|r| r.id.as_str() == id)
                .map(Self::Resource),
            _ => None,
        }
    }

    /// 资产结构变化时，确保选中项依然有效；若无效则回退到首个发射器或全局设置。
    pub fn clamp(&self, asset: &EffectAsset) -> Self {
        match *self {
            Self::Global => Self::Global,
            Self::Emitter(i) if i < asset.emitters.len() => Self::Emitter(i),
            Self::Path(i) if i < asset.paths.len() => Self::Path(i),
            Self::Anchor(i) if i < asset.anchors.len() => Self::Anchor(i),
            Self::Surface(i) if i < asset.surfaces.len() => Self::Surface(i),
            Self::Volume(i) if i < asset.volumes.len() => Self::Volume(i),
            Self::Resource(i) if i < asset.resources.len() => Self::Resource(i),
            _ => {
                if !asset.emitters.is_empty() {
                    Self::Emitter(0)
                } else if !asset.volumes.is_empty() {
                    Self::Volume(0)
                } else {
                    Self::Global
                }
            }
        }
    }
}

/// 预览期单层显隐与 Solo 过滤器；属于可丢弃视图状态，不写入作者正文。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParticleVisibilityFilter {
    pub hidden_emitters: BTreeSet<LocalId>,
    pub hidden_surfaces: BTreeSet<LocalId>,
    pub hidden_volumes: BTreeSet<LocalId>,
    pub solo: bool,
}

impl ParticleVisibilityFilter {
    pub fn is_emitter_visible(&self, id: &LocalId, selected: &ParticleSelection, asset: &EffectAsset) -> bool {
        if self.solo {
            return matches!(selected, ParticleSelection::Emitter(i) if asset.emitters.get(*i).is_some_and(|e| &e.id == id));
        }
        !self.hidden_emitters.contains(id)
    }

    pub fn is_surface_visible(&self, id: &LocalId, selected: &ParticleSelection, asset: &EffectAsset) -> bool {
        if self.solo {
            return matches!(selected, ParticleSelection::Surface(i) if asset.surfaces.get(*i).is_some_and(|s| &s.id == id));
        }
        !self.hidden_surfaces.contains(id)
    }

    pub fn is_volume_visible(&self, id: &LocalId, selected: &ParticleSelection, asset: &EffectAsset) -> bool {
        if self.solo {
            return matches!(selected, ParticleSelection::Volume(i) if asset.volumes.get(*i).is_some_and(|v| &v.id == id));
        }
        !self.hidden_volumes.contains(id)
    }

    pub fn toggle_key(&mut self, key: &str) -> bool {
        let Some((kind, id)) = key.split_once(':') else {
            return false;
        };
        let Ok(local_id) = LocalId::new(id.to_owned()) else {
            return false;
        };
        let set = match kind {
            "emitter" => &mut self.hidden_emitters,
            "surface" => &mut self.hidden_surfaces,
            "volume" => &mut self.hidden_volumes,
            _ => return false,
        };
        if !set.remove(&local_id) {
            set.insert(local_id);
        }
        true
    }

    pub fn filter_frame(&self, frame: &mut EffectFrame, selected: &ParticleSelection, asset: &EffectAsset) {
        if !self.solo
            && self.hidden_emitters.is_empty()
            && self.hidden_surfaces.is_empty()
            && self.hidden_volumes.is_empty()
        {
            return;
        }
        frame
            .particles
            .retain(|p| self.is_emitter_visible(&p.id.emitter, selected, asset));
        frame
            .surfaces
            .retain(|s| self.is_surface_visible(&s.id, selected, asset));
        frame
            .volumes
            .retain(|v| self.is_volume_visible(&v.id, selected, asset));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParticleHierarchyAction {
    Select(ParticleSelection),
    ToggleVisibility(String),
    ToggleSolo,
    ShowAll,
    AddEmitter,
    AddPath,
    AddAnchor,
    SetQuery(String),
    Handled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HierarchySnapshotKey {
    name: String,
    emitters: Vec<String>,
    paths: Vec<String>,
    anchors: Vec<String>,
    surfaces: Vec<String>,
    volumes: Vec<String>,
    resources: Vec<String>,
    peak: usize,
    query: String,
    visibility: ParticleVisibilityFilter,
    selected: ParticleSelection,
    writable: bool,
    has_texture: bool,
}

/// 粒子编辑器左侧结构树面板。
pub struct ParticleHierarchyPanel {
    tree: WidgetId,
    search: WidgetId,
    solo: WidgetId,
    show_all: WidgetId,
    add_emitter: WidgetId,
    add_path: WidgetId,
    add_anchor: WidgetId,
    footer: WidgetId,
    query: String,
    last_key: Option<HierarchySnapshotKey>,
}

fn compact_toolbar_button(label: &str) -> eui::Button {
    let mut btn = eui::Button::new(label);
    let style = btn.style_mut();
    style.font_size = 11.;
    style.padding = Vec2::new(6., 2.);
    style.min_size = Vec2::new(0., 22.);
    btn
}

impl ParticleHierarchyPanel {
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
        search.set_placeholder("筛选发射器、路径、资源…");
        search.style_mut().font_size = 12.;
        search.style_mut().min_size = Vec2::new(0., 24.);
        search.set_prefix_icon(Some(IconRef::from_static("cell/navigation/search")));
        let search_id = search.id();

        let solo_btn = compact_toolbar_button("Solo");
        let solo_id = solo_btn.id();
        let all_btn = compact_toolbar_button("全显");
        let show_all_id = all_btn.id();
        let add_emitter_btn = compact_toolbar_button("+发射器");
        let add_emitter_id = add_emitter_btn.id();
        let add_path_btn = compact_toolbar_button("+路径");
        let add_path_id = add_path_btn.id();
        let add_anchor_btn = compact_toolbar_button("+锚点");
        let add_anchor_id = add_anchor_btn.id();

        let mut toolbar = eui::HBox::new();
        toolbar.set_padding(Vec2::ZERO);
        toolbar.set_spacing(4.);
        for btn in [
            solo_btn,
            all_btn,
            add_emitter_btn,
            add_path_btn,
            add_anchor_btn,
        ] {
            toolbar
                .add_child_with_slot(
                    Box::new(btn),
                    eui::LinearSlot {
                        grow: 1.,
                        cross_align: Align::Stretch,
                        ..Default::default()
                    },
                )
                .expect("particle hierarchy toolbar button");
        }

        let mut header_bar = eui::VBox::new();
        header_bar.set_spacing(4.);
        header_bar.set_padding(Vec2::new(6., 6.));
        header_bar
            .add_child_with_slot(
                Box::new(search),
                eui::LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("particle hierarchy search row");
        header_bar
            .add_child_with_slot(
                Box::new(toolbar),
                eui::LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("particle hierarchy toolbar row");

        let mut footer = Label::new("粒子预算：0 / 4096");
        let footer_style = footer.style_mut();
        footer_style.font_size = 11.;
        footer_style.line_height = 1.25;
        footer_style.padding = Vec2::ZERO;
        footer_style.text_color = eui::Theme::default().palette.muted;
        let footer_id = footer.id();

        let mut dock = DockPanel::new();
        let dock_style = &mut dock.style_mut().container;
        dock_style.background = None;
        dock_style.border_color = None;
        dock.set_padding(Insets::default())
            .expect("zero particle hierarchy insets");
        dock.set_item_with_slot(
            DockRegion::Top,
            DockItem::with_widget(Box::new(header_bar), DockSize::Pixels(64.)).min_size(0.),
            OverlaySlot {
                horizontal: Align::Stretch,
                vertical: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("particle hierarchy header");
        dock.set_item_with_slot(
            DockRegion::Bottom,
            DockItem::with_widget(Box::new(footer), DockSize::Pixels(22.)).min_size(0.),
            OverlaySlot {
                horizontal: Align::Stretch,
                vertical: Align::Stretch,
                item: ItemLayout {
                    margin: Insets {
                        left: 8.,
                        right: 8.,
                        top: 3.,
                        bottom: 3.,
                    },
                    ..Default::default()
                },
            },
        )
        .expect("particle hierarchy footer");
        dock.set_center(scroll);

        (
            Box::new(dock),
            Self {
                tree: tree_id,
                search: search_id,
                solo: solo_id,
                show_all: show_all_id,
                add_emitter: add_emitter_id,
                add_path: add_path_id,
                add_anchor: add_anchor_id,
                footer: footer_id,
                query: String::new(),
                last_key: None,
            },
        )
    }

    pub fn tree_id(&self) -> WidgetId {
        self.tree
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    pub fn sync(
        &mut self,
        scene: &mut UiScene,
        asset: Option<&EffectAsset>,
        selected: &ParticleSelection,
        visibility: &ParticleVisibilityFilter,
        writable: bool,
    ) {
        let Some(asset) = asset else {
            if self.last_key.is_some() {
                scene.with_widget_mut_preserving_structure(self.tree, |w| {
                    if let Some(tree) = w.as_any_mut().downcast_mut::<TreeView>() {
                        tree.set_roots(Vec::new());
                    }
                });
                scene.with_widget_mut_preserving_structure(self.footer, |w| {
                    if let Some(label) = w.as_any_mut().downcast_mut::<Label>() {
                        label.set_text("正在读取粒子结构…");
                    }
                });
                for id in [self.add_emitter, self.add_path, self.add_anchor] {
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                            btn.set_enabled(false);
                        }
                    });
                }
                self.last_key = None;
            }
            return;
        };

        let peak = asset.max_particle_candidates().unwrap_or(0);
        let has_texture = asset
            .resources
            .iter()
            .any(|r| r.kind == ResourceKind::Texture);
        let key = HierarchySnapshotKey {
            name: asset.name.clone(),
            emitters: asset.emitters.iter().map(|e| e.id.as_str().to_owned()).collect(),
            paths: asset.paths.iter().map(|p| p.id.as_str().to_owned()).collect(),
            anchors: asset.anchors.iter().map(|a| a.id.as_str().to_owned()).collect(),
            surfaces: asset.surfaces.iter().map(|s| s.id.as_str().to_owned()).collect(),
            volumes: asset.volumes.iter().map(|v| v.id.as_str().to_owned()).collect(),
            resources: asset.resources.iter().map(|r| r.id.as_str().to_owned()).collect(),
            peak,
            query: self.query.clone(),
            visibility: visibility.clone(),
            selected: selected.clone(),
            writable,
            has_texture,
        };
        if self.last_key.as_ref() == Some(&key) {
            return;
        }

        let roots = build_tree_nodes(self.tree, asset, selected, visibility, &self.query);
        let selected_key = selected.key(asset);
        scene.with_widget_mut_preserving_structure(self.tree, |w| {
            if let Some(tree) = w.as_any_mut().downcast_mut::<TreeView>() {
                tree.set_roots(roots);
                tree.set_selected_keys(std::slice::from_ref(&selected_key), Some(&selected_key));
            }
        });
        scene.with_widget_mut_preserving_structure(self.solo, |w| {
            if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                btn.set_label(if visibility.solo { "Solo ✓" } else { "Solo" });
            }
        });
        let total_path_points: usize = asset.paths.iter().map(|p| p.segments.len() * 4).sum();
        for (id, enabled) in [
            (
                self.add_emitter,
                writable && asset.emitters.len() < 8 && !asset.anchors.is_empty() && has_texture,
            ),
            (
                self.add_path,
                writable && asset.paths.len() < 8 && total_path_points + 4 <= 256,
            ),
            (self.add_anchor, writable && asset.anchors.len() < 8),
        ] {
            scene.with_widget_mut_preserving_structure(id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                    btn.set_enabled(enabled);
                }
            });
        }
        let footer_text = format!(
            "峰值 {peak}/{MAX_PARTICLES} · E:{} P:{} S:{} V:{}",
            asset.emitters.len(),
            asset.paths.len(),
            asset.surfaces.len(),
            asset.volumes.len()
        );
        scene.with_widget_mut_preserving_structure(self.footer, |w| {
            if let Some(label) = w.as_any_mut().downcast_mut::<Label>() {
                label.set_text(footer_text);
            }
        });
        self.last_key = Some(key);
    }

    pub fn action(&self, asset: Option<&EffectAsset>, action: &UiAction) -> Option<ParticleHierarchyAction> {
        if action.source == self.search {
            return Some(match (&action.kind, &action.value) {
                (UiActionKind::ValueChanged, UiActionValue::Text(text)) => {
                    ParticleHierarchyAction::SetQuery(text.clone())
                }
                _ => ParticleHierarchyAction::Handled,
            });
        }
        if action.kind == UiActionKind::Activated {
            if action.source == self.solo {
                return Some(ParticleHierarchyAction::ToggleSolo);
            }
            if action.source == self.show_all {
                return Some(ParticleHierarchyAction::ShowAll);
            }
            if action.source == self.add_emitter {
                return Some(ParticleHierarchyAction::AddEmitter);
            }
            if action.source == self.add_path {
                return Some(ParticleHierarchyAction::AddPath);
            }
            if action.source == self.add_anchor {
                return Some(ParticleHierarchyAction::AddAnchor);
            }
        }
        if action.source != self.tree {
            return None;
        }
        let asset = asset?;
        match action.kind {
            UiActionKind::SelectionChanged => {
                let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } = &action.value
                else {
                    return Some(ParticleHierarchyAction::Handled);
                };
                ParticleSelection::from_key(key, asset)
                    .map(ParticleHierarchyAction::Select)
                    .or(Some(ParticleHierarchyAction::Handled))
            }
            UiActionKind::Custom => {
                let UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                } = &action.value
                else {
                    return Some(ParticleHierarchyAction::Handled);
                };
                Some(ParticleHierarchyAction::ToggleVisibility(key.clone()))
            }
            _ => Some(ParticleHierarchyAction::Handled),
        }
    }
}

fn build_tree_nodes(
    owner: WidgetId,
    asset: &EffectAsset,
    selected: &ParticleSelection,
    visibility: &ParticleVisibilityFilter,
    query: &str,
) -> Vec<TreeNode> {
    let q = query.trim().to_lowercase();
    let matches = |label: &str| q.is_empty() || label.to_lowercase().contains(&q);
    let mut roots = Vec::new();

    if matches(&asset.name) || matches("全局") || matches("global") {
        let mut node = TreeNode::new(format!("{} (全局)", asset.name))
            .with_id(eui::virtual_semantics_id(owner, "global"))
            .with_key("global")
            .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                "cell/resources/mesh-box",
            )));
        node.secondary = Some(format!("{:.2}s", f64::from(asset.duration_ticks) / 120.));
        node.icon_color = Some(Color32::from_rgb(77, 142, 255));
        roots.push(node);
    }

    // Emitters group
    let emitter_nodes: Vec<TreeNode> = asset
        .emitters
        .iter()
        .filter(|e| matches(e.id.as_str()))
        .map(|e| {
            let visible = visibility.is_emitter_visible(&e.id, selected, asset);
            let key = format!("emitter:{}", e.id.as_str());
            let mut row = TreeNode::new(e.id.as_str())
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key)
                .with_icon(TreeNodeIcon::reference(IconRef::from_static(
                    "cell/editor/model-mesh-node",
                )))
                .with_row_action(
                    IconRef::from_static(if visible {
                        "cell/actions/visibility"
                    } else {
                        "cell/actions/hidden"
                    }),
                    (if visible { "隐藏发射器" } else { "显示发射器" }).to_owned(),
                    true,
                );
            row.secondary = Some(match &e.motion {
                Motion::Path { .. } => "Path".into(),
                Motion::Ballistic { .. } => format!("{}/s", e.rate_per_second),
            });
            row.icon_color = Some(if visible {
                Color32::from_rgb(56, 189, 248)
            } else {
                Color32::from_rgb(118, 132, 147)
            });
            row
        })
        .collect();
    if !emitter_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:emitters",
            "粒子发射器",
            format!("{}/8", asset.emitters.len()),
            emitter_nodes,
        ));
    }

    // Paths group
    let path_nodes: Vec<TreeNode> = asset
        .paths
        .iter()
        .filter(|p| matches(p.id.as_str()))
        .map(|p| {
            let key = format!("path:{}", p.id.as_str());
            let mut row = TreeNode::new(p.id.as_str())
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key);
            row.secondary = Some(format!("{} 段", p.segments.len()));
            row.icon_color = Some(Color32::from_rgb(52, 211, 153));
            row
        })
        .collect();
    if !path_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:paths",
            "路径",
            format!("{}/8", asset.paths.len()),
            path_nodes,
        ));
    }

    // Anchors group
    let anchor_nodes: Vec<TreeNode> = asset
        .anchors
        .iter()
        .filter(|a| matches(a.id.as_str()))
        .map(|a| {
            let key = format!("anchor:{}", a.id.as_str());
            let mut row = TreeNode::new(a.id.as_str())
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key);
            row.icon_color = Some(Color32::from_rgb(251, 191, 36));
            row
        })
        .collect();
    if !anchor_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:anchors",
            "锚点",
            format!("{}/8", asset.anchors.len()),
            anchor_nodes,
        ));
    }

    // Surfaces group
    let surface_nodes: Vec<TreeNode> = asset
        .surfaces
        .iter()
        .filter(|s| matches(s.id.as_str()))
        .map(|s| {
            let visible = visibility.is_surface_visible(&s.id, selected, asset);
            let key = format!("surface:{}", s.id.as_str());
            let mut row = TreeNode::new(s.id.as_str())
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key)
                .with_row_action(
                    IconRef::from_static(if visible {
                        "cell/actions/visibility"
                    } else {
                        "cell/actions/hidden"
                    }),
                    (if visible { "隐藏表面" } else { "显示表面" }).to_owned(),
                    true,
                );
            row.icon_color = Some(if visible {
                Color32::from_rgb(192, 132, 252)
            } else {
                Color32::from_rgb(118, 132, 147)
            });
            row
        })
        .collect();
    if !surface_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:surfaces",
            "表面层",
            format!("{}/4", asset.surfaces.len()),
            surface_nodes,
        ));
    }

    // Volumes group
    let volume_nodes: Vec<TreeNode> = asset
        .volumes
        .iter()
        .filter(|v| matches(v.id.as_str()))
        .map(|v| {
            let visible = visibility.is_volume_visible(&v.id, selected, asset);
            let key = format!("volume:{}", v.id.as_str());
            let mut row = TreeNode::new(v.id.as_str())
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key)
                .with_row_action(
                    IconRef::from_static(if visible {
                        "cell/actions/visibility"
                    } else {
                        "cell/actions/hidden"
                    }),
                    (if visible { "隐藏体积" } else { "显示体积" }).to_owned(),
                    true,
                );
            row.secondary = Some(format!("{} 步", v.ray_steps));
            row.icon_color = Some(if visible {
                Color32::from_rgb(251, 146, 60)
            } else {
                Color32::from_rgb(118, 132, 147)
            });
            row
        })
        .collect();
    if !volume_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:volumes",
            "体积层",
            format!("{}/2", asset.volumes.len()),
            volume_nodes,
        ));
    }

    // Resources group
    let res_nodes: Vec<TreeNode> = asset
        .resources
        .iter()
        .filter(|r| matches(r.id.as_str()))
        .map(|r| {
            let key = format!("resource:{}", r.id.as_str());
            let mut row = TreeNode::new(r.id.as_str())
                .with_id(eui::virtual_semantics_id(owner, &key))
                .with_key(&key);
            row.secondary = Some(format!("{:?}", r.kind));
            row.icon_color = Some(Color32::from_rgb(148, 163, 184));
            row
        })
        .collect();
    if !res_nodes.is_empty() {
        roots.push(group_node(
            owner,
            "group:resources",
            "资源槽",
            format!("{}/32", asset.resources.len()),
            res_nodes,
        ));
    }

    roots
}

fn group_node(
    owner: WidgetId,
    key: &str,
    label: &str,
    secondary: String,
    children: Vec<TreeNode>,
) -> TreeNode {
    let mut group = TreeNode::new(label)
        .with_id(eui::virtual_semantics_id(owner, key))
        .with_key(key);
    group.secondary = Some(secondary);
    group.expanded = true;
    group.children = children;
    group
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use eui::UiInput;

    #[test]
    fn hierarchy_panel_lays_out_search_toolbar_and_tree_without_overlap() {
        let (root, panel) = ParticleHierarchyPanel::new();
        let mut scene = UiScene::from_boxed(root);
        for width in [220., 300.] {
            let size = Vec2::new(width, 500.);
            scene.update(size, UiInput::default());

            let search = scene.with_widget(panel.search, Widget::bounds).unwrap();
            let buttons: Vec<_> = [
                panel.solo,
                panel.show_all,
                panel.add_emitter,
                panel.add_path,
                panel.add_anchor,
            ]
            .into_iter()
            .map(|id| scene.with_widget(id, Widget::bounds).unwrap())
            .collect();
            let tree = scene.with_widget(panel.tree, Widget::bounds).unwrap();
            let footer = scene.with_widget(panel.footer, Widget::bounds).unwrap();

            assert!(search.width() > 100. && search.height() >= 20.);
            for (i, btn) in buttons.iter().enumerate() {
                assert!(
                    btn.min.y >= search.max.y,
                    "button {i} overlaps search bar: {btn:?} vs {search:?}"
                );
                assert!(
                    (btn.min.y - buttons[0].min.y).abs() < 0.5,
                    "button {i} not on same toolbar row: {btn:?} vs {:?}",
                    buttons[0]
                );
                assert!(btn.width() > 0. && btn.height() >= 18.);
                if i > 0 {
                    assert!(
                        btn.min.x >= buttons[i - 1].max.x - 0.5,
                        "button {i} overlaps previous button: {btn:?} vs {:?}",
                        buttons[i - 1]
                    );
                }
            }
            let toolbar_bottom = buttons
                .iter()
                .map(|b| b.max.y)
                .fold(0.0_f32, f32::max);
            let mut scroll_bounds = None;
            scene.root().visit_all_children(&mut |w| {
                if w.as_any().is::<ScrollView>() {
                    scroll_bounds = Some(w.bounds());
                }
            });
            let scroll = scroll_bounds.expect("hierarchy scroll view");
            assert!(
                scroll.min.y >= toolbar_bottom,
                "scroll overlaps toolbar: {scroll:?} vs toolbar_bottom={toolbar_bottom}"
            );
            assert!(
                scroll.max.y <= footer.min.y + 0.5,
                "scroll overlaps footer: {scroll:?} vs {footer:?}"
            );
            assert!(
                scroll.height() > 350.,
                "scroll/tree area should fill remaining space, got height={}",
                scroll.height()
            );
            assert!(
                tree.min.y >= toolbar_bottom,
                "tree overlaps toolbar: {tree:?} vs toolbar_bottom={toolbar_bottom}"
            );
        }
    }
}
