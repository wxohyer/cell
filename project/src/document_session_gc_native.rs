//! Native generation pins and whole-segment reclamation. Epoch zero uses the
//! immutable bootstrap as its lock inode. Rotating the independent physical
//! epoch does not change any semantic revision or any immutable page address.
use super::*;
use cell_storage::{DesktopFsStorage, DesktopRecordLease, Storage, StorageError};
use std::{
    path::Path,
    sync::mpsc::{self, RecvTimeoutError, SyncSender},
    thread::JoinHandle,
};

#[path = "document_session_gc_compact.rs"]
mod compact;
#[cfg(test)]
pub(in crate::document_session) use compact::LOSE_RELOCATION_ACK;

const DIRECTORY: &str = ".cell/document-storage";
const INVENTORY_MAX: usize = 32768;
const REMOVE_BATCH: usize = 16;
const GC_READ_BYTES: u64 = 32 << 20;
const GC_READ_RANGES: u32 = 32768;

fn path(name: &str) -> Result<VirtualPath> {
    VirtualPath::new(StorageScheme::Project, name).map_err(storage_read_error)
}
fn epoch_path(epoch: u64) -> Result<VirtualPath> {
    if epoch == 0 {
        path("project.json")
    } else {
        path(&format!("{DIRECTORY}/readers/{epoch:016x}.lock"))
    }
}
fn epoch_control() -> Result<VirtualPath> {
    path(&format!("{DIRECTORY}/reader-epoch"))
}

fn selected_epoch(storage: &DesktopFsStorage) -> Result<u64> {
    let bytes = match storage.read(
        &epoch_control()?,
        &OperationContext::default().with_budget(8),
    ) {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound(_)) => return Ok(0),
        Err(error) => return Err(storage_read_error(error)),
    };
    let epoch = u64::from_le_bytes(
        bytes
            .try_into()
            .map_err(|_| damaged("invalid storage reader epoch"))?,
    );
    if epoch == 0 {
        return Err(damaged("invalid published reader epoch"));
    }
    Ok(epoch)
}

pub(in crate::document_session) struct ReaderLease {
    epoch: u64,
    _lock: DesktopRecordLease,
}

pub(in crate::document_session) fn pin(storage: &DesktopFsStorage) -> Result<Arc<ReaderLease>> {
    const ATTEMPTS: usize = 4;
    for attempt in 1..=ATTEMPTS {
        let epoch = selected_epoch(storage)?;
        let record = epoch_path(epoch)?;
        let locked = match storage.try_lock_project_record(&record, false) {
            Ok(Some(locked)) => locked,
            // Rotation can retire the record we just selected. But the writer
            // publishes a new record *before* selecting it, so a still-selected
            // missing record is incomplete storage, not a revision conflict.
            Err(StorageError::NotFound(_))
                if attempt == ATTEMPTS && epoch != 0 && selected_epoch(storage)? == epoch =>
            {
                return Err(damaged(format!(
                    "工程目录不完整，缺少读代记录 {}。请从完整工程重新复制或解压，保留隐藏目录 .cell 和 readers 下的 .lock 文件。",
                    record.path()
                )));
            }
            Ok(None) | Err(StorageError::NotFound(_)) => continue,
            Err(error) => return Err(storage_read_error(error)),
        };
        if selected_epoch(storage)? == epoch {
            return Ok(Arc::new(ReaderLease {
                epoch,
                _lock: locked,
            }));
        }
    }
    Err(ProjectCommandError::new(
        ProjectErrorCode::RevisionConflict,
        "reader epoch changed during mount",
    ))
}

struct Retired {
    through: u64,
    candidates: BTreeMap<BlobId, u64>,
}

#[derive(Default)]
struct Sweep {
    cache: gc_roots::RootCache,
    retired: Option<Retired>,
}

struct Runner {
    publisher: ProjectPublisher<DesktopFsStorage>,
    publishing: Arc<AtomicBool>,
    writer: ProjectReferenceWriterGuard,
    state: Arc<Mutex<State>>,
    pin: Arc<Mutex<Arc<ReaderLease>>>,
    sweep: Mutex<Sweep>,
    status: Mutex<Option<ProjectDocumentMaintenanceStatus>>,
    inventory: Mutex<Option<(u64, BTreeMap<BlobId, u64>)>>,
    retiring: Mutex<BTreeSet<BlobId>>,
    retired_batch: std::sync::Condvar,
}

pub(super) struct Maintenance {
    pin: Arc<Mutex<Arc<ReaderLease>>>,
    runner: Option<Arc<Runner>>,
    worker: Mutex<Option<(SyncSender<()>, JoinHandle<()>)>>,
}

impl Maintenance {
    pub(super) fn new(
        root: &Path,
        pin: Arc<ReaderLease>,
        writer: Option<ProjectReferenceWriterGuard>,
        state: Arc<Mutex<State>>,
        publishing: Arc<AtomicBool>,
        identity: &cell_storage::DesktopProjectMountIdentity,
    ) -> Result<Self> {
        let pin = Arc::new(Mutex::new(pin));
        let runner = if let Some(writer) = writer {
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, root)
                .build()
                .map_err(storage_read_error)?;
            if !storage.same_project_mount(identity) {
                return Err(damaged(
                    "maintenance mount differs from the selected project",
                ));
            }
            Some(Arc::new(Runner {
                publisher: ProjectPublisher::new(storage),
                publishing,
                writer,
                state,
                pin: Arc::clone(&pin),
                sweep: Mutex::new(Sweep::default()),
                status: Mutex::new(None),
                inventory: Mutex::new(None),
                retiring: Mutex::new(BTreeSet::new()),
                retired_batch: std::sync::Condvar::new(),
            }))
        } else {
            None
        };
        Ok(Self {
            pin,
            runner,
            worker: Mutex::new(None),
        })
    }
    pub(super) fn read_pin(&self) -> PortResult<Arc<ReaderLease>> {
        self.pin
            .lock()
            .map(|pin| Arc::clone(&pin))
            .map_err(|_| conflict("storage epoch pin unavailable"))
    }
    /// A crashed, unpublished command may be retried with the same segment
    /// ID. Only this exact ID waits for an already-started physical unlink.
    pub(super) fn wait_for_segment(&self, id: BlobId) -> PortResult<()> {
        if let Some(runner) = &self.runner {
            let held = runner
                .retiring
                .lock()
                .map_err(|_| conflict("segment retirement unavailable"))?;
            drop(
                runner
                    .retired_batch
                    .wait_while(held, |batch| batch.contains(&id))
                    .map_err(|_| conflict("segment retirement unavailable"))?,
            );
        }
        Ok(())
    }

    pub(super) fn published(&self, generation: u64, records: impl Iterator<Item = (BlobId, u64)>) {
        if let Some(runner) = &self.runner
            && let Ok(mut cache) = runner.inventory.lock()
            && let Some((at, files)) = cache.as_mut()
        {
            if at.checked_add(1) == Some(generation) {
                files.extend(records);
                if files.len() > INVENTORY_MAX {
                    *cache = None;
                    return;
                }
                *at = generation;
            } else {
                *cache = None;
            }
        }
    }
    pub(super) fn schedule(&self) {
        let Some(runner) = self.runner.as_ref() else {
            return;
        };
        let Ok(mut worker) = self.worker.lock() else {
            return;
        };
        let (sender, _) = worker.get_or_insert_with(|| {
            let (sender, receiver) = mpsc::sync_channel(1);
            let runner = Arc::clone(runner);
            let job = std::thread::spawn(move || {
                while receiver.recv().is_ok() {
                    loop {
                        let deferred = match runner.run() {
                            Ok(report) => report.deferred_for_readers,
                            Err(error) => {
                                error.code == ProjectErrorCode::RevisionConflict
                                    || runner.has_relocation()
                            }
                        };
                        if !deferred {
                            break;
                        }
                        match receiver.recv_timeout(std::time::Duration::from_secs(2)) {
                            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            });
            (sender, job)
        });
        let _ = sender.try_send(());
    }
    pub(super) fn status(&self) -> Option<ProjectDocumentMaintenanceStatus> {
        self.runner.as_ref()?.status.lock().ok()?.clone()
    }

    pub(super) fn run(&self) -> PortResult<ProjectDocumentMaintenanceReceipt> {
        let runner = self.runner.as_ref().ok_or_else(|| {
            port(
                "document maintenance",
                unsupported("a writable Native document session is required"),
            )
        })?;
        runner.run().map_err(|e| port("document maintenance", e))
    }
}

impl Drop for Maintenance {
    fn drop(&mut self) {
        if let Ok(worker) = self.worker.get_mut()
            && let Some((sender, job)) = worker.take()
        {
            drop(sender);
            let _ = job.join();
            if let Some(runner) = &self.runner {
                let released = runner.state.lock().is_ok_and(|mut state| {
                    let retained = !state.opened.is_empty() || state.saved_preview.is_some();
                    state.opened.clear();
                    state.saved_preview = None;
                    retained
                });
                if released {
                    let _ = runner.run();
                }
            }
        }
    }
}

fn list_epochs(storage: &DesktopFsStorage) -> Result<Vec<u64>> {
    let mut epochs = vec![0];
    let entries = match storage.list_bounded(&path(&format!("{DIRECTORY}/readers"))?, INVENTORY_MAX)
    {
        Ok(items) => items,
        Err(StorageError::NotFound(_)) => return Ok(epochs),
        Err(error) => return Err(storage_read_error(error)),
    };
    if entries.len() > INVENTORY_MAX {
        return Err(budget("reader epoch inventory exceeds maintenance budget"));
    }
    for item in entries {
        let name = item.path.path().rsplit('/').next().unwrap_or_default();
        if let Some(value) = name
            .strip_suffix(".lock")
            .and_then(|s| u64::from_str_radix(s, 16).ok())
            && value != 0
            && item.path == epoch_path(value)?
            && !item.is_directory
        {
            epochs.push(value);
        }
    }
    Ok(epochs)
}

impl Runner {
    fn storage(&self) -> &DesktopFsStorage {
        self.publisher.storage()
    }

    fn run(&self) -> Result<ProjectDocumentMaintenanceReceipt> {
        let result = self.run_inner();
        let status = match &result {
            Ok(report) => ProjectDocumentMaintenanceStatus::Completed(*report),
            Err(error) => ProjectDocumentMaintenanceStatus::Failed(error.diagnostic()),
        };
        if let Ok(mut last) = self.status.lock() {
            if last.as_ref() != Some(&status) {
                // Keep background failures observable without calling a failed
                // optional GC pass a failed author save.
                if let ProjectDocumentMaintenanceStatus::Failed(diagnostic) = &status
                    && diagnostic.code != ProjectErrorCode::RevisionConflict
                {
                    eprintln!(
                        "Cell document storage maintenance: {:?}: {}",
                        diagnostic.code, diagnostic.message
                    );
                }
                *last = Some(status);
            }
        }
        result
    }

    fn run_inner(&self) -> Result<ProjectDocumentMaintenanceReceipt> {
        let mut sweep = self
            .sweep
            .lock()
            .map_err(|_| damaged("document maintenance lock poisoned"))?;
        self.reconcile_relocation()?;
        self.at_selection(&mut sweep, true)
    }

    fn at_selection(
        &self,
        sweep: &mut Sweep,
        allow_compaction: bool,
    ) -> Result<ProjectDocumentMaintenanceReceipt> {
        let (head, image, history, archives) = {
            let state = self
                .state
                .lock()
                .map_err(|_| damaged("document state lock poisoned"))?;
            if state.pending.is_some()
                || state.publication_uncertain
                || state.author != state.durable
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "publication in progress",
                ));
            }
            (
                state.durable.clone(),
                state.durable_image,
                gc_roots::history_snapshot(&state)?,
                state.resource_history.retained(),
            )
        };
        let mut live = BTreeSet::new();
        for body in history {
            body.retain_segments(&mut live);
        }
        self.writer.publication_check(head.project)?;
        let context = OperationContext::default();
        if pollster::block_on(read_selected_head(self.storage(), &context))?.1 != image {
            return Err(damaged("document HEAD changed before maintenance"));
        }
        // If atomic epoch publication installed its target before reporting
        // an error, attach to the observed generation; outstanding old pins
        // remain valid until their own operations finish.
        let epoch = selected_epoch(self.storage())?;
        {
            let mut held = self
                .pin
                .lock()
                .map_err(|_| damaged("writer epoch pin poisoned"))?;
            if held.epoch != epoch {
                *held = pin(self.storage())?;
            }
        }
        let mut report = ProjectDocumentMaintenanceReceipt {
            reader_epoch: epoch,
            ..Default::default()
        };
        let reader = Reader::new(self.storage(), head.project, &context);
        let mut budget = DocumentStorageReadBudget::new(GC_READ_BYTES, GC_READ_RANGES);
        live.extend(pollster::block_on(sweep.cache.collect(
            &reader,
            &head,
            &mut budget,
        ))?);
        for slot in 0..RECOVERY_HEAD_SLOTS.len() {
            if let Some((previous, _)) =
                pollster::block_on(read_recovery_head(self.storage(), slot, &context))?
            {
                live.extend(pollster::block_on(sweep.cache.collect(
                    &reader,
                    &previous,
                    &mut budget,
                ))?);
            }
        }
        pollster::block_on(
            sweep
                .cache
                .retain_archives(&reader, archives, &mut budget, &mut live),
        )?;
        if allow_compaction
            && head.author_directory == head.saved_directory
            && head.project_metadata == head.saved_project_metadata
            && head.sequence == head.saved_through
            && self.can_compact(image)?
            && pollster::block_on(sweep.cache.saved_segment_count(&reader, &head, &mut budget))?
                >= 16
        {
            match self.compact_clean(&reader, &head, image)? {
                compact::CompactAttempt::Installed(bytes) => {
                    let mut collected = self.at_selection(sweep, false)?;
                    collected.dense_segment_bytes = bytes;
                    return Ok(collected);
                }
                compact::CompactAttempt::BudgetLimited => report.compaction_budget_limited = true,
                compact::CompactAttempt::Deferred => {}
            }
        }
        let mut inventory = {
            let cache = self
                .inventory
                .lock()
                .map_err(|_| damaged("segment inventory lock poisoned"))?;
            cache
                .as_ref()
                .filter(|(at, _)| *at == head.generation)
                .map(|(_, files)| files.clone())
        };
        if inventory.is_none() {
            let mut files = BTreeMap::new();
            for item in self
                .storage()
                .list_bounded(&path(&format!("{DIRECTORY}/segments"))?, INVENTORY_MAX)
                .map_err(storage_read_error)?
            {
                let name = item.path.path().rsplit('/').next().unwrap_or_default();
                let Some(id) = name
                    .strip_suffix(".dat")
                    .and_then(|v| format!("blob:{v}").parse::<BlobId>().ok())
                else {
                    continue;
                };
                if !item.is_directory
                    && crate::document_storage::segment_path(id).map_err(storage_read_error)?
                        == item.path
                {
                    files.insert(id, item.len);
                }
            }
            inventory = Some(files);
        }
        let mut inventory = inventory.expect("initial or incremental segment inventory");
        report.examined_segments = inventory.len();
        self.writer.publication_check(head.project)?;
        if pollster::block_on(read_selected_head(self.storage(), &context))?.1 != image {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "document HEAD changed while marking",
            ));
        }
        {
            let _state = self.unchanged(image)?;
            *self
                .inventory
                .lock()
                .map_err(|_| damaged("segment inventory lock poisoned"))? =
                Some((head.generation, inventory.clone()));
        }
        inventory.retain(|id, _| !live.contains(id));
        let mut epochs = list_epochs(self.storage())?;
        if let Some(mut retired) = sweep.retired.take() {
            retired
                .candidates
                .retain(|id, _| inventory.contains_key(id));
            if !self.remove_retired(head.project, image, &retired, &epochs, &mut report)? {
                sweep.retired = Some(retired);
                return Ok(report);
            }
            inventory.retain(|id, _| !retired.candidates.contains_key(id));
            epochs = list_epochs(self.storage())?;
        }
        if inventory.is_empty() {
            return Ok(report);
        }
        drop(self.unchanged(image)?);
        let through = report.reader_epoch;
        let next = epochs
            .iter()
            .copied()
            .max()
            .unwrap_or(through)
            .max(through)
            .checked_add(1)
            .ok_or_else(|| damaged("reader epoch exhausted"))?;
        let name = epoch_path(next)?;
        let token = next.to_le_bytes();
        self.storage()
            .write_atomic(&name, &token, &context)
            .map_err(storage_read_error)?;
        let lock = self
            .storage()
            .try_lock_project_record(&name, false)
            .map_err(storage_read_error)?
            .ok_or_else(|| damaged("new reader epoch unexpectedly busy"))?;
        let mut writer_pin = self
            .pin
            .lock()
            .map_err(|_| damaged("writer reader epoch lock poisoned"))?;
        if writer_pin.epoch != through {
            return Err(damaged("writer reader epoch changed"));
        }
        self.storage()
            .write_atomic(&epoch_control()?, &token, &context)
            .map_err(storage_read_error)?;
        *writer_pin = Arc::new(ReaderLease {
            epoch: next,
            _lock: lock,
        });
        drop(writer_pin);
        report.reader_epoch = next;
        let retired = Retired {
            through,
            candidates: inventory,
        };
        if !self.remove_retired(head.project, image, &retired, &epochs, &mut report)? {
            sweep.retired = Some(retired);
        }
        Ok(report)
    }

    fn can_compact(&self, image: BlobId) -> Result<bool> {
        let state = self.unchanged(image)?;
        Ok(state.opened.is_empty() && state.saved_preview.is_none())
    }

    fn unchanged(&self, image: BlobId) -> Result<std::sync::MutexGuard<'_, State>> {
        let state = self
            .state
            .lock()
            .map_err(|_| damaged("document state lock poisoned"))?;
        if state.durable_image != image || state.pending.is_some() || state.publication_uncertain {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "document publication changed during maintenance",
            ));
        }
        Ok(state)
    }

    fn remove_retired(
        &self,
        project: ProjectId,
        image: BlobId,
        retired: &Retired,
        epochs: &[u64],
        report: &mut ProjectDocumentMaintenanceReceipt,
    ) -> Result<bool> {
        let mut leases = Vec::new();
        let mut tokens = Vec::new();
        for &epoch in epochs.iter().filter(|epoch| **epoch <= retired.through) {
            let token = epoch_path(epoch)?;
            let Some(lease) = self
                .storage()
                .try_lock_project_record(&token, true)
                .map_err(storage_read_error)?
            else {
                report.deferred_for_readers = true;
                return Ok(false);
            };
            leases.push(lease);
            if epoch != 0 {
                tokens.push(token);
            }
        }
        let candidates: Vec<_> = retired.candidates.iter().collect();
        for batch in candidates.chunks(REMOVE_BATCH) {
            let paths = batch
                .iter()
                .map(|(id, _)| crate::document_storage::segment_path(**id))
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(storage_read_error)?;
            self.writer.publication_check(project)?;
            {
                // Reserve only this physical batch while the selected image is
                // still current. Frontend reads/edits never take the sweep lock.
                let _state = self.unchanged(image)?;
                let mut retiring = self
                    .retiring
                    .lock()
                    .map_err(|_| damaged("segment retirement lock poisoned"))?;
                retiring.extend(batch.iter().map(|(id, _)| **id));
            }
            #[cfg(test)]
            BEFORE_BATCH_UNLINK.with(|hook| {
                if let Some(hook) = hook.take() {
                    hook();
                }
            });
            let removed = (|| {
                self.writer.publication_check(project)?;
                let (_, selected) = pollster::block_on(read_selected_head(
                    self.storage(),
                    &OperationContext::default(),
                ))?;
                if selected != image {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::RevisionConflict,
                        "on-disk document HEAD changed before retired segment removal",
                    ));
                }
                self.storage()
                    .unlink_project_records(&paths)
                    .map_err(storage_read_error)
            })();
            // Update the inventory before permitting the same ID to publish.
            // A failed batch might have already unlinked a prefix.
            if let Ok(mut cache) = self.inventory.lock() {
                if removed.is_err() {
                    *cache = None;
                } else if let Some((_, files)) = cache.as_mut() {
                    for (id, _) in batch {
                        files.remove(*id);
                    }
                }
            }
            self.retiring
                .lock()
                .map_err(|_| damaged("segment retirement lock poisoned"))?
                .clear();
            self.retired_batch.notify_all();
            removed?;
            std::thread::yield_now();
            report.removed_segments += paths.len();
            report.removed_logical_bytes += batch.iter().map(|(_, bytes)| **bytes).sum::<u64>();
        }
        self.storage()
            .unlink_project_records(&tokens)
            .map_err(storage_read_error)?;
        drop(leases);
        Ok(true)
    }
}

#[cfg(test)]
thread_local! {
    pub(in crate::document_session) static BEFORE_BATCH_UNLINK: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}
