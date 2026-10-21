//! Late payload contention must not restart earlier successful Scene reads or author state.
use super::super::scene_read_retry::RetryingSceneReadPort;
use super::*;
use cell_3d::projection::ResourceVersion;
use cell_project::ProjectSessionFuture;
use scene_editor::{
    ProjectSceneReadPort, SceneAuthorInput, SceneLoadPlan, SceneLoadStepBudget,
    SceneProjectionCatalog, SceneReadBlob, SceneSnapshotReadPort,
};
use std::cell::{Cell, RefCell};

/// A synthetic exact-checkpoint capability. Full production authority is exercised by the
/// frozen_scene_busy_tests formal preparation regression; this isolates wrapper forwarding.
struct ExactCheckpointProbe {
    requests: RefCell<Vec<(ReadLease, db::BlobId)>>,
    remaining: Cell<usize>,
    failure: ProjectSessionErrorCode,
    cancel: bool,
}
impl SceneSnapshotReadPort for ExactCheckpointProbe {
    fn author<'a>(
        &'a self,
        _: ProjectId,
        _: AssetId,
        _: cell_project::ProjectRevision,
        _: u64,
        _: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        unreachable!("checkpoint forwarding must not fall back to author reads")
    }
    fn catalog(
        &self,
        _: ProjectId,
        _: cell_project::ProjectRevision,
    ) -> Result<SceneProjectionCatalog, ProjectSessionPortError> {
        unreachable!("checkpoint forwarding must not rebuild a catalog")
    }
    fn check_generation(
        &self,
        _: ProjectId,
        _: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        unreachable!("checkpoint forwarding must retain the exact inner operation")
    }
    fn read<'a>(
        &'a self,
        _: ProjectId,
        _: ResourceVersion,
        _: &'a str,
        _: u64,
        _: cell_project::ProjectRevision,
        _: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        unreachable!("default header fallback loses the inner immutable checkpoint capability")
    }
    fn reauthorize_resource<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        content: db::BlobId,
        content_bytes: u64,
        revision: cell_project::ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, u64> {
        Box::pin(async move {
            self.requests.borrow_mut().push((
                lease(
                    project,
                    revision,
                    Some(view.asset),
                    Some(view),
                    content_bytes,
                    &context,
                ),
                content,
            ));
            if self.remaining.get() > 0 {
                self.remaining.set(self.remaining.get() - 1);
                if self.cancel {
                    context.cancellation.cancel();
                }
                return Err(ProjectSessionPortError::new(
                    self.failure,
                    "test exact resource checkpoint",
                    "checkpoint is not currently granted",
                ));
            }
            Ok(0)
        })
    }
}

#[test]
fn retry_wrapper_keeps_exact_checkpoint_identity_context_busy_and_cancellation() {
    use cell_id::IdGeneratorExt;
    let mut ids = cell_id::SequenceIdGenerator::new(987_654_320);
    let project = ids.generate();
    let view = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let content = db::BlobId::for_bytes(b"same frozen descriptor");
    let revision = cell_project::ProjectRevision::new(9);
    for (waiting, failure, remaining, cancel, expected, calls) in [
        (false, ProjectSessionErrorCode::Busy, 2, false, None, 3),
        (
            false,
            ProjectSessionErrorCode::Busy,
            20,
            false,
            Some(ProjectSessionErrorCode::Busy),
            9,
        ),
        (
            true,
            ProjectSessionErrorCode::Busy,
            20,
            true,
            Some(ProjectSessionErrorCode::Cancelled),
            1,
        ),
        (
            true,
            ProjectSessionErrorCode::PermissionDenied,
            20,
            false,
            Some(ProjectSessionErrorCode::PermissionDenied),
            1,
        ),
    ] {
        let source = ExactCheckpointProbe {
            requests: Default::default(),
            remaining: Cell::new(remaining),
            failure,
            cancel,
        };
        let context = OperationContext::default()
            .with_budget(21)
            .with_priority(cell_storage::OperationPriority::High);
        let expected_lease = lease(
            project,
            revision,
            Some(view.asset),
            Some(view),
            11,
            &context,
        );
        let wrapper = if waiting {
            RetryingSceneReadPort::await_busy(&source)
        } else {
            RetryingSceneReadPort::new(&source)
        };
        let result = pollster::block_on(wrapper.reauthorize_resource(
            project,
            view,
            content,
            11,
            revision,
            context.clone(),
        ));
        if let Some(code) = expected {
            assert_eq!(result.unwrap_err().code(), code);
        } else {
            assert_eq!(result.unwrap(), 0);
        }
        let requests = source.requests.borrow();
        assert_eq!(requests.len(), calls);
        assert!(
            requests
                .iter()
                .all(|(actual, digest)| *actual == expected_lease && *digest == content)
        );
        assert_eq!(context.cancellation.is_cancelled(), cancel);
    }
}

struct PostCursorBusy<'a> {
    inner: &'a dyn cell_project::ProjectSessionQueryPort,
    cursor_reads: Cell<usize>,
    document_reads: Cell<usize>,
}

impl cell_project::ProjectSessionQueryPort for PostCursorBusy<'_> {
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        let count = self.cursor_reads.get() + 1;
        self.cursor_reads.set(count);
        if count == 2 {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "test author cursor",
                "temporary post-read contention",
            ));
        }
        self.inner.author_cursor()
    }
    fn read_author_document(
        &self,
        request: cell_project::ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        self.document_reads.set(self.document_reads.get() + 1);
        self.inner.read_author_document(request, context)
    }
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
}

struct BlockedPayload<'a> {
    inner: ProjectSceneReadPort<'a>,
    successful: RefCell<BTreeMap<(ResourceVersion, String), usize>>,
    blocked: RefCell<Option<(ResourceVersion, String)>>,
    attempts: Cell<usize>,
    remaining: Cell<usize>,
    code: ProjectSessionErrorCode,
    cancel: bool,
}

impl SceneSnapshotReadPort for BlockedPayload<'_> {
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: cell_project::ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        self.inner
            .author(project, asset, revision, max_bytes, context)
    }

    fn catalog(
        &self,
        project: ProjectId,
        revision: cell_project::ProjectRevision,
    ) -> Result<SceneProjectionCatalog, ProjectSessionPortError> {
        self.inner.catalog(project, revision)
    }

    fn check_generation(
        &self,
        project: ProjectId,
        revision: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.check_generation(project, revision)
    }

    fn read<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        role: &'a str,
        max_bytes: u64,
        revision: cell_project::ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            let key = (view, role.to_owned());
            let payload = role != "content";
            if payload && self.blocked.borrow().is_none() && !self.successful.borrow().is_empty() {
                *self.blocked.borrow_mut() = Some(key.clone());
            }
            if payload && self.blocked.borrow().as_ref() == Some(&key) {
                self.attempts.set(self.attempts.get() + 1);
                if self.remaining.get() > 0 {
                    self.remaining.set(self.remaining.get() - 1);
                    if self.cancel {
                        context.cancellation.cancel();
                    }
                    return Err(ProjectSessionPortError::new(
                        self.code,
                        "test late Scene payload",
                        "blocked after the first successful payload",
                    ));
                }
            }
            let result = self
                .inner
                .read(project, view, role, max_bytes, revision, context)
                .await?;
            if payload {
                *self.successful.borrow_mut().entry(key).or_default() += 1;
            }
            Ok(result)
        })
    }
}

fn payload_fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller, scene, _) = scene_fixture(name);
    open_scene_for_test(&mut controller, scene);
    let import = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
    drain_scene_tasks(&mut controller, import);
    let placed = controller.scene_instantiate_selected_prefab();
    drain_scene_tasks(&mut controller, placed);
    (dir, controller, scene)
}

fn describe(controller: &ProjectController, scene: AssetId) -> SceneLoadPlan {
    let session = controller.session.as_ref().unwrap();
    pollster::block_on(SceneLoadPlan::describe(
        session.as_ref(),
        scene,
        scene_editor::SceneSnapshotRequest {
            project: controller.current_project_id().unwrap(),
            revision: cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            ),
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        cell_3d::display::ResourceDemand::UNLIT,
        None,
    ))
    .unwrap()
}

fn reader<'a>(
    controller: &'a ProjectController,
    code: ProjectSessionErrorCode,
    remaining: usize,
    cancel: bool,
) -> BlockedPayload<'a> {
    BlockedPayload {
        inner: ProjectSceneReadPort::new(controller.session.as_ref().unwrap().as_ref()),
        successful: Default::default(),
        blocked: Default::default(),
        attempts: Cell::new(0),
        remaining: Cell::new(remaining),
        code,
        cancel,
    }
}

#[test]
fn late_scene_payload_busy_retries_only_the_blocked_read_without_window_frames() {
    let (_dir, controller, scene) = payload_fixture("LateScenePayloadBusy");
    let before = controller.image_authority_for_test();
    let mut plan = describe(&controller, scene);
    let source = reader(&controller, ProjectSessionErrorCode::Busy, 2, false);
    let retrying = RetryingSceneReadPort::new(&source);
    let progress = pollster::block_on(plan.step_with_reader(
        &retrying,
        SceneLoadStepBudget {
            max_payload_bytes: 16 * 1024 * 1024,
            max_objects: 64,
        },
        None,
    ))
    .unwrap();
    assert!(progress.complete);
    assert!(plan.is_complete());
    assert!(!plan.snapshot().ready_projection().draws.is_empty());
    assert_eq!(source.attempts.get(), 3);
    assert!(source.successful.borrow().len() >= 2);
    assert!(source.successful.borrow().values().all(|count| *count == 1));
    assert_eq!(controller.image_authority_for_test(), before);
}

#[test]
fn scene_payload_retry_is_bounded_and_cancellation_or_denial_does_not_restart_authority() {
    let (_dir, controller, scene) = payload_fixture("ScenePayloadRetryLimits");
    let before = controller.image_authority_for_test();
    for (code, cancel, expected, attempts) in [
        (
            ProjectSessionErrorCode::Busy,
            false,
            ProjectSessionErrorCode::Busy,
            9,
        ),
        (
            ProjectSessionErrorCode::Busy,
            true,
            ProjectSessionErrorCode::Cancelled,
            1,
        ),
        (
            ProjectSessionErrorCode::PermissionDenied,
            false,
            ProjectSessionErrorCode::PermissionDenied,
            1,
        ),
    ] {
        let mut plan = describe(&controller, scene);
        let source = reader(&controller, code, 16, cancel);
        let retrying = RetryingSceneReadPort::new(&source);
        let error = pollster::block_on(plan.step_with_reader(
            &retrying,
            SceneLoadStepBudget {
                max_payload_bytes: 16 * 1024 * 1024,
                max_objects: 64,
            },
            None,
        ))
        .unwrap_err();
        assert_eq!(error.code(), expected);
        assert_eq!(source.attempts.get(), attempts);
        assert!(source.successful.borrow().values().all(|count| *count == 1));
        assert_eq!(controller.image_authority_for_test(), before);
    }
}

#[test]
fn busy_post_read_author_cursor_retries_only_cursor_and_keeps_one_body_read() {
    let (_dir, controller, scene, _) = scene_fixture("ScenePostCursorBusy");
    let before = controller.image_authority_for_test();
    let session = controller.session.as_ref().unwrap();
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let project = controller.current_project_id().unwrap();
    let source = PostCursorBusy {
        inner: session.as_ref(),
        cursor_reads: Cell::new(0),
        document_reads: Cell::new(0),
    };
    let reader = ProjectSceneReadPort::new(&source);
    let first = pollster::block_on(reader.author(
        project,
        scene,
        revision,
        32 * 1024 * 1024,
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(first.document.asset, scene);
    assert_eq!(source.cursor_reads.get(), 3);
    assert_eq!(source.document_reads.get(), 1);
    source.cursor_reads.set(0);
    source.document_reads.set(0);
    let retrying = RetryingSceneReadPort::new(&reader);
    let loaded = pollster::block_on(retrying.author(
        project,
        scene,
        revision,
        32 * 1024 * 1024,
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(loaded.document.asset, scene);
    assert_eq!(loaded.document.project_revision, revision);
    assert_eq!(source.cursor_reads.get(), 3);
    assert_eq!(source.document_reads.get(), 1);
    assert_eq!(controller.image_authority_for_test(), before);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DescriptorStage {
    Generation,
    Author,
    Catalog,
    Header,
    FinalAuthor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ReadLease {
    project: ProjectId,
    revision: cell_project::ProjectRevision,
    asset: Option<AssetId>,
    view: Option<ResourceVersion>,
    max_bytes: u64,
    context_bytes: Option<u64>,
    priority: cell_storage::OperationPriority,
}

struct ContendedDescription<'a> {
    inner: ProjectSceneReadPort<'a>,
    stage: DescriptorStage,
    remaining: Cell<usize>,
    failure: ProjectSessionErrorCode,
    cancel: bool,
    leases: RefCell<Vec<ReadLease>>,
    authors: Cell<usize>,
    catalogs: Cell<usize>,
    headers: RefCell<BTreeMap<ResourceVersion, usize>>,
    blocked_header: Cell<Option<ResourceVersion>>,
}
impl ContendedDescription<'_> {
    fn gate(
        &self,
        stage: DescriptorStage,
        lease: ReadLease,
        context: &OperationContext,
    ) -> Result<(), ProjectSessionPortError> {
        if self.stage != stage {
            return Ok(());
        }
        self.leases.borrow_mut().push(lease);
        if self.remaining.get() == 0 {
            return Ok(());
        }
        self.remaining.set(self.remaining.get() - 1);
        if self.cancel {
            context.cancellation.cancel();
        }
        Err(ProjectSessionPortError::new(
            self.failure,
            "test Scene descriptor lease",
            "session temporarily owned",
        ))
    }
}
fn lease(
    project: ProjectId,
    revision: cell_project::ProjectRevision,
    asset: Option<AssetId>,
    view: Option<ResourceVersion>,
    max_bytes: u64,
    context: &OperationContext,
) -> ReadLease {
    ReadLease {
        project,
        revision,
        asset,
        view,
        max_bytes,
        context_bytes: context.byte_budget,
        priority: context.priority,
    }
}
impl SceneSnapshotReadPort for ContendedDescription<'_> {
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: cell_project::ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            let stage = if self.authors.get() == 0 {
                DescriptorStage::Author
            } else {
                DescriptorStage::FinalAuthor
            };
            self.gate(
                stage,
                lease(project, revision, Some(asset), None, max_bytes, &context),
                &context,
            )?;
            let result = self
                .inner
                .author(project, asset, revision, max_bytes, context)
                .await?;
            self.authors.set(self.authors.get() + 1);
            Ok(result)
        })
    }
    fn catalog(
        &self,
        project: ProjectId,
        revision: cell_project::ProjectRevision,
    ) -> Result<SceneProjectionCatalog, ProjectSessionPortError> {
        self.inner.catalog(project, revision)
    }
    fn check_generation(
        &self,
        project: ProjectId,
        revision: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.check_generation(project, revision)
    }
    fn catalog_async<'a>(
        &'a self,
        project: ProjectId,
        revision: cell_project::ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneProjectionCatalog> {
        Box::pin(async move {
            self.gate(
                DescriptorStage::Catalog,
                lease(project, revision, None, None, 0, &context),
                &context,
            )?;
            let result = self.inner.catalog_async(project, revision, context).await?;
            self.catalogs.set(self.catalogs.get() + 1);
            Ok(result)
        })
    }
    fn check_generation_async<'a>(
        &'a self,
        project: ProjectId,
        revision: cell_project::ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            self.gate(
                DescriptorStage::Generation,
                lease(project, revision, None, None, 0, &context),
                &context,
            )?;
            self.inner
                .check_generation_async(project, revision, context)
                .await
        })
    }
    fn read<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        role: &'a str,
        max_bytes: u64,
        revision: cell_project::ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            if role == "content"
                && self.blocked_header.get().is_none()
                && !self.headers.borrow().is_empty()
            {
                self.blocked_header.set(Some(view));
            }
            if role == "content" && self.blocked_header.get() == Some(view) {
                self.gate(
                    DescriptorStage::Header,
                    lease(project, revision, None, Some(view), max_bytes, &context),
                    &context,
                )?;
            }
            let result = self
                .inner
                .read(project, view, role, max_bytes, revision, context)
                .await?;
            if role == "content" {
                *self.headers.borrow_mut().entry(view).or_default() += 1;
            }
            Ok(result)
        })
    }
}
fn descriptor_reader(
    controller: &ProjectController,
    stage: DescriptorStage,
    failure: ProjectSessionErrorCode,
    cancel: bool,
) -> ContendedDescription<'_> {
    ContendedDescription {
        inner: ProjectSceneReadPort::new(controller.session.as_ref().unwrap().as_ref()),
        stage,
        remaining: Cell::new(20),
        failure,
        cancel,
        leases: Default::default(),
        authors: Cell::new(0),
        catalogs: Cell::new(0),
        headers: Default::default(),
        blocked_header: Cell::new(None),
    }
}

#[test]
fn scene_admission_waits_at_each_descriptor_stage_without_replaying_successful_graph_reads() {
    let (_dir, controller, scene) = payload_fixture("SceneAdmissionWaitStages");
    let before = controller.image_authority_for_test();
    let project = controller.current_project_id().unwrap();
    let revision = cell_project::ProjectRevision::new(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
    );
    for stage in [
        DescriptorStage::Generation,
        DescriptorStage::Author,
        DescriptorStage::Catalog,
        DescriptorStage::Header,
        DescriptorStage::FinalAuthor,
    ] {
        let source = descriptor_reader(&controller, stage, ProjectSessionErrorCode::Busy, false);
        let waiting = RetryingSceneReadPort::await_busy(&source);
        let context = OperationContext::default()
            .with_budget(1024 * 1024)
            .with_priority(cell_storage::OperationPriority::Low);
        let plan = pollster::block_on(SceneLoadPlan::describe_with_reader(
            &waiting,
            scene,
            scene_editor::SceneSnapshotRequest {
                project,
                revision,
                limits: SceneSnapshotLimits::default(),
                context,
            },
            cell_3d::display::ResourceDemand::UNLIT,
            None,
        ))
        .unwrap();
        assert_eq!(source.remaining.get(), 0, "stage={stage:?}");
        assert_eq!(
            source.authors.get(),
            2,
            "only the initial author and final author check: {stage:?}"
        );
        assert_eq!(source.catalogs.get(), 1, "stage={stage:?}");
        assert!(source.headers.borrow().len() >= 2);
        assert!(
            source.headers.borrow().values().all(|count| *count == 1),
            "stage={stage:?}"
        );
        assert!(plan.fatal_error().is_none());
        let leases = source.leases.borrow();
        assert!(leases.len() >= 21);
        assert!(
            leases.iter().all(|lease| lease == &leases[0]),
            "read request/context changed while pending"
        );
        assert_eq!(controller.image_authority_for_test(), before);
    }
}

#[test]
fn scene_admission_wait_keeps_original_cancel_and_terminal_error_boundaries() {
    let (_dir, controller, scene) = payload_fixture("SceneAdmissionWaitFailures");
    let before = controller.image_authority_for_test();
    let project = controller.current_project_id().unwrap();
    let revision = cell_project::ProjectRevision::new(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
    );
    for (failure, cancel, expected) in [
        (
            ProjectSessionErrorCode::Busy,
            true,
            ProjectSessionErrorCode::Cancelled,
        ),
        (
            ProjectSessionErrorCode::PermissionDenied,
            false,
            ProjectSessionErrorCode::PermissionDenied,
        ),
        (
            ProjectSessionErrorCode::RevisionConflict,
            false,
            ProjectSessionErrorCode::RevisionConflict,
        ),
        (
            ProjectSessionErrorCode::InvalidTarget,
            false,
            ProjectSessionErrorCode::InvalidTarget,
        ),
        (
            ProjectSessionErrorCode::BudgetExceeded,
            false,
            ProjectSessionErrorCode::BudgetExceeded,
        ),
    ] {
        let source = descriptor_reader(&controller, DescriptorStage::Catalog, failure, cancel);
        let waiting = RetryingSceneReadPort::await_busy(&source);
        let context = OperationContext::default();
        let error = pollster::block_on(SceneLoadPlan::describe_with_reader(
            &waiting,
            scene,
            scene_editor::SceneSnapshotRequest {
                project,
                revision,
                limits: SceneSnapshotLimits::default(),
                context: context.clone(),
            },
            cell_3d::display::ResourceDemand::UNLIT,
            None,
        ))
        .unwrap_err();
        assert_eq!(error.code(), expected, "{error:?}");
        assert!(error.provider_message().contains("[catalog]"));
        assert_eq!(source.leases.borrow().len(), 1);
        assert_eq!(source.authors.get(), 1);
        assert_eq!(source.catalogs.get(), 0);
        assert!(source.headers.borrow().is_empty());
        assert_eq!(context.cancellation.is_cancelled(), cancel);
        assert_eq!(controller.image_authority_for_test(), before);
    }
}

#[test]
fn scene_admission_wait_does_not_enlarge_the_captured_read_byte_budget() {
    let (_dir, controller, scene) = payload_fixture("SceneAdmissionWaitBudget");
    let before = controller.image_authority_for_test();
    let project = controller.current_project_id().unwrap();
    let session = controller.session.as_ref().unwrap();
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let described = describe(&controller, scene);
    let view = described
        .snapshot()
        .resources
        .models
        .values()
        .next()
        .unwrap()
        .version;
    let source = descriptor_reader(
        &controller,
        DescriptorStage::Header,
        ProjectSessionErrorCode::Busy,
        false,
    );
    source.blocked_header.set(Some(view));
    let waiting = RetryingSceneReadPort::await_busy(&source);
    let context = OperationContext::default()
        .with_budget(1)
        .with_priority(cell_storage::OperationPriority::Low);
    let error = pollster::block_on(waiting.read(
        project,
        view,
        "content",
        32 * 1024 * 1024,
        revision,
        context.clone(),
    ))
    .unwrap_err();
    assert_eq!(
        error.code(),
        ProjectSessionErrorCode::BudgetExceeded,
        "{error:?}"
    );
    let leases = source.leases.borrow();
    assert_eq!(leases.len(), 21);
    assert!(leases.iter().all(|lease| lease == &leases[0]));
    assert_eq!(leases[0].context_bytes, Some(1));
    assert_eq!(leases[0].max_bytes, 32 * 1024 * 1024);
    assert_eq!(context.byte_budget, Some(1));
    assert!(source.headers.borrow().is_empty());
    assert_eq!(controller.image_authority_for_test(), before);
}
