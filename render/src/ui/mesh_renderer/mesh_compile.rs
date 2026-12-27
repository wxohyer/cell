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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CompiledPainterStep {
    /// Ordinary triangle index slice `indices[start..end]`.
    Geometry { start: u32, end: u32 },
    /// Contiguous instanced `Surface` slice `surface_instances[start..end]`.
    Surface { start: u32, end: u32 },
}

#[derive(Default)]
pub(crate) struct CompiledUiMesh {
    pub(crate) vertices: Vec<GpuVertex>,
    pub(crate) indices: Vec<u32>,
    pub(crate) effect_params: Vec<[f32; 4]>,
    pub(super) filter_layers: Vec<cell_graphics::UiFilterLayer>,
    pub(super) backdrop_requests: Vec<cell_graphics::UiBackdropRequest>,
    pub(super) effect_steps: Vec<CompiledEffectStep>,
    pub(super) primitive_ranges: Vec<UiPrimitiveRange>,
    pub(super) live_index_ranges: Vec<Range<u32>>,
    pub(super) surface_instances: Vec<cell_graphics::SurfaceInstance>,
    pub(super) surface_clips: Vec<Option<[f32; 4]>>,
    pub(super) painter_steps: Vec<CompiledPainterStep>,
    pub(super) paint_range_count: usize,
}

impl CompiledUiMesh {
    /// Clears all compiled buffers while keeping heap capacity for steady-state reuse.
    pub(crate) fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.effect_params.clear();
        self.filter_layers.clear();
        self.backdrop_requests.clear();
        self.effect_steps.clear();
        self.primitive_ranges.clear();
        self.live_index_ranges.clear();
        self.surface_instances.clear();
        self.surface_clips.clear();
        self.painter_steps.clear();
        self.paint_range_count = 0;
    }

    /// Guards against a single pathological frame pinning huge scratch allocations forever.
    pub(crate) fn shrink_if_oversized(&mut self) {
        fn trim<T>(buf: &mut Vec<T>, cap_limit: usize) {
            if buf.capacity() > cap_limit {
                buf.shrink_to(cap_limit);
            }
        }
        trim(&mut self.vertices, 1_048_576);
        trim(&mut self.indices, 2_097_152);
        trim(&mut self.effect_params, 262_144);
        trim(&mut self.filter_layers, 4_096);
        trim(&mut self.backdrop_requests, 4_096);
        trim(&mut self.effect_steps, 16_384);
        trim(&mut self.primitive_ranges, 65_536);
        trim(&mut self.live_index_ranges, 4_096);
        trim(&mut self.surface_instances, 4_096);
        trim(&mut self.surface_clips, 4_096);
        trim(&mut self.painter_steps, 4_096);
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
        mesh.vertices.len() + mesh.glyphs.len() * 4,
        mesh.indices.len() + mesh.glyphs.len() * 6,
        mesh.effect_params.len() * 4,
        mesh.filter_layers.len(),
        mesh.backdrop_requests.len(),
        mesh.primitive_ranges().len(),
    );
    let track_steps = !mesh.filter_layers.is_empty() || !mesh.backdrop_requests.is_empty();
    append_compiled_ui_mesh(out, mesh, 0, 0, track_steps);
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
        base.vertices.len()
            + base.glyphs.len() * 4
            + overlay.vertices.len()
            + overlay.glyphs.len() * 4,
        base.indices.len()
            + base.glyphs.len() * 6
            + overlay.indices.len()
            + overlay.glyphs.len() * 6,
        (base.effect_params.len() + overlay.effect_params.len()) * 4,
        base.filter_layers.len() + overlay.filter_layers.len(),
        base.backdrop_requests.len() + overlay.backdrop_requests.len(),
        base.primitive_ranges().len() + overlay.primitive_ranges().len(),
    );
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
    let vertex_offset = out.vertices.len() as u32;
    let index_offset = out.indices.len() as u32;
    let shift_images = image_base > 0 && !mesh.paint_images.is_empty();
    let shift_effects = effect_base > 0 && !mesh.effect_params.is_empty();
    for mut vertex in mesh.vertices.iter().copied() {
        if shift_images && cell_graphics::paint_image::prepared_image_mode(vertex.mode) {
            vertex.data[0] += image_base as f32;
        } else if shift_effects && cell_graphics::is_effect_param_mode(vertex.mode) {
            vertex.data[0] += effect_base as f32;
        }
        out.vertices.push(GpuVertex::from_geometry(vertex));
    }

    let glyph_vertex_base = out.vertices.len() as u32;
    let geometry_index_count = mesh.indices.len() as u32;
    for glyph in &mesh.glyphs {
        let min = glyph.min;
        let max = glyph.max;
        let color = glyph.color;
        let clip_min = glyph.clip_min;
        let clip_max = glyph.clip_max;
        let clip_radius = glyph.clip_radius;
        out.vertices.extend_from_slice(&[
            GpuVertex::textured(min, color, glyph.uv_min, clip_min, clip_max, clip_radius),
            GpuVertex::textured(
                Vec2::new(max.x, min.y),
                color,
                Vec2::new(glyph.uv_max.x, glyph.uv_min.y),
                clip_min,
                clip_max,
                clip_radius,
            ),
            GpuVertex::textured(max, color, glyph.uv_max, clip_min, clip_max, clip_radius),
            GpuVertex::textured(
                Vec2::new(min.x, max.y),
                color,
                Vec2::new(glyph.uv_min.x, glyph.uv_max.y),
                clip_min,
                clip_max,
                clip_radius,
            ),
        ]);
    }

    if mesh.draw_ranges().is_empty() {
        out.indices
            .extend(mesh.indices.iter().map(|index| index + vertex_offset));
        append_glyph_indices(
            &mut out.indices,
            glyph_vertex_base,
            0,
            mesh.glyphs.len() as u32,
        );
        if mesh.primitive_ranges().is_empty() {
            let count = out.indices.len() as u32 - index_offset;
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
            let glyph_count = mesh.glyphs.len() as u32 * 6;
            if glyph_count > 0 {
                out.primitive_ranges.push(UiPrimitiveRange {
                    kind: UiPrimitiveKind::Fill,
                    index_start: index_offset + geometry_index_count,
                    index_count: glyph_count,
                });
            }
        }
        out.paint_range_count += 1;
        if track_steps {
            let end = out.indices.len() as u32;
            push_effect_draw_step(&mut out.effect_steps, index_offset, end, false);
        }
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
                let source_count = draw.count * 6;
                append_glyph_indices(&mut out.indices, glyph_vertex_base, draw.start, draw.count);
                out.primitive_ranges.push(UiPrimitiveRange {
                    kind: UiPrimitiveKind::Fill,
                    index_start: output_start,
                    index_count: source_count,
                });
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
                    for entry in slice {
                        out.surface_instances.push(entry.instance);
                        out.surface_clips.push(entry.clip_rect);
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

pub(super) fn append_glyph_indices(
    indices: &mut Vec<u32>,
    geometry_vertex_count: u32,
    glyph_start: u32,
    glyph_count: u32,
) {
    for glyph in glyph_start..glyph_start + glyph_count {
        let base = geometry_vertex_count + glyph * 4;
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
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
    }
}

pub(super) fn write_buffer_delta<T: Pod + PartialEq + Copy>(
    ctx: &RenderContext,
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
    ctx.queue().write_buffer(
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
}
