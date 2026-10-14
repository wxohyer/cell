//! Exact Host semantic routing. This module never reads a Widget or author document.
use crate::*;
use blueprint::*;
use blueprint_definition::EventId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct HostEventRoute {
    pub event: EventId,
    pub parameters: Vec<EntryPort>,
}
#[derive(Clone, Debug)]
pub struct InstanceObservation {
    pub handle: InstanceHandle,
    pub source: SourceOwner,
    pub owner_state: OwnerState,
    pub faulted: bool,
    pub tasks: usize,
    pub waiting: usize,
    pub queued_events: usize,
}
impl RunSession {
    pub(crate) fn host_handlers(
        &self,
        instance: InstanceHandle,
        host_event: &str,
        target: Option<LocalSource>,
    ) -> RuntimeResult<Vec<(usize, CompiledHandler)>> {
        if host_event.is_empty() || host_event.len() > 1024 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "invalid Host event name",
            ));
        }
        let record = self.instance(instance)?;
        let actual_owner = record
            .binding_plan
            .as_ref()
            .map_or(record.program.owner, |plan| SourceOwner {
                project: plan.binding_owner.project,
                resource: plan.binding_owner.asset,
                definition: plan.definition_source.definition,
            });
        if target.is_some_and(|target| target.owner != actual_owner) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "Host input has a different source owner",
            ));
        }
        let mut handlers=record.program.handlers.iter().enumerate().filter(|(_,handler)| {
            handler.host_event == host_event && match (handler.target,target) {
                (None,None)=>true,
                (Some(binding),Some(target))=>if let Some(plan)=&record.binding_plan {matches!(plan.bindings.get(&binding),Some(ResolvedBinding::Local(source)) if source.owner==plan.binding_owner&&source.kind==target.kind&&source.object==target.object)}else {matches!(record.program.bindings.get(&binding),Some(CompiledBinding::Local(source)) if *source == target)},
                _=>false,
            }
        }).map(|(index,handler)|(index,handler.clone())).collect::<Vec<_>>();
        handlers.sort_by_key(|(index, handler)| (handler.order, *index));
        Ok(handlers)
    }
    pub fn host_event_routes(
        &self,
        instance: InstanceHandle,
        host_event: &str,
        target: Option<LocalSource>,
    ) -> RuntimeResult<Vec<HostEventRoute>> {
        let handlers = self.host_handlers(instance, host_event, target)?;
        let record = self.instance(instance)?;
        let mut seen = BTreeSet::new();
        Ok(handlers
            .into_iter()
            .filter_map(|(_, handler)| {
                seen.insert(handler.event).then(|| HostEventRoute {
                    event: handler.event,
                    parameters: record.program.event_schemas[&handler.event].clone(),
                })
            })
            .collect())
    }
    /// One semantic input may declare several events with distinct stable PortIds.
    /// `values` is their exact union; each envelope receives only its declared ports.
    /// Group validation and queue reservation finish before any sequence is accepted.
    pub fn emit_host_event(
        &mut self,
        instance: InstanceHandle,
        host_event: &str,
        target: Option<LocalSource>,
        values: NamedValues,
    ) -> RuntimeResult<Vec<u64>> {
        self.ensure_open()?;
        if self.state == RunState::Paused {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Paused,
                "business input is paused",
            ));
        }
        if self.owners.get(self.run, instance.owner)?.state != OwnerState::Ready {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "owner is not mounted",
            ));
        }
        let values = self.admit_named_values(instance, values)?;
        let handlers = self.host_handlers(instance, host_event, target)?;
        let record = self.instance(instance)?;
        let mut groups: Vec<(EventId, Vec<(usize, EntryKey)>)> = Vec::new();
        for (index, handler) in handlers {
            if let Some((_, filter)) = groups.iter_mut().find(|(event, _)| *event == handler.event)
            {
                filter.push((index, handler.entry));
            } else {
                groups.push((handler.event, vec![(index, handler.entry)]));
            }
        }
        let ports = groups
            .iter()
            .flat_map(|(event, _)| {
                record.program.event_schemas[event]
                    .iter()
                    .map(|port| port.id)
            })
            .collect::<BTreeSet<_>>();
        if groups.len() > self.limits.events_per_tick {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "one atomic Host input group exceeds the event frame budget",
            ));
        }
        if values.keys().any(|port| !ports.contains(port)) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "Host input contains undeclared ports",
            ));
        }
        let mut envelopes = Vec::new();
        let mut bytes = 0usize;
        for (event, filter) in groups {
            let schema = &record.program.event_schemas[&event];
            let payload = schema
                .iter()
                .filter_map(|port| values.get(&port.id).map(|value| (port.id, value.clone())))
                .collect::<BTreeMap<_, _>>();
            crate::session::validate_program_arguments(
                &record.program,
                schema,
                &payload,
                self.value_limits(),
            )?;
            let size = crate::events::values_bytes(&payload)?.saturating_add(
                filter
                    .len()
                    .saturating_mul(std::mem::size_of::<(usize, EntryKey)>()),
            );
            if size > self.limits.event_bytes {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "Host event envelope exceeds budget",
                ));
            }
            bytes = bytes.checked_add(size).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "Host input payload overflow")
            })?;
            envelopes.push((event, filter, payload));
        }
        self.validate_values_for_owner(instance.owner, values.values())?;
        if self
            .events
            .events
            .len()
            .checked_add(envelopes.len())
            .is_none_or(|n| n > self.limits.queued_events)
            || self
                .live_bytes()
                .checked_add(bytes)
                .is_none_or(|n| n > self.limits.live_bytes)
            || self
                .events
                .last_sequence
                .checked_add(envelopes.len() as u64)
                .is_none()
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "complete Host input group cannot fit; no partial acceptance",
            ));
        }
        let live_limit = self
            .limits
            .live_bytes
            .saturating_sub(self.live_bytes() - self.events.bytes);
        let mut sequences = Vec::with_capacity(envelopes.len());
        for (event, filter, payload) in envelopes {
            sequences.push(self.events.enqueue(
                instance,
                event,
                payload,
                crate::events::EventQueueLimits {
                    count: self.limits.queued_events,
                    event_bytes: self.limits.event_bytes,
                    live_bytes: live_limit,
                },
                Some(filter),
            )?);
        }
        if let Some(last) = sequences.last().copied() {
            for envelope in self.events.events.iter_mut().rev().take(sequences.len()) {
                envelope.group_last = Some(last);
            }
        }
        Ok(sequences)
    }
    /// A copied Host semantic/state change invalidates derived queries, even without a handler.
    pub fn invalidate_host_state(&mut self, instance: InstanceHandle) -> RuntimeResult<()> {
        self.instance(instance)?;
        let record = self.instances.get_mut(&instance.instance).unwrap();
        record.state_epoch = record.state_epoch.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "Host state epoch exhausted")
        })?;
        Ok(())
    }
    pub fn observe_instance(&self, handle: InstanceHandle) -> RuntimeResult<InstanceObservation> {
        let owner = self.owners.get(self.run, handle.owner)?;
        let instance = self
            .instances
            .get(&handle.instance)
            .filter(|instance| instance.handle == handle)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "stale or foreign observed instance",
                )
            })?;
        let tasks = self
            .scheduler
            .tasks
            .iter()
            .filter(|(_, task)| task.scope.instance == handle)
            .map(|(id, _)| *id)
            .collect::<BTreeSet<_>>();
        Ok(InstanceObservation {
            handle,
            source: instance.program.owner,
            owner_state: owner.state,
            faulted: instance.faulted,
            tasks: tasks.len(),
            waiting: self
                .scheduler
                .waiters
                .iter()
                .filter(|w| tasks.contains(&w.task))
                .count()
                + self
                    .scheduler
                    .timers
                    .values()
                    .filter(|task| tasks.contains(task))
                    .count()
                + self
                    .scheduler
                    .host_tickets
                    .values()
                    .filter(|task| tasks.contains(task))
                    .count(),
            queued_events: self
                .events
                .events
                .iter()
                .filter(|event| event.target == handle)
                .count(),
        })
    }
}
