#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use std::{path::PathBuf, sync::Arc};

use blueprint_definition::{BehaviorAttachment, BehaviorSlot, BehaviorSource, BlueprintDefinition};
use blueprint_editor::{GraphData, GraphDefinition, GraphTarget, NodeData, NodeId, NodeTemplate};
use cell_3d::document::{SceneDocument, SceneEntityId};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectEditCursor, ProjectResourceSession, ProjectResourceState, ProjectSessionCommandPort,
    ProjectSessionEditResult, ProjectSessionEditStatus, ProjectSessionErrorCode,
    ProjectSessionQueryPort, ProjectWorkingCopy,
};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, ProjectManifest, ProjectWorkspace,
    ResourceRepository,
};
use scene_editor::{
    SceneEditRequest, SceneEditTarget, SceneProjectAdapter, created_scene_entities_from_changes,
    prepare_scene_session_edit,
};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    session: DesktopProjectSession,
    asset: AssetId,
    ids: SequenceIdGenerator,
    node: NodeId,
    graph: GraphTarget,
    frozen_entity: SceneEntityId,
}

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Structural.cell");
        let project = SequenceIdGenerator::default().generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Structural")).unwrap();
        let resources = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(resources, SequenceIdGenerator::default(), "Structural")
                .await
                .unwrap();
        let mut catalog = repository.catalog().clone();
        drop(repository);
        let mut ids = SequenceIdGenerator::new(89_000_000);
        let asset: AssetId = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        let graph_id = ids.generate();
        let node = NodeData::new(ids.generate(), NodeTemplate::Float);
        let node_id = node.id;
        let mut data = GraphData::default();
        data.push_node(node, [31., 47.]);
        definition.graphs.push(GraphDefinition {
            id: graph_id,
            name: "Inline".into(),
            locals: vec![],
            data,
        });
        definition.main_event_graph = Some(graph_id);
        let graph = GraphTarget::Definition {
            definition: definition.id,
            graph: graph_id,
        };
        let mut scene = SceneDocument::new("Preserve this host");
        let frozen_entity = scene
            .create_entity(&mut ids, None, "Existing inactive entity")
            .unwrap();
        scene.entities.get_mut(&frozen_entity).unwrap().active = false;
        scene.attachment = Some(BehaviorAttachment {
            slot_id: ids.generate(),
            source: BehaviorSource::Inline {
                definition: Box::new(definition),
            },
            slot: BehaviorSlot::default(),
        });
        let bytes = SceneProjectAdapter::new().encode(&scene).unwrap();
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Scene,
                path: AssetPath::new("Main.scene").unwrap(),
                display_name: "Main".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: "cell.scene".into(),
                revision: 0,
                dirty: false,
                bytes: bytes.into(),
            },
        );
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        drop(
            ProjectResourceSession::create_with_system_ids(
                storage,
                state,
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap(),
        );
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        Self {
            _temp: temp,
            root,
            session,
            asset,
            ids,
            node: node_id,
            graph,
            frozen_entity,
        }
    }

    fn cursor(&self) -> ProjectEditCursor {
        self.session.author_cursor().unwrap().unwrap()
    }

    fn target(&self) -> SceneEditTarget {
        SceneEditTarget {
            project: self.session.manifest().project_id,
            scene: self.asset,
            expected_project_revision: self.session.revision(),
        }
    }

    async fn document(&self) -> SceneDocument {
        let input = self
            .session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: self.session.manifest().project_id,
                    asset: self.asset,
                    expected_project_revision: self.session.revision(),
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        SceneProjectAdapter::new()
            .decode(&input.document.bytes)
            .unwrap()
    }

    async fn plan_at(
        &mut self,
        request: SceneEditRequest,
        cursor: ProjectEditCursor,
    ) -> Result<Option<ProjectCommand>, cell_project::ProjectSessionPortError> {
        let before = (
            self.cursor(),
            self.session.revision(),
            self.session.history_state(),
            self.document().await,
        );
        let result = prepare_scene_session_edit(
            &self.session,
            self.target(),
            request,
            "Structure",
            &mut self.ids,
            OperationContext::default(),
            cursor,
        )
        .await;
        assert_eq!(
            (
                self.cursor(),
                self.session.revision(),
                self.session.history_state(),
                self.document().await
            ),
            before,
            "planner, including conflict, must not modify accepted author state"
        );
        result
    }

    async fn accept(&mut self, command: ProjectCommand) -> ProjectSessionEditResult {
        let cursor = self.cursor();
        let receipt = self
            .session
            .accept_session_edit(
                self.ids.generate(),
                command,
                "Mixed author edit".into(),
                self.session.revision(),
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(
            receipt.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            receipt.diagnostics
        );
        assert_eq!(receipt.from, cursor);
        assert_eq!(receipt.to.seq, cursor.seq + 1);
        receipt
    }

    async fn structural(&mut self, request: SceneEditRequest) -> ProjectSessionEditResult {
        let cursor = self.cursor();
        let command = self
            .plan_at(request, cursor)
            .await
            .unwrap()
            .expect("structure mutation");
        self.accept(command).await
    }

    async fn blueprint_edit(&mut self, value: f64) {
        let revision = self.session.working_copy(self.asset).unwrap().revision;
        let command = ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate(),
                target: blueprint_editor::node_semantic_ref(
                    self.asset.into_raw(),
                    self.graph,
                    self.node,
                ),
                operation: "blueprint.property_set".parse().unwrap(),
                arguments: [
                    (
                        "blueprint.property_name".parse().unwrap(),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (
                        "blueprint.property_value".parse().unwrap(),
                        SemanticValue::Number(value),
                    ),
                ]
                .into(),
                expected_revision: Some(revision),
                dry_run: false,
            },
        };
        self.accept(command).await;
    }
}

#[test]
fn pending_inline_blueprint_survives_scene_create_delete_undo_redo_save_and_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let original = f.document().await;
        let published = f.session.revision();
        let head = std::fs::read(f.root.join(".cell/HEAD.json")).unwrap();
        let settings = f.session.manifest().clone();
        f.blueprint_edit(23.).await;
        let pending = f.document().await;
        assert_ne!(pending.attachment, original.attachment);
        let created = f
            .structural(SceneEditRequest::CreateEntity {
                parent: None,
                name: "New root".into(),
            })
            .await;
        let root = created_scene_entities_from_changes(&created.changes, f.asset);
        assert_eq!(root.len(), 1);
        let root = root[0];
        let with_root = f.document().await;
        let mut expected = with_root.clone();
        assert!(expected.delete_entity(root));
        assert_eq!(
            expected, pending,
            "creation must preserve every prior host field and pending graph"
        );
        let child = f
            .structural(SceneEditRequest::CreateEntity {
                parent: Some(root),
                name: "Child".into(),
            })
            .await;
        let child_ids = created_scene_entities_from_changes(&child.changes, f.asset);
        assert_eq!(child_ids.len(), 1);
        let hierarchy = f.document().await;
        assert_eq!(hierarchy.entities[&root].children, child_ids);
        assert_eq!(hierarchy.attachment, pending.attachment);
        f.structural(SceneEditRequest::DeleteEntity { entity: root })
            .await;
        assert_eq!(f.document().await, pending);
        assert_eq!(f.session.revision(), published);
        assert_eq!(
            std::fs::read(f.root.join(".cell/HEAD.json")).unwrap(),
            head,
            "accepted edits cannot publish"
        );
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(
            f.document().await,
            hierarchy,
            "Undo restores exact subtree and IDs"
        );
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.document().await, with_root);
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.document().await, pending);
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.document().await, original);
        for _ in 0..4 {
            f.accept(ProjectCommand::Redo).await;
        }
        assert_eq!(f.document().await, pending);
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.document().await, hierarchy);
        assert!(!hierarchy.entities[&f.frozen_entity].active);
        assert_eq!(f.session.manifest(), &settings);
        let cursor = f.cursor();
        let saved = f
            .session
            .save_all_session_edits(
                f.ids.generate(),
                "Save mixed edits".into(),
                published,
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(
            saved.command.status,
            cell_project::ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_eq!(saved.saved_through, cursor);
        let root_path = f.root.clone();
        let asset = f.asset;
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root_path, ProjectAccessMode::Writable)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        let input = reopened
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: reopened.manifest().project_id,
                    asset,
                    expected_project_revision: reopened.revision(),
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            SceneProjectAdapter::new()
                .decode(&input.document.bytes)
                .unwrap(),
            hierarchy
        );
        assert!(!input.document.dirty);
        assert_eq!(reopened.manifest(), &settings);
    });
}

#[test]
fn stale_scene_planner_and_delayed_accept_reject_exact_cursor_without_history_or_pending_loss() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.blueprint_edit(11.).await;
        let stale_cursor = f.cursor();
        let planned = f
            .plan_at(
                SceneEditRequest::CreateEntity {
                    parent: None,
                    name: "Stale".into(),
                },
                stale_cursor,
            )
            .await
            .unwrap()
            .unwrap();
        f.blueprint_edit(12.).await;
        let before = (f.cursor(), f.session.history_state(), f.document().await);
        let head = std::fs::read(f.root.join(".cell/HEAD.json")).unwrap();
        let error = f
            .plan_at(
                SceneEditRequest::CreateEntity {
                    parent: None,
                    name: "Rejected".into(),
                },
                stale_cursor,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::RevisionConflict);
        let result = f
            .session
            .accept_session_edit(
                f.ids.generate(),
                planned,
                "Delayed stale command".into(),
                f.session.revision(),
                stale_cursor,
            )
            .await
            .unwrap();
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::Conflict,
            "{:?}",
            result.diagnostics
        );
        assert!(result.changes.is_empty());
        assert_eq!(
            (f.cursor(), f.session.history_state(), f.document().await),
            before
        );
        assert_eq!(std::fs::read(f.root.join(".cell/HEAD.json")).unwrap(), head);
        let current = f
            .structural(SceneEditRequest::CreateEntity {
                parent: None,
                name: "Accepted".into(),
            })
            .await;
        assert_eq!(
            created_scene_entities_from_changes(&current.changes, f.asset).len(),
            1
        );
        assert_eq!(f.document().await.attachment, before.2.attachment);
    });
}

#[test]
fn section_command_is_one_author_edit_with_complete_diff_undo_copy_save_and_reopen() {
    pollster::block_on(async {
        use cell_3d::document::{SceneSectionPlane, SectionKeepSide};
        let mut f = Fixture::new().await;
        let original = f.document().await;
        let entity = f.frozen_entity;
        let plane = SceneSectionPlane {
            enabled: true,
            normal: [1., 0., 0.],
            offset: 2.5,
            keep_side: SectionKeepSide::Negative,
        };
        let published = f.session.revision();
        let cursor = f.cursor();
        let command = f
            .plan_at(
                SceneEditRequest::SetSectionPlane {
                    entity,
                    plane: Some(plane),
                },
                cursor,
            )
            .await
            .unwrap()
            .unwrap();
        // A prepared candidate can be discarded without touching author state or history.
        assert_eq!(f.document().await, original);
        let changed = f.accept(command).await;
        assert!(changed.changes.iter().any(|change| matches!(change,
            cell_project::ProjectChange::Semantic { diff, .. } if diff.changes.iter().any(|change| matches!(change,
                cell_semantics::SemanticChange::PropertyChanged { property, before: Some(SemanticValue::Null), after: Some(SemanticValue::Text(json)), .. }
                if property.as_str() == "scene.section_plane" && serde_json::from_str::<SceneSectionPlane>(json).unwrap() == plane
            ))
        )), "complete section parameters must be present in the semantic diff");
        let expected = f.document().await;
        assert_eq!(expected.entities[&entity].section_plane, Some(plane));
        assert_eq!(f.session.revision(), published);
        let cursor = f.cursor();
        assert!(
            f.plan_at(
                SceneEditRequest::SetSectionPlane {
                    entity,
                    plane: Some(plane)
                },
                cursor
            )
            .await
            .unwrap()
            .is_none()
        );
        assert!(
            f.plan_at(
                SceneEditRequest::SetSectionPlane {
                    entity,
                    plane: Some(SceneSectionPlane {
                        normal: [0.; 3],
                        ..plane
                    })
                },
                cursor
            )
            .await
            .is_err()
        );
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.document().await, original);
        f.accept(ProjectCommand::Redo).await;
        assert_eq!(f.document().await, expected);
        let copied = f.structural(SceneEditRequest::CloneEntity { entity }).await;
        let clones = created_scene_entities_from_changes(&copied.changes, f.asset);
        assert_eq!(clones.len(), 1);
        assert_eq!(
            f.document().await.entities[&clones[0]].section_plane,
            Some(plane)
        );
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(f.document().await, expected);
        let cursor = f.cursor();
        let saved = f
            .session
            .save_all_session_edits(f.ids.generate(), "Save section".into(), published, cursor)
            .await
            .unwrap();
        assert_eq!(
            saved.command.status,
            cell_project::ProjectCommandStatus::Applied
        );
        let root = f.root.clone();
        let asset = f.asset;
        drop(f.session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
            .unwrap();
        let input = reopened
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: reopened.manifest().project_id,
                    asset,
                    expected_project_revision: reopened.revision(),
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            SceneProjectAdapter::new()
                .decode(&input.document.bytes)
                .unwrap(),
            expected
        );
    });
}
