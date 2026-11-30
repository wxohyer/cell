//! Original creation publication coordinates. These data locate an existing
//! candidate; they are neither a writer capability nor an Applied proof.
//! 可反序列化的内容始终是不可信定位提示；恢复必须重验实际原plan与Root。
use crate::reference_format as refs;
use db::{BlobId, ProjectId};
use std::sync::Arc;
mod storage_view;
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
    /// 原创建已发布，后续Session打开仍需重验原final；不是允许重发Create。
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
        crate::reference_format::require(
            original.source_head.is_none() && original.storage_generation == 2,
            "creation recovery requires original initial publication coordinates",
        )?;
        crate::reference_format::require(
            value.target.project_id == original.project,
            "creation recovery target project differs from original publication",
        )?;
        crate::reference_format::require(
            !value.target.name.trim().is_empty()
                && value.target.name.len() <= 255
                && !value.target.name.chars().any(char::is_control),
            "creation recovery target name",
        )?;
        if let crate::ProjectLocator::BrowserProject(id) = &value.target.locator {
            crate::reference_format::require(
                *id == original.project,
                "creation recovery browser target identity",
            )?;
        }
        Ok(())
    }
}

/// 仅由实际原plan的完整验证和backend ACK产生；不可反序列化、不可复制。
/// 它持有原语义候选与同attempt余量，交接时不能重开另一份Cold或换解释器。
pub(crate) struct CreationPublicationConfirmed {
    publication: ProjectReferencePublicationRecovery,
    name: String,
    #[cfg(target_arch = "wasm32")]
    created_at: chrono::DateTime<chrono::Utc>,
    loaded: refs::ReferenceLoaded,
    domains: Vec<Arc<dyn crate::ProjectDomainAdapter>>,
    limits: db::HistoryLimits,
    guard: crate::ProjectReferenceWriterGuard,
    budget: refs::Budget,
}
impl CreationPublicationConfirmed {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn publication(&self) -> &ProjectReferencePublicationRecovery {
        &self.publication
    }
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn created_at(&self) -> chrono::DateTime<chrono::Utc> {
        self.created_at
    }
    pub(crate) async fn into_verified<S: cell_storage::AsyncStorage>(
        mut self,
        storage: &S,
    ) -> Result<
        (
            refs::ReferenceLoaded,
            Vec<Arc<dyn crate::ProjectDomainAdapter>>,
            db::HistoryLimits,
        ),
        crate::ProjectCommandError,
    > {
        refs::CreationPublicationPlan::verify_handoff(
            storage,
            &self.guard,
            &self.publication,
            &self.loaded.runtime.head.bytes,
            &mut self.budget,
        )
        .await?;
        self.loaded.runtime.fence = Some(self.guard);
        self.loaded.runtime.creation_publication = Some(self.publication);
        Ok((self.loaded, self.domains, self.limits))
    }
}

/// 一个显式恢复attempt只拥有一份有限预算。定位hint不授权限或writer；
/// provider先以真实位置/index限制Source(None)，并持续持有实际writer guard。
pub(crate) async fn recover_publication<S: cell_storage::AsyncStorage>(
    storage: &S,
    hint: &ProjectReferencePublicationRecovery,
    fence: &crate::ProjectReferenceWriterGuard,
    domains: &[Arc<dyn crate::ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    allow_initial_source: bool,
    expected_name: &str,
) -> Result<CreationPublicationConfirmed, crate::ProjectCommandError> {
    let mut budget = refs::Budget::cold();
    fence.check(hint.project)?;
    let plan =
        refs::CreationPublicationPlan::read(storage, hint, allow_initial_source, &mut budget)
            .await?;
    let head_path = cell_storage::VirtualPath::new(
        cell_storage::StorageScheme::Project,
        crate::publication::PROJECT_HEAD_PATH,
    )
    .map_err(refs::io)?;
    let view = storage_view::CandidateHead {
        storage,
        head_path,
        bytes: plan.final_bytes(),
    };
    // validation-only视图的所有write都拒绝；完整domain/history/closure仍走唯一loader。
    let mut loaded = refs::open_with_budget(
        &view,
        crate::ProjectAccessMode::ReadOnly,
        domains,
        limits,
        None,
        Some(hint.final_head),
        &mut budget,
    )
    .await?;
    refs::require(
        loaded.runtime.project == hint.project
            && loaded.runtime.state_root == *plan.state_root()
            && loaded.revision.value() == 1
            && loaded.cursor.seq == 0
            && loaded.saved_through == loaded.cursor
            && loaded.history.undo_len() == 0
            && loaded.history.redo_len() == 0
            && loaded.runtime.results.len() == 0
            && loaded.state.working_copies.values().all(|copy| !copy.dirty),
        "creation recovery requires the original complete initial candidate",
    )?;
    refs::require(
        loaded.settings.name == expected_name,
        "creation recovery target name differs from original verified candidate",
    )?;
    let metadata = (std::mem::size_of::<CreationPublicationConfirmed>()
        + domains.len() * std::mem::size_of::<Arc<dyn crate::ProjectDomainAdapter>>())
        as u64
        + loaded.settings.name.len() as u64;
    budget.work(metadata)?;
    budget.stage(metadata)?;
    budget.resident(metadata)?;
    let name = loaded.settings.name.clone();
    #[cfg(target_arch = "wasm32")]
    let created_at = loaded.state.catalog.created_at;
    let confirmed = plan.acknowledge(storage, fence, &mut budget).await?;
    loaded.runtime.head = confirmed;
    Ok(CreationPublicationConfirmed {
        publication: plan.original().clone(),
        name,
        #[cfg(target_arch = "wasm32")]
        created_at,
        loaded,
        domains: domains.to_vec(),
        limits,
        guard: fence.clone(),
        budget,
    })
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
