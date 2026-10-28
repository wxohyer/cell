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
const PROFILE: &str = "qa.p4.full.reader.pair.v1";

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let id: ProjectCommandId = SystemIdGenerator.generate();
            let directory = std::path::Path::new(
                "/Volumes/App/codex/cell-p4-p6-prep-20261029/qa/p4-reader/projects",
            )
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
fn read_request(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectFullAuthorReadRequest {
    ProjectFullAuthorReadRequest {
        project: s.manifest().project_id,
        asset,
        expected_published: s.current_project_revision().unwrap(),
        expected_cursor: s.edit_cursor().unwrap(),
    }
}
fn generous() -> ProjectDocumentReadLimits {
    ProjectDocumentReadLimits {
        max_full_bytes: 32 << 20,
        max_logical_bytes: 128 << 20,
        max_full_requests: 8,
        max_retained_bytes: 32 << 20,
        max_temporary_bytes: 32 << 20,
    }
}
fn open_reader(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    limits: ProjectDocumentReadLimits,
) -> ProjectFullAuthorReader<'_> {
    ProjectFullAuthorReader::open_author(
        s.as_ref(),
        read_request(s, asset),
        limits,
        OperationContext::default(),
    )
    .unwrap()
}
async fn reader_case() {
    let backend = Backend::new();
    let provider = backend.provider().await;
    let s = backend.create(&provider, true).await;
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    // 正式语义命令建立已确认的作者根；reader 本身不补建 working copy。
    move_bp(&s, asset).await;
    let expected = body(&s, asset)
        .await
        .document
        .bytes
        .materialize(32 << 20)
        .unwrap()
        .to_vec();
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let catalog = s.current_catalog().unwrap();
    let mut reader = open_reader(&s, asset, generous());
    assert_eq!(reader.source().asset, asset);
    assert_eq!(reader.source().cursor, cursor);
    assert_eq!(reader.read_full().unwrap(), expected);
    let bound = reader.usage().retained_bytes_bound;
    assert!(bound >= expected.len() as u64);
    assert_eq!(reader.read_full().unwrap(), expected);
    assert_eq!(reader.usage().logical_bytes_charged, 2 * bound);
    assert_eq!(reader.usage().materialize_requests, 2);
    assert_eq!(reader.usage().physical_io_bytes, 0);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.current_catalog().unwrap(), catalog);
    reader.cancel();
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::Cancelled
    );
    assert_eq!(reader.usage().full_requests, 3);
    assert_eq!(reader.usage().materialize_requests, 2);
    drop(reader);
    for limits in [
        ProjectDocumentReadLimits {
            max_full_bytes: bound - 1,
            ..generous()
        },
        ProjectDocumentReadLimits {
            max_temporary_bytes: bound - 1,
            ..generous()
        },
        ProjectDocumentReadLimits {
            max_logical_bytes: bound - 1,
            ..generous()
        },
        ProjectDocumentReadLimits {
            max_full_requests: 0,
            ..generous()
        },
    ] {
        let mut reader = open_reader(&s, asset, limits);
        assert_eq!(
            reader.read_full().unwrap_err().code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert_eq!(reader.usage().materialize_requests, 0);
        assert_eq!(reader.usage().logical_bytes_charged, 0);
    }
    let mut reader = open_reader(
        &s,
        asset,
        ProjectDocumentReadLimits {
            max_logical_bytes: bound,
            ..generous()
        },
    );
    assert_eq!(reader.read_full().unwrap(), expected);
    assert_eq!(
        reader.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::BudgetExceeded
    );
    assert_eq!(reader.usage().logical_bytes_charged, bound);
    drop(reader);
    let retained_error = ProjectFullAuthorReader::open_author(
        s.as_ref(),
        read_request(&s, asset),
        ProjectDocumentReadLimits {
            max_retained_bytes: bound - 1,
            ..generous()
        },
        OperationContext::default(),
    )
    .err()
    .expect("retained bound must reject before Full");
    assert_eq!(
        retained_error.code(),
        ProjectSessionErrorCode::BudgetExceeded
    );
    let mut context_limited = ProjectFullAuthorReader::open_author(
        s.as_ref(),
        read_request(&s, asset),
        generous(),
        OperationContext::default().with_budget(bound),
    )
    .unwrap();
    assert_eq!(context_limited.read_full().unwrap(), expected);
    assert_eq!(
        context_limited.read_full().unwrap_err().code(),
        ProjectSessionErrorCode::BudgetExceeded
    );
    assert_eq!(context_limited.usage().logical_bytes_charged, bound);
    drop(context_limited);
    let mut stale = open_reader(&s, asset, generous());
    edit(&s, ProjectCommand::Undo).await;
    assert_eq!(
        stale.read_full().unwrap(),
        expected,
        "retained original root remains coherent across ordinary Undo"
    );
    drop(stale);
    edit(&s, ProjectCommand::Redo).await;
    assert_eq!(
        open_reader(&s, asset, generous()).read_full().unwrap(),
        expected
    );
    save(&s, false).await;
    s.flush_session_recovery().await.unwrap();
    let project = s.manifest().project_id;
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    // 冷开后先比较完整正文，再经正式命令恢复驻留作者根；不要求 reader 接 Saved。
    assert_eq!(
        body(&s, asset)
            .await
            .document
            .bytes
            .materialize(32 << 20)
            .unwrap(),
        expected
    );
    edit(&s, ProjectCommand::Undo).await;
    let cold_document = body(&s, asset).await;
    let cold_expected = cold_document.document.bytes.materialize(32 << 20).unwrap();
    assert_eq!(
        open_reader(&s, asset, generous()).read_full().unwrap(),
        cold_expected
    );
    let mut lifecycle_reader = open_reader(&s, asset, generous());
    let before_discard = (
        s.edit_cursor().unwrap(),
        s.history_state().unwrap(),
        s.current_catalog().unwrap(),
    );
    let discard_result = s
        .discard_all_session_edits(
            SystemIdGenerator.generate(),
            "P4 explicit lifecycle invalidation".into(),
            project,
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        discard_result.command.status,
        ProjectCommandStatus::Unsupported
    );
    assert_eq!(discard_result.command.diagnostics.len(), 1);
    assert_eq!(
        discard_result.command.diagnostics[0].code,
        ProjectErrorCode::Unsupported
    );
    assert_eq!(
        before_discard,
        (
            s.edit_cursor().unwrap(),
            s.history_state().unwrap(),
            s.current_catalog().unwrap()
        )
    );
    assert_eq!(
        lifecycle_reader.read_full().unwrap(),
        cold_expected,
        "unsupported discard must retain the original author root"
    );
    drop(lifecycle_reader);
    s.flush_session_recovery().await.unwrap();
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shared_full_author_reader_real_provider_limits_history_and_cold() {
    pollster::block_on(reader_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn shared_full_author_reader_real_provider_limits_history_and_cold() {
    reader_case().await;
}
