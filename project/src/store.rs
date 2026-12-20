//! 项目存储门面：定义项目定位符、创建模板、存储提供者/远端网关 trait 与用户状态编解码，并聚合桌面端与 Web 端实现子模块。

//! Project discovery, creation and user-state providers.

use std::{future::Future, path::PathBuf, pin::Pin};

use db::ProjectId;
use serde::{Deserialize, Serialize};

use crate::{ProjectAccessMode, ProjectSessionHandle};

pub const EXPLORER_VIEW_STATE_KEY: &str = "explorer-view";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum ProjectLocator {
    DesktopPath(PathBuf),
    BrowserProject(ProjectId),
    RemoteProject(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectCreateRequest {
    pub name: String,
    pub locator: Option<ProjectLocator>,
}

/// Trusted Host factory. Core assigns asset identities inside the formal
/// create transaction; external seed JSON is not accepted by this interface.
#[derive(Clone, Debug)]
pub struct ProjectTemplateAsset {
    pub kind: db::AssetKind,
    pub path: db::AssetPath,
    pub display_name: String,
}
pub trait ProjectCreationTemplate: Send + Sync {
    fn profile_id(&self) -> &'static str;
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset>;
    fn domain_adapters(&self) -> Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>;
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, crate::ProjectCommandError>;
    /// 可信工厂可使用本次已准备的确切注册 Adapter；默认保持纯数据工厂接口。
    fn create_document_with_adapter(
        &self,
        index: usize,
        asset: db::AssetId,
        _adapter: &dyn crate::ProjectDomainAdapter,
    ) -> Result<Vec<u8>, crate::ProjectCommandError> {
        self.create_document(index, asset)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectStoreRecord {
    pub project_id: ProjectId,
    pub name: String,
    pub locator: ProjectLocator,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectStoreCapabilities {
    pub create: bool,
    pub open: bool,
    pub list: bool,
    pub delete: bool,
    pub persistent_user_state: bool,
}

pub type ProjectStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, ProjectStoreError>> + 'a>>;

fn creation_command_store_error(error: crate::ProjectCommandError) -> ProjectStoreError {
    use crate::ProjectErrorCode as Code;
    let code = match error.code {
        Code::InvalidRequest | Code::InvalidTarget => ProjectStoreErrorCode::InvalidRequest,
        Code::ResultDetailsExpired => ProjectStoreErrorCode::Conflict,
        Code::BudgetExceeded => ProjectStoreErrorCode::BudgetExceeded,
        Code::PermissionDenied => ProjectStoreErrorCode::PermissionDenied,
        Code::TargetNotFound => ProjectStoreErrorCode::NotFound,
        Code::RevisionConflict | Code::RevisionOverflow | Code::PathConflict => {
            ProjectStoreErrorCode::Conflict
        }
        Code::Unsupported => ProjectStoreErrorCode::Unsupported,
        Code::RecoveryRequired | Code::FaultedSession => ProjectStoreErrorCode::StorageUnavailable,
        Code::Cancelled | Code::AdapterFailure | Code::OperationFailed => {
            ProjectStoreErrorCode::Internal
        }
    };
    ProjectStoreError::provider_with_code(code, "recover original project creation", error)
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectStoreError {
    #[error("original project creation needs reconciliation: {error}")]
    CreationRecovery {
        context: crate::ProjectCreationRecoveryContext,
        error: Box<ProjectStoreError>,
    },
    /// Publication succeeded. The caller must retain this receipt and open, never retry Create.
    #[error("工程已创建但暂未打开：{record:?}；{error}")]
    PublishedNeedsOpen {
        record: ProjectStoreRecord,
        error: Box<ProjectStoreError>,
    },
    #[error("项目创建结果尚未确认；请核对目标后再操作：{0}")]
    OutcomeUnknown(Box<ProjectStoreError>),
    #[error("project store does not support {operation}")]
    Unsupported { operation: &'static str },
    #[error(transparent)]
    ReadAdmission(#[from] crate::ProjectReadAdmissionError),
    #[error("project locator is invalid for this provider: {0:?}")]
    InvalidLocator(ProjectLocator),
    #[error("project store {operation} failed: {message}")]
    Provider {
        code: ProjectStoreErrorCode,
        operation: &'static str,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStoreErrorCode {
    InvalidRequest,
    BudgetExceeded,
    InvalidLocator,
    NotFound,
    AlreadyExists,
    LeaseBusy,
    PermissionDenied,
    StorageUnavailable,
    AuthenticationRequired,
    Offline,
    Conflict,
    Transport,
    Unsupported,
    Internal,
}

impl ProjectStoreError {
    pub fn provider_with_code(
        code: ProjectStoreErrorCode,
        operation: &'static str,
        error: impl std::fmt::Display,
    ) -> Self {
        Self::Provider {
            code,
            operation,
            message: error.to_string(),
        }
    }

    /// Original plan/target coordinates survive outer Unknown/NeedsOpen
    /// wrappers. This data does not authorize a retry or prove publication.
    pub fn creation_recovery(&self) -> Option<&crate::ProjectCreationRecoveryContext> {
        match self {
            Self::CreationRecovery { context, .. } => Some(context),
            Self::PublishedNeedsOpen { error, .. } | Self::OutcomeUnknown(error) => {
                error.creation_recovery()
            }
            _ => None,
        }
    }
    pub const fn code(&self) -> ProjectStoreErrorCode {
        match self {
            Self::PublishedNeedsOpen { error, .. }
            | Self::OutcomeUnknown(error)
            | Self::CreationRecovery { error, .. } => error.code(),
            Self::Unsupported { .. } => ProjectStoreErrorCode::Unsupported,
            Self::ReadAdmission(
                crate::ProjectReadAdmissionError::BudgetExceeded
                | crate::ProjectReadAdmissionError::Overflow,
            ) => ProjectStoreErrorCode::BudgetExceeded,
            Self::ReadAdmission(crate::ProjectReadAdmissionError::Unavailable) => {
                ProjectStoreErrorCode::Unsupported
            }
            Self::InvalidLocator(_) => ProjectStoreErrorCode::InvalidLocator,
            Self::Provider { code, .. } => *code,
        }
    }
}

pub trait ProjectStoreProvider {
    fn create_document_project(
        &self,
        _request: ProjectCreateRequest,
        _initial: crate::ProjectDocumentInitialState,
        _command: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "create document project",
            })
        })
    }

    fn create_document_project_from_snapshot(
        &self,
        _request: ProjectCreateRequest,
        _snapshot: crate::ProjectDocumentSnapshotState,
        _command: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "save project as latest document format",
            })
        })
    }

    fn open_document_project(
        &self,
        _locator: ProjectLocator,
        _access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "open document project",
            })
        })
    }
    fn list_document_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "list document projects",
            })
        })
    }

    fn import_document_project(
        &self,
        _request: crate::ProjectImportRequest,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "import document project",
            })
        })
    }

    /// Reconcile only the original creation candidate. The request is a
    /// locator hint; the provider must reacquire authority and verify it.
    fn recover_project_creation(
        &self,
        _request: crate::ProjectCreationRecoveryRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "recover original project creation",
            })
        })
    }

    fn capabilities(&self) -> ProjectStoreCapabilities;

    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>>;

    /// Recent navigation is user state, never project author content.
    fn list_recent_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        self.list_projects()
    }
    fn remember_recent_project(&self, _record: ProjectStoreRecord) -> ProjectStoreFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn create_project(
        &self,
        request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle>;

    fn register_domain_adapters(
        &self,
        _domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
    ) -> Result<(), ProjectStoreError> {
        Err(ProjectStoreError::Unsupported {
            operation: "register project domains",
        })
    }
    fn register_creation_template(
        &self,
        _template: std::sync::Arc<dyn ProjectCreationTemplate>,
    ) -> Result<(), ProjectStoreError> {
        Err(ProjectStoreError::Unsupported {
            operation: "register creation template",
        })
    }
    fn create_project_with_profile(
        &self,
        _request: ProjectCreateRequest,
        _profile: String,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "create project with profile",
            })
        })
    }

    fn import_project(
        &self,
        _request: crate::ProjectImportRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "import project",
            })
        })
    }

    fn open_project(
        &self,
        locator: ProjectLocator,
        access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle>;

    /// Optional known-layout admission. Unsupported providers must not silently
    /// ignore a strict request. A synchronous refusal creates no boxed future.
    fn open_project_with_read_admission(
        &self,
        locator: ProjectLocator,
        access_mode: ProjectAccessMode,
        admission: Option<crate::ProjectReadAdmissionHandle>,
    ) -> Result<ProjectStoreFuture<'_, ProjectSessionHandle>, ProjectStoreError> {
        if admission.is_some() {
            Err(ProjectStoreError::Unsupported {
                operation: "admitted project open",
            })
        } else {
            Ok(self.open_project(locator, access_mode))
        }
    }

    /// Explicitly open a separate read-only recovery view of the selected project.
    /// It does not replace, reload or release an existing writer, nor carry its
    /// in-memory Undo history. The caller retains unknown-operation evidence.
    fn open_project_readonly_recovery(
        &self,
        _locator: ProjectLocator,
        _expected_project: ProjectId,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "open read-only recovery view",
            })
        })
    }

    fn delete_project(&self, _locator: ProjectLocator) -> ProjectStoreFuture<'_, ()> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "delete project",
            })
        })
    }

    fn read_user_state(
        &self,
        project: ProjectId,
        key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>>;

    fn write_user_state(
        &self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()>;
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredUserState {
    schema_version: u32,
    bytes: Vec<u8>,
}
fn encode_user_state(bytes: Vec<u8>) -> Result<Vec<u8>, ProjectStoreError> {
    serde_json::to_vec(&StoredUserState {
        schema_version: 1,
        bytes,
    })
    .map_err(|e| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidRequest,
            "encode user state",
            e,
        )
    })
}
fn decode_user_state(bytes: &[u8]) -> Result<Vec<u8>, ProjectStoreError> {
    let state: StoredUserState = serde_json::from_slice(bytes).map_err(|e| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidRequest,
            "read user state",
            e,
        )
    })?;
    if state.schema_version != 1 {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Unsupported,
            "read user state",
            "unsupported Cell format generation",
        ));
    }
    Ok(state.bytes)
}

#[cfg(not(target_arch = "wasm32"))]
pub type ProjectStoreProviderHandle = std::sync::Arc<dyn ProjectStoreProvider + Send + Sync>;

#[cfg(target_arch = "wasm32")]
pub type ProjectStoreProviderHandle = std::rc::Rc<dyn ProjectStoreProvider>;

/// Transport-facing boundary implemented by an authenticated remote project service adapter.
///
/// The gateway returns the same high-level Session Handle as local providers; network protocol,
/// DB/object-store layout and credential refresh remain outside editor business logic.
pub trait RemoteProjectGateway {
    fn capabilities(&self) -> ProjectStoreCapabilities;
    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>>;
    fn create_project(
        &self,
        request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle>;
    fn open_project(
        &self,
        remote_id: String,
        access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle>;
    fn delete_project(&self, remote_id: String) -> ProjectStoreFuture<'_, ()>;
    fn read_user_state(
        &self,
        project: ProjectId,
        key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>>;
    fn write_user_state(
        &self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()>;
}

#[cfg(not(target_arch = "wasm32"))]
pub type RemoteProjectGatewayHandle = std::sync::Arc<dyn RemoteProjectGateway + Send + Sync>;

#[cfg(target_arch = "wasm32")]
pub type RemoteProjectGatewayHandle = std::rc::Rc<dyn RemoteProjectGateway>;

pub struct RemoteProjectStoreProvider {
    gateway: RemoteProjectGatewayHandle,
}

impl RemoteProjectStoreProvider {
    pub fn new(gateway: RemoteProjectGatewayHandle) -> Self {
        Self { gateway }
    }
}

impl ProjectStoreProvider for RemoteProjectStoreProvider {
    fn capabilities(&self) -> ProjectStoreCapabilities {
        self.gateway.capabilities()
    }

    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        self.gateway.list_projects()
    }

    fn create_project(
        &self,
        request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        self.gateway.create_project(request)
    }

    fn open_project(
        &self,
        locator: ProjectLocator,
        access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        match locator {
            ProjectLocator::RemoteProject(remote_id) => {
                self.gateway.open_project(remote_id, access_mode)
            }
            locator => Box::pin(async move { Err(ProjectStoreError::InvalidLocator(locator)) }),
        }
    }

    fn delete_project(&self, locator: ProjectLocator) -> ProjectStoreFuture<'_, ()> {
        match locator {
            ProjectLocator::RemoteProject(remote_id) => self.gateway.delete_project(remote_id),
            locator => Box::pin(async move { Err(ProjectStoreError::InvalidLocator(locator)) }),
        }
    }

    fn read_user_state(
        &self,
        project: ProjectId,
        key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
        self.gateway.read_user_state(project, key)
    }

    fn write_user_state(
        &self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()> {
        self.gateway.write_user_state(project, key, bytes)
    }
}


#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod desktop;

#[cfg(not(target_arch = "wasm32"))]
pub use desktop::DesktopProjectStoreProvider;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub(crate) use web::web_store_error;
#[cfg(target_arch = "wasm32")]
pub use web::{WebProjectStoreProvider, into_handle as web_provider_handle};

#[cfg(test)]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod recent_project_tests;

#[derive(Default)]
pub(crate) struct CreationRegistry(std::sync::Mutex<CreationRegistryInner>);

#[derive(Default)]
struct CreationRegistryInner {
    domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
    templates: std::collections::BTreeMap<String, std::sync::Arc<dyn ProjectCreationTemplate>>,
}

impl CreationRegistry {
    fn store_error(error: impl std::fmt::Display) -> ProjectStoreError {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidRequest,
            "configure project provider",
            error,
        )
    }

    pub(crate) fn register_domains(
        &self,
        domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
    ) -> Result<(), ProjectStoreError> {
        let mut seen = std::collections::BTreeSet::new();
        for domain in &domains {
            if !seen.insert(domain.domain()) {
                return Err(Self::store_error("duplicate domain adapter"));
            }
        }
        let mut registry = self.0.lock().map_err(Self::store_error)?;
        registry.domains = domains;
        Ok(())
    }

    pub(crate) fn register_template(
        &self,
        factory: std::sync::Arc<dyn ProjectCreationTemplate>,
    ) -> Result<(), ProjectStoreError> {
        let profile = factory.profile_id();
        if profile.is_empty()
            || profile.len() > 128
            || !profile
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(Self::store_error("invalid trusted template profile ID"));
        }
        let domains = factory.domain_adapters();
        let mut registry = self.0.lock().map_err(Self::store_error)?;
        if registry.templates.contains_key(profile) {
            return Err(Self::store_error("template profile already registered"));
        }
        for domain in domains {
            if let Some(existing) = registry
                .domains
                .iter()
                .find(|d| d.domain() == domain.domain())
            {
                if existing.persistence_descriptor() != domain.persistence_descriptor() {
                    return Err(Self::store_error("template/provider domain profile mismatch"));
                }
            } else {
                registry.domains.push(domain);
            }
        }
        registry.templates.insert(profile.into(), factory);
        Ok(())
    }

    pub(crate) fn domains(
        &self,
    ) -> Result<Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>, ProjectStoreError> {
        Ok(self.0.lock().map_err(Self::store_error)?.domains.clone())
    }
}
