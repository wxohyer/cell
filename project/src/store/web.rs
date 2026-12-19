//! Web 端项目存储提供者：基于浏览器存储实现项目列表、打开与用户状态读写。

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
    creation: crate::reference_format::CreationRegistry,
}

impl WebProjectStoreProvider {
    pub async fn open() -> Result<Self, ProjectStoreError> {
        Ok(Self {
            registry: WebProjectSessionRegistry::open()
                .await
                .map_err(|error| web_store_error("open browser project index", error))?,
            creation: Default::default(),
        })
    }
}

impl ProjectStoreProvider for WebProjectStoreProvider {
    fn create_document_project(
        &self,
        request: ProjectCreateRequest,
        initial: crate::ProjectDocumentInitialState,
        command: crate::ProjectCommandId,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            if let Some(locator) = request.locator {
                return Err(ProjectStoreError::InvalidLocator(locator));
            }
            self.registry
                .create_document_project(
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
            if let Some(locator) = request.locator {
                return Err(ProjectStoreError::InvalidLocator(locator));
            }
            self.registry
                .create_document_project_from_snapshot(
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
            let ProjectLocator::BrowserProject(project) = locator else {
                return Err(ProjectStoreError::InvalidLocator(locator));
            };
            self.registry
                .open_document_project(project, access_mode, self.creation.domains()?)
                .await
        })
    }

    fn list_document_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        Box::pin(async move {
            self.registry
                .document_projects()
                .await
                .map(|projects| projects.into_iter().map(browser_project_record).collect())
                .map_err(|error| web_store_error("list document projects", error))
        })
    }

    fn list_recent_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        self.list_document_projects()
    }

    fn import_document_project(
        &self,
        request: crate::ProjectImportRequest,
    ) -> ProjectStoreFuture<'_, crate::ProjectDocumentProjectHandle> {
        Box::pin(async move {
            self.registry
                .import_document_project(request, self.creation.domains()?)
                .await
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
                .map(|projects| projects.into_iter().map(browser_project_record).collect())
                .map_err(|error| web_store_error("list projects", error))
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

fn browser_project_record(record: crate::WebProjectRecord) -> ProjectStoreRecord {
    ProjectStoreRecord {
        project_id: record.project_id,
        name: record.name,
        locator: ProjectLocator::BrowserProject(record.project_id),
    }
}

pub(crate) fn web_store_error(
    operation: &'static str,
    error: WebProjectError,
) -> ProjectStoreError {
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
