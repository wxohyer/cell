//! Cause checks against the original (possibly just restored) immutable root.
//! Exact transition still runs in both directions. This code compares the
//! caller's requested changes to the frozen forward record and never allocates
//! a new birth. In particular Undo does not invoke a fresh author constructor.
use super::*;
use cell_project::ProjectDomainTypedActionUpperBound as Upper;
use serde_json::Value;

impl BlueprintWorkingDefinition {
    pub(super) fn verifies_sparse_request(
        &self,
        revision: u64,
        r: &SemanticActionRequest,
        d: &Value,
    ) -> Result<bool, ProjectCommandError> {
        if d.get("moves").is_some() {
            if !matches!(
                r.operation.as_str(),
                "blueprint.node_move" | "blueprint.nodes_move"
            ) {
                return Err(invalid("move cause operation differs"));
            }
            let (owner, graph, nodes, points) = requested_move_rows(self.asset(), r)?;
            let rows = d["moves"]
                .as_array()
                .ok_or_else(|| invalid("move proof row list missing"))?;
            if d["graph"] != json(&graph_semantic_ref(owner, graph))? || nodes.len() != rows.len() {
                return Err(invalid("move cause graph or row count differs"));
            }
            for ((target, point), row) in nodes.iter().zip(points).zip(rows) {
                if point
                    .iter()
                    .any(|v| !v.is_finite() || v.abs() > 10_000_000.)
                    || row["target"] != json(target)?
                    || !exact_json_eq(&row["after"]["position"], &json(&point.map(|v| v as f32))?)
                {
                    return Err(invalid(
                        "current move intent differs from requested coordinates or target",
                    ));
                }
            }
            return Ok(true);
        }
        if d.get("member").is_some() {
            if !matches!(
                r.operation.as_str(),
                "behavior.variable_set" | "behavior.interface_set"
            ) {
                return Err(invalid("member cause operation differs"));
            }
            let prepared = self
                .state
                .prepare_member(self.asset(), revision, r)?
                .ok_or_else(|| invalid("member cause unavailable"))?;
            if !exact_json_eq(&prepared.delta, d) {
                return Err(invalid("original member effect differs"));
            }
            return Ok(true);
        }
        if d.get("edit").is_none() {
            return Ok(false);
        }
        if r.operation.as_str() != "blueprint.property_set" || d["target"] != json(&r.target)? {
            return Err(invalid("field cause target or operation differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), r)?;
        let (_, before) = self.state.image(&r.target)?;
        let property = crate::project_adapter::argument_text(r, "blueprint.property_name")?;
        if let Some(axis) = crate::project_adapter::node_dimension(property) {
            let (planned, _, _) = plan_node_resize(self.asset(), r, before, axis)?
                .ok_or_else(|| invalid("unchanged node size cannot have a field delta"))?;
            if !exact_json_eq(&json(&planned)?, d) {
                return Err(invalid("original node size differs"));
            }
            return Ok(true);
        }
        let (_, target, id) =
            parse_node_target(&r.target).ok_or_else(|| invalid("field cause requires node"))?;
        let planned =
            if let Some(contract) = common_mutation_plan::CommonFieldContract::from_request(r)? {
                common_mutation_plan::MutationPlan::prepare(
                    self.asset(),
                    revision,
                    r,
                    &before.node,
                    contract,
                )?
                .into_delta()
            } else {
                if !(matches!(
                    property,
                    "blueprint.library_input"
                        | "blueprint.library_parameter"
                        | "blueprint.library_context"
                        | "blueprint.print_to_screen"
                        | "blueprint.print_to_log"
                        | "blueprint.duration"
                        | "blueprint.text_color"
                        | "blueprint.key"
                        | "blueprint.text"
                ) || property == "blueprint.value"
                    && fixed_property(&before.node.property)
                    && !before.node.template.requires_definition_context())
                {
                    return Err(invalid("property is not an exact scalar cause"));
                }
                let (editor, delta) = self.state.project_scalar_edit(
                    self.asset(),
                    r,
                    &before,
                    target,
                    id,
                    Some(property),
                    self.state.editor(&before),
                )?;
                let generated = NodeData::from(editor.node(id).expect("single scalar target"));
                let mut expected = before.node.as_ref().clone();
                let FieldDelta::Property { after, .. } = &delta.edit else {
                    return Err(invalid("scalar cause changed its field kind"));
                };
                expected.property = after.clone();
                if !exact_json_eq(&generated, &expected) {
                    return Err(invalid(
                        "scalar request changes more than the recorded field",
                    ));
                }
                delta
            };
        if !exact_json_eq(&json(&planned)?, d) {
            return Err(invalid("original scalar field differs"));
        }
        Ok(true)
    }
    /// Fee for verifying the original request, separate from the transition,
    /// its derived root, and the outer host's record envelope. The two inputs
    /// have already been admitted for traversal. A scalar/member keeps its
    /// identity and topology in both directions: joined old/new raw images
    /// supply the exact varying field and the current row supplies unchanged
    /// strings, Pin definitions and declaration ports. No before root is
    /// installed or invented by this preflight.
    pub fn record_replay_cause_upper(
        &self,
        d: &Value,
        r: &SemanticActionRequest,
        _reverse: bool,
        input: u64,
    ) -> Result<Option<Upper>, ProjectCommandError> {
        if !self.indexed_inline() {
            return Ok(None);
        }
        for tag in ["node_insert", "node_delete", "wire_patch", "pin_shape"] {
            if let Some(record) = d.get(tag) {
                let original = record
                    .get("request")
                    .ok_or_else(|| invalid("record cause request absent"))?;
                let shape = BlueprintDefinitionWitnessShape::from_value(original)?;
                // Differing outer requests fail structural equality before the
                // exact codec comparison allocates. Equal requests have this
                // same owning shape (including signed-zero comparison scratch).
                return shape.upper().map(Some);
            }
        }
        if !record_kind(d) {
            return Ok(None);
        }
        let mut shape = BlueprintDefinitionWitnessShape::from_value(d)?;
        shape.compact_bytes = shape.compact_bytes.max(input);
        if d.get("edit").is_some() {
            let (_, g, n) =
                parse_node_target(&r.target).ok_or_else(|| invalid("field cause scope missing"))?;
            let GraphTarget::Definition { graph, .. } = g;
            let k = BlueprintDefinitionRecordKey::Node(graph, n);
            let common = matches!(d["edit"]["field"].as_str(), Some("Title" | "Enabled"));
            // The common-field plan reads only old/new scalar text and ID.
            // Other fields clone one complete visual+author row, with exact
            // data and Pin inventory. The old field also appears in the delta.
            if !common && let Some(src) = self.record_shape(&k) {
                shape = shape.checked_add(src)?.checked_add(src)?;
            }
        }
        let mut upper = shape.upper()?;
        if d.get("member").is_some() {
            upper =
                super::definition_component::plus(upper, self.state.sparse_reference_upper(d)?)?;
        }
        Ok(Some(upper))
    }
}
fn record_kind(d: &Value) -> bool {
    ["moves", "member", "edit"]
        .iter()
        .any(|k| d.get(k).is_some())
}
