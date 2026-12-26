//! Admission for actual local mutations. The escaped persistent witnesses, parser
//! records, temporary candidate and retained AVL paths have distinct owners.
use super::*;
use cell_project::{
    ProjectDomainTransitionUpperBound as Transition, ProjectDomainTypedActionUpperBound as Peak,
};
use std::mem::size_of;

fn overflow() -> ProjectCommandError {
    budget("UI mutation allocation overflow")
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(overflow)
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(overflow)
}

use blueprint_definition::author_collections::CollectionAllocationUpper as Paths;
use blueprint_editor::BlueprintDefinitionWitnessShape as Shape;
#[path = "current_budget/bindings.rs"]
mod bindings;
#[path = "current_budget/cleanup.rs"]
mod cleanup;
#[path = "current_budget/copy.rs"]
pub(in super::super) mod copy;
#[path = "current_budget/curves.rs"]
mod curves;
#[path = "current_budget/properties.rs"]
mod properties;
#[path = "current_budget/records.rs"]
mod records;
#[path = "current_budget/tree_images.rs"]
mod tree_images;
pub(super) use bindings::{binding_prepare, binding_transition};
pub(super) use curves::{curve_prepare, curve_transition};
pub(super) use properties::property;
pub(crate) use properties::property_prepare;

struct Local {
    records: u64,
    input: u64,
    payload: u64,
    paths: Paths,
    validation: eui::declarative::AuthoringValidationUpper,
    lookup: u64,
}
impl Local {
    fn quote_shaped(self, prepare: bool, shape: Shape) -> Result<Transition, ProjectCommandError> {
        let peak = self.validation.staged_bytes;
        records::quote(self, prepare, shape, peak)
    }
    fn phases(
        self,
        prepare: bool,
        shape: Shape,
        validation_peak: u64,
    ) -> Result<Transition, ProjectCommandError> {
        records::quote(self, prepare, shape, validation_peak)
    }
}
fn add_transition(mut a: Transition, b: Transition) -> Result<Transition, ProjectCommandError> {
    a.peak = add_upper(a.peak, b.peak)?;
    a.retained_resident_bytes = match (a.retained_resident_bytes, b.retained_resident_bytes) {
        (Some(x), Some(y)) => Some(add(x, y)?),
        _ => None,
    };
    Ok(a)
}
fn tree(
    root: &UiOwningWorking,
    scope: super::super::current_tree::TreeScope,
    input: u64,
    validation: eui::declarative::AuthoringValidationUpper,
    prepare: bool,
    wire: Shape,
) -> Result<Transition, ProjectCommandError> {
    let n: usize = scope.nodes.try_into().map_err(|_| overflow())?;
    let e: usize = scope.edges.try_into().map_err(|_| overflow())?;
    let tree_paths = root.tree.mutation_upper(n, e, scope.ancestors)?;
    let mut paths = tree_paths
        .checked_add(
            root.nodes
                .operations_upper(n, n, 0)
                .map_err(|_| overflow())?,
        )
        .and_then(|v| v.checked_add(root.names.operations_upper(n, 0, n)?))
        .map_err(|_| overflow())?
        .checked_add(root.full_metadata.changed_scopes_upper(n)?)
        .map_err(|_| overflow())?;
    paths.retained_shallow_bytes = paths
        .retained_shallow_bytes
        .checked_sub(tree_paths.retained_shallow_bytes)
        .and_then(|x| x.checked_add(root.tree.final_mutation_upper(n, e, scope.ancestors).ok()?))
        .ok_or_else(overflow)?;
    Local {
        records: add(scope.nodes, scope.edges)?,
        input,
        payload: scope.record_bytes,
        paths,
        validation,
        lookup: scope.work,
    }
    .quote_shaped(prepare, wire)
}
fn tree_depth_check(root: &UiOwningWorking, visits: u64) -> Result<Peak, ProjectCommandError> {
    let global = root.rendered_topology_work();
    // The traversal stack holds (id, author depth, rendered depth). A move
    // checks its affected subtree without copying the nodes themselves.
    let stack = mul(
        visits,
        4 * (size_of::<UiNodeId>() + 2 * size_of::<usize>()) as u64,
    )?;
    Ok(Peak {
        work_units: add(global, mul(visits, 64 * (root.nodes.height() + 1) as u64)?)?,
        staged_bytes: add(global, stack)?,
        resident_bytes: add(global, stack)?,
    })
}

pub(super) fn prepare_tree(
    root: &UiOwningWorking,
    request: &SemanticActionRequest,
    input: u64,
) -> Result<Peak, ProjectCommandError> {
    if copy::handles(request.operation.as_str()) {
        return copy::prepare(root, request, input);
    }
    let scope = super::super::current_tree::TreePlan::scope(root, request)?;
    let validation =
        super::super::current_tree::TreePlan::validation_upper(root, request, root.style_shape)?;
    let wire = tree_images::prospective(root, request, &scope, input)?
        .checked_add(Shape::request_values(request, input)?)?;
    let moved = if request.operation.as_str() == "ui.widget_reparent" {
        root.local_property_node(&request.target)
            .map_or(0, |n| root.tree.subtree_members(n.id) as u64)
    } else {
        0
    };
    let mut tree = tree(root, scope, input, validation, true, wire)?;
    tree.peak = add_upper(tree.peak, tree_depth_check(root, moved)?)?;
    add_upper(
        add_transition(tree, cleanup::prepare(root, request)?)?.peak,
        tree_images::creation_names(root, request)?,
    )
}
pub(crate) fn transition_tree(
    root: &UiOwningWorking,
    plan: &Value,
    reverse: bool,
    input: u64,
    original: (&Value, u64),
) -> Result<Transition, ProjectCommandError> {
    let records = plan
        .get("records")
        .ok_or_else(|| invalid("missing current tree records"))?;
    let scope = super::super::current_tree::TreePlan::transition_scope(root, records, reverse)?;
    let validation = super::super::current_tree::TreePlan::transition_validation_upper(
        root,
        records,
        reverse,
        root.style_shape,
    )?;
    let wire = Shape::raw_input(records, input)?;
    let mut moved = 0u64;
    let mut births = 0usize;
    let mut tag_bytes = 0;
    let copying = original
        .0
        .get("operation")
        .and_then(Value::as_str)
        .is_some_and(copy::handles);
    if copying
        && (plan.get("unbind").is_some_and(|v| !v.is_null())
            || plan
                .get("retired_curves")
                .and_then(Value::as_array)
                .is_some_and(|v| !v.is_empty())
            || plan
                .get("retired_bindings")
                .and_then(Value::as_array)
                .is_some_and(|v| !v.is_empty()))
    {
        return Err(invalid("a UI copy cannot retire bindings or curves"));
    }
    for step in records
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("missing tree steps"))?
    {
        if step.get("kind").and_then(Value::as_str) == Some("edge") {
            let (old, new) = if reverse {
                ("after", "before")
            } else {
                ("before", "after")
            };
            if let Some(after) = step.get(new).filter(|v| !v.is_null())
                && step.get(old).and_then(|v| v.get("parent")) != after.get("parent")
            {
                let id = step
                    .get("child")
                    .and_then(Value::as_str)
                    .and_then(|v| {
                        v.strip_prefix("uinode:")
                            .and_then(|_| v.parse::<UiNodeId>().ok())
                    })
                    .ok_or_else(|| invalid("invalid moved widget ID"))?;
                moved = add(moved, root.tree.subtree_members(id).max(1) as u64)?;
            }
        }
        if step.get("kind").and_then(Value::as_str) == Some("node")
            && step.get("before").is_some_and(Value::is_null)
        {
            births += 1;
            tag_bytes = tag_bytes.max(
                step.field_path("/after/tag")
                    .and_then(Value::as_str)
                    .map_or(0, str::len),
            );
        }
    }
    let scope_nodes = scope.nodes;
    let scratch_payload = scope.record_bytes;
    let mut tree = tree(root, scope, input, validation, false, wire)?;
    tree.retained_resident_bytes = Some(add(
        tree.retained_resident_bytes
            .unwrap_or(0)
            .checked_sub(scratch_payload)
            .ok_or_else(overflow)?,
        tree_images::installed_bytes(records, reverse)?,
    )?);
    tree.peak = add_upper(tree.peak, tree_depth_check(root, moved)?)?;
    let verification = if copying {
        copy::verification(root, records, original, reverse)?
    } else {
        tree_images::name_walk(root, tag_bytes, births, scope_nodes as usize)?
    };
    tree.peak = add_upper(tree.peak, verification)?;
    tree.peak.resident_bytes = tree
        .peak
        .resident_bytes
        .max(tree.retained_resident_bytes.unwrap_or(0));
    add_transition(tree, cleanup::transition(root, plan, reverse)?)
}

fn sheet_quote(
    root: &UiOwningWorking,
    css: &str,
) -> Result<(eui::declarative::StyleSheetShape, u64, u64, u64), ProjectCommandError> {
    let raw = eui::StyleSheet::authoring_quote_parse_shape(css).map_err(validation_error)?;
    let sheet = eui::declarative::StyleSheetShape {
        rules: raw.rules,
        rule_size_bytes: root.style_shape.rule_size_bytes,
        selector_atoms: raw.selector_atoms,
        selector_class_items: raw.selector_class_items,
        selector_owned_text_bytes: raw.selector_owned_text_bytes,
        declarations: raw.expanded_declarations,
    };
    let rules = if raw.rules == 0 {
        0
    } else {
        mul(2 * raw.rules.max(4), sheet.rule_size_bytes)?
    };
    let selector_slots = mul(
        2 * raw.selector_class_items + 4 * raw.rules,
        size_of::<String>() as u64,
    )?;
    let parsed = add(
        add(rules, selector_slots)?,
        add(
            raw.selector_owned_text_bytes + 64 * raw.selector_atoms,
            raw.expanded_declarations
                .clone_staged_bytes_upper()
                .map_err(validation_error)?,
        )?,
    )?;
    let blocks = raw
        .block_declarations
        .clone_staged_bytes_upper()
        .map_err(validation_error)?;
    let parse_stage = add(add(2 * rules, 2 * selector_slots)?, add(blocks, parsed)?)?;
    let parse_peak = add(parsed, add(blocks, 2 * rules + raw.source_bytes)?)?;
    Ok((
        sheet,
        add(parse_stage, mul(raw.source_bytes, 6)?)?,
        parse_peak,
        parsed,
    ))
}

pub(super) fn stylesheet(
    root: &UiOwningWorking,
    css: &str,
    input: u64,
    prepare: bool,
) -> Result<Transition, ProjectCommandError> {
    let (sheet, parse_stage, parse_peak, parsed) = sheet_quote(root, css)?;
    let data = add(
        crate::author_codec::json_string_len(root.stylesheet()).map_err(invalid)? as u64,
        crate::author_codec::json_string_len(css).map_err(invalid)? as u64,
    )?;
    let (mut validation, head_peak) = root.stylesheet_validation_phases(css, sheet)?;
    validation.staged_bytes = add(validation.staged_bytes, parse_stage)?;
    let validate_peak = add(parsed, head_peak)?;
    let mut upper = Local {
        records: 1,
        input,
        payload: data,
        paths: Default::default(),
        validation,
        lookup: add(
            mul(root.live_nodes as u64, css.len() as u64)?,
            css.len() as u64,
        )?,
    }
    .phases(
        prepare,
        Shape {
            records: 1,
            compact_bytes: data,
            strings: 2,
            ..Shape::default()
        },
        parse_peak.max(validate_peak),
    )?;
    upper.retained_resident_bytes = Some(add(
        parsed,
        add(
            css.len() as u64,
            (size_of::<UiOwningWorking>() + 192) as u64,
        )?,
    )?);
    Ok(upper)
}
pub(super) fn ensure(
    root: &UiOwningWorking,
    input: u64,
    opening: bool,
    prepare: bool,
) -> Result<Transition, ProjectCommandError> {
    let seed = root
        .seed_open
        .get()
        .ok_or_else(|| invalid("initial attachment environment has not been admitted"))?;
    // A pre-existing attachment can yield a nonpersistent no-op during
    // prepare. During inverse replay its complete born image is consumed
    // and verified, but it leaves no new Definition or Slot in the root.
    let changed = opening || !prepare;
    let s = if changed {
        seed.shape
    } else {
        Shape::default()
    };
    let mut upper = Local {
        records: u64::from(changed),
        input,
        payload: s.compact_bytes,
        paths: Paths::default(),
        validation: Default::default(),
        lookup: input,
    }
    .quote_shaped(prepare, s)?;
    if opening {
        upper.peak.work_units = add(upper.peak.work_units, seed.open.work_units)?;
        upper.peak.staged_bytes = add(upper.peak.staged_bytes, seed.open.staged_bytes)?;
        upper.peak.resident_bytes = add(upper.peak.resident_bytes, seed.open.resident_bytes)?;
        upper.retained_resident_bytes = Some(add(
            upper.retained_resident_bytes.unwrap_or(0),
            seed.retained,
        )?);
    } else if !prepare {
        upper.retained_resident_bytes = Some((size_of::<UiOwningWorking>() + 256) as u64);
    }
    Ok(upper)
}

pub(super) fn wrapper_input(effect: &Value, input: u64) -> Result<Peak, ProjectCommandError> {
    // The nested plan's records are priced by their own visitor. Count only
    // non-plan fields for the outer strict decoder (unknown fields included).
    let mut s = Shape::default();
    let map = effect
        .as_object()
        .ok_or_else(|| invalid("UI record envelope requires an object"))?;
    for (key, v) in map {
        if key != "plan" {
            s = s.checked_add(Shape::raw_input(v, 0)?)?;
        }
    }
    s.compact_bytes = input;
    records::wire_envelope(s, 0, false)
}
pub(super) fn envelope_prepare(
    request: &SemanticActionRequest,
    input: u64,
    records: u64,
) -> Result<Peak, ProjectCommandError> {
    records::wire_envelope(Shape::request_values(request, input)?, records, true)
}
pub(super) fn envelope_transition(
    value: &Value,
    input: u64,
    records: u64,
) -> Result<Peak, ProjectCommandError> {
    records::wire_envelope(Shape::raw_input(value, input)?, records, false)
}
