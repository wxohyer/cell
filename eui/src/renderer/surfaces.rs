use super::*;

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
            paint_resource_revision: 0,
            inside_surface: false,
            painting_embedded_scene: false,
            surface_depth: 0,
            surface_replacements: None,
            transformed_paint_depth: 0,
            paint_scale: 1.0,
            transform_slot_depth: 0,
            scroll_cull_queried: std::cell::Cell::new(false),
            scroll_transform_bindings: Vec::new(),
        }
    }

    /// Physical pixels per local paint unit, including any active canvas transform.
    pub fn paint_device_scale(&self) -> f32 {
        self.font.scale_factor() * self.paint_scale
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

    pub(crate) fn set_paint_resource_revision(&mut self, revision: u64) {
        self.paint_resource_revision = revision;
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
        self.icons.map(|i| i.stamp)
    }

    /// 只读查询预备图标；缺失或超预算图标采用几何后备图形。
    pub fn draw_icon(&mut self, icon: &crate::IconRef, rect: Rect, tint: Color32) {
        let binding = self.icons.and_then(|icons| icons.lookup(icon, rect));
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

    pub(super) fn surface_boundary(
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
        let previous_embedding = std::mem::replace(&mut self.painting_embedded_scene, true);
        self.render_widget(root);
        self.painting_embedded_scene = previous_embedding;
        self.imported_surfaces = previous;
    }

    pub(super) fn render_surface(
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
        let resource_revision = self.paint_resource_revision;
        let surfaces = &mut *self.surfaces.as_mut().expect("surface capture").0;
        if !surfaces.can_capture(registration, bounds, viewport, dpr) {
            widget.render(self);
            return;
        }
        let can_sample = self.builder.can_add_prepared_image();
        if registration.embedded_geometry_current
            && can_sample
            && let Some((image, rect)) = surfaces.reuse_ready(
                registration,
                placement,
                None,
                font,
                images,
                resource_revision,
            )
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
                resource_revision,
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
        let parent_replacements = self.surface_replacements.replace(SurfaceReplacements {
            origin: start,
            samples: Vec::new(),
        });
        let saved_live_depth = self
            .imported_surfaces
            .is_some()
            .then(|| self.builder.take_live_region_depth());
        self.surface_depth += 1;
        widget.render(self);
        self.surface_depth -= 1;
        if let Some(depth) = saved_live_depth {
            self.builder.restore_live_region_depth(depth);
        }
        let replacements = self
            .surface_replacements
            .take()
            .expect("active surface paint");
        self.surface_replacements = parent_replacements;
        let direct = self.builder.split_since_with_effects_surfaces_and_beams(
            start.vertex_start,
            start.index_start,
            start.glyph_start,
            start.filter_layer_start,
            start.backdrop_request_start,
            start.surface_start,
            start.border_beam_start,
        );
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
                resource_revision,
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

    pub(super) fn draw_surface_quad(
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

    /// 嵌入场景由源 Scene 自行清脏，宿主绘制不属于它的更新周期。
    #[cfg(feature = "retainer")]
    pub(crate) fn is_painting_embedded_scene(&self) -> bool {
        self.painting_embedded_scene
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

    /// 将一段动态交互画布（如蓝图画布、UI 编辑器画布）的绘制标记为 live 区域，
    /// 使整窗离屏保留层（RetainedUiLayer）可以持续复用外围 UI 根缓存，仅实时绘制该画布。
    pub fn render_live_region(&mut self, paint: impl FnOnce(&mut Self)) {
        self.builder.begin_live_region();
        paint(self);
        self.builder.end_live_region();
    }

    /// 记录当前网格游标，调用方随后可通过 end_capture 提取新增部分。
    pub fn begin_capture(&self) -> RenderCapture {
        RenderCapture {
            vertex_start: self.builder.vertex_count(),
            index_start: self.builder.index_count(),
            glyph_start: self.builder.glyph_count(),
            filter_layer_start: self.builder.filter_layer_count(),
            backdrop_request_start: self.builder.backdrop_request_count(),
            surface_start: self.builder.surface_count(),
            border_beam_start: self.builder.border_beam_count(),
        }
    }

    /// 从本构建器移出捕获起点后的几何，并按当前图集版本完成采样坐标。
    pub fn end_capture(&mut self, capture: RenderCapture) -> UiMesh {
        let mesh = self.builder.split_since_with_effects_surfaces_and_beams(
            capture.vertex_start,
            capture.index_start,
            capture.glyph_start,
            capture.filter_layer_start,
            capture.backdrop_request_start,
            capture.surface_start,
            capture.border_beam_start,
        );
        if self.font_error().is_some() {
            return self.rejected_capture();
        }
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
        capture.painting_embedded_scene = self.painting_embedded_scene;
        capture.portal_owners.clone_from(&self.portal_owners);
        capture.forced_portal_root = self.forced_portal_root;
        paint(&mut capture);
        capture.into_mesh()
    }

    // Even an empty failed capture depends on this epoch. Otherwise a retained
    // layer could mistake missing text for a successful text-free drawing.
    pub(super) fn rejected_capture(&self) -> UiMesh {
        UiMesh {
            font_mapping: Some(self.font.texture_version().mapping()),
            ..Default::default()
        }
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
        self.builder.translate_effects_since(
            capture.filter_layer_start,
            capture.backdrop_request_start,
            delta,
        );
        self.builder.translate_surfaces_and_beams_since(
            capture.surface_start,
            capture.border_beam_start,
            delta,
            Some(destination_clip),
        );
        self.transform_replacements(replacements, delta, 1.0, destination_clip);
        self.clip_stack.pop();
    }

    /// 在源坐标中绘制保留几何并平移到 `viewport`，同时对仍使用 `viewport` 裁剪框的顶点与字形
    /// 应用抗锯齿圆角裁剪。`radius <= 0.0` 时等价于 `render_translated_clipped`。
    pub fn render_translated_clipped_rounded(
        &mut self,
        viewport: Rect,
        radius: f32,
        delta: Vec2,
        paint: impl FnOnce(&mut Self),
    ) {
        let capture = self.begin_capture();
        self.render_translated_clipped(viewport, delta, paint);
        if radius.is_finite() && radius > 0.0 {
            let destination_clip = self
                .current_clip()
                .map(|current| intersect_rect(current, viewport))
                .unwrap_or(viewport);
            self.builder.apply_rounded_clip_since(
                capture.vertex_start,
                capture.glyph_start,
                destination_clip,
                radius,
            );
        }
    }

    /// 滚动容器专用绘制入口：保持 `clip_stack` 为精确的逆平移源裁剪框（不扰动虚拟化/阴影裁剪测试），
    /// 并在本次捕获范围内全部图元均共享同一固定裁剪框、无离屏滤镜/替换/嵌套槽位时，自动分配
    /// `UiTransformSlot` 供后续纯滚动零重编快路径原地更新 GPU 偏移。
    /// 若内容在绘制过程中查询了裁剪可见性（如虚拟化列表），仅在调用方显式声明了 `cull_margin`
    /// 时使用该安全边距，否则保守禁用槽位以避免滚动露白。
    pub(crate) fn render_scroll_clipped_rounded(
        &mut self,
        owner: WidgetId,
        viewport: Rect,
        radius: f32,
        delta: Vec2,
        overscan: Vec2,
        cull_margin: Vec2,
        paint: impl FnOnce(&mut Self),
    ) {
        let eligible = self.transform_slot_depth == 0
            && self.transformed_paint_depth == 0
            && !self.inside_surface
            && self.widget_capture.is_none()
            && self.surface_depth == 0
            && (overscan.x > 0.0 || overscan.y > 0.0);
        if !eligible {
            self.render_translated_clipped_rounded(viewport, radius, delta, paint);
            return;
        }
        let destination_clip = self
            .current_clip()
            .map(|current| intersect_rect(current, viewport))
            .unwrap_or(viewport);
        if destination_clip.width() <= 0.0 || destination_clip.height() <= 0.0 {
            self.render_translated_clipped_rounded(viewport, radius, delta, paint);
            return;
        }
        let source_clip =
            Rect::from_min_max(destination_clip.min - delta, destination_clip.max - delta);
        self.clip_stack.push(source_clip);
        let capture = self.begin_capture();
        let replacements = self.replacement_count();
        let prev_cull_queried = self.scroll_cull_queried.replace(false);
        self.transform_slot_depth += 1;
        paint(self);
        self.transform_slot_depth -= 1;
        let cull_queried = self.scroll_cull_queried.replace(prev_cull_queried);
        self.builder.translate_since(
            capture.vertex_start,
            capture.glyph_start,
            delta,
            Some(destination_clip),
        );
        self.builder.translate_effects_since(
            capture.filter_layer_start,
            capture.backdrop_request_start,
            delta,
        );
        self.builder.translate_surfaces_and_beams_since(
            capture.surface_start,
            capture.border_beam_start,
            delta,
            Some(destination_clip),
        );
        self.transform_replacements(replacements, delta, 1.0, destination_clip);
        self.clip_stack.pop();
        if radius.is_finite() && radius > 0.0 {
            self.builder.apply_rounded_clip_since(
                capture.vertex_start,
                capture.glyph_start,
                destination_clip,
                radius,
            );
        }
        let effective_overscan = if cull_queried {
            Vec2::new(overscan.x.min(cull_margin.x), overscan.y.min(cull_margin.y))
        } else {
            overscan
        };
        let has_overscan = effective_overscan.x > 0.0 || effective_overscan.y > 0.0;
        let emitted_any = self.builder.vertex_count() > capture.vertex_start
            || self.builder.glyph_count() > capture.glyph_start
            || self.builder.surface_count() > capture.surface_start;
        let can_slot = has_overscan
            && emitted_any
            && self.builder.filter_layer_count() == capture.filter_layer_start
            && self.builder.backdrop_request_count() == capture.backdrop_request_start
            && self.builder.border_beam_count() == capture.border_beam_start
            && self.replacement_count() == replacements
            && !self.builder.range_has_transform_ids(
                capture.vertex_start,
                capture.glyph_start,
                capture.surface_start,
            )
            && self.builder.range_clips_match(
                capture.vertex_start,
                capture.glyph_start,
                capture.surface_start,
                destination_clip,
                1.0e-2,
            );
        if can_slot {
            let slot_id = self
                .builder
                .alloc_transform_slot(cell_graphics::UiTransformSlot::IDENTITY);
            self.builder.tag_transform_range(
                slot_id,
                capture.vertex_start,
                capture.glyph_start,
                capture.surface_start,
            );
            self.scroll_transform_bindings
                .push(ScrollTransformBinding {
                    owner,
                    slot_id,
                    kind: ScrollTransformBindingKind::Content {
                        baked_delta: delta,
                        overscan: effective_overscan,
                        viewport,
                    },
                });
        }
    }

    /// 滚动条滑块专用槽位绘制入口：仅当所属容器已成功绑定内容 `UiTransformSlot` 时
    /// 为滑块几何分配独立槽位，防止内容回退重建而滑块单独走 GPU 平移导致脱节。
    pub(crate) fn render_scrollbar_thumb_slot(
        &mut self,
        owner: WidgetId,
        axis: crate::layout::panel::ScrollAxis,
        snapshot: crate::layout::panel::ScrollbarThumbSnapshot,
        paint: impl FnOnce(&mut Self),
    ) {
        let has_content_binding = self.scroll_transform_bindings.iter().any(|binding| {
            binding.owner == owner
                && matches!(binding.kind, ScrollTransformBindingKind::Content { .. })
        });
        let eligible = has_content_binding
            && self.transform_slot_depth == 0
            && self.transformed_paint_depth == 0
            && !self.inside_surface
            && self.widget_capture.is_none()
            && self.surface_depth == 0;
        if !eligible {
            paint(self);
            return;
        }
        let capture = self.begin_capture();
        let replacements = self.replacement_count();
        paint(self);
        let emitted_any = self.builder.vertex_count() > capture.vertex_start
            || self.builder.glyph_count() > capture.glyph_start
            || self.builder.surface_count() > capture.surface_start;
        let can_slot = emitted_any
            && self.builder.filter_layer_count() == capture.filter_layer_start
            && self.builder.backdrop_request_count() == capture.backdrop_request_start
            && self.builder.border_beam_count() == capture.border_beam_start
            && self.replacement_count() == replacements
            && !self.builder.range_has_transform_ids(
                capture.vertex_start,
                capture.glyph_start,
                capture.surface_start,
            );
        if can_slot {
            let slot_id = self
                .builder
                .alloc_transform_slot(cell_graphics::UiTransformSlot::IDENTITY);
            self.builder.tag_transform_range(
                slot_id,
                capture.vertex_start,
                capture.glyph_start,
                capture.surface_start,
            );
            self.scroll_transform_bindings
                .push(ScrollTransformBinding {
                    owner,
                    slot_id,
                    kind: ScrollTransformBindingKind::ScrollbarThumb { axis, baked: snapshot },
                });
        }
    }

    /// 以作用域方式压入抗锯齿圆角裁剪，保证退出时自动弹出且不遗留状态。
    pub fn render_clipped_rounded(
        &mut self,
        rect: Rect,
        radius: f32,
        paint: impl FnOnce(&mut Self),
    ) {
        let destination_clip = self
            .current_clip()
            .map(|current| intersect_rect(current, rect))
            .unwrap_or(rect);
        let capture = self.begin_capture();
        self.push_clip(rect);
        paint(self);
        self.pop_clip();
        if radius.is_finite() && radius > 0.0 {
            self.builder.apply_rounded_clip_since(
                capture.vertex_start,
                capture.glyph_start,
                destination_clip,
                radius,
            );
        }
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
        self.builder.scale_xy_translate_effects_since(
            capture.filter_layer_start,
            capture.backdrop_request_start,
            delta,
            Vec2::splat(scale),
        );
        self.builder.scale_xy_translate_surfaces_and_beams_since(
            capture.surface_start,
            capture.border_beam_start,
            delta,
            Vec2::splat(scale),
            Some(destination_clip),
        );
        self.transform_replacements(replacements, delta, scale, destination_clip);
        Ok(())
    }

    pub(super) fn replacement_count(&self) -> usize {
        self.surface_replacements
            .as_ref()
            .map_or(0, |pending| pending.samples.len())
    }

    /// 以 `pivot` 为锚点按非等比缩放 `scale`（如 Android EdgeEffect 越界拉伸）绘制区域，
    /// 并裁剪到 `viewport` 与当前祖先裁剪的交集。
    /// 当 `scale == Vec2::ONE` 时零开销直接调用 `paint`。
    pub fn render_stretched_clipped(
        &mut self,
        viewport: Rect,
        pivot: Vec2,
        scale: Vec2,
        paint: impl FnOnce(&mut Self),
    ) -> Result<(), crate::layout::LayoutError> {
        let invalid = |reason| crate::layout::LayoutError::new("paint.transform", reason);
        if !scale.x.is_finite()
            || !scale.y.is_finite()
            || scale.x <= 0.0
            || scale.y <= 0.0
            || !finite_paint_point(pivot)
            || !finite_paint_point(viewport.min)
            || !finite_paint_point(viewport.max)
            || viewport.min.x > viewport.max.x
            || viewport.min.y > viewport.max.y
        {
            return Err(invalid(
                "requires positive finite stretch scale, finite pivot, and ordered viewport",
            ));
        }
        if (scale.x - 1.0).abs() <= 1e-6 && (scale.y - 1.0).abs() <= 1e-6 {
            paint(self);
            return Ok(());
        }
        let delta = Vec2::new(pivot.x * (1.0 - scale.x), pivot.y * (1.0 - scale.y));
        let destination_clip = self
            .current_clip()
            .map(|current| intersect_rect(current, viewport))
            .unwrap_or(viewport);
        let source_clip = Rect::from_min_max(
            Vec2::new(
                (destination_clip.min.x - delta.x) / scale.x,
                (destination_clip.min.y - delta.y) / scale.y,
            ),
            Vec2::new(
                (destination_clip.max.x - delta.x) / scale.x,
                (destination_clip.max.y - delta.y) / scale.y,
            ),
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
        let previous_scale = self.paint_scale;
        self.paint_scale *= (scale.x * scale.y).sqrt();
        self.transformed_paint_depth += 1;
        paint(self);
        self.transformed_paint_depth -= 1;
        self.paint_scale = previous_scale;
        self.clip_stack.truncate(clip_depth);
        if let Err(reason) = self.builder.scale_xy_translate_since(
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
        self.builder.scale_xy_translate_effects_since(
            capture.filter_layer_start,
            capture.backdrop_request_start,
            delta,
            scale,
        );
        self.builder.scale_xy_translate_surfaces_and_beams_since(
            capture.surface_start,
            capture.border_beam_start,
            delta,
            scale,
            Some(destination_clip),
        );
        self.transform_replacements_xy(replacements, delta, scale, destination_clip);
        Ok(())
    }

    pub(super) fn transform_replacements(
        &mut self,
        start: usize,
        delta: Vec2,
        scale: f32,
        clip: Rect,
    ) {
        self.transform_replacements_xy(start, delta, Vec2::splat(scale), clip);
    }

    pub(super) fn transform_replacements_xy(
        &mut self,
        start: usize,
        delta: Vec2,
        scale: Vec2,
        clip: Rect,
    ) {
        let Some(pending) = &mut self.surface_replacements else {
            return;
        };
        let transform = |rect: Rect| {
            Rect::from_min_max(
                Vec2::new(
                    rect.min.x * scale.x + delta.x,
                    rect.min.y * scale.y + delta.y,
                ),
                Vec2::new(
                    rect.max.x * scale.x + delta.x,
                    rect.max.y * scale.y + delta.y,
                ),
            )
        };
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
        for layer in &mut translated.filter_layers {
            *layer = layer.translate(delta);
        }
        for request in &mut translated.backdrop_requests {
            *request = request.translate(delta);
        }
        for entry in &mut translated.surfaces {
            entry.instance.translate(delta.x, delta.y);
            let translated_c = match entry.clip_rect {
                Some([min_x, min_y, max_x, max_y]) => {
                    translated_clip(Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))?
                }
                None => destination,
            };
            entry.clip_rect = Some([
                translated_c.min.x,
                translated_c.min.y,
                translated_c.max.x,
                translated_c.max.y,
            ]);
        }
        for beam in &mut translated.border_beams {
            beam.translate(delta.x, delta.y);
            let has_clip = beam.clip_rect[2] >= beam.clip_rect[0]
                && beam.clip_rect[3] >= beam.clip_rect[1];
            let translated_c = if has_clip {
                translated_clip(
                    Vec2::new(beam.clip_rect[0], beam.clip_rect[1]),
                    Vec2::new(beam.clip_rect[2], beam.clip_rect[3]),
                )?
            } else {
                destination
            };
            beam.clip_rect = [
                translated_c.min.x,
                translated_c.min.y,
                translated_c.max.x,
                translated_c.max.y,
            ];
        }
        rebase_mesh(&mut translated, font, images)?;
        sampling::into_build_coordinates(&mut translated, font);
        self.builder.append_mesh(&translated);
        Ok(())
    }

    /// 提交一个单 Pass Instanced `Surface` 实例，自动继承当前裁剪栈。
    pub fn draw_surface(&mut self, instance: cell_graphics::SurfaceInstance) {
        let clip_rect = self
            .current_clip()
            .map(|r| [r.min.x, r.min.y, r.max.x, r.max.y]);
        self.builder.push_surface_instance(instance, clip_rect);
    }

    /// 提交一个稀疏 Class-C `BorderBeam` 流光边框叠加实例，自动继承当前裁剪栈。
    #[allow(clippy::too_many_arguments)]
    pub fn draw_border_beam(
        &mut self,
        rect: Rect,
        radii: CornerRadii,
        color_from: Color32,
        color_to: Color32,
        width_px: f32,
        speed_rps: f32,
        tail_ratio: f32,
    ) {
        self.draw_border_beam_with_squircle(
            rect, radii, 0.0, color_from, color_to, width_px, speed_rps, tail_ratio,
        );
    }

    /// 提交一个稀疏 Class-C `BorderBeam` 流光边框叠加实例，支持 Squircle 超椭圆圆角精确贴合。
    #[allow(clippy::too_many_arguments)]
    pub fn draw_border_beam_with_squircle(
        &mut self,
        rect: Rect,
        radii: CornerRadii,
        squircle: f32,
        color_from: Color32,
        color_to: Color32,
        width_px: f32,
        speed_rps: f32,
        tail_ratio: f32,
    ) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let clip_rect = self
            .current_clip()
            .map(|r| [r.min.x, r.min.y, r.max.x, r.max.y])
            .unwrap_or([0.0, 0.0, -1.0, -1.0]);
        let pack_rgba = |c: Color32| -> u32 {
            u32::from(c.r())
                | (u32::from(c.g()) << 8)
                | (u32::from(c.b()) << 16)
                | (u32::from(c.a()) << 24)
        };
        let cx = (rect.min.x + rect.max.x) * 0.5;
        let cy = (rect.min.y + rect.max.y) * 0.5;
        let hw = rect.width() * 0.5;
        let hh = rect.height() * 0.5;
        let squircle_bits = squircle.clamp(0.0, 1.0).to_bits();
        self.builder
            .push_border_beam(cell_graphics::BorderBeamInstance {
                rect: [cx, cy, hw, hh],
                radii: [
                    radii.top_left,
                    radii.top_right,
                    radii.bottom_right,
                    radii.bottom_left,
                ],
                params: [
                    width_px.max(0.5),
                    speed_rps,
                    tail_ratio.clamp(0.05, 0.95),
                    0.0,
                ],
                clip_rect,
                colors: [pack_rgba(color_from), pack_rgba(color_to), squircle_bits, 0],
            });
    }

    /// 查询图片信息，供控件获取 UV 与尺寸。
    pub fn image_info(&self, handle: ImageHandle) -> Option<ImageInfo> {
        self.images.and_then(|atlas| atlas.image_info(handle))
    }
}
