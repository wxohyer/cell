use super::*;

impl<'a> Renderer<'a> {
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
        self.draw_text_layout_with_y_snap(layout, color, true)
    }

    /// 对已经按墨迹居中的单行标签可保留纵向位置，避免逐字吸附破坏基线和中心。
    pub(crate) fn draw_text_layout_with_y_snap(
        &mut self,
        layout: &TextLayout,
        color: Color32,
        snap_y: bool,
    ) -> Result<(), StaleMeshError> {
        let (clip_min, clip_max) = clip_bounds(self.current_clip());
        let snap_scale = if (self.paint_scale - 1.0).abs() <= 1e-4 {
            let s = self.font.scale_factor();
            if s.is_finite() && s > 0.0 {
                Some((s, 1.0 / s))
            } else {
                None
            }
        } else {
            None
        };
        let builder = &mut self.builder;
        self.font
            .with_layout_pixel_uvs(layout, |view| {
                view.for_each(|glyph, uv_min, uv_max| {
                    let (min, max) = if let Some((scale, inv_scale)) = snap_scale {
                        let size = glyph.rect.max - glyph.rect.min;
                        let snapped = Vec2::new(
                            (glyph.rect.min.x * scale).round() * inv_scale,
                            if snap_y {
                                (glyph.rect.min.y * scale).round() * inv_scale
                            } else {
                                glyph.rect.min.y
                            },
                        );
                        (snapped, snapped + size)
                    } else {
                        (glyph.rect.min, glyph.rect.max)
                    };
                    builder.add_glyph(GlyphQuad {
                        min,
                        max,
                        uv_min,
                        uv_max,
                        color,
                        clip_min,
                        clip_max,
                        clip_radius: 0.0,
                    });
                });
            })
            .map_err(StaleMeshError::from)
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

    /// 选择不超过设备像素预算的二次幂采样档位。调用方仍按原比例绘制几何。
    pub fn zoom_text_lod(&self, base_size: f32, desired_lod: f32) -> f32 {
        let limit = self.font.zoom_raster_limit() / (base_size * self.font.scale_factor());
        desired_lod.min(limit.log2().floor().exp2())
    }

    /// 获取本轮字体准备错误，不消费宿主的错误锁存。
    pub fn font_error(&self) -> Option<crate::FontLoadError> {
        self.font.last_error()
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
                clip_radius: 0.0,
            });
        }
    }

    /// 返回当前字体上下文的逻辑测量戳，供控件复用 `MeasuredText`。
    pub(crate) fn measurement_stamp(&self) -> crate::font::MeasurementStamp {
        self.font.measurement_stamp()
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
        let snap_scale = if (self.paint_scale - 1.0).abs() <= 1e-4 {
            let s = self.font.scale_factor();
            if s.is_finite() && s > 0.0 {
                Some((s, 1.0 / s))
            } else {
                None
            }
        } else {
            None
        };
        let snapped_origin = if let Some((scale, inv_scale)) = snap_scale {
            Vec2::new(
                (origin.x * scale).round() * inv_scale,
                (origin.y * scale).round() * inv_scale,
            )
        } else {
            origin
        };
        let quads = self
            .font
            .measured_pixel_quads(measured, snapped_origin)
            .map_err(|error| {
                self.font.record_error(error);
                StaleMeshError::FontAtlas
            })?;
        let (clip_min, clip_max) = clip_bounds(self.current_clip());
        for (rect, uv_min, uv_max) in quads {
            let (min, max) = if let Some((scale, inv_scale)) = snap_scale {
                let size = rect.max - rect.min;
                let snapped = Vec2::new(
                    (rect.min.x * scale).round() * inv_scale,
                    (rect.min.y * scale).round() * inv_scale,
                );
                (snapped, snapped + size)
            } else {
                (rect.min, rect.max)
            };
            self.builder.add_glyph(GlyphQuad {
                min,
                max,
                uv_min,
                uv_max,
                color,
                clip_min,
                clip_max,
                clip_radius: 0.0,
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
            return self.rejected_capture();
        }
        sampling::finalize_mesh(
            self.builder.finish(),
            self.font.texture_version(),
            self.images.map(UiTextureAtlas::texture_version),
        )
    }

    /// A whole-scene export may consume same-encoder child targets even while
    /// the window needs their direct fallback. Both streams share one traversal.
    #[allow(dead_code)]
    pub(crate) fn into_surface_meshes(self) -> (UiMesh, Option<UiMesh>) {
        let (base, export, _) = self.into_surface_meshes_and_transforms();
        (base, export)
    }

    pub(crate) fn into_surface_meshes_and_transforms(
        self,
    ) -> (UiMesh, Option<UiMesh>, Vec<ScrollTransformBinding>) {
        if self.font.last_error().is_some() {
            return (UiMesh::default(), None, Vec::new());
        }
        let font = self.font.texture_version();
        let images = self.images.map(UiTextureAtlas::texture_version);
        let bindings = self.scroll_transform_bindings;
        let direct = self.builder.finish();
        let export = self
            .surface_replacements
            .filter(|replacements| !replacements.samples.is_empty())
            .map(|replacements| sampling::finalize_mesh(replacements.apply(&direct), font, images));
        (sampling::finalize_mesh(direct, font, images), export, bindings)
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
        if self.transform_slot_depth > 0 {
            self.scroll_cull_queried.set(true);
        }
        self.current_clip().is_none_or(|clip| {
            rect.max.x >= clip.min.x
                && rect.min.x <= clip.max.x
                && rect.max.y >= clip.min.y
                && rect.min.y <= clip.max.y
        })
    }

    pub(super) fn current_clip(&self) -> Option<Rect> {
        self.clip_stack.last().copied()
    }

    /// 返回当前绘制阶段在源坐标中的有效裁剪。
    /// 虚拟化控件据此计算可见项范围，无需另建通道读取滚动容器内部状态。
    pub fn clip_rect(&self) -> Option<Rect> {
        if self.transform_slot_depth > 0 {
            self.scroll_cull_queried.set(true);
        }
        self.current_clip()
    }
}
