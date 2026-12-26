//! Retirement can change host bindings and Plot series in the same batch.
//! Quote the actual subtree's consumers, including inverse images.
use super::*;
use cell_semantics::SemanticValue as V;
use records::{extra, zero};

fn selected(
    root: &UiOwningWorking,
    reference: &cell_semantics::SemanticRef,
) -> Result<UiNodeId, ProjectCommandError> {
    Ok(root
        .local_property_node(reference)
        .ok_or_else(|| invalid("missing UI retirement target"))?
        .id)
}
fn visit(
    root: &UiOwningWorking,
    top: UiNodeId,
    consume: &mut impl FnMut(UiNodeId) -> Result<(), ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    consume(top)?;
    for link in root.tree.children(top) {
        visit(root, link.child, consume)?;
    }
    Ok(())
}
pub(super) fn prepare(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
) -> Result<Transition, ProjectCommandError> {
    if !matches!(
        r.operation.as_str(),
        "ui.widget_delete" | "ui.widget_replace_content"
    ) {
        return Ok(zero());
    }
    let a = root.attachment.as_ref().filter(|a| a.slot_counts().2 != 0);
    if a.is_none() && root.curves.is_empty() && root.bindings.is_empty() {
        return Ok(zero());
    }
    let mut slot = zero();
    let mut curves = curves::Changes::default();
    let mut prop_bindings = bindings::Changes::default();
    let consumer = |id: UiNodeId| {
        if let Some(a) = a {
            let q = a.retire_targets_quote([id.into_raw()])?;
            slot.peak = add_upper(
                slot.peak,
                a.affected_widgets_quote([id.into_raw()], |k, n| root.host_callback_upper(k, n))?,
            )?;
            // Empty reverse lookups produce no SlotEffect or installed paths.
            if q.values.records != 0 {
                let peak = q.upper()?;
                slot.peak = add_upper(slot.peak, peak)?;
                slot.retained_resident_bytes = Some(add(
                    slot.retained_resident_bytes.unwrap_or(0),
                    q.paths_retained,
                )?);
            }
        }
        root.curves.for_target(id, |curve| curves.retire(curve))?;
        root.bindings
            .for_target(id, |binding| prop_bindings.retire(binding))
    };
    removed(root, r, consumer)?;
    let combined = add_transition(slot, curves.quote(root, 0, true)?)?;
    add_transition(combined, prop_bindings.quote(root, 0, true)?)
}
pub(super) fn removed(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
    mut consumer: impl FnMut(UiNodeId) -> Result<(), ProjectCommandError>,
) -> Result<(), ProjectCommandError> {
    let target = selected(root, &r.target)?;
    if r.operation.as_str() == "ui.widget_replace_content" {
        for l in root.tree.children(target) {
            visit(root, l.child, &mut consumer)?;
        }
    } else if let Some(V::List(list)) = r.arguments.get("ui.nodes") {
        for v in list {
            let V::Reference(r) = v else {
                return Err(invalid("invalid retirement selection"));
            };
            visit(root, selected(root, r)?, &mut consumer)?;
        }
    } else {
        visit(root, target, &mut consumer)?;
    }
    Ok(())
}
pub(super) fn transition(
    root: &UiOwningWorking,
    plan: &Value,
    reverse: bool,
) -> Result<Transition, ProjectCommandError> {
    let mut sums = zero();
    if let Some(raw) = plan.get("unbind").filter(|v| !v.is_null()) {
        let a = root
            .attachment
            .as_ref()
            .ok_or_else(|| invalid("missing retired binding owner"))?;
        let q = a.slot_transition_quote(raw)?;
        let host = a.slot_effect_host_quote(
            raw,
            |v| {
                v.get("node")?
                    .as_str()?
                    .parse::<UiNodeId>()
                    .ok()
                    .map(UiNodeId::into_raw)
            },
            |k, c| {
                let mut fee = root.host_callback_upper(k, c)?;
                if root.raw_node(UiNodeId::from_raw(k)).is_none() {
                    // A restored target's slot may consult its actual password
                    // field. Read only the already prepaid raw node row.
                    if let Some(steps) = plan.field_path("/records/steps").and_then(Value::as_array)
                    {
                        for step in steps {
                            if step.get("kind").and_then(Value::as_str) != Some("node") {
                                continue;
                            }
                            if let Some(id) = step
                                .get("id")
                                .and_then(Value::as_str)
                                .and_then(|s| s.parse::<UiNodeId>().ok())
                                && id.into_raw() == k
                            {
                                let n = step
                                    .field_path("/before/attributes/password")
                                    .and_then(Value::as_str)
                                    .map_or(0, str::len)
                                    as u64;
                                fee.work_units = add(fee.work_units, mul(c, n)?)?;
                                break;
                            }
                        }
                    }
                }
                Ok(fee)
            },
        )?;
        sums.peak = add_upper(sums.peak, host)?;
        // Inverse replay may reinstall real target rows and owning map paths.
        let retained = add(q.paths_retained, if reverse { q.values_native } else { 0 })?;
        sums = add_transition(sums, extra(q.upper()?, retained))?;
    }
    let rows = plan
        .get("retired_curves")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("missing retired Plot records"))?;
    let mut curves = curves::Changes::default();
    for row in rows {
        curves.raw(root, row, reverse)?;
    }
    let mut prop_bindings = bindings::Changes::default();
    if let Some(b_rows) = plan.get("retired_bindings").and_then(Value::as_array) {
        for row in b_rows {
            prop_bindings.raw(root, row, reverse)?;
        }
    }
    let sums = add_transition(sums, curves.quote(root, 0, false)?)?;
    add_transition(sums, prop_bindings.quote(root, 0, false)?)
}
