#[path = "support/current.rs"]
mod current;
use current::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use blueprint_editor::{BlueprintProjectAdapter, NodeTemplate};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectDomainAdapter, ProjectEntryRef, ProjectResourceSession,
    ProjectResourceState,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticRequestId,
    SemanticValue,
};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use db::{AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};

struct Fixture {
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: db::AssetId,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

impl Fixture {
    async fn new() -> Self {
        Self::configured(false).await
    }
    async fn configured(empty: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(1_000);
        let project = ids.generate::<ProjectId>();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Blueprint Domain");
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Blueprint,
                path: AssetPath::new("Blueprints/Main.bp").unwrap(),
                display_name: "Main".into(),
                tags: BTreeSet::new(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        if empty {
            catalog.assets.clear();
        }
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.checkpoint",
            "project.resource.create",
            "project.resource.duplicate",
            "project.resource.delete",
            "project.resource.restore",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.rename",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate::<PolicyId>(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        if !empty {
            state.working_copies.insert(
                asset,
                cell_project::ProjectWorkingCopy {
                    domain: "cell.blueprint".into(),
                    revision: 0,
                    dirty: true,
                    bytes: Arc::new(
                        BlueprintProjectAdapter::new()
                            .encode(&blueprint_editor::BlueprintEditor::new())
                            .unwrap(),
                    )
                    .into(),
                },
            );
        }
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(10_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        Self {
            principal,
            ids: SequenceIdGenerator::new(20_000),
            asset,
            session,
        }
    }

    fn project_request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate::<ProjectCommandId>(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "测试项目命令".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    async fn execute(&mut self, command: ProjectCommand) {
        let request = self.project_request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
    }

    fn semantic_request(
        &mut self,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
        revision: u64,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate::<SemanticRequestId>(),
                target,
                operation: name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }
}

#[test]
fn blueprint_and_explorer_edits_share_history_compile_and_reopen() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let graph = reference(
            fixture.asset,
            "blueprint.graph",
            &fixture_graph().graph_path(),
        );
        let create_begin = fixture.semantic_request(
            graph.clone(),
            "blueprint.node_create",
            BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.event.begin_play".into()),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(10.0)),
                (name("blueprint.position_y"), SemanticValue::Number(20.0)),
            ]),
            0,
        );
        fixture.execute(create_begin).await;
        let create_print = fixture.semantic_request(
            graph,
            "blueprint.node_create",
            BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.output.print_string".into()),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(300.0)),
                (name("blueprint.position_y"), SemanticValue::Number(20.0)),
            ]),
            1,
        );
        fixture.execute(create_print).await;
        let authored = BlueprintProjectAdapter::new()
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        let begin = authored
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
            .unwrap();
        let print = authored
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::PrintString)
            .unwrap();
        let print_id = print.id;
        let begin_pin = format!(
            "{}/nodes/{}/pin/{}",
            fixture_graph().graph_path(),
            begin.id,
            begin.pin_id(0).unwrap()
        );
        let print_pin = format!(
            "{}/nodes/{}/pin/{}",
            fixture_graph().graph_path(),
            print.id,
            print.pin_id(0).unwrap()
        );
        let connect = fixture.semantic_request(
            reference(fixture.asset, "blueprint.pin", &begin_pin),
            "blueprint.pin_connect",
            BTreeMap::from([(
                name("blueprint.target_pin"),
                SemanticValue::Reference(Box::new(reference(
                    fixture.asset,
                    "blueprint.pin",
                    &print_pin,
                ))),
            )]),
            2,
        );
        fixture.execute(connect).await;

        fixture
            .execute(ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: fixture.asset },
                name: "Gameplay.bp".into(),
            })
            .await;
        let move_node = fixture.semantic_request(
            reference(
                fixture.asset,
                "blueprint.node",
                &format!("{}/nodes/{print_id}", fixture_graph().graph_path()),
            ),
            "blueprint.node_move",
            BTreeMap::from([
                (name("blueprint.position_x"), SemanticValue::Number(420.0)),
                (name("blueprint.position_y"), SemanticValue::Number(80.0)),
            ]),
            3,
        );
        fixture.execute(move_node).await;

        let adapter = BlueprintProjectAdapter::new();
        let moved = adapter
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert_eq!(moved.node(print_id).unwrap().position.x, 420.0);
        assert!(moved.compile_runtime_graph().is_ok());

        fixture.execute(ProjectCommand::Undo).await;
        let before_move = adapter
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert_eq!(before_move.node(print_id).unwrap().position.x, 300.0);
        fixture.execute(ProjectCommand::Undo).await;
        assert_eq!(
            fixture.session.state().catalog.assets[&fixture.asset]
                .path
                .as_str(),
            "Blueprints/Main.bp"
        );
        fixture.execute(ProjectCommand::Redo).await;
        fixture.execute(ProjectCommand::Redo).await;
        assert_eq!(
            fixture.session.state().catalog.assets[&fixture.asset]
                .path
                .as_str(),
            "Blueprints/Gameplay.bp"
        );

        fixture
            .execute(ProjectCommand::CommitWorkingCopy {
                asset: fixture.asset,
                message: "Save graph".into(),
            })
            .await;
        assert!(!fixture.session.state().working_copies[&fixture.asset].dirty);
        let saved_bytes = &fixture.session.state().working_copies[&fixture.asset].bytes;
        let source_path: VirtualPath = "project://Content/Blueprints/Gameplay.bp".parse().unwrap();
        assert_eq!(
            fixture
                .session
                .storage()
                .read(&source_path, &OperationContext::default())
                .unwrap()
                .as_slice(),
            saved_bytes.as_slice()
        );
        let revision = fixture.session.state().catalog.assets[&fixture.asset]
            .current_revision
            .unwrap();
        let blob = fixture.session.state().catalog.revisions[&revision].blobs[0].blob;
        let hash = blob.hex();
        let object_path: VirtualPath = format!("project://.cell/objects/{}/{}", &hash[..2], hash)
            .parse()
            .unwrap();
        assert_eq!(
            fixture
                .session
                .storage()
                .read(&object_path, &OperationContext::default())
                .unwrap()
                .as_slice(),
            saved_bytes.as_slice()
        );
        let storage = fixture.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(30_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        let document = adapter
            .decode(&reopened.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert!(document.compile_runtime_graph().is_ok());
        assert_eq!(document.node(print_id).unwrap().position.x, 420.0);
        assert!(!reopened.history_state().can_undo);
    });
}

#[test]
fn stale_semantic_revision_and_delete_are_reversible() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let graph = reference(
            fixture.asset,
            "blueprint.graph",
            &fixture_graph().graph_path(),
        );
        let create = fixture.semantic_request(
            graph,
            "blueprint.node_create",
            BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.data.float".into()),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(1.0)),
                (name("blueprint.position_y"), SemanticValue::Number(2.0)),
            ]),
            0,
        );
        fixture.execute(create).await;
        let node_id = BlueprintProjectAdapter::new()
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap()
            .nodes[0]
            .id;
        let stale = fixture.semantic_request(
            reference(
                fixture.asset,
                "blueprint.node",
                &format!("{}/nodes/{node_id}", fixture_graph().graph_path()),
            ),
            "blueprint.node_move",
            BTreeMap::from([
                (name("blueprint.position_x"), SemanticValue::Number(8.0)),
                (name("blueprint.position_y"), SemanticValue::Number(9.0)),
            ]),
            0,
        );
        let request = fixture.project_request(stale);
        let result = fixture.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Conflict);

        let delete = fixture.semantic_request(
            reference(
                fixture.asset,
                "blueprint.node",
                &format!("{}/nodes/{node_id}", fixture_graph().graph_path()),
            ),
            "blueprint.node_delete",
            BTreeMap::new(),
            1,
        );
        fixture.execute(delete).await;
        let adapter = BlueprintProjectAdapter::new();
        assert!(
            adapter
                .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
                .unwrap()
                .nodes
                .is_empty()
        );
        fixture.execute(ProjectCommand::Undo).await;
        assert_eq!(
            adapter
                .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
                .unwrap()
                .nodes[0]
                .template,
            NodeTemplate::Float
        );
    });
}

fn reference(asset: db::AssetId, kind: &str, path: &str) -> SemanticRef {
    SemanticRef::document_path(
        name(kind),
        asset.into_raw(),
        SemanticPath::new(path).unwrap(),
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}

#[test]
fn blueprint_fragment_cut_paste_is_one_history_step_and_survives_save_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = BlueprintProjectAdapter::new();
        let source = blueprint_editor::BlueprintEditor::default();
        let initial = blueprint_editor::copy_blueprint_fragment(
            &source,
            &source.nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
        )
        .unwrap();
        let arguments = |payload: String| {
            BTreeMap::from([
                (name("blueprint.payload"), SemanticValue::Text(payload)),
                (name("blueprint.offset_x"), SemanticValue::Number(32.)),
                (name("blueprint.offset_y"), SemanticValue::Number(32.)),
            ])
        };
        let graph_ref = reference(f.asset, "blueprint.graph", &fixture_graph().graph_path());
        let create = f.semantic_request(
            graph_ref.clone(),
            "blueprint.fragment_paste",
            arguments(initial),
            0,
        );
        f.execute(create).await;
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let revision = f.session.revision();
        let history_len = f.session.history_state().undo_len;
        let graph = adapter.decode(&before).unwrap();
        let selected = graph.nodes.iter().map(|node| node.id).collect::<Vec<_>>();
        let clipboard = blueprint_editor::copy_blueprint_fragment(&graph, &selected).unwrap();
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state().undo_len, history_len);
        let delete = f.semantic_request(
            graph_ref.clone(),
            "blueprint.nodes_delete",
            BTreeMap::from([(
                name("blueprint.nodes"),
                SemanticValue::List(
                    selected
                        .iter()
                        .map(|id| {
                            SemanticValue::Reference(Box::new(reference(
                                f.asset,
                                "blueprint.node",
                                &format!("{}/nodes/{id}", fixture_graph().graph_path()),
                            )))
                        })
                        .collect(),
                ),
            )]),
            1,
        );
        f.execute(delete).await;
        assert_eq!(f.session.history_state().undo_len, history_len + 1);
        assert!(
            adapter
                .decode(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .nodes
                .is_empty()
        );
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
        f.execute(ProjectCommand::Redo).await;
        let empty = f.session.state().working_copies[&f.asset].bytes.clone();
        let author_revision = f.session.state().working_copies[&f.asset].revision;
        let paste = f.semantic_request(
            graph_ref,
            "blueprint.fragment_paste",
            arguments(clipboard),
            author_revision,
        );
        f.execute(paste).await;
        assert_eq!(f.session.history_state().undo_len, history_len + 2);
        let after = f.session.state().working_copies[&f.asset].bytes.clone();
        let pasted = adapter.decode(&after).unwrap();
        assert_eq!(pasted.nodes.len(), graph.nodes.len());
        assert_eq!(pasted.connections.len(), graph.connections.len());
        assert!(pasted.nodes.iter().all(|node| !selected.contains(&node.id)));
        assert!(pasted.compile_runtime_graph().is_ok());
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, empty);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "Save pasted graph".into(),
        })
        .await;
        let source_path: VirtualPath = "project://Content/Blueprints/Main.bp".parse().unwrap();
        assert_eq!(
            f.session
                .storage()
                .read(&source_path, &OperationContext::default())
                .unwrap()
                .as_slice(),
            after.as_slice()
        );
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(30000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        assert_eq!(reopened.state().working_copies[&f.asset].bytes, after);
        let reopened_graph = adapter
            .decode(&reopened.state().working_copies[&f.asset].bytes)
            .unwrap();
        assert_eq!(
            adapter.encode(&reopened_graph).unwrap().as_slice(),
            after.as_slice()
        );
        assert!(!reopened.history_state().can_undo);
    });
}

#[test]
fn blueprint_fragment_failed_batch_preserves_project_revision_history_and_author_bytes() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let graph_ref = reference(f.asset, "blueprint.graph", &fixture_graph().graph_path());
        let source = blueprint_editor::BlueprintEditor::default();
        let payload = blueprint_editor::copy_blueprint_fragment(
            &source,
            &source.nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
        )
        .unwrap();
        let paste = f.semantic_request(
            graph_ref.clone(),
            "blueprint.fragment_paste",
            BTreeMap::from([
                (name("blueprint.payload"), SemanticValue::Text(payload)),
                (name("blueprint.offset_x"), SemanticValue::Number(0.)),
                (name("blueprint.offset_y"), SemanticValue::Number(0.)),
            ]),
            0,
        );
        f.execute(paste).await;
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let project_revision = f.session.revision();
        let history_len = f.session.history_state().undo_len;
        let graph = BlueprintProjectAdapter::new().decode(&before).unwrap();
        let asset = f.asset;
        let wrong_asset = f.ids.generate();
        let delete = f.semantic_request(
            graph_ref,
            "blueprint.nodes_delete",
            BTreeMap::from([(
                name("blueprint.nodes"),
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(reference(
                        asset,
                        "blueprint.node",
                        &format!(
                            "{}/nodes/{}",
                            fixture_graph().graph_path(),
                            graph.nodes[0].id
                        ),
                    ))),
                    SemanticValue::Reference(Box::new(reference(
                        wrong_asset,
                        "blueprint.node",
                        &format!(
                            "{}/nodes/{}",
                            fixture_graph().graph_path(),
                            graph.nodes[1].id
                        ),
                    ))),
                ]),
            )]),
            1,
        );
        let request = f.project_request(delete);
        let result = f.session.execute(&request).await;
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(f.session.revision(), project_revision);
        assert_eq!(f.session.history_state().undo_len, history_len);
        assert_eq!(f.session.state().working_copies[&asset].bytes, before);
    });
}

#[test]
fn dirty_blueprint_copy_remaps_nodes_and_ports_in_both_images_and_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let command = f.semantic_request(
            reference(f.asset, "blueprint.graph", &fixture_graph().graph_path()),
            "blueprint.node_create",
            BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.data.float".into()),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(0.0)),
                (name("blueprint.position_y"), SemanticValue::Number(0.0)),
            ]),
            0,
        );
        f.execute(command).await;
        for (kind, revision) in [
            ("blueprint.event.begin_play", 1),
            ("blueprint.output.print_string", 2),
        ] {
            let action = f.semantic_request(
                reference(f.asset, "blueprint.graph", &fixture_graph().graph_path()),
                "blueprint.node_create",
                BTreeMap::from([
                    (
                        name("blueprint.node_kind"),
                        SemanticValue::Text(kind.into()),
                    ),
                    (name("blueprint.position_x"), SemanticValue::Number(100.0)),
                    (name("blueprint.position_y"), SemanticValue::Number(100.0)),
                ]),
                revision,
            );
            f.execute(action).await;
        }
        let graph = BlueprintProjectAdapter::new()
            .decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let begin = graph
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
            .unwrap();
        let print = graph
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::PrintString)
            .unwrap();
        let connect = f.semantic_request(
            reference(
                f.asset,
                "blueprint.pin",
                &format!(
                    "{}/nodes/{}/pin/{}",
                    fixture_graph().graph_path(),
                    begin.id,
                    begin.pin_id(0).unwrap()
                ),
            ),
            "blueprint.pin_connect",
            BTreeMap::from([(
                name("blueprint.target_pin"),
                SemanticValue::Reference(Box::new(reference(
                    f.asset,
                    "blueprint.pin",
                    &format!(
                        "{}/nodes/{}/pin/{}",
                        fixture_graph().graph_path(),
                        print.id,
                        print.pin_id(0).unwrap()
                    ),
                ))),
            )]),
            3,
        );
        f.execute(connect).await;
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "baseline".into(),
        })
        .await;
        let adapter = BlueprintProjectAdapter::new();
        let source = adapter
            .decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let source_node = source
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::Float)
            .unwrap();
        let node = source_node.id;
        let action = f.semantic_request(
            reference(
                f.asset,
                "blueprint.node",
                &format!("{}/nodes/{node}", fixture_graph().graph_path()),
            ),
            "blueprint.property_set",
            BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.value".into()),
                ),
                (
                    name("blueprint.property_value"),
                    SemanticValue::Number(42.0),
                ),
            ]),
            4,
        );
        f.execute(action).await;
        f.execute(ProjectCommand::DuplicateAssets {
            assets: vec![f.asset],
            destination: ProjectEntryRef::Folder {
                path: AssetPath::new("Blueprints").unwrap(),
            },
        })
        .await;
        let copy = f
            .session
            .state()
            .catalog
            .assets
            .values()
            .find(|asset| asset.id != f.asset)
            .unwrap()
            .clone();
        let draft = adapter
            .decode(&f.session.state().working_copies[&copy.id].bytes)
            .unwrap();
        let saved = adapter
            .decode(
                &f.session
                    .storage()
                    .read(
                        &VirtualPath::new(
                            cell_storage::StorageScheme::Project,
                            format!("Content/{}", copy.path.as_str()),
                        )
                        .unwrap(),
                        &OperationContext::default(),
                    )
                    .unwrap(),
            )
            .unwrap();
        let draft_node = draft
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::Float)
            .unwrap();
        let saved_node = saved
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::Float)
            .unwrap();
        assert_ne!(draft_node.id, node);
        assert_eq!(draft_node.id, saved_node.id);
        assert_ne!(draft_node.pin_id(0), source_node.pin_id(0));
        assert_eq!(draft_node.pin_id(0), saved_node.pin_id(0));
        assert_eq!(
            draft_node.property,
            blueprint_editor::NodeProperty::Float(42.0)
        );
        assert_eq!(saved_node.property, source_node.property);
        f.execute(ProjectCommand::Undo).await;
        f.execute(ProjectCommand::Redo).await;
        let restored = adapter
            .decode(&f.session.state().working_copies[&copy.id].bytes)
            .unwrap();
        assert_eq!(
            restored
                .nodes
                .iter()
                .find(|node| node.template == blueprint_editor::NodeTemplate::Float)
                .unwrap()
                .id,
            draft_node.id
        );
        assert!(f.session.state().working_copies[&f.asset].dirty);
    });
}

#[test]
fn blueprint_discovery_exposes_only_dispatchable_actions_and_current_preview() {
    use cell_project::ProjectDomainQuery;
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let state_before = f.session.state().clone();
        let query = ProjectDomainQuery::new(f.asset);
        let before = f.session.query_domain(&f.principal, &query).await.unwrap();
        let expected_actions = [
            ("blueprint.node_create", "blueprint.graph"),
            ("blueprint.library_call_create", "blueprint.graph"),
            ("blueprint.library_call_rebind", "blueprint.node"),
            ("blueprint.library_error_mode", "blueprint.node"),
            ("blueprint.nodes_move", "blueprint.graph"),
            ("blueprint.nodes_delete", "blueprint.graph"),
            ("blueprint.nodes_duplicate", "blueprint.graph"),
            ("blueprint.fragment_paste", "blueprint.graph"),
            ("blueprint.organize", "blueprint.graph"),
            ("blueprint.node_move", "blueprint.node"),
            ("blueprint.node_clone", "blueprint.node"),
            ("blueprint.property_set", "blueprint.node"),
            ("blueprint.node_delete", "blueprint.node"),
            ("blueprint.pin_connect", "blueprint.pin"),
            ("blueprint.pin_disconnect", "blueprint.pin"),
            ("behavior.function_extract", "blueprint.graph"),
        ];
        let actual_blueprint: Vec<_> = before
            .schema
            .operations
            .iter()
            .map(|operation| operation.action.operation.as_str())
            .filter(|operation| operation.starts_with("blueprint."))
            .collect();
        let actual_names: BTreeSet<_> = actual_blueprint.iter().copied().collect();
        let expected_names: BTreeSet<_> = expected_actions
            .iter()
            .map(|(operation, _)| *operation)
            .filter(|operation| operation.starts_with("blueprint."))
            .collect();
        assert_eq!(
            actual_blueprint.len(),
            actual_names.len(),
            "duplicate Blueprint discovery operation"
        );
        assert_eq!(
            actual_names, expected_names,
            "only current dispatchable Blueprint operations are discoverable"
        );
        for (operation, kind) in expected_actions {
            let matches: Vec<_> = before
                .schema
                .operations
                .iter()
                .filter(|candidate| candidate.action.operation.as_str() == operation)
                .collect();
            assert_eq!(
                matches.len(),
                1,
                "missing or duplicate dispatchable operation {operation}"
            );
            let descriptor = matches[0];
            assert_eq!(
                descriptor.target_kinds,
                BTreeSet::from([name(kind)]),
                "target contract for {operation}"
            );
            assert_eq!(
                descriptor
                    .action
                    .permission
                    .as_ref()
                    .map(|permission| permission.as_str()),
                Some("project.domain.edit"),
                "edit authorization for {operation}"
            );
            assert!(
                descriptor.action.reversible,
                "history contract for {operation}"
            );
        }
        for (operation, expected_parameters) in [
            (
                "blueprint.library_call_rebind",
                vec![
                    (
                        "blueprint.previous_callable_ref",
                        cell_semantics::SemanticValueKind::Text,
                    ),
                    (
                        "blueprint.previous_package_source",
                        cell_semantics::SemanticValueKind::Text,
                    ),
                    (
                        "blueprint.package_source",
                        cell_semantics::SemanticValueKind::Text,
                    ),
                    (
                        "blueprint.rebind_mode",
                        cell_semantics::SemanticValueKind::Text,
                    ),
                ],
            ),
            (
                "blueprint.organize",
                vec![(
                    "blueprint.organization",
                    cell_semantics::SemanticValueKind::Text,
                )],
            ),
            (
                "behavior.function_extract",
                vec![
                    ("behavior.nodes", cell_semantics::SemanticValueKind::List),
                    ("behavior.name", cell_semantics::SemanticValueKind::Text),
                    ("behavior.task", cell_semantics::SemanticValueKind::Bool),
                    ("behavior.pure", cell_semantics::SemanticValueKind::Bool),
                ],
            ),
        ] {
            let descriptor = &before
                .schema
                .operations
                .iter()
                .find(|candidate| candidate.action.operation.as_str() == operation)
                .unwrap()
                .action;
            assert_eq!(descriptor.risk, cell_semantics::ActionRisk::Reversible);
            let actual: BTreeMap<_, _> = descriptor
                .parameters
                .iter()
                .map(|parameter| {
                    (
                        parameter.name.as_str(),
                        (parameter.schema.kind, parameter.schema.required),
                    )
                })
                .collect();
            let expected: BTreeMap<_, _> = expected_parameters
                .into_iter()
                .map(|(parameter, kind)| (parameter, (Some(kind), true)))
                .collect();
            assert_eq!(
                descriptor.parameters.len(),
                actual.len(),
                "duplicate parameter for {operation}"
            );
            assert_eq!(
                actual, expected,
                "typed required parameters for {operation}"
            );
        }
        // Discovery must expose the formal rebind contract, not an unchecked
        // operation name: no missing old/target baseline and no latest fallback.
        let mut malformed_rebind = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: reference(
                f.asset,
                "blueprint.node",
                &format!(
                    "{}/nodes/{}",
                    fixture_graph().graph_path(),
                    f.ids.generate::<blueprint_editor::NodeId>()
                ),
            ),
            operation: name("blueprint.library_call_rebind"),
            arguments: BTreeMap::from([
                (
                    name("blueprint.previous_callable_ref"),
                    SemanticValue::Text("{}".into()),
                ),
                (
                    name("blueprint.previous_package_source"),
                    SemanticValue::Text("null".into()),
                ),
                (
                    name("blueprint.package_source"),
                    SemanticValue::Text("{}".into()),
                ),
                (
                    name("blueprint.rebind_mode"),
                    SemanticValue::Text("silent_latest".into()),
                ),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        assert!(cell_project::validate_domain_request(&before.schema, &malformed_rebind).is_err());
        malformed_rebind.arguments.insert(
            name("blueprint.rebind_mode"),
            SemanticValue::Text("restore_exact".into()),
        );
        // The schema checks types/required fields; authorized descriptor parsing
        // and exact old identity are checked by the actual dispatch regression.
        cell_project::validate_domain_request(&before.schema, &malformed_rebind).unwrap();
        malformed_rebind
            .arguments
            .remove(&name("blueprint.package_source"));
        assert!(cell_project::validate_domain_request(&before.schema, &malformed_rebind).is_err());
        assert!(
            before
                .schema
                .operations
                .iter()
                .any(|operation| operation.action.operation.as_str() == "behavior.variable_create")
        );
        for operation in [
            "blueprint.nodes_move",
            "blueprint.node_clone",
            "blueprint.nodes_delete",
            "blueprint.nodes_duplicate",
            "blueprint.fragment_paste",
        ] {
            assert!(
                before.schema.operations.iter().any(|candidate| candidate
                    .action
                    .operation
                    .as_str()
                    == operation),
                "missing dispatchable operation {operation}"
            );
        }
        assert!(
            !before
                .schema
                .operations
                .iter()
                .any(|op| op.action.operation.as_str() == "blueprint.node_explain")
        );
        assert_eq!(*f.session.state(), state_before);
        let graph = before
            .snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "blueprint.graph")
            .unwrap();
        let command = f.semantic_request(
            graph.reference.clone(),
            "blueprint.node_create",
            BTreeMap::from([
                (
                    name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.event.begin_play".into()),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(1.0)),
                (name("blueprint.position_y"), SemanticValue::Number(2.0)),
            ]),
            0,
        );
        let request = f.project_request(command);
        let plan = f.session.prepare_command(&request).await.unwrap();
        let diff = plan.changes().to_vec();
        let result = f.session.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.diff.changes, diff);
        let after = f.session.query_domain(&f.principal, &query).await.unwrap();
        assert!(after.dirty);
        assert!(
            after
                .snapshot
                .nodes
                .iter()
                .any(|node| node.reference.kind.as_str() == "blueprint.pin")
        );
        assert!(
            after
                .snapshot
                .nodes
                .iter()
                .flat_map(|node| &node.affordances)
                .all(|action| after
                    .schema
                    .operations
                    .iter()
                    .any(|op| op.action.operation == action.operation))
        );
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            f.session
                .query_domain(&f.principal, &query)
                .await
                .unwrap()
                .snapshot
                .nodes
                .len(),
            before.snapshot.nodes.len()
        );
        f.execute(ProjectCommand::Redo).await;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(80_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        assert_eq!(
            reopened
                .query_domain(&f.principal, &query)
                .await
                .unwrap()
                .snapshot
                .nodes
                .len(),
            after.snapshot.nodes.len()
        );
    });
}

#[test]
fn advanced_properties_and_pin_disconnect_share_project_history_and_save() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let adapter = BlueprintProjectAdapter::new();
        let mut revision = 0;
        for kind in [
            "blueprint.event.begin_play",
            "blueprint.output.print_string",
        ] {
            let command = fixture.semantic_request(
                reference(
                    fixture.asset,
                    "blueprint.graph",
                    &fixture_graph().graph_path(),
                ),
                "blueprint.node_create",
                BTreeMap::from([
                    (
                        name("blueprint.node_kind"),
                        SemanticValue::Text(kind.into()),
                    ),
                    (name("blueprint.position_x"), SemanticValue::Number(0.)),
                    (name("blueprint.position_y"), SemanticValue::Number(0.)),
                ]),
                revision,
            );
            fixture.execute(command).await;
            revision += 1;
        }
        let graph = adapter
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        let print = graph
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::PrintString)
            .unwrap();
        let print_id = print.id;
        let print_ref = reference(
            fixture.asset,
            "blueprint.node",
            &format!("{}/nodes/{print_id}", fixture_graph().graph_path()),
        );
        for (property, value) in [
            ("blueprint.print_to_screen", SemanticValue::Bool(false)),
            ("blueprint.print_to_log", SemanticValue::Bool(false)),
            ("blueprint.duration", SemanticValue::Number(4.5)),
            ("blueprint.text_color", SemanticValue::Text("red".into())),
            ("blueprint.key", SemanticValue::Text("message-slot".into())),
            ("blueprint.value", SemanticValue::Text("persist me".into())),
        ] {
            let command = fixture.semantic_request(
                print_ref.clone(),
                "blueprint.property_set",
                BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text(property.into()),
                    ),
                    (name("blueprint.property_value"), value),
                ]),
                revision,
            );
            fixture.execute(command).await;
            revision += 1;
        }
        let begin = graph
            .nodes
            .iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
            .unwrap();
        let pin = reference(
            fixture.asset,
            "blueprint.pin",
            &format!(
                "{}/nodes/{}/pin/{}",
                fixture_graph().graph_path(),
                begin.id,
                begin.pin_id(0).unwrap()
            ),
        );
        let input = reference(
            fixture.asset,
            "blueprint.pin",
            &format!(
                "{}/nodes/{}/pin/{}",
                fixture_graph().graph_path(),
                print.id,
                print.pin_id(0).unwrap()
            ),
        );
        let command = fixture.semantic_request(
            pin.clone(),
            "blueprint.pin_connect",
            BTreeMap::from([(
                name("blueprint.target_pin"),
                SemanticValue::Reference(Box::new(input)),
            )]),
            revision,
        );
        fixture.execute(command).await;
        revision += 1;
        let command =
            fixture.semantic_request(pin, "blueprint.pin_disconnect", BTreeMap::new(), revision);
        fixture.execute(command).await;
        assert!(
            adapter
                .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
                .unwrap()
                .connections
                .is_empty()
        );
        fixture.execute(ProjectCommand::Undo).await;
        assert_eq!(
            adapter
                .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
                .unwrap()
                .connections
                .len(),
            1
        );
        fixture.execute(ProjectCommand::Redo).await;
        assert!(
            adapter
                .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
                .unwrap()
                .connections
                .is_empty()
        );
        // An incomplete execution path is savable author work; run-time compilation
        // still rejects it independently of storage validation.
        assert!(
            adapter
                .validate_commit(&fixture.session.state().working_copies[&fixture.asset].bytes)
                .is_ok()
        );
        fixture
            .execute(ProjectCommand::CommitWorkingCopy {
                asset: fixture.asset,
                message: "Advanced Blueprint fields".into(),
            })
            .await;
        let storage = fixture.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(30_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        let graph = adapter
            .decode(&reopened.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        let blueprint_editor::NodeProperty::PrintString(settings) =
            &graph.node(print_id).unwrap().property
        else {
            panic!("Print String properties missing")
        };
        assert!(!settings.print_to_screen && !settings.print_to_log);
        assert_eq!(settings.duration, 4.5);
        assert_eq!(settings.color, blueprint_editor::PrintStringColor::Red);
        assert_eq!(settings.key, "message-slot");
        assert_eq!(settings.text, "persist me");
        assert!(graph.connections.is_empty());
        assert!(graph.compile_runtime_graph().is_err());
    });
}

#[test]
fn blueprint_group_move_one_history_step_conflict_undo_and_save_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = BlueprintProjectAdapter::new();
        let source = blueprint_editor::BlueprintEditor::default();
        let payload = blueprint_editor::copy_blueprint_fragment(
            &source,
            &source.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
        )
        .unwrap();
        let graph_ref = reference(f.asset, "blueprint.graph", &fixture_graph().graph_path());
        let create = f.semantic_request(
            graph_ref.clone(),
            "blueprint.fragment_paste",
            BTreeMap::from([
                (name("blueprint.payload"), SemanticValue::Text(payload)),
                (name("blueprint.offset_x"), SemanticValue::Number(0.)),
                (name("blueprint.offset_y"), SemanticValue::Number(0.)),
            ]),
            0,
        );
        f.execute(create).await;
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let graph = adapter.decode(&before).unwrap();
        assert!(graph.nodes.len() > 1);
        let history = f.session.history_state().undo_len;
        let args = BTreeMap::from([
            (
                name("blueprint.nodes"),
                SemanticValue::List(
                    graph
                        .nodes
                        .iter()
                        .map(|n| {
                            SemanticValue::Reference(Box::new(reference(
                                f.asset,
                                "blueprint.node",
                                &format!("{}/nodes/{}", fixture_graph().graph_path(), n.id),
                            )))
                        })
                        .collect(),
                ),
            ),
            (
                name("blueprint.positions"),
                SemanticValue::List(
                    graph
                        .nodes
                        .iter()
                        .map(|n| {
                            SemanticValue::List(vec![
                                SemanticValue::Number(n.position.x as f64 + 32.),
                                SemanticValue::Number(n.position.y as f64 + 48.),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
        let command = f.semantic_request(graph_ref, "blueprint.nodes_move", args, 1);
        let stale = f.project_request(command.clone());
        f.execute(command).await;
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let after = f.session.state().working_copies[&f.asset].bytes.clone();
        let changed = adapter.decode(&after).unwrap();
        for n in &graph.nodes {
            assert_eq!(
                changed.node(n.id).unwrap().position,
                n.position + math::Vec2::new(32., 48.)
            );
        }
        assert_eq!(changed.connections, graph.connections);
        let revision = f.session.revision();
        assert_ne!(
            f.session.execute(&stale).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "group".into(),
        })
        .await;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(30000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        assert_eq!(reopened.state().working_copies[&f.asset].bytes, after);
    });
}

#[test]
fn empty_project_directly_creates_its_first_current_program() {
    pollster::block_on(async {
        let mut f = Fixture::configured(true).await;
        assert!(f.session.state().catalog.assets.is_empty());
        f.execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "Main.bp".into(),
            kind: AssetKind::Blueprint,
        })
        .await;
        let asset = *f.session.state().catalog.assets.keys().next().unwrap();
        f.asset = asset;
        let view = f
            .session
            .query_domain(&f.principal, &cell_project::ProjectDomainQuery::new(asset))
            .await
            .unwrap();
        let definition = view
            .snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "blueprint.definition")
            .unwrap()
            .reference
            .clone();
        let edit = f.semantic_request(
            definition,
            "behavior.variable_create",
            [
                (name("behavior.name"), SemanticValue::Text("first".into())),
                (name("behavior.type"), SemanticValue::Text("integer".into())),
            ]
            .into(),
            view.snapshot.revision,
        );
        f.execute(edit).await;
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset,
            message: "first definition".into(),
        })
        .await;
        let path = VirtualPath::new(
            cell_storage::StorageScheme::Project,
            format!(
                "Content/{}",
                f.session.state().catalog.assets[&asset].path.as_str()
            ),
        )
        .unwrap();
        let bytes = f
            .session
            .storage()
            .read(&path, &OperationContext::default())
            .unwrap();
        let adapter = BlueprintProjectAdapter::new();
        assert_eq!(adapter.fixture_decode(&bytes).unwrap().schema_version, 1);
    });
}

#[test]
fn program_symbol_selection_uses_one_project_transaction_and_preserves_diff_history_reopen() {
    use blueprint_editor::author_commands::BlueprintAuthorPlan;
    use blueprint_editor::{BlueprintEditKind, GraphTarget, inspector_schema};
    pollster::block_on(async {
        let mut f = Fixture::configured(true).await;
        f.execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "Program.bp".into(),
            kind: AssetKind::Blueprint,
        })
        .await;
        f.asset = *f.session.state().catalog.assets.keys().next().unwrap();
        let adapter = BlueprintProjectAdapter::new();
        let query = |asset| cell_project::ProjectDomainQuery::new(asset);
        let initial = f
            .session
            .query_domain(&f.principal, &query(f.asset))
            .await
            .unwrap();
        let root = initial
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference.kind.as_str() == "blueprint.definition")
            .unwrap()
            .reference
            .clone();
        let create = f.semantic_request(
            root,
            "behavior.variable_create",
            [
                (name("behavior.name"), SemanticValue::Text("counter".into())),
                (name("behavior.type"), SemanticValue::Text("number".into())),
            ]
            .into(),
            initial.snapshot.revision,
        );
        f.execute(create).await;
        let before_create = adapter
            .fixture_decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let graph = GraphTarget::Definition {
            definition: before_create.behavior.definition.id,
            graph: before_create.main_graph,
        };
        let (_, editor) = adapter
            .decode_graph(
                &f.session.state().working_copies[&f.asset].bytes,
                Some(graph),
            )
            .unwrap();
        let plan = BlueprintAuthorPlan::from_kind_for_graph(
            f.asset,
            graph,
            &editor,
            BlueprintEditKind::Create {
                template: NodeTemplate::GetVariable,
                position: math::Vec2::ZERO,
            },
        )
        .unwrap()
        .unwrap();
        let q = f
            .session
            .query_domain(&f.principal, &query(f.asset))
            .await
            .unwrap();
        let command = f.semantic_request(
            plan.target,
            plan.operation,
            plan.arguments,
            q.snapshot.revision,
        );
        f.execute(command).await;
        let before = f.session.state().working_copies[&f.asset].bytes.clone();
        let q = f
            .session
            .query_domain(&f.principal, &query(f.asset))
            .await
            .unwrap();
        let def = adapter.fixture_decode(&before).unwrap();
        let (_, editor) = adapter.decode_graph(&before, Some(graph)).unwrap();
        let node = editor
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::GetVariable)
            .unwrap();
        let ctx = inspector_schema::InspectorContext {
            document: f.asset.into_raw(),
            graph,
            definition: Arc::new(def.behavior.definition),
            host_specs: blueprint::builtin_operation_specs(),
            library_bindings: None,
        };
        let choice = inspector_schema::choices(node, inspector_schema::Field::Symbol, &ctx)
            .pop()
            .unwrap();
        let intent = inspector_schema::parse_typed_field(
            node,
            inspector_schema::Field::Symbol,
            &choice.value,
            &ctx,
        )
        .unwrap();
        let plan = BlueprintAuthorPlan::from_kind_for_graph(f.asset, graph, &editor, intent)
            .unwrap()
            .unwrap();
        let command = f.semantic_request(
            plan.target.clone(),
            plan.operation,
            plan.arguments.clone(),
            q.snapshot.revision,
        );
        let revision = f.session.revision();
        f.execute(command.clone()).await;
        assert_eq!(f.session.revision(), revision.next().unwrap());
        let after = f.session.state().working_copies[&f.asset].bytes.clone();
        let authored = adapter.fixture_decode(&after).unwrap();
        assert_eq!(
            authored
                .behavior
                .definition
                .graph(authored.main_graph)
                .unwrap()
                .nodes
                .iter()
                .find(|node| node.template == NodeTemplate::GetVariable)
                .unwrap()
                .dynamic_pins
                .len(),
            1
        );
        let stale = f.project_request(command);
        let revision = f.session.revision();
        assert_ne!(
            f.session.execute(&stale).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        let q = f
            .session
            .query_domain(&f.principal, &query(f.asset))
            .await
            .unwrap();
        let variable = q
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference.kind.as_str() == "blueprint.variable")
            .unwrap()
            .reference
            .clone();
        let remove = f.semantic_request(
            variable,
            "behavior.variable_delete",
            BTreeMap::new(),
            q.snapshot.revision,
        );
        let request = f.project_request(remove);
        assert_ne!(
            f.session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "typed program".into(),
        })
        .await;
        let asset = f.asset;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(950_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        assert_eq!(reopened.state().working_copies[&asset].bytes, after);
    });
}

#[test]
fn nullable_reference_types_are_discoverable_and_create_through_project_command_then_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::configured(true).await;
        f.execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "References.bp".into(),
            kind: AssetKind::Blueprint,
        })
        .await;
        f.asset = *f.session.state().catalog.assets.keys().next().unwrap();
        let query = cell_project::ProjectDomainQuery::new(f.asset);
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let operation = view
            .schema
            .operations
            .iter()
            .find(|op| op.action.operation.as_str() == "behavior.variable_create")
            .unwrap();
        assert!(
            operation
                .action
                .parameters
                .iter()
                .any(|p| p.name.as_str() == "behavior.type")
        );
        let definition = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference.kind.as_str() == "blueprint.definition")
            .unwrap()
            .reference
            .clone();
        for ty in ["handle", "resource"] {
            let view = f.session.query_domain(&f.principal, &query).await.unwrap();
            let command = f.semantic_request(
                definition.clone(),
                "behavior.variable_create",
                [
                    (name("behavior.name"), SemanticValue::Text(ty.into())),
                    (name("behavior.type"), SemanticValue::Text(ty.into())),
                ]
                .into(),
                view.snapshot.revision,
            );
            f.execute(command).await;
        }
        let ports = SemanticValue::List(
            ["handle", "resource"]
                .into_iter()
                .map(|ty| {
                    SemanticValue::Object(
                        [
                            (name("behavior.name"), SemanticValue::Text(ty.into())),
                            (name("behavior.type"), SemanticValue::Text(ty.into())),
                        ]
                        .into(),
                    )
                })
                .collect(),
        );
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let command = f.semantic_request(
            definition.clone(),
            "behavior.event_create",
            [
                (name("behavior.name"), SemanticValue::Text("refs".into())),
                (name("behavior.inputs"), ports.clone()),
            ]
            .into(),
            view.snapshot.revision,
        );
        f.execute(command).await;
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let command = f.semantic_request(
            definition,
            "behavior.interface_create",
            [
                (name("behavior.name"), SemanticValue::Text("refs".into())),
                (
                    name("behavior.kind"),
                    SemanticValue::Text("function".into()),
                ),
                (name("behavior.inputs"), ports.clone()),
                (name("behavior.outputs"), ports),
            ]
            .into(),
            view.snapshot.revision,
        );
        f.execute(command).await;
        let adapter = BlueprintProjectAdapter::new();
        let before = adapter
            .fixture_decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        assert!(
            before
                .behavior
                .definition
                .variables
                .iter()
                .all(|v| v.default == blueprint_editor::AuthorValue::None)
        );

        f.execute(ProjectCommand::SaveAll).await;
        let asset = f.asset;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(965_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        let copy = &reopened.state().working_copies[&asset];
        assert!(!copy.dirty);
        assert_eq!(
            BlueprintProjectAdapter::new()
                .fixture_decode(&copy.bytes)
                .unwrap(),
            before
        );
    });
}

#[test]
fn public_import_formal_commands_verify_dirty_author_signature_keep_history_and_save_reopen() {
    use blueprint_editor::{
        behavior::member_ref,
        public_interface::{public_interface_catalog, signature_value},
    };
    pollster::block_on(async {
        let mut f = Fixture::configured(true).await;
        for filename in ["Engine.bp", "Control.bp"] {
            f.execute(ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: f.session.state().catalog.project_id,
                },
                name: filename.into(),
                kind: AssetKind::Blueprint,
            })
            .await;
        }
        let target = *f
            .session
            .state()
            .catalog
            .assets
            .iter()
            .find(|(_, a)| a.path.as_str().ends_with("Engine.bp"))
            .unwrap()
            .0;
        let caller = *f
            .session
            .state()
            .catalog
            .assets
            .keys()
            .find(|a| **a != target)
            .unwrap();
        let adapter = BlueprintProjectAdapter::new();
        f.asset = target;
        let view = f
            .session
            .query_domain(&f.principal, &cell_project::ProjectDomainQuery::new(target))
            .await
            .unwrap();
        let root = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference.kind.as_str() == "blueprint.definition")
            .unwrap()
            .reference
            .clone();
        let create = f.semantic_request(
            root.clone(),
            "behavior.variable_create",
            [
                (name("behavior.name"), SemanticValue::Text("phase".into())),
                (name("behavior.type"), SemanticValue::Text("number".into())),
            ]
            .into(),
            0,
        );
        f.execute(create).await;
        let doc = adapter
            .fixture_decode(&f.session.state().working_copies[&target].bytes)
            .unwrap();
        let variable = doc.behavior.definition.variables[0].id;
        let ports = SemanticValue::List(vec![SemanticValue::Object(
            [
                (name("behavior.name"), SemanticValue::Text("value".into())),
                (name("behavior.type"), SemanticValue::Text("number".into())),
            ]
            .into(),
        )]);
        let create = f.semantic_request(
            root,
            "behavior.interface_create",
            [
                (name("behavior.name"), SemanticValue::Text("Phase".into())),
                (
                    name("behavior.kind"),
                    SemanticValue::Text("property".into()),
                ),
                (
                    name("behavior.variable"),
                    SemanticValue::Reference(Box::new(member_ref(
                        target.into_raw(),
                        doc.behavior.definition.id,
                        "variables",
                        variable,
                    ))),
                ),
                (name("behavior.inputs"), ports.clone()),
                (name("behavior.outputs"), ports),
            ]
            .into(),
            1,
        );
        f.execute(create).await;
        let source = adapter
            .fixture_decode(&f.session.state().working_copies[&target].bytes)
            .unwrap();
        let signature = public_interface_catalog(
            f.session.state().catalog.project_id.into_raw(),
            target.into_raw(),
            &source.behavior.definition,
        )
        .into_values()
        .next()
        .unwrap();
        assert!(f.session.state().working_copies[&target].dirty);
        f.asset = caller;
        let view = f
            .session
            .query_domain(&f.principal, &cell_project::ProjectDomainQuery::new(caller))
            .await
            .unwrap();
        let root = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference.kind.as_str() == "blueprint.definition")
            .unwrap()
            .reference
            .clone();
        let create = f.semantic_request(
            root.clone(),
            "behavior.binding_create",
            [
                (name("behavior.name"), SemanticValue::Text("engine".into())),
                (
                    name("behavior.kind"),
                    SemanticValue::Text("resource".into()),
                ),
            ]
            .into(),
            0,
        );
        f.execute(create).await;
        let doc = adapter
            .fixture_decode(&f.session.state().working_copies[&caller].bytes)
            .unwrap();
        let binding = doc.behavior.definition.bindings[0].id;
        let resource = SemanticValue::Object(
            [
                (
                    name("behavior.asset"),
                    SemanticValue::Text(target.to_string()),
                ),
                (
                    name("behavior.expected_kind"),
                    SemanticValue::Text("blueprint".into()),
                ),
            ]
            .into(),
        );
        let bind = f.semantic_request(
            member_ref(
                caller.into_raw(),
                doc.behavior.definition.id,
                "bindings",
                binding,
            ),
            "behavior.resource_bind",
            [(name("behavior.resource"), resource)].into(),
            1,
        );
        f.execute(bind).await;
        let query = cell_project::ProjectDomainQuery::new(caller);
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        assert!(
            view.schema
                .operations
                .iter()
                .any(|o| o.action.operation.as_str() == "behavior.import_create")
        );
        let create = f.semantic_request(
            root.clone(),
            "behavior.import_create",
            [
                (
                    name("behavior.name"),
                    SemanticValue::Text("engine phase".into()),
                ),
                (
                    name("behavior.binding"),
                    SemanticValue::Reference(Box::new(member_ref(
                        caller.into_raw(),
                        doc.behavior.definition.id,
                        "bindings",
                        binding,
                    ))),
                ),
                (name("behavior.signature"), signature_value(&signature)),
            ]
            .into(),
            2,
        );
        let undo_before = f.session.history_state().undo_len;
        f.execute(create).await;
        assert_eq!(f.session.history_state().undo_len, undo_before + 1);
        let body = f.session.state().working_copies[&caller].bytes.clone();
        let import = adapter
            .fixture_decode(&body)
            .unwrap()
            .behavior
            .definition
            .imports[0]
            .id;
        f.execute(ProjectCommand::Undo).await;
        assert!(
            adapter
                .fixture_decode(&f.session.state().working_copies[&caller].bytes)
                .unwrap()
                .behavior
                .definition
                .imports
                .is_empty()
        );
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&caller].bytes, body);
        let mut forged = signature.clone();
        forged.outputs[0].name = "forged".into();
        let revision = f.session.state().working_copies[&caller].revision;
        let refresh = f.semantic_request(
            member_ref(
                caller.into_raw(),
                doc.behavior.definition.id,
                "imports",
                import,
            ),
            "behavior.import_refresh",
            [(name("behavior.signature"), signature_value(&forged))].into(),
            revision,
        );
        let request = f.project_request(refresh);
        let result = f.session.execute(&request).await;
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(f.session.state().working_copies[&caller].bytes, body);
        f.execute(ProjectCommand::DuplicateAssets {
            assets: vec![target, caller],
            destination: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
        })
        .await;
        let (copied_caller, copied_doc) = f
            .session
            .state()
            .working_copies
            .iter()
            .filter(|(asset, _)| **asset != target && **asset != caller)
            .filter_map(|(asset, copy)| {
                let doc = adapter.fixture_decode(&copy.bytes).ok()?;
                (!doc.behavior.definition.imports.is_empty()).then_some((*asset, doc))
            })
            .next()
            .unwrap();
        let copied_import = &copied_doc.behavior.definition.imports[0];
        let copied_target = db::AssetId::from_raw(copied_import.signature.qualified.owner_asset);
        assert_ne!(copied_target, target);
        assert_ne!(copied_caller, caller);
        assert_ne!(copied_import.id, import);
        let copied_source = adapter
            .fixture_decode(&f.session.state().working_copies[&copied_target].bytes)
            .unwrap();
        let copied_signature = public_interface_catalog(
            f.session.state().catalog.project_id.into_raw(),
            copied_target.into_raw(),
            &copied_source.behavior.definition,
        )
        .into_values()
        .next()
        .unwrap();
        assert_eq!(copied_import.signature, copied_signature);
        let copied_body = f.session.state().working_copies[&copied_caller]
            .bytes
            .clone();
        f.execute(ProjectCommand::SaveAll).await;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(9_800_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        assert_eq!(
            reopened.state().working_copies[&copied_caller].bytes,
            copied_body
        );
        assert_eq!(reopened.state().working_copies[&caller].bytes, body);
        assert!(!reopened.state().working_copies[&caller].dirty);
        let view = reopened.query_domain(&f.principal, &query).await.unwrap();
        assert!(
            view.snapshot
                .nodes
                .iter()
                .any(|n| n.reference.kind.as_str() == "blueprint.import")
        );
    });
}

#[test]
fn property_interfaces_generate_canonical_ports_only_by_explicit_creation_or_repair_and_query_trusted_signature()
 {
    use blueprint_editor::{behavior::member_ref, public_interface::parse_signature_value};
    pollster::block_on(async {
        let mut f = Fixture::configured(true).await;
        f.execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "Properties.bp".into(),
            kind: AssetKind::Blueprint,
        })
        .await;
        f.asset = *f.session.state().catalog.assets.keys().next().unwrap();
        let query = cell_project::ProjectDomainQuery::new(f.asset);
        let adapter = BlueprintProjectAdapter::new();
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let root = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference.kind.as_str() == "blueprint.definition")
            .unwrap()
            .reference
            .clone();
        let schema = view
            .schema
            .operations
            .iter()
            .find(|op| op.action.operation.as_str() == "behavior.interface_create")
            .unwrap();
        assert!(
            schema
                .action
                .parameters
                .iter()
                .find(|p| p.name.as_str() == "behavior.mode")
                .unwrap()
                .schema
                .allowed
                .contains(&SemanticValue::Text("read_only".into()))
        );
        assert!(
            schema
                .action
                .description
                .as_ref()
                .unwrap()
                .contains("Query behavior.public_signature")
        );
        let create = f.semantic_request(
            root.clone(),
            "behavior.variable_create",
            [
                (name("behavior.name"), SemanticValue::Text("angle".into())),
                (name("behavior.type"), SemanticValue::Text("number".into())),
            ]
            .into(),
            0,
        );
        f.execute(create).await;
        let doc = adapter
            .fixture_decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let variable = doc.behavior.definition.variables[0].id;
        let variable_ref = member_ref(
            f.asset.into_raw(),
            doc.behavior.definition.id,
            "variables",
            variable,
        );
        let create = f.semantic_request(
            root.clone(),
            "behavior.interface_create",
            [
                (name("behavior.name"), SemanticValue::Text("Angle".into())),
                (
                    name("behavior.kind"),
                    SemanticValue::Text("property".into()),
                ),
                (
                    name("behavior.variable"),
                    SemanticValue::Reference(Box::new(variable_ref.clone())),
                ),
            ]
            .into(),
            1,
        );
        let history = f.session.history_state().undo_len;
        f.execute(create).await;
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let doc = adapter
            .fixture_decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let export = &doc.behavior.definition.interfaces[0];
        assert_eq!(export.inputs.len(), 1);
        assert_eq!(export.outputs.len(), 1);
        assert_ne!(export.inputs[0].id, export.outputs[0].id);
        let ids = (export.inputs[0].id, export.outputs[0].id);
        let bytes = f.session.state().working_copies[&f.asset].bytes.clone();
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let node = view
            .snapshot
            .nodes
            .iter()
            .find(|n| {
                n.reference
                    == member_ref(
                        f.asset.into_raw(),
                        doc.behavior.definition.id,
                        "interfaces",
                        export.id,
                    )
            })
            .unwrap();
        let property = &node.properties[&name("behavior.public_signature")];
        assert!(!property.mutable);
        let signature = parse_signature_value(&property.value).unwrap();
        assert_eq!(
            signature.qualified.project,
            f.session.state().catalog.project_id.into_raw()
        );
        assert_eq!(signature.qualified.owner_asset, f.asset.into_raw());
        assert_eq!(signature.outputs[0].id, ids.1);
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            bytes,
            "query does not persist decoration"
        );
        let create = f.semantic_request(
            root,
            "behavior.interface_create",
            [
                (
                    name("behavior.name"),
                    SemanticValue::Text("Incomplete".into()),
                ),
                (
                    name("behavior.kind"),
                    SemanticValue::Text("property".into()),
                ),
                (
                    name("behavior.variable"),
                    SemanticValue::Reference(Box::new(variable_ref)),
                ),
                (name("behavior.inputs"), SemanticValue::List(vec![])),
                (name("behavior.outputs"), SemanticValue::List(vec![])),
            ]
            .into(),
            2,
        );
        f.execute(create).await;
        let doc = adapter
            .fixture_decode(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let incomplete = doc
            .behavior
            .definition
            .interfaces
            .iter()
            .find(|e| e.name == "Incomplete")
            .unwrap();
        let reference = member_ref(
            f.asset.into_raw(),
            doc.behavior.definition.id,
            "interfaces",
            incomplete.id,
        );
        assert!(incomplete.outputs.is_empty());
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let node = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference == reference)
            .unwrap();
        assert_eq!(
            node.properties[&name("behavior.public_state")].value,
            SemanticValue::Text("not_ready".into())
        );
        assert!(
            matches!(&node.properties[&name("behavior.public_reason")].value,SemanticValue::Text(reason) if reason.contains("exactly one typed output"))
        );
        let rename = f.semantic_request(
            reference.clone(),
            "behavior.interface_set",
            [(
                name("behavior.name"),
                SemanticValue::Text("Repair explicitly".into()),
            )]
            .into(),
            3,
        );
        f.execute(rename).await;
        assert!(
            adapter
                .fixture_decode(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .behavior
                .definition
                .interfaces
                .iter()
                .find(|e| e.id == incomplete.id)
                .unwrap()
                .outputs
                .is_empty()
        );
        let repair = f.semantic_request(
            reference.clone(),
            "behavior.interface_set",
            [(
                name("behavior.mode"),
                SemanticValue::Text("read_only".into()),
            )]
            .into(),
            4,
        );
        f.execute(repair).await;
        let view = f.session.query_domain(&f.principal, &query).await.unwrap();
        let node = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference == reference)
            .unwrap();
        let readonly =
            parse_signature_value(&node.properties[&name("behavior.public_signature")].value)
                .unwrap();
        assert!(readonly.inputs.is_empty());
        assert_eq!(readonly.outputs.len(), 1);
        let body = f.session.state().working_copies[&f.asset].bytes.clone();
        f.execute(ProjectCommand::SaveAll).await;
        let asset = f.asset;
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(9_999_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        assert_eq!(reopened.state().working_copies[&asset].bytes, body);
        let view = reopened.query_domain(&f.principal, &query).await.unwrap();
        let node = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference == reference)
            .unwrap();
        assert_eq!(
            parse_signature_value(&node.properties[&name("behavior.public_signature")].value)
                .unwrap(),
            readonly
        );
    });
}

#[test]
fn reuse_type_and_local_author_commands_share_one_history_and_save_reopen() {
    use blueprint_editor::{AuthorValue, GraphTarget, PinType};
    pollster::block_on(async {
        let mut f = Fixture::configured(true).await;
        f.execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "Reuse.bp".into(),
            kind: AssetKind::Blueprint,
        })
        .await;
        f.asset = *f.session.state().catalog.assets.keys().next().unwrap();
        let adapter = BlueprintProjectAdapter::new();
        let doc =
            blueprint_editor::decode_program(&adapter.create_document(f.asset).unwrap()).unwrap();
        let definition = doc.attachment.source.definition_id();
        let graph = doc.main_graph;
        let before = f.session.history_state().undo_len;
        let op = f.semantic_request(
            blueprint_editor::behavior::definition_ref(f.asset.into_raw(), definition),
            "behavior.type_create",
            BTreeMap::from([
                (name("behavior.name"), SemanticValue::Text("Numbers".into())),
                (name("behavior.kind"), SemanticValue::Text("array".into())),
                (
                    name("behavior.element"),
                    SemanticValue::Text("integer".into()),
                ),
                (name("behavior.max_items"), SemanticValue::Integer(16)),
            ]),
            0,
        );
        f.execute(op).await;
        assert_eq!(f.session.history_state().undo_len, before + 1);
        let query = cell_project::ProjectDomainQuery::new(f.asset);
        let snapshot = f.session.query_domain(&f.principal, &query).await.unwrap();
        let node = snapshot
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference.kind.as_str() == "blueprint.type")
            .unwrap();
        let ty = node.properties[&name("behavior.type")].value.clone();
        let d = blueprint_editor::decode_program(&f.session.state().working_copies[&f.asset].bytes)
            .unwrap();
        let type_id = d.attachment.inline_definition().unwrap().types[0].id;
        let op = f.semantic_request(
            blueprint_editor::behavior::definition_ref(f.asset.into_raw(), definition),
            "behavior.variable_create",
            BTreeMap::from([
                (name("behavior.name"), SemanticValue::Text("values".into())),
                (name("behavior.type"), ty),
                (
                    name("behavior.value"),
                    blueprint_editor::behavior::author_value_semantic(&AuthorValue::Array {
                        ty: PinType::NamedType(type_id),
                        items: vec![],
                    }),
                ),
            ]),
            1,
        );
        f.execute(op).await;
        let created =
            blueprint_editor::decode_program(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap();
        let variable = created.attachment.inline_definition().unwrap().variables[0].id;
        let before_default_edit = f.session.state().working_copies[&f.asset].bytes.clone();
        let op = f.semantic_request(
            blueprint_editor::behavior::member_ref(
                f.asset.into_raw(),
                definition,
                "variables",
                variable,
            ),
            "behavior.variable_set",
            BTreeMap::from([(
                name("behavior.value"),
                blueprint_editor::behavior::author_value_semantic(&AuthorValue::Array {
                    ty: PinType::NamedType(type_id),
                    items: vec![AuthorValue::Integer(7)],
                }),
            )]),
            2,
        );
        let count = f.session.history_state().undo_len;
        f.execute(op).await;
        assert_eq!(f.session.history_state().undo_len, count + 1);
        let after_default_edit = f.session.state().working_copies[&f.asset].bytes.clone();
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            before_default_edit
        );
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            after_default_edit
        );
        let before_local = f.session.state().working_copies[&f.asset].bytes.clone();
        let revision = f
            .session
            .query_domain(
                &f.principal,
                &cell_project::ProjectDomainQuery::new(f.asset),
            )
            .await
            .unwrap()
            .snapshot
            .revision;
        let op = f.semantic_request(
            blueprint_editor::graph_semantic_ref(
                f.asset.into_raw(),
                GraphTarget::Definition { definition, graph },
            ),
            "behavior.local_create",
            BTreeMap::from([
                (name("behavior.name"), SemanticValue::Text("index".into())),
                (name("behavior.type"), SemanticValue::Text("integer".into())),
                (
                    name("behavior.value"),
                    blueprint_editor::behavior::author_value_semantic(&AuthorValue::Integer(0)),
                ),
            ]),
            revision,
        );
        let count = f.session.history_state().undo_len;
        f.execute(op).await;
        assert_eq!(f.session.history_state().undo_len, count + 1);
        let after = f.session.state().working_copies[&f.asset].bytes.clone();
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes,
            before_local
        );
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        f.execute(ProjectCommand::SaveAll).await;
        let asset = f.asset;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(106_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        assert_eq!(reopened.state().working_copies[&asset].bytes, after);
        assert!(!reopened.state().working_copies[&asset].dirty);
        let restored = blueprint_editor::decode_program(&after).unwrap();
        let definition = restored.attachment.inline_definition().unwrap();
        assert_eq!(
            definition.variables[0].default,
            AuthorValue::Array {
                ty: PinType::NamedType(type_id),
                items: vec![AuthorValue::Integer(7)]
            }
        );
        assert_eq!(definition.graphs[0].locals[0].name, "index");
    });
}

#[test]
fn execution_fan_in_prepare_preserves_previous_flow_and_save_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let adapter = BlueprintProjectAdapter::new();
        let public_schema = cell_project::ProjectDomainAdapter::operation_schema(&adapter).unwrap();
        let description = public_schema
            .operations
            .iter()
            .find(|operation| operation.action.operation.as_str() == "blueprint.pin_connect")
            .unwrap()
            .action
            .description
            .as_deref()
            .unwrap();
        assert!(description.contains("multiple incoming wires"));
        assert!(description.contains("one continuation"));
        let registry = blueprint_editor::BlueprintNodeRegistry::new();
        let mut ids = Vec::new();
        for template in [
            NodeTemplate::BeginPlay,
            NodeTemplate::Branch,
            NodeTemplate::PrintString,
            NodeTemplate::PrintString,
            NodeTemplate::Delay,
        ] {
            let revision = f
                .session
                .state()
                .working_copies
                .get(&f.asset)
                .map_or(0, |c| c.revision);
            let command = f.semantic_request(
                reference(f.asset, "blueprint.graph", &fixture_graph().graph_path()),
                "blueprint.node_create",
                BTreeMap::from([
                    (
                        name("blueprint.node_kind"),
                        SemanticValue::Text(registry.definition(template).kind.to_string()),
                    ),
                    (name("blueprint.position_x"), SemanticValue::Number(0.)),
                    (name("blueprint.position_y"), SemanticValue::Number(0.)),
                ]),
                revision,
            );
            f.execute(command).await;
            let graph = adapter
                .decode(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap();
            ids.push(
                graph
                    .nodes
                    .iter()
                    .find(|node| !ids.contains(&node.id))
                    .unwrap()
                    .id,
            );
        }
        let [begin, branch, a, b, delay] = ids.as_slice() else {
            unreachable!()
        };
        for (source, out, target, input) in [
            (*begin, "then", *branch, "exec"),
            (*branch, "true", *a, "exec"),
            (*branch, "false", *b, "exec"),
            (*a, "then", *delay, "exec"),
            (*b, "then", *delay, "exec"),
            (*delay, "completed", *branch, "exec"),
        ] {
            let before = f.session.state().working_copies[&f.asset].clone();
            let graph = adapter.decode(&before.bytes).unwrap();
            let pin = |node, key: &str| {
                let node = graph.node(node).unwrap();
                let index = (0..node.pin_count())
                    .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
                    .unwrap();
                reference(
                    f.asset,
                    "blueprint.pin",
                    &format!(
                        "{}/nodes/{}/pin/{}",
                        fixture_graph().graph_path(),
                        node.id,
                        node.pin_id(index).unwrap()
                    ),
                )
            };
            let source_ref = pin(source, out);
            let target_ref = pin(target, input);
            let command = f.semantic_request(
                source_ref,
                "blueprint.pin_connect",
                BTreeMap::from([(
                    name("blueprint.target_pin"),
                    SemanticValue::Reference(Box::new(target_ref)),
                )]),
                before.revision,
            );
            let request = f.project_request(command);
            let prepared = f.session.prepare_command(&request).await.unwrap();
            // Preparation is read-only, and a new incoming flow must not remove an old one.
            assert_eq!(f.session.state().working_copies[&f.asset], before);
            for change in prepared.changes() {
                if let cell_project::ProjectChange::Semantic { diff, .. } = change {
                    assert!(
                        !diff.changes.iter().any(|change| matches!(
                            change,
                            cell_semantics::SemanticChange::RelationRemoved { .. }
                        )),
                        "{diff:?}"
                    );
                }
            }
            let result = f.session.apply_prepared(prepared).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                result.diagnostics
            );
        }
        let bytes = f.session.state().working_copies[&f.asset].bytes.clone();
        let graph = adapter.decode(&bytes).unwrap();
        assert_eq!(graph.connections.len(), 6);
        assert_eq!(
            graph
                .connections
                .iter()
                .filter(|e| e.to_node == *delay)
                .count(),
            2
        );
        assert_eq!(
            graph
                .connections
                .iter()
                .filter(|e| e.to_node == *branch)
                .count(),
            2
        );
        graph.to_graph_data().unwrap();
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            adapter
                .decode(&f.session.state().working_copies[&f.asset].bytes)
                .unwrap()
                .connections
                .len(),
            5
        );
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, bytes);
        f.execute(ProjectCommand::SaveAll).await;
        assert!(!f.session.state().working_copies[&f.asset].dirty);
        let mut reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(800_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(Arc::new(adapter)).unwrap();
        let saved = &reopened.state().working_copies[&f.asset];
        assert_eq!(saved.bytes, bytes);
        assert_eq!(
            BlueprintProjectAdapter::new()
                .decode(&saved.bytes)
                .unwrap()
                .connections,
            graph.connections
        );
    });
}

#[path = "support/color_command_tests.rs"]
mod color_command_tests;

#[test]
fn deleting_real_default_ready_is_one_history_step_and_survives_undo_redo_save_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::configured(true).await;
        f.execute(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "Ready.bp".into(),
            kind: AssetKind::Blueprint,
        })
        .await;
        f.asset = *f.session.state().catalog.assets.keys().next().unwrap();
        let source = f
            .session
            .read_domain_document(&f.principal, f.asset)
            .await
            .unwrap();
        let doc = blueprint_editor::decode_program(&source.bytes).unwrap();
        let body = doc.attachment.inline_definition().unwrap();
        let graph = blueprint_editor::GraphTarget::Definition {
            definition: body.id,
            graph: doc.main_graph,
        };
        let entry = body.handlers[0].entry;
        let command = f.semantic_request(
            blueprint_editor::graph_semantic_ref(f.asset.into_raw(), graph),
            "blueprint.nodes_delete",
            BTreeMap::from([(
                "blueprint.nodes".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                    blueprint_editor::node_semantic_ref(f.asset.into_raw(), graph, entry),
                ))]),
            )]),
            source.revision,
        );
        let history = f.session.history_state().undo_len;
        f.execute(command).await;
        assert_eq!(f.session.history_state().undo_len, history + 1);
        let after = f.session.state().working_copies[&f.asset].bytes.clone();
        assert!(
            blueprint_editor::decode_program(&after)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .handlers
                .is_empty()
        );
        f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            f.session
                .read_domain_document(&f.principal, f.asset)
                .await
                .unwrap()
                .bytes,
            source.bytes
        );
        f.execute(ProjectCommand::Redo).await;
        assert_eq!(f.session.state().working_copies[&f.asset].bytes, after);
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "删除默认入口".into(),
        })
        .await;
        let storage = f.session.into_storage();
        let mut reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(45_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        assert_eq!(
            reopened
                .read_domain_document(&f.principal, f.asset)
                .await
                .unwrap()
                .bytes,
            after
        );
    });
}
