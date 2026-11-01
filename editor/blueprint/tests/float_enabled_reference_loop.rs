//! Float.enabled through formal Native creation, Project Commands, complete public
//! Diff and preserved history. Child reopen uses a new OS process; it does not
//! claim an empty OS disk cache or GUI/browser acceptance. The connected/routed
//! initial graph is an explicitly trusted creation seed, not sequential editing.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
const ROOT: &str = "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-enabled-20261101/qa/provider-enabled";
const PROFILE: &str = "qa.s1-enabled.float-enabled.v1";
const LIMIT: usize = 32 * 1024 * 1024;
struct EnabledSeed;
impl ProjectCreationTemplate for EnabledSeed {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        vec![ProjectTemplateAsset {
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Graphs/Enabled.bp").unwrap(),
            display_name: "Enabled".into(),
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
        assert_eq!(index, 0);
        let adapter = BlueprintProjectAdapter::new();
        let mut doc = decode_program(&adapter.create_document(asset)?).unwrap();
        let ids = NamespacedIdGenerator::new(asset.into_raw());
        let float = NodeData::new(ids.derive("enabled-float"), NodeTemplate::Float);
        let text = NodeData::new(ids.derive("enabled-text"), NodeTemplate::Text);
        let format = NodeData::new(ids.derive("enabled-format"), NodeTemplate::FormatText);
        let data = &mut doc.attachment.inline_definition_mut().unwrap().graphs[0].data;
        for (source, input) in [(&float, 1), (&text, 0)] {
            let edge = ConnectionData {
                from_node: source.id,
                from_pin: source.pins[0],
                to_node: format.id,
                to_pin: format.pins[input],
            };
            data.connections.push(edge.clone());
            let id = ids.derive(format!("route/{input}"));
            data.presentation.routes.insert(
                id,
                WireRoute {
                    id,
                    connection: edge,
                    points: vec![[-0., 12.5], [221., -0.]],
                    name: Some(format!("enabled route {input} \"字\"")),
                },
            );
        }
        data.push_node(float, [17.5, -31.25]);
        data.push_node(text, [-50., 140.]);
        data.push_node(format, [340., 10.]);
        let bytes = encode_program(&doc).unwrap();
        adapter.validate_document(&bytes)?;
        Ok(bytes)
    }
}
fn provider(directory: &Path) -> ProjectStoreProviderHandle {
    let store: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
    );
    store
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    store
        .register_creation_template(Arc::new(EnabledSeed))
        .unwrap();
    store
}
async fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}
fn raw(author: &ProjectAuthorDocument) -> Vec<u8> {
    author.document.bytes.materialize(LIMIT).unwrap().to_vec()
}
async fn saved(session: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
    let revision = session.current_catalog().unwrap().assets[&asset]
        .current_revision
        .unwrap();
    session
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                revision,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
}
async fn edit(session: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let result = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "Float enabled reference loop".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    result
}
async fn preserve(session: &ProjectSessionHandle, asset: db::AssetId, expected: &[u8]) {
    let plan = session
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "Float enabled Preserve".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let result = session.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(saved(session, asset).await, expected);
    assert_eq!(raw(&author(session, asset).await), expected);
    assert_eq!(
        session.flush_session_recovery().await.unwrap(),
        session.edit_cursor().unwrap().seq
    );
}
fn float_node(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::Float)
        .unwrap()
}
fn enabled_model(before: &[u8], enabled: bool) -> Vec<u8> {
    let mut doc = decode_program(before).unwrap();
    let graph = doc.main_graph;
    doc.attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.template == NodeTemplate::Float)
        .unwrap()
        .enabled = enabled;
    encode_program(&doc).unwrap()
}
fn snapshot(
    project: db::ProjectId,
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
) -> SemanticSnapshot {
    let mut value = BlueprintProjectAdapter::new()
        .query_snapshot_with_project(project, asset, bytes, revision)
        .unwrap();
    value.canonicalize();
    value
}
// This is the complete semantic graph oracle, before Project query adds
// alternate owning attachment/graph records. Keep all graph, node and Pin rows
// and relations; use the same public normalization as the production adapter.
fn graph_snapshot(asset: db::AssetId, bytes: &[u8], revision: u64) -> SemanticSnapshot {
    let doc = decode_program(bytes).unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let editor =
        BlueprintEditor::from_graph_data(definition.graph(doc.main_graph).unwrap()).unwrap();
    let registry = BlueprintNodeRegistry::new();
    let adapter = BlueprintSemanticAdapter::new_for_graph(
        asset.into_raw(),
        graph,
        revision,
        &editor,
        &registry,
    );
    // complete_snapshot is intentionally crate-private. Drain the immutable
    // public graph query to exhaustion and prove its full expected cardinality;
    // no single query page is accepted as an authoritative complete oracle.
    let data = definition.graph(doc.main_graph).unwrap();
    let expected_rows =
        1 + data.nodes.len() + data.nodes.iter().map(|node| node.pins.len()).sum::<usize>();
    let mut snapshot = SemanticSnapshot::new(adapter.domain(), revision);
    let mut cursor = None;
    loop {
        let page = adapter
            .snapshot(&SemanticQuery {
                cursor: cursor.clone(),
                limit: Some(4096),
                ..Default::default()
            })
            .unwrap();
        assert!(snapshot.nodes.len() + page.nodes.len() <= expected_rows);
        snapshot.nodes.extend(page.nodes);
        let next = page.next_cursor;
        if next.is_none() {
            break;
        }
        assert_ne!(next, cursor, "graph pagination must make progress");
        cursor = next;
    }
    assert_eq!(snapshot.nodes.len(), expected_rows);
    let refs: std::collections::BTreeSet<_> =
        snapshot.nodes.iter().map(|row| &row.reference).collect();
    assert_eq!(
        refs.len(),
        expected_rows,
        "all graph, node and Pin identities appear exactly once"
    );
    for row in &mut snapshot.nodes {
        behavior::normalize_graph_node(row);
    }
    snapshot.canonicalize();
    snapshot
}
fn assert_complete_enabled_diff(
    _project: db::ProjectId,
    asset: db::AssetId,
    before: &[u8],
    after: &[u8],
    diff: &SemanticDiff,
    from: u64,
    to: u64,
) {
    let old = graph_snapshot(asset, before, from);
    let new = graph_snapshot(asset, after, to);
    let old_doc = decode_program(before).unwrap();
    let new_doc = decode_program(after).unwrap();
    let target = GraphTarget::Definition {
        definition: old_doc.attachment.inline_definition().unwrap().id,
        graph: old_doc.main_graph,
    };
    let witness = SemanticChange::PropertyChanged {
        target: node_semantic_ref(asset.into_raw(), target, float_node(&old_doc).id),
        property: "behavior.node_enabled".parse().unwrap(),
        before: Some(SemanticValue::Text(
            serde_json::to_string(&float_node(&old_doc).enabled).unwrap(),
        )),
        after: Some(SemanticValue::Text(
            serde_json::to_string(&float_node(&new_doc).enabled).unwrap(),
        )),
    };
    assert_eq!(
        diff.changes
            .iter()
            .filter(|change| **change == witness)
            .count(),
        1,
        "author enabled witness must preserve exact target and before/after JSON strings"
    );
    let mut public = diff.clone();
    let records = public.changes.iter().filter(|change| matches!(change, SemanticChange::PropertyChanged { property, .. } if property.as_str() == "behavior.node_enabled")).count();
    assert_eq!(records, 1);
    public.changes.retain(|change| !matches!(change, SemanticChange::PropertyChanged { property, .. } if property.as_str() == "behavior.node_enabled"));
    let expected = diff_complete_snapshots(&old, &new).unwrap();
    assert_eq!(
        public, expected,
        "complete full-graph oracle must equal every public change"
    );
    assert_eq!(public.changes.len(), 3);
    let mut applied = old.nodes.clone();
    for change in &public.changes {
        match change {
            SemanticChange::NodeEnabledChanged {
                target,
                before,
                after,
            } => {
                let row = applied
                    .iter_mut()
                    .find(|node| &node.reference == target)
                    .unwrap();
                assert_eq!(row.state.enabled, *before);
                row.state.enabled = *after;
            }
            SemanticChange::PropertyChanged {
                target,
                property,
                before,
                after,
            } => {
                assert_eq!(property.as_str(), "blueprint.enabled");
                let row = applied
                    .iter_mut()
                    .find(|node| &node.reference == target)
                    .unwrap();
                let value = row.properties.get_mut(property).unwrap();
                assert_eq!(Some(&value.value), before.as_ref());
                value.value = after.as_ref().unwrap().clone();
            }
            _ => panic!("Enabled must preserve every other full row field and relation"),
        }
    }
    applied.sort_by(|a, b| a.reference.cmp(&b.reference));
    let mut wanted = new.nodes;
    wanted.sort_by(|a, b| a.reference.cmp(&b.reference));
    assert_eq!(applied, wanted);
    let mut only_enabled = old_doc.clone();
    let graph = only_enabled.main_graph;
    only_enabled
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.template == NodeTemplate::Float)
        .unwrap()
        .enabled = float_node(&new_doc).enabled;
    assert_eq!(
        encode_program(&only_enabled).unwrap(),
        after,
        "IDs, Pin order, node order, edges, routes and geometry all remain exact"
    );
}
async fn enabled(session: &ProjectSessionHandle, asset: db::AssetId, enabled: bool) -> Vec<u8> {
    let before = author(session, asset).await;
    let old_bytes = raw(&before);
    let doc = decode_program(&old_bytes).unwrap();
    let target = GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    };
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, float_node(&doc).id),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text("blueprint.enabled".into()),
            ),
            (
                "blueprint.property_value".parse().unwrap(),
                SemanticValue::Bool(enabled),
            ),
        ]),
        expected_revision: Some(before.document.revision),
        dry_run: false,
    };
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let result = edit(
        session,
        ProjectCommand::ApplySemanticAction { asset, request },
    )
    .await;
    let after = author(session, asset).await;
    let wanted = enabled_model(&old_bytes, enabled);
    assert_eq!(raw(&after), wanted);
    if float_node(&doc).enabled == enabled {
        assert_eq!(result.from, result.to);
        assert_eq!(result.changes.len(), 0);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
    } else {
        assert_eq!(result.to.seq, cursor.seq + 1);
        let changes: Vec<_> = result
            .changes
            .iter()
            .filter_map(|change| match change {
                ProjectChange::Semantic {
                    asset: owner,
                    diff,
                    before_author_revision,
                    after_author_revision,
                } if *owner == asset => Some((
                    diff,
                    before_author_revision.unwrap(),
                    after_author_revision.unwrap(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(changes.len(), 1);
        assert_complete_enabled_diff(
            session.manifest().project_id,
            asset,
            &old_bytes,
            &wanted,
            changes[0].0,
            changes[0].1,
            changes[0].2,
        );
    }
    wanted
}
async fn assert_author_and_query(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    expected: &[u8],
) {
    let current = author(session, asset).await;
    assert_eq!(raw(&current), expected);
    assert_eq!(session.access_mode().unwrap(), ProjectAccessMode::Writable);
    let schema = BlueprintProjectAdapter::new().operation_schema().unwrap();
    let mut wanted = snapshot(
        session.manifest().project_id,
        asset,
        expected,
        current.document.revision,
    );
    let status: SemanticName = if current.document.dirty {
        "project.dirty"
    } else {
        "project.clean"
    }
    .parse()
    .unwrap();
    for row in &mut wanted.nodes {
        // The fixture has a writable trusted-local lease. Project formally
        // decorates every row using the same independently read author dirty
        // bit and filters actions against the registered owning schema.
        row.state.status = Some(status.clone());
        row.affordances.retain(|action| {
            schema
                .operations
                .iter()
                .any(|op| op.action.operation == action.operation)
        });
    }
    let expected_rows = wanted.nodes.len();
    let mut rows = Vec::new();
    let mut cursor = None;
    loop {
        let mut request = ProjectDomainQuery::new(asset);
        request.query.limit = Some(2); // Exercise pagination, even for this small seed.
        request.query.cursor = cursor.clone();
        let query = session.query_domain(request).await.unwrap();
        assert_eq!(query.project, current.project);
        assert_eq!(query.asset, asset);
        assert_eq!(query.project_revision, current.project_revision);
        assert_eq!(query.document_revision, current.document.revision);
        assert_eq!(query.dirty, current.document.dirty);
        assert!(
            !query.read_only,
            "trusted-local writable author lease must remain writable"
        );
        assert_eq!(query.schema, schema);
        assert!(rows.len() + query.snapshot.nodes.len() <= expected_rows);
        rows.extend(query.snapshot.nodes);
        let next = query.snapshot.next_cursor;
        if next.is_none() {
            break;
        }
        assert_ne!(next, cursor, "Project query pagination must advance");
        cursor = next;
    }
    assert_eq!(rows.len(), expected_rows);
    let refs: std::collections::BTreeSet<_> = rows.iter().map(|row| &row.reference).collect();
    assert_eq!(refs.len(), expected_rows);
    rows.sort_by(|a, b| a.reference.cmp(&b.reference));
    wanted.nodes.sort_by(|a, b| a.reference.cmp(&b.reference));
    assert_eq!(rows, wanted.nodes);
}
async fn parent_lifecycle(directory: &Path) {
    let store = provider(directory);
    let locator = ProjectLocator::DesktopPath(directory.join("enabled.cell"));
    let result = ProjectLifecycleCommands::trusted_local(store.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Float enabled process loop".into(),
                locator: Some(locator),
            },
            PROFILE.into(),
        ))
        .await;
    let session = match result.outcome {
        ProjectLifecycleOutcome::Created(session) => session,
        _ => panic!("formal creation did not return Created"),
    };
    let asset = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let baseline = raw(&author(&session, asset).await);
    let doc = decode_program(&baseline).unwrap();
    assert_eq!(
        doc.attachment
            .inline_definition()
            .unwrap()
            .graph(doc.main_graph)
            .unwrap()
            .presentation
            .routes
            .len(),
        2
    );
    assert_eq!(saved(&session, asset).await, baseline);
    let renamed = enabled(&session, asset, false).await;
    assert_eq!(
        saved(&session, asset).await,
        baseline,
        "confirmed author edit does not overwrite Saved"
    );
    let undo = edit(&session, ProjectCommand::Undo).await;
    assert_author_and_query(&session, asset, &baseline).await;
    let redo = edit(&session, ProjectCommand::Redo).await;
    assert_author_and_query(&session, asset, &renamed).await;
    for (result, before, after) in [(&undo, &renamed, &baseline), (&redo, &baseline, &renamed)] {
        let found: Vec<_> = result
            .changes
            .iter()
            .filter_map(|c| match c {
                ProjectChange::Semantic {
                    asset: owner,
                    diff,
                    before_author_revision,
                    after_author_revision,
                } if *owner == asset => Some((
                    diff,
                    before_author_revision.unwrap(),
                    after_author_revision.unwrap(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(found.len(), 1);
        assert_complete_enabled_diff(
            session.manifest().project_id,
            asset,
            before,
            after,
            found[0].0,
            found[0].1,
            found[0].2,
        );
    }
    enabled(&session, asset, false).await;
    preserve(&session, asset, &renamed).await;
    let handoff = serde_json::json!({"parent_pid":std::process::id(), "asset":asset, "baseline":baseline, "renamed":renamed, "cursor":session.edit_cursor().unwrap(), "history":session.history_state().unwrap()});
    std::fs::write(
        directory.join("handoff.json"),
        serde_json::to_vec_pretty(&handoff).unwrap(),
    )
    .unwrap();
    drop(session);
    drop(store);
}
async fn child_lifecycle(directory: &Path) {
    let handoff: serde_json::Value =
        serde_json::from_slice(&std::fs::read(directory.join("handoff.json")).unwrap()).unwrap();
    assert_ne!(
        handoff["parent_pid"].as_u64().unwrap(),
        u64::from(std::process::id())
    );
    let asset: db::AssetId = serde_json::from_value(handoff["asset"].clone()).unwrap();
    let baseline: Vec<u8> = serde_json::from_value(handoff["baseline"].clone()).unwrap();
    let renamed: Vec<u8> = serde_json::from_value(handoff["renamed"].clone()).unwrap();
    let store = provider(directory);
    let session = store
        .open_project(
            ProjectLocator::DesktopPath(directory.join("enabled.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    assert_eq!(
        session.edit_cursor().unwrap(),
        serde_json::from_value::<ProjectEditCursor>(handoff["cursor"].clone()).unwrap()
    );
    assert_eq!(
        session.history_state().unwrap(),
        serde_json::from_value::<ProjectHistoryState>(handoff["history"].clone()).unwrap()
    );
    assert_author_and_query(&session, asset, &renamed).await;
    assert_eq!(saved(&session, asset).await, renamed);
    edit(&session, ProjectCommand::Undo).await;
    assert_author_and_query(&session, asset, &baseline).await;
    edit(&session, ProjectCommand::Redo).await;
    assert_author_and_query(&session, asset, &renamed).await;
    let continued = enabled(&session, asset, true).await;
    preserve(&session, asset, &continued).await;
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    drop(session);
    drop(store);
    let store = provider(directory);
    let session = store
        .open_project(
            ProjectLocator::DesktopPath(directory.join("enabled.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
    assert_author_and_query(&session, asset, &continued).await;
    assert_eq!(saved(&session, asset).await, continued);
    std::fs::write(directory.join("child-proof.json"), serde_json::to_vec_pretty(&serde_json::json!({"parent_pid":handoff["parent_pid"],"child_pid":std::process::id(),"asset":asset,"cursor":cursor,"history":history,"final_document":continued})).unwrap()).unwrap();
}
#[test]
#[ignore = "opt-in true new-process formal Native Provider Float.enabled lifecycle"]
fn float_enabled_provider_save_new_process_and_continue_editing() {
    std::fs::create_dir_all(ROOT).unwrap();
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let directory = PathBuf::from(ROOT).join(id.to_string());
    std::fs::create_dir(&directory).unwrap();
    println!("ENABLED_PROVIDER_ARTIFACT {}", directory.display());
    pollster::block_on(parent_lifecycle(&directory));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "float_enabled_native_provider_child",
            "--nocapture",
        ])
        .env("CELL_FLOAT_ENABLED_CHILD_DIR", &directory)
        .output()
        .unwrap();
    std::fs::write(directory.join("child.stdout.log"), &output.stdout).unwrap();
    std::fs::write(directory.join("child.stderr.log"), &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "new process failed: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let proof: serde_json::Value =
        serde_json::from_slice(&std::fs::read(directory.join("child-proof.json")).unwrap())
            .unwrap();
    assert_ne!(proof["parent_pid"], proof["child_pid"]);
    println!(
        "ENABLED_PROVIDER_NEW_PID parent={} child={} asset={} cursor={} history={}",
        proof["parent_pid"], proof["child_pid"], proof["asset"], proof["cursor"], proof["history"]
    );
}
#[test]
#[ignore = "subprocess entry; parent test supplies task-owned fixture path"]
fn float_enabled_native_provider_child() {
    let Some(directory) = std::env::var_os("CELL_FLOAT_ENABLED_CHILD_DIR") else {
        return;
    };
    let directory = PathBuf::from(directory);
    assert!(
        directory.starts_with(ROOT),
        "child may only use this task's artifacts"
    );
    pollster::block_on(child_lifecycle(&directory));
}
