//! Resumable projection of a frozen accepted prefix. No author command runs
//! here. A continuation retains this job's exact budget, objects and position.
use super::*;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProjectionStep {
    More,
    Ready,
}
pub(crate) struct WalProjectionJob {
    current: QuotaSet,
    rows: Vec<WalReservation>,
    collected: usize,
    row: usize,
    at: usize,
    project: db::ProjectId,
    coverage: bool,
    ready: bool,
    pub objects: ObjectBatch,
    pub budget: Budget,
    pub publication_budget: Budget,
}
impl WalProjectionJob {
    pub(crate) fn new(
        project: db::ProjectId,
        base: QuotaSet,
        pending: &PendingReservations,
        coverage: bool,
        control: &ControlReservation,
        mut budget: Budget,
    ) -> Result<Self> {
        let rows = pending.ordered(&mut budget)?;
        let refs = rows.iter().try_fold(0usize, |n, row| {
            n.checked_add(row.refs.len())
                .ok_or_else(|| super::budget("projection ref count"))
        })?;
        let publication_budget = control.allocate(&mut budget, pending.logical, refs as u64)?;
        require(
            coverage || refs <= 513,
            "ordinary projection frozen-prefix ref bound",
        )?;
        Ok(Self {
            current: if coverage { QuotaSet::default() } else { base },
            rows,
            collected: 0,
            row: 0,
            at: 0,
            project,
            coverage,
            ready: false,
            objects: ObjectBatch::default(),
            budget,
            publication_budget,
        })
    }
    pub(crate) fn step(&mut self) -> Result<ProjectionStep> {
        if self.ready {
            return Ok(ProjectionStep::Ready);
        }
        if self.collected < self.rows.len() {
            let batch = &self.rows[self.collected].objects;
            // One source event has <=513 refs. Copy only metadata/Arc ownership,
            // never the encoded payload buffers, in this bounded turn.
            let meta = (batch.objects.len() as u64)
                .checked_mul(256)
                .and_then(|n| n.checked_add((batch.refs.len() as u64) * 256))
                .and_then(|n| n.checked_add((batch.ledger_facts.len() as u64) * 128))
                .ok_or_else(|| super::budget("projection metadata copy"))?;
            self.budget.work(meta)?;
            self.budget.stage(meta)?;
            self.objects.merge(batch.as_ref().clone());
            self.collected += 1;
            return Ok(ProjectionStep::More);
        }
        if self.coverage {
            self.ready = true;
            return Ok(ProjectionStep::Ready);
        }
        // Per turn: <=32 refs, <=2048 nodes and2MiB metadata work/staging.
        // One ref's worst bounded radix update is <=1024 nodes/1MiB on this
        // closed33-byte route, so leave that escrow before starting it.
        let (mut refs, mut visits, mut work, mut stage) = (0usize, 0u64, 0u64, 0u64);
        while self.row < self.rows.len() {
            if self.at == self.rows[self.row].refs.len() {
                self.row += 1;
                self.at = 0;
                continue;
            }
            if refs == 32 || visits > 1024 || work > 1024 * 1024 || stage > 1024 * 1024 {
                return Ok(ProjectionStep::More);
            }
            let reference = self.rows[self.row].refs[self.at].clone();
            let current = &self.current;
            let project = self.project;
            let (next, used) = self
                .budget
                .maintenance_slice(|slice| admit_wal_refs(current, project, [reference], slice))?;
            self.current = next;
            self.at += 1;
            refs += 1;
            visits += used.0;
            work += used.1;
            stage += used.2;
        }
        self.ready = true;
        Ok(ProjectionStep::Ready)
    }
    pub(crate) fn exact(&self) -> QuotaSet {
        self.current.clone()
    }
}
