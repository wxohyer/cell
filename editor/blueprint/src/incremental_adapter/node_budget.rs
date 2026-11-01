//! Allocation projections for the closed Blueprint author DTOs and persistent
//! collections. These are conservative native allocation bounds, never RSS.
//! No author JSON or SemanticSnapshot is produced by the native visitor.
use super::*;
#[path = "node_budget/float_enabled.rs"]
mod float_enabled;
#[path = "node_budget/float_title.rs"]
mod float_title;
use serde::{
    de::{DeserializeSeed, MapAccess, SeqAccess, Visitor},
    ser::{
        self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
        SerializeTupleStruct, SerializeTupleVariant,
    },
};
use std::{fmt, mem::size_of};

#[cfg(test)]
std::thread_local! { static JSON_OUTPUT_WORK:std::cell::Cell<u64> = const {std::cell::Cell::new(0)}; }
#[cfg(test)]
pub(super) fn record_json_output_work(bytes: u64) {
    JSON_OUTPUT_WORK.with(|n| n.set(n.get().checked_add(bytes).expect("test JSON work counter")));
}
#[cfg(test)]
pub(super) fn reset_json_output_work() {
    JSON_OUTPUT_WORK.with(|n| n.set(0));
}
#[cfg(test)]
pub(super) fn json_output_work() -> u64 {
    JSON_OUTPUT_WORK.with(|n| n.get())
}
/// Owning compact serializer with no output buffer or temporary JSON tree.
struct CompactCount(u64);
impl std::io::Write for CompactCount {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| std::io::Error::other("compact byte count overflow"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub(super) fn compact_count<T: ?Sized + Serialize>(value: &T) -> Result<u64, ProjectCommandError> {
    let mut count = CompactCount(0);
    serde_json::to_writer(&mut count, value).map_err(|e| invalid(e.to_string()))?;
    #[cfg(test)]
    record_json_output_work(count.0);
    Ok(count.0)
}
#[cfg(test)]
std::thread_local! { static FLOAT_CACHE_REFRESHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
pub(super) fn compact_float_node_bytes(
    node: &NodeData,
) -> Result<Option<std::num::NonZeroU32>, ProjectCommandError> {
    if node.template != NodeTemplate::Float || !matches!(node.property, NodeProperty::Float(_)) {
        return Ok(None);
    }
    #[cfg(test)]
    FLOAT_CACHE_REFRESHES.with(|count| count.set(count.get() + 1));
    let n = u32::try_from(compact_count(node)?)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "Float compact fee exceeds representable document bound",
            )
        })?;
    Ok(Some(n))
}
#[derive(Debug)]
struct FloatLocalProof {
    node: u64,
    delta: u64,
    pair: u64,
    noop: u64,
}
impl FloatLocalProof {
    fn fits(&self) -> bool {
        self.node <= (MAX_DELTA_BYTES / 4) as u64
            && self.delta <= MAX_DELTA_BYTES as u64
            && self.pair <= MAX_DIFF_BYTES as u64
            && self.noop <= MAX_DELTA_BYTES as u64
    }
}
// These are the fixed field/tag punctuation of the current owning serializers,
// calibrated against real NodeDelta/SemanticChange/Diff/no-op values in tests.
const FLOAT_DELTA_ENVELOPE: u64 = 86;
const PROPERTY_CHANGE_ENVELOPE: u64 = 70;
const TEXT_VALUE_ENVELOPE: u64 = 24;
const DIFF_EMPTY_ENVELOPE: u64 = 66;
const NOOP_ENVELOPE: u64 = 51;
fn float_local_proof(
    state: &Working,
    request: &SemanticActionRequest,
) -> Result<Option<FloatLocalProof>, ProjectCommandError> {
    if state.schema != PROGRAM_SCHEMA
        || request.operation.as_str() != "blueprint.property_set"
        || request.dry_run
        || request.arguments.len() != 2
    {
        return Ok(None);
    }
    let Some(SemanticValue::Text(property)) = request
        .arguments
        .iter()
        .find(|(k, _)| k.as_str() == "blueprint.property_name")
        .map(|(_, value)| value)
    else {
        return Ok(None);
    };
    let Some(SemanticValue::Number(after)) = request
        .arguments
        .iter()
        .find(|(k, _)| k.as_str() == "blueprint.property_value")
        .map(|(_, value)| value)
    else {
        return Ok(None);
    };
    if property != "blueprint.value" || !after.is_finite() {
        return Ok(None);
    }
    // Fee lookup only: no Ref round-trip factory or owned path allocation.
    // The unchanged producer still validates complete identity before editing.
    let Some(key) = ref_key(&request.target) else {
        return Ok(None);
    };
    let Some(image) = state
        .node_tables
        .get(&key.0)
        .and_then(|members| members.get(&key.1))
    else {
        return Ok(None);
    };
    let NodeProperty::Float(before) = image.node.property else {
        return Ok(None);
    };
    if image.node.template != NodeTemplate::Float || !before.is_finite() {
        return Ok(None);
    }
    let Some(node) = state.indexes().float_compact_bytes(key) else {
        return Ok(None);
    };
    let Some(revision) = request.expected_revision else {
        return Ok(None);
    };
    let target = compact_count(&request.target)?;
    let pold = compact_count(&NodeProperty::Float(before))?;
    let pnew = compact_count(&NodeProperty::Float(*after))?;
    let delta = sum(&[
        FLOAT_DELTA_ENVELOPE,
        compact_count(&state.base.asset)?,
        target,
        pold,
        pnew,
    ])?;
    // Float property JSON has six quote bytes and no control/backslash content:
    // quoting that JSON adds exactly six escapes and the two enclosing quotes.
    let record = sum(&[
        PROPERTY_CHANGE_ENVELOPE,
        target,
        compact_count("behavior.node_property")?,
        TEXT_VALUE_ENVELOPE + pold + 8,
        TEXT_VALUE_ENVELOPE + pnew + 8,
    ])?;
    let public = sum(&[
        PROPERTY_CHANGE_ENVELOPE,
        target,
        compact_count("blueprint.value")?,
        compact_count(&SemanticValue::Number(before))?,
        compact_count(&SemanticValue::Number(*after))?,
    ])?;
    let pair = sum(&[DIFF_EMPTY_ENVELOPE, record, public, 1])?
        .checked_mul(2)
        .ok_or_else(|| invalid("Float paired diff proof overflow"))?;
    let noop = sum(&[
        NOOP_ENVELOPE,
        compact_count(&revision)?,
        compact_count(request)?,
        delta,
    ])?;
    Ok(Some(FloatLocalProof {
        node: node as u64,
        delta,
        pair,
        noop,
    }))
}
fn float_title_local_proof(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<FloatLocalProof>, ProjectCommandError> {
    if request.operation.as_str() != "blueprint.property_set"
        || request.arguments.len() != 2
        || !request.arguments.iter().any(|(key, value)| {
            key.as_str() == "blueprint.property_name"
                && matches!(value, SemanticValue::Text(property) if property == "blueprint.title")
        })
        || state.schema != PROGRAM_SCHEMA
        || !matches!(state.base.document, Document::Program(_))
    {
        return Ok(None);
    }
    let Some(key) = ref_key(&request.target) else {
        return Ok(None);
    };
    let Some(image) = state.node_tables.get(&key.0).and_then(|m| m.get(&key.1)) else {
        return Ok(None);
    };
    if image.node.template != NodeTemplate::Float {
        return Ok(None);
    }
    let Some(profile) = state
        .base
        .create_profiles
        .get(
            state
                .base
                .registry
                .definition(NodeTemplate::Float)
                .kind
                .as_str(),
        )
        .and_then(|p| p.title.as_ref())
    else {
        return Ok(None);
    };
    let geometry = image.presentation.as_ref().map_or_else(
        || {
            let size = NodeTemplate::Float.default_size_array();
            [0., 0., size[0], size[1]]
        },
        |p| [p.position[0], p.position[1], p.size[0], p.size[1]],
    );
    let Some(source) = float_title::FloatTitleSource::from_node(&image.node, geometry) else {
        return Ok(None);
    };
    profile.prove(
        state
            .indexes()
            .float_compact_bytes(key)
            .and_then(|bytes| u32::try_from(bytes).ok())
            .and_then(std::num::NonZeroU32::new),
        source,
        request,
        wire,
    )
}
// New count-only cache traversal has no heap. Unchanged fields are bounded by
// cached old canonical bytes; changed JSON strings expand by at most six bytes.
fn cache_refresh_work(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<u64, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.node_move" {
        return Ok(0);
    }
    let old = ref_key(&request.target)
        .and_then(|key| state.indexes().float_compact_bytes(key))
        .unwrap_or(0) as u64;
    sum(&[
        old,
        wire.checked_mul(6)
            .ok_or_else(|| invalid("Float count work overflow"))?,
    ])
}

#[derive(Debug)]
struct SizingError;
impl fmt::Display for SizingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Blueprint native size overflow")
    }
}
impl std::error::Error for SizingError {}
impl ser::Error for SizingError {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self
    }
}
const AUTHOR_VALUE_VIEW: &str =
    "blueprint_definition::function_library::author_value_codec::Borrowed<'_>";
fn inline_native<T: ?Sized>(value: &T) -> u64 {
    let inline = std::mem::size_of_val(value) as u64;
    if std::any::type_name::<T>().trim_start_matches('&') == AUTHOR_VALUE_VIEW {
        inline.max(std::mem::size_of::<AuthorValue>() as u64)
    } else {
        inline
    }
}
struct Native {
    bytes: u64,
    empty_map_guard: bool,
}
impl Native {
    fn add(&mut self, n: u64) -> Result<(), SizingError> {
        self.bytes = self.bytes.checked_add(n).ok_or(SizingError)?;
        Ok(())
    }
    fn string(&mut self, n: usize) -> Result<(), SizingError> {
        self.add(
            (n as u64)
                .checked_mul(2)
                .and_then(|n| n.checked_add(32))
                .ok_or(SizingError)?,
        )
    }
}
#[derive(Clone, Copy)]
enum Kind {
    Inline,
    Sequence,
    Map,
}
struct Parts<'a> {
    native: &'a mut Native,
    kind: Kind,
    entries: u64,
    key: u64,
    width: u64,
}
impl Parts<'_> {
    fn element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizingError> {
        if matches!(self.kind, Kind::Sequence) {
            self.native.add(
                inline_native(value)
                    .checked_mul(4)
                    .and_then(|n| n.checked_add(128))
                    .ok_or(SizingError)?,
            )?;
        }
        value.serialize(&mut *self.native)
    }
    fn finish(self) -> Result<(), SizingError> {
        if matches!(self.kind, Kind::Map) {
            // Rust 1.99 BTree B=6: 11 KV/12 children, minimum five KV in
            // non-root nodes. Empty mutable author maps may retain one leaf.
            let nodes = if self.entries == 0 {
                u64::from(self.native.empty_map_guard)
            } else {
                1 + (self.entries - 1) / 5
            };
            let width = if self.entries == 0 { 192 } else { self.width };
            self.native.add(
                nodes
                    .checked_mul(
                        width
                            .checked_mul(11)
                            .and_then(|n| n.checked_add(12 * size_of::<usize>() as u64 + 256))
                            .ok_or(SizingError)?,
                    )
                    .ok_or(SizingError)?,
            )?;
        }
        Ok(())
    }
}
impl<'a> ser::Serializer for &'a mut Native {
    type Ok = ();
    type Error = SizingError;
    type SerializeSeq = Parts<'a>;
    type SerializeTuple = Parts<'a>;
    type SerializeTupleStruct = Parts<'a>;
    type SerializeTupleVariant = Parts<'a>;
    type SerializeMap = Parts<'a>;
    type SerializeStruct = Parts<'a>;
    type SerializeStructVariant = Parts<'a>;
    fn serialize_bool(self, _: bool) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i8(self, _: i8) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i16(self, _: i16) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i32(self, _: i32) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_i64(self, _: i64) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u8(self, _: u8) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u16(self, _: u16) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u32(self, _: u32) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_u64(self, _: u64) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_f32(self, _: f32) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_f64(self, _: f64) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_char(self, c: char) -> Result<(), SizingError> {
        self.string(c.len_utf8())
    }
    fn serialize_str(self, s: &str) -> Result<(), SizingError> {
        self.string(s.len())
    }
    fn serialize_bytes(self, s: &[u8]) -> Result<(), SizingError> {
        self.string(s.len())
    }
    fn serialize_none(self) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> Result<(), SizingError> {
        v.serialize(self)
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
        _: &'static str,
    ) -> Result<(), SizingError> {
        Ok(())
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        v.serialize(self)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Parts<'a>, SizingError> {
        if len != Some(0) || self.empty_map_guard {
            self.add(512)?;
        }
        Ok(Parts {
            native: self,
            kind: Kind::Sequence,
            entries: 0,
            key: 0,
            width: 0,
        })
    }
    fn serialize_tuple(self, _: usize) -> Result<Parts<'a>, SizingError> {
        Ok(Parts {
            native: self,
            kind: Kind::Inline,
            entries: 0,
            key: 0,
            width: 0,
        })
    }
    fn serialize_tuple_struct(self, _: &'static str, n: usize) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        n: usize,
    ) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Parts<'a>, SizingError> {
        Ok(Parts {
            native: self,
            kind: Kind::Map,
            entries: 0,
            key: 0,
            width: 0,
        })
    }
    fn serialize_struct(self, _: &'static str, n: usize) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        n: usize,
    ) -> Result<Parts<'a>, SizingError> {
        self.serialize_tuple(n)
    }
    fn collect_str<T: ?Sized + fmt::Display>(self, value: &T) -> Result<(), SizingError> {
        struct Count(u64);
        impl fmt::Write for Count {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                self.0 = self.0.checked_add(s.len() as u64).ok_or(fmt::Error)?;
                Ok(())
            }
        }
        let mut count = Count(0);
        fmt::write(&mut count, format_args!("{value}")).map_err(|_| SizingError)?;
        self.string(usize::try_from(count.0).map_err(|_| SizingError)?)
    }
}
impl SerializeSeq for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTuple for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTupleStruct for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeTupleVariant for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeStruct for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeStructVariant for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizingError> {
        self.element(v)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
impl SerializeMap for Parts<'_> {
    type Ok = ();
    type Error = SizingError;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, k: &T) -> Result<(), SizingError> {
        self.key = inline_native(k);
        k.serialize(&mut *self.native)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), SizingError> {
        self.entries = self.entries.checked_add(1).ok_or(SizingError)?;
        self.width = self
            .width
            .max(self.key.checked_add(inline_native(v)).ok_or(SizingError)?);
        v.serialize(&mut *self.native)
    }
    fn end(self) -> Result<(), SizingError> {
        self.finish()
    }
}
pub(super) fn native<T: ?Sized + Serialize>(
    value: &T,
    empty_map_guard: bool,
) -> Result<u64, ProjectCommandError> {
    let mut native = Native {
        bytes: inline_native(value) + 32,
        empty_map_guard,
    };
    value
        .serialize(&mut native)
        .map_err(|e| invalid(e.to_string()))?;
    Ok(native.bytes)
}
pub(super) fn map<K, V>(count: usize) -> Result<u64, ProjectCommandError> {
    (count as u64)
        .checked_mul((size_of::<K>() + size_of::<V>() + 160) as u64)
        .ok_or_else(|| invalid("persistent index native bound overflow"))
}
fn caller_arc_shallow<T>() -> Result<u64, ProjectCommandError> {
    let bytes = std::mem::size_of::<T>()
        .checked_add(2 * std::mem::size_of::<std::sync::atomic::AtomicUsize>())
        .and_then(|n| n.checked_add(std::mem::align_of::<T>() - 1))
        .and_then(|n| n.checked_add(64))
        .ok_or_else(|| invalid("caller Arc shallow bound overflow"))?;
    Ok(bytes as u64)
}
pub(super) fn members(live: usize, retired: usize) -> Result<u64, ProjectCommandError> {
    let slots = live
        .checked_add(retired)
        .ok_or_else(|| invalid("member count overflow"))?;
    sum(&[
        map::<NodeId, [usize; 3]>(slots)?,
        map::<u64, (NodeId, Arc<NodeImage>)>(live)?,
    ])
}
pub(super) fn sum(values: &[u64]) -> Result<u64, ProjectCommandError> {
    values.iter().try_fold(0u64, |n, v| {
        n.checked_add(*v)
            .ok_or_else(|| invalid("native allocation bound overflow"))
    })
}

#[derive(Default, Clone, Copy)]
struct Shape {
    strings: u64,
    items: u64,
    entries: u64,
    objects: u64,
    item_inline: u64,
    string_count: u64,
    wire_connections: u64,
    wire_routes: u64,
    wire_points: u64,
    wire_route_points: u64,
    wire_route_strings: u64,
    wire_route_string_count: u64,
}
struct Seed<'a> {
    shape: &'a mut Shape,
    depth: usize,
    array_item: bool,
    points_array: bool,
}
struct ShapeKey<'a>(&'a mut Shape);
impl<'de> DeserializeSeed<'de> for ShapeKey<'_> {
    type Value = u8;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<u8, D::Error> {
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for ShapeKey<'_> {
    type Value = u8;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON object key")
    }
    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<u8, E> {
        self.0.strings = self
            .0
            .strings
            .checked_add(key.len() as u64)
            .ok_or_else(|| E::custom("key size overflow"))?;
        self.0.string_count += 1;
        Ok(match key {
            "from_node" => 1,
            "from_pin" => 2,
            "to_node" => 4,
            "to_pin" => 8,
            "id" => 16,
            "connection" => 32,
            "points" => 64,
            _ => 0,
        })
    }
}
impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        if self.depth >= 128 {
            return Err(serde::de::Error::custom("Blueprint JSON depth budget"));
        }
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Seed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded Blueprint JSON")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        if self.array_item {
            self.shape.item_inline += 64;
        }
        Ok(())
    }
    fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<(), E> {
        if self.array_item {
            self.shape.item_inline += 32;
        }
        self.shape.string_count += 1;
        self.shape.strings = self
            .shape
            .strings
            .checked_add(s.len() as u64)
            .ok_or_else(|| E::custom("string byte overflow"))?;
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut count = 0u64;
        while seq
            .next_element_seed(Seed {
                shape: self.shape,
                depth: self.depth + 1,
                array_item: true,
                points_array: false,
            })?
            .is_some()
        {
            self.shape.items += 1;
            count += 1;
        }
        if self.points_array {
            self.shape.wire_points = self
                .shape
                .wire_points
                .checked_add(count)
                .ok_or_else(|| serde::de::Error::custom("route point count overflow"))?;
        }
        if self.array_item {
            self.shape.item_inline += 24.max(count * 8);
        }
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        if self.array_item {
            self.shape.item_inline += size_of::<NodeData>()
                .max(size_of::<InterfaceDeclaration>())
                .max(size_of::<VariableDeclaration>())
                .max(size_of::<PinDefinition>()) as u64;
        }
        self.shape.objects += 1;
        let route_start = (
            self.shape.strings,
            self.shape.string_count,
            self.shape.wire_points,
        );
        let mut fields = 0u8;
        while let Some(key) = map.next_key_seed(ShapeKey(self.shape))? {
            fields |= key;
            self.shape.entries += 1;
            map.next_value_seed(Seed {
                shape: self.shape,
                depth: self.depth + 1,
                array_item: false,
                points_array: key == 64,
            })?;
        }
        if fields & 15 == 15 {
            self.shape.wire_connections += 1;
        }
        if fields & (16 | 32 | 64) == (16 | 32 | 64) {
            self.shape.wire_routes += 1;
            self.shape.wire_route_strings += self.shape.strings - route_start.0;
            self.shape.wire_route_string_count += self.shape.string_count - route_start.1;
            self.shape.wire_route_points += self.shape.wire_points - route_start.2;
        }
        Ok(())
    }
}
pub(crate) fn opening_upper(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let len = bytes.len() as u64;
    if bytes.len() > MAX_BODY_BYTES {
        return Err(invalid("Blueprint open body budget"));
    }
    // The scanner borrows strings; only serde_json's escape scratch can allocate.
    // Reserve its worst raw-size growth BEFORE entering the parser.
    budget.reserve(
        len.checked_mul(2)
            .ok_or_else(|| invalid("scanner work overflow"))?,
        len.checked_mul(2)
            .and_then(|n| n.checked_add(8192))
            .ok_or_else(|| invalid("scanner allocation overflow"))?,
        0,
    )?;
    opening_bound_after_reservation(bytes)
}
pub(super) fn opening_bound_after_reservation(
    bytes: &[u8],
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let len = bytes.len() as u64;
    let mut shape = Shape::default();
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    Seed {
        shape: &mut shape,
        depth: 0,
        array_item: false,
        points_array: false,
    }
    .deserialize(&mut decoder)
    .map_err(|e| invalid(e.to_string()))?;
    decoder.end().map_err(|e| invalid(e.to_string()))?;
    // Each actual array member may be a full NodeData/Declaration; each JSON
    // object can hold a native typed header, and map entries can hold BTree KV.
    // Two author DTO payloads, raw/canonical buffers, indexes and registry are
    // separately represented in this conservative predecode peak.
    // Every serialized live Pin ID is an array item. This separately prepays
    // the B2 position word in each Pin-value Arc; no NonProgram root uses it.
    let pin_positions = shape
        .items
        .checked_mul(node_insert::pin_position_slot_growth())
        .ok_or_else(|| invalid("Pin position opening bound overflow"))?;
    let resident = sum(&[
        pin_positions,
        shape
            .strings
            .checked_mul(4)
            .ok_or_else(|| invalid("open strings overflow"))?,
        shape
            .item_inline
            .checked_mul(8)
            .ok_or_else(|| invalid("open item bound overflow"))?,
        shape
            .entries
            .checked_mul(512)
            .ok_or_else(|| invalid("open map bound overflow"))?,
        shape
            .objects
            .checked_mul(512)
            .ok_or_else(|| invalid("open object bound overflow"))?,
        len.checked_mul(3)
            .ok_or_else(|| invalid("open buffer bound overflow"))?,
        2 << 20,
    ])?;
    let wire = wire_state::construction_upper(
        shape.wire_connections,
        shape.wire_routes,
        DefinitionLimits::default().graphs as u64,
        shape.wire_route_points,
        shape.wire_route_strings,
        shape.wire_route_string_count,
    )?;
    let title = title_profile_construction_upper()?;
    Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
        work_units: sum(&[
            title.work_units,
            wire.work_units,
            len.checked_mul(6)
                .and_then(|n| n.checked_add(shape.items.checked_mul(32)?))
                .ok_or_else(|| invalid("open Float count work overflow"))?,
            len.checked_mul(16)
                .ok_or_else(|| invalid("open work overflow"))?,
            resident
                .checked_mul(2)
                .ok_or_else(|| invalid("open native work overflow"))?,
        ])?,
        staged_bytes: sum(&[
            title.staged_bytes,
            resident,
            wire.staged_bytes,
            len.checked_mul(2)
                .ok_or_else(|| invalid("open stage overflow"))?,
        ])?,
        resident_bytes: sum(&[resident, wire.resident_bytes, title.resident_bytes])?,
    })
}

#[derive(Clone, Copy)]
pub(super) struct CreateProfile {
    node: u64,
    family: u64,
    #[cfg(test)]
    raw_family: u64,
    node_row: u64,
    pin_row: u64,
    pins: usize,
    wire: u64,
    title: Option<float_title::FloatTitleProfile>,
}

// The original fixed fields contain five u64s (six under cfg(test)) and one
// usize. Align up to u64 before comparing the exact new Option layout. This
// assertion compiles for Native and wasm, without requiring a wasm test runner.
const _: () = {
    let old_bytes = (5 + cfg!(test) as usize) * size_of::<u64>() + size_of::<usize>();
    let align = std::mem::align_of::<u64>();
    let old_aligned = (old_bytes + align - 1) / align * align;
    assert!(
        size_of::<CreateProfile>()
            == old_aligned + size_of::<Option<float_title::FloatTitleProfile>>()
    );
};
// Static Program registry has exactly one Float descriptor. The new Option is
// appended after the original u64-aligned fields, so its actual layout width
// is the exact KV growth (also enforced by the cross-target const below).
fn title_profile_layout_upper() -> Result<u64, ProjectCommandError> {
    let count = NodeTemplate::ALL.len() as u64;
    let nodes = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
    nodes
        .checked_mul(11 * size_of::<Option<float_title::FloatTitleProfile>>() as u64)
        .ok_or_else(|| invalid("Float title profile layout overflow"))
}
fn title_profile_construction_upper()
-> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let layout = title_profile_layout_upper()?;
    Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
        work_units: float_title::COLD_WORK_PER_FLOAT,
        staged_bytes: sum(&[layout, float_title::COLD_STAGE_PER_FLOAT])?,
        resident_bytes: layout,
    })
}
pub(super) fn create_profiles(
    asset: AssetId,
    definition: &BlueprintDefinition,
    registry: &BlueprintNodeRegistry,
) -> Result<BTreeMap<String, CreateProfile>, ProjectCommandError> {
    let mut profiles = BTreeMap::new();
    let Some(graph) = definition.graphs.first() else {
        return Ok(profiles);
    };
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    for descriptor in registry.definitions() {
        let node = NodeData::new(NodeId::from_raw(asset.into_raw()), descriptor.template);
        let mut editor = BlueprintEditor::new();
        editor.add_node_with_id(node.id, node.template, math::Vec2::ZERO);
        let mut snapshot =
            BlueprintSemanticAdapter::new_for_graph(asset.into_raw(), target, 1, &editor, registry)
                .node_family_snapshot(node.id)
                .expect("default node budget family");
        #[cfg(test)]
        let raw_family = native(&snapshot, false)?;
        for row in &mut snapshot.nodes {
            behavior::normalize_graph_node(row);
        }
        let mut node_row = 0u64;
        let mut title_row = None;
        let mut pin_row = 0u64;
        for row in &snapshot.nodes {
            let n = native(row, false)?;
            if parse_node_target(&row.reference).is_some() {
                node_row = n;
                title_row = Some(row);
            } else {
                pin_row = pin_row.max(n);
            }
        }
        let title = if descriptor.template == NodeTemplate::Float {
            title_row
                .map(|row| float_title::FloatTitleProfile::from_default(&node, row))
                .transpose()?
                .flatten()
        } else {
            None
        };
        profiles.insert(
            descriptor.kind.to_string(),
            CreateProfile {
                node: native(&node, true)?,
                family: native(&snapshot, false)?,
                #[cfg(test)]
                raw_family,
                node_row,
                pin_row,
                pins: node.pins.len(),
                wire: json_len(&node) as u64 + 256,
                title,
            },
        );
    }
    Ok(profiles)
}
// Fee lookup only. This nonallocating parser does NOT authorize an identity;
// the owning reducer later validates the complete Ref including owner/Definition.
pub(super) fn fee_id(value: &str, prefix: &str) -> Option<cell_id::CellId> {
    let raw = value.strip_prefix(prefix)?.as_bytes();
    if raw.len() != 36 {
        return None;
    }
    let mut bytes = [0u8; 16];
    let mut nibble = 0;
    for (i, b) in raw.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if *b != b'-' {
                return None;
            }
            continue;
        }
        let v = match b {
            b'0'..=b'9' => *b - b'0',
            b'a'..=b'f' => *b - b'a' + 10,
            _ => return None,
        };
        if nibble % 2 == 0 {
            bytes[nibble / 2] = v << 4;
        } else {
            bytes[nibble / 2] |= v;
        }
        nibble += 1;
    }
    cell_id::CellId::from_bytes(bytes).ok()
}
pub(super) fn cost_graph(path: &str) -> Option<GraphId> {
    let mut parts = path.split('/');
    if parts.next() != Some("behavior") {
        return None;
    }
    parts.next()?;
    if parts.next() != Some("graphs") {
        return None;
    }
    let graph = GraphId::from_raw(fee_id(parts.next()?, "bpgraph:")?);
    if parts.next().is_some() {
        return None;
    }
    Some(graph)
}
pub(super) fn cost_key(path: &str) -> Option<NodeKey> {
    let (prefix, node) = path.rsplit_once("/nodes/")?;
    Some((
        cost_graph(prefix)?,
        NodeId::from_raw(fee_id(node, "bpnode:")?),
    ))
}
fn value_key(value: &serde_json::Value) -> Option<NodeKey> {
    cost_key(value.get("identity")?.get("path")?.as_str()?)
}
fn ref_key(reference: &SemanticRef) -> Option<NodeKey> {
    if let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &reference.identity {
        cost_key(path.as_str())
    } else {
        None
    }
}
fn cost(state: &Working, key: NodeKey) -> Option<(u64, usize, u64, NodeTemplate)> {
    let image = state.node_tables.get(&key.0)?.get(&key.1)?;
    let profile = state.base.create_profiles.get(
        state
            .base
            .registry
            .definition(image.node.template)
            .kind
            .as_str(),
    )?;
    Some((
        state.indexes().node_payload(key)?,
        image.node.pins.len(),
        profile
            .node_row
            .checked_add(profile.pin_row.checked_mul(image.node.pins.len() as u64)?)?
            .checked_add(state.indexes().node_payload(key)?.checked_mul(2)?)?,
        image.node.template,
    ))
}
pub(super) fn transition_upper(
    state: &Working,
    delta: &serde_json::Value,
    wire: u64,
    reverse: bool,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    if delta.get("wire_patch").is_some() {
        return state
            .wire_transition_upper_value(delta, reverse, wire)
            .map(|upper| upper.bound);
    }
    if delta.get("wire_noop").is_some() {
        return Err(invalid("wire no-op proof cannot be replayed"));
    }
    // Core has prepaid the wire scan before this O(kDelta), borrowed visitor.
    // JSON Value clone and the parsed owned DTO can coexist; retain both bounds.
    let temporary = native(delta, true)?
        .checked_mul(2)
        .ok_or_else(|| invalid("delta native clone bound overflow"))?;
    let allocation = if let Some(insert) = delta.get("node_insert") {
        let pins = insert
            .get("node")
            .and_then(|n| n.get("pins"))
            .and_then(serde_json::Value::as_array)
            .map_or(0, Vec::len);
        let profile = insert
            .get("request")
            .and_then(|v| v.get("arguments"))
            .and_then(|v| v.get("blueprint.node_kind"))
            .and_then(|v| v.get("value"))
            .and_then(serde_json::Value::as_str)
            .and_then(|kind| state.base.create_profiles.get(kind));
        let payload = profile.map_or(temporary, |p| p.node);
        sum(&[
            {
                let graph = delta
                    .get("graph")
                    .and_then(|g| g.get("identity"))
                    .and_then(|g| g.get("path"))
                    .and_then(serde_json::Value::as_str)
                    .and_then(cost_graph)
                    .ok_or_else(|| invalid("insert allocation graph Ref missing"))?;
                let node = insert
                    .get("node")
                    .and_then(|n| n.get("id"))
                    .and_then(serde_json::Value::as_str)
                    .and_then(|id| fee_id(id, "bpnode:"))
                    .map(NodeId::from_raw);
                state
                    .node_insert_paths_upper(
                        graph,
                        pins,
                        insert.get("presentation").is_some_and(|p| !p.is_null()),
                        node,
                        reverse,
                    )?
                    .retained_shallow_bytes
            },
            caller_arc_shallow::<NodeImage>()?,
            caller_arc_shallow::<Working>()?,
            payload
                .checked_mul(4)
                .ok_or_else(|| invalid("insert native payload bound overflow"))?,
        ])?
    } else if delta.get("topology").is_some() {
        sum(&[
            state
                .retained_native
                .checked_mul(4)
                .ok_or_else(|| invalid("topology native bound overflow"))?,
            state.encoded_upper_bound as u64 * 4,
        ])?
    } else if let Some(moves) = delta.get("moves").and_then(serde_json::Value::as_array) {
        let mut total = 0u64;
        for movement in moves {
            let pins = movement
                .get("target")
                .and_then(value_key)
                .and_then(|key| cost(state, key))
                .map_or(0, |(_, pins, _, _)| pins);
            total = sum(&[
                total,
                state.indexes().existing_field_paths_upper(0)?,
                (pins as u64)
                    .checked_mul(256)
                    .ok_or_else(|| invalid("move validation bound overflow"))?,
            ])?;
        }
        total
    } else {
        let current = delta
            .get("target")
            .and_then(value_key)
            .and_then(|key| cost(state, key));
        let existing_pins = current.map_or(0, |(_, pins, _, _)| pins);
        let payload = current.map_or(0, |(payload, _, _, _)| payload);
        let edit = delta.get("edit");
        let changed_pins = edit
            .filter(|e| {
                e.get("field").and_then(serde_json::Value::as_str) == Some("LibraryErrorMode")
            })
            .map_or(0, |e| {
                ["before", "after"]
                    .into_iter()
                    .map(|side| {
                        e.get(side)
                            .and_then(|n| n.get("pins"))
                            .and_then(serde_json::Value::as_array)
                            .map_or(0, Vec::len)
                    })
                    .sum::<usize>()
            });
        let node_copy = if edit
            .and_then(|e| e.get("field"))
            .and_then(serde_json::Value::as_str)
            == Some("Presentation")
        {
            0
        } else {
            payload
                .checked_mul(2)
                .ok_or_else(|| invalid("field node copy bound overflow"))?
        };
        sum(&[
            state.indexes().existing_field_paths_upper(changed_pins)?,
            node_copy,
            (existing_pins as u64)
                .checked_mul(256)
                .ok_or_else(|| invalid("field validation bound overflow"))?,
        ])?
    };
    // The parsed after-value can become a separate retained candidate. Its
    // charge cannot be borrowed from temporary stage or from prepare's budget.
    let candidate_payload = if delta.get("node_insert").is_some() {
        0
    } else if delta.get("topology").is_some() {
        temporary
            .checked_mul(2)
            .ok_or_else(|| invalid("full candidate retained payload bound overflow"))?
    } else {
        temporary / 2
    };
    let member_payload = if delta.get("member").is_some() {
        state
            .aux_native
            .checked_mul(2)
            .ok_or_else(|| invalid("member retained clone bound overflow"))?
    } else {
        0
    };
    let allocation = sum(&[allocation, candidate_payload, member_payload])?;
    // Remaining full-topology producers rebuild typed wire indexes. Reserve
    // their actual construction separately from the old whole-author DTO cost.
    let rebuilt = if delta.get("topology").is_some() {
        let mut edges = 0usize;
        let mut routes = 0usize;
        let mut points = 0usize;
        let mut names = 0usize;
        for side in ["before", "after"] {
            if let Some(data) = delta.get(side).and_then(|v| v.get("data")) {
                edges = edges
                    .checked_add(
                        data.get("connections")
                            .and_then(serde_json::Value::as_array)
                            .map_or(0, Vec::len),
                    )
                    .ok_or_else(|| invalid("topology edge count overflow"))?;
                if let Some(table) = data
                    .get("presentation")
                    .and_then(|p| p.get("routes"))
                    .and_then(serde_json::Value::as_object)
                {
                    routes = routes
                        .checked_add(table.len())
                        .ok_or_else(|| invalid("topology route count overflow"))?;
                    for route in table.values() {
                        points = points
                            .checked_add(
                                route
                                    .get("points")
                                    .and_then(serde_json::Value::as_array)
                                    .map_or(0, Vec::len),
                            )
                            .ok_or_else(|| invalid("topology point count overflow"))?;
                        names = names
                            .checked_add(
                                route
                                    .get("name")
                                    .and_then(serde_json::Value::as_str)
                                    .map_or(0, str::len),
                            )
                            .ok_or_else(|| invalid("topology route name overflow"))?;
                    }
                }
            }
        }
        state
            .wires
            .as_ref()
            .map(|w| w.reconstruction_upper(edges, routes, points, names))
            .transpose()?
    } else {
        None
    };
    let title = if delta.get("topology").is_some() {
        Some(title_profile_construction_upper()?)
    } else {
        None
    };
    let allocation = sum(&[
        allocation,
        rebuilt.as_ref().map_or(0, |u| u.resident_bytes),
        title.as_ref().map_or(0, |u| u.resident_bytes),
    ])?;
    let total = sum(&[
        title.as_ref().map_or(0, |u| u.staged_bytes),
        allocation,
        temporary,
        4096,
        rebuilt.as_ref().map_or(0, |u| u.staged_bytes),
    ])?;
    let cache_work = if delta.get("topology").is_some() {
        sum(&[
            (state.encoded_upper_bound as u64)
                .checked_add(wire)
                .and_then(|n| n.checked_mul(6))
                .ok_or_else(|| invalid("topology count work overflow"))?,
            32 * DefinitionLimits::default().nodes as u64,
        ])?
    } else if delta.get("node_insert").is_some() {
        wire.checked_mul(6)
            .ok_or_else(|| invalid("insert count work overflow"))?
    } else if delta
        .get("edit")
        .and_then(|e| e.get("field"))
        .and_then(serde_json::Value::as_str)
        == Some("Presentation")
        || delta.get("moves").is_some()
    {
        0
    } else {
        let old = delta
            .get("target")
            .and_then(value_key)
            .and_then(|key| state.indexes().float_compact_bytes(key))
            .unwrap_or(0) as u64;
        sum(&[
            old,
            wire.checked_mul(6)
                .ok_or_else(|| invalid("field count work overflow"))?,
        ])?
    };
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[
            title.as_ref().map_or(0, |u| u.work_units),
            cache_work,
            wire.checked_mul(16)
                .ok_or_else(|| invalid("transition work overflow"))?,
            total,
        ])?,
        staged_bytes: total,
        resident_bytes: allocation,
    })
}
pub(super) fn prepare_upper(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    // Wire preflight must precede generic typed serde: SemanticPath's
    // serde(into=String) allocates even in an otherwise count-only visitor.
    if let Some(upper) = state.wire_prepare_upper(request, wire)? {
        return Ok(upper.bound);
    }
    // Core prepays request scan work before this borrowed O(kRequest) traversal.
    let title_local =
        float_title_local_proof(state, request, wire)?.is_some_and(|proof| proof.fits());
    let request_native = match float_title::request_native(request)? {
        Some(bound) => bound,
        None => native(request, true)?,
    };
    let argument = |wanted: &str| {
        request
            .arguments
            .iter()
            .find(|(key, _)| key.as_str() == wanted)
            .map(|(_, v)| v)
    };
    let mut local_stage = None;
    let allocation = if request.operation.as_str() == "blueprint.node_create" {
        let profile = argument("blueprint.node_kind").and_then(|v| {
            if let SemanticValue::Text(k) = v {
                state.base.create_profiles.get(k)
            } else {
                None
            }
        });
        if let Some(p) = profile {
            sum(&[
                {
                    let graph =
                        if let cell_semantics::SemanticIdentity::DocumentPath { path, .. } =
                            &request.target.identity
                        {
                            cost_graph(path.as_str())
                        } else {
                            None
                        }
                        .ok_or_else(|| invalid("create allocation graph Ref missing"))?;
                    let layout = argument("blueprint.position_x").is_some()
                        || argument("blueprint.position_y").is_some();
                    state
                        .node_insert_paths_upper(graph, p.pins, layout, None, false)?
                        .staged_shallow_bytes
                },
                caller_arc_shallow::<NodeImage>()?,
                caller_arc_shallow::<Working>()?,
                p.node
                    .checked_mul(4)
                    .ok_or_else(|| invalid("prepare node allocation overflow"))?,
                p.family
                    .checked_mul(3)
                    .ok_or_else(|| invalid("prepare family allocation overflow"))?,
                p.wire
                    .checked_mul(16)
                    .ok_or_else(|| invalid("prepare delta allocation overflow"))?,
                request_native
                    .checked_mul(4)
                    .ok_or_else(|| invalid("prepare request clone bound overflow"))?,
            ])?
        } else {
            request_native
                .checked_mul(4)
                .ok_or_else(|| invalid("prepare request allocation overflow"))?
        }
    } else if matches!(
        request.operation.as_str(),
        "blueprint.node_move" | "blueprint.property_set" | "blueprint.library_error_mode"
    ) && !matches!(argument("blueprint.property_name"),Some(SemanticValue::Text(name)) if name=="blueprint.arguments")
    {
        if let Some((payload, pins, family, template)) =
            ref_key(&request.target).and_then(|key| cost(state, key))
        {
            // Only existing fixed-field reducers use this local family bound.
            // Context/signature producers keep their full algorithm reservation.
            if payload <= MAX_DELTA_BYTES as u64 / 4
                && matches!(
                    template,
                    NodeTemplate::Float
                        | NodeTemplate::Integer
                        | NodeTemplate::Boolean
                        | NodeTemplate::Text
                        | NodeTemplate::String
                        | NodeTemplate::PrintString
                        | NodeTemplate::FormatText
                )
            {
                // A metadata update can retain NodeUpdated before+after in
                // both directions: 2*(before+after), not three families. The
                // original two snapshots also coexist during preparation.
                let candidate = family
                    .checked_add(
                        request_native
                            .checked_mul(2)
                            .ok_or_else(|| invalid("candidate family growth overflow"))?,
                    )
                    .ok_or_else(|| invalid("candidate family overflow"))?;
                let pair = family
                    .checked_add(candidate)
                    .ok_or_else(|| invalid("paired family overflow"))?;
                // Source NodeData's owned sizes bound its compact record; JSON
                // escapes use at most six bytes per UTF-8 byte. Four returned
                // old/new strings (two directions) have the locked serde growth
                // allowance of 128 each. request wire includes candidate value.
                let records = sum(&[
                    payload
                        .checked_mul(48)
                        .ok_or_else(|| invalid("local record escape bound overflow"))?,
                    wire.checked_mul(4)
                        .ok_or_else(|| invalid("candidate record wire bound overflow"))?,
                    4 * 128,
                ])?;
                let common = sum(&[
                    state.indexes().existing_field_paths_upper(0)?,
                    payload
                        .checked_mul(4)
                        .ok_or_else(|| invalid("prepare local node bound overflow"))?,
                    (pins as u64) * 256,
                    records,
                    request_native
                        .checked_mul(4)
                        .ok_or_else(|| invalid("prepare request bound overflow"))?,
                ])?;
                let resident = sum(&[
                    common,
                    pair.checked_mul(2)
                        .ok_or_else(|| invalid("retained four-family bound overflow"))?,
                ])?;
                local_stage = Some(sum(&[
                    common,
                    pair.checked_mul(3)
                        .ok_or_else(|| invalid("six-family peak bound overflow"))?,
                ])?);
                resident
            } else {
                sum(&[
                    state
                        .retained_native
                        .checked_mul(4)
                        .ok_or_else(|| invalid("prepare root bound overflow"))?,
                    request_native
                        .checked_mul(4)
                        .ok_or_else(|| invalid("prepare request bound overflow"))?,
                ])?
            }
        } else {
            request_native
                .checked_mul(4)
                .ok_or_else(|| invalid("prepare request bound overflow"))?
        }
    } else {
        sum(&[
            state
                .retained_native
                .checked_mul(4)
                .ok_or_else(|| invalid("prepare root bound overflow"))?,
            request_native
                .checked_mul(4)
                .ok_or_else(|| invalid("prepare request bound overflow"))?,
        ])?
    };
    // Core owns the exact single-asset ChangeSet shell layout. SemanticAction
    // bytes cannot bound outer command labels or private Vec/Arc/requirements.
    let float_local = float_local_proof(state, request)?.is_some_and(|proof| proof.fits())
        || title_local
        || float_enabled::prove(state, request, wire)?.is_some_and(|proof| proof.fits());
    let can_rebuild = !float_local
        && matches!(
            request.operation.as_str(),
            "blueprint.pin_connect"
                | "blueprint.pin_disconnect"
                | "blueprint.node_delete"
                | "blueprint.nodes_delete"
                | "blueprint.property_set"
        );
    let rebuilt = if can_rebuild {
        state
            .wires
            .as_ref()
            .map(|w| {
                w.reconstruction_upper(
                    usize::from(request.operation.as_str() == "blueprint.pin_connect"),
                    0,
                    0,
                    0,
                )
            })
            .transpose()?
    } else {
        None
    };
    let cache_work = if can_rebuild {
        sum(&[
            (state.encoded_upper_bound as u64)
                .checked_add(wire)
                .and_then(|n| n.checked_mul(6))
                .ok_or_else(|| invalid("rebuild cache work overflow"))?,
            32 * DefinitionLimits::default().nodes as u64,
        ])?
    } else {
        let one_pass = cache_refresh_work(state, request, wire)?;
        if float_local {
            // Exact same-value property proofs are recomputed by is_noop_action,
            // including self.apply's cache refresh. Reserve both count-only passes
            // here; a transition is separately charged once by transition_upper.
            one_pass
                .checked_mul(2)
                .ok_or_else(|| invalid("Float noop count work overflow"))?
        } else {
            one_pass
        }
    };
    let title = if can_rebuild {
        Some(title_profile_construction_upper()?)
    } else {
        None
    };
    let domain_stage = sum(&[
        title.as_ref().map_or(0, |u| 2 * u.staged_bytes),
        local_stage.unwrap_or(allocation),
        rebuilt.as_ref().map_or(0, |u| u.staged_bytes),
    ])?;
    let allocation = sum(&[
        allocation,
        rebuilt.as_ref().map_or(0, |u| u.resident_bytes),
        title.as_ref().map_or(0, |u| 2 * u.resident_bytes),
    ])?;
    let shell = cell_project::project_domain_delta_shell_upper_bound(
        "cell.blueprint",
        PROGRAM_SCHEMA,
        4096,
    )?;
    let stage = sum(&[domain_stage, shell])?;
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[
            title.as_ref().map_or(0, |u| 2 * u.work_units),
            stage,
            cache_work,
            wire.checked_mul(16)
                .ok_or_else(|| invalid("prepare work overflow"))?,
        ])?,
        staged_bytes: stage,
        resident_bytes: sum(&[allocation, shell])?,
    })
}

pub(super) fn variable_native(v: &VariableDeclaration) -> Result<u64, ProjectCommandError> {
    let spare = match &v.default {
        AuthorValue::String(s) | AuthorValue::Text(s) | AuthorValue::Name(s) => s.capacity() as u64,
        _ => 0,
    };
    sum(&[
        native(v, true)?,
        native(&v.name, false)?,
        v.name.capacity() as u64,
        spare,
    ])
}
pub(super) fn interface_native(v: &InterfaceDeclaration) -> Result<u64, ProjectCommandError> {
    sum(&[
        native(v, true)?,
        native(&v.name, false)?,
        v.name.capacity() as u64,
    ])
}

pub(crate) fn prepare_for_source(
    asset: AssetId,
    source: &dyn ProjectDomainWorkingState,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
    let Some(state) = source.as_any().and_then(|a| a.downcast_ref::<Working>()) else {
        return Ok(None);
    };
    if !matches!(state.base.document, Document::Program(_)) {
        return Ok(None);
    }
    if asset != state.base.asset {
        return Err(invalid("typed preparation owner differs"));
    }
    prepare_upper(state, request, wire).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn value_clone_projection_covers_sparse_native_maps_beyond_old_wire_multiple() {
        let value =
            serde_json::Value::Array((0..4096).map(|_| serde_json::json!({"":0})).collect());
        let wire = serde_json::to_vec(&value).unwrap().len() as u64;
        // Actual Rust 1.99 BTree leaves reserve eleven inline key/value slots,
        // even with one short entry. Header/allocator overhead is omitted here.
        let native_lower = 4096u64
            * (size_of::<serde_json::Value>()
                + 11 * (size_of::<String>() + size_of::<serde_json::Value>())) as u64;
        assert!(
            wire * 32 < native_lower,
            "regression must defeat the old estimate"
        );
        assert!(native(&value, true).unwrap() >= native_lower);
    }
    #[test]
    fn closed_author_value_view_uses_owned_inline_width_for_maps_and_arrays() {
        use blueprint_definition::function_library::author_value_codec::Borrowed;
        let raw = cell_id::CellId::from_bytes([7; 16]).unwrap();
        let ty = PinType::NamedType(blueprint_definition::TypeId::from_raw(raw));
        assert_eq!(
            std::any::type_name::<Borrowed<'_>>(),
            AUTHOR_VALUE_VIEW,
            "update the closed wrapper proof when toolchain/type names change"
        );
        for count in [0usize, 1, 5, 32] {
            let fields = (0..count)
                .map(|i| {
                    let mut bytes = [7u8; 16];
                    bytes[0] = i as u8 + 1;
                    (
                        blueprint_definition::FieldId::from_raw(
                            cell_id::CellId::from_bytes(bytes).unwrap(),
                        ),
                        AuthorValue::Boolean(false),
                    )
                })
                .collect();
            let value = AuthorValue::Struct { ty, fields };
            let borrowed = Borrowed(&value);
            assert_eq!(
                inline_native(&borrowed),
                std::mem::size_of::<AuthorValue>() as u64
            );
            let leaf = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
            let lower = std::mem::size_of::<AuthorValue>() as u64
                + (leaf
                    * 11
                    * (std::mem::size_of::<blueprint_definition::FieldId>()
                        + std::mem::size_of::<AuthorValue>())) as u64;
            assert!(
                native(&borrowed, true).unwrap() >= lower,
                "owned map slots count={count}"
            );
            let array = AuthorValue::Array {
                ty,
                items: vec![value.clone(); count],
            };
            assert!(
                native(&Borrowed(&array), true).unwrap()
                    >= std::mem::size_of::<AuthorValue>() as u64
                        + count as u64 * std::mem::size_of::<AuthorValue>() as u64
            );
        }
    }
    #[test]
    fn normalized_four_family_output_and_six_family_peak_cover_current_values() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        for (template, long_values) in [
            (NodeTemplate::Float, false),
            (NodeTemplate::Text, true),
            (NodeTemplate::PrintString, false),
            (NodeTemplate::PrintString, true),
            (NodeTemplate::FormatText, false),
        ] {
            let mut ids = SequenceIdGenerator::new(779_000_000);
            let asset: AssetId = ids.generate();
            let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
            let graph_id = doc.main_graph;
            let definition = doc.attachment.inline_definition_mut().unwrap();
            let definition_id = definition.id;
            let mut node = NodeData::new(ids.generate(), template);
            if long_values {
                node.title = "T".repeat(256);
                match &mut node.property {
                    NodeProperty::Text(v) => *v = "v".repeat(4096),
                    NodeProperty::PrintString(p) => {
                        p.text = "p".repeat(4096);
                        p.key = "k".repeat(64);
                    }
                    _ => {}
                }
            }
            if template == NodeTemplate::FormatText {
                node.format_text_arguments = 8;
                let reg = BlueprintNodeRegistry::new();
                let mut editor = BlueprintEditor::new();
                editor.add_node_with_id(node.id, template, math::Vec2::ZERO);
                assert!(editor.set_format_text_arguments(node.id, 8));
                node = NodeData::from(editor.node(node.id).unwrap());
                drop(reg);
            }
            let id = node.id;
            definition.graphs[0].data.push_node(node, [0., 0.]);
            let body = open_program(asset, &encode_program(&doc).unwrap())
                .unwrap()
                .unwrap();
            let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let target = GraphTarget::Definition {
                definition: definition_id,
                graph: graph_id,
            };
            let image = state.node_tables.get(&graph_id).unwrap().get(&id).unwrap();
            let registry = &state.base.registry;
            let before_editor = state.editor(image);
            let mut before = BlueprintSemanticAdapter::new_for_graph(
                asset.into_raw(),
                target,
                0,
                &before_editor,
                registry,
            )
            .node_family_snapshot(id)
            .unwrap();
            for row in &mut before.nodes {
                behavior::normalize_graph_node(row);
            }
            let (field, value) = match (template, long_values) {
                (NodeTemplate::PrintString, false) => (
                    "blueprint.text",
                    SemanticValue::Text("changed small Print text".into()),
                ),
                (NodeTemplate::FormatText, _) => (
                    "blueprint.title",
                    SemanticValue::Text("Format with eight arguments".into()),
                ),
                _ => ("blueprint.enabled", SemanticValue::Bool(false)),
            };
            let request = SemanticActionRequest {
                request_id: ids.generate(),
                target: node_semantic_ref(asset.into_raw(), target, id),
                operation: name("blueprint.property_set"),
                arguments: BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text(field.into()),
                    ),
                    (name("blueprint.property_value"), value),
                ]),
                expected_revision: Some(0),
                dry_run: false,
            };
            let wire = json_len(&request) as u64;
            let upper = prepare_upper(state, &request, wire).unwrap();
            let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();

            let next = body.transition(&prepared.delta, false).unwrap();
            let after_state = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let after_image = after_state
                .node_tables
                .get(&graph_id)
                .unwrap()
                .get(&id)
                .unwrap();
            let after_editor = after_state.editor(after_image);
            let mut after = BlueprintSemanticAdapter::new_for_graph(
                asset.into_raw(),
                target,
                1,
                &after_editor,
                registry,
            )
            .node_family_snapshot(id)
            .unwrap();
            for row in &mut after.nodes {
                behavior::normalize_graph_node(row);
            }
            let hypothetical_forward =
                cell_semantics::diff_complete_snapshots(&before, &after).unwrap();
            let hypothetical_reverse =
                cell_semantics::diff_complete_snapshots(&after, &before).unwrap();
            let family_wire = json_len(&hypothetical_forward) + json_len(&hypothetical_reverse);
            let fallback = prepared.delta.get("topology").is_some();
            println!(
                "FAMILY_PATH {template:?} long_values={long_values} field={field} node_compact={} hypothetical_family_pair_wire={family_wire} full_topology={fallback}",
                json_len(image.node.as_ref())
            );
            if template == NodeTemplate::PrintString && long_values {
                assert!(
                    json_len(image.node.as_ref()) <= MAX_DELTA_BYTES / 4,
                    "not the large-node admission branch"
                );
                assert!(
                    family_wire > MAX_DIFF_BYTES,
                    "long Print enabled exceeds the unchanged paired-Diff budget"
                );
                assert!(
                    fallback,
                    "existing legal bounded fallback must remain available"
                );
            } else {
                assert!(!fallback, "small fixed local property path {template:?}");
            }
            let before_native = native(&before, false).unwrap();
            let after_native = native(&after, false).unwrap();
            let current_bound = cost(state, (graph_id, id)).unwrap().2;
            let candidate_bound = current_bound + 2 * native(&request, true).unwrap();
            let pair = native(&prepared.diff, false).unwrap()
                + native(&prepared.reverse_diff, false).unwrap();
            let shell = cell_project::project_domain_delta_shell_upper_bound(
                "cell.blueprint",
                PROGRAM_SCHEMA,
                4096,
            )
            .unwrap();
            let profile = state
                .base
                .create_profiles
                .get(registry.definition(template).kind.as_str())
                .unwrap();
            println!(
                "FAMILY_SHAPE {template:?} raw_default={} normalized_default={} current={} after={} current_bound={} candidate_bound={} paired_diff_native_bound={} prepare_resident={} prepare_stage={} core_shell_upper={}",
                profile.raw_family,
                profile.family,
                before_native,
                after_native,
                current_bound,
                candidate_bound,
                pair,
                upper.resident_bytes,
                upper.staged_bytes,
                shell
            );
            assert!(current_bound >= before_native);
            assert!(candidate_bound >= after_native);
            assert!(
                upper.resident_bytes >= 2 * (before_native + after_native) + shell,
                "four retained before/after copies"
            );
            assert!(
                upper.staged_bytes >= 3 * (before_native + after_native) + shell,
                "two snapshots plus four returned copies"
            );
            assert!(
                upper.resident_bytes >= pair + shell,
                "paired diff plus independently owned Core shell bound"
            );
        }
    }
    #[test]
    fn scanner_reserves_before_parsing_and_rejects_excessive_depth() {
        struct Deny(usize);
        impl cell_project::ProjectDomainPreparationBudget for Deny {
            fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
                self.0 += 1;
                Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "deny scanner",
                ))
            }
        }
        let mut denied = Deny(0);
        let error = opening_upper(b"not JSON", &mut denied).unwrap_err();
        assert_eq!(denied.0, 1);
        assert!(error.message.contains("deny scanner"));
        let nested = format!("{}0{}", "[".repeat(129), "]".repeat(129));
        assert!(opening_bound_after_reservation(nested.as_bytes()).is_err());
        let escaped = br#"{"text":"\ud83d\ude00\n\"\\","values":[-0.0,1,2]}"#;
        assert!(opening_bound_after_reservation(escaped).is_ok());
    }
}

pub(super) fn registry_native(
    registry: &BlueprintNodeRegistry,
) -> Result<u64, ProjectCommandError> {
    fn text(s: &str) -> Result<u64, ProjectCommandError> {
        (s.len() as u64)
            .checked_mul(2)
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| invalid("registry text bound overflow"))
    }
    fn vector<T>(len: usize) -> Result<u64, ProjectCommandError> {
        (len as u64)
            .checked_mul(std::mem::size_of::<T>() as u64)
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| n.checked_add(512))
            .ok_or_else(|| invalid("registry vector bound overflow"))
    }
    let mut bytes = sum(&[
        std::mem::size_of::<BlueprintNodeRegistry>() as u64,
        vector::<BlueprintNodeDefinition>(registry.definitions().len())?,
    ])?;
    for definition in registry.definitions() {
        bytes = sum(&[
            bytes,
            text(definition.kind.as_str())?,
            text(&definition.label)?,
            text(&definition.description)?,
            vector::<String>(definition.aliases.len())?,
            vector::<BlueprintPortDefinition>(definition.ports.len())?,
        ])?;
        for alias in &definition.aliases {
            bytes = sum(&[bytes, text(alias)?])?;
        }
        for port in &definition.ports {
            bytes = sum(&[bytes, text(&port.key)?, text(&port.label)?])?;
        }
    }
    Ok(bytes)
}
pub(super) fn profiles_native(
    profiles: &BTreeMap<String, CreateProfile>,
) -> Result<u64, ProjectCommandError> {
    let count = profiles.len() as u64;
    let nodes = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
    let kv = (std::mem::size_of::<String>() + std::mem::size_of::<CreateProfile>()) as u64;
    let mut bytes = nodes
        .checked_mul(kv * 11 + 12 * std::mem::size_of::<usize>() as u64 + 256)
        .ok_or_else(|| invalid("profile map bound overflow"))?;
    for key in profiles.keys() {
        bytes = sum(&[bytes, (key.len() as u64) * 2 + 32])?;
    }
    Ok(bytes)
}

/// Current Program-only producer boundary. This successful check borrows only
/// immutable root metadata and original request fields; no candidate, JSON,
/// snapshot, source lookup or external runtime state is produced or consulted.
pub(crate) fn validate_program_action_source(
    asset: AssetId,
    source: &dyn ProjectDomainWorkingState,
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    let state = source
        .as_any()
        .and_then(|a| a.downcast_ref::<Working>())
        .ok_or_else(|| invalid("persistent Blueprint action requires its owning Program root"))?;
    if !matches!(state.base.document, Document::Program(_))
        || state.schema != PROGRAM_SCHEMA
        || source.schema() != PROGRAM_SCHEMA
    {
        return Err(invalid("persistent Blueprint Program schema differs"));
    }
    if asset != state.base.asset {
        return Err(invalid("persistent Blueprint action owner differs"));
    }
    if request.expected_revision != Some(revision) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "persistent Blueprint author revision differs",
        ));
    }
    if request.dry_run {
        return Err(invalid(
            "dry-run cannot enter the persistent Blueprint reducer",
        ));
    }
    if !matches!(
        request.operation.as_str(),
        "blueprint.node_create"
            | "blueprint.node_move"
            | "blueprint.nodes_move"
            | "blueprint.node_delete"
            | "blueprint.nodes_delete"
            | "blueprint.pin_connect"
            | "blueprint.pin_disconnect"
            | "blueprint.property_set"
    ) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "unsupported persistent Blueprint action",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod float_proof_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn float_four_doors_match_owning_serializers_and_actual_sparse_receipts() {
        for (old, new) in [
            (1., 1.25),
            (0., -0.),
            (-0., 0.),
            (1., 1.),
            (f64::MIN, f64::MAX),
            (f64::MIN_POSITIVE, f64::EPSILON),
        ] {
            let mut ids = SequenceIdGenerator::new(889_000_000);
            let asset: AssetId = ids.generate();
            let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
            let graph = doc.main_graph;
            let definition = doc.attachment.inline_definition_mut().unwrap();
            let definition_id = definition.id;
            let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
            node.title = "escaped \"title\"\n and Unicode 字".into();
            node.property = NodeProperty::Float(old);
            let id = node.id;
            assert_eq!(
                compact_float_node_bytes(&node).unwrap().unwrap().get() as usize,
                json_len(&node)
            );
            let mut non_float = node.clone();
            non_float.template = NodeTemplate::Integer;
            assert!(compact_float_node_bytes(&non_float).unwrap().is_none());
            definition.graphs[0].data.push_node(node, [0., 0.]);
            let body = open_program(asset, &encode_program(&doc).unwrap())
                .unwrap()
                .unwrap();
            let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let request = SemanticActionRequest {
                request_id: ids.generate(),
                target: node_semantic_ref(
                    asset.into_raw(),
                    GraphTarget::Definition {
                        definition: definition_id,
                        graph,
                    },
                    id,
                ),
                operation: name("blueprint.property_set"),
                arguments: BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (name("blueprint.property_value"), SemanticValue::Number(new)),
                ]),
                expected_revision: Some(0),
                dry_run: false,
            };
            let proof = float_local_proof(state, &request).unwrap().unwrap();
            assert!(proof.fits());
            let delta = NodeDelta {
                schema_version: 1,
                asset,
                target: request.target.clone(),
                edit: FieldDelta::Property {
                    before: NodeProperty::Float(old),
                    after: NodeProperty::Float(new),
                },
            };
            assert_eq!(proof.delta as usize, json_len(&delta));
            let record = SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name("behavior.node_property"),
                before: Some(SemanticValue::Text(
                    serde_json::to_string(&NodeProperty::Float(old)).unwrap(),
                )),
                after: Some(SemanticValue::Text(
                    serde_json::to_string(&NodeProperty::Float(new)).unwrap(),
                )),
            };
            let public = SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name("blueprint.value"),
                before: Some(SemanticValue::Number(old)),
                after: Some(SemanticValue::Number(new)),
            };
            let forward = SemanticDiff {
                changes: vec![record, public],
            };
            assert_eq!(proof.pair as usize, 2 * json_len(&forward));
            let noop = serde_json::json!({"property_noop": {"revision": 0, "request": request, "delta": delta}});
            assert_eq!(proof.noop as usize, json_len(&noop));
            FLOAT_CACHE_REFRESHES.with(|count| count.set(0));
            let actual = body.prepare_action(asset, 0, &request).unwrap().unwrap();
            assert_eq!(FLOAT_CACHE_REFRESHES.with(|count| count.get()), 1);
            if old.to_bits() == new.to_bits() {
                assert!(body.is_noop_action(asset, 0, &request, &actual).unwrap());
                assert_eq!(
                    FLOAT_CACHE_REFRESHES.with(|count| count.get()),
                    2,
                    "the exact no-op really executes two new cache counting passes"
                );
                let wire = json_len(&request) as u64;
                let upper = prepare_upper(state, &request, wire).unwrap();
                let one_pass = cache_refresh_work(state, &request, wire).unwrap();
                assert_eq!(one_pass, proof.node + 6 * wire);
                assert_eq!(
                    upper.work_units,
                    upper.staged_bytes + 16 * wire + 2 * one_pass
                );
                let mut changed = request.clone();
                changed
                    .arguments
                    .insert(name("blueprint.property_value"), SemanticValue::Number(2.));
                let changed_upper =
                    prepare_upper(state, &changed, json_len(&changed) as u64).unwrap();
                assert_eq!(upper.staged_bytes, changed_upper.staged_bytes);
                assert_eq!(upper.resident_bytes, changed_upper.resident_bytes);
                println!(
                    "FLOAT_NOOP_CACHE_WORK passes=2 one_pass={one_pass} explicit_cache_work={} stage={} resident={}",
                    2 * one_pass,
                    upper.staged_bytes,
                    upper.resident_bytes
                );
            }
            assert!(actual.delta.get("topology").is_none());
            assert!(json_len(&actual.diff) + json_len(&actual.reverse_diff) <= proof.pair as usize);
            assert!(json_len(&actual.delta) <= proof.delta.max(proof.noop) as usize);
            println!(
                "FLOAT_PROOF old={old:?} new={new:?} node={} delta={} pair={} noop={} actual_pair={}",
                proof.node,
                proof.delta,
                proof.pair,
                proof.noop,
                json_len(&actual.diff) + json_len(&actual.reverse_diff)
            );
            let mut invalid = request.clone();
            invalid.arguments.insert(
                name("blueprint.property_value"),
                SemanticValue::Number(f64::INFINITY),
            );
            assert!(float_local_proof(state, &invalid).unwrap().is_none());
            invalid = request.clone();
            invalid.arguments.insert(
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.title".into()),
            );
            assert!(float_local_proof(state, &invalid).unwrap().is_none());
            invalid = request.clone();
            invalid
                .arguments
                .insert(name("blueprint.extra"), SemanticValue::Bool(true));
            assert!(float_local_proof(state, &invalid).unwrap().is_none());
            invalid = request;
            invalid.expected_revision = None;
            assert!(float_local_proof(state, &invalid).unwrap().is_none());
        }
    }

    #[test]
    fn float_compact_gate_tracks_real_canonical_title_updates_at_boundary() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(890_000_000);
        let asset: AssetId = ids.generate();
        let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        let graph = doc.main_graph;
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let definition_id = definition.id;
        let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
        let id = node.id;
        node.title.clear();
        let fixed = compact_count(&node).unwrap() as usize;
        node.title = "x".repeat(MAX_DELTA_BYTES / 4 - fixed);
        assert_eq!(compact_count(&node).unwrap(), (MAX_DELTA_BYTES / 4) as u64);
        definition.graphs[0].data.push_node(node, [0., 0.]);
        let body = open_program(asset, &encode_program(&doc).unwrap())
            .unwrap()
            .unwrap();
        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(
                asset.into_raw(),
                GraphTarget::Definition {
                    definition: definition_id,
                    graph,
                },
                id,
            ),
            operation: name("blueprint.property_set"),
            arguments: BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.value".into()),
                ),
                (name("blueprint.property_value"), SemanticValue::Number(2.)),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        assert!(float_local_proof(state, &request).unwrap().unwrap().fits());
        let image = state.node_tables.get(&graph).unwrap().get(&id).unwrap();
        let title = NodeDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            edit: FieldDelta::Title {
                before: image.node.title.clone(),
                after: format!("{}x", image.node.title),
            },
        };
        let next = body
            .transition(&serde_json::to_value(&title).unwrap(), false)
            .unwrap();
        let after = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let fee = after.indexes().payload_fee((graph, id)).unwrap();
        assert_eq!(
            fee.float_compact.unwrap().get() as usize,
            MAX_DELTA_BYTES / 4 + 1
        );
        assert!(!float_local_proof(after, &request).unwrap().unwrap().fits());
        let restored = next
            .transition(&serde_json::to_value(&title).unwrap(), true)
            .unwrap();
        let restored = restored
            .as_any()
            .unwrap()
            .downcast_ref::<Working>()
            .unwrap();
        assert_eq!(
            restored.indexes().payload_fee((graph, id)),
            state.indexes().payload_fee((graph, id))
        );
    }

    #[test]
    fn float_proof_checks_each_existing_fallback_door_inclusively() {
        let at = FloatLocalProof {
            node: 16384,
            delta: 65536,
            pair: 131072,
            noop: 65536,
        };
        assert!(at.fits());
        assert!(
            !FloatLocalProof {
                node: at.node + 1,
                ..at
            }
            .fits()
        );
        assert!(
            !FloatLocalProof {
                delta: at.delta + 1,
                ..at
            }
            .fits()
        );
        assert!(
            !FloatLocalProof {
                pair: at.pair + 1,
                ..at
            }
            .fits()
        );
        assert!(
            !FloatLocalProof {
                noop: at.noop + 1,
                ..at
            }
            .fits()
        );
    }
}
