//! UI 网格多边形三角化、抗锯齿羽化与描边几何计算。

use super::*;

impl UiMeshBuilder {
    pub(super) fn tessellate_convex_polygon(
        &mut self,
        points: &[Vec2],
        color: Color32,
        clip: Option<Rect>,
    ) {
        let unique_points = normalize_polygon(points);
        if unique_points.len() < 3 || points_outside_clip(unique_points.iter().copied(), clip) {
            return;
        }
        let base = self.mesh.vertices.len() as u32;
        for &pos in &unique_points {
            self.mesh
                .vertices
                .push(Vertex::new(pos, color).with_clip(clip));
        }
        let start = self.mesh.indices.len();
        for i in 1..(unique_points.len() - 1) {
            self.mesh
                .indices
                .extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
        }
        self.record_range(UiPrimitiveKind::Fill, start);
    }

    pub(super) fn tessellate_convex_polygon_aa(
        &mut self,
        points: &[Vec2],
        color: Color32,
        feather: f32,
        clip: Option<Rect>,
    ) {
        let boundary = normalize_polygon(points);
        if boundary.len() < 3 {
            return;
        }

        let feather = feather.max(0.0);
        if feather <= f32::EPSILON {
            self.tessellate_convex_polygon(&boundary, color, clip);
            return;
        }

        let half_feather = feather * 0.5;
        let inner = offset_polygon(&boundary, -half_feather);
        let outer = offset_polygon(&boundary, half_feather);
        if inner.len() != boundary.len() || outer.len() != boundary.len() {
            self.tessellate_convex_polygon(&boundary, color, clip);
            return;
        }
        if points_outside_clip(inner.iter().chain(&outer).copied(), clip) {
            return;
        }

        self.tessellate_convex_polygon(&inner, color, clip);

        let base = self.mesh.vertices.len() as u32;
        for &pos in &inner {
            self.mesh
                .vertices
                .push(Vertex::new(pos, color).with_clip(clip));
        }
        let transparent = color.with_alpha(0);
        for &pos in &outer {
            self.mesh
                .vertices
                .push(Vertex::new(pos, transparent).with_clip(clip));
        }

        let outer_base = base + inner.len() as u32;
        let start = self.mesh.indices.len();
        for index in 0..inner.len() {
            let next = (index + 1) % inner.len();
            let inner_index = base + index as u32;
            let inner_next = base + next as u32;
            let outer_index = outer_base + index as u32;
            let outer_next = outer_base + next as u32;
            self.mesh.indices.extend_from_slice(&[
                inner_index,
                inner_next,
                outer_index,
                inner_next,
                outer_next,
                outer_index,
            ]);
        }
        self.record_range(UiPrimitiveKind::Fill, start);
    }

    pub(super) fn stroke_polyline(
        &mut self,
        points: &[Vec2],
        stroke: Stroke,
        closed: bool,
        stroke_kind: StrokeKind,
        clip: Option<Rect>,
    ) {
        let mut normalized = normalize_polyline(points, closed);
        if normalized.len() < 2 {
            return;
        }

        if closed {
            if normalized.len() < 3 {
                return;
            }
            if normalized.first() != normalized.last()
                && let Some(first) = normalized.first().copied()
            {
                normalized.push(first);
            }
            normalized.pop();
            self.stroke_closed_ring(&normalized, stroke, stroke_kind, clip);
            return;
        }

        let start = self.mesh.indices.len();
        let mut points = normalized;
        let half_width = stroke.width * 0.5;
        let feather = half_width.min(STROKE_FEATHER);
        let stroke_kind = if closed {
            stroke_kind
        } else {
            StrokeKind::Middle
        };
        if stroke.line_cap == LineCap::Square && points.len() >= 2 {
            let start_dir = (points[1] - points[0]).normalize_or_zero();
            if start_dir.length_squared() > 0.0 {
                points[0] -= start_dir * half_width;
            }
            let end_dir = (points[points.len() - 1] - points[points.len() - 2]).normalize_or_zero();
            if end_dir.length_squared() > 0.0 {
                let last = points.len() - 1;
                points[last] += end_dir * half_width;
            }
        }

        let mut dirs = Vec::new();
        for pair in points.windows(2) {
            let from = pair[0];
            let to = pair[1];
            let dir = (to - from).normalize_or_zero();
            if dir.length_squared() == 0.0 {
                continue;
            }
            dirs.push(dir);
            let normal = dir.perp();
            let (left_outer_offset, right_outer_offset) = match stroke_kind {
                StrokeKind::Middle => (half_width, half_width),
                StrokeKind::Inside => (0.0, stroke.width),
                StrokeKind::Outside => (stroke.width, 0.0),
            };
            let left_inner_offset = (left_outer_offset - feather).max(0.0);
            let right_inner_offset = (right_outer_offset - feather).max(0.0);
            let left_outer = normal * left_outer_offset;
            let right_outer = -normal * right_outer_offset;
            let left_inner = normal * left_inner_offset;
            let right_inner = -normal * right_inner_offset;
            let corners = [
                from + left_inner,
                from + right_inner,
                to + left_inner,
                to + right_inner,
                from + left_outer,
                to + left_outer,
                from + right_outer,
                to + right_outer,
            ];
            if points_outside_clip(corners, clip) {
                continue;
            }
            let transparent = stroke.color.with_alpha(0);
            let base = self.mesh.vertices.len() as u32;
            self.mesh
                .vertices
                .push(Vertex::new(corners[0], stroke.color).with_clip(clip));
            self.mesh
                .vertices
                .push(Vertex::new(corners[1], stroke.color).with_clip(clip));
            self.mesh
                .vertices
                .push(Vertex::new(corners[2], stroke.color).with_clip(clip));
            self.mesh
                .vertices
                .push(Vertex::new(corners[3], stroke.color).with_clip(clip));

            if (left_outer_offset - left_inner_offset).abs() > f32::EPSILON {
                self.mesh
                    .vertices
                    .push(Vertex::new(corners[4], transparent).with_clip(clip));
                self.mesh
                    .vertices
                    .push(Vertex::new(corners[5], transparent).with_clip(clip));
            }
            if (right_outer_offset - right_inner_offset).abs() > f32::EPSILON {
                self.mesh
                    .vertices
                    .push(Vertex::new(corners[6], transparent).with_clip(clip));
                self.mesh
                    .vertices
                    .push(Vertex::new(corners[7], transparent).with_clip(clip));
            }

            self.mesh.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base + 1,
                base + 3,
                base + 2,
            ]);

            let mut next_base = base + 4;
            if (left_outer_offset - left_inner_offset).abs() > f32::EPSILON {
                self.mesh.indices.extend_from_slice(&[
                    next_base,
                    base,
                    next_base + 1,
                    base,
                    base + 2,
                    next_base + 1,
                ]);
                next_base += 2;
            }
            if (right_outer_offset - right_inner_offset).abs() > f32::EPSILON {
                self.mesh.indices.extend_from_slice(&[
                    base + 1,
                    next_base,
                    base + 3,
                    next_base,
                    next_base + 1,
                    base + 3,
                ]);
            }
        }

        if stroke.line_cap == LineCap::Round
            && let (Some(start_direction), Some(end_direction)) = (dirs.first(), dirs.last())
        {
            self.add_round_cap_clipped(RoundCap {
                center: points[0],
                direction: -*start_direction,
                radius: half_width,
                feather,
                color: stroke.color,
                start: true,
                clip,
            });
            self.add_round_cap_clipped(RoundCap {
                center: *points.last().expect("a stroked polyline has an endpoint"),
                direction: *end_direction,
                radius: half_width,
                feather,
                color: stroke.color,
                start: false,
                clip,
            });
        }
        self.record_range(UiPrimitiveKind::Stroke, start);
    }

    pub(super) fn stroke_open_polyline_aa(
        &mut self,
        points: &[Vec2],
        stroke: Stroke,
        feather: f32,
        clip: Option<Rect>,
    ) {
        let points: Vec<_> = points.iter().map(|point| (*point, stroke.color)).collect();
        self.stroke_colored_polyline_aa(
            &points,
            stroke.width,
            feather,
            false,
            stroke.line_cap == LineCap::Round,
            stroke.line_cap == LineCap::Round,
            stroke.line_cap == LineCap::Square,
            clip,
        );
    }

    /// 实色与逐点颜色共用的有界几何内核；全部坐标准入后才修改目标网格。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_colored_polyline_aa(
        &mut self,
        samples: &[(Vec2, Color32)],
        width: f32,
        feather: f32,
        closed: bool,
        round_start: bool,
        round_end: bool,
        square_caps: bool,
        clip: Option<Rect>,
    ) {
        if samples.len() < 2
            || !width.is_finite()
            || width <= 0.0
            || !feather.is_finite()
            || feather < 0.0
            || samples.iter().any(|(point, _)| !finite_paint_point(*point))
            || samples.iter().all(|(_, color)| color.a() == 0)
        {
            return;
        }

        // 相邻同位置只保留第一种颜色；零长度段不生成几何，也不参与方向计算。
        let mut points = Vec::with_capacity(samples.len());
        let mut colors = Vec::with_capacity(samples.len());
        for &(point, color) in samples {
            if points.last().copied() != Some(point) {
                points.push(point);
                colors.push(color);
            }
        }
        if closed && points.len() > 1 && points.first() == points.last() {
            points.pop();
            colors.pop();
        }
        if points.len() < if closed { 3 } else { 2 } {
            return;
        }

        // 拒绝会在长度与法线运算中溢出的段，避免非有限中间值静默退化。
        let segment_count = if closed {
            points.len()
        } else {
            points.len() - 1
        };
        for index in 0..segment_count {
            let delta = points[(index + 1) % points.len()] - points[index];
            let length_squared = delta.length_squared();
            if !finite_paint_point(delta) || !length_squared.is_finite() || length_squared <= 0.0 {
                return;
            }
        }

        let half_width = width * 0.5;
        let feather = feather.min(width);
        let inner_half_width = (half_width - feather * 0.5).max(0.0);
        let outer_half_width = half_width + feather * 0.5;
        let start_direction = (points[1] - points[0]).normalize_or_zero();
        let last = points.len() - 1;
        let end_direction = (points[last] - points[last - 1]).normalize_or_zero();
        if square_caps && !closed {
            points[0] -= start_direction * half_width;
            points[last] += end_direction * half_width;
        }
        let rows: Vec<_> = (0..points.len())
            .map(|index| {
                let miter = if closed {
                    polyline_join_miter(
                        points[(index + points.len() - 1) % points.len()],
                        points[index],
                        points[(index + 1) % points.len()],
                    )
                } else {
                    polyline_miter(&points, index)
                };
                [
                    points[index] + miter * outer_half_width,
                    points[index] + miter * inner_half_width,
                    points[index] - miter * inner_half_width,
                    points[index] - miter * outer_half_width,
                ]
            })
            .collect();
        let mut bounds_min = Vec2::splat(f32::INFINITY);
        let mut bounds_max = Vec2::splat(f32::NEG_INFINITY);
        let cap_radius = Vec2::splat(outer_half_width);
        let cap_bounds = [
            points[0] - cap_radius,
            points[0] + cap_radius,
            points[last] - cap_radius,
            points[last] + cap_radius,
        ];
        let caps = cap_bounds.iter().enumerate().filter_map(|(index, point)| {
            (!closed && if index < 2 { round_start } else { round_end }).then_some(point)
        });
        for point in rows.iter().flatten().chain(caps).copied() {
            if !finite_paint_point(point) {
                return;
            }
            bounds_min.x = bounds_min.x.min(point.x);
            bounds_min.y = bounds_min.y.min(point.y);
            bounds_max.x = bounds_max.x.max(point.x);
            bounds_max.y = bounds_max.y.max(point.y);
        }
        if !finite_paint_point(bounds_max - bounds_min)
            || bounds_outside_clip(Rect::from_min_max(bounds_min, bounds_max), clip)
        {
            return;
        }

        let base = self.mesh.vertices.len() as u32;
        for (positions, color) in rows.iter().zip(colors.iter().copied()) {
            self.mesh.vertices.extend_from_slice(&[
                Vertex::new(positions[0], color.with_alpha(0)).with_clip(clip),
                Vertex::new(positions[1], color).with_clip(clip),
                Vertex::new(positions[2], color).with_clip(clip),
                Vertex::new(positions[3], color.with_alpha(0)).with_clip(clip),
            ]);
        }
        let start = self.mesh.indices.len();
        for segment in 0..segment_count {
            let current = base + segment as u32 * 4;
            let next = base + ((segment + 1) % points.len()) as u32 * 4;
            for band in 0..3 {
                self.mesh.indices.extend_from_slice(&[
                    current + band,
                    current + band + 1,
                    next + band,
                    current + band + 1,
                    next + band + 1,
                    next + band,
                ]);
            }
        }
        if !closed && round_start {
            self.add_round_cap_clipped(RoundCap {
                center: points[0],
                direction: -start_direction,
                radius: outer_half_width,
                feather,
                color: colors[0],
                start: true,
                clip,
            });
        }
        if !closed && round_end {
            self.add_round_cap_clipped(RoundCap {
                center: points[last],
                direction: end_direction,
                radius: outer_half_width,
                feather,
                color: colors[last],
                start: false,
                clip,
            });
        }
        self.record_range(UiPrimitiveKind::Stroke, start);
    }

    fn add_round_cap_clipped(&mut self, cap: RoundCap) {
        // The cap helper emits all AA samples within this actual outer circle radius.
        let bounds = expand_rect(Rect::from_min_max(cap.center, cap.center), cap.radius.abs());
        if !bounds_outside_clip(bounds, cap.clip) {
            add_round_cap(&mut self.mesh, cap);
        }
    }

    fn stroke_closed_ring(
        &mut self,
        ring: &[Vec2],
        stroke: Stroke,
        kind: StrokeKind,
        clip: Option<Rect>,
    ) {
        if ring.len() < 3 || !stroke.is_visible() {
            return;
        }
        let half_width = stroke.width * 0.5;
        if half_width <= 0.0 {
            return;
        }

        let feather = half_width.min(STROKE_FEATHER);

        let (outer_offset, inner_offset) = match kind {
            StrokeKind::Middle => (half_width, -half_width),
            StrokeKind::Inside => (0.0, -stroke.width),
            StrokeKind::Outside => (stroke.width, 0.0),
        };

        let outer = offset_polygon(ring, outer_offset);
        let inner = offset_polygon(ring, inner_offset);
        let count = outer.len();
        if count < 3 || inner.len() != count {
            return;
        }

        // These are the actual emitted rings, including AA and oversized inset strokes.
        // Logical shape bounds (or a guessed half-width) cannot safely bound this ink.
        let fringe = |offset: f32| {
            if feather <= f32::EPSILON || offset.abs() <= f32::EPSILON {
                return None;
            }
            let offset = if offset >= 0.0 {
                offset + feather
            } else {
                offset - feather
            };
            let points = offset_polygon(ring, offset);
            (points.len() == count).then_some(points)
        };
        let outer_feather = fringe(outer_offset);
        let inner_feather = fringe(inner_offset);
        if points_outside_clip(
            outer
                .iter()
                .chain(&inner)
                .chain(outer_feather.iter().flatten())
                .chain(inner_feather.iter().flatten())
                .copied(),
            clip,
        ) {
            return;
        }

        let start = self.mesh.indices.len();
        let base = self.mesh.vertices.len() as u32;
        for &pos in &outer {
            self.mesh
                .vertices
                .push(Vertex::new(pos, stroke.color).with_clip(clip));
        }
        for &pos in &inner {
            self.mesh
                .vertices
                .push(Vertex::new(pos, stroke.color).with_clip(clip));
        }

        let inner_base = base + count as u32;
        for i in 0..count {
            let next = (i + 1) % count;
            let outer_i = base + i as u32;
            let outer_next = base + next as u32;
            let inner_i = inner_base + i as u32;
            let inner_next = inner_base + next as u32;
            self.mesh.indices.extend_from_slice(&[
                outer_i, outer_next, inner_i, inner_i, outer_next, inner_next,
            ]);
        }

        if feather > f32::EPSILON {
            let transparent = stroke.color.with_alpha(0);
            if let Some(outer_feather) = outer_feather {
                let base_feather = self.mesh.vertices.len() as u32;
                for &pos in &outer_feather {
                    self.mesh
                        .vertices
                        .push(Vertex::new(pos, transparent).with_clip(clip));
                }
                for i in 0..count {
                    let next = (i + 1) % count;
                    let outer_i = base + i as u32;
                    let outer_next = base + next as u32;
                    let feather_i = base_feather + i as u32;
                    let feather_next = base_feather + next as u32;
                    self.mesh.indices.extend_from_slice(&[
                        outer_i,
                        feather_i,
                        outer_next,
                        outer_next,
                        feather_i,
                        feather_next,
                    ]);
                }
            }

            if let Some(inner_feather) = inner_feather {
                let base_feather = self.mesh.vertices.len() as u32;
                for &pos in &inner_feather {
                    self.mesh
                        .vertices
                        .push(Vertex::new(pos, transparent).with_clip(clip));
                }
                for i in 0..count {
                    let next = (i + 1) % count;
                    let inner_i = inner_base + i as u32;
                    let inner_next = inner_base + next as u32;
                    let feather_i = base_feather + i as u32;
                    let feather_next = base_feather + next as u32;
                    self.mesh.indices.extend_from_slice(&[
                        inner_i,
                        inner_next,
                        feather_i,
                        inner_next,
                        feather_next,
                        feather_i,
                    ]);
                }
            }
        }
        self.record_range(UiPrimitiveKind::Stroke, start);
    }
}

pub(super) fn finite_paint_point(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}

#[inline]
fn scale_point(p: Vec2, scale: Vec2) -> Vec2 {
    Vec2::new(p.x * scale.x, p.y * scale.y)
}

pub(super) fn scaled_vertex(
    mut vertex: Vertex,
    delta: Vec2,
    scale: Vec2,
    destination_clip: Option<Rect>,
) -> Result<Vertex, &'static str> {
    vertex.pos = scale_point(vertex.pos, scale) + delta;
    if !finite_paint_point(vertex.pos) {
        return Err("transformed vertex is not finite");
    }
    let isotropic_scale = if scale.x == scale.y {
        scale.x
    } else {
        (scale.x * scale.y).sqrt()
    };
    if vertex.mode < -0.5 {
        // ui.wgsl analytic modes: UV is local distance from the shape center;
        // data is half-size (xy), corner radius (z), and stroke width / shadow blur (w) in pixels.
        vertex.uv = scale_point(vertex.uv, scale);
        vertex.data[0] *= scale.x;
        vertex.data[1] *= scale.y;
        vertex.data[2] *= scale.x.min(scale.y);
        vertex.data[3] *= isotropic_scale;
        if !finite_paint_point(vertex.uv) || vertex.data.iter().any(|value| !value.is_finite()) {
            return Err("transformed analytic dimensions are not finite");
        }
    } else if vertex.mode > 5.5 && vertex.mode <= 8.5 {
        // Texture SDF keeps atlas UVs; distance range and effect width use the
        // transformed pixel units. Prepared image indices (modes 9+) stay intact.
        vertex.data[0] *= isotropic_scale;
        vertex.data[1] *= isotropic_scale;
        if !vertex.data[0].is_finite() || !vertex.data[1].is_finite() {
            return Err("transformed SDF dimensions are not finite");
        }
    }
    (vertex.clip_min, vertex.clip_max) = scaled_subtree_clip(
        vertex.clip_min,
        vertex.clip_max,
        delta,
        scale,
        destination_clip,
    )?;
    if vertex.clip_radius > 0.0 {
        vertex.clip_radius *= scale.x.min(scale.y);
    }
    Ok(vertex)
}

pub(super) fn scaled_glyph(
    mut glyph: GlyphQuad,
    delta: Vec2,
    scale: Vec2,
    destination_clip: Option<Rect>,
) -> Result<GlyphQuad, &'static str> {
    glyph.min = scale_point(glyph.min, scale) + delta;
    glyph.max = scale_point(glyph.max, scale) + delta;
    if !finite_paint_point(glyph.min) || !finite_paint_point(glyph.max) {
        return Err("transformed glyph is not finite");
    }
    (glyph.clip_min, glyph.clip_max) = scaled_subtree_clip(
        glyph.clip_min,
        glyph.clip_max,
        delta,
        scale,
        destination_clip,
    )?;
    if glyph.clip_radius > 0.0 {
        glyph.clip_radius *= scale.x.min(scale.y);
    }
    Ok(glyph)
}

pub(super) fn scaled_subtree_clip(
    min: Vec2,
    max: Vec2,
    delta: Vec2,
    scale: Vec2,
    destination_clip: Option<Rect>,
) -> Result<(Vec2, Vec2), &'static str> {
    let scaled_min = scale_point(min, scale);
    let scaled_max = scale_point(max, scale);
    for (before, after) in [
        (min.x, scaled_min.x + delta.x),
        (min.y, scaled_min.y + delta.y),
        (max.x, scaled_max.x + delta.x),
        (max.y, scaled_max.y + delta.y),
    ] {
        // Infinity is the established sentinel for an unbounded source clip.
        if after.is_nan() || (before.is_finite() && !after.is_finite()) {
            return Err("transformed clip is not representable");
        }
    }
    Ok(translate_subtree_clip(
        scaled_min,
        scaled_max,
        delta,
        destination_clip,
    ))
}

pub(super) fn translate_subtree_clip(
    min: Vec2,
    max: Vec2,
    delta: Vec2,
    destination_clip: Option<Rect>,
) -> (Vec2, Vec2) {
    let translated = Rect::from_min_max(min + delta, max + delta);
    let Some(destination) = destination_clip else {
        return (translated.min, translated.max);
    };
    let clipped_min = Vec2::new(
        translated.min.x.max(destination.min.x),
        translated.min.y.max(destination.min.y),
    );
    let clipped_max = Vec2::new(
        translated.max.x.min(destination.max.x).max(clipped_min.x),
        translated.max.y.min(destination.max.y).max(clipped_min.y),
    );
    (clipped_min, clipped_max)
}

/// Bounds of an open AA polyline with a flat (butt) cap.
///
/// Uses the same adjacent-point normalization, capped miter and centered feather
/// as `UiMeshBuilder::add_polyline_aa` with `Stroke::new`. It does not include
/// round or square caps, does not apply clipping, and does not allocate a mesh.
/// A zero feather measures the stroke itself. Invalid inputs, non-representable
/// output coordinates, or fewer than two distinct adjacent points return `None`.
pub fn open_polyline_aa_bounds(points: &[Vec2], width: f32, feather: f32) -> Option<Rect> {
    if !width.is_finite()
        || width <= 0.0
        || !feather.is_finite()
        || feather < 0.0
        || points.iter().any(|point| !finite_paint_point(*point))
    {
        return None;
    }
    let points = normalize_polyline(points, false);
    if points.len() < 2 {
        return None;
    }
    let outer_half_width = width * 0.5 + feather.min(width) * 0.5;
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for index in 0..points.len() {
        let offset = polyline_miter(&points, index) * outer_half_width;
        for point in [points[index] + offset, points[index] - offset] {
            if !finite_paint_point(point) {
                return None;
            }
            min.x = min.x.min(point.x);
            min.y = min.y.min(point.y);
            max.x = max.x.max(point.x);
            max.y = max.y.max(point.y);
        }
    }
    Some(Rect::from_min_max(min, max))
}

pub(super) fn polyline_miter(points: &[Vec2], index: usize) -> Vec2 {
    debug_assert!(points.len() >= 2);
    if index == 0 {
        return (points[1] - points[0]).normalize_or_zero().perp();
    }
    if index + 1 == points.len() {
        return (points[index] - points[index - 1])
            .normalize_or_zero()
            .perp();
    }

    polyline_join_miter(points[index - 1], points[index], points[index + 1])
}

/// 开放路径内部与闭合路径所有连接点共用同一斜接限幅。
pub(super) fn polyline_join_miter(previous: Vec2, current: Vec2, next: Vec2) -> Vec2 {
    let previous_direction = (current - previous).normalize_or_zero();
    let next_direction = (next - current).normalize_or_zero();
    let previous_normal = previous_direction.perp();
    let next_normal = next_direction.perp();
    let mut miter = (previous_normal + next_normal).normalize_or_zero();
    if miter.length_squared() <= f32::EPSILON {
        miter = previous_normal;
    }
    let scale = (1.0 / miter.dot(previous_normal).abs().max(1.0e-3)).min(4.0);
    miter * scale
}
