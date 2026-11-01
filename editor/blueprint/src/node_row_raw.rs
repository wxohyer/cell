//! Current NodeData grammar shape scanner. Each completed record is normalized
//! and folded into its actual prepared descriptor immediately: no NodeData,
//! author JSON Value, string copy, or per-node index is retained.
use crate::NodeTemplate;
use crate::action_schema_source::{SchemaPreparationCost, SchemaSourceIdentity};
use crate::node_row_schema_plan::{
    RawJsonShape, RawNodeRowShape, RawRowAggregate, RecordRowSchemas,
};
use crate::node_row_source::RowBuildError;
use serde::{
    Deserialize,
    de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use std::{fmt, mem::size_of};

#[derive(Clone, Copy, Debug)]
pub(crate) enum RowRawRoot {
    Program,
    Library,
    Definition,
}
#[derive(Clone, Copy)]
enum Place {
    Program,
    Library,
    Attachment,
    Source,
    Definition,
    Graphs,
    Graph,
    GraphData,
    Nodes,
    Skip,
}
impl Place {
    fn field(self, field: &str) -> Self {
        match (self, field) {
            (Self::Program, "attachment") => Self::Attachment,
            (Self::Library | Self::Source, "definition") => Self::Definition,
            (Self::Attachment, "source") => Self::Source,
            (Self::Definition, "graphs") => Self::Graphs,
            (Self::Graph, "data") => Self::GraphData,
            (Self::GraphData, "nodes") => Self::Nodes,
            _ => Self::Skip,
        }
    }
    fn position(self, index: usize) -> Self {
        match (self, index) {
            (Self::Program | Self::Library, 2) => {
                if matches!(self, Self::Program) {
                    Self::Attachment
                } else {
                    Self::Definition
                }
            }
            (Self::Attachment | Self::Source, 1) => {
                if matches!(self, Self::Attachment) {
                    Self::Source
                } else {
                    Self::Definition
                }
            }
            (Self::Definition, 2) => Self::Graphs,
            (Self::Graphs, _) => Self::Graph,
            (Self::Graph, 3) => Self::GraphData,
            (Self::GraphData, 0) => Self::Nodes,
            _ => Self::Skip,
        }
    }
}
// Positional navigation belongs to the current owning DTOs. A field addition
// requires reauditing this scanner; no prior-format reader is introduced.
const _: fn(crate::NodeData) = |crate::NodeData {
                                    id: _,
                                    template: _,
                                    title: _,
                                    enabled: _,
                                    property: _,
                                    format_text_arguments: _,
                                    pins: _,
                                    dynamic_pins: _,
                                }| {};
const _: fn(crate::GraphDefinition) = |crate::GraphDefinition {
                                           locals: _,
                                           id: _,
                                           name: _,
                                           data: _,
                                       }| {};
const _: fn(crate::GraphData) = |crate::GraphData {
                                     nodes: _,
                                     connections: _,
                                     presentation: _,
                                 }| {};

struct Scan<'a, F, E> {
    schemas: &'a RecordRowSchemas,
    reserve: &'a mut F,
    original_error: Option<RowBuildError<E>>,
    aggregate: RawRowAggregate,
}
impl<F: FnMut(SchemaPreparationCost) -> Result<(), E>, E> Scan<'_, F, E> {
    fn fold<D: serde::de::Error>(&mut self, shape: RawNodeRowShape) -> Result<(), D> {
        self.schemas
            .fold(shape, &mut self.aggregate, &mut *self.reserve)
            .map_err(|error| {
                self.original_error = Some(error);
                D::custom("node row shape could not use the prepared current schema")
            })
    }
}
struct OuterSeed<'a, 'b, F, E> {
    place: Place,
    scan: &'a mut Scan<'b, F, E>,
    depth: usize,
}
impl<'de, F: FnMut(SchemaPreparationCost) -> Result<(), E>, E> DeserializeSeed<'de>
    for OuterSeed<'_, '_, F, E>
{
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        if self.depth >= 128 {
            return Err(serde::de::Error::custom(
                "node row source depth budget exceeded",
            ));
        }
        if matches!(self.place, Place::Skip) {
            return IgnoredAny::deserialize(deserializer).map(|_| ());
        }
        if matches!(self.place, Place::Nodes | Place::Graphs) {
            deserializer.deserialize_seq(self)
        } else {
            deserializer.deserialize_any(self)
        }
    }
}
struct OuterKey {
    place: Place,
}
impl<'de> DeserializeSeed<'de> for OuterKey {
    type Value = Place;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Place, D::Error> {
        deserializer.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for OuterKey {
    type Value = Place;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a current document field")
    }
    fn visit_str<D: serde::de::Error>(self, field: &str) -> Result<Place, D> {
        Ok(self.place.field(field))
    }
}
impl<'de, F: FnMut(SchemaPreparationCost) -> Result<(), E>, E> Visitor<'de>
    for OuterSeed<'_, '_, F, E>
{
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a current node row source path")
    }
    fn visit_unit<D: serde::de::Error>(self) -> Result<(), D> {
        Ok(())
    }
    fn visit_bool<D: serde::de::Error>(self, _: bool) -> Result<(), D> {
        Ok(())
    }
    fn visit_i64<D: serde::de::Error>(self, _: i64) -> Result<(), D> {
        Ok(())
    }
    fn visit_u64<D: serde::de::Error>(self, _: u64) -> Result<(), D> {
        Ok(())
    }
    fn visit_f64<D: serde::de::Error>(self, _: f64) -> Result<(), D> {
        Ok(())
    }
    fn visit_str<D: serde::de::Error>(self, _: &str) -> Result<(), D> {
        Ok(())
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        while let Some(place) = map.next_key_seed(OuterKey { place: self.place })? {
            map.next_value_seed(OuterSeed {
                place,
                scan: &mut *self.scan,
                depth: self.depth + 1,
            })?;
        }
        Ok(())
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut sequence: S) -> Result<(), S::Error> {
        let mut index = 0;
        loop {
            let present = if matches!(self.place, Place::Nodes) {
                sequence
                    .next_element_seed(NodeSeed {
                        scan: &mut *self.scan,
                        depth: self.depth + 1,
                    })?
                    .is_some()
            } else {
                sequence
                    .next_element_seed(OuterSeed {
                        place: self.place.position(index),
                        scan: &mut *self.scan,
                        depth: self.depth + 1,
                    })?
                    .is_some()
            };
            if !present {
                break;
            }
            index += 1;
        }
        Ok(())
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Id,
    Template,
    Title,
    Enabled,
    Property,
    Arguments,
    Pins,
    DynamicPins,
}
impl Field {
    fn key(key: &str) -> Option<Self> {
        match key {
            "id" => Some(Self::Id),
            "template" => Some(Self::Template),
            "title" => Some(Self::Title),
            "enabled" => Some(Self::Enabled),
            "property" => Some(Self::Property),
            "format_text_arguments" => Some(Self::Arguments),
            "pins" => Some(Self::Pins),
            "dynamic_pins" => Some(Self::DynamicPins),
            _ => None,
        }
    }
    fn position(index: usize) -> Option<Self> {
        [
            Self::Id,
            Self::Template,
            Self::Title,
            Self::Enabled,
            Self::Property,
            Self::Arguments,
            Self::Pins,
            Self::DynamicPins,
        ]
        .get(index)
        .copied()
    }
    fn bit(self) -> u16 {
        1 << self as u16
    }
}
#[derive(Default)]
struct NodeProbe {
    template: Option<NodeTemplate>,
    title: Option<u64>,
    property: Option<RawJsonShape>,
    record: RawJsonShape,
    pins: u64,
    dynamic_pins: u64,
    property_sequence: bool,
    seen: u16,
}
impl NodeProbe {
    fn shape<D: serde::de::Error>(self, sequence: bool) -> Result<RawNodeRowShape, D> {
        let required = Field::Id.bit()
            | Field::Template.bit()
            | Field::Title.bit()
            | Field::Enabled.bit()
            | Field::Property.bit()
            | Field::Arguments.bit()
            | Field::Pins.bit();
        if self.seen & required != required {
            return Err(D::custom("node row source misses a required current field"));
        }
        Ok(RawNodeRowShape {
            template: self
                .template
                .ok_or_else(|| D::custom("node row template is missing"))?,
            title_utf8: self
                .title
                .ok_or_else(|| D::custom("node row title must be text"))?,
            property: self
                .property
                .ok_or_else(|| D::custom("node row property is missing"))?,
            record: self.record,
            dynamic_pins: self.dynamic_pins,
            persistent_pins: self.pins,
            record_sequence: sequence,
            property_sequence: self.property_sequence,
        })
    }
}
struct NodeSeed<'a, 'b, F, E> {
    scan: &'a mut Scan<'b, F, E>,
    depth: usize,
}
struct NodeKey<'a> {
    record: &'a mut RawJsonShape,
}
impl<'de> DeserializeSeed<'de> for NodeKey<'_> {
    type Value = Field;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Field, D::Error> {
        deserializer.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for NodeKey<'_> {
    type Value = Field;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a current NodeData field")
    }
    fn visit_str<D: serde::de::Error>(self, field: &str) -> Result<Field, D> {
        self.record.string(field.len()).map_err(D::custom)?;
        Field::key(field).ok_or_else(|| D::custom("unknown current NodeData field"))
    }
}
fn read_field<'de, A: FieldAccess<'de>>(
    field: Field,
    probe: &mut NodeProbe,
    access: &mut A,
    depth: usize,
) -> Result<(), A::Error> {
    if probe.seen & field.bit() != 0 {
        return Err(serde::de::Error::custom("duplicate current NodeData field"));
    }
    probe.seen |= field.bit();
    match field {
        Field::Template => {
            probe.template = Some(access.seed(TemplateSeed {
                shape: &mut probe.record,
            })?);
        }
        Field::Title => {
            probe.title = Some(access.seed(TitleSeed {
                shape: &mut probe.record,
            })?);
        }
        _ => {
            let mut shape = RawJsonShape::default();
            let kind = access.seed(ShapeSeed {
                shape: &mut shape,
                depth,
            })?;
            probe
                .record
                .merge(shape)
                .map_err(serde::de::Error::custom)?;
            match field {
                Field::Property => {
                    probe.property = Some(shape);
                    probe.property_sequence = matches!(kind, JsonKind::Sequence(_));
                }
                Field::Pins | Field::DynamicPins => {
                    let JsonKind::Sequence(count) = kind else {
                        return Err(serde::de::Error::custom(
                            "node pin fields must be sequences",
                        ));
                    };
                    if field == Field::Pins {
                        probe.pins = count;
                    } else {
                        probe.dynamic_pins = count;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
trait FieldAccess<'de> {
    type Error: serde::de::Error;
    fn seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Self::Error>;
}
struct MapField<'a, M>(&'a mut M);
impl<'de, M: MapAccess<'de>> FieldAccess<'de> for MapField<'_, M> {
    type Error = M::Error;
    fn seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Self::Error> {
        self.0.next_value_seed(seed)
    }
}
struct SeqField<'a, S>(&'a mut S);
impl<'de, S: SeqAccess<'de>> FieldAccess<'de> for SeqField<'_, S> {
    type Error = S::Error;
    fn seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Self::Error> {
        self.0.next_element_seed(seed)?.ok_or_else(|| {
            serde::de::Error::custom("current node sequence ends before required fields")
        })
    }
}
impl<'de, F: FnMut(SchemaPreparationCost) -> Result<(), E>, E> DeserializeSeed<'de>
    for NodeSeed<'_, '_, F, E>
{
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        if self.depth >= 128 {
            return Err(serde::de::Error::custom(
                "node record depth budget exceeded",
            ));
        }
        deserializer.deserialize_any(self)
    }
}
impl<'de, F: FnMut(SchemaPreparationCost) -> Result<(), E>, E> Visitor<'de>
    for NodeSeed<'_, '_, F, E>
{
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a current NodeData record")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut probe = NodeProbe::default();
        probe.record.value().map_err(serde::de::Error::custom)?;
        probe.record.containers = 1;
        while let Some(field) = map.next_key_seed(NodeKey {
            record: &mut probe.record,
        })? {
            probe.record.entries = probe
                .record
                .entries
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("node row entries overflow"))?;
            read_field(field, &mut probe, &mut MapField(&mut map), self.depth + 1)?;
        }
        self.scan.fold(probe.shape(false)?)
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut sequence: S) -> Result<(), S::Error> {
        let mut probe = NodeProbe::default();
        probe.record.value().map_err(serde::de::Error::custom)?;
        probe.record.containers = 1;
        // First seven fields are required by current NodeData. The eighth is
        // defaulted dynamic_pins and may be absent, just as owning serde permits.
        for index in 0..7 {
            read_field(
                Field::position(index).expect("current required NodeData position"),
                &mut probe,
                &mut SeqField(&mut sequence),
                self.depth + 1,
            )?;
            probe.record.items += 1;
        }
        let mut shape = RawJsonShape::default();
        if let Some(kind) = sequence.next_element_seed(ShapeSeed {
            shape: &mut shape,
            depth: self.depth + 1,
        })? {
            let JsonKind::Sequence(count) = kind else {
                return Err(serde::de::Error::custom(
                    "node dynamic pins must be a sequence",
                ));
            };
            probe.dynamic_pins = count;
            probe
                .record
                .merge(shape)
                .map_err(serde::de::Error::custom)?;
            probe.record.items += 1;
        }
        if sequence.next_element::<IgnoredAny>()?.is_some() {
            return Err(serde::de::Error::custom(
                "current NodeData sequence has extra fields",
            ));
        }
        self.scan.fold(probe.shape(true)?)
    }
}
struct TitleSeed<'a> {
    shape: &'a mut RawJsonShape,
}
impl<'de> DeserializeSeed<'de> for TitleSeed<'_> {
    type Value = u64;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<u64, D::Error> {
        deserializer.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for TitleSeed<'_> {
    type Value = u64;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the current author title")
    }
    fn visit_str<D: serde::de::Error>(self, value: &str) -> Result<u64, D> {
        self.shape.value().map_err(D::custom)?;
        self.shape.string(value.len()).map_err(D::custom)?;
        Ok(value.len() as u64)
    }
}
struct TemplateSeed<'a> {
    shape: &'a mut RawJsonShape,
}
impl<'de> DeserializeSeed<'de> for TemplateSeed<'_> {
    type Value = NodeTemplate;
    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<NodeTemplate, D::Error> {
        deserializer.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for TemplateSeed<'_> {
    type Value = NodeTemplate;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an actual registered node template tag")
    }
    fn visit_str<D: serde::de::Error>(self, value: &str) -> Result<NodeTemplate, D> {
        self.shape.value().map_err(D::custom)?;
        self.shape.string(value.len()).map_err(D::custom)?;
        NodeTemplate::deserialize(serde::de::value::StrDeserializer::<D>::new(value))
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<NodeTemplate, M::Error> {
        self.shape.value().map_err(serde::de::Error::custom)?;
        self.shape.containers += 1;
        let template = map
            .next_key_seed(TemplateKey { shape: self.shape })?
            .ok_or_else(|| serde::de::Error::custom("empty node template enum object"))?;
        map.next_value_seed(UnitSeed { shape: self.shape })?;
        self.shape.entries += 1;
        if map.next_key::<IgnoredAny>()?.is_some() {
            return Err(serde::de::Error::custom(
                "node template enum object has extra entries",
            ));
        }
        Ok(template)
    }
}
struct TemplateKey<'a> {
    shape: &'a mut RawJsonShape,
}
impl<'de> DeserializeSeed<'de> for TemplateKey<'_> {
    type Value = NodeTemplate;
    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<NodeTemplate, D::Error> {
        deserializer.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for TemplateKey<'_> {
    type Value = NodeTemplate;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an actual unit template variant")
    }
    fn visit_str<D: serde::de::Error>(self, value: &str) -> Result<NodeTemplate, D> {
        self.shape.string(value.len()).map_err(D::custom)?;
        NodeTemplate::deserialize(serde::de::value::StrDeserializer::<D>::new(value))
    }
}
struct UnitSeed<'a> {
    shape: &'a mut RawJsonShape,
}
impl<'de> DeserializeSeed<'de> for UnitSeed<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_unit(self)
    }
}
impl<'de> Visitor<'de> for UnitSeed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a unit node template variant")
    }
    fn visit_unit<D: serde::de::Error>(self) -> Result<(), D> {
        self.shape.value().map_err(D::custom)?;
        self.shape.scalar().map_err(D::custom)
    }
}
#[derive(Clone, Copy)]
enum JsonKind {
    Scalar,
    Sequence(u64),
    Map,
}
struct ShapeSeed<'a> {
    shape: &'a mut RawJsonShape,
    depth: usize,
}
impl<'de> DeserializeSeed<'de> for ShapeSeed<'_> {
    type Value = JsonKind;
    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<JsonKind, D::Error> {
        if self.depth >= 128 {
            return Err(serde::de::Error::custom(
                "node property shape depth budget exceeded",
            ));
        }
        self.shape.value().map_err(serde::de::Error::custom)?;
        deserializer.deserialize_any(self)
    }
}
struct ShapeKey<'a>(&'a mut RawJsonShape);
impl<'de> DeserializeSeed<'de> for ShapeKey<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for ShapeKey<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a property map key")
    }
    fn visit_str<D: serde::de::Error>(self, value: &str) -> Result<(), D> {
        self.0.string(value.len()).map_err(D::custom)
    }
}
impl<'de> Visitor<'de> for ShapeSeed<'_> {
    type Value = JsonKind;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a bounded property value")
    }
    fn visit_unit<D: serde::de::Error>(self) -> Result<JsonKind, D> {
        self.shape.scalar().map_err(D::custom)?;
        Ok(JsonKind::Scalar)
    }
    fn visit_bool<D: serde::de::Error>(self, _: bool) -> Result<JsonKind, D> {
        self.visit_unit()
    }
    fn visit_i64<D: serde::de::Error>(self, _: i64) -> Result<JsonKind, D> {
        self.visit_unit()
    }
    fn visit_u64<D: serde::de::Error>(self, _: u64) -> Result<JsonKind, D> {
        self.visit_unit()
    }
    fn visit_f64<D: serde::de::Error>(self, _: f64) -> Result<JsonKind, D> {
        self.visit_unit()
    }
    fn visit_str<D: serde::de::Error>(self, value: &str) -> Result<JsonKind, D> {
        self.shape.string(value.len()).map_err(D::custom)?;
        Ok(JsonKind::Scalar)
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut sequence: S) -> Result<JsonKind, S::Error> {
        self.shape.containers = self
            .shape
            .containers
            .checked_add(1)
            .ok_or_else(|| serde::de::Error::custom("row container count overflow"))?;
        let mut count = 0u64;
        while sequence
            .next_element_seed(ShapeSeed {
                shape: &mut *self.shape,
                depth: self.depth + 1,
            })?
            .is_some()
        {
            count = count
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("row item count overflow"))?;
        }
        self.shape.items = self
            .shape
            .items
            .checked_add(count)
            .ok_or_else(|| serde::de::Error::custom("row item count overflow"))?;
        Ok(JsonKind::Sequence(count))
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<JsonKind, M::Error> {
        self.shape.containers = self
            .shape
            .containers
            .checked_add(1)
            .ok_or_else(|| serde::de::Error::custom("row container count overflow"))?;
        let mut count = 0u64;
        while map.next_key_seed(ShapeKey(&mut *self.shape))?.is_some() {
            map.next_value_seed(ShapeSeed {
                shape: &mut *self.shape,
                depth: self.depth + 1,
            })?;
            count = count
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("row entry count overflow"))?;
        }
        self.shape.entries = self
            .shape
            .entries
            .checked_add(count)
            .ok_or_else(|| serde::de::Error::custom("row entry count overflow"))?;
        Ok(JsonKind::Map)
    }
}
/// The caller passes the same immutable Env schema identity used to prepare its
/// actual registry plans. Scanner work/scratch is charged before parsing. This
/// returns only numbers; normal domain decode still checks identity/semantics
/// and rejects strict-map nested sequence spellings it has never accepted.
pub(crate) fn scan_node_row_shapes<E>(
    bytes: &[u8],
    root: RowRawRoot,
    schemas: &RecordRowSchemas,
    identity: SchemaSourceIdentity<'_>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<RawRowAggregate, RowBuildError<E>> {
    let len = bytes.len() as u64;
    let work = len
        .checked_mul(32)
        .ok_or(RowBuildError::Source("row scanner work overflow"))?;
    let stage = len
        .checked_mul(2)
        .and_then(|n| n.checked_add(512))
        .ok_or(RowBuildError::Source("row scanner scratch overflow"))?;
    reserve(SchemaPreparationCost {
        work_units: work,
        staged_bytes: stage,
        resident_bytes: 0,
    })
    .map_err(RowBuildError::Reservation)?;
    reserve(SchemaPreparationCost {
        work_units: identity.namespace.len() as u64 + size_of::<SchemaSourceIdentity<'_>>() as u64,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    if !schemas.matches(identity) {
        return Err(RowBuildError::Source(
            "row raw source uses a different prepared schema identity",
        ));
    }
    let mut scan = Scan {
        schemas,
        reserve: &mut reserve,
        original_error: None,
        aggregate: RawRowAggregate::default(),
    };
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    let place = match root {
        RowRawRoot::Program => Place::Program,
        RowRawRoot::Library => Place::Library,
        RowRawRoot::Definition => Place::Definition,
    };
    let result = OuterSeed {
        place,
        scan: &mut scan,
        depth: 0,
    }
    .deserialize(&mut decoder)
    .and_then(|_| decoder.end());
    if let Some(error) = scan.original_error {
        return Err(error);
    }
    result.map_err(|_| RowBuildError::Source("invalid current node row source grammar"))?;
    Ok(scan.aggregate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action_schema_source::{ActionSchemaFlavor, current_source};
    use crate::node_row_schema_plan::{prepare_record_schemas, records_upper};
    use crate::node_row_source::{
        NodeRecordView, NodeRowSource, RegistryRowSchemaSource, RowOverrides,
        measure_node_row_prepared, prepare_row_schema,
    };
    use crate::{BlueprintNodeRegistry, GraphTarget, NodeData, NodeId, NodeProperty};
    fn raw(byte: u8) -> cell_id::CellId {
        cell_id::CellId::from_bytes([byte; 16]).unwrap()
    }
    #[test]
    fn actual_registry_plans_cover_current_map_and_node_sequence_shapes_including_some_slots() {
        let registry = BlueprintNodeRegistry::new();
        let actions = current_source(ActionSchemaFlavor::Behavior);
        let prepared = prepare_row_schema(actions, &crate::schema_environment::layout, |_| {
            Ok::<_, ()>(())
        })
        .unwrap();
        let source = RegistryRowSchemaSource {
            registry: &registry,
            schema: &prepared,
            layout: &crate::schema_environment::layout,
            schema_id_seed: NodeId::from_raw(raw(101)),
        };
        let schemas = prepare_record_schemas(&source, |_| Ok::<_, ()>(())).unwrap();
        let mut definition =
            crate::BlueprintDefinition::new(blueprint_definition::DefinitionId::from_raw(raw(102)));
        let graph_id = blueprint_definition::GraphId::from_raw(raw(103));
        let mut data = crate::GraphData::default();
        for (index, declaration) in registry.definitions().iter().enumerate() {
            let mut node = NodeData::new(
                NodeId::from_raw(raw((index + 1) as u8)),
                declaration.template,
            );
            node.title = "actual \"decoded\"\nUnicode 标题".into();
            match &mut node.property {
                NodeProperty::Variable(value) => {
                    *value = Some(blueprint_definition::VariableId::from_raw(raw(90)))
                }
                NodeProperty::Local(value) => {
                    *value = Some(blueprint_definition::LocalVariableId::from_raw(raw(91)))
                }
                NodeProperty::Binding(value) => {
                    *value = Some(blueprint_definition::BindingId::from_raw(raw(92)))
                }
                NodeProperty::Event(value) => {
                    *value = Some(blueprint_definition::EventId::from_raw(raw(93)))
                }
                NodeProperty::Export(value) => {
                    *value = Some(blueprint_definition::ExportId::from_raw(raw(94)))
                }
                NodeProperty::PublicInterface(value) => {
                    value.import = Some(blueprint_definition::ImportId::from_raw(raw(95)));
                    value.event = Some(blueprint_definition::EventId::from_raw(raw(96)));
                }
                NodeProperty::LibraryCall(value) => {
                    value.import = Some(blueprint_definition::LibraryImportId::from_raw(raw(97)));
                    value.function_id = "unregistered_sdk_name_not_a_budget_rule".into();
                    value.parameter_overrides.insert(
                        blueprint_definition::FieldId::from_raw(raw(98)),
                        blueprint_definition::AuthorValue::Text("opaque \"text\"\n".repeat(64)),
                    );
                }
                _ => {}
            }
            data.nodes.push(node);
        }
        definition.graphs.push(crate::GraphDefinition {
            locals: vec![],
            id: graph_id,
            name: "rows".into(),
            data,
        });
        let original = serde_json::to_value(&definition).unwrap();
        let fields = [
            "id",
            "template",
            "title",
            "enabled",
            "property",
            "format_text_arguments",
            "pins",
            "dynamic_pins",
        ];
        let mut sequences = original.clone();
        for node in sequences["graphs"][0]["data"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            let sequence = fields
                .iter()
                .map(|field| {
                    node.get(*field)
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!([]))
                })
                .collect::<Vec<_>>();
            *node = serde_json::Value::Array(sequence);
        }
        // These current NodeData sequence spellings really deserialize through
        // the current owning DTO; scanner support does not add a compatibility reader.
        let _: crate::BlueprintDefinition = serde_json::from_value(sequences.clone()).unwrap();
        for value in [original, sequences] {
            let bytes = serde_json::to_vec(&value).unwrap();
            let aggregate = scan_node_row_shapes(
                &bytes,
                RowRawRoot::Definition,
                &schemas,
                actions.identity,
                |_| Ok::<_, ()>(()),
            )
            .unwrap();
            assert_eq!(
                aggregate.records,
                definition.graphs[0].data.nodes.len() as u64
            );
            let mut actual_work = 0;
            let mut actual_stage = 0;
            let mut canonical_records = 0;
            let mut canonical_properties = 0;
            for node in &definition.graphs[0].data.nodes {
                let compact = serde_json::to_vec(node).unwrap().len() as u64;
                canonical_records += compact;
                canonical_properties += serde_json::to_vec(&node.property).unwrap().len() as u64;
                let row = NodeRowSource {
                    document: raw(100),
                    graph: GraphTarget::Definition {
                        definition: definition.id,
                        graph: graph_id,
                    },
                    node: NodeRecordView::from_author(node),
                    geometry: [0.; 4],
                    selected: false,
                    registry: registry.definition(node.template),
                    definition: Some(&definition),
                    signature_lookup: None,
                    actions: &actions,
                    overrides: RowOverrides::default(),
                    record_compact_upper: compact,
                };
                measure_node_row_prepared(
                    &row,
                    &prepared,
                    &crate::schema_environment::layout,
                    |cost| {
                        actual_work += cost.work_units;
                        actual_stage += cost.staged_bytes;
                        Ok::<_, ()>(())
                    },
                )
                .unwrap();
            }
            let upper = records_upper(aggregate);
            assert!(
                aggregate.record_canonical >= canonical_records
                    && aggregate.property_canonical >= canonical_properties,
                "normalized={aggregate:?} record={canonical_records} property={canonical_properties}"
            );
            assert!(
                upper.work_units >= actual_work && upper.staged_bytes >= actual_stage,
                "upper={upper:?} work={actual_work} stage={actual_stage}"
            );
        }
    }
    #[test]
    fn raw_scanner_keeps_original_budget_error_and_rejects_missing_actual_descriptor() {
        let registry = BlueprintNodeRegistry::new();
        let actions = current_source(ActionSchemaFlavor::Behavior);
        let prepared = prepare_row_schema(actions, &crate::schema_environment::layout, |_| {
            Ok::<_, ()>(())
        })
        .unwrap();
        let source = RegistryRowSchemaSource {
            registry: &registry,
            schema: &prepared,
            layout: &crate::schema_environment::layout,
            schema_id_seed: NodeId::from_raw(raw(101)),
        };
        let schemas = prepare_record_schemas(&source, |_| Ok::<_, ()>(())).unwrap();
        assert!(matches!(
            scan_node_row_shapes(
                b"invalid",
                RowRawRoot::Definition,
                &schemas,
                actions.identity,
                |_| Err(77u8)
            ),
            Err(RowBuildError::Reservation(77))
        ));
        let missing = br#"{"graphs":[{"data":{"nodes":[{"id":"bad","title":"x","enabled":true,"property":{"kind":"none"},"format_text_arguments":1,"pins":[]}]}}]}"#;
        assert!(
            scan_node_row_shapes(
                missing,
                RowRawRoot::Definition,
                &schemas,
                actions.identity,
                |_| Ok::<_, ()>(())
            )
            .is_err()
        );
    }
}
