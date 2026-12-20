//! In-process evidence for the actual resource-exchange closure. No package decoder,
//! author bytes, execution grant or independent source authority lives here.
#![allow(dead_code)]
use super::*;
use cell_storage::OperationContext;
use db::{AssetId, AssetRecord, BlobId, ProjectId};
use std::collections::BTreeSet;

const OPERATION: &str = "verify resource package source";
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourcePackageSourcePolicy {
    ConfirmedAuthor,
    Saved,
}

/// Original authoritative Head and Session identity, never constructible from wire.
#[derive(Clone, Debug)]
pub struct ResourcePackageSourceHead {
    origin: SourceOrigin,
    project: ProjectId,
    revision: ProjectRevision,
    cursor: Option<ProjectEditCursor>,
    image: BlobId,
}

#[derive(Clone, Debug)]
enum SourceOrigin {
    Document {
        session: crate::ProjectEditSessionId,
        head: crate::document_storage::control::DocumentStorageHead,
    },
}

impl ResourcePackageSourceHead {
    pub(crate) fn document(
        project: ProjectId,
        revision: ProjectRevision,
        cursor: Option<ProjectEditCursor>,
        session: crate::ProjectEditSessionId,
        head: crate::document_storage::control::DocumentStorageHead,
        image: BlobId,
    ) -> Self {
        Self { project, revision, cursor, origin: SourceOrigin::Document { session, head }, image }
    }

    pub(crate) fn same_source(&self, other: &Self) -> bool {
        if self.project != other.project || self.revision != other.revision
            || self.cursor != other.cursor || self.image != other.image
        {
            return false;
        }
        match (&self.origin, &other.origin) {
            (
                SourceOrigin::Document { session: a, head: x },
                SourceOrigin::Document { session: b, head: y },
            ) => a == b && x == y,
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct ResourcePackageAssetSource {
    pub record: AssetRecord,
    pub author: bool,
    pub content: BlobId,
    pub bytes: u64,
    pub versions: Vec<ResourcePackageVersionSource>,
}
/// Exact bytes/pins used by the package; author/message/timestamps are not exported.
#[derive(Clone, Debug)]
pub(crate) struct ResourcePackageVersionSource {
    pub id: db::AssetRevisionId,
    pub asset: AssetId,
    pub blobs: Vec<db::BlobReference>,
}
impl ResourcePackageVersionSource {
    pub(crate) fn new(revision: &db::AssetRevision) -> Self {
        Self {
            id: revision.id,
            asset: revision.asset_id,
            blobs: revision.blobs.clone(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct ResourcePackageSourceEvidence {
    head: ResourcePackageSourceHead,
    policy: ResourcePackageSourcePolicy,
    assets: Vec<AssetId>,
    sources: Vec<ResourcePackageAssetSource>,
}
fn error(code: crate::ProjectSessionErrorCode, message: &str) -> crate::ProjectSessionPortError {
    crate::ProjectSessionPortError::new(code, OPERATION, message)
}
fn check(context: &OperationContext, bytes: u64) -> Result<(), crate::ProjectSessionPortError> {
    context
        .check(bytes)
        .map_err(|e| crate::session_port::storage_port_error(OPERATION, &e))
}
impl ResourcePackageSourceEvidence {
    pub(crate) fn new(
        head: ResourcePackageSourceHead,
        policy: ResourcePackageSourcePolicy,
        sources: Vec<ResourcePackageAssetSource>,
    ) -> Self {
        Self {
            assets: sources.iter().map(|s| s.record.id).collect(),
            head,
            policy,
            sources,
        }
    }
    pub fn project(&self) -> ProjectId {
        self.head.project
    }
    pub fn project_revision(&self) -> ProjectRevision {
        self.head.revision
    }
    pub fn author_cursor(&self) -> Option<ProjectEditCursor> {
        self.head.cursor
    }
    pub(crate) fn document_head_matches(&self, current: &ResourcePackageSourceHead) -> bool {
        current.same_source(&self.head)
    }

    pub fn assets(&self) -> &[AssetId] {
        &self.assets
    }
    pub fn policy(&self) -> ResourcePackageSourcePolicy {
        self.policy
    }
    /// Nonblocking provider guard for the original Host's final install point.
    /// Both policies keep the resource exchange's CURRENT metadata/selection contract.
    pub fn verify_current(
        &self,
        session: &dyn crate::ProjectSessionPort,
    ) -> Result<(), crate::ProjectSessionPortError> {
        session.verify_resource_package_source(self)
    }
    /// Recheck the original Head and actual content/pins after output staging,
    /// through existing authorized readers. No second export or closure expansion.
    pub async fn verify_fresh(
        &self,
        session: &dyn crate::ProjectSessionPort,
        context: &OperationContext,
    ) -> Result<(), crate::ProjectSessionPortError> {
        check(context, 0)?;
        self.verify_current(session)?;
        let current = session
            .capture_resource_package_source(
                self.project(),
                self.project_revision(),
                self.author_cursor(),
                context.clone(),
            )
            .await?;
        if !current.same_source(&self.head) {
            return Err(error(
                crate::ProjectSessionErrorCode::RevisionConflict,
                "original resource package Head changed",
            ));
        }
        let mut total = 0u64;
        let mut read_versions = BTreeSet::new();
        for source in &self.sources {
            if source.author {
                let read = session
                    .read_author_document(
                        crate::ProjectAuthorDocumentRequest {
                            project: self.project(),
                            asset: source.record.id,
                            expected_project_revision: self.project_revision(),
                            // This reader also validates saved/author relation
                            // descriptors cumulatively. Use the SAME bounded
                            // descriptor allowance as the original export, not
                            // the exact returned-body length. Identity/len/hash
                            // below still bind the original individual body.
                            max_bytes: crate::IMPORT_DESCRIPTOR_BYTES as u64,
                        },
                        context.clone(),
                    )
                    .await?;
                if read.asset != source.record.id
                    || read.project != self.project()
                    || read.project_revision != self.project_revision()
                    || read.document.bytes.len() as u64 != source.bytes
                    || BlobId::for_bytes(&read.document.bytes) != source.content
                {
                    return Err(error(
                        crate::ProjectSessionErrorCode::RevisionConflict,
                        "original author package content changed",
                    ));
                }
                total = total.checked_add(source.bytes).ok_or_else(|| {
                    error(
                        crate::ProjectSessionErrorCode::BudgetExceeded,
                        "package source verification budget",
                    )
                })?;
                check(context, total)?;
            }
            for version in &source.versions {
                for blob in &version.blobs {
                    // Every owner/pin/role was checked by verify_current. The CAS
                    // is content addressed, so shared immutable bytes need one
                    // physical read, matching the package's object budget.
                    if !read_versions.insert((blob.blob, blob.len)) {
                        continue;
                    }
                    total = total.checked_add(blob.len).ok_or_else(|| {
                        error(
                            crate::ProjectSessionErrorCode::BudgetExceeded,
                            "package source verification budget",
                        )
                    })?;
                    if total > crate::RESOURCE_PACKAGE_MAX_BYTES {
                        return Err(error(
                            crate::ProjectSessionErrorCode::BudgetExceeded,
                            "package source verification budget",
                        ));
                    }
                    check(context, total)?;
                    // A V3 paged document has an exact serialized Saved
                    // descriptor but no physical raw resource "content" role.
                    // Verify through the authorized descriptor reader instead
                    // of pretending it is a persisted raw blob.
                    if matches!(&self.head.origin, SourceOrigin::Document { .. })
                        && blob.role == "content"
                        && !crate::resource_package::is_opaque_package_kind(&source.record.kind)
                    {
                        let read = session.read_saved_author_document(
                            crate::ProjectSavedAuthorDocumentRequest {
                                project: self.project(),
                                asset: source.record.id,
                                revision: version.id,
                                expected_project_revision: self.project_revision(),
                                max_bytes: crate::IMPORT_DESCRIPTOR_BYTES as u64,
                            },
                            context.clone(),
                        ).await?;
                        if read.project != self.project()
                            || read.project_revision != self.project_revision()
                            || read.asset != source.record.id
                            || read.revision != version.id
                            || read.kind != source.record.kind
                            || read.hash != blob.blob
                            || read.bytes.len() as u64 != blob.len
                            || BlobId::for_bytes(&read.bytes) != blob.blob
                        {
                            return Err(error(
                                crate::ProjectSessionErrorCode::RevisionConflict,
                                "original exact Saved package descriptor changed",
                            ));
                        }
                        continue;
                    }
                    let read = session
                        .read_resource_package_blob(
                            crate::ProjectResourceBlobRequest {
                                project: self.project(),
                                asset: source.record.id,
                                revision: version.id,
                                role: blob.role.clone(),
                                max_bytes: blob.len.max(1),
                                expected_project_revision: Some(self.project_revision()),
                            },
                            context.clone(),
                        )
                        .await?;
                    if read.project != self.project()
                        || read.project_revision != self.project_revision()
                        || read.asset != source.record.id
                        || read.revision != version.id
                        || read.role != blob.role
                        || read.blob != blob.blob
                        || read.bytes.len() as u64 != blob.len
                        || BlobId::for_bytes(&read.bytes) != blob.blob
                    {
                        return Err(error(
                            crate::ProjectSessionErrorCode::RevisionConflict,
                            "original exact package block changed",
                        ));
                    }
                }
            }
        }
        check(context, total)?;
        let current = session
            .capture_resource_package_source(
                self.project(),
                self.project_revision(),
                self.author_cursor(),
                context.clone(),
            )
            .await?;
        if !current.same_source(&self.head) {
            return Err(error(
                crate::ProjectSessionErrorCode::RevisionConflict,
                "resource package Head changed during verification",
            ));
        }
        self.verify_current(session)
    }
}
