//! Whole PropertyTopology's conservative incremental projection cost. All
//! variable totals come from the same SignatureRecipe; fixed row/codec data is
//! prepared by the actual PinRowSource. No node, operation or library name
//! selects a budget path. Existing outgoing relations are charged separately.
use super::*;
use blueprint_definition::SignatureShape;
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PropertyGrowthUpper {
    pub(super) work_units: u64,
    pub(super) staged_bytes: u64,
    pub(super) receipt_bytes: u64,
    pub(super) new_root_bytes: u64,
    pub(super) scope_author_bytes: u64,
    pub(super) scope_wire_bytes: u64,
}
impl PropertyGrowthUpper {
    pub(super) fn bound(
        self,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: self.work_units,
            staged_bytes: self.staged_bytes,
            resident_bytes: sum(&[self.receipt_bytes, self.new_root_bytes])?,
        })
    }
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("Pin projection multiplication overflow"))
}
fn text(bytes: u64) -> Result<u64, ProjectCommandError> {
    sum(&[mul(bytes, 2)?, 32])
}
fn buffer(bytes: u64) -> Result<u64, ProjectCommandError> {
    sum(&[mul(bytes, 4)?, 256])
}
fn row_error(
    error: crate::node_row_source::RowBuildError<ProjectCommandError>,
) -> ProjectCommandError {
    super::super::node_projection_metrics::row_error(error)
}
pub(super) fn context(
    state: &Working,
) -> Result<
    (
        crate::node_row_source::ReferenceProjection,
        crate::node_row_source::ReferenceProjection,
        u64,
    ),
    ProjectCommandError,
> {
    let document = state.base.asset.into_raw();
    let definition = state.base.document.definition();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: match &state.headers {
            Some(h) => h.graphs.iter().next().map(|(id, _)| *id),
            None => definition.graphs.first().map(|g| g.id),
        }
        .ok_or_else(|| invalid("current Pin source graph absent"))?,
    };
    // Only canonical typed-ID widths enter these counters; this identifier is
    // not emitted, installed or added to the known author inventory.
    let node = NodeId::from_raw(document);
    let pin = BlueprintPinId::from_raw(document);
    Ok((
        crate::node_row_source::measure_node_reference(document, graph, node, |_| {
            Ok::<_, ProjectCommandError>(())
        })
        .map_err(row_error)?,
        crate::node_row_source::measure_pin_reference(document, graph, node, pin, |_| {
            Ok::<_, ProjectCommandError>(())
        })
        .map_err(row_error)?,
        compact_count(&document)?,
    ))
}
fn semantic_rows(
    state: &Working,
    count: u64,
    ids: u64,
    labels: u64,
) -> Result<crate::pin_row_source::PinRowMetrics, ProjectCommandError> {
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("Pin schema environment missing"))?;
    let (node, pin, doc) = context(state)?;
    environment
        .pin_schema()
        .signature_upper(count, ids, labels, node, pin, doc)
        .map_err(invalid)
}
pub(super) fn upper(
    state: &Working,
    shape: SignatureShape,
) -> Result<PropertyGrowthUpper, ProjectCommandError> {
    if shape.pins == 0 {
        return Ok(Default::default());
    }
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("Pin schema environment missing"))?;
    let count = shape.pins;
    let effective_labels = sum(&[shape.label_bytes, shape.id_bytes])?; // empty label falls back to id
    let (node_ref, pin_ref, document_width) = context(state)?;
    let rows = environment
        .pin_schema()
        .signature_direction_upper(
            count,
            shape.inputs,
            shape.outputs,
            shape.id_bytes,
            effective_labels,
            node_ref,
            pin_ref,
            document_width,
        )
        .map_err(invalid)?;
    let definitions = environment
        .pin_definition_schema()
        .upper(count, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    let pin = BlueprintPinId::from_raw(state.base.asset.into_raw());
    let pin_wire = compact_count(&pin)?;
    let author_native = environment
        .pin_definition_schema()
        .author_upper(count, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    let json_native = environment
        .pin_definition_schema()
        .json_upper(count, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    // Both author sequence slots, real fixed codec metadata, and the two
    // variable text fields. The first nonempty pins/dynamic_pins arrays each
    // introduce the existing Native sequence guard once for this touched node.
    let author = sum(&[
        mul(
            count,
            (4 * (size_of::<PinDefinition>() + size_of::<BlueprintPinId>()) + 2 * 128) as u64,
        )?,
        author_native,
        mul(count, text(pin_wire)?)?,
        2 * 512,
    ])?;
    let wire = sum(&[
        definitions,
        mul(count, pin_wire + 2)?,
        r#","dynamic_pins":[]"#.len() as u64,
    ])?;
    // Pretty indentation is two bytes at each of the thirteen closed Program
    // owner levels. One line per compact token is conservative for this codec.
    let pretty = sum(&[
        wire,
        environment
            .pin_definition_schema()
            .pretty_extra(count, 2 * 13)
            .map_err(invalid)?,
        mul(count, 2 * (2 * 13 + 1))?,
        2 * (2 * 13 + 1),
    ])?;
    let owning = sum(&[
        json_native,
        mul(count, (8 * size_of::<serde_json::Value>() + 256) as u64)?,
        mul(count, text(pin_wire)?)?,
    ])?;
    let identity = mul(count, node_insert::pin_identity_entry_upper()?)?;
    let diff_buffer = buffer(sum(&[rows.compact_bytes, mul(wire, 12)?])?)?;
    let record_strings = text(wire)?;
    let program = buffer(pretty)?;
    #[cfg(test)]
    eprintln!(
        "PIN_GROWTH_COMPONENTS count={} inputs={} outputs={} row_native={} row_work={} author={} json={} wire={} pretty={} generated={} work_author={} work_wire={} work_pretty={} work_rows={} work_generated={}",
        count,
        shape.inputs,
        shape.outputs,
        rows.native_bytes,
        rows.work_units,
        author,
        json_native,
        wire,
        pretty,
        shape.generated_work,
        54 * author,
        74 * wire,
        40 * pretty,
        18 * rows.work_units,
        54 * shape.generated_work
    );
    let sort_nodes = sum(&[
        state.indexes().live_count() as u64,
        state.indexes().live_pin_count() as u64,
        shape.pins,
        state
            .signature_metrics
            .as_ref()
            .ok_or_else(|| invalid("sort source metadata missing"))?
            .sort_metadata_nodes(),
    ])?;
    let log = u64::from(u64::BITS - sort_nodes.max(1).leading_zeros());
    // Pinned stable-sort convention: four N*ceil(log2 N) comparisons plus a
    // linear run scan. Current Blueprint reference paths use fixed typed IDs;
    // the Pin path is the longest reference key in this complete projection.
    let comparisons = sum(&[mul(mul(sort_nodes, log)?, 4)?, sort_nodes])?;
    let compare_bytes = 2
        * (pin_ref.path_bytes + "blueprint.pin".len() as u64 + size_of::<cell_id::CellId>() as u64);
    // Two Program before/after snapshots per apply; two applies in prepare.
    // Inner composed snapshots normalize metadata but do not repeat node sort.
    let sort_work = mul(mul(comparisons, compare_bytes)?, 4)?;
    Ok(PropertyGrowthUpper {
        staged_bytes: sum(&[
            mul(rows.native_bytes, 9)?,
            mul(record_strings, 14)?,
            mul(author, 8)?,
            mul(identity, 2)?,
            mul(program, 6)?,
            diff_buffer,
            owning,
        ])?,
        receipt_bytes: sum(&[mul(rows.native_bytes, 2)?, owning])?,
        new_root_bytes: sum(&[mul(author, 3)?, identity, program])?,
        work_units: sum(&[
            mul(author, 54)?,
            mul(wire, 74)?,
            mul(pretty, 40)?,
            // Six complete measure+emit constructions and twelve pure row
            // clones. work_units is their disjoint measure+emit sum.
            mul(rows.work_units, 6)?,
            mul(rows.native_bytes, 12)?,
            mul(diff_buffer, 2)?,
            owning,
            mul(identity, 2)?,
            mul(shape.generated_work, 54)?,
            sort_work,
        ])?,
        scope_author_bytes: author,
        scope_wire_bytes: wire,
    })
}
/// The full producer retains existing Pin snapshots too. O(1) root aggregates
/// bound current authored text; hostile reverse preimages add their prepaid
/// wire strings and Pin cardinality. Connection relations keep their own bound.
pub(super) fn snapshots(
    state: &Working,
    image: Option<&serde_json::Value>,
    _wire: u64,
    passes: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("Pin schema environment missing"))?;
    let mut count = state.indexes().live_pin_count() as u64;
    let (mut ids, mut labels, _) = state.indexes().pin_text_totals();
    if let Some(image) = image {
        for node in property_scope_budget::graph_nodes(&image["before"]["data"]) {
            count = sum(&[count, property_scope_budget::node_pins(node).len() as u64])?;
            let dynamic = property_scope_budget::field(node, "dynamic_pins", 7)
                .and_then(serde_json::Value::as_array);
            if let Some(pins) = dynamic.filter(|pins| !pins.is_empty()) {
                for pin in pins {
                    let id = property_scope_budget::field(pin, "id", 0)
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| invalid("before Pin id required"))?;
                    let label = property_scope_budget::field(pin, "label", 1)
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| invalid("before Pin label required"))?;
                    ids = sum(&[ids, id.len() as u64])?;
                    labels = sum(&[
                        labels,
                        if label.is_empty() {
                            id.len()
                        } else {
                            label.len()
                        } as u64,
                    ])?;
                }
            } else {
                let value = property_scope_budget::field(node, "template", 1)
                    .ok_or_else(|| invalid("before template required"))?;
                let template = NodeTemplate::deserialize(value)
                    .map_err(|_| invalid("before template is invalid"))?;
                // This actual source declaration also covers a larger static
                // range in a hostile before image. No current-after inventory
                // or whole delta (including all new after text) is trusted.
                for pin in template.pins() {
                    ids = sum(&[ids, pin.id.len() as u64])?;
                    labels = sum(&[
                        labels,
                        if pin.label.is_empty() {
                            pin.id.len()
                        } else {
                            pin.label.len()
                        } as u64,
                    ])?;
                }
            }
        }
    }
    if count == 0 {
        return Ok(cell_project::ProjectDomainTypedActionUpperBound {
            work_units: 0,
            staged_bytes: 0,
            resident_bytes: 0,
        });
    }
    let rows = semantic_rows(state, count, ids, labels)?;
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: mul(
            sum(&[mul(rows.work_units, 6)?, mul(rows.native_bytes, 6)?])?,
            passes,
        )?,
        staged_bytes: mul(rows.native_bytes, 15)?,
        resident_bytes: 0,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn schema_codec_covers_actual_pin_and_first_author_sequence_growth() {
        let mut ids = SequenceIdGenerator::new(995_330_000);
        let pin = PinDefinition {
            id: std::borrow::Cow::Owned("\0\n\\\"".repeat(16)),
            label: std::borrow::Cow::Owned("\0\n\\\"".repeat(256)),
            data_type: PinType::ImportedLibraryType {
                import: ids.generate(),
                library: ids.generate(),
                type_id: ids.generate(),
            },
            direction: PinDirection::Output,
            port: Some(ids.generate()),
        };
        let schema = crate::pin_row_source::prepare_all_pin_definition_schema(|_| {
            Ok::<_, ProjectCommandError>(())
        })
        .unwrap();
        let wire = schema
            .upper(1, pin.id.len() as u64, pin.label.len() as u64)
            .unwrap();
        assert!(compact_count(&pin).unwrap() <= wire);
        let upper = schema
            .json_upper(1, pin.id.len() as u64, pin.label.len() as u64)
            .unwrap();
        assert!(json_owning::measure(&pin).unwrap().bytes <= upper);
        let before = NodeData::new(ids.generate(), NodeTemplate::HostQuery);
        assert!(before.pins.is_empty());
        let mut after = before.clone();
        after.pins.push(ids.generate());
        after.dynamic_pins.push(pin);
        let delta = native(&after, false).unwrap() - native(&before, false).unwrap();
        let bound = 2 * 512
            + schema
                .author_upper(
                    1,
                    after.dynamic_pins[0].id.len() as u64,
                    after.dynamic_pins[0].label.len() as u64,
                )
                .unwrap()
            + wire * 2
            + (4 * (size_of::<PinDefinition>() + size_of::<BlueprintPinId>()) + 2 * 128) as u64
            + 64
            + text(64).unwrap();
        assert!(delta <= bound);
    }
}
