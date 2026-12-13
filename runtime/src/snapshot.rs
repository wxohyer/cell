//! Instance-local adapters subscribe to declared Blueprint events. No guest code
//! runs during VM evaluation or event fanout. Only the owning host has the token.
use crate::{
    OwnerState, RunSession, RunState, RuntimeError, RuntimeErrorKind as Kind, RuntimeResult,
    events::QueuedEvent,
};
use blueprint::{EntryPort, InstanceHandle, NamedValues, ValueType};
use blueprint_definition::EventId;
use cell_id::{CellId, IdGenerator, SystemIdGenerator};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Weak},
};

#[derive(Debug, PartialEq, Eq)]
pub struct SnapshotHandle {
    instance: InstanceHandle,
    id: CellId,
    lease: Arc<()>,
}

pub(crate) struct Snapshot {
    lease: Weak<()>,
    state: Box<[u8]>,
    subscriptions: BTreeSet<EventId>,
    barrier: u64,
    pending: VecDeque<QueuedEvent>,
    bytes: usize,
}

fn budget() -> RuntimeError {
    RuntimeError::new(Kind::Budget, "object mailbox capacity exceeded")
}
fn stale() -> RuntimeError {
    RuntimeError::new(Kind::InvalidHandle, "stale or foreign snapshot object")
}
impl Snapshot {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
    pub(crate) fn pending(&self) -> usize {
        self.pending.len()
    }
    fn accepts(&self, event: &QueuedEvent) -> bool {
        event.sequence > self.barrier && self.subscriptions.contains(&event.event)
    }
}

impl RunSession {
    pub fn local_event_ports(
        &self,
        instance: InstanceHandle,
        event: EventId,
    ) -> RuntimeResult<&[EntryPort]> {
        let p = &self.instance(instance)?.program;
        p.event_schemas
            .get(&event)
            .map(Vec::as_slice)
            .ok_or_else(|| RuntimeError::new(Kind::TypeMismatch, "missing local event"))
    }

    fn snapshot_ready(&self, instance: InstanceHandle) -> RuntimeResult<()> {
        self.ensure_open()?;
        if self.state == RunState::Paused {
            return Err(RuntimeError::new(
                Kind::Paused,
                "object execution is paused",
            ));
        }
        if self.owner_context(instance.owner)?.state != OwnerState::Ready {
            return Err(stale());
        }
        self.instance(instance)?;
        Ok(())
    }

    pub fn install_snapshot(
        &mut self,
        instance: InstanceHandle,
        state: Box<[u8]>,
        subscriptions: BTreeSet<EventId>,
    ) -> RuntimeResult<SnapshotHandle> {
        self.snapshot_ready(instance)?;
        self.prune_snapshots();
        if self.snapshot_count() >= self.limits.objects
            || subscriptions.len() > self.limits.bindings_per_instance
            || state.len() > self.limits.event_bytes
        {
            return Err(budget());
        }
        for event in &subscriptions {
            let ports = self.local_event_ports(instance, *event)?;
            if ports.iter().any(|p| {
                !matches!(
                    p.ty,
                    ValueType::Bool | ValueType::Int | ValueType::Float | ValueType::Str
                )
            }) {
                return Err(RuntimeError::new(
                    Kind::TypeMismatch,
                    "object inputs must be scalars",
                ));
            }
        }
        let bytes =
            state.len() + size_of::<Snapshot>() + subscriptions.len() * size_of::<EventId>();
        if self.live_bytes().saturating_add(bytes) > self.limits.live_bytes {
            return Err(budget());
        }
        let id = SystemIdGenerator.next_raw();
        let lease = Arc::new(());
        self.instances
            .get_mut(&instance.instance)
            .ok_or_else(stale)?
            .snapshots
            .insert(
                id,
                Snapshot {
                    lease: Arc::downgrade(&lease),
                    state,
                    subscriptions,
                    barrier: self.events.last_sequence,
                    pending: Default::default(),
                    bytes,
                },
            );
        Ok(SnapshotHandle {
            instance,
            id,
            lease,
        })
    }
    // Losing the only host binding also cancels queued calls. Otherwise a
    // sealed run could wait forever for a host that can no longer service it.
    pub(crate) fn prune_snapshots(&mut self) {
        for instance in self.instances.values_mut() {
            instance
                .snapshots
                .retain(|_, s| s.lease.strong_count() != 0);
        }
    }
    pub(crate) fn snapshot_count(&self) -> usize {
        self.objects.len()
            + self
                .instances
                .values()
                .map(|i| i.snapshots.len())
                .sum::<usize>()
    }
    pub(crate) fn pending_snapshot_count(&self) -> usize {
        self.instances
            .values()
            .flat_map(|i| i.snapshots.values())
            .map(Snapshot::pending)
            .sum()
    }
    fn snapshot(&self, handle: &SnapshotHandle) -> RuntimeResult<&Snapshot> {
        self.snapshot_ready(handle.instance)?;
        self.instance(handle.instance)?
            .snapshots
            .get(&handle.id)
            .filter(|s| s.lease.ptr_eq(&Arc::downgrade(&handle.lease)))
            .ok_or_else(stale)
    }
    pub fn snapshot_state(&self, handle: &SnapshotHandle) -> RuntimeResult<&[u8]> {
        Ok(&self.snapshot(handle)?.state)
    }
    /// Commit the private receiver and the original library ticket together.
    /// A temporary swap is invisible outside this exclusive borrow. Roll back
    /// both FIFO refusals and successes normalized into errors by the VM.
    pub fn complete_snapshot_task(
        &mut self,
        ticket: blueprint::HostTaskHandle,
        current: Option<&SnapshotHandle>,
        state: Box<[u8]>,
        outputs: blueprint::HostValues,
    ) -> RuntimeResult<(crate::LibraryTaskCompletionOutcome, Option<SnapshotHandle>)> {
        let instance = ticket.instance;
        self.completion_scope(ticket, true)?;
        // An exhausted object table cannot be relieved by ticking the ready
        // queue. Admit a bounded failure rather than retrying the same create.
        if current.is_none() {
            self.prune_snapshots();
            if self.snapshot_count() >= self.limits.objects {
                return self
                    .complete_library_task_with_outcome(
                        ticket,
                        Err(blueprint::LibraryCallError::new(
                            blueprint::LibraryCallErrorKind::Budget,
                            "cell.library.object_limit",
                            "object capacity exceeded",
                        )),
                    )
                    .map(|receipt| (receipt, None));
            }
        }
        let mut created = None;
        let previous = if let Some(handle) = current {
            let old = self.snapshot(handle)?;
            if handle.instance != instance || !old.subscriptions.is_empty() {
                return Err(stale());
            }
            if state.len() > self.limits.event_bytes
                || self
                    .live_bytes()
                    .saturating_sub(old.state.len())
                    .saturating_add(state.len())
                    > self.limits.live_bytes
            {
                return Err(budget());
            }
            Some((
                handle.id,
                self.swap_task_snapshot(instance, handle.id, state)?,
            ))
        } else {
            created = Some(self.install_snapshot(instance, state, BTreeSet::new())?);
            None
        };
        let outcome = self.complete_library_task_with_outcome(ticket, Ok(outputs));
        if !matches!(&outcome, Ok(receipt) if receipt.error_kind.is_none()) {
            if let Some((id, state)) = previous {
                let _ = self.swap_task_snapshot(instance, id, state);
            }
            if let Some(handle) = created.take() {
                self.release_snapshot(&handle)?;
            }
        }
        outcome.map(|receipt| (receipt, created))
    }

    fn swap_task_snapshot(
        &mut self,
        instance: InstanceHandle,
        id: CellId,
        state: Box<[u8]>,
    ) -> RuntimeResult<Box<[u8]>> {
        let slot = self
            .instances
            .get_mut(&instance.instance)
            .ok_or_else(stale)?
            .snapshots
            .get_mut(&id)
            .ok_or_else(stale)?;
        slot.bytes = slot.bytes - slot.state.len() + state.len();
        Ok(std::mem::replace(&mut slot.state, state))
    }

    pub fn snapshot_request(
        &self,
        handle: &SnapshotHandle,
    ) -> RuntimeResult<Option<(u64, EventId, &NamedValues)>> {
        Ok(self
            .snapshot(handle)?
            .pending
            .front()
            .map(|e| (e.sequence, e.event, e.values.as_ref())))
    }
    pub fn release_snapshot(&mut self, handle: &SnapshotHandle) -> RuntimeResult<()> {
        self.instance(handle.instance)?;
        self.instances
            .get_mut(&handle.instance.instance)
            .ok_or_else(stale)?
            .snapshots
            .remove(&handle.id)
            .ok_or_else(stale)?;
        Ok(())
    }

    /// Called only after the entire Blueprint event group has passed VM preflight.
    pub(crate) fn route_snapshot_group<'a>(
        &mut self,
        events: impl Iterator<Item = &'a QueuedEvent> + Clone,
        available: usize,
    ) -> RuntimeResult<usize> {
        if events
            .clone()
            .all(|event| self.instances[&event.target.instance].snapshots.is_empty())
        {
            return Ok(0);
        }
        let mut routes = vec![];
        let mut bytes = 0usize;
        let mut remaining = self
            .limits
            .queued_events
            .saturating_sub(self.pending_snapshot_count());
        for event in events {
            for (id, object) in &self.instances[&event.target.instance].snapshots {
                if !object.accepts(event) {
                    continue;
                }
                remaining = remaining.checked_sub(1).ok_or_else(budget)?;
                let cost = event.bytes + size_of::<QueuedEvent>();
                bytes = bytes
                    .checked_add(cost)
                    .filter(|n| *n <= available)
                    .ok_or_else(budget)?;
                routes.push((*id, event, cost));
            }
        }
        for (id, event, cost) in routes {
            let record = self
                .instances
                .get_mut(&event.target.instance)
                .ok_or_else(stale)?
                .snapshots
                .get_mut(&id)
                .ok_or_else(stale)?;
            record.bytes += cost;
            record.pending.push_back(event.clone());
        }
        Ok(bytes)
    }

    /// No intervening dispatch. Failure rolls back all outputs and retains the
    /// original request so the caller may explicitly discard a failed receipt.
    pub fn complete_snapshot(
        &mut self,
        handle: &SnapshotHandle,
        sequence: u64,
        state: Option<Box<[u8]>>,
        outputs: Vec<(EventId, NamedValues)>,
    ) -> RuntimeResult<()> {
        let obj = self.snapshot(handle)?;
        let request = obj
            .pending
            .front()
            .filter(|e| e.sequence == sequence)
            .ok_or_else(stale)?;
        let cost = request.bytes + size_of::<QueuedEvent>();
        let old = obj.state.len();
        let new = state.as_ref().map_or(old, |s| s.len());
        if outputs.len() > self.limits.events_per_tick || new > self.limits.event_bytes {
            return Err(budget());
        }
        let epoch = self.next_host_epoch(handle.instance)?;
        let before = (
            self.events.events.len(),
            self.events.last_sequence,
            self.events.bytes,
        );
        let result = (|| {
            for (event, values) in outputs {
                self.emit(handle.instance, event, values)?;
            }
            if self
                .live_bytes()
                .saturating_sub(old + cost)
                .saturating_add(new)
                > self.limits.live_bytes
            {
                return Err(budget());
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.events.events.truncate(before.0);
            self.events.last_sequence = before.1;
            self.events.bytes = before.2;
            return Err(error);
        }
        let instance = self
            .instances
            .get_mut(&handle.instance.instance)
            .ok_or_else(stale)?;
        let obj = instance.snapshots.get_mut(&handle.id).ok_or_else(stale)?;
        obj.pending.pop_front();
        obj.bytes = obj.bytes - cost - old + new;
        if let Some(state) = state {
            obj.state = state;
            instance.state_epoch = epoch;
        }
        Ok(())
    }
}
