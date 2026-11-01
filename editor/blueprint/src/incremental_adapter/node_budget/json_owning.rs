//! Allocation-free projection of serde's owning JSON Value representation.
//! Unlike the author DTO visitor, structs own BTreeMap slots and every sequence
//! element occupies a Value slot. Static field/variant names own Strings too.
use super::*;

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct JsonOwning {
    pub(super) bytes: u64,
    pub(super) strings: u64,
    pub(super) string_bytes: u64,
    pub(super) values: u64,
    pub(super) entries: u64,
    pub(super) objects: u64,
    pub(super) list_elements: u64,
}
impl JsonOwning {
    pub(super) fn add(&mut self, value: u64) -> Result<(), SizingError> {
        self.bytes = self.bytes.checked_add(value).ok_or(SizingError)?;
        Ok(())
    }
    pub(super) fn string(&mut self, len: usize) -> Result<(), SizingError> {
        self.strings = self.strings.checked_add(1).ok_or(SizingError)?;
        self.string_bytes = self
            .string_bytes
            .checked_add(len as u64)
            .ok_or(SizingError)?;
        self.add(
            (len as u64)
                .checked_mul(2)
                .and_then(|v| v.checked_add(32))
                .ok_or(SizingError)?,
        )
    }
    pub(super) fn map(&mut self, count: u64) -> Result<(), SizingError> {
        self.entries = self.entries.checked_add(count).ok_or(SizingError)?;
        self.objects = self.objects.checked_add(1).ok_or(SizingError)?;
        let nodes = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
        self.add(
            nodes
                .checked_mul(
                    (11 * (size_of::<String>() + size_of::<serde_json::Value>())
                        + 12 * size_of::<usize>()
                        + 256) as u64,
                )
                .ok_or(SizingError)?,
        )
    }
    pub(super) fn value(&mut self) -> Result<(), SizingError> {
        self.values = self.values.checked_add(1).ok_or(SizingError)?;
        Ok(())
    }
    fn list_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizingError> {
        self.list_elements = self.list_elements.checked_add(1).ok_or(SizingError)?;
        self.add(4 * size_of::<serde_json::Value>() as u64 + 128)?;
        self.value()?;
        value.serialize(&mut *self)
    }
    fn tag(&mut self, name: &str) -> Result<(), SizingError> {
        self.string(name.len())?;
        self.map(1)?;
        self.value()
    }
}
pub(super) fn measure<T: ?Sized + Serialize>(value: &T) -> Result<JsonOwning, ProjectCommandError> {
    let mut shape = JsonOwning {
        bytes: size_of::<serde_json::Value>() as u64 + 32,
        values: 1,
        ..Default::default()
    };
    value
        .serialize(&mut shape)
        .map_err(|e| invalid(e.to_string()))?;
    Ok(shape)
}
pub(super) struct JsonParts<'a> {
    shape: &'a mut JsonOwning,
    object: bool,
    count: u64,
}
impl JsonParts<'_> {
    fn element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizingError> {
        self.shape.list_element(value)
    }
    fn field<T: ?Sized + Serialize>(&mut self, name: &str, value: &T) -> Result<(), SizingError> {
        self.count = self.count.checked_add(1).ok_or(SizingError)?;
        self.shape.string(name.len())?;
        self.shape.value()?;
        value.serialize(&mut *self.shape)
    }
    fn finish(self) -> Result<(), SizingError> {
        if self.object {
            self.shape.map(self.count)?;
        }
        Ok(())
    }
}
macro_rules! number {
    ($($name:ident($ty:ty)),*) => { $(fn $name(self, _: $ty) -> Result<(), SizingError> { Ok(()) })* };
}
impl<'a> ser::Serializer for &'a mut JsonOwning {
    type Ok = ();
    type Error = SizingError;
    type SerializeSeq = JsonParts<'a>;
    type SerializeTuple = JsonParts<'a>;
    type SerializeTupleStruct = JsonParts<'a>;
    type SerializeTupleVariant = JsonParts<'a>;
    type SerializeMap = JsonParts<'a>;
    type SerializeStruct = JsonParts<'a>;
    type SerializeStructVariant = JsonParts<'a>;
    number!(
        serialize_bool(bool),
        serialize_i8(i8),
        serialize_i16(i16),
        serialize_i32(i32),
        serialize_i64(i64),
        serialize_i128(i128),
        serialize_u8(u8),
        serialize_u16(u16),
        serialize_u32(u32),
        serialize_u64(u64),
        serialize_u128(u128),
        serialize_f32(f32),
        serialize_f64(f64)
    );
    fn serialize_char(self, value: char) -> Result<(), SizingError> {
        self.string(value.len_utf8())
    }
    fn serialize_str(self, value: &str) -> Result<(), SizingError> {
        self.string(value.len())
    }
    fn serialize_bytes(self, value: &[u8]) -> Result<(), SizingError> {
        self.values = self
            .values
            .checked_add(value.len() as u64)
            .ok_or(SizingError)?;
        self.list_elements = self
            .list_elements
            .checked_add(value.len() as u64)
            .ok_or(SizingError)?;
        self.add(
            (value.len() as u64)
                .checked_mul(4 * size_of::<serde_json::Value>() as u64 + 128)
                .ok_or(SizingError)?,
        )
    }
    fn serialize_none(self) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<(), SizingError> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<(), SizingError> {
        self.string(variant.len())
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), SizingError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), SizingError> {
        self.tag(variant)?;
        value.serialize(self)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<JsonParts<'a>, SizingError> {
        Ok(JsonParts {
            shape: self,
            object: false,
            count: 0,
        })
    }
    fn serialize_tuple(self, _: usize) -> Result<JsonParts<'a>, SizingError> {
        self.serialize_seq(None)
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<JsonParts<'a>, SizingError> {
        self.serialize_seq(None)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<JsonParts<'a>, SizingError> {
        self.tag(variant)?;
        self.serialize_seq(None)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<JsonParts<'a>, SizingError> {
        Ok(JsonParts {
            shape: self,
            object: true,
            count: 0,
        })
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<JsonParts<'a>, SizingError> {
        self.serialize_map(None)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<JsonParts<'a>, SizingError> {
        self.tag(variant)?;
        self.serialize_map(None)
    }
    fn collect_str<T: ?Sized + fmt::Display>(self, value: &T) -> Result<(), SizingError> {
        struct Count(usize);
        impl fmt::Write for Count {
            fn write_str(&mut self, value: &str) -> fmt::Result {
                self.0 = self.0.checked_add(value.len()).ok_or(fmt::Error)?;
                Ok(())
            }
        }
        let mut count = Count(0);
        fmt::write(&mut count, format_args!("{value}")).map_err(|_| SizingError)?;
        self.string(count.0)
    }
}
impl SerializeSeq for JsonParts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTuple for JsonParts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTupleStruct for JsonParts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTupleVariant for JsonParts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeStruct for JsonParts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        k: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        self.field(k, v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeStructVariant for JsonParts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        k: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        self.field(k, v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeMap for JsonParts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), SizingError> {
        key.serialize(&mut *self.shape)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizingError> {
        self.count = self.count.checked_add(1).ok_or(SizingError)?;
        self.shape.value()?;
        value.serialize(&mut *self.shape)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Serialize)]
    enum Variants {
        Unit,
        New(String),
        Tuple(u8, String),
        Record { value: String },
    }
    #[derive(Serialize)]
    struct Envelope {
        empty: BTreeMap<String, String>,
        values: Vec<Variants>,
        map: BTreeMap<String, String>,
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn owning_slots_cover_struct_variants_sequences_and_dense_short_key_maps() {
        let value = Envelope {
            empty: BTreeMap::new(),
            values: vec![
                Variants::Unit,
                Variants::New("\n\"".into()),
                Variants::Tuple(2, "好".into()),
                Variants::Record { value: "x".into() },
            ],
            map: (0..100).map(|i| (format!("a{i}"), "v".into())).collect(),
        };
        let shape = measure(&value).unwrap();
        let (json, peak, _) =
            super::super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
                serde_json::to_value(&value).unwrap()
            });
        assert!(peak as u64 <= shape.bytes, "peak={peak} shape={shape:?}");
        assert!(shape.entries >= 100 && shape.objects >= 5);
        assert_eq!(json["values"][0], "Unit");
    }
}
