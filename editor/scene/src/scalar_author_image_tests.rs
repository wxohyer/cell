use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectEditCursor, ProjectSessionAuthorImage, ProjectWorkingCopy};

fn fixture() -> (
    SceneResourceSnapshot,
    ProjectSessionAuthorImage,
    SceneEntityId,
) {
    let mut ids = SequenceIdGenerator::new(91_000_000);
    let project = ids.generate();
    let scene_asset = ids.generate();
    let saved_revision = ids.generate();
    let model_asset = ids.generate();
    let model_version = ResourceVersion {
        asset: model_asset,
        revision: ids.generate(),
    };
    let cursor = ProjectEditCursor {
        session: ids.generate(),
        seq: 22,
    };
    let mut blocks = BTreeMap::new();
    let mut model_blocks = Vec::new();
    let mut positions = Vec::new();
    for value in [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
        positions.extend(value.to_le_bytes());
    }
    let mut indices = Vec::new();
    for value in [0_u32, 1, 2] {
        indices.extend(value.to_le_bytes());
    }
    for (role, bytes) in [("positions", positions), ("indices", indices)] {
        let blob = BlobId::for_bytes(&bytes);
        model_blocks.push(DataBlock {
            role: role.into(),
            blob,
            len: bytes.len() as u64,
        });
        blocks.insert(blob, Arc::<[u8]>::from(bytes));
    }
    let stream = |role: &str, format: ElementFormat, stride: u32, len: u64| TypedStream {
        format,
        count: 3,
        stride,
        chunks: vec![BlobSpan {
            role: role.into(),
            offset: 0,
            len,
        }],
    };
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: model_blocks,
        nodes: vec![ModelNode {
            id: LocalId::new("node").unwrap(),
            name: "Triangle".into(),
            parent: None,
            transform: Default::default(),
            mesh: Some(LocalId::new("mesh").unwrap()),
        }],
        meshes: vec![ModelMesh {
            id: LocalId::new("mesh").unwrap(),
            primitives: vec![MeshPrimitive {
                id: LocalId::new("primitive").unwrap(),
                positions: stream("positions", ElementFormat::F32x3, 12, 36),
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: stream("indices", ElementFormat::U32, 4, 12),
                material_slot: None,
                bounds: Bounds {
                    min: [0., 0., 0.],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
        thumbnail_view: Default::default(),
    };
    model.validate().unwrap();
    let model_hash = BlobId::for_bytes(&serde_json::to_vec(&model).unwrap());
    let mut resources = SceneProjectionResources::default();
    resources.models.insert(
        model_asset,
        Arc::new(Versioned {
            version: model_version,
            document: model,
        }),
    );
    let mut scene = SceneDocument::new("Scalar lease");
    let entity = scene.create_entity(&mut ids, None, "Triangle").unwrap();
    scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::MeshRenderer {
                model: model_asset,
                material_bindings: vec![],
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    let bytes = serde_json::to_vec(&scene).unwrap();
    let published_revision = ProjectRevision::new(11);
    let projection =
        project_static_scene(&scene, &resources, Default::default(), &|| false).unwrap();
    assert_eq!(projection.draws.len(), 1);
    let snapshot = SceneResourceSnapshot {
        project_revision: published_revision,
        author_revision: 7,
        author_dirty: false,
        provenance: Some(crate::SceneSnapshotProvenance {
            root_domain: "cell.scene".into(),
            author: SceneSourceProvenance::Author {
                project_revision: published_revision,
                document_revision: 7,
                fingerprint: BlobId::for_bytes(&bytes),
                dirty: false,
                saved_revision: Some(saved_revision),
                author_cursor: Some(cursor),
            },
            resources: BTreeMap::from([(
                model_version,
                SceneSourceProvenance::Published {
                    revision: model_version.revision,
                    content_hash: model_hash,
                },
            )]),
        }),
        stats: SceneSnapshotStats {
            descriptor_bytes_read: 111,
            resource_bytes_read: 48,
            unique_resource_bytes: 48,
            authorization_bytes_read: 13,
            payload_content_hashes: 2,
            payload_content_hash_bytes: 48,
            payload_role_validations: 2,
            ..Default::default()
        },
        runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
            project,
            scene_asset,
            scene,
            resources,
            effects: Default::default(),
            effect_models: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations: Default::default(),
            gaussians: Default::default(),
            audios: Default::default(),
            blocks,
            current_versions: BTreeMap::from([(model_asset, model_version)]),
            projection,
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            residency_generation: 5,
            readiness: BTreeMap::from([(model_version, SceneResourceReadiness::Ready)]),
            root_kind: editor_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
    };
    let mut changed = snapshot.scene.clone();
    changed
        .set_transform(
            entity,
            SceneTransform {
                translation: [3., 4., 5.],
                ..Default::default()
            },
        )
        .unwrap();
    let image = ProjectSessionAuthorImage {
        project,
        asset: scene_asset,
        published_revision,
        cursor: ProjectEditCursor {
            seq: cursor.seq + 1,
            ..cursor
        },
        document: ProjectWorkingCopy {
            domain: "cell.scene".into(),
            revision: 8,
            bytes: serde_json::to_vec(&changed).unwrap().into(),
            dirty: true,
        },
    };
    (snapshot, image, entity)
}

#[test]
fn accepted_image_preserves_exact_lease_hash_old_snapshot_and_loaded_arcs() {
    let (before, image, entity) = fixture();
    let original_scene = before.scene.clone();
    let original_source = before.provenance.clone();
    let after = before
        .with_scalar_author_image(&image, Default::default())
        .unwrap();
    let saved_revision = match before.author_provenance().unwrap() {
        SceneSourceProvenance::Author { saved_revision, .. } => *saved_revision,
        _ => panic!("author fixture"),
    };
    assert_eq!(
        after.author_provenance(),
        Some(&SceneSourceProvenance::Author {
            project_revision: image.published_revision,
            document_revision: image.document.revision,
            fingerprint: BlobId::for_bytes(&image.document.bytes),
            dirty: image.document.dirty,
            saved_revision,
            author_cursor: Some(image.cursor),
        })
    );
    assert_ne!(after.author_provenance(), before.author_provenance());
    assert_eq!(
        after.scene.transform(entity).unwrap().translation,
        [3., 4., 5.]
    );
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.author_revision, image.document.revision);
    assert!(after.author_dirty);
    assert_eq!(after.projection.draws.len(), before.projection.draws.len());
    assert_eq!(after.blocks.len(), before.blocks.len());
    for (blob, bytes) in &before.blocks {
        assert!(Arc::ptr_eq(bytes, &after.blocks[blob]));
    }
    for (asset, model) in &before.resources.models {
        assert!(Arc::ptr_eq(model, &after.resources.models[asset]));
    }
    assert_eq!(after.resource_provenances(), before.resource_provenances());
    assert_eq!(after.current_versions, before.current_versions);
    assert_eq!(after.readiness, before.readiness);
    assert_eq!(after.residency_generation, before.residency_generation);
    assert_eq!(
        after.stats, before.stats,
        "provenance does not reset lifetime stats"
    );
    assert_eq!(before.scene, original_scene);
    assert_eq!(before.provenance, original_source);
    assert_eq!(before.scene.transform(entity).unwrap().translation, [0.; 3]);
}

#[test]
fn image_identity_and_domain_are_checked_before_body_projection() {
    let (before, image, _) = fixture();
    let mut ids = SequenceIdGenerator::new(92_000_000);
    for case in 0..4 {
        let mut invalid_image = image.clone();
        invalid_image.document.bytes = b"not a Scene".to_vec().into();
        let expected = match case {
            0 => {
                invalid_image.project = ids.generate();
                Code::InvalidTarget
            }
            1 => {
                invalid_image.asset = ids.generate();
                Code::InvalidTarget
            }
            2 => {
                invalid_image.published_revision = ProjectRevision::new(12);
                Code::RevisionConflict
            }
            _ => {
                invalid_image.document.domain = "cell.prefab".into();
                Code::InvalidTarget
            }
        };
        assert_eq!(
            before
                .with_scalar_author_image(&invalid_image, Default::default())
                .unwrap_err()
                .code(),
            expected,
            "identity case {case}"
        );
    }
    let mut unproven = before.clone();
    unproven.provenance = None;
    assert_eq!(
        unproven
            .with_scalar_author_image(&image, Default::default())
            .unwrap_err()
            .code(),
        Code::InvalidTarget
    );
    let mut wrong_domain = before.clone();
    wrong_domain.provenance.as_mut().unwrap().root_domain = "cell.prefab".into();
    assert_eq!(
        wrong_domain
            .with_scalar_author_image(&image, Default::default())
            .unwrap_err()
            .code(),
        Code::InvalidTarget
    );
}

#[test]
fn pure_body_projection_does_not_claim_a_complete_session_lease() {
    let (before, image, _) = fixture();
    let after = before
        .with_scalar_author_body(
            &image.document.bytes,
            image.document.revision,
            image.document.dirty,
            Default::default(),
        )
        .unwrap();
    assert!(matches!(
        after.author_provenance(),
        Some(SceneSourceProvenance::Author { author_cursor: None, fingerprint, .. })
            if *fingerprint == BlobId::for_bytes(&image.document.bytes)
    ));
    assert_eq!(after.stats, before.stats);
}

#[test]
fn rejected_author_bytes_keep_the_previous_lease_scene_and_residency() {
    let (before, mut image, _) = fixture();
    let original_scene = before.scene.clone();
    let original_source = before.provenance.clone();
    let original_blocks = before.blocks.clone();
    image.document.bytes = b"{".to_vec().into();
    assert_eq!(
        before
            .with_scalar_author_image(&image, Default::default())
            .unwrap_err()
            .code(),
        Code::InvalidRequest
    );
    image.document.bytes =
        vec![0; SceneSnapshotLimits::default().max_author_bytes as usize + 1].into();
    assert_eq!(
        before
            .with_scalar_author_image(&image, Default::default())
            .unwrap_err()
            .code(),
        Code::BudgetExceeded
    );
    assert_eq!(before.scene, original_scene);
    assert_eq!(before.provenance, original_source);
    for (blob, bytes) in &original_blocks {
        assert!(Arc::ptr_eq(bytes, &before.blocks[blob]));
    }
}
