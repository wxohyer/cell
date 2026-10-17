//! The receiver Program owns the single TypeTable. Core supplies one bounded
//! canonicalization algorithm; Runtime supplies trust/Owner and memory credit.
use crate::*;
use blueprint::*;
impl RunSession {
    pub(crate) fn admit_program_values(
        &mut self,
        owner: OwnerHandle,
        program: &CompiledProgram,
        values: Vec<Value>,
    ) -> RuntimeResult<Vec<Value>> {
        for value in &values {
            self.validate_value_for_owner(owner, value)?;
        }
        let library = self.contains_library_values(values.iter())?;
        if !library && !values_require_numeric(&program.types, values.iter()) {
            return Ok(values);
        }
        if values.len() > 256 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "canonical root budget exceeded",
            ));
        }
        // Fixed stack slots: no expected/ref/recipe Vec precedes reservation.
        let mut expected: [ValueType; 256] = std::array::from_fn(|_| ValueType::None);
        for (slot, value) in expected.iter_mut().zip(&values) {
            *slot = value.value_type();
        }
        let expected = &expected[..values.len()];
        let limits = CanonicalLimits {
            value: self.value_limits(),
            ..Default::default()
        };
        let cost =
            estimate_canonical_cost(&program.types, expected.iter().zip(&values), limits, false)
                .map_err(|error| RuntimeError::new(RuntimeErrorKind::TypeMismatch, error))?;
        let copy = cost
            .copy_bytes
            .checked_add(cost.temporary_bytes)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "canonical admission copy overflow",
                )
            })?;
        if self
            .bytes_budget_live()
            .checked_add(cost.retained_bytes)
            .and_then(|bytes| bytes.checked_add(copy + if copy > 0 { 64 } else { 0 }))
            .is_none_or(|bytes| bytes > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "canonical candidate storage exceeds session capacity",
            ));
        }
        let _credit = if copy == 0 {
            None
        } else {
            Some(self.reserve_bytes_copy(owner, copy)?)
        };
        let batch = prepare_canonical_owned(
            &program.types,
            expected,
            values,
            CanonicalLimits {
                copy_bytes: cost.copy_bytes,
                temporary_bytes: cost.temporary_bytes,
                ..limits
            },
        )
        .map_err(|error| RuntimeError::new(RuntimeErrorKind::TypeMismatch, error.message))?;
        let values = batch
            .materialize()
            .map_err(|error| RuntimeError::new(RuntimeErrorKind::Budget, error.message))?;
        for value in &values {
            self.validate_value_for_program(owner, program, value)?;
        }
        Ok(values)
    }
    pub(crate) fn contains_library_values<'a>(
        &self,
        values: impl IntoIterator<Item = &'a Value>,
    ) -> RuntimeResult<bool> {
        let mut library = false;
        for value in values {
            visit_value(value, self.value_limits(), |value| {
                let key = match value {
                    Value::Array(v) => Some(v.ty()),
                    Value::Struct(v) => Some(v.ty()),
                    Value::Enum(v) => Some(v.ty()),
                    _ => None,
                };
                if key.is_some_and(|key| matches!(key.source, TypeSource::Library(_))) {
                    library = true;
                }
                Ok(())
            })
            .map_err(|error| RuntimeError::new(RuntimeErrorKind::Budget, error))?;
        }
        Ok(library)
    }
    pub(crate) fn instance_initialization_credit(
        &mut self,
        owner: OwnerHandle,
        program: &CompiledProgram,
    ) -> RuntimeResult<Option<BytesCopyReservation>> {
        if !self.contains_library_values(program.variables.values().map(|(_, value)| value))?
            && !values_require_numeric(
                &program.types,
                program.variables.values().map(|(_, value)| value),
            )
        {
            return Ok(None);
        }
        let cost = estimate_canonical_cost(
            &program.types,
            program.variables.values().map(|(ty, value)| (ty, value)),
            CanonicalLimits {
                value: self.value_limits(),
                ..Default::default()
            },
            true,
        )
        .map_err(|error| RuntimeError::new(RuntimeErrorKind::TypeMismatch, error))?;
        let bytes = cost
            .copy_bytes
            .checked_add(cost.temporary_bytes)
            .and_then(|bytes| {
                bytes.checked_add(program.variables.len().saturating_mul(
                    std::mem::size_of::<(blueprint_definition::VariableId, Value)>() + 128,
                ))
            })
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "instance initialization overflow")
            })?;
        if self
            .bytes_budget_live()
            .checked_add(cost.retained_bytes)
            .and_then(|live| live.checked_add(bytes + 64))
            .is_none_or(|live| live > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "instance initialization exceeds session capacity",
            ));
        }
        self.reserve_bytes_copy(owner, bytes).map(Some)
    }
    pub(crate) fn library_normalization_credit(
        &mut self,
        instance: InstanceHandle,
        binding: &CompiledLibraryCall,
        values: &NamedValues,
    ) -> RuntimeResult<Option<BytesCopyReservation>> {
        if binding.type_source().is_none() {
            return Ok(None);
        }
        self.validate_values_for_owner(instance.owner, values.values())?;
        let bytes = crate::events::values_bytes(values)?
            .checked_add(values.len().saturating_mul(256))
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "library normalization overflow")
            })?;
        if bytes == 0 {
            Ok(None)
        } else {
            self.reserve_bytes_copy(instance.owner, bytes).map(Some)
        }
    }
    /// Preflight the complete borrowed tuple before allocating its owned Vec
    /// projection. This iterator only comes from a Runtime-owned BTreeMap.
    pub(crate) fn admit_program_map<K: Ord>(
        &mut self,
        owner: OwnerHandle,
        program: &CompiledProgram,
        values: std::collections::BTreeMap<K, Value>,
    ) -> RuntimeResult<std::collections::BTreeMap<K, Value>> {
        self.validate_values_for_owner(owner, values.values())?;
        if !self.contains_library_values(values.values())?
            && !values_require_numeric(&program.types, values.values())
        {
            return Ok(values);
        }
        if values.len() > 256 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "canonical root budget exceeded",
            ));
        }
        let mut expected: [ValueType; 256] = std::array::from_fn(|_| ValueType::None);
        for (slot, value) in expected.iter_mut().zip(values.values()) {
            *slot = value.value_type();
        }
        let cost = estimate_canonical_cost(
            &program.types,
            expected[..values.len()].iter().zip(values.values()),
            CanonicalLimits {
                value: self.value_limits(),
                ..Default::default()
            },
            false,
        )
        .map_err(|error| RuntimeError::new(RuntimeErrorKind::TypeMismatch, error))?;
        if cost.rebuild_nodes == 0 {
            for value in values.values() {
                self.validate_value_for_program(owner, program, value)?;
            }
            return Ok(values);
        }
        let projection = values
            .len()
            .checked_mul(std::mem::size_of::<(K, Value)>() + 128)
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "canonical projection overflow")
            })?;
        let peak = projection
            .checked_add(cost.retained_bytes)
            .and_then(|bytes| bytes.checked_add(cost.copy_bytes))
            .and_then(|bytes| bytes.checked_add(cost.temporary_bytes))
            .and_then(|bytes| bytes.checked_add(128))
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::Budget,
                    "canonical projection peak overflow",
                )
            })?;
        if self
            .bytes_budget_live()
            .checked_add(peak)
            .is_none_or(|bytes| bytes > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "canonical projection exceeds session capacity",
            ));
        }
        let _projection_credit = self.reserve_bytes_copy(owner, projection)?;
        let (keys, values): (Vec<_>, Vec<_>) = values.into_iter().unzip();
        let values = self.admit_program_values(owner, program, values)?;
        Ok(keys.into_iter().zip(values).collect())
    }
    pub(crate) fn admit_named_values(
        &mut self,
        instance: InstanceHandle,
        values: NamedValues,
    ) -> RuntimeResult<NamedValues> {
        let program = self.instance(instance)?.program.clone();
        self.admit_program_map(instance.owner, &program, values)
    }
    pub(crate) fn admit_host_values(
        &mut self,
        instance: InstanceHandle,
        values: HostValues,
    ) -> RuntimeResult<HostValues> {
        let program = self.instance(instance)?.program.clone();
        self.admit_program_map(instance.owner, &program, values)
    }
    pub(crate) fn admit_single_value(
        &mut self,
        instance: InstanceHandle,
        value: Value,
    ) -> RuntimeResult<Value> {
        self.validate_value_for_owner(instance.owner, &value)?;
        let program = self.instance(instance)?.program.clone();
        if !self.contains_library_values(std::iter::once(&value))?
            && !values_require_numeric(&program.types, std::iter::once(&value))
        {
            return Ok(value);
        }
        let expected = value.value_type();
        let cost = estimate_canonical_cost(
            &program.types,
            std::iter::once((&expected, &value)),
            CanonicalLimits {
                value: self.value_limits(),
                ..Default::default()
            },
            false,
        )
        .map_err(|error| RuntimeError::new(RuntimeErrorKind::TypeMismatch, error))?;
        if cost.rebuild_nodes == 0 {
            self.validate_value_for_program(instance.owner, &program, &value)?;
            return Ok(value);
        }
        let projection = std::mem::size_of::<Value>() + 128;
        if self
            .bytes_budget_live()
            .checked_add(projection)
            .and_then(|bytes| bytes.checked_add(cost.retained_bytes))
            .and_then(|bytes| bytes.checked_add(cost.copy_bytes))
            .and_then(|bytes| bytes.checked_add(cost.temporary_bytes))
            .and_then(|bytes| bytes.checked_add(128))
            .is_none_or(|bytes| bytes > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "canonical value exceeds session capacity",
            ));
        }
        let _projection_credit = self.reserve_bytes_copy(instance.owner, projection)?;
        Ok(self
            .admit_program_values(instance.owner, &program, vec![value])?
            .pop()
            .expect("single canonical value"))
    }
}
