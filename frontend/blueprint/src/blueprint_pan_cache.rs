//! 可重建的视图局部绘制投影；相机平移不属于作者编辑。
use crate::blueprint_paint::{BlueprintPaint, NodeHeader};
use crate::blueprint_surface::variable_access::{VariableAccessTitles, variable_access_title};
use crate::blueprint_surface::wire_feedback::{WirePreview, presented_edges};
use blueprint_editor::{BlueprintEditor, NodeId};
use cell_graphics::UiMesh;
use eui::Renderer;
use math::{Rect, Vec2};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// 最后手动展开的卡片排在普通节点之后。保留文档下标供引脚、空间索引和连线使用。
pub(crate) fn stacked_nodes(
    nodes: &[blueprint_editor::BlueprintNode],
    front: Option<NodeId>,
) -> impl DoubleEndedIterator<Item = (usize, &blueprint_editor::BlueprintNode)> {
    let raised = front.and_then(|id| nodes.iter().enumerate().find(|(_, n)| n.id == id));
    nodes
        .iter()
        .enumerate()
        .filter(move |(_, n)| Some(n.id) != front)
        .chain(raised)
}

/// 视图局部节点/连线 Mesh 缓存，以弱来源和几何证明复用，不保活作者图。
pub(crate) struct PanCache {
    colors: crate::blueprint_theme::CanvasColors,
    expanded_print: BTreeSet<NodeId>,
    pub(crate) front_print: Option<NodeId>,
    expanded_print_revision: u64,
    node_meshes: BTreeMap<NodeId, NodeSlice>,
    wire_mesh: Arc<UiMesh>,
    pub node_rebuilds: u64,
    pub wire_rebuilds: u64,
    document: Option<std::sync::Weak<BlueprintEditor>>,
    geometry: Option<crate::geometry_snapshot::GeometrySnapshot>,
    epoch: u64,
    wire_preview: Option<WirePreview>,
    selected: Vec<NodeId>,
    scale: f32,
    icons: Option<eui::IconPaintStamp>,
    input_icons: Option<BTreeMap<NodeId, eui::IconRef>>,
    variable_titles: Option<Arc<VariableAccessTitles>>,
    mesh: Arc<UiMesh>,
    rejected: bool,
    byte_budget: usize,
    pub rebuilds: u64,
    pub hits: u64,
}
/// 单节点绘制所需的局部快照、选择与连接标记及其不可变 Mesh。
struct NodeSlice {
    node: blueprint_editor::BlueprintNode,
    selected: bool,
    connected: Vec<usize>,
    header_icon: Option<eui::IconRef>,
    header_title: Option<String>,
    mesh: Arc<UiMesh>,
}

impl Default for PanCache {
    fn default() -> Self {
        Self {
            colors: Default::default(),
            expanded_print: BTreeSet::new(),
            front_print: None,
            expanded_print_revision: 0,
            node_meshes: BTreeMap::new(),
            wire_mesh: Arc::default(),
            node_rebuilds: 0,
            wire_rebuilds: 0,
            document: None,
            geometry: None,
            epoch: 0,
            wire_preview: None,
            selected: Vec::new(),
            scale: 0.,
            icons: None,
            input_icons: None,
            variable_titles: None,
            mesh: Arc::default(),
            rejected: false,
            byte_budget: 64 * 1024 * 1024,
            rebuilds: 0,
            hits: 0,
        }
    }
}

impl PanCache {
    pub(crate) fn set_colors(&mut self, colors: crate::blueprint_theme::CanvasColors) {
        if self.colors != colors {
            // 旧的顶点颜色不再有效。折叠状态和统计信息独立于可重建的网格。
            self.colors = colors;
            self.document = None;
            self.geometry = None;
            self.node_meshes.clear();
            self.wire_mesh = Arc::default();
            self.mesh = Arc::default();
        }
    }

    /// 动态覆盖层只能复用同一份文档和相同连线草稿的连接状态。
    pub(crate) fn connected_pins(
        &self,
        document: &Arc<BlueprintEditor>,
        preview: Option<WirePreview>,
        node: NodeId,
    ) -> Option<&[usize]> {
        if self.wire_preview != preview
            || !self.document.as_ref()?.ptr_eq(&Arc::downgrade(document))
        {
            return None;
        }
        Some(&self.node_meshes.get(&node)?.connected)
    }

    pub(crate) fn toggle_print(&mut self, id: NodeId) {
        if !self.expanded_print.remove(&id) {
            self.expanded_print.insert(id);
            self.front_print = Some(id);
        } else if self.front_print == Some(id) {
            self.front_print = None;
        }
        self.expanded_print_revision = self.expanded_print_revision.wrapping_add(1);
        self.document = None;
        self.node_meshes.remove(&id);
    }

    pub(crate) fn expanded_print_revision(&self) -> u64 {
        self.expanded_print_revision
    }

    pub(crate) fn print_folded(&self, id: NodeId, document: &BlueprintEditor) -> bool {
        !self.expanded_print.contains(&id)
            && !document.connections.iter().any(|edge| {
                edge.to_node == id && BlueprintPaint::PRINT_ADVANCED.contains(&edge.to_pin)
            })
    }

    #[cfg(test)]
    pub fn paint(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: Option<NodeId>,
        viewport: Rect,
        transform: (Vec2, f32),
    ) -> bool {
        let (origin, scale) = transform;
        self.prepare(r, document, epoch, selected, scale)
            && r.draw_mesh_translated_clipped(&self.mesh, viewport, origin)
                .is_ok()
    }

    pub fn mesh(&self) -> &Arc<UiMesh> {
        &self.mesh
    }

    /// 高亮与静态线叠加在节点后方，复用普通画布的既有网格切片。
    pub fn paint_with_wire_overlay(
        &self,
        r: &mut Renderer,
        document: &BlueprintEditor,
        viewport: Rect,
        origin: Vec2,
        overlay: impl FnOnce(&mut Renderer),
    ) -> bool {
        let capture = r.begin_capture();
        if r.draw_mesh_translated_clipped(&self.wire_mesh, viewport, origin)
            .is_err()
        {
            return false;
        }
        overlay(r);
        for (_, node) in stacked_nodes(&document.nodes, self.front_print) {
            if let Some(piece) = self.node_meshes.get(&node.id)
                && r.draw_mesh_translated_clipped(&piece.mesh, viewport, origin)
                    .is_err()
            {
                r.end_capture(capture);
                return false;
            }
        }
        true
    }

    #[cfg(test)]
    pub fn prepare(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: Option<NodeId>,
        scale: f32,
    ) -> bool {
        self.prepare_selection(r, document, epoch, selected.as_slice(), scale)
    }

    /// 按当前缩放构建一次；CPU 重放和保留式 GPU 图层使用同一不可变几何、完整选择和图集来源。
    #[cfg(test)]
    pub fn prepare_selection(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: &[NodeId],
        scale: f32,
    ) -> bool {
        self.prepare_selection_with_wires(
            r, document, epoch, selected, scale, None, None, None, None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_selection_with_wires(
        &mut self,
        r: &mut Renderer,
        document: &Arc<BlueprintEditor>,
        epoch: u64,
        selected: &[NodeId],
        scale: f32,
        wire_preview: Option<WirePreview>,
        input_icons: Option<&BTreeMap<NodeId, eui::IconRef>>,
        variable_titles: Option<&Arc<VariableAccessTitles>>,
        formulas: Option<&crate::blueprint_paint::FormulaCache>,
    ) -> bool {
        if r.font_error().is_some() {
            return false;
        }
        // 更大文档沿用仅处理可见内容的路径，不分配无界缓存。
        if document.nodes.len() > 1024
            || document.connections.len() > 4096
            || crate::organization_view::organization_active(document)
        {
            return false;
        }
        let same_variable_titles = match (self.variable_titles.as_ref(), variable_titles) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        let valid = self
            .document
            .as_ref()
            .is_some_and(|old| std::sync::Weak::ptr_eq(old, &Arc::downgrade(document)))
            && self.epoch == epoch
            && self.wire_preview == wire_preview
            && self.input_icons.as_ref() == input_icons
            && same_variable_titles
            && self.selected == selected
            && self.scale == scale
            && self.icons == r.icon_paint_stamp()
            && (self.rejected || r.mesh_is_reusable(&self.mesh));
        if valid && self.rejected {
            return false;
        }
        if !valid {
            let nodes: BTreeMap<_, _> = document.nodes.iter().map(|n| (n.id, n)).collect();
            let connected: BTreeSet<_> = presented_edges(document, wire_preview)
                .flat_map(|e| [(e.from_node, e.from_pin), (e.to_node, e.to_pin)])
                .collect();
            let atlas_same = self.icons == r.icon_paint_stamp();
            let wire_same = self.scale == scale
                && self.wire_preview == wire_preview
                && atlas_same
                && self
                    .geometry
                    .as_ref()
                    .is_some_and(|old| old.matches(document))
                && r.mesh_is_reusable(&self.wire_mesh);
            if !wire_same {
                self.wire_mesh = Arc::new(r.capture_unclipped(|r| {
                    for edge in presented_edges(document, wire_preview) {
                        let (Some(from), Some(to)) =
                            (nodes.get(&edge.from_node), nodes.get(&edge.to_node))
                        else {
                            continue;
                        };
                        let Some(a) = BlueprintPaint::pin_screen_position(
                            from,
                            from.position,
                            edge.from_pin,
                            Vec2::ZERO,
                            scale,
                        ) else {
                            continue;
                        };
                        let Some(b) = BlueprintPaint::pin_screen_position(
                            to,
                            to.position,
                            edge.to_pin,
                            Vec2::ZERO,
                            scale,
                        ) else {
                            continue;
                        };
                        BlueprintPaint::draw_themed_wire_at_scale(
                            self.colors,
                            r,
                            a,
                            b,
                            edge.data_type,
                            1.,
                            scale,
                        );
                        if let Some(target) = to.pin(edge.to_pin) {
                            BlueprintPaint::draw_conversion_mark(
                                self.colors,
                                r,
                                b,
                                edge.data_type,
                                target.data_type,
                                scale,
                            );
                        }
                    }
                }));
                self.wire_rebuilds += 1;
            }
            let all = Rect::from_min_max(Vec2::splat(-1e9), Vec2::splat(1e9));
            self.node_meshes.retain(|id, _| nodes.contains_key(id));
            for node in &document.nodes {
                let selected = selected.contains(&node.id);
                let pins: Vec<_> = connected
                    .range((node.id, 0)..=(node.id, usize::MAX))
                    .map(|(_, pin)| *pin)
                    .collect();
                let header_icon = input_icons.and_then(|icons| icons.get(&node.id));
                let header_title =
                    variable_titles.and_then(|titles| variable_access_title(node, titles));
                let valid = self.node_meshes.get(&node.id).is_some_and(|cached| {
                    crate::organization_view::same_node_paint(&cached.node, node)
                        && cached.selected == selected
                        && cached.connected == pins
                        && cached.header_icon.as_ref() == header_icon
                        && cached.header_title.as_deref() == header_title
                        && self.scale == scale
                        && atlas_same
                        && r.mesh_is_reusable(&cached.mesh)
                });
                if !valid {
                    let projected = (node.template == blueprint_editor::NodeTemplate::PrintString)
                        .then(|| {
                            let mut copy = node.clone();
                            let folded = !self.expanded_print.contains(&node.id)
                                && !BlueprintPaint::PRINT_ADVANCED.clone().any(|i| pins.contains(&i));
                            copy.size.y = BlueprintPaint::print_height(folded, node.size.y);
                            copy
                        });
                    let piece = r.capture_unclipped(|r| {
                        let node = projected.as_ref().unwrap_or(node);
                        BlueprintPaint::draw_node_with_pin_state_layers(
                            self.colors,
                            r,
                            &connected,
                            all,
                            node,
                            selected,
                            node.position,
                            (Vec2::ZERO, scale),
                            NodeHeader {
                                icon: header_icon,
                                title: header_title,
                            },
                            None,
                            formulas,
                            |_, _| {},
                        );
                    });
                    self.node_meshes.insert(
                        node.id,
                        NodeSlice {
                            node: node.clone(),
                            selected,
                            connected: pins,
                            header_icon: header_icon.cloned(),
                            header_title: header_title.map(str::to_owned),
                            mesh: Arc::new(piece),
                        },
                    );
                    self.node_rebuilds += 1;
                }
            }
            let mut replay_error = false;
            let mesh = r.capture_unclipped(|r| {
                replay_error |= r
                    .draw_mesh_translated_clipped(&self.wire_mesh, all, Vec2::ZERO)
                    .is_err();
                for (_, node) in stacked_nodes(&document.nodes, self.front_print) {
                    if let Some(piece) = self.node_meshes.get(&node.id) {
                        replay_error |= r
                            .draw_mesh_translated_clipped(&piece.mesh, all, Vec2::ZERO)
                            .is_err();
                    }
                }
            });
            if replay_error {
                self.node_meshes.clear();
                self.document = None;
                self.geometry = None;
                return false;
            }
            let bytes = mesh.vertices.len() * std::mem::size_of::<cell_graphics::Vertex>()
                + mesh.indices.len() * 4
                + mesh.glyphs.len() * std::mem::size_of::<cell_graphics::GlyphQuad>();
            self.document = Some(Arc::downgrade(document));
            if !wire_same {
                self.geometry = crate::geometry_snapshot::GeometrySnapshot::capture(document);
            }
            self.epoch = epoch;
            self.wire_preview = wire_preview;
            self.input_icons = input_icons.cloned();
            self.variable_titles = variable_titles.cloned();
            self.selected = selected.to_vec();
            self.scale = scale;
            self.icons = r.icon_paint_stamp();
            // 全图捕获可能为视口外节点准备字形。失败后绝不缓存空节点，
            // 让下一次无输入重画直接绘制可见区域，保留宿主的整帧错误。
            self.rejected = bytes > self.byte_budget || r.font_error().is_some();
            if self.rejected {
                // 平移遇到已拒绝投影时直接回退，不应先重复重建该投影。
                self.mesh = Arc::default();
                self.node_meshes.clear();
                self.wire_mesh = Arc::default();
                return false;
            }
            self.mesh = Arc::new(mesh);
            self.rebuilds += 1;
        } else {
            self.hits += 1;
        }
        true
    }
}

#[cfg(test)]
#[path = "blueprint_pan_cache_tests.rs"]
mod tests;

#[cfg(test)]
mod expired_geometry_source_tests {
    use super::*;
    #[test]
    fn expired_display_scalar_replacement_reuses_wires_but_geometry_change_rebuilds() {
        let mut graph = BlueprintEditor::new();
        let source = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let target = graph.add_node(
            blueprint_editor::NodeTemplate::PrintString,
            Vec2::new(400., 50.),
        );
        graph.connect(source, 0, target, 1).unwrap();
        let original = Arc::new(graph);
        let weak = Arc::downgrade(&original);
        let mut font = eui::FontAtlas::default();
        let mut cache = PanCache::default();
        assert!(cache.prepare(&mut Renderer::new(&mut font, None), &original, 0, None, 1.));
        let nodes = cache.node_rebuilds;
        let wires = cache.wire_rebuilds;
        let mut replacement = (*original).clone();
        replacement.node_mut(source).unwrap().property = blueprint_editor::NodeProperty::Float(9.);
        drop(original);
        assert!(
            weak.upgrade().is_none(),
            "cache must not keep a graph alive"
        );
        let replacement = Arc::new(replacement);
        assert!(cache.prepare(
            &mut Renderer::new(&mut font, None),
            &replacement,
            1,
            None,
            1.
        ));
        assert_eq!(cache.node_rebuilds, nodes + 1);
        assert_eq!(cache.wire_rebuilds, wires);
        let mut moved = (*replacement).clone();
        moved.node_mut(source).unwrap().position.x += 20.;
        drop(replacement);
        assert!(cache.prepare(
            &mut Renderer::new(&mut font, None),
            &Arc::new(moved),
            2,
            None,
            1.
        ));
        assert_eq!(cache.wire_rebuilds, wires + 1);
    }
}
