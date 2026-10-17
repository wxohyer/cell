//! Opaque authority for observations from an actually suspended library Task.
use crate::*;
use blueprint::*;
use std::{collections::BTreeMap, sync::Arc};

pub const LIBRARY_LOG_CAPABILITY: &str = "cell.diagnostic.log";
pub const LIBRARY_PROGRESS_CAPABILITY: &str = "cell.diagnostic.progress";

#[derive(PartialEq, Eq)]
pub enum LibraryObservationKind {
    Log {
        message: String,
    },
    Progress {
        completed: u64,
        total: u64,
        label: String,
    },
}
impl std::fmt::Debug for LibraryObservationKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Log { .. } => f
                .debug_struct("Log")
                .field("message", &"<redacted>")
                .finish(),
            Self::Progress {
                completed, total, ..
            } => f
                .debug_struct("Progress")
                .field("completed", completed)
                .field("total", total)
                .field("label", &"<redacted>")
                .finish(),
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct LibraryObservation {
    pub sequence: u64,
    pub kind: LibraryObservationKind,
}
/// Issued only by Runtime after the original VM has registered its suspension.
/// It cannot be constructed or deserialized by a Task or an application adapter.
#[derive(Debug)]
pub struct LibraryObservationPermit {
    ticket: HostTaskHandle,
    scope: InvocationScope,
    call: Arc<EffectCallId>,
    source: SourceLocation,
}
impl LibraryObservationPermit {
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
    pub fn ticket(&self) -> HostTaskHandle {
        self.ticket
    }
}
#[derive(Clone, Copy, Default)]
pub(crate) struct ObservationUsage {
    events: usize,
    bytes: usize,
}
impl ObservationUsage {
    fn admit(
        self,
        bytes: usize,
        events_limit: usize,
        bytes_limit: usize,
    ) -> Result<Self, LibraryCallError> {
        let events = self.events.checked_add(1).ok_or_else(budget)?;
        let bytes = self.bytes.checked_add(bytes).ok_or_else(budget)?;
        if events > events_limit || bytes > bytes_limit {
            return Err(budget());
        }
        Ok(Self { events, bytes })
    }
}
pub(crate) struct ObservationCall {
    scope: InvocationScope,
    call: Arc<EffectCallId>,
    binding: usize,
    usage: ObservationUsage,
    sequence: u64,
    progress: Option<(u64, u64)>,
}
#[derive(Default)]
pub(crate) struct LibraryObservations {
    calls: BTreeMap<HostTaskHandle, ObservationCall>,
    invocations: BTreeMap<InvocationId, (TaskId, ObservationUsage)>,
    owners: BTreeMap<OwnerHandle, ObservationUsage>,
    run: ObservationUsage,
}
fn protocol(message: &'static str) -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Protocol,
        "cell.library.observation_protocol",
        message,
    )
}
fn budget() -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Budget,
        "cell.library.observation_budget",
        "library observation cumulative budget exceeded",
    )
}
pub(crate) fn observation_permission() -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Permission,
        "cell.library.observation_permission",
        "library observations are not authorized",
    )
}
impl LibraryObservations {
    pub(crate) fn bytes(&self) -> usize {
        self.calls
            .values()
            .map(|record| {
                std::mem::size_of::<ObservationCall>()
                    + std::mem::size_of::<EffectCallId>()
                    + 2 * std::mem::size_of::<usize>()
                    + record.call.node.len()
                    + 128
            })
            .sum::<usize>()
            .saturating_add(
                self.invocations.len()
                    * (std::mem::size_of::<InvocationId>()
                        + std::mem::size_of::<TaskId>()
                        + std::mem::size_of::<ObservationUsage>()
                        + 128),
            )
            .saturating_add(
                self.owners.len()
                    * (std::mem::size_of::<OwnerHandle>()
                        + std::mem::size_of::<ObservationUsage>()
                        + 128),
            )
    }
    pub(crate) fn remove_ticket(&mut self, ticket: HostTaskHandle) {
        self.calls.remove(&ticket);
    }
    pub(crate) fn retire_task(&mut self, task: TaskId) {
        self.calls.retain(|_, call| call.scope.task != task);
        self.invocations.retain(|_, (current, _)| *current != task);
    }
    pub(crate) fn retire_owners(&mut self, owners: &std::collections::BTreeSet<OwnerId>) {
        self.calls
            .retain(|_, call| !owners.contains(&call.scope.owner.owner));
        self.owners
            .retain(|owner, _| !owners.contains(&owner.owner));
    }
}
impl RunSession {
    /// Reserve the real VM call identity before the Host can start a Task.
    pub(crate) fn reserve_library_observation_call(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> Result<(), LibraryCallError> {
        if call.invocation != scope.invocation || call.node.len() > 1024 {
            return Err(protocol("library observation call identity is invalid"));
        }
        // Counters survive node completion, and retire only with their invocation/Owner.
        let bytes = std::mem::size_of::<ObservationCall>()
            + std::mem::size_of::<EffectCallId>()
            + 2 * std::mem::size_of::<usize>()
            + call.node.len()
            + 128
            + std::mem::size_of::<ObservationUsage>() * 2
            + std::mem::size_of::<OwnerHandle>()
            + std::mem::size_of::<TaskId>()
            + std::mem::size_of::<InvocationId>()
            + 256;
        if self.library_observations.calls.len() >= self.limits.tasks
            || self
                .live_bytes()
                .saturating_add(self.inflight_bytes(scope))
                .saturating_add(bytes)
                > self.limits.live_bytes
        {
            return Err(budget());
        }
        Ok(())
    }
    pub(crate) fn capture_library_observation_call(
        &mut self,
        ticket: HostTaskHandle,
        scope: InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if self.library_observations.calls.contains_key(&ticket)
            || self.scheduler.host_tickets.contains_key(&ticket)
        {
            return Err(protocol("library Task reused a live ticket"));
        }
        self.library_observations
            .invocations
            .entry(scope.invocation)
            .or_insert((scope.task, ObservationUsage::default()));
        self.library_observations
            .owners
            .entry(scope.owner)
            .or_default();
        self.library_observations.calls.insert(
            ticket,
            ObservationCall {
                scope,
                call: Arc::new(call.clone()),
                binding: binding as *const _ as usize,
                usage: Default::default(),
                sequence: 0,
                progress: None,
            },
        );
        Ok(())
    }
    fn observation_call(
        &self,
        ticket: HostTaskHandle,
    ) -> Result<(&ObservationCall, &CompiledLibraryCall, SourceLocation), LibraryCallError> {
        if !matches!(self.state, RunState::Running | RunState::Paused) {
            return Err(protocol("library observation Run is not active"));
        }
        let record = self
            .library_observations
            .calls
            .get(&ticket)
            .ok_or_else(|| protocol("library observation ticket is not current"))?;
        self.instance(record.scope.instance)
            .map_err(|_| protocol("library observation instance is not current"))?;
        if self
            .owners
            .get(self.run, record.scope.owner)
            .map_err(|_| protocol("library observation Owner is not current"))?
            .state
            != OwnerState::Ready
        {
            return Err(protocol("library observation Owner is not Ready"));
        }
        let task = self
            .scheduler
            .host_tickets
            .get(&ticket)
            .and_then(|id| self.scheduler.tasks.get(id))
            .ok_or_else(|| protocol("library observation ticket has no suspended VM"))?;
        if task.scope != record.scope
            || !matches!(task.vm.state(),InvocationState::Suspended(Suspension::HostTask{ticket:actual}) if *actual==ticket)
        {
            return Err(protocol("library observation VM suspension differs"));
        }
        let binding = task
            .vm
            .suspended_library_call()
            .ok_or_else(|| protocol("library observation VM is not at a LibraryCall"))?;
        if binding as *const _ as usize != record.binding {
            return Err(protocol("library observation frozen binding differs"));
        }
        let source = task
            .vm
            .source_location()
            .ok_or_else(|| protocol("library observation source is missing"))?;
        self.validate_runtime_message_source(&record.scope, &record.call, &source)?;
        Ok((record, binding, source))
    }
    pub fn prepare_library_observation_permit(
        &self,
        ticket: HostTaskHandle,
        host: &dyn HostDispatcher,
    ) -> Result<LibraryObservationPermit, LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol(
                "only a Running Run may prepare a library observation permit",
            ));
        }
        let (record, binding, source) = self.observation_call(ticket)?;
        host.authorize_library_observations(&record.scope, &record.call, binding)?;
        Ok(LibraryObservationPermit {
            ticket,
            scope: record.scope,
            call: record.call.clone(),
            source,
        })
    }
    fn validate_library_observation_permit(
        &self,
        permit: &LibraryObservationPermit,
    ) -> Result<(&ObservationCall, &CompiledLibraryCall), LibraryCallError> {
        let (record, binding, source) = self.observation_call(permit.ticket)?;
        if record.scope != permit.scope || record.call != permit.call || source != permit.source {
            return Err(protocol("library observation permit differs"));
        }
        Ok((record, binding))
    }
    /// Recheck the original authority immediately before another trusted slice.
    /// Paused may deliver old candidates, but cannot use this gate to run work.
    pub fn revalidate_library_observation_permit(
        &self,
        permit: &LibraryObservationPermit,
        host: &dyn HostDispatcher,
    ) -> Result<(), LibraryCallError> {
        if self.state != RunState::Running {
            return Err(protocol("only a Running Run may poll a library Task"));
        }
        let (record, binding) = self.validate_library_observation_permit(permit)?;
        host.authorize_library_observations(&record.scope, &record.call, binding)
    }
    pub fn accept_library_observation(
        &mut self,
        permit: &LibraryObservationPermit,
        candidate: LibraryObservation,
        host: &mut dyn HostDispatcher,
    ) -> Result<(), LibraryCallError> {
        let (record, binding) = self.validate_library_observation_permit(permit)?;
        if candidate.sequence != record.sequence.checked_add(1).ok_or_else(budget)? {
            return Err(protocol("library observation sequence differs"));
        }
        let (capability, payload) = match &candidate.kind {
            LibraryObservationKind::Log { message } => {
                if message.len() > 4096 {
                    return Err(budget());
                }
                (LIBRARY_LOG_CAPABILITY, message.len())
            }
            LibraryObservationKind::Progress {
                completed,
                total,
                label,
            } => {
                if label.len() > 256 {
                    return Err(budget());
                }
                if *total == 0
                    || completed > total
                    || record.progress.is_some_and(|(previous, previous_total)| {
                        previous_total != *total || previous > *completed
                    })
                {
                    return Err(protocol("library progress is not monotonic work"));
                }
                (
                    if matches!(&binding.reference().implementation, blueprint_definition::function_library::ImplementationRef::Wasm{profile,abi_version:1,..} if profile==blueprint_definition::function_library::HOST_TASK_WASM_PROFILE)
                        && binding.spec().capabilities
                            == [blueprint_definition::function_library::HOST_PROGRESS_CAPABILITY]
                    {
                        blueprint_definition::function_library::HOST_PROGRESS_CAPABILITY
                    } else {
                        LIBRARY_PROGRESS_CAPABILITY
                    },
                    label.len(),
                )
            }
        };
        if !binding
            .spec()
            .capabilities
            .iter()
            .any(|cap| cap == capability)
        {
            return Err(observation_permission());
        }
        host.authorize_library_observations(&record.scope, &record.call, binding)?;
        let bytes = payload
            .checked_add(record.call.node.len())
            .and_then(|n| {
                n.checked_add(
                    std::mem::size_of::<LibraryObservation>()
                        + std::mem::size_of::<RuntimeMessage>(),
                )
            })
            .ok_or_else(budget)?;
        self.validate_runtime_message_allocation(&record.scope, bytes)?;
        let call_usage = record.usage.admit(
            bytes,
            if capability == blueprint_definition::function_library::HOST_PROGRESS_CAPABILITY {
                32
            } else {
                64
            },
            64 * 1024,
        )?;
        let invocation_usage = self
            .library_observations
            .invocations
            .get(&record.scope.invocation)
            .map(|(_, usage)| *usage)
            .ok_or_else(|| protocol("library observation invocation retired"))?
            .admit(bytes, 128, 128 * 1024)?;
        let owner_usage = self
            .library_observations
            .owners
            .get(&record.scope.owner)
            .copied()
            .ok_or_else(|| protocol("library observation Owner retired"))?
            .admit(bytes, 1024, 1024 * 1024)?;
        let run_usage = self
            .library_observations
            .run
            .admit(bytes, 4096, 4 * 1024 * 1024)?;
        // Admission is charged before delivery. Failed delivery cannot be replayed or refunded.
        let record = self
            .library_observations
            .calls
            .get_mut(&permit.ticket)
            .unwrap();
        record.usage = call_usage;
        record.sequence = candidate.sequence;
        if let LibraryObservationKind::Progress {
            completed, total, ..
        } = &candidate.kind
        {
            record.progress = Some((*completed, *total));
        }
        self.library_observations.invocations.insert(
            permit.scope.invocation,
            (permit.scope.task, invocation_usage),
        );
        self.library_observations
            .owners
            .insert(permit.scope.owner, owner_usage);
        self.library_observations.run = run_usage;
        host.publish_library_observation(&permit.scope, &permit.call, &permit.source, candidate)
    }
    pub(crate) fn validate_runtime_message_source(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
        source: &SourceLocation,
    ) -> Result<(), LibraryCallError> {
        if scope.run != self.run || call.invocation != scope.invocation || call.node.len() > 1024 {
            return Err(protocol("runtime message scope or call differs"));
        }
        let program = &self
            .instance(scope.instance)
            .map_err(|_| protocol("runtime message instance is retired"))?
            .program;
        if source.owner != program.owner
            || !program
                .graphs
                .get(&source.graph)
                .is_some_and(|graph| graph.nodes.contains_key(&call.node))
        {
            return Err(protocol("runtime message frozen source differs"));
        }
        // The composite source-map key owns its NodeId String. Reserve that bounded
        // scratch copy before cloning, including when called by ordinary messages.
        self.validate_runtime_message_allocation(scope, call.node.len())?;
        let expected = program
            .sources
            .nodes
            .get(&(source.graph, call.node.clone()));
        let fallback = SourceLocation {
            owner: program.owner,
            graph: source.graph,
            node: None,
            pin: None,
            port: None,
        };
        if source != expected.unwrap_or(&fallback) {
            return Err(protocol(
                "runtime message source location differs from frozen program",
            ));
        }
        Ok(())
    }
    pub(crate) fn validate_runtime_message_allocation(
        &self,
        scope: &InvocationScope,
        bytes: usize,
    ) -> Result<(), LibraryCallError> {
        if bytes > self.limits.event_bytes
            || self
                .live_bytes()
                .saturating_add(self.inflight_bytes(scope))
                .saturating_add(bytes)
                > self.limits.live_bytes
        {
            return Err(budget());
        }
        Ok(())
    }
}
