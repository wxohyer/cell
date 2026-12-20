//! Session-owned reference metadata. Author body values remain exclusively in
//! ProjectResourceState and its ONE OperationHistory<ProjectChangeSet>.
use super::*;
use crate::{
    ProjectDomainAdapter, ProjectResourceState, ProjectSessionEditRequest, ProjectSessionEditResult,
};
use cell_id::{IdGenerator, IdGeneratorExt};
use cell_storage::AsyncStorage;
use db::{AssetId, BlobId, OperationHistory, ProjectId};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};


pub(crate) struct Runtime {
    pub(crate) clean_saved_entrypoint: Option<Arc<CleanSavedEntrypointSource>>,
    pub creation_publication: Option<crate::ProjectReferencePublicationRecovery>,
    pub project: ProjectId,
    pub head: publication::ConfirmedHead,
    pub fence: Option<PublicationFence>,
    pub author: Index,
    pub saved: Index,
    pub images: Index,
    pub results: Index,
    pub result_ledger: QuotaSet,
    pub result_fact_ledger: QuotaSet,
    /// Derived exact Terminal cache for synchronous admission; results remains the wire authority.
    pub result_facts: BTreeMap<crate::ProjectCommandId, Arc<TerminalResult>>,
    pub history_ledger: HistoryLedger,
    /// Exact union of the confirmed, uncovered prefix only.
    pub wal_ledger: QuotaSet,
    pub control_reservation: ControlReservation,
    pub maintenance_requested: bool,
    pub history_baseline: BTreeMap<AssetId, ObjectRef>,
    pub saved_results: BTreeMap<crate::ProjectCommandId, (BlobId, SavedReceipt)>,
    pub owners: BTreeMap<AssetId, AuthorOwner>,
    pub selections: BTreeMap<AssetId, SavedOwner>,
    pub physical_selections: BTreeMap<AssetId, SavedOwner>,
    pub physical_archive: ObjectRef,
    pub physical_folders: ObjectRef,
    pub physical_settings: ObjectRef,
    pub expired_result_snapshots_through: u64,
    pub catalog: ObjectRef,
    /// 绑定catalog确切typed身份的只读派生值；不跟随logical Saved解释改写pins。
    pub catalog_value: Arc<db::ResourceCatalog>,
    pub settings_value: Arc<db::ProjectSettings>,
    pub selected_settings_value: Arc<db::ProjectSettings>,
    pub settings: ObjectRef,
    pub selected_settings: ObjectRef,

    pub selected_resource_catalog: ObjectRef,
    pub selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    pub archive: ObjectRef,
    pub selected_archive: ObjectRef,
    pub archive_value: Arc<ResourceArchive>,
    pub selected_archive_value: Arc<ResourceArchive>,
    pub folders: Option<ObjectRef>,
    pub selected_folders: Option<ObjectRef>,
    pub folders_value: Arc<Folders>,
    pub selected_folders_value: Arc<Folders>,
    pub folders_ref: ObjectRef,
    pub selected_folders_ref: ObjectRef,
    pub sequence: u64,
    pub saved_through: crate::ProjectEditCursor,
    pub latest_frame: Option<ObjectRef>,
    pub pending: ObjectBatch,
    pub pending_count: u64,
    pub pending_bytes: u64,
    pub source_history: history::HistoryProjection,
    pub state_root: ObjectRef,
    pub unknown: Option<Arc<publication::PreparedPublication>>,
}
pub(crate) fn descriptor(adapter: &dyn ProjectDomainAdapter) -> Result<CodecIdentity> {
    let d = adapter.persistence_descriptor().ok_or_else(|| {
        crate::ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain has no reference persistence profile",
        )
    })?;
    require(
        d.canonical_version > 0
            && d.delta_version > 0
            && !d.canonical_codec.is_empty()
            && !d.working_schema.is_empty()
            && d.max_body_bytes > 0
            && d.max_body_bytes <= 512 << 20
            && d.max_delta_bytes > 0
            && d.max_delta_bytes <= DATA_BYTES
            && d.max_paired_diff_bytes > 0
            && d.max_paired_diff_bytes <= DATA_BYTES,
        "domain persistence descriptor",
    )?;
    Ok(CodecIdentity {
        domain: adapter.domain().to_string(),
        canonical_codec: d.canonical_codec.into(),
        canonical_version: d.canonical_version,
        working_schema: d.working_schema.into(),
        delta_version: d.delta_version,
    })
}
pub(crate) fn adapter<'a>(
    state: &ProjectResourceState,
    owner: AssetId,
    domains: &'a [Arc<dyn ProjectDomainAdapter>],
) -> Result<&'a Arc<dyn ProjectDomainAdapter>> {
    adapter_for_catalog(&state.catalog, owner, domains)
}
pub(crate) fn adapter_for_catalog<'a>(
    catalog: &db::ResourceCatalog,
    owner: AssetId,
    domains: &'a [Arc<dyn ProjectDomainAdapter>],
) -> Result<&'a Arc<dyn ProjectDomainAdapter>> {
    let record = catalog
        .assets
        .get(&owner)
        .or_else(|| catalog.retired_assets.get(&owner))
        .ok_or_else(|| invalid("image owner missing"))?;
    let mut matching = domains.iter().filter(|d| d.supports(&record.kind));
    let found = matching
        .next()
        .ok_or_else(|| invalid("persistent domain is not registered before open"))?;
    require(matching.next().is_none(), "ambiguous persistent domain")?;
    Ok(found)
}
impl Runtime {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn initialize<S: AsyncStorage, G: IdGenerator + Clone>(
        storage: &S,
        state: &mut ProjectResourceState,
        settings: &db::ProjectSettings,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        ids: &mut G,
        cursor: crate::ProjectEditCursor,
        principal: &cell_permission::PrincipalContext,
        fence: PublicationFence,
        history: &OperationHistory<crate::ProjectChangeSet>,
        mut b: Budget,
    ) -> std::result::Result<Self, crate::creation_recovery::InitializationError> {
        fence.check(state.catalog.project_id)?;
        let bootstrap_path =
            cell_storage::VirtualPath::new(cell_storage::StorageScheme::Project, "project.json")
                .map_err(io)?;
        let bootstrap = Bootstrap::new(state.catalog.project_id);
        let bootstrap_bytes = encode(&bootstrap, CONTROL_BYTES, &mut b)?;
        match storage.metadata_async(&bootstrap_path).await {
            Ok(meta) => {
                require(
                    !meta.is_directory && meta.len <= CONTROL_BYTES,
                    "project bootstrap size",
                )?;
                let actual = storage
                    .read_async(
                        &bootstrap_path,
                        &cell_storage::OperationContext::default().with_budget(CONTROL_BYTES),
                    )
                    .await
                    .map_err(io)?;
                require(
                    actual == bootstrap_bytes,
                    "creation cannot overwrite existing/legacy project bootstrap",
                )?;
            }
            Err(cell_storage::StorageError::NotFound(_)) => {}
            Err(error) => return Err(io(error).into()),
        }
        require(
            codec::head_bytes(storage).await?.is_none(),
            "cannot initialize over existing HEAD",
        )?;
        require(
            state.catalog.assets.len() <= MAX_ACTIVE_AUTHORS
                && state.catalog.retired_assets.is_empty()
                && state.tombstones.is_empty()
                && state.catalog.dependencies.is_empty(),
            "unsupported initial owner topology",
        )?;
        require(
            state.working_copies.len() == state.catalog.assets.len(),
            "initial complete resident images required",
        )?;
        state.validate().map_err(io)?;
        settings.validate().map_err(io)?;
        let project = state.catalog.project_id;
        let mut objects = ObjectBatch::default();
        let mut images = Index::default();
        let mut author = Index::default();
        let mut saved = Index::default();
        let mut owners = BTreeMap::new();
        let mut selections = BTreeMap::new();
        let mut history_baseline = BTreeMap::new();
        let mut candidate = state.clone();
        let mut next_ids = ids.clone();
        for (&owner, copy) in &state.working_copies {
            let domain = adapter(state, owner, domains)?;
            let codec = descriptor(domain.as_ref())?;
            let d = domain
                .persistence_descriptor()
                .ok_or_else(|| invalid("descriptor disappeared"))?;
            require(
                copy.domain == codec.domain && !copy.dirty,
                "initial author/saved binding",
            )?;
            let input_bound = copy.bytes.size_upper_bound() as u64;
            require(
                input_bound <= d.max_body_bytes,
                "initial author before allocation",
            )?;
            let output = d.max_body_bytes;
            let upper = BudgetAllowance {
                visits: 0,
                logical_io: 0,
                work: input_bound
                    .checked_mul(3)
                    .and_then(|n| n.checked_add(output.checked_mul(4)?))
                    .and_then(|n| n.checked_add(512))
                    .ok_or_else(|| budget("initial canonical work upper"))?,
                stage: input_bound
                    .checked_add(
                        output
                            .checked_mul(5)
                            .ok_or_else(|| budget("initial canonical stage upper"))?,
                    )
                    .and_then(|n| n.checked_add(512))
                    .ok_or_else(|| budget("initial canonical stage upper"))?,
                resident: input_bound
                    .checked_add(
                        output
                            .checked_mul(3)
                            .ok_or_else(|| budget("initial canonical resident upper"))?,
                    )
                    .and_then(|n| n.checked_add(512))
                    .ok_or_else(|| budget("initial canonical resident upper"))?,
            };
            // 物化前先收输入投影；领域首次 decode/canonical/open 由同一原 Budget
            // 的 scanner + root upper 覆盖，不能只按正文长度给 UI 元数据免费信用。
            b.work(input_bound)?;
            b.stage(input_bound)?;
            let original = copy.bytes.materialize(output as usize)?;
            let (body, reducer, canonical) = crate::domain_preparation::with_open_budget(
                domain.as_ref(),
                owner,
                original,
                &mut b,
                |b, original, bounded| {
                    if bounded {
                        let (root, canonical) = crate::domain_preparation::open_canonical_root(
                            domain.as_ref(),
                            owner,
                            original,
                            output,
                        )?;
                        let metrics = root.preparation_metrics();
                        let raw = objects.raw(project, Arc::from(canonical.as_slice()), b)?;
                        return Ok(((raw, root, canonical), metrics));
                    }
                    let legacy = |scope: &mut Budget| {
                        scope.stage(input_bound)?;
                        scope.work(
                            input_bound
                                .checked_mul(3)
                                .and_then(|n| n.checked_add(output.checked_mul(2)?))
                                .ok_or_else(|| budget("initial canonical passes"))?,
                        )?;
                        let original = copy.bytes.materialize(output as usize)?;
                        scope.resident(original.len() as u64)?;
                        let canonical =
                            match canonical_author_content(domain.as_ref(), owner, original) {
                                Ok(value) => value,
                                Err(error) => {
                                    scope.stage(
                                        output
                                            .checked_mul(2)
                                            .ok_or_else(|| budget("failed canonical staging"))?,
                                    )?;
                                    scope.resident(output)?;
                                    return Err(error);
                                }
                            };
                        scope.stage(
                            (canonical.capacity() as u64)
                                .checked_mul(2)
                                .ok_or_else(|| budget("canonical vector staging"))?,
                        )?;
                        scope.resident(canonical.capacity() as u64)?;
                        let metadata = (std::mem::size_of::<crate::ProjectDocumentBytes>()
                            + 8 * std::mem::size_of::<usize>())
                            as u64;
                        scope.stage(metadata)?;
                        scope.resident(
                            (canonical.len() as u64)
                                .checked_add(metadata)
                                .ok_or_else(|| budget("canonical RawBody resident"))?,
                        )?;
                        scope.work(canonical.len() as u64)?;
                        let reducer = domain
                            .open_working_state(owner, &canonical)?
                            .ok_or_else(|| invalid("initial typed reducer unavailable"))?;
                        require(
                            reducer.schema() == codec.working_schema,
                            "initial working schema",
                        )?;
                        require(
                            reducer.referenced_assets().is_empty(),
                            "initial scalar profile has external references",
                        )?;
                        let raw = objects.raw(project, Arc::from(canonical.as_slice()), scope)?;
                        Ok((raw, reducer, canonical))
                    };
                    b.with_escrow(upper, legacy).map(|value| (value, None))
                },
            )?;
            let semantic_digest = body.digest;
            // 规范化只改这次新项目候选的实际内容，不分配第二个revision/ID。
            let saved_revision = candidate.catalog.assets[&owner]
                .current_revision
                .ok_or_else(|| invalid("initial saved revision"))?;
            let record = candidate
                .catalog
                .revisions
                .get_mut(&saved_revision)
                .ok_or_else(|| invalid("initial saved revision record"))?;
            require(
                record.asset_id == owner
                    && record.blobs.len() == 1
                    && record.blobs[0].role == "content",
                "initial content record identity/role",
            )?;
            record.blobs[0].blob = body.digest;
            record.blobs[0].len = body.length;
            candidate
                .working_copies
                .get_mut(&owner)
                .ok_or_else(|| invalid("owner disappeared"))?
                .bytes = crate::ProjectDocumentBytes::with_baseline(reducer, canonical);
            let image_id = cell_id::NamespacedIdGenerator::new(project.into_raw())
                .derive::<ImageId>(format!("reference-baseline-image/1/{owner}"));
            let image = Image {
                pinned_content: Vec::new(),
                auxiliary: Vec::new(),
                author_revision: copy.revision,
                id: image_id,
                owner,
                codec,
                representation: Representation::Full {
                    body,
                    semantic_digest,
                },
            };
            let image_ref = objects.put(project, Role::Image, &image, &mut b)?;
            objects.ledger_image(&image_ref, &image);
            if let Representation::Full { body, .. } = &image.representation {
                history_baseline.insert(owner, body.clone());
            }
            images = images.put(image_id.to_string(), image_ref, &mut b)?;
            let slot = AuthorOwner {
                pinned_content: Vec::new(),
                auxiliary: Vec::new(),
                owner,
                image: image_id,
                revision: copy.revision,
            };
            let slot_ref = objects.put(project, Role::AuthorOwner, &slot, &mut b)?;
            author = author.put(owner.to_string(), slot_ref, &mut b)?;
            owners.insert(owner, slot);
            let record = &state.catalog.assets[&owner];
            let selection = SavedOwner {
                author_revision: copy.revision,
                owner,
                image: image_id,
                revision: record
                    .current_revision
                    .ok_or_else(|| invalid("initial saved revision"))?,
                updated_at: record.updated_at,
            };
            let content = saved_content_reference(
                project,
                &selection,
                candidate
                    .catalog
                    .revisions
                    .get(&selection.revision)
                    .ok_or_else(|| invalid("initial canonical content record absent"))?,
                &mut b,
            )?;
            verify_saved_image(
                project,
                &selection,
                &content,
                &image,
                domain.as_ref(),
                &mut b,
            )?;
            let selection_ref = objects.put(project, Role::SavedOwner, &selection, &mut b)?;
            saved = saved.put(owner.to_string(), selection_ref, &mut b)?;
            selections.insert(owner, selection);
        }
        candidate.validate().map_err(io)?;
        let folder_value = crate::history::reference_folders::from_state(&candidate, &mut b)?;
        crate::history::reference_folders::validate(&folder_value, &candidate.catalog, &mut b)?;
        let folders_ref = objects.put(project, Role::Folders, &folder_value, &mut b)?;
        let catalog = objects.put(project, Role::Catalog, &candidate.catalog, &mut b)?;
        let settings_ref = objects.put(project, Role::Settings, settings, &mut b)?;
        let archive_value = Arc::new(ResourceArchive {
            entries: Vec::new(),
        });
        let archive = objects.put(
            project,
            Role::ResourceArchive,
            archive_value.as_ref(),
            &mut b,
        )?;
        objects.ledger_archive(&archive, archive_value.as_ref())?;
        let published = PublishedCommit {
            archive: archive.clone(),
            folders: Some(folders_ref.clone()),
            parent: None,
            publication_generation: 1,
            catalog: catalog.clone(),
            settings: settings_ref.clone(),
            owners: saved.project(project, &mut objects, &mut b)?,
            principal: principal.clone(),
            at: chrono::Utc::now(),
        };
        let published_ref = objects.put(project, Role::PublishedCommit, &published, &mut b)?;
        let source_history = history::HistoryProjection::default();
        let history_ref = source_history.project(
            history,
            project,
            published_ref.clone(),
            &mut objects,
            &mut b,
        )?;
        let root = StateRoot {
            selected_resource_catalog: catalog.clone(),
            archive: archive.clone(),
            selected_archive: archive.clone(),
            folders: Some(folders_ref.clone()),
            selected_folders: Some(folders_ref.clone()),
            selected_settings: Some(settings_ref.clone()),
            expired_result_snapshots_through: 0,
            author: author.project(project, &mut objects, &mut b)?,
            saved: saved.project(project, &mut objects, &mut b)?,
            images: images.project(project, &mut objects, &mut b)?,
            results: Index::default().project(project, &mut objects, &mut b)?,
            history: history_ref,
            catalog: catalog.clone(),
            settings: settings_ref.clone(),
            cursor,
            saved_through: cursor,
        };
        let history_ledger = HistoryLedger::default().transition(
            project,
            objects.borrowed_ledger_plan(&mut b)?,
            root.history.clone(),
            &history_baseline.values().cloned().collect::<Vec<_>>(),
            &mut b,
        )?;
        let state_root = objects.put(project, Role::StateRoot, &root, &mut b)?;
        let checkpoint = objects.put(
            project,
            Role::Checkpoint,
            &Checkpoint {
                save_proof: None,
                source_state_digest: state_root.digest,
                reanchored: Vec::new(),
                state: state_root.clone(),
                epoch: cursor.session,
                covered_sequence: 0,
                covered_frame_id: None,
            },
            &mut b,
        )?;
        let head = Head {
            format: FORMAT.into(),
            version: HEAD_COLLECTION_VERSION,
            reader_protocol: Some(ReaderProtocol::PackedV1),
            project,
            phase: Phase::Ready,
            storage_generation: 2,
            pack_index: None,
            root_view: HeadView {
                published_commit: published_ref,
                checkpoint,
                wal_epoch: cursor.session,
                covered_sequence: 0,
                covered_frame_id: None,
                last_sequence: 0,
                wal_tip: None,
            },
            pending_plan: None,
        };
        // 在原publication之前预留并构建raw Catalog派生cache，失败不产生已发布半态。
        let cache_upper = catalog
            .length
            .checked_mul(16)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(|| budget("initial raw Catalog cache size"))?;
        b.work(cache_upper)?;
        b.stage(cache_upper)?;
        b.resident(cache_upper)?;
        let catalog_value = Arc::new(candidate.catalog.clone());
        let publication = publication::PreparedPublication::prepare(
            storage,
            project,
            None,
            head,
            next_ids.generate(),
            vec![state_root.clone()],
            objects,
            &mut b,
        )
        .await?;
        // Before the first potentially visible publication, prove future
        // canonical control records can be encoded and budgeted.
        let control_reservation = publication.control_reservation(&state_root, &mut b)?;
        fence.check(project)?;
        if matches!(
            storage.metadata_async(&bootstrap_path).await,
            Err(cell_storage::StorageError::NotFound(_))
        ) {
            storage
                .write_atomic_async(
                    &bootstrap_path,
                    &bootstrap_bytes,
                    &cell_storage::OperationContext::default().with_budget(CONTROL_BYTES),
                )
                .await
                .map_err(io)?;
        }
        let confirmed = publication
            .persist(storage, &fence, &mut b)
            .await
            .map_err(|command| {
                let recovery = (command.code == crate::ProjectErrorCode::RecoveryRequired)
                    .then(|| publication.recovery_context());
                crate::creation_recovery::InitializationError { command, recovery }
            })?;
        *state = candidate;
        *ids = next_ids;

        Ok(Self {
            clean_saved_entrypoint: None,
            control_reservation,
            maintenance_requested: false,
            creation_publication: Some(publication.recovery_context()),
            project,
            head: confirmed,
            fence: Some(fence),
            author,
            saved,
            images,
            results: Index::default(),
            result_ledger: QuotaSet::default(),
            result_fact_ledger: QuotaSet::default(),
            result_facts: BTreeMap::new(),
            history_ledger,
            wal_ledger: QuotaSet::default(),
            history_baseline,
            saved_results: BTreeMap::new(),
            owners,
            physical_archive: archive.clone(),
            physical_folders: folders_ref.clone(),
            physical_settings: settings_ref.clone(),
            physical_selections: selections.clone(),
            expired_result_snapshots_through: 0,
            selections,
            archive: archive.clone(),
            selected_archive: archive.clone(),
            archive_value: archive_value.clone(),
            selected_archive_value: archive_value,
            selected_resource_catalog: catalog.clone(),
            selected_resource_catalog_value: catalog_value.clone(),
            catalog,
            catalog_value,
            folders: Some(folders_ref.clone()),
            selected_folders: Some(folders_ref.clone()),
            selected_folders_ref: folders_ref.clone(),
            folders_value: Arc::new(folder_value.clone()),
            selected_folders_value: Arc::new(folder_value),
            folders_ref,
            settings_value: Arc::new(settings.clone()),
            selected_settings_value: Arc::new(settings.clone()),
            selected_settings: settings_ref.clone(),
            settings: settings_ref,
            sequence: 0,
            saved_through: cursor,
            latest_frame: None,
            pending: ObjectBatch::default(),
            pending_count: 0,
            pending_bytes: 0,
            source_history,
            state_root,
            unknown: None,
        })
    }
}
impl Runtime {
    /// A read borrows the owning RAM source while its own serialized publication
    /// may expose Intent/final bytes. Foreign HEAD changes are never accepted.
    pub(crate) async fn verify_read_source<S: AsyncStorage>(
        &self,
        storage: &S,
        context: &cell_storage::OperationContext,
    ) -> Result<()> {
        self.verify_read_source_in(storage, context, None).await
    }
    pub(crate) async fn verify_read_source_with_budget<S: AsyncStorage>(
        &self,
        storage: &S,
        context: &cell_storage::OperationContext,
        budget: &mut Budget,
    ) -> Result<()> {
        self.verify_read_source_in(storage, context, Some(budget))
            .await
    }
    async fn verify_read_source_in<S: AsyncStorage>(
        &self,
        storage: &S,
        context: &cell_storage::OperationContext,
        budget: Option<&mut Budget>,
    ) -> Result<()> {
        context.check(0).map_err(io)?;
        if let Some(budget) = budget {
            codec::verify_bootstrap_with_budget(storage, self.project, context, budget).await?;
        } else {
            codec::verify_bootstrap(storage, self.project, context).await?;
        }
        let actual = codec::head_bytes(storage)
            .await?
            .ok_or_else(|| invalid("project HEAD missing"))?;
        context.check(0).map_err(io)?;
        if actual.as_slice() == self.head.bytes.as_ref() {
            return Ok(());
        }
        Err(invalid("project HEAD changed outside this owning session"))
    }
    pub(crate) async fn validate_saved_binding<S: AsyncStorage>(
        &self,
        storage: &S,
        owner: db::AssetId,
        record: &db::AssetRevision,
        domain: &dyn crate::ProjectDomainAdapter,
    ) -> Result<()> {
        let mut budget = Budget::cold();
        self.validate_saved_binding_in(storage, owner, record, domain, &mut budget, None)
            .await
    }
    pub(crate) async fn validate_saved_binding_with_budget<S: AsyncStorage>(
        &self,
        storage: &S,
        owner: db::AssetId,
        record: &db::AssetRevision,
        domain: &dyn crate::ProjectDomainAdapter,
        budget: &mut Budget,
        context: &cell_storage::OperationContext,
    ) -> Result<()> {
        self.validate_saved_binding_in(storage, owner, record, domain, budget, Some(context))
            .await
    }
    async fn validate_saved_binding_in<S: AsyncStorage>(
        &self,
        storage: &S,
        owner: db::AssetId,
        record: &db::AssetRevision,
        domain: &dyn crate::ProjectDomainAdapter,
        b: &mut Budget,
        reader_context: Option<&cell_storage::OperationContext>,
    ) -> Result<()> {
        require(record.asset_id == owner, "Saved read exact revision owner")?;
        let Some(selected) = self.selections.get(&owner) else {
            // SparseSaved没有当前选择时仍是原精确版本读；底层owner/hash/domain校验保持。
            return Ok(());
        };
        // 历史精确版本仍由原reader按record作owner/hash/domain校验，不偷换成当前pin。
        if record.id != selected.revision {
            return Ok(());
        }
        let content = saved_content_reference(self.project, selected, record, b)?;
        let r = self
            .images
            .get(&selected.image.to_string(), b)?
            .ok_or_else(|| invalid("selected image missing"))?;
        let image: Image = if let Some(context) = reader_context {
            // 原 lexical preflight 失败不会返回已用 work；先扣其最大控制输入投影。
            b.work(
                CONTROL_BYTES
                    .checked_add(100_000)
                    .ok_or_else(|| budget("Saved Image projection overflow"))?,
            )?;
            codec::read_with_context(storage, r, self.project, Role::Image, b, context).await?
        } else {
            codec::read(storage, r, self.project, Role::Image, b).await?
        };
        verify_saved_image(self.project, selected, &content, &image, domain, b)
    }
}
