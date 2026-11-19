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
#[path = "node_budget/move_budget.rs"]
mod move_budget;
pub(super) use move_budget::{
    inline_prepare as indexed_move_prepare_upper,
    inline_transition as indexed_move_transition_upper,
};
#[path = "node_budget/node_delete_budget.rs"]
mod node_delete_budget;
pub(super) use node_delete_budget::delete_witness_shape;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn delete_components_for_test() -> serde_json::Value {
    node_delete_budget::components_for_test()
}
#[path = "node_budget/pin_shape_budget.rs"]
mod pin_shape_budget;
pub(super) use pin_shape_budget::pin_witness_shape;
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
#[path = "node_budget/ui_validation_budget.rs"]
mod ui_validation_budget;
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
pub(super) fn caller_arc_shallow<T>() -> Result<u64, ProjectCommandError> {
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
    current_presentation: current_members::OpeningPresentation,
    nominal_keys: u64,
    library_pin_type_tags: u64,
    groups: u64,
    group_members: u64,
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
    CommentTable,
    CommentRow,
    CommentMembers,
    GroupTable,
    GroupRow,
    GroupMembers,
    GroupPinTable,
    GroupPinRows,
    Other,
}
impl CurrentPlace {
    fn field(self, key: u32) -> Self {
        match (self, key) {
            (Self::Program, 256) => Self::Attachment,
            (Self::Attachment, 512) => Self::Source,
            (Self::Source, 1024) => Self::Definition,
            (Self::Definition, 2048) => Self::Graphs,
            (Self::Graph, 4096) => Self::GraphData,
            (Self::GraphData, 8192) => Self::Presentation,
            (Self::Presentation, 65664) => Self::CommentTable,
            (Self::Presentation, 16512) => Self::GroupTable,
            (Self::Presentation, 131200) => Self::GroupPinTable,
            (Self::CommentTable, _) => Self::CommentRow,
            (Self::CommentRow, 32768) => Self::CommentMembers,
            (Self::GroupTable, _) => Self::GroupRow,
            (Self::GroupRow, 32768) => Self::GroupMembers,
            (Self::GroupPinTable, _) => Self::GroupPinRows,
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
            (Self::Presentation, 1) => 65664,
            (Self::Presentation, 2) => 16512,
            (Self::Presentation, 3) => 131200,
            (Self::CommentRow, 5) => 32768,
            (Self::GroupRow, 2) => 32768,
            _ => 0,
        };
        (self.field(key), key & 128 != 0)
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
    type Value = u32;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<u32, D::Error> {
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for ShapeKey<'_> {
    type Value = u32;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON object key")
    }
    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<u32, E> {
        self.0.strings = self
            .0
            .strings
            .checked_add(key.len() as u64)
            .ok_or_else(|| E::custom("key size overflow"))?;
        self.0.string_count += 1;
        if key == "library_type" {
            self.0.nominal_keys += 1;
        }
        if matches!(key, "library_type" | "imported_library_type") {
            self.0.library_pin_type_tags += 1;
        }
        Ok(match key {
            "from_node" => 1,
            "from_pin" => 2,
            "to_node" => 4,
            "to_pin" => 8,
            "id" => 16,
            "connection" => 32,
            "points" => 64,
            "groups" => 16512,
            "members" => 32768,
            "events" | "handlers" => 128,
            "comments" => 65664,
            "group_pins" => 131200,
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
            if matches!(self.place, CurrentPlace::GroupMembers) {
                self.shape.group_members += 1;
                self.shape.current_presentation.group_members += 1;
            }
            if self.current_members {
                self.shape.current_items =
                    self.shape.current_items.checked_add(1).ok_or_else(|| {
                        serde::de::Error::custom("current sequence count overflow")
                    })?;
            }
            count += 1;
        }
        match self.place {
            CurrentPlace::CommentMembers => {
                self.shape.current_presentation.comment_members += count
            }
            CurrentPlace::GroupPinRows => self.shape.current_presentation.exposed_pins += count,
            _ => {}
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
        let mut fields = 0u32;
        if self.current_members {
            self.shape.current_items = self
                .shape
                .current_items
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("current map count overflow"))?;
        }
        while let Some(key) = map.next_key_seed(ShapeKey(self.shape))? {
            match self.place {
                CurrentPlace::CommentTable => self.shape.current_presentation.comments += 1,
                CurrentPlace::GroupTable => {
                    self.shape.groups += 1;
                    self.shape.current_presentation.groups += 1;
                }
                CurrentPlace::GroupPinTable => self.shape.current_presentation.pin_rows += 1,
                _ => {}
            }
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
                current_members: self.current_members || key & 128 != 0,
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
    opening_upper_for(bytes, budget, environment, OpeningRoot::Program)
}
pub(super) fn opening_upper_for(
    bytes: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    environment: &domain_environment::PreparedEnvironment,
    root: OpeningRoot,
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
    opening_analysis_for(bytes, environment, root, |charge| {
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
#[derive(Clone, Copy)]
pub(super) enum OpeningRoot {
    Program,
    Definition,
}
pub(super) fn opening_analysis(
    bytes: &[u8],
    environment: &domain_environment::PreparedEnvironment,
    reserve: impl FnMut(blueprint::CatalogPreparationCost) -> Result<(), ProjectCommandError>,
) -> Result<
    (
        cell_project::ProjectDomainWorkingStateOpenUpperBound,
        type_resolution_cost::TypeResolutionMetrics,
        crate::action_schema_source::SchemaPreparationCost,
    ),
    ProjectCommandError,
> {
    opening_analysis_for(bytes, environment, OpeningRoot::Program, reserve)
}
pub(super) fn opening_analysis_for(
    bytes: &[u8],
    environment: &domain_environment::PreparedEnvironment,
    root: OpeningRoot,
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
        place: match root {
            OpeningRoot::Program => CurrentPlace::Program,
            OpeningRoot::Definition => CurrentPlace::Definition,
        },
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
    let signature_counts = match root {
        OpeningRoot::Program => {
            signature_cache_budget::raw_program_counts_after_scan_reservation(bytes)?
        }
        OpeningRoot::Definition => {
            signature_cache_budget::raw_definition_counts_after_scan_reservation(bytes)?
        }
    };
    let headers = match root {
        OpeningRoot::Definition => {
            signature_counts.header_opening_cost(shape.nominal_keys, shape.strings)?
        }
        OpeningRoot::Program => Default::default(),
    };
    let signature_cache =
        signature_cache_budget::cache_upper(signature_counts, environment.signature_sources())?;
    let raw_rows = crate::node_row_raw::scan_node_row_shapes(
        bytes,
        match root {
            OpeningRoot::Program => crate::node_row_raw::RowRawRoot::Program,
            OpeningRoot::Definition => crate::node_row_raw::RowRawRoot::Definition,
        },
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
    let witness = if matches!(root, OpeningRoot::Definition) {
        let count = sum(&[
            signature_counts.header_row_count()?,
            raw_rows
                .records
                .checked_mul(2)
                .ok_or_else(|| invalid("witness node row count overflow"))?,
            shape.current_items,
            shape.wire_connections,
            shape.wire_routes,
        ])?;
        let count = usize::try_from(count).map_err(|_| invalid("witness row target width"))?;
        let map = definition_record_witness::WitnessRowShapes::opening_upper(count)?;
        let unit = definition_record_witness::WitnessRowShapes::opening_upper(1)?;
        let resident = sum(&[
            unit.retained_shallow_bytes
                .checked_mul(count as u64)
                .ok_or_else(|| invalid("witness retained rows overflow"))?,
            caller_arc_shallow::<definition_record_witness::WitnessRowShapes>()?,
        ])?;
        (sum(&[map.staged_shallow_bytes, resident])?, resident)
    } else {
        (0, 0)
    };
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
    let resolution = type_resolution_raw::inspect_root(bytes, root, &mut reserve)?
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
    let current_stage = current_members::opening_path_stage(
        signature_counts.current_opening_rows(raw_rows.records),
        shape.current_presentation,
    )?;
    // Every actual author NodeData may carry one Parameter-reference role.
    // The index itself filters the role during the same cold node traversal;
    // reserve both outer-key and inner-consumer paths before construction.
    let parameter_consumer_native = raw_rows
        .records
        .checked_mul(node_insert::parameter_consumer_entry_upper()?)
        .ok_or_else(|| invalid("parameter consumer opening native overflow"))?;
    let parameter_consumer_paths = node_insert::parameter_consumer_cold_paths_upper(
        usize::try_from(raw_rows.records)
            .map_err(|_| invalid("parameter consumer opening node width"))?,
    )?;
    let resident = sum(&[
        current_roots,
        parameter_consumer_native,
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
        // 同一 raw baseline 的共享入口增加 Arc 头；旧借用入口沿用此保守预付。
        OriginalBytes::shared_allocation_upper(),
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
                headers.stage,
                witness.0,
                current_paths,
                parameter_consumer_paths.staged_shallow_bytes,
                u64::try_from(parameter_consumer_paths.branch_allocations)
                    .ok()
                    .and_then(|n| n.checked_mul(256))
                    .ok_or_else(|| invalid("parameter consumer opening work overflow"))?,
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
                headers.stage,
                witness.0,
                current_stage,
                parameter_consumer_paths.staged_shallow_bytes,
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
                headers.retained,
                witness.1,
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
    witness: BlueprintDefinitionWitnessShape,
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
fn newborn_rows(
    state: &Working,
    mut row: crate::node_row_schema_plan::RawNodeRowShape,
    shape: blueprint_definition::SignatureShape,
) -> Result<
    (
        crate::node_row_schema_plan::RawNodeRowShape,
        crate::node_row_schema_plan::RawRowAggregate,
        crate::pin_row_source::PinRowMetrics,
    ),
    ProjectCommandError,
> {
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("birth schema source absent"))?;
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
    Ok((row, rows, pins))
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
    library_profile_from_metrics(state, *metric).map(Some)
}
fn library_profile_from_metrics(
    state: &Working,
    metric: LibraryCreationMetrics,
) -> Result<
    (
        CreateProfile,
        cell_project::ProjectDomainTypedActionUpperBound,
    ),
    ProjectCommandError,
> {
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("creation row environment missing"))?;
    let shape = metric.shape;
    let (row, rows, pins) = newborn_rows(state, metric.row, shape)?;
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
    Ok((
        CreateProfile {
            witness: BlueprintDefinitionWitnessShape {
                records: 1,
                compact_bytes: rows.record_canonical,
                objects: row.record.containers,
                fields: row.record.entries,
                arrays: row.record.containers,
                items: row.record.items,
                strings: sum(&[row.record.strings, row.record.entries])?,
            },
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
    ))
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
impl CreateProfiles {
    pub(super) fn sequence_profile(
        &self,
        kind: &str,
    ) -> Option<(BlueprintDefinitionWitnessShape, u64, usize)> {
        let p = self.get(kind)?;
        Some((p.witness, p.family, p.pins))
    }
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
#[cfg(test)]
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
#[cfg(test)]
fn raw_property_name(request: &serde_json::Value) -> Option<&str> {
    fee_field(
        fee_field(request, "arguments", 3)?.get("blueprint.property_name")?,
        "value",
        1,
    )?
    .as_str()
}
#[cfg(test)]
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
#[cfg(test)]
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
#[cfg(test)]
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
) -> Result<cell_project::ProjectDomainTransitionUpperBound, ProjectCommandError> {
    if let Some(upper) = node_delete_budget::transition(state, delta, wire, reverse)? {
        return Ok(upper);
    }
    if delta.get("wire_patch").is_some() {
        return state
            .wire_transition_upper_value(delta, reverse, wire)
            .map(|upper| cell_project::ProjectDomainTransitionUpperBound {
                peak: upper.bound,
                retained_resident_bytes: Some(upper.retained_resident_bytes),
            });
    }
    if delta.get("wire_noop").is_some() {
        return Err(invalid("wire no-op proof cannot be replayed"));
    }
    if let Some(upper) = pin_shape_budget::transition(state, delta, wire, reverse)? {
        return Ok(upper);
    }
    if delta.get("property_topology").is_some() {
        return Err(invalid("PropertyTopology is not a current Program delta"));
    }
    let whole = delta.get("topology").is_some();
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

    let mut retained = None;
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
        let paths = state
            .node_insert_paths_upper(
                graph,
                pins,
                insert.get("presentation").is_some_and(|p| !p.is_null()),
                node,
                reverse,
            )?
            .retained_shallow_bytes;
        let image_shell = caller_arc_shallow::<NodeImage>()?;
        let root_shell = caller_arc_shallow::<Working>()?;
        // Retiring the appended slot shares the original node Arc. Forward
        // also covers restoration of a retired slot, which installs a clone.
        let retained_image = if reverse {
            0
        } else {
            sum(&[
                image_shell,
                caller_arc_shallow::<crate::NodeData>()?,
                native(&insert["node"], true)?
                    .checked_mul(2)
                    .ok_or_else(|| invalid("insert retained node overflow"))?,
            ])?
        };
        retained = Some(sum(&[paths, retained_image, root_shell])?);
        sum(&[
            paths,
            image_shell,
            root_shell,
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
        if delta.get("member").is_none() {
            retained = move_budget::transition_retained(state, delta, moves)?;
        }
        total
    } else {
        let key = delta.get("target").and_then(value_key);
        let current = key.and_then(|key| cost(state, key));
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
        if let Some(key) = key.filter(|_| current.is_some())
            && delta.get("member").is_none()
            && let Some(edit) = edit
        {
            let field = edit.get("field").and_then(serde_json::Value::as_str);
            if matches!(
                field,
                Some("Title" | "Enabled" | "Property" | "Presentation")
            ) {
                let paths = state.common_field_paths_upper(key)?.retained_shallow_bytes;
                let extra_paths = match field {
                    Some("Property") => {
                        state
                            .indexes()
                            .payload_path_upper(key)?
                            .retained_shallow_bytes
                    }
                    Some("Presentation") => {
                        state
                            .indexes()
                            .presentation_path_upper(key.0)?
                            .retained_shallow_bytes
                    }
                    _ => 0,
                };
                let deep = match field {
                    Some("Title" | "Property") => {
                        native(&edit[if reverse { "before" } else { "after" }], true)?
                            .checked_mul(2)
                            .ok_or_else(|| invalid("field replacement retained bound overflow"))?
                    }
                    _ => 0,
                };
                retained = Some(sum(&[
                    paths,
                    extra_paths,
                    node_copy,
                    deep,
                    caller_arc_shallow::<NodeImage>()?,
                    if node_copy == 0 {
                        0
                    } else {
                        caller_arc_shallow::<crate::NodeData>()?
                    },
                    caller_arc_shallow::<Working>()?,
                ])?);
            }
        }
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
    let allocation = sum(&[allocation, candidate_payload, member_payload])?;
    // Remaining full-topology producers rebuild typed wire indexes. Reserve
    // their actual construction separately from the old whole-author DTO cost.
    let rebuilt = if whole {
        let mut edges = 0usize;
        let mut routes = 0usize;
        let mut points = 0usize;
        let mut names = 0usize;
        for side in ["before", "after"] {
            if let Some(data) = delta.get(side).and_then(|v| v.get("data")) {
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
    let peak = cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[
            library_replay.as_ref().map_or(0, |c| c.work_units),
            library_source
                .checked_mul(8)
                .ok_or_else(|| invalid("replay creation source work overflow"))?,
            title.as_ref().map_or(0, |u| u.work_units),
            cache_work,
            wire.checked_mul(16)
                .ok_or_else(|| invalid("transition work overflow"))?,
            total,
        ])?,
        staged_bytes: total,
        resident_bytes: allocation,
    };
    Ok(cell_project::ProjectDomainTransitionUpperBound {
        peak,
        retained_resident_bytes: retained.map(|bytes| bytes.min(peak.resident_bytes)),
    })
}
/// Compact row-family/record envelope from the exact prepared creation source.
/// Unavailable creations have no prospective record ownership.
pub(super) fn witness_created_node_shape(
    state: &Working,
    request: &SemanticActionRequest,
) -> Result<BlueprintDefinitionWitnessShape, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.library_call_create" {
        return Ok(library_create_profile(state)?.map_or_else(Default::default, |(p, _)| p.witness));
    }
    let template = request
        .arguments
        .iter()
        .find(|(k, _)| k.as_str() == "blueprint.node_kind")
        .and_then(|(_, v)| {
            if let SemanticValue::Text(name) = v {
                Some(name.as_str())
            } else {
                None
            }
        });
    Ok(template
        .and_then(|t| state.base.create_profiles.get(t))
        .map_or_else(Default::default, |p| p.witness))
}
pub(super) fn witness_created_node_bytes(
    state: &Working,
    request: &SemanticActionRequest,
) -> Result<u64, ProjectCommandError> {
    if request.operation.as_str() == "blueprint.library_call_create" {
        return Ok(library_create_profile(state)?.map_or(0, |(p, _)| p.wire));
    }
    let template = request
        .arguments
        .iter()
        .find(|(k, _)| k.as_str() == "blueprint.node_kind")
        .and_then(|(_, v)| {
            if let SemanticValue::Text(name) = v {
                Some(name.as_str())
            } else {
                None
            }
        });
    Ok(template
        .and_then(|t| state.base.create_profiles.get(t))
        .map_or(0, |profile| profile.wire))
}
pub(super) fn prepare_upper(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    if let Some(upper) = move_budget::prepare(state, request, wire)? {
        return Ok(upper);
    }
    if let Some(upper) = node_delete_budget::prepare(state, request, wire)? {
        return Ok(upper);
    }
    // Wire preflight must precede generic typed serde: SemanticPath's
    // serde(into=String) allocates even in an otherwise count-only visitor.
    if let Some(upper) = state.wire_prepare_upper(request, wire)? {
        return Ok(upper.bound);
    }
    // Core prepays request scan work before this borrowed O(kRequest) traversal.
    if let Some(upper) = common_field_adapter::upper(state, request, wire)? {
        return Ok(upper);
    }
    if let Some(upper) = pin_shape_budget::prepare(state, request, wire)? {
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
            record_metric_work(sum(&[
                state.retained_native,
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
        title.as_ref().map_or(0, |u| 2 * u.staged_bytes),
        allocation,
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
    fn current_property_outputs_and_transitions_fit_actual_allocation_bounds() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};

        fn observe<T>(
            phase: &str,
            upper: cell_project::ProjectDomainTypedActionUpperBound,
            shell: u64,
            retained_upper: u64,
            produce: impl FnOnce() -> Result<T, ProjectCommandError>,
        ) -> T {
            assert!(
                upper.work_units <= 256 << 20,
                "{phase}: original Hot work cap"
            );
            assert!(
                upper.staged_bytes <= 64 << 20,
                "{phase}: original Hot stage cap"
            );
            assert!(
                retained_upper <= upper.resident_bytes && upper.resident_bytes <= 64 << 20,
                "{phase}: original Hot resident cap"
            );
            #[cfg(not(target_arch = "wasm32"))]
            {
                use super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_retained_bytes;
                // Borrow preexisting roots and retain the returned output until
                // after the window. Core's independently owned shell is prepaid
                // separately; it is not spare credit for this Domain producer.
                let (result, peak, cumulative, retained) = measured_peak_retained_bytes(produce);
                let result = result.unwrap();
                assert!(
                    peak as u64 + shell <= upper.staged_bytes,
                    "{phase}: peak={peak} shell={shell} upper={upper:?}"
                );
                assert!(
                    retained as u64 + shell <= retained_upper,
                    "{phase}: retained={retained} shell={shell} retained_upper={retained_upper}"
                );
                println!(
                    "PROPERTY_ALLOCATION {phase} peak={peak} cumulative={cumulative} retained={retained} shell={shell} upper={upper:?} retained_upper={retained_upper}"
                );
                result
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = shell;
                produce().unwrap()
            }
        }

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
            let original = encode_program(&doc).unwrap();
            let body = open_program(asset, &original).unwrap().unwrap();
            let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let target = GraphTarget::Definition {
                definition: definition_id,
                graph: graph_id,
            };
            let image = state.node_tables.get(&graph_id).unwrap().get(&id).unwrap();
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
            // An independent whole-author oracle changes exactly the requested
            // field. It does not derive expected bytes from the returned Delta.
            let mut expected_doc = doc.clone();
            let expected_node = expected_doc
                .attachment
                .inline_definition_mut()
                .unwrap()
                .graphs
                .iter_mut()
                .find(|graph| graph.id == graph_id)
                .unwrap()
                .data
                .nodes
                .iter_mut()
                .find(|node| node.id == id)
                .unwrap();
            let (record_field, old_witness, new_witness) = match (field, &value) {
                ("blueprint.enabled", SemanticValue::Bool(value)) => {
                    expected_node.enabled = *value;
                    (
                        "behavior.node_enabled",
                        serde_json::to_string(&image.node.enabled).unwrap(),
                        serde_json::to_string(value).unwrap(),
                    )
                }
                ("blueprint.title", SemanticValue::Text(value)) => {
                    expected_node.title = value.clone();
                    (
                        "behavior.node_title",
                        serde_json::to_string(&image.node.title).unwrap(),
                        serde_json::to_string(value).unwrap(),
                    )
                }
                ("blueprint.text", SemanticValue::Text(value)) => {
                    let NodeProperty::PrintString(settings) = &mut expected_node.property else {
                        unreachable!("the original small Print fixture")
                    };
                    settings.text = value.clone();
                    // Scalar author witnesses encode a JSON Value. Preserve
                    // that wire form rather than the struct's field order.
                    (
                        "behavior.node_property",
                        serde_json::to_string(&serde_json::to_value(&image.node.property).unwrap())
                            .unwrap(),
                        serde_json::to_string(
                            &serde_json::to_value(&expected_node.property).unwrap(),
                        )
                        .unwrap(),
                    )
                }
                _ => unreachable!("the original five property fixtures"),
            };
            let expected = encode_program(&expected_doc).unwrap();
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
            let label = format!("{template:?} long_values={long_values} field={field}");
            let shell = cell_project::project_domain_delta_shell_upper_bound(
                "cell.blueprint",
                PROGRAM_SCHEMA,
                4096,
            )
            .unwrap();
            let upper = prepare_upper(state, &request, json_len(&request) as u64).unwrap();
            let (prepared, noop) = observe(&label, upper, shell, upper.resident_bytes, || {
                let prepared = body
                    .prepare_action(asset, 0, &request)?
                    .ok_or_else(|| invalid("property fixture lost its typed producer"))?;
                let noop = body.is_noop_action(asset, 0, &request, &prepared)?;
                Ok((prepared, noop))
            });
            assert!(!noop);
            assert!(json_len(&prepared.delta) <= MAX_DELTA_BYTES);
            assert!(json_len(&prepared.diff) + json_len(&prepared.reverse_diff) <= MAX_DIFF_BYTES);
            assert!(
                prepared.delta.get("topology").is_none()
                    && prepared.delta.get("property_topology").is_none()
                    && prepared.delta.get("pin_shape").is_none(),
                "these five fields retain their bounded local producer: {label}"
            );
            let pair = native(&prepared.diff, false).unwrap()
                + native(&prepared.reverse_diff, false).unwrap();
            assert!(
                pair + shell <= upper.resident_bytes,
                "{label}: actual paired Diff plus independent Core shell"
            );
            for (diff, old, new) in [
                (&prepared.diff, &old_witness, &new_witness),
                (&prepared.reverse_diff, &new_witness, &old_witness),
            ] {
                assert!(
                    matches!(
                        diff.changes.first(),
                        Some(SemanticChange::PropertyChanged {
                            target, property,
                            before: Some(SemanticValue::Text(before)),
                            after: Some(SemanticValue::Text(after)),
                        }) if target == &request.target
                            && property.as_str() == record_field && before == old && after == new
                    ),
                    "{label}: exact paired author-field witness"
                );
            }
            if field == "blueprint.enabled" {
                // G1 explicitly changes node/Pin enabled state; it does not
                // retain four complete families, including untouched long text.
                let mut expected_refs = vec![request.target.clone()];
                expected_refs.extend(
                    image
                        .node
                        .pins
                        .iter()
                        .map(|pin| pin_semantic_ref(asset.into_raw(), target, id, *pin)),
                );
                expected_refs.sort_unstable();
                for (diff, old, new) in [
                    (&prepared.diff, image.node.enabled, false),
                    (&prepared.reverse_diff, false, image.node.enabled),
                ] {
                    assert_eq!(diff.changes.len(), image.node.pins.len() + 3);
                    let mut actual_refs = Vec::new();
                    for change in &diff.changes {
                        if let SemanticChange::NodeEnabledChanged {
                            target,
                            before,
                            after,
                        } = change
                        {
                            assert_eq!((*before, *after), (old, new));
                            actual_refs.push(target.clone());
                        }
                    }
                    actual_refs.sort_unstable();
                    assert_eq!(actual_refs, expected_refs);
                    assert!(diff.changes.iter().any(|change| matches!(
                        change,
                        SemanticChange::PropertyChanged {
                            target, property,
                            before: Some(SemanticValue::Bool(before)),
                            after: Some(SemanticValue::Bool(after)),
                        } if target == &request.target
                            && property.as_str() == "blueprint.enabled"
                            && (*before, *after) == (old, new)
                    )));
                }
            } else if field == "blueprint.title" {
                for diff in [&prepared.diff, &prepared.reverse_diff] {
                    assert_eq!(diff.changes.len(), 2);
                    assert!(
                        matches!(
                            &diff.changes[1],
                            SemanticChange::NodeUpdated { before, after }
                                if before.reference == request.target
                                    && after.reference == request.target
                        ),
                        "Title replaces exactly its node row, not the Pin family"
                    );
                }
                let SemanticChange::NodeUpdated { before, after } = &prepared.diff.changes[1]
                else {
                    unreachable!("checked Title row above")
                };
                let SemanticChange::NodeUpdated {
                    before: reverse_before,
                    after: reverse_after,
                } = &prepared.reverse_diff.changes[1]
                else {
                    unreachable!("checked inverse Title row above")
                };
                assert_eq!(
                    before, reverse_after,
                    "Title inverse restores the complete old row"
                );
                assert_eq!(
                    after, reverse_before,
                    "Title inverse starts from the complete new row"
                );
            }
            let delta_wire = json_len(&prepared.delta) as u64;
            let forward = body
                .transition_budget_upper_bound(&prepared.delta, false, delta_wire)
                .unwrap()
                .unwrap();
            let next = observe(
                "forward transition",
                forward.peak,
                0,
                forward.retained_resident_bytes.unwrap(),
                || body.transition(&prepared.delta, false),
            );
            assert_eq!(
                next.encode(),
                expected,
                "{label}: exact independent author oracle"
            );
            assert_eq!(
                body.encode(),
                original,
                "{label}: borrowed source remains unchanged"
            );
            let reverse = next
                .transition_budget_upper_bound(&prepared.delta, true, delta_wire)
                .unwrap()
                .unwrap();
            let undone = observe(
                "reverse transition",
                reverse.peak,
                0,
                reverse.retained_resident_bytes.unwrap(),
                || next.transition(&prepared.delta, true),
            );
            assert_eq!(undone.encode(), original, "{label}: exact complete inverse");
            assert_eq!(
                undone.transition(&prepared.delta, false).unwrap().encode(),
                expected,
                "{label}: complete redo"
            );

            let mut repeated = request.clone();
            repeated.expected_revision = Some(1);
            let next_state = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let noop_upper =
                prepare_upper(next_state, &repeated, json_len(&repeated) as u64).unwrap();
            let (proof, noop) = observe(
                "exact repeated property",
                noop_upper,
                shell,
                noop_upper.resident_bytes,
                || {
                    let proof = next
                        .prepare_action(asset, 1, &repeated)?
                        .ok_or_else(|| invalid("repeated property lost its typed producer"))?;
                    let noop = next.is_noop_action(asset, 1, &repeated, &proof)?;
                    Ok((proof, noop))
                },
            );
            assert!(noop);
            assert!(proof.delta.get("property_noop").is_some());
            assert!(proof.diff.changes.is_empty() && proof.reverse_diff.changes.is_empty());
            assert!(json_len(&proof.delta) <= MAX_DELTA_BYTES);
            assert!(next.transition(&proof.delta, false).is_err());
            assert_eq!(
                next.encode(),
                expected,
                "{label}: no-op proof cannot change history"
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
            | "blueprint.library_error_mode"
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

pub(super) fn library_source_epoch_upper(
    state: &Working,
    incoming: BlueprintDefinitionWitnessShape,
    functions: u64,
    ports: u64,
    types: u64,
    fields: u64,
    variants: u64,
    exact: u64,
    text: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    state.library_epoch_update_upper_from(
        state.current_published_metadata_size()?,
        incoming,
        functions,
        ports,
        types,
        fields,
        variants,
        exact,
        text,
    )
}
impl Working {
    pub(super) fn current_published_metadata_size(
        &self,
    ) -> Result<definition_library_sources::PublishedMetadataSize, ProjectCommandError> {
        let h = self
            .headers
            .as_ref()
            .ok_or_else(|| invalid("current publication source absent"))?;
        Ok(self
            .library_epoch
            .as_ref()
            .map_or(h.original_metadata, |s| s.size))
    }
    pub(super) fn library_epoch_update_upper_from(
        &self,
        current: definition_library_sources::PublishedMetadataSize,
        incoming: BlueprintDefinitionWitnessShape,
        functions: u64,
        ports: u64,
        types: u64,
        fields: u64,
        variants: u64,
        exact: u64,
        text: u64,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        let state = self;
        let env = state
            .base
            .environment
            .as_ref()
            .ok_or_else(|| invalid("current catalogue absent"))?;
        let counts = current
            .counts
            .with_incoming_library(functions, ports, types, fields, variants, exact, text)?;
        let cache = signature_cache_budget::cache_upper(counts, env.signature_sources())?;
        let raw = current.shape.checked_add(incoming)?;
        let (types, members) = counts.type_members()?;
        // Each typed spec/field/callable is one Value in the counted publication
        // schema. A sparse BTree or Vec may have spare inline slots; the largest
        // owning author container and its key are charged per item, independently
        // of the output UTF-8. Publication input text is counted separately.
        let count = sum(&[raw.fields, raw.items, raw.objects, raw.arrays, 1])?;
        let item = std::mem::size_of::<LibraryImport>()
            .max(std::mem::size_of::<
                blueprint_definition::function_library::CallableSpec,
            >())
            .max(std::mem::size_of::<blueprint_definition::TypeDeclaration>())
            .max(std::mem::size_of::<blueprint_definition::InterfaceImport>())
            .max(std::mem::size_of::<
                blueprint_definition::function_library::ExactCallableRef,
            >());
        let native = sum(&[
            count
                .checked_mul((item + 2 * std::mem::size_of::<usize>() + 128) as u64)
                .ok_or_else(|| invalid("publication layout overflow"))?,
            raw.compact_bytes
                .checked_mul(2)
                .ok_or_else(|| invalid("publication name capacity overflow"))?,
        ])?;
        let conversion = env.catalog_cost.signature_conversion_upper(1, 0)?;
        let nominal = if env.catalog_cost.actual.type_source_occurrences == 0 {
            Default::default()
        } else {
            type_resolution_cost::digest_bound(
                json_owning::JsonOwning {
                    bytes: native,
                    strings: raw.strings,
                    string_bytes: raw.compact_bytes,
                    values: count,
                    entries: raw.fields,
                    objects: raw.objects,
                    list_elements: raw.items,
                },
                types,
                members,
            )?
            .for_source_uses(env.catalog_cost.actual.type_source_occurrences)?
            .scans(1)?
        };
        let stage = sum(&[
            native,
            cache.staged_bytes,
            conversion.staged_bytes,
            nominal.stage,
            node_budget::caller_arc_shallow::<definition_library_sources::LibraryEpoch>()?,
            node_budget::caller_arc_shallow::<BlueprintDefinition>()?,
        ])?;
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: sum(&[
                cache.work_units,
                conversion.work_units,
                nominal.work,
                stage,
                raw.compact_bytes
                    .checked_mul(6)
                    .ok_or_else(|| invalid("publication traversal overflow"))?,
            ])?,
            staged_bytes: stage,
            resident_bytes: sum(&[
                native,
                cache.resident_bytes,
                conversion.resident_bytes,
                node_budget::caller_arc_shallow::<definition_library_sources::LibraryEpoch>()?,
                node_budget::caller_arc_shallow::<BlueprintDefinition>()?,
            ])?,
        })
    }
}

/// One owning UI validation pass: decode the Definition, validate its Slot
/// and graph once, then resolve and verify the concrete host ABI.
/// No persistence indexes, row projections, library epochs or candidate roots
/// are installed. The UI separately pays for the slot and its concrete targets.
pub(super) fn ui_validation_upper(
    raw: &[u8],
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    env: &domain_environment::PreparedEnvironment,
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let len = raw.len() as u64;
    if raw.len() > MAX_BODY_BYTES {
        return Err(invalid("inline Definition validation body exceeds limit"));
    }
    let mul = |n: u64, k: u64| {
        n.checked_mul(k)
            .ok_or_else(|| invalid("inline Definition validation cost overflow"))
    };
    let prepay = |b: &mut dyn cell_project::ProjectDomainPreparationBudget| {
        b.reserve(mul(len, 4)?, sum(&[mul(len, 2)?, 8192])?, 0)
    };
    prepay(budget)?;
    let mut shape = Shape::default();
    let mut d = serde_json::Deserializer::from_slice(raw);
    Seed {
        shape: &mut shape,
        depth: 0,
        array_item: false,
        points_array: false,
        current_members: false,
        place: CurrentPlace::Definition,
    }
    .deserialize(&mut d)
    .and_then(|_| d.end())
    .map_err(|e| invalid(e.to_string()))?;
    prepay(budget)?;
    let counts = signature_cache_budget::raw_definition_counts_after_scan_reservation(raw)?;
    let (nodes, decl, fields, types, longest, handlers) = counts.validation_counts()?;
    let resolution = type_resolution_raw::inspect_root(raw, OpeningRoot::Definition, |cost| {
        budget.reserve(cost.work_units, cost.staged_bytes, 0)
    })?
    .for_source_uses(env.catalog_cost.actual.type_source_occurrences)?;
    let convert = env.catalog_cost.signature_conversion_upper(1, nodes)?;
    // Same native decoded-container components as the complete opening
    // preflight. The immutable root and caches are excluded.
    let decoded = sum(&[
        mul(shape.strings, 4)?,
        mul(shape.item_inline, 8)?,
        mul(shape.entries, 512)?,
        mul(shape.objects, 512)?,
        mul(len, 2)?,
        size_of::<BlueprintDefinition>() as u64,
    ])?;
    let entries = sum(&[
        shape.items,
        shape.objects,
        shape.wire_connections,
        shape.wire_routes,
        decl,
        fields,
        1,
    ])?;
    let depth = u64::from(u64::BITS - entries.leading_zeros()) + 1;
    let validation_scratch = sum(&[mul(len, 2)?, 8192])?;
    budget.reserve(mul(len, 4)?, validation_scratch, validation_scratch)?;
    let validation = ui_validation_budget::paths(raw)?;
    let group_checks = mul(shape.groups, shape.groups)?;
    let group_members = mul(shape.group_members, shape.group_members)?;
    // A successful resolved signature has exactly the persisted dynamic Pin
    // inventory. At most one failing expected layout can exceed that inventory.
    // Each declaration port and each exact SDK field has a bounded spelling;
    // closed collection/host recipes retain their own protocol arity limits.
    let rejected = if nodes == 0 {
        0
    } else {
        let width = sum(&[
            size_of::<PinDefinition>() as u64,
            2 * 64,
            2 * longest.min(1024),
            1024,
        ])?;
        mul(518, width)?
    };
    let signatures = sum(&[
        mul(shape.items, (size_of::<PinDefinition>() + 128) as u64)?,
        mul(shape.strings, 4)?,
        rejected,
    ])?;
    let nominal = match validation.nominal_visits {
        Some(0) => 0,
        Some(visits) => {
            let (types, members) = counts.type_members()?;
            mul(visits, validation.nominal_pair_stage(types, members)?)?
        }
        // A static signature outside the proven projection retains the
        // full comparison reservation for all candidate connections.
        None if types == 0 => 0,
        None => mul(resolution.stage, sum(&[shape.wire_connections, fields, 1])?)?,
    };
    let stage = sum(&[
        decoded,
        validation.stage,
        nominal,
        signatures,
        signatures,
        convert.staged_bytes,
        resolution.stage,
    ])?;
    let work = sum(&[
        stage,
        mul(len, 16)?,
        convert.work_units,
        resolution.scans(1)?.work,
        mul(mul(entries, depth)?, 256)?,
        mul(
            mul(nodes, sum(&[decl, fields, 1])?)?,
            sum(&[depth, longest, 64])?,
        )?,
        mul(mul(group_members, sum(&[shape.groups, 1])?)?, 64)?,
        mul(mul(group_checks, sum(&[shape.groups, 1])?)?, depth)?,
        mul(mul(handlers, decl)?, 64)?,
    ])?;
    Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
        work_units: work,
        staged_bytes: stage,
        resident_bytes: decoded,
    })
}

impl Working {
    pub(super) fn newborn_family_upper(
        &self,
        template: NodeTemplate,
        title_bytes: u64,
        property: crate::node_row_schema_plan::RawJsonShape,
        record: crate::node_row_schema_plan::RawJsonShape,
        pins: u64,
        id_bytes: u64,
        label_bytes: u64,
    ) -> Result<u64, ProjectCommandError> {
        let row = crate::node_row_schema_plan::RawNodeRowShape {
            template,
            title_utf8: title_bytes,
            property,
            record,
            dynamic_pins: pins,
            persistent_pins: pins,
            record_sequence: false,
            property_sequence: false,
        };
        // Every output has the possible connect affordance; use the schema's
        // upper for unknown direction until the actual target is materialized.
        let shape = blueprint_definition::SignatureShape {
            pins,
            inputs: 0,
            outputs: pins,
            id_bytes,
            label_bytes,
            ..Default::default()
        };
        let (_, nodes, ports) = newborn_rows(self, row, shape)?;
        sum(&[
            creation_profiles::family_header(
                usize::try_from(pins)
                    .ok()
                    .and_then(|n| n.checked_add(1))
                    .ok_or_else(|| invalid("birth family width overflow"))?,
            )?,
            nodes.native,
            ports.native_bytes,
        ])
    }
}

pub(super) fn symbolic_pin_reference_metrics(
    state: &Working,
) -> Result<
    (
        crate::node_row_source::ReferenceProjection,
        crate::node_row_source::ReferenceProjection,
        u64,
    ),
    ProjectCommandError,
> {
    property_growth::context(state)
}

/// Owning payload upper from a counted NodeData/semantic request/incident
/// record. The widths correspond to the concrete serde containers of these
/// grammars. External arbitrary Serialize implementations do not get this fee.
pub(super) fn sequence_shape_native(
    s: BlueprintDefinitionWitnessShape,
) -> Result<u64, ProjectCommandError> {
    let mul = |x: u64, y: u64| {
        x.checked_mul(y)
            .ok_or_else(|| invalid("symbolic owning shape overflow"))
    };
    let width = size_of::<PinDefinition>()
        .max(size_of::<AuthorValue>())
        .max(size_of::<SemanticValue>())
        .max(size_of::<NodeData>()) as u64;
    let branches = sum(&[s.objects, s.fields / 5])?;
    let map = mul(
        branches,
        11 * (width + size_of::<String>() as u64) + 12 * size_of::<usize>() as u64 + 256,
    )?;
    sum(&[
        width,
        mul(s.compact_bytes, 2)?,
        mul(s.strings, 64)?,
        mul(s.items, 4 * width + 64)?,
        mul(s.arrays, 64)?,
        map,
    ])
}
pub(super) fn sequence_nominal_comparison(
    size: definition_library_sources::PublishedMetadataSize,
) -> Result<u64, ProjectCommandError> {
    let (types, members) = size.counts.type_members()?;
    // library_type_tables_equivalent borrows declaration payloads. It indexes
    // ID->field/variant refs and compares source IDs/names and member rows.
    // Only static publication text and nominal table widths, never graph bodies.
    let entries = sum(&[types, members])?;
    sum(&[
        map::<cell_id::CellId, &blueprint_definition::TypeDeclaration>(
            usize::try_from(entries).map_err(|_| invalid("nominal table width"))?,
        )?,
        size.shape.compact_bytes,
        1024,
    ])
}

impl BlueprintWorkingDefinition {
    pub fn sequence_existing_mode_shape(
        &self,
        g: GraphId,
        id: NodeId,
        mode: LibraryErrorMode,
    ) -> Result<blueprint_definition::SignatureShape, ProjectCommandError> {
        let n = self
            .state
            .node_tables
            .get(&g)
            .and_then(|rows| rows.get(&id))
            .ok_or_else(|| invalid("current error-mode node missing"))?;
        self.state
            .signature_metrics
            .as_ref()
            .ok_or_else(|| invalid("current callable source missing"))?
            .mode_shape(&n.node, mode)
            .map_err(|e| invalid(e.to_string()))
    }
    /// Additional allowance when an explicitly preceding installation can
    /// change the maximum library-creation profile used by ordinary retained
    /// node inserts. Source-independent request and COW path fees remain with
    /// the enclosing ordinary/sequence fee, as do metadata installs themselves.
    pub fn sequence_library_node_extra(
        &self,
        library: &SequenceLibraryGrowth,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        use crate::node_row_schema_plan::{RawJsonShape, RawNodeRowShape};
        let zero = cell_project::ProjectDomainTypedActionUpperBound {
            work_units: 0,
            staged_bytes: 0,
            resident_bytes: 0,
        };
        if !library.has_source_edits() {
            return Ok(zero);
        }
        let origin = library.source_size(self)?;
        let (ports, text, max_text) = origin.counts.callable_birth_dimensions();
        let mul = |a: u64, b: u64| {
            a.checked_mul(b)
                .ok_or_else(|| invalid("prospective callable width overflow"))
        };
        // An import can retain a new exact spec even if another callable had
        // already established the row. Take the most expensive possible live
        // callable shape within both the actual publication and validated ABI.
        let n = sum(&[ports.min(512), 4])?;
        let ids = mul(256, n)?;
        let labels = sum(&[mul(1024, n)?.min(text), mul(n, 32)?])?;
        let shape = blueprint_definition::SignatureShape {
            pins: n,
            inputs: 0,
            outputs: n,
            id_bytes: ids,
            label_bytes: labels,
            generated_work: sum(&[mul(n, 256)?, ids, labels])?,
        };
        let kind = &self
            .state
            .base
            .registry
            .definition(NodeTemplate::LibraryCall)
            .kind;
        let cold = self
            .state
            .base
            .create_profiles
            .get(kind.as_str())
            .ok_or_else(|| invalid("registered callable creation template absent"))?;
        let birth = cold.witness;
        // The immutable default record is the actual registered empty
        // LibraryCall. Selecting a callable replaces its import and function
        // text, preserving empty overrides and the default error mode.
        let metadata = RawJsonShape {
            decoded_string_bytes: sum(&[birth.compact_bytes, mul(2, max_text)?, 64])?,
            strings: sum(&[birth.strings, 2])?,
            scalars: sum(&[birth.fields, birth.items, 2])?,
            values: sum(&[birth.objects, birth.arrays, birth.fields, birth.items, 2])?,
            entries: birth.fields,
            items: birth.items,
            containers: sum(&[birth.objects, birth.arrays])?,
        };
        let record = RawNodeRowShape {
            template: NodeTemplate::LibraryCall,
            title_utf8: max_text,
            property: metadata,
            record: metadata,
            dynamic_pins: n,
            persistent_pins: n,
            property_sequence: false,
            record_sequence: false,
        };
        let source_native = sequence_shape_native(origin.shape)?;
        let (profile, work) = library_profile_from_metrics(
            &self.state,
            LibraryCreationMetrics {
                shape,
                row: record,
                node_native: sum(&[cold.node, mul(4, max_text)?, 256])?,
            },
        )?;
        // The regular node prepare allocates four author nodes, three families
        // and sixteen compact-buffer widths. Replay also parses the frozen
        // record, validates the same creation source and can rebuild these rows.
        let stage = sum(&[
            work.staged_bytes,
            mul(profile.node, 4)?,
            mul(profile.family, 3)?,
            mul(profile.wire, 16)?,
            source_native,
        ])?;
        let (comparison, cmp_temp) = origin.counts.library_lookup_upper(max_text)?;
        let stage = sum(&[stage, cmp_temp])?;
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: sum(&[
                stage,
                work.work_units,
                mul(comparison, 4)?,
                mul(source_native, 8)?,
            ])?,
            staged_bytes: stage,
            resident_bytes: stage,
        })
    }
}
impl BlueprintWorkingDefinition {
    pub fn sequence_template_family(&self, template: NodeTemplate) -> Option<u64> {
        let kind = &self.state.base.registry.definition(template).kind;
        self.state
            .base
            .create_profiles
            .get(kind.as_str())
            .map(|p| p.family)
    }
}
