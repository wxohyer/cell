use crate::*;
use blueprint::*;
use blueprint_definition::{BindingId, EventId, VariableId};

pub(crate) struct RuntimeHost<'a> {
    pub session: &'a mut RunSession,
    pub dispatcher: &'a mut dyn HostDispatcher,
}
impl RuntimeHost<'_> {
    /// Nullable variables are author/runtime state. Device operations require actual references.
    fn typed_references(values: &HostValues, ports: &[HostParameter]) -> Result<(), String> {
        for port in ports {
            match (&port.ty, values.get(&port.name)) {
                (ValueType::Handle, Some(Value::Handle(_)))
                | (ValueType::Resource, Some(Value::Resource(_))) => {}
                (ValueType::Handle | ValueType::Resource, _) => {
                    return Err(
                        "host reference parameter must be a real typed handle or frozen resource"
                            .into(),
                    );
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn scope(&self, scope: &InvocationScope) -> Result<(), String> {
        scope.validate()?;
        if scope.run != self.session.run {
            return Err("foreign run scope".into());
        }
        if self.session.state == RunState::Paused
            && self.session.cleanup_owner.is_none()
            && self.session.debug.stepping != Some(*scope)
            && !self
                .session
                .debug
                .installing
                .as_ref()
                .is_some_and(|install| install.identity.scope == *scope)
        {
            return Err("paused Host access requires the exact selected invocation permit".into());
        }
        self.session
            .instance(scope.instance)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn values(&self, scope: &InvocationScope, values: &HostValues) -> Result<(), String> {
        for value in values.values() {
            self.session
                .validate_value_for_instance(scope.instance, value)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    fn parameters(
        &self,
        scope: &InvocationScope,
        values: &HostValues,
        ports: &[HostParameter],
    ) -> Result<(), String> {
        Self::typed_references(values, ports)?;
        let record = self
            .session
            .instance(scope.instance)
            .map_err(|error| error.to_string())?;
        for port in ports {
            if matches!(port.ty, ValueType::Typed(_)) {
                let value = values
                    .get(&port.name)
                    .ok_or_else(|| "typed Host parameter is missing".to_owned())?;
                validate_typed_value(
                    &record.program.types,
                    &port.ty,
                    value,
                    self.session.value_limits(),
                )?;
            }
        }
        Ok(())
    }
    fn private_targets(&self, scope: &InvocationScope, values: &HostValues) -> Result<(), String> {
        for value in values.values() {
            self.session
                .validate_private_targets(scope, value)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn spec(&self, op: HostOperation) -> Result<HostOperationSpec, String> {
        self.dispatcher
            .operation_spec(op)
            .ok_or_else(|| "host operation is unavailable".into())
    }
}
impl Host for RuntimeHost<'_> {
    fn flow_state(
        &mut self,
        scope: &InvocationScope,
        graph: blueprint_definition::GraphId,
        node: &str,
    ) -> Result<Option<&mut FlowNodeState>, String> {
        use crate::instance::BehaviorInstance;
        self.scope(scope)?;
        let instance = self
            .session
            .instance(scope.instance)
            .map_err(|e| e.to_string())?;
        let index = instance
            .prepared
            .node_index(graph, node)
            .ok_or("unknown flow node")?;
        let key = (graph, index);
        if !instance.flow_states.contains_key(&key) {
            let len = instance.flow_states.len();
            let growth = BehaviorInstance::flow_state_bytes(len + 1)
                - BehaviorInstance::flow_state_bytes(len);
            if self.session.bytes_budget_live().saturating_add(growth)
                > self.session.limits.live_bytes
            {
                return Err("session flow state storage exceeded".into());
            }
        }
        let instance = self
            .session
            .instances
            .get_mut(&scope.instance.instance)
            .ok_or("unknown behavior instance")?;
        Ok(Some(instance.flow_states.entry(key).or_default()))
    }

    fn validate_local_value(
        &mut self,
        scope: &InvocationScope,
        value: &Value,
    ) -> Result<(), String> {
        self.scope(scope)?;
        self.session
            .validate_value_for_instance(scope.instance, value)
            .map_err(|e| e.to_string())?;
        self.session
            .validate_private_targets(scope, value)
            .map_err(|e| e.to_string())
    }

    fn debug_install_identity(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> Result<Option<DebugInstallIdentity>, String> {
        if self.session.debug.stepping != Some(*scope) {
            return Ok(None);
        }
        let identity = self.dispatcher.debug_install_identity(scope, call)?;
        if identity.as_ref().is_some_and(|identity| {
            identity.scope != *scope
                || identity.call != *call
                || identity
                    .ticket
                    .is_some_and(|ticket| ticket.instance != scope.instance)
        }) {
            return Err("Host installation identity differs from selected VM effect".into());
        }
        Ok(identity)
    }

    fn publish_messages(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        self.scope(scope)?;
        let active = self
            .session
            .scheduler
            .tasks
            .get(&scope.task)
            .is_some_and(|task| task.scope == *scope)
            || self
                .session
                .inflight_allocation
                .is_some_and(|(current, _)| current == *scope);
        if !active {
            return Err("runtime message invocation is not active".into());
        }
        if call.invocation != scope.invocation || messages.len() > 2 {
            return Err(
                "runtime message batch has foreign effect identity or exceeds count budget".into(),
            );
        }
        let mut bytes = 0usize;
        for message in &messages {
            message.validate()?;
            if message.scope != *scope || message.call != *call {
                return Err("runtime message scope/effect identity mismatch".into());
            }
            self.session
                .validate_runtime_message_source(scope, call, &message.source)
                .map_err(|error| error.to_string())?;
            bytes = bytes
                .checked_add(message.byte_len())
                .and_then(|total| total.checked_add(std::mem::size_of::<RuntimeMessage>()))
                .ok_or("runtime message batch size overflow")?;
        }
        self.session
            .validate_runtime_message_allocation(scope, bytes)
            .map_err(|error| error.to_string())?;
        if messages.is_empty() {
            return Ok(());
        }
        self.dispatcher.publish_messages(scope, call, messages)
    }
    fn invocation_retained_bytes(&mut self, scope: &InvocationScope, bytes: usize) {
        self.session.inflight_allocation = Some((*scope, bytes));
    }
    fn get_public_property(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        import: blueprint_definition::ImportId,
        target: RuntimeHandle,
    ) -> Result<Value, String> {
        self.scope(scope)?;
        let lease = self
            .session
            .resolve_public_endpoint(scope.instance, import, target)
            .map_err(|e| e.to_string())?;
        self.session
            .get_public_property(&lease)
            .map_err(|e| e.to_string())
    }
    fn begin_public_call(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        import: blueprint_definition::ImportId,
        target: RuntimeHandle,
        values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        self.scope(scope)?;
        let lease = self
            .session
            .resolve_public_setter(scope.instance, import, target)
            .map_err(|e| e.to_string())?;
        self.session
            .begin_public_request_at(*scope, Some(call.clone()), lease, values)
            .map_err(|e| e.to_string())
    }
    fn public_call_is_synchronous(
        &self,
        scope: &InvocationScope,
        import: blueprint_definition::ImportId,
        target: RuntimeHandle,
    ) -> Result<bool, String> {
        self.scope(scope)?;
        self.session
            .public_endpoint_is_synchronous(scope.instance, import, target)
            .map_err(|error| error.to_string())
    }
    fn begin_synchronous_public_call(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        import: blueprint_definition::ImportId,
        target: RuntimeHandle,
        values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        self.scope(scope)?;
        let lease = self
            .session
            .resolve_public_setter(scope.instance, import, target)
            .map_err(|error| error.to_string())?;
        if !lease.is_function() {
            return Err(
                "synchronous function may only invoke a synchronous public Function".into(),
            );
        }
        self.session
            .begin_public_request_at(*scope, Some(call.clone()), lease, values)
            .map_err(|error| error.to_string())
    }
    fn subscribe_public_signal(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        import: blueprint_definition::ImportId,
        target: RuntimeHandle,
        event: EventId,
    ) -> Result<(), String> {
        self.scope(scope)?;
        let lease = self
            .session
            .resolve_public_endpoint(scope.instance, import, target)
            .map_err(|e| e.to_string())?;
        self.session
            .subscribe_public_signal(lease, event)
            .map_err(|e| e.to_string())
    }
    fn safe_point_required(&self) -> bool {
        self.session.cleanup_owner.is_none() && self.dispatcher.safe_point_required()
    }
    fn variable_get(&mut self, scope: &InvocationScope, id: VariableId) -> Result<Value, String> {
        self.scope(scope)?;
        self.session
            .variable(scope.instance, id)
            .map_err(|e| e.to_string())
    }
    fn variable_set(
        &mut self,
        scope: &InvocationScope,
        id: VariableId,
        value: Value,
    ) -> Result<(), String> {
        self.scope(scope)?;
        self.session
            .set_variable(scope.instance, id, value)
            .map_err(|e| e.to_string())
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        self.scope(scope)?;
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }
    fn owner_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        self.scope(scope)?;
        Ok(Value::Handle(RuntimeHandle::Owner(scope.owner)))
    }
    fn binding_get(&mut self, scope: &InvocationScope, id: BindingId) -> Result<Value, String> {
        self.scope(scope)?;
        let value = self
            .session
            .instance(scope.instance)
            .map_err(|e| e.to_string())?
            .bindings
            .get(&id)
            .cloned()
            .ok_or_else(|| "binding is not in this instance".to_owned())?;
        self.session
            .validate_value_for_instance(scope.instance, &value)
            .map_err(|e| e.to_string())?;
        Ok(value)
    }
    fn emit_event(
        &mut self,
        scope: &InvocationScope,
        _call: &EffectCallId,
        event: EventId,
        target: InstanceHandle,
        values: NamedValues,
    ) -> Result<(), String> {
        self.scope(scope)?;
        if target != scope.instance
            && !self
                .session
                .instance(target)
                .map_err(|e| e.to_string())?
                .program
                .public_events
                .contains(&event)
        {
            return Err("cross-instance event is not a public interface".into());
        }
        self.session
            .emit(target, event, values)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    fn library_sync_number(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        input: f64,
        meter: LibrarySyncMeter,
    ) -> Result<f64, LibraryCallError> {
        self.library_preflight(scope, call, binding)?;
        if !binding.is_sync_number_wasm() || !input.is_finite() {
            return Err(library_protocol("invalid direct Number profile/input"));
        }
        let result = self
            .dispatcher
            .library_sync_number(scope, call, binding, input, meter);
        // Recheck current exact authorization before accepting a synchronous result.
        self.library_preflight(scope, call, binding)?;
        result
    }
    fn library_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<NamedValues, LibraryCallError> {
        self.library_preflight(scope, call, binding)?;
        if binding.is_task() {
            return Err(library_protocol(
                "task binding cannot use synchronous dispatch",
            ));
        }
        let _normalization_credit = self
            .session
            .library_normalization_credit(scope.instance, binding, &arguments)
            .map_err(|error| library_protocol(&error.to_string()))?;
        let args = binding.validate_inputs_in(
            &self
                .session
                .instance(scope.instance)
                .map_err(|e| library_protocol(&e.to_string()))?
                .program
                .types,
            arguments,
            self.session.execution_limits.value_bytes,
        )?;
        let args = self
            .session
            .admit_named_values(scope.instance, args)
            .map_err(|e| library_protocol(&e.to_string()))?;
        for value in args.values() {
            self.session
                .validate_value_for_instance(scope.instance, value)
                .map_err(|error| library_protocol(&error.to_string()))?;
        }
        let policy = crate::LibraryHostPolicy {
            allow_lifecycle_effects: self.session.cleanup_owner.is_none()
                && !self.session.public.requests.values().any(|request| {
                    request.target_scope.invocation == scope.invocation
                        && request.lease.is_function()
                }),
        };
        // Reserve a representable invalidation before any effect, including a
        // Host that fails after changing its runtime model.
        let shared_animator = binding.is_write()
            && matches!(
                binding.spec().host_context,
                Some(
                    blueprint_definition::function_library::HostContextSpec::BoundObject {
                        object_kind:
                            blueprint_definition::function_library::HostContextObjectKind::Animator
                    }
                )
            );
        let (next_epoch, next_query_epoch) = if shared_animator {
            let (state, query) = self
                .session
                .next_shared_host_epochs(scope.instance)
                .map_err(|_| crate::library_object_context::context_budget())?;
            (Some(state), Some(query))
        } else if binding.is_write() {
            (
                Some(
                    self.session
                        .next_host_epoch(scope.instance)
                        .map_err(|_| crate::library_object_context::context_budget())?,
                ),
                None,
            )
        } else {
            (None, None)
        };
        let result = if binding.context_target().is_some() {
            let RuntimeHost {
                session,
                dispatcher,
            } = self;
            let context = (&**session).library_object_context(scope, call, binding)?;
            dispatcher.library_bound_function(scope, call, binding, args, &context, policy)
        } else {
            self.dispatcher
                .library_function(scope, call, binding, args, policy)
        };
        // A failed write may already have made an effect: invalidate even on Err.
        if let Some(epoch) = next_epoch {
            self.session
                .instances
                .get_mut(&scope.instance.instance)
                .expect("validated instance")
                .state_epoch = epoch;
        }
        if let Some(epoch) = next_query_epoch {
            self.session.query_epoch = epoch;
        }
        let result = result?;
        let _output_normalization_credit = self
            .session
            .library_normalization_credit(scope.instance, binding, &result)
            .map_err(|error| library_protocol(&error.to_string()))?;
        let outputs = binding.validate_outputs_in(
            &self
                .session
                .instance(scope.instance)
                .map_err(|e| library_protocol(&e.to_string()))?
                .program
                .types,
            result,
            self.session.execution_limits.value_bytes,
        )?;
        let outputs = self
            .session
            .admit_named_values(scope.instance, outputs)
            .map_err(|e| library_protocol(&e.to_string()))?;
        for value in outputs.values() {
            self.session
                .validate_value_for_instance(scope.instance, value)
                .map_err(|error| library_protocol(&error.to_string()))?;
        }
        Ok(outputs)
    }
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.library_preflight(scope, call, binding)?;
        if !binding.is_task() || self.session.cleanup_owner.is_some() {
            return Err(library_protocol(
                "library task is not allowed in this synchronous context",
            ));
        }
        let _normalization_credit = self
            .session
            .library_normalization_credit(scope.instance, binding, &arguments)
            .map_err(|error| library_protocol(&error.to_string()))?;
        let args = binding.validate_inputs_in(
            &self
                .session
                .instance(scope.instance)
                .map_err(|e| library_protocol(&e.to_string()))?
                .program
                .types,
            arguments,
            self.session.execution_limits.value_bytes,
        )?;
        let args = self
            .session
            .admit_named_values(scope.instance, args)
            .map_err(|e| library_protocol(&e.to_string()))?;
        for value in args.values() {
            self.session
                .validate_value_for_instance(scope.instance, value)
                .map_err(|error| library_protocol(&error.to_string()))?;
        }
        let uses_bytes = binding
            .inputs()
            .values()
            .chain(binding.outputs().values())
            .any(|port| {
                port.value_type == blueprint_definition::function_library::ScalarType::Bytes
            });
        let input = if uses_bytes {
            Some(
                self.session
                    .pin_library_bytes_inputs(scope, &args)
                    .map_err(|error| library_protocol(&error.to_string()))?,
            )
        } else {
            None
        };
        let typed_input = if matches!(&binding.reference().implementation,blueprint_definition::function_library::ImplementationRef::Wasm {profile,..} if profile==blueprint_definition::function_library::TYPED_WASM_PROFILE)
        {
            Some(
                self.session
                    .capture_library_typed_inputs(scope, binding, &args)
                    .map_err(|e| {
                        LibraryCallError::new(
                            if e.kind == RuntimeErrorKind::Budget {
                                LibraryCallErrorKind::Budget
                            } else {
                                LibraryCallErrorKind::Protocol
                            },
                            "cell.library.typed_preparation",
                            e.to_string(),
                        )
                    })?,
            )
        } else {
            None
        };
        let observations = binding.spec().capabilities.iter().any(|capability| {
            capability == LIBRARY_LOG_CAPABILITY || capability == LIBRARY_PROGRESS_CAPABILITY
        }) || (matches!(&binding.reference().implementation,blueprint_definition::function_library::ImplementationRef::Wasm{profile,abi_version:1,..} if profile==blueprint_definition::function_library::HOST_TASK_WASM_PROFILE)
            && binding.spec().capabilities
                == [blueprint_definition::function_library::HOST_PROGRESS_CAPABILITY]);
        if observations {
            if binding.spec().effect
                != blueprint_definition::function_library::CallableEffect::Compute
            {
                return Err(library_protocol("observations require a compute Task"));
            }
            self.session.reserve_library_observation_call(scope, call)?;
        }
        let ticket = self
            .dispatcher
            .begin_library_task(scope, call, binding, args)?;
        if ticket.instance != scope.instance {
            self.dispatcher.cancel_task(scope, ticket);
            return Err(library_protocol("library task returned foreign ticket"));
        }
        if self.session.library_bytes_inputs.contains_key(&ticket)
            || self.session.library_typed_inputs.contains_key(&ticket)
        {
            self.dispatcher.cancel_task(scope, ticket);
            return Err(library_protocol("library task reused a live ticket"));
        }
        if observations {
            if let Err(error) = self
                .session
                .capture_library_observation_call(ticket, *scope, call, binding)
            {
                self.dispatcher.cancel_task(scope, ticket);
                return Err(error);
            }
        }
        if let Some(input) = input {
            self.session.library_bytes_inputs.insert(ticket, input);
        }
        if let Some(input) = typed_input {
            self.session.library_typed_inputs.insert(ticket, input);
        }
        Ok(ticket)
    }
    fn library_public_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        target: RuntimeHandle,
        arguments: NamedValues,
    ) -> Result<NamedValues, LibraryCallError> {
        self.library_preflight(scope, call, binding)?;
        let args = self.public_library_arguments(scope, binding, arguments)?;
        let import = binding
            .public_context_import()
            .ok_or_else(|| library_protocol("public Number import is absent"))?;
        let lease = self
            .session
            .resolve_public_endpoint(scope.instance, import, target)
            .map_err(public_runtime_error)?;
        let context = self
            .session
            .public_number_context(scope, call, binding, &lease)?;
        let result = self
            .dispatcher
            .library_public_number_function(scope, call, binding, args, &context)?;
        let _credit = self
            .session
            .library_normalization_credit(scope.instance, binding, &result)
            .map_err(public_runtime_error)?;
        let outputs = binding.validate_outputs_in(
            &self
                .session
                .instance(scope.instance)
                .map_err(public_runtime_error)?
                .program
                .types,
            result,
            self.session.execution_limits.value_bytes,
        )?;
        self.session
            .admit_named_values(scope.instance, outputs)
            .map_err(public_runtime_error)
    }
    fn begin_library_public_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        target: RuntimeHandle,
        arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.library_preflight(scope, call, binding)?;
        let args = self.public_library_arguments(scope, binding, arguments)?;
        // All receiver/capacity checks precede the actual SDK factory callback.
        let capture = self
            .session
            .prepare_public_number_task_capture(scope, call, binding, target)?;
        let ticket = self
            .dispatcher
            .begin_library_task(scope, call, binding, args)?;
        if let Err(error) = self.session.capture_public_number_task(ticket, capture) {
            self.dispatcher.cancel_task(scope, ticket);
            return Err(error);
        }
        Ok(ticket)
    }
    fn operation_spec(&self, op: HostOperation) -> Option<HostOperationSpec> {
        self.dispatcher.operation_spec(op)
    }
    fn state_epoch(&self, scope: &InvocationScope) -> u64 {
        // Valid mutation paths preflight a representable combined epoch. A
        // foreign/corrupt scope gets no usable generation rather than wrapping.
        self.session
            .checked_host_epoch(scope.instance)
            .unwrap_or(u64::MAX)
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        op: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        self.scope(scope)?;
        let spec = self.spec(op)?;
        self.parameters(scope, &args, &spec.inputs)?;
        let args = self
            .session
            .admit_host_values(scope.instance, args)
            .map_err(|error| error.to_string())?;
        self.values(scope, &args)?;
        self.private_targets(scope, &args)?;
        let output = self.dispatcher.query(scope, call, op, args)?;
        self.parameters(scope, &output, &spec.outputs)?;
        let output = self
            .session
            .admit_host_values(scope.instance, output)
            .map_err(|error| error.to_string())?;
        self.values(scope, &output)?;
        Ok(output)
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        op: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        self.scope(scope)?;
        if self.session.public.requests.values().any(|request| {
            request.target_scope.invocation == scope.invocation && request.lease.is_function()
        }) && matches!(
            op,
            HostOperation::UiClose
                | HostOperation::UiMount
                | HostOperation::SceneReplace
                | HostOperation::SceneDestroyPrefab
        ) {
            return Err("public synchronous function cannot queue a lifecycle boundary".into());
        }
        if self.session.cleanup_owner.is_some()
            && matches!(
                op,
                HostOperation::UiClose
                    | HostOperation::UiMount
                    | HostOperation::SceneReplace
                    | HostOperation::SceneDestroyPrefab
            )
        {
            return Err("lifecycle operations cannot recurse during synchronous cleanup".into());
        }
        let spec = self.spec(op)?;
        self.parameters(scope, &args, &spec.inputs)?;
        let args = self
            .session
            .admit_host_values(scope.instance, args)
            .map_err(|error| error.to_string())?;
        self.values(scope, &args)?;
        self.private_targets(scope, &args)?;
        let shared_animator = matches!(
            op,
            HostOperation::AnimatorPlay
                | HostOperation::AnimatorPause
                | HostOperation::AnimatorResume
                | HostOperation::AnimatorStop
                | HostOperation::AnimatorSeek
                | HostOperation::AnimatorSetSpeed
                | HostOperation::AnimatorSetLoop
        );
        let (epoch, query_epoch) = if shared_animator {
            let (state, query) = self
                .session
                .next_shared_host_epochs(scope.instance)
                .map_err(|error| error.to_string())?;
            (state, Some(query))
        } else {
            (
                self.session
                    .next_host_epoch(scope.instance)
                    .map_err(|error| error.to_string())?,
                None,
            )
        };
        let result = self.dispatcher.command(scope, call, op, args);
        // A typed Animator effect can alter another instance's cached query,
        // including a Host that reports failure after touching its model.
        if let Some(epoch) = query_epoch {
            self.session.query_epoch = epoch;
        }
        let output = result?;
        self.parameters(scope, &output, &spec.outputs)?;
        let output = self
            .session
            .admit_host_values(scope.instance, output)
            .map_err(|error| error.to_string())?;
        self.values(scope, &output)?;
        self.session
            .instances
            .get_mut(&scope.instance.instance)
            .expect("validated instance")
            .state_epoch = epoch;
        Ok(output)
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        op: HostOperation,
        args: HostValues,
    ) -> Result<HostTaskHandle, String> {
        self.scope(scope)?;
        if self.session.cleanup_owner.is_some() {
            return Err("async Host work is forbidden during synchronous cleanup".into());
        }
        let spec = self.spec(op)?;
        self.parameters(scope, &args, &spec.inputs)?;
        let args = self
            .session
            .admit_host_values(scope.instance, args)
            .map_err(|error| error.to_string())?;
        self.values(scope, &args)?;
        self.private_targets(scope, &args)?;
        let lifetime = self.dispatcher.task_lifetime(scope, op);
        if let HostTaskLifetime::Application(application) = lifetime {
            self.session
                .preflight_service(scope, call, application)
                .map_err(|error| error.to_string())?;
        }
        let ticket = self.dispatcher.begin_task(scope, call, op, args)?;
        if ticket.instance != scope.instance {
            self.dispatcher.cancel_task_with_disposition(
                scope,
                ticket,
                CancelDisposition::CancelWork,
            );
            return Err("host task returned a foreign instance ticket".into());
        }
        if let HostTaskLifetime::Application(application) = lifetime
            && let Err(error) =
                self.session
                    .accept_service(*scope, call.clone(), application, ticket)
        {
            self.dispatcher.cancel_task_with_disposition(
                scope,
                ticket,
                CancelDisposition::CancelWork,
            );
            return Err(error.to_string());
        }
        Ok(ticket)
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.session
            .cancel_library_public_number_task(ticket, self.dispatcher);
        self.session.library_observations.remove_ticket(ticket);
        self.session.library_animator_tasks.remove_ticket(ticket);
        self.session.library_bytes_inputs.remove(&ticket);
        self.session.library_typed_inputs.remove(&ticket);
        if self
            .session
            .detach_service_receipt(scope, ticket, self.dispatcher)
        {
            return;
        }
        if self.session.cancel_public_ticket(ticket, self.dispatcher) {
            return;
        }
        self.dispatcher.cancel_task(scope, ticket);
    }
}

fn library_protocol(message: &str) -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Protocol,
        "cell.library.protocol",
        message,
    )
}
fn public_runtime_error(error: RuntimeError) -> LibraryCallError {
    LibraryCallError::new(
        if error.kind == RuntimeErrorKind::Budget {
            LibraryCallErrorKind::Budget
        } else {
            LibraryCallErrorKind::Protocol
        },
        "cell.library.public_number_runtime",
        error.message,
    )
}
impl RuntimeHost<'_> {
    fn public_library_arguments(
        &mut self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<NamedValues, LibraryCallError> {
        let _credit = self
            .session
            .library_normalization_credit(scope.instance, binding, &arguments)
            .map_err(public_runtime_error)?;
        let args = binding.validate_inputs_in(
            &self
                .session
                .instance(scope.instance)
                .map_err(public_runtime_error)?
                .program
                .types,
            arguments,
            self.session.execution_limits.value_bytes,
        )?;
        let args = self
            .session
            .admit_named_values(scope.instance, args)
            .map_err(public_runtime_error)?;
        for value in args.values() {
            self.session
                .validate_value_for_instance(scope.instance, value)
                .map_err(public_runtime_error)?;
        }
        Ok(args)
    }
    fn library_preflight(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        self.scope(scope).map_err(|m| library_protocol(&m))?;
        if call.invocation != scope.invocation {
            return Err(library_protocol(
                "library call belongs to another invocation",
            ));
        }
        let instance = self
            .session
            .instance(scope.instance)
            .map_err(|e| library_protocol(&e.to_string()))?;
        if !instance
            .program
            .required_library_calls
            .iter()
            .any(|registered| registered.as_ref() == binding)
        {
            return Err(library_protocol(
                "library call is absent from frozen program",
            ));
        }
        self.dispatcher.authorize_library_call(scope, binding)
    }
}
