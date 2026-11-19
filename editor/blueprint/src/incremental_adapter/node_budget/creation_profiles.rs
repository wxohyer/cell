//! One map of actual semantic-provider creation metrics, prepared under the
//! original environment budget. Opening a document borrows this immutable map;
//! it never constructs default nodes/editors again to discover their cost.
use super::*;
use crate::action_schema_source::{
    ActionSchemaFlavor, ActionSchemaSource, OperationSource, SchemaPreparationCost,
    SchemaSourceIdentity, current_source,
};
use crate::node_row_source::{
    NodeRecordView, NodeRowSource, RowOverrides, measure_node_row_prepared, prepare_row_schema,
};
use crate::pin_row_source::{
    PinConnections, PinRowSource, measure_pin_row, prepare_pin_row_schema,
};
fn default_error(
    error: blueprint_definition::DefaultNodeBuildError<ProjectCommandError>,
) -> ProjectCommandError {
    match error {
        blueprint_definition::DefaultNodeBuildError::Reservation(error) => error,
        blueprint_definition::DefaultNodeBuildError::Definition(error) => {
            invalid(error.to_string())
        }
    }
}
fn reserve_default(
    reserve: &mut impl FnMut(SchemaPreparationCost) -> Result<(), ProjectCommandError>,
    c: blueprint_definition::DefaultNodePreparationCost,
) -> Result<(), ProjectCommandError> {
    reserve(SchemaPreparationCost {
        work_units: c.work_units,
        staged_bytes: c.staged_bytes,
        resident_bytes: c.resident_bytes,
    })
}
pub(super) fn family_header(rows: usize) -> Result<u64, ProjectCommandError> {
    sum(&[
        size_of::<cell_semantics::SemanticSnapshot>() as u64 + 32,
        2 * "cell.blueprint".len() as u64 + 32,
        128,
        (rows as u64)
            .checked_mul(4 * size_of::<cell_semantics::SemanticNode>() as u64)
            .ok_or_else(|| invalid("creation family slots overflow"))?,
    ])
}
pub(super) fn prepare(
    registry: &BlueprintNodeRegistry,
    row_schema: &crate::node_row_source::PreparedRowSchema<'static>,
    pin_schema: &crate::pin_row_source::PinRowSchema<'static>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), ProjectCommandError>,
) -> Result<Arc<BTreeMap<String, CreateProfile>>, ProjectCommandError> {
    // Canonical typed-ID formatting has invariant widths. This identity exists
    // only inside the numeric factory and never enters an author document.
    let raw = cell_id::CellId::from_bytes([1; 16]).expect("non-nil schema identity");
    let definition = BlueprintDefinition::new(DefinitionId::from_raw(raw));
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: GraphId::from_raw(raw),
    };
    let actions = current_source(ActionSchemaFlavor::Behavior);
    let raw_operations = [
        "blueprint.node_explain",
        "blueprint.node_move",
        "blueprint.node_clone",
        "blueprint.property_set",
        "blueprint.node_delete",
        "blueprint.library_call_rebind",
        "blueprint.library_error_mode",
        "blueprint.pin_connect",
        "blueprint.pin_disconnect",
    ]
    .map(|operation| OperationSource {
        target_kinds: &[],
        action: crate::action_schema_source::raw_action_source(operation)
            .expect("declared projection action"),
    });
    let segments: &[&[OperationSource<'_>]] = &[&raw_operations];
    let raw_actions = ActionSchemaSource {
        flavor: ActionSchemaFlavor::Custom,
        identity: SchemaSourceIdentity {
            namespace: "cell.blueprint.creation.raw-projection",
            generation: 1,
            schema: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            rules: 1,
        },
        domain: "cell.blueprint",
        segments,
    };
    let raw_schema = prepare_row_schema(
        raw_actions,
        &crate::schema_environment::layout,
        &mut reserve,
    )
    .map_err(super::super::node_projection_metrics::row_error)?;
    let raw_pin_schema = prepare_pin_row_schema(
        &raw_actions,
        &crate::schema_environment::layout,
        &mut reserve,
    )
    .map_err(super::super::node_projection_metrics::row_error)?;
    let arc =
        size_of::<BTreeMap<String, CreateProfile>>() as u64 + 2 * size_of::<usize>() as u64 + 64;
    reserve(SchemaPreparationCost {
        work_units: arc,
        staged_bytes: arc,
        resident_bytes: arc,
    })?;
    let mut profiles = BTreeMap::new();
    for descriptor in registry.definitions() {
        let source = NodeData::default_source(NodeId::from_raw(raw), descriptor.template);
        let measured = blueprint_definition::measure_default_node(&source, |c| {
            reserve_default(&mut reserve, c)
        })
        .map_err(default_error)?;
        let metrics = measured.metrics();
        let node = blueprint_definition::try_materialize_default_node(measured, |c| {
            reserve_default(&mut reserve, c)
        })
        .map_err(default_error)?;
        // The source has prepaid this exact current record. Its owning visitor
        // may stream one formatted typed ID at a time, bounded by its wire.
        reserve(SchemaPreparationCost {
            work_units: metrics
                .compact_bytes
                .checked_mul(4)
                .ok_or_else(|| invalid("default record metric work overflow"))?,
            staged_bytes: metrics
                .compact_bytes
                .checked_mul(2)
                .and_then(|n| n.checked_add(32))
                .ok_or_else(|| invalid("default scalar scratch overflow"))?,
            resident_bytes: 0,
        })?;
        let node_native = native(&node, true)?;
        let size = descriptor.template.default_size_array();
        let row = NodeRowSource {
            document: raw,
            graph,
            node: NodeRecordView::from_author(&node),
            geometry: [0., 0., size[0], size[1]],
            selected: false,
            registry: descriptor,
            definition: Some(&definition),
            signature_lookup: None,
            actions: &actions,
            overrides: RowOverrides::default(),
            record_compact_upper: metrics.compact_bytes,
        };
        let normalized = measure_node_row_prepared(
            &row,
            row_schema,
            &crate::schema_environment::layout,
            &mut reserve,
        )
        .map_err(super::super::node_projection_metrics::row_error)?
        .metrics();
        let raw_row = NodeRowSource {
            definition: None,
            actions: &raw_actions,
            ..row
        };
        let raw_node = measure_node_row_prepared(
            &raw_row,
            &raw_schema,
            &crate::schema_environment::layout,
            &mut reserve,
        )
        .map_err(super::super::node_projection_metrics::row_error)?
        .metrics();
        let mut family = sum(&[family_header(node.pins.len() + 1)?, normalized.native_bytes])?;
        #[cfg(test)]
        let mut raw_family = sum(&[family_header(node.pins.len() + 1)?, raw_node.native_bytes])?;
        let mut pin_row = 0;
        for (index, pin) in node.pins.iter().enumerate() {
            let port = node
                .pin(index)
                .ok_or_else(|| invalid("default source Pin layout differs"))?;
            let source = PinRowSource {
                document: raw,
                graph,
                node: node.id,
                pin: *pin,
                enabled: node.enabled,
                port,
                connections: PinConnections::None,
                schema: pin_schema,
            };
            let normalized = measure_pin_row(&source, &mut reserve)
                .map_err(super::super::node_projection_metrics::row_error)?
                .metrics();
            let source = PinRowSource {
                schema: &raw_pin_schema,
                ..source
            };
            let raw_row = measure_pin_row(&source, &mut reserve)
                .map_err(super::super::node_projection_metrics::row_error)?
                .metrics();
            family = sum(&[family, normalized.native_bytes])?;
            #[cfg(test)]
            {
                raw_family = sum(&[raw_family, raw_row.native_bytes])?;
            }
            pin_row = pin_row
                .max(normalized.native_bytes)
                .max(normalized.compact_bytes)
                .max(raw_row.native_bytes)
                .max(raw_row.compact_bytes);
        }
        let n = profiles.len() + 1;
        let leaf = (11 * (size_of::<String>() + size_of::<CreateProfile>())
            + 12 * size_of::<usize>()
            + 256) as u64;
        let levels = u64::from(usize::BITS - n.max(1).leading_zeros());
        let path = leaf
            .checked_mul(2 * (levels + 1))
            .ok_or_else(|| invalid("creation profile path overflow"))?;
        let key = descriptor.kind.as_str();
        let key_native = (key.len() as u64)
            .checked_mul(2)
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| invalid("creation profile key overflow"))?;
        reserve(SchemaPreparationCost {
            work_units: sum(&[
                path,
                (key.len() as u64)
                    .checked_mul(2 * levels)
                    .ok_or_else(|| invalid("creation profile lookup overflow"))?,
            ])?,
            staged_bytes: sum(&[path, key_native])?,
            resident_bytes: sum(&[path, key_native])?,
        })?;
        profiles.insert(
            key.to_owned(),
            CreateProfile {
                witness: BlueprintDefinitionWitnessShape::from_value(&node)?,
                node: node_native,
                family,
                #[cfg(test)]
                raw_family,
                node_row: normalized.native_bytes.max(raw_node.native_bytes),
                pin_row,
                pins: node.pins.len(),
                wire: metrics
                    .compact_bytes
                    .checked_add(256)
                    .ok_or_else(|| invalid("creation wire overflow"))?,
            },
        );
    }
    Ok(Arc::new(profiles))
}

pub(super) fn retained(
    profiles: &BTreeMap<String, CreateProfile>,
) -> Result<u64, ProjectCommandError> {
    let mut native = sum(&[
        map::<String, CreateProfile>(profiles.len())?,
        size_of::<BTreeMap<String, CreateProfile>>() as u64 + 2 * size_of::<usize>() as u64 + 64,
    ])?;
    for key in profiles.keys() {
        native = sum(&[
            native,
            (key.len() as u64)
                .checked_mul(2)
                .and_then(|n| n.checked_add(32))
                .ok_or_else(|| invalid("profile retained key overflow"))?,
        ])?;
    }
    Ok(native)
}
