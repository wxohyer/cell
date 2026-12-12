//! `Working` 与 `BlueprintWorkingDefinition` 的 UI 校验预算与符号引脚度量实现。

use super::*;

impl Working {
    pub(in super::super) fn current_published_metadata_size(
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
    pub(in super::super) fn library_epoch_update_upper_from(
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
pub(in super::super) fn ui_validation_upper(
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
    pub(in super::super) fn newborn_family_upper(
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

pub(in super::super) fn symbolic_pin_reference_metrics(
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
pub(in super::super) fn sequence_shape_native(
    s: BlueprintDefinitionWitnessShape,
) -> Result<u64, ProjectCommandError> {
    let mul = |x: u64, y: u64| {
        x.checked_mul(y)
            .ok_or_else(|| invalid("symbolic owning shape overflow"))
    };
    let width = size_of::<PinDefinition>()
        .max(size_of::<AuthorValue>())
        .max(size_of::<SemanticValue>())
        .max(size_of::<NodeData>());
    let branches = sum(&[s.objects, s.fields / cost_math::BTREE_MIN_ENTRIES])?;
    let map = mul(
        branches,
        cost_math::btree_node_bytes_for_width(width + size_of::<String>()),
    )?;
    let width = width as u64;
    sum(&[
        width,
        mul(s.compact_bytes, 2)?,
        mul(s.strings, 64)?,
        mul(s.items, 4 * width + 64)?,
        mul(s.arrays, 64)?,
        map,
    ])
}
pub(in super::super) fn sequence_nominal_comparison(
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
