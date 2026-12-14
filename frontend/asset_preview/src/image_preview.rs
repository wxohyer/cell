//! 只读图像查看器；解码像素和导航均为可丢弃视图投影。

use crate::{
    image_decode::{ImagePreview, ImageRaster, SvgPreviewSource},
    image_view_input::ImageViewInput,
    image_view_state::{ImageBackground, ImageViewIntent, ImageViewState},
};
use cell_graphics::{
    svg::{SvgError, VectorGeometry},
    vector_cache::VectorCache,
};
use eui::layout::LayoutSupport;
use eui::{
    EventContext, FocusPolicy, LayoutConstraints, Renderer, Theme, UiEvent, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics,
};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, sync::Arc};
use uuid::Uuid;

const FOOTER_HEIGHT: f32 = 66.0;
const MAX_SVG_GEOMETRY_BYTES: usize = 4 * 1024 * 1024;

struct VectorView {
    cache: VectorCache,
    failed: Option<(i32, String)>,
}

impl VectorView {
    fn new() -> Self {
        Self {
            cache: VectorCache::new(MAX_SVG_GEOMETRY_BYTES),
            failed: None,
        }
    }

    fn prepare(
        &mut self,
        source: &SvgPreviewSource,
        physical_scale: f32,
    ) -> Result<Arc<VectorGeometry>, String> {
        if !physical_scale.is_finite() || physical_scale <= 0.0 {
            return Err("无效的矢量显示比例".into());
        }
        let scale = physical_scale.clamp(1.0 / 64.0, 16384.0);
        let bin = scale.log2().ceil() as i32;
        if let Some((last, message)) = &self.failed
            && *last == bin
        {
            return Err(message.clone());
        }
        match self.cache.prepare(&source.0, scale, false) {
            Ok(geometry) => Ok(geometry),
            Err(error) => {
                let message = error.to_string();
                // Active frame pins can clear without an edit; don't cache that refusal.
                if !matches!(error, SvgError::Budget(ref reason) if reason == "vector cache pinned by active frames")
                {
                    self.failed = Some((bin, message.clone()));
                }
                Err(message)
            }
        }
    }
}

fn same_vector(a: &Option<SvgPreviewSource>, b: &Option<SvgPreviewSource>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(&a.0, &b.0),
        _ => false,
    }
}

#[derive(Clone)]
/// 单个画布当前显示的像素与元数据，不承担独立文档或作者权威。
struct PreviewImage {
    raster: ImageRaster,
    vector: Option<SvgPreviewSource>,
    source_size: (u32, u32),
    format: String,
    color_info: String,
    note: String,
}

/// 单个标签页的像素与视图状态，不构成作者状态或独立图像文档。
pub struct ImagePreviewCanvas {
    id: WidgetId,
    image: Option<PreviewImage>,
    vector_view: RefCell<VectorView>,
    message: String,
    error: bool,
    view: ImageViewState,
    input: ImageViewInput,
    bounds: Rect,
    toolbar_height: f32,
    palette: eui::ThemePalette,
    dirty: bool,
    layout_dirty: bool,
}

fn valid_image(raster: &ImageRaster, source_size: (u32, u32)) -> bool {
    let len = u64::from(raster.width)
        .checked_mul(u64::from(raster.height))
        .and_then(|pixels| pixels.checked_mul(4));
    raster.width > 0
        && raster.height > 0
        && source_size.0 > 0
        && source_size.1 > 0
        && len == Some(raster.pixels.len() as u64)
}

impl ImagePreviewCanvas {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            image: None,
            vector_view: RefCell::new(VectorView::new()),
            message: "正在读取图片…".into(),
            error: false,
            view: ImageViewState::default(),
            input: ImageViewInput::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            toolbar_height: 58.0,
            palette: Theme::default().palette,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 只与 Host 当前授权投影比较；像素身份仅用于判断显示相等，
    /// 不能代替 Project 读取租约。
    pub(crate) fn presents_source(
        &self,
        preview: Option<&ImagePreview>,
        error: Option<&str>,
    ) -> bool {
        if let Some(preview) = preview {
            if !valid_image(&preview.preview, preview.source_size) {
                return self.image.is_none()
                    && self.error
                    && self.message == "图片显示数据无效：尺寸与像素长度不一致";
            }
            return !self.error
                && self.message.is_empty()
                && self.image.as_ref().is_some_and(|current| {
                    current.raster.width == preview.preview.width
                        && current.raster.height == preview.preview.height
                        && Arc::ptr_eq(&current.raster.pixels, &preview.preview.pixels)
                        && current.source_size == preview.source_size
                        && same_vector(&current.vector, &preview.vector)
                        && current.format == preview.format
                        && current.color_info == preview.color_info
                        && current.note == preview.note
                });
        }
        let message = error.unwrap_or("正在读取图片…");
        self.image.is_none() && self.error == error.is_some() && self.message == message
    }

    pub fn set_preview(&mut self, preview: ImagePreview) {
        self.install(PreviewImage {
            raster: preview.preview,
            vector: preview.vector,
            source_size: preview.source_size,
            format: preview.format,
            color_info: preview.color_info,
            note: preview.note,
        });
    }

    /// 兼容仅持有解码像素与原始尺寸的调用方。
    #[cfg(test)]
    pub fn set_image(&mut self, raster: ImageRaster, source_size: (u32, u32)) {
        self.install(PreviewImage {
            raster,
            vector: None,
            source_size,
            format: "图片".into(),
            color_info: "RGBA8 显示投影".into(),
            note: String::new(),
        });
    }

    fn install(&mut self, image: PreviewImage) {
        if !valid_image(&image.raster, image.source_size) {
            self.set_error("图片显示数据无效：尺寸与像素长度不一致");
            return;
        }
        let source_changed = self.image.as_ref().is_none_or(|current| {
            current.raster.width != image.raster.width
                || current.raster.height != image.raster.height
                || !Arc::ptr_eq(&current.raster.pixels, &image.raster.pixels)
                || current.source_size != image.source_size
                || !same_vector(&current.vector, &image.vector)
        });
        let metadata_changed = self.image.as_ref().is_none_or(|current| {
            current.format != image.format
                || current.color_info != image.color_info
                || current.note != image.note
        });
        if source_changed {
            *self.vector_view.get_mut() = VectorView::new();
            self.view
                .refresh_source(image.source_size.0, image.source_size.1);
            self.input.invalidate();
        }
        if source_changed || metadata_changed || self.error || !self.message.is_empty() {
            self.image = Some(image);
            self.message.clear();
            self.error = false;
            self.dirty = true;
        }
    }

    pub fn set_loading(&mut self) {
        self.set_message("正在读取图片…".into(), false);
    }

    pub fn set_error(&mut self, message: impl Into<String>) {
        self.set_message(message.into(), true);
    }

    fn set_message(&mut self, message: String, error: bool) {
        if self.image.is_some() || self.message != message || self.error != error {
            self.image = None;
            *self.vector_view.get_mut() = VectorView::new();
            self.view.apply(ImageViewIntent::CancelPan);
            self.input.invalidate();
            self.message = message;
            self.error = error;
            self.dirty = true;
        }
    }

    pub fn apply_intent(&mut self, intent: ImageViewIntent) -> bool {
        let changed = self.view.apply(intent);
        self.dirty |= changed;
        changed
    }

    #[cfg(test)]
    pub fn zoom_in(&mut self) {
        self.apply_intent(ImageViewIntent::ZoomAt {
            factor: 1.25,
            anchor: None,
        });
    }

    #[cfg(test)]
    pub fn zoom_out(&mut self) {
        self.apply_intent(ImageViewIntent::ZoomAt {
            factor: 0.8,
            anchor: None,
        });
    }

    #[cfg(test)]
    pub fn reset_original_size(&mut self) {
        self.apply_intent(ImageViewIntent::Original);
    }

    /// 图像视口上方当前预留的工具栏区域。
    pub fn toolbar_height(&self) -> f32 {
        self.toolbar_height
    }

    /// 工具栏换行只改变视图可用区域，不改变源图尺寸。
    pub fn set_toolbar_height(&mut self, height: f32) -> bool {
        if !height.is_finite() || (self.toolbar_height - height.max(0.0)).abs() < 0.5 {
            return false;
        }
        self.toolbar_height = height.max(0.0);
        self.view.set_viewport(self.image_viewport().size());
        self.dirty = true;
        true
    }

    pub fn view_state(&self) -> &ImageViewState {
        &self.view
    }

    pub fn image_viewport(&self) -> Rect {
        let top = self.toolbar_height.min(self.bounds.height().max(0.0));
        let bottom = FOOTER_HEIGHT.min((self.bounds.height() - top).max(0.0));
        Rect::from_min_max(
            self.bounds.min + Vec2::new(0.0, top),
            Vec2::new(self.bounds.max.x, self.bounds.max.y - bottom),
        )
    }

    fn footer(&self, renderer: &mut Renderer, image: &PreviewImage, vector_state: Option<&str>) {
        let area = self.image_viewport();
        let footer = Rect::from_min_max(Vec2::new(self.bounds.min.x, area.max.y), self.bounds.max);
        renderer.draw_rect(footer, Some(self.palette.surface), None);
        let width = (footer.width() - 24.0).max(0.0);
        let zoom = self.view.zoom() * 100.0;
        let zoom_text = if zoom < 10.0 {
            format!("{zoom:.2}%")
        } else {
            format!("{zoom:.0}%")
        };
        let title = format!(
            "{} × {}  ·  {}  ·  {}{}  ·  {}°  ·  {}",
            image.source_size.0,
            image.source_size.1,
            image.format,
            zoom_text,
            if self.view.is_fit() {
                "（适应）"
            } else {
                ""
            },
            self.view.rotation_degrees(),
            self.view.background().label(),
        );
        let resolution = if let Some(state) = vector_state {
            state.to_owned()
        } else if (image.raster.width, image.raster.height) != image.source_size {
            format!(
                "预览 {} × {}（已降采样）",
                image.raster.width, image.raster.height
            )
        } else {
            "完整分辨率".into()
        };
        for (offset, text, color) in [
            (9.0, title, self.palette.text),
            (
                28.0,
                format!("{}  ·  {resolution}", image.color_info),
                self.palette.muted,
            ),
            (
                46.0,
                if image.note.is_empty() {
                    "100%：1 原图像素 / 逻辑像素（高 DPI 屏幕使用多个设备像素）".into()
                } else {
                    format!("{}  ·  100%：1 原图像素 / 逻辑像素", image.note)
                },
                self.palette.muted,
            ),
        ] {
            renderer.draw_text(
                footer.min + Vec2::new(12.0, offset),
                &text,
                color,
                10.5,
                Some(width),
            );
        }
    }
}

impl Default for ImagePreviewCanvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ImagePreviewCanvas {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640.0, 420.0)
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.view.set_viewport(self.image_viewport().size());
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let viewport = self.image_viewport();
        if let Some(intent) = self
            .input
            .handle(ctx, event, viewport, self.image.is_some())
            && self.apply_intent(intent)
        {
            ctx.request_paint();
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        renderer.draw_rect(self.bounds, Some(self.palette.canvas), None);
        let viewport = self.image_viewport();
        if let Some(image) = &self.image {
            renderer.push_clip(viewport);
            let background = match self.view.background() {
                ImageBackground::Checker | ImageBackground::Dark => Color32::from_rgb(21, 24, 29),
                ImageBackground::Light => Color32::from_rgb(224, 226, 231),
            };
            renderer.draw_rect(viewport, Some(background), None);
            let rect = self.view.image_rect();
            let rect = Rect::from_min_max(rect.min + viewport.min, rect.max + viewport.min);
            if self.view.background() == ImageBackground::Checker {
                let center = (rect.min + rect.max) * 0.5;
                let half = self.view.rotated_size() * 0.5;
                let visible = Rect::from_min_max(
                    Vec2::new(
                        (center.x - half.x).max(viewport.min.x),
                        (center.y - half.y).max(viewport.min.y),
                    ),
                    Vec2::new(
                        (center.x + half.x).min(viewport.max.x),
                        (center.y + half.y).min(viewport.max.y),
                    ),
                );
                paint_checker(renderer, visible);
            }
            let vector = image.vector.as_ref().map(|source| {
                let size = source.0.viewport_size();
                let scale = (rect.width() / size.x).min(rect.height() / size.y);
                let center = (rect.min + rect.max) * 0.5;
                let half = size * scale * 0.5;
                let geometry = self
                    .vector_view
                    .borrow_mut()
                    .prepare(source, scale * renderer.paint_device_scale());
                geometry
                    .map(|geometry| (geometry, Rect::from_min_max(center - half, center + half)))
            });
            let state;
            if let Some(Ok((geometry, fit))) = &vector {
                renderer.draw_vector_rotated(geometry, *fit, Color32::white(), self.view.radians());
                state = Some("矢量预览".to_owned());
            } else {
                renderer.draw_raster_rotated(
                    &image.raster.pixels,
                    image.raster.width,
                    image.raster.height,
                    rect,
                    Color32::white(),
                    self.view.radians(),
                );
                state = vector
                    .and_then(Result::err)
                    .map(|error| format!("光栅回退：{error}"));
            }
            renderer.pop_clip();
            self.footer(renderer, image, state.as_deref());
        } else {
            let width = (viewport.width() - 48.0).max(0.0);
            let origin = viewport.min + Vec2::new(24.0, (viewport.height() * 0.35).max(12.0));
            renderer.draw_text(
                origin,
                if self.error {
                    "无法预览图片"
                } else {
                    "正在准备图片"
                },
                self.palette.text,
                15.0,
                Some(width),
            );
            renderer.draw_text(
                origin + Vec2::new(0.0, 30.0),
                &self.message,
                self.palette.muted,
                11.5,
                Some(width),
            );
        }
        renderer.pop_clip();
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.palette = theme.palette;
        self.dirty = true;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: FocusPolicy::Strong,
            layout_support: LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for ImagePreviewCanvas {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: eui::SemanticsRole::Group,
            label: Some("图片浏览器".into()),
            description: Some("只读图片视图。拖动平移，滚轮缩放；F 或 Home 适应，1 原始尺寸，加减缩放，Q/E 旋转，B 背景，Escape 取消平移。".into()),
            value: Some(self.image.as_ref().map_or_else(
                || self.message.clone(),
                |image| format!(
                    "{} × {}；{}；{}；预览 {} × {}；{:.2}%；{}°；{}；{}",
                    image.source_size.0, image.source_size.1, image.format, image.color_info,
                    image.raster.width, image.raster.height, self.view.zoom() * 100.0,
                    self.view.rotation_degrees(), self.view.background().label(), image.note,
                ),
            )),
            read_only: true,
            actions: vec![eui::SemanticsActionKind::Focus],
            ..Default::default()
        }
    }
}

fn paint_checker(renderer: &mut Renderer, visible: Rect) {
    if visible.width() <= 0.0 || visible.height() <= 0.0 {
        return;
    }
    // 工作量按可见屏幕限制，极端来源宽高比或缩放也不例外。
    let cell = ((visible.width() * visible.height() / 4096.0).sqrt()).max(16.0);
    let rows = (visible.height() / cell).ceil() as usize;
    let columns = (visible.width() / cell).ceil() as usize;
    for y in 0..rows {
        for x in 0..columns {
            let min = visible.min + Vec2::new(x as f32 * cell, y as f32 * cell);
            let max = Vec2::new(
                (min.x + cell).min(visible.max.x),
                (min.y + cell).min(visible.max.y),
            );
            let shade = if (x + y) % 2 == 0 { 47 } else { 58 };
            renderer.draw_rect(
                Rect::from_min_max(min, max),
                Some(Color32::from_rgb(shade, shade + 2, shade + 5)),
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_graphics::paint_image::{PaintImage, RASTER_IMAGE_MODE};
    use eui::WidgetExt;
    use eui::{FontAtlas, PointerState, UiInput, UiRuntime, UiScene};

    const SIZE: Vec2 = Vec2::new(800.0, 600.0);

    fn raster() -> ImageRaster {
        ImageRaster {
            pixels: [230, 80, 40, 128].repeat(8).into(),
            width: 4,
            height: 2,
        }
    }

    fn runtime() -> (UiRuntime, WidgetId) {
        let mut canvas = ImagePreviewCanvas::new();
        canvas.set_image(raster(), (2048, 1024));
        let id = canvas.id();
        let mut runtime = UiRuntime::new(UiScene::new(canvas));
        runtime.update(SIZE);
        (runtime, id)
    }

    fn read<T>(
        runtime: &UiRuntime,
        id: WidgetId,
        inspect: impl FnOnce(&ImagePreviewCanvas) -> T,
    ) -> T {
        runtime
            .scene()
            .with_widget(id, |widget| {
                inspect(
                    widget
                        .as_any()
                        .downcast_ref::<ImagePreviewCanvas>()
                        .unwrap(),
                )
            })
            .unwrap()
    }

    fn pointer(position: Vec2, pressed: bool, released: bool) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn routed_wheel_preserves_anchor_and_printable_shortcuts_share_navigation() {
        let (mut runtime, id) = runtime();
        let area = read(&runtime, id, ImagePreviewCanvas::image_viewport);
        let local = Vec2::new(570.0, 260.0);
        let before = read(&runtime, id, |canvas| canvas.view.clone());
        let source_pixel = (local - before.image_rect().min) / before.zoom();
        runtime.focus_widget(id);
        runtime.pointer_moved(area.min + local);
        runtime.scroll(Vec2::new(0.0, -40.0));
        let frame = runtime.update(SIZE);
        let after = read(&runtime, id, |canvas| canvas.view.clone());
        assert!(after.zoom() > before.zoom());
        assert!(!after.is_fit());
        assert!(((local - after.image_rect().min) / after.zoom() - source_pixel).length() < 0.001);
        assert!(
            frame.actions.is_empty(),
            "view navigation must not emit author commands"
        );
        runtime.insert_text("1");
        runtime.update(SIZE);
        assert_eq!(read(&runtime, id, |canvas| canvas.view.zoom()), 1.0);
        runtime.insert_text("e");
        runtime.insert_text("b");
        runtime.update(SIZE);
        assert_eq!(
            read(&runtime, id, |canvas| canvas.view.rotation_degrees()),
            90
        );
        assert_eq!(
            read(&runtime, id, |canvas| canvas.view.background()),
            ImageBackground::Dark
        );
        runtime.insert_text("f");
        runtime.update(SIZE);
        assert!(read(&runtime, id, |canvas| canvas.view.is_fit()));
    }

    #[test]
    fn routed_pan_keeps_capture_outside_and_uses_the_final_release_position() {
        let (mut runtime, id) = runtime();
        let area = read(&runtime, id, ImagePreviewCanvas::image_viewport);
        let start = area.min + Vec2::new(80.0, 80.0);
        runtime.pointer_moved(start);
        runtime.pointer_pressed();
        runtime.pointer_moved(start + Vec2::new(3.0, 0.0));
        runtime.update(SIZE);
        assert_eq!(runtime.scene().focused_widget(), Some(id));
        assert_eq!(read(&runtime, id, |canvas| canvas.view.pan()), Vec2::ZERO);
        runtime.pointer_moved(Vec2::new(850.0, start.y + 100.0));
        runtime.update(SIZE);
        assert!(read(&runtime, id, |canvas| canvas.view.has_pan_draft()));
        assert_eq!(read(&runtime, id, |canvas| canvas.view.pan().y), 100.0);
        runtime.pointer_moved(Vec2::new(870.0, start.y + 150.0));
        runtime.pointer_released();
        runtime.update(SIZE);
        assert_eq!(read(&runtime, id, |canvas| canvas.view.pan().y), 150.0);
        assert!(!read(&runtime, id, |canvas| canvas.view.has_pan_draft()));
        let committed = read(&runtime, id, |canvas| canvas.view.clone());
        runtime.pointer_moved(Vec2::new(900.0, 400.0));
        runtime.update(SIZE);
        assert_eq!(read(&runtime, id, |canvas| canvas.view.clone()), committed);
    }

    #[test]
    fn routed_escape_focus_loss_and_mismatched_release_preserve_previous_view() {
        let (mut runtime, id) = runtime();
        let area = read(&runtime, id, ImagePreviewCanvas::image_viewport);
        let start = area.min + Vec2::new(90.0, 90.0);
        let baseline = read(&runtime, id, |canvas| canvas.view.clone());
        for focus_loss in [false, true] {
            let mut down = pointer(start, true, false);
            down.pointer_pressed = true;
            runtime.scene_mut().update(SIZE, down);
            runtime
                .scene_mut()
                .update(SIZE, pointer(start + Vec2::splat(70.0), true, false));
            let mut wrong_release = pointer(start + Vec2::splat(80.0), true, false);
            wrong_release.secondary_pointer_released = true;
            runtime.scene_mut().update(SIZE, wrong_release);
            assert!(read(&runtime, id, |canvas| canvas.view.has_pan_draft()));
            let mut cancel = pointer(start + Vec2::splat(80.0), true, false);
            if focus_loss {
                cancel.window_focused = Some(false);
            } else {
                cancel.cancel = true;
            }
            runtime.scene_mut().update(SIZE, cancel);
            assert_eq!(read(&runtime, id, |canvas| canvas.view.clone()), baseline);
            runtime
                .scene_mut()
                .update(SIZE, pointer(start + Vec2::splat(90.0), false, true));
            assert_eq!(read(&runtime, id, |canvas| canvas.view.clone()), baseline);
        }
    }

    #[test]
    fn projection_refresh_preserves_navigation_and_loading_or_error_clears_old_pixels() {
        let mut canvas = ImagePreviewCanvas::new();
        canvas.layout(Vec2::ZERO, SIZE);
        let pixels = raster();
        canvas.set_image(pixels.clone(), (2048, 1024));
        canvas.reset_original_size();
        canvas.zoom_in();
        canvas.zoom_out();
        canvas.apply_intent(ImageViewIntent::Rotate(1));
        canvas.apply_intent(ImageViewIntent::Pan(Vec2::new(35.0, 20.0)));
        let navigated = canvas.view.clone();
        canvas.mark_clean();
        canvas.set_image(pixels.clone(), (2048, 1024));
        assert_eq!(canvas.view, navigated);
        assert!(!canvas.is_dirty());
        canvas.set_error("此 KTX2 变体尚不支持");
        assert!(canvas.image.is_none());
        assert!(canvas.error);
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        canvas.render(&mut paint);
        assert!(paint.into_mesh().paint_images.is_empty());
        canvas.set_image(pixels, (2048, 1024));
        assert_eq!(
            canvas.view, navigated,
            "reloading a retained tab preserves navigation"
        );
        canvas.set_loading();
        assert!(canvas.image.is_none());
        assert!(!canvas.error);
        assert_eq!(canvas.message, "正在读取图片…");
        assert_eq!(canvas.view, navigated);
    }

    #[test]
    fn svg_preview_keeps_vector_paint_and_reuses_geometry_until_display_density_changes() {
        let mut canvas = ImagePreviewCanvas::new();
        canvas.layout(Vec2::ZERO, SIZE);
        canvas.set_preview(
            crate::image_decode::decode_image_preview(
                br#"<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" fill="blue"/></svg>"#,
                "source.svg",
            )
            .unwrap(),
        );
        canvas.reset_original_size();
        let mut font = FontAtlas::default();
        let render = |canvas: &ImagePreviewCanvas, font: &mut FontAtlas| {
            let mut paint = Renderer::new(font, None);
            canvas.render(&mut paint);
            let mesh = paint.into_mesh();
            match mesh.paint_images.as_slice() {
                [PaintImage::Vector(geometry)] => geometry.clone(),
                _ => panic!("SVG viewport did not paint a vector"),
            }
        };
        let before = render(&canvas, &mut font);
        canvas.apply_intent(ImageViewIntent::Pan(Vec2::new(35.0, 20.0)));
        canvas.apply_intent(ImageViewIntent::Rotate(1));
        assert!(Arc::ptr_eq(&before, &render(&canvas, &mut font)));
        assert_eq!(canvas.vector_view.borrow().cache.stats().tessellations, 1);
        assert!(font.set_scale_factor(2.0));
        let after = render(&canvas, &mut font);
        assert!(!Arc::ptr_eq(&before, &after));
        assert_eq!(canvas.vector_view.borrow().cache.stats().tessellations, 2);
    }

    #[test]
    fn svg_preview_discloses_a_raster_fallback_for_unsupported_vector_features() {
        let mut canvas = ImagePreviewCanvas::new();
        canvas.layout(Vec2::ZERO, SIZE);
        canvas.set_preview(crate::image_decode::decode_image_preview(
            br#"<svg viewBox="0 0 16 16"><g opacity=".5"><rect width="16" height="16"/></g></svg>"#,
            "opacity.svg",
        ).unwrap());
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        canvas.render(&mut paint);
        assert!(matches!(
            paint.into_mesh().paint_images.as_slice(),
            [PaintImage::Raster { .. }]
        ));
        assert!(
            canvas
                .vector_view
                .borrow()
                .failed
                .as_ref()
                .unwrap()
                .1
                .contains("opacity")
        );
        canvas.set_loading();
        assert!(canvas.vector_view.borrow().failed.is_none());
    }

    #[test]
    fn rotated_large_image_keeps_source_aspect_clip_and_checker_work_bounded() {
        let mut canvas = ImagePreviewCanvas::new();
        canvas.layout(Vec2::new(40.0, 25.0), SIZE);
        canvas.set_image(raster(), (16000, 8000));
        canvas.reset_original_size();
        canvas.apply_intent(ImageViewIntent::Rotate(1));
        let viewport = canvas.image_viewport();
        let mut font = FontAtlas::default();
        let mut paint = Renderer::new(&mut font, None);
        let parent_clip = Rect::from_min_max(Vec2::ZERO, Vec2::splat(1000.0));
        paint.push_clip(parent_clip);
        canvas.render(&mut paint);
        assert_eq!(
            paint.clip_rect(),
            Some(parent_clip),
            "canvas must balance both clip scopes"
        );
        let mesh = paint.into_mesh();
        assert!(matches!(
            mesh.paint_images.as_slice(),
            [PaintImage::Raster {
                width: 4,
                height: 2,
                ..
            }]
        ));
        let vertices: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|vertex| vertex.mode == RASTER_IMAGE_MODE)
            .collect();
        assert_eq!(vertices.len(), 4);
        assert!(
            vertices
                .iter()
                .all(|vertex| vertex.clip_min == viewport.min && vertex.clip_max == viewport.max)
        );
        let source_width = (vertices[1].pos - vertices[0].pos).length();
        let source_height = (vertices[2].pos - vertices[1].pos).length();
        assert!((source_width / source_height - 2.0).abs() < 0.001);
        assert!((source_width - 16000.0).abs() < 0.1);
        assert!(
            mesh.vertices.len() < 50_000,
            "checker work scales with visible pixels, not source/zoom"
        );
    }
}
