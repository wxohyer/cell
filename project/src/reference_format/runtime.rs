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

mod history_admission;
pub(crate) use history_admission::HistoryAdmissionTask;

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
    pub pending_reservations: PendingReservations,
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
    pub lane: Arc<std::sync::Mutex<super::flush::Lane>>,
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
            pending_reservations: PendingReservations::default(),
            history_baseline,
            saved_results: BTreeMap::new(),
            owners,
            physical_archive: archive.clone(),
            physical_folders: folders_ref.clone(),
            physical_settings: settings_ref.clone(),
            physical_selections: selections.clone(),
            expired_result_snapshots_through: 0,
            lane: Arc::new(std::sync::Mutex::new(super::flush::Lane::default())),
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
    pub(crate) fn ensure_accept(&self) -> Result<()> {
        self.lane
            .lock()
            .map_err(|_| invalid("publication lane poisoned"))?
            .acceptance_gate()?;
        self.fence
            .as_ref()
            .ok_or_else(|| invalid("read-only session has no writer guard"))?
            .check(self.project)?;
        require(
            self.unknown.is_none(),
            "original publication outcome unknown",
        )?;
        Ok(())
    }
    pub(crate) fn wal_upper(&self) -> Result<u128> {
        self.wal_ledger
            .logical_bytes()
            .checked_add(self.pending_reservations.logical as u128)
            .ok_or_else(|| budget("WAL reserved union upper bound"))
    }
    pub(crate) fn maintenance_required(&self) -> Result<bool> {
        Ok(self.maintenance_requested
            || self
                .sequence
                .checked_sub(self.head.head.root_view.covered_sequence)
                .ok_or_else(|| invalid("WAL sequence coverage"))?
                >= 256
            || self.wal_upper()? >= 8 << 20)
    }
    pub(crate) fn reserve_event(&self, value: &WalReservation) -> Result<PendingReservations> {
        self.control_reservation
            .validate_generation(&self.head.head, self.pending_reservations.count)?;
        require(
            self.sequence.checked_add(1) == Some(value.sequence),
            "reservation original event ordinal",
        )?;
        if self
            .wal_upper()?
            .checked_add(value.logical as u128)
            .is_none_or(|n| n > 64 << 20)
        {
            return Err(budget(
                "pending WAL capacity requires maintenance before acceptance",
            ));
        }
        self.pending_reservations.append(value.clone())
    }
    fn ensure_event_reservation(&self, value: &WalReservation) -> Result<()> {
        self.control_reservation
            .validate_generation(&self.head.head, self.pending_reservations.count)?;
        if self
            .wal_upper()?
            .checked_add(value.logical as u128)
            .is_none_or(|n| n > 64 << 20)
            || self.pending_reservations.count >= 256
            || self
                .pending_reservations
                .resident
                .checked_add(value.resident)
                .and_then(|n| n.checked_add(self.pending_reservations.metadata))
                .and_then(|n| n.checked_add(value.metadata))
                .is_none_or(|n| n > 64 << 20)
        {
            return Err(budget(
                "pending WAL capacity requires maintenance before acceptance",
            ));
        }
        Ok(())
    }
    pub(crate) fn install_reservations(&mut self, next: PendingReservations) {
        self.pending_reservations = next;
    }
    pub(crate) fn reserve_prepared_event(
        &self,
        event: &PreparedEvent,
    ) -> Result<(PendingReservations, u64)> {
        let reservation = event.reservation.as_ref().ok_or_else(|| {
            budget("original candidate requires exact projection before acceptance")
        })?;
        let reservations = self.reserve_event(reservation)?;
        self.check_prepared_event_compatibility(event)?;
        // An ordinary ACK preserves the author source but can remove objects
        // reused by this already-prepared event. Measure against CURRENT pending
        // before any author/history installation, never a prepare-time delta.
        Ok((reservations, self.pending_payload_after(&event.objects)?))
    }
    pub(crate) fn check_prepared_event_admission(&self, event: &PreparedEvent) -> Result<()> {
        let reservation = event.reservation.as_ref().ok_or_else(|| {
            budget("original candidate requires exact projection before acceptance")
        })?;
        require(
            self.sequence.checked_add(1) == Some(reservation.sequence),
            "prepared original event ordinal",
        )?;
        self.ensure_event_reservation(reservation)?;
        self.pending_payload_after(&event.objects)?;
        Ok(())
    }

    pub(crate) fn check_prepared_event_compatibility(&self, event: &PreparedEvent) -> Result<()> {
        let mut budget = event
            .compatibility_budget
            .lock()
            .map_err(|_| invalid("pending compatibility budget poisoned"))?;
        if event.compatibility_verified.get().is_none() {
            let verified =
                ObjectBatch::verify_immutable(&event.objects, self.project, &mut budget)?;
            event
                .compatibility_verified
                .set(verified)
                .map_err(|_| invalid("incoming compatibility receipt already installed"))?;
        }
        let verified = event
            .compatibility_verified
            .get()
            .ok_or_else(|| invalid("incoming compatibility receipt missing"))?;
        self.pending
            .check_compatible_verified(&event.objects, verified, &mut budget)
    }
    fn pending_payload_after(&self, objects: &ObjectBatch) -> Result<u64> {
        let additional = objects
            .objects
            .iter()
            .filter(|(key, _)| !self.pending.objects.contains_key(key))
            .try_fold(0u64, |sum, (_, bytes)| {
                sum.checked_add(bytes.len() as u64)
                    .ok_or_else(|| budget("pending objects overflow"))
            })?;
        self.pending_bytes
            .checked_add(additional)
            .filter(|n| *n <= 64 << 20)
            .ok_or_else(|| budget("uncovered pending object budget"))
    }
    /// History的精确准入已在原候选续算中完成；终态事实仅编码一次。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn event_with_history(
        &self,
        request: &ProjectSessionEditRequest,
        result: &ProjectSessionEditResult,
        kind: WalKind,
        history: &OperationHistory<crate::ProjectChangeSet>,
        author: Index,
        images: Index,
        owners: BTreeMap<AssetId, AuthorOwner>,
        saved: Index,
        selections: BTreeMap<AssetId, SavedOwner>,
        mut objects: ObjectBatch,
        catalog: ObjectRef,
        catalog_value: Arc<db::ResourceCatalog>,
        settings: ObjectRef,
        selected_settings: ObjectRef,

        selected_resource_catalog: ObjectRef,
        selected_resource_catalog_value: Arc<db::ResourceCatalog>,
        archive: ObjectRef,
        selected_archive: ObjectRef,
        archive_value: Arc<ResourceArchive>,
        selected_archive_value: Arc<ResourceArchive>,
        settings_value: Arc<db::ProjectSettings>,
        selected_settings_value: Arc<db::ProjectSettings>,
        folders: Option<ObjectRef>,
        selected_folders: Option<ObjectRef>,
        folders_ref: ObjectRef,
        selected_folders_ref: ObjectRef,
        folders_value: Arc<Folders>,
        selected_folders_value: Arc<Folders>,
        history_ref: ObjectRef,
        history_ledger: HistoryLedger,
        b: &mut Budget,
    ) -> Result<PreparedEvent> {
        self.ensure_accept()?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| budget("WAL sequence exhausted"))?;
        let binding = author_binding(request, b)?;
        b.phase(VisitPhase::FactEncode);
        let diff = objects.put(self.project, Role::Diff, &result.changes, b)?;
        let original_request = objects.put(
            self.project,
            Role::Request,
            &RequestDataBorrowed::Author { value: request },
            b,
        )?;
        let terminal = TerminalResult {
            snapshot_archive: archive.clone(),
            snapshot_selected_archive: selected_archive.clone(),
            snapshot_selected_resource_catalog: selected_resource_catalog.clone(),
            snapshot_folders: folders.clone(),
            snapshot_selected_folders: selected_folders.clone(),
            wal_sequence: sequence,
            snapshot_owners: owners.values().cloned().collect(),
            snapshot_saved: selections.values().cloned().collect(),
            snapshot_catalog: catalog.clone(),
            snapshot_settings: settings.clone(),
            request: original_request.clone(),
            command_id: request.command.command_id,
            binding,
            outcome: TerminalOutcome::Author {
                status: result.status,
            },
            published_revision: result.published_revision,
            from: result.from,
            to: result.to,
            history_summary: result.history.clone(),
            actual_diff: diff.clone(),
            changed_images: owners
                .iter()
                .filter(|(k, v)| self.owners.get(k).is_none_or(|old| old.image != v.image))
                .map(|(k, v)| (*k, v.image))
                .collect(),
        };
        let terminal_ref = objects.put(self.project, Role::TerminalResult, &terminal, b)?;
        if self.results.len() >= 4096 {
            return Err(budget("retained command facts require backpressure"));
        }
        b.phase(VisitPhase::ResultIndex);
        let result_ledger = admit_result_details(
            &self.result_ledger,
            self.project,
            &[original_request, diff],
            b,
        )?;
        let result_fact_ledger = admit_result_facts(
            &self.result_fact_ledger,
            self.project,
            &[terminal_ref.clone()],
            b,
        )?;
        let terminal_fact = Arc::new(terminal);
        let result_metadata = terminal_ref
            .length
            .checked_add(128)
            .ok_or_else(|| budget("result fact metadata"))?;
        b.work(result_metadata)?;
        b.stage(result_metadata)?;
        b.resident(result_metadata)?;
        let results = self.results.put(
            request.command.command_id.to_string(),
            terminal_ref.clone(),
            b,
        )?;
        let moved_entry = match kind {
            WalKind::Execute | WalKind::Redo => history.next_undo(),
            WalKind::Undo => history.next_redo(),
            _ => None,
        }
        .and_then(|operation| operation.reference_entry())
        .map(|entry| entry.reference.clone());
        let source = self.live_source();
        WalReservation::reserve_acceptance_metadata(&objects, b)?;
        let facts = Arc::new(AcceptedEventFacts {
            archive,
            selected_archive,
            selected_resource_catalog,
            folders,
            selected_folders,
            project: self.project,
            live_before: source.clone(),
            live_after: source.next_event(sequence)?,
            indexes: [
                author.clone(),
                saved.clone(),
                images.clone(),
                results.clone(),
            ],
            history: history_ref,
            selected_settings: selected_settings.clone(),
            catalog: catalog.clone(),
            settings: settings.clone(),
            saved_through: self.saved_through,
            expired: self.expired_result_snapshots_through,
            sequence,
            command_id: request.command.command_id,
            binding,
            kind,
            from: result.from,
            to: result.to,
            entry: moved_entry,
            terminal: terminal_ref,
            objects: Arc::new(objects),
            projected: OnceLock::new(),
        });
        let (reservation, _projection_admission) =
            match WalReservation::from_facts(facts.clone(), b) {
                Ok(value) => (Some(value), None),
                // 上界不足仍保原语义候选，等待原candidate的异步精确预备。
                Err(error) if error.code == crate::ProjectErrorCode::BudgetExceeded => {
                    (None, Some(error))
                }
                Err(error) => return Err(error),
            };
        self.pending_payload_after(&facts.objects)?;
        // 原Hot准备结束后的余量随候选move；接受前重核当前pending交叉关系，
        // 包括ACK后的复用，不创建新Hot/Cold，也不在安装后才返回失败。
        let metadata = (std::mem::size_of::<std::sync::Mutex<Budget>>()
            + std::mem::size_of::<OnceLock<super::codec::VerifiedBatch>>()
            + 8 * std::mem::size_of::<usize>()) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        let compatibility_budget = b.take_remaining();
        Ok(PreparedEvent {
            settings_value,
            selected_settings_value,
            folders_value,
            selected_folders_value,
            archive_value,
            selected_archive_value,
            selected_resource_catalog_value,
            folders_ref,
            selected_folders_ref,
            catalog_value,
            author,
            images,
            results,
            result_ledger,
            result_fact_ledger,
            terminal_fact,
            history_ledger,
            reservation,
            saved,
            selections,
            owners,
            objects: facts.objects.clone(),
            facts,
            #[cfg(test)]
            projection_admission: _projection_admission,
            exact_task: std::sync::Mutex::new(None),
            compatibility_budget: std::sync::Mutex::new(compatibility_budget),
            compatibility_verified: OnceLock::new(),
            sequence,
        })
    }
    pub(crate) fn install(&mut self, event: PreparedEvent, pending_bytes: u64) {
        self.archive = event.facts.archive.clone();
        self.selected_archive = event.facts.selected_archive.clone();
        self.archive_value = event.archive_value;
        self.selected_archive_value = event.selected_archive_value;
        self.selected_resource_catalog = event.facts.selected_resource_catalog.clone();
        self.selected_resource_catalog_value = event.selected_resource_catalog_value;
        self.folders = event.facts.folders.clone();
        self.selected_folders = event.facts.selected_folders.clone();
        self.folders_value = event.folders_value;
        self.selected_folders_value = event.selected_folders_value;
        self.folders_ref = event.folders_ref;
        self.selected_folders_ref = event.selected_folders_ref;
        self.catalog = event.facts.catalog.clone();
        self.catalog_value = event.catalog_value;
        self.settings_value = event.settings_value;
        self.selected_settings_value = event.selected_settings_value;
        self.settings = event.facts.settings.clone();
        self.selected_settings = event.facts.selected_settings.clone();
        self.author = event.author;
        self.images = event.images;
        self.results = event.results;
        self.result_ledger = event.result_ledger;
        self.result_fact_ledger = event.result_fact_ledger;
        self.result_facts
            .insert(event.terminal_fact.command_id, event.terminal_fact);
        self.history_ledger = event.history_ledger;
        self.saved = event.saved;
        self.selections = event.selections;
        self.owners = event.owners;
        self.pending
            .ledger_facts
            .extend(event.objects.ledger_facts.iter().cloned());
        self.pending.objects.extend(
            event
                .objects
                .objects
                .iter()
                .map(|(key, value)| (*key, value.clone())),
        );
        self.pending.refs.extend(
            event
                .objects
                .refs
                .iter()
                .map(|(key, value)| (*key, value.clone())),
        );
        self.pending
            .index_nodes
            .extend(event.objects.index_nodes.iter().cloned());
        self.pending
            .history_nodes
            .extend(event.objects.history_nodes.iter().cloned());
        self.sequence = event.sequence;
        self.pending_count += 1;
        self.pending_bytes = pending_bytes;
    }
}
/// 原接受事实与四个不可变索引根。projected只存派生成功结果，不是作者/发布权威。
pub(crate) struct AcceptedEventFacts {
    pub(crate) selected_resource_catalog: ObjectRef,
    pub(crate) archive: ObjectRef,
    pub(crate) selected_archive: ObjectRef,

    pub(crate) folders: Option<ObjectRef>,
    pub(crate) selected_folders: Option<ObjectRef>,
    pub(crate) selected_settings: ObjectRef,
    pub(crate) project: ProjectId,
    pub(crate) live_before: LiveSource,
    pub(crate) live_after: LiveSource,
    pub(crate) indexes: [Index; 4],
    pub(crate) history: ObjectRef,
    pub(crate) catalog: ObjectRef,
    pub(crate) settings: ObjectRef,
    pub(crate) saved_through: crate::ProjectEditCursor,
    pub(crate) expired: u64,
    pub(crate) sequence: u64,
    pub(crate) command_id: crate::ProjectCommandId,
    pub(crate) binding: BlobId,
    pub(crate) kind: WalKind,
    pub(crate) from: crate::ProjectEditCursor,
    pub(crate) to: crate::ProjectEditCursor,
    pub(crate) entry: Option<ObjectRef>,
    pub(crate) terminal: ObjectRef,
    pub(crate) objects: Arc<ObjectBatch>,
    pub(crate) projected: OnceLock<Arc<ProjectedEvent>>,
}
pub(crate) struct PreparedEvent {
    pub(crate) settings_value: Arc<db::ProjectSettings>,
    pub(crate) selected_settings_value: Arc<db::ProjectSettings>,
    pub(crate) folders_value: Arc<Folders>,
    pub(crate) selected_folders_value: Arc<Folders>,
    pub(crate) archive_value: Arc<ResourceArchive>,
    pub(crate) selected_archive_value: Arc<ResourceArchive>,
    pub(crate) selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    pub(crate) folders_ref: ObjectRef,
    pub(crate) selected_folders_ref: ObjectRef,
    pub(crate) catalog_value: Arc<db::ResourceCatalog>,
    pub(crate) author: Index,
    pub(crate) images: Index,
    pub(crate) results: Index,
    pub(crate) result_ledger: QuotaSet,
    pub(crate) result_fact_ledger: QuotaSet,
    pub(crate) terminal_fact: Arc<TerminalResult>,
    pub(crate) history_ledger: HistoryLedger,
    pub(crate) reservation: Option<WalReservation>,
    pub(crate) saved: Index,
    pub(crate) selections: BTreeMap<AssetId, SavedOwner>,
    pub(crate) owners: BTreeMap<AssetId, AuthorOwner>,
    pub(crate) objects: Arc<ObjectBatch>,
    pub(crate) facts: Arc<AcceptedEventFacts>,
    #[cfg(test)]
    pub(crate) projection_admission: Option<crate::ProjectCommandError>,
    pub(crate) exact_task: std::sync::Mutex<Option<FrozenPrefixProjection>>,
    compatibility_budget: std::sync::Mutex<Budget>,
    compatibility_verified: OnceLock<super::codec::VerifiedBatch>,
    pub(crate) sequence: u64,
}

pub(crate) struct DomainStage {
    pub change: crate::ProjectChangeSet,
    pub author: Index,
    pub images: Index,
    pub owners: BTreeMap<AssetId, AuthorOwner>,
    pub objects: ObjectBatch,
    pub transition_reservation:
        Option<crate::domain_preparation::transition_budget::TransitionReservation>,
}
impl Runtime {
    pub(crate) fn stage_domain<G: IdGenerator + Clone>(
        &self,
        state: &ProjectResourceState,
        request: &ProjectSessionEditRequest,
        change: crate::ProjectChangeSet,
        domain: &dyn ProjectDomainAdapter,
        _ids: &mut G,
        b: &mut Budget,
        sparse_source: Option<(&FrozenResourceSource, &ObjectBatch)>,
        hot_typed_settled: bool,
    ) -> Result<DomainStage> {
        b.phase(VisitPhase::Domain);
        use db::ReversibleOperation;
        self.ensure_accept()?;
        let crate::ProjectCommand::ApplySemanticAction {
            asset,
            request: action,
        } = &request.command.command
        else {
            return Err(invalid("domain event request"));
        };
        let limits = domain
            .persistence_descriptor()
            .ok_or_else(|| invalid("domain descriptor"))?;
        require(
            limits.operations.contains(&action.operation.as_str()),
            "unsupported persistent action",
        )?;
        let [
            crate::ProjectResourceOperation::ApplyDomainDelta {
                asset: operation_owner,
                schema,
                before,
                after,
                delta,
                reversed: false,
            },
        ] = change.operations()
        else {
            return Err(invalid(
                "persistent action must be one normalized domain delta",
            ));
        };
        require(asset == operation_owner, "effect owner mismatch")?;
        let codec = descriptor(domain)?;
        require(
            *schema == codec.working_schema
                && before.domain == codec.domain
                && after.domain == codec.domain,
            "delta working codec",
        )?;
        crate::history::reference_dependencies::reserve_owner_metadata(&self.owners, 1, b)?;
        let current = self
            .owners
            .get(asset)
            .ok_or_else(|| invalid("current image owner"))?;
        let selection = self.selections.get(asset);
        require(
            selection.is_some() == sparse_source.is_none(),
            "SavedAbsent domain requires its original sparse proof only",
        )?;
        if let Some((source, _)) = sparse_source {
            require(
                source.header.cursor == request.expected
                    && source.header.catalog == self.catalog
                    && source.header.archive == self.archive
                    && source.saved.iter().all(|m| m.key != asset.to_string()),
                "domain original sparse absence source",
            )?;
        }
        require(
            current.revision == before.revision
                && state.working_copies.get(asset).is_some_and(|copy| {
                    copy.revision == before.revision
                        && copy.dirty == selection.is_none_or(|s| current.image != s.image)
                }),
            "domain source image metadata",
        )?;
        require(
            after.revision
                == before
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| budget("author revision"))?,
            "domain next revision",
        )?;
        let body = state
            .working_copies
            .get(asset)
            .and_then(|copy| copy.bytes.working_state())
            .ok_or_else(|| invalid("domain transition source root missing"))?;
        let mut objects = ObjectBatch::default();
        let (delta_ref, transition_reservation) =
            crate::domain_preparation::transition_budget::prepare_forward_transition(
                body.as_ref(),
                delta,
                b,
                |b| {
                    if let Some((_, verified)) = sparse_source {
                        objects.merge_charged(verified, b)?;
                    }
                    let delta_ref = objects.put(self.project, Role::Delta, delta, b)?;
                    require(
                        delta_ref.length <= limits.max_delta_bytes,
                        "domain delta byte budget",
                    )?;
                    let length = delta_ref.length;
                    Ok((delta_ref, length))
                },
                || {
                    domain
                        .validate_persisted_delta(*asset, schema, delta)
                        .map(|_| ())
                },
            )?;
        let forward = objects.put(self.project, Role::Diff, &change.forward_changes(), b)?;
        let reverse = objects.put(self.project, Role::Diff, &change.reverse_changes(), b)?;
        require(
            forward
                .length
                .checked_add(reverse.length)
                .is_some_and(|n| n <= limits.max_paired_diff_bytes),
            "paired domain diff budget",
        )?;
        if hot_typed_settled {
            crate::history::reference_domain_full::hot_typed_ownership::reserve_delivery(
                forward.length,
                &codec.domain,
                b,
            )?;
        }
        let binding = author_binding(request, b)?;
        require(
            change.id
                == derive_change(
                    self.project,
                    &request.command,
                    binding,
                    *asset,
                    current.image,
                ),
            "logical change original binding",
        )?;
        let image_id = derive_image(
            self.project,
            &request.command,
            binding,
            *asset,
            current.image,
        );
        require(
            self.images.get(&image_id.to_string(), b)?.is_none(),
            "immutable image key already bound",
        )?;
        let image = Image {
            pinned_content: crate::history::reference_dependencies::clone_blobs(
                &current.pinned_content,
                b,
            )?,
            auxiliary: crate::history::reference_dependencies::clone_blobs(&current.auxiliary, b)?,
            author_revision: after.revision,
            id: image_id,
            owner: *asset,
            codec: codec.clone(),
            representation: Representation::Delta {
                base: current.image,
                delta: delta_ref.clone(),
                reverse: false,
            },
        };
        let image_ref = objects.put(self.project, Role::Image, &image, b)?;
        objects.ledger_image(&image_ref, &image);
        let images = self.images.put(image_id.to_string(), image_ref, b)?;
        let next = AuthorOwner {
            pinned_content: crate::history::reference_dependencies::clone_blobs(
                &current.pinned_content,
                b,
            )?,
            auxiliary: crate::history::reference_dependencies::clone_blobs(&current.auxiliary, b)?,
            owner: *asset,
            image: image_id,
            revision: after.revision,
        };
        let slot_ref = objects.put(self.project, Role::AuthorOwner, &next, b)?;
        let author = self.author.put(asset.to_string(), slot_ref, b)?;
        let mut owners = self.owners.clone();
        owners.insert(*asset, next);
        let request_ref = objects.put(
            self.project,
            Role::Request,
            &RequestDataBorrowed::Author { value: request },
            b,
        )?;
        let effect = Effect::Domain {
            owner: *asset,
            before: current.image,
            after: image_id,
            before_revision: before.revision,
            after_revision: after.revision,
            saved_image_at_creation: selection.map(|s| s.image),
            source: sparse_source.map(|(s, _)| s.clone()),
            codec,
            delta: delta_ref,
            forward_diff: forward,
            reverse_diff: reverse,
        };
        let effect_ref = objects.put(self.project, Role::Effect, &effect, b)?;
        let charge = change.estimated_bytes() as u64;
        let entry = Entry {
            logical_id: change.id,
            label: change.label.clone(),
            origin: Origin::Single {
                request: request_ref.clone(),
            },
            effect: effect_ref,
            forward_requirements: change.authorization_requirements(false).to_vec(),
            reverse_requirements: change.authorization_requirements(true).to_vec(),
            charge,
        };
        let entry_ref = objects.put(self.project, Role::HistoryEntry, &entry, b)?;
        objects.ledger_entry(&entry_ref, &entry, &effect);
        let change = change.with_reference_entry(history::StoredEntry {
            reference: entry_ref,
            effect,
            request: request_ref,
        });
        Ok(DomainStage {
            change,
            author,
            images,
            owners,
            objects,
            transition_reservation,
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
        let lane = self
            .lane
            .lock()
            .map_err(|_| invalid("publication lane poisoned"))?;
        require(
            lane.owns_transition(self.head.bytes.as_ref(), &actual)?,
            "project HEAD changed outside this owning publication lane",
        )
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

/// 原 owning source 的只读冻结输入；不是第二个 Runtime 或 Session。
pub(crate) struct DomainFullSource<'a> {
    pub project: ProjectId,
    pub author: &'a Index,
    pub images: &'a Index,
    pub owners: &'a BTreeMap<AssetId, AuthorOwner>,
    pub selections: &'a BTreeMap<AssetId, SavedOwner>,
    pub witness: &'a FrozenResourceSource,
    pub verified: &'a ObjectBatch,
}
/// 在原 owned prepare 内编码完整候选；交还 Session 后只做来源重验和原子安装。
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage_domain_full(
    source: DomainFullSource<'_>,
    state: &ProjectResourceState,
    request: &ProjectSessionEditRequest,
    change: crate::ProjectChangeSet,
    domain: &dyn ProjectDomainAdapter,
    allocation: Option<cell_id::CellId>,
    upper: crate::ProjectDomainFullActionUpperBound,
    b: &mut Budget,
) -> Result<DomainStage> {
    use db::ReversibleOperation;
    let crate::ProjectCommand::ApplySemanticAction {
        asset,
        request: action,
    } = &request.command.command
    else {
        return Err(invalid("Full event request"));
    };
    require(
        domain.supports_full_action(action),
        "Full producer is not enabled",
    )?;
    require(
        change.label == request.command.label,
        "Full original command label",
    )?;
    let profile = domain
        .persistence_descriptor()
        .ok_or_else(|| invalid("Full domain descriptor"))?;
    let current = source
        .owners
        .get(asset)
        .ok_or_else(|| invalid("Full current owner"))?;
    let selection = source.selections.get(asset);
    let [
        crate::ProjectResourceOperation::SetWorkingCopy {
            asset: operation_owner,
            before: Some(before),
            after: Some(after),
        },
    ] = change.operations()
    else {
        return Err(invalid(
            "Full must be one owning SetWorkingCopy without topology edits",
        ));
    };
    require(
        asset == operation_owner
            && before.revision == current.revision
            && state.working_copies.get(asset) == Some(before.as_ref())
            && after.revision
                == before
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| budget("Full author revision"))?
            && before.domain == domain.domain().as_str()
            && after.domain == before.domain,
        "Full owning source/revision/domain",
    )?;
    require(
        source.witness.header.cursor == request.expected
            && source.witness.header.catalog.project == source.project,
        "Full original source cursor/project",
    )?;
    let binding = author_binding(request, b)?;
    let expected_allocation = domain.requires_local_identity_allocation(action).then(|| {
        super::derive_domain_allocation(
            source.project,
            &request.command,
            binding,
            *asset,
            current.image,
        )
    });
    require(
        allocation == expected_allocation,
        "Full deterministic allocation",
    )?;
    let id = derive_image(
        source.project,
        &request.command,
        binding,
        *asset,
        current.image,
    );
    require(
        change.id
            == derive_change(
                source.project,
                &request.command,
                binding,
                *asset,
                current.image,
            )
            && source.images.get(&id.to_string(), b)?.is_none(),
        "Full original logical identities",
    )?;
    let codec = descriptor(domain)?;
    require(
        after.bytes.working_state().is_some_and(|root| {
            root.schema() == codec.working_schema
                && before
                    .bytes
                    .working_state()
                    .is_some_and(|source| source.referenced_assets() == root.referenced_assets())
        }),
        "Full after owning root",
    )?;
    let bytes = after.bytes.materialize(profile.max_body_bytes as usize)?;
    require(
        bytes.len() as u64 <= upper.output_bytes,
        "Full actual canonical body bound",
    )?;
    // Vec→Arc 的重叠投影在实际复制前收费；原 Full upper 仍留在同一作业账。
    let overlap = (bytes.len() as u64)
        .checked_mul(2)
        .ok_or_else(|| budget("Full raw overlap"))?;
    b.work(overlap)?;
    b.stage(overlap)?;
    b.resident(overlap)?;
    let mut objects = ObjectBatch::default();
    objects.merge_charged(source.verified, b)?;
    let body = objects.raw(source.project, Arc::from(bytes), b)?;
    // 在 put 的完整 Envelope 之前先用原有限 cap 检查全部 ProjectChange，不截断。
    let forward_bytes = measure_payload_for_role(
        &change.forward_changes(),
        Role::Diff,
        upper.paired_diff_bytes,
        b,
    )?;
    let reverse_bytes = measure_payload_for_role(
        &change.reverse_changes(),
        Role::Diff,
        upper.paired_diff_bytes,
        b,
    )?;
    require(
        forward_bytes
            .checked_add(reverse_bytes)
            .is_some_and(|n| n <= upper.paired_diff_bytes),
        "Full complete paired Diff bound",
    )?;
    let forward = objects.put(source.project, Role::Diff, &change.forward_changes(), b)?;
    let reverse = objects.put(source.project, Role::Diff, &change.reverse_changes(), b)?;
    // Cold及后续精确Entry复用都以完整Envelope长度准入；作者安装前采用同一口径。
    require(
        forward
            .length
            .checked_add(reverse.length)
            .is_some_and(|n| n <= upper.paired_diff_bytes && n <= profile.max_paired_diff_bytes),
        "Full persisted paired Diff bound",
    )?;
    let image = Image {
        pinned_content: crate::history::reference_dependencies::clone_blobs(
            &current.pinned_content,
            b,
        )?,
        auxiliary: crate::history::reference_dependencies::clone_blobs(&current.auxiliary, b)?,
        author_revision: after.revision,
        id,
        owner: *asset,
        codec: codec.clone(),
        representation: Representation::Full {
            semantic_digest: body.digest,
            body,
        },
    };
    let image_ref = objects.put(source.project, Role::Image, &image, b)?;
    objects.ledger_image(&image_ref, &image);
    let images = source.images.put(id.to_string(), image_ref, b)?;
    let owner = AuthorOwner {
        pinned_content: crate::history::reference_dependencies::clone_blobs(
            &current.pinned_content,
            b,
        )?,
        auxiliary: crate::history::reference_dependencies::clone_blobs(&current.auxiliary, b)?,
        owner: *asset,
        image: id,
        revision: after.revision,
    };
    let owner_ref = objects.put(source.project, Role::AuthorOwner, &owner, b)?;
    let author = source.author.put(asset.to_string(), owner_ref, b)?;
    let mut owners = source.owners.clone();
    owners.insert(*asset, owner);
    let original = objects.put(
        source.project,
        Role::Request,
        &RequestDataBorrowed::Author { value: request },
        b,
    )?;
    let effect = Effect::DomainFull {
        owner: *asset,
        before: current.image,
        after: id,
        before_revision: before.revision,
        after_revision: after.revision,
        saved_image_at_creation: selection.map(|s| s.image),
        source: source.witness.clone(),
        codec,
        allocation,
        forward_diff: forward,
        reverse_diff: reverse,
    };
    let effect_ref = objects.put(source.project, Role::Effect, &effect, b)?;
    let entry = Entry {
        logical_id: change.id,
        label: change.label.clone(),
        origin: Origin::Single {
            request: original.clone(),
        },
        effect: effect_ref,
        forward_requirements: change.authorization_requirements(false).to_vec(),
        reverse_requirements: change.authorization_requirements(true).to_vec(),
        charge: change.estimated_bytes() as u64,
    };
    let entry_ref = objects.put(source.project, Role::HistoryEntry, &entry, b)?;
    objects.ledger_entry(&entry_ref, &entry, &effect);
    let change = change.with_reference_entry(history::StoredEntry {
        reference: entry_ref,
        effect,
        request: original,
    });
    Ok(DomainStage {
        change,
        author,
        images,
        owners,
        objects,
        transition_reservation: None,
    })
}
