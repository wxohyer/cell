//! Early-Z 深度分配、不透明矩形/内切矩形提取与透明分桶。

use super::*;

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
    if inst.is_outer_corner_mask() {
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
