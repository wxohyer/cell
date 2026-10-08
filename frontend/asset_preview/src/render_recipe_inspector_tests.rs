use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectWorkingCopy};
struct Fixture {
    ui: DeclarativeUi,
    view: RenderRecipeInspector,
    author: ProjectAuthorDocument,
    lease: RecipeViewLease,
    models: Vec<RecipeAssetOption>,
    env: Vec<RecipeAssetOption>,
    options_generation: u64,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(851);
        let mut asset = RenderRecipeAsset::new();
        asset.settings.camera.origin = [f64::from_bits(0x43ab_cdef_1234_5678), 0., -0.];
        asset.settings.trace.seed = 31;
        asset.settings.output.batch_pixels = 4095;
        let author = ProjectAuthorDocument {
            project: ids.generate(),
            asset: ids.generate(),
            project_revision: ProjectRevision::new(7),
            saved_revision: Some(ids.generate()),
            document: ProjectWorkingCopy {
                domain: RENDER_RECIPE_SCHEMA.into(),
                revision: 3,
                bytes: Arc::new(asset.encode().unwrap()),
                dirty: false,
            },
            references: vec![],
        };
        let models = vec![RecipeAssetOption {
            reference: AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            },
            label: "产品模型".into(),
        }];
        let env = vec![RecipeAssetOption {
            reference: AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            },
            label: "摄影棚环境".into(),
        }];
        let ui = DeclarativeUi::new_with_theme(
            &format!("<TabView>{INSPECTOR_TEMPLATE}</TabView>"),
            INSPECTOR_STYLES,
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let view = RenderRecipeInspector::new(ui.output()).unwrap();
        let mut f = Self {
            ui,
            view,
            author,
            lease: RecipeViewLease {
                session_generation: 1,
                view_generation: 2,
            },
            models,
            env,
            options_generation: 1,
        };
        f.sync(true, false);
        f
    }
    fn sync(&mut self, writable: bool, pending: bool) {
        self.view
            .sync(
                &mut self.ui,
                Some(RecipeInspectorFrame {
                    project: self.author.project,
                    asset: self.author.asset,
                    project_revision: self.author.project_revision,
                    lease: self.lease,
                    author: Some(&self.author),
                    writable,
                    pending,
                    error: None,
                    models: &self.models,
                    environments: &self.env,
                    options_generation: self.options_generation,
                    capability: "当前尚未提供配方预览",
                }),
            )
            .unwrap();
    }
    fn id(&self, name: &str) -> WidgetId {
        self.view.control_id(name).unwrap()
    }
    fn action(
        &mut self,
        name: &str,
        kind: UiActionKind,
        value: UiActionValue,
    ) -> Option<RecipeInspectorDecision> {
        let id = self.id(name);
        self.view
            .action(&mut self.ui, &UiAction::new(id, kind).with_value(value))
    }
    fn change(&mut self, name: &str, value: f64) {
        assert_eq!(
            self.action(name, UiActionKind::EditStarted, UiActionValue::None),
            Some(RecipeInspectorDecision::Updated)
        );
        assert_eq!(
            self.action(
                name,
                UiActionKind::ValueChanged,
                UiActionValue::Number(value)
            ),
            Some(RecipeInspectorDecision::Updated)
        );
        assert_eq!(
            self.action(
                name,
                UiActionKind::EditConfirmed,
                UiActionValue::Number(value)
            ),
            Some(RecipeInspectorDecision::Updated)
        );
    }
    fn select(&mut self, name: &str, value: &str) {
        assert_eq!(
            self.action(
                name,
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(value.into()))
                }
            ),
            Some(RecipeInspectorDecision::Updated)
        );
    }
    fn apply(&mut self) -> RecipeApplyRequest {
        let Some(RecipeInspectorDecision::Apply(r)) =
            self.action("rr-apply", UiActionKind::Activated, UiActionValue::None)
        else {
            panic!("apply")
        };
        r
    }
}
#[test]
fn draft_combines_real_refs_complete_settings_presets_and_one_atomic_definition() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    let initial = RenderRecipeAsset::decode(&before.document.bytes).unwrap();
    f.select("rr-source", "asset-0");
    f.select("rr-environment", "asset-0");
    f.change("rr-exposure", 1.25);
    f.change("rr-origin-y", 0.12345678901234567);
    f.select("rr-stage", "preset:halo-stage");
    f.select("rr-lighting", "preset:product");
    let old = f.id("rr-exposure");
    let decoded = Arc::clone(&f.view.accepted.as_ref().unwrap().1);
    for _ in 0..100 {
        f.sync(true, false);
    }
    assert_eq!(f.id("rr-exposure"), old);
    assert!(Arc::ptr_eq(&decoded, &f.view.accepted.as_ref().unwrap().1));
    assert_eq!(f.author, before);
    let preview = f.view.preview_candidate().unwrap();
    assert_eq!(preview.kind, RecipeCandidateKind::Draft);
    assert_eq!(
        preview.definition.settings.camera.origin[1].to_bits(),
        0.12345678901234567f64.to_bits()
    );
    let r = f.apply();
    assert_eq!(r.options_generation, f.options_generation);
    assert_eq!(
        r.definition.source,
        RecipeSource::Model {
            model: f.models[0].reference
        }
    );
    assert_eq!(
        r.definition.environment,
        RecipeEnvironment::Texture {
            texture: f.env[0].reference,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance
        }
    );
    assert_eq!(
        r.definition.settings.trace.seed,
        initial.settings.trace.seed
    );
    assert_eq!(r.definition.settings.output.batch_pixels, 4095);
    assert_eq!(
        r.definition.settings.camera.origin[0].to_bits(),
        initial.settings.camera.origin[0].to_bits()
    );
    assert_eq!(
        r.definition.settings.camera.origin[2].to_bits(),
        (-0.0f64).to_bits()
    );
    let request = r
        .semantic_request(SequenceIdGenerator::new(852).generate())
        .unwrap();
    assert_eq!(request.operation.as_str(), "render_recipe.definition_set");
    assert_eq!(request.arguments.len(), 1);
    let adapter = RenderRecipeProjectAdapter::new();
    let applied = adapter
        .apply_action(
            f.author.asset,
            &f.author.document.bytes,
            f.author.document.revision,
            &request,
        )
        .unwrap();
    let got = RenderRecipeAsset::decode(&applied.bytes).unwrap();
    assert_eq!(got.definition(), r.definition);
    assert!(!applied.diff.changes.is_empty());
    assert_eq!(f.author, before);
    assert!(!f.view.cancel_draft(&mut f.ui));
    assert!(
        f.view
            .complete(r.version, r.lease, RecipeSubmissionResult::Applied)
    );
    assert!(f.view.preview_candidate().is_none());
    f.author.document.bytes = Arc::new(applied.bytes);
    f.author.document.revision += 1;
    f.author.project_revision = ProjectRevision::new(8);
    f.author.document.dirty = true;
    f.sync(true, false);
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        RecipeCandidateKind::Author
    );
}
#[test]
fn all_eight_presets_save_the_actual_stage_and_light_groups() {
    for &p in StagePreset::ALL {
        let mut f = Fixture::new();
        f.select("rr-stage", &format!("preset:{}", p.key()));
        assert_eq!(
            f.apply().definition.settings.stage,
            RecipeStage::Parts {
                recipe: StageRecipe::from_preset(p)
            }
        );
    }
    for &p in StudioPreset::ALL {
        let mut f = Fixture::new();
        f.select("rr-lighting", &format!("preset:{}", p.key()));
        assert_eq!(
            f.apply().definition.settings.lighting,
            RecipeLighting::Lights {
                recipe: StudioRecipe::from_preset(p)
            }
        );
    }
}
#[test]
fn cancel_rejection_busy_exit_and_retired_receipts_do_not_retry_or_write() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    f.change("rr-intensity", 3.);
    assert!(f.view.cancel_draft(&mut f.ui));
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        RecipeCandidateKind::Author
    );
    f.change("rr-intensity", 4.);
    let old = f.id("rr-apply");
    let r = f.apply();
    f.sync(true, true);
    let busy = f.id("rr-apply");
    assert_ne!(old, busy);
    assert!(f.view.complete(
        r.version,
        r.lease,
        RecipeSubmissionResult::Rejected("拒绝候选".into())
    ));
    f.sync(true, false);
    assert_eq!(
        f.view
            .preview_candidate()
            .unwrap()
            .definition
            .settings
            .trace
            .environment_intensity,
        4.
    );
    assert!(f.view.submitted.is_none());
    assert!(f.view.status_text().contains("拒绝"));
    assert_eq!(
        f.view
            .action(&mut f.ui, &UiAction::new(old, UiActionKind::Activated)),
        Some(RecipeInspectorDecision::Rejected)
    );
    assert!(f.view.submitted.is_none());
    let r2 = f.apply();
    f.lease.view_generation += 1;
    f.sync(true, false);
    assert!(f.view.draft.is_none());
    assert!(
        !f.view
            .complete(r2.version, r2.lease, RecipeSubmissionResult::Applied)
    );
    assert_eq!(f.author, before);
}
#[test]
fn version_permission_option_leases_and_illegal_values_retire_input() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    f.change("rr-exposure", 1.);
    let old = f.id("rr-exposure");
    f.sync(false, false);
    assert!(f.view.draft.is_none());
    assert_eq!(
        f.view
            .action(&mut f.ui, &UiAction::new(old, UiActionKind::EditStarted)),
        Some(RecipeInspectorDecision::Rejected)
    );
    f.sync(true, false);
    for (name, value) in [
        ("rr-intensity", -1.),
        ("rr-width", 0.),
        ("rr-spp", 1.5),
        ("rr-eye-x", f64::MAX),
        ("rr-origin-x", f64::NAN),
    ] {
        let id = f.id(name);
        f.view
            .action(&mut f.ui, &UiAction::new(id, UiActionKind::EditStarted));
        assert_eq!(
            f.view.action(
                &mut f.ui,
                &UiAction::new(id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Number(value))
            ),
            Some(RecipeInspectorDecision::Rejected)
        );
        f.view.cancel_draft(&mut f.ui);
    }
    f.change("rr-exposure", 2.);
    f.options_generation += 1;
    f.sync(true, false);
    assert!(f.view.draft.is_none());
    f.change("rr-exposure", 3.);
    f.author.project_revision = ProjectRevision::new(9);
    f.sync(true, false);
    assert!(f.view.draft.is_none());
    assert_eq!(f.author.document, before.document);
}
#[test]
fn current_custom_groups_and_nullable_optics_are_preserved() {
    let mut f = Fixture::new();
    let mut a = RenderRecipeAsset::decode(&f.author.document.bytes).unwrap();
    let mut stage = StageRecipe::from_preset(StagePreset::HaloStage);
    stage.preset = None;
    stage.parts[0].position[0] = 0.123456789012345;
    let mut light = StudioRecipe::from_preset(StudioPreset::Product);
    light.preset = None;
    light.intensity = 1.5;
    a.settings.stage = RecipeStage::Parts { recipe: stage };
    a.settings.lighting = RecipeLighting::Lights { recipe: light };
    f.author.document.bytes = Arc::new(a.encode().unwrap());
    f.sync(true, false);
    f.change("rr-exposure", 0.25);
    let r = f.apply();
    assert_eq!(r.definition.settings.stage, a.settings.stage);
    assert_eq!(r.definition.settings.lighting, a.settings.lighting);
    assert_eq!(r.definition.settings.camera.aspect_ratio, None);
    assert_eq!(r.definition.settings.camera.far, None);
}
#[test]
fn real_numeric_geometry_and_painted_digits_are_visible() {
    let mut f = Fixture::new();
    f.ui.runtime_mut()
        .scene_mut()
        .update(math::Vec2::new(320., 3000.), eui::UiInput::default());
    let font = f.ui.runtime().font_atlas();
    for (name, _) in NUMBERS {
        let id = f.id(&format!("rr-{name}"));
        let bounds =
            f.ui.runtime()
                .scene()
                .with_widget(id, |w| w.bounds())
                .unwrap();
        assert!(
            bounds.width() > 160. && bounds.height() >= 24.,
            "{name}: {bounds:?}"
        );
        let mut atlas = font.borrow_mut();
        let mut renderer = eui::Renderer::new(&mut atlas, None);
        f.ui.runtime()
            .scene()
            .with_widget(id, |w| renderer.render_widget(w))
            .unwrap();
        let mesh = renderer.into_mesh();
        assert!(
            mesh.glyphs.iter().any(|g| g.color.a() > 0
                && g.max.x.min(g.clip_max.x) > g.min.x.max(g.clip_min.x)
                && g.max.y.min(g.clip_max.y) > g.min.y.max(g.clip_min.y)),
            "{name} digits"
        );
    }
}
#[test]
fn unknown_write_keeps_confirmed_request_and_never_enables_retry() {
    let mut f = Fixture::new();
    f.change("rr-exposure", 1.);
    let r = f.apply();
    assert!(f.view.complete(
        r.version,
        r.lease,
        RecipeSubmissionResult::Unknown("正在恢复回执".into())
    ));
    f.sync(true, false);
    assert_eq!(f.view.submitted.as_ref(), Some(&r));
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        RecipeCandidateKind::Submitted
    );
    assert!(f.view.status_text().contains("尚未确认"));
    assert_eq!(
        f.action("rr-apply", UiActionKind::Activated, UiActionValue::None),
        Some(RecipeInspectorDecision::Rejected)
    );
    assert!(!f.view.cancel_draft(&mut f.ui));
    assert!(
        f.view
            .complete(r.version, r.lease, RecipeSubmissionResult::Applied)
    );
    assert!(f.view.preview_candidate().is_none());
}
#[test]
fn same_nullable_and_projection_selection_preserves_existing_values_and_noop_contract() {
    let mut f = Fixture::new();
    let mut a = RenderRecipeAsset::decode(&f.author.document.bytes).unwrap();
    a.settings.camera.far = Some(321.);
    a.settings.camera.aspect_ratio = Some(1.5);
    a.settings.camera.projection = RecipeProjection::Orthographic { half_height: 2.5 };
    f.author.document.bytes = Arc::new(a.encode().unwrap());
    f.sync(true, false);
    assert_eq!(
        f.action(
            "rr-far-enabled",
            UiActionKind::ValueChanged,
            UiActionValue::Bool(true)
        ),
        Some(RecipeInspectorDecision::Updated)
    );
    assert_eq!(
        f.action(
            "rr-aspect-enabled",
            UiActionKind::ValueChanged,
            UiActionValue::Bool(true)
        ),
        Some(RecipeInspectorDecision::Updated)
    );
    f.select("rr-projection", "orthographic");
    let r = f.apply();
    assert_eq!(r.definition, a.definition());
    let request = r
        .semantic_request(SequenceIdGenerator::new(861).generate())
        .unwrap();
    assert_eq!(
        RenderRecipeProjectAdapter::new()
            .apply_action(
                f.author.asset,
                &f.author.document.bytes,
                f.author.document.revision,
                &request
            )
            .unwrap_err()
            .message,
        RenderRecipeProjectAdapter::NO_CHANGE_MESSAGE
    );
}
#[test]
fn numeric_segment_cancel_restores_complete_definition_and_retires_candidate_generation() {
    let mut f = Fixture::new();
    f.select("rr-source", "asset-0");
    f.select("rr-environment", "asset-0");
    f.select("rr-stage", "preset:halo-stage");
    f.select("rr-lighting", "preset:product");
    let before = f.view.preview_candidate().unwrap().definition.clone();
    let authority = f.author.clone();
    let before_generation = f.view.preview_candidate().unwrap().generation;
    assert_eq!(
        f.action(
            "rr-exposure",
            UiActionKind::EditStarted,
            UiActionValue::None
        ),
        Some(RecipeInspectorDecision::Updated)
    );
    let begun_generation = f.view.preview_candidate().unwrap().generation;
    assert_ne!(before_generation, begun_generation);
    assert_eq!(
        f.action(
            "rr-exposure",
            UiActionKind::ValueChanged,
            UiActionValue::Number(2.)
        ),
        Some(RecipeInspectorDecision::Updated)
    );
    let update = f.view.preview_candidate().unwrap();
    let update_generation = update.generation;
    assert_ne!(update.definition, &before);
    assert_eq!(
        f.action(
            "rr-exposure",
            UiActionKind::EditCancelled,
            UiActionValue::None
        ),
        Some(RecipeInspectorDecision::Updated)
    );
    let cancelled = f.view.preview_candidate().unwrap();
    assert_eq!(cancelled.definition, &before);
    assert_ne!(cancelled.generation, update_generation);
    assert_eq!(f.author, authority);
    // Whole-Draft cancellation and phase transitions also retire derived candidates.
    let cancel_generation = cancelled.generation;
    assert!(f.view.cancel_draft(&mut f.ui));
    let author_generation = f.view.preview_candidate().unwrap().generation;
    assert_ne!(author_generation, cancel_generation);
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        RecipeCandidateKind::Author
    );
    f.change("rr-exposure", 1.);
    let draft_generation = f.view.preview_candidate().unwrap().generation;
    let r = f.apply();
    let submitted_generation = f.view.preview_candidate().unwrap().generation;
    assert_ne!(submitted_generation, draft_generation);
    assert!(f.view.complete(
        r.version,
        r.lease,
        RecipeSubmissionResult::Rejected("已拒绝".into())
    ));
    assert_ne!(
        f.view.preview_candidate().unwrap().generation,
        submitted_generation
    );
}
#[test]
fn selections_and_author_option_changes_advance_candidate_generation() {
    let mut f = Fixture::new();
    for (field, value) in [
        ("rr-source", "asset-0"),
        ("rr-environment", "asset-0"),
        ("rr-projection", "orthographic"),
        ("rr-stage", "preset:halo-stage"),
        ("rr-lighting", "preset:product"),
    ] {
        let old = f.view.preview_candidate().unwrap().generation;
        f.select(field, value);
        assert_ne!(f.view.preview_candidate().unwrap().generation, old);
    }
    for field in ["rr-far-enabled", "rr-aspect-enabled"] {
        let old = f.view.preview_candidate().unwrap().generation;
        assert_eq!(
            f.action(field, UiActionKind::ValueChanged, UiActionValue::Bool(true)),
            Some(RecipeInspectorDecision::Updated)
        );
        assert_ne!(f.view.preview_candidate().unwrap().generation, old);
    }
    let old = f.view.preview_candidate().unwrap().generation;
    f.options_generation += 1;
    f.sync(true, false);
    assert!(f.view.draft.is_none());
    assert_ne!(f.view.preview_candidate().unwrap().generation, old);
}

#[test]
fn opening_a_select_popup_does_not_report_invalid_selection_or_change_draft() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    let message = f.view.status_text().to_owned();
    for field in [
        "rr-source",
        "rr-environment",
        "rr-stage",
        "rr-lighting",
        "rr-projection",
    ] {
        assert_eq!(
            f.action(field, UiActionKind::Activated, UiActionValue::None),
            None
        );
        assert_eq!(
            f.action(
                field,
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    index: 0,
                    key: None
                }
            ),
            None
        );
    }
    assert_eq!(f.view.status_text(), message);
    assert!(f.view.draft.is_none());
    assert_eq!(f.author, before);
    assert_eq!(
        f.action(
            "rr-source",
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text("asset-999".into()))
            }
        ),
        Some(RecipeInspectorDecision::Rejected)
    );
}
