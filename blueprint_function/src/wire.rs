//! Strict, bounded scalar task messages shared by Native and browser hosts.
//! Implementation identity remains in the frozen module binding, not in JSON.

use crate::{
    native::{self, ValueBudget},
    *,
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, MapAccess, Visitor},
};
use std::{collections::BTreeMap, fmt, io, marker::PhantomData};

pub const WIRE_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireLimits {
    pub request_bytes: usize,
    pub response_bytes: usize,
    pub max_depth: usize,
    pub string_bytes: usize,
    pub error_bytes: usize,
}

impl Default for WireLimits {
    fn default() -> Self {
        Self {
            request_bytes: 65_536,
            response_bytes: 65_536,
            max_depth: 8,
            string_bytes: 32_768,
            error_bytes: 4096,
        }
    }
}

impl WireLimits {
    pub(crate) fn invocation(self) -> InvocationLimits {
        InvocationLimits {
            scalar_bytes: self.string_bytes.max(8),
            total_bytes: self.request_bytes.saturating_add(self.response_bytes),
            error_bytes: self.error_bytes,
            host_calls: 0,
        }
    }
}

pub(crate) fn task_spec(spec: &CallableSpec) -> NodeResult<()> {
    native::require_scalar_contract(spec)?;
    native::require_no_host_context(spec)?;
    if spec.call_kind != CallableKind::Task
        || spec.effect != CallableEffect::Compute
        || !spec.capabilities.is_empty()
        || spec.query_epoch != QueryEpoch::None
        || spec.state_model != CallableStateModel::Invocation
    {
        return Err(NodeError::invalid_contract(
            "scalar Wire requires a host-free compute Task with invocation state",
        ));
    }
    Ok(())
}

/// The host expands missing defaults and normalizes values before sending a
/// request. The guest decoder requires this complete set and never fills gaps.
pub fn encode_request(
    spec: &CallableSpec,
    arguments: &CallArguments,
    limits: WireLimits,
) -> NodeResult<Vec<u8>> {
    encode_request_inner(spec, arguments, limits).map_err(|error| bounded_error(error, limits))
}

fn encode_request_inner(
    spec: &CallableSpec,
    arguments: &CallArguments,
    limits: WireLimits,
) -> NodeResult<Vec<u8>> {
    task_spec(spec)?;
    let prepared = native::prepare_inputs(
        spec,
        arguments.clone(),
        &mut ValueBudget::new(limits.invocation()),
    )?;
    let mut request = RequestEnvelope {
        wire_version: WIRE_VERSION,
        inputs: Values::default(),
        parameters: Values::default(),
    };
    for field in &spec.inputs {
        request
            .inputs
            .0
            .insert(field.key.clone(), prepared.values[&field.key].clone());
    }
    for field in &spec.parameters {
        request
            .parameters
            .0
            .insert(field.key.clone(), prepared.values[&field.key].clone());
    }
    check_strings(
        request
            .inputs
            .0
            .values()
            .chain(request.parameters.0.values()),
        limits,
        false,
    )?;
    let bytes = serialize_bounded(&request, limits.request_bytes)?;
    check_json(&bytes, limits.request_bytes, limits.max_depth).map_err(NodeError::invalid_input)?;
    Ok(bytes)
}

/// Decode only an object with exactly the frozen input and parameter keys.
/// Duplicate keys are rejected before constructing maps, including nested values.
pub fn decode_request(
    spec: &CallableSpec,
    bytes: &[u8],
    limits: WireLimits,
) -> NodeResult<CallArguments> {
    decode_request_inner(spec, bytes, limits).map_err(|error| bounded_error(error, limits))
}

fn decode_request_inner(
    spec: &CallableSpec,
    bytes: &[u8],
    limits: WireLimits,
) -> NodeResult<CallArguments> {
    task_spec(spec)?;
    check_json(bytes, limits.request_bytes, limits.max_depth).map_err(NodeError::invalid_input)?;
    let request: RequestEnvelope = serde_json::from_slice(bytes)
        .map_err(|error| NodeError::invalid_input(error.to_string()))?;
    if request.wire_version != WIRE_VERSION {
        return Err(NodeError::invalid_input("unsupported scalar Wire version"));
    }
    if request.inputs.0.len() != spec.inputs.len()
        || request.parameters.0.len() != spec.parameters.len()
    {
        return Err(NodeError::invalid_input(
            "Wire input/default expansion is incomplete",
        ));
    }
    check_strings(
        request
            .inputs
            .0
            .values()
            .chain(request.parameters.0.values()),
        limits,
        false,
    )?;
    let arguments = CallArguments {
        inputs: request.inputs.0,
        parameters: request.parameters.0,
    };
    let prepared =
        native::prepare_inputs(spec, arguments, &mut ValueBudget::new(limits.invocation()))?;
    Ok(CallArguments {
        inputs: spec
            .inputs
            .iter()
            .map(|field| (field.key.clone(), prepared.values[&field.key].clone()))
            .collect(),
        parameters: spec
            .parameters
            .iter()
            .map(|field| (field.key.clone(), prepared.values[&field.key].clone()))
            .collect(),
    })
}

/// A declared business error is returned as NodeErrorKind::Business. Malformed
/// guest data can never select a trusted Host permission/budget classification.
pub fn decode_response(
    spec: &CallableSpec,
    status: i32,
    bytes: &[u8],
    limits: WireLimits,
) -> NodeResult<OwnedOutputs> {
    decode_response_inner(spec, status, bytes, limits).map_err(|error| bounded_error(error, limits))
}

fn decode_response_inner(
    spec: &CallableSpec,
    status: i32,
    bytes: &[u8],
    limits: WireLimits,
) -> NodeResult<OwnedOutputs> {
    task_spec(spec)?;
    if status != 0 && status != 1 {
        return Err(NodeError::invalid_output(
            "guest returned a scalar ABI protocol failure",
        ));
    }
    check_json(bytes, limits.response_bytes, limits.max_depth)
        .map_err(NodeError::invalid_output)?;
    match status {
        0 => {
            let reply: SuccessEnvelope = serde_json::from_slice(bytes)
                .map_err(|error| NodeError::invalid_output(error.to_string()))?;
            if reply.wire_version != WIRE_VERSION {
                return Err(NodeError::invalid_output("unsupported scalar Wire version"));
            }
            check_strings(reply.outputs.0.values(), limits, true)?;
            let mut outputs = OwnedOutputs {
                values: reply.outputs.0,
            };
            native::validate_outputs(
                spec,
                &mut outputs,
                &mut ValueBudget::new(limits.invocation()),
            )?;
            Ok(outputs)
        }
        1 => {
            let reply: FailureEnvelope = serde_json::from_slice(bytes)
                .map_err(|error| NodeError::invalid_output(error.to_string()))?;
            if reply.wire_version != WIRE_VERSION {
                return Err(NodeError::invalid_output("unsupported scalar Wire version"));
            }
            if reply.error.code.starts_with("cell.sdk.") {
                return Err(NodeError::invalid_output(
                    "guest business error uses a reserved SDK code",
                ));
            }
            let mut error = NodeError::business(reply.error.code, reply.error.message);
            if let Some(field) = reply.error.field {
                error = error.with_field(field);
            }
            Err(native::validate_error(spec, error, limits.invocation()))
        }
        _ => unreachable!(),
    }
}

/// Serialize a validated complete result or declared business error. System
/// failures remain errors and are reported by the ABI as protocol failure.
pub fn encode_response(
    spec: &CallableSpec,
    result: NodeResult<OwnedOutputs>,
    limits: WireLimits,
) -> NodeResult<(i32, Vec<u8>)> {
    encode_response_inner(spec, result, limits).map_err(|error| bounded_error(error, limits))
}

fn encode_response_inner(
    spec: &CallableSpec,
    result: NodeResult<OwnedOutputs>,
    limits: WireLimits,
) -> NodeResult<(i32, Vec<u8>)> {
    task_spec(spec)?;
    match result {
        Ok(mut outputs) => {
            check_strings(outputs.values.values(), limits, true)?;
            native::validate_outputs(
                spec,
                &mut outputs,
                &mut ValueBudget::new(limits.invocation()),
            )?;
            let envelope = SuccessEnvelope {
                wire_version: WIRE_VERSION,
                outputs: Values(outputs.values),
            };
            let bytes = serialize_bounded(&envelope, limits.response_bytes)?;
            check_json(&bytes, limits.response_bytes, limits.max_depth)
                .map_err(NodeError::invalid_output)?;
            Ok((0, bytes))
        }
        Err(error) => {
            let error = native::validate_error(spec, error, limits.invocation());
            if error.kind() != NodeErrorKind::Business {
                return Err(error);
            }
            if error.code().starts_with("cell.sdk.") {
                return Err(NodeError::invalid_output(
                    "guest business error uses a reserved SDK code",
                ));
            }
            let envelope = FailureEnvelope {
                wire_version: WIRE_VERSION,
                error: BusinessError {
                    code: error.code().to_owned(),
                    message: error.message().to_owned(),
                    field: error.field().map(str::to_owned),
                },
            };
            let bytes = serialize_bounded(&envelope, limits.response_bytes)?;
            check_json(&bytes, limits.response_bytes, limits.max_depth)
                .map_err(NodeError::invalid_output)?;
            Ok((1, bytes))
        }
    }
}

fn bounded_error(error: NodeError, limits: WireLimits) -> NodeError {
    let bytes = error
        .code()
        .len()
        .saturating_add(error.message().len())
        .saturating_add(error.field().map_or(0, str::len));
    if bytes > limits.error_bytes {
        // A fixed trusted diagnostic, never an echo of the oversized payload.
        NodeError::sdk(
            NodeErrorKind::BudgetExceeded,
            "Wire diagnostic exceeds error byte budget",
        )
    } else {
        error
    }
}

fn check_strings<'a>(
    values: impl Iterator<Item = &'a ScalarValue>,
    limits: WireLimits,
    output: bool,
) -> NodeResult<()> {
    if values
        .into_iter()
        .any(|value| matches!(value, ScalarValue::String(text) if text.len() > limits.string_bytes))
    {
        let message = "Wire string exceeds UTF-8 byte limit";
        return Err(if output {
            NodeError::invalid_output(message)
        } else {
            NodeError::invalid_input(message)
        });
    }
    Ok(())
}

pub(crate) fn check_json(bytes: &[u8], max_bytes: usize, max_depth: usize) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err("JSON message is empty or exceeds byte limit".into());
    }
    std::str::from_utf8(bytes).map_err(|_| "JSON message is not UTF-8")?;
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for byte in bytes {
        if quoted {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                quoted = false;
            }
        } else {
            match byte {
                b'"' => quoted = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > max_depth {
                        return Err("JSON message exceeds nesting limit".into());
                    }
                }
                b'}' | b']' => {
                    depth = depth.checked_sub(1).ok_or("invalid JSON nesting")?;
                }
                _ => {}
            }
        }
    }
    if quoted || depth != 0 {
        return Err("incomplete JSON message".into());
    }
    Ok(())
}

pub(crate) fn serialize_bounded<T: Serialize>(value: &T, limit: usize) -> NodeResult<Vec<u8>> {
    struct Bounded {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl io::Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self
                .bytes
                .len()
                .checked_add(bytes.len())
                .is_none_or(|length| length > self.limit)
            {
                return Err(io::Error::other("Wire serialization exceeds byte limit"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Bounded {
        bytes: Vec::with_capacity(limit.min(4096)),
        limit,
    };
    serde_json::to_writer(&mut writer, value)
        .map_err(|error| NodeError::sdk(NodeErrorKind::BudgetExceeded, error.to_string()))?;
    Ok(writer.bytes)
}

#[derive(Default, Serialize)]
struct Values(BTreeMap<String, ScalarValue>);

impl<'de> Deserialize<'de> for Values {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ValuesVisitor;
        impl<'de> Visitor<'de> for ValuesVisitor {
            type Value = Values;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a unique scalar field object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Values, M::Error> {
                let mut values = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if key.is_empty()
                        || key.len() > 64
                        || values.len() >= 256
                        || values.contains_key(&key)
                    {
                        return Err(de::Error::custom(
                            "duplicate, invalid or excessive Wire field",
                        ));
                    }
                    values.insert(key, map.next_value::<ScalarValue>()?);
                }
                Ok(Values(values))
            }
        }
        deserializer.deserialize_map(ValuesVisitor)
    }
}

pub(crate) fn map_only<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct MapOnly<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for MapOnly<T> {
        type Value = T;
        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a Wire object")
        }
        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(de::value::MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(MapOnly(PhantomData))
}

macro_rules! envelope {
    ($(#[$meta:meta])* $vis:vis $name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(serde::Serialize)]
        $vis struct $name { $($vis $field: $ty),* }
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self,D::Error> {
                #[derive(serde::Deserialize)] #[serde(deny_unknown_fields)] struct Fields { $($field: $ty),* }
                let fields: Fields = $crate::wire::map_only(deserializer)?;
                Ok(Self { $($field: fields.$field),* })
            }
        }
    };
}
pub(crate) use envelope;
envelope!(RequestEnvelope {
    wire_version: u32,
    inputs: Values,
    parameters: Values
});
envelope!(SuccessEnvelope {
    wire_version: u32,
    outputs: Values
});
envelope!(FailureEnvelope {
    wire_version: u32,
    error: BusinessError
});

#[derive(Serialize)]
struct BusinessError {
    code: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<String>,
}
impl<'de> Deserialize<'de> for BusinessError {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fn field<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
            String::deserialize(deserializer).map(Some)
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            code: String,
            message: String,
            #[serde(default, deserialize_with = "field")]
            field: Option<String>,
        }
        let fields: Fields = map_only(deserializer)?;
        Ok(Self {
            code: fields.code,
            message: fields.message,
            field: fields.field,
        })
    }
}
