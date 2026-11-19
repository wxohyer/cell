//! 正式 Native Reference provider 的通用导入回归；不构造旧 Session 或注入作品数据。
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
pub(super) const WORKING: &str = "test.import_graph.root.v1";
pub(super) const MAX: usize = 2 << 20;
const ARTIFACT: &str = "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1c-20261101/generic-redesign/reference-import/core-tests";

pub(super) struct GraphRoot {
    bytes: Vec<u8>,
    references: Vec<ProjectDomainAssetReference>,
}
impl GraphRoot {
    pub(super) fn open(owner: AssetId, bytes: &[u8]) -> Result<Self, ProjectCommandError> {
        GraphAdapter.validate_document(bytes)?;
        let document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.asset != Some(owner) {
            return Err(invalid("typed import owner mismatch"));
        }
        Ok(Self {
            bytes: serde_json::to_vec(&document).map_err(invalid)?,
            references: GraphAdapter.referenced_assets(bytes)?,
        })
    }
}
impl ProjectDomainWorkingState for GraphRoot {
    fn schema(&self) -> &str {
        WORKING
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        Err(invalid("immutable import fixture"))
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Err(invalid("immutable import fixture"))
    }
    fn encode(&self) -> Vec<u8> {
        self.bytes.clone()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
}

fn provider(dir: &std::path::Path) -> DesktopProjectStoreProvider {
    let provider = DesktopProjectStoreProvider::with_user_state_root(dir.join("user-state"));
    provider
        .register_domain_adapters(vec![Arc::new(GraphAdapter)])
        .unwrap();
    provider
}
async fn create() -> (
    std::path::PathBuf,
    DesktopProjectStoreProvider,
    ProjectSessionHandle,
) {
    std::fs::create_dir_all(ARTIFACT).unwrap();
    let dir = tempfile::tempdir_in(ARTIFACT).unwrap().keep();
    println!("REFERENCE_IMPORT_CORE_ROOT={}", dir.display());
    let provider = provider(&dir);
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "generic native import".into(),
            locator: Some(ProjectLocator::DesktopPath(dir.join("actual.cell"))),
        }))
        .await
        .into_session()
        .expect("formal Native Reference create");
    assert!(session.current_catalog().unwrap().assets.is_empty());
    assert_eq!(session.manifest().format_version, 1);
    (dir, provider, session)
}
fn destination(session: &ProjectSessionHandle) -> ProjectEntryRef {
    ProjectEntryRef::Project {
        id: session.manifest().project_id,
    }
}
async fn author(session: &ProjectSessionHandle, asset: AssetId) -> Vec<u8> {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: MAX as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .document
        .bytes
        .materialize(MAX)
        .unwrap()
        .to_vec()
}
async fn main_entrypoint(session: &ProjectSessionHandle) -> Option<AssetId> {
    session
        .query_entrypoint(ProjectEntrypointQuery {
            project: session.manifest().project_id,
            expected_revision: session.current_project_revision().unwrap(),
            role: "main".into(),
        })
        .await
        .unwrap()
        .entry
        .map(|entry| entry.asset)
}
async fn edit(session: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let result = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "generic import history".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    result
}
async fn save(session: &ProjectSessionHandle) {
    let prepared = session
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "generic import exact Save".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let result = session.apply_prepared_session_save(prepared).await.unwrap();
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert_eq!(
        session.flush_session_recovery().await.unwrap(),
        session.edit_cursor().unwrap().seq
    );
}
async fn material_graph(
    session: &ProjectSessionHandle,
    aux: bool,
) -> (ImportRun, SealedImport, ImportCandidateGraph) {
    let context = OperationContext::default();
    let run = session
        .begin_import(
            ImportBudget::default(),
            session.current_project_revision().unwrap(),
            context.clone(),
        )
        .await
        .unwrap();
    let mut model = candidate("model", AssetKind::Model);
    if aux {
        let blob = session
            .stage_import_blob(&run, &[BLOCK_BYTE; BLOCK_BYTES], context.clone())
            .await
            .unwrap();
        model.blobs.push(ImportCandidateBlob {
            role: "geometry/0".into(),
            blob,
        });
    }
    model.bindings.insert(
        "material".into(),
        ImportAssetTarget::Candidate {
            key: key("middle"),
            pinned: true,
        },
    );
    let mut middle = candidate("middle", AssetKind::Material);
    middle.bindings.insert(
        "material".into(),
        ImportAssetTarget::Candidate {
            key: key("leaf"),
            pinned: true,
        },
    );
    let graph = ImportCandidateGraph {
        assets: vec![model, middle, candidate("leaf", AssetKind::Material)],
        ..Default::default()
    };
    let seal = session.seal_import(&run, context).await.unwrap();
    (run, seal, graph)
}

#[test]
fn reference_import_native_multirole_transitive_pin_history_save_and_cold() {
    pollster::block_on(async {
        let (dir, _provider, session) = create().await;
        let head = dir.join("actual.cell/.cell/HEAD.json");
        let before_head = std::fs::read(&head).unwrap();
        let before_cursor = session.edit_cursor().unwrap();
        let before_history = session.history_state().unwrap();
        let (run, seal, graph) = material_graph(&session, true).await;
        assert_eq!(session.edit_cursor().unwrap(), before_cursor);
        assert_eq!(session.history_state().unwrap(), before_history);
        assert!(session.current_catalog().unwrap().assets.is_empty());
        let prepared = session
            .prepare_import_graph(
                seal,
                graph,
                destination(&session),
                "native transitive graph".into(),
                session.current_project_revision().unwrap(),
                OperationContext::default(),
            )
            .await
            .unwrap();
        let imported = prepared.preview().imported_assets.clone();
        let query = prepared
            .author_result_query(1 << 20)
            .expect("original Author result query");
        let ticket = prepared.outcome_ticket().unwrap();
        assert_eq!(session.edit_cursor().unwrap(), before_cursor);
        assert!(session.current_catalog().unwrap().assets.is_empty());
        let result = session
            .accept_prepared_session_edit(prepared, before_cursor)
            .await
            .unwrap();
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.from, before_cursor);
        assert_eq!(result.to.seq, before_cursor.seq + 1);
        assert_eq!(
            std::fs::read(&head).unwrap(),
            before_head,
            "Accepted must not claim Published"
        );
        assert!(
            !session
                .retire_import_if_not_published(&run, OperationContext::default())
                .await
                .unwrap()
        );
        let receipt = session
            .prepared_session_edit_outcome(&ticket, before_cursor)
            .await
            .unwrap()
            .expect("original prepared Author receipt");
        assert_eq!(receipt, result);
        let settled = session
            .query_command_result(&query, &OperationContext::default())
            .unwrap();
        let ProjectCommandResultState::Settled { fact, .. } = settled else {
            panic!("original accepted fact not retained");
        };
        assert_eq!(fact.command_id, result.command_id);
        assert_eq!(fact.from, before_cursor);
        assert_eq!(fact.to, result.to);
        let model = imported[&key("model")].asset;
        let middle = imported[&key("middle")].asset;
        let leaf = imported[&key("leaf")].asset;
        let bytes = author(&session, model).await;
        let doc: Document = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc.asset, Some(model));
        assert_eq!(doc.blobs.len(), 1);
        assert_eq!(doc.bindings["material"].asset, middle);
        assert_eq!(
            doc.bindings["material"].revision,
            imported[&key("middle")].revision
        );
        assert_eq!(session.current_catalog().unwrap().dependencies.len(), 2);
        assert!(
            session
                .current_catalog()
                .unwrap()
                .assets
                .values()
                .all(|asset| asset.current_revision.is_none())
        );
        edit(&session, ProjectCommand::Undo).await;
        assert!(session.current_catalog().unwrap().assets.is_empty());
        edit(&session, ProjectCommand::Redo).await;
        assert_eq!(author(&session, model).await, bytes);
        session
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Model],
            })
            .unwrap();
        let dependencies = session.current_catalog().unwrap().dependencies.clone();
        assert_eq!(dependencies.len(), 2);
        assert_eq!(main_entrypoint(&session).await, None);
        edit(
            &session,
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(model),
            },
        )
        .await;
        assert_eq!(main_entrypoint(&session).await, Some(model));
        assert_eq!(
            session.current_catalog().unwrap().dependencies,
            dependencies
        );
        assert_eq!(std::fs::read(&head).unwrap(), before_head);
        edit(&session, ProjectCommand::Undo).await;
        assert_eq!(main_entrypoint(&session).await, None);
        assert_eq!(session.current_catalog().unwrap().assets.len(), 3);
        assert_eq!(
            session.current_catalog().unwrap().dependencies,
            dependencies
        );
        assert_eq!(author(&session, model).await, bytes);
        edit(&session, ProjectCommand::Redo).await;
        assert_eq!(main_entrypoint(&session).await, Some(model));
        assert_eq!(
            session.current_catalog().unwrap().dependencies,
            dependencies
        );
        save(&session).await;
        let catalog = session.current_catalog().unwrap();
        let model_saved = catalog.assets[&model].current_revision.unwrap();
        assert_eq!(
            catalog.revisions[&model_saved].blobs.len(),
            2,
            "Save preserves content plus archive role"
        );
        let old_middle = imported[&key("middle")].revision.unwrap();
        let old = session
            .read_saved_author_document(
                ProjectSavedAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset: middle,
                    revision: old_middle,
                    expected_project_revision: session.current_project_revision().unwrap(),
                    max_bytes: MAX as u64,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let old: Document = serde_json::from_slice(&old.bytes).unwrap();
        assert_eq!(old.bindings["material"].asset, leaf);
        let cold_provider = provider(&dir.join("cold-reader"));
        let cold = cold_provider
            .open_project(
                ProjectLocator::DesktopPath(dir.join("actual.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        assert_eq!(author(&cold, model).await, bytes);
        assert_eq!(main_entrypoint(&cold).await, Some(model));
        assert_eq!(cold.current_catalog().unwrap(), catalog);
        assert_eq!(
            cold.history_state().unwrap(),
            session.history_state().unwrap()
        );
        drop(cold);
        edit(
            &session,
            ProjectCommand::CreateFolder {
                parent: destination(&session),
                name: "Copies".into(),
            },
        )
        .await;
        edit(
            &session,
            ProjectCommand::DuplicateAssets {
                assets: vec![model, middle, leaf],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("Copies").unwrap(),
                },
            },
        )
        .await;
        let copied = session
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|record| {
                record.path.as_str().starts_with("Copies/") && record.kind == AssetKind::Model
            })
            .unwrap()
            .id;
        let copied_bytes = author(&session, copied).await;
        let copied_doc: Document = serde_json::from_slice(&copied_bytes).unwrap();
        assert_eq!(copied_doc.blobs, doc.blobs);
        assert_ne!(copied_doc.asset, doc.asset);
        save(&session).await;
        let cold_provider = provider(&dir.join("copy-cold-reader"));
        let cold = cold_provider
            .open_project(
                ProjectLocator::DesktopPath(dir.join("actual.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        assert_eq!(author(&cold, copied).await, copied_bytes);
    });
}

#[test]
fn reference_import_native_same_revision_new_cursor_rejects_original_staging() {
    pollster::block_on(async {
        let (_dir, _provider, session) = create().await;
        let revision = session.current_project_revision().unwrap();
        let (_run, seal, graph) = material_graph(&session, false).await;
        edit(
            &session,
            ProjectCommand::CreateFolder {
                parent: destination(&session),
                name: "new-author".into(),
            },
        )
        .await;
        assert_eq!(session.current_project_revision().unwrap(), revision);
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let result = session
            .prepare_import_graph(
                seal,
                graph,
                destination(&session),
                "stale original graph".into(),
                revision,
                OperationContext::default(),
            )
            .await;
        assert!(result.is_err());
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        assert!(session.current_catalog().unwrap().assets.is_empty());
    });
}

#[test]
fn reference_import_native_unused_block_budget_and_foreign_run_are_atomic() {
    pollster::block_on(async {
        let (_dir, _provider, session) = create().await;
        let context = OperationContext::default();
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let run = session
            .begin_import(
                ImportBudget {
                    chunk_bytes: 16,
                    total_bytes: 16,
                    chunks: 1,
                },
                session.current_project_revision().unwrap(),
                context.clone(),
            )
            .await
            .unwrap();
        assert!(
            session
                .stage_import_blob(&run, &[0; 17], context.clone())
                .await
                .is_err()
        );
        session
            .stage_import_blob(&run, &[BLOCK_BYTE; 16], context.clone())
            .await
            .unwrap();
        let seal = session.seal_import(&run, context.clone()).await.unwrap();
        let result = session
            .prepare_import_graph(
                seal,
                ImportCandidateGraph {
                    assets: vec![candidate("unused", AssetKind::Material)],
                    ..Default::default()
                },
                destination(&session),
                "unused block".into(),
                session.current_project_revision().unwrap(),
                context.clone(),
            )
            .await;
        assert!(result.is_err());
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        assert!(session.current_catalog().unwrap().assets.is_empty());
        let (_other_dir, _other_provider, other) = create().await;
        assert!(
            other
                .stage_import_blob(&run, b"foreign", context.clone())
                .await
                .is_err()
        );
        session.cancel_import(&run, context).await.unwrap();
    });
}

#[test]
fn reference_import_native_born_unsaved_multirole_copy_uses_author_snapshot_and_cold() {
    pollster::block_on(async {
        let (dir, _provider, session) = create().await;
        let (_run, seal, graph) = material_graph(&session, true).await;
        let prepared = session
            .prepare_import_graph(
                seal,
                graph,
                destination(&session),
                "born author graph".into(),
                session.current_project_revision().unwrap(),
                OperationContext::default(),
            )
            .await
            .unwrap();
        let imported = prepared.preview().imported_assets.clone();
        let accepted = session
            .accept_prepared_session_edit(prepared, session.edit_cursor().unwrap())
            .await
            .unwrap();
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            accepted.diagnostics
        );
        let model = imported[&key("model")].asset;
        let original: Document = serde_json::from_slice(&author(&session, model).await).unwrap();
        assert!(
            session
                .current_catalog()
                .unwrap()
                .assets
                .values()
                .all(|asset| asset.current_revision.is_none())
        );
        edit(
            &session,
            ProjectCommand::CreateFolder {
                parent: destination(&session),
                name: "UnsavedCopies".into(),
            },
        )
        .await;
        edit(
            &session,
            ProjectCommand::DuplicateAssets {
                assets: imported.values().map(|identity| identity.asset).collect(),
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("UnsavedCopies").unwrap(),
                },
            },
        )
        .await;
        let catalog = session.current_catalog().unwrap();
        assert_eq!(catalog.assets.len(), 6);
        assert!(
            catalog
                .assets
                .values()
                .all(|asset| asset.current_revision.is_none()),
            "copy must not infer Saved from an imported immutable-version record"
        );
        let copied = catalog
            .assets
            .values()
            .find(|asset| {
                asset.kind == AssetKind::Model && asset.path.as_str().starts_with("UnsavedCopies/")
            })
            .unwrap()
            .id;
        let bytes = author(&session, copied).await;
        let copied_doc: Document = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(copied_doc.asset, Some(copied));
        assert_eq!(copied_doc.blobs, original.blobs);
        assert_ne!(
            copied_doc.bindings["material"].asset,
            original.bindings["material"].asset
        );
        edit(&session, ProjectCommand::Undo).await;
        assert_eq!(session.current_catalog().unwrap().assets.len(), 3);
        edit(&session, ProjectCommand::Redo).await;
        assert_eq!(author(&session, copied).await, bytes);
        save(&session).await;
        let catalog = session.current_catalog().unwrap();
        let selected = catalog.assets[&copied].current_revision.unwrap();
        assert_eq!(catalog.revisions[&selected].blobs.len(), 2);
        let cold_provider = provider(&dir.join("born-copy-cold"));
        let cold = cold_provider
            .open_project(
                ProjectLocator::DesktopPath(dir.join("actual.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        assert_eq!(author(&cold, copied).await, bytes);
        assert_eq!(cold.current_catalog().unwrap(), catalog);
        assert_eq!(
            cold.history_state().unwrap(),
            session.history_state().unwrap()
        );
    });
}

#[test]
fn reference_import_native_corrupt_auxiliary_rejects_cold_and_preserves_memory_author() {
    pollster::block_on(async {
        let (dir, _provider, session) = create().await;
        let (_run, seal, graph) = material_graph(&session, true).await;
        let prepared = session
            .prepare_import_graph(
                seal,
                graph,
                destination(&session),
                "auxiliary integrity boundary".into(),
                session.current_project_revision().unwrap(),
                OperationContext::default(),
            )
            .await
            .unwrap();
        let model = prepared.preview().imported_assets[&key("model")].asset;
        let accepted = session
            .accept_prepared_session_edit(prepared, session.edit_cursor().unwrap())
            .await
            .unwrap();
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            accepted.diagnostics
        );
        save(&session).await;
        let bytes = author(&session, model).await;
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let document: Document = serde_json::from_slice(&bytes).unwrap();
        let blob = document.blobs[0].blob.hex();
        let path = dir
            .join("actual.cell/.cell/objects")
            .join(&blob[..2])
            .join(&blob);
        let mut damaged = std::fs::read(&path).unwrap();
        damaged[0] ^= 1;
        std::fs::write(&path, damaged).unwrap();
        // 外部损坏不能成为用旧磁盘状态覆盖当前已接受作者的理由。
        assert_eq!(author(&session, model).await, bytes);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        let cold_provider = provider(&dir.join("corrupt-aux-cold"));
        let result = cold_provider
            .open_project(
                ProjectLocator::DesktopPath(dir.join("actual.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await;
        assert!(
            result.is_err(),
            "current v4 cold cannot discard or ignore a bad required auxiliary object"
        );
    });
}

#[derive(Default)]
struct EnvironmentProbe {
    prepared: std::sync::atomic::AtomicBool,
    owned: AtomicUsize,
    codecs: AtomicUsize,
    schemas: AtomicUsize,
}
struct EnvironmentAdapter {
    probe: Arc<EnvironmentProbe>,
    cost: u64,
}
impl ProjectDomainAdapter for EnvironmentAdapter {
    fn domain(&self) -> SemanticName {
        GraphAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        GraphAdapter.supports(kind)
    }
    fn prepare_environment(
        &self,
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        if self.probe.prepared.load(Ordering::SeqCst) {
            return Ok(());
        }
        budget.reserve(self.cost, self.cost, self.cost)?;
        self.probe.owned.fetch_add(1, Ordering::SeqCst);
        self.probe.prepared.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.require_prepared()?;
        GraphAdapter.create_document(owner)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.require_prepared()?;
        self.probe.codecs.fetch_add(1, Ordering::SeqCst);
        GraphAdapter.validate_document(bytes)
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(invalid("read environment fixture"))
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        self.require_prepared()?;
        GraphAdapter.referenced_assets(bytes)
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        self.require_prepared()?;
        self.probe.schemas.fetch_add(1, Ordering::SeqCst);
        Ok(ProjectDomainSchema {
            schema_version: 1,
            domain: self.domain(),
            operations: Vec::new(),
        })
    }
    fn query_snapshot_with_project(
        &self,
        _: db::ProjectId,
        _: AssetId,
        _: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        self.require_prepared()?;
        Ok(cell_semantics::SemanticSnapshot::new(
            self.domain(),
            revision,
        ))
    }
}
impl EnvironmentAdapter {
    fn require_prepared(&self) -> Result<(), ProjectCommandError> {
        if self.probe.prepared.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(invalid(
                "first owned environment was accessed before its original read-job reservation",
            ))
        }
    }
}

#[test]
fn reference_read_job_prepares_replaced_adapter_before_first_codec_and_schema() {
    pollster::block_on(async {
        let (_dir, _provider, session) = create().await;
        let (_run, seal, graph) = material_graph(&session, false).await;
        let prepared = session
            .prepare_import_graph(
                seal,
                graph,
                destination(&session),
                "environment source".into(),
                session.current_project_revision().unwrap(),
                OperationContext::default(),
            )
            .await
            .unwrap();
        let model = prepared.preview().imported_assets[&key("model")].asset;
        assert_eq!(
            session
                .accept_prepared_session_edit(prepared, session.edit_cursor().unwrap())
                .await
                .unwrap()
                .status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        let expected = author(&session, model).await;
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let denied = Arc::new(EnvironmentProbe::default());
        session
            .configure_domain_adapter(Arc::new(EnvironmentAdapter {
                probe: denied.clone(),
                cost: u64::MAX,
            }))
            .unwrap();
        let error = session
            .query_domain(ProjectDomainQuery::new(model))
            .await
            .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::BudgetExceeded);
        assert_eq!(denied.owned.load(Ordering::SeqCst), 0);
        assert_eq!(denied.codecs.load(Ordering::SeqCst), 0);
        assert_eq!(denied.schemas.load(Ordering::SeqCst), 0);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        let allowed = Arc::new(EnvironmentProbe::default());
        session
            .configure_domain_adapter(Arc::new(EnvironmentAdapter {
                probe: allowed.clone(),
                cost: 4096,
            }))
            .unwrap();
        session
            .query_domain(ProjectDomainQuery::new(model))
            .await
            .unwrap();
        assert_eq!(allowed.owned.load(Ordering::SeqCst), 1);
        assert!(allowed.codecs.load(Ordering::SeqCst) > 0);
        assert_eq!(allowed.schemas.load(Ordering::SeqCst), 1);
        session
            .query_domain(ProjectDomainQuery::new(model))
            .await
            .unwrap();
        assert_eq!(
            allowed.owned.load(Ordering::SeqCst),
            1,
            "a repeated read reuses only the already paid same Adapter environment"
        );
        assert_eq!(author(&session, model).await, expected);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
    });
}

struct ExactSourceQueryAdapter {
    exact: ImportAssetIdentity,
}
impl ProjectDomainAdapter for ExactSourceQueryAdapter {
    fn domain(&self) -> SemanticName {
        GraphAdapter.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Model
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        GraphAdapter.create_document(owner)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        GraphAdapter.validate_document(bytes)
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(invalid("exact query fixture"))
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(ProjectDomainSchema {
            schema_version: 1,
            domain: self.domain(),
            operations: Vec::new(),
        })
    }
    fn query_source_requirements(
        &self,
        _: AssetId,
        _: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        if descriptors
            .get(self.exact.asset, self.exact.revision)
            .is_some()
        {
            Ok(ProjectDomainRelationCheck::Complete)
        } else {
            Ok(ProjectDomainRelationCheck::Require(vec![
                ProjectDomainAssetReference {
                    asset: self.exact.asset,
                    expected_kind: Some(AssetKind::Material),
                    pinned_revision: self.exact.revision,
                },
            ]))
        }
    }
    fn query_snapshot_with_sources(
        &self,
        _: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        let document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.asset != Some(asset) || document.bindings.get("material") != Some(&self.exact) {
            return Err(invalid("query did not read the exact saved model binding"));
        }
        let descriptor = descriptors
            .get(self.exact.asset, self.exact.revision)
            .ok_or_else(|| invalid("query did not resolve the exact material"))?;
        let digest = db::BlobId::for_bytes(&descriptor.bytes);
        let mut snapshot = cell_semantics::SemanticSnapshot::new(self.domain(), revision);
        let kind: SemanticName = "test.packed_query".parse().unwrap();
        snapshot.nodes.push(cell_semantics::SemanticNode {
            reference: SemanticRef::persistent(kind.clone(), asset.into_raw()),
            kind,
            label: digest.to_string(),
            description: None,
            state: Default::default(),
            properties: Default::default(),
            relations: Vec::new(),
            affordances: Vec::new(),
            origin: None,
        });
        Ok(snapshot)
    }
}

#[test]
fn packed_saved_domain_queries_read_the_model_and_exact_material_without_loose_objects() {
    pollster::block_on(async {
        let (dir, _provider, session) = create().await;
        let (_run, seal, graph) = material_graph(&session, false).await;
        let prepared = session
            .prepare_import_graph(
                seal,
                graph,
                destination(&session),
                "packed saved query".into(),
                session.current_project_revision().unwrap(),
                OperationContext::default(),
            )
            .await
            .unwrap();
        let model = prepared.preview().imported_assets[&key("model")].asset;
        let exact = prepared.preview().imported_assets[&key("middle")];
        let imported = session
            .accept_prepared_session_edit(prepared, session.edit_cursor().unwrap())
            .await
            .unwrap();
        assert_eq!(imported.status, ProjectSessionEditStatus::AcceptedInSession);
        save(&session).await;
        let catalog = session.current_catalog().unwrap();
        let content = |revision: db::AssetRevisionId| {
            catalog.revisions[&revision]
                .blobs
                .iter()
                .find(|blob| blob.role == "content")
                .unwrap()
                .blob
        };
        let material = content(exact.revision.unwrap());
        let root_path = dir.join("actual.cell");
        for digest in [
            content(catalog.assets[&model].current_revision.unwrap()),
            material,
        ] {
            let hex = digest.hex();
            assert!(
                !root_path
                    .join(".cell/objects")
                    .join(&hex[..2])
                    .join(hex)
                    .exists()
            );
        }
        drop(session);
        crate::finish_idle_project_object_collection();
        let cold = provider(&dir.join("query-reader"))
            .open_project(
                ProjectLocator::DesktopPath(root_path.clone()),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        cold.configure_domain_adapter(Arc::new(ExactSourceQueryAdapter { exact }))
            .unwrap();
        let head = root_path.join(".cell/HEAD.json");
        let before = std::fs::read(&head).unwrap();
        let cursor = cold.edit_cursor().unwrap();
        let request = ProjectDomainQuery::new(model);
        let full = cold.query_saved_domain(request.clone()).await.unwrap();
        let projected = cold
            .query_saved_projected_domain(request, Default::default())
            .await
            .unwrap();
        assert!(full.read_only && projected.read_only);
        assert_eq!(full.document_revision, 0);
        assert_eq!(projected.document_revision, 0);
        assert_eq!(full.snapshot.nodes.len(), 1);
        assert_eq!(projected.nodes.len(), 1);
        assert_eq!(full.snapshot.nodes[0].label, material.to_string());
        assert_eq!(projected.nodes[0].label, material.to_string());
        assert_eq!(cold.edit_cursor().unwrap(), cursor);
        assert_eq!(std::fs::read(&head).unwrap(), before);
    });
}
struct EncodeProbeRoot {
    root: GraphRoot,
    encodes: Arc<AtomicUsize>,
}
impl ProjectDomainWorkingState for EncodeProbeRoot {
    fn schema(&self) -> &str {
        self.root.schema()
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.root.encoded_size_upper_bound()
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.root.prepare_action(asset, revision, request)
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        self.root.transition(value, reverse)
    }
    fn encode(&self) -> Vec<u8> {
        self.encodes.fetch_add(1, Ordering::SeqCst);
        self.root.encode()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        self.root.referenced_assets()
    }
}

#[test]
fn reference_read_job_exact_target_environment_precedes_lazy_author_encode() {
    pollster::block_on(async {
        let (dir, _provider, session) = create().await;
        let (_run, seal, graph) = material_graph(&session, false).await;
        let prepared = session
            .prepare_import_graph(
                seal,
                graph,
                destination(&session),
                "exact environment source".into(),
                session.current_project_revision().unwrap(),
                OperationContext::default(),
            )
            .await
            .unwrap();
        let imported = prepared.preview().imported_assets.clone();
        assert_eq!(
            session
                .accept_prepared_session_edit(prepared, session.edit_cursor().unwrap())
                .await
                .unwrap()
                .status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        save(&session).await;
        let model = imported[&key("model")].asset;
        let target = imported[&key("middle")].asset;
        let source = author(&session, model).await;
        let target_bytes = author(&session, target).await;
        let catalog = session.current_catalog().unwrap();
        let revision = catalog.assets[&target].current_revision.unwrap();
        let mut copies = BTreeMap::new();
        for asset in catalog.assets.keys() {
            let image = session
                .read_author_document(
                    ProjectAuthorDocumentRequest {
                        project: session.manifest().project_id,
                        asset: *asset,
                        expected_project_revision: session.current_project_revision().unwrap(),
                        max_bytes: MAX as u64,
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            copies.insert(*asset, image.document);
        }
        let encodes = Arc::new(AtomicUsize::new(0));
        // 只读投影来自正式Native作者/保存快照；替换lazy编码探针不安装到Session，不声明作者提交。
        let mut state = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        state.working_copies = copies;
        state.validate().unwrap();
        state.working_copies.get_mut(&target).unwrap().bytes =
            ProjectDocumentBytes::from_working_state(Arc::new(EncodeProbeRoot {
                root: GraphRoot::open(target, &target_bytes).unwrap(),
                encodes: encodes.clone(),
            }));
        assert_eq!(
            encodes.load(Ordering::SeqCst),
            0,
            "lazy probe is installed only after the actual saved-state fixture validation"
        );
        let owner = Arc::new(ExactSourceQueryAdapter {
            exact: ImportAssetIdentity {
                asset: target,
                revision: Some(revision),
            },
        });
        let probe = Arc::new(EnvironmentProbe::default());
        let adapters: Vec<Arc<dyn ProjectDomainAdapter>> = vec![
            owner.clone(),
            Arc::new(EnvironmentAdapter {
                probe: probe.clone(),
                cost: u64::MAX,
            }),
        ];
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount_read_only(StorageScheme::Project, dir.join("actual.cell"))
            .build()
            .unwrap();
        let principal = state
            .catalog
            .policies
            .rules()
            .find_map(|rule| match &rule.subject {
                SubjectSelector::Principal(principal) => Some(PrincipalContext::new(*principal)),
                _ => None,
            })
            .expect("formal project owner policy");
        let mut job = crate::reference_format::Budget::cold();
        let result = crate::domain_relations::resolve_query_sources_with_budget(
            &storage,
            &state,
            &principal,
            &adapters,
            crate::domain_relations::DomainSourceDocument {
                adapter: owner.as_ref(),
                asset: model,
                bytes: &source,
            },
            &OperationContext::default(),
            &mut job,
        )
        .await;
        assert_eq!(result.unwrap_err().code, ProjectErrorCode::BudgetExceeded);
        assert_eq!(probe.owned.load(Ordering::SeqCst), 0);
        assert_eq!(probe.codecs.load(Ordering::SeqCst), 0);
        assert_eq!(
            encodes.load(Ordering::SeqCst),
            0,
            "target environment denial must precede lazy author len/hash/bytes access"
        );
    });
}

#[test]
fn reference_import_capability_reports_real_producer_and_read_only_denial() {
    pollster::block_on(async {
        let (dir, _provider, session) = create().await;
        let query = |session: &ProjectSessionHandle| ProjectEffectiveCapabilitiesQuery {
            project: session.manifest().project_id,
            expected_revision: session.current_project_revision().unwrap(),
            expected_cursor: session.edit_cursor().unwrap(),
            asset: None,
            create_kinds: Vec::new(),
        };
        let current = session
            .query_effective_capabilities(query(&session))
            .await
            .unwrap();
        let import = current
            .commands
            .iter()
            .find(|row| row.tag == "import_resource_graph")
            .unwrap();
        assert!(import.implemented && import.authorized && import.supported);
        assert!(import.reason.is_none());
        assert!(!current.normal_project_ready);
        let readonly_provider = provider(&dir.join("read-only-capability"));
        let readonly = readonly_provider
            .open_project(
                ProjectLocator::DesktopPath(dir.join("actual.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        let current = readonly
            .query_effective_capabilities(query(&readonly))
            .await
            .unwrap();
        let import = current
            .commands
            .iter()
            .find(|row| row.tag == "import_resource_graph")
            .unwrap();
        assert!(import.implemented && import.authorized && !import.supported);
        assert_eq!(import.reason.as_deref(), Some("read_only"));
    });
}
