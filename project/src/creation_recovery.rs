//! Original creation publication coordinates retained for protocol compatibility.

use db::{BlobId, ProjectId};

fn require(ok: bool, message: &'static str) -> Result<(), crate::ProjectCommandError> {
    if ok {
        Ok(())
    } else {
        Err(crate::ProjectCommandError::new(
            crate::ProjectErrorCode::InvalidRequest,
            message,
        ))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectCreationRecoveryStage {
    HeadPublication,
    WorkspaceStagingSync,
    WorkspaceRename,
    WorkspaceParentSync,
    BrowserNotification,
    BrowserIndex,
    Open,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectCreationRecoveryContext {
    pub(crate) publication: ProjectReferencePublicationRecovery,
    pub(crate) stage: ProjectCreationRecoveryStage,
    pub(crate) rename_confirmed: bool,
    pub(crate) target: crate::ProjectStoreRecord,
    pub(crate) retained_locator: Option<crate::ProjectLocator>,
    pub(crate) browser_database: Option<String>,
    pub(crate) index_registered: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectCreationRecoveryRequest {
    pub context: ProjectCreationRecoveryContext,
}

impl ProjectCreationRecoveryRequest {
    pub fn new(context: ProjectCreationRecoveryContext) -> Self {
        Self { context }
    }

    pub(crate) fn validate(&self) -> Result<(), crate::ProjectCommandError> {
        let value = &self.context;
        let original = &value.publication;
        require(
            original.source_head.is_none() && original.storage_generation == 2,
            "creation recovery requires original initial publication coordinates",
        )?;
        require(
            value.target.project_id == original.project,
            "creation recovery target project differs from original publication",
        )?;
        require(
            !value.target.name.trim().is_empty()
                && value.target.name.len() <= 255
                && !value.target.name.chars().any(char::is_control),
            "creation recovery target name",
        )?;
        if let crate::ProjectLocator::BrowserProject(id) = &value.target.locator {
            require(
                *id == original.project,
                "creation recovery browser target identity",
            )?;
        }
        Ok(())
    }
}

impl ProjectCreationRecoveryContext {
    pub fn stage(&self) -> &ProjectCreationRecoveryStage {
        &self.stage
    }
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
    pub fn index_registered(&self) -> bool {
        self.index_registered
    }
}
