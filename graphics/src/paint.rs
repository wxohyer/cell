//! UI 2D 绘制网格与构建器门面：定义顶点、字形、绘制批次与裁剪辅助，并聚合基础图元、形状路径与三角化子模块。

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
    /// 裁剪区域的圆角半径（`0.0` 表示普通轴对齐矩形裁剪）。
    pub clip_radius: f32,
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
            clip_radius: 0.0,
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

    pub fn with_clip_radius(mut self, radius: f32) -> Self {
        self.clip_radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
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
    /// 字形裁剪区域的圆角半径（`0.0` 表示普通轴对齐矩形裁剪）。
    pub clip_radius: f32,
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
    /// Zero-count barrier beginning a local offscreen filter layer (`start` = index into `filter_layers`).
    BeginFilterLayer,
    /// Zero-count barrier ending a local offscreen filter layer (`start` = index into `filter_layers`).
    EndFilterLayer,
    /// Zero-count barrier capturing backdrop pixels (`start` = index into `backdrop_requests`).
    BackdropSnapshot,
    /// Single-pass instanced `Surface` draws (`start..start+count` in [`UiMesh::surfaces`]).
    Surface,
    /// Sparse Class-C animated `BorderBeam` overlay batch (`start..start+count` in [`UiMesh::border_beams`]).
    BorderBeam,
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
    /// Marks draws belonging to a live interactive canvas (e.g. Blueprint or UI Editor)
    /// so whole-window retained UI caching can keep surrounding chrome cached.
    pub live: bool,
}

/// Sampling coordinates used by a retained texture-backed mesh. The identity
/// is opaque to math; the owner defines when pixel locations cease to be valid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureMapping {
    pub identity: u128,
    pub content_epoch: u64,
    pub dimensions: (u32, u32),
}

/// 32-byte GPU transform slot for zero-recompile scroll, drag, and animation updates.
///
/// Slot `0` is always [`UiTransformSlot::IDENTITY`]. Non-zero slots can be updated in place on the
/// GPU via `UiMeshRenderer::update_transform_slot` without recompiling vertices, re-uploading
/// instances, or invalidating cached `wgpu::RenderBundle`s.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiTransformSlot {
    /// Translation offset `(dx, dy)` in logical pixels.
    pub offset: [f32; 2],
    /// Scale factor `(sx, sy)` around `origin`. Identity is `[1.0, 1.0]`.
    pub scale: [f32; 2],
    /// Scale pivot `(ox, oy)` in logical pixels.
    pub origin: [f32; 2],
    /// Bit 0 ([`Self::FLAG_TRANSFORM_CLIP`]): also transform `clip_min`/`clip_max` (floating drag).
    /// `0`: keep clip rect fixed in viewport space (scroll container content).
    pub flags: u32,
    pub _pad: u32,
}

const _: () = assert!(core::mem::size_of::<UiTransformSlot>() == 32);
const _: () = assert!(core::mem::align_of::<UiTransformSlot>() == 4);

impl Default for UiTransformSlot {
    #[inline]
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl UiTransformSlot {
    pub const FLAG_TRANSFORM_CLIP: u32 = 1;

    pub const IDENTITY: Self = Self {
        offset: [0.0, 0.0],
        scale: [1.0, 1.0],
        origin: [0.0, 0.0],
        flags: 0,
        _pad: 0,
    };

    /// Scroll-content translation: moves geometry/glyphs/surfaces while keeping viewport clip fixed.
    #[inline]
    pub const fn translation(dx: f32, dy: f32) -> Self {
        Self {
            offset: [dx, dy],
            scale: [1.0, 1.0],
            origin: [0.0, 0.0],
            flags: 0,
            _pad: 0,
        }
    }

    /// Floating-panel translation: moves both geometry and its clip rect together.
    #[inline]
    pub const fn floating_translation(dx: f32, dy: f32) -> Self {
        Self {
            offset: [dx, dy],
            scale: [1.0, 1.0],
            origin: [0.0, 0.0],
            flags: Self::FLAG_TRANSFORM_CLIP,
            _pad: 0,
        }
    }

    /// Scale around `origin` followed by `offset`, optionally transforming the clip rect.
    #[inline]
    pub const fn scale_about(
        scale: [f32; 2],
        origin: [f32; 2],
        offset: [f32; 2],
        transform_clip: bool,
    ) -> Self {
        Self {
            offset,
            scale,
            origin,
            flags: if transform_clip {
                Self::FLAG_TRANSFORM_CLIP
            } else {
                0
            },
            _pad: 0,
        }
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        self.offset[0].is_finite()
            && self.offset[1].is_finite()
            && self.scale[0].is_finite()
            && self.scale[1].is_finite()
            && self.origin[0].is_finite()
            && self.origin[1].is_finite()
    }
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
    /// 本帧激活的全屏后处理效果栈（为空时渲染后端零开销直出）。
    pub post_process: crate::post_process::UiPostProcessStack,
    /// 本帧表面特效参数表（为空时零上传、零额外显存）。
    pub effect_params: Vec<crate::effect::UiEffectParam>,
    /// 本帧局部离屏模糊层描述表（Phase 2 `LayerBlur`）。
    pub filter_layers: Vec<crate::effect::UiFilterLayer>,
    /// 本帧背景快照抓取请求表（Phase 3 `BackgroundBlur` / `Glass`）。
    pub backdrop_requests: Vec<crate::effect::UiBackdropRequest>,
    /// 本帧单 Pass Instanced `Surface` 实例列表（为空时零上传、零额外开销）。
    pub surfaces: Vec<crate::surface_gpu::SurfaceDrawEntry>,
    /// 本帧稀疏 `BorderBeam` 流光边框叠加实例列表（为空时零上传、零额外开销）。
    pub border_beams: Vec<crate::surface_gpu::BorderBeamInstance>,
    /// GPU Transform-Only 矩阵槽位表（槽位 0 恒为单位变换；为空时零上传、零额外开销）。
    pub transform_slots: Vec<UiTransformSlot>,
    /// 可选逐顶点变换槽位索引（为空时所有顶点使用槽位 0）。
    pub vertex_transform_ids: Vec<u32>,
    /// 可选逐字形变换槽位索引（为空时所有字形使用槽位 0）。
    pub glyph_transform_ids: Vec<u32>,
    /// 可选逐 Surface 变换槽位索引（为空时所有 Surface 使用槽位 0）。
    pub surface_transform_ids: Vec<u32>,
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
    post_process_effects: usize,
    effect_params: usize,
    filter_layers: usize,
    backdrop_requests: usize,
    surfaces: usize,
    border_beams: usize,
    transform_slots: usize,
    vertex_transform_ids: usize,
    glyph_transform_ids: usize,
    surface_transform_ids: usize,
}

impl UiMesh {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
            && self.indices.is_empty()
            && self.glyphs.is_empty()
            && self.surfaces.is_empty()
            && self.border_beams.is_empty()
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
            post_process_effects: self.post_process.effects.len(),
            effect_params: self.effect_params.len(),
            filter_layers: self.filter_layers.len(),
            backdrop_requests: self.backdrop_requests.len(),
            surfaces: self.surfaces.len(),
            border_beams: self.border_beams.len(),
            transform_slots: self.transform_slots.len(),
            vertex_transform_ids: self.vertex_transform_ids.len(),
            glyph_transform_ids: self.glyph_transform_ids.len(),
            surface_transform_ids: self.surface_transform_ids.len(),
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
        self.post_process
            .effects
            .truncate(checkpoint.post_process_effects);
        self.effect_params.truncate(checkpoint.effect_params);
        self.filter_layers.truncate(checkpoint.filter_layers);
        self.backdrop_requests.truncate(checkpoint.backdrop_requests);
        self.surfaces.truncate(checkpoint.surfaces);
        self.border_beams.truncate(checkpoint.border_beams);
        self.transform_slots.truncate(checkpoint.transform_slots);
        self.vertex_transform_ids
            .truncate(checkpoint.vertex_transform_ids);
        self.glyph_transform_ids
            .truncate(checkpoint.glyph_transform_ids);
        self.surface_transform_ids
            .truncate(checkpoint.surface_transform_ids);
    }

    /// Allocates a new GPU transform slot (`>= 1`, reserving slot `0` for [`UiTransformSlot::IDENTITY`]).
    pub fn alloc_transform_slot(&mut self, slot: UiTransformSlot) -> u32 {
        if self.transform_slots.is_empty() {
            self.transform_slots.push(UiTransformSlot::IDENTITY);
        }
        let id = self.transform_slots.len() as u32;
        self.transform_slots.push(slot);
        id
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
        if slot_id == 0 {
            return;
        }
        if self.vertices.len() > vertex_start {
            self.vertex_transform_ids.resize(self.vertices.len(), 0);
            for id in &mut self.vertex_transform_ids[vertex_start..] {
                if *id == 0 {
                    *id = slot_id;
                }
            }
        }
        if self.glyphs.len() > glyph_start {
            self.glyph_transform_ids.resize(self.glyphs.len(), 0);
            for id in &mut self.glyph_transform_ids[glyph_start..] {
                if *id == 0 {
                    *id = slot_id;
                }
            }
        }
        if self.surfaces.len() > surface_start {
            self.surface_transform_ids.resize(self.surfaces.len(), 0);
            for id in &mut self.surface_transform_ids[surface_start..] {
                if *id == 0 {
                    *id = slot_id;
                }
            }
        }
    }

    pub fn append(&mut self, mesh: &UiMesh) {
        self.append_with_live(mesh, false);
    }

    pub fn append_with_live(&mut self, mesh: &UiMesh, force_live: bool) {
        self.post_process.merge(&mesh.post_process);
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
        let effect_base = self.effect_params.len();
        self.paint_images.extend_from_slice(&mesh.paint_images);
        self.effect_params.extend_from_slice(&mesh.effect_params);
        if (image_base == 0 || mesh.paint_images.is_empty())
            && (effect_base == 0 || mesh.effect_params.is_empty())
        {
            self.vertices.extend_from_slice(&mesh.vertices);
        } else {
            self.vertices.extend(mesh.vertices.iter().map(|v| {
                let mut v = *v;
                if image_base > 0
                    && !mesh.paint_images.is_empty()
                    && crate::paint_image::prepared_image_mode(v.mode)
                {
                    v.data[0] += image_base as f32;
                } else if effect_base > 0
                    && !mesh.effect_params.is_empty()
                    && crate::effect::is_effect_param_mode(v.mode)
                {
                    v.data[0] += effect_base as f32;
                }
                v
            }));
        }
        let index_offset = self.indices.len() as u32;
        let glyph_offset = self.glyphs.len() as u32;
        let filter_offset = self.filter_layers.len() as u32;
        let backdrop_offset = self.backdrop_requests.len() as u32;
        let surface_offset = self.surfaces.len() as u32;
        let border_beam_offset = self.border_beams.len() as u32;
        let transform_offset = if mesh.transform_slots.len() > 1 {
            if self.transform_slots.is_empty() {
                self.transform_slots.push(UiTransformSlot::IDENTITY);
            }
            // Remap source slots `1..N` right after existing slots (source slot `0` stays `0`).
            let offset = (self.transform_slots.len() as u32).saturating_sub(1);
            self.transform_slots
                .extend_from_slice(&mesh.transform_slots[1..]);
            offset
        } else {
            0
        };
        let append_ids = |dst: &mut Vec<u32>,
                          prev_len: usize,
                          src: &[u32],
                          added_len: usize,
                          offset: u32| {
            if src.is_empty() && dst.is_empty() {
                return;
            }
            dst.resize(prev_len, 0);
            for i in 0..added_len {
                let raw = src.get(i).copied().unwrap_or(0);
                dst.push(if raw == 0 { 0 } else { raw + offset });
            }
        };
        append_ids(
            &mut self.vertex_transform_ids,
            base as usize,
            &mesh.vertex_transform_ids,
            mesh.vertices.len(),
            transform_offset,
        );
        append_ids(
            &mut self.glyph_transform_ids,
            glyph_offset as usize,
            &mesh.glyph_transform_ids,
            mesh.glyphs.len(),
            transform_offset,
        );
        append_ids(
            &mut self.surface_transform_ids,
            surface_offset as usize,
            &mesh.surface_transform_ids,
            mesh.surfaces.len(),
            transform_offset,
        );
        self.filter_layers.extend_from_slice(&mesh.filter_layers);
        self.backdrop_requests
            .extend_from_slice(&mesh.backdrop_requests);
        self.surfaces.extend_from_slice(&mesh.surfaces);
        self.border_beams.extend_from_slice(&mesh.border_beams);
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
            self.record_draw_range_with_live(
                UiDrawKind::Geometry,
                index_offset as usize,
                mesh.indices.len(),
                force_live,
            );
            self.record_draw_range_with_live(
                UiDrawKind::Glyph,
                glyph_offset as usize,
                mesh.glyphs.len(),
                force_live,
            );
            self.record_draw_range_with_live(
                UiDrawKind::Surface,
                surface_offset as usize,
                mesh.surfaces.len(),
                force_live,
            );
            self.record_draw_range_with_live(
                UiDrawKind::BorderBeam,
                border_beam_offset as usize,
                mesh.border_beams.len(),
                force_live,
            );
        } else {
            for range in &mesh.draw_ranges {
                match range.kind {
                    UiDrawKind::Geometry => self.record_draw_range_with_live(
                        UiDrawKind::Geometry,
                        (range.start + index_offset) as usize,
                        range.count as usize,
                        force_live || range.live,
                    ),
                    UiDrawKind::Glyph => self.record_draw_range_with_live(
                        UiDrawKind::Glyph,
                        (range.start + glyph_offset) as usize,
                        range.count as usize,
                        force_live || range.live,
                    ),
                    UiDrawKind::BeginFilterLayer | UiDrawKind::EndFilterLayer => {
                        self.draw_ranges.push(UiDrawRange {
                            kind: range.kind,
                            start: range.start + filter_offset,
                            count: 0,
                            live: true,
                        });
                    }
                    UiDrawKind::BackdropSnapshot => {
                        self.draw_ranges.push(UiDrawRange {
                            kind: UiDrawKind::BackdropSnapshot,
                            start: range.start + backdrop_offset,
                            count: 0,
                            live: true,
                        });
                    }
                    UiDrawKind::Surface => self.record_draw_range_with_live(
                        UiDrawKind::Surface,
                        (range.start + surface_offset) as usize,
                        range.count as usize,
                        force_live || range.live,
                    ),
                    UiDrawKind::BorderBeam => self.record_draw_range_with_live(
                        UiDrawKind::BorderBeam,
                        (range.start + border_beam_offset) as usize,
                        range.count as usize,
                        force_live || range.live,
                    ),
                }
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

    /// 仅保留被顶点引用的特效参数条目并重写索引（在捕获/分割后调用）。
    pub fn compact_effect_params(&mut self) {
        if self.effect_params.is_empty() {
            return;
        }
        let mut remap = vec![None; self.effect_params.len()];
        let mut kept = Vec::new();
        for vertex in &mut self.vertices {
            if crate::effect::is_effect_param_mode(vertex.mode) {
                let old = vertex.data[0].max(0.0).round() as usize;
                if let Some(slot) = remap.get_mut(old) {
                    let new = *slot.get_or_insert_with(|| {
                        let index = kept.len();
                        kept.push(self.effect_params[old]);
                        index
                    });
                    vertex.data[0] = new as f32;
                }
            }
        }
        self.effect_params = kept;
    }

    fn push_vertex(&mut self, vertex: Vertex) -> u32 {
        let index = self.vertices.len() as u32;
        self.vertices.push(vertex);
        index
    }

    fn push_triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn record_range_with_live(&mut self, kind: UiPrimitiveKind, start: usize, live: bool) {
        let end = self.indices.len();
        if end <= start {
            return;
        }
        self.primitives.push(UiPrimitiveRange {
            kind,
            index_start: start as u32,
            index_count: (end - start) as u32,
        });
        self.record_draw_range_with_live(UiDrawKind::Geometry, start, end - start, live);
    }

    fn record_draw_range_with_live(
        &mut self,
        kind: UiDrawKind,
        start: usize,
        count: usize,
        live: bool,
    ) {
        if count == 0 {
            return;
        }
        let start = start as u32;
        let count = count as u32;
        if let Some(previous) = self.draw_ranges.last_mut()
            && previous.kind == kind
            && previous.live == live
            && previous.start + previous.count == start
        {
            previous.count += count;
            return;
        }
        self.draw_ranges.push(UiDrawRange {
            kind,
            start,
            count,
            live,
        });
    }
}

/// 用于逐步构建 UI 网格的辅助类型。
pub struct UiMeshBuilder {
    /// 正在累积的网格数据。
    mesh: UiMesh,
    /// 曲线细分的精度阈值。
    tessellation_tolerance: f32,
    /// 当前嵌套的动态画布区域深度（> 0 时记录的绘制区段标记为 live）。
    live_region_depth: usize,
}

impl Default for UiMeshBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl UiMeshBuilder {
    /// 提交一个单 Pass Instanced `Surface` 实例并按画家顺序登记绘制区间。
    pub fn push_surface_instance(
        &mut self,
        instance: crate::surface_gpu::SurfaceInstance,
        clip_rect: Option<[f32; 4]>,
    ) {
        let start = self.mesh.surfaces.len();
        self.mesh
            .surfaces
            .push(crate::surface_gpu::SurfaceDrawEntry {
                instance,
                clip_rect,
            });
        self.mesh.record_draw_range_with_live(
            UiDrawKind::Surface,
            start,
            1,
            self.live_region_depth > 0,
        );
    }

    /// 提交一个稀疏 Class-C `BorderBeam` 流光边框实例并按画家顺序登记绘制区间。
    pub fn push_border_beam(&mut self, instance: crate::surface_gpu::BorderBeamInstance) {
        let start = self.mesh.border_beams.len();
        self.mesh.border_beams.push(instance);
        self.mesh.record_draw_range_with_live(
            UiDrawKind::BorderBeam,
            start,
            1,
            self.live_region_depth > 0,
        );
    }
}

mod effects;
mod primitives;
mod shapes_and_paths;
mod tessellation;

pub use tessellation::open_polyline_aa_bounds;
use tessellation::{finite_paint_point, scaled_glyph, scaled_vertex, translate_subtree_clip};

#[cfg(test)]
#[path = "paint/clipping_tests.rs"]
mod clipping_tests;

#[cfg(test)]
mod tests;
