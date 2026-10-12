use super::*;
use cell_3d::asset::{AlphaMode, MaterialAsset};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectWorkingCopy};

#[test]
fn unknown_submission_stays_locked_until_original_host_resolves_it() {
    let mut fixture = Fixture::new();
    fixture.change("ma-author-metallic", 0.8);
    let submitted = fixture.apply();
    assert!(fixture.view.complete(
        submitted.version,
        MaterialSubmissionResult::Unknown("receipt unavailable".into())
    ));
    fixture.sync(true, false);
    assert_eq!(fixture.view.submitted.as_ref(), Some(&submitted));
    assert!(fixture.view.status_text().contains("结果未知"));
    assert!(!fixture.view.cancel_draft(&mut fixture.ui));
    let apply = fixture.id("ma-author-apply");
    let cancel = fixture.id("ma-author-cancel");
    for id in [apply, cancel] {
        assert_eq!(
            fixture.action(id, UiActionKind::Activated, UiActionValue::None),
            Some(MaterialInspectorDecision::Rejected)
        );
        assert_eq!(fixture.view.submitted.as_ref(), Some(&submitted));
    }
    assert!(
        fixture
            .view
            .complete(submitted.version, MaterialSubmissionResult::Applied)
    );
    assert!(fixture.view.submitted.is_none());
    assert!(fixture.view.awaiting_author);
}

struct Fixture {
    ui: DeclarativeUi,
    view: MaterialInspector,
    author: ProjectAuthorDocument,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(402042);
        let material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0.123456789012345, 0.31, 0.4, 0.9],
                metallic: 0.3,
                roughness: 0.5,
                emissive: [20., 0.123456789012345, 0.],
                normal_scale: 2.,
                occlusion_strength: 0.6,
                extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
            },
            alpha: AlphaMode::Blend,
            double_sided: true,
            textures: vec![],
        };
        let author = ProjectAuthorDocument {
            project: ids.generate(),
            asset: ids.generate(),
            project_revision: ProjectRevision::new(7),
            saved_revision: Some(ids.generate()),
            document: ProjectWorkingCopy {
                domain: "cell.resource3d".into(),
                revision: 3,
                bytes: Arc::new(
                    AssetDocument::new(AssetData::Material(material))
                        .encode()
                        .unwrap(),
                )
                .into(),
                dirty: false,
            },
            references: vec![],
        };
        let ui = DeclarativeUi::new_with_theme(
            &format!("<TabView>{INSPECTOR_TEMPLATE}</TabView>"),
            INSPECTOR_STYLES,
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let view = MaterialInspector::new(ui.output()).unwrap();
        let mut fixture = Self { ui, view, author };
        fixture.sync(true, false);
        fixture
    }
    fn sync(&mut self, writable: bool, pending: bool) {
        self.view
            .sync(
                &mut self.ui,
                Some(MaterialInspectorFrame {
                    project: self.author.project,
                    asset: self.author.asset,
                    project_revision: self.author.project_revision,
                    author: Some(&self.author),
                    writable,
                    pending,
                    error: None,
                }),
            )
            .unwrap();
    }
    fn id(&self, name: &str) -> WidgetId {
        self.view.control_id(name).unwrap()
    }
    fn action(
        &mut self,
        id: WidgetId,
        kind: UiActionKind,
        value: UiActionValue,
    ) -> Option<MaterialInspectorDecision> {
        self.view
            .action(&mut self.ui, &UiAction::new(id, kind).with_value(value))
    }
    fn change(&mut self, field: &str, value: f64) {
        let id = self.id(field);
        assert_eq!(
            self.action(id, UiActionKind::EditStarted, UiActionValue::None),
            Some(MaterialInspectorDecision::Updated)
        );
        assert_eq!(
            self.action(id, UiActionKind::ValueChanged, UiActionValue::Number(value)),
            Some(MaterialInspectorDecision::Updated)
        );
        assert_eq!(
            self.action(
                id,
                UiActionKind::EditConfirmed,
                UiActionValue::Number(value)
            ),
            Some(MaterialInspectorDecision::Updated)
        );
    }
    fn apply(&mut self) -> MaterialApplyRequest {
        let id = self.id("ma-author-apply");
        let Some(MaterialInspectorDecision::Apply(request)) =
            self.action(id, UiActionKind::Activated, UiActionValue::None)
        else {
            panic!("Apply must produce one frozen request")
        };
        *request
    }
}
#[test]
fn draft_updates_cancel_and_apply_preserve_authority_f64_and_use_the_headless_schema() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    let input = f.id("ma-author-metallic");
    f.action(input, UiActionKind::EditStarted, UiActionValue::None);
    for n in 0..100 {
        f.action(
            input,
            UiActionKind::ValueChanged,
            UiActionValue::Number(n as f64 / 100.),
        );
        f.sync(true, false);
        assert_eq!(f.author, before);
    }
    f.action(
        input,
        UiActionKind::EditConfirmed,
        UiActionValue::Number(0.99),
    );
    let cancel = f.id("ma-author-cancel");
    assert_eq!(
        f.action(cancel, UiActionKind::Activated, UiActionValue::None),
        Some(MaterialInspectorDecision::Cancelled)
    );
    assert!(f.view.draft.is_none());
    assert_eq!(f.author, before);
    f.change("ma-author-roughness", 0.987654321012345);
    let request = f.apply();
    assert_eq!(f.author, before);
    assert_eq!(request.version.project, before.project);
    assert_eq!(request.version.asset, before.asset);
    assert_eq!(request.version.project_revision, before.project_revision);
    assert_eq!(request.version.author_revision, before.document.revision);
    let semantic = request
        .semantic_request(SequenceIdGenerator::new(402124).generate())
        .unwrap();
    assert_eq!(
        semantic.target,
        ThreeDResourceAdapter::material_root_ref(before.asset)
    );
    let applied = ThreeDResourceAdapter::new()
        .apply_action(
            before.asset,
            &before.document.bytes,
            before.document.revision,
            &semantic,
        )
        .unwrap();
    let doc = AssetDocument::decode(&applied.bytes).unwrap();
    let AssetData::Material(material) = doc.data else {
        panic!()
    };
    let MaterialModel::Pbr {
        base_color,
        roughness,
        emissive,
        ..
    } = material.model
    else {
        panic!()
    };
    assert_eq!(base_color[0], 0.123456789012345);
    assert_eq!(roughness, 0.987654321012345);
    assert_eq!(emissive, [20., 0.123456789012345, 0.]);
    assert_eq!(material.alpha, AlphaMode::Blend);
    assert!(material.double_sided);
    let apply = f.id("ma-author-apply");
    assert_eq!(
        f.action(apply, UiActionKind::Activated, UiActionValue::None),
        Some(MaterialInspectorDecision::Rejected)
    );
}
#[test]
fn stale_target_revision_permission_and_busy_controls_retire_old_widget_ids() {
    let mut f = Fixture::new();
    f.change("ma-author-metallic", 0.8);
    let old = f.id("ma-author-metallic");
    let old_apply = f.id("ma-author-apply");
    f.author.project_revision = ProjectRevision::new(8);
    f.sync(true, false);
    assert!(f.view.draft.is_none());
    assert_ne!(f.id("ma-author-metallic"), old);
    assert_eq!(
        f.action(old, UiActionKind::EditStarted, UiActionValue::None),
        Some(MaterialInspectorDecision::Rejected)
    );
    assert_eq!(
        f.action(old_apply, UiActionKind::Activated, UiActionValue::None),
        Some(MaterialInspectorDecision::Rejected)
    );
    let old = f.id("ma-author-metallic");
    f.sync(false, false);
    assert_ne!(f.id("ma-author-metallic"), old);
    let new = f.id("ma-author-metallic");
    assert_eq!(
        f.action(new, UiActionKind::EditStarted, UiActionValue::None),
        Some(MaterialInspectorDecision::Rejected)
    );
    f.sync(true, false);
    let old = f.id("ma-author-metallic");
    f.sync(true, true);
    assert_ne!(f.id("ma-author-metallic"), old);
    f.sync(true, false);
    assert_eq!(
        f.action(old, UiActionKind::EditStarted, UiActionValue::None),
        Some(MaterialInspectorDecision::Rejected)
    );
    let old = f.id("ma-author-metallic");
    f.author.asset = SequenceIdGenerator::new(402145).generate();
    f.sync(true, false);
    assert_ne!(f.id("ma-author-metallic"), old);
    assert_eq!(
        f.action(old, UiActionKind::EditStarted, UiActionValue::None),
        Some(MaterialInspectorDecision::Rejected)
    );
}
#[test]
fn invalid_values_non_pbr_missing_snapshot_and_late_receipts_have_no_write_intent() {
    let mut f = Fixture::new();
    let input = f.id("ma-author-emissive-r");
    assert_eq!(
        f.action(input, UiActionKind::ValueChanged, UiActionValue::Number(9.)),
        Some(MaterialInspectorDecision::Rejected)
    );
    f.action(input, UiActionKind::EditStarted, UiActionValue::None);
    assert_eq!(
        f.action(
            input,
            UiActionKind::ValueChanged,
            UiActionValue::Number(f64::NAN)
        ),
        Some(MaterialInspectorDecision::Rejected)
    );
    let apply = f.id("ma-author-apply");
    assert_eq!(
        f.action(apply, UiActionKind::Activated, UiActionValue::None),
        Some(MaterialInspectorDecision::Rejected)
    );
    f.action(input, UiActionKind::EditCancelled, UiActionValue::None);
    let request = f.apply();
    assert!(
        f.view
            .complete(request.version, MaterialSubmissionResult::NoChange)
    );
    f.sync(true, false);
    assert_eq!(f.view.status_text(), "参数未改变");
    let request = f.apply();
    f.view.sync(&mut f.ui, None).unwrap();
    assert!(
        !f.view
            .complete(request.version, MaterialSubmissionResult::Applied)
    );
    assert!(f.view.control_id("ma-author-apply").is_none());
    let doc = AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Unlit { color: [1.; 4] },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    }));
    f.author.document.bytes = Arc::new(doc.encode().unwrap()).into();
    f.author.document.revision += 1;
    f.sync(true, false);
    assert!(f.view.control_id("ma-author-metallic").is_none());
    assert!(f.view.status_text().contains("非 PBR"));
}
#[test]
fn unchanged_apply_stays_the_same_backend_noop_and_theme_outputs_remain_owned() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    let request = f.apply();
    let semantic = request
        .semantic_request(SequenceIdGenerator::new(402155).generate())
        .unwrap();
    let failure = ThreeDResourceAdapter::new()
        .apply_action(
            before.asset,
            &before.document.bytes,
            before.document.revision,
            &semantic,
        )
        .unwrap_err();
    assert_eq!(
        failure.message,
        ThreeDResourceAdapter::MATERIAL_NO_CHANGE_MESSAGE
    );
    assert_eq!(f.author, before);
    assert_eq!(f.view.outputs_mut().len(), 1);
    assert!(crate::registration::MATERIAL.inspector.is_some());
}

#[test]
fn unified_cancel_discards_unconfirmed_values_but_cannot_cancel_an_emitted_apply() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    f.change("ma-author-metallic", 0.7);
    assert!(f.view.cancel_draft(&mut f.ui));
    assert!(f.view.draft.is_none());
    assert_eq!(f.author, before);
    f.change("ma-author-metallic", 0.8);
    let request = f.apply();
    assert!(!f.view.cancel_draft(&mut f.ui));
    assert_eq!(f.view.submitted.as_ref(), Some(&request));
    assert!(
        f.view
            .complete(request.version, MaterialSubmissionResult::Applied)
    );
    assert_eq!(f.author, before);
}

#[test]
fn rejected_submission_survives_busy_exit_without_retrying_and_retires_old_controls() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    f.change("ma-author-metallic", 0.8);
    let old_apply = f.id("ma-author-apply");
    let submitted = f.apply();
    f.sync(true, true);
    let busy_apply = f.id("ma-author-apply");
    assert_ne!(old_apply, busy_apply);
    assert!(f.view.complete(
        submitted.version,
        MaterialSubmissionResult::Rejected("明确拒绝，修正后再确认".into())
    ));
    f.sync(true, false);
    assert_eq!(f.view.draft.unwrap()[4], 0.8);
    assert!(f.view.status_text().contains("明确拒绝"));
    assert!(f.view.submitted.is_none());
    let apply = f.id("ma-author-apply");
    assert_ne!(apply, busy_apply);
    let input = f.id("ma-author-metallic");
    assert_eq!(
        f.ui.runtime().scene().with_widget(input, |w| w
            .as_any()
            .downcast_ref::<eui::InputNumber>()
            .unwrap()
            .value()),
        Some(0.8)
    );
    for source in [old_apply, busy_apply] {
        assert_eq!(
            f.action(source, UiActionKind::Activated, UiActionValue::None),
            Some(MaterialInspectorDecision::Rejected)
        );
        assert!(f.view.submitted.is_none());
    }
    for _ in 0..3 {
        f.sync(true, false);
        assert!(f.view.submitted.is_none());
        assert_eq!(f.view.draft.unwrap()[4], 0.8);
    }
    assert_eq!(
        f.author, before,
        "rejection and repeated sync must not mutate authority"
    );
    let explicitly_retried = f.apply();
    assert_eq!(explicitly_retried, submitted);
    assert_eq!(f.view.submitted.as_ref(), Some(&explicitly_retried));
    // Losing permissions or changing the author baseline still retires a
    // restored candidate; a rejected receipt grants no additional write right.
    assert!(f.view.complete(
        explicitly_retried.version,
        MaterialSubmissionResult::Rejected("拒绝".into())
    ));
    f.sync(false, false);
    assert!(f.view.draft.is_none());
    f.sync(true, false);
    f.change("ma-author-metallic", 0.7);
    let next = f.apply();
    f.sync(true, true);
    assert!(f.view.complete(
        next.version,
        MaterialSubmissionResult::Rejected("拒绝".into())
    ));
    f.author.document.revision += 1;
    f.sync(true, false);
    assert!(f.view.draft.is_none());
}

#[test]
fn scalar_fields_have_visible_slots_and_numeric_paint_glyphs() {
    let mut f = Fixture::new();
    let size = math::Vec2::new(320., 1000.);
    f.ui.runtime_mut()
        .scene_mut()
        .update(size, eui::UiInput::default());
    let font = f.ui.runtime().font_atlas();
    let mut evidence = Vec::new();
    for field in [
        "ma-author-metallic",
        "ma-author-roughness",
        "ma-author-normal-scale",
        "ma-author-occlusion",
    ] {
        let id = f.id(field);
        let bounds =
            f.ui.runtime()
                .scene()
                .with_widget(id, |widget| widget.bounds())
                .unwrap();
        assert!(
            bounds.width() >= 160. && bounds.height() >= 24.,
            "{field} must have a visible numeric field, bounds={bounds:?}"
        );
        assert!(
            bounds.min.x >= 0.
                && bounds.max.x <= size.x
                && bounds.min.y >= 0.
                && bounds.max.y <= size.y,
            "{field} must remain within the visible Inspector"
        );
        let mut atlas = font.borrow_mut();
        let mut renderer = eui::Renderer::new(&mut atlas, None);
        f.ui.runtime()
            .scene()
            .with_widget(id, |widget| renderer.render_widget(widget))
            .unwrap();
        let mesh = renderer.into_mesh();
        evidence.push(serde_json::json!({"field":field,"bounds":{"min":[bounds.min.x,bounds.min.y],"max":[bounds.max.x,bounds.max.y]},"width":bounds.width(),"height":bounds.height(),"paint_indices":mesh.indices.len(),"numeric_glyphs":mesh.glyphs.len()}));
        assert!(
            !mesh.indices.is_empty(),
            "{field} numeric chrome must be painted"
        );
        assert!(
            mesh.glyphs.iter().any(|g| g.color.a() > 0
                && g.max.x > g.min.x
                && g.max.y > g.min.y
                && g.clip_max.x > g.clip_min.x
                && g.clip_max.y > g.clip_min.y
                && g.max.x.min(g.clip_max.x) > g.min.x.max(g.clip_min.x)
                && g.max.y.min(g.clip_max.y) > g.min.y.max(g.clip_min.y)),
            "{field} must paint at least one visible digit, not only an accessibility node"
        );
    }
    if let Ok(path) = std::env::var("CELL_MATERIAL_INSPECTOR_GEOMETRY_OUTPUT") {
        std::fs::write(path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    }
}

#[test]
fn preview_candidate_distinguishes_author_draft_submitted_cancel_and_new_author() {
    use crate::material_overlay::MaterialPreviewSourceKind;
    let mut f = Fixture::new();
    let original = f.view.preview_candidate().unwrap();
    assert_eq!(original.kind, MaterialPreviewSourceKind::Author);
    f.change("ma-author-metallic", 0.8);
    let draft = f.view.preview_candidate().unwrap();
    assert_eq!(draft.kind, MaterialPreviewSourceKind::Draft);
    assert!(draft.generation > original.generation);
    f.view.cancel_draft(&mut f.ui);
    let restored = f.view.preview_candidate().unwrap();
    assert_eq!(restored.kind, MaterialPreviewSourceKind::Author);
    assert_eq!(restored.parameters, original.parameters);
    f.change("ma-author-metallic", 0.7);
    let request = f.apply();
    let submitted = f.view.preview_candidate().unwrap();
    assert_eq!(submitted.kind, MaterialPreviewSourceKind::Submitted);
    assert_eq!(submitted.parameters, request.parameters);
    f.sync(true, true);
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        MaterialPreviewSourceKind::Submitted
    );
    f.view
        .complete(request.version, MaterialSubmissionResult::Applied);
    assert!(
        f.view.preview_candidate().is_none(),
        "old accepted values must not become Author after Applied"
    );
    // No fresh authoritative snapshot yet: it must not label old values Author.
    f.view.sync(&mut f.ui, None).unwrap();
    assert!(f.view.preview_candidate().is_none());
    let mut doc = AssetDocument::decode(&f.author.document.bytes).unwrap();
    let AssetData::Material(mat) = &mut doc.data else {
        panic!()
    };
    mat.model.apply_base_parameters(request.parameters).unwrap();
    f.author.document.bytes = Arc::new(doc.encode().unwrap()).into();
    f.author.document.revision += 1;
    f.author.project_revision = ProjectRevision::new(8);
    f.author.document.dirty = true;
    f.sync(true, false);
    let author = f.view.preview_candidate().unwrap();
    assert_eq!(author.kind, MaterialPreviewSourceKind::Author);
    assert_eq!(author.parameters, request.parameters);
}
use std::sync::Arc;
