//! Unknown author-record receipts retire presentation leases and reload the owner.
//! This exercises the product Controller and the same formal Project commands as CLI.
#![cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]

use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use blueprint_editor::{GraphTarget, NodeTemplate};
use cell_project::{
    ProjectAuthorDocumentRequest, ProjectSessionEditResult, ProjectSessionEditStatus,
};
use cell_semantics::{SemanticActionRequest, SemanticValue};

fn pump_until(controller: &mut ProjectController, ready: impl Fn(&ProjectController) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(
                outcome.error_code.is_none()
                    || outcome.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy,
                        )),
                "{outcome:?}"
            );
        }
        if ready(controller)
            && !controller.has_pending_operation()
            && !controller.background_read_in_flight()
            && !controller.ui_refresh_needed()
            && !controller.blueprint_refresh_needed()
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "author-record owner refresh timed out: {}",
            controller.source_busy_observation_for_test()
        );
        std::thread::yield_now();
    }
}

fn author(
    session: &ProjectSessionHandle,
    asset: AssetId,
) -> (
    cell_project::ProjectAuthorDocument,
    ui_editor::layout_document::LayoutDocument,
) {
    let raw = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: session.current_project_revision().unwrap(),
            max_bytes: 8 << 20,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let doc = ui_editor::UiProjectAdapter::new()
        .decode_layout(raw.document.bytes.materialize(8 << 20).unwrap())
        .unwrap();
    (raw, doc)
}

fn accept(
    session: &ProjectSessionHandle,
    asset: AssetId,
    target: cell_semantics::SemanticRef,
    operation: &str,
    arguments: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) -> ProjectSessionEditResult {
    let (source, _) = author(session, asset);
    let result = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target,
                operation: operation.parse().unwrap(),
                arguments,
                expected_revision: Some(source.document.revision),
                dry_run: false,
            },
        },
        "Generic author record regression".into(),
        session.current_project_revision().unwrap(),
        session.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    result
}

fn consume(
    controller: &mut ProjectController,
    source: &ProjectSessionHandle,
    result: ProjectSessionEditResult,
) {
    let outcome = controller.consume_automation_session_result(
        source.manifest().project_id,
        controller.application_session_generation(),
        source.clone(),
        result,
    );
    assert!(outcome.error_code.is_none(), "{outcome:?}");
}

fn port(name: &str) -> SemanticValue {
    SemanticValue::Object(BTreeMap::from([
        (
            "behavior.name".parse().unwrap(),
            SemanticValue::Text(name.into()),
        ),
        (
            "behavior.type".parse().unwrap(),
            SemanticValue::Text("number".into()),
        ),
    ]))
}

#[test]
fn authoring_record_receipt_reloads_ui_and_blueprint_from_the_current_owner() {
    let base = std::env::var_os("CELL_UI_COMMAND_QA_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            "/Volumes/App/codex/cell-parabola-initial-20261106/controller-record-tests".into()
        });
    std::fs::create_dir_all(&base).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("generic-")
        .tempdir_in(base)
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_product_user_state_provider_for_test(temp.path().join("user-state"));
    controller.set_author_interaction_active(true);
    let created = controller.create_project(ProjectSelection::NativePath(
        temp.path()
            .join("Owner.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(created.error_code.is_none(), "{created:?}");
    pump_until(&mut controller, |c| c.current_project_id().is_some());
    controller
        .session_recovery
        .hold_background_publication_for_test(true);
    let created = controller.create_asset(None, ProjectAssetTemplate::Ui);
    assert!(created.error_code.is_none(), "{created:?}");
    pump_until(&mut controller, |c| {
        c.document_catalog()
            .is_ok_and(|entries| entries.iter().any(|(_, _, kind)| *kind == EditorKind::Ui))
    });
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Ui)
        .unwrap()
        .0;
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    pump_until(&mut controller, |c| c.ui_snapshot().is_some());
    let source = controller.session.as_ref().unwrap().clone();
    let ensured = accept(
        &source,
        asset,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.ensure",
        BTreeMap::new(),
    );
    consume(&mut controller, &source, ensured.clone());
    pump_until(&mut controller, |c| {
        c.ui_snapshot()
            .is_some_and(|s| s.edit_cursor == Some(ensured.to))
    });
    let (_, before_doc) = author(&source, asset);
    let definition = before_doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: definition.main_event_graph.unwrap(),
    };
    assert!(controller.select_blueprint_graph_target(graph));
    pump_until(&mut controller, |c| {
        c.blueprint_snapshot()
            .is_some_and(|s| s.edit_cursor == Some(ensured.to))
    });
    let before_blueprint = controller.blueprint_snapshot().unwrap().clone();
    let before_ui = controller.ui_snapshot().unwrap().clone();
    let function = accept(
        &source,
        asset,
        blueprint_editor::behavior::definition_ref(asset.into_raw(), definition.id),
        "behavior.function_create",
        BTreeMap::from([
            (
                "behavior.name".parse().unwrap(),
                SemanticValue::Text("Number identity".into()),
            ),
            ("behavior.pure".parse().unwrap(), SemanticValue::Bool(true)),
            (
                "behavior.inputs".parse().unwrap(),
                SemanticValue::List(vec![port("x")]),
            ),
            (
                "behavior.outputs".parse().unwrap(),
                SemanticValue::List(vec![port("y")]),
            ),
        ]),
    );
    assert!(function.changes.iter().any(|change| matches!(change,
        cell_project::ProjectChange::Semantic { asset: owner, diff, .. }
        if *owner == asset && diff.changes.iter().any(|change| matches!(change,
            cell_semantics::SemanticChange::PropertyChanged { property, .. }
            if property.as_str() == "ui.authoring_record")))));
    assert!(
        super::super::blueprint_author::session_blueprint_field_delivery(
            source.as_ref(),
            &before_blueprint,
            &function,
        )
        .unwrap()
        .is_none(),
        "an author record cannot qualify an old scalar/geometry cache"
    );
    assert!(
        !controller
            .project_session_ui_receipt(source.as_ref(), &function)
            .unwrap()
    );
    consume(&mut controller, &source, function.clone());
    assert!(controller.blueprint_snapshot().is_none());
    assert!(controller.blueprint_projection_root_source().is_none());
    assert!(controller.ui_author.refresh_requested);
    assert!(controller.ui_property_receipt().is_none());
    assert!(controller.ui_embedded_content_receipt().is_none());
    // An old read-only display may remain while a new owner read is queued. Its
    // cursor must never be advanced as though this opaque record was patched.
    assert_ne!(before_ui.edit_cursor, Some(function.to));
    pump_until(&mut controller, |c| {
        c.ui_snapshot()
            .is_some_and(|s| s.edit_cursor == Some(function.to))
            && c.blueprint_snapshot()
                .is_some_and(|s| s.edit_cursor == Some(function.to))
    });
    let (actual, actual_doc) = author(&source, asset);
    let displayed = controller.ui_snapshot().unwrap();
    assert_eq!(displayed.document_revision, actual.document.revision);
    assert_eq!(
        ui_editor::UiProjectAdapter::new()
            .encode_layout(displayed.document.as_ref().unwrap())
            .unwrap(),
        actual.document.bytes.materialize(8 << 20).unwrap()
    );
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .author_definition
            .as_ref()
            .unwrap()
            .interfaces
            .iter()
            .any(|export| export.name == "Number identity")
    );
    assert_eq!(displayed.document.as_ref().unwrap(), &actual_doc);

    // Continue through the actual GUI Controller entry point, proving its new
    // graph context comes from the refreshed owner rather than the retired view.
    let cursor = source.edit_cursor().unwrap();
    let history = source.history_state().unwrap();
    let edit = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: math::Vec2::new(40., 80.),
        },
    });
    assert!(edit.error_code.is_none(), "{edit:?}");
    pump_until(&mut controller, |c| {
        c.blueprint_snapshot().is_some_and(|s| {
            s.document
                .nodes
                .iter()
                .any(|n| n.template == NodeTemplate::Float)
        })
    });
    assert_eq!(source.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert_eq!(
        source.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    let (_, final_doc) = author(&source, asset);
    let current = final_doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let GraphTarget::Definition {
        graph: graph_id, ..
    } = graph;
    let current_graph = current.graph(graph_id).unwrap();
    assert!(
        current_graph
            .nodes
            .iter()
            .any(|n| n.template == NodeTemplate::Float)
    );
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        controller.ui_snapshot().unwrap().document_revision
    );
}
