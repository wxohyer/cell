use super::*;
use crate::material_inspector::INSPECTOR_STYLES;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectAuthorDocument, ProjectRevision};
use cell_semantics::SemanticValue;
use editor_ui_shared::color_editor::srgb_to_linear;
use std::collections::BTreeMap;
type Decision = MaterialDefinitionInspectorDecision;

#[test]
fn material_group_headers_use_the_shared_size_and_theme_colors() {
    let fixture = Fixture::new_collapsed();
    let palette = fixture.ui.theme().palette;
    for (group, height, hover) in [
        ("base", 30., palette.elevated),
        ("texture-base_color", 28., palette.surface),
    ] {
        let id = fixture
            .view
            .control_id(&format!("ma-group-{group}-toggle"))
            .unwrap();
        fixture
            .ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let group = widget.as_any().downcast_ref::<eui::Collapse>().unwrap();
                // small 会在样式高度上再乘 0.8，导致同样的标题在材质页更矮。
                assert_eq!(group.size(), eui::widgets::CollapseSize::Medium);
                let style = group.style();
                assert!(!group.ghost());
                assert_eq!(style.header_height, height);
                assert_eq!(style.header_background, palette.field);
                assert_eq!(style.header_hover_background, hover);
                assert_eq!(style.body_background, math::Color32::transparent());
            })
            .unwrap();
    }
}

#[test]
fn base_pbr_spin_buttons_have_distinct_names_in_the_real_semantics_tree() {
    let mut fixture = Fixture::new_collapsed();
    let metallic = fixture.view.control_id("ma-author-metallic").unwrap();
    let roughness = fixture.view.control_id("ma-author-roughness").unwrap();
    let scene = fixture.ui.runtime_mut().scene_mut();
    let size = math::Vec2::new(480., 900.);
    scene.update(size, Default::default());
    scene.request_focus(metallic);
    scene.update(size, Default::default());

    let tree = scene.semantics_tree().unwrap();
    for (id, name, value, focused) in [
        (metallic, "金属度", "0.2", true),
        (roughness, "粗糙度", "0.6", false),
    ] {
        let input = tree.find(id).expect("mounted PBR field in semantics tree");
        assert_eq!(input.owner, id);
        assert_eq!(
            input.semantics.role,
            eui::widgets::SemanticsRole::SpinButton
        );
        assert_eq!(input.semantics.label.as_deref(), Some(name));
        assert_eq!(input.semantics.value.as_deref(), Some(value));
        assert_eq!(input.focused, focused);
        assert!(
            input
                .semantics
                .actions
                .contains(&eui::SemanticsActionKind::SetValue)
        );
    }
}

#[test]
fn advanced_extensions_share_one_draft_cancel_and_nine_key_apply_candidate() {
    let mut f = transmission_fixture(0.);
    let author = f.author.clone();
    let accepted = f.view.accepted.as_ref().unwrap().clone();
    let edits = [
        ("ma-author-anisotropy-strength", 0.5),
        ("ma-author-anisotropy-rotation", 0.123456789012345),
        ("ma-author-sheen-weight", 0.6),
        ("ma-author-sheen-roughness", 0.234567890123456),
        ("ma-author-subsurface-weight", 0.7),
        ("ma-author-subsurface-radius-r", 0.345678901234567),
        ("ma-author-subsurface-scale", 0.456789012345678),
        ("ma-author-subsurface-anisotropy", -0.5),
    ];
    for (key, value) in edits {
        f.change(key, value);
        assert_eq!(f.author, author);
        assert!(f.view.submitted.is_none());
    }
    f.change_color("ma-author-sheen-tint", [128, 255, 255, 255]);
    let combined = f.view.definition_preview_candidate().unwrap().definition;
    assert_eq!(combined.extensions.anisotropy.strength, 0.5);
    assert_eq!(combined.extensions.sheen.weight, 0.6);
    assert_eq!(combined.extensions.subsurface.weight, 0.7);
    assert_eq!(combined.textures, accepted.textures);
    assert_eq!(
        transmission_semantics(&mut f, "ma-author-cancel", eui::SemanticsAction::Activate),
        vec![Decision::Cancelled]
    );
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        accepted
    );
    for (key, value) in edits {
        f.change(key, value);
    }
    f.change_color("ma-author-sheen-tint", [128, 255, 255, 255]);
    for key in [
        "ma-author-anisotropy-strength",
        "ma-author-sheen-weight",
        "ma-author-subsurface-weight",
    ] {
        f.change(key, 0.);
    }
    let request = transmission_apply(&mut f);
    let mut dormant = combined;
    dormant.extensions.anisotropy.strength = 0.;
    dormant.extensions.sheen.weight = 0.;
    dormant.extensions.subsurface.weight = 0.;
    assert_eq!(request.definition, dormant);
    let semantic = request
        .semantic_request(SequenceIdGenerator::new(187392).generate())
        .unwrap();
    let SemanticValue::Object(def) = &semantic.arguments["material.definition"] else {
        panic!()
    };
    let SemanticValue::Object(ext) = &def["material.extensions"] else {
        panic!()
    };
    assert_eq!(ext.len(), 9);
    assert_eq!(f.author, author);
    assert!(f.view.submitted.is_some());
}

/// 完整材质表单测试夹具，保留作者基线、授权纹理选项与真实控件。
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
        let mut fixture = Self::new_collapsed();
        for group in [
            "reflection",
            "anisotropy",
            "coat",
            "sheen",
            "transmission",
            "subsurface",
            "hdr",
            "textures",
        ] {
            fixture.group(group, true);
        }
        for (_, role, _) in form::ROLES {
            fixture.group(&format!("texture-{role}"), true);
        }
        for _ in 0..3 {
            fixture.ui.runtime_mut().scene_mut().update(
                math::Vec2::new(480., 900.),
                eui::UiInput {
                    delta_seconds: 1.,
                    ..Default::default()
                },
            );
        }
        fixture
    }

    fn new_collapsed() -> Self {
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
                bytes: bytes.into(),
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
    fn group(&mut self, group: &str, opened: bool) {
        let id = self
            .view
            .control_id(&format!("ma-group-{group}-toggle"))
            .unwrap();
        let kind = if opened {
            UiActionKind::Expanded
        } else {
            UiActionKind::Collapsed
        };
        let action = UiAction::new(id, kind).with_value(UiActionValue::Expansion {
            key: group.into(),
            active_keys: if opened { vec![group.into()] } else { vec![] },
        });
        assert_eq!(
            self.view.action(&mut self.ui, &action),
            Some(Decision::Updated)
        );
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
    fn change_color(&mut self, key: &str, rgba: [u8; 4]) {
        assert_eq!(
            self.action(key, UiActionKind::EditStarted, UiActionValue::None),
            Some(Decision::Updated)
        );
        assert_eq!(
            self.action(
                key,
                UiActionKind::EditConfirmed,
                UiActionValue::Color { rgba, source: None }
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
        *request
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
            bytes: bytes.into(),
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

fn transmission_fixture(factor: f64) -> Fixture {
    let mut f = Fixture::new();
    let mut material = before_material(&f.author);
    let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
        panic!()
    };
    extensions.ior = 1.7;
    extensions.specular_weight = 0.35;
    extensions.specular_color = [2.25, 0.7, 0.33];
    extensions.transmission.factor = factor;
    material.textures = form::ROLES
        .iter()
        .enumerate()
        .map(|(index, (usage, _, _))| {
            let (color_space, channels) = match usage {
                TextureUsage::BaseColor => (ColorSpace::Srgb, TextureChannels::Rgba),
                TextureUsage::MetallicRoughness => (
                    ColorSpace::Linear,
                    TextureChannels::RoughnessGreenMetallicBlue,
                ),
                TextureUsage::Normal => (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY),
                TextureUsage::Occlusion => (ColorSpace::Linear, TextureChannels::Red),
                TextureUsage::SpecularWeight => (ColorSpace::Linear, TextureChannels::Alpha),
                TextureUsage::SpecularColor | TextureUsage::Emissive => {
                    (ColorSpace::Srgb, TextureChannels::Rgb)
                }
                TextureUsage::MatCap => unreachable!(),
            };
            TextureBinding {
                id: LocalId::new(format!("retained-{index}")).unwrap(),
                texture: f.options[index % 2].reference,
                usage: *usage,
                color_space,
                channels,
                uv_set: (index % 4) as u8,
                transform: TextureTransform {
                    offset: [-1.25, 2.5],
                    scale: [-2., 0.75],
                    rotation: 0.123456789012345,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::MirroredRepeat,
                    wrap_v: WrapMode::ClampToEdge,
                    min: FilterMode::Nearest,
                    mag: FilterMode::Linear,
                    mip: Some(FilterMode::Nearest),
                },
            }
        })
        .collect();
    material.validate().unwrap();
    f.author.document.bytes = Arc::new(
        AssetDocument::new(AssetData::Material(material))
            .encode()
            .unwrap(),
    )
    .into();
    f.baseline.author_fingerprint = db::BlobId::for_bytes(&f.author.document.bytes);
    f.sync();
    f.ui.runtime_mut()
        .scene_mut()
        .update(math::Vec2::new(480., 900.), eui::UiInput::default());
    f
}
fn transmission_semantics(
    f: &mut Fixture,
    key: &str,
    action: eui::SemanticsAction,
) -> Vec<Decision> {
    let id = f.view.control_id(key).unwrap();
    let frame = f.ui.runtime_mut().scene_mut().update_with_semantics_action(
        math::Vec2::new(480., 900.),
        eui::UiInput {
            window_focused: Some(true),
            ..Default::default()
        },
        eui::SemanticsActionRequest { target: id, action },
    );
    frame
        .actions
        .iter()
        .filter_map(|action| f.view.action(&mut f.ui, action))
        .collect()
}
fn transmission_value(f: &mut Fixture, value: f64) {
    let decisions = transmission_semantics(
        f,
        "ma-author-transmission-factor",
        eui::SemanticsAction::SetValue(value.to_string()),
    );
    assert!(
        !decisions.is_empty(),
        "mounted InputNumber must emit actions"
    );
    assert!(decisions.iter().all(|d| *d == Decision::Updated));
}
fn transmission_apply(f: &mut Fixture) -> MaterialDefinitionApplyRequest {
    let decisions = transmission_semantics(f, "ma-author-apply", eui::SemanticsAction::Activate);
    assert_eq!(decisions.len(), 1);
    let Decision::Apply(request) = decisions.into_iter().next().unwrap() else {
        panic!("expected one complete Apply")
    };
    *request
}
fn contains_thin_sheet_notice(widget: &dyn eui::Widget) -> bool {
    if widget
        .as_any()
        .downcast_ref::<eui::Label>()
        .is_some_and(|label| label.text().contains("光栅提供实时折射预览"))
    {
        assert!(
            widget.preferred_size().x <= 200.,
            "unsupported notice must fit a narrow Inspector without relying on label wrapping"
        );
        return true;
    }
    let mut found = false;
    widget.visit_children(&mut |child| found |= contains_thin_sheet_notice(child));
    found
}
#[test]
fn transmission_mounted_100_updates_cancel_and_one_apply_preserve_complete_definition() {
    let mut f = transmission_fixture(0.);
    let before = f.author.clone();
    let baseline = f.baseline.clone();
    let accepted = f.view.accepted.as_ref().unwrap().clone();
    let control = f.view.control_id("ma-author-transmission-factor").unwrap();
    assert!(contains_thin_sheet_notice(f.ui.runtime().scene().root()));
    for index in 1..=100 {
        let value = index as f64 / 101.;
        transmission_value(&mut f, value);
        let mut expected = accepted.clone();
        expected.extensions.transmission.factor = value;
        let full = f.view.definition_preview_candidate().unwrap();
        assert_eq!(full.definition, expected);
        assert_eq!(full.baseline, baseline);
        assert_eq!(full.options_generation, f.options_generation);
        assert!(full.source_key.is_none());
        assert_eq!(full.kind, MaterialPreviewSourceKind::Draft);
        assert_eq!(
            f.view.preview_candidate().unwrap().kind,
            MaterialPreviewSourceKind::Author
        );
        assert!(f.view.submitted.is_none(), "updates emit no Apply request");
        assert_eq!(f.author, before);
        assert!(f.author.document.bytes.ptr_eq(&before.document.bytes));
        assert_eq!(
            f.view.control_id("ma-author-transmission-factor"),
            Some(control)
        );
    }
    assert_eq!(
        transmission_semantics(&mut f, "ma-author-cancel", eui::SemanticsAction::Activate),
        vec![Decision::Cancelled]
    );
    assert!(f.view.draft.is_none());
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        accepted
    );
    assert_eq!(f.author, before);
    transmission_value(&mut f, 0.123456789012345);
    let request = transmission_apply(&mut f);
    let mut expected = accepted;
    expected.extensions.transmission.factor = 0.123456789012345;
    assert_eq!(request.definition, expected);
    assert_eq!(
        request.definition.extensions.transmission.profile,
        PbrTransmissionProfile::ThinSheet
    );
    assert_eq!(request.baseline, baseline);
    assert!(
        request
            .definition
            .textures
            .iter()
            .all(|binding| binding.existing_id.is_some())
    );
    let semantic = request
        .semantic_request(SequenceIdGenerator::new(789456).generate())
        .unwrap();
    assert_eq!(semantic.operation.as_str(), "material.definition_set");
    let SemanticValue::Object(definition) = &semantic.arguments["material.definition"] else {
        panic!()
    };
    let SemanticValue::Object(extensions) = &definition["material.extensions"] else {
        panic!()
    };
    let SemanticValue::Object(transmission) = &extensions["material.transmission"] else {
        panic!()
    };
    assert_eq!(
        transmission["material.profile"],
        SemanticValue::Text("thin_sheet".into())
    );
    assert_eq!(
        transmission["material.factor"],
        SemanticValue::Number(0.123456789012345)
    );
    assert_eq!(
        f.author, before,
        "frontend emits a request; it does not mutate author state or establish Host history behavior"
    );
}
#[test]
fn transmission_gui_clamps_but_typed_invalid_values_and_stale_readonly_actions_reject() {
    let mut f = transmission_fixture(0.25);
    let before = f.author.clone();
    transmission_value(&mut f, 2.);
    assert_eq!(
        f.view
            .draft
            .as_ref()
            .unwrap()
            .extensions
            .transmission
            .factor,
        1.,
        "InputNumber follows its existing max clamp policy"
    );
    transmission_value(&mut f, -2.);
    assert_eq!(
        f.view
            .draft
            .as_ref()
            .unwrap()
            .extensions
            .transmission
            .factor,
        0.,
        "InputNumber follows its existing min clamp policy"
    );
    assert!(
        transmission_semantics(
            &mut f,
            "ma-author-transmission-factor",
            eui::SemanticsAction::SetValue("NaN".into())
        )
        .is_empty()
    );
    transmission_value(&mut f, 0.4);
    let valid = f.view.draft.clone();
    assert_eq!(
        f.action(
            "ma-author-transmission-factor",
            UiActionKind::EditStarted,
            UiActionValue::None
        ),
        Some(Decision::Updated)
    );
    for value in [-0.01, 1.01, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(
            f.action(
                "ma-author-transmission-factor",
                UiActionKind::ValueChanged,
                UiActionValue::Number(value)
            ),
            Some(Decision::Rejected)
        );
        assert_eq!(f.view.draft, valid);
        let mut invalid = valid.clone().unwrap();
        invalid.extensions.transmission.factor = value;
        assert!(
            invalid
                .semantic_request(
                    f.author.asset,
                    f.author.document.revision,
                    SequenceIdGenerator::new(123497).generate()
                )
                .is_err()
        );
    }
    assert_eq!(
        f.action(
            "ma-author-transmission-factor",
            UiActionKind::EditCancelled,
            UiActionValue::None
        ),
        Some(Decision::Updated)
    );
    assert_eq!(f.view.draft, valid);
    let old = f.view.control_id("ma-author-transmission-factor").unwrap();
    f.baseline.lease.view_generation += 1;
    f.sync();
    assert!(f.view.draft.is_none());
    assert_eq!(
        f.view
            .action(&mut f.ui, &UiAction::new(old, UiActionKind::EditStarted)),
        Some(Decision::Rejected)
    );
    f.view
        .sync(
            &mut f.ui,
            Some(MaterialDefinitionInspectorFrame {
                base: MaterialInspectorFrame {
                    project: f.author.project,
                    asset: f.author.asset,
                    project_revision: f.author.project_revision,
                    author: Some(&f.author),
                    writable: false,
                    pending: false,
                    error: None,
                },
                baseline: Some(&f.baseline),
                source: None,
                textures: &f.options,
                options_generation: f.options_generation,
            }),
        )
        .unwrap();
    assert!(
        transmission_semantics(
            &mut f,
            "ma-author-transmission-factor",
            eui::SemanticsAction::SetValue("0.7".into())
        )
        .is_empty()
    );
    assert_eq!(
        f.action(
            "ma-author-transmission-factor",
            UiActionKind::EditStarted,
            UiActionValue::None
        ),
        Some(Decision::Rejected)
    );
    assert_eq!(f.author, before);
    eprintln!(
        "transmission GUI InputNumber clamps finite values to [0,1]; typed/Domain invalid values reject; no Host history claim"
    );
}
#[test]
fn transmission_positive_author_survives_other_edits_and_zero_uses_domain_neutral_omission() {
    let mut f = transmission_fixture(0.6);
    let before = f.author.clone();
    let accepted = f.view.accepted.as_ref().unwrap().clone();
    let decisions = transmission_semantics(
        &mut f,
        "ma-author-roughness",
        eui::SemanticsAction::SetValue("0.375".into()),
    );
    assert!(!decisions.is_empty());
    assert!(decisions.iter().all(|d| *d == Decision::Updated));
    let mut expected = accepted.clone();
    expected.base.roughness = 0.375;
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        expected
    );
    assert_eq!(
        transmission_semantics(&mut f, "ma-author-cancel", eui::SemanticsAction::Activate),
        vec![Decision::Cancelled]
    );
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        accepted
    );
    transmission_value(&mut f, 0.);
    let request = transmission_apply(&mut f);
    let mut neutral = accepted;
    neutral.extensions.transmission.factor = 0.;
    assert_eq!(request.definition, neutral);
    assert!(
        serde_json::to_value(request.definition.extensions)
            .unwrap()
            .get("transmission")
            .is_none()
    );
    assert_eq!(f.author, before);
}

#[test]
fn solid_profile_and_volume_drafts_cancel_and_emit_one_complete_command() {
    let mut f = transmission_fixture(0.);
    let before = f.author.clone();
    let accepted = f.view.accepted.as_ref().unwrap().clone();
    let profile_id = f.view.control_id("ma-author-transmission-profile").unwrap();
    f.select("ma-author-transmission-profile", "solid");
    for index in 1..=100 {
        let distance = index as f64 / 101.;
        let decisions = transmission_semantics(
            &mut f,
            "ma-author-volume-distance",
            eui::SemanticsAction::SetValue(distance.to_string()),
        );
        assert!(!decisions.is_empty());
        assert!(decisions.iter().all(|d| *d == Decision::Updated));
        let draft = f.view.definition_preview_candidate().unwrap();
        assert_eq!(
            draft.definition.extensions.transmission.profile,
            PbrTransmissionProfile::Solid
        );
        assert_eq!(
            draft.definition.extensions.volume.attenuation_distance,
            distance
        );
        assert_eq!(draft.kind, MaterialPreviewSourceKind::Draft);
        assert!(f.view.submitted.is_none());
        assert_eq!(f.author, before);
        assert!(f.author.document.bytes.ptr_eq(&before.document.bytes));
        assert_eq!(
            f.view.control_id("ma-author-transmission-profile"),
            Some(profile_id)
        );
    }
    assert_eq!(
        transmission_semantics(&mut f, "ma-author-cancel", eui::SemanticsAction::Activate),
        vec![Decision::Cancelled]
    );
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        accepted
    );
    f.select("ma-author-transmission-profile", "solid");
    let volume_color = [99, 188, 224];
    f.change_color("ma-author-volume-color", [99, 188, 224, 255]);
    f.change("ma-author-volume-distance", 0.123456789012345);
    transmission_value(&mut f, 1.);
    let request = transmission_apply(&mut f);
    assert_eq!(
        request.definition.extensions.transmission.profile,
        PbrTransmissionProfile::Solid
    );
    assert_eq!(
        request.definition.extensions.volume,
        PbrVolume {
            attenuation_color: volume_color.map(srgb_to_linear),
            attenuation_distance: 0.123456789012345
        }
    );
    assert_eq!(request.definition.textures, accepted.textures);
    let semantic = request
        .semantic_request(SequenceIdGenerator::new(789457).generate())
        .unwrap();
    let SemanticValue::Object(def) = &semantic.arguments["material.definition"] else {
        panic!()
    };
    let SemanticValue::Object(ext) = &def["material.extensions"] else {
        panic!()
    };
    assert_eq!(ext.len(), 9);
    let SemanticValue::Object(transmission) = &ext["material.transmission"] else {
        panic!()
    };
    assert_eq!(
        transmission["material.profile"],
        SemanticValue::Text("solid".into())
    );
    assert_eq!(
        f.author, before,
        "only a request is emitted; Project owns author writes"
    );
}

#[test]
fn solid_volume_invalid_distance_and_unknown_profile_leave_valid_draft_unchanged() {
    let mut f = Fixture::new();
    f.select("ma-author-transmission-profile", "solid");
    f.change("ma-author-volume-distance", 0.5);
    let valid = f.view.definition_preview_candidate().unwrap().definition;
    for distance in [0., -1., f64::NAN, f64::INFINITY] {
        f.action(
            "ma-author-volume-distance",
            UiActionKind::EditStarted,
            UiActionValue::None,
        );
        assert_eq!(
            f.action(
                "ma-author-volume-distance",
                UiActionKind::EditConfirmed,
                UiActionValue::Number(distance)
            ),
            Some(Decision::Rejected)
        );
        assert_eq!(
            f.view.definition_preview_candidate().unwrap().definition,
            valid
        );
    }
    assert_eq!(
        f.action(
            "ma-author-volume-distance",
            UiActionKind::EditCancelled,
            UiActionValue::None
        ),
        Some(Decision::Updated)
    );
    assert_eq!(
        f.action(
            "ma-author-transmission-profile",
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::Text("unknown".into()))
            }
        ),
        Some(Decision::Rejected)
    );
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        valid
    );
    assert!(f.view.submitted.is_none());
}

#[test]
fn anisotropy_mounted_updates_segment_cancel_and_apply_match_headless_definition() {
    let mut f = transmission_fixture(0.);
    let before = f.author.clone();
    let baseline = f.baseline.clone();
    let accepted = f.view.accepted.as_ref().unwrap().clone();
    for index in 1..=100 {
        let value = index as f64 / 101.;
        let decisions = transmission_semantics(
            &mut f,
            "ma-author-anisotropy-strength",
            eui::SemanticsAction::SetValue(value.to_string()),
        );
        assert!(!decisions.is_empty());
        assert!(
            decisions
                .iter()
                .all(|decision| *decision == Decision::Updated)
        );
        let mut expected = accepted.clone();
        expected.extensions.anisotropy.strength = value;
        let preview = f.view.definition_preview_candidate().unwrap();
        assert_eq!(preview.definition, expected);
        assert_eq!(preview.baseline, baseline);
        assert_eq!(preview.kind, MaterialPreviewSourceKind::Draft);
        assert_eq!(
            f.view.preview_candidate().unwrap().kind,
            MaterialPreviewSourceKind::Author
        );
        assert!(f.view.submitted.is_none());
        assert_eq!(f.author, before);
        assert!(f.author.document.bytes.ptr_eq(&before.document.bytes));
    }
    let before_segment = f.view.draft.clone();
    assert_eq!(
        f.action(
            "ma-author-anisotropy-rotation",
            UiActionKind::EditStarted,
            UiActionValue::None
        ),
        Some(Decision::Updated)
    );
    for index in 1..=100 {
        assert_eq!(
            f.action(
                "ma-author-anisotropy-rotation",
                UiActionKind::ValueChanged,
                UiActionValue::Number(index as f64 / 101.)
            ),
            Some(Decision::Updated)
        );
        assert_eq!(f.author, before);
        assert!(f.view.submitted.is_none());
    }
    assert_eq!(
        f.action(
            "ma-author-anisotropy-rotation",
            UiActionKind::EditCancelled,
            UiActionValue::None
        ),
        Some(Decision::Updated)
    );
    assert_eq!(f.view.draft, before_segment);
    assert_eq!(
        transmission_semantics(&mut f, "ma-author-cancel", eui::SemanticsAction::Activate),
        vec![Decision::Cancelled]
    );
    assert!(f.view.draft.is_none());
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        accepted
    );
    f.change("ma-author-anisotropy-strength", 0.7);
    f.change("ma-author-anisotropy-rotation", 0.123456789012345);
    f.change("ma-author-anisotropy-strength", 0.);
    let request = transmission_apply(&mut f);
    let mut expected = accepted;
    expected.extensions.anisotropy.rotation = 0.123456789012345;
    assert_eq!(request.definition, expected);
    assert_eq!(request.baseline, baseline);
    assert!(
        request
            .definition
            .textures
            .iter()
            .all(|binding| binding.existing_id.is_some())
    );
    let id = SequenceIdGenerator::new(781450).generate();
    let gui = request.semantic_request(id).unwrap();
    let headless = request
        .definition
        .semantic_request(
            request.baseline.version.asset,
            request.baseline.version.author_revision,
            id,
        )
        .unwrap();
    assert_eq!(gui, headless);
    assert_eq!(
        serde_json::to_value(request.definition.extensions).unwrap()["anisotropy"]["rotation"],
        serde_json::json!(0.123456789012345)
    );
    assert_eq!(f.author, before);
}
#[test]
fn anisotropy_mounted_clamp_typed_rejection_and_stale_readonly_preserve_author() {
    let mut f = transmission_fixture(0.);
    let before = f.author.clone();
    let rotation = f.view.control_id("ma-author-anisotropy-rotation").unwrap();
    f.ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(rotation, |widget| {
            let number = widget
                .as_any_mut()
                .downcast_mut::<eui::InputNumber>()
                .unwrap();
            // 挂载控件必须保留 f64 范围；f32 PI 超出作者合法范围，
            // 会让已夹取输入仍无法通过校验。
            assert_eq!(number.normalize_value(4.), std::f64::consts::PI);
            assert_eq!(number.normalize_value(-4.), -std::f64::consts::PI);
        })
        .expect("mounted anisotropy rotation control");
    for (key, input, expected) in [
        ("ma-author-anisotropy-strength", 2., 1.),
        ("ma-author-anisotropy-strength", -1., 0.),
        ("ma-author-anisotropy-rotation", 4., std::f64::consts::PI),
        ("ma-author-anisotropy-rotation", -4., -std::f64::consts::PI),
    ] {
        let decisions = transmission_semantics(
            &mut f,
            key,
            eui::SemanticsAction::SetValue(input.to_string()),
        );
        assert!(!decisions.is_empty());
        assert!(
            decisions
                .iter()
                .all(|decision| *decision == Decision::Updated)
        );
        let value = f.view.draft.as_ref().unwrap().extensions.anisotropy;
        assert_eq!(
            if key.ends_with("strength") {
                value.strength
            } else {
                value.rotation
            },
            expected
        );
    }
    f.change("ma-author-anisotropy-rotation", 0.25);
    let valid = f.view.draft.clone();
    for (key, values) in [
        (
            "ma-author-anisotropy-strength",
            [-0.01, 1.01, f64::NAN, f64::INFINITY],
        ),
        (
            "ma-author-anisotropy-rotation",
            [-4., 4., f64::NAN, f64::NEG_INFINITY],
        ),
    ] {
        assert_eq!(
            f.action(key, UiActionKind::EditStarted, UiActionValue::None),
            Some(Decision::Updated)
        );
        for value in values {
            assert_eq!(
                f.action(
                    key,
                    UiActionKind::ValueChanged,
                    UiActionValue::Number(value)
                ),
                Some(Decision::Rejected)
            );
            assert_eq!(f.view.draft, valid);
        }
        assert_eq!(
            f.action(key, UiActionKind::EditCancelled, UiActionValue::None),
            Some(Decision::Updated)
        );
    }
    let old = f.view.control_id("ma-author-anisotropy-strength").unwrap();
    f.baseline.lease.view_generation += 1;
    f.sync();
    assert!(f.view.draft.is_none());
    assert_eq!(
        f.view
            .action(&mut f.ui, &UiAction::new(old, UiActionKind::EditStarted)),
        Some(Decision::Rejected)
    );
    f.view
        .sync(
            &mut f.ui,
            Some(MaterialDefinitionInspectorFrame {
                base: MaterialInspectorFrame {
                    project: f.author.project,
                    asset: f.author.asset,
                    project_revision: f.author.project_revision,
                    author: Some(&f.author),
                    writable: false,
                    pending: false,
                    error: None,
                },
                baseline: Some(&f.baseline),
                source: None,
                textures: &f.options,
                options_generation: f.options_generation,
            }),
        )
        .unwrap();
    assert!(
        transmission_semantics(
            &mut f,
            "ma-author-anisotropy-strength",
            eui::SemanticsAction::SetValue("0.7".into())
        )
        .is_empty()
    );
    assert_eq!(
        f.action(
            "ma-author-anisotropy-strength",
            UiActionKind::EditStarted,
            UiActionValue::None
        ),
        Some(Decision::Rejected)
    );
    assert_eq!(f.author, before);
}

#[test]
fn sheen_live_draft_updates_cancel_and_apply_preserve_full_author_candidate() {
    let mut f = transmission_fixture(0.);
    let before = f.author.clone();
    let accepted = f.view.accepted.as_ref().unwrap().clone();
    for index in 1..=100 {
        let value = index as f64 / 101.;
        let decisions = transmission_semantics(
            &mut f,
            "ma-author-sheen-weight",
            eui::SemanticsAction::SetValue(value.to_string()),
        );
        assert!(!decisions.is_empty());
        assert!(decisions.iter().all(|d| *d == Decision::Updated));
        let candidate = f.view.definition_preview_candidate().unwrap();
        assert_eq!(candidate.definition.extensions.sheen.weight, value);
        assert_eq!(candidate.definition.textures, accepted.textures);
        assert_eq!(f.author, before);
        assert!(f.view.submitted.is_none());
    }
    assert_eq!(
        transmission_semantics(&mut f, "ma-author-cancel", eui::SemanticsAction::Activate),
        vec![Decision::Cancelled]
    );
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        accepted
    );
    for (key, value) in [
        ("ma-author-sheen-weight", 0.6),
        ("ma-author-sheen-roughness", 0.123456789012345),
    ] {
        f.change(key, value);
    }
    let tint = [124, 170, 231];
    f.change_color("ma-author-sheen-tint", [124, 170, 231, 255]);
    let request = transmission_apply(&mut f);
    assert_eq!(
        request.definition.extensions.sheen,
        cell_3d::asset::PbrSheen {
            weight: 0.6,
            roughness: 0.123456789012345,
            tint: tint.map(srgb_to_linear)
        }
    );
    assert_eq!(request.definition.textures, accepted.textures);
    assert_eq!(
        request.definition.extensions.transmission,
        accepted.extensions.transmission
    );
    assert_eq!(f.author, before);
    request
        .semantic_request(SequenceIdGenerator::new(789459).generate())
        .unwrap();
}

#[test]
fn subsurface_semantic_updates_are_drafts_cancel_and_apply_one_complete_command() {
    let mut f = transmission_fixture(0.);
    let original = f.author.clone();
    let accepted = f.view.accepted.as_ref().unwrap().clone();
    for i in 1..=100 {
        let decisions = transmission_semantics(
            &mut f,
            "ma-author-subsurface-weight",
            eui::SemanticsAction::SetValue((i as f64 / 101.).to_string()),
        );
        assert!(decisions.iter().all(|d| *d == Decision::Updated));
        assert_eq!(f.author, original);
        assert!(f.view.submitted.is_none());
    }
    assert_eq!(
        transmission_semantics(&mut f, "ma-author-cancel", eui::SemanticsAction::Activate),
        vec![Decision::Cancelled]
    );
    assert_eq!(
        f.view.definition_preview_candidate().unwrap().definition,
        accepted
    );
    for (key, value) in [
        ("weight", 0.6),
        ("radius-r", 0.123456789012345),
        ("radius-g", 0.2),
        ("radius-b", 0.3),
        ("scale", 0.45),
        ("anisotropy", -0.7),
    ] {
        f.change(&format!("ma-author-subsurface-{key}"), value);
    }
    let request = transmission_apply(&mut f);
    assert_eq!(
        request.definition.extensions.subsurface,
        cell_3d::asset::PbrSubsurface {
            weight: 0.6,
            radius: [0.123456789012345, 0.2, 0.3],
            scale: 0.45,
            anisotropy: -0.7
        }
    );
    assert_eq!(f.author, original);
}

#[test]
fn subsurface_invalid_values_preserve_the_last_valid_draft() {
    let mut f = transmission_fixture(0.);
    f.change("ma-author-subsurface-scale", 0.5);
    let valid = f.view.definition_preview_candidate().unwrap().definition;
    for (key, value) in [
        ("ma-author-subsurface-scale", 0.),
        ("ma-author-subsurface-radius-r", -1.),
        ("ma-author-subsurface-anisotropy", 0.91),
        ("ma-author-subsurface-weight", f64::NAN),
    ] {
        f.action(key, UiActionKind::EditStarted, UiActionValue::None);
        assert_eq!(
            f.action(
                key,
                UiActionKind::EditConfirmed,
                UiActionValue::Number(value)
            ),
            Some(Decision::Rejected)
        );
        assert_eq!(
            f.view.definition_preview_candidate().unwrap().definition,
            valid
        );
        f.action(key, UiActionKind::EditCancelled, UiActionValue::None);
    }
    assert!(f.view.submitted.is_none());
}

#[test]
fn idle_material_frames_do_not_reinvalidate_all_texture_and_pbr_select_layouts() {
    let mut f = Fixture::new();
    f.ui.runtime_mut()
        .scene_mut()
        .update(math::Vec2::new(800., 900.), eui::UiInput::default());
    let selects: Vec<_> = f
        .view
        .rows
        .fields
        .values()
        .filter(|control| control.kind == rows::Kind::Select)
        .map(|control| control.id)
        .collect();
    assert!(!selects.is_empty());
    for _ in 0..32 {
        f.sync();
    }
    for id in selects {
        f.ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                assert!(
                    !widget.invalidation().needs_layout(),
                    "unchanged material Select requested layout"
                );
            })
            .unwrap();
    }
}

#[test]
fn viewport_paint_preserves_focused_draft_across_scroll_and_popup_overlay() {
    fn scroll_id(widget: &dyn eui::Widget) -> Option<WidgetId> {
        if widget.as_any().is::<eui::widgets::ScrollView>() {
            return Some(widget.id());
        }
        let mut found = None;
        widget.visit_children(&mut |child| {
            if found.is_none() {
                found = scroll_id(child);
            }
        });
        found
    }
    let mut f = Fixture::new();
    let size = math::Vec2::new(360., 320.);
    let author = f.author.clone();
    let visible =
        f.ui.runtime_mut()
            .scene_mut()
            .update(size, eui::UiInput::default());
    fn cull(widget: &mut dyn eui::Widget, enabled: bool) -> bool {
        if let Some(rows) = widget.as_any_mut().downcast_mut::<eui::VBox>() {
            rows.set_viewport_culling(enabled);
            return true;
        }
        let mut found = false;
        widget.visit_children_mut(&mut |child| {
            if !found {
                found = cull(child, enabled);
            }
        });
        found
    }
    for enabled in [false, true] {
        f.ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(f.view.rows.view, |widget| {
                assert!(cull(widget, enabled));
            });
        let frame =
            f.ui.runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default());
        assert_eq!(
            frame.timings.layout_passes, 0,
            "paint policy cannot trigger layout"
        );
        if !enabled {
            // 渲染器同样拒绝完全裁剪的图元/字形。禁用容器捷径后应保持可见结果，
            // 不能故意恢复大量屏外输出作为基线。VBox 行绘制访问预算由其插桩视口测试覆盖；
            // 本集成测试保护表单语义。
            assert_eq!(visible.mesh.glyphs.len(), frame.mesh.glyphs.len());
            for (culled, full) in visible.mesh.glyphs.iter().zip(&frame.mesh.glyphs) {
                assert_eq!(
                    (
                        culled.min,
                        culled.max,
                        culled.color,
                        culled.clip_min,
                        culled.clip_max
                    ),
                    (full.min, full.max, full.color, full.clip_min, full.clip_max),
                    "container culling preserves every visible glyph and its clip"
                );
            }
            assert_eq!(
                visible.mesh.vertices, frame.mesh.vertices,
                "container culling preserves visible field geometry"
            );
            assert_eq!(visible.mesh.indices, frame.mesh.indices);
        }
    }
    let scroll = scroll_id(f.ui.runtime().scene().root()).unwrap();
    let editor = f.view.control_id("ma-author-roughness").unwrap();
    f.change("ma-author-roughness", 0.314159265358979);
    f.ui.runtime_mut().scene_mut().request_focus(editor);
    f.ui.runtime_mut()
        .scene_mut()
        .update(size, eui::UiInput::default());
    let draft = f.view.definition_preview_candidate().unwrap();
    for offset in [10000., 0.] {
        f.ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(scroll, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::widgets::ScrollView>()
                    .unwrap()
                    .set_scroll_offset(math::Vec2::new(0., offset));
            });
        let frame =
            f.ui.runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert_eq!(f.ui.runtime().scene().focused_widget(), Some(editor));
        assert_eq!(f.view.control_id("ma-author-roughness"), Some(editor));
        assert_eq!(f.view.definition_preview_candidate(), Some(draft.clone()));
        assert_eq!(f.author, author, "scroll never confirms the Draft");
    }
    // Select 的流式行移出视口后，打开的浮层仍由独立 portal 收集；
    // 裁剪不能移除其 overlay owner。
    let select = f.view.control_id("ma-author-alpha").unwrap();
    f.ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(select, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Select>()
                .unwrap()
                .set_open(true);
        });
    f.ui.runtime_mut()
        .scene_mut()
        .update(size, eui::UiInput::default());
    assert!(
        f.ui.runtime()
            .scene()
            .overlay_manager()
            .entries()
            .iter()
            .any(|entry| entry.owner == select)
    );
    assert_eq!(f.author, author);
    f.action(
        "ma-author-cancel",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    assert!(f.view.draft.is_none());
}

#[test]
fn read_error_before_author_frame_retires_old_controls_without_author_baseline() {
    let mut f = Fixture::new();
    let old = f.view.control_id("ma-author-roughness").unwrap();
    f.view
        .show_read_error(&mut f.ui, "asset.view denied")
        .unwrap();
    assert!(f.view.control_id("ma-author-roughness").is_none());
    assert!(f.view.preview_candidate().is_none());
    assert!(f.view.status_text().contains("asset.view denied"));
    assert_eq!(
        f.view
            .action(&mut f.ui, &UiAction::new(old, UiActionKind::EditStarted)),
        Some(Decision::Rejected)
    );
}

#[test]
fn material_projection_reads_only_the_edited_row_and_skips_collapsed_draft_fields() {
    let mut fixture = Fixture::new_collapsed();
    let roughness = fixture.view.control_id("ma-author-roughness").unwrap();
    assert_eq!(fixture.view.work().reads, 9);
    assert!(fixture.view.control_id("ma-author-ior").is_none());
    assert!(
        fixture
            .view
            .control_id("ma-texture-base_color-source")
            .is_none()
    );

    let before = fixture.view.work();
    fixture.change("ma-author-roughness", 0.37);
    let after = fixture.view.work();
    assert_eq!(after.reads - before.reads, 1);
    assert_eq!(after.writes - before.writes, 1);
    assert_eq!(after.reconciled_groups, before.reconciled_groups);
    assert_eq!(
        fixture.view.control_id("ma-author-roughness"),
        Some(roughness)
    );
    fixture.sync();
    assert_eq!(
        fixture.view.work(),
        after,
        "idle sync does not project fields"
    );
    assert!(fixture.view.cancel_draft(&mut fixture.ui));

    let before = fixture.view.work();
    fixture.group("reflection", true);
    let after = fixture.view.work();
    assert_eq!(after.reads - before.reads, 3);
    assert_eq!(after.mounted - before.mounted, 3);
    assert_eq!(after.reconciled_groups - before.reconciled_groups, 1);
    let retired = fixture.view.control_id("ma-author-ior").unwrap();
    fixture.change("ma-author-ior", 1.8);
    let before = fixture.view.work();
    fixture.group("reflection", false);
    let after = fixture.view.work();
    assert_eq!(after.reads, before.reads);
    assert_eq!(after.writes, before.writes);
    assert_eq!(after.unmounted - before.unmounted, 3);
    assert_eq!(
        fixture.view.control_id("ma-author-roughness"),
        Some(roughness)
    );
    assert_eq!(
        fixture.view.action(
            &mut fixture.ui,
            &UiAction::new(retired, UiActionKind::EditStarted)
        ),
        Some(Decision::Rejected)
    );
    assert!(fixture.view.cancel_draft(&mut fixture.ui));
    assert_eq!(fixture.view.work().reads, after.reads);
    assert_eq!(fixture.view.work().writes, after.writes);
    fixture.group("reflection", true);
    let reopened = fixture.view.control_id("ma-author-ior").unwrap();
    assert_ne!(reopened, retired);
    fixture
        .ui
        .runtime()
        .scene()
        .with_widget(reopened, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value(),
                fixture.view.accepted.as_ref().unwrap().extensions.ior
            );
        })
        .unwrap();
}

#[test]
fn material_acceptance_keeps_rows_through_pending_and_fresh_author_frames() {
    let mut fixture = Fixture::new_collapsed();
    fixture.group("textures", true);
    fixture.group("texture-base_color", true);
    let texture_source = fixture
        .view
        .control_id("ma-texture-base_color-source")
        .unwrap();
    let lease = fixture.baseline.lease;
    fixture
        .view
        .bind_active_material(Some((fixture.author.project, fixture.author.asset, lease)));
    let roughness = fixture.view.control_id("ma-author-roughness").unwrap();
    let metallic = fixture.view.control_id("ma-author-metallic").unwrap();
    fixture.change("ma-author-roughness", 0.37);
    let before = fixture.view.work();
    let request = fixture.apply();
    let after = fixture.view.work();
    assert_eq!(after.reads, before.reads);
    assert_eq!(after.writes, before.writes);
    assert_eq!(after.reconciled_groups, before.reconciled_groups);
    assert_eq!(
        fixture.action(
            "ma-author-metallic",
            UiActionKind::EditStarted,
            UiActionValue::None
        ),
        Some(Decision::Rejected)
    );
    assert!(fixture.view.segment.is_none());
    assert!(
        fixture
            .view
            .complete(&request.baseline, MaterialSubmissionResult::Applied)
    );
    let after_blocked = fixture.view.work();
    fixture.view.sync(&mut fixture.ui, None).unwrap();
    assert_eq!(fixture.view.work(), after_blocked);
    assert_eq!(
        fixture.view.control_id("ma-author-roughness"),
        Some(roughness)
    );
    assert!(fixture.view.preview_candidate().is_none());

    let mut material = before_material(&fixture.author);
    material
        .model
        .apply_base_parameters(request.definition.base)
        .unwrap();
    fixture.author.document.bytes = Arc::new(
        AssetDocument::new(AssetData::Material(material))
            .encode()
            .unwrap(),
    )
    .into();
    fixture.author.document.revision += 1;
    fixture.author.document.dirty = true;
    fixture.baseline.version.author_revision = fixture.author.document.revision;
    fixture.baseline.author_fingerprint = db::BlobId::for_bytes(&fixture.author.document.bytes);
    fixture.baseline.dirty = true;
    fixture.options_generation += 1;
    fixture.sync();
    assert_eq!(fixture.view.work().reads, after_blocked.reads);
    assert_eq!(fixture.view.work().writes, after_blocked.writes);
    assert_eq!(
        fixture.view.work().reconciled_groups,
        after_blocked.reconciled_groups
    );
    assert_eq!(
        fixture.view.control_id("ma-author-roughness"),
        Some(roughness)
    );
    assert_eq!(
        fixture.view.control_id("ma-author-metallic"),
        Some(metallic)
    );
    assert_eq!(
        fixture
            .view
            .preview_candidate()
            .unwrap()
            .parameters
            .roughness,
        0.37
    );

    assert_eq!(
        fixture.view.control_id("ma-texture-base_color-source"),
        Some(texture_source)
    );

    fixture.options.swap(0, 1);
    fixture.sync();
    assert_ne!(
        fixture.view.control_id("ma-texture-base_color-source"),
        Some(texture_source)
    );
    let late = UiAction::new(texture_source, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(eui::UiSelectionKey::Text("texture-0".into())),
        },
    );
    assert_eq!(
        fixture.view.action(&mut fixture.ui, &late),
        Some(Decision::Rejected)
    );
    assert!(fixture.view.draft.is_none());

    let before_hidden = fixture.view.work();
    fixture.view.set_visible(false);
    fixture.sync();
    assert_eq!(fixture.view.work().reads, before_hidden.reads);
    assert_eq!(fixture.view.work().writes, before_hidden.writes);
    assert!(fixture.view.control_id("ma-author-roughness").is_none());
    assert_eq!(
        fixture
            .view
            .preview_candidate()
            .unwrap()
            .parameters
            .roughness,
        0.37
    );
}

#[test]
fn hiding_the_panel_retires_the_active_edit_and_keeps_the_completed_draft() {
    let mut fixture = Fixture::new_collapsed();
    fixture.change("ma-author-metallic", 0.37);
    let old = fixture.view.control_id("ma-author-roughness").unwrap();
    assert_eq!(
        fixture.action(
            "ma-author-roughness",
            UiActionKind::EditStarted,
            UiActionValue::None
        ),
        Some(Decision::Updated)
    );
    assert_eq!(
        fixture.action(
            "ma-author-roughness",
            UiActionKind::ValueChanged,
            UiActionValue::Number(0.77)
        ),
        Some(Decision::Updated)
    );
    let before = fixture.view.work();
    fixture.view.set_visible(false);
    fixture.sync();
    assert!(fixture.view.segment.is_none());
    assert_eq!(fixture.view.work().reads, before.reads);
    assert_eq!(fixture.view.work().writes, before.writes);
    assert_eq!(
        fixture.view.action(
            &mut fixture.ui,
            &UiAction::new(old, UiActionKind::EditConfirmed)
        ),
        Some(Decision::Rejected)
    );
    fixture.view.set_visible(true);
    fixture.sync();
    let candidate = fixture.view.preview_candidate().unwrap();
    assert_eq!(candidate.parameters.metallic, 0.37);
    assert_eq!(candidate.parameters.roughness, 0.6);
    assert_ne!(fixture.view.control_id("ma-author-roughness"), Some(old));
    assert_eq!(fixture.apply().definition.base, candidate.parameters);
}

#[test]
fn material_color_rows_use_native_rgb_and_one_preset_row() {
    let fixture = Fixture::new();
    for (name, show_alpha) in [
        ("ma-author-base-color", true),
        ("ma-author-emissive-color", false),
        ("ma-author-specular-color", false),
        ("ma-author-clearcoat-tint", false),
        ("ma-author-sheen-tint", false),
        ("ma-author-volume-color", false),
    ] {
        let id = fixture.view.control_id(name).unwrap();
        fixture
            .ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
                assert_eq!(picker.format(), eui::ColorFormat::Rgb);
                assert_eq!(picker.show_alpha(), show_alpha);
                assert!(!picker.allow_clear());
                assert_eq!(picker.preset_groups().len(), 1);
                let presets = &picker.preset_groups()[0];
                assert_eq!(presets.label, "常用颜色");
                assert!(presets.default_open);
                assert_eq!(presets.colors.len(), picker.style().preset_columns);
            })
            .unwrap();
    }
    let id = fixture
        .view
        .control_id("ma-author-subsurface-radius-r")
        .unwrap();
    fixture
        .ui
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            assert!(widget.as_any().is::<eui::InputNumber>());
        })
        .unwrap();
}

#[test]
fn material_color_native_preset_preserves_nonopaque_base_alpha_on_confirm() {
    let mut fixture = Fixture::new_collapsed();
    let size = math::Vec2::new(640., 700.);
    let picker = fixture.view.control_id("ma-author-base-color").unwrap();
    let exact = fixture.view.accepted.as_ref().unwrap().base.base_color;
    let original = fixture.author.clone();

    fn click(fixture: &mut Fixture, size: math::Vec2, point: math::Vec2) -> Vec<UiAction> {
        let mut received = Vec::new();
        for (pressed, released) in [(true, false), (false, true)] {
            let frame = fixture.ui.runtime_mut().scene_mut().update(
                size,
                eui::UiInput {
                    window_focused: Some(true),
                    pointer: Some(eui::PointerState {
                        position: point,
                        pressed,
                        released,
                    }),
                    pointer_pressed: pressed,
                    ..Default::default()
                },
            );
            for action in frame.actions {
                fixture.view.action(&mut fixture.ui, &action);
                received.push(action);
            }
        }
        received
    }

    fixture
        .ui
        .runtime_mut()
        .scene_mut()
        .update(size, eui::UiInput::default());
    let trigger = fixture
        .ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| {
            let rect = widget.widget_state().bounds;
            (rect.min + rect.max) * 0.5
        })
        .unwrap();
    assert!(
        click(&mut fixture, size, trigger)
            .iter()
            .any(|action| { action.source == picker && action.kind == UiActionKind::Opened })
    );
    assert!(
        fixture.view.draft.is_none(),
        "opening must preserve exact author bytes"
    );
    let preset = fixture
        .ui
        .runtime()
        .scene()
        .with_widget(picker, |widget| {
            let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
            let popup = picker.popup_bounds().expect("native color popup");
            let style = picker.style();
            math::Vec2::new(
                popup.min.x + style.popup_padding.x + style.preset_size * 0.5,
                // Grouped presets are laid out one section gap beyond the value row.
                popup.max.y - style.popup_padding.y - style.preset_gap - style.preset_size * 0.5
                    + style.section_gap,
            )
        })
        .unwrap();
    assert_eq!(
        fixture.ui.runtime().scene().hit_test_widget(preset),
        Some(picker)
    );
    for _ in 0..2 {
        let actions = click(&mut fixture, size, preset);
        assert!(
            actions.iter().any(|action| {
                action.source == picker
                    && action.kind == UiActionKind::ValueChanged
                    && matches!(
                        action.value,
                        UiActionValue::Color {
                            source: Some(UiColorSource::Preset(0)),
                            ..
                        }
                    )
            }),
            "preset click actions at {preset:?}: {actions:?}"
        );
        assert!(actions.iter().any(|action| {
            action.source == picker
                && action.kind == UiActionKind::EditConfirmed
                && matches!(action.value, UiActionValue::Color { source: None, .. })
        }));
        let draft = fixture.view.definition_preview_candidate().unwrap();
        assert_eq!(draft.definition.base.base_color, [1., 1., 1., exact[3]]);
        assert!(fixture.view.segment.is_none());
        assert_eq!(fixture.author, original);
    }
    let request = fixture.apply();
    assert_eq!(request.definition.base.base_color, [1., 1., 1., exact[3]]);
    assert_eq!(fixture.author, original);
}

#[test]
fn material_color_preserves_untouched_linear_channels_and_hdr_drag_scale() {
    let mut fixture = Fixture::new_collapsed();
    let accepted = fixture.view.accepted.as_ref().unwrap().clone();
    let base = "ma-author-base-color";
    let exact_swatch = form::ColorField::Base.swatch(&accepted).to_rgba();
    fixture.change_color(base, exact_swatch);
    assert!(fixture.view.draft.is_none());

    let mut alpha = exact_swatch;
    alpha[3] = 128;
    let sample = UiActionValue::Color {
        rgba: alpha,
        source: Some(UiColorSource::Alpha),
    };
    fixture.action(base, UiActionKind::EditStarted, UiActionValue::None);
    assert_eq!(
        fixture.action(base, UiActionKind::ValueChanged, sample),
        Some(Decision::Updated)
    );
    assert_eq!(
        fixture.action(
            base,
            UiActionKind::EditConfirmed,
            UiActionValue::Color {
                rgba: alpha,
                source: None
            }
        ),
        Some(Decision::Updated)
    );
    let mut expected = accepted.base.base_color;
    expected[3] = f64::from(alpha[3]) / 255.;
    assert_eq!(
        fixture.view.draft.as_ref().unwrap().base.base_color,
        expected
    );
    assert!(fixture.view.cancel_draft(&mut fixture.ui));

    let emissive = "ma-author-emissive-color";
    assert!(fixture.view.control_id("ma-author-emissive-r").is_none());
    fixture.action(emissive, UiActionKind::EditStarted, UiActionValue::None);
    for rgb in [
        [200, 80, 120],
        [180, 60, 110],
        [200, 80, 120],
        [200, 80, 120],
    ] {
        let before = fixture.view.work();
        let [r, g, b] = rgb;
        assert_eq!(
            fixture.action(
                emissive,
                UiActionKind::ValueChanged,
                UiActionValue::Color {
                    rgba: [r, g, b, 255],
                    source: Some(UiColorSource::Palette)
                },
            ),
            Some(Decision::Updated)
        );
        assert_eq!(fixture.view.work().reads - before.reads, 1);
        assert_eq!(
            fixture.view.draft.as_ref().unwrap().base.emissive,
            rgb.map(|value| 4. * srgb_to_linear(value))
        );
    }
    fixture.group("base", false);
    assert!(fixture.view.segment.is_none());
    assert!(
        fixture.view.draft.is_none(),
        "collapsing a color returns a pristine author candidate"
    );
    fixture.group("base", true);
    fixture.group("hdr", true);
    fixture.change("ma-author-emissive-r", 12.123456789012345);
    assert_eq!(
        fixture.apply().definition.base.emissive,
        [12.123456789012345, 0., 1.]
    );
}
