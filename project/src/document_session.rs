//! Document-addressed ProjectSession. An open document owns a verified working
//! set. A selected HEAD owns the project directory, including unopened assets.

use std::sync::Arc;

use db::{AssetId, AssetRecord, ProjectId, ProjectManifest};

use crate::{
    AuthorizationRequirement, ProjectAccessMode, ProjectCommand, ProjectCommandError,
    ProjectCommandId, ProjectCommandPreview, ProjectCommandResult, ProjectDomainDeltaResult,
    ProjectDomainWorkingState, ProjectEditSessionId, ProjectErrorCode, ProjectRevision,
    ProjectSessionFuture, ProjectSessionPortError,
};

#[path = "document_session_runtime.rs"]
mod runtime;

#[cfg(not(target_arch = "wasm32"))]
#[path = "document_session_native.rs"]
pub(crate) mod native;

#[derive(Clone)]
pub struct ProjectDocumentPageGroup {
    pub role: u8,
    pub first: [u8; 16],
    pub last: [u8; 16],
    pub chunks: Arc<[Vec<u8>]>,
}

#[derive(Clone)]
pub struct ProjectDocumentPages {
    pub groups: Vec<ProjectDocumentPageGroup>,
}

pub struct ProjectDocumentPageEdit {
    pub candidate: Arc<dyn ProjectDomainWorkingState>,
    pub result: ProjectDomainDeltaResult,
    pub replacement: Option<(usize, ProjectDocumentPageGroup)>,
}

/// Trusted lifecycle input for a newly created container.
pub struct ProjectDocumentInitialState {
    pub main: Option<AssetId>,
    pub assets: Vec<db::AssetImport>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ProjectDocumentBaseline {
    project: ProjectId,
    asset: AssetId,
    session: ProjectEditSessionId,
    project_revision: ProjectRevision,
    document_revision: u64,
    saved: bool,
}

impl ProjectDocumentBaseline {
    pub const fn project(self) -> ProjectId {
        self.project
    }
    pub const fn asset(self) -> AssetId {
        self.asset
    }
    pub const fn session(self) -> ProjectEditSessionId {
        self.session
    }
    pub const fn project_revision(self) -> ProjectRevision {
        self.project_revision
    }
    pub const fn document_revision(self) -> u64 {
        self.document_revision
    }
}

#[derive(Clone)]
pub struct ProjectDocumentSnapshot {
    pub asset: AssetRecord,
    pub baseline: ProjectDocumentBaseline,
    pub working: Arc<dyn ProjectDomainWorkingState>,
    pub dirty: bool,
}

pub struct ProjectDocumentCommandReceipt {
    pub result: ProjectCommandResult,
    pub baseline: ProjectDocumentBaseline,
}

pub struct ProjectDocumentPreparedCommand {
    preview: ProjectCommandPreview,
    requirements: Vec<AuthorizationRequirement>,
    body: runtime::Prepared,
}

impl ProjectDocumentPreparedCommand {
    pub fn preview(&self) -> &ProjectCommandPreview {
        &self.preview
    }
    pub fn authorization_requirements(&self) -> &[AuthorizationRequirement] {
        &self.requirements
    }
    pub fn is_verified_domain_noop(&self) -> bool {
        self.preview.changes.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectDocumentSessionState {
    pub author: u64,
    pub recovery_synced: u64,
    pub saved_through: u64,
    pub dirty: bool,
    pub save_in_flight: bool,
    pub publication_uncertain: bool,
}

pub trait ProjectDocumentSessionPort {
    fn manifest(&self) -> &ProjectManifest;
    fn access_mode(&self) -> ProjectAccessMode;
    fn current_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError>;
    fn state(&self) -> Result<ProjectDocumentSessionState, ProjectSessionPortError>;
    fn authorize_project_view(&self) -> Result<(), ProjectSessionPortError>;
    fn authorize_document_view(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> Result<(), ProjectSessionPortError>;
    fn authorize_document_edit(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> Result<(), ProjectSessionPortError>;
    fn recheck_saved_document(
        &self,
        baseline: ProjectDocumentBaseline,
    ) -> ProjectSessionFuture<'_, ()>;
    fn open_document(&self, asset: AssetId) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot>;
    fn current_open_document(
        &self,
        asset: AssetId,
    ) -> Result<ProjectDocumentSnapshot, ProjectSessionPortError>;
    fn query_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView>;
    fn query_projected_document(
        &self,
        baseline: ProjectDocumentBaseline,
        query: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView>;
    fn open_saved_document(
        &self,
        asset: AssetId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentSnapshot>;
    fn prepare_document_command(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentPreparedCommand>;
    fn apply_prepared_document_command(
        &self,
        plan: ProjectDocumentPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt>;
    fn execute_document_command(
        &self,
        baseline: ProjectDocumentBaseline,
        command: ProjectCommand,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt> {
        Box::pin(async move {
            use cell_id::{IdGeneratorExt, SystemIdGenerator};
            let plan = self
                .prepare_document_command(baseline, SystemIdGenerator.generate(), command)
                .await?;
            self.apply_prepared_document_command(plan).await
        })
    }
    fn flush_document_recovery(&self) -> ProjectSessionFuture<'_, u64>;
    fn save_document_project(
        &self,
        baseline: ProjectDocumentBaseline,
        command_id: ProjectCommandId,
    ) -> ProjectSessionFuture<'_, ProjectDocumentCommandReceipt>;
}

#[cfg(not(target_arch = "wasm32"))]
pub type ProjectDocumentProjectHandle = Arc<dyn ProjectDocumentSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
pub type ProjectDocumentProjectHandle = std::rc::Rc<dyn ProjectDocumentSessionPort>;

pub(crate) fn unsupported(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}
