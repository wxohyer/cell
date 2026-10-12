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
