//! Opt-in Native property Pin identity regression using the real Provider.
//! Fresh Provider means same-process reconstruction, never a fresh OS process.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, fmt::Debug, io::Write, path::PathBuf, sync::Arc};

const ROOT: &str =
    "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1c-20261101/qa/pin-identity";
const PROFILE: &str = "qa.s1c.property-pin-identity.v1";
const LIMIT: usize = 32 * 1024 * 1024;

// The current trusted creation-template API seeds one current Program document.
// Subsequent author mutations exclusively use public Project Session Commands.
struct FormatTemplate;
impl ProjectCreationTemplate for FormatTemplate {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        vec![ProjectTemplateAsset {
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Graphs/PinIdentity.bp").unwrap(),
            display_name: "Pin identity".into(),
        }]
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if index != 0 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "Pin identity template supports exactly one asset",
            ));
        }
        let adapter = BlueprintProjectAdapter::new();
        let mut document = decode_program(&adapter.create_document(asset)?)?;
        let graph = document.main_graph;
        let node = NodeData::new(
            NamespacedIdGenerator::new(*asset.as_raw()).derive("s1c/format-node"),
            NodeTemplate::FormatText,
        );
        assert_eq!(node.format_text_arguments, 1);
        document
            .attachment
            .inline_definition_mut()
            .unwrap()
            .graphs
            .iter_mut()
            .find(|candidate| candidate.id == graph)
            .unwrap()
            .data
            .push_node(node, [240., 0.]);
        let bytes = encode_program(&document)?;
        adapter.validate_document(&bytes)?;
        Ok(bytes)
    }
}

struct Backend {
    directory: PathBuf,
}
impl Backend {
    fn new(case: &str) -> Self {
        std::fs::create_dir_all(ROOT).unwrap();
        let unique: ProjectCommandId = SystemIdGenerator.generate();
        let directory = PathBuf::from(ROOT).join(format!("{case}-{unique}"));
        // Refuse to replace any previous run, including failed reproductions.
        std::fs::create_dir(&directory).unwrap();
        let backend = Self { directory };
        backend.record("artifact_directory", &backend.directory);
        backend.record("process_id_same_process_only", &std::process::id());
        backend.record(
            "property_key_mapping",
            &(
                inspector_schema::Field::Arguments.key(),
                "blueprint.arguments",
            ),
        );
        backend
    }
    fn record(&self, label: &str, value: &impl Debug) {
        let line = format!("{label}: {value:#?}\n");
        print!("{line}");
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.directory.join("trace.txt"))
            .unwrap();
        file.write_all(line.as_bytes()).unwrap();
        file.flush().unwrap();
    }
    fn image(&self, name: &str, bytes: &[u8]) {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.directory.join(name))
            .unwrap();
        file.write_all(bytes).unwrap();
        file.flush().unwrap();
    }
    fn provider(&self) -> ProjectStoreProviderHandle {
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(FormatTemplate))
            .unwrap();
        provider
    }
    fn locator(&self) -> ProjectLocator {
        ProjectLocator::DesktopPath(self.directory.join("pin-identity.cell"))
    }
}

// Store only owned observations, not author-root/Session/Provider leases, across
// the fresh-Provider boundary. Saved is read through its exact public revision.
#[derive(Debug, PartialEq)]
struct Snapshot {
    bytes: Vec<u8>,
    author_revision: u64,
    dirty: bool,
    saved: ProjectSavedAuthorDocument,
    project_revision: ProjectRevision,
    cursor: ProjectEditCursor,
    history: ProjectHistoryState,
}
async fn snapshot(
    backend: &Backend,
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    stage: &str,
) -> Snapshot {
    let project_revision = session.current_project_revision().unwrap();
    let source = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: project_revision,
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let bytes = source.document.bytes.materialize(LIMIT).unwrap().to_vec();
    let saved = session
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: source.project,
                asset,
                revision: source
                    .saved_revision
                    .expect("template has a real Saved baseline"),
                expected_project_revision: project_revision,
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(saved.hash, db::BlobId::for_bytes(&saved.bytes));
    backend.record(
        stage,
        &(
            &source,
            db::BlobId::for_bytes(&bytes),
            &saved,
            session.edit_cursor().unwrap(),
            session.history_state().unwrap(),
        ),
    );
    backend.image(&format!("{stage}-author.bp"), &bytes);
    backend.image(&format!("{stage}-saved.bp"), &saved.bytes);
    Snapshot {
        bytes,
        author_revision: source.document.revision,
        dirty: source.document.dirty,
        saved,
        project_revision,
        cursor: session.edit_cursor().unwrap(),
        history: session.history_state().unwrap(),
    }
}

async fn execute(
    backend: &Backend,
    session: &ProjectSessionHandle,
    cid: ProjectCommandId,
    command: ProjectCommand,
    stage: &str,
) -> Result<ProjectSessionEditResult, ProjectSessionPortError> {
    backend.record(
        stage,
        &(
            cid,
            &command,
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
            session.history_state().unwrap(),
        ),
    );
    let result = session
        .accept_session_edit(
            cid,
            command,
            stage.into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await;
    // Includes the complete returned semantic Delta/Diff, diagnostics and history.
    backend.record("complete_command_result", &result);
    if let Ok(receipt) = &result {
        assert_eq!(receipt.command_id, cid);
    }
    result
}

async fn preserve(
    backend: &Backend,
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    before: &Snapshot,
) {
    let cid = SystemIdGenerator.generate();
    backend.record("preserve_request", &(cid, before));
    let plan = session
        .prepare_session_save_scoped_with_history(
            cid,
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "S1c property Pin identity Preserve".into(),
            before.project_revision,
            before.cursor,
        )
        .await
        .unwrap();
    let result = session.apply_prepared_session_save(plan).await;
    backend.record("preserve_result", &result);
    let result = result.unwrap();
    assert_eq!(result.command.command_id, cid);
    let after = snapshot(backend, session, asset, "after_preserve").await;
    if before.dirty {
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    } else {
        // Clean Save is evidence only when Validated with identical state/hash.
        assert_eq!(result.command.status, ProjectCommandStatus::Validated);
        assert_eq!(&after, before);
    }
    assert_eq!(after.bytes, before.bytes);
    assert_eq!(after.author_revision, before.author_revision);
    assert!(!after.dirty);
    assert_eq!(after.saved.bytes, before.bytes);
    assert_eq!(after.saved.hash, db::BlobId::for_bytes(&before.bytes));
    assert_eq!(after.cursor, before.cursor);
    assert_eq!(after.history, before.history);
}

fn format_node(document: &BlueprintProgramDocument) -> &NodeData {
    let mut nodes = document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|node| node.template == NodeTemplate::FormatText);
    let node = nodes
        .next()
        .expect("trusted fixture has a Format Text node");
    assert!(
        nodes.next().is_none(),
        "fixture must have exactly one Format Text"
    );
    node
}

fn added_pins(
    backend: &Backend,
    label: &str,
    baseline: &NodeData,
    grown: &NodeData,
) -> Vec<BlueprintPinId> {
    backend.record(label, grown);
    assert_eq!(grown.id, baseline.id);
    assert_eq!(grown.format_text_arguments, 2);
    assert_eq!(grown.pins.len(), baseline.pins.len() + 1);
    let added: Vec<_> = grown
        .pins
        .iter()
        .copied()
        .filter(|pin| !baseline.pins.contains(pin))
        .collect();
    let removed: Vec<_> = baseline
        .pins
        .iter()
        .copied()
        .filter(|pin| !grown.pins.contains(pin))
        .collect();
    backend.record(
        &format!("{label}_added_and_removed_Pin_IDs"),
        &(&added, &removed),
    );
    assert_eq!(added.len(), 1, "the real 1→2 transition adds one Pin");
    assert!(
        removed.is_empty(),
        "all surviving original Pin IDs must remain"
    );
    // Original Pins also retain their relative order when an argument is inserted.
    assert_eq!(
        grown
            .pins
            .iter()
            .copied()
            .filter(|pin| baseline.pins.contains(pin))
            .collect::<Vec<_>>(),
        baseline.pins
    );
    added
}

async fn identity_lifecycle(reopen: bool) {
    let backend = Backend::new(if reopen {
        "fresh-provider"
    } else {
        "hot-provider"
    });
    let provider = backend.provider();
    let create = ProjectLifecycleRequest::create_with_profile(
        ProjectCreateRequest {
            name: "S1c property Pin identity".into(),
            locator: Some(backend.locator()),
        },
        PROFILE.into(),
    );
    let cid = create.command_id;
    backend.record("create_lifecycle_request", &create);
    let created = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .execute(create)
        .await;
    assert_eq!(created.command_id, cid);
    let session = match created.outcome {
        ProjectLifecycleOutcome::Created(session) => session,
        ProjectLifecycleOutcome::Rejected(error)
        | ProjectLifecycleOutcome::Unknown(error)
        | ProjectLifecycleOutcome::CreatedNeedsOpen { error, .. } => {
            backend.record("create_lifecycle_error", &error);
            panic!("formal create did not return Created: {error:?}");
        }
        ProjectLifecycleOutcome::Migrated(_) => panic!("unexpected migration"),
    };
    assert_eq!(
        session.manifest().format_version,
        db::PROJECT_FORMAT_VERSION
    );
    let asset = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let baseline = snapshot(&backend, &session, asset, "baseline").await;
    let document = decode_program(&baseline.bytes).unwrap();
    let original = format_node(&document);
    assert_eq!(original.format_text_arguments, 1);
    backend.record("baseline_Node_and_Pin_IDs", original);
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: document.attachment.inline_definition().unwrap().id,
                graph: document.main_graph,
            },
            original.id,
        ),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text("blueprint.arguments".into()),
            ),
            (
                "blueprint.property_value".parse().unwrap(),
                SemanticValue::Number(2.),
            ),
        ]),
        expected_revision: Some(baseline.author_revision),
        dry_run: false,
    };
    backend.record("original_semantic_request", &request);
    let original_cid = SystemIdGenerator.generate();
    let first = execute(
        &backend,
        &session,
        original_cid,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: request.clone(),
        },
        "grow_Pin_A",
    )
    .await
    .unwrap();
    assert_eq!(first.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(first.from, baseline.cursor);
    assert_eq!(first.to.seq, baseline.cursor.seq + 1);
    let made = snapshot(&backend, &session, asset, "after_A").await;
    assert_eq!(made.author_revision, baseline.author_revision + 1);
    let made_document = decode_program(&made.bytes).unwrap();
    let pins_a = added_pins(
        &backend,
        "A_Node_and_Pin_IDs",
        original,
        format_node(&made_document),
    );
    let undo = execute(
        &backend,
        &session,
        SystemIdGenerator.generate(),
        ProjectCommand::Undo,
        "undo_A",
    )
    .await
    .unwrap();
    assert_eq!(undo.status, ProjectSessionEditStatus::AcceptedInSession);
    let undone = snapshot(&backend, &session, asset, "after_undo").await;
    assert_eq!(undone.bytes, baseline.bytes);
    assert_eq!(
        undone.author_revision, baseline.author_revision,
        "Undo must establish the exact original author revision premise"
    );
    preserve(&backend, &session, asset, &undone).await;
    let cursor = session.edit_cursor().unwrap();
    let flushed = session.flush_session_recovery().await;
    backend.record("recovery_flush", &flushed);
    assert_eq!(flushed.unwrap(), cursor.seq);
    let (session, _provider) = if reopen {
        drop(session);
        drop(provider);
        backend.record(
            "fresh_provider_boundary",
            &"all Session/Provider handles released; same OS process",
        );
        let provider = backend.provider();
        let session = provider
            .open_project(backend.locator(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        (session, provider)
    } else {
        (session, provider)
    };
    let current = snapshot(&backend, &session, asset, "before_retry").await;
    assert_eq!(current.bytes, baseline.bytes);
    assert_eq!(
        current.author_revision, baseline.author_revision,
        "reopen must preserve the exact original author revision; do not manufacture a stale request"
    );
    assert_eq!(request.expected_revision, Some(current.author_revision));
    let retry_cid = SystemIdGenerator.generate();
    assert_ne!(retry_cid, original_cid);
    // Clone the complete original request verbatim, including semantic request ID,
    // full target and expected author revision. Only the Project CID changes.
    let result = execute(
        &backend,
        &session,
        retry_cid,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: request.clone(),
        },
        "same_semantic_request_new_project_CID",
    )
    .await;
    let result = result.expect("new original Project CID/cursor must create a fresh property Pin");
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, current.cursor);
    assert_eq!(result.to.seq, current.cursor.seq + 1);
    let after = snapshot(&backend, &session, asset, "after_retry").await;
    assert_eq!(after.author_revision, current.author_revision + 1);
    assert_eq!(
        after.saved, current.saved,
        "session acceptance must not publish Saved"
    );
    let after_document = decode_program(&after.bytes).unwrap();
    let pins_b = added_pins(
        &backend,
        "B_Node_and_Pin_IDs",
        original,
        format_node(&after_document),
    );
    backend.record("accepted_Pin_A_and_Pin_B_differences", &(&pins_a, &pins_b));
    for pin in &pins_b {
        assert!(
            !pins_a.contains(pin),
            "new Project Command reused undone A PinId: {pin}"
        );
    }
    backend.record(
        "identity_gate",
        &"AcceptedInSession with fresh Pin B and preserved original Pins",
    );
}

#[test]
#[ignore = "Native opt-in; same-process fresh Provider, not fresh OS process"]
fn formal_property_pin_identity_after_undo_preserve_fresh_provider() {
    pollster::block_on(identity_lifecycle(true));
}

#[test]
#[ignore = "Native opt-in hot retired-Pin identity control using the real Provider"]
fn formal_property_pin_identity_after_undo_preserve_hot_provider() {
    pollster::block_on(identity_lifecycle(false));
}
