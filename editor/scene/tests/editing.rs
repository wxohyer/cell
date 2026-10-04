#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;

use std::{cell::Cell, sync::Arc};

use cell_3d::document::{SceneComponentKind, SceneDocument, SceneEntityId, SceneTransform};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectChange, ProjectCommand, ProjectCommandResult, ProjectCommandStatus, ProjectEntryRef,
    ProjectErrorCode, ProjectPreparedCommand, ProjectSessionAdapterPort, ProjectSessionCommandPort,
    ProjectSessionErrorCode as Code, ProjectSessionExternalPort, ProjectSessionFuture,
    ProjectSessionPortError, ProjectSessionQueryPort,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticIdentity, SemanticName, SemanticPath,
    SemanticRef, SemanticValue,
};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{
    PrefabProjectAdapter, SceneEditRequest, SceneEditTarget, SceneProjectAdapter,
    created_scene_entity, entity_ref, plan_scene_scalar_edit, prepare_scene_edit,
};

#[test]
fn scalar_plan_preserves_other_transform_channels_and_author_baseline() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let entity = fixture.create(None, "Cylinder").await;
        let scene = fixture.document().await;
        let before = author(&fixture.session, fixture.scene).await;
        let planned = plan_scene_scalar_edit(
            fixture.scene,
            &scene,
            before.document.revision,
            &SceneEditRequest::SetTranslationAxis {
                entity,
                axis: 0,
                value: 4.0,
            },
            &mut fixture.ids,
        )
        .unwrap()
        .unwrap();
        let ProjectCommand::ApplySemanticAction { asset, request } = planned else {
            panic!("scalar planner must return a semantic command");
        };
        assert_eq!(asset, fixture.scene);
        assert_eq!(request.expected_revision, Some(before.document.revision));
        assert_eq!(request.operation.as_str(), "scene.transform_set");
        assert_eq!(
            request.arguments[&"scene.translation_x".parse().unwrap()],
            SemanticValue::Number(4.0)
        );
        assert_eq!(
            request.arguments[&"scene.rotation_w".parse().unwrap()],
            SemanticValue::Number(1.0)
        );
        assert!(
            plan_scene_scalar_edit(
                fixture.scene,
                &scene,
                before.document.revision,
                &SceneEditRequest::SetTranslationAxis {
                    entity,
                    axis: 0,
                    value: 0.0
                },
                &mut fixture.ids,
            )
            .unwrap()
            .is_none()
        );
        assert_eq!(
            author(&fixture.session, fixture.scene).await.document.bytes,
            before.document.bytes
        );
    });
}

#[path = "support/editing_fragments.rs"]
mod fragment_tests;

struct Fixture {
    _temp: tempfile::TempDir,
    session: DesktopProjectSession,
    scene: AssetId,
    prefab: AssetId,
    ids: SequenceIdGenerator,
}

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Editing.cell");
        let project = SequenceIdGenerator::default().generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Editing")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "Editing")
                .await
                .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        register_adapters(&session);
        for (name, kind) in [
            ("Main.scene", AssetKind::Scene),
            ("Unit.prefab", AssetKind::Prefab),
        ] {
            execute(
                &session,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: name.into(),
                    kind,
                },
            );
        }
        let catalog = session.current_catalog();
        Self {
            _temp: temp,
            scene: catalog
                .asset_by_path(&AssetPath::new("Main.scene").unwrap())
                .unwrap()
                .id,
            prefab: catalog
                .asset_by_path(&AssetPath::new("Unit.prefab").unwrap())
                .unwrap()
                .id,
            session,
            ids: SequenceIdGenerator::new(39_000_000),
        }
    }

    fn target(&self) -> SceneEditTarget {
        SceneEditTarget {
            project: self.session.manifest().project_id,
            scene: self.scene,
            expected_project_revision: self.session.revision(),
        }
    }

    async fn prepare_at(
        &mut self,
        target: SceneEditTarget,
        request: SceneEditRequest,
        context: OperationContext,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        let before = (
            self.session.revision(),
            self.session.history_state(),
            self.session.current_catalog(),
            self.session.working_copy(self.scene),
        );
        let prepared = prepare_scene_edit(
            &self.session,
            target,
            request,
            "Scene editing regression",
            &mut self.ids,
            context,
        )
        .await;
        assert_eq!(
            (
                self.session.revision(),
                self.session.history_state(),
                self.session.current_catalog(),
                self.session.working_copy(self.scene),
            ),
            before,
            "preparation, including rejection and no-op, must not mutate the project"
        );
        prepared
    }

    async fn prepare(&mut self, request: SceneEditRequest) -> Option<ProjectPreparedCommand> {
        self.prepare_at(self.target(), request, OperationContext::default())
            .await
            .unwrap()
    }

    async fn apply(&mut self, request: SceneEditRequest) -> ProjectCommandResult {
        let prepared = self.prepare(request).await.expect("expected a mutation");
        let result = self.session.apply_prepared(prepared).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        result
    }

    async fn create(&mut self, parent: Option<SceneEntityId>, name: &str) -> SceneEntityId {
        let result = self
            .apply(SceneEditRequest::CreateEntity {
                parent,
                name: name.into(),
            })
            .await;
        created_scene_entity(&result, self.scene)
            .expect("one created entity in the applied Scene diff")
    }

    async fn document(&self) -> SceneDocument {
        serde_json::from_slice(&author(&self.session, self.scene).await.document.bytes).unwrap()
    }

    async fn set_transform(&mut self, entity: SceneEntityId, transform: SceneTransform) {
        let before = author(&self.session, self.scene).await;
        let values = [
            ("scene.translation_x", transform.translation[0]),
            ("scene.translation_y", transform.translation[1]),
            ("scene.translation_z", transform.translation[2]),
            ("scene.rotation_x", transform.rotation[0]),
            ("scene.rotation_y", transform.rotation[1]),
            ("scene.rotation_z", transform.rotation[2]),
            ("scene.rotation_w", transform.rotation[3]),
            ("scene.scale_x", transform.scale[0]),
            ("scene.scale_y", transform.scale[1]),
            ("scene.scale_z", transform.scale[2]),
        ];
        execute(
            &self.session,
            ProjectCommand::ApplySemanticAction {
                asset: self.scene,
                request: SemanticActionRequest {
                    request_id: self.ids.generate(),
                    target: entity_ref(self.scene, entity),
                    operation: "scene.transform_set".parse().unwrap(),
                    arguments: values
                        .into_iter()
                        .map(|(key, value)| {
                            (
                                SemanticName::new(key).unwrap(),
                                SemanticValue::Number(value),
                            )
                        })
                        .collect(),
                    expected_revision: Some(before.document.revision),
                    dry_run: false,
                },
            },
        );
    }
}

fn register_adapters(session: &DesktopProjectSession) {
    session
        .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
        .unwrap();
}

fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
    let result = session
        .execute_command(command, "Scene editing fixture")
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    result
}

async fn author(session: &DesktopProjectSession, scene: AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset: scene,
                expected_project_revision: session.revision(),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}

#[test]
fn prepared_hierarchy_prefab_and_subtree_delete_share_project_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let root = f.create(None, "Root").await;
        let child = f.create(Some(root), "Child").await;
        let result = f
            .apply(SceneEditRequest::InstantiatePrefab {
                parent: Some(child),
                prefab: f.prefab,
                name: "Unit instance".into(),
            })
            .await;
        let instance = created_scene_entity(&result, f.scene).unwrap();
        let document = f.document().await;
        assert_eq!(document.roots, vec![root]);
        assert_eq!(document.entities[&root].children, vec![child]);
        assert_eq!(document.entities[&child].children, vec![instance]);
        assert_eq!(document.entities[&instance].parent, Some(child));
        assert_eq!(document.entities[&instance].name, "Unit instance");
        assert!(document.components.values().any(|component| {
            component.entity == instance
                && matches!(component.kind,
                SceneComponentKind::PrefabInstance { prefab, .. } if prefab == f.prefab)
        }));
        document.validate().unwrap();
        let result = f
            .apply(SceneEditRequest::DeleteEntity { entity: child })
            .await;
        assert_eq!(created_scene_entity(&result, f.scene), None);
        let deleted = f.document().await;
        assert_eq!(deleted.entities.len(), 1);
        assert!(deleted.entities[&root].children.is_empty());
        assert!(
            deleted
                .components
                .values()
                .all(|component| component.entity == root)
        );
        deleted.validate().unwrap();
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(
            f.document().await,
            document,
            "Undo restores the same persistent IDs"
        );
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, deleted);
    });
}

#[test]
fn translation_axis_edit_preserves_other_axes_rotation_and_negative_scale() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let entity = f.create(None, "Mirrored rotated entity").await;
        let mut expected = SceneTransform {
            translation: [2.25, -4.5, 8.],
            rotation: [0., 0.6, 0., 0.8],
            scale: [-2., 3., 0.5],
        };
        f.set_transform(entity, expected).await;
        for (axis, value) in [(1, 11.5), (0, -7.25), (2, 0.125)] {
            f.apply(SceneEditRequest::SetTranslationAxis {
                entity,
                axis,
                value,
            })
            .await;
            expected.translation[axis] = value;
            assert_eq!(*f.document().await.transform(entity).unwrap(), expected);
        }
        execute(&f.session, ProjectCommand::Undo);
        expected.translation[2] = 8.;
        assert_eq!(*f.document().await.transform(entity).unwrap(), expected);
        let before = expected;
        expected.translation = [11., 22., 33.];
        f.apply(SceneEditRequest::SetTranslation {
            entity,
            translation: expected.translation,
        })
        .await;
        assert_eq!(*f.document().await.transform(entity).unwrap(), expected);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(
            *f.document().await.transform(entity).unwrap(),
            before,
            "the three displayed axes form one edit and retain rotation/scale"
        );
        let target = f.target();
        assert!(
            f.prepare_at(
                target,
                SceneEditRequest::SetTranslation {
                    entity,
                    translation: [0., f64::NAN, 0.],
                },
                OperationContext::default()
            )
            .await
            .is_err()
        );
    });
}

#[test]
fn unchanged_translation_and_clean_save_do_not_create_commands_or_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let entity = f.create(None, "Stable").await;
        assert!(
            f.prepare(SceneEditRequest::SetTranslationAxis {
                entity,
                axis: 0,
                value: 0.,
            })
            .await
            .is_none()
        );
        f.apply(SceneEditRequest::Save {
            message: "First save".into(),
        })
        .await;
        let before = author(&f.session, f.scene).await;
        assert!(!before.document.dirty);
        for request in [
            SceneEditRequest::Save {
                message: "Already saved".into(),
            },
            SceneEditRequest::SetTranslationAxis {
                entity,
                axis: 2,
                value: 0.,
            },
        ] {
            assert!(f.prepare(request).await.is_none());
        }
        assert_eq!(author(&f.session, f.scene).await, before);
    });
}

#[test]
fn hierarchy_moves_preserve_local_transform_and_form_single_history_steps_then_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let left = f.create(None, "Left parent").await;
        let right = f.create(None, "Right parent").await;
        let child = f.create(Some(left), "Moved child").await;
        let sibling = f.create(Some(right), "Existing sibling").await;
        let transform = SceneTransform {
            translation: [3., -4., 8.],
            rotation: [0., 0.6, 0., 0.8],
            scale: [-2., 3., 0.5],
        };
        f.set_transform(child, transform).await;
        f.set_transform(
            right,
            SceneTransform {
                translation: [100., 200., 300.],
                ..Default::default()
            },
        )
        .await;
        let before = f.document().await;
        let history = f.session.history_state();
        f.apply(SceneEditRequest::ReparentEntity {
            entity: child,
            parent: Some(right),
            index: 0,
        })
        .await;
        let reparented = f.document().await;
        assert_eq!(reparented.roots, vec![left, right]);
        assert!(reparented.entities[&left].children.is_empty());
        assert_eq!(reparented.entities[&right].children, vec![child, sibling]);
        assert_eq!(reparented.entities[&child].parent, Some(right));
        assert_eq!(*reparented.transform(child).unwrap(), transform);
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, before);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, reparented);

        let history = f.session.history_state();
        f.apply(SceneEditRequest::ReorderEntity {
            entity: child,
            index: 1,
        })
        .await;
        let reordered = f.document().await;
        assert_eq!(reordered.entities[&right].children, vec![sibling, child]);
        assert_eq!(*reordered.transform(child).unwrap(), transform);
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, reparented);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, reordered);

        f.apply(SceneEditRequest::ReparentEntity {
            entity: child,
            parent: None,
            index: 1,
        })
        .await;
        let roots = f.document().await;
        assert_eq!(roots.roots, vec![left, child, right]);
        assert_eq!(roots.entities[&right].children, vec![sibling]);
        assert_eq!(roots.entities[&child].parent, None);
        assert_eq!(*roots.transform(child).unwrap(), transform);
        f.apply(SceneEditRequest::ReorderEntity {
            entity: right,
            index: 0,
        })
        .await;
        let saved = f.document().await;
        assert_eq!(saved.roots, vec![right, left, child]);
        saved.validate().unwrap();
        f.apply(SceneEditRequest::Save {
            message: "Save hierarchy".into(),
        })
        .await;
        let saved_author = author(&f.session, f.scene).await;
        assert!(!saved_author.document.dirty);
        let root = f.session.root().to_owned();
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        register_adapters(&reopened);
        let actual = author(&reopened, f.scene).await;
        assert_eq!(actual.document.bytes, saved_author.document.bytes);
        let actual = SceneProjectAdapter::new()
            .decode(&actual.document.bytes)
            .unwrap();
        assert_eq!(actual, saved);
    });
}

#[test]
fn hierarchy_noops_and_clamped_end_indices_do_not_add_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let first = f.create(None, "First").await;
        let last = f.create(None, "Last").await;
        let child = f.create(Some(first), "Child").await;
        let before = author(&f.session, f.scene).await;
        let history = f.session.history_state();
        for request in [
            SceneEditRequest::ReorderEntity {
                entity: first,
                index: 0,
            },
            SceneEditRequest::ReorderEntity {
                entity: last,
                index: 999,
            },
            SceneEditRequest::ReparentEntity {
                entity: last,
                parent: None,
                index: 999,
            },
            SceneEditRequest::ReorderEntity {
                entity: child,
                index: 999,
            },
            SceneEditRequest::ReparentEntity {
                entity: child,
                parent: Some(first),
                index: 0,
            },
        ] {
            assert!(f.prepare(request).await.is_none());
        }
        assert_eq!(f.session.history_state(), history);
        assert_eq!(author(&f.session, f.scene).await, before);
        f.apply(SceneEditRequest::ReorderEntity {
            entity: first,
            index: 999,
        })
        .await;
        assert_eq!(f.document().await.roots, vec![last, first]);
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
    });
}

#[test]
fn hierarchy_moves_reject_missing_identities_cycles_integer_overflow_and_stale_targets() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let root = f.create(None, "Root").await;
        let child = f.create(Some(root), "Child").await;
        let missing = f.ids.generate();
        let before = author(&f.session, f.scene).await;
        let history = f.session.history_state();
        let mut requests = vec![
            SceneEditRequest::ReparentEntity {
                entity: missing,
                parent: None,
                index: 0,
            },
            SceneEditRequest::ReorderEntity {
                entity: missing,
                index: 0,
            },
            SceneEditRequest::ReparentEntity {
                entity: child,
                parent: Some(missing),
                index: 0,
            },
            SceneEditRequest::ReparentEntity {
                entity: root,
                parent: Some(root),
                index: 0,
            },
            SceneEditRequest::ReparentEntity {
                entity: root,
                parent: Some(child),
                index: 0,
            },
        ];
        if i64::try_from(usize::MAX).is_err() {
            requests.extend([
                SceneEditRequest::ReorderEntity {
                    entity: root,
                    index: usize::MAX,
                },
                SceneEditRequest::ReparentEntity {
                    entity: child,
                    parent: None,
                    index: usize::MAX,
                },
            ]);
        }
        for request in requests {
            let target = f.target();
            let error = f
                .prepare_at(target, request, OperationContext::default())
                .await
                .err()
                .expect("invalid hierarchy request");
            assert_eq!(error.code(), Code::InvalidRequest);
        }
        assert_eq!(author(&f.session, f.scene).await, before);
        assert_eq!(f.session.history_state(), history);

        let target = f.target();
        f.create(None, "Revision change").await;
        let error = f
            .prepare_at(
                target,
                SceneEditRequest::ReparentEntity {
                    entity: child,
                    parent: None,
                    index: 1,
                },
                OperationContext::default(),
            )
            .await
            .err()
            .expect("old target must be rejected");
        assert_eq!(error.code(), Code::RevisionConflict);
        assert_eq!(f.document().await.entities[&child].parent, Some(root));
    });
}

#[test]
fn saved_scene_reopens_read_only_with_exact_author_content_and_rejects_editing() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let entity = f.create(None, "Saved root").await;
        f.apply(SceneEditRequest::SetTranslationAxis {
            entity,
            axis: 1,
            value: -3.5,
        })
        .await;
        f.apply(SceneEditRequest::InstantiatePrefab {
            parent: Some(entity),
            prefab: f.prefab,
            name: "Saved instance".into(),
        })
        .await;
        f.apply(SceneEditRequest::Save {
            message: "Save for reopen".into(),
        })
        .await;
        let saved = author(&f.session, f.scene).await;
        assert!(saved.saved_revision.is_some());
        assert!(!saved.document.dirty);
        let root = f.session.root().to_owned();
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        register_adapters(&reopened);
        let history = reopened.history_state();
        let actual = author(&reopened, f.scene).await;
        assert_eq!(actual.document.bytes, saved.document.bytes);
        assert_eq!(actual.saved_revision, saved.saved_revision);
        assert!(!actual.document.dirty);
        let error = prepare_scene_edit(
            &reopened,
            SceneEditTarget {
                project: reopened.manifest().project_id,
                scene: f.scene,
                expected_project_revision: reopened.revision(),
            },
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Forbidden".into(),
            },
            "Readonly editing",
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .err()
        .expect("a read-only session must reject a mutation");
        assert_eq!(error.code(), Code::ReadOnly);
        assert_eq!(author(&reopened, f.scene).await, actual);
        assert_eq!(reopened.history_state(), history);
    });
}

#[test]
fn invalid_entities_parents_prefabs_axes_values_and_targets_leave_scene_unchanged() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let entity = f.create(None, "Existing").await;
        let missing_entity = f.ids.generate();
        let missing_asset = f.ids.generate();
        let requests = [
            SceneEditRequest::DeleteEntity {
                entity: missing_entity,
            },
            SceneEditRequest::CreateEntity {
                parent: Some(missing_entity),
                name: "Orphan".into(),
            },
            SceneEditRequest::SetTranslationAxis {
                entity: missing_entity,
                axis: 0,
                value: 1.,
            },
            SceneEditRequest::SetTranslationAxis {
                entity,
                axis: 3,
                value: 1.,
            },
            SceneEditRequest::SetTranslationAxis {
                entity,
                axis: 0,
                value: f64::NAN,
            },
            SceneEditRequest::SetTranslationAxis {
                entity,
                axis: 0,
                value: f64::INFINITY,
            },
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: missing_asset,
                name: "Missing".into(),
            },
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: f.scene,
                name: "Wrong kind".into(),
            },
            SceneEditRequest::InstantiatePrefab {
                parent: Some(missing_entity),
                prefab: f.prefab,
                name: "Orphan instance".into(),
            },
        ];
        let before = f.document().await;
        for request in requests {
            f.prepare_at(f.target(), request, OperationContext::default())
                .await
                .err()
                .expect("invalid edit must be rejected");
        }
        let mut wrong_project = f.target();
        wrong_project.project = f.ids.generate();
        let mut wrong_domain = f.target();
        wrong_domain.scene = f.prefab;
        for target in [wrong_project, wrong_domain] {
            let error = f
                .prepare_at(
                    target,
                    SceneEditRequest::CreateEntity {
                        parent: None,
                        name: "Wrong target".into(),
                    },
                    OperationContext::default(),
                )
                .await
                .err()
                .expect("wrong target must be rejected");
            assert_eq!(error.code(), Code::InvalidTarget);
        }
        assert_eq!(f.document().await, before);
    });
}

#[test]
fn permission_cancellation_budget_and_stale_preparation_preserve_author_state() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let context = OperationContext::default();
        context.cancellation.cancel();
        let request = SceneEditRequest::CreateEntity {
            parent: None,
            name: "Never published".into(),
        };
        let error = f
            .prepare_at(f.target(), request.clone(), context)
            .await
            .err()
            .unwrap();
        assert_eq!(error.code(), Code::Cancelled);
        let stale = f.target();
        f.create(None, "New revision").await;
        let error = f
            .prepare_at(stale, request, OperationContext::default())
            .await
            .err()
            .unwrap();
        assert_eq!(error.code(), Code::RevisionConflict);
        let scene_bytes = author(&f.session, f.scene).await.document.bytes.len() as u64;
        let prefab_bytes = author(&f.session, f.prefab).await.document.bytes.len() as u64;
        let error = f
            .prepare_at(
                f.target(),
                SceneEditRequest::InstantiatePrefab {
                    parent: None,
                    prefab: f.prefab,
                    name: "Over budget".into(),
                },
                OperationContext::default().with_budget(scene_bytes + prefab_bytes - 1),
            )
            .await
            .err()
            .expect("the two author documents share one byte budget");
        assert_eq!(error.code(), Code::BudgetExceeded);

        let before = author(&f.session, f.scene).await;
        let history = f.session.history_state();
        let port = DeniedAuthor {
            session: &f.session,
            asset: f.prefab,
            reads: Cell::new(0),
        };
        let error = prepare_scene_edit(
            &port,
            f.target(),
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: f.prefab,
                name: "Denied prefab".into(),
            },
            "Denied prefab author read",
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .err()
        .expect("Prefab instantiation must authorize its definition");
        assert_eq!(error.code(), Code::PermissionDenied);
        assert_eq!(
            error.provider_message(),
            "test principal cannot view this Prefab"
        );
        assert_eq!(
            port.reads.get(),
            2,
            "read Scene then the exact requested Prefab"
        );
        assert_eq!(author(&f.session, f.scene).await, before);
        assert_eq!(f.session.history_state(), history);
    });
}

/// Preserve the actual desktop queries while making one author permission fail at the port.
struct DeniedAuthor<'a> {
    session: &'a DesktopProjectSession,
    asset: AssetId,
    reads: Cell<usize>,
}

impl ProjectSessionQueryPort for DeniedAuthor<'_> {
    fn manifest(&self) -> &ProjectManifest {
        self.session.manifest()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        Ok(self.session.current_catalog())
    }
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.session.history_state())
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
        ProjectSessionQueryPort::current_explorer_snapshot(self.session)
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.reads.set(self.reads.get() + 1);
            if request.asset == self.asset {
                return Err(ProjectSessionPortError::new(
                    Code::PermissionDenied,
                    "read author document",
                    "test principal cannot view this Prefab",
                ));
            }
            self.session.read_author_document(request, context).await
        })
    }
}

impl ProjectSessionAdapterPort for DeniedAuthor<'_> {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        ProjectSessionAdapterPort::register_domain_adapter(self.session, adapter)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        ProjectSessionAdapterPort::registered_domain_adapter_count(self.session)
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        ProjectSessionAdapterPort::registered_domain_names(self.session)
    }
}

impl ProjectSessionCommandPort for DeniedAuthor<'_> {
    fn prepare_command(
        &self,
        _command: ProjectCommand,
        _label: String,
        _expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        panic!("denied author input must prevent command preparation")
    }
    fn execute_command<'a>(
        &'a self,
        _command: ProjectCommand,
        _label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("edit preparation must never execute a command")
    }
}

impl ProjectSessionExternalPort for DeniedAuthor<'_> {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        ProjectSessionExternalPort::reload_external_changes(self.session)
    }
}

#[test]
fn a_prepared_axis_edit_cannot_overwrite_a_later_author_revision() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let entity = f.create(None, "Concurrent edits").await;
        let prepared = f
            .prepare(SceneEditRequest::SetTranslationAxis {
                entity,
                axis: 0,
                value: 99.,
            })
            .await
            .unwrap();
        f.apply(SceneEditRequest::SetTranslationAxis {
            entity,
            axis: 1,
            value: 7.,
        })
        .await;
        let before = author(&f.session, f.scene).await;
        let history = f.session.history_state();
        let result = f.session.apply_prepared(prepared).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Conflict);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == ProjectErrorCode::RevisionConflict)
        );
        assert_eq!(author(&f.session, f.scene).await, before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(
            f.document().await.transform(entity).unwrap().translation,
            [0., 7., 0.]
        );
    });
}

#[test]
fn a_prepared_save_cannot_silently_save_edits_made_after_review() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let entity = f.create(None, "Save boundary").await;
        f.apply(SceneEditRequest::Save {
            message: "Baseline".into(),
        })
        .await;
        let baseline = author(&f.session, f.scene).await.saved_revision;
        f.apply(SceneEditRequest::SetTranslationAxis {
            entity,
            axis: 0,
            value: 1.,
        })
        .await;
        let prepared = f
            .prepare(SceneEditRequest::Save {
                message: "Reviewed x = 1".into(),
            })
            .await
            .unwrap();
        f.apply(SceneEditRequest::SetTranslationAxis {
            entity,
            axis: 0,
            value: 2.,
        })
        .await;
        let before = author(&f.session, f.scene).await;
        let history = f.session.history_state();
        let result = f.session.apply_prepared(prepared).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Conflict);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == ProjectErrorCode::RevisionConflict)
        );
        let after = author(&f.session, f.scene).await;
        assert_eq!(after, before);
        assert!(after.document.dirty);
        assert_eq!(after.saved_revision, baseline);
        assert_eq!(f.session.history_state(), history);
        f.apply(SceneEditRequest::Save {
            message: "Reviewed x = 2".into(),
        })
        .await;
        let saved = author(&f.session, f.scene).await;
        assert!(!saved.document.dirty);
        assert_ne!(saved.saved_revision, baseline);
    });
}

fn added_entity_mut(result: &mut ProjectCommandResult) -> &mut cell_semantics::SemanticNode {
    result
        .diff
        .changes
        .iter_mut()
        .find_map(|change| match change {
            ProjectChange::Semantic { diff, .. } => {
                diff.changes.iter_mut().find_map(|change| match change {
                    SemanticChange::NodeAdded { node }
                        if node.reference.kind.as_str() == "scene.entity" =>
                    {
                        Some(node.as_mut())
                    }
                    _ => None,
                })
            }
            _ => None,
        })
        .expect("applied creation contains its entity node")
}

#[test]
fn created_entity_requires_applied_status_exact_scene_identity_and_one_unique_entity() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let result = f
            .apply(SceneEditRequest::CreateEntity {
                parent: None,
                name: "First".into(),
            })
            .await;
        let entity = f.document().await.roots[0];
        assert_eq!(created_scene_entity(&result, f.scene), Some(entity));
        assert_eq!(created_scene_entity(&result, f.prefab), None);
        for status in [
            ProjectCommandStatus::Validated,
            ProjectCommandStatus::Rejected,
            ProjectCommandStatus::Conflict,
            ProjectCommandStatus::Unsupported,
        ] {
            let mut altered = result.clone();
            altered.status = status;
            assert_eq!(created_scene_entity(&altered, f.scene), None);
        }
        let references = [
            entity_ref(f.prefab, entity),
            SemanticRef::document_path(
                "prefab.entity".parse().unwrap(),
                f.scene.into_raw(),
                SemanticPath::new(format!("scene/entity/{entity}")).unwrap(),
            ),
            SemanticRef::document_path(
                "scene.entity".parse().unwrap(),
                f.scene.into_raw(),
                SemanticPath::new(format!("scene/entity/{entity}/extra")).unwrap(),
            ),
            SemanticRef {
                kind: "scene.entity".parse().unwrap(),
                identity: SemanticIdentity::Persistent {
                    id: entity.into_raw(),
                },
            },
        ];
        for reference in references {
            let mut altered = result.clone();
            added_entity_mut(&mut altered).reference = reference;
            assert_eq!(created_scene_entity(&altered, f.scene), None);
        }
        let mut wrong_asset = result.clone();
        for change in &mut wrong_asset.diff.changes {
            if let ProjectChange::Semantic { asset, .. } = change {
                *asset = f.prefab;
            }
        }
        assert_eq!(created_scene_entity(&wrong_asset, f.scene), None);
        let second = f
            .apply(SceneEditRequest::CreateEntity {
                parent: None,
                name: "Second".into(),
            })
            .await;
        let mut ambiguous = result;
        ambiguous.diff.changes.extend(second.diff.changes);
        assert_eq!(
            created_scene_entity(&ambiguous, f.scene),
            None,
            "multiple distinct creations cannot choose a selection implicitly"
        );
    });
}

#[test]
fn complete_trs_is_atomic_isolates_prefab_instances_and_survives_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let mut instances = Vec::new();
        for name in ["First", "Second"] {
            let result = f
                .apply(SceneEditRequest::InstantiatePrefab {
                    parent: None,
                    prefab: f.prefab,
                    name: name.into(),
                })
                .await;
            instances.push(created_scene_entity(&result, f.scene).unwrap());
        }
        let prefab_before = author(&f.session, f.prefab).await;
        let before = f.document().await;
        let expected = SceneTransform {
            translation: [1e12 + 0.125, -2.75, 3.5],
            rotation: [0.2, 0.4, 0.4, 0.8],
            scale: [-2., 0.5, -3.],
        };
        let history = f.session.history_state();
        f.apply(SceneEditRequest::SetTransform {
            entity: instances[0],
            transform: expected,
        })
        .await;
        let after = f.document().await;
        assert_eq!(*after.transform(instances[0]).unwrap(), expected);
        assert_eq!(
            after.transform(instances[1]),
            before.transform(instances[1])
        );
        assert_eq!(
            author(&f.session, f.prefab).await.document,
            prefab_before.document
        );
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        assert!(
            f.prepare(SceneEditRequest::SetTransform {
                entity: instances[0],
                transform: expected
            })
            .await
            .is_none()
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, before);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, after);
        let stale = f
            .prepare(SceneEditRequest::SetTransform {
                entity: instances[0],
                transform: SceneTransform::default(),
            })
            .await
            .unwrap();
        f.apply(SceneEditRequest::SetTranslation {
            entity: instances[1],
            translation: [8., 9., 10.],
        })
        .await;
        let latest = f.document().await;
        assert_eq!(
            f.session.apply_prepared(stale).await.unwrap().status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(f.document().await, latest);
        f.apply(SceneEditRequest::Save {
            message: "Save complete TRS".into(),
        })
        .await;
        let saved = author(&f.session, f.scene).await;
        let root = f.session.root().to_owned();
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        register_adapters(&reopened);
        assert_eq!(
            author(&reopened, f.scene).await.document.bytes,
            saved.document.bytes
        );
        let error = prepare_scene_edit(
            &reopened,
            SceneEditTarget {
                project: reopened.manifest().project_id,
                scene: f.scene,
                expected_project_revision: reopened.revision(),
            },
            SceneEditRequest::SetTransform {
                entity: instances[0],
                transform: SceneTransform::default(),
            },
            "ReadOnly TRS",
            &mut f.ids,
            OperationContext::default(),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.code(), Code::ReadOnly);
    });
}

#[test]
fn complete_trs_rejects_invalid_scale_rotation_and_missing_identity_without_mutation() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let entity = f.create(None, "TRS validation").await;
        for invalid in [
            SceneTransform {
                scale: [0., 1., 1.],
                ..Default::default()
            },
            SceneTransform {
                scale: [1., -0., 1.],
                ..Default::default()
            },
            SceneTransform {
                rotation: [0.; 4],
                ..Default::default()
            },
            SceneTransform {
                rotation: [0., 0., 0., 2.],
                ..Default::default()
            },
            SceneTransform {
                translation: [f64::NAN, 0., 0.],
                ..Default::default()
            },
        ] {
            let error = f
                .prepare_at(
                    f.target(),
                    SceneEditRequest::SetTransform {
                        entity,
                        transform: invalid,
                    },
                    OperationContext::default(),
                )
                .await
                .err()
                .unwrap();
            assert_eq!(error.code(), Code::InvalidRequest);
        }
        let missing = f.ids.generate();
        assert!(
            f.prepare_at(
                f.target(),
                SceneEditRequest::SetTransform {
                    entity: missing,
                    transform: SceneTransform::default()
                },
                OperationContext::default()
            )
            .await
            .is_err()
        );
    });
}
