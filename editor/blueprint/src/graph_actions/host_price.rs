//! The original user action's per-step owning host callbacks and Slot rows.
//! The final composed host validation has a separate source and reservation.
use super::sequence_budget::{max, overflow, plus, raw_arguments};
use super::*;
use crate::BlueprintDefinitionWitnessShape as Shape;
use cell_project::ProjectDomainTypedActionUpperBound as Upper;
type Result<T> = std::result::Result<T, ProjectCommandError>;

pub(super) fn births_slot(op: &str, args: &BTreeMap<SemanticName, SemanticValue>) -> bool {
    op == "behavior.local_reference_create"
        || (op == "behavior.host_node_create"
            && args.contains_key("behavior.target")
            && !args.contains_key("behavior.binding"))
}

pub trait HostPricing {
    fn local_shape(&self) -> Shape;
    fn local_key(&self, reference: &SemanticRef) -> Option<CellId>;
    fn callback_upper(&self, id: CellId, checks: u64) -> Result<Upper>;
}

fn host_callback_cost<L: Clone + Serialize + PartialEq>(
    a: &crate::attachment_working::AttachmentWorking<L>,
    args: &BTreeMap<SemanticName, SemanticValue>,
    largest_birth: Upper,
    local: impl Fn(&SemanticRef) -> Option<CellId>,
    mut callback: impl FnMut(CellId, u64) -> Result<Upper>,
) -> Result<(Upper, Upper)> {
    let explicit = match args.get("behavior.target") {
        Some(SemanticValue::Reference(r)) => local(r)
            .ok_or_else(|| fail("cannot price unresolved host target"))
            .and_then(|k| callback(k, 6))?,
        _ => Upper::default(),
    };
    let existing = if let Some(SemanticValue::Reference(r)) = args.get("behavior.binding") {
        let id = match &r.identity {
            cell_semantics::SemanticIdentity::DocumentPath { path, .. } => path
                .as_str()
                .rsplit('/')
                .next()
                .and_then(|s| s.parse().ok()),
            _ => None,
        };
        if let Some(k) = id.and_then(|b| a.target_key_for_binding(b)) {
            callback(k, 6)?
        } else {
            largest_birth
        }
    } else {
        Upper::default()
    };
    Ok((plus(explicit, existing)?, explicit))
}

pub(super) fn actual_host_step<L: Clone + PartialEq + Serialize>(
    a: &crate::attachment_working::AttachmentWorking<L>,
    r: &SemanticActionRequest,
    pricing: &impl HostPricing,
) -> Result<Upper> {
    let op = r.operation.as_str();
    if !matches!(
        op,
        "behavior.host_node_create" | "behavior.local_reference_create"
    ) {
        return Ok(Upper::default());
    }
    let (cost, _) = host_callback_cost(
        a,
        &r.arguments,
        Upper::default(),
        |r| pricing.local_key(r),
        |k, n| pricing.callback_upper(k, n),
    )?;
    plus(
        cost,
        a.sequence_target_births_upper(
            usize::from(births_slot(op, &r.arguments)),
            pricing.local_shape(),
        )?,
    )
}

/// Callback and intermediate Slot fees for executing the original forward
/// constructors once. This works from either directional input: an existing
/// binding is immutable throughout a sequence, and Slots only append target
/// births. No inverse reducer or final composed host validation is billed here.
pub fn host_steps_upper<L: Clone + Serialize + PartialEq>(
    a: &crate::attachment_working::AttachmentWorking<L>,
    r: &SemanticActionRequest,
    local_shape: Shape,
    local: impl Fn(&SemanticRef) -> Option<CellId>,
    mut callback: impl FnMut(CellId, u64) -> Result<Upper>,
) -> Result<Upper> {
    super::validate_request_extent(r)?;
    let mut total = Upper::default();
    let mut largest_birth = Upper::default();
    let mut count = 0usize;
    for row in super::sequence::action_rows(r)? {
        let f = object(row)?;
        let op = text(f, "behavior.operation")?;
        if !matches!(
            op,
            "behavior.host_node_create" | "behavior.local_reference_create"
        ) {
            continue;
        }
        let args = raw_arguments(f)?;
        // An explicit target is resolved and checked for complete identity,
        // local kind and admissible getter. Nested calls to the UI host are
        // included (e.g. local_from_reference checks both kind and validity).
        let (cost, explicit) = host_callback_cost(a, args, largest_birth, &local, &mut callback)?;
        total = plus(total, cost)?;
        if births_slot(op, args) {
            count = count.checked_add(1).ok_or_else(overflow)?;
            largest_birth = max(largest_birth, explicit);
        }
    }
    plus(total, a.sequence_target_births_upper(count, local_shape)?)
}
