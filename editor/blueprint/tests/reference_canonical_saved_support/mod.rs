//! Test-only helpers adapted from reference_project_loop; all writes use the formal Session.
use super::*;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};

const PROFILE: &str = "qa.reference-canonical-saved.v1";
const LIMIT: usize = 32 * 1024 * 1024;
const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025";

struct SeedTemplate {
    assets: Vec<ProjectTemplateAsset>,
    reversed: bool,
}
impl SeedTemplate {
    fn new(assets: Vec<ProjectTemplateAsset>, reversed: bool) -> Self {
        Self { assets, reversed }
    }
}
impl ProjectCreationTemplate for SeedTemplate {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        self.assets.clone()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        _asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let source = match (index, self.reversed) {
            (0, false) => A_REVERSED,
            (1, false) => B_PRETTY,
            (0, true) => A_PRETTY,
            (1, true) => B_REVERSED,
            _ => panic!("unexpected seed index"),
        };
        Ok(source.to_vec())
    }
}
struct Backend {
    reversed: bool,
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new(case: &str, reversed: bool) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let parent = std::path::Path::new(ROOT).join("p3-r2-saved/tests");
            std::fs::create_dir_all(&parent).unwrap();
            let unique: ProjectCommandId = SystemIdGenerator.generate();
            let directory = parent.join(format!("{case}-{unique}"));
            std::fs::create_dir(&directory).unwrap();
            println!("reference loop task-owned Fs root={}", directory.display());
            Self {
                directory,
                reversed,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = case;
            println!("reference loop real WebProvider/IDB; use isolated QA profile/origin");
            Self { reversed }
        }
    }
    async fn provider(&self) -> ProjectStoreProviderHandle {
        #[cfg(not(target_arch = "wasm32"))]
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        #[cfg(target_arch = "wasm32")]
        let provider: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(SeedTemplate::new(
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
                self.reversed,
            )))
            .unwrap();
        provider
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
        let bytes = cell_project::read_packed_object_for_test(
            &self.storage,
            self.project,
            r.digest,
            r.length,
        )
        .await
        .unwrap();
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
                        let id = match request["kind"].as_str().unwrap() {
                            "author" => request["value"]["command"]["command_id"].clone(),
                            "save" => request["value"]["command_id"].clone(),
                            other => panic!("unexpected history request kind {other}"),
                        };
                        let creator = serde_json::from_value(id).unwrap();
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

async fn capture_anchor(
    session: &ProjectSessionHandle,
    audit: &LongAudit,
    asset: db::AssetId,
    revision: db::AssetRevisionId,
    golden: &[u8],
) -> db::AssetRevision {
    let head = audit.head().await;
    let publication = audit
        .object(&audit.reference(&head["root_view"]["published_commit"], "published_commit"))
        .await;
    let value = audit
        .object(&audit.reference(&publication["catalog"], "catalog"))
        .await;
    let disk: db::ResourceCatalog = serde_json::from_value(value).unwrap();
    let record = disk
        .revisions
        .get(&revision)
        .expect("physical exact revision")
        .clone();
    assert_eq!(
        session.current_catalog().unwrap().revisions.get(&revision),
        Some(&record)
    );
    assert_eq!(record.asset_id, asset);
    assert_eq!(record.blobs.len(), 1);
    let content = &record.blobs[0];
    assert_eq!(content.role, "content");
    assert_eq!(content.blob, db::BlobId::for_bytes(golden));
    assert_eq!(content.len, golden.len() as u64);
    let raw = cell_project::read_packed_object_for_test(
        &audit.storage,
        audit.project,
        content.blob,
        content.len,
    )
    .await
    .unwrap();
    assert_eq!(
        raw, golden,
        "actual raw CAS content must match independent literal"
    );
    let public = session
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
        .unwrap();
    assert_eq!(public.asset, asset);
    assert_eq!(public.revision, revision);
    assert_eq!(public.hash, content.blob);
    assert_eq!(public.bytes, raw);
    assert!(public.references.is_empty());
    record
}

async fn move_node(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
    position: [f64; 2],
) -> ProjectSessionEditResult {
    let before = session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    let body = bytes(&author(session, asset).await);
    let doc = decode_program(&body).unwrap();
    let graph = GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    };
    let node = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes[0]
        .id;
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
                        position.into_iter().map(SemanticValue::Number).collect(),
                    )]),
                ),
            ]),
            expected_revision: Some(before.document_revision),
            dry_run: false,
        };
    let cid = SystemIdGenerator.generate();
    let from = session.edit_cursor().unwrap();
    let result = session
        .accept_session_edit(
            cid,
            ProjectCommand::ApplySemanticAction { asset, request },
            "canonical fixture move".into(),
            session.current_project_revision().unwrap(),
            from,
        )
        .await
        .unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, from);
    assert_eq!(result.to.seq, from.seq + 1);
    result
}

fn literal_n(seed: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(seed).unwrap();
    let before = "\"position\": [\n                      16.0,\n                      -0.0\n                    ]";
    let after = "\"position\": [\n                      96.0,\n                      48.0\n                    ]";
    assert_eq!(text.matches(before).count(), 1);
    text.replacen(before, after, 1).into_bytes()
}

async fn create_and_save(reversed: bool) {
    let backend = Backend::new("r2-canonical", reversed);
    let sources = if reversed {
        [A_PRETTY, B_REVERSED]
    } else {
        [A_REVERSED, B_PRETTY]
    };
    let source_hashes = sources.map(db::BlobId::for_bytes);
    #[cfg(not(target_arch = "wasm32"))]
    for (index, source) in sources.iter().enumerate() {
        let path = backend.directory.join(format!("source-{index}.bp"));
        std::fs::write(&path, source).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), *source);
    }
    let provider = backend.provider().await;
    let session = create(&backend, &provider, true).await;
    let project = session.manifest().project_id;
    let audit = LongAudit::open(&backend, project).await;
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
    let a0 = catalog.assets[&a].current_revision.unwrap();
    let b0 = catalog.assets[&b].current_revision.unwrap();
    let _initial_a = capture_anchor(&session, &audit, a, a0, A_CANONICAL).await;
    let initial_b = capture_anchor(&session, &audit, b, b0, B_CANONICAL).await;
    assert_eq!(bytes(&author(&session, a).await), A_CANONICAL);
    assert_eq!(bytes(&author(&session, b).await), B_CANONICAL);
    assert!(!author(&session, a).await.document.dirty);
    assert!(!author(&session, b).await.document.dirty);
    assert_eq!(audit.history().await, (vec![], vec![]));
    let edit = move_node(&session, a, [96.0, 48.0]).await;
    let edit_history = session.history_state().unwrap();
    assert_eq!(edit_history.undo_len, 1);
    assert_eq!(edit_history.redo_len, 0);
    let expected = literal_n(A_CANONICAL);
    assert_eq!(bytes(&author(&session, a).await), expected);
    let result = session
        .save_document_session_edits(
            SystemIdGenerator.generate(),
            a,
            "manual canonical save".into(),
            session.current_project_revision().unwrap(),
            edit.to,
        )
        .await
        .unwrap();
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(session.edit_cursor().unwrap(), edit.to);
    let a1 = session.current_catalog().unwrap().assets[&a]
        .current_revision
        .unwrap();
    assert_ne!(a1, a0);
    let a_saved = capture_anchor(&session, &audit, a, a1, &expected).await;
    assert_eq!(
        capture_anchor(&session, &audit, b, b0, B_CANONICAL).await,
        initial_b
    );
    assert_eq!(
        session.current_catalog().unwrap().assets[&b].current_revision,
        Some(b0)
    );
    let history = session.history_state().unwrap();
    assert_eq!(history.undo_len, edit_history.undo_len + 1);
    assert_eq!(history.redo_len, 0);
    drop(audit);
    drop(session);
    drop(provider);
    let provider = backend.provider().await;
    let session = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    let audit = LongAudit::open(&backend, project).await;
    assert_eq!(
        capture_anchor(&session, &audit, a, a1, &expected).await,
        a_saved
    );
    assert_eq!(
        capture_anchor(&session, &audit, b, b0, B_CANONICAL).await,
        initial_b
    );
    assert_eq!(bytes(&author(&session, a).await), expected);
    assert_eq!(bytes(&author(&session, b).await), B_CANONICAL);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.edit_cursor().unwrap(), edit.to);
    #[cfg(not(target_arch = "wasm32"))]
    for (index, original) in sources.iter().enumerate() {
        let actual = std::fs::read(backend.directory.join(format!("source-{index}.bp"))).unwrap();
        assert_eq!(actual, *original);
        assert_eq!(db::BlobId::for_bytes(&actual), source_hashes[index]);
    }
    #[cfg(target_arch = "wasm32")]
    assert_eq!(sources.map(db::BlobId::for_bytes), source_hashes);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_create_and_save_store_literal_canonical_content() {
    pollster::block_on(async {
        create_and_save(false).await;
        create_and_save(true).await;
    });
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn formal_create_and_save_store_literal_canonical_content() {
    create_and_save(false).await;
    create_and_save(true).await;
}

async fn move_history(session: &ProjectSessionHandle, undo: bool) -> ProjectSessionEditResult {
    let cid = SystemIdGenerator.generate();
    let result = session
        .accept_session_edit(
            cid,
            if undo {
                ProjectCommand::Undo
            } else {
                ProjectCommand::Redo
            },
            "R2 history".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.command_id, cid);
    result
}
async fn preserve(session: &ProjectSessionHandle, asset: db::AssetId) {
    let plan = session
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Document(asset),
            ProjectSessionSaveHistory::Preserve,
            "R2 preserve".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        session
            .apply_prepared_session_save(plan)
            .await
            .unwrap()
            .command
            .status,
        ProjectCommandStatus::Applied
    );
}

async fn two_coverage_checkpoints() {
    let backend = Backend::new("r2-coverage", false);
    let provider = backend.provider().await;
    let session = create(&backend, &provider, true).await;
    let project = session.manifest().project_id;
    let catalog = session.current_catalog().unwrap();
    let a = catalog
        .assets
        .values()
        .find(|v| v.path.as_str() == "Graphs/A.bp")
        .unwrap()
        .id;
    let b = catalog
        .assets
        .values()
        .find(|v| v.path.as_str() == "Graphs/B.bp")
        .unwrap()
        .id;
    let a0 = catalog.assets[&a].current_revision.unwrap();
    let b0 = catalog.assets[&b].current_revision.unwrap();
    let first = move_node(&session, a, [96., 48.]).await;
    let save_cid = SystemIdGenerator.generate();
    let save = session
        .save_document_session_edits(
            save_cid,
            a,
            "R2 manual".into(),
            session.current_project_revision().unwrap(),
            first.to,
        )
        .await
        .unwrap();
    assert_eq!(save.command.status, ProjectCommandStatus::Applied);
    let manual = session.current_catalog().unwrap().assets[&a]
        .current_revision
        .unwrap();
    let audit = LongAudit::open(&backend, project).await;
    let expected = literal_n(A_CANONICAL);
    let manual_record = capture_anchor(&session, &audit, a, manual, &expected).await;
    let b_record = capture_anchor(&session, &audit, b, b0, B_CANONICAL).await;
    let saved_cp = audit.checkpoint(&audit.head().await).await;
    move_node(&session, a, [192., 96.]).await;
    move_node(&session, b, [256., 128.]).await;
    move_history(&session, true).await;
    move_history(&session, true).await;
    move_history(&session, true).await; // UndoSave
    assert_eq!(bytes(&author(&session, a).await), expected);
    assert_eq!(author(&session, a).await.saved_revision, Some(a0));
    assert!(author(&session, a).await.document.dirty);
    let redo_before = session.history_state().unwrap();
    preserve(&session, a).await;
    assert_eq!(session.history_state().unwrap(), redo_before);
    let auto = session.current_catalog().unwrap().assets[&a]
        .current_revision
        .unwrap();
    assert_ne!(manual, auto);
    let auto_record = capture_anchor(&session, &audit, a, auto, &expected).await;
    let physical_head = audit.head().await;
    let physical_publication = physical_head["root_view"]["published_commit"].clone();
    let preserve_cp = audit.checkpoint(&physical_head).await;
    let preserve_checkpoint = audit
        .object(&audit.reference(&physical_head["root_view"]["checkpoint"], "checkpoint"))
        .await;
    let preserve_proof = preserve_checkpoint["save_proof"].clone();
    assert!(!preserve_proof.is_null());
    move_history(&session, false).await; // RedoSave selects the original logical pin.
    assert_eq!(author(&session, a).await.saved_revision, Some(manual));
    assert_eq!(bytes(&author(&session, a).await), expected);
    assert_eq!(
        session.current_catalog().unwrap().assets[&b].current_revision,
        Some(b0)
    );
    let mut undo_ids = vec![first.command_id, save_cid];
    let mut redo_ids = Vec::new();
    let mut cps = std::collections::BTreeSet::new();
    for i in 0..1000 {
        match i % 10 {
            8 => {
                move_history(&session, true).await;
                redo_ids.push(undo_ids.pop().unwrap());
            }
            9 => {
                move_history(&session, false).await;
                undo_ids.push(redo_ids.pop().unwrap());
            }
            _ => {
                let n = i as f64 + 1.0;
                let edit = move_node(&session, b, [300. + n, 200. + n * 0.5]).await;
                undo_ids.push(edit.command_id);
                redo_ids.clear();
            }
        }
        let h = audit.head().await;
        assert_eq!(h["root_view"]["published_commit"], physical_publication);
        let cp = audit.checkpoint(&h).await;
        if cp.0 > preserve_cp.0 && cp != saved_cp && cp != preserve_cp {
            let checkpoint = audit
                .object(&audit.reference(&h["root_view"]["checkpoint"], "checkpoint"))
                .await;
            assert_eq!(checkpoint["save_proof"], preserve_proof);
            cps.insert(cp);
        }
    }
    let cursor = session.edit_cursor().unwrap();
    assert_eq!(session.flush_session_recovery().await.unwrap(), cursor.seq);
    let final_head = audit.head().await;
    let cp = audit.checkpoint(&final_head).await;
    if cp.0 > preserve_cp.0 && cp != saved_cp && cp != preserve_cp {
        let checkpoint = audit
            .object(&audit.reference(&final_head["root_view"]["checkpoint"], "checkpoint"))
            .await;
        assert_eq!(checkpoint["save_proof"], preserve_proof);
        cps.insert(cp);
    }
    assert!(
        cps.len() >= 2,
        "two distinct actual positive coverage CPs: {cps:?}"
    );
    let mut sequences = cps.iter().map(|p| p.0).collect::<Vec<_>>();
    sequences.sort_unstable();
    sequences.dedup();
    assert!(sequences.len() >= 2, "coverage sequences must advance");
    let entries = audit.history().await;
    assert_eq!(
        entries.0.iter().map(|e| e.creator).collect::<Vec<_>>(),
        undo_ids
    );
    assert_eq!(
        entries.1.iter().map(|e| e.creator).collect::<Vec<_>>(),
        redo_ids
    );
    let ids: std::collections::BTreeSet<_> = entries
        .0
        .iter()
        .chain(&entries.1)
        .map(|e| e.logical_id)
        .collect();
    assert_eq!(ids.len(), entries.0.len() + entries.1.len());
    let before_b = bytes(&author(&session, b).await);
    let history = session.history_state().unwrap();
    drop(audit);
    drop(session);
    drop(provider);
    let provider = backend.provider().await;
    let session = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    let audit = LongAudit::open(&backend, project).await;
    assert_eq!(
        audit.head().await["root_view"]["published_commit"],
        physical_publication
    );
    assert_eq!(
        capture_anchor(&session, &audit, a, auto, &expected).await,
        auto_record
    );
    assert_eq!(
        capture_anchor(&session, &audit, a, manual, &expected).await,
        manual_record
    );
    let exact_manual = session
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project,
                asset: a,
                revision: manual,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(exact_manual.bytes, expected);
    assert_eq!(manual_record.blobs[0].blob, exact_manual.hash);
    assert_eq!(author(&session, a).await.saved_revision, Some(manual));
    assert_eq!(bytes(&author(&session, a).await), expected);
    assert_eq!(bytes(&author(&session, b).await), before_b);
    assert_eq!(
        capture_anchor(&session, &audit, b, b0, B_CANONICAL).await,
        b_record
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(audit.history().await, entries);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn two_real_coverage_cps_keep_manual_selection_through_undo_preserve_redo_and_cold_open() {
    pollster::block_on(two_coverage_checkpoints());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn two_real_coverage_cps_keep_manual_selection_through_undo_preserve_redo_and_cold_open() {
    two_coverage_checkpoints().await;
}

#[cfg(not(target_arch = "wasm32"))]
mod concurrency;
