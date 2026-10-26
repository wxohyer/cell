//! Native cold admission of a hash-valid, wrong scoped-Save actual Diff.
//! Source-only until independent QA runs it. On the vulnerable r9 reader the
//! negative assertion is expected to fail; there is no ignore or inverted pass.
//! Raw mutation is confined to this test's fresh, released-writer Fs fixture.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-new-format/save-admission-test-source-r1/runtime";
const PROFILE: &str = "qa.reference-save-admission-pair.v1";
const CAP: u64 = 64 * 1024 * 1024;

// Test readers of the EXISTING wire. Never serialize a Value to rewrite a typed
// object: that would reorder struct fields and create a false codec rejection.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ref {
    role: String,
    version: u32,
    project: db::ProjectId,
    digest: db::BlobId,
    length: u64,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DiffEnvelope {
    role: String,
    version: u32,
    project: db::ProjectId,
    payload: Vec<ProjectChange>,
}
#[derive(Clone)]
struct Object {
    reference: Ref,
    bytes: Vec<u8>,
    value: Value,
}
fn reference(value: &Value, role: &str, project: db::ProjectId) -> Ref {
    let r: Ref = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(r.role, role);
    assert_eq!(r.version, 1);
    assert_eq!(r.project, project);
    assert!(r.length > 0 && r.length <= CAP);
    r
}
fn object_path(root: &Path, digest: db::BlobId) -> PathBuf {
    let hex = digest.hex();
    root.join(".cell/objects").join(&hex[..2]).join(hex)
}
fn read_object(root: &Path, r: Ref) -> Object {
    let physical = fs::read(object_path(root, r.digest)).unwrap();
    let bytes = db::publication_object_codec::decode(physical, r.digest, CAP).unwrap();
    assert_eq!(bytes.len() as u64, r.length);
    assert_eq!(db::BlobId::for_bytes(&bytes), r.digest);
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["role"], r.role);
    assert_eq!(value["version"], r.version);
    assert_eq!(value["project"], json!(r.project));
    assert_eq!(value.as_object().unwrap().len(), 4);
    Object {
        reference: r,
        bytes,
        value,
    }
}

/// Replace exactly one fixed-length raw span; every other original byte stays.
fn replace_once(bytes: &[u8], before: &[u8], after: &[u8]) -> Vec<u8> {
    assert!(!before.is_empty());
    assert_eq!(
        before.len(),
        after.len(),
        "fixture mutation must be fixed-length"
    );
    let offsets: Vec<_> = bytes
        .windows(before.len())
        .enumerate()
        .filter_map(|(at, value)| (value == before).then_some(at))
        .collect();
    assert_eq!(
        offsets.len(),
        1,
        "ambiguous mutation span, not a valid negative fixture"
    );
    let at = offsets[0];
    let mut changed = bytes.to_vec();
    changed[at..at + after.len()].copy_from_slice(after);
    assert_eq!(&changed[..at], &bytes[..at]);
    assert_eq!(&changed[at + after.len()..], &bytes[at + before.len()..]);
    assert_eq!(changed.len(), bytes.len());
    changed
}
fn relink_bytes(bytes: &[u8], old: &Ref, new: &Ref) -> Vec<u8> {
    assert_eq!(
        (&old.role, old.version, old.project, old.length),
        (&new.role, new.version, new.project, new.length)
    );
    assert_ne!(old.digest, new.digest);
    let needle = format!("\"digest\":{}", serde_json::to_string(&old.digest).unwrap());
    let replacement = format!("\"digest\":{}", serde_json::to_string(&new.digest).unwrap());
    replace_once(bytes, needle.as_bytes(), replacement.as_bytes())
}
fn write_variant(root: &Path, old: &Object, bytes: Vec<u8>, journal: &mut Vec<Value>) -> Object {
    assert_eq!(bytes.len(), old.bytes.len());
    let mut r = old.reference.clone();
    r.digest = db::BlobId::for_bytes(&bytes);
    assert_ne!(r.digest, old.reference.digest);
    let path = object_path(root, r.digest);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // New immutable address only. Never overwrite original CAS objects.
    let physical = db::publication_object_codec::encode(&bytes).unwrap();
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => file.write_all(&physical).unwrap(),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            assert_eq!(fs::read(&path).unwrap(), physical);
        }
        Err(error) => panic!("new task-owned CAS object: {error}"),
    }
    let readback = read_object(root, r.clone());
    assert_eq!(readback.bytes, bytes);
    journal.push(
        json!({"before":old.reference,"after":r,"same_logical_length":true,
        "same_role_version_project":true,"original_field_order_preserved":true}),
    );
    readback
}

/// Find the actual original CID through persistent index nodes; the path is
/// bounded and sibling/count/order metadata is never reconstructed.
fn find_terminal(root: &Path, node: Ref, cid: &str, depth: usize) -> Option<(Vec<Object>, Ref)> {
    assert!(depth <= 32);
    let object = read_object(root, node);
    let payload = &object.value["payload"];
    let found = match payload["kind"].as_str().unwrap() {
        "leaf" => payload["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|pair| {
                (pair[0].as_str() == Some(cid)).then(|| {
                    (
                        Vec::new(),
                        reference(&pair[1], "terminal_result", object.reference.project),
                    )
                })
            }),
        "branch" => {
            let side = if cid < payload["split_key"].as_str().unwrap() {
                "left"
            } else {
                "right"
            };
            find_terminal(
                root,
                reference(&payload[side], "index_node", object.reference.project),
                cid,
                depth + 1,
            )
        }
        other => panic!("unknown actual result-index kind: {other}"),
    };
    found.map(|(mut path, terminal)| {
        path.insert(0, object);
        (path, terminal)
    })
}

fn visit_refs(value: &Value, refs: &mut Vec<Ref>) {
    match value {
        Value::Object(map)
            if map.len() == 5
                && map.contains_key("digest")
                && map.contains_key("role")
                && map.contains_key("length")
                && map.contains_key("version")
                && map.contains_key("project") =>
        {
            refs.push(serde_json::from_value(value.clone()).unwrap());
        }
        Value::Object(map) => map.values().for_each(|v| visit_refs(v, refs)),
        Value::Array(items) => items.iter().for_each(|v| visit_refs(v, refs)),
        _ => {}
    }
}
fn verify_reachable_bytes(root: &Path, head: &[u8], project: db::ProjectId) -> usize {
    let value: Value = serde_json::from_slice(head).unwrap();
    let mut queue = Vec::new();
    visit_refs(&value, &mut queue);
    let mut seen = BTreeSet::new();
    while let Some(r) = queue.pop() {
        assert_eq!(r.project, project);
        assert_eq!(r.version, 1);
        assert!(r.length > 0 && r.length <= CAP);
        // Check every edge's full identity even when a digest was visited.
        let bytes = db::publication_object_codec::decode(
            fs::read(object_path(root, r.digest)).unwrap(),
            r.digest,
            CAP,
        )
        .unwrap();
        assert_eq!(bytes.len() as u64, r.length);
        assert_eq!(db::BlobId::for_bytes(&bytes), r.digest);
        if r.role != "raw_body" {
            let object = read_object(root, r.clone());
            if seen.insert(r.digest) {
                visit_refs(&object.value["payload"], &mut queue);
            }
        } else {
            seen.insert(r.digest);
        }
        assert!(seen.len() <= 4096, "fixture closure budget");
    }
    seen.len()
}
fn snapshot_files(root: &Path) -> BTreeMap<PathBuf, db::BlobId> {
    fn collect(path: &Path, files: &mut BTreeMap<PathBuf, db::BlobId>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            assert!(!entry.file_type().unwrap().is_symlink());
            if entry.file_type().unwrap().is_dir() {
                collect(&entry.path(), files);
            } else {
                files.insert(
                    entry.path(),
                    db::BlobId::for_bytes(&fs::read(entry.path()).unwrap()),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    collect(root, &mut files);
    files
}

fn provider(directory: &Path) -> ProjectStoreProviderHandle {
    let provider: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
    );
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
        .register_creation_template(Arc::new(
            BlueprintCreationTemplate::new(
                PROFILE,
                vec![
                    ProjectTemplateAsset {
                        kind: db::AssetKind::Blueprint,
                        path: db::AssetPath::new("Graphs/A.bp").unwrap(),
                        display_name: "A".into(),
                    },
                    ProjectTemplateAsset {
                        kind: db::AssetKind::Blueprint,
                        path: db::AssetPath::new("Graphs/B.bp").unwrap(),
                        display_name: "B".into(),
                    },
                ],
            )
            .unwrap(),
        ))
        .unwrap();
    provider
}
async fn author_bytes(session: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: CAP,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .document
        .bytes
        .materialize(CAP as usize)
        .unwrap()
        .to_vec()
}
async fn move_owner(session: &ProjectSessionHandle, asset: db::AssetId, xy: [f64; 2]) {
    let doc = decode_program(&author_bytes(session, asset).await).unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let node = definition.graph(doc.main_graph).unwrap().nodes[0].id;
    let view = session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    let request =
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: graph_semantic_ref(asset.into_raw(), graph),
            operation: "blueprint.nodes_move".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                        node_semantic_ref(asset.into_raw(), graph, node),
                    ))]),
                ),
                (
                    "blueprint.positions".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::List(
                        xy.into_iter().map(SemanticValue::Number).collect(),
                    )]),
                ),
            ]),
            expected_revision: Some(view.document_revision),
            dry_run: false,
        };
    let result = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction { asset, request },
            "admission fixture move".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "move rejected: diagnostics={:?}, command_id={}, from={:?}, to={:?}, asset={}, target_xy={:?}",
        result.diagnostics,
        result.command_id,
        result.from,
        result.to,
        asset,
        xy,
    );
}

#[test]
fn cold_open_rejects_hash_valid_scoped_save_diff_with_foreign_owner() {
    pollster::block_on(async {
        let unique: ProjectCommandId = SystemIdGenerator.generate();
        let directory = Path::new(ROOT).join(unique.to_string());
        fs::create_dir_all(&directory).unwrap();
        let root = directory.join("Pair.cell");
        let locator = ProjectLocator::DesktopPath(root.clone());
        let store = provider(&directory);
        let created = ProjectLifecycleCommands::trusted_local(store.as_ref())
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "Save admission pair".into(),
                    locator: Some(locator.clone()),
                },
                PROFILE.into(),
            ))
            .await;
        let session = match created.outcome {
            ProjectLifecycleOutcome::Created(session) => session,
            _ => panic!("formal Pair creation failed; no fallback fixture"),
        };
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
        assert_ne!(a, b);
        move_owner(&session, a, [96., 48.]).await;
        move_owner(&session, b, [-64., 16.]).await;
        let save_cid = SystemIdGenerator.generate();
        let saved = session
            .save_document_session_edits(
                save_cid,
                a,
                "Save only A".into(),
                session.current_project_revision().unwrap(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(saved.command.command_id, save_cid);
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(
            session.current_catalog().unwrap().assets[&b].current_revision,
            catalog.assets[&b].current_revision,
            "scoped Save A must leave B's saved selection unchanged"
        );
        let expected_a = author_bytes(&session, a).await;
        let expected_b = author_bytes(&session, b).await;
        let expected_catalog = session.current_catalog().unwrap();
        drop(session);
        drop(store);

        // Positive cold-provider control BEFORE touching any project bytes.
        let store = provider(&directory);
        let reopened = store
            .open_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(author_bytes(&reopened, a).await, expected_a);
        assert_eq!(author_bytes(&reopened, b).await, expected_b);
        assert_eq!(reopened.current_catalog().unwrap(), expected_catalog);
        drop(reopened);
        drop(store);

        let head_path = root.join(".cell/HEAD.json");
        let original_head = fs::read(&head_path).unwrap();
        let head: Value = serde_json::from_slice(&original_head).unwrap();
        assert_eq!(head["phase"], "ready");
        assert!(head["pending_plan"].is_null());
        assert_eq!(
            head["root_view"]["covered_sequence"],
            head["root_view"]["last_sequence"]
        );
        assert!(
            head["root_view"]["wal_tip"].is_null(),
            "must target a covered Save checkpoint"
        );
        let checkpoint = read_object(
            &root,
            reference(&head["root_view"]["checkpoint"], "checkpoint", project),
        );
        let state = read_object(
            &root,
            reference(&checkpoint.value["payload"]["state"], "state_root", project),
        );
        let index = reference(
            &state.value["payload"]["results"]["tree"],
            "index_node",
            project,
        );
        let (path, terminal_ref) = find_terminal(&root, index, &save_cid.to_string(), 0).unwrap();
        let terminal = read_object(&root, terminal_ref);
        assert_eq!(terminal.value["payload"]["command_id"], json!(save_cid));
        assert_eq!(terminal.value["payload"]["outcome"]["kind"], "publication");
        assert_eq!(terminal.value["payload"]["outcome"]["status"], "applied");
        let diff = read_object(
            &root,
            reference(&terminal.value["payload"]["actual_diff"], "diff", project),
        );
        let mut typed: DiffEnvelope = serde_json::from_slice(&diff.bytes).unwrap();
        assert_eq!(
            serde_json::to_vec(&typed).unwrap(),
            diff.bytes,
            "original typed canonical Diff"
        );
        assert_eq!(typed.payload, saved.command.diff.changes);
        let edges: Vec<_> = typed
            .payload
            .iter_mut()
            .filter_map(|change| match change {
                ProjectChange::AssetRevisionChanged { asset, .. } if *asset == a => Some(asset),
                _ => None,
            })
            .collect();
        assert_eq!(edges.len(), 1);
        for asset in edges {
            *asset = b;
        }
        // A and B are actual valid same-type persistent IDs. Touch exactly the
        // declared owner of A's revision-change edge, not schema/unknown fields.
        let before = format!(
            "\"change\":\"asset_revision_changed\",\"asset\":{}",
            serde_json::to_string(&a).unwrap()
        );
        let after = format!(
            "\"change\":\"asset_revision_changed\",\"asset\":{}",
            serde_json::to_string(&b).unwrap()
        );
        let wrong_diff = replace_once(&diff.bytes, before.as_bytes(), after.as_bytes());
        assert_eq!(
            serde_json::to_vec(&typed).unwrap(),
            wrong_diff,
            "still actual typed canonical wire"
        );
        assert_ne!(typed.payload, saved.command.diff.changes);

        let original_files = snapshot_files(&root.join(".cell/objects"));
        let original_bootstrap = fs::read(root.join("project.json")).unwrap();
        let original_closure = verify_reachable_bytes(&root, &original_head, project);
        fs::write(directory.join("original-head.json"), &original_head).unwrap();
        fs::write(directory.join("original-state-root.json"), &state.bytes).unwrap();
        fs::write(
            directory.join("original-save-actual-diff.json"),
            &diff.bytes,
        )
        .unwrap();
        let mut journal = Vec::new();
        let changed_diff = write_variant(&root, &diff, wrong_diff, &mut journal);
        let mut child = write_variant(
            &root,
            &terminal,
            relink_bytes(&terminal.bytes, &diff.reference, &changed_diff.reference),
            &mut journal,
        );
        let mut old_child = terminal.reference.clone();
        for parent in path.iter().rev() {
            let next = write_variant(
                &root,
                parent,
                relink_bytes(&parent.bytes, &old_child, &child.reference),
                &mut journal,
            );
            old_child = parent.reference.clone();
            child = next;
        }
        let changed_state = write_variant(
            &root,
            &state,
            relink_bytes(&state.bytes, &old_child, &child.reference),
            &mut journal,
        );
        for (field, original) in state.value["payload"].as_object().unwrap() {
            if field != "results" {
                assert_eq!(
                    changed_state.value["payload"][field], *original,
                    "negative must preserve all author/saved/image/history/catalog/source coordinates"
                );
            }
        }
        let changed_checkpoint = write_variant(
            &root,
            &checkpoint,
            relink_bytes(
                &checkpoint.bytes,
                &state.reference,
                &changed_state.reference,
            ),
            &mut journal,
        );
        let wrong_head = relink_bytes(
            &original_head,
            &checkpoint.reference,
            &changed_checkpoint.reference,
        );
        let wrong_closure = verify_reachable_bytes(&root, &wrong_head, project);
        // All original bodies, canonical source bindings, proof witnesses and
        // unrelated metadata are byte-identical. Only new addresses were added.
        for (file, hash) in &original_files {
            assert_eq!(db::BlobId::for_bytes(&fs::read(file).unwrap()), *hash);
        }
        assert_eq!(
            fs::read(root.join("project.json")).unwrap(),
            original_bootstrap
        );
        fs::write(directory.join("mutated-head.json"), &wrong_head).unwrap();
        fs::write(directory.join("mutation-evidence.json"), serde_json::to_vec_pretty(&json!({
            "project":project,"save_cid":save_cid,"wrong_owner_before":a,"wrong_owner_after":b,
            "original_closure_objects":original_closure,"mutated_closure_objects":wrong_closure,
            "all_original_cas_files_unchanged":true,"mutated_objects":journal,
            "note":"raw fixed-length span mutations; no Value-based object rewriting; existing save_proof untouched"
        })).unwrap()).unwrap();
        fs::write(&head_path, &wrong_head).unwrap();
        let store = provider(&directory);
        let result = store
            .open_project(locator.clone(), ProjectAccessMode::Writable)
            .await;
        let error = match result {
            Ok(unexpected) => {
                drop(unexpected);
                drop(store);
                fs::write(&head_path, &original_head).unwrap();
                panic!(
                    "hash-valid wrong Save actual Diff admitted (expected red on vulnerable r9); evidence={}",
                    directory.display()
                );
            }
            Err(error) => error,
        };
        println!(
            "Save causal admission rejected: {error}; evidence={}",
            directory.display()
        );
        fs::write(directory.join("rejection.txt"), error.to_string()).unwrap();
        // Desktop currently wraps ResourceSession InvalidRequest as storage_unavailable.
        assert_eq!(error.code(), ProjectStoreErrorCode::StorageUnavailable);
        let message = error.to_string();
        assert!(message.contains("InvalidRequest"));
        assert!(
            [
                "checkpoint cannot bypass covered Save proof",
                "wire-exact expected object differs",
                "Save exact result metadata/history",
                "Save terminal exact producer/source",
                "Save exact terminal index append",
                "checkpoint changed verified Save terminal commitment",
                "checkpoint changed verified result prefix",
            ]
            .iter()
            .any(|reason| message.contains(reason)),
            "must reject causality/actualDiff, not parse/hash/lease: {message}"
        );
        assert_eq!(
            fs::read(&head_path).unwrap(),
            wrong_head,
            "rejection must not rewrite the selected HEAD"
        );
        drop(store);
        fs::write(&head_path, &original_head).unwrap();
        // Same physical files, original HEAD: independent after-negative control.
        let store = provider(&directory);
        let restored = store
            .open_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(author_bytes(&restored, a).await, expected_a);
        assert_eq!(author_bytes(&restored, b).await, expected_b);
        assert_eq!(restored.current_catalog().unwrap(), expected_catalog);
    });
}

// Later-checkpoint branch is separate from the original same-sequence case.
#[derive(Debug, PartialEq)]
struct LaterObservation {
    catalog: db::ResourceCatalog,
    history: ProjectHistoryState,
    cursor: ProjectEditCursor,
    author: BTreeMap<db::AssetId, (Vec<u8>, u64, bool, Option<db::AssetRevisionId>)>,
    saved: BTreeMap<db::AssetId, Vec<u8>>,
}
async fn later_observation(
    session: &ProjectSessionHandle,
    owners: [db::AssetId; 2],
) -> LaterObservation {
    let mut author = BTreeMap::new();
    let mut saved = BTreeMap::new();
    for asset in owners {
        let document = session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset,
                    expected_project_revision: session.current_project_revision().unwrap(),
                    max_bytes: CAP,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let selected = document
            .saved_revision
            .expect("formal Pair has Saved selection");
        author.insert(
            asset,
            (
                document
                    .document
                    .bytes
                    .materialize(CAP as usize)
                    .unwrap()
                    .to_vec(),
                document.document.revision,
                document.document.dirty,
                document.saved_revision,
            ),
        );
        let bytes = session
            .read_saved_author_document(
                ProjectSavedAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset,
                    revision: selected,
                    expected_project_revision: session.current_project_revision().unwrap(),
                    max_bytes: CAP,
                },
                OperationContext::default(),
            )
            .await
            .unwrap()
            .bytes;
        saved.insert(asset, bytes);
    }
    LaterObservation {
        catalog: session.current_catalog().unwrap(),
        history: session.history_state().unwrap(),
        cursor: session.edit_cursor().unwrap(),
        author,
        saved,
    }
}
// Up to256 real moves need a larger test-inspection bound than the tiny r1
// fixture. These are not product settings and do not alter checkpoint policy.
fn verify_later_reachable_bytes(root: &Path, head: &[u8], project: db::ProjectId) -> usize {
    let mut queue = Vec::new();
    visit_refs(&serde_json::from_slice::<Value>(head).unwrap(), &mut queue);
    let mut seen = BTreeSet::new();
    let mut edges = 0usize;
    while let Some(r) = queue.pop() {
        edges += 1;
        assert!(edges <= 262_144, "bounded later-fixture edge inspection");
        assert_eq!(r.project, project);
        assert_eq!(r.version, 1);
        assert!(r.length > 0 && r.length <= CAP);
        let bytes = db::publication_object_codec::decode(
            fs::read(object_path(root, r.digest)).unwrap(),
            r.digest,
            CAP,
        )
        .unwrap();
        assert_eq!(bytes.len() as u64, r.length);
        assert_eq!(db::BlobId::for_bytes(&bytes), r.digest);
        if r.role != "raw_body" {
            let object = read_object(root, r.clone());
            if seen.insert(r.digest) {
                visit_refs(&object.value["payload"], &mut queue);
            }
        } else {
            seen.insert(r.digest);
        }
        assert!(
            seen.len() <= 65_536,
            "bounded later-fixture object inspection"
        );
    }
    seen.len()
}

#[test]
fn later_ordinary_checkpoint_rejects_rebound_save_diff_with_original_proof_unchanged() {
    pollster::block_on(async {
        let unique: ProjectCommandId = SystemIdGenerator.generate();
        let directory = Path::new("/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-new-format/save-admission-test-source-r2/runtime")
            .join(unique.to_string());
        fs::create_dir_all(&directory).unwrap();
        println!("later ordinary checkpoint fixture={}", directory.display());
        let root = directory.join("LaterPair.cell");
        let locator = ProjectLocator::DesktopPath(root.clone());
        let store = provider(&directory);
        let created = ProjectLifecycleCommands::trusted_local(store.as_ref())
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "Later checkpoint admission pair".into(),
                    locator: Some(locator.clone()),
                },
                PROFILE.into(),
            ))
            .await;
        let session = match created.outcome {
            ProjectLifecycleOutcome::Created(session) => session,
            _ => panic!("formal later-CP Pair creation failed; no fallback"),
        };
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
        assert_ne!(a, b);
        move_owner(&session, a, [96., 48.]).await;
        move_owner(&session, b, [-64., 16.]).await;
        let save_cid = SystemIdGenerator.generate();
        let saved = session
            .save_document_session_edits(
                save_cid,
                a,
                "Only Save before ordinary CP".into(),
                session.current_project_revision().unwrap(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(saved.command.command_id, save_cid);
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        let physical_revision = session.current_project_revision().unwrap();
        let head_path = root.join(".cell/HEAD.json");
        let saved_head_bytes = fs::read(&head_path).unwrap();
        let saved_head: Value = serde_json::from_slice(&saved_head_bytes).unwrap();
        let saved_cp = read_object(
            &root,
            reference(
                &saved_head["root_view"]["checkpoint"],
                "checkpoint",
                project,
            ),
        );
        // The real Save writer, not this fixture, must provide this proof.
        let proof_ref = reference(
            &saved_cp.value["payload"]["save_proof"],
            "wal_frame",
            project,
        );
        let proof = read_object(&root, proof_ref.clone());
        assert_eq!(proof.value["payload"]["kind"], "save");
        assert_eq!(proof.value["payload"]["command_id"], json!(save_cid));
        let proof_sequence = proof.value["payload"]["sequence"].as_u64().unwrap();
        assert_eq!(
            saved_cp.value["payload"]["covered_sequence"].as_u64(),
            Some(proof_sequence)
        );
        let proof_state = read_object(
            &root,
            reference(&proof.value["payload"]["state"], "state_root", project),
        );
        let proof_terminal = read_object(
            &root,
            reference(
                &proof.value["payload"]["terminal"],
                "terminal_result",
                project,
            ),
        );
        let proof_physical = fs::read(object_path(&root, proof_ref.digest)).unwrap();
        let proof_state_physical =
            fs::read(object_path(&root, proof_state.reference.digest)).unwrap();
        let proof_terminal_physical =
            fs::read(object_path(&root, proof_terminal.reference.digest)).unwrap();

        // Public ordinary recovery only. No second Save/private checkpoint
        // helper/custom threshold. Flush each move to avoid pending backpressure;
        // uncovered frames still accumulate from the previous checkpoint.
        let mut checkpoint_after = None;
        let mut actual_moves = 0u64;
        for step in 1..=256u64 {
            move_owner(&session, a, [200. + step as f64, 100. + (2 * step) as f64]).await;
            let cursor = session.edit_cursor().unwrap();
            assert_eq!(session.flush_session_recovery().await.unwrap(), cursor.seq);
            assert_eq!(
                session.current_project_revision().unwrap(),
                physical_revision,
                "ordinary flush cannot perform another physical Save"
            );
            let bytes = fs::read(&head_path).unwrap();
            let head: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(
                head["root_view"]["published_commit"],
                saved_head["root_view"]["published_commit"]
            );
            let covered = head["root_view"]["covered_sequence"].as_u64().unwrap();
            if covered > proof_sequence {
                assert_eq!(
                    covered,
                    head["root_view"]["last_sequence"].as_u64().unwrap()
                );
                assert!(head["root_view"]["wal_tip"].is_null());
                actual_moves = step;
                checkpoint_after = Some(bytes);
                break;
            }
        }
        let before_open_head = checkpoint_after.expect(
            "public flush_session_recovery must generate ordinary CP within default256 uncovered frames; no fallback");
        let before_open_value: Value = serde_json::from_slice(&before_open_head).unwrap();
        let before_open_cp = read_object(
            &root,
            reference(
                &before_open_value["root_view"]["checkpoint"],
                "checkpoint",
                project,
            ),
        );
        assert_eq!(
            reference(
                &before_open_cp.value["payload"]["save_proof"],
                "wal_frame",
                project
            ),
            proof_ref
        );
        assert!(
            proof_sequence
                < before_open_cp.value["payload"]["covered_sequence"]
                    .as_u64()
                    .unwrap()
        );
        let expected = later_observation(&session, [a, b]).await;
        drop(session);
        drop(store);
        let store = provider(&directory);
        let reopened = store
            .open_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            later_observation(&reopened, [a, b]).await,
            expected,
            "real ordinary later CP must positively reopen before mutation"
        );
        drop(reopened);
        drop(store);
        let original_head = fs::read(&head_path).unwrap();
        assert_eq!(
            original_head, before_open_head,
            "positive cold open must preserve Ready HEAD"
        );
        let head: Value = serde_json::from_slice(&original_head).unwrap();
        assert_eq!(head["phase"], "ready");
        assert!(head["pending_plan"].is_null());
        let checkpoint = read_object(
            &root,
            reference(&head["root_view"]["checkpoint"], "checkpoint", project),
        );
        assert_eq!(
            reference(
                &checkpoint.value["payload"]["save_proof"],
                "wal_frame",
                project
            ),
            proof_ref
        );
        let covered = checkpoint.value["payload"]["covered_sequence"]
            .as_u64()
            .unwrap();
        assert!(
            proof_sequence < covered,
            "must enter laterCP, not same-sequence guard"
        );
        let state = read_object(
            &root,
            reference(&checkpoint.value["payload"]["state"], "state_root", project),
        );
        assert_ne!(state.reference, proof_state.reference);
        let index = reference(
            &state.value["payload"]["results"]["tree"],
            "index_node",
            project,
        );
        let (path, terminal_ref) = find_terminal(&root, index, &save_cid.to_string(), 0).unwrap();
        assert_eq!(
            terminal_ref, proof_terminal.reference,
            "ordinary checkpoint preserves original Save terminal commitment"
        );
        let terminal = read_object(&root, terminal_ref);
        let diff = read_object(
            &root,
            reference(&terminal.value["payload"]["actual_diff"], "diff", project),
        );
        assert_eq!(terminal.value["payload"]["outcome"]["kind"], "publication");
        assert_eq!(terminal.value["payload"]["command_id"], json!(save_cid));
        let mut typed: DiffEnvelope = serde_json::from_slice(&diff.bytes).unwrap();
        assert_eq!(serde_json::to_vec(&typed).unwrap(), diff.bytes);
        assert_eq!(typed.payload, saved.command.diff.changes);
        let edges: Vec<_> = typed
            .payload
            .iter_mut()
            .filter_map(|change| match change {
                ProjectChange::AssetRevisionChanged { asset, .. } if *asset == a => Some(asset),
                _ => None,
            })
            .collect();
        assert_eq!(edges.len(), 1);
        for asset in edges {
            *asset = b;
        }
        let before = format!(
            "\"change\":\"asset_revision_changed\",\"asset\":{}",
            serde_json::to_string(&a).unwrap()
        );
        let after = format!(
            "\"change\":\"asset_revision_changed\",\"asset\":{}",
            serde_json::to_string(&b).unwrap()
        );
        let wrong_diff = replace_once(&diff.bytes, before.as_bytes(), after.as_bytes());
        assert_eq!(serde_json::to_vec(&typed).unwrap(), wrong_diff);
        assert_ne!(typed.payload, saved.command.diff.changes);
        let original_files = snapshot_files(&root.join(".cell/objects"));
        let original_bootstrap = fs::read(root.join("project.json")).unwrap();
        let original_closure = verify_later_reachable_bytes(&root, &original_head, project);
        fs::write(directory.join("original-head.json"), &original_head).unwrap();
        fs::write(directory.join("original-current-state.json"), &state.bytes).unwrap();
        fs::write(
            directory.join("original-save-proof-frame.json"),
            &proof.bytes,
        )
        .unwrap();
        fs::write(
            directory.join("original-save-proof-state.json"),
            &proof_state.bytes,
        )
        .unwrap();
        fs::write(
            directory.join("original-save-terminal.json"),
            &terminal.bytes,
        )
        .unwrap();
        let mut journal = Vec::new();
        let changed_diff = write_variant(&root, &diff, wrong_diff, &mut journal);
        let mut child = write_variant(
            &root,
            &terminal,
            relink_bytes(&terminal.bytes, &diff.reference, &changed_diff.reference),
            &mut journal,
        );
        let mut old_child = terminal.reference.clone();
        for parent in path.iter().rev() {
            let next = write_variant(
                &root,
                parent,
                relink_bytes(&parent.bytes, &old_child, &child.reference),
                &mut journal,
            );
            old_child = parent.reference.clone();
            child = next;
        }
        let changed_state = write_variant(
            &root,
            &state,
            relink_bytes(&state.bytes, &old_child, &child.reference),
            &mut journal,
        );
        for (field, original) in state.value["payload"].as_object().unwrap() {
            if field != "results" {
                assert_eq!(changed_state.value["payload"][field], *original);
            }
        }
        let changed_checkpoint = write_variant(
            &root,
            &checkpoint,
            relink_bytes(
                &checkpoint.bytes,
                &state.reference,
                &changed_state.reference,
            ),
            &mut journal,
        );
        assert_eq!(
            changed_checkpoint.value["payload"]["save_proof"],
            checkpoint.value["payload"]["save_proof"]
        );
        assert_eq!(
            changed_checkpoint.value["payload"]["covered_sequence"].as_u64(),
            Some(covered)
        );
        let wrong_head = relink_bytes(
            &original_head,
            &checkpoint.reference,
            &changed_checkpoint.reference,
        );
        let wrong_closure = verify_later_reachable_bytes(&root, &wrong_head, project);
        assert_eq!(
            fs::read(object_path(&root, proof_ref.digest)).unwrap(),
            proof_physical
        );
        assert_eq!(
            fs::read(object_path(&root, proof_state.reference.digest)).unwrap(),
            proof_state_physical
        );
        assert_eq!(
            fs::read(object_path(&root, proof_terminal.reference.digest)).unwrap(),
            proof_terminal_physical
        );
        assert_eq!(read_object(&root, proof_ref.clone()).bytes, proof.bytes);
        for (file, hash) in &original_files {
            assert_eq!(db::BlobId::for_bytes(&fs::read(file).unwrap()), *hash);
        }
        assert_eq!(
            fs::read(root.join("project.json")).unwrap(),
            original_bootstrap
        );
        fs::write(directory.join("mutated-head.json"), &wrong_head).unwrap();
        fs::write(directory.join("mutation-evidence.json"), serde_json::to_vec_pretty(&json!({
            "project":project,"save_cid":save_cid,"actual_public_move_flush_count":actual_moves,
            "save_proof_sequence":proof_sequence,"ordinary_checkpoint_covered_sequence":covered,
            "save_proof":proof_ref,"proof_state":proof_state.reference,"proof_terminal":proof_terminal.reference,
            "proof_frame_state_terminal_physical_bytes_unchanged":true,"original_cas_files_unchanged":true,
            "original_closure_objects":original_closure,"mutated_closure_objects":wrong_closure,
            "mutated_current_results_objects":journal,"wrong_owner_before":a,"wrong_owner_after":b,
            "note":"public ordinary recovery after exactly one Save; original proof closure untouched; fixed-length spans"
        })).unwrap()).unwrap();
        fs::write(&head_path, &wrong_head).unwrap();
        let store = provider(&directory);
        let error = match store
            .open_project(locator.clone(), ProjectAccessMode::Writable)
            .await
        {
            Ok(unexpected) => {
                drop(unexpected);
                drop(store);
                fs::write(&head_path, &original_head).unwrap();
                panic!(
                    "later ordinary CP admitted rebound original Save actualDiff; evidence={}",
                    directory.display()
                );
            }
            Err(error) => error,
        };
        println!(
            "later ordinaryCP causal rejection: {error}; evidence={}",
            directory.display()
        );
        fs::write(directory.join("rejection.txt"), error.to_string()).unwrap();
        assert_eq!(error.code(), ProjectStoreErrorCode::StorageUnavailable);
        let message = error.to_string();
        assert!(message.contains("InvalidRequest"));
        assert!(
            [
                "checkpoint changed verified Save terminal commitment",
                "checkpoint changed verified result prefix",
            ]
            .iter()
            .any(|reason| message.contains(reason)),
            "laterCP must reject results/proof causality, not hash/parse/same-sequence: {message}"
        );
        assert_eq!(fs::read(&head_path).unwrap(), wrong_head);
        drop(store);
        fs::write(&head_path, &original_head).unwrap();
        let store = provider(&directory);
        let restored = store
            .open_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            later_observation(&restored, [a, b]).await,
            expected,
            "restored laterCP preserves exact author/Saved/history/catalog/cursor"
        );
    });
}
