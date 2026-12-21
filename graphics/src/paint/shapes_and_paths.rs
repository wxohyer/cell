//! UI 网格构建器的圆角矩形、圆形、折线、路径与图标绘制方法。

use super::*;

impl UiMeshBuilder {
    pub fn add_rounded_rect(
        &mut self,
        rounded: RoundedRect,
        segments_per_corner: usize,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
    ) -> &mut Self {
        self.add_rounded_rect_with_clip(rounded, segments_per_corner, fill, stroke, None)
    }

    pub fn add_rounded_rect_with_clip(
        &mut self,
        rounded: RoundedRect,
        segments_per_corner: usize,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        let points = rounded.to_path(segments_per_corner);
        self.add_polygon_with_clip(&points, fill, stroke, clip)
    }

    /// Adds a uniformly rounded rectangle as analytic shader quads.
    ///
    /// The common UI case no longer tessellates every corner into dozens of
    /// CPU vertices. Mixed corner radii and arbitrary paths keep using the
    /// general polygon path.
    pub fn add_analytic_rounded_rect_with_clip(
        &mut self,
        rect: Rect,
        radius: f32,
        feather: f32,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        let size = rect.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            return self;
        }
        let radius = radius.max(0.0).min(size.x.min(size.y) * 0.5);
        if let Some(color) = fill.filter(|color| color.a() > 0) {
            self.add_analytic_rounded_quad(AnalyticRoundedQuad {
                rect,
                radius,
                feather,
                stroke_width: 0.0,
                color,
                mode: -1.0,
                kind: UiPrimitiveKind::Fill,
                clip,
            });
        }
        if let Some(stroke) = stroke.filter(|stroke| stroke.is_visible()) {
            self.add_analytic_rounded_quad(AnalyticRoundedQuad {
                rect,
                radius,
                feather,
                stroke_width: stroke.width,
                color: stroke.color,
                mode: -2.0,
                kind: UiPrimitiveKind::Stroke,
                clip,
            });
        }
        self
    }

    pub fn add_analytic_rounded_rect_shadow_with_clip(
        &mut self,
        rounded: RoundedRect,
        offset: Vec2,
        spread: f32,
        blur: f32,
        color: Color32,
        clip: Option<Rect>,
    ) -> &mut Self {
        if color.a() == 0 {
            return self;
        }
        let rect = rounded.rect;
        let radius = rounded.normalized_radii().top_left;
        let expanded = expand_rect(rect, spread);
        let shadow_rect = Rect::from_min_max(expanded.min + offset, expanded.max + offset);
        let size = shadow_rect.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            return self;
        }
        let radius = (radius + spread).max(0.0).min(size.x.min(size.y) * 0.5);
        let blur = blur.max(0.0);
        let center = (shadow_rect.min + shadow_rect.max) * 0.5;
        let half = size * 0.5;
        let outer = expand_rect(shadow_rect, blur + 1.0);
        if bounds_outside_clip(outer, clip) {
            return self;
        }
        let start = self.mesh.indices.len();
        let base = self.mesh.vertices.len() as u32;
        for position in [
            outer.min,
            Vec2::new(outer.max.x, outer.min.y),
            outer.max,
            Vec2::new(outer.min.x, outer.max.y),
        ] {
            self.mesh.vertices.push(
                Vertex::new(position, color)
                    .with_uv(position - center)
                    .with_mode(-3.0)
                    .with_clip(clip)
                    .with_data([half.x, half.y, radius, blur]),
            );
        }
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        self.mesh.primitives.push(UiPrimitiveRange {
            kind: UiPrimitiveKind::Fill,
            index_start: start as u32,
            index_count: 6,
        });
        self.record_draw_range(UiDrawKind::Geometry, start, 6);
        self
    }

    fn add_analytic_rounded_quad(&mut self, quad: AnalyticRoundedQuad) {
        let AnalyticRoundedQuad {
            rect,
            radius,
            feather,
            stroke_width,
            color,
            mode,
            kind,
            clip,
        } = quad;
        let center = (rect.min + rect.max) * 0.5;
        let half = rect.size() * 0.5;
        let outer = expand_rect(rect, feather.max(0.0) * 0.5 + stroke_width * 0.5);
        if bounds_outside_clip(outer, clip) {
            return;
        }
        let start = self.mesh.indices.len();
        let base = self.mesh.vertices.len() as u32;
        let positions = [
            outer.min,
            Vec2::new(outer.max.x, outer.min.y),
            outer.max,
            Vec2::new(outer.min.x, outer.max.y),
        ];
        for position in positions {
            self.mesh.vertices.push(
                Vertex::new(position, color)
                    .with_uv(position - center)
                    .with_mode(mode)
                    .with_clip(clip)
                    .with_data([half.x, half.y, radius, stroke_width]),
            );
        }
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        self.mesh.primitives.push(UiPrimitiveRange {
            kind,
            index_start: start as u32,
            index_count: 6,
        });
        self.record_draw_range(UiDrawKind::Geometry, start, 6);
    }

    /// Adds a rounded rectangle whose fill fades across a narrow coverage fringe.
    ///
    /// `feather` is expressed in the same coordinate space as the rectangle. Half
    /// of the fringe lies inside the requested boundary and half lies outside, so
    /// the 50% coverage contour remains aligned with the original shape.
    pub fn add_rounded_rect_aa_with_clip(
        &mut self,
        rounded: RoundedRect,
        segments_per_corner: usize,
        feather: f32,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        let points = rounded.to_path(segments_per_corner);
        if let Some(color) = fill {
            self.tessellate_convex_polygon_aa(&points, color, feather, clip);
        }
        if let Some(stroke) = stroke.filter(|stroke| stroke.is_visible()) {
            self.stroke_polyline(&points, stroke, true, stroke.kind, clip);
        }
        self
    }

    pub fn add_circle(
        &mut self,
        circle: Circle,
        segments: usize,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
    ) -> &mut Self {
        self.add_circle_with_clip(circle, segments, fill, stroke, None)
    }

    pub fn add_circle_with_clip(
        &mut self,
        circle: Circle,
        segments: usize,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        let ellipse = Ellipse::new(circle.center, Vec2::splat(circle.radius));
        self.add_ellipse_with_clip(ellipse, segments, fill, stroke, clip)
    }

    pub fn add_ellipse(
        &mut self,
        ellipse: Ellipse,
        segments: usize,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
    ) -> &mut Self {
        self.add_ellipse_with_clip(ellipse, segments, fill, stroke, None)
    }

    pub fn add_ellipse_with_clip(
        &mut self,
        ellipse: Ellipse,
        segments: usize,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        let segments = segments.max(4);
        let mut points = Vec::with_capacity(segments);
        for i in 0..segments {
            let t = i as f32 / segments as f32;
            let angle = t * 2.0 * PI;
            points.push(Vec2::new(
                ellipse.center.x + ellipse.radii.x * angle.cos(),
                ellipse.center.y + ellipse.radii.y * angle.sin(),
            ));
        }
        self.add_polygon_with_clip(&points, fill, stroke, clip);
        self
    }

    pub fn add_polygon(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<Stroke>,
    ) -> &mut Self {
        self.add_polygon_with_clip(points, fill, stroke, None)
    }

    pub fn add_polygon_with_clip(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        if let Some(color) = fill {
            self.tessellate_convex_polygon(points, color, clip);
        }
        if let Some(stroke) = stroke.filter(|s| s.is_visible()) {
            self.stroke_polyline(points, stroke, true, stroke.kind, clip);
        }
        self
    }

    /// Adds a convex polygon whose fill fades across a coverage fringe.
    pub fn add_polygon_aa_with_clip(
        &mut self,
        points: &[Vec2],
        feather: f32,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        if let Some(color) = fill {
            self.tessellate_convex_polygon_aa(points, color, feather, clip);
        }
        if let Some(stroke) = stroke.filter(|stroke| stroke.is_visible()) {
            self.stroke_polyline(points, stroke, true, stroke.kind, clip);
        }
        self
    }

    /// Adds a convex polygon with per-vertex colors for smooth gradient fills.
    pub fn add_colored_polygon_with_clip(
        &mut self,
        points: &[(Vec2, Color32)],
        clip: Option<Rect>,
    ) -> &mut Self {
        if points.len() < 3
            || !points
                .iter()
                .all(|(p, _)| p.x.is_finite() && p.y.is_finite())
        {
            return self;
        }
        if points_outside_clip(points.iter().map(|(p, _)| *p), clip) {
            return self;
        }
        let base = self.mesh.vertices.len() as u32;
        for &(pos, color) in points {
            self.mesh
                .vertices
                .push(Vertex::new(pos, color).with_clip(clip));
        }
        let start = self.mesh.indices.len();
        for i in 1..(points.len() - 1) {
            self.mesh
                .indices
                .extend_from_slice(&[base, base + i as u32, base + i as u32 + 1]);
        }
        self.record_range(UiPrimitiveKind::Fill, start);
        self
    }

    pub fn add_polyline(&mut self, points: &[Vec2], stroke: Stroke, closed: bool) -> &mut Self {
        self.add_polyline_with_clip(points, stroke, closed, None)
    }

    pub fn add_polyline_with_clip(
        &mut self,
        points: &[Vec2],
        stroke: Stroke,
        closed: bool,
        clip: Option<Rect>,
    ) -> &mut Self {
        if stroke.is_visible() {
            self.stroke_polyline(points, stroke, closed, stroke.kind, clip);
        }
        self
    }

    /// Adds an open polyline as one continuous four-band strip.
    ///
    /// The requested stroke boundary is kept at the middle of the feather:
    /// two opaque inner vertices form the solid core while the two outer bands
    /// fade to transparent. Sharing one row of vertices at every join avoids
    /// the overlap and seams produced by tessellating every segment separately.
    pub fn add_polyline_aa(&mut self, points: &[Vec2], stroke: Stroke, feather: f32) -> &mut Self {
        self.add_polyline_aa_with_clip(points, stroke, feather, None)
    }

    pub fn add_polyline_aa_with_clip(
        &mut self,
        points: &[Vec2],
        stroke: Stroke,
        feather: f32,
        clip: Option<Rect>,
    ) -> &mut Self {
        if stroke.is_visible() {
            self.stroke_open_polyline_aa(points, stroke, feather, clip);
        }
        self
    }

    /// 绘制逐点颜色的连续路径；共享连接排避免相邻线段重复覆盖半透明颜色。
    ///
    /// 羽化以绘制坐标传入；开放路径可独立设置圆端帽，闭合路径忽略端帽。
    /// 最多接收 2048 个采样点，非法、超预算或退化输入均不追加网格。
    #[allow(clippy::too_many_arguments)]
    pub fn add_colored_polyline_aa_with_clip(
        &mut self,
        points: &[(Vec2, Color32)],
        width: f32,
        feather: f32,
        closed: bool,
        round_start: bool,
        round_end: bool,
        clip: Option<Rect>,
    ) -> &mut Self {
        if points.len() > MAX_AA_POLYLINE_POINTS {
            return self;
        }
        self.stroke_colored_polyline_aa(
            points,
            width,
            feather,
            closed,
            round_start,
            round_end,
            false,
            clip,
        );
        self
    }

    pub fn add_polygon_shadow(
        &mut self,
        points: &[Vec2],
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
    ) -> &mut Self {
        self.add_polygon_shadow_with_clip(points, offset, spread, blur, fill_color, None)
    }

    /// Adds the existing polygon shadow while preserving an ancestor's paint clip.
    pub fn add_polygon_shadow_with_clip(
        &mut self,
        points: &[Vec2],
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
        clip: Option<Rect>,
    ) -> &mut Self {
        self.tessellate_convex_polygon_shadow_clipped(
            points, offset, spread, blur, fill_color, clip,
        );
        self
    }

    pub fn add_rounded_rect_shadow(
        &mut self,
        rounded: RoundedRect,
        segments_per_corner: usize,
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
    ) -> &mut Self {
        self.add_rounded_rect_shadow_with_clip(
            rounded,
            segments_per_corner,
            offset,
            spread,
            blur,
            fill_color,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_rounded_rect_shadow_with_clip(
        &mut self,
        rounded: RoundedRect,
        segments_per_corner: usize,
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
        clip: Option<Rect>,
    ) -> &mut Self {
        let points = rounded.to_path(segments_per_corner);
        self.add_polygon_shadow_with_clip(&points, offset, spread, blur, fill_color, clip)
    }

    pub fn tessellate_convex_polygon_shadow(
        &mut self,
        points: &[Vec2],
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
    ) -> bool {
        self.tessellate_convex_polygon_shadow_clipped(
            points, offset, spread, blur, fill_color, None,
        )
    }

    fn tessellate_convex_polygon_shadow_clipped(
        &mut self,
        points: &[Vec2],
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
        clip: Option<Rect>,
    ) -> bool {
        let mut base = normalize_polygon(points);
        if base.len() < 3 {
            return false;
        }
        for point in &mut base {
            *point += offset;
        }

        let spread_offset = if spread.abs() > f32::EPSILON {
            offset_polygon(&base, spread)
        } else {
            base.clone()
        };

        if spread_offset.len() < 3 {
            return false;
        }

        let blur = blur.max(0.0);
        let outer = (blur > f32::EPSILON).then(|| offset_polygon(&base, spread + blur));
        let valid_outer = outer
            .as_ref()
            .filter(|points| points.len() == spread_offset.len());
        let clipped = points_outside_clip(
            spread_offset
                .iter()
                .chain(valid_outer.into_iter().flatten())
                .copied(),
            clip,
        );
        if !clipped {
            self.tessellate_convex_polygon(&spread_offset, fill_color, clip);
        }
        if blur <= f32::EPSILON {
            return true;
        }
        let Some(outer) = valid_outer else {
            return false;
        };
        if clipped {
            return true;
        }

        let base_index = self.mesh.vertices.len() as u32;
        for &pos in &spread_offset {
            self.mesh
                .vertices
                .push(Vertex::new(pos, fill_color).with_clip(clip));
        }

        let transparent = fill_color.with_alpha(0);
        for &pos in outer {
            self.mesh
                .vertices
                .push(Vertex::new(pos, transparent).with_clip(clip));
        }

        let inner_base = base_index;
        let outer_base = base_index + spread_offset.len() as u32;
        let start = self.mesh.indices.len();
        for i in 0..spread_offset.len() {
            let next = (i + 1) % spread_offset.len();
            let inner_i = inner_base + i as u32;
            let inner_next = inner_base + next as u32;
            let outer_i = outer_base + i as u32;
            let outer_next = outer_base + next as u32;
            self.mesh.indices.extend_from_slice(&[
                inner_i, inner_next, outer_i, inner_next, outer_next, outer_i,
            ]);
        }
        self.record_range(UiPrimitiveKind::Fill, start);

        true
    }

    pub fn add_path(
        &mut self,
        path: &Path,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
    ) -> Result<&mut Self, PathError> {
        self.add_path_with_clip(path, fill, stroke, None)
    }

    pub fn add_path_with_clip(
        &mut self,
        path: &Path,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> Result<&mut Self, PathError> {
        if stroke.is_some_and(|s| {
            !s.width.is_finite() || s.width.abs() > math::path::MAX_PATH_COORDINATE
        }) || clip.is_some_and(|r| {
            !r.min.x.is_finite()
                || !r.min.y.is_finite()
                || !r.max.x.is_finite()
                || !r.max.y.is_finite()
        }) {
            return Err(PathError::InvalidCoordinate);
        }
        let contours = path.contours(self.tessellation_tolerance)?;
        let fill_color = fill;
        let stroke = stroke.filter(|s| s.is_visible());
        for contour in contours {
            if contour.closed
                && let Some(color) = fill_color
            {
                self.tessellate_convex_polygon(&contour.points, color, clip);
            }
            if let Some(stroke) = stroke {
                self.stroke_polyline(&contour.points, stroke, contour.closed, stroke.kind, clip);
            }
        }
        Ok(self)
    }

    pub fn add_quadratic_bezier(
        &mut self,
        start: Vec2,
        ctrl: Vec2,
        end: Vec2,
        stroke: Stroke,
    ) -> Result<&mut Self, PathError> {
        if !stroke.is_visible() {
            return Ok(self);
        }
        let path = math::path::PathBuilder::new()
            .move_to(start)
            .quadratic_to(ctrl, end)
            .build();
        self.add_path(&path, None, Some(stroke))
    }

    pub fn add_cubic_bezier(
        &mut self,
        start: Vec2,
        ctrl0: Vec2,
        ctrl1: Vec2,
        end: Vec2,
        stroke: Stroke,
    ) -> Result<&mut Self, PathError> {
        if !stroke.is_visible() {
            return Ok(self);
        }
        let path = math::path::PathBuilder::new()
            .move_to(start)
            .cubic_to(ctrl0, ctrl1, end)
            .build();
        self.add_path(&path, None, Some(stroke))
    }

    pub fn add_text_quad(&mut self, quad: GlyphQuad) -> &mut Self {
        self.add_glyph(quad)
    }

    pub fn add_glyph(&mut self, quad: GlyphQuad) -> &mut Self {
        if bounds_outside_clip(
            Rect::from_min_max(quad.min, quad.max),
            Some(Rect::from_min_max(quad.clip_min, quad.clip_max)),
        ) {
            return self;
        }
        let start = self.mesh.glyphs.len();
        self.mesh.glyphs.push(quad);
        self.record_draw_range(UiDrawKind::Glyph, start, 1);
        self
    }

    pub fn finish(self) -> UiMesh {
        self.mesh
    }

}
