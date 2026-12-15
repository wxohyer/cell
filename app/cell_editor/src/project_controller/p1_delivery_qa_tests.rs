//! Independent page protocol failures. This does not certify the controller's pending-view lifecycle.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
#[derive(Clone, Copy)]
enum Mode {
    Good,
    Permission,
    Conflict,
    Busy,
    WrongSource,
    WrongOffset,
    WrongComplete,
    BadDigest,
}
struct Pages {
    manifest: db::ProjectManifest,
    mode: Mode,
    bytes: Vec<u8>,
}
fn unavailable<T>() -> Result<T, ProjectSessionPortError> {
    Err(ProjectSessionPortError::new(
        ProjectSessionErrorCode::Unsupported,
        "QA unused",
        "unused port",
    ))
}
impl ProjectSessionQueryPort for Pages {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        unavailable()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        unavailable()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        unavailable()
    }
    fn session_edit_result_byte_page(
        &self,
        reference: &ProjectChangeSetRef,
        offset: usize,
        _: usize,
        _: usize,
    ) -> Result<ProjectSessionResultBytePage, ProjectSessionPortError> {
        match self.mode {
            Mode::Permission => {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "QA page",
                    "revoked",
                ));
            }
            Mode::Conflict => {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "QA page",
                    "expired",
                ));
            }
            Mode::Busy => {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "QA page",
                    "busy",
                ));
            }
            _ => {}
        }
        let mut page = ProjectSessionResultBytePage {
            reference: reference.clone(),
            offset,
            next_offset: self.bytes.len(),
            complete: true,
            bytes: self.bytes.clone(),
        };
        match self.mode {
            Mode::WrongSource => {
                page.reference.result_digest = db::BlobId::for_bytes(b"wrong source")
            }
            Mode::WrongOffset => page.next_offset += 1,
            Mode::WrongComplete => page.complete = false,
            Mode::BadDigest => page.bytes[0] = b' ',
            _ => {}
        }
        Ok(page)
    }
}
impl ProjectSessionAdapterPort for Pages {
    fn register_domain_adapter(
        &self,
        _: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        unavailable()
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        unavailable()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        unavailable()
    }
}
impl ProjectSessionCommandPort for Pages {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("result delivery must never reissue a write")
    }
}
impl ProjectSessionExternalPort for Pages {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { unavailable() })
    }
}
fn fixture(mode: Mode) -> (Pages, ProjectSessionEditReceipt, ProjectSessionEditResult) {
    let mut ids = SequenceIdGenerator::new(983_400_000);
    let project = ids.generate();
    let command_id = ids.generate();
    let cursor = ProjectEditCursor {
        session: ids.generate(),
        seq: 1,
    };
    let result = ProjectSessionEditResult {
        command_id,
        status: ProjectSessionEditStatus::AcceptedInSession,
        published_revision: ProjectRevision::INITIAL,
        from: cursor,
        to: cursor,
        changes: vec![],
        history: ProjectHistoryState::default(),
        diagnostics: vec![],
    };
    let bytes = serde_json::to_vec(&result).unwrap();
    let reference = ProjectChangeSetRef {
        project,
        command_id,
        from: cursor,
        to: cursor,
        published_revision: ProjectRevision::INITIAL,
        digest: db::BlobId::for_bytes(b"[]"),
        total_changes: 0,
        root_digest: db::BlobId::for_bytes(b"[]"),
        total_roots: 0,
        result_digest: db::BlobId::for_bytes(&bytes),
        result_bytes: bytes.len(),
        diagnostic_count: 0,
    };
    let receipt = ProjectSessionEditReceipt {
        project,
        command_id,
        status: result.status,
        published_revision: result.published_revision,
        from: cursor,
        to: cursor,
        roots: vec![],
        changes: ProjectSessionChangeDelivery::Reference { reference },
        history: result.history,
        diagnostics: vec![],
    };
    (
        Pages {
            manifest: db::ProjectManifest::new(project, "page QA"),
            mode,
            bytes,
        },
        receipt,
        result,
    )
}
#[test]
fn complete_page_integrity_and_permanent_failures_preserve_accepted_header_without_writes() {
    let (port, receipt, result) = fixture(Mode::Good);
    let mut bytes = vec![];
    let mut offset = 0;
    assert_eq!(
        read_accepted_result_page(&port, &receipt, &mut bytes, &mut offset).unwrap(),
        Some(result)
    );
    for mode in [
        Mode::Permission,
        Mode::Conflict,
        Mode::Busy,
        Mode::WrongSource,
        Mode::WrongOffset,
        Mode::WrongComplete,
        Mode::BadDigest,
    ] {
        let (port, receipt, _) = fixture(mode);
        let original = receipt.clone();
        let mut bytes = vec![];
        let mut offset = 0;
        assert!(read_accepted_result_page(&port, &receipt, &mut bytes, &mut offset).is_err());
        assert_eq!(receipt, original);
        assert_eq!(receipt.status, ProjectSessionEditStatus::AcceptedInSession);
    }
    let (port, receipt, _) = fixture(Mode::Good);
    assert!(read_accepted_result_page(&port, &receipt, &mut vec![0], &mut 0).is_err());
}

#[test]
fn p1_five_domain_hooks_validate_current_typed_deltas() {
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    let mut ids = SequenceIdGenerator::new(985_200_000);
    let asset: db::AssetId = ids.generate();
    let producer = crate::project_controller::tests::prepared_blueprint_adapter();
    let mut document =
        blueprint_editor::decode_program(&producer.create_document(asset).unwrap()).unwrap();
    let node = ids.generate();
    let definition = document.attachment.inline_definition_mut().unwrap();
    let graph = definition.graphs[0].id;
    let owner = definition.id;
    definition.graphs[0].data.push_node(
        blueprint_editor::NodeData::new(node, blueprint_editor::NodeTemplate::Float),
        [10., 20.],
    );
    let bytes = blueprint_editor::encode_program(&document).unwrap();
    let root = producer.open_working_state(asset, &bytes).unwrap().unwrap();
    let adapters: Vec<Arc<dyn ProjectDomainAdapter>> = vec![
        Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
        Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
        Arc::new(scene_editor::SceneProjectAdapter::new()),
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
    ];
    let ui =
        crate::project_controller::tests::prepared_test_adapter(ui_editor::UiProjectAdapter::new());
    let layout = ui
        .open_working_state(asset, &ui.create_layout_document(asset).unwrap())
        .unwrap()
        .unwrap();
    let rename = SemanticActionRequest {
        request_id: ids.generate(),
        target: ui_editor::UiProjectAdapter::widget_reference(
            asset,
            ui_editor::UiProjectAdapter::initial_root(asset),
        ),
        operation: "ui.property_set".parse().unwrap(),
        arguments: [
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text("name".into()),
            ),
            (
                "ui.property_value".parse().unwrap(),
                SemanticValue::Text("Renamed".into()),
            ),
        ]
        .into(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let edit = layout.prepare_action(asset, 0, &rename).unwrap().unwrap();
    ui.validate_persisted_delta(asset, layout.schema(), &edit.delta)
        .unwrap();
    assert!(
        ui.validate_persisted_delta(asset, "qa.wrong.schema", &edit.delta)
            .is_err()
    );

    let target = blueprint_editor::node_semantic_ref(
        asset.into_raw(),
        blueprint_editor::GraphTarget::Definition {
            definition: owner,
            graph,
        },
        node,
    );
    for (operation, arguments) in [
        (
            "blueprint.node_move",
            [
                (
                    "blueprint.position_x".parse().unwrap(),
                    SemanticValue::Number(40.),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    SemanticValue::Number(50.),
                ),
            ]
            .into(),
        ),
        (
            "blueprint.property_set",
            [
                (
                    "blueprint.property_name".parse().unwrap(),
                    SemanticValue::Text("blueprint.title".into()),
                ),
                (
                    "blueprint.property_value".parse().unwrap(),
                    SemanticValue::Text("Current title".into()),
                ),
            ]
            .into(),
        ),
    ] {
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: target.clone(),
            operation: operation.parse().unwrap(),
            arguments,
            expected_revision: Some(0),
            dry_run: false,
        };
        let prepared = root.prepare_action(asset, 0, &request).unwrap().unwrap();
        // UI history requires an owning typed effect. A naked program delta
        // must not be admitted even though the other adapters embed that codec.
        assert!(
            ui.validate_persisted_delta(asset, layout.schema(), &prepared.delta)
                .is_err()
        );
        for adapter in &adapters {
            let schema = adapter.working_state_schema().unwrap();
            adapter
                .validate_persisted_delta(asset, schema, &prepared.delta)
                .unwrap_or_else(|error| {
                    panic!(
                        "current {operation} rejected by {}: {error:?}",
                        adapter.domain()
                    )
                });
            assert!(
                adapter
                    .validate_persisted_delta(asset, "qa.wrong.schema", &prepared.delta)
                    .is_err()
            );
        }
    }
}
