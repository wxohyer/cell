//! UI 网格编译、字形索引展开、渲染计划统计与缓冲增量写入工具。

use super::*;

pub(crate) struct CompiledUiMesh {
    pub(crate) vertices: Vec<GpuVertex>,
    pub(crate) indices: Vec<u32>,
    pub(super) primitive_ranges: Vec<UiPrimitiveRange>,
    pub(super) live_index_ranges: Vec<Range<u32>>,
    pub(super) paint_range_count: usize,
}

/// Converts EUI's retained geometry/glyph storage into one painter-ordered GPU stream.
///
/// Geometry and glyphs share the same pipeline and bind groups. Their CPU storage is
/// separate only for retained text/export APIs, so alternating paint ranges must not
/// become alternating GPU draw calls. Reordering indices preserves alpha composition
/// while allowing the normal render path to submit one batch.
pub(crate) fn compile_ui_mesh(mesh: &UiMesh) -> CompiledUiMesh {
    let mut out = CompiledUiMesh {
        vertices: Vec::with_capacity(mesh.vertices.len() + mesh.glyphs.len() * 4),
        indices: Vec::with_capacity(mesh.indices.len() + mesh.glyphs.len() * 6),
        primitive_ranges: Vec::with_capacity(mesh.primitive_ranges().len()),
        live_index_ranges: Vec::new(),
        paint_range_count: 0,
    };
    append_compiled_ui_mesh(&mut out, mesh, 0);
    out
}

/// Compiles a split `(base, overlay)` mesh pair directly into one painter-ordered
/// GPU stream without cloning `base` into a combined CPU `UiMesh`.
pub(crate) fn compile_ui_mesh_pair(base: &UiMesh, overlay: &UiMesh) -> CompiledUiMesh {
    let mut out = CompiledUiMesh {
        vertices: Vec::with_capacity(
            base.vertices.len()
                + base.glyphs.len() * 4
                + overlay.vertices.len()
                + overlay.glyphs.len() * 4,
        ),
        indices: Vec::with_capacity(
            base.indices.len()
                + base.glyphs.len() * 6
                + overlay.indices.len()
                + overlay.glyphs.len() * 6,
        ),
        primitive_ranges: Vec::with_capacity(
            base.primitive_ranges().len() + overlay.primitive_ranges().len(),
        ),
        live_index_ranges: Vec::new(),
        paint_range_count: 0,
    };
    append_compiled_ui_mesh(&mut out, base, 0);
    append_compiled_ui_mesh(&mut out, overlay, base.paint_images.len());
    out
}

fn append_compiled_ui_mesh(out: &mut CompiledUiMesh, mesh: &UiMesh, image_base: usize) {
    if mesh.is_empty() {
        return;
    }
    let vertex_offset = out.vertices.len() as u32;
    let index_offset = out.indices.len() as u32;
    let shift_images = image_base > 0 && !mesh.paint_images.is_empty();
    for mut vertex in mesh.vertices.iter().copied() {
        if shift_images && cell_graphics::paint_image::prepared_image_mode(vertex.mode) {
            vertex.data[0] += image_base as f32;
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
        }
        let output_end = out.indices.len() as u32;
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
    }
}
