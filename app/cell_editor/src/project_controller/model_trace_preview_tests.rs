use super::super::tests::drain_scene_tasks;
use super::*;

fn wait_input(
    controller: &mut ProjectController,
    asset: AssetId,
    parameters: &RenderRecipeParameters,
    generation: u64,
    environment: Option<&Arc<ModelEnvironment>>,
) -> Arc<TraceRecipePreviewData> {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        controller.request_model_trace_preview(
            asset,
            parameters,
            &ModelTracePose::default(),
            generation,
            environment,
        );
        controller.poll_async();
        if let Some(data) = controller.model_trace_preview_data(asset) {
            return data;
        }
        assert!(
            controller.model_trace_preview_error(asset).is_none(),
            "{:?}",
            controller.model_trace_preview_error(asset)
        );
        assert!(
            Instant::now() < deadline,
            "model input failed to settle: task={} enabled={} attempted={} wanted={} retry={:?} model_error={:?} model_flight={} controller_revision={:?} admitted={} global_pending={} author_reads={}",
            controller.model_traces.tasks.is_pending(),
            controller.model_traces.enabled,
            controller.model_traces.attempted.is_some(),
            controller.model_traces.wanted.is_some(),
            controller.model_traces.retry,
            controller.model_preview_error(asset),
            controller.model_previews.read_in_flight(),
            controller.document_revision,
            controller.model_trace_admitted(),
            controller.has_pending_operation(),
            controller.author_read_requested()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn model_trace_host_authority_input_cancel_disable_and_close() {
    let (_dir, mut controller, model) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "ModelTraceHost",
    );
    controller.set_model_preview_ray_tracing_enabled(false);
    assert_eq!(controller.model_trace_enabled().unwrap(), Some(false));
    let mut parameters = ProjectRecipeSettings::default().parameters();
    parameters.stage = RecipeStage::None;
    parameters.lighting = RecipeLighting::Source;
    parameters.output.size = [16, 16];
    parameters.output.samples_per_pixel = 1;
    parameters.output.batch_pixels = 4096;
    assert!(!controller.request_model_trace_preview(
        model,
        &parameters,
        &ModelTracePose::default(),
        1,
        None,
    ));
    assert!(controller.model_trace_preview_data(model).is_none());
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let cursor = controller
        .session
        .as_ref()
        .unwrap()
        .author_cursor()
        .unwrap();
    let revision = controller.model_trace_scope().unwrap().revision;
    assert!(
        !controller
            .session
            .as_ref()
            .unwrap()
            .manifest()
            .raytracing_enabled
    );
    controller.set_model_preview_ray_tracing_enabled(true);
    let data = wait_input(&mut controller, model, &parameters, 2, None);
    assert_eq!(data.key().version.asset, model);
    assert_eq!(data.key().model.asset, model);
    assert_eq!(data.key().candidate_generation, 2);
    controller.external_command_pending = true;
    assert_eq!(controller.model_trace_enabled().unwrap(), Some(true));
    assert!(controller.model_trace_preview_data(model).is_none());
    controller.external_command_pending = false;
    parameters.camera.position[0] += 0.25;
    controller.request_model_trace_preview(model, &parameters, &ModelTracePose::default(), 3, None);
    assert!(controller.model_traces.tasks.is_pending());
    controller.clear_model_trace_preview(model);
    let deadline = Instant::now() + Duration::from_secs(30);
    while controller.model_traces.tasks.is_pending() {
        controller.poll_async();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(controller.model_trace_preview_data(model).is_none());
    wait_input(&mut controller, model, &parameters, 4, None);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .author_cursor()
            .unwrap(),
        cursor
    );
    parameters.camera.position[0] += 0.25;
    assert!(controller.request_model_trace_preview(
        model,
        &parameters,
        &ModelTracePose::default(),
        5,
        None,
    ));
    controller.set_model_preview_ray_tracing_enabled(false);
    assert!(controller.model_trace_preview_data(model).is_none());
    assert!(controller.model_traces.control.is_cancelled());
    assert_eq!(controller.model_trace_enabled().unwrap(), Some(false));
    assert!(!controller.request_model_trace_preview(
        model,
        &parameters,
        &ModelTracePose::default(),
        6,
        None,
    ));
    controller.set_model_preview_ray_tracing_enabled(true);
    let data = wait_input(&mut controller, model, &parameters, 7, None);
    assert_eq!(data.key().candidate_generation, 7);
    let scope = controller.model_trace_scope().unwrap();
    assert_eq!(scope.revision, revision);
    assert_eq!(scope.cursor, cursor);
    assert_eq!(scope.session.history_state().unwrap(), history);
    assert!(!scope.session.manifest().raytracing_enabled);
    let initial = controller.close_project();
    drain_scene_tasks(&mut controller, initial);
    assert!(controller.model_trace_preview_data(model).is_none());
    assert_eq!(controller.model_trace_enabled().unwrap(), Some(true));
}

#[test]
#[ignore = "requires CELL_MODEL_HIERARCHY_PROJECT_PATH pointing to the imported petrol.glb fixture"]
fn model_trace_host_loads_authorized_lighting_in_read_only_project() {
    let preferences = tempfile::tempdir().unwrap();
    let path =
        std::path::PathBuf::from(std::env::var_os("CELL_MODEL_HIERARCHY_PROJECT_PATH").unwrap());
    let mut controller = ProjectController::new();
    controller.set_product_user_state_provider_for_test(preferences.path().to_owned());
    let initial = controller.open_project_path_with_access(
        &path,
        "Petrol trace QA",
        ProjectAccessMode::ReadOnly,
    );
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert!(!controller.has_project_write_access());
    let session = controller.session.as_ref().unwrap().clone();
    let before = session.author_cursor().unwrap();
    let project = controller.current_project_id().unwrap();
    let index_deadline = Instant::now() + Duration::from_secs(10);
    let asset = loop {
        if let Some((asset, _, _)) = controller
            .document_catalog()
            .unwrap()
            .into_iter()
            .find(|(_, _, kind)| *kind == EditorKind::Model)
        {
            break asset;
        }
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        assert!(Instant::now() < index_deadline, "petrol 模型目录没有就绪");
        std::thread::sleep(Duration::from_millis(1));
    };
    let initial = controller.open_document(project, asset);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert_eq!(controller.model_trace_enabled().unwrap(), Some(false));
    controller.set_model_preview_ray_tracing_enabled(true);
    let mut params = pose_parameters();
    params.output.size = [128, 96];
    params.lighting = RecipeLighting::Lights {
        recipe: StudioRecipe::from_preset(StudioPreset::Softbox),
    };
    let input = wait_input(&mut controller, asset, &params, 1, None);
    assert_eq!(input.key().version.asset, asset);
    assert_eq!(input.configured().scene().lights.len(), 3);
    drop(input);
    params.lighting = RecipeLighting::None;
    let pixels = vec![[4., 2., 0.5], [0.2, 0.7, 3.]];
    let panorama = ModelEnvironment::prepare(2, 1, pixels.clone(), &|| false).unwrap();
    let input = wait_input(&mut controller, asset, &params, 2, Some(&panorama));
    assert!(input.configured().scene().lights.is_empty());
    assert_eq!(input.configured().scene().environment.pixels, pixels);
    assert_eq!(
        input.key().environment,
        RecipePreviewEnvironmentKey::ModelViewport(panorama.prepared().digest())
    );
    assert_eq!(session.author_cursor().unwrap(), before);
    controller.clear_model_trace_preview(asset);
    assert!(controller.model_trace_preview_data(asset).is_none());
}

fn imported_animation_controller(
    bytes: Vec<u8>,
    name: &str,
) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller) = super::super::tests::controller_fixture(name);
    controller.set_user_state_root_for_test(dir.path().join("qa-user-state"));
    // Publish the fixture through the explicit Save below, without a concurrent background publish.
    #[cfg(feature = "memory-authoring-test")]
    controller.hold_background_publication_for_test(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let initial = controller.scene_import_glb(bytes, format!("{name}.glb"));
        assert!(initial.error_code.is_none(), "{initial:?}");
        // The real Engine source has texture decode/import work; keep the same
        // completion gates while allowing a bounded 120 s instead of the tiny-fixture 10 s.
        let import_deadline = Instant::now() + Duration::from_secs(120);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.author_read_requested()
            || controller.background_read_in_flight()
            || controller.scene.load_plan.is_some()
        {
            if let Some(outcome) = controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
            }
            assert!(
                Instant::now() < import_deadline,
                "actual model import did not settle"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let save = controller.save_project();
        assert!(save.error_code.is_none(), "{save:?}");
        let save_deadline = Instant::now() + Duration::from_secs(120);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.author_read_requested()
            || controller.background_read_in_flight()
        {
            if let Some(outcome) = controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
            }
            assert!(
                Instant::now() < save_deadline,
                "import baseline publication did not settle"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let directory_deadline = Instant::now() + Duration::from_secs(10);
        let asset = loop {
            if let Some((asset, _, _)) = controller
                .document_catalog()
                .unwrap()
                .into_iter()
                .find(|(_, _, kind)| *kind == EditorKind::Model)
            {
                break asset;
            }
            if let Some(outcome) = controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
            }
            assert!(
                Instant::now() < directory_deadline,
                "model document directory did not settle"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        let initial = controller.open_document(controller.current_project_id().unwrap(), asset);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        controller.set_model_preview_ray_tracing_enabled(true);
        asset
    }));
    match result {
        Ok(asset) => (dir, controller, asset),
        Err(failure) => {
            let kept = dir.keep();
            eprintln!("failed model fixture preserved: {}", kept.display());
            std::panic::resume_unwind(failure)
        }
    }
}
fn animation_model(controller: &mut ProjectController, asset: AssetId) -> Arc<ModelPreviewData> {
    controller.retry_model_preview(asset);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        controller.poll_async();
        if let Some(data) = controller.model_preview_data(asset) {
            return data;
        }
        assert!(
            controller.model_preview_error(asset).is_none(),
            "{:?}",
            controller.model_preview_error(asset)
        );
        assert!(Instant::now() < deadline, "animation model reader stalled");
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn wait_pose(
    controller: &mut ProjectController,
    asset: AssetId,
    parameters: &RenderRecipeParameters,
    pose: ModelTracePose,
    generation: u64,
) -> Arc<TraceRecipePreviewData> {
    try_wait_pose(controller, asset, parameters, pose, generation)
        .unwrap_or_else(|error| panic!("{error}"))
}
fn try_wait_pose(
    controller: &mut ProjectController,
    asset: AssetId,
    parameters: &RenderRecipeParameters,
    pose: ModelTracePose,
    generation: u64,
) -> Result<Arc<TraceRecipePreviewData>, String> {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        controller.request_model_trace_preview(asset, parameters, &pose, generation, None);
        controller.poll_async();
        if let Some(data) = controller.model_trace_preview_data(asset) {
            return Ok(data);
        }
        if let Some(error) = controller.model_trace_preview_error(asset) {
            return Err(error.to_string());
        }
        assert!(
            Instant::now() < deadline,
            "pose input stalled: task={} attempted={} data={} model_flight={} model_error={:?} setting={:?} retry={:?} cancelled={} root_pending={}",
            controller.model_traces.tasks.is_pending(),
            controller.model_traces.attempted.is_some(),
            controller.model_traces.data.is_some(),
            controller.model_previews.read_in_flight(),
            controller.model_preview_error(asset),
            controller.model_traces.enabled,
            controller.model_traces.retry,
            controller.model_traces.control.is_cancelled(),
            controller.has_pending_operation()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn pose_parameters() -> RenderRecipeParameters {
    let mut p = ProjectRecipeSettings::default().parameters();
    p.stage = RecipeStage::None;
    p.lighting = RecipeLighting::Source;
    p.output.size = [16, 16];
    p.output.samples_per_pixel = 1;
    p.output.batch_pixels = 4096;
    p
}

#[test]
fn model_trace_stage_appends_canonical_geometry_and_keeps_the_rest_anchor() {
    use cell_3d::{projection::project_static_model_from_asset, render_recipe::*};
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "ModelTraceStage",
    );
    let preview = animation_model(&mut controller, asset);
    let ModelPreviewData::Mesh {
        snapshot,
        animations,
    } = preview.as_ref()
    else {
        panic!("mesh required");
    };
    let bounds = project_static_model_from_asset(
        snapshot.root,
        &snapshot.models[&snapshot.root],
        Default::default(),
        &|| false,
    )
    .unwrap()
    .bounds
    .unwrap();
    let clip = animations.first().expect("authorized model animation");
    let session = controller.session.as_ref().unwrap().clone();
    let before = session.author_cursor().unwrap();
    let mut p = pose_parameters();
    p.camera.origin = [7., -3., 12.];
    let cases = [
        (
            StageRecipe::from_preset(StagePreset::RoundPedestal),
            [0.6, 0.1, 0.2],
            0.,
        ),
        (
            StageRecipe::from_preset(StagePreset::RoundPedestal),
            [0.2, 0.3, 0.7],
            0.5,
        ),
        (StageRecipe::flat_floor(), [0.4, 0.6, 0.2], 0.5),
        (
            StageRecipe::from_preset(StagePreset::Cyclorama),
            [0.1, 0.8, 0.3],
            0.5,
        ),
    ];
    let mut old = None;
    for (index, (mut recipe, [r, g, b], fraction)) in cases.into_iter().enumerate() {
        recipe.parts[0].color = [r, g, b];
        let pose = ModelTracePose {
            clip: Some(clip.version),
            time: fraction * clip.clip.clip.duration,
            ..Default::default()
        };
        p.stage = RecipeStage::Parts {
            recipe: recipe.clone(),
        };
        let generation = index as u64 + 1;
        controller.request_model_trace_preview(asset, &p, &pose, generation, None);
        assert!(controller.model_trace_preview_data(asset).is_none());
        let input = try_wait_pose(&mut controller, asset, &p, pose, generation).unwrap();
        assert_eq!(input.key().candidate_generation, generation);
        let scene = input.configured().scene();
        let stage = scene.instances.last().unwrap();
        let part = &recipe.parts[0];
        let expected = stage_part_transform(&recipe, part, bounds.min, bounds.max);
        for i in 0..3 {
            assert_eq!(
                stage.world[3][i],
                expected.translation[i] - p.camera.origin[i]
            );
            assert_eq!(stage.world[i][i], expected.scale[i]);
        }
        let canonical = generate_stage_geometry(part, &|| false).unwrap();
        assert_eq!(scene.meshes[stage.mesh].geometry.indices, canonical.indices);
        assert_eq!(scene.materials[stage.material].base_color, [r, g, b, 1.]);
        assert_eq!(
            scene.instances.len(),
            input.configured().instance_sources().len() + 1
        );
        if let Some(old) = old.replace(input.clone()) {
            assert!(!Arc::ptr_eq(old.prepared(), input.prepared()));
        }
    }
    assert_eq!(session.author_cursor().unwrap(), before);
}

#[test]
fn model_trace_paused_node_animation_samples_authorized_pose_without_author_edits() {
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "PausedNodeTrace",
    );
    let preview = animation_model(&mut controller, asset);
    let ModelPreviewData::Mesh {
        snapshot,
        animations,
    } = preview.as_ref()
    else {
        panic!("mesh required");
    };
    assert!(!animations.is_empty());
    let animation = &animations[0];
    let original = snapshot.models[&snapshot.root].clone();
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let cursor = controller
        .session
        .as_ref()
        .unwrap()
        .author_cursor()
        .unwrap();
    let p = pose_parameters();
    let wait_pose = |controller: &mut ProjectController, pose, generation| {
        try_wait_pose(controller, asset, &p, pose, generation).unwrap()
    };
    let rest = wait_pose(
        &mut controller,
        ModelTracePose {
            clip: Some(animation.version),
            time: 0.,
            ..Default::default()
        },
        10,
    );
    let rest_worlds = rest
        .configured()
        .scene()
        .instances
        .iter()
        .map(|i| i.world)
        .collect::<Vec<_>>();
    controller.set_model_trace_external_cpu_bytes(rest.retained_owned_cpu_upper_bytes());
    let time = animation.clip.clip.duration * 0.5;
    let posed = wait_pose(
        &mut controller,
        ModelTracePose {
            clip: Some(animation.version),
            time,
            ..Default::default()
        },
        11,
    );
    assert_eq!(
        posed.retained_cpu_upper_bytes() - posed.retained_owned_cpu_upper_bytes(),
        rest.retained_owned_cpu_upper_bytes() + controller.model_traces.raster_bytes,
        "external old DTO is charged once; the synchronously dropped Host owner is not another allocation"
    );
    let mut expected = original.as_ref().clone();
    animation
        .clip
        .clip
        .apply_model_pose(&mut expected, time)
        .unwrap();
    let source = controller.model_traces.source.as_ref().unwrap();
    assert_eq!(source.model().models[&snapshot.root].as_ref(), &expected);
    assert_eq!(snapshot.models[&snapshot.root].as_ref(), original.as_ref());
    assert!(source.view_asset_ids().contains(&animation.version.asset));
    assert!(source.published_sources().contains_key(&animation.version));
    assert_eq!(rest.key().model, posed.key().model);
    assert_eq!(rest.key().baseline, posed.key().baseline);
    assert_ne!(
        rest.key().candidate_generation,
        posed.key().candidate_generation
    );
    assert_ne!(
        rest_worlds,
        posed
            .configured()
            .scene()
            .instances
            .iter()
            .map(|i| i.world)
            .collect::<Vec<_>>()
    );
    for (id, block) in &snapshot.blocks {
        assert!(Arc::ptr_eq(block, &source.model().blocks[id]));
    }
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .author_cursor()
            .unwrap(),
        cursor
    );
    controller.request_model_trace_preview(
        asset,
        &p,
        &ModelTracePose {
            clip: Some(snapshot.root),
            time: 0.,
            ..Default::default()
        },
        12,
        None,
    );
    assert!(
        controller
            .model_trace_preview_error(asset)
            .unwrap()
            .contains("未绑定")
    );
    assert!(controller.model_trace_preview_data(asset).is_none());
    wait_pose(
        &mut controller,
        ModelTracePose {
            clip: Some(animation.version),
            time,
            ..Default::default()
        },
        13,
    );
}
#[test]
fn model_trace_paused_skin_is_explicitly_unsupported() {
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::skinned_fixture(),
        "PausedSkinTrace",
    );
    let data = animation_model(&mut controller, asset);
    let ModelPreviewData::Mesh { animations, .. } = data.as_ref() else {
        panic!("mesh required");
    };
    let pose = ModelTracePose {
        clip: Some(animations[0].version),
        time: animations[0].clip.clip.duration * 0.5,
        ..Default::default()
    };
    let p = pose_parameters();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        controller.request_model_trace_preview(asset, &p, &pose, 1, None);
        controller.poll_async();
        if let Some(error) = controller.model_trace_preview_error(asset) {
            assert!(error.contains("蒙皮"), "{error}");
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(controller.model_trace_preview_data(asset).is_none());
}
/// Share the real import/save/controller fixture with the paused trace probe;
/// only ModelPreview raster is encoded here. No asset or image is checked in.
#[test]
#[ignore = "requires the R21 cutaway GLB in CELL_MODEL_TRACE_ENGINE_GLB and a native GPU adapter"]
fn model_raster_r21_tier_readbacks() {
    use sha2::{Digest, Sha256};
    let input =
        std::env::var_os("CELL_MODEL_TRACE_ENGINE_GLB").expect("set CELL_MODEL_TRACE_ENGINE_GLB");
    let bytes = std::fs::read(input).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(
        digest, "90504037581d8c8a16e0d2c5bd8e982040555adc3a57cd079c19e90a0cba9f56",
        "use the pinned R21 cutaway, not the exterior or simplified mesh"
    );
    let (_dir, mut controller, asset) = imported_animation_controller(bytes, "RasterTierReadbacks");
    controller.set_model_preview_ray_tracing_enabled(false);
    let data = animation_model(&mut controller, asset);
    let ModelPreviewData::Mesh {
        snapshot,
        animations,
    } = data.as_ref()
    else {
        panic!("expected a mesh");
    };
    assert_eq!(animations.len(), 5);
    for (name, duration) in [
        ("Cycle_720", 8.),
        ("Intake", 2.),
        ("Compression", 2.),
        ("Power", 2.),
        ("Exhaust", 2.),
    ] {
        assert!(animations.iter().any(|a| a.clip.clip.name == name
            && (a.clip.clip.duration - duration).abs() < 1e-5), "missing clip {name}");
    }
    let clip = &animations
        .iter()
        .find(|a| a.clip.clip.name == "Cycle_720")
        .unwrap()
        .clip
        .clip;
    let time = 3.;
    let before = controller.image_authority_for_test();
    let frames =
        crate::model_preview::ModelPreview::capture_raster_tiers_on_gpu(snapshot, clip, time);
    assert_eq!(before, controller.image_authority_for_test());
    let output = tempfile::Builder::new()
        .prefix("cell-r21-")
        .tempdir()
        .unwrap();
    let mut shots = Vec::new();
    for (index, (stats, rgba)) in frames.iter().enumerate() {
        let quality = format!("{:?}", stats.quality.unwrap()).to_ascii_lowercase();
        let file = format!("{quality}.png");
        let path = output.path().join(&file);
        let (width, height) = stats.target_size;
        image::save_buffer(&path, rgba, width, height, image::ColorType::Rgba8).unwrap();
        let changed = index.checked_sub(1).map(|previous| {
            rgba.chunks_exact(4)
                .zip(frames[previous].1.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
        });
        shots.push(serde_json::json!({
            "quality":quality, "target_px":[width,height],
            "png":file, "png_sha256":format!("{:x}", Sha256::digest(std::fs::read(path).unwrap())),
            "changed_pixels_vs_previous":changed,
            "triangles":stats.triangles, "draw_calls":stats.draw_calls,
            "edge_aa":stats.filters.edge_antialiasing, "high_pbr":stats.filters.high_quality_pbr,
            "studio_ibl":stats.studio_ibl, "shadow_draws":stats.shadow_draw_calls
        }));
    }
    let report = serde_json::json!({
        "scope":"ModelPreview raster readback only; no performance or PathTrace score",
        "glb_sha256":digest, "clip":clip.name, "time_seconds":time,
        "view":"front orthographic, auto-fit once; default studio; no ground", "shots":shots
    });
    let json = serde_json::to_string_pretty(&report).unwrap();
    std::fs::write(output.path().join("readbacks.json"), &json).unwrap();
    eprintln!("R21_RASTER {}\n{json}", output.keep().display());
    assert!(
        frames.windows(2).all(|pair| pair[0].1 != pair[1].1),
        "tier toggle did not affect pixels"
    );
}

/// Fixed-pose paired raster+trace diagnostic, not a performance benchmark.
#[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires original R21 cutaway GLB, native adapter and an OIDN 2 library"]
fn model_r21_matched_raster_pathtrace() {
    use asset_preview::model_lighting::ModelEnvironment;
    use asset_preview::model_preview::ModelRecipeRaster;
    use cell_3d::render_recipe::*;
    use render::{
        RenderContext,
        core::{
            device_profile::{self, GpuRequirements},
            frame_resources::FrameResourceBudget,
            gpu_work::{GpuWorkPriority, GpuWorkScheduler},
        },
        pathtrace::{
            denoise_oidn::{OidnBackend, OidnOptions},
            job::RenderJob,
        },
        three_d::{PreviewBackground, PreviewDisplay, StudioEnvironment},
    };
    use sha2::{Digest, Sha256};

    const SIZE: u32 = 512;
    const TIME: f64 = 3.;
    const SPP: u32 = 64;
    let oidn = OidnBackend::load(
        std::env::var_os("CELL_OIDN_LIBRARY").expect("set the trusted OIDN 2 library"),
    )
    .expect("load the trusted OIDN 2 library");
    let denoise_backend = oidn.identity();
    let file = std::env::var_os("CELL_MODEL_TRACE_ENGINE_GLB").expect("set the pinned asset");
    let bytes = std::fs::read(file).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(
        digest, "90504037581d8c8a16e0d2c5bd8e982040555adc3a57cd079c19e90a0cba9f56",
        "expected author's R21 cutaway"
    );
    let (_dir, mut controller, asset) =
        imported_animation_controller(bytes, "R21PairedCalibration");
    let model = animation_model(&mut controller, asset);
    let ModelPreviewData::Mesh {
        snapshot,
        animations,
    } = model.as_ref()
    else {
        panic!("expected a mesh");
    };
    let animation = animations
        .iter()
        .find(|a| a.clip.clip.name == "Cycle_720")
        .expect("missing named clip");
    let environment = ModelEnvironment::procedural(3, &|| false).unwrap();
    let mut p = pose_parameters();
    p.lighting = RecipeLighting::None;
    p.camera = RecipeCamera {
        origin: [0.; 3],
        position: [0., 2.416_295, 9.],
        target: [0., 2.416_295, 0.],
        up: [0., 1., 0.],
        projection: RecipeProjection::Orthographic { half_height: 2.8 },
        fov_y_degrees: 45.,
        aspect_ratio: Some(1.),
        near: 0.1,
        far: Some(30.),
    };
    p.trace.environment_intensity = 1.;
    p.trace.environment_rotation_radians = 0.;
    p.trace.background = RecipeBackground::Gray;
    p.trace.grounded_background = None;
    p.trace.shadow_catcher = None;
    p.trace.diagnostic = RecipeDiagnostic::Beauty;
    p.output.size = [SIZE; 2];
    p.output.samples_per_pixel = SPP;
    p.output.batch_pixels = 4096;
    p.output.exposure_ev = 0.;
    p.output.denoise = RecipeDenoise::Off;
    p.output.display_profile = RecipeDisplayProfile::NarkowiczFit;
    p.validate().unwrap();

    let out = tempfile::Builder::new()
        .prefix("cell-r21-paired-")
        .tempdir()
        .unwrap()
        .keep();
    let opts = ModelRecipeRaster {
        camera: p.camera.clone(),
        environment: environment.prepared().clone(),
        environment_settings: StudioEnvironment {
            intensity: 1.,
            rotation_radians: 0.,
            background: false,
        },
        display: PreviewDisplay {
            display_profile: p.output.display_profile,
            content_size: Some((SIZE, SIZE)),
            background: Some(PreviewBackground::Opaque([0.18; 3])),
            grounded_environment: None,
        },
        exposure: 1.,
        source_lights: false,
    };
    let before = controller.image_authority_for_test();
    let (raster_stats, raster) = crate::model_preview::ModelPreview::capture_fixed_raster_on_gpu(
        snapshot,
        &animation.clip.clip,
        TIME,
        opts,
    );
    image::save_buffer(
        out.join("high-raster.png"),
        &raster,
        SIZE,
        SIZE,
        image::ColorType::Rgba8,
    )
    .unwrap();
    eprintln!("R21_MATCHED_DIR {}", out.display());
    controller.set_model_preview_ray_tracing_enabled(true);
    let pose = ModelTracePose {
        clip: Some(animation.version),
        time: TIME,
        ..Default::default()
    };
    let deadline = Instant::now() + Duration::from_secs(180);
    let input = loop {
        controller.request_model_trace_preview(asset, &p, &pose, 1, Some(&environment));
        controller.poll_async();
        if let Some(data) = controller.model_trace_preview_data(asset) {
            break data;
        }
        assert!(
            controller.model_trace_preview_error(asset).is_none(),
            "trace input: {:?}",
            controller.model_trace_preview_error(asset)
        );
        assert!(Instant::now() < deadline, "trace input timed out");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(
        input.configured().scene().environment.pixels,
        environment.pixels()
    );
    assert!(input.configured().scene().lights.is_empty());
    assert_eq!(input.definition().settings.camera, p.camera);
    assert_eq!(before, controller.image_authority_for_test());

    let (context, backend) = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        let backend = format!("{:?}", adapter.get_info());
        let profile = device_profile::for_adapter(
            &adapter,
            GpuRequirements {
                required_compute_storage_buffers: 4,
                preferred_compute_storage_buffers: 8,
            },
        )
        .unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        (
            RenderContext::new(instance, device, queue, None, None),
            backend,
        )
    });
    let domain = context.device_resources().clone();
    let mut job = RenderJob::new(
        domain.clone(),
        input.prepared().clone(),
        input.camera(),
        SIZE,
        SIZE,
        SPP,
    )
    .unwrap();
    job.settings = input.settings();
    job.tile_pixels = p.output.batch_pixels;
    let scheduler = domain.shared(GpuWorkScheduler::default);
    let admission = scheduler.register(GpuWorkPriority::Interactive);
    let deadline = Instant::now() + Duration::from_secs(900);
    while !job.is_complete() {
        assert!(
            Instant::now() < deadline,
            "trace incomplete: {} spp",
            job.completed_spp()
        );
        domain.device().poll(wgpu::PollType::Poll).unwrap();
        job.retire_completed().unwrap();
        if job.needs_encode()
            && domain.has_submission_capacity()
            && let Some(permit) = admission.try_acquire()
        {
            let mut encoder = domain.device().create_command_encoder(&Default::default());
            let mut pins = domain.new_frame().unwrap();
            let mut budget = FrameResourceBudget::default();
            if let Some(batch) = job
                .encode_next(&mut encoder, &mut pins, &mut budget)
                .unwrap()
            {
                domain.submit_tracked(encoder.finish(), pins).unwrap();
                let complete = batch.into_completion();
                domain.queue().on_submitted_work_done(move || {
                    complete();
                    drop(permit);
                });
            }
        } else if !job.needs_encode() {
            admission.withdraw();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let frame = job.image.as_ref().expect("missing final pixels");
    assert_eq!(frame.samples.len(), (SIZE * SIZE) as usize);
    assert!(frame.samples.iter().all(|n| *n == SPP));
    let (rgba, ()) = frame
        .tone_mapped_rgba8_profile_admitted(0., p.output.display_profile, |_| Ok(()))
        .unwrap();
    image::save_buffer(
        out.join("pathtrace.png"),
        &rgba,
        SIZE,
        SIZE,
        image::ColorType::Rgba8,
    )
    .unwrap();
    // Filter the very same completed HDR snapshot, never the encoded PNG or
    // a second sample run. Missing guides or a failed filter is not a pass.
    assert!(
        frame
            .albedo
            .as_ref()
            .is_some_and(|g| g.len() == frame.samples.len())
    );
    assert!(
        frame
            .normals
            .as_ref()
            .is_some_and(|g| g.len() == frame.samples.len())
    );
    let snapshot = frame.clone();
    let denoised = std::thread::spawn(move || {
        oidn.worker()?.denoise_with_options(
            snapshot.as_ref(),
            &std::sync::atomic::AtomicBool::new(false),
            OidnOptions {
                prefilter_auxiliary: true,
            },
        )
    })
    .join()
    .expect("OIDN worker panicked")
    .expect("Cell native OIDN did not produce an image");
    assert_eq!((denoised.width, denoised.height), (SIZE, SIZE));
    assert_eq!(denoised.samples, frame.samples);
    let (denoised_rgba, ()) = denoised
        .tone_mapped_rgba8_profile_admitted(0., p.output.display_profile, |_| Ok(()))
        .unwrap();
    assert_ne!(rgba, denoised_rgba, "OIDN produced no visible change");
    image::save_buffer(
        out.join("pathtrace-oidn.png"),
        &denoised_rgba,
        SIZE,
        SIZE,
        image::ColorType::Rgba8,
    )
    .unwrap();
    let report = serde_json::json!({
        "glb_sha256":digest,
        "clip":"Cycle_720",
        "seconds":TIME,
        "raster_triangles":raster_stats.triangles,
        "environment":"procedural panorama 3",
        "environment_digest":format!("{:?}", environment.prepared().digest()),
        "camera":p.camera,
        "output":p.output,
        "trace_adapter":backend,
        "completed_samples_per_pixel": {
            "min": frame.samples.iter().min().unwrap(),
            "max": frame.samples.iter().max().unwrap(),
        },
        "denoise": {
            "actual_backend": denoise_backend,
            "prefilter_auxiliary": true,
            "same_hdr_snapshot": true,
        },
        "raster_png_sha256":format!("{:x}", Sha256::digest(std::fs::read(out.join("high-raster.png")).unwrap())),
        "pathtrace_png_sha256":format!("{:x}", Sha256::digest(std::fs::read(out.join("pathtrace.png")).unwrap())),
        "pathtrace_oidn_png_sha256":format!("{:x}", Sha256::digest(std::fs::read(out.join("pathtrace-oidn.png")).unwrap())),
        "scope":"same-pose diagnostic readback; no performance result"
    });
    std::fs::write(
        out.join("matched.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    eprintln!("R21_MATCHED_COMPLETE {}", out.display());
}

#[test]
#[ignore = "Actual user Engine GLB CPU input probe; run explicitly with available task source"]
fn model_trace_paused_actual_engine_cpu_probe() {
    let (mut controller, asset) = if let Ok(path) = std::env::var("CELL_MODEL_TRACE_ENGINE_PROJECT")
    {
        let mut controller = ProjectController::new();
        let initial = controller.open_project(ProjectSelection::NativePath(path));
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|r| r.error_code.is_none()),
            "{outcomes:?}"
        );
        let asset = controller.material_preview_models()[0].0;
        let initial = controller.open_document(controller.current_project_id().unwrap(), asset);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|r| r.error_code.is_none())
        );
        (controller, asset)
    } else {
        let path = std::env::var("CELL_MODEL_TRACE_ENGINE_GLB").unwrap();
        let (dir, controller, asset) =
            imported_animation_controller(std::fs::read(path).unwrap(), "ActualPausedEngineTrace");
        eprintln!("Engine source fixture retained: {}", dir.keep().display());
        (controller, asset)
    };
    let preview = animation_model(&mut controller, asset);
    let ModelPreviewData::Mesh {
        snapshot,
        animations,
    } = preview.as_ref()
    else {
        panic!("mesh required");
    };
    assert!(!animations.is_empty());
    let pose = ModelTracePose {
        clip: Some(animations[0].version),
        time: 0.,
        ..Default::default()
    };
    let parameters = pose_parameters();
    let first = try_wait_pose(&mut controller, asset, &parameters, pose, 1).unwrap();
    let first_worlds = first
        .configured()
        .scene()
        .instances
        .iter()
        .map(|instance| instance.world)
        .collect::<Vec<_>>();
    eprintln!(
        "Engine first pose qualified: owned={} total={} prepared_bytes={} features={:?}",
        first.retained_owned_cpu_upper_bytes(),
        first.retained_cpu_upper_bytes(),
        first.prepared().retained_cpu_bytes().unwrap_or(0),
        first.prepared().features()
    );
    let expected_textures = first.configured().texture_sources().to_vec();
    let expected_materials = first.configured().material_sources().to_vec();
    let expected_geometry = first.configured().geometry_sources().to_vec();
    let expected_settings = first.definition().settings.clone();
    controller.set_model_trace_external_cpu_bytes(first.retained_owned_cpu_upper_bytes());
    assert!(animations[0].clip.clip.duration > 0.);
    let pose = ModelTracePose {
        clip: Some(animations[0].version),
        time: animations[0].clip.clip.duration * 0.371,
        ..Default::default()
    };
    let second = try_wait_pose(&mut controller, asset, &parameters, pose.clone(), 2);
    drop(first);
    let data = match second {
        Ok(data) => data,
        Err(error) => {
            assert!(
                error.contains("CPU budget"),
                "unexpected second-pose failure: {error}"
            );
            eprintln!(
                "Engine old-input coexistence rejected as required: {error}; releasing old external owner and recovering"
            );
            controller.set_model_trace_external_cpu_bytes(0);
            try_wait_pose(&mut controller, asset, &parameters, pose.clone(), 3).unwrap()
        }
    };
    let changed = first_worlds
        .iter()
        .zip(&data.configured().scene().instances)
        .filter(|(old, new)| **old != new.world)
        .count();
    assert!(
        changed > 0,
        "nonzero Engine time must freeze a changed pose"
    );
    assert_eq!(expected_textures, data.configured().texture_sources());
    assert_eq!(expected_materials, data.configured().material_sources());
    assert_eq!(expected_geometry, data.configured().geometry_sources());
    assert_eq!(expected_settings, data.definition().settings);
    let stats = controller
        .model_traces
        .source
        .as_ref()
        .unwrap()
        .statistics();
    eprintln!(
        "Engine pose qualified: instances={} changed_instances={} geometries={} textures={} model_nodes={} clips={} time={} source_bytes={} payload_bytes={} decoded_bytes={} environment_coexistence_peak={} data_owned_bytes={} data_total_with_caller={} caller_old_job={} caller_header_animations={}",
        data.configured().scene().instances.len(),
        changed,
        data.configured().scene().meshes.len(),
        data.configured().scene().textures.len(),
        snapshot.models[&snapshot.root].nodes.len(),
        animations.len(),
        pose.time,
        stats.retained_layout_upper_bytes,
        stats.retained_payload_bytes,
        stats.retained_decoded_bytes,
        stats.environment_preparation_peak_bytes,
        data.retained_owned_cpu_upper_bytes(),
        data.retained_cpu_upper_bytes(),
        controller.model_traces.external,
        controller.model_traces.raster_bytes
    );
}

use cell_project::*;
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
// Count only foreground calls: the real in-flight reader remains authorized to use
// the delegated Session. No injected geometry or Project/query semantics are added.
struct ModelReadGatePort {
    inner: ProjectSessionHandle,
    foreground: std::thread::ThreadId,
    metadata: AtomicUsize,
    settings_reads: AtomicUsize,
    qualification_busy: AtomicBool,
    pause: AtomicBool,
    entered: AtomicBool,
    latch: Mutex<bool>,
    changed: Condvar,
}
impl ModelReadGatePort {
    fn metadata(&self) {
        if std::thread::current().id() == self.foreground {
            self.metadata.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn hold_resource_read(&self) -> Result<(), ProjectSessionPortError> {
        if self.pause.swap(false, Ordering::SeqCst) {
            self.entered.store(true, Ordering::SeqCst);
            let held = self.latch.lock().unwrap();
            let (_held_guard, timeout) = self
                .changed
                .wait_timeout_while(held, Duration::from_secs(10), |released| !*released)
                .unwrap();
            if timeout.timed_out() {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "test model resource gate",
                    "bounded test gate expired",
                ));
            }
        }
        Ok(())
    }
    fn release(&self) {
        *self.latch.lock().unwrap() = true;
        self.changed.notify_all();
    }
}
impl ProjectSessionQueryPort for ModelReadGatePort {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.metadata();
        if std::thread::current().id() == self.foreground
            && self.qualification_busy.swap(false, Ordering::SeqCst)
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "test model preview input qualification",
                "another reader temporarily owns the Session",
            ));
        }
        self.inner.current_explorer_snapshot()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.metadata();
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.metadata();
        self.inner.author_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_is_fully_published(
        &self,
        project: ProjectId,
        expected: ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.inner.session_is_fully_published(project, expected)
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.inner.has_unsaved_author_changes()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.metadata();
        self.inner.authorize_asset_views(p, a, r)
    }
    fn query_project_settings(
        &self,
        query: ProjectSettingsQuery,
    ) -> ProjectSessionFuture<'_, ProjectSettingsView> {
        self.metadata();
        self.settings_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.query_project_settings(query)
    }
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.metadata();
            self.inner.read_author_document(r, c).await
        })
    }
    fn read_saved_author_document(
        &self,
        r: ProjectSavedAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument> {
        Box::pin(async move {
            self.metadata();
            self.inner.read_saved_author_document(r, c).await
        })
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            self.metadata();
            self.hold_resource_read()?;
            self.inner.read_resource_blob(r, c).await
        })
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        self.inner.read_asset_metadata(p, a, r)
    }
}
impl ProjectSessionAdapterPort for ModelReadGatePort {
    fn register_domain_adapter(
        &self,
        a: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(a)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for ModelReadGatePort {
    #[cfg(feature = "memory-authoring-test")]
    fn accept_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditResult> {
        self.inner
            .accept_session_edit(command_id, command, label, published, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn prepare_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        published: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, ProjectPreparedSessionEdit> {
        self.inner
            .prepare_session_edit(command_id, command, label, published, cursor)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn apply_prepared_session_edit(
        &self,
        plan: ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, ProjectSessionEditResult> {
        self.inner.apply_prepared_session_edit(plan)
    }
    #[cfg(feature = "memory-authoring-test")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.inner.flush_session_recovery()
    }
    fn execute_command(
        &self,
        c: ProjectCommand,
        l: String,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.execute_command(c, l)
    }
    fn execute_command_at_revision(
        &self,
        c: ProjectCommand,
        l: String,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.execute_command_at_revision(c, l, r)
    }
    fn prepare_command(
        &self,
        c: ProjectCommand,
        l: String,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        self.inner.prepare_command(c, l, r)
    }
    fn apply_prepared(
        &self,
        p: ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.apply_prepared(p)
    }
}
impl ProjectSessionExternalPort for ModelReadGatePort {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}

#[test]
fn model_trace_model_reader_owns_lane_before_any_foreground_metadata_query() {
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "TraceModelReadGate",
    );
    let gate = Arc::new(ModelReadGatePort {
        inner: controller.session.clone().unwrap(),
        foreground: std::thread::current().id(),
        metadata: AtomicUsize::new(0),
        settings_reads: AtomicUsize::new(0),
        qualification_busy: AtomicBool::new(false),
        pause: AtomicBool::new(false),
        entered: AtomicBool::new(false),
        latch: Mutex::new(false),
        changed: Condvar::new(),
    });
    controller.session = Some(gate.clone());
    let parameters = pose_parameters();
    wait_pose(
        &mut controller,
        asset,
        &parameters,
        ModelTracePose::default(),
        1,
    );
    // Match the Native menu's already qualified writable presentation. Without
    // this exact wrapper binding, a missing access cache would mask the bug.
    assert!(controller.has_project_write_access());
    gate.pause.store(true, Ordering::SeqCst);
    controller.retry_model_preview(asset);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gate.entered.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "actual Model resource task did not reach gate"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(controller.model_previews.read_in_flight());
    gate.metadata.store(0, Ordering::SeqCst);
    for _ in 0..256 {
        assert_eq!(controller.model_trace_enabled().unwrap(), Some(true));
        assert!(controller.model_trace_preview_data(asset).is_none());
    }
    let foreground_queries = gate.metadata.load(Ordering::SeqCst);
    let selected = [browser_entry(PROJECT_BROWSER_SOURCE_ID, asset.to_string())];
    gate.metadata.store(0, Ordering::SeqCst);
    for _ in 0..512 {
        assert!(!controller.can_set_main_entrypoint(&selected));
    }
    let menu_queries = gate.metadata.load(Ordering::SeqCst);
    gate.release();
    assert_eq!(
        foreground_queries, 0,
        "Trace preference and display reads competed with an actual Model resource reader"
    );
    assert_eq!(
        menu_queries, 0,
        "Native menu eligibility rebuilt Explorer during an actual Model resource read"
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while controller.model_previews.read_in_flight() {
        controller.poll_async();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(controller.model_trace_preview_data(asset).is_some());
    gate.metadata.store(0, Ordering::SeqCst);
    assert!(controller.can_modify_project());
    assert!(!controller.can_set_main_entrypoint(&selected));
    assert_eq!(
        gate.metadata.load(Ordering::SeqCst),
        0,
        "Menu eligibility must keep using the cached projection after the read receipt"
    );
}

fn model_trace_completion_receiver(
    controller: &ProjectController,
) -> std::sync::mpsc::Receiver<()> {
    let (sender, receiver) = std::sync::mpsc::channel();
    controller
        .model_traces
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = sender.send(());
        })));
    receiver
}

#[test]
fn model_trace_input_notification_precedes_ready_pixel_receipt() {
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "TraceInputAndPixels",
    );
    let data = wait_pose(
        &mut controller,
        asset,
        &pose_parameters(),
        ModelTracePose::default(),
        1,
    );
    let (scope, wanted, generation) = controller.model_traces.attempted.clone().unwrap();
    let source = controller.model_traces.source.as_ref().unwrap().clone();

    // Keep an actual authorized thumbnail receipt in its host while a
    // completed Trace input awaits qualification in the other host.
    controller.set_visible_asset_thumbnails(&[asset]);
    let pixels_ready = controller.observe_actual_pixel_read_for_test(true);
    assert!(controller.request_idle_asset_thumbnail());
    pixels_ready.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(controller.asset_thumbnails.read_in_flight());
    let trace_ready = model_trace_completion_receiver(&controller);
    controller
        .model_traces
        .control
        .begin(cell_storage::OperationPriority::Normal);
    assert!(matches!(
        controller.model_traces.tasks.dispatch(move || async move {
            Reply(scope, wanted, generation, Ok((source, data, None)))
        }),
        Ok(ProjectTaskDispatch::Pending)
    ));
    trace_ready.recv_timeout(Duration::from_secs(10)).unwrap();

    let first = controller.poll_async().expect("ready Trace input receipt");
    assert_eq!(first.status, "模型光追输入回执已消费");
    assert!(first.preview_pixels.is_none(), "{first:?}");
    assert!(
        controller.asset_thumbnails.read_in_flight(),
        "delivering Trace input must leave the exact pixel receipt for the next poll"
    );
    let second = controller.poll_async().expect("retained thumbnail receipt");
    assert_eq!(second.preview_pixels, Some(PreviewPixelsChange::Thumbnails));
    assert!(!controller.asset_thumbnails.read_in_flight());
}

#[test]
fn model_trace_input_qualification_busy_retries_without_project_settings_reads() {
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "TraceInputQualification",
    );
    animation_model(&mut controller, asset);
    assert!(!controller.model_traces.tasks.is_pending());
    let gate = Arc::new(ModelReadGatePort {
        inner: controller.session.clone().unwrap(),
        foreground: std::thread::current().id(),
        metadata: AtomicUsize::new(0),
        settings_reads: AtomicUsize::new(0),
        qualification_busy: AtomicBool::new(true),
        pause: AtomicBool::new(false),
        entered: AtomicBool::new(false),
        latch: Mutex::new(false),
        changed: Condvar::new(),
    });
    controller.session = Some(gate.clone());
    assert_eq!(controller.model_trace_enabled().unwrap(), Some(true));
    assert_eq!(gate.metadata.load(Ordering::SeqCst), 0);
    assert!(!controller.request_model_trace_preview(
        asset,
        &pose_parameters(),
        &ModelTracePose::default(),
        1,
        None,
    ));
    assert!(controller.model_traces.retry.is_some());

    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.model_trace_preview_data(asset).is_none() {
        controller.poll_async();
        assert_eq!(controller.model_trace_preview_error(asset), None);
        assert!(
            Instant::now() < deadline,
            "host did not retry Trace input qualification"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(gate.settings_reads.load(Ordering::SeqCst), 0);
    assert!(!controller.model_traces.is_pending());
}

fn distinct_trace_dto_with_same_key(
    source: &Arc<TraceRecipePreviewData>,
) -> Arc<TraceRecipePreviewData> {
    use asset_preview::trace_recipe_data::TraceRecipeHostInput;
    Arc::new(
        TraceRecipePreviewData::new_from_host(
            TraceRecipeHostInput {
                key: source.key().clone(),
                definition: source.definition().clone(),
                configured: source.configured().clone(),
                prepared: source.prepared().clone(),
                source_origin: source.source_origin(),
                prepared_origin: source.prepared_origin(),
                camera: source.camera(),
                settings: source.settings(),
                output: source.output().clone(),
                retained_cpu_upper_bytes: source.retained_owned_cpu_upper_bytes(),
                additional_old_trace_cpu_bytes: 0,
            },
            source.clone(),
        )
        .unwrap(),
    )
}

#[test]
fn model_trace_current_arc_budget_changes_preserve_input_without_redispatch() {
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "TraceCurrentOwnerBudget",
    );
    let parameters = pose_parameters();
    let data = wait_pose(
        &mut controller,
        asset,
        &parameters,
        ModelTracePose::default(),
        1,
    );
    let owned = data.retained_owned_cpu_upper_bytes();
    // A conservative outer peak near the profile cap isolates identity overlap;
    // this checks admission arithmetic without allocating 512 MiB test buffers.
    let outer = 512 * 1024 * 1024 - controller.model_traces.raster_bytes - owned / 2;
    assert!(outer >= owned + 64);
    let strong = Arc::strong_count(&data);
    for bytes in [outer, outer + 32, outer] {
        assert!(controller.set_model_trace_cpu_residency(bytes, std::slice::from_ref(&data)));
        assert!(controller.model_traces.error.is_none());
        assert!(Arc::ptr_eq(
            controller.model_traces.data.as_ref().unwrap(),
            &data
        ));
        assert!(!controller.request_model_trace_preview(
            asset,
            &parameters,
            &ModelTracePose::default(),
            1,
            None,
        ));
        assert!(!controller.model_traces.tasks.is_pending());
    }
    assert!(!controller.set_model_trace_cpu_residency(outer, std::slice::from_ref(&data)));
    assert_eq!(
        Arc::strong_count(&data),
        strong,
        "the ledger must keep only Weak identities"
    );
}

#[test]
fn model_trace_foreign_arc_with_same_key_does_not_receive_overlap_credit() {
    let (_dir, mut controller, asset) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "TraceForeignOwnerBudget",
    );
    let parameters = pose_parameters();
    let data = wait_pose(
        &mut controller,
        asset,
        &parameters,
        ModelTracePose::default(),
        1,
    );
    let owned = data.retained_owned_cpu_upper_bytes();
    let outer = 512 * 1024 * 1024 - controller.model_traces.raster_bytes - owned / 2;
    controller.set_model_trace_cpu_residency(outer, std::slice::from_ref(&data));
    let generation = controller.model_traces.budget_generation;
    let foreign = distinct_trace_dto_with_same_key(&data);
    assert_eq!(foreign.key(), data.key());
    assert!(!Arc::ptr_eq(&foreign, &data));
    let weak = Arc::downgrade(&foreign);
    assert!(controller.set_model_trace_cpu_residency(outer, std::slice::from_ref(&foreign)));
    assert!(controller.model_traces.budget_generation > generation);
    assert!(controller.model_traces.data.is_none());
    assert!(
        controller
            .model_traces
            .error
            .as_ref()
            .unwrap()
            .contains("512 MiB")
    );
    drop(foreign);
    assert!(
        weak.upgrade().is_none(),
        "budget identities cannot retain a released foreign owner"
    );
}

#[test]
fn model_trace_view_only_changes_derive_from_the_live_front_without_a_cold_rebuild() {
    let (_dir, mut controller, model) = imported_animation_controller(
        crate::model_preview_fixtures::animated_fixture(),
        "ModelTraceViewDerive",
    );
    controller.set_model_preview_ray_tracing_enabled(true);
    let mut parameters = ProjectRecipeSettings::default().parameters();
    parameters.stage = RecipeStage::None;
    parameters.lighting = RecipeLighting::Source;
    parameters.output.size = [16, 16];
    parameters.output.samples_per_pixel = 1;
    parameters.output.batch_pixels = 4096;
    let first = wait_input(&mut controller, model, &parameters, 1, None);
    // Camera and exposure are view state: the frozen model and the prepared BVH are reused.
    parameters.camera.position[0] += 0.25;
    parameters.output.exposure_ev = 1.0;
    let second = wait_input(&mut controller, model, &parameters, 2, None);
    assert_eq!(second.key().candidate_generation, 2);
    assert!(Arc::ptr_eq(first.prepared(), second.prepared()));
    assert!(Arc::ptr_eq(first.configured(), second.configured()));
    assert_eq!(second.output().exposure_ev, 1.0);
    assert_ne!(first.camera(), second.camera());
}
