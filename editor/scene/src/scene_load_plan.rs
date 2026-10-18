//! Complete authorized descriptor graph followed by bounded, disposable payload batches.
//! A step never changes author data. Native hosts may run each step on their existing read worker;
//! Web hosts should supply a real event-loop yield to `step_with_yield`.
use super::*;
use std::collections::BTreeSet;
use std::future::Future;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneResourceReadiness {
    Pending,
    Ready,
    NotRequested,
    /// Only missing/corrupt payloads or canonical CPU decode failures are isolated here.
    Failed(Error),
}
#[derive(Clone, Copy, Debug)]
pub struct SceneLoadStepBudget {
    /// Sum of admitted blob lengths this step. Already accepted snapshot blobs cost zero;
    /// external cache hits conservatively reserve their descriptor length. Never exceeded.
    /// The query port reads whole blobs; an oversized blob is reported, never silently admitted.
    pub max_payload_bytes: u64,
    /// Each blob validation/read and each resource CPU preparation consumes one object slot.
    pub max_objects: usize,
}
impl Default for SceneLoadStepBudget {
    fn default() -> Self {
        Self {
            max_payload_bytes: 16 * 1024 * 1024,
            max_objects: 8,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneLoadProgress {
    pub processed_objects: usize,
    /// Full immutable descriptor/use-index proofs built lazily for visited payload resources.
    pub payload_metadata_validations: usize,
    pub admitted_payload_bytes: u64,
    pub payload_bytes_read: u64,
    pub residency_generation: u64,
    pub pending_resources: usize,
    pub failed_resources: usize,
    /// Present when all remaining work needs a larger whole-blob IO budget. The host can
    /// explicitly admit a larger background batch; this is not a GPU frame-upload allowance.
    pub minimum_required_payload_bytes: Option<u64>,
    pub complete: bool,
}
struct ResidencyCandidate {
    project: ProjectId,
    project_revision: ProjectRevision,
    blocks: BTreeMap<BlobId, Arc<[u8]>>,
    audios: BTreeMap<ResourceVersion, Arc<[u8]>>,
    prepared: crate::PreparedResources,
    readiness: BTreeMap<ResourceVersion, SceneResourceReadiness>,
    stats: SceneSnapshotStats,
    residency_generation: u64,
}
#[derive(Clone)]
struct PayloadTask {
    version: ResourceVersion,
    document: Arc<AssetDocument>,
    next_block: usize,
}
#[derive(Clone)]
struct AudioPayloadTask {
    version: ResourceVersion,
    content: db::BlobReference,
}
pub(super) struct SceneLoadDescriptors {
    pub documents: Vec<(ResourceVersion, AssetDocument)>,
    pub audio_resources: Vec<ResourceVersion>,
    pub requested_textures: BTreeSet<ResourceVersion>,
}
/// An owned plan returned after the descriptor/reference graph is frozen and validated.
/// Raw audio remains Pending until a bounded step authorizes its exact content. Public snapshots
/// are immutable borrows; callers cannot mutate the internal proof.
#[derive(Clone)]
pub struct SceneLoadPlan {
    snapshot: SceneResourceSnapshot,
    documents: BTreeMap<ResourceVersion, Arc<AssetDocument>>,
    tasks: VecDeque<PayloadTask>,
    audio_tasks: VecDeque<AudioPayloadTask>,
    requested_textures: BTreeSet<ResourceVersion>,
    catalog: SceneProjectionCatalog,
    author: SceneAuthorInput,
    limits: SceneSnapshotLimits,
    context: OperationContext,
    cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    fatal: Option<Error>,
}
impl std::fmt::Debug for SceneLoadPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneLoadPlan")
            .field("project", &self.snapshot.project)
            .field("scene", &self.snapshot.scene_asset)
            .field(
                "pending_resources",
                &(self.tasks.len() + self.audio_tasks.len()),
            )
            .field("residency_generation", &self.snapshot.residency_generation)
            .field("fatal", &self.fatal)
            .finish()
    }
}
impl SceneLoadPlan {
    pub async fn describe(
        port: &dyn ProjectSessionQueryPort,
        scene_asset: AssetId,
        request: SceneSnapshotRequest,
        demand: cell_3d::display::ResourceDemand,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<Self, Error> {
        let reader = ProjectSceneReadPort::new(port);
        Self::describe_with_reader(&reader, scene_asset, request, demand, cache).await
    }
    pub async fn describe_with_reader(
        reader: &dyn SceneSnapshotReadPort,
        scene_asset: AssetId,
        request: SceneSnapshotRequest,
        demand: cell_3d::display::ResourceDemand,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<Self, Error> {
        SceneResourceSnapshot::describe_plan(reader, scene_asset, request, demand, cache)
            .await
            .map_err(|cause| Error::new(
                cause.code(), cause.operation(),
                format!("[author/catalog] descriptor plan not yet confirmed; confirmed_payload_bytes=0: {}", cause.provider_message()),
            ))
    }
    pub(super) fn new(
        mut snapshot: SceneResourceSnapshot,
        descriptors: SceneLoadDescriptors,
        catalog: SceneProjectionCatalog,
        author: SceneAuthorInput,
        limits: SceneSnapshotLimits,
        context: OperationContext,
        cache: Option<Arc<crate::resource_cache::ResourceCache>>,
    ) -> Result<Self, Error> {
        let SceneLoadDescriptors {
            documents,
            audio_resources,
            requested_textures,
        } = descriptors;
        snapshot.prepared.cache = cache.clone();
        let mut tasks = VecDeque::new();
        let mut unique = BTreeMap::new();
        let mut unique_bytes = 0;
        let mut retained_documents = BTreeMap::new();
        let mut audio_tasks = VecDeque::new();

        for (version, document) in documents {
            let document = Arc::new(document);
            retained_documents.insert(version, document.clone());
            let requested = !matches!(document.data, AssetData::Texture(_))
                || requested_textures.contains(&version);
            if requested {
                for block in document.blobs() {
                    if let Some(len) = unique.insert(block.blob, block.len) {
                        if len != block.len {
                            return Err(invalid("same blob has inconsistent descriptor lengths"));
                        }
                    } else {
                        unique_bytes =
                            checked_bytes(unique_bytes, block.len, limits.max_resource_bytes)?;
                        if unique.len() > limits.max_blocks {
                            return Err(error(Code::BudgetExceeded, "resource blocks"));
                        }
                    }
                }
            }
            let needs_work = !document.blobs().is_empty()
                || matches!(document.data, AssetData::Model(_) | AssetData::Texture(_));
            let readiness = if !requested {
                SceneResourceReadiness::NotRequested
            } else if needs_work {
                tasks.push_back(PayloadTask {
                    version,
                    document,
                    next_block: 0,
                });
                SceneResourceReadiness::Pending
            } else {
                SceneResourceReadiness::Ready
            };
            snapshot.readiness.insert(version, readiness);
        }
        for version in audio_resources {
            let record = catalog
                .revisions
                .get(&version.revision)
                .filter(|record| record.id == version.revision && record.asset_id == version.asset)
                .ok_or_else(|| invalid("audio revision owner mismatch"))?;
            let mut contents = record.blobs.iter().filter(|blob| blob.role == "content");
            let content = contents
                .next()
                .ok_or_else(|| invalid("audio has no content role"))?;
            if contents.next().is_some()
                || content.len > limits.max_resource_bytes.min(64 * 1024 * 1024)
            {
                return Err(error(Code::BudgetExceeded, "audio content"));
            }
            if let Some(len) = unique.insert(content.blob, content.len) {
                if len != content.len {
                    return Err(invalid("same blob has inconsistent descriptor lengths"));
                }
            } else {
                unique_bytes = checked_bytes(unique_bytes, content.len, limits.max_resource_bytes)?;
                if unique.len() > limits.max_blocks {
                    return Err(error(Code::BudgetExceeded, "resource blocks"));
                }
            }
            audio_tasks.push_back(AudioPayloadTask {
                version,
                content: content.clone(),
            });
            snapshot
                .readiness
                .insert(version, SceneResourceReadiness::Pending);
        }
        Ok(Self {
            snapshot,
            documents: retained_documents,
            tasks,
            audio_tasks,
            requested_textures,
            catalog,
            author,
            limits,
            context,
            cache,
            fatal: None,
        })
    }
    /// Resume an open document's immutable plan under a new read lifetime. Each subsequent
    /// step still reauthorizes the frozen project, author document and resource identities.
    pub fn resume(&mut self, context: OperationContext) -> Result<(), Error> {
        if let Some(error) = &self.fatal {
            return Err(error.clone());
        }
        self.context = context;
        Ok(())
    }

    /// Carry a fully completed descriptor plan across a Project-only revision
    /// after the caller proves a continuous isolated Diff chain. Recheck the
    /// retained Catalog graph and every source version before changing any
    /// proof; future demand expansion then reads at the new project revision.
    pub fn rebase_unrelated_project_revision(
        &mut self,
        new_revision: ProjectRevision,
        catalog: db::ResourceCatalog,
    ) -> Result<(), Error> {
        let catalog = SceneProjectionCatalog::from_project_records(catalog)?;
        if !self.is_complete()
            || new_revision.value() <= self.snapshot.project_revision.value()
            || self.snapshot.project_revision != self.author.document.project_revision
            || self.author.document.project != self.snapshot.project
            || self.author.document.asset != self.snapshot.scene_asset
            || catalog.project_id != self.snapshot.project
            || self.catalog.dependencies != catalog.dependencies
            || catalog
                .assets
                .get(&self.snapshot.scene_asset)
                .is_none_or(|record| {
                    self.catalog.assets.get(&self.snapshot.scene_asset) != Some(record)
                })
            || self
                .documents
                .keys()
                .chain(self.snapshot.audios.keys())
                .any(|version| {
                    catalog
                        .revisions
                        .get(&version.revision)
                        .is_none_or(|record| {
                            record.asset_id != version.asset
                                || self.catalog.revisions.get(&version.revision) != Some(record)
                        })
                })
            || self
                .snapshot
                .current_versions
                .iter()
                .any(|(asset, version)| {
                    catalog
                        .assets
                        .get(asset)
                        .is_none_or(|record| record.current_revision != Some(version.revision))
                })
        {
            return Err(invalid(
                "Scene load plan cannot rebase across changed sources",
            ));
        }
        self.snapshot.project_revision = new_revision;
        self.author.document.project_revision = new_revision;
        if let SceneSourceProvenance::Author {
            project_revision, ..
        } = &mut self.author.provenance
        {
            *project_revision = new_revision;
        }
        if let Some(source) = self.snapshot.provenance.as_mut()
            && let SceneSourceProvenance::Author {
                project_revision, ..
            } = &mut source.author
        {
            *project_revision = new_revision;
        }
        self.catalog = catalog;
        Ok(())
    }

    /// Expand visual residency without rereading descriptors or dropping already ready data.
    /// Lower quality is a render preference: resources remain retained until document close.
    pub fn request_demand(
        &mut self,
        requested: cell_3d::display::ResourceDemand,
    ) -> Result<bool, Error> {
        use cell_3d::display::ResourceDemand;
        if let Some(error) = &self.fatal {
            return Err(error.clone());
        }
        let old = self.snapshot.demand;
        let demand = ResourceDemand {
            alpha_coverage: old.alpha_coverage || requested.alpha_coverage,
            base_color: old.base_color || requested.base_color,
            pbr_maps: old.pbr_maps || requested.pbr_maps,
            matcap: old.matcap || requested.matcap,
            studio_ibl: old.studio_ibl || requested.studio_ibl,
        };
        if demand == old {
            return Ok(false);
        }
        let active: BTreeSet<_> = self
            .snapshot
            .projection
            .draws
            .iter()
            .filter_map(|draw| {
                draw.material
                    .and_then(|r| self.snapshot.material_version(r))
            })
            .collect();
        let mut textures = demanded_textures(
            demand,
            self.snapshot
                .materials
                .iter()
                .filter(|(v, _)| active.contains(v))
                .map(|(_, m)| m.as_ref()),
            self.snapshot.effects.values().map(AsRef::as_ref),
            |r| self.snapshot.resolve_version(r),
        );
        if demand == ResourceDemand::FULL {
            textures.extend(self.snapshot.textures.keys().copied());
        }
        textures.extend(self.requested_textures.iter().copied());
        // Admit the union before changing any readiness, task or demand state.
        let mut unique = BTreeMap::new();
        let mut bytes = 0;
        for (version, document) in &self.documents {
            if matches!(document.data, AssetData::Texture(_)) && !textures.contains(version) {
                continue;
            }
            for block in document.blobs() {
                if let Some(len) = unique.insert(block.blob, block.len) {
                    if len != block.len {
                        return Err(invalid("same blob has inconsistent descriptor lengths"));
                    }
                } else {
                    bytes = checked_bytes(bytes, block.len, self.limits.max_resource_bytes)?;
                    if unique.len() > self.limits.max_blocks {
                        return Err(error(Code::BudgetExceeded, "resource blocks"));
                    }
                }
            }
        }
        for version in &textures {
            if self.snapshot.readiness.get(version) == Some(&SceneResourceReadiness::NotRequested) {
                let document = self
                    .documents
                    .get(version)
                    .ok_or_else(|| invalid("missing texture descriptor"))?
                    .clone();
                self.tasks.push_back(PayloadTask {
                    version: *version,
                    document,
                    next_block: 0,
                });
                self.snapshot
                    .readiness
                    .insert(*version, SceneResourceReadiness::Pending);
            }
        }
        self.requested_textures = textures;
        self.snapshot.demand = demand;
        self.snapshot.residency_generation += 1;
        Ok(true)
    }
    /// View priority only, not an author edit. Ready/unknown versions are ignored.
    pub fn prioritize_resources(&mut self, versions: &[ResourceVersion]) -> Result<(), Error> {
        if versions.len() > self.limits.max_resources {
            return Err(error(Code::BudgetExceeded, "resource priority entries"));
        }
        let priorities: BTreeMap<_, _> = versions
            .iter()
            .enumerate()
            .map(|(rank, version)| (*version, rank))
            .collect();
        self.tasks
            .make_contiguous()
            .sort_by_key(|task| priorities.get(&task.version).copied().unwrap_or(usize::MAX));
        self.audio_tasks
            .make_contiguous()
            .sort_by_key(|task| priorities.get(&task.version).copied().unwrap_or(usize::MAX));
        Ok(())
    }
    pub fn snapshot(&self) -> &SceneResourceSnapshot {
        &self.snapshot
    }
    /// Transfer verified residency after a fresh descriptor/author authorization. Transform
    /// edits keep exact versions and descriptors, so they publish a complete picture immediately.
    pub fn reuse_residency(&mut self, previous: &Self) {
        if self.snapshot.project != previous.snapshot.project {
            return;
        }
        if !match (&self.cache, &previous.cache) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        } {
            return;
        }
        let versions: BTreeSet<_> = self
            .documents
            .iter()
            .filter(|(v, d)| {
                previous.documents.get(v) == Some(d)
                    && self.snapshot.readiness.get(v) != Some(&SceneResourceReadiness::NotRequested)
            })
            .map(|(v, _)| *v)
            .collect();
        for version in &versions {
            let document = &self.documents[version];
            for block in document.blobs() {
                if let Some(bytes) = previous.snapshot.blocks.get(&block.blob)
                    && !self.snapshot.blocks.contains_key(&block.blob)
                {
                    self.snapshot.blocks.insert(block.blob, bytes.clone());
                    self.snapshot.stats.unique_resource_bytes += block.len;
                    self.snapshot.stats.reused_resource_bytes += block.len;
                }
            }
            if previous.snapshot.readiness.get(version) == Some(&SceneResourceReadiness::Ready) {
                self.snapshot
                    .readiness
                    .insert(*version, SceneResourceReadiness::Ready);
            }
        }
        self.snapshot
            .prepared
            .extend(previous.snapshot.prepared.retain_versions(&versions));
        self.tasks.retain(|task| {
            self.snapshot.readiness.get(&task.version) != Some(&SceneResourceReadiness::Ready)
        });
        // Avoid a generation regression when a newly authorized author frame reuses its payloads.
        self.snapshot.residency_generation = previous.snapshot.residency_generation + 1;
    }
    pub fn is_complete(&self) -> bool {
        self.tasks.is_empty() && self.audio_tasks.is_empty() && self.fatal.is_none()
    }
    pub fn fatal_error(&self) -> Option<&Error> {
        self.fatal.as_ref()
    }
    /// Strict compatibility completion: a failed payload still makes the old all-at-once API fail.
    pub fn into_complete_snapshot(self) -> Result<SceneResourceSnapshot, Error> {
        if let Some(error) = self.fatal {
            return Err(error);
        }
        if !self.tasks.is_empty() || !self.audio_tasks.is_empty() {
            return Err(error(Code::Busy, "scene payload plan is incomplete"));
        }
        if let Some(error) = self
            .snapshot
            .readiness
            .values()
            .find_map(|state| match state {
                SceneResourceReadiness::Failed(error) => Some(error.clone()),
                _ => None,
            })
        {
            return Err(error);
        }
        Ok(self.snapshot)
    }
    pub async fn step(
        &mut self,
        port: &dyn ProjectSessionQueryPort,
        budget: SceneLoadStepBudget,
        previous: Option<&SceneResourceSnapshot>,
    ) -> Result<SceneLoadProgress, Error> {
        let reader = ProjectSceneReadPort::new(port);
        self.step_with_reader(&reader, budget, previous).await
    }
    /// The callback is awaited before every admitted blob/preparation job and after preparation.
    /// It must yield to a browser macrotask/frame when used on Web. A ready Future does not yield.
    /// One canonical resource preparation is still synchronous in this first migration phase.
    pub async fn step_with_yield<Y, F>(
        &mut self,
        port: &dyn ProjectSessionQueryPort,
        budget: SceneLoadStepBudget,
        previous: Option<&SceneResourceSnapshot>,
        yield_to_host: Y,
    ) -> Result<SceneLoadProgress, Error>
    where
        Y: FnMut() -> F,
        F: Future<Output = ()>,
    {
        let reader = ProjectSceneReadPort::new(port);
        self.step_with_reader_yield(&reader, budget, previous, yield_to_host)
            .await
    }
    pub async fn step_with_reader(
        &mut self,
        reader: &dyn SceneSnapshotReadPort,
        budget: SceneLoadStepBudget,
        previous: Option<&SceneResourceSnapshot>,
    ) -> Result<SceneLoadProgress, Error> {
        self.step_with_reader_yield(reader, budget, previous, || std::future::ready(()))
            .await
    }
    pub async fn step_with_reader_yield<Y, F>(
        &mut self,
        port: &dyn SceneSnapshotReadPort,
        budget: SceneLoadStepBudget,
        previous: Option<&SceneResourceSnapshot>,
        mut yield_to_host: Y,
    ) -> Result<SceneLoadProgress, Error>
    where
        Y: FnMut() -> F,
        F: Future<Output = ()>,
    {
        if let Some(error) = &self.fatal {
            return Err(error.clone());
        }
        if budget.max_objects == 0 || budget.max_payload_bytes == 0 {
            return Err(error(
                Code::InvalidRequest,
                "scene load step budgets must be positive",
            ));
        }
        let result = self
            .step_inner(port, budget, previous, &mut yield_to_host)
            .await
            .map_err(|cause| {
                let stats = self.snapshot.stats;
                Error::new(cause.code(), cause.operation(), format!(
                    "[step] confirmed_descriptor_bytes={} confirmed_payload_bytes={} confirmed_authorization_bytes={} pending_resources={}: {}",
                    stats.descriptor_bytes_read, stats.resource_bytes_read,
                    stats.authorization_bytes_read, self.tasks.len() + self.audio_tasks.len(),
                    cause.provider_message(),
                ))
            });
        // A Busy read has not completed this atomic batch. Keep the last accepted
        // residency and the original task cursors so the same plan can resume.
        // Cancellation, permission, identity and budget failures remain terminal.
        if let Err(error) = &result
            && error.code() != Code::Busy
        {
            self.fatal = Some(error.clone());
        }
        result
    }
    async fn step_inner<Y, F>(
        &mut self,
        port: &dyn SceneSnapshotReadPort,
        budget: SceneLoadStepBudget,
        previous: Option<&SceneResourceSnapshot>,
        yield_to_host: &mut Y,
    ) -> Result<SceneLoadProgress, Error>
    where
        Y: FnMut() -> F,
        F: Future<Output = ()>,
    {
        // Copy only Arc-backed residency maps; do not clone Scene author text/projection per job.
        let mut candidate = ResidencyCandidate {
            project: self.snapshot.project,
            project_revision: self.snapshot.project_revision,
            blocks: self.snapshot.blocks.clone(),
            audios: self.snapshot.audios.clone(),
            prepared: self.snapshot.prepared.clone(),
            readiness: self.snapshot.readiness.clone(),
            stats: self.snapshot.stats,
            residency_generation: self.snapshot.residency_generation,
        };
        let mut tasks = self.tasks.clone();
        let mut audio_tasks = self.audio_tasks.clone();
        // Stable immutable owners for this batch: popping/requeueing the candidate tasks cannot
        // invalidate these borrows. Do not validate untouched resources in a small batch.
        let document_borrows: BTreeMap<_, _> = self
            .tasks
            .iter()
            .map(|task| (task.version, task.document.as_ref()))
            .collect();
        let mut validated_documents =
            BTreeMap::<ResourceVersion, ValidatedAssetDocument<'_>>::new();

        let mut loader = Loader {
            port,
            project: candidate.project,
            revision: candidate.project_revision,
            limits: self.limits,
            context: self.context.clone(),
            stats: candidate.stats,
            cache: self.cache.clone(),
        };
        self.authorize(&mut loader).await?;
        let before_read = loader.stats.resource_bytes_read;
        let mut progress = SceneLoadProgress::default();
        let mut authorized = BTreeSet::new();
        let mut skipped = 0;
        while progress.processed_objects < budget.max_objects && !tasks.is_empty() {
            let task = tasks.pop_front().unwrap();
            let block = task.document.blobs().get(task.next_block).cloned();
            let cost = block
                .as_ref()
                .filter(|block| !candidate.blocks.contains_key(&block.blob))
                .map_or(0, |block| block.len);
            if cost > budget.max_payload_bytes - progress.admitted_payload_bytes {
                tasks.push_back(task);
                skipped += 1;
                if skipped >= tasks.len() {
                    break;
                }
                continue;
            }
            skipped = 0;
            yield_to_host().await;
            loader.check()?;
            if authorized.insert(task.version) {
                self.authorize_resource(&mut loader, task.version).await?;
            }
            progress.processed_objects += 1;
            progress.admitted_payload_bytes += cost;
            if let Some(block) = block.as_ref() {
                let validated = match validated_documents.entry(task.version) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let document = *document_borrows
                            .get(&task.version)
                            .ok_or_else(|| invalid("missing immutable payload descriptor"))?;
                        let proof = document.validated().map_err(invalid)?;
                        progress.payload_metadata_validations += 1;
                        entry.insert(proof)
                    }
                };
                let unique_before = loader.stats.unique_resource_bytes;
                let result = loader
                    .asset_payload_block(
                        task.version,
                        validated,
                        block,
                        &mut candidate.blocks,
                        previous
                            .filter(|p| p.project == candidate.project)
                            .map(|p| &p.blocks),
                    )
                    .await;
                match result {
                    Ok(()) => {
                        let mut task = task;
                        task.next_block += 1;
                        // Publish a resource whose final block arrived before starting another IO.
                        if task.next_block == task.document.blobs().len() {
                            tasks.push_front(task);
                        } else {
                            tasks.push_back(task);
                        }
                    }
                    Err(error) if local_payload_failure(&error) => {
                        loader.stats.unique_resource_bytes = unique_before;
                        candidate
                            .readiness
                            .insert(task.version, SceneResourceReadiness::Failed(error));
                    }
                    Err(error) => return Err(error),
                }
            } else {
                let result = self
                    .prepare_resource(&candidate, task.version, &task.document, &loader.context)
                    .await;
                match result {
                    Ok(prepared) => {
                        candidate.prepared.extend(prepared);
                        candidate
                            .readiness
                            .insert(task.version, SceneResourceReadiness::Ready);
                    }
                    Err(error)
                        if error.code() == Code::InvalidRequest
                            && error.operation() == "prepare shared CPU resources" =>
                    {
                        candidate
                            .readiness
                            .insert(task.version, SceneResourceReadiness::Failed(error));
                    }
                    Err(error) => return Err(error),
                }
                yield_to_host().await;
            }
        }
        skipped = 0;
        while progress.processed_objects < budget.max_objects && !audio_tasks.is_empty() {
            let task = audio_tasks.pop_front().unwrap();
            let cost = task.content.len;
            if cost > budget.max_payload_bytes - progress.admitted_payload_bytes {
                audio_tasks.push_back(task);
                skipped += 1;
                if skipped >= audio_tasks.len() {
                    break;
                }
                continue;
            }
            skipped = 0;
            yield_to_host().await;
            loader.check()?;
            progress.processed_objects += 1;
            progress.admitted_payload_bytes += cost;
            // No cached bytes bypass authorization: the port checks asset.view for the exact
            // frozen revision, and Loader validates the response identity, role and digest.
            let result = loader
                .raw_content_payload_from_catalog(task.version, cost, &self.catalog)
                .await;
            match result {
                Ok((bytes, digest)) => {
                    if digest != task.content.blob {
                        candidate.readiness.insert(
                            task.version,
                            SceneResourceReadiness::Failed(payload_invalid(
                                "audio content disagrees with frozen Catalog",
                            )),
                        );
                    } else {
                        candidate.audios.insert(task.version, Arc::from(bytes));
                        candidate
                            .readiness
                            .insert(task.version, SceneResourceReadiness::Ready);
                    }
                }
                Err(error) if local_payload_failure(&error) => {
                    candidate
                        .readiness
                        .insert(task.version, SceneResourceReadiness::Failed(error));
                }
                Err(error) => return Err(error),
            }
            yield_to_host().await;
        }
        self.authorize(&mut loader).await?;
        candidate.stats = loader.stats;
        if progress.processed_objects > 0 {
            candidate.residency_generation = candidate
                .residency_generation
                .checked_add(1)
                .ok_or_else(|| error(Code::BudgetExceeded, "residency generation exhausted"))?;
        }
        progress.payload_bytes_read = loader.stats.resource_bytes_read - before_read;
        progress.pending_resources = tasks.len() + audio_tasks.len();
        progress.failed_resources = candidate
            .readiness
            .values()
            .filter(|r| matches!(r, SceneResourceReadiness::Failed(_)))
            .count();
        progress.complete = tasks.is_empty() && audio_tasks.is_empty();
        progress.residency_generation = candidate.residency_generation;
        if progress.processed_objects == 0 && !progress.complete {
            progress.minimum_required_payload_bytes = tasks
                .iter()
                .filter_map(|task| task.document.blobs().get(task.next_block).map(|b| b.len))
                .chain(audio_tasks.iter().map(|task| task.content.len))
                .min();
        }
        drop(validated_documents);
        drop(document_borrows);
        self.snapshot.blocks = candidate.blocks;
        self.snapshot.audios = candidate.audios;
        self.snapshot.prepared = candidate.prepared;
        self.snapshot.readiness = candidate.readiness;
        self.snapshot.stats = candidate.stats;
        self.snapshot.residency_generation = candidate.residency_generation;
        self.tasks = tasks;
        self.audio_tasks = audio_tasks;
        Ok(progress)
    }
    async fn prepare_resource(
        &self,
        snapshot: &ResidencyCandidate,
        version: ResourceVersion,
        document: &AssetDocument,
        context: &OperationContext,
    ) -> Result<crate::PreparedResources, Error> {
        let mut models = BTreeMap::new();
        let mut textures = BTreeMap::new();
        match &document.data {
            AssetData::Model(_) => {
                models.insert(version, self.snapshot.effect_models[&version].clone());
            }
            AssetData::Texture(_) => {
                textures.insert(version, self.snapshot.textures[&version].clone());
            }
            _ => return Ok(Default::default()),
        }
        crate::PreparedResources::prepare(
            self.cache.clone(),
            &models,
            &textures,
            &self.requested_textures,
            &snapshot.blocks,
            context,
        )
        .await
        .map_err(editor_resources::into_project_error)
    }
    async fn authorize(&self, loader: &mut Loader<'_>) -> Result<(), Error> {
        loader.check()?;
        check_generation(
            loader.port,
            self.snapshot.project,
            self.snapshot.project_revision,
            loader.context.clone(),
        )
        .await?;
        let before = loader.stats.descriptor_bytes_read;
        let old_limit = loader.limits.max_descriptor_bytes;
        loader.limits.max_descriptor_bytes = u64::MAX;
        let result = loader.author(self.snapshot.scene_asset).await;
        loader.limits.max_descriptor_bytes = old_limit;
        account_checkpoint(loader, before)?;
        if result? != self.author {
            return Err(error(
                Code::RevisionConflict,
                "author input changed during progressive scene load",
            ));
        }
        check_generation(
            loader.port,
            self.snapshot.project,
            self.snapshot.project_revision,
            loader.context.clone(),
        )
        .await
    }
    async fn authorize_resource(
        &self,
        loader: &mut Loader<'_>,
        version: ResourceVersion,
    ) -> Result<(), Error> {
        let before = loader.stats.descriptor_bytes_read;
        let old_limit = loader.limits.max_descriptor_bytes;
        loader.limits.max_descriptor_bytes = u64::MAX;
        let result = loader
            .header_from_catalog(version, MAX_DESCRIPTOR_BYTES as u64, &self.catalog)
            .await;
        loader.limits.max_descriptor_bytes = old_limit;
        account_checkpoint(loader, before)?;
        result.map(|_| ())
    }
}
fn account_checkpoint(loader: &mut Loader<'_>, before: u64) -> Result<(), Error> {
    let bytes = loader.stats.descriptor_bytes_read - before;
    loader.stats.descriptor_bytes_read = before;
    loader.stats.authorization_bytes_read = loader
        .stats
        .authorization_bytes_read
        .checked_add(bytes)
        .ok_or_else(|| error(Code::BudgetExceeded, "authorization read counter"))?;
    loader.check()
}
fn local_payload_failure(error: &Error) -> bool {
    error.code() == Code::NotFound
        || (error.code() == Code::InvalidRequest && error.operation() == "verify 3D payload")
}
impl SceneResourceSnapshot {
    /// Empty readiness is the compatibility representation for manually constructed complete
    /// snapshots. Plans always populate entries for every payload-bearing descriptor.
    pub fn resource_is_ready(&self, version: ResourceVersion) -> bool {
        self.readiness
            .get(&version)
            .map_or(self.readiness.is_empty(), |state| {
                matches!(state, SceneResourceReadiness::Ready)
            })
    }
    pub fn effect_resources_are_ready(&self, version: ResourceVersion) -> bool {
        let Some(effect) = self.effects.get(&version) else {
            return false;
        };
        self.resource_is_ready(version)
            && effect
                .resources
                .iter()
                .all(|resource| match &resource.source {
                    cell_3d::effects::EffectResourceSource::Asset(reference) => self
                        .resolve_version(*reference)
                        .is_some_and(|v| self.resource_is_ready(v)),
                    cell_3d::effects::EffectResourceSource::Alias { .. } => true,
                })
    }
    pub fn draw_resources_are_ready(&self, draw: &StaticDraw) -> bool {
        if draw
            .geometry
            .model()
            .is_some_and(|key| !self.resource_is_ready(key.model))
        {
            return false;
        }
        let Some(reference) = draw.material else {
            return true;
        };
        let Some(version) = self.material_version(reference) else {
            return false;
        };
        if !self.resource_is_ready(version) {
            return false;
        }
        let material = &self.materials[&version];
        material
            .textures
            .iter()
            .filter(|binding| self.demand.needs_texture(material, binding.usage))
            .all(|binding| {
                self.texture_version(binding.texture)
                    .is_some_and(|version| self.resource_is_ready(version))
            })
    }
    /// Filter an already evaluated projection without changing its animation transforms/time.
    pub fn retain_ready_draws(&self, projection: &mut SceneProjection) {
        projection
            .draws
            .retain(|draw| self.draw_resources_are_ready(draw));
        projection.unique_primitives = projection
            .draws
            .iter()
            .map(|draw| &draw.geometry)
            .collect::<BTreeSet<_>>()
            .len();
    }
    /// View projection only: the complete author projection and Scene document remain intact.
    pub fn ready_projection(&self) -> SceneProjection {
        let mut projection = self.projection.clone();
        self.retain_ready_draws(&mut projection);
        projection
    }
}
