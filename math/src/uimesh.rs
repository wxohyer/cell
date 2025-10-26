use std::f32::consts::PI;
#[cfg(test)]
use std::path::Path as StdPath;

use crate::color::color32::Color32;
use crate::core::Vec2;
use crate::io::svg_icon::{SvgIcon, SvgIconError};
use crate::path::{Path, PathBuilder, PathCommand};
use crate::shape2d::{Circle, Ellipse, Rect, RoundedRect};
use crate::stroke::{LineCap, Stroke, StrokeKind};

const STROKE_FEATHER: f32 = 1.0;

#[derive(Clone, Copy, Debug)]
/// 控制将 SVG 图标转换为几何数据时的附加选项。
pub struct SvgIconOptions {
    /// 是否保持 SVG 的原始纵横比。若为 `false`，则会按目标矩形的宽高分别缩放。
    pub preserve_aspect_ratio: bool,
    /// 覆盖所有路径的填充颜色。如果为 `None`，则使用 SVG 中的 `fill` 属性。
    pub fill: Option<Color32>,
    /// 覆盖所有路径的描边颜色。如果为 `None`，则使用 SVG 中的 `stroke` 属性。
    pub stroke_color: Option<Color32>,
    /// 覆盖所有路径的描边宽度（像素）。如果为 `None`，则使用 SVG 中的 `stroke-width`。
    pub stroke_width: Option<f32>,
}

impl Default for SvgIconOptions {
    fn default() -> Self {
        Self {
            preserve_aspect_ratio: true,
            fill: None,
            stroke_color: None,
            stroke_width: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 网格中的单个顶点，包含绘制所需的所有属性。
pub struct Vertex {
    /// 顶点在屏幕空间中的位置。
    pub pos: Vec2,
    /// 顶点自身的颜色。
    pub color: Color32,
    /// 与纹理采样对应的 UV 坐标。
    pub uv: Vec2,
    /// 自定义的模式或类型参数，由着色器解析。
    pub mode: f32,
    /// 裁剪区域的最小角坐标。
    ///
    /// UI 中的很多组件都需要局部裁剪（例如滚动区域、带圆角的面板）。
    /// 为了在着色器中快速判断一个片元是否应该被绘制，顶点会携带
    /// 对应裁剪矩形的最小/最大边界，从而可以在 GPU 端执行一次简单的
    /// 范围检测，将超出区域的像素直接舍弃。
    pub clip_min: Vec2,
    /// 裁剪区域的最大角坐标。
    pub clip_max: Vec2,
    /// 额外的着色器数据通道，按需使用。
    pub data: [f32; 4],
}

impl Vertex {
    pub fn new(pos: Vec2, color: Color32) -> Self {
        Self {
            pos,
            color,
            uv: Vec2::ZERO,
            mode: 0.0,
            clip_min: Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            clip_max: Vec2::new(f32::INFINITY, f32::INFINITY),
            data: [0.0; 4],
        }
    }

    pub fn with_uv(mut self, uv: Vec2) -> Self {
        self.uv = uv;
        self
    }

    pub fn with_mode(mut self, mode: f32) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_clip(mut self, clip: Option<Rect>) -> Self {
        if let Some(rect) = clip {
            self.clip_min = rect.min;
            self.clip_max = rect.max;
        }
        self
    }

    pub fn with_data(mut self, data: [f32; 4]) -> Self {
        self.data = data;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 用于描述字体字形的矩形区域。
pub struct GlyphQuad {
    /// 字形矩形的左下角坐标。
    pub min: Vec2,
    /// 字形矩形的右上角坐标。
    pub max: Vec2,
    /// 纹理区域的左下角 UV 坐标。
    pub uv_min: Vec2,
    /// 纹理区域的右上角 UV 坐标。
    pub uv_max: Vec2,
    /// 渲染该字形时使用的颜色。
    pub color: Color32,
    /// 字形可见区域的裁剪最小坐标。
    pub clip_min: Vec2,
    /// 字形可见区域的裁剪最大坐标。
    pub clip_max: Vec2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// UI 几何的三角形类型，用于调试渲染等场景。
pub enum UiPrimitiveKind {
    /// 填充面片，通常来源于矩形、圆形等实体区域。
    Fill,
    /// 描边面片，来源于描边/轮廓构建的几何。
    Stroke,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// 描述一段连续索引所对应的几何类型。
pub struct UiPrimitiveRange {
    /// 几何类型。
    pub kind: UiPrimitiveKind,
    /// 索引缓冲中的起始位置。
    pub index_start: u32,
    /// 索引数量（始终为 3 的倍数）。
    pub index_count: u32,
}

#[derive(Clone, Debug, Default)]
/// UI 组合出来的网格数据集合。
pub struct UiMesh {
    /// 存储所有参与绘制的顶点。
    pub vertices: Vec<Vertex>,
    /// 索引缓冲，用来定义三角形拓扑。
    pub indices: Vec<u32>,
    /// 单独收集的字形四边形数据。
    pub glyphs: Vec<GlyphQuad>,
    /// 将索引缓冲划分成不同语义的区段。
    pub primitives: Vec<UiPrimitiveRange>,
}

impl UiMesh {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() && self.indices.is_empty() && self.glyphs.is_empty()
    }

    /// 返回所有已记录的几何区段。
    pub fn primitive_ranges(&self) -> &[UiPrimitiveRange] {
        &self.primitives
    }

    fn push_vertex(&mut self, vertex: Vertex) -> u32 {
        let index = self.vertices.len() as u32;
        self.vertices.push(vertex);
        index
    }

    fn push_triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn record_range(&mut self, kind: UiPrimitiveKind, start: usize) {
        let end = self.indices.len();
        if end <= start {
            return;
        }
        self.primitives.push(UiPrimitiveRange {
            kind,
            index_start: start as u32,
            index_count: (end - start) as u32,
        });
    }
}

/// 用于逐步构建 UI 网格的辅助类型。
pub struct UiMeshBuilder {
    /// 正在累积的网格数据。
    mesh: UiMesh,
    /// 曲线细分的精度阈值。
    tessellation_tolerance: f32,
}

impl Default for UiMeshBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl UiMeshBuilder {
    pub fn new() -> Self {
        Self {
            mesh: UiMesh::default(),
            tessellation_tolerance: 0.25,
        }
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
        let icon = SvgIcon::from_str(svg)?;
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

            self.add_path_with_clip(&transformed, fill_color, stroke, clip);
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
        if let Some(color) = fill {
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
            self.mesh.record_range(UiPrimitiveKind::Fill, start);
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);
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

    pub fn split_since(
        &mut self,
        vertex_start: usize,
        index_start: usize,
        glyph_start: usize,
    ) -> UiMesh {
        debug_assert!(vertex_start <= self.mesh.vertices.len());
        debug_assert!(index_start <= self.mesh.indices.len());
        debug_assert!(glyph_start <= self.mesh.glyphs.len());

        let vertices = self.mesh.vertices.split_off(vertex_start);
        let mut indices = self.mesh.indices.split_off(index_start);
        let glyphs = self.mesh.glyphs.split_off(glyph_start);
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

        UiMesh {
            vertices,
            indices,
            glyphs,
            primitives,
        }
    }

    pub fn append_mesh(&mut self, mesh: &UiMesh) {
        if mesh.is_empty() {
            return;
        }

        let base = self.mesh.vertices.len() as u32;
        self.mesh.vertices.extend_from_slice(&mesh.vertices);
        let index_offset = self.mesh.indices.len() as u32;
        self.mesh
            .indices
            .extend(mesh.indices.iter().map(|index| index + base));
        self.mesh.glyphs.extend_from_slice(&mesh.glyphs);
        self.mesh
            .primitives
            .extend(mesh.primitives.iter().map(|range| UiPrimitiveRange {
                kind: range.kind,
                index_start: range.index_start + index_offset,
                index_count: range.index_count,
            }));
    }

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

    pub fn add_polygon_shadow(
        &mut self,
        points: &[Vec2],
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
    ) -> &mut Self {
        self.tessellate_convex_polygon_shadow(points, offset, spread, blur, fill_color);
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
        let points = rounded.to_path(segments_per_corner);
        self.add_polygon_shadow(&points, offset, spread, blur, fill_color)
    }

    pub fn tessellate_convex_polygon_shadow(
        &mut self,
        points: &[Vec2],
        offset: Vec2,
        spread: f32,
        blur: f32,
        fill_color: Color32,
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

        self.tessellate_convex_polygon(&spread_offset, fill_color, None);

        let blur = blur.max(0.0);
        if blur <= f32::EPSILON {
            return true;
        }

        let outer = offset_polygon(&base, spread + blur);
        if outer.len() != spread_offset.len() {
            return false;
        }

        let base_index = self.mesh.vertices.len() as u32;
        for &pos in &spread_offset {
            self.mesh.vertices.push(Vertex::new(pos, fill_color));
        }

        let transparent = fill_color.with_alpha(0);
        for &pos in &outer {
            self.mesh.vertices.push(Vertex::new(pos, transparent));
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);

        true
    }

    pub fn add_path(
        &mut self,
        path: &Path,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
    ) -> &mut Self {
        self.add_path_with_clip(path, fill, stroke, None)
    }

    pub fn add_path_with_clip(
        &mut self,
        path: &Path,
        fill: Option<Color32>,
        stroke: Option<Stroke>,
        clip: Option<Rect>,
    ) -> &mut Self {
        let contours = path.contours(self.tessellation_tolerance);
        let fill_color = fill;
        let stroke = stroke.filter(|s| s.is_visible());
        for contour in contours {
            if contour.closed {
                if let Some(color) = fill_color {
                    self.tessellate_convex_polygon(&contour.points, color, clip);
                }
            }
            if let Some(stroke) = stroke {
                self.stroke_polyline(&contour.points, stroke, contour.closed, stroke.kind, clip);
            }
        }
        self
    }

    pub fn add_quadratic_bezier(
        &mut self,
        start: Vec2,
        ctrl: Vec2,
        end: Vec2,
        stroke: Stroke,
    ) -> &mut Self {
        if !stroke.is_visible() {
            return self;
        }
        let path = crate::path::PathBuilder::new()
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
    ) -> &mut Self {
        if !stroke.is_visible() {
            return self;
        }
        let path = crate::path::PathBuilder::new()
            .move_to(start)
            .cubic_to(ctrl0, ctrl1, end)
            .build();
        self.add_path(&path, None, Some(stroke))
    }

    pub fn add_text_quad(&mut self, quad: GlyphQuad) -> &mut Self {
        self.mesh.glyphs.push(quad);
        self
    }

    pub fn add_glyph(&mut self, quad: GlyphQuad) -> &mut Self {
        self.mesh.glyphs.push(quad);
        self
    }

    pub fn finish(self) -> UiMesh {
        self.mesh
    }

    fn tessellate_convex_polygon(&mut self, points: &[Vec2], color: Color32, clip: Option<Rect>) {
        let unique_points = normalize_polygon(points);
        if unique_points.len() < 3 {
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);
    }

    fn stroke_polyline(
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
            let transparent = stroke.color.with_alpha(0);
            let base = self.mesh.vertices.len() as u32;
            self.mesh
                .vertices
                .push(Vertex::new(from + left_inner, stroke.color).with_clip(clip));
            self.mesh
                .vertices
                .push(Vertex::new(from + right_inner, stroke.color).with_clip(clip));
            self.mesh
                .vertices
                .push(Vertex::new(to + left_inner, stroke.color).with_clip(clip));
            self.mesh
                .vertices
                .push(Vertex::new(to + right_inner, stroke.color).with_clip(clip));

            if (left_outer_offset - left_inner_offset).abs() > f32::EPSILON {
                self.mesh
                    .vertices
                    .push(Vertex::new(from + left_outer, transparent).with_clip(clip));
                self.mesh
                    .vertices
                    .push(Vertex::new(to + left_outer, transparent).with_clip(clip));
            }
            if (right_outer_offset - right_inner_offset).abs() > f32::EPSILON {
                self.mesh
                    .vertices
                    .push(Vertex::new(from + right_outer, transparent).with_clip(clip));
                self.mesh
                    .vertices
                    .push(Vertex::new(to + right_outer, transparent).with_clip(clip));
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

        if stroke.line_cap == LineCap::Round && !dirs.is_empty() {
            let start_dir = -dirs[0];
            add_round_cap(
                &mut self.mesh,
                points[0],
                start_dir,
                half_width,
                feather,
                stroke.color,
                true,
                clip,
            );
            let end_dir = *dirs.last().unwrap();
            let end_point = *points.last().unwrap();
            add_round_cap(
                &mut self.mesh,
                end_point,
                end_dir,
                half_width,
                feather,
                stroke.color,
                false,
                clip,
            );
        }
        self.mesh.record_range(UiPrimitiveKind::Stroke, start);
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
            if outer_offset.abs() > f32::EPSILON {
                let outer_feather_offset = if outer_offset >= 0.0 {
                    outer_offset + feather
                } else {
                    outer_offset - feather
                };
                let outer_feather = offset_polygon(ring, outer_feather_offset);
                if outer_feather.len() == count {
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
            }

            if inner_offset.abs() > f32::EPSILON {
                let inner_feather_offset = if inner_offset >= 0.0 {
                    inner_offset + feather
                } else {
                    inner_offset - feather
                };
                let inner_feather = offset_polygon(ring, inner_feather_offset);
                if inner_feather.len() == count {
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
        }
        self.mesh.record_range(UiPrimitiveKind::Stroke, start);
    }
}

fn offset_polygon(points: &[Vec2], offset: f32) -> Vec<Vec2> {
    if points.len() < 3 || offset.abs() <= f32::EPSILON {
        return points.to_vec();
    }

    let orientation = if polygon_signed_area(points) >= 0.0 {
        -1.0
    } else {
        1.0
    };

    let mut result = Vec::with_capacity(points.len());
    for i in 0..points.len() {
        let current = points[i];
        let prev = points[(i + points.len() - 1) % points.len()];
        let next = points[(i + 1) % points.len()];

        let dir_prev = (current - prev).normalize_or_zero();
        let dir_next = (next - current).normalize_or_zero();

        let normal_prev = dir_prev.perp() * orientation;
        let normal_next = dir_next.perp() * orientation;

        let mut miter = (normal_prev + normal_next).normalize_or_zero();
        if miter.length_squared() == 0.0 {
            miter = normal_prev;
        }

        let denom = miter.dot(normal_prev).abs().max(1.0e-3);
        let limit = offset.abs() * 8.0;
        let miter_length = (offset / denom).clamp(-limit, limit);
        result.push(current + miter * miter_length);
    }

    result
}

fn normalize_polygon(points: &[Vec2]) -> Vec<Vec2> {
    let mut result = Vec::new();
    for &point in points {
        if result.last().copied() != Some(point) {
            result.push(point);
        }
    }
    if result.len() >= 2 && result.first() == result.last() {
        result.pop();
    }
    result
}

fn transform_svg_path(path: &Path, view_min: Vec2, scale: Vec2, offset: Vec2) -> Path {
    let mut builder = PathBuilder::new();
    for command in path.commands() {
        builder = match *command {
            PathCommand::MoveTo(p) => {
                builder.move_to(transform_svg_point(p, view_min, scale, offset))
            }
            PathCommand::LineTo(p) => {
                builder.line_to(transform_svg_point(p, view_min, scale, offset))
            }
            PathCommand::QuadraticTo { ctrl, to } => builder.quadratic_to(
                transform_svg_point(ctrl, view_min, scale, offset),
                transform_svg_point(to, view_min, scale, offset),
            ),
            PathCommand::CubicTo { ctrl0, ctrl1, to } => builder.cubic_to(
                transform_svg_point(ctrl0, view_min, scale, offset),
                transform_svg_point(ctrl1, view_min, scale, offset),
                transform_svg_point(to, view_min, scale, offset),
            ),
            PathCommand::Close => builder.close(),
        };
    }
    builder.build()
}

fn transform_svg_point(point: Vec2, view_min: Vec2, scale: Vec2, offset: Vec2) -> Vec2 {
    Vec2::new(
        (point.x - view_min.x) * scale.x + offset.x,
        (point.y - view_min.y) * scale.y + offset.y,
    )
}

fn normalize_polyline(points: &[Vec2], closed: bool) -> Vec<Vec2> {
    let mut result = Vec::new();
    for &point in points {
        if result.last().copied() != Some(point) {
            result.push(point);
        }
    }
    if closed
        && let (Some(first), Some(last)) = (result.first().copied(), result.last().copied())
        && first != last
    {
        result.push(first);
    }
    result
}

fn polygon_signed_area(points: &[Vec2]) -> f32 {
    if points.len() < 3 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..points.len() {
        let p0 = points[i];
        let p1 = points[(i + 1) % points.len()];
        area += p0.x * p1.y - p1.x * p0.y;
    }
    area * 0.5
}

fn add_round_cap(
    mesh: &mut UiMesh,
    center: Vec2,
    dir: Vec2,
    radius: f32,
    feather: f32,
    color: Color32,
    start: bool,
    clip: Option<Rect>,
) {
    let angle = dir.y.atan2(dir.x);
    let (start_angle, end_angle) = if start {
        (angle + PI / 2.0, angle - PI / 2.0)
    } else {
        (angle - PI / 2.0, angle + PI / 2.0)
    };
    let steps = 12;
    let transparent = color.with_alpha(0);
    let inner_radius = (radius - feather).max(0.0);

    if inner_radius <= f32::EPSILON {
        let center_index = mesh.push_vertex(Vertex::new(center, color).with_clip(clip));
        let mut outer_indices = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let ang = start_angle + (end_angle - start_angle) * t;
            let offset = Vec2::new(ang.cos(), ang.sin()) * radius;
            outer_indices
                .push(mesh.push_vertex(Vertex::new(center + offset, transparent).with_clip(clip)));
        }
        for i in 0..steps {
            mesh.push_triangle(center_index, outer_indices[i], outer_indices[i + 1]);
        }
        return;
    }

    let center_index = mesh.push_vertex(Vertex::new(center, color).with_clip(clip));
    let mut inner_indices = Vec::with_capacity(steps + 1);
    let mut outer_indices = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let ang = start_angle + (end_angle - start_angle) * t;
        let dir_vec = Vec2::new(ang.cos(), ang.sin());
        inner_indices.push(
            mesh.push_vertex(Vertex::new(center + dir_vec * inner_radius, color).with_clip(clip)),
        );
        outer_indices.push(
            mesh.push_vertex(Vertex::new(center + dir_vec * radius, transparent).with_clip(clip)),
        );
    }
    for i in 0..steps {
        mesh.push_triangle(center_index, inner_indices[i], inner_indices[i + 1]);
        mesh.push_triangle(inner_indices[i], outer_indices[i], inner_indices[i + 1]);
        mesh.push_triangle(inner_indices[i + 1], outer_indices[i], outer_indices[i + 1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rectangle_fill_creates_two_triangles() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(2.0, 1.0)),
            Some(Color32::white()),
            None,
        );
        let mesh = builder.finish();
        let path = StdPath::new("assets/tests/rect_fill.obj");
        mesh.write_obj(path).expect("write rect obj");
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices.len(), 6);
    }

    #[test]
    fn circle_generates_vertices() {
        let mut builder = UiMeshBuilder::new();
        builder.add_circle(
            Circle::new(Vec2::ZERO, 1.0),
            16,
            Some(Color32::white()),
            None,
        );
        let mesh = builder.finish();
        assert!(mesh.vertices.len() >= 16);
        assert!(mesh.indices.len() >= 3 * 14);
    }

    #[test]
    fn polygon_stroke_generates_quads() {
        let mut builder = UiMeshBuilder::new();
        let points = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.5, 1.0),
        ];
        builder.add_polygon(&points, None, Some(Stroke::new(0.1, Color32::white())));
        let mesh = builder.finish();
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.indices.is_empty());
    }

    #[test]
    fn stroke_kind_inside_and_outside_affect_bounds() {
        let square = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ];

        let inside_stroke = Stroke::new(0.2, Color32::white()).with_kind(StrokeKind::Inside);
        let mut inside_builder = UiMeshBuilder::new();
        inside_builder.add_polygon(&square, None, Some(inside_stroke));
        let inside_mesh = inside_builder.finish();
        let mut min_inside = Vec2::new(f32::INFINITY, f32::INFINITY);
        let mut max_inside = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for vertex in &inside_mesh.vertices {
            min_inside.x = min_inside.x.min(vertex.pos.x);
            min_inside.y = min_inside.y.min(vertex.pos.y);
            max_inside.x = max_inside.x.max(vertex.pos.x);
            max_inside.y = max_inside.y.max(vertex.pos.y);
        }
        assert!(min_inside.x >= -1.0e-3);
        assert!(min_inside.y >= -1.0e-3);
        assert!(max_inside.x <= 1.0 + 1.0e-3);
        assert!(max_inside.y <= 1.0 + 1.0e-3);

        let outside_stroke = Stroke::new(0.2, Color32::white()).with_kind(StrokeKind::Outside);
        let mut outside_builder = UiMeshBuilder::new();
        outside_builder.add_polygon(&square, None, Some(outside_stroke));
        let outside_mesh = outside_builder.finish();
        let mut max_extent = f32::NEG_INFINITY;
        for vertex in &outside_mesh.vertices {
            max_extent = max_extent.max(vertex.pos.x.max(vertex.pos.y));
        }
        assert!(max_extent > 1.1);
    }

    #[test]
    fn polygon_shadow_adds_gradient_ring() {
        let triangle = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        ];
        let color = Color32::from_rgba_unmultiplied(10, 20, 30, 200);

        let mut builder = UiMeshBuilder::new();
        builder.add_polygon_shadow(&triangle, Vec2::new(1.0, 2.0), 0.2, 0.3, color);
        let mesh = builder.finish();
        assert!(mesh.vertices.len() >= triangle.len() * 2);
        assert!(mesh.vertices.iter().any(|v| v.color.a() == color.a()));
        assert!(mesh.vertices.iter().any(|v| v.color.a() == 0));
        let (sum_x, sum_y) = mesh
            .vertices
            .iter()
            .fold((0.0, 0.0), |(sx, sy), v| (sx + v.pos.x, sy + v.pos.y));
        let count = mesh.vertices.len() as f32;
        assert!(sum_x / count > 1.0);
        assert!(sum_y / count > 2.0);
    }

    #[test]
    fn tessellate_convex_polygon_shadow_reports_status() {
        let triangle = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        ];
        let mut builder = UiMeshBuilder::new();
        assert!(builder.tessellate_convex_polygon_shadow(
            &triangle,
            Vec2::new(0.0, 0.0),
            0.2,
            0.3,
            Color32::from_rgba_unmultiplied(1, 2, 3, 100),
        ));

        let mut degenerate = UiMeshBuilder::new();
        assert!(!degenerate.tessellate_convex_polygon_shadow(
            &triangle[..2],
            Vec2::ZERO,
            0.1,
            0.2,
            Color32::from_rgba_unmultiplied(4, 5, 6, 50),
        ));
    }

    #[test]
    fn path_with_bezier_generates_geometry() {
        let path = crate::path::PathBuilder::new()
            .move_to(Vec2::new(0.0, 0.0))
            .quadratic_to(Vec2::new(0.5, 1.0), Vec2::new(1.0, 0.0))
            .close()
            .build();
        let mut builder = UiMeshBuilder::new();
        builder.add_path(&path, Some(Color32::white()), None);
        let mesh = builder.finish();
        assert!(mesh.vertices.len() >= 3);
    }

    #[test]
    fn obj_export_contains_vertices_and_faces() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)),
            Some(Color32::white()),
            None,
        );
        let mesh = builder.finish();
        let path = StdPath::new("assets/tests/obj_export_rect.obj");
        mesh.write_obj(path).expect("write obj export");
        let obj = fs::read_to_string(path).expect("read obj export");
        assert!(obj.lines().any(|line| line.starts_with("v 0")));
        assert!(obj.lines().any(|line| line.starts_with("f ")));
    }

    #[test]
    fn rounded_rect_fill_and_stroke() {
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 200.0));
        let rounded = RoundedRect::new(rect, 20.0);

        let mut fill_builder = UiMeshBuilder::new();
        fill_builder.add_rounded_rect(rounded, 6, Some(Color32::white()), None);
        let fill_mesh = fill_builder.finish();
        fill_mesh
            .write_obj(StdPath::new("assets/tests/rounded_rect_fill.obj"))
            .expect("rounded rect fill obj");
        assert!(fill_mesh.indices.len() >= 6);

        let mut stroke_builder = UiMeshBuilder::new();
        let stroke = Stroke::new(5.0, Color32::white()).with_line_cap(LineCap::Round);
        stroke_builder.add_rounded_rect(rounded, 6, None, Some(stroke));
        let stroke_mesh = stroke_builder.finish();
        stroke_mesh
            .write_obj(StdPath::new("assets/tests/rounded_rect_stroke.obj"))
            .expect("rounded rect stroke obj");
        assert!(!stroke_mesh.indices.is_empty());
    }

    #[test]
    fn rounded_rect_fill_with_shadow_to_obj() {
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(160.0, 120.0));
        let rounded = RoundedRect::new(rect, 18.0);
        let points = rounded.to_path(8);

        let mut builder = UiMeshBuilder::new();
        builder.add_rounded_rect(rounded, 8, Some(Color32::from_rgb(210, 220, 235)), None);

        let offset = Vec2::new(6.0, -6.0);
        let spread = 12.0;
        let blur = 18.0;
        let shadow_color = Color32::from_rgba_unmultiplied(0, 0, 0, 140);
        assert!(builder.tessellate_convex_polygon_shadow(
            &points,
            offset,
            spread,
            blur,
            shadow_color,
        ));

        builder.add_rounded_rect_shadow(rounded, 8, offset, spread, blur, shadow_color);
        let mesh = builder.finish();
        let path = StdPath::new("assets/tests/rounded_rect_fill_shadow.obj");
        mesh.write_obj(path)
            .expect("rounded rect fill shadow obj export");

        assert!(mesh.vertices.len() > points.len());
        assert!(mesh.indices.len() >= 6);
        let transparent_vertices = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.color.a() == 0)
            .count();
        assert!(
            transparent_vertices > 0,
            "shadow skirt should fade to transparent"
        );
    }

    #[test]
    fn polygon_fill_and_stroke_to_obj() {
        let points = vec![
            Vec2::new(-60.0, -20.0),
            Vec2::new(0.0, -80.0),
            Vec2::new(60.0, -20.0),
            Vec2::new(80.0, 40.0),
            Vec2::new(0.0, 90.0),
            Vec2::new(-80.0, 40.0),
        ];

        let mut fill_builder = UiMeshBuilder::new();
        fill_builder.add_polygon(&points, Some(Color32::white()), None);
        let fill_mesh = fill_builder.finish();
        fill_mesh
            .write_obj(StdPath::new("assets/tests/polygon_fill.obj"))
            .expect("polygon fill obj");
        assert!(fill_mesh.indices.len() >= 6);

        let mut stroke_builder = UiMeshBuilder::new();
        stroke_builder.add_polygon(
            &points,
            None,
            Some(Stroke::new(6.0, Color32::white()).with_line_cap(LineCap::Round)),
        );
        let stroke_mesh = stroke_builder.finish();
        stroke_mesh
            .write_obj(StdPath::new("assets/tests/polygon_stroke.obj"))
            .expect("polygon stroke obj");
        assert!(!stroke_mesh.indices.is_empty());
    }

    #[test]
    fn bezier_path_fill_and_stroke_to_obj() {
        let path = crate::path::PathBuilder::new()
            .move_to(Vec2::new(-120.0, 0.0))
            .cubic_to(
                Vec2::new(-60.0, 140.0),
                Vec2::new(60.0, -140.0),
                Vec2::new(120.0, 0.0),
            )
            .quadratic_to(Vec2::new(0.0, 60.0), Vec2::new(-120.0, 0.0))
            .close()
            .build();

        let mut fill_builder = UiMeshBuilder::new();
        fill_builder.add_path(&path, Some(Color32::white()), None);
        let fill_mesh = fill_builder.finish();
        fill_mesh
            .write_obj(StdPath::new("assets/tests/bezier_path_fill.obj"))
            .expect("bezier fill obj");
        assert!(fill_mesh.indices.len() >= 6);

        let mut stroke_builder = UiMeshBuilder::new();
        stroke_builder.add_path(
            &path,
            None,
            Some(Stroke::new(4.0, Color32::white()).with_line_cap(LineCap::Round)),
        );
        let stroke_mesh = stroke_builder.finish();
        stroke_mesh
            .write_obj(StdPath::new("assets/tests/bezier_path_stroke.obj"))
            .expect("bezier stroke obj");
        assert!(!stroke_mesh.indices.is_empty());
    }

    #[test]
    fn circle_fill_and_stroke_to_obj() {
        let circle = Circle::new(Vec2::ZERO, 75.0);

        let mut fill_builder = UiMeshBuilder::new();
        fill_builder.add_circle(circle, 48, Some(Color32::white()), None);
        let fill_mesh = fill_builder.finish();
        fill_mesh
            .write_obj(StdPath::new("assets/tests/circle_fill.obj"))
            .expect("circle fill obj");
        assert!(fill_mesh.indices.len() >= 96);

        let mut stroke_builder = UiMeshBuilder::new();
        stroke_builder.add_circle(
            circle,
            48,
            None,
            Some(Stroke::new(5.0, Color32::white()).with_line_cap(LineCap::Round)),
        );
        let stroke_mesh = stroke_builder.finish();
        stroke_mesh
            .write_obj(StdPath::new("assets/tests/circle_stroke.obj"))
            .expect("circle stroke obj");
        assert!(!stroke_mesh.indices.is_empty());
    }

    #[test]
    fn ellipse_fill_and_stroke_to_obj() {
        let ellipse = Ellipse::new(Vec2::new(20.0, -10.0), Vec2::new(120.0, 60.0));

        let mut fill_builder = UiMeshBuilder::new();
        fill_builder.add_ellipse(ellipse, 64, Some(Color32::white()), None);
        let fill_mesh = fill_builder.finish();
        fill_mesh
            .write_obj(StdPath::new("assets/tests/ellipse_fill.obj"))
            .expect("ellipse fill obj");
        assert!(fill_mesh.indices.len() >= 120);

        let mut stroke_builder = UiMeshBuilder::new();
        stroke_builder.add_ellipse(
            ellipse,
            64,
            None,
            Some(Stroke::new(5.0, Color32::white()).with_line_cap(LineCap::Round)),
        );
        let stroke_mesh = stroke_builder.finish();
        stroke_mesh
            .write_obj(StdPath::new("assets/tests/ellipse_stroke.obj"))
            .expect("ellipse stroke obj");
        assert!(!stroke_mesh.indices.is_empty());
    }

    #[test]
    /// Create polylines with different line caps and export to OBJ files.
    /// Verify that the meshes are generated and contain indices.
    fn polyline_line_caps_to_obj() {
        let points = [Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)];
        let stroke_width = 6.0;

        let mut flat_builder = UiMeshBuilder::new();
        flat_builder.add_polyline(
            &points,
            Stroke::new(stroke_width, Color32::white()).with_line_cap(LineCap::Flat),
            false,
        );
        let flat_mesh = flat_builder.finish();
        flat_mesh
            .write_obj(StdPath::new("assets/tests/polyline_flat.obj"))
            .expect("flat line obj");
        assert!(!flat_mesh.indices.is_empty());

        let mut square_builder = UiMeshBuilder::new();
        square_builder.add_polyline(
            &points,
            Stroke::new(stroke_width, Color32::white()).with_line_cap(LineCap::Square),
            false,
        );
        let square_mesh = square_builder.finish();
        square_mesh
            .write_obj(StdPath::new("assets/tests/polyline_square.obj"))
            .expect("square line obj");
        assert!(!square_mesh.indices.is_empty());

        let mut round_builder = UiMeshBuilder::new();
        round_builder.add_polyline(
            &points,
            Stroke::new(stroke_width, Color32::white()).with_line_cap(LineCap::Round),
            false,
        );
        let round_mesh = round_builder.finish();
        round_mesh
            .write_obj(StdPath::new("assets/tests/polyline_round.obj"))
            .expect("round line obj");
        assert!(!round_mesh.indices.is_empty());
    }

    #[test]
    fn composite_path_stroke_to_obj() {
        fn arc_points(
            center: Vec2,
            radius: f32,
            start_angle: f32,
            end_angle: f32,
            segments: usize,
        ) -> Vec<Vec2> {
            let mut pts = Vec::new();
            for i in 0..=segments {
                let t = i as f32 / segments as f32;
                let angle = start_angle + (end_angle - start_angle) * t;
                pts.push(Vec2::new(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                ));
            }
            pts
        }

        let mut builder = crate::path::PathBuilder::new();
        builder = builder.move_to(Vec2::new(-150.0, -80.0));
        builder = builder.line_to(Vec2::new(-30.0, -40.0));

        let arc = arc_points(
            Vec2::new(0.0, -10.0),
            50.0,
            -std::f32::consts::PI,
            -std::f32::consts::FRAC_PI_2,
            10,
        );
        for point in arc.into_iter().skip(1) {
            builder = builder.line_to(point);
        }

        builder = builder.quadratic_to(Vec2::new(40.0, 70.0), Vec2::new(90.0, 20.0));
        builder = builder.cubic_to(
            Vec2::new(130.0, -30.0),
            Vec2::new(180.0, 120.0),
            Vec2::new(210.0, -10.0),
        );

        let path = builder.build();
        let mut mesh_builder = UiMeshBuilder::new();
        mesh_builder.add_path(
            &path,
            None,
            Some(Stroke::new(6.0, Color32::white()).with_line_cap(LineCap::Round)),
        );
        let mesh = mesh_builder.finish();
        mesh.write_obj(StdPath::new("assets/tests/composite_path_stroke.obj"))
            .expect("composite path stroke obj");
        assert!(!mesh.indices.is_empty());
    }

    #[test]
    fn svg_icon_paths_generate_geometry() {
        let svg = r##"<svg viewBox="0 0 24 24" stroke="#112233" stroke-width="2" fill="none">
            <path d="M4 12H20M12 4V20" />
        </svg>"##;
        let mut builder = UiMeshBuilder::new();
        builder
            .add_svg_icon_from_str(
                svg,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(24.0)),
                SvgIconOptions::default(),
            )
            .expect("svg icon");
        let mesh = builder.finish();
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.indices.is_empty());
    }
}
