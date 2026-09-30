#![cfg(not(target_arch = "wasm32"))]
use blueprint_editor::behavior::behavior_owner_ref;
use cell_3d::document::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticRef, SemanticValue};
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};
use scene_editor::{PrefabProjectAdapter, SceneProjectAdapter};
use std::{collections::BTreeMap, sync::Arc};

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

#[test]
fn scene_prefab_latest_writer_is_nine_and_document_floor_tracks_advanced_behavior() {
    use blueprint_definition::{
        EventDeclaration, InterfaceDeclaration, InterfaceKind, PinType, PortDeclaration,
    };
    let mut ids = SequenceIdGenerator::new(69_010_000);
    for prefab in [false, true] {
        let asset = ids.generate();
        let adapter: Box<dyn ProjectDomainAdapter> = if prefab {
            Box::new(PrefabProjectAdapter::new_behavior())
        } else {
            Box::new(SceneProjectAdapter::new_behavior())
        };
        assert_eq!(adapter.minimum_project_epoch(), 9);
        let bytes = adapter.create_document(asset).unwrap();
        assert_eq!(adapter.minimum_document_epoch(&bytes).unwrap(), 8);
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: behavior_owner_ref(asset.into_raw()),
            operation: "behavior.ensure".parse().unwrap(),
            arguments: BTreeMap::new(),
            expected_revision: Some(0),
            dry_run: false,
        };
        let basic = adapter
            .apply_action(asset, &bytes, 0, &request)
            .unwrap()
            .bytes;
        assert_eq!(adapter.minimum_document_epoch(&basic).unwrap(), 8);
        let mut value: serde_json::Value = serde_json::from_slice(&basic).unwrap();
        let behavior = if prefab {
            value["scene"]["behavior"].clone()
        } else {
            value["behavior"].clone()
        };
        for ty in [PinType::Handle, PinType::Resource] {
            let mut changed = value.clone();
            let data = if prefab {
                &mut changed["scene"]["behavior"]
            } else {
                &mut changed["behavior"]
            };
            data["definition"]["events"].as_array_mut().unwrap().push(
                serde_json::to_value(EventDeclaration {
                    host_event: None,
                    entry: None,
                    id: ids.generate(),
                    name: "resource_or_owner".into(),
                    parameters: vec![PortDeclaration {
                        id: ids.generate(),
                        name: "value".into(),
                        data_type: ty,
                    }],
                })
                .unwrap(),
            );
            let encoded = serde_json::to_vec(&changed).unwrap();
            adapter.validate_document(&encoded).unwrap();
            assert_eq!(adapter.minimum_document_epoch(&encoded).unwrap(), 9);
        }
        for kind in [InterfaceKind::Function, InterfaceKind::Task] {
            let data = if prefab {
                &mut value["scene"]["behavior"]
            } else {
                &mut value["behavior"]
            };
            *data = behavior.clone();
            data["definition"]["interfaces"]
                .as_array_mut()
                .unwrap()
                .push(
                    serde_json::to_value(InterfaceDeclaration {
                        id: ids.generate(),
                        name: "callable_draft".into(),
                        kind,
                        inputs: Vec::new(),
                        outputs: Vec::new(),
                        graph: None,
                        variable: None,
                        event: None,
                    })
                    .unwrap(),
                );
            let encoded = serde_json::to_vec(&value).unwrap();
            adapter.validate_document(&encoded).unwrap();
            assert_eq!(adapter.minimum_document_epoch(&encoded).unwrap(), 9);
        }
    }
}

struct Fixture {
    session: Session,
    ids: SequenceIdGenerator,
    principal: PrincipalContext,
    asset: AssetId,
    entity: SceneEntityId,
    prefab: bool,
}
impl Fixture {
    async fn new(prefab: bool) -> Self {
        Self::new_with_saved(prefab, false).await
    }
    async fn new_with_saved(prefab: bool, saved: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(if prefab { 67_100_000 } else { 67_000_000 });
        let principal = PrincipalContext::new(ids.generate());
        let asset = ids.generate();
        let mut catalog = ResourceCatalog::new(ids.generate(), "embedded scene");
        for capability in [
            "asset.view",
            "project.migrate",
            "project.checkpoint",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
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
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: if prefab {
                    AssetKind::Prefab
                } else {
                    AssetKind::Scene
                },
                path: AssetPath::new(if prefab {
                    "Prefabs/Engine.prefab"
                } else {
                    "Scenes/Lesson.scene"
                })
                .unwrap(),
                display_name: "embedded owner".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            },
        );
        let (bytes, entity) = if prefab {
            let document = PrefabDocument::new(asset, "Engine");
            (
                PrefabProjectAdapter::new().encode(&document).unwrap(),
                document.root,
            )
        } else {
            let mut document = SceneDocument::new("Lesson");
            let entity = document
                .create_entity(&mut ids, None, "Engine anchor")
                .unwrap();
            (
                SceneProjectAdapter::new().encode(&document).unwrap(),
                entity,
            )
        };
        let storage = MemoryStorage::default();
        let bytes = if saved {
            let revision = ids.generate();
            let hash = db::BlobId::for_bytes(&bytes);
            let hex = hash.hex();
            storage
                .write_atomic(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!(".cell/objects/{}/{}", &hex[..2], hex),
                    )
                    .unwrap(),
                    &bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            storage
                .write_atomic(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        if prefab {
                            "Content/Prefabs/Engine.prefab"
                        } else {
                            "Content/Scenes/Lesson.scene"
                        },
                    )
                    .unwrap(),
                    &bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            catalog.assets.get_mut(&asset).unwrap().current_revision = Some(revision);
            catalog.revisions.insert(
                revision,
                db::AssetRevision {
                    id: revision,
                    asset_id: asset,
                    parent: None,
                    author: principal.principal(),
                    created_at: chrono::Utc::now(),
                    message: "保存基线".into(),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: hash,
                        len: bytes.len() as u64,
                    }],
                },
            );
            if prefab {
                let adapter = PrefabProjectAdapter::new();
                let mut doc = adapter.decode(&bytes).unwrap();
                doc.scene
                    .set_transform(
                        entity,
                        SceneTransform {
                            translation: [9., 2., 3.],
                            ..Default::default()
                        },
                    )
                    .unwrap();
                adapter.encode(&doc).unwrap()
            } else {
                let adapter = SceneProjectAdapter::new();
                let mut doc = adapter.decode(&bytes).unwrap();
                doc.set_transform(
                    entity,
                    SceneTransform {
                        translation: [9., 2., 3.],
                        ..Default::default()
                    },
                )
                .unwrap();
                adapter.encode(&doc).unwrap()
            }
        } else {
            bytes
        };
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: if prefab { "cell.prefab" } else { "cell.scene" }.into(),
                revision: 4,
                bytes: bytes.into(),
                dirty: true,
            },
        );
        let mut session = Session::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        if prefab {
            session
                .register_domain_adapter(Arc::new(PrefabProjectAdapter::new_behavior()))
                .unwrap();
        } else {
            session
                .register_domain_adapter(Arc::new(SceneProjectAdapter::new_behavior()))
                .unwrap();
        }
        let plan = session
            .prepare_domain_migration(principal.clone(), &[asset])
            .await
            .unwrap();
        assert_eq!(plan.target_epoch(), 9);
        if saved {
            assert_eq!(plan.entries().len(), 2);
            assert!(
                plan.entries()
                    .iter()
                    .all(|entry| entry.from_schema == 1 && entry.to_schema == 6)
            );
            assert_ne!(plan.entries()[0].before, plan.entries()[1].before);
            assert!(plan.history_backup_bytes() > 0);
        }
        let result = session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        Self {
            session,
            ids,
            principal,
            asset,
            entity,
            prefab,
        }
    }
    fn command(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "内嵌行为回归".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn action(
        &mut self,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
    ) -> ProjectCommandRequest {
        let action = SemanticActionRequest {
            request_id: self.ids.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments,
            expected_revision: Some(self.session.state().working_copies[&self.asset].revision),
            dry_run: false,
        };
        self.command(ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: action,
        })
    }
    fn scene(&self) -> SceneDocument {
        let bytes = &self.session.state().working_copies[&self.asset].bytes;
        if self.prefab {
            PrefabProjectAdapter::new_behavior()
                .decode(bytes)
                .unwrap()
                .scene
        } else {
            SceneProjectAdapter::new_behavior().decode(bytes).unwrap()
        }
    }
    async fn execute(&mut self, request: ProjectCommandRequest) -> ProjectCommandResult {
        self.session.execute(&request).await
    }
}

#[test]
fn owner_handler_is_one_transaction_transform_preserves_it_and_save_reopen_keeps_it() {
    pollster::block_on(async {
        for prefab in [false, true] {
            let mut f = Fixture::new(prefab).await;
            assert_eq!(f.scene().schema_version, 6);
            assert!(f.scene().behavior.is_none());
            let before = f.session.history_state().undo_len;
            let request = f.action(
                behavior_owner_ref(f.asset.into_raw()),
                "behavior.event_handler_ensure",
                BTreeMap::from([(
                    "behavior.host_event".parse().unwrap(),
                    SemanticValue::Text(
                        if prefab {
                            "prefab.ready"
                        } else {
                            "scene.ready"
                        }
                        .into(),
                    ),
                )]),
            );
            let result = f.execute(request).await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            assert_eq!(f.session.history_state().undo_len, before + 1);
            let behavior = f.scene().behavior.unwrap();
            assert_eq!(behavior.definition.handlers.len(), 1);
            let undo = f.command(ProjectCommand::Undo);
            assert_eq!(f.execute(undo).await.status, ProjectCommandStatus::Applied);
            assert!(f.scene().behavior.is_none());
            let redo = f.command(ProjectCommand::Redo);
            assert_eq!(f.execute(redo).await.status, ProjectCommandStatus::Applied);
            assert_eq!(f.scene().behavior.as_ref(), Some(&behavior));
            let mut target = scene_editor::entity_ref(f.asset, f.entity);
            if prefab {
                let cell_semantics::SemanticIdentity::DocumentPath { path, .. } =
                    &mut target.identity
                else {
                    panic!()
                };
                *path = cell_semantics::SemanticPath::new(
                    path.as_str().replacen("scene/", "prefab/", 1),
                )
                .unwrap();
                target.kind = "prefab.entity".parse().unwrap();
            }
            let mut arguments = BTreeMap::new();
            for (key, value) in [
                ("translation_x", 3.),
                ("translation_y", 4.),
                ("translation_z", 5.),
                ("rotation_x", 0.),
                ("rotation_y", 0.),
                ("rotation_z", 0.),
                ("rotation_w", 1.),
                ("scale_x", 1.),
                ("scale_y", 1.),
                ("scale_z", 1.),
            ] {
                arguments.insert(
                    format!("{}.{key}", if prefab { "prefab" } else { "scene" })
                        .parse()
                        .unwrap(),
                    SemanticValue::Number(value),
                );
            }
            let request = f.action(
                target,
                if prefab {
                    "prefab.transform_set"
                } else {
                    "scene.transform_set"
                },
                arguments,
            );
            assert_eq!(
                f.execute(request).await.status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(f.scene().behavior.as_ref(), Some(&behavior));
            assert_eq!(
                f.scene().transform(f.entity).unwrap().translation,
                [3., 4., 5.]
            );
            let save = f.command(ProjectCommand::CommitWorkingCopy {
                asset: f.asset,
                message: "保存内嵌行为".into(),
            });
            assert_eq!(f.execute(save).await.status, ProjectCommandStatus::Applied);
            assert!(!f.session.state().working_copies[&f.asset].dirty);
            let storage = f.session.into_storage();
            let reopened = Session::open(
                storage,
                ProjectAccessMode::ReadOnly,
                f.ids,
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            let copy = &reopened.state().working_copies[&f.asset];
            let scene = if prefab {
                PrefabProjectAdapter::new_behavior()
                    .decode(&copy.bytes)
                    .unwrap()
                    .scene
            } else {
                SceneProjectAdapter::new_behavior()
                    .decode(&copy.bytes)
                    .unwrap()
            };
            assert_eq!(scene.behavior.as_ref(), Some(&behavior));
        }
    });
}

#[test]
fn unsupported_target_event_stale_revision_and_permission_keep_confirmed_state_and_head() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let request = f.action(
            behavior_owner_ref(f.asset.into_raw()),
            "behavior.ensure",
            Default::default(),
        );
        assert_eq!(
            f.execute(request).await.status,
            ProjectCommandStatus::Applied
        );
        let before = f.session.state().clone();
        let history = f.session.history_state();
        let head_path = VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap();
        let head = f
            .session
            .storage()
            .read(&head_path, &OperationContext::default())
            .unwrap();
        for variant in 0..3 {
            let mut request = f.action(
                behavior_owner_ref(f.asset.into_raw()),
                "behavior.event_handler_ensure",
                BTreeMap::from([
                    (
                        "behavior.host_event".parse().unwrap(),
                        SemanticValue::Text("scene.clip_finished".into()),
                    ),
                    (
                        "behavior.target".parse().unwrap(),
                        SemanticValue::Reference(Box::new(scene_editor::entity_ref(
                            f.asset, f.entity,
                        ))),
                    ),
                ]),
            );
            if variant == 1 {
                if let ProjectCommand::ApplySemanticAction { request, .. } = &mut request.command {
                    request.expected_revision = Some(0);
                }
            }
            if variant == 2 {
                request.principal = PrincipalContext::new(f.ids.generate());
            }
            assert_ne!(
                f.execute(request).await.status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(f.session.state(), &before);
            assert_eq!(f.session.history_state(), history);
            assert_eq!(
                f.session
                    .storage()
                    .read(&head_path, &OperationContext::default())
                    .unwrap(),
                head
            );
        }
    });
}

#[test]
fn explicit_migration_keeps_saved_and_dirty_images_distinct_with_the_same_local_ids() {
    pollster::block_on(async {
        for prefab in [false, true] {
            let f = Fixture::new_with_saved(prefab, true).await;
            assert!(f.session.state().working_copies[&f.asset].dirty);
            assert_eq!(
                f.scene().transform(f.entity).unwrap().translation,
                [9., 2., 3.]
            );
            assert_eq!(f.scene().schema_version, 6);
            let revision = f.session.state().catalog.assets[&f.asset]
                .current_revision
                .unwrap();
            let blob = &f.session.state().catalog.revisions[&revision].blobs[0];
            let hash = blob.blob.hex();
            let bytes = f
                .session
                .storage()
                .read(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!(".cell/objects/{}/{}", &hash[..2], hash),
                    )
                    .unwrap(),
                    &OperationContext::default(),
                )
                .unwrap();
            let saved = if prefab {
                PrefabProjectAdapter::new_behavior()
                    .decode(&bytes)
                    .unwrap()
                    .scene
            } else {
                SceneProjectAdapter::new_behavior().decode(&bytes).unwrap()
            };
            assert_eq!(saved.schema_version, 6);
            assert_eq!(saved.transform(f.entity).unwrap().translation, [0., 0., 0.]);
            assert_eq!(
                saved.entities.keys().collect::<Vec<_>>(),
                f.scene().entities.keys().collect::<Vec<_>>()
            );
            assert!(!f.session.state().catalog.checkpoints.is_empty());
        }
    });
}

#[test]
fn reuse_migration_extraction_query_copy_and_reopen_preserve_real_sources() {
    pollster::block_on(async {
        for prefab in [false, true] {
            let mut f = Fixture::new(prefab).await;
            let ensure = f.action(
                behavior_owner_ref(f.asset.into_raw()),
                "behavior.ensure",
                Default::default(),
            );
            assert_eq!(
                f.execute(ensure).await.status,
                ProjectCommandStatus::Applied
            );
            let definition = f.scene().behavior.unwrap().definition.id;
            let create = f.action(
                blueprint_editor::behavior::definition_ref(f.asset.into_raw(), definition),
                "behavior.variable_create",
                [
                    (
                        "behavior.name".parse().unwrap(),
                        SemanticValue::Text("counter".into()),
                    ),
                    (
                        "behavior.type".parse().unwrap(),
                        SemanticValue::Text("integer".into()),
                    ),
                ]
                .into(),
            );
            assert_eq!(
                f.execute(create).await.status,
                ProjectCommandStatus::Applied
            );
            let variable = f.scene().behavior.as_ref().unwrap().definition.variables[0].id;
            let graph = f.scene().behavior.as_ref().unwrap().definition.graphs[0].id;
            let local_ref = if prefab {
                scene_editor::prefab_entity_ref(f.asset, f.entity)
            } else {
                scene_editor::entity_ref(f.asset, f.entity)
            };
            let local = f.action(
                blueprint_editor::graph_semantic_ref(
                    f.asset.into_raw(),
                    blueprint_editor::GraphTarget::Definition { definition, graph },
                ),
                "behavior.local_reference_create",
                [
                    (
                        "behavior.name".parse().unwrap(),
                        SemanticValue::Text("host".into()),
                    ),
                    (
                        "behavior.target".parse().unwrap(),
                        SemanticValue::Reference(Box::new(local_ref.clone())),
                    ),
                    (
                        "blueprint.position_x".parse().unwrap(),
                        SemanticValue::Number(20.),
                    ),
                    (
                        "blueprint.position_y".parse().unwrap(),
                        SemanticValue::Number(30.),
                    ),
                ]
                .into(),
            );
            assert_eq!(f.execute(local).await.status, ProjectCommandStatus::Applied);
            let binding = f.scene().behavior.as_ref().unwrap().definition.bindings[0].id;

            let old_definition = f.scene().behavior.unwrap().definition.id;
            let save = f.command(ProjectCommand::CommitWorkingCopy {
                asset: f.asset,
                message: "old6 baseline".into(),
            });
            assert_eq!(f.execute(save).await.status, ProjectCommandStatus::Applied);
            let before_bytes = f.session.state().working_copies[&f.asset].bytes.clone();
            let adapter: Arc<dyn ProjectDomainAdapter> = if prefab {
                Arc::new(PrefabProjectAdapter::reuse_authoring())
            } else {
                Arc::new(SceneProjectAdapter::reuse_authoring())
            };
            assert_eq!(adapter.minimum_document_epoch(&before_bytes).unwrap(), 9);
            assert_eq!(
                adapter
                    .migrate_document(f.asset, &before_bytes)
                    .unwrap()
                    .unwrap()
                    .to_schema,
                7
            );
            f.session.configure_domain_adapter(adapter.clone()).unwrap();
            f.session
                .register_domain_adapter(Arc::new(
                    blueprint_editor::BlueprintLibraryProjectAdapter::new(),
                ))
                .unwrap();
            let plan = f
                .session
                .prepare_domain_migration(f.principal.clone(), &[f.asset])
                .await
                .unwrap();
            assert_eq!(plan.target_epoch(), 11);
            assert_eq!(
                f.session.apply_domain_migration(plan).await.status,
                ProjectCommandStatus::Applied
            );
            let attachment = f.scene().attachment.unwrap();
            assert_eq!(attachment.source.definition_id(), old_definition);
            let saved_owner = f.session.state().catalog.assets[&f.asset].current_revision;
            let rev = f.session.state().working_copies[&f.asset].revision;
            let action = SemanticActionRequest {
                request_id: f.ids.generate(),
                target: blueprint_editor::attachment_authoring::attachment_ref(
                    f.asset.into_raw(),
                    attachment.slot_id,
                ),
                operation: "behavior.extract_shared".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(rev),
                dry_run: false,
            };
            let request = f.command(ProjectCommand::ExtractDomainArtifact {
                asset: f.asset,
                request: action,
                destination: ProjectEntryRef::Project {
                    id: f.session.state().catalog.project_id,
                },
                name: "Reusable.blueprint_library".into(),
                pin_new_reference: true,
            });
            let before = f.session.state().clone();
            let history = f.session.history_state();
            let plan = f.session.prepare_command(&request).await.unwrap();
            assert_eq!(f.session.state(), &before);
            let result = f.session.apply_prepared(plan).await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            assert_eq!(result.history.undo_len, history.undo_len + 1);
            assert_eq!(
                f.session.state().catalog.assets[&f.asset].current_revision,
                saved_owner
            );
            let shared = f.scene().attachment.unwrap();
            assert_eq!(shared.slot_id, attachment.slot_id);
            let blueprint_definition::BehaviorSource::Shared {
                resource,
                definition,
            } = shared.source
            else {
                panic!("expected actual Shared source")
            };
            assert_eq!(definition, old_definition);
            assert!(resource.revision.is_some());
            assert_eq!(
                resource.kind,
                blueprint_editor::library_document::library_asset_kind()
            );
            assert!(f.session.state().working_copies[&f.asset].dirty);
            let view = f
                .session
                .query_domain(&f.principal, &ProjectDomainQuery::new(f.asset))
                .await
                .unwrap();
            assert!(
                view.snapshot
                    .nodes
                    .iter()
                    .any(|n| n.kind.as_str() == "behavior.slot_variable")
            );
            assert!(
                !view
                    .snapshot
                    .nodes
                    .iter()
                    .any(|n| n.kind.as_str() == "blueprint.graph")
            );
            let set = f.action(
                blueprint_editor::attachment_authoring::slot_member_ref(
                    f.asset.into_raw(),
                    attachment.slot_id,
                    "variables",
                    variable,
                ),
                "behavior.slot_initial_set",
                [(
                    "behavior.value".parse().unwrap(),
                    SemanticValue::Object(
                        [
                            (
                                "behavior.kind".parse().unwrap(),
                                SemanticValue::Text("integer".into()),
                            ),
                            (
                                "behavior.value".parse().unwrap(),
                                SemanticValue::Integer(12),
                            ),
                        ]
                        .into(),
                    ),
                )]
                .into(),
            );
            assert_eq!(f.execute(set).await.status, ProjectCommandStatus::Applied);
            assert_eq!(
                f.scene().attachment.as_ref().unwrap().slot.initial_values[&variable],
                blueprint_definition::AuthorValue::Integer(12)
            );
            // A host with no attachment cannot publish an invalid intermediate slot.
            let remove = f.action(
                blueprint_editor::attachment_authoring::attachment_ref(
                    f.asset.into_raw(),
                    attachment.slot_id,
                ),
                "behavior.remove",
                Default::default(),
            );
            assert_eq!(
                f.execute(remove).await.status,
                ProjectCommandStatus::Applied
            );
            let source_args: BTreeMap<_, _> = [
                (
                    "behavior.resource".parse().unwrap(),
                    SemanticValue::Object(
                        [
                            (
                                "behavior.asset".parse().unwrap(),
                                SemanticValue::Text(resource.asset.to_string()),
                            ),
                            (
                                "behavior.expected_kind".parse().unwrap(),
                                SemanticValue::Text("blueprint_library".into()),
                            ),
                            (
                                "behavior.pinned_revision".parse().unwrap(),
                                SemanticValue::Text(resource.revision.unwrap().to_string()),
                            ),
                        ]
                        .into(),
                    ),
                ),
                (
                    "behavior.definition".parse().unwrap(),
                    SemanticValue::Reference(Box::new(blueprint_editor::behavior::definition_ref(
                        resource.asset.into_raw(),
                        definition,
                    ))),
                ),
            ]
            .into();
            let before = f.session.state().clone();
            let history = f.session.history_state();
            let invalid = f.action(
                behavior_owner_ref(f.asset.into_raw()),
                "behavior.source_set",
                source_args.clone(),
            );
            assert_eq!(
                f.execute(invalid).await.status,
                ProjectCommandStatus::Rejected
            );
            assert_eq!(f.session.state(), &before);
            assert_eq!(f.session.history_state(), history);
            let mut source_args = source_args;
            source_args.insert(
                "behavior.targets".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Object(
                    [
                        (
                            "behavior.binding".parse().unwrap(),
                            SemanticValue::Reference(Box::new(
                                blueprint_editor::behavior::member_ref(
                                    resource.asset.into_raw(),
                                    definition,
                                    "bindings",
                                    binding,
                                ),
                            )),
                        ),
                        (
                            "behavior.target".parse().unwrap(),
                            SemanticValue::Reference(Box::new(local_ref)),
                        ),
                    ]
                    .into(),
                )]),
            );
            source_args.insert(
                "behavior.initial_values".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Object(
                    [
                        (
                            "behavior.variable".parse().unwrap(),
                            SemanticValue::Reference(Box::new(
                                blueprint_editor::behavior::member_ref(
                                    resource.asset.into_raw(),
                                    definition,
                                    "variables",
                                    variable,
                                ),
                            )),
                        ),
                        (
                            "behavior.value".parse().unwrap(),
                            blueprint_editor::behavior::author_value_semantic(
                                &blueprint_definition::AuthorValue::Integer(12),
                            ),
                        ),
                    ]
                    .into(),
                )]),
            );
            let attach = f.action(
                behavior_owner_ref(f.asset.into_raw()),
                "behavior.source_set",
                source_args,
            );
            let result = f.execute(attach).await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            assert_eq!(result.history.undo_len, history.undo_len + 1);
            assert_ne!(
                f.scene().attachment.as_ref().unwrap().slot_id,
                attachment.slot_id
            );
            assert_eq!(
                f.scene().attachment.as_ref().unwrap().slot.targets[&binding],
                SceneBehaviorTarget::Entity { entity: f.entity }
            );
            let owner_body = f.session.state().working_copies[&f.asset].bytes.clone();
            let destination = f.ids.generate();
            let copied = adapter
                .duplicate_document_with_identities(
                    f.asset,
                    destination,
                    &owner_body,
                    &ProjectDocumentIdentityMap::default(),
                )
                .unwrap();
            let copied_scene = if prefab {
                PrefabProjectAdapter::reuse_authoring()
                    .decode(&copied)
                    .unwrap()
                    .scene
            } else {
                SceneProjectAdapter::reuse_authoring()
                    .decode(&copied)
                    .unwrap()
            };
            let copied_attachment = copied_scene.attachment.unwrap();
            assert_ne!(copied_attachment.slot_id, attachment.slot_id);
            assert_eq!(copied_attachment.source.definition_id(), definition);
            let mut missing = ProjectDocumentIdentityMap::default();
            missing.assets.insert(resource.asset, f.ids.generate());
            assert!(
                adapter
                    .duplicate_document_with_identities(f.asset, destination, &owner_body, &missing)
                    .is_err()
            );
            let mapped_revision = f.ids.generate();
            missing.revisions.insert(
                (resource.asset, resource.revision.unwrap()),
                mapped_revision,
            );
            missing.destination_project = Some(f.session.state().catalog.project_id);
            let remapped = adapter
                .duplicate_document_with_identities(f.asset, destination, &owner_body, &missing)
                .unwrap();
            let remapped = if prefab {
                PrefabProjectAdapter::reuse_authoring()
                    .decode(&remapped)
                    .unwrap()
                    .scene
            } else {
                SceneProjectAdapter::reuse_authoring()
                    .decode(&remapped)
                    .unwrap()
            };
            let remapped = remapped.attachment.unwrap();
            let blueprint_definition::BehaviorSource::Shared {
                resource: copied_resource,
                definition: copied_definition,
            } = remapped.source
            else {
                panic!("Shared retained")
            };
            assert_eq!(copied_resource.asset, missing.assets[&resource.asset]);
            assert_eq!(copied_resource.revision, Some(mapped_revision));
            assert_eq!(
                copied_definition,
                blueprint_definition::copied_behavior_identity(
                    missing.assets[&resource.asset].into_raw(),
                    "definition",
                    definition
                )
            );
            let copied_variable = blueprint_definition::copied_behavior_identity(
                missing.assets[&resource.asset].into_raw(),
                "variable",
                variable,
            );
            assert_eq!(
                remapped.slot.initial_values[&copied_variable],
                blueprint_definition::AuthorValue::Integer(12)
            );
            let save = f.command(ProjectCommand::SaveAll);
            assert_eq!(f.execute(save).await.status, ProjectCommandStatus::Applied);
            let storage = f.session.into_storage();
            let reopened = Session::open(
                storage,
                ProjectAccessMode::ReadOnly,
                f.ids,
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            let body = &reopened.state().working_copies[&f.asset].bytes;
            assert_eq!(body.as_ref(), owner_body.as_ref());
            assert_eq!(adapter.minimum_document_epoch(body).unwrap(), 11);
        }
    });
}
