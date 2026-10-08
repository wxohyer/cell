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
    ProjectAuthorDocument, ProjectEditCursor, ProjectRevision, ProjectSessionErrorCode as Code,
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
use crate::material_source_proof::{
    HeaderBudget, MaterialReadKey, MetadataSize, authority_header, check_author_references,
    checkpoint, fail, published, resolve, strict, verify_reader_header,
};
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

impl MaterialReadKey for AuthorMaterialSourceKey {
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
