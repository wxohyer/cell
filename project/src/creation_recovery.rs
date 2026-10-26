//! Original creation publication coordinates. These data locate an existing
//! candidate; they are neither a writer capability nor an Applied proof.
//! Deliberately no Deserialize or public unchecked constructor.
use db::{BlobId, ProjectId};
#[derive(Clone, Debug, serde::Serialize)]
pub struct ProjectReferencePublicationRecovery {
    pub(crate) project: ProjectId,
    pub(crate) publication: crate::ProjectCommandId,
    pub(crate) plan: BlobId,
    pub(crate) source_head: Option<BlobId>,
    pub(crate) intent_head: BlobId,
    pub(crate) final_head: BlobId,
    pub(crate) storage_generation: u64,
}
impl ProjectReferencePublicationRecovery {
    pub fn project(&self) -> ProjectId {
        self.project
    }
    pub fn publication(&self) -> crate::ProjectCommandId {
        self.publication
    }
    pub fn plan(&self) -> BlobId {
        self.plan
    }
    pub fn source_head(&self) -> Option<BlobId> {
        self.source_head
    }
    pub fn intent_head(&self) -> BlobId {
        self.intent_head
    }
    pub fn final_head(&self) -> BlobId {
        self.final_head
    }
    pub fn storage_generation(&self) -> u64 {
        self.storage_generation
    }
}
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectCreationRecoveryStage {
    HeadPublication,
    WorkspaceStagingSync,
    WorkspaceRename,
    WorkspaceParentSync,
    BrowserNotification,
    BrowserIndex,
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct ProjectCreationRecoveryContext {
    pub(crate) publication: ProjectReferencePublicationRecovery,
    pub(crate) stage: ProjectCreationRecoveryStage,
    pub(crate) rename_confirmed: bool,
    pub(crate) target: crate::ProjectStoreRecord,
    pub(crate) retained_locator: Option<crate::ProjectLocator>,
    pub(crate) browser_database: Option<String>,
    pub(crate) index_registered: bool,
}
impl ProjectCreationRecoveryContext {
    pub fn stage(&self) -> &ProjectCreationRecoveryStage {
        &self.stage
    }
    /// True only after the no-overwrite rename returned success. False does
    /// not assert absence at the target or permit a new Create.
    pub fn rename_confirmed(&self) -> bool {
        self.rename_confirmed
    }

    pub fn publication(&self) -> &ProjectReferencePublicationRecovery {
        &self.publication
    }
    pub fn target(&self) -> &crate::ProjectStoreRecord {
        &self.target
    }
    pub fn retained_locator(&self) -> Option<&crate::ProjectLocator> {
        self.retained_locator.as_ref()
    }
    pub fn browser_database(&self) -> Option<&str> {
        self.browser_database.as_deref()
    }
    /// True means index publication was acknowledged. False is not proof of absence.
    pub fn index_registered(&self) -> bool {
        self.index_registered
    }
}
pub(crate) struct InitializationError {
    pub command: crate::ProjectCommandError,
    pub recovery: Option<ProjectReferencePublicationRecovery>,
}
impl From<crate::ProjectCommandError> for InitializationError {
    fn from(command: crate::ProjectCommandError) -> Self {
        Self {
            command,
            recovery: None,
        }
    }
}
