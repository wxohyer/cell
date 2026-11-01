//! Allocation projections for the closed Blueprint author DTOs and persistent
//! collections. These are conservative native allocation bounds, never RSS.
//! No author JSON or SemanticSnapshot is produced by the native visitor.
use super::*;
#[path = "node_budget/common_field_adapter.rs"]
mod common_field_adapter;
#[path = "node_budget/common_field_cost.rs"]
mod common_field_cost;
#[path = "node_budget/creation_profiles.rs"]
pub(super) mod creation_profiles;
pub(super) fn common_fields_fit(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<bool, ProjectCommandError> {
    common_field_adapter::fits(state, request, wire)
}
#[path = "node_budget/json_owning.rs"]
mod json_owning;
#[path = "node_budget/property_growth.rs"]
mod property_growth;
#[path = "node_budget/property_relations.rs"]
mod property_relations;
#[path = "node_budget/property_scope_budget.rs"]
mod property_scope_budget;
use property_scope_budget::{array as fee_array, field as fee_field};
#[path = "node_budget/catalog_cost.rs"]
pub(super) mod catalog_cost;
#[path = "node_budget/domain_environment.rs"]
pub(crate) mod domain_environment;
#[path = "node_budget/type_resolution_cost.rs"]
pub(super) mod type_resolution_cost;
#[path = "node_budget/type_resolution_raw.rs"]
pub(super) mod type_resolution_raw;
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
std::thread_local! { static NODE_RECORD_REFRESHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
pub(super) fn compact_node_bytes(
    node: &NodeData,
) -> Result<std::num::NonZeroU32, ProjectCommandError> {
    #[cfg(test)]
    NODE_RECORD_REFRESHES.with(|count| count.set(count.get() + 1));
    let n = u32::try_from(compact_count(node)?)
        .ok()
        .and_then(std::num::NonZeroU32::new)
        .ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "node compact metric exceeds representable document bound",
            )
        })?;
    Ok(n)
}
// 通用 NodeData codec：字符串最多6L转义；已付native/schema形状的2L和
// 容器槽位乘3覆盖规范化字段、struct sequence/defaults与UUID规范文本。
// 这是计数访客的输出访问上界，不分配该大小的缓冲，也不是RSS。
fn record_metric_work(native_shape: u64) -> Result<u64, ProjectCommandError> {
    native_shape
        .checked_mul(3)
        .ok_or_else(|| invalid("record metric work overflow"))
}
const RECORD_SCALAR_SCRATCH: u64 = 2 * 20 + 32;
// 计数访客不构造JSON树；整数codec可能顺序格式化一个<=20B临时String。
// 未变字段复用所有记录的canonical统计，修改文本最多六倍JSON转义。
fn cache_refresh_work(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<u64, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.node_move" {
        return Ok(0);
    }
    let old = ref_key(&request.target)
        .and_then(|key| state.indexes().node_compact_bytes(key))
        .unwrap_or(0) as u64;
    sum(&[
        old,
        wire.checked_mul(6)
            .ok_or_else(|| invalid("record count work overflow"))?,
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
/// Shared serializers measure the actual typed and owning-JSON layouts while
/// the schema source's original preparation callback has already prepaid the pass.
pub(crate) fn schema_allocation_shapes<T: ?Sized + Serialize>(
    value: &T,
) -> Result<(u64, u64), ProjectCommandError> {
    Ok((native(value, false)?, json_owning::measure(value)?.bytes))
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
    map::<NodeId, super::ordered_members::Slot<NodeId, NodeImage>>(slots)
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
    arrays: u64,
    scalars: u64,
    max_depth: usize,
    wire_connections: u64,
    wire_routes: u64,
    wire_points: u64,
    wire_route_points: u64,
    wire_route_strings: u64,
    wire_route_string_count: u64,
    current_items: u64,
    current_strings: u64,
}
// Current derive decoders accept both named fields and positional structs.
// These are the same owning field positions used by the existing row/signature
// raw scanners and property_scope_budget; collection arrays remain Other.
#[derive(Clone, Copy)]
enum CurrentPlace {
    Program,
    Attachment,
    Source,
    Definition,
    Graphs,
    Graph,
    GraphData,
    Presentation,
    Other,
}
impl CurrentPlace {
    fn field(self, key: u16) -> Self {
        match (self, key) {
            (Self::Program, 256) => Self::Attachment,
            (Self::Attachment, 512) => Self::Source,
            (Self::Source, 1024) => Self::Definition,
            (Self::Definition, 2048) => Self::Graphs,
            (Self::Graph, 4096) => Self::GraphData,
            (Self::GraphData, 8192) => Self::Presentation,
            _ => Self::Other,
        }
    }
    fn position(self, index: u64) -> (Self, bool) {
        if matches!(self, Self::Graphs) {
            return (Self::Graph, false);
        }
        let key = match (self, index) {
            (Self::Program, 2) => 256,
            (Self::Attachment, 1) => 512,
            (Self::Source, 1) => 1024,
            (Self::Definition, 2) => 2048,
            (Self::Definition, 5 | 7) => 128, // events / handlers
            (Self::Graph, 3) => 4096,
            (Self::GraphData, 2) => 8192,
            (Self::Presentation, 1..=3) => 128, // comments / groups / group_pins
            _ => 0,
        };
        (self.field(key), key == 128)
    }
}
// Any owning field addition requires reauditing the positional projection.
const _: fn(BlueprintProgramDocument) = |BlueprintProgramDocument {
                                             schema_id: _,
                                             schema_version: _,
                                             attachment: _,
                                             main_graph: _,
                                         }| {};
const _: fn(BehaviorAttachment<ProjectDomainAssetReference, NoLocalTarget>) =
    |BehaviorAttachment {
         slot_id: _,
         source: _,
         slot: _,
     }| {};
const _: fn(BehaviorSource<ProjectDomainAssetReference>) = |source| match source {
    BehaviorSource::Inline { definition: _ } => {}
    BehaviorSource::Shared {
        resource: _,
        definition: _,
    } => {}
};
const _: fn(blueprint_definition::GraphDefinition) =
    |blueprint_definition::GraphDefinition {
         locals: _,
         id: _,
         name: _,
         data: _,
     }| {};
const _: fn(GraphData) = |GraphData {
                              nodes: _,
                              connections: _,
                              presentation: _,
                          }| {};
const _: fn(blueprint_definition::GraphPresentation) =
    |blueprint_definition::GraphPresentation {
         nodes: _,
         comments: _,
         groups: _,
         group_pins: _,
         routes: _,
     }| {};
const _: fn(BlueprintDefinition) = |BlueprintDefinition {
                                        types: _,
                                        id: _,
                                        graphs: _,
                                        main_event_graph: _,
                                        variables: _,
                                        events: _,
                                        interfaces: _,
                                        handlers: _,
                                        bindings: _,
                                        imports: _,
                                        library_imports: _,
                                    }| {};

struct Seed<'a> {
    shape: &'a mut Shape,
    depth: usize,
    array_item: bool,
    points_array: bool,
    current_members: bool,
    place: CurrentPlace,
}
struct ShapeKey<'a>(&'a mut Shape);
impl<'de> DeserializeSeed<'de> for ShapeKey<'_> {
    type Value = u16;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<u16, D::Error> {
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for ShapeKey<'_> {
    type Value = u16;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON object key")
    }
    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<u16, E> {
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
            "comments" | "groups" | "group_pins" | "events" | "handlers" => 128,
            "attachment" => 256,
            "source" => 512,
            "definition" => 1024,
            "graphs" => 2048,
            "data" => 4096,
            "presentation" => 8192,
            _ => 0,
        })
    }
}
impl<'de> DeserializeSeed<'de> for Seed<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        self.shape.max_depth = self.shape.max_depth.max(self.depth);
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
        self.shape.scalars += 1;
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        self.shape.scalars += 1;
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        self.shape.scalars += 1;
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        self.shape.scalars += 1;
        if self.array_item {
            self.shape.item_inline += 8;
        }
        Ok(())
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        self.shape.scalars += 1;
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
        if self.current_members {
            self.shape.current_strings = self
                .shape
                .current_strings
                .checked_add(s.len() as u64)
                .ok_or_else(|| E::custom("current member strings overflow"))?;
        }
        self.shape.strings = self
            .shape
            .strings
            .checked_add(s.len() as u64)
            .ok_or_else(|| E::custom("string byte overflow"))?;
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        self.shape.arrays += 1;
        if self.current_members {
            // A struct sequence owns the same header/fields as a map. Count its
            // container too, including empty parameter/member Vecs.
            self.shape.current_items =
                self.shape.current_items.checked_add(1).ok_or_else(|| {
                    serde::de::Error::custom("current sequence container overflow")
                })?;
        }
        let mut count = 0u64;
        while seq
            .next_element_seed(Seed {
                shape: self.shape,
                depth: self.depth + 1,
                array_item: true,
                points_array: false,
                current_members: self.current_members || self.place.position(count).1,
                place: self.place.position(count).0,
            })?
            .is_some()
        {
            self.shape.items += 1;
            if self.current_members {
                self.shape.current_items =
                    self.shape.current_items.checked_add(1).ok_or_else(|| {
                        serde::de::Error::custom("current sequence count overflow")
                    })?;
            }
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
        let mut fields = 0u16;
        if self.current_members {
            self.shape.current_items = self
                .shape
                .current_items
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("current map count overflow"))?;
        }
        while let Some(key) = map.next_key_seed(ShapeKey(self.shape))? {
            fields |= key;
            self.shape.entries += 1;
            if self.current_members {
                self.shape.current_items = self
                    .shape
                    .current_items
                    .checked_add(1)
                    .ok_or_else(|| serde::de::Error::custom("current map entries overflow"))?;
            }
            map.next_value_seed(Seed {
                shape: self.shape,
                depth: self.depth + 1,
                array_item: false,
                points_array: key == 64,
                current_members: self.current_members || key == 128,
                place: self.place.field(key),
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
/// Conservative canonical output for this closed Program DTO grammar. The
/// borrowed scanner is prepaid by the owning job. No Value, typed document or
/// author snapshot is built to discover this output ceiling.
pub(crate) fn canonical_upper(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    environment: &domain_environment::PreparedEnvironment,
) -> Result<usize, ProjectCommandError> {
    if bytes.len() > MAX_BODY_BYTES {
        return Err(invalid("Blueprint canonical input exceeds body budget"));
    }
    let len = bytes.len() as u64;
    budget.reserve(
        len.checked_mul(4)
            .ok_or_else(|| invalid("canonical scan work overflow"))?,
        len.checked_mul(2)
            .and_then(|n| n.checked_add(8192))
            .ok_or_else(|| invalid("canonical scan scratch overflow"))?,
        0,
    )?;
    let mut shape = Shape::default();
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    Seed {
        shape: &mut shape,
        depth: 0,
        array_item: false,
        points_array: false,
        current_members: false,
        place: CurrentPlace::Program,
    }
    .deserialize(&mut decoder)
    .map_err(|e| invalid(e.to_string()))?;
    decoder.end().map_err(|e| invalid(e.to_string()))?;
    drop(decoder);
    let rows = crate::node_row_raw::scan_node_row_shapes(
        bytes,
        crate::node_row_raw::RowRawRoot::Program,
        environment.record_schemas(),
        crate::action_schema_source::current_source(
            crate::action_schema_source::ActionSchemaFlavor::Behavior,
        )
        .identity,
        |c| budget.reserve(c.work_units, c.staged_bytes, c.resident_bytes),
    )
    .map_err(super::node_projection_metrics::row_error)?;
    let mul = |a: u64, b: u64| {
        a.checked_mul(b)
            .ok_or_else(|| invalid("canonical structural multiplication overflow"))
    };
    let containers = sum(&[shape.objects, shape.arrays])?;
    // JSON syntax, not native allocations, bounds a canonical byte stream.
    // Existing field names are already included in decoded string bytes.
    let key = |name: &str| -> Result<u64, ProjectCommandError> { compact_count(name) };
    let empty_fields = |names: &[&str]| -> Result<u64, ProjectCommandError> {
        names
            .iter()
            .try_fold(0u64, |total, name| sum(&[total, key(name)?, 4])) // colon, []/{}, comma
    };
    let definition_defaults =
        empty_fields(&["variables", "events", "interfaces", "handlers", "bindings"])?;
    let presentation_defaults = sum(&[
        key("presentation")?,
        4,
        empty_fields(&["nodes", "comments", "groups", "group_pins", "routes"])?,
        2,
    ])?;
    let slot_defaults = empty_fields(&["initial_values"])?;
    let interface_defaults = sum(&[
        key("purity")?,
        compact_count(&blueprint_definition::FunctionPurity::default())?,
        2,
        key("visibility")?,
        compact_count(&blueprint_definition::InterfaceVisibility::default())?,
        2,
    ])?;
    let package_default = sum(&[key("package_source")?, 6])?; // colon, null, comma
    let default_bytes = sum(&[
        definition_defaults,
        presentation_defaults,
        slot_defaults,
        interface_defaults,
        package_default,
    ])?;
    // Node and NodeProperty sequence/default expansion comes from their actual
    // prepared RowSchemaPlan. Metadata struct sequences add at most one field
    // name per original array item. This closed schema key bound also covers
    // their punctuation; strict-map library/type DTOs cannot use sequence keys.
    let sequence_key = key("required_library_types")? + 1;
    let compact = sum(&[
        mul(shape.strings, 6)?,
        mul(shape.string_count, 2)?,
        mul(shape.scalars, 24)?,
        mul(shape.entries, 2)?,
        shape.items,
        mul(containers, 2)?,
        mul(shape.items, sequence_key)?,
        mul(containers, default_bytes)?,
        rows.record_canonical,
    ])?;
    // Default blocks above contain 15 new fields and 12 empty containers in
    // total. Charging their complete union to each source container also
    // covers the two row-owned override maps without duplicating their bytes.
    let added_fields = mul(containers, (5 + 1 + 5 + 1 + 2 + 1) as u64)?;
    let added_containers = mul(containers, (5 + 1 + 5 + 1) as u64)?;
    let lines = sum(&[
        shape.entries,
        shape.items,
        mul(containers, 2)?,
        added_fields,
        mul(added_containers, 2)?,
    ])?;
    let indent = mul(shape.max_depth as u64 + 2, 2)?;
    let pretty = sum(&[
        compact,
        mul(lines, indent + 1)?,
        shape.entries,
        shape.items,
        added_fields,
    ])?;
    let result = usize::try_from(pretty).map_err(|_| invalid("canonical output width overflow"))?;
    if result > MAX_BODY_BYTES {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "canonical Blueprint structural output exceeds body budget",
        ));
    }
    Ok(result)
}
pub(crate) fn opening_upper(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    environment: &domain_environment::PreparedEnvironment,
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    environment.require_record_construction_plan()?;
    let len = bytes.len() as u64;
    if bytes.len() > MAX_BODY_BYTES {
        return Err(invalid("Blueprint open body budget"));
    }
    // The scanner borrows strings; only serde_json's escape scratch can allocate.
    // Reserve its worst raw-size growth BEFORE entering the parser.
    budget.reserve(
        len.checked_mul(4)
            .ok_or_else(|| invalid("scanner work overflow"))?,
        len.checked_mul(2)
            .and_then(|n| n.checked_add(8192))
            .ok_or_else(|| invalid("scanner allocation overflow"))?,
        0,
    )?;
    opening_analysis(bytes, environment, |charge| {
        budget.reserve(charge.work_units, charge.staged_bytes, 0)
    })
    .map(|analysis| analysis.0)
}
pub(super) fn opening_bound_after_reservation(
    bytes: &[u8],
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let environment = domain_environment::PreparedEnvironment::utility_only()?;
    opening_analysis(bytes, &environment, |_| Ok(())).map(|analysis| analysis.0)
}
pub(super) fn opening_analysis(
    bytes: &[u8],
    environment: &domain_environment::PreparedEnvironment,
    mut reserve: impl FnMut(blueprint::CatalogPreparationCost) -> Result<(), ProjectCommandError>,
) -> Result<
    (
        cell_project::ProjectDomainWorkingStateOpenUpperBound,
        type_resolution_cost::TypeResolutionMetrics,
        crate::action_schema_source::SchemaPreparationCost,
    ),
    ProjectCommandError,
> {
    let len = bytes.len() as u64;
    let mut shape = Shape::default();
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    Seed {
        shape: &mut shape,
        depth: 0,
        array_item: false,
        points_array: false,
        current_members: false,
        place: CurrentPlace::Program,
    }
    .deserialize(&mut decoder)
    .map_err(|e| invalid(e.to_string()))?;
    decoder.end().map_err(|e| invalid(e.to_string()))?;
    drop(decoder);
    // Inspect the source path before decode_program can validate/digest a
    // nominal import. No DTO, Value, canonical buffer or type clone is built.
    reserve(blueprint::CatalogPreparationCost {
        work_units: len
            .checked_mul(4)
            .ok_or_else(|| invalid("signature raw scanner work overflow"))?,
        staged_bytes: len
            .checked_mul(2)
            .and_then(|n| n.checked_add(8192))
            .ok_or_else(|| invalid("signature raw scanner scratch overflow"))?,
    })?;
    let signature_counts =
        signature_cache_budget::raw_program_counts_after_scan_reservation(bytes)?;
    let signature_cache =
        signature_cache_budget::cache_upper(signature_counts, environment.signature_sources())?;
    let raw_rows = crate::node_row_raw::scan_node_row_shapes(
        bytes,
        crate::node_row_raw::RowRawRoot::Program,
        environment.record_schemas(),
        crate::action_schema_source::current_source(
            crate::action_schema_source::ActionSchemaFlavor::Behavior,
        )
        .identity,
        |c| {
            reserve(blueprint::CatalogPreparationCost {
                work_units: c.work_units,
                staged_bytes: c.staged_bytes,
            })
        },
    )
    .map_err(super::node_projection_metrics::row_error)?;
    let mut row_credit = crate::node_row_schema_plan::records_upper(raw_rows);
    let lookup = signature_counts.library_lookup_upper(shape.strings)?;
    row_credit.work_units = sum(&[
        row_credit.work_units,
        raw_rows
            .eligibility_lookups
            .checked_mul(lookup.0)
            .ok_or_else(|| invalid("row lookup work overflow"))?,
    ])?;
    row_credit.staged_bytes = sum(&[
        row_credit.staged_bytes,
        raw_rows
            .eligibility_lookups
            .checked_mul(lookup.1)
            .ok_or_else(|| invalid("row lookup scratch overflow"))?,
    ])?;
    let resolution = type_resolution_raw::inspect(bytes, &mut reserve)?
        .for_source_uses(environment.catalog_cost.actual.type_source_occurrences)?;
    // The document decoder and the retained resolved-signature factory each
    // perform one exact source conversion. Their scratch lifetimes are serial.
    let cold_resolution = resolution.scans(2)?;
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
    // Each current NodeData is one member of its nodes sequence, in both map
    // and accepted struct-sequence encodings. Pay the extra inline projection
    // words in the same existing payload map before its cold construction.
    let record_projection_slots = shape
        .items
        .checked_mul((size_of::<node_insert::NodeRecordMetrics>() - size_of::<u64>()) as u64)
        .ok_or_else(|| invalid("node projection opening slots overflow"))?;
    let (current_roots, current_paths) = current_members::opening_upper(
        shape.current_items,
        shape.current_strings,
        raw_rows.records,
    )?;
    let resident = sum(&[
        current_roots,
        record_projection_slots,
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
        environment.retained_upper()?,
        size_of::<Working>() as u64
            + size_of::<Base>() as u64
            + size_of::<BlueprintDefinition>() as u64,
    ])?;
    // 去掉原通用open shell，按实际输入形状预付所有NodeData的compact访客；
    // 不按节点名称或默认样本计数，也不假定规范化后的输出等于raw长度。
    let record_work = record_metric_work(
        resident
            .checked_sub(environment.retained_upper()?)
            .ok_or_else(|| invalid("record source shape underflow"))?,
    )?;
    let path_one = PersistentAuthorMap::<NodeKey, node_insert::NodeRecordMetrics>::default()
        .insert_value_upper()
        .map_err(|_| invalid("record metric path layout"))?;
    let height =
        2 * u64::from(u64::BITS - raw_rows.records.saturating_add(1).max(1).leading_zeros()) + 2;
    let row_paths = raw_rows
        .records
        .checked_mul(height)
        .and_then(|n| n.checked_mul(path_one.staged_shallow_bytes))
        .ok_or_else(|| invalid("record metric paths overflow"))?;
    let wire = wire_state::construction_upper(
        shape.wire_connections,
        shape.wire_routes,
        DefinitionLimits::default().graphs as u64,
        shape.wire_route_points,
        shape.wire_route_strings,
        shape.wire_route_string_count,
    )?;
    let host_signatures = environment
        .catalog_cost
        .signature_conversion_upper(2, shape.items)?;
    let title = profile_storage_upper(environment.registry())?;
    Ok((
        cell_project::ProjectDomainWorkingStateOpenUpperBound {
            work_units: sum(&[
                current_paths,
                record_work,
                row_credit.work_units,
                row_paths,
                signature_cache.work_units,
                host_signatures.work_units,
                cold_resolution.work,
                // Post-open shape/source recheck (4L), typed Value projection (2L)
                // borrowed import identity/arity traversal (L), and ScopeShape heads (L).
                // The open-side enforcement repeats the three borrowed
                // scanners: generic shape (4L), source-resolution (32L),
                // signature semantic counts (4L). No second private credit.
                len.checked_mul(72)
                    .ok_or_else(|| invalid("opening enforcement visitor work overflow"))?,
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
                current_paths,
                RECORD_SCALAR_SCRATCH,
                row_credit.staged_bytes,
                row_paths,
                signature_cache.staged_bytes,
                host_signatures.staged_bytes,
                cold_resolution.stage,
                title.staged_bytes,
                resident,
                wire.staged_bytes,
                len.checked_mul(2)
                    .ok_or_else(|| invalid("open stage overflow"))?,
            ])?,
            resident_bytes: sum(&[
                resident,
                signature_cache.resident_bytes,
                host_signatures.resident_bytes,
                wire.resident_bytes,
                title.resident_bytes,
            ])?,
        },
        resolution,
        row_credit,
    ))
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
}

pub(super) fn library_creation_measure_work(text: usize) -> Result<u64, ProjectCommandError> {
    sum(&[
        (size_of::<NodeData>() + 3 * size_of::<crate::node_row_schema_plan::RawJsonShape>()) as u64
            * 32,
        (text as u64)
            .checked_mul(32)
            .ok_or_else(|| invalid("creation source text overflow"))?,
    ])
}
/// Numeric creation facts from the actual retained callable. No Pin/node body
/// is retained here. The generic owning visitor supplies property/record shape.
#[derive(Clone, Copy)]
pub(super) struct LibraryCreationMetrics {
    shape: blueprint_definition::SignatureShape,
    row: crate::node_row_schema_plan::RawNodeRowShape,
    node_native: u64,
}
impl LibraryCreationMetrics {
    pub(super) fn from_source(
        import: crate::LibraryImportId,
        spec: &crate::function_library::CallableSpec,
        property: blueprint_definition::LibraryCallProperty,
        shape: blueprint_definition::SignatureShape,
    ) -> Result<Self, ProjectCommandError> {
        let id = NodeId::from_raw(import.into_raw());
        let node = NodeData {
            id,
            template: NodeTemplate::LibraryCall,
            title: spec.name.clone(),
            enabled: true,
            property: NodeProperty::LibraryCall(property),
            format_text_arguments: 1,
            pins: Vec::new(),
            dynamic_pins: Vec::new(),
        };
        let row = crate::node_row_schema_plan::RawNodeRowShape {
            template: node.template,
            title_utf8: spec.name.len() as u64,
            property: schema_raw_shape(&node.property)?,
            record: schema_raw_shape(&node)?,
            dynamic_pins: shape.pins,
            persistent_pins: shape.pins,
            record_sequence: false,
            property_sequence: false,
        };
        Ok(Self {
            shape,
            row,
            node_native: native(&node, true)?,
        })
    }
    pub(super) fn maximum(mut self, rhs: Self) -> Self {
        macro_rules! max_shape {($($f:ident),*)=>{$(self.shape.$f=self.shape.$f.max(rhs.shape.$f);)*};}
        max_shape!(inputs, outputs, id_bytes, label_bytes, generated_work);
        self.shape.pins = self.shape.inputs.saturating_add(self.shape.outputs);
        self.row.title_utf8 = self.row.title_utf8.max(rhs.row.title_utf8);
        fn maximum(
            a: &mut crate::node_row_schema_plan::RawJsonShape,
            b: crate::node_row_schema_plan::RawJsonShape,
        ) {
            macro_rules! max {($($f:ident),*)=>{$(a.$f=a.$f.max(b.$f);)*};}
            max!(
                decoded_string_bytes,
                strings,
                scalars,
                values,
                entries,
                items,
                containers
            );
        }
        maximum(&mut self.row.property, rhs.row.property);
        maximum(&mut self.row.record, rhs.row.record);
        self.row.dynamic_pins = self.shape.pins;
        self.row.persistent_pins = self.shape.pins;
        self.node_native = self.node_native.max(rhs.node_native);
        self
    }
}
/// Upper structure from the same allocation-free owning serializer. Scalar and
/// container totals intentionally include all values, so enum tag wrappers and
/// omitted/default fields remain covered without parsing or a JSON allocation.
pub(crate) fn schema_raw_shape<T: ?Sized + Serialize>(
    source: &T,
) -> Result<crate::node_row_schema_plan::RawJsonShape, ProjectCommandError> {
    let s = json_owning::measure(source)?;
    Ok(crate::node_row_schema_plan::RawJsonShape {
        decoded_string_bytes: s.string_bytes,
        strings: s.strings,
        scalars: s.values,
        values: sum(&[s.values, s.strings, s.objects])?,
        entries: s.entries,
        items: s.list_elements,
        containers: sum(&[s.values, s.objects])?,
    })
}
fn library_create_profile(
    state: &Working,
) -> Result<
    Option<(
        CreateProfile,
        cell_project::ProjectDomainTypedActionUpperBound,
    )>,
    ProjectCommandError,
> {
    let Some(metric) = state
        .signature_metrics
        .as_ref()
        .and_then(|s| s.library_creation_profile())
    else {
        return Ok(None);
    };
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("creation row environment missing"))?;
    let shape = metric.shape;
    let mut row = metric.row;
    row.record
        .merge(
            environment
                .pin_definition_schema()
                .raw_shape_upper(shape.pins, shape.id_bytes, shape.label_bytes)
                .map_err(invalid)?,
        )
        .map_err(invalid)?;
    // One actual persistent PinId string per signature member; raw collection
    // slots are reflected before folding the unique NodeRow schema.
    row.record.decoded_string_bytes = sum(&[
        row.record.decoded_string_bytes,
        shape
            .pins
            .checked_mul(64)
            .ok_or_else(|| invalid("Pin ID width overflow"))?,
    ])?;
    row.record.strings = sum(&[row.record.strings, shape.pins])?;
    row.record.values = sum(&[row.record.values, shape.pins])?;
    row.record.items = sum(&[row.record.items, shape.pins])?;
    let mut rows = crate::node_row_schema_plan::RawRowAggregate::default();
    environment
        .record_schemas()
        .fold(row, &mut rows, |_| Ok::<_, ProjectCommandError>(()))
        .map_err(super::node_projection_metrics::row_error)?;
    let (node_ref, pin_ref, document_width) = property_growth::context(state)?;
    let pins = environment
        .pin_schema()
        .signature_direction_upper(
            shape.pins,
            shape.inputs,
            shape.outputs,
            shape.id_bytes,
            sum(&[shape.label_bytes, shape.id_bytes])?,
            node_ref,
            pin_ref,
            document_width,
        )
        .map_err(invalid)?;
    let definitions = environment
        .pin_definition_schema()
        .author_upper(shape.pins, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    let node = sum(&[
        metric.node_native,
        definitions,
        shape
            .pins
            .checked_mul((4 * size_of::<BlueprintPinId>() + 128) as u64)
            .ok_or_else(|| invalid("creation Pin allocation overflow"))?,
    ])?;
    let family = sum(&[
        creation_profiles::family_header(
            usize::try_from(shape.pins).map_err(|_| invalid("creation Pin count width"))? + 1,
        )?,
        rows.native,
        pins.native_bytes,
    ])?;
    let source = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("creation source lookup missing"))?;
    let lookup = source.library_lookup_upper(
        usize::try_from(metric.row.property.decoded_string_bytes)
            .map_err(|_| invalid("creation lookup text width"))?,
    )?;
    let cost = cell_project::ProjectDomainTypedActionUpperBound {
        // One owning row metric and the complete node/Pin family projection;
        // paired Diff clones/serialization stay in the existing family/wire item.
        work_units: sum(&[
            rows.measurement_work
                .checked_mul(2)
                .ok_or_else(|| invalid("creation row work overflow"))?,
            rows.materialize_work,
            pins.work_units
                .checked_mul(2)
                .ok_or_else(|| invalid("creation Pin row work overflow"))?,
            lookup
                .0
                .checked_mul(8)
                .ok_or_else(|| invalid("creation lookup work overflow"))?,
            shape
                .generated_work
                .checked_mul(4)
                .ok_or_else(|| invalid("creation signature work overflow"))?,
        ])?,
        staged_bytes: sum(&[
            rows.measurement_stage
                .checked_mul(2)
                .ok_or_else(|| invalid("creation row scratch overflow"))?,
            rows.materialize_stage,
            pins.temporary_bytes
                .checked_mul(2)
                .ok_or_else(|| invalid("creation Pin scratch overflow"))?,
        ])?,
        resident_bytes: 0,
    };
    Ok(Some((
        CreateProfile {
            node,
            family,
            #[cfg(test)]
            raw_family: family,
            node_row: rows.native.max(rows.compact),
            pin_row: pins.native_bytes.max(pins.compact_bytes),
            pins: usize::try_from(shape.pins).map_err(|_| invalid("creation Pin width"))?,
            wire: sum(&[rows.record_canonical, 256])?,
        },
        cost,
    )))
}

/// Program-only profile owner. The Base field becomes one nullable Box word
/// rather than a BTreeMap header: non-Program roots have no extra allocation or
/// header growth. There remains one existing profile map, not a second index.
#[derive(Default)]
pub(super) struct CreateProfiles(Option<Box<ProgramProfiles>>);
struct ProgramProfiles {
    profiles: Arc<BTreeMap<String, CreateProfile>>,
    resolution: type_resolution_cost::TypeResolutionMetrics,
    scope: property_scope_budget::ScopeShape,
}
impl std::ops::Deref for CreateProfiles {
    type Target = BTreeMap<String, CreateProfile>;
    fn deref(&self) -> &Self::Target {
        static EMPTY: BTreeMap<String, CreateProfile> = BTreeMap::new();
        self.0
            .as_ref()
            .map_or(&EMPTY, |profiles| &profiles.profiles)
    }
}
const _: () = {
    assert!(size_of::<CreateProfiles>() == size_of::<usize>());
    assert!(size_of::<CreateProfiles>() <= size_of::<BTreeMap<String, CreateProfile>>());
    assert!(
        std::mem::align_of::<CreateProfiles>()
            <= std::mem::align_of::<BTreeMap<String, CreateProfile>>()
    );
    assert!(size_of::<type_resolution_cost::TypeResolutionMetrics>() == 5 * size_of::<u64>());
    let fields = size_of::<Arc<BTreeMap<String, CreateProfile>>>()
        + size_of::<type_resolution_cost::TypeResolutionMetrics>()
        + size_of::<property_scope_budget::ScopeShape>();
    assert!(size_of::<property_scope_budget::ScopeShape>() == 4 * size_of::<u64>());
    let alignment = std::mem::align_of::<ProgramProfiles>();
    assert!(size_of::<ProgramProfiles>() == fields.div_ceil(alignment) * alignment);
};
fn program_profiles_shallow() -> Result<u64, ProjectCommandError> {
    size_of::<ProgramProfiles>()
        .checked_add(std::mem::align_of::<ProgramProfiles>() - 1)
        .and_then(|n| n.checked_add(64))
        .map(|n| n as u64)
        .ok_or_else(|| invalid("Program profile Box bound overflow"))
}
fn signature_bounds_work() -> u64 {
    2 * DefinitionLimits::default().declarations as u64 * 32
}
// Actual creation profile storage, measured from the prepared declaration
// provider. Construction traversal is prepaid by the projection schema source.
fn profile_storage_upper(
    _registry: &BlueprintNodeRegistry,
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let bytes = program_profiles_shallow()?;
    Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
        work_units: bytes,
        staged_bytes: bytes,
        resident_bytes: bytes,
    })
}
pub(super) fn create_profiles(
    asset: AssetId,
    definition: &BlueprintDefinition,
    environment: &domain_environment::PreparedEnvironment,
    resolution: type_resolution_cost::TypeResolutionMetrics,
) -> Result<CreateProfiles, ProjectCommandError> {
    let profiles = environment.creation_profiles();
    Ok(CreateProfiles(Some(Box::new(ProgramProfiles {
        profiles,
        resolution,
        scope: property_scope_budget::ScopeShape::build(definition)?,
    }))))
}
// Fee lookup only. This nonallocating parser does NOT authorize an identity;
// the owning reducer later validates the complete Ref including owner/Definition.
pub(super) fn fee_id(value: &str, prefix: &str) -> Option<cell_id::CellId> {
    value.strip_prefix(prefix)?.parse().ok()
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
    cost_key(fee_field(fee_field(value, "identity", 1)?, "path", 2)?.as_str()?)
}
fn ref_key(reference: &SemanticRef) -> Option<NodeKey> {
    if let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &reference.identity {
        cost_key(path.as_str())
    } else {
        None
    }
}
fn cost(state: &Working, key: NodeKey) -> Option<(u64, usize, u64)> {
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
    ))
}
// Explicit new costs; no exemplar or JSON scan before reservation.
fn property_birth_upper(
    state: &Working,
    wire: u64,
    fresh: u64,
    passes: u64,
    old_pins: usize,
    edges: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("Program catalog environment missing"))?;
    let host = environment.catalog_cost.full_property(passes)?;
    let relations = property_relations::upper(edges, passes)?;
    let pin_snapshots = property_growth::snapshots(state, None, wire, passes)?;
    let resolution = state.base.create_profiles.0.as_ref().map_or(
        Ok(type_resolution_cost::TypeResolutionMetrics::default()),
        |p| {
            p.resolution.scans(
                passes
                    .checked_mul(14)
                    .ok_or_else(|| invalid("nominal conversion count overflow"))?,
            )
        },
    )?;
    let map = (11 * (size_of::<String>() + size_of::<serde_json::Value>())
        + 12 * size_of::<usize>()
        + 256) as u64;
    let mut envelope = sum(&[
        size_of::<property_topology::PropertyTopologyDelta>() as u64,
        map.checked_mul(3)
            .ok_or_else(|| invalid("property birth map overflow"))?,
    ])?;
    for len in [
        "property_topology".len(),
        "birth".len(),
        "command_id".len(),
        "source_cursor".len(),
        "session".len(),
        "seq".len(),
        cell_project::ProjectCommandId::PREFIX.len() + 1 + 36,
        cell_project::ProjectEditSessionId::PREFIX.len() + 1 + 36,
    ] {
        envelope = sum(&[envelope, 2 * len as u64 + 32])?;
    }
    // str equality reads both strings only when their lengths match. The old
    // attachment compact record is bounded by the source canonical Program size
    // in forward evaluation; the additional 2*wire below covers reverse payloads.
    let record = (state.encoded_upper_bound as u64)
        .checked_mul(2)
        .ok_or_else(|| invalid("property record compare work overflow"))?;
    let derivation = fresh
        .checked_mul(2048)
        .ok_or_else(|| invalid("property Pin hash work overflow"))?;
    // Four fresh validators plus two confirmed typed membership sets in
    // prepare; decode/persistent/apply validators plus one typed set in replay.
    let builds = if passes == 2 { 6u64 } else { 4u64 };
    let count = old_pins as u64;
    let nodes = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
    let set_native = nodes
        .checked_mul((11 * size_of::<BlueprintPinId>() + 12 * size_of::<usize>() + 256) as u64)
        .ok_or_else(|| invalid("property BTreeSet layout overflow"))?;
    let scratch = count
        .checked_mul(2 * size_of::<BlueprintPinId>() as u64)
        .and_then(|n| n.checked_add(64))
        .ok_or_else(|| invalid("property set collection scratch overflow"))?;
    let set_stage = sum(&[
        set_native
            .checked_mul(2)
            .ok_or_else(|| invalid("property live sets overflow"))?,
        scratch,
    ])?;
    let levels = u64::from(usize::BITS - old_pins.max(1).leading_zeros());
    let set_work = sum(&[
        count
            .checked_mul(levels)
            .and_then(|n| n.checked_mul(128))
            .ok_or_else(|| invalid("property set comparison overflow"))?,
        set_native,
        scratch,
    ])?
    .checked_mul(builds)
    .ok_or_else(|| invalid("property set visits overflow"))?;
    // Reverse replay's before comes from the frozen payload, which can exceed
    // current encoded size on hostile input. Its bytes are bounded by wire.
    let work = sum(&[
        record,
        derivation,
        16384,
        wire.checked_mul(2)
            .ok_or_else(|| invalid("property birth record wire overflow"))?,
    ])?
    .checked_mul(passes)
    .and_then(|n| n.checked_add(set_work))
    .ok_or_else(|| invalid("property birth passes overflow"))?;
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[
            work,
            host.work_units,
            resolution.work,
            relations.work_units,
            pin_snapshots.work_units,
        ])?,
        // Per-Pin keys are released before the next Pin. Four envelopes cover
        // Value/typed/candidate/returned forms; 4KiB covers key realloc growth,
        // strict-ID scratch and two canonical attachment Ref lookup temporaries.
        staged_bytes: sum(&[
            host.staged_bytes,
            pin_snapshots.staged_bytes,
            resolution.stage,
            relations.staged_bytes,
            set_stage,
            envelope
                .checked_mul(4)
                .ok_or_else(|| invalid("property birth stage overflow"))?,
            4096,
        ])?,
        resident_bytes: envelope
            .checked_mul(2)
            .and_then(|n| n.checked_add(relations.resident_bytes))
            .ok_or_else(|| invalid("property birth resident overflow"))?,
    })
}
fn property_signature_upper(
    state: &Working,
    request: &SemanticActionRequest,
) -> Result<blueprint_definition::SignatureShape, ProjectCommandError> {
    let Some(key) = ref_key(&request.target) else {
        return Ok(Default::default());
    };
    let Some(image) = state.node_tables.get(&key.0).and_then(|m| m.get(&key.1)) else {
        return Ok(Default::default());
    };
    let SemanticValue::Text(property) =
        crate::project_adapter::argument(request, "blueprint.property_name")?
    else {
        return Err(invalid("property name must be text"));
    };
    let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
    let projected =
        crate::author_signature::project_signature_property(&image.node, property, value)?;
    if matches!(
        projected,
        crate::author_signature::ProjectedSignatureProperty::BorrowedUnchanged(_)
    ) {
        return Ok(Default::default());
    }
    let cache = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("signature source cache missing"))?;
    if !cache.matches_base(&state.base) {
        return Err(invalid("signature cache source differs"));
    }
    cache
        .shape(
            key.0,
            projected.view(blueprint_definition::SignatureNodeView::from(
                image.node.as_ref(),
            )),
        )
        .map_err(|e| invalid(e.to_string()))
}
fn raw_property_name(request: &serde_json::Value) -> Option<&str> {
    fee_field(
        fee_field(request, "arguments", 3)?.get("blueprint.property_name")?,
        "value",
        1,
    )?
    .as_str()
}
fn property_signature_value(
    state: &Working,
    request: &serde_json::Value,
    image: &serde_json::Value,
) -> Result<blueprint_definition::SignatureShape, ProjectCommandError> {
    let Some(property) = raw_property_name(request) else {
        return Ok(Default::default());
    };
    let value = fee_field(request, "arguments", 3)
        .and_then(|a| a.get("blueprint.property_value"))
        .ok_or_else(|| invalid("property value missing"))?;
    let Some(before) = property_before_node_value(request, image) else {
        return Ok(Default::default());
    };
    let key = fee_field(request, "target", 1)
        .and_then(value_key)
        .ok_or_else(|| invalid("property target missing"))?;
    let cache = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("signature source cache missing"))?;
    if !cache.matches_base(&state.base) {
        return Err(invalid("signature cache source differs"));
    }
    crate::author_signature::with_wire_signature_projection(before, property, value, |node| {
        cache.shape(key.0, node).map_err(|e| invalid(e.to_string()))
    })
    .map(|shape| shape.unwrap_or_default())
}
fn property_before_node_value<'a>(
    request: &serde_json::Value,
    image: &'a serde_json::Value,
) -> Option<&'a serde_json::Value> {
    let key = fee_field(request, "target", 1).and_then(value_key)?;
    property_scope_budget::graph_nodes(&image["before"]["data"])
        .iter()
        .find(|node| {
            fee_field(node, "id", 0)
                .and_then(serde_json::Value::as_str)
                .and_then(|id| fee_id(id, "bpnode:"))
                .map(NodeId::from_raw)
                == Some(key.1)
        })
}
fn property_old_pins_value(request: &serde_json::Value, image: &serde_json::Value) -> usize {
    if let Some(node) = property_before_node_value(request, image) {
        return property_scope_budget::node_pins(node).len();
    }
    // Fee-only canonical UUID lookup failures include accepted simple/braced/URN
    // spellings. They reserve the largest possible frozen target, never zero.
    property_scope_budget::graph_nodes(&image["before"]["data"])
        .iter()
        .map(|node| property_scope_budget::node_pins(node).len())
        .max()
        .unwrap_or(0)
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
    let whole = delta.get("topology").is_some() || delta.get("property_topology").is_some();
    let image_source = delta.get("property_topology").unwrap_or(delta);
    let signature_shape = if delta.get("property_topology").is_some() {
        property_signature_value(state, &image_source["request"], image_source)?
    } else {
        Default::default()
    };
    let before_pin_snapshots = if delta.get("property_topology").is_some() {
        Some(property_growth::snapshots(
            state,
            Some(image_source),
            wire,
            1,
        )?)
    } else {
        None
    };
    let birth = if delta.get("property_topology").is_some() {
        Some(property_birth_upper(
            state,
            wire,
            signature_shape.pins,
            1,
            property_old_pins_value(&image_source["request"], image_source),
            property_relations::edges(state, Some(delta))?,
        )?)
    } else {
        None
    };
    let growth_detail = if delta.get("property_topology").is_some() {
        Some(property_growth::upper(state, signature_shape)?)
    } else {
        None
    };
    let growth = growth_detail.map(|upper| upper.bound()).transpose()?;
    let scope = if delta.get("property_topology").is_some() {
        Some(property_scope_budget::upper_transition(delta)?)
    } else {
        None
    };
    // Core has prepaid the wire scan before this O(kDelta), borrowed visitor.
    // JSON Value clone and the parsed owned DTO can coexist; retain both bounds.
    let temporary = native(delta, true)?
        .checked_mul(2)
        .ok_or_else(|| invalid("delta native clone bound overflow"))?;
    let library_insert = delta
        .get("node_insert")
        .and_then(|v| v.get("request"))
        .and_then(|v| v.get("operation"))
        .and_then(serde_json::Value::as_str)
        == Some("blueprint.library_call_create");
    let library_replay = if library_insert {
        library_create_profile(state)?.map(|(_, cost)| cost)
    } else {
        None
    };
    let library_source = if library_insert {
        sum(&[
            state
                .signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("replay creation source missing"))?
                .library_creation_source_native(),
            wire.checked_mul(8)
                .ok_or_else(|| invalid("replay request source overflow"))?,
        ])?
    } else {
        0
    };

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
    } else if whole {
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
                .map_or(0, |(_, pins, _)| pins);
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
        let existing_pins = current.map_or(0, |(_, pins, _)| pins);
        let payload = current.map_or(0, |(payload, _, _)| payload);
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
    } else if whole {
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
    let allocation = sum(&[
        allocation,
        candidate_payload,
        member_payload,
        birth.as_ref().map_or(0, |u| u.resident_bytes),
        growth.as_ref().map_or(0, |u| u.resident_bytes),
    ])?;
    // Remaining full-topology producers rebuild typed wire indexes. Reserve
    // their actual construction separately from the old whole-author DTO cost.
    let rebuilt = if whole {
        let mut edges = 0usize;
        let mut routes = 0usize;
        let mut points = 0usize;
        let mut names = 0usize;
        for side in ["before", "after"] {
            if let Some(data) = image_source.get(side).and_then(|v| v.get("data")) {
                edges = edges
                    .checked_add(property_scope_budget::graph_connections(data).len())
                    .ok_or_else(|| invalid("topology edge count overflow"))?;
                if let Some(table) = fee_field(data, "presentation", 2)
                    .and_then(|p| fee_field(p, "routes", 4))
                    .and_then(serde_json::Value::as_object)
                {
                    routes = routes
                        .checked_add(table.len())
                        .ok_or_else(|| invalid("topology route count overflow"))?;
                    for route in table.values() {
                        points = points
                            .checked_add(
                                fee_field(route, "points", 2)
                                    .and_then(serde_json::Value::as_array)
                                    .map_or(0, Vec::len),
                            )
                            .ok_or_else(|| invalid("topology point count overflow"))?;
                        names = names
                            .checked_add(
                                fee_field(route, "name", 3)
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
    let title = if whole {
        Some(profile_storage_upper(&state.base.registry)?)
    } else {
        None
    };
    let allocation = sum(&[
        allocation,
        rebuilt.as_ref().map_or(0, |u| u.resident_bytes),
        title.as_ref().map_or(0, |u| u.resident_bytes),
    ])?;
    let total = sum(&[
        library_replay.as_ref().map_or(0, |c| c.staged_bytes),
        library_source,
        before_pin_snapshots.as_ref().map_or(0, |u| u.staged_bytes),
        scope.as_ref().map_or(0, |u| u.staged_bytes),
        birth.as_ref().map_or(0, |u| u.staged_bytes),
        growth.as_ref().map_or(0, |u| u.staged_bytes),
        title.as_ref().map_or(0, |u| u.staged_bytes),
        allocation,
        temporary,
        4096,
        rebuilt.as_ref().map_or(0, |u| u.staged_bytes),
    ])?;
    let cache_work = if whole {
        sum(&[
            record_metric_work(sum(&[state.retained_native, temporary])?)?,
            (state.encoded_upper_bound as u64)
                .checked_add(wire)
                .and_then(|n| n.checked_mul(14))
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
            .and_then(|key| state.indexes().node_compact_bytes(key))
            .unwrap_or(0) as u64;
        sum(&[
            old,
            wire.checked_mul(6)
                .ok_or_else(|| invalid("field count work overflow"))?,
        ])?
    };
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[
            library_replay.as_ref().map_or(0, |c| c.work_units),
            library_source
                .checked_mul(8)
                .ok_or_else(|| invalid("replay creation source work overflow"))?,
            before_pin_snapshots.as_ref().map_or(0, |u| u.work_units),
            scope.as_ref().map_or(0, |u| u.work_units),
            birth.as_ref().map_or(0, |u| u.work_units),
            growth.as_ref().map_or(0, |u| u.work_units),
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
    if let Some(upper) = common_field_adapter::upper(state, request, wire)? {
        return Ok(upper);
    }
    let request_native = match common_field_cost::request_native(request)? {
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
    let library = request.operation.as_str() == "blueprint.library_call_create";
    let actual_library_profile = if library {
        library_create_profile(state)?
    } else {
        None
    };
    let library_cost = actual_library_profile.as_ref().map(|(_, cost)| *cost);
    let allocation = if request.operation.as_str() == "blueprint.node_create" || library {
        let profile = if library {
            actual_library_profile.as_ref().map(|(profile, _)| profile)
        } else {
            argument("blueprint.node_kind").and_then(|v| {
                if let SemanticValue::Text(k) = v {
                    state.base.create_profiles.get(k)
                } else {
                    None
                }
            })
        };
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
    let can_rebuild = matches!(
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
    let signature_shape = if can_rebuild && request.operation.as_str() == "blueprint.property_set" {
        property_signature_upper(state, request)?
    } else {
        Default::default()
    };
    let birth = if can_rebuild
        && state.schema == PROGRAM_SCHEMA
        && request.operation.as_str() == "blueprint.property_set"
    {
        Some(property_birth_upper(
            state,
            wire,
            signature_shape.pins,
            2,
            ref_key(&request.target)
                .and_then(|key| {
                    state
                        .node_tables
                        .get(&key.0)
                        .and_then(|members| members.get(&key.1))
                })
                .map_or(0, |image| image.node.pins.len()),
            property_relations::edges(state, None)?,
        )?)
    } else {
        None
    };
    let growth_detail = if birth.is_some() {
        Some(property_growth::upper(state, signature_shape)?)
    } else {
        None
    };
    let growth = growth_detail.map(|upper| upper.bound()).transpose()?;
    let scope = if birth.is_some() {
        let detail = growth_detail.unwrap_or_default();
        Some(property_scope_budget::upper_prepare(
            state,
            wire,
            request_native,
            signature_shape.pins,
            detail.scope_author_bytes,
            detail.scope_wire_bytes,
        )?)
    } else {
        None
    };
    let cache_work = if can_rebuild {
        sum(&[
            record_metric_work(sum(&[
                state.retained_native,
                growth_detail.map_or(0, |detail| detail.scope_author_bytes),
                request_native
                    .checked_mul(4)
                    .ok_or_else(|| invalid("record candidate metric work overflow"))?,
            ])?)?,
            (state.encoded_upper_bound as u64)
                .checked_add(wire)
                .and_then(|n| n.checked_mul(14))
                .ok_or_else(|| invalid("rebuild cache work overflow"))?,
            32 * DefinitionLimits::default().nodes as u64,
        ])?
    } else {
        let one_pass = cache_refresh_work(state, request, wire)?;
        one_pass
            .checked_mul(2)
            .ok_or_else(|| invalid("field noop count work overflow"))?
    };
    let title = if can_rebuild {
        Some(profile_storage_upper(&state.base.registry)?)
    } else {
        None
    };
    let creation_source = if library {
        sum(&[
            state
                .signature_metrics
                .as_ref()
                .ok_or_else(|| invalid("creation source cache missing"))?
                .library_creation_source_native(),
            request_native
                .checked_mul(8)
                .ok_or_else(|| invalid("creation request native overflow"))?,
            wire.checked_mul(8)
                .ok_or_else(|| invalid("creation request wire overflow"))?,
        ])?
    } else {
        0
    };
    let domain_stage = sum(&[
        library_cost.as_ref().map_or(0, |c| c.staged_bytes),
        creation_source,
        scope.as_ref().map_or(0, |u| u.staged_bytes),
        birth.as_ref().map_or(0, |u| u.staged_bytes),
        growth.as_ref().map_or(0, |u| u.staged_bytes),
        title.as_ref().map_or(0, |u| 2 * u.staged_bytes),
        allocation,
        rebuilt.as_ref().map_or(0, |u| u.staged_bytes),
    ])?;
    let allocation = sum(&[
        birth.as_ref().map_or(0, |u| u.resident_bytes),
        growth.as_ref().map_or(0, |u| u.resident_bytes),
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
            scope.as_ref().map_or(0, |u| u.work_units),
            birth.as_ref().map_or(0, |u| u.work_units),
            growth.as_ref().map_or(0, |u| u.work_units),
            title.as_ref().map_or(0, |u| 2 * u.work_units),
            stage,
            library_cost.as_ref().map_or(0, |c| c.work_units),
            creation_source
                .checked_mul(8)
                .ok_or_else(|| invalid("creation request compare overflow"))?,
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

/// Full metadata changes use the existing owner-resource transaction. The
/// original root counts, actual prepared row profiles and request wire bound
/// cover the whole candidate; no candidate or JSON is built during admission.
pub(crate) fn resource_create_upper(
    source: &dyn ProjectDomainWorkingState,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<cell_project::ProjectDomainFullActionUpperBound>, ProjectCommandError> {
    if request.operation.as_str() != "blueprint.library_call_create" {
        return Ok(None);
    }
    let state = source
        .as_any()
        .and_then(|v| v.downcast_ref::<Working>())
        .ok_or_else(|| invalid("resource creation owning root missing"))?;
    let mul = |a: u64, b: u64| {
        a.checked_mul(b)
            .ok_or_else(|| invalid("resource creation bound overflow"))
    };
    let request = common_field_cost::request_native(request)?
        .ok_or_else(|| invalid("resource creation requires flat bounded request"))?;
    let output = sum(&[state.encoded_upper_bound as u64, mul(wire, 24)?, 4096])?;
    let (node_row, pin_row) = state
        .base
        .create_profiles
        .values()
        .fold((0u64, 0u64), |(n, p), row| {
            (n.max(row.node_row), p.max(row.pin_row))
        });
    let current_rows = sum(&[
        mul(node_row, state.indexes().live_count() as u64 + 1)?,
        mul(pin_row, state.indexes().live_pin_count() as u64)?,
        mul(state.encoded_upper_bound as u64, 16)?,
    ])?;
    // A new callable's text, Pin lists and metadata all occur in the full
    // request; its owning JSON layout is charged separately from wire text.
    let candidate_rows = sum(&[current_rows, mul(request, 8)?, mul(wire, 32)?])?;
    let paired = sum(&[mul(candidate_rows, 2)?, mul(output, 8)?])?;
    // Full authoring decodes/clones the domain DTO, not the entire Working
    // owner with shared catalog, schema, signature/index and path caches.
    // Keep the cold DTO plus current node/aux/wire/presentation payload bounds;
    // unchanged old payload may be counted twice, never omitted. Core reserves
    // the new indexed owning root separately in its original open escrow.
    let author_dto = sum(&[
        state.base.author_document_native,
        state.indexes().payload_native(),
        state.aux_native,
        state.wires.as_ref().map_or(0, |w| w.retained_native()),
        map::<NodeId, NodePresentation>(state.indexes().live_count())?,
    ])?;
    let stage = sum(&[
        mul(author_dto, 4)?,
        mul(request, 16)?,
        mul(candidate_rows, 8)?,
        mul(output, 12)?,
    ])?;
    Ok(Some(cell_project::ProjectDomainFullActionUpperBound {
        admission_work_units: sum(&[wire, request])?,
        admission_staged_bytes: sum(&[request, 4096])?,
        admission_resident_bytes: 4096,
        output_bytes: output,
        paired_diff_bytes: paired,
        work_units: sum(&[mul(stage, 4)?, mul(wire, 64)?])?,
        staged_bytes: stage,
        resident_bytes: stage,
    }))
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
        let environment = domain_environment::PreparedEnvironment::utility_only().unwrap();
        let error = opening_upper(b"not JSON", &mut denied, &environment).unwrap_err();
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
pub(super) fn profiles_native(profiles: &CreateProfiles) -> Result<u64, ProjectCommandError> {
    Ok(if profiles.0.is_some() {
        program_profiles_shallow()?
    } else {
        0
    })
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
            | "blueprint.library_call_create"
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
mod record_metric_tests {
    use super::*;
    #[test]
    fn scalar_records_keep_exact_signed_zero_and_current_codec_metrics() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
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
            let target = GraphTarget::Definition {
                definition: definition.id,
                graph,
            };
            let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
            node.title = "escaped \"title\"\n and Unicode 字".into();
            node.property = NodeProperty::Float(old);
            let id = node.id;
            assert_eq!(
                compact_node_bytes(&node).unwrap().get() as usize,
                json_len(&node)
            );
            definition.graphs[0].data.push_node(node, [0., 0.]);
            let before = encode_program(&doc).unwrap();
            let body = open_program(asset, &before).unwrap().unwrap();
            let request = SemanticActionRequest {
                request_id: ids.generate(),
                target: node_semantic_ref(asset.into_raw(), target, id),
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
            let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
            if old.to_bits() == new.to_bits() {
                assert!(body.is_noop_action(asset, 0, &request, &prepared).unwrap());
                assert!(prepared.diff.changes.is_empty());
            } else {
                let next = body.transition(&prepared.delta, false).unwrap();
                let state = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
                let current = state.node_tables.get(&graph).unwrap().get(&id).unwrap();
                assert_eq!(
                    state.indexes().node_compact_bytes((graph, id)).unwrap(),
                    json_len(current.node.as_ref())
                );
                let NodeProperty::Float(actual) = current.node.property else {
                    panic!("scalar record kind")
                };
                assert_eq!(actual.to_bits(), new.to_bits());
                assert_eq!(
                    next.transition(&prepared.delta, true).unwrap().encode(),
                    before
                );
            }
            let mut invalid = request.clone();
            invalid.arguments.insert(
                name("blueprint.property_value"),
                SemanticValue::Number(f64::INFINITY),
            );
            assert!(body.prepare_action(asset, 0, &invalid).is_err());
            invalid = request.clone();
            invalid.expected_revision = None;
            assert!(body.prepare_action(asset, 0, &invalid).is_err());
            invalid = request;
            invalid
                .arguments
                .insert(name("blueprint.extra"), SemanticValue::Bool(true));
            assert!(body.prepare_action(asset, 0, &invalid).is_err());
        }
    }
    #[test]
    fn compact_record_metrics_track_canonical_title_updates_across_former_boundary() {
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
        assert_eq!(
            state.indexes().node_compact_bytes((graph, id)),
            Some(MAX_DELTA_BYTES / 4)
        );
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
        assert_eq!(fee.compact_bytes.get() as usize, MAX_DELTA_BYTES / 4 + 1);
        assert_eq!(
            fee.compact_bytes.get() as u64,
            compact_count(
                after
                    .node_tables
                    .get(&graph)
                    .unwrap()
                    .get(&id)
                    .unwrap()
                    .node
                    .as_ref()
            )
            .unwrap()
        );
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
}

#[cfg(test)]
#[path = "node_budget/property_birth_budget_tests.rs"]
mod property_birth_budget_tests;

#[cfg(test)]
#[path = "node_budget/type_resolution_cost_tests.rs"]
mod type_resolution_cost_tests;

#[cfg(test)]
#[path = "node_budget/current_shape_tests.rs"]
mod current_shape_tests;
