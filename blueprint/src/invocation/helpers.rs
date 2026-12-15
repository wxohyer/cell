//! 蓝图调用的参数校验、规范化输入成本预留与载荷字节计量辅助函数。

use super::*;

// A visit shares the prepared Arc<Node> and input order. Its private
// evaluation stack is reserved by Frame, independent of the node size.
pub(crate) fn node_bytes(node: &Node) -> usize {
    node.id
        .len()
        .saturating_add(node.label.as_ref().map_or(0, String::len))
        .saturating_add(
            node.input_types
                .keys()
                .chain(node.output_types.keys())
                .map(String::len)
                .sum::<usize>(),
        )
        .saturating_add(
            node.inputs
                .iter()
                .map(|(pin, (node, output))| pin.len() + node.len() + output.len())
                .sum::<usize>(),
        )
        .saturating_add(match &node.kind {
            NodeKind::Const { value } => value_bytes(value),
            _ => 0,
        })
}
pub(super) fn event_target(
    inputs: &HashMap<String, Value>,
    default: InstanceHandle,
) -> Result<InstanceHandle, String> {
    match inputs.get("target") {
        None => Ok(default),
        Some(Value::Handle(RuntimeHandle::Instance(target))) => Ok(*target),
        _ => Err("event target must be a typed live instance handle".into()),
    }
}
pub(super) fn requires_asynchronous_execution(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Yield
            | NodeKind::Delay
            | NodeKind::Timeline(_)
            | NodeKind::WaitEvent { .. }
            | NodeKind::HostTask { .. }
            | NodeKind::LibraryTask { .. }
            | NodeKind::CallTask { .. }
            | NodeKind::PublicCall { .. }
            | NodeKind::SubscribePublicSignal { .. }
    )
}

pub(super) fn synchronous_execution_error(
    lifecycle: bool,
    public: bool,
    kind: &NodeKind,
) -> Option<&'static str> {
    if !requires_asynchronous_execution(kind) {
        return None;
    }
    if lifecycle {
        Some("synchronous lifecycle forbids yielding, waiting or task calls")
    } else if public && !matches!(kind, NodeKind::PublicCall { .. }) {
        Some("public synchronous invocation forbids yielding, waiting or task calls")
    } else {
        None
    }
}

pub(super) fn validate_parameters(
    values: &HostValues,
    schema: &[HostParameter],
    limit: usize,
) -> Result<(), String> {
    if values.len() != schema.len() {
        return Err("host result/arguments contain missing or undeclared parameters".into());
    }
    for port in schema {
        let value = values.get(&port.name).ok_or("host parameter is missing")?;
        validate_value(value, limit)?;
        if !port.ty.can_cast_from(&value.value_type()) {
            return Err("host parameter type is incompatible".into());
        }
        if matches!(port.ty, ValueType::Handle) && !matches!(value, Value::Handle(_))
            || matches!(port.ty, ValueType::Resource) && !matches!(value, Value::Resource(_))
        {
            return Err(
                "host reference parameter requires a non-null typed handle/resource".into(),
            );
        }
        if let Some(kind) = port.object_kind
            && !matches!(value,Value::Handle(RuntimeHandle::Object(object))if object.kind==kind)
        {
            let actual = match value {
                Value::Handle(RuntimeHandle::Object(object)) => {
                    format!("Object({:?})", object.kind)
                }
                Value::Handle(RuntimeHandle::Owner(_)) => "Owner".into(),
                Value::Handle(RuntimeHandle::Instance(_)) => "Instance".into(),
                Value::Handle(RuntimeHandle::HostTask(_)) => "HostTask".into(),
                Value::Handle(RuntimeHandle::PublicSlot(_)) => "PublicSlot".into(),
                _ => format!("non-handle({:?})", value.value_type()),
            };
            return Err(format!(
                "host object handle has the wrong declared category; parameter={}; expected=Object({kind:?}); actual={actual}",
                port.name,
            ));
        }
    }
    Ok(())
}


pub(super) fn public_target(values: &HashMap<String, Value>) -> Result<RuntimeHandle, String> {
    match values.get("target") {
        Some(Value::Handle(handle @ (RuntimeHandle::Owner(_) | RuntimeHandle::Instance(_)))) => {
            Ok(*handle)
        }
        _ => Err("public target must be a typed Owner/Instance handle".into()),
    }
}
pub fn validate_public_value(value: &Value) -> Result<(), String> {
    crate::visit_value(value, Default::default(), |value| {
        if matches!(
            value,
            Value::Handle(RuntimeHandle::Object(_) | RuntimeHandle::HostTask(_))
                | Value::Resource(_)
                | Value::Object(_)
        ) {
            return Err("private runtime objects cannot cross public interfaces".into());
        }
        Ok(())
    })?;
    Ok(())
}


pub(super) fn library_named_values(values: HostValues) -> Result<NamedValues, crate::LibraryCallError> {
    values
        .into_iter()
        .map(|(key, value)| {
            key.parse().map(|id| (id, value)).map_err(|_| {
                crate::LibraryCallError::new(
                    crate::LibraryCallErrorKind::Protocol,
                    "cell.library.port",
                    "library value key is not a stable PortId",
                )
            })
        })
        .collect()
}

impl ProgramInvocation {
    pub(super) fn canonical_owned_values(
        &self,
        expected: &[ValueType],
        values: Vec<Value>,
    ) -> Result<Vec<Value>, String> {
        let mut limits = crate::CanonicalLimits {
            value: crate::ValueVisitLimits {
                bytes: self.limits.value_bytes,
                ..Default::default()
            },
            ..Default::default()
        };
        let cost = crate::estimate_canonical_cost(
            &self.program.types,
            expected.iter().zip(values.iter()),
            limits,
            false,
        )?;
        reserve_canonical_cost(&self.budget, cost, values.iter().map(value_bytes).sum(), 0)?;
        limits.copy_bytes = cost.copy_bytes;
        limits.temporary_bytes = cost.temporary_bytes;
        let candidate =
            crate::prepare_canonical_owned(&self.program.types, expected, values, limits)
                .map_err(|e| e.message)?;
        candidate.materialize().map_err(|e| e.message)
    }
    pub(super) fn canonical_borrowed_values(
        &self,
        inputs: &[(&ValueType, &Value)],
    ) -> Result<Vec<Value>, String> {
        self.canonical_borrowed_iter(inputs.iter().copied())
    }
    pub(super) fn canonical_borrowed_iter<'a, I>(&self, inputs: I) -> Result<Vec<Value>, String>
    where
        I: Iterator<Item = (&'a ValueType, &'a Value)> + Clone,
    {
        canonical_borrowed_inputs(
            &self.program.types,
            inputs,
            &self.budget,
            self.limits.value_bytes,
        )
    }
}
// Private callers use immutable standard slice/map iterators. Public preflight
// consumes a single iterator pass and never relies on Clone stability.
pub(super) fn canonical_borrowed_inputs<'a, I>(
    table: &crate::TypeTable,
    inputs: I,
    budget: &RunBudget,
    value_limit: usize,
) -> Result<Vec<Value>, String>
where
    I: Iterator<Item = (&'a ValueType, &'a Value)> + Clone,
{
    let mut limits = crate::CanonicalLimits {
        value: crate::ValueVisitLimits {
            bytes: value_limit,
            ..Default::default()
        },
        ..Default::default()
    };
    let cost = crate::estimate_canonical_cost(table, inputs.clone(), limits, true)?;
    let roots = inputs.clone().count();
    // An already canonical batch without payload copies only needs the
    // output Vec (included in temporary_bytes). The immutable inputs were
    // fully checked above, so no type/reference arrays or recipes are needed.
    let direct = cost.rebuild_nodes == 0 && cost.copy_bytes == 0;
    let projection = if direct {
        0
    } else {
        crate::run_support::private_rows_bytes::<(&ValueType, &Value)>(roots, 0)?
    };
    reserve_canonical_cost(
        budget,
        cost,
        inputs.clone().map(|(_, value)| value_bytes(value)).sum(),
        projection,
    )?;
    if direct {
        let mut output = Vec::new();
        output
            .try_reserve_exact(roots)
            .map_err(|_| "canonical output allocation failed")?;
        output.extend(inputs.map(|(_, value)| value.clone()));
        return Ok(output);
    }
    let mut expected = Vec::new();
    expected
        .try_reserve_exact(roots)
        .map_err(|_| "canonical expected allocation failed")?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(roots)
        .map_err(|_| "canonical references allocation failed")?;
    for (ty, value) in inputs {
        expected.push(ty.clone());
        values.push(value);
    }
    limits.copy_bytes = cost.copy_bytes;
    limits.temporary_bytes = cost.temporary_bytes;
    let candidate = crate::prepare_canonical_borrowed(table, &expected, &values, limits)?;
    candidate.materialize()
}
pub(super) fn canonical_owned_arguments(
    table: &crate::TypeTable,
    schema: &[EntryPort],
    mut args: NamedValues,
    budget: &RunBudget,
    limit: usize,
) -> Result<NamedValues, String> {
    if args.len() != schema.len()
        || args
            .keys()
            .any(|id| !schema.iter().any(|port| port.id == *id))
    {
        return Err("canonical argument set differs from declared ports".into());
    }
    let mut limits = crate::CanonicalLimits {
        value: crate::ValueVisitLimits {
            bytes: limit,
            ..Default::default()
        },
        ..Default::default()
    };
    let cost = crate::estimate_canonical_cost(
        table,
        schema.iter().map(|port| (&port.ty, &args[&port.id])),
        limits,
        false,
    )?;
    let wrappers =
        crate::run_support::private_rows_bytes::<(PortId, ValueType, Value)>(schema.len(), 0)?;
    reserve_canonical_cost(budget, cost, args.values().map(value_bytes).sum(), wrappers)?;
    let expected = schema.iter().map(|p| p.ty.clone()).collect::<Vec<_>>();
    let values = schema
        .iter()
        .map(|p| args.remove(&p.id).expect("validated port"))
        .collect::<Vec<_>>();
    limits.copy_bytes = cost.copy_bytes;
    limits.temporary_bytes = cost.temporary_bytes;
    let output = crate::prepare_canonical_owned(table, &expected, values, limits)
        .map_err(|e| e.message)?
        .materialize()
        .map_err(|e| e.message)?;
    Ok(schema.iter().map(|p| p.id).zip(output).collect())
}

// Existing boundary callers separately retain value_bytes after normalization.
// Gate the full resulting capacity before creating recipes or copying payload,
// and charge the additional capacity now so that later logical retention does
// not omit spare String capacity or charge its existing logical bytes twice.
pub(super) fn reserve_canonical_cost(
    budget: &RunBudget,
    cost: crate::CanonicalCost,
    logical_retained: usize,
    projection: usize,
) -> Result<(), String> {
    let allocation = cost
        .copy_bytes
        .checked_add(cost.temporary_bytes)
        .and_then(|n| n.checked_add(projection))
        .ok_or("canonical reservation overflow")?;
    let capacity_delta = cost.retained_bytes.saturating_sub(logical_retained);
    let reservation = allocation
        .checked_add(capacity_delta)
        .ok_or("canonical capacity reservation overflow")?;
    let complete = allocation
        .checked_add(cost.retained_bytes.max(logical_retained))
        .ok_or("canonical retained reservation overflow")?;
    if complete > budget.remaining_bytes() {
        return Err("execution retained data budget exhausted".into());
    }
    budget.retain(reservation)
}

pub(super) fn clone_payload_bytes(value: &Value) -> usize {
    match value {
        Value::Str(v) | Value::Text(v) | Value::Name(v) | Value::Object(v) => v.len(),
        _ => 0,
    }
}

pub(super) fn event_input<'a>(inputs: &'a HashMap<String, Value>, port: &EntryPort) -> Option<&'a Value> {
    inputs
        .iter()
        .find(|(key, _)| key.parse::<PortId>().ok() == Some(port.id))
        .map(|(_, value)| value)
        .or_else(|| inputs.get(&port.name))
}
