//! Sealed author-root metadata, independent of the old Texture pixel closure.
use crate::material_source_proof::{HeaderBudget, MaterialReadKey, authority_header, fail, strict};
use crate::{AuthorMaterialResourceSnapshot, AuthorMaterialSourceKey};
use cell_3d::asset::{AssetData, AssetDocument, MaterialAsset};
use cell_project::{
    ProjectEditCursor, ProjectRevision, ProjectSessionErrorCode as Code,
    ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use std::{collections::BTreeSet, sync::Arc};

/// Request concurrency key only. It is not a proof and has no invented closure digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorMaterialRootKey {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub author_cursor: Option<ProjectEditCursor>,
    pub asset: AssetId,
    pub author_revision: u64,
    pub author_fingerprint: BlobId,
    pub saved_revision: Option<AssetRevisionId>,
    pub dirty: bool,
}
impl MaterialReadKey for AuthorMaterialRootKey {
    fn source_project(&self) -> ProjectId {
        self.project
    }
    fn source_revision(&self) -> ProjectRevision {
        self.project_revision
    }
    fn source_cursor(&self) -> Option<ProjectEditCursor> {
        self.author_cursor
    }
}
impl AuthorMaterialSourceKey {
    pub fn root_key(&self) -> AuthorMaterialRootKey {
        AuthorMaterialRootKey {
            project: self.project,
            project_revision: self.project_revision,
            author_cursor: self.author_cursor,
            asset: self.asset,
            author_revision: self.author_revision,
            author_fingerprint: self.author_fingerprint,
            saved_revision: self.saved_revision,
            dirty: self.dirty,
        }
    }
}

/// Only the authority factory or a real sealed complete Author proof creates anchors.
/// No JSON, WorkingCopy, private saved revision or author history is retained.
/// ```compile_fail
/// use scene_editor::AuthorMaterialAnchor;
/// let fake = AuthorMaterialAnchor {};
/// ```
#[derive(Debug)]
pub struct AuthorMaterialAnchor {
    key: AuthorMaterialRootKey,
    material: Arc<MaterialAsset>,
}
impl AuthorMaterialAnchor {
    pub fn key(&self) -> &AuthorMaterialRootKey {
        &self.key
    }
    pub fn material(&self) -> &Arc<MaterialAsset> {
        &self.material
    }
    /// Read only the actual author root. Bad, large or inaccessible old Texture
    /// payloads do not prevent editing/previewing a repaired candidate definition.
    pub async fn load(
        authority: &dyn ProjectSessionQueryPort,
        expected: AuthorMaterialRootKey,
        context: OperationContext,
    ) -> Result<Arc<Self>, Error> {
        let limit = context
            .byte_budget
            .unwrap_or(8 * 1024 * 1024)
            .min(8 * 1024 * 1024);
        let mut budget = HeaderBudget(limit, limit);
        let material = read_root(authority, &expected, &context, &mut budget).await?;
        // Re-read under the original key after decoding, including physical Head
        // verification performed by the actual Project author-read endpoint.
        read_root(authority, &expected, &context, &mut budget).await?;
        strict(
            authority,
            &expected,
            &BTreeSet::from([expected.asset]),
            &context,
        )?;
        Ok(Arc::new(Self {
            key: expected,
            material: Arc::new(material),
        }))
    }
    pub async fn reauthorize(
        &self,
        authority: &dyn ProjectSessionQueryPort,
        context: OperationContext,
    ) -> Result<(), Error> {
        let limit = context
            .byte_budget
            .unwrap_or(8 * 1024 * 1024)
            .min(8 * 1024 * 1024);
        let mut budget = HeaderBudget(limit, limit);
        self.reauthorize_budgeted(authority, &context, &mut budget)
            .await
    }
    pub(crate) async fn reauthorize_budgeted(
        &self,
        authority: &dyn ProjectSessionQueryPort,
        context: &OperationContext,
        budget: &mut HeaderBudget,
    ) -> Result<(), Error> {
        let material = read_root(authority, &self.key, context, budget).await?;
        if &material != self.material.as_ref() {
            return Err(fail(Code::RevisionConflict, "author root metadata changed"));
        }
        strict(
            authority,
            &self.key,
            &BTreeSet::from([self.key.asset]),
            context,
        )
    }
}
impl AuthorMaterialResourceSnapshot {
    /// A true complete proof already verified this metadata. Derivation performs
    /// no IO and does not renew permissions; the Host keeps its source/lease guard.
    pub fn anchor(&self) -> Arc<AuthorMaterialAnchor> {
        Arc::new(AuthorMaterialAnchor {
            key: self.key().root_key(),
            material: self.material().clone(),
        })
    }
}
async fn read_root(
    authority: &dyn ProjectSessionQueryPort,
    key: &AuthorMaterialRootKey,
    context: &OperationContext,
    budget: &mut HeaderBudget,
) -> Result<MaterialAsset, Error> {
    let (bytes, source, author) = authority_header(
        authority,
        key.asset,
        &AssetKind::Material,
        None,
        key,
        context,
        budget,
    )
    .await?;
    let author = author.ok_or_else(|| {
        fail(
            Code::InvalidTarget,
            "Material anchor needs actual author source",
        )
    })?;
    if author.document.revision != key.author_revision
        || author.saved_revision != key.saved_revision
        || author.document.dirty != key.dirty
        || source.content_hash() != key.author_fingerprint
    {
        return Err(fail(
            Code::RevisionConflict,
            "Material root identity/fingerprint differs from frozen author baseline",
        ));
    }
    let AssetData::Material(material) = AssetDocument::decode(&bytes)
        .map_err(|e| fail(Code::InvalidRequest, e.to_string()))?
        .data
    else {
        return Err(fail(
            Code::InvalidTarget,
            "Material anchor requires Material metadata",
        ));
    };
    Ok(material)
}
