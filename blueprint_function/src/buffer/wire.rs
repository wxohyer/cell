use super::*;
use crate::native;
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, MapAccess, Visitor},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WireValue {
    Scalar { value: ScalarValue },
    Bytes { slot: u32, length: usize },
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub(crate) struct Values(pub BTreeMap<String, WireValue>);
impl<'de> Deserialize<'de> for Values {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Values;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a unique buffer field object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Values, M::Error> {
                let mut values = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if values.len() >= 256 || key.len() > 64 {
                        return Err(M::Error::custom("buffer field count/key exceeds bound"));
                    }
                    if values.contains_key(&key) {
                        return Err(M::Error::custom("duplicate buffer field"));
                    }
                    values.insert(key, map.next_value()?);
                }
                Ok(Values(values))
            }
        }
        d.deserialize_map(V)
    }
}
#[derive(Clone, Debug, Default, Serialize)]
#[serde(transparent)]
pub(crate) struct Parameters(pub BTreeMap<String, ScalarValue>);
impl<'de> Deserialize<'de> for Parameters {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Parameters;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("unique scalar parameters object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Parameters, M::Error> {
                let mut vals = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if vals.len() >= 256 || key.len() > 64 || vals.contains_key(&key) {
                        return Err(M::Error::custom("duplicate/oversized parameter"));
                    }
                    vals.insert(key, map.next_value()?);
                }
                Ok(Parameters(vals))
            }
        }
        d.deserialize_map(V)
    }
}
macro_rules! object {
 ($name:ident { $($field:ident:$ty:ty),* $(,)? }) => {
 #[derive(Clone,Debug,Serialize)] pub(crate) struct $name { $(pub $field:$ty),* }
 impl<'de>Deserialize<'de>for $name{fn deserialize<D:Deserializer<'de>>(d:D)->Result<Self,D::Error>{#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct F{$($field:$ty),*}let f:F=crate::wire::map_only(d)?;Ok(Self{$($field:f.$field),*})}}
 };
}
object!(Request {
    wire_version: u32,
    inputs: Values,
    parameters: Parameters
});
object!(Response {
    wire_version: u32,
    outputs: Values
});
#[derive(Clone, Debug, Serialize)]
pub(crate) struct BusinessError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}
impl<'de> Deserialize<'de> for BusinessError {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        fn non_null<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
            String::deserialize(d).map(Some)
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct F {
            code: String,
            message: String,
            #[serde(default, deserialize_with = "non_null")]
            field: Option<String>,
        }
        let f: F = crate::wire::map_only(d)?;
        Ok(Self {
            code: f.code,
            message: f.message,
            field: f.field,
        })
    }
}
object!(Failure {
    wire_version: u32,
    error: BusinessError
});
pub(crate) fn encode<T: Serialize>(value: &T, limits: BufferLimits) -> NodeResult<Vec<u8>> {
    crate::wire::serialize_bounded(value, limits.control_bytes)
}
pub(crate) fn decode_request(control: &[u8], limits: BufferLimits) -> NodeResult<Request> {
    crate::wire::check_json(control, limits.control_bytes, 8).map_err(NodeError::invalid_input)?;
    let request: Request = serde_json::from_slice(control)
        .map_err(|_| NodeError::invalid_input("invalid strict buffer request"))?;
    if request.wire_version != 1 {
        return Err(NodeError::invalid_input("unsupported buffer Wire version"));
    }
    Ok(request)
}
struct Output {
    capacity: usize,
    bytes: Vec<u8>,
    sealed: bool,
}
/// A bounded single-call transport table, never a Runtime resident store.
pub struct HostCall {
    spec: CallableSpec,
    limits: BufferLimits,
    control: Vec<u8>,
    inputs: BTreeMap<u32, Vec<u8>>,
    outputs: BTreeMap<u32, Output>,
    capacity: usize,
    calls: usize,
    processed: usize,
    completed: bool,
}
impl fmt::Debug for HostCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostCall")
            .field("function", &self.spec.id)
            .field("inputs", &self.inputs.len())
            .field("outputs", &self.outputs.len())
            .field("completed", &self.completed)
            .finish()
    }
}
impl HostCall {
    pub fn prepare(
        spec: &CallableSpec,
        mut args: CallArguments,
        limits: BufferLimits,
    ) -> NodeResult<Self> {
        limits.validate()?;
        task_spec(spec)?;
        if args
            .inputs
            .keys()
            .any(|key| !spec.inputs.iter().any(|f| &f.key == key))
            || args
                .parameters
                .keys()
                .any(|key| !spec.parameters.iter().any(|f| &f.key == key))
        {
            return Err(NodeError::invalid_input(
                "unknown buffer input/parameter key",
            ));
        }
        let mut inputs = BTreeMap::new();
        let mut values = Values::default();
        let mut slot = 1u32;
        for field in &spec.inputs {
            let value = if let Some(value) = args.inputs.remove(&field.key) {
                Some(value)
            } else {
                field
                    .default
                    .as_ref()
                    .map(ScalarValue::try_from)
                    .transpose()
                    .map_err(|e| NodeError::invalid_input(e.to_string()))?
                    .map(InputValue::Scalar)
            }
            .ok_or_else(|| {
                NodeError::invalid_input("required input missing").with_field(&field.key)
            })?;
            let value = match value {
                InputValue::Scalar(value) if field.value_type != ScalarType::Bytes => {
                    WireValue::Scalar {
                        value: field
                            .constraints
                            .validate_value(field.value_type, &value)
                            .map_err(|e| {
                                NodeError::invalid_input(e.to_string()).with_field(&field.key)
                            })?,
                    }
                }
                InputValue::Bytes(bytes) if field.value_type == ScalarType::Bytes => {
                    let length = bytes.len();
                    if length > bound(field, limits) {
                        return Err(budget("input buffer exceeds frozen field bound"));
                    }
                    inputs.insert(slot, bytes);
                    let v = WireValue::Bytes { slot, length };
                    slot += 1;
                    v
                }
                _ => {
                    return Err(NodeError::invalid_input("buffer input type mismatch")
                        .with_field(&field.key));
                }
            };
            values.0.insert(field.key.clone(), value);
        }
        let mut parameters = Parameters::default();
        for field in &spec.parameters {
            let value = if let Some(value) = args.parameters.remove(&field.key) {
                Some(value)
            } else {
                field
                    .default
                    .as_ref()
                    .map(ScalarValue::try_from)
                    .transpose()
                    .map_err(|e| NodeError::invalid_input(e.to_string()))?
            }
            .ok_or_else(|| NodeError::invalid_input("parameter missing").with_field(&field.key))?;
            parameters.0.insert(
                field.key.clone(),
                field
                    .constraints
                    .validate_value(field.value_type, &value)
                    .map_err(|e| NodeError::invalid_input(e.to_string()))?,
            );
        }
        let control = encode(
            &Request {
                wire_version: 1,
                inputs: values,
                parameters,
            },
            limits,
        )?;
        Self::from_wire(spec, &control, inputs, limits)
    }
    pub fn from_wire(
        spec: &CallableSpec,
        control: &[u8],
        inputs: BTreeMap<u32, Vec<u8>>,
        limits: BufferLimits,
    ) -> NodeResult<Self> {
        limits.validate()?;
        task_spec(spec)?;
        let request = decode_request(control, limits)?;
        validate_request(
            spec,
            &request,
            &inputs.iter().map(|(slot, b)| (*slot, b.len())).collect(),
            limits,
        )?;
        let actual = inputs
            .values()
            .try_fold(0usize, |sum, b| {
                if b.capacity() > limits.block_bytes {
                    return None;
                }
                sum.checked_add(b.capacity())
            })
            .filter(|n| *n <= limits.input_bytes)
            .ok_or_else(|| budget("actual input capacity exceeds finite transport budget"))?;
        let _ = actual;
        Ok(Self {
            spec: spec.clone(),
            limits,
            control: control.to_vec(),
            inputs,
            outputs: BTreeMap::new(),
            capacity: 0,
            calls: 0,
            processed: 0,
            completed: false,
        })
    }
    pub fn spec(&self) -> &CallableSpec {
        &self.spec
    }
    pub fn limits(&self) -> BufferLimits {
        self.limits
    }
    pub fn control(&self) -> &[u8] {
        &self.control
    }
    pub fn inputs(&self) -> &BTreeMap<u32, Vec<u8>> {
        &self.inputs
    }
    fn charge(&mut self, bytes: usize) -> NodeResult<()> {
        if self.completed {
            return Err(NodeError::invalid_output("buffer call already completed"));
        }
        self.calls = self
            .calls
            .checked_add(1)
            .ok_or_else(|| budget("buffer host calls overflow"))?;
        self.processed = self
            .processed
            .checked_add(bytes)
            .ok_or_else(|| budget("buffer processing overflow"))?;
        if self.calls > self.limits.host_calls || self.processed > self.limits.processing_bytes {
            return Err(budget("buffer processing/call budget exceeded"));
        }
        Ok(())
    }
    pub fn control_len(&mut self) -> NodeResult<usize> {
        self.charge(0)?;
        Ok(self.control.len())
    }
    pub fn read_control(&mut self, dst: &mut [u8]) -> NodeResult<usize> {
        if dst.len() < self.control.len() || dst.len() > self.limits.control_bytes {
            return Err(budget("control capacity mismatch"));
        }
        self.charge(self.control.len())?;
        dst[..self.control.len()].copy_from_slice(&self.control);
        Ok(self.control.len())
    }
    pub fn observation(&self) -> (usize, usize, usize) {
        (self.calls, self.processed, self.capacity)
    }
    pub fn input_len(&mut self, slot: u32) -> NodeResult<usize> {
        self.charge(0)?;
        self.inputs
            .get(&slot)
            .map(Vec::len)
            .ok_or_else(|| NodeError::invalid_input("unknown input buffer slot"))
    }
    pub fn read_input(&mut self, slot: u32, offset: usize, dst: &mut [u8]) -> NodeResult<usize> {
        if dst.len() > self.limits.chunk_bytes {
            return Err(budget("input chunk exceeds limit"));
        }
        self.charge(dst.len())?;
        let input = self
            .inputs
            .get(&slot)
            .ok_or_else(|| NodeError::invalid_input("unknown input slot"))?;
        let end = offset
            .checked_add(dst.len())
            .filter(|end| *end <= input.len())
            .ok_or_else(|| NodeError::invalid_input("input read out of bounds"))?;
        dst.copy_from_slice(&input[offset..end]);
        Ok(dst.len())
    }
    pub fn create_output(&mut self, capacity: usize) -> NodeResult<u32> {
        self.charge(0)?;
        if capacity > self.limits.block_bytes
            || self.outputs.len() >= self.limits.slots
            || self
                .capacity
                .checked_add(capacity)
                .is_none_or(|n| n > self.limits.output_bytes)
        {
            return Err(budget("output reservation exceeds buffer limits"));
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(capacity)
            .map_err(|_| budget("output allocation failed"))?;
        if bytes.capacity() != capacity {
            return Err(budget(
                "actual output allocation capacity differs from reservation",
            ));
        }
        let slot =
            u32::try_from(self.outputs.len() + 1).map_err(|_| budget("output slot overflow"))?;
        self.capacity += capacity;
        self.outputs.insert(
            slot,
            Output {
                capacity,
                bytes,
                sealed: false,
            },
        );
        Ok(slot)
    }
    pub fn write_output(&mut self, slot: u32, bytes: &[u8]) -> NodeResult<()> {
        if bytes.len() > self.limits.chunk_bytes {
            return Err(budget("output chunk exceeds limit"));
        }
        self.charge(bytes.len())?;
        let output = self
            .outputs
            .get_mut(&slot)
            .ok_or_else(|| NodeError::invalid_output("unknown output slot"))?;
        if output.sealed
            || output
                .bytes
                .len()
                .checked_add(bytes.len())
                .is_none_or(|n| n > output.capacity)
        {
            return Err(budget("output buffer sealed or capacity exceeded"));
        }
        output.bytes.extend_from_slice(bytes);
        Ok(())
    }
    pub fn seal_output(&mut self, slot: u32) -> NodeResult<()> {
        self.charge(0)?;
        let output = self
            .outputs
            .get_mut(&slot)
            .ok_or_else(|| NodeError::invalid_output("unknown output slot"))?;
        if output.sealed {
            return Err(NodeError::invalid_output("output already sealed"));
        }
        output.sealed = true;
        Ok(())
    }
    pub fn complete(&mut self, status: i32, control: &[u8]) -> NodeResult<CompletedOutputs> {
        self.charge(control.len())?;
        self.completed = true;
        if status == 0 && self.outputs.values().any(|o| !o.sealed) {
            return Err(NodeError::invalid_output("unsealed output buffer"));
        }
        if status == 1 {
            self.outputs.clear();
        }
        let outputs = std::mem::take(&mut self.outputs)
            .into_iter()
            .map(|(slot, o)| (slot, o.bytes))
            .collect();
        validate_completed(&self.spec, status, control, outputs, self.limits)
    }
}
fn validate_request(
    spec: &CallableSpec,
    r: &Request,
    inputs: &BTreeMap<u32, usize>,
    limits: BufferLimits,
) -> NodeResult<()> {
    if r.inputs.0.len() != spec.inputs.len()
        || r.parameters.0.len() != spec.parameters.len()
        || inputs.len() > limits.slots
    {
        return Err(NodeError::invalid_input(
            "complete input/parameter set differs from contract",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0usize;
    for field in &spec.inputs {
        match r
            .inputs
            .0
            .get(&field.key)
            .ok_or_else(|| NodeError::invalid_input("required input missing"))?
        {
            WireValue::Scalar { value } if field.value_type != ScalarType::Bytes => {
                let normalized = field
                    .constraints
                    .validate_value(field.value_type, value)
                    .map_err(|e| NodeError::invalid_input(e.to_string()))?;
                if &normalized != value {
                    return Err(NodeError::invalid_input(
                        "buffer request scalar is not normalized",
                    ));
                }
                if let ScalarValue::String(s) = value
                    && s.len() > 32768
                {
                    return Err(budget("scalar string too large"));
                }
            }
            WireValue::Bytes { slot, length } if field.value_type == ScalarType::Bytes => {
                if *slot == 0
                    || *slot as usize > limits.slots
                    || !seen.insert(*slot)
                    || inputs.get(slot).is_none_or(|n| *n != *length)
                    || *length > bound(field, limits)
                {
                    return Err(NodeError::invalid_input(
                        "input buffer slot/length/bound mismatch",
                    ));
                }
                total = total
                    .checked_add(*length)
                    .ok_or_else(|| budget("input aggregate overflow"))?;
            }
            _ => {
                return Err(NodeError::invalid_input(
                    "input scalar/buffer type mismatch",
                ));
            }
        }
    }
    if seen.len() != inputs.len() || total > limits.input_bytes {
        return Err(budget("input aggregate/slot closure mismatch"));
    }
    for field in &spec.parameters {
        let value = r
            .parameters
            .0
            .get(&field.key)
            .ok_or_else(|| NodeError::invalid_input("required parameter missing"))?;
        let normalized = field
            .constraints
            .validate_value(field.value_type, value)
            .map_err(|e| NodeError::invalid_input(e.to_string()))?;
        if &normalized != value {
            return Err(NodeError::invalid_input("parameter is not normalized"));
        }
        if let ScalarValue::String(s) = value
            && s.len() > 32768
        {
            return Err(budget("parameter string too large"));
        }
    }
    Ok(())
}
/// Revalidates exact complete controls and finite owned transport buffers. Hosts
/// must additionally prove these are their own sealed current-call output slots.
pub fn validate_completed(
    spec: &CallableSpec,
    status: i32,
    control: &[u8],
    mut buffers: BTreeMap<u32, Vec<u8>>,
    limits: BufferLimits,
) -> NodeResult<CompletedOutputs> {
    task_spec(spec)?;
    let actual = buffers
        .values()
        .try_fold(0usize, |sum, b| {
            if b.capacity() > limits.block_bytes {
                return None;
            }
            sum.checked_add(b.capacity())
        })
        .filter(|n| *n <= limits.output_bytes)
        .ok_or_else(|| budget("actual output capacity exceeds finite transport budget"))?;
    let _ = actual;
    let checked = validate_completed_lengths(
        spec,
        status,
        control,
        &buffers.iter().map(|(slot, b)| (*slot, b.len())).collect(),
        limits,
    )?;
    let mut result = CompletedOutputs {
        scalars: checked.scalars,
        buffers: BTreeMap::new(),
    };
    for (key, (slot, _)) in checked.buffers {
        result
            .buffers
            .insert(key, buffers.remove(&slot).expect("validated output slot"));
    }
    Ok(result)
}
#[derive(Debug, Default)]
pub struct CompletedControl {
    pub scalars: BTreeMap<String, ScalarValue>,
    pub buffers: BTreeMap<String, (u32, usize)>,
}
pub fn validate_completed_lengths(
    spec: &CallableSpec,
    status: i32,
    control: &[u8],
    buffers: &BTreeMap<u32, usize>,
    limits: BufferLimits,
) -> NodeResult<CompletedControl> {
    limits.validate()?;
    task_spec(spec)?;
    crate::wire::check_json(control, limits.control_bytes, 8).map_err(NodeError::invalid_output)?;
    if status == 1 {
        if !buffers.is_empty() {
            return Err(NodeError::invalid_output(
                "business failure must carry no output buffers",
            ));
        }
        let reply: Failure = serde_json::from_slice(control)
            .map_err(|_| NodeError::invalid_output("invalid buffer error control"))?;
        if reply.wire_version != 1 || reply.error.code.starts_with("cell.sdk.") {
            return Err(NodeError::invalid_output(
                "invalid buffer business error/version",
            ));
        }
        let mut error = NodeError::business(reply.error.code, reply.error.message);
        if let Some(field) = reply.error.field {
            error = error.with_field(field);
        }
        return Err(native::validate_error(spec, error, limits.scalar()));
    }
    if status != 0 {
        return Err(NodeError::invalid_output("buffer ABI protocol failure"));
    }
    let reply: Response = serde_json::from_slice(control)
        .map_err(|_| NodeError::invalid_output("invalid strict buffer response"))?;
    if reply.wire_version != 1
        || reply.outputs.0.len() != spec.outputs.len()
        || buffers.len() > limits.slots
    {
        return Err(NodeError::invalid_output(
            "buffer response version/complete set mismatch",
        ));
    }
    let mut result = CompletedControl::default();
    let mut seen = BTreeSet::new();
    let mut total = 0usize;
    for field in &spec.outputs {
        match reply
            .outputs
            .0
            .get(&field.key)
            .ok_or_else(|| NodeError::invalid_output("missing output field"))?
        {
            WireValue::Scalar { value } if field.value_type != ScalarType::Bytes => {
                let v = field
                    .constraints
                    .validate_value(field.value_type, value)
                    .map_err(|e| NodeError::invalid_output(e.to_string()))?;
                if let ScalarValue::String(s) = &v
                    && s.len() > 32768
                {
                    return Err(budget("scalar output too large"));
                }
                result.scalars.insert(field.key.clone(), v);
            }
            WireValue::Bytes { slot, length } if field.value_type == ScalarType::Bytes => {
                if *slot == 0
                    || *slot as usize > limits.slots
                    || !seen.insert(*slot)
                    || *length > bound(field, limits)
                    || buffers.get(slot) != Some(length)
                {
                    return Err(NodeError::invalid_output(
                        "output slot/length/closure or frozen bound mismatch",
                    ));
                }
                total = total
                    .checked_add(*length)
                    .ok_or_else(|| budget("output aggregate overflow"))?;
                result.buffers.insert(field.key.clone(), (*slot, *length));
            }
            _ => {
                return Err(NodeError::invalid_output(
                    "output scalar/buffer type mismatch",
                ));
            }
        }
    }
    if total > limits.output_bytes {
        return Err(budget("output aggregate exceeded"));
    }
    if seen.len() != buffers.len() {
        return Err(NodeError::invalid_output("unreturned owned output slots"));
    }
    Ok(result)
}
pub fn validate_request_lengths(
    spec: &CallableSpec,
    control: &[u8],
    inputs: &BTreeMap<u32, usize>,
    limits: BufferLimits,
) -> NodeResult<()> {
    limits.validate()?;
    task_spec(spec)?;
    validate_request(spec, &decode_request(control, limits)?, inputs, limits)
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn validate_guest_request(
    spec: &CallableSpec,
    request: &Request,
    limits: BufferLimits,
) -> NodeResult<()> {
    let sizes = request
        .inputs
        .0
        .values()
        .filter_map(|v| match v {
            WireValue::Bytes { slot, length } => Some((*slot, *length)),
            _ => None,
        })
        .collect();
    validate_request(spec, request, &sizes, limits)
}
pub fn validate_completed_control(
    spec: &CallableSpec,
    status: i32,
    control: &[u8],
    buffers: &BTreeMap<u32, usize>,
    limits: BufferLimits,
) -> NodeResult<Vec<u8>> {
    match validate_completed_lengths(spec, status, control, buffers, limits) {
        Ok(checked) => {
            let mut values = Values(
                checked
                    .scalars
                    .into_iter()
                    .map(|(key, value)| (key, WireValue::Scalar { value }))
                    .collect(),
            );
            for (key, (slot, length)) in checked.buffers {
                values.0.insert(key, WireValue::Bytes { slot, length });
            }
            encode(
                &Response {
                    wire_version: 1,
                    outputs: values,
                },
                limits,
            )
        }
        Err(error) if status == 1 && error.kind() == NodeErrorKind::Business => encode(
            &Failure {
                wire_version: 1,
                error: BusinessError {
                    code: error.code().into(),
                    message: error.message().into(),
                    field: error.field().map(str::to_string),
                },
            },
            limits,
        ),
        Err(error) => Err(error),
    }
}
