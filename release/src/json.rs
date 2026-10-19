use std::fmt;

use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use crate::{ReaderLimits, ReleaseError, Result};

/// Scan raw tokens before constructing strings/collections. Raw escaped string
/// length bounds decoded length too; escaped long strings are conservatively rejected.
fn preflight(bytes: &[u8], limits: &ReaderLimits) -> Result<()> {
    let mut depth = 0usize;
    let mut string_start = None;
    let mut escaped = false;
    let mut items = 0usize;
    for (offset, byte) in bytes.iter().copied().enumerate() {
        if let Some(start) = string_start {
            if offset - start > limits.max_json_string_bytes {
                return Err(ReleaseError::BudgetExceeded("JSON string bytes".into()));
            }
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                string_start = None;
            }
            continue;
        }
        match byte {
            b'"' => {
                string_start = Some(offset + 1);
                items += 1;
            }
            b'[' | b'{' => {
                depth += 1;
                items += 1;
                if depth > limits.max_json_depth {
                    return Err(ReleaseError::BudgetExceeded("JSON depth".into()));
                }
            }
            b']' | b'}' => {
                depth = depth.saturating_sub(1);
            }
            b',' | b':' => {
                items += 1;
            }
            _ => {}
        }
        if items > limits.max_json_items {
            return Err(ReleaseError::BudgetExceeded("JSON item count".into()));
        }
    }
    Ok(())
}

pub(crate) fn decode(bytes: &[u8], limits: &ReaderLimits) -> Result<Value> {
    preflight(bytes, limits)?;
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    let value = UniqueValue {
        limits,
        array_limit: limits.max_json_items,
        root: true,
    }
    .deserialize(&mut decoder)?;
    decoder.end()?;
    Ok(value)
}

struct UniqueValue<'a> {
    limits: &'a ReaderLimits,
    array_limit: usize,
    root: bool,
}

impl<'de> DeserializeSeed<'de> for UniqueValue<'_> {
    type Value = Value;

    fn deserialize<D>(self, decoder: D) -> std::result::Result<Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        decoder.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for UniqueValue<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("JSON without duplicate object members")
    }

    fn visit_map<A>(self, mut map: A) -> std::result::Result<Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut result = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if result.contains_key(&key) {
                return Err(serde::de::Error::custom(format!("duplicate field {key}")));
            }
            let array_limit = if self.root && key == "resources" {
                self.limits.max_resources
            } else if self.root && key == "chunks" {
                self.limits.max_chunks
            } else {
                self.limits.max_json_items
            };
            result.insert(
                key,
                map.next_value_seed(UniqueValue {
                    limits: self.limits,
                    array_limit,
                    root: false,
                })?,
            );
        }
        Ok(Value::Object(result))
    }

    fn visit_seq<A>(self, mut sequence: A) -> std::result::Result<Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut result = Vec::new();
        while let Some(value) = sequence.next_element_seed(UniqueValue {
            limits: self.limits,
            array_limit: self.limits.max_json_items,
            root: false,
        })? {
            if result.len() >= self.array_limit {
                return Err(serde::de::Error::custom("JSON collection exceeds budget"));
            }
            result.push(value);
        }
        Ok(Value::Array(result))
    }

    fn visit_bool<E>(self, value: bool) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_i64<E>(self, value: i64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_u64<E>(self, value: u64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_f64<E>(self, value: f64) -> std::result::Result<Value, E>
    where
        E: serde::de::Error,
    {
        serde_json::Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("nonfinite number"))
    }
    fn visit_str<E>(self, value: &str) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_string<E>(self, value: String) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_unit<E>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }
}
