use crate::events::value_bytes;
use crate::{RunSession, RuntimeError, RuntimeErrorKind, RuntimeResult};
use blueprint::BytesCopyReservation;
use blueprint::*;
use blueprint_definition::{BindingId, GraphId, VariableId};
use std::{collections::BTreeMap, sync::Arc};

pub(crate) struct BehaviorInstance {
    pub snapshots: BTreeMap<cell_id::CellId, crate::snapshot::Snapshot>,
    pub handle: InstanceHandle,
    pub program: Arc<CompiledProgram>,
    pub prepared: Arc<PreparedProgram>,
    pub variables: BTreeMap<VariableId, Value>,
    pub flow_states: BTreeMap<(GraphId, usize), FlowNodeState>,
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
        prepared: Arc<PreparedProgram>,
        overrides: BTreeMap<VariableId, Value>,
        bindings: BTreeMap<BindingId, Value>,
        count_limit: usize,
        bytes_limit: usize,
    ) -> RuntimeResult<Self> {
        let variable_bindings = prepared.program().variable_bindings.clone();
        Self::new_with_variable_bindings(
            handle,
            prepared,
            overrides,
            bindings,
            &variable_bindings,
            count_limit,
            bytes_limit,
        )
    }
    pub(crate) fn new_with_variable_bindings(
        handle: InstanceHandle,
        prepared: Arc<PreparedProgram>,
        overrides: BTreeMap<VariableId, Value>,
        bindings: BTreeMap<BindingId, Value>,
        variable_bindings: &BTreeMap<VariableId, BindingId>,
        count_limit: usize,
        bytes_limit: usize,
    ) -> RuntimeResult<Self> {
        let program = prepared.program().clone();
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
            variables.insert(*variable, checked_value(expected, value)?);
        }
        for (id, value) in overrides {
            let (expected, _) = program.variables.get(&id).ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::TypeMismatch, "unknown variable override")
            })?;
            let value = checked_value(expected, value)?;
            variables.insert(id, value);
        }
        for (id, value) in &variables {
            let expected = &program.variables[id].0;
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
            snapshots: Default::default(),
            handle,
            program,
            prepared,
            variables,
            flow_states: BTreeMap::new(),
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
    pub(crate) fn storage_bytes(&self) -> RuntimeResult<usize> {
        self.bindings.values().try_fold(
            self.variable_bytes
                .checked_add(self.plan_bytes)
                .and_then(|n| n.checked_add(Self::flow_state_bytes(self.flow_states.len())))
                .ok_or_else(|| {
                    RuntimeError::new(RuntimeErrorKind::Budget, "instance storage overflow")
                })?,
            |bytes, value| {
                bytes.checked_add(value_bytes(value)?).ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "instance binding storage overflow",
                    )
                })
            },
        )
    }
    pub(crate) fn flow_state_bytes(count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        // 为根节点预留空间，并按半满树节点估算后续增长；状态本身无堆分配。
        let slot = size_of::<((GraphId, usize), FlowNodeState)>() + 2 * size_of::<usize>();
        count
            .saturating_mul(2)
            .saturating_add(11)
            .saturating_mul(slot)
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
        let value = checked_value(expected, value)?;
        if matches!(expected, ValueType::Typed(_)) {
            blueprint::validate_typed_value(
                &self.program.types,
                expected,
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

pub(crate) struct PreparedProgramRecord {
    pub prepared: Arc<PreparedProgram>,
    pub bytes: usize,
}

impl RunSession {
    pub(crate) fn prepare_program_reserved(
        &mut self,
        owner: OwnerHandle,
        program: Arc<CompiledProgram>,
    ) -> RuntimeResult<(Arc<PreparedProgram>, Option<BytesCopyReservation>)> {
        crate::type_source_boundary::validate_program_type_sources(&program, &self.library_types)?;
        let pointer = Arc::as_ptr(&program) as usize;
        if let Some(record) = self.prepared_programs.get(&pointer) {
            if !Arc::ptr_eq(record.prepared.program(), &program) {
                return Err(RuntimeError::new(
                    RuntimeErrorKind::Protocol,
                    "prepared program identity differs from its registry key",
                ));
            }
            return Ok((record.prepared.clone(), None));
        }
        let available = self
            .limits
            .live_bytes
            .checked_sub(self.bytes_budget_live())
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "prepared candidate exceeds session capacity",
                )
            })?;
        let cost = PreparedProgram::preflight_cost(&program, available, MAX_PREPARED_SCRATCH_BYTES)
            .map_err(prepared_program_error)?;
        let bytes = cost
            .index_bytes
            .checked_add(cost.scratch_bytes)
            .and_then(|bytes| bytes.checked_add(Self::prepared_record_overhead()))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "prepared candidate reservation overflow",
                )
            })?;
        let credit = self.reserve_bytes_copy(owner, bytes)?;
        #[cfg(test)]
        {
            self.prepared_candidate_build_attempts += 1;
        }
        // preflight and preparation inspect the same immutable Arc. The guard
        // remains through variable/source canonicalization until cache publish.
        let prepared = PreparedProgram::prepare_with_index_budget(program, cost.index_bytes)
            .map_err(prepared_program_error)?;
        if prepared.index_bytes() > cost.index_bytes {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "prepared candidate exceeded reserved cost",
            ));
        }
        Ok((prepared, Some(credit)))
    }
    fn prepared_record_overhead() -> usize {
        std::mem::size_of::<(usize, PreparedProgramRecord)>() + 3 * std::mem::size_of::<usize>()
    }

    fn prepared_record_bytes(prepared: &PreparedProgram) -> RuntimeResult<usize> {
        // Reserve the registry payload and tree bookkeeping in addition to the
        // Core's conservative index reservation. Code charging is unchanged.
        prepared
            .index_bytes()
            .checked_add(Self::prepared_record_overhead())
            .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::Budget, "prepared index overflow"))
    }

    pub(crate) fn publish_prepared_instance(
        &mut self,
        record: BehaviorInstance,
    ) -> RuntimeResult<InstanceHandle> {
        let key = Arc::as_ptr(record.prepared.program()) as usize;
        let added_index = if self.prepared_programs.contains_key(&key) {
            0
        } else {
            Self::prepared_record_bytes(&record.prepared)?
        };
        if self
            .live_bytes()
            .checked_add(record.storage_bytes()?)
            .and_then(|bytes| bytes.checked_add(added_index))
            .is_none_or(|bytes| bytes > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "complete instance and prepared index storage exceeds session capacity",
            ));
        }
        // Everything fallible precedes both publications. A failed candidate
        // neither populates the registry nor consumes an instance slot.
        let handle = record.handle;
        if added_index != 0 {
            self.prepared_index_bytes += added_index;
            self.prepared_programs.insert(
                key,
                PreparedProgramRecord {
                    prepared: record.prepared.clone(),
                    bytes: added_index,
                },
            );
        }
        self.instances.insert(handle.instance, record);
        Ok(handle)
    }

    pub(crate) fn prune_prepared_programs(&mut self) {
        // Instances and active VMs own prepared Arcs, including a VM temporarily
        // outside scheduler.tasks during Host dispatch. Only cache-only records
        // may be dropped; the end-of-tick hook releases that final temporary use.
        self.prepared_programs
            .retain(|_, record| Arc::strong_count(&record.prepared) > 1);
        self.prepared_index_bytes = self
            .prepared_programs
            .values()
            .map(|record| record.bytes)
            .fold(0usize, usize::saturating_add);
    }
}
// Only the explicit constructor resource failures belong to Runtime Budget.
// Unknown validation messages remain errors, with their complete text preserved.
pub(crate) fn prepared_program_error(message: String) -> RuntimeError {
    let kind = match message.as_str() {
        "prepared program index budget exhausted"
        | "prepared graph node budget exhausted"
        | "prepared graph pin budget exhausted"
        | "prepared validation scratch budget exhausted"
        | "library capture validation exceeds structure budget"
        | "library capture validation exceeds work budget"
        | "library capture validation exceeds graph depth"
        | "library capture validation scratch overflow"
        | "library capture validation exceeds scratch/graph budget" => RuntimeErrorKind::Budget,
        _ => RuntimeErrorKind::Protocol,
    };
    RuntimeError::new(kind, message)
}

pub(crate) fn invocation_constructor_error(message: String) -> RuntimeError {
    let kind = match message.as_str() {
        "invocation private control budget exhausted"
        | "execution retained data budget exhausted"
        | "execution value size budget exhausted"
        | "execution Bytes processing budget exhausted" => RuntimeErrorKind::Budget,
        _ => RuntimeErrorKind::Protocol,
    };
    RuntimeError::new(kind, message)
}

pub(crate) fn checked_value(expected: &ValueType, value: Value) -> RuntimeResult<Value> {
    if value == Value::None
        && matches!(
            expected,
            ValueType::Object
                | ValueType::Any
                | ValueType::Handle
                | ValueType::Resource
                | ValueType::Bytes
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
    if !finite || !expected.can_cast_from(&value.value_type()) {
        return Err(RuntimeError::new(
            RuntimeErrorKind::TypeMismatch,
            "invalid runtime variable value",
        ));
    }
    // An owned value already in its target type needs no backing copy.
    if value.value_type() == *expected || *expected == ValueType::Any {
        return Ok(value);
    }
    value.cast_to(expected).ok_or_else(|| {
        RuntimeError::new(
            RuntimeErrorKind::TypeMismatch,
            "runtime variable conversion failed",
        )
    })
}
