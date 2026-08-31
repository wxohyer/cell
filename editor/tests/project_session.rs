use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectEntryRef, ProjectResourceSession, ProjectResourceState,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticRequestId,
    SemanticValue,
};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use db::{AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
use editor::{BlueprintProjectAdapter, NodeTemplate};

struct Fixture {
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: db::AssetId,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

impl Fixture {
    async fn new() -> Self {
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
                path: AssetPath::new("Blueprints/Main.blueprint").unwrap(),
                display_name: "Main".into(),
                tags: BTreeSet::new(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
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
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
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
            label: format!("{command:?}"),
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
        let graph = reference(fixture.asset, "blueprint.graph", "graph/main");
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
        let connect = fixture.semantic_request(
            reference(fixture.asset, "blueprint.pin", "graph/main/node/1/pin/then"),
            "blueprint.pin_connect",
            BTreeMap::from([(
                name("blueprint.target_pin"),
                SemanticValue::Reference(Box::new(reference(
                    fixture.asset,
                    "blueprint.pin",
                    "graph/main/node/2/pin/exec",
                ))),
            )]),
            2,
        );
        fixture.execute(connect).await;

        fixture
            .execute(ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: fixture.asset },
                name: "Gameplay.blueprint".into(),
            })
            .await;
        let move_node = fixture.semantic_request(
            reference(fixture.asset, "blueprint.node", "graph/main/node/2"),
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
        assert_eq!(moved.node(2).unwrap().position.x, 420.0);
        assert!(moved.compile_runtime_graph().is_ok());

        fixture.execute(ProjectCommand::Undo).await;
        let before_move = adapter
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert_eq!(before_move.node(2).unwrap().position.x, 300.0);
        fixture.execute(ProjectCommand::Undo).await;
        assert_eq!(
            fixture.session.state().catalog.assets[&fixture.asset]
                .path
                .as_str(),
            "Blueprints/Main.blueprint"
        );
        fixture.execute(ProjectCommand::Redo).await;
        fixture.execute(ProjectCommand::Redo).await;
        assert_eq!(
            fixture.session.state().catalog.assets[&fixture.asset]
                .path
                .as_str(),
            "Blueprints/Gameplay.blueprint"
        );

        fixture
            .execute(ProjectCommand::CommitWorkingCopy {
                asset: fixture.asset,
                message: "Save graph".into(),
            })
            .await;
        assert!(!fixture.session.state().working_copies[&fixture.asset].dirty);
        let saved_bytes = &fixture.session.state().working_copies[&fixture.asset].bytes;
        let source_path: VirtualPath = "project://Content/Blueprints/Gameplay.blueprint"
            .parse()
            .unwrap();
        assert_eq!(
            fixture
                .session
                .storage()
                .read(&source_path, &OperationContext::default())
                .unwrap(),
            *saved_bytes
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
                .unwrap(),
            *saved_bytes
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
        assert_eq!(document.node(2).unwrap().position.x, 420.0);
        assert!(!reopened.history_state().can_undo);
    });
}

#[test]
fn stale_semantic_revision_and_delete_are_reversible() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let graph = reference(fixture.asset, "blueprint.graph", "graph/main");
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
        let stale = fixture.semantic_request(
            reference(fixture.asset, "blueprint.node", "graph/main/node/1"),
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
            reference(fixture.asset, "blueprint.node", "graph/main/node/1"),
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
