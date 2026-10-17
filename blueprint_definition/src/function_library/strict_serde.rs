//! JSON-schema-shaped deserialization without a JSON-value intermediate.
//!
//! Serde's ordinary struct derive also accepts sequences. These macros declare
//! each DTO's fields once, retain derive's duplicate/unknown-field checks, and
//! route parsing exclusively through visit_map. Primitive enums only accept text.

use super::{ScalarConstraints, ScalarType, ScalarValue, integer_serde};
use serde::{
    Deserialize, Deserializer,
    de::{self, Error, MapAccess, Visitor},
};
use std::{fmt, marker::PhantomData};

macro_rules! strict_map_struct {
    ($(#[$meta:meta])* pub struct $name:ident {
        $($(#[$field_meta:meta])* pub $field:ident: $ty:ty),* $(,)?
    }) => {
        $(#[$meta])*
        pub struct $name { $($(#[$field_meta])* pub $field: $ty),* }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Fields { $($(#[$field_meta])* $field: $ty),* }
                let fields: Fields = strict_serde::map_only(deserializer)?;
                Ok(Self { $($field: fields.$field),* })
            }
        }
    };
}
pub(crate) use strict_map_struct;

macro_rules! strict_string_enum {
    ($(#[$meta:meta])* pub enum $name:ident {
        $($variant:ident => $wire:literal),* $(,)?
    }) => {
        $(#[$meta])*
        pub enum $name { $(#[serde(rename = $wire)] $variant),* }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct TextVisitor;
                impl<'de> serde::de::Visitor<'de> for TextVisitor {
                    type Value = $name;
                    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        formatter.write_str(concat!(stringify!($name), " string"))
                    }
                    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<$name, E> {
                        match value {
                            $($wire => Ok($name::$variant),)*
                            _ => Err(E::unknown_variant(value, &[$($wire),*])),
                        }
                    }
                }
                deserializer.deserialize_str(TextVisitor)
            }
        }
    };
}

macro_rules! strict_tagged_enum {
    ($(#[$meta:meta])* pub enum $name:ident {
        $($variant:ident => $wire:literal { $($(#[$field_meta:meta])* $field:ident: $ty:ty),* $(,)? }),* $(,)?
    }) => {
        $(#[$meta])*
        #[serde(tag = "kind", deny_unknown_fields)]
        pub enum $name { $(#[serde(rename = $wire)] $variant { $($(#[$field_meta])* $field: $ty),* }),* }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                #[derive(serde::Deserialize)]
                #[serde(tag = "kind", deny_unknown_fields)]
                enum Fields { $(#[serde(rename = $wire)] $variant { $($(#[$field_meta])* $field: $ty),* }),* }
                let fields: Fields = strict_serde::map_only(deserializer)?;
                Ok(match fields { $(Fields::$variant { $($field),* } => Self::$variant { $($field),* }),* })
            }
        }
    };
}
pub(crate) use strict_tagged_enum;

pub(crate) fn map_only<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct ObjectVisitor<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;
        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an object")
        }
        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(de::value::MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(ObjectVisitor(PhantomData))
}

impl<'de> Deserialize<'de> for ScalarType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldType;
        impl<'de> Visitor<'de> for FieldType {
            type Value = ScalarType;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a primitive field type string or exact named type object")
            }
            fn visit_str<E: Error>(self, value: &str) -> Result<ScalarType, E> {
                match value {
                    "boolean" => Ok(ScalarType::Boolean),
                    "integer" => Ok(ScalarType::Integer),
                    "number" => Ok(ScalarType::Number),
                    "number32" => Ok(ScalarType::Number32),
                    "string" => Ok(ScalarType::String),
                    "bytes" => Ok(ScalarType::Bytes),
                    "color" => Ok(ScalarType::Color),
                    "vector" => Ok(ScalarType::Vector),
                    _ => Err(E::unknown_variant(
                        value,
                        &[
                            "boolean", "integer", "number", "number32", "string", "bytes", "color",
                            "vector",
                        ],
                    )),
                }
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<ScalarType, M::Error> {
                let (mut kind, mut type_id) = (None, None);
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "kind" if kind.is_none() => kind = Some(map.next_value::<String>()?),
                        "type_id" if type_id.is_none() => {
                            type_id = Some(map.next_value::<crate::TypeId>()?)
                        }
                        "kind" => return Err(M::Error::duplicate_field("kind")),
                        "type_id" => return Err(M::Error::duplicate_field("type_id")),
                        _ => return Err(M::Error::unknown_field(&key, &["kind", "type_id"])),
                    }
                }
                if kind.as_deref() != Some("named") {
                    return Err(M::Error::custom("named type object requires kind=named"));
                }
                Ok(ScalarType::Named(
                    type_id.ok_or_else(|| M::Error::missing_field("type_id"))?,
                ))
            }
        }
        deserializer.deserialize_any(FieldType)
    }
}

// Values remain scalars while waiting for a kind field that can appear last.
// This is not an unbounded tree or a map: unknown/duplicate keys are rejected
// by the streaming caller before any field can be silently overwritten.
enum RawScalar {
    Boolean(bool),
    Number(f64),
    String(String),
}

impl<'de> Deserialize<'de> for RawScalar {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ScalarVisitor;
        impl<'de> Visitor<'de> for ScalarVisitor {
            type Value = RawScalar;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a boolean, number or string scalar")
            }
            fn visit_bool<E: Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(RawScalar::Boolean(value))
            }
            fn visit_i64<E: Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(RawScalar::Number(value as f64))
            }
            fn visit_u64<E: Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(RawScalar::Number(value as f64))
            }
            fn visit_f64<E: Error>(self, value: f64) -> Result<Self::Value, E> {
                Ok(RawScalar::Number(value))
            }
            fn visit_str<E: Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(RawScalar::String(value.into()))
            }
            fn visit_string<E: Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(RawScalar::String(value))
            }
        }
        deserializer.deserialize_any(ScalarVisitor)
    }
}

impl RawScalar {
    fn integer<E: Error>(self) -> Result<i64, E> {
        match self {
            Self::String(value) => integer_serde::parse(&value),
            _ => Err(E::custom("integer requires a canonical decimal string")),
        }
    }
    fn number<E: Error>(self) -> Result<f64, E> {
        match self {
            Self::Number(value) => Ok(value),
            _ => Err(E::custom("number requires a JSON number")),
        }
    }
}

impl<'de> Deserialize<'de> for ScalarValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ValueVisitor;
        impl<'de> Visitor<'de> for ValueVisitor {
            type Value = ScalarValue;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a scalar object containing kind and value")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut kind = None;
                let mut value = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "kind" if kind.is_none() => kind = Some(map.next_value::<ScalarType>()?),
                        "value" if value.is_none() => value = Some(map.next_value::<RawScalar>()?),
                        "kind" => return Err(M::Error::duplicate_field("kind")),
                        "value" => return Err(M::Error::duplicate_field("value")),
                        _ => return Err(M::Error::unknown_field(&key, &["kind", "value"])),
                    }
                }
                let kind = kind.ok_or_else(|| M::Error::missing_field("kind"))?;
                let value = value.ok_or_else(|| M::Error::missing_field("value"))?;
                match (kind, value) {
                    (ScalarType::Boolean, RawScalar::Boolean(value)) => {
                        Ok(ScalarValue::Boolean(value))
                    }
                    (ScalarType::Integer, value) => value.integer().map(ScalarValue::Integer),
                    (ScalarType::Number, value) => value.number().map(ScalarValue::Number),
                    (ScalarType::String, RawScalar::String(value)) => {
                        Ok(ScalarValue::String(value))
                    }
                    _ => Err(M::Error::custom("scalar value does not match kind")),
                }
            }
        }
        deserializer.deserialize_map(ValueVisitor)
    }
}

impl<'de> Deserialize<'de> for ScalarConstraints {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ConstraintsVisitor;
        impl<'de> Visitor<'de> for ConstraintsVisitor {
            type Value = ScalarConstraints;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a tagged constraints object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let (mut kind, mut min, mut max, mut max_bytes) = (None, None, None, None);
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "kind" if kind.is_none() => kind = Some(map.next_value::<String>()?),
                        "min" if min.is_none() => min = Some(map.next_value::<RawScalar>()?),
                        "max" if max.is_none() => max = Some(map.next_value::<RawScalar>()?),
                        "max_bytes" if max_bytes.is_none() => {
                            max_bytes = Some(map.next_value::<u32>()?)
                        }
                        "kind" => return Err(M::Error::duplicate_field("kind")),
                        "min" => return Err(M::Error::duplicate_field("min")),
                        "max" => return Err(M::Error::duplicate_field("max")),
                        "max_bytes" => return Err(M::Error::duplicate_field("max_bytes")),
                        _ => {
                            return Err(M::Error::unknown_field(
                                &key,
                                &["kind", "min", "max", "max_bytes"],
                            ));
                        }
                    }
                }
                let kind = kind.ok_or_else(|| M::Error::missing_field("kind"))?;
                match kind.as_str() {
                    "none" if min.is_none() && max.is_none() && max_bytes.is_none() => {
                        Ok(ScalarConstraints::None)
                    }
                    "integer" if max_bytes.is_none() => Ok(ScalarConstraints::Integer {
                        min: min.map(RawScalar::integer::<M::Error>).transpose()?,
                        max: max.map(RawScalar::integer::<M::Error>).transpose()?,
                    }),
                    "number" if max_bytes.is_none() => Ok(ScalarConstraints::Number {
                        min: min.map(RawScalar::number::<M::Error>).transpose()?,
                        max: max.map(RawScalar::number::<M::Error>).transpose()?,
                    }),
                    "string" if min.is_none() && max.is_none() => Ok(ScalarConstraints::String {
                        max_bytes: max_bytes.ok_or_else(|| M::Error::missing_field("max_bytes"))?,
                    }),
                    "bytes" if min.is_none() && max.is_none() => Ok(ScalarConstraints::Bytes {
                        max_bytes: max_bytes.ok_or_else(|| M::Error::missing_field("max_bytes"))?,
                    }),
                    "none" | "integer" | "number" | "string" | "bytes" => Err(M::Error::custom(
                        "constraints contain fields not allowed by their kind",
                    )),
                    _ => Err(M::Error::unknown_variant(
                        &kind,
                        &["none", "integer", "number", "string", "bytes"],
                    )),
                }
            }
        }
        deserializer.deserialize_map(ConstraintsVisitor)
    }
}
