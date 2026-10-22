//! CPU lifecycle regressions: a real static Mesh fixture, without claiming rendered pixels.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeMap;

struct Port {
    setting: Result<Option<bool>, String>,
    mesh: Arc<ModelPreviewData>,
    requests: Vec<(RenderRecipeParameters, u64)>,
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
    ) -> bool {
        self.requests.push((p.clone(), g));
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
    // Viewing is intentionally exercised through a read-only host.
    fn can_modify_project(&self) -> bool {
        false
    }
    fn has_pending_operation(&self) -> bool {
        false
    }
}
fn fixture() -> (DeclarativeUi, ModelDocument, Port, AssetId) {
    let m = crate::material_preview::geometry::cylinder();
    let snapshot = Arc::new(scene_editor::AssetResourceSnapshot {
        project: SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::new(1),
        root: m.model.version,
        kind: db::AssetKind::Model,
        effects: Default::default(),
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
        setting: Ok(Some(false)),
        mesh: Arc::new(ModelPreviewData::Mesh {
            snapshot,
            animations: vec![],
        }),
        requests: vec![],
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
    // GPU raster fit is independently covered by runtime acceptance; set its completed state.
    doc.sync(&mut ui, &mut port, asset, true);
    doc.preview.fit_requested = false;
    (ui, doc, port, asset)
}
fn press(
    ui: &mut DeclarativeUi,
    doc: &mut ModelDocument,
    port: &mut Port,
    asset: AssetId,
    index: usize,
) {
    let id = doc.trace.view.buttons[index];
    assert!(doc.action(ui, port, asset, &UiAction::new(id, UiActionKind::Activated)));
}
#[test]
fn project_setting_automatically_enables_readonly_model_and_pending_blocks_requests() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(port.requests.is_empty());
    assert!(!doc.trace.view.enabled);
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.trace.view.enabled);
    assert_eq!(port.requests.len(), 1);
    assert!(!port.external.is_empty());
    let p = &port.requests[0].0;
    assert!(p.output.size.iter().all(|v| *v > 0 && *v <= 512));
    p.validate().unwrap();
    port.setting = Ok(None);
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.len(), 1);
    assert!(!doc.trace.authorized);
    assert!(!doc.trace.view.qualified);
    press(&mut ui, &mut doc, &mut port, asset, 1);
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
fn navigation_requalifies_camera_and_hidden_tab_does_not_request() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    let (before, generation) = port.requests.last().unwrap().clone();
    let requests_before_navigation = port.requests.len();
    let action = ImageViewportAction::PrimaryDrag(Vec2::new(70., 20.)).to_ui(doc.viewport);
    assert!(doc.action(&mut ui, &mut port, asset, &action));
    assert!(!doc.trace.view.qualified);
    // The real document dispatcher does not sync read-only viewport navigation.
    // One semantic Orbit must itself request the fresh immutable Trace camera.
    assert_eq!(port.requests.len(), requests_before_navigation + 1);
    let (after, next) = port.requests.last().unwrap();
    assert_ne!(before.camera, after.camera);
    assert!(*next > generation);
    let requests = port.requests.len();
    doc.sync(&mut ui, &mut port, asset, false);
    assert_eq!(port.requests.len(), requests);
    assert!(!doc.action(&mut ui, &mut port, asset, &action));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(port.requests.len() > requests);
}
#[test]
fn cancel_requires_explicit_trace_restart_and_pause_is_disposable() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    let source = port.mesh.clone();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    press(&mut ui, &mut doc, &mut port, asset, 2);
    assert!(doc.trace.view.paused);
    press(&mut ui, &mut doc, &mut port, asset, 2);
    assert!(!doc.trace.view.paused);
    press(&mut ui, &mut doc, &mut port, asset, 3);
    assert!(doc.trace.view.cancelled);
    let requests = port.requests.len();
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.len(), requests);
    press(&mut ui, &mut doc, &mut port, asset, 1);
    assert!(!doc.trace.view.cancelled);
    assert!(port.requests.len() > requests);
    assert!(Arc::ptr_eq(&source, &port.mesh));
    assert!(!port.can_modify_project());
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
fn gaussian_project_opt_in_preserves_raster_and_disables_studio_light() {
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
    assert!(doc.trace.project_enabled);
    assert!(
        !doc.trace.view.enabled,
        "unsupported data must retain the raster encode path"
    );
    assert!(!doc.trace.view.qualified);
    assert!(port.requests.is_empty());
    assert!(doc.message.contains("暂不支持光追"));
    assert!(doc.message.contains("正在使用光栅预览"));
    assert!(
        !ui.runtime()
            .scene()
            .with_widget(doc.light, |widget| widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .is_enabled())
            .unwrap()
    );
    assert!(
        ui.runtime()
            .scene()
            .with_widget(doc.environment, |widget| widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .is_enabled())
            .unwrap()
    );
    // Explicitly selecting Trace on unsupported data also keeps the raster available.
    press(&mut ui, &mut doc, &mut port, asset, 1);
    assert!(!doc.trace.view.enabled);
    assert!(port.requests.is_empty());
    assert!(
        !ui.runtime()
            .scene()
            .with_widget(doc.light, |widget| widget
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .is_enabled())
            .unwrap()
    );
}

#[test]
fn first_raster_fit_hands_off_exactly_one_sync_before_host_wake_takes_over() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.preview.fit_requested = true;
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(port.requests.is_empty());
    assert!(!doc.trace.resync_after_fit);
    // This is the same production decision used before the raster encode path.
    assert!(doc.model_trace_needs_raster_fit());
    assert!(!doc.trace.resync_after_fit);
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = wakes.clone();
    doc.set_host_waker(Arc::new(move || {
        observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    // Simulate the synchronous Raster fit finishing, without an async GPU receipt.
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
    assert!(!doc.model_trace_needs_raster_fit());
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
        assert!(doc.action(&mut ui, &mut port, asset, &action));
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
    // This is a genuine node channel with a non-rest pose at the seeked time.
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
    let choose = UiAction::new(doc.clips, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("1".into())),
        },
    );
    assert!(doc.action(&mut ui, &mut port, asset, &choose));
    let seek = UiAction::new(doc.timeline, UiActionKind::ValueChanged)
        .with_value(UiActionValue::Number(0.375));
    assert!(doc.action(&mut ui, &mut port, asset, &seek));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(
        doc.trace.view.enabled,
        "an animation asset does not prohibit a paused pose"
    );
    assert!(!doc.is_playing());
    assert_eq!(port.poses.last().unwrap().clip, Some(second_clip));
    assert_eq!(port.poses.last().unwrap().time, 0.75);
    let generation = port.requests.last().unwrap().1;
    let clears_before_play = port.clears;
    let play = doc
        .commands
        .iter()
        .find(|(_, key)| *key == "play")
        .unwrap()
        .0;
    assert!(doc.action(
        &mut ui,
        &mut port,
        asset,
        &UiAction::new(play, UiActionKind::Activated)
    ));
    let requests = port.requests.len();
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.is_playing());
    assert!(!doc.trace.view.enabled);
    assert!(
        port.clears > clears_before_play,
        "playing withdraws the current pose input"
    );
    assert_eq!(port.requests.len(), requests);
    let clears = port.clears;
    doc.tick(&mut ui, 0.25);
    doc.sync(&mut ui, &mut port, asset, true);
    assert_eq!(port.requests.len(), requests);
    assert!(port.clears >= clears);
    assert!(doc.action(
        &mut ui,
        &mut port,
        asset,
        &UiAction::new(play, UiActionKind::Activated)
    ));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(!doc.is_playing());
    assert!(doc.trace.view.enabled);
    assert!(port.requests.last().unwrap().1 > generation);
    assert_eq!(port.poses.last().unwrap().clip, Some(second_clip));
    assert_eq!(port.poses.last().unwrap().time, 1.);
    // Explicit Trace while playing pauses playback and freezes that same exact pose.
    assert!(doc.action(
        &mut ui,
        &mut port,
        asset,
        &UiAction::new(play, UiActionKind::Activated)
    ));
    doc.sync(&mut ui, &mut port, asset, true);
    assert!(doc.is_playing());
    press(&mut ui, &mut doc, &mut port, asset, 1);
    assert!(!doc.is_playing());
    assert!(doc.trace.view.enabled);
    assert_eq!(port.poses.last().unwrap().time, 1.);
    assert!(Arc::ptr_eq(&source, &port.mesh));
    assert!(Arc::ptr_eq(&before_model, &snapshot.models[&snapshot.root]));
    assert!(!port.can_modify_project());
}

#[test]
fn surface_unavailability_preserves_sampling_and_explicit_user_pause_policy() {
    let (mut ui, mut doc, mut port, asset) = fixture();
    port.setting = Ok(Some(true));
    doc.sync(&mut ui, &mut port, asset, true);
    // Model the already qualified producer immediately before the surface is
    // unavailable. No GPU job is needed to inspect its real pause control.
    doc.trace.view.qualified = true;
    doc.trace.view.producer.set_paused(false);
    let requests = port.requests.len();
    doc.suspend_gpu_preparation();
    assert!(!doc.trace.view.paused);
    assert!(
        !crate::trace_recipe_preview::tests::producer_paused(&doc.trace.view.producer),
        "temporary surface loss must not persistently pause a running producer"
    );
    // The next available Host turn has no input change requiring a document
    // synchronization. Its producer must still be runnable on that encode.
    assert!(!doc.service_trace_view(&mut ui, &mut port, asset));
    assert_eq!(port.requests.len(), requests);
    assert!(!crate::trace_recipe_preview::tests::producer_paused(
        &doc.trace.view.producer
    ));

    press(&mut ui, &mut doc, &mut port, asset, 2);
    assert!(doc.trace.view.paused);
    assert!(crate::trace_recipe_preview::tests::producer_paused(
        &doc.trace.view.producer
    ));
    doc.suspend_gpu_preparation();
    assert!(!doc.service_trace_view(&mut ui, &mut port, asset));
    assert!(doc.trace.view.paused);
    assert!(
        crate::trace_recipe_preview::tests::producer_paused(&doc.trace.view.producer),
        "surface recovery must not resume an explicit user pause"
    );
}
