use crate::events::value_bytes;
use crate::{RuntimeError, RuntimeErrorKind, RuntimeResult};
use blueprint::*;
use blueprint_definition::{BindingId, VariableId};
use std::{collections::BTreeMap, sync::Arc};

pub(crate) struct BehaviorInstance {
    pub handle: InstanceHandle,
    pub program: Arc<CompiledProgram>,
    pub variables: BTreeMap<VariableId, Value>,
    pub bindings: BTreeMap<BindingId, Value>,
    pub variable_bytes: usize,
    pub plan_bytes: usize,
    pub state_epoch: u64,
    pub faulted: bool,
    pub faults: usize,
    pub source_resource: Option<FrozenResourceRef>,
    pub binding_plan: Option<InstanceBindingPlan>,
    pub endpoints: BTreeMap<blueprint_definition::ExportId, ResolvedPublicEndpoint>,
}
impl BehaviorInstance {
    pub fn new(
        handle: InstanceHandle,
        program: Arc<CompiledProgram>,
        overrides: BTreeMap<VariableId, Value>,
        bindings: BTreeMap<BindingId, Value>,
        count_limit: usize,
        bytes_limit: usize,
    ) -> RuntimeResult<Self> {
        let variable_bindings = program.variable_bindings.clone();
        Self::new_with_variable_bindings(
            handle,
            program,
            overrides,
            bindings,
            &variable_bindings,
            count_limit,
            bytes_limit,
        )
    }
    pub(crate) fn new_with_variable_bindings(
        handle: InstanceHandle,
        program: Arc<CompiledProgram>,
        overrides: BTreeMap<VariableId, Value>,
        bindings: BTreeMap<BindingId, Value>,
        variable_bindings: &BTreeMap<VariableId, BindingId>,
        count_limit: usize,
        bytes_limit: usize,
    ) -> RuntimeResult<Self> {
        if program.variables.len() > count_limit {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "variable count exceeded",
            ));
        }
        let mut variables = program
            .variables
            .iter()
            .map(|(id, (_, value))| (*id, value.clone()))
            .collect::<BTreeMap<_, _>>();
        for (variable, binding) in variable_bindings {
            let value = bindings
                .get(binding)
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::NotReady,
                        "variable binding initializer is unresolved",
                    )
                })?
                .clone();
            let (expected, _) = program.variables.get(variable).ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::Protocol,
                    "binding initializer variable is undeclared",
                )
            })?;
            variables.insert(*variable, checked_value(*expected, value)?);
        }
        for (id, value) in overrides {
            let (expected, _) = program.variables.get(&id).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::TypeMismatch, "unknown variable override")
            })?;
            let value = checked_value(*expected, value)?;
            variables.insert(id, value);
        }
        for (id, value) in &variables {
            let expected = program.variables[id].0;
            if matches!(expected, ValueType::Typed(_)) {
                blueprint::validate_typed_value(
                    &program.types,
                    expected,
                    value,
                    Default::default(),
                )
                .map_err(|m| RuntimeError::new(RuntimeErrorKind::TypeMismatch, m))?;
            }
        }
        let variable_bytes = variables.values().try_fold(0usize, |n, v| {
            n.checked_add(value_bytes(v)?).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "variable byte overflow")
            })
        })?;
        if variable_bytes > bytes_limit {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "variable storage exceeded",
            ));
        }
        Ok(Self {
            handle,
            program,
            variables,
            bindings,
            variable_bytes,
            plan_bytes: 0,
            state_epoch: 0,
            faulted: false,
            faults: 0,
            source_resource: None,
            binding_plan: None,
            endpoints: Default::default(),
        })
    }
    pub fn get(&self, id: VariableId) -> RuntimeResult<Value> {
        self.variables.get(&id).cloned().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "variable does not belong to this instance",
            )
        })
    }
    pub fn set(&mut self, id: VariableId, value: Value, bytes_limit: usize) -> RuntimeResult<()> {
        let (expected, _) = self.program.variables.get(&id).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::TypeMismatch,
                "variable does not belong to this instance",
            )
        })?;
        let value = checked_value(*expected, value)?;
        if matches!(expected, ValueType::Typed(_)) {
            blueprint::validate_typed_value(
                &self.program.types,
                *expected,
                &value,
                Default::default(),
            )
            .map_err(|m| RuntimeError::new(RuntimeErrorKind::TypeMismatch, m))?;
        }

        let old = self.variables.get(&id).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Protocol, "variable state missing")
        })?;
        let bytes = self
            .variable_bytes
            .checked_sub(value_bytes(old)?)
            .and_then(|n| n.checked_add(value_bytes(&value).ok()?))
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "variable storage overflow")
            })?;
        if bytes > bytes_limit {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "variable storage exceeded",
            ));
        }
        let epoch = self
            .state_epoch
            .checked_add(1)
            .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::Budget, "state epoch exhausted"))?;
        self.variables.insert(id, value);
        self.variable_bytes = bytes;
        self.state_epoch = epoch;
        Ok(())
    }
}
pub(crate) fn checked_value(expected: ValueType, value: Value) -> RuntimeResult<Value> {
    if value == Value::None
        && matches!(
            expected,
            ValueType::Object | ValueType::Any | ValueType::Handle | ValueType::Resource
        )
    {
        return Ok(Value::None);
    }
    let finite = match &value {
        Value::Float(v) => v.is_finite(),
        Value::Vector(v) => v.iter().all(|v| v.is_finite()),
        Value::Color(v) => v.iter().all(|v| v.is_finite()),
        _ => true,
    };
    if !finite || !expected.can_cast_from(value.value_type()) {
        return Err(RuntimeError::new(
            RuntimeErrorKind::TypeMismatch,
            "invalid runtime variable value",
        ));
    }
    value.cast_to(expected).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::TypeMismatch,
            "runtime variable conversion failed",
        )
    })
}
