use std::f32::consts::PI;
#[cfg(test)]
use std::path::Path as StdPath;

use crate::legacy::svg_icon::{SvgIcon, SvgIconError};
use math::color::color32::Color32;
use math::core::Vec2;
use math::path::Path;
use math::path::PathError;
use math::shape2d::{Circle, Ellipse, Rect, RoundedRect};
use math::stroke::{LineCap, Stroke, StrokeKind};

const STROKE_FEATHER: f32 = 1.0;
/// 连续 AA 路径的输入预算，在分配或追加网格前检查。
const MAX_AA_POLYLINE_POINTS: usize = 2048;

struct AnalyticRoundedQuad {
    rect: Rect,
    radius: f32,
    feather: f32,
    stroke_width: f32,
    color: Color32,
    mode: f32,
    kind: UiPrimitiveKind,
    clip: Option<Rect>,
}

fn expand_rect(rect: Rect, amount: f32) -> Rect {
    let padding = Vec2::new(amount, amount);
    Rect::from_min_max(rect.min - padding, rect.max + padding)
}

/// Only cull proven disjoint geometry in the current paint coordinate space. Touching edges,
/// unbounded captures and invalid/unknown bounds retain the existing paint behavior.
fn bounds_outside_clip(bounds: Rect, clip: Option<Rect>) -> bool {
    let Some(clip) = clip else {
        return false;
    };
    if !finite_paint_point(bounds.min)
        || !finite_paint_point(bounds.max)
        || bounds.min.x > bounds.max.x
        || bounds.min.y > bounds.max.y
        || [clip.min.x, clip.min.y, clip.max.x, clip.max.y]
            .iter()
            .any(|value| value.is_nan())
    {
        return false;
    }
    bounds.max.x < clip.min.x
        || bounds.min.x > clip.max.x
        || bounds.max.y < clip.min.y
        || bounds.min.y > clip.max.y
}

fn points_outside_clip(points: impl IntoIterator<Item = Vec2>, clip: Option<Rect>) -> bool {
    if clip.is_none() {
        return false;
    }
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for point in points {
        if !finite_paint_point(point) {
            return false;
        }
        min.x = min.x.min(point.x);
        min.y = min.y.min(point.y);
        max.x = max.x.max(point.x);
        max.y = max.y.max(point.y);
    }
    bounds_outside_clip(Rect::from_min_max(min, max), clip)
}

mod geometry;

use geometry::{
    RoundCap, add_round_cap, normalize_polygon, normalize_polyline, offset_polygon,
    transform_svg_path,
};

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Identifies which retained UI buffer a paint operation references.
pub enum UiDrawKind {
    /// Triangle indices in [`UiMesh::indices`].
    Geometry,
    /// Glyph quads in [`UiMesh::glyphs`].
    Glyph,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// One ordered paint operation in a [`UiMesh`].
///
/// `start` and `count` are triangle-index units for geometry and glyph-quad
/// units for text. Renderers translate both forms into their GPU index buffer.
pub struct UiDrawRange {
    pub kind: UiDrawKind,
    pub start: u32,
    pub count: u32,
}

/// Sampling coordinates used by a retained texture-backed mesh. The identity
/// is opaque to math; the owner defines when pixel locations cease to be valid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureMapping {
    pub identity: u128,
    pub content_epoch: u64,
    pub dimensions: (u32, u32),
}

#[derive(Clone, Debug, Default)]
/// UI 组合出来的网格数据集合。
pub struct UiMesh {
    /// Shared CPU sources; quad vertices index this local frame table.
    pub paint_images: Vec<crate::paint_image::PaintImage>,
    /// 存储所有参与绘制的顶点。
    pub vertices: Vec<Vertex>,
    /// 索引缓冲，用来定义三角形拓扑。
    pub indices: Vec<u32>,
    /// 单独收集的字形四边形数据。
    pub glyphs: Vec<GlyphQuad>,
    /// 将索引缓冲划分成不同语义的区段。
    pub primitives: Vec<UiPrimitiveRange>,
    /// Preserves the original interleaving of geometry, images, and text.
    pub draw_ranges: Vec<UiDrawRange>,
    /// Font/image coordinates are normalized to these resource dimensions.
    /// None denotes manually authored, unversioned sampling coordinates.
    pub font_mapping: Option<TextureMapping>,
    pub image_mapping: Option<TextureMapping>,
}

#[derive(Clone, Copy, Debug)]
pub struct UiMeshCheckpoint {
    paint_images: usize,
    vertices: usize,
    indices: usize,
    glyphs: usize,
    primitives: usize,
    draw_ranges: usize,
    last_draw_range: Option<UiDrawRange>,
}

impl UiMesh {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() && self.indices.is_empty() && self.glyphs.is_empty()
    }

    /// 返回所有已记录的几何区段。
    pub fn primitive_ranges(&self) -> &[UiPrimitiveRange] {
        &self.primitives
    }

    /// Returns paint operations in back-to-front submission order.
    pub fn draw_ranges(&self) -> &[UiDrawRange] {
        &self.draw_ranges
    }

    pub fn checkpoint(&self) -> UiMeshCheckpoint {
        UiMeshCheckpoint {
            paint_images: self.paint_images.len(),
            vertices: self.vertices.len(),
            indices: self.indices.len(),
            glyphs: self.glyphs.len(),
            primitives: self.primitives.len(),
            draw_ranges: self.draw_ranges.len(),
            last_draw_range: self.draw_ranges.last().copied(),
        }
    }

    pub fn truncate(&mut self, checkpoint: UiMeshCheckpoint) {
        self.paint_images.truncate(checkpoint.paint_images);
        self.vertices.truncate(checkpoint.vertices);
        self.indices.truncate(checkpoint.indices);
        self.glyphs.truncate(checkpoint.glyphs);
        self.primitives.truncate(checkpoint.primitives);
        self.draw_ranges.truncate(checkpoint.draw_ranges);
        if let (Some(last), Some(saved)) = (self.draw_ranges.last_mut(), checkpoint.last_draw_range)
        {
            *last = saved;
        }
    }

    pub fn append(&mut self, mesh: &UiMesh) {
        if mesh.is_empty() {
            return;
        }

        // Resource owners must align normalized coordinates before composing.
        debug_assert!(
            self.font_mapping
                .zip(mesh.font_mapping)
                .is_none_or(|(a, b)| a == b)
        );
        debug_assert!(
            self.image_mapping
                .zip(mesh.image_mapping)
                .is_none_or(|(a, b)| a == b)
        );
        self.font_mapping = self.font_mapping.or(mesh.font_mapping);
        self.image_mapping = self.image_mapping.or(mesh.image_mapping);
        let base = self.vertices.len() as u32;
        let image_base = self.paint_images.len();
        self.paint_images.extend_from_slice(&mesh.paint_images);
        if image_base == 0 || mesh.paint_images.is_empty() {
            self.vertices.extend_from_slice(&mesh.vertices);
        } else {
            self.vertices.extend(mesh.vertices.iter().map(|v| {
                let mut v = *v;
                if crate::paint_image::prepared_image_mode(v.mode) {
                    v.data[0] += image_base as f32;
                }
                v
            }));
        }
        let index_offset = self.indices.len() as u32;
        let glyph_offset = self.glyphs.len() as u32;
        self.indices
            .extend(mesh.indices.iter().map(|index| index + base));
        self.glyphs.extend_from_slice(&mesh.glyphs);
        self.primitives
            .extend(mesh.primitives.iter().map(|range| UiPrimitiveRange {
                kind: range.kind,
                index_start: range.index_start + index_offset,
                index_count: range.index_count,
            }));
        if mesh.draw_ranges.is_empty() {
            self.record_draw_range(
                UiDrawKind::Geometry,
                index_offset as usize,
                mesh.indices.len(),
            );
            self.record_draw_range(UiDrawKind::Glyph, glyph_offset as usize, mesh.glyphs.len());
        } else {
            for range in &mesh.draw_ranges {
                let offset = match range.kind {
                    UiDrawKind::Geometry => index_offset,
                    UiDrawKind::Glyph => glyph_offset,
                };
                self.record_draw_range(
                    range.kind,
                    (range.start + offset) as usize,
                    range.count as usize,
                );
            }
        }
    }

    /// Keeps only referenced sources and rewrites frame-local indices after a capture/split.
    pub fn compact_paint_images(&mut self) {
        if self.paint_images.is_empty() {
            return;
        }
        let mut remap = vec![None; self.paint_images.len()];
        let mut kept = Vec::new();
        for vertex in &mut self.vertices {
            if crate::paint_image::prepared_image_mode(vertex.mode) {
                let old = vertex.data[0] as usize;
                if let Some(slot) = remap.get_mut(old) {
                    let new = *slot.get_or_insert_with(|| {
                        let index = kept.len();
                        kept.push(self.paint_images[old].clone());
                        index
                    });
                    vertex.data[0] = new as f32;
                }
            }
        }
        self.paint_images = kept;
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
        self.record_draw_range(UiDrawKind::Geometry, start, end - start);
    }

    fn record_draw_range(&mut self, kind: UiDrawKind, start: usize, count: usize) {
        if count == 0 {
            return;
        }
        let start = start as u32;
        let count = count as u32;
        if let Some(previous) = self.draw_ranges.last_mut()
            && previous.kind == kind
            && previous.start + previous.count == start
        {
            previous.count += count;
            return;
        }
        self.draw_ranges.push(UiDrawRange { kind, start, count });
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);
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
        if !scale.is_finite() || scale <= 0.0 || !finite_paint_point(delta) {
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

    pub fn truncate(&mut self, checkpoint: UiMeshCheckpoint) {
        self.mesh.truncate(checkpoint);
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

        let mut retained_draw_ranges = Vec::new();
        let mut split_draw_ranges = Vec::new();
        for range in self.mesh.draw_ranges.drain(..) {
            let threshold = match range.kind {
                UiDrawKind::Geometry => index_start as u32,
                UiDrawKind::Glyph => glyph_start as u32,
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
                });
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
        };
        self.mesh.compact_paint_images();
        result.compact_paint_images();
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);
    }

    pub fn append_mesh(&mut self, mesh: &UiMesh) {
        self.mesh.append(mesh);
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
        self.mesh.record_draw_range(UiDrawKind::Geometry, start, 6);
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
        self.mesh.record_draw_range(UiDrawKind::Geometry, start, 6);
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);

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
        self.mesh.record_draw_range(UiDrawKind::Glyph, start, 1);
        self
    }

    pub fn finish(self) -> UiMesh {
        self.mesh
    }

    fn tessellate_convex_polygon(&mut self, points: &[Vec2], color: Color32, clip: Option<Rect>) {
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
        self.mesh.record_range(UiPrimitiveKind::Fill, start);
    }

    fn tessellate_convex_polygon_aa(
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
        self.mesh.record_range(UiPrimitiveKind::Stroke, start);
    }

    fn stroke_open_polyline_aa(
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
    fn stroke_colored_polyline_aa(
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
        self.mesh.record_range(UiPrimitiveKind::Stroke, start);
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
        self.mesh.record_range(UiPrimitiveKind::Stroke, start);
    }
}

fn finite_paint_point(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}

fn scaled_vertex(
    mut vertex: Vertex,
    delta: Vec2,
    scale: f32,
    destination_clip: Option<Rect>,
) -> Result<Vertex, &'static str> {
    vertex.pos = vertex.pos * scale + delta;
    if !finite_paint_point(vertex.pos) {
        return Err("transformed vertex is not finite");
    }
    if vertex.mode < -0.5 {
        // ui.wgsl analytic modes: UV is local distance from the shape center;
        // data is half-size, radius, and stroke width / shadow blur in pixels.
        vertex.uv *= scale;
        for value in &mut vertex.data {
            *value *= scale;
        }
        if !finite_paint_point(vertex.uv) || vertex.data.iter().any(|value| !value.is_finite()) {
            return Err("transformed analytic dimensions are not finite");
        }
    } else if vertex.mode > 5.5 && vertex.mode <= 8.5 {
        // Texture SDF keeps atlas UVs; distance range and effect width use the
        // transformed pixel units. Prepared image indices (modes 9+) stay intact.
        vertex.data[0] *= scale;
        vertex.data[1] *= scale;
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
    Ok(vertex)
}

fn scaled_glyph(
    mut glyph: GlyphQuad,
    delta: Vec2,
    scale: f32,
    destination_clip: Option<Rect>,
) -> Result<GlyphQuad, &'static str> {
    glyph.min = glyph.min * scale + delta;
    glyph.max = glyph.max * scale + delta;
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
    Ok(glyph)
}

fn scaled_subtree_clip(
    min: Vec2,
    max: Vec2,
    delta: Vec2,
    scale: f32,
    destination_clip: Option<Rect>,
) -> Result<(Vec2, Vec2), &'static str> {
    let scaled_min = min * scale;
    let scaled_max = max * scale;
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

fn translate_subtree_clip(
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

fn polyline_miter(points: &[Vec2], index: usize) -> Vec2 {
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
fn polyline_join_miter(previous: Vec2, current: Vec2, next: Vec2) -> Vec2 {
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

#[cfg(test)]
#[path = "paint/clipping_tests.rs"]
mod clipping_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn attributed_convex_paints_preserve_attributes_clip_and_reject_nonfinite_geometry() {
        let clip = Rect::from_min_max(Vec2::ZERO, Vec2::splat(8.0));
        let vertices = [
            Vec2::ZERO,
            Vec2::new(8.0, 0.0),
            Vec2::splat(8.0),
            Vec2::new(0.0, 8.0),
        ]
        .map(|pos| {
            Vertex::new(pos, Color32::white())
                .with_mode(13.0)
                .with_data([0.2, 0.3, 0.4, 0.5])
        });
        let mut builder = UiMeshBuilder::new();
        builder.add_convex_polygon_with_attributes(&vertices, Some(clip));
        let before = builder.mesh.clone();
        assert_eq!((before.vertices.len(), before.indices.len()), (4, 6));
        assert!(before.vertices.iter().all(|v| v.clip_min == clip.min
            && v.clip_max == clip.max
            && v.data == [0.2, 0.3, 0.4, 0.5]));
        builder.add_convex_polygon_with_attributes(&vertices[..2], Some(clip));
        builder.add_convex_polygon_with_attributes(&vec![vertices[0]; 129], Some(clip));
        for index in 0..4 {
            let mut invalid = vertices;
            match index {
                0 => invalid[0].pos.x = f32::INFINITY,
                1 => invalid[0].uv.y = f32::NAN,
                2 => invalid[0].mode = f32::INFINITY,
                _ => invalid[0].data[3] = f32::NAN,
            }
            builder.add_convex_polygon_with_attributes(&invalid, Some(clip));
        }
        let invisible = vertices.map(|mut v| {
            v.pos += Vec2::splat(20.0);
            v
        });
        builder.add_convex_polygon_with_attributes(&invisible, Some(clip));
        assert_eq!(builder.mesh.vertices, before.vertices);
        assert_eq!(builder.mesh.indices, before.indices);
    }

    #[test]
    fn clipped_prepared_images_do_not_retain_sources_or_consume_mesh_slots() {
        use crate::paint_image::PaintImage;
        use std::sync::Arc;
        let pixels: Arc<[u8]> = vec![255; 16].into();
        let image = || PaintImage::Raster {
            pixels: pixels.clone(),
            width: 2,
            height: 2,
        };
        let mut builder = UiMeshBuilder::new();
        let clip = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
        // Enough hidden draws to exhaust the per-mesh image limit before the fix.
        for i in 0..5000 {
            builder.add_prepared_image(
                image(),
                Rect::from_min_max(
                    Vec2::new(200. + i as f32, 10.),
                    Vec2::new(220. + i as f32, 30.),
                ),
                Color32::white(),
                Some(clip),
                0.,
            );
        }
        assert_eq!(
            Arc::strong_count(&pixels),
            1,
            "clipped images must not retain CPU pixel payloads"
        );
        // Only the rotated bounds enter the viewport: testing the source rect is incorrect.
        builder.add_prepared_image(
            image(),
            Rect::from_min_max(Vec2::new(101., 40.), Vec2::new(105., 60.)),
            Color32::white(),
            Some(clip),
            std::f32::consts::FRAC_PI_2,
        );
        builder.add_prepared_image(
            image(),
            Rect::from_min_max(Vec2::new(90., 20.), Vec2::new(120., 40.)),
            Color32::white(),
            Some(clip),
            0.,
        );
        let mesh = builder.finish();
        assert_eq!(mesh.paint_images.len(), 2);
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len(), 12);
    }
    use super::*;
    use std::fs;

    #[test]
    fn rejected_svg_rolls_back_only_its_own_mesh() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(8.0)),
            Some(Color32::white()),
            None,
        );
        let before = builder.mesh.clone();
        let icon = SvgIcon::parse(r#"<svg viewBox="0 0 1 1"><path d="M0 0 L1 0 L1 1 Z" fill="ffffff"/><path fill="ffffff" d="M0 0 Q1000000 1 1 1"/></svg>"#).unwrap();
        assert!(
            builder
                .add_svg_icon(
                    &icon,
                    Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0)),
                    SvgIconOptions::default()
                )
                .is_err()
        );
        assert_eq!(builder.mesh.vertices.len(), before.vertices.len());
        assert_eq!(builder.mesh.indices, before.indices);
        assert_eq!(builder.mesh.draw_ranges, before.draw_ranges);
        let invalid = math::PathBuilder::new()
            .move_to(Vec2::new(f32::NAN, 0.0))
            .build();
        assert!(
            builder
                .add_path(&invalid, Some(Color32::white()), None)
                .is_err()
        );
        assert_eq!(builder.mesh.vertices.len(), before.vertices.len());
        assert!(
            SvgIcon::parse(r#"<svg viewBox="0 0 1 1"><path d="M0 0 Q1e300 1 1 1"/></svg>"#)
                .is_err()
        );
    }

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
    fn subtree_zoom_preserves_image_sampling_and_glyphs_and_old_geometry() {
        let mut builder = UiMeshBuilder::new();
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(30.0, 40.0));
        builder.add_rect(rect, Some(Color32::white()), None);
        let prefix = builder.mesh.vertices.clone();
        let start = builder.vertex_count();
        // Prepared images encode a resource index in data[0], never a length.
        for mode in [1.0, 2.0, 3.0, 4.0, 5.0, 9.0, 10.0, 11.0] {
            builder.add_quad_with_attributes(
                rect,
                Color32::white(),
                Vec2::new(0.2, 0.3),
                Vec2::new(0.7, 0.8),
                mode,
                [3.0, 0.4, 0.5, 0.6],
                None,
            );
        }
        let original = builder.mesh.vertices[start..].to_vec();
        let glyph = GlyphQuad {
            min: rect.min,
            max: rect.max,
            uv_min: Vec2::new(20.0, 30.0),
            uv_max: Vec2::new(40.0, 60.0),
            color: Color32::white(),
            clip_min: Vec2::splat(f32::NEG_INFINITY),
            clip_max: Vec2::splat(f32::INFINITY),
        };
        builder.add_text_quad(glyph);
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.0));
        let delta = Vec2::new(5.0, -2.0);
        builder
            .scale_translate_since(start, 0, delta, 2.0, Some(viewport))
            .unwrap();
        assert_eq!(&builder.mesh.vertices[..start], prefix);
        for (before, after) in original.iter().zip(&builder.mesh.vertices[start..]) {
            assert_eq!(after.pos, before.pos * 2.0 + delta);
            assert_eq!(after.uv, before.uv);
            assert_eq!(after.data, before.data);
            assert_eq!(after.clip_min, viewport.min);
            assert_eq!(after.clip_max, viewport.max);
        }
        let transformed = builder.mesh.glyphs[0];
        assert_eq!(transformed.min, glyph.min * 2.0 + delta);
        assert_eq!(transformed.max, glyph.max * 2.0 + delta);
        assert_eq!(transformed.uv_min, glyph.uv_min);
        assert_eq!(transformed.uv_max, glyph.uv_max);
        assert_eq!(transformed.clip_min, viewport.min);
        assert_eq!(transformed.clip_max, viewport.max);
    }

    #[test]
    fn subtree_zoom_scales_analytic_and_texture_sdf_distances() {
        let mut builder = UiMeshBuilder::new();
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(60.0, 80.0));
        builder.add_analytic_rounded_rect_with_clip(
            rect,
            6.0,
            1.0,
            Some(Color32::white()),
            Some(Stroke::new(2.0, Color32::black())),
            None,
        );
        builder.add_analytic_rounded_rect_shadow_with_clip(
            RoundedRect::new(rect, 6.0_f32),
            Vec2::new(2.0, 3.0),
            1.0,
            4.0,
            Color32::black(),
            None,
        );
        for mode in [6.0, 7.0, 8.0] {
            builder.add_quad_with_attributes(
                rect,
                Color32::white(),
                Vec2::ZERO,
                Vec2::splat(1.0),
                mode,
                [12.0, 3.0, 0.0, 0.0],
                None,
            );
        }
        let before = builder.mesh.vertices.clone();
        builder
            .scale_translate_since(0, 0, Vec2::new(4.0, 6.0), 0.5, None)
            .unwrap();
        for (old, new) in before.iter().zip(&builder.mesh.vertices) {
            assert_eq!(new.pos, old.pos * 0.5 + Vec2::new(4.0, 6.0));
            if old.mode < -0.5 {
                assert_eq!(new.uv, old.uv * 0.5);
                for index in 0..4 {
                    assert_eq!(new.data[index], old.data[index] * 0.5);
                }
            } else {
                assert_eq!(new.uv, old.uv);
                assert_eq!(new.data, [6.0, 1.5, 0.0, 0.0]);
            }
        }
    }

    #[test]
    fn invalid_subtree_zoom_is_atomic_and_identity_zoom_still_clips() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.0)),
            Some(Color32::white()),
            None,
        );
        let before = builder.mesh.clone();
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::MAX] {
            assert!(
                builder
                    .scale_translate_since(0, 0, Vec2::ZERO, scale, None)
                    .is_err()
            );
            assert_eq!(builder.mesh.vertices, before.vertices);
            assert_eq!(builder.mesh.indices, before.indices);
            assert_eq!(builder.mesh.draw_ranges, before.draw_ranges);
        }
        let clip = Rect::from_min_max(Vec2::splat(2.0), Vec2::splat(10.0));
        builder
            .scale_translate_since(0, 0, Vec2::ZERO, 1.0, Some(clip))
            .unwrap();
        assert!(
            builder
                .mesh
                .vertices
                .iter()
                .all(|v| v.clip_min == clip.min && v.clip_max == clip.max)
        );
    }

    #[test]
    fn subtree_translation_moves_geometry_but_keeps_viewport_clip_fixed() {
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 80.0));
        let delta = Vec2::new(-6.0, -12.0);
        let source_clip = Rect::from_min_max(viewport.min - delta, viewport.max - delta);
        let mut builder = UiMeshBuilder::new();
        let vertex_start = builder.vertex_count();
        let glyph_start = builder.glyph_count();
        builder.add_rect_with_clip(
            Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(50.0, 40.0)),
            Some(Color32::white()),
            None,
            Some(source_clip),
        );

        builder.translate_since(vertex_start, glyph_start, delta, Some(viewport));
        let mesh = builder.finish();
        assert_eq!(mesh.vertices[0].pos, Vec2::new(4.0, 8.0));
        assert!(
            mesh.vertices
                .iter()
                .all(|vertex| vertex.clip_min == viewport.min && vertex.clip_max == viewport.max)
        );
    }

    #[test]
    fn draw_ranges_preserve_geometry_and_glyph_interleaving_through_split_and_append() {
        let glyph = GlyphQuad {
            min: Vec2::ZERO,
            max: Vec2::splat(8.0),
            uv_min: Vec2::ZERO,
            uv_max: Vec2::splat(1.0),
            color: Color32::white(),
            clip_min: Vec2::splat(f32::NEG_INFINITY),
            clip_max: Vec2::splat(f32::INFINITY),
        };
        let mut builder = UiMeshBuilder::new();
        builder.add_text_quad(glyph);
        let capture_vertex = builder.vertex_count();
        let capture_index = builder.index_count();
        let capture_glyph = builder.glyph_count();
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.0)),
            Some(Color32::black()),
            None,
        );
        builder.add_text_quad(glyph);

        let overlay = builder.split_since(capture_vertex, capture_index, capture_glyph);
        let base = builder.finish();
        assert_eq!(base.draw_ranges[0].kind, UiDrawKind::Glyph);
        assert_eq!(
            overlay
                .draw_ranges
                .iter()
                .map(|range| range.kind)
                .collect::<Vec<_>>(),
            vec![UiDrawKind::Geometry, UiDrawKind::Glyph]
        );

        let mut compositor = UiMeshBuilder::new();
        compositor.append_mesh(&base);
        compositor.append_mesh(&overlay);
        let composed = compositor.finish();
        assert_eq!(
            composed
                .draw_ranges
                .iter()
                .map(|range| range.kind)
                .collect::<Vec<_>>(),
            vec![UiDrawKind::Glyph, UiDrawKind::Geometry, UiDrawKind::Glyph]
        );
    }

    #[test]
    fn checkpoint_truncates_a_transient_overlay_without_losing_base_ranges() {
        let mut builder = UiMeshBuilder::new();
        builder.add_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(12.0)),
            Some(Color32::white()),
            None,
        );
        let mut mesh = builder.finish();
        let checkpoint = mesh.checkpoint();
        let base_indices = mesh.indices.clone();
        let base_ranges = mesh.draw_ranges.clone();

        let mut overlay = UiMeshBuilder::new();
        overlay.add_rect(
            Rect::from_min_max(Vec2::splat(2.0), Vec2::splat(8.0)),
            Some(Color32::black()),
            None,
        );
        mesh.append(&overlay.finish());
        assert!(mesh.indices.len() > base_indices.len());

        mesh.truncate(checkpoint);
        assert_eq!(mesh.indices, base_indices);
        assert_eq!(mesh.draw_ranges, base_ranges);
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
    fn polyline_aa_builds_one_continuous_solid_and_feather_strip() {
        let points = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(20.0, 5.0),
        ];
        let mut builder = UiMeshBuilder::new();
        builder.add_polyline_aa(&points, Stroke::new(4.0, Color32::white()), 1.0);

        let mesh = builder.finish();
        assert_eq!(mesh.vertices.len(), points.len() * 4);
        assert_eq!(mesh.indices.len(), (points.len() - 1) * 3 * 6);
        assert_eq!(
            mesh.vertices
                .iter()
                .filter(|vertex| vertex.color.a() == 0)
                .count(),
            points.len() * 2
        );
        assert_eq!(
            mesh.vertices
                .iter()
                .filter(|vertex| vertex.color.a() == 255)
                .count(),
            points.len() * 2
        );
        assert_eq!(mesh.primitive_ranges().len(), 1);
        assert_eq!(mesh.primitive_ranges()[0].kind, UiPrimitiveKind::Stroke);
    }

    #[test]
    fn polyline_aa_centers_the_feather_on_the_requested_width() {
        let points = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)];
        let mut builder = UiMeshBuilder::new();
        builder.add_polyline_aa(&points, Stroke::new(4.0, Color32::white()), 1.0);

        let mesh = builder.finish();
        let first_row = &mesh.vertices[..4];
        assert!((first_row[0].pos.y - 2.5).abs() < 1.0e-4);
        assert!((first_row[1].pos.y - 1.5).abs() < 1.0e-4);
        assert!((first_row[2].pos.y + 1.5).abs() < 1.0e-4);
        assert!((first_row[3].pos.y + 2.5).abs() < 1.0e-4);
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
        let path = math::path::PathBuilder::new()
            .move_to(Vec2::new(0.0, 0.0))
            .quadratic_to(Vec2::new(0.5, 1.0), Vec2::new(1.0, 0.0))
            .close()
            .build();
        let mut builder = UiMeshBuilder::new();
        builder
            .add_path(&path, Some(Color32::white()), None)
            .unwrap();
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
    fn rounded_rect_aa_adds_centered_coverage_fringe() {
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(44.0, 24.0));
        let rounded = RoundedRect::new(rect, 12.0);
        let mut builder = UiMeshBuilder::new();
        builder.add_rounded_rect_aa_with_clip(rounded, 8, 1.0, Some(Color32::white()), None, None);

        let mesh = builder.finish();
        assert!(mesh.vertices.iter().any(|vertex| vertex.color.a() == 0));
        assert!(mesh.vertices.iter().any(|vertex| vertex.pos.x < 0.0));
        assert!(mesh.vertices.iter().any(|vertex| vertex.pos.x > 44.0));
        assert_eq!(
            mesh.primitive_ranges()
                .iter()
                .filter(|range| range.kind == UiPrimitiveKind::Fill)
                .count(),
            2,
            "the solid interior and coverage fringe should be separate fill ranges"
        );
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
        let path = math::path::PathBuilder::new()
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
        fill_builder
            .add_path(&path, Some(Color32::white()), None)
            .unwrap();
        let fill_mesh = fill_builder.finish();
        fill_mesh
            .write_obj(StdPath::new("assets/tests/bezier_path_fill.obj"))
            .expect("bezier fill obj");
        assert!(fill_mesh.indices.len() >= 6);

        let mut stroke_builder = UiMeshBuilder::new();
        stroke_builder
            .add_path(
                &path,
                None,
                Some(Stroke::new(4.0, Color32::white()).with_line_cap(LineCap::Round)),
            )
            .unwrap();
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

        let mut builder = math::path::PathBuilder::new();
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
        mesh_builder
            .add_path(
                &path,
                None,
                Some(Stroke::new(6.0, Color32::white()).with_line_cap(LineCap::Round)),
            )
            .unwrap();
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
