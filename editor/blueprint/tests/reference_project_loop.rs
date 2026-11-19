//! Real Provider/ProjectLifecycle create and reference-history acceptance.
//! A backend reopen is not a process/browser cold start. These same two logical
//! cases must execute on Native and Chrome; compilation alone is not acceptance.
#![cfg(feature = "memory-first-authoring")]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

const PROFILE: &str = "qa.reference-blueprint-pair.v1";
const LIMIT: usize = 32 * 1024 * 1024;
const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025";
static CASE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new(case: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let parent = std::path::Path::new(ROOT).join("p3-new-format/loop-tests");
            std::fs::create_dir_all(&parent).unwrap();
            let unique: ProjectCommandId = SystemIdGenerator.generate();
            let directory = parent.join(format!("{case}-{unique}"));
            std::fs::create_dir(&directory).unwrap();
            println!("reference loop task-owned Fs root={}", directory.display());
            Self { directory }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = case;
            println!("reference loop real WebProvider/IDB; use isolated QA profile/origin");
            Self {}
        }
    }
    async fn provider(&self) -> (ProjectStoreProviderHandle, Arc<BlueprintProjectAdapter>) {
        #[cfg(not(target_arch = "wasm32"))]
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        #[cfg(target_arch = "wasm32")]
        let provider: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        // The oracle borrows this exact instance only after formal creation
        // prepares its immutable environment under the owning Project budget.
        // Every provider call allocates a fresh adapter, including each reopen.
        let adapter = Arc::new(BlueprintProjectAdapter::new());
        provider
            .register_domain_adapters(vec![adapter.clone()])
            .unwrap();
        provider
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    vec![
                        ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new("Graphs/A.bp").unwrap(),
                            display_name: "Owner A".into(),
                        },
                        ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new("Graphs/B.bp").unwrap(),
                            display_name: "Owner B".into(),
                        },
                    ],
                )
                .unwrap(),
            ))
            .unwrap();
        (provider, adapter)
    }
    fn request(&self, name: &str) -> ProjectCreateRequest {
        ProjectCreateRequest {
            name: name.into(),
            #[cfg(not(target_arch = "wasm32"))]
            locator: Some(ProjectLocator::DesktopPath(
                self.directory.join("created.cell"),
            )),
            #[cfg(target_arch = "wasm32")]
            locator: None,
        }
    }
    fn locator(&self, project: db::ProjectId) -> ProjectLocator {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = project;
            ProjectLocator::DesktopPath(self.directory.join("created.cell"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            ProjectLocator::BrowserProject(project)
        }
    }
}

async fn create(
    backend: &Backend,
    provider: &ProjectStoreProviderHandle,
    pair: bool,
) -> ProjectSessionHandle {
    let request = backend.request(if pair {
        "Reference pair"
    } else {
        "Reference empty"
    });
    let request = if pair {
        ProjectLifecycleRequest::create_with_profile(request, PROFILE.into())
    } else {
        ProjectLifecycleRequest::create(request)
    };
    let cid = request.command_id;
    let result = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .execute(request)
        .await;
    assert_eq!(result.command_id, cid);
    match result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            assert_eq!(session.manifest().format, db::PROJECT_FORMAT);
            assert_eq!(
                session.manifest().format_version,
                db::PROJECT_FORMAT_VERSION
            );
            session
        }
        _ => panic!("formal create did not return Created; no legacy/toy fallback"),
    }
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
async fn saved(session: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
    let revision = session.current_catalog().unwrap().assets[&asset]
        .current_revision
        .expect("formally created owner has a saved baseline");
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
fn bytes(document: &ProjectAuthorDocument) -> Vec<u8> {
    document.document.bytes.materialize(LIMIT).unwrap().to_vec()
}

#[derive(Debug, PartialEq)]
struct OtherOwner {
    canonical_body: Vec<u8>,
    domain: String,
    author_revision: u64,
    dirty: bool,
    asset_metadata: db::AssetRecord,
    selected_saved: Option<db::AssetRevisionId>,
    references: Vec<ProjectDomainAssetReference>,
}
async fn other_owners(
    session: &ProjectSessionHandle,
    target: db::AssetId,
) -> BTreeMap<db::AssetId, OtherOwner> {
    let catalog = session.current_catalog().unwrap();
    let mut result = BTreeMap::new();
    for (id, asset) in &catalog.assets {
        if *id == target {
            continue;
        }
        // This fixture contains only the two formally created Blueprint owners.
        assert_eq!(asset.kind, db::AssetKind::Blueprint);
        let read = author(session, *id).await;
        let raw = bytes(&read);
        let canonical = encode_program(&decode_program(&raw).unwrap()).unwrap();
        assert_eq!(
            raw, canonical,
            "non-target owner remains canonical, not normalized for comparison"
        );
        result.insert(
            *id,
            OtherOwner {
                canonical_body: raw,
                domain: read.document.domain,
                author_revision: read.document.revision,
                dirty: read.document.dirty,
                asset_metadata: asset.clone(),
                selected_saved: read.saved_revision,
                references: read.references,
            },
        );
    }
    result
}

fn replace_presentation(
    model: &mut BlueprintProgramDocument,
    node: NodeId,
    presentation: NodePresentation,
) {
    let graph = model.main_graph;
    let data = &mut model
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    *data.presentation.nodes.get_mut(&node).unwrap() = presentation;
}

fn expected_sparse_move(
    target: &SemanticRef,
    before: &NodePresentation,
    after: &NodePresentation,
) -> SemanticDiff {
    let mut changes = Vec::new();
    for (property, old, new) in [
        (
            "blueprint.position_x",
            before.position[0],
            after.position[0],
        ),
        (
            "blueprint.position_y",
            before.position[1],
            after.position[1],
        ),
    ] {
        if old.to_bits() != new.to_bits() {
            changes.push(SemanticChange::PropertyChanged {
                target: target.clone(),
                property: property.parse().unwrap(),
                before: Some(SemanticValue::Number(f64::from(old))),
                after: Some(SemanticValue::Number(f64::from(new))),
            });
        }
    }
    if serde_json::to_vec(before).unwrap() != serde_json::to_vec(after).unwrap() {
        changes.push(SemanticChange::PropertyChanged {
            target: target.clone(),
            property: "behavior.node_presentation".parse().unwrap(),
            before: Some(SemanticValue::Text(serde_json::to_string(before).unwrap())),
            after: Some(SemanticValue::Text(serde_json::to_string(after).unwrap())),
        });
    }
    SemanticDiff { changes }
}

fn assert_exact_query_projection(
    adapter: &BlueprintProjectAdapter,
    view: &ProjectDomainView,
    read: &ProjectAuthorDocument,
    raw: &[u8],
    schema: &ProjectDomainSchema,
) {
    assert_eq!(view.project, read.project);
    assert_eq!(view.asset, read.asset);
    assert_eq!(view.project_revision, read.project_revision);
    assert_eq!(view.document_revision, read.document.revision);
    assert_eq!(view.dirty, read.document.dirty);
    assert!(
        !view.read_only,
        "trusted writable fixture expectation, not an independent authorization proof"
    );
    assert!(view.snapshot.scope.is_none());
    assert!(view.snapshot.next_cursor.is_none());
    assert_eq!(&view.schema, schema);
    // This is deliberately the public bounded query projection, not an author
    // Diff oracle. Its aggregate records/byte summaries are regenerated from
    // complete independently checked model bytes. Compare every node field,
    // relation and affordance; do not discard NodeUpdated or unknown changes.
    // Reusing the production query here proves projection/byte-wrapper
    // consistency only. It is not an independent permission-policy proof.
    let mut expected = adapter
        .query_snapshot_with_project(read.project, read.asset, raw, read.document.revision)
        .unwrap();
    for node in &mut expected.nodes {
        node.state.status = Some(
            if read.document.dirty {
                "project.dirty"
            } else {
                "project.clean"
            }
            .parse()
            .unwrap(),
        );
        node.affordances.retain(|action| {
            schema
                .operations
                .iter()
                .any(|operation| operation.action.operation == action.operation)
        });
    }
    assert_eq!(
        view.snapshot, expected,
        "exact bounded query/model+Core metadata projection"
    );
}

async fn edit_move(
    session: &ProjectSessionHandle,
    adapter: &BlueprintProjectAdapter,
    asset: db::AssetId,
    position: [f64; 2],
) -> ProjectSessionEditResult {
    let before = session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    assert!(before.snapshot.next_cursor.is_none());
    let original = author(session, asset).await;
    let catalog_before = session.current_catalog().unwrap();
    // Capture the other owner immediately before EACH edit, not only after the
    // later B edit has had a chance to hide an earlier cross-owner mutation.
    // These full body reads and canonical encodes are outside the hot window.
    let other_before = other_owners(session, asset).await;
    let original_bytes = bytes(&original);
    let doc = decode_program(&original_bytes).unwrap();
    assert_exact_query_projection(adapter, &before, &original, &original_bytes, &before.schema);
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let node = definition.graph(doc.main_graph).unwrap().nodes[0].id;
    let old_presentation =
        definition.graph(doc.main_graph).unwrap().presentation.nodes[&node].clone();
    let mut requested_presentation = old_presentation.clone();
    requested_presentation.position = [position[0] as f32, position[1] as f32];
    // Independent whole-model oracle: the only mutation permitted by this
    // request is this exact owning node's presentation position. No reducer or
    // effect builder is used to manufacture the expected after document.
    let mut requested_model = doc.clone();
    replace_presentation(&mut requested_model, node, requested_presentation.clone());
    let requested_bytes = encode_program(&requested_model).unwrap();
    let target = graph_semantic_ref(asset.into_raw(), graph);
    let node_ref = node_semantic_ref(asset.into_raw(), graph, node);
    assert_eq!(
        target.identity,
        before
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference == target)
            .unwrap()
            .reference
            .identity
    );
    let cid = SystemIdGenerator.generate();
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target,
        operation: "blueprint.nodes_move".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.nodes".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Reference(Box::new(node_ref.clone()))]),
            ),
            (
                "blueprint.positions".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::List(
                    position.into_iter().map(SemanticValue::Number).collect(),
                )]),
            ),
        ]),
        expected_revision: Some(before.document_revision),
        dry_run: false,
    };
    let from = session.edit_cursor().unwrap();
    let capture = BlueprintCodecWorkCapture::start();
    let result = session
        .accept_session_edit(
            cid,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: request.clone(),
            },
            "real public nodes_move".into(),
            session.current_project_revision().unwrap(),
            from,
        )
        .await
        .unwrap();
    let work = capture.snapshot();
    capture.stop();
    assert_eq!(work.document_encodes, 0, "no hot body encode");
    assert_eq!(work.typed_encode_attempts, 0, "no hot typed encode");
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, from);
    assert_eq!(result.to.seq, from.seq + 1);
    let after = session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    assert!(after.snapshot.next_cursor.is_none());
    let current = author(session, asset).await;
    assert!(
        current.document.dirty,
        "the actual authoritative author image must be dirty"
    );
    assert_eq!(
        other_owners(session, asset).await,
        other_before,
        "each scalar edit preserves every non-target owner's body/domain/revision/dirty/metadata/pin/refs"
    );
    assert_eq!(
        current.saved_revision, original.saved_revision,
        "scalar author edit cannot replace the selected Saved pin"
    );
    let catalog_after = session.current_catalog().unwrap();
    assert!(catalog_after.updated_at >= catalog_before.updated_at);
    let mut old_catalog = serde_json::to_value(&catalog_before).unwrap();
    let mut new_catalog = serde_json::to_value(&catalog_after).unwrap();
    // Only the documented monotone global transition timestamp may advance;
    // asset metadata, revision retention, dependencies, identity and ordering
    // remain a complete exact comparison, not an affordance/property filter.
    assert!(
        old_catalog
            .as_object_mut()
            .unwrap()
            .remove("updated_at")
            .is_some()
    );
    assert!(
        new_catalog
            .as_object_mut()
            .unwrap()
            .remove("updated_at")
            .is_some()
    );
    assert_eq!(
        new_catalog, old_catalog,
        "no unreported Catalog mutation during scalar edit"
    );
    let current_bytes = bytes(&current);
    assert_eq!(
        current_bytes, requested_bytes,
        "whole canonical Program equals before plus ONLY the requested position"
    );
    let moved = decode_program(&current_bytes).unwrap();
    assert_exact_query_projection(adapter, &after, &current, &requested_bytes, &before.schema);
    assert_eq!(after.document_revision, before.document_revision + 1);
    let actual: Vec<_> = result
        .changes
        .iter()
        .filter_map(|change| match change {
            ProjectChange::Semantic {
                asset: owner, diff, ..
            } if *owner == asset => Some(diff),
            _ => None,
        })
        .collect();
    let forward = expected_sparse_move(&node_ref, &old_presentation, &requested_presentation);
    let inverse = expected_sparse_move(&node_ref, &requested_presentation, &old_presentation);
    assert_eq!(
        actual,
        vec![&forward],
        "complete P0 sparse persistent Diff, no extra/omitted field"
    );
    assert_eq!(
        result.changes.len(),
        2,
        "one complete Semantic edge plus one WorkingCopyChanged"
    );
    assert!(
        result.changes.iter().any(|change| matches!(change,
        ProjectChange::Semantic { asset: owner, before_author_revision: Some(old),
            after_author_revision: Some(new), .. }
        if *owner == asset && *old == before.document_revision && *new == after.document_revision))
    );
    assert!(result.changes.iter().any(|change| matches!(change,
        ProjectChange::WorkingCopyChanged { asset: owner, dirty: true } if *owner == asset)));
    // Replay the ACTUAL presentation witness into the complete before/after
    // models in both directions. Unknown fields, declarations, bindings, refs,
    // ordering or extra body edits cannot hide behind a filtered query Diff.
    let (actual_old, actual_new) = actual[0]
        .changes
        .iter()
        .find_map(|change| match change {
            SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(SemanticValue::Text(old)),
                after: Some(SemanticValue::Text(new)),
            } if target == &node_ref && property.as_str() == "behavior.node_presentation" => {
                Some((
                    serde_json::from_str::<NodePresentation>(old).unwrap(),
                    serde_json::from_str::<NodePresentation>(new).unwrap(),
                ))
            }
            _ => None,
        })
        .unwrap();
    let mut replay = doc.clone();
    replace_presentation(&mut replay, node, actual_new);
    assert_eq!(encode_program(&replay).unwrap(), current_bytes);
    let mut rewind = moved.clone();
    replace_presentation(&mut rewind, node, actual_old);
    assert_eq!(encode_program(&rewind).unwrap(), original_bytes);
    // A genuinely cold domain root independently re-prepares the same public
    // semantic request. It supplements, never replaces, the whole-model oracle.
    // Only its immutable, already budgeted environment is shared; this root
    // is newly opened from the complete original body, not the live author root.
    let cold = adapter
        .open_working_state(asset, &original_bytes)
        .unwrap()
        .unwrap();
    let prepared = cold
        .prepare_action(asset, before.document_revision, &request)
        .unwrap()
        .unwrap();
    assert_eq!(prepared.diff, forward);
    assert_eq!(prepared.reverse_diff, inverse);
    let cold_after = cold.transition(&prepared.delta, false).unwrap();
    assert_eq!(cold_after.encode(), current_bytes);
    assert_eq!(
        cold_after
            .transition(&prepared.delta, true)
            .unwrap()
            .encode(),
        original_bytes
    );
    assert_eq!(
        moved
            .attachment
            .inline_definition()
            .unwrap()
            .graph(doc.main_graph)
            .unwrap()
            .presentation
            .nodes[&node]
            .position,
        [position[0] as f32, position[1] as f32]
    );
    result
}

async fn history(session: &ProjectSessionHandle, undo: bool) -> ProjectSessionEditResult {
    let cid = SystemIdGenerator.generate();
    let result = session
        .accept_session_edit(
            cid,
            if undo {
                ProjectCommand::Undo
            } else {
                ProjectCommand::Redo
            },
            "real public history".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    result
}

async fn preserve_owner(session: &ProjectSessionHandle, asset: db::AssetId) {
    let cid = SystemIdGenerator.generate();
    let cursor = session.edit_cursor().unwrap();
    let revision = session.current_project_revision().unwrap();
    let plan = session
        .prepare_session_save_scoped_with_history(
            cid,
            ProjectSessionSaveScope::Document(asset),
            ProjectSessionSaveHistory::Preserve,
            "real owner Preserve".into(),
            revision,
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(plan.scope(), ProjectSessionSaveScope::Document(asset));
    assert_eq!(plan.history_policy(), ProjectSessionSaveHistory::Preserve);
    assert_eq!(plan.expected_edit(), cursor);
    assert_eq!(plan.expected_published_revision(), revision);
    let result = session.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(result.command.command_id, cid);
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
}

#[derive(Debug, PartialEq)]
struct Observation {
    catalog: serde_json::Value,
    history: ProjectHistoryState,
    cursor: ProjectEditCursor,
    // Only test oracles: complete reads at explicit projection boundaries,
    // never another producer/reducer or an author-body cache used for writes.
    author: BTreeMap<db::AssetId, (Vec<u8>, u64, bool, Option<db::AssetRevisionId>)>,
    saved: BTreeMap<db::AssetId, Vec<u8>>,
}
async fn observe(session: &ProjectSessionHandle, owners: [db::AssetId; 2]) -> Observation {
    let mut docs = BTreeMap::new();
    let mut saved_docs = BTreeMap::new();
    for asset in owners {
        let read = author(session, asset).await;
        docs.insert(
            asset,
            (
                bytes(&read),
                read.document.revision,
                read.document.dirty,
                read.saved_revision,
            ),
        );
        saved_docs.insert(asset, saved(session, asset).await);
    }
    Observation {
        catalog: serde_json::to_value(session.current_catalog().unwrap()).unwrap(),
        history: session.history_state().unwrap(),
        cursor: session.edit_cursor().unwrap(),
        author: docs,
        saved: saved_docs,
    }
}

async fn empty_loop() {
    let backend = Backend::new("empty");
    let (provider, _) = backend.provider().await;
    let session = create(&backend, &provider, false).await;
    let project = session.manifest().project_id;
    assert!(session.current_catalog().unwrap().assets.is_empty());
    assert_eq!(session.history_state().unwrap().undo_len, 0);
    drop(session);
    drop(provider);
    let (provider, _) = backend.provider().await;
    let session = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(session.manifest().project_id, project);
    assert!(session.current_catalog().unwrap().assets.is_empty());
    assert_eq!(session.history_state().unwrap().undo_len, 0);
}

async fn pair_loop() {
    let backend = Backend::new("pair");
    let (provider, adapter) = backend.provider().await;
    let session = create(&backend, &provider, true).await;
    let project = session.manifest().project_id;
    let catalog = session.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 2);
    let owner = |path: &str| {
        catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == path)
            .unwrap()
            .id
    };
    let a = owner("Graphs/A.bp");
    let b = owner("Graphs/B.bp");
    assert_ne!(a, b);
    let saved_a = saved(&session, a).await;
    let saved_b = saved(&session, b).await;
    let a_doc = decode_program(&saved_a).unwrap();
    let b_doc = decode_program(&saved_b).unwrap();
    assert_ne!(a_doc.main_graph, b_doc.main_graph);
    assert_ne!(
        a_doc.attachment.inline_definition().unwrap().id,
        b_doc.attachment.inline_definition().unwrap().id
    );
    edit_move(&session, adapter.as_ref(), a, [96., 48.]).await;
    edit_move(&session, adapter.as_ref(), b, [160., 80.]).await;
    let a_before_drop = bytes(&author(&session, a).await);
    let b_before_drop = bytes(&author(&session, b).await);
    let history_before_drop = session.history_state().unwrap();
    let cursor = session.edit_cursor().unwrap();
    assert_eq!(session.flush_session_recovery().await.unwrap(), cursor.seq);
    assert_eq!(
        session.current_catalog().unwrap().assets[&a].current_revision,
        catalog.assets[&a].current_revision
    );
    assert_eq!(saved(&session, a).await, saved_a);
    assert_eq!(saved(&session, b).await, saved_b);
    drop(session);
    drop(adapter);
    drop(provider); // release every real writer/registry owner, no Save or Discard
    let (provider, _) = backend.provider().await;
    let session = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(bytes(&author(&session, a).await), a_before_drop);
    assert_eq!(bytes(&author(&session, b).await), b_before_drop);
    assert_eq!(saved(&session, a).await, saved_a);
    assert_eq!(saved(&session, b).await, saved_b);
    assert_eq!(session.history_state().unwrap(), history_before_drop);
    assert!(author(&session, a).await.document.dirty);
    assert!(author(&session, b).await.document.dirty);
    history(&session, true).await;
    assert_eq!(bytes(&author(&session, b).await), saved_b);
    history(&session, false).await;
    assert_eq!(bytes(&author(&session, b).await), b_before_drop);
    let checkpoint = session
        .save_document_session_edits(
            SystemIdGenerator.generate(),
            a,
            "checkpoint A".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(checkpoint.command.status, ProjectCommandStatus::Applied);
    let manual_a_revision = session.current_catalog().unwrap().assets[&a].current_revision;
    assert!(!author(&session, a).await.document.dirty);
    assert!(author(&session, b).await.document.dirty);
    assert_eq!(saved(&session, b).await, saved_b);
    history(&session, true).await; // UndoSave A, not the preceding scalar edit
    assert_eq!(bytes(&author(&session, a).await), a_before_drop);
    assert!(author(&session, a).await.document.dirty);
    let b_before_a_preserve = author(&session, b).await;
    let b_metadata = session.current_catalog().unwrap().assets[&b].clone();
    let history_before_preserve = session.history_state().unwrap();
    preserve_owner(&session, a).await;
    assert_eq!(
        session.history_state().unwrap(),
        history_before_preserve,
        "scoped Preserve must not append checkpoint or clear RedoSave A"
    );
    assert_eq!(
        session.current_catalog().unwrap().assets[&b],
        b_metadata,
        "saving A cannot overwrite B's current pin or metadata"
    );
    let b_after_a_preserve = author(&session, b).await;
    assert_eq!(bytes(&b_after_a_preserve), bytes(&b_before_a_preserve));
    assert_eq!(
        b_after_a_preserve.document.revision,
        b_before_a_preserve.document.revision
    );
    assert_eq!(
        b_after_a_preserve.document.dirty,
        b_before_a_preserve.document.dirty
    );
    assert_eq!(
        b_after_a_preserve.saved_revision,
        b_before_a_preserve.saved_revision
    );
    assert!(b_after_a_preserve.document.dirty);
    assert!(!author(&session, a).await.document.dirty);
    assert_eq!(saved(&session, b).await, saved_b);
    preserve_owner(&session, b).await;
    let saved_b_revision = session.current_catalog().unwrap().assets[&b].current_revision;
    let b_before_redo = author(&session, b).await;
    let b_before_redo_metadata = session.current_catalog().unwrap().assets[&b].clone();
    assert_eq!(session.history_state().unwrap(), history_before_preserve);
    history(&session, false).await; // original manual Save A checkpoint
    assert_eq!(
        session.current_catalog().unwrap().assets[&a].current_revision,
        manual_a_revision,
        "RedoSave A restores its original selected pin"
    );
    assert_eq!(
        session.current_catalog().unwrap().assets[&b].current_revision,
        saved_b_revision
    );
    assert_eq!(
        session.current_catalog().unwrap().assets[&b],
        b_before_redo_metadata
    );
    let b_after_redo = author(&session, b).await;
    assert_eq!(bytes(&b_after_redo), bytes(&b_before_redo));
    assert_eq!(
        b_after_redo.document.revision,
        b_before_redo.document.revision
    );
    assert_eq!(b_after_redo.document.dirty, b_before_redo.document.dirty);
    assert_eq!(b_after_redo.saved_revision, b_before_redo.saved_revision);
    assert_eq!(bytes(&author(&session, a).await), a_before_drop);
    assert_eq!(bytes(&author(&session, b).await), b_before_drop);
    assert_eq!(saved(&session, a).await, a_before_drop);
    assert_eq!(saved(&session, b).await, b_before_drop);
    assert!(!session.has_unsaved_author_changes().unwrap());
    let expected = observe(&session, [a, b]).await;
    assert_eq!(
        session.flush_session_recovery().await.unwrap(),
        expected.cursor.seq
    );
    drop(b_before_a_preserve);
    drop(b_after_a_preserve);
    drop(b_before_redo);
    drop(b_after_redo);
    drop(session);
    drop(provider);
    let (provider, _) = backend.provider().await;
    let reopened = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(reopened.manifest().project_id, project);
    assert_eq!(
        observe(&reopened, [a, b]).await,
        expected,
        "second fresh Provider preserves full bodies, pins, ID/order, history and cursor"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_empty_create_and_fresh_provider_reopen() {
    let _serial = CASE_LOCK.lock().unwrap();
    pollster::block_on(empty_loop());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn formal_empty_create_and_fresh_provider_reopen() {
    empty_loop().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_pair_reference_project_full_loop() {
    let _serial = CASE_LOCK.lock().unwrap();
    pollster::block_on(pair_loop());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn formal_pair_reference_project_full_loop() {
    pair_loop().await;
}

// R1a actual long-sequence tests. Read-only CAS audit is an independent oracle;
// the Session remains the sole writer and history authority.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LongRef {
    role: String,
    version: u32,
    project: db::ProjectId,
    digest: db::BlobId,
    length: u64,
}
struct LongAudit {
    project: db::ProjectId,
    #[cfg(not(target_arch = "wasm32"))]
    storage: cell_storage::DesktopFsStorage,
    #[cfg(target_arch = "wasm32")]
    storage: cell_storage::WebStorage,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct LongEntry {
    logical_id: db::ChangeSetId,
    creator: ProjectCommandId,
    digest: db::BlobId,
}
impl LongAudit {
    async fn open(backend: &Backend, project: db::ProjectId) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(
                cell_storage::StorageScheme::Project,
                backend.directory.join("created.cell"),
            )
            .build()
            .unwrap();
        #[cfg(target_arch = "wasm32")]
        let storage = {
            let _ = backend;
            // Exact current WebProvider namespace is a test locator assertion,
            // not a new public API. Bootstrap identity must match below.
            let database = format!("cell-baseline-1-project-{project}");
            println!("R1a readonly actual WebStorage namespace={database}");
            cell_storage::WebStorage::open(&database).await.unwrap()
        };
        let audit = Self { project, storage };
        let bootstrap: db::ProjectBootstrap =
            serde_json::from_slice(&audit.file("project.json").await).unwrap();
        assert_eq!(bootstrap.project, project);
        assert_eq!(bootstrap.format, db::PROJECT_FORMAT);
        assert_eq!(bootstrap.version, db::PROJECT_FORMAT_VERSION);
        audit
    }
    async fn file(&self, path: &str) -> Vec<u8> {
        use cell_storage::AsyncStorage;
        self.storage
            .read_async(
                &cell_storage::VirtualPath::new(cell_storage::StorageScheme::Project, path)
                    .unwrap(),
                &OperationContext::default().with_budget(64 << 20),
            )
            .await
            .unwrap()
    }
    async fn head(&self) -> serde_json::Value {
        let value: serde_json::Value =
            serde_json::from_slice(&self.file(".cell/HEAD.json").await).unwrap();
        assert_eq!(value["project"], serde_json::json!(self.project));
        assert_eq!(value["format"], "cell-packed-project");
        assert_eq!(value["version"], 1);
        assert_eq!(value["reader_protocol"], "packed_v1");
        value
    }
    fn reference(&self, value: &serde_json::Value, role: &str) -> LongRef {
        let r: LongRef = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(r.project, self.project);
        assert_eq!(r.version, 1);
        assert_eq!(r.role, role);
        assert!(r.length > 0 && r.length <= 64 << 20);
        r
    }
    async fn object(&self, r: &LongRef) -> serde_json::Value {
        let hex = r.digest.hex();
        let encoded = self
            .file(&format!(".cell/objects/{}/{}", &hex[..2], hex))
            .await;
        let bytes = db::publication_object_codec::decode(encoded, r.digest, 64 << 20).unwrap();
        assert_eq!(bytes.len() as u64, r.length);
        assert_eq!(db::BlobId::for_bytes(&bytes), r.digest);
        let value: serde_json::Value =
            cell_project::inspect_packed_object_for_test(&bytes).unwrap();
        assert_eq!(value["project"], serde_json::json!(self.project));
        assert_eq!(value["role"], r.role);
        assert_eq!(value["version"], r.version);
        value["payload"].clone()
    }
    async fn checkpoint(&self, head: &serde_json::Value) -> (u64, db::BlobId) {
        let r = self.reference(&head["root_view"]["checkpoint"], "checkpoint");
        let cp = self.object(&r).await;
        let covered = cp["covered_sequence"].as_u64().unwrap();
        assert_eq!(
            covered,
            head["root_view"]["covered_sequence"].as_u64().unwrap()
        );
        assert!(
            cp["reanchored"].as_array().unwrap().is_empty(),
            "R1a ordinary coverage checkpoint must preserve verified representations"
        );
        (covered, r.digest)
    }
    async fn history(&self) -> (Vec<LongEntry>, Vec<LongEntry>) {
        let head = self.head().await;
        let state_ref = if head["root_view"]["wal_tip"].is_null() {
            let cp = self
                .object(&self.reference(&head["root_view"]["checkpoint"], "checkpoint"))
                .await;
            self.reference(&cp["state"], "state_root")
        } else {
            let frame = self
                .object(&self.reference(&head["root_view"]["wal_tip"], "wal_frame"))
                .await;
            assert_eq!(frame["sequence"], head["root_view"]["last_sequence"]);
            self.reference(&frame["state"], "state_root")
        };
        let state = self.object(&state_ref).await;
        let history = self
            .object(&self.reference(&state["history"], "history_root"))
            .await;
        let mut stacks = Vec::new();
        for name in ["undo", "redo"] {
            let mut result = Vec::new();
            let mut pending = Vec::new();
            if !history[name].is_null() {
                pending.push(self.reference(&history[name], "history_node"));
            }
            let mut seen = std::collections::BTreeSet::new();
            while let Some(r) = pending.pop() {
                assert!(
                    seen.insert(r.digest),
                    "tree must not duplicate/cycle a node in one stack"
                );
                assert!(seen.len() <= 2048);
                let node = self.object(&r).await;
                match node["kind"].as_str().unwrap() {
                    "branch" => {
                        pending.push(self.reference(&node["right"], "history_node"));
                        pending.push(self.reference(&node["left"], "history_node"));
                    }
                    "leaf" => {
                        let reference = self.reference(&node["entry"], "history_entry");
                        let entry = self.object(&reference).await;
                        assert_eq!(entry["origin"]["kind"], "single");
                        let request = self
                            .object(&self.reference(&entry["origin"]["request"], "request"))
                            .await;
                        assert_eq!(request["kind"], "author");
                        let creator = serde_json::from_value(
                            request["value"]["command"]["command_id"].clone(),
                        )
                        .unwrap();
                        let logical_id =
                            serde_json::from_value(entry["logical_id"].clone()).unwrap();
                        result.push(LongEntry {
                            logical_id,
                            creator,
                            digest: reference.digest,
                        });
                    }
                    other => panic!("unknown actual history node {other}"),
                }
            }
            assert_eq!(
                result.len() as u64,
                history[format!("{name}_count")].as_u64().unwrap()
            );
            stacks.push(result);
        }
        (stacks.remove(0), stacks.remove(0))
    }
}
#[derive(Clone)]
struct LongExpectedEntry {
    creator: ProjectCommandId,
    before: Vec<u8>,
    after: Vec<u8>,
}
async fn unsaved_sequence_loop(operations: usize, mixed: bool) {
    let backend = Backend::new(if mixed {
        "r1a-mixed-1000"
    } else {
        "r1a-once-flush-32"
    });
    let (provider, adapter) = backend.provider().await;
    let session = create(&backend, &provider, true).await;
    let project = session.manifest().project_id;
    let catalog = session.current_catalog().unwrap();
    let owner = |path: &str| {
        catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == path)
            .unwrap()
            .id
    };
    let a = owner("Graphs/A.bp");
    let b = owner("Graphs/B.bp");
    let initial = observe(&session, [a, b]).await;
    let non_target = other_owners(&session, a).await;
    let audit = LongAudit::open(&backend, project).await;
    assert_eq!(audit.history().await, (vec![], vec![]));
    let mut undo: Vec<LongExpectedEntry> = Vec::new();
    let mut redo: Vec<LongExpectedEntry> = Vec::new();
    let mut commands = std::collections::BTreeSet::new();
    let mut checkpoints = std::collections::BTreeSet::new();
    let mut edit_number = 0usize;
    for index in 0..operations {
        let before_cursor = session.edit_cursor().unwrap();
        let phase = if mixed { index % 10 } else { 0 };
        let result = if mixed && phase == 8 {
            let entry = undo.pop().expect("actual prior edit to Undo");
            let result = history(&session, true).await;
            assert_eq!(bytes(&author(&session, a).await), entry.before);
            redo.push(entry);
            result
        } else if mixed && phase == 9 {
            let entry = redo.pop().expect("actual prior Undo to Redo");
            let result = history(&session, false).await;
            assert_eq!(bytes(&author(&session, a).await), entry.after);
            undo.push(entry);
            result
        } else {
            edit_number += 1;
            let before = bytes(&author(&session, a).await);
            // Existing edit_move checks actual full/sparse Diff, independent
            // whole canonical/inverse/cold reducer oracle and zero hot encode.
            let result = edit_move(
                &session,
                adapter.as_ref(),
                a,
                [80. + edit_number as f64, 40. + edit_number as f64 * 0.5],
            )
            .await;
            let after = bytes(&author(&session, a).await);
            assert_ne!(before, after);
            undo.push(LongExpectedEntry {
                creator: result.command_id,
                before,
                after,
            });
            redo.clear();
            result
        };
        assert!(
            commands.insert(result.command_id),
            "no accepted command may be resubmitted"
        );
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(result.from, before_cursor);
        assert_eq!(result.to.seq, before_cursor.seq + 1);
        assert_eq!(session.edit_cursor().unwrap(), result.to);
        assert_eq!(other_owners(&session, a).await, non_target);
        for id in [a, b] {
            assert_eq!(
                session.current_catalog().unwrap().assets[&id].current_revision,
                catalog.assets[&id].current_revision
            );
        }
        // Pure readonly observation; no periodic QA flush/Save/test flag.
        let head = audit.head().await;
        let cp = audit.checkpoint(&head).await;
        if cp.0 > 0 {
            checkpoints.insert(cp);
        }
        if mixed && (index + 1) % 100 == 0 {
            println!(
                "R1a real mixed operations={} cursor={} observed_recovery_checkpoints={}",
                index + 1,
                result.to.seq,
                checkpoints.len()
            );
        }
    }
    assert_eq!(commands.len(), operations);
    let request_prefix = session.edit_cursor().unwrap();
    // Exactly ONE public call must cover this request's frozen prefix. A QA
    // loop here would hide the App's synced<through contract failure.
    let synced = session.flush_session_recovery().await.unwrap();
    assert_eq!(
        synced, request_prefix.seq,
        "one public flush must drain all clipped ordinary jobs belonging to this request prefix"
    );
    let head = audit.head().await;
    let cp = audit.checkpoint(&head).await;
    if cp.0 > 0 {
        checkpoints.insert(cp);
    }
    if mixed {
        assert!(
            checkpoints.len() >= 2,
            "1000 actual mixed operations require at least two observed positive coverage checkpoints, got {checkpoints:?}"
        );
    }
    let actual_history = audit.history().await;
    assert_eq!(
        actual_history
            .0
            .iter()
            .map(|e| e.creator)
            .collect::<Vec<_>>(),
        undo.iter().map(|e| e.creator).collect::<Vec<_>>()
    );
    assert_eq!(
        actual_history
            .1
            .iter()
            .map(|e| e.creator)
            .collect::<Vec<_>>(),
        redo.iter().map(|e| e.creator).collect::<Vec<_>>()
    );
    let ids: std::collections::BTreeSet<_> = actual_history
        .0
        .iter()
        .chain(&actual_history.1)
        .map(|e| e.logical_id)
        .collect();
    assert_eq!(
        ids.len(),
        actual_history.0.len() + actual_history.1.len(),
        "complete retained logical IDs must be unique"
    );
    assert_eq!(saved(&session, a).await, initial.saved[&a]);
    assert_eq!(saved(&session, b).await, initial.saved[&b]);
    assert_eq!(bytes(&author(&session, b).await), initial.author[&b].0);
    assert!(author(&session, a).await.document.dirty);
    assert!(!author(&session, b).await.document.dirty);
    let expected = observe(&session, [a, b]).await;
    drop(session);
    drop(adapter);
    drop(provider);
    let (provider, _) = backend.provider().await;
    let reopened = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(
        observe(&reopened, [a, b]).await,
        expected,
        "fresh Provider full author/pins/dirty/history/cursor equality"
    );
    assert_eq!(
        audit.history().await,
        actual_history,
        "cold open retains full creatorCID/logicalID/entry digest sequence, not only summary lengths"
    );
    for id in [a, b] {
        assert_eq!(
            reopened.current_catalog().unwrap().assets[&id].current_revision,
            catalog.assets[&id].current_revision
        );
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_32_edits_one_public_flush_covers_request_prefix() {
    let _serial = CASE_LOCK.lock().unwrap();
    pollster::block_on(unsaved_sequence_loop(32, false));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn formal_32_edits_one_public_flush_covers_request_prefix() {
    unsaved_sequence_loop(32, false).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_1000_mixed_edits_use_natural_maintenance_and_preserve_full_history() {
    let _serial = CASE_LOCK.lock().unwrap();
    pollster::block_on(unsaved_sequence_loop(1000, true));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn formal_1000_mixed_edits_use_natural_maintenance_and_preserve_full_history() {
    unsaved_sequence_loop(1000, true).await;
}
