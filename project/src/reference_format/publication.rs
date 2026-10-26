//! One mutable HEAD under the owning Session's continuously held writer lease.
//! Exact comparisons plus atomic replace are guarded replace, never Storage CAS.
use super::*;
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use db::{BlobId, ProjectId};
use std::sync::Arc;

// These allowances are also used when the original flush explicitly resumes.
// Initial publication is guaranteed by ControlReservation; later fault/query
// attempts must be funded separately from that same job's unspent remainder.
const RECONCILE_IO: u64 = 4 * CONTROL_BYTES;
const RECONCILE_WORK: u64 = 4 * CONTROL_BYTES;
const RECONCILE_STAGE: u64 = 2 * CONTROL_BYTES;
const PERSIST_IO: u64 = 8 * CONTROL_BYTES;
const PERSIST_WORK: u64 = 8 * CONTROL_BYTES;
const PERSIST_STAGE: u64 = 4 * CONTROL_BYTES;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct ProjectReferenceWriterGuard(Arc<dyn Fn(ProjectId, bool) -> Result<()> + Send + Sync>);
#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
pub struct ProjectReferenceWriterGuard(std::rc::Rc<dyn Fn(ProjectId, bool) -> Result<()>>);
pub(crate) type PublicationFence = ProjectReferenceWriterGuard;
impl ProjectReferenceWriterGuard {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn native(lease: Arc<std::sync::Mutex<crate::ProjectWriteLease>>) -> Self {
        Self(Arc::new(move |project, publication| {
            let mut held = lease.lock().map_err(|_| invalid("writer lease poisoned"))?;
            require(
                held.record().project_id == project,
                "writer guard project binding",
            )?;
            if let Some(error) = held.health_error() {
                return Err(io(error));
            }
            if publication {
                held.heartbeat().map_err(io)
            } else {
                Ok(())
            }
        }))
    }
    #[cfg(target_arch = "wasm32")]
    pub fn web(lease: std::rc::Rc<crate::WebProjectWriteLease>) -> Self {
        Self(std::rc::Rc::new(move |project, _publication| {
            require(lease.project() == project, "writer guard project binding")?;
            lease.check_held().map_err(io)
        }))
    }
    /// Trusted backend boundary for an external exclusive writer implementation.
    /// The owned capability must hold its actual lock until final Drop, including
    /// all outstanding publication/reconciliation futures. A boolean is not a lock.
    pub fn backend(owner: Arc<dyn ProjectExclusiveBackendWriter>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let check = Arc::new(move |project, _publication| {
            require(owner.project() == project, "writer guard project binding")?;
            owner.check_exclusive()
        });
        #[cfg(target_arch = "wasm32")]
        let check = std::rc::Rc::new(move |project, _publication| {
            require(owner.project() == project, "writer guard project binding")?;
            owner.check_exclusive()
        });
        Self(check)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn unpublished_workspace(
        owner: Arc<std::sync::Mutex<db::StagedProjectWorkspace>>,
    ) -> Self {
        Self(Arc::new(move |project, _publication| {
            let held = owner
                .lock()
                .map_err(|_| invalid("creation workspace owner poisoned"))?;
            require(
                held.manifest().project_id == project && held.layout().root().is_dir(),
                "unpublished workspace ownership",
            )
        }))
    }
    pub(crate) fn check(&self, project: ProjectId) -> Result<()> {
        (self.0)(project, false)
    }
    pub(crate) fn publication_check(&self, project: ProjectId) -> Result<()> {
        (self.0)(project, true)
    }
}

pub trait ProjectExclusiveBackendWriter: Send + Sync {
    fn project(&self) -> ProjectId;
    fn check_exclusive(&self) -> std::result::Result<(), crate::ProjectCommandError>;
}

pub(crate) struct PreparedPublication {
    project: ProjectId,
    plan: PublicationPlan,
    plan_ref: ObjectRef,
    intent: Vec<u8>,
    intent_digest: BlobId,
    final_head: Head,
    objects: ObjectBatch,
}
#[derive(Clone)]
pub(crate) struct ConfirmedHead {
    pub head: Head,
    pub bytes: Arc<[u8]>,
}
fn head_path() -> Result<VirtualPath> {
    VirtualPath::new(
        StorageScheme::Project,
        crate::publication::PROJECT_HEAD_PATH,
    )
    .map_err(io)
}
fn same_source(actual: Option<&[u8]>, expected: Option<&[u8]>) -> Result<()> {
    require(actual == expected, "publication source HEAD changed")
}
impl PreparedPublication {
    pub(crate) fn prepare(
        project: ProjectId,
        source: Option<Vec<u8>>,
        mut final_head: Head,
        operation: crate::ProjectCommandId,
        roots: Vec<ObjectRef>,
        mut objects: ObjectBatch,
        b: &mut Budget,
    ) -> Result<Self> {
        let generation = if let Some(bytes) = &source {
            let old: Head = decode(bytes, Role::PublicationPlan, b)?;
            old.validate()?;
            require(
                old.project == project && old.phase == Phase::Ready,
                "publication source identity/phase",
            )?;
            old.storage_generation
        } else {
            0
        };
        final_head.phase = Phase::Ready;
        final_head.pending_plan = None;
        final_head.storage_generation = generation
            .checked_add(2)
            .ok_or_else(|| budget("HEAD generation"))?;
        final_head.validate()?;
        require(final_head.project == project, "publication candidate owner")?;
        for root in &roots {
            root.check(project, root.role)?;
        }
        let final_bytes = encode(&final_head, CONTROL_BYTES, b)?;
        let plan = PublicationPlan {
            operation,
            source_digest: source.as_ref().map(|s| BlobId::for_bytes(s)),
            source,
            final_digest: BlobId::for_bytes(&final_bytes),
            final_head: final_bytes,
            roots,
        };
        let plan_ref = objects.put(project, Role::PublicationPlan, &plan, b)?;
        let mut intent = final_head.clone();
        intent.phase = Phase::Intent;
        intent.storage_generation = generation + 1;
        intent.pending_plan = Some(plan_ref.clone());
        intent.validate()?;
        let intent = encode(&intent, CONTROL_BYTES, b)?;
        b.work(intent.len() as u64)?;
        let intent_digest = BlobId::for_bytes(&intent);
        Ok(Self {
            project,
            plan,
            plan_ref,
            intent,
            intent_digest,
            final_head,
            objects,
        })
    }
    pub(crate) fn control_reservation(
        &self,
        state: &ObjectRef,
        b: &mut Budget,
    ) -> Result<ControlReservation> {
        ControlReservation::for_metadata(&self.final_head, &self.plan.final_head, state, b)
    }
    pub(crate) fn recovery_context(&self) -> crate::ProjectReferencePublicationRecovery {
        crate::ProjectReferencePublicationRecovery {
            project: self.project,
            publication: self.plan.operation,
            plan: self.plan_ref.digest,
            source_head: self.plan.source_digest,
            intent_head: self.intent_digest,
            final_head: self.plan.final_digest,
            storage_generation: self.final_head.storage_generation,
        }
    }
    /// The caller retains `self` on every error. A failed write/readback can be
    /// Unknown; it is never permission to replay the original command.
    pub(crate) async fn persist<S: AsyncStorage>(
        &self,
        storage: &S,
        fence: &PublicationFence,
        b: &mut Budget,
    ) -> Result<ConfirmedHead> {
        // Bounded HEAD IO/pass escrow, separate from immutable-object charges.
        // Exact actual heads are small closed records; no object pass borrows it.
        b.io(PERSIST_IO)?;
        b.work(PERSIST_WORK)?;
        b.stage(PERSIST_STAGE)?;
        fence.publication_check(self.project)?;
        codec::verify_bootstrap(storage, self.project, &OperationContext::default()).await?;
        same_source(
            codec::head_bytes(storage).await?.as_deref(),
            self.plan.source.as_deref(),
        )?;
        self.objects.persist(storage, b).await?;
        fence.publication_check(self.project)?;
        same_source(
            codec::head_bytes(storage).await?.as_deref(),
            self.plan.source.as_deref(),
        )?;
        let path = head_path()?;
        let context = OperationContext::default().with_budget(CONTROL_BYTES);
        // From here an IO error is conservatively Unknown until exact reconcile.
        storage
            .write_atomic_async(&path, &self.intent, &context)
            .await
            .map_err(unknown)?;
        fence.publication_check(self.project).map_err(unknown)?;
        require(
            codec::head_bytes(storage)
                .await
                .map_err(unknown)?
                .as_deref()
                == Some(self.intent.as_slice()),
            "intent HEAD readback changed",
        )
        .map_err(unknown)?;
        storage
            .write_atomic_async(&path, &self.plan.final_head, &context)
            .await
            .map_err(unknown)?;
        fence.publication_check(self.project).map_err(unknown)?;
        require(
            codec::head_bytes(storage)
                .await
                .map_err(unknown)?
                .as_deref()
                == Some(self.plan.final_head.as_slice()),
            "final HEAD readback changed",
        )
        .map_err(unknown)?;
        Ok(ConfirmedHead {
            head: self.final_head.clone(),
            bytes: Arc::from(self.plan.final_head.clone()),
        })
    }
    pub(crate) async fn reconcile<S: AsyncStorage>(
        &self,
        storage: &S,
        fence: &PublicationFence,
        b: &mut Budget,
    ) -> Result<Option<ConfirmedHead>> {
        b.io(RECONCILE_IO)?;
        b.work(RECONCILE_WORK)?;
        b.stage(RECONCILE_STAGE)?;
        fence.publication_check(self.project)?;
        codec::verify_bootstrap(storage, self.project, &OperationContext::default()).await?;
        let actual = codec::head_bytes(storage).await?;
        if actual.as_deref() == Some(self.plan.final_head.as_slice()) {
            // A read after a rename/sync error is not a durable ACK. Re-ACK the
            // SAME final bytes through the actual backend, then read them back.
            // No command, CID, generation or semantic transition is reissued.
            fence.publication_check(self.project)?;
            storage
                .write_atomic_async(
                    &head_path()?,
                    &self.plan.final_head,
                    &OperationContext::default().with_budget(CONTROL_BYTES),
                )
                .await
                .map_err(unknown)?;
            fence.publication_check(self.project).map_err(unknown)?;
            require(
                codec::head_bytes(storage)
                    .await
                    .map_err(unknown)?
                    .as_deref()
                    == Some(self.plan.final_head.as_slice()),
                "reconciled final backend ACK/readback",
            )
            .map_err(unknown)?;
            return Ok(Some(ConfirmedHead {
                head: self.final_head.clone(),
                bytes: Arc::from(self.plan.final_head.clone()),
            }));
        }
        if actual.as_deref() == self.plan.source.as_deref() {
            return Ok(None);
        }
        if actual.as_deref() != Some(self.intent.as_slice()) {
            return Err(unknown("foreign HEAD during reconciliation"));
        }
        // These exact roots were semantically validated before this process
        // constructed the owning plan. Restart recovery must revalidate them.
        fence.publication_check(self.project)?;
        storage
            .write_atomic_async(
                &head_path()?,
                &self.plan.final_head,
                &OperationContext::default().with_budget(CONTROL_BYTES),
            )
            .await
            .map_err(unknown)?;
        fence.publication_check(self.project).map_err(unknown)?;
        require(
            codec::head_bytes(storage)
                .await
                .map_err(unknown)?
                .as_deref()
                == Some(self.plan.final_head.as_slice()),
            "reconciled HEAD readback",
        )
        .map_err(unknown)?;
        Ok(Some(ConfirmedHead {
            head: self.final_head.clone(),
            bytes: Arc::from(self.plan.final_head.clone()),
        }))
    }
    pub(crate) fn fund_reconcile(&self, owner: &mut Budget, phase: &mut Budget) -> Result<()> {
        phase.fund_from(owner, 0, RECONCILE_IO, RECONCILE_WORK, RECONCILE_STAGE, 0)
    }
    pub(crate) fn fund_persist(&self, owner: &mut Budget, phase: &mut Budget) -> Result<()> {
        let bytes = self.objects.objects.values().try_fold(0u64, |sum, bytes| {
            sum.checked_add(bytes.len() as u64)
                .ok_or_else(|| budget("original publication object bytes"))
        })?;
        // ObjectBatch::persist charges one visit and three exact byte passes
        // per owning object, in addition to the fixed mutable-HEAD allowance.
        let passes = bytes
            .checked_mul(3)
            .ok_or_else(|| budget("original publication object passes"))?;
        phase.fund_from(
            owner,
            self.objects.objects.len() as u64,
            PERSIST_IO
                .checked_add(passes)
                .ok_or_else(|| budget("original publication IO"))?,
            PERSIST_WORK
                .checked_add(passes)
                .ok_or_else(|| budget("original publication work"))?,
            PERSIST_STAGE,
            0,
        )
    }
    pub(crate) fn recognizes_head(&self, actual: &[u8]) -> bool {
        self.plan.source.as_deref() == Some(actual)
            || self.intent.as_slice() == actual
            || self.plan.final_head.as_slice() == actual
    }
    pub(crate) fn source(&self) -> Option<&[u8]> {
        self.plan.source.as_deref()
    }
    pub(crate) fn final_bytes(&self) -> &[u8] {
        &self.plan.final_head
    }
}
fn unknown(error: impl std::fmt::Display) -> crate::ProjectCommandError {
    crate::ProjectCommandError::new(
        crate::ProjectErrorCode::RecoveryRequired,
        format!("publication outcome unknown; original plan retained: {error}"),
    )
}

/// A restart Intent is only a proposal. The loader validates its complete
/// candidate closure/domain history before `finish_restart` can install it.
pub(crate) struct RestartIntent {
    pub candidate: Head,
    plan: PublicationPlan,
    intent: Vec<u8>,
}
impl RestartIntent {
    pub(crate) async fn read<S: AsyncStorage>(
        storage: &S,
        head: &Head,
        bytes: Vec<u8>,
        b: &mut Budget,
    ) -> Result<Self> {
        head.validate()?;
        require(head.phase == Phase::Intent, "restart expects intent")?;
        let reference = head
            .pending_plan
            .as_ref()
            .ok_or_else(|| invalid("missing pending plan"))?;
        let plan: PublicationPlan =
            codec::read(storage, reference, head.project, Role::PublicationPlan, b).await?;
        require(
            BlobId::for_bytes(&plan.final_head) == plan.final_digest,
            "plan final original hash",
        )?;
        require(
            plan.source.as_ref().map(|s| BlobId::for_bytes(s)) == plan.source_digest,
            "plan source original hash",
        )?;
        let candidate: Head = decode(&plan.final_head, Role::PublicationPlan, b)?;
        candidate.validate()?;
        require(
            candidate.project == head.project
                && candidate.phase == Phase::Ready
                && candidate.pending_plan.is_none(),
            "plan candidate identity",
        )?;
        let source_generation = if let Some(source) = &plan.source {
            let source: Head = decode(source, Role::PublicationPlan, b)?;
            source.validate()?;
            require(
                source.project == head.project && source.phase == Phase::Ready,
                "plan source identity",
            )?;
            source.storage_generation
        } else {
            0
        };
        require(
            source_generation.checked_add(1) == Some(head.storage_generation)
                && source_generation.checked_add(2) == Some(candidate.storage_generation)
                && head.root_view == candidate.root_view,
            "plan topology/generations",
        )?;
        Ok(Self {
            candidate,
            plan,
            intent: bytes,
        })
    }
    /// Exact validated StateRoot digest is supplied by the semantic loader;
    /// caller cannot use this function to turn byte shape into author proof.
    pub(super) async fn finish_restart<S: AsyncStorage>(
        self,
        storage: &S,
        fence: &PublicationFence,
        validated_state: &ObjectRef,
    ) -> Result<ConfirmedHead> {
        require(
            self.plan
                .roots
                .iter()
                .any(|r| r == validated_state && r.role == Role::StateRoot),
            "restart validated root binding",
        )?;
        fence.publication_check(self.candidate.project)?;
        same_source(
            codec::head_bytes(storage).await?.as_deref(),
            Some(&self.intent),
        )?;
        storage
            .write_atomic_async(
                &head_path()?,
                &self.plan.final_head,
                &OperationContext::default().with_budget(CONTROL_BYTES),
            )
            .await
            .map_err(unknown)?;
        fence
            .publication_check(self.candidate.project)
            .map_err(unknown)?;
        require(
            codec::head_bytes(storage)
                .await
                .map_err(unknown)?
                .as_deref()
                == Some(self.plan.final_head.as_slice()),
            "restart final HEAD readback",
        )
        .map_err(unknown)?;
        Ok(ConfirmedHead {
            head: self.candidate,
            bytes: Arc::from(self.plan.final_head),
        })
    }
}
