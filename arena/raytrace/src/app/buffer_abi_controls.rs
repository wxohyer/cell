//! Device-local preview layout selection. No source reload or Project mutation.
use super::*;
use render::pathtrace::TraceAbi;

fn check_device_abi(abi: TraceAbi, storage_limit: Option<u32>) -> Result<(), String> {
    let limit = storage_limit.ok_or("GPU 设备尚未就绪，暂不能切换存储布局")?;
    let required = match abi {
        TraceAbi::Compact4 => 4,
        TraceAbi::Extended8 => 8,
    };
    if limit < required {
        return Err(format!(
            "{} 需要 {required} 个存储绑定；当前设备仅启用 {limit} 个，保留原布局",
            crate::snapshot::buffer_abi_key(abi)
        ));
    }
    Ok(())
}

fn abi_options(storage_limit: Option<u32>) -> Vec<eui::SelectOption> {
    vec![
        eui::SelectOption::new("compact4", "Compact4 · 默认"),
        eui::SelectOption::new("extended8", "Extended8 · 需要 8 个绑定")
            .with_disabled(check_device_abi(TraceAbi::Extended8, storage_limit).is_err()),
    ]
}

impl RaytraceApp {
    fn buffer_abi_storage_limit(&self) -> Option<u32> {
        self.domain.as_ref().map(|domain| {
            domain
                .device()
                .limits()
                .max_storage_buffers_per_shader_stage
        })
    }

    pub(super) fn sync_buffer_abi_controls(&mut self) {
        let limit = self.buffer_abi_storage_limit();
        let accepted = self
            .job
            .as_ref()
            .map(|job| job.tracer.actual_abi())
            .unwrap_or(self.applied_buffer_abi);
        self.select(
            "buffer-abi",
            Some(abi_options(limit)),
            crate::snapshot::buffer_abi_key(accepted),
        );
        let capability = match limit {
            Some(limit) if limit >= 8 => format!("设备已启用 {limit} 个存储绑定"),
            Some(limit) => format!("设备仅启用 {limit} 个存储绑定；Extended8 不可用"),
            None => "等待 GPU 设备；Extended8 暂不可用".into(),
        };
        let presentation = if self.buffer_abi_waiting_for_presentation {
            match self.displayed_buffer_abi {
                Some(previous) => format!(
                    "作业 {} · 等待新首帧；仍显示 {} 完整预览",
                    crate::snapshot::buffer_abi_key(accepted),
                    crate::snapshot::buffer_abi_key(previous)
                ),
                None => format!(
                    "作业 {} · 首帧准备中",
                    crate::snapshot::buffer_abi_key(accepted)
                ),
            }
        } else {
            format!("作业 {}", crate::snapshot::buffer_abi_key(accepted))
        };
        self.set_text(
            "lab.buffer-abi-state",
            format!("{presentation}；{capability}"),
        );
    }

    pub(super) fn select_buffer_abi(&mut self, key: &str) {
        let requested = match crate::snapshot::buffer_abi_from_key(key) {
            Ok(abi) => abi,
            Err(error) => {
                self.sync_buffer_abi_controls();
                self.status(error);
                return;
            }
        };
        if requested == self.applied_buffer_abi {
            self.sync_buffer_abi_controls();
            return;
        }
        if let Err(error) = self.replace_buffer_abi(requested) {
            // The selector is only a request. Failed admission/construction or
            // material configuration leaves the old job and accepted ABI intact.
            self.sync_buffer_abi_controls();
            self.set_text("lab.buffer-abi-state", &error);
            self.status(error);
        }
    }

    fn replace_buffer_abi(&mut self, requested: TraceAbi) -> Result<(), String> {
        if self.loading.is_some()
            || self.next_source.is_some()
            || self.pending_model.is_some()
            || self.material_controls_dirty
        {
            return Err("来源或参数尚未应用，请完成加载后切换存储布局".into());
        }
        check_device_abi(requested, self.buffer_abi_storage_limit())?;
        let domain = self.domain.as_ref().ok_or("GPU 设备尚未就绪")?;
        let prepared = self
            .prepared
            .as_ref()
            .ok_or("来源尚未准备，不能切换存储布局")?;
        let size = self.camera.output_extent(self.resolution);
        // Retain self.job until every fallible configuration step succeeds. Its
        // resource leases coexist with the candidate and remain charged normally.
        // Arc cloning shares the existing PreparedScene; no import/BVH work runs.
        let mut candidate = RenderJob::new_with_priority_and_abi(
            domain.clone(),
            prepared.clone(),
            self.camera,
            size.0,
            size.1,
            self.target_spp,
            render::core::gpu_work::GpuWorkPriority::Interactive,
            requested,
        )?;
        candidate.settings = self.settings;
        candidate.tracer.set_host_view_tag(self.material_generation);
        candidate.paused = self.paused;
        candidate.tile_pixels = self.frame_budget;
        candidate.set_waker(self.wake.clone());
        if !self.material_overrides.is_empty() {
            candidate
                .set_material_factors_tagged(&self.material_overrides, self.material_generation)?;
        }
        if candidate.tracer.actual_abi() != requested {
            return Err("GPU 作业未采用请求的存储布局；保留原作业".into());
        }
        self.retire_denoise();
        self.export_requested = None;
        self.generation += 1;
        self.last_navigation = None;
        self.fatal = false;
        self.job = Some(candidate);
        self.navigation_job_replaced();
        self.applied_buffer_abi = requested;
        self.buffer_abi_waiting_for_presentation = true;
        let now = Instant::now();
        self.sampling_clock.reset_at(now);
        self.sync_sampling_clock(now);
        self.set_text("lab.spp", format!("0 / {} SPP", self.target_spp));
        self.sync_buffer_abi_controls();
        self.status("存储布局已切换 · 采样重置，等待新完整预览");
        // raster_controls::encode_trace_candidate returns before registering an
        // external image until this candidate has a complete presentation. The
        // existing registered texture remains visible and independently leased.
        // This transaction covers constructor/configuration Results, not future
        // asynchronous GPU validation or device-loss outcomes.
        Ok(())
    }

    pub(super) fn trace_preview_image_id(
        &self,
    ) -> Option<cell_graphics::paint_image::ExternalImageId> {
        self.runtime()
            .scene()
            .with_widget(self.viewport, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .map(ImageViewport::image_id)
            })
            .flatten()
    }

    pub(super) fn accept_buffer_abi_presentation(&mut self) {
        let Some(abi) = self.job.as_ref().map(|job| job.tracer.actual_abi()) else {
            return;
        };
        if self.buffer_abi_waiting_for_presentation || self.displayed_buffer_abi != Some(abi) {
            self.buffer_abi_waiting_for_presentation = false;
            self.displayed_buffer_abi = Some(abi);
            self.sync_buffer_abi_controls();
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

    #[test]
    fn actual_device_capability_disables_extended_without_changing_default() {
        for limit in [None, Some(4), Some(7)] {
            let options = abi_options(limit);
            assert!(!options[0].is_disabled());
            assert!(options[1].is_disabled());
            assert!(check_device_abi(TraceAbi::Extended8, limit).is_err());
        }
        for limit in [Some(8), Some(16)] {
            assert!(!abi_options(limit)[1].is_disabled());
            assert!(check_device_abi(TraceAbi::Extended8, limit).is_ok());
        }
        assert!(check_device_abi(TraceAbi::Compact4, Some(4)).is_ok());
        assert!(check_device_abi(TraceAbi::Compact4, Some(3)).is_err());
        assert_eq!(app().applied_buffer_abi, TraceAbi::Compact4);
    }

    #[test]
    fn rejected_or_unchanged_semantic_selection_preserves_preview_state() {
        let mut app = app();
        let settings = app.settings;
        let clock = app.sampling_clock;
        let generation = app.generation;
        let revision = app.denoise_options_revision;
        app.paused = true;
        app.export_requested = Some((generation, 17));
        for key in ["extended8", "future-layout", "compact4"] {
            app.adjust(
                &UiAction::new(
                    app.ui.output().id("buffer-abi").unwrap(),
                    UiActionKind::SelectionChanged,
                )
                .with_value(UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text(key.into())),
                }),
            );
            assert_eq!(app.applied_buffer_abi, TraceAbi::Compact4);
            assert_eq!(app.settings, settings);
            assert_eq!(app.sampling_clock, clock);
            assert_eq!(app.generation, generation);
            assert_eq!(app.denoise_options_revision, revision);
            assert_eq!(app.export_requested, Some((generation, 17)));
            assert!(app.paused);
            assert!(app.job.is_none());
        }
        app.runtime()
            .scene()
            .with_widget(app.ui.output().id("buffer-abi").unwrap(), |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .value(),
                    Some("compact4")
                );
            });
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::*;
    use render::core::{device_resources::DeviceResources, resource_budget::DeviceBudgetLimits};
    use std::time::Duration;

    fn domain(slots: u32, max_consumers: usize) -> Arc<DeviceResources> {
        pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    apply_limit_buckets: false,
                    ..Default::default()
                })
                .await
                .unwrap();
            let mut profile = render::core::device_profile::for_adapter(
                &adapter,
                render::core::device_profile::GpuRequirements {
                    required_compute_storage_buffers: slots,
                    preferred_compute_storage_buffers: slots,
                },
            )
            .unwrap();
            profile.limits.max_storage_buffers_per_shader_stage = slots;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: profile.limits,
                    ..Default::default()
                })
                .await
                .unwrap();
            DeviceResources::new(
                instance,
                device,
                queue,
                DeviceBudgetLimits {
                    max_consumers,
                    ..Default::default()
                },
            )
        })
    }

    fn loaded_app(domain: Arc<DeviceResources>) -> RaytraceApp {
        let loaded = crate::loader::load(
            LoadRequest {
                texture_edge: 512,
                model: ModelSource::Materials,
                environment: EnvironmentSource::Original,
                stage: StageOptions::default(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap();
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        );
        app.resolution = 16;
        app.target_spp = 1;
        app.camera = loaded.prepared.default_camera();
        app.stage = StageOptions::default();
        app.selected_model = "materials".into();
        app.loaded_model = "materials".into();
        app.applied_choices = Some(AppliedChoices {
            texture_edge: 512,
            model: "materials".into(),
            environment: "original".into(),
            stage: app.stage.clone(),
            selected_scene: None,
        });
        app.prepared = Some(loaded.prepared.clone());
        app.domain = Some(domain.clone());
        app.job = Some(
            RenderJob::new(domain, loaded.prepared, app.camera, 16, 16, app.target_spp).unwrap(),
        );
        complete(&mut app);
        app
    }

    fn complete(app: &mut RaytraceApp) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !app.job.as_ref().unwrap().is_complete() {
            assert!(Instant::now() < deadline, "Native ABI preview timed out");
            app.pump();
            app.domain
                .as_ref()
                .unwrap()
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(2)),
                })
                .unwrap();
        }
    }

    #[test]
    #[ignore = "actual Native device and controller ABI transaction; no Window"]
    fn native_abi_reuses_prepared_and_rolls_back_material_failure_then_freezes_actual_abi() {
        let domain = domain(8, 256);
        let scope = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut app = loaded_app(domain.clone());
        let prepared = app.prepared.as_ref().unwrap().clone();
        let image = app.job.as_ref().unwrap().image.as_ref().unwrap().clone();
        let epoch = app.job.as_ref().unwrap().tracer.epoch();
        let clock = app.sampling_clock;
        let generation = app.generation;
        // Model an already registered Compact4 viewport; the later notification
        // is deliberately separate from tracer publication, as in encode_gpu_frame.
        app.displayed_buffer_abi = Some(TraceAbi::Compact4);
        app.material_overrides = vec![(usize::MAX, 0.4, 0.5)];
        assert!(app.replace_buffer_abi(TraceAbi::Extended8).is_err());
        assert_eq!(app.applied_buffer_abi, TraceAbi::Compact4);
        assert_eq!(app.job.as_ref().unwrap().tracer.epoch(), epoch);
        assert!(Arc::ptr_eq(
            app.job.as_ref().unwrap().image.as_ref().unwrap(),
            &image
        ));
        assert!(Arc::ptr_eq(app.prepared.as_ref().unwrap(), &prepared));
        assert_eq!(app.sampling_clock, clock);
        assert_eq!(app.generation, generation);
        app.material_overrides.clear();
        app.replace_buffer_abi(TraceAbi::Extended8).unwrap();
        assert!(Arc::ptr_eq(app.prepared.as_ref().unwrap(), &prepared));
        assert!(Arc::ptr_eq(&app.job.as_ref().unwrap().domain, &domain));
        assert_eq!(app.applied_buffer_abi, TraceAbi::Extended8);
        assert_eq!(
            app.job.as_ref().unwrap().tracer.actual_abi(),
            TraceAbi::Extended8
        );
        assert_eq!(app.job.as_ref().unwrap().completed_spp(), 0);
        assert!(app.buffer_abi_waiting_for_presentation);
        assert_eq!(app.displayed_buffer_abi, Some(TraceAbi::Compact4));
        let (capture, captured_abi) = app.capture_render_snapshot_with_abi().unwrap();
        complete(&mut app);
        assert!(
            app.buffer_abi_waiting_for_presentation,
            "tracer completion must not label an unregistered viewport"
        );
        app.accept_buffer_abi_presentation();
        assert_eq!(app.displayed_buffer_abi, Some(TraceAbi::Extended8));
        app.replace_buffer_abi(TraceAbi::Compact4).unwrap();
        let frozen = capture
            .freeze_with_abi(crate::cpu_budget::host_cpu_budget(), captured_abi)
            .unwrap();
        assert_eq!(frozen.buffer_abi().unwrap(), TraceAbi::Extended8);
        assert_eq!(app.applied_buffer_abi, TraceAbi::Compact4);
        assert!(pollster::block_on(scope.pop()).is_none());
    }

    #[test]
    #[ignore = "actual exact-four/eight devices and resource admission rollback; no Window"]
    fn native_abi_rejects_device_four_and_keeps_old_job_when_shared_budget_is_full() {
        for (slots, max_consumers) in [(4, 256), (8, 1)] {
            let domain = domain(slots, max_consumers);
            let mut app = loaded_app(domain.clone());
            let image = app.job.as_ref().unwrap().image.as_ref().unwrap().clone();
            let stats = domain.budget().stats();
            let generation = app.generation;
            let clock = app.sampling_clock;
            app.select_buffer_abi("extended8");
            assert_eq!(app.applied_buffer_abi, TraceAbi::Compact4);
            assert_eq!(
                app.job.as_ref().unwrap().tracer.actual_abi(),
                TraceAbi::Compact4
            );
            assert!(Arc::ptr_eq(
                app.job.as_ref().unwrap().image.as_ref().unwrap(),
                &image
            ));
            assert_eq!(app.generation, generation);
            assert_eq!(app.sampling_clock, clock);
            assert_eq!(domain.budget().stats(), stats);
            assert_eq!(
                abi_options(app.buffer_abi_storage_limit())[1].is_disabled(),
                slots < 8
            );
            app.runtime().scene().with_widget(
                app.ui.output().id("buffer-abi").unwrap(),
                |widget| {
                    assert_eq!(
                        widget
                            .as_any()
                            .downcast_ref::<eui::Select>()
                            .unwrap()
                            .value(),
                        Some("compact4")
                    )
                },
            );
        }
    }
}
