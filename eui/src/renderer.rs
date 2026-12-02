//! EUI 的保留模式绘制器。
//!
//! 控件只向这里提交矩形、路径、文字和图片等绘制命令，最终统一生成 `UiMesh`。

use cell_graphics::{GlyphQuad, SvgIcon, SvgIconError, SvgIconOptions, UiMesh, UiMeshBuilder};
use math::{Circle, Color32, CornerRadii, Rect, RoundedRect, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::widgets::Widget;

use crate::frame::Shadow;

use crate::WidgetId;
use crate::font::{
    FontAtlas, FontFamilyList, FontId, FontRequest, FontRole, TextLayout, TextLayoutOptions,
};
use crate::icon_resources::IconPaintReads;
use crate::image::{ImageHandle, ImageInfo, NineSlice, UiTextureAtlas};

mod sampling;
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

fn color_paint_rect_valid(rect: Rect) -> bool {
    [
        rect.min.x,
        rect.min.y,
        rect.max.x,
        rect.max.y,
        rect.width(),
        rect.height(),
    ]
    .into_iter()
    .all(f32::is_finite)
        && rect.width() > 0.0
        && rect.height() > 0.0
}

fn color_paint_contour(rect: Rect, radius: f32) -> Vec<Vec2> {
    let radius = radius
        .max(0.0)
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    if radius == 0.0 {
        return rect.corners().to_vec();
    }
    let corners = [
        (
            Vec2::new(rect.min.x + radius, rect.min.y + radius),
            std::f32::consts::PI,
        ),
        (
            Vec2::new(rect.max.x - radius, rect.min.y + radius),
            std::f32::consts::PI * 1.5,
        ),
        (Vec2::new(rect.max.x - radius, rect.max.y - radius), 0.0),
        (
            Vec2::new(rect.min.x + radius, rect.max.y - radius),
            std::f32::consts::FRAC_PI_2,
        ),
    ];
    let mut points = Vec::with_capacity(36);
    for (center, start) in corners {
        for segment in 0..=8 {
            let angle = start + segment as f32 * (std::f32::consts::FRAC_PI_2 / 8.0);
            let (sin, cos) = angle.sin_cos();
            points.push(center + Vec2::new(cos, sin) * radius);
        }
    }
    points
}

fn color_paint_rgba(color: Color32) -> [f32; 4] {
    color.to_rgba().map(|channel| channel as f32 / 255.0)
}

fn color_paint_premultiplied(color: Color32) -> [f32; 4] {
    let [r, g, b, a] = color_paint_rgba(color);
    [r * a, g * a, b * a, a]
}

fn color_paint_offset(point: Vec2, direction: Vec2, center: Vec2, extent: f32) -> f32 {
    let delta = point - center;
    0.5 + (delta.x * direction.x + delta.y * direction.y) / extent
}

fn color_paint_clip(
    contour: &[Vec2],
    direction: Vec2,
    center: Vec2,
    extent: f32,
    boundary: f32,
    keep_upper: bool,
) -> Vec<Vec2> {
    let Some(mut previous) = contour.last().copied() else {
        return Vec::new();
    };
    let mut previous_offset = color_paint_offset(previous, direction, center, extent);
    let mut previous_inside = if keep_upper {
        previous_offset >= boundary
    } else {
        previous_offset <= boundary
    };
    let mut output = Vec::with_capacity(contour.len() + 2);
    for &current in contour {
        let current_offset = color_paint_offset(current, direction, center, extent);
        let current_inside = if keep_upper {
            current_offset >= boundary
        } else {
            current_offset <= boundary
        };
        if current_inside != previous_inside {
            let t =
                ((boundary - previous_offset) / (current_offset - previous_offset)).clamp(0.0, 1.0);
            output.push(previous + (current - previous) * t);
        }
        if current_inside {
            output.push(current);
        }
        previous = current;
        previous_offset = current_offset;
        previous_inside = current_inside;
    }
    output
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
    surface_icon_reads: Option<IconPaintReads>,
    inside_surface: bool,
    surface_depth: usize,
    surface_replacements: Option<SurfaceReplacements>,
    transformed_paint_depth: usize,
    paint_scale: f32,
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
            let suffix = prefix.split_since(to.vertex_start, to.index_start, to.glyph_start);
            let from = sample.from.relative_to(self.origin);
            prefix.split_since(from.vertex_start, from.index_start, from.glyph_start);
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

impl<'a> Renderer<'a> {
    /// 创建本轮 CPU 绘制器，借用字体与可选图片图集并初始化独立网格和裁剪栈。
    pub fn new(font: &'a mut FontAtlas, images: Option<&'a UiTextureAtlas>) -> Self {
        Self {
            icons: None,
            builder: UiMeshBuilder::new(),
            font,
            images,
            clip_stack: Vec::new(),
            widget_capture: None,
            portal_owners: HashSet::new(),
            forced_portal_root: None,
            surfaces: None,
            root_export: None,
            surface_overlays: None,
            imported_surfaces: None,
            surface_icon_reads: None,
            inside_surface: false,
            surface_depth: 0,
            surface_replacements: None,
            transformed_paint_depth: 0,
            paint_scale: 1.0,
        }
    }

    pub(crate) fn set_surfaces(
        &mut self,
        surfaces: &'a mut crate::surface::UiSurfaces,
        viewport: Rect,
        dpr: f32,
        root_export: Option<WidgetId>,
    ) {
        self.surfaces = Some((surfaces, viewport, dpr));
        self.root_export = root_export;
        if root_export.is_some() {
            self.surface_replacements = Some(SurfaceReplacements {
                origin: self.begin_capture(),
                samples: Vec::new(),
            });
        }
    }

    pub(crate) fn set_surface_overlay_paint(&mut self, paint: &'a SurfaceOverlayPaint<'a>) {
        self.surface_overlays = Some(paint);
    }

    /// 显式诊断入口：创建记录控件跨度的绘制器，普通绘制不启用该分配。
    pub(crate) fn new_with_widget_capture(
        font: &'a mut FontAtlas,
        images: Option<&'a UiTextureAtlas>,
    ) -> Self {
        let mut renderer = Self::new(font, images);
        renderer.widget_capture = Some(WidgetCapture::default());
        renderer
    }

    /// 借用已完成准备的图标查找表；绘制期间不再解析图标或写图片图集。
    pub fn set_icons(&mut self, icons: &'a crate::icon_resources::PreparedIconFrame) {
        self.icons = Some(icons);
    }
    /// 读取当前预备图标的缓存资格戳。
    pub fn icon_paint_stamp(&self) -> Option<crate::IconPaintStamp> {
        if let Some(reads) = self.surface_icon_reads.as_ref() {
            reads.mark_opaque();
        }
        self.icons.map(|i| i.stamp)
    }

    /// 只读查询预备图标；缺失或超预算图标采用几何后备图形。
    pub fn draw_icon(&mut self, icon: &crate::IconRef, rect: Rect, tint: Color32) {
        let binding = self
            .icons
            .and_then(|icons| match self.surface_icon_reads.as_mut() {
                Some(reads) => reads.observe(icons, icon, rect),
                None => icons.lookup(icon, rect),
            });
        if let Some((handle, mode)) = binding
            && let Some(info) = self.image_info(handle)
        {
            let color = match mode {
                cell_icons::ColorMode::Symbolic => tint,
                cell_icons::ColorMode::Original => {
                    Color32::from_rgba_unmultiplied(255, 255, 255, tint.a())
                }
            };
            self.draw_image_quad(rect, info.uv_min, info.uv_max, color);
            return;
        }
        self.draw_rect(rect, None, Some(StrokeStyle::new(tint, 1.0)));
    }

    /// 绘制单个控件，并记录生成几何的控件归属。
    pub fn render_widget(&mut self, widget: &dyn Widget) {
        if self.portal_owners.contains(&widget.id()) && self.forced_portal_root != Some(widget.id())
        {
            return;
        }
        self.render_widget_part(widget, |renderer| {
            if let Some((registration, viewport, dpr, transform_depth)) =
                renderer.surface_boundary(widget.id())
            {
                let fallback = if renderer.transformed_paint_depth != transform_depth {
                    Some(crate::UiSurfaceFallbackReason::Transformed)
                } else if renderer.surface_depth == crate::surface::MAX_SURFACE_DEPTH {
                    Some(crate::UiSurfaceFallbackReason::NestedDepth)
                } else {
                    None
                };
                if let Some(reason) = fallback {
                    renderer
                        .surfaces
                        .as_mut()
                        .expect("surface context")
                        .0
                        .fallback(widget.id(), reason);
                } else {
                    renderer.render_surface(widget, registration, viewport, dpr);
                    return;
                }
            }
            widget.render(renderer);
        });
    }

    fn surface_boundary(
        &self,
        owner: WidgetId,
    ) -> Option<(crate::surface::SurfaceRegistration, Rect, f32, usize)> {
        if self.inside_surface {
            return None;
        }
        if let Some((registrations, viewport, dpr, transform_depth)) = &self.imported_surfaces {
            return registrations
                .get(&owner)
                .map(|registration| (*registration, *viewport, *dpr, *transform_depth));
        }
        if self.root_export == Some(owner) {
            return None;
        }
        let (surfaces, viewport, dpr) = self.surfaces.as_ref()?;
        Some((surfaces.local_registration(owner)?, *viewport, *dpr, 0))
    }

    /// Paint a separately laid out Scene's base root using this renderer's atlases.
    /// Its cached boundaries receive host-local storage and use the current paint
    /// transform and clip. The embedding widget continues to own overlay policy.
    pub fn render_scene_root(&mut self, scene: &crate::UiScene) {
        let root = scene.root();
        let clip = self.current_clip().unwrap_or(root.bounds());
        let previous = self.imported_surfaces.take();
        if let Some((surfaces, _, dpr)) = self.surfaces.as_mut()
            && !self.inside_surface
        {
            self.imported_surfaces = Some((
                surfaces.import_registrations(
                    scene.paint_surfaces(),
                    scene.paint_identity(),
                    scene.embedded_geometry_current(),
                    self.portal_owners.is_empty(),
                ),
                clip,
                *dpr * self.paint_scale,
                self.transformed_paint_depth,
            ));
        }
        self.render_widget(root);
        self.imported_surfaces = previous;
    }

    fn render_surface(
        &mut self,
        widget: &dyn Widget,
        registration: crate::surface::SurfaceRegistration,
        viewport: Rect,
        dpr: f32,
    ) {
        let owner = widget.id();
        let bounds = widget.bounds();
        let placement = crate::surface::SurfacePlacement {
            bounds,
            viewport,
            clip: self.current_clip(),
            dpr,
            paint_bounds: widget
                .surface_paint_bounds(self.font.scale_factor())
                .filter(|rect| {
                    finite_paint_point(rect.min)
                        && finite_paint_point(rect.max)
                        && rect.width() >= 0.0
                        && rect.height() >= 0.0
                }),
        };
        let font = self.font.texture_version();
        let images = self
            .images
            .expect("surface capture is available in a scene with an image atlas")
            .texture_version();
        let surfaces = &mut *self.surfaces.as_mut().expect("surface capture").0;
        if !surfaces.can_capture(registration, bounds, viewport, dpr) {
            widget.render(self);
            return;
        }
        let can_sample = self.builder.can_add_prepared_image();
        if registration.embedded_geometry_current
            && can_sample
            && let Some((image, rect)) =
                surfaces.reuse_ready(registration, placement, None, font, images, self.icons)
        {
            self.draw_surface_quad(image, rect);
            return;
        }
        let mut geometry = Vec::new();
        let first_dirty_widget =
            collect_surface_geometry(widget, Some(&self.portal_owners), &mut geometry).dirty_widget;
        log::debug!(target: "cell_ui_surface", "geometry walk owner={owner:?} widgets={} boundary={}", geometry.len(), widget.type_name());
        if !registration.embedded_geometry_current
            && first_dirty_widget.is_none()
            && can_sample
            && let Some((image, rect)) = surfaces.reuse_ready(
                registration,
                placement,
                Some(&geometry),
                font,
                images,
                self.icons,
            )
        {
            self.draw_surface_quad(image, rect);
            return;
        }
        let prior_plans = surfaces.plans().len();
        // Keep the absolute clip, normal paint order, and the main builder's
        // remaining image capacity while collecting this subtree.
        log::debug!(target: "cell_ui_surface", "capture owner={owner:?} dirty_widget={first_dirty_widget:?}");
        let start = self.begin_capture();
        let parent_reads = self
            .surface_icon_reads
            .replace(IconPaintReads::new(self.icons));
        let parent_replacements = self.surface_replacements.replace(SurfaceReplacements {
            origin: start,
            samples: Vec::new(),
        });
        self.surface_depth += 1;
        widget.render(self);
        self.surface_depth -= 1;
        let replacements = self
            .surface_replacements
            .take()
            .expect("active surface paint");
        self.surface_replacements = parent_replacements;
        let direct =
            self.builder
                .split_since(start.vertex_start, start.index_start, start.glyph_start);
        let overlay = if registration.exported
            && self.imported_surfaces.is_none()
            && let Some(paint) = self.surface_overlays
        {
            Some(self.capture_unclipped(|renderer| {
                renderer.push_clip(viewport);
                renderer.push_clip(bounds);
                paint(owner, renderer);
            }))
        } else {
            None
        };
        let icon_reads = self.surface_icon_reads.take().expect("surface paint reads");
        self.surface_icon_reads = parent_reads;
        let font = self.font.texture_version();
        let surfaces = &mut *self.surfaces.as_mut().expect("surface capture").0;
        let contains_surfaces = surfaces.plans().len() != prior_plans;
        let candidate = if self.font.last_error().is_none() {
            let paint = if replacements.samples.is_empty() {
                direct.clone()
            } else {
                replacements.apply(&direct)
            };
            let mut mesh = sampling::finalize_mesh(paint, font, Some(images));
            if let Some(overlay) = overlay {
                mesh.append(&overlay);
            }
            surfaces.capture(
                registration,
                placement,
                geometry,
                mesh,
                font,
                images,
                icon_reads,
                contains_surfaces,
            )
        } else {
            None
        };
        if registration.cached
            && let Some((image, rect, true)) = candidate
            && self.draw_surface_quad(image, rect)
        {
            return;
        }
        if let Some(reads) = self.surface_icon_reads.as_ref()
            && !direct.is_empty()
        {
            // The parent may retain our direct fallback while our own tile is cold.
            reads.mark_opaque();
        }
        self.builder.append_mesh(&direct);
        let to = self.begin_capture();
        if registration.cached
            && let Some((image, rect, false)) = candidate
            && let Some(parent) = &mut self.surface_replacements
        {
            parent.samples.push(SurfaceReplacement {
                from: start,
                to,
                image,
                rect,
                clip: None,
            });
        }
    }

    fn draw_surface_quad(
        &mut self,
        image: cell_graphics::paint_image::ExternalImageId,
        rect: Rect,
    ) -> bool {
        let start = self.builder.index_count();
        // Ancestor clipping is already recorded in the tile's alpha.
        add_surface_quad(&mut self.builder, image, rect, None);
        if self.builder.index_count() == start {
            return false;
        }
        self.surfaces
            .as_mut()
            .expect("surface capture")
            .0
            .mark_sampled(image);
        true
    }

    /// CPU-retained meshes may outlive the host's GPU surface residency.
    #[cfg(feature = "retainer")]
    pub(crate) fn without_surface_capture(&mut self, paint: impl FnOnce(&mut Self)) {
        let previous = self.inside_surface;
        self.inside_surface = true;
        paint(self);
        self.inside_surface = previous;
    }

    /// 指定必须延迟到全局浮层阶段绘制的控件。
    pub(crate) fn set_portal_owners(&mut self, owners: impl IntoIterator<Item = Uuid>) {
        self.portal_owners.clear();
        self.portal_owners.extend(owners);
    }

    /// 绘制一个延迟的 Portal 根，同时继续延迟其嵌套 Portal。
    pub(crate) fn render_portal_widget(&mut self, widget: &dyn Widget) {
        let previous = self.forced_portal_root.replace(widget.id());
        self.render_widget(widget);
        self.forced_portal_root = previous;
    }

    pub(crate) fn render_widget_part(
        &mut self,
        widget: &dyn Widget,
        paint: impl FnOnce(&mut Self),
    ) {
        let service = self.font.measurement_service();
        crate::widgets::widget::with_font_measurement_service_context(service, || {
            let Some(capture) = self.widget_capture.as_mut() else {
                paint(self);
                return;
            };
            let span_index = capture.spans.len();
            let parent = capture.active.last().copied();
            capture.spans.push(WidgetCaptureSpan {
                id: widget.id(),
                widget_type: widget.type_name(),
                parent,
                index_start: self.builder.index_count(),
                index_end: 0,
                glyph_start: self.builder.glyph_count(),
                glyph_end: 0,
            });
            capture.active.push(span_index);

            paint(self);

            let capture = self.widget_capture.as_mut().expect("capture stays enabled");
            debug_assert_eq!(capture.active.pop(), Some(span_index));
            let span = &mut capture.spans[span_index];
            span.index_end = self.builder.index_count();
            span.glyph_end = self.builder.glyph_count();
        });
    }

    pub(crate) fn is_recording_widgets(&self) -> bool {
        self.widget_capture.is_some()
    }

    /// 记录当前网格游标，调用方随后可通过 end_capture 提取新增部分。
    pub fn begin_capture(&self) -> RenderCapture {
        RenderCapture {
            vertex_start: self.builder.vertex_count(),
            index_start: self.builder.index_count(),
            glyph_start: self.builder.glyph_count(),
        }
    }

    /// 从本构建器移出捕获起点后的几何，并按当前图集版本完成采样坐标。
    pub fn end_capture(&mut self, capture: RenderCapture) -> UiMesh {
        let mesh = self.builder.split_since(
            capture.vertex_start,
            capture.index_start,
            capture.glyph_start,
        );
        sampling::finalize_mesh(
            mesh,
            self.font.texture_version(),
            self.images.map(UiTextureAtlas::texture_version),
        )
    }

    /// 捕获可复用图层，不继承调用方的视口裁剪。
    /// 图层共享字体、图片和预备图标资源，独立拥有网格构建器与裁剪栈；
    /// 捕获的几何和裁剪变化不进入当前绘制阶段。调用者仍须限制内容遍历和缓存内存。
    pub fn capture_unclipped(&mut self, paint: impl FnOnce(&mut Renderer<'_>)) -> UiMesh {
        let mut capture = Renderer::new(&mut *self.font, self.images);
        capture.icons = self.icons;
        capture.portal_owners.clone_from(&self.portal_owners);
        capture.forced_portal_root = self.forced_portal_root;
        capture.surface_icon_reads = self.surface_icon_reads.take();
        paint(&mut capture);
        self.surface_icon_reads = capture.surface_icon_reads.take();
        capture.into_mesh()
    }

    /// 在源坐标中绘制保留几何，再平移到 `viewport`。
    /// 反向平移源裁剪区域，避免剔除滚动后才进入可见范围的内容。
    pub fn render_translated_clipped(
        &mut self,
        viewport: Rect,
        delta: Vec2,
        paint: impl FnOnce(&mut Self),
    ) {
        let destination_clip = self
            .current_clip()
            .map(|current| intersect_rect(current, viewport))
            .unwrap_or(viewport);
        let source_clip =
            Rect::from_min_max(destination_clip.min - delta, destination_clip.max - delta);
        self.clip_stack.push(source_clip);
        let capture = self.begin_capture();
        let replacements = self.replacement_count();
        self.transformed_paint_depth += usize::from(delta != Vec2::ZERO);
        paint(self);
        self.transformed_paint_depth -= usize::from(delta != Vec2::ZERO);
        self.builder.translate_since(
            capture.vertex_start,
            capture.glyph_start,
            delta,
            Some(destination_clip),
        );
        self.transform_replacements(replacements, delta, 1.0, destination_clip);
        self.clip_stack.pop();
    }

    /// 按正的等比缩放和平移绘制源坐标：`destination = source * scale + delta`。
    /// 裁剪和解析图形尺寸跟随变换，纹理与字形采样坐标保持不变。
    /// 参数非法时不调用 `paint`；输出无法表示时丢弃本次绘制。
    pub fn render_scaled_translated_clipped(
        &mut self,
        viewport: Rect,
        delta: Vec2,
        scale: f32,
        paint: impl FnOnce(&mut Self),
    ) -> Result<(), crate::layout::LayoutError> {
        let invalid = |reason| crate::layout::LayoutError::new("paint.transform", reason);
        if !scale.is_finite()
            || scale <= 0.0
            || !finite_paint_point(delta)
            || !finite_paint_point(viewport.min)
            || !finite_paint_point(viewport.max)
            || viewport.min.x > viewport.max.x
            || viewport.min.y > viewport.max.y
        {
            return Err(invalid(
                "requires positive finite scale and finite ordered viewport",
            ));
        }
        let destination_clip = self
            .current_clip()
            .map(|current| intersect_rect(current, viewport))
            .unwrap_or(viewport);
        let source_clip = Rect::from_min_max(
            (destination_clip.min - delta) / scale,
            (destination_clip.max - delta) / scale,
        );
        if !finite_paint_point(source_clip.min) || !finite_paint_point(source_clip.max) {
            return Err(invalid("inverse source clip is not representable"));
        }
        let checkpoint = self.builder.checkpoint();
        let widget_capture = self.widget_capture.clone();
        let clip_depth = self.clip_stack.len();
        self.clip_stack.push(source_clip);
        let capture = self.begin_capture();
        let replacements = self.replacement_count();
        let transformed = usize::from(scale != 1.0 || delta != Vec2::ZERO);
        let previous_scale = self.paint_scale;
        self.paint_scale *= scale;
        self.transformed_paint_depth += transformed;
        paint(self);
        self.transformed_paint_depth -= transformed;
        self.paint_scale = previous_scale;
        self.clip_stack.truncate(clip_depth);
        if let Err(reason) = self.builder.scale_translate_since(
            capture.vertex_start,
            capture.glyph_start,
            delta,
            scale,
            Some(destination_clip),
        ) {
            self.builder.truncate(checkpoint);
            self.widget_capture = widget_capture;
            if let Some(pending) = &mut self.surface_replacements {
                pending.samples.truncate(replacements);
            }
            return Err(invalid(reason));
        }
        self.transform_replacements(replacements, delta, scale, destination_clip);
        Ok(())
    }

    fn replacement_count(&self) -> usize {
        self.surface_replacements
            .as_ref()
            .map_or(0, |pending| pending.samples.len())
    }

    fn transform_replacements(&mut self, start: usize, delta: Vec2, scale: f32, clip: Rect) {
        let Some(pending) = &mut self.surface_replacements else {
            return;
        };
        let transform =
            |rect: Rect| Rect::from_min_max(rect.min * scale + delta, rect.max * scale + delta);
        for sample in &mut pending.samples[start..] {
            sample.rect = transform(sample.rect);
            sample.clip = Some(
                sample
                    .clip
                    .map_or(clip, |previous| intersect_rect(clip, transform(previous))),
            );
        }
    }

    /// 只读检查保留网格的字体/图片采样来源是否仍可复用。
    pub fn mesh_is_reusable(&self, mesh: &UiMesh) -> bool {
        validate_mesh(
            mesh,
            self.font.texture_version(),
            self.images.map(UiTextureAtlas::texture_version),
        )
        .is_ok()
    }

    /// 追加已归一化的保留几何。图集重置或身份不匹配时由缓存拥有者重建；
    /// 仅图集扩容时重定位采样坐标即可，无需重绘。
    pub fn draw_mesh(&mut self, mesh: &UiMesh) -> Result<(), StaleMeshError> {
        let mut mesh = mesh.clone();
        let font = self.font.texture_version();
        rebase_mesh(
            &mut mesh,
            font,
            self.images.map(UiTextureAtlas::texture_version),
        )?;
        if let Some(reads) = self.surface_icon_reads.as_ref() {
            reads.mark_opaque();
        }
        sampling::into_build_coordinates(&mut mesh, font);
        self.builder.append_mesh(&mesh);
        Ok(())
    }

    /// 在 `source + delta` 位置组合保留图层，并与 `viewport` 及当前祖先裁剪求交。
    /// 源局部裁剪随图层移动；零平移也应用目标裁剪。字形/图片采样和解析图形尺寸不受平移影响。
    ///
    /// 先校验再追加；图集过期或输出无法表示时，保留源和此前已绘制的内容均保持完整。
    pub fn draw_mesh_translated_clipped(
        &mut self,
        mesh: &UiMesh,
        viewport: Rect,
        delta: Vec2,
    ) -> Result<(), TranslatedMeshError> {
        if !finite_paint_point(delta)
            || !finite_paint_point(viewport.min)
            || !finite_paint_point(viewport.max)
            || viewport.min.x > viewport.max.x
            || viewport.min.y > viewport.max.y
        {
            return Err(TranslatedMeshError::InvalidTransform);
        }
        let font = self.font.texture_version();
        let images = self.images.map(UiTextureAtlas::texture_version);
        validate_mesh(mesh, font, images)?;
        let destination = self
            .current_clip()
            .map(|ancestor| intersect_rect(ancestor, viewport))
            .unwrap_or(viewport);
        let translated_clip = |min: Vec2, max: Vec2| {
            if min.x.is_nan()
                || min.y.is_nan()
                || max.x.is_nan()
                || max.y.is_nan()
                || min.x > max.x
                || min.y > max.y
            {
                return Err(TranslatedMeshError::InvalidTransform);
            }
            Ok(intersect_rect(
                Rect::from_min_max(min + delta, max + delta),
                destination,
            ))
        };
        let mut translated = mesh.clone();
        for vertex in &mut translated.vertices {
            vertex.pos += delta;
            if !finite_paint_point(vertex.pos) {
                return Err(TranslatedMeshError::InvalidTransform);
            }
            let clip = translated_clip(vertex.clip_min, vertex.clip_max)?;
            vertex.clip_min = clip.min;
            vertex.clip_max = clip.max;
        }
        for glyph in &mut translated.glyphs {
            glyph.min += delta;
            glyph.max += delta;
            if !finite_paint_point(glyph.min) || !finite_paint_point(glyph.max) {
                return Err(TranslatedMeshError::InvalidTransform);
            }
            let clip = translated_clip(glyph.clip_min, glyph.clip_max)?;
            glyph.clip_min = clip.min;
            glyph.clip_max = clip.max;
        }
        rebase_mesh(&mut translated, font, images)?;
        if let Some(reads) = self.surface_icon_reads.as_ref() {
            reads.mark_opaque();
        }
        sampling::into_build_coordinates(&mut translated, font);
        self.builder.append_mesh(&translated);
        Ok(())
    }

    /// 查询图片信息，供控件获取 UV 与尺寸。
    pub fn image_info(&self, handle: ImageHandle) -> Option<ImageInfo> {
        self.images.and_then(|atlas| atlas.image_info(handle))
    }

    /// 绘制矩形，可选填充与描边
    pub fn draw_rect(&mut self, rect: Rect, fill: Option<Color32>, stroke: Option<StrokeStyle>) {
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        self.builder.add_rect_with_clip(rect, fill, stroke, clip);
    }

    /// 绘制圆角矩形，支持填充与描边。
    pub fn draw_rounded_rect(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        if let Some(radius) = uniform_corner_radius(rounded.normalized_radii()) {
            let feather =
                COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.font.scale_factor().max(1.0e-3);
            self.builder
                .add_analytic_rounded_rect_with_clip(rect, radius, feather, fill, stroke, clip);
            return;
        }
        self.builder.add_rounded_rect_with_clip(
            rounded,
            ROUNDED_RECT_SEGMENTS_PER_CORNER,
            fill,
            stroke,
            clip,
        );
    }

    /// 绘制带覆盖抗锯齿的圆角矩形。
    ///
    /// 羽化带始终保持一个设备像素宽，避免 Retina 等高 DPI 屏幕上把边缘过度软化。
    pub fn draw_rounded_rect_aa(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.font.scale_factor().max(1.0e-3);
        let clip = self.current_clip();
        if let Some(radius) = uniform_corner_radius(rounded.normalized_radii()) {
            self.builder
                .add_analytic_rounded_rect_with_clip(rect, radius, feather, fill, stroke, clip);
            return;
        }
        self.builder.add_rounded_rect_aa_with_clip(
            rounded,
            ROUNDED_RECT_SEGMENTS_PER_CORNER,
            feather,
            fill,
            stroke,
            clip,
        );
    }

    /// 绘制凸多边形，支持填充与描边。
    pub fn draw_polygon(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if points.len() < 3 && stroke.is_none() {
            return;
        }

        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        self.builder
            .add_polygon_with_clip(points, fill, stroke, clip);
    }

    /// 绘制带覆盖抗锯齿的凸多边形。
    pub fn draw_polygon_aa(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if points.len() < 3 && stroke.is_none() {
            return;
        }

        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.font.scale_factor().max(1.0e-3);
        let clip = self.current_clip();
        self.builder
            .add_polygon_aa_with_clip(points, feather, fill, stroke, clip);
    }

    /// 绘制带阴影的凸多边形。常用于绘制带箭头的浮层等元素。
    pub fn draw_polygon_with_shadow(
        &mut self,
        points: &[Vec2],
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            self.builder.add_polygon_shadow_with_clip(
                points,
                shadow.offset,
                shadow.spread,
                shadow.blur,
                shadow.color,
                self.current_clip(),
            );
        }

        self.draw_polygon(points, fill, stroke);
    }

    /// 绘制折线，可选择闭合。主要用于勾选标记等轮廓绘制。
    pub fn draw_polyline(&mut self, points: &[Vec2], stroke: StrokeStyle, closed: bool) {
        if points.len() < 2 || stroke.width <= f32::EPSILON {
            return;
        }

        let stroke = Stroke::new(stroke.width, stroke.color);
        let clip = self.current_clip();
        self.builder
            .add_polyline_with_clip(points, stroke, closed, clip);
    }

    /// 将开放折线绘制为连续的实色线芯和双侧透明羽化带。
    ///
    /// 相邻线段共享同一排连接顶点，曲线转折处不会重复叠加；羽化宽度固定为一个
    /// 设备像素，因此可用于需要稳定高 DPI 边缘质量的连接线和轨迹。
    pub fn draw_polyline_aa(&mut self, points: &[Vec2], stroke: StrokeStyle) {
        if points.len() < 2 || stroke.width <= f32::EPSILON {
            return;
        }

        let stroke = Stroke::new(stroke.width, stroke.color);
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.font.scale_factor().max(1.0e-3);
        let clip = self.current_clip();
        self.builder
            .add_polyline_aa_with_clip(points, stroke, feather, clip);
    }

    /// 绘制逐点颜色的连续 AA 路径，颜色在相邻采样点之间插值。
    ///
    /// 连接处共享线芯与羽化顶点，羽化宽度为一个物理像素；开放路径两端可独立选择
    /// 圆端帽，闭合路径忽略端帽。最多接收 2048 点，非法或退化输入整条拒绝。
    pub fn draw_colored_polyline_aa(
        &mut self,
        points: &[(Vec2, Color32)],
        width: f32,
        closed: bool,
        round_start: bool,
        round_end: bool,
    ) {
        let feather = COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.font.scale_factor().max(1.0e-3);
        let clip = self.current_clip();
        self.builder.add_colored_polyline_aa_with_clip(
            points,
            width,
            feather,
            closed,
            round_start,
            round_end,
            clip,
        );
    }

    /// 绘制带阴影的圆角矩形。阴影参数为 [`Shadow`]，当颜色透明或模糊为零时将跳过阴影绘制。
    pub fn draw_rounded_rect_with_shadow(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            if uniform_corner_radius(rounded.normalized_radii()).is_some() {
                self.builder.add_analytic_rounded_rect_shadow_with_clip(
                    rounded,
                    shadow.offset,
                    shadow.spread,
                    shadow.blur,
                    shadow.color,
                    self.current_clip(),
                );
            } else {
                self.builder.add_rounded_rect_shadow_with_clip(
                    rounded,
                    ROUNDED_RECT_SEGMENTS_PER_CORNER,
                    shadow.offset,
                    shadow.spread,
                    shadow.blur,
                    shadow.color,
                    self.current_clip(),
                );
            }
        }
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        if let Some(radius) = uniform_corner_radius(rounded.normalized_radii()) {
            let feather =
                COVERAGE_AA_FEATHER_PHYSICAL_PIXELS / self.font.scale_factor().max(1.0e-3);
            self.builder
                .add_analytic_rounded_rect_with_clip(rect, radius, feather, fill, stroke, clip);
            return;
        }
        self.builder.add_rounded_rect_with_clip(
            rounded,
            ROUNDED_RECT_SEGMENTS_PER_CORNER,
            fill,
            stroke,
            clip,
        );
    }

    /// 绘制圆形，指定中心、半径与可选的填充/描边
    pub fn draw_circle(
        &mut self,
        center: Vec2,
        radius: f32,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if radius <= 0.0 {
            return;
        }

        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        self.builder
            .add_circle_with_clip(Circle::new(center, radius), 32, fill, stroke, clip);
    }

    /// 消费已准备的源坐标几何；解析与三角化发生在绘制前。
    pub fn draw_vector(
        &mut self,
        geometry: &std::sync::Arc<cell_graphics::svg::VectorGeometry>,
        rect: Rect,
        tint: Color32,
    ) {
        self.draw_vector_rotated(geometry, rect, tint, 0.0);
    }
    /// 按中心旋转预备矢量几何，并保留当前裁剪与绘制顺序。
    pub fn draw_vector_rotated(
        &mut self,
        geometry: &std::sync::Arc<cell_graphics::svg::VectorGeometry>,
        rect: Rect,
        tint: Color32,
        radians: f32,
    ) {
        self.builder.add_prepared_image(
            cell_graphics::paint_image::PaintImage::Vector(geometry.clone()),
            rect,
            tint,
            self.clip_stack.last().copied(),
            radians,
        );
    }
    /// 使用图片图集句柄绘制已准备栅格图像，遵守当前裁剪。
    pub fn draw_raster(
        &mut self,
        pixels: &std::sync::Arc<[u8]>,
        width: u32,
        height: u32,
        rect: Rect,
        tint: Color32,
    ) {
        self.draw_raster_rotated(pixels, width, height, rect, tint, 0.0);
    }
    /// 按中心旋转图片图集中的已准备图像，不改变源采样坐标。
    pub fn draw_raster_rotated(
        &mut self,
        pixels: &std::sync::Arc<[u8]>,
        width: u32,
        height: u32,
        rect: Rect,
        tint: Color32,
        radians: f32,
    ) {
        self.builder.add_prepared_image(
            cell_graphics::paint_image::PaintImage::Raster {
                pixels: pixels.clone(),
                width,
                height,
            },
            rect,
            tint,
            self.clip_stack.last().copied(),
            radians,
        );
    }

    /// 按当前绘制顺序记录宿主图像的不透明句柄，不解析其像素。
    pub fn draw_external_image(
        &mut self,
        id: cell_graphics::paint_image::ExternalImageId,
        rect: Rect,
        tint: Color32,
    ) {
        self.draw_external_image_rotated(id, rect, tint, 0.0);
    }

    /// 按中心旋转宿主外部图像引用，保留裁剪与原提交顺序，不解析像素。
    pub fn draw_external_image_rotated(
        &mut self,
        id: cell_graphics::paint_image::ExternalImageId,
        rect: Rect,
        tint: Color32,
        radians: f32,
    ) {
        self.builder.add_prepared_image(
            cell_graphics::paint_image::PaintImage::External(id),
            rect,
            tint,
            self.current_clip(),
            radians,
        );
    }

    /// 按给定尺寸绘制 SVG 图标；解析/三角化错误返回调用者，不产生后备资源所有权。
    pub fn draw_svg_icon(
        &mut self,
        icon: &SvgIcon,
        rect: Rect,
        options: SvgIconOptions,
    ) -> Result<(), SvgIconError> {
        let clip = self.current_clip();
        self.builder
            .add_svg_icon_with_clip(icon, rect, options, clip)
            .map(|_| ())
    }

    pub(crate) fn formula_font_atlas(&mut self) -> &mut FontAtlas {
        self.font
    }

    /// 使用默认字体请求生成含像素采样的文本布局。
    pub fn layout_text(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
    ) -> TextLayout {
        self.font.layout_text(text, font_size, origin, max_width)
    }

    /// 使用指定本地字体及其后备链生成可绘制布局。
    pub fn layout_text_with_font(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        font: FontId,
    ) -> TextLayout {
        self.font
            .layout_text_with_font(text, font_size, origin, max_width, font)
    }

    /// 按语义字体角色生成可绘制文本布局。
    pub fn layout_text_with_role(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        role: FontRole,
    ) -> TextLayout {
        self.font
            .layout_text_with_role(text, font_size, origin, max_width, role)
    }

    /// 按显式字族优先列表生成可绘制文本布局。
    pub fn layout_text_with_families(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        families: FontFamilyList,
    ) -> TextLayout {
        self.font
            .layout_text_with_families(text, font_size, origin, max_width, families)
    }

    /// 绘制文本：由 FontAtlas 布局，并将每个字形转为 Mesh 中的 glyph quad
    pub fn draw_text_layout(
        &mut self,
        layout: &TextLayout,
        color: Color32,
    ) -> Result<(), StaleMeshError> {
        let (clip_min, clip_max) = clip_bounds(self.current_clip());
        let builder = &mut self.builder;
        self.font.with_layout_pixel_uvs(layout, |view| {
            view.for_each(|glyph, uv_min, uv_max| {
                builder.add_glyph(GlyphQuad {
                    min: glyph.rect.min,
                    max: glyph.rect.max,
                    uv_min,
                    uv_max,
                    color,
                    clip_min,
                    clip_max,
                });
            });
        })
    }

    /// 按默认字体请求布局并提交文本；准备失败由图集错误锁存阻止整候选输出。
    pub fn draw_text(
        &mut self,
        origin: Vec2,
        text: &str,
        color: Color32,
        font_size: f32,
        max_width: Option<f32>,
    ) -> TextLayout {
        let layout =
            self.layout_text_with_font(text, font_size, origin, max_width, FontId::default());
        // 兼容布局记录宿主可见的准备错误，不 panic，也不提交部分字形；
        // 宿主负责退役整个候选 UI 帧。
        let _ = self.draw_text_layout(&layout, color);
        layout
    }

    /// 以 `font_size` 绘制文本，并以可复用细节层级栅格化字形。
    ///
    /// 几何、换行和裁剪保持最终逻辑坐标；调用方只量化图集采样字号。
    /// 连续缩放画布可据此避免为每个中间浮点字号栅格化，导致共享字形图集无限增长。
    pub fn draw_text_with_raster_lod(
        &mut self,
        origin: Vec2,
        text: &str,
        color: Color32,
        font_size: f32,
        max_width: Option<f32>,
        raster_font_size: f32,
    ) {
        if text.is_empty()
            || !finite_paint_point(origin)
            || !font_size.is_finite()
            || font_size <= 0.0
            || !raster_font_size.is_finite()
            || raster_font_size <= 0.0
            || max_width.is_some_and(|width| !width.is_finite() || width < 0.0)
        {
            return;
        }
        let geometry_scale = font_size / raster_font_size;
        let layout = self.layout_text_with_font(
            text,
            raster_font_size,
            Vec2::ZERO,
            max_width.map(|width| width / geometry_scale),
            FontId::default(),
        );
        let Ok(uvs) = self.font.layout_pixel_uvs(&layout) else {
            return;
        };
        let (clip_min, clip_max) = clip_bounds(self.current_clip());
        for (glyph, (uv_min, uv_max)) in layout.glyphs.iter().zip(uvs) {
            self.builder.add_glyph(GlyphQuad {
                min: origin + glyph.rect.min * geometry_scale,
                max: origin + glyph.rect.max * geometry_scale,
                uv_min,
                uv_max,
                color,
                clip_min,
                clip_max,
            });
        }
    }

    /// 通过 Scene 持有的同一服务完成逻辑布局，不准备像素。
    pub(crate) fn measure_text_with_request(
        &mut self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<std::sync::Arc<crate::font::MeasuredText>, crate::font::FontLoadError> {
        self.font
            .try_measure_text_with_request_and_options(text, font_size, options, request)
    }
    /// 将已测量逻辑文本准备到当前图集后提交字形，不重新选择另一字体目录。
    pub(crate) fn draw_measured_text(
        &mut self,
        measured: &crate::font::MeasuredText,
        origin: Vec2,
        color: Color32,
    ) -> Result<(), StaleMeshError> {
        let quads = self
            .font
            .measured_pixel_quads(measured, origin)
            .map_err(|error| {
                self.font.record_error(error);
                StaleMeshError::FontAtlas
            })?;
        let (clip_min, clip_max) = clip_bounds(self.current_clip());
        for (rect, uv_min, uv_max) in quads {
            self.builder.add_glyph(GlyphQuad {
                min: rect.min,
                max: rect.max,
                uv_min,
                uv_max,
                color,
                clip_min,
                clip_max,
            });
        }
        Ok(())
    }

    /// 按完整字体请求生成可绘制布局，测量与像素准备使用同一来源链。
    pub fn layout_text_with_request(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
        request: &FontRequest,
    ) -> TextLayout {
        self.font.layout_text_with_request_and_options(
            text,
            font_size,
            origin,
            TextLayoutOptions {
                max_width,
                ..Default::default()
            },
            request,
        )
    }

    /// 按字体请求布局并绘制文本，保留换行宽度与当前裁剪。
    pub fn draw_text_with_request(
        &mut self,
        origin: Vec2,
        text: &str,
        color: Color32,
        font_size: f32,
        max_width: Option<f32>,
        request: &FontRequest,
    ) -> TextLayout {
        let layout = self.layout_text_with_request(text, font_size, origin, max_width, request);
        // 兼容布局记录宿主可见的准备错误，不 panic，也不提交部分字形；
        // 宿主负责退役整个候选 UI 帧。
        let _ = self.draw_text_layout(&layout, color);
        layout
    }

    /// 按完整布局参数准备并绘制文本；准备错误进入共享锁存，禁止提交部分字形。
    pub fn draw_text_with_request_and_options(
        &mut self,
        origin: Vec2,
        text: &str,
        color: Color32,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> TextLayout {
        let layout = self
            .font
            .layout_text_with_request_and_options(text, font_size, origin, options, request);
        // 兼容布局记录宿主可见的准备错误，不 panic，也不提交部分字形；
        // 宿主负责退役整个候选 UI 帧。
        let _ = self.draw_text_layout(&layout, color);
        layout
    }

    /// 以指定字体为主字体布局并绘制，仍通过共享采样校验提交。
    pub fn draw_text_with_font(
        &mut self,
        origin: Vec2,
        text: &str,
        color: Color32,
        font_size: f32,
        max_width: Option<f32>,
        font: FontId,
    ) -> TextLayout {
        let layout = self.layout_text_with_font(text, font_size, origin, max_width, font);
        // 兼容布局记录宿主可见的准备错误，不 panic，也不提交部分字形；
        // 宿主负责退役整个候选 UI 帧。
        let _ = self.draw_text_layout(&layout, color);
        layout
    }

    /// 消费绘制器并完成采样坐标；字体准备锁存出错时整体返回空网格供宿主退役候选。
    pub fn into_mesh(self) -> UiMesh {
        if self.font.last_error().is_some() {
            return UiMesh::default();
        }
        sampling::finalize_mesh(
            self.builder.finish(),
            self.font.texture_version(),
            self.images.map(UiTextureAtlas::texture_version),
        )
    }

    /// A whole-scene export may consume same-encoder child targets even while
    /// the window needs their direct fallback. Both streams share one traversal.
    pub(crate) fn into_surface_meshes(self) -> (UiMesh, Option<UiMesh>) {
        if self.font.last_error().is_some() {
            return (UiMesh::default(), None);
        }
        let font = self.font.texture_version();
        let images = self.images.map(UiTextureAtlas::texture_version);
        let direct = self.builder.finish();
        let export = self
            .surface_replacements
            .filter(|replacements| !replacements.samples.is_empty())
            .map(|replacements| sampling::finalize_mesh(replacements.apply(&direct), font, images));
        (sampling::finalize_mesh(direct, font, images), export)
    }

    /// 消费诊断绘制器，返回最终网格和控件跨度；准备失败时二者均不发布。
    pub(crate) fn into_mesh_and_widget_spans(self) -> (UiMesh, Vec<CapturedWidgetSpan>) {
        if self.font.last_error().is_some() {
            return (UiMesh::default(), Vec::new());
        }
        let spans = self
            .widget_capture
            .unwrap_or_default()
            .spans
            .into_iter()
            .map(|span| CapturedWidgetSpan {
                id: span.id,
                widget_type: span.widget_type,
                parent: span.parent,
                index_start: span.index_start,
                index_end: span.index_end,
                glyph_start: span.glyph_start,
                glyph_end: span.glyph_end,
            })
            .collect();
        (
            sampling::finalize_mesh(
                self.builder.finish(),
                self.font.texture_version(),
                self.images.map(UiTextureAtlas::texture_version),
            ),
            spans,
        )
    }

    /// 将新矩形与当前祖先裁剪求交后入栈，后续绘制共享该限制。
    pub fn push_clip(&mut self, rect: Rect) {
        let next = if let Some(current) = self.current_clip() {
            intersect_rect(current, rect)
        } else {
            rect
        };
        self.clip_stack.push(next);
    }

    /// 弹出本层裁剪，恢复上一层限制。
    pub fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    /// 返回矩形是否与当前裁剪区域相交。
    ///
    /// 复杂控件可用它跳过完全位于滚动视口之外的绘制工作；没有活动裁剪时始终可见。
    pub fn is_rect_visible(&self, rect: Rect) -> bool {
        self.current_clip().is_none_or(|clip| {
            rect.max.x >= clip.min.x
                && rect.min.x <= clip.max.x
                && rect.max.y >= clip.min.y
                && rect.min.y <= clip.max.y
        })
    }

    fn current_clip(&self) -> Option<Rect> {
        self.clip_stack.last().copied()
    }

    /// 返回当前绘制阶段在源坐标中的有效裁剪。
    /// 虚拟化控件据此计算可见项范围，无需另建通道读取滚动容器内部状态。
    pub fn clip_rect(&self) -> Option<Rect> {
        self.current_clip()
    }

    fn push_gradient_quad(
        &mut self,
        rect: Rect,
        mode: f32,
        data: [f32; 4],
        uv_min: Vec2,
        uv_max: Vec2,
    ) {
        let clip = self.current_clip();
        self.builder.add_quad_with_attributes(
            rect,
            Color32::from_rgba_unmultiplied(255, 255, 255, 255),
            uv_min,
            uv_max,
            mode,
            data,
            clip,
        );
    }

    /// 绘制 HSV 明度/饱和度色板的矩形版本。
    pub fn draw_color_picker_palette(&mut self, rect: Rect, hue: f32, alpha: f32) {
        self.push_gradient_quad(
            rect,
            2.0,
            [hue, alpha, 0.0, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    /// 绘制圆角 HSV 色板；轮廓开销固定，不随色板尺寸增长。
    pub fn draw_color_picker_palette_rounded(
        &mut self,
        rect: Rect,
        hue: f32,
        alpha: f32,
        radius: f32,
    ) {
        self.draw_color_picker_shape(rect, radius, 2.0, [hue, alpha, 0.0, 0.0]);
    }

    /// 绘制无圆角色相条，沿用当前裁剪。
    pub fn draw_color_picker_hue_bar(&mut self, rect: Rect, alpha: f32) {
        self.push_gradient_quad(
            rect,
            3.0,
            [alpha, 0.0, 0.0, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    /// 绘制指定圆角的色相条。
    pub fn draw_color_picker_hue_bar_rounded(&mut self, rect: Rect, alpha: f32, radius: f32) {
        self.draw_color_picker_shape(rect, radius, 3.0, [alpha, 0.0, 0.0, 0.0]);
    }

    /// 绘制透明度渐变条的矩形版本。
    pub fn draw_color_picker_alpha_bar(
        &mut self,
        rect: Rect,
        hue: f32,
        saturation: f32,
        value: f32,
    ) {
        self.push_gradient_quad(
            rect,
            4.0,
            [hue, saturation, value, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    /// 绘制圆角透明度渐变条并保持目标颜色的 sRGB 语义。
    pub fn draw_color_picker_alpha_bar_rounded(
        &mut self,
        rect: Rect,
        hue: f32,
        saturation: f32,
        value: f32,
        radius: f32,
    ) {
        self.draw_color_picker_shape(rect, radius, 4.0, [hue, saturation, value, 0.0]);
    }

    fn draw_color_picker_shape(&mut self, rect: Rect, radius: f32, mode: f32, data: [f32; 4]) {
        if !color_paint_rect_valid(rect)
            || !radius.is_finite()
            || data.iter().any(|value| !value.is_finite())
            || !self.is_rect_visible(rect)
        {
            return;
        }
        if radius <= 0.0 {
            self.push_gradient_quad(rect, mode, data, Vec2::ZERO, Vec2::splat(1.0));
            return;
        }
        let vertices: Vec<_> = color_paint_contour(rect, radius)
            .into_iter()
            .map(|position| {
                cell_graphics::Vertex::new(position, Color32::white())
                    .with_uv(Vec2::new(
                        (position.x - rect.min.x) / rect.width(),
                        (position.y - rect.min.y) / rect.height(),
                    ))
                    .with_mode(mode)
                    .with_data(data)
            })
            .collect();
        self.builder
            .add_convex_polygon_with_attributes(&vertices, self.current_clip());
    }

    /// 程序化棋盘格：用一个四边形绘制全部格子。
    pub fn draw_color_picker_checkerboard(
        &mut self,
        rect: Rect,
        size: f32,
        light: Color32,
        dark: Color32,
    ) {
        self.draw_color_picker_checkerboard_rounded(rect, size, light, dark, 0.0);
    }

    /// 绘制指定圆角的程序化棋盘格，不按单元格扩张几何。
    pub fn draw_color_picker_checkerboard_rounded(
        &mut self,
        rect: Rect,
        size: f32,
        light: Color32,
        dark: Color32,
        radius: f32,
    ) {
        if !color_paint_rect_valid(rect)
            || !size.is_finite()
            || size <= 0.0
            || !radius.is_finite()
            || !self.is_rect_visible(rect)
        {
            return;
        }
        let uv_max = Vec2::new(rect.width() / size, rect.height() / size);
        if !uv_max.x.is_finite() || !uv_max.y.is_finite() {
            return;
        }
        // 顶点颜色由渲染适配器解码；浮点数据中的第二种棋盘色
        // 必须使用相同的线性表示。
        let [r, g, b, a] = dark.to_rgba();
        let data = [
            math::linear_f32_from_gamma_u8(r),
            math::linear_f32_from_gamma_u8(g),
            math::linear_f32_from_gamma_u8(b),
            a as f32 / 255.0,
        ];
        let clip = self.current_clip();
        if radius <= 0.0 {
            self.builder.add_quad_with_attributes(
                rect,
                light,
                Vec2::ZERO,
                uv_max,
                COLOR_CHECKERBOARD_MODE,
                data,
                clip,
            );
            return;
        }
        let vertices: Vec<_> = color_paint_contour(rect, radius)
            .into_iter()
            .map(|position| {
                cell_graphics::Vertex::new(position, light)
                    .with_uv((position - rect.min) / size)
                    .with_mode(COLOR_CHECKERBOARD_MODE)
                    .with_data(data)
            })
            .collect();
        self.builder
            .add_convex_polygon_with_attributes(&vertices, clip);
    }

    /// 在预乘 sRGB 空间中按精确分段插值绘制最多 16 个已排序色标。
    /// CSS 角度以 90 度表示从左到右；色标或几何非法时整体拒绝，不产生部分绘制。
    pub fn draw_color_picker_gradient(&mut self, rect: Rect, stops: &[(f32, Color32)], angle: f32) {
        self.draw_color_picker_gradient_rounded(rect, stops, angle, 0.0);
    }

    /// 按有界色标绘制圆角线性渐变；输入校验失败时不追加几何。
    pub fn draw_color_picker_gradient_rounded(
        &mut self,
        rect: Rect,
        stops: &[(f32, Color32)],
        angle: f32,
        radius: f32,
    ) {
        self.draw_linear_gradient_rounded(rect, stops, angle, radius);
    }

    /// 按已排序色标绘制通用圆角线性渐变，复用颜色面板的既有几何与颜色插值。
    ///
    /// CSS 角度 90 度表示从左到右，最多 16 个色标；非法输入整体拒绝。
    /// 圆角沿用现有轮廓采样渐变，未新增解析 AA；裁剪与颜色面板绘制保持兼容。
    pub fn draw_linear_gradient_rounded(
        &mut self,
        rect: Rect,
        stops: &[(f32, Color32)],
        angle: f32,
        radius: f32,
    ) {
        if !color_paint_rect_valid(rect)
            || !angle.is_finite()
            || !radius.is_finite()
            || stops.is_empty()
            || stops.len() > COLOR_GRADIENT_MAX_STOPS
            || stops
                .iter()
                .any(|(offset, _)| !offset.is_finite() || !(0.0..=1.0).contains(offset))
            || stops.windows(2).any(|pair| pair[0].0 > pair[1].0)
            || !self.is_rect_visible(rect)
        {
            return;
        }
        let radians = angle.rem_euclid(360.0).to_radians();
        let (x, y) = radians.sin_cos();
        let direction = Vec2::new(
            if x.abs() < 1.0e-6 { 0.0 } else { x },
            if y.abs() < 1.0e-6 { 0.0 } else { -y },
        );
        let extent = direction.x.abs() * rect.width() + direction.y.abs() * rect.height();
        if !extent.is_finite() || extent <= 0.0 {
            return;
        }
        let center = rect.min + rect.size() * 0.5;
        let contour = color_paint_contour(rect, radius);
        let mut previous = (0.0, stops[0].1);
        for current in stops
            .iter()
            .copied()
            .chain(std::iter::once((1.0, stops[stops.len() - 1].1)))
        {
            if current.0 > previous.0 {
                let polygon =
                    color_paint_clip(&contour, direction, center, extent, previous.0, true);
                let polygon =
                    color_paint_clip(&polygon, direction, center, extent, current.0, false);
                let start = color_paint_premultiplied(previous.1);
                let end = color_paint_premultiplied(current.1);
                let vertices: Vec<_> = polygon
                    .into_iter()
                    .map(|position| {
                        let offset = color_paint_offset(position, direction, center, extent);
                        let t = ((offset - previous.0) / (current.0 - previous.0)).clamp(0.0, 1.0);
                        let data = std::array::from_fn(|index| {
                            start[index] + (end[index] - start[index]) * t
                        });
                        cell_graphics::Vertex::new(position, Color32::white())
                            .with_mode(COLOR_LINEAR_GRADIENT_MODE)
                            .with_data(data)
                    })
                    .collect();
                self.builder
                    .add_convex_polygon_with_attributes(&vertices, self.current_clip());
            }
            previous = current;
        }
    }

    /// 在逻辑矩形内按显式 UV 和 tint 提交图片四边形。
    pub fn draw_image_quad(&mut self, rect: Rect, uv_min: Vec2, uv_max: Vec2, tint: Color32) {
        let clip = self.current_clip();
        self.builder
            .add_quad_with_attributes(rect, tint, uv_min, uv_max, IMAGE_MODE, [0.0; 4], clip);
    }

    #[allow(clippy::too_many_arguments)]
    /// 按源像素边框拆分九宫格，保留角和边框比例后绘制到目标矩形。
    pub fn draw_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        tint: Color32,
        flip_x: bool,
        flip_y: bool,
    ) {
        self.draw_nine_slice_mode(
            rect, info, slice, tint, flip_x, flip_y, IMAGE_MODE, [0.0; 4],
        );
    }

    /// 以距离场填充模式绘制九宫格背景。
    pub fn draw_sdf_fill_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        distance_range: f32,
        color: Color32,
    ) {
        self.draw_nine_slice_mode(
            rect,
            info,
            slice,
            color,
            false,
            false,
            SDF_FILL_MODE,
            [distance_range.max(1.0e-3), 0.0, 0.0, 0.0],
        );
    }

    /// 以距离场描边模式绘制九宫格边框。
    pub fn draw_sdf_stroke_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        distance_range: f32,
        stroke: Stroke,
    ) {
        self.draw_nine_slice_mode(
            rect,
            info,
            slice,
            stroke.color,
            false,
            false,
            SDF_STROKE_MODE,
            [distance_range.max(1.0e-3), stroke.width.max(0.0), 0.0, 0.0],
        );
    }

    /// 以距离场发光模式绘制九宫格外观。
    pub fn draw_sdf_glow_nine_slice(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        distance_range: f32,
        width: f32,
        color: Color32,
    ) {
        self.draw_nine_slice_mode(
            rect,
            info,
            slice,
            color,
            false,
            false,
            SDF_GLOW_MODE,
            [distance_range.max(1.0e-3), width.max(0.0), 0.0, 0.0],
        );
    }

    /// 将两个解析圆盘绘制为平滑最小值合并的 SDF 场。
    /// 四边形仅给出保守包围范围，片元着色器在局部像素空间计算并集。
    pub fn draw_sdf_fusion(
        &mut self,
        source: Vec2,
        target: Vec2,
        source_radius: f32,
        target_radius: f32,
        softness: f32,
        color: Color32,
    ) {
        if ![
            source.x,
            source.y,
            target.x,
            target.y,
            source_radius,
            target_radius,
            softness,
        ]
        .into_iter()
        .all(f32::is_finite)
            || color.a() == 0
        {
            return;
        }
        let source_radius = source_radius.max(0.0);
        let target_radius = target_radius.max(0.0);
        let softness = softness.clamp(0.1, 48.0);
        let glow_extent = (source_radius.min(target_radius) * 0.42).clamp(1.5, 4.5);
        // 平滑并集最多使每个圆盘向外扩展 k/4；
        // 还需为高亮边缘和有色外发光留出空间。
        let feather = 2.0 + softness * 0.25 + glow_extent;
        let min = Vec2::new(
            (source.x - source_radius).min(target.x - target_radius) - feather,
            (source.y - source_radius).min(target.y - target_radius) - feather,
        );
        let max = Vec2::new(
            (source.x + source_radius).max(target.x + target_radius) + feather,
            (source.y + source_radius).max(target.y + target_radius) + feather,
        );
        let rect = Rect::from_min_max(min, max);
        self.builder.add_quad_with_attributes(
            rect,
            color,
            rect.min - source,
            rect.max - source,
            SDF_FUSION_MODE - softness,
            [
                target.x - source.x,
                target.y - source.y,
                source_radius,
                target_radius,
            ],
            self.current_clip(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_nine_slice_mode(
        &mut self,
        rect: Rect,
        info: &ImageInfo,
        slice: NineSlice,
        tint: Color32,
        flip_x: bool,
        flip_y: bool,
        mode: f32,
        data: [f32; 4],
    ) {
        let size = rect.size();
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let image_width = info.size.x.max(1.0);
        let image_height = info.size.y.max(1.0);
        let (source_left, source_right) =
            fit_borders(slice.left.max(0.0), slice.right.max(0.0), image_width);
        let (source_top, source_bottom) =
            fit_borders(slice.top.max(0.0), slice.bottom.max(0.0), image_height);
        let (mut left, mut right) = if flip_x {
            (source_right, source_left)
        } else {
            (source_left, source_right)
        };
        let (mut top, mut bottom) = if flip_y {
            (source_bottom, source_top)
        } else {
            (source_top, source_bottom)
        };
        (left, right) = fit_borders(left, right, size.x);
        (top, bottom) = fit_borders(top, bottom, size.y);

        let cols = [
            rect.min.x,
            rect.min.x + left,
            rect.max.x - right,
            rect.max.x,
        ];
        let rows = [
            rect.min.y,
            rect.min.y + top,
            rect.max.y - bottom,
            rect.max.y,
        ];
        let uv_width = info.uv_max.x - info.uv_min.x;
        let uv_height = info.uv_max.y - info.uv_min.y;
        let mut u = [
            info.uv_min.x,
            info.uv_min.x + uv_width * (source_left / image_width),
            info.uv_max.x - uv_width * (source_right / image_width),
            info.uv_max.x,
        ];
        let mut v = [
            info.uv_min.y,
            info.uv_min.y + uv_height * (source_top / image_height),
            info.uv_max.y - uv_height * (source_bottom / image_height),
            info.uv_max.y,
        ];
        if flip_x {
            u.reverse();
        }
        if flip_y {
            v.reverse();
        }
        let clip = self.current_clip();
        self.builder.add_nine_slice_grid(
            cols,
            rows,
            u,
            v,
            tint,
            mode,
            data,
            slice.fill_center,
            clip,
        );
    }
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
mod tests {
    use super::*;

    struct PaintMeasurementProbe {
        id: crate::WidgetId,
        bounds: Rect,
        observations: std::rc::Rc<std::cell::RefCell<Vec<(crate::font::MeasurementStamp, Vec2)>>>,
        overlay_observations: Option<
            std::rc::Rc<
                std::cell::RefCell<Vec<(&'static str, crate::font::MeasurementStamp, Vec2)>>,
            >,
        >,
    }
    impl PaintMeasurementProbe {
        fn new(
            observations: std::rc::Rc<
                std::cell::RefCell<Vec<(crate::font::MeasurementStamp, Vec2)>>,
            >,
        ) -> Self {
            Self {
                id: crate::WidgetId::new_v4(),
                bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(240.0, 80.0)),
                observations,
                overlay_observations: None,
            }
        }
        fn observe_overlay(&self, stage: &'static str) {
            if let Some(observations) = &self.overlay_observations {
                observations.borrow_mut().push((
                    stage,
                    crate::widgets::widget::text_measure::font_measurement_stamp(),
                    crate::widgets::widget::estimate_text_size("iiiiWW", 19.0),
                ));
            }
        }
    }
    impl crate::Widget for PaintMeasurementProbe {
        fn id(&self) -> crate::WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(240.0, 80.0)
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, renderer: &mut Renderer) {
            // Menu 与 Tab 也在绘制中测量；等价探针记录选中的上下文，
            // 随后仍通过同一个 Renderer 实例绘制。
            let stamp = crate::widgets::widget::text_measure::font_measurement_stamp();
            let size = crate::widgets::widget::estimate_text_size("iiiiWW", 19.0);
            self.observations.borrow_mut().push((stamp, size));
            renderer.draw_text(self.bounds.min, "iiiiWW", Color32::white(), 19.0, None);
        }
        fn is_dirty(&self) -> bool {
            true
        }
        fn invalidation(&self) -> crate::WidgetInvalidation {
            crate::WidgetInvalidation::Paint
        }
        fn overlay_descriptor(&self) -> Option<crate::OverlayDescriptor> {
            self.overlay_observations.as_ref()?;
            self.observe_overlay("descriptor");
            Some(crate::OverlayDescriptor::popup(
                crate::OverlayKind::CustomPopup,
                self.bounds,
            ))
        }
        fn prepare_overlay(&mut self, _: Rect) {
            self.observe_overlay("prepare");
        }
        fn render_overlay(&self, renderer: &mut Renderer) {
            self.observe_overlay("nonportal_paint");
            self.render(renderer);
        }
        fn mark_clean(&mut self) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }
    fn custom_paint_font() -> FontAtlas {
        let mut fonts = crate::FontManager::empty();
        fonts
            .register_font(
                "Paint Mono",
                include_bytes!("../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"),
            )
            .unwrap();
        fonts.set_default_family(
            crate::FontRole::Ui,
            crate::FontFamilyList::new([crate::FontFamily::named("Paint Mono")]),
        );
        let mut atlas = FontAtlas::with_manager(fonts);
        atlas.set_scale_factor(2.0);
        atlas
    }
    #[test]
    fn ordinary_and_capture_renderer_paint_measure_from_their_custom_font_and_dpr() {
        for capture in [false, true] {
            let mut font = custom_paint_font();
            let service = font.measurement_service();
            let expected = service
                .try_measure_text_with_request_and_options(
                    "iiiiWW",
                    19.0,
                    TextLayoutOptions::default(),
                    &FontRequest::default(),
                )
                .unwrap();
            let previous = crate::widgets::widget::text_measure::active_font_measurement_stamp();
            let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let widget = PaintMeasurementProbe::new(observations.clone());
            let mut renderer = if capture {
                Renderer::new_with_widget_capture(&mut font, None)
            } else {
                Renderer::new(&mut font, None)
            };
            renderer.render_widget(&widget);
            assert!(!renderer.into_mesh().glyphs.is_empty());
            assert_eq!(
                &*observations.borrow(),
                &[(service.measurement_stamp(), expected.bounds.size())]
            );
            assert_eq!(
                crate::widgets::widget::text_measure::active_font_measurement_stamp(),
                previous
            );
        }
    }
    #[test]
    fn direct_scene_render_and_export_snapshot_keep_paint_measurement_on_the_scene_service() {
        let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let widget = PaintMeasurementProbe::new(observations.clone());
        let id = widget.id();
        let mut font = custom_paint_font();
        let service = font.measurement_service();
        let expected = service
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                19.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        let mut scene = crate::UiScene::with_font(widget, font);
        assert!(!scene.render(Vec2::new(240.0, 80.0)).glyphs.is_empty());
        let snapshot = scene.mesh_snapshot(Vec2::new(240.0, 80.0));
        assert!(!snapshot.combined_mesh.glyphs.is_empty());
        assert!(snapshot.nodes.iter().any(|node| node.id == id));
        assert!(observations.borrow().len() >= 2);
        assert!(
            observations
                .borrow()
                .iter()
                .all(|actual| *actual == (service.measurement_stamp(), expected.bounds.size()))
        );
        assert_eq!(
            snapshot.font_atlas.pixels,
            scene.font_atlas().borrow().texture_data()
        );
    }
    #[test]
    fn direct_render_and_snapshot_keep_overlay_preparation_descriptors_and_nonportal_paint_in_scope()
     {
        let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let overlays = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut widget = PaintMeasurementProbe::new(observations);
        widget.overlay_observations = Some(overlays.clone());
        let mut font = custom_paint_font();
        let service = font.measurement_service();
        let expected = service
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                19.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        let mut scene = crate::UiScene::with_font(widget, font);
        overlays.borrow_mut().clear();
        for snapshot in [false, false, true] {
            if snapshot {
                scene.mesh_snapshot(Vec2::new(240.0, 80.0));
            } else {
                scene.root_mut();
                scene.render(Vec2::new(240.0, 80.0));
            }
        }
        let actual = overlays.borrow();
        for stage in ["descriptor", "prepare", "nonportal_paint"] {
            assert!(
                actual.iter().any(|entry| entry.0 == stage),
                "missing {stage}"
            );
        }
        assert!(actual.iter().all(
            |entry| entry.1 == service.measurement_stamp() && entry.2 == expected.bounds.size()
        ));
    }

    #[test]
    fn color_paint_checker_cost_is_constant_and_rounded_shapes_stay_bounded() {
        let mut font = FontAtlas::default();
        for size in [1.0, 5.0, 20.0] {
            let mut renderer = Renderer::new(&mut font, None);
            renderer.draw_color_picker_checkerboard(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(240.0, 12.0)),
                size,
                Color32::white(),
                Color32::black(),
            );
            let mesh = renderer.into_mesh();
            assert_eq!((mesh.vertices.len(), mesh.indices.len()), (4, 6));
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.mode == COLOR_CHECKERBOARD_MODE)
            );
        }
        let mut renderer = Renderer::new(&mut font, None);
        let rect = Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(250.0, 22.0));
        renderer.draw_color_picker_hue_bar_rounded(rect, 1.0, 6.0);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.vertices.len(), 36);
        assert_eq!(mesh.indices.len(), 102);
        assert!(mesh.vertices.iter().all(|v| v.pos.x >= rect.min.x - 0.0001
            && v.pos.x <= rect.max.x + 0.0001
            && v.pos.y >= rect.min.y - 0.0001
            && v.pos.y <= rect.max.y + 0.0001
            && v.mode == 3.0));
    }

    #[test]
    fn color_paint_rejects_invalid_input_without_partial_geometry() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.0));
        let white = Color32::white();
        for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            renderer.draw_color_picker_checkerboard(rect, size, white, white);
        }
        for rect in [
            Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            Rect::from_min_max(Vec2::ZERO, Vec2::new(f32::NAN, 1.0)),
        ] {
            renderer.draw_color_picker_gradient(rect, &[(0.0, white), (1.0, white)], 90.0);
        }
        for stops in [
            vec![],
            vec![(0.7, white), (0.3, white)],
            vec![(f32::NAN, white)],
            vec![(1.1, white)],
            vec![(0.0, white); 17],
        ] {
            renderer.draw_color_picker_gradient(rect, &stops, 90.0);
        }
        renderer.draw_color_picker_gradient(rect, &[(0.0, white)], f32::INFINITY);
        renderer.draw_color_picker_palette_rounded(rect, f32::NAN, 1.0, 3.0);
        renderer.draw_color_picker_hue_bar_rounded(rect, 1.0, f32::NAN);
        assert!(renderer.into_mesh().is_empty());
    }

    #[test]
    fn color_paint_gradient_stop_budget_and_clip_survive_piecewise_geometry() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let clip = Rect::from_min_max(Vec2::new(5.0, 5.0), Vec2::new(95.0, 25.0));
        renderer.push_clip(clip);
        let stops: Vec<_> = (0..16)
            .map(|i| {
                (
                    i as f32 / 15.0,
                    Color32::from_rgba_unmultiplied(i * 17, 0, 255, 128),
                )
            })
            .collect();
        renderer.draw_color_picker_gradient_rounded(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 30.0)),
            &stops,
            37.0,
            6.0,
        );
        let mesh = renderer.into_mesh();
        assert!(!mesh.is_empty());
        assert!(mesh.vertices.len() <= 16 * 40);
        assert!(mesh.vertices.iter().all(|v| v.clip_min == clip.min
            && v.clip_max == clip.max
            && v.mode == COLOR_LINEAR_GRADIENT_MODE
            && v.data.iter().all(|v| v.is_finite())));
    }

    #[test]
    fn failed_text_preparation_never_panics_or_publishes_a_partial_ui_mesh() {
        let mut font = FontAtlas::with_manager(crate::FontManager::new());
        font.layout_text("A", 18.0, Vec2::ZERO, None);
        let mut limits = font.limits();
        limits.max_glyphs = 1;
        font.set_limits(limits).unwrap();
        let mut renderer = Renderer::new(&mut font, None);
        renderer.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 100.0)),
            Some(Color32::white()),
            None,
        );
        let failed = renderer.draw_text(Vec2::ZERO, "B", Color32::white(), 18.0, None);
        assert_eq!(failed.error(), Some(crate::FontLoadError::AtlasCapacity));
        let mesh = renderer.into_mesh();
        assert!(mesh.glyphs.is_empty());
        assert!(mesh.vertices.is_empty());
        assert_eq!(font.take_error(), Some(crate::FontLoadError::AtlasCapacity));
    }
    use crate::font::FontAtlas;
    use crate::frame::Shadow;
    use math::{Color32, Rect, Vec2};

    #[test]
    fn scaled_paint_uses_inverse_clip_and_restores_ancestor_clip() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let ancestor = Rect::from_min_max(Vec2::new(25.0, 30.0), Vec2::new(100.0, 110.0));
        renderer.push_clip(ancestor);
        let viewport = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(90.0, 100.0));
        let delta = Vec2::new(5.0, 10.0);
        renderer
            .render_scaled_translated_clipped(viewport, delta, 2.0, |renderer| {
                assert_eq!(
                    renderer.clip_rect(),
                    Some(Rect::from_min_max(
                        Vec2::new(10.0, 10.0),
                        Vec2::new(42.5, 45.0)
                    ))
                );
                renderer.push_clip(Rect::from_min_max(
                    Vec2::new(15.0, 15.0),
                    Vec2::new(60.0, 60.0),
                ));
                renderer.draw_image_quad(
                    Rect::from_min_max(Vec2::new(20.0, 20.0), Vec2::new(30.0, 30.0)),
                    Vec2::ZERO,
                    Vec2::splat(1.0),
                    Color32::white(),
                );
                renderer.pop_clip();
            })
            .unwrap();
        assert_eq!(renderer.clip_rect(), Some(ancestor));
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.vertices[0].pos, Vec2::new(45.0, 50.0));
        assert!(
            mesh.vertices.iter().all(
                |v| v.clip_min == Vec2::new(35.0, 40.0) && v.clip_max == Vec2::new(90.0, 100.0)
            )
        );
        assert_eq!(mesh.vertices[0].uv, Vec2::ZERO);
    }

    #[test]
    fn invalid_scaled_paint_skips_callback_and_overflow_rolls_back_output() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0));
        renderer.draw_image_quad(viewport, Vec2::ZERO, Vec2::splat(1.0), Color32::white());
        let before = renderer.builder.vertex_count();
        for scale in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            assert!(
                renderer
                    .render_scaled_translated_clipped(viewport, Vec2::ZERO, scale, |_| panic!(
                        "invalid transform must not paint"
                    ))
                    .is_err()
            );
            assert_eq!(renderer.builder.vertex_count(), before);
            assert_eq!(renderer.clip_rect(), None);
        }
        assert!(
            renderer
                .render_scaled_translated_clipped(viewport, Vec2::ZERO, 2.0, |renderer| {
                    renderer.draw_image_quad(
                        Rect::from_min_max(Vec2::ZERO, Vec2::splat(f32::MAX)),
                        Vec2::ZERO,
                        Vec2::splat(1.0),
                        Color32::white(),
                    );
                })
                .is_err()
        );
        assert_eq!(renderer.builder.vertex_count(), before);
        assert_eq!(renderer.clip_rect(), None);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.indices.len(), 6);
        assert_eq!(mesh.draw_ranges[0].count, 6);
    }

    #[test]
    fn external_images_use_the_current_clip_and_stay_between_surrounding_paint_operations() {
        use cell_graphics::{
            UiDrawKind,
            paint_image::{EXTERNAL_IMAGE_MODE, ExternalImageId, PaintImage},
        };
        let id = ExternalImageId::new();
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(40.0, 60.0));
        let outer_clip = Rect::from_min_max(Vec2::new(5.0, 8.0), Vec2::new(35.0, 50.0));
        renderer.draw_rect(rect, Some(Color32::white()), None);
        renderer.push_clip(outer_clip);
        renderer.push_clip(Rect::from_min_max(
            Vec2::new(10.0, 12.0),
            Vec2::new(45.0, 40.0),
        ));
        let tint = Color32::from_rgba_unmultiplied(120, 180, 240, 128);
        renderer.draw_external_image(id, rect, tint);
        renderer.draw_text(Vec2::new(10.0, 12.0), "x", Color32::white(), 12.0, None);
        renderer.pop_clip();
        renderer.draw_external_image_rotated(id, rect, tint, std::f32::consts::FRAC_PI_2);
        renderer.pop_clip();
        renderer.draw_rect(rect, Some(Color32::white()), None);
        let mesh = renderer.into_mesh();
        assert!(
            matches!(mesh.paint_images.as_slice(), [PaintImage::External(a), PaintImage::External(b)] if *a == id && *b == id)
        );
        assert_eq!(
            mesh.draw_ranges
                .iter()
                .map(|range| range.kind)
                .collect::<Vec<_>>(),
            vec![
                UiDrawKind::Geometry,
                UiDrawKind::Glyph,
                UiDrawKind::Geometry
            ]
        );
        let external = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE)
            .collect::<Vec<_>>();
        assert_eq!(external.len(), 8);
        assert!(external[..4].iter().all(|vertex| vertex.data[0] == 0.0
            && vertex.color == tint
            && vertex.clip_min == Vec2::new(10.0, 12.0)
            && vertex.clip_max == Vec2::new(35.0, 40.0)));
        assert!(external[4..].iter().all(|vertex| vertex.data[0] == 1.0
            && vertex.color == tint
            && vertex.clip_min == outer_clip.min
            && vertex.clip_max == outer_clip.max));
        assert_eq!(external[0].pos, rect.min);
        assert_ne!(external[4].pos, rect.min);
        assert!(mesh.image_mapping.is_none());
    }

    #[test]
    fn draw_text_empty_returns_zero_rect() {
        let mut font = FontAtlas::default();
        let mut r = Renderer::new(&mut font, None);
        let origin = Vec2::new(10.0, 10.0);
        let layout = r.draw_text(origin, "", math::Color32::white(), 12.0, None);
        assert_eq!(layout.bounds.min, origin);
        assert_eq!(layout.bounds.max, origin);
    }

    #[test]
    fn text_raster_lod_preserves_exact_geometry_scale_and_clip() {
        let mut source_font = FontAtlas::default();
        let mut source = Renderer::new(&mut source_font, None);
        source.draw_text(Vec2::ZERO, "Zoom", Color32::white(), 12.0, Some(100.0));
        let source = source.into_mesh();

        let origin = Vec2::new(31.0, 47.0);
        let clip = Rect::from_min_max(Vec2::new(20.0, 30.0), Vec2::new(260.0, 180.0));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        renderer.push_clip(clip);
        renderer.draw_text_with_raster_lod(
            origin,
            "Zoom",
            Color32::white(),
            24.0,
            Some(200.0),
            12.0,
        );
        let output = renderer.into_mesh();
        assert_eq!(output.glyphs.len(), source.glyphs.len());
        for (actual, expected) in output.glyphs.iter().zip(source.glyphs.iter()) {
            assert_eq!(actual.min, origin + expected.min * 2.0);
            assert_eq!(actual.max, origin + expected.max * 2.0);
            assert_eq!((actual.clip_min, actual.clip_max), (clip.min, clip.max));
        }
    }

    #[test]
    fn draw_rect_and_text_produces_mesh_vertices() {
        let mut font = FontAtlas::default();
        let mut r = Renderer::new(&mut font, None);
        r.draw_rect(
            math::Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0)),
            Some(math::Color32::white()),
            None,
        );
        r.draw_text(
            Vec2::new(2.0, 2.0),
            "Hi",
            math::Color32::white(),
            12.0,
            None,
        );
        let mesh = r.into_mesh();
        assert!(!mesh.vertices.is_empty() || !mesh.indices.is_empty());
    }

    #[test]
    fn rounded_rect_aa_keeps_a_one_physical_pixel_fringe() {
        let mut font = FontAtlas::default();
        assert!(font.set_scale_factor(2.0));
        let mut renderer = Renderer::new(&mut font, None);
        renderer.draw_rounded_rect_aa(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(44.0, 24.0)),
            12.0,
            Some(Color32::white()),
            None,
        );

        let mesh = renderer.into_mesh();
        let min_x = mesh
            .vertices
            .iter()
            .map(|vertex| vertex.pos.x)
            .fold(f32::INFINITY, f32::min);
        assert!((min_x + 0.25).abs() < 0.01);
        assert_eq!(mesh.vertices.len(), 4);
        assert!(mesh.vertices.iter().all(|vertex| vertex.mode == -1.0));
    }

    #[test]
    fn polyline_aa_keeps_a_one_physical_pixel_side_feather() {
        let mut font = FontAtlas::default();
        assert!(font.set_scale_factor(2.0));
        let mut renderer = Renderer::new(&mut font, None);
        renderer.draw_polyline_aa(
            &[Vec2::ZERO, Vec2::new(20.0, 0.0)],
            StrokeStyle::new(Color32::white(), 2.0),
        );

        let mesh = renderer.into_mesh();
        let first_row = &mesh.vertices[..4];
        assert!((first_row[0].pos.y - first_row[1].pos.y - 0.5).abs() < 1.0e-4);
        assert_eq!(first_row[0].color.a(), 0);
        assert_eq!(first_row[1].color.a(), 255);
        assert_eq!(first_row[2].color.a(), 255);
        assert_eq!(first_row[3].color.a(), 0);
    }

    #[test]
    fn rect_visibility_uses_active_clip() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let inside = Rect::from_min_max(Vec2::new(5.0, 5.0), Vec2::new(15.0, 15.0));
        let outside = Rect::from_min_max(Vec2::new(25.0, 25.0), Vec2::new(35.0, 35.0));

        assert!(renderer.is_rect_visible(outside));
        renderer.push_clip(Rect::from_min_max(Vec2::ZERO, Vec2::new(20.0, 20.0)));
        assert!(renderer.is_rect_visible(inside));
        assert!(!renderer.is_rect_visible(outside));
    }

    #[test]
    fn draw_rounded_rect_with_shadow_generates_geometry() {
        let mut font = FontAtlas::default();
        let mut r = Renderer::new(&mut font, None);
        r.draw_rounded_rect_with_shadow(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 80.0)),
            12.0,
            Some(Color32::from_rgb(40, 44, 60)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(255, 255, 255, 80),
                2.0,
            )),
            Some(Shadow {
                offset: Vec2::new(6.0, 6.0),
                spread: 6.0,
                blur: 18.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
            }),
        );

        let mesh = r.into_mesh();
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.indices.is_empty());
    }

    #[test]
    fn sdf_fusion_emits_a_procedural_union_quad_with_local_centers() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        renderer.draw_sdf_fusion(
            Vec2::new(20.0, 24.0),
            Vec2::new(56.0, 24.0),
            7.0,
            8.0,
            14.0,
            Color32::white(),
        );
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.vertices.len(), 4);
        assert!(mesh.vertices.iter().all(|vertex| vertex.mode < -3.5));
        assert_eq!(mesh.vertices[0].data, [36.0, 0.0, 7.0, 8.0]);
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
        // k/4 可能超出原圆边界，需保持并集不被裁切。
        assert!(mesh.vertices[0].pos.x <= 20. - 7. - 14. / 4.);
        assert!(mesh.vertices[2].pos.x >= 56. + 8. + 14. / 4.);
    }

    #[test]
    fn capture_and_replay_mesh() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let capture = renderer.begin_capture();
        renderer.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
            Some(Color32::white()),
            None,
        );
        let captured = renderer.end_capture(capture);
        assert!(!captured.vertices.is_empty());
        assert!(!captured.indices.is_empty());

        renderer.draw_mesh(&captured).unwrap();
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.vertices.len(), captured.vertices.len());
        assert_eq!(mesh.indices.len(), captured.indices.len());
    }

    #[test]
    fn retained_layer_capture_is_unclipped_and_does_not_leak_into_parent() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(40.));
        let outside = Rect::from_min_max(Vec2::splat(80.), Vec2::splat(100.));
        renderer.push_clip(viewport);
        renderer.draw_rect(viewport, Some(Color32::white()), None);
        let layer = renderer.capture_unclipped(|capture| {
            assert_eq!(capture.clip_rect(), None);
            assert!(capture.is_rect_visible(outside));
            capture.draw_rect(outside, Some(Color32::white()), None);
            // 局部裁剪即使入栈出栈不平衡，也不能改变父级裁剪栈。
            capture.push_clip(outside);
        });
        assert_eq!(renderer.clip_rect(), Some(viewport));
        let parent = renderer.into_mesh();
        assert_eq!(parent.vertices.len(), 4);
        assert_eq!(parent.indices.len(), 6);
        assert_eq!(parent.draw_ranges.len(), 1);
        assert_eq!(parent.vertices[0].pos, viewport.min);
        assert_eq!(layer.vertices[0].pos, outside.min);
        assert_eq!(layer.vertices[0].clip_min, Vec2::splat(f32::NEG_INFINITY));
        assert_eq!(layer.vertices[0].clip_max, Vec2::splat(f32::INFINITY));
    }

    #[test]
    fn retained_layer_translation_preserves_geometry_glyphs_and_source_clip() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let source = Rect::from_min_max(Vec2::new(70., 10.), Vec2::new(120., 50.));
        let local_clip = Rect::from_min_max(Vec2::new(72., 12.), Vec2::new(115., 45.));
        let layer = renderer.capture_unclipped(|capture| {
            capture.push_clip(local_clip);
            capture.draw_rounded_rect(source, 5., Some(Color32::white()), None);
            capture.draw_text(source.min, "Node 200", Color32::white(), 12., None);
        });
        assert!(!layer.glyphs.is_empty());
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
        let ancestor = Rect::from_min_max(Vec2::new(4., 4.), Vec2::splat(90.));
        renderer.push_clip(ancestor);
        let delta = Vec2::new(-60., 3.);
        renderer
            .draw_mesh_translated_clipped(&layer, viewport, delta)
            .unwrap();
        let painted = renderer.into_mesh();
        let expected_clip = Rect::from_min_max(local_clip.min + delta, local_clip.max + delta);
        assert_eq!(painted.indices, layer.indices);
        assert_eq!(painted.draw_ranges, layer.draw_ranges);
        for (original, moved) in layer.vertices.iter().zip(&painted.vertices) {
            assert_eq!(moved.pos, original.pos + delta);
            assert_eq!(moved.uv, original.uv);
            assert_eq!(moved.data, original.data);
            assert_eq!(moved.clip_min, expected_clip.min);
            assert_eq!(moved.clip_max, expected_clip.max);
        }
        for (original, moved) in layer.glyphs.iter().zip(&painted.glyphs) {
            assert_eq!(moved.min, original.min + delta);
            assert_eq!(moved.max, original.max + delta);
            assert_eq!(moved.uv_min, original.uv_min);
            assert_eq!(moved.uv_max, original.uv_max);
            assert_eq!(moved.clip_min, expected_clip.min);
            assert_eq!(moved.clip_max, expected_clip.max);
        }
        assert_eq!(layer.vertices[0].clip_min, local_clip.min);
    }

    #[test]
    fn retained_layer_zero_translation_still_clips_geometry_and_glyphs() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let layer = renderer.capture_unclipped(|capture| {
            capture.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.)),
                Some(Color32::white()),
                None,
            );
            capture.draw_text(
                Vec2::new(20., 20.),
                "Blueprint",
                Color32::white(),
                12.,
                None,
            );
        });
        let viewport = Rect::from_min_max(Vec2::splat(10.), Vec2::splat(90.));
        let ancestor = Rect::from_min_max(Vec2::splat(20.), Vec2::splat(100.));
        renderer.push_clip(ancestor);
        renderer
            .draw_mesh_translated_clipped(&layer, viewport, Vec2::ZERO)
            .unwrap();
        let painted = renderer.into_mesh();
        let clip = intersect_rect(viewport, ancestor);
        assert!(!painted.glyphs.is_empty());
        assert!(
            painted
                .vertices
                .iter()
                .all(|v| v.clip_min == clip.min && v.clip_max == clip.max)
        );
        assert!(
            painted
                .glyphs
                .iter()
                .all(|g| g.clip_min == clip.min && g.clip_max == clip.max)
        );
        assert_eq!(painted.vertices[0].pos, layer.vertices[0].pos);
    }

    #[test]
    fn retained_layer_rejects_reset_atlas_and_invalid_transform_atomically() {
        let mut font = FontAtlas::default();
        let layer = Renderer::new(&mut font, None).capture_unclipped(|capture| {
            capture.draw_text(Vec2::ZERO, "Node", Color32::white(), 12., None);
        });
        assert!(font.set_scale_factor(2.));
        let mut renderer = Renderer::new(&mut font, None);
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
        renderer.draw_rect(viewport, Some(Color32::white()), None);
        assert_eq!(
            renderer.draw_mesh_translated_clipped(&layer, viewport, Vec2::ZERO),
            Err(TranslatedMeshError::Atlas(StaleMeshError::FontAtlas))
        );
        let geometry = renderer.capture_unclipped(|capture| {
            capture.draw_image_quad(
                Rect::from_min_max(Vec2::splat(f32::MAX * 0.5), Vec2::splat(f32::MAX)),
                Vec2::ZERO,
                Vec2::splat(1.),
                Color32::white(),
            );
        });
        for delta in [Vec2::splat(f32::NAN), Vec2::splat(f32::MAX)] {
            assert_eq!(
                renderer.draw_mesh_translated_clipped(&geometry, viewport, delta),
                Err(TranslatedMeshError::InvalidTransform)
            );
        }
        let painted = renderer.into_mesh();
        assert_eq!(painted.vertices.len(), 4);
        assert_eq!(painted.indices.len(), 6);
        assert_eq!(painted.draw_ranges.len(), 1);
        assert!(painted.glyphs.is_empty());
    }

    #[test]
    fn retained_layer_rebases_grown_image_atlas_and_rejects_foreign_atlas() {
        let mut font = FontAtlas::default();
        let mut images = UiTextureAtlas::new(8, 8);
        let handle = images.insert_rgba8(2, 2, &[255; 16]);
        let rect = Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.));
        let layer = Renderer::new(&mut font, Some(&images)).capture_unclipped(|capture| {
            let info = capture.image_info(handle).unwrap();
            capture.draw_image_quad(rect, info.uv_min, info.uv_max, Color32::white());
        });
        images.insert_rgba8(16, 16, &[255; 1024]);
        assert_ne!(
            layer.image_mapping,
            Some(images.texture_version().mapping())
        );
        let expected = images.image_info(handle).unwrap();
        let mut renderer = Renderer::new(&mut font, Some(&images));
        renderer
            .draw_mesh_translated_clipped(&layer, rect, Vec2::ZERO)
            .unwrap();
        let painted = renderer.into_mesh();
        assert_eq!(painted.vertices[0].uv, expected.uv_min);
        assert_eq!(
            painted.image_mapping,
            Some(images.texture_version().mapping())
        );

        let foreign = UiTextureAtlas::new(8, 8);
        let mut renderer = Renderer::new(&mut font, Some(&foreign));
        renderer.draw_rect(rect, Some(Color32::white()), None);
        assert_eq!(
            renderer.draw_mesh_translated_clipped(&layer, rect, Vec2::ZERO),
            Err(TranslatedMeshError::Atlas(StaleMeshError::ImageAtlas))
        );
        assert_eq!(renderer.into_mesh().vertices.len(), 4);
    }
    #[test]
    fn full_font_request_selects_distinct_real_weight_glyphs() {
        let mut atlas = FontAtlas::default();
        let mut renderer = Renderer::new(&mut atlas, None);
        let regular = renderer.draw_text_with_request(
            Vec2::ZERO,
            "Login",
            Color32::white(),
            20.,
            None,
            &FontRequest::default().with_weight(crate::FontWeight::REGULAR),
        );
        let semibold = renderer.draw_text_with_request(
            Vec2::ZERO,
            "Login",
            Color32::white(),
            20.,
            None,
            &FontRequest::default().with_weight(crate::FontWeight::SEMIBOLD),
        );
        assert_ne!(regular.glyphs[0].uv_min, semibold.glyphs[0].uv_min);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod uv_streaming_atomic_tests {
    use super::*;
    use crate::font::{FontAtlasLimits, FontLoadError, FontSourceRecoveryFixture};

    #[test]
    fn rejected_layouts_leave_raw_builder_and_merged_tail_range_unchanged() {
        let fixture = FontSourceRecoveryFixture::new("uv-streaming-builder-atomicity");
        let mut foreign_font = FontAtlas::default();
        let foreign = foreign_font.layout_text("BA", 18.0, Vec2::ZERO, None);
        assert_eq!(foreign.error(), None);
        for failure in 0..4 {
            let mut font = FontAtlas::with_manager(fixture.manager.clone());
            let good = font.layout_text("AB", 18.0, Vec2::ZERO, None);
            assert_eq!(good.error(), None);
            assert_eq!(good.glyphs.len(), 2);
            let mut renderer = Renderer::new(&mut font, None);
            renderer.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(40.0)),
                Some(Color32::white()),
                None,
            );
            renderer.draw_text_layout(&good, Color32::white()).unwrap();
            // 通过现有的消费式 API 读出尚未结束的真实构建器，再将其恢复。
            // 借此绕过 into_mesh 对错误锁存状态的清理。
            let before = std::mem::take(&mut renderer.builder).finish();
            assert!(!before.vertices.is_empty());
            assert_eq!(before.glyphs.len(), 2);
            assert_eq!(
                before.draw_ranges.last().unwrap().kind,
                cell_graphics::UiDrawKind::Glyph
            );
            renderer.builder.append_mesh(&before);
            let checkpoint = format!("{:?}", renderer.builder.checkpoint());
            let mut bad = good.clone();
            let expected_error = match failure {
                0 => {
                    // 头部仍指向目标图集，开头字形有效；
                    // 只有末尾来源取自另一份真实字体源。
                    *bad.glyphs.last_mut().unwrap() = foreign.glyphs[0].clone();
                    Some(FontLoadError::Invalid(
                        "retained glyph font source identity changed",
                    ))
                }
                1 => {
                    bad = foreign.clone();
                    None
                }
                2 => {
                    renderer.font.trim_glyph_cache();
                    renderer
                        .font
                        .set_limits(FontAtlasLimits {
                            max_glyphs: 1,
                            ..renderer.font.limits()
                        })
                        .unwrap();
                    Some(FontLoadError::AtlasCapacity)
                }
                _ => {
                    renderer.font.record_error(FontLoadError::Allocation);
                    Some(FontLoadError::Allocation)
                }
            };
            assert_eq!(
                renderer.draw_text_layout(&bad, Color32::white()),
                Err(StaleMeshError::FontAtlas)
            );
            assert_eq!(format!("{:?}", renderer.builder.checkpoint()), checkpoint);
            assert_eq!(renderer.font.take_error(), expected_error);
            let after = renderer.builder.finish(); // 有意不调用 into_mesh。
            assert_eq!(after.vertices, before.vertices);
            assert_eq!(after.indices, before.indices);
            assert_eq!(after.glyphs, before.glyphs);
            assert_eq!(after.primitives, before.primitives);
            assert_eq!(after.draw_ranges, before.draw_ranges);
            assert_eq!(after.font_mapping, before.font_mapping);
            assert_eq!(after.image_mapping, before.image_mapping);
            assert!(after.paint_images.is_empty());
            assert!(before.paint_images.is_empty());
        }
    }
}
