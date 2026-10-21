//! Resolver regressions through the real Project authority and production domain adapters.
use super::*;
use crate::test_session::TestSessionCell;
use blueprint_editor::{
    BehaviorSlot, BindingDeclaration, BindingKind, BlueprintDefinition, EmbeddedBehavior,
};
use cell_3d::document::{SceneBehaviorResource, SceneDocument};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, Storage, StorageScheme, VirtualPath};
use db::{AssetRecord, AssetRevision, ProjectManifest, ResourceCatalog};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Authority = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

#[test]
fn run_read_backoff_real_mutex_contention_keeps_the_original_request() {
    let gate = std::sync::Arc::new(std::sync::Mutex::new(()));
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let worker_gate = gate.clone();
    let worker = std::thread::spawn(move || {
        let _guard = worker_gate.lock().unwrap();
        held_tx.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(70));
    });
    held_rx.recv().unwrap();
    let mut ids = SequenceIdGenerator::new(98760000);
    let query = ProjectEntrypointQuery {
        project: ids.generate(),
        expected_revision: ProjectRevision::new(19),
        role: "main".into(),
    };
    let mut attempts = 0;
    let result = pollster::block_on(read_with_backoff(&OperationContext::default(), || {
        attempts += 1;
        let original = query.clone();
        std::future::ready(match gate.try_lock() {
            Ok(_guard) => Ok(original),
            Err(_) => Err(error(
                ProjectSessionErrorCode::Busy,
                "resource session is busy",
            )),
        })
    }))
    .unwrap();
    worker.join().unwrap();
    assert!((2..=9).contains(&attempts));
    assert_eq!(result, query);
}

#[test]
fn run_read_backoff_late_stage_retains_completed_closure_and_authority() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let baseline = f.port.baseline();
        *f.port.late_busy.borrow_mut() = Some((f.dependency, 3));
        let input = f
            .resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
            .await
            .unwrap();
        assert_eq!(input.project_revision, baseline.0);
        assert_eq!(
            f.port
                .author_reads
                .borrow()
                .iter()
                .filter(|id| **id == f.root)
                .count(),
            1,
            "a late Busy must not repeat already completed root reads"
        );
        assert_eq!(f.port.late_busy.borrow().unwrap().1, 0);
        assert_eq!(
            f.port.baseline(),
            baseline,
            "read retries never write, cancel readers or move the baseline"
        );
    });
}

#[test]
fn run_read_backoff_bound_cancellation_and_non_busy_errors_never_replay_reads() {
    let context = OperationContext::default();
    let mut attempts = 0;
    let cause = pollster::block_on(read_with_backoff::<(), _, _>(&context, || {
        attempts += 1;
        std::future::ready(Err(error(ProjectSessionErrorCode::Busy, "still busy")))
    }))
    .unwrap_err();
    assert_eq!(cause.code(), ProjectSessionErrorCode::Busy);
    assert_eq!(attempts, 9);
    let mut denied = 0;
    let cause = pollster::block_on(read_with_backoff::<(), _, _>(&context, || {
        denied += 1;
        std::future::ready(Err(error(
            ProjectSessionErrorCode::PermissionDenied,
            "view revoked",
        )))
    }))
    .unwrap_err();
    assert_eq!(denied, 1);
    assert_eq!(cause.code(), ProjectSessionErrorCode::PermissionDenied);
    let cancelled = OperationContext::default();
    let mut calls = 0;
    let cause = pollster::block_on(read_with_backoff::<(), _, _>(&cancelled, || {
        calls += 1;
        cancelled.cancellation.cancel();
        std::future::ready(Err(error(
            ProjectSessionErrorCode::Busy,
            "busy before cancellation",
        )))
    }))
    .unwrap_err();
    assert_eq!(calls, 1);
    assert_eq!(cause.code(), ProjectSessionErrorCode::Cancelled);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MetadataBatchReply {
    #[default]
    Unsupported,
    Valid,
    Duplicate,
    Missing,
    Unexpected,
    WrongKind,
    WrongPath,
    WrongSavedRevision,
    AdvanceRevision,
    Denied,
    Busy,
    BudgetExceeded,
}

/// Only transports calls and injects a real concurrent command at a read boundary.
/// Author bytes, authorization, revisions and history are owned by ProjectResourceSession.
struct Port {
    authority: Rc<TestSessionCell<Authority>>,
    principal: PrincipalContext,
    manifest: ProjectManifest,
    after_author: RefCell<Option<ProjectCommand>>,
    late_busy: RefCell<Option<(AssetId, u8)>>,
    author_reads: RefCell<Vec<AssetId>>,
    metadata_reads: RefCell<Vec<AssetId>>,
    metadata_batches: RefCell<Vec<(ProjectId, ProjectRevision, Vec<AssetId>)>>,
    metadata_batch_reply: Cell<MetadataBatchReply>,
    advance_revision_on_batch: Cell<usize>,
    cancel_after_metadata: RefCell<Option<cell_storage::CancellationToken>>,
    explorer_reads: Cell<usize>,
    reject_explorer: Cell<bool>,
    #[cfg(feature = "memory-authoring-test")]
    memory_after_author: RefCell<Option<ProjectCommand>>,
}
impl Port {
    #[cfg(feature = "memory-authoring-test")]
    async fn accept(&self, command: ProjectCommand) {
        let request = ProjectSessionEditRequest {
            command: self.request(command),
            expected: self.authority.borrow().edit_cursor(),
        };
        let mut authority = self.authority.checkout();
        let result = authority.accept_in_session(&request).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
    }
    fn revision(&self) -> ProjectRevision {
        self.authority.borrow().revision()
    }
    fn request(&self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: self.revision(),
            principal: self.principal.clone(),
            label: "运行解析回归中的并发作品命令".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn command(&self, command: ProjectCommand) {
        let request = self.request(command);
        let mut authority = self.authority.checkout();
        let result = authority.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    }
    fn baseline(
        &self,
    ) -> (
        ProjectRevision,
        ProjectResourceState,
        ProjectHistoryState,
        Vec<u8>,
    ) {
        let authority = self.authority.borrow();
        let head = authority
            .storage()
            .read(&path(".cell/HEAD.json"), &OperationContext::default())
            .unwrap();
        (
            authority.revision(),
            authority.state().clone(),
            authority.history_state(),
            head,
        )
    }
}
fn command_error(e: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("real fixture query", e.code, e.message)
}
impl ProjectSessionQueryPort for Port {
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        #[cfg(feature = "memory-authoring-test")]
        {
            Ok(Some(self.authority.borrow().edit_cursor()))
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            Ok(None)
        }
    }
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.explorer_reads.set(self.explorer_reads.get() + 1);
        if self.reject_explorer.get() {
            return Err(error(
                ProjectSessionErrorCode::Internal,
                "freeze must not project Explorer",
            ));
        }
        let a = self.authority.borrow();
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            a.state(),
            a.revision(),
            false,
        ))
    }
    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        Ok(self.revision())
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(self.authority.borrow().state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.authority.borrow().history_state())
    }
    fn query_entrypoint(
        &self,
        query: ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, ProjectEntrypointView> {
        Box::pin(async move {
            let authority = self.authority.checkout();
            authority
                .query_entrypoint(&self.principal, &query)
                .await
                .map_err(command_error)
        })
    }
    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            self.metadata_reads.borrow_mut().push(asset);
            if let Some((blocked, remaining)) = self.late_busy.borrow_mut().as_mut()
                && *blocked == asset
                && *remaining > 0
            {
                *remaining -= 1;
                return Err(error(
                    ProjectSessionErrorCode::Busy,
                    "same-session reader owns authority",
                ));
            }
            let authority = self.authority.checkout();
            authority
                .read_asset_metadata(&self.principal, project, asset, revision)
                .await
                .map_err(command_error)
        })
    }
    fn read_asset_metadata_batch(
        &self,
        project: ProjectId,
        assets: Vec<AssetId>,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, Vec<AuthorizedAssetEntry>> {
        Box::pin(async move {
            self.metadata_batches
                .borrow_mut()
                .push((project, revision, assets.clone()));
            let mode = self.metadata_batch_reply.get();
            let rejected = match mode {
                MetadataBatchReply::Unsupported => Some(ProjectSessionErrorCode::Unsupported),
                MetadataBatchReply::Denied => Some(ProjectSessionErrorCode::PermissionDenied),
                MetadataBatchReply::Busy => Some(ProjectSessionErrorCode::Busy),
                MetadataBatchReply::BudgetExceeded => Some(ProjectSessionErrorCode::BudgetExceeded),
                _ => None,
            };
            if let Some(code) = rejected {
                return Err(error(code, "controlled metadata batch reply"));
            }
            let mut response = {
                let authority = self.authority.checkout();
                authority
                    .read_asset_metadata_batch(&self.principal, project, &assets, revision)
                    .await
                    .map_err(command_error)?
            };
            match mode {
                MetadataBatchReply::Duplicate => response.push(response[0].clone()),
                MetadataBatchReply::Missing => {
                    response.pop();
                }
                MetadataBatchReply::Unexpected => {
                    response[0].asset = cell_id::SystemIdGenerator.generate()
                }
                MetadataBatchReply::WrongKind => response[0].kind = AssetKind::Material,
                MetadataBatchReply::WrongPath => {
                    response[0].relative_path = db::AssetPath::new("Other.scene").unwrap()
                }
                MetadataBatchReply::WrongSavedRevision => response[0].saved_revision = None,
                MetadataBatchReply::AdvanceRevision
                    if self.metadata_batches.borrow().len()
                        == self.advance_revision_on_batch.get() =>
                {
                    self.command(ProjectCommand::CreateCheckpoint {
                        message: "metadata boundary race".into(),
                    })
                    .await
                }
                _ => {}
            }
            if let Some(token) = self.cancel_after_metadata.borrow_mut().take() {
                token.cancel();
            }
            Ok(response)
        })
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.author_reads.borrow_mut().push(request.asset);
            let document = {
                let authority = self.authority.checkout();
                authority
                    .read_author_document(&self.principal, &request, &context)
                    .await?
            };
            let injected = self.after_author.borrow_mut().take();
            if let Some(command) = injected {
                self.command(command).await;
            }
            #[cfg(feature = "memory-authoring-test")]
            {
                let injected = self.memory_after_author.borrow_mut().take();
                if let Some(command) = injected {
                    self.accept(command).await;
                }
            }
            Ok(document)
        })
    }
    fn saved_publication_snapshot(
        &self,
        project: ProjectId,
        expected: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectSavedPublicationSnapshot> {
        Box::pin(async move {
            let authority = self.authority.checkout();
            authority
                .saved_publication_snapshot(&self.principal, project, expected)
                .await
        })
    }
    fn read_saved_publication_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            let authority = self.authority.checkout();
            authority
                .read_saved_publication_blob(&self.principal, &request, &context)
                .await
        })
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            let authority = self.authority.checkout();
            authority
                .read_resource_blob(&self.principal, &request, &context)
                .await
        })
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        Ok(self.authority.borrow().edit_cursor())
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.authority.borrow().session_author_image(
            &self.principal,
            project,
            asset,
            revision,
            cursor,
            max_bytes,
        )
    }
}
impl ProjectSessionAdapterPort for Port {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.authority
            .borrow_mut()
            .register_domain_adapter(adapter)
            .map_err(command_error)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self.authority.borrow().domain_adapter_count())
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(self.authority.borrow().domain_adapter_names())
    }
}
impl ProjectSessionCommandPort for Port {
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        Box::pin(async move {
            let request = self.request(command);
            let mut authority = self.authority.checkout();
            Ok(authority.execute(&request).await)
        })
    }
}
impl ProjectSessionExternalPort for Port {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}
fn object(storage: &MemoryStorage, bytes: &[u8]) -> BlobId {
    let hash = BlobId::for_bytes(bytes);
    let hex = hash.hex();
    storage
        .write_atomic(
            &path(&format!(".cell/objects/{}/{hex}", &hex[..2])),
            bytes,
            &OperationContext::default(),
        )
        .unwrap();
    hash
}
fn record(
    asset: AssetId,
    kind: AssetKind,
    name: &str,
    revision: Option<AssetRevisionId>,
) -> AssetRecord {
    serde_json::from_value(serde_json::json!({"id":asset,"kind":kind,"path":name,"display_name":name,"tags":[],"current_revision":revision,"created_at":"2026-09-29T00:00:00Z","updated_at":"2026-09-29T00:00:00Z"})).unwrap()
}
fn revision(
    storage: &MemoryStorage,
    id: AssetRevisionId,
    asset: AssetId,
    parent: Option<AssetRevisionId>,
    principal: &PrincipalContext,
    bytes: &[u8],
) -> AssetRevision {
    let hash = object(storage, bytes);
    serde_json::from_value(serde_json::json!({"id":id,"asset_id":asset,"parent":parent,"author":principal.principal(),"created_at":"2026-09-29T00:00:00Z","message":"运行输入保存基线","blobs":[{"role":"content","blob":hash,"len":bytes.len()}]})).unwrap()
}
struct Fixture {
    port: Port,
    root: AssetId,
    dependency: AssetId,
    unsupported: AssetId,
    old: AssetRevisionId,
    current: AssetRevisionId,
    saved: Vec<u8>,
    draft: Vec<u8>,
}
impl Fixture {
    #[cfg(feature = "memory-authoring-test")]
    fn memory_command(&self) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset: self.root,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: scene_editor::scene_root_ref(self.root),
                operation: "scene.entity_create".parse().unwrap(),
                arguments: BTreeMap::from([(
                    "scene.name".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("Accepted memory entity".into()),
                )]),
                expected_revision: Some(
                    self.port.authority.borrow().state().working_copies[&self.root].revision,
                ),
                dry_run: false,
            },
        }
    }
    async fn new() -> Self {
        Self::with_frontier(0, 0, 0).await
    }
    async fn with_frontier(extra_assets: usize, display_bytes: usize, extra_rules: usize) -> Self {
        let mut ids = SequenceIdGenerator::new(98_000_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = ids.generate();
        let dependency = ids.generate();
        let saved_root = ids.generate();
        let old = ids.generate();
        let current = ids.generate();
        let unsupported = ids.generate();
        let mut scene = SceneDocument::new("Saved root");

        let mut definition = BlueprintDefinition::new(ids.generate());
        let mut slot = BehaviorSlot::default();
        for (name, pin) in [("Historical", Some(old)), ("Floating", None)] {
            let id = ids.generate();
            definition.bindings.push(BindingDeclaration {
                id,
                name: name.into(),
                kind: BindingKind::Resource,
            });
            slot.resources.insert(
                id,
                SceneBehaviorResource {
                    asset: dependency,
                    revision: pin,
                    kind: AssetKind::Scene,
                },
            );
        }
        let extras: Vec<(AssetId, AssetRevisionId)> = (0..extra_assets)
            .map(|_| (ids.generate(), ids.generate()))
            .collect();
        for (index, (asset, _)) in extras.iter().enumerate() {
            let binding = ids.generate();
            definition.bindings.push(BindingDeclaration {
                id: binding,
                name: format!("Extra {index}"),
                kind: BindingKind::Resource,
            });
            slot.resources.insert(
                binding,
                SceneBehaviorResource {
                    asset: *asset,
                    revision: None,
                    kind: AssetKind::Scene,
                },
            );
        }
        scene.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
            ids.generate(),
            EmbeddedBehavior { definition, slot },
        ));
        let adapter = scene_editor::SceneProjectAdapter::new();
        let saved = adapter.encode(&scene).unwrap();
        scene.name = "Confirmed dirty root".into();
        let draft = adapter.encode(&scene).unwrap();
        let dep = |name: &str| {
            let s = SceneDocument::new(name);

            adapter.encode(&s).unwrap()
        };
        let dep_old = dep("Historical dependency");
        let dep_current = dep("Current dependency");
        let dep_dirty = dep("Dirty dependency");
        let storage = MemoryStorage::default();
        let mut catalog = ResourceCatalog::new(project, "Run Input");
        for capability in [
            "project.view",
            "asset.view",
            "project.checkpoint",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.set_entrypoint",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        for _ in 0..extra_rules {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    "asset.view".parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        catalog.assets.insert(
            root,
            record(
                root,
                AssetKind::Scene,
                "Scenes/Main.scene",
                Some(saved_root),
            ),
        );
        catalog.assets.insert(
            unsupported,
            record(
                unsupported,
                AssetKind::Prefab,
                "Prefabs/NotMain.prefab",
                None,
            ),
        );
        catalog.assets.insert(
            dependency,
            record(
                dependency,
                AssetKind::Scene,
                "Scenes/Dependency.scene",
                Some(current),
            ),
        );
        for (index, (asset, saved_revision)) in extras.iter().enumerate() {
            let mut asset_record = record(
                *asset,
                AssetKind::Scene,
                &format!("Scenes/Extra{index}.scene"),
                Some(*saved_revision),
            );
            if display_bytes != 0 {
                asset_record.display_name = "n".repeat(display_bytes);
            }
            catalog.assets.insert(*asset, asset_record);
            let bytes = dep("Extra frontier dependency");
            catalog.revisions.insert(
                *saved_revision,
                revision(&storage, *saved_revision, *asset, None, &principal, &bytes),
            );
        }
        for (id, asset, parent, bytes) in [
            (saved_root, root, None, &saved),
            (old, dependency, None, &dep_old),
            (current, dependency, Some(old), &dep_current),
        ] {
            catalog
                .revisions
                .insert(id, revision(&storage, id, asset, parent, &principal, bytes));
        }
        for (name, bytes) in [
            ("Content/Scenes/Main.scene", &saved),
            ("Content/Scenes/Dependency.scene", &dep_current),
        ] {
            storage
                .write_atomic(&path(name), bytes, &OperationContext::default())
                .unwrap();
        }
        let mut state =
            ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), root)])).unwrap();
        for (asset, bytes) in [(root, draft.clone()), (dependency, dep_dirty)] {
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "cell.scene".into(),
                    revision: 4,
                    bytes: Arc::new(bytes).into(),
                    dirty: true,
                },
            );
        }
        let mut authority = Authority::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        authority
            .register_domain_adapter(Arc::new(adapter))
            .unwrap();
        authority
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![
                    AssetKind::Scene,
                    AssetKind::Blueprint,
                    AssetKind::Custom("ui".into()),
                ],
            })
            .unwrap();

        Self {
            port: Port {
                authority: Rc::new(TestSessionCell::new(authority)),
                principal,
                manifest: ProjectManifest::new(project, "Run Input"),
                after_author: RefCell::new(None),
                late_busy: RefCell::new(None),
                author_reads: RefCell::new(Vec::new()),
                metadata_reads: RefCell::new(Vec::new()),
                metadata_batches: RefCell::new(Vec::new()),
                metadata_batch_reply: Cell::new(MetadataBatchReply::Unsupported),
                advance_revision_on_batch: Cell::new(1),
                cancel_after_metadata: RefCell::new(None),
                explorer_reads: Cell::new(0),
                reject_explorer: Cell::new(false),
                #[cfg(feature = "memory-authoring-test")]
                memory_after_author: RefCell::new(None),
            },
            root,
            dependency,
            unsupported,
            old,
            current,
            saved,
            draft,
        }
    }
    async fn resolve(
        &self,
        policy: RunReadPolicy,
        limits: RunInputLimits,
    ) -> Result<FrozenRunInput, ProjectSessionPortError> {
        resolve_main(
            &self.port,
            self.port.revision(),
            policy,
            limits,
            OperationContext::default(),
        )
        .await
    }
    async fn deny(&self, asset: Option<AssetId>) {
        let mut authority = self.port.authority.checkout();
        let mut policies = authority.state().catalog.policies.clone();
        let scope = asset
            .map(|a| db::asset_scope(&authority.state().catalog, a).unwrap())
            .unwrap_or_else(|| db::project_scope(&authority.state().catalog).unwrap());
        policies
            .insert(PolicyRule::new(
                cell_id::SystemIdGenerator.generate(),
                SubjectSelector::Principal(self.port.principal.principal()),
                "asset.view".parse().unwrap(),
                scope,
                Effect::Deny,
            ))
            .unwrap();
        authority
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
    }
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn accepted_memory_body_is_frozen_without_publishing_or_mutating_the_author_baseline() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let published = f.port.revision();
        f.port.accept(f.memory_command()).await;
        assert_eq!(f.port.revision(), published);
        let baseline = f.port.baseline();
        let cursor = f.port.author_cursor().unwrap();
        let frozen = f
            .resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
            .await
            .unwrap();
        assert_eq!(frozen.author_cursor, cursor);
        let scene = scene_editor::SceneProjectAdapter::new()
            .decode(&frozen.assets[&frozen.root].bytes)
            .unwrap();
        assert!(
            scene
                .entities
                .values()
                .any(|e| e.name == "Accepted memory entity")
        );
        assert_eq!(f.port.baseline(), baseline);
        assert_eq!(f.port.author_cursor().unwrap(), cursor);
    });
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn accepted_memory_edit_during_read_conflicts_even_when_published_revision_is_unchanged() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let published = f.port.revision();
        let cursor = f.port.author_cursor().unwrap();
        *f.port.memory_after_author.borrow_mut() = Some(f.memory_command());
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert_eq!(f.port.revision(), published);
        assert_ne!(f.port.author_cursor().unwrap(), cursor);
        let baseline = f.port.baseline();
        f.resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
            .await
            .unwrap();
        assert_eq!(f.port.baseline(), baseline);
    });
}

#[test]
fn saved_floating_dependency_uses_current_published_revision_not_first_historical_pin() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let baseline = f.port.baseline();
        let frozen = f
            .resolve(RunReadPolicy::SavedPublished, RunInputLimits::default())
            .await
            .unwrap();
        let old = FrozenAssetKey {
            asset: f.dependency,
            pinned: Some(f.old),
        };
        let current = FrozenAssetKey {
            asset: f.dependency,
            pinned: Some(f.current),
        };
        assert!(frozen.assets.contains_key(&old));
        assert!(frozen.assets.contains_key(&current));
        assert_eq!(frozen.floating[&f.dependency], current);
        assert_eq!(&**frozen.assets[&frozen.root].bytes, &f.saved);
        assert!(!frozen.assets[&frozen.root].dirty);
        assert!(
            scene_editor::SceneProjectAdapter::new()
                .decode(&frozen.assets[&old].bytes)
                .unwrap()
                .name
                .contains("Historical")
        );
        assert!(
            scene_editor::SceneProjectAdapter::new()
                .decode(&frozen.assets[&current].bytes)
                .unwrap()
                .name
                .contains("Current")
        );
        assert_eq!(
            f.port.baseline(),
            baseline,
            "freezing saved input must not change author state, dirty flags, Head or history"
        );
    });
}

#[test]
fn confirmed_author_reads_complete_dirty_dependency_closure_without_publishing() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let baseline = f.port.baseline();
        let frozen = f
            .resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
            .await
            .unwrap();
        assert_eq!(&**frozen.assets[&frozen.root].bytes, &f.draft);
        assert!(frozen.assets[&frozen.root].dirty);
        let key = FrozenAssetKey {
            asset: f.dependency,
            pinned: None,
        };
        assert_eq!(frozen.floating[&f.dependency], key);
        assert!(frozen.assets[&key].dirty);
        assert!(
            scene_editor::SceneProjectAdapter::new()
                .decode(&frozen.assets[&key].bytes)
                .unwrap()
                .name
                .contains("Dirty")
        );
        assert!(frozen.assets.contains_key(&FrozenAssetKey {
            asset: f.dependency,
            pinned: Some(f.old)
        }));
        assert_eq!(
            f.port.baseline(),
            baseline,
            "author preparation is a read, including the complete dirty closure"
        );
    });
}

#[test]
fn main_query_uses_current_authority_and_rejects_missing_or_unsupported_entry() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        assert!(f.port.manifest.entrypoints.is_empty());
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
                .await
                .unwrap()
                .root
                .asset,
            f.root
        );
        f.port
            .command(ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: None,
            })
            .await;
        let baseline = f.port.baseline();
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::NotFound
        );
        assert_eq!(f.port.baseline(), baseline);
        // The Project policy can declare Prefab for another composition; this resolver still has its explicit application-kind contract.
        f.port
            .authority
            .borrow_mut()
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Prefab],
            })
            .unwrap();
        f.port
            .command(ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(f.unsupported),
            })
            .await;
        let baseline = f.port.baseline();
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::Unsupported
        );
        assert_eq!(f.port.baseline(), baseline);
    });
}

#[test]
fn denied_root_or_dependency_never_uses_trusted_catalog_as_authorization() {
    pollster::block_on(async {
        for denied_dependency in [false, true] {
            let f = Fixture::new().await;
            f.deny(Some(if denied_dependency {
                f.dependency
            } else {
                f.root
            }))
            .await;
            let baseline = f.port.baseline();
            for policy in [
                RunReadPolicy::ConfirmedAuthor,
                RunReadPolicy::SavedPublished,
            ] {
                assert_eq!(
                    f.resolve(policy, RunInputLimits::default())
                        .await
                        .unwrap_err()
                        .code(),
                    ProjectSessionErrorCode::PermissionDenied
                );
            }
            assert_eq!(
                f.port.baseline(),
                baseline,
                "denied frozen reads must leave author authority intact"
            );
        }
    });
}

#[test]
fn late_payload_reauthorizes_exact_frozen_revision_after_unrelated_publication() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f
            .resolve(RunReadPolicy::SavedPublished, RunInputLimits::default())
            .await
            .unwrap();
        f.port
            .command(ProjectCommand::CreateCheckpoint {
                message: "Unrelated publication".into(),
            })
            .await;
        f.port
            .command(ProjectCommand::CommitWorkingCopy {
                asset: f.root,
                message: "Later author publication".into(),
            })
            .await;
        assert_ne!(
            f.port.authority.borrow().state().catalog.assets[&f.root].current_revision,
            frozen.root.pinned,
            "the frozen payload must survive a newer saved version of the same asset"
        );
        let baseline = f.port.baseline();
        assert_eq!(
            frozen
                .read_payload(&f.port, frozen.root, "content", OperationContext::default())
                .await
                .unwrap(),
            f.saved
        );
        assert_eq!(f.port.baseline(), baseline);
        f.deny(Some(f.root)).await;
        let baseline = f.port.baseline();
        assert_eq!(
            frozen
                .read_payload(&f.port, frozen.root, "content", OperationContext::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert_eq!(f.port.baseline(), baseline);
    });
}

#[test]
fn concurrent_real_command_causes_revision_conflict_without_resolver_writes() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.port.baseline();
        *f.port.after_author.borrow_mut() = Some(ProjectCommand::CreateCheckpoint {
            message: "Read boundary race".into(),
        });
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let after = f.port.baseline();
        assert_ne!(before.0, after.0);
        assert_eq!(
            before.1.working_copies, after.1.working_copies,
            "only injected checkpoint changes revision/history, never author bytes"
        );
        assert_eq!(before.1.catalog.assets, after.1.catalog.assets);
        assert_eq!(before.1.catalog.revisions, after.1.catalog.revisions);
        let frozen = f
            .resolve(RunReadPolicy::ConfirmedAuthor, RunInputLimits::default())
            .await
            .unwrap();
        assert_eq!(frozen.project_revision, after.0);
        assert_eq!(f.port.baseline(), after);
    });
}

#[test]
fn bounded_or_cancelled_resolution_preserves_author_baseline() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let baseline = f.port.baseline();
        for limits in [
            RunInputLimits {
                assets: 1,
                ..Default::default()
            },
            RunInputLimits {
                references: 1,
                ..Default::default()
            },
            RunInputLimits {
                document_bytes: 1,
                ..Default::default()
            },
            RunInputLimits {
                total_bytes: 1,
                ..Default::default()
            },
        ] {
            assert_eq!(
                f.resolve(RunReadPolicy::ConfirmedAuthor, limits)
                    .await
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::BudgetExceeded
            );
            assert_eq!(f.port.baseline(), baseline);
        }
        assert_eq!(
            f.resolve(
                RunReadPolicy::ConfirmedAuthor,
                RunInputLimits {
                    depth: 0,
                    ..Default::default()
                }
            )
            .await
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::InvalidRequest
        );
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert_eq!(
            resolve_main(
                &f.port,
                f.port.revision(),
                RunReadPolicy::ConfirmedAuthor,
                RunInputLimits::default(),
                context
            )
            .await
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::Cancelled
        );
        assert_eq!(f.port.baseline(), baseline);
    });
}

#[test]
fn desktop_public_ports_freeze_save_reopen_and_readonly_without_changing_authority() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("RunResolver.cell");
        let seed = 98_300_000;
        let project = SequenceIdGenerator::new(seed).generate();
        let _workspace =
            db::ProjectWorkspace::create(&root, ProjectManifest::new(project, "RunResolver"))
                .unwrap();
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        drop(
            cell_project::ProjectResourceSession::create(
                storage,
                cell_project::ProjectResourceState::new(
                    db::ResourceCatalog::new(project, "RunResolver"),
                    Default::default(),
                )
                .unwrap(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(seed + 1),
                Default::default(),
            )
            .await
            .unwrap(),
        );
        let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let policy = ProjectEntrypointPolicy {
            role: "main".into(),
            allowed_kinds: vec![AssetKind::Scene],
        };
        ProjectSessionAdapterPort::register_domain_adapter(
            &session,
            Arc::new(scene_editor::SceneProjectAdapter::new()),
        )
        .unwrap();
        ProjectSessionAdapterPort::register_entrypoint_policy(&session, policy.clone()).unwrap();

        let create = ProjectSessionCommandPort::prepare_command(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Main.scene".into(),
                kind: AssetKind::Scene,
            },
            "创建运行输入".into(),
            session.revision(),
        )
        .await
        .unwrap();
        let asset = create.affected_assets()[0];
        assert_eq!(
            ProjectSessionCommandPort::apply_prepared(&session, create)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let unsaved_before = (
            session.current_catalog(),
            session.history_state(),
            session.working_copy(asset),
            session.revision(),
        );
        assert_eq!(
            resolve_asset(
                &session,
                asset,
                session.revision(),
                RunReadPolicy::SavedPublished,
                RunInputLimits::default(),
                OperationContext::default()
            )
            .await
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::InvalidRequest
        );
        assert_eq!(
            (
                session.current_catalog(),
                session.history_state(),
                session.working_copy(asset),
                session.revision()
            ),
            unsaved_before
        );
        let initial = ProjectSessionQueryPort::read_author_document(
            &session,
            ProjectAuthorDocumentRequest {
                project,
                asset,
                expected_project_revision: session.revision(),
                max_bytes: 32 * 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            ProjectSessionCommandPort::execute_command_at_revision(
                &session,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: cell_semantics::SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target: scene_editor::scene_root_ref(asset),
                        operation: "scene.entity_create".parse().unwrap(),
                        arguments: BTreeMap::from([(
                            "scene.name".parse().unwrap(),
                            cell_semantics::SemanticValue::Text("Saved native entity".into())
                        )]),
                        expected_revision: Some(initial.document.revision),
                        dry_run: false,
                    }
                },
                "确认一个真实作者命令".into(),
                session.revision()
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        for command in [
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(asset),
            },
            ProjectCommand::SaveAll,
        ] {
            assert_eq!(
                ProjectSessionCommandPort::execute_command_at_revision(
                    &session,
                    command,
                    "运行基线".into(),
                    session.revision()
                )
                .await
                .unwrap()
                .status,
                ProjectCommandStatus::Applied
            );
        }
        let head_path = root.join(cell_project::publication::PROJECT_HEAD_PATH);
        let before = (
            session.current_catalog(),
            session.history_state(),
            session.working_copy(asset),
            session.revision(),
            std::fs::read(&head_path).unwrap(),
        );
        let frozen = resolve_main(
            &session,
            session.revision(),
            RunReadPolicy::SavedPublished,
            RunInputLimits::default(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let bytes = frozen
            .read_payload(
                &session,
                frozen.root,
                "content",
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(&**frozen.assets[&frozen.root].bytes, &bytes);
        assert_eq!(
            (
                session.current_catalog(),
                session.history_state(),
                session.working_copy(asset),
                session.revision(),
                std::fs::read(&head_path).unwrap()
            ),
            before
        );
        drop(session);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        ProjectSessionAdapterPort::register_domain_adapter(
            &reopened,
            Arc::new(scene_editor::SceneProjectAdapter::new()),
        )
        .unwrap();
        ProjectSessionAdapterPort::register_entrypoint_policy(&reopened, policy).unwrap();
        let frozen_again = resolve_main(
            &reopened,
            reopened.revision(),
            RunReadPolicy::SavedPublished,
            RunInputLimits::default(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(frozen.fingerprint, frozen_again.fingerprint);
        assert_eq!(
            frozen_again
                .read_payload(
                    &reopened,
                    frozen_again.root,
                    "content",
                    OperationContext::default()
                )
                .await
                .unwrap(),
            bytes
        );
        assert_eq!(std::fs::read(&head_path).unwrap(), before.4);
    });
}

/// Deliberately does not implement the optional metadata batch method. Its default
/// Unsupported contract must keep working through the original authorized singles.
struct LegacyMetadataPort<'a>(&'a Port);
impl ProjectSessionQueryPort for LegacyMetadataPort<'_> {
    fn manifest(&self) -> &ProjectManifest {
        self.0.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.0.current_explorer_snapshot()
    }
    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        self.0.current_project_revision()
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        self.0.current_catalog()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.0.history_state()
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.0.author_cursor()
    }
    fn query_entrypoint(
        &self,
        query: ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, ProjectEntrypointView> {
        self.0.query_entrypoint(query)
    }
    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        self.0.read_asset_metadata(project, asset, revision)
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        self.0.read_author_document(request, context)
    }
    fn saved_publication_snapshot(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectSavedPublicationSnapshot> {
        self.0.saved_publication_snapshot(project, revision)
    }
    fn read_saved_publication_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        self.0.read_saved_publication_blob(request, context)
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        self.0.read_resource_blob(request, context)
    }
}
impl ProjectSessionAdapterPort for LegacyMetadataPort<'_> {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.0.register_domain_adapter(adapter)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.0.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.0.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for LegacyMetadataPort<'_> {
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.0.execute_command(command, label)
    }
}
impl ProjectSessionExternalPort for LegacyMetadataPort<'_> {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.0.reload_external_changes()
    }
}
fn assert_same_frozen_input(a: &FrozenRunInput, b: &FrozenRunInput) {
    assert_eq!(
        (
            a.project,
            a.project_revision,
            a.root,
            a.policy,
            a.author_cursor
        ),
        (
            b.project,
            b.project_revision,
            b.root,
            b.policy,
            b.author_cursor
        )
    );
    assert_eq!(a.assets, b.assets);
    assert_eq!(a.floating, b.floating);
    assert_eq!(a.fingerprint, b.fingerprint);
    assert_eq!(a.payload_bytes_limit, b.payload_bytes_limit);
}

#[test]
fn run_frontier_batch_matches_default_unsupported_provider_without_explorer_or_unrelated_reads() {
    pollster::block_on(async {
        for policy in [
            RunReadPolicy::ConfirmedAuthor,
            RunReadPolicy::SavedPublished,
        ] {
            let f = Fixture::new().await;
            let baseline = f.port.baseline();
            f.port.reject_explorer.set(true);
            let legacy = resolve_main(
                &LegacyMetadataPort(&f.port),
                f.port.revision(),
                policy,
                Default::default(),
                Default::default(),
            )
            .await
            .unwrap();
            assert_eq!(f.port.explorer_reads.get(), 0);
            assert!(
                f.port.metadata_batches.borrow().is_empty(),
                "the legacy port uses the actual trait default"
            );
            if policy == RunReadPolicy::ConfirmedAuthor {
                assert_eq!(&*f.port.metadata_reads.borrow(), &[f.root, f.dependency]);
            }
            f.port.metadata_reads.borrow_mut().clear();
            f.port.metadata_batch_reply.set(MetadataBatchReply::Valid);
            let batched = f.resolve(policy, Default::default()).await.unwrap();
            assert_same_frozen_input(&legacy, &batched);
            assert_eq!(
                batched.assets.len(),
                3,
                "pinned/floating remain separate logical records"
            );
            assert!(batched.assets.contains_key(&FrozenAssetKey {
                asset: f.dependency,
                pinned: Some(f.old)
            }));
            assert_eq!(f.port.explorer_reads.get(), 0);
            assert!(f.port.metadata_reads.borrow().is_empty());
            if policy == RunReadPolicy::ConfirmedAuthor {
                let batches = f.port.metadata_batches.borrow();
                assert_eq!(batches.len(), 2);
                assert_eq!(
                    batches[0],
                    (f.port.manifest.project_id, baseline.0, vec![f.root])
                );
                assert_eq!(
                    batches[1],
                    (f.port.manifest.project_id, baseline.0, vec![f.dependency])
                );
                assert!(
                    batches
                        .iter()
                        .all(|(_, _, ids)| !ids.contains(&f.unsupported))
                );
            } else {
                assert!(
                    f.port.metadata_batches.borrow().is_empty(),
                    "Saved metadata stays on its captured published Catalog"
                );
            }
            assert_eq!(f.port.baseline(), baseline);
        }
    });
}

#[test]
fn run_frontier_metadata_rejects_missing_duplicate_foreign_or_changed_records_without_fallback() {
    pollster::block_on(async {
        for mode in [
            MetadataBatchReply::Duplicate,
            MetadataBatchReply::Missing,
            MetadataBatchReply::Unexpected,
            MetadataBatchReply::WrongKind,
            MetadataBatchReply::WrongPath,
            MetadataBatchReply::WrongSavedRevision,
        ] {
            let f = Fixture::new().await;
            let baseline = f.port.baseline();
            f.port.metadata_batch_reply.set(mode);
            let rejected = f
                .resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
                .await
                .unwrap_err();
            assert!(
                matches!(
                    rejected.code(),
                    ProjectSessionErrorCode::InvalidTarget
                        | ProjectSessionErrorCode::RevisionConflict
                ),
                "{mode:?}: {rejected:?}"
            );
            assert_eq!(f.port.metadata_batches.borrow().len(), 1);
            assert!(
                f.port.metadata_reads.borrow().is_empty(),
                "malformed replies never fall back"
            );
            assert!(f.port.author_reads.borrow().is_empty());
            assert_eq!(f.port.baseline(), baseline);
        }
    });
}

#[test]
fn run_frontier_metadata_keeps_permission_busy_cancellation_and_budget_boundaries() {
    pollster::block_on(async {
        for (mode, code, attempts) in [
            (
                MetadataBatchReply::Denied,
                ProjectSessionErrorCode::PermissionDenied,
                1,
            ),
            (MetadataBatchReply::Busy, ProjectSessionErrorCode::Busy, 9),
        ] {
            let f = Fixture::new().await;
            let baseline = f.port.baseline();
            f.port.metadata_batch_reply.set(mode);
            assert_eq!(
                f.resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
                    .await
                    .unwrap_err()
                    .code(),
                code
            );
            assert_eq!(f.port.metadata_batches.borrow().len(), attempts);
            assert!(f.port.metadata_reads.borrow().is_empty());
            assert_eq!(f.port.baseline(), baseline);
        }
        let f = Fixture::new().await;
        f.port.metadata_batch_reply.set(MetadataBatchReply::Valid);
        f.deny(Some(f.dependency)).await;
        let denied = f.port.baseline();
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert_eq!(f.port.baseline(), denied);
        let f = Fixture::new().await;
        f.port.metadata_batch_reply.set(MetadataBatchReply::Valid);
        let baseline = f.port.baseline();
        let context = OperationContext::default();
        *f.port.cancel_after_metadata.borrow_mut() = Some(context.cancellation.clone());
        assert_eq!(
            resolve_main(
                &f.port,
                f.port.revision(),
                RunReadPolicy::ConfirmedAuthor,
                Default::default(),
                context
            )
            .await
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::Cancelled
        );
        assert!(f.port.author_reads.borrow().is_empty());
        assert_eq!(f.port.baseline(), baseline);
        for limits in [
            RunInputLimits {
                assets: 2,
                ..Default::default()
            },
            RunInputLimits {
                references: 1,
                ..Default::default()
            },
            RunInputLimits {
                document_bytes: 1,
                ..Default::default()
            },
            RunInputLimits {
                total_bytes: 1,
                ..Default::default()
            },
        ] {
            assert_eq!(
                f.resolve(RunReadPolicy::ConfirmedAuthor, limits)
                    .await
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::BudgetExceeded
            );
            assert_eq!(f.port.baseline(), baseline);
        }
    });
}

#[test]
fn run_frontier_metadata_and_final_author_guards_reject_real_concurrent_changes() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.port.baseline();
        f.port
            .metadata_batch_reply
            .set(MetadataBatchReply::AdvanceRevision);
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let after = f.port.baseline();
        assert_ne!(before.0, after.0);
        assert_eq!(
            before.1.working_copies, after.1.working_copies,
            "only the injected checkpoint changes authority"
        );
        assert!(f.port.author_reads.borrow().is_empty());
        #[cfg(feature = "memory-authoring-test")]
        {
            let f = Fixture::new().await;
            let before = f.port.revision();
            f.port.metadata_batch_reply.set(MetadataBatchReply::Valid);
            *f.port.memory_after_author.borrow_mut() = Some(f.memory_command());
            assert_eq!(
                f.resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
                    .await
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::RevisionConflict
            );
            assert_eq!(
                f.port.revision(),
                before,
                "accepted author changes need the existing cursor guard even without a Published revision change"
            );
        }
    });
}

#[test]
fn run_frontier_metadata_splits_large_actual_frontiers_and_keeps_each_key_budgeted() {
    pollster::block_on(async {
        let f = Fixture::with_frontier(130, 0, 0).await;
        let before = f.port.baseline();
        f.port.metadata_batch_reply.set(MetadataBatchReply::Valid);
        f.port.reject_explorer.set(true);
        let frozen = f
            .resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
            .await
            .unwrap();
        assert_eq!(
            frozen.assets.len(),
            133,
            "historical and floating dependency remain separate"
        );
        let batches = f.port.metadata_batches.borrow();
        assert_eq!(
            batches.len(),
            3,
            "root, first 128 frontier IDs, remaining actual IDs"
        );
        assert_eq!(batches[0].2, vec![f.root]);
        assert_eq!(batches[1].2.len(), 128);
        assert_eq!(batches[2].2.len(), 3);
        assert!(batches.iter().all(|(project, revision, ids)| *project
            == f.port.manifest.project_id
            && *revision == before.0
            && ids.len() <= 128
            && !ids.contains(&f.unsupported)));
        let ids: std::collections::BTreeSet<_> = batches
            .iter()
            .flat_map(|(_, _, ids)| ids.iter().copied())
            .collect();
        assert_eq!(
            ids.len(),
            132,
            "only exact actual assets; duplicated pin shares metadata only"
        );
        assert!(f.port.metadata_reads.borrow().is_empty());
        assert_eq!(f.port.explorer_reads.get(), 0);
        assert_eq!(f.port.baseline(), before);
    });
}

#[test]
fn run_frontier_metadata_splits_large_names_and_uses_original_singles_for_large_policy() {
    pollster::block_on(async {
        let f = Fixture::with_frontier(20, 100_000, 0).await;
        let before = f.port.baseline();
        f.port.metadata_batch_reply.set(MetadataBatchReply::Valid);
        let frozen = f
            .resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
            .await
            .unwrap();
        assert_eq!(frozen.assets.len(), 23);
        let batches = f.port.metadata_batches.borrow();
        assert!(
            batches.len() >= 3,
            "metadata byte grouping splits well before the item-count cap"
        );
        assert!(batches.iter().all(|(_, _, ids)| ids.len() <= 128));
        assert!(f.port.metadata_reads.borrow().is_empty());
        assert_eq!(f.port.baseline(), before);
        drop(batches);
        let f = Fixture::with_frontier(1, 1_100_000, 0).await;
        let before = f.port.baseline();
        f.port.metadata_batch_reply.set(MetadataBatchReply::Valid);
        let frozen = f
            .resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
            .await
            .unwrap();
        assert_eq!(frozen.assets.len(), 4);
        assert_eq!(
            f.port.metadata_reads.borrow().len(),
            1,
            "one oversized sender record uses its original single read before dispatch"
        );
        assert_eq!(
            f.port.metadata_batches.borrow().len(),
            2,
            "root and normal dependency still use batches"
        );
        assert_eq!(f.port.baseline(), before);
        let f = Fixture::with_frontier(0, 0, 6_000).await;
        assert!(
            serde_json::to_vec(&f.port.authority.borrow().state().catalog.policies)
                .unwrap()
                .len()
                > 1024 * 1024
        );
        let before = f.port.baseline();
        f.port
            .metadata_batch_reply
            .set(MetadataBatchReply::BudgetExceeded);
        let frozen = f
            .resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
            .await
            .unwrap();
        assert_eq!(frozen.assets.len(), 3);
        assert!(
            f.port.metadata_batches.borrow().is_empty(),
            "sender selects singles BEFORE any aggregate request, never after BudgetExceeded"
        );
        assert_eq!(&*f.port.metadata_reads.borrow(), &[f.root, f.dependency]);
        assert_eq!(f.port.baseline(), before);
    });
}

#[test]
fn run_frontier_metadata_preserves_cross_group_revision_checks_and_terminal_batch_budget() {
    pollster::block_on(async {
        let f = Fixture::with_frontier(130, 0, 0).await;
        let before = f.port.baseline();
        f.port
            .metadata_batch_reply
            .set(MetadataBatchReply::AdvanceRevision);
        f.port.advance_revision_on_batch.set(3);
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert_eq!(
            f.port.metadata_batches.borrow().len(),
            3,
            "two frontier groups were attempted on the original revision"
        );
        assert_eq!(
            &*f.port.author_reads.borrow(),
            &[f.root],
            "no child bodies installed from a partial metadata frontier"
        );
        assert!(f.port.metadata_reads.borrow().is_empty());
        let after = f.port.baseline();
        assert_ne!(before.0, after.0);
        assert_eq!(
            before.1.working_copies, after.1.working_copies,
            "only injected checkpoint changed authority"
        );
        let f = Fixture::new().await;
        let before = f.port.baseline();
        f.port
            .metadata_batch_reply
            .set(MetadataBatchReply::BudgetExceeded);
        assert_eq!(
            f.resolve(RunReadPolicy::ConfirmedAuthor, Default::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert_eq!(f.port.metadata_batches.borrow().len(), 1);
        assert!(
            f.port.metadata_reads.borrow().is_empty(),
            "aggregate BudgetExceeded never retries smaller groups or falls back"
        );
        assert!(f.port.author_reads.borrow().is_empty());
        assert_eq!(f.port.baseline(), before);
    });
}
