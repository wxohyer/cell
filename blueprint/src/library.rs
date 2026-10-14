//! Frozen scalar library bindings and the checked boundary shared by VM and hosts.
use crate::{NamedValues, SourceLocation, Value, ValueType};
use blueprint_definition::function_library::*;
use blueprint_definition::{FieldId, PortId};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LibraryCallErrorKind {
    Unavailable,
    Permission,
    Input,
    Business,
    Budget,
    Trap,
    Timeout,
    Cancelled,
    Output,
    Protocol,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryCallError {
    pub kind: LibraryCallErrorKind,
    pub code: String,
    pub message: String,
    pub field: Option<String>,
    pub reference: Option<ExactCallableRef>,
    pub source: Option<SourceLocation>,
}
impl LibraryCallError {
    pub fn new(kind: LibraryCallErrorKind, code: &str, message: impl Into<String>) -> Self {
        Self {
            kind,
            code: bounded(code.to_owned(), 256),
            message: bounded(message.into(), 4096),
            field: None,
            reference: None,
            source: None,
        }
    }
    pub fn unavailable() -> Self {
        Self::new(
            LibraryCallErrorKind::Unavailable,
            "cell.library.unavailable",
            "library adapter is unavailable",
        )
    }
    pub fn retained_bytes(&self) -> usize {
        self.code
            .len()
            .saturating_add(self.message.len())
            .saturating_add(self.field.as_ref().map_or(0, String::len))
            .saturating_add(1024)
    }
    pub fn attributed(
        mut self,
        call: &CompiledLibraryCall,
        source: Option<SourceLocation>,
    ) -> Self {
        if self.kind == LibraryCallErrorKind::Business
            && (!call.spec.errors.iter().any(|e| e.code == self.code)
                || self.field.as_ref().is_some_and(|key| {
                    !call
                        .spec
                        .inputs
                        .iter()
                        .chain(&call.spec.outputs)
                        .any(|p| &p.key == key)
                        && !call.spec.parameters.iter().any(|p| &p.key == key)
                }))
        {
            self = Self::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.undeclared_error",
                "adapter returned an undeclared business error or field",
            );
        }
        // Validate identity before bounding diagnostic text. Truncation must not
        // turn an unknown field into a different, declared 64-byte field.
        self.code = bounded(self.code, 256);
        self.message = bounded(self.message, 4096);
        self.field = self.field.map(|f| bounded(f, 64));
        self.reference = Some(call.reference.clone());
        self.source = source;
        self
    }
}
fn bounded(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}
impl std::fmt::Display for LibraryCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for LibraryCallError {}

/// Fields are private: signature, effect and stable port mapping are constructed together.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledLibraryCall {
    reference: ExactCallableRef,
    spec: CallableSpec,
    inputs: BTreeMap<PortId, CallablePortSpec>,
    outputs: BTreeMap<PortId, CallablePortSpec>,
    parameters: BTreeMap<FieldId, ScalarValue>,
}
impl CompiledLibraryCall {
    /// The resolver supplies a digest already verified against authorized contract bytes.
    pub fn new(
        reference: ExactCallableRef,
        library: &LibrarySpec,
        verified_digest: &str,
        overrides: BTreeMap<String, ScalarValue>,
    ) -> Result<Self, LibraryCallError> {
        let bad = |message: String| {
            LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.binding",
                message,
            )
        };
        reference
            .validate_against_library(library, verified_digest, Default::default())
            .map_err(|e| bad(e.to_string()))?;
        let spec = library
            .functions
            .iter()
            .find(|f| f.id == reference.identity.function_id)
            .expect("validated function")
            .clone();
        if overrides
            .keys()
            .any(|key| !spec.parameters.iter().any(|p| &p.key == key))
        {
            return Err(bad("unknown library parameter override".into()));
        }
        let mut parameters = BTreeMap::new();
        for p in &spec.parameters {
            let value = overrides
                .get(&p.key)
                .or(p.default.as_ref())
                .ok_or_else(|| bad("required library parameter missing".into()))?;
            if scalar_bytes(value) > 64 * 1024 {
                return Err(bad("library parameter exceeds scalar budget".into()));
            }
            let value = p
                .constraints
                .validate_value(p.value_type, value)
                .map_err(|e| bad(e.to_string()))?;
            parameters.insert(
                derive_parameter_id(library.namespace, &spec.id, &p.key)
                    .map_err(|e| bad(e.to_string()))?,
                value,
            );
        }
        let ports = |role,
                     list: &[CallablePortSpec]|
         -> Result<BTreeMap<PortId, CallablePortSpec>, LibraryCallError> {
            list.iter()
                .map(|p| {
                    Ok((
                        derive_port_id(library.namespace, &spec.id, role, &p.key)
                            .map_err(|e| bad(e.to_string()))?,
                        p.clone(),
                    ))
                })
                .collect()
        };
        let inputs = ports(CallablePortRole::Input, &spec.inputs)?;
        let outputs = ports(CallablePortRole::Output, &spec.outputs)?;
        let call = Self {
            reference,
            spec,
            inputs,
            outputs,
            parameters,
        };
        if call.retained_bytes() > 1024 * 1024 {
            return Err(bad("library binding exceeds byte budget".into()));
        }
        Ok(call)
    }
    pub fn reference(&self) -> &ExactCallableRef {
        &self.reference
    }
    pub fn spec(&self) -> &CallableSpec {
        &self.spec
    }
    pub fn parameters(&self) -> &BTreeMap<FieldId, ScalarValue> {
        &self.parameters
    }
    pub fn parameter_bytes(&self) -> usize {
        self.parameters
            .values()
            .map(scalar_bytes)
            .fold(0, usize::saturating_add)
    }
    pub fn inputs(&self) -> &BTreeMap<PortId, CallablePortSpec> {
        &self.inputs
    }
    pub fn outputs(&self) -> &BTreeMap<PortId, CallablePortSpec> {
        &self.outputs
    }
    pub fn is_write(&self) -> bool {
        self.spec.effect == CallableEffect::Write
    }
    pub fn is_task(&self) -> bool {
        self.spec.call_kind == CallableKind::Task
    }
    pub fn input_types(&self) -> BTreeMap<String, ValueType> {
        self.inputs
            .iter()
            .map(|(id, p)| (id.to_string(), runtime_scalar_type(p.value_type)))
            .collect()
    }
    pub fn output_types(&self) -> BTreeMap<String, ValueType> {
        self.outputs
            .iter()
            .map(|(id, p)| (id.to_string(), runtime_scalar_type(p.value_type)))
            .collect()
    }
    pub fn validate_inputs(
        &self,
        values: NamedValues,
        limit: usize,
    ) -> Result<NamedValues, LibraryCallError> {
        self.validate_values(values, &self.inputs, limit, LibraryCallErrorKind::Input)
    }
    pub fn validate_outputs(
        &self,
        values: NamedValues,
        limit: usize,
    ) -> Result<NamedValues, LibraryCallError> {
        self.validate_values(values, &self.outputs, limit, LibraryCallErrorKind::Output)
    }
    fn validate_values(
        &self,
        values: NamedValues,
        ports: &BTreeMap<PortId, CallablePortSpec>,
        limit: usize,
        kind: LibraryCallErrorKind,
    ) -> Result<NamedValues, LibraryCallError> {
        let bad = |m| LibraryCallError::new(kind, "cell.library.value", m);
        if values.len() != ports.len() || values.keys().any(|k| !ports.contains_key(k)) {
            return Err(bad("library value set differs from frozen ports".to_owned()));
        }
        if values
            .values()
            .map(crate::execution::value_bytes)
            .fold(0usize, usize::saturating_add)
            > 16 * 1024 * 1024
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Budget,
                "cell.library.aggregate_budget",
                "library value set exceeds invocation ceiling",
            ));
        }
        let mut result = BTreeMap::new();
        let mut logical_bytes = 0usize;
        for (id, value) in values {
            if crate::execution::value_bytes(&value) > limit {
                return Err(LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.value_budget",
                    "library value exceeds byte budget",
                ));
            }
            let p = &ports[&id];
            if p.value_type == ScalarType::Bytes {
                let Value::Bytes(bytes) = &value else {
                    return Err(bad(
                        "library Bytes requires an exact runtime lease".to_owned()
                    ));
                };
                let max_bytes = match p.constraints {
                    ScalarConstraints::Bytes { max_bytes } => max_bytes,
                    ScalarConstraints::None => MAX_FUNCTION_BYTES,
                    _ => {
                        return Err(bad(
                            "library Bytes has an incompatible constraint".to_owned()
                        ));
                    }
                };
                if bytes.len() > max_bytes as usize || bytes.len() > MAX_FUNCTION_BYTES as usize {
                    return Err(LibraryCallError::new(
                        LibraryCallErrorKind::Budget,
                        "cell.library.bytes_budget",
                        "library Bytes exceeds its frozen length bound",
                    ));
                }
                logical_bytes = logical_bytes
                    .checked_add(bytes.len())
                    .filter(|n| *n <= 16 * 1024 * 1024)
                    .ok_or_else(|| {
                        LibraryCallError::new(
                            LibraryCallErrorKind::Budget,
                            "cell.library.bytes_aggregate_budget",
                            "library Bytes processing exceeds invocation ceiling",
                        )
                    })?;
                result.insert(id, value);
                continue;
            }
            let scalar = scalar_from_value(value)
                .map_err(|_| bad("library value requires an exact scalar type".to_owned()))?;
            let normalized = p
                .constraints
                .validate_value(p.value_type, &scalar)
                .map_err(|e| bad(e.to_string()))?;
            result.insert(id, value_from_scalar(normalized));
        }
        Ok(result)
    }
    pub fn retained_bytes(&self) -> usize {
        let texts = self.spec.id.len()
            + self.spec.version.len()
            + self.spec.name.len()
            + self.spec.category.len()
            + self.spec.description.len();
        let fields = self
            .inputs
            .values()
            .chain(self.outputs.values())
            .map(|p| p.key.len() + p.name.len() + p.default.as_ref().map_or(0, scalar_bytes) + 256)
            .sum::<usize>();
        texts
            .saturating_add(fields.saturating_mul(2))
            .saturating_add(
                self.spec
                    .parameters
                    .iter()
                    .map(|p| {
                        p.key.len()
                            + p.name.len()
                            + p.default.as_ref().map_or(0, scalar_bytes)
                            + 256
                    })
                    .sum::<usize>(),
            )
            .saturating_add(self.parameters.values().map(scalar_bytes).sum::<usize>())
            .saturating_add(
                self.spec
                    .capabilities
                    .iter()
                    .map(String::len)
                    .sum::<usize>(),
            )
            .saturating_add(
                self.spec
                    .errors
                    .iter()
                    .map(|e| e.code.len() + e.name.len() + e.description.len() + 32)
                    .sum::<usize>(),
            )
            .saturating_add(2048)
    }
}
pub fn runtime_scalar_type(ty: ScalarType) -> ValueType {
    match ty {
        ScalarType::Boolean => ValueType::Bool,
        ScalarType::Integer => ValueType::Int,
        ScalarType::Number | ScalarType::Number32 => ValueType::Float,
        ScalarType::String => ValueType::Str,
        ScalarType::Bytes => ValueType::Bytes,
    }
}
pub fn scalar_from_value(value: Value) -> Result<ScalarValue, LibraryCallError> {
    Ok(match value {
        Value::Bool(v) => ScalarValue::Boolean(v),
        Value::Int(v) => ScalarValue::Integer(v),
        Value::Float(v) => ScalarValue::Number(v),
        Value::Str(v) => ScalarValue::String(v),
        _ => {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Input,
                "cell.library.scalar",
                "expected supported scalar",
            ));
        }
    })
}
pub fn value_from_scalar(value: ScalarValue) -> Value {
    match value {
        ScalarValue::Boolean(v) => Value::Bool(v),
        ScalarValue::Integer(v) => Value::Int(v),
        ScalarValue::Number(v) => Value::Float(v),
        ScalarValue::String(v) => Value::Str(v),
    }
}
fn scalar_bytes(value: &ScalarValue) -> usize {
    match value {
        ScalarValue::String(v) => v.len().saturating_add(32),
        _ => 32,
    }
}

#[cfg(test)]
mod bytes_tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt};
    fn call(constraints: ScalarConstraints) -> CompiledLibraryCall {
        let field = |key: &str| CallablePortSpec {
            key: key.into(),
            name: key.into(),
            value_type: ScalarType::Bytes,
            default: None,
            constraints: constraints.clone(),
        };
        let library = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "test.bytes".into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
            name: "bytes".into(),
            description: String::new(),
            functions: vec![CallableSpec {
                id: "pass".into(),
                version: "1.0.0".into(),
                name: "pass".into(),
                category: "test".into(),
                description: String::new(),
                effect: CallableEffect::Compute,
                call_kind: CallableKind::Task,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                inputs: vec![field("input")],
                parameters: vec![],
                outputs: vec![field("output")],
                capabilities: vec![],
                errors: vec![],
            }],
        };
        let digest = format!("sha256:{}", "a".repeat(64));
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "pass".into(),
                contract_version: "1.0.0".into(),
                contract_digest: digest.clone(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "test-1".into(),
                targets: vec![LibraryTarget::Native],
            },
        };
        CompiledLibraryCall::new(reference, &library, &digest, Default::default()).unwrap()
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn library_bytes_is_exact_lease_and_none_constraints_use_global_finite_bound() {
        let call = call(ScalarConstraints::None);
        let id = *call.inputs.keys().next().unwrap();
        let run = cell_id::SystemIdGenerator.generate();
        let owner = crate::OwnerHandle {
            run,
            owner: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        let issuer = crate::BytesIssuer::new(run, Default::default()).unwrap();
        issuer.register_owner(owner).unwrap();
        let lease = issuer.input(owner, &vec![0; 2 * 1024 * 1024]).unwrap();
        let values = call
            .validate_inputs(
                NamedValues::from([(id, Value::Bytes(lease.clone()))]),
                1024 * 1024,
            )
            .unwrap();
        assert_eq!(values[&id], Value::Bytes(lease));
        for value in [Value::None, Value::Str("bytes".into()), Value::Int(1)] {
            assert!(
                call.validate_inputs(NamedValues::from([(id, value)]), 1024 * 1024)
                    .is_err()
            );
        }
        assert!(scalar_from_value(values[&id].clone()).is_err());
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn library_bytes_zero_bound_allows_only_empty_and_preserves_control_gate() {
        let call = call(ScalarConstraints::Bytes { max_bytes: 0 });
        let id = *call.inputs.keys().next().unwrap();
        let run = cell_id::SystemIdGenerator.generate();
        let owner = crate::OwnerHandle {
            run,
            owner: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        let issuer = crate::BytesIssuer::new(run, Default::default()).unwrap();
        issuer.register_owner(owner).unwrap();
        let empty = Value::Bytes(issuer.input(owner, &[]).unwrap());
        assert!(
            call.validate_inputs(NamedValues::from([(id, empty.clone())]), 1024 * 1024)
                .is_ok()
        );
        assert!(
            call.validate_inputs(NamedValues::from([(id, empty)]), 0)
                .is_err()
        );
        assert!(
            call.validate_inputs(
                NamedValues::from([(id, Value::Bytes(issuer.input(owner, b"x").unwrap()))]),
                1024 * 1024
            )
            .is_err()
        );
    }
}
