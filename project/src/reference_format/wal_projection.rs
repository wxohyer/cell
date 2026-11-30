//! Resumable projection of a frozen accepted prefix. No author command runs
//! here. A continuation retains this job's exact budget, objects and position.
use super::*;
use std::sync::{Arc, Mutex, Weak};
mod budget;
mod event;
use super::budget as budget_error;
use budget::PrefixAmounts;
use event::EventProjectionKernel;

/// 三个余额始终属于同一个原作业。扩展/接管只move或从parent补缺额。
pub(crate) struct ProjectionBudgets {
    pub(crate) parent: Budget,
    pub(crate) projection: Budget,
    pub(crate) publication: Budget,
}
impl ProjectionBudgets {
    pub(crate) fn new_save(control: &ControlReservation) -> Result<Self> {
        let mut parent = Budget::cold();
        let (projection, publication) =
            parent.take_pair(BudgetAllowance::default(), control.allowance(0, 0)?)?;
        Ok(Self {
            parent,
            projection,
            publication,
        })
    }
    fn fresh(control: &ControlReservation, amounts: &PrefixAmounts) -> Result<Self> {
        let mut parent = Budget::cold();
        let (projection, publication) = parent.take_pair(
            amounts.encoding,
            control.allowance(amounts.logical, amounts.refs)?,
        )?;
        Ok(Self {
            parent,
            projection,
            publication,
        })
    }
    fn fund(&mut self, control: &ControlReservation, amounts: &PrefixAmounts) -> Result<()> {
        self.parent.fund_pair(
            &mut self.projection,
            amounts.encoding,
            &mut self.publication,
            control.allowance(amounts.logical, amounts.refs)?,
        )
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProjectionClaim {
    Available,
    Recovery,
    Save,
    Extended,
    Retired,
}
struct PrefixState {
    row: usize,
    kernel: Option<EventProjectionKernel>,
    point: ProjectionSource,
    through: u64,
    ready: bool,
    steps: u64,
    claim: ProjectionClaim,
    budgets: Option<ProjectionBudgets>,
}
pub(crate) struct PrefixProjectionCarrier {
    target: LiveSource,
    rows: Arc<[WalReservation]>,
    #[allow(dead_code)] // 保留投影基线来源所有权在载体内存活
    base: ProjectionSource,
    state: Mutex<PrefixState>,
}
impl PrefixProjectionCarrier {
    fn create(
        target: LiveSource,
        rows: Arc<[WalReservation]>,
        base: ProjectionSource,
        budgets: &mut Option<ProjectionBudgets>,
        claim: ProjectionClaim,
    ) -> Result<Arc<Self>> {
        let mut row = 0;
        let mut through = rows.first().map_or(target.ordinal(), |r| r.sequence - 1);
        let mut point = base.clone();
        let mut previous: Option<ProjectionSource> = None;
        let mut base_seen = rows.is_empty();
        for record in rows.iter() {
            let Some(value) = record.projected() else {
                break;
            };
            if let Some(before) = &value.before {
                if let Some(previous) = &previous {
                    require(before == previous, "cached prefix adjacency")?;
                }
                if before == &base {
                    base_seen = true;
                }
            }
            point = ProjectionSource {
                state: value.state.clone(),
                previous_frame: Some(value.frame.digest),
            };
            if point == base {
                base_seen = true;
            }
            previous = Some(point.clone());
            through = record.sequence;
            row += 1;
        }
        require(row == 0 || base_seen, "cached prefix base mapping")?;
        let ready = row == rows.len();
        let budgets = budgets
            .take()
            .ok_or_else(|| invalid("carrier original budget slot absent"))?;
        Ok(Arc::new(Self {
            target,
            rows,
            base,
            state: Mutex::new(PrefixState {
                row,
                kernel: None,
                point,
                through,
                ready,
                steps: 0,
                claim,
                budgets: Some(budgets),
            }),
        }))
    }
    fn matches(&self, request: &PrefixRequest) -> bool {
        self.target == request.target
            && request
                .rows
                .iter()
                .all(|row| self.rows.iter().any(|old| old.same_record(row)))
    }
    fn has_pending(&self, row: &WalReservation) -> bool {
        self.rows.iter().any(|old| old.same_record(row))
    }
    fn ready_available(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|s| s.ready && s.claim == ProjectionClaim::Available && s.budgets.is_some())
    }
    fn step_through(&self, goal: u64) -> Result<ProjectionStep> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| invalid("prefix projection carrier poisoned"))?;
        if state.ready || state.through >= goal {
            return Ok(ProjectionStep::Ready);
        }
        let PrefixState {
            row,
            kernel,
            point,
            through,
            ready,
            steps,
            budgets,
            ..
        } = &mut *state;
        let Some(record) = self.rows.get(*row) else {
            *ready = true;
            return Ok(ProjectionStep::Ready);
        };
        let budget = &mut budgets
            .as_mut()
            .ok_or_else(|| invalid("planning carrier lost original budget"))?
            .projection;
        if let Some(projected) = record.projected() {
            if let Some(before) = &projected.before {
                require(before == point, "projected prefix source continuity")?;
            }
            budget.work(std::mem::size_of::<ProjectionSource>() as u64)?;
            *point = ProjectionSource {
                state: projected.state.clone(),
                previous_frame: Some(projected.frame.digest),
            };
            *through = record.sequence;
            *row += 1;
            *kernel = None;
        } else {
            if kernel.is_none() {
                let facts = record
                    .facts()
                    .ok_or_else(|| invalid("pending event has no facts"))?
                    .clone();
                *kernel = Some(EventProjectionKernel::new(facts, point.clone(), budget)?);
            } else if kernel.as_mut().expect("kernel set").step(budget)? == ProjectionStep::Ready {
                let projected = kernel.as_ref().expect("kernel set").result()?;
                require(
                    projected.logical <= record.logical
                        && projected
                            .resident
                            .checked_add(projected.metadata)
                            .zip(record.resident.checked_add(record.metadata))
                            .is_some_and(|(actual, reserved)| actual <= reserved),
                    "exact projection exceeds original accepted reservation",
                )?;
                let facts = record.facts().expect("deferred event facts");
                if let Err(existing) = facts.projected.set(projected.clone()) {
                    let actual = facts.projected.get().expect("set conflict has actual");
                    require(
                        actual.state == existing.state
                            && actual.frame == existing.frame
                            && actual.before == existing.before,
                        "concurrent projection exact binding",
                    )?;
                }
                *point = ProjectionSource {
                    state: projected.state.clone(),
                    previous_frame: Some(projected.frame.digest),
                };
                *through = record.sequence;
                *row += 1;
                *kernel = None;
            }
        }
        *steps = steps
            .checked_add(1)
            .ok_or_else(|| budget_error("projection step counter exhausted"))?;
        if *row == self.rows.len() {
            *ready = true;
        }
        Ok(ProjectionStep::More)
    }
    fn take(&self, source: &LiveSource, claim: ProjectionClaim) -> Result<ProjectionBudgets> {
        require(
            &self.target == source,
            "projection promotion exact live target",
        )?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| invalid("prefix promotion poisoned"))?;
        require(
            state.ready && state.claim == ProjectionClaim::Available,
            "projection carrier already claimed or not ready",
        )?;
        let budgets = state
            .budgets
            .take()
            .ok_or_else(|| invalid("projection carrier budget already moved"))?;
        state.claim = claim;
        Ok(budgets)
    }
}

struct PrefixRequest {
    target: LiveSource,
    rows: Arc<[WalReservation]>,
    base: ProjectionSource,
    control: ControlReservation,
    lane: Weak<Mutex<PublicationLane>>,
}
#[derive(Clone)]
pub(crate) struct FrozenPrefixProjection {
    task: Arc<ProjectionTask>,
}
enum ProjectionTask {
    Prefix {
        request: Arc<PrefixRequest>,
        current: Mutex<Arc<PrefixProjectionCarrier>>,
    },
    Candidate(Mutex<CandidateProjection>),
}
struct CandidateProjection {
    facts: Arc<AcceptedEventFacts>,
    kernel: EventProjectionKernel,
    budget: Budget,
    ready: bool,
    steps: u64,
}
pub(crate) struct ReferenceProjectionCompletion {
    task: FrozenPrefixProjection,
}
impl FrozenPrefixProjection {
    fn prefix(request: Arc<PrefixRequest>, carrier: Arc<PrefixProjectionCarrier>) -> Self {
        Self {
            task: Arc::new(ProjectionTask::Prefix {
                request,
                current: Mutex::new(carrier),
            }),
        }
    }
    pub(crate) fn with_budget(
        target: LiveSource,
        pending: PendingReservations,
        base: ProjectionSource,
        control: ControlReservation,
        budgets: &mut Option<ProjectionBudgets>,
    ) -> Result<Self> {
        let owner = budgets
            .as_mut()
            .ok_or_else(|| invalid("Save original projection budget absent"))?;
        let metadata = carrier_metadata_upper()?;
        owner.parent.work(metadata)?;
        owner.parent.stage(metadata)?;
        let rows: Arc<[WalReservation]> = pending.ordered(&mut owner.parent)?.into();
        owner.parent.work(prefix_measurement_work(&rows)?)?;
        let amounts = PrefixAmounts::measure(&rows)?;
        owner.fund(&control, &amounts)?;
        let request = Arc::new(PrefixRequest {
            target: target.clone(),
            rows: rows.clone(),
            base: base.clone(),
            control,
            lane: Weak::new(),
        });
        let carrier =
            PrefixProjectionCarrier::create(target, rows, base, budgets, ProjectionClaim::Save)?;
        Ok(Self::prefix(request, carrier))
    }
    pub(crate) fn step(&self) -> Result<ProjectionStep> {
        match self.task.as_ref() {
            ProjectionTask::Candidate(slot) => {
                let mut data = slot
                    .lock()
                    .map_err(|_| invalid("candidate projection poisoned"))?;
                if data.ready {
                    return Ok(ProjectionStep::Ready);
                }
                let CandidateProjection {
                    facts,
                    kernel,
                    budget,
                    ready,
                    steps,
                } = &mut *data;
                let step = kernel.step(budget)?;
                *steps = steps
                    .checked_add(1)
                    .ok_or_else(|| invalid("candidate steps exhausted"))?;
                if step == ProjectionStep::Ready {
                    let output = kernel.result()?;
                    if let Err(existing) = facts.projected.set(output.clone()) {
                        let actual = facts.projected.get().expect("candidate set conflict");
                        require(
                            actual.state == existing.state
                                && actual.frame == existing.frame
                                && actual.before == existing.before,
                            "original candidate projection differs",
                        )?;
                    }
                    *ready = true;
                }
                Ok(step)
            }
            ProjectionTask::Prefix { request, current } => {
                let carrier = current
                    .lock()
                    .map_err(|_| invalid("projection task cursor poisoned"))?
                    .clone();
                let step = carrier.step_through(request.target.ordinal())?;
                if step == ProjectionStep::Ready
                    && carrier.target.ordinal() < request.target.ordinal()
                {
                    let lane = request
                        .lane
                        .upgrade()
                        .ok_or_else(|| invalid("projection original Session retired"))?;
                    let next = lane
                        .lock()
                        .map_err(|_| invalid("projection lane poisoned"))?
                        .ensure_projection(request)?;
                    require(
                        !Arc::ptr_eq(&carrier, &next),
                        "fixed projection target made no progress",
                    )?;
                    *current
                        .lock()
                        .map_err(|_| invalid("projection task cursor poisoned"))? = next;
                    return Ok(ProjectionStep::More);
                }
                Ok(step)
            }
        }
    }
    pub(crate) async fn drive(self) -> Result<ReferenceProjectionCompletion> {
        loop {
            if self.step()? == ProjectionStep::Ready {
                return Ok(ReferenceProjectionCompletion { task: self });
            }
            let project = self.source().project();
            #[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
            crate::open::reference_save_projection_port_tests::projection_turn_gate(project).await;
            #[cfg(all(test, feature = "memory-first-authoring", target_arch = "wasm32"))]
            crate::web_session::reference_save_projection_port_tests::projection_turn_gate(project)
                .await;
            let _ = project;
            // More之前原材料和预算已归还carrier；Native也有可取消的真实Pending边界。
            let mut yielded = false;
            std::future::poll_fn(|cx| {
                if yielded {
                    std::task::Poll::Ready(())
                } else {
                    yielded = true;
                    cx.waker().wake_by_ref();
                    std::task::Poll::Pending
                }
            })
            .await;
            crate::task_host::yield_maintenance_turn().await?;
        }
    }
    fn source(&self) -> LiveSource {
        match self.task.as_ref() {
            ProjectionTask::Prefix { request, .. } => request.target.clone(),
            ProjectionTask::Candidate(slot) => slot
                .lock()
                .expect("candidate source")
                .facts
                .live_after
                .clone(),
        }
    }
}
impl ReferenceProjectionCompletion {
    pub(crate) fn source(&self) -> LiveSource {
        self.task.source()
    }
    pub(crate) fn projection_source(&self) -> Result<ProjectionSource> {
        match self.task.task.as_ref() {
            ProjectionTask::Candidate(slot) => {
                let data = slot
                    .lock()
                    .map_err(|_| invalid("candidate completion poisoned"))?;
                let value = data
                    .facts
                    .projected
                    .get()
                    .ok_or_else(|| invalid("candidate not ready"))?;
                Ok(ProjectionSource {
                    state: value.state.clone(),
                    previous_frame: Some(value.frame.digest),
                })
            }
            ProjectionTask::Prefix { request, .. } => match request.rows.last() {
                Some(row) => {
                    let value = row
                        .projected()
                        .ok_or_else(|| invalid("requested prefix not ready"))?;
                    Ok(ProjectionSource {
                        state: value.state.clone(),
                        previous_frame: Some(value.frame.digest),
                    })
                }
                None => Ok(request.base.clone()),
            },
        }
    }
    pub(crate) fn take_save_budget(&self) -> Result<ProjectionBudgets> {
        let ProjectionTask::Prefix { request, current } = self.task.task.as_ref() else {
            return Err(invalid("candidate is not Save budget"));
        };
        let carrier = current
            .lock()
            .map_err(|_| invalid("Save projection cursor poisoned"))?
            .clone();
        require(
            carrier.target == request.target,
            "Save projection exact budget target",
        )?;
        let mut state = carrier
            .state
            .lock()
            .map_err(|_| invalid("Save projection budget poisoned"))?;
        require(
            state.ready && state.claim == ProjectionClaim::Save,
            "Save projection budget ownership",
        )?;
        state
            .budgets
            .take()
            .ok_or_else(|| invalid("Save projection budget already consumed"))
    }
}

/// 新carrier直接metadata的保守界；不遍历或重复计四个author root正文。
pub(crate) fn carrier_metadata_upper() -> Result<u64> {
    [
        std::mem::size_of::<PrefixProjectionCarrier>() as u64,
        std::mem::size_of::<PrefixRequest>() as u64,
        std::mem::size_of::<ProjectionTask>() as u64,
        std::mem::size_of::<ReferenceProjectionCompletion>() as u64,
        std::mem::size_of::<ProjectionBudgets>() as u64,
        8 * (8 * std::mem::size_of::<usize>() as u64),
        2 * 256 * std::mem::size_of::<WalReservation>() as u64,
        // registry最多256个accepted target加1个base；retain/remove不缩capacity。
        // 即使仅余1个pending，也保留完整增长后slot上界，而不是按当前len计。
        2 * (257 + 4) * std::mem::size_of::<Arc<PrefixProjectionCarrier>>() as u64,
        4 * std::mem::size_of::<usize>() as u64,
        EventProjectionKernel::metadata_upper()?,
    ]
    .into_iter()
    .try_fold(0u64, |n, v| {
        n.checked_add(v)
            .ok_or_else(|| budget_error("prefix carrier metadata overflow"))
    })
}
fn prefix_measurement_work(rows: &[WalReservation]) -> Result<u64> {
    rows.iter().try_fold(0u64, |sum, row| {
        let objects = row.objects();
        [
            (
                objects.objects.len() as u64,
                std::mem::size_of::<(db::BlobId, Arc<[u8]>)>() as u64,
            ),
            (
                objects.refs.len() as u64,
                std::mem::size_of::<ObjectRef>() as u64,
            ),
            (
                objects.ledger_facts.len() as u64,
                std::mem::size_of::<(history_ledger::Key, history_ledger::Fact)>() as u64,
            ),
            (
                objects.index_nodes.len() as u64,
                std::mem::size_of::<ObjectRef>() as u64,
            ),
            (
                objects.history_nodes.len() as u64,
                std::mem::size_of::<ObjectRef>() as u64,
            ),
        ]
        .into_iter()
        .try_fold(sum, |n, (count, bytes)| {
            count
                .checked_mul(bytes)
                .and_then(|v| n.checked_add(v))
                .ok_or_else(|| budget_error("prefix measurement metadata overflow"))
        })
    })
}
impl PublicationLane {
    fn projection_registry_room(&mut self) -> Result<()> {
        for at in (0..self.projections.len()).rev() {
            let claim = self.projections[at]
                .state
                .lock()
                .map_err(|_| invalid("projection registry poisoned"))?
                .claim;
            if matches!(claim, ProjectionClaim::Extended | ProjectionClaim::Retired) {
                self.projections.remove(at);
            }
        }
        if self.projections.len() >= 257 {
            return Err(budget_error("Session projection carrier bound"));
        }
        Ok(())
    }
    fn ensure_projection(
        &mut self,
        request: &Arc<PrefixRequest>,
    ) -> Result<Arc<PrefixProjectionCarrier>> {
        if self
            .recovery_target_ordinal()
            .is_some_and(|target| target != request.target.ordinal())
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::OperationFailed,
                "actual recovery publisher owns a different fixed prefix; projection is Busy",
            ));
        }
        if let Some(existing) = self.projections.iter().find(|c| {
            c.matches(request)
                && c.state.lock().is_ok_and(|s| {
                    !matches!(
                        s.claim,
                        ProjectionClaim::Extended | ProjectionClaim::Retired
                    )
                })
        }) {
            return Ok(existing.clone());
        }
        if let Some(missing) = request.rows.iter().find(|row| row.projected().is_none()) {
            if let Some(existing) = self.projections.iter().find(|c| {
                c.has_pending(missing)
                    && c.state
                        .lock()
                        .is_ok_and(|s| !s.ready && s.budgets.is_some())
            }) {
                return Ok(existing.clone());
            }
        }
        self.projection_registry_room()?;
        let amounts = PrefixAmounts::measure(&request.rows)?;
        let previous = self
            .projections
            .iter()
            .filter(|c| {
                c.target.project() == request.target.project()
                    && c.target.epoch() == request.target.epoch()
                    && c.target.ordinal() <= request.target.ordinal()
                    && c.ready_available()
            })
            .max_by_key(|c| c.target.ordinal())
            .cloned();
        let carrier = if let Some(previous) = previous {
            let mut old = previous
                .state
                .lock()
                .map_err(|_| invalid("projection extension poisoned"))?;
            let owner = old
                .budgets
                .as_mut()
                .ok_or_else(|| invalid("Ready projection budget absent"))?;
            owner.fund(&request.control, &amounts)?;
            let carrier = PrefixProjectionCarrier::create(
                request.target.clone(),
                request.rows.clone(),
                request.base.clone(),
                &mut old.budgets,
                ProjectionClaim::Available,
            )?;
            old.claim = ProjectionClaim::Extended;
            carrier
        } else {
            let mut budgets = Some(ProjectionBudgets::fresh(&request.control, &amounts)?);
            PrefixProjectionCarrier::create(
                request.target.clone(),
                request.rows.clone(),
                request.base.clone(),
                &mut budgets,
                ProjectionClaim::Available,
            )?
        };
        self.projections.push(carrier.clone());
        Ok(carrier)
    }
    fn promote_recovery_projection(
        &mut self,
        request: &Arc<PrefixRequest>,
    ) -> Result<ProjectionBudgets> {
        require(
            self.has_recovery_flight(),
            "recovery promotion needs actual publisher",
        )?;
        require(
            request.rows.iter().all(|row| row.projected().is_some()),
            "recovery prefix must be mapped",
        )?;
        let carrier = if let Some(existing) = self
            .projections
            .iter()
            .find(|c| c.matches(request) && c.ready_available())
            .cloned()
        {
            existing
        } else {
            // 不同target的CPU carrier不能被偷走。这里是原FrozenFlush首次领取
            // 自己N的publication job；编码已映射，绝不重新执行别人的More/Unknown。
            self.projection_registry_room()?;
            let amounts = PrefixAmounts::measure(&request.rows)?;
            let mut budgets = Some(ProjectionBudgets::fresh(&request.control, &amounts)?);
            let carrier = PrefixProjectionCarrier::create(
                request.target.clone(),
                request.rows.clone(),
                request.base.clone(),
                &mut budgets,
                ProjectionClaim::Available,
            )?;
            self.projections.push(carrier.clone());
            carrier
        };
        let budgets = carrier.take(&request.target, ProjectionClaim::Recovery)?;
        for other in &self.projections {
            if Arc::ptr_eq(other, &carrier) || other.target.ordinal() > request.target.ordinal() {
                continue;
            }
            let mut state = other
                .state
                .lock()
                .map_err(|_| invalid("obsolete readonly carrier poisoned"))?;
            if state.ready && state.claim == ProjectionClaim::Available {
                state.claim = ProjectionClaim::Retired;
                state.budgets.take();
            }
        }
        Ok(budgets)
    }
    pub(crate) fn take_projection_budget_for_save(
        &mut self,
        source: &LiveSource,
    ) -> Result<Option<ProjectionBudgets>> {
        require(
            !self.has_recovery_flight(),
            "actual recovery publisher owns lane",
        )?;
        let Some(carrier) = self
            .projections
            .iter()
            .find(|c| &c.target == source && c.ready_available())
            .cloned()
        else {
            return Ok(None);
        };
        let budgets = carrier.take(source, ProjectionClaim::Save)?;
        Ok(Some(budgets))
    }
    pub(crate) fn return_save_projection(
        &mut self,
        source: &LiveSource,
        base: &ProjectionSource,
        task: &mut Option<FrozenPrefixProjection>,
        budgets: &mut Option<ProjectionBudgets>,
    ) -> Result<()> {
        if let Some(active) = task.as_ref() {
            let ProjectionTask::Prefix { request, current } = active.task.as_ref() else {
                return Err(invalid("candidate cannot be returned as Save carrier"));
            };
            let carrier = current
                .lock()
                .map_err(|_| invalid("Save return cursor poisoned"))?
                .clone();
            require(
                carrier.target == request.target,
                "Save return exact task target",
            )?;
            require(
                carrier.target.ordinal() >= source.ordinal()
                    && carrier.target.at_ordinal(source.ordinal()) == *source,
                "Save return original lane and epoch",
            )?;
            let already_registered = self.projections.iter().any(|c| Arc::ptr_eq(c, &carrier));
            if !already_registered {
                self.projection_registry_room()?;
            }
            let mut state = carrier
                .state
                .lock()
                .map_err(|_| invalid("Save return carrier poisoned"))?;
            require(
                state.claim == ProjectionClaim::Save,
                "Save return owns carrier",
            )?;
            require(
                state.budgets.is_none() || budgets.is_none(),
                "Save return duplicate budget owners",
            )?;
            if state.budgets.is_none() {
                state.budgets = budgets.take();
            }
            require(
                state.budgets.is_some(),
                "Save return missing original budget",
            )?;
            state.claim = ProjectionClaim::Available;
            drop(state);
            if !already_registered {
                self.projections.push(carrier);
            }
            task.take();
            return Ok(());
        }
        let original = self
            .projections
            .iter()
            .find(|c| {
                &c.target == source
                    && c.state
                        .lock()
                        .is_ok_and(|s| s.claim == ProjectionClaim::Save)
            })
            .cloned();
        if let Some(original) = original {
            let mut state = original
                .state
                .lock()
                .map_err(|_| invalid("Save original return poisoned"))?;
            require(
                state.budgets.is_none() && budgets.is_some(),
                "Save original budget return",
            )?;
            state.budgets = budgets.take();
            state.claim = ProjectionClaim::Available;
        } else {
            require(budgets.is_some(), "Save initial budget return absent")?;
            self.projection_registry_room()?;
            let carrier = PrefixProjectionCarrier::create(
                source.clone(),
                Arc::from([]),
                base.clone(),
                budgets,
                ProjectionClaim::Available,
            )?;
            self.projections.push(carrier);
        }
        Ok(())
    }
    pub(crate) fn retire_projection_carriers(&mut self, through: u64) {
        self.projections.retain(|carrier| {
            if carrier.target.ordinal() > through {
                return true;
            }
            if let Ok(mut state) = carrier.state.lock() {
                state.claim = ProjectionClaim::Retired;
                state.budgets.take();
            }
            false
        });
    }
}
impl Runtime {
    fn capture_projection_request(
        &self,
        pending: &PendingReservations,
        target: LiveSource,
    ) -> Result<Arc<PrefixRequest>> {
        let mut b = Budget::hot();
        let overhead = carrier_metadata_upper()?;
        b.work(overhead)?;
        b.stage(overhead)?;
        b.resident(overhead)?;
        let rows: Arc<[WalReservation]> = pending.ordered(&mut b)?.into();
        b.work(prefix_measurement_work(&rows)?)?;
        require(
            rows.last().is_none_or(|r| r.sequence == target.ordinal()),
            "fixed projection target ordinal",
        )?;
        Ok(Arc::new(PrefixRequest {
            target,
            rows,
            base: self.base_projection_source(),
            control: self.control_reservation.clone(),
            lane: Arc::downgrade(&self.lane),
        }))
    }
    pub(crate) fn freeze_prefix_projection(&self) -> Result<FrozenPrefixProjection> {
        let request =
            self.capture_projection_request(&self.pending_reservations, self.live_source())?;
        let carrier = self
            .lane
            .lock()
            .map_err(|_| invalid("projection lane poisoned"))?
            .ensure_projection(&request)?;
        Ok(FrozenPrefixProjection::prefix(request, carrier))
    }
    pub(crate) fn freeze_prefix_projection_for(
        &self,
        pending: &PendingReservations,
        through: u64,
        lane: &mut PublicationLane,
    ) -> Result<FrozenPrefixProjection> {
        let request =
            self.capture_projection_request(pending, self.live_source().at_ordinal(through))?;
        let carrier = lane.ensure_projection(&request)?;
        Ok(FrozenPrefixProjection::prefix(request, carrier))
    }
    pub(crate) fn prepare_event_projection(
        &self,
        event: &PreparedEvent,
    ) -> Result<FrozenPrefixProjection> {
        require(
            event.facts.live_before == self.live_source(),
            "exact candidate original live source",
        )?;
        let before = self.projection_source().ok_or_else(|| {
            budget_error("accepted prefix must be projected before exact candidate")
        })?;
        // 未接受候选从不注册进lane.projections；同ordinal的后续真命令不能读到此缓存。
        let mut slot = event
            .exact_task
            .lock()
            .map_err(|_| invalid("original candidate task poisoned"))?;
        if let Some(task) = slot.as_ref() {
            return Ok(task.clone());
        }
        let mut budget = Budget::cold();
        let kernel = EventProjectionKernel::new(event.facts.clone(), before, &mut budget)?;
        let task = FrozenPrefixProjection {
            task: Arc::new(ProjectionTask::Candidate(Mutex::new(CandidateProjection {
                facts: event.facts.clone(),
                kernel,
                budget,
                ready: false,
                steps: 0,
            }))),
        };
        *slot = Some(task.clone());
        Ok(task)
    }
}
impl PreparedEvent {
    pub(crate) fn refine_exact(&mut self) -> Result<()> {
        let projected = self
            .facts
            .projected
            .get()
            .ok_or_else(|| invalid("original candidate exact projection not ready"))?
            .clone();
        require(
            projected.before.is_some(),
            "exact candidate before projection binding",
        )?;
        self.reservation = Some(WalReservation::from_projected(
            self.sequence,
            self.facts.to,
            projected,
        )?);
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProjectionStep {
    More,
    Ready,
}
pub(crate) struct WalProjectionJob {
    current: QuotaSet,
    task: FrozenPrefixProjection,
    rows: Arc<[WalReservation]>,
    collected: usize,
    row: usize,
    at: usize,
    project: db::ProjectId,
    coverage: bool,
    ready: bool,
    pub objects: ObjectBatch,
    budgets: Option<ProjectionBudgets>,
    quota_budget: Option<Budget>,
}
impl WalProjectionJob {
    pub(crate) fn new(
        task: FrozenPrefixProjection,
        base: QuotaSet,
        coverage: bool,
    ) -> Result<Self> {
        let ProjectionTask::Prefix { request, .. } = task.task.as_ref() else {
            return Err(invalid("candidate is not a recovery prefix"));
        };
        let project = request.target.project();
        let rows = request.rows.clone();
        let refs = rows.iter().try_fold(0u64, |n, row| {
            n.checked_add(row.refs_upper())
                .ok_or_else(|| budget_error("recovery ref upper"))
        })?;
        require(
            coverage || refs <= 513,
            "ordinary recovery prefix reference bound",
        )?;
        Ok(Self {
            current: if coverage { QuotaSet::default() } else { base },
            task,
            rows,
            collected: 0,
            row: 0,
            at: 0,
            project,
            coverage,
            ready: false,
            objects: ObjectBatch::default(),
            budgets: None,
            quota_budget: None,
        })
    }
    pub(crate) fn budgets_mut(&mut self) -> Result<&mut ProjectionBudgets> {
        self.budgets
            .as_mut()
            .ok_or_else(|| invalid("publication projection budget not promoted"))
    }
    pub(crate) fn publication_objects(&mut self) -> Result<ObjectBatch> {
        if self.rows.is_empty() {
            require(
                self.objects.objects.is_empty()
                    && self.objects.refs.is_empty()
                    && self.objects.ledger_facts.is_empty()
                    && self.objects.index_nodes.is_empty()
                    && self.objects.history_nodes.is_empty(),
                "empty recovery prefix has no event objects",
            )?;
            // 无event时没有聚合容器需要克隆；CP/Plan/HEAD仍由publication额度处理。
            return Ok(ObjectBatch::default());
        }
        let mut objects = ObjectBatch::default();
        let budgets = self
            .budgets
            .as_mut()
            .ok_or_else(|| invalid("publication objects budget absent"))?;
        objects.merge_charged(&self.objects, &mut budgets.projection)?;
        Ok(objects)
    }
    pub(crate) fn step(&mut self) -> Result<ProjectionStep> {
        if self.ready {
            return Ok(ProjectionStep::Ready);
        }
        if self.budgets.is_none() {
            if self.task.step()? == ProjectionStep::More {
                return Ok(ProjectionStep::More);
            }
            let ProjectionTask::Prefix { request, .. } = self.task.task.as_ref() else {
                return Err(invalid("recovery task kind"));
            };
            let lane = request
                .lane
                .upgrade()
                .ok_or_else(|| invalid("recovery original lane retired"))?;
            let mut lane = lane
                .lock()
                .map_err(|_| invalid("recovery promotion lane poisoned"))?;
            let budgets = lane.promote_recovery_projection(request)?;
            self.budgets = Some(budgets);
            return Ok(ProjectionStep::More);
        }
        if !self.coverage && self.quota_budget.is_none() {
            QuotaSet::validate_maintenance_slice()?;
            let refs = self.rows.iter().try_fold(0u64, |n, row| {
                let actual = row
                    .projected()
                    .ok_or_else(|| invalid("recovery projected row missing"))?;
                n.checked_add(actual.refs.len() as u64)
                    .ok_or_else(|| budget_error("recovery exact ref count"))
            })?;
            require(refs <= 513, "ordinary exact recovery ref bound")?;
            let budgets = self.budgets.as_mut().expect("promoted projection budget");
            self.quota_budget = Some(
                budgets.parent.take_allowance(
                    refs.checked_mul(codec::MAINTENANCE_SLICE_VISITS)
                        .ok_or_else(|| budget_error("quota visits"))?,
                    0,
                    refs.checked_mul(codec::MAINTENANCE_SLICE_WORK)
                        .ok_or_else(|| budget_error("quota work"))?,
                    refs.checked_mul(codec::MAINTENANCE_SLICE_STAGE)
                        .ok_or_else(|| budget_error("quota stage"))?,
                    0,
                )?,
            );
            return Ok(ProjectionStep::More);
        }
        if self.collected < self.rows.len() {
            let row = self.rows[self.collected]
                .projected()
                .ok_or_else(|| invalid("recovery mapped row absent"))?;
            self.objects.merge_charged(
                &row.objects,
                &mut self.budgets.as_mut().expect("promoted budget").projection,
            )?;
            self.collected += 1;
            return Ok(ProjectionStep::More);
        }
        if self.coverage {
            self.ready = true;
            return Ok(ProjectionStep::Ready);
        }
        let (mut refs, mut visits, mut work, mut stage) = (0, 0u64, 0u64, 0u64);
        while self.row < self.rows.len() {
            let row = self.rows[self.row]
                .projected()
                .ok_or_else(|| invalid("quota mapped row missing"))?;
            if self.at == row.refs.len() {
                self.row += 1;
                self.at = 0;
                continue;
            }
            if refs == 32 || visits > 1024 || work > 1024 * 1024 || stage > 1024 * 1024 {
                return Ok(ProjectionStep::More);
            }
            let reference = row.refs[self.at].clone();
            let current = &self.current;
            let project = self.project;
            let (next, used) = self
                .quota_budget
                .as_mut()
                .expect("ordinary quota budget")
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

#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct ProjectionTaskProbe {
    pub(crate) identity: usize,
    pub(crate) through: u64,
    pub(crate) steps: u64,
    pub(crate) ready: bool,
    pub(crate) parent: Option<BudgetAllowance>,
    pub(crate) projection: Option<BudgetAllowance>,
    pub(crate) publication: Option<BudgetAllowance>,
}
#[cfg(test)]
impl FrozenPrefixProjection {
    pub(crate) fn probe(&self) -> Result<ProjectionTaskProbe> {
        match self.task.as_ref() {
            ProjectionTask::Candidate(slot) => {
                let data = slot
                    .lock()
                    .map_err(|_| invalid("candidate probe poisoned"))?;
                Ok(ProjectionTaskProbe {
                    identity: Arc::as_ptr(&self.task) as usize,
                    through: data.facts.sequence,
                    steps: data.steps,
                    ready: data.ready,
                    parent: None,
                    projection: Some(data.budget.remaining_allowance()),
                    publication: None,
                })
            }
            ProjectionTask::Prefix { request, current } => {
                let carrier = current
                    .lock()
                    .map_err(|_| invalid("prefix probe cursor poisoned"))?
                    .clone();
                let data = carrier
                    .state
                    .lock()
                    .map_err(|_| invalid("prefix probe poisoned"))?;
                Ok(ProjectionTaskProbe {
                    identity: Arc::as_ptr(&carrier) as usize,
                    through: request.target.ordinal(),
                    steps: data.steps,
                    ready: data.through >= request.target.ordinal(),
                    parent: data
                        .budgets
                        .as_ref()
                        .map(|b| b.parent.remaining_allowance()),
                    projection: data
                        .budgets
                        .as_ref()
                        .map(|b| b.projection.remaining_allowance()),
                    publication: data
                        .budgets
                        .as_ref()
                        .map(|b| b.publication.remaining_allowance()),
                })
            }
        }
    }
}

#[cfg(test)]
impl WalProjectionJob {
    pub(crate) fn publication_probe_for_test(
        &self,
    ) -> Result<(ProjectionTaskProbe, Option<BudgetAllowance>)> {
        let mut probe = self.task.probe()?;
        if let Some(budgets) = &self.budgets {
            probe.parent = Some(budgets.parent.remaining_allowance());
            probe.projection = Some(budgets.projection.remaining_allowance());
            probe.publication = Some(budgets.publication.remaining_allowance());
        }
        Ok((
            probe,
            self.quota_budget.as_ref().map(Budget::remaining_allowance),
        ))
    }
}
