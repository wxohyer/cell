//! Runtime-owned captured inputs and staged completion for an actual typed task.
//! No issuer, source table or ticket may be supplied by an external algorithm.
use crate::*;
use blueprint::*;
use blueprint_definition::{
    AuthorValue,
    function_library::{ImplementationRef, TYPED_WASM_PROFILE},
};
use std::collections::BTreeMap;
pub(crate) struct LibraryTypedInputs {
    pub scope: InvocationScope,
    pub values: BTreeMap<String, AuthorValue>,
    pub parameters: BTreeMap<String, AuthorValue>,
    pub _credit: BytesCopyReservation,
}
pub struct LibraryTaskTypedPermit {
    scope: InvocationScope,
    ticket: HostTaskHandle,
    binding: CompiledLibraryCall,
    inputs: Option<(BTreeMap<String, AuthorValue>, BTreeMap<String, AuthorValue>)>,
    result: Option<Result<HostValues, LibraryCallError>>,
    _input_credit: BytesCopyReservation,
    _control: BytesCopyReservation,
    result_credit: Option<BytesCopyReservation>,
    consumed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryTaskTypedCompletion {
    Accepted,
    RetryableNotAccepted,
}
impl LibraryTaskTypedPermit {
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
    pub fn ticket(&self) -> HostTaskHandle {
        self.ticket
    }
    pub fn binding(&self) -> &CompiledLibraryCall {
        &self.binding
    }
    pub fn is_staged(&self) -> bool {
        self.result.is_some() && !self.consumed
    }
}
fn protocol(s: &str) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::Protocol, s)
}
fn projection_failure(e: LibraryCallError) -> RuntimeError {
    RuntimeError::new(
        if e.kind == LibraryCallErrorKind::Budget {
            RuntimeErrorKind::Budget
        } else {
            RuntimeErrorKind::Protocol
        },
        e.to_string(),
    )
}
impl RunSession {
    pub(crate) fn capture_library_typed_inputs(
        &mut self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
        values: &NamedValues,
    ) -> RuntimeResult<LibraryTypedInputs> {
        let program = self.instance(scope.instance)?.program.clone();
        for ty in binding
            .inputs()
            .keys()
            .filter_map(|id| binding.input_value_type(id))
            .chain(
                binding
                    .parameters()
                    .keys()
                    .filter_map(|id| binding.parameter_value_type(id)),
            )
        {
            if let ValueType::Typed(key) = ty {
                // Compiled metadata is compared by full Source identity. Only
                // actual receiving values require physical canonical backing.
                let (canonical, _) = program.types.get_key_value(key).ok_or_else(|| {
                    protocol("typed argument type missing from actual Program table")
                })?;
                self.library_types
                    .validate_receiver_source(canonical, &program.types)?;
            }
        }
        let cost = binding
            .preflight_task_projection(&program.types, values, Default::default())
            .map_err(projection_failure)?;
        let credit = self.reserve_bytes_copy(
            scope.owner,
            cost.bytes
                .saturating_add(std::mem::size_of::<LibraryTypedInputs>()),
        )?;
        let (values, parameters) = binding
            .project_task_arguments(&program.types, values, Default::default())
            .map_err(projection_failure)?;
        Ok(LibraryTypedInputs {
            scope: *scope,
            values,
            parameters,
            _credit: credit,
        })
    }
    pub fn prepare_library_task_typed(
        &mut self,
        ticket: HostTaskHandle,
    ) -> RuntimeResult<LibraryTaskTypedPermit> {
        let scope = self.completion_scope(ticket, true)?;
        let binding = self.scheduler.tasks[&scope.task]
            .vm
            .suspended_library_call()
            .expect("library scope");
        if !matches!(&binding.reference().implementation,ImplementationRef::Wasm {profile,..} if profile==TYPED_WASM_PROFILE)
        {
            return Err(protocol("typed permit requires the actual typed profile"));
        }
        let input = self
            .library_typed_inputs
            .get(&ticket)
            .ok_or_else(|| protocol("typed inputs not captured by Runtime or already claimed"))?;
        if input.scope != scope {
            return Err(protocol(
                "typed captured scope differs from actual suspended task",
            ));
        }
        let bytes =
            std::mem::size_of::<LibraryTaskTypedPermit>().saturating_add(binding.retained_bytes());
        let control = self.reserve_bytes_copy(scope.owner, bytes)?;
        let binding = self.scheduler.tasks[&scope.task]
            .vm
            .suspended_library_call()
            .expect("library scope")
            .clone();
        let input = self
            .library_typed_inputs
            .remove(&ticket)
            .expect("checked capture");
        Ok(LibraryTaskTypedPermit {
            scope,
            ticket,
            binding,
            inputs: Some((input.values, input.parameters)),
            result: None,
            _input_credit: input._credit,
            _control: control,
            result_credit: None,
            consumed: false,
        })
    }
    fn validate_typed_permit(&self, permit: &LibraryTaskTypedPermit) -> RuntimeResult<()> {
        if permit.consumed {
            return Err(protocol("typed permit already consumed"));
        }
        let scope = self.completion_scope(permit.ticket, true)?;
        let task = &self.scheduler.tasks[&scope.task];
        if scope != permit.scope || task.vm.suspended_library_call() != Some(&permit.binding) {
            return Err(protocol(
                "typed permit differs from actual suspended scope/binding",
            ));
        }
        Ok(())
    }
    fn validate_typed_output_source(&self, permit: &LibraryTaskTypedPermit) -> RuntimeResult<()> {
        let scope = permit.scope;
        let program = &self.instance(scope.instance)?.program;
        for id in permit.binding.outputs().keys() {
            if let Some(ValueType::Typed(key)) = permit.binding.output_value_type(id) {
                // Compiled metadata is compared by full Source identity. Only
                // actual receiving values require physical canonical backing.
                let (canonical, _) = program.types.get_key_value(key).ok_or_else(|| {
                    protocol("typed argument type missing from actual Program table")
                })?;
                self.library_types
                    .validate_receiver_source(canonical, &program.types)?;
            }
        }
        Ok(())
    }
    /// Claim captured input once, rechecking the actual ticket after cancellation.
    pub fn take_library_task_typed_inputs(
        &mut self,
        permit: &mut LibraryTaskTypedPermit,
    ) -> RuntimeResult<BTreeMap<String, AuthorValue>> {
        self.take_library_task_typed_arguments(permit)
            .map(|(inputs, _)| inputs)
    }
    /// Once-only move of Runtime-captured inputs and parameters; no host-supplied
    /// candidate can replace either half of the original suspended call.
    pub fn take_library_task_typed_arguments(
        &mut self,
        permit: &mut LibraryTaskTypedPermit,
    ) -> RuntimeResult<(BTreeMap<String, AuthorValue>, BTreeMap<String, AuthorValue>)> {
        self.validate_typed_permit(permit)?;
        let program = &self.instance(permit.scope.instance)?.program;
        for ty in permit
            .binding
            .inputs()
            .keys()
            .filter_map(|id| permit.binding.input_value_type(id))
            .chain(
                permit
                    .binding
                    .parameters()
                    .keys()
                    .filter_map(|id| permit.binding.parameter_value_type(id)),
            )
        {
            if let ValueType::Typed(key) = ty {
                let (canonical, _) = program.types.get_key_value(key).ok_or_else(|| {
                    protocol("typed argument type missing from actual Program table")
                })?;
                self.library_types
                    .validate_receiver_source(canonical, &program.types)?;
            }
        }
        permit
            .inputs
            .take()
            .ok_or_else(|| protocol("typed arguments already claimed"))
    }
    /// Clone/project only after the full tuple and copy credit are admitted. The
    /// same staged value survives FIFO backpressure; the algorithm is not rerun.
    pub fn stage_library_task_typed_outputs(
        &mut self,
        permit: &mut LibraryTaskTypedPermit,
        values: &BTreeMap<String, AuthorValue>,
    ) -> RuntimeResult<()> {
        self.validate_typed_permit(permit)?;
        self.validate_typed_output_source(permit)?;
        if permit.result.is_some() {
            return Err(protocol("typed candidate already frozen"));
        }
        let program = self.instance(permit.scope.instance)?.program.clone();
        let cost = permit
            .binding
            .preflight_output_projection(&program.types, values, Default::default())
            .map_err(projection_failure)?;
        let bytes = cost
            .bytes
            .saturating_mul(2)
            .saturating_add(cost.temporary_bytes)
            .saturating_add(permit.binding.outputs().len() * 128);
        let credit = self.reserve_bytes_copy(permit.scope.owner, bytes)?;
        let values = permit
            .binding
            .project_outputs(&program.types, values, Default::default())
            .map_err(projection_failure)?;
        let values = permit
            .binding
            .validate_outputs_in(&program.types, values, self.execution_limits.value_bytes)
            .map_err(projection_failure)?;
        // Owner/source validity is checked now and again at final admission.
        for value in values.values() {
            self.validate_value_for_instance(permit.scope.instance, value)?;
        }
        let logical = values
            .iter()
            .try_fold(0usize, |bytes, (_, v)| {
                bytes.checked_add(crate::events::value_bytes(v).ok()?)
            })
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "typed output size overflow")
            })?
            .saturating_add(values.len() * 64);
        if logical > self.limits.event_bytes {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "typed output exceeds absolute completion payload limit",
            ));
        }
        permit.result = Some(Ok(values
            .into_iter()
            .map(|(id, v)| (id.to_string(), v))
            .collect()));
        permit.result_credit = Some(credit);
        Ok(())
    }
    pub fn stage_library_task_typed_error(
        &mut self,
        permit: &mut LibraryTaskTypedPermit,
        error: LibraryCallError,
    ) -> RuntimeResult<()> {
        self.validate_typed_permit(permit)?;
        if permit.result.is_some() {
            return Err(protocol("typed candidate already frozen"));
        }
        let source = self.scheduler.tasks[&permit.scope.task]
            .vm
            .source_location();
        let credit = self.reserve_bytes_copy(
            permit.scope.owner,
            error
                .retained_bytes()
                .saturating_add(permit.binding.retained_bytes()),
        )?;
        permit.result = Some(Err(error.attributed(&permit.binding, source)));
        permit.result_credit = Some(credit);
        Ok(())
    }
    pub fn complete_staged_library_task_typed(
        &mut self,
        permit: &mut LibraryTaskTypedPermit,
    ) -> RuntimeResult<LibraryTaskTypedCompletion> {
        self.validate_typed_permit(permit)?;
        let bytes = match permit
            .result
            .as_ref()
            .ok_or_else(|| protocol("typed candidate not staged"))?
        {
            Ok(values) => values
                .iter()
                .try_fold(0usize, |bytes, (key, v)| {
                    bytes
                        .checked_add(key.len())
                        .and_then(|n| n.checked_add(crate::events::value_bytes(v).ok()?))
                })
                .ok_or_else(|| {
                    RuntimeError::new(RuntimeErrorKind::Budget, "typed completion size overflow")
                })?,
            Err(e) => e.message.len().saturating_add(e.retained_bytes()),
        };
        let scope = match self.completion_preflight(permit.ticket, bytes, true) {
            Ok(scope) => scope,
            Err(error) if error.kind == RuntimeErrorKind::Budget => {
                return Ok(LibraryTaskTypedCompletion::RetryableNotAccepted);
            }
            Err(error) => return Err(error),
        };
        // Admission can still reject but never consumes the ticket/candidate until all
        // checks pass. A canonical staged tuple is copied only after FIFO capacity.
        let result = match permit.result.as_ref().unwrap() {
            Ok(values) => Ok(self.admit_host_values(scope.instance, values.clone())?),
            Err(e) => Err(e.clone()),
        };
        let (values, error) = match result {
            Ok(v) => (Ok(v), None),
            Err(e) => (Err(e.to_string()), Some(e)),
        };
        self.commit_completion(permit.ticket, scope, values, error, true);
        permit.result = None;
        permit.result_credit = None;
        permit.inputs = None;
        permit.consumed = true;
        Ok(LibraryTaskTypedCompletion::Accepted)
    }
}
