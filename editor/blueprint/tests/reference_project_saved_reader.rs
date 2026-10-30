//! P4-A0: shared reader contract on real Native files and real browser IndexedDB.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.p4.saved.reader.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory =
                std::path::Path::new("/Volumes/App/codex/cell-a0-exact-saved-20261029/qa/projects")
                    .join(id.to_string());
            std::fs::create_dir_all(&directory).unwrap();
            Self { directory }
        }
        #[cfg(target_arch = "wasm32")]
        Self {}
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
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    ["Graphs/A.bp", "Graphs/B.bp"]
                        .into_iter()
                        .map(|p| ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new(p).unwrap(),
                            display_name: p.into(),
                        })
                        .collect(),
                )
                .unwrap(),
            ))
            .unwrap();
        provider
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
    async fn create(
        &self,
        provider: &ProjectStoreProviderHandle,
        pair: bool,
    ) -> ProjectSessionHandle {
        let request = ProjectCreateRequest {
            name: "R4C1 asset paths".into(),
            #[cfg(not(target_arch = "wasm32"))]
            locator: Some(ProjectLocator::DesktopPath(
                self.directory.join("created.cell"),
            )),
            #[cfg(target_arch = "wasm32")]
            locator: None,
        };
        let request = if pair {
            ProjectLifecycleRequest::create_with_profile(request, PROFILE.into())
        } else {
            ProjectLifecycleRequest::create(request)
        };
        match ProjectLifecycleCommands::trusted_local(provider.as_ref())
            .execute(request)
            .await
            .outcome
        {
            ProjectLifecycleOutcome::Created(session) => session,
            _ => panic!("formal Provider create failed; no fixture fallback"),
        }
    }
}
async fn edit(s: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let id = SystemIdGenerator.generate();
    let from = s.edit_cursor().unwrap();
    let result = s
        .accept_session_edit(
            id,
            command,
            "R4A exact edit".into(),
            s.current_project_revision().unwrap(),
            from,
        )
        .await
        .unwrap();
    assert_eq!(result.command_id, id);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(result.from, from);
    assert_eq!(result.to.seq, from.seq + 1);
    result
}
async fn save(s: &ProjectSessionHandle, settings_only: bool) -> ProjectSessionSaveResult {
    let id = SystemIdGenerator.generate();
    let revision = s.current_project_revision().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let result = if settings_only {
        s.save_settings_session_edits(id, "settings only".into(), revision, cursor)
            .await
    } else {
        s.save_all_session_edits(id, "all".into(), revision, cursor)
            .await
    }
    .unwrap();
    assert_eq!(result.command.command_id, id);
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    result
}
async fn body(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 32 << 20,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn move_bp(s: &ProjectSessionHandle, a: db::AssetId) {
    let before = body(s, a).await;
    let doc = decode_program(
        before
            .document
            .bytes
            .materialize(32 << 20)
            .unwrap()
            .as_ref(),
    )
    .unwrap();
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
    let query = s.query_domain(ProjectDomainQuery::new(a)).await.unwrap();
    edit(
        s,
        ProjectCommand::ApplySemanticAction {
            asset: a,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: graph_semantic_ref(a.into_raw(), graph),
                operation: "blueprint.nodes_move".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.nodes".parse().unwrap(),
                        SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                            node_semantic_ref(a.into_raw(), graph, node),
                        ))]),
                    ),
                    (
                        "blueprint.positions".parse().unwrap(),
                        SemanticValue::List(vec![SemanticValue::List(vec![
                            SemanticValue::Number(96.0),
                            SemanticValue::Number(48.0),
                        ])]),
                    ),
                ]),
                expected_revision: Some(query.document_revision),
                dry_run: false,
            },
        },
    )
    .await;
}

fn limits() -> ProjectSavedDocumentReadLimits {
    ProjectSavedDocumentReadLimits {
        full: ProjectDocumentReadLimits {
            max_full_bytes: 32 << 20,
            max_logical_bytes: 128 << 20,
            max_full_requests: 16,
            max_retained_bytes: 64 << 20,
            max_temporary_bytes: 64 << 20,
        },
        max_storage_read_requests: 256,
        max_storage_metadata_requests: 256,
        max_storage_reserved_bytes: 512 << 20,
        max_reference_visits: 1_000_000,
        max_reference_logical_io_bytes: 2 << 30,
        max_reference_work_bytes: 16 << 30,
        max_reference_stage_bytes: 2 << 30,
        max_reference_resident_bytes: 256 << 20,
    }
}
fn request(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    revision: db::AssetRevisionId,
) -> ProjectFullSavedReadRequest {
    ProjectFullSavedReadRequest {
        project: s.manifest().project_id,
        asset,
        revision,
        expected_published: s.current_project_revision().unwrap(),
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn physical_files(root: &std::path::Path) -> BTreeMap<std::path::PathBuf, db::BlobId> {
    fn walk(
        root: &std::path::Path,
        current: &std::path::Path,
        out: &mut BTreeMap<std::path::PathBuf, db::BlobId>,
    ) {
        for item in std::fs::read_dir(current).unwrap() {
            let p = item.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_owned(),
                    db::BlobId::for_bytes(&std::fs::read(&p).unwrap()),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}
async fn exact_saved_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let catalog = s.current_catalog().unwrap();
    let asset = *catalog.assets.keys().next().unwrap();
    let old = catalog.assets[&asset].current_revision.unwrap();
    let anchor = catalog.revisions[&old]
        .blobs
        .iter()
        .find(|b| b.role == "content")
        .unwrap()
        .clone();
    let legacy = s
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: catalog.project_id,
                asset,
                revision: old,
                expected_project_revision: s.current_project_revision().unwrap(),
                max_bytes: 32 << 20,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(db::BlobId::for_bytes(&legacy.bytes), anchor.blob);
    assert_eq!(legacy.bytes.len() as u64, anchor.len);
    move_bp(&s, asset).await;
    let author = body(&s, asset)
        .await
        .document
        .bytes
        .materialize(32 << 20)
        .unwrap()
        .to_vec();
    assert_ne!(
        author.as_slice(),
        legacy.bytes.as_slice(),
        "accepted tail differs from exact Saved"
    );
    let before = (
        s.edit_cursor().unwrap(),
        s.history_state().unwrap(),
        s.current_catalog().unwrap(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    let files_before = physical_files(&backend.directory.join("created.cell"));
    let mut reader = ProjectFullSavedReader::open(
        s.as_ref(),
        request(&s, asset, old),
        limits(),
        OperationContext::default(),
    )
    .unwrap();
    assert_eq!(reader.source().revision, old);
    assert_eq!(reader.source().content_hash, anchor.blob);
    assert_eq!(reader.read_full().await.unwrap(), legacy.bytes);
    let miss = reader.usage();
    assert!(miss.storage_read_attempts > 0);
    assert!(miss.backend_returned_bytes > anchor.len);
    assert_eq!(reader.read_full().await.unwrap(), legacy.bytes);
    let hit = reader.usage();
    assert_eq!(hit.payload_fetch_attempts, 1);
    assert_eq!(hit.cache_hits, 1);
    assert_eq!(hit.logical_bytes_charged, 2 * anchor.len);
    assert!(
        hit.storage_read_attempts > miss.storage_read_attempts,
        "cache hit still validates physical source"
    );
    assert_eq!(
        before,
        (
            s.edit_cursor().unwrap(),
            s.history_state().unwrap(),
            s.current_catalog().unwrap()
        )
    );
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(
        physical_files(&backend.directory.join("created.cell")),
        files_before,
        "reader must not write any project file"
    );
    // 独立 Provider 的只读原 Port 保留旧 Published；随后原 writer 真正改变 HEAD。
    let observer_provider = backend.provider().await;
    let observer = observer_provider
        .open_project(
            backend.locator(s.manifest().project_id),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .unwrap();
    let mut observed = ProjectFullSavedReader::open(
        observer.as_ref(),
        request(&observer, asset, old),
        limits(),
        OperationContext::default(),
    )
    .unwrap();
    assert_eq!(observed.read_full().await.unwrap(), legacy.bytes);
    let observer_before = observed.usage();
    save(&s, false).await;
    assert!(
        observed.read_full().await.is_err(),
        "cached ReadOnly job must reject external HEAD/generation change"
    );
    assert_eq!(
        observed.usage().retained_bytes,
        observer_before.retained_bytes,
        "retaining cache cannot restore read authority"
    );
    drop(observed);
    drop(observer);
    drop(observer_provider);
    assert_eq!(
        reader.read_full().await.unwrap_err().code(),
        ProjectSessionErrorCode::RevisionConflict
    );
    drop(reader);
    let mut renewed = ProjectFullSavedReader::open(
        s.as_ref(),
        request(&s, asset, old),
        limits(),
        OperationContext::default(),
    )
    .unwrap();
    assert_eq!(renewed.read_full().await.unwrap(), legacy.bytes);
    renewed.cancel();
    assert_eq!(
        renewed.read_full().await.unwrap_err().code(),
        ProjectSessionErrorCode::Cancelled
    );
    drop(renewed);
    let other = *catalog.assets.keys().find(|id| **id != asset).unwrap();
    let mut wrong = request(&s, other, old);
    assert_eq!(
        ProjectFullSavedReader::open(s.as_ref(), wrong, limits(), OperationContext::default())
            .err()
            .unwrap()
            .code(),
        ProjectSessionErrorCode::InvalidTarget
    );
    wrong.project = SystemIdGenerator.generate();
    assert!(
        ProjectFullSavedReader::open(s.as_ref(), wrong, limits(), OperationContext::default())
            .is_err()
    );
    // 已知 retired owner 的历史版本仍由原 Catalog exact record 验证，不触发 GC/pin。
    edit(
        &s,
        ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: asset }],
        },
    )
    .await;
    save(&s, false).await;
    let retired = s.current_catalog().unwrap();
    assert!(!retired.assets.contains_key(&asset));
    assert!(retired.retired_assets.contains_key(&asset));
    let mut retired_reader = ProjectFullSavedReader::open(
        s.as_ref(),
        request(&s, asset, old),
        limits(),
        OperationContext::default(),
    )
    .unwrap();
    assert_eq!(retired_reader.read_full().await.unwrap(), legacy.bytes);
    drop(retired_reader);
    s.flush_session_recovery().await.unwrap();
    let project = s.manifest().project_id;
    drop(s);
    drop(provider);
    // 新 Provider/backend 重开；本测试不声称 OS 进程冷重启。
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    let mut reopened = ProjectFullSavedReader::open(
        s.as_ref(),
        request(&s, asset, old),
        limits(),
        OperationContext::default(),
    )
    .unwrap();
    assert_eq!(reopened.read_full().await.unwrap(), legacy.bytes);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn exact_saved_history_original_provider_and_readonly_reopen() {
    pollster::block_on(exact_saved_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn exact_saved_history_original_provider_and_readonly_reopen() {
    exact_saved_case().await;
}

// 原 Saved API 的 None-meter 委托路径；不依赖旧 legacy create fixture。
async fn legacy_saved_limits_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let catalog = s.current_catalog().unwrap();
    let asset = *catalog.assets.keys().next().unwrap();
    move_bp(&s, asset).await;
    save(&s, false).await;
    let catalog = s.current_catalog().unwrap();
    let revision = catalog.assets[&asset].current_revision.unwrap();
    let anchor = catalog.revisions[&revision]
        .blobs
        .iter()
        .find(|b| b.role == "content")
        .unwrap()
        .clone();
    assert!(anchor.len > 1);
    let expected = body(&s, asset)
        .await
        .document
        .bytes
        .materialize(32 << 20)
        .unwrap()
        .to_vec();
    assert_eq!(db::BlobId::for_bytes(&expected), anchor.blob);
    let before = (
        s.edit_cursor().unwrap(),
        s.history_state().unwrap(),
        catalog.clone(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    let files = physical_files(&backend.directory.join("created.cell"));
    let request = ProjectSavedAuthorDocumentRequest {
        project: catalog.project_id,
        asset,
        revision,
        expected_project_revision: s.current_project_revision().unwrap(),
        max_bytes: anchor.len,
    };
    let cancelled = OperationContext::default();
    cancelled.cancellation.cancel();
    let mut zero = request.clone();
    zero.max_bytes = 0;
    assert_eq!(
        s.read_saved_author_document(zero, cancelled)
            .await
            .unwrap_err()
            .code(),
        ProjectSessionErrorCode::Cancelled
    );
    assert_eq!(
        s.read_saved_author_document(
            request.clone(),
            OperationContext::default().with_budget(anchor.len - 1)
        )
        .await
        .unwrap_err()
        .code(),
        ProjectSessionErrorCode::BudgetExceeded
    );
    let mut tiny = request.clone();
    tiny.max_bytes = anchor.len - 1;
    assert_eq!(
        s.read_saved_author_document(tiny, OperationContext::default())
            .await
            .unwrap_err()
            .code(),
        ProjectSessionErrorCode::BudgetExceeded
    );
    let read = s
        .read_saved_author_document(request, OperationContext::default())
        .await
        .unwrap();
    assert_eq!(read.bytes, expected);
    assert_eq!(read.hash, anchor.blob);
    assert_eq!(
        (read.project, read.asset, read.revision),
        (catalog.project_id, asset, revision)
    );
    assert_eq!(
        before,
        (
            s.edit_cursor().unwrap(),
            s.history_state().unwrap(),
            s.current_catalog().unwrap()
        )
    );
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(
        physical_files(&backend.directory.join("created.cell")),
        files
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn legacy_saved_none_meter_cancel_and_both_budget_sources() {
    pollster::block_on(legacy_saved_limits_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn legacy_saved_none_meter_cancel_and_both_budget_sources() {
    legacy_saved_limits_case().await;
}
