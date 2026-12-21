//! Minimal publication storage kernel used by V3 document-addressed sessions.

use crate::ProjectCommitError;
use cell_storage::{AsyncStorage, OperationContext, StorageError, VirtualPath};

pub const PROJECT_HEAD_PATH: &str = ".cell/HEAD.json";
pub(crate) const MAX_IMPORTED_OBJECT_BYTES: u64 = 4 * 1024 * 1024;

pub struct ProjectPublisher<S> {
    storage: S,
}

impl<S: AsyncStorage> ProjectPublisher<S> {
    pub fn new(storage: S) -> Self {
        Self { storage }
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    pub(crate) async fn store_immutable_at(
        &self,
        target: VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), ProjectCommitError> {
        match self.storage.metadata_async(&target).await {
            Ok(metadata) => {
                if metadata.is_directory || metadata.len != bytes.len() as u64 {
                    return Err(ProjectCommitError::RecoveryRequired {
                        path: PROJECT_HEAD_PATH.into(),
                        message: "immutable object changed".into(),
                    });
                }
                let bounded = context.clone().with_budget(bytes.len() as u64);
                if self.storage.read_async(&target, &bounded).await? != bytes {
                    return Err(ProjectCommitError::RecoveryRequired {
                        path: PROJECT_HEAD_PATH.into(),
                        message: "immutable object changed".into(),
                    });
                }
            }
            Err(StorageError::NotFound(_)) => {
                crate::diagnostics::write_atomic(&self.storage, &target, bytes, context).await?;
            }
            Err(error) => return Err(error.into()),
        }
        context.check(bytes.len() as u64)?;
        Ok(())
    }
}
