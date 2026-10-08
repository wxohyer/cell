use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
type Decision = MaterialDefinitionInspectorDecision;
struct Fixture {
    ui: DeclarativeUi,
    view: MaterialDefinitionInspector,
    author: ProjectAuthorDocument,
    baseline: MaterialDefinitionBaseline,
    options: Vec<MaterialTextureOption>,
    options_generation: u64,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(1098104);
        let material = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [0.123456789012345, 0.2, 0.3, 0.8],
                metallic: 0.2,
                roughness: 0.6,
                emissive: [4., 0., 1.],
                normal_scale: 2.,
                occlusion_strength: 0.7,
                extensions: PbrExtensions::NEUTRAL,
            },
            alpha: AlphaMode::Blend,
            double_sided: true,
            textures: vec![],
        };
        let bytes = Arc::new(
            AssetDocument::new(AssetData::Material(material))
                .encode()
                .unwrap(),
        );
        let version = MaterialAuthorVersion {
            project: ids.generate(),
            asset: ids.generate(),
            project_revision: ProjectRevision::new(5),
            author_revision: 3,
        };
        let baseline = MaterialDefinitionBaseline {
            version,
            author_cursor: None,
            saved_revision: Some(ids.generate()),
            dirty: false,
            author_fingerprint: db::BlobId::for_bytes(&bytes),
            lease: MaterialPreviewLease {
                session_generation: 1,
                view_generation: 2,
            },
        };
        let author = ProjectAuthorDocument {
            project: version.project,
            asset: version.asset,
            project_revision: version.project_revision,
            saved_revision: baseline.saved_revision,
            document: cell_project::ProjectWorkingCopy {
                domain: "cell.resource3d".into(),
                revision: version.author_revision,
                bytes,
                dirty: false,
            },
            references: vec![],
        };
        let texture = ids.generate();
        let options = vec![
            MaterialTextureOption {
                reference: AssetRef {
                    asset: texture,
                    revision: None,
                },
                label: "Texture floating".into(),
            },
            MaterialTextureOption {
                reference: AssetRef {
                    asset: texture,
                    revision: Some(ids.generate()),
                },
                label: "Texture pinned".into(),
            },
        ];
        let ui = DeclarativeUi::new_with_theme(
            &format!("<TabView>{DEFINITION_INSPECTOR_TEMPLATE}</TabView>"),
            INSPECTOR_STYLES,
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let view = MaterialDefinitionInspector::new(ui.output()).unwrap();
        let mut result = Self {
            ui,
            view,
            author,
            baseline,
            options,
            options_generation: 1,
        };
        result.sync();
        result
    }
    fn sync(&mut self) {
        self.sync_source(None);
    }
    fn sync_source(&mut self, source: Option<&Arc<AuthorMaterialResourceSnapshot>>) {
        self.view
            .sync(
                &mut self.ui,
                Some(MaterialDefinitionInspectorFrame {
                    base: MaterialInspectorFrame {
                        project: self.author.project,
                        asset: self.author.asset,
                        project_revision: self.author.project_revision,
                        author: Some(&self.author),
                        writable: true,
                        pending: false,
                        error: None,
                    },
                    baseline: Some(&self.baseline),
                    source,
                    textures: &self.options,
                    options_generation: self.options_generation,
                }),
            )
            .unwrap();
    }
    fn action(&mut self, key: &str, kind: UiActionKind, value: UiActionValue) -> Option<Decision> {
        let id = self.view.control_id(key).unwrap();
        self.view
            .action(&mut self.ui, &UiAction::new(id, kind).with_value(value))
    }
    fn change(&mut self, key: &str, value: f64) {
        assert_eq!(
            self.action(key, UiActionKind::EditStarted, UiActionValue::None),
            Some(Decision::Updated)
        );
        assert_eq!(
            self.action(
                key,
                UiActionKind::EditConfirmed,
                UiActionValue::Number(value)
            ),
            Some(Decision::Updated)
        );
    }
    fn select(&mut self, key: &str, value: &str) {
        assert_eq!(
            self.action(
                key,
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    index: 0,
                    key: Some(eui::UiSelectionKey::Text(value.into()))
                }
            ),
            Some(Decision::Updated)
        );
    }
    fn apply(&mut self) -> MaterialDefinitionApplyRequest {
        let Some(Decision::Apply(request)) = self.action(
            "ma-author-apply",
            UiActionKind::Activated,
            UiActionValue::None,
        ) else {
            panic!("expected complete request: {}", self.view.status_text())
        };
        request
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn complete_preview_key_is_frozen_and_whole_owner_change_retires_scalar_draft() {
    let (_, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let mut f = Fixture::new();
    let key = proof.key();
    let bytes = Arc::new(
        AssetDocument::new(AssetData::Material(proof.material().as_ref().clone()))
            .encode()
            .unwrap(),
    );
    assert_eq!(db::BlobId::for_bytes(&bytes), key.author_fingerprint);
    f.author = ProjectAuthorDocument {
        project: key.project,
        asset: key.asset,
        project_revision: key.project_revision,
        saved_revision: key.saved_revision,
        document: cell_project::ProjectWorkingCopy {
            domain: "cell.resource3d".into(),
            revision: key.author_revision,
            bytes,
            dirty: key.dirty,
        },
        references: vec![],
    };
    f.baseline = MaterialDefinitionBaseline {
        version: MaterialAuthorVersion {
            project: key.project,
            asset: key.asset,
            project_revision: key.project_revision,
            author_revision: key.author_revision,
        },
        author_cursor: key.author_cursor,
        saved_revision: key.saved_revision,
        dirty: key.dirty,
        author_fingerprint: key.author_fingerprint,
        lease,
    };
    f.sync_source(None);
    f.change("ma-author-ior", 2.5);
    let no_pixels_draft = f.view.draft.clone().unwrap();
    f.sync_source(Some(&proof));
    assert_eq!(
        f.view.draft.as_ref(),
        Some(&no_pixels_draft),
        "initial pixels do not cancel legal author edits on the same baseline"
    );
    assert!(
        f.view.preview_source_key().is_none(),
        "a Draft begun without pixels cannot acquire a later preview key"
    );
    assert_eq!(f.apply().source_key, None);
    let baseline = f.baseline.clone();
    assert!(f.view.complete(
        &baseline,
        MaterialSubmissionResult::Rejected("test remains unsubmitted".into())
    ));
    assert!(f.view.cancel_draft(&mut f.ui));
    f.sync_source(Some(&proof));
    f.change("ma-author-roughness", 0.83);
    assert_eq!(f.view.preview_source_key(), Some(key));
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        MaterialPreviewSourceKind::Draft
    );
    let different_owner = Arc::new(proof.as_ref().clone());
    f.sync_source(Some(&different_owner));
    assert!(f.view.draft.is_none());
    f.change("ma-author-roughness", 0.72);
    let request = f.apply();
    assert_eq!(request.source_key.as_ref(), Some(key));
    let mut forged = request.clone();
    forged.baseline.author_cursor = None;
    if key.author_cursor.is_none() {
        forged.baseline.author_fingerprint = db::BlobId::for_bytes(b"changed");
    }
    assert!(
        forged
            .semantic_request(SequenceIdGenerator::new(138133).generate())
            .is_err()
    );
}
#[test]
fn full_form_without_pixels_edits_seven_roles_all_fields_one_request_and_cancel_preserves_author() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    assert!(f.view.status_text().contains("可编辑"));
    f.change("ma-author-metallic", 0.876543210987654);
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        MaterialPreviewSourceKind::Draft
    );
    f.change("ma-author-ior", 0.);
    f.change("ma-author-specular-weight", 0.7);
    f.change("ma-author-specular-r", 4.5);
    f.change("ma-author-specular-g", 0.123456789012345);
    f.change("ma-author-specular-b", 2.);
    f.select("ma-author-alpha", "mask");
    f.change("ma-author-cutoff", 0.345678912345678);
    assert_eq!(
        f.action(
            "ma-author-double-sided",
            UiActionKind::ValueChanged,
            UiActionValue::Bool(false)
        ),
        Some(Decision::Updated)
    );
    for (index, (_, role, _)) in form::ROLES.iter().enumerate() {
        f.select(
            &format!("ma-texture-{role}-source"),
            if index % 2 == 0 {
                "texture-0"
            } else {
                "texture-1"
            },
        );
        f.change(&format!("ma-texture-{role}-uv"), (index % 4) as f64);
        for (name, value) in [
            ("offset-x", -1.2),
            ("offset-y", 2.3),
            ("scale-x", 0.),
            ("scale-y", -2.),
            ("rotation", -9.),
        ] {
            f.change(&format!("ma-texture-{role}-{name}"), value);
        }
        for (name, value) in [
            ("wrap-u", "clamp"),
            ("wrap-v", "mirror"),
            ("min", "nearest"),
            ("mag", "nearest"),
            ("mip", "linear"),
        ] {
            f.select(&format!("ma-texture-{role}-{name}"), value);
        }
    }
    assert_eq!(f.author, before);
    assert_eq!(
        f.view.preview_candidate().unwrap().kind,
        MaterialPreviewSourceKind::Author
    );
    assert!(f.view.status_text().contains("完整材质草稿尚未确认"));
    assert!(
        f.view
            .status_text()
            .contains("预览来源与可用效果见视口说明")
    );
    let request = f.apply();
    assert_eq!(request.definition.textures.len(), 7);
    assert!(
        request
            .definition
            .textures
            .iter()
            .all(|binding| binding.existing_id.is_none())
    );
    assert_eq!(request.definition.base.base_color[0], 0.123456789012345);
    assert_eq!(request.definition.extensions.ior, 0.);
    assert!(request.source_key.is_none());
    assert_eq!(request.baseline, f.baseline);
    assert_eq!(request.options_generation, 1);
    assert_eq!(
        request
            .semantic_request(SequenceIdGenerator::new(312414).generate())
            .unwrap()
            .operation
            .as_str(),
        "material.definition_set"
    );
    assert_eq!(
        f.action(
            "ma-author-apply",
            UiActionKind::Activated,
            UiActionValue::None
        ),
        Some(Decision::Rejected)
    );
    assert!(!f.view.cancel_draft(&mut f.ui));
    assert!(f.view.complete(
        &request.baseline,
        MaterialSubmissionResult::Rejected("source view denied".into())
    ));
    assert!(f.view.cancel_draft(&mut f.ui));
    assert_eq!(f.author, before);
    assert_eq!(
        f.view.preview_candidate().unwrap().parameters,
        before_material(&before).model.base_parameters().unwrap()
    );
}
fn before_material(author: &ProjectAuthorDocument) -> MaterialAsset {
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    material
}

#[test]
fn full_unknown_retains_submission_across_options_refresh_and_never_retries() {
    let mut f = Fixture::new();
    f.change("ma-author-ior", 1.7);
    let request = f.apply();
    assert!(f.view.complete(
        &request.baseline,
        MaterialSubmissionResult::Unknown("outcome unavailable".into())
    ));
    f.options_generation += 1;
    f.sync();
    let preview = f.view.definition_preview_candidate().unwrap();
    assert_eq!(preview.baseline, request.baseline);
    assert_eq!(preview.options_generation, request.options_generation);
    assert_eq!(preview.definition, request.definition);
    assert_eq!(f.view.submitted.as_ref(), Some(&request));
    assert!(!f.view.cancel_draft(&mut f.ui));
    assert_eq!(
        f.action(
            "ma-author-apply",
            UiActionKind::Activated,
            UiActionValue::None
        ),
        Some(Decision::Rejected)
    );
    assert!(
        f.view
            .complete(&request.baseline, MaterialSubmissionResult::Applied)
    );
    assert!(f.view.awaiting_author);
    assert!(f.view.preview_candidate().is_none());
}

#[test]
fn full_cursor_lease_and_options_retire_unsubmitted_draft_and_old_controls() {
    let mut f = Fixture::new();
    for cause in 0..3 {
        f.change("ma-author-roughness", 0.8);
        let old = f.view.control_id("ma-author-apply").unwrap();
        match cause {
            0 => f.options_generation += 1,
            1 => f.baseline.lease.view_generation += 1,
            _ => {
                f.baseline.author_cursor = Some(ProjectEditCursor {
                    session: SequenceIdGenerator::new(13021).generate(),
                    seq: 1,
                })
            }
        }
        f.sync();
        assert!(f.view.draft.is_none());
        assert_eq!(
            f.view
                .action(&mut f.ui, &UiAction::new(old, UiActionKind::Activated)),
            Some(Decision::Rejected)
        );
    }
    f.change("ma-author-metallic", 0.9);
    let request = f.apply();
    f.baseline.author_cursor.as_mut().unwrap().seq += 1;
    f.sync();
    assert_eq!(f.view.submitted.as_ref(), Some(&request));
    assert!(!f.view.complete(
        &request.baseline,
        MaterialSubmissionResult::Rejected("stale".into())
    ));
    assert!(f.view.draft.is_none());
}

#[test]
fn full_invalid_numbers_segment_selection_and_readonly_values_never_replace_valid_draft() {
    let mut f = Fixture::new();
    let before = f.author.clone();
    f.action(
        "ma-author-ior",
        UiActionKind::EditStarted,
        UiActionValue::None,
    );
    for value in [0.5, -1., f64::INFINITY, f64::NAN] {
        assert_eq!(
            f.action(
                "ma-author-ior",
                UiActionKind::ValueChanged,
                UiActionValue::Number(value)
            ),
            Some(Decision::Rejected)
        );
    }
    assert_eq!(
        f.action(
            "ma-author-alpha",
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::Text("opaque".into()))
            }
        ),
        Some(Decision::Rejected)
    );
    f.action(
        "ma-author-ior",
        UiActionKind::EditCancelled,
        UiActionValue::None,
    );
    assert_eq!(f.author, before);
    assert_eq!(
        f.view.draft.as_ref().unwrap().extensions,
        PbrExtensions::NEUTRAL
    );
    f.select("ma-texture-base_color-source", "texture-1");
    f.action(
        "ma-texture-base_color-uv",
        UiActionKind::EditStarted,
        UiActionValue::None,
    );
    assert_eq!(
        f.action(
            "ma-texture-base_color-uv",
            UiActionKind::ValueChanged,
            UiActionValue::Number(0.5)
        ),
        Some(Decision::Rejected)
    );
    f.action(
        "ma-texture-base_color-uv",
        UiActionKind::EditCancelled,
        UiActionValue::None,
    );
    f.select("ma-texture-base_color-source", "none");
    f.select("ma-texture-base_color-source", "texture-0");
    assert!(
        f.view.draft.as_ref().unwrap().textures[0]
            .existing_id
            .is_none()
    );
    assert_eq!(f.author, before);
}
