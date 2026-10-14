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
        for (id, value) in values {
            if crate::execution::value_bytes(&value) > limit {
                return Err(LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.value_budget",
                    "library value exceeds byte budget",
                ));
            }
            let p = &ports[&id];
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
