//! Retry one authorized Scene read stage while keeping its original request and cancellation.
//! The root TaskHost owns the wait, so progress does not depend on visible window frames.
use cell_project::{ProjectRevision, ProjectSessionFuture, ProjectSessionPortError};
use cell_storage::OperationContext;
use db::{AssetId, ProjectId};
use scene_editor::{
    SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob, SceneSnapshotReadPort,
};

pub(super) struct RetryingSceneReadPort<'a> {
    inner: &'a dyn SceneSnapshotReadPort,
}

impl<'a> RetryingSceneReadPort<'a> {
    pub(super) fn new(inner: &'a dyn SceneSnapshotReadPort) -> Self {
        Self { inner }
    }
}

impl SceneSnapshotReadPort for RetryingSceneReadPort<'_> {
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            crate::run_input::read_with_backoff(&context, || {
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
            crate::run_input::read_with_backoff(&context, || {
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
            crate::run_input::read_with_backoff(&context, || {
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
            crate::run_input::read_with_backoff(&context, || {
                self.inner
                    .read(project, view, role, max_bytes, revision, context.clone())
            })
            .await
        })
    }
}
