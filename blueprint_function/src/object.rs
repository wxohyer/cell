//! Snapshot object contract. A module owns one object type. Constructor arguments
//! are the ordered state fields. Each event carries the final committed snapshot.
use crate::{
    LibraryIdentity, ScalarConstraints, ScalarType, ScalarValue, node_v2::*, stable_key_valid,
    wire::envelope,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const OBJECT_SECTION: &str = "cell.blueprint.api.v1";
pub const MAX_EVENTS: usize = 32;
pub const MAX_TEXT: usize = 4096;

envelope! {
    #[derive(Clone, Debug, PartialEq)]
    pub ObjectApi {
        library: LibraryIdentity,
        key: String,
        constructor: String,
        fields: Vec<Field>,
        events: Vec<String>,
        methods: Vec<Method>,
    }
}
envelope! {
    #[derive(Clone, Debug, PartialEq)]
    pub Field {
        key: String,
        ty: ScalarType,
        constraints: ScalarConstraints,
    }
}
envelope! {
    #[derive(Clone, Debug, PartialEq)]
    pub Method {
        id: String,
        receiver: Receiver,
        inputs: Vec<Field>,
        outputs: Vec<Field>,
        emits: Vec<String>,
        errors: Vec<String>,
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Receiver {
    Read,
    Write,
}

fn keys<'a>(keys: impl IntoIterator<Item = &'a str>) -> Result<(), FrameError> {
    let mut seen = BTreeSet::new();
    for key in keys {
        if !stable_key_valid(key) || !seen.insert(key) {
            return Err(FrameError::InvalidContract(
                "invalid or duplicate object key",
            ));
        }
    }
    Ok(())
}

fn port(name: &str, kind: PortValueKind) -> PortDescriptor {
    PortDescriptor {
        name: name.into(),
        kind,
    }
}
impl Field {
    fn port(&self) -> Result<PortDescriptor, FrameError> {
        self.constraints
            .validate_for(self.ty)
            .map_err(|_| FrameError::InvalidContract("invalid field constraints"))?;
        Ok(port(
            &self.key,
            match self.ty {
                ScalarType::Boolean => PortValueKind::Bool,
                ScalarType::Integer => PortValueKind::Int,
                ScalarType::Number => PortValueKind::Float,
                ScalarType::String if matches!(self.constraints,ScalarConstraints::String {max_bytes} if max_bytes as usize <= MAX_TEXT) => {
                    PortValueKind::String
                }
                _ => {
                    return Err(FrameError::InvalidContract(
                        "unsupported or unbounded object field",
                    ));
                }
            },
        ))
    }
    pub fn check(&self, value: &FrameValue) -> Result<(), FrameError> {
        let scalar = match value {
            FrameValue::Bool(v) => ScalarValue::Boolean(*v),
            FrameValue::Int(v) => ScalarValue::Integer(*v),
            FrameValue::Float(v) => ScalarValue::Number(*v),
            FrameValue::String(v) if v.len() <= MAX_TEXT => ScalarValue::String(v.clone()),
            _ => return Err(FrameError::TypeMismatch("expected bounded object scalar")),
        };
        self.constraints
            .validate_value(self.ty, &scalar)
            .map_err(|_| FrameError::TypeMismatch("invalid object field value"))?;
        Ok(())
    }
}

pub fn check_values(fields: &[Field], values: &[FrameValue]) -> Result<(), FrameError> {
    if fields.len() != values.len() {
        return Err(FrameError::TypeMismatch("object argument count"));
    }
    for (field, value) in fields.iter().zip(values) {
        field.check(value)?;
    }
    Ok(())
}

impl ObjectApi {
    /// The single source of truth for the physical entry indices and hidden slots.
    pub fn nodes(&self) -> Result<Vec<NodeContractV2>, FrameError> {
        self.library
            .validate()
            .map_err(|_| FrameError::InvalidContract("invalid object library"))?;
        if self.fields.is_empty()
            || self.fields.len() > 64
            || self.methods.is_empty()
            || self.methods.len() > 255
            || self.events.len() > 64
        {
            return Err(FrameError::InvalidContract("object member count"));
        }
        keys([self.key.as_str()])?;
        keys(
            std::iter::once(self.constructor.as_str())
                .chain(self.methods.iter().map(|m| m.id.as_str())),
        )?;
        keys(self.events.iter().map(String::as_str))?;
        let ports = |fields: &[Field]| {
            keys(fields.iter().map(|f| f.key.as_str()))?;
            fields
                .iter()
                .map(Field::port)
                .collect::<Result<Vec<_>, _>>()
        };
        let mut nodes = vec![NodeContractV2 {
            id: self.constructor.clone(),
            category: self.key.clone(),
            mode: ExecutionMode::AsyncTask,
            capabilities: vec![],
            inputs: ports(&self.fields)?,
            outputs: vec![port("new_state", PortValueKind::Compound)],
            error_codes: vec![],
        }];
        for method in &self.methods {
            keys(method.errors.iter().map(String::as_str))?;
            keys(method.emits.iter().map(String::as_str))?;
            if method.emits.iter().any(|e| !self.events.contains(e))
                || (method.receiver == Receiver::Read && !method.emits.is_empty())
            {
                return Err(FrameError::InvalidContract(
                    "invalid object event declaration",
                ));
            }
            let mut inputs = vec![port("state", PortValueKind::Compound)];
            inputs.extend(ports(&method.inputs)?);
            let mut outputs = vec![];
            if method.receiver == Receiver::Write {
                outputs.push(port("new_state", PortValueKind::Compound));
            }
            outputs.extend(ports(&method.outputs)?);
            if !method.emits.is_empty() {
                outputs.push(port("events", PortValueKind::Compound));
            }
            let node = NodeContractV2 {
                id: method.id.clone(),
                category: self.key.clone(),
                mode: ExecutionMode::AsyncTask,
                capabilities: vec![],
                inputs,
                outputs,
                error_codes: method.errors.clone(),
            };
            node.validate()?;
            nodes.push(node);
        }
        Ok(nodes)
    }

    pub fn check_state(&self, state: &FrameValue) -> Result<(), FrameError> {
        let FrameValue::Struct(fields) = state else {
            return Err(FrameError::TypeMismatch("expected state record"));
        };
        if self.fields.len() != fields.len() {
            return Err(FrameError::TypeMismatch("state field count"));
        }
        for (field, (key, value)) in self.fields.iter().zip(fields) {
            if &field.key != key {
                return Err(FrameError::TypeMismatch("state field name or order"));
            }
            field.check(value)?;
        }
        Ok(())
    }
    pub fn check_request(&self, index: usize, inputs: &[FrameValue]) -> Result<(), FrameError> {
        if index == 0 {
            return check_values(&self.fields, inputs);
        }
        let method = self
            .methods
            .get(index - 1)
            .ok_or(FrameError::InvalidContract("unknown method"))?;
        let (state, args) = inputs
            .split_first()
            .ok_or(FrameError::TypeMismatch("missing receiver"))?;
        self.check_state(state)?;
        check_values(&method.inputs, args)
    }
    /// Caller first checks the physical node signature, including declared errors.
    pub fn check_success(&self, index: usize, outputs: &[FrameValue]) -> Result<(), FrameError> {
        if index == 0 {
            let [state] = outputs else {
                return Err(FrameError::TypeMismatch("constructor result"));
            };
            return self.check_state(state);
        }
        let method = self
            .methods
            .get(index - 1)
            .ok_or(FrameError::InvalidContract("unknown method"))?;
        let mut values = outputs;
        if method.receiver == Receiver::Write {
            let (state, rest) = values
                .split_first()
                .ok_or(FrameError::TypeMismatch("missing next state"))?;
            self.check_state(state)?;
            values = rest;
        }
        if !method.emits.is_empty() {
            let Some((FrameValue::Array(events), rest)) = values.split_last() else {
                return Err(FrameError::TypeMismatch("missing events"));
            };
            if events.len() > MAX_EVENTS {
                return Err(FrameError::BudgetExceeded("object event count"));
            }
            for event in events {
                if !matches!(event,FrameValue::Int(i) if *i>=0 && *i < method.emits.len() as i64) {
                    return Err(FrameError::TypeMismatch("undeclared event index"));
                }
            }
            values = rest;
        }
        check_values(&method.outputs, values)
    }
}

/// Scalar conversions are shared by record fields, arguments and return ports.
pub fn scalar_field(key: &str, kind: PortValueKind) -> Result<Field, FrameError> {
    let ty = match kind {
        PortValueKind::Bool => ScalarType::Boolean,
        PortValueKind::Int => ScalarType::Integer,
        PortValueKind::Float => ScalarType::Number,
        PortValueKind::String => ScalarType::String,
        _ => return Err(FrameError::InvalidContract("unsupported object scalar")),
    };
    Ok(Field {
        key: key.into(),
        ty,
        constraints: if ty == ScalarType::String {
            ScalarConstraints::String {
                max_bytes: MAX_TEXT as u32,
            }
        } else {
            ScalarConstraints::None
        },
    })
}

pub trait BlueprintSnapshot: FrameCodec {
    fn fields() -> Result<Vec<Field>, FrameError>;
    fn construct(values: Vec<FrameValue>) -> Result<Self, FrameError>;
}

pub trait BlueprintObject: BlueprintSnapshot {
    fn api() -> Result<ObjectApi, FrameError>;
    const ENTRIES: &'static [NodeGuestEntryV2];
}

/// Method-local collector. No subscription identity or host access crosses the ABI.
pub struct ObjectEvents {
    allowed: &'static [&'static str],
    values: Vec<FrameValue>,
    failed: bool,
}
impl ObjectEvents {
    pub fn new(allowed: &'static [&'static str]) -> Self {
        Self {
            allowed,
            values: vec![],
            failed: false,
        }
    }
    pub fn emit(&mut self, key: &str) {
        if let Some(index) = self.allowed.iter().position(|s| *s == key)
            && self.values.len() < MAX_EVENTS
        {
            self.values.push(FrameValue::Int(index as i64));
        } else {
            self.failed = true;
        }
    }
    pub fn finish(
        self,
        mut result: NodeCallOutcome,
        state: Option<FrameValue>,
    ) -> Result<NodeCallOutcome, FrameError> {
        if self.failed {
            return Err(FrameError::InvalidContract(
                "undeclared or excessive object event",
            ));
        }
        if let NodeCallOutcome::Ok(values) = &mut result {
            if let Some(state) = state {
                values.insert(0, state);
            }
            if !self.allowed.is_empty() {
                values.push(FrameValue::Array(self.values));
            }
        }
        Ok(result)
    }
}

/// Applies the same checks when a Rust adapter is called directly or through Wasm.
pub fn invoke<T: BlueprintObject>(
    index: usize,
    request: &[u8],
    call: impl FnOnce(Vec<FrameValue>) -> Result<NodeCallOutcome, FrameError>,
) -> Result<Vec<u8>, FrameError> {
    let api = T::api()?;
    let values = decode_request_frame(request, FrameLimits::default())?;
    api.check_request(index, &values)?;
    let result = call(values)?;
    match &result {
        NodeCallOutcome::Ok(outputs) => api.check_success(index, outputs)?,
        NodeCallOutcome::BusinessError(error)
            if index == 0 || !api.methods[index - 1].errors.contains(&error.code) =>
        {
            return Err(FrameError::TypeMismatch("undeclared business error"));
        }
        _ => {}
    }
    encode_response_frame(&result, FrameLimits::default())
}

#[macro_export]
macro_rules! export_object_guest {
    ($ty:ty) => {
        pub const CELL_NODE_V2_ENTRIES: &[$crate::node_v2::NodeGuestEntryV2] =
            <$ty as $crate::object::BlueprintObject>::ENTRIES;
        $crate::export_node_v2_abi!();
    };
}
