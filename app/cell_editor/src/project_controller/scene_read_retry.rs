//! Retry one authorized Scene read stage while keeping its original request and cancellation.
//! The root TaskHost owns the wait, so progress does not depend on visible window frames.
use cell_project::{
    ProjectRevision, ProjectSessionErrorCode, ProjectSessionFuture, ProjectSessionPortError,
};
use cell_storage::OperationContext;
use db::{AssetId, ProjectId};
use scene_editor::{
    SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob, SceneSnapshotReadPort,
};

pub(crate) struct RetryingSceneReadPort<'a> {
    inner: &'a dyn SceneSnapshotReadPort,
    wait_after_busy: bool,
}

impl<'a> RetryingSceneReadPort<'a> {
    pub(super) fn new(inner: &'a dyn SceneSnapshotReadPort) -> Self {
        Self {
            inner,
            wait_after_busy: false,
        }
    }
    /// A Scene task may remain pending at one immutable read stage. Successfully
    /// returned author/catalog/descriptors remain in the caller's existing future.
    /// The ordinary constructor and all synchronous methods keep bounded semantics.
    pub(crate) fn await_busy(inner: &'a dyn SceneSnapshotReadPort) -> Self {
        Self {
            inner,
            wait_after_busy: true,
        }
    }
    async fn stage<T, F, Fut>(
        &self,
        context: &OperationContext,
        phase: &'static str,
        mut read: F,
    ) -> Result<T, ProjectSessionPortError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, ProjectSessionPortError>>,
    {
        loop {
            // Each round keeps the existing nine-attempt read policy and the
            // exact original request/context; no Scene-level operation is replayed.
            match crate::run_input::read_with_backoff(context, &mut read).await {
                Err(cause)
                    if self.wait_after_busy && cause.code() == ProjectSessionErrorCode::Busy =>
                {
                    super::scene_loading::yield_scene_batch().await;
                }
                Err(cause) if self.wait_after_busy => {
                    return Err(ProjectSessionPortError::new(
                        cause.code(),
                        cause.operation(),
                        format!("[{phase}] {}", cause.provider_message()),
                    ));
                }
                result => return result,
            }
        }
    }
}

impl SceneSnapshotReadPort for RetryingSceneReadPort<'_> {
    fn reauthorize_resource<'a>(
        &'a self,
        project: ProjectId,
        view: cell_3d::projection::ResourceVersion,
        content: db::BlobId,
        content_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, u64> {
        Box::pin(async move {
            // Preserve the inner reader's immutable-source capability. Falling back to this
            // wrapper's read() would silently reread/hash the complete header at every batch.
            self.stage(&context, "resource checkpoint", || {
                self.inner.reauthorize_resource(
                    project,
                    view,
                    content,
                    content_bytes,
                    revision,
                    context.clone(),
                )
            })
            .await
        })
    }
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            self.stage(&context, "author", || {
                self.inner
                    .author(project, asset, revision, max_bytes, context.clone())
            })
            .await
        })
    }

    fn catalog(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<SceneProjectionCatalog, ProjectSessionPortError> {
        self.inner.catalog(project, revision)
    }

    fn check_generation(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.check_generation(project, revision)
    }

    fn catalog_async<'a>(
        &'a self,
        project: ProjectId,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneProjectionCatalog> {
        Box::pin(async move {
            self.stage(&context, "catalog", || {
                self.inner.catalog_async(project, revision, context.clone())
            })
            .await
        })
    }

    fn check_generation_async<'a>(
        &'a self,
        project: ProjectId,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            self.stage(&context, "generation", || {
                self.inner
                    .check_generation_async(project, revision, context.clone())
            })
            .await
        })
    }

    fn read<'a>(
        &'a self,
        project: ProjectId,
        view: cell_3d::projection::ResourceVersion,
        role: &'a str,
        max_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            self.stage(
                &context,
                if role == "content" {
                    "descriptor"
                } else {
                    "payload"
                },
                || {
                    self.inner
                        .read(project, view, role, max_bytes, revision, context.clone())
                },
            )
            .await
        })
    }
}
