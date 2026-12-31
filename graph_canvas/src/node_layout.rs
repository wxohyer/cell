//! Cached `zoom = 1.0` node & pin geometry, 96B `SurfaceInstanceCompact` node/comment builders,
//! 32B `GraphPinInstance` batch emitter, bitmask visual states, and LOD (`zoom >= 0.45`)
//! embedded EUI widget mounting.

use std::collections::{HashMap, HashSet};

use cell_graphics::{
    GraphPinInstance, PIN_SHAPE_REROUTE_DOT, PIN_STATE_COMPATIBLE, PIN_STATE_CONNECTED,
    PIN_STATE_ERROR, PIN_STATE_HOVERED, PIN_STATE_INCOMPATIBLE_DIM, PIN_STATE_SELECTED,
    SurfaceInstance, pack_graph_rgba8,
};
use math::{Color32, Rect, Vec2};

use crate::camera::GraphCamera;
use crate::delegate::{SlotWidgetBuilder, SlotWidgetContext};
use crate::model::{
    GraphCommentView, GraphNodeView, GraphWireView, NodeKey, PinDirection, PinKey, RerouteKey,
};
use crate::tokens::{NodeHeaderStyle, NodeStyleTokens};

/// Minimum zoom threshold to mount embedded `eui` widgets inside node slots.
pub const LOD_WIDGET_MIN_ZOOM: f32 = 0.45;
/// Default pin radius in logical world units at `zoom = 1.0`.
pub const DEFAULT_PIN_RADIUS_WORLD: f32 = 5.5;
/// Default node header height in logical world units at `zoom = 1.0`.
pub const DEFAULT_NODE_HEADER_HEIGHT: f32 = 34.0;
/// Default vertical row spacing between pins at `zoom = 1.0`.
pub const DEFAULT_PIN_ROW_GAP: f32 = 26.0;

#[inline]
fn vec2_is_finite(v: Vec2) -> bool {
    v.x.is_finite() && v.y.is_finite()
}

#[inline]
fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.min.x <= b.max.x && a.max.x >= b.min.x && a.min.y <= b.max.y && a.max.y >= b.min.y
}

/// Converts straight sRGB `Color32` to normalized `[0.0, 1.0]` sRGB floats expected by `SurfaceInstance`.
#[inline]
fn srgb_norm_arr(color: Color32) -> [f32; 4] {
    let [r, g, b, a] = color.to_rgba();
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        f32::from(a) / 255.0,
    ]
}

/// Cached local geometry for one pin relative to its owning node top-left at `zoom = 1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CachedPinLocal {
    pub key: PinKey,
    pub direction: PinDirection,
    pub local_offset: Vec2,
    pub radius: f32,
    pub has_inline_slot: bool,
    pub slot_local_rect: Option<Rect>,
}

/// 单个引脚的有序布局签名，用于精确判断节点局部布局缓存是否失效。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PinLayoutSignatureItem {
    key: PinKey,
    direction: PinDirection,
    local_offset_x_bits: Option<u32>,
    local_offset_y_bits: Option<u32>,
    has_inline_slot: bool,
}

#[inline]
fn build_pin_layout_signature(node: &GraphNodeView) -> Vec<PinLayoutSignatureItem> {
    let mut sig = Vec::with_capacity(node.inputs.len() + node.outputs.len());
    for pin in node.inputs.iter().chain(node.outputs.iter()) {
        sig.push(PinLayoutSignatureItem {
            key: pin.key,
            direction: pin.direction,
            local_offset_x_bits: pin.local_offset.map(|v| v.x.to_bits()),
            local_offset_y_bits: pin.local_offset.map(|v| v.y.to_bits()),
            has_inline_slot: pin.has_inline_slot,
        });
    }
    sig
}

#[inline]
fn pin_layout_signature_matches(cached: &[PinLayoutSignatureItem], node: &GraphNodeView) -> bool {
    if cached.len() != node.inputs.len() + node.outputs.len() {
        return false;
    }
    cached
        .iter()
        .zip(node.inputs.iter().chain(node.outputs.iter()))
        .all(|(c, pin)| {
            c.key == pin.key
                && c.direction == pin.direction
                && c.local_offset_x_bits == pin.local_offset.map(|v| v.x.to_bits())
                && c.local_offset_y_bits == pin.local_offset.map(|v| v.y.to_bits())
                && c.has_inline_slot == pin.has_inline_slot
        })
}

/// Cached local geometry for one node at `zoom = 1.0` (dragging only shifts `world_pos`).
#[derive(Clone, Debug)]
pub struct CachedNodeGeometry {
    pub key: NodeKey,
    pub world_pos: Vec2,
    pub size: Vec2,
    pub pins: Vec<CachedPinLocal>,
    pub pin_count_signature: (usize, usize),
    pin_layout_signature: Vec<PinLayoutSignatureItem>,
}

/// Per-frame interaction highlight context used to compute GPU bitmasks without rebuilding geometry.
#[derive(Clone, Debug, Default)]
pub struct NodePinInteractionState {
    pub hovered_node: Option<NodeKey>,
    pub hovered_pin: Option<PinKey>,
    pub hovered_reroute: Option<RerouteKey>,
    pub active_reroute: Option<RerouteKey>,
    pub active_source_pin: Option<PinKey>,
    pub compatible_pins: HashSet<PinKey>,
    pub incompatible_pins: HashSet<PinKey>,
    pub error_pins: HashSet<PinKey>,
    /// Live view-local marquee selection preview (overrides `node.selected` visually while dragging).
    pub marquee_preview_nodes: Option<HashSet<NodeKey>>,
}

/// Bundled per-frame viewport & interaction context for [`NodeLayoutCache::build_gpu_batch`].
#[derive(Clone, Copy, Debug)]
pub struct NodeBatchParams<'a> {
    pub camera: &'a GraphCamera,
    pub visible_world: Rect,
    pub dark_theme: bool,
    pub interaction: &'a NodePinInteractionState,
}

/// Output frame batches ready for [`render::GraphCanvasGpuTarget`].
#[derive(Clone, Debug, Default)]
pub struct NodePinGpuBatch {
    pub comment_surfaces: Vec<SurfaceInstance>,
    pub node_surfaces: Vec<SurfaceInstance>,
    pub node_depths: Vec<f32>,
    pub pins: Vec<GraphPinInstance>,
    pub visible_nodes: usize,
    pub culled_nodes: usize,
    pub mounted_slot_widgets: usize,
}

/// Maintains `zoom = 1.0` local node/pin geometry so node drags only update `(x, y)`
/// and emits culled GPU batches + LOD-gated embedded `eui` slot widgets.
pub struct NodeLayoutCache {
    cached: HashMap<NodeKey, CachedNodeGeometry>,
    world_pin_positions: HashMap<PinKey, Vec2>,
    /// 记录每个 PinKey 当前归属的节点，避免跨节点迁移时删除旧节点误删新归属坐标。
    pin_owners: HashMap<PinKey, NodeKey>,
    last_revision: Option<u64>,
    layout_rebuilds: u64,
    position_only_updates: u64,
    node_style: NodeStyleTokens,
    viewport_culling: bool,
    lod_widget_min_zoom: f32,
}

impl Default for NodeLayoutCache {
    fn default() -> Self {
        Self::new()
    }
}

impl NodeLayoutCache {
    pub fn new() -> Self {
        Self {
            cached: HashMap::new(),
            world_pin_positions: HashMap::new(),
            pin_owners: HashMap::new(),
            last_revision: None,
            layout_rebuilds: 0,
            position_only_updates: 0,
            node_style: NodeStyleTokens::dark(),
            viewport_culling: true,
            lod_widget_min_zoom: LOD_WIDGET_MIN_ZOOM,
        }
    }

    pub fn set_node_style(&mut self, style: NodeStyleTokens) {
        self.node_style = style;
    }

    pub fn set_viewport_culling(&mut self, enabled: bool) {
        self.viewport_culling = enabled;
    }

    pub fn set_lod_widget_min_zoom(&mut self, min_zoom: f32) {
        self.lod_widget_min_zoom = min_zoom.clamp(0.1, 2.0);
    }

    /// Revision-gated fast-path variant of [`NodeLayoutCache::sync_nodes`].
    /// Returns in `O(1)` when `graph_revision` and node count match the previous sync.
    pub fn sync_nodes_with_revision(&mut self, revision: u64, nodes: &[GraphNodeView]) {
        if self.last_revision == Some(revision) && self.cached.len() == nodes.len() {
            return;
        }
        self.sync_nodes(nodes);
        self.last_revision = Some(revision);
    }

    /// Synchronizes cached local geometry at `zoom = 1.0`.
    /// When a node only changes `(x, y)`, local pin offsets & slot rects are reused verbatim
    /// and ONLY that moved node's entries in `world_pin_positions` are updated (zero allocations).
    pub fn sync_nodes(&mut self, nodes: &[GraphNodeView]) {
        self.last_revision = None;
        let prev_len = self.cached.len();
        let mut topology_dirty = prev_len != nodes.len();

        if self.world_pin_positions.capacity() < nodes.len() * 4 {
            self.world_pin_positions
                .reserve(nodes.len() * 4 - self.world_pin_positions.capacity());
        }

        for node in nodes {
            if !vec2_is_finite(node.position) || !vec2_is_finite(node.size) {
                continue;
            }
            let sig = (node.inputs.len(), node.outputs.len());
            let (is_new, needs_local_rebuild) = match self.cached.get(&node.key) {
                Some(entry) => {
                    let size_changed = !vec2_is_finite(entry.size)
                        || (entry.size - node.size).length_squared() > 1.0e-4;
                    let pins_changed = entry.pin_count_signature != sig
                        || !pin_layout_signature_matches(&entry.pin_layout_signature, node);
                    (false, size_changed || pins_changed)
                }
                None => (true, true),
            };

            if is_new {
                topology_dirty = true;
            }

            if needs_local_rebuild {
                let mut pins = Vec::with_capacity(node.inputs.len() + node.outputs.len());
                for (idx, pin) in node.inputs.iter().enumerate() {
                    let default_y =
                        DEFAULT_NODE_HEADER_HEIGHT + 18.0 + idx as f32 * DEFAULT_PIN_ROW_GAP;
                    let local_offset = pin
                        .local_offset
                        .filter(|v| vec2_is_finite(*v))
                        .unwrap_or(Vec2::new(8.0, default_y));
                    // 内嵌控件纵向基准与引脚实际 local_offset.y 对齐，避免自定义偏移错行。
                    let slot_y = local_offset.y;
                    let slot_local_rect = pin.has_inline_slot.then(|| {
                        Rect::from_min_max(
                            Vec2::new(24.0, slot_y - 10.0),
                            Vec2::new((node.size.x - 24.0).max(56.0), slot_y + 10.0),
                        )
                    });
                    pins.push(CachedPinLocal {
                        key: pin.key,
                        direction: pin.direction,
                        local_offset,
                        radius: DEFAULT_PIN_RADIUS_WORLD,
                        has_inline_slot: pin.has_inline_slot,
                        slot_local_rect,
                    });
                }
                for (idx, pin) in node.outputs.iter().enumerate() {
                    let default_y =
                        DEFAULT_NODE_HEADER_HEIGHT + 18.0 + idx as f32 * DEFAULT_PIN_ROW_GAP;
                    let local_offset = pin
                        .local_offset
                        .filter(|v| vec2_is_finite(*v))
                        .unwrap_or(Vec2::new(node.size.x - 8.0, default_y));
                    pins.push(CachedPinLocal {
                        key: pin.key,
                        direction: pin.direction,
                        local_offset,
                        radius: DEFAULT_PIN_RADIUS_WORLD,
                        has_inline_slot: false,
                        slot_local_rect: None,
                    });
                }
                let pin_layout_signature = build_pin_layout_signature(node);
                if let Some(old) = self.cached.insert(
                    node.key,
                    CachedNodeGeometry {
                        key: node.key,
                        world_pos: node.position,
                        size: node.size,
                        pins,
                        pin_count_signature: sig,
                        pin_layout_signature,
                    },
                ) {
                    // 仅清理仍归属本节点且不再存在的旧引脚，避免误删已迁移到其他节点的 PinKey。
                    let new_pins = &self.cached[&node.key].pins;
                    for old_pin in &old.pins {
                        if !new_pins.iter().any(|p| p.key == old_pin.key)
                            && self.pin_owners.get(&old_pin.key) == Some(&node.key)
                        {
                            self.world_pin_positions.remove(&old_pin.key);
                            self.pin_owners.remove(&old_pin.key);
                        }
                    }
                }
                for p in &self.cached[&node.key].pins {
                    self.world_pin_positions
                        .insert(p.key, node.position + p.local_offset);
                    self.pin_owners.insert(p.key, node.key);
                }
                self.layout_rebuilds += 1;
            } else if let Some(entry) = self.cached.get_mut(&node.key) {
                let pos_changed = !vec2_is_finite(entry.world_pos)
                    || (entry.world_pos - node.position).length_squared() > 1.0e-5;
                if pos_changed {
                    entry.world_pos = node.position;
                    self.position_only_updates += 1;
                    for p in &entry.pins {
                        self.world_pin_positions
                            .insert(p.key, entry.world_pos + p.local_offset);
                        self.pin_owners.insert(p.key, node.key);
                    }
                }
            }
        }

        if topology_dirty || self.cached.len() != nodes.len() {
            let live_keys: HashSet<NodeKey> = nodes.iter().map(|n| n.key).collect();
            let mut removed_pins: Vec<(NodeKey, PinKey)> = Vec::new();
            self.cached.retain(|&k, entry| {
                let keep = live_keys.contains(&k);
                if !keep {
                    for p in &entry.pins {
                        removed_pins.push((k, p.key));
                    }
                }
                keep
            });
            // 两阶段归属核对：只有当 PinKey 仍归属被删除的旧节点时才移除，跨节点迁移的新坐标保留无损。
            for (old_owner, pk) in removed_pins {
                if self.pin_owners.get(&pk) == Some(&old_owner) {
                    self.world_pin_positions.remove(&pk);
                    self.pin_owners.remove(&pk);
                }
            }
        }
    }

    /// World-space pin positions map (reused by `WireGeometryCache` and `TabletWireInteraction`).
    #[inline]
    pub fn world_pin_positions(&self) -> &HashMap<PinKey, Vec2> {
        &self.world_pin_positions
    }

    /// Number of full local-layout rebuilds performed.
    #[inline]
    pub fn layout_rebuilds(&self) -> u64 {
        self.layout_rebuilds
    }

    /// Number of fast `(x, y)`-only drag updates performed without relayout.
    #[inline]
    pub fn position_only_updates(&self) -> u64 {
        self.position_only_updates
    }

    /// Builds culled GPU batches (`SurfaceInstance` shells/comments + 32B `GraphPinInstance` pins)
    /// and mounts inline `eui` slot widgets ONLY when node is inside viewport and `zoom >= 0.45`.
    pub fn build_gpu_batch(
        &self,
        nodes: &[GraphNodeView],
        wires: &[GraphWireView],
        comments: &[GraphCommentView],
        params: &NodeBatchParams<'_>,
        slot_builder: &mut dyn SlotWidgetBuilder,
        out: &mut NodePinGpuBatch,
    ) {
        let camera = params.camera;
        let visible_world = params.visible_world;
        let dark_theme = params.dark_theme;
        let interaction = params.interaction;
        out.comment_surfaces.clear();
        out.node_surfaces.clear();
        out.node_depths.clear();
        out.pins.clear();
        out.visible_nodes = 0;
        out.culled_nodes = 0;
        out.mounted_slot_widgets = 0;

        let is_light = if dark_theme { 0.0 } else { 1.0 };
        let zoom = camera.zoom;

        // 1. Comment group frames (visible only).
        for c in comments {
            if !rect_intersects(c.rect, visible_world) {
                continue;
            }
            let min = camera.world_to_screen_unwarped(c.rect.min);
            let max = camera.world_to_screen_unwarped(c.rect.max);
            let center = (min + max) * 0.5;
            let half = (max - min) * 0.5;
            let mut inst = SurfaceInstance::default();
            inst.rect = [center.x, center.y, half.x.max(1.0), half.y.max(1.0)];
            inst.corner_radii = [12.0 * zoom; 4];
            inst.shape_cfg = [0.25, if c.selected { 2.0 } else { 1.1 }, 0.0, 0.0];
            inst.fill_color = srgb_norm_arr(c.tint);
            inst.stroke_color = if c.selected {
                [1.0, 0.78, 0.28, 0.9]
            } else {
                [0.42, 0.62, 0.92, 0.42]
            };
            inst.bg_ambient = [0.1, 0.12, 0.16, is_light];
            inst.concentric_cfg = [0.0, 0.0, 1.0, 1.0];
            out.comment_surfaces.push(inst);
        }

        // 2. Node shells (96B compact via SurfacePipeline) + 32B GraphPinInstance pins + LOD widgets.
        let total = nodes.len().max(1);
        let allow_widgets = zoom >= self.lod_widget_min_zoom;
        let ns = self.node_style;
        let selected_c32 = Color32::from_rgba_unmultiplied(
            ns.selected_color[0],
            ns.selected_color[1],
            ns.selected_color[2],
            ns.selected_color[3],
        );
        let ring_color = if dark_theme {
            pack_graph_rgba8(Color32::from_rgba_unmultiplied(18, 22, 29, 255))
        } else {
            pack_graph_rgba8(Color32::from_rgba_unmultiplied(248, 250, 254, 255))
        };

        for (i, node) in nodes.iter().enumerate() {
            let world_rect = node.world_rect();
            if self.viewport_culling && !rect_intersects(world_rect, visible_world) {
                out.culled_nodes += 1;
                continue;
            }
            out.visible_nodes += 1;

            let min = camera.world_to_screen_unwarped(world_rect.min);
            let max = camera.world_to_screen_unwarped(world_rect.max);
            let center = (min + max) * 0.5;
            let half = (max - min) * 0.5;
            let is_hovered = interaction.hovered_node == Some(node.key);
            let is_selected = interaction
                .marquee_preview_nodes
                .as_ref()
                .map_or(node.selected, |set| set.contains(&node.key));

            let body_col = node.body_color.unwrap_or_else(|| {
                if dark_theme {
                    Color32::from_rgb(30, 35, 44)
                } else {
                    Color32::from_rgb(252, 253, 255)
                }
            });
            let stroke_col = if node.has_error {
                Color32::from_rgb(246, 68, 76)
            } else if is_selected {
                selected_c32
            } else if is_hovered {
                Color32::from_rgb(112, 168, 248)
            } else if dark_theme {
                Color32::from_rgb(66, 76, 94)
            } else {
                Color32::from_rgb(196, 204, 218)
            };

            let outer_r = ns.corner_radius_px.clamp(0.0, 28.0) * zoom;
            let border_w = ns.border_width_px.clamp(0.5, 4.0);
            let stroke_w = if is_selected || node.has_error {
                (border_w * 1.7).clamp(1.5, 5.0)
            } else {
                border_w
            };
            let squircle = ns.squircle_curvature.clamp(0.0, 1.0);
            let bg_ambient = if dark_theme {
                [0.06, 0.08, 0.11, 0.0]
            } else {
                [0.95, 0.96, 0.98, 1.0]
            };

            let mut inst = SurfaceInstance::default();
            inst.rect = [center.x, center.y, half.x.max(2.0), half.y.max(2.0)];
            inst.corner_radii = [outer_r; 4];
            inst.shape_cfg = [squircle, stroke_w, 0.0, 0.0];
            inst.fill_color = srgb_norm_arr(body_col);
            inst.stroke_color = srgb_norm_arr(stroke_col);
            let sd = ns.shadow_depth.clamp(0.0, 2.5);
            inst.shadow_offset = [
                0.0,
                6.0 * sd * zoom,
                14.0 * sd * zoom,
                (0.34 * sd).clamp(0.0, 0.72),
            ];
            if node.has_error {
                inst.outer_glow = [0.96, 0.24, 0.28, 0.45];
                inst.edge_cfg = [10.0 * zoom, ns.inner_highlight.clamp(0.0, 1.0), 0.0, 0.0];
            } else if is_selected {
                let sel_arr = srgb_norm_arr(selected_c32);
                inst.outer_glow = [sel_arr[0], sel_arr[1], sel_arr[2], 0.30];
                inst.edge_cfg = [8.0 * zoom, ns.inner_highlight.clamp(0.0, 1.0), 0.0, 0.0];
            } else {
                inst.edge_cfg = [0.0, ns.inner_highlight.clamp(0.0, 1.0), 0.0, 0.0];
            }
            inst.bg_ambient = bg_ambient;
            inst.concentric_cfg = [0.0, 0.0, 1.0, if node.dimmed { 0.42 } else { 1.0 }];
            out.node_surfaces.push(inst);

            let node_z = if is_selected || node.has_error {
                0.28 + (i as f32 / total as f32) * 0.04
            } else {
                0.35 + (i as f32 / total as f32) * 0.09
            };
            out.node_depths.push(node_z);

            // GPU-unified node header sharing exact squircle SDF, zoom radius, and Inside stroke inset.
            // Keep fill_color[3] <= 0.95 so Early-Z node_depth_prepass skips the header overlay.
            let inset = (stroke_w - 0.35).max(0.0);
            let hdr_r = (outer_r - inset).max(0.0);
            let hc = srgb_norm_arr(node.header_color);
            let hdr_dim = if node.dimmed { 0.45 } else { 1.0 };
            match ns.header_style {
                NodeHeaderStyle::ColorBar | NodeHeaderStyle::Flat => {
                    let hdr_min = Vec2::new(min.x + inset, min.y + inset);
                    let hdr_max = Vec2::new(
                        max.x - inset,
                        (min.y + DEFAULT_NODE_HEADER_HEIGHT * zoom).min(max.y - inset),
                    );
                    if hdr_max.x > hdr_min.x + 1.0 && hdr_max.y > hdr_min.y + 1.0 {
                        let hdr_center = (hdr_min + hdr_max) * 0.5;
                        let hdr_half = (hdr_max - hdr_min) * 0.5;
                        let hdr_alpha = if matches!(ns.header_style, NodeHeaderStyle::ColorBar) {
                            0.95
                        } else {
                            0.24
                        };
                        let mut hdr = SurfaceInstance::default();
                        hdr.rect = [hdr_center.x, hdr_center.y, hdr_half.x, hdr_half.y];
                        hdr.corner_radii = [hdr_r, hdr_r, 0.0, 0.0];
                        hdr.shape_cfg = [squircle, 0.0, 0.0, 0.0];
                        hdr.fill_color = [hc[0], hc[1], hc[2], hdr_alpha];
                        hdr.bg_ambient = bg_ambient;
                        hdr.concentric_cfg = [0.0, 0.0, 1.0, hdr_dim];
                        out.node_surfaces.push(hdr);
                        out.node_depths.push(node_z);
                    }
                }
                NodeHeaderStyle::Divider => {
                    let pad_x = inset + 6.0 * zoom.clamp(0.5, 1.5);
                    let div_min_x = min.x + pad_x;
                    let div_max_x = max.x - pad_x;
                    let div_y =
                        (min.y + DEFAULT_NODE_HEADER_HEIGHT * zoom).min(max.y - inset - 1.0);
                    if div_max_x > div_min_x + 2.0 && div_y > min.y + inset + 2.0 {
                        let mut div = SurfaceInstance::default();
                        div.rect = [
                            (div_min_x + div_max_x) * 0.5,
                            div_y,
                            (div_max_x - div_min_x) * 0.5,
                            1.0,
                        ];
                        div.corner_radii = [1.0; 4];
                        div.shape_cfg = [0.0, 0.0, 0.0, 0.0];
                        div.fill_color = [hc[0], hc[1], hc[2], 0.85];
                        div.bg_ambient = bg_ambient;
                        div.concentric_cfg = [0.0, 0.0, 1.0, hdr_dim];
                        out.node_surfaces.push(div);
                        out.node_depths.push(node_z);
                    }
                }
            }

            // Emit 32B GraphPinInstance records for all pins on this visible node.
            let cached_node = self.cached.get(&node.key);
            for (pin_idx, pin) in node.inputs.iter().chain(node.outputs.iter()).enumerate() {
                let world_pin_pos = self
                    .world_pin_positions
                    .get(&pin.key)
                    .copied()
                    .unwrap_or(node.position);
                let mut state_flags = 0u32;
                if pin.connected {
                    state_flags |= PIN_STATE_CONNECTED;
                }
                if interaction.hovered_pin == Some(pin.key) {
                    state_flags |= PIN_STATE_HOVERED;
                }
                if is_selected || interaction.active_source_pin == Some(pin.key) {
                    state_flags |= PIN_STATE_SELECTED;
                }
                if interaction.compatible_pins.contains(&pin.key) {
                    state_flags |= PIN_STATE_COMPATIBLE;
                }
                if interaction.incompatible_pins.contains(&pin.key) {
                    state_flags |= PIN_STATE_INCOMPATIBLE_DIM;
                }
                if node.has_error || interaction.error_pins.contains(&pin.key) {
                    state_flags |= PIN_STATE_ERROR;
                }

                out.pins.push(GraphPinInstance {
                    pos: [world_pin_pos.x, world_pin_pos.y],
                    radius: DEFAULT_PIN_RADIUS_WORLD,
                    color_rgba8: pack_graph_rgba8(pin.color),
                    shape_kind: pin.shape.to_gpu_shape_kind(),
                    state_flags,
                    depth_z: (0.18 + (pin_idx as f32 * 0.0001)).min(0.24),
                    ring_rgba8: ring_color,
                });

                // LOD-gated embedded `eui` widget mounting: ONLY inside viewport and `zoom >= 0.45`.
                if allow_widgets
                    && pin.has_inline_slot
                    && slot_builder.has_slot_widget(node.key, Some(pin.key))
                    && let Some(local_rect) = cached_node
                        .and_then(|c| c.pins.iter().find(|p| p.key == pin.key))
                        .and_then(|p| p.slot_local_rect)
                {
                    let screen_rect = Rect::from_min_max(
                        camera.world_to_screen(node.position + local_rect.min),
                        camera.world_to_screen(node.position + local_rect.max),
                    );
                    slot_builder.mount_slot_widget(SlotWidgetContext {
                        node: node.key,
                        pin: Some(pin.key),
                        screen_rect,
                        zoom,
                    });
                    out.mounted_slot_widgets += 1;
                }
            }
        }

        // 3. Emit Reroute anchor dots into the same 32B GraphPinInstance single batch!
        for wire in wires {
            for rr in &wire.reroutes {
                if rr.position.x < visible_world.min.x
                    || rr.position.x > visible_world.max.x
                    || rr.position.y < visible_world.min.y
                    || rr.position.y > visible_world.max.y
                {
                    continue;
                }
                let is_hovered = interaction.hovered_reroute == Some(rr.key);
                let is_active = interaction.active_reroute == Some(rr.key);
                let mut state_flags = PIN_STATE_CONNECTED;
                if is_hovered {
                    state_flags |= PIN_STATE_HOVERED;
                }
                if wire.selected || is_active {
                    state_flags |= PIN_STATE_SELECTED;
                }
                if wire.has_error {
                    state_flags |= PIN_STATE_ERROR;
                }
                let radius = if is_hovered || is_active {
                    DEFAULT_PIN_RADIUS_WORLD * 1.15
                } else {
                    DEFAULT_PIN_RADIUS_WORLD * 0.95
                };
                out.pins.push(GraphPinInstance {
                    pos: [rr.position.x, rr.position.y],
                    radius,
                    color_rgba8: pack_graph_rgba8(wire.color),
                    shape_kind: PIN_SHAPE_REROUTE_DOT,
                    state_flags,
                    depth_z: 0.22,
                    ring_rgba8: ring_color,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GraphPinView, PinShape};

    struct CountingSlotBuilder {
        mounted: usize,
    }

    impl SlotWidgetBuilder for CountingSlotBuilder {
        fn has_slot_widget(&self, _node: NodeKey, pin: Option<PinKey>) -> bool {
            pin.is_some()
        }

        fn mount_slot_widget(&mut self, _ctx: SlotWidgetContext) {
            self.mounted += 1;
        }
    }

    fn sample_node(pos: Vec2) -> GraphNodeView {
        GraphNodeView {
            key: NodeKey(1),
            title: "Test".into(),
            subtitle: None,
            category: "Math".into(),
            position: pos,
            size: Vec2::new(180.0, 110.0),
            header_color: Color32::from_rgb(80, 140, 220),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: vec![GraphPinView {
                key: PinKey(10),
                node: NodeKey(1),
                direction: PinDirection::Input,
                label: "Val".into(),
                type_tag: "float".into(),
                color: Color32::from_rgb(90, 200, 130),
                shape: PinShape::Circle,
                connected: false,
                has_inline_slot: true,
                local_offset: None,
            }],
            outputs: vec![],
        }
    }

    #[test]
    fn node_drag_reuses_zoom1_local_layout_without_rebuild() {
        let mut cache = NodeLayoutCache::new();
        let mut node = sample_node(Vec2::new(100.0, 100.0));
        cache.sync_nodes(&[node.clone()]);
        assert_eq!(cache.layout_rebuilds(), 1);
        assert_eq!(cache.position_only_updates(), 0);

        node.position = Vec2::new(240.0, 180.0);
        cache.sync_nodes(&[node]);
        assert_eq!(cache.layout_rebuilds(), 1, "dragging must not relayout");
        assert_eq!(cache.position_only_updates(), 1);
        assert_eq!(
            cache.world_pin_positions().get(&PinKey(10)).copied(),
            Some(Vec2::new(248.0, 232.0))
        );
    }

    #[test]
    fn lod_mounts_inline_widgets_only_when_visible_and_zoom_at_least_045() {
        let mut cache = NodeLayoutCache::new();
        let node = sample_node(Vec2::new(50.0, 50.0));
        cache.sync_nodes(&[node.clone()]);

        let mut cam = GraphCamera::default();
        let visible = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(800.0, 600.0));
        let interaction = NodePinInteractionState::default();
        let mut batch = NodePinGpuBatch::default();

        // Zoom 0.44 -> must NOT mount embedded widgets.
        cam.zoom = 0.44;
        let mut builder = CountingSlotBuilder { mounted: 0 };
        cache.build_gpu_batch(
            &[node.clone()],
            &[],
            &[],
            &NodeBatchParams {
                camera: &cam,
                visible_world: visible,
                dark_theme: true,
                interaction: &interaction,
            },
            &mut builder,
            &mut batch,
        );
        assert_eq!(builder.mounted, 0);
        assert_eq!(batch.mounted_slot_widgets, 0);

        // Zoom 0.45 -> mounts embedded widget inside viewport.
        cam.zoom = 0.45;
        cache.build_gpu_batch(
            &[node],
            &[],
            &[],
            &NodeBatchParams {
                camera: &cam,
                visible_world: visible,
                dark_theme: true,
                interaction: &interaction,
            },
            &mut builder,
            &mut batch,
        );
        assert_eq!(builder.mounted, 1);
        assert_eq!(batch.mounted_slot_widgets, 1);
        assert_eq!(batch.pins.len(), 1);
    }

    #[test]
    fn gpu_node_header_aligns_with_shell_across_zooms_and_squircle() {
        let mut cache = NodeLayoutCache::new();
        let mut style = NodeStyleTokens::dark();
        style.corner_radius_px = 12.0;
        style.squircle_curvature = 0.45;
        style.border_width_px = 1.5;
        style.header_style = NodeHeaderStyle::ColorBar;
        cache.set_node_style(style);

        let mut node = sample_node(Vec2::new(60.0, 80.0));
        node.selected = true;
        cache.sync_nodes(&[node.clone()]);

        let visible = Rect::from_min_max(Vec2::new(-100.0, -100.0), Vec2::new(1200.0, 900.0));
        let interaction = NodePinInteractionState::default();
        let mut builder = CountingSlotBuilder { mounted: 0 };
        let mut batch = NodePinGpuBatch::default();

        for zoom in [0.35_f32, 1.0_f32, 2.5_f32] {
            let mut cam = GraphCamera::default();
            cam.zoom = zoom;
            cache.build_gpu_batch(
                &[node.clone()],
                &[],
                &[],
                &NodeBatchParams {
                    camera: &cam,
                    visible_world: visible,
                    dark_theme: true,
                    interaction: &interaction,
                },
                &mut builder,
                &mut batch,
            );
            assert_eq!(
                batch.node_surfaces.len(),
                2,
                "shell + GPU header at zoom={zoom}"
            );
            assert_eq!(batch.node_depths.len(), 2);
            let shell = &batch.node_surfaces[0];
            let header = &batch.node_surfaces[1];
            assert!((header.shape_cfg[0] - shell.shape_cfg[0]).abs() < 1.0e-5);
            assert!(
                header.fill_color[3] <= 0.95,
                "header must stay out of Early-Z prepass"
            );
            assert_eq!(batch.node_depths[0], batch.node_depths[1]);
            let stroke_w = shell.shape_cfg[1];
            let inset = (stroke_w - 0.35).max(0.0);
            let expected_hdr_r = (shell.corner_radii[0] - inset).max(0.0);
            assert!((header.corner_radii[0] - expected_hdr_r).abs() < 1.0e-4);
            assert!((header.corner_radii[1] - expected_hdr_r).abs() < 1.0e-4);
            assert_eq!(header.corner_radii[2], 0.0);
            assert_eq!(header.corner_radii[3], 0.0);
            let shell_left = shell.rect[0] - shell.rect[2];
            let hdr_left = header.rect[0] - header.rect[2];
            assert!((hdr_left - (shell_left + inset)).abs() < 1.0e-3);
        }
    }

    #[test]
    fn same_count_pin_replacement_offset_and_cross_node_migration_stay_consistent() {
        let mut inc = NodeLayoutCache::new();
        let mut node_a = sample_node(Vec2::new(100.0, 200.0));
        node_a.key = NodeKey(1);
        inc.sync_nodes(&[node_a.clone()]);
        assert!(inc.world_pin_positions().contains_key(&PinKey(10)));

        // 1. 等数量替换 PinKey + 改自定义 local_offset.y，必须触发局部布局重建并同步更新 slot 与世界坐标。
        node_a.inputs[0].key = PinKey(99);
        node_a.inputs[0].local_offset = Some(Vec2::new(12.0, 120.0));
        inc.sync_nodes(&[node_a.clone()]);
        assert!(
            !inc.world_pin_positions().contains_key(&PinKey(10)),
            "旧 PinKey(10) 坐标必须被清理"
        );
        assert_eq!(
            inc.world_pin_positions().get(&PinKey(99)).copied(),
            Some(Vec2::new(112.0, 320.0))
        );
        let slot_rect = inc.cached[&NodeKey(1)].pins[0]
            .slot_local_rect
            .expect("inline slot rect");
        let slot_center_y = (slot_rect.min.y + slot_rect.max.y) * 0.5;
        assert!((slot_center_y - 120.0).abs() < 1.0e-3);

        // 2. 跨节点迁移：删除旧节点 1，同时新增节点 2 承接同一 PinKey(99)，不得被清理阶段误删。
        let mut node_b = sample_node(Vec2::new(400.0, 300.0));
        node_b.key = NodeKey(2);
        node_b.inputs[0].key = PinKey(99);
        node_b.inputs[0].local_offset = Some(Vec2::new(8.0, 50.0));
        inc.sync_nodes(&[node_b.clone()]);

        let mut fresh = NodeLayoutCache::new();
        fresh.sync_nodes(&[node_b]);
        assert_eq!(
            inc.world_pin_positions(),
            fresh.world_pin_positions(),
            "跨节点迁移后增量缓存必须与全新全量同步结果完全等价"
        );
    }
}
