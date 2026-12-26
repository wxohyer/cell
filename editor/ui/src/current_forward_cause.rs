//! Bind the authenticated forward reducer to the original Project cause.
use super::*;
use blueprint_editor::BlueprintDefinitionWitnessShape as Shape;
use cell_project::{
    ProjectDomainPreparationBudget, ProjectDomainTypedActionUpperBound,
    ProjectDomainVerifiedForwardCause, ProjectDomainVerifiedForwardDiffs,
};

pub(crate) fn supports(request: &SemanticActionRequest) -> bool {
    let operation = request.operation.as_str();
    is_local_operation(operation)
        && operation != blueprint_editor::behavior::graph_actions::OPERATION
        // The move reducer accepts group changes in a different order from
        // the producer and compares group coordinates by numeric equality.
        && !matches!(operation, "blueprint.node_move" | "blueprint.nodes_move")
}

fn is_property(request: &SemanticActionRequest) -> bool {
    matches!(
        request.operation.as_str(),
        "ui.property_set" | "ui.properties_set"
    )
}

fn roots<'a>(
    cause: &ProjectDomainVerifiedForwardCause<'a>,
) -> Result<(&'a UiOwningWorking, &'a UiOwningWorking), ProjectCommandError> {
    fn as_ui(
        root: &dyn ProjectDomainWorkingState,
    ) -> Result<&UiOwningWorking, ProjectCommandError> {
        root.as_any()
            .and_then(|root| root.downcast_ref())
            .ok_or_else(|| invalid("verified UI cause requires an owning root"))
    }
    let source = as_ui(cause.source)?;
    let result = as_ui(cause.result)?;
    if cause.context.asset() != source.asset || source.asset != result.asset {
        return Err(invalid("verified UI cause owner differs"));
    }
    Ok((source, result))
}

pub(crate) fn quote(
    cause: &ProjectDomainVerifiedForwardCause<'_>,
    b: &mut dyn ProjectDomainPreparationBudget,
) -> Result<ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    let overflow = || budget("verified UI cause quote overflow");
    let extent = cause
        .request_bytes
        .checked_add(cause.delta_bytes)
        .ok_or_else(overflow)?;
    b.reserve(
        extent
            .checked_mul(16)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(overflow)?,
        512,
        512,
    )?;
    let (source, result) = roots(cause)?;

    let rows = |v: Option<&Value>| v.and_then(Value::as_array).map_or(0, |a| a.len() as u64);
    let slot = |v: Option<&Value>| rows(v.and_then(|v| v.get("records")));
    let plan = cause.delta.get("plan").unwrap_or(&Value::Null);
    let edit = plan.get("edit").unwrap_or(&Value::Null);
    let mut raw = Shape::raw_input(cause.delta, cause.delta_bytes)?;
    raw.records = if is_property(cause.request) {
        rows(cause.delta.get("edits"))
    } else {
        1 + rows(plan.field_path("/records/steps"))
            + rows(plan.get("retired_curves"))
            + rows(plan.get("retired_bindings"))
            + slot(plan.get("unbind"))
            + slot(edit.get("effect"))
            + slot(edit.get("slot_effect"))
    };
    // Includes normalized typed receipt and wire echo, JSON images of UI
    // records, paired strings/Refs, and the subsequent deep result measure.
    let request = Shape::request_values(cause.request, cause.request_bytes)?;
    let mut upper = raw.checked_add(request)?.upper()?;
    if let Some(delta) = edit.get("delta") {
        let before = source
            .definition()
            .ok_or_else(|| invalid("missing verified source Definition"))?;
        let after = result
            .definition()
            .ok_or_else(|| invalid("missing verified result Definition"))?;
        // Visit only keys named by the verified record. Price parser/lookups
        // before reading cached shapes and exact Plot consumers at those keys.
        let visits = raw.items.checked_add(raw.fields).ok_or_else(overflow)?;
        let lookup = visits.checked_mul(2048).ok_or_else(overflow)?;
        b.reserve(lookup, 512, 512)?;
        upper = add_upper(upper, before.paired_record_upper(after, delta)?)?;
        if ["node_insert", "node_delete", "wire_patch", "pin_shape"]
            .iter()
            .any(|key| delta.get(*key).is_some())
        {
            // These receipts take one additional borrowed DTO decode and
            // exact serializer comparison before their paired Diff is built.
            upper = add_upper(upper, Shape::raw_input(delta, cause.delta_bytes)?.upper()?)?;
        }
        if !result.curves.is_empty() || !result.bindings.is_empty() {
            use blueprint_editor::BlueprintDefinitionRecordKey as Key;
            let mut keys = 0u64;
            before.visit_changed_record_keys_for_quote(delta, |key| {
                keys += u64::from(matches!(key, Key::Variable(_) | Key::Interface(_)));
                Ok(())
            })?;
            let curve_reads = keys
                .checked_mul(
                    (result.curves.record_count() + result.bindings.record_count()) as u64,
                )
                .and_then(|n| n.checked_mul(2048))
                .ok_or_else(overflow)?;
            b.reserve(curve_reads, 512, 512)?;
        }
        let curve_work = result.curve_transition_work(delta, cause.delta_bytes)?;
        let binding_work = result.binding_transition_work(delta, cause.delta_bytes)?;
        upper.work_units = upper
            .work_units
            .checked_add(lookup)
            .and_then(|n| n.checked_add(curve_work))
            .and_then(|n| n.checked_add(binding_work))
            .ok_or_else(overflow)?;
    }
    Ok(upper)
}

pub(crate) fn verify(
    cause: &ProjectDomainVerifiedForwardCause<'_>,
) -> Result<ProjectDomainVerifiedForwardDiffs, ProjectCommandError> {
    let (source, result) = roots(cause)?;
    if !supports(cause.request)
        || cause.request.dry_run
        || cause.request.expected_revision != Some(cause.before_revision)
        || cause.before_revision.checked_add(1) != Some(cause.after_revision)
    {
        return Err(invalid("verified UI cause revision or operation differs"));
    }
    let (forward, reverse, max_diff) = if is_property(cause.request) {
        let mut stored_edits = cause
            .delta
            .get("edits")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("missing verified UI property records"))?
            .iter();
        let (batch, expected) = source
            .property_batch(cause.before_revision, cause.request, |node, key| {
                let before = stored_edits
                    .next()
                    .ok_or_else(|| invalid("missing verified previous property"))?;
                // On a mismatched cause, do not allocate an old owner value whose
                // size was never represented by the authenticated receipt.
                let text = before
                    .field_path("/before/value")
                    .and_then(Value::as_str)
                    .map_or(0, str::len);
                effect::read_bounded(node, key, text)
            })?
            .ok_or_else(|| invalid("original UI property request has no typed batch"))?;
        if !same(&expected, cause.delta)? {
            return Err(invalid(
                "UI property records differ from original confirmed request",
            ));
        }
        let (forward, reverse) = property_records(&batch)?;
        let limit = if cause.request.operation.as_str() == "ui.properties_set" {
            MAX_PROPERTY_BATCH_DIFF_BYTES
        } else {
            MAX_PROPERTY_DIFF_BYTES
        };
        (forward, reverse, limit)
    } else {
        let effect = decode_normalized(source.asset, cause.delta)?;
        let extent =
            blueprint_editor::behavior::graph_actions::validate_request_extent(cause.request)?;
        if effect.revision != cause.before_revision
            || effect.birth != Birth::from_context(&cause.context)
            || extent != u64::from(effect.request_bytes)
            || request_bytes(&effect.request)? != request_bytes(cause.request)?
            || effect.plan.is_empty()
        {
            return Err(invalid(
                "UI authoring effect differs from original confirmed request or birth",
            ));
        }
        // The verified transition already checked its embedded cause and
        // applied the exact plan. Check the fresh-preparation membership
        // guards, which replay alone cannot establish after an Undo.
        match &effect.plan {
            current_plan::Mutation::Tree { records, .. } => {
                records.verify_forward_membership(source)?
            }
            current_plan::Mutation::Curve { edit } => edit.verify_forward_membership(source)?,
            current_plan::Mutation::PropertyBinding { edit } => {
                edit.verify_forward_membership(source)?
            }
            current_plan::Mutation::Behavior {
                edit: current_behavior::BehaviorEdit::Definition { delta, .. },
            } => {
                source
                    .definition()
                    .ok_or_else(|| invalid("missing original Definition"))?
                    .verify_forward_record_encoding(delta)?;
            }
            _ => {}
        }
        let (forward, reverse) = effect.plan.diff(source, result)?;
        (forward, reverse, MAX_STRUCTURE_DIFF_BYTES)
    };
    check_wire_size(
        &(&forward, &reverse),
        max_diff,
        "verified UI paired Diff exceeds profile",
    )?;
    if forward.changes.is_empty() || reverse.changes.is_empty() {
        return Err(invalid("verified forward UI cause has an empty Diff"));
    }
    Ok(ProjectDomainVerifiedForwardDiffs { forward, reverse })
}

#[cfg(test)]
#[path = "current_forward_cause/tests.rs"]
mod tests;
