//! Same-camera Native comparison. Temporary view state only.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RenderMode {
    Trace,
    Raster,
    Split,
}
impl RaytraceApp {
    pub(super) fn set_render_mode(&mut self, key: &str) {
        let mode = match key {
            "trace" => RenderMode::Trace,
            "raster" => RenderMode::Raster,
            "split" => RenderMode::Split,
            _ => return,
        };
        if mode != RenderMode::Trace
            && (self.settings.shadow_catcher.is_some()
                || (mode == RenderMode::Split
                    && self
                        .job
                        .as_ref()
                        .and_then(|j| j.tracer.presented_view())
                        .is_some_and(|v| v.settings.shadow_catcher.is_some())))
        {
            self.status("独立阴影接收层仅支持光追预览；关闭后可切换对照");
            self.sync_render_mode();
            return;
        }
        if mode != RenderMode::Trace && self.raster_error.is_some() {
            self.render_mode = RenderMode::Trace;
            self.sync_render_mode();
            self.status(format!(
                "当前来源无法光栅预览：{}",
                self.raster_error.as_deref().unwrap()
            ));
            self.select("render-mode", None, "trace");
            return;
        }
        self.render_mode = mode;
        self.sync_render_mode();
    }
    pub(super) fn sync_render_mode(&mut self) {
        for (name, visible) in [
            ("raster-pane", self.render_mode != RenderMode::Trace),
            ("trace-pane", self.render_mode != RenderMode::Raster),
        ] {
            if let Some(id) = self.ui.output().id(name) {
                self.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Visibility>()
                            .expect("viewport visibility")
                            .set_visibility(if visible {
                                eui::WidgetVisibility::Visible
                            } else {
                                eui::WidgetVisibility::Collapsed
                            });
                    });
            }
        }
        self.select(
            "render-mode",
            None,
            match self.render_mode {
                RenderMode::Trace => "trace",
                RenderMode::Raster => "raster",
                RenderMode::Split => "split",
            },
        );
        self.set_text(
            "lab.render-state",
            match self.render_mode {
                RenderMode::Trace => "光追 · 完整帧发布；调整视角时保留上一完整图",
                RenderMode::Raster => {
                    "光栅 · 直接灯光＋IBL近似；自发光不照亮其它对象，矩形灯无面积阴影"
                }
                RenderMode::Split => "左：光栅近似 · 右：光追；比较使用已发布光追帧的同一镜头",
            },
        );
        self.pending_ui = true;
    }
    /// A published trace frame carries the source/material generation it sampled.
    /// Build its raster equivalent only while those exact inputs are still available.
    pub(super) fn sync_comparison_source(&mut self) {
        let Some(presented) = self
            .job
            .as_ref()
            .and_then(|job| job.tracer.presented_view())
        else {
            return;
        };
        if presented.host_view_tag != self.material_generation
            || self
                .comparison_source
                .as_ref()
                .is_some_and(|(tag, _)| *tag == presented.host_view_tag)
        {
            return;
        }
        let Some(base) = self.raster_preview.clone() else {
            return;
        };
        let source = if self.material_overrides.is_empty() {
            Ok(base)
        } else {
            base.with_material_factors(
                &self.material_overrides,
                crate::cpu_budget::host_cpu_budget(),
            )
        };
        match source {
            Ok(source) => self.comparison_source = Some((presented.host_view_tag, source)),
            Err(error) => self.set_text(
                "lab.render-state",
                format!("比较来源准备失败：{error}；保留旧画面"),
            ),
        }
    }
    fn preview_surface(
        &self,
        widget: WidgetId,
        scale: f32,
    ) -> Option<(cell_graphics::paint_image::ExternalImageId, (u32, u32))> {
        self.runtime()
            .scene()
            .with_widget(widget, |widget| {
                let size = widget.bounds().size();
                if !size.x.is_finite()
                    || !size.y.is_finite()
                    || size.x <= 0.
                    || size.y <= 0.
                    || !scale.is_finite()
                    || scale <= 0.
                {
                    return None;
                }
                let scale = scale.min(2048. / size.x.max(size.y).max(1.));
                Some((
                    widget
                        .as_any()
                        .downcast_ref::<ImageViewport>()
                        .unwrap()
                        .image_id(),
                    (
                        (size.x * scale).round().max(1.) as u32,
                        (size.y * scale).round().max(1.) as u32,
                    ),
                ))
            })
            .flatten()
    }
    fn preview_candidate(
        frame: &mut UiGpuFrame<'_>,
        image: cell_graphics::paint_image::ExternalImageId,
        size: (u32, u32),
        back: &mut Option<Arc<render::ui::external_image::ExternalImageTarget>>,
    ) -> Result<Arc<render::ui::external_image::ExternalImageTarget>, String> {
        if let Some(target) = back.as_ref().filter(|target| {
            target.size() == size
                && frame
                    .images
                    .get(image)
                    .is_none_or(|front| !Arc::ptr_eq(target, front))
        }) {
            return Ok(target.clone());
        }
        let target = frame
            .images
            .create_target_candidate(size.0, size.1, wgpu::TextureFormat::Rgba8UnormSrgb)
            .map_err(|e| e.to_string())?;
        *back = Some(target.clone());
        Ok(target)
    }
    fn resolve_trace_to(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        target: &Arc<render::ui::external_image::ExternalImageTarget>,
    ) -> Result<(), String> {
        target.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        self.job
            .as_mut()
            .ok_or("光追来源尚未就绪")?
            .tracer
            .encode_resolve_profile(
                frame.encoder,
                frame.pins,
                frame.resources,
                render::pathtrace::tracer::TraceResolveTarget {
                    view: target.view(),
                    format: target.format(),
                    size: target.size(),
                },
                self.exposure,
                self.display_profile,
            )
    }
    pub(super) fn encode_trace_candidate(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
    ) -> Result<(), String> {
        if self
            .job
            .as_ref()
            .is_none_or(|job| !job.tracer.has_presentation())
        {
            return Ok(());
        }
        let Some((image, size)) = self.preview_surface(self.viewport, frame.scale_factor) else {
            return Ok(());
        };
        let target = Self::preview_candidate(frame, image, size, &mut self.trace_back)?;
        self.resolve_trace_to(frame, &target)?;
        let old = frame.images.get(image).cloned();
        frame
            .images
            .register(image, target)
            .map_err(|e| e.to_string())?;
        self.trace_back = old;
        Ok(())
    }
    pub(super) fn encode_previews(&mut self, frame: &mut UiGpuFrame<'_>) {
        if self.render_mode == RenderMode::Trace {
            if let Err(error) = self.encode_trace_preview(frame) {
                self.set_text(
                    "lab.render-state",
                    format!("光追预览等待资源：{error}；保留上一完整图"),
                );
            }
            return;
        }
        if let Some(error) = &self.raster_error {
            self.set_text(
                "lab.render-state",
                format!("光栅不可用：{error}；光追仍可使用"),
            );
            return;
        }
        let Some(base) = self.raster_preview.clone() else {
            self.set_text("lab.render-state", "正在准备光栅来源…");
            return;
        };
        let Some(prepared) = &self.prepared else {
            return;
        };
        let split = self.render_mode == RenderMode::Split;
        let (pose, settings, source_size, comparison) = if split {
            let Some(presented) = self
                .job
                .as_ref()
                .and_then(|job| job.tracer.presented_view())
            else {
                self.set_text("lab.render-state", "等待第一张完整光追图；保留旧比较画面");
                return;
            };
            if presented.settings.shadow_catcher.is_some() {
                self.set_text(
                    "lab.render-state",
                    "已发布帧仍含阴影接收层；等待无接收层新帧后对照",
                );
                return;
            }
            let Some((_, source)) = self
                .comparison_source
                .as_ref()
                .filter(|(tag, _)| *tag == presented.host_view_tag)
            else {
                self.set_text(
                    "lab.render-state",
                    "等待对应的来源／材质快照；保留旧比较画面",
                );
                return;
            };
            (
                presented.camera,
                presented.settings,
                presented.size,
                Some(source.clone()),
            )
        } else {
            (
                self.camera,
                self.settings,
                self.camera.output_extent(self.resolution),
                None,
            )
        };
        let camera = match render::pathtrace::CameraSnapshot::new(
            pose,
            prepared.origin(),
            prepared.bounds(),
            source_size,
        ) {
            Ok(camera) => camera,
            Err(error) => {
                self.set_text("lab.render-state", error);
                return;
            }
        };
        if self.raster_host.is_none() {
            match crate::raster::RasterHost::new(frame) {
                Ok(Some(host)) => self.raster_host = Some(host),
                Ok(None) => {
                    self.set_text("lab.render-state", "光栅初始化等待共享帧额度");
                    return;
                }
                Err(error) => {
                    self.set_text("lab.render-state", format!("光栅初始化失败：{error}"));
                    return;
                }
            }
        }
        let Some((raster_id, size)) =
            self.preview_surface(self.raster_viewport, frame.scale_factor)
        else {
            return;
        };
        let trace_surface = if split {
            self.preview_surface(self.viewport, frame.scale_factor)
        } else {
            None
        };
        // Neither producer writes a currently registered front. Resize, streaming
        // deferral and a second producer's failure leave the previous pair intact.
        let result = (|| -> Result<bool, String> {
            let raster = Self::preview_candidate(frame, raster_id, size, &mut self.raster_back)?;
            let trace = trace_surface
                .map(|(id, size)| Self::preview_candidate(frame, id, size, &mut self.trace_back))
                .transpose()?;
            let host = self.raster_host.as_mut().unwrap();
            if let Some(source) = comparison {
                host.set_effective_source(source)?;
            } else {
                host.set_source(base, self.material_generation, &self.material_overrides)?;
            }
            if !host.encode(
                frame,
                &raster,
                camera,
                settings,
                self.exposure,
                self.display_profile,
            )? {
                return Ok(false);
            }
            let old_raster = frame.images.get(raster_id).cloned();
            if let (Some((trace_id, _)), Some(trace)) = (trace_surface, trace) {
                self.resolve_trace_to(frame, &trace)?;
                let old_trace = frame.images.get(trace_id).cloned();
                frame
                    .images
                    .register_pair((raster_id, raster), (trace_id, trace))
                    .map_err(|e| e.to_string())?;
                self.trace_back = old_trace;
            } else {
                frame
                    .images
                    .register(raster_id, raster)
                    .map_err(|e| e.to_string())?;
            }
            self.raster_back = old_raster;
            Ok(true)
        })();
        match result {
            Ok(true) => self.set_text(
                "lab.render-state",
                if split {
                    "左：光栅近似 · 右：光追；同一已发布来源／材质／镜头／灯组／环境"
                } else {
                    "光栅 · 直接灯光＋IBL近似；自发光不照亮其它对象，矩形灯无面积阴影"
                },
            ),
            Ok(false) => self.set_text(
                "lab.render-state",
                "光栅资源等待共享上传／帧额度；保留上一完整画面",
            ),
            Err(error) => self.set_text(
                "lab.render-state",
                format!("预览更新失败：{error}；保留上一完整画面"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> RaytraceApp {
        RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        )
    }
    fn visibility(app: &RaytraceApp, name: &str) -> eui::WidgetVisibility {
        app.runtime()
            .scene()
            .with_widget(app.ui.output().id(name).unwrap(), |w| w.visibility())
            .unwrap()
    }
    fn choose_mode(app: &mut RaytraceApp, mode: &str) {
        app.adjust(
            &UiAction::new(
                app.ui.output().id("render-mode").unwrap(),
                UiActionKind::SelectionChanged,
            )
            .with_value(UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(mode.into())),
            }),
        );
    }
    #[test]
    fn actual_viewport_layout_has_area_and_external_images_in_all_modes() {
        let mut app = app();
        for size in [Vec2::new(1280., 800.), Vec2::new(1500., 900.)] {
            for mode in ["trace", "raster", "split"] {
                choose_mode(&mut app, mode);
                let mesh = app.runtime_mut().render(size);
                let mut panes = vec![];
                for (name, id, visible) in [
                    ("trace-pane", app.viewport, mode != "raster"),
                    ("raster-pane", app.raster_viewport, mode != "trace"),
                ] {
                    if !visible {
                        continue;
                    }
                    let pane = app
                        .runtime()
                        .scene()
                        .with_widget(app.ui.output().id(name).unwrap(), |w| w.bounds())
                        .unwrap();
                    let child = app
                        .runtime()
                        .scene()
                        .with_widget(id, |w| w.bounds())
                        .unwrap();
                    assert_eq!(child, pane);
                    assert!(
                        child.width() > 100. && child.height() > 100.,
                        "{mode}: {child:?}"
                    );
                    let (image, pixels) = app.preview_surface(id, 1.).unwrap();
                    assert!(pixels.0 > 100 && pixels.1 > 100);
                    assert!(mesh.paint_images.iter().any(|p|
                        matches!(p, cell_graphics::paint_image::PaintImage::External(v) if *v == image)));
                    panes.push(pane);
                }
                if mode == "split" {
                    assert_eq!(panes[0].height(), panes[1].height());
                    assert!((panes[0].width() - panes[1].width()).abs() <= 1.);
                    assert!(panes[1].max.x <= panes[0].min.x);
                }
            }
        }
        let id = app.viewport;
        app.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                w.arrange_in_slot(math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO))
            });
        assert!(
            app.preview_surface(id, 1.).is_none(),
            "empty views must not allocate a fake 1px target"
        );
    }
    #[test]
    fn modes_change_only_view_visibility_and_preserve_shared_camera() {
        let mut app = app();
        let camera = app.camera;
        choose_mode(&mut app, "raster");
        assert_eq!(
            visibility(&app, "raster-pane"),
            eui::WidgetVisibility::Visible
        );
        assert_eq!(
            visibility(&app, "trace-pane"),
            eui::WidgetVisibility::Collapsed
        );
        choose_mode(&mut app, "split");
        assert_eq!(
            visibility(&app, "raster-pane"),
            eui::WidgetVisibility::Visible
        );
        assert_eq!(
            visibility(&app, "trace-pane"),
            eui::WidgetVisibility::Visible
        );
        assert_eq!(app.camera.position, camera.position);
        assert_eq!(app.camera.target, camera.target);
        choose_mode(&mut app, "trace");
        assert_eq!(
            visibility(&app, "raster-pane"),
            eui::WidgetVisibility::Collapsed
        );
        assert_eq!(
            visibility(&app, "trace-pane"),
            eui::WidgetVisibility::Visible
        );
        app.raster_error = Some("unsupported fixture".into());
        choose_mode(&mut app, "split");
        assert_eq!(app.render_mode, RenderMode::Trace);
        assert_eq!(
            visibility(&app, "raster-pane"),
            eui::WidgetVisibility::Collapsed
        );
    }
    #[test]
    fn unrelated_material_control_keeps_the_published_source_generation() {
        let mut app = app();
        let scene = crate::samples::cornell_box();
        let size = crate::cpu_scene::retained_scene_bytes(&scene).unwrap();
        let budget = crate::cpu_budget::CpuBudget::new(size);
        app.source = Some(budget.reserve(size).unwrap().own(scene, size).unwrap());
        app.material_generation = 17;
        app.adjust(
            &UiAction::new(
                app.ui.output().id("metallic").unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Number(0.4)),
        );
        assert!(app.material_overrides.is_empty());
        assert_eq!(app.material_generation, 17);
        let scene = crate::samples::material_spheres();
        let size = crate::cpu_scene::retained_scene_bytes(&scene).unwrap();
        let budget = crate::cpu_budget::CpuBudget::new(size);
        app.source = Some(budget.reserve(size).unwrap().own(scene, size).unwrap());
        app.adjust(
            &UiAction::new(
                app.ui.output().id("roughness").unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Number(0.7)),
        );
        assert!(!app.material_overrides.is_empty());
        assert_eq!(app.material_generation, 18);
    }
}
