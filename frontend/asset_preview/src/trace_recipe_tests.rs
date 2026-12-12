//! CPU 结构/生命周期测试使用正式桥和准备入口，不依赖 App 或 Arena。
use super::*;

pub(crate) fn producer_paused(preview: &TraceRecipePreview) -> bool {
    preview.paused
}
use crate::{
    material_preview::geometry,
    render_recipe_data::{RecipePreviewBaseline, RecipePreviewEnvironmentKey},
    render_recipe_inspector::{RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease},
    trace_recipe_data::*,
};
use cell_3d::{asset::*, projection::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use render::{
    pathtrace::{
        input::TraceEnvironment,
        model_bridge::{ModelTraceBridgeOptions, plan_model_trace_input},
        prepare::prepare,
        recipe_input::{camera_at, trace_settings_at},
    },
    three_d::*,
};

#[test]
fn model_detail_fades_in_only_on_native_completed_sweeps() {
    let view = |scale, moving: bool| {
        ModelViewport::new(
            math::Vec2::splat(512.),
            2.,
            8192,
            scale,
            moving.then_some(262_144),
        )
        .unwrap()
    };
    let native = view(1., false);
    assert_eq!(native.detail_strength(0), 0.);
    assert_eq!(native.detail_strength(4), 0.);
    assert_eq!(native.detail_strength(10), 0.2);
    assert_eq!(native.detail_strength(16), 0.4);
    assert_eq!(native.detail_strength(1024), 0.4);
    assert_eq!(view(1., true).detail_strength(64), 0.);
    assert_eq!(view(0.65, false).detail_strength(64), 0.);
}

/// 测试中向正式桥提供真实验证几何和模型 owner 的资源源。
struct Source {
    geometry: geometry::PreviewGeometry,
    owner: Arc<ModelAsset>,
}
impl SceneRenderSource for Source {
    fn model_owner(&self, v: ResourceVersion) -> Option<SourceModelOwner> {
        (v == self.geometry.model.version).then(|| SourceModelOwner::Plain(self.owner.clone()))
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        (v == self.geometry.model.version).then_some(self.owner.as_ref())
    }
    fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
        None
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
        None
    }
    fn decoded_primitive(&self, k: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        (k.model == self.geometry.model.version)
            .then(|| self.geometry.verified.get(&k.primitive).cloned())
            .flatten()
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        panic!("bridge must use sealed primitives")
    }
}
pub(crate) fn fixture() -> TraceRecipeHostInput {
    let geometry = geometry::cylinder();
    let source = Source {
        owner: Arc::new(geometry.model.document.clone()),
        geometry,
    };
    let mut ids = SequenceIdGenerator::new(331842);
    let mut definition = cell_3d::render_recipe::AuthorRecipeDefinition {
        source: cell_3d::render_recipe::RecipeSource::Model {
            model: AssetRef {
                asset: source.geometry.model.version.asset,
                revision: Some(source.geometry.model.version.revision),
            },
        },
        environment: cell_3d::render_recipe::RecipeEnvironment::Builtin {
            profile: cell_3d::render_recipe::RecipeBuiltinEnvironment::NeutralStudio,
        },
        settings: Default::default(),
    };
    definition.settings.output.size = [32, 32];
    definition.settings.output.samples_per_pixel = 2;
    definition.settings.output.batch_pixels = 512;
    let parameters = definition.settings.parameters();
    let b = [0.; 3];
    let camera = camera_at(&parameters, b, [0.; 3]).unwrap();
    let plan = plan_model_trace_input(
        source.geometry.model.version,
        &source,
        ModelTraceBridgeOptions::default(),
        &|| false,
    )
    .unwrap();
    let amount = plan.forecast().managed_copy_peak_bytes;
    let configured = Arc::new(
        plan.build(amount, &|| false)
            .unwrap()
            .configure(camera, TraceEnvironment::default()),
    );
    let prepared = Arc::new(prepare(configured.scene()).unwrap());
    let p = prepared.origin();
    TraceRecipeHostInput {
        key: RecipePreviewKey {
            baseline: RecipePreviewBaseline {
                author_cursor: None,
                saved_revision: Some(ids.generate()),
                dirty: false,
                content_hash: db::BlobId::for_bytes(b"test authorized recipe"),
            },
            version: RecipeAuthorVersion {
                project: ids.generate(),
                asset: ids.generate(),
                project_revision: cell_project::ProjectRevision::INITIAL,
                author_revision: 1,
            },
            lease: RecipeViewLease {
                session_generation: 1,
                view_generation: 1,
            },
            options_generation: 1,
            candidate_generation: 1,
            kind: RecipeCandidateKind::Author,
            model: configured.model(),
            environment: RecipePreviewEnvironmentKey::BuiltinNeutral,
        },
        camera: camera_at(&parameters, b, p).unwrap(),
        settings: trace_settings_at(&parameters, b, p).unwrap(),
        output: parameters.output,
        definition: Arc::new(definition),
        configured,
        prepared,
        source_origin: b,
        prepared_origin: p,
        retained_cpu_upper_bytes: 16 * 1024 * 1024,
        additional_old_trace_cpu_bytes: 0,
    }
}
pub(crate) fn changed(
    base: &TraceRecipePreviewData,
    change: impl FnOnce(&mut cell_3d::render_recipe::AuthorRecipeDefinition),
) -> TraceRecipeHostInput {
    let mut definition = base.definition().as_ref().clone();
    change(&mut definition);
    let parameters = definition.settings.parameters();
    let mut key = base.key().clone();
    key.candidate_generation += 1;
    TraceRecipeHostInput {
        key,
        definition: Arc::new(definition),
        configured: base.configured().clone(),
        prepared: base.prepared().clone(),
        source_origin: base.source_origin(),
        prepared_origin: base.prepared_origin(),
        camera: camera_at(&parameters, base.source_origin(), base.prepared_origin()).unwrap(),
        settings: trace_settings_at(&parameters, base.source_origin(), base.prepared_origin())
            .unwrap(),
        output: parameters.output,
        retained_cpu_upper_bytes: base.retained_cpu_upper_bytes(),
        additional_old_trace_cpu_bytes: base.retained_cpu_upper_bytes()
            - base.retained_owned_cpu_upper_bytes(),
    }
}
#[test]
fn only_deep_model_previews_use_conservative_roulette() {
    let preview = TraceRecipePreview::default();
    let source = TraceRecipePreviewData::new_from_host(fixture(), Arc::new(())).unwrap();
    for depth in [1, 2, 3, 4, 6, 32] {
        let mut input = changed(&source, |definition| {
            let trace = &mut definition.settings.trace;
            trace.max_bounces = depth;
            trace.diffuse_bounces = depth;
            trace.glossy_bounces = depth;
            trace.roulette_start = depth;
        });
        input.key.version.asset = input.key.model.asset;
        let original = input.settings;
        let model = TraceRecipePreviewData::new_from_host(input, Arc::new(())).unwrap();
        let mut expected = original;
        expected.hide_rect_lights_from_camera = true;
        expected.adaptive_background = true;
        if depth > 3 {
            expected.roulette_start = 2;
            expected.conservative_roulette = true;
        }
        assert_eq!(preview.effective_settings(&model), expected);
        assert_eq!(model.settings(), original);
    }
    let authored = changed(&source, |definition| {
        definition.settings.trace.roulette_start = 1;
    });
    let recipe = TraceRecipePreviewData::new_from_host(authored, Arc::new(())).unwrap();
    assert_eq!(preview.effective_settings(&recipe), recipe.settings());
    assert!(!recipe.settings().conservative_roulette);
    assert!(!recipe.settings().adaptive_background);
}

#[test]
fn handoff_rejects_key_frame_params_and_exposes_denoise_capability() {
    let mut bad = fixture();
    bad.prepared_origin[0] += 1.;
    assert!(TraceRecipePreviewData::new_from_host(bad, Arc::new(())).is_err());
    let mut bad = fixture();
    bad.key.model.revision = SequenceIdGenerator::new(31999).generate();
    assert!(TraceRecipePreviewData::new_from_host(bad, Arc::new(())).is_err());
    let mut bad = fixture();
    bad.key.environment = RecipePreviewEnvironmentKey::Black;
    assert!(TraceRecipePreviewData::new_from_host(bad, Arc::new(())).is_err());
    let mut bad = fixture();
    bad.settings.seed = 12;
    assert!(TraceRecipePreviewData::new_from_host(bad, Arc::new(())).is_err());
    let base = TraceRecipePreviewData::new_from_host(fixture(), Arc::new(())).unwrap();
    base.capability().unwrap();
    let oidn = TraceRecipePreviewData::new_from_host(
        changed(&base, |d| {
            d.settings.output.denoise = cell_3d::render_recipe::RecipeDenoise::Oidn
        }),
        Arc::new(()),
    )
    .unwrap();
    assert!(oidn.capability().is_err());
}
#[test]
fn interest_reuses_phase_for_small_changes_and_rejects_same_key_changed_definition() {
    let base = Arc::new(TraceRecipePreviewData::new_from_host(fixture(), Arc::new(())).unwrap());
    let mut interest = TraceRecipeInterest::default();
    assert_eq!(
        interest.set_data(Some(base.clone())).unwrap(),
        TraceRecipeChange::NewSource
    );
    assert_eq!(
        interest.set_data(Some(base.clone())).unwrap(),
        TraceRecipeChange::Unchanged
    );
    let display = Arc::new(
        TraceRecipePreviewData::new_from_host(
            changed(&base, |d| {
                d.settings.output.exposure_ev = 2.;
                d.settings.output.samples_per_pixel = 8;
            }),
            Arc::new(()),
        )
        .unwrap(),
    );
    assert!(Arc::ptr_eq(base.prepared(), display.prepared()));
    assert_eq!(
        interest.set_data(Some(display.clone())).unwrap(),
        TraceRecipeChange::DisplayOnly
    );
    let camera = Arc::new(
        TraceRecipePreviewData::new_from_host(
            changed(&display, |d| d.settings.camera.position[0] += 1.),
            Arc::new(()),
        )
        .unwrap(),
    );
    assert_eq!(
        interest.set_data(Some(camera.clone())).unwrap(),
        TraceRecipeChange::SamplingView
    );
    let mut wrong = changed(&camera, |d| d.settings.output.exposure_ev = 3.);
    wrong.key = camera.key().clone();
    assert!(
        interest
            .set_data(Some(Arc::new(
                TraceRecipePreviewData::new_from_host(wrong, Arc::new(())).unwrap()
            )))
            .is_err()
    );
    assert!(interest.data().is_none());
    let mut cold = changed(&base, |_| {});
    cold.key.lease.view_generation += 1;
    assert_eq!(
        interest
            .set_data(Some(Arc::new(
                TraceRecipePreviewData::new_from_host(cold, Arc::new(())).unwrap()
            )))
            .unwrap(),
        TraceRecipeChange::NewSource
    );
    assert_eq!(interest.set_data(None).unwrap(), TraceRecipeChange::Cleared);
}
#[test]
fn producer_cpu_lifecycle_retains_authorized_input_and_rejects_unsupported() {
    let mut preview = TraceRecipePreview::default();
    assert_eq!(preview.status().state, TraceRecipeState::Empty);
    assert!(preview.retained_inputs().is_empty());
    let base = Arc::new(TraceRecipePreviewData::new_from_host(fixture(), Arc::new(())).unwrap());
    preview.set_data(Some(base.clone())).unwrap();
    assert_eq!(preview.status().state, TraceRecipeState::WaitingAdmission);
    assert_eq!(preview.status().desired.as_ref(), Some(base.key()));
    assert_eq!(preview.retained_inputs().len(), 1);
    assert!(!preview.needs_encode());
    preview.set_paused(true);
    preview.cancel();
    assert_eq!(preview.status().state, TraceRecipeState::Cancelled);
    assert!(!preview.needs_encode());
    assert!(!preview.has_retiring_work());
    preview.set_data(None).unwrap();
    assert_eq!(preview.status().state, TraceRecipeState::Empty);
    assert!(preview.retained_inputs().is_empty());
    let oidn = Arc::new(
        TraceRecipePreviewData::new_from_host(
            changed(&base, |d| {
                d.settings.output.denoise = cell_3d::render_recipe::RecipeDenoise::Oidn
            }),
            Arc::new(()),
        )
        .unwrap(),
    );
    assert!(preview.set_data(Some(oidn)).is_err());
    assert_eq!(preview.status().state, TraceRecipeState::Failed);
    assert!(preview.status().presented.is_none());
    preview.set_data(Some(base)).unwrap();
    assert_eq!(preview.status().state, TraceRecipeState::WaitingAdmission);
    preview.invalidate("authorization revoked");
    assert!(preview.retained_inputs().is_empty());
    assert!(preview.status().desired.is_none());
    assert_eq!(
        preview.status().error.as_deref(),
        Some("authorization revoked")
    );
}
#[test]
fn identity_and_signed_origin_changes_are_not_reused() {
    let base = Arc::new(TraceRecipePreviewData::new_from_host(fixture(), Arc::new(())).unwrap());
    for field in 0..5 {
        let mut input = changed(&base, |_| {});
        match field {
            0 => input.key.lease.session_generation += 1,
            1 => input.key.version.author_revision += 1,
            2 => input.key.baseline.dirty = !input.key.baseline.dirty,
            3 => input.key.version.project = SequenceIdGenerator::new(93421).generate(),
            _ => input.prepared = Arc::new(prepare(input.configured.scene()).unwrap()),
        }
        let next = Arc::new(TraceRecipePreviewData::new_from_host(input, Arc::new(())).unwrap());
        let mut interest = TraceRecipeInterest::default();
        interest.set_data(Some(base.clone())).unwrap();
        assert_eq!(
            interest.set_data(Some(next)).unwrap(),
            TraceRecipeChange::NewSource
        );
    }
    let mut input = changed(&base, |d| d.settings.camera.origin[0] = -0.);
    input.key = base.key().clone();
    let next = Arc::new(TraceRecipePreviewData::new_from_host(input, Arc::new(())).unwrap());
    let mut interest = TraceRecipeInterest::default();
    interest.set_data(Some(base)).unwrap();
    assert!(interest.set_data(Some(next)).is_err());
    assert!(interest.data().is_none());
}
#[test]
fn retirement_waits_for_valid_receipts_but_terminal_budget_invalidity_unblocks() {
    let budget = render::core::resource_budget::DeviceBudget::new(421, Default::default());
    assert!(retirement_drained(budget.is_valid(), false, false));
    for (pending, publication) in [(true, false), (false, true), (true, true)] {
        assert!(!retirement_drained(budget.is_valid(), pending, publication));
    }
    budget.invalidate();
    for (pending, publication) in [(false, false), (true, false), (false, true), (true, true)] {
        assert!(retirement_drained(budget.is_valid(), pending, publication));
    }
}
#[test]
fn publication_slots_retain_exact_pending_owner_across_later_working_changes() {
    let a = Arc::new(TraceRecipePreviewData::new_from_host(fixture(), Arc::new(())).unwrap());
    let b = Arc::new(
        TraceRecipePreviewData::new_from_host(
            changed(&a, |d| d.settings.camera.position[0] += 0.5),
            Arc::new(()),
        )
        .unwrap(),
    );
    let c = Arc::new(
        TraceRecipePreviewData::new_from_host(
            changed(&b, |d| d.settings.camera.position[0] += 0.5),
            Arc::new(()),
        )
        .unwrap(),
    );
    let b_weak = Arc::downgrade(&b);
    let b_key = b.key().clone();
    let mut owners = PublicationOwners::new(1, a.clone());
    owners.encoded(true);
    owners.retire(false, Some(1));
    assert!(Arc::ptr_eq(&owners.front.as_ref().unwrap().1, &a));
    owners.working = (2, b);
    owners.encoded(true);
    owners.working = (3, c.clone());
    owners.encoded(true); // 不能用 C 覆盖唯一在途 owner
    owners.retire(true, Some(1));
    assert_eq!(owners.pending.as_ref().unwrap().1.key(), &b_key);
    owners.retire(false, Some(2));
    assert_eq!(owners.front.as_ref().unwrap().1.key(), &b_key);
    assert_eq!(owners.working.1.key(), c.key());
    assert!(b_weak.upgrade().is_some());
    owners.encoded(true);
    owners.retire(false, Some(3));
    assert!(b_weak.upgrade().is_none());
    assert!(Arc::ptr_eq(&owners.front.as_ref().unwrap().1, &c));
    // 丢弃的回执不能覆盖已接受的 front 图。
    owners.working = (4, a);
    owners.encoded(true);
    owners.retire(false, Some(3));
    assert_eq!(owners.front.as_ref().unwrap().0, 3);
    assert!(owners.pending.is_none());
}
#[test]
fn completed_partial_batch_wakes_next_encode_once_without_idle_need_spin() {
    let mut awaiting = true;
    assert!(!batch_ready_once(&mut awaiting, true, false));
    assert!(awaiting);
    assert!(batch_ready_once(&mut awaiting, false, true));
    assert!(!awaiting);
    for _ in 0..4 {
        assert!(!batch_ready_once(&mut awaiting, false, true));
    }
    awaiting = true;
    assert!(!batch_ready_once(&mut awaiting, false, false));
    assert!(
        !awaiting,
        "paused or completed receipt retires without another batch"
    );
}

#[test]
fn explicit_lights_handoff_keeps_host_authority_and_checks_scratch_before_clone() {
    use cell_3d::render_recipe::{RecipeLighting, StudioLight, StudioRecipe};
    let base = TraceRecipePreviewData::new_from_host(fixture(), Arc::new(())).unwrap();
    let make = || {
        changed(&base, |d| {
            d.settings.lighting = RecipeLighting::Lights {
                recipe: StudioRecipe {
                    preset: None,
                    enabled: false,
                    include_source_lights: false,
                    intensity: 1.,
                    lights: vec![StudioLight::Directional {
                        direction: [0., -1., 0.],
                        radiance: [1.; 3],
                    }],
                },
            };
        })
    };
    let dto = TraceRecipePreviewData::new_from_host(make(), Arc::new(())).unwrap();
    assert!(matches!(
        dto.definition().settings.lighting,
        RecipeLighting::Lights { .. }
    ));
    let mut too_small = make();
    too_small.retained_cpu_upper_bytes = 1;
    too_small.additional_old_trace_cpu_bytes = 0;
    assert!(
        TraceRecipePreviewData::new_from_host(too_small, Arc::new(()))
            .err()
            .unwrap()
            .contains("参数临时复制超过 Host CPU 上界")
    );
    let mut oversized = make();
    let d = Arc::make_mut(&mut oversized.definition);
    let RecipeLighting::Lights { recipe } = &mut d.settings.lighting else {
        panic!()
    };
    recipe.lights = vec![recipe.lights[0].clone(); 33];
    assert!(TraceRecipePreviewData::new_from_host(oversized, Arc::new(())).is_err());
    assert!(base.configured().scene().lights.is_empty());
}
