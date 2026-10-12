//! Shared authority checks for sealed Material roots and exact Texture sources.
//! Private view identities stay at the reader/cache boundary, never Project IO.
use crate::{SceneProjectionCatalog, SceneSnapshotReadPort, SceneSourceProvenance};
use cell_3d::{
    asset::{AssetDocument, AssetRef},
    projection::ResourceVersion,
};
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectEditCursor,
    ProjectResourceBlobRequest, ProjectRevision, ProjectSessionErrorCode as Code,
    ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use std::{collections::BTreeSet, sync::Arc};
pub(crate) trait MaterialReadKey {
    fn source_project(&self) -> ProjectId;
    fn source_revision(&self) -> ProjectRevision;
    fn source_cursor(&self) -> Option<ProjectEditCursor>;
}
pub(crate) fn fail(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, "authorize Material resource snapshot", message)
}
pub(crate) fn checkpoint(context: &OperationContext) -> Result<(), Error> {
    context.check(0).map_err(|e| {
        fail(
            if matches!(e, cell_storage::StorageError::Cancelled) {
                Code::Cancelled
            } else {
                Code::BudgetExceeded
            },
            e.to_string(),
        )
    })
}
pub(crate) fn published(source: &SceneSourceProvenance) -> Option<AssetRevisionId> {
    match source {
        SceneSourceProvenance::Published { revision, .. } => Some(*revision),
        _ => None,
    }
}
pub(crate) struct HeaderBudget(pub(crate) u64, pub(crate) u64);
pub(crate) struct MetadataSize {
    pub(crate) bytes: u64,
    pub(crate) limit: u64,
}
impl std::io::Write for MetadataSize {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.bytes = self
            .bytes
            .checked_add(bytes.len() as u64)
            .filter(|size| *size <= self.limit)
            .ok_or_else(|| std::io::Error::other("projection metadata budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl HeaderBudget {
    pub(crate) fn limit(&self, context: &OperationContext) -> Result<u64, Error> {
        let value = self.0.min(context.byte_budget.unwrap_or(self.0));
        if value == 0 {
            return Err(fail(
                Code::BudgetExceeded,
                "author descriptor budget exhausted",
            ));
        }
        Ok(value)
    }
    pub(crate) fn charge(&mut self, bytes: u64) -> Result<(), Error> {
        self.0 = self
            .0
            .checked_sub(bytes)
            .ok_or_else(|| fail(Code::BudgetExceeded, "author descriptor budget exhausted"))?;
        Ok(())
    }
}
pub(crate) fn strict(
    authority: &dyn ProjectSessionQueryPort,
    key: &impl MaterialReadKey,
    assets: &BTreeSet<AssetId>,
    context: &OperationContext,
) -> Result<(), Error> {
    checkpoint(context)?;
    if authority.manifest().project_id != key.source_project() {
        return Err(fail(
            Code::InvalidTarget,
            "author Material session project differs",
        ));
    }
    let current = authority.current_explorer_snapshot()?;
    if current.project_id != key.source_project()
        || current.generation != key.source_revision().value()
        || authority.author_cursor()? != key.source_cursor()
    {
        return Err(fail(
            Code::RevisionConflict,
            "author Material PR/cursor is no longer current",
        ));
    }
    authority.authorize_asset_views(
        key.source_project(),
        &assets.iter().copied().collect::<Vec<_>>(),
        key.source_revision(),
    )?;
    checkpoint(context)
}
pub(crate) fn resolve(
    catalog: &SceneProjectionCatalog,
    reference: AssetRef,
    kind: &AssetKind,
) -> Result<ResourceVersion, Error> {
    let asset = catalog
        .assets
        .get(&reference.asset)
        .filter(|a| a.id == reference.asset && &a.kind == kind)
        .ok_or_else(|| {
            fail(
                Code::InvalidTarget,
                "Host projection asset identity/kind mismatch",
            )
        })?;
    let revision = reference
        .revision
        .or(asset.current_revision)
        .ok_or_else(|| {
            fail(
                Code::InvalidTarget,
                "Host projection has no current author view",
            )
        })?;
    if catalog
        .revisions
        .get(&revision)
        .is_none_or(|r| r.id != revision || r.asset_id != reference.asset)
    {
        return Err(fail(
            Code::InvalidTarget,
            "Host projection revision owner mismatch",
        ));
    }
    Ok(ResourceVersion {
        asset: reference.asset,
        revision,
    })
}
pub(crate) fn check_author_references(
    author: &ProjectAuthorDocument,
    doc: &AssetDocument,
) -> Result<(), Error> {
    let expected = doc
        .references()
        .into_iter()
        .map(|(r, k)| (r.asset, r.revision, k))
        .collect::<Vec<_>>();
    if author.references.iter().any(|r| {
        r.expected_kind.is_none()
            || !expected.iter().any(|(id, pin, k)| {
                *id == r.asset && *pin == r.pinned_revision && Some(k) == r.expected_kind.as_ref()
            })
    }) || expected.iter().any(|(id, pin, k)| {
        !author.references.iter().any(|r| {
            r.asset == *id && r.pinned_revision == *pin && r.expected_kind.as_ref() == Some(k)
        })
    }) {
        return Err(fail(
            Code::InvalidTarget,
            "author references disagree with typed descriptor",
        ));
    }
    Ok(())
}
pub(crate) async fn authority_header(
    authority: &dyn ProjectSessionQueryPort,
    asset: AssetId,
    kind: &AssetKind,
    pin: Option<AssetRevisionId>,
    key: &impl MaterialReadKey,
    context: &OperationContext,
    budget: &mut HeaderBudget,
) -> Result<
    (
        Arc<Vec<u8>>,
        SceneSourceProvenance,
        Option<ProjectAuthorDocument>,
    ),
    Error,
> {
    strict(authority, key, &BTreeSet::from([asset]), context)?;
    let metadata = authority
        .read_asset_metadata(key.source_project(), asset, key.source_revision())
        .await?;
    if metadata.asset != asset || &metadata.kind != kind {
        return Err(fail(
            Code::InvalidTarget,
            "authority asset identity/kind differs",
        ));
    }
    let max = if pin.is_none() {
        budget.limit(context)?.min(budget.1)
    } else {
        budget.limit(context)?
    };
    let (bytes, provenance, author) = if let Some(revision) = pin {
        let blob = authority
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project: key.source_project(),
                    asset,
                    revision,
                    role: "content".into(),
                    max_bytes: max,
                    expected_project_revision: Some(key.source_revision()),
                },
                context.clone(),
            )
            .await?;
        if blob.project != key.source_project()
            || blob.asset != asset
            || blob.revision != revision
            || blob.role != "content"
            || BlobId::for_bytes(&blob.bytes) != blob.blob
        {
            return Err(fail(
                Code::InvalidTarget,
                "published source response identity/hash mismatch",
            ));
        }
        (
            Arc::new(blob.bytes),
            SceneSourceProvenance::Published {
                revision,
                content_hash: blob.blob,
            },
            None,
        )
    } else {
        let author = authority
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: key.source_project(),
                    asset,
                    expected_project_revision: key.source_revision(),
                    max_bytes: max,
                },
                context.clone(),
            )
            .await?;
        if author.project != key.source_project()
            || author.asset != asset
            || author.project_revision != key.source_revision()
            || author.document.domain != "cell.resource3d"
            || author.saved_revision != metadata.saved_revision
        {
            return Err(fail(
                Code::InvalidTarget,
                "author source response identity/domain mismatch",
            ));
        }
        let source = SceneSourceProvenance::Author {
            project_revision: key.source_revision(),
            document_revision: author.document.revision,
            fingerprint: BlobId::for_bytes(&author.document.bytes),
            dirty: author.document.dirty,
            saved_revision: author.saved_revision,
            author_cursor: key.source_cursor(),
        };
        (
            Arc::new(author.document.bytes.as_ref().clone()),
            source,
            Some(author),
        )
    };
    budget.charge(bytes.len() as u64)?;
    let doc =
        AssetDocument::decode(&bytes).map_err(|e| fail(Code::InvalidRequest, e.to_string()))?;
    if &doc.kind() != kind {
        return Err(fail(
            Code::InvalidTarget,
            "authority descriptor kind mismatch",
        ));
    }
    if let Some(author) = &author {
        check_author_references(author, &doc)?;
    }
    strict(authority, key, &BTreeSet::from([asset]), context)?;
    Ok((bytes, provenance, author))
}
pub(crate) async fn verify_reader_header(
    reader: &dyn SceneSnapshotReadPort,
    catalog: &SceneProjectionCatalog,
    descriptor: (ResourceVersion, &SceneSourceProvenance, &[u8]),
    key: &impl MaterialReadKey,
    context: &OperationContext,
    budget: &mut HeaderBudget,
) -> Result<(), Error> {
    let (view, source, bytes) = descriptor;
    if catalog.provenance.get(&view) != Some(source) {
        return Err(fail(
            Code::InvalidTarget,
            "Host provenance differs from Project authority",
        ));
    }
    let found = reader
        .read(
            key.source_project(),
            view,
            "content",
            budget.limit(context)?,
            key.source_revision(),
            context.clone(),
        )
        .await?;
    budget.charge(found.bytes.len() as u64)?;
    if found.view != view
        || found.role != "content"
        || found.blob != source.content_hash()
        || found.bytes != bytes
        || BlobId::for_bytes(&found.bytes) != found.blob
    {
        return Err(fail(
            Code::InvalidTarget,
            "Host descriptor differs from Project authority",
        ));
    }
    Ok(())
}
