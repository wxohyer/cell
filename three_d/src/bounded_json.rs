//! One streaming JSON preflight for 3D codecs. It rejects duplicate decoded keys
//! and budgets structure/text before allocating a domain DTO or retained JSON tree.
use crate::asset::{AssetError, AssetResult};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::{borrow::Cow, collections::BTreeSet, fmt};

pub struct JsonLimits<'a> {
    pub max_bytes: u64,
    pub max_depth: usize,
    pub max_values: usize,
    pub max_text_bytes: usize,
    pub max_string_bytes: usize,
    pub max_object_entries: usize,
    pub max_array_entries: usize,
    /// Codec-owned top-level collection names, including one nested envelope.
    pub named_arrays: &'a [(&'static str, usize)],
}
struct Budget<'a> {
    limits: JsonLimits<'a>,
    values: usize,
    text: usize,
}
struct ValueSeed<'a, 'b> {
    budget: &'a mut Budget<'b>,
    depth: usize,
    array_limit: usize,
}
impl Budget<'_> {
    fn count<E: de::Error>(&mut self, depth: usize) -> Result<(), E> {
        if depth > self.limits.max_depth || self.values >= self.limits.max_values {
            return Err(E::custom("JSON structure budget exceeded"));
        }
        self.values += 1;
        Ok(())
    }
    fn text<E: de::Error>(&mut self, text: &str) -> Result<(), E> {
        if text.len() > self.limits.max_string_bytes
            || text.len() > self.limits.max_text_bytes.saturating_sub(self.text)
        {
            return Err(E::custom("JSON text budget exceeded"));
        }
        self.text += text.len();
        Ok(())
    }
}
impl<'de> DeserializeSeed<'de> for ValueSeed<'_, '_> {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        self.budget.count(self.depth)?;
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for ValueSeed<'_, '_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded JSON without duplicate keys")
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<(), E> {
        if value.is_finite() {
            Ok(())
        } else {
            Err(E::custom("nonfinite JSON number"))
        }
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<(), E> {
        self.budget.text(value)
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_none<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut count = 0usize;
        loop {
            if count >= self.array_limit {
                if seq.next_element_seed(RejectValue)?.is_none() {
                    return Ok(());
                }
                unreachable!();
            }
            let array_limit = self.budget.limits.max_array_entries;
            if seq
                .next_element_seed(ValueSeed {
                    budget: self.budget,
                    depth: self.depth + 1,
                    array_limit,
                })?
                .is_none()
            {
                return Ok(());
            }
            count += 1;
        }
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut keys = BTreeSet::new();
        loop {
            let reject = keys.len() >= self.budget.limits.max_object_entries;
            let Some(key) = map.next_key_seed(KeySeed {
                budget: self.budget,
                reject,
            })?
            else {
                return Ok(());
            };
            if keys.contains(key.as_ref()) {
                return Err(de::Error::custom("duplicate JSON object key"));
            }
            let limit = if self.depth <= 1 {
                self.budget
                    .limits
                    .named_arrays
                    .iter()
                    .find_map(|(name, limit)| (*name == key.as_ref()).then_some(*limit))
                    .unwrap_or(self.budget.limits.max_array_entries)
            } else {
                self.budget.limits.max_array_entries
            };
            keys.insert(key.into_owned());
            map.next_value_seed(ValueSeed {
                budget: self.budget,
                depth: self.depth + 1,
                array_limit: limit,
            })?;
        }
    }
}
struct RejectValue;
impl<'de> DeserializeSeed<'de> for RejectValue {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, _: D) -> Result<(), D::Error> {
        Err(de::Error::custom("JSON array budget exceeded"))
    }
}
struct KeySeed<'a, 'b> {
    budget: &'a mut Budget<'b>,
    reject: bool,
}
impl<'de> DeserializeSeed<'de> for KeySeed<'_, '_> {
    type Value = Cow<'de, str>;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        if self.reject {
            return Err(de::Error::custom("JSON object entry budget exceeded"));
        }
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for KeySeed<'_, '_> {
    type Value = Cow<'de, str>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded object key")
    }
    fn visit_borrowed_str<E: de::Error>(self, value: &'de str) -> Result<Self::Value, E> {
        self.budget.text(value)?;
        Ok(Cow::Borrowed(value))
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        self.budget.text(value)?;
        Ok(Cow::Owned(value.into()))
    }
}
pub fn validate(bytes: &[u8], limits: JsonLimits<'_>) -> AssetResult<()> {
    if bytes.len() as u64 > limits.max_bytes {
        return Err(AssetError::Budget);
    }
    let array_limit = limits.max_array_entries;
    let mut budget = Budget {
        limits,
        values: 0,
        text: 0,
    };
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    ValueSeed {
        budget: &mut budget,
        depth: 0,
        array_limit,
    }
    .deserialize(&mut decoder)?;
    decoder.end()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn limits() -> JsonLimits<'static> {
        JsonLimits {
            max_bytes: 4096,
            max_depth: 8,
            max_values: 64,
            max_text_bytes: 128,
            max_string_bytes: 64,
            max_object_entries: 16,
            max_array_entries: 16,
            named_arrays: &[("entities", 1)],
        }
    }
    #[test]
    fn nested_and_escaped_duplicate_keys_are_rejected_without_a_json_tree() {
        assert!(validate(br#"{"outer":{"same":1,"sa\u006de":2}}"#, limits()).is_err());
        assert!(validate(br#"{"outer":{"first":1,"second":2}}"#, limits()).is_ok());
    }
    #[test]
    fn collection_values_and_text_have_independent_preconstruction_budgets() {
        assert!(
            validate(br#"{"entities":[{},{}]}"#, limits())
                .unwrap_err()
                .to_string()
                .contains("array budget")
        );
        let mut budget = limits();
        budget.max_values = 2;
        assert!(
            validate(br#"[1,2]"#, budget)
                .unwrap_err()
                .to_string()
                .contains("structure budget")
        );
        let mut budget = limits();
        budget.max_string_bytes = 3;
        assert!(
            validate(br#""long""#, budget)
                .unwrap_err()
                .to_string()
                .contains("text budget")
        );
    }
}
