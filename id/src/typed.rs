use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{CellId, IdError};

pub trait TypedCellId:
    Clone + Copy + Eq + Ord + std::hash::Hash + fmt::Debug + fmt::Display + FromStr<Err = IdError>
{
    const PREFIX: &'static str;

    fn from_raw(raw: CellId) -> Self;
    fn as_raw(&self) -> &CellId;

    fn into_raw(self) -> CellId {
        *self.as_raw()
    }
}

pub fn parse_typed_id(value: &str, expected: &'static str) -> Result<CellId, IdError> {
    let Some((actual, raw)) = value.split_once(':') else {
        return Err(IdError::MissingPrefix { expected });
    };
    if actual != expected {
        return Err(IdError::UnexpectedPrefix {
            expected,
            actual: actual.to_owned(),
        });
    }
    raw.parse()
}

pub fn display_typed_id(
    raw: &CellId,
    prefix: &'static str,
    formatter: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    write!(formatter, "{prefix}:{raw}")
}

pub fn serialize_typed_id<S>(
    raw: &CellId,
    prefix: &'static str,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    if serializer.is_human_readable() {
        serializer.collect_str(&TypedDisplay { raw, prefix })
    } else {
        raw.serialize(serializer)
    }
}

pub fn deserialize_typed_id<'de, D>(
    prefix: &'static str,
    deserializer: D,
) -> Result<CellId, D::Error>
where
    D: Deserializer<'de>,
{
    if deserializer.is_human_readable() {
        let value = String::deserialize(deserializer)?;
        parse_typed_id(&value, prefix).map_err(serde::de::Error::custom)
    } else {
        CellId::deserialize(deserializer)
    }
}

struct TypedDisplay<'a> {
    raw: &'a CellId,
    prefix: &'static str,
}

impl fmt::Display for TypedDisplay<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        display_typed_id(self.raw, self.prefix, formatter)
    }
}

#[macro_export]
macro_rules! define_id {
    ($(#[$meta:meta])* $vis:vis struct $name:ident($prefix:literal)) => {
        const _: () = assert!(!$prefix.is_empty(), "Cell ID prefix cannot be empty");

        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        $vis struct $name($crate::CellId);

        impl $name {
            pub const PREFIX: &'static str = $prefix;

            pub fn from_raw(raw: $crate::CellId) -> Self {
                Self(raw)
            }

            pub fn as_raw(&self) -> &$crate::CellId {
                &self.0
            }

            pub fn into_raw(self) -> $crate::CellId {
                self.0
            }

            pub fn from_bytes(bytes: [u8; 16]) -> Result<Self, $crate::IdError> {
                $crate::CellId::from_bytes(bytes).map(Self)
            }

            pub fn to_bytes(self) -> [u8; 16] {
                self.0.to_bytes()
            }
        }

        impl $crate::TypedCellId for $name {
            const PREFIX: &'static str = $prefix;

            fn from_raw(raw: $crate::CellId) -> Self {
                Self(raw)
            }

            fn as_raw(&self) -> &$crate::CellId {
                &self.0
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                $crate::display_typed_id(&self.0, $prefix, formatter)
            }
        }

        impl ::std::fmt::Debug for $name {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                formatter.debug_tuple(stringify!($name)).field(&self.to_string()).finish()
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = $crate::IdError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                $crate::parse_typed_id(value, $prefix).map(Self)
            }
        }

        impl $crate::__private::serde::Serialize for $name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: $crate::__private::serde::Serializer,
            {
                $crate::serialize_typed_id(&self.0, $prefix, serializer)
            }
        }

        impl<'de> $crate::__private::serde::Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: $crate::__private::serde::Deserializer<'de>,
            {
                $crate::deserialize_typed_id($prefix, deserializer).map(Self)
            }
        }
    };
}
