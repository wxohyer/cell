//! Canonical Saved revision remains immutable across a real edit, Undo and reopen.
//! Native Fs, one ordinary public recovery flush; no forced coverage checkpoint.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};

const A_CANONICAL: &[u8] = include_bytes!("fixtures/reference-canonical-saved/A.canonical.bp");
const A_PRETTY: &[u8] = include_bytes!("fixtures/reference-canonical-saved/A.source-pretty.bp");
const B_CANONICAL: &[u8] = include_bytes!("fixtures/reference-canonical-saved/B.canonical.bp");
const B_REVERSED: &[u8] = include_bytes!("fixtures/reference-canonical-saved/B.source-reversed.bp");

const PROFILE: &str = "qa.reference-canonical-saved.v1";
const LIMIT: usize = 32 * 1024 * 1024;
const ROOT: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025";

struct SeedTemplate;
impl ProjectCreationTemplate for SeedTemplate {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        ["Graphs/A.bp", "Graphs/B.bp"]
            .into_iter()
            .map(|path| ProjectTemplateAsset {
                kind: db::AssetKind::Blueprint,
                path: db::AssetPath::new(path).unwrap(),
                display_name: path.into(),
            })
            .collect()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        _: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(match index {
            0 => A_PRETTY,
            1 => B_REVERSED,
            _ => panic!("unexpected seed index"),
        }
        .to_vec())
    }
}
struct Backend {
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        let parent = std::path::Path::new(ROOT).join("p3-r2-saved/tests");
        std::fs::create_dir_all(&parent).unwrap();
        let id: ProjectCommandId = SystemIdGenerator.generate();
        let directory = parent.join(format!("r2-canonical-undo-reopen-{id}"));
        std::fs::create_dir(&directory).unwrap();
        Self { directory }
    }
    fn provider(&self) -> ProjectStoreProviderHandle {
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(SeedTemplate))
            .unwrap();
        provider
    }
    fn locator(&self) -> ProjectLocator {
        ProjectLocator::DesktopPath(self.directory.join("created.cell"))
    }
}
async fn create(backend: &Backend, provider: &ProjectStoreProviderHandle) -> ProjectSessionHandle {
    let request = ProjectLifecycleRequest::create_with_profile(
        ProjectCreateRequest {
            name: "Canonical undo reopen".into(),
            locator: Some(backend.locator()),
        },
        PROFILE.into(),
    );
    let cid = request.command_id;
    let result = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .execute(request)
        .await;
    assert_eq!(result.command_id, cid);
    match result.outcome {
        ProjectLifecycleOutcome::Created(session) => session,
        _ => panic!("formal create did not return Created"),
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
    storage: cell_storage::DesktopFsStorage,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct LongEntry {
    logical_id: db::ChangeSetId,
    creator: ProjectCommandId,
    digest: db::BlobId,
    owner: db::AssetId,
}
impl LongAudit {
    async fn open(backend: &Backend, project: db::ProjectId) -> Self {
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(
                cell_storage::StorageScheme::Project,
                backend.directory.join("created.cell"),
            )
            .build()
            .unwrap();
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
            self.reference(&frame["state"], "state_root")
        };
        let state = self.object(&state_ref).await;
        let history = self
            .object(&self.reference(&state["history"], "history_root"))
            .await;
        assert_eq!(history["undo_count"], 0);
        assert_eq!(history["redo_count"], 1);
        assert!(history["undo"].is_null());
        let node = self
            .object(&self.reference(&history["redo"], "history_node"))
            .await;
        assert_eq!(node["kind"], "leaf");
        let reference = self.reference(&node["entry"], "history_entry");
        let entry = self.object(&reference).await;
        assert_eq!(entry["origin"]["kind"], "single");
        let request = self
            .object(&self.reference(&entry["origin"]["request"], "request"))
            .await;
        assert_eq!(request["kind"], "author");
        let effect = self
            .object(&self.reference(&entry["effect"], "effect"))
            .await;
        assert_eq!(effect["kind"], "domain");
        let row = LongEntry {
            logical_id: serde_json::from_value(entry["logical_id"].clone()).unwrap(),
            creator: serde_json::from_value(request["value"]["command"]["command_id"].clone())
                .unwrap(),
            owner: serde_json::from_value(effect["owner"].clone()).unwrap(),
            digest: reference.digest,
        };
        (vec![], vec![row])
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

#[test]
fn canonical_saved_revision_preserves_pin_across_undo_and_cold_open() {
    pollster::block_on(async {
        let backend = Backend::new();
        let sources = [A_PRETTY, B_REVERSED];
        let hashes = sources.map(db::BlobId::for_bytes);
        for (index, source) in sources.iter().enumerate() {
            let path = backend.directory.join(format!("source-{index}.bp"));
            std::fs::write(&path, source).unwrap();
            assert_eq!(std::fs::read(path).unwrap(), *source);
        }
        assert_ne!(A_PRETTY, A_CANONICAL);
        assert_ne!(B_REVERSED, B_CANONICAL);
        assert_eq!(
            decode_program(A_PRETTY).unwrap(),
            decode_program(A_CANONICAL).unwrap()
        );
        assert_eq!(
            decode_program(B_REVERSED).unwrap(),
            decode_program(B_CANONICAL).unwrap()
        );
        let provider = backend.provider();
        let session = create(&backend, &provider).await;
        let project = session.manifest().project_id;
        let catalog = session.current_catalog().unwrap();
        let find = |path: &str| {
            catalog
                .assets
                .values()
                .find(|v| v.path.as_str() == path)
                .unwrap()
                .id
        };
        let a = find("Graphs/A.bp");
        let b = find("Graphs/B.bp");
        assert_ne!(a, b);
        let pin_a = catalog.assets[&a].current_revision.unwrap();
        let pin_b = catalog.assets[&b].current_revision.unwrap();
        let b_record = catalog.assets[&b].clone();
        let audit = LongAudit::open(&backend, project).await;
        let anchor_a = capture_anchor(&session, &audit, a, pin_a, A_CANONICAL).await;
        let anchor_b = capture_anchor(&session, &audit, b, pin_b, B_CANONICAL).await;
        let b_initial = author(&session, b).await;
        assert_eq!(bytes(&b_initial), B_CANONICAL);
        assert!(!b_initial.document.dirty);
        let a_initial = author(&session, a).await;
        assert_eq!(bytes(&a_initial), A_CANONICAL);
        assert_eq!(a_initial.saved_revision, Some(pin_a));
        assert!(!a_initial.document.dirty);

        let edit = move_node(&session, a, [96.0, 48.0]).await;
        assert_eq!(bytes(&author(&session, a).await), literal_n(A_CANONICAL));
        assert_eq!(session.current_catalog().unwrap().assets[&b], b_record);
        assert_eq!(author(&session, b).await, b_initial);
        let undo_id = SystemIdGenerator.generate();
        let undo = session
            .accept_session_edit(
                undo_id,
                ProjectCommand::Undo,
                "undo original move".into(),
                session.current_project_revision().unwrap(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(undo.command_id, undo_id);
        assert_eq!(undo.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(undo.from, edit.to);
        assert_eq!(undo.to.seq, edit.to.seq + 1);
        let current_a = author(&session, a).await;
        assert_eq!(bytes(&current_a), A_CANONICAL);
        assert_eq!(current_a.saved_revision, Some(pin_a));
        assert_eq!(
            session.current_catalog().unwrap().assets[&a].current_revision,
            Some(pin_a)
        );
        assert_eq!(session.current_catalog().unwrap().assets[&b], b_record);
        assert_eq!(author(&session, b).await, b_initial);
        let history = session.history_state().unwrap();
        assert_eq!(history.undo_len, 0);
        assert_eq!(history.redo_len, 1);
        assert_eq!(session.flush_session_recovery().await.unwrap(), undo.to.seq);
        assert_eq!(
            capture_anchor(&session, &audit, a, pin_a, A_CANONICAL).await,
            anchor_a
        );
        assert_eq!(
            capture_anchor(&session, &audit, b, pin_b, B_CANONICAL).await,
            anchor_b
        );
        let entries = audit.history().await;
        assert!(entries.0.is_empty());
        assert_eq!(entries.1.len(), 1);
        assert_eq!(entries.1[0].creator, edit.command_id);
        assert_eq!(entries.1[0].owner, a);
        // Preserve the entire persistent identity tuple including logical ID and digest.
        let cursor = session.edit_cursor().unwrap();
        drop(audit);
        drop(session);
        drop(provider);
        let provider = backend.provider();
        let session = provider
            .open_project(backend.locator(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let audit = LongAudit::open(&backend, project).await;
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(audit.history().await, entries);
        assert_eq!(bytes(&author(&session, a).await), A_CANONICAL);
        assert_eq!(author(&session, a).await.saved_revision, Some(pin_a));
        assert_eq!(
            session.current_catalog().unwrap().assets[&a].current_revision,
            Some(pin_a)
        );
        assert_eq!(session.current_catalog().unwrap().assets[&b], b_record);
        assert_eq!(author(&session, b).await, b_initial);
        assert_eq!(
            capture_anchor(&session, &audit, a, pin_a, A_CANONICAL).await,
            anchor_a
        );
        assert_eq!(
            capture_anchor(&session, &audit, b, pin_b, B_CANONICAL).await,
            anchor_b
        );
        for (index, original) in sources.iter().enumerate() {
            let actual =
                std::fs::read(backend.directory.join(format!("source-{index}.bp"))).unwrap();
            assert_eq!(actual, *original);
            assert_eq!(db::BlobId::for_bytes(&actual), hashes[index]);
        }
    });
}
