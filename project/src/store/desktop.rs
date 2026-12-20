//! 桌面端项目存储提供者：负责 V3 文档项目创建、打开、恢复、最近项目列表与用户状态持久化。

use std::sync::{Arc, OnceLock};

use cell_storage::{
    DesktopFsStorage, OperationContext, Storage, StorageError, StorageScheme, VirtualPath,
};
use db::ProjectLayoutError;

use super::*;

const CREATION_LOCATION_BYTES: u64 = 16 * 1024;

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

pub struct DesktopProjectStoreProvider {
    user_state_root: Option<PathBuf>,
    user_state_storage: OnceLock<Arc<DesktopFsStorage>>,
    _read_admission: Option<crate::ProjectReadAdmissionHandle>,
    creation: super::CreationRegistry,
}

impl DesktopProjectStoreProvider {
    /// Opens the explicitly selected retained predecessor, on a read-only mount.
    /// This never replaces current HEAD or silently changes ordinary Saved reads.
    /// An older writer/collector may not retain this optional V3 recovery point.
    pub fn open_document_recovery(
        &self,
        locator: ProjectLocator,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            crate::document_session::native::open_recovery(root, self.creation.domains()?).await
        })
    }

    /// Shared platform user-state location, including CELL_USER_DATA_PATH override.
    pub fn default_user_state_root() -> Option<PathBuf> {
        platform_data_root()
    }

    pub fn new() -> Self {
        Self::new_inner(None)
    }

    fn new_inner(read_admission: Option<crate::ProjectReadAdmissionHandle>) -> Self {
        Self {
            user_state_root: platform_data_root(),
            user_state_storage: OnceLock::new(),
            _read_admission: read_admission,
            creation: Default::default(),
        }
    }

    /// Known inline provider plus conservative caller Arc controls.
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
            user_state_root: Some(root.into()),
            user_state_storage: OnceLock::new(),
            _read_admission: None,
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
}

impl Default for DesktopProjectStoreProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectStoreProvider for DesktopProjectStoreProvider {
    fn create_document_project(
        &self,
        request: ProjectCreateRequest,
        initial: crate::ProjectDocumentInitialState,
        command: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let Some(ProjectLocator::DesktopPath(root)) = request.locator else {
                return Err(ProjectStoreError::Unsupported {
                    operation: "create document project without a desktop path",
                });
            };
            let root = canonical_creation_target(&root)?;
            crate::document_session::native::create(
                root,
                request.name,
                initial,
                self.creation.domains()?,
                command,
            )
            .await
        })
    }

    fn create_document_project_from_snapshot(
        &self,
        request: ProjectCreateRequest,
        snapshot: crate::ProjectDocumentSnapshotState,
        command: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let Some(ProjectLocator::DesktopPath(root)) = request.locator else {
                return Err(ProjectStoreError::Unsupported {
                    operation: "save project as without a desktop path",
                });
            };
            let root = canonical_creation_target(&root)?;
            crate::document_session::native::create_from_snapshot(
                root,
                request.name,
                snapshot,
                self.creation.domains()?,
                command,
            )
            .await
        })
    }

    fn open_document_project(
        &self,
        locator: ProjectLocator,
        access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            let ProjectLocator::DesktopPath(root) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            crate::document_session::native::open(root, access_mode, self.creation.domains()?)
                .await
        })
    }

    fn recover_project_creation(
        &self,
        _request: crate::ProjectCreationRecoveryRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "legacy V2 creation recovery removed",
            })
        })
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

    fn open_project_readonly_recovery(
        &self,
        _locator: ProjectLocator,
        _expected_project: ProjectId,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "legacy V2 read-only recovery view removed",
            })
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
        _request: ProjectCreateRequest,
        _profile: String,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "legacy V2 create_project_with_profile removed",
            })
        })
    }

    fn create_project(
        &self,
        _request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "legacy V2 create_project removed",
            })
        })
    }

    fn open_project(
        &self,
        _locator: ProjectLocator,
        _access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "legacy V2 open_project removed",
            })
        })
    }

    fn open_project_with_read_admission(
        &self,
        _locator: ProjectLocator,
        _access_mode: ProjectAccessMode,
        _admission: Option<crate::ProjectReadAdmissionHandle>,
    ) -> Result<ProjectStoreFuture<'_, ProjectSessionHandle>, ProjectStoreError> {
        Err(ProjectStoreError::Unsupported {
            operation: "legacy V2 open_project_with_read_admission removed",
        })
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

pub(crate) fn desktop_layout_error(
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
