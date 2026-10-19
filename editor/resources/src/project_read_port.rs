//! Exact ProjectSession read adapter. Authority and generation remain owned by Project.
use crate::from_project_error;
use cell_project::{ProjectResourceBlobRequest, ProjectRevision, ProjectSessionQueryPort};
use cell_resources::{ResourceError, ResourceErrorCode, read_port::*};
use cell_storage::OperationContext;

pub struct ProjectResourceReadPort<'a> {
    port: &'a dyn ProjectSessionQueryPort,
    revision: ProjectRevision,
}
impl<'a> ProjectResourceReadPort<'a> {
    pub fn new(port: &'a dyn ProjectSessionQueryPort, revision: ProjectRevision) -> Self {
        Self { port, revision }
    }
}
impl ResourceReadPort for ProjectResourceReadPort<'_> {
    fn read<'a>(
        &'a self,
        request: ResourceReadRequest,
        context: OperationContext,
    ) -> ResourceFuture<'a, ResourceReadBlob> {
        Box::pin(async move {
            let result = self
                .port
                .read_resource_blob(
                    ProjectResourceBlobRequest {
                        project: request.key.project,
                        asset: request.key.asset,
                        revision: request.key.revision,
                        role: request.role,
                        max_bytes: request.max_bytes,
                        expected_project_revision: Some(self.revision),
                    },
                    context,
                )
                .await
                .map_err(from_project_error)?;
            if result.project_revision != self.revision {
                return Err(ResourceError::new(
                    ResourceErrorCode::InvalidRequest,
                    "read Project resource",
                    "Project blob response generation mismatch",
                ));
            }
            Ok(ResourceReadBlob {
                key: ResourceSourceKey {
                    project: result.project,
                    asset: result.asset,
                    revision: result.revision,
                },
                role: result.role,
                blob: result.blob,
                bytes: result.bytes,
            })
        })
    }
}
