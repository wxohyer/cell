use super::*;
use serde::de::{DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::ser::{
    SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant,
};
use std::io::Write;
impl serde::ser::Error for TransportError {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self::Codec
    }
}

// Native-value audit BEFORE JSON formatting: no escape scan over an oversized
// source string, no lossy nonfinite number, no unbounded recursive serializer.
struct Audit {
    cap: u64,
    max_items: u64,
    max_depth: u16,
    strings: u64,
    items: u64,
    depth: u16,
    work_limit: u64,
    work_used: u64,
}
impl Audit {
    fn work(&mut self, n: u64) -> Result<()> {
        self.work_used = add(self.work_used, n)?;
        bounded(self.work_used <= self.work_limit, "native work")
    }
    fn item(&mut self) -> Result<()> {
        self.work(1)?;
        bounded(self.items < self.max_items, "native items")?;
        self.items += 1;
        Ok(())
    }
    fn text(&mut self, s: &str) -> Result<()> {
        self.work(s.len() as u64)?;
        self.strings = add(self.strings, s.len() as u64)?;
        bounded(self.strings <= self.cap, "native strings")
    }
    fn begin(&mut self, n: u16) -> Result<Compound<'_>> {
        self.item()?;
        self.depth = self.depth.checked_add(n).ok_or(TransportError::Overflow)?;
        bounded(self.depth <= self.max_depth, "native depth")?;
        Ok(Compound { a: self, close: n })
    }
}
struct Compound<'a> {
    a: &'a mut Audit,
    close: u16,
}
impl Compound<'_> {
    fn finish(self) -> Result<()> {
        self.a.depth = self
            .a
            .depth
            .checked_sub(self.close)
            .ok_or(TransportError::Overflow)?;
        Ok(())
    }
}
macro_rules! seq {
    ($trait:ident,$field:ident) => {
        impl serde::ser::$trait for Compound<'_> {
            type Ok = ();
            type Error = TransportError;
            fn $field<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<()> {
                v.serialize(&mut *self.a)
            }
            fn end(self) -> Result<()> {
                self.finish()
            }
        }
    };
}
seq!(SerializeSeq, serialize_element);
seq!(SerializeTuple, serialize_element);
seq!(SerializeTupleStruct, serialize_field);
seq!(SerializeTupleVariant, serialize_field);
impl SerializeMap for Compound<'_> {
    type Ok = ();
    type Error = TransportError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<()> {
        v.serialize(&mut *self.a)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> Result<()> {
        v.serialize(&mut *self.a)
    }
    fn end(self) -> Result<()> {
        self.finish()
    }
}
macro_rules! fields {
    ($trait:ident) => {
        impl serde::ser::$trait for Compound<'_> {
            type Ok = ();
            type Error = TransportError;
            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                k: &'static str,
                v: &T,
            ) -> Result<()> {
                self.a.item()?;
                self.a.text(k)?;
                v.serialize(&mut *self.a)
            }
            fn end(self) -> Result<()> {
                self.finish()
            }
        }
    };
}
fields!(SerializeStruct);
fields!(SerializeStructVariant);
macro_rules! scalar {
    ($name:ident,$t:ty) => {
        fn $name(self, _: $t) -> Result<()> {
            self.item()
        }
    };
}
impl<'a> serde::Serializer for &'a mut Audit {
    type Ok = ();
    type Error = TransportError;
    type SerializeSeq = Compound<'a>;
    type SerializeTuple = Compound<'a>;
    type SerializeTupleStruct = Compound<'a>;
    type SerializeTupleVariant = Compound<'a>;
    type SerializeMap = Compound<'a>;
    type SerializeStruct = Compound<'a>;
    type SerializeStructVariant = Compound<'a>;
    scalar!(serialize_bool, bool);
    scalar!(serialize_i8, i8);
    scalar!(serialize_i16, i16);
    scalar!(serialize_i32, i32);
    scalar!(serialize_i64, i64);
    scalar!(serialize_u8, u8);
    scalar!(serialize_u16, u16);
    scalar!(serialize_u32, u32);
    scalar!(serialize_u64, u64);
    scalar!(serialize_i128, i128);
    scalar!(serialize_u128, u128);
    scalar!(serialize_char, char);
    fn serialize_f32(self, v: f32) -> Result<()> {
        ensure(v.is_finite(), "nonfinite")?;
        self.item()
    }
    fn serialize_f64(self, v: f64) -> Result<()> {
        ensure(v.is_finite(), "nonfinite")?;
        self.item()
    }
    fn serialize_str(self, v: &str) -> Result<()> {
        self.item()?;
        self.text(v)
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<()> {
        let c = self.begin(1)?;
        bounded(
            add(c.a.items, v.len() as u64)? <= c.a.max_items,
            "native bytes items",
        )?;
        c.a.items = add(c.a.items, v.len() as u64)?;
        c.finish()
    }
    fn serialize_none(self) -> Result<()> {
        self.item()
    }
    fn serialize_unit(self) -> Result<()> {
        self.item()
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<()> {
        self.item()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Result<()> {
        v.serialize(self)
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, v: &'static str) -> Result<()> {
        self.item()?;
        self.text(v)
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, v: &T) -> Result<()> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        k: &'static str,
        v: &T,
    ) -> Result<()> {
        let c = self.begin(1)?;
        c.a.text(k)?;
        v.serialize(&mut *c.a)?;
        c.finish()
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq> {
        self.begin(1)
    }
    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple> {
        self.begin(1)
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct> {
        self.begin(1)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        k: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant> {
        let c = self.begin(2)?;
        c.a.text(k)?;
        Ok(c)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap> {
        self.begin(1)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeStruct> {
        self.begin(1)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        k: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant> {
        let c = self.begin(2)?;
        c.a.text(k)?;
        Ok(c)
    }
}
struct Count {
    len: u64,
    cap: u64,
}
impl Write for Count {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = self
            .len
            .checked_add(b.len() as u64)
            .filter(|n| *n <= self.cap)
            .ok_or_else(|| std::io::Error::other("bounded count"))?;
        self.len = n;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Buffer {
    bytes: Vec<u8>,
    cap: u64,
}
impl Write for Buffer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if (self.bytes.len() as u64)
            .checked_add(b.len() as u64)
            .is_none_or(|n| n > self.cap)
        {
            return Err(std::io::Error::other("bounded buffer"));
        }
        self.bytes.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Compare<'a> {
    expected: &'a [u8],
    at: usize,
}
impl Write for Compare<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let end = self
            .at
            .checked_add(b.len())
            .ok_or_else(|| std::io::Error::other("compare overflow"))?;
        if self.expected.get(self.at..end) != Some(b) {
            return Err(std::io::Error::other("noncanonical transport"));
        }
        self.at = end;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn json<T: Serialize + ?Sized, W: Write>(v: &T, w: &mut W) -> Result<()> {
    serde_json::to_writer(w, v).map_err(|_| TransportError::Codec)
}
pub(super) fn audit<T: Serialize + ?Sized>(v: &T, cap: u64, depth: u16, items: u64) -> Result<()> {
    v.serialize(&mut Audit {
        cap,
        max_items: items,
        max_depth: depth,
        strings: 0,
        items: 0,
        depth: 0,
        work_limit: add(cap, items)?,
        work_used: 0,
    })
}
pub(super) fn audit_work<T: Serialize + ?Sized>(
    v: &T,
    cap: u64,
    depth: u16,
    items: u64,
    work: u64,
) -> Result<u64> {
    let mut audit = Audit {
        cap,
        max_items: items,
        max_depth: depth,
        strings: 0,
        items: 0,
        depth: 0,
        work_limit: work,
        work_used: 0,
    };
    v.serialize(&mut audit)?;
    Ok(audit.work_used)
}
fn lexical(bytes: &[u8], cap: u64, limits: TransportLimits, control: bool) -> Result<()> {
    let result = if control {
        let mut l = crate::history_payloads::PayloadCodecLimitsV1::default();
        l.string_bytes = 4096;
        crate::history_payloads::preflight_payload_lexical_work(bytes, l)
    } else {
        crate::history_payloads::preflight_transport_lexical_work(
            bytes,
            crate::history_payloads::TransportJsonLimits {
                bytes: cap,
                depth: limits.depth,
                items: limits.items,
                work: add(cap, limits.items)?,
                string_bytes: usize::try_from(cap).map_err(|_| TransportError::Overflow)?,
            },
        )
    };
    result
        .map(|_| ())
        .map_err(|_| TransportError::Budget("JSON lexical profile"))
}
pub(super) fn encode<T: Serialize + ?Sized>(
    v: &T,
    cap: u64,
    control: bool,
    b: &mut Budget,
    inv: &Inventory,
) -> Result<Vec<u8>> {
    let depth = if control { 32 } else { b.limits.depth };
    let items = if control { 100000 } else { b.limits.items };
    b.work(add(cap, items)?)?;
    audit(v, cap, depth, items)?;
    b.work(cap)?;
    let mut count = Count { len: 0, cap };
    json(v, &mut count)?;
    b.staging(
        add(inv.u, count.len)?,
        inv.l.max(count.len),
        add(inv.j, count.len)?,
    )?;
    b.work(count.len)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(usize::try_from(count.len).map_err(|_| TransportError::Overflow)?)
        .map_err(|_| TransportError::Budget("JSON allocation"))?;
    let mut out = Buffer {
        bytes,
        cap: count.len,
    };
    json(v, &mut out)?;
    ensure(out.bytes.len() as u64 == count.len, "unstable serializer")?;
    b.work(add(count.len, count.len.min(items))?)?;
    lexical(&out.bytes, cap, b.limits, control)?;
    Ok(out.bytes)
}
// Scoped discovery precedes typed Vec allocation. Canonical new data always
// places enum tags first; arbitrary domain delta objects are never Copy modes.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Any,
    Manifest,
    BodyTable,
    DataRoot,
    Data,
    Operations,
    Op,
    Copy,
    Tombstone,
    CopyMap,
    Topology,
    TombstoneList,
    BodyTransitions,
    BodyTransition,
}
struct Check<'a> {
    mode: Mode,
    b: &'a mut Budget,
    body_count: usize,
    used: &'a mut [bool],
    error: &'a mut Option<TransportError>,
}
impl Check<'_> {
    fn fail<E: serde::de::Error>(&mut self, e: TransportError) -> E {
        *self.error = Some(e);
        E::custom("bounded transport preflight")
    }
}
impl<'de> DeserializeSeed<'de> for Check<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(
        mut self,
        d: D,
    ) -> std::result::Result<(), D::Error> {
        if self.mode == Mode::Op {
            self.b.operation().map_err(|e| self.fail::<D::Error>(e))?;
            self.b
                .charge_escrow(1)
                .map_err(|e| self.fail::<D::Error>(e))?;
        }
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Check<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("canonical bounded recovery transport")
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> std::result::Result<(), A::Error> {
        if matches!(
            self.mode,
            Mode::Operations | Mode::BodyTable | Mode::TombstoneList | Mode::BodyTransitions
        ) {
            return Err(A::Error::custom("array required"));
        }
        if self.mode == Mode::Copy {
            self.b.copy().map_err(|e| self.fail::<A::Error>(e))?;
            self.b
                .charge_escrow(1)
                .map_err(|e| self.fail::<A::Error>(e))?;
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut tag = None;
        if self.mode == Mode::Op || self.mode == Mode::Data {
            let key = map
                .next_key::<String>()?
                .ok_or_else(|| A::Error::custom("tag missing"))?;
            let expected = if self.mode == Mode::Op {
                "operation"
            } else {
                "kind"
            };
            if key != expected {
                return Err(A::Error::custom("canonical tag first"));
            }
            seen.insert(key);
            tag = Some(map.next_value::<String>()?);
        }
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(A::Error::custom("duplicate transport key"));
            }
            if self.mode == Mode::Copy && key == "body_index" {
                let index = map.next_value::<u32>()? as usize;
                if index >= self.body_count {
                    return Err(self.fail(TransportError::Invalid("body index")));
                }
                self.used[index] = true;
                continue;
            }
            let mode = match (self.mode, key.as_str()) {
                (Mode::Manifest, "bodies") => Mode::BodyTable,
                (Mode::DataRoot, "data") => Mode::Data,
                (Mode::Data, "operations") => Mode::Operations,
                (Mode::Op, "before" | "after") if tag.as_deref() == Some("set_working_copy") => {
                    Mode::Copy
                }
                (Mode::Op, "before" | "after") if tag.as_deref() == Some("set_tombstone") => {
                    Mode::Tombstone
                }
                (Mode::Op, "before" | "after")
                    if tag.as_deref() == Some("apply_resource_topology") =>
                {
                    Mode::Topology
                }
                (Mode::Op, "bodies") if tag.as_deref() == Some("apply_resource_topology") => {
                    Mode::BodyTransitions
                }
                (Mode::Topology, "tombstones") => Mode::TombstoneList,
                (Mode::BodyTransition, "before" | "after") => Mode::Copy,
                (Mode::Tombstone, "working_copies") => Mode::CopyMap,
                (Mode::CopyMap, _) => Mode::Copy,
                _ => Mode::Any,
            };
            map.next_value_seed(Check {
                mode,
                b: &mut *self.b,
                body_count: self.body_count,
                used: &mut *self.used,
                error: &mut *self.error,
            })?;
        }
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> std::result::Result<(), A::Error> {
        if !matches!(
            self.mode,
            Mode::Any
                | Mode::BodyTable
                | Mode::Operations
                | Mode::TombstoneList
                | Mode::BodyTransitions
        ) {
            return Err(A::Error::custom("object required"));
        }
        let mut n = 0u64;
        loop {
            if self.mode == Mode::BodyTable && n >= self.b.limits.unique_objects {
                // next seed, if present, must fail BEFORE parsing it
                struct Reject;
                impl<'de> DeserializeSeed<'de> for Reject {
                    type Value = ();
                    fn deserialize<D: serde::Deserializer<'de>>(
                        self,
                        _: D,
                    ) -> std::result::Result<(), D::Error> {
                        Err(serde::de::Error::custom("body table count"))
                    }
                }
                if seq.next_element_seed(Reject)?.is_some() {
                    unreachable!();
                }
                break;
            }
            let mode = match self.mode {
                Mode::Operations => Mode::Op,
                Mode::TombstoneList => Mode::Tombstone,
                Mode::BodyTransitions => Mode::BodyTransition,
                _ => Mode::Any,
            };
            if seq
                .next_element_seed(Check {
                    mode,
                    b: &mut *self.b,
                    body_count: self.body_count,
                    used: &mut *self.used,
                    error: &mut *self.error,
                })?
                .is_none()
            {
                break;
            }
            n = n
                .checked_add(1)
                .ok_or_else(|| A::Error::custom("count overflow"))?;
        }
        Ok(())
    }
    fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<(), E> {
        if matches!(self.mode, Mode::Any | Mode::Copy | Mode::Tombstone) {
            Ok(())
        } else {
            Err(E::custom("object required"))
        }
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> std::result::Result<(), E> {
        self.visit_unit()
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> std::result::Result<(), E> {
        self.visit_unit()
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> std::result::Result<(), E> {
        self.visit_unit()
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> std::result::Result<(), E> {
        self.visit_unit()
    }
    fn visit_str<E: serde::de::Error>(self, _: &str) -> std::result::Result<(), E> {
        self.visit_unit()
    }
}
pub(super) fn decode<T: serde::de::DeserializeOwned + Serialize>(
    bytes: &[u8],
    cap: u64,
    control: bool,
    b: &mut Budget,
    body_count: usize,
    used: &mut [bool],
) -> Result<T> {
    lexical(bytes, cap, b.limits, control)?;
    let mut error = None;
    let mut d = serde_json::Deserializer::from_slice(bytes);
    let result = Check {
        mode: if control {
            Mode::Manifest
        } else {
            Mode::DataRoot
        },
        b,
        body_count,
        used,
        error: &mut error,
    }
    .deserialize(&mut d)
    .and_then(|()| d.end());
    if result.is_err() {
        return Err(error.unwrap_or(TransportError::Codec));
    }
    let value: T = serde_json::from_slice(bytes).map_err(|_| TransportError::Codec)?;
    audit(
        &value,
        cap,
        if control { 32 } else { b.limits.depth },
        if control { 100000 } else { b.limits.items },
    )?;
    let mut compare = Compare {
        expected: bytes,
        at: 0,
    };
    json(&value, &mut compare)?;
    ensure(compare.at == bytes.len(), "noncanonical suffix")?;
    Ok(value)
}

// Only BlobId/u64 declarations are serialized here. A size failure maps to its
// own admission error before constructing the owned map; no full union clone.
pub(super) fn declaration_encoded_len<T: Serialize>(value: &T, cap: u64) -> Result<u64> {
    let mut count = Count { len: 0, cap };
    json(value, &mut count).map_err(|_| TransportError::Budget("declaration metadata bytes"))?;
    Ok(count.len)
}
