//! Manual companion to Native GUI evidence. Never counts as a GUI/Draft pass.
//! Inputs are canonical author bodies extracted from HEAD/catalog/current_revision CAS.
//! Run only after the GUI action sequence, with CELL_P1_EQ_INITIAL_UI_FILE and
//! CELL_P1_EQ_GUI_FINAL_UI_FILE pointing inside the P1 artifact directory.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{UiProjectAdapter, widget_ref};
type Session = ProjectResourceSession<DesktopFsStorage, SequenceIdGenerator>;
fn storage(root: &std::path::Path) -> DesktopFsStorage {
    DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap()
}
fn submit_request(
    session: &Session,
    principal: &PrincipalContext,
    command: ProjectCommand,
) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Independent P1 session".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn accept(session: &mut Session, principal: &PrincipalContext, command: ProjectCommand) {
    let request = submit_request(session, principal, command);
    let before = session.edit_cursor();
    let receipt = session.accept_in_session_receipt(&request).await;
    assert_eq!(
        receipt.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        receipt.diagnostics
    );
    assert_eq!(receipt.from, before);
    assert_eq!(receipt.to, session.edit_cursor());
    assert_eq!(receipt.history, session.history_state());
    for root in &receipt.roots {
        let copy = &session.state().working_copies[&root.asset];
        assert_eq!(root.root, copy.bytes.root_identity());
        assert_eq!(root.author_revision, copy.revision);
        assert_eq!(root.dirty, copy.dirty);
    }
    match &receipt.changes {
        ProjectSessionChangeDelivery::Inline { changes } => {
            receipt
                .clone()
                .with_complete_changes(changes.clone())
                .unwrap();
        }
        ProjectSessionChangeDelivery::Reference { reference } => {
            let mut bytes = Vec::new();
            loop {
                let page = session
                    .session_edit_result_byte_page(
                        principal,
                        reference,
                        bytes.len(),
                        64 * 1024,
                        64 * 1024,
                    )
                    .unwrap();
                assert_eq!(page.offset, bytes.len());
                assert_eq!(&page.reference, reference);
                assert!(page.next_offset > page.offset);
                bytes.extend_from_slice(&page.bytes);
                assert_eq!(page.next_offset, bytes.len());
                if page.complete {
                    break;
                }
            }
            receipt.with_complete_result_bytes(&bytes).unwrap();
        }
    }
}
fn action(
    session: &Session,
    asset: db::AssetId,
    target: cell_semantics::SemanticRef,
    operation: &str,
    args: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments: args,
            expected_revision: Some(
                session
                    .state()
                    .working_copies
                    .get(&asset)
                    .map_or(0, |copy| copy.revision),
            ),
            dry_run: false,
        },
    }
}

const ARTIFACTS: &str = "/Volumes/App/codex/cell-large-document-p1";
fn input(name: &str) -> Vec<u8> {
    let path = std::path::PathBuf::from(std::env::var(name).expect(name))
        .canonicalize()
        .unwrap();
    assert!(
        path.starts_with(std::path::Path::new(ARTIFACTS).canonicalize().unwrap()),
        "input must be a P1 artifact: {}",
        path.display()
    );
    std::fs::read(path).unwrap()
}
fn position(
    doc: &ui_editor::layout_document::LayoutDocument,
    node: blueprint_editor::NodeId,
) -> Option<blueprint_definition::NodePresentation> {
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let graph = definition
        .graphs
        .iter()
        .find(|g| g.data.nodes.iter().any(|n| n.id == node))
        .unwrap();
    graph.data.presentation.nodes.get(&node).cloned()
}
async fn assert_state(
    session: &Session,
    principal: &PrincipalContext,
    adapter: &UiProjectAdapter,
    asset: db::AssetId,
    label: ui_editor::UiNodeId,
    node: blueprint_editor::NodeId,
    text: &str,
    expected: &Option<blueprint_definition::NodePresentation>,
) {
    let copy = session
        .read_domain_document(principal, asset)
        .await
        .unwrap();
    let doc = adapter.decode_layout(&copy.bytes).unwrap();
    assert_eq!(doc.nodes[&label].text, text);
    assert_eq!(&position(&doc, node), expected);
}
#[test]
#[ignore = "requires independently extracted initial and Native GUI final author bodies"]
fn native_gui_and_headless_commands_save_and_cold_open_are_canonically_equal() {
    pollster::block_on(async {
        let initial = input("CELL_P1_EQ_INITIAL_UI_FILE");
        let final_bytes = input("CELL_P1_EQ_GUI_FINAL_UI_FILE");
        let adapter = Arc::new(UiProjectAdapter::new());
        let initial_doc = adapter.decode_layout(&initial).unwrap();
        let final_doc = adapter.decode_layout(&final_bytes).unwrap();
        assert_eq!(
            adapter.encode_layout(&initial_doc).unwrap(),
            initial,
            "initial must be canonical"
        );
        assert_eq!(
            adapter.encode_layout(&final_doc).unwrap(),
            final_bytes,
            "GUI final must be canonical"
        );
        let labels: Vec<_> = initial_doc
            .nodes
            .values()
            .filter(|n| n.id != initial_doc.root && n.tag == "Label" && n.name == "课题")
            .collect();
        assert_eq!(
            labels.len(),
            1,
            "must identify exactly one non-root Label named 课题"
        );
        let label = labels[0].id;
        let final_text = &final_doc.nodes[&label].text;
        assert_eq!(final_text, "P1-QA-TWO");
        let node = "bpnode:01a15d3a-87fe-76b0-85a7-e78c1fdb585e"
            .parse::<blueprint_editor::NodeId>()
            .unwrap();
        let before_position = position(&initial_doc, node);
        let after_position = position(&final_doc, node);
        assert_ne!(
            before_position, after_position,
            "GUI must have moved the node"
        );
        let moved_xy = after_position
            .as_ref()
            .expect("GUI moved presentation")
            .position;
        let definition = initial_doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        let graph = definition
            .graphs
            .iter()
            .find(|g| g.data.nodes.iter().any(|n| n.id == node))
            .unwrap();
        let target = blueprint_editor::GraphTarget::Definition {
            definition: definition.id,
            graph: graph.id,
        };
        let mut ids = SequenceIdGenerator::new(983_800_000);
        let project = ids.generate();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = std::path::PathBuf::from(ARTIFACTS).join(format!(
            "equivalence-{}.cell",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        db::ProjectWorkspace::create(
            &root,
            db::ProjectManifest::new(project, "P1 equivalence QA"),
        )
        .unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Legacy recovery QA");
        let scope = db::project_scope(&catalog).unwrap();
        for capability in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Custom("ui".into()),
                path: db::AssetPath::new("UI/Main.eui").unwrap(),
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
                domain: adapter.domain().to_string(),
                revision: 0,
                dirty: true,
                bytes: initial.clone().into(),
            },
        );
        let mut session = Session::create(
            storage(&root),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();

        // Explicit capability migration precedes all measured author commands.
        drop(session);
        let proposal = plan_desktop_format_migration_with_domains(
            &root,
            ids.generate(),
            &ProjectMigrationDomainRegistry::new(vec![
                adapter.clone(),
                Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
                Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            ])
            .unwrap(),
        )
        .await
        .unwrap();
        execute_desktop_format_migration_with_domains(
            &root,
            &proposal,
            &ProjectMigrationDomainRegistry::new(vec![
                adapter.clone(),
                Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
                Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            ])
            .unwrap(),
        )
        .await
        .unwrap();
        let mut session = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();
        let initial_copy = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        assert_eq!(initial_copy.bytes.as_ref(), &initial);
        let text_command = |session: &Session, text: &str| {
            action(
                session,
                asset,
                widget_ref(asset, label),
                "ui.property_set",
                BTreeMap::from([
                    (
                        "ui.property_name".parse().unwrap(),
                        SemanticValue::Text("text".into()),
                    ),
                    (
                        "ui.property_value".parse().unwrap(),
                        SemanticValue::Text(text.into()),
                    ),
                ]),
            )
        };
        let first = text_command(&session, "P1-QA-ONE");
        accept(&mut session, &principal, first).await;
        assert_state(
            &session,
            &principal,
            &adapter,
            asset,
            label,
            node,
            "P1-QA-ONE",
            &before_position,
        )
        .await;
        let moved = action(
            &session,
            asset,
            blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
            "blueprint.node_move",
            BTreeMap::from([
                (
                    "blueprint.position_x".parse().unwrap(),
                    SemanticValue::Number(moved_xy[0] as f64),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    SemanticValue::Number(moved_xy[1] as f64),
                ),
            ]),
        );
        accept(&mut session, &principal, moved).await;
        assert_state(
            &session,
            &principal,
            &adapter,
            asset,
            label,
            node,
            "P1-QA-ONE",
            &after_position,
        )
        .await;
        let second = text_command(&session, final_text);
        accept(&mut session, &principal, second).await;
        assert_state(
            &session,
            &principal,
            &adapter,
            asset,
            label,
            node,
            final_text,
            &after_position,
        )
        .await;
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        assert_state(
            &session,
            &principal,
            &adapter,
            asset,
            label,
            node,
            "P1-QA-ONE",
            &after_position,
        )
        .await;
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        assert_state(
            &session,
            &principal,
            &adapter,
            asset,
            label,
            node,
            "P1-QA-ONE",
            &before_position,
        )
        .await;
        accept(&mut session, &principal, ProjectCommand::Redo).await;
        assert_state(
            &session,
            &principal,
            &adapter,
            asset,
            label,
            node,
            "P1-QA-ONE",
            &after_position,
        )
        .await;
        accept(&mut session, &principal, ProjectCommand::Redo).await;
        assert_state(
            &session,
            &principal,
            &adapter,
            asset,
            label,
            node,
            final_text,
            &after_position,
        )
        .await;
        let accepted = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        assert_eq!(
            accepted.bytes.as_ref(),
            &final_bytes,
            "complete canonical bytes preserve all IDs, Slots, Plot and attachments"
        );
        let save = submit_request(
            &session,
            &principal,
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "P1 equivalence save".into(),
            },
        );
        let saved = session
            .save_document_in_session(&save.command, save.expected)
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert!(!session.state().working_copies[&asset].dirty);
        let saved_revision = session.state().catalog.assets[&asset].current_revision;
        assert!(saved_revision.is_some());
        drop(session);
        let mut cold = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        cold.register_domain_adapter(adapter.clone()).unwrap();
        assert_eq!(
            cold.state().catalog.assets[&asset].current_revision,
            saved_revision
        );
        let reopened = cold.read_domain_document(&principal, asset).await.unwrap();
        assert!(!reopened.dirty);
        assert_eq!(reopened.bytes.as_ref(), &final_bytes);
        std::fs::write(root.join("p1-equivalence-result.txt"), "Canonical GUI/headless equality and save/cold-open assertions completed. GUI/Draft acceptance is separate.\n").unwrap();
        eprintln!("P1 equivalence retained project: {}", root.display());
    });
}

fn assert_envelopes(root: &std::path::Path, version: u64, capabilities: bool) {
    for (file, field) in [
        ("project.json", "format_version"),
        (".cell/HEAD.json", "schema_version"),
    ] {
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(file)).unwrap()).unwrap();
        assert_eq!(
            value[field].as_u64(),
            Some(version),
            "{file} format must not downgrade"
        );
        if capabilities {
            assert_eq!(
                value["required_capabilities"],
                serde_json::json!(["cell.project.ui-author-delta.v1"]),
                "{file} must retain the exact P1 writer capability"
            );
        } else {
            assert!(
                value
                    .get("required_capabilities")
                    .is_none_or(serde_json::Value::is_null)
            );
        }
    }
}

#[test]
fn settled_migration_proof_survives_real_p1_ui_save_and_cold_open() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(983_900_000);
        let project = ids.generate();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = std::path::PathBuf::from(ARTIFACTS).join(format!(
            "migration-postsave-proof-{}.cell",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        db::ProjectWorkspace::create(
            &root,
            db::ProjectManifest::new(project, "P1 migration post-save QA"),
        )
        .unwrap();
        let adapter = Arc::new(UiProjectAdapter::new());
        let mut doc = adapter
            .decode_layout(&adapter.create_layout_document(asset).unwrap())
            .unwrap();
        let registry = eui::declarative::WidgetFactoryRegistry::default();
        let mut label = ui_editor::layout_document::UiLayoutNode::new("Label");
        label.name = "migration-proof-label".into();
        label.text = "before migration".into();
        let node = doc
            .add_node(
                doc.root,
                0,
                label,
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                ui_editor::layout_document::LayoutBudget::default(),
            )
            .unwrap();
        let initial = adapter.encode_layout(&doc).unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Legacy recovery QA");
        let scope = db::project_scope(&catalog).unwrap();
        for capability in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Custom("ui".into()),
                path: db::AssetPath::new("UI/Main.eui").unwrap(),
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
                domain: adapter.domain().to_string(),
                revision: 0,
                dirty: true,
                bytes: initial.clone().into(),
            },
        );
        let mut session = Session::create(
            storage(&root),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();

        let first_save = submit_request(
            &session,
            &principal,
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "v1 saved baseline".into(),
            },
        );
        let saved = session
            .save_document_in_session(&first_save.command, first_save.expected)
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert_envelopes(&root, 1, false);
        assert!(!session.state().working_copies[&asset].dirty);
        drop(session);
        let command_id = ids.generate();
        let plan = plan_desktop_format_migration_with_domains(
            &root,
            command_id,
            &ProjectMigrationDomainRegistry::new(vec![
                adapter.clone(),
                Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
                Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            ])
            .unwrap(),
        )
        .await
        .unwrap();
        let proof = execute_desktop_format_migration_with_domains(
            &root,
            &plan,
            &ProjectMigrationDomainRegistry::new(vec![
                adapter.clone(),
                Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
                Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            ])
            .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(proof.direction, ProjectFormatMigrationDirection::Complete);
        assert_eq!(
            query_desktop_format_migration(&root, command_id)
                .await
                .unwrap(),
            ProjectFormatMigrationState::Settled(proof.clone())
        );
        assert_envelopes(&root, 2, true);
        let mut session = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();
        // The first P1 edit enters via the real supported Label text semantic command.
        let edit = action(
            &session,
            asset,
            widget_ref(asset, node),
            "ui.property_set",
            BTreeMap::from([
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("text".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text("after P1 save".into()),
                ),
            ]),
        );
        accept(&mut session, &principal, edit).await;
        let accepted = session
            .read_domain_document(&principal, asset)
            .await
            .unwrap();
        assert!(accepted.dirty);
        assert!(
            session.state().working_copies[&asset]
                .bytes
                .working_state()
                .is_some(),
            "P1 text edit must retain the owning typed root"
        );
        let accepted_bytes = accepted.bytes.as_ref().clone();
        assert_eq!(
            adapter.decode_layout(&accepted_bytes).unwrap().nodes[&node].text,
            "after P1 save"
        );
        let save = submit_request(
            &session,
            &principal,
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "P1 typed text saved".into(),
            },
        );
        let saved = session
            .save_document_in_session(&save.command, save.expected)
            .await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
        assert!(!session.state().working_copies[&asset].dirty);
        let revision = session.state().catalog.assets[&asset].current_revision;
        assert!(revision.is_some());
        assert_envelopes(&root, 2, true);
        drop(session);
        let mut cold = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        cold.register_domain_adapter(adapter.clone()).unwrap();
        assert_eq!(
            cold.state().catalog.assets[&asset].current_revision,
            revision
        );
        let final_body = cold.read_domain_document(&principal, asset).await.unwrap();
        assert!(!final_body.dirty);
        assert_eq!(final_body.bytes.as_ref(), &accepted_bytes);
        assert_eq!(
            adapter.decode_layout(&final_body.bytes).unwrap().nodes[&node].text,
            "after P1 save"
        );
        assert_envelopes(&root, 2, true);
        assert_eq!(
            query_desktop_format_migration(&root, command_id)
                .await
                .unwrap(),
            ProjectFormatMigrationState::Settled(proof.clone()),
            "later publication must retain the exact original settled proof"
        );
        std::fs::write(
            root.join("p1-original-settled-proof.json"),
            serde_json::to_vec_pretty(&proof).unwrap(),
        )
        .unwrap();
        eprintln!(
            "P1 post-save migration proof retained project: {}",
            root.display()
        );
    });
}
