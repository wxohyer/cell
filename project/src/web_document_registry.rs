//! Document project visibility and attempt-owned staging in the browser registry.
use super::*;
use crate::document_session::web as documents;
use crate::store::web_store_error;
use crate::{
    ProjectDocumentInitialState, ProjectDocumentProjectHandle, ProjectStoreError,
    ProjectStoreErrorCode,
};
use std::sync::Arc;

impl WebProjectSessionRegistry {
    pub(crate) async fn document_projects(&self) -> Result<Vec<WebProjectRecord>, WebProjectError> {
        let mut index = self.index.read().await?;
        index
            .projects
            .retain(|project, _| index.document_projects.contains(project));
        Ok(WebProjectIndex::sorted_projects(index.projects))
    }

    pub(crate) fn current_document(
        &self,
        project: ProjectId,
    ) -> Option<ProjectDocumentProjectHandle> {
        self.document_sessions
            .borrow()
            .get(&project)
            .and_then(Weak::upgrade)
    }

    fn cache_document(&self, session: &ProjectDocumentProjectHandle) {
        let mut sessions = self.document_sessions.borrow_mut();
        sessions.retain(|_, session| session.strong_count() > 0);
        sessions.insert(session.manifest().project_id, Rc::downgrade(session));
    }

    pub(crate) async fn open_document_project(
        &self,
        project: ProjectId,
        mode: ProjectAccessMode,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "open document project";
        if mode == ProjectAccessMode::Writable
            && let Some(session) = self.current_document(project)
            && session.access_mode() == ProjectAccessMode::Writable
        {
            return Ok(session);
        }
        let index = self
            .index
            .read()
            .await
            .map_err(|error| web_store_error(operation, error))?;
        if !index.projects.contains_key(&project) {
            return Err(web_store_error(
                operation,
                WebProjectError::ProjectNotIndexed(project),
            ));
        }
        if !index.document_projects.contains(&project) {
            return Err(ProjectStoreError::Unsupported { operation });
        }
        let database = index.databases.get(&project).ok_or_else(|| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::Conflict,
                operation,
                "document project has no registered database",
            )
        })?;
        let session = documents::open(database, project, mode, None, domains, operation).await?;
        // Navigation metadata is updated only after the Host's successful
        // activation. A read-only view needs no index writer lock.
        if mode == ProjectAccessMode::Writable
            || self
                .current_document(project)
                .is_none_or(|existing| existing.access_mode() == ProjectAccessMode::ReadOnly)
        {
            self.cache_document(&session);
        }
        Ok(session)
    }

    pub(crate) async fn create_document_project(
        &self,
        name: String,
        initial: ProjectDocumentInitialState,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
        command: ProjectCommandId,
    ) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "create document project";
        if name.trim().is_empty() || name.len() > 255 || name.chars().any(char::is_control) {
            return Err(web_store_error(
                operation,
                WebProjectError::InvalidProjectName,
            ));
        }
        let project = SystemIdGenerator.generate();
        let staging = DocumentStaging::new(project, operation).await?;
        if let Err(error) =
            documents::initialize(&staging.storage, project, &name, initial, &domains, command)
                .await
        {
            cleanup_import_storage(&staging.storage).await;
            return Err(error);
        }
        self.publish_document(staging, domains).await
    }

    pub(crate) async fn create_document_project_from_snapshot(
        &self,
        name: String,
        snapshot: ProjectDocumentSnapshotState,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
        command: ProjectCommandId,
    ) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "save project as latest document format";
        if name.trim().is_empty() || name.len() > 255 || name.chars().any(char::is_control) {
            return Err(web_store_error(
                operation,
                WebProjectError::InvalidProjectName,
            ));
        }
        let project = SystemIdGenerator.generate();
        let staging = DocumentStaging::new(project, operation).await?;
        if let Err(error) = documents::initialize_snapshot(
            &staging.storage,
            project,
            &name,
            snapshot,
            &domains,
            command,
        )
        .await
        {
            cleanup_import_storage(&staging.storage).await;
            return Err(error);
        }
        self.publish_document(staging, domains).await
    }

    pub(crate) async fn import_document_project(
        &self,
        request: crate::ProjectImportRequest,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
        let operation = "import document project";
        let files = crate::project_import::stage_files(request)?;
        let project = documents::validate_import(&files.storage).await?;
        if self
            .index
            .contains(project)
            .await
            .map_err(|error| web_store_error(operation, error))?
        {
            return Err(already_indexed(operation));
        }
        let staging = DocumentStaging::new(project, operation).await?;
        let context = OperationContext::default().with_budget(crate::PROJECT_IMPORT_MAX_BYTES);
        let copy = async {
            const BATCH_MAX_BYTES: usize = 8 << 20;
            const BATCH_MAX_FILES: usize = 64;
            let mut batch = Vec::new();
            let mut batch_bytes = 0usize;
            for path in &files.paths {
                let bytes = files.storage.read_async(path, &context).await?;
                if !batch.is_empty()
                    && (batch.len() >= BATCH_MAX_FILES
                        || batch_bytes.saturating_add(bytes.len()) > BATCH_MAX_BYTES)
                {
                    staging
                        .storage
                        .apply_batch_atomic_async(&batch, &context)
                        .await?;
                    batch.clear();
                    batch_bytes = 0;
                }
                batch_bytes = batch_bytes.saturating_add(bytes.len());
                batch.push(cell_storage::StorageMutation::Write {
                    path: path.clone(),
                    bytes,
                });
            }
            if !batch.is_empty() {
                staging
                    .storage
                    .apply_batch_atomic_async(&batch, &context)
                    .await?;
            }
            Ok::<_, StorageError>(())
        };
        if let Err(error) = copy.await {
            cleanup_import_storage(&staging.storage).await;
            return Err(web_store_error(operation, error.into()));
        }
        drop(files);
        self.publish_document(staging, domains).await
    }

    async fn publish_document(
        &self,
        staging: DocumentStaging,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
        let DocumentStaging {
            project,
            database,
            operation,
            storage,
            lease,
        } = staging;
        let result = async {
            let session = documents::open(
                &database,
                project,
                ProjectAccessMode::Writable,
                Some(lease),
                domains,
                operation,
            )
            .await?;
            self.index
                .register_document(session.manifest(), database, operation)
                .await?;
            Ok::<_, ProjectStoreError>(session)
        }
        .await;
        match result {
            Ok(session) => {
                self.cache_document(&session);
                Ok(session)
            }
            Err(error) => {
                // An unacknowledged index write may have installed the mapping.
                if !matches!(error, ProjectStoreError::OutcomeUnknown(_)) {
                    cleanup_import_storage(&storage).await;
                }
                Err(error)
            }
        }
    }
}

impl WebProjectIndex {
    async fn register_document(
        &self,
        manifest: &ProjectManifest,
        database: String,
        operation: &'static str,
    ) -> Result<(), ProjectStoreError> {
        let project = manifest.project_id;
        let _guard = WebProjectWriteLease::acquire_index(project)
            .await
            .map_err(|error| web_store_error(operation, error.into()))?;
        let mut index = self
            .read()
            .await
            .map_err(|error| web_store_error(operation, error))?;
        if index.projects.contains_key(&project) {
            return Err(already_indexed(operation));
        }
        index.projects.insert(
            project,
            WebProjectRecord {
                project_id: project,
                name: manifest.name.clone(),
                created_at: manifest.created_at,
                last_opened_at: Utc::now(),
            },
        );
        index.databases.insert(project, database);
        index.document_projects.insert(project);
        self.write(&index).await.map_err(|error| {
            ProjectStoreError::OutcomeUnknown(Box::new(web_store_error(operation, error)))
        })
    }
}

struct DocumentStaging {
    project: ProjectId,
    database: String,
    operation: &'static str,
    storage: WebHybridStorage,
    lease: WebProjectWriteLease,
}

impl DocumentStaging {
    async fn new(project: ProjectId, operation: &'static str) -> Result<Self, ProjectStoreError> {
        let lease = WebProjectWriteLease::acquire(project)
            .await
            .map_err(|error| web_store_error(operation, error.into()))?;
        let attempt: ProjectCommandId = SystemIdGenerator.generate();
        let database = format!("cell-document-project-{project}-{attempt}");
        let storage = WebHybridStorage::open(&database)
            .await
            .map_err(|error| web_store_error(operation, error.into()))?;
        Ok(Self {
            project,
            database,
            operation,
            storage,
            lease,
        })
    }
}

fn already_indexed(operation: &'static str) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(
        ProjectStoreErrorCode::AlreadyExists,
        operation,
        "浏览器中已存在相同身份的项目，请从“打开项目”中打开",
    )
}
