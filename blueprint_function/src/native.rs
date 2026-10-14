use crate::*;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CallArguments {
    pub inputs: BTreeMap<String, ScalarValue>,
    pub parameters: BTreeMap<String, ScalarValue>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreparedInputs {
    pub(crate) values: BTreeMap<String, ScalarValue>,
}
impl PreparedInputs {
    pub fn get<T: BlueprintScalar>(&self, key: &str) -> NodeResult<T> {
        let value = self.values.get(key).ok_or_else(|| {
            NodeError::invalid_input("required scalar is missing").with_field(key)
        })?;
        T::from_value(value).map_err(|error| error.with_field(key))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnedOutputs {
    pub(crate) values: BTreeMap<String, ScalarValue>,
}
impl OwnedOutputs {
    pub fn from_return<R: BlueprintOutputs>(value: R, keys: &[&str]) -> NodeResult<Self> {
        let values = value.into_values()?;
        if keys.len() != values.len() || keys.iter().collect::<BTreeSet<_>>().len() != keys.len() {
            return Err(NodeError::invalid_output(
                "output keys do not match return slots",
            ));
        }
        Ok(Self {
            values: keys
                .iter()
                .zip(values)
                .map(|(key, value)| ((*key).into(), value))
                .collect(),
        })
    }
    pub fn values(&self) -> &BTreeMap<String, ScalarValue> {
        &self.values
    }
    pub fn into_values(self) -> BTreeMap<String, ScalarValue> {
        self.values
    }
}

/// This interface is implemented by the trusted Host for an already resolved
/// invocation scope and target. It accepts no caller-supplied handle surrogate.
pub trait BoundScalarQuery {
    fn get_bound_value(&self) -> NodeResult<ScalarValue>;
    fn state_epoch(&self) -> u64;
    fn read_capability(&self) -> &str {
        "cell.bound_scalar.read"
    }
}
pub trait BoundScalarEffect: BoundScalarQuery {
    fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()>;
    fn write_capability(&self) -> &str {
        "cell.bound_scalar.write"
    }
}
pub struct QueryContext<'a> {
    host: &'a dyn BoundScalarQuery,
    declared: &'a [String],
    budget: &'a RefCell<ValueBudget>,
}
impl QueryContext<'_> {
    pub fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        operation_allowed(self.declared, self.host.read_capability())?;
        self.budget.borrow_mut().begin_host_call()?;
        let value = self.host.get_bound_value()?;
        self.budget.borrow_mut().add("", &value)?;
        value
            .normalized()
            .map_err(|error| NodeError::invalid_output(error.to_string()))
    }
    pub fn state_epoch(&self) -> u64 {
        self.host.state_epoch()
    }
}
pub struct EffectContext<'a> {
    host: &'a mut dyn BoundScalarEffect,
    declared: &'a [String],
    budget: &'a RefCell<ValueBudget>,
}
impl EffectContext<'_> {
    pub fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        operation_allowed(self.declared, self.host.read_capability())?;
        self.budget.borrow_mut().begin_host_call()?;
        let value = self.host.get_bound_value()?;
        self.budget.borrow_mut().add("", &value)?;
        value
            .normalized()
            .map_err(|error| NodeError::invalid_output(error.to_string()))
    }
    pub fn state_epoch(&self) -> u64 {
        self.host.state_epoch()
    }
    pub fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()> {
        operation_allowed(self.declared, self.host.write_capability())?;
        {
            let mut budget = self.budget.borrow_mut();
            budget.begin_host_call()?;
            budget.add("", &value)?;
        }
        let value = value
            .normalized()
            .map_err(|error| NodeError::invalid_input(error.to_string()))?;
        self.host.set_bound_value(value)
    }
}

pub enum NativeCallContext<'a> {
    None,
    Query {
        host: &'a dyn BoundScalarQuery,
        capabilities: &'a BTreeSet<String>,
    },
    Effect {
        host: &'a mut dyn BoundScalarEffect,
        capabilities: &'a BTreeSet<String>,
    },
}

#[derive(Clone, Copy)]
pub enum NativeInvoker {
    Compute(fn(&PreparedInputs) -> NodeResult<OwnedOutputs>),
    BufferCompute(
        for<'a> fn(
            &buffer::PreparedInputs,
            &mut buffer::BufferContext<'a>,
        ) -> NodeResult<buffer::OwnedOutputs>,
    ),
    Query(for<'a> fn(&PreparedInputs, &QueryContext<'a>) -> NodeResult<OwnedOutputs>),
    Effect(for<'a> fn(&PreparedInputs, &mut EffectContext<'a>) -> NodeResult<OwnedOutputs>),
}
#[derive(Clone)]
pub struct NativeCallable {
    pub(crate) spec: CallableSpec,
    pub(crate) invoker: NativeInvoker,
}
impl NativeCallable {
    pub fn new(spec: CallableSpec, invoker: NativeInvoker) -> Self {
        Self { spec, invoker }
    }
    pub fn spec(&self) -> &CallableSpec {
        &self.spec
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvocationLimits {
    pub scalar_bytes: usize,
    pub total_bytes: usize,
    pub error_bytes: usize,
    pub host_calls: usize,
}
impl Default for InvocationLimits {
    fn default() -> Self {
        Self {
            scalar_bytes: 64 * 1024,
            total_bytes: 256 * 1024,
            error_bytes: 4096,
            host_calls: 64,
        }
    }
}

#[derive(Clone)]
pub struct NativeLibrary {
    spec: LibrarySpec,
    callables: BTreeMap<String, NativeCallable>,
    references: BTreeMap<String, ExactCallableRef>,
}

impl NativeLibrary {
    pub fn new(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
        implementation_release: String,
        targets: Vec<LibraryTarget>,
    ) -> NodeResult<Self> {
        Self::new_profile(
            identity,
            name,
            description,
            callables,
            implementation_release,
            targets,
            false,
        )
    }
    pub fn new_buffer(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
        implementation_release: String,
        targets: Vec<LibraryTarget>,
    ) -> NodeResult<Self> {
        Self::new_profile(
            identity,
            name,
            description,
            callables,
            implementation_release,
            targets,
            true,
        )
    }
    fn new_profile(
        identity: LibraryIdentity,
        name: String,
        description: String,
        callables: Vec<NativeCallable>,
        implementation_release: String,
        targets: Vec<LibraryTarget>,
        buffer_profile: bool,
    ) -> NodeResult<Self> {
        let spec = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
            id: identity.id,
            namespace: identity.namespace,
            version: identity.version,
            name,
            description,
            functions: callables
                .iter()
                .map(|callable| callable.spec.clone())
                .collect(),
        };
        for callable in &spec.functions {
            if buffer_profile {
                buffer::task_spec(callable)?;
            } else {
                require_scalar_contract(callable)?;
            }
        }
        spec.validate(Default::default())
            .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
        let implementation = ImplementationRef::Builtin {
            implementation_release,
            targets,
        };
        let mut registered = BTreeMap::new();
        let mut references = BTreeMap::new();
        for callable in callables {
            let correct = match callable.invoker {
                NativeInvoker::BufferCompute(_) => {
                    buffer_profile
                        && callable.spec.call_kind == CallableKind::Task
                        && callable.spec.effect == CallableEffect::Compute
                }

                NativeInvoker::Compute(_) => {
                    !buffer_profile
                        && callable.spec.effect == CallableEffect::Compute
                        && callable.spec.capabilities.is_empty()
                }
                NativeInvoker::Query(_) => {
                    callable.spec.effect == CallableEffect::Query
                        && callable.spec.call_kind == CallableKind::Function
                }
                NativeInvoker::Effect(_) => {
                    callable.spec.effect == CallableEffect::Write
                        && callable.spec.call_kind == CallableKind::Function
                }
            };
            if !correct {
                return Err(NodeError::invalid_contract(
                    "native invoker does not match effect/call/context contract",
                ));
            }
            let reference = ExactCallableRef {
                identity: CallableIdentity {
                    library: spec.identity(),
                    function_id: callable.spec.id.clone(),
                    contract_version: callable.spec.version.clone(),
                    contract_digest: contract_digest(&spec, &callable.spec.id)?,
                },
                implementation: implementation.clone(),
            };
            reference
                .validate()
                .map_err(|error| NodeError::invalid_contract(error.to_string()))?;
            references.insert(callable.spec.id.clone(), reference);
            registered.insert(callable.spec.id.clone(), callable);
        }
        // Empty libraries must still validate the exact release/target shape.
        if registered.is_empty() {
            return Err(NodeError::invalid_contract(
                "native registration requires at least one exported function",
            ));
        }
        Ok(Self {
            spec,
            callables: registered,
            references,
        })
    }

    pub fn invoke_buffer_task_exact(
        &self,
        reference: &ExactCallableRef,
        arguments: buffer::CallArguments,
        limits: buffer::BufferLimits,
    ) -> NodeResult<buffer::CompletedOutputs> {
        let id = &reference.identity.function_id;
        if self.references.get(id) != Some(reference) {
            return Err(NodeError::sdk(
                NodeErrorKind::IdentityMismatch,
                "buffer contract/implementation differs from registration",
            ));
        }
        let ImplementationRef::Builtin { targets, .. } = &reference.implementation else {
            return Err(NodeError::invalid_contract(
                "buffer direct call requires builtin registration",
            ));
        };
        let target = if cfg!(target_arch = "wasm32") {
            LibraryTarget::Web
        } else {
            LibraryTarget::Native
        };
        if !targets.contains(&target) {
            return Err(NodeError::sdk(
                NodeErrorKind::UnsupportedCall,
                "buffer implementation target unavailable",
            ));
        }
        let callable = &self.callables[id];
        let host = buffer::HostCall::prepare(&callable.spec, arguments, limits)?;
        buffer::execute(callable, host)
    }
    pub fn spec(&self) -> &LibrarySpec {
        &self.spec
    }

    pub fn exact_ref(&self, function_id: &str) -> NodeResult<ExactCallableRef> {
        self.references.get(function_id).cloned().ok_or_else(|| {
            NodeError::invalid_contract("function is absent from registered library")
        })
    }

    /// Synchronous entry is deliberately unavailable for Task contracts. A later
    /// task executor must own their scheduling, cancellation and resource scope.
    pub fn invoke_exact(
        &self,
        reference: &ExactCallableRef,
        arguments: CallArguments,
        context: NativeCallContext<'_>,
        limits: InvocationLimits,
    ) -> NodeResult<OwnedOutputs> {
        let function_id = &reference.identity.function_id;
        if self.references.get(function_id) != Some(reference) {
            return Err(NodeError::sdk(
                NodeErrorKind::IdentityMismatch,
                "callable contract or implementation differs from frozen registration",
            ));
        }
        let callable = &self.callables[function_id];
        if callable.spec.call_kind != CallableKind::Function {
            return Err(NodeError::sdk(
                NodeErrorKind::UnsupportedCall,
                "Task requires a separate asynchronous executor",
            ));
        }
        let current_target = if cfg!(target_arch = "wasm32") {
            LibraryTarget::Web
        } else {
            LibraryTarget::Native
        };
        let ImplementationRef::Builtin { targets, .. } = &reference.implementation else {
            unreachable!("native registrations only create builtin references")
        };
        if !targets.contains(&current_target) {
            return Err(NodeError::sdk(
                NodeErrorKind::UnsupportedCall,
                "registered implementation does not support the current platform",
            ));
        }
        let grants = match &context {
            NativeCallContext::None => None,
            NativeCallContext::Query { capabilities, .. }
            | NativeCallContext::Effect { capabilities, .. } => Some(*capabilities),
        };
        if callable
            .spec
            .capabilities
            .iter()
            .any(|capability| grants.is_none_or(|grants| !grants.contains(capability)))
        {
            return Err(NodeError::sdk(
                NodeErrorKind::PermissionDenied,
                "required capability is not granted for this call",
            ));
        }
        let budget = RefCell::new(ValueBudget::new(limits));
        let prepared = prepare_inputs(&callable.spec, arguments, &mut budget.borrow_mut())?;
        let result = match (callable.invoker, context) {
            (NativeInvoker::Compute(invoke), NativeCallContext::None) => invoke(&prepared),
            (NativeInvoker::Query(invoke), NativeCallContext::Query { host, .. }) => {
                let epoch = host.state_epoch();
                let context = QueryContext {
                    host,
                    declared: &callable.spec.capabilities,
                    budget: &budget,
                };
                let result = invoke(&prepared, &context);
                if host.state_epoch() != epoch {
                    return Err(NodeError::context_unavailable(
                        "Host epoch changed during synchronous query",
                    ));
                }
                result
            }
            (NativeInvoker::Effect(invoke), NativeCallContext::Effect { host, .. }) => {
                let mut context = EffectContext {
                    host,
                    declared: &callable.spec.capabilities,
                    budget: &budget,
                };
                invoke(&prepared, &mut context)
            }
            _ => {
                return Err(NodeError::context_unavailable(
                    "invoker requires the matching scoped Host context",
                ));
            }
        };
        let mut outputs = result.map_err(|error| validate_error(&callable.spec, error, limits))?;
        validate_outputs(&callable.spec, &mut outputs, &mut budget.borrow_mut())?;
        Ok(outputs)
    }
}

fn operation_allowed(declared: &[String], operation: &str) -> NodeResult<()> {
    if !declared.iter().any(|capability| capability == operation) {
        return Err(NodeError::sdk(
            NodeErrorKind::PermissionDenied,
            "bound operation is not declared by this function",
        ));
    }
    Ok(())
}

fn value_size(value: &ScalarValue, limits: InvocationLimits) -> NodeResult<usize> {
    let bytes = match value {
        ScalarValue::Boolean(_) => 1,
        ScalarValue::Integer(_) | ScalarValue::Number(_) => 8,
        ScalarValue::String(value) => value.len(),
    };
    if bytes > limits.scalar_bytes {
        return Err(NodeError::sdk(
            NodeErrorKind::BudgetExceeded,
            "scalar byte budget exceeded",
        ));
    }
    Ok(bytes)
}

pub(crate) struct ValueBudget {
    used: usize,
    host_calls: usize,
    limits: InvocationLimits,
}
impl ValueBudget {
    pub(crate) fn new(limits: InvocationLimits) -> Self {
        Self {
            used: 0,
            host_calls: 0,
            limits,
        }
    }
    fn begin_host_call(&mut self) -> NodeResult<()> {
        if self.host_calls >= self.limits.host_calls {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "Host call budget exceeded",
            ));
        }
        self.host_calls += 1;
        Ok(())
    }
    pub(crate) fn add(&mut self, key: &str, value: &ScalarValue) -> NodeResult<()> {
        let bytes = value_size(value, self.limits)?;
        self.used = self
            .used
            .checked_add(bytes)
            .and_then(|used| used.checked_add(key.len()))
            .filter(|used| *used <= self.limits.total_bytes)
            .ok_or_else(|| {
                NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "total invocation value budget exceeded",
                )
            })?;
        Ok(())
    }
}

/// The current SDK/Wire has no scoped buffer context. Reject runtime stream
/// descriptors before any scalar business invocation or transport encoding.
pub(crate) fn require_scalar_contract(spec: &CallableSpec) -> NodeResult<()> {
    if spec
        .inputs
        .iter()
        .chain(&spec.outputs)
        .any(|field| field.value_type == ScalarType::Bytes)
        || spec
            .parameters
            .iter()
            .any(|field| field.value_type == ScalarType::Bytes)
    {
        return Err(NodeError::invalid_contract(
            "bytes requires a buffer context and is unsupported by the scalar SDK/profile",
        ));
    }
    Ok(())
}

pub(crate) fn prepare_inputs(
    spec: &CallableSpec,
    arguments: CallArguments,
    budget: &mut ValueBudget,
) -> NodeResult<PreparedInputs> {
    require_scalar_contract(spec)?;
    if arguments
        .inputs
        .keys()
        .any(|key| !spec.inputs.iter().any(|field| &field.key == key))
        || arguments
            .parameters
            .keys()
            .any(|key| !spec.parameters.iter().any(|field| &field.key == key))
    {
        return Err(NodeError::invalid_input(
            "input or parameter key is not declared in its group",
        ));
    }
    let mut values = BTreeMap::new();
    let fields = spec
        .inputs
        .iter()
        .map(|field| {
            (
                &field.key,
                field.value_type,
                field.default.as_ref(),
                &field.constraints,
                &arguments.inputs,
            )
        })
        .chain(spec.parameters.iter().map(|field| {
            (
                &field.key,
                field.value_type,
                field.default.as_ref(),
                &field.constraints,
                &arguments.parameters,
            )
        }));
    for (key, ty, default, constraints, supplied) in fields {
        let value = supplied.get(key).or(default).ok_or_else(|| {
            NodeError::invalid_input("required input or parameter is missing").with_field(key)
        })?;
        budget.add(key, value)?;
        let value = constraints
            .validate_value(ty, value)
            .map_err(|error| NodeError::invalid_input(error.to_string()).with_field(key))?;
        values.insert(key.clone(), value);
    }
    Ok(PreparedInputs { values })
}

pub(crate) fn validate_outputs(
    spec: &CallableSpec,
    outputs: &mut OwnedOutputs,
    budget: &mut ValueBudget,
) -> NodeResult<()> {
    require_scalar_contract(spec)?;
    if outputs.values.len() != spec.outputs.len()
        || outputs
            .values
            .keys()
            .any(|key| !spec.outputs.iter().any(|field| &field.key == key))
    {
        return Err(NodeError::invalid_output(
            "complete output key set does not match contract",
        ));
    }
    for field in &spec.outputs {
        let value = &outputs.values[&field.key];
        budget.add(&field.key, value)?;
        let normalized = field
            .constraints
            .validate_value(field.value_type, value)
            .map_err(|error| NodeError::invalid_output(error.to_string()).with_field(&field.key))?;
        outputs.values.insert(field.key.clone(), normalized);
    }
    Ok(())
}

pub(crate) fn validate_error(
    spec: &CallableSpec,
    error: NodeError,
    limits: InvocationLimits,
) -> NodeError {
    let bytes = error
        .code()
        .len()
        .saturating_add(error.message().len())
        .saturating_add(error.field().map_or(0, str::len));
    if bytes > limits.error_bytes {
        return NodeError::sdk(
            NodeErrorKind::BudgetExceeded,
            "function error exceeds error budget",
        );
    }
    if error.kind() == NodeErrorKind::Business
        && !spec
            .errors
            .iter()
            .any(|declared| declared.code == error.code())
    {
        return NodeError::sdk(
            NodeErrorKind::UndeclaredError,
            "function returned an undeclared business error code",
        );
    }
    if error.field().is_some_and(|key| {
        !spec
            .inputs
            .iter()
            .chain(&spec.outputs)
            .any(|field| field.key == key)
            && !spec.parameters.iter().any(|field| field.key == key)
    }) {
        return NodeError::sdk(
            NodeErrorKind::UndeclaredError,
            "error field is not part of this callable contract",
        );
    }
    error
}
