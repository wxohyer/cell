//! Shared public-field admission. All lookups read the current immutable record
//! metrics; no node kind, signature catalog or author payload is enumerated.
use super::super::common_mutation_plan::{CommonField, CommonFieldContract};
use super::*;
use common_field_cost::{CommonFieldProof, RecordProjection, ReferenceProjection};
fn proof(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<(CommonFieldProof, u64)>, ProjectCommandError> {
    if state.schema != PROGRAM_SCHEMA || request.dry_run {
        return Ok(None);
    }
    let Some(contract) = CommonFieldContract::from_request(request)? else {
        return Ok(None);
    };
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
    let Some(record) = state.indexes().record_metrics(key) else {
        return Ok(None);
    };
    let p = record.projection;
    if p.body_compact == 0 {
        return Ok(None);
    }
    let Some(revision) = request.expected_revision else {
        return Ok(None);
    };
    let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
    let graph = GraphTarget::Definition {
        definition: state.base.document.definition().id,
        graph: key.0,
    };
    let node_ref = crate::node_row_source::measure_node_reference(
        state.base.asset.into_raw(),
        graph,
        key.1,
        |_| Ok::<_, ProjectCommandError>(()),
    )
    .map_err(super::super::node_projection_metrics::row_error)?;
    let target = ReferenceProjection {
        native: node_ref.native_bytes,
        compact: node_ref.compact_bytes,
    };
    let metrics = RecordProjection {
        record_native: u64::from(record.native),
        record_compact: u64::from(record.compact_bytes.get()),
        body_native: u64::from(p.body_native),
        body_compact: u64::from(p.body_compact),
        geometry_native: u64::from(p.geometry_native),
        label_compact: u64::from(p.label_compact),
        title_value_compact: u64::from(p.title_value_compact),
        enabled_value_compact: u64::from(p.enabled_value_compact),
        state_enabled_compact: u64::from(p.state_enabled_compact),
        row_work: u64::from(p.row_work),
        row_temporary: u64::from(p.row_temporary),
    };
    let (proof, reference_work) = match (contract.field, value) {
        (CommonField::Title, SemanticValue::Text(title)) => {
            let geometry = image.presentation.as_ref().map_or_else(
                || {
                    let size = image.node.template.default_size_array();
                    [0., 0., size[0], size[1]]
                },
                |p| [p.position[0], p.position[1], p.size[0], p.size[1]],
            );
            (
                common_field_cost::title(
                    metrics,
                    target,
                    image.node.title.len(),
                    title,
                    geometry,
                    wire,
                    revision,
                )?,
                node_ref.work_units,
            )
        }
        (CommonField::Enabled, SemanticValue::Bool(enabled)) => {
            let pin_ref = if let Some(pin) = image.node.pins.first() {
                crate::node_row_source::measure_pin_reference(
                    state.base.asset.into_raw(),
                    graph,
                    key.1,
                    *pin,
                    |_| Ok::<_, ProjectCommandError>(()),
                )
                .map_err(super::super::node_projection_metrics::row_error)?
            } else {
                node_ref
            };
            (
                common_field_cost::enabled(
                    metrics,
                    target,
                    ReferenceProjection {
                        native: pin_ref.native_bytes,
                        compact: pin_ref.compact_bytes,
                    },
                    image.node.pins.len(),
                    *enabled,
                    wire,
                    revision,
                )?,
                sum(&[node_ref.work_units, pin_ref.work_units])?,
            )
        }
        _ => return Ok(None),
    };
    if !proof.fits(MAX_DELTA_BYTES as u64, MAX_DIFF_BYTES as u64)
        || !proof.fits_document(state.encoded_upper_bound as u64, MAX_BODY_BYTES as u64)
    {
        return Ok(None);
    }
    Ok(Some((proof, reference_work)))
}
pub(super) fn fits(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<bool, ProjectCommandError> {
    Ok(proof(state, request, wire)?.is_some())
}
pub(super) fn upper(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
    let Some((proof, reference_work)) = proof(state, request, wire)? else {
        return Ok(None);
    };
    let Some(request_native) = common_field_cost::request_native(request)? else {
        return Ok(None);
    };
    let key = ref_key(&request.target).expect("proof has current key");
    let paths = state.common_field_paths_upper(key)?;
    let wrappers = sum(&[
        caller_arc_shallow::<NodeImage>()?,
        caller_arc_shallow::<Working>()?,
    ])?;
    let extra = cell_project::ProjectDomainTypedActionUpperBound {
        work_units: sum(&[paths.staged_shallow_bytes, wrappers, reference_work])?,
        staged_bytes: sum(&[paths.staged_shallow_bytes, wrappers, RECORD_SCALAR_SCRATCH])?,
        resident_bytes: sum(&[paths.retained_shallow_bytes, wrappers])?,
    };
    let mut upper = proof.upper(request_native, extra)?;
    let shell = cell_project::project_domain_delta_shell_upper_bound(
        "cell.blueprint",
        PROGRAM_SCHEMA,
        4096,
    )?;
    upper.work_units = sum(&[upper.work_units, shell])?;
    upper.staged_bytes = sum(&[upper.staged_bytes, shell])?;
    upper.resident_bytes = sum(&[upper.resident_bytes, shell])?;
    Ok(Some(upper))
}
