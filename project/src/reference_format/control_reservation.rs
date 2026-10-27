//! Counting-only publication control floor for this closed canonical metadata
//! schema. Counting shapes are never hashed, published, or used as identities.
use super::*;
#[derive(Clone)]
pub(crate) struct ControlReservation {
    pub head: u64,
    pub checkpoint: u64,
    pub plan: u64,
}
impl ControlReservation {
    pub(crate) fn for_head(
        head: &ConfirmedHead,
        state: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Self> {
        Self::for_metadata(&head.head, &head.bytes, state, b)
    }
    pub(super) fn for_metadata(
        head: &Head,
        actual_bytes: &[u8],
        state: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Self> {
        head.validate()?;
        QuotaSet::validate_maintenance_slice()?;
        let project = head.project;
        let mut shape = head.clone();
        let digest = head.root_view.checkpoint.digest;
        let max_ref = |role: Role| ObjectRef {
            role,
            version: VERSION,
            project,
            digest,
            length: role.cap(),
        };
        shape.storage_generation = u64::MAX;
        shape.root_view.last_sequence = u64::MAX;
        shape.root_view.covered_sequence = u64::MAX - 1;
        shape.root_view.covered_frame_id = Some(digest);
        shape.root_view.wal_tip = Some(max_ref(Role::WalFrame));
        shape.root_view.checkpoint = max_ref(Role::Checkpoint);
        shape.root_view.published_commit = max_ref(Role::PublishedCommit);
        shape.phase = Phase::Intent;
        shape.pending_plan = Some(max_ref(Role::PublicationPlan));
        let head_bound = encode(&shape, CONTROL_BYTES, b)?.len() as u64;
        require(
            actual_bytes.len() as u64 <= head_bound,
            "canonical HEAD exceeds closed publication shape",
        )?;
        let reference = max_ref(Role::StateRoot);
        let checkpoint = Checkpoint {
            save_proof: Some(max_ref(Role::WalFrame)),
            source_state_digest: state.digest,
            reanchored: Vec::new(),
            state: reference,
            epoch: shape.root_view.wal_epoch,
            covered_sequence: u64::MAX,
            covered_frame_id: Some(state.digest),
        };
        let checkpoint_bound = encode(
            &Envelope {
                role: Role::Checkpoint,
                version: VERSION,
                project,
                payload: checkpoint,
            },
            CONTROL_BYTES,
            b,
        )?
        .len() as u64;
        // u8 arrays have at most four JSON bytes per input byte. Use the
        // maximal actual encoded digit width, not a CONTROL_BYTES raw array.
        let operation = cell_id::NamespacedIdGenerator::new(project.into_raw())
            .derive::<crate::ProjectCommandId>("count-only-publication-control");
        let plan = PublicationPlan {
            operation,
            source: Some(vec![255; head_bound as usize]),
            source_digest: Some(state.digest),
            final_head: vec![255; head_bound as usize],
            final_digest: state.digest,
            roots: vec![max_ref(Role::StateRoot)],
        };
        let plan_bound = encode(
            &Envelope {
                role: Role::PublicationPlan,
                version: VERSION,
                project,
                payload: plan,
            },
            CONTROL_BYTES,
            b,
        )?
        .len() as u64;
        let bounds = Self {
            head: head_bound,
            checkpoint: checkpoint_bound,
            plan: plan_bound,
        };
        // Closed composition proof: an ordinary prefix has <=513 typed refs;
        // coverage skips quota rebuilding and may hold <=256 such events.
        let mut ordinary = Budget::cold();
        let _locked = bounds.allocate(&mut ordinary, 64 << 20, 513)?;
        ordinary.require_projection_room(513 * 1024, (770u64) << 20, (770u64) << 20)?;
        let mut coverage = Budget::cold();
        let _locked = bounds.allocate(&mut coverage, 64 << 20, 256 * 513)?;
        coverage.require_projection_room(0, (257u64) << 20, (257u64) << 20)?;
        Ok(bounds)
    }
    pub(crate) fn validate_generation(&self, head: &Head, pending: u64) -> Result<()> {
        // At most one publication per queued event, plus a structural coverage
        // job. Reserve two HEAD generations per job before author acceptance.
        let jobs = pending
            .checked_add(2)
            .ok_or_else(|| budget("publication generation reservation"))?;
        head.storage_generation
            .checked_add(
                jobs.checked_mul(2)
                    .ok_or_else(|| budget("publication generation reservation"))?,
            )
            .ok_or_else(|| budget("publication generation exhausted"))?;
        Ok(())
    }
    /// Lock the initial bounded publication phase before metadata work starts.
    /// This guarantees one publication, not unbounded IO fault recovery. An
    /// explicit resume funds missing phase allowance from the SAME remaining
    /// job budget; consumed charges are never reset. Unused escrow is retained.
    pub(crate) fn allocate(&self, b: &mut Budget, logical: u64, refs: u64) -> Result<Budget> {
        let amount = self.allowance(logical, refs)?;
        b.take_allowance(
            amount.visits,
            amount.logical_io,
            amount.work,
            amount.stage,
            amount.resident,
        )
    }
    /// 纯计数的原 publication floor；组合锁定前可检查全部轴，不扣除预算。
    pub(crate) fn allowance(&self, logical: u64, refs: u64) -> Result<codec::BudgetAllowance> {
        let controls = self
            .checkpoint
            .checked_add(self.plan)
            .and_then(|n| n.checked_add(self.head.checked_mul(4)?))
            .ok_or_else(|| budget("publication control floor"))?;
        // Existing publisher: reconcile4/4/2 CONTROL + persist8/8/4 CONTROL.
        // Add old-checkpoint decode/read and closed-shape codec/hash bounds.
        let payload = logical
            .checked_mul(3)
            .ok_or_else(|| budget("publication payload pass reserve"))?;
        let io = (16 * CONTROL_BYTES)
            .checked_add(payload)
            .and_then(|n| n.checked_add(controls.checked_mul(3)?))
            .ok_or_else(|| budget("publication IO reserve"))?;
        let work = (24 * CONTROL_BYTES)
            .checked_add(payload)
            .and_then(|n| n.checked_add(controls.checked_mul(32)?))
            // 新CP/Plan put的交叉metadata和可能的旧payload重hash单列；
            // HEAD不走ObjectBatch.put，不把新增固定成本藏入原codec倍数。
            .and_then(|n| n.checked_add(self.checkpoint))
            .and_then(|n| n.checked_add(self.plan))
            .and_then(|n| n.checked_add(ObjectBatch::insertion_work_upper().checked_mul(2)?))
            .ok_or_else(|| budget("publication work reserve"))?;
        let stage = (12 * CONTROL_BYTES)
            .checked_add(payload)
            .and_then(|n| n.checked_add(controls.checked_mul(8)?))
            .ok_or_else(|| budget("publication staging reserve"))?;
        Ok(codec::BudgetAllowance {
            visits: refs
                .checked_add(16)
                .ok_or_else(|| budget("publication visit reserve"))?,
            logical_io: io,
            work,
            stage,
            resident: 4 * CONTROL_BYTES,
        })
    }
}
