//! Domain-agnostic node/wire selection state, modifier intent, and direction-aware
//! marquee box selection for `graph_canvas`.
//!
//! Preserves full parity with the legacy blueprint editor selection semantics:
//! - `SelectionIntent::{Replace, Add, Toggle}` (`Shift` adds without deselecting;
//!   `Ctrl`/`Cmd` toggles on click and **subtracts** on marquee).
//! - Multi-select drag preservation: pressing an already-selected node in a multi-selection
//!   with `Replace` keeps the whole group selected and updates `primary` so all selected
//!   nodes drag together.
//! - Force-marquee (`Shift + Ctrl/Cmd + Primary`, without `Alt`): begins a `Replace`
//!   marquee even when the press starts inside a node, pin, or wire.
//! - Direction-aware CAD/UE marquee (`MarqueeMatchMode::Directional`):
//!   - Left-to-right (`current.x >= down.x`): Window/Contain mode (must fully enclose node).
//!   - Right-to-left (`current.x < down.x`): Crossing/Intersect mode (any overlap hits).
//! - 4px drag threshold (`MARQUEE_DRAG_THRESHOLD_SQ = 16.0`): releasing below threshold
//!   with `Replace` clears selection; with `Add`/`Toggle` keeps the initial selection.
//! - World-anchored marquee origin (`down_world`) so edge auto-pan expands the box cleanly.
//! - View-local live preview (`preview_selection`) that does not mutate authoritative
//!   selection until release, allowing `Escape`/cancel to restore cleanly.

use std::collections::{BTreeSet, HashMap, HashSet};

use math::{Rect, Vec2};
use serde::{Deserialize, Serialize};

use crate::camera::GraphCamera;
use crate::model::{GraphNodeView, GraphWireView, NodeKey, PinKey, WireKey};

/// Squared logical-pixel drag threshold before a marquee click becomes a box selection (4px).
pub const MARQUEE_DRAG_THRESHOLD_SQ: f32 = 16.0;

/// Semantic selection modifier intent, matching legacy `editor_input::SelectionIntent`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GraphSelectionIntent {
    /// Replace existing selection (plain primary click / drag, or force-marquee).
    #[default]
    Replace,
    /// Add to existing selection (`Shift` modifier).
    Add,
    /// Toggle on single click; **subtract** hit items on marquee (`Ctrl` / `Cmd` modifier).
    Toggle,
}

impl GraphSelectionIntent {
    /// Derives selection intent from keyboard modifiers (`Ctrl`/`Cmd` takes precedence over `Shift`).
    #[inline]
    pub const fn from_modifiers(shift: bool, ctrl_or_cmd: bool) -> Self {
        if ctrl_or_cmd {
            Self::Toggle
        } else if shift {
            Self::Add
        } else {
            Self::Replace
        }
    }

    /// Returns `true` when `Shift + Ctrl/Cmd` (without `Alt`) requests a forced marquee
    /// starting even over nodes, pins, or wires.
    #[inline]
    pub const fn is_force_marquee(shift: bool, ctrl_or_cmd: bool, alt: bool) -> bool {
        shift && ctrl_or_cmd && !alt
    }
}

/// How marquee box hit-testing matches nodes and wires.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MarqueeMatchMode {
    /// Direction-aware CAD/UE mode (legacy blueprint default):
    /// dragging left-to-right uses Contain; dragging right-to-left uses Crossing/Intersect.
    #[default]
    Directional,
    /// Always require full containment inside the marquee rect.
    Contain,
    /// Always match any overlap/intersection with the marquee rect.
    Intersect,
}

impl MarqueeMatchMode {
    /// Cycles through `Directional -> Contain -> Intersect -> Directional`.
    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::Directional => Self::Contain,
            Self::Contain => Self::Intersect,
            Self::Intersect => Self::Directional,
        }
    }
}

/// Canonical selection state for a graph canvas view: sorted deduplicated nodes/wires plus `primary`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphSelectionState {
    pub primary: Option<NodeKey>,
    pub nodes: Vec<NodeKey>,
    pub wires: Vec<WireKey>,
}

impl GraphSelectionState {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.wires.is_empty()
    }

    #[inline]
    pub fn contains_node(&self, key: NodeKey) -> bool {
        self.nodes.binary_search(&key).is_ok()
    }

    #[inline]
    pub fn contains_wire(&self, key: WireKey) -> bool {
        self.wires.binary_search(&key).is_ok()
    }

    /// Returns selected nodes as a `HashSet` for fast per-frame preview/batch queries.
    pub fn node_set(&self) -> HashSet<NodeKey> {
        self.nodes.iter().copied().collect()
    }

    /// Applies a canonical node selection target with `intent` (matching legacy `select_target`).
    ///
    /// Selecting a node clears `wires` (matching legacy mutual exclusion between node & wire selection).
    /// Returns `true` if `primary`, `nodes`, or `wires` changed.
    pub fn select_node(&mut self, target: Option<NodeKey>, intent: GraphSelectionIntent) -> bool {
        let mut next_nodes = self.nodes.clone();
        match (target, intent) {
            (Some(node), GraphSelectionIntent::Toggle) => {
                if let Some(pos) = next_nodes.iter().position(|&id| id == node) {
                    next_nodes.remove(pos);
                } else {
                    next_nodes.push(node);
                }
            }
            (Some(node), GraphSelectionIntent::Add) => {
                if !next_nodes.contains(&node) {
                    next_nodes.push(node);
                }
            }
            (_, GraphSelectionIntent::Replace) => {
                next_nodes = target.into_iter().collect();
            }
            (None, GraphSelectionIntent::Add | GraphSelectionIntent::Toggle) => {}
        }
        next_nodes.sort_unstable();
        next_nodes.dedup();
        let next_primary = target
            .filter(|id| next_nodes.contains(id))
            .or_else(|| next_nodes.last().copied());
        let next_wires = Vec::new();
        let changed = self.nodes != next_nodes
            || self.primary != next_primary
            || self.wires != next_wires;
        self.nodes = next_nodes;
        self.primary = next_primary;
        self.wires = next_wires;
        changed
    }

    /// Handles a primary pointer press on `node` with `intent`.
    ///
    /// Returns `(selection_changed, should_begin_drag)`:
    /// - `Replace` on an already-selected node in a multi-selection (`nodes.len() > 1`)
    ///   preserves the full multi-selection and promotes `node` to `primary` so all
    ///   selected nodes drag together (matching legacy `blueprint_group_edit_tests`).
    /// - `Add` (`Shift`) adds `node` if absent without deselecting it, and allows dragging.
    /// - `Toggle` (`Ctrl`/`Cmd`) toggles `node`; dragging begins only if `node` remains selected.
    pub fn press_node(&mut self, node: NodeKey, intent: GraphSelectionIntent) -> (bool, bool) {
        let effective_intent = if intent == GraphSelectionIntent::Replace
            && self.nodes.len() > 1
            && self.contains_node(node)
        {
            GraphSelectionIntent::Add
        } else {
            intent
        };
        let changed = self.select_node(Some(node), effective_intent);
        let should_drag = self.contains_node(node);
        (changed, should_drag)
    }

    /// Selects a wire with `intent`.
    ///
    /// - `Replace` clears node selection and selects only `wire`.
    /// - `Add` appends `wire` without removing existing wires.
    /// - `Toggle` toggles `wire` in/out of `wires`.
    pub fn select_wire(&mut self, wire: WireKey, intent: GraphSelectionIntent) -> bool {
        let mut next_nodes = self.nodes.clone();
        let mut next_primary = self.primary;
        let mut next_wires = self.wires.clone();
        match intent {
            GraphSelectionIntent::Replace => {
                next_nodes.clear();
                next_primary = None;
                next_wires = vec![wire];
            }
            GraphSelectionIntent::Add => {
                if !next_wires.contains(&wire) {
                    next_wires.push(wire);
                }
            }
            GraphSelectionIntent::Toggle => {
                if let Some(pos) = next_wires.iter().position(|&k| k == wire) {
                    next_wires.remove(pos);
                } else {
                    next_wires.push(wire);
                }
            }
        }
        next_wires.sort_unstable();
        next_wires.dedup();
        let changed = self.nodes != next_nodes
            || self.primary != next_primary
            || self.wires != next_wires;
        self.nodes = next_nodes;
        self.primary = next_primary;
        self.wires = next_wires;
        changed
    }

    /// Replaces the selection with all given nodes and wires, preserving `primary` if still present.
    pub fn select_all(
        &mut self,
        nodes: impl IntoIterator<Item = NodeKey>,
        wires: impl IntoIterator<Item = WireKey>,
    ) -> bool {
        let next_nodes: Vec<NodeKey> = nodes.into_iter().collect();
        let next_wires: Vec<WireKey> = wires.into_iter().collect();
        self.apply_set(next_nodes, next_wires, self.primary)
    }

    /// Clears all selected nodes, wires, and primary.
    pub fn clear(&mut self) -> bool {
        self.apply_set(Vec::new(), Vec::new(), None)
    }

    /// Replaces the selection with sorted/deduped `nodes` and `wires`, resolving `primary`.
    pub fn apply_set(
        &mut self,
        mut nodes: Vec<NodeKey>,
        mut wires: Vec<WireKey>,
        preferred_primary: Option<NodeKey>,
    ) -> bool {
        nodes.sort_unstable();
        nodes.dedup();
        wires.sort_unstable();
        wires.dedup();
        let primary = preferred_primary
            .filter(|id| nodes.contains(id))
            .or_else(|| nodes.last().copied());
        let changed = self.nodes != nodes || self.wires != wires || self.primary != primary;
        self.nodes = nodes;
        self.wires = wires;
        self.primary = primary;
        changed
    }

    /// Drops any selected keys that no longer exist in the live graph.
    pub fn retain_existing(&mut self, nodes: &[GraphNodeView], wires: &[GraphWireView]) -> bool {
        let valid_nodes: HashSet<NodeKey> = nodes.iter().map(|n| n.key).collect();
        let valid_wires: HashSet<WireKey> = wires.iter().map(|w| w.key).collect();
        let next_nodes: Vec<NodeKey> = self
            .nodes
            .iter()
            .copied()
            .filter(|k| valid_nodes.contains(k))
            .collect();
        let next_wires: Vec<WireKey> = self
            .wires
            .iter()
            .copied()
            .filter(|k| valid_wires.contains(k))
            .collect();
        self.apply_set(next_nodes, next_wires, self.primary)
    }
}

#[inline]
fn clamp_to_viewport(pos: Vec2, viewport_size: Vec2) -> Vec2 {
    Vec2::new(
        pos.x.clamp(0.0, viewport_size.x.max(0.0)),
        pos.y.clamp(0.0, viewport_size.y.max(0.0)),
    )
}

#[inline]
fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.min.x <= b.max.x && a.max.x >= b.min.x && a.min.y <= b.max.y && a.max.y >= b.min.y
}

#[inline]
fn rect_contains(outer: Rect, inner: Rect) -> bool {
    inner.min.x >= outer.min.x
        && inner.max.x <= outer.max.x
        && inner.min.y >= outer.min.y
        && inner.max.y <= outer.max.y
}

#[inline]
fn point_in_rect(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

/// Active marquee box-selection session (view-local until committed on release).
#[derive(Clone, Debug, PartialEq)]
pub struct MarqueeSession {
    /// Anchor position in canvas world space so edge auto-pan shifts the screen anchor automatically.
    down_world: Vec2,
    /// Current pointer position in viewport-local screen pixels (clamped to viewport).
    current_local: Vec2,
    /// Modifier intent frozen at pointer press.
    intent: GraphSelectionIntent,
    /// Crossing vs Contain matching mode.
    match_mode: MarqueeMatchMode,
    /// Whether wires are also matched by the marquee box.
    include_wires: bool,
    /// Snapshot of selection when the marquee began.
    initial_nodes: Vec<NodeKey>,
    initial_wires: Vec<WireKey>,
    initial_primary: Option<NodeKey>,
}

impl MarqueeSession {
    /// Starts a new marquee session anchored at `down_local` (viewport-local screen px).
    pub fn begin(
        down_local: Vec2,
        camera: &GraphCamera,
        viewport_size: Vec2,
        intent: GraphSelectionIntent,
        match_mode: MarqueeMatchMode,
        include_wires: bool,
        initial: &GraphSelectionState,
    ) -> Self {
        let clamped = clamp_to_viewport(down_local, viewport_size);
        Self {
            down_world: camera.screen_to_world(clamped),
            current_local: clamped,
            intent,
            match_mode,
            include_wires,
            initial_nodes: initial.nodes.clone(),
            initial_wires: initial.wires.clone(),
            initial_primary: initial.primary,
        }
    }

    /// Updates the current pointer corner, clamped to `[0, viewport_size]`.
    pub fn update(&mut self, current_local: Vec2, viewport_size: Vec2) {
        self.current_local = clamp_to_viewport(current_local, viewport_size);
    }

    #[inline]
    pub fn down_world(&self) -> Vec2 {
        self.down_world
    }

    #[inline]
    pub fn down_local(&self, camera: &GraphCamera) -> Vec2 {
        camera.world_to_screen(self.down_world)
    }

    #[inline]
    pub fn current_local(&self) -> Vec2 {
        self.current_local
    }

    #[inline]
    pub fn intent(&self) -> GraphSelectionIntent {
        self.intent
    }

    #[inline]
    pub fn match_mode(&self) -> MarqueeMatchMode {
        self.match_mode
    }

    /// Returns `true` once the drag exceeds the 4px threshold (`len_sq >= 16.0`).
    #[inline]
    pub fn exceeded_threshold(&self, camera: &GraphCamera) -> bool {
        (self.current_local - self.down_local(camera)).length_squared() >= MARQUEE_DRAG_THRESHOLD_SQ
    }

    /// Returns `true` when crossing/intersect semantics apply (`right-to-left` in `Directional` mode).
    #[inline]
    pub fn is_crossing(&self, camera: &GraphCamera) -> bool {
        match self.match_mode {
            MarqueeMatchMode::Directional => self.current_local.x < self.down_local(camera).x,
            MarqueeMatchMode::Contain => false,
            MarqueeMatchMode::Intersect => true,
        }
    }

    /// Normalized viewport-local screen rect of the marquee box.
    #[inline]
    pub fn screen_rect(&self, camera: &GraphCamera) -> Rect {
        let down = self.down_local(camera);
        Rect::from_min_max(
            Vec2::new(down.x.min(self.current_local.x), down.y.min(self.current_local.y)),
            Vec2::new(down.x.max(self.current_local.x), down.y.max(self.current_local.y)),
        )
    }

    /// Normalized canvas world-space rect of the marquee box.
    #[inline]
    pub fn world_rect(&self, camera: &GraphCamera) -> Rect {
        let cur_world = camera.screen_to_world(self.current_local);
        Rect::from_min_max(
            Vec2::new(self.down_world.x.min(cur_world.x), self.down_world.y.min(cur_world.y)),
            Vec2::new(self.down_world.x.max(cur_world.x), self.down_world.y.max(cur_world.y)),
        )
    }

    /// 计算实时框选预览（优先复用 `wire_cache` 已细分折线段做精确线段-矩形相交，回退时对端点+Reroute 折线精确求交）。
    pub fn preview_selection_with_wire_cache(
        &self,
        camera: &GraphCamera,
        nodes: &[GraphNodeView],
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
        wire_cache: Option<&crate::wire_cache::WireGeometryCache>,
    ) -> GraphSelectionState {
        let mut selected_nodes: BTreeSet<NodeKey> = if self.intent == GraphSelectionIntent::Replace
        {
            BTreeSet::new()
        } else {
            self.initial_nodes.iter().copied().collect()
        };
        let mut selected_wires: BTreeSet<WireKey> = if self.intent == GraphSelectionIntent::Replace
        {
            BTreeSet::new()
        } else {
            self.initial_wires.iter().copied().collect()
        };

        if self.exceeded_threshold(camera) {
            let world_rect = self.world_rect(camera);
            let crossing = self.is_crossing(camera);

            for node in nodes {
                let nr = node.world_rect();
                let hit = if crossing {
                    rect_intersects(nr, world_rect)
                } else {
                    rect_contains(world_rect, nr)
                };
                if hit {
                    // Legacy semantics: Ctrl/Cmd (`Toggle`) subtracts hit items during marquee.
                    match self.intent {
                        GraphSelectionIntent::Toggle => {
                            selected_nodes.remove(&node.key);
                        }
                        GraphSelectionIntent::Replace | GraphSelectionIntent::Add => {
                            selected_nodes.insert(node.key);
                        }
                    }
                }
            }

            if self.include_wires {
                for wire in wires {
                    let hit = if let Some(segs) = wire_cache.and_then(|wc| wc.wire_active_segments(wire.key)) {
                        if crossing {
                            segs.iter().any(|s| {
                                segment_intersects_rect(
                                    Vec2::new(s.a_pos[0], s.a_pos[1]),
                                    Vec2::new(s.b_pos[0], s.b_pos[1]),
                                    world_rect,
                                )
                            })
                        } else {
                            segs.iter().all(|s| {
                                point_in_rect(world_rect, Vec2::new(s.a_pos[0], s.a_pos[1]))
                                    && point_in_rect(world_rect, Vec2::new(s.b_pos[0], s.b_pos[1]))
                            })
                        }
                    } else {
                        let (Some(&a), Some(&b)) = (
                            pin_positions.get(&wire.from_pin),
                            pin_positions.get(&wire.to_pin),
                        ) else {
                            continue;
                        };
                        if crossing {
                            let mut prev = a;
                            let mut any_hit = false;
                            for r in &wire.reroutes {
                                if segment_intersects_rect(prev, r.position, world_rect) {
                                    any_hit = true;
                                    break;
                                }
                                prev = r.position;
                            }
                            any_hit || segment_intersects_rect(prev, b, world_rect)
                        } else {
                            point_in_rect(world_rect, a)
                                && point_in_rect(world_rect, b)
                                && wire
                                    .reroutes
                                    .iter()
                                    .all(|r| point_in_rect(world_rect, r.position))
                        }
                    };
                    if hit {
                        match self.intent {
                            GraphSelectionIntent::Toggle => {
                                selected_wires.remove(&wire.key);
                            }
                            GraphSelectionIntent::Replace | GraphSelectionIntent::Add => {
                                selected_wires.insert(wire.key);
                            }
                        }
                    }
                }
            }
        }

        let nodes_vec: Vec<NodeKey> = selected_nodes.into_iter().collect();
        let wires_vec: Vec<WireKey> = selected_wires.into_iter().collect();
        let primary = self
            .initial_primary
            .filter(|id| nodes_vec.contains(id))
            .or_else(|| nodes_vec.last().copied());
        GraphSelectionState {
            primary,
            nodes: nodes_vec,
            wires: wires_vec,
        }
    }

    /// Computes the live preview selection without mutating authoritative graph selection.
    pub fn preview_selection(
        &self,
        camera: &GraphCamera,
        nodes: &[GraphNodeView],
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
    ) -> GraphSelectionState {
        self.preview_selection_with_wire_cache(camera, nodes, wires, pin_positions, None)
    }

    /// Consumes the marquee session on pointer release using exact cached wire polylines.
    pub fn finish_with_wire_cache(
        self,
        camera: &GraphCamera,
        nodes: &[GraphNodeView],
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
        wire_cache: Option<&crate::wire_cache::WireGeometryCache>,
    ) -> GraphSelectionState {
        self.preview_selection_with_wire_cache(camera, nodes, wires, pin_positions, wire_cache)
    }

    /// Consumes the marquee session on pointer release and returns the final selection state.
    pub fn finish(
        self,
        camera: &GraphCamera,
        nodes: &[GraphNodeView],
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
    ) -> GraphSelectionState {
        self.preview_selection(camera, nodes, wires, pin_positions)
    }
}

/// Liang-Barsky 线段与轴对齐矩形精确相交判定（替代易误选的整线端点 AABB）。
#[inline]
fn segment_intersects_rect(a: Vec2, b: Vec2, rect: Rect) -> bool {
    if point_in_rect(rect, a) || point_in_rect(rect, b) {
        return true;
    }
    let d = b - a;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    let checks = [
        (-d.x, a.x - rect.min.x),
        (d.x, rect.max.x - a.x),
        (-d.y, a.y - rect.min.y),
        (d.y, rect.max.y - a.y),
    ];
    for (p, q) in checks {
        if p.abs() <= 1.0e-8 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return false;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    t0 <= t1
}

/// Computes the world-space bounding rect of `selected_nodes`, falling back to all `nodes`
/// when `selected_nodes` is empty (for `F` focus-selection / fit-canvas shortcut).
pub fn selection_or_all_world_bounds(
    nodes: &[GraphNodeView],
    selected_nodes: &[NodeKey],
) -> Option<Rect> {
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    let mut count = 0usize;

    let selected_set: Option<HashSet<NodeKey>> =
        (!selected_nodes.is_empty()).then(|| selected_nodes.iter().copied().collect());
    for node in nodes {
        if let Some(set) = &selected_set
            && !set.contains(&node.key)
        {
            continue;
        }
        let r = node.world_rect();
        min = Vec2::new(min.x.min(r.min.x), min.y.min(r.min.y));
        max = Vec2::new(max.x.max(r.max.x), max.y.max(r.max.y));
        count += 1;
    }

    if count == 0 && selected_set.is_some() {
        return selection_or_all_world_bounds(nodes, &[]);
    }
    (count > 0).then(|| Rect::from_min_max(min, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use math::Color32;

    fn make_node(id: u64, x: f32, y: f32, w: f32, h: f32) -> GraphNodeView {
        GraphNodeView {
            key: NodeKey(id),
            title: format!("Node {id}"),
            subtitle: None,
            category: "Test".into(),
            position: Vec2::new(x, y),
            size: Vec2::new(w, h),
            header_color: Color32::from_rgb(255, 255, 255),
            body_color: None,
            selected: false,
            dimmed: false,
            has_error: false,
            is_reroute: false,
            inputs: Vec::new(),
            outputs: Vec::new(),
        }
    }

    #[test]
    fn modifier_intent_and_force_marquee_match_legacy_rules() {
        assert_eq!(
            GraphSelectionIntent::from_modifiers(false, false),
            GraphSelectionIntent::Replace
        );
        assert_eq!(
            GraphSelectionIntent::from_modifiers(true, false),
            GraphSelectionIntent::Add
        );
        assert_eq!(
            GraphSelectionIntent::from_modifiers(false, true),
            GraphSelectionIntent::Toggle
        );
        assert_eq!(
            GraphSelectionIntent::from_modifiers(true, true),
            GraphSelectionIntent::Toggle
        );
        assert!(GraphSelectionIntent::is_force_marquee(true, true, false));
        assert!(!GraphSelectionIntent::is_force_marquee(true, true, true));
        assert!(!GraphSelectionIntent::is_force_marquee(true, false, false));
        assert!(!GraphSelectionIntent::is_force_marquee(false, true, false));
    }

    #[test]
    fn multi_select_drag_preservation_and_shift_vs_ctrl_click() {
        let mut sel = GraphSelectionState::default();
        let a = NodeKey(1);
        let b = NodeKey(2);

        // Plain press selects A and drags.
        assert_eq!(sel.press_node(a, GraphSelectionIntent::Replace), (true, true));
        assert_eq!(sel.nodes, vec![a]);
        assert_eq!(sel.primary, Some(a));

        // Shift+press adds B without deselecting A.
        assert_eq!(sel.press_node(b, GraphSelectionIntent::Add), (true, true));
        assert_eq!(sel.nodes, vec![a, b]);
        assert_eq!(sel.primary, Some(b));

        // Shift+press on already-selected A keeps both A and B (Add never removes).
        assert_eq!(sel.press_node(a, GraphSelectionIntent::Add), (true, true));
        assert_eq!(sel.nodes, vec![a, b]);
        assert_eq!(sel.primary, Some(a));

        // Plain press on already-selected B in multi-selection preserves both and promotes primary.
        assert_eq!(sel.press_node(b, GraphSelectionIntent::Replace), (true, true));
        assert_eq!(sel.nodes, vec![a, b]);
        assert_eq!(sel.primary, Some(b));

        // Ctrl/Cmd+press on selected B removes B and does not start drag.
        assert_eq!(sel.press_node(b, GraphSelectionIntent::Toggle), (true, false));
        assert_eq!(sel.nodes, vec![a]);
        assert_eq!(sel.primary, Some(a));
    }

    #[test]
    fn directional_marquee_contain_vs_crossing_and_ctrl_subtract() {
        let cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 800.0);
        let nodes = vec![
            make_node(1, 100.0, 100.0, 120.0, 80.0),
            make_node(2, 320.0, 100.0, 120.0, 80.0),
        ];
        let pins = HashMap::new();

        // Left-to-right (Contain): partially covering Node 1 must NOT select it.
        let mut m = MarqueeSession::begin(
            Vec2::new(80.0, 80.0),
            &cam,
            vp,
            GraphSelectionIntent::Replace,
            MarqueeMatchMode::Directional,
            false,
            &GraphSelectionState::default(),
        );
        m.update(Vec2::new(160.0, 200.0), vp);
        assert!(!m.is_crossing(&cam));
        assert!(m.preview_selection(&cam, &nodes, &[], &pins).nodes.is_empty());

        // Right-to-left (Crossing): partially covering Node 1 MUST select it.
        let mut m_cross = MarqueeSession::begin(
            Vec2::new(160.0, 200.0),
            &cam,
            vp,
            GraphSelectionIntent::Replace,
            MarqueeMatchMode::Directional,
            false,
            &GraphSelectionState::default(),
        );
        m_cross.update(Vec2::new(80.0, 80.0), vp);
        assert!(m_cross.is_crossing(&cam));
        let res = m_cross.finish(&cam, &nodes, &[], &pins);
        assert_eq!(res.nodes, vec![NodeKey(1)]);

        // Ctrl/Cmd (`Toggle`) marquee ONLY subtracts selected nodes, never adds unselected ones.
        let mut initial = GraphSelectionState::default();
        initial.select_node(Some(NodeKey(1)), GraphSelectionIntent::Replace);
        let mut m_sub = MarqueeSession::begin(
            Vec2::new(60.0, 60.0),
            &cam,
            vp,
            GraphSelectionIntent::Toggle,
            MarqueeMatchMode::Directional,
            false,
            &initial,
        );
        m_sub.update(Vec2::new(500.0, 240.0), vp);
        let after_sub = m_sub.finish(&cam, &nodes, &[], &pins);
        assert!(
            after_sub.nodes.is_empty(),
            "Ctrl/Cmd marquee must subtract Node 1 and NOT add Node 2"
        );
    }

    #[test]
    fn marquee_below_threshold_clears_on_replace_and_keeps_on_add_or_toggle() {
        let cam = GraphCamera::default();
        let vp = Vec2::new(1000.0, 800.0);
        let nodes = vec![make_node(1, 100.0, 100.0, 120.0, 80.0)];
        let pins = HashMap::new();
        let mut initial = GraphSelectionState::default();
        initial.select_node(Some(NodeKey(1)), GraphSelectionIntent::Replace);

        for (intent, expected_len) in [
            (GraphSelectionIntent::Replace, 0),
            (GraphSelectionIntent::Add, 1),
            (GraphSelectionIntent::Toggle, 1),
        ] {
            let mut m = MarqueeSession::begin(
                Vec2::new(20.0, 20.0),
                &cam,
                vp,
                intent,
                MarqueeMatchMode::Directional,
                false,
                &initial,
            );
            m.update(Vec2::new(22.0, 22.0), vp); // < 4px
            assert!(!m.exceeded_threshold(&cam));
            let res = m.finish(&cam, &nodes, &[], &pins);
            assert_eq!(res.nodes.len(), expected_len);
        }
    }

    #[test]
    fn marquee_world_anchor_tracks_edge_auto_pan() {
        let mut cam = GraphCamera::default();
        let vp = Vec2::new(800.0, 600.0);
        let down = Vec2::new(200.0, 200.0);
        let mut m = MarqueeSession::begin(
            down,
            &cam,
            vp,
            GraphSelectionIntent::Replace,
            MarqueeMatchMode::Directional,
            false,
            &GraphSelectionState::default(),
        );
        m.update(Vec2::new(796.0, 260.0), vp);
        assert!(m.exceeded_threshold(&cam));

        let delta = cam.step_edge_auto_pan(m.current_local(), vp, 1.0 / 60.0, None);
        assert!(delta.x > 0.0, "edge auto-pan near right border must pan world right");
        assert!(
            m.screen_rect(&cam).min.x < down.x,
            "world-anchored marquee start must shift left in screen space as camera pans right"
        );
    }

    #[test]
    fn crossing_marquee_uses_exact_wire_polyline_not_endpoint_aabb() {
        let cam = GraphCamera::default();
        let vp = Vec2::new(800.0, 600.0);
        let wire = GraphWireView {
            key: WireKey(1),
            from_pin: PinKey(1),
            to_pin: PinKey(2),
            from_node: NodeKey(1),
            to_node: NodeKey(2),
            kind: crate::model::WireKind::Data,
            color: Color32::from_rgb(255, 255, 255),
            selected: false,
            hovered: false,
            has_error: false,
            dimmed: false,
            pulse_u: None,
            reroutes: Vec::new(),
        };
        let mut pins = HashMap::new();
        pins.insert(PinKey(1), Vec2::new(0.0, 0.0));
        pins.insert(PinKey(2), Vec2::new(200.0, 200.0));

        // 右下角空白处 (165, 5) - (195, 35) 落在端点 AABB [0..200, 0..200] 内，但离对角线很远 -> 绝不可误选！
        let mut miss_box = MarqueeSession::begin(
            Vec2::new(195.0, 35.0),
            &cam,
            vp,
            GraphSelectionIntent::Replace,
            MarqueeMatchMode::Directional, // right-to-left => Crossing
            true,
            &GraphSelectionState::default(),
        );
        miss_box.update(Vec2::new(165.0, 5.0), vp);
        let res_miss = miss_box.finish(&cam, &[], &[wire.clone()], &pins);
        assert!(
            res_miss.wires.is_empty(),
            "Crossing 框选不得因端点 AABB 重叠而误选未穿过的连线"
        );

        // 真正横穿中段 (90, 90) - (110, 110) 的框选 -> 必须命中！
        let mut hit_box = MarqueeSession::begin(
            Vec2::new(110.0, 110.0),
            &cam,
            vp,
            GraphSelectionIntent::Replace,
            MarqueeMatchMode::Directional,
            true,
            &GraphSelectionState::default(),
        );
        hit_box.update(Vec2::new(90.0, 90.0), vp);
        let res_hit = hit_box.finish(&cam, &[], &[wire], &pins);
        assert_eq!(res_hit.wires, vec![WireKey(1)]);
    }
}
