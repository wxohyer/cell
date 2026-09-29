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
            "asset.view",
            "project.migrate",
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
        target: ui_editor::NodeId,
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
        let root = UiProjectAdapter::initial_root(fixture.asset);
        let create_vbox = fixture.action(
            root,
            "ui.widget_create",
            BTreeMap::from([
                (name("ui.widget_kind"), SemanticValue::Text("vbox".into())),
                (name("ui.name"), SemanticValue::Text("content".into())),
            ]),
            0,
        );
        fixture.execute(create_vbox).await;
        let vbox = UiProjectAdapter::new()
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap()
            .nodes
            .values()
            .find(|node| node.name == "content")
            .unwrap()
            .id;
        let create_button = fixture.action(
            vbox,
            "ui.widget_create",
            BTreeMap::from([
                (name("ui.widget_kind"), SemanticValue::Text("button".into())),
                (name("ui.name"), SemanticValue::Text("submit".into())),
            ]),
            1,
        );
        fixture.execute(create_button).await;
        let button = UiProjectAdapter::new()
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap()
            .nodes
            .values()
            .find(|node| node.name == "submit")
            .unwrap()
            .id;
        let set_text = fixture.action(
            button,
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
            button,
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
            button,
            "ui.widget_reparent",
            BTreeMap::from([
                (
                    name("ui.parent"),
                    SemanticValue::Reference(Box::new(widget_ref(fixture.asset, root))),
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
        assert_eq!(moved.parent_of(button), Some(moved.root));
        fixture.execute(ProjectCommand::Undo).await;
        let nested = adapter
            .decode(&fixture.session.state().working_copies[&fixture.asset].bytes)
            .unwrap();
        assert_eq!(nested.parent_of(button), Some(vbox));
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
                .unwrap()
                .as_slice(),
            saved.bytes.as_slice()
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
        assert_eq!(reopened_document.node(button).unwrap().text, "提交");
        assert_eq!(
            reopened_document.node(button).unwrap().attributes["bind"],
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

fn widget_ref(asset: db::AssetId, node: ui_editor::NodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}

#[test]
fn dirty_ui_copy_uses_distinct_persistent_ids_shared_by_saved_and_draft_images() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let root = UiProjectAdapter::initial_root(f.asset);
        let action = f.action(
            root,
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("saved".into()),
                ),
            ]),
            0,
        );
        f.execute(action).await;
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "baseline".into(),
        })
        .await;
        let action = f.action(
            root,
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("draft".into()),
                ),
            ]),
            1,
        );
        f.execute(action).await;
        let request = f.request(ProjectCommand::DuplicateAssets {
            assets: vec![f.asset],
            destination: ProjectEntryRef::Folder {
                path: AssetPath::new("UI").unwrap(),
            },
        });
        let plan = f.session.prepare_command(&request).await.unwrap();
        let reviewed = plan.changes().to_vec();
        let result = f.session.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(result.diff.changes, reviewed);
        let copy = f
            .session
            .state()
            .catalog
            .assets
            .values()
            .find(|asset| asset.id != f.asset)
            .unwrap()
            .clone();
        let adapter = UiProjectAdapter::new();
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
        assert_eq!(draft.root, saved.root);
        assert_ne!(draft.root, root);
        assert_eq!(draft.nodes[&draft.root].text, "draft");
        assert_eq!(saved.nodes[&saved.root].text, "saved");
        assert_eq!(
            f.session.state().catalog.revisions[&copy.current_revision.unwrap()].asset_id,
            copy.id
        );
        f.execute(ProjectCommand::Undo).await;
        f.execute(ProjectCommand::Redo).await;
        let restored = adapter
            .decode(&f.session.state().working_copies[&copy.id].bytes)
            .unwrap();
        assert_eq!(restored.root, draft.root);
        assert!(f.session.state().working_copies[&f.asset].dirty);
    });
}

#[test]
fn unsaved_legacy_ui_migrates_through_project_barrier_and_old_write_refs_are_rejected() {
    pollster::block_on(async {
        use cell_project::ProjectDomainAdapter;
        let mut f = Fixture::new().await;
        let adapter = UiProjectAdapter::new();
        let mut legacy: serde_json::Value =
            serde_json::from_slice(&adapter.create_document(f.asset).unwrap()).unwrap();
        legacy["schema_version"] = 1.into();
        legacy["root"] = 1.into();
        legacy["nodes"][0]["id"] = 1.into();
        let old = serde_json::to_vec(&legacy).unwrap();
        let mut state = f.session.state().clone();
        state.working_copies.insert(
            f.asset,
            cell_project::ProjectWorkingCopy {
                domain: "cell.ui".into(),
                revision: 9,
                bytes: old.clone().into(),
                dirty: true,
            },
        );
        // The author format is legacy, but the enclosing session uses the current
        // persistence contract. Do not inject inline bytes into a Session 3 ref.
        let stored = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(40_000),
            Default::default(),
        )
        .await
        .unwrap();
        f.session = ProjectResourceSession::open(
            stored.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(50_000),
            Default::default(),
        )
        .await
        .unwrap();
        f.session
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        let plan = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.asset])
            .await
            .unwrap();
        assert_eq!(plan.entries().len(), 1);
        let mapping = plan.entries()[0].identity_map.clone();
        let result = f.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let copy = &f.session.state().working_copies[&f.asset];
        assert!(copy.dirty);
        assert_eq!(copy.revision, 10);
        let document = adapter.decode(&copy.bytes).unwrap();
        assert_eq!(
            mapping["ui/widget/1"],
            format!("ui/widget/{}", document.root)
        );
        let mut action = f.action(
            document.root,
            "ui.property_set",
            BTreeMap::from([
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("after migration".into()),
                ),
            ]),
            10,
        );
        if let ProjectCommand::ApplySemanticAction { request, .. } = &mut action {
            request.target = SemanticRef::document_path(
                name("ui.widget"),
                f.asset.into_raw(),
                SemanticPath::new("ui/widget/1").unwrap(),
            );
        }
        let request = f.request(action);
        assert_eq!(
            f.session.execute(&request).await.status,
            ProjectCommandStatus::Rejected
        );
        assert!(!f.session.history_state().can_undo);
    });
}

#[test]
fn authorized_query_preview_apply_paging_undo_and_reopen_use_current_draft() {
    use cell_project::{ProjectDomainQuery, ProjectErrorCode};
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let query = ProjectDomainQuery::new(fixture.asset);
        let state = fixture.session.state().clone();
        let history = fixture.session.history_state();
        let first = fixture
            .session
            .query_domain(&fixture.principal, &query)
            .await
            .unwrap();
        assert_eq!(
            first,
            fixture
                .session
                .query_domain(&fixture.principal, &query)
                .await
                .unwrap()
        );
        assert_eq!(fixture.session.state(), &state);
        assert_eq!(fixture.session.history_state(), history);
        assert!(!first.dirty);
        assert!(!first.read_only);
        // Legacy author operations remain available. Schema-wide UI5 discovery
        // describes migration capabilities, while legacy nodes cannot offer them as current actions.
        for operation in [
            "ui.widget_create",
            "ui.widget_delete",
            "ui.widget_reparent",
            "ui.widget_paste",
            "ui.widget_reorder",
            "ui.property_set",
            "ui.binding_set",
        ] {
            assert!(
                first
                    .schema
                    .operations
                    .iter()
                    .any(|candidate| candidate.action.operation.as_str() == operation)
            );
        }
        for operation in [
            "ui.resource_instance_create",
            "ui.resource_instance_rebind",
            "ui.constructor_property_set",
            "ui.public_slot_declare",
            "ui.public_slot_remove",
            "ui.slot_content_attach",
            "ui.slot_content_detach",
        ] {
            let descriptor = first
                .schema
                .operations
                .iter()
                .find(|candidate| candidate.action.operation.as_str() == operation)
                .unwrap();
            assert!(
                descriptor
                    .action
                    .description
                    .as_deref()
                    .unwrap()
                    .starts_with("UI5:")
            );
            assert!(first.snapshot.nodes.iter().all(|node| {
                node.affordances
                    .iter()
                    .all(|action| action.operation.as_str() != operation)
            }));
        }
        for operation in blueprint_editor::behavior::behavior_operation_schema().operations {
            assert!(
                first
                    .schema
                    .operations
                    .iter()
                    .any(|candidate| candidate.action.operation == operation.action.operation)
            );
        }
        assert!(
            !first
                .snapshot
                .nodes
                .iter()
                .any(|node| node.reference.kind.as_str() == "behavior.owner")
        );
        let root = &first.snapshot.nodes[0];
        assert!(
            root.affordances
                .iter()
                .any(|op| op.operation.as_str() == "ui.widget_create")
        );
        assert!(
            !root
                .affordances
                .iter()
                .any(|op| op.operation.as_str() == "ui.widget_delete")
        );
        let command = ProjectCommand::ApplySemanticAction {
            asset: fixture.asset,
            request: SemanticActionRequest {
                request_id: fixture.ids.generate(),
                target: root.reference.clone(),
                operation: name("ui.widget_create"),
                arguments: [(name("ui.widget_kind"), SemanticValue::Text("button".into()))].into(),
                expected_revision: Some(first.document_revision),
                dry_run: false,
            },
        };
        let request = fixture.request(command);
        let plan = fixture.session.prepare_command(&request).await.unwrap();
        assert_eq!(fixture.session.state(), &state);
        let reviewed = plan.changes().to_vec();
        let applied = fixture.session.apply_prepared(plan).await;
        assert_eq!(applied.status, ProjectCommandStatus::Applied);
        assert_eq!(applied.diff.changes, reviewed);
        let dirty = fixture
            .session
            .query_domain(&fixture.principal, &query)
            .await
            .unwrap();
        assert!(dirty.dirty);
        assert_eq!(dirty.snapshot.nodes.len(), 2);
        assert_eq!(dirty.document_revision, 1);
        let mut page = query.clone();
        page.query.limit = Some(1);
        let first_page = fixture
            .session
            .query_domain(&fixture.principal, &page)
            .await
            .unwrap();
        page.query.cursor = first_page.snapshot.next_cursor;
        let second_page = fixture
            .session
            .query_domain(&fixture.principal, &page)
            .await
            .unwrap();
        assert_ne!(
            first_page.snapshot.nodes[0].reference,
            second_page.snapshot.nodes[0].reference
        );
        assert!(second_page.snapshot.next_cursor.is_none());
        let mut changed_filter = page.clone();
        changed_filter.query.include_descendants = true;
        assert_eq!(
            fixture
                .session
                .query_domain(&fixture.principal, &changed_filter)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        fixture.execute(ProjectCommand::Undo).await;
        assert_eq!(
            fixture
                .session
                .query_domain(&fixture.principal, &page)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        assert_eq!(
            fixture
                .session
                .query_domain(&fixture.principal, &query)
                .await
                .unwrap()
                .snapshot
                .nodes
                .len(),
            1
        );
        fixture.execute(ProjectCommand::Redo).await;
        let mut policies = fixture.session.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                fixture.ids.generate(),
                SubjectSelector::Principal(fixture.principal.principal()),
                "project.domain.edit".parse().unwrap(),
                db::asset_scope(&fixture.session.state().catalog, fixture.asset).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        fixture
            .session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        assert!(
            fixture
                .session
                .query_domain(&fixture.principal, &query)
                .await
                .unwrap()
                .read_only
        );
        let stranger = PrincipalContext::new(fixture.ids.generate());
        assert_eq!(
            fixture
                .session
                .query_domain(&stranger, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        let mut reopened = ProjectResourceSession::open(
            fixture.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(80_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        let view = reopened
            .query_domain(&fixture.principal, &query)
            .await
            .unwrap();
        assert!(view.dirty && view.read_only);
        assert_eq!(view.snapshot.nodes.len(), 2);
    });
}

#[test]
fn query_loads_saved_content_without_materializing_a_draft_and_enforces_protocol_budget() {
    use cell_project::{ProjectDomainQuery, ProjectErrorCode, publication::ProjectPublisher};
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let command = f.action(
            UiProjectAdapter::initial_root(f.asset),
            "ui.widget_create",
            [(name("ui.widget_kind"), SemanticValue::Text("label".into()))].into(),
            0,
        );
        f.execute(command).await;
        f.execute(ProjectCommand::CommitWorkingCopy {
            asset: f.asset,
            message: "saved".into(),
        })
        .await;
        let publisher = ProjectPublisher::new(f.session.into_storage());
        let (head, catalog, session) = publisher.load_state().await.unwrap().unwrap();
        let mut session: serde_json::Value = serde_json::from_slice(&session).unwrap();
        session["working_copies"] = serde_json::json!({});
        session["revision"] = (head.generation + 1).into();
        let ready = publisher
            .prepare(
                f.ids.generate(),
                Some(&head),
                head.generation + 1,
                &catalog,
                &serde_json::to_vec(&session).unwrap(),
                &[],
            )
            .await
            .unwrap();
        publisher.publish(ready).await.unwrap();
        let mut resource = ProjectResourceSession::open(
            publisher.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(80_000),
            Default::default(),
        )
        .await
        .unwrap();
        resource
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        let mut query = ProjectDomainQuery::new(f.asset);
        let view = resource.query_domain(&f.principal, &query).await.unwrap();
        assert!(!view.dirty);
        assert_eq!(view.snapshot.nodes.len(), 2);
        assert!(resource.state().working_copies.is_empty());
        query.schema_version = 1;
        assert_eq!(
            resource
                .query_domain(&f.principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::Unsupported
        );
        query.schema_version = 2;
        query.query.limit = Some(4097);
        assert_eq!(
            resource
                .query_domain(&f.principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::InvalidRequest
        );
        query.query.limit = None;
        let root = view
            .snapshot
            .nodes
            .iter()
            .find(|node| {
                node.affordances
                    .iter()
                    .any(|op| op.operation.as_str() == "ui.widget_create")
            })
            .unwrap();
        let action = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: root.reference.clone(),
            operation: name("ui.property_set"),
            arguments: [
                (name("ui.property_name"), SemanticValue::Text("text".into())),
                (
                    name("ui.property_value"),
                    SemanticValue::Text("x".repeat(cell_project::DOMAIN_QUERY_MAX_BYTES)),
                ),
            ]
            .into(),
            expected_revision: Some(0),
            dry_run: false,
        };
        let request = ProjectCommandRequest {
            command_id: f.ids.generate(),
            expected_revision: resource.revision(),
            principal: f.principal,
            label: "oversized".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ApplySemanticAction {
                asset: f.asset,
                request: action,
            },
        };
        assert_eq!(
            resource.prepare_command(&request).await.err().unwrap().code,
            ProjectErrorCode::BudgetExceeded
        );
        assert!(resource.state().working_copies.is_empty());
    });
}
