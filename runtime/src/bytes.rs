//! Runtime owns the issuing authority. Guests retain opaque execution pins and
//! unpublished stages; only the existing suspended-ticket/FIFO gate publishes.
use crate::*;
use blueprint::*;
use blueprint_definition::{
    PortId,
    function_library::{ScalarConstraints, ScalarType},
};
use std::collections::BTreeMap;

pub(crate) fn bytes_error(error: impl std::fmt::Display) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::Budget, error.to_string())
}
pub(crate) struct LibraryBytesInputs {
    pub scope: InvocationScope,
    pub pins: BTreeMap<PortId, BytesReadPin>,
    pub _control: BytesCopyReservation,
}
/// This permit can only be obtained for a real suspended library task. Its input
/// pins were captured from the VM dispatch, rather than supplied by the caller.
/// Drop rolls back all unpublished output buffers. Cancellation revokes logical
/// access immediately; pins retain actual bytes until execution drops the permit.
pub struct LibraryTaskBytesPermit {
    scope: InvocationScope,
    ticket: HostTaskHandle,
    binding: CompiledLibraryCall,
    inputs: BTreeMap<PortId, BytesReadPin>,
    ports: Vec<PortId>,
    stages: Vec<BytesStaging>,
    outputs: Option<HostValues>,
    stage_keys: Vec<String>,
    _control: BytesCopyReservation,
    outputs_control: Option<BytesCopyReservation>,
    consumed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryTaskBytesCompletion {
    Accepted,
    /// The same bounded, frozen candidate remains owned by the permit. Retry
    /// delivery after capacity is released; do not execute the guest again.
    RetryableNotAccepted,
}
impl LibraryTaskBytesPermit {
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
    pub fn ticket(&self) -> HostTaskHandle {
        self.ticket
    }
    pub fn inputs(&self) -> &BTreeMap<PortId, BytesReadPin> {
        &self.inputs
    }
    pub fn write_output(&mut self, port: PortId, bytes: &[u8]) -> RuntimeResult<()> {
        if self.outputs.is_some() || self.consumed {
            return Err(protocol("output candidate is frozen"));
        }
        let index = self
            .ports
            .iter()
            .position(|id| *id == port)
            .ok_or_else(|| protocol("unknown staging output"))?;
        self.stages[index].write(bytes).map_err(bytes_error)
    }
    pub fn seal_output(&mut self, port: PortId) -> RuntimeResult<()> {
        if self.outputs.is_some() || self.consumed {
            return Err(protocol("output candidate is frozen"));
        }
        let index = self
            .ports
            .iter()
            .position(|id| *id == port)
            .ok_or_else(|| protocol("unknown staging output"))?;
        self.stages[index].seal().map_err(bytes_error)
    }
    fn discard(&mut self) {
        self.stages.clear();
        self.ports.clear();
        self.outputs = None;
        self.outputs_control = None;
        self.stage_keys.clear();
        self.consumed = true;
    }
}
fn protocol(message: &str) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::Protocol, message)
}
impl RunSession {
    pub(crate) fn bytes_budget_live(&self) -> usize {
        self.live_bytes().saturating_add(
            self.inflight_allocation
                .filter(|(scope, _)| !self.scheduler.tasks.contains_key(&scope.task))
                .map_or(0, |(_, bytes)| bytes),
        )
    }
    pub fn bytes_observation(&self) -> BytesStats {
        self.bytes.stats()
    }
    /// Scoped input issuance; owner allocation identity is validated by this
    /// session's private issuer. No public Runtime lease constructor exists.
    pub fn bytes_input(&mut self, owner: OwnerHandle, input: &[u8]) -> RuntimeResult<BytesLease> {
        self.ensure_open()?;
        self.owner_context(owner)?;
        if self
            .bytes_budget_live()
            .checked_add(input.len().saturating_mul(2).saturating_add(192))
            .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(bytes_error("runtime Bytes input exceeds session budget"));
        }
        self.bytes.input(owner, input).map_err(bytes_error)
    }
    pub fn pin_bytes(
        &mut self,
        owner: OwnerHandle,
        lease: &BytesLease,
    ) -> RuntimeResult<BytesReadPin> {
        self.ensure_open()?;
        self.owner_context(owner)?;
        if self
            .bytes_budget_live()
            .checked_add(32)
            .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(bytes_error("Bytes pin metadata exceeds session budget"));
        }
        self.bytes
            .pin(owner, lease)
            .map_err(|error| RuntimeError::new(RuntimeErrorKind::InvalidHandle, error.to_string()))
    }
    /// Reserve an actual transient copy/control allocation before allocating it.
    /// The guard remains charged even after logical cancellation until dropped.
    pub fn reserve_bytes_copy(
        &mut self,
        owner: OwnerHandle,
        bytes: usize,
    ) -> RuntimeResult<BytesCopyReservation> {
        self.ensure_open()?;
        self.owner_context(owner)?;
        if self
            .bytes_budget_live()
            .checked_add(bytes.saturating_add(64))
            .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(bytes_error(
                "Bytes copy/control allocation exceeds session budget",
            ));
        }
        self.bytes.reserve_copy(bytes).map_err(bytes_error)
    }
    pub(crate) fn pin_library_bytes_inputs(
        &mut self,
        scope: &InvocationScope,
        inputs: &NamedValues,
    ) -> RuntimeResult<LibraryBytesInputs> {
        let count = inputs
            .values()
            .filter(|value| matches!(value, Value::Bytes(_)))
            .count();
        let control = self.reserve_bytes_copy(
            scope.owner,
            std::mem::size_of::<LibraryBytesInputs>().saturating_add(count * 96 + 64),
        )?;
        let mut pins = BTreeMap::new();
        for (port, value) in inputs {
            if let Value::Bytes(lease) = value {
                pins.insert(*port, self.pin_bytes(scope.owner, lease)?);
            }
        }
        Ok(LibraryBytesInputs {
            scope: *scope,
            pins,
            _control: control,
        })
    }
    pub fn prepare_library_task_bytes(
        &mut self,
        ticket: HostTaskHandle,
    ) -> RuntimeResult<LibraryTaskBytesPermit> {
        let scope = self.completion_scope(ticket, true)?;
        let binding = self.scheduler.tasks[&scope.task]
            .vm
            .suspended_library_call()
            .unwrap();
        let input = self.library_bytes_inputs.get(&ticket).ok_or_else(|| {
            protocol("execution permit already claimed or not issued by runtime dispatch")
        })?;
        if input.scope != scope {
            return Err(protocol("execution permit differs from suspended scope"));
        }
        let control_bytes = std::mem::size_of::<LibraryTaskBytesPermit>()
            .saturating_add(binding.retained_bytes())
            .saturating_add(binding.outputs().len().saturating_mul(
                std::mem::size_of::<BytesStaging>() + std::mem::size_of::<PortId>() + 160,
            ))
            .saturating_add(input.pins.len().saturating_mul(96));
        let count = binding.outputs().len();
        let control = self.reserve_bytes_copy(scope.owner, control_bytes)?;
        let binding = self.scheduler.tasks[&scope.task]
            .vm
            .suspended_library_call()
            .unwrap()
            .clone();
        let input = self.library_bytes_inputs.remove(&ticket).unwrap();
        Ok(LibraryTaskBytesPermit {
            scope,
            ticket,
            binding,
            inputs: input.pins,
            ports: Vec::with_capacity(count),
            stages: Vec::with_capacity(count),
            outputs: None,
            stage_keys: Vec::with_capacity(count),
            _control: control,
            outputs_control: None,
            consumed: false,
        })
    }
    fn validate_bytes_permit(&self, permit: &LibraryTaskBytesPermit) -> RuntimeResult<()> {
        if permit.consumed {
            return Err(protocol("execution permit already consumed"));
        }
        self.instance(permit.scope.instance)?;
        let task = self
            .scheduler
            .host_tickets
            .get(&permit.ticket)
            .and_then(|id| self.scheduler.tasks.get(id))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidHandle,
                    "late, consumed or cancelled Bytes task",
                )
            })?;
        if task.scope != permit.scope || task.vm.suspended_library_call() != Some(&permit.binding) {
            return Err(protocol("Bytes permit differs from frozen suspended task"));
        }
        Ok(())
    }
    pub fn reserve_library_task_output(
        &mut self,
        permit: &mut LibraryTaskBytesPermit,
        port: PortId,
        capacity: usize,
    ) -> RuntimeResult<()> {
        self.validate_bytes_permit(permit)?;
        if permit.outputs.is_some() || permit.ports.contains(&port) {
            return Err(protocol("output candidate is frozen or repeated"));
        }
        let spec = permit
            .binding
            .outputs()
            .get(&port)
            .ok_or_else(|| protocol("unknown output PortId"))?;
        if spec.value_type != ScalarType::Bytes {
            return Err(protocol("staging output requires Bytes port"));
        }
        let limit = match spec.constraints {
            ScalarConstraints::Bytes { max_bytes } => max_bytes as usize,
            _ => 8 * 1024 * 1024,
        };
        if capacity > limit {
            return Err(bytes_error("staging output exceeds frozen port bound"));
        }
        if self
            .bytes_budget_live()
            .checked_add(capacity.saturating_add(128))
            .is_none_or(|n| n > self.limits.live_bytes)
        {
            return Err(bytes_error("staging output exceeds session budget"));
        }
        let stage = self
            .bytes
            .reserve_staging(permit.scope.owner, capacity)
            .map_err(bytes_error)?;
        permit.ports.push(port);
        permit.stages.push(stage);
        Ok(())
    }
    /// Freeze every scalar/alias and new-buffer output as one candidate. There is
    /// no replacement API, so queue backpressure cannot change a computed result.
    pub fn seal_library_task_outputs(
        &mut self,
        permit: &mut LibraryTaskBytesPermit,
        outputs: NamedValues,
    ) -> RuntimeResult<()> {
        if let Err(error) = self.validate_bytes_permit(permit) {
            permit.discard();
            return Err(error);
        }
        if permit.outputs.is_some() {
            return Err(protocol("output candidate already frozen"));
        }
        let payload = match crate::events::values_bytes(&outputs) {
            Ok(payload) => payload,
            Err(error) => {
                permit.discard();
                return Err(error);
            }
        };
        let reservation =
            match self.reserve_bytes_copy(permit.scope.owner, payload.saturating_mul(2)) {
                Ok(reservation) => reservation,
                Err(error) => {
                    permit.discard();
                    return Err(error);
                }
            };
        let checked = (|| {
            let ports = permit.binding.outputs();
            if outputs.len() + permit.ports.len() != ports.len()
                || outputs
                    .keys()
                    .any(|id| !ports.contains_key(id) || permit.ports.contains(id))
            {
                return Err(protocol("candidate output set differs from frozen ports"));
            }
            let mut logical = 0usize;
            for (index, port) in permit.ports.iter().enumerate() {
                let stage = &permit.stages[index];
                if !stage.is_sealed() {
                    return Err(protocol("output staging is unsealed"));
                }
                logical = logical
                    .checked_add(stage.len())
                    .ok_or_else(|| bytes_error("Bytes logical overflow"))?;
                if let ScalarConstraints::Bytes { max_bytes } = ports[port].constraints
                    && stage.len() > max_bytes as usize
                {
                    return Err(bytes_error("Bytes output length exceeds port bound"));
                }
            }
            let mut normalized = NamedValues::new();
            for (port, value) in outputs {
                self.validate_value_for_owner(permit.scope.owner, &value)?;
                let spec = &ports[&port];
                let value = if let Value::Bytes(lease) = value {
                    if spec.value_type != ScalarType::Bytes {
                        return Err(protocol("Bytes value targets scalar output"));
                    }
                    logical = logical
                        .checked_add(lease.len())
                        .ok_or_else(|| bytes_error("Bytes logical overflow"))?;
                    if let ScalarConstraints::Bytes { max_bytes } = spec.constraints
                        && lease.len() > max_bytes as usize
                    {
                        return Err(bytes_error("Bytes alias exceeds port bound"));
                    }
                    Value::Bytes(lease)
                } else {
                    if spec.value_type == ScalarType::Bytes {
                        return Err(protocol("Bytes output requires a buffer"));
                    }
                    let scalar = scalar_from_value(value).map_err(|e| protocol(&e.to_string()))?;
                    value_from_scalar(
                        spec.constraints
                            .validate_value(spec.value_type, &scalar)
                            .map_err(|e| protocol(&e.to_string()))?,
                    )
                };
                normalized.insert(port, value);
            }
            if logical > 16 * 1024 * 1024 {
                return Err(bytes_error(
                    "Bytes output logical aggregate exceeds ceiling",
                ));
            }
            self.bytes
                .validate_staging_batch(permit.scope.owner, &permit.stages)
                .map_err(bytes_error)?;
            Ok(normalized)
        })();
        match checked {
            Ok(outputs) => {
                permit.outputs_control = Some(reservation);
                let mut host_outputs: HostValues = outputs
                    .into_iter()
                    .map(|(port, value)| (port.to_string(), value))
                    .collect();
                for port in &permit.ports {
                    let key = port.to_string();
                    host_outputs.insert(key.clone(), Value::None);
                    permit.stage_keys.push(key);
                }
                permit.outputs = Some(host_outputs);
                Ok(())
            }
            Err(error) => {
                permit.discard();
                Err(error)
            }
        }
    }
    pub fn complete_staged_library_task(
        &mut self,
        permit: &mut LibraryTaskBytesPermit,
    ) -> RuntimeResult<LibraryTaskBytesCompletion> {
        let checked: RuntimeResult<()> = (|| {
            self.validate_bytes_permit(permit)?;
            let values = permit
                .outputs
                .as_ref()
                .ok_or_else(|| protocol("complete output candidate must be frozen"))?;
            let bytes = values.iter().try_fold(0usize, |sum, (port, value)| {
                sum.checked_add(port.len() + crate::events::value_bytes(value)?)
                    .ok_or_else(|| bytes_error("completion control overflow"))
            })?;
            for value in values.values() {
                self.validate_value_for_owner(permit.scope.owner, value)?;
            }
            self.bytes
                .validate_staging_batch(permit.scope.owner, &permit.stages)
                .map_err(bytes_error)?;
            self.completion_preflight(permit.ticket, bytes, true)?;
            Ok(())
        })();
        if let Err(error) = checked {
            if error.kind == RuntimeErrorKind::Budget
                && error.message == "host completion queue full"
            {
                return Ok(LibraryTaskBytesCompletion::RetryableNotAccepted);
            }
            permit.discard();
            return Err(error);
        }
        // All scheduler lookups, schema, scope and capacity checks precede the
        // atomic store transfer. The transfer itself fails without mutation.
        let leases = match self
            .bytes
            .transfer_batch(permit.scope.owner, &mut permit.stages)
        {
            Ok(leases) => leases,
            Err(error) => {
                permit.discard();
                return Err(bytes_error(error));
            }
        };
        let mut values = permit.outputs.take().unwrap();
        for (key, lease) in permit.stage_keys.iter().zip(leases) {
            *values.get_mut(key).expect("precreated exact output slot") = Value::Bytes(lease);
        }
        self.commit_completion(permit.ticket, permit.scope, Ok(values), None, true);
        permit.consumed = true;
        Ok(LibraryTaskBytesCompletion::Accepted)
    }
}
