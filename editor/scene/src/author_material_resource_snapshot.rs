//! Sealed, current author Material projections. A Host reader is not an authority proof.
use crate::{
    AssetResourceSnapshot, SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob,
    SceneSnapshotReadPort, SceneSnapshotRequest, SceneSourceProvenance,
};
use cell_3d::{
    asset::{AssetDocument, AssetRef, MaterialAsset},
    projection::ResourceVersion,
};
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectEditCursor,
    ProjectResourceBlobRequest, ProjectRevision, ProjectSessionErrorCode as Code,
    ProjectSessionFuture, ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const DESCRIPTORS: u64 = 8 * 1024 * 1024;
const PAYLOADS: u64 = 64 * 1024 * 1024;
fn fail(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, "authorize Material resource snapshot", message)
}
fn checkpoint(context: &OperationContext) -> Result<(), Error> {
    context
        .check(0)
        .map_err(|e| fail(Code::Cancelled, e.to_string()))
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorMaterialSourceKey {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub author_cursor: Option<ProjectEditCursor>,
    pub asset: AssetId,
    pub author_revision: u64,
    pub author_fingerprint: BlobId,
    pub closure_fingerprint: BlobId,
    pub saved_revision: Option<AssetRevisionId>,
    pub dirty: bool,
}

/// Only the asynchronous authority-checking factory constructs this value. It retains
/// decoded metadata, sealed CPU resources and fingerprints, never an author JSON body.
///
/// ```compile_fail
/// use scene_editor::AuthorMaterialResourceSnapshot;
/// let fake = AuthorMaterialResourceSnapshot {};
/// ```
#[derive(Clone, Debug)]
pub struct AuthorMaterialResourceSnapshot {
    key: AuthorMaterialSourceKey,
    resources: Arc<AssetResourceSnapshot>,
    sources: BTreeMap<ResourceVersion, SceneSourceProvenance>,
    descriptor_limit: u64,
    author_limit: u64,
}
impl AuthorMaterialResourceSnapshot {
    pub fn key(&self) -> &AuthorMaterialSourceKey {
        &self.key
    }
    /// Root may be a private view version; it is not a saved AssetRevision.
    /// Resource statistics describe the reused decoder, not all authority verification reads.
    pub fn resources(&self) -> &Arc<AssetResourceSnapshot> {
        &self.resources
    }
    pub fn material(&self) -> &Arc<MaterialAsset> {
        &self.resources.materials[&self.resources.root]
    }
    pub fn sources(&self) -> &BTreeMap<ResourceVersion, SceneSourceProvenance> {
        &self.sources
    }
    pub fn resolve_texture(&self, reference: AssetRef) -> Option<ResourceVersion> {
        self.resources.texture_version(reference)
    }

    /// Use the current authorized Project session, including on warm-cache reuse.
    pub async fn reauthorize(
        &self,
        authority: &dyn ProjectSessionQueryPort,
        context: OperationContext,
    ) -> Result<(), Error> {
        let mut budget = HeaderBudget(self.descriptor_limit, self.author_limit);
        let assets = self
            .sources
            .keys()
            .map(|v| v.asset)
            .collect::<BTreeSet<_>>();
        strict(authority, &self.key, &assets, &context)?;
        for (view, source) in &self.sources {
            let kind = if view.asset == self.key.asset {
                AssetKind::Material
            } else {
                AssetKind::Texture
            };
            let (bytes, actual, _) = authority_header(
                authority,
                view.asset,
                &kind,
                published(source),
                &self.key,
                &context,
                &mut budget,
            )
            .await?;
            if &actual != source || BlobId::for_bytes(&bytes) != source.content_hash() {
                return Err(fail(
                    Code::RevisionConflict,
                    "author dependency changed after preparation",
                ));
            }
        }
        strict(authority, &self.key, &assets, &context)
    }

    /// Verify a Host projection against real Project authority, then reuse the existing
    /// graph decoder. Neither caller-supplied IDs nor a reader's provenance grant proof.
    pub async fn load_with_reader(
        authority: &dyn ProjectSessionQueryPort,
        reader: &dyn SceneSnapshotReadPort,
        material: AssetId,
        request: SceneSnapshotRequest,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<Arc<Self>, Error> {
        let limits = request.limits;
        if limits.max_descriptor_bytes == 0
            || limits.max_descriptor_bytes > DESCRIPTORS
            || limits.max_author_bytes == 0
            || limits.max_author_bytes > DESCRIPTORS
            || limits.max_resource_bytes == 0
            || limits.max_resource_bytes > PAYLOADS
            || limits.max_resources == 0
            || limits.max_resources > 128
            || limits.max_blocks == 0
            || limits.max_blocks > 256
        {
            return Err(fail(
                Code::BudgetExceeded,
                "author Material preview limits exceed bounds",
            ));
        }
        let context = &request.context;
        checkpoint(context)?;
        let cursor = authority.author_cursor()?;
        let mut budget = HeaderBudget(limits.max_descriptor_bytes, limits.max_author_bytes);
        let mut key = AuthorMaterialSourceKey {
            project: request.project,
            project_revision: request.revision,
            author_cursor: cursor,
            asset: material,
            author_revision: 0,
            author_fingerprint: BlobId::for_bytes(&[]),
            closure_fingerprint: BlobId::for_bytes(&[]),
            saved_revision: None,
            dirty: false,
        };
        strict(authority, &key, &BTreeSet::from([material]), context)?;
        let (root_bytes, root_source, root_author) = authority_header(
            authority,
            material,
            &AssetKind::Material,
            None,
            &key,
            context,
            &mut budget,
        )
        .await?;
        let root_author = root_author.expect("floating root is an author query");
        key.author_revision = root_author.document.revision;
        key.author_fingerprint = root_source.content_hash();
        key.saved_revision = root_author.saved_revision;
        key.dirty = root_author.document.dirty;
        let root_doc = AssetDocument::decode(&root_bytes)
            .map_err(|e| fail(Code::InvalidRequest, e.to_string()))?;
        let references = root_doc.references();
        check_author_references(&root_author, &root_doc)?;
        let catalog = reader
            .catalog_async(key.project, key.project_revision, context.clone())
            .await?;
        if catalog.records.assets.len() > limits.max_resources
            || catalog.records.revisions.len() > limits.max_resources
            || catalog.provenance.len() > limits.max_resources
        {
            return Err(fail(
                Code::BudgetExceeded,
                "Host projection exceeds resource limit",
            ));
        }
        // Bound variable-length Host metadata before the decoder clones the projection.
        // Counting serialization writes no temporary JSON allocation.
        let mut size = MetadataSize {
            bytes: 0,
            limit: budget.0,
        };
        serde_json::to_writer(&mut size, &catalog.records).map_err(|_| {
            fail(
                Code::BudgetExceeded,
                "Host projection metadata exceeds descriptor budget",
            )
        })?;
        budget.charge(size.bytes)?;
        catalog.validate_at(key.project, key.project_revision)?;
        let root = resolve(
            &catalog,
            AssetRef {
                asset: material,
                revision: None,
            },
            &AssetKind::Material,
        )?;
        let mut headers = BTreeMap::new();
        let mut sources = BTreeMap::new();
        verify_reader_header(
            reader,
            &catalog,
            root,
            &root_source,
            &root_bytes,
            &key,
            context,
            &mut budget,
        )
        .await?;
        headers.insert(root, root_bytes);
        sources.insert(root, root_source);
        for (reference, kind) in references {
            if kind != AssetKind::Texture {
                return Err(fail(
                    Code::InvalidTarget,
                    "Material preview dependency must be Texture",
                ));
            }
            let view = resolve(&catalog, reference, &kind)?;
            if sources.contains_key(&view) {
                continue;
            }
            let (bytes, source, author) = authority_header(
                authority,
                reference.asset,
                &kind,
                reference.revision,
                &key,
                context,
                &mut budget,
            )
            .await?;
            if let Some(author) = &author {
                let doc = AssetDocument::decode(&bytes)
                    .map_err(|e| fail(Code::InvalidRequest, e.to_string()))?;
                check_author_references(author, &doc)?;
            }
            verify_reader_header(
                reader,
                &catalog,
                view,
                &source,
                &bytes,
                &key,
                context,
                &mut budget,
            )
            .await?;
            headers.insert(view, bytes);
            sources.insert(view, source);
        }
        // Closed Material graphs contain exactly root + referenced Texture views.
        // Extra maps must not be smuggled into the formal source owner's provenance.
        if sources.len() != catalog.provenance.len() {
            return Err(fail(
                Code::InvalidTarget,
                "Host projection contains unrelated sources",
            ));
        }
        let assets = sources.keys().map(|v| v.asset).collect::<BTreeSet<_>>();
        strict(authority, &key, &assets, context)?;
        let verified = VerifiedReader {
            authority,
            payload: reader,
            key: &key,
            catalog,
            root_author,
            headers,
            assets: &assets,
        };
        let mut decode_request = request.clone();
        decode_request.limits.max_descriptor_bytes = budget.0;
        let resources = AssetResourceSnapshot::load_with_reader(
            &verified,
            root,
            AssetKind::Material,
            decode_request,
            None,
            cell_3d::display::ResourceDemand::FULL,
            cache,
        )
        .await?;
        budget.charge(resources.stats.descriptor_bytes_read)?;
        // Strong final authority check, separate from the Host reader's generation policy.
        let (bytes, final_source, _) = authority_header(
            authority,
            material,
            &AssetKind::Material,
            None,
            &key,
            context,
            &mut budget,
        )
        .await?;
        if final_source != sources[&root] || BlobId::for_bytes(&bytes) != key.author_fingerprint {
            return Err(fail(
                Code::RevisionConflict,
                "Material author changed during payload preparation",
            ));
        }
        strict(authority, &key, &assets, context)?;
        let identity: Vec<_> = sources
            .iter()
            .map(|(view, source)| {
                serde_json::json!({
                    "asset":view.asset,"view":view.revision,"hash":source.content_hash(),
                })
            })
            .collect();
        key.closure_fingerprint = BlobId::for_bytes(
            &serde_json::to_vec(&identity).map_err(|e| fail(Code::Internal, e.to_string()))?,
        );
        Ok(Arc::new(Self {
            key,
            resources: Arc::new(resources),
            sources,
            descriptor_limit: limits.max_descriptor_bytes,
            author_limit: limits.max_author_bytes,
        }))
    }
}

fn published(source: &SceneSourceProvenance) -> Option<AssetRevisionId> {
    match source {
        SceneSourceProvenance::Published { revision, .. } => Some(*revision),
        _ => None,
    }
}
struct HeaderBudget(u64, u64);
struct MetadataSize {
    bytes: u64,
    limit: u64,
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
    fn limit(&self, context: &OperationContext) -> Result<u64, Error> {
        let value = self.0.min(context.byte_budget.unwrap_or(self.0));
        if value == 0 {
            return Err(fail(
                Code::BudgetExceeded,
                "author descriptor budget exhausted",
            ));
        }
        Ok(value)
    }
    fn charge(&mut self, bytes: u64) -> Result<(), Error> {
        self.0 = self
            .0
            .checked_sub(bytes)
            .ok_or_else(|| fail(Code::BudgetExceeded, "author descriptor budget exhausted"))?;
        Ok(())
    }
}
fn strict(
    authority: &dyn ProjectSessionQueryPort,
    key: &AuthorMaterialSourceKey,
    assets: &BTreeSet<AssetId>,
    context: &OperationContext,
) -> Result<(), Error> {
    checkpoint(context)?;
    if authority.manifest().project_id != key.project {
        return Err(fail(
            Code::InvalidTarget,
            "author Material session project differs",
        ));
    }
    let current = authority.current_explorer_snapshot()?;
    if current.project_id != key.project
        || current.generation != key.project_revision.value()
        || authority.author_cursor()? != key.author_cursor
    {
        return Err(fail(
            Code::RevisionConflict,
            "author Material PR/cursor is no longer current",
        ));
    }
    authority.authorize_asset_views(
        key.project,
        &assets.iter().copied().collect::<Vec<_>>(),
        key.project_revision,
    )?;
    checkpoint(context)
}
fn resolve(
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
fn check_author_references(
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
async fn authority_header(
    authority: &dyn ProjectSessionQueryPort,
    asset: AssetId,
    kind: &AssetKind,
    pin: Option<AssetRevisionId>,
    key: &AuthorMaterialSourceKey,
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
        .read_asset_metadata(key.project, asset, key.project_revision)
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
                    project: key.project,
                    asset,
                    revision,
                    role: "content".into(),
                    max_bytes: max,
                    expected_project_revision: Some(key.project_revision),
                },
                context.clone(),
            )
            .await?;
        if blob.project != key.project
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
                    project: key.project,
                    asset,
                    expected_project_revision: key.project_revision,
                    max_bytes: max,
                },
                context.clone(),
            )
            .await?;
        if author.project != key.project
            || author.asset != asset
            || author.project_revision != key.project_revision
            || author.document.domain != "cell.resource3d"
            || author.saved_revision != metadata.saved_revision
        {
            return Err(fail(
                Code::InvalidTarget,
                "author source response identity/domain mismatch",
            ));
        }
        let source = SceneSourceProvenance::Author {
            project_revision: key.project_revision,
            document_revision: author.document.revision,
            fingerprint: BlobId::for_bytes(&author.document.bytes),
            dirty: author.document.dirty,
            saved_revision: author.saved_revision,
            author_cursor: key.author_cursor,
        };
        (author.document.bytes.clone(), source, Some(author))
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
async fn verify_reader_header(
    reader: &dyn SceneSnapshotReadPort,
    catalog: &SceneProjectionCatalog,
    view: ResourceVersion,
    source: &SceneSourceProvenance,
    bytes: &[u8],
    key: &AuthorMaterialSourceKey,
    context: &OperationContext,
    budget: &mut HeaderBudget,
) -> Result<(), Error> {
    if catalog.provenance.get(&view) != Some(source) {
        return Err(fail(
            Code::InvalidTarget,
            "Host provenance differs from Project authority",
        ));
    }
    let found = reader
        .read(
            key.project,
            view,
            "content",
            budget.limit(context)?,
            key.project_revision,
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

/// Pins the already-authorized descriptors during decode. Payloads still use the Host's
/// exact role reader and the existing decoder's length/digest/format verification.
struct VerifiedReader<'a> {
    authority: &'a dyn ProjectSessionQueryPort,
    payload: &'a dyn SceneSnapshotReadPort,
    key: &'a AuthorMaterialSourceKey,
    catalog: SceneProjectionCatalog,
    root_author: ProjectAuthorDocument,
    headers: BTreeMap<ResourceVersion, Arc<Vec<u8>>>,
    assets: &'a BTreeSet<AssetId>,
}
impl SceneSnapshotReadPort for VerifiedReader<'_> {
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            self.check_generation(project, revision)?;
            checkpoint(&context)?;
            if asset != self.key.asset || self.root_author.document.bytes.len() as u64 > max_bytes {
                return Err(fail(Code::InvalidTarget, "verified author request differs"));
            }
            let root = resolve(
                &self.catalog,
                AssetRef {
                    asset,
                    revision: None,
                },
                &AssetKind::Material,
            )?;
            Ok(SceneAuthorInput {
                document: self.root_author.clone(),
                provenance: self.catalog.provenance[&root].clone(),
            })
        })
    }
    fn catalog(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<SceneProjectionCatalog, Error> {
        self.check_generation(project, revision)?;
        Ok(self.catalog.clone())
    }
    fn check_generation(&self, project: ProjectId, revision: ProjectRevision) -> Result<(), Error> {
        if project != self.key.project || revision != self.key.project_revision {
            return Err(fail(
                Code::InvalidTarget,
                "verified projection request differs",
            ));
        }
        strict(
            self.authority,
            self.key,
            self.assets,
            &OperationContext::default(),
        )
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
            self.check_generation(project, revision)?;
            checkpoint(&context)?;
            let bytes = self
                .headers
                .get(&view)
                .ok_or_else(|| fail(Code::InvalidTarget, "unqualified projection view"))?;
            let result = if role == "content" {
                if bytes.len() as u64 > max_bytes {
                    return Err(fail(Code::BudgetExceeded, "verified header budget"));
                }
                SceneReadBlob {
                    view,
                    role: role.into(),
                    blob: BlobId::for_bytes(bytes),
                    bytes: bytes.as_ref().clone(),
                }
            } else {
                self.payload
                    .read(project, view, role, max_bytes, revision, context.clone())
                    .await?
            };
            strict(self.authority, self.key, self.assets, &context)?;
            Ok(result)
        })
    }
}

#[cfg(test)]
#[path = "author_material_resource_snapshot_tests.rs"]
mod tests;
