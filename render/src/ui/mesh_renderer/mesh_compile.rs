//! UI 网格编译、字形索引展开、渲染计划统计与缓冲增量写入工具。

use super::*;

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

pub(super) struct UiRenderPlanStats<'a> {
    pub(super) mode: UiDebugMode,
    pub(super) wireframe_supported: bool,
    pub(super) includes_grid: bool,
    pub(super) buffers_ready: bool,
    pub(super) vertices: u32,
    pub(super) indices: u32,
    pub(super) primitive_ranges: &'a [UiPrimitiveRange],
    pub(super) draw_range_count: usize,
    pub(super) normal_indices: u64,
    pub(super) paint_range_count: usize,
    pub(super) mesh_upload_bytes: u64,
    pub(super) atlas_upload_bytes: u64,
    pub(super) early_z: EarlyZStats,
}

pub(super) fn ui_render_stats(plan: UiRenderPlanStats<'_>) -> UiRenderStats {
    let mut draw_calls = u64::from(plan.includes_grid);
    let mut submitted_indices = 0_u64;
    if plan.buffers_ready && plan.indices > 0 {
        match plan.mode {
            UiDebugMode::Normal => {
                draw_calls += plan.draw_range_count as u64;
                submitted_indices += plan.normal_indices;
            }
            UiDebugMode::Wireframe => {
                draw_calls += plan.primitive_ranges.len() as u64;
                submitted_indices += plan
                    .primitive_ranges
                    .iter()
                    .map(|range| u64::from(range.index_count))
                    .sum::<u64>();
            }
            UiDebugMode::Overlay => {
                draw_calls += plan.draw_range_count as u64;
                submitted_indices += plan.normal_indices;
                if plan.wireframe_supported {
                    draw_calls += plan.primitive_ranges.len() as u64;
                    submitted_indices += plan
                        .primitive_ranges
                        .iter()
                        .map(|range| u64::from(range.index_count))
                        .sum::<u64>();
                } else {
                    draw_calls += 1;
                    submitted_indices += u64::from(plan.indices);
                }
            }
        }
    }

    UiRenderStats {
        vector: Default::default(),
        draw_calls,
        paint_ranges: plan.paint_range_count as u64,
        batches: if plan.buffers_ready && plan.indices > 0 {
            plan.draw_range_count as u64
        } else {
            0
        },
        vertices: u64::from(plan.vertices),
        indices: u64::from(plan.indices),
        primitive_ranges: plan.primitive_ranges.len() as u64,
        submitted_triangles: submitted_indices / 3 + u64::from(plan.includes_grid),
        mesh_upload_bytes: plan.mesh_upload_bytes,
        atlas_upload_bytes: plan.atlas_upload_bytes,
        early_z: plan.early_z,
    }
}

/// Writes a 4-byte-aligned byte slice into `buffer` at `offset` via `StagingBelt`.
pub(super) fn write_buffer_staged(
    belt: &mut wgpu::util::StagingBelt,
    encoder: &mut wgpu::CommandEncoder,
    buffer: &Buffer,
    offset: u64,
    bytes: &[u8],
) {
    debug_assert_eq!(offset % wgpu::COPY_BUFFER_ALIGNMENT, 0);
    debug_assert_eq!((bytes.len() as u64) % wgpu::COPY_BUFFER_ALIGNMENT, 0);
    if let Some(size) = wgpu::BufferSize::new(bytes.len() as u64) {
        belt.write_buffer(encoder, buffer, offset, size)
            .copy_from_slice(bytes);
    }
}

pub(super) fn write_buffer_delta<T: Pod + PartialEq + Copy>(
    ctx: &RenderContext,
    belt: &mut wgpu::util::StagingBelt,
    encoder: &mut wgpu::CommandEncoder,
    buffer: &mut Option<Buffer>,
    capacity: &mut u64,
    previous: &mut Vec<T>,
    label: &'static str,
    values: &[T],
    usage: wgpu::BufferUsages,
) -> u64 {
    if values.is_empty() {
        previous.clear();
        return 0;
    }
    let required = std::mem::size_of_val(values) as u64;
    let reallocated = buffer.is_none() || required > *capacity;
    if reallocated {
        *capacity = buffer_capacity(required);
        *buffer = Some(ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: *capacity,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }

    let (start, end) = if reallocated {
        (0, values.len())
    } else {
        let prefix = values
            .iter()
            .zip(previous.iter())
            .take_while(|(new, old)| new == old)
            .count();
        if prefix == values.len() && values.len() == previous.len() {
            return 0;
        }
        let end = if values.len() == previous.len() {
            let suffix = values[prefix..]
                .iter()
                .rev()
                .zip(previous[prefix..].iter().rev())
                .take_while(|(new, old)| new == old)
                .count();
            values.len() - suffix
        } else {
            values.len()
        };
        (prefix, end)
    };

    let element_size = std::mem::size_of::<T>();
    if start == end {
        previous.clear();
        previous.extend_from_slice(values);
        return 0;
    }
    let changed = bytemuck::cast_slice(&values[start..end]);
    write_buffer_staged(
        belt,
        encoder,
        buffer.as_ref().expect("buffer was allocated"),
        (start * element_size) as u64,
        changed,
    );
    previous.clear();
    previous.extend_from_slice(values);
    changed.len() as u64
}

pub(super) fn atlas_region_bytes(
    data: &[u8],
    atlas_width: u32,
    bytes_per_pixel: u32,
    region: TextureDirtyRegion,
) -> (&[u8], u32) {
    let bytes_per_row = atlas_width.max(1) * bytes_per_pixel;
    if region.width == 0 || region.height == 0 {
        return (&[], bytes_per_row);
    }
    let start = ((region.y * atlas_width + region.x) * bytes_per_pixel) as usize;
    let len = ((region.height - 1) * bytes_per_row + region.width * bytes_per_pixel) as usize;
    (&data[start..start + len], bytes_per_row)
}

pub(super) fn buffer_capacity(required: u64) -> u64 {
    required.max(256).next_power_of_two()
}


fn try_extract_opaque_solid_quad(
    vertices: &[GpuVertex],
    vertex_clips: &[UiVertexClip],
    indices: &[u32],
    start: usize,
) -> Option<([f32; 2], [f32; 2], [f32; 2], [f32; 2], u32)> {
    if start + 6 > indices.len() {
        return None;
    }
    let idx = [
        indices[start] as usize,
        indices[start + 1] as usize,
        indices[start + 2] as usize,
        indices[start + 3] as usize,
        indices[start + 4] as usize,
        indices[start + 5] as usize,
    ];
    let mut uniq = [usize::MAX; 4];
    let mut uniq_len = 0usize;
    for &vi in &idx {
        if vi >= vertices.len() || vertices[vi].transform_id != 0 {
            return None;
        }
        if !uniq[..uniq_len].contains(&vi) {
            if uniq_len == 4 {
                return None;
            }
            uniq[uniq_len] = vi;
            uniq_len += 1;
        }
    }
    if uniq_len != 4 {
        return None;
    }
    let v0 = vertices[uniq[0]];
    let c0 = vertex_clips
        .get(v0.clip_idx as usize)
        .copied()
        .unwrap_or(UiVertexClip::UNCLIPPED);
    if v0.mode != 0.0 || c0.radius > 0.0 || v0.color_alpha() < 0.999 {
        return None;
    }
    let mut min_x = v0.position[0];
    let mut max_x = v0.position[0];
    let mut min_y = v0.position[1];
    let mut max_y = v0.position[1];
    for &vi in &uniq[1..] {
        let v = vertices[vi];
        if v.mode != 0.0
            || v.color_alpha() < 0.999
            || v.color_rgba8 != v0.color_rgba8
            || v.clip_idx != v0.clip_idx
        {
            return None;
        }
        min_x = min_x.min(v.position[0]);
        max_x = max_x.max(v.position[0]);
        min_y = min_y.min(v.position[1]);
        max_y = max_y.max(v.position[1]);
    }
    if max_x <= min_x + 1e-4 || max_y <= min_y + 1e-4 {
        return None;
    }
    let mut corner_mask: u8 = 0;
    for &vi in &uniq {
        let p = vertices[vi].position;
        let is_min_x = (p[0] - min_x).abs() <= 1e-3;
        let is_max_x = (p[0] - max_x).abs() <= 1e-3;
        let is_min_y = (p[1] - min_y).abs() <= 1e-3;
        let is_max_y = (p[1] - max_y).abs() <= 1e-3;
        if !(is_min_x || is_max_x) || !(is_min_y || is_max_y) {
            return None;
        }
        let bit = (u8::from(is_max_x)) | (u8::from(is_max_y) << 1);
        corner_mask |= 1u8 << bit;
    }
    // Require all 4 distinct rectangle corners to be present (rejects degenerate 0-width
    // diagonal polyline cores that duplicate endpoints [from, from, to, to]).
    if corner_mask != 0b1111 {
        return None;
    }
    let tri_area = |ia: usize, ib: usize, ic: usize| -> f32 {
        let a = vertices[ia].position;
        let b = vertices[ib].position;
        let c = vertices[ic].position;
        0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs()
    };
    let rect_area = (max_x - min_x) * (max_y - min_y);
    let covered_area = tri_area(idx[0], idx[1], idx[2]) + tri_area(idx[3], idx[4], idx[5]);
    if covered_area < rect_area * 0.99 {
        return None;
    }
    Some(([min_x, min_y], [max_x, max_y], c0.min_pos, c0.max_pos, v0.color_rgba8))
}

/// Minimum inscribed solid rectangle side length (in logical pixels) for extracting
/// an Early-Z Pass 1 depth-writing core from a `Surface` or rounded `Frame`.
/// Avoids extra Pass 1 vertex/index overhead on tiny chips, tags, or icons.
const EARLY_Z_INSCRIBED_MIN_SIDE_PX: f32 = 24.0;

#[inline]
fn pack_srgb_rgba8(color: [f32; 4]) -> u32 {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    u32::from_le_bytes([ch(color[0]), ch(color[1]), ch(color[2]), ch(color[3])])
}

/// Extracts an inscribed axis-aligned opaque solid rectangle from an analytic rounded-rect fill
/// (`mode == -1.0`, uniform radius) or a 4-corner effect rounded-rect fill
/// (`mode == EFFECT_ROUNDED_FILL_MODE`).
///
/// The original rounded-rect quad remains in Pass 2 at the same depth order (`LessEqual`) so
/// its rounded corners and anti-aliased fringe render cleanly without self-occlusion or seams.
fn try_extract_opaque_rounded_inscribed_quad(
    vertices: &[GpuVertex],
    vertex_clips: &[UiVertexClip],
    vertex_data: &[[f32; 4]],
    indices: &[u32],
    effect_params: &[[f32; 4]],
    start: usize,
) -> Option<([f32; 2], [f32; 2], u32)> {
    if start + 6 > indices.len() {
        return None;
    }
    let idx = [
        indices[start] as usize,
        indices[start + 1] as usize,
        indices[start + 2] as usize,
        indices[start + 3] as usize,
        indices[start + 4] as usize,
        indices[start + 5] as usize,
    ];
    let mut uniq = [usize::MAX; 4];
    let mut uniq_len = 0usize;
    for &vi in &idx {
        if vi >= vertices.len() {
            return None;
        }
        if !uniq[..uniq_len].contains(&vi) {
            if uniq_len == 4 {
                return None;
            }
            uniq[uniq_len] = vi;
            uniq_len += 1;
        }
    }
    if uniq_len != 4 {
        return None;
    }
    let v0 = vertices[uniq[0]];
    let c0 = vertex_clips
        .get(v0.clip_idx as usize)
        .copied()
        .unwrap_or(UiVertexClip::UNCLIPPED);
    let d0 = vertex_data.get(v0.data_idx as usize).copied().unwrap_or([0.0; 4]);
    let is_uniform_analytic = v0.mode == -1.0;
    let is_effect_rounded = v0.mode == cell_graphics::EFFECT_ROUNDED_FILL_MODE;
    if (!is_uniform_analytic && !is_effect_rounded)
        || c0.radius > 0.0
        || v0.color_alpha() < 0.999
    {
        return None;
    }
    if is_uniform_analytic && d0[3].abs() > 1e-4 {
        return None;
    }

    let center = [v0.position[0] - v0.uv[0], v0.position[1] - v0.uv[1]];
    let mut min_x = v0.position[0];
    let mut max_x = v0.position[0];
    let mut min_y = v0.position[1];
    let mut max_y = v0.position[1];
    for &vi in &uniq[1..] {
        let v = vertices[vi];
        if v.mode != v0.mode
            || v.color_alpha() < 0.999
            || v.color_rgba8 != v0.color_rgba8
            || v.clip_idx != v0.clip_idx
            || v.data_idx != v0.data_idx
        {
            return None;
        }
        let vc = [v.position[0] - v.uv[0], v.position[1] - v.uv[1]];
        if (vc[0] - center[0]).abs() > 1e-2 || (vc[1] - center[1]).abs() > 1e-2 {
            return None;
        }
        min_x = min_x.min(v.position[0]);
        max_x = max_x.max(v.position[0]);
        min_y = min_y.min(v.position[1]);
        max_y = max_y.max(v.position[1]);
    }

    let (half_w, half_h, max_radius) = if is_uniform_analytic {
        (d0[0], d0[1], d0[2].max(0.0))
    } else {
        let param_idx = d0[0].round();
        if !param_idx.is_finite() || param_idx < 0.0 {
            return None;
        }
        let base = (param_idx as usize).checked_mul(4)?;
        let p0 = *effect_params.get(base)?;
        let p1 = *effect_params.get(base + 1)?;
        let max_r = p1.iter().copied().fold(0.0_f32, f32::max).max(0.0);
        (p0[0], p0[1], max_r)
    };
    if half_w <= 0.0 || half_h <= 0.0 {
        return None;
    }

    let outer_half_x = (max_x - min_x) * 0.5;
    let outer_half_y = (max_y - min_y) * 0.5;
    let aa_margin = (outer_half_x - half_w)
        .max(outer_half_y - half_h)
        .max(0.0)
        + 1.0;
    let clamped_r = max_radius.min(half_w.min(half_h));
    // At distance `max(clamped_r, aa_margin)` inward on all 4 sides, corners lie at or inside
    // the quarter-circle arc centers and straight edges clear the AA fringe completely.
    let inset = clamped_r.max(aa_margin);

    let in_min = [
        (center[0] - half_w + inset).max(c0.min_pos[0]),
        (center[1] - half_h + inset).max(c0.min_pos[1]),
    ];
    let in_max = [
        (center[0] + half_w - inset).min(c0.max_pos[0]),
        (center[1] + half_h - inset).min(c0.max_pos[1]),
    ];
    if in_max[0] - in_min[0] < EARLY_Z_INSCRIBED_MIN_SIDE_PX
        || in_max[1] - in_min[1] < EARLY_Z_INSCRIBED_MIN_SIDE_PX
    {
        return None;
    }
    Some((in_min, in_max, v0.color_rgba8))
}

/// Extracts an inscribed axis-aligned opaque solid rectangle from an opaque `SurfaceInstance`.
///
/// Admission matches `surface.wgsl`'s Opaque Center Fast-Path:
/// - `fill_color.a >= 0.999` and accumulated `opacity_mul >= 0.999`
/// - No `glass_frost`, `fill_grad_strength`, `pointer_mix`, concentric inner ring, or soft-UI inset
/// - Outer shadow, outer glow, and focus ring sit outside the rect and do not disqualify Early-Z
/// - Inscribed rect clears `max_corner_radius + max(stroke_inward, inner_spec_spread, 2.0) + 1.0`,
///   strictly clipped to `clip_rect`, and meets `EARLY_Z_INSCRIBED_MIN_SIDE_PX`.
fn try_extract_opaque_surface_inscribed_quad(
    inst: &cell_graphics::SurfaceInstance,
    clip: Option<[f32; 4]>,
) -> Option<([f32; 2], [f32; 2], u32)> {
    let half_w = inst.rect[2];
    let half_h = inst.rect[3];
    if half_w <= 0.0 || half_h <= 0.0 {
        return None;
    }
    if inst.fill_color[3] < 0.999 || inst.concentric_cfg[3] < 0.999 {
        return None;
    }
    // Reject translucent/optical/gradient/dynamic interior overlays.
    if inst.edge_cfg[3] > 0.001 // glass_frost
        || inst.surface_fx[1] > 0.001 // fill_grad_strength
        || inst.pointer_cfg[2] > 0.001 // pointer_mix
        || inst.concentric_cfg[0] > 0.5 // concentric inner ring
        || inst.focus_ring_geom[2] > 0.001 // soft_ui_inset_depth
    {
        return None;
    }

    let stroke_w = inst.shape_cfg[1].max(0.0);
    let stroke_align = inst.shape_cfg[2].round() as i32;
    let stroke_inward = match stroke_align {
        0 => stroke_w,        // Inside
        1 => stroke_w * 0.5,  // Center
        _ => 0.0,             // Outside
    };
    let hairline_inward = if inst.edge_cfg[1] > 0.001 { 1.5 } else { 0.0 };
    let inner_spec_inward = if inst.inner_spec[0] > 0.005 {
        inst.inner_spec[1].max(0.0)
    } else {
        0.0
    };
    let edge_margin = stroke_inward
        .max(hairline_inward)
        .max(inner_spec_inward)
        .max(2.0)
        + 1.0;
    let max_r = inst
        .corner_radii
        .iter()
        .copied()
        .fold(0.0_f32, f32::max)
        .max(0.0)
        .min(half_w.min(half_h));
    // `max_r + edge_margin` guarantees `sdRoundedBox4(p) <= -edge_margin` even for squircle > 0.
    let inset = max_r + edge_margin;

    let mut min_x = inst.rect[0] - half_w + inset;
    let mut min_y = inst.rect[1] - half_h + inset;
    let mut max_x = inst.rect[0] + half_w - inset;
    let mut max_y = inst.rect[1] + half_h - inset;
    if let Some([cx0, cy0, cx1, cy1]) = clip {
        min_x = min_x.max(cx0);
        min_y = min_y.max(cy0);
        max_x = max_x.min(cx1);
        max_y = max_y.min(cy1);
    }
    if max_x - min_x < EARLY_Z_INSCRIBED_MIN_SIDE_PX
        || max_y - min_y < EARLY_Z_INSCRIBED_MIN_SIDE_PX
    {
        return None;
    }

    // `SurfaceInstance::fill_color` is authored in sRGB [0..1]; `pipeline_opaque_depth` (`ui.wgsl`)
    // unpacks sRGB RGBA8 and linearizes once per vertex.
    Some(([min_x, min_y], [max_x, max_y], pack_srgb_rgba8([
        inst.fill_color[0],
        inst.fill_color[1],
        inst.fill_color[2],
        1.0,
    ])))
}

pub(super) fn assign_early_z_depths_and_bucket(out: &mut CompiledUiMesh) {
    let mut scratch = std::mem::take(&mut out.early_z_scratch);
    scratch.clear();

    let steps: &[CompiledPainterStep] = if out.painter_steps.is_empty()
        && (!out.indices.is_empty() || !out.glyph_instances.is_empty())
    {
        if !out.indices.is_empty() {
            scratch.fallback_steps.push(CompiledPainterStep::Geometry {
                start: 0,
                end: out.indices.len() as u32,
            });
        }
        if !out.glyph_instances.is_empty() {
            scratch.fallback_steps.push(CompiledPainterStep::Glyph {
                start: 0,
                end: out.glyph_instances.len() as u32,
            });
        }
        &scratch.fallback_steps
    } else {
        &out.painter_steps
    };

    let opaque_records = &mut scratch.opaque_records;
    let opaque_solid_depths = &mut scratch.opaque_solid_depths;
    let tri_orders = &mut scratch.tri_orders;
    let surface_orders = &mut scratch.surface_orders;
    surface_orders.resize(out.surface_instances.len(), 0);
    let border_beam_orders = &mut scratch.border_beam_orders;
    border_beam_orders.resize(out.border_beam_instances.len(), 0);
    let glyph_orders = &mut scratch.glyph_orders;
    glyph_orders.resize(out.glyph_instances.len(), 0);

    let mut transparent_steps = std::mem::take(&mut out.transparent_painter_steps);
    transparent_steps.clear();
    transparent_steps.reserve(steps.len());
    let mut next_order: u32 = 0;
    let mut fully_clipped_opaque: u32 = 0;

    for &step in steps {
        match step {
            CompiledPainterStep::Geometry { start, end } => {
                let tri_start_idx = (tri_orders.len() * 3) as u32;
                let mut cursor = start as usize;
                let end_u = (end as usize).min(out.indices.len());
                while cursor + 3 <= end_u {
                    if cursor + 6 <= end_u {
                        if let Some((rmin, rmax, cmin, cmax, color_rgba8)) =
                            try_extract_opaque_solid_quad(
                                &out.vertices,
                                &out.vertex_clips,
                                &out.indices,
                                cursor,
                            )
                        {
                            let clipped_min = [rmin[0].max(cmin[0]), rmin[1].max(cmin[1])];
                            let clipped_max = [rmax[0].min(cmax[0]), rmax[1].min(cmax[1])];
                            let order = next_order;
                            next_order = next_order.saturating_add(1);
                            if clipped_max[0] > clipped_min[0] && clipped_max[1] > clipped_min[1] {
                                opaque_records.push(OpaqueQuadRecord {
                                    order,
                                    min: clipped_min,
                                    max: clipped_max,
                                    color_rgba8,
                                    src_index_pos: Some(cursor as u32),
                                    src_surface_idx: None,
                                });
                            } else {
                                fully_clipped_opaque = fully_clipped_opaque.saturating_add(1);
                            }
                            opaque_solid_depths.push((cursor as u32, order));
                            cursor += 6;
                            continue;
                        }
                        if let Some((in_min, in_max, color_rgba8)) =
                            try_extract_opaque_rounded_inscribed_quad(
                                &out.vertices,
                                &out.vertex_clips,
                                &out.vertex_data,
                                &out.indices,
                                &out.effect_params,
                                cursor,
                            )
                        {
                            let order = next_order;
                            next_order = next_order.saturating_add(1);
                            opaque_records.push(OpaqueQuadRecord {
                                order,
                                min: in_min,
                                max: in_max,
                                color_rgba8,
                                src_index_pos: Some(cursor as u32),
                                src_surface_idx: None,
                            });
                            // Keep both triangles of the rounded quad in Pass 2 at the same
                            // `order` (`CompareFunction::LessEqual`) so SDF corners & AA fringe
                            // render seamlessly without self-occlusion.
                            tri_orders.push((
                                out.indices[cursor],
                                out.indices[cursor + 1],
                                out.indices[cursor + 2],
                                order,
                            ));
                            tri_orders.push((
                                out.indices[cursor + 3],
                                out.indices[cursor + 4],
                                out.indices[cursor + 5],
                                order,
                            ));
                            cursor += 6;
                            continue;
                        }
                    }
                    let i0 = out.indices[cursor];
                    let i1 = out.indices[cursor + 1];
                    let i2 = out.indices[cursor + 2];
                    let order = next_order;
                    next_order = next_order.saturating_add(1);
                    tri_orders.push((i0, i1, i2, order));
                    cursor += 3;
                }
                let tri_end_idx = (tri_orders.len() * 3) as u32;
                if tri_end_idx > tri_start_idx {
                    match transparent_steps.last_mut() {
                        Some(CompiledPainterStep::Geometry { end, .. })
                            if *end == tri_start_idx =>
                        {
                            *end = tri_end_idx;
                        }
                        _ => transparent_steps.push(CompiledPainterStep::Geometry {
                            start: tri_start_idx,
                            end: tri_end_idx,
                        }),
                    }
                }
            }
            CompiledPainterStep::Surface { start, end } => {
                let s0 = start as usize;
                let s1 = (end as usize).min(surface_orders.len());
                for idx in s0..s1 {
                    let order = next_order;
                    next_order = next_order.saturating_add(1);
                    surface_orders[idx] = order;
                    let clip = out.surface_clips.get(idx).copied().flatten();
                    if let Some((in_min, in_max, color_rgba8)) =
                        try_extract_opaque_surface_inscribed_quad(&out.surface_instances[idx], clip)
                    {
                        opaque_records.push(OpaqueQuadRecord {
                            order,
                            min: in_min,
                            max: in_max,
                            color_rgba8,
                            src_index_pos: None,
                            src_surface_idx: Some(idx as u32),
                        });
                    }
                }
                if s1 > s0 {
                    let s_start = s0 as u32;
                    let s_end = s1 as u32;
                    match transparent_steps.last_mut() {
                        Some(CompiledPainterStep::Surface { end, .. }) if *end == s_start => {
                            *end = s_end;
                        }
                        _ => transparent_steps.push(CompiledPainterStep::Surface {
                            start: s_start,
                            end: s_end,
                        }),
                    }
                }
            }
            CompiledPainterStep::BorderBeam { start, end } => {
                let b0 = start as usize;
                let b1 = (end as usize).min(border_beam_orders.len());
                for slot in &mut border_beam_orders[b0..b1] {
                    *slot = next_order;
                    next_order = next_order.saturating_add(1);
                }
                if b1 > b0 {
                    let b_start = b0 as u32;
                    let b_end = b1 as u32;
                    match transparent_steps.last_mut() {
                        Some(CompiledPainterStep::BorderBeam { end, .. }) if *end == b_start => {
                            *end = b_end;
                        }
                        _ => transparent_steps.push(CompiledPainterStep::BorderBeam {
                            start: b_start,
                            end: b_end,
                        }),
                    }
                }
            }
            CompiledPainterStep::Glyph { start, end } => {
                let g0 = start as usize;
                let g1 = (end as usize).min(glyph_orders.len());
                for slot in &mut glyph_orders[g0..g1] {
                    *slot = next_order;
                    next_order = next_order.saturating_add(1);
                }
                if g1 > g0 {
                    let g_start = g0 as u32;
                    let g_end = g1 as u32;
                    match transparent_steps.last_mut() {
                        Some(CompiledPainterStep::Glyph { end, .. }) if *end == g_start => {
                            *end = g_end;
                        }
                        _ => transparent_steps.push(CompiledPainterStep::Glyph {
                            start: g_start,
                            end: g_end,
                        }),
                    }
                }
            }
        }
    }
    out.transparent_painter_steps = transparent_steps;

    let total_orders = next_order.max(1);

    out.transparent_indices.clear();
    out.transparent_indices.reserve(tri_orders.len() * 3);
    for &(i0, i1, i2, order) in tri_orders.iter() {
        let z = order_to_depth(order, total_orders);
        for &vi in &[i0 as usize, i1 as usize, i2 as usize] {
            if let Some(v) = out.vertices.get_mut(vi) {
                v.depth = z;
            }
        }
        out.transparent_indices.push(i0);
        out.transparent_indices.push(i1);
        out.transparent_indices.push(i2);
    }

    out.surface_depths.clear();
    out.surface_depths.reserve(surface_orders.len());
    for &order in surface_orders.iter() {
        out.surface_depths.push(order_to_depth(order, total_orders));
    }

    out.border_beam_depths.clear();
    out.border_beam_depths.reserve(border_beam_orders.len());
    for &order in border_beam_orders.iter() {
        out.border_beam_depths.push(order_to_depth(order, total_orders));
    }

    out.glyph_depths.clear();
    out.glyph_depths.reserve(glyph_orders.len());
    for &order in glyph_orders.iter() {
        out.glyph_depths.push(order_to_depth(order, total_orders));
    }

    // Also stamp exact depth on vertices of culled opaque solid quads so segmented
    // `main_rt` passes drawing `out.indices[start..end]` under `CompareFunction::LessEqual`
    // never leave them at default `depth = 0.0`.
    for &(cursor, order) in opaque_solid_depths.iter() {
        let z = order_to_depth(order, total_orders);
        let c = cursor as usize;
        if let Some(slice) = out.indices.get(c..c + 6) {
            for &vi in slice {
                if let Some(v) = out.vertices.get_mut(vi as usize) {
                    v.depth = z;
                }
            }
        }
    }

    // `opaque_records` is pushed in strictly monotonic ascending `order`, so iterating in
    // reverse yields exact front-to-back order in O(K) without an O(K log K) sort.
    out.opaque_vertices.clear();
    out.opaque_indices.clear();
    out.effect_segments.clear();
    out.opaque_vertices.reserve(opaque_records.len() * 4);
    out.opaque_indices.reserve(opaque_records.len() * 6);
    for rec in opaque_records.iter().rev() {
        let z = order_to_depth(rec.order, total_orders);
        let mk = |pos: [f32; 2]| GpuVertex {
            position: pos,
            uv: [0.0, 0.0],
            color_rgba8: rec.color_rgba8,
            mode: 0.0,
            depth: z,
            data_idx: 0,
            clip_idx: 0,
            transform_id: 0,
        };
        out.opaque_vertices.push(mk([rec.min[0], rec.min[1]]));
        out.opaque_vertices.push(mk([rec.max[0], rec.min[1]]));
        out.opaque_vertices.push(mk([rec.max[0], rec.max[1]]));
        out.opaque_vertices.push(mk([rec.min[0], rec.max[1]]));
    }

    if out.effect_steps.is_empty() {
        for rec_idx in 0..opaque_records.len() {
            let base = (rec_idx * 4) as u32;
            out.opaque_indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
        }
    } else {
        // Coalesce contiguous barrier-free `effect_steps` sharing the same render target
        // (`main_rt` vs `filter_src`), and bucket each `main_rt` segment's own opaque quads
        // front-to-back into `out.opaque_indices` so Pass 1 never occludes pixels captured by
        // a later `CaptureBackdrop` barrier.
        let mut filter_depth: u32 = 0;
        let mut seg_start: Option<usize> = None;
        let mut seg_is_filter = false;
        let mut seg_idx_ranges: Vec<(u32, u32)> = Vec::new();
        let mut seg_surf_ranges: Vec<(u32, u32)> = Vec::new();

        let flush_seg = |step_end: usize,
                         seg_start: &mut Option<usize>,
                         seg_is_filter: bool,
                         seg_idx_ranges: &mut Vec<(u32, u32)>,
                         seg_surf_ranges: &mut Vec<(u32, u32)>,
                         opaque_records: &[OpaqueQuadRecord],
                         opaque_indices: &mut Vec<u32>,
                         effect_segments: &mut Vec<EffectSegment>| {
            let Some(start) = seg_start.take() else {
                seg_idx_ranges.clear();
                seg_surf_ranges.clear();
                return;
            };
            let op_start = opaque_indices.len() as u32;
            if !seg_is_filter && (!seg_idx_ranges.is_empty() || !seg_surf_ranges.is_empty()) {
                // `opaque_vertices` was populated in reverse `opaque_records` order (front-to-back).
                for (rec_idx, rec) in opaque_records.iter().rev().enumerate() {
                    let belongs = match (rec.src_index_pos, rec.src_surface_idx) {
                        (Some(pos), _) => seg_idx_ranges
                            .iter()
                            .any(|&(s, e)| pos >= s && pos < e),
                        (_, Some(sidx)) => seg_surf_ranges
                            .iter()
                            .any(|&(s, e)| sidx >= s && sidx < e),
                        _ => false,
                    };
                    if belongs {
                        let base = (rec_idx * 4) as u32;
                        opaque_indices.extend_from_slice(&[
                            base,
                            base + 1,
                            base + 2,
                            base,
                            base + 2,
                            base + 3,
                        ]);
                    }
                }
            }
            let op_end = opaque_indices.len() as u32;
            effect_segments.push(EffectSegment {
                step_range: start..step_end,
                is_filter: seg_is_filter,
                opaque_range: op_start..op_end,
            });
            seg_idx_ranges.clear();
            seg_surf_ranges.clear();
        };

        for (step_idx, step) in out.effect_steps.iter().enumerate() {
            match *step {
                CompiledEffectStep::BeginFilter { .. } => {
                    flush_seg(
                        step_idx,
                        &mut seg_start,
                        seg_is_filter,
                        &mut seg_idx_ranges,
                        &mut seg_surf_ranges,
                        &opaque_records,
                        &mut out.opaque_indices,
                        &mut out.effect_segments,
                    );
                    filter_depth = filter_depth.saturating_add(1);
                }
                CompiledEffectStep::EndFilter { .. } => {
                    flush_seg(
                        step_idx,
                        &mut seg_start,
                        seg_is_filter,
                        &mut seg_idx_ranges,
                        &mut seg_surf_ranges,
                        &opaque_records,
                        &mut out.opaque_indices,
                        &mut out.effect_segments,
                    );
                    filter_depth = filter_depth.saturating_sub(1);
                }
                CompiledEffectStep::CaptureBackdrop { .. } => {
                    flush_seg(
                        step_idx,
                        &mut seg_start,
                        seg_is_filter,
                        &mut seg_idx_ranges,
                        &mut seg_surf_ranges,
                        &opaque_records,
                        &mut out.opaque_indices,
                        &mut out.effect_segments,
                    );
                }
                CompiledEffectStep::Draw { start, end }
                | CompiledEffectStep::BackdropDraw { start, end } => {
                    if end > start {
                        let is_f = filter_depth > 0;
                        if seg_start.is_none() {
                            seg_start = Some(step_idx);
                            seg_is_filter = is_f;
                        }
                        if !is_f {
                            seg_idx_ranges.push((start, end));
                        }
                    }
                }
                CompiledEffectStep::Surface { start, end } => {
                    if end > start {
                        let is_f = filter_depth > 0;
                        if seg_start.is_none() {
                            seg_start = Some(step_idx);
                            seg_is_filter = is_f;
                        }
                        if !is_f {
                            seg_surf_ranges.push((start, end));
                        }
                    }
                }
                CompiledEffectStep::BorderBeam { start, end }
                | CompiledEffectStep::Glyph { start, end } => {
                    if end > start && seg_start.is_none() {
                        seg_start = Some(step_idx);
                        seg_is_filter = filter_depth > 0;
                    }
                }
            }
        }
        flush_seg(
            out.effect_steps.len(),
            &mut seg_start,
            seg_is_filter,
            &mut seg_idx_ranges,
            &mut seg_surf_ranges,
            &opaque_records,
            &mut out.opaque_indices,
            &mut out.effect_segments,
        );
    }

    let emitted_opaque_quads = if out.effect_steps.is_empty() {
        opaque_records.len() as u32
    } else {
        (out.opaque_indices.len() / 6) as u32
    };
    out.early_z_stats = EarlyZStats {
        total_orders: next_order,
        opaque_quad_count: emitted_opaque_quads,
        transparent_index_count: out.transparent_indices.len() as u32,
        surface_count: out.surface_depths.len() as u32,
        border_beam_count: out.border_beam_depths.len() as u32,
        fully_clipped_opaque_quads: fully_clipped_opaque,
        gpu_early_z_active: false,
    };
    out.early_z_scratch = scratch;
}

#[cfg(test)]
mod live_region_tests {
    use super::*;
    use cell_graphics::UiMeshBuilder;
    use math::{Color32, Rect, Vec2};

    #[test]
    fn compile_ui_mesh_collects_contiguous_live_index_ranges() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
            Some(Color32::white()),
            None,
        );
        builder.begin_live_region();
        builder.add_rect(
            Rect::from_min_max(Vec2::new(10.0, 0.0), Vec2::new(30.0, 20.0)),
            Some(Color32::from_rgb(40, 80, 120)),
            None,
        );
        builder.add_rect(
            Rect::from_min_max(Vec2::new(12.0, 2.0), Vec2::new(28.0, 18.0)),
            Some(Color32::from_rgb(80, 120, 160)),
            None,
        );
        builder.end_live_region();
        builder.add_rect(
            Rect::from_min_max(Vec2::new(30.0, 0.0), Vec2::new(40.0, 10.0)),
            Some(Color32::white()),
            None,
        );
        let compiled = compile_ui_mesh(&builder.finish());
        assert_eq!(compiled.indices.len(), 24);
        assert_eq!(compiled.live_index_ranges, vec![6..18]);
        assert!(
            compiled.effect_steps.is_empty(),
            "normal frames without barriers must keep effect_steps empty"
        );
    }

    #[test]
    fn compile_ui_mesh_splits_filter_and_backdrop_effect_steps() {
        let mut builder = UiMeshBuilder::new();
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 60.0));
        builder.add_rect(rect, Some(Color32::white()), None);
        builder.push_backdrop_snapshot(cell_graphics::UiBackdropRequest::new(1, rect, 16.0, true));
        builder.add_effect_glass_with_clip(
            rect,
            math::CornerRadii::same(12.0),
            0.7,
            0.5,
            0.6,
            0.15,
            315.0,
            None,
        );
        let id = builder
            .begin_filter_layer(rect, cell_graphics::UiFilterBlur::Uniform { radius: 8.0 })
            .unwrap();
        builder.add_rect(rect, Some(Color32::from_rgb(20, 40, 80)), None);
        builder.end_filter_layer(id);

        let compiled = compile_ui_mesh(&builder.finish());
        assert_eq!(
            compiled.effect_steps,
            vec![
                CompiledEffectStep::Draw { start: 0, end: 6 },
                CompiledEffectStep::CaptureBackdrop { request_index: 0 },
                CompiledEffectStep::BackdropDraw { start: 6, end: 12 },
                CompiledEffectStep::BeginFilter { layer_index: 0 },
                CompiledEffectStep::Draw { start: 12, end: 18 },
                CompiledEffectStep::EndFilter { layer_index: 0 },
            ]
        );
    }

    #[test]
    fn compile_ui_mesh_into_reuses_capacity_and_clears_previous_frame_data() {
        let mut scratch = CompiledUiMesh::default();

        // Large frame
        let mut large = UiMeshBuilder::new();
        for i in 0..32 {
            let x = i as f32 * 4.0;
            large.add_rect(
                Rect::from_min_max(Vec2::new(x, 0.0), Vec2::new(x + 2.0, 2.0)),
                Some(Color32::white()),
                None,
            );
        }
        large.begin_live_region();
        large.add_rect(
            Rect::from_min_max(Vec2::new(0.0, 10.0), Vec2::new(10.0, 20.0)),
            Some(Color32::from_rgb(10, 20, 30)),
            None,
        );
        large.end_live_region();
        compile_ui_mesh_into(&large.finish(), &mut scratch);
        let cap_v = scratch.vertices.capacity();
        let cap_i = scratch.indices.capacity();
        assert_eq!(scratch.live_index_ranges.len(), 1);
        assert!(cap_v >= 33 * 4);

        // Empty frame clears everything without dropping capacity
        compile_ui_mesh_into(&UiMeshBuilder::new().finish(), &mut scratch);
        assert!(scratch.vertices.is_empty());
        assert!(scratch.indices.is_empty());
        assert!(scratch.live_index_ranges.is_empty());
        assert!(scratch.effect_steps.is_empty());
        assert!(scratch.effect_segments.is_empty());
        assert_eq!(scratch.paint_range_count, 0);
        assert_eq!(scratch.vertices.capacity(), cap_v);
        assert_eq!(scratch.indices.capacity(), cap_i);

        // Small frame reuses the exact same buffers
        let mut small = UiMeshBuilder::new();
        small.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 8.0)),
            Some(Color32::white()),
            None,
        );
        compile_ui_mesh_into(&small.finish(), &mut scratch);
        assert_eq!(scratch.vertices.len(), 4);
        assert_eq!(scratch.indices.len(), 6);
        assert!(scratch.live_index_ranges.is_empty());
        assert_eq!(scratch.vertices.capacity(), cap_v);
        assert_eq!(scratch.indices.capacity(), cap_i);
    }

    #[test]
    fn fifty_contiguous_surfaces_batch_into_single_instanced_draw_call() {
        let mut builder = UiMeshBuilder::new();
        for i in 0..50 {
            let mut inst = cell_graphics::SurfaceInstance::default();
            let x = (i % 10) as f32 * 80.0 + 40.0;
            let y = (i / 10) as f32 * 80.0 + 40.0;
            inst.rect = [x, y, 64.0, 64.0];
            inst.corner_radii = [12.0, 12.0, 12.0, 12.0];
            inst.fill_color = [0.12, 0.14, 0.18, 1.0];
            builder.push_surface_instance(inst, None);
        }
        let mesh = builder.finish();
        let compiled = compile_ui_mesh(&mesh);

        assert_eq!(compiled.surface_instances.len(), 50);
        assert_eq!(
            compiled.painter_steps,
            vec![CompiledPainterStep::Surface { start: 0, end: 50 }],
            "50 contiguous Surface instances must merge into 1 instanced draw call"
        );
        assert!(
            compiled.filter_layers.is_empty(),
            "Surface rendering must allocate 0 offscreen filter/blur RTs"
        );
        assert!(
            compiled.backdrop_requests.is_empty(),
            "Surface rendering must allocate 0 backdrop RTs"
        );
    }

    #[test]
    fn order_to_depth_is_strictly_monotonic_across_nested_ui_hierarchy() {
        let total = 10_000u32;
        let mut prev_z = 1.0_f32;
        for order in 0..total {
            let z = order_to_depth(order, total);
            assert!(z > 0.0 && z < 1.0, "depth must stay in (0, 1), got {z}");
            assert!(
                z < prev_z,
                "order {order} depth {z} must be strictly closer (<) than previous {prev_z}"
            );
            prev_z = z;
        }
        let z_parent = order_to_depth(0, 4);
        let z_child_a = order_to_depth(1, 4);
        let z_grandchild = order_to_depth(2, 4);
        let z_child_b = order_to_depth(3, 4);
        assert!(z_child_b < z_grandchild && z_grandchild < z_child_a && z_child_a < z_parent);
    }

    #[test]
    fn opaque_and_transparent_bucketing_routes_solid_quads_front_to_back_and_keeps_translucent_in_pass2() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect_with_clip(
            Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(400.0, 300.0)),
            Some(Color32::from_rgb(20, 24, 30)),
            None,
            None,
        );
        builder.add_rect_with_clip(
            Rect::from_min_max(Vec2::new(50.0, 50.0), Vec2::new(250.0, 200.0)),
            Some(Color32::from_rgba_unmultiplied(40, 80, 160, 128)),
            None,
            None,
        );
        builder.add_rect_with_clip(
            Rect::from_min_max(Vec2::new(80.0, 80.0), Vec2::new(280.0, 220.0)),
            Some(Color32::from_rgb(45, 52, 66)),
            None,
            None,
        );
        let mesh = builder.finish();
        let compiled = compile_ui_mesh(&mesh);

        assert_eq!(compiled.early_z_stats.opaque_quad_count, 2);
        assert_eq!(compiled.opaque_indices.len(), 12);
        assert_eq!(compiled.transparent_indices.len(), 6);
        let first_opaque_z = compiled.opaque_vertices[0].depth;
        let second_opaque_z = compiled.opaque_vertices[4].depth;
        assert!(
            first_opaque_z < second_opaque_z,
            "Pass 1 Opaque must submit top quad (z={first_opaque_z}) before bottom quad (z={second_opaque_z})"
        );
    }

    #[test]
    fn clipped_opaque_quads_are_truncated_on_cpu_and_fully_clipped_quads_never_write_depth() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect_with_clip(
            Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(200.0, 200.0)),
            Some(Color32::from_rgb(30, 35, 45)),
            None,
            Some(Rect::from_min_max(Vec2::new(50.0, 40.0), Vec2::new(150.0, 120.0))),
        );
        builder.add_rect_with_clip(
            Rect::from_min_max(Vec2::new(300.0, 300.0), Vec2::new(400.0, 400.0)),
            Some(Color32::from_rgb(90, 95, 105)),
            None,
            None,
        );
        let mut mesh = builder.finish();
        // Simulate a solid quad lying completely outside its clip_rect (e.g. scrolled retained mesh).
        let cmin = Vec2::new(0.0, 0.0);
        let cmax = Vec2::new(100.0, 100.0);
        for v in &mut mesh.vertices[4..8] {
            v.clip_min = cmin;
            v.clip_max = cmax;
        }
        let compiled = compile_ui_mesh(&mesh);

        assert_eq!(compiled.early_z_stats.opaque_quad_count, 1);
        assert_eq!(compiled.early_z_stats.fully_clipped_opaque_quads, 1);
        assert_eq!(compiled.opaque_vertices[0].position, [50.0, 40.0]);
        assert_eq!(compiled.opaque_vertices[2].position, [150.0, 120.0]);
    }

    #[test]
    fn contiguous_border_beams_coalesce_into_single_painter_step_with_monotonic_depths() {
        let mut builder = UiMeshBuilder::new();
        builder.push_surface_instance(cell_graphics::SurfaceInstance::default(), None);
        for i in 0..4 {
            let mut beam = cell_graphics::BorderBeamInstance::default();
            beam.rect = [100.0 + i as f32 * 50.0, 100.0, 40.0, 30.0];
            builder.push_border_beam(beam);
        }
        let compiled = compile_ui_mesh(&builder.finish());

        assert_eq!(compiled.border_beam_instances.len(), 4);
        assert_eq!(compiled.early_z_stats.border_beam_count, 4);
        assert_eq!(
            compiled.painter_steps,
            vec![
                CompiledPainterStep::Surface { start: 0, end: 1 },
                CompiledPainterStep::BorderBeam { start: 0, end: 4 },
            ]
        );
        assert_eq!(compiled.border_beam_depths.len(), 4);
        assert!(compiled.border_beam_depths[0] < compiled.surface_depths[0]);
        for pair in compiled.border_beam_depths.windows(2) {
            assert!(pair[1] < pair[0]);
        }
    }

    #[test]
    fn segmented_effects_preserve_surface_and_border_beam_steps() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 200.0)),
            Some(Color32::from_rgb(20, 24, 34)),
            None,
        );
        builder.push_backdrop_snapshot(cell_graphics::UiBackdropRequest::new(
            1,
            Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(180.0, 120.0)),
            16.0,
            false,
        ));
        builder.push_surface_instance(cell_graphics::SurfaceInstance::default(), None);
        builder.push_border_beam(cell_graphics::BorderBeamInstance::default());

        let mut compiled = CompiledUiMesh::default();
        compile_ui_mesh_into(&builder.finish(), &mut compiled);
        assert!(
            compiled
                .effect_steps
                .iter()
                .any(|s| matches!(s, CompiledEffectStep::CaptureBackdrop { .. })),
            "backdrop snapshot must trigger segmented effect_steps"
        );
        let surf_pos = compiled
            .effect_steps
            .iter()
            .position(|s| matches!(s, CompiledEffectStep::Surface { start: 0, end: 1 }))
            .expect("CompiledEffectStep::Surface must be emitted in segmented mode");
        let beam_pos = compiled
            .effect_steps
            .iter()
            .position(|s| matches!(s, CompiledEffectStep::BorderBeam { start: 0, end: 1 }))
            .expect("CompiledEffectStep::BorderBeam must be emitted in segmented mode");
        assert!(
            surf_pos < beam_pos,
            "Surface step must precede BorderBeam step in segmented effect_steps"
        );
    }

    #[test]
    fn segmented_effects_coalesce_passes_and_isolate_opaque_quads_per_segment() {
        let mut builder = UiMeshBuilder::new();
        // Segment 0 (before CaptureBackdrop): opaque bg rect + opaque Surface + BorderBeam
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0)),
            Some(Color32::from_rgb(16, 20, 28)),
            None,
        );
        let mut bg_surf = cell_graphics::SurfaceInstance::default();
        bg_surf.rect = [200.0, 150.0, 240.0, 180.0];
        bg_surf.fill_color = [0.2, 0.25, 0.3, 1.0];
        bg_surf.corner_radii = [12.0; 4];
        bg_surf.concentric_cfg[3] = 1.0;
        builder.push_surface_instance(bg_surf, None);
        builder.push_border_beam(cell_graphics::BorderBeamInstance::default());

        // Barrier
        builder.push_backdrop_snapshot(cell_graphics::UiBackdropRequest::new(
            1,
            Rect::from_min_max(Vec2::new(100.0, 100.0), Vec2::new(500.0, 400.0)),
            16.0,
            false,
        ));

        // Segment 1 (after CaptureBackdrop): opaque foreground modal rect + Surface
        builder.add_rect(
            Rect::from_min_max(Vec2::new(150.0, 120.0), Vec2::new(450.0, 360.0)),
            Some(Color32::from_rgb(40, 48, 64)),
            None,
        );
        let mut fg_surf = cell_graphics::SurfaceInstance::default();
        fg_surf.rect = [300.0, 240.0, 120.0, 120.0];
        fg_surf.fill_color = [0.4, 0.45, 0.5, 1.0];
        fg_surf.corner_radii = [8.0; 4];
        fg_surf.concentric_cfg[3] = 1.0;
        builder.push_surface_instance(fg_surf, None);

        let mut compiled = CompiledUiMesh::default();
        compile_ui_mesh_into(&builder.finish(), &mut compiled);

        assert_eq!(
            compiled.effect_segments.len(),
            2,
            "barrier-free steps before and after CaptureBackdrop must coalesce into 2 segments"
        );
        let seg0 = &compiled.effect_segments[0];
        let seg1 = &compiled.effect_segments[1];
        assert!(!seg0.is_filter && !seg1.is_filter);
        assert_eq!(
            seg0.opaque_range.len(),
            12,
            "segment 0 must contain exactly 2 opaque quads (bg rect + bg surface)"
        );
        assert_eq!(
            seg1.opaque_range.len(),
            12,
            "segment 1 must contain exactly 2 opaque quads (fg rect + fg surface)"
        );
        // Verify segment 0 depths are strictly greater (farther) than segment 1 depths.
        let max_depth_seg1 = compiled.opaque_indices
            [seg1.opaque_range.start as usize..seg1.opaque_range.end as usize]
            .iter()
            .map(|&vi| compiled.opaque_vertices[vi as usize].depth)
            .fold(0.0_f32, f32::max);
        let min_depth_seg0 = compiled.opaque_indices
            [seg0.opaque_range.start as usize..seg0.opaque_range.end as usize]
            .iter()
            .map(|&vi| compiled.opaque_vertices[vi as usize].depth)
            .fold(1.0_f32, f32::min);
        assert!(
            min_depth_seg0 > max_depth_seg1,
            "segment 0 opaque quads must stay strictly behind segment 1 ({min_depth_seg0} vs {max_depth_seg1})"
        );
        // Also verify culled opaque solid quads received exact non-zero depth on `compiled.vertices`.
        assert!(
            compiled.vertices.iter().take(4).all(|v| v.depth > 0.0 && v.depth < 1.0),
            "culled opaque solid quad vertices must have stamped depth for LessEqual segmented draws"
        );
    }

    #[test]
    fn early_z_pass2_interleaves_surface_before_child_transparent_geometry() {
        let mut builder = UiMeshBuilder::new();
        // Opaque backdrop (goes to Pass 1)
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 300.0)),
            Some(Color32::from_rgb(16, 20, 28)),
            None,
        );
        // Surface card (Pass 2)
        builder.push_surface_instance(cell_graphics::SurfaceInstance::default(), None);
        // Semi-transparent child content / text overlay on top of Surface (Pass 2)
        builder.add_rect(
            Rect::from_min_max(Vec2::new(20.0, 20.0), Vec2::new(120.0, 60.0)),
            Some(Color32::from_rgba_unmultiplied(255, 255, 255, 180)),
            None,
        );
        // BorderBeam on top of card (Pass 2)
        builder.push_border_beam(cell_graphics::BorderBeamInstance::default());

        let mut compiled = CompiledUiMesh::default();
        compile_ui_mesh_into(&builder.finish(), &mut compiled);
        assert_eq!(compiled.early_z_stats.opaque_quad_count, 1);
        assert_eq!(
            compiled.transparent_painter_steps,
            vec![
                CompiledPainterStep::Surface { start: 0, end: 1 },
                CompiledPainterStep::Geometry { start: 0, end: 6 },
                CompiledPainterStep::BorderBeam { start: 0, end: 1 },
            ],
            "Pass 2 must strictly interleave Surface -> child Geometry -> BorderBeam in painter order"
        );
    }

    #[test]
    fn degenerate_diagonal_polyline_core_is_never_extracted_as_opaque_quad() {
        let mut builder = UiMeshBuilder::new();
        let stroke = math::Stroke::new(1.8, Color32::from_rgb(148, 163, 184));
        // FloatingWindow collapse chevron (V)
        builder.add_polyline_with_clip(
            &[
                Vec2::new(15.5, 17.75),
                Vec2::new(20.0, 22.25),
                Vec2::new(24.5, 17.75),
            ],
            stroke,
            false,
            None,
        );
        // FloatingWindow close icon (X)
        builder.add_polyline_with_clip(
            &[Vec2::new(100.0, 16.0), Vec2::new(108.0, 24.0)],
            stroke,
            false,
            None,
        );
        builder.add_polyline_with_clip(
            &[Vec2::new(108.0, 16.0), Vec2::new(100.0, 24.0)],
            stroke,
            false,
            None,
        );
        let compiled = compile_ui_mesh(&builder.finish());
        assert_eq!(
            compiled.early_z_stats.opaque_quad_count, 0,
            "thin opaque polylines must never be turned into solid axis-aligned opaque quads"
        );
        assert!(
            !compiled.transparent_indices.is_empty(),
            "polyline triangles must stay in transparent Pass 2"
        );
    }

    fn make_opaque_surface(cx: f32, cy: f32, half_w: f32, half_h: f32, radius: f32) -> cell_graphics::SurfaceInstance {
        let mut inst = cell_graphics::SurfaceInstance::default();
        inst.rect = [cx, cy, half_w, half_h];
        inst.corner_radii = [radius; 4];
        inst.fill_color = [0.12, 0.15, 0.22, 1.0];
        inst.concentric_cfg = [0.0, 0.0, 0.0, 1.0]; // opacity_mul = 1.0
        inst
    }

    #[test]
    fn opaque_surface_and_rounded_frame_emit_inscribed_pass1_quads() {
        let mut builder = UiMeshBuilder::new();

        // 1. Opaque Surface with outer shadow + outer glow + squircle (all outside interior)
        let mut surf = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 16.0);
        surf.shape_cfg = [0.6, 1.0, 0.0, 0.0]; // squircle=0.6, 1px Inside stroke
        surf.shadow_offset = [0.0, 8.0, 24.0, 0.45];
        surf.outer_glow = [0.3, 0.6, 1.0, 0.5];
        surf.edge_cfg = [12.0, 0.0, 0.0, 0.0]; // glow_radius=12, glass_frost=0
        builder.push_surface_instance(surf, None);

        // Child semi-transparent overlay drawn AFTER Surface
        builder.add_rect(
            Rect::from_min_max(Vec2::new(100.0, 100.0), Vec2::new(260.0, 140.0)),
            Some(Color32::from_rgba_unmultiplied(255, 255, 255, 180)),
            None,
        );

        // 2. Opaque uniform analytic rounded Frame (radius = 12)
        builder.add_analytic_rounded_rect_with_clip(
            Rect::from_min_max(Vec2::new(400.0, 50.0), Vec2::new(640.0, 210.0)),
            12.0,
            1.0,
            Some(Color32::from_rgb(30, 36, 48)),
            None,
            None,
        );

        // 3. Opaque 4-corner effect rounded Frame (radii = [16, 12, 8, 4])
        builder.add_effect_rounded_rect_with_clip(
            Rect::from_min_max(Vec2::new(400.0, 240.0), Vec2::new(640.0, 400.0)),
            math::CornerRadii {
                top_left: 16.0,
                top_right: 12.0,
                bottom_right: 8.0,
                bottom_left: 4.0,
            },
            1.0,
            Some(Color32::from_rgb(40, 46, 60)),
            None,
            None,
        );

        let compiled = compile_ui_mesh(&builder.finish());
        assert_eq!(
            compiled.early_z_stats.opaque_quad_count, 3,
            "opaque Surface, uniform analytic rounded Frame, and 4-corner effect rounded Frame must all emit Pass 1 inscribed quads"
        );
        assert_eq!(compiled.opaque_vertices.len(), 12);
        assert_eq!(compiled.opaque_indices.len(), 18);

        // Pass 1 is sorted front-to-back: quad 0 = 4-corner Frame, quad 1 = uniform Frame, quad 2 = Surface.
        let surf_q = &compiled.opaque_vertices[8..12];
        // Surface rect is [50..350, 50..250], radius=16, edge_margin=3.0 => inset=19.0 => [69..331, 69..231]
        assert!((surf_q[0].position[0] - 69.0).abs() < 1e-3);
        assert!((surf_q[0].position[1] - 69.0).abs() < 1e-3);
        assert!((surf_q[2].position[0] - 331.0).abs() < 1e-3);
        assert!((surf_q[2].position[1] - 231.0).abs() < 1e-3);
        // Surface Pass 1 quad shares exact depth with Surface Pass 2 (LessEqual => zero self-occlusion)
        assert_eq!(surf_q[0].depth, compiled.surface_depths[0]);

        // Uniform rounded Frame rect is [400..640, 50..210], radius=12 => inset=12 => [412..628, 62..198]
        let frame_q = &compiled.opaque_vertices[4..8];
        assert!((frame_q[0].position[0] - 412.0).abs() < 1e-3);
        assert!((frame_q[0].position[1] - 62.0).abs() < 1e-3);
        assert!((frame_q[2].position[0] - 628.0).abs() < 1e-3);
        assert!((frame_q[2].position[1] - 198.0).abs() < 1e-3);

        // Child semi-transparent overlay (first transparent geometry) has strictly smaller depth than Surface
        let child_first_vert = compiled.vertices[compiled.transparent_indices[0] as usize];
        assert!(
            child_first_vert.depth < compiled.surface_depths[0],
            "child widget drawn after Surface must have smaller depth so Pass 1 never occludes it"
        );
        // Both rounded Frames remain in transparent Pass 2 so their SDF corners & AA edges still render
        assert!(
            compiled.transparent_indices.len() >= 18,
            "rounded Frames must remain in Pass 2 alongside child geometry"
        );
    }

    #[test]
    fn translucent_optical_and_small_panels_never_write_pass1_depth() {
        let mut builder = UiMeshBuilder::new();

        // Translucent fill Surface
        let mut s_alpha = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
        s_alpha.fill_color[3] = 0.85;
        builder.push_surface_instance(s_alpha, None);

        // Reduced node opacity Surface
        let mut s_op = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
        s_op.concentric_cfg[3] = 0.9;
        builder.push_surface_instance(s_op, None);

        // Glass frost Surface
        let mut s_glass = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
        s_glass.edge_cfg[3] = 0.35;
        builder.push_surface_instance(s_glass, None);

        // Gradient fill Surface
        let mut s_grad = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
        s_grad.surface_fx[1] = 0.25;
        builder.push_surface_instance(s_grad, None);

        // Pointer highlight Surface
        let mut s_ptr = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
        s_ptr.pointer_cfg[2] = 0.4;
        builder.push_surface_instance(s_ptr, None);

        // Soft-UI inset Surface
        let mut s_inset = make_opaque_surface(200.0, 150.0, 150.0, 100.0, 12.0);
        s_inset.focus_ring_geom[2] = 0.5;
        builder.push_surface_instance(s_inset, None);

        // Tiny pill Surface (inscribed width < 24px)
        let s_tiny = make_opaque_surface(50.0, 50.0, 20.0, 12.0, 8.0);
        builder.push_surface_instance(s_tiny, None);

        // Translucent rounded Frame
        builder.add_analytic_rounded_rect_with_clip(
            Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(200.0, 150.0)),
            12.0,
            1.0,
            Some(Color32::from_rgba_unmultiplied(30, 36, 48, 220)),
            None,
            None,
        );

        // Tiny rounded Frame (inscribed height < 24px)
        builder.add_analytic_rounded_rect_with_clip(
            Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(80.0, 30.0)),
            8.0,
            1.0,
            Some(Color32::from_rgb(30, 36, 48)),
            None,
            None,
        );

        let compiled = compile_ui_mesh(&builder.finish());
        assert_eq!(
            compiled.early_z_stats.opaque_quad_count, 0,
            "translucent, frosted, gradient, pointer-lit, soft-inset, and tiny panels must never write Pass 1 depth"
        );
    }

    #[test]
    fn inscribed_quad_strictly_respects_clip_rect() {
        let mut builder = UiMeshBuilder::new();
        let surf = make_opaque_surface(200.0, 150.0, 200.0, 150.0, 10.0);
        // Clipped to [50..150, 60..140] (100x80 >= 24x24) -> accepted and clamped
        builder.push_surface_instance(surf, Some([50.0, 60.0, 150.0, 140.0]));
        // Clipped to thin strip [50..62, 60..140] (12x80 < 24px wide) -> rejected
        builder.push_surface_instance(surf, Some([50.0, 60.0, 62.0, 140.0]));

        let compiled = compile_ui_mesh(&builder.finish());
        assert_eq!(compiled.early_z_stats.opaque_quad_count, 1);
        let q = &compiled.opaque_vertices[0..4];
        assert_eq!(q[0].position, [50.0, 60.0]);
        assert_eq!(q[2].position, [150.0, 140.0]);
    }
}
