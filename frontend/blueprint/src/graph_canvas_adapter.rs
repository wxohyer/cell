//! Thin coexistence adapter bridging `frontend/blueprint` to the domain-agnostic
//! `graph_canvas` kernel with a runtime A/B backend toggle (`Legacy` vs `GraphCanvas`).
//!
//! Design invariants:
//! - Single source of truth remains `blueprint_editor::BlueprintEditor` (zero second state copy).
//! - Legacy `blueprint_paint/wire.rs` is untouched so old & new renderers coexist safely.
//! - All newly introduced config/presentation fields carry `#[serde(default)]` for full
//!   backwards compatibility with existing `.cell` project files.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};

use blueprint_editor::{
    BlueprintConnection, BlueprintEditKind, BlueprintEditor, BlueprintPinId, NodeId,
    PinDirection as BpPinDirection, PinType,
};
use graph_canvas::{
    ConnectDecision, DiagnosticSeverity, GraphCamera, GraphCommand, GraphCommentView,
    GraphDiagnosticBadge, GraphHostDelegate, GraphId, GraphNodeView, GraphPinView,
    GraphSelectionIntent, GraphSelectionState, GraphViewModel, GraphWireView, GridStyleTokens,
    MarqueeMatchMode, MarqueeSession, NodeBatchParams, NodeKey, NodeLayoutCache, NodePinGpuBatch,
    NodePinInteractionState, NullSlotWidgetBuilder, PinDirection, PinKey, PinShape, RerouteAnchor,
    RerouteKey, TabletWireInteraction, WireGeometryCache, WireKey, WireKind, WireQualityConfig,
    WireStyleTokens, WireSyncParams, ZoomDecoupledTextCache, ZoomTextConfig,
    selection_or_all_world_bounds,
};
use math::{Color32, Rect, Vec2};
use render::{GraphCanvasDrawData, GraphCanvasGpuTarget, GraphGpuFrameStats};
use serde::{Deserialize, Serialize};
use web_time::Instant;

use crate::blueprint_paint::{self, BlueprintGpuFrame};
use crate::blueprint_theme::CanvasColors;

/// Runtime A/B switch for blueprint canvas rendering backend.
///
/// Defaults to [`Self::Legacy`] during Phase 3 gradual rollout until real-device sign-off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlueprintCanvasBackend {
    #[default]
    Legacy,
    GraphCanvas,
}

/// Optional persisted/runtime configuration for the `graph_canvas` blueprint adapter.
///
/// Every field uses `#[serde(default)]` so legacy project payloads (`{}` or missing keys)
/// deserialize without errors or migrations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlueprintCanvasAdapterConfig {
    pub backend: BlueprintCanvasBackend,
    pub wire_style: WireStyleTokens,
    pub wire_quality: WireQualityConfig,
    pub grid_style: GridStyleTokens,
    pub text_config: ZoomTextConfig,
    /// Optional per-edge presentation reroute anchors keyed by canonical edge hash string.
    pub reroutes_by_edge: BTreeMap<String, Vec<RerouteAnchor>>,
}

impl Default for BlueprintCanvasAdapterConfig {
    fn default() -> Self {
        Self {
            backend: BlueprintCanvasBackend::Legacy,
            wire_style: WireStyleTokens::dark(),
            wire_quality: WireQualityConfig::high(),
            grid_style: GridStyleTokens::dark(),
            text_config: ZoomTextConfig::default(),
            reroutes_by_edge: BTreeMap::new(),
        }
    }
}

/// Stable opaque key mapping between `blueprint_editor` IDs and `graph_canvas` keys.
#[derive(Clone, Debug, Default)]
pub struct BlueprintIdMap {
    pub node_to_key: HashMap<NodeId, NodeKey>,
    pub key_to_node: HashMap<NodeKey, NodeId>,
    pub pin_to_key: HashMap<(NodeId, BlueprintPinId), PinKey>,
    pub key_to_pin: HashMap<PinKey, (NodeId, usize, BlueprintPinId)>,
    pub wire_to_edge: HashMap<WireKey, BlueprintConnection>,
    pub edge_to_wire: HashMap<u64, WireKey>,
}

fn stable_hash64(value: &(impl Hash + ?Sized)) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Canonical stable key for one blueprint connection edge (for reroute attachment & wire identity).
pub fn connection_edge_hash(edge: &BlueprintConnection) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    edge.from_node.hash(&mut hasher);
    edge.from_pin.hash(&mut hasher);
    edge.to_node.hash(&mut hasher);
    edge.to_pin.hash(&mut hasher);
    hasher.finish()
}

/// Read-only runtime/debug overlay context projected onto the blueprint graph (e.g. `frame.pc` faults).
#[derive(Clone, Debug, Default)]
pub struct BlueprintProjectionContext {
    pub revision: u64,
    pub primary_node: Option<NodeId>,
    pub selected_nodes: Vec<NodeId>,
    pub selected_wire: Option<(NodeId, BlueprintPinId)>,
    /// Active VM execution `frame.pc` node (if paused or stepping).
    pub active_pc_node: Option<NodeId>,
    /// Faulted `frame.pc` node with error detail (highlights node + connected wires in red).
    pub fault_pc_node: Option<(NodeId, String)>,
    pub dark_theme: bool,
}

/// Ephemeral read-only [`GraphViewModel`] projected directly from [`BlueprintEditor`].
pub struct BlueprintGraphProjection {
    graph_id: GraphId,
    revision: u64,
    nodes: Vec<GraphNodeView>,
    wires: Vec<GraphWireView>,
    comments: Vec<GraphCommentView>,
    diagnostics: Vec<GraphDiagnosticBadge>,
    pub id_map: BlueprintIdMap,
}

impl BlueprintGraphProjection {
    /// Projects `&BlueprintEditor` into a domain-agnostic [`GraphViewModel`] without copying
    /// authoring authority.
    pub fn from_editor(
        editor: &BlueprintEditor,
        ctx: &BlueprintProjectionContext,
        reroutes_by_edge: &BTreeMap<String, Vec<RerouteAnchor>>,
    ) -> Self {
        let mut id_map = BlueprintIdMap::default();
        let mut nodes = Vec::with_capacity(editor.nodes.len());
        let mut wires = Vec::with_capacity(editor.connections.len());
        let mut diagnostics = Vec::new();

        let colors = if ctx.dark_theme {
            CanvasColors::default()
        } else {
            CanvasColors::from_theme(&eui::Theme::light())
        };

        let fault_node_id = ctx.fault_pc_node.as_ref().map(|(id, _)| *id);

        // 1. Project nodes and pins.
        for bp_node in &editor.nodes {
            let n_key = NodeKey(stable_hash64(&bp_node.id));
            id_map.node_to_key.insert(bp_node.id, n_key);
            id_map.key_to_node.insert(n_key, bp_node.id);

            let mut inputs = Vec::new();
            let mut outputs = Vec::new();

            for (pin_idx, pin_def) in bp_node.pins().into_iter().enumerate() {
                let Some(bp_pin_id) = bp_node.pin_id(pin_idx) else {
                    continue;
                };
                let p_key = PinKey(stable_hash64(&(bp_node.id, bp_pin_id)));
                id_map.pin_to_key.insert((bp_node.id, bp_pin_id), p_key);
                id_map
                    .key_to_pin
                    .insert(p_key, (bp_node.id, pin_idx, bp_pin_id));

                let connected = editor.connections.iter().any(|c| {
                    (c.from_node == bp_node.id && c.from_pin == pin_idx)
                        || (c.to_node == bp_node.id && c.to_pin == pin_idx)
                });
                let direction = match pin_def.direction {
                    BpPinDirection::Input => PinDirection::Input,
                    BpPinDirection::Output => PinDirection::Output,
                };
                let shape = match pin_def.data_type {
                    PinType::Flow => PinShape::ExecArrow,
                    PinType::Vector | PinType::Color => PinShape::Diamond,
                    PinType::Object => PinShape::Square,
                    _ => PinShape::Circle,
                };
                let color = blueprint_paint::pin_color(pin_def.data_type);
                let pin_view = GraphPinView {
                    key: p_key,
                    node: n_key,
                    direction,
                    label: pin_def.label.to_string(),
                    type_tag: format!("{:?}", pin_def.data_type),
                    color,
                    shape,
                    connected,
                    has_inline_slot: direction == PinDirection::Input
                        && !connected
                        && pin_def.data_type != PinType::Flow,
                    local_offset: None,
                };
                match direction {
                    PinDirection::Input => inputs.push(pin_view),
                    PinDirection::Output => outputs.push(pin_view),
                }
            }

            let is_fault = fault_node_id == Some(bp_node.id);
            let is_active_pc = ctx.active_pc_node == Some(bp_node.id);
            let selected = ctx.selected_nodes.contains(&bp_node.id);

            if let Some((f_id, msg)) = &ctx.fault_pc_node
                && *f_id == bp_node.id
            {
                diagnostics.push(GraphDiagnosticBadge::error_on_node(
                    n_key,
                    "frame.pc FAULT",
                    msg.clone(),
                ));
            } else if is_active_pc {
                diagnostics.push(GraphDiagnosticBadge {
                    severity: DiagnosticSeverity::Info,
                    node: Some(n_key),
                    pin: None,
                    wire: None,
                    label: "frame.pc".into(),
                    detail: "Active execution node".into(),
                    color: Some(Color32::from_rgb(76, 209, 132)),
                });
            }

            nodes.push(GraphNodeView {
                key: n_key,
                title: bp_node.title.clone(),
                subtitle: None,
                category: format!("{:?}", bp_node.template),
                position: bp_node.position,
                size: bp_node.size,
                header_color: colors.header(bp_node.template, bp_node.enabled),
                body_color: None,
                selected,
                dimmed: !bp_node.enabled,
                has_error: is_fault,
                is_reroute: false,
                inputs,
                outputs,
            });
        }

        // 2. Project wires (including `frame.pc` error wire highlight and optional Reroute anchors).
        for edge in &editor.connections {
            let (Some(&from_node_key), Some(&to_node_key)) = (
                id_map.node_to_key.get(&edge.from_node),
                id_map.node_to_key.get(&edge.to_node),
            ) else {
                continue;
            };
            let (Some(from_bp_pin), Some(to_bp_pin)) = (
                editor
                    .node(edge.from_node)
                    .and_then(|n| n.pin_id(edge.from_pin)),
                editor.node(edge.to_node).and_then(|n| n.pin_id(edge.to_pin)),
            ) else {
                continue;
            };
            let (Some(&from_pin_key), Some(&to_pin_key)) = (
                id_map.pin_to_key.get(&(edge.from_node, from_bp_pin)),
                id_map.pin_to_key.get(&(edge.to_node, to_bp_pin)),
            ) else {
                continue;
            };

            let edge_hash = connection_edge_hash(edge);
            let wire_key = WireKey(edge_hash);
            id_map.wire_to_edge.insert(wire_key, *edge);
            id_map.edge_to_wire.insert(edge_hash, wire_key);

            let selected = ctx.selected_wire.is_some_and(|(n_id, p_id)| {
                (n_id == edge.from_node && p_id == from_bp_pin)
                    || (n_id == edge.to_node && p_id == to_bp_pin)
            });
            let touches_fault =
                fault_node_id == Some(edge.from_node) || fault_node_id == Some(edge.to_node);
            let touches_active_pc =
                ctx.active_pc_node == Some(edge.from_node) || ctx.active_pc_node == Some(edge.to_node);

            if touches_fault {
                let detail = ctx
                    .fault_pc_node
                    .as_ref()
                    .map(|(_, d)| d.clone())
                    .unwrap_or_else(|| "Runtime fault on frame.pc".into());
                diagnostics.push(GraphDiagnosticBadge::error_on_wire(
                    wire_key,
                    "frame.pc ERROR",
                    detail,
                ));
            }

            let reroutes = reroutes_by_edge
                .get(&edge_hash.to_string())
                .cloned()
                .unwrap_or_default();

            wires.push(GraphWireView {
                key: wire_key,
                from_pin: from_pin_key,
                to_pin: to_pin_key,
                from_node: from_node_key,
                to_node: to_node_key,
                kind: if edge.data_type == PinType::Flow {
                    WireKind::Exec
                } else {
                    WireKind::Data
                },
                color: blueprint_paint::pin_color(edge.data_type),
                selected,
                hovered: false,
                has_error: touches_fault,
                dimmed: false,
                pulse_u: if touches_active_pc || touches_fault {
                    Some(0.5)
                } else {
                    None
                },
                reroutes,
            });
        }

        Self {
            graph_id: GraphId(1),
            revision: ctx.revision,
            nodes,
            wires,
            comments: Vec::new(),
            diagnostics,
            id_map,
        }
    }
}

impl GraphViewModel for BlueprintGraphProjection {
    fn graph_id(&self) -> GraphId {
        self.graph_id
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn nodes(&self) -> &[GraphNodeView] {
        &self.nodes
    }

    fn wires(&self) -> &[GraphWireView] {
        &self.wires
    }

    fn comments(&self) -> &[GraphCommentView] {
        &self.comments
    }

    fn diagnostics(&self) -> &[GraphDiagnosticBadge] {
        &self.diagnostics
    }
}

/// Semantic actions emitted by [`BlueprintGraphDelegate`] for the blueprint frontend host.
#[derive(Clone, Debug, PartialEq)]
pub enum BlueprintAdapterEvent {
    Edit(BlueprintEditKind),
    Undo,
    Redo,
    Select {
        nodes: Vec<NodeId>,
        primary: Option<NodeId>,
        wire: Option<(NodeId, BlueprintPinId)>,
    },
    ContextMenu {
        screen_pos: Vec2,
        world_pos: Vec2,
        hit_node: Option<NodeId>,
        hit_wire: Option<BlueprintConnection>,
    },
    RerouteUpdated {
        edge_hash: String,
        reroutes: Vec<RerouteAnchor>,
    },
}

/// Thin [`GraphHostDelegate`] translating `graph_canvas` interactions into canonical
/// `BlueprintEditKind` & host events while enforcing exact `BlueprintEditor` pin compatibility.
pub struct BlueprintGraphDelegate<'a> {
    editor: &'a BlueprintEditor,
    id_map: &'a BlueprintIdMap,
    reroutes_by_edge: &'a mut BTreeMap<String, Vec<RerouteAnchor>>,
    next_reroute_id: u64,
    pub events: Vec<BlueprintAdapterEvent>,
}

impl<'a> BlueprintGraphDelegate<'a> {
    pub fn new(
        editor: &'a BlueprintEditor,
        id_map: &'a BlueprintIdMap,
        reroutes_by_edge: &'a mut BTreeMap<String, Vec<RerouteAnchor>>,
    ) -> Self {
        Self {
            editor,
            id_map,
            reroutes_by_edge,
            next_reroute_id: 1,
            events: Vec::new(),
        }
    }

    fn resolve_pin(&self, key: PinKey) -> Option<(NodeId, usize, BlueprintPinId, blueprint_editor::PinDefinition)> {
        let &(node_id, pin_idx, pin_id) = self.id_map.key_to_pin.get(&key)?;
        let pin_def = self.editor.node(node_id)?.pin(pin_idx)?.clone();
        Some((node_id, pin_idx, pin_id, pin_def))
    }
}

impl GraphHostDelegate for BlueprintGraphDelegate<'_> {
    fn can_connect(&self, from: PinKey, to: PinKey) -> ConnectDecision {
        if from == to {
            return ConnectDecision::Reject {
                reason: "Cannot connect a pin to itself".into(),
            };
        }
        let (Some((from_node, _, _, from_def)), Some((to_node, _, _, to_def))) =
            (self.resolve_pin(from), self.resolve_pin(to))
        else {
            return ConnectDecision::Reject {
                reason: "Pin not found in BlueprintEditor".into(),
            };
        };
        if from_node == to_node {
            return ConnectDecision::Reject {
                reason: "Cannot connect pins on the same node".into(),
            };
        }
        let (out_def, in_def) = match (from_def.direction, to_def.direction) {
            (BpPinDirection::Output, BpPinDirection::Input) => (from_def, to_def),
            (BpPinDirection::Input, BpPinDirection::Output) => (to_def, from_def),
            _ => {
                return ConnectDecision::Reject {
                    reason: "Must connect an Output pin to an Input pin".into(),
                };
            }
        };
        if !in_def.data_type.accepts(out_def.data_type) {
            return ConnectDecision::Reject {
                reason: format!(
                    "Incompatible pin types: {:?} -> {:?}",
                    out_def.data_type, in_def.data_type
                ),
            };
        }
        if crate::blueprint_paint::is_implicit_conversion(out_def.data_type, in_def.data_type) {
            ConnectDecision::AllowWithConversion {
                label: format!("{:?} -> {:?}", out_def.data_type, in_def.data_type),
            }
        } else {
            ConnectDecision::Allow
        }
    }

    fn on_command(&mut self, command: GraphCommand) {
        match command {
            GraphCommand::MoveNodes(moves) => {
                let mapped: Vec<(NodeId, Vec2)> = moves
                    .into_iter()
                    .filter_map(|(k, pos)| self.id_map.key_to_node.get(&k).map(|&id| (id, pos)))
                    .collect();
                if mapped.len() == 1 {
                    let (node, position) = mapped[0];
                    self.events
                        .push(BlueprintAdapterEvent::Edit(BlueprintEditKind::Move {
                            node,
                            position,
                        }));
                } else if mapped.len() > 1 {
                    self.events
                        .push(BlueprintAdapterEvent::Edit(BlueprintEditKind::MoveMany {
                            positions: mapped,
                        }));
                }
            }
            GraphCommand::ConnectPins { from, to } => {
                if !self.can_connect(from, to).is_allowed() {
                    return;
                }
                let (Some((fn_id, _, fp_id, f_def)), Some((tn_id, _, tp_id, t_def))) =
                    (self.resolve_pin(from), self.resolve_pin(to))
                else {
                    return;
                };
                let (from_node, from_pin, to_node, to_pin) =
                    if f_def.direction == BpPinDirection::Output && t_def.direction == BpPinDirection::Input {
                        (fn_id, fp_id, tn_id, tp_id)
                    } else {
                        (tn_id, tp_id, fn_id, fp_id)
                    };
                self.events
                    .push(BlueprintAdapterEvent::Edit(BlueprintEditKind::Connect {
                        from_node,
                        from_pin,
                        to_node,
                        to_pin,
                    }));
            }
            GraphCommand::DisconnectWire(wire) => {
                if let Some(edge) = self.id_map.wire_to_edge.get(&wire)
                    && let Some(pin) = self.editor.node(edge.to_node).and_then(|n| n.pin_id(edge.to_pin))
                {
                    self.events
                        .push(BlueprintAdapterEvent::Edit(BlueprintEditKind::Disconnect {
                            node: edge.to_node,
                            pin,
                        }));
                }
            }
            GraphCommand::DeleteSelection { nodes, wires } => {
                // Disconnect selected wires first, then delete selected nodes atomically.
                for w in wires {
                    if let Some(edge) = self.id_map.wire_to_edge.get(&w)
                        && let Some(pin) =
                            self.editor.node(edge.to_node).and_then(|n| n.pin_id(edge.to_pin))
                    {
                        self.events.push(BlueprintAdapterEvent::Edit(
                            BlueprintEditKind::Disconnect {
                                node: edge.to_node,
                                pin,
                            },
                        ));
                    }
                }
                let mapped_nodes: Vec<NodeId> = nodes
                    .into_iter()
                    .filter_map(|k| self.id_map.key_to_node.get(&k).copied())
                    .collect();
                if mapped_nodes.len() == 1 {
                    self.events
                        .push(BlueprintAdapterEvent::Edit(BlueprintEditKind::Delete {
                            node: mapped_nodes[0],
                        }));
                } else if mapped_nodes.len() > 1 {
                    self.events
                        .push(BlueprintAdapterEvent::Edit(BlueprintEditKind::DeleteMany {
                            nodes: mapped_nodes,
                        }));
                }
            }
            GraphCommand::InsertReroute {
                wire,
                segment_index,
                world_pos,
            } => {
                if let Some(edge) = self.id_map.wire_to_edge.get(&wire) {
                    let hash_str = connection_edge_hash(edge).to_string();
                    let list = self.reroutes_by_edge.entry(hash_str.clone()).or_default();
                    let id = self.next_reroute_id;
                    self.next_reroute_id += 1;
                    let idx = segment_index.min(list.len());
                    list.insert(
                        idx,
                        RerouteAnchor {
                            key: RerouteKey(id),
                            position: world_pos,
                        },
                    );
                    self.events.push(BlueprintAdapterEvent::RerouteUpdated {
                        edge_hash: hash_str,
                        reroutes: list.clone(),
                    });
                }
            }
            GraphCommand::MoveReroute {
                wire,
                reroute,
                world_pos,
            } => {
                if let Some(edge) = self.id_map.wire_to_edge.get(&wire) {
                    let hash_str = connection_edge_hash(edge).to_string();
                    if let Some(list) = self.reroutes_by_edge.get_mut(&hash_str)
                        && let Some(rr) = list.iter_mut().find(|r| r.key == reroute)
                    {
                        rr.position = world_pos;
                        self.events.push(BlueprintAdapterEvent::RerouteUpdated {
                            edge_hash: hash_str,
                            reroutes: list.clone(),
                        });
                    }
                }
            }
            GraphCommand::Select { nodes, wires } => {
                let mut mapped_nodes: Vec<NodeId> = nodes
                    .into_iter()
                    .filter_map(|k| self.id_map.key_to_node.get(&k).copied())
                    .collect();
                mapped_nodes.sort_unstable();
                mapped_nodes.dedup();
                let primary = mapped_nodes.last().copied();
                let wire_sel = wires.first().and_then(|w| {
                    let edge = self.id_map.wire_to_edge.get(w)?;
                    let pin = self.editor.node(edge.to_node)?.pin_id(edge.to_pin)?;
                    Some((edge.to_node, pin))
                });
                self.events.push(BlueprintAdapterEvent::Select {
                    nodes: mapped_nodes,
                    primary,
                    wire: wire_sel,
                });
            }
            GraphCommand::OpenContextMenu {
                screen_pos,
                world_pos,
                hit_node,
                hit_wire,
            } => {
                self.events.push(BlueprintAdapterEvent::ContextMenu {
                    screen_pos,
                    world_pos,
                    hit_node: hit_node.and_then(|k| self.id_map.key_to_node.get(&k).copied()),
                    hit_wire: hit_wire.and_then(|k| self.id_map.wire_to_edge.get(&k).copied()),
                });
            }
            GraphCommand::Undo => self.events.push(BlueprintAdapterEvent::Undo),
            GraphCommand::Redo => self.events.push(BlueprintAdapterEvent::Redo),
        }
    }
}

/// Coexistence runtime state owned by a blueprint canvas view when A/B switching to `GraphCanvas`.
pub struct BlueprintGraphCanvasRuntime {
    pub config: BlueprintCanvasAdapterConfig,
    pub image_id: cell_graphics::paint_image::ExternalImageId,
    pub camera: GraphCamera,
    pub node_layout: NodeLayoutCache,
    pub node_batch: NodePinGpuBatch,
    pub wire_cache: WireGeometryCache,
    pub text_cache: ZoomDecoupledTextCache,
    pub touch_kit: TabletWireInteraction,
    pub selection: GraphSelectionState,
    pub marquee: Option<MarqueeSession>,
    pub marquee_match_mode: MarqueeMatchMode,
    gpu_target: GraphCanvasGpuTarget,
}

impl Default for BlueprintGraphCanvasRuntime {
    fn default() -> Self {
        Self::new(BlueprintCanvasAdapterConfig::default())
    }
}

/// Per-frame viewport, timing, and interaction inputs for [`BlueprintGraphCanvasRuntime::encode_gpu`].
#[derive(Clone, Copy, Debug)]
pub struct BlueprintCanvasEncodeParams<'a> {
    pub projection: &'a BlueprintProjectionContext,
    pub bounds: Rect,
    pub time_sec: f32,
    pub interaction: &'a NodePinInteractionState,
}

impl BlueprintGraphCanvasRuntime {
    pub fn new(config: BlueprintCanvasAdapterConfig) -> Self {
        Self {
            config,
            image_id: cell_graphics::paint_image::ExternalImageId::new(),
            camera: GraphCamera::default(),
            node_layout: NodeLayoutCache::new(),
            node_batch: NodePinGpuBatch::default(),
            wire_cache: WireGeometryCache::new(),
            text_cache: ZoomDecoupledTextCache::new(),
            touch_kit: TabletWireInteraction::default(),
            selection: GraphSelectionState::default(),
            marquee: None,
            marquee_match_mode: MarqueeMatchMode::Directional,
            gpu_target: GraphCanvasGpuTarget::default(),
        }
    }

    /// Synchronizes local `graph_canvas` selection state from authoritative `BlueprintEditor` selection.
    pub fn sync_selection_from_editor(
        &mut self,
        editor: &BlueprintEditor,
        id_map: &BlueprintIdMap,
        selected_nodes: &[NodeId],
        primary: Option<NodeId>,
        selected_wire: Option<(NodeId, BlueprintPinId)>,
    ) {
        let mapped_nodes: Vec<NodeKey> = selected_nodes
            .iter()
            .filter_map(|id| id_map.node_to_key.get(id).copied())
            .collect();
        let mapped_primary = primary.and_then(|id| id_map.node_to_key.get(&id).copied());
        let mapped_wires: Vec<WireKey> = selected_wire
            .into_iter()
            .filter_map(|(node_id, pin_id)| {
                let edge = editor.connections.iter().find(|c| {
                    let from_match = c.from_node == node_id
                        && editor
                            .node(c.from_node)
                            .and_then(|n| n.pin_id(c.from_pin))
                            == Some(pin_id);
                    let to_match = c.to_node == node_id
                        && editor.node(c.to_node).and_then(|n| n.pin_id(c.to_pin))
                            == Some(pin_id);
                    from_match || to_match
                })?;
                id_map.edge_to_wire.get(&connection_edge_hash(edge)).copied()
            })
            .collect();
        self.selection
            .apply_set(mapped_nodes, mapped_wires, mapped_primary);
    }

    /// Handles primary press on a node with full legacy selection semantics.
    ///
    /// Returns `true` if a node drag should begin (multi-select press preserves the whole group).
    pub fn handle_primary_press_node(
        &mut self,
        node: NodeKey,
        intent: GraphSelectionIntent,
        delegate: &mut dyn GraphHostDelegate,
    ) -> bool {
        let (changed, should_drag) = self.selection.press_node(node, intent);
        if changed {
            delegate.on_command(GraphCommand::Select {
                nodes: self.selection.nodes.clone(),
                wires: self.selection.wires.clone(),
            });
        }
        should_drag
    }

    /// Handles primary press on a wire with legacy mutual-exclusion semantics on `Replace`.
    pub fn handle_primary_press_wire(
        &mut self,
        wire: WireKey,
        intent: GraphSelectionIntent,
        delegate: &mut dyn GraphHostDelegate,
    ) {
        if self.selection.select_wire(wire, intent) {
            delegate.on_command(GraphCommand::Select {
                nodes: self.selection.nodes.clone(),
                wires: self.selection.wires.clone(),
            });
        }
    }

    /// Begins a marquee box-selection gesture on blank canvas.
    pub fn begin_marquee(
        &mut self,
        local_pos: Vec2,
        viewport_size: Vec2,
        intent: GraphSelectionIntent,
    ) {
        self.marquee = Some(MarqueeSession::begin(
            local_pos,
            &self.camera,
            viewport_size,
            intent,
            self.marquee_match_mode,
            false,
            &self.selection,
        ));
    }

    /// Begins a forced `Replace` marquee (`Shift + Ctrl/Cmd + Primary`, without `Alt`),
    /// even when the pointer press starts inside a node, pin, or wire.
    pub fn begin_force_marquee(&mut self, local_pos: Vec2, viewport_size: Vec2) {
        self.begin_marquee(local_pos, viewport_size, GraphSelectionIntent::Replace);
    }

    /// Updates the active marquee corner (clamped to canvas viewport).
    pub fn update_marquee(&mut self, local_pos: Vec2, viewport_size: Vec2) {
        if let Some(m) = self.marquee.as_mut() {
            m.update(local_pos, viewport_size);
        }
    }

    /// Steps edge auto-pan while an active marquee drag exceeds the 4px threshold.
    pub fn tick_marquee_edge_pan(
        &mut self,
        local_pos: Vec2,
        viewport_size: Vec2,
        dt: f32,
        pan_bounds: Option<(Vec2, Vec2)>,
    ) -> Vec2 {
        let should_pan = self
            .marquee
            .as_ref()
            .is_some_and(|m| m.exceeded_threshold(&self.camera));
        if !should_pan {
            return Vec2::ZERO;
        }
        self.camera
            .step_edge_auto_pan(local_pos, viewport_size, dt, pan_bounds)
    }

    /// Returns the view-local live marquee selection preview without mutating authoritative selection.
    pub fn active_marquee_preview(
        &self,
        nodes: &[GraphNodeView],
        wires: &[GraphWireView],
    ) -> Option<GraphSelectionState> {
        self.marquee.as_ref().map(|m| {
            m.preview_selection(
                &self.camera,
                nodes,
                wires,
                self.node_layout.world_pin_positions(),
            )
        })
    }

    /// Returns `(screen_rect, is_crossing)` for rendering the active marquee overlay.
    pub fn active_marquee_overlay(&self) -> Option<(Rect, bool)> {
        self.marquee
            .as_ref()
            .map(|m| (m.screen_rect(&self.camera), m.is_crossing(&self.camera)))
    }

    /// Commits the active marquee selection on pointer release and notifies `delegate` if changed.
    pub fn finish_marquee(
        &mut self,
        nodes: &[GraphNodeView],
        wires: &[GraphWireView],
        delegate: &mut dyn GraphHostDelegate,
    ) -> bool {
        let Some(m) = self.marquee.take() else {
            return false;
        };
        let next = m.finish(
            &self.camera,
            nodes,
            wires,
            self.node_layout.world_pin_positions(),
        );
        let changed = self
            .selection
            .apply_set(next.nodes, next.wires, next.primary);
        if changed {
            delegate.on_command(GraphCommand::Select {
                nodes: self.selection.nodes.clone(),
                wires: self.selection.wires.clone(),
            });
        }
        changed
    }

    /// Cancels an active marquee (`Escape` / pointer cancel / focus lost) without mutating selection.
    pub fn cancel_marquee(&mut self) -> bool {
        self.marquee.take().is_some()
    }

    /// Selects all visible nodes (`Cmd/Ctrl + A`).
    pub fn select_all(
        &mut self,
        nodes: &[GraphNodeView],
        delegate: &mut dyn GraphHostDelegate,
    ) -> bool {
        let changed = self
            .selection
            .select_all(nodes.iter().map(|n| n.key), std::iter::empty());
        if changed {
            delegate.on_command(GraphCommand::Select {
                nodes: self.selection.nodes.clone(),
                wires: self.selection.wires.clone(),
            });
        }
        changed
    }

    /// Frames the current node selection (`F` shortcut), falling back to fitting all nodes.
    pub fn focus_selection_or_fit(
        &mut self,
        nodes: &[GraphNodeView],
        viewport_size: Vec2,
    ) -> bool {
        let Some(world_rect) = selection_or_all_world_bounds(nodes, &self.selection.nodes) else {
            return false;
        };
        self.camera.focus_world_rect(world_rect, viewport_size, 56.0)
    }

    /// Deletes currently selected nodes and/or wires (`Delete` / `Backspace`).
    pub fn delete_selection(&mut self, delegate: &mut dyn GraphHostDelegate) -> bool {
        if self.selection.is_empty() {
            return false;
        }
        delegate.on_command(GraphCommand::DeleteSelection {
            nodes: self.selection.nodes.clone(),
            wires: self.selection.wires.clone(),
        });
        true
    }

    #[inline]
    pub fn is_graph_canvas_active(&self) -> bool {
        self.config.backend == BlueprintCanvasBackend::GraphCanvas
    }

    pub fn set_backend(&mut self, backend: BlueprintCanvasBackend) {
        self.config.backend = backend;
    }

    /// Encodes the `graph_canvas` GPU pipeline into `self.image_id` when `GraphCanvas` backend is active.
    pub fn encode_gpu(
        &mut self,
        frame: &mut BlueprintGpuFrame<'_, '_>,
        editor: &BlueprintEditor,
        params: &BlueprintCanvasEncodeParams<'_>,
    ) -> Result<Option<GraphGpuFrameStats>, String> {
        let ctx = params.projection;
        let bounds = params.bounds;
        let time_sec = params.time_sec;
        let interaction = params.interaction;
        if !self.is_graph_canvas_active() {
            return Ok(None);
        }
        let vp_size = bounds.size();
        if vp_size.x <= 1.0 || vp_size.y <= 1.0 {
            return Ok(None);
        }
        let projection =
            BlueprintGraphProjection::from_editor(editor, ctx, &self.config.reroutes_by_edge);
        let visible_world = self.camera.visible_world_rect(vp_size, 64.0);
        let now = Instant::now();

        self.node_layout.sync_nodes(projection.nodes());
        let mut effective_interaction;
        let batch_interaction = if let Some(preview) =
            self.active_marquee_preview(projection.nodes(), projection.wires())
        {
            effective_interaction = interaction.clone();
            effective_interaction.marquee_preview_nodes = Some(preview.node_set());
            &effective_interaction
        } else {
            interaction
        };
        let mut null_slots = NullSlotWidgetBuilder;
        self.node_layout.build_gpu_batch(
            projection.nodes(),
            projection.wires(),
            projection.comments(),
            &NodeBatchParams {
                camera: &self.camera,
                visible_world,
                dark_theme: ctx.dark_theme,
                interaction: batch_interaction,
            },
            &mut null_slots,
            &mut self.node_batch,
        );
        self.wire_cache.sync(
            projection.wires(),
            self.node_layout.world_pin_positions(),
            &WireSyncParams {
                visible_world,
                zoom: self.camera.zoom,
                style: &self.config.wire_style,
                quality: &self.config.wire_quality,
                pointer_up_now: false,
                now,
            },
        );

        let camera_uniform = self.camera.to_gpu_uniform(vp_size, frame.scale_factor);
        let grid_uniform = self.config.grid_style.to_uniform(
            Vec2::ZERO,
            vp_size,
            self.camera.view_origin_world(),
            self.camera.zoom,
            frame.scale_factor,
            false,
        );
        let wire_theme = self.config.wire_style.to_uniform(time_sec);

        let draw_data = GraphCanvasDrawData {
            bounds,
            scale_factor: frame.scale_factor,
            time_sec,
            camera: camera_uniform,
            grid: grid_uniform,
            wire_theme,
            core_wire_segments: self.wire_cache.core_segments(),
            dirty_wire_ranges: self.wire_cache.dirty_core_ranges(),
            orb_wire_segments: self.wire_cache.orb_segments(),
            comment_surfaces: &self.node_batch.comment_surfaces,
            node_surfaces: &self.node_batch.node_surfaces,
            node_depths: &self.node_batch.node_depths,
            pins: &self.node_batch.pins,
            static_batch_revision: None,
            elastic_pull: [self.camera.stretch.pull.x, self.camera.stretch.pull.y],
            elastic_tint_weight: if self.camera.config.elastic_tint_enabled {
                self.camera.config.elastic_tint_weight.clamp(0.0, 1.0)
            } else {
                0.0
            },
            elastic_tint_slope: self.camera.config.elastic_tint_slope.clamp(0.5, 6.0),
            elastic_tint_outer_rgb: self.camera.config.elastic_tint_outer_color,
            elastic_tint_inner_rgb: self.camera.config.elastic_tint_inner_color,
        };

        let stats = self.gpu_target.encode(
            frame.context,
            frame.encoder,
            frame.images,
            self.image_id,
            &draw_data,
        )?;
        Ok(Some(stats))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::NodeTemplate;
    use graph_canvas::ScrollPhase;

    fn build_sample_blueprint() -> (BlueprintEditor, NodeId, NodeId, NodeId) {
        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::new(20.0, 40.0));
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::new(320.0, 40.0));
        let float_lit = editor.add_node(NodeTemplate::Float, Vec2::new(20.0, 220.0));
        // Connect BeginPlay Flow Out (0) -> PrintString Flow In (0).
        editor
            .connect(begin, 0, print, 0)
            .expect("BeginPlay -> PrintString flow connection");
        (editor, begin, print, float_lit)
    }

    #[test]
    fn serde_default_backwards_compatible_with_legacy_project_json() {
        // Legacy project file with `{}` (none of the new adapter fields) must deserialize cleanly.
        let cfg: BlueprintCanvasAdapterConfig =
            serde_json::from_str("{}").expect("legacy empty JSON must deserialize with defaults");
        assert_eq!(cfg.backend, BlueprintCanvasBackend::Legacy);
        assert!(cfg.reroutes_by_edge.is_empty());

        // Runtime A/B toggle switches cleanly to GraphCanvas and round-trips.
        let mut rt = BlueprintGraphCanvasRuntime::new(cfg);
        assert!(!rt.is_graph_canvas_active());
        rt.set_backend(BlueprintCanvasBackend::GraphCanvas);
        assert!(rt.is_graph_canvas_active());
        let encoded = serde_json::to_string(&rt.config).unwrap();
        let decoded: BlueprintCanvasAdapterConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.backend, BlueprintCanvasBackend::GraphCanvas);
    }

    #[test]
    fn parity_connection_compatibility_rules_match_blueprint_editor() {
        let (editor, begin, print, float_lit) = build_sample_blueprint();
        let ctx = BlueprintProjectionContext::default();
        let mut reroutes = BTreeMap::new();
        let proj = BlueprintGraphProjection::from_editor(&editor, &ctx, &reroutes);
        let delegate = BlueprintGraphDelegate::new(&editor, &proj.id_map, &mut reroutes);

        let begin_flow_out = proj.id_map.pin_to_key[&(begin, editor.node(begin).unwrap().pin_id(0).unwrap())];
        let print_flow_in = proj.id_map.pin_to_key[&(print, editor.node(print).unwrap().pin_id(0).unwrap())];
        let print_text_in = proj.id_map.pin_to_key[&(print, editor.node(print).unwrap().pin_id(1).unwrap())];
        let float_out = proj.id_map.pin_to_key[&(float_lit, editor.node(float_lit).unwrap().pin_id(0).unwrap())];

        // Flow -> Flow allowed
        assert_eq!(
            delegate.can_connect(begin_flow_out, print_flow_in),
            ConnectDecision::Allow
        );
        // Flow -> String rejected
        assert!(matches!(
            delegate.can_connect(begin_flow_out, print_text_in),
            ConnectDecision::Reject { .. }
        ));
        // Same-pin rejected
        assert!(matches!(
            delegate.can_connect(begin_flow_out, begin_flow_out),
            ConnectDecision::Reject { .. }
        ));
        // Float -> String parity with BlueprintEditor::connect
        let editor_accepts = editor
            .node(print)
            .unwrap()
            .pin(1)
            .unwrap()
            .data_type
            .accepts(editor.node(float_lit).unwrap().pin(0).unwrap().data_type);
        assert_eq!(
            delegate.can_connect(float_out, print_text_in).is_allowed(),
            editor_accepts
        );
    }

    #[test]
    fn parity_undo_redo_multiselect_delete_and_context_menu() {
        let (editor, begin, print, float_lit) = build_sample_blueprint();
        let ctx = BlueprintProjectionContext::default();
        let mut reroutes = BTreeMap::new();
        let proj = BlueprintGraphProjection::from_editor(&editor, &ctx, &reroutes);
        let mut delegate = BlueprintGraphDelegate::new(&editor, &proj.id_map, &mut reroutes);

        delegate.on_command(GraphCommand::Undo);
        delegate.on_command(GraphCommand::Redo);
        delegate.on_command(GraphCommand::DeleteSelection {
            nodes: vec![proj.id_map.node_to_key[&print], proj.id_map.node_to_key[&float_lit]],
            wires: vec![proj.wires()[0].key],
        });
        delegate.on_command(GraphCommand::OpenContextMenu {
            screen_pos: Vec2::new(200.0, 150.0),
            world_pos: Vec2::new(200.0, 150.0),
            hit_node: Some(proj.id_map.node_to_key[&begin]),
            hit_wire: None,
        });

        assert_eq!(delegate.events[0], BlueprintAdapterEvent::Undo);
        assert_eq!(delegate.events[1], BlueprintAdapterEvent::Redo);
        assert!(matches!(
            delegate.events[2],
            BlueprintAdapterEvent::Edit(BlueprintEditKind::Disconnect { .. })
        ));
        assert!(matches!(
            delegate.events[3],
            BlueprintAdapterEvent::Edit(BlueprintEditKind::DeleteMany { ref nodes }) if nodes.len() == 2
        ));
        assert!(matches!(
            delegate.events[4],
            BlueprintAdapterEvent::ContextMenu { hit_node: Some(n), .. } if n == begin
        ));
    }

    #[test]
    fn parity_frame_pc_error_highlight_marks_node_wires_and_badges() {
        let (editor, _begin, print, _float_lit) = build_sample_blueprint();
        let ctx = BlueprintProjectionContext {
            fault_pc_node: Some((print, "Division by zero at frame.pc=12".into())),
            ..Default::default()
        };
        let reroutes = BTreeMap::new();
        let proj = BlueprintGraphProjection::from_editor(&editor, &ctx, &reroutes);

        let print_key = proj.id_map.node_to_key[&print];
        let print_view = proj.nodes().iter().find(|n| n.key == print_key).unwrap();
        assert!(print_view.has_error, "faulted frame.pc node must be highlighted");
        assert!(
            proj.wires().iter().all(|w| w.has_error),
            "wire connected to faulted frame.pc node must highlight red"
        );
        assert!(
            proj.diagnostics()
                .iter()
                .any(|d| d.node == Some(print_key) && d.severity == DiagnosticSeverity::Error),
            "must emit GraphDiagnosticBadge for frame.pc error"
        );
        assert!(
            proj.diagnostics()
                .iter()
                .any(|d| d.wire.is_some() && d.severity == DiagnosticSeverity::Error),
            "must emit wire GraphDiagnosticBadge for frame.pc error"
        );
    }

    #[test]
    fn parity_trackpad_scroll_phase_and_tablet_tap_to_connect() {
        let (editor, begin, print, _) = build_sample_blueprint();
        let mut rt = BlueprintGraphCanvasRuntime::default();
        rt.set_backend(BlueprintCanvasBackend::GraphCanvas);

        let vp = Vec2::new(1000.0, 600.0);
        let content = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(500.0, 350.0));
        let bounds = rt.camera.compute_pan_bounds(vp, Some(content));

        // Simulate macOS trackpad gesture -> momentum -> settle bounce-back.
        rt.camera
            .handle_scroll(Vec2::ZERO, ScrollPhase::Began, 1.0 / 60.0, vp, bounds);
        rt.camera.handle_scroll(
            Vec2::new(400.0, 0.0),
            ScrollPhase::Changed,
            1.0 / 60.0,
            vp,
            bounds,
        );
        rt.camera
            .handle_scroll(Vec2::ZERO, ScrollPhase::Ended, 1.0 / 60.0, vp, bounds);
        let mut active = true;
        for _ in 0..120 {
            active = rt.camera.step_bounce_back(1.0 / 60.0, vp, bounds);
            if !active {
                break;
            }
        }
        assert!(!active, "trackpad overscroll must settle cleanly");

        // Tablet Tap-to-Connect on real BlueprintEditor pins emits BlueprintEditKind::Connect.
        let ctx = BlueprintProjectionContext::default();
        let mut reroutes = BTreeMap::new();
        let proj = BlueprintGraphProjection::from_editor(&editor, &ctx, &reroutes);
        let mut delegate = BlueprintGraphDelegate::new(&editor, &proj.id_map, &mut reroutes);
        let begin_out =
            proj.id_map.pin_to_key[&(begin, editor.node(begin).unwrap().pin_id(0).unwrap())];
        let print_in =
            proj.id_map.pin_to_key[&(print, editor.node(print).unwrap().pin_id(0).unwrap())];

        assert!(rt.touch_kit.on_tap_pin(begin_out, &mut delegate).is_none());
        let decision = rt.touch_kit.on_tap_pin(print_in, &mut delegate).unwrap();
        assert!(decision.is_allowed());
        assert!(matches!(
            delegate.events.first(),
            Some(BlueprintAdapterEvent::Edit(BlueprintEditKind::Connect {
                from_node,
                to_node,
                ..
            })) if *from_node == begin && *to_node == print
        ));
    }

    #[test]
    fn parity_selection_multi_drag_preservation_and_modifiers() {
        let (editor, begin, print, float_lit) = build_sample_blueprint();
        let ctx = BlueprintProjectionContext::default();
        let mut reroutes = BTreeMap::new();
        let proj = BlueprintGraphProjection::from_editor(&editor, &ctx, &reroutes);
        let mut delegate = BlueprintGraphDelegate::new(&editor, &proj.id_map, &mut reroutes);
        let mut rt = BlueprintGraphCanvasRuntime::default();

        let k_begin = proj.id_map.node_to_key[&begin];
        let k_print = proj.id_map.node_to_key[&print];
        let k_float = proj.id_map.node_to_key[&float_lit];

        // Plain click selects begin.
        assert!(rt.handle_primary_press_node(k_begin, GraphSelectionIntent::Replace, &mut delegate));
        assert_eq!(rt.selection.nodes, vec![k_begin]);
        assert_eq!(rt.selection.primary, Some(k_begin));

        // Shift+click adds print without removing begin.
        assert!(rt.handle_primary_press_node(k_print, GraphSelectionIntent::Add, &mut delegate));
        assert_eq!(rt.selection.nodes.len(), 2);
        assert!(rt.selection.contains_node(k_begin));
        assert!(rt.selection.contains_node(k_print));
        assert_eq!(rt.selection.primary, Some(k_print));

        // Plain press on already-selected begin in multi-select preserves both for group drag.
        assert!(rt.handle_primary_press_node(k_begin, GraphSelectionIntent::Replace, &mut delegate));
        assert_eq!(rt.selection.nodes.len(), 2);
        assert_eq!(rt.selection.primary, Some(k_begin));

        // Ctrl/Cmd+click toggles print off and does NOT start drag.
        assert!(!rt.handle_primary_press_node(k_print, GraphSelectionIntent::Toggle, &mut delegate));
        assert_eq!(rt.selection.nodes, vec![k_begin]);

        // SelectAll selects all 3 nodes.
        assert!(rt.select_all(proj.nodes(), &mut delegate));
        assert_eq!(rt.selection.nodes.len(), 3);
        assert!(rt.selection.contains_node(k_float));
    }

    #[test]
    fn parity_marquee_directional_subtract_cancel_and_focus() {
        let (editor, begin, print, _float_lit) = build_sample_blueprint();
        let ctx = BlueprintProjectionContext::default();
        let mut reroutes = BTreeMap::new();
        let proj = BlueprintGraphProjection::from_editor(&editor, &ctx, &reroutes);
        let mut delegate = BlueprintGraphDelegate::new(&editor, &proj.id_map, &mut reroutes);
        let mut rt = BlueprintGraphCanvasRuntime::default();
        let vp = Vec2::new(1200.0, 800.0);

        let k_begin = proj.id_map.node_to_key[&begin];
        let k_print = proj.id_map.node_to_key[&print];
        let begin_rect = proj.nodes().iter().find(|n| n.key == k_begin).unwrap().world_rect();

        // Left-to-right (Contain) partial box must NOT select begin.
        let p_left = rt.camera.world_to_screen(begin_rect.min - Vec2::splat(10.0));
        let p_mid = rt.camera.world_to_screen(Vec2::new(
            (begin_rect.min.x + begin_rect.max.x) * 0.5,
            begin_rect.max.y + 10.0,
        ));
        rt.begin_marquee(p_left, vp, GraphSelectionIntent::Replace);
        rt.update_marquee(p_mid, vp);
        assert_eq!(rt.active_marquee_overlay().map(|(_, c)| c), Some(false));
        assert!(
            rt.active_marquee_preview(proj.nodes(), proj.wires())
                .unwrap()
                .nodes
                .is_empty()
        );
        rt.finish_marquee(proj.nodes(), proj.wires(), &mut delegate);
        assert!(rt.selection.nodes.is_empty());

        // Force-marquee right-to-left (Crossing) starting INSIDE begin MUST select begin.
        let p_inside = rt.camera.world_to_screen((begin_rect.min + begin_rect.max) * 0.5);
        rt.begin_force_marquee(p_inside, vp);
        rt.update_marquee(p_left, vp);
        assert_eq!(rt.active_marquee_overlay().map(|(_, c)| c), Some(true));
        assert_eq!(
            rt.active_marquee_preview(proj.nodes(), proj.wires())
                .unwrap()
                .nodes,
            vec![k_begin]
        );
        // Live preview must not have mutated authoritative selection before release.
        assert!(rt.selection.nodes.is_empty());
        assert!(rt.finish_marquee(proj.nodes(), proj.wires(), &mut delegate));
        assert_eq!(rt.selection.nodes, vec![k_begin]);

        // Escape cancel during marquee preserves existing selection and emits no new Select event.
        let events_before = delegate.events.len();
        rt.begin_marquee(Vec2::new(5.0, 5.0), vp, GraphSelectionIntent::Replace);
        rt.update_marquee(Vec2::new(900.0, 600.0), vp);
        assert!(rt.cancel_marquee());
        assert_eq!(rt.selection.nodes, vec![k_begin]);
        assert_eq!(delegate.events.len(), events_before);

        // Ctrl/Cmd marquee subtracts k_begin and does NOT add k_print.
        rt.begin_marquee(Vec2::new(0.0, 0.0), vp, GraphSelectionIntent::Toggle);
        rt.update_marquee(Vec2::new(900.0, 600.0), vp);
        assert!(rt.finish_marquee(proj.nodes(), proj.wires(), &mut delegate));
        assert!(rt.selection.nodes.is_empty());
        assert!(!rt.selection.contains_node(k_print));

        // Focus selection / fit all (`F` shortcut) centers camera cleanly.
        assert!(rt.focus_selection_or_fit(proj.nodes(), vp));
        assert!(rt.camera.zoom >= rt.camera.config.min_zoom);
    }
}
