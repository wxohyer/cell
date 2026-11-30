//! Whole PropertyTopology's conservative incremental projection cost. All
//! variable totals come from the same SignatureRecipe; fixed row/codec data is
//! prepared by the actual PinRowSource. No node, operation or library name
//! selects a budget path. Existing outgoing relations are charged separately.
use super::*;

#[cfg(test)]
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("Pin projection multiplication overflow"))
}
#[cfg(test)]
fn text(bytes: u64) -> Result<u64, ProjectCommandError> {
    sum(&[mul(bytes, 2)?, 32])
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
