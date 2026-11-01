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

    /// Trusted Host codec registration for closed-project format migration.
    /// This capability is never supplied through a serialized author request.
    fn configure_migration_domain_registry(
        &self,
        _registry: crate::ProjectMigrationDomainRegistry,
    ) -> Result<(), ProjectStoreError> {
        Err(ProjectStoreError::Unsupported {
            operation: "configure migration domain registry",
        })
    }

    fn inspect_project_format_migration(
        &self,
        _locator: ProjectLocator,
    ) -> ProjectStoreFuture<'_, Option<crate::ProjectCommandId>> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "inspect project format migration",
            })
        })
    }

    fn plan_project_format_migration(
        &self,
        _locator: ProjectLocator,
        _command_id: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationPlan> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "plan project format migration",
            })
        })
    }
    fn query_project_format_migration(
        &self,
        _locator: ProjectLocator,
        _command_id: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationState> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "query project format migration",
            })
        })
    }
    fn migrate_project_format(
        &self,
        _request: crate::ProjectFormatMigrationRequest,
    ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationProof> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "migrate project format",
            })
        })
    }
    fn recover_project_format(
        &self,
        _request: crate::ProjectFormatMigrationRecoveryRequest,
    ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationProof> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "recover project format migration",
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
mod desktop {
    use std::sync::{Arc, OnceLock};

    use cell_id::{CellId, IdGenerator, IdGeneratorExt, SystemIdGenerator};
    use cell_storage::{
        DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
    };
    use db::{
        ProjectLayoutError, ProjectManifest, ProjectWorkspace, ResourceError, ResourceRepository,
    };

    use super::*;
    use crate::{DesktopProjectOpenError, DesktopProjectSessionRegistry, ProjectLeaseError};

    const CREATION_LOCATION_BYTES: u64 = 16 * 1024;
    const CREATION_LOCATION_PATH: &str = ".cell/creation-location.json";

    // Provider coordinates only. This is neither author state nor a substitute
    // for Lifecycle authority, the writer lease or original-plan validation.
    #[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct NativeCreationLocation {
        format: String,
        version: u32,
        project: ProjectId,
        target: PathBuf,
        retained_origin: PathBuf,
    }

    fn canonical_creation_target(root: &std::path::Path) -> Result<PathBuf, ProjectStoreError> {
        if root.as_os_str().as_encoded_bytes().len() as u64 > CREATION_LOCATION_BYTES {
            return Err(ProjectStoreError::InvalidLocator(
                ProjectLocator::DesktopPath(root.to_owned()),
            ));
        }
        db::ProjectLayout::new(root.to_owned())
            .map_err(|error| desktop_layout_error("creation target", error))?;
        let parent = root
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        let parent = std::fs::canonicalize(parent).map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidLocator,
                "creation target parent",
                error,
            )
        })?;
        let name = root.file_name().ok_or_else(|| {
            ProjectStoreError::InvalidLocator(ProjectLocator::DesktopPath(root.to_owned()))
        })?;
        Ok(parent.join(name))
    }

    fn read_creation_location(
        root: &std::path::Path,
    ) -> Result<NativeCreationLocation, ProjectStoreError> {
        use std::io::Read;
        let path = root.join(CREATION_LOCATION_PATH);
        let invalid = |error: String| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "original creation location",
                error,
            )
        };
        let unavailable = |error: std::io::Error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                invalid("original creation location record is missing; it is never guessed".into())
            } else {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "read original creation location",
                    error,
                )
            }
        };
        let metadata = std::fs::symlink_metadata(&path).map_err(&unavailable)?;
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.len() > CREATION_LOCATION_BYTES
        {
            return Err(invalid("creation location type/size".into()));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        std::fs::File::open(&path)
            .map_err(&unavailable)?
            .take(CREATION_LOCATION_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(&unavailable)?;
        if bytes.len() as u64 > CREATION_LOCATION_BYTES {
            return Err(invalid("creation location exceeds budget".into()));
        }
        let record: NativeCreationLocation =
            serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))?;
        if record.format != "cell-native-creation-location"
            || record.version != 1
            || serde_json::to_vec(&record).map_err(|error| invalid(error.to_string()))? != bytes
            || !record.target.is_absolute()
            || !record.retained_origin.is_absolute()
            || canonical_creation_target(&record.target)? != record.target
            || record.retained_origin.parent() != record.target.parent()
            || !record
                .retained_origin
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".cell-project-") && name.len() > 14)
        {
            return Err(invalid("creation location format/coordinates".into()));
        }
        Ok(record)
    }

    fn retain_creation_error(
        context: crate::ProjectCreationRecoveryContext,
        error: ProjectStoreError,
    ) -> ProjectStoreError {
        let known_rejection = matches!(
            error.code(),
            ProjectStoreErrorCode::InvalidRequest
                | ProjectStoreErrorCode::InvalidLocator
                | ProjectStoreErrorCode::PermissionDenied
                | ProjectStoreErrorCode::AuthenticationRequired
                | ProjectStoreErrorCode::Unsupported
        );
        let retained = ProjectStoreError::CreationRecovery {
            context,
            error: Box::new(error),
        };
        if known_rejection {
            retained
        } else {
            ProjectStoreError::OutcomeUnknown(Box::new(retained))
        }
    }

    pub struct DesktopProjectStoreProvider {
        registry: DesktopProjectSessionRegistry,
        user_state_root: Option<PathBuf>,
        user_state_storage: OnceLock<Arc<DesktopFsStorage>>,
        read_admission: Option<crate::ProjectReadAdmissionHandle>,
        migration_domains: std::sync::RwLock<crate::ProjectMigrationDomainRegistry>,
        creation: crate::reference_format::CreationRegistry,
    }

    impl DesktopProjectStoreProvider {
        /// Shared platform user-state location, including CELL_USER_DATA_PATH override.
        pub fn default_user_state_root() -> Option<PathBuf> {
            platform_data_root()
        }

        pub fn new() -> Self {
            Self::new_inner(None)
        }
        fn new_inner(read_admission: Option<crate::ProjectReadAdmissionHandle>) -> Self {
            Self {
                registry: DesktopProjectSessionRegistry::new(),
                user_state_root: platform_data_root(),
                user_state_storage: OnceLock::new(),
                read_admission,
                migration_domains: Default::default(),
                creation: Default::default(),
            }
        }
        /// Known inline provider/registry plus conservative caller Arc controls.
        /// Platform path discovery/allocator/runtime heaps remain outside this witness.
        pub fn read_admission_control_layout_bytes() -> Result<u64, crate::ProjectReadAdmissionError>
        {
            (std::mem::size_of::<Self>() as u64)
                .checked_add(4 * std::mem::size_of::<usize>() as u64)
                .ok_or(crate::ProjectReadAdmissionError::Overflow)
        }
        pub fn new_with_read_admission(
            admission: crate::ProjectReadAdmissionHandle,
        ) -> Result<Self, ProjectStoreError> {
            admission.reserve_known_layout(
                crate::ProjectReadAdmissionPhase::ProviderControl,
                Self::read_admission_control_layout_bytes()?,
            )?;
            Ok(Self::new_inner(Some(admission)))
        }

        pub fn with_user_state_root(root: impl Into<PathBuf>) -> Self {
            Self {
                registry: DesktopProjectSessionRegistry::new(),
                user_state_root: Some(root.into()),
                user_state_storage: OnceLock::new(),
                read_admission: None,
                migration_domains: Default::default(),
                creation: Default::default(),
            }
        }

        fn user_state_storage(&self) -> Result<Arc<DesktopFsStorage>, ProjectStoreError> {
            if let Some(storage) = self.user_state_storage.get() {
                return Ok(Arc::clone(storage));
            }

            let storage = Arc::new(build_user_state_storage(self.user_state_root.as_deref())?);
            match self.user_state_storage.set(Arc::clone(&storage)) {
                Ok(()) => Ok(storage),
                Err(_) => Ok(Arc::clone(self.user_state_storage.get().expect(
                    "a failed OnceLock set means another caller initialized storage",
                ))),
            }
        }

        async fn recover_creation_transaction(
            &self,
            mut context: crate::ProjectCreationRecoveryContext,
        ) -> Result<ProjectSessionHandle, ProjectStoreError> {
            let result = async {
                crate::ProjectCreationRecoveryRequest::new(context.clone())
                    .validate().map_err(creation_command_store_error)?;
                let invalid = |message: &str| ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidRequest, "recover original project creation", message);
                let ProjectLocator::DesktopPath(target_hint) = &context.target.locator else {
                    return Err(ProjectStoreError::InvalidLocator(context.target.locator.clone()));
                };
                if context.browser_database.is_some()
                    || context.target.project_id != context.publication.project()
                {
                    return Err(invalid("creation platform/project binding"));
                }
                let target = canonical_creation_target(target_hint)?;
                let retained = match &context.retained_locator {
                    Some(ProjectLocator::DesktopPath(path)) => {
                        if path.as_os_str().as_encoded_bytes().len() as u64 > CREATION_LOCATION_BYTES {
                            return Err(invalid("retained creation locator exceeds original record bound"));
                        }
                        let parent = path.parent().filter(|path| !path.as_os_str().is_empty())
                            .unwrap_or_else(|| std::path::Path::new("."));
                        let parent = std::fs::canonicalize(parent)
                            .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::InvalidLocator, "retained creation parent", error))?;
                        let name = path.file_name().ok_or_else(|| invalid("retained creation filename"))?;
                        Some(parent.join(name))
                    }
                    Some(other) => return Err(ProjectStoreError::InvalidLocator(other.clone())),
                    None => None,
                };
                let target_present = std::fs::symlink_metadata(&target).is_ok();
                let staging = retained.as_ref().filter(|path| **path != target);
                let staging_present = staging.is_some_and(|path| std::fs::symlink_metadata(path).is_ok());
                if target_present && staging_present {
                    return Err(ProjectStoreError::provider_with_code(ProjectStoreErrorCode::Conflict,
                        "recover original project creation", "both retained and target workspaces exist; neither is overwritten or removed"));
                }
                let at_staging = !target_present && staging_present;
                let actual_root = if at_staging {
                    staging.cloned().ok_or_else(|| invalid("missing retained creation"))?
                } else if target_present {
                    target.clone()
                } else {
                    return Err(ProjectStoreError::provider_with_code(ProjectStoreErrorCode::NotFound,
                        "recover original project creation", "original retained and target workspaces are absent"));
                };
                if self.registry.current(&target).is_some()
                    || self.registry.current(&actual_root).is_some()
                {
                    return Err(ProjectStoreError::provider_with_code(ProjectStoreErrorCode::LeaseBusy,
                        "recover original project creation", "an active Session owns this creation; recovery never replaces it"));
                }
                let project = context.publication.project();
                let workspace = if at_staging {
                    ProjectWorkspace::open_retained_creation(actual_root.clone(), &target, project)
                } else {
                    ProjectWorkspace::open_creation_target(actual_root.clone(), project)
                }.map_err(|error| desktop_layout_error("validate original creation workspace", error))?;
                let location = read_creation_location(&actual_root)?;
                if location.project != project || location.target != target
                    || at_staging && location.retained_origin != actual_root
                    || retained.as_ref().is_some_and(|path| *path != location.retained_origin && *path != location.target)
                {
                    return Err(invalid("creation request does not match durable original location"));
                }
                let lease = Arc::new(std::sync::Mutex::new(
                    crate::ProjectWriteLease::acquire(workspace.layout(), project)
                        .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::LeaseBusy, "acquire creation recovery writer", error))?
                ));
                let guard = crate::ProjectReferenceWriterGuard::native(lease.clone());
                if read_creation_location(&actual_root)? != location {
                    return Err(invalid("creation location changed while acquiring writer"));
                }
                let storage = DesktopFsStorage::builder()
                    .mount(StorageScheme::Project, &actual_root).build()
                    .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, "mount original creation", error))?;
                #[cfg(test)]
                let storage = creation_test_storage::wrap(storage, &target, &actual_root);
                if !at_staging {
                    let head = VirtualPath::new(StorageScheme::Project, crate::publication::PROJECT_HEAD_PATH)
                        .map_err(|error| invalid(&error.to_string()))?;
                    storage.metadata(&head).map_err(|error| {
                        if matches!(&error, StorageError::NotFound(_)) {
                            invalid("published creation target has no HEAD; initial Source is staging-only")
                        } else {
                            ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, "read published creation HEAD", error)
                        }
                    })?;
                }
                let proof = crate::creation_recovery::recover_publication(
                    &storage, &context.publication, &guard, &self.creation.domains()?, db::HistoryLimits::default(), at_staging, &context.target.name
                ).await.map_err(creation_command_store_error)?;
                // Locator metadata never supplies the project name authority.
                // The actual validated publication supplies the returned record.
                context.target.name = proof.name().to_owned();
                context.publication = proof.publication().clone();
                context.index_registered = false;
                context.target.locator = ProjectLocator::DesktopPath(target.clone());
                if at_staging {
                    let published = lease.lock().map_err(|_| invalid("creation lease poisoned"))?
                        .publish_creation_workspace(workspace, &target);
                    if let Err(error) = &published {
                        if let ProjectLayoutError::PublicationUncertain { phase, rename_confirmed, retained, .. } = error {
                            context.stage = match phase {
                                db::project_layout::WorkspacePublicationPhase::StagingSync => crate::ProjectCreationRecoveryStage::WorkspaceStagingSync,
                                db::project_layout::WorkspacePublicationPhase::Rename => crate::ProjectCreationRecoveryStage::WorkspaceRename,
                                db::project_layout::WorkspacePublicationPhase::ParentSync => crate::ProjectCreationRecoveryStage::WorkspaceParentSync,
                            };
                            context.rename_confirmed = *rename_confirmed;
                            context.retained_locator = Some(ProjectLocator::DesktopPath(retained.clone()));
                        }
                    }
                    published.map_err(|error| desktop_layout_error("publish retained original creation", error))?;
                } else {
                    workspace.sync_creation_parent()
                        .map_err(|error| desktop_layout_error("ack original creation parent sync", error))?;
                }
                context.rename_confirmed = true;
                context.retained_locator = Some(ProjectLocator::DesktopPath(target));
                context.stage = crate::ProjectCreationRecoveryStage::Open;
                // Consume the exact validated graph and remaining budget;
                // ordinary open could instead finish a different Intent.
                let opened = async {
                    let ProjectLocator::DesktopPath(target) = &context.target.locator else {
                        return Err(invalid("confirmed desktop target missing"));
                    };
                    let storage = DesktopFsStorage::builder().mount(StorageScheme::Project, target).build()
                        .map_err(|error| ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, "mount confirmed creation", error))?;
                    let authority = crate::ProjectResourceSession::open_confirmed_creation(storage, proof, SystemIdGenerator).await
                        .map_err(|error| desktop_open_error("open exact confirmed creation", error.into()))?;
                    let session = crate::DesktopProjectSession::adopt_confirmed_creation(target, authority, lease.clone())
                        .map_err(|error| desktop_open_error("adopt confirmed creation", error))?;
                    let session = self.registry.adopt_confirmed_creation(session)
                        .map_err(|error| desktop_open_error("register confirmed creation", error))?;
                    let session: ProjectSessionHandle = session;
                    Ok(session)
                }.await;
                opened
                    .map_err(|error| ProjectStoreError::PublishedNeedsOpen {
                        record: context.target.clone(),
                        error: Box::new(ProjectStoreError::CreationRecovery { context: context.clone(), error: Box::new(error) }),
                    })
            }.await;
            match result {
                Err(error @ ProjectStoreError::PublishedNeedsOpen { .. }) => Err(error),
                Err(error) => Err(retain_creation_error(context, error)),
                Ok(session) => Ok(session),
            }
        }

        async fn create_project_transaction(
            &self,
            request: ProjectCreateRequest,
            fail_at: Option<DesktopProjectCreatePhase>,
        ) -> Result<ProjectSessionHandle, ProjectStoreError> {
            self.create_project_transaction_profile(request, fail_at, None)
                .await
        }
        async fn create_project_transaction_profile(
            &self,
            request: ProjectCreateRequest,
            fail_at: Option<DesktopProjectCreatePhase>,
            profile: Option<String>,
        ) -> Result<ProjectSessionHandle, ProjectStoreError> {
            let Some(ProjectLocator::DesktopPath(root)) = request.locator else {
                return Err(ProjectStoreError::Unsupported {
                    operation: "create without a desktop path",
                });
            };
            let name = request.name.trim();
            if name.is_empty() {
                return Err(ProjectStoreError::Provider {
                    code: ProjectStoreErrorCode::InvalidRequest,
                    operation: "create project",
                    message: "project name cannot be empty".into(),
                });
            }
            let template = self.creation.resolve(profile.as_deref())?;
            let domains = self.creation.domains()?;
            let mut ids = SystemIdGenerator;
            let project = ids.generate();
            let manifest = ProjectManifest::new(project, name);
            let settings = manifest.settings();
            let staging = ProjectWorkspace::stage(&root, manifest)
                .map_err(|error| desktop_layout_error("stage workspace", error))?;
            let root = canonical_creation_target(&root)?;
            inject_create_failure(fail_at, DesktopProjectCreatePhase::AfterWorkspace)?;
            let root_storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, staging.layout().root())
                .build()
                .map_err(|error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "mount new project authority",
                        error,
                    )
                })?;
            #[cfg(test)]
            let root_storage =
                creation_test_storage::wrap(root_storage, &root, staging.layout().root());
            let location = NativeCreationLocation {
                format: "cell-native-creation-location".into(),
                version: 1,
                project,
                target: root.clone(),
                retained_origin: std::fs::canonicalize(staging.layout().root()).map_err(
                    |error| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::StorageUnavailable,
                            "creation staging location",
                            error,
                        )
                    },
                )?,
            };
            let bytes = serde_json::to_vec(&location).map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidRequest,
                    "encode creation location",
                    error,
                )
            })?;
            if bytes.len() as u64 > CREATION_LOCATION_BYTES {
                return Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidRequest,
                    "creation location",
                    "location exceeds 16 KiB",
                ));
            }
            root_storage
                .write_atomic(
                    &VirtualPath::new(StorageScheme::Project, CREATION_LOCATION_PATH).map_err(
                        |error| {
                            ProjectStoreError::provider_with_code(
                                ProjectStoreErrorCode::InvalidRequest,
                                "creation location path",
                                error,
                            )
                        },
                    )?,
                    &bytes,
                    &OperationContext::default().with_budget(CREATION_LOCATION_BYTES),
                )
                .map_err(|error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "persist creation location",
                        error,
                    )
                })?;
            #[cfg(unix)]
            std::fs::File::open(staging.layout().resource_storage_root())
                .and_then(|file| file.sync_all())
                .map_err(|error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "sync creation location directory",
                        error,
                    )
                })?;
            let principal = crate::host::local_principal(project, "desktop");
            let mut catalog = db::ResourceCatalog::new(project, name);
            catalog.project_metadata = Some(settings.metadata());
            crate::host::bootstrap_local_permissions(&mut catalog, &principal, "desktop").map_err(
                |error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::PermissionDenied,
                        "bootstrap local owner",
                        error,
                    )
                },
            )?;
            let mut initial_state = crate::ProjectResourceState::new(catalog, Default::default())
                .map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidRequest,
                    "initial project state",
                    error,
                )
            })?;
            let mut creation_budget = crate::reference_format::Budget::cold();
            crate::reference_format::populate_template(
                &mut initial_state,
                template.as_ref(),
                &domains,
                &principal,
                &mut ids,
                &mut creation_budget,
            )
            .map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidRequest,
                    "trusted creation template",
                    error,
                )
            })?;
            inject_create_failure(fail_at, DesktopProjectCreatePhase::AfterCatalog)?;
            let staging_owner = Arc::new(std::sync::Mutex::new(staging));
            let guard =
                crate::ProjectReferenceWriterGuard::unpublished_workspace(staging_owner.clone());
            let created = crate::ProjectResourceSession::create_with_domains_budgeted(
                root_storage,
                initial_state,
                settings,
                ids,
                db::HistoryLimits::default(),
                domains,
                principal,
                guard,
                creation_budget,
            )
            .await;
            let publication = match created {
                Ok(session) => {
                    let context = session.creation_publication_context().ok_or_else(|| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Internal,
                            "creation publication context",
                            "confirmed initialization omitted original plan",
                        )
                    })?;
                    drop(session);
                    context
                }
                Err(error) => {
                    if let crate::ProjectResourceSessionError::CreationPublication {
                        recovery,
                        ..
                    } = &error
                    {
                        // Disable TempDir cleanup under the actual owned guard,
                        // even if another strong owner or poisoning prevents unwrap.
                        let _retained = staging_owner
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .preserve_on_drop();
                        let context = crate::ProjectCreationRecoveryContext {
                            publication: recovery.clone(),
                            stage: crate::ProjectCreationRecoveryStage::HeadPublication,
                            rename_confirmed: false,
                            target: ProjectStoreRecord {
                                project_id: project,
                                name: name.to_owned(),
                                locator: ProjectLocator::DesktopPath(root.clone()),
                            },
                            retained_locator: Some(ProjectLocator::DesktopPath(
                                location.retained_origin.clone(),
                            )),
                            browser_database: None,
                            index_registered: false,
                        };
                        return Err(ProjectStoreError::OutcomeUnknown(Box::new(
                            ProjectStoreError::CreationRecovery {
                                context,
                                error: Box::new(ProjectStoreError::provider_with_code(
                                    ProjectStoreErrorCode::StorageUnavailable,
                                    "reconcile original project creation",
                                    error,
                                )),
                            },
                        )));
                    }
                    return Err(ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "initialize new project authority",
                        error,
                    ));
                }
            };
            let staging = Arc::try_unwrap(staging_owner)
                .map_err(|_| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::Internal,
                        "finish creation ownership",
                        "outstanding creation guard",
                    )
                })?
                .into_inner()
                .map_err(|error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::Internal,
                        "finish creation ownership",
                        error,
                    )
                })?;
            inject_create_failure(fail_at, DesktopProjectCreatePhase::BeforePublish)?;

            let workspace = staging.publish().map_err(|error| {
                if let ProjectLayoutError::PublicationUncertain {
                    phase,
                    rename_confirmed,
                    ..
                } = &error
                {
                    let stage = match phase {
                        db::project_layout::WorkspacePublicationPhase::StagingSync => {
                            crate::ProjectCreationRecoveryStage::WorkspaceStagingSync
                        }
                        db::project_layout::WorkspacePublicationPhase::Rename => {
                            crate::ProjectCreationRecoveryStage::WorkspaceRename
                        }
                        db::project_layout::WorkspacePublicationPhase::ParentSync => {
                            crate::ProjectCreationRecoveryStage::WorkspaceParentSync
                        }
                    };
                    ProjectStoreError::OutcomeUnknown(Box::new(
                        ProjectStoreError::CreationRecovery {
                            context: crate::ProjectCreationRecoveryContext {
                                publication: publication.clone(),
                                stage,
                                rename_confirmed: *rename_confirmed,
                                target: ProjectStoreRecord {
                                    project_id: project,
                                    name: name.to_owned(),
                                    locator: ProjectLocator::DesktopPath(root.clone()),
                                },
                                retained_locator: Some(ProjectLocator::DesktopPath(
                                    if *rename_confirmed {
                                        root.clone()
                                    } else {
                                        location.retained_origin.clone()
                                    },
                                )),
                                browser_database: None,
                                index_registered: false,
                            },
                            error: Box::new(desktop_layout_error("publish workspace", error)),
                        },
                    ))
                } else {
                    desktop_layout_error("publish workspace", error)
                }
            })?;
            debug_assert_eq!(workspace.manifest().project_id, project);
            let record = ProjectStoreRecord {
                project_id: project,
                name: name.to_owned(),
                locator: ProjectLocator::DesktopPath(root),
            };
            let opened = async {
                inject_create_failure(fail_at, DesktopProjectCreatePhase::AfterPublish)?;
                self.open_project(record.locator.clone(), ProjectAccessMode::Writable)
                    .await
            }
            .await;
            opened.map_err(|error| ProjectStoreError::PublishedNeedsOpen {
                record: record.clone(),
                error: Box::new(ProjectStoreError::CreationRecovery {
                    context: crate::ProjectCreationRecoveryContext {
                        publication,
                        stage: crate::ProjectCreationRecoveryStage::Open,
                        rename_confirmed: true,
                        retained_locator: Some(record.locator.clone()),
                        target: record,
                        browser_database: None,
                        index_registered: false,
                    },
                    error: Box::new(error),
                }),
            })
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum DesktopProjectCreatePhase {
        AfterWorkspace,
        AfterCatalog,
        BeforePublish,
        AfterPublish,
    }

    fn inject_create_failure(
        fail_at: Option<DesktopProjectCreatePhase>,
        phase: DesktopProjectCreatePhase,
    ) -> Result<(), ProjectStoreError> {
        if fail_at == Some(phase) {
            Err(ProjectStoreError::Provider {
                code: ProjectStoreErrorCode::Internal,
                operation: "create project",
                message: format!("injected failure at {phase:?}"),
            })
        } else {
            Ok(())
        }
    }

    impl Default for DesktopProjectStoreProvider {
        fn default() -> Self {
            Self::new()
        }
    }

    impl ProjectStoreProvider for DesktopProjectStoreProvider {
        fn recover_project_creation(
            &self,
            request: crate::ProjectCreationRecoveryRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(self.recover_creation_transaction(request.context))
        }

        fn register_domain_adapters(
            &self,
            domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
        ) -> Result<(), ProjectStoreError> {
            self.creation.register_domains(domains)
        }
        fn register_creation_template(
            &self,
            template: std::sync::Arc<dyn ProjectCreationTemplate>,
        ) -> Result<(), ProjectStoreError> {
            self.creation.register_template(template)
        }

        fn configure_migration_domain_registry(
            &self,
            registry: crate::ProjectMigrationDomainRegistry,
        ) -> Result<(), ProjectStoreError> {
            *self.migration_domains.write().map_err(|_| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Internal,
                    "configure migration domain registry",
                    "migration domain registry lock poisoned",
                )
            })? = registry;
            Ok(())
        }

        fn inspect_project_format_migration(
            &self,
            locator: ProjectLocator,
        ) -> ProjectStoreFuture<'_, Option<crate::ProjectCommandId>> {
            Box::pin(async move {
                let ProjectLocator::DesktopPath(root) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                crate::format_migration::inspect_desktop_format_migration(&root).await
            })
        }

        fn plan_project_format_migration(
            &self,
            locator: ProjectLocator,
            command_id: crate::ProjectCommandId,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationPlan> {
            Box::pin(async move {
                let ProjectLocator::DesktopPath(root) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                let domains = self
                    .migration_domains
                    .read()
                    .map_err(|_| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Internal,
                            "plan project format migration",
                            "migration domain registry lock poisoned",
                        )
                    })?
                    .clone();
                crate::format_migration::plan_desktop_format_migration_with_domains(
                    &root, command_id, &domains,
                )
                .await
            })
        }
        fn query_project_format_migration(
            &self,
            locator: ProjectLocator,
            command_id: crate::ProjectCommandId,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationState> {
            Box::pin(async move {
                let ProjectLocator::DesktopPath(root) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                crate::query_desktop_format_migration(&root, command_id).await
            })
        }
        fn migrate_project_format(
            &self,
            request: crate::ProjectFormatMigrationRequest,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationProof> {
            Box::pin(async move {
                let ProjectLocator::DesktopPath(root) = request.locator else {
                    return Err(ProjectStoreError::InvalidLocator(request.locator));
                };
                let domains = self
                    .migration_domains
                    .read()
                    .map_err(|_| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Internal,
                            "migrate project format",
                            "migration domain registry lock poisoned",
                        )
                    })?
                    .clone();
                crate::format_migration::execute_desktop_format_migration_with_domains(
                    &root,
                    &request.plan,
                    &domains,
                )
                .await
            })
        }
        fn recover_project_format(
            &self,
            request: crate::ProjectFormatMigrationRecoveryRequest,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationProof> {
            Box::pin(async move {
                let ProjectLocator::DesktopPath(root) = request.locator else {
                    return Err(ProjectStoreError::InvalidLocator(request.locator));
                };
                let domains = self
                    .migration_domains
                    .read()
                    .map_err(|_| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Internal,
                            "recover project format migration",
                            "migration domain registry lock poisoned",
                        )
                    })?
                    .clone();
                crate::format_migration::recover_desktop_format_migration_with_domains(
                    &root,
                    request.command_id,
                    request.direction,
                    &domains,
                )
                .await
            })
        }

        fn open_project_readonly_recovery(
            &self,
            locator: ProjectLocator,
            expected_project: ProjectId,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                let ProjectLocator::DesktopPath(root) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                // Normal open retains its one-session-per-project registry contract.
                // This explicit view uses the same validated, permission-bound Project
                // reader, without registering a second writer or downgrading the first.
                let session =
                    crate::DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
                        .await
                        .map_err(|error| {
                            desktop_open_error("open read-only recovery view", error)
                        })?;
                if session.manifest().project_id != expected_project {
                    return Err(ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::InvalidLocator,
                        "open read-only recovery view",
                        "selected project does not match the recovery evidence",
                    ));
                }
                let session: ProjectSessionHandle = Arc::new(session);
                Ok(session)
            })
        }

        fn capabilities(&self) -> ProjectStoreCapabilities {
            ProjectStoreCapabilities {
                create: true,
                open: true,
                list: false,
                delete: false,
                persistent_user_state: self.user_state_root.is_some(),
            }
        }

        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn list_recent_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            Box::pin(async { self.read_recent_projects() })
        }

        fn remember_recent_project(
            &self,
            record: ProjectStoreRecord,
        ) -> ProjectStoreFuture<'_, ()> {
            Box::pin(async move {
                let _guard = self.recent_index_lock()?;
                let mut records = self.read_recent_projects()?;
                let ProjectLocator::DesktopPath(path) = &record.locator else {
                    return Err(ProjectStoreError::InvalidLocator(record.locator));
                };
                if !path.is_absolute() {
                    return Err(ProjectStoreError::InvalidLocator(record.locator));
                }
                records.retain(|old| old.locator != record.locator);
                records.insert(0, record);
                records.truncate(10);
                let bytes = serde_json::to_vec(&RecentProjects {
                    schema_version: 1,
                    projects: records,
                })
                .map_err(recent_error)?;
                if bytes.len() > 65536 {
                    return Err(recent_error("recent project index exceeds 64 KiB"));
                }
                self.user_state_storage()?
                    .write_atomic(&recent_path()?, &bytes, &OperationContext::default())
                    .map_err(recent_error)
            })
        }

        fn create_project_with_profile(
            &self,
            request: ProjectCreateRequest,
            profile: String,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(self.create_project_transaction_profile(request, None, Some(profile)))
        }
        fn create_project(
            &self,
            request: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(self.create_project_transaction(request, None))
        }

        fn open_project(
            &self,
            locator: ProjectLocator,
            access_mode: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                let ProjectLocator::DesktopPath(root) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                let session = self
                    .registry
                    .open_with_domains(root, access_mode, None, self.creation.domains()?)
                    .await
                    .map_err(|error| desktop_open_error("open project", error))?;
                let session: ProjectSessionHandle = session;
                Ok(session)
            })
        }

        fn open_project_with_read_admission(
            &self,
            locator: ProjectLocator,
            access_mode: ProjectAccessMode,
            admission: Option<crate::ProjectReadAdmissionHandle>,
        ) -> Result<ProjectStoreFuture<'_, ProjectSessionHandle>, ProjectStoreError> {
            let Some(admission) = admission else {
                return Ok(self.open_project(locator, access_mode));
            };
            if access_mode != ProjectAccessMode::ReadOnly {
                return Err(ProjectStoreError::Unsupported {
                    operation: "admitted writable project open",
                });
            }
            if !self
                .read_admission
                .as_ref()
                .is_some_and(|own| own.same_handle(&admission))
            {
                return Err(crate::ProjectReadAdmissionError::Unavailable.into());
            }
            // The future is constructed inline, its actual layout is admitted,
            // and only then allocated. On refusal there is no error-future Box.
            let retained = admission.clone();
            let future = async move {
                let ProjectLocator::DesktopPath(root) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                let session = self
                    .registry
                    .open_with_domains(root, access_mode, Some(retained), self.creation.domains()?)
                    .await
                    .map_err(|error| desktop_open_error("open admitted project", error))?;
                let session: ProjectSessionHandle = session;
                Ok(session)
            };
            let upper = (std::mem::size_of_val(&future) as u64)
                .checked_add(
                    std::mem::size_of::<ProjectStoreFuture<'_, ProjectSessionHandle>>() as u64,
                )
                .ok_or(crate::ProjectReadAdmissionError::Overflow)?;
            admission
                .reserve_known_layout(crate::ProjectReadAdmissionPhase::ProviderControl, upper)?;
            Ok(Box::pin(future))
        }

        fn read_user_state(
            &self,
            project: ProjectId,
            key: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            let key = key.to_owned();
            Box::pin(async move {
                let storage = self.user_state_storage()?;
                let path = user_state_path(project, &key)?;
                match storage.read(&path, &OperationContext::default()) {
                    Ok(bytes) => decode_user_state(&bytes).map(Some),
                    Err(StorageError::NotFound(_)) => Ok(None),
                    Err(error) => Err(ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "read user state",
                        error,
                    )),
                }
            })
        }

        fn write_user_state(
            &self,
            project: ProjectId,
            key: &str,
            bytes: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            let key = key.to_owned();
            Box::pin(async move {
                let storage = self.user_state_storage()?;
                let bytes = encode_user_state(bytes)?;
                storage
                    .write_atomic(
                        &user_state_path(project, &key)?,
                        &bytes,
                        &OperationContext::default(),
                    )
                    .map_err(|error| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::StorageUnavailable,
                            "write user state",
                            error,
                        )
                    })
            })
        }
    }

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RecentProjects {
        schema_version: u32,
        projects: Vec<ProjectStoreRecord>,
    }
    fn recent_error(error: impl std::fmt::Display) -> ProjectStoreError {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::StorageUnavailable,
            "recent projects",
            error,
        )
    }
    fn recent_path() -> Result<VirtualPath, ProjectStoreError> {
        VirtualPath::new(StorageScheme::User, "recent-projects.json").map_err(recent_error)
    }
    impl DesktopProjectStoreProvider {
        fn recent_index_lock(&self) -> Result<std::fs::File, ProjectStoreError> {
            let root = self
                .user_state_root
                .as_ref()
                .ok_or(ProjectStoreError::Unsupported {
                    operation: "persistent recent projects",
                })?;
            std::fs::create_dir_all(root).map_err(recent_error)?;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(root.join("recent-projects.lock"))
                .map_err(recent_error)?;
            let started = std::time::Instant::now();
            loop {
                match file.try_lock() {
                    Ok(()) => return Ok(file),
                    Err(std::fs::TryLockError::WouldBlock)
                        if started.elapsed() < std::time::Duration::from_secs(2) =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10))
                    }
                    Err(error) => return Err(recent_error(error)),
                }
            }
        }
        fn read_recent_projects(&self) -> Result<Vec<ProjectStoreRecord>, ProjectStoreError> {
            let storage = self.user_state_storage()?;
            let path = recent_path()?;
            let size = match storage.metadata(&path) {
                Ok(meta) => meta.len,
                Err(StorageError::NotFound(_)) => return Ok(Vec::new()),
                Err(error) => return Err(recent_error(error)),
            };
            if size > 65536 {
                return Err(recent_error("recent project index exceeds 64 KiB"));
            }
            let bytes = storage
                .read_range(
                    &path,
                    cell_storage::ByteRange::new(0, size),
                    &OperationContext::default(),
                )
                .map_err(recent_error)?;
            if bytes.len() > 65536 {
                return Err(recent_error("recent project index exceeds 64 KiB"));
            }
            let index: RecentProjects = serde_json::from_slice(&bytes).map_err(recent_error)?;
            if index.schema_version != 1
                || index.projects.len() > 10
                || index.projects.iter().any(
                    |r| !matches!(&r.locator, ProjectLocator::DesktopPath(p) if p.is_absolute()),
                )
            {
                return Err(recent_error("invalid recent project index"));
            }
            Ok(index.projects)
        }
    }

    struct ProjectCreationIds {
        project: Option<CellId>,
        system: SystemIdGenerator,
    }

    impl ProjectCreationIds {
        fn new(project: CellId) -> Self {
            Self {
                project: Some(project),
                system: SystemIdGenerator,
            }
        }
    }

    impl IdGenerator for ProjectCreationIds {
        fn next_raw(&mut self) -> CellId {
            self.project
                .take()
                .unwrap_or_else(|| self.system.next_raw())
        }
    }

    fn build_user_state_storage(
        root: Option<&std::path::Path>,
    ) -> Result<DesktopFsStorage, ProjectStoreError> {
        let root = root.ok_or(ProjectStoreError::Unsupported {
            operation: "persistent desktop user state",
        })?;
        DesktopFsStorage::builder()
            .mount(StorageScheme::User, root)
            .build()
            .map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "mount user state",
                    error,
                )
            })
    }

    fn desktop_layout_error(
        operation: &'static str,
        error: ProjectLayoutError,
    ) -> ProjectStoreError {
        ProjectStoreError::provider_with_code(layout_error_code(&error), operation, error)
    }

    fn layout_error_code(error: &ProjectLayoutError) -> ProjectStoreErrorCode {
        match error {
            ProjectLayoutError::InvalidWorkspacePath(_)
            | ProjectLayoutError::InvalidManifest(_)
            | ProjectLayoutError::Json(_) => ProjectStoreErrorCode::InvalidRequest,
            ProjectLayoutError::AlreadyExists(_) => ProjectStoreErrorCode::AlreadyExists,
            ProjectLayoutError::MissingRequiredPath(_) => ProjectStoreErrorCode::NotFound,
            ProjectLayoutError::UnsupportedFormat(_)
            | ProjectLayoutError::UnsupportedVersion { .. } => ProjectStoreErrorCode::Unsupported,
            ProjectLayoutError::Io(_)
            | ProjectLayoutError::ExpectedDirectory(_)
            | ProjectLayoutError::PublicationUncertain { .. } => {
                ProjectStoreErrorCode::StorageUnavailable
            }
        }
    }

    fn resource_store_error(operation: &'static str, error: ResourceError) -> ProjectStoreError {
        let code = match &error {
            ResourceError::Storage(_) => ProjectStoreErrorCode::StorageUnavailable,
            ResourceError::AssetNotFound(_)
            | ResourceError::RevisionNotFound(_)
            | ResourceError::BlobRoleNotFound { .. } => ProjectStoreErrorCode::NotFound,
            ResourceError::DuplicateAssetPath(_) | ResourceError::DuplicateAssetId(_) => {
                ProjectStoreErrorCode::AlreadyExists
            }
            ResourceError::UnsupportedSchema { .. } => ProjectStoreErrorCode::Unsupported,
            ResourceError::Json(_)
            | ResourceError::InvalidAssetPath(_)
            | ResourceError::RevisionAssetMismatch { .. }
            | ResourceError::InconsistentCatalog(_) => ProjectStoreErrorCode::Internal,
        };
        ProjectStoreError::provider_with_code(code, operation, error)
    }

    fn desktop_open_error(
        operation: &'static str,
        error: DesktopProjectOpenError,
    ) -> ProjectStoreError {
        let code = match &error {
            DesktopProjectOpenError::Layout(error) => layout_error_code(error),
            DesktopProjectOpenError::Lease(ProjectLeaseError::Busy(_)) => {
                ProjectStoreErrorCode::LeaseBusy
            }
            DesktopProjectOpenError::Permission(_) => ProjectStoreErrorCode::PermissionDenied,
            DesktopProjectOpenError::ReadAdmission(
                crate::ProjectReadAdmissionError::BudgetExceeded
                | crate::ProjectReadAdmissionError::Overflow,
            ) => ProjectStoreErrorCode::BudgetExceeded,
            DesktopProjectOpenError::ReadAdmission(
                crate::ProjectReadAdmissionError::Unavailable,
            ) => ProjectStoreErrorCode::Unsupported,
            DesktopProjectOpenError::ResourceSession(
                crate::ProjectResourceSessionError::Commit(
                    crate::ProjectCommitError::ReadAdmission(
                        crate::ProjectReadAdmissionError::BudgetExceeded
                        | crate::ProjectReadAdmissionError::Overflow,
                    ),
                ),
            ) => ProjectStoreErrorCode::BudgetExceeded,
            DesktopProjectOpenError::ResourceSession(
                crate::ProjectResourceSessionError::Commit(
                    crate::ProjectCommitError::ReadAdmission(
                        crate::ProjectReadAdmissionError::Unavailable,
                    ),
                ),
            ) => ProjectStoreErrorCode::Unsupported,
            DesktopProjectOpenError::ExistingSessionReadOnly
            | DesktopProjectOpenError::ProjectIdentityMismatch { .. } => {
                ProjectStoreErrorCode::Conflict
            }
            DesktopProjectOpenError::Storage(_)
            | DesktopProjectOpenError::Resource(_)
            | DesktopProjectOpenError::ResourceSession(_)
            | DesktopProjectOpenError::ResourceOperation(_)
            | DesktopProjectOpenError::External(_)
            | DesktopProjectOpenError::Canonicalize(_)
            | DesktopProjectOpenError::Lease(_) => ProjectStoreErrorCode::StorageUnavailable,
        };
        ProjectStoreError::provider_with_code(code, operation, error)
    }

    fn user_state_path(project: ProjectId, key: &str) -> Result<VirtualPath, ProjectStoreError> {
        VirtualPath::new(
            StorageScheme::User,
            format!("cell-baseline-1/projects/{}/{key}.json", project.as_raw()),
        )
        .map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "resolve user state path",
                error,
            )
        })
    }

    fn platform_data_root() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("CELL_USER_DATA_PATH") {
            return Some(path.into());
        }
        if cfg!(target_os = "macos") {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|path| path.join("Library/Application Support/Cell"))
        } else if cfg!(target_os = "windows") {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .map(|path| path.join("Cell"))
        } else {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .map(|path| path.join(".local/share"))
                })
                .map(|path| path.join("Cell"))
        }
    }

    #[cfg(test)]
    mod creation_test_storage {
        include!("creation_recovery_test_storage.rs");
    }

    #[cfg(test)]
    mod creation_recovery_native_tests {
        include!("creation_recovery_native_tests.rs");
    }

    #[cfg(test)]
    mod tests {
        use std::{
            fs,
            sync::{Arc, Barrier},
        };

        use super::*;

        #[derive(Default)]
        struct ReadProbe {
            reject: std::sync::Mutex<Option<crate::ProjectReadAdmissionPhase>>,
            phases: std::sync::Mutex<Vec<crate::ProjectReadAdmissionPhase>>,
            provider: std::sync::Mutex<std::sync::Weak<DesktopProjectStoreProvider>>,
            bytes: std::sync::atomic::AtomicU64,
        }
        impl crate::ProjectReadAdmission for ReadProbe {
            fn reserve_known_layout(
                &self,
                phase: crate::ProjectReadAdmissionPhase,
                bytes: u64,
            ) -> Result<(), crate::ProjectReadAdmissionError> {
                if let Some(provider) = self.provider.lock().unwrap().upgrade() {
                    assert!(
                        provider.registry.admission_lock_is_free(),
                        "quota callback underregistrylock"
                    );
                }
                self.phases.lock().unwrap().push(phase);
                if self.reject.lock().unwrap().as_ref() == Some(&phase) {
                    return Err(crate::ProjectReadAdmissionError::BudgetExceeded);
                }
                self.bytes
                    .fetch_add(bytes, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
        }
        fn create_read_fixture() -> (tempfile::TempDir, PathBuf) {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("Admitted.cell");
            let creator =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            drop(
                pollster::block_on(creator.create_project(ProjectCreateRequest {
                    name: "Admitted".into(),
                    locator: Some(ProjectLocator::DesktopPath(root.clone())),
                }))
                .unwrap(),
            );
            (temp, root)
        }
        fn read_handle(probe: Arc<ReadProbe>) -> crate::ProjectReadAdmissionHandle {
            crate::ProjectReadAdmissionHandle::new(probe)
        }
        #[test]
        fn admitted_open_known_callbacks_are_outside_locks_and_none_authority_matches() {
            let (_temp, root) = create_read_fixture();
            let before_manifest = fs::read(root.join("project.json")).unwrap();
            let before_head = fs::read(root.join(".cell/HEAD.json")).unwrap();
            let probe = Arc::new(ReadProbe::default());
            let handle = read_handle(probe.clone());
            let provider = Arc::new(
                DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap(),
            );
            *probe.provider.lock().unwrap() = Arc::downgrade(&provider);
            let first = pollster::block_on(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::ReadOnly,
                        Some(handle.clone()),
                    )
                    .unwrap(),
            )
            .unwrap();
            let second = pollster::block_on(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::ReadOnly,
                        Some(handle),
                    )
                    .unwrap(),
            )
            .unwrap();
            assert!(Arc::ptr_eq(&first, &second));
            let plain = DesktopProjectStoreProvider::new();
            let none = pollster::block_on(
                plain
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::ReadOnly,
                        None,
                    )
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(first.manifest(), none.manifest());
            assert_eq!(
                first.current_explorer_snapshot().unwrap().generation,
                none.current_explorer_snapshot().unwrap().generation
            );
            assert_eq!(
                fs::read(root.join("project.json")).unwrap(),
                before_manifest
            );
            assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), before_head);
            let phases = probe.phases.lock().unwrap();
            assert!(phases.contains(&crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes));
            assert!(phases.contains(&crate::ProjectReadAdmissionPhase::HeadBytes));
            drop(phases);
            let witness = Arc::downgrade(&probe);
            drop(probe);
            drop(provider);
            drop(first);
            assert!(
                witness.upgrade().is_some(),
                "actual reused Session still pins original port"
            );
            drop(second);
            assert!(
                witness.upgrade().is_none(),
                "port retires only after last admitted Session owner"
            );
        }
        #[test]
        fn admitted_global_refusal_before_future_or_raw_read_preserves_registry_and_files() {
            let (_temp, root) = create_read_fixture();
            let manifest = fs::read(root.join("project.json")).unwrap();
            let head = fs::read(root.join(".cell/HEAD.json")).unwrap();
            let probe = Arc::new(ReadProbe::default());
            let handle = read_handle(probe.clone());
            let provider =
                DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
            *probe.reject.lock().unwrap() = Some(crate::ProjectReadAdmissionPhase::ProviderControl);
            let error = provider
                .open_project_with_read_admission(
                    ProjectLocator::DesktopPath(root.clone()),
                    ProjectAccessMode::ReadOnly,
                    Some(handle.clone()),
                )
                .err()
                .unwrap();
            assert_eq!(error.code(), ProjectStoreErrorCode::BudgetExceeded);
            assert_eq!(provider.registry.live_session_count(), 0);
            *probe.reject.lock().unwrap() =
                Some(crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes);
            let error = pollster::block_on(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::ReadOnly,
                        Some(handle),
                    )
                    .unwrap(),
            )
            .err()
            .unwrap();
            assert_eq!(error.code(), ProjectStoreErrorCode::BudgetExceeded);
            assert_eq!(provider.registry.live_session_count(), 0);
            assert_eq!(fs::read(root.join("project.json")).unwrap(), manifest);
            assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
        }
        #[test]
        fn admitted_head_quota_is_not_a_publication_recovery_failure() {
            let (_temp, root) = create_read_fixture();
            let before = fs::read(root.join(".cell/HEAD.json")).unwrap();
            let probe = Arc::new(ReadProbe::default());
            let handle = read_handle(probe.clone());
            let provider =
                DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
            *probe.reject.lock().unwrap() = Some(crate::ProjectReadAdmissionPhase::HeadBytes);
            let failure = pollster::block_on(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::ReadOnly,
                        Some(handle),
                    )
                    .unwrap(),
            )
            .err()
            .unwrap();
            assert_eq!(failure.code(), ProjectStoreErrorCode::BudgetExceeded);
            assert_eq!(provider.registry.live_session_count(), 0);
            assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), before);
            assert!(!failure.to_string().contains("requires recovery"));
        }

        #[test]
        fn admitted_registry_does_not_retag_old_or_foreign_handle_sessions() {
            let (_temp, root) = create_read_fixture();
            let probe = Arc::new(ReadProbe::default());
            let handle = read_handle(probe);
            let provider =
                DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
            let old = pollster::block_on(provider.open_project(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::ReadOnly,
            ))
            .unwrap();
            let refused = pollster::block_on(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::ReadOnly,
                        Some(handle.clone()),
                    )
                    .unwrap(),
            )
            .err()
            .unwrap();
            assert_eq!(refused.code(), ProjectStoreErrorCode::Unsupported);
            assert_eq!(provider.registry.live_session_count(), 1);
            drop(old);
            let first = pollster::block_on(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::ReadOnly,
                        Some(handle),
                    )
                    .unwrap(),
            )
            .unwrap();
            let foreign = read_handle(Arc::new(ReadProbe::default()));
            assert_eq!(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root),
                        ProjectAccessMode::ReadOnly,
                        Some(foreign)
                    )
                    .err()
                    .unwrap()
                    .code(),
                ProjectStoreErrorCode::Unsupported
            );
            assert_eq!(provider.registry.live_session_count(), 1);
            drop(first);
        }
        #[test]
        fn admitted_writable_request_is_rejected_before_any_callback_or_write() {
            let (_temp, root) = create_read_fixture();
            let probe = Arc::new(ReadProbe::default());
            let handle = read_handle(probe.clone());
            let provider =
                DesktopProjectStoreProvider::new_with_read_admission(handle.clone()).unwrap();
            let before = probe.phases.lock().unwrap().len();
            let head = fs::read(root.join(".cell/HEAD.json")).unwrap();
            assert_eq!(
                provider
                    .open_project_with_read_admission(
                        ProjectLocator::DesktopPath(root.clone()),
                        ProjectAccessMode::Writable,
                        Some(handle)
                    )
                    .err()
                    .unwrap()
                    .code(),
                ProjectStoreErrorCode::Unsupported
            );
            assert_eq!(probe.phases.lock().unwrap().len(), before);
            assert_eq!(fs::read(root.join(".cell/HEAD.json")).unwrap(), head);
            assert_eq!(provider.registry.live_session_count(), 0);
        }

        #[test]
        fn provider_reuses_one_user_state_storage_across_concurrent_callers() {
            const CALLERS: usize = 8;
            let temporary = tempfile::tempdir().unwrap();
            let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
                temporary.path().join("user-state"),
            ));
            let barrier = Arc::new(Barrier::new(CALLERS));
            let callers = (0..CALLERS)
                .map(|_| {
                    let provider = Arc::clone(&provider);
                    let barrier = Arc::clone(&barrier);
                    std::thread::spawn(move || {
                        barrier.wait();
                        provider.user_state_storage().unwrap()
                    })
                })
                .collect::<Vec<_>>();

            let storages = callers
                .into_iter()
                .map(|caller| caller.join().unwrap())
                .collect::<Vec<_>>();
            assert!(
                storages
                    .iter()
                    .all(|storage| Arc::ptr_eq(storage, &storages[0]))
            );
        }

        fn create_request(root: &std::path::Path) -> ProjectCreateRequest {
            ProjectCreateRequest {
                name: "Atomic".into(),
                locator: Some(ProjectLocator::DesktopPath(root.to_owned())),
            }
        }

        #[test]
        fn failed_project_initialization_leaves_no_final_workspace_or_staging() {
            for phase in [
                DesktopProjectCreatePhase::AfterWorkspace,
                DesktopProjectCreatePhase::AfterCatalog,
                DesktopProjectCreatePhase::BeforePublish,
            ] {
                let temporary = tempfile::tempdir().unwrap();
                let root = temporary.path().join("Atomic.cell");
                let provider = DesktopProjectStoreProvider::with_user_state_root(
                    temporary.path().join("user-state"),
                );
                assert!(
                    pollster::block_on(
                        provider.create_project_transaction(create_request(&root), Some(phase),)
                    )
                    .is_err()
                );
                assert!(!root.exists(), "final path leaked after {phase:?}");
                assert!(
                    fs::read_dir(temporary.path()).unwrap().all(|entry| {
                        !entry
                            .unwrap()
                            .file_name()
                            .to_string_lossy()
                            .starts_with(".cell-project-")
                    }),
                    "staging directory leaked after {phase:?}"
                );
            }
        }

        #[test]
        fn post_publish_open_failure_still_leaves_a_valid_project() {
            fn walk(
                root: &std::path::Path,
                dir: &std::path::Path,
                files: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>,
            ) {
                for entry in fs::read_dir(dir).unwrap() {
                    let entry = entry.unwrap();
                    if entry.file_type().unwrap().is_dir() {
                        walk(root, &entry.path(), files);
                    } else {
                        files.insert(
                            entry.path().strip_prefix(root).unwrap().to_owned(),
                            fs::read(entry.path()).unwrap(),
                        );
                    }
                }
            }
            let artifacts = PathBuf::from(
                "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/store-post-publish-open",
            );
            fs::create_dir_all(&artifacts).unwrap();
            let persistent = tempfile::tempdir_in(&artifacts).unwrap().keep();
            let root = persistent.join("Atomic.cell");
            println!(
                "post-publish ordinary-open persistent root={}",
                persistent.display()
            );
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(persistent.join("user-state"));
            let result = pollster::block_on(provider.create_project_transaction(
                create_request(&root),
                Some(DesktopProjectCreatePhase::AfterPublish),
            ));
            let summary = match &result {
                Err(error) => format!("{error:?}"),
                Ok(_) => "unexpected successful creation".into(),
            };
            fs::write(persistent.join("original-create-result.txt"), summary).unwrap();
            let Err(ProjectStoreError::PublishedNeedsOpen { record, .. }) = result else {
                panic!("published project must retain its creation receipt");
            };
            assert_eq!(record.locator, ProjectLocator::DesktopPath(root.clone()));

            let workspace = ProjectWorkspace::open(&root).unwrap();
            assert_eq!(record.project_id, workspace.manifest().project_id);
            let before_head = fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap();
            // reference初次publication已占PR1；从原Final指向的实际PublishedCommit核同一值。
            let original_head: serde_json::Value = serde_json::from_slice(&before_head).unwrap();
            let published: crate::reference_format::ObjectRef =
                serde_json::from_value(original_head["root_view"]["published_commit"].clone())
                    .unwrap();
            let published_path =
                crate::publication::resource_object_path(published.digest).unwrap();
            let published_bytes = fs::read(root.join(published_path.path())).unwrap();
            let published_bytes = db::publication_object_codec::decode(
                published_bytes,
                published.digest,
                crate::reference_format::CONTROL_BYTES,
            )
            .unwrap();
            let published_payload: serde_json::Value =
                serde_json::from_slice(&published_bytes).unwrap();
            let original_published_revision =
                published_payload["payload"]["publication_generation"]
                    .as_u64()
                    .unwrap();
            assert_eq!(original_published_revision, 1);
            let objects = root.join(".cell/objects");
            let mut before_objects = std::collections::BTreeMap::new();
            walk(&objects, &objects, &mut before_objects);
            // 已确认Final的普通打开走正式Provider；不调用RecoverCreation或旧格式Repository。
            let session = pollster::block_on(
                provider.open_project(record.locator.clone(), ProjectAccessMode::Writable),
            )
            .unwrap();
            let catalog = session.current_catalog().unwrap();
            fs::write(persistent.join("ordinary-open-receipt.json"), serde_json::to_vec_pretty(&serde_json::json!({"record":record,"manifest":session.manifest(),"catalog":catalog,"revision":session.current_project_revision().unwrap()})).unwrap()).unwrap();
            assert_eq!(catalog.project_id, workspace.manifest().project_id);
            assert_eq!(session.manifest().project_id, record.project_id);
            assert_eq!(
                session.current_project_revision().unwrap(),
                crate::ProjectRevision::new(1)
            );
            assert_eq!(
                session.current_project_revision().unwrap(),
                crate::ProjectRevision::new(original_published_revision)
            );
            assert_eq!(
                fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap(),
                before_head
            );
            let mut after_objects = std::collections::BTreeMap::new();
            walk(&objects, &objects, &mut after_objects);
            assert_eq!(after_objects, before_objects);
        }

        #[test]
        fn existing_final_workspace_is_not_modified() {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("Existing.cell");
            fs::create_dir(&root).unwrap();
            fs::write(root.join("owner.txt"), b"keep").unwrap();
            let provider = DesktopProjectStoreProvider::with_user_state_root(
                temporary.path().join("user-state"),
            );

            let error = match pollster::block_on(provider.create_project(create_request(&root))) {
                Ok(_) => panic!("an existing destination must be rejected"),
                Err(error) => error,
            };
            assert_eq!(error.code(), ProjectStoreErrorCode::AlreadyExists);
            assert_eq!(fs::read(root.join("owner.txt")).unwrap(), b"keep");
        }

        #[test]
        fn concurrent_project_creation_has_one_winner_and_never_overwrites() {
            const CREATORS: usize = 2;
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("Atomic.cell");
            let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
                temporary.path().join("user-state"),
            ));
            let barrier = Arc::new(Barrier::new(CREATORS));
            let creators = (0..CREATORS)
                .map(|_| {
                    let provider = Arc::clone(&provider);
                    let barrier = Arc::clone(&barrier);
                    let request = create_request(&root);
                    std::thread::spawn(move || {
                        barrier.wait();
                        pollster::block_on(provider.create_project(request))
                    })
                })
                .collect::<Vec<_>>();
            let results = creators
                .into_iter()
                .map(|creator| creator.join().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
            assert_eq!(results.iter().filter(|result| result.is_err()).count(), 1);
            drop(results);
            drop(provider);
            assert!(ProjectWorkspace::open(root).is_ok());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use desktop::DesktopProjectStoreProvider;

#[cfg(target_arch = "wasm32")]
mod web {
    use std::rc::Rc;

    use cell_storage::{
        AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath, WebStorage,
    };

    use super::*;
    use crate::{
        ProjectBrowserQueryError, WebProjectError, WebProjectLeaseError, WebProjectSessionRegistry,
    };

    const USER_STATE_DATABASE: &str = "cell-baseline-1-user-state";

    pub struct WebProjectStoreProvider {
        registry: WebProjectSessionRegistry,
        migration_domains: std::cell::RefCell<crate::ProjectMigrationDomainRegistry>,
        creation: crate::reference_format::CreationRegistry,
    }

    impl WebProjectStoreProvider {
        pub async fn open() -> Result<Self, ProjectStoreError> {
            Ok(Self {
                registry: WebProjectSessionRegistry::open()
                    .await
                    .map_err(|error| web_store_error("open browser project index", error))?,
                migration_domains: Default::default(),
                creation: Default::default(),
            })
        }
    }

    impl ProjectStoreProvider for WebProjectStoreProvider {
        fn register_domain_adapters(
            &self,
            domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
        ) -> Result<(), ProjectStoreError> {
            self.creation.register_domains(domains)
        }
        fn register_creation_template(
            &self,
            template: std::sync::Arc<dyn ProjectCreationTemplate>,
        ) -> Result<(), ProjectStoreError> {
            self.creation.register_template(template)
        }

        fn configure_migration_domain_registry(
            &self,
            registry: crate::ProjectMigrationDomainRegistry,
        ) -> Result<(), ProjectStoreError> {
            *self.migration_domains.try_borrow_mut().map_err(|_| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Conflict,
                    "configure migration domain registry",
                    "migration domain registry is busy",
                )
            })? = registry;
            Ok(())
        }

        fn inspect_project_format_migration(
            &self,
            locator: ProjectLocator,
        ) -> ProjectStoreFuture<'_, Option<crate::ProjectCommandId>> {
            Box::pin(async move {
                let ProjectLocator::BrowserProject(project) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                let database = self
                    .registry
                    .migration_database(project)
                    .await
                    .map_err(|error| web_store_error("inspect project format migration", error))?;
                crate::format_migration::inspect_web_format_migration(&database, project).await
            })
        }

        fn plan_project_format_migration(
            &self,
            locator: ProjectLocator,
            command_id: crate::ProjectCommandId,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationPlan> {
            Box::pin(async move {
                let ProjectLocator::BrowserProject(project) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                let database = self
                    .registry
                    .migration_database(project)
                    .await
                    .map_err(|error| web_store_error("plan project format migration", error))?;
                let domains = self
                    .migration_domains
                    .try_borrow()
                    .map_err(|_| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Conflict,
                            "plan project format migration",
                            "migration domain registry is busy",
                        )
                    })?
                    .clone();
                crate::format_migration::plan_web_format_migration_with_domains(
                    &database, project, command_id, &domains,
                )
                .await
            })
        }
        fn query_project_format_migration(
            &self,
            locator: ProjectLocator,
            command_id: crate::ProjectCommandId,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationState> {
            Box::pin(async move {
                let ProjectLocator::BrowserProject(project) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                let database = self
                    .registry
                    .migration_database(project)
                    .await
                    .map_err(|error| web_store_error("query project format migration", error))?;
                crate::format_migration::query_web_format_migration(&database, project, command_id)
                    .await
            })
        }
        fn migrate_project_format(
            &self,
            request: crate::ProjectFormatMigrationRequest,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationProof> {
            Box::pin(async move {
                let ProjectLocator::BrowserProject(project) = request.locator else {
                    return Err(ProjectStoreError::InvalidLocator(request.locator));
                };
                let database = self
                    .registry
                    .migration_database(project)
                    .await
                    .map_err(|error| web_store_error("migrate project format", error))?;
                let domains = self
                    .migration_domains
                    .try_borrow()
                    .map_err(|_| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Conflict,
                            "migrate project format",
                            "migration domain registry is busy",
                        )
                    })?
                    .clone();
                crate::format_migration::execute_web_format_migration_with_domains(
                    &database,
                    project,
                    &request.plan,
                    &domains,
                )
                .await
            })
        }
        fn recover_project_format(
            &self,
            request: crate::ProjectFormatMigrationRecoveryRequest,
        ) -> ProjectStoreFuture<'_, crate::ProjectFormatMigrationProof> {
            Box::pin(async move {
                let ProjectLocator::BrowserProject(project) = request.locator else {
                    return Err(ProjectStoreError::InvalidLocator(request.locator));
                };
                let database = self
                    .registry
                    .migration_database(project)
                    .await
                    .map_err(|error| web_store_error("recover project format migration", error))?;
                let domains = self
                    .migration_domains
                    .try_borrow()
                    .map_err(|_| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Conflict,
                            "recover project format migration",
                            "migration domain registry is busy",
                        )
                    })?
                    .clone();
                crate::format_migration::recover_web_format_migration_with_domains(
                    &database,
                    project,
                    request.command_id,
                    request.direction,
                    &domains,
                )
                .await
            })
        }

        fn capabilities(&self) -> ProjectStoreCapabilities {
            ProjectStoreCapabilities {
                create: true,
                open: true,
                list: true,
                delete: false,
                persistent_user_state: true,
            }
        }

        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            Box::pin(async move {
                self.registry
                    .projects()
                    .await
                    .map(|projects| {
                        projects
                            .into_iter()
                            .map(|record| ProjectStoreRecord {
                                project_id: record.project_id,
                                name: record.name,
                                locator: ProjectLocator::BrowserProject(record.project_id),
                            })
                            .collect()
                    })
                    .map_err(|error| web_store_error("list projects", error))
            })
        }

        fn import_project(
            &self,
            request: crate::ProjectImportRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                let session: ProjectSessionHandle = self.registry.import_project(request).await?;
                Ok(session)
            })
        }

        fn remember_recent_project(
            &self,
            record: ProjectStoreRecord,
        ) -> ProjectStoreFuture<'_, ()> {
            Box::pin(async move {
                if record.locator != ProjectLocator::BrowserProject(record.project_id) {
                    return Err(ProjectStoreError::InvalidLocator(record.locator));
                }
                self.registry
                    .remember_opened_project(record.project_id)
                    .await
                    .map_err(|e| web_store_error("remember recent project", e))
            })
        }

        fn recover_project_creation(
            &self,
            request: crate::ProjectCreationRecoveryRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                let session = self
                    .registry
                    .recover_project_creation(request.context, self.creation.domains()?)
                    .await
                    .map_err(|error| match error {
                        WebProjectError::Command(error) => creation_command_store_error(error),
                        other => web_store_error("recover original project creation", other),
                    })?;
                let session: ProjectSessionHandle = session;
                Ok(session)
            })
        }

        fn create_project_with_profile(
            &self,
            request: ProjectCreateRequest,
            profile: String,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                if request.locator.is_some() {
                    return Err(ProjectStoreError::Unsupported {
                        operation: "create browser project at explicit locator",
                    });
                }
                let template = self.creation.resolve(Some(&profile))?;
                let session = self
                    .registry
                    .create_project_with_profile(&request.name, template, self.creation.domains()?)
                    .await
                    .map_err(|e| web_store_error("create project", e))?;
                let session: ProjectSessionHandle = session;
                Ok(session)
            })
        }
        fn create_project(
            &self,
            request: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                if request.locator.is_some() {
                    return Err(ProjectStoreError::Unsupported {
                        operation: "create browser project at an explicit locator",
                    });
                }
                let session = self
                    .registry
                    .create_project_with_profile(&request.name, None, self.creation.domains()?)
                    .await
                    .map_err(|error| web_store_error("create project", error))?;
                let session: ProjectSessionHandle = session;
                Ok(session)
            })
        }

        fn open_project(
            &self,
            locator: ProjectLocator,
            access_mode: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                let ProjectLocator::BrowserProject(project) = locator else {
                    return Err(ProjectStoreError::InvalidLocator(locator));
                };
                let session = self
                    .registry
                    .open_project_with_domains(project, access_mode, self.creation.domains()?)
                    .await
                    .map_err(|error| web_store_error("open project", error))?;
                let session: ProjectSessionHandle = session;
                Ok(session)
            })
        }

        fn read_user_state(
            &self,
            project: ProjectId,
            key: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            let key = key.to_owned();
            Box::pin(async move {
                let storage = WebStorage::open(USER_STATE_DATABASE)
                    .await
                    .map_err(|error| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::StorageUnavailable,
                            "open user state",
                            error,
                        )
                    })?;
                match storage
                    .read_async(
                        &user_state_path(project, &key)?,
                        &OperationContext::default(),
                    )
                    .await
                {
                    Ok(bytes) => decode_user_state(&bytes).map(Some),
                    Err(StorageError::NotFound(_)) => Ok(None),
                    Err(error) => Err(ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "read user state",
                        error,
                    )),
                }
            })
        }

        fn write_user_state(
            &self,
            project: ProjectId,
            key: &str,
            bytes: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            let key = key.to_owned();
            Box::pin(async move {
                let storage = WebStorage::open(USER_STATE_DATABASE)
                    .await
                    .map_err(|error| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::StorageUnavailable,
                            "open user state",
                            error,
                        )
                    })?;
                let bytes = encode_user_state(bytes)?;
                storage
                    .write_atomic_async(
                        &user_state_path(project, &key)?,
                        &bytes,
                        &OperationContext::default(),
                    )
                    .await
                    .map_err(|error| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::StorageUnavailable,
                            "write user state",
                            error,
                        )
                    })
            })
        }
    }

    fn user_state_path(project: ProjectId, key: &str) -> Result<VirtualPath, ProjectStoreError> {
        VirtualPath::new(
            StorageScheme::User,
            format!("cell-baseline-1/projects/{}/{key}.json", project.as_raw()),
        )
        .map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "resolve user state path",
                error,
            )
        })
    }

    fn web_store_error(operation: &'static str, error: WebProjectError) -> ProjectStoreError {
        let error = match error {
            WebProjectError::CreationUnknown { context, error } => {
                return ProjectStoreError::OutcomeUnknown(Box::new(
                    ProjectStoreError::CreationRecovery {
                        context,
                        error: Box::new(web_store_error(operation, *error)),
                    },
                ));
            }
            WebProjectError::CreationNeedsOpen { context, error } => {
                return ProjectStoreError::PublishedNeedsOpen {
                    record: context.target().clone(),
                    error: Box::new(ProjectStoreError::CreationRecovery {
                        context,
                        error: Box::new(web_store_error(operation, *error)),
                    }),
                };
            }
            other => other,
        };
        let code = match &error {
            WebProjectError::CreationUnknown { .. } | WebProjectError::CreationNeedsOpen { .. } => {
                ProjectStoreErrorCode::StorageUnavailable
            }
            WebProjectError::Storage(_) => ProjectStoreErrorCode::StorageUnavailable,
            WebProjectError::Lease(WebProjectLeaseError::Busy(_))
            | WebProjectError::SessionBusy => ProjectStoreErrorCode::LeaseBusy,
            WebProjectError::Lease(WebProjectLeaseError::Unsupported)
            | WebProjectError::UnsupportedIndexSchema { .. } => ProjectStoreErrorCode::Unsupported,
            WebProjectError::ProjectNotIndexed(_) => ProjectStoreErrorCode::NotFound,
            WebProjectError::InvalidProjectName => ProjectStoreErrorCode::InvalidRequest,
            WebProjectError::ReadOnly => ProjectStoreErrorCode::PermissionDenied,
            WebProjectError::BrowserQuery(ProjectBrowserQueryError::LocationNotFound {
                ..
            }) => ProjectStoreErrorCode::NotFound,
            WebProjectError::BrowserQuery(ProjectBrowserQueryError::InvalidLocation { .. }) => {
                ProjectStoreErrorCode::InvalidRequest
            }
            WebProjectError::ProjectIdentityMismatch { .. }
            | WebProjectError::ExistingSessionReadOnly
            | WebProjectError::ExternalGeneration { .. } => ProjectStoreErrorCode::Conflict,
            WebProjectError::Browser(_) | WebProjectError::Lease(_) => {
                ProjectStoreErrorCode::Transport
            }
            WebProjectError::Json(_)
            | WebProjectError::Manifest(_)
            | WebProjectError::ResourceSession(_)
            | WebProjectError::ResourceOperation(_)
            | WebProjectError::Permission(_)
            | WebProjectError::Command(_) => ProjectStoreErrorCode::Internal,
        };
        ProjectStoreError::provider_with_code(code, operation, error)
    }

    pub fn into_handle(provider: WebProjectStoreProvider) -> ProjectStoreProviderHandle {
        Rc::new(provider)
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::{WebProjectStoreProvider, into_handle as web_provider_handle};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_default_to_explicitly_unsupported() {
        assert_eq!(
            ProjectStoreCapabilities::default(),
            ProjectStoreCapabilities {
                create: false,
                open: false,
                list: false,
                delete: false,
                persistent_user_state: false,
            }
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn desktop_provider_owns_workspace_creation_opening_and_user_state() {
        let temporary = tempfile::tempdir().unwrap();
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("user-state"));
        let root = temporary.path().join("Provider.cell");
        let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Provider".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        }))
        .unwrap();
        assert_eq!(session.manifest().name, "Provider");
        assert!(provider.capabilities().persistent_user_state);

        let project = session.manifest().project_id;
        pollster::block_on(provider.write_user_state(
            project,
            EXPLORER_VIEW_STATE_KEY,
            b"state".to_vec(),
        ))
        .unwrap();
        assert_eq!(
            pollster::block_on(provider.read_user_state(project, EXPLORER_VIEW_STATE_KEY)).unwrap(),
            Some(b"state".to_vec())
        );

        drop(session);
        let reopened = pollster::block_on(provider.open_project(
            ProjectLocator::DesktopPath(root),
            ProjectAccessMode::Writable,
        ))
        .unwrap();
        assert_eq!(reopened.manifest().project_id, project);
    }

    #[cfg(not(target_arch = "wasm32"))]
    struct MockRemoteGateway {
        record: ProjectStoreRecord,
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl RemoteProjectGateway for MockRemoteGateway {
        fn capabilities(&self) -> ProjectStoreCapabilities {
            ProjectStoreCapabilities {
                create: false,
                open: true,
                list: true,
                delete: false,
                persistent_user_state: true,
            }
        }

        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            let record = self.record.clone();
            Box::pin(async move { Ok(vec![record]) })
        }

        fn create_project(
            &self,
            _request: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async {
                Err(ProjectStoreError::Unsupported {
                    operation: "remote create",
                })
            })
        }

        fn open_project(
            &self,
            _remote_id: String,
            _access_mode: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async {
                Err(ProjectStoreError::Unsupported {
                    operation: "mock remote open",
                })
            })
        }

        fn delete_project(&self, _remote_id: String) -> ProjectStoreFuture<'_, ()> {
            Box::pin(async {
                Err(ProjectStoreError::Unsupported {
                    operation: "remote delete",
                })
            })
        }

        fn read_user_state(
            &self,
            _project: ProjectId,
            _key: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            Box::pin(async { Ok(None) })
        }

        fn write_user_state(
            &self,
            _project: ProjectId,
            _key: &str,
            _bytes: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn remote_provider_delegates_records_and_rejects_non_remote_locators() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};

        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let gateway: RemoteProjectGatewayHandle = std::sync::Arc::new(MockRemoteGateway {
            record: ProjectStoreRecord {
                project_id: project,
                name: "Remote".into(),
                locator: ProjectLocator::RemoteProject("tenant/project".into()),
            },
        });
        let provider = RemoteProjectStoreProvider::new(gateway);
        assert!(provider.capabilities().list);
        assert_eq!(
            pollster::block_on(provider.list_projects()).unwrap()[0].locator,
            ProjectLocator::RemoteProject("tenant/project".into())
        );
        assert!(matches!(
            pollster::block_on(provider.open_project(
                ProjectLocator::BrowserProject(project),
                ProjectAccessMode::ReadOnly,
            )),
            Err(ProjectStoreError::InvalidLocator(ProjectLocator::BrowserProject(id))) if id == project
        ));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod recent_project_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use std::sync::Arc;
    fn record(index: usize) -> ProjectStoreRecord {
        ProjectStoreRecord {
            project_id: SystemIdGenerator.generate(),
            name: "同名 引擎".into(),
            locator: ProjectLocator::DesktopPath(
                std::path::Path::new("/tmp/项目 空格").join(format!("{index}.cell")),
            ),
        }
    }
    #[test]
    fn recent_projects_persist_deduplicate_promote_and_bound_to_ten() {
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path());
        assert!(
            pollster::block_on(provider.list_recent_projects())
                .unwrap()
                .is_empty()
        );
        let records: Vec<_> = (0..12).map(record).collect();
        for record in &records {
            pollster::block_on(provider.remember_recent_project(record.clone())).unwrap();
        }
        let reopened = DesktopProjectStoreProvider::with_user_state_root(temp.path());
        let list = pollster::block_on(reopened.list_recent_projects()).unwrap();
        assert_eq!(list.len(), 10);
        assert_eq!(list[0], records[11]);
        assert_eq!(list[9], records[2]);
        pollster::block_on(reopened.remember_recent_project(records[5].clone())).unwrap();
        let list = pollster::block_on(provider.list_recent_projects()).unwrap();
        assert_eq!(list[0], records[5]);
        assert_eq!(
            list.iter()
                .filter(|r| r.locator == records[5].locator)
                .count(),
            1
        );
    }
    #[test]
    fn recent_projects_independent_providers_merge_concurrent_updates_and_reject_corruption() {
        let temp = tempfile::tempdir().unwrap();
        let workers: Vec<_> = (0..8)
            .map(|i| {
                let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
                    temp.path(),
                ));
                std::thread::spawn(move || {
                    pollster::block_on(provider.remember_recent_project(record(i))).unwrap()
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path());
        assert_eq!(
            pollster::block_on(provider.list_recent_projects())
                .unwrap()
                .len(),
            8
        );
        std::fs::write(temp.path().join("recent-projects.json"), vec![b'x'; 65537]).unwrap();
        assert!(pollster::block_on(provider.list_recent_projects()).is_err());
        assert!(pollster::block_on(provider.remember_recent_project(record(10))).is_err());
        assert_eq!(
            std::fs::metadata(temp.path().join("recent-projects.json"))
                .unwrap()
                .len(),
            65537
        );
    }
}
