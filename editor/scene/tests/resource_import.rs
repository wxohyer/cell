#![cfg(not(target_arch = "wasm32"))]

use std::{collections::BTreeMap, sync::Arc};

use cell_3d::asset::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::{
    CandidateAssetKey, ImportAssetTarget, ImportBudget, ImportCandidateAsset, ImportCandidateBlob,
    ImportCandidateGraph, ImportRun, PreparedProjectCommand, ProjectAccessMode, ProjectCommand,
    ProjectCommandRequest, ProjectCommandStatus, ProjectDomainAdapter, ProjectDomainAssetReference,
    ProjectEntryRef, ProjectErrorCode, ProjectResourceSession, ProjectResourceState, SealedImport,
    StagedBlob,
};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, BlobId, HistoryLimits, ResourceCatalog};
use scene_editor::ThreeDResourceAdapter;

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

fn key(value: &str) -> CandidateAssetKey {
    CandidateAssetKey::new(value).unwrap()
}

fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn path(value: &str) -> VirtualPath {
    value.parse().unwrap()
}

fn object_path(blob: BlobId) -> VirtualPath {
    let hex = blob.hex();
    path(&format!("project://.cell/objects/{}/{hex}", &hex[..2]))
}

fn triangle() -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [
        0_f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 1.,
    ] {
        bytes.extend(value.to_le_bytes());
    }
    for index in [0_u32, 1, 2] {
        bytes.extend(index.to_le_bytes());
    }
    bytes
}

fn block(role: &str, blob: &StagedBlob) -> DataBlock {
    DataBlock {
        role: role.into(),
        blob: blob.blob_id(),
        len: blob.len(),
    }
}

fn stream(format: ElementFormat, offset: u64, stride: u32) -> TypedStream {
    TypedStream {
        format,
        count: 3,
        stride,
        chunks: vec![BlobSpan {
            role: "mesh/0".into(),
            offset,
            len: u64::from(stride) * 3,
        }],
    }
}

fn model(blob: &StagedBlob) -> AssetDocument {
    AssetDocument::new(AssetData::Model(ModelAsset {
        lighting: None,
        skinning: None,
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![block("mesh/0", blob)],
        nodes: vec![ModelNode {
            id: local("node/root"),
            name: "Triangle".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(local("mesh/main")),
        }],
        meshes: vec![ModelMesh {
            id: local("mesh/main"),
            primitives: vec![MeshPrimitive {
                id: local("primitive/0"),
                positions: stream(ElementFormat::F32x3, 0, 12),
                normals: None,
                tangents: None,
                texcoords: vec![stream(ElementFormat::F32x2, 36, 8)],
                colors: None,
                indices: stream(ElementFormat::U32, 60, 4),
                material_slot: Some(local("surface")),
                joints: None,
                weights: None,
                bounds: Bounds {
                    min: [0., 0., 0.],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![MaterialSlot {
            id: local("surface"),
            material: None,
        }],
    }))
}

fn texture(blob: &StagedBlob) -> AssetDocument {
    AssetDocument::new(AssetData::Texture(TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![block("pixels/0", blob)],
        mips: vec![TextureMip {
            width: 2,
            height: 2,
            chunks: vec![BlobSpan {
                role: "pixels/0".into(),
                offset: 0,
                len: 16,
            }],
        }],
    }))
}

fn material(reference: Option<AssetRef>) -> AssetDocument {
    AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [1., 0.5, 0.25, 1.],
            metallic: 0.,
            roughness: 0.5,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: reference
            .map(|texture| TextureBinding {
                id: local("base-color"),
                texture,
                usage: TextureUsage::BaseColor,
                color_space: ColorSpace::Srgb,
                channels: TextureChannels::Rgba,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::Repeat,
                    wrap_v: WrapMode::Repeat,
                    min: FilterMode::Linear,
                    mag: FilterMode::Linear,
                    mip: None,
                },
            })
            .into_iter()
            .collect(),
    }))
}

#[test]
fn package_material_preserves_binding_slots_and_maps_exact_texture_version() {
    use cell_project::{ImportAssetIdentity, ImportDocumentContext};
    let mut ids = SequenceIdGenerator::new(99200);
    let source: AssetId = ids.generate();
    let texture: AssetId = ids.generate();
    let old_revision = ids.generate();
    let destination = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let texture_copy = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let identities = cell_project::ProjectDocumentIdentityMap {
        assets: BTreeMap::from([(texture, texture_copy.asset)]),
        revisions: BTreeMap::from([((texture, old_revision), texture_copy.revision.unwrap())]),
        ..Default::default()
    };
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: destination,
        kind: &AssetKind::Material,
        blobs: &[],
        bindings: &bindings,
    };
    let document = material(Some(AssetRef {
        asset: texture,
        revision: Some(old_revision),
    }));
    let copied = ThreeDResourceAdapter::new()
        .prepare_package_document_with_identities(
            source,
            &document.encode().unwrap(),
            &context,
            &identities,
        )
        .unwrap();
    let mut expected = document;
    expected
        .bind(
            "base-color",
            AssetRef {
                asset: texture_copy.asset,
                revision: texture_copy.revision,
            },
        )
        .unwrap();
    assert_eq!(AssetDocument::decode(&copied).unwrap(), expected);
    let missing_revision = cell_project::ProjectDocumentIdentityMap {
        assets: BTreeMap::from([(texture, texture_copy.asset)]),
        ..Default::default()
    };
    assert!(
        ThreeDResourceAdapter::new()
            .prepare_package_document_with_identities(
                source,
                &material(Some(AssetRef {
                    asset: texture,
                    revision: Some(old_revision)
                }))
                .encode()
                .unwrap(),
                &context,
                &missing_revision
            )
            .is_err()
    );
}

fn candidate(name: &str, document: AssetDocument) -> ImportCandidateAsset {
    ImportCandidateAsset {
        key: key(name),
        kind: document.kind(),
        path: AssetPath::new(format!("Imported/{name}.cell{name}")).unwrap(),
        display_name: name.into(),
        tags: Default::default(),
        document: document.encode().unwrap(),
        blobs: Vec::new(),
        bindings: BTreeMap::new(),
    }
}

struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
}

impl Fixture {
    async fn new() -> Self {
        let mut fixture = Self::without_adapter().await;
        fixture
            .session
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        fixture
    }

    async fn without_adapter() -> Self {
        let mut ids = SequenceIdGenerator::new(940_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(ids.generate(), "Canonical 3D resource import");
        for capability in [
            "asset.view",
            "project.resource.import",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.resource.duplicate",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(950_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        Self {
            session,
            principal,
            ids,
        }
    }

    fn head(&self) -> Vec<u8> {
        self.session
            .storage()
            .read(
                &path("project://.cell/HEAD.json"),
                &OperationContext::default(),
            )
            .unwrap()
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Import canonical 3D resources".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    async fn staged_graph(
        &mut self,
        geometry: &[u8],
    ) -> (ImportRun, SealedImport, ImportCandidateGraph) {
        let context = OperationContext::default();
        let run = self
            .session
            .begin_import(
                &self.principal,
                self.session.revision(),
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        let mesh = self
            .session
            .stage_import_blob(&run, &self.principal, geometry, &context)
            .await
            .unwrap();
        let pixels = self
            .session
            .stage_import_blob(
                &run,
                &self.principal,
                &[
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
                ],
                &context,
            )
            .await
            .unwrap();
        let mut model = candidate("model", model(&mesh));
        model.blobs.push(ImportCandidateBlob {
            role: "mesh/0".into(),
            blob: mesh,
        });
        model.bindings.insert(
            "surface".into(),
            ImportAssetTarget::Candidate {
                key: key("material"),
                pinned: true,
            },
        );
        let mut material = candidate(
            "material",
            material(Some(AssetRef {
                asset: self.ids.generate(),
                revision: None,
            })),
        );
        material.bindings.insert(
            "base-color".into(),
            ImportAssetTarget::candidate(key("texture")),
        );
        let mut texture = candidate("texture", texture(&pixels));
        texture.blobs.push(ImportCandidateBlob {
            role: "pixels/0".into(),
            blob: pixels,
        });
        let seal = self
            .session
            .seal_import(&run, &self.principal, &context)
            .await
            .unwrap();
        // Dependents precede their targets: the session must resolve the whole graph.
        (
            run,
            seal,
            ImportCandidateGraph {
                assets: vec![model, material, texture],
                ..Default::default()
            },
        )
    }

    async fn prepare(
        &mut self,
        seal: SealedImport,
        graph: ImportCandidateGraph,
    ) -> Result<PreparedProjectCommand<SequenceIdGenerator>, cell_project::ProjectCommandError>
    {
        let request = self.request(ProjectCommand::ImportResourceGraph {
            destination: ProjectEntryRef::Project {
                id: self.session.state().catalog.project_id,
            },
        });
        self.session
            .prepare_import_graph(&request, seal, graph, &OperationContext::default())
            .await
    }
}

fn assert_resource_bytes(session: &Session) {
    for asset in session.state().catalog.assets.values() {
        let revision = &session.state().catalog.revisions[&asset.current_revision.unwrap()];
        let document =
            AssetDocument::decode(&session.state().working_copies[&asset.id].bytes).unwrap();
        assert_eq!(document.kind(), asset.kind);
        let auxiliary = revision
            .blobs
            .iter()
            .filter(|blob| blob.role != "content")
            .cloned()
            .collect::<Vec<_>>();
        document.validate_blob_manifest(&auxiliary).unwrap();
        for blob in &revision.blobs {
            let bytes = session
                .storage()
                .read(
                    &object_path(blob.blob),
                    &OperationContext::default().with_budget(blob.len),
                )
                .unwrap();
            assert_eq!(bytes.len() as u64, blob.len);
            assert_eq!(BlobId::for_bytes(&bytes), blob.blob);
            if blob.role == "content" {
                assert_eq!(AssetDocument::decode(&bytes).unwrap(), document);
            } else {
                document.validate_blob(&blob.role, &bytes).unwrap();
            }
        }
    }
}

#[test]
fn canonical_resource_graph_imports_undoes_redoes_and_reopens() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (_, seal, graph) = f.staged_graph(&triangle()).await;
        let before = f.session.state().clone();
        let head = f.head();
        let prepared = f.prepare(seal, graph).await.unwrap();
        let identities = prepared.imported_assets();
        let reviewed = prepared.changes().to_vec();
        assert_eq!(identities.len(), 3);
        assert_eq!(*f.session.state(), before);
        assert_eq!(f.head(), head);
        assert_eq!(f.session.history_state().undo_len, 0);
        let result = f.session.apply_prepared(prepared).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.diff.changes, reviewed);
        assert_eq!(result.revision.value(), 1);
        assert_eq!(result.history.undo_len, 1);
        assert_eq!(f.session.state().catalog.assets.len(), 3);
        assert_eq!(f.session.state().catalog.dependencies.len(), 2);
        for (source, target, kind, pinned) in [
            ("model", "material", AssetKind::Material, true),
            ("material", "texture", AssetKind::Texture, false),
        ] {
            let source = identities[&key(source)].asset;
            let target = &identities[&key(target)];
            let revision = if pinned { target.revision } else { None };
            assert_eq!(
                ThreeDResourceAdapter::new()
                    .referenced_assets(&f.session.state().working_copies[&source].bytes)
                    .unwrap(),
                vec![ProjectDomainAssetReference {
                    asset: target.asset,
                    expected_kind: Some(kind),
                    pinned_revision: revision,
                }]
            );
            assert!(
                f.session
                    .state()
                    .catalog
                    .dependencies
                    .iter()
                    .any(|edge| edge.source == source
                        && edge.target == target.asset
                        && edge.pinned_revision == revision)
            );
        }
        assert_resource_bytes(&f.session);
        let catalog = f.session.state().catalog.clone();
        let request = f.request(ProjectCommand::Undo);
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert!(f.session.state().catalog.assets.is_empty());
        assert!(f.session.state().catalog.dependencies.is_empty());
        assert_eq!(result.history.redo_len, 1);
        let request = f.request(ProjectCommand::Redo);
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(f.session.state().catalog.assets, catalog.assets);
        assert_eq!(f.session.state().catalog.dependencies, catalog.dependencies);
        let expected = f.session.state().clone();
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(960_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        assert_eq!(reopened.revision().value(), 3);
        assert_eq!(*reopened.state(), expected);
        assert_resource_bytes(&reopened);
    });
}

#[test]
fn pbr_author_edit_save_and_reopen_preserve_the_exact_texture_pin_and_pixels() {
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (_, seal, mut graph) = f.staged_graph(&triangle()).await;
        graph
            .assets
            .iter_mut()
            .find(|a| a.kind == AssetKind::Material)
            .unwrap()
            .bindings
            .insert(
                "base-color".into(),
                ImportAssetTarget::Candidate {
                    key: key("texture"),
                    pinned: true,
                },
            );
        let prepared = f.prepare(seal, graph).await.unwrap();
        let asset = prepared.imported_assets()[&key("material")].asset;
        let texture = prepared.imported_assets()[&key("texture")];
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Applied
        );
        let original = f.session.state().working_copies[&asset].bytes.clone();
        let original_doc = AssetDocument::decode(&original).unwrap();
        let action = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: ThreeDResourceAdapter::material_root_ref(asset),
            operation: "material.pbr_parameters_set".parse().unwrap(),
            expected_revision: Some(f.session.state().working_copies[&asset].revision),
            dry_run: false,
            arguments: BTreeMap::from([(
                "material.parameters".parse().unwrap(),
                SemanticValue::Object(BTreeMap::from([
                    (
                        "material.base_color".parse().unwrap(),
                        SemanticValue::List(
                            [1., 0.5, 0.25, 1.].map(SemanticValue::Number).to_vec(),
                        ),
                    ),
                    (
                        "material.metallic".parse().unwrap(),
                        SemanticValue::Number(0.42),
                    ),
                    (
                        "material.roughness".parse().unwrap(),
                        SemanticValue::Number(0.5),
                    ),
                    (
                        "material.emissive".parse().unwrap(),
                        SemanticValue::List([0.; 3].map(SemanticValue::Number).to_vec()),
                    ),
                    (
                        "material.normal_scale".parse().unwrap(),
                        SemanticValue::Number(1.),
                    ),
                    (
                        "material.occlusion_strength".parse().unwrap(),
                        SemanticValue::Number(1.),
                    ),
                ])),
            )]),
        };
        let request = f.request(ProjectCommand::ApplySemanticAction {
            asset,
            request: action,
        });
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let edited = f.session.state().working_copies[&asset].bytes.clone();
        let edited_doc = AssetDocument::decode(&edited).unwrap();
        let (AssetData::Material(before), AssetData::Material(after)) =
            (&original_doc.data, &edited_doc.data)
        else {
            panic!()
        };
        assert_eq!(before.textures, after.textures);
        assert_eq!(
            after.textures[0].texture,
            AssetRef {
                asset: texture.asset,
                revision: texture.revision
            }
        );
        assert!(texture.revision.is_some());
        let refs = ThreeDResourceAdapter::new()
            .referenced_assets(&edited)
            .unwrap();
        for (command, expected) in [
            (ProjectCommand::Undo, original),
            (ProjectCommand::Redo, edited.clone()),
        ] {
            let request = f.request(command);
            assert_eq!(
                f.session.execute(&request).await.status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(f.session.state().working_copies[&asset].bytes, expected);
        }
        let request = f.request(ProjectCommand::CommitWorkingCopy {
            asset,
            message: "Save textured PBR".into(),
        });
        assert_eq!(
            f.session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        let expected = f.session.state().clone();
        let reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(970_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(*reopened.state(), expected);
        let saved = &reopened.state().working_copies[&asset];
        assert!(!saved.dirty);
        assert_eq!(saved.bytes, edited);
        assert_eq!(
            ThreeDResourceAdapter::new()
                .referenced_assets(&saved.bytes)
                .unwrap(),
            refs
        );
        assert_resource_bytes(&reopened);
    });
}

async fn assert_graph_rejected(scenario: &str, expected: &str) {
    let mut f = Fixture::new().await;
    let mut bytes = triangle();
    if scenario == "binary" {
        // The descriptor and staged digest match. Typed validation must reject index 3.
        bytes[68..72].copy_from_slice(&3_u32.to_le_bytes());
    }
    let (run, seal, mut graph) = f.staged_graph(&bytes).await;
    if scenario == "role" {
        graph.assets[2].blobs.clear();
    } else if scenario == "slot" {
        let target = graph.assets[0].bindings.remove("surface").unwrap();
        graph.assets[0]
            .bindings
            .insert("unknown-slot".into(), target);
    }
    let before = f.session.state().clone();
    let head = f.head();
    let revision = f.session.revision();
    let error = f
        .prepare(seal, graph)
        .await
        .err()
        .expect("invalid graph was prepared");
    assert_eq!(error.code, ProjectErrorCode::InvalidRequest, "{error:?}");
    assert!(error.message.contains(expected), "{error:?}");
    assert_eq!(*f.session.state(), before);
    assert_eq!(f.session.revision(), revision);
    assert_eq!(f.head(), head);
    assert_eq!(f.session.history_state().undo_len, 0);
    f.session
        .cancel_import(&run, &f.principal, &OperationContext::default())
        .await
        .unwrap();
}

#[test]
fn missing_texture_blob_role_is_rejected_before_publication() {
    pollster::block_on(assert_graph_rejected("role", "blob manifest cardinality"));
}

#[test]
fn matching_digest_with_out_of_range_index_is_rejected_before_publication() {
    pollster::block_on(assert_graph_rejected("binary", "index"));
}

#[test]
fn unknown_model_binding_slot_is_rejected_before_publication() {
    pollster::block_on(assert_graph_rejected("slot", "unknown material slot"));
}

#[test]
fn referenced_material_and_texture_cannot_be_deleted() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (_, seal, graph) = f.staged_graph(&triangle()).await;
        let prepared = f.prepare(seal, graph).await.unwrap();
        let identities = prepared.imported_assets();
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Applied
        );
        for name in ["material", "texture"] {
            let before = f.session.state().clone();
            let head = f.head();
            let revision = f.session.revision();
            let request = f.request(ProjectCommand::DeleteEntries {
                targets: vec![ProjectEntryRef::Asset {
                    id: identities[&key(name)].asset,
                }],
            });
            let result = f.session.execute(&request).await;
            assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
            assert!(
                result
                    .diagnostics
                    .iter()
                    .any(|d| d.code == ProjectErrorCode::InvalidRequest),
                "{result:?}"
            );
            assert_eq!(*f.session.state(), before);
            assert_eq!(f.session.revision(), revision);
            assert_eq!(f.head(), head);
            assert_eq!(result.history.undo_len, 1);
        }
    });
}

#[test]
fn duplicate_preserves_external_pins_remaps_floating_refs_and_rejects_mapped_pins() {
    let mut ids = SequenceIdGenerator::new(970_000);
    let source: AssetId = ids.generate();
    let target = ids.generate();
    let texture = ids.generate();
    let copied_texture = ids.generate();
    let pinned = AssetRef {
        asset: texture,
        revision: Some(ids.generate()),
    };
    let adapter = ThreeDResourceAdapter::new();
    let bytes = material(Some(pinned)).encode().unwrap();
    let copied = adapter
        .duplicate_document_with_identities(
            source,
            target,
            &bytes,
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(&BTreeMap::new()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        AssetDocument::decode(&copied).unwrap().references(),
        vec![(pinned, AssetKind::Texture)]
    );
    let remap = BTreeMap::from([(texture, copied_texture)]);
    let error = adapter
        .duplicate_document_with_identities(
            source,
            target,
            &bytes,
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(&remap),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::Unsupported);
    let bytes = material(Some(AssetRef {
        asset: texture,
        revision: None,
    }))
    .encode()
    .unwrap();
    let copied = adapter
        .duplicate_document_with_identities(
            source,
            target,
            &bytes,
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(&remap),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        AssetDocument::decode(&copied).unwrap().references(),
        vec![(
            AssetRef {
                asset: copied_texture,
                revision: None
            },
            AssetKind::Texture
        )]
    );
}

#[test]
fn plain_file_import_rejects_descriptors_that_require_auxiliary_blocks() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (run, _, graph) = f.staged_graph(&triangle()).await;
        // Use valid descriptors whose binary payloads have not been included in this command.
        for (index, name) in [(0, "Triangle.cellmodel"), (2, "Color.celltexture")] {
            let before = f.session.state().clone();
            let head = f.head();
            let request = f.request(ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project {
                    id: f.session.state().catalog.project_id,
                },
                files: vec![cell_project::ProjectImportFile {
                    name: name.into(),
                    bytes: graph.assets[index].document.clone(),
                }],
            });
            let result = f.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Unsupported,
                "{result:?}"
            );
            assert!(
                result
                    .diagnostics
                    .iter()
                    .any(|d| d.code == ProjectErrorCode::Unsupported
                        && d.message.contains("data blocks")),
                "{result:?}"
            );
            assert_eq!(*f.session.state(), before);
            assert_eq!(f.head(), head);
            assert_eq!(f.session.revision().value(), 0);
            assert_eq!(result.history.undo_len, 0);
        }
        f.session
            .cancel_import(&run, &f.principal, &OperationContext::default())
            .await
            .unwrap();
    });
}

#[test]
fn plain_file_import_accepts_a_material_without_auxiliary_blocks() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let bytes = material(None).encode().unwrap();
        let request = f.request(ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            files: vec![cell_project::ProjectImportFile {
                name: "Paint.cellmaterial".into(),
                bytes: bytes.clone(),
            }],
        });
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.history.undo_len, 1);
        let asset = f.session.state().catalog.assets.values().next().unwrap();
        assert_eq!(asset.kind, AssetKind::Material);
        assert_eq!(
            f.session.state().working_copies[&asset.id].bytes.as_slice(),
            bytes
        );
        assert_resource_bytes(&f.session);
    });
}

#[test]
fn plain_file_import_rejects_a_descriptor_with_the_wrong_asset_kind() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let before = f.session.state().clone();
        let head = f.head();
        let request = f.request(ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            files: vec![cell_project::ProjectImportFile {
                name: "ActuallyAMaterial.cellmodel".into(),
                bytes: material(None).encode().unwrap(),
            }],
        });
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == ProjectErrorCode::InvalidTarget),
            "{result:?}"
        );
        assert_eq!(*f.session.state(), before);
        assert_eq!(f.head(), head);
        assert_eq!(result.history.undo_len, 0);
    });
}

#[test]
fn plain_material_import_records_a_typed_pinned_texture_dependency() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let context = OperationContext::default();
        let run = f
            .session
            .begin_import(
                &f.principal,
                f.session.revision(),
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        let pixels = f
            .session
            .stage_import_blob(&run, &f.principal, &[255; 16], &context)
            .await
            .unwrap();
        let mut texture = candidate("texture", texture(&pixels));
        texture.blobs.push(ImportCandidateBlob {
            role: "pixels/0".into(),
            blob: pixels,
        });
        let seal = f
            .session
            .seal_import(&run, &f.principal, &context)
            .await
            .unwrap();
        let prepared = f
            .prepare(
                seal,
                ImportCandidateGraph {
                    assets: vec![texture],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let texture = prepared.imported_assets()[&key("texture")];
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Applied
        );
        assert!(f.session.state().catalog.dependencies.is_empty());
        let reference = AssetRef {
            asset: texture.asset,
            revision: texture.revision,
        };
        assert!(reference.revision.is_some());
        let request = f.request(ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            files: vec![cell_project::ProjectImportFile {
                name: "TexturedPaint.cellmaterial".into(),
                bytes: material(Some(reference)).encode().unwrap(),
            }],
        });
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.history.undo_len, 2);
        let material = f
            .session
            .state()
            .catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Material)
            .unwrap()
            .id;
        assert_eq!(
            ThreeDResourceAdapter::new()
                .referenced_assets(&f.session.state().working_copies[&material].bytes)
                .unwrap(),
            vec![ProjectDomainAssetReference {
                asset: texture.asset,
                expected_kind: Some(AssetKind::Texture),
                pinned_revision: texture.revision,
            }]
        );
        assert_eq!(f.session.state().catalog.dependencies.len(), 1);
        assert!(
            f.session
                .state()
                .catalog
                .dependencies
                .iter()
                .any(|edge| edge.source == material
                    && edge.target == texture.asset
                    && edge.pinned_revision == texture.revision)
        );
        assert_resource_bytes(&f.session);
        let before = f.session.state().clone();
        let head = f.head();
        let request = f.request(ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: texture.asset }],
        });
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == ProjectErrorCode::InvalidRequest),
            "{result:?}"
        );
        assert_eq!(*f.session.state(), before);
        assert_eq!(f.head(), head);
    });
}

#[test]
fn canonical_file_extensions_require_an_adapter_in_preview_and_execute() {
    pollster::block_on(async {
        let mut f = Fixture::without_adapter().await;
        let (run, _, graph) = f.staged_graph(&triangle()).await;
        let before = f.session.state().clone();
        let revision = f.session.revision();
        let history = f.session.history_state();
        let head = f.head();
        for candidate in graph.assets {
            for dry_run in [true, false] {
                let mut request = f.request(ProjectCommand::ImportFiles {
                    destination: ProjectEntryRef::Project {
                        id: f.session.state().catalog.project_id,
                    },
                    files: vec![cell_project::ProjectImportFile {
                        name: format!("resource.cell{}", candidate.key.as_str()),
                        bytes: candidate.document.clone(),
                    }],
                });
                request.dry_run = dry_run;
                let result = f.session.execute(&request).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Unsupported,
                    "{result:?}"
                );
                assert!(
                    result.diagnostics.iter().any(|d| {
                        d.code == ProjectErrorCode::Unsupported
                            && d.message.contains("requires a domain adapter")
                    }),
                    "{result:?}"
                );
                assert!(result.diff.changes.is_empty());
                assert_eq!(*f.session.state(), before);
                assert_eq!(f.session.revision(), revision);
                assert_eq!(f.session.history_state(), history);
                assert_eq!(f.head(), head);
            }
        }
        f.session
            .cancel_import(&run, &f.principal, &OperationContext::default())
            .await
            .unwrap();
    });
}

#[test]
fn readonly_resource_discovery_uses_authorized_paged_project_queries_without_writes() {
    use cell_3d::animation::{
        AnimationAsset, AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack,
    };
    use cell_semantics::{SemanticIdentity, SemanticValue};
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let animation = AssetDocument::new(AssetData::Animation(AnimationAsset {
            clip: AnimationClip {
                name: "Cycle_720".into(),
                duration: 2.4,
                tracks: vec![NodeAnimationTrack {
                    node: local("crank/shaft"),
                    translation: Some(AnimationChannel {
                        interpolation: Interpolation::Linear,
                        components: 3,
                        times: vec![0., 2.4],
                        values: vec![0., 0., 0., 1., 0., 0.],
                        in_tangents: None,
                        out_tangents: None,
                    }),
                    rotation: None,
                    scale: None,
                }],
            },
        }));
        let (_, seal, mut graph) = f.staged_graph(&triangle()).await;
        graph.assets.push(candidate("animation", animation));
        let prepared = f.prepare(seal, graph).await.unwrap();
        let model = prepared.imported_assets()[&key("model")].asset;
        let clip = prepared.imported_assets()[&key("animation")].asset;
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Applied
        );
        let before = f.session.state().clone();
        let head = f.head();
        let history = f.session.history_state();
        let mut query = cell_project::ProjectDomainQuery::new(clip);
        query.query.limit = Some(1);
        let mut nodes = vec![];
        let mut cursor = None;
        loop {
            query.query.cursor = cursor;
            let view = f.session.query_domain(&f.principal, &query).await.unwrap();
            assert_eq!(view.schema.domain.as_str(), "cell.resource3d");
            assert_eq!(
                view.schema
                    .operations
                    .iter()
                    .map(|operation| operation.action.operation.as_str())
                    .collect::<std::collections::BTreeSet<_>>(),
                std::collections::BTreeSet::from([
                    "material.definition_set",
                    "material.pbr_anisotropy_set",
                    "material.pbr_extensions_set",
                    "material.pbr_parameters_set",
                    "material.texture_binding_add",
                    "material.texture_binding_set",
                    "material.texture_binding_remove",
                ])
            );
            assert_eq!(view.snapshot.nodes.len(), 1);
            nodes.extend(view.snapshot.nodes);
            cursor = view.snapshot.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(nodes.len(), 3);
        for n in &nodes {
            assert!(n.state.read_only && n.affordances.is_empty());
            assert!(n.properties.values().all(|p| !p.mutable));
            assert!(
                matches!(n.reference.identity,SemanticIdentity::DocumentPath{document,..} if document==clip.into_raw())
            );
        }
        let root = nodes
            .iter()
            .find(|n| n.kind.as_str() == "resource3d.document")
            .unwrap();
        assert_eq!(
            root.properties[&"animation.clip_name".parse().unwrap()].value,
            SemanticValue::Text("Cycle_720".into())
        );
        assert_eq!(
            root.properties[&"animation.duration_seconds".parse().unwrap()].value,
            SemanticValue::Number(2.4)
        );
        let track = nodes
            .iter()
            .find(|n| n.kind.as_str() == "animation.track")
            .unwrap();
        assert_eq!(
            track.properties[&"animation.model_node_id".parse().unwrap()].value,
            SemanticValue::Text("crank/shaft".into())
        );
        let view = f
            .session
            .query_domain(&f.principal, &cell_project::ProjectDomainQuery::new(model))
            .await
            .unwrap();
        assert!(
            view.snapshot
                .nodes
                .iter()
                .any(|n| n.kind.as_str() == "model.node")
        );
        assert!(
            view.snapshot
                .nodes
                .iter()
                .any(|n| n.kind.as_str() == "model.primitive")
        );
        assert!(view.snapshot.nodes.iter().all(|n|matches!(n.reference.identity,SemanticIdentity::DocumentPath{document,..}if document==model.into_raw())));
        let stranger = PrincipalContext::new(f.ids.generate());
        assert_eq!(
            f.session
                .query_domain(&stranger, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        query.query.limit = Some(0);
        assert!(f.session.query_domain(&f.principal, &query).await.is_err());
        query.query.limit = Some(1);
        query.query.cursor = Some("invalid".into());
        assert!(f.session.query_domain(&f.principal, &query).await.is_err());
        assert_eq!(*f.session.state(), before);
        assert_eq!(f.head(), head);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn discovered_prefab_asset_slots_drive_one_authorized_clip_replacement_and_reopen() {
    use cell_3d::{
        animation::{AnimationAsset, AnimationClip},
        document::SceneComponentKind,
    };
    use cell_project::ProjectDomainQuery;
    use cell_semantics::{SemanticActionRequest, SemanticRef, SemanticValue};
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session
            .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new()))
            .unwrap();
        let (_, seal, mut graph) = f.staged_graph(&triangle()).await;
        for label in ["idle", "cycle"] {
            graph.assets.push(candidate(
                label,
                AssetDocument::new(AssetData::Animation(AnimationAsset {
                    clip: AnimationClip {
                        name: label.into(),
                        duration: 2.,
                        tracks: vec![],
                    },
                })),
            ));
        }
        let prepared = f.prepare(seal, graph).await.unwrap();
        let identities = prepared.imported_assets();
        let old = identities[&key("idle")].asset;
        let new = identities[&key("cycle")].asset;
        let model = identities[&key("model")].asset;
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Applied
        );
        let create = f.request(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "Engine.prefab".into(),
            kind: AssetKind::Prefab,
        });
        assert_eq!(
            f.session.execute(&create).await.status,
            ProjectCommandStatus::Applied
        );
        let owner = f
            .session
            .state()
            .catalog
            .assets
            .values()
            .find(|a| a.kind == AssetKind::Prefab)
            .unwrap()
            .id;
        let n = |s: &str| s.parse().unwrap();
        let query = ProjectDomainQuery::new(owner);
        let root = f
            .session
            .query_domain(&f.principal, &query)
            .await
            .unwrap()
            .snapshot
            .nodes
            .into_iter()
            .find(|n| n.kind.as_str() == "prefab.entity")
            .unwrap()
            .reference;
        for (kind, arguments) in [
            (
                "animator",
                vec![
                    (
                        n("prefab.clips"),
                        SemanticValue::List(vec![SemanticValue::Text(old.to_string())]),
                    ),
                    (n("prefab.controller"), SemanticValue::Text(old.to_string())),
                ],
            ),
            (
                "mesh_renderer",
                vec![(n("prefab.model"), SemanticValue::Text(model.to_string()))],
            ),
        ] {
            let view = f.session.query_domain(&f.principal, &query).await.unwrap();
            let mut arguments: BTreeMap<_, _> = arguments.into_iter().collect();
            arguments.insert(n("prefab.component_kind"), SemanticValue::Text(kind.into()));
            let request = f.request(ProjectCommand::ApplySemanticAction {
                asset: owner,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: root.clone(),
                    operation: n("prefab.component_add"),
                    arguments,
                    expected_revision: Some(view.document_revision),
                    dry_run: false,
                },
            });
            assert_eq!(
                f.session.execute(&request).await.status,
                ProjectCommandStatus::Applied
            );
        }
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let animator = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.kind.as_str() == "prefab.component.animator")
            .unwrap();
        let action = animator
            .affordances
            .iter()
            .find(|a| a.operation.as_str() == "prefab.asset_reference_set")
            .unwrap();
        let allowed = &action
            .parameters
            .iter()
            .find(|p| p.name.as_str() == "prefab.asset_slot")
            .unwrap()
            .schema
            .allowed;
        assert_eq!(allowed.len(), 2);
        let SemanticValue::List(slots) = &animator.properties[&n("prefab.asset_slots")].value
        else {
            panic!("slot query required")
        };
        let clip = slots
            .iter()
            .find_map(|s| match s {
                SemanticValue::Object(s)
                    if s[&n("slot.write_mode")]
                        == SemanticValue::Text("replace_list_with_single".into()) =>
                {
                    Some(s)
                }
                _ => None,
            })
            .unwrap();
        let slot = clip[&n("slot.name")].clone();
        assert!(allowed.contains(&slot));
        assert_eq!(
            clip[&n("slot.expected_kind")],
            SemanticValue::Text("animation".into())
        );
        assert_eq!(
            clip[&n("slot.owner")],
            SemanticValue::Reference(Box::new(animator.reference.clone()))
        );
        assert_eq!(
            clip[&n("slot.current_assets")],
            SemanticValue::List(vec![SemanticValue::Text(old.to_string())])
        );
        let renderer = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.kind.as_str() == "prefab.component.mesh_renderer")
            .unwrap();
        let SemanticValue::List(renderer_slots) =
            &renderer.properties[&n("prefab.asset_slots")].value
        else {
            panic!()
        };
        assert_eq!(renderer_slots.len(), 1);
        let command =
            |target: SemanticRef, slot: SemanticValue| ProjectCommand::ApplySemanticAction {
                asset: owner,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target,
                    operation: action.operation.clone(),
                    arguments: [
                        (n("prefab.asset_slot"), slot),
                        (n("prefab.asset"), SemanticValue::Text(new.to_string())),
                    ]
                    .into(),
                    expected_revision: Some(view.document_revision),
                    dry_run: false,
                },
            };
        let before = f.session.state().clone();
        let history = f.session.history_state();
        let bad = f.request(command(
            animator.reference.clone(),
            SemanticValue::Text("clips/0".into()),
        ));
        assert!(f.session.prepare_command(&bad).await.is_err());
        assert_eq!(*f.session.state(), before);
        let mut denied = f.request(command(animator.reference.clone(), slot.clone()));
        denied.principal = PrincipalContext::new(f.ids.generate());
        assert_eq!(
            f.session.prepare_command(&denied).await.err().unwrap().code,
            ProjectErrorCode::PermissionDenied
        );
        assert_eq!(*f.session.state(), before);
        let adapter = scene_editor::PrefabProjectAdapter::new();
        let mut expected = adapter
            .decode(&before.working_copies[&owner].bytes)
            .unwrap();
        for c in expected.scene.components.values_mut() {
            if let SceneComponentKind::Animator { clips, .. } = &mut c.kind {
                *clips = vec![new];
            }
        }
        let request = f.request(command(animator.reference.clone(), slot));
        let plan = f.session.prepare_command(&request).await.unwrap();
        assert_eq!(*f.session.state(), before);
        let result = f.session.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.history.undo_len, history.undo_len + 1);
        assert_eq!(
            adapter
                .decode(&f.session.state().working_copies[&owner].bytes)
                .unwrap(),
            expected,
            "only the selected clip list can change"
        );
        let save = f.request(ProjectCommand::SaveAll);
        assert_eq!(
            f.session.execute(&save).await.status,
            ProjectCommandStatus::Applied
        );
        let saved = f.session.state().working_copies[&owner].bytes.clone();
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(998810),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new()))
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        assert_eq!(reopened.state().working_copies[&owner].bytes, saved);
        let again = reopened.query_domain(&f.principal, &query).await.unwrap();
        assert!(again.read_only);
        assert_eq!(
            adapter
                .decode(&reopened.state().working_copies[&owner].bytes)
                .unwrap(),
            expected
        );
    });
}
