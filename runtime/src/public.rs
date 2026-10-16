//! Qualified, frozen-version public endpoints. No Project or author writer is available here.
use crate::{
    instance::checked_value,
    scheduler::{ReadyWork, RuntimeTask},
    *,
};
use blueprint::*;
use blueprint_definition::{
    ImportId, InterfaceKind, PinType, PortDeclaration, PublicInterfaceSignature,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[path = "public_library_number.rs"]
mod library_number;
use library_number::LibraryPublicNumberTask;
pub use library_number::{LibraryPublicNumberContext, LibraryPublicNumberTaskPermit};

#[derive(Clone, Debug)]
struct PublicEndpointPayload {
    caller: InstanceHandle,
    import: ImportId,
    target: InstanceHandle,
    source: FrozenResourceRef,
    signature: PublicInterfaceSignature,
    preparing_setter: bool,
    definition_source: Option<DefinitionSourceKey>,
    binding_owner: Option<BindingOwner>,
    compiled_signature: Option<CompiledPublicSignature>,
}
#[derive(Clone)]
pub struct PublicEndpointLease {
    payload: Arc<PublicEndpointPayload>,
    _credit: Arc<BytesCopyReservation>,
}
impl std::fmt::Debug for PublicEndpointLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.payload.fmt(f)
    }
}
impl PublicEndpointLease {
    pub(crate) fn kind(&self) -> InterfaceKind {
        self.payload.signature.kind
    }
    #[cfg(test)]
    pub(crate) fn target_for_test(&self) -> InstanceHandle {
        self.payload.target
    }
    pub(crate) fn is_function(&self) -> bool {
        self.payload.signature.kind == InterfaceKind::Function
    }
}
struct PublicEndpointView<'a> {
    target: InstanceHandle,
    source: FrozenResourceRef,
    signature: &'a PublicInterfaceSignature,
    qualified: blueprint_definition::QualifiedInterface,
    definition_source: Option<DefinitionSourceKey>,
    binding_owner: Option<BindingOwner>,
    compiled_signature: Option<&'a CompiledPublicSignature>,
    preparing_setter: bool,
}
/// A cross-VM causal link, never a fabricated child frame or private payload snapshot.
#[derive(Clone, Debug)]
pub struct PublicCallObservation {
    pub caller: InvocationScope,
    pub caller_effect: Option<EffectCallId>,
    pub target: InvocationScope,
    pub ticket: HostTaskHandle,
    pub kind: InterfaceKind,
}
pub(crate) enum PublicWork {
    Vm,
    Property(Value),
    Event(NamedValues),
}
pub(crate) struct PublicRequest {
    pub lease: PublicEndpointLease,
    pub caller_scope: InvocationScope,
    pub ticket: HostTaskHandle,
    pub target_scope: InvocationScope,
    pub caller_effect: Option<EffectCallId>,
    pub work: PublicWork,
    pub library_origin: Option<HostTaskHandle>,
}
impl PublicRequest {
    pub(crate) fn is_synchronous(&self) -> bool {
        matches!(self.work, PublicWork::Vm) && self.lease.kind() != InterfaceKind::Task
    }
}
#[derive(Clone)]
pub(crate) struct Subscription {
    lease: PublicEndpointLease,
    receiver_event: blueprint_definition::EventId,
    ports: BTreeMap<blueprint_definition::PortId, blueprint_definition::PortId>,
}
#[derive(Default)]
pub(crate) struct PublicRegistry {
    pub requests: BTreeMap<TaskId, PublicRequest>,
    subscriptions: Vec<Subscription>,
    immediate: BTreeMap<HostTaskHandle, PublicEndpointLease>,
    // Keep the original failure class until the actual receiving VM boundary.
    // Library Tasks must never reconstruct Budget/Permission from Display text.
    replies: BTreeMap<HostTaskHandle, RuntimeResult<HostValues>>,
    // false reserves a pending receipt; true means the original return is already
    // enqueued. Ownership survives delivery until the caller consumes or cancels it.
    tickets: BTreeMap<HostTaskHandle, bool>,
    pub(crate) sync_receipts: BTreeMap<HostTaskHandle, InvocationScope>,
    pub(crate) library_number_tasks: BTreeMap<HostTaskHandle, LibraryPublicNumberTask>,
}
fn invalid(message: &str) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::InvalidHandle, message)
}
fn public_library_error(error: RuntimeError) -> LibraryCallError {
    if let Some(error) = error.library_error {
        return *error;
    }
    LibraryCallError::new(
        match error.kind {
            RuntimeErrorKind::Budget => LibraryCallErrorKind::Budget,
            RuntimeErrorKind::Stopped => LibraryCallErrorKind::Cancelled,
            _ => LibraryCallErrorKind::Protocol,
        },
        "cell.library.public_property",
        error.message,
    )
}
pub(crate) fn port_type(ty: PinType) -> RuntimeResult<ValueType> {
    Ok(match ty {
        PinType::Integer => ValueType::Int,
        PinType::Number => ValueType::Float,
        PinType::Boolean => ValueType::Bool,
        PinType::String => ValueType::Str,
        PinType::Text => ValueType::Text,
        PinType::Name => ValueType::Name,
        PinType::Color => ValueType::Color,
        PinType::Vector => ValueType::Vector,
        PinType::Handle => ValueType::Handle,
        _ => {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "public port type is not supported",
            ));
        }
    })
}
// Reserve a small failure receipt for every accepted ticket, even when output budgets fail.
const RECEIPT_RESERVE: usize = 256;
fn lease_bytes(lease: &PublicEndpointLease) -> usize {
    std::mem::size_of::<PublicEndpointLease>()
        .saturating_add(crate::binding_plan::declaration_bytes(
            &lease.payload.signature,
        ))
        .saturating_add(
            lease
                .payload
                .compiled_signature
                .as_ref()
                .map_or(0, crate::binding_plan::signature_bytes),
        )
}

fn reply_bytes(result: &RuntimeResult<HostValues>) -> usize {
    match result {
        Ok(values) => values
            .iter()
            .map(|(key, value)| {
                key.len()
                    .saturating_add(crate::events::value_bytes(value).unwrap_or(usize::MAX))
            })
            .fold(0usize, usize::saturating_add),
        Err(error) => std::mem::size_of::<RuntimeError>()
            .saturating_add(error.message.len())
            .saturating_add(
                error
                    .scope
                    .as_ref()
                    .map_or(0, |_| std::mem::size_of::<InvocationScope>()),
            )
            .saturating_add(
                error
                    .source
                    .as_ref()
                    .map_or(0, |_| std::mem::size_of::<SourceLocation>()),
            )
            .saturating_add(
                error
                    .library_error
                    .as_ref()
                    .map_or(0, |error| error.retained_bytes()),
            ),
    }
}
impl RunSession {
    pub fn observe_public_calls(&self) -> Vec<PublicCallObservation> {
        self.public
            .requests
            .values()
            .map(|request| PublicCallObservation {
                caller: request.caller_scope,
                caller_effect: request.caller_effect.clone(),
                target: request.target_scope,
                ticket: request.ticket,
                kind: request.lease.payload.signature.kind,
            })
            .collect()
    }
    pub(crate) fn public_subscription_count(&self) -> usize {
        self.public.subscriptions.len()
    }
    pub(crate) fn public_bytes(&self) -> usize {
        let requests = self
            .public
            .requests
            .values()
            .map(|request| {
                let payload = match &request.work {
                    PublicWork::Vm => 0,
                    PublicWork::Property(value) => {
                        crate::events::value_bytes(value).unwrap_or(usize::MAX)
                    }
                    PublicWork::Event(values) => {
                        crate::events::values_bytes(values).unwrap_or(usize::MAX)
                    }
                };
                std::mem::size_of::<PublicRequest>()
                    .saturating_add(lease_bytes(&request.lease))
                    .saturating_add(payload)
            })
            .fold(0usize, usize::saturating_add);
        let subscriptions = self
            .public
            .subscriptions
            .iter()
            .map(|subscription| {
                lease_bytes(&subscription.lease)
                    .saturating_add(std::mem::size_of::<Subscription>())
                    .saturating_add(subscription.ports.len().saturating_mul(64))
            })
            .fold(0usize, usize::saturating_add);
        requests
            .saturating_add(self.public.sync_receipts.len().saturating_mul(
                std::mem::size_of::<HostTaskHandle>() + std::mem::size_of::<InvocationScope>(),
            ))
            .saturating_add(subscriptions)
            .saturating_add(
                self.public
                    .immediate
                    .values()
                    .map(lease_bytes)
                    .fold(0usize, usize::saturating_add),
            )
            .saturating_add(
                self.public
                    .tickets
                    .values()
                    .map(|enqueued| {
                        std::mem::size_of::<HostTaskHandle>()
                            + std::mem::size_of::<bool>()
                            + if *enqueued { 0 } else { RECEIPT_RESERVE }
                    })
                    .sum::<usize>(),
            )
            .saturating_add(
                self.public
                    .replies
                    .values()
                    .map(|reply| reply_bytes(reply).saturating_sub(RECEIPT_RESERVE))
                    .fold(0usize, usize::saturating_add),
            )
    }
    fn queue_public_reply(
        &mut self,
        ticket: HostTaskHandle,
        mut result: RuntimeResult<HostValues>,
    ) {
        let bytes = reply_bytes(&result);
        if bytes > self.limits.event_bytes
            || self
                .live_bytes()
                .saturating_add(bytes.saturating_sub(RECEIPT_RESERVE))
                > self.limits.live_bytes
        {
            result = Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "public completion exceeds allocation budget",
            ));
        }
        if let Err(error) = &mut result {
            let mut end = error
                .message
                .len()
                .min(RECEIPT_RESERVE.min(self.limits.event_bytes));
            while !error.message.is_char_boundary(end) {
                end -= 1;
            }
            error.message.truncate(end);
        }
        self.public.replies.insert(ticket, result);
    }
    pub fn attach_source_resource(
        &mut self,
        instance: InstanceHandle,
        source: FrozenResourceRef,
    ) -> RuntimeResult<()> {
        self.validate_resource(source)?;
        let record = self.instance(instance)?;
        if self.owners.get(self.run, instance.owner)?.state != OwnerState::Preparing
            || record.source_resource.is_some()
            || source.project != record.program.owner.project
            || source.resource != record.program.owner.resource
            || !matches!(
                source.kind,
                ResourceKind::Blueprint
                    | ResourceKind::Ui
                    | ResourceKind::Scene
                    | ResourceKind::Prefab
            )
        {
            return Err(invalid(
                "source resource must attach once during preparation with exact program ownership",
            ));
        }
        self.instances
            .get_mut(&instance.instance)
            .unwrap()
            .source_resource = Some(source);
        Ok(())
    }
    pub fn resolve_public_endpoint(
        &mut self,
        caller: InstanceHandle,
        import: ImportId,
        target: RuntimeHandle,
    ) -> RuntimeResult<PublicEndpointLease> {
        self.resolve_public_endpoint_inner(caller, import, target, false)
    }
    pub(crate) fn resolve_public_setter(
        &mut self,
        caller: InstanceHandle,
        import: ImportId,
        target: RuntimeHandle,
    ) -> RuntimeResult<PublicEndpointLease> {
        self.resolve_public_endpoint_inner(caller, import, target, true)
    }
    fn resolve_public_endpoint_inner(
        &mut self,
        caller: InstanceHandle,
        import: ImportId,
        target: RuntimeHandle,
        allow_preparing: bool,
    ) -> RuntimeResult<PublicEndpointLease> {
        let bytes = {
            let view = self.resolve_public_view(caller, import, target, allow_preparing)?;
            crate::binding_plan::declaration_bytes(view.signature)
                .saturating_add(
                    view.compiled_signature
                        .map_or(0, crate::binding_plan::signature_bytes),
                )
                .saturating_add(
                    view.compiled_signature
                        .map(crate::binding_plan::signature_source_backing_bytes)
                        .transpose()?
                        .unwrap_or(0),
                )
                .saturating_add(std::mem::size_of::<PublicEndpointPayload>() + 128)
        };
        let credit = self.reserve_bytes_copy(caller.owner, bytes)?;
        #[cfg(test)]
        {
            self.public_signature_clone_attempts += 1;
        }
        let view = self.resolve_public_view(caller, import, target, allow_preparing)?;
        let mut signature = view.signature.clone();
        signature.qualified = view.qualified;
        Ok(PublicEndpointLease {
            _credit: Arc::new(credit),
            payload: Arc::new(PublicEndpointPayload {
                caller,
                import,
                target: view.target,
                source: view.source,
                signature,
                definition_source: view.definition_source,
                binding_owner: view.binding_owner,
                compiled_signature: view.compiled_signature.cloned(),
                preparing_setter: view.preparing_setter,
            }),
        })
    }
    fn resolve_public_view(
        &self,
        caller: InstanceHandle,
        import: ImportId,
        target: RuntimeHandle,
        allow_preparing: bool,
    ) -> RuntimeResult<PublicEndpointView<'_>> {
        let record = self.instance(caller)?;
        if self.owners.get(self.run, caller.owner)?.state != OwnerState::Ready {
            return Err(invalid("public caller is not ready"));
        }
        let (source, signature, qualified, definition_source, binding_owner, compiled_signature) =
            if let Some(resolved) = record
                .binding_plan
                .as_ref()
                .and_then(|plan| plan.imports.get(&import))
            {
                (
                    resolved.endpoint_source,
                    &resolved.signature.declaration,
                    resolved.qualified,
                    Some(resolved.definition_source),
                    Some(resolved.binding_owner),
                    Some(&resolved.signature),
                )
            } else if let Some(declared) = record.program.imports.get(&import) {
                (
                    declared.resource,
                    &declared.signature,
                    declared.signature.qualified,
                    None,
                    None,
                    record.program.import_signatures.get(&import),
                )
            } else {
                return Err(invalid(
                    "public import is not declared by caller's actual slot",
                ));
            };
        self.validate_resource(source)?;
        if let Some(definition) = definition_source {
            self.validate_resource(definition.resource)?;
        }
        match target {
            RuntimeHandle::Instance(instance) => {
                self.instance(instance)?;
            }
            RuntimeHandle::Owner(owner) => {
                self.owners.get(self.run, owner)?;
            }
            _ => {
                return Err(invalid(
                    "public target must be an Owner or behavior Instance",
                ));
            }
        }
        let mut found = None;
        for candidate in self.instances.values() {
            let matches_target = match target {
                RuntimeHandle::Instance(instance) => candidate.handle == instance,
                RuntimeHandle::Owner(owner) => {
                    candidate.handle.owner == owner && candidate.source_resource == Some(source)
                }
                _ => false,
            };
            if !matches_target {
                continue;
            }
            let owner = self.owners.get(self.run, candidate.handle.owner)?;
            let preparing = allow_preparing
                && signature.kind == InterfaceKind::Property
                && owner.state == OwnerState::Preparing
                && owner.parent == Some(caller.owner);
            if owner.state != OwnerState::Ready && !preparing {
                continue;
            }
            let exact = if let Some(definition) = definition_source {
                candidate
                    .endpoints
                    .get(&qualified.export)
                    .is_some_and(|endpoint| {
                        endpoint.endpoint_source == source
                            && endpoint.definition_source == definition
                            && Some(endpoint.binding_owner) == binding_owner
                            && endpoint.qualified == qualified
                            && Some(&endpoint.signature) == compiled_signature
                            && candidate.program.definition_source == Some(definition)
                    })
            } else {
                candidate.source_resource == Some(source)
                    && candidate.program.owner.project == qualified.project
                    && candidate.program.owner.resource == qualified.owner_asset
                    && candidate.program.owner.definition == qualified.definition
                    && candidate
                        .program
                        .public_interfaces
                        .get(&qualified.export)
                        .is_some_and(|export| *signature == export.signature)
            };
            if exact {
                if found.is_some() {
                    return Err(invalid(
                        "public endpoint is absent, ambiguous or has a different frozen signature/version",
                    ));
                }
                found = Some((candidate.handle, preparing));
            }
        }
        let (target, preparing_setter) = found.ok_or_else(|| {
            invalid(
                "public endpoint is absent, ambiguous or has a different frozen signature/version",
            )
        })?;
        Ok(PublicEndpointView {
            target,
            source,
            signature,
            qualified,
            definition_source,
            binding_owner,
            compiled_signature,
            preparing_setter,
        })
    }
    pub(crate) fn public_endpoint_is_synchronous(
        &self,
        caller: InstanceHandle,
        import: ImportId,
        target: RuntimeHandle,
    ) -> RuntimeResult<bool> {
        Ok(self
            .resolve_public_view(caller, import, target, true)?
            .signature
            .kind
            == InterfaceKind::Function)
    }
    fn validate_endpoint<'a>(
        &'a self,
        lease: &PublicEndpointLease,
    ) -> RuntimeResult<&'a CompiledPublicInterface> {
        let caller = self.instance(lease.payload.caller)?;
        if self.owners.get(self.run, lease.payload.caller.owner)?.state != OwnerState::Ready {
            return Err(invalid("public caller is not ready"));
        }
        let target = self.instance(lease.payload.target)?;
        let owner = self.owners.get(self.run, lease.payload.target.owner)?;
        if owner.state != OwnerState::Ready
            && !(lease.payload.preparing_setter
                && owner.state == OwnerState::Preparing
                && owner.parent == Some(lease.payload.caller.owner)
                && lease.payload.signature.kind == InterfaceKind::Property)
        {
            return Err(invalid("public target is not ready"));
        }
        self.validate_resource(lease.payload.source)?;
        let export = target
            .program
            .public_interfaces
            .get(&lease.payload.signature.qualified.export)
            .ok_or_else(|| invalid("public export is absent"))?;
        if let Some(resolved) = caller
            .binding_plan
            .as_ref()
            .and_then(|plan| plan.imports.get(&lease.payload.import))
        {
            let endpoint = target
                .endpoints
                .get(&lease.payload.signature.qualified.export)
                .ok_or_else(|| invalid("public endpoint is absent"))?;
            if resolved.endpoint_source != lease.payload.source
                || Some(resolved.definition_source) != lease.payload.definition_source
                || Some(resolved.binding_owner) != lease.payload.binding_owner
                || resolved.qualified != lease.payload.signature.qualified
                || lease.payload.compiled_signature.as_ref() != Some(&resolved.signature)
                || endpoint.endpoint_source != lease.payload.source
                || endpoint.definition_source != resolved.definition_source
                || endpoint.binding_owner != resolved.binding_owner
                || endpoint.qualified != resolved.qualified
                || endpoint.signature != resolved.signature
                || target.program.definition_source != Some(resolved.definition_source)
            {
                return Err(invalid("public endpoint lease changed"));
            }
        } else {
            let declared = caller
                .program
                .imports
                .get(&lease.payload.import)
                .ok_or_else(|| invalid("public import is absent"))?;
            if declared.resource != lease.payload.source
                || declared.signature != lease.payload.signature
                || target.source_resource != Some(lease.payload.source)
                || export.signature != lease.payload.signature
                || lease.payload.definition_source.is_some()
                || lease.payload.binding_owner.is_some()
                || lease.payload.compiled_signature.as_ref()
                    != caller.program.import_signatures.get(&lease.payload.import)
                || target.program.owner.project != lease.payload.signature.qualified.project
                || target.program.owner.resource != lease.payload.signature.qualified.owner_asset
                || target.program.owner.definition != lease.payload.signature.qualified.definition
            {
                return Err(invalid("public endpoint lease changed"));
            }
        }
        if let Some(source) = lease.payload.definition_source {
            self.validate_resource(source.resource)?;
        }
        Ok(export)
    }
    pub(crate) fn public_value(&self, value: &Value) -> RuntimeResult<()> {
        visit_value(value, self.value_limits(), |value| {
            match value {
                Value::Handle(handle) => {
                    if !matches!(
                        handle,
                        RuntimeHandle::Owner(_)
                            | RuntimeHandle::Instance(_)
                            | RuntimeHandle::PublicSlot(_)
                    ) {
                        return Err(
                            "private object/task handles cannot cross public interfaces".into()
                        );
                    }
                    self.validate_handle(*handle).map_err(|e| e.to_string())?;
                }
                Value::Object(_) | Value::Resource(_) | Value::Bytes(_) => {
                    return Err(
                        "private/dynamic objects and resources cannot cross public interfaces"
                            .into(),
                    );
                }
                _ => {}
            }
            Ok(())
        })
        .map_err(|m| RuntimeError::new(RuntimeErrorKind::InvalidHandle, m))?;
        self.validate_value_references(value)
    }
    fn public_port_type(
        &self,
        target: InstanceHandle,
        signature: &blueprint_definition::PublicInterfaceSignature,
        port: &PortDeclaration,
    ) -> RuntimeResult<ValueType> {
        let record = self.instance(target)?;
        let resolved = record
            .endpoints
            .get(&signature.qualified.export)
            .map(|endpoint| &endpoint.signature)
            .or_else(|| {
                record
                    .program
                    .public_signatures
                    .get(&signature.qualified.export)
            });
        if let Some(resolved) = resolved {
            return resolved
                .inputs
                .iter()
                .chain(&resolved.outputs)
                .find(|compiled| compiled.id == port.id && compiled.name == port.name)
                .map(|compiled| compiled.ty.clone())
                .ok_or_else(|| invalid("public stable port differs from compiled typed contract"));
        }
        port_type(port.data_type)
    }
    fn public_arguments(
        &mut self,
        target: InstanceHandle,
        signature: &blueprint_definition::PublicInterfaceSignature,
        ports: &[PortDeclaration],
        values: &NamedValues,
    ) -> RuntimeResult<NamedValues> {
        if values.len() != ports.len() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "public port count mismatch",
            ));
        }
        // Validate by borrowing before copying scalar Strings or projecting the
        // map. Owned normalization below moves exact-type Strings thereafter.
        for port in ports {
            let value = values
                .get(&port.id)
                .ok_or_else(|| invalid("public stable port is missing"))?;
            self.public_value(value)?;
            let expected = self.public_port_type(target, signature, port)?;
            if !expected.can_cast_from(&value.value_type()) {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::TypeMismatch,
                    "public full type differs",
                ));
            }
            if matches!(expected, ValueType::Typed(_)) {
                validate_typed_value(
                    &self.instance(target)?.program.types,
                    &expected,
                    value,
                    self.value_limits(),
                )
                .map_err(|error| RuntimeError::new(RuntimeErrorKind::TypeMismatch, error))?;
            }
        }
        let copy = values.values().try_fold(
            values
                .len()
                .saturating_mul(std::mem::size_of::<(blueprint_definition::PortId, Value)>() + 128),
            |bytes, value| {
                let string = match value {
                    Value::Str(text)
                    | Value::Text(text)
                    | Value::Name(text)
                    | Value::Object(text) => text.len(),
                    _ => 0,
                };
                bytes.checked_add(string).ok_or_else(|| {
                    RuntimeError::new(RuntimeErrorKind::Budget, "public argument copy overflow")
                })
            },
        )?;
        let _copy_credit = if copy == 0 {
            None
        } else {
            Some(self.reserve_bytes_copy(target.owner, copy)?)
        };
        ports
            .iter()
            .map(|port| {
                let value = values.get(&port.id).ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::TypeMismatch,
                        "public stable port is missing",
                    )
                })?;
                self.public_value(value)?;
                Ok((port.id, {
                    let expected = self.public_port_type(target, signature, port)?;
                    let value = checked_value(&expected, value.clone())?;
                    if matches!(expected, ValueType::Typed(_)) {
                        validate_typed_value(
                            &self.instance(target)?.program.types,
                            &expected,
                            &value,
                            self.value_limits(),
                        )
                        .map_err(|m| RuntimeError::new(RuntimeErrorKind::TypeMismatch, m))?;
                    }
                    value
                }))
            })
            .collect()
    }
    pub fn get_public_property(&mut self, lease: &PublicEndpointLease) -> RuntimeResult<Value> {
        if lease.payload.preparing_setter {
            return Err(invalid(
                "Preparing permission is only for the parent property setter",
            ));
        }
        let export = self.validate_endpoint(lease)?;
        let CompiledPublicImplementation::Property { variable } = export.implementation else {
            return Err(invalid("public endpoint is not a property"));
        };
        let value = self.variable(lease.payload.target, variable)?;
        self.public_value(&value)?;
        let value = checked_value(
            &self.public_port_type(
                lease.payload.target,
                &lease.payload.signature,
                &lease.payload.signature.outputs[0],
            )?,
            value,
        )?;
        self.admit_single_value(lease.payload.caller, value)
    }
    /// Private Number-only seam for trusted public-property library dispatch.
    /// Inspect the real borrowed variable before copying anything. In particular,
    /// a hostile Text value cannot cause an unbounded clone before type rejection.
    pub(crate) fn public_ui_number(&self, lease: &PublicEndpointLease) -> RuntimeResult<f64> {
        let variable = self.public_ui_number_variable(lease, false)?;
        let record = self.instance(lease.payload.target)?;
        let Some(Value::Float(number)) = record.variables.get(&variable) else {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "public UI property value is not Number",
            ));
        };
        if !number.is_finite() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "public UI property Number is not finite",
            ));
        }
        Ok(*number)
    }
    fn public_ui_number_variable(
        &self,
        lease: &PublicEndpointLease,
        writable: bool,
    ) -> RuntimeResult<blueprint_definition::VariableId> {
        if lease.payload.preparing_setter
            || lease.payload.source.kind != ResourceKind::Ui
            || lease.payload.definition_source.is_none()
            || lease.payload.binding_owner.is_none()
            || lease.payload.compiled_signature.is_none()
        {
            return Err(invalid(
                "public UI property requires a complete Ready endpoint lease",
            ));
        }
        let export = self.validate_endpoint(lease)?;
        let target = self.instance(lease.payload.target)?;
        let owner = self.owners.get(self.run, lease.payload.target.owner)?;
        if owner.kind != OwnerKind::Ui || owner.state != OwnerState::Ready {
            return Err(invalid("public UI property requires a Ready UI Owner"));
        }
        let Some(plan) = target.binding_plan.as_ref() else {
            return Err(invalid(
                "public UI property requires the actual target binding plan",
            ));
        };
        if plan.endpoint_source != lease.payload.source
            || Some(plan.definition_source) != lease.payload.definition_source
            || Some(plan.binding_owner) != lease.payload.binding_owner
            || target.source_resource != Some(plan.endpoint_source)
        {
            return Err(invalid(
                "public UI property target plan differs from endpoint lease",
            ));
        }
        let CompiledPublicImplementation::Property { variable } = export.implementation else {
            return Err(invalid(
                "public UI endpoint is not a variable-backed Property",
            ));
        };
        let signature = lease.payload.compiled_signature.as_ref().unwrap();
        if lease.payload.signature.kind != InterfaceKind::Property
            || signature.outputs.len() != 1
            || lease.payload.signature.outputs.len() != 1
            || signature.outputs[0].ty != ValueType::Float
            || lease.payload.signature.outputs[0].data_type != PinType::Number
            || signature.outputs[0].id != lease.payload.signature.outputs[0].id
            || signature.outputs[0].name != lease.payload.signature.outputs[0].name
            || target.program.variables.get(&variable).map(|(ty, _)| ty) != Some(&ValueType::Float)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "public UI property signature is not Number",
            ));
        }
        if writable
            && (signature.inputs.len() != 1
                || lease.payload.signature.inputs.len() != 1
                || signature.inputs[0].ty != ValueType::Float
                || lease.payload.signature.inputs[0].data_type != PinType::Number
                || signature.inputs[0].id != lease.payload.signature.inputs[0].id
                || signature.inputs[0].name != lease.payload.signature.inputs[0].name)
        {
            return Err(invalid("public UI Number property is read-only"));
        }
        Ok(variable)
    }
    #[cfg(test)]
    pub(crate) fn begin_public_request(
        &mut self,
        scope: InvocationScope,
        lease: PublicEndpointLease,
        values: NamedValues,
    ) -> RuntimeResult<HostTaskHandle> {
        self.begin_public_request_at(scope, None, lease, values)
    }
    pub(crate) fn begin_public_request_at(
        &mut self,
        scope: InvocationScope,
        caller_effect: Option<EffectCallId>,
        lease: PublicEndpointLease,
        values: NamedValues,
    ) -> RuntimeResult<HostTaskHandle> {
        if caller_effect
            .as_ref()
            .is_some_and(|call| call.invocation != scope.invocation)
        {
            return Err(invalid("public effect invocation differs from caller"));
        }
        let mut parent = scope.task;
        let mut ancestry = BTreeSet::new();
        while let Some(request) = self.public.requests.get(&parent) {
            if !ancestry.insert(parent) || ancestry.len() >= self.execution_limits.depth {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "cross-owner call depth exceeds invocation limit",
                ));
            }
            parent = request.caller_scope.task;
        }

        if self.cleanup_owner.is_some() {
            return Err(invalid("public calls are forbidden during cleanup"));
        }
        scope
            .validate()
            .map_err(|m| RuntimeError::new(RuntimeErrorKind::Protocol, m))?;
        if scope.instance != lease.payload.caller {
            return Err(invalid("public caller scope mismatch"));
        }
        let implementation = self.validate_endpoint(&lease)?.implementation.clone();
        let kind = lease.payload.signature.kind;
        let values = self.public_arguments(
            lease.payload.target,
            &lease.payload.signature,
            &lease.payload.signature.inputs,
            &values,
        )?;
        let values = self.admit_named_values(lease.payload.target, values)?;
        let synchronous = matches!(implementation, CompiledPublicImplementation::Entry { .. })
            && kind != InterfaceKind::Task;
        let overhead = lease_bytes(&lease)
            .saturating_add(std::mem::size_of::<PublicRequest>())
            .saturating_add(
                RECEIPT_RESERVE
                    + std::mem::size_of::<HostTaskHandle>()
                    + std::mem::size_of::<bool>(),
            )
            .saturating_add(crate::events::values_bytes(&values)?);
        let overhead = overhead.saturating_add(if synchronous {
            std::mem::size_of::<HostTaskHandle>()
                + std::mem::size_of::<InvocationScope>()
                + std::mem::size_of::<crate::debug_calls::SyncDebugReturn>()
        } else {
            0
        });
        if self.public.tickets.len() >= self.limits.tasks
            || self
                .live_bytes()
                .saturating_add(self.inflight_bytes(&scope))
                .saturating_add(overhead)
                > self.limits.live_bytes
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "public registry capacity exceeded",
            ));
        }
        if lease.payload.preparing_setter {
            let CompiledPublicImplementation::Property { variable } = implementation else {
                return Err(invalid(
                    "Preparing lease is only for variable-backed Property",
                ));
            };
            if self.public.immediate.len() >= self.limits.tasks {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "Preparing property receipt capacity exceeded",
                ));
            }
            let value = values
                .values()
                .next()
                .cloned()
                .ok_or_else(|| invalid("Preparing setter requires one value"))?;
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            };
            self.set_variable(lease.payload.target, variable, value)?;
            self.public.immediate.insert(ticket, lease);
            self.public.tickets.insert(ticket, false);
            return Ok(ticket);
        }
        let missing_caller = usize::from(!self.scheduler.tasks.contains_key(&scope.task));
        if self.total_task_count().saturating_add(1 + missing_caller) > self.limits.tasks
            || self.scheduler.ready_count() >= self.limits.ready_items
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "public call capacity exceeded",
            ));
        }
        let task = SystemIdGenerator.generate();
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        let target_scope = InvocationScope {
            run: self.run,
            owner: lease.payload.target.owner,
            instance: lease.payload.target,
            invocation: SystemIdGenerator.generate(),
            task,
        };
        let work = match implementation {
            CompiledPublicImplementation::Property { .. } => PublicWork::Property(
                values
                    .values()
                    .next()
                    .cloned()
                    .ok_or_else(|| invalid("public setter requires one input"))?,
            ),
            CompiledPublicImplementation::Event { event, port_map } => {
                let mapped = values
                    .iter()
                    .map(|(port, value)| {
                        port_map
                            .get(port)
                            .map(|local| (*local, value.clone()))
                            .ok_or_else(|| invalid("public event port mapping is missing"))
                    })
                    .collect::<RuntimeResult<NamedValues>>()?;
                crate::session::validate_program_arguments(
                    &self.instance(lease.payload.target)?.program,
                    &self.instance(lease.payload.target)?.program.event_schemas[&event],
                    &mapped,
                    self.value_limits(),
                )?;
                PublicWork::Event(mapped)
            }
            CompiledPublicImplementation::Entry { entry } => {
                let prepared = self.instance(lease.payload.target)?.prepared.clone();
                let mut vm = if kind == InterfaceKind::Task {
                    ProgramInvocation::new_prepared(
                        prepared,
                        entry,
                        target_scope,
                        values,
                        self.execution_limits,
                    )
                } else {
                    ProgramInvocation::new_public_synchronous_prepared(
                        prepared,
                        entry,
                        target_scope,
                        values,
                        self.execution_limits,
                    )
                }
                .map_err(crate::instance::invocation_constructor_error)?;
                self.configure_task_debug(lease.payload.target, &mut vm)?;
                if self
                    .live_bytes()
                    .saturating_add(self.inflight_bytes(&scope))
                    .saturating_add(overhead)
                    .saturating_add(vm.retained_bytes())
                    > self.limits.live_bytes
                {
                    return Err(RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "public invocation allocation exceeded",
                    ));
                }
                self.scheduler.tasks.insert(
                    task,
                    RuntimeTask {
                        vm,
                        scope: target_scope,
                    },
                );
                PublicWork::Vm
            }
        };
        self.public.requests.insert(
            task,
            PublicRequest {
                lease,
                caller_scope: scope,
                ticket,
                target_scope,
                caller_effect,
                work,
                library_origin: None,
            },
        );
        self.public.tickets.insert(ticket, false);
        if synchronous {
            self.public.sync_receipts.insert(ticket, scope);
            if self.debug.stepping == Some(scope) {
                let (command, granularity) = self
                    .debug
                    .command
                    .filter(|(caller, _, _)| *caller == scope)
                    .map_or(
                        (DebugCommand::StepInto, None),
                        |(_, command, granularity)| (command, granularity),
                    );
                self.debug.cross_steps.insert(
                    task,
                    crate::debug_calls::SyncDebugReturn {
                        caller: scope,
                        ticket,
                        command,
                        granularity,
                    },
                );
            }
        }
        self.scheduler
            .enqueue(target_scope.owner.owner, ReadyWork { task, resume: None });
        Ok(ticket)
    }
    pub(crate) fn process_public_work(
        &mut self,
        task: TaskId,
        host: &dyn HostDispatcher,
    ) -> Option<RuntimeResult<()>> {
        if matches!(self.public.requests.get(&task)?.work, PublicWork::Vm) {
            return None;
        }
        let request = self.public.requests.remove(&task).unwrap();
        let result = (|| {
            if let Some(original) = request.library_origin {
                self.authorize_public_number_work(original, request.ticket, host)?;
            }
            if request.caller_scope.instance != request.lease.payload.caller
                || request.target_scope.instance != request.lease.payload.target
                || request.caller_scope.run != self.run
                || request.target_scope.run != self.run
            {
                return Err(invalid("public request scope changed"));
            }
            let export = self.validate_endpoint(&request.lease)?;
            match (&export.implementation, &request.work) {
                (
                    CompiledPublicImplementation::Property { variable },
                    PublicWork::Property(value),
                ) => self.set_variable(request.lease.payload.target, *variable, value.clone()),
                (CompiledPublicImplementation::Event { event, .. }, PublicWork::Event(values)) => {
                    self.emit(request.lease.payload.target, *event, values.clone())
                        .map(|_| ())
                }
                _ => Err(invalid("public work implementation changed")),
            }
        })();
        if let Some(original) = request.library_origin {
            self.acknowledge_public_number_work(original, request.ticket, result);
            return Some(Ok(()));
        }
        let completion = result.map(|_| HostValues::new());
        self.queue_public_reply(request.ticket, completion);
        self.flush_public_replies();
        Some(Ok(()))
    }
    pub(crate) fn finish_public_vm(
        &mut self,
        task: TaskId,
        result: Result<NamedValues, String>,
    ) -> bool {
        let Some(request) = self.public.requests.remove(&task) else {
            return false;
        };
        let output = result
            .map_err(|message| RuntimeError::new(RuntimeErrorKind::Host, message))
            .and_then(|values| {
                self.validate_endpoint(&request.lease)?;
                let values = self.public_arguments(
                    request.lease.payload.target,
                    &request.lease.payload.signature,
                    &request.lease.payload.signature.outputs,
                    &values,
                )?;
                let values = self.admit_named_values(request.caller_scope.instance, values)?;
                Ok(values
                    .into_iter()
                    .map(|(port, value)| (port.to_string(), value))
                    .collect())
            });
        self.queue_public_reply(request.ticket, output);
        self.flush_public_replies();
        true
    }
    pub(crate) fn cancel_public_ticket(
        &mut self,
        ticket: HostTaskHandle,
        host: &mut dyn HostDispatcher,
    ) -> bool {
        let public = self.public.tickets.remove(&ticket).is_some();
        self.public.replies.remove(&ticket);
        self.public.immediate.remove(&ticket);
        self.public.sync_receipts.remove(&ticket);
        let tasks = self
            .public
            .requests
            .iter()
            .filter(|(_, request)| request.ticket == ticket)
            .map(|(task, _)| *task)
            .collect::<Vec<_>>();
        for task in tasks {
            self.retain_debug_task_cancellation(task);
            self.public.requests.remove(&task);
            self.cancel_runtime_task(task, host);
        }
        public
    }
    pub fn subscribe_public_signal(
        &mut self,
        lease: PublicEndpointLease,
        receiver_event: blueprint_definition::EventId,
    ) -> RuntimeResult<()> {
        let export = self.validate_endpoint(&lease)?;
        let CompiledPublicImplementation::Event { .. } = export.implementation else {
            return Err(invalid("public signal endpoint is not an Event"));
        };
        let schema = self
            .instance(lease.payload.caller)?
            .program
            .event_schemas
            .get(&receiver_event)
            .ok_or_else(|| invalid("receiver local Event is undeclared"))?;
        if schema.len() != export.signature.inputs.len() {
            return Err(invalid("signal receiver signature differs"));
        }
        let mut ports = BTreeMap::new();
        for (foreign, local) in export.signature.inputs.iter().zip(schema) {
            if foreign.name != local.name
                || self.public_port_type(lease.payload.target, &lease.payload.signature, foreign)?
                    != local.ty
            {
                return Err(invalid("signal port mapping type/name differs"));
            }
            ports.insert(foreign.id, local.id);
        }
        if self.public.subscriptions.iter().any(|subscription| {
            subscription.lease.payload.caller == lease.payload.caller
                && subscription.lease.payload.target == lease.payload.target
                && subscription.lease.payload.import == lease.payload.import
                && subscription.receiver_event == receiver_event
        }) {
            return Ok(());
        }
        if self
            .public
            .subscriptions
            .len()
            .saturating_add(self.scheduler.waiters.len())
            >= self.limits.waiters
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "public signal subscription capacity exceeded",
            ));
        }
        let subscription = Subscription {
            lease,
            receiver_event,
            ports,
        };
        let bytes = lease_bytes(&subscription.lease)
            .saturating_add(std::mem::size_of::<Subscription>())
            .saturating_add(subscription.ports.len().saturating_mul(64));
        if self.live_bytes().saturating_add(bytes) > self.limits.live_bytes {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "public subscription allocation exceeded",
            ));
        }
        self.public.subscriptions.push(subscription);
        Ok(())
    }
    pub(crate) fn forward_public_signal(
        &mut self,
        source: InstanceHandle,
        event: blueprint_definition::EventId,
        values: &NamedValues,
    ) -> RuntimeResult<()> {
        let mut numeric = blueprint::values_require_numeric(
            &self.instance(source)?.program.types,
            values.values(),
        );
        for subscription in &self.public.subscriptions {
            if subscription.lease.payload.target != source {
                continue;
            }
            let Ok(export) = self.validate_endpoint(&subscription.lease) else {
                continue;
            };
            let CompiledPublicImplementation::Event { event: local, .. } = export.implementation
            else {
                continue;
            };
            if local != event {
                continue;
            }
            let Ok(receiver) = self.instance(subscription.lease.payload.caller) else {
                continue;
            };
            numeric |= blueprint::values_require_numeric(&receiver.program.types, values.values());
        }
        let _subscription_credit = if self.contains_library_values(values.values())? || numeric {
            let bytes = self
                .public
                .subscriptions
                .iter()
                .try_fold(0usize, |bytes, subscription| {
                    bytes
                        .checked_add(lease_bytes(&subscription.lease))
                        .and_then(|bytes| {
                            bytes.checked_add(crate::events::values_bytes(values).ok()?)
                        })
                        .and_then(|bytes| bytes.checked_add(subscription.ports.len() * 128 + 256))
                })
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "public signal projection overflow",
                    )
                })?;
            if bytes == 0 {
                None
            } else {
                Some(self.reserve_bytes_copy(source.owner, bytes)?)
            }
        } else {
            None
        };
        let subscriptions = self.public.subscriptions.clone();
        let mut deliveries = Vec::new();
        for subscription in subscriptions
            .into_iter()
            .filter(|subscription| subscription.lease.payload.target == source)
        {
            let Ok(export) = self.validate_endpoint(&subscription.lease) else {
                continue;
            };
            let CompiledPublicImplementation::Event {
                event: local,
                ref port_map,
            } = export.implementation
            else {
                continue;
            };
            if local != event {
                continue;
            }
            let mut payload = NamedValues::new();
            for (foreign, local) in port_map {
                let value = values
                    .get(&local)
                    .ok_or_else(|| invalid("public signal local port is missing"))?;
                self.public_value(value)?;
                payload.insert(subscription.ports[&foreign], value.clone());
            }
            deliveries.push((
                subscription.lease.payload.caller,
                subscription.receiver_event,
                payload,
            ));
        }
        if self.events.events.len().saturating_add(deliveries.len()) > self.limits.queued_events {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "complete public signal fanout exceeds queue budget",
            ));
        }
        let library = deliveries
            .iter()
            .try_fold(false, |found, (_, _, payload)| {
                self.contains_library_values(payload.values())
                    .map(|present| found || present)
            })?;
        let _fanout_credit = if library || numeric {
            let bytes = deliveries
                .iter()
                .try_fold(0usize, |bytes, (_, _, payload)| {
                    bytes.checked_add(crate::events::values_bytes(payload).ok()?.saturating_add(
                        std::mem::size_of::<(
                            InstanceHandle,
                            blueprint_definition::EventId,
                            NamedValues,
                        )>() + 128,
                    ))
                })
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "public signal fanout size overflow",
                    )
                })?;
            if self
                .events
                .last_sequence
                .checked_add(deliveries.len() as u64)
                .is_none()
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "public signal sequence exceeded",
                ));
            }
            Some(self.reserve_bytes_copy(source.owner, bytes)?)
        } else {
            None
        };
        if library || numeric {
            // All receivers accept their canonical candidate before the first
            // queue write. A later receiver rejection cannot deliver a prefix.
            for (receiver, event, payload) in &mut deliveries {
                if self.owners.get(self.run, receiver.owner)?.state != OwnerState::Ready {
                    return Err(invalid("public signal receiver is not ready"));
                }
                let record = self.instance(*receiver)?;
                let schema = record
                    .program
                    .event_schemas
                    .get(event)
                    .ok_or_else(|| invalid("public signal receiver event is missing"))?;
                crate::session::validate_program_arguments(
                    &record.program,
                    schema,
                    payload,
                    self.value_limits(),
                )?;
                *payload = self.admit_named_values(*receiver, std::mem::take(payload))?;
            }
            let bytes = deliveries
                .iter()
                .try_fold(0usize, |bytes, (_, _, payload)| {
                    bytes.checked_add(crate::events::values_bytes(payload).ok()?)
                })
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "public signal fanout size overflow",
                    )
                })?;
            if self
                .live_bytes()
                .checked_add(bytes)
                .is_none_or(|bytes| bytes > self.limits.live_bytes)
                || deliveries.iter().any(|(_, _, payload)| {
                    crate::events::values_bytes(payload)
                        .map_or(true, |bytes| bytes > self.limits.event_bytes)
                })
            {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "public signal fanout payload exceeds capacity",
                ));
            }
        }
        for (receiver, event, payload) in deliveries {
            self.emit_local(receiver, event, payload)?;
        }
        Ok(())
    }
    pub(crate) fn retire_public_owners(
        &mut self,
        owners: &BTreeSet<OwnerId>,
        host: &mut dyn HostDispatcher,
    ) {
        if let Ok(epoch) = self.next_query_epoch() {
            self.query_epoch = epoch;
        } else {
            self.state = RunState::Faulted;
            self.diagnose(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "runtime query epoch exhausted during retirement",
            ));
        }
        self.public.subscriptions.retain(|subscription| {
            !owners.contains(&subscription.lease.payload.caller.owner.owner)
                && !owners.contains(&subscription.lease.payload.target.owner.owner)
        });
        let pending = self
            .public
            .immediate
            .iter()
            .filter(|(_, lease)| {
                owners.contains(&lease.payload.target.owner.owner)
                    || owners.contains(&lease.payload.caller.owner.owner)
            })
            .map(|(ticket, _)| *ticket)
            .collect::<Vec<_>>();
        for ticket in pending {
            self.public.immediate.remove(&ticket);
            if !owners.contains(&ticket.instance.owner.owner) {
                self.queue_public_reply(ticket, Err(invalid("Preparing public target closed")));
            }
        }
        let tasks = self
            .public
            .requests
            .iter()
            .filter(|(_, request)| {
                owners.contains(&request.lease.payload.target.owner.owner)
                    || owners.contains(&request.lease.payload.caller.owner.owner)
            })
            .map(|(task, _)| *task)
            .collect::<Vec<_>>();
        for task in tasks {
            if let Some(request) = self.public.requests.remove(&task) {
                self.cancel_runtime_task(task, host);
                if !owners.contains(&request.lease.payload.caller.owner.owner) {
                    if let Some(original) = request.library_origin {
                        self.acknowledge_public_number_work(
                            original,
                            request.ticket,
                            Err(invalid("public target closed")),
                        );
                    } else {
                        self.queue_public_reply(
                            request.ticket,
                            Err(invalid("public target closed")),
                        );
                    }
                }
            }
        }
        self.public
            .replies
            .retain(|ticket, _| !owners.contains(&ticket.instance.owner.owner));
        self.public
            .library_number_tasks
            .retain(|_, record| !owners.contains(&record.scope.owner.owner));
        self.debug
            .cross_steps
            .retain(|_, step| !owners.contains(&step.caller.owner.owner));
    }
    pub(crate) fn retire_public_receipts(&mut self, owners: &BTreeSet<OwnerId>) {
        // Caller VMs cancel their accepted public receipts before this final sweep.
        // Dropping ownership earlier would misroute an enqueued return to the platform.
        self.public
            .tickets
            .retain(|ticket, _| !owners.contains(&ticket.instance.owner.owner));
        self.public
            .sync_receipts
            .retain(|_, scope| !owners.contains(&scope.owner.owner));
    }
    pub(crate) fn finish_preparing_public_receipt(&mut self, ticket: HostTaskHandle) {
        if let Some(lease) = self.public.immediate.remove(&ticket) {
            let result = self.validate_endpoint(&lease).map(|_| HostValues::new());
            self.queue_public_reply(ticket, result);
            self.flush_public_replies();
        }
    }
    pub(crate) fn flush_public_replies(&mut self) {
        let tickets = self.public.replies.keys().copied().collect::<Vec<_>>();
        for ticket in tickets {
            if self.scheduler.ready_count() >= self.limits.ready_items {
                break;
            }
            if self.instance(ticket.instance).is_err() {
                self.public.replies.remove(&ticket);
                self.public.tickets.remove(&ticket);
                continue;
            }
            let mut result = self.public.replies.remove(&ticket).unwrap();
            // Transfer the reserved receipt budget into the ready payload, keeping
            // only the exact public-ticket identity until actual VM consumption.
            self.public.tickets.insert(ticket, true);
            // A returned Owner/Instance can retire while its completion waits for capacity.
            // Convert that result to an error rather than abandoning a live caller ticket.
            if let Ok(values) = &result
                && values
                    .values()
                    .any(|value| self.public_value(value).is_err())
            {
                result = Err(invalid("public completion contains a retired reference"));
            }
            // Route by the actual suspended VM, never by a caller-supplied flag.
            // The original ticket/FIFO/backpressure gate remains authoritative.
            let library = self
                .scheduler
                .host_tickets
                .get(&ticket)
                .and_then(|task| self.scheduler.tasks.get(task))
                .is_some_and(|task| task.vm.suspended_library_call().is_some());
            let completion = if library {
                self.complete_library_task(ticket, result.clone().map_err(public_library_error))
            } else {
                self.complete_host_task(ticket, result.clone().map_err(|error| error.to_string()))
            };
            match completion {
                Ok(()) => {}
                Err(error) if error.kind == RuntimeErrorKind::Budget => {
                    self.public.tickets.insert(ticket, false);
                    self.public.replies.insert(ticket, result);
                    break;
                }
                Err(error) => {
                    self.public.tickets.remove(&ticket);
                    self.public.sync_receipts.remove(&ticket);
                    self.diagnose(error);
                }
            }
        }
    }
    pub(crate) fn consume_public_receipt(
        &mut self,
        scope: InvocationScope,
        ticket: HostTaskHandle,
    ) {
        if ticket.instance == scope.instance {
            self.public.tickets.remove(&ticket);
            if self.public.sync_receipts.get(&ticket) == Some(&scope) {
                self.public.sync_receipts.remove(&ticket);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn pending_caller() -> (RunSession, InstanceHandle, HostTaskHandle, TaskId) {
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        let mut host = NullHost;
        let owner = session.create_owner(OwnerKind::Scene, None).unwrap();
        let mut program = CompiledProgram::new(SourceOwner {
            project: SystemIdGenerator.generate::<OwnerId>().into_raw(),
            resource: SystemIdGenerator.generate::<OwnerId>().into_raw(),
            definition: SystemIdGenerator.generate(),
        });
        let mut graph = Graph::new();
        graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        let graph_id = SystemIdGenerator.generate();
        let entry = EntryKey::Task(SystemIdGenerator.generate());
        program.graphs.insert(graph_id, Arc::new(graph));
        program.entries.insert(
            entry,
            CompiledEntry {
                graph: graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );
        let instance = session
            .register_instance(owner, Arc::new(program), Default::default(), &host)
            .unwrap();
        session.mount_owner(owner, &mut host).unwrap();
        let task = session.start(instance, entry, Default::default()).unwrap();
        session.scheduler.ready.clear();
        session.scheduler.fair.clear();
        session.scheduler.scheduled.clear();
        let ticket = HostTaskHandle {
            instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        session.scheduler.host_tickets.insert(ticket, task);
        session.public.tickets.insert(ticket, false);
        (session, instance, ticket, task)
    }

    #[test]
    fn retained_public_reply_is_charged_and_not_lost_when_ready_queue_is_full() {
        let (mut session, instance, ticket, task) = pending_caller();
        session.limits.ready_items = 1;
        session.scheduler.enqueue(
            instance.owner.owner,
            ReadyWork {
                task: SystemIdGenerator.generate(),
                resume: None,
            },
        );
        let before = session.live_bytes();
        session.queue_public_reply(
            ticket,
            Ok(BTreeMap::from([(
                "out".into(),
                Value::Str("x".repeat(512)),
            )])),
        );
        assert!(session.live_bytes() > before);
        session.flush_public_replies();
        assert!(session.public.replies.contains_key(&ticket));
        assert!(session.scheduler.host_tickets.contains_key(&ticket));
        session.scheduler.ready.clear();
        session.scheduler.fair.clear();
        session.scheduler.scheduled.clear();
        session.flush_public_replies();
        assert!(session.public.replies.is_empty());
        assert_eq!(session.public.tickets.get(&ticket), Some(&true));
        assert!(!session.scheduler.host_tickets.contains_key(&ticket));
        assert_eq!(session.scheduler.ready[&instance.owner.owner][0].task, task);
        assert!(matches!(
            session.scheduler.ready[&instance.owner.owner][0].resume,
            Some(ResumePayload::HostTask { result: Ok(_), .. })
        ));
        let scope = session.scheduler.tasks[&task].scope;
        session.consume_public_receipt(scope, ticket);
        assert!(session.public.tickets.is_empty());
    }

    #[test]
    fn public_reply_budget_fault_is_deliverable_and_closing_caller_reclaims_registry() {
        let (mut session, instance, ticket, _) = pending_caller();
        session.limits.live_bytes = session.live_bytes();
        session.queue_public_reply(
            ticket,
            Ok(BTreeMap::from([(
                "out".into(),
                Value::Str("x".repeat(512)),
            )])),
        );
        assert_eq!(
            session.public.replies[&ticket].as_ref().unwrap_err().kind,
            RuntimeErrorKind::Budget
        );
        session.flush_public_replies();
        assert!(session.public.replies.is_empty());
        assert_eq!(session.public.tickets.get(&ticket), Some(&true));
        assert!(matches!(
            session.scheduler.ready[&instance.owner.owner][0].resume,
            Some(ResumePayload::HostTask { result: Err(_), .. })
        ));
        // Closing reclaims both an enqueued original return and a distinct retained
        // reply, without requiring a caller resume or another scheduler tick.
        let retained = HostTaskHandle {
            task: SystemIdGenerator.generate(),
            ..ticket
        };
        session.public.tickets.insert(retained, false);
        session.queue_public_reply(retained, Err(invalid("failed")));
        session
            .destroy_owner(instance.owner, &mut NullHost)
            .unwrap();
        assert!(session.public.replies.is_empty());
        assert!(session.public.tickets.is_empty());
    }

    #[test]
    fn returned_reference_retired_while_reply_waits_resumes_caller_with_error() {
        let (mut session, instance, ticket, _) = pending_caller();
        let target = session.create_owner(OwnerKind::Ui, None).unwrap();
        session.queue_public_reply(
            ticket,
            Ok(BTreeMap::from([(
                "out".into(),
                Value::Handle(RuntimeHandle::Owner(target)),
            )])),
        );
        session.destroy_owner(target, &mut NullHost).unwrap();
        session.flush_public_replies();
        assert!(session.public.replies.is_empty());
        assert_eq!(session.public.tickets.get(&ticket), Some(&true));
        assert!(matches!(
            session.scheduler.ready[&instance.owner.owner][0].resume,
            Some(ResumePayload::HostTask { result: Err(_), .. })
        ));
        session
            .destroy_owner(instance.owner, &mut NullHost)
            .unwrap();
        assert!(session.public.tickets.is_empty());
        assert!(
            session
                .scheduler
                .ready
                .values()
                .all(|queue| queue.is_empty())
        );
    }
}

#[cfg(test)]
#[path = "public_number_tests.rs"]
mod number_tests;
