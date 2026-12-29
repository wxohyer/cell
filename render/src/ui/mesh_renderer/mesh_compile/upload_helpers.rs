//! UI 渲染计划统计与 GPU 缓冲增量/暂存写入工具。

use super::*;

pub(in super::super) struct UiRenderPlanStats<'a> {
    pub(in super::super) mode: UiDebugMode,
    pub(in super::super) wireframe_supported: bool,
    pub(in super::super) includes_grid: bool,
    pub(in super::super) buffers_ready: bool,
    pub(in super::super) vertices: u32,
    pub(in super::super) indices: u32,
    pub(in super::super) primitive_ranges: &'a [UiPrimitiveRange],
    pub(in super::super) draw_range_count: usize,
    pub(in super::super) normal_indices: u64,
    pub(in super::super) paint_range_count: usize,
    pub(in super::super) mesh_upload_bytes: u64,
    pub(in super::super) atlas_upload_bytes: u64,
    pub(in super::super) early_z: EarlyZStats,
}

pub(in super::super) fn ui_render_stats(plan: UiRenderPlanStats<'_>) -> UiRenderStats {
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
pub(in super::super) fn write_buffer_staged(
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

pub(in super::super) fn write_buffer_delta<T: Pod + PartialEq + Copy>(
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

pub(in super::super) fn atlas_region_bytes(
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

pub(in super::super) fn buffer_capacity(required: u64) -> u64 {
    required.max(256).next_power_of_two()
}
