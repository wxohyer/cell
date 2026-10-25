//! Per-object allocation-free lexical limits precede hashing and Serde allocation.
//! A streaming second pass enforces object-only DTOs and unique field/map keys.
use super::*;
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use std::collections::HashSet;
use std::fmt;

pub(super) struct LexicalStats {
    pub(super) work: u64,
}
pub(super) struct LexicalBounds {
    pub(super) bytes: u64,
    pub(super) depth: u16,
    pub(super) items: u64,
    pub(super) work: u64,
    pub(super) string_bytes: usize,
}
pub(super) fn lexical_preflight(
    bytes: &[u8],
    limits: PayloadCodecLimitsV1,
) -> Result<LexicalStats, PayloadError> {
    limits.validate()?;
    scan_json_lexically(
        bytes,
        LexicalBounds {
            bytes: limits.bytes,
            depth: limits.depth,
            items: limits.items,
            work: limits.work,
            string_bytes: limits.string_bytes,
        },
    )
}
pub(super) fn scan_json_lexically(
    bytes: &[u8],
    limits: LexicalBounds,
) -> Result<LexicalStats, PayloadError> {
    let len = u64::try_from(bytes.len()).map_err(|_| PayloadError::Overflow)?;
    if len > limits.bytes {
        return Err(PayloadError::Budget("bytes"));
    }
    if len > limits.work {
        return Err(PayloadError::Budget("work"));
    }
    let (mut at, mut depth, mut items) = (0usize, 0u16, 0u64);
    while at < bytes.len() {
        let byte = bytes[at];
        if byte.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        items = add(items, 1)?;
        if items > limits.items {
            return Err(PayloadError::Budget("items"));
        }
        if add(len, items)? > limits.work {
            return Err(PayloadError::Budget("work"));
        }
        match byte {
            b'{' | b'[' => {
                depth = depth.checked_add(1).ok_or(PayloadError::Overflow)?;
                if depth > limits.depth {
                    return Err(PayloadError::Budget("depth"));
                }
                at += 1;
            }
            b'}' | b']' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or(PayloadError::Invalid("JSON nesting"))?;
                at += 1;
            }
            b'"' => {
                at += 1;
                let start = at;
                let mut closed = false;
                while at < bytes.len() {
                    if at - start > limits.string_bytes {
                        return Err(PayloadError::Budget("string"));
                    }
                    match bytes[at] {
                        b'"' => {
                            at += 1;
                            closed = true;
                            break;
                        }
                        b'\\' => at = at.checked_add(2).ok_or(PayloadError::Overflow)?,
                        _ => at += 1,
                    }
                }
                if !closed {
                    return Err(PayloadError::Invalid("unterminated string"));
                }
            }
            b',' | b':' => at += 1,
            _ => {
                at += 1;
                while at < bytes.len()
                    && !bytes[at].is_ascii_whitespace()
                    && !matches!(bytes[at], b',' | b':' | b'}' | b']' | b'{' | b'[' | b'"')
                {
                    at += 1;
                }
            }
        }
    }
    require(depth == 0, "truncated JSON")?;
    Ok(LexicalStats {
        work: add(len, items)?,
    })
}
#[derive(Clone, Copy)]
enum Shape {
    Object,
    NonArray,
    ObjectArray,
}
struct Check {
    shape: Shape,
    limits: PayloadCodecLimitsV1,
}
impl<'de> DeserializeSeed<'de> for Check {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}
impl Check {
    fn scalar<E: Error>(&self) -> Result<(), E> {
        if matches!(self.shape, Shape::NonArray) {
            Ok(())
        } else {
            Err(E::custom("expected object or object array"))
        }
    }
}
impl<'de> Visitor<'de> for Check {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded unique-key object DTO")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        if matches!(self.shape, Shape::ObjectArray) {
            return Err(A::Error::custom("expected object array"));
        }
        let mut seen = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(A::Error::custom("duplicate JSON key"));
            }
            let shape = if matches!(key.as_str(), "affected_owners" | "forward" | "reverse") {
                Shape::ObjectArray
            } else {
                Shape::NonArray
            };
            map.next_value_seed(Check {
                shape,
                limits: self.limits,
            })?;
        }
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        if !matches!(self.shape, Shape::ObjectArray) {
            return Err(A::Error::custom("array cannot encode an object DTO"));
        }
        let mut count = 0usize;
        while seq
            .next_element_seed(Check {
                shape: Shape::Object,
                limits: self.limits,
            })?
            .is_some()
        {
            count = count
                .checked_add(1)
                .ok_or_else(|| A::Error::custom("array count overflow"))?;
            if count > self.limits.references {
                return Err(A::Error::custom("array fanout budget"));
            }
        }
        Ok(())
    }
    fn visit_bool<E: Error>(self, _: bool) -> Result<(), E> {
        self.scalar()
    }
    fn visit_i64<E: Error>(self, _: i64) -> Result<(), E> {
        self.scalar()
    }
    fn visit_u64<E: Error>(self, _: u64) -> Result<(), E> {
        self.scalar()
    }
    fn visit_f64<E: Error>(self, _: f64) -> Result<(), E> {
        self.scalar()
    }
    fn visit_str<E: Error>(self, _: &str) -> Result<(), E> {
        self.scalar()
    }
    fn visit_string<E: Error>(self, _: String) -> Result<(), E> {
        self.scalar()
    }
    fn visit_unit<E: Error>(self) -> Result<(), E> {
        self.scalar()
    }
    fn visit_none<E: Error>(self) -> Result<(), E> {
        self.scalar()
    }
}
pub(super) fn strict_object_preflight(
    bytes: &[u8],
    limits: PayloadCodecLimitsV1,
) -> Result<(), PayloadError> {
    let mut d = serde_json::Deserializer::from_slice(bytes);
    Check {
        shape: Shape::Object,
        limits,
    }
    .deserialize(&mut d)?;
    d.end()?;
    Ok(())
}
