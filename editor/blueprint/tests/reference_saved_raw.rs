//! Real noncanonical Saved raw pin versus semantic ImageId reanchoring.
//! Native Fs only. No CAS tamper, private writer, changed budget or fake equality.
//! Source-only until QA executes the two ordinary-checkpoint path.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-new-format/saved-raw-test-source-r1/runtime";
const PROFILE: &str = "qa.saved-raw-blueprint-pair.v1";
const CAP: u64 = 32 * 1024 * 1024;

#[derive(Clone)]
struct Seed {
    raw: Vec<u8>,
    canonical: Vec<u8>,
}
struct WhitespaceTemplate {
    inner: BlueprintCreationTemplate,
    // Test oracle of the exact factory return, never used to modify a Session.
    emitted: Mutex<BTreeMap<db::AssetId, Seed>>,
}
impl WhitespaceTemplate {
    fn new() -> Self {
        Self {
            inner: BlueprintCreationTemplate::new(
                PROFILE,
                vec![
                    ProjectTemplateAsset {
                        kind: db::AssetKind::Blueprint,
                        path: db::AssetPath::new("Graphs/A.bp").unwrap(),
                        display_name: "Raw A".into(),
                    },
                    ProjectTemplateAsset {
                        kind: db::AssetKind::Blueprint,
                        path: db::AssetPath::new("Graphs/B.bp").unwrap(),
                        display_name: "Canonical B".into(),
                    },
                ],
            )
            .unwrap(),
            emitted: Mutex::new(BTreeMap::new()),
        }
    }
}
impl ProjectCreationTemplate for WhitespaceTemplate {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        self.inner.asset_specs()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        self.inner.domain_adapters()
    }
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let canonical = self.inner.create_document(index, asset)?;
        let raw = if index == 0 {
            let mut raw = b" \n\t".to_vec();
            raw.extend_from_slice(&canonical);
            raw.extend_from_slice(b"\r\n ");
            assert_ne!(raw, canonical);
            raw
        } else {
            canonical.clone()
        };
        let adapter = BlueprintProjectAdapter::new();
        adapter.validate_document(&raw)?;
        assert_eq!(
            decode_program(&raw)?,
            decode_program(&canonical)?,
            "complete real domain model"
        );
        assert_eq!(adapter.canonical_image_bytes(asset, &raw)?, canonical);
        assert!(
            self.emitted
                .lock()
                .unwrap()
                .insert(
                    asset,
                    Seed {
                        raw: raw.clone(),
                        canonical,
                    }
                )
                .is_none(),
            "Core must generate each owner's initial body once"
        );
        Ok(raw)
    }
}
fn provider(directory: &Path, template: Arc<WhitespaceTemplate>) -> ProjectStoreProviderHandle {
    let provider: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
    );
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider.register_creation_template(template).unwrap();
    provider
}
async fn reopen(
    directory: &Path,
    template: Arc<WhitespaceTemplate>,
    locator: ProjectLocator,
    stage: &str,
) -> (ProjectStoreProviderHandle, ProjectSessionHandle) {
    let provider = provider(directory, template);
    let session = provider
        .open_project(locator, ProjectAccessMode::Writable)
        .await
        .unwrap_or_else(|error| panic!("{stage}: real fresh Provider open failed: {error}"));
    (provider, session)
}

#[derive(Clone, Debug, PartialEq)]
struct OwnerView {
    raw_author: Vec<u8>,
    canonical_author: Vec<u8>,
    domain: String,
    author_revision: u64,
    dirty: bool,
    selected: db::AssetRevisionId,
    metadata: db::AssetRecord,
    saved: Vec<u8>,
    references: Vec<ProjectDomainAssetReference>,
}
async fn owner_view(session: &ProjectSessionHandle, asset: db::AssetId, stage: &str) -> OwnerView {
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
        .unwrap_or_else(|e| panic!("{stage}: actual author read failed for {asset}: {e}"));
    let raw_author = document
        .document
        .bytes
        .materialize(CAP as usize)
        .unwrap()
        .to_vec();
    let canonical_author = BlueprintProjectAdapter::new()
        .canonical_image_bytes(asset, &raw_author)
        .unwrap();
    let selected = document.saved_revision.expect("formal initial Saved pin");
    let saved = session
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
        .unwrap_or_else(|e| {
            panic!("{stage}: exact Saved raw read failed for {asset}/{selected}: {e}")
        });
    OwnerView {
        raw_author,
        canonical_author,
        domain: document.document.domain,
        author_revision: document.document.revision,
        dirty: document.document.dirty,
        selected,
        metadata: session.current_catalog().unwrap().assets[&asset].clone(),
        saved: saved.bytes,
        references: document.references,
    }
}
#[derive(Debug, PartialEq)]
struct Observation {
    catalog: db::ResourceCatalog,
    history: ProjectHistoryState,
    cursor: ProjectEditCursor,
    owners: BTreeMap<db::AssetId, OwnerView>,
}
async fn observe(
    session: &ProjectSessionHandle,
    owners: [db::AssetId; 2],
    stage: &str,
) -> Observation {
    let mut views = BTreeMap::new();
    for owner in owners {
        views.insert(owner, owner_view(session, owner, stage).await);
    }
    Observation {
        catalog: session.current_catalog().unwrap(),
        history: session.history_state().unwrap(),
        cursor: session.edit_cursor().unwrap(),
        owners: views,
    }
}
async fn move_checked(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    other: db::AssetId,
    xy: [f64; 2],
) {
    let before = owner_view(session, asset, "before move").await;
    let non_target = owner_view(session, other, "before non-target move").await;
    let history = session.history_state().unwrap();
    let cursor = session.edit_cursor().unwrap();
    let doc = decode_program(&before.raw_author).unwrap();
    let definition = doc.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: doc.main_graph,
    };
    let node = definition.graph(doc.main_graph).unwrap().nodes[0].id;
    let mut expected = doc.clone();
    expected
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == doc.main_graph)
        .unwrap()
        .data
        .presentation
        .nodes
        .get_mut(&node)
        .unwrap()
        .position = [xy[0] as f32, xy[1] as f32];
    let expected = encode_program(&expected).unwrap();
    assert_ne!(
        expected, before.canonical_author,
        "must be a real move, not a no-op"
    );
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
            expected_revision: Some(before.author_revision),
            dry_run: false,
        };
    let cid = SystemIdGenerator.generate();
    let result = session
        .accept_session_edit(
            cid,
            ProjectCommand::ApplySemanticAction { asset, request },
            "raw-pin real scalar move".into(),
            session.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, cursor);
    assert_eq!(result.to.seq, cursor.seq + 1);
    let after = owner_view(session, asset, "after move").await;
    assert_eq!(
        after.canonical_author, expected,
        "whole model changes only intended position"
    );
    assert_eq!(after.author_revision, before.author_revision + 1);
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.saved, before.saved);
    assert_eq!(after.metadata, before.metadata);
    assert_eq!(
        owner_view(session, other, "after non-target move").await,
        non_target
    );
    let next_history = session.history_state().unwrap();
    assert_eq!(next_history.undo_len, history.undo_len + 1);
    assert_eq!(next_history.redo_len, 0);
    assert_eq!(session.edit_cursor().unwrap(), result.to);
}

// Native read-only observation of actual durable logical identity. Public
// process-local ProjectDocumentRootId is deliberately NOT used as ImageId.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ref {
    role: String,
    version: u32,
    project: db::ProjectId,
    digest: db::BlobId,
    length: u64,
}
fn reference(value: &Value, role: &str, project: db::ProjectId) -> Ref {
    let r: Ref = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(r.role, role);
    assert_eq!(r.version, 1);
    assert_eq!(r.project, project);
    assert!(r.length > 0 && r.length <= CAP);
    r
}
fn raw_object(root: &Path, r: &Ref) -> Vec<u8> {
    let hex = r.digest.hex();
    let bytes = db::publication_object_codec::decode(
        fs::read(root.join(".cell/objects").join(&hex[..2]).join(hex)).unwrap(),
        r.digest,
        CAP,
    )
    .unwrap();
    assert_eq!(bytes.len() as u64, r.length);
    assert_eq!(db::BlobId::for_bytes(&bytes), r.digest);
    bytes
}
fn object(root: &Path, r: &Ref) -> Value {
    let value: Value = serde_json::from_slice(&raw_object(root, r)).unwrap();
    assert_eq!(value["role"], r.role);
    assert_eq!(value["version"], r.version);
    assert_eq!(value["project"], json!(r.project));
    value["payload"].clone()
}
fn indexed(root: &Path, index: &Value, key: &str, project: db::ProjectId, role: &str) -> Value {
    let mut r = reference(&index["tree"], "index_node", project);
    for _ in 0..=32 {
        let node = object(root, &r);
        match node["kind"].as_str().unwrap() {
            "leaf" => {
                let pair = node["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|pair| pair[0].as_str() == Some(key))
                    .expect("actual index key");
                return object(root, &reference(&pair[1], role, project));
            }
            "branch" => {
                let side = if key < node["split_key"].as_str().unwrap() {
                    "left"
                } else {
                    "right"
                };
                r = reference(&node[side], "index_node", project);
            }
            _ => panic!("unknown actual index variant"),
        }
    }
    panic!("bounded fixture index depth exceeded");
}
#[derive(Clone, Debug, PartialEq)]
struct DiskOwner {
    author: Value,
    saved: Value,
    image: Value,
}
fn disk_owner(root: &Path, head: &Value, asset: db::AssetId, project: db::ProjectId) -> DiskOwner {
    let state_ref = if head["root_view"]["wal_tip"].is_null() {
        object(
            root,
            &reference(&head["root_view"]["checkpoint"], "checkpoint", project),
        )["state"]
            .clone()
    } else {
        object(
            root,
            &reference(&head["root_view"]["wal_tip"], "wal_frame", project),
        )["state"]
            .clone()
    };
    let state = object(root, &reference(&state_ref, "state_root", project));
    let author = indexed(
        root,
        &state["author"],
        &asset.to_string(),
        project,
        "author_owner",
    );
    let saved = indexed(
        root,
        &state["saved"],
        &asset.to_string(),
        project,
        "saved_owner",
    );
    let image = indexed(
        root,
        &state["images"],
        author["image"].as_str().unwrap(),
        project,
        "image",
    );
    assert_eq!(author["owner"], json!(asset));
    assert_eq!(saved["owner"], json!(asset));
    assert_eq!(image["owner"], json!(asset));
    assert_eq!(image["id"], author["image"]);
    DiskOwner {
        author,
        saved,
        image,
    }
}
fn head(root: &Path) -> Value {
    let value: Value =
        serde_json::from_slice(&fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap();
    assert_eq!(value["phase"], "ready");
    assert!(value["pending_plan"].is_null());
    value
}
async fn flush_at(
    session: &ProjectSessionHandle,
    root: &Path,
    sequence: u64,
    covered: u64,
    published: &Value,
) -> Value {
    assert_eq!(session.edit_cursor().unwrap().seq, sequence);
    let flushed = session.flush_session_recovery().await.unwrap_or_else(|error| {
        panic!("ordinary recovery flush at actual sequence {sequence}, expected covered {covered}: {error}")
    });
    assert_eq!(flushed, sequence);
    let current = head(root);
    assert_eq!(
        current["root_view"]["published_commit"], *published,
        "no implicit Save"
    );
    assert_eq!(
        current["root_view"]["last_sequence"].as_u64(),
        Some(sequence)
    );
    assert_eq!(
        current["root_view"]["covered_sequence"].as_u64(),
        Some(covered)
    );
    assert_eq!(
        current["root_view"]["wal_tip"].is_null(),
        sequence == covered
    );
    current
}
fn assert_initial_pin(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    baseline: &OwnerView,
    raw: &[u8],
) {
    let catalog = session.current_catalog().unwrap();
    assert_eq!(
        catalog.assets[&asset].current_revision,
        Some(baseline.selected)
    );
    let revision = &catalog.revisions[&baseline.selected];
    assert_eq!(revision.asset_id, asset);
    assert_eq!(revision.blobs.len(), 1);
    assert_eq!(revision.blobs[0].role, "content");
    assert_eq!(revision.blobs[0].blob, db::BlobId::for_bytes(raw));
    assert_eq!(revision.blobs[0].len, raw.len() as u64);
}

#[test]
fn noncanonical_saved_raw_survives_cold_undo_same_image_and_second_ordinary_checkpoint() {
    pollster::block_on(async {
        let unique: ProjectCommandId = SystemIdGenerator.generate();
        let directory = PathBuf::from(ROOT).join(unique.to_string());
        fs::create_dir_all(&directory).unwrap();
        println!("Saved raw two-checkpoint fixture={}", directory.display());
        let root = directory.join("RawPair.cell");
        let locator = ProjectLocator::DesktopPath(root.clone());
        let template = Arc::new(WhitespaceTemplate::new());
        let store = provider(&directory, template.clone());
        let result = ProjectLifecycleCommands::trusted_local(store.as_ref())
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "Saved raw pin pair".into(),
                    locator: Some(locator.clone()),
                },
                PROFILE.into(),
            ))
            .await;
        let session = match result.outcome {
            ProjectLifecycleOutcome::Created(s) => s,
            _ => panic!("formal trusted whitespace-template creation did not return Created"),
        };
        let project = session.manifest().project_id;
        let catalog = session.current_catalog().unwrap();
        let a = catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == "Graphs/A.bp")
            .unwrap()
            .id;
        let b = catalog
            .assets
            .values()
            .find(|a| a.path.as_str() == "Graphs/B.bp")
            .unwrap()
            .id;
        let seeds = template.emitted.lock().unwrap().clone();
        assert_eq!(seeds.len(), 2);
        let seed = seeds[&a].clone();
        assert_ne!(seed.raw, seed.canonical);
        assert_ne!(
            db::BlobId::for_bytes(&seed.raw),
            db::BlobId::for_bytes(&seed.canonical)
        );
        let baseline = owner_view(&session, a, "created raw baseline").await;
        assert_eq!(baseline.raw_author, seed.raw);
        assert_eq!(baseline.saved, seed.raw);
        assert_eq!(baseline.canonical_author, seed.canonical);
        assert!(!baseline.dirty);
        fs::write(
            directory.join("initial-actual-saved-raw.bp"),
            &baseline.saved,
        )
        .unwrap();
        fs::write(
            directory.join("initial-canonical-semantic.bp"),
            &seed.canonical,
        )
        .unwrap();
        assert_initial_pin(&session, a, &baseline, &seed.raw);
        let initial_head = head(&root);
        let published = initial_head["root_view"]["published_commit"].clone();
        let initial = disk_owner(&root, &initial_head, a, project);
        let i0 = initial.author["image"].clone();
        assert_eq!(initial.saved["image"], i0);
        let initial_body = reference(
            &initial.image["representation"]["body"],
            "raw_body",
            project,
        );
        assert_eq!(raw_object(&root, &initial_body), seed.raw);
        assert_eq!(
            initial.image["representation"]["semantic_digest"],
            json!(db::BlobId::for_bytes(&seed.canonical))
        );
        let expected_initial = observe(&session, [a, b], "created control").await;
        drop(session);
        drop(store);
        let (store, session) = reopen(
            &directory,
            template.clone(),
            locator.clone(),
            "initial noncanonical control",
        )
        .await;
        assert_eq!(
            observe(&session, [a, b], "initial reopened control").await,
            expected_initial
        );

        // 255 B events, then A is the top actual history entry at ordinary CP1.
        for step in 1..=255u64 {
            move_checked(&session, b, a, [200. + step as f64, 300. + step as f64]).await;
            let current = flush_at(&session, &root, step, 0, &published).await;
            let disk = disk_owner(&root, &current, a, project);
            assert_eq!(disk.author, initial.author);
            assert_eq!(disk.saved, initial.saved);
            assert_initial_pin(&session, a, &baseline, &seed.raw);
        }
        move_checked(&session, a, b, [96., 48.]).await;
        let cp1_head = flush_at(&session, &root, 256, 256, &published).await;
        let cp1_a = disk_owner(&root, &cp1_head, a, project);
        assert_ne!(cp1_a.author["image"], i0);
        assert_eq!(cp1_a.saved, initial.saved);
        assert_eq!(cp1_a.image["representation"]["kind"], "full");
        let expected_cp1 = observe(&session, [a, b], "before CP1 reopen").await;
        assert_eq!(expected_cp1.owners[&a].saved, seed.raw);
        assert!(expected_cp1.owners[&a].dirty);
        fs::write(
            directory.join("cp1-head.json"),
            serde_json::to_vec_pretty(&cp1_head).unwrap(),
        )
        .unwrap();
        drop(session);
        drop(store);
        let (store, session) = reopen(
            &directory,
            template.clone(),
            locator.clone(),
            "CP1 canonical edited base",
        )
        .await;
        assert_eq!(
            observe(&session, [a, b], "CP1 fresh control").await,
            expected_cp1
        );

        // Critical cold-base transition: warm Undo could reuse base.original.
        let other = owner_view(&session, b, "before A Undo").await;
        let before_history = session.history_state().unwrap();
        let cursor = session.edit_cursor().unwrap();
        let cid = SystemIdGenerator.generate();
        let undone = session
            .accept_session_edit(
                cid,
                ProjectCommand::Undo,
                "cold Undo A".into(),
                session.current_project_revision().unwrap(),
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(undone.command_id, cid);
        assert_eq!(undone.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(undone.from, cursor);
        assert_eq!(undone.to.seq, cursor.seq + 1);
        assert_eq!(
            session.history_state().unwrap().undo_len,
            before_history.undo_len - 1
        );
        assert_eq!(
            session.history_state().unwrap().redo_len,
            before_history.redo_len + 1
        );
        assert_eq!(owner_view(&session, b, "after A Undo").await, other);
        let undo_a = owner_view(&session, a, "cold A Undo semantic baseline").await;
        assert_eq!(undo_a.canonical_author, seed.canonical);
        assert_eq!(
            undo_a.raw_author, seed.canonical,
            "cold inverse must reach canonical representation for this regression"
        );
        assert_ne!(undo_a.raw_author, seed.raw);
        assert!(!undo_a.dirty);
        assert_eq!(undo_a.author_revision, baseline.author_revision);
        assert_eq!(undo_a.selected, baseline.selected);
        assert_eq!(undo_a.saved, seed.raw);
        let undo_head = flush_at(&session, &root, 257, 256, &published).await;
        let disk = disk_owner(&root, &undo_head, a, project);
        assert_eq!(
            disk.author, initial.author,
            "exact original persistent ImageId/author revision"
        );
        assert_eq!(disk.saved, initial.saved);

        // Do not edit A again; B moves trigger CP2 without an implicit Save.
        for step in 1..=255u64 {
            move_checked(&session, b, a, [600. + step as f64, 900. + step as f64]).await;
            let covered = if step == 255 { 512 } else { 256 };
            let current = flush_at(&session, &root, 257 + step, covered, &published).await;
            let disk = disk_owner(&root, &current, a, project);
            assert_eq!(disk.author, initial.author);
            assert_eq!(disk.saved, initial.saved);
            assert_initial_pin(&session, a, &baseline, &seed.raw);
        }
        let cp2_head = head(&root);
        let cp2_a = disk_owner(&root, &cp2_head, a, project);
        assert_eq!(cp2_a.author["image"], i0);
        assert_eq!(cp2_a.saved, initial.saved);
        assert_eq!(cp2_a.image["representation"]["kind"], "full");
        let reanchored = reference(&cp2_a.image["representation"]["body"], "raw_body", project);
        assert_eq!(raw_object(&root, &reanchored), seed.canonical);
        assert_ne!(
            reanchored.digest, initial_body.digest,
            "same ImageId really reanchored different raw bytes"
        );
        assert_eq!(
            raw_object(&root, &initial_body),
            seed.raw,
            "Saved raw object remains intact"
        );
        let expected_cp2 = observe(&session, [a, b], "CP2 immediate Saved raw read").await;
        assert_eq!(expected_cp2.owners[&a].saved, seed.raw);
        assert!(!expected_cp2.owners[&a].dirty);
        fs::write(directory.join("source-evidence.json"), serde_json::to_vec_pretty(&json!({
            "project":project,"asset":a,"initial_image":i0,"saved_revision":baseline.selected,
            "initial_raw_digest":initial_body.digest,"reanchored_body_digest":reanchored.digest,
            "canonical_semantic_digest":db::BlobId::for_bytes(&seed.canonical),
            "cp1":cp1_head,"cp2":cp2_head,"initial_saved_owner":initial.saved,"cp2_saved_owner":cp2_a.saved,
            "actual_author_events":512,"actual_ordinary_checkpoints":2,"Save_calls_after_Create":0
        })).unwrap()).unwrap();
        drop(session);
        drop(store);
        let (store, session) = reopen(
            &directory,
            template.clone(),
            locator,
            "CP2 Saved raw/semantic Image separation",
        )
        .await;
        assert_eq!(
            observe(&session, [a, b], "CP2 fresh full control").await,
            expected_cp2
        );
        assert_initial_pin(&session, a, &baseline, &seed.raw);
        assert_eq!(disk_owner(&root, &head(&root), a, project), cp2_a);
        assert_eq!(
            template.emitted.lock().unwrap().len(),
            2,
            "reopen must not regenerate initial documents"
        );
        drop(session);
        drop(store);
    });
}
