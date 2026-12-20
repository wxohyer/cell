//! Bounded domain relation checks over one frozen candidate Catalog.
//!
//! Adapters interpret relationships; Project only resolves and verifies descriptors.
//! Dependencies always name saved revisions, including while a different draft exists.
//! The caller fixes the Head around this operation and retains the returned object
//! evidence through publication/recovery. A matching in-memory object does not prove
//! the existing CAS object is intact; `verify_stored_objects` provides that separate
//! guard, with its own bounded read budget for the recheck.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use cell_permission::PrincipalContext;
use cell_storage::{AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};

use crate::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainAssetReference, ProjectErrorCode,
    ProjectResourceState,
};

const MAX_DESCRIPTOR_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DESCRIPTORS: usize = 2048;
const MAX_READ_REQUIREMENTS: usize = 16_384;
const MAX_ROUNDS: usize = 32;

/// A primary `content` descriptor verified against its exact saved revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectDomainDescriptor {
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub kind: AssetKind,
    pub hash: BlobId,
    pub bytes: Arc<[u8]>,
}

/// Complete confirmed author image from the same candidate state. It is not a
/// saved descriptor and is never presented as an immutable CAS revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectDomainAuthorDescriptor {
    pub project: db::ProjectId,
    pub asset: AssetId,
    pub kind: AssetKind,
    pub document_revision: u64,
    pub saved_revision: Option<AssetRevisionId>,
    pub dirty: bool,
    pub hash: BlobId,
    pub bytes: Arc<[u8]>,
}

/// Read-only descriptor cache. A floating lookup uses the frozen Catalog's current
/// saved revision; loading a historical pin never changes that interpretation.
#[derive(Clone, Debug, Default)]
pub struct ProjectDomainDescriptors {
    project: Option<db::ProjectId>,
    current: BTreeMap<AssetId, AssetRevisionId>,
    saved: BTreeMap<(AssetId, AssetRevisionId), ProjectDomainDescriptor>,
    author: BTreeMap<AssetId, ProjectDomainAuthorDescriptor>,
}

impl ProjectDomainDescriptors {
    /// Called only after the package graph/seal and all source bodies have been
    /// validated. These original identities never become destination identities.
    pub(crate) fn from_verified_package(
        project: db::ProjectId,
        author: Vec<ProjectDomainAuthorDescriptor>,
        saved: Vec<ProjectDomainDescriptor>,
    ) -> Result<Self, ProjectCommandError> {
        let mut result = Self {
            project: Some(project),
            ..Default::default()
        };
        let mut bytes = 0usize;
        for d in saved {
            bytes = bytes.checked_add(d.bytes.len()).ok_or_else(budget_error)?;
            if BlobId::for_bytes(&d.bytes) != d.hash
                || result.saved.insert((d.asset, d.revision), d).is_some()
            {
                return Err(error(
                    ProjectErrorCode::InvalidRequest,
                    "duplicate or corrupt exact package source",
                ));
            }
        }
        for d in author {
            bytes = bytes.checked_add(d.bytes.len()).ok_or_else(budget_error)?;
            if d.project != project || BlobId::for_bytes(&d.bytes) != d.hash {
                return Err(error(
                    ProjectErrorCode::InvalidRequest,
                    "package source project/hash mismatch",
                ));
            }
            if let Some(rev) = d.saved_revision {
                if !result.saved.contains_key(&(d.asset, rev)) {
                    return Err(error(
                        ProjectErrorCode::InvalidRequest,
                        "package author source lacks its exact saved baseline",
                    ));
                }
                result.current.insert(d.asset, rev);
            }
            if result.author.insert(d.asset, d).is_some() {
                return Err(error(
                    ProjectErrorCode::InvalidRequest,
                    "duplicate author package source",
                ));
            }
        }
        if bytes > 64 * 1024 * 1024 || result.saved.len() + result.author.len() > 2048 {
            return Err(budget_error());
        }
        Ok(result)
    }
    pub(crate) fn asset_ids(&self) -> BTreeSet<AssetId> {
        self.saved
            .keys()
            .map(|(asset, _)| *asset)
            .chain(self.author.keys().copied())
            .collect()
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        self.saved
            .values()
            .map(|d| d.bytes.len())
            .chain(self.author.values().map(|d| d.bytes.len()))
            .sum()
    }
    /// Query cursors include source provenance, so an unchanged owner's body
    /// cannot keep a cursor alive across changes to its shared definition.
    pub(crate) fn query_fingerprint(&self) -> Result<BlobId, ProjectCommandError> {
        let saved: Vec<_> = self
            .saved
            .iter()
            .map(|(key, value)| (key, &value.kind, value.hash))
            .collect();
        let author: Vec<_> = self
            .author
            .iter()
            .map(|(key, value)| {
                (
                    key,
                    &value.kind,
                    value.document_revision,
                    value.saved_revision,
                    value.dirty,
                    value.hash,
                )
            })
            .collect();
        let bytes = serde_json::to_vec(&(self.project, &self.current, saved, author))
            .map_err(|cause| error(crate::ProjectErrorCode::InvalidRequest, &cause.to_string()))?;
        Ok(BlobId::for_bytes(&bytes))
    }
    pub fn project(&self) -> Option<db::ProjectId> {
        self.project
    }
    pub fn get_author(&self, asset: AssetId) -> Option<&ProjectDomainAuthorDescriptor> {
        self.author.get(&asset)
    }
    pub fn get(
        &self,
        asset: AssetId,
        pinned_revision: Option<AssetRevisionId>,
    ) -> Option<&ProjectDomainDescriptor> {
        let revision = pinned_revision.or_else(|| self.current.get(&asset).copied())?;
        self.saved.get(&(asset, revision))
    }
}

/// Each `Require` round must make at least one previously unavailable descriptor
/// available. Validators may use several rounds for domain-owned indirect identities.
/// Validation permits at most 32 callbacks, including the callback returning Complete.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectDomainRelationCheck {
    Complete,
    Require(Vec<ProjectDomainAssetReference>),
    /// Floating references require confirmed author images. Exact pins continue
    /// to use saved descriptors; a pin cannot silently become a current draft.
    RequireAuthor(Vec<ProjectDomainAssetReference>),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ProjectRelationEvidence {
    pub(crate) objects: BTreeMap<BlobId, u64>,
    pub(crate) assets: BTreeSet<AssetId>,
}
impl ProjectRelationEvidence {
    fn record_object(&mut self, hash: BlobId, len: u64) -> Result<(), ProjectCommandError> {
        if self
            .objects
            .get(&hash)
            .is_some_and(|previous| *previous != len)
        {
            return Err(invalid("descriptor hash has inconsistent declared lengths"));
        }
        self.objects.insert(hash, len);
        Ok(())
    }
}

struct Budget<'a> {
    context: &'a OperationContext,
    bytes: u64,
    descriptors: usize,
    requirements: usize,
    project_budget: Option<&'a mut crate::reference_format::Budget>,
}

impl<'a> Budget<'a> {
    fn new(context: &'a OperationContext) -> Self {
        Self {
            context,
            bytes: 0,
            descriptors: 0,
            requirements: 0,
            project_budget: None,
        }
    }

    fn check(&self) -> Result<(), ProjectCommandError> {
        self.context.check(self.bytes).map_err(storage_error)
    }

    fn descriptor(&mut self, len: u64) -> Result<(), ProjectCommandError> {
        self.check()?;
        let next = self.bytes.checked_add(len).ok_or_else(budget_error)?;
        if len > MAX_DESCRIPTOR_BYTES
            || next > MAX_TOTAL_BYTES
            || self.descriptors >= MAX_DESCRIPTORS
            || usize::try_from(len).is_err()
        {
            return Err(budget_error());
        }
        self.context.check(next).map_err(storage_error)?;
        if let Some(job) = self.project_budget.as_deref_mut() {
            let upper = len
                .checked_mul(32)
                .and_then(|n| n.checked_add(4096))
                .ok_or_else(budget_error)?;
            job.work(upper)?;
            job.stage(upper)?;
            job.resident(upper)?;
            if !job.pack_is_bound() {
                job.io(len)?;
            }
        }
        self.bytes = next;
        self.descriptors += 1;
        Ok(())
    }

    fn requirements(&mut self, count: usize) -> Result<(), ProjectCommandError> {
        self.check()?;
        if let Some(job) = self.project_budget.as_deref_mut() {
            let upper = (count as u64).checked_mul(1024).ok_or_else(budget_error)?;
            job.work(upper)?;
            job.stage(upper)?;
            job.resident(upper)?;
        }
        self.requirements = self
            .requirements
            .checked_add(count)
            .filter(|next| *next <= MAX_READ_REQUIREMENTS)
            .ok_or_else(budget_error)?;
        Ok(())
    }
}

struct Resolver<'a, S> {
    storage: &'a S,
    state: &'a ProjectResourceState,
    principal: &'a PrincipalContext,
    adapters: &'a [Arc<dyn ProjectDomainAdapter>],
    new_objects: &'a BTreeMap<BlobId, Vec<u8>>,
    budget: Budget<'a>,
    descriptors: ProjectDomainDescriptors,
    evidence: ProjectRelationEvidence,
}

/// The document whose declared source reads are being resolved. Keep its asset,
/// bytes and domain together across query and action validation.
pub(crate) struct DomainSourceDocument<'a> {
    pub(crate) adapter: &'a dyn ProjectDomainAdapter,
    pub(crate) asset: AssetId,
    pub(crate) bytes: &'a [u8],
}

/// Resolve a bounded query/extraction source closure with the same authorized
/// reader and integrity checks as candidate relations. Never exposes the session.
pub(crate) async fn resolve_query_sources<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    document: DomainSourceDocument<'_>,
    context: &OperationContext,
) -> Result<ProjectDomainDescriptors, ProjectCommandError> {
    resolve_sources(
        storage, state, principal, adapters, document, None, context, None,
    )
    .await
}

pub(crate) async fn resolve_query_sources_with_budget<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    document: DomainSourceDocument<'_>,
    context: &OperationContext,
    job: &mut crate::reference_format::Budget,
) -> Result<ProjectDomainDescriptors, ProjectCommandError> {
    resolve_sources(
        storage,
        state,
        principal,
        adapters,
        document,
        None,
        context,
        Some(job),
    )
    .await
}

pub(crate) async fn resolve_action_sources<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    document: DomainSourceDocument<'_>,
    request: &cell_semantics::SemanticActionRequest,
    context: &OperationContext,
) -> Result<ProjectDomainDescriptors, ProjectCommandError> {
    resolve_sources(
        storage,
        state,
        principal,
        adapters,
        document,
        Some(request),
        context,
        None,
    )
    .await
}

async fn resolve_sources<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    document: DomainSourceDocument<'_>,
    request: Option<&cell_semantics::SemanticActionRequest>,
    context: &OperationContext,
    job: Option<&mut crate::reference_format::Budget>,
) -> Result<ProjectDomainDescriptors, ProjectCommandError> {
    let DomainSourceDocument {
        adapter,
        asset,
        bytes,
    } = document;
    let objects = BTreeMap::new();
    let mut resolver = Resolver::new(storage, state, principal, adapters, &objects, context);
    resolver.budget.project_budget = job;
    if let Some(job) = resolver.budget.project_budget.as_deref_mut() {
        crate::domain_preparation::prepare_environment(adapter, job)?;
    }
    // Query exposes the owner's author projection. An action has already been
    // authorized by domain.edit and may be valid without author-view rights.
    // Any actual source read, including the owner if requested as a source,
    // still checks asset.view in load/load_author.
    if request.is_none() {
        resolver.authorize(asset)?;
    }
    if request.is_some_and(|request| adapter.supports_noop_action(request)) {
        // A no-op proof must retain the same fully validated current source
        // closure as an ordinary candidate. Action-specific discovery can be
        // intentionally narrower (for example Inline code with a package pin).
        // Complete that closure with the same reader, permissions, budgets and
        // CAS evidence before asking the domain to prove authorship unchanged.
        resolver.validate_action_root(adapter, asset, bytes).await?;
    }
    for _ in 0..MAX_ROUNDS {
        let requirements = match request {
            Some(request) => {
                adapter.action_source_requirements(asset, bytes, request, &resolver.descriptors)?
            }
            None => adapter.query_source_requirements(asset, bytes, &resolver.descriptors)?,
        };
        let mut progress = false;
        match requirements {
            ProjectDomainRelationCheck::Complete => {
                if let Some(job) = resolver.budget.project_budget.as_deref_mut() {
                    verify_stored_objects_with_budget(
                        storage,
                        state.catalog.project_id,
                        &resolver.evidence.objects,
                        context,
                        job,
                    )
                    .await?;
                } else {
                    verify_stored_objects(storage, &resolver.evidence.objects, context).await?;
                }
                return Ok(resolver.descriptors);
            }
            ProjectDomainRelationCheck::Require(references) => {
                resolver.budget.requirements(references.len())?;
                for reference in &references {
                    progress |= resolver.load(reference).await?;
                }
            }
            ProjectDomainRelationCheck::RequireAuthor(references) => {
                resolver.budget.requirements(references.len())?;
                for reference in &references {
                    progress |= resolver.load_author(reference).await?;
                }
            }
        }
        if !progress {
            return Err(error(
                ProjectErrorCode::InvalidRequest,
                "domain query source requirements made no progress",
            ));
        }
    }
    Err(budget_error())
}

impl<'a, S: AsyncStorage> Resolver<'a, S> {
    fn new(
        storage: &'a S,
        state: &'a ProjectResourceState,
        principal: &'a PrincipalContext,
        adapters: &'a [Arc<dyn ProjectDomainAdapter>],
        new_objects: &'a BTreeMap<BlobId, Vec<u8>>,
        context: &'a OperationContext,
    ) -> Self {
        Self {
            storage,
            state,
            principal,
            adapters,
            new_objects,
            budget: Budget::new(context),
            descriptors: ProjectDomainDescriptors {
                project: Some(state.catalog.project_id),
                ..Default::default()
            },
            evidence: ProjectRelationEvidence::default(),
        }
    }

    fn authorize(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        self.budget.check()?;
        crate::external_plan::authorize(self.state, self.principal, "asset.view", Some(asset))
    }

    /// Even cache hits recheck the requested kind and full revision identity. This
    /// keeps a later, stricter request from inheriting an earlier permissive read.
    async fn load(
        &mut self,
        reference: &ProjectDomainAssetReference,
    ) -> Result<bool, ProjectCommandError> {
        self.authorize(reference.asset)?;
        let asset = self
            .state
            .catalog
            .assets
            .get(&reference.asset)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::TargetNotFound,
                    "relation asset is not active",
                )
            })?;
        if asset.id != reference.asset
            || reference
                .expected_kind
                .as_ref()
                .is_some_and(|kind| kind != &asset.kind)
        {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "relation asset kind or identity differs",
            ));
        }
        let revision = reference
            .pinned_revision
            .or(asset.current_revision)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::TargetNotFound,
                    "relation asset has no saved revision",
                )
            })?;
        let record = self.state.catalog.revisions.get(&revision).ok_or_else(|| {
            error(
                ProjectErrorCode::TargetNotFound,
                "relation revision is missing",
            )
        })?;
        if record.id != revision || record.asset_id != asset.id {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "relation revision belongs to another identity",
            ));
        }
        let mut content = record.blobs.iter().filter(|blob| blob.role == "content");
        let blob = content
            .next()
            .ok_or_else(|| invalid("relation revision has no content descriptor"))?;
        if content.next().is_some() {
            return Err(invalid(
                "relation revision has duplicate content descriptors",
            ));
        }
        if let Some(current) = asset.current_revision {
            self.descriptors.current.insert(asset.id, current);
        }
        if let Some(cached) = self.descriptors.saved.get(&(asset.id, revision)) {
            if cached.hash != blob.blob
                || cached.bytes.len() as u64 != blob.len
                || cached.kind != asset.kind
            {
                return Err(invalid("cached relation descriptor identity changed"));
            }
            self.budget.check()?;
            return Ok(false);
        }
        self.budget.descriptor(blob.len)?;
        // 匹配作者bytes可能触发lazy typed encode；目标领域的环境必须先由同一read job付款。
        if !self.new_objects.contains_key(&blob.blob)
            && self
                .state
                .working_copies
                .get(&asset.id)
                .is_some_and(|copy| copy.bytes.working_state().is_some())
        {
            if let Some(job) = self.budget.project_budget.as_deref_mut() {
                let mut matching = self
                    .adapters
                    .iter()
                    .filter(|adapter| adapter.supports(&asset.kind));
                let adapter = matching.next().ok_or_else(|| {
                    error(
                        ProjectErrorCode::Unsupported,
                        "exact source typed environment adapter missing",
                    )
                })?;
                if matching.next().is_some() {
                    return Err(invalid(
                        "exact source typed environment adapter is ambiguous",
                    ));
                }
                crate::domain_preparation::prepare_environment(adapter.as_ref(), job)?;
            }
        }
        let bytes: Arc<[u8]> = if let Some(bytes) = self.new_objects.get(&blob.blob) {
            verify_bytes(bytes, blob.blob, blob.len)?;
            Arc::from(bytes.as_slice())
        } else if let Some(copy) = self.state.working_copies.get(&asset.id).filter(|copy| {
            copy.bytes.len() as u64 == blob.len && BlobId::for_bytes(&copy.bytes) == blob.blob
        }) {
            // This is an exact saved object image, never a draft-by-asset fallback.
            Arc::from(copy.bytes.as_slice())
        } else {
            Arc::from(
                read_object_in(
                    self.storage,
                    self.state.catalog.project_id,
                    blob.blob,
                    blob.len,
                    self.budget.context,
                    self.budget.project_budget.as_deref_mut(),
                )
                .await?,
            )
        };
        self.budget.check()?;
        // Pinned dependencies may use a newer author format than their current revision.

        self.evidence.record_object(blob.blob, blob.len)?;
        self.evidence.assets.insert(asset.id);
        self.descriptors.saved.insert(
            (asset.id, revision),
            ProjectDomainDescriptor {
                asset: asset.id,
                revision,
                kind: asset.kind.clone(),
                hash: blob.blob,
                bytes,
            },
        );
        Ok(true)
    }

    async fn load_author(
        &mut self,
        reference: &ProjectDomainAssetReference,
    ) -> Result<bool, ProjectCommandError> {
        if reference.pinned_revision.is_some() {
            return self.load(reference).await;
        }
        self.authorize(reference.asset)?;
        let asset = self
            .state
            .catalog
            .assets
            .get(&reference.asset)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::TargetNotFound,
                    "author relation asset is not active",
                )
            })?;
        if asset.id != reference.asset
            || reference
                .expected_kind
                .as_ref()
                .is_some_and(|kind| kind != &asset.kind)
        {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "author relation asset identity or kind differs",
            ));
        }
        if let Some(cached) = self.descriptors.author.get(&asset.id) {
            if cached.kind != asset.kind || cached.saved_revision != asset.current_revision {
                return Err(invalid("cached author relation identity changed"));
            }
            return Ok(false);
        }
        let context = self
            .budget
            .context
            .clone()
            .with_budget(MAX_DESCRIPTOR_BYTES);
        let image = if let Some(job) = self.budget.project_budget.as_deref_mut() {
            crate::domain_query::read_document_image_with_budget(
                self.storage,
                self.state,
                self.principal,
                self.adapters,
                asset.id,
                &context,
                job,
            )
            .await?
        } else {
            crate::domain_query::read_document_image_with_context(
                self.storage,
                self.state,
                self.principal,
                self.adapters,
                asset.id,
                &context,
            )
            .await?
        };
        self.budget.descriptor(image.bytes.len() as u64)?;
        let hash = BlobId::for_bytes(&image.bytes);

        self.evidence.assets.insert(asset.id);
        self.descriptors.author.insert(
            asset.id,
            ProjectDomainAuthorDescriptor {
                project: self.state.catalog.project_id,
                asset: asset.id,
                kind: asset.kind.clone(),
                document_revision: image.revision,
                saved_revision: asset.current_revision,
                dirty: image.dirty,
                hash,
                bytes: Arc::from(image.bytes.as_slice()),
            },
        );
        self.budget.check()?;
        Ok(true)
    }

    async fn validate(
        &mut self,
        adapter: &dyn ProjectDomainAdapter,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        self.authorize(asset)?;
        self.validate_action_root(adapter, asset, bytes).await
    }

    // The owning action was already authorized by domain.edit. Do not add an
    // owner asset.view requirement; every actual source read still authorizes
    // independently in load/load_author, including a source back to this owner.
    async fn validate_action_root(
        &mut self,
        adapter: &dyn ProjectDomainAdapter,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        if let Some(job) = self.budget.project_budget.as_deref_mut() {
            crate::domain_preparation::prepare_environment(adapter, job)?;
        }
        self.evidence.assets.insert(asset);
        adapter.validate_document(bytes)?;

        self.budget.check()?;
        for _ in 0..MAX_ROUNDS {
            self.budget.check()?;
            let result = adapter.validate_relations(asset, bytes, &self.descriptors)?;
            self.budget.check()?;
            match result {
                ProjectDomainRelationCheck::Complete => return Ok(()),
                ProjectDomainRelationCheck::Require(references) => {
                    self.budget.requirements(references.len())?;
                    let mut progress = false;
                    for reference in &references {
                        progress |= self.load(reference).await?;
                    }
                    if !progress {
                        return Err(error(
                            ProjectErrorCode::AdapterFailure,
                            "relation validator requested no new descriptors",
                        ));
                    }
                }
                ProjectDomainRelationCheck::RequireAuthor(references) => {
                    self.budget.requirements(references.len())?;
                    let mut progress = false;
                    for reference in &references {
                        progress |= self.load_author(reference).await?;
                    }
                    if !progress {
                        return Err(error(
                            ProjectErrorCode::AdapterFailure,
                            "relation validator requested no new author descriptors",
                        ));
                    }
                }
            }
        }
        Err(budget_error())
    }

    async fn validate_root(
        &mut self,
        adapter: &dyn ProjectDomainAdapter,
        asset: &db::AssetRecord,
        author: Option<&[u8]>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(job) = self.budget.project_budget.as_deref_mut() {
            crate::domain_preparation::prepare_environment(adapter, job)?;
        }
        self.authorize(asset.id)?;
        let saved = if asset.current_revision.is_some() {
            self.budget.requirements(1)?;
            self.load(&ProjectDomainAssetReference {
                asset: asset.id,
                expected_kind: Some(asset.kind.clone()),
                pinned_revision: None,
            })
            .await?;
            let bytes = self
                .descriptors
                .get(asset.id, None)
                .ok_or_else(|| invalid("current relation descriptor was not resolved"))?
                .bytes
                .clone();
            self.validate(adapter, asset.id, &bytes).await?;
            Some(bytes)
        } else {
            None
        };
        if let Some(bytes) = author {
            if saved.as_deref() != Some(bytes) {
                self.budget.descriptor(bytes.len() as u64)?;
                self.validate(adapter, asset.id, bytes).await?;
            }
        } else if saved.is_none() {
            let bytes = adapter.create_document(asset.id)?;
            self.budget.descriptor(bytes.len() as u64)?;
            self.validate(adapter, asset.id, &bytes).await?;
        }
        self.budget.check()
    }
}

fn relation_adapter<'a>(
    adapters: &'a [Arc<dyn ProjectDomainAdapter>],
    kind: &AssetKind,
) -> Result<Option<&'a Arc<dyn ProjectDomainAdapter>>, ProjectCommandError> {
    let mut matched = adapters.iter().filter(|adapter| adapter.supports(kind));
    let Some(first) = matched.next() else {
        return Ok(None);
    };
    let mut enabled = first.validates_relations() && first.validates_relations_for_kind(kind);
    let mut ambiguous = false;
    for adapter in matched {
        ambiguous = true;
        enabled |= adapter.validates_relations() && adapter.validates_relations_for_kind(kind);
    }
    if enabled && ambiguous {
        return Err(error(
            ProjectErrorCode::AdapterFailure,
            "relation root has ambiguous domain adapters",
        ));
    }
    Ok(enabled.then_some(first))
}

/// Conservatively check every active opt-in domain root, including both its saved
/// baseline and dirty/initial author image. Existing dependency indexes need not be
/// complete. Domains that have not opted in cause no descriptor reads or callbacks.
pub(crate) async fn validate_candidate<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    new_objects: &BTreeMap<BlobId, Vec<u8>>,
    context: &OperationContext,
) -> Result<ProjectRelationEvidence, ProjectCommandError> {
    let mut resolver = Resolver::new(storage, state, principal, adapters, new_objects, context);
    resolver.budget.check()?;
    if !adapters.iter().any(|adapter| adapter.validates_relations()) {
        return Ok(resolver.evidence);
    }
    for asset in state.catalog.assets.values() {
        resolver.budget.check()?;
        let Some(adapter) = relation_adapter(adapters, &asset.kind)? else {
            continue;
        };
        let author = state
            .working_copies
            .get(&asset.id)
            .filter(|copy| copy.dirty || asset.current_revision.is_none())
            .map(|copy| copy.bytes.as_slice());
        resolver
            .validate_root(adapter.as_ref(), asset, author)
            .await?;
    }
    resolver.budget.check()?;
    Ok(resolver.evidence)
}

pub(crate) async fn validate_candidate_with_budget<'a, S: AsyncStorage>(
    storage: &'a S,
    state: &'a ProjectResourceState,
    principal: &'a PrincipalContext,
    adapters: &'a [Arc<dyn ProjectDomainAdapter>],
    new_objects: &'a BTreeMap<BlobId, Vec<u8>>,
    context: &'a OperationContext,
    job: &'a mut crate::reference_format::Budget,
) -> Result<ProjectRelationEvidence, ProjectCommandError> {
    let mut resolver = Resolver::new(storage, state, principal, adapters, new_objects, context);
    resolver.budget.project_budget = Some(job);
    resolver.budget.check()?;
    if !adapters.iter().any(|adapter| adapter.validates_relations()) {
        return Ok(resolver.evidence);
    }
    for asset in state.catalog.assets.values() {
        resolver.budget.check()?;
        let Some(adapter) = relation_adapter(adapters, &asset.kind)? else {
            continue;
        };
        if let Some(job) = resolver.budget.project_budget.as_deref_mut() {
            crate::domain_preparation::prepare_environment(adapter.as_ref(), job)?;
        }
        let author = state
            .working_copies
            .get(&asset.id)
            .filter(|copy| copy.dirty || asset.current_revision.is_none())
            .map(|copy| copy.bytes.as_slice());
        resolver
            .validate_root(adapter.as_ref(), asset, author)
            .await?;
    }
    resolver.budget.check()?;
    Ok(resolver.evidence)
}

pub(crate) async fn validate_document_with_budget<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset: AssetId,
    bytes: &[u8],
    new_objects: &BTreeMap<BlobId, Vec<u8>>,
    context: &OperationContext,
    job: &mut crate::reference_format::Budget,
) -> Result<ProjectRelationEvidence, ProjectCommandError> {
    validate_document_in(
        storage,
        state,
        principal,
        adapters,
        asset,
        bytes,
        new_objects,
        context,
        Some(job),
    )
    .await
}
async fn validate_document_in<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset: AssetId,
    bytes: &[u8],
    new_objects: &BTreeMap<BlobId, Vec<u8>>,
    context: &OperationContext,
    job: Option<&mut crate::reference_format::Budget>,
) -> Result<ProjectRelationEvidence, ProjectCommandError> {
    let mut resolver = Resolver::new(storage, state, principal, adapters, new_objects, context);
    resolver.budget.project_budget = job;
    resolver.authorize(asset)?;
    let record = state.catalog.assets.get(&asset).ok_or_else(|| {
        error(
            ProjectErrorCode::TargetNotFound,
            "relation root is not active",
        )
    })?;
    let Some(adapter) = relation_adapter(adapters, &record.kind)? else {
        return Ok(resolver.evidence);
    };
    resolver
        .validate_root(adapter.as_ref(), record, Some(bytes))
        .await?;
    resolver.budget.check()?;
    Ok(resolver.evidence)
}

/// Independently guard already-published CAS descriptors at the operation boundary.
/// This intentionally spends a separate bounded read budget: candidate validation
/// may have used matching in-memory bytes, which cannot establish CAS integrity.
pub(crate) async fn verify_stored_objects<S: AsyncStorage>(
    storage: &S,
    objects: &BTreeMap<BlobId, u64>,
    context: &OperationContext,
) -> Result<(), ProjectCommandError> {
    verify_stored_objects_in(storage, objects, context, None).await
}
pub(crate) async fn verify_stored_objects_with_budget<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    objects: &BTreeMap<BlobId, u64>,
    context: &OperationContext,
    job: &mut crate::reference_format::Budget,
) -> Result<(), ProjectCommandError> {
    verify_stored_objects_in(storage, objects, context, Some((project, job))).await
}
async fn verify_stored_objects_in<S: AsyncStorage>(
    storage: &S,
    objects: &BTreeMap<BlobId, u64>,
    context: &OperationContext,
    source: Option<(ProjectId, &mut crate::reference_format::Budget)>,
) -> Result<(), ProjectCommandError> {
    let mut budget = Budget::new(context);
    let project = source.map(|(project, job)| {
        budget.project_budget = Some(job);
        project
    });
    budget.check()?;
    for (&hash, &len) in objects {
        budget.descriptor(len)?;
        if let Some(project) = project {
            read_object_in(
                storage,
                project,
                hash,
                len,
                context,
                budget.project_budget.as_deref_mut(),
            )
            .await?;
        } else {
            read_object(storage, hash, len, context).await?;
        }
        budget.check()?;
    }
    Ok(())
}

pub(crate) async fn read_object_in<S: AsyncStorage>(
    storage: &S,
    project: ProjectId,
    hash: BlobId,
    len: u64,
    context: &OperationContext,
    job: Option<&mut crate::reference_format::Budget>,
) -> Result<Vec<u8>, ProjectCommandError> {
    let Some(job) = job.filter(|job| job.pack_is_bound()) else {
        return read_object(storage, hash, len, context).await;
    };
    context.check(len).map_err(storage_error)?;
    let result =
        crate::reference_format::read_packed_resource(storage, project, hash, len, job, context)
            .await;
    context.check(len).map_err(storage_error)?;
    result
}

pub(crate) async fn read_object<S: AsyncStorage>(
    storage: &S,
    hash: BlobId,
    len: u64,
    context: &OperationContext,
) -> Result<Vec<u8>, ProjectCommandError> {
    context.check(len).map_err(storage_error)?;
    let hex = hash.hex();
    let path = VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/objects/{}/{hex}", &hex[..2]),
    )
    .map_err(storage_error)?;
    let metadata = storage.metadata_async(&path).await.map_err(storage_error)?;
    context.check(len).map_err(storage_error)?;
    if metadata.is_directory || metadata.len != len {
        return Err(invalid("relation descriptor metadata integrity mismatch"));
    }
    let bounded = context.clone().with_budget(len);
    let bytes = storage
        .read_async(&path, &bounded)
        .await
        .map_err(storage_error)?;
    context.check(len).map_err(storage_error)?;
    verify_bytes(&bytes, hash, len)?;
    Ok(bytes)
}

fn verify_bytes(bytes: &[u8], hash: BlobId, len: u64) -> Result<(), ProjectCommandError> {
    if bytes.len() as u64 != len || BlobId::for_bytes(bytes) != hash {
        return Err(invalid("relation descriptor integrity mismatch"));
    }
    Ok(())
}

fn storage_error(error: StorageError) -> ProjectCommandError {
    let code = match error {
        StorageError::Cancelled => ProjectErrorCode::Cancelled,
        StorageError::BudgetExceeded { .. } | StorageError::SizeLimitExceeded { .. } => {
            ProjectErrorCode::BudgetExceeded
        }
        _ => ProjectErrorCode::OperationFailed,
    };
    ProjectCommandError::new(code, error.to_string())
}

fn error(code: ProjectErrorCode, message: &str) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}

fn invalid(message: &str) -> ProjectCommandError {
    error(ProjectErrorCode::InvalidRequest, message)
}

fn budget_error() -> ProjectCommandError {
    error(
        ProjectErrorCode::BudgetExceeded,
        "relation validation exceeds descriptor, byte, request, or round budget",
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyRule, SubjectSelector};
    use cell_semantics::{SemanticActionRequest, SemanticName};
    use cell_storage::{MemoryStorage, Storage};
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    type Check = dyn Fn(
            AssetId,
            &[u8],
            &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError>
        + Send
        + Sync;

    struct Adapter {
        enabled: bool,
        relation_kind: Option<AssetKind>,
        check: Box<Check>,
    }

    impl ProjectDomainAdapter for Adapter {
        fn domain(&self) -> SemanticName {
            "test.relations".parse().unwrap()
        }
        fn supports(&self, kind: &AssetKind) -> bool {
            if self.relation_kind.is_some() {
                matches!(kind, AssetKind::Material | AssetKind::Texture)
            } else {
                *kind == AssetKind::Custom("relations".into())
            }
        }
        fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            Ok(b"initial".to_vec())
        }
        fn apply_action(
            &self,
            _: AssetId,
            _: &[u8],
            _: u64,
            _: &SemanticActionRequest,
        ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
            Err(invalid("test adapter has no actions"))
        }
        fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
            Ok(())
        }
        fn validates_relations(&self) -> bool {
            self.enabled
        }
        fn validates_relations_for_kind(&self, kind: &AssetKind) -> bool {
            self.enabled && self.relation_kind.as_ref().is_none_or(|only| only == kind)
        }
        fn validate_relations(
            &self,
            asset: AssetId,
            bytes: &[u8],
            descriptors: &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
            (self.check)(asset, bytes, descriptors)
        }
    }

    fn adapter(
        check: impl Fn(
            AssetId,
            &[u8],
            &ProjectDomainDescriptors,
        ) -> Result<ProjectDomainRelationCheck, ProjectCommandError>
        + Send
        + Sync
        + 'static,
    ) -> Arc<dyn ProjectDomainAdapter> {
        Arc::new(Adapter {
            enabled: true,
            relation_kind: None,
            check: Box::new(check),
        })
    }

    #[test]
    fn kind_specific_relation_opt_in_keeps_other_supported_kinds_out_of_root_reads() {
        let selective: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter {
            enabled: true,
            relation_kind: Some(AssetKind::Material),
            check: Box::new(|_, _, _| panic!("selection does not perform descriptor I/O")),
        });
        let adapters = [selective.clone()];
        assert!(
            relation_adapter(&adapters, &AssetKind::Texture)
                .unwrap()
                .is_none()
        );
        assert!(Arc::ptr_eq(
            relation_adapter(&adapters, &AssetKind::Material)
                .unwrap()
                .unwrap(),
            &selective
        ));
        let legacy = [adapter(|_, _, _| Ok(ProjectDomainRelationCheck::Complete))];
        assert!(
            relation_adapter(&legacy, &AssetKind::Custom("relations".into()))
                .unwrap()
                .is_some()
        );
    }

    struct Fixture {
        state: ProjectResourceState,
        storage: MemoryStorage,
        principal: PrincipalContext,
        ids: SequenceIdGenerator,
        objects: BTreeMap<BlobId, Vec<u8>>,
    }

    impl Fixture {
        fn new() -> Self {
            let mut ids = SequenceIdGenerator::new(301_000);
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = db::ResourceCatalog::new(ids.generate(), "Relations");
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    "asset.view".parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
            Self {
                state: ProjectResourceState::new(catalog, Default::default()).unwrap(),
                storage: MemoryStorage::default(),
                principal,
                ids,
                objects: Default::default(),
            }
        }

        fn saved(&mut self, kind: AssetKind, bytes: &[u8]) -> (AssetId, AssetRevisionId) {
            let asset = self.ids.generate();
            let revision = self.ids.generate();
            let now = chrono::Utc::now();
            let hash = BlobId::for_bytes(bytes);
            self.state.catalog.assets.insert(
                asset,
                db::AssetRecord {
                    id: asset,
                    kind,
                    path: db::AssetPath::new(format!(
                        "descriptor-{}.bin",
                        self.state.catalog.assets.len()
                    ))
                    .unwrap(),
                    display_name: "Descriptor".into(),
                    tags: Default::default(),
                    current_revision: Some(revision),
                    created_at: now,
                    updated_at: now,
                },
            );
            self.state.catalog.revisions.insert(
                revision,
                db::AssetRevision {
                    id: revision,
                    asset_id: asset,
                    parent: None,
                    author: self.principal.principal(),
                    created_at: now,
                    message: "test".into(),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: hash,
                        len: bytes.len() as u64,
                    }],
                },
            );
            self.objects.insert(hash, bytes.to_vec());
            (asset, revision)
        }

        fn root(&mut self, bytes: &[u8]) -> (AssetId, AssetRevisionId) {
            self.saved(AssetKind::Custom("relations".into()), bytes)
        }

        fn draft(&mut self, asset: AssetId, bytes: &[u8]) {
            self.state.working_copies.insert(
                asset,
                crate::ProjectWorkingCopy {
                    domain: "test.relations".into(),
                    revision: 1,
                    bytes: bytes.to_vec().into(),
                    dirty: true,
                },
            );
        }

        async fn validate(
            &self,
            adapters: &[Arc<dyn ProjectDomainAdapter>],
        ) -> Result<ProjectRelationEvidence, ProjectCommandError> {
            validate_candidate(
                &self.storage,
                &self.state,
                &self.principal,
                adapters,
                &self.objects,
                &OperationContext::default(),
            )
            .await
        }
    }

    fn reference(asset: AssetId) -> ProjectDomainAssetReference {
        ProjectDomainAssetReference {
            asset,
            expected_kind: Some(AssetKind::Binary),
            pinned_revision: None,
        }
    }

    #[test]
    fn author_relations_use_dirty_and_never_saved_images_without_claiming_cas() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            let (root, _) = fixture.root(b"root");
            let (target, old_revision) = fixture.root(b"old target");
            fixture.draft(target, b"confirmed target");
            let validator = adapter(move |asset, _, descriptors| {
                if asset != root {
                    return Ok(ProjectDomainRelationCheck::Complete);
                }
                let Some(author) = descriptors.get_author(target) else {
                    return Ok(ProjectDomainRelationCheck::RequireAuthor(vec![
                        ProjectDomainAssetReference {
                            asset: target,
                            expected_kind: Some(AssetKind::Custom("relations".into())),
                            pinned_revision: None,
                        },
                    ]));
                };
                assert_eq!(author.asset, target);
                assert_eq!(&*author.bytes, b"confirmed target");
                assert_eq!(author.document_revision, 1);
                assert!(author.dirty);
                assert_eq!(author.hash, BlobId::for_bytes(b"confirmed target"));
                Ok(ProjectDomainRelationCheck::Complete)
            });
            let evidence = fixture
                .validate(std::slice::from_ref(&validator))
                .await
                .unwrap();
            assert!(evidence.assets.contains(&target));
            assert!(
                !evidence
                    .objects
                    .contains_key(&BlobId::for_bytes(b"confirmed target"))
            );
            fixture
                .state
                .catalog
                .assets
                .get_mut(&target)
                .unwrap()
                .current_revision = None;
            fixture.state.catalog.revisions.remove(&old_revision);
            let evidence = fixture.validate(&[validator]).await.unwrap();
            assert!(evidence.assets.contains(&target));
            assert!(
                !evidence
                    .objects
                    .contains_key(&BlobId::for_bytes(b"confirmed target"))
            );
        });
    }

    #[test]
    fn author_relation_pins_stay_saved_and_repeated_requests_fail() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            let (root, _) = fixture.root(b"root");
            let (target, revision) = fixture.root(b"saved target");
            fixture.draft(target, b"dirty target");
            let validator = adapter(move |asset, _, descriptors| {
                if asset != root {
                    return Ok(ProjectDomainRelationCheck::Complete);
                }
                let Some(saved) = descriptors.get(target, Some(revision)) else {
                    return Ok(ProjectDomainRelationCheck::RequireAuthor(vec![
                        ProjectDomainAssetReference {
                            asset: target,
                            expected_kind: None,
                            pinned_revision: Some(revision),
                        },
                    ]));
                };
                assert_eq!(&*saved.bytes, b"saved target");
                assert!(descriptors.get_author(target).is_none());
                Ok(ProjectDomainRelationCheck::Complete)
            });
            fixture.validate(&[validator]).await.unwrap();
            let repeated = adapter(move |_, _, _| {
                Ok(ProjectDomainRelationCheck::RequireAuthor(vec![
                    ProjectDomainAssetReference {
                        asset: target,
                        expected_kind: None,
                        pinned_revision: None,
                    },
                ]))
            });
            assert_eq!(
                fixture.validate(&[repeated]).await.unwrap_err().code,
                ProjectErrorCode::AdapterFailure
            );
        });
    }

    #[test]
    fn multiple_rounds_read_saved_candidates_and_include_both_root_images() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            let (root, _) = fixture.root(b"saved root");
            fixture.draft(root, b"dirty root");
            let (first, _) = fixture.saved(AssetKind::Binary, b"saved first");
            fixture.draft(first, b"unsaved first");
            let (second, _) = fixture.saved(AssetKind::Binary, b"saved second");
            let completed = Arc::new(Mutex::new(Vec::new()));
            let observed = completed.clone();
            let validator = adapter(move |asset, bytes, descriptors| {
                assert_eq!(asset, root);
                for dependency in [first, second] {
                    if descriptors.get(dependency, None).is_none() {
                        return Ok(ProjectDomainRelationCheck::Require(vec![reference(
                            dependency,
                        )]));
                    }
                }
                assert_eq!(
                    &*descriptors.get(first, None).unwrap().bytes,
                    b"saved first"
                );
                assert_eq!(
                    &*descriptors.get(second, None).unwrap().bytes,
                    b"saved second"
                );
                observed.lock().unwrap().push(bytes.to_vec());
                Ok(ProjectDomainRelationCheck::Complete)
            });
            let evidence = fixture.validate(&[validator]).await.unwrap();
            assert_eq!(evidence.assets, BTreeSet::from([root, first, second]));
            assert_eq!(
                evidence.objects,
                fixture
                    .objects
                    .iter()
                    .map(|(hash, bytes)| (*hash, bytes.len() as u64))
                    .collect()
            );
            assert_eq!(
                *completed.lock().unwrap(),
                vec![b"saved root".to_vec(), b"dirty root".to_vec()]
            );
            assert!(
                !evidence
                    .objects
                    .contains_key(&BlobId::for_bytes(b"unsaved first"))
            );
        });
    }

    #[test]
    fn repaired_draft_cannot_hide_invalid_saved_root_when_reading() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            let (root, _) = fixture.root(b"invalid saved relationship");
            fixture.draft(root, b"repaired draft");
            let validators = [adapter(|_, bytes, _| {
                if bytes == b"invalid saved relationship" {
                    Err(invalid("invalid saved relationship"))
                } else {
                    Ok(ProjectDomainRelationCheck::Complete)
                }
            })];
            let candidate = fixture.validate(&validators).await.unwrap_err();
            let reopened = validate_document(
                &fixture.storage,
                &fixture.state,
                &fixture.principal,
                &validators,
                root,
                b"repaired draft",
                &fixture.objects,
                &OperationContext::default(),
            )
            .await
            .unwrap_err();
            assert_eq!(candidate, reopened);
            assert_eq!(candidate.message, "invalid saved relationship");
        });
    }

    #[test]
    fn cached_reads_recheck_kind_and_historical_pin_does_not_replace_current() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            let (asset, current) = fixture.saved(AssetKind::Binary, b"current");
            let previous = fixture.ids.generate();
            let mut historical = fixture.state.catalog.revisions[&current].clone();
            historical.id = previous;
            historical.blobs[0].blob = BlobId::for_bytes(b"previous");
            historical.blobs[0].len = b"previous".len() as u64;
            fixture.state.catalog.revisions.insert(previous, historical);
            fixture
                .objects
                .insert(BlobId::for_bytes(b"previous"), b"previous".to_vec());
            let context = OperationContext::default();
            let mut resolver = Resolver::new(
                &fixture.storage,
                &fixture.state,
                &fixture.principal,
                &[],
                &fixture.objects,
                &context,
            );
            let mut requested = reference(asset);
            requested.pinned_revision = Some(previous);
            assert!(resolver.load(&requested).await.unwrap());
            assert!(resolver.descriptors.get(asset, None).is_none());
            assert_eq!(
                resolver
                    .descriptors
                    .get(asset, Some(previous))
                    .unwrap()
                    .revision,
                previous
            );
            requested.pinned_revision = None;
            assert!(resolver.load(&requested).await.unwrap());
            assert_eq!(
                resolver.descriptors.get(asset, None).unwrap().revision,
                current
            );
            assert!(!resolver.load(&requested).await.unwrap());
            requested.expected_kind = Some(AssetKind::Image);
            assert_eq!(
                resolver.load(&requested).await.unwrap_err().code,
                ProjectErrorCode::InvalidTarget
            );
            assert_eq!(resolver.evidence.objects.len(), 2);
        });
    }

    #[test]
    fn malformed_candidate_objects_and_duplicate_content_do_not_fall_back() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            let (root, revision) = fixture.root(b"saved");
            fixture.draft(root, b"saved");
            let validators = [adapter(|_, _, _| Ok(ProjectDomainRelationCheck::Complete))];
            let hash = BlobId::for_bytes(b"saved");
            fixture.objects.insert(hash, b"wrong".to_vec());
            assert_eq!(
                fixture.validate(&validators).await.unwrap_err().code,
                ProjectErrorCode::InvalidRequest
            );
            fixture.objects.insert(hash, b"saved".to_vec());
            let record = fixture.state.catalog.revisions.get_mut(&revision).unwrap();
            record.blobs.push(record.blobs[0].clone());
            let failure = fixture.validate(&validators).await.unwrap_err();
            assert!(failure.message.contains("duplicate content"));
        });
    }

    #[test]
    fn repeated_requirements_must_progress_and_are_counted_before_deduplication() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            fixture.root(b"root");
            let (dependency, _) = fixture.saved(AssetKind::Binary, b"dependency");
            let repeated = adapter(move |_, _, _| {
                Ok(ProjectDomainRelationCheck::Require(vec![reference(
                    dependency,
                )]))
            });
            let failure = fixture.validate(&[repeated]).await.unwrap_err();
            assert_eq!(failure.code, ProjectErrorCode::AdapterFailure);
            assert!(failure.message.contains("no new descriptors"));
            let empty = adapter(|_, _, _| Ok(ProjectDomainRelationCheck::Require(vec![])));
            assert_eq!(
                fixture.validate(&[empty]).await.unwrap_err().code,
                ProjectErrorCode::AdapterFailure
            );
            let excessive = adapter(move |_, _, _| {
                Ok(ProjectDomainRelationCheck::Require(vec![
                    reference(
                        dependency
                    );
                    MAX_READ_REQUIREMENTS
                        + 1
                ]))
            });
            assert_eq!(
                fixture.validate(&[excessive]).await.unwrap_err().code,
                ProjectErrorCode::BudgetExceeded
            );
        });
    }

    #[test]
    fn thirty_two_rounds_include_the_completing_validator_call() {
        pollster::block_on(async {
            for dependency_count in [MAX_ROUNDS - 1, MAX_ROUNDS] {
                let mut fixture = Fixture::new();
                fixture.root(b"root");
                let dependencies = (0..dependency_count)
                    .map(|index| {
                        fixture
                            .saved(AssetKind::Binary, format!("dependency {index}").as_bytes())
                            .0
                    })
                    .collect::<Vec<_>>();
                let calls = Arc::new(AtomicUsize::new(0));
                let observed = calls.clone();
                let validator = adapter(move |_, _, descriptors| {
                    observed.fetch_add(1, Ordering::Relaxed);
                    if let Some(dependency) = dependencies
                        .iter()
                        .find(|asset| descriptors.get(**asset, None).is_none())
                    {
                        Ok(ProjectDomainRelationCheck::Require(vec![reference(
                            *dependency,
                        )]))
                    } else {
                        Ok(ProjectDomainRelationCheck::Complete)
                    }
                });
                let result = fixture.validate(&[validator]).await;
                assert_eq!(calls.load(Ordering::Relaxed), MAX_ROUNDS);
                if dependency_count < MAX_ROUNDS {
                    assert!(result.is_ok());
                } else {
                    assert_eq!(result.unwrap_err().code, ProjectErrorCode::BudgetExceeded);
                }
            }
        });
    }

    #[test]
    fn byte_and_descriptor_budgets_cover_all_root_images_and_dependency_requests() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            let (root, _) = fixture.root(b"saved");
            fixture.draft(root, b"draft");
            let validators = [adapter(|_, _, _| Ok(ProjectDomainRelationCheck::Complete))];
            let context = OperationContext::default().with_budget(9);
            assert_eq!(
                validate_candidate(
                    &fixture.storage,
                    &fixture.state,
                    &fixture.principal,
                    &validators,
                    &fixture.objects,
                    &context
                )
                .await
                .unwrap_err()
                .code,
                ProjectErrorCode::BudgetExceeded
            );

            let context = OperationContext::default();
            let mut budget = Budget::new(&context);
            for _ in 0..4 {
                budget.descriptor(MAX_DESCRIPTOR_BYTES).unwrap();
            }
            assert_eq!(
                budget.descriptor(1).unwrap_err().code,
                ProjectErrorCode::BudgetExceeded
            );
            let mut budget = Budget::new(&context);
            assert_eq!(
                budget
                    .descriptor(MAX_DESCRIPTOR_BYTES + 1)
                    .unwrap_err()
                    .code,
                ProjectErrorCode::BudgetExceeded
            );
            for _ in 0..MAX_DESCRIPTORS {
                budget.descriptor(0).unwrap();
            }
            assert_eq!(
                budget.descriptor(0).unwrap_err().code,
                ProjectErrorCode::BudgetExceeded
            );
        });
    }

    #[test]
    fn ambiguous_adapter_cannot_hide_opt_in_and_disabled_domains_do_no_io() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            fixture.root(b"root");
            let disabled: Arc<dyn ProjectDomainAdapter> = Arc::new(Adapter {
                relation_kind: None,
                enabled: false,
                check: Box::new(|_, _, _| panic!("disabled validator called")),
            });
            let enabled = adapter(|_, _, _| Ok(ProjectDomainRelationCheck::Complete));
            assert_eq!(
                fixture
                    .validate(&[disabled.clone(), enabled])
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::AdapterFailure
            );
            fixture.objects.clear();
            fixture.state.catalog.revisions.clear();
            assert_eq!(
                fixture.validate(&[disabled]).await.unwrap(),
                ProjectRelationEvidence::default()
            );
        });
    }

    #[test]
    fn final_validator_cancellation_is_not_reported_as_success() {
        pollster::block_on(async {
            let mut fixture = Fixture::new();
            fixture.root(b"root");
            let context = OperationContext::default();
            let token = context.cancellation.clone();
            let validators = [adapter(move |_, _, _| {
                token.cancel();
                Ok(ProjectDomainRelationCheck::Complete)
            })];
            assert_eq!(
                validate_candidate(
                    &fixture.storage,
                    &fixture.state,
                    &fixture.principal,
                    &validators,
                    &fixture.objects,
                    &context
                )
                .await
                .unwrap_err()
                .code,
                ProjectErrorCode::Cancelled
            );
        });
    }

    #[test]
    fn stored_object_guard_detects_missing_and_same_length_corrupt_objects() {
        pollster::block_on(async {
            let storage = MemoryStorage::default();
            let context = OperationContext::default();
            let hash = BlobId::for_bytes(b"saved");
            let evidence = BTreeMap::from([(hash, 5)]);
            verify_stored_objects(&storage, &BTreeMap::new(), &context)
                .await
                .unwrap();
            assert_eq!(
                verify_stored_objects(&storage, &evidence, &context)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::OperationFailed
            );
            let hex = hash.hex();
            let path = VirtualPath::new(
                StorageScheme::Project,
                format!(".cell/objects/{}/{hex}", &hex[..2]),
            )
            .unwrap();
            storage.write_atomic(&path, b"saved", &context).unwrap();
            verify_stored_objects(&storage, &evidence, &context)
                .await
                .unwrap();
            storage.write_atomic(&path, b"wrong", &context).unwrap();
            assert_eq!(
                verify_stored_objects(&storage, &evidence, &context)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::InvalidRequest
            );
        });
    }
}

#[cfg(test)]
/// Validate one root's saved baseline and distinct supplied author image through
/// the same resolver as candidate publication. A repaired draft cannot hide a bad
/// saved baseline during reopen. The caller obtains and revision-binds the image.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn validate_document<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset: AssetId,
    bytes: &[u8],
    new_objects: &BTreeMap<BlobId, Vec<u8>>,
    context: &OperationContext,
) -> Result<ProjectRelationEvidence, ProjectCommandError> {
    validate_document_in(
        storage,
        state,
        principal,
        adapters,
        asset,
        bytes,
        new_objects,
        context,
        None,
    )
    .await
}

