//! Adaptive De Casteljau wire tessellation cache, viewport AABB culling, incremental
//! `k / N` dirty-slice GPU uploads, decoupled core/orb segment lists, exact `[A, B]`
//! hit-testing, and Reroute anchor support.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use cell_graphics::{
    WIRE_FLAG_DIMMED, WIRE_FLAG_ERROR, WIRE_FLAG_EXEC_FLOW, WIRE_FLAG_HOVERED,
    WIRE_FLAG_ORB_LAYER, WIRE_FLAG_SELECTED, WireSegInstance, pack_graph_rgba8,
};
use math::algorithm::discrete::{
    cubic_bezier_aabb_2d, de_casteljau_2d, point_to_segment_distance_sq,
    subdivide_cubic_bezier_adaptive,
};
use math::{Color32, Point2, Rect, Vec2};
use web_time::{Duration, Instant};

use crate::model::{GraphWireView, NodeKey, PinKey, WireKey, WireKind};
use crate::tokens::{WireQualityConfig, WireStyleTokens};

/// Reason triggering adaptive curve tessellation rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireRebuildTrigger {
    None,
    PointerUp,
    TopologyChanged,
    ParamsChanged,
    ZoomDebounce250ms,
}

/// Result of exact `[A, B]` polyline wire hit-testing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireHit {
    pub wire: WireKey,
    /// Span index between consecutive endpoints / reroute anchors (used when inserting a new Reroute).
    pub span_index: usize,
    /// Closest point on the wire in world space.
    pub world_pos: Vec2,
    /// Normalized cumulative arc length `u ∈ [0, 1]` at the hit point.
    pub arc_u: f32,
    /// Distance from cursor to wire centerline in world space.
    pub distance_world: f32,
}

/// Summary statistics from the most recent [`WireGeometryCache::sync`] pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WireCacheStats {
    pub total_wires: usize,
    pub visible_wires: usize,
    pub culled_wires: usize,
    pub dirty_wires: usize,
    pub core_segments: usize,
    /// Total active segments across ALL wires prior to viewport culling.
    pub unculled_core_segments: usize,
    pub orb_segments: usize,
    pub full_rebuilds: u64,
    pub incremental_updates: u64,
    pub last_trigger: Option<WireRebuildTrigger>,
    pub estimated_overdraw: f32,
}

#[derive(Clone, Debug)]
struct CachedWireEntry {
    key: WireKey,
    source_wire_idx: usize,
    from_node: NodeKey,
    to_node: NodeKey,
    from_pos: Vec2,
    to_pos: Vec2,
    /// 当前端点坐标是否有效（端点缺失或非有限时为 `false`，主动撤销幽灵几何）。
    endpoints_valid: bool,
    reroute_positions: Vec<Vec2>,
    /// 纯中心线世界空间 AABB（不耦合构建时 zoom，裁剪阶段按当前 zoom 动态外扩视口）。
    aabb: Rect,
    /// Slice inside `WireGeometryCache::pool_segments` (backing tessellation cache with headroom).
    pool_range: Range<usize>,
    /// Number of active (non-padding) segments at the head of `pool_range`.
    active_seg_count: usize,
    /// Precomputed OBB world-space area (for overdraw telemetry without per-frame `sqrt()`).
    obb_area_world: f32,
    /// Slice inside `WireGeometryCache::visible_core_segments` when currently visible on screen.
    visible_range: Option<Range<usize>>,
    /// Span index per segment (for Reroute insertion).
    span_indices: Vec<usize>,
    selected: bool,
    hovered: bool,
    has_error: bool,
    dimmed: bool,
    kind: WireKind,
    color: Color32,
    /// Decoupled pulse progress — ONLY consumed by `orb_segments`, never dirties `core_segments`.
    pulse_u: Option<f32>,
}

#[inline]
fn vec2_is_finite(v: Vec2) -> bool {
    v.x.is_finite() && v.y.is_finite()
}

#[inline]
fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.min.x <= b.max.x && a.max.x >= b.min.x && a.min.y <= b.max.y && a.max.y >= b.min.y
}

#[inline]
fn rect_contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

#[inline]
fn rects_close(a: Rect, b: Rect) -> bool {
    (a.min.x - b.min.x).abs() <= 1.0e-3
        && (a.min.y - b.min.y).abs() <= 1.0e-3
        && (a.max.x - b.max.x).abs() <= 1.0e-3
        && (a.max.y - b.max.y).abs() <= 1.0e-3
}

/// Computes horizontal cubic Bezier control points for one span `(a -> b)` with smooth
/// forward S-curve and backward loop-back handles.
#[inline]
pub fn wire_span_control_points(a: Vec2, b: Vec2, tension: f32) -> [Point2; 4] {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let chord = (dx * dx + dy * dy).sqrt();
    // Preserve existing default `tension = 0.45` as 1.0x reference scale so saved presets stay stable.
    let tension_scale = (tension / 0.45).clamp(0.15, 2.5);
    let raw_handle = if dx >= 0.0 {
        (dx * 0.5).clamp((chord * 0.45).min(16.0), 180.0)
    } else {
        (-dx * 0.42).max(dy.abs() * 0.35 + 24.0).clamp(22.0, 170.0)
    };
    let handle = (raw_handle * tension_scale).max(0.0);
    let p0 = Point2::new(a.x, a.y);
    let p1 = Point2::new(a.x + handle, a.y);
    let p2 = Point2::new(b.x - handle, b.y);
    let p3 = Point2::new(b.x, b.y);
    [p0, p1, p2, p3]
}

/// Tessellates a full wire (including any intermediate Reroute anchors) using De Casteljau
/// flatness-adaptive subdivision, returning `(aabb, obb_area_world)`.
fn tessellate_wire_chain(
    wire: &GraphWireView,
    from_pos: Vec2,
    to_pos: Vec2,
    style: &WireStyleTokens,
    quality: &WireQualityConfig,
    zoom: f32,
    depth_z: f32,
    out_segs: &mut Vec<WireSegInstance>,
    out_spans: &mut Vec<usize>,
) -> (Rect, f32) {
    out_segs.clear();
    out_spans.clear();

    let world_tol = quality.world_flatness_tol(zoom);
    let tension = style.curve_tension;

    let mut waypoints = Vec::with_capacity(2 + wire.reroutes.len());
    waypoints.push(from_pos);
    for rr in &wire.reroutes {
        waypoints.push(rr.position);
    }
    waypoints.push(to_pos);

    let mut raw_points: Vec<(Point2, usize)> = Vec::with_capacity(16 * (waypoints.len() - 1));
    let mut aabb_min = Vec2::new(f32::INFINITY, f32::INFINITY);
    let mut aabb_max = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);

    for (span_idx, pair) in waypoints.windows(2).enumerate() {
        let [p0, p1, p2, p3] = wire_span_control_points(pair[0], pair[1], tension);
        let span_aabb = cubic_bezier_aabb_2d(p0, p1, p2, p3);
        aabb_min = Vec2::new(aabb_min.x.min(span_aabb.min.x), aabb_min.y.min(span_aabb.min.y));
        aabb_max = Vec2::new(aabb_max.x.max(span_aabb.max.x), aabb_max.y.max(span_aabb.max.y));

        if quality.adaptive_subdivision {
            let pts = subdivide_cubic_bezier_adaptive(p0, p1, p2, p3, world_tol, quality.max_depth);
            for (i, pt) in pts.into_iter().enumerate() {
                if span_idx > 0 && i == 0 {
                    continue;
                }
                raw_points.push((pt.pos, span_idx));
            }
        } else {
            let segs = usize::from(quality.fixed_segments.clamp(2, 48));
            for i in 0..=segs {
                if span_idx > 0 && i == 0 {
                    continue;
                }
                let t = i as f32 / segs as f32;
                let pt = de_casteljau_2d(&[p0, p1, p2, p3], t);
                raw_points.push((pt, span_idx));
            }
        }
    }

    if raw_points.len() < 2 {
        return (Rect::from_min_max(from_pos, to_pos), 0.0);
    }

    // Recompute exact global normalized cumulative arc length across all Reroute spans
    // so pulse orbs glide at constant speed across the entire multi-span chain.
    let mut cum_len = Vec::with_capacity(raw_points.len());
    cum_len.push(0.0_f32);
    let mut total_len = 0.0_f32;
    for w in raw_points.windows(2) {
        total_len += (w[1].0 - w[0].0).length();
        cum_len.push(total_len);
    }
    let inv_total = if total_len > 1.0e-5 {
        1.0 / total_len
    } else {
        0.0
    };

    let mut flags = 0u32;
    if wire.selected {
        flags |= WIRE_FLAG_SELECTED;
    }
    if wire.hovered {
        flags |= WIRE_FLAG_HOVERED;
    }
    if wire.has_error {
        flags |= WIRE_FLAG_ERROR;
    }
    if wire.kind == WireKind::Exec {
        flags |= WIRE_FLAG_EXEC_FLOW;
    }
    if wire.dimmed {
        flags |= WIRE_FLAG_DIMMED;
    }

    // 错误发光色由 GPU `WireThemeUniform::error_color` 在着色器中按 `WIRE_FLAG_ERROR` 动态注入，
    // 静态实例始终打包 `wire.color`，彻底实现切深浅主题零缓冲重建与零脏线上传。
    let color_rgba8 = pack_graph_rgba8(wire.color);
    let glow_color_rgba8 = color_rgba8;
    let half_w = style.base_half_width_px;
    let obb_w = (half_w + style.feather_sigma_px * 2.5) * 2.0;
    let mut obb_area_world = 0.0_f32;

    for i in 0..(raw_points.len() - 1) {
        let (a, _) = raw_points[i];
        let (b, span_idx) = raw_points[i + 1];
        let seg_len = cum_len[i + 1] - cum_len[i];
        obb_area_world += (seg_len + obb_w) * obb_w;
        let u0 = if inv_total > 0.0 {
            (cum_len[i] * inv_total).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let u1 = if inv_total > 0.0 {
            (cum_len[i + 1] * inv_total).clamp(0.0, 1.0)
        } else {
            1.0
        };
        out_segs.push(WireSegInstance {
            a_pos: [a.x, a.y],
            b_pos: [b.x, b.y],
            u_range: [u0, u1],
            width_z: [half_w, depth_z],
            color_rgba8,
            glow_color_rgba8,
            // Pulse params are populated exclusively on the decoupled `orb_segments` buffer;
            // `core_segments` stays static while pulse orbs glide along the wire!
            pulse_params: [-1.0, 0.0],
            flags,
            wire_id_lo: wire.key.0 as u32,
            // Slot `taper_and_alpha[0]` carries total wire world arc length so the GPU shader
            // renders a true screen-space circular teardrop orb head regardless of wire length.
            taper_and_alpha: [total_len.max(1.0), 1.0],
        });
        out_spans.push(span_idx);
    }

    // 缓存纯中心线世界空间 AABB，裁剪时按当前 zoom 动态外扩视口，避免缩小视图时复用旧 pad 导致边缘误裁。
    (Rect::from_min_max(aabb_min, aabb_max), obb_area_world)
}

/// Bundled per-frame viewport & style parameters for [`WireGeometryCache::sync`].
#[derive(Clone, Copy, Debug)]
pub struct WireSyncParams<'a> {
    pub visible_world: Rect,
    pub zoom: f32,
    pub style: &'a WireStyleTokens,
    pub quality: &'a WireQualityConfig,
    pub pointer_up_now: bool,
    pub now: Instant,
}

/// Manages adaptive wire tessellation, true GPU viewport AABB culling, incremental dirty-slice
/// uploads (`k / N`), decoupled orb wide-quad extraction, and exact `[A, B]` polyline hit-testing.
pub struct WireGeometryCache {
    entries: Vec<CachedWireEntry>,
    index_by_wire: HashMap<WireKey, usize>,
    /// Full tessellated backing pool for all `N` wires (pan/zoom never re-tessellates).
    pool_segments: Vec<WireSegInstance>,
    /// Cached sum of `active_seg_count` across all entries (updated only on rebuild/edit).
    total_active_core_segments: usize,
    /// Compact GPU-submitted draw buffer containing ONLY visible wires when culling is enabled.
    visible_core_segments: Vec<WireSegInstance>,
    /// Indices into `entries` currently packed inside `visible_core_segments`.
    visible_entry_indices: Vec<usize>,
    /// Reusable scratch list to detect visible-set changes with zero per-frame allocations.
    scratch_visible_indices: Vec<usize>,
    /// Decoupled wide-quad segments for only the 2–4 segments overlapping active pulse orbs.
    orb_segments: Vec<WireSegInstance>,
    dirty_ranges: Vec<Range<usize>>,
    dirty_mode_full: bool,
    tessellated_zoom: f32,
    last_quality: Option<WireQualityConfig>,
    last_tension: f32,
    last_base_half_width: f32,
    last_cull_pad_world: f32,
    last_visible_world: Option<Rect>,
    last_revision: Option<u64>,
    last_zoom_rebuild: Option<Instant>,
    pending_zoom_rebuild: bool,
    stats: WireCacheStats,
    scratch_segs: Vec<WireSegInstance>,
    scratch_spans: Vec<usize>,
}

impl Default for WireGeometryCache {
    fn default() -> Self {
        Self::new()
    }
}

impl WireGeometryCache {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            index_by_wire: HashMap::new(),
            pool_segments: Vec::new(),
            total_active_core_segments: 0,
            visible_core_segments: Vec::new(),
            visible_entry_indices: Vec::new(),
            scratch_visible_indices: Vec::new(),
            orb_segments: Vec::new(),
            dirty_ranges: Vec::new(),
            dirty_mode_full: true,
            tessellated_zoom: 1.0,
            last_quality: None,
            last_tension: 0.45,
            last_base_half_width: 1.65,
            last_cull_pad_world: 0.0,
            last_visible_world: None,
            last_revision: None,
            last_zoom_rebuild: None,
            pending_zoom_rebuild: false,
            stats: WireCacheStats::default(),
            scratch_segs: Vec::new(),
            scratch_spans: Vec::new(),
        }
    }

    /// Marks the cache as needing a zoom-precision rebuild on the next `pointerup` or debounce tick.
    pub fn notify_zoom_changed(&mut self, zoom: f32) {
        if (zoom / self.tessellated_zoom.max(1.0e-4) - 1.0).abs() > 0.12 {
            self.pending_zoom_rebuild = true;
        }
    }

    /// Forces an immediate tessellation rebuild on `pointerup` if zoom drifted during interaction.
    pub fn notify_pointer_up(&mut self) {
        if self.pending_zoom_rebuild {
            self.last_zoom_rebuild = None;
        }
    }

    /// Synchronizes wire geometry with current pin positions, viewport, zoom, and tokens.
    ///
    /// - Off-screen wires are excluded from the GPU `core_segments` draw buffer when
    ///   `quality.viewport_culling` is enabled, drastically cutting GPU vertex/fragment work.
    /// - Moving pulse orbs updates ONLY the tiny `orb_segments` buffer (0 core dirty ranges).
    /// - Switching `WireThemeUniform` colors (Dark <-> Light) does NOT trigger buffer rebuilds.
    pub fn sync(
        &mut self,
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
        params: &WireSyncParams<'_>,
    ) {
        self.sync_inner(None, wires, pin_positions, params);
    }

    /// Revision-gated fast-path variant of [`WireGeometryCache::sync`].
    ///
    /// When `graph_revision` matches the previous frame (e.g. steady-state pulse animation,
    /// camera panning, or zooming), the `O(N)` endpoint/flags diff loop is skipped entirely.
    /// Callers must bump `graph_revision` whenever node positions, wire topology, reroutes,
    /// selection, hover, error, color, or kind change (pulse-only updates need NOT bump it).
    pub fn sync_with_revision(
        &mut self,
        graph_revision: u64,
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
        params: &WireSyncParams<'_>,
    ) {
        self.sync_inner(Some(graph_revision), wires, pin_positions, params);
    }

    fn sync_inner(
        &mut self,
        graph_revision: Option<u64>,
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
        params: &WireSyncParams<'_>,
    ) {
        let visible_world = params.visible_world;
        let zoom = params.zoom;
        let style = params.style;
        let quality = params.quality;
        let pointer_up_now = params.pointer_up_now;
        let now = params.now;
        self.dirty_ranges.clear();
        self.dirty_mode_full = false;

        let cull_pad_world = (style.base_half_width_px.max(0.5)
            * style.exec_width_multiplier.max(1.0)
            + style.orb_radius_px.max(0.0)
            + style.feather_sigma_px.max(0.0) * 2.5)
            / zoom.max(0.05);
        let expanded_visible_world = Rect::from_min_max(
            visible_world.min - Vec2::splat(cull_pad_world),
            visible_world.max + Vec2::splat(cull_pad_world),
        );
        let cull_pad_changed = (self.last_cull_pad_world - cull_pad_world).abs() > 1.0e-3;
        let culling_changed = self
            .last_quality
            .is_none_or(|q| q.viewport_culling != quality.viewport_culling);
        let tess_params_changed = self.last_quality.is_none_or(|q| {
            (q.flatness_tol_px - quality.flatness_tol_px).abs() > 1.0e-5
                || q.max_depth != quality.max_depth
                || q.rebuild_debounce_ms != quality.rebuild_debounce_ms
                || q.adaptive_subdivision != quality.adaptive_subdivision
                || (!quality.adaptive_subdivision && q.fixed_segments != quality.fixed_segments)
        }) || (self.last_tension - style.curve_tension).abs() > 1.0e-4
            || (self.last_base_half_width - style.base_half_width_px).abs() > 1.0e-4;

        let zoom_ratio = (zoom.max(0.05) / self.tessellated_zoom.max(0.05) - 1.0).abs();
        let debounce_elapsed = self.last_zoom_rebuild.is_none_or(|t| {
            now.saturating_duration_since(t) >= Duration::from_millis(quality.rebuild_debounce_ms)
        });
        let zoom_trigger = if pointer_up_now && (self.pending_zoom_rebuild || zoom_ratio > 0.08) {
            Some(WireRebuildTrigger::PointerUp)
        } else if (self.pending_zoom_rebuild || zoom_ratio > 0.18) && debounce_elapsed {
            Some(WireRebuildTrigger::ZoomDebounce250ms)
        } else {
            None
        };

        let same_revision = graph_revision.is_some()
            && self.last_revision == graph_revision
            && wires.len() == self.entries.len();

        let topology_changed = if same_revision {
            false
        } else {
            wires.len() != self.entries.len()
                || wires
                    .iter()
                    .zip(self.entries.iter())
                    .any(|(w, e)| w.key != e.key)
        };

        let full_rebuild_trigger = if topology_changed {
            Some(WireRebuildTrigger::TopologyChanged)
        } else if tess_params_changed {
            Some(WireRebuildTrigger::ParamsChanged)
        } else if !quality.incremental_dirty_upload && !same_revision {
            Some(WireRebuildTrigger::ParamsChanged)
        } else {
            zoom_trigger
        };

        let mut visible_needs_repack = culling_changed || cull_pad_changed;

        if let Some(trigger) = full_rebuild_trigger {
            self.rebuild_all(wires, pin_positions, params, trigger);
            self.repack_visible_core_segments(expanded_visible_world, quality);
            self.last_revision = graph_revision;
            self.last_visible_world = Some(expanded_visible_world);
            self.last_cull_pad_world = cull_pad_world;
            self.rebuild_orb_and_stats(wires, visible_world, zoom, style, quality);
            return;
        }

        // Update cached quality flags (e.g. toggling orb_layer_split or viewport_culling
        // without forcing full curve re-tessellation).
        self.last_quality = Some(*quality);

        if same_revision {
            // Fast path: graph topology, endpoints, and visual flags are unchanged.
            self.stats.dirty_wires = 0;
        } else {
            // Incremental `k / N` dirty update: only re-tessellate wires whose endpoints,
            // reroutes, or non-pulse visual flags changed.
            let mut dirty_wires = 0usize;
            let mut needs_compaction = false;

            for (idx, wire) in wires.iter().enumerate() {
                let endpoints = pin_positions
                    .get(&wire.from_pin)
                    .copied()
                    .zip(pin_positions.get(&wire.to_pin).copied())
                    .filter(|(a, b)| vec2_is_finite(*a) && vec2_is_finite(*b));

                let Some((from_pos, to_pos)) = endpoints else {
                    // 端点缺失或非有限：主动撤销旧几何，彻底杜绝幽灵连线残留。
                    if self.entries[idx].endpoints_valid {
                        dirty_wires += 1;
                        let old_pool = self.entries[idx].pool_range.clone();
                        let prev_active = self.entries[idx].active_seg_count;
                        for dead in &mut self.pool_segments[old_pool.start..old_pool.end] {
                            *dead = WireSegInstance::default();
                        }
                        if let Some(vrange) = self.entries[idx].visible_range.clone() {
                            for dead in &mut self.visible_core_segments[vrange.start..vrange.end] {
                                *dead = WireSegInstance::default();
                            }
                            self.dirty_ranges.push(vrange);
                            visible_needs_repack = true;
                        }
                        self.total_active_core_segments =
                            self.total_active_core_segments.saturating_sub(prev_active);
                        let entry_mut = &mut self.entries[idx];
                        entry_mut.endpoints_valid = false;
                        entry_mut.active_seg_count = 0;
                        entry_mut.obb_area_world = 0.0;
                        entry_mut.span_indices.clear();
                        entry_mut.aabb = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
                    }
                    continue;
                };
                let entry = &self.entries[idx];
                let geom_changed = !entry.endpoints_valid
                    || !vec2_is_finite(entry.from_pos)
                    || !vec2_is_finite(entry.to_pos)
                    || (entry.from_pos - from_pos).length_squared() > 1.0e-4
                    || (entry.to_pos - to_pos).length_squared() > 1.0e-4
                    || entry.reroute_positions.len() != wire.reroutes.len()
                    || entry
                        .reroute_positions
                        .iter()
                        .zip(wire.reroutes.iter())
                        .any(|(old, new_rr)| {
                            !vec2_is_finite(*old)
                                || !vec2_is_finite(new_rr.position)
                                || (*old - new_rr.position).length_squared() > 1.0e-4
                        });

                let state_changed = entry.selected != wire.selected
                    || entry.hovered != wire.hovered
                    || entry.has_error != wire.has_error
                    || entry.dimmed != wire.dimmed
                    || entry.kind != wire.kind
                    || entry.color != wire.color;

                if !geom_changed && !state_changed {
                    continue;
                }
                dirty_wires += 1;

                let depth_z = Self::wire_depth_z(idx, wires.len(), wire.selected, wire.has_error);
                if !geom_changed && state_changed {
                    // Pure state update in-place: zero tessellation!
                    let pool_start = entry.pool_range.start;
                    let active = entry.active_seg_count;
                    let mut flags = 0u32;
                    if wire.selected {
                        flags |= WIRE_FLAG_SELECTED;
                    }
                    if wire.hovered {
                        flags |= WIRE_FLAG_HOVERED;
                    }
                    if wire.has_error {
                        flags |= WIRE_FLAG_ERROR;
                    }
                    if wire.kind == WireKind::Exec {
                        flags |= WIRE_FLAG_EXEC_FLOW;
                    }
                    if wire.dimmed {
                        flags |= WIRE_FLAG_DIMMED;
                    }
                    let color_rgba8 = pack_graph_rgba8(wire.color);
                    let glow_color_rgba8 = color_rgba8;
                    for seg in &mut self.pool_segments[pool_start..pool_start + active] {
                        seg.flags = flags;
                        seg.width_z[1] = depth_z;
                        seg.color_rgba8 = color_rgba8;
                        seg.glow_color_rgba8 = glow_color_rgba8;
                    }
                    if let Some(vrange) = &entry.visible_range {
                        let vend = (vrange.start + active).min(vrange.end);
                        for seg in &mut self.visible_core_segments[vrange.start..vend] {
                            seg.flags = flags;
                            seg.width_z[1] = depth_z;
                            seg.color_rgba8 = color_rgba8;
                            seg.glow_color_rgba8 = glow_color_rgba8;
                        }
                        self.dirty_ranges.push(vrange.start..vend);
                    }
                    let entry_mut = &mut self.entries[idx];
                    entry_mut.selected = wire.selected;
                    entry_mut.hovered = wire.hovered;
                    entry_mut.has_error = wire.has_error;
                    entry_mut.dimmed = wire.dimmed;
                    entry_mut.kind = wire.kind;
                    entry_mut.color = wire.color;
                    continue;
                }

                // Geometry changed: re-tessellate ONLY this wire.
                let (aabb, obb_area_world) = tessellate_wire_chain(
                    wire,
                    from_pos,
                    to_pos,
                    style,
                    quality,
                    self.tessellated_zoom,
                    depth_z,
                    &mut self.scratch_segs,
                    &mut self.scratch_spans,
                );
                let old_pool = entry.pool_range.clone();
                let prev_active = entry.active_seg_count;
                if self.scratch_segs.len() <= old_pool.len() {
                    let active = self.scratch_segs.len();
                    let write_end = old_pool.start + active;
                    self.pool_segments[old_pool.start..write_end]
                        .copy_from_slice(&self.scratch_segs);
                    for dead in &mut self.pool_segments[write_end..old_pool.end] {
                        *dead = WireSegInstance::default();
                    }
                    let now_visible =
                        !quality.viewport_culling || rect_intersects(aabb, expanded_visible_world);
                    let old_vrange = entry.visible_range.clone();
                    match (old_vrange, now_visible) {
                        (Some(vrange), true) if active <= vrange.len() => {
                            let v_write_end = vrange.start + active;
                            self.visible_core_segments[vrange.start..v_write_end]
                                .copy_from_slice(&self.scratch_segs);
                            for dead in &mut self.visible_core_segments[v_write_end..vrange.end] {
                                *dead = WireSegInstance::default();
                            }
                            self.dirty_ranges.push(vrange);
                        }
                        (None, false) => {}
                        _ => {
                            visible_needs_repack = true;
                        }
                    }

                    self.total_active_core_segments =
                        self.total_active_core_segments.saturating_sub(prev_active) + active;
                    let entry_mut = &mut self.entries[idx];
                    entry_mut.from_pos = from_pos;
                    entry_mut.to_pos = to_pos;
                    entry_mut.endpoints_valid = true;
                    entry_mut.reroute_positions =
                        wire.reroutes.iter().map(|r| r.position).collect();
                    entry_mut.aabb = aabb;
                    entry_mut.active_seg_count = active;
                    entry_mut.obb_area_world = obb_area_world;
                    entry_mut.span_indices = self.scratch_spans.clone();
                    entry_mut.selected = wire.selected;
                    entry_mut.hovered = wire.hovered;
                    entry_mut.has_error = wire.has_error;
                    entry_mut.dimmed = wire.dimmed;
                    entry_mut.kind = wire.kind;
                    entry_mut.color = wire.color;
                } else {
                    needs_compaction = true;
                    break;
                }
            }

            if needs_compaction {
                self.rebuild_all(
                    wires,
                    pin_positions,
                    params,
                    WireRebuildTrigger::TopologyChanged,
                );
                self.repack_visible_core_segments(expanded_visible_world, quality);
                self.last_revision = graph_revision;
                self.last_visible_world = Some(expanded_visible_world);
                self.last_cull_pad_world = cull_pad_world;
                self.rebuild_orb_and_stats(wires, visible_world, zoom, style, quality);
                return;
            } else if dirty_wires > 0 {
                self.stats.dirty_wires = dirty_wires;
                self.stats.incremental_updates += 1;
                self.stats.last_trigger = Some(WireRebuildTrigger::None);
            } else {
                self.stats.dirty_wires = 0;
            }
            self.last_revision = graph_revision;
        }

        // Check if viewport movement or dynamic zoom cull-padding changed visible wires.
        let viewport_changed = self
            .last_visible_world
            .is_none_or(|prev| !rects_close(prev, expanded_visible_world));
        if visible_needs_repack {
            self.repack_visible_core_segments(expanded_visible_world, quality);
            self.last_visible_world = Some(expanded_visible_world);
            self.last_cull_pad_world = cull_pad_world;
        } else if viewport_changed {
            self.last_visible_world = Some(expanded_visible_world);
            self.last_cull_pad_world = cull_pad_world;
            if quality.viewport_culling {
                self.scratch_visible_indices.clear();
                for (idx, entry) in self.entries.iter().enumerate() {
                    if entry.endpoints_valid && rect_intersects(entry.aabb, expanded_visible_world)
                    {
                        self.scratch_visible_indices.push(idx);
                    }
                }
                if self.scratch_visible_indices != self.visible_entry_indices {
                    self.repack_visible_from_scratch();
                }
            }
        }

        // Rebuild decoupled Orb wide-quad list ONLY across visible wires (zero core upload!).
        self.rebuild_orb_and_stats(wires, visible_world, zoom, style, quality);
    }

    #[inline]
    fn wire_depth_z(idx: usize, total: usize, selected: bool, has_error: bool) -> f32 {
        // Error wires float highest (0.50..0.54), selected wires next (0.55..0.60),
        // normal wires below (0.62..0.78), all well behind opaque nodes (0.25..0.45)
        // and in front of grid (0.9995) and comment frames (0.80..0.92).
        let frac = if total > 1 {
            idx as f32 / (total - 1) as f32
        } else {
            0.0
        };
        if has_error {
            0.50 + frac * 0.04
        } else if selected {
            0.55 + frac * 0.05
        } else {
            0.62 + frac * 0.16
        }
    }

    fn rebuild_all(
        &mut self,
        wires: &[GraphWireView],
        pin_positions: &HashMap<PinKey, Vec2>,
        params: &WireSyncParams<'_>,
        trigger: WireRebuildTrigger,
    ) {
        let zoom = params.zoom;
        let style = params.style;
        let quality = params.quality;
        let now = params.now;
        self.entries.clear();
        self.index_by_wire.clear();
        self.pool_segments.clear();
        self.total_active_core_segments = 0;
        self.entries.reserve(wires.len());

        let effective_zoom = zoom.max(0.05);
        for (idx, wire) in wires.iter().enumerate() {
            let endpoints = pin_positions
                .get(&wire.from_pin)
                .copied()
                .zip(pin_positions.get(&wire.to_pin).copied())
                .filter(|(a, b)| vec2_is_finite(*a) && vec2_is_finite(*b));

            let Some((from_pos, to_pos)) = endpoints else {
                // 保留失效占位项，确保与 `wires` 索引一一对齐并在端点恢复时可增量激活。
                let start = self.pool_segments.len();
                let slot_cap = 16usize;
                for _ in 0..slot_cap {
                    self.pool_segments.push(WireSegInstance::default());
                }
                let end = self.pool_segments.len();
                let entry_idx = self.entries.len();
                self.index_by_wire.insert(wire.key, entry_idx);
                self.entries.push(CachedWireEntry {
                    key: wire.key,
                    source_wire_idx: idx,
                    from_node: wire.from_node,
                    to_node: wire.to_node,
                    from_pos: Vec2::ZERO,
                    to_pos: Vec2::ZERO,
                    endpoints_valid: false,
                    reroute_positions: Vec::new(),
                    aabb: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                    pool_range: start..end,
                    active_seg_count: 0,
                    obb_area_world: 0.0,
                    visible_range: None,
                    span_indices: Vec::new(),
                    selected: wire.selected,
                    hovered: wire.hovered,
                    has_error: wire.has_error,
                    dimmed: wire.dimmed,
                    kind: wire.kind,
                    color: wire.color,
                    pulse_u: wire.pulse_u,
                });
                continue;
            };
            let depth_z = Self::wire_depth_z(idx, wires.len(), wire.selected, wire.has_error);
            let (aabb, obb_area_world) = tessellate_wire_chain(
                wire,
                from_pos,
                to_pos,
                style,
                quality,
                effective_zoom,
                depth_z,
                &mut self.scratch_segs,
                &mut self.scratch_spans,
            );
            let active = self.scratch_segs.len();
            self.total_active_core_segments += active;
            let start = self.pool_segments.len();
            self.pool_segments.extend_from_slice(&self.scratch_segs);
            // Reserve modest per-wire slot headroom in the CPU pool so dragging a node whose
            // wire bends from straight to curved stays 100% incremental (`k / N`).
            let slot_cap = (active + 8).max(16);
            let pad_count = slot_cap.saturating_sub(active);
            for _ in 0..pad_count {
                self.pool_segments.push(WireSegInstance::default());
            }
            let end = self.pool_segments.len();

            let entry_idx = self.entries.len();
            self.index_by_wire.insert(wire.key, entry_idx);
            self.entries.push(CachedWireEntry {
                key: wire.key,
                source_wire_idx: idx,
                from_node: wire.from_node,
                to_node: wire.to_node,
                from_pos,
                to_pos,
                endpoints_valid: true,
                reroute_positions: wire.reroutes.iter().map(|r| r.position).collect(),
                aabb,
                pool_range: start..end,
                active_seg_count: active,
                obb_area_world,
                visible_range: None,
                span_indices: self.scratch_spans.clone(),
                selected: wire.selected,
                hovered: wire.hovered,
                has_error: wire.has_error,
                dimmed: wire.dimmed,
                kind: wire.kind,
                color: wire.color,
                pulse_u: wire.pulse_u,
            });
        }

        self.tessellated_zoom = effective_zoom;
        self.last_quality = Some(*quality);
        self.last_tension = style.curve_tension;
        self.last_base_half_width = style.base_half_width_px;
        self.last_zoom_rebuild = Some(now);
        self.pending_zoom_rebuild = false;
        self.stats.full_rebuilds += 1;
        self.stats.dirty_wires = self.entries.len();
        self.stats.last_trigger = Some(trigger);
    }

    fn repack_visible_core_segments(
        &mut self,
        expanded_visible_world: Rect,
        quality: &WireQualityConfig,
    ) {
        self.scratch_visible_indices.clear();
        if quality.viewport_culling {
            for (idx, entry) in self.entries.iter().enumerate() {
                if entry.endpoints_valid && rect_intersects(entry.aabb, expanded_visible_world) {
                    self.scratch_visible_indices.push(idx);
                }
            }
        } else {
            for (idx, entry) in self.entries.iter().enumerate() {
                if entry.endpoints_valid {
                    self.scratch_visible_indices.push(idx);
                }
            }
        }
        self.repack_visible_from_scratch();
    }

    fn repack_visible_from_scratch(&mut self) {
        // Clear previous visible_range markers in O(prev_visible).
        for &old_idx in &self.visible_entry_indices {
            if let Some(e) = self.entries.get_mut(old_idx) {
                e.visible_range = None;
            }
        }
        std::mem::swap(
            &mut self.visible_entry_indices,
            &mut self.scratch_visible_indices,
        );
        self.visible_core_segments.clear();

        // Keep modest per-wire headroom when <= 512 visible wires so dragging a node stays
        // 100% in-place incremental (`dirty_ranges`); pack tightly on macro zoom-out (> 512)
        // so the GPU never processes dead padding slots.
        let headroom = if self.visible_entry_indices.len() <= 512 {
            4usize
        } else {
            0usize
        };

        let est_segs: usize = self
            .visible_entry_indices
            .iter()
            .map(|&idx| self.entries[idx].active_seg_count + headroom)
            .sum();
        self.visible_core_segments.reserve(est_segs);

        for &idx in &self.visible_entry_indices {
            let entry = &mut self.entries[idx];
            let active = entry.active_seg_count;
            let p_start = entry.pool_range.start;
            let v_start = self.visible_core_segments.len();
            self.visible_core_segments
                .extend_from_slice(&self.pool_segments[p_start..p_start + active]);
            for _ in 0..headroom {
                self.visible_core_segments.push(WireSegInstance::default());
            }
            let v_end = self.visible_core_segments.len();
            entry.visible_range = Some(v_start..v_end);
        }

        self.dirty_ranges.clear();
        self.dirty_mode_full = true;
    }

    fn rebuild_orb_and_stats(
        &mut self,
        wires: &[GraphWireView],
        visible_world: Rect,
        zoom: f32,
        style: &WireStyleTokens,
        quality: &WireQualityConfig,
    ) {
        self.orb_segments.clear();
        let mut active_visible_segments = 0usize;
        let mut total_obb_area_world = 0.0_f32;
        let unculled_core_segments = self.total_active_core_segments;
        debug_assert_eq!(
            unculled_core_segments,
            self.entries.iter().map(|e| e.active_seg_count).sum::<usize>()
        );

        let tail_len = style.orb_tail_length.clamp(0.02, 0.85);
        let glow_strength = style.orb_glow_intensity.clamp(0.0, 2.5);
        let effective_zoom = zoom.max(0.05);
        let head_halo_px = style.orb_radius_px.max(1.0) * 3.5;

        for &idx in &self.visible_entry_indices {
            let entry = &mut self.entries[idx];
            active_visible_segments += entry.active_seg_count;
            total_obb_area_world += entry.obb_area_world;

            // Read latest pulse_u directly from `wires` (supports revision-skipped frames!).
            let pulse_u = wires
                .get(entry.source_wire_idx)
                .filter(|w| w.key == entry.key)
                .map(|w| w.pulse_u)
                .unwrap_or(entry.pulse_u);
            entry.pulse_u = pulse_u;

            if style.orb_enabled && glow_strength > 0.005 && let Some(pu) = pulse_u {
                let p_start = entry.pool_range.start;
                let segs = &self.pool_segments[p_start..p_start + entry.active_seg_count];
                let wire_len_world = segs
                    .first()
                    .map(|s| s.taper_and_alpha[0])
                    .unwrap_or(1.0)
                    .max(1.0);
                let head_u = (head_halo_px / (wire_len_world * effective_zoom)).clamp(0.02, 0.5);
                let lo_raw = pu - tail_len;
                let hi_raw = pu + head_u;
                for seg in segs {
                    let s0 = seg.u_range[0];
                    let s1 = seg.u_range[1];
                    let overlaps_orb = !quality.orb_layer_split
                        || (s1 >= lo_raw && s0 <= hi_raw)
                        || (lo_raw < 0.0 && s1 >= lo_raw + 1.0)
                        || (hi_raw > 1.0 && s0 <= hi_raw - 1.0);
                    if overlaps_orb {
                        let mut orb_seg = *seg;
                        orb_seg.pulse_params = [pu, glow_strength];
                        orb_seg.flags |= WIRE_FLAG_ORB_LAYER;
                        // Slightly closer depth so orb glows cleanly above wire core.
                        orb_seg.width_z[1] = (orb_seg.width_z[1] - 0.002).max(0.49);
                        self.orb_segments.push(orb_seg);
                    }
                }
            }
        }

        let visible_wires = self.visible_entry_indices.len();
        let total_wires = self.entries.len();
        let vp_area = (visible_world.size().x.abs() * visible_world.size().y.abs()).max(1.0);
        self.stats.total_wires = total_wires;
        self.stats.visible_wires = visible_wires;
        self.stats.culled_wires = total_wires.saturating_sub(visible_wires);
        self.stats.core_segments = active_visible_segments;
        self.stats.unculled_core_segments = unculled_core_segments;
        self.stats.orb_segments = self.orb_segments.len();
        self.stats.estimated_overdraw = total_obb_area_world / vp_area;
    }

    /// Returns compact visible core segments slice for GPU submission.
    #[inline]
    pub fn core_segments(&self) -> &[WireSegInstance] {
        &self.visible_core_segments
    }

    /// Returns decoupled orb wide-quad segments slice (typically 2–4 segments per animated wire).
    #[inline]
    pub fn orb_segments(&self) -> &[WireSegInstance] {
        &self.orb_segments
    }

    /// Returns incremental dirty ranges if only a subset of wires changed; `None` means full upload.
    #[inline]
    pub fn dirty_core_ranges(&self) -> Option<&[Range<usize>]> {
        if self.dirty_mode_full {
            None
        } else {
            Some(&self.dirty_ranges)
        }
    }

    /// Returns the list of wires connected to any node in `moved_nodes`.
    pub fn wires_connected_to(&self, moved_nodes: &HashSet<NodeKey>) -> Vec<WireKey> {
        self.entries
            .iter()
            .filter(|e| moved_nodes.contains(&e.from_node) || moved_nodes.contains(&e.to_node))
            .map(|e| e.key)
            .collect()
    }

    /// 零拷贝返回指定连线当前活跃的细分折线段切片（供精确折线框选复用）。
    pub fn wire_active_segments(&self, wire: WireKey) -> Option<&[WireSegInstance]> {
        let &entry_idx = self.index_by_wire.get(&wire)?;
        let entry = self.entries.get(entry_idx)?;
        if !entry.endpoints_valid || entry.active_seg_count == 0 {
            return None;
        }
        let start = entry.pool_range.start;
        Some(&self.pool_segments[start..start + entry.active_seg_count])
    }

    /// 精确 `[A, B]` 折线命中测试：以几何距离为主，仅当距离差在视觉容差内时按 `error > selected > normal` 破平局。
    pub fn hit_test(&self, world_pos: Vec2, hit_radius_world: f32) -> Option<WireHit> {
        if !vec2_is_finite(world_pos) || !hit_radius_world.is_finite() || hit_radius_world < 0.0 {
            return None;
        }
        let r = hit_radius_world;
        let r_sq = r * r;
        // 破平局容差：仅当两条线距离几乎一致时才允许 error/selected 优先，杜绝远处选中线抢占近处普通线。
        let tie_eps = (r * 0.15).min(1.5).max(1.0e-3);
        let query = Point2::new(world_pos.x, world_pos.y);

        let mut best: Option<(WireHit, u8)> = None;
        for entry in &self.entries {
            if !entry.endpoints_valid || entry.active_seg_count == 0 {
                continue;
            }
            let expanded = Rect::from_min_max(
                entry.aabb.min - Vec2::splat(r),
                entry.aabb.max + Vec2::splat(r),
            );
            if !rect_contains(expanded, world_pos) {
                continue;
            }
            let priority = if entry.has_error {
                2
            } else if entry.selected {
                1
            } else {
                0
            };
            let p_start = entry.pool_range.start;
            let segs = &self.pool_segments[p_start..p_start + entry.active_seg_count];
            for (local_idx, seg) in segs.iter().enumerate() {
                if seg.taper_and_alpha[1] <= 0.0 {
                    continue;
                }
                let a = Point2::new(seg.a_pos[0], seg.a_pos[1]);
                let b = Point2::new(seg.b_pos[0], seg.b_pos[1]);
                let (dist_sq, t) = point_to_segment_distance_sq(query, a, b);
                if !dist_sq.is_finite() || dist_sq > r_sq {
                    continue;
                }
                let dist = dist_sq.sqrt();
                let proj = a + (b - a) * t;
                let arc_u = seg.u_range[0] + (seg.u_range[1] - seg.u_range[0]) * t;
                let span_index = entry.span_indices.get(local_idx).copied().unwrap_or(0);
                let candidate = WireHit {
                    wire: entry.key,
                    span_index,
                    world_pos: Vec2::new(proj.x, proj.y),
                    arc_u,
                    distance_world: dist,
                };
                let replace = match best {
                    None => true,
                    Some((prev, prev_prio)) => {
                        let diff = prev.distance_world - dist;
                        if diff.abs() <= tie_eps {
                            priority > prev_prio
                                || (priority == prev_prio && dist < prev.distance_world)
                        } else {
                            dist < prev.distance_world
                        }
                    }
                };
                if replace {
                    best = Some((candidate, priority));
                }
            }
        }
        best.map(|(hit, _)| hit)
    }

    /// Extracts the tessellated world-space polyline vertices of a cached wire.
    pub fn wire_polyline_world(&self, wire: WireKey) -> Option<Vec<Vec2>> {
        let &entry_idx = self.index_by_wire.get(&wire)?;
        let entry = self.entries.get(entry_idx)?;
        if entry.active_seg_count == 0 {
            return None;
        }
        let p_start = entry.pool_range.start;
        let segs = &self.pool_segments[p_start..p_start + entry.active_seg_count];
        let mut pts = Vec::with_capacity(segs.len() + 1);
        pts.push(Vec2::new(segs[0].a_pos[0], segs[0].a_pos[1]));
        for seg in segs {
            pts.push(Vec2::new(seg.b_pos[0], seg.b_pos[1]));
        }
        Some(pts)
    }

    #[inline]
    pub fn stats(&self) -> WireCacheStats {
        self.stats
    }
}

/// Duration (seconds) of the wire retraction animation after disconnection.
pub const RETRACT_WIRE_DURATION_SECS: f32 = 0.5;
/// Tail fade-out duration (seconds) at the end of a wire retraction animation.
pub const RETRACT_WIRE_FADE_SECS: f32 = 0.2;
/// Maximum number of simultaneous retracting wire animations kept alive.
pub const MAX_RETRACTING_WIRES: usize = 16;

/// Screen-space double-click endpoint deletion radius in pixels (scaled by camera zoom).
///
/// Mirrors Blueprint's endpoint hit zone: `38.5 * zoom` for data wires, `43.0 * zoom` for exec wires.
#[inline]
pub fn endpoint_delete_radius_px(is_exec: bool, zoom: f32) -> f32 {
    let base = if is_exec { 43.0 } else { 38.5 };
    base * zoom.max(0.05)
}

/// Trims `progress ∈ [0, 1]` of a polyline's cumulative arc length from either the start
/// (`from_start == true`) or the end (`from_start == false`).
pub fn trim_polyline_by_fraction(points: &[Vec2], progress: f32, from_start: bool) -> Vec<Vec2> {
    if points.len() < 2 {
        return Vec::new();
    }
    let p = progress.clamp(0.0, 1.0);
    if p <= 1.0e-5 {
        return points.to_vec();
    }
    if p >= 1.0 - 1.0e-5 {
        return Vec::new();
    }

    let mut cum_len = Vec::with_capacity(points.len());
    cum_len.push(0.0_f32);
    let mut total_len = 0.0_f32;
    for w in points.windows(2) {
        total_len += (w[1] - w[0]).length();
        cum_len.push(total_len);
    }
    if total_len <= 1.0e-5 {
        return Vec::new();
    }

    if from_start {
        let cut_dist = total_len * p;
        let mut out = Vec::with_capacity(points.len());
        for i in 0..(points.len() - 1) {
            let d0 = cum_len[i];
            let d1 = cum_len[i + 1];
            if d1 < cut_dist {
                continue;
            }
            if out.is_empty() {
                let seg_len = (d1 - d0).max(1.0e-6);
                let t = ((cut_dist - d0) / seg_len).clamp(0.0, 1.0);
                out.push(points[i] + (points[i + 1] - points[i]) * t);
            }
            out.push(points[i + 1]);
        }
        out
    } else {
        let keep_dist = total_len * (1.0 - p);
        let mut out = Vec::with_capacity(points.len());
        out.push(points[0]);
        for i in 0..(points.len() - 1) {
            let d0 = cum_len[i];
            let d1 = cum_len[i + 1];
            if d1 <= keep_dist {
                out.push(points[i + 1]);
            } else {
                let seg_len = (d1 - d0).max(1.0e-6);
                let t = ((keep_dist - d0) / seg_len).clamp(0.0, 1.0);
                out.push(points[i] + (points[i + 1] - points[i]) * t);
                break;
            }
        }
        out
    }
}

/// Visual retraction animation state for a freshly disconnected wire.
#[derive(Clone, Debug, PartialEq)]
pub struct RetractingWire {
    pub points_world: Vec<Vec2>,
    pub color: Color32,
    pub is_exec: bool,
    pub retract_from_start: bool,
    pub elapsed: f32,
    pub duration: f32,
}

impl RetractingWire {
    pub fn new(
        points_world: Vec<Vec2>,
        color: Color32,
        is_exec: bool,
        retract_from_start: bool,
    ) -> Self {
        Self {
            points_world,
            color,
            is_exec,
            retract_from_start,
            elapsed: 0.0,
            duration: RETRACT_WIRE_DURATION_SECS,
        }
    }

    /// Advances the animation by `dt` seconds and returns `true` once completed.
    #[inline]
    pub fn advance(&mut self, dt: f32) -> bool {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        self.elapsed >= self.duration
    }

    /// Normalized progress `∈ [0, 1]` with cubic ease-out feel.
    #[inline]
    pub fn progress(&self) -> f32 {
        if self.duration <= 1.0e-5 {
            return 1.0;
        }
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        // Smooth ease-out curve for crisp wire snap-back.
        1.0 - (1.0 - t).powi(2)
    }

    /// Opacity `∈ [0, 1]`, fading smoothly over the final [`RETRACT_WIRE_FADE_SECS`].
    #[inline]
    pub fn opacity(&self) -> f32 {
        let remaining = (self.duration - self.elapsed).max(0.0);
        let fade = RETRACT_WIRE_FADE_SECS.min(self.duration).max(1.0e-5);
        (remaining / fade).clamp(0.0, 1.0)
    }

    /// Returns the currently remaining trimmed world-space polyline.
    pub fn trimmed_points_world(&self) -> Vec<Vec2> {
        trim_polyline_by_fraction(&self.points_world, self.progress(), self.retract_from_start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RerouteAnchor, RerouteKey};

    fn make_wire(id: u64, from_n: u64, to_n: u64, pulse: Option<f32>) -> GraphWireView {
        GraphWireView {
            key: WireKey(id),
            from_pin: PinKey(id * 2),
            to_pin: PinKey(id * 2 + 1),
            from_node: NodeKey(from_n),
            to_node: NodeKey(to_n),
            kind: WireKind::Data,
            color: Color32::from_rgb(90, 180, 255),
            selected: false,
            hovered: false,
            has_error: false,
            dimmed: false,
            pulse_u: pulse,
            reroutes: Vec::new(),
        }
    }

    #[test]
    fn incremental_dirty_upload_only_touches_moved_wires() {
        let mut cache = WireGeometryCache::new();
        let style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(-500.0, -500.0), Vec2::new(2000.0, 2000.0));

        let mut wires = Vec::new();
        let mut pins = HashMap::new();
        for i in 0..20u64 {
            wires.push(make_wire(i, i, i + 100, if i == 0 { Some(0.5) } else { None }));
            pins.insert(PinKey(i * 2), Vec2::new(0.0, i as f32 * 40.0));
            pins.insert(PinKey(i * 2 + 1), Vec2::new(260.0, i as f32 * 40.0 + 30.0));
        }

        let t0 = Instant::now();
        let params = WireSyncParams {
            visible_world: visible,
            zoom: 1.0,
            style: &style,
            quality: &quality,
            pointer_up_now: false,
            now: t0,
        };
        cache.sync(&wires, &pins, &params);
        assert!(cache.dirty_core_ranges().is_none(), "initial sync is full upload");
        assert_eq!(cache.stats().total_wires, 20);
        // Orb layer split submits only a small fraction of segments for the 1 animated wire.
        assert!(
            cache.orb_segments().len() <= 8,
            "orb layer should submit only overlapping segments, got {}",
            cache.orb_segments().len()
        );

        // Toggle state on 1 wire (zero geometry rebuild, 1/20 dirty range).
        wires[3].selected = true;
        cache.sync(&wires, &pins, &params);
        let dirty = cache.dirty_core_ranges().expect("should be incremental");
        assert_eq!(dirty.len(), 1);
        assert_eq!(cache.stats().dirty_wires, 1);
    }

    #[test]
    fn reroute_chain_hit_test_and_viewport_culling() {
        let mut cache = WireGeometryCache::new();
        let style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();

        let mut w = make_wire(1, 1, 2, Some(0.5));
        w.reroutes.push(RerouteAnchor {
            key: RerouteKey(99),
            position: Vec2::new(150.0, 120.0),
        });
        let mut pins = HashMap::new();
        pins.insert(PinKey(2), Vec2::new(0.0, 0.0));
        pins.insert(PinKey(3), Vec2::new(300.0, 0.0));

        let visible = Rect::from_min_max(Vec2::new(-50.0, -50.0), Vec2::new(400.0, 200.0));
        cache.sync(
            &[w.clone()],
            &pins,
            &WireSyncParams {
                visible_world: visible,
                zoom: 1.0,
                style: &style,
                quality: &quality,
                pointer_up_now: false,
                now: Instant::now(),
            },
        );

        let hit = cache
            .hit_test(Vec2::new(150.0, 120.0), 12.0)
            .expect("must hit reroute anchor along polyline");
        assert_eq!(hit.wire, WireKey(1));
        assert!(hit.distance_world < 2.0);

        // Far-off viewport culls the wire.
        let offscreen = Rect::from_min_max(Vec2::new(5000.0, 5000.0), Vec2::new(6000.0, 6000.0));
        cache.sync(
            &[w],
            &pins,
            &WireSyncParams {
                visible_world: offscreen,
                zoom: 1.0,
                style: &style,
                quality: &quality,
                pointer_up_now: false,
                now: Instant::now(),
            },
        );
        assert_eq!(cache.stats().culled_wires, 1);
        assert_eq!(cache.stats().visible_wires, 0);
        assert_eq!(
            cache.core_segments().len(),
            0,
            "culled off-screen wires must be excluded from GPU core_segments"
        );
    }

    #[test]
    fn pulse_animation_does_not_dirty_core_segments() {
        let mut cache = WireGeometryCache::new();
        let style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(-50.0, -50.0), Vec2::new(600.0, 400.0));
        let mut wires = vec![make_wire(1, 1, 2, Some(0.25)), make_wire(2, 3, 4, None)];
        let mut pins = HashMap::new();
        pins.insert(PinKey(2), Vec2::new(0.0, 0.0));
        pins.insert(PinKey(3), Vec2::new(260.0, 40.0));
        pins.insert(PinKey(4), Vec2::new(0.0, 120.0));
        pins.insert(PinKey(5), Vec2::new(260.0, 160.0));

        let params = WireSyncParams {
            visible_world: visible,
            zoom: 1.0,
            style: &style,
            quality: &quality,
            pointer_up_now: false,
            now: Instant::now(),
        };
        cache.sync_with_revision(1, &wires, &pins, &params);
        assert!(cache.dirty_core_ranges().is_none());
        assert!(!cache.orb_segments().is_empty());

        // Advance pulse_u without changing revision -> zero core dirty ranges, fresh orb_segments!
        wires[0].pulse_u = Some(0.75);
        cache.sync_with_revision(1, &wires, &pins, &params);
        let dirty = cache.dirty_core_ranges().expect("pulse must not trigger full upload");
        assert!(dirty.is_empty(), "pulse update must not dirty core_segments");
        assert_eq!(cache.stats().dirty_wires, 0);
        assert!(
            cache
                .orb_segments()
                .iter()
                .all(|s| (s.pulse_params[0] - 0.75).abs() < 1.0e-5),
            "orb_segments must carry updated pulse_u"
        );
    }

    #[test]
    fn endpoint_delete_radius_scales_with_zoom_and_kind() {
        assert!((endpoint_delete_radius_px(false, 1.0) - 38.5).abs() < 1.0e-4);
        assert!((endpoint_delete_radius_px(true, 1.0) - 43.0).abs() < 1.0e-4);
        assert!((endpoint_delete_radius_px(false, 2.0) - 77.0).abs() < 1.0e-4);
        assert!((endpoint_delete_radius_px(true, 0.5) - 21.5).abs() < 1.0e-4);
    }

    #[test]
    fn trim_polyline_and_retracting_wire_behave_as_expected() {
        let pts = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(50.0, 0.0),
            Vec2::new(100.0, 0.0),
        ];

        let from_start = trim_polyline_by_fraction(&pts, 0.25, true);
        assert_eq!(from_start.len(), 3);
        assert!((from_start[0].x - 25.0).abs() < 1.0e-3);
        assert!((from_start[2].x - 100.0).abs() < 1.0e-3);

        let from_end = trim_polyline_by_fraction(&pts, 0.25, false);
        assert_eq!(from_end.len(), 3);
        assert!((from_end[0].x - 0.0).abs() < 1.0e-3);
        assert!((from_end[2].x - 75.0).abs() < 1.0e-3);

        assert!(trim_polyline_by_fraction(&pts, 1.0, true).is_empty());

        let mut rw = RetractingWire::new(pts.clone(), Color32::white(), false, true);
        assert!((rw.opacity() - 1.0).abs() < 1.0e-4);
        assert!(!rw.advance(0.25));
        assert!(rw.progress() > 0.5);
        assert!((rw.opacity() - 1.0).abs() < 1.0e-4);
        let mid_pts = rw.trimmed_points_world();
        assert!(mid_pts.len() >= 2 && mid_pts[0].x > 50.0);

        // Advance into the final fade window (0.4s elapsed -> 0.1s remaining of 0.2s fade).
        assert!(!rw.advance(0.15));
        assert!((rw.opacity() - 0.5).abs() < 1.0e-3);
        assert!(rw.advance(0.15));
        assert!((rw.opacity() - 0.0).abs() < 1.0e-4);
    }

    #[test]
    fn wire_polyline_world_returns_tessellated_vertices() {
        let mut cache = WireGeometryCache::new();
        let style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(-50.0, -50.0), Vec2::new(600.0, 400.0));
        let wires = vec![make_wire(7, 1, 2, None)];
        let mut pins = HashMap::new();
        pins.insert(PinKey(14), Vec2::new(10.0, 20.0));
        pins.insert(PinKey(15), Vec2::new(260.0, 80.0));
        let params = WireSyncParams {
            visible_world: visible,
            zoom: 1.0,
            style: &style,
            quality: &quality,
            pointer_up_now: false,
            now: Instant::now(),
        };
        cache.sync(&wires, &pins, &params);
        let poly = cache
            .wire_polyline_world(WireKey(7))
            .expect("must extract world polyline");
        assert!(poly.len() >= 3);
        assert!((poly.first().unwrap().x - 10.0).abs() < 1.0e-3);
        assert!((poly.last().unwrap().x - 260.0).abs() < 1.0e-3);
        assert!(cache.wire_polyline_world(WireKey(999)).is_none());
    }

    #[test]
    fn hit_test_prioritizes_closer_wire_over_distant_error_wire() {
        let mut cache = WireGeometryCache::new();
        let style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();
        let visible = Rect::from_min_max(Vec2::new(-50.0, -50.0), Vec2::new(400.0, 200.0));

        // Wire 1: 普通线在 y=50；Wire 2: 错误线在 y=61（两者都在半径 12 范围内）
        let w_normal = make_wire(1, 1, 2, None);
        let mut w_error = make_wire(2, 3, 4, None);
        w_error.has_error = true;
        let wires = vec![w_normal, w_error];

        let mut pins = HashMap::new();
        pins.insert(PinKey(2), Vec2::new(0.0, 50.0));
        pins.insert(PinKey(3), Vec2::new(200.0, 50.0));
        pins.insert(PinKey(4), Vec2::new(0.0, 61.0));
        pins.insert(PinKey(5), Vec2::new(200.0, 61.0));

        let params = WireSyncParams {
            visible_world: visible,
            zoom: 1.0,
            style: &style,
            quality: &quality,
            pointer_up_now: false,
            now: Instant::now(),
        };
        cache.sync(&wires, &pins, &params);

        // 光标贴近普通线 (100, 50.2)，距离错误线 10.8 -> 必须命中普通线！
        let hit_near_normal = cache
            .hit_test(Vec2::new(100.0, 50.2), 12.0)
            .expect("must hit normal wire");
        assert_eq!(
            hit_near_normal.wire,
            WireKey(1),
            "远处错误线不得抢占近处普通线命中"
        );

        // 光标在两条重合/等距线中间（距离差 <= tie_eps）-> 错误线破平局优先
        let hit_tie = cache
            .hit_test(Vec2::new(100.0, 55.5), 12.0)
            .expect("must hit error wire on tie");
        assert_eq!(hit_tie.wire, WireKey(2));
    }

    #[test]
    fn incremental_sync_matches_fresh_full_rebuild_across_edits() {
        let mut inc = WireGeometryCache::new();
        let mut style = WireStyleTokens::dark();
        let quality = WireQualityConfig::high();
        let t0 = Instant::now();

        let mut wires: Vec<GraphWireView> = (0..6u64)
            .map(|i| {
                let mut w = make_wire(i + 1, i + 1, i + 100, None);
                if i == 1 {
                    w.has_error = true;
                }
                w
            })
            .collect();
        let mut pins = HashMap::new();
        for i in 0..6u64 {
            pins.insert(PinKey((i + 1) * 2), Vec2::new(0.0, i as f32 * 60.0));
            pins.insert(
                PinKey((i + 1) * 2 + 1),
                Vec2::new(240.0, i as f32 * 60.0 + 20.0),
            );
        }

        let assert_equiv = |inc: &WireGeometryCache,
                            wires: &[GraphWireView],
                            pins: &HashMap<PinKey, Vec2>,
                            visible: Rect,
                            zoom: f32,
                            style: &WireStyleTokens| {
            let mut fresh = WireGeometryCache::new();
            let p = WireSyncParams {
                visible_world: visible,
                zoom,
                style,
                quality: &quality,
                pointer_up_now: false,
                now: t0,
            };
            fresh.sync(wires, pins, &p);

            for w in wires {
                let inc_segs = inc.wire_active_segments(w.key);
                let fresh_segs = fresh.wire_active_segments(w.key);
                assert_eq!(
                    inc_segs.map(|s| s.len()),
                    fresh_segs.map(|s| s.len()),
                    "wire {:?} 活跃段数必须与全量重建一致",
                    w.key
                );
                if let (Some(a), Some(b)) = (inc_segs, fresh_segs) {
                    assert_eq!(a[0].color_rgba8, b[0].color_rgba8);
                    assert_eq!(a[0].glow_color_rgba8, b[0].glow_color_rgba8);
                    assert_eq!(a[0].flags, b[0].flags);
                    assert!((a[0].a_pos[0] - b[0].a_pos[0]).abs() < 1.0e-3);
                    assert!((a.last().unwrap().b_pos[1] - b.last().unwrap().b_pos[1]).abs() < 1.0e-3);
                }
            }
            assert_eq!(
                inc.stats().visible_wires,
                fresh.stats().visible_wires,
                "可见连线计数必须与全量重建一致"
            );
        };

        let visible = Rect::from_min_max(Vec2::new(-40.0, -40.0), Vec2::new(300.0, 260.0));
        let mut rev = 1u64;
        let run_step = |inc: &mut WireGeometryCache,
                        rev: u64,
                        wires: &[GraphWireView],
                        pins: &HashMap<PinKey, Vec2>,
                        vis: Rect,
                        zoom: f32,
                        style: &WireStyleTokens| {
            let p = WireSyncParams {
                visible_world: vis,
                zoom,
                style,
                quality: &quality,
                pointer_up_now: false,
                now: t0,
            };
            inc.sync_with_revision(rev, wires, pins, &p);
        };

        // Step 1: 初始全量同步
        run_step(&mut inc, rev, &wires, &pins, visible, 1.0, &style);
        assert_equiv(&inc, &wires, &pins, visible, 1.0, &style);

        // Step 2: 移动端点 + 插入 Reroute
        rev += 1;
        pins.insert(PinKey(3), Vec2::new(260.0, 95.0));
        wires[0].reroutes.push(crate::model::RerouteAnchor {
            key: crate::model::RerouteKey(1),
            position: Vec2::new(130.0, 120.0),
        });
        run_step(&mut inc, rev, &wires, &pins, visible, 1.0, &style);
        assert_equiv(&inc, &wires, &pins, visible, 1.0, &style);

        // Step 3: 某条线端点消失 -> 必须撤销幽灵几何且不再被命中
        rev += 1;
        let removed_pin = pins.remove(&PinKey(6)).unwrap();
        run_step(&mut inc, rev, &wires, &pins, visible, 1.0, &style);
        assert!(
            inc.wire_active_segments(WireKey(3)).is_none(),
            "缺失端点的连线不得残留幽灵段"
        );
        assert_equiv(&inc, &wires, &pins, visible, 1.0, &style);

        // Step 4: 端点恢复 + 仅改 error_color 样式 -> 必须重新激活并同步新错误色
        rev += 1;
        pins.insert(PinKey(6), removed_pin);
        style.error_color = [255, 20, 140, 255];
        run_step(&mut inc, rev, &wires, &pins, visible, 1.0, &style);
        assert!(inc.wire_active_segments(WireKey(3)).is_some());
        assert_equiv(&inc, &wires, &pins, visible, 1.0, &style);

        // Step 5: 缩小视图（zoom=0.88，防抖期内不重细分）+ 视口移动，验证动态 zoom 裁剪可见集一致；
        // 随后 pointer_up_now=true 结束防抖，验证重细分后的活跃段数也与全量新建完全等价。
        let shifted = Rect::from_min_max(Vec2::new(10.0, 45.0), Vec2::new(320.0, 320.0));
        run_step(&mut inc, rev, &wires, &pins, shifted, 0.88, &style);
        {
            let mut fresh_debounce = WireGeometryCache::new();
            let p_init = WireSyncParams {
                visible_world: shifted,
                zoom: 1.0,
                style: &style,
                quality: &quality,
                pointer_up_now: false,
                now: t0,
            };
            fresh_debounce.sync(&wires, &pins, &p_init);
            let p_zoom = WireSyncParams {
                visible_world: shifted,
                zoom: 0.88,
                style: &style,
                quality: &quality,
                pointer_up_now: false,
                now: t0,
            };
            fresh_debounce.sync(&wires, &pins, &p_zoom);
            assert_eq!(
                inc.stats().visible_wires,
                fresh_debounce.stats().visible_wires,
                "防抖期间动态 zoom 裁剪后的可见连线数必须一致"
            );
        }
        let p_up = WireSyncParams {
            visible_world: shifted,
            zoom: 0.88,
            style: &style,
            quality: &quality,
            pointer_up_now: true,
            now: t0,
        };
        inc.sync_with_revision(rev, &wires, &pins, &p_up);
        assert_equiv(&inc, &wires, &pins, shifted, 0.88, &style);
    }
}
