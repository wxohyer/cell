//! Sealed Texture dependencies for disposable Material definitions. No draft root
//! is sent to Project or relabelled as a Saved/Author Material document.
use crate::material_source_proof::{
    HeaderBudget, MetadataSize, authority_header, checkpoint, fail, resolve, strict,
    verify_reader_header,
};
use crate::{
    AssetResourceSnapshot, AuthorMaterialAnchor, AuthorMaterialResourceSnapshot,
    AuthorMaterialRootKey, SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob,
    SceneSnapshotReadPort, SceneSnapshotRequest, SceneSourceProvenance,
};
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_project::{
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionFuture,
    ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};

type ReferenceKey = (AssetId, Option<AssetRevisionId>);
fn reference_key(reference: AssetRef) -> ReferenceKey {
    (reference.asset, reference.revision)
}
const DESCRIPTORS: u64 = 8 * 1024 * 1024;
const RAW: u64 = 64 * 1024 * 1024;

/// Each full asset+pin reference resolves to an independently frozen Texture-root
/// reader. A reader is transport, never proof; the factory checks actual Project
/// descriptors, provenance and published payload ownership before canonical decode.
pub trait MaterialDraftTextureReaders {
    fn reader(&self, reference: AssetRef) -> Option<&dyn SceneSnapshotReadPort>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialDraftTextureSource {
    pub reference: AssetRef,
    pub view: ResourceVersion,
    pub provenance: SceneSourceProvenance,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialDraftDependencyStats {
    pub descriptor_bytes_read: u64,
    pub unique_raw_bytes: u64,
    pub decoded_bytes: u64,
    pub payload_bytes_read: u64,
}
#[derive(Debug)]
struct TextureProof {
    source: MaterialDraftTextureSource,
    snapshot: Arc<AssetResourceSnapshot>,
    texture: Arc<TextureAsset>,
    mips: Arc<VerifiedTextureMips>,
}
/// Only the authority-checking factory or an already sealed complete proof may
/// construct this result. Private views are cache identities, not saved versions.
/// ```compile_fail
/// use scene_editor::MaterialDraftDependencies;
/// let fake = MaterialDraftDependencies {};
/// ```
#[derive(Debug)]
pub struct MaterialDraftDependencies {
    root: AuthorMaterialRootKey,
    anchor: Weak<AuthorMaterialAnchor>,
    author_owner: Option<Weak<AuthorMaterialResourceSnapshot>>,
    textures: BTreeMap<ReferenceKey, Arc<TextureProof>>,
    stats: MaterialDraftDependencyStats,
}
impl MaterialDraftDependencies {
    pub fn root_key(&self) -> &AuthorMaterialRootKey {
        &self.root
    }
    pub fn sources(&self) -> impl Iterator<Item = &MaterialDraftTextureSource> {
        self.textures.values().map(|proof| &proof.source)
    }
    pub fn stats(&self) -> &MaterialDraftDependencyStats {
        &self.stats
    }
    pub fn resolve_texture(&self, reference: AssetRef) -> Option<ResourceVersion> {
        self.textures
            .get(&reference_key(reference))
            .map(|proof| proof.source.view)
    }
    pub fn texture(&self, view: ResourceVersion) -> Option<&TextureAsset> {
        self.textures
            .values()
            .find(|proof| proof.source.view == view)
            .map(|proof| proof.texture.as_ref())
    }
    pub fn decoded_mips(&self, view: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.textures
            .values()
            .find(|proof| proof.source.view == view)
            .map(|proof| proof.mips.clone())
    }
    pub fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        self.textures
            .values()
            .filter(|proof| proof.texture.blocks.contains(block))
            .find_map(|proof| proof.snapshot.blocks.get(&block.blob))
            .map(AsRef::as_ref)
    }

    /// Cheap owner/key check, with no reads or descriptor/pixel hashing. The Host
    /// separately binds this proof to its live view lease and request generation.
    pub fn validate_owner(&self, anchor: &Arc<AuthorMaterialAnchor>) -> Result<(), Error> {
        if self.root != *anchor.key()
            || !self.anchor.ptr_eq(&Arc::downgrade(anchor))
            || self.anchor.upgrade().is_none()
            || self
                .author_owner
                .as_ref()
                .is_some_and(|owner| owner.upgrade().is_none())
        {
            return Err(fail(
                Code::RevisionConflict,
                "Draft dependency whole source owner changed",
            ));
        }
        Ok(())
    }
    /// Synchronous current permission/PR/cursor guard. This is not a renewal of
    /// physical Head evidence; reauthorize performs the actual bounded reads.
    pub fn check_current(
        &self,
        authority: &dyn ProjectSessionQueryPort,
        anchor: &Arc<AuthorMaterialAnchor>,
        context: &OperationContext,
    ) -> Result<(), Error> {
        self.validate_owner(anchor)?;
        strict(authority, &self.root, &self.assets(), context)
    }
    fn assets(&self) -> BTreeSet<AssetId> {
        self.textures
            .keys()
            .map(|(asset, _)| *asset)
            .chain([self.root.asset])
            .collect()
    }
    pub async fn reauthorize(
        &self,
        authority: &dyn ProjectSessionQueryPort,
        anchor: &Arc<AuthorMaterialAnchor>,
        context: OperationContext,
    ) -> Result<(), Error> {
        self.check_current(authority, anchor, &context)?;
        let limit = context.byte_budget.unwrap_or(DESCRIPTORS).min(DESCRIPTORS);
        let mut budget = HeaderBudget(limit, limit);
        anchor
            .reauthorize_budgeted(authority, &context, &mut budget)
            .await?;
        for proof in self.textures.values() {
            let (_, source, _) = authority_header(
                authority,
                proof.source.reference.asset,
                &AssetKind::Texture,
                proof.source.reference.revision,
                &self.root,
                &context,
                &mut budget,
            )
            .await?;
            if source != proof.source.provenance {
                return Err(fail(Code::RevisionConflict, "Draft Texture source changed"));
            }
        }
        anchor
            .reauthorize_budgeted(authority, &context, &mut budget)
            .await?;
        self.check_current(authority, anchor, &context)
    }
    /// Metadata-only derivation from a real complete Author closure. No IO or
    /// pixel decoding; the caller keeps the existing permission/lease guard.
    pub fn reuse_author(
        anchor: &Arc<AuthorMaterialAnchor>,
        base: &Arc<AuthorMaterialResourceSnapshot>,
        references: &[AssetRef],
    ) -> Result<Arc<Self>, Error> {
        if *anchor.key() != base.key().root_key()
            || anchor.material().as_ref() != base.material().as_ref()
        {
            return Err(fail(
                Code::RevisionConflict,
                "Draft root does not match Author owner",
            ));
        }
        let refs = bounded_references(references)?;
        let mut textures = BTreeMap::new();
        for reference in refs {
            let view = base.resolve_texture(reference).ok_or_else(|| {
                fail(
                    Code::InvalidTarget,
                    "Texture not present in verified Author closure",
                )
            })?;
            let texture = base
                .resources()
                .textures
                .get(&view)
                .ok_or_else(|| fail(Code::InvalidTarget, "verified Texture descriptor missing"))?
                .clone();
            let mips = base
                .resources()
                .prepared
                .mips(view, &texture)
                .ok_or_else(|| fail(Code::Unsupported, "sealed Texture pixels are not ready"))?;
            let provenance = base
                .sources()
                .get(&view)
                .ok_or_else(|| fail(Code::InvalidTarget, "verified Texture provenance missing"))?
                .clone();
            // A private author view happens to use AssetRevisionId for cache
            // addressing. It cannot satisfy a newly authored explicit pin.
            let exact = match (&provenance, reference.revision) {
                (SceneSourceProvenance::Published { revision, .. }, Some(pin)) => {
                    *revision == pin && view.revision == pin
                }
                (
                    SceneSourceProvenance::Author {
                        project_revision,
                        author_cursor,
                        ..
                    },
                    None,
                ) => {
                    *project_revision == anchor.key().project_revision
                        && *author_cursor == anchor.key().author_cursor
                }
                _ => false,
            };
            if !exact {
                return Err(fail(
                    Code::InvalidTarget,
                    "Texture reference kind differs from qualified author/published source",
                ));
            }
            textures.insert(
                reference_key(reference),
                Arc::new(TextureProof {
                    source: MaterialDraftTextureSource {
                        reference,
                        view,
                        provenance,
                    },
                    snapshot: base.resources().clone(),
                    texture,
                    mips,
                }),
            );
        }
        let stats = resident_stats(&textures, RAW)?;
        Ok(Arc::new(Self {
            root: anchor.key().clone(),
            anchor: Arc::downgrade(anchor),
            author_owner: Some(Arc::downgrade(base)),
            textures,
            stats,
        }))
    }
    /// Reuse a subset of this exact dependency owner. A new root anchor with
    /// equal fields is not the same owner and requires fresh factory admission.
    pub fn subset(
        &self,
        anchor: &Arc<AuthorMaterialAnchor>,
        references: &[AssetRef],
    ) -> Result<Arc<Self>, Error> {
        self.validate_owner(anchor)?;
        let refs = bounded_references(references)?;
        let mut textures = BTreeMap::new();
        for reference in refs {
            let key = reference_key(reference);
            textures.insert(
                key,
                self.textures
                    .get(&key)
                    .ok_or_else(|| fail(Code::InvalidTarget, "new Texture needs a source read"))?
                    .clone(),
            );
        }
        let stats = resident_stats(&textures, RAW)?;
        Ok(Arc::new(Self {
            root: self.root.clone(),
            anchor: self.anchor.clone(),
            author_owner: self.author_owner.clone(),
            textures,
            stats,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn load_with_readers(
        authority: &dyn ProjectSessionQueryPort,
        anchor: &Arc<AuthorMaterialAnchor>,
        references: &[AssetRef],
        readers: &dyn MaterialDraftTextureReaders,
        request: SceneSnapshotRequest,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
        previous: Option<&Self>,
    ) -> Result<Arc<Self>, Error> {
        let refs = bounded_references(references)?;
        let limits = request.limits;
        let context = &request.context;
        let root = anchor.key();
        if request.project != root.project || request.revision != root.project_revision {
            return Err(fail(
                Code::RevisionConflict,
                "Draft read project/revision differs from root anchor",
            ));
        }
        if limits.max_descriptor_bytes == 0
            || limits.max_descriptor_bytes > DESCRIPTORS
            || limits.max_author_bytes == 0
            || limits.max_author_bytes > DESCRIPTORS
            || limits.max_resource_bytes == 0
            || limits.max_resource_bytes > RAW
            || limits.max_resources < refs.len() + 1
            || limits.max_resources > 128
            || limits.max_blocks == 0
            || limits.max_blocks > 256
        {
            return Err(fail(
                Code::BudgetExceeded,
                "Draft Texture closure limits exceed bounds",
            ));
        }
        if !refs.is_empty() && cache.is_none() {
            return Err(fail(
                Code::Unsupported,
                "Draft Texture pixels require the shared verified ResourceCache",
            ));
        }
        if let Some(previous) = previous {
            previous.validate_owner(anchor)?;
        }
        let descriptor_limit = limits
            .max_descriptor_bytes
            .min(context.byte_budget.unwrap_or(limits.max_descriptor_bytes));
        let mut budget = HeaderBudget(descriptor_limit, limits.max_author_bytes);
        anchor
            .reauthorize_budgeted(authority, context, &mut budget)
            .await?;
        // Trusted Project catalog is used only once for exact published payload
        // ownership. A Host reader's private catalog cannot nominate new blobs.
        let published = authority.current_catalog()?;
        if published.project_id != root.project {
            return Err(fail(
                Code::InvalidTarget,
                "payload catalog belongs to another Project",
            ));
        }
        let mut prepared = Vec::with_capacity(refs.len());
        let mut raw = BTreeMap::new();
        let mut decoded = BTreeMap::new();
        let mut views = BTreeSet::new();
        for reference in refs {
            checkpoint(context)?;
            let reader = readers
                .reader(reference)
                .ok_or_else(|| fail(Code::InvalidTarget, "missing exact Texture root reader"))?;
            let (header, source, _) = authority_header(
                authority,
                reference.asset,
                &AssetKind::Texture,
                reference.revision,
                root,
                context,
                &mut budget,
            )
            .await?;
            let AssetData::Texture(texture) = AssetDocument::decode(&header)
                .map_err(|e| fail(Code::InvalidRequest, e.to_string()))?
                .data
            else {
                return Err(fail(Code::InvalidTarget, "Draft source is not Texture"));
            };
            if texture.blocks.len() > limits.max_blocks {
                return Err(fail(Code::BudgetExceeded, "Texture block budget"));
            }
            let saved = match source {
                SceneSourceProvenance::Published { revision, .. } => Some(revision),
                SceneSourceProvenance::Author { saved_revision, .. } => saved_revision,
            }
            .ok_or_else(|| {
                fail(
                    Code::Unsupported,
                    "author Texture has no published payload owner",
                )
            })?;
            let record = published
                .revisions
                .get(&saved)
                .filter(|record| record.asset_id == reference.asset && record.id == saved)
                .ok_or_else(|| {
                    fail(
                        Code::InvalidTarget,
                        "Texture payload revision owner mismatch",
                    )
                })?;
            if record.blobs.len() > limits.max_blocks + 1 {
                return Err(fail(
                    Code::BudgetExceeded,
                    "published Texture manifest budget",
                ));
            }
            for block in &texture.blocks {
                if !record.blobs.iter().any(|blob| {
                    blob.role == block.role && blob.blob == block.blob && blob.len == block.len
                }) {
                    return Err(fail(
                        Code::InvalidTarget,
                        "author Texture requests an unpublished payload role/hash",
                    ));
                }
                if raw
                    .insert(block.blob, block.len)
                    .is_some_and(|old| old != block.len)
                {
                    return Err(fail(
                        Code::InvalidTarget,
                        "same blob hash has inconsistent sizes",
                    ));
                }
            }
            if raw.len() > limits.max_blocks
                || sum(raw.values().copied())? > limits.max_resource_bytes
            {
                return Err(fail(
                    Code::BudgetExceeded,
                    "shared Draft raw payload budget",
                ));
            }
            decoded.insert(
                texture.mip_fingerprint().map_err(invalid)?,
                texture.mip_output_bytes().map_err(invalid)?,
            );
            if sum(decoded.values().copied())? > limits.max_resource_bytes {
                return Err(fail(
                    Code::BudgetExceeded,
                    "shared Draft decoded pixel budget",
                ));
            }
            let catalog = reader
                .catalog_async(root.project, root.project_revision, context.clone())
                .await?;
            if catalog.records.assets.len() != 1
                || catalog.records.revisions.len() != 1
                || catalog.provenance.len() != 1
            {
                return Err(fail(
                    Code::InvalidTarget,
                    "Draft reader must contain one exact Texture root",
                ));
            }
            let mut size = MetadataSize {
                bytes: 0,
                limit: budget.0,
            };
            serde_json::to_writer(&mut size, &catalog.records)
                .map_err(|_| fail(Code::BudgetExceeded, "Texture projection metadata budget"))?;
            budget.charge(size.bytes)?;
            catalog.validate_at(root.project, root.project_revision)?;
            let view = resolve(&catalog, reference, &AssetKind::Texture)?;
            if !views.insert(view) {
                return Err(fail(
                    Code::InvalidTarget,
                    "distinct Texture sources cannot alias one view identity",
                ));
            }
            verify_reader_header(
                reader,
                &catalog,
                (view, &source, &header),
                root,
                context,
                &mut budget,
            )
            .await?;
            prepared.push(TextureInput {
                reader,
                catalog,
                header,
                source: MaterialDraftTextureSource {
                    reference,
                    view,
                    provenance: source,
                },
            });
        }
        let assets = prepared
            .iter()
            .map(|input| input.source.reference.asset)
            .chain([root.asset])
            .collect::<BTreeSet<_>>();
        strict(authority, root, &assets, context)?;
        let mut textures = BTreeMap::new();
        let mut payload_bytes_read = 0u64;
        for input in prepared {
            let reader = VerifiedTextureReader {
                authority,
                anchor,
                reader: input.reader,
                catalog: input.catalog,
                header: input.header,
                view: input.source.view,
                assets: &assets,
            };
            let mut bounded = request.clone();
            bounded.limits.max_descriptor_bytes = budget.0;
            // One root receives only its admitted size. Aggregate accounting was
            // completed for every root before any payload decode started.
            let AssetData::Texture(texture) =
                AssetDocument::decode(&reader.header).map_err(invalid)?.data
            else {
                unreachable!()
            };
            let root_blocks = texture
                .blocks
                .iter()
                .map(|block| (block.blob, block.len))
                .collect::<BTreeMap<_, _>>();
            let root_bytes = sum(root_blocks.values().copied())?;
            bounded.limits.max_resource_bytes = root_bytes;
            let old = previous
                .and_then(|p| p.textures.get(&reference_key(input.source.reference)))
                .filter(|p| p.source == input.source)
                .map(|p| p.snapshot.as_ref());
            let snapshot = AssetResourceSnapshot::load_with_reader(
                &reader,
                input.source.view,
                AssetKind::Texture,
                bounded,
                old,
                cell_3d::display::ResourceDemand::FULL,
                cache.clone(),
            )
            .await?;
            budget.charge(snapshot.stats.descriptor_bytes_read)?;
            payload_bytes_read = payload_bytes_read
                .checked_add(snapshot.stats.resource_bytes_read)
                .ok_or_else(|| fail(Code::BudgetExceeded, "payload accounting overflow"))?;
            let texture = snapshot
                .textures
                .get(&input.source.view)
                .ok_or_else(|| fail(Code::InvalidTarget, "decoded Texture root missing"))?
                .clone();
            let mips = snapshot
                .prepared
                .mips(input.source.view, &texture)
                .ok_or_else(|| fail(Code::Unsupported, "verified Texture mips are not ready"))?;
            textures.insert(
                reference_key(input.source.reference),
                Arc::new(TextureProof {
                    source: input.source,
                    snapshot: Arc::new(snapshot),
                    texture,
                    mips,
                }),
            );
        }
        // Re-read each source after all payload/cache work. Root checks alone do
        // not cover a dirty Texture changing at an unchanged published revision.
        for proof in textures.values() {
            let (_, source, _) = authority_header(
                authority,
                proof.source.reference.asset,
                &AssetKind::Texture,
                proof.source.reference.revision,
                root,
                context,
                &mut budget,
            )
            .await?;
            if source != proof.source.provenance {
                return Err(fail(
                    Code::RevisionConflict,
                    "Texture changed during Draft decode",
                ));
            }
        }
        anchor
            .reauthorize_budgeted(authority, context, &mut budget)
            .await?;
        strict(authority, root, &assets, context)?;
        let mut stats = resident_stats(&textures, limits.max_resource_bytes)?;
        stats.descriptor_bytes_read = descriptor_limit - budget.0;
        stats.payload_bytes_read = payload_bytes_read;
        Ok(Arc::new(Self {
            root: root.clone(),
            anchor: Arc::downgrade(anchor),
            author_owner: None,
            textures,
            stats,
        }))
    }
}
fn invalid(error: impl ToString) -> Error {
    fail(Code::InvalidRequest, error.to_string())
}
fn sum(values: impl IntoIterator<Item = u64>) -> Result<u64, Error> {
    values.into_iter().try_fold(0u64, |total, value| {
        total
            .checked_add(value)
            .ok_or_else(|| fail(Code::BudgetExceeded, "Draft accounting overflow"))
    })
}
fn bounded_references(references: &[AssetRef]) -> Result<Vec<AssetRef>, Error> {
    if references.len() > cell_3d::asset::TextureUsage::MAX_PBR_BINDINGS {
        return Err(fail(
            Code::BudgetExceeded,
            "Draft has at most 14 Texture bindings",
        ));
    }
    Ok(references
        .iter()
        .copied()
        .map(|reference| (reference_key(reference), reference))
        .collect::<BTreeMap<_, _>>()
        .into_values()
        .collect())
}
fn resident_stats(
    textures: &BTreeMap<ReferenceKey, Arc<TextureProof>>,
    limit: u64,
) -> Result<MaterialDraftDependencyStats, Error> {
    let mut blocks = BTreeMap::new();
    let mut decoded = BTreeMap::new();
    for proof in textures.values() {
        for block in &proof.texture.blocks {
            blocks.insert(block.blob, block.len);
        }
        decoded.insert(
            proof.mips.fingerprint(),
            proof.texture.mip_output_bytes().map_err(invalid)?,
        );
    }
    let unique_raw_bytes = sum(blocks.values().copied())?;
    let decoded_bytes = sum(decoded.values().copied())?;
    if unique_raw_bytes > limit || decoded_bytes > limit {
        return Err(fail(Code::BudgetExceeded, "resident Draft Texture budget"));
    }
    Ok(MaterialDraftDependencyStats {
        unique_raw_bytes,
        decoded_bytes,
        ..Default::default()
    })
}
struct TextureInput<'a> {
    reader: &'a dyn SceneSnapshotReadPort,
    catalog: SceneProjectionCatalog,
    header: Arc<Vec<u8>>,
    source: MaterialDraftTextureSource,
}
struct VerifiedTextureReader<'a> {
    authority: &'a dyn ProjectSessionQueryPort,
    anchor: &'a Arc<AuthorMaterialAnchor>,
    reader: &'a dyn SceneSnapshotReadPort,
    catalog: SceneProjectionCatalog,
    header: Arc<Vec<u8>>,
    view: ResourceVersion,
    assets: &'a BTreeSet<AssetId>,
}
impl SceneSnapshotReadPort for VerifiedTextureReader<'_> {
    fn author<'a>(
        &'a self,
        _: ProjectId,
        _: AssetId,
        _: ProjectRevision,
        _: u64,
        _: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async {
            Err(fail(
                Code::Unsupported,
                "Texture dependency has no Material author root",
            ))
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
        if project != self.anchor.key().project || revision != self.anchor.key().project_revision {
            return Err(fail(Code::InvalidTarget, "Texture reader scope differs"));
        }
        strict(
            self.authority,
            self.anchor.key(),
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
            if view != self.view {
                return Err(fail(Code::InvalidTarget, "unqualified Texture view"));
            }
            let result = if role == "content" {
                if self.header.len() as u64 > max_bytes {
                    return Err(fail(Code::BudgetExceeded, "Texture header budget"));
                }
                SceneReadBlob {
                    view,
                    role: role.into(),
                    blob: BlobId::for_bytes(&self.header),
                    bytes: self.header.as_ref().clone(),
                }
            } else {
                self.reader
                    .read(project, view, role, max_bytes, revision, context.clone())
                    .await?
            };
            strict(self.authority, self.anchor.key(), self.assets, &context)?;
            Ok(result)
        })
    }
}
