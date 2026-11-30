//! Current inline UI authoring commands. Persist only changed records, never a
//! second document image. Project supplies the original confirmed source.
use super::*;
use blueprint_editor::behavior::graph_actions::HostPricing;
#[cfg(test)]
use cell_project::ProjectDomainAdapter;
use cell_project::{ProjectCommandId, ProjectDomainPrepareContext, ProjectEditCursor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const UI_AUTHORING_EFFECT_SCHEMA: &str = "cell.ui.authoring_effect";
const UI_AUTHORING_NOOP_SCHEMA: &str = "cell.ui.authoring_noop";
const MAX_REQUEST_BYTES: usize = 256 * 1024;
const MAX_PATCHES: usize = 8192;
#[cfg(test)]
const MAX_PATH_DEPTH: usize = 48;
#[path = "current_behavior.rs"]
mod current_behavior;
#[path = "current_budget.rs"]
mod current_budget;
#[path = "current_plan.rs"]
mod current_plan;
#[path = "current_forward_cause.rs"]
pub(crate) mod forward_cause;
pub(crate) use current_budget::property_prepare;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "current_request_hint_tests.rs"]
mod current_request_hint_tests;
#[cfg(test)]
#[path = "authoring_record_mirror_tests.rs"]
pub(crate) mod record_test_mirror;

/// This list is the actual Reference producer, not merely the discover schema.
/// Cross-resource/source replacement and arbitrary business bindings are absent.
pub(crate) const OPERATIONS: &[&str] = &[
    "ui.property_set",
    "ui.properties_set",
    "ui.widget_create",
    "ui.widget_replace_content",
    "ui.widget_delete",
    "ui.widget_reparent",
    "ui.widget_reorder",
    "ui.layout_set",
    "ui.stylesheet_set",
    "ui.plot_curve_create",
    "ui.plot_curve_set",
    "ui.plot_curve_remove",
    "behavior.ensure",
    "behavior.event_handler_ensure",
    "behavior.event_handler_bind",
    "behavior.graph_create",
    "behavior.graph_rename",
    "behavior.graph_delete",
    "behavior.function_create",
    "behavior.task_create",
    "behavior.variable_create",
    "behavior.variable_set",
    "behavior.variable_delete",
    "behavior.local_create",
    "behavior.local_set",
    "behavior.local_delete",
    "behavior.interface_create",
    "behavior.interface_set",
    "behavior.interface_delete",
    "behavior.binding_create",
    "behavior.local_bind",
    "behavior.slot_initial_set",
    "behavior.host_node_create",
    "behavior.local_reference_create",
    "behavior.graph_actions",
    "blueprint.node_create",
    "blueprint.node_delete",
    "blueprint.nodes_delete",
    "blueprint.pin_connect",
    "blueprint.pin_disconnect",
    "blueprint.property_set",
    "blueprint.node_move",
    "blueprint.nodes_move",
    "blueprint.library_call_create",
    "blueprint.library_error_mode",
];
pub(super) fn is_local_operation(operation: &str) -> bool {
    current_plan::handles(operation) || matches!(operation, "ui.property_set" | "ui.properties_set")
}
pub(crate) fn handles(operation: &str) -> bool {
    OPERATIONS.contains(&operation) && !matches!(operation, "ui.property_set" | "ui.properties_set")
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Birth {
    project: db::ProjectId,
    asset: AssetId,
    command_id: ProjectCommandId,
    source_cursor: ProjectEditCursor,
}
impl Birth {
    fn from_context(c: &ProjectDomainPrepareContext) -> Self {
        Self {
            project: c.project(),
            asset: c.asset(),
            command_id: c.command_id(),
            source_cursor: c.source_cursor(),
        }
    }
    fn context(&self) -> ProjectDomainPrepareContext {
        ProjectDomainPrepareContext::new(
            self.project,
            self.asset,
            self.command_id,
            self.source_cursor,
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum Segment {
    Key(String),
    Index(u32),
    Node(UiNodeId),
    Child(UiNodeId),
    Series(cell_ui::plot::PlotSeriesId),
    Blueprint(blueprint_editor::BlueprintDefinitionRecordKey),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "presence", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Record {
    Missing,
    Present { value: Value },
}
impl Record {
    #[cfg(test)]
    fn value(&self) -> Option<&Value> {
        match self {
            Self::Missing => None,
            Self::Present { value } => Some(value),
        }
    }
    fn from(value: Option<&Value>) -> Self {
        value.map_or(Self::Missing, |v| Self::Present { value: v.clone() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
    pub(super) path: Vec<Segment>,
    // Option means key/element absence, distinct from an explicit JSON null.
    pub(super) before: Record,
    pub(super) after: Record,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoringEffect {
    schema_id: String,
    schema_version: u32,
    asset: AssetId,
    revision: u64,
    request: cell_semantics::SemanticActionRequest,
    request_bytes: u32,
    birth: Birth,
    plan: current_plan::Mutation,
}

/// Physical UI rows affected by a validated transition, including indirect
/// changes caused by widget retirement (curve removal and slot unbinding).
#[derive(Default)]
pub(crate) struct ChangedPageRows {
    pub(crate) widgets: BTreeSet<UiNodeId>,
    pub(crate) shell: bool,
    pub(crate) attachment: bool,
}

pub(crate) fn changed_page_rows(
    asset: AssetId,
    delta: &Value,
) -> Result<ChangedPageRows, ProjectCommandError> {
    let mut rows = ChangedPageRows::default();
    if delta.get("schema_id").and_then(Value::as_str) == Some(effect::UI_PROPERTY_RECORDS_SCHEMA) {
        let records = PropertyBatch::deserialize(delta).map_err(invalid)?;
        for edit in records.edits {
            rows.widgets.insert(effect::node_ref(asset, &edit.target)?);
        }
        return Ok(rows);
    }
    let effect = AuthoringEffect::deserialize(delta).map_err(invalid)?;
    match effect.plan {
        current_plan::Mutation::Tree {
            records,
            retired_curves,
            unbind,
        } => {
            rows.widgets = records.changed_widget_rows();
            rows.shell = !retired_curves.is_empty();
            rows.attachment = unbind.is_some();
        }
        current_plan::Mutation::Behavior { .. } => rows.attachment = true,
        current_plan::Mutation::Curve { .. } | current_plan::Mutation::Stylesheet { .. } => {
            rows.shell = true
        }
    }
    Ok(rows)
}
pub(super) struct AuthoringNoopWitness {
    revision: u64,
    request: Vec<u8>,
    proof: Value,
}
impl AuthoringNoopWitness {
    pub(super) fn retained_bytes(&self) -> u64 {
        // Fixed proof shape has five tiny keys, schema IDs and one command ID.
        self.request.capacity() as u64 + 2048
    }
}
fn same(a: &Value, b: &Value) -> Result<bool, ProjectCommandError> {
    Ok(match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        // Numeric token equality preserves integer/float representation and -0.
        (Value::Number(a), Value::Number(b)) => a.to_string() == b.to_string(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len()
                && a.iter().zip(b).try_fold(true, |same_so_far, (a, b)| {
                    Ok::<_, ProjectCommandError>(same_so_far && same(a, b)?)
                })?
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter().try_fold(true, |same_so_far, (key, value)| {
                    Ok::<_, ProjectCommandError>(
                        same_so_far
                            && b.get(key)
                                .map(|other| same(value, other))
                                .transpose()?
                                .unwrap_or(false),
                    )
                })?
        }
        _ => false,
    })
}
fn request_bytes(
    r: &cell_semantics::SemanticActionRequest,
) -> Result<Vec<u8>, ProjectCommandError> {
    struct Buffer(Vec<u8>);
    impl std::io::Write for Buffer {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if b.len() > MAX_REQUEST_BYTES.saturating_sub(self.0.len()) {
                return Err(std::io::Error::other("UI authoring request budget"));
            }
            self.0.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut output = Buffer(Vec::new());
    serde_json::to_writer(&mut output, r)
        .map_err(|_| budget("UI authoring request exceeds 256 KiB"))?;
    Ok(output.0)
}
fn add_upper(
    mut base: cell_project::ProjectDomainTypedActionUpperBound,
    other: cell_project::ProjectDomainTypedActionUpperBound,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    base.work_units = base
        .work_units
        .checked_add(other.work_units)
        .ok_or_else(|| budget("authoring work overflow"))?;
    base.staged_bytes = base
        .staged_bytes
        .checked_add(other.staged_bytes)
        .ok_or_else(|| budget("authoring stage overflow"))?;
    base.resident_bytes = base
        .resident_bytes
        .checked_add(other.resident_bytes)
        .ok_or_else(|| budget("authoring resident overflow"))?;
    Ok(base)
}
pub(super) fn sequence_prepare(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
    input: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    let a = root
        .attachment
        .as_ref()
        .ok_or_else(|| invalid("sequence requires a current attachment"))?;
    let d = root
        .definition()
        .ok_or_else(|| invalid("sequence requires an inline Definition"))?;
    let child = blueprint_editor::behavior::graph_actions::prepare_indexed_upper(d, r, input)?;
    let steps = match r.arguments.get("behavior.actions") {
        Some(SemanticValue::List(rows)) => rows.len(),
        _ => return Err(invalid("missing graph action list")),
    };
    let final_checks = sequence_final_prepare(root, a, r, input)?;
    let forecast = final_host_quote_cost(d.sequence_quote_work_upper(steps, input)?, steps, input)?;
    add_upper(
        add_upper(child, sequence_host_steps(root, a, r)?)?,
        add_upper(forecast, final_checks)?,
    )
}
type PhaseCap = cell_project::ProjectDomainTypedActionUpperBound;
#[derive(Clone, Copy)]
enum ApplyPhase {
    Prepare(Option<PhaseCap>),
    Transition(Option<PhaseCap>),
}
impl ApplyPhase {
    fn sequence_final_cap(self) -> Result<PhaseCap, ProjectCommandError> {
        match self {
            Self::Prepare(cap) | Self::Transition(cap) => {
                cap.ok_or_else(|| invalid("missing sequence final-host allowance"))
            }
        }
    }
}
impl blueprint_editor::behavior::graph_actions::HostPricing for UiOwningWorking {
    fn local_shape(&self) -> blueprint_editor::BlueprintDefinitionWitnessShape {
        blueprint_editor::BlueprintDefinitionWitnessShape {
            records: 1,
            objects: 1,
            fields: 2,
            strings: 4,
            arrays: 0,
            items: 0,
            compact_bytes: 96,
        }
    }
    fn local_key(&self, reference: &cell_semantics::SemanticRef) -> Option<cell_id::CellId> {
        self.local_property_node(reference)
            .map(|node| node.id.into_raw())
    }
    fn callback_upper(
        &self,
        id: cell_id::CellId,
        checks: u64,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        self.host_callback_upper(id, checks)
    }
}
fn sequence_host_steps(
    root: &UiOwningWorking,
    a: &AttachmentRoot,
    r: &SemanticActionRequest,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    blueprint_editor::behavior::graph_actions::host_steps_upper(
        a,
        r,
        root.local_shape(),
        |reference| root.local_key(reference),
        |id, checks| root.callback_upper(id, checks),
    )
}
fn sequence_final_prepare(
    root: &UiOwningWorking,
    a: &AttachmentRoot,
    request: &SemanticActionRequest,
    input: u64,
) -> Result<PhaseCap, ProjectCommandError> {
    a.sequence_final_prepare_upper(
        request,
        input,
        root.local_shape(),
        |reference| root.local_key(reference),
        |id, checks| root.host_callback_upper(id, checks),
    )
}
fn sequence_final_transition(
    root: &UiOwningWorking,
    a: &AttachmentRoot,
    delta: &Value,
    slot: Option<&Value>,
    reverse: bool,
) -> Result<PhaseCap, ProjectCommandError> {
    a.sequence_final_transition_upper(delta, slot, reverse, stored_local_key, |id, checks| {
        root.host_callback_upper(id, checks)
    })
}
/// Reconstruct the original phase allowance inside the reducer. Its temporary
/// numeric source walk has a separate upper from actual candidate validation.
fn final_host_quote_cost(
    work_units: u64,
    steps: usize,
    input: u64,
) -> Result<PhaseCap, ProjectCommandError> {
    let scratch = blueprint_editor::attachment_working::sequence_final_scratch_upper(steps, input)?;
    Ok(PhaseCap {
        work_units,
        staged_bytes: scratch,
        resident_bytes: scratch,
    })
}
fn stored_local_key(value: &Value) -> Option<cell_id::CellId> {
    effect::canonical_id::<UiNodeId>(value.get("node")?.as_str()?).map(UiNodeId::into_raw)
}
/// Read before quote admission. Caller can only shrink its own allowance with
/// a false hint: every path checks the borrowed original before owning work.
pub(super) fn request_extent_hint(value: &Value) -> Result<u64, ProjectCommandError> {
    value
        .get("request_bytes")
        .and_then(Value::as_u64)
        .filter(|n| (1..=MAX_REQUEST_BYTES as u64).contains(n))
        .ok_or_else(|| invalid("invalid UI authoring request_bytes"))
}
fn checked_raw_request(value: &Value) -> Result<(&Value, u64), ProjectCommandError> {
    let hint = request_extent_hint(value)?;
    let raw = value
        .get("request")
        .ok_or_else(|| invalid("missing original UI authoring request"))?;
    let actual = blueprint_editor::behavior::graph_actions::validate_raw_request_extent(raw)?;
    if actual != hint {
        return Err(invalid(
            "UI request_bytes differs from compact original request",
        ));
    }
    Ok((raw, actual))
}
pub(crate) fn typed_upper(
    source: &dyn ProjectDomainWorkingState,
    request: &cell_semantics::SemanticActionRequest,
    input: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    let state = source
        .as_any()
        .and_then(|s| s.downcast_ref::<UiOwningWorking>())
        .ok_or_else(|| invalid("UI authoring source root differs"))?;
    if request.operation.as_str() == blueprint_editor::behavior::graph_actions::OPERATION {
        return add_upper(
            sequence_prepare(state, request, input)?,
            current_budget::envelope_prepare(request, input, 1)?,
        );
    }
    if is_structure_operation(request.operation.as_str()) {
        return current_budget::prepare_tree(state, request, input);
    }
    if request.operation.as_str() == "ui.stylesheet_set" {
        let Some(SemanticValue::Text(css)) = request.arguments.get("ui.stylesheet") else {
            return Err(invalid("stylesheet_set requires Text"));
        };
        return Ok(current_budget::stylesheet(state, css, input, true)?.peak);
    }
    if request.operation.as_str().starts_with("ui.plot_curve_") {
        return current_budget::curve_prepare(state, request, input);
    }
    if request.operation.as_str() == "behavior.ensure" {
        return current_budget::ensure(state, input, state.attachment.is_none(), true)
            .map(|c| c.peak);
    }
    let handler = matches!(
        request.operation.as_str(),
        "behavior.event_handler_ensure" | "behavior.event_handler_bind"
    );
    let event = if handler {
        state.handler_shape(request)?
    } else {
        (0, 0, 0)
    };
    if let Some(a) = &state.attachment {
        let target = match request.arguments.get("behavior.target") {
            Some(SemanticValue::Reference(v)) => {
                state.local_property_node(v).map(|n| n.id.into_raw())
            }
            _ => None,
        };
        let widget = state.local_shape();
        if let Some(q) =
            a.compound_prepare_quote(request, input, event, widget, target, |k, n| {
                state.host_callback_upper(k, n)
            })?
        {
            let mut combined = add_upper(q, current_budget::envelope_prepare(request, input, 1)?)?;
            combined.work_units = combined
                .work_units
                .checked_add(state.curve_request_work(request)?)
                .ok_or_else(|| budget("UI Plot request Work overflow"))?;
            return Ok(combined);
        }
    } else if request.operation.as_str() == "behavior.event_handler_ensure" {
        return add_upper(
            blueprint_editor::BlueprintWorkingDefinition::first_handler_prepare_upper(
                input, event,
            )?,
            current_budget::ensure(state, input, true, true)?.peak,
        );
    }
    if request.operation.as_str() == "blueprint.library_call_create"
        && let Some(d) = state.definition()
        && let Some(q) = d.builtin_or_insert_prepare_upper(request, input)?
    {
        return add_upper(q, current_budget::envelope_prepare(request, input, 1)?);
    }
    if let Some(definition) = state.definition()
        && let Some(upper) = definition.prepare_with_candidate_upper(request, input)?
    {
        let witness = definition.record_witness_prepare_upper(request, input)?;
        return add_upper(
            add_upper(upper, witness)?,
            current_budget::envelope_prepare(request, input, 1)?,
        );
    }
    Err(ProjectCommandError::new(
        cell_project::ProjectErrorCode::Unsupported,
        format!(
            "UI operation {} has no measured local preparation",
            request.operation
        ),
    ))
}

fn sequence_transition(
    root: &UiOwningWorking,
    value: &Value,
    raw_request: &Value,
    delta: &Value,
    slot: Option<&Value>,
    reverse: bool,
    input: u64,
) -> Result<cell_project::ProjectDomainTransitionUpperBound, ProjectCommandError> {
    let a = root
        .attachment
        .as_ref()
        .ok_or_else(|| invalid("missing sequence attachment"))?;
    let d = a
        .working_definition()
        .ok_or_else(|| invalid("missing sequence Definition"))?;
    // Drop the final-host forecast's scope before owning the original request
    // and its separate verification window.
    let checks = sequence_final_transition(root, a, delta, slot, reverse)?;
    let steps = delta
        .field_path("/definition_sequence/steps")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("missing graph sequence receipt"))?
        .len();
    let forecast = final_host_quote_cost(
        d.sequence_receipt_quote_work_upper(steps, 0, input)?,
        steps,
        input,
    )?;
    let shared = add_upper(checks, forecast)?;
    let wire = blueprint_editor::BlueprintDefinitionWitnessShape::from_value(delta)?.compact_bytes;
    let child = blueprint_editor::behavior::graph_actions::transition_sequence_upper(
        d, delta, reverse, wire,
    )?;
    let slot_paths = slot.map(|slot| a.slot_transition_quote(slot)).transpose()?;
    let mut inverse = PhaseCap::default();
    if reverse {
        inverse = child.peak;
        if let Some(paths) = slot_paths {
            inverse = add_upper(inverse, paths.upper()?)?;
        }
    }
    let request = SemanticActionRequest::deserialize(raw_request).map_err(invalid)?;
    let window = blueprint_editor::behavior::graph_actions::verification_window(
        d, delta, reverse, wire, &request,
    )?;
    let verified = window.upper();
    let mut phases = add_upper(inverse, verified)?;
    if reverse
        && window.uses_sequential_resident()
        && let Some(restored) = child.retained_resident_bytes
    {
        // The inverse reducer's temporaries are gone when the independent
        // forward proof starts. Its restored root and Slot are still live.
        let proof = restored
            .checked_add(slot_paths.map_or(0, |q| q.paths_retained))
            .and_then(|n| n.checked_add(verified.resident_bytes))
            .ok_or_else(|| budget("UI inverse sequence Resident overflow"))?;
        phases.resident_bytes = inverse.resident_bytes.max(proof);
    }
    let mut peak = add_upper(shared, phases)?;
    peak = add_upper(peak, sequence_host_steps(root, a, &request)?)?;
    // The forward verification returns the same normalized child rows
    // and its actual target births. Undo retains its inverse candidate while
    // its independent forward verification is dropped. A UI target is a
    // fixed Widget ID inside the already-priced Slot row, and the attachment
    // is stored inline in the UI root.
    let retained = child
        .retained_resident_bytes
        .map(|bytes| {
            bytes
                .checked_add(slot_paths.map_or(0, |q| q.paths_retained))
                .and_then(|n| n.checked_add(size_of::<UiOwningWorking>() as u64 + 256))
                .ok_or_else(|| budget("UI sequence retained allocation overflow"))
        })
        .transpose()?;
    peak = add_upper(peak, current_budget::envelope_transition(value, input, 1)?)?;
    peak.resident_bytes = peak.resident_bytes.max(retained.unwrap_or(0));
    Ok(cell_project::ProjectDomainTransitionUpperBound {
        peak,
        retained_resident_bytes: retained,
    })
}

pub(super) fn current_transition(
    root: &UiOwningWorking,
    value: &Value,
    reverse: bool,
    input: u64,
) -> Result<Option<cell_project::ProjectDomainTransitionUpperBound>, ProjectCommandError> {
    if value.get("schema_id").and_then(Value::as_str) == Some(effect::UI_PROPERTY_RECORDS_SCHEMA) {
        return current_budget::property(root, value, reverse, input).map(Some);
    }
    let (raw_request, request_extent) = checked_raw_request(value)?;
    match value.field_path("/plan/kind").and_then(Value::as_str) {
        Some("tree") => {
            let mut q = current_budget::transition_tree(
                root,
                value
                    .get("plan")
                    .ok_or_else(|| invalid("missing tree plan"))?,
                reverse,
                input,
            )?;
            q.peak = add_upper(q.peak, current_budget::wrapper_input(value, input)?)?;
            Ok(Some(q))
        }
        Some("stylesheet") => {
            let path = if reverse {
                "/plan/before"
            } else {
                "/plan/after"
            };
            let mut q = current_budget::stylesheet(
                root,
                value
                    .field_path(path)
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("missing UI stylesheet record"))?,
                input,
                false,
            )?;
            q.peak = add_upper(q.peak, current_budget::wrapper_input(value, input)?)?;
            Ok(Some(q))
        }
        Some("behavior") => {
            if value
                .field_path("/plan/edit/operation")
                .and_then(Value::as_str)
                == Some("ensure")
            {
                let mut q = current_budget::ensure(root, input, !reverse, false)?;
                q.peak = add_upper(
                    q.peak,
                    current_budget::envelope_transition(value, input, 1)?,
                )?;
                return Ok(Some(q));
            }
            let edit = value
                .field_path("/plan/edit")
                .ok_or_else(|| invalid("missing behavior edit"))?;
            if edit.get("operation").and_then(Value::as_str) == Some("first_handler") {
                let params = edit
                    .field_path("/created/source/definition/events")
                    .and_then(Value::as_array)
                    .and_then(|e| e.first())
                    .and_then(|e| e.get("parameters"))
                    .and_then(Value::as_array)
                    .ok_or_else(|| invalid("missing new event parameters"))?;
                let stats =
                    params
                        .iter()
                        .try_fold((0u64, 0u64, 0u64), |(n, names, width), p| {
                            Ok::<_, ProjectCommandError>((
                                n + 1,
                                names
                                    + p.get("name")
                                        .and_then(Value::as_str)
                                        .ok_or_else(|| invalid("missing port name"))?
                                        .len() as u64,
                                width.max(16),
                            ))
                        })?;
                let mut q = current_budget::ensure(root, input, !reverse, false)?;
                q.peak = add_upper(
                    q.peak,
                    blueprint_editor::BlueprintWorkingDefinition::first_handler_prepare_upper(
                        input, stats,
                    )?,
                )?;
                q.peak = add_upper(
                    q.peak,
                    current_budget::envelope_transition(value, input, 1)?,
                )?;
                if !reverse {
                    q.retained_resident_bytes = None;
                } // Non-empty first-event installation has a larger retained graph than the empty seed.
                return Ok(Some(q));
            }
            if !matches!(
                edit.get("operation").and_then(Value::as_str),
                Some("definition" | "slot")
            ) {
                return Err(invalid("unknown behavior edit kind"));
            }
            let slot = edit
                .get("effect")
                .or_else(|| edit.get("slot_effect"))
                .filter(|v| !v.is_null());
            let delta = edit.get("delta");
            let sequence = delta.filter(|v| v.get("definition_sequence").is_some());
            if sequence.is_some()
                != (raw_request.get("operation").and_then(Value::as_str)
                    == Some(blueprint_editor::behavior::graph_actions::OPERATION))
            {
                return Err(invalid("graph sequence and original operation differ"));
            }
            if let Some(sequence) = sequence {
                return sequence_transition(
                    root,
                    value,
                    raw_request,
                    sequence,
                    slot,
                    reverse,
                    input,
                )
                .map(Some);
            }
            let a = root
                .attachment
                .as_ref()
                .ok_or_else(|| invalid("behavior record source missing"))?;
            let d = a
                .working_definition()
                .ok_or_else(|| invalid("behavior record requires Inline definition"))?;
            let request_bytes = request_extent;
            let request = SemanticActionRequest::deserialize(raw_request).map_err(invalid)?;
            let envelope = current_budget::envelope_transition(value, input, 1)?;
            let mut slot_peak = Default::default();
            let mut retained_slot = 0;
            if let Some(slot) = slot {
                let paths = a.slot_transition_quote(slot)?;
                let host = a.slot_effect_host_quote(slot, stored_local_key, |k, n| {
                    root.host_callback_upper(k, n)
                })?;
                retained_slot = paths.paths_retained + paths.values_native;
                slot_peak = add_upper(paths.upper()?, host)?;
            }
            let widget = root.local_shape();
            let event = if matches!(
                request.operation.as_str(),
                "behavior.event_handler_ensure" | "behavior.event_handler_bind"
            ) {
                root.handler_shape(&request)?
            } else {
                (0, 0, 0)
            };
            let target = match request.arguments.get("behavior.target") {
                Some(SemanticValue::Reference(r)) => {
                    root.local_property_node(r).map(|n| n.id.into_raw())
                }
                _ => None,
            };
            let replay = if delta.is_none()
                || delta.is_some_and(|v| v.get("definition_declarations").is_some())
            {
                a.compound_replay_cause_upper(
                    delta,
                    slot,
                    &request,
                    reverse,
                    request_bytes,
                    event,
                    widget,
                    target,
                    |k, n| root.host_callback_upper(k, n),
                )?
            } else {
                None
            };
            let mut w = if let Some(delta) = delta {
                let host =
                    a.definition_effect_host_quote(delta, |k, n| root.host_callback_upper(k, n))?;
                let mut w = if let Some(mut q) =
                    d.declaration_transition_upper(delta, reverse, input)?
                {
                    let cause = replay.ok_or_else(|| invalid("Definition replay price missing"))?;
                    q.peak = if reverse {
                        add_upper(q.peak, cause)?
                    } else {
                        cause
                    };
                    q
                } else {
                    let mut q = d
                        .transition_upper(delta, reverse, input)?
                        .ok_or_else(|| invalid("unpriced Definition history record"))?;
                    let verify = d
                        .record_replay_cause_upper(delta, &request, reverse, request_bytes)?
                        .ok_or_else(|| invalid("unpriced Definition intent proof"))?;
                    q.peak = add_upper(q.peak, verify)?;
                    q
                };
                w.peak = add_upper(w.peak, host)?;
                w.peak.work_units = w
                    .peak
                    .work_units
                    .checked_add(root.curve_transition_work(delta, input)?)
                    .ok_or_else(|| budget("UI Plot transition Work overflow"))?;
                w
            } else {
                cell_project::ProjectDomainTransitionUpperBound {
                    peak: replay.ok_or_else(|| invalid("unpriced Slot cause"))?,
                    retained_resident_bytes: Some(0),
                }
            };
            w.peak = add_upper(add_upper(w.peak, slot_peak)?, envelope)?;
            w.retained_resident_bytes = w.retained_resident_bytes.and_then(|v| {
                v.checked_add(retained_slot + size_of::<UiOwningWorking>() as u64 + 256)
            });
            w.peak.resident_bytes = w
                .peak
                .resident_bytes
                .max(w.retained_resident_bytes.unwrap_or(0));
            return Ok(Some(w));
        }
        Some("curve") => {
            let mut q = current_budget::curve_transition(
                root,
                value
                    .get("plan")
                    .ok_or_else(|| invalid("missing curve plan"))?,
                reverse,
                input,
            )?;
            q.peak = add_upper(q.peak, current_budget::wrapper_input(value, input)?)?;
            Ok(Some(q))
        }
        _ => Ok(None),
    }
}
#[cfg(test)]
fn diff_records(
    a: &Value,
    b: &Value,
    path: &mut Vec<Segment>,
    out: &mut Vec<Patch>,
) -> Result<(), ProjectCommandError> {
    if path.len() > MAX_PATH_DEPTH || out.len() > MAX_PATCHES {
        return Err(budget("UI authoring record patch budget"));
    }
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
            for key in keys {
                path.push(Segment::Key(key.clone()));
                match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => diff_records(a, b, path, out)?,
                    (a, b) => out.push(Patch {
                        path: path.clone(),
                        before: Record::from(a),
                        after: Record::from(b),
                    }),
                }
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if matches!(path.as_slice(), [Segment::Key(key)] if key == "nodes") {
                if a.len() == b.len()
                    && a.iter().zip(b).try_fold(true, |equal, (a, b)| {
                        Ok::<_, ProjectCommandError>(equal && same(a, b)?)
                    })?
                {
                    return Ok(());
                }
                let old = node_records(a)?;
                let new = node_records(b)?;
                let keys: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
                for id in keys {
                    path.push(Segment::Node(id));
                    match (old.get(&id), new.get(&id)) {
                        (Some(a), Some(b)) => diff_records(a, b, path, out)?,
                        (a, b) => out.push(Patch {
                            path: path.clone(),
                            before: Record::from(a.copied()),
                            after: Record::from(b.copied()),
                        }),
                    }
                    path.pop();
                }
                if out.len() > MAX_PATCHES {
                    return Err(budget("UI authoring patch count"));
                }
                return Ok(());
            }
            let n = a.len().min(b.len());
            for i in 0..n {
                path.push(Segment::Index(i.try_into().map_err(invalid)?));
                diff_records(&a[i], &b[i], path, out)?;
                path.pop();
            }
            for i in (n..a.len()).rev() {
                path.push(Segment::Index(i.try_into().map_err(invalid)?));
                out.push(Patch {
                    path: path.clone(),
                    before: Record::from(Some(&a[i])),
                    after: Record::Missing,
                });
                path.pop();
            }
            for (i, value) in b.iter().enumerate().skip(n) {
                path.push(Segment::Index(i.try_into().map_err(invalid)?));
                out.push(Patch {
                    path: path.clone(),
                    before: Record::Missing,
                    after: Record::from(Some(value)),
                });
                path.pop();
            }
        }
        _ => {
            if !same(a, b)? {
                out.push(Patch {
                    path: path.clone(),
                    before: Record::from(Some(a)),
                    after: Record::from(Some(b)),
                });
            }
        }
    }
    if out.len() > MAX_PATCHES {
        return Err(budget("UI authoring patch count"));
    }
    Ok(())
}
#[cfg(test)]
fn validate_patch(p: &Patch) -> Result<(), ProjectCommandError> {
    if p.path.is_empty()
        || p.path.len() > MAX_PATH_DEPTH
        || p.before.value().is_none() && p.after.value().is_none()
    {
        return Err(invalid("UI authoring patch path/absence differs"));
    }
    let Some(Segment::Key(root)) = p.path.first() else {
        return Err(invalid("UI authoring root field missing"));
    };
    if !matches!(
        root.as_str(),
        "attachment" | "plot_curves" | "stylesheet" | "nodes"
    ) {
        return Err(invalid(
            "UI authoring patch escapes its owned record families",
        ));
    }
    if p.path.len() == 1 && root == "attachment" && p.before.value().is_some_and(|v| !v.is_null()) {
        return Err(invalid(
            "existing UI attachment cannot be replaced as one record",
        ));
    }
    if p.path.len() == 1
        && root == "plot_curves"
        && p.before.value().is_some()
        && p.after.value().is_some()
    {
        return Err(invalid(
            "existing Plot list cannot be replaced as one record",
        ));
    }
    if p.path.len() == 1 && root == "nodes" {
        return Err(invalid("UI authoring cannot replace the node array"));
    }
    if root == "nodes" {
        let Some(Segment::Node(id)) = p.path.get(1) else {
            return Err(invalid(
                "UI node records require a complete stable NodeId path",
            ));
        };
        if p.path
            .get(2)
            .is_some_and(|s| matches!(s, Segment::Key(key) if key == "id"))
        {
            return Err(invalid("UI node identity is immutable"));
        }
        if p.path.len() == 2 {
            for value in [p.before.value(), p.after.value()].into_iter().flatten() {
                if node_record_id(value)? != *id {
                    return Err(invalid("UI node record identity differs from its path"));
                }
            }
        }
    }
    if p.path.iter().enumerate().any(|(index, segment)| {
        matches!(segment, Segment::Node(_)) && (root != "nodes" || index != 1)
    }) {
        return Err(invalid("UI NodeId segment escapes the root node records"));
    }
    for s in &p.path {
        if matches!(s,Segment::Key(k) if k.is_empty()||k.len()>256) {
            return Err(invalid("UI authoring patch key budget"));
        }
    }
    if let (Some(a), Some(b)) = (p.before.value(), p.after.value()) {
        if same(a, b)? {
            return Err(invalid("unchanged UI authoring patch"));
        }
        if matches!(a, Value::Object(_) | Value::Array(_))
            && matches!(b, Value::Object(_) | Value::Array(_))
        {
            return Err(invalid(
                "existing compound author records require local field patches",
            ));
        }
    }
    Ok(())
}
#[cfg(test)]
fn node_record_id(value: &Value) -> Result<UiNodeId, ProjectCommandError> {
    value
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("UI node record has no typed identity"))?
        .parse()
        .map_err(invalid)
}
#[cfg(test)]
fn node_records(values: &[Value]) -> Result<BTreeMap<UiNodeId, &Value>, ProjectCommandError> {
    let mut indexed = BTreeMap::new();
    let mut previous = None;
    for value in values {
        let id = node_record_id(value)?;
        if previous.is_some_and(|old| old >= id) {
            return Err(invalid("UI node records require unique canonical ID order"));
        }
        previous = Some(id);
        indexed.insert(id, value);
    }
    Ok(indexed)
}
#[cfg(test)]
fn node_record_position(
    values: &[Value],
    id: UiNodeId,
) -> Result<Result<usize, usize>, ProjectCommandError> {
    let mut failure = None;
    let position = values.binary_search_by(|value| match node_record_id(value) {
        Ok(found) => found.cmp(&id),
        Err(error) => {
            failure = Some(error);
            std::cmp::Ordering::Equal
        }
    });
    failure.map_or(Ok(position), Err)
}
#[cfg(test)]
fn apply_patch(root: &mut Value, p: &Patch, reverse: bool) -> Result<(), ProjectCommandError> {
    let (before, after) = if reverse {
        (p.after.value(), p.before.value())
    } else {
        (p.before.value(), p.after.value())
    };
    let mut parent = root;
    for segment in &p.path[..p.path.len() - 1] {
        parent = match segment {
            Segment::Child(_) | Segment::Series(_) | Segment::Blueprint(_) => {
                return Err(invalid("stable placement requires tree reducer"));
            }
            Segment::Key(k) => parent.as_object_mut().and_then(|v| v.get_mut(k)),
            Segment::Index(i) => parent.as_array_mut().and_then(|v| v.get_mut(*i as usize)),
            Segment::Node(id) => {
                let a = parent
                    .as_array_mut()
                    .ok_or_else(|| invalid("UI node path requires its node records"))?;
                let index = node_record_position(a, *id)?
                    .map_err(|_| invalid("UI node path identity is absent"))?;
                a.get_mut(index)
            }
        }
        .ok_or_else(|| invalid("UI authoring patch parent differs"))?;
    }
    match p.path.last().expect("validated path") {
        Segment::Child(_) | Segment::Series(_) | Segment::Blueprint(_) => {
            return Err(invalid("stable placement requires tree reducer"));
        }
        Segment::Key(k) => {
            let map = parent
                .as_object_mut()
                .ok_or_else(|| invalid("UI authoring patch object differs"))?;
            match (map.get(k), before) {
                (None, None) => {}
                (Some(a), Some(b)) if same(a, b)? => {}
                _ => return Err(invalid("UI authoring exact previous record differs")),
            }
            if let Some(value) = after {
                map.insert(k.clone(), value.clone());
            } else {
                map.remove(k);
            }
        }
        Segment::Index(i) => {
            let a = parent
                .as_array_mut()
                .ok_or_else(|| invalid("UI authoring patch array differs"))?;
            let i = *i as usize;
            if let Some(expected) = before {
                if !a
                    .get(i)
                    .map(|v| same(v, expected))
                    .transpose()?
                    .unwrap_or(false)
                {
                    return Err(invalid("UI authoring exact previous row differs"));
                }
                if let Some(value) = after {
                    a[i] = value.clone();
                } else {
                    a.remove(i);
                }
            } else {
                if i > a.len() {
                    return Err(invalid("UI authoring inserted row position differs"));
                }
                a.insert(i, after.expect("validated absence").clone());
            }
        }
        Segment::Node(id) => {
            let a = parent
                .as_array_mut()
                .ok_or_else(|| invalid("UI node record parent differs"))?;
            match (node_record_position(a, *id)?, before, after) {
                (Ok(index), Some(old), new) if same(&a[index], old)? => match new {
                    Some(value) => {
                        a[index] = value.clone();
                    }
                    None => {
                        a.remove(index);
                    }
                },
                (Err(index), None, Some(value)) => {
                    a.insert(index, value.clone());
                }
                _ => {
                    return Err(invalid(
                        "UI node record exact identity/previous value differs",
                    ));
                }
            }
        }
    }
    Ok(())
}
fn check_wire_size<T: Serialize>(
    value: &T,
    limit: usize,
    label: &str,
) -> Result<(), ProjectCommandError> {
    struct Bound(usize);
    impl std::io::Write for Bound {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(b.len())
                .ok_or_else(|| std::io::Error::other("record limit"))?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Bound(limit), value).map_err(|_| budget(label))
}
impl AuthoringEffect {
    fn take_definition_delta(&mut self) -> Option<Value> {
        if let current_plan::Mutation::Behavior {
            edit: current_behavior::BehaviorEdit::Definition { delta, .. },
        } = &mut self.plan
        {
            Some(std::mem::take(delta))
        } else {
            None
        }
    }
    fn into_wire(mut self) -> Result<Value, ProjectCommandError> {
        let child = self.take_definition_delta();
        let mut value = serde_json::to_value(self).map_err(invalid)?;
        if let Some(child) = child {
            *value
                .get_mut("plan")
                .and_then(|p| p.get_mut("edit"))
                .and_then(|e| e.get_mut("delta"))
                .ok_or_else(|| invalid("missing UI Definition field"))? = child;
        }
        Ok(value)
    }
}
/// The typed child payload is an opaque serde_json::Value, whose decode cannot
/// add default fields. Compare every other typed field to its original encoding.
fn same_envelope(
    actual: &Value,
    expected: &Value,
    opaque: &[&str],
) -> Result<bool, ProjectCommandError> {
    let Some((field, rest)) = opaque.split_first() else {
        return Ok(true);
    };
    let (Some(left), Some(right)) = (actual.as_object(), expected.as_object()) else {
        return Ok(false);
    };
    if left.len() != right.len() {
        return Ok(false);
    }
    for (key, value) in left {
        let Some(other) = right.get(key) else {
            return Ok(false);
        };
        if !(if key == *field {
            same_envelope(value, other, rest)?
        } else {
            same(value, other)?
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}
fn decode_normalized(
    asset: AssetId,
    value: &Value,
) -> Result<AuthoringEffect, ProjectCommandError> {
    checked_raw_request(value)?;
    check_wire_size(
        value,
        MAX_STRUCTURE_EFFECT_BYTES,
        "UI authoring effect exceeds 4 MiB",
    )?;
    let mut e = AuthoringEffect::deserialize(value).map_err(invalid)?;
    let child = e.take_definition_delta();
    let echo = serde_json::to_value(&e).map_err(invalid)?;
    let valid = if let Some(child) = child {
        if let current_plan::Mutation::Behavior {
            edit: current_behavior::BehaviorEdit::Definition { delta, .. },
        } = &mut e.plan
        {
            *delta = child;
        }
        same_envelope(&echo, value, &["plan", "edit", "delta"])?
    } else {
        same(&echo, value)?
    };
    if !valid {
        return Err(invalid(
            "UI authoring effect requires complete canonical object fields",
        ));
    }
    if e.plan.persistent_arity() > MAX_PATCHES {
        return Err(budget("UI edit record count exceeds profile"));
    }
    if e.schema_id != UI_AUTHORING_EFFECT_SCHEMA
        || e.schema_version != 1
        || e.asset != asset
        || e.birth.asset != asset
        || !handles(e.request.operation.as_str())
        || e.request.expected_revision != Some(e.revision)
        || e.request.dry_run
    {
        return Err(invalid("UI authoring effect source/header differs"));
    }
    Ok(e)
}
fn decode(asset: AssetId, value: &Value) -> Result<AuthoringEffect, ProjectCommandError> {
    let effect = decode_normalized(asset, value)?;
    if let current_plan::Mutation::Behavior { edit } = &effect.plan {
        edit.shape(asset, &effect.request, &effect.birth)?;
    }
    effect
        .plan
        .validate_shape(effect.request.operation.as_str())?;
    Ok(effect)
}
pub(super) fn validate_persisted(asset: AssetId, value: &Value) -> Result<(), ProjectCommandError> {
    let e = decode(asset, value)?;
    record_work(|stats| stats.authoring_persisted_decodes += 1);
    if e.plan.is_empty() {
        return Err(invalid("UI authoring no-op cannot persist"));
    }
    Ok(())
}
fn validate_local_stylesheet(css: &str) -> Result<(), ProjectCommandError> {
    // Match EUI's non-nested comment stripping before examining declaration
    // names. Comments cannot hide a resource/binding field or url/import token.
    let mut clean = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(begin) = rest.find("/*") {
        clean.push_str(&rest[..begin]);
        let after = &rest[begin + 2..];
        let end = after
            .find("*/")
            .ok_or_else(|| invalid("unterminated stylesheet comment"))?;
        rest = &after[end + 2..];
    }
    clean.push_str(rest);
    let lower = clean.to_ascii_lowercase();
    if lower.contains("url(") || lower.contains("@import") {
        return Err(invalid("stylesheet sources require a resource transaction"));
    }
    let mut tail = lower.as_str();
    while let Some(open) = tail.find('{') {
        let block = &tail[open + 1..];
        let end = block
            .find('}')
            .ok_or_else(|| invalid("incomplete stylesheet block"))?;
        for declaration in block[..end].split(';') {
            let Some((key, _)) = declaration.split_once(':') else {
                continue;
            };
            let key = key.trim();
            if key.starts_with("bind")
                || key.starts_with("command")
                || key.starts_with("source")
                || (key.starts_with("on") && key != "on-color")
                || matches!(
                    key,
                    "src" | "resource" | "asset" | "file" | "path" | "id" | "font-file"
                )
            {
                return Err(invalid(
                    "stylesheet cannot install identity, binding or source declarations",
                ));
            }
        }
        tail = &block[end + 1..];
    }
    Ok(())
}
pub(super) fn record_diff(
    asset: AssetId,
    patches: &[Patch],
) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
    if patches.len() > MAX_PATCHES {
        return Err(budget("UI Diff record count exceeds profile"));
    }
    let mut forward = SemanticDiff::default();
    let mut reverse = SemanticDiff::default();
    for p in patches {
        let path = serde_json::to_vec(&p.path).map_err(invalid)?;
        let target = cell_semantics::SemanticRef::document_path(
            "ui.authoring_record".parse().unwrap(),
            asset.into_raw(),
            cell_semantics::SemanticPath::new(format!(
                "ui/authoring-records/{}",
                db::BlobId::for_bytes(&path).hex()
            ))
            .map_err(invalid)?,
        );
        #[derive(Serialize)]
        struct Witness<'a> {
            path: &'a [Segment],
            record: &'a Record,
        }
        let witness = |record: &Record| {
            serde_json::to_string(&Witness {
                path: &p.path,
                record,
            })
            .map(SemanticValue::Text)
            .map_err(invalid)
        };
        let old = witness(&p.before)?;
        let new = witness(&p.after)?;
        forward
            .changes
            .push(cell_semantics::SemanticChange::PropertyChanged {
                target: target.clone(),
                property: "ui.authoring_record".parse().unwrap(),
                before: Some(old.clone()),
                after: Some(new.clone()),
            });
        reverse
            .changes
            .push(cell_semantics::SemanticChange::PropertyChanged {
                target,
                property: "ui.authoring_record".parse().unwrap(),
                before: Some(new),
                after: Some(old),
            });
    }
    reverse.changes.reverse();
    Ok((forward, reverse))
}
pub(super) fn property_records(
    batch: &PropertyBatch,
) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
    let key = |field: &str| Segment::Key(field.into());
    let mut changes = Vec::with_capacity(batch.edits.len());
    for edit in &batch.edits {
        if edit.before == edit.after {
            continue;
        }
        let id = effect::node_ref(batch.asset, &edit.target)?;
        let mut path = vec![key("nodes"), Segment::Node(id)];
        match edit.property.as_str() {
            "name" | "visible" => path.push(key(&edit.property)),
            "text" => path.extend([key("content"), key("text")]),
            property if property.starts_with("attribute.") => {
                path.extend([key("content"), key("attributes"), key(&property[10..])])
            }
            _ => return Err(invalid("unknown property record path")),
        }
        let record = |value: &SemanticValue| -> Result<Record, ProjectCommandError> {
            Ok(match value {
                SemanticValue::Null if edit.property.starts_with("attribute.") => Record::Missing,
                SemanticValue::Text(text) => Record::Present {
                    value: Value::String(text.clone()),
                },
                SemanticValue::Bool(b) => Record::Present {
                    value: Value::Bool(*b),
                },
                _ => return Err(invalid("unexpected UI property value")),
            })
        };
        changes.push(Patch {
            path,
            before: record(&edit.before)?,
            after: record(&edit.after)?,
        });
    }
    record_diff(batch.asset, &changes)
}
impl UiOwningWorking {
    pub(super) fn prepare_authoring(
        &self,
        asset: AssetId,
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
        context: Option<&ProjectDomainPrepareContext>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !handles(request.operation.as_str()) {
            return Ok(None);
        }
        if asset != self.asset || request.expected_revision != Some(revision) || request.dry_run {
            return Err(invalid(
                "UI authoring requires exact owner and current revision",
            ));
        }
        let context = context.ok_or_else(|| {
            invalid("confirmed UI authoring requires the original Project command/source cursor")
        })?;
        if context.asset() != asset {
            return Err(invalid("UI authoring Project context owner differs"));
        }
        let extent = blueprint_editor::behavior::graph_actions::validate_request_extent(request)?;
        record_work(|stats| stats.authoring_prepares += 1);
        let birth = Birth::from_context(context);
        let mut after = None;
        let cap =
            if request.operation.as_str() == blueprint_editor::behavior::graph_actions::OPERATION {
                let a = self
                    .attachment
                    .as_ref()
                    .ok_or_else(|| invalid("sequence requires an attachment"))?;
                Some(sequence_final_prepare(self, a, request, extent)?)
            } else {
                None
            };
        let plan = current_plan::Mutation::prepare(self, request, &birth, &mut after)?;
        if matches!(after, Some(current_behavior::PreparedChild::VerifiedNoop)) {
            // Its ephemeral child proof has no persistent record identity.
            // Only the UI's own request/source-bound witness may escape.
            return self.confirm_authoring_noop(revision, request).map(Some);
        }
        let candidate = plan.apply(self, false, after, ApplyPhase::Prepare(cap))?;
        let (diff, reverse_diff) = plan.diff(self, &candidate)?;
        let effect = AuthoringEffect {
            schema_id: UI_AUTHORING_EFFECT_SCHEMA.into(),
            schema_version: 1,
            asset,
            revision,
            request: request.clone(),
            request_bytes: u32::try_from(extent)
                .map_err(|_| budget("UI request extent overflow"))?,
            birth,
            plan,
        };
        check_wire_size(
            &(&diff, &reverse_diff),
            MAX_STRUCTURE_DIFF_BYTES,
            "UI authoring paired Diff exceeds 8 MiB",
        )?;
        if effect.plan.persistent_arity() > MAX_PATCHES {
            return Err(budget("UI authoring record count exceeds profile"));
        }
        effect
            .plan
            .validate_shape(effect.request.operation.as_str())?;
        if let current_plan::Mutation::Behavior { edit } = &effect.plan {
            edit.shape(asset, &effect.request, &effect.birth)?;
        }
        let value = effect.into_wire()?;
        check_wire_size(
            &value,
            MAX_STRUCTURE_EFFECT_BYTES,
            "UI authoring effect exceeds 4 MiB",
        )?;
        if diff.changes.is_empty() {
            if !reverse_diff.changes.is_empty() {
                return Err(invalid("unchanged authoring records have nonempty Diff"));
            }
            return self.confirm_authoring_noop(revision, request).map(Some);
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: value,
            diff,
            reverse_diff,
        }))
    }
    fn confirm_authoring_noop(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainDeltaResult, ProjectCommandError> {
        let proof = serde_json::json!({
            "schema_id": UI_AUTHORING_NOOP_SCHEMA, "schema_version": 1,
            "asset": self.asset, "revision": revision, "request_id": request.request_id
        });
        *self
            .authoring_noop
            .lock()
            .map_err(|_| invalid("UI authoring no-op witness unavailable"))? =
            Some(AuthoringNoopWitness {
                revision,
                request: request_bytes(request)?,
                proof: proof.clone(),
            });
        Ok(ProjectDomainDeltaResult {
            delta: proof,
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        })
    }
    pub(super) fn check_authoring_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if prepared.delta.get("schema_id").and_then(Value::as_str) != Some(UI_AUTHORING_NOOP_SCHEMA)
        {
            return Ok(false);
        }
        let witness = self
            .authoring_noop
            .lock()
            .map_err(|_| invalid("UI authoring no-op witness unavailable"))?;
        let Some(w) = witness.as_ref() else {
            return Ok(false);
        };
        Ok(asset == self.asset
            && revision == w.revision
            && w.request == request_bytes(request)?
            && same(&w.proof, &prepared.delta)?
            && prepared.diff.changes.is_empty()
            && prepared.reverse_diff.changes.is_empty())
    }
    pub(super) fn transition_authoring(
        &self,
        value: &Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let effect = decode(self.asset, value)?;
        let plan = &effect.plan;
        if plan.is_empty() {
            return Err(invalid("empty mutation cannot enter history"));
        }
        // Capture on the actual direction's input before applying the inverse.
        let window = plan.sequence_window(self, &effect.request, reverse)?;
        let cap = if let Some(delta) = value
            .field_path("/plan/edit/delta")
            .filter(|delta| delta.get("definition_sequence").is_some())
        {
            let a = self
                .attachment
                .as_ref()
                .ok_or_else(|| invalid("sequence requires an attachment"))?;
            let slot = value
                .field_path("/plan/edit/slot_effect")
                .filter(|s| !s.is_null());
            Some(sequence_final_transition(self, a, delta, slot, reverse)?)
        } else {
            None
        };
        let phase = ApplyPhase::Transition(cap);
        let next = if reverse {
            let restored = plan.apply(self, true, None, phase)?;
            let _ = plan.verify_cause(&restored, &effect.request, &effect.birth, window)?;
            restored
        } else {
            let candidate = plan.verify_cause(self, &effect.request, &effect.birth, window)?;
            plan.apply(self, false, candidate, phase)?
        };
        record_work(|stats| stats.authoring_transitions += 1);
        Ok(Arc::new(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectEditSessionId;
    fn action(
        _asset: AssetId,
        revision: u64,
        target: cell_semantics::SemanticRef,
        operation: &str,
        args: Vec<(&str, SemanticValue)>,
    ) -> cell_semantics::SemanticActionRequest {
        cell_semantics::SemanticActionRequest {
            request_id: SequenceIdGenerator::new(77_300 + u128::from(revision)).generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments: args
                .into_iter()
                .map(|(k, v)| (k.parse().unwrap(), v))
                .collect(),
            expected_revision: Some(revision),
            dry_run: false,
        }
    }
    fn context(asset: AssetId, seq: u64) -> ProjectDomainPrepareContext {
        ProjectDomainPrepareContext::new(
            SequenceIdGenerator::new(77_400).generate(),
            asset,
            SequenceIdGenerator::new(77_500 + u128::from(seq)).generate(),
            ProjectEditCursor {
                session: SequenceIdGenerator::new(77_900).generate::<ProjectEditSessionId>(),
                seq,
            },
        )
    }
    #[test]
    fn patch_presence_numeric_tokens_and_array_insert_roundtrip_without_document_images() {
        let a:Value=serde_json::from_str(r#"{"attachment":{"source":{"definition":{"variables":[{"id":"a","value":null},{"id":"b","value":-0.0}]}}}}"#).unwrap();
        let b:Value=serde_json::from_str(r#"{"attachment":{"source":{"definition":{"variables":[{"id":"a"},{"id":"b","value":0.0},{"id":"c","value":1}]}}}}"#).unwrap();
        let mut patches = Vec::new();
        diff_records(&a, &b, &mut Vec::new(), &mut patches).unwrap();
        assert!(patches.iter().any(|p| matches!(
            (&p.before, &p.after),
            (Record::Present { value: Value::Null }, Record::Missing)
        )));
        let mut next = a.clone();
        for p in &patches {
            validate_patch(p).unwrap();
            apply_patch(&mut next, p, false).unwrap();
        }
        assert!(same(&next, &b).unwrap());
        for p in patches.iter().rev() {
            apply_patch(&mut next, p, true).unwrap();
        }
        assert!(same(&next, &a).unwrap());
        assert!(!same(&serde_json::json!(-0.0), &serde_json::json!(0.0)).unwrap());
    }
    #[test]
    fn stable_ui_node_records_insert_remove_and_reject_identity_or_order_tampering() {
        let mut ids = SequenceIdGenerator::new(76_000);
        let asset = ids.generate();
        let mut nodes = (0..7)
            .map(|_| ids.generate::<UiNodeId>())
            .collect::<Vec<_>>();
        nodes.sort();
        let record = |id: UiNodeId| serde_json::json!({"id":id,"children":[],"content":{"kind":"builtin","tag":"Label","text":"unchanged"}});
        let before =
            serde_json::json!({"nodes":[record(nodes[1]),record(nodes[3]),record(nodes[5])]});
        for id in [nodes[0], nodes[2], nodes[4], nodes[6]] {
            let mut ordered = vec![nodes[1], nodes[3], nodes[5], id];
            ordered.sort();
            let after =
                serde_json::json!({"nodes":ordered.into_iter().map(record).collect::<Vec<_>>()});
            let mut patches = Vec::new();
            diff_records(&before, &after, &mut Vec::new(), &mut patches).unwrap();
            assert_eq!(
                patches.len(),
                1,
                "inserting a sorted NodeId never rewrites successors"
            );
            let p = &patches[0];
            assert!(
                matches!(p.path.as_slice(),[Segment::Key(key),Segment::Node(found)] if key=="nodes" && *found==id)
            );
            assert!(matches!(p.before, Record::Missing));
            validate_patch(p).unwrap();
            let mut actual = before.clone();
            apply_patch(&mut actual, p, false).unwrap();
            assert!(same(&actual, &after).unwrap());
            apply_patch(&mut actual, p, true).unwrap();
            assert!(same(&actual, &before).unwrap());
            let (forward, reverse) = record_diff(asset, &patches).unwrap();
            assert!(same(&mirror_record_diff(before.clone(), &forward), &after).unwrap());
            assert!(same(&mirror_record_diff(after.clone(), &reverse), &before).unwrap());
            let mut forged = p.clone();
            forged.path[1] = Segment::Node(nodes[3]);
            assert!(validate_patch(&forged).is_err());
            forged.path = vec![Segment::Key("attachment".into()), Segment::Node(id)];
            assert!(validate_patch(&forged).is_err());
            forged.path = vec![Segment::Key("nodes".into()), Segment::Index(0)];
            assert!(validate_patch(&forged).is_err());
        }
        let changed_id = Patch {
            path: vec![
                Segment::Key("nodes".into()),
                Segment::Node(nodes[1]),
                Segment::Key("id".into()),
            ],
            before: Record::Present {
                value: serde_json::to_value(nodes[1]).unwrap(),
            },
            after: Record::Present {
                value: serde_json::to_value(nodes[2]).unwrap(),
            },
        };
        assert!(validate_patch(&changed_id).is_err());
        let mut unsorted = before.clone();
        unsorted["nodes"].as_array_mut().unwrap().swap(0, 2);
        assert!(diff_records(&before, &unsorted, &mut Vec::new(), &mut Vec::new()).is_err());
        let mut duplicate = before.clone();
        duplicate["nodes"][1] = duplicate["nodes"][0].clone();
        assert!(diff_records(&before, &duplicate, &mut Vec::new(), &mut Vec::new()).is_err());
    }
    fn mirror_record_diff(body: Value, diff: &SemanticDiff) -> Value {
        record_test_mirror::replay(body, diff)
    }
    #[test]
    fn confirmed_ui_ensure_variable_and_exact_inverse_have_local_delta_and_source_birth() {
        let mut ids = SequenceIdGenerator::new(77_000);
        let asset = ids.generate();
        let adapter = crate::project_adapter::prepared_test_adapter();
        let bytes = adapter.create_document(asset).unwrap();
        let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let request = action(
            asset,
            0,
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            "behavior.ensure",
            vec![],
        );
        assert!(body.prepare_action(asset, 0, &request).is_err());
        assert!(body.supports_native_typed_cause_settlement_for(&request));
        let source = context(asset, 0);
        let state = body
            .as_any()
            .unwrap()
            .downcast_ref::<UiOwningWorking>()
            .unwrap();
        let input = request_bytes(&request).unwrap().len() as u64;
        println!(
            "UI_AUTHORING_COST phase=ensure body={} basis={:?} prepare={:?}",
            state.encoded_size_upper_bound(),
            state.full_metadata.authoring_diagnostic(),
            typed_upper(body.as_ref(), &request, input).unwrap()
        );
        let p = body
            .prepare_action_with_context(asset, 0, &request, Some(&source))
            .unwrap()
            .unwrap();
        validate_persisted(asset, &p.delta).unwrap();
        assert!(p.delta.get("before").is_none());
        assert!(p.delta.get("after").is_none());
        println!(
            "UI_AUTHORING_COST phase=ensure transition={:?}",
            body.transition_upper_bound(
                &p.delta,
                false,
                serde_json::to_vec(&p.delta).unwrap().len() as u64
            )
            .unwrap()
        );
        let next = body.transition(&p.delta, false).unwrap();
        assert_eq!(next.transition(&p.delta, true).unwrap().encode(), bytes);
        let again = body
            .prepare_action_with_context(asset, 0, &request, Some(&source))
            .unwrap()
            .unwrap();
        assert!(same(&p.delta, &again.delta).unwrap());
        let changed = body
            .prepare_action_with_context(asset, 0, &request, Some(&context(asset, 1)))
            .unwrap()
            .unwrap();
        assert!(!same(&p.delta, &changed.delta).unwrap());
        let mut forged = p.delta.clone();
        forged["birth"]["command_id"] = changed.delta["birth"]["command_id"].clone();
        assert!(body.transition(&forged, false).is_err());
        let doc = adapter.decode_layout(&next.encode()).unwrap();
        let def = doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        let request = action(
            asset,
            1,
            blueprint_editor::behavior::definition_ref(asset.into_raw(), def.id),
            "behavior.variable_create",
            vec![
                ("behavior.name", SemanticValue::Text("a".into())),
                (
                    "behavior.type",
                    blueprint_editor::public_interface::pin_type_semantic(
                        blueprint_definition::PinType::Number,
                    ),
                ),
                (
                    "behavior.value",
                    blueprint_editor::behavior::author_value_semantic(
                        &blueprint_definition::AuthorValue::Number(1.0),
                    ),
                ),
            ],
        );
        let prepared = next
            .prepare_action_with_context(asset, 1, &request, Some(&context(asset, 2)))
            .unwrap()
            .unwrap();
        let after = next.transition(&prepared.delta, false).unwrap();
        let current = adapter.decode_layout(&after.encode()).unwrap();
        assert_eq!(
            current
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .unwrap()
                .variables
                .len(),
            1
        );
        assert!(serde_json::to_vec(&prepared.delta).unwrap().len() < 16_384);
        assert_eq!(
            after.transition(&prepared.delta, true).unwrap().encode(),
            next.encode()
        );
        let mirror = mirror_record_diff(
            serde_json::from_slice(&next.encode()).unwrap(),
            &prepared.diff,
        );
        assert!(same(&mirror, &serde_json::from_slice(&after.encode()).unwrap()).unwrap());
        let back = mirror_record_diff(mirror, &prepared.reverse_diff);
        assert!(same(&back, &serde_json::from_slice(&next.encode()).unwrap()).unwrap());
        let mut bad = prepared.delta.clone();
        bad.as_object_mut().unwrap().remove("plan");
        assert!(validate_persisted(asset, &bad).is_err());
    }
    #[test]
    fn stylesheet_preflight_accounts_new_rule_expansion_and_rejection_is_atomic() {
        let mut ids = SequenceIdGenerator::new(79_000);
        let asset = ids.generate();
        let adapter = crate::project_adapter::prepared_test_adapter();
        let bytes = adapter.create_document(asset).unwrap();
        let doc = adapter.decode_layout(&bytes).unwrap();
        let snapshot = crate::UiProjectAdapter::owning_snapshot(asset, &doc).unwrap();
        let root_row = snapshot
            .nodes
            .iter()
            .find(|row| row.reference == crate::widget_ref(asset, doc.root))
            .unwrap();
        assert!(
            root_row
                .affordances
                .iter()
                .any(|action| action.operation.as_str() == "ui.stylesheet_set")
        );
        assert!(
            !root_row
                .affordances
                .iter()
                .any(|action| action.operation.as_str() == "ui.plot_curve_create")
        );
        assert!(!root_row.properties["ui.stylesheet"].mutable);
        let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let simple = action(
            asset,
            0,
            crate::widget_ref(asset, doc.root),
            "ui.stylesheet_set",
            vec![(
                "ui.stylesheet",
                SemanticValue::Text("Label { font-size: 16; }".into()),
            )],
        );
        let css = (0..128)
            .map(|i| format!(".card{i}, Label.group{i} {{ font-size: 16; color: #123456; }}\n"))
            .collect::<String>();
        let complex = action(
            asset,
            0,
            crate::widget_ref(asset, doc.root),
            "ui.stylesheet_set",
            vec![("ui.stylesheet", SemanticValue::Text(css))],
        );
        let a = typed_upper(
            body.as_ref(),
            &simple,
            request_bytes(&simple).unwrap().len() as u64,
        )
        .unwrap();
        let b = typed_upper(
            body.as_ref(),
            &complex,
            request_bytes(&complex).unwrap().len() as u64,
        )
        .unwrap();
        assert!(b.work_units > a.work_units);
        assert!(b.staged_bytes > a.staged_bytes);
        let invalid = action(
            asset,
            0,
            crate::widget_ref(asset, doc.root),
            "ui.stylesheet_set",
            vec![(
                "ui.stylesheet",
                SemanticValue::Text(
                    "Label { background: url(https://invalid.local/a.png); }".into(),
                ),
            )],
        );
        assert!(validate_local_stylesheet("Image { src: secret; }").is_err());
        assert!(validate_local_stylesheet("Label { background: u/*x*/rl(secret); }").is_err());
        assert!(validate_local_stylesheet("Label { bind/*x*/-property: value; }").is_err());
        assert!(
            body.prepare_action_with_context(asset, 0, &invalid, Some(&context(asset, 0)))
                .is_err()
        );
        assert_eq!(body.encode(), bytes);
        let mut wide = complex.clone();
        wide.arguments.insert(
            "ui.stylesheet".parse().unwrap(),
            SemanticValue::Text("Label { font-size:16; }\n".repeat(12_000)),
        );
        assert!(
            body.prepare_action_with_context(asset, 0, &wide, Some(&context(asset, 1)))
                .is_err()
        );
        assert_eq!(body.encode(), bytes);
    }
    #[test]
    fn widget_birth_uses_original_project_command_and_noop_proofs_cannot_persist() {
        let mut ids = SequenceIdGenerator::new(78_000);
        let asset = ids.generate();
        let adapter = crate::project_adapter::prepared_test_adapter();
        let bytes = adapter.create_document(asset).unwrap();
        let root = adapter.decode_layout(&bytes).unwrap().root;
        let body = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        let r = action(
            asset,
            0,
            crate::widget_ref(asset, root),
            "ui.widget_create",
            vec![
                ("ui.widget_kind", SemanticValue::Text("VBox".into())),
                ("ui.name", SemanticValue::Text("Lesson".into())),
            ],
        );
        let a = body
            .prepare_action_with_context(asset, 0, &r, Some(&context(asset, 0)))
            .unwrap()
            .unwrap();
        let b = body
            .prepare_action_with_context(asset, 0, &r, Some(&context(asset, 1)))
            .unwrap()
            .unwrap();
        assert!(!same(&a.delta, &b.delta).unwrap());
        let next = body.transition(&a.delta, false).unwrap();
        assert_eq!(next.transition(&a.delta, true).unwrap().encode(), bytes);
        assert!(!body.requires_transition_budget());
        assert!(body.requires_transition_budget_for(&a.delta));
        let property = action(
            asset,
            0,
            crate::widget_ref(asset, root),
            "ui.property_set",
            vec![
                ("ui.property_name", SemanticValue::Text("text".into())),
                ("ui.property_value", SemanticValue::Text("note".into())),
            ],
        );
        let old_property = body.prepare_action(asset, 0, &property).unwrap().unwrap();
        assert_eq!(
            old_property.delta["schema_id"],
            effect::UI_PROPERTY_RECORDS_SCHEMA
        );
        assert!(body.requires_transition_budget_for(&old_property.delta));
        assert!(body.supports_native_typed_cause_settlement_for(&property));
        let doc = adapter.decode_layout(&next.encode()).unwrap();
        let child = doc.nodes.values().find(|n| n.name == "Lesson").unwrap().id;
        let deleting = action(
            asset,
            1,
            crate::widget_ref(asset, child),
            "ui.widget_delete",
            vec![],
        );
        assert!(next.prepare_action(asset, 1, &deleting).is_err());
        let removal = next
            .prepare_action_with_context(asset, 1, &deleting, Some(&context(asset, 1)))
            .unwrap()
            .unwrap();
        assert_eq!(removal.delta["schema_id"], UI_AUTHORING_EFFECT_SCHEMA);
        assert!(next.requires_transition_budget_for(&removal.delta));
        let r = action(
            asset,
            0,
            crate::widget_ref(asset, root),
            "ui.stylesheet_set",
            vec![("ui.stylesheet", SemanticValue::Text(String::new()))],
        );
        let p = body
            .prepare_action_with_context(asset, 0, &r, Some(&context(asset, 2)))
            .unwrap()
            .unwrap();
        assert!(body.is_noop_action(asset, 0, &r, &p).unwrap());
        assert!(validate_persisted(asset, &p.delta).is_err());
    }
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
mod formal_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::*;
    use cell_storage::OperationContext;
    fn provider(root: &std::path::Path) -> ProjectStoreProviderHandle {
        let p: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(root.join("user-state")),
        );
        p.register_domain_adapters(vec![Arc::new(crate::UiProjectAdapter::new())])
            .unwrap();
        p
    }
    async fn command(
        session: &ProjectSessionHandle,
        c: ProjectCommand,
    ) -> ProjectSessionEditResult {
        let r = session
            .accept_session_edit(
                SystemIdGenerator.generate(),
                c,
                "UI authoring formal regression".into(),
                session.current_project_revision().unwrap(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            r.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            r.diagnostics
        );
        r
    }
    async fn read(
        session: &ProjectSessionHandle,
        asset: AssetId,
    ) -> (ProjectAuthorDocument, LayoutDocument) {
        let a = session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset,
                    expected_project_revision: session.current_project_revision().unwrap(),
                    max_bytes: 8 << 20,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let d = crate::UiProjectAdapter::new()
            .decode_layout(a.document.bytes.materialize(8 << 20).unwrap())
            .unwrap();
        (a, d)
    }
    #[test]
    fn formal_ui_command_prepare_cancel_confirm_once_save_and_new_process_cold_open() {
        let base = std::env::var_os("CELL_UI_COMMAND_QA_ROOT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(
                    "/Volumes/App/codex/cell-parabola-initial-20261106/ui-formal-tests",
                )
            });
        std::fs::create_dir_all(&base).unwrap();
        let run = base.join(SystemIdGenerator.generate::<ProjectCommandId>().to_string());
        std::fs::create_dir(&run).unwrap();
        let root = run.join("Authoring.cell");
        pollster::block_on(async {
            let p = provider(&run);
            let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
                .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
                    name: "UI command authoring".into(),
                    locator: Some(ProjectLocator::DesktopPath(root.clone())),
                }))
                .await
                .into_session()
                .unwrap();
            command(
                &s,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project {
                        id: s.manifest().project_id,
                    },
                    name: "Main.ui".into(),
                    kind: db::AssetKind::Custom("ui".into()),
                },
            )
            .await;
            let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
            let (a, _) = read(&s, asset).await;
            let request = cell_semantics::SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
                operation: "behavior.ensure".parse().unwrap(),
                arguments: Default::default(),
                expected_revision: Some(a.document.revision),
                dry_run: false,
            };
            let c = ProjectCommand::ApplySemanticAction { asset, request };
            let cursor = s.edit_cursor().unwrap();
            let history = s.history_state().unwrap();
            let plan = s
                .prepare_session_edit(
                    SystemIdGenerator.generate(),
                    c.clone(),
                    "Preview only".into(),
                    s.current_project_revision().unwrap(),
                    cursor,
                )
                .await
                .unwrap();
            assert_eq!(s.edit_cursor().unwrap(), cursor);
            assert_eq!(s.history_state().unwrap(), history);
            assert!(read(&s, asset).await.1.attachment.is_none());
            drop(plan);
            assert_eq!(s.edit_cursor().unwrap(), cursor);
            assert_eq!(s.history_state().unwrap(), history);
            let accepted = command(&s, c).await;
            assert_eq!(accepted.to.seq, cursor.seq + 1);
            assert_eq!(accepted.history.undo_len, history.undo_len + 1);
            let present = read(&s, asset).await.1;
            assert!(present.attachment.is_some());
            command(&s, ProjectCommand::Undo).await;
            assert!(read(&s, asset).await.1.attachment.is_none());
            command(&s, ProjectCommand::Redo).await;
            assert_eq!(read(&s, asset).await.1, present);
            let plan = s
                .prepare_session_save_scoped_with_history(
                    SystemIdGenerator.generate(),
                    ProjectSessionSaveScope::Project,
                    ProjectSessionSaveHistory::Preserve,
                    "Save exact author".into(),
                    s.current_project_revision().unwrap(),
                    s.edit_cursor().unwrap(),
                )
                .await
                .unwrap();
            let saved = s.apply_prepared_session_save(plan).await.unwrap();
            assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
            let (a, _) = read(&s, asset).await;
            assert!(!a.document.dirty);
            std::fs::write(
                run.join("expected-ui.json"),
                a.document.bytes.materialize(8 << 20).unwrap(),
            )
            .unwrap();
        });
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "owning_working::authoring_effect::formal_tests::formal_ui_command_cold_child",
                "--nocapture",
            ])
            .env("CELL_UI_COMMAND_CHILD_ROOT", &run)
            .output()
            .unwrap();
        std::fs::write(run.join("child.stdout.log"), &result.stdout).unwrap();
        std::fs::write(run.join("child.stderr.log"), &result.stderr).unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    #[test]
    #[ignore = "parent supplies the exact formal project and expected author bytes"]
    fn formal_ui_command_cold_child() {
        let run = std::path::PathBuf::from(
            std::env::var_os("CELL_UI_COMMAND_CHILD_ROOT").expect("parent context required"),
        );
        pollster::block_on(async {
            let p = provider(&run);
            let s = p
                .open_project(
                    ProjectLocator::DesktopPath(run.join("Authoring.cell")),
                    ProjectAccessMode::ReadOnly,
                )
                .await
                .unwrap();
            let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
            let (a, doc) = read(&s, asset).await;
            assert!(!a.document.dirty);
            assert!(doc.attachment.is_some());
            assert_eq!(
                a.document.bytes.materialize(8 << 20).unwrap(),
                std::fs::read(run.join("expected-ui.json")).unwrap()
            );
            println!("FORMAL_UI_NEW_PID {}", std::process::id());
        });
    }
}

#[cfg(test)]
mod plot_tests {
    use super::*;
    use blueprint_definition::{NodeTemplate, PinDirection, PinType};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn command(
        body: &Arc<dyn ProjectDomainWorkingState>,
        asset: AssetId,
        revision: u64,
        target: cell_semantics::SemanticRef,
        op: &str,
        args: Vec<(&str, SemanticValue)>,
    ) -> (Arc<dyn ProjectDomainWorkingState>, ProjectDomainDeltaResult) {
        let request = cell_semantics::SemanticActionRequest {
            request_id: SequenceIdGenerator::new(81_000 + u128::from(revision)).generate(),
            target,
            operation: op.parse().unwrap(),
            arguments: args
                .into_iter()
                .map(|(k, v)| (k.parse().unwrap(), v))
                .collect(),
            expected_revision: Some(revision),
            dry_run: false,
        };
        let context = ProjectDomainPrepareContext::new(
            SequenceIdGenerator::new(81_500).generate(),
            asset,
            SequenceIdGenerator::new(82_000 + u128::from(revision)).generate(),
            ProjectEditCursor {
                session: SequenceIdGenerator::new(83_000).generate(),
                seq: revision,
            },
        );
        let prepared = body
            .prepare_action_with_context(asset, revision, &request, Some(&context))
            .unwrap()
            .unwrap();
        validate_persisted(asset, &prepared.delta).unwrap();
        let after = body.transition(&prepared.delta, false).unwrap();
        assert_eq!(
            after.transition(&prepared.delta, true).unwrap().encode(),
            body.encode()
        );
        (after, prepared)
    }
    #[test]
    fn ordinary_numeric_function_connection_and_command_allocated_plot_series_roundtrip() {
        let asset = SequenceIdGenerator::new(80_000).generate();
        let adapter = crate::project_adapter::prepared_test_adapter();
        let raw = adapter.create_document(asset).unwrap();
        let root = adapter.decode_layout(&raw).unwrap().root;
        let body = adapter.open_working_state(asset, &raw).unwrap().unwrap();
        let (body, _) = command(
            &body,
            asset,
            0,
            crate::widget_ref(asset, root),
            "ui.widget_create",
            vec![
                ("ui.widget_kind", SemanticValue::Text("Plot".into())),
                ("ui.name", SemanticValue::Text("Plot".into())),
            ],
        );
        let doc = adapter.decode_layout(&body.encode()).unwrap();
        let plot = doc.nodes.values().find(|n| n.tag == "Plot").unwrap().id;
        let (body, _) = command(
            &body,
            asset,
            1,
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            "behavior.ensure",
            vec![],
        );
        let doc = adapter.decode_layout(&body.encode()).unwrap();
        let definition = doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .id;
        let port = |name: &str| {
            SemanticValue::Object(BTreeMap::from([
                (
                    "behavior.name".parse().unwrap(),
                    SemanticValue::Text(name.into()),
                ),
                (
                    "behavior.type".parse().unwrap(),
                    blueprint_editor::public_interface::pin_type_semantic(PinType::Number),
                ),
            ]))
        };
        let (body, _) = command(
            &body,
            asset,
            2,
            blueprint_editor::behavior::definition_ref(asset.into_raw(), definition),
            "behavior.function_create",
            vec![
                ("behavior.name", SemanticValue::Text("Identity".into())),
                ("behavior.inputs", SemanticValue::List(vec![port("x")])),
                ("behavior.outputs", SemanticValue::List(vec![port("y")])),
                ("behavior.pure", SemanticValue::Bool(true)),
            ],
        );
        let doc = adapter.decode_layout(&body.encode()).unwrap();
        let attachment = doc.attachment.as_ref().unwrap();
        let def = attachment.inline_definition().unwrap();
        let function = def
            .interfaces
            .iter()
            .find(|f| f.name == "Identity")
            .unwrap();
        let graph = function.graph.unwrap();
        let data = def.graph(graph).unwrap();
        let entry = data
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::FunctionEntry)
            .unwrap();
        let ret = data
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::Return)
            .unwrap();
        let a = entry
            .dynamic_pins
            .iter()
            .position(|p| p.direction == PinDirection::Output && p.data_type == PinType::Number)
            .unwrap();
        let b = ret
            .dynamic_pins
            .iter()
            .position(|p| p.direction == PinDirection::Input && p.data_type == PinType::Number)
            .unwrap();
        let target = blueprint_editor::GraphTarget::Definition { definition, graph };
        let curve = cell_ui::plot::PlotCurveBinding {
            version: 1,
            id: SequenceIdGenerator::new(84_000).generate(),
            target: plot,
            behavior_slot: attachment.slot_id,
            definition,
            function: function.id,
            x: function.inputs[0].id,
            y: function.outputs[0].id,
            valid: None,
            parameters: BTreeMap::new(),
            label: "Identity".into(),
            color: [0.2, 0.6, 0.9, 1.0],
            domain: None,
        };
        let (body, _) = command(
            &body,
            asset,
            3,
            blueprint_editor::pin_semantic_ref(asset.into_raw(), target, entry.id, entry.pins[a]),
            "blueprint.pin_connect",
            vec![(
                "blueprint.target_pin",
                SemanticValue::Reference(Box::new(blueprint_editor::pin_semantic_ref(
                    asset.into_raw(),
                    target,
                    ret.id,
                    ret.pins[b],
                ))),
            )],
        );
        let SemanticValue::Object(mut value) =
            crate::UiProjectAdapter::plot_curve_value(&curve).unwrap()
        else {
            panic!("curve object")
        };
        value.remove("ui.id");
        let current = adapter.decode_layout(&body.encode()).unwrap();
        let snapshot = crate::UiProjectAdapter::owning_snapshot(asset, &current).unwrap();
        let plot_row = snapshot
            .nodes
            .iter()
            .find(|row| row.reference == crate::widget_ref(asset, plot))
            .unwrap();
        assert!(
            plot_row
                .affordances
                .iter()
                .any(|action| action.operation.as_str() == "ui.plot_curve_create")
        );
        assert!(
            !plot_row
                .affordances
                .iter()
                .any(|action| action.operation.as_str() == "ui.stylesheet_set")
        );
        let (body, prepared) = command(
            &body,
            asset,
            4,
            crate::widget_ref(asset, plot),
            "ui.plot_curve_create",
            vec![("ui.curve", SemanticValue::Object(value.clone()))],
        );
        let doc = adapter.decode_layout(&body.encode()).unwrap();
        assert_eq!(doc.plot_curves.len(), 1);
        assert_ne!(doc.plot_curves[0].id, curve.id);
        assert_eq!(doc.plot_curves[0].function, curve.function);
        assert!(serde_json::to_vec(&prepared.delta).unwrap().len() < 16_384);
        // No opaque runtime object or caller UUID has been stored as the new series identity.
        let id = doc.plot_curves[0].id;
        let (empty, _) = command(
            &body,
            asset,
            5,
            crate::widget_ref(asset, plot),
            "ui.plot_curve_remove",
            vec![("ui.series", SemanticValue::Text(id.to_string()))],
        );
        assert!(
            adapter
                .decode_layout(&empty.encode())
                .unwrap()
                .plot_curves
                .is_empty()
        );
        let (recreated, _) = command(
            &empty,
            asset,
            6,
            crate::widget_ref(asset, plot),
            "ui.plot_curve_create",
            vec![("ui.curve", SemanticValue::Object(value))],
        );
        assert_ne!(
            adapter
                .decode_layout(&recreated.encode())
                .unwrap()
                .plot_curves[0]
                .id,
            id
        );
    }
}

#[cfg(all(test, feature = "memory-first-authoring", not(target_arch = "wasm32")))]
#[path = "authoring_reuse_tests.rs"]
mod reuse_tests;
