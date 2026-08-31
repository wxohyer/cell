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
use ui_editor::{EditorDocument, UiProjectAdapter, WidgetKind};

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
        let mut catalog = ResourceCatalog::new(project, "UI Domain");
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Custom("ui".into()),
                path: AssetPath::new("UI/Main.eui").unwrap(),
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
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        Self {
            principal,
            ids: SequenceIdGenerator::new(20_000),
            asset,
            session,
        }
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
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
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
    }

    fn action(
        &mut self,
        target: u64,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
        revision: u64,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate::<SemanticRequestId>(),
                target: widget_ref(self.asset, target),
                operation: name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }
}

#[test]
fn hierarchy_properties_bindings_and_explorer_share_one_history() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let create_vbox = fixture.action(
            1,
            "ui.widget_create",
            BTreeMap::from([
                (name("ui.widget_kind"), SemanticValue::Text("vbox".into())),
                (name("ui.name"), SemanticValue::Text("content".into())),
            ]),
            0,
        );
        fixture.execute(create_vbox).await;
        let create_button = fixture.action(
            2,
            "ui.widget_create",
            BTreeMap::from([
                (name("ui.widget_kind"), SemanticValue::Text("button".into())),
                (name("ui.name"), SemanticValue::Text("submit".into())),
            ]),
            1,
        );
        fixture.execute(create_button).await;
        let set_text = fixture.action(
            3,
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("提交".into()),
                ),
            ]),
            2,
        );
        fixture.execute(set_text).await;
        let bind = fixture.action(
            3,
            "ui.binding_set",
            BTreeMap::from([
                (
                    name("ui.binding_property"),
                    SemanticValue::Text("text".into()),
                ),
                (
                    name("ui.binding_path"),
                    SemanticValue::Text("form.submit_label".into()),
                ),
            ]),
            3,
        );
        fixture.execute(bind).await;
        fixture
            .execute(ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: fixture.asset },
                name: "Form.eui".into(),
            })
            .await;
        let reparent = fixture.action(
            3,
            "ui.widget_reparent",
            BTreeMap::from([
                (
                    name("ui.parent"),
                    SemanticValue::Reference(Box::new(widget_ref(fixture.asset, 1))),
                ),
                (name("ui.index"), SemanticValue::Integer(0)),
            ]),
            4,
        );
        fixture.execute(reparent).await;

        let adapter = UiProjectAdapter::new();
        let moved = adapter
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert_eq!(moved.parent_of(ui_editor::NodeId(3)), Some(moved.root));
        fixture.execute(ProjectCommand::Undo).await;
        let nested = adapter
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert_eq!(
            nested.parent_of(ui_editor::NodeId(3)),
            Some(ui_editor::NodeId(2))
        );
        fixture.execute(ProjectCommand::Undo).await;
        assert_eq!(
            fixture.session.state().catalog.assets[&fixture.asset]
                .path
                .as_str(),
            "UI/Main.eui"
        );
        fixture.execute(ProjectCommand::Redo).await;
        fixture.execute(ProjectCommand::Redo).await;

        fixture
            .execute(ProjectCommand::CommitWorkingCopy {
                asset: fixture.asset,
                message: "Save UI".into(),
            })
            .await;
        let saved = &fixture.session.state().working_copies[&fixture.asset];
        assert!(!saved.dirty);
        let document = adapter.decode(&saved.bytes).unwrap();
        assert!(eui::UiDocument::parse(&document.to_xml()).is_ok());
        assert!(eui::StyleSheet::parse(&document.stylesheet).is_ok());
        let path: VirtualPath = "project://Content/UI/Form.eui".parse().unwrap();
        assert_eq!(
            fixture
                .session
                .storage()
                .read(&path, &OperationContext::default())
                .unwrap(),
            saved.bytes
        );

        let storage = fixture.session.into_storage();
        let reopened = ProjectResourceSession::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(30_000),
            Default::default(),
        )
        .await
        .unwrap();
        let reopened_document = adapter
            .decode(&reopened.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert_eq!(
            reopened_document.node(ui_editor::NodeId(3)).unwrap().text,
            "提交"
        );
        assert_eq!(
            reopened_document
                .node(ui_editor::NodeId(3))
                .unwrap()
                .attributes["bind"],
            "form.submit_label"
        );
        assert!(!reopened.history_state().can_undo);
    });
}

#[test]
fn thousand_widget_document_roundtrips_without_runtime_widget_authority() {
    let mut document = EditorDocument::empty("Large UI");
    for _ in 0..1_000 {
        document.add_node(document.root, WidgetKind::Label).unwrap();
    }
    let adapter = UiProjectAdapter::new();
    let bytes = adapter.encode(&document).unwrap();
    let decoded = adapter.decode(&bytes).unwrap();
    assert_eq!(decoded.nodes.len(), 1_001);
    assert_eq!(decoded.to_xml(), document.to_xml());
}

fn widget_ref(asset: db::AssetId, node: u64) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}
