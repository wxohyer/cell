use super::*;
use serde::ser::{
    SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant,
};

pub(super) fn write<T: Serialize + ?Sized>(
    sink: &mut impl Write,
    value: &T,
    limits: Limits,
) -> Result<()> {
    value.serialize(&mut Encoder {
        sink,
        limits,
        items: 0,
        depth: 0,
    })
}

struct Encoder<'a, W> {
    sink: &'a mut W,
    limits: Limits,
    items: u64,
    depth: u16,
}

impl<'sink, W: Write> Encoder<'sink, W> {
    fn number_tail(&mut self, tag: u8, mut value: u64) -> Result<()> {
        let mut bytes = [0; 11];
        bytes[0] = tag;
        let mut end = 1;
        while value >= 128 {
            bytes[end] = (value as u8) | 0x80;
            end += 1;
            value >>= 7;
        }
        bytes[end] = value as u8;
        Ok(self.sink.write_all(&bytes[..=end])?)
    }

    fn item(&mut self) -> Result<()> {
        if self.items >= self.limits.items {
            return Err(Error::Limit("items"));
        }
        self.items += 1;
        Ok(())
    }

    fn atom(&mut self, tag: u8) -> Result<()> {
        self.item()?;
        Ok(self.sink.write_all(&[tag])?)
    }

    fn integer(&mut self, value: u64, negative: bool) -> Result<()> {
        if value < 64 {
            self.atom(value as u8 + if negative { 0x40 } else { 0 })
        } else {
            self.item()?;
            self.number_tail(if negative { NEGATIVE } else { UNSIGNED }, value)
        }
    }

    fn text(&mut self, value: &str) -> Result<()> {
        let bytes = value.as_bytes();
        if bytes.len() > self.limits.string_bytes {
            return Err(Error::Limit("string bytes"));
        }
        if let Some(digest) = bytes.strip_prefix(b"blob:").and_then(hex_bytes::<32>) {
            self.atom(DIGEST)?;
            return Ok(self.sink.write_all(&digest)?);
        }
        if let Some((prefix, uuid)) = compact_uuid(bytes) {
            self.item()?;
            self.number_tail(UUID, prefix.len() as u64)?;
            self.sink.write_all(prefix)?;
            return Ok(self.sink.write_all(&uuid)?);
        }
        self.item()?;
        self.number_tail(STRING, bytes.len() as u64)?;
        Ok(self.sink.write_all(bytes)?)
    }

    fn field(&mut self, name: &'static str) -> Result<()> {
        if let Ok(code) = fields::NAMES.binary_search(&name) {
            if name.len() > self.limits.string_bytes {
                return Err(Error::Limit("string bytes"));
            }
            self.item()?;
            self.number_tail(FIELD, code as u64)
        } else {
            self.text(name)
        }
    }

    fn start(&mut self, tag: u8, len: usize) -> Result<()> {
        self.item()?;
        let multiplier = if tag == SEQUENCE { 1 } else { 2 };
        if len as u64 > (self.limits.items - self.items) / multiplier {
            return Err(Error::Limit("collection items"));
        }
        if self.depth == self.limits.depth {
            return Err(Error::Limit("nesting depth"));
        }
        self.depth += 1;
        self.number_tail(tag, len as u64)
    }

    fn collection(&mut self, tag: u8, len: usize) -> Result<Compound<'_, 'sink, W>> {
        self.start(tag, len)?;
        Ok(Compound {
            encoder: self,
            remaining: len,
            levels: 1,
            expecting_value: false,
        })
    }

    fn variant(
        &mut self,
        name: &'static str,
        tag: u8,
        len: usize,
    ) -> Result<Compound<'_, 'sink, W>> {
        self.start(RECORD, 1)?;
        self.text(name)?;
        let mut compound = self.collection(tag, len)?;
        compound.levels = 2;
        Ok(compound)
    }
}

fn hex_bytes<const N: usize>(source: &[u8]) -> Option<[u8; N]> {
    fn digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        }
    }
    if source.len() != N * 2 {
        return None;
    }
    let mut bytes = [0; N];
    for (out, pair) in bytes.iter_mut().zip(source.chunks_exact(2)) {
        *out = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(bytes)
}

fn compact_uuid(text: &[u8]) -> Option<(&[u8], [u8; 16])> {
    let split = text.len().checked_sub(36)?;
    let (prefix, hex) = text.split_at(split);
    let prefix = if prefix.is_empty() {
        prefix
    } else {
        let prefix = prefix.strip_suffix(b":")?;
        if prefix.is_empty() || !valid_id_prefix(prefix) {
            return None;
        }
        prefix
    };
    for offset in [8, 13, 18, 23] {
        if hex[offset] != b'-' {
            return None;
        }
    }
    let mut packed = [0; 32];
    packed[..8].copy_from_slice(&hex[..8]);
    packed[8..12].copy_from_slice(&hex[9..13]);
    packed[12..16].copy_from_slice(&hex[14..18]);
    packed[16..20].copy_from_slice(&hex[19..23]);
    packed[20..].copy_from_slice(&hex[24..]);
    Some((prefix, hex_bytes(&packed)?))
}

struct Compound<'a, 'b, W> {
    encoder: &'a mut Encoder<'b, W>,
    remaining: usize,
    levels: u16,
    expecting_value: bool,
}

impl<W: Write> Compound<'_, '_, W> {
    fn item<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(Error::Invalid("collection length"))?;
        value.serialize(&mut *self.encoder)
    }

    fn finish(self) -> Result<()> {
        if self.remaining != 0 || self.expecting_value {
            return Err(Error::Invalid("collection length"));
        }
        self.encoder.depth -= self.levels;
        Ok(())
    }
}

macro_rules! sequence {
    ($trait:ident, $method:ident) => {
        impl<W: Write> $trait for Compound<'_, '_, W> {
            type Ok = ();
            type Error = Error;
            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
                self.item(value)
            }
            fn end(self) -> Result<()> {
                self.finish()
            }
        }
    };
}
sequence!(SerializeSeq, serialize_element);
sequence!(SerializeTuple, serialize_element);
sequence!(SerializeTupleStruct, serialize_field);
sequence!(SerializeTupleVariant, serialize_field);

macro_rules! record {
    ($trait:ident) => {
        impl<W: Write> $trait for Compound<'_, '_, W> {
            type Ok = ();
            type Error = Error;
            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                key: &'static str,
                value: &T,
            ) -> Result<()> {
                self.encoder.field(key)?;
                self.item(value)
            }
            fn end(self) -> Result<()> {
                self.finish()
            }
        }
    };
}
record!(SerializeStruct);
record!(SerializeStructVariant);

impl<W: Write> SerializeMap for Compound<'_, '_, W> {
    type Ok = ();
    type Error = Error;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<()> {
        if self.expecting_value || self.remaining == 0 {
            return Err(Error::Invalid("map entry"));
        }
        self.expecting_value = true;
        key.serialize(&mut *self.encoder)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        if !self.expecting_value {
            return Err(Error::Invalid("map entry"));
        }
        self.expecting_value = false;
        self.item(value)
    }
    fn end(self) -> Result<()> {
        self.finish()
    }
}

macro_rules! integers {
    ($method:ident,$type:ty,$through:ident) => {
        fn $method(self, value: $type) -> Result<()> {
            self.$through(value.into())
        }
    };
}

impl<'a, 'b, W: Write> serde::Serializer for &'a mut Encoder<'b, W> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Compound<'a, 'b, W>;
    type SerializeTuple = Compound<'a, 'b, W>;
    type SerializeTupleStruct = Compound<'a, 'b, W>;
    type SerializeTupleVariant = Compound<'a, 'b, W>;
    type SerializeMap = Compound<'a, 'b, W>;
    type SerializeStruct = Compound<'a, 'b, W>;
    type SerializeStructVariant = Compound<'a, 'b, W>;

    integers!(serialize_u8, u8, serialize_u64);
    integers!(serialize_u16, u16, serialize_u64);
    integers!(serialize_u32, u32, serialize_u64);
    integers!(serialize_i8, i8, serialize_i64);
    integers!(serialize_i16, i16, serialize_i64);
    integers!(serialize_i32, i32, serialize_i64);
    fn serialize_u64(self, value: u64) -> Result<()> {
        self.integer(value, false)
    }
    fn serialize_i64(self, value: i64) -> Result<()> {
        if value < 0 {
            self.integer(!value as u64, true)
        } else {
            self.serialize_u64(value as u64)
        }
    }
    fn serialize_i128(self, value: i128) -> Result<()> {
        if let Ok(value) = u64::try_from(value) {
            self.serialize_u64(value)
        } else {
            self.serialize_i64(
                value
                    .try_into()
                    .map_err(|_| Error::Limit("signed integer"))?,
            )
        }
    }
    fn serialize_u128(self, value: u128) -> Result<()> {
        self.serialize_u64(
            value
                .try_into()
                .map_err(|_| Error::Limit("unsigned integer"))?,
        )
    }
    fn serialize_bool(self, value: bool) -> Result<()> {
        self.atom(if value { TRUE } else { FALSE })
    }
    fn serialize_f32(self, value: f32) -> Result<()> {
        self.serialize_f64(f64::from(value))
    }
    fn serialize_f64(self, value: f64) -> Result<()> {
        if !value.is_finite() {
            return Err(Error::Invalid("nonfinite float"));
        }
        let short = value as f32;
        if f64::from(short).to_bits() == value.to_bits() {
            self.atom(FLOAT32)?;
            self.sink.write_all(&short.to_le_bytes())?;
        } else {
            self.atom(FLOAT64)?;
            self.sink.write_all(&value.to_le_bytes())?;
        }
        Ok(())
    }
    fn serialize_char(self, value: char) -> Result<()> {
        self.text(value.encode_utf8(&mut [0; 4]))
    }
    fn serialize_str(self, value: &str) -> Result<()> {
        self.text(value)
    }
    fn serialize_bytes(self, value: &[u8]) -> Result<()> {
        self.item()?;
        if value.len() as u64 > self.limits.items - self.items {
            return Err(Error::Limit("byte string items"));
        }
        self.items += value.len() as u64;
        self.number_tail(BYTES, value.len() as u64)?;
        Ok(self.sink.write_all(value)?)
    }
    fn serialize_unit(self) -> Result<()> {
        self.atom(NULL)
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<()> {
        self.serialize_unit()
    }
    fn serialize_none(self) -> Result<()> {
        self.serialize_unit()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<()> {
        value.serialize(self)
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, name: &'static str) -> Result<()> {
        self.text(name)
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<()> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        value: &T,
    ) -> Result<()> {
        self.start(RECORD, 1)?;
        self.text(name)?;
        value.serialize(&mut *self)?;
        self.depth -= 1;
        Ok(())
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq> {
        self.collection(
            SEQUENCE,
            len.ok_or(Error::Invalid("unknown sequence length"))?,
        )
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple> {
        self.collection(SEQUENCE, len)
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct> {
        self.collection(SEQUENCE, len)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant> {
        self.variant(name, SEQUENCE, len)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap> {
        self.collection(MAP, len.ok_or(Error::Invalid("unknown map length"))?)
    }
    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Self::SerializeStruct> {
        self.collection(RECORD, len)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant> {
        self.variant(name, RECORD, len)
    }
}
