//! 蓝图文档打开阶段的流式形态解析（`Shape`/`Seed`）与规范/打开预算上界分析。

use super::*;

#[derive(Default, Clone, Copy)]
pub(super) struct Shape {
    pub(super) strings: u64,
    pub(super) items: u64,
    pub(super) entries: u64,
    pub(super) objects: u64,
    pub(super) item_inline: u64,
    pub(super) string_count: u64,
    pub(super) arrays: u64,
    pub(super) scalars: u64,
    pub(super) max_depth: usize,
    pub(super) wire_connections: u64,
    pub(super) wire_routes: u64,
    pub(super) wire_points: u64,
    pub(super) wire_route_points: u64,
    pub(super) wire_route_strings: u64,
    pub(super) wire_route_string_count: u64,
    pub(super) current_items: u64,
    pub(super) current_strings: u64,
    pub(super) current_presentation: current_members::OpeningPresentation,
    pub(super) nominal_keys: u64,
    pub(super) library_pin_type_tags: u64,
    pub(super) groups: u64,
    pub(super) group_members: u64,
}
// Current derive decoders accept both named fields and positional structs.
// These are the same owning field positions used by the existing row/signature
// raw scanners and property_scope_budget; collection arrays remain Other.
#[derive(Clone, Copy)]
pub(super) enum CurrentPlace {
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

pub(super) struct Seed<'a> {
    pub(super) shape: &'a mut Shape,
    pub(super) depth: usize,
    pub(super) array_item: bool,
    pub(super) points_array: bool,
    pub(super) current_members: bool,
    pub(super) place: CurrentPlace,
}
pub(super) struct ShapeKey<'a>(&'a mut Shape);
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
pub(in super::super) fn opening_upper_for(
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
#[cfg(test)]
pub(in super::super) fn opening_bound_after_reservation(
    bytes: &[u8],
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let environment = domain_environment::PreparedEnvironment::utility_only()?;
    opening_analysis(bytes, &environment, |_| Ok(())).map(|analysis| analysis.0)
}
#[derive(Clone, Copy)]
pub(in super::super) enum OpeningRoot {
    Program,
    PagedProgram,
    Definition,
}
impl OpeningRoot {
    pub(in super::super) fn has_headers(self) -> bool {
        matches!(self, Self::PagedProgram | Self::Definition)
    }
}
#[cfg(test)]
pub(in super::super) fn opening_analysis(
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
pub(in super::super) fn opening_analysis_for(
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
            OpeningRoot::Program | OpeningRoot::PagedProgram => CurrentPlace::Program,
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
        OpeningRoot::Program | OpeningRoot::PagedProgram => {
            signature_cache_budget::raw_program_counts_after_scan_reservation(bytes)?
        }
        OpeningRoot::Definition => {
            signature_cache_budget::raw_definition_counts_after_scan_reservation(bytes)?
        }
    };
    let headers = if root.has_headers() {
        signature_counts.header_opening_cost(shape.nominal_keys, shape.strings)?
    } else {
        Default::default()
    };
    let signature_cache =
        signature_cache_budget::cache_upper(signature_counts, environment.signature_sources())?;
    let raw_rows = crate::node_row_raw::scan_node_row_shapes(
        bytes,
        match root {
            OpeningRoot::Program | OpeningRoot::PagedProgram => {
                crate::node_row_raw::RowRawRoot::Program
            }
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
