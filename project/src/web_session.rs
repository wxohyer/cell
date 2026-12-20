//! Web 端 V3 文档项目索引与会话注册表。

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::{
    AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath, WebHybridStorage,
    WebStorage,
};
use chrono::{DateTime, Utc};
use db::{ProjectId, ProjectManifest};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectAccessMode, ProjectBrowserQueryError, ProjectCommandId, ProjectDomainAdapter,
    ProjectDocumentSnapshotState, WebProjectLeaseError, WebProjectWriteLease,
};

const INDEX_DATABASE: &str = "cell-baseline-1-project-index";
const INDEX_PATH: &str = "projects/index.json";
const INDEX_SCHEMA_VERSION: u32 = 1;

#[path = "web_document_registry.rs"]
mod document_projects;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WebProjectRecord {
    pub project_id: ProjectId,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_opened_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
struct StoredWebProjectIndex {
    schema_version: u32,
    projects: BTreeMap<ProjectId, WebProjectRecord>,
    /// Imported projects are staged in a separate database before index publication.
    #[serde(default)]
    databases: BTreeMap<ProjectId, String>,
    #[serde(default)]
    document_projects: BTreeSet<ProjectId>,
}

pub struct WebProjectIndex {
    storage: WebStorage,
}

impl WebProjectIndex {
    pub async fn open() -> Result<Self, WebProjectError> {
        Ok(Self {
            storage: WebStorage::open(INDEX_DATABASE).await?,
        })
    }

    pub async fn projects(&self) -> Result<Vec<WebProjectRecord>, WebProjectError> {
        Ok(Self::sorted_projects(self.read().await?.projects))
    }

    fn sorted_projects(projects: BTreeMap<ProjectId, WebProjectRecord>) -> Vec<WebProjectRecord> {
        let mut projects = projects.into_values().collect::<Vec<_>>();
        projects.sort_by(|left, right| {
            right
                .last_opened_at
                .cmp(&left.last_opened_at)
                .then_with(|| left.name.cmp(&right.name))
        });
        projects
    }

    async fn contains(&self, project: ProjectId) -> Result<bool, WebProjectError> {
        Ok(self.read().await?.projects.contains_key(&project))
    }

    async fn upsert(&self, manifest: &ProjectManifest) -> Result<(), WebProjectError> {
        let _lease = WebProjectWriteLease::acquire_index(manifest.project_id).await?;
        let mut index = self.read().await?;
        let now = Utc::now();
        index
            .projects
            .entry(manifest.project_id)
            .and_modify(|record| {
                record.name.clone_from(&manifest.name);
                record.last_opened_at = now;
            })
            .or_insert_with(|| WebProjectRecord {
                project_id: manifest.project_id,
                name: manifest.name.clone(),
                created_at: manifest.created_at,
                last_opened_at: now,
            });
        self.write(&index).await
    }

    async fn read(&self) -> Result<StoredWebProjectIndex, WebProjectError> {
        let path = index_path()?;
        match self
            .storage
            .read_async(&path, &OperationContext::default())
            .await
        {
            Ok(bytes) => {
                let index: StoredWebProjectIndex = serde_json::from_slice(&bytes)?;
                if index.schema_version != INDEX_SCHEMA_VERSION {
                    return Err(WebProjectError::UnsupportedIndexSchema {
                        expected: INDEX_SCHEMA_VERSION,
                        actual: index.schema_version,
                    });
                }
                Ok(index)
            }
            Err(StorageError::NotFound(_)) => Ok(StoredWebProjectIndex {
                schema_version: INDEX_SCHEMA_VERSION,
                ..Default::default()
            }),
            Err(error) => Err(error.into()),
        }
    }

    async fn write(&self, index: &StoredWebProjectIndex) -> Result<(), WebProjectError> {
        let bytes = serde_json::to_vec_pretty(index)?;
        self.storage
            .write_atomic_async(&index_path()?, &bytes, &OperationContext::default())
            .await?;
        Ok(())
    }
}

pub struct WebProjectSessionRegistry {
    index: WebProjectIndex,
    document_sessions: RefCell<BTreeMap<ProjectId, Weak<dyn crate::ProjectDocumentSessionPort>>>,
}

impl WebProjectSessionRegistry {
    pub async fn open() -> Result<Self, WebProjectError> {
        Ok(Self {
            index: WebProjectIndex::open().await?,
            document_sessions: RefCell::new(BTreeMap::new()),
        })
    }

    pub async fn projects(&self) -> Result<Vec<WebProjectRecord>, WebProjectError> {
        self.index.projects().await
    }

    /// Refresh navigation metadata after a successful open, including cached sessions.
    pub async fn remember_opened_project(&self, project: ProjectId) -> Result<(), WebProjectError> {
        let session = self
            .current_document(project)
            .ok_or(WebProjectError::ProjectNotIndexed(project))?;
        self.index.upsert(session.manifest()).await
    }

    pub fn live_session_count(&self) -> usize {
        self.document_sessions
            .borrow()
            .values()
            .filter(|session| session.strong_count() > 0)
            .count()
    }
}

/// Best effort cleanup of an attempt-owned, never-registered database. Remove individual
/// files through HybridStorage so Content mirrors and their stamps are removed together.
async fn cleanup_import_storage(storage: &WebHybridStorage) {
    let Ok(root) = VirtualPath::new(StorageScheme::Project, "") else {
        return;
    };
    let mut pending = vec![root];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = storage.list_async(&directory).await else {
            continue;
        };
        for entry in entries {
            if entry.is_directory {
                pending.push(entry.path);
            } else {
                let _ = storage.remove_async(&entry.path).await;
            }
        }
    }
}

fn index_path() -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::User, INDEX_PATH)
}

#[derive(Debug, thiserror::Error)]
pub enum WebProjectError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Manifest(#[from] db::ProjectLayoutError),
    #[error(transparent)]
    ResourceOperation(#[from] crate::ProjectResourceOperationError),
    #[error(transparent)]
    Permission(#[from] cell_permission::PermissionError),
    #[error(transparent)]
    Lease(#[from] WebProjectLeaseError),
    #[error(transparent)]
    Command(#[from] crate::ProjectCommandError),
    #[error(transparent)]
    BrowserQuery(#[from] ProjectBrowserQueryError),
    #[error("browser project service failed: {0}")]
    Browser(String),
    #[error("project name cannot be empty")]
    InvalidProjectName,
    #[error("web project index schema {actual} is unsupported; expected {expected}")]
    UnsupportedIndexSchema { expected: u32, actual: u32 },
    #[error("project {0} is not present in the browser project index")]
    ProjectNotIndexed(ProjectId),
    #[error("project session is read-only")]
    ReadOnly,
    #[error("web project session is already executing another operation")]
    SessionBusy,
}
