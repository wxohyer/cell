//! The narrow library-field codec for the existing AuthorValue authority.
//! Integer leaves retain the scalar ABI's canonical decimal strings. Ordinary
//! Blueprint AuthorValue fields keep their existing codec. No runtime reference
//! or Source capability can be represented here.
use crate::{AuthorValue, FieldId, ImportId, LibraryImportId, PinType, TypeId, VariantId};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq, SerializeStruct},
};
use std::collections::BTreeMap;

/// Borrowed serialization also serves canonical contract projection without
/// constructing a second owned candidate tree.
pub struct Borrowed<'a>(pub &'a AuthorValue);
impl Serialize for Borrowed<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if matches!(self.0, AuthorValue::Array {ty,..}|AuthorValue::Struct {ty,..}|AuthorValue::Enum {ty,..}
            if !matches!(ty,PinType::NamedType(_)|PinType::LibraryType {..}|PinType::ImportedLibraryType {..}))
        {
            return Err(serde::ser::Error::custom(
                "library compound data requires a nominal library type address",
            ));
        }
        if matches!(self.0, AuthorValue::Number(v) if !v.is_finite())
            || matches!(self.0, AuthorValue::Color(v) if v.iter().any(|v|!v.is_finite()))
            || matches!(self.0, AuthorValue::Vector(v) if v.iter().any(|v|!v.is_finite()))
        {
            return Err(serde::ser::Error::custom("library numbers must be finite"));
        }
        let kind = match self.0 {
            AuthorValue::Integer(_) => "integer",
            AuthorValue::Number(_) => "number",
            AuthorValue::Boolean(_) => "boolean",
            AuthorValue::String(_) => "string",
            AuthorValue::Text(_) => "text",
            AuthorValue::Name(_) => "name",
            AuthorValue::Color(_) => "color",
            AuthorValue::Vector(_) => "vector",
            AuthorValue::Array { .. } => "array",
            AuthorValue::Struct { .. } => "struct",
            AuthorValue::Enum { .. } => "enum",
            AuthorValue::Binding(_) | AuthorValue::None => {
                return Err(serde::ser::Error::custom(
                    "library data cannot contain runtime references or None",
                ));
            }
        };
        let mut out = s.serialize_struct("LibraryAuthorValue", 2)?;
        out.serialize_field("kind", kind)?;
        match self.0 {
            AuthorValue::Integer(v) => {
                out.serialize_field("value", &super::integer_serde::Decimal(v))?
            }
            AuthorValue::Number(v) => out.serialize_field("value", v)?,
            AuthorValue::Boolean(v) => out.serialize_field("value", v)?,
            AuthorValue::String(v) | AuthorValue::Text(v) | AuthorValue::Name(v) => {
                out.serialize_field("value", v)?
            }
            AuthorValue::Color(v) => out.serialize_field("value", v)?,
            AuthorValue::Vector(v) => out.serialize_field("value", v)?,
            AuthorValue::Array { ty, items } => {
                out.serialize_field("value", &ArrayRef { ty: *ty, items })?
            }
            AuthorValue::Struct { ty, fields } => {
                out.serialize_field("value", &StructRef { ty: *ty, fields })?
            }
            AuthorValue::Enum { ty, variant } => out.serialize_field(
                "value",
                &EnumRef {
                    ty: *ty,
                    variant: *variant,
                },
            )?,
            _ => unreachable!("rejected above"),
        }
        out.end()
    }
}
struct ItemsRef<'a>(&'a [AuthorValue]);
impl Serialize for ItemsRef<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_seq(Some(self.0.len()))?;
        for v in self.0 {
            out.serialize_element(&Borrowed(v))?;
        }
        out.end()
    }
}
struct FieldsRef<'a>(&'a BTreeMap<FieldId, AuthorValue>);
impl Serialize for FieldsRef<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in self.0 {
            out.serialize_entry(k, &Borrowed(v))?;
        }
        out.end()
    }
}
struct ArrayRef<'a> {
    ty: PinType,
    items: &'a [AuthorValue],
}
impl Serialize for ArrayRef<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_struct("Array", 2)?;
        out.serialize_field("ty", &self.ty)?;
        out.serialize_field("items", &ItemsRef(self.items))?;
        out.end()
    }
}
struct StructRef<'a> {
    ty: PinType,
    fields: &'a BTreeMap<FieldId, AuthorValue>,
}
impl Serialize for StructRef<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_struct("Struct", 2)?;
        out.serialize_field("ty", &self.ty)?;
        out.serialize_field("fields", &FieldsRef(self.fields))?;
        out.end()
    }
}
#[derive(Serialize)]
struct EnumRef {
    ty: PinType,
    variant: VariantId,
}

struct Owned(AuthorValue);
fn integer<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let s = String::deserialize(d)?;
    super::integer_serde::parse(&s)
}
fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    super::strict_serde::map_only(d)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LibraryAddress {
    import: LibraryImportId,
    type_id: TypeId,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportedAddress {
    import: ImportId,
    library: LibraryImportId,
    type_id: TypeId,
}
struct AddressSeed<T>(std::marker::PhantomData<T>);
impl<'de, T: Deserialize<'de>> serde::de::DeserializeSeed<'de> for AddressSeed<T> {
    type Value = T;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<T, D::Error> {
        super::strict_serde::map_only(d)
    }
}
fn nominal<'de, D: Deserializer<'de>>(d: D) -> Result<PinType, D::Error> {
    struct Address;
    impl<'de> serde::de::Visitor<'de> for Address {
        type Value = PinType;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("one exact nominal library type address")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<PinType, A::Error> {
            let key = a
                .next_key::<String>()?
                .ok_or_else(|| serde::de::Error::custom("missing nominal type address"))?;
            let result = match key.as_str() {
                "named_type" => PinType::NamedType(a.next_value::<TypeId>()?),
                "library_type" => {
                    let v =
                        a.next_value_seed(AddressSeed::<LibraryAddress>(std::marker::PhantomData))?;
                    PinType::LibraryType {
                        import: v.import,
                        type_id: v.type_id,
                    }
                }
                "imported_library_type" => {
                    let v = a.next_value_seed(AddressSeed::<ImportedAddress>(
                        std::marker::PhantomData,
                    ))?;
                    PinType::ImportedLibraryType {
                        import: v.import,
                        library: v.library,
                        type_id: v.type_id,
                    }
                }
                _ => {
                    return Err(serde::de::Error::custom(
                        "foreign or non-nominal library type address",
                    ));
                }
            };
            if a.next_key::<serde::de::IgnoredAny>()?.is_some() {
                return Err(serde::de::Error::custom(
                    "nominal type address requires exactly one key",
                ));
            }
            Ok(result)
        }
    }
    d.deserialize_map(Address)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Array {
    #[serde(deserialize_with = "nominal")]
    ty: PinType,
    items: Vec<Owned>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Struct {
    #[serde(deserialize_with = "nominal")]
    ty: PinType,
    #[serde(deserialize_with = "unique_fields")]
    fields: BTreeMap<FieldId, Owned>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enum {
    #[serde(deserialize_with = "nominal")]
    ty: PinType,
    variant: VariantId,
}
fn unique_fields<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<FieldId, Owned>, D::Error> {
    crate::data::deserialize_unique_map(d)
}
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Wire {
    Integer(#[serde(deserialize_with = "integer")] i64),
    Number(f64),
    Boolean(bool),
    String(String),
    Text(String),
    Name(String),
    Color([f32; 4]),
    Vector([f64; 3]),
    Array(#[serde(deserialize_with = "object")] Array),
    Struct(#[serde(deserialize_with = "object")] Struct),
    Enum(#[serde(deserialize_with = "object")] Enum),
}
impl<'de> Deserialize<'de> for Owned {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = match super::strict_serde::map_only::<_, Wire>(d)? {
            Wire::Integer(v) => AuthorValue::Integer(v),
            Wire::Number(v) => AuthorValue::Number(v),
            Wire::Boolean(v) => AuthorValue::Boolean(v),
            Wire::String(v) => AuthorValue::String(v),
            Wire::Text(v) => AuthorValue::Text(v),
            Wire::Name(v) => AuthorValue::Name(v),
            Wire::Color(v) => AuthorValue::Color(v),
            Wire::Vector(v) => AuthorValue::Vector(v),
            Wire::Array(v) => AuthorValue::Array {
                ty: v.ty,
                items: v.items.into_iter().map(|v| v.0).collect(),
            },
            Wire::Struct(v) => AuthorValue::Struct {
                ty: v.ty,
                fields: v.fields.into_iter().map(|(k, v)| (k, v.0)).collect(),
            },
            Wire::Enum(v) => AuthorValue::Enum {
                ty: v.ty,
                variant: v.variant,
            },
        };
        if matches!(&value,AuthorValue::Color(v) if v.iter().any(|v|!v.is_finite()))
            || matches!(&value,AuthorValue::Vector(v) if v.iter().any(|v|!v.is_finite()))
        {
            return Err(serde::de::Error::custom(
                "library components must be finite after width conversion",
            ));
        }
        Ok(Self(value))
    }
}
// Only codec roots run the bounded syntax pass. Nested Owned values already
// belong to that one admitted tree and must not rebuild/recount each subtree.
struct BoundedOwned(Owned);
impl<'de> Deserialize<'de> for BoundedOwned {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        super::bounded_author_serde::decode::<_, Owned>(d).map(Self)
    }
}
pub fn serialize<S: Serializer>(v: &AuthorValue, s: S) -> Result<S::Ok, S::Error> {
    Borrowed(v).serialize(s)
}
pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<AuthorValue, D::Error> {
    BoundedOwned::deserialize(d).map(|v| v.0.0)
}
pub mod optional {
    use super::*;
    pub fn serialize<S: Serializer>(v: &Option<AuthorValue>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => Borrowed(v).serialize(s),
            None => s.serialize_none(),
        }
    }
    /// A present null is invalid; omission is handled by serde(default).
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<AuthorValue>, D::Error> {
        super::deserialize(d).map(Some)
    }
}
pub mod map {
    use super::*;
    pub fn serialize<K: Serialize, S: Serializer>(
        v: &BTreeMap<K, AuthorValue>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_map(Some(v.len()))?;
        for (k, v) in v {
            out.serialize_entry(k, &Borrowed(v))?;
        }
        out.end()
    }
    pub fn deserialize<'de, K: Deserialize<'de> + Ord, D: Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<K, AuthorValue>, D::Error> {
        struct Values<K>(std::marker::PhantomData<K>);
        impl<'de, K: Deserialize<'de> + Ord> serde::de::Visitor<'de> for Values<K> {
            type Value = BTreeMap<K, AuthorValue>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a bounded library author override object")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<Self::Value, A::Error> {
                let mut values = BTreeMap::new();
                while let Some(key) = a.next_key::<K>()? {
                    if values.len() >= 256 {
                        return Err(serde::de::Error::custom(
                            "library override count budget exceeded",
                        ));
                    }
                    if values.contains_key(&key) {
                        return Err(serde::de::Error::custom("duplicate library override ID"));
                    }
                    let value = a.next_value::<BoundedOwned>()?;
                    values.insert(key, value.0.0);
                }
                Ok(values)
            }
        }
        d.deserialize_map(Values(std::marker::PhantomData))
    }
}
