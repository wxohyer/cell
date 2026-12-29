//! UI 网格构建器的基础图元、矩形、文本字形与网格拼接方法。

use super::*;

impl UiMeshBuilder {
    pub fn new() -> Self {
        Self {
            mesh: UiMesh::default(),
            tessellation_tolerance: 0.25,
            live_region_depth: 0,
        }
    }

    pub fn begin_live_region(&mut self) {
        self.live_region_depth = self.live_region_depth.saturating_add(1);
    }

    pub fn end_live_region(&mut self) {
        self.live_region_depth = self.live_region_depth.saturating_sub(1);
    }

    pub fn take_live_region_depth(&mut self) -> usize {
        std::mem::take(&mut self.live_region_depth)
    }

    pub fn restore_live_region_depth(&mut self, depth: usize) {
        self.live_region_depth = depth;
    }

    pub(super) fn record_range(&mut self, kind: UiPrimitiveKind, start: usize) {
        self.mesh
            .record_range_with_live(kind, start, self.live_region_depth > 0);
    }

    pub(super) fn record_draw_range(&mut self, kind: UiDrawKind, start: usize, count: usize) {
        self.mesh
            .record_draw_range_with_live(kind, start, count, self.live_region_depth > 0);
    }

    pub fn with_tolerance(mut self, tolerance: f32) -> Self {
        self.tessellation_tolerance = tolerance.max(1.0e-4);
        self
    }

    /// 解析 SVG 文本并将其中的路径几何绘制到目标矩形内。
    pub fn add_svg_icon_from_str(
        &mut self,
        svg: &str,
        rect: Rect,
        options: SvgIconOptions,
    ) -> Result<&mut Self, SvgIconError> {
        self.add_svg_icon_from_str_with_clip(svg, rect, options, None)
    }

    pub fn add_svg_icon_from_str_with_clip(
        &mut self,
        svg: &str,
        rect: Rect,
        options: SvgIconOptions,
        clip: Option<Rect>,
    ) -> Result<&mut Self, SvgIconError> {
        let icon = SvgIcon::parse(svg)?;
        self.add_svg_icon_with_clip(&icon, rect, options, clip)
    }

    /// 将预解析的 [`SvgIcon`] 几何绘制到目标矩形内。
    pub fn add_svg_icon(
        &mut self,
        icon: &SvgIcon,
        rect: Rect,
        options: SvgIconOptions,
    ) -> Result<&mut Self, SvgIconError> {
        self.add_svg_icon_with_clip(icon, rect, options, None)
    }

    /// 将预解析的 [`SvgIcon`] 几何绘制到目标矩形内，并应用可选裁剪。
    pub fn add_svg_icon_with_clip(
        &mut self,
        icon: &SvgIcon,
        rect: Rect,
        options: SvgIconOptions,
        clip: Option<Rect>,
    ) -> Result<&mut Self, SvgIconError> {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return Ok(self);
        }

        let view_box = icon.view_box();
        let view_size = view_box.size;
        if view_size.x <= 0.0 || view_size.y <= 0.0 {
            return Err(SvgIconError::InvalidViewBox);
        }

        let target_size = rect.size();
        let mut scale = Vec2::new(target_size.x / view_size.x, target_size.y / view_size.y);
        let offset = if options.preserve_aspect_ratio {
            let uniform = scale.x.min(scale.y);
            scale = Vec2::splat(uniform);
            Vec2::new(
                rect.min.x + (target_size.x - view_size.x * uniform) * 0.5,
                rect.min.y + (target_size.y - view_size.y * uniform) * 0.5,
            )
        } else {
            rect.min
        };

        let stroke_scale = if options.preserve_aspect_ratio {
            scale.x.abs()
        } else {
            ((scale.x.abs() + scale.y.abs()) * 0.5).max(1.0e-6)
        };

        let checkpoint = self.mesh.checkpoint();
        for svg_path in icon.paths() {
            let transformed = transform_svg_path(svg_path.path(), view_box.min, scale, offset);

            let fill_color = options.fill.or(svg_path.fill());
            let stroke_info = svg_path.stroke().copied();
            let path_stroke_color = stroke_info.map(|s| s.color);
            let path_stroke_width = stroke_info.map(|s| s.width);
            let path_line_cap = stroke_info.map(|s| s.line_cap);

            let stroke_color = options.stroke_color.or(path_stroke_color);
            let stroke_width = options.stroke_width.or(path_stroke_width);

            let stroke = stroke_color.and_then(|color| {
                let width = stroke_width.unwrap_or(1.0);
                if width <= 0.0 {
                    return None;
                }
                let mut stroke = Stroke::new(width * stroke_scale, color);
                if let Some(line_cap) = path_line_cap {
                    stroke.line_cap = line_cap;
                }
                Some(stroke)
            });

            if fill_color.is_none() && stroke.is_none() {
                continue;
            }

            if let Err(error) = self.add_path_with_clip(&transformed, fill_color, stroke, clip) {
                self.mesh.truncate(checkpoint);
                return Err(SvgIconError::Geometry(error));
            }
            if self.mesh.vertices.len() - checkpoint.vertices > math::path::MAX_PATH_POINTS {
                self.mesh.truncate(checkpoint);
                return Err(SvgIconError::Geometry(PathError::BudgetExceeded));
            }
        }

        Ok(self)
    }

    pub fn add_rect(
        &mut self,
        rect: Rect,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
    ) -> &mut Self {
        self.add_rect_with_clip(rect, fill, stroke, None)
    }

    pub fn add_rect_with_clip(
        &mut self,
        rect: Rect,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        if let Some(color) = fill.filter(|_| !bounds_outside_clip(rect, clip)) {
            let base = self.mesh.vertices.len() as u32;
            let corners = rect.corners();
            for corner in corners {
                self.mesh
                    .vertices
                    .push(Vertex::new(corner, color).with_clip(clip));
            }
            let start = self.mesh.indices.len();
            self.mesh.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
            self.record_range(UiPrimitiveKind::Fill, start);
        }

        if let Some(stroke) = stroke.filter(|s| s.is_visible()) {
            let corners = rect.corners();
            self.stroke_polyline(&corners, stroke, true, stroke.kind, clip);
        }
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_quad_with_attributes(
        &mut self,
        rect: Rect,
        color: Color32,
        uv_min: Vec2,
        uv_max: Vec2,
        mode: f32,
        data: [f32; 4],
        clip: Option<Rect>,
    ) -> &mut Self {
        if bounds_outside_clip(rect, clip) {
            return self;
        }
        let base = self.mesh.vertices.len() as u32;
        let corners = [
            (
                Vec2::new(rect.min.x, rect.min.y),
                Vec2::new(uv_min.x, uv_min.y),
            ),
            (
                Vec2::new(rect.max.x, rect.min.y),
                Vec2::new(uv_max.x, uv_min.y),
            ),
            (
                Vec2::new(rect.max.x, rect.max.y),
                Vec2::new(uv_max.x, uv_max.y),
            ),
            (
                Vec2::new(rect.min.x, rect.max.y),
                Vec2::new(uv_min.x, uv_max.y),
            ),
        ];
        for (position, uv) in &corners {
            let vertex = Vertex::new(*position, color)
                .with_clip(clip)
                .with_uv(*uv)
                .with_mode(mode)
                .with_data(data);
            self.mesh.vertices.push(vertex);
        }
        let start = self.mesh.indices.len();
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        self.record_range(UiPrimitiveKind::Fill, start);
        self
    }

    /// Adds an already convex, consistently wound attributed contour as a fan.
    ///
    /// The caller owns the attribute/shader contract. This bounded entry is used
    /// by small procedural UI paints; it does not triangulate arbitrary paths.
    pub fn add_convex_polygon_with_attributes(
        &mut self,
        vertices: &[Vertex],
        clip: Option<Rect>,
    ) -> &mut Self {
        if !(3..=128).contains(&vertices.len())
            || vertices.iter().any(|vertex| {
                !finite_paint_point(vertex.pos)
                    || !finite_paint_point(vertex.uv)
                    || !vertex.mode.is_finite()
                    || vertex.data.iter().any(|value| !value.is_finite())
            })
            || points_outside_clip(vertices.iter().map(|vertex| vertex.pos), clip)
        {
            return self;
        }
        let base = self.mesh.vertices.len() as u32;
        self.mesh.vertices.extend(
            vertices
                .iter()
                .copied()
                .map(|vertex| vertex.with_clip(clip)),
        );
        let start = self.mesh.indices.len();
        for index in 1..vertices.len() - 1 {
            self.mesh.indices.extend_from_slice(&[
                base,
                base + index as u32,
                base + index as u32 + 1,
            ]);
        }
        self.record_range(UiPrimitiveKind::Fill, start);
        self
    }

    /// Adds a 3x3 image grid with 16 shared vertices instead of nine duplicated quads.
    #[allow(clippy::too_many_arguments)]
    pub fn add_nine_slice_grid(
        &mut self,
        cols: [f32; 4],
        rows: [f32; 4],
        u: [f32; 4],
        v: [f32; 4],
        color: Color32,
        mode: f32,
        data: [f32; 4],
        fill_center: bool,
        clip: Option<Rect>,
    ) -> &mut Self {
        if points_outside_clip(
            cols.iter()
                .map(|&x| Vec2::new(x, rows[0]))
                .chain(rows.iter().map(|&y| Vec2::new(cols[0], y))),
            clip,
        ) {
            return self;
        }
        let base = self.mesh.vertices.len() as u32;
        for row in 0..4 {
            for col in 0..4 {
                self.mesh.vertices.push(
                    Vertex::new(Vec2::new(cols[col], rows[row]), color)
                        .with_clip(clip)
                        .with_uv(Vec2::new(u[col], v[row]))
                        .with_mode(mode)
                        .with_data(data),
                );
            }
        }
        let start = self.mesh.indices.len();
        for row in 0..3 {
            for col in 0..3 {
                if row == 1 && col == 1 && !fill_center {
                    continue;
                }
                let top_left = base + (row * 4 + col) as u32;
                let top_right = top_left + 1;
                let bottom_left = top_left + 4;
                let bottom_right = bottom_left + 1;
                self.mesh.indices.extend_from_slice(&[
                    top_left,
                    top_right,
                    bottom_right,
                    top_left,
                    bottom_right,
                    bottom_left,
                ]);
            }
        }
        self.record_range(UiPrimitiveKind::Fill, start);
        self
    }

    pub fn vertex_count(&self) -> usize {
        self.mesh.vertices.len()
    }

    pub fn index_count(&self) -> usize {
        self.mesh.indices.len()
    }

    pub fn glyph_count(&self) -> usize {
        self.mesh.glyphs.len()
    }

    pub fn filter_layer_count(&self) -> usize {
        self.mesh.filter_layers.len()
    }

    pub fn backdrop_request_count(&self) -> usize {
        self.mesh.backdrop_requests.len()
    }

    pub fn surface_count(&self) -> usize {
        self.mesh.surfaces.len()
    }

    pub fn border_beam_count(&self) -> usize {
        self.mesh.border_beams.len()
    }

    /// Translates and clips `surfaces` and `border_beams` appended after the
    /// supplied checkpoints so instanced Surface cards and BorderBeam overlays
    /// stay aligned with their host widgets during ScrollView / translated passes.
    pub fn translate_surfaces_and_beams_since(
        &mut self,
        surface_start: usize,
        border_beam_start: usize,
        delta: Vec2,
        destination_clip: Option<Rect>,
    ) {
        if delta.length_squared() <= f32::EPSILON && destination_clip.is_none() {
            return;
        }
        let unbounded = (
            Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            Vec2::new(f32::INFINITY, f32::INFINITY),
        );
        if surface_start < self.mesh.surfaces.len() {
            for entry in &mut self.mesh.surfaces[surface_start..] {
                entry.instance.translate(delta.x, delta.y);
                let (src_min, src_max) = match entry.clip_rect {
                    Some([x0, y0, x1, y1]) => (Vec2::new(x0, y0), Vec2::new(x1, y1)),
                    None => unbounded,
                };
                let (clip_min, clip_max) =
                    translate_subtree_clip(src_min, src_max, delta, destination_clip);
                if clip_min.x.is_finite()
                    && clip_min.y.is_finite()
                    && clip_max.x.is_finite()
                    && clip_max.y.is_finite()
                {
                    entry.clip_rect = Some([clip_min.x, clip_min.y, clip_max.x, clip_max.y]);
                } else {
                    entry.clip_rect = None;
                }
            }
        }
        if border_beam_start < self.mesh.border_beams.len() {
            for beam in &mut self.mesh.border_beams[border_beam_start..] {
                beam.translate(delta.x, delta.y);
                let (src_min, src_max) =
                    if beam.clip_rect[2] >= beam.clip_rect[0] && beam.clip_rect[3] >= beam.clip_rect[1] {
                        (
                            Vec2::new(beam.clip_rect[0], beam.clip_rect[1]),
                            Vec2::new(beam.clip_rect[2], beam.clip_rect[3]),
                        )
                    } else {
                        unbounded
                    };
                let (clip_min, clip_max) =
                    translate_subtree_clip(src_min, src_max, delta, destination_clip);
                if clip_min.x.is_finite()
                    && clip_min.y.is_finite()
                    && clip_max.x.is_finite()
                    && clip_max.y.is_finite()
                {
                    beam.clip_rect = [clip_min.x, clip_min.y, clip_max.x, clip_max.y];
                } else {
                    beam.clip_rect = [0.0, 0.0, -1.0, -1.0];
                }
            }
        }
    }

    /// Scales, translates, and clips `surfaces` and `border_beams` appended
    /// after the supplied checkpoints to match transformed vertex geometry.
    pub fn scale_xy_translate_surfaces_and_beams_since(
        &mut self,
        surface_start: usize,
        border_beam_start: usize,
        delta: Vec2,
        scale: Vec2,
        destination_clip: Option<Rect>,
    ) {
        let transform_clip = |src: Option<[f32; 4]>| -> Option<[f32; 4]> {
            let scaled = src.map(|[x0, y0, x1, y1]| {
                let min = Vec2::new(x0 * scale.x + delta.x, y0 * scale.y + delta.y);
                let max = Vec2::new(x1 * scale.x + delta.x, y1 * scale.y + delta.y);
                (min, max)
            });
            match (scaled, destination_clip) {
                (Some((smin, smax)), Some(dest)) => {
                    let cmin = Vec2::new(smin.x.max(dest.min.x), smin.y.max(dest.min.y));
                    let cmax = Vec2::new(
                        smax.x.min(dest.max.x).max(cmin.x),
                        smax.y.min(dest.max.y).max(cmin.y),
                    );
                    Some([cmin.x, cmin.y, cmax.x, cmax.y])
                }
                (Some((smin, smax)), None) => Some([smin.x, smin.y, smax.x, smax.y]),
                (None, Some(dest)) => Some([dest.min.x, dest.min.y, dest.max.x, dest.max.y]),
                (None, None) => None,
            }
        };
        if surface_start < self.mesh.surfaces.len() {
            for entry in &mut self.mesh.surfaces[surface_start..] {
                entry
                    .instance
                    .scale_xy_translate(delta.x, delta.y, scale.x, scale.y);
                entry.clip_rect = transform_clip(entry.clip_rect);
            }
        }
        if border_beam_start < self.mesh.border_beams.len() {
            for beam in &mut self.mesh.border_beams[border_beam_start..] {
                beam.scale_xy_translate(delta.x, delta.y, scale.x, scale.y);
                let src_clip = if beam.clip_rect[2] >= beam.clip_rect[0]
                    && beam.clip_rect[3] >= beam.clip_rect[1]
                {
                    Some(beam.clip_rect)
                } else {
                    None
                };
                beam.clip_rect = transform_clip(src_clip).unwrap_or([0.0, 0.0, -1.0, -1.0]);
            }
        }
    }

    /// Translates `filter_layers` and `backdrop_requests` appended after the
    /// supplied checkpoints so `LayerBlur` / `BackgroundBlur` / `Glass` bounds
    /// stay locked to their host widgets during scroll/translate passes.
    pub fn translate_effects_since(
        &mut self,
        filter_layer_start: usize,
        backdrop_request_start: usize,
        delta: Vec2,
    ) {
        if delta.length_squared() <= f32::EPSILON {
            return;
        }
        if filter_layer_start < self.mesh.filter_layers.len() {
            for layer in &mut self.mesh.filter_layers[filter_layer_start..] {
                *layer = layer.translate(delta);
            }
        }
        if backdrop_request_start < self.mesh.backdrop_requests.len() {
            for req in &mut self.mesh.backdrop_requests[backdrop_request_start..] {
                *req = req.translate(delta);
            }
        }
    }

    /// Scales and translates `filter_layers` and `backdrop_requests` appended
    /// after the supplied checkpoints to match transformed vertex geometry.
    pub fn scale_xy_translate_effects_since(
        &mut self,
        filter_layer_start: usize,
        backdrop_request_start: usize,
        delta: Vec2,
        scale: Vec2,
    ) {
        if filter_layer_start < self.mesh.filter_layers.len() {
            for layer in &mut self.mesh.filter_layers[filter_layer_start..] {
                *layer = layer.scale_xy_translate(delta, scale);
            }
        }
        if backdrop_request_start < self.mesh.backdrop_requests.len() {
            for req in &mut self.mesh.backdrop_requests[backdrop_request_start..] {
                *req = req.scale_xy_translate(delta, scale);
            }
        }
    }

    /// Translates geometry appended after the supplied checkpoints without
    /// rebuilding or re-tessellating it. Source clips move with the subtree and
    /// are intersected with `destination_clip` in final paint coordinates.
    pub fn translate_since(
        &mut self,
        vertex_start: usize,
        glyph_start: usize,
        delta: Vec2,
        destination_clip: Option<Rect>,
    ) {
        debug_assert!(vertex_start <= self.mesh.vertices.len());
        debug_assert!(glyph_start <= self.mesh.glyphs.len());
        if delta.length_squared() <= f32::EPSILON {
            return;
        }

        for vertex in &mut self.mesh.vertices[vertex_start..] {
            vertex.pos += delta;
            let (clip_min, clip_max) =
                translate_subtree_clip(vertex.clip_min, vertex.clip_max, delta, destination_clip);
            vertex.clip_min = clip_min;
            vertex.clip_max = clip_max;
        }
        for glyph in &mut self.mesh.glyphs[glyph_start..] {
            glyph.min += delta;
            glyph.max += delta;
            let (clip_min, clip_max) =
                translate_subtree_clip(glyph.clip_min, glyph.clip_max, delta, destination_clip);
            glyph.clip_min = clip_min;
            glyph.clip_max = clip_max;
        }
    }

    /// Transforms only appended geometry with `p * scale + delta`. Analytic
    /// rounded primitives carry pixel-space UV/data, while sampled images and
    /// glyphs keep their sampling coordinates. Invalid input or overflow leaves
    /// the entire mesh unchanged.
    pub fn scale_translate_since(
        &mut self,
        vertex_start: usize,
        glyph_start: usize,
        delta: Vec2,
        scale: f32,
        destination_clip: Option<Rect>,
    ) -> Result<(), &'static str> {
        self.scale_xy_translate_since(
            vertex_start,
            glyph_start,
            delta,
            Vec2::splat(scale),
            destination_clip,
        )
    }

    /// Anisotropic variant of [`Self::scale_translate_since`], transforming
    /// appended geometry with `(p.x * scale.x + delta.x, p.y * scale.y + delta.y)`.
    pub fn scale_xy_translate_since(
        &mut self,
        vertex_start: usize,
        glyph_start: usize,
        delta: Vec2,
        scale: Vec2,
        destination_clip: Option<Rect>,
    ) -> Result<(), &'static str> {
        if !scale.x.is_finite()
            || !scale.y.is_finite()
            || scale.x <= 0.0
            || scale.y <= 0.0
            || !finite_paint_point(delta)
        {
            return Err("transform requires a finite positive scale and finite translation");
        }
        if vertex_start > self.mesh.vertices.len() || glyph_start > self.mesh.glyphs.len() {
            return Err("transform checkpoint exceeds mesh bounds");
        }
        if destination_clip.is_some_and(|clip| {
            !finite_paint_point(clip.min)
                || !finite_paint_point(clip.max)
                || clip.min.x > clip.max.x
                || clip.min.y > clip.max.y
        }) {
            return Err("destination clip must be finite and ordered");
        }
        // Check every result before mutating so even numeric overflow is atomic.
        for vertex in &self.mesh.vertices[vertex_start..] {
            scaled_vertex(*vertex, delta, scale, destination_clip)?;
        }
        for glyph in &self.mesh.glyphs[glyph_start..] {
            scaled_glyph(*glyph, delta, scale, destination_clip)?;
        }
        for vertex in &mut self.mesh.vertices[vertex_start..] {
            *vertex = scaled_vertex(*vertex, delta, scale, destination_clip)?;
        }
        for glyph in &mut self.mesh.glyphs[glyph_start..] {
            *glyph = scaled_glyph(*glyph, delta, scale, destination_clip)?;
        }
        Ok(())
    }

    /// Saves all append-only paint buffers, including merged draw-range tails.
    pub fn checkpoint(&self) -> UiMeshCheckpoint {
        self.mesh.checkpoint()
    }

    /// 对自检查点以来尚未携带更内层圆角裁剪、且裁剪框等于 `rect`（或无界）的顶点与字形
    /// 写入统一的圆角裁剪半径，不扩大任何子节点已有的更紧矩形裁剪。
    pub fn apply_rounded_clip_since(
        &mut self,
        vertex_start: usize,
        glyph_start: usize,
        rect: Rect,
        radius: f32,
    ) {
        if !radius.is_finite() || radius <= 0.0 {
            return;
        }
        if !finite_paint_point(rect.min)
            || !finite_paint_point(rect.max)
            || rect.max.x <= rect.min.x
            || rect.max.y <= rect.min.y
        {
            return;
        }
        let max_radius = rect.width().min(rect.height()) * 0.5;
        let radius = radius.min(max_radius);
        if radius <= 0.0 {
            return;
        }
        let eps = 1.0e-3;
        let matches_or_unbounded = |min: Vec2, max: Vec2| -> bool {
            let unbounded = min.x.is_infinite()
                && max.x.is_infinite()
                && min.y.is_infinite()
                && max.y.is_infinite();
            if unbounded {
                return true;
            }
            (min.x - rect.min.x).abs() <= eps
                && (min.y - rect.min.y).abs() <= eps
                && (max.x - rect.max.x).abs() <= eps
                && (max.y - rect.max.y).abs() <= eps
        };
        if let Some(vertices) = self.mesh.vertices.get_mut(vertex_start..) {
            for vertex in vertices {
                if vertex.clip_radius <= 0.0
                    && matches_or_unbounded(vertex.clip_min, vertex.clip_max)
                {
                    vertex.clip_min = rect.min;
                    vertex.clip_max = rect.max;
                    vertex.clip_radius = radius;
                }
            }
        }
        if let Some(glyphs) = self.mesh.glyphs.get_mut(glyph_start..) {
            for glyph in glyphs {
                if glyph.clip_radius <= 0.0 && matches_or_unbounded(glyph.clip_min, glyph.clip_max)
                {
                    glyph.clip_min = rect.min;
                    glyph.clip_max = rect.max;
                    glyph.clip_radius = radius;
                }
            }
        }
    }

    pub fn truncate(&mut self, checkpoint: UiMeshCheckpoint) {
        self.mesh.truncate(checkpoint);
    }

    pub fn split_since(
        &mut self,
        vertex_start: usize,
        index_start: usize,
        glyph_start: usize,
    ) -> UiMesh {
        let filter_start = self.mesh.filter_layers.len();
        let backdrop_start = self.mesh.backdrop_requests.len();
        self.split_since_with_effects(
            vertex_start,
            index_start,
            glyph_start,
            filter_start,
            backdrop_start,
        )
    }

    /// Splits appended geometry, glyphs, filter layers, and backdrop snapshot
    /// barriers from the supplied checkpoints into a standalone [`UiMesh`].
    pub fn split_since_with_effects(
        &mut self,
        vertex_start: usize,
        index_start: usize,
        glyph_start: usize,
        filter_layer_start: usize,
        backdrop_request_start: usize,
    ) -> UiMesh {
        let surface_start = self.mesh.surfaces.len();
        self.split_since_with_effects_and_surfaces(
            vertex_start,
            index_start,
            glyph_start,
            filter_layer_start,
            backdrop_request_start,
            surface_start,
        )
    }

    pub fn split_since_with_effects_and_surfaces(
        &mut self,
        vertex_start: usize,
        index_start: usize,
        glyph_start: usize,
        filter_layer_start: usize,
        backdrop_request_start: usize,
        surface_start: usize,
    ) -> UiMesh {
        let border_beam_start = self.mesh.border_beams.len();
        self.split_since_with_effects_surfaces_and_beams(
            vertex_start,
            index_start,
            glyph_start,
            filter_layer_start,
            backdrop_request_start,
            surface_start,
            border_beam_start,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn split_since_with_effects_surfaces_and_beams(
        &mut self,
        vertex_start: usize,
        index_start: usize,
        glyph_start: usize,
        filter_layer_start: usize,
        backdrop_request_start: usize,
        surface_start: usize,
        border_beam_start: usize,
    ) -> UiMesh {
        debug_assert!(vertex_start <= self.mesh.vertices.len());
        debug_assert!(index_start <= self.mesh.indices.len());
        debug_assert!(glyph_start <= self.mesh.glyphs.len());
        debug_assert!(filter_layer_start <= self.mesh.filter_layers.len());
        debug_assert!(backdrop_request_start <= self.mesh.backdrop_requests.len());
        debug_assert!(surface_start <= self.mesh.surfaces.len());
        debug_assert!(border_beam_start <= self.mesh.border_beams.len());

        let vertices = self.mesh.vertices.split_off(vertex_start);
        let mut indices = self.mesh.indices.split_off(index_start);
        let glyphs = self.mesh.glyphs.split_off(glyph_start);
        let filter_layers = self.mesh.filter_layers.split_off(filter_layer_start);
        let backdrop_requests = self.mesh.backdrop_requests.split_off(backdrop_request_start);
        let surfaces = self.mesh.surfaces.split_off(surface_start);
        let border_beams = self.mesh.border_beams.split_off(border_beam_start);
        let primitive_split = {
            let index_threshold = index_start as u32;
            self.mesh
                .primitives
                .iter()
                .position(|range| range.index_start >= index_threshold)
                .unwrap_or(self.mesh.primitives.len())
        };
        let mut primitives = self.mesh.primitives.split_off(primitive_split);

        let base = vertex_start as u32;
        for index in &mut indices {
            debug_assert!(*index >= base);
            *index -= base;
        }

        let index_offset = index_start as u32;
        for range in &mut primitives {
            debug_assert!(range.index_start >= index_offset);
            range.index_start -= index_offset;
        }

        let mut retained_draw_ranges = Vec::new();
        let mut split_draw_ranges = Vec::new();
        for range in self.mesh.draw_ranges.drain(..) {
            match range.kind {
                UiDrawKind::BeginFilterLayer | UiDrawKind::EndFilterLayer => {
                    let threshold = filter_layer_start as u32;
                    if range.start < threshold {
                        retained_draw_ranges.push(range);
                    } else {
                        split_draw_ranges.push(UiDrawRange {
                            start: range.start - threshold,
                            ..range
                        });
                    }
                }
                UiDrawKind::BackdropSnapshot => {
                    let threshold = backdrop_request_start as u32;
                    if range.start < threshold {
                        retained_draw_ranges.push(range);
                    } else {
                        split_draw_ranges.push(UiDrawRange {
                            start: range.start - threshold,
                            ..range
                        });
                    }
                }
                UiDrawKind::Geometry
                | UiDrawKind::Glyph
                | UiDrawKind::Surface
                | UiDrawKind::BorderBeam => {
                    let threshold = match range.kind {
                        UiDrawKind::Geometry => index_start as u32,
                        UiDrawKind::Glyph => glyph_start as u32,
                        UiDrawKind::Surface => surface_start as u32,
                        UiDrawKind::BorderBeam => border_beam_start as u32,
                        _ => unreachable!(),
                    };
                    let offset = threshold;
                    let end = range.start + range.count;
                    if end <= threshold {
                        retained_draw_ranges.push(range);
                    } else if range.start >= threshold {
                        split_draw_ranges.push(UiDrawRange {
                            start: range.start - offset,
                            ..range
                        });
                    } else {
                        retained_draw_ranges.push(UiDrawRange {
                            count: threshold - range.start,
                            ..range
                        });
                        split_draw_ranges.push(UiDrawRange {
                            start: 0,
                            count: end - threshold,
                            kind: range.kind,
                            live: range.live,
                        });
                    }
                }
            }
        }
        self.mesh.draw_ranges = retained_draw_ranges;

        let mut result = UiMesh {
            paint_images: self.mesh.paint_images.clone(),
            vertices,
            indices,
            glyphs,
            primitives,
            draw_ranges: split_draw_ranges,
            font_mapping: self.mesh.font_mapping,
            image_mapping: self.mesh.image_mapping,
            post_process: Default::default(),
            effect_params: self.mesh.effect_params.clone(),
            filter_layers,
            backdrop_requests,
            surfaces,
            border_beams,
            transform_slots: self.mesh.transform_slots.clone(),
            vertex_transform_ids: if self.mesh.vertex_transform_ids.len() > vertex_start {
                self.mesh.vertex_transform_ids.split_off(vertex_start)
            } else {
                Vec::new()
            },
            glyph_transform_ids: if self.mesh.glyph_transform_ids.len() > glyph_start {
                self.mesh.glyph_transform_ids.split_off(glyph_start)
            } else {
                Vec::new()
            },
            surface_transform_ids: if self.mesh.surface_transform_ids.len() > surface_start {
                self.mesh.surface_transform_ids.split_off(surface_start)
            } else {
                Vec::new()
            },
        };
        self.mesh.compact_paint_images();
        self.mesh.compact_effect_params();
        result.compact_paint_images();
        result.compact_effect_params();
        result
    }

    pub fn can_add_prepared_image(&self) -> bool {
        self.mesh.paint_images.len() < 4096
    }

    pub fn add_prepared_image(
        &mut self,
        image: crate::paint_image::PaintImage,
        rect: Rect,
        color: Color32,
        clip: Option<Rect>,
        radians: f32,
    ) {
        if !self.can_add_prepared_image()
            || !radians.is_finite()
            || !rect.min.x.is_finite()
            || !rect.min.y.is_finite()
            || !rect.max.x.is_finite()
            || !rect.max.y.is_finite()
            || !rect.width().is_finite()
            || !rect.height().is_finite()
            || rect.width() <= 0.0
            || rect.height() <= 0.0
        {
            return;
        }
        let mode = match &image {
            crate::paint_image::PaintImage::Vector(_) => crate::paint_image::VECTOR_IMAGE_MODE,
            crate::paint_image::PaintImage::Raster { .. } => crate::paint_image::RASTER_IMAGE_MODE,
            crate::paint_image::PaintImage::External(_) => crate::paint_image::EXTERNAL_IMAGE_MODE,
        };
        let center = rect.min + (rect.max - rect.min) * 0.5;
        let (sin, cos) = radians.sin_cos();
        let corners = [
            (rect.min, Vec2::ZERO),
            (Vec2::new(rect.max.x, rect.min.y), Vec2::new(1.0, 0.0)),
            (rect.max, Vec2::new(1.0, 1.0)),
            (Vec2::new(rect.min.x, rect.max.y), Vec2::new(0.0, 1.0)),
        ]
        .map(|(point, uv)| {
            let p = point - center;
            let position = center + Vec2::new(p.x * cos - p.y * sin, p.x * sin + p.y * cos);
            (position, uv)
        });
        if corners.iter().any(|(point, _)| !finite_paint_point(*point)) {
            return;
        }
        if let Some(clip) = clip {
            let min = Vec2::new(
                corners
                    .iter()
                    .map(|(p, _)| p.x)
                    .fold(f32::INFINITY, f32::min),
                corners
                    .iter()
                    .map(|(p, _)| p.y)
                    .fold(f32::INFINITY, f32::min),
            );
            let max = Vec2::new(
                corners
                    .iter()
                    .map(|(p, _)| p.x)
                    .fold(f32::NEG_INFINITY, f32::max),
                corners
                    .iter()
                    .map(|(p, _)| p.y)
                    .fold(f32::NEG_INFINITY, f32::max),
            );
            // Test rotated bounds before retaining the source: an invisible image must not
            // consume a frame slot or trigger a later CPU/GPU preparation/upload.
            if !(clip.width() > 0. && clip.height() > 0.)
                || max.x <= clip.min.x
                || min.x >= clip.max.x
                || max.y <= clip.min.y
                || min.y >= clip.max.y
            {
                return;
            }
        }
        let image_index = self.mesh.paint_images.len() as f32;
        self.mesh.paint_images.push(image);
        let base = self.mesh.vertices.len() as u32;
        for (position, uv) in corners {
            self.mesh.vertices.push(
                Vertex::new(position, color)
                    .with_uv(uv)
                    .with_mode(mode)
                    .with_clip(clip)
                    .with_data([image_index, 0.0, 0.0, 0.0]),
            );
        }
        let start = self.mesh.indices.len();
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        self.record_range(UiPrimitiveKind::Fill, start);
    }

    pub fn append_mesh(&mut self, mesh: &UiMesh) {
        self.mesh.append_with_live(mesh, self.live_region_depth > 0);
    }

    /// Allocates a new GPU transform slot (`>= 1`, reserving slot `0` for [`UiTransformSlot::IDENTITY`]).
    pub fn alloc_transform_slot(&mut self, slot: crate::UiTransformSlot) -> u32 {
        self.mesh.alloc_transform_slot(slot)
    }

    /// Tags all vertices, glyphs, and surfaces emitted since `(vertex_start, glyph_start, surface_start)`
    /// with `slot_id`. No-op when `slot_id == 0`.
    pub fn tag_transform_range(
        &mut self,
        slot_id: u32,
        vertex_start: usize,
        glyph_start: usize,
        surface_start: usize,
    ) {
        self.mesh
            .tag_transform_range(slot_id, vertex_start, glyph_start, surface_start);
    }

    /// Returns `true` when every vertex, glyph, and surface emitted since the given cursors
    /// uses `clip` (within `eps`) so a fixed-clip GPU translation (`flags = 0`) preserves exact clipping.
    pub fn range_clips_match(
        &self,
        vertex_start: usize,
        glyph_start: usize,
        surface_start: usize,
        clip: Rect,
        eps: f32,
    ) -> bool {
        let matches = |min: Vec2, max: Vec2| -> bool {
            (min.x - clip.min.x).abs() <= eps
                && (min.y - clip.min.y).abs() <= eps
                && (max.x - clip.max.x).abs() <= eps
                && (max.y - clip.max.y).abs() <= eps
        };
        if self.mesh.vertices[vertex_start..]
            .iter()
            .any(|v| !matches(v.clip_min, v.clip_max))
        {
            return false;
        }
        if self.mesh.glyphs[glyph_start..]
            .iter()
            .any(|g| !matches(g.clip_min, g.clip_max))
        {
            return false;
        }
        if self.mesh.surfaces[surface_start..].iter().any(|s| {
            let Some([x0, y0, x1, y1]) = s.clip_rect else {
                return true;
            };
            !matches(Vec2::new(x0, y0), Vec2::new(x1, y1))
        }) {
            return false;
        }
        true
    }

    /// Returns `true` if any geometry inside the given range already has a non-zero transform slot.
    pub fn range_has_transform_ids(
        &self,
        vertex_start: usize,
        glyph_start: usize,
        surface_start: usize,
    ) -> bool {
        self.mesh
            .vertex_transform_ids
            .get(vertex_start..)
            .is_some_and(|ids| ids.iter().any(|&id| id != 0))
            || self
                .mesh
                .glyph_transform_ids
                .get(glyph_start..)
                .is_some_and(|ids| ids.iter().any(|&id| id != 0))
            || self
                .mesh
                .surface_transform_ids
                .get(surface_start..)
                .is_some_and(|ids| ids.iter().any(|&id| id != 0))
    }

    /// 追加全屏后处理效果到当前帧网格。
    pub fn push_post_process_effect(&mut self, effect: crate::post_process::UiPostProcessEffect) {
        self.mesh.post_process.push_effect(effect);
    }

    /// 追加单个屏幕空间 4 参液化笔刷到全局后处理栈。
    pub fn push_liquify_brush(
        &mut self,
        brush: crate::post_process::UiLiquifyBrush,
        max_warp: f32,
    ) {
        self.mesh.post_process.push_liquify_brush(brush, max_warp);
    }

    pub fn push_liquify_bulge(&mut self, brush: crate::post_process::UiLiquifyBulgeBrush) {
        self.mesh.post_process.push_liquify_bulge(brush);
    }
}
