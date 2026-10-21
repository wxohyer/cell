//! Scene input authority and immutable projection provenance. Private view versions
//! are render/cache identities and are never submitted to Project as published revisions.
use cell_3d::projection::ResourceVersion;
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectEditCursor, ProjectRevision,
    ProjectSessionErrorCode as Code, ProjectSessionFuture, ProjectSessionPortError as Error,
    ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetRevisionId, BlobId, ProjectId, ResourceCatalog};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum SceneSourceProvenance {
    Published {
        revision: AssetRevisionId,
        content_hash: BlobId,
    },
    Author {
        project_revision: ProjectRevision,
        document_revision: u64,
        fingerprint: BlobId,
        dirty: bool,
        saved_revision: Option<AssetRevisionId>,
        author_cursor: Option<ProjectEditCursor>,
    },
}
impl SceneSourceProvenance {
    pub fn content_hash(&self) -> BlobId {
        match self {
            Self::Published { content_hash, .. } => *content_hash,
            Self::Author { fingerprint, .. } => *fingerprint,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct SceneAuthorInput {
    pub document: ProjectAuthorDocument,
    pub provenance: SceneSourceProvenance,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneSnapshotProvenance {
    pub root_domain: String,
    pub author: SceneSourceProvenance,
    pub resources: BTreeMap<ResourceVersion, SceneSourceProvenance>,
}
/// A local projection index, not a Project catalog response or writable author state.
/// Author versions may use private view keys; their original source remains explicit.
#[derive(Clone, Debug)]
pub struct SceneProjectionCatalog {
    pub records: ResourceCatalog,
    pub provenance: BTreeMap<ResourceVersion, SceneSourceProvenance>,
}
impl SceneProjectionCatalog {
    pub fn validate_at(&self, project: ProjectId, revision: ProjectRevision) -> Result<(), Error> {
        self.validate()?;
        if self.records.project_id!=project || self.provenance.values().any(|source|matches!(source,SceneSourceProvenance::Author {project_revision,..} if *project_revision!=revision)) {return Err(invalid("projection source project/revision mismatch"));}
        Ok(())
    }
    pub fn from_project_records(records: ResourceCatalog) -> Result<Self, Error> {
        let provenance = records
            .revisions
            .values()
            .filter(|record| records.assets.contains_key(&record.asset_id))
            .filter_map(|record| {
                let content = record
                    .blobs
                    .iter()
                    .filter(|blob| blob.role == "content")
                    .collect::<Vec<_>>();
                (content.len() == 1).then(|| {
                    (
                        ResourceVersion {
                            asset: record.asset_id,
                            revision: record.id,
                        },
                        SceneSourceProvenance::Published {
                            revision: record.id,
                            content_hash: content[0].blob,
                        },
                    )
                })
            })
            .collect();
        let catalog = Self {
            records,
            provenance,
        };
        catalog.validate()?;
        Ok(catalog)
    }
    pub fn validate(&self) -> Result<(), Error> {
        for (view, source) in &self.provenance {
            let record = self
                .records
                .revisions
                .get(&view.revision)
                .filter(|record| record.id == view.revision && record.asset_id == view.asset)
                .ok_or_else(|| invalid("projection version identity mismatch"))?;
            if self
                .records
                .assets
                .get(&view.asset)
                .is_none_or(|asset| asset.id != view.asset)
            {
                return Err(invalid("projection source asset is absent"));
            }
            let content = record
                .blobs
                .iter()
                .filter(|blob| blob.role == "content")
                .collect::<Vec<_>>();
            if content.len() != 1 || content[0].blob != source.content_hash() {
                return Err(invalid(
                    "projection source digest differs from its descriptor manifest",
                ));
            }
            match source {
                SceneSourceProvenance::Published { revision, .. } if *revision != view.revision => {
                    return Err(invalid(
                        "published source cannot use a private projection version",
                    ));
                }
                SceneSourceProvenance::Author { .. } | SceneSourceProvenance::Published { .. } => {}
            }
        }
        Ok(())
    }
}
impl std::ops::Deref for SceneProjectionCatalog {
    type Target = ResourceCatalog;
    fn deref(&self) -> &Self::Target {
        &self.records
    }
}
#[derive(Clone, Debug)]
pub struct SceneReadBlob {
    pub view: ResourceVersion,
    pub role: String,
    pub blob: BlobId,
    pub bytes: Vec<u8>,
}
pub trait SceneSnapshotReadPort {
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput>;
    fn catalog(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<SceneProjectionCatalog, Error>;
    fn check_generation(&self, project: ProjectId, revision: ProjectRevision) -> Result<(), Error>;
    /// Reauthorize an already described exact content identity. Returns newly read descriptor
    /// bytes for checkpoint accounting. The fallback performs the original complete header read;
    /// only readers retaining their own immutable source proof may avoid that copy/hash.
    fn reauthorize_resource<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        content: BlobId,
        content_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, u64> {
        Box::pin(async move {
            context.check(0).map_err(|e| {
                Error::new(Code::Cancelled, "reauthorize scene resource", e.to_string())
            })?;
            let response = self
                .read(
                    project,
                    view,
                    "content",
                    content_bytes,
                    revision,
                    context.clone(),
                )
                .await?;
            if response.view != view
                || response.role != "content"
                || response.blob != content
                || response.bytes.len() as u64 != content_bytes
                || BlobId::for_bytes(&response.bytes) != content
            {
                return Err(invalid(
                    "resource checkpoint disagrees with frozen descriptor",
                ));
            }
            context.check(content_bytes).map_err(|e| {
                Error::new(
                    if context.check(0).is_err() {
                        Code::Cancelled
                    } else {
                        Code::BudgetExceeded
                    },
                    "reauthorize scene resource",
                    e.to_string(),
                )
            })?;
            Ok(content_bytes)
        })
    }
    /// Async plans may override scheduling while retaining the same authorized query.
    /// The default never retries or sleeps and delegates to the synchronous contract.
    fn catalog_async<'a>(
        &'a self,
        project: ProjectId,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneProjectionCatalog> {
        Box::pin(async move {
            context
                .check(0)
                .map_err(|e| Error::new(Code::Cancelled, "read scene catalog", e.to_string()))?;
            self.catalog(project, revision)
        })
    }
    fn check_generation_async<'a>(
        &'a self,
        project: ProjectId,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            context.check(0).map_err(|e| {
                Error::new(Code::Cancelled, "check scene generation", e.to_string())
            })?;
            self.check_generation(project, revision)
        })
    }

    fn read<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        role: &'a str,
        max_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob>;
}
pub struct ProjectSceneReadPort<'a> {
    port: &'a dyn ProjectSessionQueryPort,
}
impl<'a> ProjectSceneReadPort<'a> {
    pub fn new(port: &'a dyn ProjectSessionQueryPort) -> Self {
        Self { port }
    }
}
fn invalid(message: &str) -> Error {
    Error::new(Code::InvalidRequest, "read scene projection", message)
}
impl SceneSnapshotReadPort for ProjectSceneReadPort<'_> {
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            let cursor = cell_project::retry_immutable_session_read(
                &context,
                "read scene author cursor",
                || async { self.port.author_cursor() },
            )
            .await?;
            let request = ProjectAuthorDocumentRequest {
                project,
                asset,
                expected_project_revision: revision,
                max_bytes,
            };
            let document =
                cell_project::retry_immutable_session_read(&context, "read scene author", || {
                    self.port
                        .read_author_document(request.clone(), context.clone())
                })
                .await?;
            // A temporarily busy cursor query is not proof that the author changed.
            // Preserve its error code so the host can retry the authorized read stage.
            if cell_project::retry_immutable_session_read(
                &context,
                "verify scene author cursor",
                || async { self.port.author_cursor() },
            )
            .await?
                != cursor
            {
                return Err(Error::new(
                    Code::RevisionConflict,
                    "read scene projection",
                    "author cursor changed during Scene read",
                ));
            }
            let provenance = SceneSourceProvenance::Author {
                project_revision: document.project_revision,
                document_revision: document.document.revision,
                fingerprint: BlobId::for_bytes(&document.document.bytes),
                dirty: document.document.dirty,
                saved_revision: document.saved_revision,
                author_cursor: cursor,
            };
            Ok(SceneAuthorInput {
                document,
                provenance,
            })
        })
    }
    fn catalog(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<SceneProjectionCatalog, Error> {
        self.check_generation(project, revision)?;
        let records = self.port.current_catalog()?;
        if records.project_id != project {
            return Err(Error::new(
                Code::InvalidTarget,
                "read scene projection",
                "projection catalog project mismatch",
            ));
        }
        let catalog = SceneProjectionCatalog::from_project_records(records)?;
        self.check_generation(project, revision)?;
        Ok(catalog)
    }
    fn check_generation(&self, project: ProjectId, revision: ProjectRevision) -> Result<(), Error> {
        let current = self.port.current_explorer_snapshot()?;
        if current.project_id != project {
            return Err(invalid("Scene input project mismatch"));
        }
        if current.generation != revision.value() {
            return Err(Error::new(
                Code::RevisionConflict,
                "read scene projection",
                "Scene input revision changed",
            ));
        }
        Ok(())
    }
    fn read<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        role: &'a str,
        max_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            let source = editor_resources::project_read_port::ProjectResourceReadPort::new(
                self.port, revision,
            );
            let blob = editor_resources::read_port::read_exact(
                &source,
                editor_resources::read_port::ResourceReadRequest {
                    key: editor_resources::read_port::ResourceSourceKey {
                        project,
                        asset: view.asset,
                        revision: view.revision,
                    },
                    role: role.into(),
                    max_bytes,
                },
                context,
            )
            .await
            .map_err(editor_resources::into_project_error)?;
            Ok(SceneReadBlob {
                view,
                role: blob.role,
                blob: blob.blob,
                bytes: blob.bytes,
            })
        })
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "scene_read_port_tests.rs"]
mod tests;
