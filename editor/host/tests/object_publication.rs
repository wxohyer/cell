//! Exercise the same command path as the Editor, then publish a cold saved project.
//! The resulting packages are inputs for Cell's object_release_tests and Web player.
#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{
    author_commands::{BlueprintAuthorPlan, BlueprintEditKind},
    *,
};
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_editor_host::{function_library_catalog::*, publication_service::*, session_api::*};
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::OperationContext;
use std::path::{Path, PathBuf};

async fn submit(
    session: &ProjectDocumentProjectHandle,
    asset: db::AssetId,
    edit: BlueprintEditKind,
) {
    let before = session.current_open_document(asset).unwrap();
    let program = decode_program(&before.working.encode()).unwrap();
    let definition = program.attachment.inline_definition().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: program.main_graph,
    };
    let graph = definition.graph(program.main_graph).unwrap();
    let editor = BlueprintEditor::from_graph_data(graph).unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(asset, target, &editor, edit)
        .unwrap()
        .unwrap();
    let command = ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(before.baseline.document_revision()),
            dry_run: false,
        },
    };
    let receipt = session
        .execute_document_command(before.baseline, command)
        .await
        .unwrap();
    assert_eq!(
        receipt.result.status,
        ProjectCommandStatus::AcceptedInSession
    );
    session.flush_document_recovery().await.unwrap();
}

async fn command(s: &ProjectDocumentProjectHandle, cmd: ProjectCommand) {
    let result = s
        .execute_project_command(
            s.current_revision().unwrap(),
            SystemIdGenerator.generate(),
            cmd,
        )
        .await
        .unwrap();
    assert!(matches!(
        result.status,
        ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
    ));
    s.flush_document_recovery().await.unwrap();
}

#[test]
#[ignore = "build the Rust and C examples into CELL_OBJECT_GUESTS first"]
fn publish_saved_object_graph() {
    let guests = PathBuf::from(std::env::var_os("CELL_OBJECT_GUESTS").unwrap());
    let root = guests.join(format!("release-{}", SystemIdGenerator.next_raw()));
    std::fs::create_dir(&root).unwrap();
    println!("Object release directory {}", root.display());
    for name in ["rust", "c"] {
        let bytes = std::fs::read(guests.join(format!("{name}.cellfn"))).unwrap();
        pollster::block_on(publish(&root, name, &bytes));
    }
}

async fn publish(root: &Path, name: &str, bytes: &[u8]) {
    let path = root.join(format!("{name}.cell"));
    let provider = DesktopProjectStoreProvider::with_user_state_root(root.join("state"));
    configure_product_provider(&provider).unwrap();
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .create_empty_document_project(ProjectCreateRequest {
            name: "Object".into(),
            locator: Some(ProjectLocator::DesktopPath(path.clone())),
        })
        .await
        .unwrap();
    let project = session.manifest().project_id;
    let parent = ProjectEntryRef::Project { id: project };
    command(
        &session,
        ProjectCommand::CreateAsset {
            parent: parent.clone(),
            name: "Engine.blueprint".into(),
            kind: db::AssetKind::Blueprint,
        },
    )
    .await;
    let asset = session
        .list_project_documents(ProjectDocumentSource::Author, None, 1)
        .await
        .unwrap()
        .assets[0]
        .id;
    command(
        &session,
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(asset),
        },
    )
    .await;
    let port = mount_document_session_port(
        session.clone(),
        Some(path.clone()),
        ProjectDocumentSource::Author,
    )
    .await
    .unwrap();
    let plan = prepare_function_package_import(
        port.as_ref(),
        bytes,
        parent,
        db::AssetPath::new("Engine.cellfunclib").unwrap(),
        "Engine".into(),
        session.current_revision().unwrap(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    port.apply_prepared(plan.prepared).await.unwrap();
    session.flush_document_recovery().await.unwrap();
    let catalog = read_project_function_catalog(
        port.as_ref(),
        project,
        session.current_revision().unwrap(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    let pkg = &catalog[0];
    assert_eq!(pkg.entries.len(), 3);
    session.open_document(asset).await.unwrap();
    let editor = || {
        let snapshot = session.current_open_document(asset).unwrap();
        let program = decode_program(&snapshot.working.encode()).unwrap();
        BlueprintEditor::from_graph_data(
            program
                .attachment
                .inline_definition()
                .unwrap()
                .graph(program.main_graph)
                .unwrap(),
        )
        .unwrap()
    };
    let pin = |node: &BlueprintNode, key: &str| {
        (0..node.pin_count())
            .find(|i| node.pin(*i).is_some_and(|p| p.id.as_ref() == key))
            .and_then(|i| node.pin_id(i))
            .unwrap()
    };
    let mut previous = editor()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .clone();
    let mut previous_key = "then";
    for (index, method) in ["create", "advance"].into_iter().enumerate() {
        let entry = pkg
            .entries
            .iter()
            .find(|e| e.reference.identity.function_id == method)
            .unwrap()
            .clone();
        let old = editor();
        submit(
            &session,
            asset,
            BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::new(240. + index as f32 * 380., 150.),
            },
        )
        .await;
        let call = editor()
            .nodes
            .into_iter()
            .find(|n| old.node(n.id).is_none())
            .unwrap();
        submit(
            &session,
            asset,
            BlueprintEditKind::Connect {
                from_node: previous.id,
                from_pin: pin(&previous, previous_key),
                to_node: call.id,
                to_pin: pin(&call, "exec"),
            },
        )
        .await;
        let fields = if method == "create" {
            vec![
                ("input_angle", SemanticValue::Number(710.)),
                ("input_cycles", SemanticValue::Integer(7)),
            ]
        } else {
            vec![("input_delta", SemanticValue::Number(25.))]
        };
        for (key, val) in fields {
            let port = derive_port_id(
                entry.library.namespace,
                method,
                CallablePortRole::Input,
                key,
            )
            .unwrap();
            submit(
                &session,
                asset,
                BlueprintEditKind::SetProperty {
                    node: call.id,
                    name: "blueprint.library_input".into(),
                    value: blueprint_editor::function_library::override_value(port, val),
                },
            )
            .await;
        }
        previous = call;
        previous_key = "completed";
    }
    submit(
        &session,
        asset,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: math::Vec2::new(1070., 150.),
        },
    )
    .await;
    let print = editor()
        .nodes
        .into_iter()
        .find(|n| n.template == NodeTemplate::PrintString)
        .unwrap();
    let output = derive_port_id(
        pkg.descriptor.library.namespace,
        "advance",
        CallablePortRole::Output,
        "state_angle",
    )
    .unwrap();
    for (from_pin, key) in [
        (pin(&previous, "completed"), "exec"),
        (
            previous
                .pin_id(
                    previous
                        .dynamic_pins
                        .iter()
                        .position(|p| p.port == Some(output))
                        .unwrap(),
                )
                .unwrap(),
            "value",
        ),
    ] {
        submit(
            &session,
            asset,
            BlueprintEditKind::Connect {
                from_node: previous.id,
                from_pin,
                to_node: print.id,
                to_pin: pin(&print, key),
            },
        )
        .await;
    }
    command(&session, ProjectCommand::SaveAll).await;
    let saved = session
        .current_open_document(asset)
        .unwrap()
        .working
        .encode();
    drop(port);
    drop(session);
    let session = provider
        .open_document_project(
            ProjectLocator::DesktopPath(path.clone()),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    let reopened = session.open_document(asset).await.unwrap();
    assert_eq!(reopened.working.encode(), saved);
    assert_eq!(reopened.working.referenced_assets().len(), 1);
    let port = mount_document_session_port(
        session.clone(),
        Some(path.clone()),
        ProjectDocumentSource::Saved,
    )
    .await
    .unwrap();
    let restored = read_project_function_catalog(
        port.as_ref(),
        project,
        session.current_revision().unwrap(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].source, pkg.source);
    assert_eq!(
        restored[0].descriptor.package_digest,
        pkg.descriptor.package_digest
    );
    for (profile, suffix) in [
        (PublicationProfile::NativeRaster, "native"),
        (PublicationProfile::WebRaster, "web"),
    ] {
        let publication = build_saved(
            port.as_ref(),
            session.current_revision().unwrap(),
            profile,
            Default::default(),
        )
        .await
        .unwrap();
        publication
            .source
            .verify_saved_head(port.as_ref(), &Default::default())
            .await
            .unwrap();
        verify_current(port.as_ref(), &publication).unwrap();
        assert!(!publication.report.creates_execution_approval);
        std::fs::write(
            root.join(format!("{name}.{suffix}.cellapp")),
            publication.cellapp,
        )
        .unwrap();
        std::fs::write(
            root.join(format!("{name}.{suffix}.json")),
            publication.report.json().unwrap(),
        )
        .unwrap();
    }
}
