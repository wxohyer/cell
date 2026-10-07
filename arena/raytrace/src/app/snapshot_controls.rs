//! Export a requested full render from one accepted source and parameter state.
//! File selection/hash/encoding stay on the worker. No Project writes.
use super::*;
use crate::snapshot::{CameraSelection, SnapshotCapture, SnapshotEnvironment, SnapshotModel};
impl RaytraceApp {
    pub(super) fn capture_render_snapshot(
        &self,
    ) -> Result<crate::cpu_budget::CpuOwned<SnapshotCapture>, String> {
        if self.loading.is_some()
            || self.next_source.is_some()
            || self.pending_model.is_some()
            || self.material_controls_dirty
        {
            return Err("来源或参数尚未应用，请完成加载后导出配方".into());
        }
        let pose = self.pose_export_qualification()?;
        let prepared = self.prepared.as_ref().ok_or("来源尚未准备，不能导出配方")?;
        if let Some(job) = &self.job
            && pose.is_none()
        {
            job.tracer.qualify_static_recipe_base(prepared)?;
        }
        let applied = self.applied_choices.as_ref().ok_or("来源状态尚未确认")?;
        let capture = SnapshotCapture::new(crate::cpu_budget::host_cpu_budget(), || {
            let model =
                if let (Some(frozen), Some(views)) = (&self.frozen_model, &self.source_views) {
                    SnapshotModel::Glb {
                        locator: frozen
                            .path
                            .to_str()
                            .ok_or("模型路径不能用UTF-8快照表示")?
                            .to_owned(),
                        receipt: frozen.receipt,
                        selected_scene: views.selected_scene,
                        import_snapshot_sha256: views.import_snapshot_digest.hex(),
                    }
                } else {
                    match self.loaded_model.as_str() {
                        "cornell" => SnapshotModel::Cornell,
                        "materials" => SnapshotModel::Materials,
                        _ => return Err("当前来源缺少可回放的冻结来源凭据".into()),
                    }
                };
            let environment = if let Some(receipt) = self.environment_receipt {
                SnapshotEnvironment::File {
                    locator: self
                        .custom_environment
                        .as_ref()
                        .ok_or("环境路径与凭据不完整")?
                        .to_str()
                        .ok_or("环境路径不能用UTF-8快照表示")?
                        .to_owned(),
                    receipt,
                }
            } else {
                match applied.environment.as_str() {
                    "original" => SnapshotEnvironment::Original,
                    "none" => SnapshotEnvironment::None,
                    _ => return Err("环境来源缺少冻结内容凭据".into()),
                }
            };
            let camera_selection = match self.selected_camera.as_str() {
                "fit" => CameraSelection::Fit,
                "custom" => CameraSelection::Custom,
                key => {
                    let camera = self
                        .source_views
                        .as_ref()
                        .and_then(|views| views.cameras.iter().find(|c| c.key == key))
                        .ok_or("源相机不属于当前冻结来源")?;
                    CameraSelection::Source {
                        node: camera.source_node,
                        key: camera.key.clone(),
                    }
                }
            };
            let parameters = crate::snapshot::parameters(
                self.camera,
                prepared.origin(),
                self.settings,
                self.camera.output_extent(self.resolution),
                self.target_spp,
                self.frame_budget,
                self.exposure,
                self.display_profile,
                if !self.denoise_enabled {
                    cell_3d::render_recipe::RecipeDenoise::Off
                } else if self.denoise_prefilter {
                    cell_3d::render_recipe::RecipeDenoise::OidnPrefiltered
                } else {
                    cell_3d::render_recipe::RecipeDenoise::Oidn
                },
                &self.stage,
                &self.material_overrides,
            )?;
            Ok((
                model,
                environment,
                camera_selection,
                parameters,
                prepared.clone(),
            ))
        })?;
        match pose {
            Some(pose) => SnapshotCapture::with_instance_pose(capture, pose),
            None => Ok(capture),
        }
    }
    pub(super) fn capture_render_snapshot_with_abi(
        &self,
    ) -> Result<
        (
            crate::cpu_budget::CpuOwned<SnapshotCapture>,
            render::pathtrace::TraceAbi,
        ),
        String,
    > {
        let abi = self
            .job
            .as_ref()
            .ok_or("GPU 作业尚未建立，不能导出布局资格")?
            .tracer
            .actual_abi();
        Ok((self.capture_render_snapshot()?, abi))
    }
    pub(super) fn export_render_snapshot(&mut self) {
        if self.export_result.is_some() || self.export_requested.is_some() {
            self.status("正在导出，请稍后再导出配方");
            return;
        }
        // Freeze the active job's actual ABI on the UI thread. A later control
        // change must not relabel the already captured recipe in this worker.
        let (capture, abi) = match self.capture_render_snapshot_with_abi() {
            Ok(capture) => capture,
            Err(error) => {
                self.status(error);
                return;
            }
        };
        let (send, receive) = mpsc::channel();
        self.export_result = Some(receive);
        let wake = self.wake.clone();
        self.status("已冻结配方 · 选择新文件保存");
        std::thread::spawn(move || {
            let result = (|| {
                let snapshot =
                    capture.freeze_with_abi(crate::cpu_budget::host_cpu_budget(), abi)?;
                let path = rfd::FileDialog::new()
                    .add_filter("Render job snapshot", &["json"])
                    .set_file_name("render-recipe.json")
                    .save_file()
                    .ok_or("已取消配方导出")?;
                crate::snapshot::write_snapshot_new(
                    &path,
                    &snapshot,
                    crate::cpu_budget::host_cpu_budget(),
                )?;
                Ok(path.display().to_string())
            })();
            let _ = send.send(result);
            if let Some(wake) = wake {
                wake();
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recipe_export_button_uses_the_existing_semantic_command_entry() {
        let app = RaytraceApp::with_catalog(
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
        assert_eq!(
            app.ui
                .command_for(app.ui.output().id("export-recipe").unwrap()),
            Some("export-recipe")
        );
        assert!(app.capture_render_snapshot().is_err());
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::*;
    fn render_job(mut job: RenderJob) -> Arc<TraceImage> {
        let deadline = Instant::now() + std::time::Duration::from_secs(20);
        while !job.is_complete() {
            assert!(Instant::now() < deadline, "snapshot comparison timed out");
            job.advance().unwrap();
            job.domain
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(2)),
                })
                .unwrap();
        }
        job.image.clone().unwrap()
    }
    #[test]
    #[ignore = "actual Native Metal comparison through controller capture, no Window"]
    fn accepted_controller_capture_matches_reopened_custom_recipe_gpu() {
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
        let mut stage = cell_3d::render_recipe::StageRecipe::from_preset(
            cell_3d::render_recipe::StagePreset::RoundPedestal,
        );
        stage.preset = None;
        stage.offset = [0.125, 0.25, -0.125];
        stage.parts[0].size[0] = 1.6;
        let mut studio = cell_3d::render_recipe::StudioRecipe::from_preset(
            cell_3d::render_recipe::StudioPreset::Product,
        );
        studio.preset = None;
        studio.intensity = 0.85;
        studio.include_source_lights = true;
        app.stage = crate::stage::StageOptions {
            stage_recipe: Some(stage),
            studio_recipe: Some(studio),
            ..Default::default()
        };
        let loaded = crate::loader::load(
            crate::loader::LoadRequest {
                texture_edge: 512,
                model: crate::loader::ModelSource::Materials,
                environment: crate::loader::EnvironmentSource::None,
                stage: app.stage.clone(),
                selected_scene: None,
                source_views: None,
                frozen_model: None,
                canonical: None,
            },
            &|| false,
        )
        .unwrap();
        assert!(
            loaded
                .prepared
                .diagnostics()
                .iter()
                .any(|note| note.contains("自定义展示") && note.contains("自定义灯组"))
        );
        let (send, receiver) = mpsc::channel();
        send.send((app.generation, LoadEvent::Finished(Ok(loaded))))
            .unwrap();
        app.loading = Some(Loading {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        });
        app.pump_load();
        assert!(app.loading.is_none());
        app.adjust(
            &UiAction::new(
                app.ui.output().id("roughness").unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Number(0.62)),
        );
        app.selected_camera = "custom".into();
        app.camera.projection = crate::input::TraceProjection::Orthographic { half_height: 2.5 };
        app.camera.aspect_ratio = Some(2.);
        app.camera.near = 0.1;
        app.camera.far = Some(100.);
        app.resolution = 64;
        app.target_spp = 4;
        app.settings.seed = 43;
        app.settings.environment_rotation = 0.8;
        app.exposure = 0.5;
        app.display_profile = RecipeDisplayProfile::LinearClamp;
        let display_profile = app.display_profile;
        let prepared = app.prepared.clone().unwrap();
        let pose = app.camera;
        let settings = app.settings;
        let patches = app.material_overrides.clone();
        let size = pose.output_extent(app.resolution);
        let budget = crate::cpu_budget::host_cpu_budget();
        let capture = app.capture_render_snapshot().unwrap();
        // A subsequent requested view cannot mutate the asynchronous capture.
        app.settings.seed = 44;
        app.camera.position[0] += 0.5;
        app.display_profile = RecipeDisplayProfile::NarkowiczFit;
        let snapshot = capture.freeze(budget).unwrap();
        assert_eq!(snapshot.parameters.trace.seed, 43);
        assert_eq!(
            snapshot.parameters.output.display_profile,
            RecipeDisplayProfile::LinearClamp
        );
        let directory = std::env::temp_dir().join(format!(
            "cell-controller-recipe-gpu-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("recipe.json");
        crate::snapshot::write_snapshot_new(&path, &snapshot, budget).unwrap();
        let reopened = crate::snapshot::read_snapshot(&path, budget, &|| false).unwrap();
        assert_eq!(
            reopened.parameters.output.display_profile,
            RecipeDisplayProfile::LinearClamp
        );
        let reloaded = reopened.load(&directory, &|| false).unwrap();
        let domain = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("controller replay GPU: {:?}", adapter.get_info());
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
        let mut gui = RenderJob::new(domain.clone(), prepared, pose, size.0, size.1, 4).unwrap();
        gui.settings = settings;
        gui.set_material_factors(&patches).unwrap();
        let image = render_job(gui);
        let mut replay = RenderJob::new(
            domain.clone(),
            reloaded.prepared.clone(),
            crate::snapshot::camera(&reopened.parameters, reloaded.prepared.origin()).unwrap(),
            reopened.parameters.output.size[0],
            reopened.parameters.output.size[1],
            reopened.parameters.output.samples_per_pixel,
        )
        .unwrap();
        replay.settings = crate::snapshot::trace_settings(&reopened.parameters);
        let patches: Vec<_> = reopened
            .parameters
            .material_overrides
            .iter()
            .map(|p| (p.index as usize, p.metallic, p.roughness))
            .collect();
        replay.set_material_factors(&patches).unwrap();
        let second = render_job(replay);
        assert_eq!(image.invalid_samples, 0);
        assert_eq!(second.invalid_samples, 0);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&image.pixels),
            bytemuck::cast_slice::<_, u8>(&second.pixels)
        );
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(image.albedo.as_deref().unwrap()),
            bytemuck::cast_slice::<_, u8>(second.albedo.as_deref().unwrap())
        );
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(image.normals.as_deref().unwrap()),
            bytemuck::cast_slice::<_, u8>(second.normals.as_deref().unwrap())
        );
        assert_eq!(
            &*crate::cpu_image::tone_mapped_profile(&image, 0.5, display_profile).unwrap(),
            &*crate::cpu_image::tone_mapped_profile(
                &second,
                reopened.parameters.output.exposure_ev,
                reopened.parameters.output.display_profile,
            )
            .unwrap()
        );
        assert!(pollster::block_on(errors.pop()).is_none());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
