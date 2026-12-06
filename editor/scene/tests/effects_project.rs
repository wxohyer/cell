#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;
use cell_3d::{asset::*, document::*, projection::ResourceVersion};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::*;
use scene_editor::*;
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};

fn key(s: &str) -> CandidateAssetKey {
    CandidateAssetKey::new(s).unwrap()
}
fn context() -> OperationContext {
    OperationContext::default()
}
fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
    let r = session.execute_command(command, "FX regression").unwrap();
    assert_eq!(r.status, ProjectCommandStatus::Applied, "{r:?}");
    r
}
fn register(s: &DesktopProjectSession) {
    for adapter in [
        Arc::new(SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(PrefabProjectAdapter::new()),
        Arc::new(ThreeDResourceAdapter::new()),
        Arc::new(EffectAdapter::new()),
    ] {
        s.register_domain_adapter(adapter).unwrap();
    }
}
async fn author(s: &DesktopProjectSession, asset: AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.revision(),
            max_bytes: 1024 * 1024,
        },
        context(),
    )
    .await
    .unwrap()
}
#[test]
fn fire_effect_document_project_round_trip() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(EffectAdapter::new())])
            .unwrap();
        let asset = cell_id::SystemIdGenerator.generate();
        let adapter = EffectAdapter::new();
        let definition = adapter
            .decode(include_bytes!(
                "../../../three_d/src/effects/fixtures/campfire.celleffect"
            ))
            .unwrap();
        let before = definition.encode().unwrap();
        let lifecycle = ProjectLifecycleCommands::trusted_local(&provider);
        let create = |path| {
            lifecycle.create_document_project(
                ProjectCreateRequest {
                    name: "Live Fire".into(),
                    locator: Some(ProjectLocator::DesktopPath(path)),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![AssetImport {
                        id: asset,
                        kind: effect_asset_kind(),
                        path: AssetPath::new("Campfire.celleffect").unwrap(),
                        display_name: "营火".into(),
                        tags: Default::default(),
                        message: "Import live Fire fixture".into(),
                        bytes: before.clone(),
                    }],
                },
            )
        };
        if let Some(root) = std::env::var_os("CELL_FIRE_EFFECT_PROJECT_FIXTURE") {
            let path = std::path::PathBuf::from(root).join("Fire Preview.cell");
            // QA 项目由生产创建入口写入，保留导入时的营火参数。
            let initial = create(path.clone()).await.unwrap();
            drop(initial);
            let reopened = provider
                .open_document_project(
                    ProjectLocator::DesktopPath(path.clone()),
                    ProjectAccessMode::ReadOnly,
                )
                .await
                .unwrap();
            let working = reopened.open_saved_document(asset).await.unwrap().working;
            assert_eq!(working.encode(), before);
            drop(reopened);
            eprintln!("Fire QA: {}", path.display());
        }
        let path = temp.path().join("LiveFire.cell");
        let session = create(path.clone()).await.unwrap();
        let opened = session.open_document(asset).await.unwrap();
        let initial_history = session.document_history(opened.baseline).unwrap();
        let mut document = definition;
        let AssetData::Effect(effect) = &mut document.data else {
            panic!("营火样本必须是 Effect 资源");
        };
        effect.fire.as_mut().unwrap().buoyancy = 7.5;
        let updated = document.encode().unwrap();
        let accepted = session
            .execute_document_command(
                opened.baseline,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target: effect_root_ref(asset),
                        operation: "effect.replace_document".parse().unwrap(),
                        arguments: BTreeMap::from([(
                            "effect.document".parse().unwrap(),
                            SemanticValue::Text(String::from_utf8(updated.clone()).unwrap()),
                        )]),
                        expected_revision: Some(opened.baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(
            accepted.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        assert_eq!(
            session
                .document_history(accepted.baseline)
                .unwrap()
                .undo_len,
            initial_history.undo_len + 1
        );
        let authored_bytes = || {
            session
                .current_open_document(asset)
                .unwrap()
                .working
                .encode()
        };
        let observe = async |result| {
            session.flush_document_recovery().await.unwrap();
            session
                .acknowledge_observed_command_result(result)
                .await
                .unwrap();
        };
        assert_eq!(authored_bytes(), updated);
        observe(accepted.result).await;
        let undone = session
            .execute_document_command(accepted.baseline, ProjectCommand::Undo)
            .await
            .unwrap();
        assert_eq!(authored_bytes(), before);
        observe(undone.result).await;
        let redone = session
            .execute_document_command(undone.baseline, ProjectCommand::Redo)
            .await
            .unwrap();
        assert_eq!(authored_bytes(), updated);
        observe(redone.result).await;
        let saved = session
            .save_document_project(redone.baseline, cell_id::SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        observe(saved.result).await;
        drop(session);
        let reopened = provider
            .open_document_project(
                ProjectLocator::DesktopPath(path),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        assert_eq!(
            reopened
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            updated
        );
    });
}

fn fx_json() -> Vec<u8> {
    serde_json::to_vec(&json!({"schema_id":"cell.effect","schema_version":1,"data":{"kind":"effect","value":{
"name":"Intake","profile":"teaching_v1","tick_rate":120,"duration_ticks":120,"play_mode":"periodic","seed":1,
"resources":[{"id":"smoke","kind":"texture","source":{"alias":"fx.smoke"}}],
"anchors":[{"id":"root","preview_transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]}}],"paths":[],"emitters":[],
"surfaces":[{"id":"flow","anchor":"root","transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]},"window":[0,120],"geometry":{"kind":"quad","size":[1,1]},"output":{"texture":"smoke","blend":"alpha","intensity":1},"color_over_phase":[{"u":0,"value":[0,0,1,0]},{"u":1,"value":[0,0,1,1]}],"scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":1,"value":[1,1,1]}]}]
}}})).unwrap()
}
async fn import_fx(s: &DesktopProjectSession) -> AssetId {
    let revision = s.revision();
    let run = s
        .begin_import(
            ImportBudget {
                chunk_bytes: 1024,
                total_bytes: 1024,
                chunks: 1,
            },
            revision,
            context(),
        )
        .await
        .unwrap();
    let staged = s
        .stage_import_blob(&run, &[255u8; 16], context())
        .await
        .unwrap();
    let texture = AssetDocument::new(AssetData::Texture(TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: staged.blob_id(),
            len: 16,
        }],
        mips: vec![TextureMip {
            width: 2,
            height: 2,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: 16,
            }],
        }],
    }));
    let texture = ImportCandidateAsset {
        key: key("texture"),
        kind: AssetKind::Texture,
        path: AssetPath::new("Fx/Smoke.celltexture").unwrap(),
        display_name: "Smoke".into(),
        tags: Default::default(),
        document: texture.encode().unwrap(),
        blobs: vec![ImportCandidateBlob {
            role: "pixels".into(),
            blob: staged,
        }],
        bindings: BTreeMap::new(),
    };
    let fx = effect_import_candidate(
        &fx_json(),
        key("effect"),
        AssetPath::new("Fx/Intake.celleffect").unwrap(),
        &BTreeMap::from([(
            "fx.smoke".into(),
            ImportAssetTarget::candidate(key("texture")),
        )]),
    )
    .unwrap();
    let seal = s.seal_import(&run, context()).await.unwrap();
    let prepared = s
        .prepare_import_graph(
            seal,
            ImportCandidateGraph {
                assets: vec![texture, fx],
                ..Default::default()
            },
            ProjectEntryRef::Project {
                id: s.manifest().project_id,
            },
            "Import FX".into(),
            revision,
            context(),
        )
        .await
        .unwrap();
    let before = s.current_catalog();
    let r = s.apply_prepared(prepared).await.unwrap();
    assert_eq!(r.status, ProjectCommandStatus::Applied, "{r:?}");
    assert_eq!(s.current_catalog().assets.len(), before.assets.len() + 2);
    s.current_catalog()
        .asset_by_path(&AssetPath::new("Fx/Intake.celleffect").unwrap())
        .unwrap()
        .id
}
#[test]
fn effects_candidate_scene_command_history_copy_and_reopen() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Fx.cell");
        let mut ids = SequenceIdGenerator::new(1);
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "FX")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository = ResourceRepository::create(storage, SequenceIdGenerator::new(1), "FX")
            .await
            .unwrap();
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let s = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register(&s);
        execute(
            &s,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Main.scene".into(),
                kind: AssetKind::Scene,
            },
        );
        let scene = s
            .current_catalog()
            .asset_by_path(&AssetPath::new("Main.scene").unwrap())
            .unwrap()
            .id;
        let before = author(&s, scene).await;
        assert_eq!(
            SceneProjectAdapter::new()
                .decode(&before.document.bytes)
                .unwrap()
                .schema_version,
            cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
        );
        let current = SceneProjectAdapter::new()
            .decode(&author(&s, scene).await.document.bytes)
            .unwrap();
        assert_eq!(
            current.schema_version,
            cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
        );
        assert_eq!(current.entities.len(), 0);
        let head: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap();
        assert_eq!(head["schema_version"], 1);
        let effect = import_fx(&s).await;
        let target = |s: &DesktopProjectSession| SceneEditTarget {
            project,
            scene,
            expected_project_revision: s.revision(),
        };
        let create = prepare_scene_edit(
            &s,
            target(&s),
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Engine".into(),
            },
            "Create host",
            &mut ids,
            context(),
        )
        .await
        .unwrap()
        .unwrap();
        let r = s.apply_prepared(create).await.unwrap();
        let entity = created_scene_entity(&r, scene).unwrap();
        let document = SceneProjectAdapter::new()
            .decode(&author(&s, scene).await.document.bytes)
            .unwrap();
        let transform = document.entities[&entity].components[0];
        let binding = EffectComponent {
            effect: AssetRef {
                asset: effect,
                revision: None,
            },
            enabled: true,
            seed_override: None,
            tint: [1.; 4],
            intensity: 1.,
            anchors: BTreeMap::from([(
                LocalId::new("root").unwrap(),
                EffectAnchorBinding {
                    target: EffectTarget::Scene {
                        scene,
                        entity,
                        component: transform,
                        instance_path: vec![],
                        model_node: None,
                    },
                    offset: SceneTransform::default(),
                },
            )]),
            clock: EffectClockBinding::Scene {
                group: LocalId::new("lesson").unwrap(),
            },
            clip_phase_maps: vec![],
            phase_offset_ticks: 0,
        };
        let history = s.history_state();
        let rev = s.revision();
        let add = prepare_scene_edit(
            &s,
            target(&s),
            SceneEditRequest::AddEffect {
                entity,
                effect: binding.clone(),
            },
            "Attach FX",
            &mut ids,
            context(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(s.revision(), rev);
        assert_eq!(s.history_state(), history);
        let r = s.apply_prepared(add).await.unwrap();
        assert_eq!(r.status, ProjectCommandStatus::Applied);
        let document = SceneProjectAdapter::new()
            .decode(&author(&s, scene).await.document.bytes)
            .unwrap();
        let c = document
            .components
            .values()
            .find(|c| matches!(c.kind, SceneComponentKind::Effect(_)))
            .unwrap()
            .id;
        execute(&s, ProjectCommand::Undo);
        assert!(
            !SceneProjectAdapter::new()
                .decode(&author(&s, scene).await.document.bytes)
                .unwrap()
                .components
                .contains_key(&c)
        );
        execute(&s, ProjectCommand::Redo);
        let baseline = author(&s, scene).await;
        let mut wrong = binding.clone();
        wrong
            .anchors
            .get_mut(&LocalId::new("root").unwrap())
            .unwrap()
            .target = EffectTarget::Scene {
            scene: ids.generate(),
            entity,
            component: transform,
            instance_path: vec![],
            model_node: None,
        };
        assert!(
            prepare_scene_edit(
                &s,
                target(&s),
                SceneEditRequest::SetEffect {
                    component: c,
                    effect: wrong
                },
                "Wrong identity",
                &mut ids,
                context()
            )
            .await
            .is_err()
        );
        assert_eq!(author(&s, scene).await, baseline);
        let deletion = s
            .execute_command(
                ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset { id: effect }],
                },
                "Reject referenced effect",
            )
            .unwrap();
        assert_ne!(deletion.status, ProjectCommandStatus::Applied);
        let before = author(&s, scene).await;
        let same = prepare_scene_edit(
            &s,
            target(&s),
            SceneEditRequest::SetEffect {
                component: c,
                effect: binding.clone(),
            },
            "Same FX",
            &mut ids,
            context(),
        )
        .await
        .unwrap();
        assert!(same.is_none());
        assert_eq!(author(&s, scene).await, before);
        let clone = prepare_scene_edit(
            &s,
            target(&s),
            SceneEditRequest::CloneEntity { entity },
            "Copy host",
            &mut ids,
            context(),
        )
        .await
        .unwrap()
        .unwrap();
        s.apply_prepared(clone).await.unwrap();
        let doc = SceneProjectAdapter::new()
            .decode(&author(&s, scene).await.document.bytes)
            .unwrap();
        for c in doc.components.values() {
            if let SceneComponentKind::Effect(fx) = &c.kind {
                assert_eq!(
                    fx.anchors.values().next().unwrap().target.entity(),
                    c.entity
                );
            }
        }
        let snapshot = SceneResourceSnapshot::load(
            &s,
            scene,
            scene_editor::SceneSnapshotRequest {
                project,
                revision: s.revision(),
                limits: Default::default(),
                context: context(),
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(snapshot.effect_instances().unwrap().len(), 2);
        let catalog = s.current_catalog();
        let version = ResourceVersion {
            asset: effect,
            revision: catalog.assets[&effect].current_revision.unwrap(),
        };
        let preview = AssetResourceSnapshot::load(
            &s,
            version,
            effect_asset_kind(),
            scene_editor::SceneSnapshotRequest {
                project,
                revision: s.revision(),
                limits: Default::default(),
                context: context(),
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(preview.effects.len(), 1);
        assert_eq!(preview.textures.len(), 1);
        let mut bad = (*preview.effects[&version]).clone();
        bad.surfaces[0].output.flipbook = Some(cell_3d::effects::Flipbook {
            columns: 3,
            rows: 1,
            first_frame: 0,
            frame_count: 1,
            padding_pixels: 0,
            order: cell_3d::effects::FlipbookOrder::RowMajorTopLeft,
            sampling: cell_3d::effects::FlipbookSampling::Lifetime,
        });
        let fx_author = author(&s, effect).await;
        let rev = s.revision();
        let result = s
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: effect,
                    request: SemanticActionRequest {
                        request_id: ids.generate(),
                        target: effect_root_ref(effect),
                        operation: "effect.replace_document".parse().unwrap(),
                        arguments: BTreeMap::from([(
                            "effect.document".parse().unwrap(),
                            SemanticValue::Text(
                                String::from_utf8(
                                    AssetDocument::new(AssetData::Effect(bad)).encode().unwrap(),
                                )
                                .unwrap(),
                            ),
                        )]),
                        expected_revision: Some(fx_author.document.revision),
                        dry_run: false,
                    },
                },
                "Invalid atlas",
            )
            .unwrap();
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(s.revision(), rev);
        assert_eq!(author(&s, effect).await, fx_author);
        let save = prepare_scene_edit(
            &s,
            target(&s),
            SceneEditRequest::Save {
                message: "Save FX".into(),
            },
            "Save FX",
            &mut ids,
            context(),
        )
        .await
        .unwrap()
        .unwrap();
        s.apply_prepared(save).await.unwrap();
        drop(s);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        register(&reopened);
        let snapshot = SceneResourceSnapshot::load(
            &reopened,
            scene,
            scene_editor::SceneSnapshotRequest {
                project,
                revision: reopened.revision(),
                limits: Default::default(),
                context: context(),
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(snapshot.effect_instances().unwrap().len(), 2);
        assert!(
            prepare_scene_edit(
                &reopened,
                target(&reopened),
                SceneEditRequest::SetEffect {
                    component: c,
                    effect: binding
                },
                "Forbidden",
                &mut ids,
                context()
            )
            .await
            .is_err()
        );
    });
}

#[test]
fn prefab_effect_bindings_copy_internal_component_and_entity_identity() {
    let mut ids = SequenceIdGenerator::new(7700);
    let source: AssetId = ids.generate();
    let destination: AssetId = ids.generate();
    let effect: AssetId = ids.generate();
    let mut prefab = PrefabDocument::new(source, "Engine FX");
    let root = prefab.root;
    let transform = prefab.scene.entities[&root].components[0];
    prefab
        .scene
        .add_component(
            &mut ids,
            root,
            SceneComponentKind::Effect(EffectComponent {
                effect: AssetRef {
                    asset: effect,
                    revision: None,
                },
                enabled: true,
                seed_override: None,
                tint: [1.; 4],
                intensity: 1.,
                anchors: BTreeMap::from([(
                    LocalId::new("root").unwrap(),
                    EffectAnchorBinding {
                        target: EffectTarget::PrefabLocal {
                            entity: root,
                            component: transform,
                            model_node: None,
                        },
                        offset: SceneTransform::default(),
                    },
                )]),
                clock: EffectClockBinding::Scene {
                    group: LocalId::new("lesson").unwrap(),
                },
                clip_phase_maps: vec![],
                phase_offset_ticks: 0,
            }),
        )
        .unwrap();
    let adapter = PrefabProjectAdapter::new();
    let bytes = adapter.encode(&prefab).unwrap();
    let copied = adapter
        .duplicate_document_with_identities(
            source,
            destination,
            &bytes,
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(&BTreeMap::from([(source, destination)])),
                ..Default::default()
            },
        )
        .unwrap();
    let copied = adapter.decode(&copied).unwrap();
    assert_ne!(copied.root, root);
    let fx = copied
        .scene
        .components
        .values()
        .find_map(|c| {
            if let SceneComponentKind::Effect(fx) = &c.kind {
                Some(fx)
            } else {
                None
            }
        })
        .unwrap();
    let target = &fx.anchors.values().next().unwrap().target;
    assert_eq!(target.entity(), copied.root);
    assert_ne!(target.component(), transform);
    assert_eq!(
        copied.scene.components[&target.component()].entity,
        copied.root
    );
    assert_eq!(fx.effect.asset, effect);
}

#[test]
fn effect_replacement_has_complete_diff_and_rejects_foreign_target_and_aliases() {
    let mut ids = SequenceIdGenerator::new(9900);
    let asset: AssetId = ids.generate();
    let texture: AssetId = ids.generate();
    let mut document = AssetDocument::decode(&fx_json()).unwrap();
    document
        .bind(
            "smoke",
            AssetRef {
                asset: texture,
                revision: None,
            },
        )
        .unwrap();
    let before = document.encode().unwrap();
    let adapter = EffectAdapter::new();
    let AssetData::Effect(effect) = &mut document.data else {
        unreachable!()
    };
    effect.seed = 2;
    effect.name = "Changed FX".into();
    let after = document.encode().unwrap();
    let mut request = SemanticActionRequest {
        request_id: ids.generate(),
        target: effect_root_ref(asset),
        operation: "effect.replace_document".parse().unwrap(),
        arguments: BTreeMap::from([(
            "effect.document".parse().unwrap(),
            SemanticValue::Text(String::from_utf8(after.clone()).unwrap()),
        )]),
        expected_revision: Some(3),
        dry_run: false,
    };
    let result = adapter.apply_action(asset, &before, 3, &request).unwrap();
    assert_eq!(result.bytes, after);
    assert!(!result.diff.changes.is_empty());
    assert!(!result.reverse_diff.changes.is_empty());
    request.target = effect_root_ref(ids.generate());
    assert!(adapter.apply_action(asset, &before, 3, &request).is_err());
    assert!(adapter.validate_document(&fx_json()).is_err());
    assert!(
        adapter
            .duplicate_document_with_identities(
                asset,
                ids.generate(),
                &before,
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&BTreeMap::from([(texture, ids.generate())])),
                    ..Default::default()
                }
            )
            .is_ok()
    );
    document
        .bind(
            "smoke",
            AssetRef {
                asset: texture,
                revision: Some(ids.generate()),
            },
        )
        .unwrap();
    assert!(
        adapter
            .duplicate_document_with_identities(
                asset,
                ids.generate(),
                &document.encode().unwrap(),
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&BTreeMap::from([(texture, ids.generate())])),
                    ..Default::default()
                }
            )
            .is_err()
    );
}

#[test]
fn package_effect_remaps_pinned_revision_and_preserves_floating_reference() {
    let mut ids = SequenceIdGenerator::new(9920);
    let source: AssetId = ids.generate();
    let texture: AssetId = ids.generate();
    let destination = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let texture_copy = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let identities = BTreeMap::from([(source, destination), (texture, texture_copy)]);
    let kind = effect_asset_kind();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: destination,
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };
    for revision in [None, Some(ids.generate())] {
        let mut document = AssetDocument::decode(&fx_json()).unwrap();
        document
            .bind(
                "smoke",
                AssetRef {
                    asset: texture,
                    revision,
                },
            )
            .unwrap();
        let bytes = document.encode().unwrap();
        let exact = cell_project::ProjectDocumentIdentityMap {
            assets: identities
                .iter()
                .map(|(old, new)| (*old, new.asset))
                .collect(),
            revisions: revision
                .zip(texture_copy.revision)
                .map(|(old, new)| BTreeMap::from([((texture, old), new)]))
                .unwrap_or_default(),
            ..Default::default()
        };
        let copied = EffectAdapter::new()
            .prepare_package_document_with_identities(source, &bytes, &context, &exact)
            .unwrap();
        let refs = EffectAdapter::new().referenced_assets(&copied).unwrap();
        assert_eq!(refs[0].asset, texture_copy.asset);
        assert_eq!(refs[0].pinned_revision, revision.and(texture_copy.revision));
        assert!(
            EffectAdapter::new()
                .prepare_package_document_with_identities(
                    source,
                    &bytes,
                    &context,
                    &Default::default()
                )
                .is_err()
        );
    }
}

#[test]
fn package_prefab_remaps_pinned_effect_and_local_anchor_together() {
    let mut ids = SequenceIdGenerator::new(9940);
    let source: AssetId = ids.generate();
    let effect: AssetId = ids.generate();
    let destination = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let effect_copy = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let mut prefab = PrefabDocument::new(source, "Pinned FX");
    let root = prefab.root;
    let transform = prefab.scene.entities[&root].components[0];
    let effect_revision = ids.generate();
    prefab
        .scene
        .add_component(
            &mut ids,
            root,
            SceneComponentKind::Effect(EffectComponent {
                effect: AssetRef {
                    asset: effect,
                    revision: Some(effect_revision),
                },
                enabled: true,
                seed_override: None,
                tint: [1.; 4],
                intensity: 1.,
                anchors: BTreeMap::from([(
                    LocalId::new("root").unwrap(),
                    EffectAnchorBinding {
                        target: EffectTarget::PrefabLocal {
                            entity: root,
                            component: transform,
                            model_node: None,
                        },
                        offset: SceneTransform::default(),
                    },
                )]),
                clock: EffectClockBinding::Scene {
                    group: LocalId::new("lesson").unwrap(),
                },
                clip_phase_maps: vec![],
                phase_offset_ticks: 0,
            }),
        )
        .unwrap();
    let adapter = PrefabProjectAdapter::new();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: destination,
        kind: &AssetKind::Prefab,
        blobs: &[],
        bindings: &bindings,
    };
    let copy = adapter
        .prepare_package_document_with_identities(
            source,
            &adapter.encode(&prefab).unwrap(),
            &context,
            &cell_project::ProjectDocumentIdentityMap {
                assets: BTreeMap::from([(source, destination.asset), (effect, effect_copy.asset)]),
                revisions: BTreeMap::from([(
                    (effect, effect_revision),
                    effect_copy.revision.unwrap(),
                )]),
                ..Default::default()
            },
        )
        .unwrap();
    let copy = adapter.decode(&copy).unwrap();
    assert_ne!(copy.root, root);
    let fx = copy
        .scene
        .components
        .values()
        .find_map(|c| match &c.kind {
            SceneComponentKind::Effect(fx) => Some(fx),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        fx.effect,
        AssetRef {
            asset: effect_copy.asset,
            revision: effect_copy.revision
        }
    );
    let anchor = &fx.anchors.values().next().unwrap().target;
    assert_eq!(anchor.entity(), copy.root);
    assert_eq!(copy.scene.components[&anchor.component()].entity, copy.root);
}
