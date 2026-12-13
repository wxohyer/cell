//! Strict independent typed messages; candidates carry IDs, never a TypeSource.
use super::*;
use serde::{
    Deserializer, Serialize,
    de::{MapAccess, SeqAccess, Visitor},
    ser::{SerializeSeq, SerializeStruct},
};
use std::{collections::BTreeMap, fmt};
#[derive(Clone, Copy, Debug)]
pub struct WireLimits {
    pub request_bytes: usize,
    pub response_bytes: usize,
    pub max_depth: usize,
    pub nodes: usize,
    pub string_bytes: usize,
    pub error_bytes: usize,
}
impl Default for WireLimits {
    fn default() -> Self {
        Self {
            request_bytes: 1024 * 1024,
            response_bytes: 1024 * 1024,
            max_depth: 128,
            nodes: 131072,
            string_bytes: 65536,
            error_bytes: 4096,
        }
    }
}
impl WireLimits {
    fn checked(self) -> NodeResult<Self> {
        let max = Self::default();
        if self.request_bytes > max.request_bytes
            || self.response_bytes > max.response_bytes
            || self.max_depth > max.max_depth
            || self.nodes > max.nodes
            || self.string_bytes > max.string_bytes
            || self.error_bytes > max.error_bytes
        {
            return Err(NodeError::invalid_contract(
                "typed Wire limits only tighten",
            ));
        }
        Ok(self)
    }
    fn data(self) -> DataLimits {
        DataLimits {
            string_bytes: self.string_bytes,
            error_bytes: self.error_bytes,
            ..Default::default()
        }
    }
}
struct Value<'a>(&'a DataValue);
impl Serialize for Value<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        let (kind, count) = match self.0 {
            DataValue::Integer(_) => ("integer", 2),
            DataValue::Number(_) => ("number", 2),
            DataValue::Boolean(_) => ("boolean", 2),
            DataValue::String(_) => ("string", 2),
            DataValue::Text(_) => ("text", 2),
            DataValue::Name(_) => ("name", 2),
            DataValue::Color(_) => ("color", 2),
            DataValue::Vector(_) => ("vector", 2),
            DataValue::Array { .. } => ("list", 3),
            DataValue::Struct { .. } => ("record", 3),
            DataValue::Enum { .. } => ("enum", 3),
            _ => return Err(S::Error::custom("typed Wire excludes bindings/None")),
        };
        let mut object = serializer.serialize_struct("TypedValue", count)?;
        object.serialize_field("kind", kind)?;
        match self.0 {
            DataValue::Integer(value) => object.serialize_field("value", &value.to_string())?,
            DataValue::Number(value) => object.serialize_field("value", value)?,
            DataValue::Boolean(value) => object.serialize_field("value", value)?,
            DataValue::String(value) | DataValue::Text(value) | DataValue::Name(value) => {
                object.serialize_field("value", value)?
            }
            DataValue::Color(value) => object.serialize_field("value", value)?,
            DataValue::Vector(value) => object.serialize_field("value", value)?,
            DataValue::Array { ty, items } => {
                let PinType::NamedType(id) = ty else {
                    return Err(S::Error::custom("typed Wire requires local nominal IDs"));
                };
                object.serialize_field("type_id", id)?;
                object.serialize_field("items", &Values(items))?;
            }
            DataValue::Struct { ty, fields } => {
                let PinType::NamedType(id) = ty else {
                    return Err(S::Error::custom("typed Wire requires local nominal IDs"));
                };
                object.serialize_field("type_id", id)?;
                object.serialize_field("fields", &Fields(fields))?;
            }
            DataValue::Enum { ty, variant } => {
                let PinType::NamedType(id) = ty else {
                    return Err(S::Error::custom("typed Wire requires local nominal IDs"));
                };
                object.serialize_field("type_id", id)?;
                object.serialize_field("variant_id", variant)?;
            }
            _ => unreachable!(),
        }
        object.end()
    }
}
struct Values<'a>(&'a [DataValue]);
impl Serialize for Values<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(self.0.len()))?;
        for value in self.0 {
            seq.serialize_element(&Value(value))?;
        }
        seq.end()
    }
}
struct Fields<'a>(&'a BTreeMap<FieldId, DataValue>);
impl Serialize for Fields<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Field<'a> {
            field_id: &'a FieldId,
            value: Value<'a>,
        }
        let mut seq = s.serialize_seq(Some(self.0.len()))?;
        for (id, value) in self.0 {
            seq.serialize_element(&Field {
                field_id: id,
                value: Value(value),
            })?;
        }
        seq.end()
    }
}
struct Named<'a>(&'a BTreeMap<String, DataValue>);
impl Serialize for Named<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (key, value) in self.0 {
            map.serialize_entry(key, &Value(value))?;
        }
        map.end()
    }
}
#[derive(Serialize)]
struct Request<'a> {
    wire_version: u32,
    inputs: Named<'a>,
    parameters: Named<'a>,
}
#[derive(Serialize)]
struct Response<'a> {
    wire_version: u32,
    outputs: Named<'a>,
}
// Parse a bounded JSON tree with duplicate checks before constructing maps. The
// exact typed-value decoder then rejects every unknown shape/key below.
pub const JSON_ALLOCATION_BYTES: usize = 16 * 1024 * 1024;
/// Complete JSON tree + candidate DTO + UTF-8/parser/output scratch, reserved by hosts before copying.
pub const HOST_STAGING_BYTES: usize = 36 * 1024 * 1024;
struct ParseBudget {
    nodes: usize,
    bytes: usize,
}
impl ParseBudget {
    fn reserve<E: serde::de::Error>(&mut self, bytes: usize) -> Result<(), E> {
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .filter(|n| *n <= JSON_ALLOCATION_BYTES)
            .ok_or_else(|| E::custom("typed JSON allocation budget exceeded before allocation"))?;
        Ok(())
    }
}
struct Key;
impl<'de> serde::de::DeserializeSeed<'de> for Key {
    type Value = String;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<String, D::Error> {
        struct K;
        impl<'de> Visitor<'de> for K {
            type Value = String;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bounded typed JSON key")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<String, E> {
                if v.len() > 64 {
                    return Err(E::custom("typed JSON key exceeds 64 bytes before copy"));
                }
                Ok(v.into())
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<String, E> {
                if v.len() > 64 {
                    return Err(E::custom("typed JSON key exceeds 64 bytes"));
                }
                Ok(v)
            }
        }
        d.deserialize_str(K)
    }
}
struct Strict(serde_json::Value);
struct Seed<'a> {
    budget: &'a mut ParseBudget,
    limits: WireLimits,
}
impl<'de> serde::de::DeserializeSeed<'de> for Seed<'_> {
    type Value = Strict;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Strict, D::Error> {
        self.budget.nodes += 1;
        if self.budget.nodes > self.limits.nodes {
            return Err(serde::de::Error::custom(
                "typed JSON nodes exceeded before allocation",
            ));
        }
        self.budget.reserve::<D::Error>(64)?;
        struct V<'a>(Seed<'a>);
        impl<'de> Visitor<'de> for V<'_> {
            type Value = Strict;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bounded strict typed JSON")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Strict, E> {
                Ok(Strict(v.into()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Strict, E> {
                serde_json::Number::from_f64(v)
                    .map(|v| Strict(v.into()))
                    .ok_or_else(|| E::custom("nonfinite JSON"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Strict, E> {
                if v.len() > self.0.limits.string_bytes {
                    return Err(E::custom("typed String limit exceeded before copy"));
                }
                self.0.budget.reserve::<E>(v.len())?;
                Ok(Strict(v.into()))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Strict, E> {
                if v.len() > self.0.limits.string_bytes {
                    return Err(E::custom("typed String exceeded"));
                }
                Ok(Strict(v.into()))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Strict, E> {
                Ok(Strict(serde_json::Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Strict, A::Error> {
                let mut values = Vec::new();
                loop {
                    self.0.budget.reserve::<A::Error>(128)?;
                    let Some(value) = a.next_element_seed(Seed {
                        budget: self.0.budget,
                        limits: self.0.limits,
                    })?
                    else {
                        break;
                    };
                    if values.len() >= 16384 {
                        return Err(serde::de::Error::custom("typed JSON array budget exceeded"));
                    }
                    values.push(value.0);
                }
                Ok(Strict(values.into()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Strict, A::Error> {
                let mut values = serde_json::Map::new();
                while let Some(key) = a.next_key_seed(Key)? {
                    if key.len() > 64 || values.len() >= 256 || values.contains_key(&key) {
                        return Err(serde::de::Error::custom(
                            "duplicate/oversized typed JSON key map",
                        ));
                    }
                    self.0.budget.reserve::<A::Error>(1024 + key.len())?;
                    let value = a.next_value_seed(Seed {
                        budget: self.0.budget,
                        limits: self.0.limits,
                    })?;
                    values.insert(key, value.0);
                }
                Ok(Strict(values.into()))
            }
        }
        d.deserialize_any(V(self))
    }
}
struct ValidateSeed<'a> {
    budget: &'a mut ParseBudget,
    limits: WireLimits,
}
impl<'de> serde::de::DeserializeSeed<'de> for ValidateSeed<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        self.budget.nodes += 1;
        if self.budget.nodes > self.limits.nodes {
            return Err(serde::de::Error::custom(
                "typed JSON nodes exceeded before allocation",
            ));
        }
        self.budget.reserve::<D::Error>(64)?;
        struct V<'a>(ValidateSeed<'a>);
        impl<'de> Visitor<'de> for V<'_> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bounded strict typed JSON")
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
                Ok(())
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
                Ok(())
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
                Ok(())
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<(), E> {
                if v.is_finite() {
                    Ok(())
                } else {
                    Err(E::custom("nonfinite JSON"))
                }
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<(), E> {
                if v.len() > self.0.limits.string_bytes {
                    return Err(E::custom("typed String limit exceeded before copy"));
                }
                self.0.budget.reserve::<E>(v.len())?;
                Ok(())
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<(), E> {
                if v.len() > self.0.limits.string_bytes {
                    return Err(E::custom("typed String exceeded"));
                }
                Ok(())
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
                Ok(())
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
                let mut count = 0usize;
                loop {
                    self.0.budget.reserve::<A::Error>(128)?;
                    if a.next_element_seed(ValidateSeed {
                        budget: self.0.budget,
                        limits: self.0.limits,
                    })?
                    .is_none()
                    {
                        break;
                    }
                    if count >= 16384 {
                        return Err(serde::de::Error::custom("typed JSON array budget exceeded"));
                    }
                    count += 1;
                }
                Ok(())
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
                let mut keys = std::collections::HashSet::new();
                while let Some(key) = a.next_key_seed(Key)? {
                    if key.len() > 64 || keys.len() >= 256 || keys.contains(&key) {
                        return Err(serde::de::Error::custom(
                            "duplicate/oversized typed JSON key map",
                        ));
                    }
                    self.0.budget.reserve::<A::Error>(1024 + key.len())?;
                    a.next_value_seed(ValidateSeed {
                        budget: self.0.budget,
                        limits: self.0.limits,
                    })?;
                    keys.insert(key);
                }
                Ok(())
            }
        }
        d.deserialize_any(V(self))
    }
}
fn parse(bytes: &[u8], limit: usize, limits: WireLimits) -> NodeResult<serde_json::Value> {
    crate::wire::check_json(bytes, limit, limits.max_depth).map_err(NodeError::invalid_input)?;
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    let Strict(value) = serde::de::DeserializeSeed::deserialize(
        Seed {
            budget: &mut ParseBudget { nodes: 0, bytes: 0 },
            limits,
        },
        &mut decoder,
    )
    .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    decoder
        .end()
        .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    Ok(value)
}
fn encode<T: Serialize>(value: &T, limit: usize, limits: WireLimits) -> NodeResult<Vec<u8>> {
    let bytes = crate::wire::serialize_bounded(value, limit)?;
    // Apply the same JSON node/depth/string (including IDs) and allocation
    // admission to encoded messages without allocating a serde_json::Value tree.
    crate::wire::check_json(&bytes, limit, limits.max_depth).map_err(NodeError::invalid_input)?;
    let mut decoder = serde_json::Deserializer::from_slice(&bytes);
    serde::de::DeserializeSeed::deserialize(
        ValidateSeed {
            budget: &mut ParseBudget { nodes: 0, bytes: 0 },
            limits,
        },
        &mut decoder,
    )
    .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    decoder
        .end()
        .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    Ok(bytes)
}
fn object(
    value: serde_json::Value,
    keys: &[&str],
) -> NodeResult<serde_json::Map<String, serde_json::Value>> {
    let serde_json::Value::Object(value) = value else {
        return Err(NodeError::invalid_input("typed object required"));
    };
    if value.len() != keys.len() || keys.iter().any(|key| !value.contains_key(*key)) {
        return Err(NodeError::invalid_input(
            "typed object missing/unknown fields",
        ));
    }
    Ok(value)
}
fn take_field(
    map: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> NodeResult<serde_json::Value> {
    map.remove(key)
        .ok_or_else(|| NodeError::invalid_input("typed object missing required field"))
}
fn take_output_field(
    map: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> NodeResult<serde_json::Value> {
    map.remove(key)
        .ok_or_else(|| NodeError::invalid_output("typed response missing required field"))
}
fn text(value: serde_json::Value) -> NodeResult<String> {
    let serde_json::Value::String(value) = value else {
        return Err(NodeError::invalid_input("typed text required"));
    };
    Ok(value)
}
fn number(value: serde_json::Value) -> NodeResult<f64> {
    value
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| NodeError::invalid_input("typed finite number required"))
}
fn decode_value(
    value: serde_json::Value,
    depth: usize,
    count: &mut usize,
) -> NodeResult<DataValue> {
    *count += 1;
    if depth > 32 || *count > 16384 {
        return Err(NodeError::sdk(
            NodeErrorKind::BudgetExceeded,
            "typed value depth/nodes exceeded",
        ));
    }
    let kind = value
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| NodeError::invalid_input("typed kind required"))?
        .to_owned();
    let keys = match kind.as_str() {
        "list" => &["kind", "type_id", "items"][..],
        "record" => &["kind", "type_id", "fields"][..],
        "enum" => &["kind", "type_id", "variant_id"][..],
        _ => &["kind", "value"][..],
    };
    let mut value = object(value, keys)?;
    value.remove("kind");
    Ok(match kind.as_str() {
        "integer" => {
            let raw = text(take_field(&mut value, "value")?)?;
            let integer = raw
                .parse::<i64>()
                .map_err(|_| NodeError::invalid_input("typed integer requires i64 decimal text"))?;
            if integer.to_string() != raw {
                return Err(NodeError::invalid_input(
                    "typed integer text is noncanonical",
                ));
            }
            DataValue::Integer(integer)
        }
        "number" => DataValue::Number(number(take_field(&mut value, "value")?)?),
        "boolean" => DataValue::Boolean(
            take_field(&mut value, "value")?
                .as_bool()
                .ok_or_else(|| NodeError::invalid_input("typed Bool required"))?,
        ),
        "string" => DataValue::String(text(take_field(&mut value, "value")?)?),
        "text" => DataValue::Text(text(take_field(&mut value, "value")?)?),
        "name" => DataValue::Name(text(take_field(&mut value, "value")?)?),
        "color" => {
            let serde_json::Value::Array(values) = take_field(&mut value, "value")? else {
                return Err(NodeError::invalid_input("Color tuple required"));
            };
            if values.len() != 4 {
                return Err(NodeError::invalid_input("Color requires four components"));
            }
            let mut output = [0.0f32; 4];
            for (slot, value) in output.iter_mut().zip(values) {
                let raw = number(value)?;
                let rounded = raw as f32;
                if !rounded.is_finite() {
                    return Err(NodeError::invalid_input("Color binary32 overflow"));
                }
                *slot = if rounded == 0.0 { 0.0 } else { rounded };
            }
            DataValue::Color(output)
        }
        "vector" => {
            let serde_json::Value::Array(values) = take_field(&mut value, "value")? else {
                return Err(NodeError::invalid_input("Vector tuple required"));
            };
            if values.len() != 3 {
                return Err(NodeError::invalid_input("Vector requires three components"));
            }
            let mut output = [0.0f64; 3];
            for (slot, value) in output.iter_mut().zip(values) {
                let number = number(value)?;
                *slot = if number == 0.0 { 0.0 } else { number };
            }
            DataValue::Vector(output)
        }
        "list" => {
            let id = text(take_field(&mut value, "type_id")?)?
                .parse()
                .map_err(|_| NodeError::invalid_input("invalid List TypeId"))?;
            let serde_json::Value::Array(items) = take_field(&mut value, "items")? else {
                return Err(NodeError::invalid_input("List items required"));
            };
            if items.len() > 4096 {
                return Err(NodeError::invalid_input("List item count exceeded"));
            }
            DataValue::Array {
                ty: PinType::NamedType(id),
                items: items
                    .into_iter()
                    .map(|v| decode_value(v, depth + 1, count))
                    .collect::<NodeResult<_>>()?,
            }
        }
        "record" => {
            let id = text(take_field(&mut value, "type_id")?)?
                .parse()
                .map_err(|_| NodeError::invalid_input("invalid Record TypeId"))?;
            let serde_json::Value::Array(items) = take_field(&mut value, "fields")? else {
                return Err(NodeError::invalid_input("Record fields required"));
            };
            if items.len() > 256 {
                return Err(NodeError::invalid_input("Record field count exceeded"));
            }
            let mut fields = BTreeMap::new();
            for field in items {
                let mut field = object(field, &["field_id", "value"])?;
                let id = text(take_field(&mut field, "field_id")?)?
                    .parse()
                    .map_err(|_| NodeError::invalid_input("invalid FieldId"))?;
                if fields.contains_key(&id) {
                    return Err(NodeError::invalid_input("duplicate FieldId"));
                }
                fields.insert(
                    id,
                    decode_value(take_field(&mut field, "value")?, depth + 1, count)?,
                );
            }
            DataValue::Struct {
                ty: PinType::NamedType(id),
                fields,
            }
        }
        "enum" => DataValue::Enum {
            ty: PinType::NamedType(
                text(take_field(&mut value, "type_id")?)?
                    .parse()
                    .map_err(|_| NodeError::invalid_input("invalid Enum TypeId"))?,
            ),
            variant: text(take_field(&mut value, "variant_id")?)?
                .parse()
                .map_err(|_| NodeError::invalid_input("invalid VariantId"))?,
        },
        _ => return Err(NodeError::invalid_input("unsupported typed data kind")),
    })
}
fn named(value: serde_json::Value) -> NodeResult<BTreeMap<String, DataValue>> {
    let serde_json::Value::Object(values) = value else {
        return Err(NodeError::invalid_input("typed key map required"));
    };
    let mut nodes = 0;
    values
        .into_iter()
        .map(|(k, v)| Ok((k, decode_value(v, 0, &mut nodes)?)))
        .collect()
}
fn task(library: &LibrarySpec, spec: &CallableSpec) -> NodeResult<()> {
    typed_spec(library, spec)?;
    if spec.call_kind != CallableKind::Task {
        return Err(NodeError::invalid_contract(
            "typed Wire requires compute Task",
        ));
    }
    Ok(())
}
pub fn encode_request(
    library: &LibrarySpec,
    spec: &CallableSpec,
    arguments: CallArguments,
    limits: WireLimits,
) -> NodeResult<Vec<u8>> {
    let limits = limits.checked()?;
    task(library, spec)?;
    let arguments = prepare(library, spec, arguments, limits.data())?.into_arguments();
    encode(
        &Request {
            wire_version: 1,
            inputs: Named(&arguments.inputs),
            parameters: Named(&arguments.parameters),
        },
        limits.request_bytes,
        limits,
    )
}
pub fn decode_request(
    library: &LibrarySpec,
    spec: &CallableSpec,
    bytes: &[u8],
    limits: WireLimits,
) -> NodeResult<CallArguments> {
    let limits = limits.checked()?;
    task(library, spec)?;
    let mut value = object(
        parse(bytes, limits.request_bytes, limits)?,
        &["wire_version", "inputs", "parameters"],
    )?;
    if take_field(&mut value, "wire_version")?.as_u64() != Some(1) {
        return Err(NodeError::invalid_input("typed Wire version differs"));
    }
    let arguments = CallArguments {
        inputs: named(take_field(&mut value, "inputs")?)?,
        parameters: named(take_field(&mut value, "parameters")?)?,
    };
    if arguments.inputs.len() != spec.inputs.len()
        || arguments.parameters.len() != spec.parameters.len()
    {
        return Err(NodeError::invalid_input(
            "typed request tuple incomplete; defaults must be expanded",
        ));
    }
    Ok(prepare(library, spec, arguments, limits.data())?.into_arguments())
}
pub fn encode_response(
    library: &LibrarySpec,
    spec: &CallableSpec,
    result: NodeResult<OwnedOutputs>,
    limits: WireLimits,
) -> NodeResult<(i32, Vec<u8>)> {
    let limits = limits.checked()?;
    task(library, spec)?;
    match result {
        Ok(outputs) => {
            let outputs = validate_outputs(library, spec, outputs, limits.data())?;
            Ok((
                0,
                encode(
                    &Response {
                        wire_version: 1,
                        outputs: Named(outputs.values()),
                    },
                    limits.response_bytes,
                    limits,
                )?,
            ))
        }
        Err(error) => {
            let error = crate::native::validate_error(
                spec,
                error,
                InvocationLimits {
                    error_bytes: limits.error_bytes,
                    ..Default::default()
                },
            );
            if error.kind() != NodeErrorKind::Business {
                return Err(error);
            }
            #[derive(Serialize)]
            struct Error<'a> {
                code: &'a str,
                message: &'a str,
                #[serde(skip_serializing_if = "Option::is_none")]
                field: Option<&'a str>,
            }
            #[derive(Serialize)]
            struct Failure<'a> {
                wire_version: u32,
                error: Error<'a>,
            }
            Ok((
                1,
                encode(
                    &Failure {
                        wire_version: 1,
                        error: Error {
                            code: error.code(),
                            message: error.message(),
                            field: error.field(),
                        },
                    },
                    limits.response_bytes,
                    limits,
                )?,
            ))
        }
    }
}
pub fn decode_response(
    library: &LibrarySpec,
    spec: &CallableSpec,
    status: i32,
    bytes: &[u8],
    limits: WireLimits,
) -> NodeResult<OwnedOutputs> {
    let limits = limits.checked()?;
    task(library, spec)?;
    if status != 0 && status != 1 {
        return Err(NodeError::invalid_output("typed ABI status differs"));
    }
    let value = parse(bytes, limits.response_bytes, limits)
        .map_err(|e| NodeError::invalid_output(e.message()))?;
    if status == 0 {
        let mut value = object(value, &["wire_version", "outputs"])?;
        if take_output_field(&mut value, "wire_version")?.as_u64() != Some(1) {
            return Err(NodeError::invalid_output("typed response version differs"));
        }
        validate_outputs(
            library,
            spec,
            OwnedOutputs::from_values(named(take_output_field(&mut value, "outputs")?)?),
            limits.data(),
        )
    } else {
        let mut value = object(value, &["wire_version", "error"])?;
        if take_output_field(&mut value, "wire_version")?.as_u64() != Some(1) {
            return Err(NodeError::invalid_output("typed response version differs"));
        }
        let serde_json::Value::Object(mut error) = take_output_field(&mut value, "error")? else {
            return Err(NodeError::invalid_output(
                "typed business error object required",
            ));
        };
        if error
            .keys()
            .any(|k| !matches!(k.as_str(), "code" | "message" | "field"))
            || !error.contains_key("code")
            || !error.contains_key("message")
        {
            return Err(NodeError::invalid_output(
                "typed business error fields differ",
            ));
        }
        let code = text(take_output_field(&mut error, "code")?)?;
        if code.starts_with("cell.sdk.") {
            return Err(NodeError::invalid_output("reserved typed business code"));
        }
        let message = text(take_output_field(&mut error, "message")?)?;
        let mut value = NodeError::business(code, message);
        if let Some(field) = error.remove("field") {
            value = value.with_field(text(field)?);
        }
        Err(crate::native::validate_error(
            spec,
            value,
            InvocationLimits {
                error_bytes: limits.error_bytes,
                ..Default::default()
            },
        ))
    }
}
