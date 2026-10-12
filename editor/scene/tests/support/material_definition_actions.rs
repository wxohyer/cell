//! Real Desktop Project tests included by material_actions to share its fixture.
use super::*;
use scene_editor::{MaterialDefinitionEdit, MaterialTextureBindingEdit};

fn candidate(author: &cell_project::ProjectAuthorDocument) -> MaterialDefinitionEdit {
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    MaterialDefinitionEdit::from_material(&material).unwrap()
}
fn request(
    asset: AssetId,
    revision: u64,
    candidate: &MaterialDefinitionEdit,
) -> SemanticActionRequest {
    candidate
        .semantic_request(asset, revision, SequenceIdGenerator::new(981321).generate())
        .unwrap()
}
async fn prepare(
    s: &DesktopProjectSession,
    asset: AssetId,
    candidate: &MaterialDefinitionEdit,
) -> Option<cell_project::ProjectPreparedCommand> {
    ThreeDResourceAdapter::prepare_material_action(
        s,
        s.manifest().project_id,
        asset,
        s.revision(),
        request(asset, author(s, asset).await.document.revision, candidate),
        "Whole material".into(),
        OperationContext::default(),
    )
    .await
    .unwrap()
}
fn new_binding(texture: AssetRef, usage: TextureUsage) -> MaterialTextureBindingEdit {
    let mut value = MaterialTextureBindingEdit::from(&binding(texture, usage));
    value.existing_id = None;
    value
}

#[test]
fn definition_one_transaction_all_fields_seven_identities_diffs_history_and_reopen() {
    pollster::block_on(async {
        let temp = tempfile::Builder::new()
            .prefix("definition-project-")
            .tempdir()
            .unwrap();
        let root = temp.path().join("Definition.cell");
        let (session, asset) = material_project(&root).await;
        let pin = import_texture(&session, "Texture").await;
        let baseline = author(&session, asset).await;
        let old_history = session.history_state();
        let mut edit = candidate(&baseline);
        edit.base.base_color = [0.6, 0.2, 0.9, 0.75];
        edit.extensions = PbrExtensions {
            sheen: PbrSheen {
                weight: 0.35,
                roughness: 0.123456789012345,
                tint: [0.25, 0.5, 0.75],
            },
            ior: 0.,
            specular_weight: 0.7,
            specular_color: [2., 3., 4.],
            transmission: PbrTransmission {
                factor: 0.123456789012345,
                ..Default::default()
            },
            clearcoat: PbrClearcoat {
                weight: 0.25,
                roughness: 0.125,
                ior: 0.,
                tint: [0.25, 0.5, 0.75],
            },
            volume: PbrVolume {
                attenuation_color: [0.25, 0.5, 0.75],
                attenuation_distance: 2.25,
            },
            anisotropy: PbrAnisotropy {
                strength: 0.65,
                rotation: 0.123456789012345,
            },
            subsurface: PbrSubsurface {
                weight: 0.45,
                radius: [0.12, 0.34, 0.56],
                scale: 0.789012345678901,
                anisotropy: -0.65,
            },
        };
        edit.alpha = AlphaMode::Mask {
            cutoff: 0.123456789,
        };
        edit.double_sided = false;
        for (index, usage) in [
            TextureUsage::BaseColor,
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Occlusion,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor,
        ]
        .into_iter()
        .enumerate()
        {
            let mut texture = new_binding(pin, usage);
            if index == 2 {
                texture.texture.revision = None;
            }
            texture.uv_set = (index % 4) as u8;
            texture.transform.offset = [-1.25, index as f64];
            edit.textures.push(texture);
        }
        let cancelled = prepare(&session, asset, &edit).await.unwrap();
        assert_eq!(author(&session, asset).await, baseline);
        assert_eq!(session.history_state(), old_history);
        drop(cancelled);
        let plan = prepare(&session, asset, &edit).await.unwrap();
        let stale = prepare(&session, asset, &edit).await.unwrap();
        let changes = plan
            .preview()
            .changes
            .iter()
            .filter_map(|change| match change {
                cell_project::ProjectChange::Semantic { diff, .. } => Some(diff),
                _ => None,
            })
            .flat_map(|diff| &diff.changes)
            .collect::<Vec<_>>();
        assert_eq!(
            changes
                .iter()
                .filter(|change| matches!(change, cell_semantics::SemanticChange::NodeAdded { .. }))
                .count(),
            7
        );
        for field in [
            "material.alpha",
            "material.double_sided",
            "material.textures",
            "material.pbr.extensions",
        ] {
            assert!(changes.iter().any(|change| matches!(change, cell_semantics::SemanticChange::PropertyChanged { property, .. } if property.as_str() == field)), "missing {field}");
        }
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let applied = author(&session, asset).await;
        assert_eq!(session.history_state().undo_len, old_history.undo_len + 1);
        let result = candidate(&applied);
        assert_eq!(result.base, edit.base);
        assert_eq!(result.extensions, edit.extensions);
        let legacy_noop = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            session.revision(),
            super::extension_value_request(asset, applied.document.revision, result.extensions),
            "Legacy three fields preserve thin sheet".into(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert!(legacy_noop.is_none());
        assert_eq!(author(&session, asset).await, applied);
        assert_eq!(result.alpha, edit.alpha);
        assert_eq!(result.double_sided, edit.double_sided);
        let ids = result
            .textures
            .iter()
            .map(|binding| binding.existing_id.as_ref().unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids.len(), 7);
        assert!(ids.iter().all(|id| id.as_str().starts_with("md1-")));
        for (actual, desired) in result.textures.iter().zip(&edit.textures) {
            let mut actual = actual.clone();
            actual.existing_id = None;
            assert_eq!(&actual, desired);
        }
        let stale = session.apply_prepared(stale).await;
        assert!(
            stale.is_err()
                || stale.is_ok_and(|result| result.status != ProjectCommandStatus::Applied)
        );
        assert_eq!(author(&session, asset).await, applied);
        let history = session.history_state();
        assert!(prepare(&session, asset, &result).await.is_none());
        assert_eq!(session.history_state(), history);
        for (command, expected) in [
            (ProjectCommand::Undo, &baseline.document),
            (ProjectCommand::Redo, &applied.document),
        ] {
            assert_eq!(
                session
                    .execute_command(command, "Definition history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&session, asset).await.document, expected);
        }
        // Remove and recreate one usage; retired binding identity is rejected.
        let mut removed = result.clone();
        removed.textures.remove(0);
        assert_eq!(
            session
                .apply_prepared(prepare(&session, asset, &removed).await.unwrap())
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let current = author(&session, asset).await;
        reject_texture(
            &session,
            asset,
            request(asset, current.document.revision, &result),
        )
        .await;
        let mut replacement = candidate(&current);
        replacement
            .textures
            .push(new_binding(pin, TextureUsage::BaseColor));
        assert_eq!(
            session
                .apply_prepared(prepare(&session, asset, &replacement).await.unwrap())
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let final_author = author(&session, asset).await;
        assert_ne!(
            candidate(&final_author)
                .textures
                .last()
                .unwrap()
                .existing_id,
            result.textures[0].existing_id
        );
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save definition".into()
                    },
                    "Save definition"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let saved_bytes = author(&session, asset).await.document.bytes.clone();
        drop(session);
        let readonly = open(&root, ProjectAccessMode::ReadOnly).await;
        let opened = author(&readonly, asset).await;
        assert_eq!(opened.document.bytes, saved_bytes);
        let mut denied = candidate(&opened);
        denied.double_sided = !denied.double_sided;
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &readonly,
                readonly.manifest().project_id,
                asset,
                readonly.revision(),
                request(asset, opened.document.revision, &denied),
                "Denied".into(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
    });
}

#[test]
fn solid_volume_one_transaction_cancel_legacy_history_save_and_reopen() {
    pollster::block_on(async {
        let qa = std::path::Path::new(
            "/Volumes/App/codex/Cell-raytrace-qa/rt6/advanced-materials-integration-01/author-merge/project-tests",
        );
        std::fs::create_dir_all(qa).unwrap();
        let temporary = tempfile::Builder::new()
            .prefix("solid-volume-")
            .tempdir_in(qa)
            .unwrap();
        let root = temporary.path().join("SolidVolume.cell");
        let (session, asset) = material_project(&root).await;
        let baseline = author(&session, asset).await;
        let history = session.history_state();
        let mut edit = candidate(&baseline);
        edit.extensions.transmission = PbrTransmission {
            profile: PbrTransmissionProfile::Solid,
            factor: 1.,
        };
        edit.extensions.ior = 1.5;
        edit.extensions.volume = PbrVolume {
            attenuation_color: [0.125, 0.5, 0.75],
            attenuation_distance: 0.123456789012345,
        };
        let cancelled = prepare(&session, asset, &edit).await.unwrap();
        drop(cancelled);
        assert_eq!(author(&session, asset).await, baseline);
        assert_eq!(session.history_state(), history);
        let plan = prepare(&session, asset, &edit).await.unwrap();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let applied = author(&session, asset).await;
        assert_eq!(candidate(&applied), edit);
        assert_eq!(session.history_state().undo_len, history.undo_len + 1);
        for (command, expected) in [
            (ProjectCommand::Undo, &baseline.document),
            (ProjectCommand::Redo, &applied.document),
        ] {
            assert_eq!(
                session
                    .execute_command(command, "Solid material history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&session, asset).await.document, expected);
        }
        let mut legacy_value = edit.extensions;
        legacy_value.ior = 2.;
        let legacy = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            session.revision(),
            extension_value_request(asset, applied.document.revision, legacy_value),
            "Change IOR only".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            session.apply_prepared(legacy).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let updated = author(&session, asset).await;
        assert_eq!(
            candidate(&updated).extensions.volume,
            edit.extensions.volume
        );
        assert_eq!(
            candidate(&updated).extensions.transmission,
            edit.extensions.transmission
        );
        assert_eq!(candidate(&updated).extensions.ior, 2.);
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save solid material".into()
                    },
                    "Save solid material"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&session, asset).await.document.bytes;
        drop(session);
        let readonly = open(&root, ProjectAccessMode::ReadOnly).await;
        let reopened = author(&readonly, asset).await;
        assert_eq!(reopened.document.bytes, saved);
        let reopened = candidate(&reopened);
        assert_eq!(reopened.extensions.volume, edit.extensions.volume);
        assert_eq!(
            reopened.extensions.transmission.profile,
            PbrTransmissionProfile::Solid
        );
    });
}

#[test]
fn definition_preflight_identity_roles_budget_and_cancel_leave_author_unchanged() {
    pollster::block_on(async {
        let temp = tempfile::Builder::new()
            .prefix("definition-preflight-")
            .tempdir()
            .unwrap();
        let (session, asset) = material_project(&temp.path().join("Preflight.cell")).await;
        let pin = import_texture(&session, "Texture").await;
        let baseline = author(&session, asset).await;
        let mut edit = candidate(&baseline);
        edit.textures = vec![
            new_binding(pin, TextureUsage::BaseColor),
            new_binding(pin, TextureUsage::Normal),
        ];
        assert_eq!(
            session
                .apply_prepared(prepare(&session, asset, &edit).await.unwrap())
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let baseline = author(&session, asset).await;
        let good = candidate(&baseline);
        let mut bads = vec![];
        let mut bad = good.clone();
        bad.textures.swap(0, 1);
        bads.push(bad);
        let mut bad = good.clone();
        bad.textures[0].existing_id = Some(LocalId::new("invented").unwrap());
        bads.push(bad);
        let mut bad = good.clone();
        bad.textures[0].usage = TextureUsage::Emissive;
        bad.textures[0].channels = TextureChannels::Rgb;
        bads.push(bad);
        let mut bad = good.clone();
        bad.textures[0].color_space = ColorSpace::Linear;
        bads.push(bad);
        let mut bad = good.clone();
        bad.textures.push(bad.textures[0].clone());
        bads.push(bad);
        let mut bad = good.clone();
        bad.textures[0].uv_set = 4;
        bads.push(bad);
        let mut bad = good.clone();
        bad.textures[0].texture = AssetRef {
            asset,
            revision: None,
        };
        bads.push(bad);
        for bad in bads {
            reject_texture(
                &session,
                asset,
                request(asset, baseline.document.revision, &bad),
            )
            .await;
        }
        let mut raw = request(asset, baseline.document.revision, &good);
        let SemanticValue::Object(value) = raw.arguments.get_mut(&name("definition")).unwrap()
        else {
            panic!()
        };
        value.insert(name("padding"), SemanticValue::Text("x".repeat(16 * 1024)));
        reject_texture(&session, asset, raw).await;
        let mut edit = good.clone();
        edit.double_sided = !edit.double_sided;
        let cancel = OperationContext::default();
        cancel.cancellation.cancel();
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &session,
                session.manifest().project_id,
                asset,
                session.revision(),
                request(asset, baseline.document.revision, &edit),
                "Cancelled".into(),
                cancel
            )
            .await
            .is_err()
        );
        let context = OperationContext {
            byte_budget: Some(1),
            ..Default::default()
        };
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &session,
                session.manifest().project_id,
                asset,
                session.revision(),
                request(asset, baseline.document.revision, &edit),
                "Budget".into(),
                context
            )
            .await
            .is_err()
        );
        assert_eq!(author(&session, asset).await, baseline);
    });
}

#[test]
fn anisotropy_definition_disable_preserves_rotation_history_cancel_save_and_reopen() {
    pollster::block_on(async {
        let qa = std::path::Path::new(
            "/Volumes/App/codex/Cell-raytrace-qa/rt6/advanced-materials-integration-01/author-merge/project-tests",
        );
        std::fs::create_dir_all(qa).unwrap();
        let temporary = tempfile::Builder::new()
            .prefix("anisotropy-")
            .tempdir_in(qa)
            .unwrap();
        let root = temporary.path().join("Anisotropy.cell");
        let (session, asset) = material_project(&root).await;
        let baseline = author(&session, asset).await;
        let history = session.history_state();
        let mut edit = candidate(&baseline);
        edit.extensions.anisotropy = PbrAnisotropy {
            strength: 0.7,
            rotation: 0.123456789012345,
        };
        let cancelled = prepare(&session, asset, &edit).await.unwrap();
        drop(cancelled);
        assert_eq!(author(&session, asset).await, baseline);
        assert_eq!(session.history_state(), history);
        let plan = prepare(&session, asset, &edit).await.unwrap();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let applied = author(&session, asset).await;
        assert_eq!(candidate(&applied), edit);
        assert_eq!(session.history_state().undo_len, history.undo_len + 1);
        assert!(prepare(&session, asset, &edit).await.is_none());
        for (command, expected) in [
            (ProjectCommand::Undo, &baseline.document),
            (ProjectCommand::Redo, &applied.document),
        ] {
            assert_eq!(
                session
                    .execute_command(command, "Anisotropy history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&session, asset).await.document, expected);
        }
        edit.extensions.anisotropy.strength = 0.;
        let plan = prepare(&session, asset, &edit).await.unwrap();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(session.history_state().undo_len, history.undo_len + 2);
        let disabled = author(&session, asset).await;
        assert_eq!(candidate(&disabled), edit);
        assert!(!edit.extensions.anisotropy.is_neutral());
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "保存各向异性旋转".into()
                    },
                    "保存材质"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&session, asset).await;
        assert!(!saved.document.dirty);
        drop(session);
        let reopened = open(&root, ProjectAccessMode::ReadOnly).await;
        let restored = author(&reopened, asset).await;
        assert_eq!(restored.document.bytes, saved.document.bytes);
        assert_eq!(candidate(&restored), edit);
    });
}

#[test]
fn subsurface_one_transaction_cancel_legacy_history_save_and_reopen() {
    pollster::block_on(async {
        let qa = std::path::Path::new(
            "/Volumes/App/codex/Cell-raytrace-qa/rt6/advanced-materials-integration-01/author-merge/project-tests",
        );
        std::fs::create_dir_all(qa).unwrap();
        let temporary = tempfile::Builder::new()
            .prefix("subsurface-")
            .tempdir_in(qa)
            .unwrap();
        let root = temporary.path().join("Subsurface.cell");
        let (session, asset) = material_project(&root).await;
        let baseline = author(&session, asset).await;
        let history = session.history_state();
        let mut edit = candidate(&baseline);
        edit.extensions.subsurface = cell_3d::asset::PbrSubsurface {
            weight: 0.7,
            radius: [0.123456789012345, 0.4, 0.6],
            scale: 0.25,
            anisotropy: 0.65,
        };
        let cancelled = prepare(&session, asset, &edit).await.unwrap();
        drop(cancelled);
        assert_eq!(author(&session, asset).await, baseline);
        assert_eq!(session.history_state(), history);
        let plan = prepare(&session, asset, &edit).await.unwrap();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let applied = author(&session, asset).await;
        assert_eq!(candidate(&applied), edit);
        assert_eq!(session.history_state().undo_len, history.undo_len + 1);
        for (command, expected) in [
            (ProjectCommand::Undo, &baseline.document),
            (ProjectCommand::Redo, &applied.document),
        ] {
            assert_eq!(
                session
                    .execute_command(command, "Subsurface material history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&session, asset).await.document, expected);
        }
        let mut legacy_value = edit.extensions;
        legacy_value.ior = 2.;
        let legacy = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            session.revision(),
            extension_value_request(asset, applied.document.revision, legacy_value),
            "Change IOR only".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            session.apply_prepared(legacy).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let updated = author(&session, asset).await;
        assert_eq!(
            candidate(&updated).extensions.subsurface,
            edit.extensions.subsurface
        );
        assert_eq!(
            candidate(&updated).extensions.transmission,
            edit.extensions.transmission
        );
        assert_eq!(candidate(&updated).extensions.ior, 2.);
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save subsurface material".into()
                    },
                    "Save subsurface material"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&session, asset).await.document.bytes;
        drop(session);
        let readonly = open(&root, ProjectAccessMode::ReadOnly).await;
        let reopened = author(&readonly, asset).await;
        assert_eq!(reopened.document.bytes, saved);
        let reopened = candidate(&reopened);
        assert_eq!(reopened.extensions.subsurface, edit.extensions.subsurface);
        assert_eq!(
            reopened.extensions.transmission.profile,
            PbrTransmissionProfile::ThinSheet
        );
    });
}
