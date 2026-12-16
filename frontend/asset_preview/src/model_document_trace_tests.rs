//! CPU 生命周期回归：使用真实静态 Mesh 夹具，不据此声称已渲染像素。
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeMap;

/// 模型光追测试 Host，记录应用偏好、冻结姿态请求与资源清理。
struct Port {
    setting: Result<Option<bool>, String>,
    mesh: Arc<ModelPreviewData>,
    requests: Vec<(RenderRecipeParameters, u64)>,
    panoramas: Vec<Option<[u8; 32]>>,
    poses: Vec<crate::model_data::ModelTracePose>,
    clears: usize,
    external: Vec<u64>,
    trace_data: Option<Arc<crate::trace_recipe_data::TraceRecipePreviewData>>,
}
impl PreviewProjectPort for Port {
    fn model_trace_enabled(&mut self) -> Result<Option<bool>, String> {
        self.setting.clone()
    }
    fn request_model_trace_preview(
        &mut self,
        _: AssetId,
        p: &RenderRecipeParameters,
        pose: &crate::model_data::ModelTracePose,
        g: u64,
        environment: Option<&Arc<crate::model_lighting::ModelEnvironment>>,
    ) -> bool {
        self.requests.push((p.clone(), g));
        self.panoramas
            .push(environment.map(|env| env.prepared().digest()));
        self.poses.push(pose.clone());
        true
    }
    fn model_trace_preview_data(
        &self,
        _: AssetId,
    ) -> Option<Arc<crate::trace_recipe_data::TraceRecipePreviewData>> {
        self.trace_data.clone()
    }
    fn clear_model_trace_preview(&mut self, _: AssetId) {
        self.clears += 1;
    }
    fn set_model_trace_external_cpu_bytes(&mut self, bytes: u64) {
        self.external.push(bytes);
    }
    fn image_preview(&self, _: AssetId) -> Option<&crate::image_decode::ImagePreview> {
        None
    }
    fn image_preview_error(&self, _: AssetId) -> Option<&str> {
        None
    }
    fn request_model_preview(&mut self, _: AssetId) -> bool {
        true
    }
    fn retry_model_preview(&mut self, _: AssetId) -> bool {
        true
    }
    fn model_preview_data(&self, _: AssetId) -> Option<Arc<ModelPreviewData>> {
        Some(self.mesh.clone())
    }
    fn model_preview_error(&self, _: AssetId) -> Option<&str> {
        None
    }
    fn request_material_preview(&mut self, _: AssetId, _: Option<AssetId>) -> bool {
        false
    }
    fn retry_material_preview(&mut self, _: AssetId, _: Option<AssetId>) -> bool {
        false
    }
    fn material_preview_data(
        &self,
        _: AssetId,
    ) -> Option<Arc<crate::material_data::MaterialPreviewData>> {
        None
    }
    fn material_preview_error(&self, _: AssetId) -> Option<&str> {
        None
    }
    fn material_preview_models(&self) -> Vec<(AssetId, String)> {
        vec![]
    }
    // 有意通过只读 Host 验证查看行为。
    fn can_modify_project(&self) -> bool {
        false
    }
    fn has_pending_operation(&self) -> bool {
        false
    }
}
fn fixture() -> (DeclarativeUi, ModelDocument, Port, AssetId) {
    fixture_with_trace_preference(false)
}

fn fixture_with_trace_preference(enabled: bool) -> (DeclarativeUi, ModelDocument, Port, AssetId) {
    let m = crate::material_preview::geometry::cylinder();
    let snapshot = Arc::new(scene_editor::AssetResourceSnapshot {
        project: SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::new(1),
        root: m.model.version,
        kind: db::AssetKind::Model,
        effects: Default::default(),
        model_animations: Default::default(),
        models: BTreeMap::from([(m.model.version, Arc::new(m.model.document.clone()))]),
        materials: Default::default(),
        textures: Default::default(),
        blocks: BTreeMap::from([(m.model.document.blocks[0].blob, m.bytes)]),
        current_versions: BTreeMap::from([(m.model.version.asset, m.model.version)]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: Default::default(),
    });
    let asset = snapshot.root.asset;
    let mut port = Port {
        setting: Ok(Some(enabled)),
        mesh: Arc::new(ModelPreviewData::Mesh {
            snapshot,
            animations: vec![],
        }),
        requests: vec![],
        panoramas: vec![],
        poses: vec![],
        clears: 0,
        external: vec![],
        trace_data: None,
    };
    let mut ui = DeclarativeUi::new_with_theme(
        "<VBox/>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        Default::default(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let (root, mut doc) = ModelDocument::new();
    let id = ui.runtime().scene().root().id();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::FrameContainer>()
                .unwrap()
                .set_content(root)
        })
        .unwrap();
    ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(900., 650.), eui::UiInput::default());
    // GPU 光栅适配由独立运行验收覆盖；此处设置其完成状态。
    doc.sync(&mut ui, &mut port, asset, true);
    doc.preview.fit_requested = false;
    (ui, doc, port, asset)
}
#[test]
fn a_new_model_tab_starts_in_material_with_trace_available() {
    let (mut ui, mut doc, mut port, asset) = fixture_with_trace_preference(true);
    assert_eq!(doc.viewport_mode(), "material");
    assert!(port.requests.is_empty());
    assert!(select_mode(
        &mut doc,
        &mut ui,
        &mut port,
        asset,
        DisplayMode::Trace
    ));
    assert_eq!(doc.viewport_mode(), "trace");
    assert_eq!(port.requests.len(), 1);
}

#[test]
fn automatic_trace_background_tracks_theme_without_restarting_sampling() {
    use crate::model_controls::{AUTO_TRACE_BACKGROUND, ModelControlAction::TraceChoice};
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let generation = doc.trace.generation;
    let viewport = doc.viewport;
    let background = |ui: &DeclarativeUi| {
        ui.runtime()
            .scene()
            .with_widget(viewport, |w| {
                w.as_any()
                    .downcast_ref::<ImageViewport>()
                    .unwrap()
                    .background()
            })
            .unwrap()
    };
    for theme in [eui::Theme::light(), eui::Theme::dark()] {
        ui.runtime_mut().scene_mut().set_theme(theme).unwrap();
        assert_eq!(background(&ui), Some(studio_background(&theme)));
        doc.sync(&mut ui, &mut port, asset, true);
        assert_eq!(doc.trace.generation, generation);
        assert_eq!(
            port.requests.last().unwrap().0.trace.background,
            RecipeBackground::Transparent
        );
    }
    for (choice, expected) in [
        (4, RecipeBackground::Transparent),
        (1, RecipeBackground::Environment),
        (0, RecipeBackground::Black),
        (2, RecipeBackground::White),
        (3, RecipeBackground::Gray),
        (AUTO_TRACE_BACKGROUND, RecipeBackground::Transparent),
    ] {
        assert!(doc.handle_control_action(
            &mut ui,
            TraceChoice(TraceField::Background, choice),
            &mut port,
            asset,
        ));
        assert_eq!(port.requests.last().unwrap().0.trace.background, expected);
        assert_eq!(background(&ui).is_some(), choice == AUTO_TRACE_BACKGROUND);
    }
}

#[test]
fn model_viewport_scroll_zooms_in_the_reversed_direction() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    let distance = doc.preview.orbit.distance();
    for (dy, zooms_in) in [(40., false), (-40., true)] {
        let before = doc.preview.orbit.distance();
        let action = ImageViewportAction::Wheel(Vec2::new(0., dy)).to_ui(doc.viewport);
        assert!(doc.action(&mut ui, &mut port, asset, &action).unwrap());
        assert_eq!(doc.preview.orbit.distance() < before, zooms_in);
    }
    assert!((doc.preview.orbit.distance() - distance).abs() < 1e-6);
}

#[test]
fn global_preference_automatically_enables_readonly_model_and_pending_blocks_requests() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(port.requests.is_empty());
    assert!(!doc.trace.view.enabled);
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.trace.view.enabled);
    assert_eq!(doc.viewport_mode(), "trace");
    assert_eq!(port.requests.len(), 1);
    assert!(!port.external.is_empty());
    let p = &port.requests[0].0;
    assert_eq!(doc.controls.trace_scale(), 1.);
    let viewport = doc.trace.view_size.unwrap();
    assert_eq!(
        p.output.size,
        [viewport.x.round() as u32, viewport.y.round() as u32]
    );
    assert!(matches!(p.lighting, RecipeLighting::Lights { .. }));
    p.validate().unwrap();
    port.setting = Ok(None);
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.len(), 1);
    assert!(!doc.trace.authorized);
    assert!(!doc.trace.view.qualified);
    doc.set_display_mode(&mut ui, DisplayMode::Trace);
    assert_eq!(
        port.requests.len(),
        1,
        "pending setting is not an enable grant"
    );
    port.setting = Ok(Some(false));
    let clears = port.clears;
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(!doc.trace.view.enabled);
    assert!(!doc.trace.view.qualified);
    assert!(port.clears > clears);
}
#[test]
fn navigation_keeps_inflight_input_and_hidden_tab_does_not_request() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let (before, generation) = port.requests.last().unwrap().clone();
    let requests_before_navigation = port.requests.len();
    let action = ImageViewportAction::PrimaryDrag(Vec2::new(70., 20.)).to_ui(doc.viewport);
    assert!(doc.action(&mut ui, &mut port, asset, &action).unwrap());
    assert!(!doc.trace.view.qualified);
    // The pending factory may be polled again, but it keeps the same request.
    assert_eq!(port.requests.len(), requests_before_navigation + 1);
    assert_eq!(port.requests.last().unwrap(), &(before.clone(), generation));
    let current = doc.trace_parameters(doc.trace.view_size.unwrap()).unwrap();
    assert_ne!(before.camera, current.camera);
    let requests = port.requests.len();
    doc.sync(&mut ui, &mut port, asset, false);
    assert_eq!(port.requests.len(), requests);
    assert!(!doc.action(&mut ui, &mut port, asset, &action).unwrap());
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(port.requests.len() > requests);

    // Toggling the preference while another tab is active resets this tab's
    // renderer selection. Reopening the tab uses the newly enabled preference.
    assert!(select_mode(
        &mut doc,
        &mut ui,
        &mut port,
        asset,
        DisplayMode::Material
    ));
    assert!(!doc.trace.view.enabled);
    let requests = port.requests.len();
    port.setting = Ok(Some(false));
    doc.sync(&mut ui, &mut port, asset, false);
    assert!(!doc.trace.preference_enabled);
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, false);
    assert_eq!(port.requests.len(), requests);
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.trace.view.enabled);
    assert!(port.requests.len() > requests);
}
#[test]
fn qualified_camera_and_exposure_do_not_request_another_host_input() {
    use crate::model_controls::ModelControlAction;
    use render::pathtrace::recipe_input::{camera_at, trace_settings_at};

    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let (parameters, generation) = port.requests.last().unwrap().clone();

    let mut handoff = crate::trace_recipe_preview::tests::fixture();
    handoff.key.candidate_generation = generation;
    handoff.key.version.asset = handoff.key.model.asset;
    handoff.camera =
        camera_at(&parameters, handoff.source_origin, handoff.prepared_origin).unwrap();
    handoff.settings =
        trace_settings_at(&parameters, handoff.source_origin, handoff.prepared_origin).unwrap();
    handoff.output = parameters.output.clone();
    Arc::make_mut(&mut handoff.definition).settings = ProjectRecipeSettings {
        camera: parameters.camera.clone(),
        trace: parameters.trace.clone(),
        output: parameters.output.clone(),
        stage: parameters.stage.clone(),
        lighting: parameters.lighting.clone(),
    };
    let data = Arc::new(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(handoff, Arc::new(()))
            .unwrap(),
    );
    port.trace_data = Some(data.clone());
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.trace.view.qualified);
    assert!(doc.trace.last_motion.is_none());
    let request_count = port.requests.len();
    for dx in [0.5, 1., -0.2] {
        let action = ImageViewportAction::PrimaryDrag(Vec2::new(dx, 0.)).to_ui(doc.viewport);
        assert!(doc.action(&mut ui, &mut port, asset, &action).unwrap());
    }
    let last = doc
        .trace
        .last_motion
        .expect("camera drag starts interactive sampling");
    assert!(
        doc.trace
            .moving_at(last + SETTLE_DELAY - Duration::from_millis(1))
    );
    assert!(!doc.trace.moving_at(last + SETTLE_DELAY));
    assert!(doc.handle_control_action(
        &mut ui,
        ModelControlAction::Exposure(1.5),
        &mut port,
        asset
    ));
    assert_eq!(doc.exposure, 1.5);
    assert!(doc.trace.last_motion.is_none());
    assert!(doc.handle_control_action(
        &mut ui,
        ModelControlAction::TraceChoice(TraceField::Display, 1),
        &mut port,
        asset
    ));
    assert_eq!(port.requests.len(), request_count);
    assert_eq!(doc.trace.generation, generation);
    assert!(doc.trace.view.qualified);
    assert!(Arc::ptr_eq(
        doc.trace.view.producer.retained_inputs()[0],
        &data
    ));
}

#[test]
fn stale_host_completion_never_qualifies_camera_or_setting_pending() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    let mut input = crate::trace_recipe_preview::tests::fixture();
    input.key.candidate_generation = u64::MAX;
    port.trace_data = Some(Arc::new(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(input, Arc::new(()))
            .unwrap(),
    ));
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.len(), 1);
    assert!(
        !doc.trace.view.qualified,
        "a prior source is never a current image grant"
    );
    port.setting = Ok(None);
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(!doc.trace.view.qualified);
    assert_eq!(port.requests.len(), 1);
    port.setting = Err("view permission revoked".into());
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(!doc.trace.authorized);
    assert!(!doc.trace.view.qualified);
    assert_eq!(port.requests.len(), 1);
}

#[test]
fn first_fit_and_shared_cpu_residency_bound_request_admission() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.preview.fit_requested = true;
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(
        port.requests.is_empty(),
        "fit must qualify the model camera first"
    );
    assert!(!doc.trace.view.qualified);
    doc.preview.fit_requested = false;
    doc.set_trace_other_document_cpu_upper_bytes(u64::MAX);
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.len(), 1);
    assert_eq!(
        port.external.last(),
        Some(&u64::MAX),
        "other document residency reaches Host admission without overflow"
    );
}

#[test]
fn gaussian_keeps_raster_with_global_preference_enabled() {
    use cell_3d::gaussian::{GaussianCloud, GaussianSplat};
    let (mut ui, mut doc, mut port, asset) = fixture();
    let ModelPreviewData::Mesh { snapshot, .. } = port.mesh.as_ref() else {
        unreachable!()
    };
    let gaussian = GaussianCloud::new(
        vec![GaussianSplat {
            position: [0.; 3],
            scale: [0.1; 3],
            rotation_wxyz: [1., 0., 0., 0.],
            opacity: 1.,
            sh: [[0.; 3]; 16],
        }],
        0,
    )
    .unwrap();
    port.mesh = Arc::new(ModelPreviewData::Gaussian(Arc::new(
        crate::model_data::GaussianPreviewResource {
            project: snapshot.project,
            version: snapshot.root,
            cloud: Arc::new(gaussian),
        },
    )));
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.trace.preference_enabled);
    assert!(
        !doc.trace.view.enabled,
        "unsupported data must retain the raster encode path"
    );
    assert!(!doc.trace.view.qualified);
    assert!(port.requests.is_empty());
    assert_eq!(doc.viewport_mode(), "material");
    assert!(!select_mode(
        &mut doc,
        &mut ui,
        &mut port,
        asset,
        DisplayMode::Trace
    ));
    assert_eq!(doc.viewport_mode(), "material");
    assert!(!doc.trace.view.enabled);
    assert!(port.requests.is_empty());
}

#[test]
fn first_raster_fit_hands_off_exactly_one_sync_before_host_wake_takes_over() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.preview.fit_requested = true;
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(port.requests.is_empty());
    assert!(!doc.trace.resync_after_fit);
    // 与生产光栅编码前使用同一个判断入口。
    assert!(doc.trace.view.enabled && doc.preview.fit_requested);
    assert!(!doc.trace.resync_after_fit);
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = wakes.clone();
    doc.set_host_waker(Arc::new(move || {
        observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    // 模拟光栅适配同步完成，不伪造异步 GPU 回执。
    doc.notify_raster_fit_completed();
    doc.notify_raster_fit_completed();
    assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(doc.feedback_pending());
    assert!(
        doc.gpu_frame_demand().cpu_preparation_pending,
        "a synchronous fit must still cause the next Host/document synchronization"
    );
    assert!(doc.service_trace_view(&mut ui, &mut port, asset));
    assert_eq!(port.requests.len(), 1);
    assert!(!doc.trace.resync_after_fit);
    assert_eq!(
        doc.gpu_frame_demand(),
        eui_winit::FrameDemand::default(),
        "after requesting Host input, its completion waker must replace repeated CPU redraws"
    );
    assert!(!doc.preview.fit_requested);
    assert_eq!(doc.gpu_frame_demand(), eui_winit::FrameDemand::default());
    assert!(!doc.service_trace_view(&mut ui, &mut port, asset));
    assert!(!doc.trace.resync_after_fit);
    assert_eq!(doc.gpu_frame_demand(), eui_winit::FrameDemand::default());
}

#[test]
fn interactive_trace_keeps_controlled_material_depths_at_maximum_without_author_changes() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    let source = port.mesh.clone();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let parameters = &port
        .requests
        .last()
        .expect("automatic model trace request")
        .0;
    let trace = &parameters.trace;
    assert!(trace.max_bounces > 0);
    assert_eq!(trace.diffuse_bounces, trace.max_bounces);
    assert_eq!(trace.glossy_bounces, trace.max_bounces);
    assert_eq!(trace.roulette_start, trace.max_bounces);
    parameters.validate().unwrap();
    assert!(parameters.material_overrides.is_empty());
    assert!(Arc::ptr_eq(&source, &port.mesh));
    assert!(!port.can_modify_project());
}

#[test]
fn focus_cancel_and_zero_navigation_do_not_restart_trace_camera_job() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let count = port.requests.len();
    let (parameters, generation) = port.requests.last().unwrap().clone();
    let source = port.mesh.clone();
    for navigation in [
        ImageViewportAction::Activate(Vec2::new(25., 30.)),
        ImageViewportAction::Cancel,
        ImageViewportAction::PrimaryDrag(Vec2::ZERO),
        ImageViewportAction::SecondaryDrag(Vec2::ZERO),
        ImageViewportAction::Wheel(Vec2::ZERO),
    ] {
        let action = navigation.to_ui(doc.viewport);
        assert!(doc.action(&mut ui, &mut port, asset, &action).unwrap());
        assert_eq!(
            port.requests.len(),
            count,
            "{navigation:?} must not request a new camera"
        );
        assert_eq!(doc.trace.generation, generation);
        assert_eq!(doc.trace.parameters.as_ref(), Some(&parameters));
        assert!(Arc::ptr_eq(&source, &port.mesh));
    }
}

#[test]
fn paused_node_animation_traces_exact_selected_pose_and_playback_stays_raster() {
    use crate::model_data::ModelPreviewAnimation;
    use cell_3d::animation::{
        AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
    };
    let (mut ui, mut doc, mut port, asset) = fixture();
    let ModelPreviewData::Mesh { snapshot, .. } = port.mesh.as_ref() else {
        unreachable!()
    };
    let snapshot = snapshot.clone();
    let before_model = snapshot.models[&snapshot.root].clone();
    let node = before_model.nodes[0].id.clone();
    let clips = (0..2)
        .map(|index| {
            let clip = AnimationAsset {
                clip: AnimationClip {
                    name: format!("Piston travel {index}"),
                    duration: 2.,
                    tracks: vec![NodeAnimationTrack {
                        node: node.clone(),
                        translation: Some(AnimationChannel {
                            interpolation: Interpolation::Linear,
                            components: 3,
                            times: vec![0., 2.],
                            values: vec![0., 0., 0., 0., 2. + index as f64, 0.],
                            in_tangents: None,
                            out_tangents: None,
                        }),
                        rotation: None,
                        scale: None,
                    }],
                },
            };
            clip.validate().unwrap();
            ModelPreviewAnimation {
                version: ResourceVersion {
                    asset: SystemIdGenerator.generate(),
                    revision: SystemIdGenerator.generate(),
                },
                clip: Arc::new(clip),
            }
        })
        .collect::<Vec<_>>();
    let second_clip = clips[1].version;
    // 真实节点动画通道在定位时间处产生非静止姿态。
    assert_eq!(
        clips[1].clip.clip.tracks[0]
            .translation
            .as_ref()
            .unwrap()
            .sample(0.75)
            .unwrap(),
        vec![0., 1.125, 0.]
    );
    port.mesh = Arc::new(ModelPreviewData::Mesh {
        snapshot: snapshot.clone(),
        animations: clips,
    });
    let source = port.mesh.clone();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    doc.preview.fit_requested = false;
    use crate::model_controls::ModelControlAction::PlayClip;
    let clears_before_play = port.clears;
    assert!(doc.handle_control_action(&mut ui, PlayClip(1), &mut port, asset));
    assert!(doc.is_playing());
    assert!(!doc.trace.view.enabled);
    assert!(port.clears > clears_before_play);
    let requests = port.requests.len();
    for _ in 0..3 {
        doc.tick(0.25);
    }
    assert_eq!(port.requests.len(), requests);

    port.setting = Ok(Some(false));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.is_playing());
    assert!(!doc.trace.view.enabled);
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.is_playing());
    assert_eq!(doc.viewport_mode(), "material");
    assert!(!doc.trace.view.enabled);
    assert_eq!(port.requests.len(), requests);

    assert!(doc.handle_control_action(&mut ui, PlayClip(1), &mut port, asset));
    assert!(!doc.is_playing());
    assert_eq!(doc.viewport_mode(), "trace");
    assert!(doc.trace.view.enabled);
    assert_eq!(port.poses.last().unwrap().clip, Some(second_clip));
    assert_eq!(port.poses.last().unwrap().time, 0.75);
    assert!(Arc::ptr_eq(&source, &port.mesh));
    assert!(Arc::ptr_eq(&before_model, &snapshot.models[&snapshot.root]));
    assert!(!port.can_modify_project());
}

#[test]
fn surface_unavailability_preserves_sampling_policy() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    // 模拟 surface 即将不可用前已取得资格的生产者；
    // 检查其真实暂停控制无需创建 GPU job。
    doc.trace.view.qualified = true;
    doc.trace.view.producer.set_paused(false);
    let requests = port.requests.len();
    doc.suspend_gpu_preparation();
    assert!(!doc.trace.view.paused);
    assert!(
        !crate::trace_recipe_preview::tests::producer_paused(&doc.trace.view.producer),
        "temporary surface loss must not persistently pause a running producer"
    );
    // 下一可用 Host 轮次没有需要文档同步的输入变化，
    // 生产者仍须能在该次 encode 继续运行。
    assert!(!doc.service_trace_view(&mut ui, &mut port, asset));
    assert_eq!(port.requests.len(), requests);
    assert!(!crate::trace_recipe_preview::tests::producer_paused(
        &doc.trace.view.producer
    ));
}

#[test]
fn hiding_one_instance_refreshes_trace_and_restoring_all_keeps_original_source() {
    use crate::model_hierarchy::ModelHierarchyAction::ToggleVisibility;
    let (mut ui, mut doc, mut port, asset) = fixture();
    let ModelPreviewData::Mesh { snapshot, .. } = Arc::make_mut(&mut port.mesh) else {
        unreachable!()
    };
    let snapshot = Arc::make_mut(snapshot);
    let model = Arc::make_mut(snapshot.models.get_mut(&snapshot.root).unwrap());
    let first = model.nodes[0].id.clone();
    let mut other = model.nodes[0].clone();
    let second = cell_3d::asset::LocalId::new("second").unwrap();
    other.id = second.clone();
    model.nodes.push(other);
    doc.sync(&mut ui, &mut port, asset, true);
    doc.notify_raster_fit_completed();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let generation = port.requests.last().unwrap().1;
    assert!(doc.handle_hierarchy_action(ToggleVisibility(first.clone())));
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(
        *port.poses.last().unwrap().hidden_nodes,
        [first.clone()].into()
    );
    assert!(port.requests.last().unwrap().1 > generation);
    assert!(doc.handle_hierarchy_action(ToggleVisibility(second.clone())));
    let requests = port.requests.len();
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.all_meshes_hidden);
    assert_eq!(port.requests.len(), requests);
    assert!(doc.handle_hierarchy_action(ToggleVisibility(first)));
    assert!(doc.handle_hierarchy_action(ToggleVisibility(second)));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(!doc.all_meshes_hidden);
    assert!(port.poses.last().unwrap().hidden_nodes.is_empty());
    assert!(
        doc.hierarchy_model()
            .unwrap()
            .nodes
            .iter()
            .all(|node| node.mesh.is_some())
    );
}

fn select_mode(
    doc: &mut ModelDocument,
    ui: &mut DeclarativeUi,
    port: &mut Port,
    asset: AssetId,
    mode: DisplayMode,
) -> bool {
    let action = UiAction::new(doc.mode_switch, UiActionKind::SelectionChanged)
        .with_value(UiActionValue::Text(mode.key().into()));
    doc.action(ui, port, asset, &action) == Ok(true)
}

#[test]
fn viewport_trace_button_follows_global_preference() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    let segment_count = |ui: &DeclarativeUi, doc: &ModelDocument| {
        ui.runtime()
            .scene()
            .with_widget(doc.mode_switch, |w| {
                w.as_any()
                    .downcast_ref::<eui::SegmentedControl>()
                    .unwrap()
                    .segments()
                    .len()
            })
            .unwrap()
    };
    port.setting = Ok(Some(false));
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(segment_count(&ui, &doc), 3);
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(segment_count(&ui, &doc), 4);
    assert_eq!(doc.viewport_mode(), "trace");
    port.setting = Ok(Some(false));
    doc.sync(&mut ui, &mut port, asset, false);
    assert_eq!(segment_count(&ui, &doc), 3);
    assert_eq!(doc.viewport_mode(), "material");
    let control = doc.mount_workbench_mode_switch();
    assert_eq!(control.segments().len(), 3);
    assert_eq!(control.selected_index(), Some(2));
}

#[test]
fn explicit_trace_uses_view_only_qualification_and_each_raster_mode_retires_it() {
    use crate::model_controls::{CameraField, ModelControlAction};
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    for (mode, fov) in [
        (DisplayMode::Wire, 63.),
        (DisplayMode::Clay, 64.),
        (DisplayMode::Material, 65.),
    ] {
        assert!(select_mode(
            &mut doc,
            &mut ui,
            &mut port,
            asset,
            DisplayMode::Trace
        ));
        assert_eq!(doc.viewport_mode(), "trace");
        assert!(doc.trace.view.enabled);
        assert!(!port.can_modify_project());
        let requests = port.requests.len();
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::Camera(CameraField::Fov, fov),
            &mut port,
            asset,
        ));
        assert_eq!(port.requests.len(), requests + 1);
        let current = doc.trace_parameters(doc.trace.view_size.unwrap()).unwrap();
        assert!((current.camera.fov_y_degrees - fov).abs() < 0.01);
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::Camera(CameraField::Fov, fov),
            &mut port,
            asset,
        ));
        assert_eq!(port.requests.len(), requests + 1);
        let clears = port.clears;
        assert!(select_mode(&mut doc, &mut ui, &mut port, asset, mode));
        assert!(doc.trace.discard_image);
        assert!(!doc.trace.view.enabled);
        assert!(port.clears > clears);
        let requests = port.requests.len();
        port.setting = Ok(Some(true));
        doc.sync(&mut ui, &mut port, asset, true);
        assert_eq!(doc.viewport_mode(), mode.key());
        assert_eq!(port.requests.len(), requests);
    }
}

#[test]
fn global_preference_controls_manual_trace_and_retires_hidden_views() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    assert!(!select_mode(
        &mut doc,
        &mut ui,
        &mut port,
        asset,
        DisplayMode::Trace
    ));
    assert_eq!(doc.viewport_mode(), "material");
    assert!(port.requests.is_empty());

    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(select_mode(
        &mut doc,
        &mut ui,
        &mut port,
        asset,
        DisplayMode::Trace
    ));
    assert!(doc.trace.view.enabled);
    let requests = port.requests.len();

    port.setting = Ok(Some(false));
    doc.sync(&mut ui, &mut port, asset, false);
    assert!(!doc.trace.view.enabled);
    assert!(!doc.trace.view.qualified);
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(doc.viewport_mode(), "material");
    assert!(!select_mode(
        &mut doc,
        &mut ui,
        &mut port,
        asset,
        DisplayMode::Trace
    ));
    assert_eq!(port.requests.len(), requests);
}

#[test]
fn sampling_controls_pause_cancel_and_restart_under_the_global_preference() {
    use crate::model_controls::ModelControlAction::{TraceCancel, TracePause};
    let (mut ui, mut doc, mut port, asset) = fixture();
    assert!(!doc.handle_control_action(&mut ui, TracePause, &mut port, asset));
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.handle_control_action(&mut ui, TracePause, &mut port, asset));
    assert_eq!(doc.trace_feedback().status, "已暂停");
    assert!(doc.handle_control_action(&mut ui, TracePause, &mut port, asset));
    assert!(!doc.trace.view.paused);

    let requests = port.requests.len();
    let old_generation = port.requests.last().unwrap().1;
    let clears = port.clears;
    assert!(doc.handle_control_action(&mut ui, TraceCancel, &mut port, asset));
    assert_eq!(doc.trace_feedback().status, "已取消");
    assert!(port.clears > clears);
    assert!(!doc.trace.view.qualified);
    assert!(!doc.handle_control_action(&mut ui, TracePause, &mut port, asset));
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.len(), requests);
    assert!(doc.handle_control_action(&mut ui, TraceCancel, &mut port, asset));
    assert!(!doc.trace.view.cancelled);
    assert_eq!(port.requests.len(), requests + 1);
    assert!(port.requests.last().unwrap().1 > old_generation);
}

#[test]
fn selected_studio_rig_and_its_rotation_are_in_the_trace_request() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    for (index, rotation, intensity) in [
        (0, 0., 1.),
        (1, 0.6, 2.),
        (2, -0.25, 0.5),
        (7, 0., 1.),
        (8, 1., 4.),
        (9, -1., 0.7),
    ] {
        doc.controls.light = index;
        doc.environment_rotation = rotation;
        doc.environment_intensity = intensity;
        doc.sync_model_trace(&mut ui, &mut port, asset);
        let expected = crate::model_lighting::studio_recipe(index, rotation, intensity).unwrap();
        assert_eq!(
            port.requests.last().unwrap().0.lighting,
            RecipeLighting::Lights { recipe: expected }
        );
    }
}

#[test]
fn studio_fill_only_changes_the_second_panel_and_reset_keeps_the_rig() {
    use crate::model_controls::ModelControlAction as A;
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let defaults = port.requests.last().unwrap().0.clone();
    assert_eq!(defaults.trace.environment_intensity, 4.);
    assert_eq!(defaults.output.exposure_ev, 0.);
    for index in [0, 1, 2, 7, 8, 9] {
        assert!(doc.handle_control_action(&mut ui, A::Light(index), &mut port, asset));
        let before = port.requests.last().unwrap().0.clone();
        assert!(doc.handle_control_action(&mut ui, A::StudioFill(0.), &mut port, asset));
        let mut expected = before.clone();
        let RecipeLighting::Lights { recipe } = &mut expected.lighting else {
            panic!()
        };
        let StudioLight::Rectangle { radiance, .. } = &mut recipe.lights[1] else {
            panic!()
        };
        assert!(radiance.iter().all(|v| *v > 0.));
        *radiance = [0.; 3];
        assert_eq!(port.requests.last().unwrap().0, expected);
        for action in [
            A::Rotation(90.),
            A::Intensity(2.),
            A::Exposure(1.),
            A::ResetLighting,
        ] {
            assert!(doc.handle_control_action(&mut ui, action, &mut port, asset));
        }
        assert_eq!(doc.controls.light, index);
        assert_eq!(doc.controls.studio_fill, 1.);
        assert_eq!(doc.lighting_values(), (0., 0., 1.));
        assert_eq!(port.requests.last().unwrap().0, before);
    }
}

#[test]
fn stage_shape_and_color_changes_request_fresh_trace_samples() {
    use crate::model_controls::ModelControlAction;
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let mut generation = port.requests.last().unwrap().1;
    let color = math::Color32::from_rgb(203, 77, 25);
    for action in [
        ModelControlAction::Stage(1),
        ModelControlAction::Stage(2),
        ModelControlAction::Stage(3),
        ModelControlAction::StageParameter(crate::model_stage::StageField::WallDistance, 2.),
        ModelControlAction::ResetStage,
        ModelControlAction::StageColor(color),
        ModelControlAction::Stage(0),
    ] {
        assert!(doc.handle_control_action(&mut ui, action, &mut port, asset));
        let (parameters, next) = port.requests.last().unwrap();
        assert!(*next > generation);
        assert!(!doc.trace.view.qualified);
        assert_eq!(doc.trace_feedback().progress.0, 0);
        assert_eq!(
            parameters.stage,
            RecipeStage::Parts {
                recipe: doc
                    .controls
                    .stage_surface()
                    .recipe(doc.preview.rest_bounds()),
            }
        );
        generation = *next;
    }
}

#[test]
fn replacing_the_same_named_panorama_restarts_sampling_with_the_new_linear_pixels() {
    use crate::model_controls::ModelControlAction;
    use crate::model_lighting::ModelEnvironment;
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let first =
        ModelEnvironment::prepare(2, 1, vec![[8., 1., 0.], [0.2, 0.4, 1.]], &|| false).unwrap();
    let second =
        ModelEnvironment::prepare(2, 1, vec![[0.2, 0.4, 1.], [8., 1., 0.]], &|| false).unwrap();
    doc.apply_light_environment(
        &mut ui,
        &mut port,
        asset,
        6,
        Some("studio.hdr".into()),
        first.clone(),
    );
    let (first_parameters, first_generation) = port.requests.last().unwrap().clone();
    assert_eq!(
        first_parameters.trace.background,
        RecipeBackground::Environment
    );
    assert!(matches!(first_parameters.lighting, RecipeLighting::None));
    assert_eq!(
        port.panoramas.last(),
        Some(&Some(first.prepared().digest()))
    );
    doc.apply_light_environment(
        &mut ui,
        &mut port,
        asset,
        6,
        Some("studio.hdr".into()),
        second.clone(),
    );
    let (parameters, generation) = port.requests.last().unwrap();
    assert_eq!(*parameters, first_parameters);
    assert!(*generation > first_generation);
    assert_eq!(
        port.panoramas.last(),
        Some(&Some(second.prepared().digest()))
    );
    for action in [
        ModelControlAction::Rotation(90.),
        ModelControlAction::Intensity(0.75),
        ModelControlAction::Exposure(1.),
    ] {
        assert!(doc.handle_control_action(&mut ui, action, &mut port, asset));
    }
    let parameters = &port.requests.last().unwrap().0;
    assert_eq!(
        parameters.trace.environment_rotation_radians,
        -std::f32::consts::FRAC_PI_2
    );
    assert_eq!(parameters.trace.environment_intensity, 0.75);
    assert_eq!(parameters.output.exposure_ev, 0.);
    assert_eq!(doc.exposure, 1.);
}

#[test]
fn display_choice_stays_local_while_waiting_for_the_scene() {
    use crate::model_controls::ModelControlAction;
    use render::pathtrace::tracer::TraceDisplayProfile;
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(!doc.trace.view.qualified);
    let requests = port.requests.clone();
    assert!(!requests.is_empty());
    let generation = doc.trace.generation;
    assert_eq!(
        doc.controls.trace_display_profile(),
        TraceDisplayProfile::Filmic
    );
    assert!(doc.handle_control_action(
        &mut ui,
        ModelControlAction::TraceChoice(TraceField::FinalDenoise, 0),
        &mut port,
        asset,
    ));
    assert_eq!(port.requests, requests);
    assert_eq!(doc.trace.generation, generation);
    for (index, expected) in [
        (0, RecipeDisplayProfile::NarkowiczFit.into()),
        (1, RecipeDisplayProfile::LinearClamp.into()),
        (2, TraceDisplayProfile::Filmic),
    ] {
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::TraceChoice(TraceField::Display, index),
            &mut port,
            asset,
        ));
        assert_eq!(doc.controls.trace_display_profile(), expected);
        assert_eq!(port.requests, requests);
        assert_eq!(doc.trace.generation, generation);
    }
}

#[test]
fn trace_request_keeps_its_depth_when_bounces_change_before_handoff() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    use crate::model_controls::ModelControlAction::{TraceBounces, TraceChoice};
    for action in [
        TraceChoice(TraceField::Samples, 0),
        TraceChoice(TraceField::Scale, 0),
        TraceChoice(TraceField::Batch, 1),
        TraceChoice(TraceField::Display, 1),
        TraceChoice(TraceField::Sampling, 1),
        TraceChoice(TraceField::Normal, 1),
        TraceChoice(TraceField::Mask, 1),
        TraceChoice(TraceField::Diagnostic, 2),
        TraceChoice(TraceField::Background, 4),
    ] {
        assert!(doc.handle_control_action(&mut ui, action, &mut port, asset));
    }
    let submitted = port.requests.last().unwrap().clone();
    assert!(doc.handle_control_action(&mut ui, TraceBounces(3), &mut port, asset));
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.last().unwrap(), &submitted);
    assert_eq!(doc.trace.generation, submitted.1);
    let p = &submitted.0;
    assert_eq!(p.output.samples_per_pixel, 16);
    let size = doc.trace.view_size.unwrap();
    assert_eq!(
        p.output.size,
        [(size.x / 4.).round() as u32, (size.y / 4.).round() as u32]
    );
    assert_eq!(p.output.batch_pixels, 65_536);
    assert_eq!(p.output.display_profile, RecipeDisplayProfile::default());
    assert_eq!(
        doc.controls.trace_display_profile(),
        RecipeDisplayProfile::LinearClamp.into()
    );
    assert_eq!(p.output.denoise, RecipeDenoise::Off);
    assert_eq!(p.trace.sampling, RecipeSampling::Sobol4);
    assert_eq!(p.trace.normal_filter, RecipeNormalFilter::UnitMeanVmfGgx);
    assert_eq!(p.trace.mask_filter, RecipeMaskFilter::PrimaryBase);
    assert_eq!(p.trace.diagnostic, RecipeDiagnostic::Depth);
    assert_eq!(p.trace.background, RecipeBackground::Transparent);
    assert_eq!(p.trace.max_bounces, 6);
    let live = doc.trace_parameters(size).unwrap().trace;
    assert_eq!(live.max_bounces, 3);
    assert_eq!(live.diffuse_bounces, 3);
    assert_eq!(live.glossy_bounces, 3);
    assert_eq!(live.roulette_start, 3);
    assert_eq!(doc.trace_feedback().progress, (0, 16));
}

#[test]
fn host_qualification_size_remains_bounded_at_every_scale() {
    use crate::model_controls::ModelControlAction;
    let (_, mut doc, _, _) = fixture();
    for (index, expected) in [[256, 128], [512, 256], [666, 333], [1024, 512]]
        .into_iter()
        .enumerate()
    {
        doc.controls
            .apply(&ModelControlAction::TraceChoice(TraceField::Scale, index));
        let wide = doc.trace_parameters(Vec2::new(2000., 1000.)).unwrap();
        assert_eq!(wide.output.size, expected);
        assert_eq!(wide.camera.aspect_ratio, Some(2.));
        let tall = doc.trace_parameters(Vec2::new(1000., 2000.)).unwrap();
        assert_eq!(tall.output.size, [expected[1], expected[0]]);
        assert_eq!(tall.camera.aspect_ratio, Some(0.5));
    }
    let small = doc.trace_parameters(Vec2::new(320., 180.)).unwrap();
    assert_eq!(small.output.size, [320, 180]);
}

#[test]
fn model_sampling_and_denoise_controls_reuse_qualified_scene() {
    use crate::model_controls::ModelControlAction;
    use render::pathtrace::{
        GpuDenoiseMode,
        recipe_input::{camera_at, trace_settings_at},
    };

    let (mut ui, mut doc, mut port, asset) = fixture();
    // Defaults match three-gpu-pathtracer anti-noise baseline: Sobol+BlueNoise, GPU Standard denoise,
    // filter_glossy=0.5, clamp_indirect=10.0.
    assert_eq!(doc.controls.trace_denoise_mode(), GpuDenoiseMode::Standard);
    assert_eq!(doc.controls.trace_filter_glossy, 0.5);
    assert_eq!(doc.controls.trace_clamp_indirect(), 10.0);
    assert_eq!(doc.controls.trace_choice(TraceField::Sampling), 1);
    assert_eq!(doc.controls.trace_choice(TraceField::FinalDenoise), 1);

    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let (parameters, generation) = port.requests.last().unwrap().clone();
    assert_eq!(parameters.trace.sampling, RecipeSampling::Sobol4);
    assert_eq!(parameters.output.denoise, RecipeDenoise::Off);

    let mut handoff = crate::trace_recipe_preview::tests::fixture();
    handoff.key.candidate_generation = generation;
    handoff.key.version.asset = handoff.key.model.asset;
    handoff.camera =
        camera_at(&parameters, handoff.source_origin, handoff.prepared_origin).unwrap();
    handoff.settings =
        trace_settings_at(&parameters, handoff.source_origin, handoff.prepared_origin).unwrap();
    handoff.output = parameters.output.clone();
    Arc::make_mut(&mut handoff.definition).settings = ProjectRecipeSettings {
        camera: parameters.camera.clone(),
        trace: parameters.trace.clone(),
        output: parameters.output.clone(),
        stage: parameters.stage.clone(),
        lighting: parameters.lighting.clone(),
    };
    let data = Arc::new(
        crate::trace_recipe_data::TraceRecipePreviewData::new_from_host(handoff, Arc::new(()))
            .unwrap(),
    );
    port.trace_data = Some(data.clone());
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.trace.view.qualified);
    let request_count = port.requests.len();

    for (field, index) in [
        (TraceField::Samples, 0),
        (TraceField::Scale, 1),
        (TraceField::Scale, 3),
        (TraceField::Samples, 1),
    ] {
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::TraceChoice(field, index),
            &mut port,
            asset
        ));
        assert!(doc.trace.view.qualified);
        assert_eq!(doc.trace.generation, generation);
        assert_eq!(port.requests.len(), request_count);
        assert_eq!(
            doc.trace.view.producer.status().target_spp,
            doc.controls.trace_samples()
        );
        assert!(Arc::ptr_eq(
            doc.trace.view.producer.retained_inputs()[0],
            &data
        ));
    }

    for depth in [3, 3, 1, 32, 6] {
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::TraceBounces(depth),
            &mut port,
            asset
        ));
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.trace.view.qualified);
        assert_eq!(doc.trace.generation, generation);
        assert_eq!(port.requests.len(), request_count);
        assert!(Arc::ptr_eq(
            doc.trace.view.producer.retained_inputs()[0],
            &data
        ));
    }

    for index in [0, 1] {
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::TraceChoice(TraceField::FinalDenoise, index),
            &mut port,
            asset
        ));
        assert_eq!(doc.controls.trace_choice(TraceField::FinalDenoise), index);
        assert_eq!(doc.controls.trace_denoise_mode(), GpuDenoiseMode::Standard);
        assert_eq!(doc.trace.generation, generation);
        assert_eq!(
            doc.trace_parameters(doc.trace.view_size.unwrap()).unwrap(),
            parameters
        );
        assert!(Arc::ptr_eq(
            doc.trace.view.producer.retained_inputs()[0],
            &data
        ));
    }

    for (idx, expected) in [
        (0, GpuDenoiseMode::Off),
        (1, GpuDenoiseMode::Light),
        (2, GpuDenoiseMode::Standard),
        (3, GpuDenoiseMode::Strong),
    ] {
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::TraceChoice(TraceField::Denoise, idx),
            &mut port,
            asset
        ));
        let selected = doc.controls.trace_denoise_mode();
        let moving = if idx == 0 {
            GpuDenoiseMode::Off
        } else {
            GpuDenoiseMode::Light
        };
        assert_eq!(viewport_denoise(selected, true), moving);
        assert_eq!(viewport_denoise(selected, false), expected);
        assert_eq!(doc.controls.trace_denoise_mode(), expected);
    }
    assert!(doc.handle_control_action(
        &mut ui,
        ModelControlAction::TraceFilterGlossy(0.85),
        &mut port,
        asset
    ));
    assert!((doc.controls.trace_filter_glossy - 0.85).abs() < 1e-6);
    assert!(!doc.handle_control_action(
        &mut ui,
        ModelControlAction::TraceFilterGlossy(f32::NAN),
        &mut port,
        asset
    ));
    for (idx, expected) in [(0, 0.0), (1, 5.0), (2, 10.0), (3, 20.0)] {
        assert!(doc.handle_control_action(
            &mut ui,
            ModelControlAction::TraceChoice(TraceField::ClampIndirect, idx),
            &mut port,
            asset
        ));
        assert_eq!(doc.controls.trace_clamp_indirect(), expected);
    }
    assert_eq!(
        port.requests.len(),
        request_count,
        "Transient denoise/anti-noise tweaks must not re-request Host scene preparation"
    );
    assert_eq!(doc.trace.generation, generation);
    assert!(doc.trace.view.qualified);
}

#[test]
fn sky_keeps_the_last_complete_map_until_the_latest_parameters_are_ready() {
    use crate::model_controls::ModelControlAction as A;
    use crate::model_lighting::{ModelEnvironment, SKY_PRESET, SkyField, SkySettings};
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let change = A::Sky(SkyField::Elevation, 62.);
    assert!(!doc.handle_control_action(&mut ui, change, &mut port, asset));
    let default = ModelEnvironment::sky(SkySettings::default(), &|| false).unwrap();
    doc.apply_light_environment(&mut ui, &mut port, asset, SKY_PRESET, None, default.clone());
    let initial = port.requests.len();
    assert!(doc.handle_control_action(&mut ui, change, &mut port, asset));
    assert!(doc.sky_pending());
    let next = ModelEnvironment::sky(doc.controls.sky, &|| false).unwrap();
    assert_ne!(default.prepared().digest(), next.prepared().digest());
    doc.apply_light_environment(&mut ui, &mut port, asset, SKY_PRESET, None, default.clone());
    assert_eq!(port.requests.len(), initial);
    doc.apply_light_environment(&mut ui, &mut port, asset, SKY_PRESET, None, next.clone());
    assert!(!doc.sky_pending());
    assert_eq!(port.panoramas.last(), Some(&Some(next.prepared().digest())));
    assert!(doc.handle_control_action(&mut ui, A::ResetLighting, &mut port, asset));
    assert_eq!(doc.controls.sky, SkySettings::default());
    assert!(doc.sky_pending());
    doc.apply_light_environment(&mut ui, &mut port, asset, SKY_PRESET, None, default.clone());
    assert_eq!(
        port.panoramas.last(),
        Some(&Some(default.prepared().digest()))
    );
    assert!(!doc.sky_pending());
    assert!(ModelEnvironment::sky(doc.controls.sky, &|| true).is_err());
}

#[test]
fn model_sampling_tracks_physical_pixels_and_restores_the_selected_scale() {
    let bounds = Vec2::new(960., 600.);
    for (scale, expected) in [
        (1., [1920, 1200]),
        (0.65, [1248, 780]),
        (0.5, [960, 600]),
        (0.25, [480, 300]),
    ] {
        let viewport = |moving: bool| {
            ModelViewport::new(bounds, 2., 8192, scale, moving.then_some(262_144)).unwrap()
        };
        let still = viewport(false);
        assert_eq!(still.display, (1920, 1200));
        assert_eq!(still.sample, expected);
        let drag = viewport(true);
        assert_eq!(drag.display, still.display);
        assert!(drag.sample[0] * drag.sample[1] <= 262144);
        assert!(drag.sample[0] <= expected[0] / 2 && drag.sample[1] <= expected[1] / 2);
        assert_eq!(viewport(false), still);
    }
    assert_eq!(
        ModelViewport::new(bounds, 1.25, 8192, 1., None)
            .unwrap()
            .sample,
        [1200, 750]
    );
    assert_eq!(
        ModelViewport::new(Vec2::new(1280., 720.), 2., 8192, 1., None)
            .unwrap()
            .sample,
        [2560, 1440]
    );
    assert_eq!(
        ModelViewport::new(Vec2::new(3840., 2160.), 2., 8192, 1., None)
            .unwrap()
            .sample,
        [3840, 2160]
    );
    assert_eq!(
        ModelViewport::new(bounds, 2., 1024, 1., None)
            .unwrap()
            .sample,
        [1024, 640]
    );
    assert!(ModelViewport::new(Vec2::ZERO, 2., 8192, 1., None).is_none());
    assert!(ModelViewport::new(bounds, f32::NAN, 8192, 1., None).is_none());
}

#[test]
fn drag_sweep_respects_the_selected_batch_and_preserves_display_size() {
    for (batch, batches) in [(4_096u32, 4), (65_536, 1), (262_144, 1), (1_048_576, 1)] {
        let bounds = Vec2::new(824., 531.);
        let view = ModelViewport::new(bounds, 2., 8192, 1., Some(batch)).unwrap();
        let [w, h] = view.sample;
        assert_eq!(view.display, (1648, 1062));
        assert!((w * h).div_ceil(batch) <= batches);
        assert!((15_900..=131_072).contains(&(w * h)));
        assert!((w as f32 / h as f32 - 824. / 531.).abs() < 0.02);
        let settled = ModelViewport::new(bounds, 2., 8192, 1., None).unwrap();
        assert_eq!(settled.sample, [1648, 1062]);
    }
}
