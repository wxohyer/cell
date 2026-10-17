//! Bound the syntax tree before serde buffers a kind/value object whose kind
//! appears last. Callers also bound encoded input before invoking this codec.
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeSeed, IntoDeserializer, MapAccess, SeqAccess, Visitor},
};
use std::{collections::BTreeMap, fmt};
const BYTES: usize = 16 * 1024 * 1024;
struct Budget {
    bytes: usize,
    nodes: usize,
}
impl Budget {
    fn add<E: de::Error>(&mut self, n: usize) -> Result<(), E> {
        self.bytes = self
            .bytes
            .checked_add(n)
            .filter(|n| *n <= BYTES)
            .ok_or_else(|| E::custom("library value parse allocation budget exceeded"))?;
        Ok(())
    }
    fn enter<E: de::Error>(&mut self, depth: usize) -> Result<(), E> {
        self.nodes += 1;
        if depth > 128 || self.nodes > 131072 {
            return Err(E::custom("library value parse depth/node budget exceeded"));
        }
        self.add(256)
    }
    fn text<E: de::Error>(&mut self, len: usize, capacity: usize, key: bool) -> Result<(), E> {
        if len > if key { 128 } else { 64 * 1024 } {
            return Err(E::custom("library value parse string/key budget exceeded"));
        }
        self.add(capacity)
    }
}
enum Raw {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Text(String),
    List(Vec<Raw>),
    Object(BTreeMap<String, Raw>),
}
struct Seed<'a> {
    b: &'a mut Budget,
    depth: usize,
}
impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = Raw;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Raw, D::Error> {
        self.b.enter(self.depth)?;
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Seed<'_> {
    type Value = Raw;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded library author syntax")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Raw, E> {
        Ok(Raw::Null)
    }
    fn visit_none<E: de::Error>(self) -> Result<Raw, E> {
        Ok(Raw::Null)
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Raw, E> {
        Ok(Raw::Bool(v))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Raw, E> {
        Ok(Raw::Int(v))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Raw, E> {
        Ok(Raw::UInt(v))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Raw, E> {
        if !v.is_finite() {
            return Err(E::custom("library numbers must be finite"));
        }
        Ok(Raw::Float(v))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Raw, E> {
        self.b.text(v.len(), v.len(), false)?;
        Ok(Raw::Text(v.into()))
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Raw, E> {
        self.b.text(v.len(), v.capacity(), false)?;
        Ok(Raw::Text(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Raw, A::Error> {
        let mut out = Vec::new();
        loop {
            if out.len() >= 4096 {
                return match a.next_element_seed(Reject)? {
                    None => Ok(Raw::List(out)),
                    Some(()) => unreachable!(),
                };
            }
            self.b.add(256)?;
            let Some(v) = a.next_element_seed(Seed {
                b: self.b,
                depth: self.depth + 1,
            })?
            else {
                break;
            };
            out.push(v);
        }
        Ok(Raw::List(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Raw, A::Error> {
        let mut out = BTreeMap::new();
        loop {
            self.b.add(384)?;
            let Some(key) = a.next_key_seed(Key { b: self.b })? else {
                break;
            };
            if out.len() >= 256 {
                return Err(de::Error::custom(
                    "library value parse map count budget exceeded",
                ));
            }
            if out.contains_key(&key) {
                return Err(de::Error::custom("duplicate library value key"));
            }
            let v = a.next_value_seed(Seed {
                b: self.b,
                depth: self.depth + 1,
            })?;
            out.insert(key, v);
        }
        Ok(Raw::Object(out))
    }
}
struct Key<'a> {
    b: &'a mut Budget,
}
impl<'de> DeserializeSeed<'de> for Key<'_> {
    type Value = String;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<String, D::Error> {
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for Key<'_> {
    type Value = String;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a bounded library key")
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<String, E> {
        self.b.text(v.len(), v.len(), true)?;
        Ok(v.into())
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<String, E> {
        self.b.text(v.len(), v.capacity(), true)?;
        Ok(v)
    }
}
struct Reject;
impl<'de> DeserializeSeed<'de> for Reject {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, _: D) -> Result<(), D::Error> {
        Err(de::Error::custom(
            "library value parse array count budget exceeded",
        ))
    }
}
impl<'de> IntoDeserializer<'de, de::value::Error> for Raw {
    type Deserializer = Self;
    fn into_deserializer(self) -> Self {
        self
    }
}
impl<'de> Deserializer<'de> for Raw {
    type Error = de::value::Error;
    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Self::Error> {
        match self {
            Self::Null => v.visit_unit(),
            Self::Bool(x) => v.visit_bool(x),
            Self::Int(x) => v.visit_i64(x),
            Self::UInt(x) => v.visit_u64(x),
            Self::Float(x) => v.visit_f64(x),
            Self::Text(x) => v.visit_string(x),
            Self::List(x) => de::value::SeqDeserializer::new(x.into_iter()).deserialize_any(v),
            Self::Object(x) => de::value::MapDeserializer::new(x.into_iter()).deserialize_any(v),
        }
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Self::Error> {
        if matches!(self, Self::Null) {
            v.visit_none()
        } else {
            v.visit_some(self)
        }
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        v: V,
    ) -> Result<V::Value, Self::Error> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Self::Error> {
        match self {
            Self::Object(x) => {
                de::value::MapDeserializer::new(x.into_iter()).deserialize_enum(name, variants, v)
            }
            Self::Text(x) => de::value::StringDeserializer::<Self::Error>::new(x)
                .deserialize_enum(name, variants, v),
            _ => Err(de::Error::custom(
                "library enum requires its exact object shape",
            )),
        }
    }
    serde::forward_to_deserialize_any! {bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier ignored_any}
}
pub(super) fn decode<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    let mut budget = Budget { bytes: 0, nodes: 0 };
    let raw = Seed {
        b: &mut budget,
        depth: 0,
    }
    .deserialize(d)?;
    super::strict_serde::map_only::<_, T>(raw).map_err(de::Error::custom)
}
