//! UI 网格编译、字形索引展开、渲染计划统计与缓冲增量写入工具。

use super::*;

mod early_z;
mod upload_helpers;
#[cfg(test)]
mod live_region_tests;

use early_z::assign_early_z_depths_and_bucket;
pub(super) use upload_helpers::{
    UiRenderPlanStats, atlas_region_bytes, buffer_capacity, ui_render_stats, write_buffer_delta,
    write_buffer_staged,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CompiledEffectStep {
    /// Ordinary painter-order geometry/glyph draws (`indices[start..end]`).
    Draw { start: u32, end: u32 },
    /// Begin local offscreen layer capture (`filter_layers[layer_index]`).
    BeginFilter { layer_index: usize },
    /// End local offscreen layer capture, blur pyramid, and composite back.
    EndFilter { layer_index: usize },
    /// Capture backdrop sub-rect (`backdrop_requests[request_index]`) into Dual Kawase pyramid.
    CaptureBackdrop { request_index: usize },
    /// Draw backdrop-sampling quad(s) (`indices[start..end]`) using the active backdrop pyramid.
    BackdropDraw { start: u32, end: u32 },
    /// Draw instanced SDF `Surface` slice (`surface_instances[start..end]`) in exact painter order.
    Surface { start: u32, end: u32 },
    /// Draw sparse Class-C `BorderBeam` slice (`border_beam_instances[start..end]`) in exact painter order.
    BorderBeam { start: u32, end: u32 },
    /// Draw instanced 32B `GlyphInstanceCompact` slice (`glyph_instances[start..end]`) in exact painter order.
    Glyph { start: u32, end: u32 },
}

/// A coalesced contiguous run of `effect_steps` sharing the same render target
/// with no `CaptureBackdrop` / `BeginFilter` / `EndFilter` barrier between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EffectSegment {
    pub(super) step_range: Range<usize>,
    pub(super) is_filter: bool,
    /// Slice inside `opaque_indices` containing ONLY opaque inscribed quads belonging
    /// to this `main_rt` segment (empty for filter segments or segments with no opaque quads).
    pub(super) opaque_range: Range<u32>,
}

/// Per-frame Early-Z two-pass bucketing statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EarlyZStats {
    pub total_orders: u32,
    pub opaque_quad_count: u32,
    pub transparent_index_count: u32,
    pub surface_count: u32,
    pub border_beam_count: u32,
    pub fully_clipped_opaque_quads: u32,
    /// True when the GPU frame actually executes the 2-pass `Depth24Plus` Early-Z pipeline
    /// (false when segmented effects, retained-layer blit, or grid take over).
    pub gpu_early_z_active: bool,
}

/// Maps a monotonic pre-order traversal index `order` (`0..total_orders`) to WebGPU NDC depth
/// in `(0.0, 1.0)` where smaller `z` is closer to the camera (`order_a < order_b => z_b < z_a`).
#[inline]
pub fn order_to_depth(order: u32, total_orders: u32) -> f32 {
    let denom = (total_orders.max(order.saturating_add(1)).max(1) as f64) + 2.0;
    (1.0 - ((order as f64 + 1.0) / denom)) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CompiledPainterStep {
    /// Ordinary triangle index slice `indices[start..end]`.
    Geometry { start: u32, end: u32 },
    /// Contiguous instanced `Surface` slice `surface_instances[start..end]`.
    Surface { start: u32, end: u32 },
    /// Contiguous sparse Class-C `BorderBeam` overlay slice `border_beam_instances[start..end]`.
    BorderBeam { start: u32, end: u32 },
    /// Contiguous instanced 32B `GlyphInstanceCompact` slice `glyph_instances[start..end]`.
    Glyph { start: u32, end: u32 },
}

pub(super) struct OpaqueQuadRecord {
    order: u32,
    min: [f32; 2],
    max: [f32; 2],
    color_rgba8: u32,
    src_index_pos: Option<u32>,
    src_surface_idx: Option<u32>,
}

#[derive(Default)]
pub(super) struct EarlyZCompileScratch {
    fallback_steps: Vec<CompiledPainterStep>,
    opaque_records: Vec<OpaqueQuadRecord>,
    opaque_solid_depths: Vec<(u32, u32)>,
    tri_orders: Vec<(u32, u32, u32, u32)>,
    surface_orders: Vec<u32>,
    border_beam_orders: Vec<u32>,
    glyph_orders: Vec<u32>,
}

impl EarlyZCompileScratch {
    fn clear(&mut self) {
        self.fallback_steps.clear();
        self.opaque_records.clear();
        self.opaque_solid_depths.clear();
        self.tri_orders.clear();
        self.surface_orders.clear();
        self.border_beam_orders.clear();
        self.glyph_orders.clear();
    }
}

#[derive(Default)]
pub(crate) struct CompiledUiMesh {
    pub(crate) vertices: Vec<GpuVertex>,
    pub(crate) vertex_clips: Vec<UiVertexClip>,
    pub(super) vertex_clip_map: HashMap<[u32; 5], u32>,
    pub(crate) vertex_data: Vec<[f32; 4]>,
    pub(super) vertex_data_map: HashMap<[u32; 4], u32>,
    pub(crate) indices: Vec<u32>,
    pub(crate) effect_params: Vec<[f32; 4]>,
    pub(super) filter_layers: Vec<cell_graphics::UiFilterLayer>,
    pub(super) backdrop_requests: Vec<cell_graphics::UiBackdropRequest>,
    pub(super) effect_steps: Vec<CompiledEffectStep>,
    pub(super) effect_segments: Vec<EffectSegment>,
    pub(super) primitive_ranges: Vec<UiPrimitiveRange>,
    pub(super) live_index_ranges: Vec<Range<u32>>,
    pub(super) surface_instances: Vec<cell_graphics::SurfaceInstance>,
    pub(super) surface_clips: Vec<Option<[f32; 4]>>,
    pub(super) surface_depths: Vec<f32>,
    pub(super) surface_transform_ids: Vec<u32>,
    pub(super) transform_slots: Vec<cell_graphics::UiTransformSlot>,
    pub(super) border_beam_instances: Vec<cell_graphics::BorderBeamInstance>,
    pub(super) border_beam_depths: Vec<f32>,
    pub(super) glyph_instances: Vec<cell_graphics::GlyphInstanceCompact>,
    pub(super) glyph_clips: Vec<cell_graphics::GlyphClipRect>,
    pub(super) glyph_depths: Vec<f32>,
    pub(super) painter_steps: Vec<CompiledPainterStep>,
    /// Pass 2 (Transparent) painter steps referencing `transparent_indices`, `surface_instances`,
    /// and `border_beam_instances` in exact ascending pre-order so Surfaces never paint over child text.
    pub(super) transparent_painter_steps: Vec<CompiledPainterStep>,
    pub(super) paint_range_count: usize,
    pub(crate) opaque_vertices: Vec<GpuVertex>,
    pub(crate) opaque_indices: Vec<u32>,
    pub(crate) transparent_indices: Vec<u32>,
    pub(super) early_z_stats: EarlyZStats,
    pub(super) early_z_scratch: EarlyZCompileScratch,
}

impl CompiledUiMesh {
    /// Clears all compiled buffers while keeping heap capacity for steady-state reuse.
    pub(crate) fn clear(&mut self) {
        self.vertices.clear();
        self.vertex_clips.clear();
        self.vertex_clip_map.clear();
        self.vertex_data.clear();
        self.vertex_data_map.clear();
        self.indices.clear();
        self.effect_params.clear();
        self.filter_layers.clear();
        self.backdrop_requests.clear();
        self.effect_steps.clear();
        self.effect_segments.clear();
        self.primitive_ranges.clear();
        self.live_index_ranges.clear();
        self.surface_instances.clear();
        self.surface_clips.clear();
        self.surface_depths.clear();
        self.surface_transform_ids.clear();
        self.transform_slots.clear();
        self.border_beam_instances.clear();
        self.border_beam_depths.clear();
        self.glyph_instances.clear();
        self.glyph_clips.clear();
        self.glyph_depths.clear();
        self.painter_steps.clear();
        self.transparent_painter_steps.clear();
        self.paint_range_count = 0;
        self.opaque_vertices.clear();
        self.opaque_indices.clear();
        self.transparent_indices.clear();
        self.early_z_stats = EarlyZStats::default();
        self.early_z_scratch.clear();
    }

    /// Guards against a single pathological frame pinning huge scratch allocations forever.
    pub(crate) fn shrink_if_oversized(&mut self) {
        fn trim<T>(buf: &mut Vec<T>, cap_limit: usize) {
            if buf.capacity() > cap_limit {
                buf.shrink_to(cap_limit);
            }
        }
        trim(&mut self.vertices, 1_048_576);
        trim(&mut self.vertex_clips, 4_096);
        trim(&mut self.vertex_data, 16_384);
        trim(&mut self.indices, 2_097_152);
        trim(&mut self.effect_params, 262_144);
        trim(&mut self.filter_layers, 4_096);
        trim(&mut self.backdrop_requests, 4_096);
        trim(&mut self.effect_steps, 16_384);
        trim(&mut self.effect_segments, 4_096);
        trim(&mut self.primitive_ranges, 65_536);
        trim(&mut self.live_index_ranges, 4_096);
        trim(&mut self.surface_instances, 4_096);
        trim(&mut self.surface_clips, 4_096);
        trim(&mut self.surface_depths, 4_096);
        trim(&mut self.border_beam_instances, 1_024);
        trim(&mut self.border_beam_depths, 1_024);
        trim(&mut self.glyph_instances, 65_536);
        trim(&mut self.glyph_clips, 4_096);
        trim(&mut self.glyph_depths, 65_536);
        trim(&mut self.painter_steps, 4_096);
        trim(&mut self.opaque_vertices, 262_144);
        trim(&mut self.opaque_indices, 524_288);
        trim(&mut self.transparent_indices, 2_097_152);
        trim(&mut self.early_z_scratch.fallback_steps, 16);
        trim(&mut self.early_z_scratch.opaque_records, 65_536);
        trim(&mut self.early_z_scratch.tri_orders, 524_288);
        trim(&mut self.early_z_scratch.surface_orders, 65_536);
        trim(&mut self.early_z_scratch.border_beam_orders, 16_384);
        trim(&mut self.early_z_scratch.glyph_orders, 262_144);
    }

    fn reserve_for(&mut self, vertices: usize, indices: usize, effect_params: usize, filter_layers: usize, backdrop_requests: usize, primitive_ranges: usize) {
        self.vertices.reserve(vertices);
        self.indices.reserve(indices);
        self.effect_params.reserve(effect_params);
        self.filter_layers.reserve(filter_layers);
        self.backdrop_requests.reserve(backdrop_requests);
        self.primitive_ranges.reserve(primitive_ranges);
    }
}

/// Converts EUI's retained geometry/glyph storage into one painter-ordered GPU stream,
/// reusing `out`'s existing heap allocations.
pub(crate) fn compile_ui_mesh_into(mesh: &UiMesh, out: &mut CompiledUiMesh) {
    out.clear();
    out.reserve_for(
        mesh.vertices.len(),
        mesh.indices.len(),
        mesh.effect_params.len() * 4,
        mesh.filter_layers.len(),
        mesh.backdrop_requests.len(),
        mesh.primitive_ranges().len(),
    );
    out.glyph_instances.reserve(mesh.glyphs.len());
    let track_steps = !mesh.filter_layers.is_empty() || !mesh.backdrop_requests.is_empty();
    append_compiled_ui_mesh(out, mesh, 0, 0, track_steps);
    assign_early_z_depths_and_bucket(out);
}

/// Converts EUI's retained geometry/glyph storage into one painter-ordered GPU stream.
///
/// Geometry and glyphs share the same pipeline and bind groups. Their CPU storage is
/// separate only for retained text/export APIs, so alternating paint ranges must not
/// become alternating GPU draw calls. Reordering indices preserves alpha composition
/// while allowing the normal render path to submit one batch.
pub(crate) fn compile_ui_mesh(mesh: &UiMesh) -> CompiledUiMesh {
    let mut out = CompiledUiMesh::default();
    compile_ui_mesh_into(mesh, &mut out);
    out
}

/// Compiles a split `(base, overlay)` mesh pair directly into `out`, reusing its
/// existing heap allocations without cloning `base` into a combined CPU `UiMesh`.
pub(crate) fn compile_ui_mesh_pair_into(base: &UiMesh, overlay: &UiMesh, out: &mut CompiledUiMesh) {
    out.clear();
    out.reserve_for(
        base.vertices.len() + overlay.vertices.len(),
        base.indices.len() + overlay.indices.len(),
        (base.effect_params.len() + overlay.effect_params.len()) * 4,
        base.filter_layers.len() + overlay.filter_layers.len(),
        base.backdrop_requests.len() + overlay.backdrop_requests.len(),
        base.primitive_ranges().len() + overlay.primitive_ranges().len(),
    );
    out.glyph_instances
        .reserve(base.glyphs.len() + overlay.glyphs.len());
    let track_steps = !base.filter_layers.is_empty()
        || !base.backdrop_requests.is_empty()
        || !overlay.filter_layers.is_empty()
        || !overlay.backdrop_requests.is_empty();
    append_compiled_ui_mesh(out, base, 0, 0, track_steps);
    append_compiled_ui_mesh(
        out,
        overlay,
        base.paint_images.len(),
        base.effect_params.len(),
        track_steps,
    );
    assign_early_z_depths_and_bucket(out);
}

/// Compiles a split `(base, overlay)` mesh pair directly into one painter-ordered
/// GPU stream without cloning `base` into a combined CPU `UiMesh`.
#[cfg(test)]
pub(crate) fn compile_ui_mesh_pair(base: &UiMesh, overlay: &UiMesh) -> CompiledUiMesh {
    let mut out = CompiledUiMesh::default();
    compile_ui_mesh_pair_into(base, overlay, &mut out);
    out
}

fn push_effect_draw_step(steps: &mut Vec<CompiledEffectStep>, start: u32, end: u32, backdrop: bool) {
    if end <= start {
        return;
    }
    if backdrop {
        if let Some(CompiledEffectStep::BackdropDraw { end: prev_end, .. }) = steps.last_mut()
            && *prev_end == start
        {
            *prev_end = end;
            return;
        }
        steps.push(CompiledEffectStep::BackdropDraw { start, end });
    } else {
        if let Some(CompiledEffectStep::Draw { end: prev_end, .. }) = steps.last_mut()
            && *prev_end == start
        {
            *prev_end = end;
            return;
        }
        steps.push(CompiledEffectStep::Draw { start, end });
    }
}

fn append_compiled_ui_mesh(
    out: &mut CompiledUiMesh,
    mesh: &UiMesh,
    image_base: usize,
    effect_base: usize,
    track_steps: bool,
) {
    if mesh.is_empty() {
        return;
    }
    let filter_base = out.filter_layers.len();
    let backdrop_base = out.backdrop_requests.len();
    out.filter_layers.extend_from_slice(&mesh.filter_layers);
    out.backdrop_requests
        .extend_from_slice(&mesh.backdrop_requests);
    for param in &mesh.effect_params {
        out.effect_params.push(param.p0);
        out.effect_params.push(param.p1);
        out.effect_params.push(param.p2);
        out.effect_params.push(param.p3);
    }
    let transform_offset = if mesh.transform_slots.len() > 1 {
        if out.transform_slots.is_empty() {
            out.transform_slots.push(cell_graphics::UiTransformSlot::IDENTITY);
        }
        let offset = (out.transform_slots.len() as u32).saturating_sub(1);
        out.transform_slots.extend_from_slice(&mesh.transform_slots[1..]);
        offset
    } else {
        0
    };
    let remap_transform = |raw: u32| -> u32 {
        if raw == 0 {
            0
        } else {
            let mapped = raw.saturating_add(transform_offset);
            if (mapped as usize) < out.transform_slots.len() {
                mapped
            } else {
                0
            }
        }
    };
    let vertex_offset = out.vertices.len() as u32;
    let index_offset = out.indices.len() as u32;
    let shift_images = image_base > 0 && !mesh.paint_images.is_empty();
    let shift_effects = effect_base > 0 && !mesh.effect_params.is_empty();
    if out.vertex_clips.is_empty() {
        out.vertex_clips.push(UiVertexClip::UNCLIPPED);
        out.vertex_clip_map.insert(UiVertexClip::UNCLIPPED.key(), 0);
    }
    if out.vertex_data.is_empty() {
        out.vertex_data.push([0.0; 4]);
        out.vertex_data_map.insert([0u32; 4], 0);
    }
    for (vi, mut vertex) in mesh.vertices.iter().copied().enumerate() {
        if shift_images && cell_graphics::paint_image::prepared_image_mode(vertex.mode) {
            vertex.data[0] += image_base as f32;
        } else if shift_effects && cell_graphics::is_effect_param_mode(vertex.mode) {
            vertex.data[0] += effect_base as f32;
        }
        let clip_entry = UiVertexClip::from_parts(
            [vertex.clip_min.x, vertex.clip_min.y],
            [vertex.clip_max.x, vertex.clip_max.y],
            vertex.clip_radius,
        );
        let clip_idx = if clip_entry == UiVertexClip::UNCLIPPED {
            0
        } else {
            let key = clip_entry.key();
            if let Some(&idx) = out.vertex_clip_map.get(&key) {
                idx
            } else {
                let idx = out.vertex_clips.len() as u32;
                out.vertex_clips.push(clip_entry);
                out.vertex_clip_map.insert(key, idx);
                idx
            }
        };
        let data_key = vertex.data.map(f32::to_bits);
        let data_idx = if data_key == [0u32; 4] {
            0
        } else if let Some(&idx) = out.vertex_data_map.get(&data_key) {
            idx
        } else {
            let idx = out.vertex_data.len() as u32;
            out.vertex_data.push(vertex.data);
            out.vertex_data_map.insert(data_key, idx);
            idx
        };
        let tid = remap_transform(mesh.vertex_transform_ids.get(vi).copied().unwrap_or(0));
        out.vertices.push(GpuVertex::from_geometry_indexed(
            vertex, data_idx, clip_idx, tid,
        ));
    }

    if mesh.draw_ranges().is_empty() {
        out.indices
            .extend(mesh.indices.iter().map(|index| index + vertex_offset));
        let geom_end = out.indices.len() as u32;
        if mesh.primitive_ranges().is_empty() {
            let count = geom_end - index_offset;
            if count > 0 {
                out.primitive_ranges.push(UiPrimitiveRange {
                    kind: UiPrimitiveKind::Fill,
                    index_start: index_offset,
                    index_count: count,
                });
            }
        } else {
            out.primitive_ranges
                .extend(
                    mesh.primitive_ranges()
                        .iter()
                        .map(|range| UiPrimitiveRange {
                            kind: range.kind,
                            index_start: range.index_start + index_offset,
                            index_count: range.index_count,
                        }),
                );
        }
        if geom_end > index_offset {
            match out.painter_steps.last_mut() {
                Some(CompiledPainterStep::Geometry { end, .. }) if *end == index_offset => {
                    *end = geom_end;
                }
                _ => out.painter_steps.push(CompiledPainterStep::Geometry {
                    start: index_offset,
                    end: geom_end,
                }),
            }
            if track_steps {
                push_effect_draw_step(&mut out.effect_steps, index_offset, geom_end, false);
            }
        }
        if !mesh.glyphs.is_empty() {
            let g_start = out.glyph_instances.len() as u32;
            for (gi, quad) in mesh.glyphs.iter().enumerate() {
                let tid = remap_transform(mesh.glyph_transform_ids.get(gi).copied().unwrap_or(0));
                let clip_idx = intern_glyph_clip(&mut out.glyph_clips, quad, tid);
                out.glyph_instances
                    .push(cell_graphics::GlyphInstanceCompact::from_quad(quad, clip_idx));
            }
            let g_end = out.glyph_instances.len() as u32;
            match out.painter_steps.last_mut() {
                Some(CompiledPainterStep::Glyph { end, .. }) if *end == g_start => {
                    *end = g_end;
                }
                _ => out.painter_steps.push(CompiledPainterStep::Glyph {
                    start: g_start,
                    end: g_end,
                }),
            }
            if track_steps {
                match out.effect_steps.last_mut() {
                    Some(CompiledEffectStep::Glyph { end, .. }) if *end == g_start => {
                        *end = g_end;
                    }
                    _ => out.effect_steps.push(CompiledEffectStep::Glyph {
                        start: g_start,
                        end: g_end,
                    }),
                }
            }
        }
        out.paint_range_count += 1;
        return;
    }

    let mut primitive_cursor = 0;
    for draw in mesh.draw_ranges() {
        let output_start = out.indices.len() as u32;
        match draw.kind {
            UiDrawKind::Geometry => {
                let source_start = draw.start;
                let source_end = source_start.saturating_add(draw.count);
                out.indices.extend(
                    mesh.indices[source_start as usize..source_end as usize]
                        .iter()
                        .map(|index| index + vertex_offset),
                );

                while primitive_cursor < mesh.primitive_ranges().len()
                    && mesh.primitive_ranges()[primitive_cursor].index_start
                        + mesh.primitive_ranges()[primitive_cursor].index_count
                        <= source_start
                {
                    primitive_cursor += 1;
                }
                let mut cursor = primitive_cursor;
                while cursor < mesh.primitive_ranges().len() {
                    let source = mesh.primitive_ranges()[cursor];
                    let overlap_start = source.index_start.max(source_start);
                    let overlap_end = (source.index_start + source.index_count).min(source_end);
                    if overlap_start >= source_end {
                        break;
                    }
                    if overlap_end > overlap_start {
                        out.primitive_ranges.push(UiPrimitiveRange {
                            kind: source.kind,
                            index_start: output_start + overlap_start - source_start,
                            index_count: overlap_end - overlap_start,
                        });
                    }
                    cursor += 1;
                }
                primitive_cursor = cursor;
            }
            UiDrawKind::Glyph => {
                let g_start = out.glyph_instances.len() as u32;
                let src_start = draw.start as usize;
                let src_end = (draw.start + draw.count) as usize;
                if let Some(slice) = mesh.glyphs.get(src_start..src_end) {
                    for (local_i, quad) in slice.iter().enumerate() {
                        let tid = remap_transform(
                            mesh.glyph_transform_ids
                                .get(src_start + local_i)
                                .copied()
                                .unwrap_or(0),
                        );
                        let clip_idx = intern_glyph_clip(&mut out.glyph_clips, quad, tid);
                        out.glyph_instances
                            .push(cell_graphics::GlyphInstanceCompact::from_quad(quad, clip_idx));
                    }
                }
                let g_end = out.glyph_instances.len() as u32;
                if g_end > g_start {
                    match out.painter_steps.last_mut() {
                        Some(CompiledPainterStep::Glyph { end, .. }) if *end == g_start => {
                            *end = g_end;
                        }
                        _ => out.painter_steps.push(CompiledPainterStep::Glyph {
                            start: g_start,
                            end: g_end,
                        }),
                    }
                    if track_steps {
                        match out.effect_steps.last_mut() {
                            Some(CompiledEffectStep::Glyph { end, .. }) if *end == g_start => {
                                *end = g_end;
                            }
                            _ => out.effect_steps.push(CompiledEffectStep::Glyph {
                                start: g_start,
                                end: g_end,
                            }),
                        }
                    }
                }
                continue;
            }
            UiDrawKind::BeginFilterLayer => {
                if track_steps {
                    out.effect_steps.push(CompiledEffectStep::BeginFilter {
                        layer_index: filter_base + draw.start as usize,
                    });
                }
                continue;
            }
            UiDrawKind::EndFilterLayer => {
                if track_steps {
                    out.effect_steps.push(CompiledEffectStep::EndFilter {
                        layer_index: filter_base + draw.start as usize,
                    });
                }
                continue;
            }
            UiDrawKind::BackdropSnapshot => {
                if track_steps {
                    out.effect_steps.push(CompiledEffectStep::CaptureBackdrop {
                        request_index: backdrop_base + draw.start as usize,
                    });
                }
                continue;
            }
            UiDrawKind::Surface => {
                let s_start = out.surface_instances.len() as u32;
                let src_start = draw.start as usize;
                let src_end = (draw.start + draw.count) as usize;
                if let Some(slice) = mesh.surfaces.get(src_start..src_end) {
                    for (local_i, entry) in slice.iter().enumerate() {
                        let tid = remap_transform(
                            mesh.surface_transform_ids
                                .get(src_start + local_i)
                                .copied()
                                .unwrap_or(0),
                        );
                        out.surface_instances.push(entry.instance);
                        out.surface_clips.push(entry.clip_rect);
                        out.surface_transform_ids.push(tid);
                    }
                }
                let s_end = out.surface_instances.len() as u32;
                if s_end > s_start {
                    match out.painter_steps.last_mut() {
                        Some(CompiledPainterStep::Surface { end, .. }) if *end == s_start => {
                            *end = s_end;
                        }
                        _ => out.painter_steps.push(CompiledPainterStep::Surface {
                            start: s_start,
                            end: s_end,
                        }),
                    }
                    if track_steps {
                        match out.effect_steps.last_mut() {
                            Some(CompiledEffectStep::Surface { end, .. }) if *end == s_start => {
                                *end = s_end;
                            }
                            _ => out.effect_steps.push(CompiledEffectStep::Surface {
                                start: s_start,
                                end: s_end,
                            }),
                        }
                    }
                    out.paint_range_count += 1;
                }
                continue;
            }
            UiDrawKind::BorderBeam => {
                let b_start = out.border_beam_instances.len() as u32;
                let src_start = draw.start as usize;
                let src_end = (draw.start + draw.count) as usize;
                if let Some(slice) = mesh.border_beams.get(src_start..src_end) {
                    out.border_beam_instances.extend_from_slice(slice);
                }
                let b_end = out.border_beam_instances.len() as u32;
                if b_end > b_start {
                    match out.painter_steps.last_mut() {
                        Some(CompiledPainterStep::BorderBeam { end, .. }) if *end == b_start => {
                            *end = b_end;
                        }
                        _ => out.painter_steps.push(CompiledPainterStep::BorderBeam {
                            start: b_start,
                            end: b_end,
                        }),
                    }
                    if track_steps {
                        match out.effect_steps.last_mut() {
                            Some(CompiledEffectStep::BorderBeam { end, .. }) if *end == b_start => {
                                *end = b_end;
                            }
                            _ => out.effect_steps.push(CompiledEffectStep::BorderBeam {
                                start: b_start,
                                end: b_end,
                            }),
                        }
                    }
                    out.paint_range_count += 1;
                }
                continue;
            }
        }
        let output_end = out.indices.len() as u32;
        if output_end > output_start {
            match out.painter_steps.last_mut() {
                Some(CompiledPainterStep::Geometry { end, .. }) if *end == output_start => {
                    *end = output_end;
                }
                _ => out.painter_steps.push(CompiledPainterStep::Geometry {
                    start: output_start,
                    end: output_end,
                }),
            }
        }
        if track_steps && output_end > output_start {
            // Split geometry ranges into BackdropDraw vs ordinary Draw per triangle if any backdrop vertex is present.
            if matches!(draw.kind, UiDrawKind::Geometry) {
                let mut tri_start = output_start;
                while tri_start + 3 <= output_end {
                    let v_idx = out.indices[tri_start as usize] as usize;
                    let is_bd = out
                        .vertices
                        .get(v_idx)
                        .is_some_and(|v| cell_graphics::is_backdrop_mode(v.mode));
                    let mut tri_end = tri_start + 3;
                    while tri_end + 3 <= output_end {
                        let next_v = out.indices[tri_end as usize] as usize;
                        let next_bd = out
                            .vertices
                            .get(next_v)
                            .is_some_and(|v| cell_graphics::is_backdrop_mode(v.mode));
                        if next_bd != is_bd {
                            break;
                        }
                        tri_end += 3;
                    }
                    push_effect_draw_step(&mut out.effect_steps, tri_start, tri_end, is_bd);
                    tri_start = tri_end;
                }
            } else {
                push_effect_draw_step(&mut out.effect_steps, output_start, output_end, false);
            }
        }
        if draw.live && output_end > output_start {
            if let Some(last) = out.live_index_ranges.last_mut()
                && last.end == output_start
            {
                last.end = output_end;
            } else {
                out.live_index_ranges.push(output_start..output_end);
            }
        }
    }
    out.paint_range_count += mesh.draw_ranges().len();
}

#[inline]
fn intern_glyph_clip(
    clips: &mut Vec<cell_graphics::GlyphClipRect>,
    quad: &cell_graphics::GlyphQuad,
    transform_id: u32,
) -> u16 {
    let rect = cell_graphics::GlyphClipRect::with_transform(
        [quad.clip_min.x, quad.clip_min.y],
        [quad.clip_max.x, quad.clip_max.y],
        quad.clip_radius,
        transform_id,
    );
    if let Some(last) = clips.last()
        && last.bit_eq(&rect)
    {
        return (clips.len() - 1) as u16;
    }
    if let Some(idx) = clips.iter().position(|c| c.bit_eq(&rect)) {
        return idx as u16;
    }
    if clips.len() < u16::MAX as usize {
        let idx = clips.len() as u16;
        clips.push(rect);
        idx
    } else {
        (clips.len() - 1) as u16
    }
}
