//! UI 编排命令的序列预算估算、宿主定价与状态迁移逻辑。

use super::*;

pub(super) fn request_bytes(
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
pub(super) fn add_upper(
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
pub(in super::super) fn sequence_prepare(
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
pub(super) type PhaseCap = cell_project::ProjectDomainTypedActionUpperBound;
#[derive(Clone, Copy)]
pub(super) enum ApplyPhase {
    Prepare(Option<PhaseCap>),
    Transition(Option<PhaseCap>),
}
impl ApplyPhase {
    pub(super) fn sequence_final_cap(self) -> Result<PhaseCap, ProjectCommandError> {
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
pub(super) fn sequence_final_prepare(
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
pub(super) fn sequence_final_transition(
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
pub(super) fn stored_local_key(value: &Value) -> Option<cell_id::CellId> {
    effect::canonical_id::<UiNodeId>(value.get("node")?.as_str()?).map(UiNodeId::into_raw)
}
/// Read before quote admission. Caller can only shrink its own allowance with
/// a false hint: every path checks the borrowed original before owning work.
pub(in super::super) fn request_extent_hint(value: &Value) -> Result<u64, ProjectCommandError> {
    value
        .get("request_bytes")
        .and_then(Value::as_u64)
        .filter(|n| (1..=MAX_REQUEST_BYTES as u64).contains(n))
        .ok_or_else(|| invalid("invalid UI authoring request_bytes"))
}
pub(super) fn checked_raw_request(value: &Value) -> Result<(&Value, u64), ProjectCommandError> {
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
    if request.operation.as_str().starts_with("ui.property_binding_") {
        return current_budget::binding_prepare(state, request, input);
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
            let curve_work = state.curve_request_work(request)?;
            let binding_work = state.binding_request_work(request)?;
            combined.work_units = combined
                .work_units
                .checked_add(curve_work)
                .and_then(|w| w.checked_add(binding_work))
                .ok_or_else(|| budget("UI Plot/binding request Work overflow"))?;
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

pub(in super::super) fn current_transition(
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
                (raw_request, request_extent),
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
                let curve_work = root.curve_transition_work(delta, input)?;
                let binding_work = root.binding_transition_work(delta, input)?;
                w.peak.work_units = w
                    .peak
                    .work_units
                    .checked_add(curve_work)
                    .and_then(|u| u.checked_add(binding_work))
                    .ok_or_else(|| budget("UI Plot/binding transition Work overflow"))?;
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
        Some("property_binding") => {
            let mut q = current_budget::binding_transition(
                root,
                value
                    .get("plan")
                    .ok_or_else(|| invalid("missing property_binding plan"))?,
                reverse,
                input,
            )?;
            q.peak = add_upper(q.peak, current_budget::wrapper_input(value, input)?)?;
            Ok(Some(q))
        }
        _ => Ok(None),
    }
}
