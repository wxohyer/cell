//! EUI 的保留模式绘制器。
//!
//! 控件只向这里提交矩形、路径、文字和图片等绘制命令，最终统一生成 `UiMesh`。

use cell_graphics::{GlyphQuad, SvgIcon, SvgIconError, SvgIconOptions, UiMesh, UiMeshBuilder};
use math::{Color32, CornerRadii, Rect, RoundedRect, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::widgets::Widget;

use crate::frame::Shadow;

use crate::WidgetId;
use crate::font::{
    FontAtlas, FontFamilyList, FontId, FontRequest, FontRole, TextLayout, TextLayoutOptions,
};
use crate::image::{ImageHandle, ImageInfo, NineSlice, UiTextureAtlas};

mod color_paint;
mod sampling;
mod shapes;
mod surfaces;
mod text_and_media;
pub use sampling::StaleMeshError;
pub(crate) use sampling::{mesh_sampling_current, rebase_mesh, validate_mesh};

/// 保留网格无法与请求的资源或变换组合时的错误。
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum TranslatedMeshError {
    #[error(transparent)]
    Atlas(#[from] StaleMeshError),
    #[error("retained mesh translation requires finite geometry and an ordered finite viewport")]
    InvalidTransform,
}

const ROUNDED_RECT_SEGMENTS_PER_CORNER: usize = 12;
const COVERAGE_AA_FEATHER_PHYSICAL_PIXELS: f32 = 1.0;
const SDF_FILL_MODE: f32 = 6.0;
const SDF_STROKE_MODE: f32 = 7.0;
const SDF_GLOW_MODE: f32 = 8.0;
const SDF_FUSION_MODE: f32 = -4.0;
const COLOR_CHECKERBOARD_MODE: f32 = 12.0;
const COLOR_LINEAR_GRADIENT_MODE: f32 = 13.0;
const SDF_REPULSION_MODE: f32 = 14.0;
const COLOR_GRADIENT_MAX_STOPS: usize = 16;

#[derive(Default)]
pub(crate) struct SurfaceTreeState {
    pub dirty_widget: Option<(WidgetId, &'static str)>,
    pub animated: bool,
}

pub(crate) fn collect_surface_geometry(
    widget: &dyn Widget,
    portals: Option<&HashSet<Uuid>>,
    geometry: &mut Vec<crate::surface::SurfaceGeometry>,
) -> SurfaceTreeState {
    fn visit(
        widget: &dyn Widget,
        parent: Option<WidgetId>,
        portals: Option<&HashSet<Uuid>>,
        geometry: &mut Vec<crate::surface::SurfaceGeometry>,
        state: &mut SurfaceTreeState,
    ) {
        let widget_type = widget.type_name();
        let id = widget.id();
        geometry.push(crate::surface::SurfaceGeometry {
            id,
            parent,
            bounds: widget.bounds(),
            child_translation: widget.children_translation(),
            visibility: widget.visibility(),
            widget_type,
        });
        let animated = widget.needs_frame();
        state.animated |= animated;
        if state.dirty_widget.is_none() && (widget.invalidation().needs_paint() || animated) {
            state.dirty_widget = Some((id, widget_type));
        }
        widget.visit_children(&mut |child| {
            if portals.is_none_or(|portals| !portals.contains(&child.id())) {
                visit(child, Some(id), portals, geometry, state);
            }
        });
    }

    let mut state = SurfaceTreeState::default();
    visit(widget, None, portals, geometry, &mut state);
    state
}

/// 描边样式，封装颜色与宽度，方便调用 MeshBuilder。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    pub color: Color32,
    pub width: f32,
}

impl StrokeStyle {
    /// 从颜色与逻辑线宽构造描边样式。
    pub fn new(color: Color32, width: f32) -> Self {
        Self { color, width }
    }
}

pub(crate) struct ScrollTransformBinding {
    pub owner: WidgetId,
    pub slot_id: u32,
    pub kind: ScrollTransformBindingKind,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ScrollTransformBindingKind {
    Content {
        baked_delta: Vec2,
        overscan: Vec2,
        viewport: Rect,
    },
    ScrollbarThumb {
        axis: crate::layout::panel::ScrollAxis,
        baked: crate::layout::panel::ScrollbarThumbSnapshot,
    },
}

/// 一次 CPU 绘制阶段的网格构建器，拥有绘制顺序、裁剪栈和可选诊断捕获。
///
/// 字体图集为临时独占借用，图片与已准备图标为只读借用；Renderer 不拥有 GPU 纹理、
/// 窗口或控件业务状态。结束绘制后把网格交给 Scene/宿主缓存和提交。
pub struct Renderer<'a> {
    icons: Option<&'a crate::icon_resources::PreparedIconFrame>,
    builder: UiMeshBuilder,
    font: &'a mut FontAtlas,
    images: Option<&'a UiTextureAtlas>,
    clip_stack: Vec<Rect>,
    widget_capture: Option<WidgetCapture>,
    portal_owners: HashSet<Uuid>,
    forced_portal_root: Option<Uuid>,
    surfaces: Option<(&'a mut crate::surface::UiSurfaces, Rect, f32)>,
    root_export: Option<WidgetId>,
    surface_overlays: Option<&'a SurfaceOverlayPaint<'a>>,
    imported_surfaces: Option<(
        HashMap<WidgetId, crate::surface::SurfaceRegistration>,
        Rect,
        f32,
        usize,
    )>,
    paint_resource_revision: u64,
    inside_surface: bool,
    painting_embedded_scene: bool,
    surface_depth: usize,
    surface_replacements: Option<SurfaceReplacements>,
    transformed_paint_depth: usize,
    paint_scale: f32,
    transform_slot_depth: usize,
    scroll_cull_queried: std::cell::Cell<bool>,
    scroll_transform_bindings: Vec<ScrollTransformBinding>,
}

/// 当前捕获中的控件绘制范围及父跨度索引，记录原始网格顺序。
#[derive(Clone, Debug)]
struct WidgetCaptureSpan {
    id: Uuid,
    widget_type: &'static str,
    parent: Option<usize>,
    index_start: usize,
    index_end: usize,
    glyph_start: usize,
    glyph_end: usize,
}

/// 显式诊断捕获的跨度表与活动控件栈，普通绘制不分配该状态。
#[derive(Clone, Debug, Default)]
struct WidgetCapture {
    spans: Vec<WidgetCaptureSpan>,
    active: Vec<usize>,
}

/// 导出阶段取得的完整控件跨度，不拥有控件或独立网格。
#[derive(Clone, Debug)]
pub(crate) struct CapturedWidgetSpan {
    pub id: Uuid,
    pub widget_type: &'static str,
    pub parent: Option<usize>,
    pub index_start: usize,
    pub index_end: usize,
    pub glyph_start: usize,
    pub glyph_end: usize,
}

/// 一次局部网格捕获的起始游标，由同一 Renderer 结束捕获后提取相应输出。
#[derive(Clone, Copy, Debug)]
pub struct RenderCapture {
    vertex_start: usize,
    index_start: usize,
    glyph_start: usize,
    filter_layer_start: usize,
    backdrop_request_start: usize,
    surface_start: usize,
    border_beam_start: usize,
}

struct SurfaceReplacements {
    origin: RenderCapture,
    samples: Vec<SurfaceReplacement>,
}

struct SurfaceReplacement {
    from: RenderCapture,
    to: RenderCapture,
    image: cell_graphics::paint_image::ExternalImageId,
    rect: Rect,
    clip: Option<Rect>,
}

type SurfaceOverlayPaint<'a> = dyn Fn(WidgetId, &mut Renderer<'_>) + 'a;

impl RenderCapture {
    fn relative_to(self, origin: Self) -> Self {
        Self {
            vertex_start: self.vertex_start - origin.vertex_start,
            index_start: self.index_start - origin.index_start,
            glyph_start: self.glyph_start - origin.glyph_start,
            filter_layer_start: self.filter_layer_start - origin.filter_layer_start,
            backdrop_request_start: self.backdrop_request_start - origin.backdrop_request_start,
            surface_start: self.surface_start - origin.surface_start,
            border_beam_start: self.border_beam_start - origin.border_beam_start,
        }
    }
}

impl SurfaceReplacements {
    fn apply(self, direct: &UiMesh) -> UiMesh {
        let mut prefix = UiMeshBuilder::new();
        prefix.append_mesh(direct);
        let mut tail = Vec::with_capacity(self.samples.len());
        for sample in self.samples.into_iter().rev() {
            let to = sample.to.relative_to(self.origin);
            let suffix = prefix.split_since_with_effects_surfaces_and_beams(
                to.vertex_start,
                to.index_start,
                to.glyph_start,
                to.filter_layer_start,
                to.backdrop_request_start,
                to.surface_start,
                to.border_beam_start,
            );
            let from = sample.from.relative_to(self.origin);
            prefix.split_since_with_effects_surfaces_and_beams(
                from.vertex_start,
                from.index_start,
                from.glyph_start,
                from.filter_layer_start,
                from.backdrop_request_start,
                from.surface_start,
                from.border_beam_start,
            );
            tail.push((sample, suffix));
        }
        for (sample, suffix) in tail.into_iter().rev() {
            add_surface_quad(&mut prefix, sample.image, sample.rect, sample.clip);
            prefix.append_mesh(&suffix);
        }
        prefix.finish()
    }
}

fn add_surface_quad(
    builder: &mut UiMeshBuilder,
    image: cell_graphics::paint_image::ExternalImageId,
    rect: Rect,
    clip: Option<Rect>,
) {
    builder.add_prepared_image(
        cell_graphics::paint_image::PaintImage::External(image),
        rect,
        Color32::white(),
        clip,
        0.0,
    );
}

fn fit_borders(first: f32, second: f32, available: f32) -> (f32, f32) {
    let total = first + second;
    if total <= available || total <= f32::EPSILON {
        return (first, second);
    }
    let scale = available.max(0.0) / total;
    (first * scale, second * scale)
}

fn uniform_corner_radius(radii: CornerRadii) -> Option<f32> {
    let radius = radii.top_left;
    ((radii.top_right - radius).abs() <= 1.0e-4
        && (radii.bottom_right - radius).abs() <= 1.0e-4
        && (radii.bottom_left - radius).abs() <= 1.0e-4)
        .then_some(radius)
}

/// Envelope of the analytic rounded rectangle and its optional shadow.
/// Mixed corners use the general polygon path and need an independent bound.
pub(crate) fn analytic_rounded_paint_bounds(
    rect: Rect,
    rounding: CornerRadii,
    stroke_width: f32,
    shadow: Option<Shadow>,
    font_scale: f32,
) -> Option<Rect> {
    uniform_corner_radius(RoundedRect::new(rect, rounding).normalized_radii())?;
    let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / font_scale.max(1.0e-3);
    let fringe = Vec2::splat((feather + stroke_width.max(0.0)) * 0.5);
    let mut bounds = Rect::from_min_max(rect.min - fringe, rect.max + fringe);
    if let Some(shadow) = shadow.filter(|shadow| shadow.color.a() > 0) {
        let fringe = Vec2::splat(shadow.spread.max(0.0) + shadow.blur.max(0.0) + 1.0);
        bounds = union_paint_bounds(
            bounds,
            Rect::from_min_max(
                rect.min + shadow.offset - fringe,
                rect.max + shadow.offset + fringe,
            ),
        );
    }
    Some(bounds)
}

pub(crate) fn union_paint_bounds(a: Rect, b: Rect) -> Rect {
    Rect::from_min_max(
        Vec2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
        Vec2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
    )
}

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let mut min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Vec2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y));
    if min.x > max.x {
        min.x = max.x;
    }
    if min.y > max.y {
        min.y = max.y;
    }
    Rect::from_min_max(min, max)
}

fn finite_paint_point(value: Vec2) -> bool {
    value.x.is_finite() && value.y.is_finite()
}

fn clip_bounds(clip: Option<Rect>) -> (Vec2, Vec2) {
    match clip {
        Some(rect) => (rect.min, rect.max),
        None => (
            Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            Vec2::new(f32::INFINITY, f32::INFINITY),
        ),
    }
}

const IMAGE_MODE: f32 = 5.0;

#[cfg(test)]
#[path = "renderer/shadow_clip_tests.rs"]
mod shadow_clip_tests;

#[cfg(test)]
mod tests;
