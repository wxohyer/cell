use super::*;
use serde::de::{self, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde::forward_to_deserialize_any;

#[derive(Clone, Copy)]
enum Token<'a> {
    Positive(u64),
    Negative(i64),
    Bool(bool),
    Null,
    Float(f64),
    String(&'a str),
    Field(&'static str),
    Uuid(&'a str, &'a [u8; 16]),
    Digest(&'a [u8; 32]),
    Bytes(&'a [u8]),
    Sequence(usize),
    Map(usize),
    Record(usize),
}

struct Decoder<'de>(&'de [u8]);

impl<'de> Decoder<'de> {
    fn take(&mut self, len: usize) -> Result<&'de [u8]> {
        let (data, rest) = self
            .0
            .split_at_checked(len)
            .ok_or(Error::Invalid("truncated value"))?;
        self.0 = rest;
        Ok(data)
    }

    fn fixed<const N: usize>(&mut self) -> Result<&'de [u8; N]> {
        self.take(N)?
            .try_into()
            .map_err(|_| Error::Invalid("fixed field length"))
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.fixed::<1>()?[0])
    }

    fn integer(&mut self) -> Result<u64> {
        let mut result = 0u64;
        for shift in (0..=63).step_by(7) {
            let byte = self.byte()?;
            if shift == 63 && byte > 1 {
                return Err(Error::Invalid("integer overflow"));
            }
            result |= u64::from(byte & 0x7f) << shift;
            if byte < 128 {
                if shift > 0 && byte == 0 {
                    return Err(Error::Invalid("overlong integer"));
                }
                return Ok(result);
            }
        }
        Err(Error::Invalid("integer overflow"))
    }

    fn length(&mut self) -> Result<usize> {
        self.integer()?
            .try_into()
            .map_err(|_| Error::Limit("length"))
    }

    fn text(&mut self, length: usize) -> Result<&'de str> {
        std::str::from_utf8(self.take(length)?).map_err(|_| Error::Invalid("invalid UTF-8"))
    }

    fn token(&mut self) -> Result<Token<'de>> {
        use Token::*;
        let token = match self.byte()? {
            value @ 0..=0x3f => Positive(u64::from(value)),
            value @ 0x40..=0x7f => Negative(!i64::from(value - 0x40)),
            tag @ (UNSIGNED | NEGATIVE) => {
                let number = self.integer()?;
                if number < 64 {
                    return Err(Error::Invalid("overlong integer"));
                }
                if tag == UNSIGNED {
                    Positive(number)
                } else {
                    Negative(!i64::try_from(number).map_err(|_| Error::Invalid("signed overflow"))?)
                }
            }
            FALSE => Bool(false),
            TRUE => Bool(true),
            NULL => Null,
            FLOAT32 => {
                let value = f32::from_le_bytes(*self.fixed()?);
                if !value.is_finite() {
                    return Err(Error::Invalid("nonfinite float"));
                }
                Float(f64::from(value))
            }
            FLOAT64 => {
                let value = f64::from_le_bytes(*self.fixed()?);
                if !value.is_finite() || f64::from(value as f32).to_bits() == value.to_bits() {
                    return Err(Error::Invalid("nonfinite or overlong float"));
                }
                Float(value)
            }
            STRING => {
                let len = self.length()?;
                String(self.text(len)?)
            }
            BYTES => {
                let len = self.length()?;
                Bytes(self.take(len)?)
            }
            SEQUENCE => Sequence(self.length()?),
            MAP => Map(self.length()?),
            RECORD => Record(self.length()?),
            FIELD => Field(
                *fields::NAMES
                    .get(self.length()?)
                    .ok_or(Error::Invalid("unknown field code"))?,
            ),
            UUID => {
                let len = self.length()?;
                if len > MAX_ID_PREFIX {
                    return Err(Error::Invalid("UUID prefix length"));
                }
                let prefix = self.text(len)?;
                if !valid_id_prefix(prefix.as_bytes()) {
                    return Err(Error::Invalid("UUID prefix"));
                }
                Uuid(prefix, self.fixed()?)
            }
            DIGEST => Digest(self.fixed()?),
            _ => return Err(Error::Invalid("unknown value tag")),
        };
        Ok(token)
    }
}

pub(super) fn scan(bytes: &[u8], limits: Limits) -> Result<Scan> {
    fn value(source: &mut Decoder<'_>, limits: Limits, depth: u16, scan: &mut Scan) -> Result<()> {
        if scan.items >= limits.items {
            return Err(Error::Limit("items"));
        }
        scan.items += 1;
        let (count, text, compressed) = match source.token()? {
            Token::Sequence(count) => (Some(count), 0, false),
            Token::Map(count) | Token::Record(count) => (
                Some(count.checked_mul(2).ok_or(Error::Limit("map items"))?),
                0,
                false,
            ),
            Token::Bytes(bytes) => {
                if bytes.len() as u64 > limits.items - scan.items {
                    return Err(Error::Limit("byte string items"));
                }
                scan.items += bytes.len() as u64;
                (None, 0, false)
            }
            Token::String(text) => (None, text.len(), false),
            Token::Field(name) => (None, name.len(), true),
            Token::Uuid(prefix, _) => (None, uuid_text_len(prefix), true),
            Token::Digest(_) => (None, 69, true),
            _ => (None, 0, false),
        };
        if text > limits.string_bytes {
            return Err(Error::Limit("string bytes"));
        }
        if compressed {
            scan.decoded_text_extra += text as u64;
        }
        if let Some(count) = count {
            if depth == limits.depth {
                return Err(Error::Limit("nesting depth"));
            }
            if count as u64 > limits.items - scan.items {
                return Err(Error::Limit("collection items"));
            }
            if count > source.0.len() {
                return Err(Error::Invalid("truncated collection"));
            }
            for _ in 0..count {
                value(source, limits, depth + 1, scan)?;
            }
        }
        Ok(())
    }

    let mut source = Decoder(bytes);
    let mut scan = Scan::default();
    value(&mut source, limits, 0, &mut scan)?;
    if !source.0.is_empty() {
        return Err(Error::Invalid("trailing bytes"));
    }
    Ok(scan)
}

pub(super) fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let mut source = Decoder(bytes);
    let result = T::deserialize(&mut source)?;
    if !source.0.is_empty() {
        return Err(Error::Invalid("trailing bytes"));
    }
    Ok(result)
}

fn uuid_text_len(prefix: &str) -> usize {
    36 + prefix.len() + usize::from(!prefix.is_empty())
}

fn uuid_text<'a>(prefix: &str, id: &[u8; 16], output: &'a mut [u8; 69]) -> Result<&'a str> {
    let mut offset = 0;
    if !prefix.is_empty() {
        output[..prefix.len()].copy_from_slice(prefix.as_bytes());
        output[prefix.len()] = b':';
        offset = prefix.len() + 1;
    }
    for (index, value) in id.iter().enumerate() {
        if [4, 6, 8, 10].contains(&index) {
            output[offset] = b'-';
            offset += 1;
        }
        output[offset] = hex_digit(value >> 4);
        output[offset + 1] = hex_digit(value & 0xf);
        offset += 2;
    }
    std::str::from_utf8(&output[..offset]).map_err(|_| Error::Invalid("UUID text"))
}

fn digest_text<'a>(digest: &[u8; 32], output: &'a mut [u8; 69]) -> Result<&'a str> {
    output[..5].copy_from_slice(b"blob:");
    for (pair, value) in output[5..].chunks_exact_mut(2).zip(digest) {
        pair[0] = hex_digit(value >> 4);
        pair[1] = hex_digit(value & 0xf);
    }
    std::str::from_utf8(output).map_err(|_| Error::Invalid("digest text"))
}

impl<'de> de::Deserializer<'de> for &mut Decoder<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        match self.token()? {
            Token::Positive(value) => visitor.visit_u64(value),
            Token::Negative(value) => visitor.visit_i64(value),
            Token::Bool(value) => visitor.visit_bool(value),
            Token::Null => visitor.visit_unit(),
            Token::Float(value) => visitor.visit_f64(value),
            Token::String(value) => visitor.visit_borrowed_str(value),
            Token::Field(value) => visitor.visit_borrowed_str(value),
            Token::Uuid(prefix, uuid) => visitor.visit_str(uuid_text(prefix, uuid, &mut [0; 69])?),
            Token::Digest(digest) => visitor.visit_str(digest_text(digest, &mut [0; 69])?),
            Token::Bytes(bytes) => visitor.visit_borrowed_bytes(bytes),
            Token::Sequence(count) => {
                let mut access = Collection::new(self, count);
                let value = visitor.visit_seq(&mut access)?;
                access.finish()?;
                Ok(value)
            }
            Token::Map(count) | Token::Record(count) => {
                let mut access = Collection::new(self, count);
                let value = visitor.visit_map(&mut access)?;
                access.finish()?;
                Ok(value)
            }
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        if self.0.first() == Some(&NULL) {
            self.byte()?;
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value> {
        visitor.visit_newtype_struct(self)
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        if self.0.first() == Some(&RECORD) {
            self.byte()?;
            if self.length()? != 1 {
                return Err(Error::Invalid("enum field count"));
            }
            visitor.visit_enum(Variant(self))
        } else {
            let name: &str = de::Deserialize::deserialize(self)?;
            visitor.visit_enum(de::value::BorrowedStrDeserializer::<Error>::new(name))
        }
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

struct Collection<'a, 'de> {
    source: &'a mut Decoder<'de>,
    remaining: usize,
    awaiting_value: bool,
}
impl<'a, 'de> Collection<'a, 'de> {
    fn new(source: &'a mut Decoder<'de>, count: usize) -> Self {
        Self {
            source,
            remaining: count,
            awaiting_value: false,
        }
    }
    fn finish(&self) -> Result<()> {
        if self.remaining != 0 || self.awaiting_value {
            return Err(Error::Invalid("unconsumed collection"));
        }
        Ok(())
    }
}
impl<'de> SeqAccess<'de> for Collection<'_, 'de> {
    type Error = Error;
    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        seed.deserialize(&mut *self.source).map(Some)
    }
}
impl<'de> MapAccess<'de> for Collection<'_, 'de> {
    type Error = Error;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>> {
        if self.awaiting_value {
            return Err(Error::Invalid("map key before value"));
        }
        if self.remaining == 0 {
            return Ok(None);
        }
        self.awaiting_value = true;
        seed.deserialize(&mut *self.source).map(Some)
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        if !self.awaiting_value {
            return Err(Error::Invalid("map value before key"));
        }
        self.awaiting_value = false;
        self.remaining -= 1;
        seed.deserialize(&mut *self.source)
    }
}

struct Variant<'a, 'de>(&'a mut Decoder<'de>);
impl<'a, 'de> EnumAccess<'de> for Variant<'a, 'de> {
    type Error = Error;
    type Variant = Self;
    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self)> {
        Ok((seed.deserialize(&mut *self.0)?, self))
    }
}
impl<'de> VariantAccess<'de> for Variant<'_, 'de> {
    type Error = Error;
    fn unit_variant(self) -> Result<()> {
        de::Deserialize::deserialize(self.0)
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value> {
        seed.deserialize(self.0)
    }
    fn tuple_variant<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value> {
        de::Deserializer::deserialize_seq(self.0, visitor)
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        de::Deserializer::deserialize_map(self.0, visitor)
    }
}
