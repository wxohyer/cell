use crate::{
    bytes::bytes_error,
    events::{EventQueue, value_bytes},
    instance::{BehaviorInstance, PreparedProgramRecord, checked_value},
    registry::OwnerRegistry,
    *,
};
use blueprint::*;
use blueprint_definition::{BindingId, EventId, VariableId};
use cell_id::{CellId, IdGeneratorExt, SystemIdGenerator};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Preparing,
    Running,
    Paused,
    Completed,
    Stopped,
    Faulted,
}
#[derive(Clone, Debug)]
pub struct RunObservation {
    pub run: RunId,
    pub state: RunState,
    pub active_time: Duration,
    pub owners: usize,
    pub instances: usize,
    pub faulted_instances: usize,
    pub tasks: usize,
    pub waiting: usize,
    pub service_waits: usize,
    pub queued_events: usize,
    pub ready_items: usize,
    pub source_stale: bool,
    /// Number of diagnostics emitted by this run, including entries evicted from the window.
    pub diagnostics_total: u64,
    pub diagnostics: Vec<RuntimeError>,
}
#[derive(Clone, Debug, Default)]
pub struct TickReport {
    pub steps: u64,
    pub dispatched_events: usize,
    pub completed: usize,
    pub yielded: usize,
    pub faults: usize,
}

pub(crate) struct ObjectRecord {
    pub handle: RuntimeObjectHandle,
    pub source: Option<LocalSource>,
    pub binding_source: Option<OwnerLocalSource>,
}

pub struct RunSession {
    pub(crate) numeric_batches: crate::numeric_batch::NumericBatches,
    pub(crate) numeric_inflight_reservation: usize,
    pub(crate) library_observations: crate::library_observations::LibraryObservations,
    pub(crate) debug: crate::debug::RuntimeDebug,
    pub(crate) public_slots: crate::public_slot::PublicSlots,
    pub(crate) run: RunId,
    pub(crate) bytes: BytesIssuer,
    pub(crate) library_typed_inputs:
        BTreeMap<HostTaskHandle, crate::typed_tasks::LibraryTypedInputs>,
    pub(crate) library_bytes_inputs: BTreeMap<HostTaskHandle, crate::bytes::LibraryBytesInputs>,
    pub(crate) state: RunState,
    pub(crate) limits: RunLimits,
    pub(crate) execution_limits: ExecutionLimits,
    pub(crate) owners: OwnerRegistry,
    pub(crate) instances: BTreeMap<BehaviorInstanceId, BehaviorInstance>,
    pub(crate) prepared_programs: BTreeMap<usize, PreparedProgramRecord>,
    pub(crate) prepared_index_bytes: usize,
    pub(crate) objects: BTreeMap<CellId, ObjectRecord>,
    pub(crate) events: EventQueue,
    pub(crate) active_time: Duration,
    pub(crate) last_clock: Option<Duration>,
    pub(crate) source_stale: bool,
    pub(crate) sources_sealed: bool,
    pub(crate) diagnostics: VecDeque<RuntimeError>,
    pub(crate) diagnostics_total: u64,
    pub(crate) scheduler: crate::scheduler::Scheduler,
    pub(crate) resources: std::collections::BTreeSet<FrozenResourceRef>,
    pub(crate) resources_frozen: bool,
    #[cfg(test)]
    pub(crate) prepared_candidate_build_attempts: usize,
    #[cfg(test)]
    pub(crate) public_signature_clone_attempts: usize,
    pub(crate) library_types: crate::library_types::LibraryTypeManifest,
    pub(crate) cleanup_owner: Option<OwnerHandle>,
    pub(crate) public: crate::public::PublicRegistry,
    pub(crate) query_epoch: u64,
    pub(crate) services: crate::service::Services,
    // Current VM is temporarily outside scheduler.tasks during a step. This is a
    // conservative charged-data observation, never physical-heap or author state.
    pub(crate) inflight_allocation: Option<(InvocationScope, usize)>,
}
impl RunSession {
    pub fn state(&self) -> RunState {
        self.state
    }

    pub fn new(limits: RunLimits, execution_limits: ExecutionLimits) -> RuntimeResult<Self> {
        Self::new_with_bytes_limits(limits, execution_limits, BytesLimits::default())
    }
    pub fn new_with_bytes_limits(
        limits: RunLimits,
        execution_limits: ExecutionLimits,
        bytes_limits: BytesLimits,
    ) -> RuntimeResult<Self> {
        if bytes_limits.block_bytes
            > blueprint_definition::function_library::MAX_FUNCTION_BYTES as usize
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidLimits,
                "Bytes block ceiling exceeds contract limit",
            ));
        }
        limits
            .validate()
            .map_err(|e| RuntimeError::new(RuntimeErrorKind::InvalidLimits, e))?;
        if execution_limits.steps == 0
            || execution_limits.steps > 100_000
            || execution_limits.depth == 0
            || execution_limits.depth > 64
            || execution_limits.retained_bytes == 0
            || execution_limits.retained_bytes > 16 * 1024 * 1024
            || execution_limits.value_bytes == 0
            || execution_limits.value_bytes > 1024 * 1024
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidLimits,
                "invalid invocation limits",
            ));
        }
        let run = SystemIdGenerator.generate();
        let bytes = BytesIssuer::new(run, bytes_limits).map_err(|error| {
            RuntimeError::new(RuntimeErrorKind::InvalidLimits, error.to_string())
        })?;
        if bytes.stats().current_peak_bytes > limits.live_bytes {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidLimits,
                "Bytes authority metadata exceeds session capacity",
            ));
        }
        Ok(Self {
            numeric_batches: Default::default(),
            numeric_inflight_reservation: 0,
            library_observations: Default::default(),
            bytes,
            library_typed_inputs: Default::default(),
            library_bytes_inputs: Default::default(),
            debug: Default::default(),
            public_slots: Default::default(),
            run,
            state: RunState::Preparing,
            limits,
            execution_limits,
            owners: Default::default(),
            instances: Default::default(),
            prepared_programs: Default::default(),
            prepared_index_bytes: 0,
            objects: Default::default(),
            events: Default::default(),
            active_time: Duration::ZERO,
            last_clock: None,
            source_stale: false,
            sources_sealed: false,
            diagnostics: Default::default(),
            diagnostics_total: 0,
            scheduler: Default::default(),
            resources: Default::default(),
            resources_frozen: false,
            #[cfg(test)]
            prepared_candidate_build_attempts: 0,
            #[cfg(test)]
            public_signature_clone_attempts: 0,
            library_types: Default::default(),
            cleanup_owner: None,
            public: Default::default(),
            query_epoch: 0,
            services: Default::default(),
            inflight_allocation: None,
        })
    }
    /// The authorized resolver supplies the complete exact resource closure before preparation.
    pub fn freeze_resources(&mut self, resources: Vec<FrozenResourceRef>) -> RuntimeResult<()> {
        if self.state != RunState::Preparing
            || !self.owners.records.is_empty()
            || self.resources_frozen
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "resource manifest must be frozen once before owner preparation",
            ));
        }
        if resources.len() > self.limits.resources {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "frozen resource manifest exceeds capacity",
            ));
        }
        self.resources = resources.into_iter().collect();
        self.resources_frozen = true;
        Ok(())
    }
    pub fn validate_resource(&self, resource: FrozenResourceRef) -> RuntimeResult<()> {
        if !self.resources_frozen || !self.resources.contains(&resource) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "resource is not in the frozen authorized input closure",
            ));
        }
        Ok(())
    }
    pub fn run_id(&self) -> RunId {
        self.run
    }
    pub fn limits(&self) -> RunLimits {
        self.limits
    }
    pub fn create_owner(
        &mut self,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
    ) -> RuntimeResult<OwnerHandle> {
        self.ensure_open()?;
        let owner = self
            .owners
            .insert(self.run, kind, parent, self.limits.owners)?;
        if self
            .bytes_budget_live()
            .checked_add(128)
            .is_none_or(|bytes| bytes > self.limits.live_bytes)
        {
            self.owners.records.remove(&owner.owner);
            return Err(bytes_error("Bytes Owner metadata exceeds session budget"));
        }
        if let Err(error) = self.bytes.register_owner(owner) {
            self.owners.records.remove(&owner.owner);
            return Err(bytes_error(error));
        }
        Ok(owner)
    }
    /// Establish the Host context before static candidates, objects and bindings are built.
    /// Repeated preparation of the same live Owner does not call the Host again.
    pub fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<()> {
        self.ensure_open()?;
        let record = self.owners.get(self.run, owner)?.clone();
        if record.prepared {
            return Ok(());
        }
        if record.state != OwnerState::Preparing {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "owner is not preparing",
            ));
        }
        if let Err(message) = host.prepare_owner(owner, record.kind, record.parent) {
            let _ = self.destroy_owner(owner, host);
            return Err(RuntimeError::new(RuntimeErrorKind::Host, message));
        }
        self.owners.records.get_mut(&owner.owner).unwrap().prepared = true;
        Ok(())
    }
    pub fn mount_owner(
        &mut self,
        owner: OwnerHandle,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<()> {
        if self.state == RunState::Paused && self.debug.installing.is_none() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Paused,
                "mount is deferred while the run is paused",
            ));
        }
        let record = self.owners.get(self.run, owner)?.clone();
        if record.state != OwnerState::Preparing {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "owner already mounted",
            ));
        }
        self.prepare_owner(owner, host)?;
        if let Err(message) = host.mount_owner(owner) {
            let _ = self.destroy_owner(owner, host);
            return Err(RuntimeError::new(RuntimeErrorKind::Host, message));
        }
        self.owners.records.get_mut(&owner.owner).unwrap().state = OwnerState::Ready;
        if self.debug.installing.is_none() {
            self.state = RunState::Running;
        }
        Ok(())
    }
    pub fn register_object(
        &mut self,
        owner: OwnerHandle,
        kind: ObjectKind,
    ) -> RuntimeResult<RuntimeObjectHandle> {
        self.owners.get(self.run, owner)?;
        if self.snapshot_count() >= self.limits.objects {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "object registry capacity exceeded",
            ));
        }
        let object = SystemIdGenerator.generate::<OwnerId>().into_raw();
        let handle = RuntimeObjectHandle {
            owner,
            kind,
            object,
            generation: 1,
        };
        self.objects.insert(
            object,
            ObjectRecord {
                handle,
                source: None,
                binding_source: None,
            },
        );
        Ok(handle)
    }
    pub fn register_local_object(
        &mut self,
        owner: OwnerHandle,
        source: LocalSource,
    ) -> RuntimeResult<RuntimeObjectHandle> {
        self.owners.get(self.run, owner)?;
        if let Some(record) = self
            .objects
            .values()
            .find(|record| record.handle.owner == owner && record.source == Some(source))
        {
            return Ok(record.handle);
        }
        let handle = self.register_object(owner, source.kind)?;
        self.objects.get_mut(&handle.object).unwrap().source = Some(source);
        Ok(handle)
    }
    pub fn validate_handle(&self, handle: RuntimeHandle) -> RuntimeResult<()> {
        match handle {
            RuntimeHandle::Owner(owner) => {
                self.owner_context(owner)?;
            }
            RuntimeHandle::Instance(instance) => {
                self.instance(instance)?;
            }
            RuntimeHandle::Object(object) => {
                self.owner_context(object.owner)?;
                if self
                    .objects
                    .get(&object.object)
                    .is_none_or(|record| record.handle != object)
                {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::InvalidHandle,
                        "stale or foreign runtime object",
                    ));
                }
            }
            RuntimeHandle::PublicSlot(handle) => self.validate_public_slot(handle)?,
            RuntimeHandle::HostTask(_) => {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "host ticket is not an object capability",
                ));
            }
        }
        Ok(())
    }
    pub fn retire_object(&mut self, handle: RuntimeObjectHandle) -> RuntimeResult<()> {
        self.validate_handle(RuntimeHandle::Object(handle))?;
        self.objects.remove(&handle.object);
        Ok(())
    }
    pub fn register_instance(
        &mut self,
        owner: OwnerHandle,
        program: Arc<CompiledProgram>,
        overrides: BTreeMap<VariableId, Value>,
        host: &dyn HostDispatcher,
    ) -> RuntimeResult<InstanceHandle> {
        self.register_instance_with_bindings(owner, program, overrides, Default::default(), host)
    }
    pub fn register_instance_with_bindings(
        &mut self,
        owner: OwnerHandle,
        program: Arc<CompiledProgram>,
        overrides: BTreeMap<VariableId, Value>,
        mut bindings: BTreeMap<BindingId, Value>,
        host: &dyn HostDispatcher,
    ) -> RuntimeResult<InstanceHandle> {
        self.ensure_open()?;
        let (prepared, prepared_credit) = self.prepare_program_reserved(owner, program.clone())?;
        self.owners.get(self.run, owner)?;
        if self.instances.len() >= self.limits.instances {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "instance limit exceeded",
            ));
        }
        if program.bindings.len() > self.limits.bindings_per_instance
            || bindings.len() > self.limits.bindings_per_instance
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "binding count exceeded",
            ));
        }
        for spec in &program.required_specs {
            spec.validate()
                .map_err(|e| RuntimeError::new(RuntimeErrorKind::Protocol, e))?;
            if host.operation_spec(spec.operation).as_ref() != Some(spec) {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Host,
                    "required host operation specification mismatch",
                ));
            }
        }
        for (id, declaration) in &program.bindings {
            match declaration {
                CompiledBinding::Resource(resource) => {
                    self.validate_resource(*resource)?;
                    if let Some(value) = bindings.get(id)
                        && value != &Value::Resource(*resource)
                    {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::TypeMismatch,
                            "frozen resource binding cannot be substituted",
                        ));
                    }
                    bindings.insert(*id, Value::Resource(*resource));
                }
                CompiledBinding::Local(source) => {
                    if source.owner != program.owner {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidHandle,
                            "local binding belongs to another source",
                        ));
                    }
                    let Some(Value::Handle(RuntimeHandle::Object(value))) = bindings.get(id) else {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::NotReady,
                            "local binding has not been resolved during owner preparation",
                        ));
                    };
                    self.validate_handle(RuntimeHandle::Object(*value))?;
                    if self
                        .objects
                        .get(&value.object)
                        .is_none_or(|record| record.source != Some(*source))
                    {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidHandle,
                            "local binding has a different author target identity",
                        ));
                    }
                    if value.owner != owner || value.kind != source.kind {
                        return Err(RuntimeError::new(
                            RuntimeErrorKind::InvalidHandle,
                            "local binding has wrong owner or kind",
                        ));
                    }
                }
            }
        }
        if bindings.keys().any(|id| !program.bindings.contains_key(id)) {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "unknown binding override",
            ));
        }
        let handle = InstanceHandle {
            owner,
            instance: SystemIdGenerator.generate(),
            generation: 1,
        };
        let overrides = self.admit_program_map(owner, &program, overrides)?;
        let bindings = self.admit_program_map(owner, &program, bindings)?;
        let _initialization_credit = self.instance_initialization_credit(owner, &program)?;
        let mut instance = BehaviorInstance::new(
            handle,
            prepared,
            overrides,
            bindings,
            self.limits.variables_per_instance,
            self.limits.variable_bytes_per_instance,
        )?;
        instance.variables =
            self.admit_program_map(owner, &program, std::mem::take(&mut instance.variables))?;
        for value in instance.variables.values() {
            self.validate_value_for_program(owner, &program, value)?;
        }
        self.preflight_inherited_debug_policy(&instance.prepared)?;
        drop(prepared_credit);
        self.publish_prepared_instance(instance)
    }
    pub fn variable(&self, instance: InstanceHandle, id: VariableId) -> RuntimeResult<Value> {
        let record = self.instance(instance)?;
        let value = record.get(id)?;
        if record
            .program
            .variables
            .get(&id)
            .is_some_and(|(ty, _)| *ty == ValueType::Bytes)
            && value == Value::None
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "Bytes variable has not been initialized",
            ));
        }
        self.validate_value_for_instance(instance, &value)?;
        Ok(value)
    }

    /// Synchronously evaluate a zero-argument pure Blueprint export against an
    /// instance's current variables without mutating runtime state.
    pub fn eval_pure_function(
        &self,
        instance: InstanceHandle,
        export: blueprint_definition::ExportId,
        output: blueprint_definition::PortId,
    ) -> RuntimeResult<Value> {
        let record = self.instance(instance)?;
        struct PureReadOnlyHost<'a> {
            variables: &'a BTreeMap<VariableId, Value>,
        }
        impl blueprint::Host for PureReadOnlyHost<'_> {
            fn variable_get(
                &mut self,
                _: &blueprint::InvocationScope,
                variable: VariableId,
            ) -> Result<Value, String> {
                self.variables
                    .get(&variable)
                    .cloned()
                    .ok_or_else(|| format!("unknown variable {variable}"))
            }
            fn variable_set(
                &mut self,
                _: &blueprint::InvocationScope,
                _: VariableId,
                _: Value,
            ) -> Result<(), String> {
                Err("pure property binding cannot mutate variables".into())
            }
            fn self_value(
                &mut self,
                scope: &blueprint::InvocationScope,
            ) -> Result<Value, String> {
                Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
            }
            fn binding_get(
                &mut self,
                _: &blueprint::InvocationScope,
                _: blueprint_definition::BindingId,
            ) -> Result<Value, String> {
                Err("pure property binding cannot access host bindings".into())
            }
            fn operation_spec(
                &self,
                _: blueprint::HostOperation,
            ) -> Option<blueprint::HostOperationSpec> {
                None
            }
            fn state_epoch(&self, _: &blueprint::InvocationScope) -> u64 {
                0
            }
            fn query(
                &mut self,
                _: &blueprint::InvocationScope,
                _: &blueprint::EffectCallId,
                _: blueprint::HostOperation,
                _: blueprint::HostValues,
            ) -> Result<blueprint::HostValues, String> {
                Err("pure property binding cannot execute host queries".into())
            }
            fn command(
                &mut self,
                _: &blueprint::InvocationScope,
                _: &blueprint::EffectCallId,
                _: blueprint::HostOperation,
                _: blueprint::HostValues,
            ) -> Result<blueprint::HostValues, String> {
                Err("pure property binding cannot execute host commands".into())
            }
            fn begin_task(
                &mut self,
                _: &blueprint::InvocationScope,
                _: &blueprint::EffectCallId,
                _: blueprint::HostOperation,
                _: blueprint::HostValues,
            ) -> Result<blueprint::HostTaskHandle, String> {
                Err("pure property binding cannot execute host tasks".into())
            }
        }
        let mut ids = cell_id::SystemIdGenerator;
        let scope = blueprint::InvocationScope {
            run: record.handle.owner.run,
            owner: record.handle.owner,
            instance,
            invocation: ids.generate(),
            task: ids.generate(),
        };
        let mut host = PureReadOnlyHost {
            variables: &record.variables,
        };
        let mut vm = blueprint::ProgramInvocation::new_synchronous_prepared(
            record.prepared.clone(),
            blueprint::EntryKey::Function(export),
            scope,
            blueprint::NamedValues::new(),
            blueprint::ExecutionLimits {
                steps: 10_000,
                ..Default::default()
            },
        )
        .map_err(|e| RuntimeError::new(RuntimeErrorKind::Host, format!("{e:?}")))?;
        match vm.step(&mut host, 10_000).state {
            blueprint::InvocationState::Completed(outputs) => {
                let value = outputs.get(&output).cloned().ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::Host,
                        "pure property binding output port missing",
                    )
                })?;
                self.validate_value_for_instance(instance, &value)?;
                Ok(value)
            }
            blueprint::InvocationState::Faulted(f) => Err(RuntimeError::new(
                RuntimeErrorKind::Host,
                format!("pure property binding faulted: {f:?}"),
            )),
            other => Err(RuntimeError::new(
                RuntimeErrorKind::Host,
                format!("pure property binding did not complete synchronously: {other:?}"),
            )),
        }
    }
    pub fn set_variable(
        &mut self,
        instance: InstanceHandle,
        id: VariableId,
        value: Value,
    ) -> RuntimeResult<()> {
        let value = self.admit_single_value(instance, value)?;
        let record = self.instance(instance)?;
        self.validate_value_for_instance(instance, &value)?;
        let old = record.variables.get(&id).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "variable does not belong to this instance",
            )
        })?;
        let expected = &record.program.variables.get(&id).unwrap().0;
        let value = checked_value(expected, value)?;
        let new_bytes = self
            .live_bytes()
            .saturating_sub(value_bytes(old)?)
            .saturating_add(value_bytes(&value)?);
        if new_bytes > self.limits.live_bytes {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "session variable storage exceeded",
            ));
        }
        let epoch = self.next_query_epoch()?;
        let state_epoch = self.next_host_epoch(instance)?;
        epoch.checked_add(state_epoch).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "combined Host epoch exhausted")
        })?;
        self.instances.get_mut(&instance.instance).unwrap().set(
            id,
            value,
            self.limits.variable_bytes_per_instance,
        )?;
        self.query_epoch = epoch;
        Ok(())
    }
    /// Host adapters call this after externally changing state exposed by library
    /// queries, before the next VM slice. Library writes invalidate automatically.
    pub fn notify_library_query_changed(&mut self) -> RuntimeResult<()> {
        self.query_epoch = self.next_query_epoch()?;
        Ok(())
    }
    pub fn emit(
        &mut self,
        instance: InstanceHandle,
        event: EventId,
        values: NamedValues,
    ) -> RuntimeResult<u64> {
        let before = (
            self.events.events.len(),
            self.events.last_sequence,
            self.events.bytes,
        );
        let sequence = self.emit_local(instance, event, values.clone())?;
        if let Err(error) = self.forward_public_signal(instance, event, &values) {
            self.events.events.truncate(before.0);
            self.events.last_sequence = before.1;
            self.events.bytes = before.2;
            return Err(error);
        }
        Ok(sequence)
    }
    pub(crate) fn emit_local(
        &mut self,
        instance: InstanceHandle,
        event: EventId,
        values: NamedValues,
    ) -> RuntimeResult<u64> {
        self.ensure_open()?;
        if self.state == RunState::Paused && self.debug.stepping.is_none() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Paused,
                "business input is paused",
            ));
        }
        let record = self.instance(instance)?;
        if self.owners.get(self.run, instance.owner)?.state != OwnerState::Ready {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "owner is not mounted",
            ));
        }
        let schema = record.program.event_schemas.get(&event).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "event is not declared by target instance",
            )
        })?;
        validate_program_arguments(&record.program, schema, &values, self.value_limits())?;
        self.validate_values_for_owner(instance.owner, values.values())?;
        let values = self.admit_named_values(instance, values)?;
        self.events.enqueue(
            instance,
            event,
            values,
            crate::events::EventQueueLimits {
                count: self.limits.queued_events,
                event_bytes: self.limits.event_bytes,
                live_bytes: self
                    .limits
                    .live_bytes
                    .saturating_sub(self.live_bytes() - self.events.bytes),
            },
            None,
        )
    }
    pub fn pause(&mut self) -> RuntimeResult<()> {
        self.ensure_open()?;
        self.state = RunState::Paused;
        Ok(())
    }
    pub fn resume(&mut self) -> RuntimeResult<()> {
        self.ensure_open()?;
        if self.state != RunState::Paused {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "session is not paused",
            ));
        }
        if self.debug.installing.is_some() || !self.debug.permits.is_empty() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::NotReady,
                "exact debug installation is pending",
            ));
        }
        self.resume_parked_debug_calls()?;
        self.clear_debug_selection();
        self.state = RunState::Running;
        Ok(())
    }
    pub fn mark_source_stale(&mut self) {
        self.source_stale = true;
    }
    pub fn seal_external_sources(&mut self) {
        self.sources_sealed = true;
    }
    pub(crate) fn instance(&self, handle: InstanceHandle) -> RuntimeResult<&BehaviorInstance> {
        self.owner_context(handle.owner)?;
        self.instances
            .get(&handle.instance)
            .filter(|i| {
                i.handle == handle && (!i.faulted || self.cleanup_owner == Some(handle.owner))
            })
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "stale, faulted or foreign behavior instance",
                )
            })
    }
    pub(crate) fn owner_context(
        &self,
        owner: OwnerHandle,
    ) -> RuntimeResult<&crate::registry::OwnerRecord> {
        if self.cleanup_owner == Some(owner) {
            return self
                .owners
                .records
                .get(&owner.owner)
                .filter(|record| record.handle == owner && owner.run == self.run)
                .ok_or_else(|| {
                    RuntimeError::new(RuntimeErrorKind::InvalidHandle, "stale cleanup owner")
                });
        }
        self.owners.get(self.run, owner)
    }
    pub(crate) fn live_bytes(&self) -> usize {
        let ready_bytes = self
            .scheduler
            .ready
            .values()
            .flat_map(|queue| queue.iter())
            .map(|work| match &work.resume {
                Some(ResumePayload::Event { values, .. }) => {
                    crate::events::values_bytes(values).unwrap_or(usize::MAX)
                }
                Some(ResumePayload::HostTask {
                    result: Ok(values), ..
                })
                | Some(ResumePayload::LibraryTask {
                    result: Ok(values), ..
                }) => values
                    .iter()
                    .map(|(key, value)| {
                        key.len()
                            .saturating_add(value_bytes(value).unwrap_or(usize::MAX))
                    })
                    .fold(0usize, usize::saturating_add),
                Some(ResumePayload::HostTask {
                    result: Err(message),
                    ..
                }) => message.len(),
                Some(ResumePayload::LibraryTask {
                    result: Err(error), ..
                }) => error.retained_bytes(),
                _ => 0,
            })
            .fold(0usize, usize::saturating_add);
        let completed_bytes = self.scheduler.completed.payload_bytes();
        let bytes = self.bytes.stats();

        self.events
            .bytes
            .saturating_add(self.numeric_batches.bytes())
            .saturating_add(self.numeric_inflight_reservation)
            .saturating_add(self.library_types.bytes)
            .saturating_add(self.library_observations.bytes())
            .saturating_add(bytes.resident_bytes)
            .saturating_add(bytes.staging_bytes)
            .saturating_add(bytes.copy_bytes)
            .saturating_add(bytes.metadata_bytes)
            .saturating_add(self.prepared_index_bytes)
            .saturating_add(self.public_bytes())
            .saturating_add(self.service_bytes())
            .saturating_add(self.debug_bytes())
            .saturating_add(
                self.public_slots.slots.len() * std::mem::size_of::<RuntimePublicSlotHandle>(),
            )
            .saturating_add(
                self.public_slots.sources.len()
                    * std::mem::size_of::<(OwnerHandle, FrozenResourceRef)>(),
            )
            .saturating_add(
                self.diagnostics
                    .iter()
                    .map(|error| {
                        error.message.len().saturating_add(
                            error
                                .library_error
                                .as_deref()
                                .map_or(0, LibraryCallError::retained_bytes),
                        )
                    })
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(ready_bytes)
            .saturating_add(completed_bytes)
            .saturating_add(
                self.instances
                    .values()
                    .map(|i| {
                        i.variable_bytes
                            .saturating_add(i.snapshots.values().map(|s| s.bytes()).sum::<usize>())
                            .saturating_add(i.plan_bytes)
                            .saturating_add(BehaviorInstance::flow_state_bytes(i.flow_states.len()))
                            .saturating_add(
                                i.bindings
                                    .values()
                                    .map(|v| value_bytes(v).unwrap_or(usize::MAX))
                                    .fold(0usize, usize::saturating_add),
                            )
                    })
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(
                self.scheduler
                    .tasks
                    .values()
                    .map(|task| task.vm.retained_bytes())
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(
                self.objects
                    .len()
                    .saturating_mul(std::mem::size_of::<RuntimeObjectHandle>()),
            )
    }
    pub(crate) fn ensure_open(&self) -> RuntimeResult<()> {
        if matches!(
            self.state,
            RunState::Stopped | RunState::Completed | RunState::Faulted
        ) {
            Err(RuntimeError::new(
                RuntimeErrorKind::Stopped,
                "run is not active",
            ))
        } else {
            Ok(())
        }
    }
    /// Record an adapter error for an exact live behavior instance without scheduling work.
    /// The bounded observation is runtime data; this grants no author or execution capability.
    pub fn report_host_failure(
        &mut self,
        instance: InstanceHandle,
        message: impl Into<String>,
    ) -> RuntimeResult<()> {
        self.validate_handle(RuntimeHandle::Instance(instance))?;
        self.diagnose(RuntimeError::host_failure(message));
        Ok(())
    }

    pub(crate) fn diagnose(&mut self, mut error: RuntimeError) {
        if let Some(library) = &mut error.library_error {
            let mut end = library
                .message
                .len()
                .min(self.limits.diagnostic_message_bytes);
            while !library.message.is_char_boundary(end) {
                end -= 1;
            }
            library.message.truncate(end);
        }
        if error.message.len() > self.limits.diagnostic_message_bytes {
            let mut end = self.limits.diagnostic_message_bytes;
            while !error.message.is_char_boundary(end) {
                end -= 1;
            }
            error.message.truncate(end);
        }
        if self.diagnostics.len() == self.limits.diagnostics {
            self.diagnostics.pop_front();
        }
        self.diagnostics.push_back(error);
        self.diagnostics_total = self.diagnostics_total.saturating_add(1);
    }
}
pub(crate) fn validate_arguments(schema: &[EntryPort], values: &NamedValues) -> RuntimeResult<()> {
    if values.len() != schema.len() {
        return Err(RuntimeError::new(
            RuntimeErrorKind::TypeMismatch,
            "event or entry parameter count mismatch",
        ));
    }
    for port in schema {
        let value = values.get(&port.id).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::TypeMismatch, "entry parameter missing")
        })?;
        checked_value(&port.ty, value.clone())?;
    }
    Ok(())
}

/// Receiver-owned nominal declarations are authoritative, not the table used by the sender factory.
pub(crate) fn validate_program_arguments(
    program: &CompiledProgram,
    schema: &[EntryPort],
    values: &NamedValues,
    limits: ValueVisitLimits,
) -> RuntimeResult<()> {
    validate_arguments(schema, values)?;
    for port in schema {
        if matches!(port.ty, ValueType::Typed(_)) {
            validate_typed_value(&program.types, &port.ty, &values[&port.id], limits)
                .map_err(|message| RuntimeError::new(RuntimeErrorKind::TypeMismatch, message))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;

    #[test]
    fn identical_diagnostics_have_distinct_total_positions_after_eviction() {
        let mut session = RunSession::new(
            RunLimits {
                diagnostics: 2,
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();
        for total in 1..=7 {
            session.diagnose(RuntimeError::host_failure("same error"));
            let observation = session.observe();
            assert_eq!(observation.diagnostics_total, total);
            assert_eq!(observation.diagnostics.len(), (total as usize).min(2));
            assert!(
                observation
                    .diagnostics
                    .iter()
                    .all(|error| error.message == "same error")
            );
        }
    }

    #[test]
    fn foreign_host_failure_is_rejected_without_creating_diagnostic_data() {
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        let mut other = RunSession::new(Default::default(), Default::default()).unwrap();
        let owner = other.create_owner(OwnerKind::Application, None).unwrap();
        let instance = InstanceHandle {
            owner,
            instance: SystemIdGenerator.generate(),
            generation: 1,
        };
        assert!(
            session
                .report_host_failure(instance, "not this run")
                .is_err()
        );
        assert_eq!(session.observe().diagnostics_total, 0);
        assert!(session.observe().diagnostics.is_empty());
    }
}
