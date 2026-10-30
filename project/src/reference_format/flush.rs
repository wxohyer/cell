//! Recovery flush shares the same publication lane and actual writer guard as
//! Save. Ordinary flush permits later memory edits; cold checkpoint seals before
//! any new acceptance and installs only its verified representation metadata.
use super::*;
use crate::{
    ProjectChangeSet, ProjectDocumentBytes, ProjectDomainAdapter, ProjectEditCursor,
    ProjectResourceState,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::AsyncStorage;
use db::{AssetId, BlobId, OperationHistory};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, Weak},
};

#[derive(Default)]
pub(crate) struct Lane {
    pub(crate) projections: Vec<Arc<PrefixProjectionCarrier>>,
    pub(crate) read_lineages: Vec<Weak<super::read_lineage::ReadLineage>>,
    #[cfg(feature = "memory-first-authoring")]
    pub(crate) save: Option<Arc<crate::history::reference_save::ReferenceSaveFlight>>,
    flight: Option<Arc<Flight>>,
    signal: Arc<ProgressSignal>,
}
impl Lane {
    pub(crate) fn has_recovery_flight(&self) -> bool {
        self.flight.is_some()
    }
    pub(crate) fn recovery_target_ordinal(&self) -> Option<u64> {
        self.flight.as_ref().map(|f| f.source.through_sequence)
    }
    pub(crate) fn acceptance_gate(&self) -> Result<()> {
        #[cfg(feature = "memory-first-authoring")]
        if let Some(save) = &self.save {
            return save.acceptance_gate();
        }
        if let Some(flight) = &self.flight {
            let state = flight
                .status
                .lock()
                .map_err(|_| invalid("publication flight poisoned"))?;
            if flight.sealed || matches!(*state, Status::Unknown) {
                return Err(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::OperationFailed,
                    "publication lane Busy; no command accepted",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn sealed(&self) -> bool {
        self.acceptance_gate().is_err()
    }
    pub(crate) fn uncertain(&self) -> bool {
        #[cfg(feature = "memory-first-authoring")]
        if let Some(save) = &self.save {
            return save.uncertain();
        }
        self.flight.as_ref().is_some_and(|f| {
            f.status
                .lock()
                .map(|s| matches!(*s, Status::Unknown))
                .unwrap_or(true)
        })
    }
}
enum Status {
    Pending,
    Projecting,
    Writing,
    KnownFailed,
    Unknown,
    Confirmed(publication::ConfirmedHead),
}
struct Flight {
    source: Arc<Snapshot>,
    sealed: bool,
    status: Mutex<Status>,
    plan: Mutex<Option<Arc<publication::PreparedPublication>>>,
    projection: Mutex<Option<CheckpointProjection>>,
    job: Mutex<Option<WalProjectionJob>>,
    acknowledged: std::sync::atomic::AtomicBool,
    signal: Arc<ProgressSignal>,
    failure: Mutex<Option<crate::ProjectCommandError>>,
}
#[derive(Clone)]
pub(crate) struct FrozenFlush {
    source: Arc<Snapshot>,
    flight: Arc<Flight>,
    lane: Arc<Mutex<Lane>>,
}
struct Snapshot {
    project: db::ProjectId,
    head: publication::ConfirmedHead,
    fence: PublicationFence,
    pending: PendingReservations,
    base_wal: QuotaSet,
    control: ControlReservation,
    through_sequence: u64,
    through_cursor: ProjectEditCursor,
    pending_count: u64,
    state: ObjectRef,
    tip: Option<ObjectRef>,
    images: Index,

    checkpoint: bool,
    history_ledger: HistoryLedger,
    expired_through: u64,
}
impl Snapshot {
    fn projected_state(&self) -> Result<ObjectRef> {
        match self.pending.last() {
            Some(row) => row
                .projected()
                .map(|p| p.state.clone())
                .ok_or_else(|| invalid("frozen prefix state is not projected")),
            None => Ok(self.state.clone()),
        }
    }
    fn projected_tip(&self) -> Result<Option<ObjectRef>> {
        match self.pending.last() {
            Some(row) => row
                .projected()
                .map(|p| Some(p.frame.clone()))
                .ok_or_else(|| invalid("frozen prefix frame is not projected")),
            None => Ok(self.tip.clone()),
        }
    }
}
#[derive(Clone)]
struct CheckpointProjection {
    history_ledger: HistoryLedger,
    images: Index,
    state: ObjectRef,
    expired_through: u64,
}
pub(crate) struct PreparedFlush(FrozenFlush);

#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct FlushPublicationProbe {
    pub(crate) phase: &'static str,
    pub(crate) identity: usize,
    pub(crate) project: db::ProjectId,
    pub(crate) through: u64,
    pub(crate) cursor: ProjectEditCursor,
    pub(crate) checkpoint: bool,
    pub(crate) source_head: BlobId,
    pub(crate) source_state: Option<ObjectRef>,
    pub(crate) source_checkpoint: ObjectRef,
    pub(crate) plan: Option<crate::ProjectReferencePublicationRecovery>,
    pub(crate) job: Option<super::wal_projection::ProjectionTaskProbe>,
    pub(crate) quota: Option<BudgetAllowance>,
    pub(crate) job_leased: bool,
}

#[cfg(test)]
impl PreparedFlush {
    /// 只观察真实publisher/job，不推进任务，不改变phase/预算或存储。
    pub(crate) fn publication_probe_for_test(&self) -> Result<FlushPublicationProbe> {
        let phase = {
            let status = self
                .0
                .flight
                .status
                .lock()
                .map_err(|_| invalid("publication probe status poisoned"))?;
            match &*status {
                Status::Pending => "Pending",
                Status::Projecting => "Projecting",
                Status::Writing => "Writing",
                Status::KnownFailed => "KnownFailed",
                Status::Unknown => "Unknown",
                Status::Confirmed(_) => "Confirmed",
            }
        };
        let plan = self
            .0
            .flight
            .plan
            .lock()
            .map_err(|_| invalid("publication probe plan poisoned"))?
            .as_ref()
            .map(|plan| plan.recovery_context());
        let (job, quota, job_leased) = {
            let slot = self
                .0
                .flight
                .job
                .lock()
                .map_err(|_| invalid("publication probe job poisoned"))?;
            match slot.as_ref() {
                Some(job) => {
                    let (probe, quota) = job.publication_probe_for_test()?;
                    (Some(probe), quota, false)
                }
                None => (None, None, true),
            }
        };
        Ok(FlushPublicationProbe {
            phase,
            identity: Arc::as_ptr(&self.0.flight) as usize,
            project: self.0.source.project,
            through: self.0.source.through_sequence,
            cursor: self.0.source.through_cursor,
            checkpoint: self.0.source.checkpoint,
            source_head: BlobId::for_bytes(&self.0.source.head.bytes),
            source_state: self.0.source.projected_state().ok(),
            source_checkpoint: self.0.source.head.head.root_view.checkpoint.clone(),
            plan,
            job,
            quota,
            job_leased,
        })
    }
}
impl std::fmt::Debug for FrozenFlush {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrozenReferenceFlush")
            .field("through_sequence", &self.source.through_sequence)
            .field("checkpoint", &self.source.checkpoint)
            .finish_non_exhaustive()
    }
}
#[derive(Default)]
struct ProgressSignal {
    waiters: Mutex<Vec<std::task::Waker>>,
}
impl ProgressSignal {
    fn wake(&self) {
        let waiters = self
            .waiters
            .lock()
            .map(|mut w| std::mem::take(&mut *w))
            .unwrap_or_default();
        for waiter in waiters {
            waiter.wake();
        }
    }
}
struct WaitFlight {
    flight: Arc<Flight>,
}
impl std::future::Future for WaitFlight {
    type Output = Result<()>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let mut waiters = match self.flight.signal.waiters.lock() {
            Ok(w) => w,
            Err(_) => return std::task::Poll::Ready(Err(invalid("flush wait signal poisoned"))),
        };
        let status = match self.flight.status.lock() {
            Ok(s) => s,
            Err(_) => return std::task::Poll::Ready(Err(invalid("flush flight poisoned"))),
        };
        match &*status {
            Status::Confirmed(_) => return std::task::Poll::Ready(Ok(())),
            Status::KnownFailed | Status::Unknown => {
                let error = self
                    .flight
                    .failure
                    .lock()
                    .ok()
                    .and_then(|e| e.clone())
                    .unwrap_or_else(|| {
                        invalid("original maintenance was cancelled; reservation retained")
                    });
                return std::task::Poll::Ready(Err(error));
            }
            _ => {}
        }
        if !waiters.iter().any(|w| w.will_wake(cx.waker())) {
            if waiters.len() >= 64 {
                return std::task::Poll::Ready(Err(invalid("maintenance observer bound")));
            }
            waiters.push(cx.waker().clone());
        }
        std::task::Poll::Pending
    }
}
pub(crate) struct WaitSaveLane {
    lane: Arc<Mutex<Lane>>,
    signal: Arc<ProgressSignal>,
}
impl std::future::Future for WaitSaveLane {
    type Output = Result<()>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let mut waiters = match self.signal.waiters.lock() {
            Ok(w) => w,
            Err(_) => {
                return std::task::Poll::Ready(Err(invalid("maintenance lane signal poisoned")));
            }
        };
        let lane = match self.lane.lock() {
            Ok(l) => l,
            Err(_) => return std::task::Poll::Ready(Err(invalid("maintenance lane poisoned"))),
        };
        #[cfg(feature = "memory-first-authoring")]
        if let Some(save) = &lane.save {
            if save.uncertain() {
                return std::task::Poll::Ready(Err(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::RecoveryRequired,
                    "original Save remains Unknown",
                )));
            }
            if !waiters.iter().any(|w| w.will_wake(cx.waker())) {
                if waiters.len() >= 64 {
                    return std::task::Poll::Ready(Err(invalid("maintenance observer bound")));
                }
                waiters.push(cx.waker().clone());
            }
            return std::task::Poll::Pending;
        }
        std::task::Poll::Ready(Ok(()))
    }
}
pub(crate) fn notify_lane(lane: &Arc<Mutex<Lane>>) {
    let signal = lane.lock().ok().map(|l| l.signal.clone());
    if let Some(signal) = signal {
        signal.wake();
    }
}
impl Runtime {
    pub(crate) fn wait_save_lane(&self) -> Result<WaitSaveLane> {
        let signal = self
            .lane
            .lock()
            .map_err(|_| invalid("publication lane poisoned"))?
            .signal
            .clone();
        Ok(WaitSaveLane {
            lane: self.lane.clone(),
            signal,
        })
    }
    pub(crate) fn freeze_flush(
        &self,
        _state: &ProjectResourceState,
        _history: &OperationHistory<ProjectChangeSet>,
        _domains: &[Arc<dyn ProjectDomainAdapter>],
        cursor: ProjectEditCursor,
        through_limit: Option<u64>,
    ) -> Result<Option<FrozenFlush>> {
        let mut lane = self
            .lane
            .lock()
            .map_err(|_| invalid("publication lane poisoned"))?;
        #[cfg(feature = "memory-first-authoring")]
        if lane.save.is_some() {
            return Err(invalid(
                "Save owns publication lane; recovery flush is paused",
            ));
        }
        if let Some(flight) = &lane.flight {
            return Ok(Some(FrozenFlush {
                source: flight.source.clone(),
                flight: flight.clone(),
                lane: self.lane.clone(),
            }));
        }
        // A fixed public request may drain several jobs while later edits are
        // accepted. Coverage seals the whole current source; a partial target
        // therefore uses ordinary bounded jobs and leaves that later tail.
        let checkpoint = self.maintenance_required()?
            && through_limit.is_none_or(|through| through >= self.sequence);
        if self.pending_count == 0 && !checkpoint {
            return Ok(None);
        }
        let fence = self
            .fence
            .clone()
            .ok_or_else(|| invalid("read-only recovery flush"))?;
        fence.check(self.project)?;
        self.control_reservation
            .validate_generation(&self.head.head, self.pending_count)?;
        let pending = self
            .pending_reservations
            .freeze_prefix(checkpoint, through_limit.unwrap_or(self.sequence))?;
        if pending.count == 0 && !checkpoint {
            return Ok(None);
        }
        let through_sequence = pending.last().map_or(self.sequence, |r| r.sequence);
        let through_cursor = pending.last().map_or(cursor, |r| r.cursor);
        let state = self.state_root.clone();
        let tip = self
            .latest_frame
            .clone()
            .or_else(|| self.head.head.root_view.wal_tip.clone());
        let task = self.freeze_prefix_projection_for(&pending, through_sequence, &mut lane)?;
        let job = WalProjectionJob::new(task, self.wal_ledger.clone(), checkpoint)?;
        let snapshot = Arc::new(Snapshot {
            project: self.project,
            head: self.head.clone(),
            fence,
            pending_count: pending.count,
            pending,
            base_wal: self.wal_ledger.clone(),
            control: self.control_reservation.clone(),
            through_sequence,
            through_cursor,
            state,
            tip,
            images: self.images.clone(),
            checkpoint,
            history_ledger: self.history_ledger.clone(),
            expired_through: self.expired_result_snapshots_through,
        });
        let flight = Arc::new(Flight {
            source: snapshot.clone(),
            sealed: checkpoint,
            status: Mutex::new(Status::Pending),
            plan: Mutex::new(None),
            projection: Mutex::new(None),
            job: Mutex::new(Some(job)),
            acknowledged: std::sync::atomic::AtomicBool::new(false),
            signal: Arc::new(ProgressSignal::default()),
            failure: Mutex::new(None),
        });
        lane.flight = Some(flight.clone());
        Ok(Some(FrozenFlush {
            source: snapshot,
            flight,
            lane: self.lane.clone(),
        }))
    }
    pub(crate) fn ack_flush(&mut self, prepared: PreparedFlush) -> Result<u64> {
        let frozen = prepared.0;
        let source = &frozen.source;
        require(
            Arc::ptr_eq(&self.lane, &frozen.lane)
                && self.project == source.project
                && self.head.head.project == source.project
                && source.head.head.project == source.project
                && self.head.head.root_view.wal_epoch == source.head.head.root_view.wal_epoch
                && source.through_cursor.session == self.head.head.root_view.wal_epoch,
            "flush ACK owning Session/project/epoch",
        )?;
        if frozen
            .flight
            .acknowledged
            .load(std::sync::atomic::Ordering::Acquire)
        {
            require(
                self.head.head.root_view.last_sequence >= source.through_sequence
                    && self.sequence >= source.through_sequence,
                "duplicate flush ACK requires its confirmed ordinal",
            )?;
            return Ok(source.through_cursor.seq);
        }
        let confirmed = {
            let status = frozen
                .flight
                .status
                .lock()
                .map_err(|_| invalid("publication flight poisoned"))?;
            match &*status {
                Status::Confirmed(head) => head.clone(),
                _ => return Err(invalid("flush has no confirmed exact HEAD")),
            }
        };
        require(
            self.head.bytes.as_ref() == source.head.bytes.as_ref()
                && source.through_sequence <= self.sequence
                && source.pending_count <= self.pending_count,
            "flush ACK original source/prefix",
        )?;
        let output = frozen
            .flight
            .job
            .lock()
            .map_err(|_| invalid("projection job poisoned"))?;
        let output = output
            .as_ref()
            .ok_or_else(|| invalid("confirmed projection output missing"))?;
        let mut budget = Budget::cold();
        let remaining = self
            .pending_reservations
            .retire_prefix(&source.pending, &mut budget)?;
        let exact = output.exact();
        require(
            exact.logical_bytes()
                <= source
                    .base_wal
                    .logical_bytes()
                    .checked_add(source.pending.logical as u128)
                    .ok_or_else(|| invalid("projection reservation accounting"))?,
            "projection exceeded frozen reservation",
        )?;
        require(
            confirmed.bytes.len() as u64 <= self.control_reservation.head,
            "confirmed HEAD exceeds cached canonical shape",
        )?;
        let projection = frozen
            .flight
            .projection
            .lock()
            .map_err(|_| invalid("checkpoint projection poisoned"))?
            .clone();
        let confirmed_state = source.projected_state()?;
        let confirmed_tip = source.projected_tip()?;
        if source.checkpoint {
            require(
                self.sequence == source.through_sequence,
                "sealed checkpoint cannot have accepted tail",
            )?;
            let projection =
                projection.ok_or_else(|| invalid("checkpoint verified projection missing"))?;
            self.wal_ledger = QuotaSet::default();
            self.maintenance_requested = false;
            self.history_ledger = projection.history_ledger;
            self.images = projection.images;
            self.state_root = projection.state;
            self.expired_result_snapshots_through = projection.expired_through;
        }
        let mut removed = 0u64;
        for digest in output.objects.objects.keys() {
            if let Some(bytes) = self.pending.objects.remove(digest) {
                removed += bytes.len() as u64;
            }
        }
        self.pending
            .refs
            .retain(|(_, digest), _| !output.objects.objects.contains_key(digest));
        self.pending
            .index_nodes
            .retain(|(_, r)| !output.objects.objects.contains_key(&r.digest));
        self.pending
            .history_nodes
            .retain(|(_, _, r)| !output.objects.objects.contains_key(&r.digest));
        self.pending_bytes = self
            .pending_bytes
            .checked_sub(removed)
            .ok_or_else(|| invalid("flush pending accounting"))?;
        let pending_objects = &self.pending.objects;
        self.pending.ledger_facts.retain(|(key, fact)| {
            // 派生组没有独立CAS对象；由仍待写的原Archive对象拥有。
            // 其Image已在确认前缀也必须保组，不能只按child的新字节裁剪。
            // 已确认Archive的旧完整事实留在原history ledger/CP基账，不永久留pending。
            let pending_archive_group = match key {
                history_ledger::Key::ArchivePart(digest, _) => pending_objects.contains_key(digest),
                history_ledger::Key::Object(_, _)
                | history_ledger::Key::Image(_, _)
                | history_ledger::Key::FullSourcePublication(_) => false,
            };
            if pending_archive_group {
                return true;
            }
            if let Some(reference) = &fact.reference {
                pending_objects.contains_key(&reference.digest)
            } else {
                fact.edges.iter().any(|edge| match edge.key {
                    history_ledger::Key::Object(_, digest) => pending_objects.contains_key(&digest),
                    history_ledger::Key::ArchivePart(digest, _) => {
                        pending_objects.contains_key(&digest)
                    }
                    history_ledger::Key::Image(_, _)
                    | history_ledger::Key::FullSourcePublication(_) => false,
                })
            }
        });
        self.pending_reservations = remaining;
        if !source.checkpoint {
            self.wal_ledger = exact;
        }
        self.pending_count -= source.pending_count;
        self.state_root = confirmed_state;
        self.latest_frame = confirmed_tip;
        self.head = confirmed;
        if self.sequence == source.through_sequence && self.head.head.root_view.wal_tip.is_none() {
            self.latest_frame = None;
        }
        let mut lane = self
            .lane
            .lock()
            .map_err(|_| invalid("publication lane poisoned"))?;
        require(
            lane.flight
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &frozen.flight)),
            "flush ACK flight identity",
        )?;
        lane.confirm_read_lineages(&source.head.bytes, &self.head.bytes, self.sequence);
        frozen
            .flight
            .acknowledged
            .store(true, std::sync::atomic::Ordering::Release);
        lane.flight = None;
        lane.retire_projection_carriers(source.through_sequence);
        Ok(source.through_cursor.seq)
    }
}
impl FrozenFlush {
    // 护栏拒绝不会消除既有Unknown。包括正式Port先走的prepare入口，
    // 必须继续报告原结果待判定；首次确定未发布的护栏失败仍保原错误。
    fn check_fence(&self) -> Result<()> {
        self.source
            .fence
            .check(self.source.project)
            .map_err(|error| {
                let uncertain = self
                    .flight
                    .status
                    .lock()
                    .map(|status| matches!(*status, Status::Unknown))
                    .unwrap_or(true);
                if uncertain && error.code != crate::ProjectErrorCode::RecoveryRequired {
                    crate::ProjectCommandError::new(
                        crate::ProjectErrorCode::RecoveryRequired,
                        format!("original flush remains Unknown: {error}"),
                    )
                } else {
                    error
                }
            })
    }
    pub(crate) fn prepare(self) -> Result<PreparedFlush> {
        self.check_fence()?;
        Ok(PreparedFlush(self))
    }
}
pub(crate) async fn read_mixed<
    S: AsyncStorage,
    T: serde::de::DeserializeOwned + serde::Serialize,
>(
    storage: &S,
    objects: &ObjectBatch,
    r: &ObjectRef,
    project: db::ProjectId,
    role: Role,
    b: &mut Budget,
) -> Result<T> {
    r.check(project, role)?;
    if let Some(bytes) = objects.objects.get(&r.digest) {
        b.visit()?;
        b.work(bytes.len() as u64)?;
        require(
            bytes.len() as u64 == r.length && BlobId::for_bytes(bytes) == r.digest,
            "frozen object original bytes",
        )?;
        let envelope: Envelope<T> = decode(bytes, role, b)?;
        require(
            envelope.project == project && envelope.role == role && envelope.version == VERSION,
            "frozen object envelope",
        )?;
        Ok(envelope.payload)
    } else {
        codec::read(storage, r, project, role, b).await
    }
}
async fn checkpoint<S: AsyncStorage>(
    source: &Snapshot,
    storage: &S,
    objects: &mut ObjectBatch,
    b: &mut Budget,
) -> Result<(ObjectRef, CheckpointProjection)> {
    let state = source.projected_state()?;
    let tip = source.projected_tip()?;
    let previous: Checkpoint = read_mixed(
        storage,
        objects,
        &source.head.head.root_view.checkpoint,
        source.project,
        Role::Checkpoint,
        b,
    )
    .await?;
    // Coverage is not representation maintenance or result retirement. Preserve
    // the exact accepted StateRoot, ImageIds, Saved pins and expiry boundary.
    let checkpoint = objects.put(
        source.project,
        Role::Checkpoint,
        &Checkpoint {
            save_proof: previous.save_proof,
            source_state_digest: state.digest,
            reanchored: Vec::new(),
            state: state.clone(),
            epoch: source.through_cursor.session,
            covered_sequence: source.through_sequence,
            covered_frame_id: tip.as_ref().map(|r| r.digest),
        },
        b,
    )?;
    Ok((
        checkpoint,
        CheckpointProjection {
            images: source.images.clone(),
            state: state.clone(),
            history_ledger: source.history_ledger.clone(),
            expired_through: source.expired_through,
        },
    ))
}

struct ReadyJob<'a> {
    slot: &'a Mutex<Option<WalProjectionJob>>,
    value: Option<WalProjectionJob>,
}
impl std::ops::Deref for ReadyJob<'_> {
    type Target = WalProjectionJob;
    fn deref(&self) -> &Self::Target {
        self.value.as_ref().expect("owning projection job")
    }
}
impl std::ops::DerefMut for ReadyJob<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.value.as_mut().expect("owning projection job")
    }
}
impl Drop for ReadyJob<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = self.value.take();
        }
    }
}
struct Attempt<'a> {
    flight: &'a Flight,
    finished: bool,
    uncertain_before: bool,
}
impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if !self.finished {
            if let Ok(mut status) = self.flight.status.lock() {
                let uncertain = self.uncertain_before || matches!(*status, Status::Writing);
                if let Ok(mut failure) = self.flight.failure.lock() {
                    *failure = Some(crate::ProjectCommandError::new(
                        if uncertain {
                            crate::ProjectErrorCode::RecoveryRequired
                        } else {
                            crate::ProjectErrorCode::OperationFailed
                        },
                        "original maintenance cancelled; prefix and reservation retained",
                    ));
                }
                *status = if uncertain {
                    Status::Unknown
                } else {
                    Status::KnownFailed
                };
            }
            self.flight.signal.wake();
        }
    }
}
impl PreparedFlush {
    pub(crate) async fn persist<S: AsyncStorage>(&self, storage: &S) -> Result<()> {
        self.0.check_fence()?;
        let (was_unknown, join) = {
            let mut status = self
                .0
                .flight
                .status
                .lock()
                .map_err(|_| invalid("flush flight poisoned"))?;
            if matches!(*status, Status::Confirmed(_)) {
                return Ok(());
            }
            let was_unknown = matches!(*status, Status::Unknown);
            let join = matches!(*status, Status::Writing | Status::Projecting);
            if !join {
                *status = Status::Projecting;
            }
            (was_unknown, join)
        };
        if join {
            return WaitFlight {
                flight: self.0.flight.clone(),
            }
            .await;
        }
        let mut attempt = Attempt {
            flight: &self.0.flight,
            finished: false,
            uncertain_before: was_unknown,
        };
        let mut result = self.persist_inner(storage).await;
        if was_unknown {
            if let Err(error) = &result {
                if error.code != crate::ProjectErrorCode::RecoveryRequired {
                    result = Err(crate::ProjectCommandError::new(
                        crate::ProjectErrorCode::RecoveryRequired,
                        format!("original flush remains Unknown: {error}"),
                    ));
                }
            }
        }
        if let Err(error) = &result {
            let mut status = self
                .0
                .flight
                .status
                .lock()
                .map_err(|_| invalid("flush flight poisoned"))?;
            *self
                .0
                .flight
                .failure
                .lock()
                .map_err(|_| invalid("flush outcome poisoned"))? = Some(error.clone());
            *status = if error.code == crate::ProjectErrorCode::RecoveryRequired {
                Status::Unknown
            } else {
                Status::KnownFailed
            };
        }
        attempt.finished = true;
        self.0.flight.signal.wake();
        result
    }
    async fn persist_inner<S: AsyncStorage>(&self, storage: &S) -> Result<()> {
        let source = &self.0.source;
        loop {
            let step = {
                let mut slot = self
                    .0
                    .flight
                    .job
                    .lock()
                    .map_err(|_| invalid("projection job poisoned"))?;
                require(slot.is_some(), "original projection job must remain owned")?;
                slot.as_mut().expect("projection initialized").step()?
            };
            if step == ProjectionStep::Ready {
                break;
            }
            crate::task_host::yield_maintenance_turn().await?;
        }
        let value = self
            .0
            .flight
            .job
            .lock()
            .map_err(|_| invalid("projection job poisoned"))?
            .take()
            .ok_or_else(|| invalid("projection job already owned"))?;
        let mut job = ReadyJob {
            slot: &self.0.flight.job,
            value: Some(value),
        };
        let existing = {
            self.0
                .flight
                .plan
                .lock()
                .map_err(|_| invalid("flush plan poisoned"))?
                .clone()
        };
        let plan = if let Some(plan) = existing {
            plan
        } else {
            let mut objects = job.publication_objects()?;
            let source_state = source.projected_state()?;
            let source_tip = source.projected_tip()?;
            let mut head = source.head.head.clone();
            head.root_view.last_sequence = source.through_sequence;
            head.root_view.wal_tip = source_tip.clone();
            let state = if source.checkpoint {
                let (checkpoint, projection) = checkpoint(
                    source,
                    storage,
                    &mut objects,
                    &mut job.budgets_mut()?.publication,
                )
                .await?;
                head.root_view.checkpoint = checkpoint;
                head.root_view.covered_sequence = source.through_sequence;
                head.root_view.covered_frame_id = source_tip.as_ref().map(|r| r.digest);
                head.root_view.wal_tip = None;
                let state = projection.state.clone();
                *self
                    .0
                    .flight
                    .projection
                    .lock()
                    .map_err(|_| invalid("checkpoint projection poisoned"))? = Some(projection);
                state
            } else {
                source_state
            };
            let plan = Arc::new(publication::PreparedPublication::prepare(
                source.project,
                Some(source.head.bytes.to_vec()),
                head,
                SystemIdGenerator.generate(),
                vec![state],
                objects,
                &mut job.budgets_mut()?.publication,
            )?);
            *self
                .0
                .flight
                .plan
                .lock()
                .map_err(|_| invalid("flush plan poisoned"))? = Some(plan.clone());
            plan
        };
        // The original acceptance reserves one successful publication. A later
        // explicit retry/query reuses the SAME plan and transfers only missing
        // phase allowance from this SAME job's remaining budget. No consumed
        // charge is reset, and exhausting that owner leaves Unknown intact.
        {
            let budgets = job.budgets_mut()?;
            plan.fund_reconcile(&mut budgets.parent, &mut budgets.publication)?;
        }
        *self
            .0
            .flight
            .status
            .lock()
            .map_err(|_| invalid("flush flight poisoned"))? = Status::Writing;
        let confirmed = match plan
            .reconcile(storage, &source.fence, &mut job.budgets_mut()?.publication)
            .await?
        {
            Some(head) => head,
            None => {
                {
                    let budgets = job.budgets_mut()?;
                    plan.fund_persist(&mut budgets.parent, &mut budgets.publication)?;
                }
                plan.persist(storage, &source.fence, &mut job.budgets_mut()?.publication)
                    .await?
            }
        };
        drop(job);
        *self
            .0
            .flight
            .status
            .lock()
            .map_err(|_| invalid("flush flight poisoned"))? = Status::Confirmed(confirmed);
        Ok(())
    }
}
impl Lane {
    pub(crate) fn owns_transition(&self, source: &[u8], actual: &[u8]) -> Result<bool> {
        #[cfg(feature = "memory-first-authoring")]
        if let Some(save) = &self.save {
            return save.owns_transition(source, actual);
        }
        let Some(flight) = &self.flight else {
            return Ok(false);
        };
        let plan = flight
            .plan
            .lock()
            .map_err(|_| invalid("publication plan poisoned"))?;
        Ok(plan
            .as_ref()
            .is_some_and(|p| p.source() == Some(source) && p.recognizes_head(actual)))
    }
}

impl Lane {
    pub(crate) fn occupied(&self) -> bool {
        #[cfg(feature = "memory-first-authoring")]
        if self.save.is_some() {
            return true;
        }
        self.flight.is_some()
    }
}

impl Lane {
    pub(crate) fn needs_reconciliation(&self) -> bool {
        #[cfg(feature = "memory-first-authoring")]
        if let Some(save) = &self.save {
            return save.needs_reconcile();
        }
        self.flight.as_ref().is_some_and(|flight| {
            flight
                .status
                .lock()
                .map(|s| matches!(*s, Status::Unknown | Status::Confirmed(_)))
                .unwrap_or(true)
        })
    }
}
