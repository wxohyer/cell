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
            match (port.ty, values.get(&port.name)) {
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
        self.session
            .instance(scope.instance)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn values(&self, values: &HostValues) -> Result<(), String> {
        for value in values.values() {
            if let Value::Resource(resource) = value {
                self.session
                    .validate_resource(*resource)
                    .map_err(|error| error.to_string())?;
            }
            if let Value::Handle(handle) = value {
                self.session
                    .validate_handle(*handle)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    fn private_targets(&self, scope: &InvocationScope, values: &HostValues) -> Result<(), String> {
        for value in values.values() {
            if let Value::Handle(RuntimeHandle::Object(object)) = value {
                if object.owner != scope.owner
                    && matches!(
                        object.kind,
                        ObjectKind::UiWidget
                            | ObjectKind::Entity
                            | ObjectKind::Component
                            | ObjectKind::Animator
                    )
                {
                    return Err(
                        "cross-owner private object access requires a public interface invocation"
                            .into(),
                    );
                }
            }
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
        _: &EffectCallId,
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
            .begin_public_request(*scope, lease, values)
            .map_err(|e| e.to_string())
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
        if let Value::Handle(handle) = &value {
            self.session
                .validate_handle(*handle)
                .map_err(|e| e.to_string())?;
        }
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
        if let Value::Handle(handle) = value {
            self.session
                .validate_handle(handle)
                .map_err(|e| e.to_string())?;
            Ok(Value::Handle(handle))
        } else {
            Ok(value)
        }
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
    fn operation_spec(&self, op: HostOperation) -> Option<HostOperationSpec> {
        self.dispatcher.operation_spec(op)
    }
    fn state_epoch(&self, scope: &InvocationScope) -> u64 {
        self.session.query_epoch.saturating_add(
            self.session
                .instances
                .get(&scope.instance.instance)
                .filter(|i| i.handle == scope.instance)
                .map_or(0, |i| i.state_epoch),
        )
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
        Self::typed_references(&args, &spec.inputs)?;
        self.values(&args)?;
        self.private_targets(scope, &args)?;
        let output = self.dispatcher.query(scope, call, op, args)?;
        Self::typed_references(&output, &spec.outputs)?;
        self.values(&output)?;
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
            HostOperation::UiClose | HostOperation::UiMount | HostOperation::SceneReplace
        ) {
            return Err("public synchronous function cannot queue a lifecycle boundary".into());
        }
        if self.session.cleanup_owner.is_some()
            && matches!(
                op,
                HostOperation::UiClose | HostOperation::UiMount | HostOperation::SceneReplace
            )
        {
            return Err("lifecycle operations cannot recurse during synchronous cleanup".into());
        }
        let spec = self.spec(op)?;
        Self::typed_references(&args, &spec.inputs)?;
        self.values(&args)?;
        self.private_targets(scope, &args)?;
        let output = self.dispatcher.command(scope, call, op, args)?;
        Self::typed_references(&output, &spec.outputs)?;
        self.values(&output)?;
        if let Some(instance) = self.session.instances.get_mut(&scope.instance.instance) {
            instance.state_epoch = instance
                .state_epoch
                .checked_add(1)
                .ok_or_else(|| "host state epoch exhausted".to_owned())?;
        }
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
        Self::typed_references(&args, &spec.inputs)?;
        self.values(&args)?;
        self.private_targets(scope, &args)?;
        let ticket = self.dispatcher.begin_task(scope, call, op, args)?;
        if ticket.instance != scope.instance {
            return Err("host task returned a foreign instance ticket".into());
        }
        Ok(ticket)
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        if self.session.cancel_public_ticket(ticket) {
            return;
        }
        self.dispatcher.cancel_task(scope, ticket);
    }
}
