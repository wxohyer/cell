//! Browser mount for the shared document project session.
use super::*;
use crate::document_storage::storage_read_error;
use crate::publication::ProjectPublisher;
use crate::staging::BorrowedStorage;
use crate::{
    ProjectDomainAdapter, ProjectReferenceWriterGuard, ProjectStoreError, ProjectStoreErrorCode,
    WebProjectWriteLease,
};
use cell_permission::PolicySet;
use cell_storage::{MemoryStorage, WebHybridStorage};
use std::rc::Rc;

#[cfg(test)]
#[path = "document_session_web_tests.rs"]
mod tests;

pub(crate) async fn validate_import(files: &MemoryStorage) -> Result<ProjectId, ProjectStoreError> {
    runtime::select_mount(files)
        .await
        .map(|selected| selected.project())
        .map_err(|error| match error.code {
            ProjectErrorCode::PermissionDenied | ProjectErrorCode::BudgetExceeded => {
                store_error("import document project", error)
            }
            _ => crate::project_import::invalid(format!(
                "无法打开所选 .cell 目录中的文档工程：{error}"
            )),
        })
}

pub(crate) async fn initialize(
    storage: &WebHybridStorage,
    project: ProjectId,
    name: &str,
    initial: ProjectDocumentInitialState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    command: ProjectCommandId,
) -> Result<(), ProjectStoreError> {
    let operation = "create document project";
    runtime::validate_initial(&initial).map_err(|error| store_error(operation, error))?;
    let mut manifest = ProjectManifest::new(project, name.trim());
    manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
    manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
    if let Some(main) = initial.main {
        manifest.set_entrypoint("main", main);
    }
    let namespace = crate::host::DOCUMENT_OWNER_NAMESPACE;
    let principal = crate::host::local_principal(project, namespace);
    let mut policies = PolicySet::new();
    crate::host::bootstrap_local_policy(project, &mut policies, &principal, namespace).map_err(
        |error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                error,
            )
        },
    )?;
    runtime::initialize(
        &ProjectPublisher::new(BorrowedStorage(storage)),
        manifest,
        initial,
        domains,
        policies,
        command,
    )
    .await
    .map_err(|error| store_error(operation, error))
}

pub(crate) async fn initialize_snapshot(
    storage: &WebHybridStorage,
    project: ProjectId,
    name: &str,
    snapshot: ProjectDocumentSnapshotState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    command: ProjectCommandId,
) -> Result<(), ProjectStoreError> {
    let operation = "save project as latest document format";
    runtime::validate_snapshot(&snapshot).map_err(|error| store_error(operation, error))?;
    let namespace = crate::host::DOCUMENT_OWNER_NAMESPACE;
    let principal = crate::host::local_principal(project, namespace);
    let mut policies = PolicySet::new();
    crate::host::bootstrap_local_policy(project, &mut policies, &principal, namespace).map_err(
        |error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                error,
            )
        },
    )?;
    runtime::initialize_snapshot(
        &ProjectPublisher::new(BorrowedStorage(storage)),
        project,
        name,
        snapshot,
        domains,
        policies,
        command,
    )
    .await
    .map_err(|error| store_error(operation, error))
}

pub(crate) async fn open(
    database: &str,
    project: ProjectId,
    mode: ProjectAccessMode,
    held: Option<WebProjectWriteLease>,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    operation: &'static str,
) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
    let storage = WebHybridStorage::open(database)
        .await
        .map_err(|error| store_error(operation, storage_read_error(error)))?;
    let selected = runtime::select_mount(&storage)
        .await
        .map_err(|error| store_error(operation, error))?;
    if selected.project() != project {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Conflict,
            operation,
            "browser index and document project identities differ",
        ));
    }
    let writer = match (mode, held) {
        (ProjectAccessMode::Writable, Some(held)) => Some(held),
        (ProjectAccessMode::Writable, None) => Some(
            WebProjectWriteLease::acquire(project)
                .await
                .map_err(|error| crate::store::web_store_error(operation, error.into()))?,
        ),
        (ProjectAccessMode::ReadOnly, held) => held,
    }
    .map(|lease| ProjectReferenceWriterGuard::web(Rc::new(lease)));
    runtime::open_session(storage, mode, selected, writer, domains)
        .await
        .map(|session| Rc::new(session) as ProjectDocumentProjectHandle)
        .map_err(|error| store_error(operation, error))
}
