//! Exact integers never pass through an IEEE-754 JSON number in the guest protocol.
use serde::{Serialize, Serializer, de::Error};

pub(super) struct Decimal<'a>(pub &'a i64);
impl Serialize for Decimal<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize(self.0, serializer)
    }
}

pub fn serialize<S: Serializer>(value: &i64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

pub(super) fn parse<E: Error>(text: &str) -> Result<i64, E> {
    let value: i64 = text.parse().map_err(E::custom)?;
    if value.to_string() != text {
        return Err(E::custom("integer must use canonical decimal spelling"));
    }
    Ok(value)
}

pub mod optional {
    use super::*;

    pub fn serialize<S: Serializer>(value: &Option<i64>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => super::serialize(value, serializer),
            None => serializer.serialize_none(),
        }
    }
}
