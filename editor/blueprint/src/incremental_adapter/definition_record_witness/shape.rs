//! Numeric shape of a canonical record. Count the exact owning codec once
//! as it writes to a byte sink. Quotes read the seven numbers, never the row.
use super::*;
use serde_json::ser::{CompactFormatter, Formatter};
use std::{cell::Cell, io, mem::size_of};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BlueprintDefinitionWitnessShape {
    pub records: u64,
    pub compact_bytes: u64,
    pub objects: u64,
    pub fields: u64,
    pub arrays: u64,
    pub items: u64,
    pub strings: u64,
}
impl BlueprintDefinitionWitnessShape {
    pub fn checked_add(self, other: Self) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            records: plus(self.records, other.records)?,
            compact_bytes: plus(self.compact_bytes, other.compact_bytes)?,
            objects: plus(self.objects, other.objects)?,
            fields: plus(self.fields, other.fields)?,
            arrays: plus(self.arrays, other.arrays)?,
            items: plus(self.items, other.items)?,
            strings: plus(self.strings, other.strings)?,
        })
    }
    pub fn scaled(self, n: u64) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            records: times(self.records, n)?,
            compact_bytes: times(self.compact_bytes, n)?,
            objects: times(self.objects, n)?,
            fields: times(self.fields, n)?,
            arrays: times(self.arrays, n)?,
            items: times(self.items, n)?,
            strings: times(self.strings, n)?,
        })
    }
    pub fn from_value<T: ?Sized + Serialize>(value: &T) -> Result<Self, ProjectCommandError> {
        let shape = Cell::new(Self {
            records: 1,
            ..Self::default()
        });
        struct Count(u64);
        impl io::Write for Count {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0 += bytes.len() as u64;
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        struct Measure<'a>(&'a Cell<BlueprintDefinitionWitnessShape>);
        macro_rules! visit{
            ($method:ident,$counter:ident $(,$arg:ident:$ty:ty)*)=>{
                fn $method<W:io::Write+?Sized>(&mut self,writer:&mut W,$($arg:$ty),*)->io::Result<()>{
                    let mut s=self.0.get();s.$counter+=1;self.0.set(s);
                    CompactFormatter.$method(writer,$($arg),*)
                }
            }
        }
        impl Formatter for Measure<'_> {
            visit!(begin_string, strings);
            visit!(begin_object, objects);
            visit!(begin_object_key,fields,first:bool);
            visit!(begin_array, arrays);
            visit!(begin_array_value,items,first:bool);
        }
        let mut sink = Count(0);
        value
            .serialize(&mut serde_json::Serializer::with_formatter(
                &mut sink,
                Measure(&shape),
            ))
            .map_err(|e| invalid(e.to_string()))?;
        Ok(Self {
            compact_bytes: sink.0,
            ..shape.get()
        })
    }
    /// Upper on this *actual* JSON shape. String contents occupy bytes but
    /// cannot cause an allocation for a nonexistent list, map, or map entry.
    pub fn upper(self) -> Result<Upper, ProjectCommandError> {
        // Persistent serde_json maps are B-trees with eleven keys per node.
        // Non-root nodes have >=5 entries; independent small maps need their
        // own roots. Empty maps allocate nothing. A Vec may grow to four
        // Value slots on its first push and then double. We include cumulative
        // growth as well as allocations for the owned string keys and values.
        let map_nodes = plus(self.objects.min(self.fields), self.fields / 5)?;
        let map_unit = (11 * (size_of::<String>() + size_of::<Value>())
            + 12 * size_of::<usize>()
            + 256) as u64;
        let maps = times(map_nodes, map_unit)?;
        let slots = plus(
            times(self.items, 4)?,
            times(self.arrays.min(self.items), 4)?,
        )?;
        let lists = plus(
            times(slots, size_of::<Value>() as u64)?,
            times(self.arrays, 64)?,
        )?;
        let text = plus(times(self.compact_bytes, 2)?, times(self.strings, 64)?)?;
        let dom = plus(maps, plus(lists, text)?)?;
        // Stable ordered endpoints encode <= four IDs per connection key.
        // Shape-independent costs per real row cover keys in lookup trees,
        // order repair, optional left/right Value envelopes and both diffs.
        let header = (12
            * (size_of::<Key>() + size_of::<Image>() + size_of::<Value>() + size_of::<usize>())
            + 2048) as u64;
        let anchors = times(self.records, 8 * header)?;
        let copies = times(dom, 4)?;
        let codec = times(self.compact_bytes, 32)?;
        let stage = plus(4096, plus(anchors, plus(copies, codec)?)?)?;
        Ok(Upper {
            work_units: plus(
                times(stage, 2)?,
                times(self.records, self.records.max(1).ilog2() as u64 * 64)?,
            )?,
            staged_bytes: stage,
            resident_bytes: stage,
        })
    }
}
impl BlueprintDefinitionWitnessShape {
    pub(in crate::program_adapter::incremental) fn from_raw_upper(
        raw: crate::node_row_schema_plan::RawJsonShape,
        compact_bytes: u64,
    ) -> Self {
        Self {
            compact_bytes,
            objects: raw.containers,
            arrays: raw.containers,
            fields: raw.entries,
            items: raw.items,
            strings: raw.strings,
            records: 1,
        }
    }
    pub(in crate::program_adapter::incremental) fn presentation_upper() -> Self {
        Self {
            compact_bytes: 384,
            objects: 1,
            fields: 2,
            arrays: 2,
            items: 4,
            strings: 2,
            records: 1,
        }
    }
    pub(in crate::program_adapter::incremental) fn wire_upper() -> Self {
        Self {
            compact_bytes: 256,
            objects: 1,
            fields: 4,
            strings: 8,
            records: 1,
            ..Self::default()
        }
    }
    pub(in crate::program_adapter::incremental) fn routes_upper(
        rows: u64,
        compact: u64,
    ) -> Result<Self, ProjectCommandError> {
        // One [x,y] point needs >=5 bytes. A long literal route name cannot
        // enlarge the actual route beyond the per-record geometry limit.
        let points = (compact / 5).min(times(rows, 256)?);
        Ok(Self {
            records: rows,
            compact_bytes: compact,
            objects: 2 * rows,
            fields: 8 * rows,
            arrays: rows + points,
            items: 3 * points,
            strings: 14 * rows,
        })
    }
}
impl BlueprintDefinitionWitnessShape {
    /// Inputs are already paid by encoded length. Borrow their real structure
    /// without copying or serializing a Value before the local reservation.
    pub fn raw_input(value: &Value, bytes: u64) -> Result<Self, ProjectCommandError> {
        fn visit(
            s: &mut BlueprintDefinitionWitnessShape,
            v: &Value,
            depth: usize,
        ) -> Result<(), ProjectCommandError> {
            if depth > 128 {
                return Err(invalid("witness wire nesting exceeds limit"));
            }
            match v {
                Value::Object(o) => {
                    s.objects += 1;
                    s.fields += o.len() as u64;
                    s.strings += o.len() as u64;
                    for v in o.values() {
                        visit(s, v, depth + 1)?;
                    }
                }
                Value::Array(a) => {
                    s.arrays += 1;
                    s.items += a.len() as u64;
                    for v in a {
                        visit(s, v, depth + 1)?;
                    }
                }
                Value::String(_) => s.strings += 1,
                _ => {}
            }
            Ok(())
        }
        let mut shape = Self {
            compact_bytes: bytes,
            ..Self::default()
        };
        visit(&mut shape, value, 0)?;
        Ok(shape)
    }
    pub fn request_values(
        r: &SemanticActionRequest,
        bytes: u64,
    ) -> Result<Self, ProjectCommandError> {
        fn visit(
            s: &mut BlueprintDefinitionWitnessShape,
            v: &SemanticValue,
            depth: usize,
        ) -> Result<(), ProjectCommandError> {
            if depth > 128 {
                return Err(invalid("witness arguments exceed depth limit"));
            }
            // Each semantic value has a tag and an optional payload field.
            s.objects += 1;
            s.fields += 2;
            s.strings += 3;
            match v {
                SemanticValue::List(l) => {
                    s.arrays += 1;
                    s.items += l.len() as u64;
                    for v in l {
                        visit(s, v, depth + 1)?;
                    }
                }
                SemanticValue::Object(o) => {
                    s.objects += 1;
                    s.fields += o.len() as u64;
                    s.strings += o.len() as u64;
                    for v in o.values() {
                        visit(s, v, depth + 1)?;
                    }
                }
                SemanticValue::Text(_) => s.strings += 1,
                SemanticValue::Reference(_) => {
                    s.objects += 2;
                    s.fields += 6;
                    s.strings += 12;
                }
                _ => {}
            }
            Ok(())
        }
        let mut shape = Self {
            compact_bytes: bytes,
            ..Self::default()
        };
        for v in r.arguments.values() {
            visit(&mut shape, v, 0)?;
        }
        Ok(shape)
    }
}

impl BlueprintDefinitionWitnessShape {
    /// Native ownership for an immutable, decoded public constructor row.
    /// Both types have closed serde contracts. The host counts its map-node,
    /// identity and outer resource payload separately from these nested fields.
    pub fn constructor_native(
        signature: &blueprint_definition::PublicInterfaceSignature,
        value: &blueprint_definition::AuthorValue,
    ) -> Result<u64, ProjectCommandError> {
        plus(
            node_budget::native(signature, true)?,
            node_budget::native(value, true)?,
        )
    }
}
