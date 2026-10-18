//! Read-only Material Draft transport on the Host's one session. The candidate is never sent
//! to Project as a Material root; only actual root authority and real Texture sources are read.
use crate::frozen_resource_input::{FrozenResourceReader, MaterialReadLimits};
use crate::run_input::{
    FrozenAssetKey, FrozenBlob, FrozenRunAsset, FrozenRunInput, RunInputLimits, RunReadPolicy,
};
use cell_3d::asset::{AssetData, AssetDocument, AssetRef};
use cell_project::{
    ProjectEditCursor, ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionFuture,
    ProjectSessionHandle, ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use scene_editor::{
    AuthorMaterialAnchor, AuthorMaterialRootKey, MaterialDefinitionEdit, MaterialDraftDependencies,
    MaterialDraftTextureReaders, MaterialDraftTextureSource, SceneSnapshotLimits,
    SceneSnapshotReadPort, SceneSnapshotRequest, resource_cache::ResourceCache,
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};
#[cfg(not(target_arch = "wasm32"))]
type SessionWeak = std::sync::Weak<dyn cell_project::ProjectSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type SessionWeak = std::rc::Weak<dyn cell_project::ProjectSessionPort>;
type ReferenceKey = (AssetId, Option<AssetRevisionId>);
fn ref_key(r: AssetRef) -> ReferenceKey {
    (r.asset, r.revision)
}
fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, "freeze Material Draft input", message)
}
fn check(ctx: &OperationContext) -> Result<(), Error> {
    ctx.check(0)
        .map_err(|e| error(Code::Cancelled, e.to_string()))
}
#[cfg(not(target_arch = "wasm32"))]
fn weak_session(s: &ProjectSessionHandle) -> SessionWeak {
    Arc::downgrade(s)
}
#[cfg(target_arch = "wasm32")]
fn weak_session(s: &ProjectSessionHandle) -> SessionWeak {
    std::rc::Rc::downgrade(s)
}
#[cfg(not(target_arch = "wasm32"))]
fn session_matches(w: &SessionWeak, s: &ProjectSessionHandle) -> bool {
    w.upgrade().is_some_and(|p| Arc::ptr_eq(&p, s))
}
#[cfg(target_arch = "wasm32")]
fn session_matches(w: &SessionWeak, s: &ProjectSessionHandle) -> bool {
    w.upgrade().is_some_and(|p| std::rc::Rc::ptr_eq(&p, s))
}

pub struct MaterialDraftInputRequest {
    /// Concurrency request only; the Anchor factory checks actual authority under this key.
    pub root: AuthorMaterialRootKey,
    pub definition: Arc<MaterialDefinitionEdit>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialDraftInputStats {
    pub anchor_descriptor_bytes: u64,
    pub prefrozen_descriptor_bytes: u64,
    pub factory_descriptor_bytes: u64,
    pub unique_raw_bytes: u64,
    pub decoded_bytes: u64,
    pub payload_bytes_read: u64,
}
/// Opaque read result, not an author document or current UI permission grant.
pub struct FrozenMaterialDraftInput {
    anchor: Arc<AuthorMaterialAnchor>,
    definition: Arc<MaterialDefinitionEdit>,
    dependencies: Arc<MaterialDraftDependencies>,
    references: BTreeSet<ReferenceKey>,
    session: SessionWeak,
    cache: Weak<ResourceCache>,
    stats: MaterialDraftInputStats,
}
impl FrozenMaterialDraftInput {
    pub fn root_key(&self) -> &AuthorMaterialRootKey {
        self.anchor.key()
    }
    pub fn anchor(&self) -> &Arc<AuthorMaterialAnchor> {
        &self.anchor
    }
    pub fn definition(&self) -> &Arc<MaterialDefinitionEdit> {
        &self.definition
    }
    pub fn dependencies(&self) -> &Arc<MaterialDraftDependencies> {
        &self.dependencies
    }
    pub fn sources(&self) -> impl Iterator<Item = &MaterialDraftTextureSource> {
        self.dependencies.sources()
    }
    pub fn statistics(&self) -> &MaterialDraftInputStats {
        &self.stats
    }
    pub fn belongs_to_session(
        &self,
        session: &ProjectSessionHandle,
        cache: &Arc<ResourceCache>,
    ) -> bool {
        session_matches(&self.session, session)
            && self.cache.upgrade().is_some_and(|c| Arc::ptr_eq(&c, cache))
    }
}
fn references(
    definition: &MaterialDefinitionEdit,
) -> Result<BTreeMap<ReferenceKey, AssetRef>, Error> {
    if definition.textures.len() > 7 {
        return Err(error(
            Code::BudgetExceeded,
            "at most seven Draft texture bindings",
        ));
    }
    Ok(definition
        .textures
        .iter()
        .map(|b| (ref_key(b.texture), b.texture))
        .collect())
}
fn current(
    session: &ProjectSessionHandle,
    key: &AuthorMaterialRootKey,
    ctx: &OperationContext,
) -> Result<(), Error> {
    check(ctx)?;
    let now = session.current_explorer_snapshot()?;
    if session.manifest().project_id != key.project
        || now.project_id != key.project
        || now.generation != key.project_revision.value()
        || session.author_cursor()? != key.author_cursor
    {
        return Err(error(
            Code::RevisionConflict,
            "Material Draft original Session/PR/cursor changed",
        ));
    }
    session.authorize_asset_views(key.project, &[key.asset], key.project_revision)
}
/// Only counts actual Anchor header IO, forwarding the original bound authority. It has no
/// independent state, Principal, command capability or cached author body.
struct AnchorBudget<'a> {
    authority: &'a dyn ProjectSessionQueryPort,
    remaining: Cell<u64>,
    read: Cell<u64>,
}
impl AnchorBudget<'_> {
    fn limit(&self, requested: u64) -> Result<u64, Error> {
        let n = requested.min(self.remaining.get());
        if n == 0 {
            Err(error(
                Code::BudgetExceeded,
                "shared Material header budget exhausted",
            ))
        } else {
            Ok(n)
        }
    }
    fn charge(&self, n: u64) -> Result<(), Error> {
        self.remaining
            .set(self.remaining.get().checked_sub(n).ok_or_else(|| {
                error(
                    Code::BudgetExceeded,
                    "Anchor header response exceeds remaining budget",
                )
            })?);
        self.read.set(
            self.read
                .get()
                .checked_add(n)
                .ok_or_else(|| error(Code::BudgetExceeded, "Anchor byte accounting overflow"))?,
        );
        Ok(())
    }
}
impl ProjectSessionQueryPort for AnchorBudget<'_> {
    fn manifest(&self) -> &db::ProjectManifest {
        self.authority.manifest()
    }
    fn current_explorer_snapshot(&self) -> Result<cell_project::ProjectExplorerSnapshot, Error> {
        self.authority.current_explorer_snapshot()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, Error> {
        self.authority.current_catalog()
    }
    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, Error> {
        self.authority.history_state()
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, Error> {
        self.authority.author_cursor()
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), Error> {
        self.authority.authorize_asset_views(p, a, r)
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, cell_project::AuthorizedAssetEntry> {
        self.authority.read_asset_metadata(p, a, r)
    }
    fn read_author_document(
        &self,
        mut request: cell_project::ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        Box::pin(async move {
            request.max_bytes = self.limit(request.max_bytes)?;
            let result = self
                .authority
                .read_author_document(request, context)
                .await?;
            self.charge(result.document.bytes.len() as u64)?;
            Ok(result)
        })
    }
    fn read_resource_blob(
        &self,
        mut request: cell_project::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        Box::pin(async move {
            request.max_bytes = self.limit(request.max_bytes)?;
            let result = self.authority.read_resource_blob(request, context).await?;
            self.charge(result.bytes.len() as u64)?;
            Ok(result)
        })
    }
}
struct Readers<'a> {
    entries: Vec<(ReferenceKey, FrozenResourceReader<'a>)>,
}
impl MaterialDraftTextureReaders for Readers<'_> {
    fn reader(&self, reference: AssetRef) -> Option<&dyn SceneSnapshotReadPort> {
        self.entries
            .iter()
            .find(|(key, _)| *key == ref_key(reference))
            .map(|(_, r)| r as &dyn SceneSnapshotReadPort)
    }
}

/// Freeze each real Texture independently. Explicit pins use exact published records; floating
/// references use the original confirmed-author resolver. No private view is passed to Project IO.
async fn freeze_texture(
    session: &ProjectSessionHandle,
    reference: AssetRef,
    root: &AuthorMaterialRootKey,
    remaining: u64,
    limits: MaterialReadLimits,
    ctx: &OperationContext,
) -> Result<FrozenRunInput, Error> {
    if remaining == 0 {
        return Err(error(
            Code::BudgetExceeded,
            "shared Draft header budget exhausted",
        ));
    }
    current(session, root, ctx)?;
    let metadata = session
        .read_asset_metadata(root.project, reference.asset, root.project_revision)
        .await?;
    if metadata.asset != reference.asset || metadata.kind != AssetKind::Texture {
        return Err(error(
            Code::InvalidTarget,
            "Draft reference requires exact Texture asset",
        ));
    }
    let Some(pin) = reference.revision else {
        let mut input = crate::run_input::resolve_asset(
            session.as_ref(),
            reference.asset,
            root.project_revision,
            RunReadPolicy::ConfirmedAuthor,
            RunInputLimits {
                assets: 1,
                depth: 1,
                references: 1,
                document_bytes: remaining,
                opaque_bytes: remaining,
                total_bytes: remaining,
            },
            ctx.clone(),
        )
        .await?;
        if input.project != root.project
            || input.project_revision != root.project_revision
            || input.author_cursor != root.author_cursor
            || input.assets.len() != 1
            || input.root.pinned.is_some()
            || input.assets[&input.root].kind != AssetKind::Texture
            || input.assets[&input.root].domain != "cell.resource3d"
        {
            return Err(error(
                Code::InvalidTarget,
                "floating Draft reader must be one actual Texture author root",
            ));
        }
        input.payload_bytes_limit = limits.payload_bytes;
        current(session, root, ctx)?;
        return Ok(input);
    };
    session.authorize_asset_views(root.project, &[reference.asset], root.project_revision)?;
    let catalog = session.current_catalog()?;
    if catalog.project_id != root.project {
        return Err(error(
            Code::InvalidTarget,
            "Texture payload catalog project differs",
        ));
    }
    let record = catalog
        .revisions
        .get(&pin)
        .filter(|r| r.id == pin && r.asset_id == reference.asset)
        .ok_or_else(|| {
            error(
                Code::InvalidTarget,
                "exact Texture pin has no published owner",
            )
        })?;
    if record.blobs.len() > limits.blocks.saturating_add(1) {
        return Err(error(
            Code::BudgetExceeded,
            "pinned Texture manifest block budget",
        ));
    }
    let mut blobs = BTreeMap::new();
    for b in &record.blobs {
        if b.role.len() > 1024
            || blobs
                .insert(
                    b.role.clone(),
                    FrozenBlob {
                        hash: b.blob,
                        bytes: b.len,
                    },
                )
                .is_some()
        {
            return Err(error(
                Code::InvalidTarget,
                "pinned Texture role metadata invalid",
            ));
        }
    }
    let declared = blobs
        .get("content")
        .ok_or_else(|| error(Code::InvalidTarget, "pinned Texture content is absent"))?;
    if declared.bytes > remaining {
        return Err(error(
            Code::BudgetExceeded,
            "pinned Texture header exceeds shared remaining budget",
        ));
    }
    let blob = session
        .read_resource_blob(
            cell_project::ProjectResourceBlobRequest {
                project: root.project,
                asset: reference.asset,
                revision: pin,
                role: "content".into(),
                max_bytes: remaining,
                expected_project_revision: Some(root.project_revision),
            },
            ctx.clone(),
        )
        .await?;
    if blob.project != root.project
        || blob.asset != reference.asset
        || blob.revision != pin
        || blob.role != "content"
        || blob.blob != declared.hash
        || blob.bytes.len() as u64 != declared.bytes
        || BlobId::for_bytes(&blob.bytes) != blob.blob
    {
        return Err(error(
            Code::InvalidTarget,
            "published Texture header identity/hash mismatch",
        ));
    }
    if !matches!(
        AssetDocument::decode(&blob.bytes)
            .map_err(|e| error(Code::InvalidRequest, e.to_string()))?
            .data,
        AssetData::Texture(_)
    ) {
        return Err(error(
            Code::InvalidTarget,
            "published Draft source must be Texture",
        ));
    }
    current(session, root, ctx)?;
    session.authorize_asset_views(root.project, &[reference.asset], root.project_revision)?;
    let key = FrozenAssetKey {
        asset: reference.asset,
        pinned: Some(pin),
    };
    // This transport-only single Texture input has its actual content identity. No runtime
    // program uses its summary field; the sealed factory independently verifies provenance.
    Ok(FrozenRunInput {
        project: root.project,
        project_revision: root.project_revision,
        root: key,
        policy: RunReadPolicy::SavedPublished,
        assets: BTreeMap::from([(
            key,
            FrozenRunAsset {
                key,
                path: metadata.relative_path,
                kind: AssetKind::Texture,
                domain: "cell.resource3d".into(),
                saved_revision: Some(pin),
                author_revision: None,
                dirty: false,
                bytes: Arc::new(blob.bytes),
                fingerprint: blob.blob,
                references: Vec::new(),
                blobs,
            },
        )]),
        fingerprint: blob.blob,
        floating: BTreeMap::new(),
        payload_bytes_limit: limits.payload_bytes,
        author_cursor: root.author_cursor,
    })
}

pub async fn freeze_material_draft_input(
    session: &ProjectSessionHandle,
    request: MaterialDraftInputRequest,
    limits: MaterialReadLimits,
    context: OperationContext,
    cache: Arc<ResourceCache>,
    previous: Option<&FrozenMaterialDraftInput>,
) -> Result<FrozenMaterialDraftInput, Error> {
    limits.validate()?;
    current(session, &request.root, &context)?;
    let refs = references(&request.definition)?;
    if limits.resources < refs.len() + 1 {
        return Err(error(
            Code::BudgetExceeded,
            "Draft resource count exceeds caller limit",
        ));
    }
    let cap = limits
        .descriptor_bytes
        .min(context.byte_budget.unwrap_or(limits.descriptor_bytes));
    if cap == 0 {
        return Err(error(
            Code::BudgetExceeded,
            "shared Draft header budget is zero",
        ));
    }
    let counted = AnchorBudget {
        authority: session.as_ref(),
        remaining: Cell::new(cap),
        read: Cell::new(0),
    };
    let prior =
        previous.filter(|p| p.belongs_to_session(session, &cache) && p.root_key() == &request.root);
    let anchor = if let Some(p) = prior {
        p.anchor.reauthorize(&counted, context.clone()).await?;
        p.anchor.clone()
    } else {
        AuthorMaterialAnchor::load(&counted, request.root.clone(), context.clone()).await?
    };
    request
        .definition
        .validate_against_material(anchor.material())
        .map_err(|e| Error::from_command("validate Material Draft", e.code, e.message))?;
    let mut remaining = counted.remaining.get();
    let mut prefrozen = 0u64;
    let mut inputs = Vec::with_capacity(refs.len());
    for reference in refs.values() {
        let input = freeze_texture(
            session,
            *reference,
            &request.root,
            remaining,
            limits,
            &context,
        )
        .await?;
        let bytes = input.assets.values().try_fold(0u64, |n, a| {
            n.checked_add(a.bytes.len() as u64)
                .ok_or_else(|| error(Code::BudgetExceeded, "prefrozen header accounting overflow"))
        })?;
        remaining = remaining.checked_sub(bytes).ok_or_else(|| {
            error(
                Code::BudgetExceeded,
                "prefrozen headers exceed shared budget",
            )
        })?;
        prefrozen = prefrozen
            .checked_add(bytes)
            .ok_or_else(|| error(Code::BudgetExceeded, "prefrozen header accounting overflow"))?;
        inputs.push((ref_key(*reference), input));
    }
    if remaining == 0 {
        return Err(error(
            Code::BudgetExceeded,
            "no shared header budget remains for strict Draft verification",
        ));
    }
    let readers = Readers {
        entries: inputs
            .iter()
            .map(|(key, input)| {
                Ok((
                    *key,
                    FrozenResourceReader::build(input, session.as_ref(), input.root, true)?,
                ))
            })
            .collect::<Result<Vec<_>, Error>>()?,
    };
    let refs_vec = refs.values().copied().collect::<Vec<_>>();
    let dependencies = MaterialDraftDependencies::load_with_readers(
        session.as_ref(),
        &anchor,
        &refs_vec,
        &readers,
        SceneSnapshotRequest {
            project: request.root.project,
            revision: request.root.project_revision,
            limits: SceneSnapshotLimits {
                max_author_bytes: remaining,
                max_descriptor_bytes: remaining,
                max_resource_bytes: limits.payload_bytes,
                max_resources: limits.resources,
                max_blocks: limits.blocks,
                projection: Default::default(),
            },
            context: context.clone(),
        },
        Some(cache.clone()),
        prior.map(|p| p.dependencies.as_ref()),
    )
    .await?;
    dependencies.check_current(session.as_ref(), &anchor, &context)?;
    current(session, &request.root, &context)?;
    let s = dependencies.stats();
    let stats = MaterialDraftInputStats {
        anchor_descriptor_bytes: counted.read.get(),
        prefrozen_descriptor_bytes: prefrozen,
        factory_descriptor_bytes: s.descriptor_bytes_read,
        unique_raw_bytes: s.unique_raw_bytes,
        decoded_bytes: s.decoded_bytes,
        payload_bytes_read: s.payload_bytes_read,
    };
    Ok(FrozenMaterialDraftInput {
        anchor,
        definition: request.definition,
        dependencies,
        references: refs.keys().copied().collect(),
        session: weak_session(session),
        cache: Arc::downgrade(&cache),
        stats,
    })
}
/// Current root key must come from the Host's fresh authority projection, not last-good preview.
/// Installation lease/options/candidate generations and root SemanticRef stay Host-owned.
pub fn derive_material_draft_input(
    session: &ProjectSessionHandle,
    current_root: &AuthorMaterialRootKey,
    definition: Arc<MaterialDefinitionEdit>,
    cache: &Arc<ResourceCache>,
    previous: &FrozenMaterialDraftInput,
    context: &OperationContext,
) -> Result<FrozenMaterialDraftInput, Error> {
    check(context)?;
    if !previous.belongs_to_session(session, cache) || previous.root_key() != current_root {
        return Err(error(
            Code::RevisionConflict,
            "Draft whole Session/Cache/root owner changed",
        ));
    }
    definition
        .validate_against_material(previous.anchor.material())
        .map_err(|e| Error::from_command("validate Material Draft", e.code, e.message))?;
    let refs = references(&definition)?
        .keys()
        .copied()
        .collect::<BTreeSet<_>>();
    if refs != previous.references {
        return Err(error(
            Code::Unsupported,
            "Draft references changed; freeze a new worker closure",
        ));
    }
    previous
        .dependencies
        .check_current(session.as_ref(), &previous.anchor, context)?;
    current(session, current_root, context)?;
    let stats = MaterialDraftInputStats {
        unique_raw_bytes: previous.stats.unique_raw_bytes,
        decoded_bytes: previous.stats.decoded_bytes,
        ..Default::default()
    };
    Ok(FrozenMaterialDraftInput {
        anchor: previous.anchor.clone(),
        definition,
        dependencies: previous.dependencies.clone(),
        references: refs,
        session: previous.session.clone(),
        cache: previous.cache.clone(),
        stats,
    })
}

/// First same-reference Draft from a true complete Author proof, with no IO. Before calling,
/// the Host must verify the original Begin full-input Session/Cache/Author owner qualification.
/// The domain proof itself does not identify its creating Session; this function does not claim
/// to prove that fact. The exact current session/cache are then bound for subsequent derivation.
pub fn reuse_material_draft_input_from_author(
    session: &ProjectSessionHandle,
    current_root: &AuthorMaterialRootKey,
    definition: Arc<MaterialDefinitionEdit>,
    cache: &Arc<ResourceCache>,
    author: &Arc<scene_editor::AuthorMaterialResourceSnapshot>,
    context: &OperationContext,
) -> Result<FrozenMaterialDraftInput, Error> {
    check(context)?;
    if author.key().root_key() != *current_root
        || author
            .resources()
            .prepared
            .cache
            .as_ref()
            .is_none_or(|owner| !Arc::ptr_eq(owner, cache))
    {
        return Err(error(
            Code::RevisionConflict,
            "Begin Author root/cache qualification differs",
        ));
    }
    let refs = references(&definition)?;
    let original = author
        .material()
        .textures
        .iter()
        .map(|b| ref_key(b.texture))
        .collect::<BTreeSet<_>>();
    if refs.keys().copied().collect::<BTreeSet<_>>() != original {
        return Err(error(
            Code::Unsupported,
            "Begin Author references changed; freeze a worker closure",
        ));
    }
    definition
        .validate_against_material(author.material())
        .map_err(|e| Error::from_command("validate Material Draft", e.code, e.message))?;
    current(session, current_root, context)?;
    let anchor = author.anchor();
    let dependencies = MaterialDraftDependencies::reuse_author(
        &anchor,
        author,
        &refs.values().copied().collect::<Vec<_>>(),
    )?;
    dependencies.check_current(session.as_ref(), &anchor, context)?;
    current(session, current_root, context)?;
    let resident = dependencies.stats();
    let stats = MaterialDraftInputStats {
        unique_raw_bytes: resident.unique_raw_bytes,
        decoded_bytes: resident.decoded_bytes,
        ..Default::default()
    };
    Ok(FrozenMaterialDraftInput {
        anchor,
        definition,
        dependencies,
        references: original,
        session: weak_session(session),
        cache: Arc::downgrade(cache),
        stats,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "material_draft_input_tests.rs"]
mod tests;
