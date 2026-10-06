//! Temporary independent receiver parameters; sources remain read only.
use super::*;
use cell_3d::render_recipe::ShadowCatcher;
impl RaytraceApp {
    pub(super) fn sync_catcher_controls(&mut self) {
        self.check_control(
            "catcher-enabled",
            self.settings.shadow_catcher.is_some(),
            true,
        );
        self.number_control(
            "catcher-ground",
            self.catcher_parameters.ground_height as f64,
            true,
        );
    }
    pub(super) fn change_catcher_bool(&mut self, name: &str, enabled: bool) -> bool {
        if name != "catcher-enabled" {
            return false;
        }
        if enabled && (self.loading.is_some() || self.next_source.is_some()) {
            self.status("请等待来源加载完成后启用阴影接收层");
            self.sync_catcher_controls();
            return true;
        }
        if enabled
            && (!self.stage.is_no_stage()
                || self
                    .applied_choices
                    .as_ref()
                    .is_some_and(|v| !v.stage.is_no_stage()))
        {
            self.status("请先选择无舞台，再启用独立阴影接收层");
            self.sync_catcher_controls();
            return true;
        }
        self.settings.shadow_catcher = enabled.then_some(self.catcher_parameters);
        if enabled {
            self.set_render_mode("trace");
            if self.settings.background_mode == 0 {
                self.settings.background_mode = 4;
            }
        }
        self.sync_view_controls();
        self.reset_job();
        true
    }
    pub(super) fn change_catcher_number(&mut self, name: &str, value: f64) -> bool {
        if name != "catcher-ground" {
            return false;
        }
        let next = ShadowCatcher {
            ground_height: value as f32,
        };
        if let Err(error) = next.validate() {
            self.status(error);
            self.sync_catcher_controls();
            return true;
        }
        self.catcher_parameters = next;
        if self.settings.shadow_catcher.is_some() {
            self.settings.shadow_catcher = Some(next);
            self.reset_job();
        }
        self.sync_catcher_controls();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::raster_controls::RenderMode;
    #[test]
    fn receiver_semantic_controls_preserve_valid_draft_and_explicit_capabilities() {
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
        let camera = app.camera;
        let action = |app: &RaytraceApp, name: &str, value: UiActionValue| {
            UiAction::new(
                app.ui.output().id(name).unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(value)
        };
        app.adjust(&action(&app, "catcher-ground", UiActionValue::Number(-2.)));
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(true)));
        assert_eq!(
            app.settings.shadow_catcher,
            Some(ShadowCatcher { ground_height: -2. })
        );
        app.adjust(&action(
            &app,
            "catcher-ground",
            UiActionValue::Number(f64::NAN),
        ));
        assert_eq!(app.catcher_parameters.ground_height, -2.);
        app.set_render_mode("split");
        assert_eq!(app.render_mode, RenderMode::Trace);
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(false)));
        assert!(app.settings.shadow_catcher.is_none());
        app.set_render_mode("raster");
        assert_eq!(app.render_mode, RenderMode::Raster);
        app.settings.background_mode = 0;
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(true)));
        assert_eq!(app.render_mode, RenderMode::Trace);
        assert_eq!(app.settings.background_mode, 4);
        assert_eq!(app.camera, camera);
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(false)));
        let (_sender, receiver) = mpsc::channel();
        app.loading = Some(Loading {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(true)));
        assert!(
            app.settings.shadow_catcher.is_none(),
            "pending load cannot enable receiver"
        );
        app.loading = None;
        app.applied_choices = Some(AppliedChoices {
            texture_edge: app.texture_edge,
            model: "materials".into(),
            environment: "none".into(),
            stage: StageOptions {
                stage: StageKind::Floor,
                ..Default::default()
            },
            selected_scene: None,
        });
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(true)));
        assert!(
            app.settings.shadow_catcher.is_none(),
            "desired None cannot override accepted Floor"
        );
        app.settings.shadow_catcher = Some(app.catcher_parameters);
        app.rollback_source_choices();
        assert!(
            app.settings.shadow_catcher.is_none(),
            "rollback preserves stage/receiver exclusion"
        );
        app.applied_choices = None;
        app.stage = StageOptions {
            stage_recipe: Some(StageRecipe::from_preset(
                cell_3d::render_recipe::StagePreset::RoundPedestal,
            )),
            ..Default::default()
        };
        assert_eq!(app.stage.stage, StageKind::None);
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(true)));
        assert!(
            app.settings.shadow_catcher.is_none(),
            "recipe parts override legacy no-stage kind"
        );
        app.stage.stage = StageKind::Floor;
        app.adjust(&action(&app, "catcher-enabled", UiActionValue::Bool(true)));
        assert!(app.settings.shadow_catcher.is_none());
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::*;
    use crate::app::raster_controls::RenderMode;
    #[test]
    #[ignore = "actual Native GPU controller capability and snapshot acceptance, no Window"]
    fn published_receiver_blocks_split_until_compatible_frame_and_replays_controller_capture() {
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
        app.selected_model = "materials".into();
        app.selected_environment = "none".into();
        let loaded = crate::loader::load(
            crate::loader::LoadRequest {
                texture_edge: 512,
                model: ModelSource::Materials,
                environment: EnvironmentSource::None,
                stage: app.stage.clone(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap();
        let (sender, receiver) = mpsc::channel();
        sender
            .send((app.generation, LoadEvent::Finished(Ok(loaded))))
            .unwrap();
        app.loading = Some(Loading {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.pump_load();
        let action = UiAction::new(
            app.ui.output().id("catcher-enabled").unwrap(),
            UiActionKind::ValueChanged,
        )
        .with_value(UiActionValue::Bool(true));
        app.adjust(&action);
        app.resolution = 32;
        app.target_spp = 2;
        app.settings.seed = 59;
        let capture = app.capture_render_snapshot().unwrap();
        let snapshot = capture
            .freeze(crate::cpu_budget::host_cpu_budget())
            .unwrap();
        assert_eq!(
            snapshot.parameters.trace.shadow_catcher,
            app.settings.shadow_catcher
        );
        let reopened = snapshot.load(std::path::Path::new("."), &|| false).unwrap();
        let domain = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            let profile = render::core::device_profile::for_adapter(
                &adapter,
                render::pathtrace::gpu_requirements(true),
            )
            .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: profile.limits,
                    ..Default::default()
                })
                .await
                .unwrap();
            render::core::device_resources::DeviceResources::new(
                instance,
                device,
                queue,
                Default::default(),
            )
        });
        let errors = domain
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let prepared = app.prepared.clone().unwrap();
        let mut job = RenderJob::new(domain.clone(), prepared, app.camera, 32, 32, 2).unwrap();
        job.settings = app.settings;
        let finish = |job: &mut RenderJob| {
            let deadline = Instant::now() + std::time::Duration::from_secs(20);
            while !job.is_complete() {
                assert!(Instant::now() < deadline);
                job.advance().unwrap();
                domain
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(std::time::Duration::from_secs(2)),
                    })
                    .unwrap();
            }
        };
        finish(&mut job);
        let image = job.image.clone().unwrap();
        let mut replay = RenderJob::new(
            domain.clone(),
            reopened.prepared.clone(),
            crate::snapshot::camera(&snapshot.parameters, reopened.prepared.origin()).unwrap(),
            32,
            32,
            2,
        )
        .unwrap();
        replay.settings =
            crate::snapshot::trace_settings_at(&snapshot.parameters, reopened.prepared.origin())
                .unwrap();
        finish(&mut replay);
        let second = replay.image.as_ref().unwrap();
        assert_eq!(image.pixels, second.pixels);
        assert_eq!(image.shadow_catcher, second.shadow_catcher);
        assert_eq!(image.albedo, second.albedo);
        assert_eq!(image.normals, second.normals);
        app.job = Some(job);
        app.paused = true;
        app.change_catcher_bool("catcher-enabled", false);
        assert!(app.settings.shadow_catcher.is_none());
        assert!(
            app.job
                .as_ref()
                .unwrap()
                .tracer
                .presented_view()
                .unwrap()
                .settings
                .shadow_catcher
                .is_some()
        );
        app.set_render_mode("split");
        assert_eq!(app.render_mode, RenderMode::Trace);
        app.paused = false;
        app.reset_job();
        finish(app.job.as_mut().unwrap());
        app.set_render_mode("split");
        assert_eq!(app.render_mode, RenderMode::Split);
        assert!(pollster::block_on(errors.pop()).is_none());
    }
}
