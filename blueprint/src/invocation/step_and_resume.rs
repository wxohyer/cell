//! `ProgramInvocation` 的挂起恢复（`resume`）、单步推进（`step`）与主调度（`tick`）。

use super::*;

impl ProgramInvocation {
    pub fn resume(&mut self, payload: ResumePayload) -> Result<(), String> {
        if let Some(fast) = &mut self.fast_vm {
            let res = fast.resume(payload);
            self.state = fast.state().clone();
            self.library_error = fast.library_error().cloned();
            self.suspended_library = fast.suspended_library_call().cloned();
            if let Some(loc) = fast.source_location() {
                self.last_source = Some(loc.clone());
            }
            return res;
        }
        let event_payload = matches!(&payload, ResumePayload::Event { .. });
        let mut captured_business = false;
        let mut failure_outputs = None;
        let payload = if let ResumePayload::LibraryTask { ticket, result } = payload {
            if !matches!(self.state, InvocationState::Suspended(Suspension::HostTask { ticket: expected }) if expected == ticket)
            {
                return Err("library resume ticket does not match suspended invocation".into());
            }
            let call = self
                .suspended_library
                .clone()
                .ok_or("library result targets a non-library task")?;
            match result {
                Ok(values) => ResumePayload::HostTask {
                    ticket,
                    result: Ok(values),
                },
                Err(error) => {
                    // Attribution validates the exact declared code and field before
                    // capture. Reserve its diagnostic/identity copies first.
                    self.capture_budget_result(
                        &call,
                        self.budget.retain(call.error_attribution_bytes()),
                    )?;
                    let error = error.attributed(&call, self.last_source.clone());
                    if call.error_mode() != blueprint_definition::LibraryErrorMode::CaptureBusiness
                        || error.kind != crate::LibraryCallErrorKind::Business
                    {
                        return Err(self.record_library_error(&call, error));
                    }
                    let text = error.code.len()
                        + error.message.len()
                        + error.field.as_ref().map_or(0, String::len);
                    if [&error.code, &error.message]
                        .into_iter()
                        .any(|s| s.len() > self.limits.value_bytes)
                        || error
                            .field
                            .as_ref()
                            .is_some_and(|s| s.len() > self.limits.value_bytes)
                    {
                        return self.capture_budget_result(
                            &call,
                            Err("captured business error exceeds single-value budget".into()),
                        );
                    }
                    let reservation = (|| {
                        let bytes =
                            crate::run_support::private_rows_bytes::<(String, Value)>(
                                3,
                                3 * 64 + text,
                            )?
                            .checked_add(crate::run_support::private_rows_bytes::<(
                                String,
                                ValueType,
                            )>(3, 3 * 64)?)
                            .ok_or("captured business error budget reservation overflow")?;
                        self.budget.retain(bytes)
                    })();
                    self.capture_budget_result(&call, reservation)?;
                    // Copy only bounded logical text after preflight; transport
                    // String capacity is never retained as an uncharged value.
                    let values = [
                        ("code", error.code.clone()),
                        ("message", error.message.clone()),
                        ("field", error.field.as_ref().cloned().unwrap_or_default()),
                    ]
                    .into_iter()
                    .map(|(key, text)| {
                        (
                            blueprint_definition::library_error_port_id(key)
                                .expect("reserved error key")
                                .to_string(),
                            Value::Str(text),
                        )
                    })
                    .collect();
                    failure_outputs = Some(call.error_output_types());
                    captured_business = true;
                    ResumePayload::HostTask {
                        ticket,
                        result: Ok(values),
                    }
                }
            }
        } else {
            payload
        };
        let values = match (&self.state, payload) {
            (InvocationState::Suspended(Suspension::Delay(_)), ResumePayload::DelayElapsed) => {
                HostValues::new()
            }
            (
                InvocationState::Suspended(Suspension::WaitEvent { event, target }),
                ResumePayload::Event {
                    event: actual,
                    target: scope,
                    values,
                },
            ) if *event == actual && *target == scope => {
                let schema = self
                    .program
                    .event_schemas
                    .get(event)
                    .ok_or("wait event signature is missing")?;
                if values
                    .keys()
                    .any(|id| !schema.iter().any(|port| port.id == *id))
                {
                    return Err("event resume contains an undeclared port".into());
                }
                let values = canonical_owned_arguments(
                    &self.program.types,
                    schema,
                    values,
                    &self.budget,
                    self.limits.value_bytes,
                )?;
                let alias_copy = values.values().try_fold(0usize, |sum, value| {
                    sum.checked_add(
                        clone_payload_bytes(value)
                            .checked_mul(2)
                            .ok_or("event alias copy overflow")?,
                    )
                    .ok_or("event alias copy overflow")
                })?;
                self.budget.retain(
                    alias_copy
                        .checked_add(crate::run_support::private_rows_bytes::<(String, Value)>(
                            schema.len() * 2,
                            schema.iter().map(|p| p.name.len() + 64).sum(),
                        )?)
                        .ok_or("event alias reservation overflow")?,
                )?;
                let mut output = HostValues::new();
                for port in schema {
                    let value = values
                        .get(&port.id)
                        .ok_or("event resume is missing a declared port")?;
                    output.insert(port.id.to_string(), cast(value.clone(), port.ty.clone())?);
                    output.insert(port.name.clone(), cast(value.clone(), port.ty.clone())?);
                }
                output
            }
            (
                InvocationState::Suspended(Suspension::HostTask { ticket }),
                ResumePayload::HostTask {
                    ticket: actual,
                    result,
                },
            ) if *ticket == actual => {
                let values = result?;
                let values = if captured_business {
                    values
                } else if let Some(call) = self.suspended_library.clone() {
                    self.budget.retain(
                        crate::run_support::private_rows_bytes::<(PortId, Value)>(values.len(), 0)?,
                    )?;
                    let named = library_named_values(values)
                        .map_err(|error| self.record_library_error(&call, error))?;
                    let checked = call
                        .validate_outputs_in(&self.program.types, named, self.limits.value_bytes)
                        .map_err(|error| self.record_library_error(&call, error))?;
                    self.budget.retain(
                        crate::run_support::private_rows_bytes::<(String, Value)>(
                            checked.len(),
                            checked.len() * 64,
                        )?,
                    )?;
                    checked
                        .into_iter()
                        .map(|(id, value)| (id.to_string(), value))
                        .collect()
                } else {
                    values
                };
                if self
                    .suspended_node
                    .as_ref()
                    .and_then(|id| self.frames.last().and_then(|f| f.graph.nodes.get(id)))
                    .is_some_and(|n| matches!(n.kind, NodeKind::PublicCall { .. }))
                {
                    for value in values.values() {
                        validate_public_value(value)?;
                    }
                }
                if !captured_business {
                    validate_parameters(
                        &values,
                        self.suspended_host_outputs
                            .as_deref()
                            .ok_or("frozen host result schema is missing")?,
                        self.limits.value_bytes,
                    )
                    .map_err(|error| {
                        self.host_parameter_error(
                            error,
                            self.suspended_node.as_ref().and_then(|id| {
                                self.frames
                                    .last()
                                    .and_then(|frame| frame.graph.nodes.get(id))
                            }),
                            "result",
                        )
                    })?;
                }
                values
            }
            _ => {
                return Err("resume does not match the suspended invocation and generation".into());
            }
        };
        let values = if !event_payload
            && values
                .values()
                .any(|value| matches!(value, Value::Array(_) | Value::Struct(_) | Value::Enum(_)))
        {
            self.budget
                .retain(crate::run_support::private_rows_bytes::<(
                    String,
                    ValueType,
                    Value,
                )>(
                    values.len(), values.keys().map(String::len).sum()
                )?)?;
            let keys = values.keys().cloned().collect::<Vec<_>>();
            let expected = keys
                .iter()
                .map(|k| {
                    self.suspended_outputs
                        .get(k)
                        .cloned()
                        .unwrap_or_else(|| values[k].value_type())
                })
                .collect::<Vec<_>>();
            keys.into_iter()
                .zip(self.canonical_owned_values(&expected, values.into_values().collect())?)
                .collect()
        } else {
            values
        };
        for value in values.values() {
            self.resume_budget_result(
                validate_value(value, self.limits.value_bytes),
                captured_business,
            )?;
            // A completed host task delivers outputs once; cached aliases do not charge again.
            self.resume_budget_result(self.budget.process_value(value), captured_business)?;
            self.resume_budget_result(self.budget.retain(value_bytes(value)), captured_business)?;
        }
        // Timeline has already published its current sample. Its timer resumes
        // playback without replacing those outputs with an empty Delay receipt.
        let publishes_effect_outputs = self.suspended_node.as_ref().is_some_and(|node| {
            !matches!(self.state, InvocationState::Suspended(Suspension::Delay(_)))
                || self
                    .frames
                    .last()
                    .and_then(|frame| frame.graph.nodes.get(node))
                    .is_none_or(|node| !matches!(node.kind, NodeKind::Timeline(_)))
        });
        if publishes_effect_outputs {
            let reservation = (|| {
                let resume_outputs = failure_outputs.as_ref().unwrap_or(&self.suspended_outputs);
                let payload_copy = resume_outputs.keys().try_fold(0usize, |sum, pin| {
                    sum.checked_add(
                        clone_payload_bytes(
                            values
                                .get(pin)
                                .ok_or("resume result is missing a declared output")?,
                        )
                        .checked_mul(3)
                        .ok_or("resume output copy overflow")?,
                    )
                    .ok_or("resume output copy overflow")
                })?;
                let rows = crate::run_support::private_rows_bytes::<(String, Value)>(
                    resume_outputs.len() * 2,
                    resume_outputs.keys().map(|s| s.len() * 2).sum(),
                )?;
                let bytes = payload_copy
                    .checked_add(rows)
                    .and_then(|n| n.checked_add(std::mem::size_of::<EffectResult>() + 256))
                    .ok_or("resume output reservation overflow")?;
                self.budget.retain(bytes)
            })();
            self.resume_budget_result(reservation, captured_business)?;
        }
        let resume_outputs = failure_outputs.as_ref().unwrap_or(&self.suspended_outputs);
        if let Some(node) = self
            .suspended_node
            .take()
            .filter(|_| publishes_effect_outputs)
        {
            let frame = self.frames.last_mut().ok_or("suspended frame is missing")?;
            let mut checked = HostValues::new();
            for (pin, ty) in resume_outputs {
                checked.insert(
                    pin.clone(),
                    cast(
                        values
                            .get(pin)
                            .ok_or("resume result is missing a declared output")?
                            .clone(),
                        ty.clone(),
                    )?,
                );
            }
            frame.last_value = checked.values().next().cloned().unwrap_or(Value::None);
            frame.latest_outputs = checked.clone();
            if captured_business {
                let source = frame.graph.clone();
                frame.route(&source.nodes[&node], "failed");
            }
            frame.effects.insert(
                node,
                EffectResult {
                    ordinal: self.deferred_wait_ordinal.unwrap_or(frame.ordinal),
                    values: checked,
                },
            );
        }
        self.deferred_wait_ordinal = None;
        self.suspended_outputs.clear();
        self.suspended_host_outputs = None;
        self.suspended_library = None;
        self.invalidate();
        self.host_epoch = None;
        self.state = InvocationState::Ready;
        Ok(())
    }
    pub fn step(&mut self, host: &mut dyn Host, slice_steps: u32) -> StepResult {
        if self.fast_vm.is_some() {
            if self.debug.is_some() || self.trace_enabled() {
                return self.step_fast_debug(host, slice_steps);
            }
            let fast = self.fast_vm.as_mut().unwrap();
            let res = fast.step(host, slice_steps);
            self.state = res.state.clone();
            self.library_error = fast.library_error().cloned();
            self.suspended_library = fast.suspended_library_call().cloned();
            if let Some(loc) = fast.source_location() {
                self.last_source = Some(loc.clone());
            }
            return res;
        }
        if self.is_terminal()
            || matches!(
                self.state,
                InvocationState::Suspended(_) | InvocationState::DebugPaused(_)
            )
        {
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        if host.safe_point_required() && self.debug.is_none() {
            self.state = InvocationState::Yielded;
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        if slice_steps == 0 {
            self.state = InvocationState::Yielded;
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        let epoch = host.state_epoch(&self.scope);
        if self.host_epoch != Some(epoch) {
            self.invalidate();
            // A data-demand call is provisional. Restart its caller's demand, including
            // already-read arguments, rather than returning a mixture of state epochs.
            let pending_pure = self.frames.iter().position(|frame| {
                frame.return_evaluation.as_ref().is_some_and(|evaluation| {
                    matches!(
                        evaluation.node.kind,
                        NodeKind::CallFunction {
                            purity: FunctionPurity::Pure,
                            ..
                        }
                    )
                })
            });
            let restart = pending_pure.and_then(|index| {
                let evaluation = self.frames[index].return_evaluation.clone();
                self.frames.truncate(index);
                evaluation
            });
            // A yielded pure/input evaluation is not a committed effect. Its already-read
            // stateful dependencies must be refreshed when the model epoch changed.
            if let Some(frame) = self.frames.last_mut()
                && let Some(root) = frame.eval.first().cloned().or(restart)
            {
                frame.clear_eval();
                frame.result = None;
                let trace_phases = root.trace_phases;
                let keys = frame.layout.indexed[root.node_idx].layout.keys.clone();
                let mut evaluation = Evaluation::new(
                    root.node_idx,
                    root.node,
                    root.pin,
                    root.flow,
                    root.ordinal,
                    keys,
                );
                evaluation.trace_phases = trace_phases;
                frame.push_eval(evaluation);
            }
            self.host_epoch = Some(epoch);
        }
        self.state = InvocationState::Ready;
        let mut consumed = 0;
        while consumed < slice_steps
            && !self.is_terminal()
            && !matches!(
                self.state,
                InvocationState::Suspended(_)
                    | InvocationState::Yielded
                    | InvocationState::DebugPaused(_)
            )
        {
            consumed += 1;
            if let Err(error) = self.budget.step() {
                self.state = if error.contains("cancelled") {
                    InvocationState::Cancelled
                } else {
                    InvocationState::Faulted(error)
                };
                break;
            }
            self.sync_tick_remaining = slice_steps - consumed;
            self.sync_tick_used = 0;
            let result = self.tick(host);
            consumed = consumed.saturating_add(self.sync_tick_used);
            if let Err(error) = result {
                self.state = InvocationState::Faulted(error);
                break;
            }
        }
        if matches!(self.state, InvocationState::Ready) {
            self.state = InvocationState::Yielded;
        }
        StepResult {
            state: self.state.clone(),
            steps_consumed: consumed,
        }
    }
    pub(super) fn tick(&mut self, host: &mut dyn Host) -> Result<(), String> {
        if self.debug_before()? {
            return Ok(());
        }
        if self
            .frames
            .last()
            .is_some_and(|frame| frame.iteration.is_some())
        {
            return self.advance_iteration();
        }
        let Some(frame) = self.frames.last_mut() else {
            return Err("invocation has no frame".into());
        };
        if frame.eval.is_empty() {
            if let Some(id) = frame.next.take() {
                // State-reading data (including pure user calls) is shared only within
                // this demand phase, never across subsequent execution-flow visits.
                frame.cache.clear();
                let source = frame
                    .graph
                    .nodes
                    .get(&id)
                    .ok_or("execution node is missing")?;
                if matches!(
                    source.kind,
                    NodeKind::LibraryTask { .. } | NodeKind::LibraryFunction { .. }
                ) {
                    frame.effects.remove(&id);
                    frame.latest_outputs.clear();
                    frame.last_value = Value::None;
                    self.library_error = None;
                }
                self.last_source = self
                    .program
                    .sources
                    .nodes
                    .get(&(frame.graph_id, id.clone()))
                    .cloned();
                if let Some(message) = synchronous_execution_error(
                    self.synchronous,
                    self.public_synchronous,
                    &source.kind,
                ) {
                    return Err(message.into());
                }
                let (node_idx, indexed) = frame
                    .layout
                    .get(&id)
                    .ok_or("prepared node layout is missing")?;
                let layout = &indexed.layout;
                self.budget.retain(layout.retained_bytes)?;
                Frame::reserve_push(&mut frame.eval, &self.budget)?;
                let keys = layout.keys.clone();
                let node = Arc::clone(&indexed.node);
                frame.ordinal = frame
                    .ordinal
                    .checked_add(1)
                    .ok_or("execution ordinal overflow")?;
                let pin = node
                    .outputs
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "out".into());
                let mut evaluation =
                    Evaluation::new(node_idx, node, pin, true, frame.ordinal, keys);
                if let Some((ordinal, phases)) = &frame.trace_visit
                    && *ordinal == evaluation.ordinal
                {
                    evaluation.trace_phases = *phases;
                }
                frame.push_eval(evaluation);
                return Ok(());
            }
            if self.advance_flow(host)? {
                return Ok(());
            }
            return self.complete_frame();
        }
        // An upstream evaluation is delivered to its waiting parent without recursion.
        if let Some(value) = frame.result.take() {
            let top = frame.eval.last_mut().unwrap();
            let input = top
                .waiting
                .take()
                .ok_or("evaluation result has no consumer")?;
            let value = cast(value, top.node.input_type(&input))?;
            self.budget
                .retain(value_bytes(&value).saturating_add(input.len()))?;
            top.inputs.insert(input, value);
            top.index += 1;
            return Ok(());
        }
        let top = frame.eval.last_mut().unwrap();
        if let Some(message) =
            synchronous_execution_error(self.synchronous, self.public_synchronous, &top.node.kind)
        {
            self.last_source = self
                .program
                .sources
                .nodes
                .get(&(frame.graph_id, top.node.id.clone()))
                .cloned();
            return Err(message.into());
        }
        if matches!(top.node.kind, NodeKind::Conditional) && top.index == 1 && top.keys.len() == 1 {
            let condition = cast(top.inputs["condition"].clone(), ValueType::Bool)?;
            top.keys = vec![
                "condition".into(),
                if condition == Value::Bool(true) {
                    "true"
                } else {
                    "false"
                }
                .into(),
            ]
            .into();
        }
        if matches!(top.node.kind, NodeKind::Select) && top.index == 1 && top.keys.len() == 1 {
            let condition = cast(top.inputs["condition"].clone(), ValueType::Bool)?;
            top.keys = vec![
                "condition".into(),
                if condition == Value::Bool(true) {
                    "true_value"
                } else {
                    "false_value"
                }
                .into(),
            ]
            .into();
        }
        if matches!(top.node.kind, NodeKind::SelectInt) && top.index == 1 && top.keys.len() == 1 {
            let idx_val = &top.inputs["index"];
            let idx = idx_val
                .as_i64()
                .or_else(|| {
                    idx_val
                        .as_f64()
                        .filter(|v| v.is_finite())
                        .map(|v| v.trunc() as i64)
                })
                .ok_or("SelectInt expects integer index")?;
            let chosen = match idx {
                0 => Some("option_0"),
                1 => Some("option_1"),
                2 => Some("option_2"),
                3 => Some("option_3"),
                _ => None,
            }
            .filter(|port| top.node.inputs.contains_key(*port))
            .unwrap_or("default");
            top.keys = vec!["index".into(), chosen.into()].into();
        }
        if matches!(top.node.kind, NodeKind::And) && top.index == 1 && top.keys.len() == 1 {
            let lhs = cast(top.inputs["lhs"].clone(), ValueType::Bool)?;
            if lhs == Value::Bool(true) {
                top.keys = vec!["lhs".into(), "rhs".into()].into();
            }
        }
        if matches!(top.node.kind, NodeKind::Or) && top.index == 1 && top.keys.len() == 1 {
            let lhs = cast(top.inputs["lhs"].clone(), ValueType::Bool)?;
            if lhs == Value::Bool(false) {
                top.keys = vec!["lhs".into(), "rhs".into()].into();
            }
        }
        if matches!(top.node.kind, NodeKind::Loop) && top.index == 1 && top.loop_remaining.is_none()
        {
            let count = cast(top.inputs["count"].clone(), ValueType::Int)?
                .as_i64()
                .ok_or("invalid loop count")?;
            top.loop_remaining = Some(count.max(0));
            if count > 0 {
                top.keys = vec!["count".into(), "body".into()].into();
            }
        }
        if top.index < top.keys.len() {
            let pin = top.keys[top.index].clone();
            if top.flow
                && matches!(top.node.kind, NodeKind::FlowControl(_) | NodeKind::Timeline(_))
                && !frame.flow_input.needs_data()
            {
                top.index = top.keys.len();
                return Ok(());
            }
            self.last_source = self
                .program
                .sources
                .pins
                .get(&(frame.graph_id, top.node.id.clone(), pin.clone()))
                .cloned()
                .or_else(|| {
                    self.program
                        .sources
                        .nodes
                        .get(&(frame.graph_id, top.node.id.clone()))
                        .cloned()
                });
            let expected = top.node.input_type(&pin);
            let Some((source, output)) = top.node.inputs.get(&pin).cloned() else {
                if let NodeKind::FlowControl(flow) = &top.node.kind
                    && let Some(value) = flow.default_input(&pin)
                {
                    top.inputs.insert(pin, value);
                    top.index += 1;
                    return Ok(());
                }
                if matches!(top.node.kind, NodeKind::Timeline(_)) && pin == "new_time" {
                    top.inputs.insert(pin, Value::Float(0.0));
                    top.index += 1;
                    return Ok(());
                }
                if matches!(top.node.kind, NodeKind::NearlyEqual) && pin == "tolerance" {
                    top.inputs.insert(pin, Value::Float(1e-4));
                    top.index += 1;
                    return Ok(());
                }
                if matches!(top.node.kind, NodeKind::Clamp) && (pin == "min" || pin == "max") {
                    let default_v = if pin == "min" { 0.0 } else { 1.0 };
                    top.inputs.insert(pin, Value::Float(default_v));
                    top.index += 1;
                    return Ok(());
                }
                if expected == ValueType::Any {
                    top.inputs.insert(pin, Value::None);
                    top.index += 1;
                    return Ok(());
                }
                return Err(format!(
                    "required input {}.{pin} is unconnected",
                    top.node.id
                ));
            };
            let cached = if let Some(values) = frame.effects.get(&source) {
                if values.ordinal > frame.ordinal {
                    return Err("effect result comes from a future execution ordinal".into());
                }
                Some(
                    values
                        .values
                        .get(&output)
                        .ok_or("flow result output is missing")?,
                )
            } else {
                frame.cache.get(&(source.clone(), output.clone()))
            };
            if let Some(value) = cached {
                let actual = value.value_type();
                if !expected.can_cast_from(&actual) {
                    return Err(format!("runtime value type {actual:?} is not {expected:?}"));
                }
                if expected != ValueType::None {
                    self.budget.retain(clone_payload_bytes(value))?;
                }
                let value = value
                    .cast_to(&expected)
                    .ok_or("runtime value conversion is incompatible")?;
                top.inputs.insert(pin, value);
                top.index += 1;
                return Ok(());
            }
            let (upstream_idx, indexed) =
                frame.layout.get(&source).ok_or("input source is missing")?;
            let layout = &indexed.layout;
            self.budget.retain(layout.retained_bytes)?;
            Frame::reserve_push(&mut frame.eval, &self.budget)?;
            let keys = layout.keys.clone();
            let upstream = Arc::clone(&indexed.node);
            if upstream.kind.is_effect() {
                return Err(format!(
                    "effect {source} must execute through flow before its data output is read"
                ));
            }
            if frame.is_eval_active(upstream_idx) {
                return Err("data evaluation cycle".into());
            }
            let top = frame.eval.last_mut().unwrap();
            top.waiting = Some(pin);
            frame.ordinal = frame
                .ordinal
                .checked_add(1)
                .ok_or("execution ordinal overflow")?;
            frame.push_eval(Evaluation::new(
                upstream_idx,
                upstream,
                output,
                false,
                frame.ordinal,
                keys,
            ));
            return Ok(());
        }
        if let Some(remaining) = top.loop_remaining
            && remaining > 0
        {
            top.loop_last = top.inputs.get("body").cloned().unwrap_or(Value::None);
            top.loop_remaining = Some(remaining - 1);
            if remaining > 1 {
                top.inputs.remove("body");
                top.index = 1;
                frame.cache.clear();
                return Ok(());
            }
        }
        // Keep the owned evaluation until execution accepts its continuation. On
        // failure its real inputs remain inspectable without a diagnostic clone.
        let index = self.frames.len() - 1;
        let mut evaluation = self.frames[index].pop_eval();
        match self.execute_evaluation(&mut evaluation, host) {
            Ok(()) => Ok(()),
            Err(error) => {
                if let Some(evaluation) = evaluation
                    && let Some(frame) = self.frames.get_mut(index)
                {
                    frame.push_eval(evaluation);
                }
                Err(error)
            }
        }
    }

    /// 寄存器字节码 VM 的调试轨步进循环（`exec_debug`）。
    ///
    /// 仅在运行中动态附加断点/单步/轨迹捕获后触发，零开销不影响 `exec_fast`；
    /// 复用冷侧表 `DebugTable` 与 `FastVm::run_loop::<true>` 编译期单步特化，支持断点、
    /// `StepInto`/`StepOver`/`StepOut`/`PauseNext`/`Continue`、`AwaitInstall` 与轨迹捕获。
    fn step_fast_debug(&mut self, host: &mut dyn Host, slice_steps: u32) -> StepResult {
        if self.is_terminal()
            || matches!(
                self.state,
                InvocationState::Suspended(_) | InvocationState::DebugPaused(_)
            )
        {
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        if host.safe_point_required() && self.debug.is_none() {
            self.state = InvocationState::Yielded;
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }
        if slice_steps == 0 {
            self.state = InvocationState::Yielded;
            return StepResult {
                state: self.state.clone(),
                steps_consumed: 0,
            };
        }

        if let Some(fast) = self.fast_vm.as_mut() {
            fast.enable_debug_tracking();
            fast.sync_host_epoch_for_debug(host);
        }

        let mut total_consumed: u32 = 0;
        let mut remaining_slice: u32 = slice_steps;

        loop {
            // 1. 检查当前 PC 挂载的全部冷调试检查点（BeforeNode / BeforeEffect / AfterEffect）
            while let Some((fid, graph, ordinal, point)) = self
                .fast_vm
                .as_mut()
                .and_then(|fast| fast.peek_next_debug_point())
            {
                let cursor =
                    self.make_debug_cursor(fid, graph, &point.node_id, ordinal, point.phase);
                let after = matches!(point.phase, crate::DebugPhase::AfterEffect);
                match self.debug_checkpoint(cursor, after) {
                    Ok(true) => {
                        if let Some(fast) = self.fast_vm.as_mut() {
                            fast.set_state(self.state.clone());
                            fast.set_last_source(self.last_source.clone());
                        }
                        return StepResult {
                            state: self.state.clone(),
                            steps_consumed: total_consumed,
                        };
                    }
                    Ok(false) => {
                        if let Some(fast) = self.fast_vm.as_mut() {
                            fast.consume_debug_point(point.phase);
                        }
                    }
                    Err(msg) => {
                        self.state = InvocationState::Faulted(msg);
                        if let Some(fast) = self.fast_vm.as_mut() {
                            fast.set_state(self.state.clone());
                        }
                        return StepResult {
                            state: self.state.clone(),
                            steps_consumed: total_consumed,
                        };
                    }
                }
            }

            if remaining_slice == 0 {
                self.state = InvocationState::Yielded;
                if let Some(fast) = self.fast_vm.as_mut() {
                    fast.set_state(InvocationState::Yielded);
                }
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: total_consumed,
                };
            }

            // 2. 执行恰好 1 条字节码指令（编译期特化 run_loop::<true>）
            let outcome = self
                .fast_vm
                .as_mut()
                .unwrap()
                .step_one_debug_instr(host, remaining_slice);
            total_consumed = total_consumed.saturating_add(outcome.steps_consumed);
            remaining_slice = remaining_slice.saturating_sub(outcome.steps_consumed);

            {
                let fast = self.fast_vm.as_ref().unwrap();
                self.state = fast.state().clone();
                self.library_error = fast.library_error().cloned();
                self.suspended_library = fast.suspended_library_call().cloned();
                if let Some(loc) = fast.source_location() {
                    self.last_source = Some(loc.clone());
                }
            }

            // 3. 处理挂起 / 完成 / 取消 / 故障 / 主动 Yield
            if matches!(self.state, InvocationState::Suspended(_)) {
                if let Some(call) = outcome.effect_call.as_ref()
                    && let Err(msg) = self.capture_debug_wait(host, call)
                {
                    self.state = InvocationState::Faulted(msg);
                }
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: total_consumed,
                };
            }
            if self.is_terminal() || matches!(self.state, InvocationState::Yielded) {
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: total_consumed,
                };
            }

            // 4. 若刚刚执行了外部副作用且宿主返回安装边界标识（AwaitInstall），立即暂停并等待精确确认
            if let Some(call) = outcome.effect_call.as_ref() {
                match host.debug_install_identity(&self.scope, call) {
                    Ok(Some(identity)) => {
                        if let Err(msg) = self.validate_debug_install(&identity, call) {
                            self.state = InvocationState::Faulted(msg);
                            return StepResult {
                                state: self.state.clone(),
                                steps_consumed: total_consumed,
                            };
                        }
                        if let Some(debug) = self.debug.as_mut() {
                            debug.install = Some(identity);
                        }
                        let (fid, graph) = outcome
                            .top_frame_after
                            .map(|(f, g, _, _)| (f, g))
                            .unwrap_or((call.frame, self.program.entries[&self.entry_key].graph));
                        let cursor = self.make_debug_cursor(
                            fid,
                            graph,
                            &call.node,
                            call.ordinal,
                            crate::DebugPhase::AwaitInstall,
                        );
                        match self.debug_checkpoint(cursor, true) {
                            Ok(true) => {
                                if let Some(fast) = self.fast_vm.as_mut() {
                                    fast.set_state(self.state.clone());
                                }
                                return StepResult {
                                    state: self.state.clone(),
                                    steps_consumed: total_consumed,
                                };
                            }
                            Ok(false) => {}
                            Err(msg) => {
                                self.state = InvocationState::Faulted(msg);
                                return StepResult {
                                    state: self.state.clone(),
                                    steps_consumed: total_consumed,
                                };
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(msg) => {
                        self.state = InvocationState::Faulted(msg);
                        return StepResult {
                            state: self.state.clone(),
                            steps_consumed: total_consumed,
                        };
                    }
                }
            }

            // 5. 触发子帧进入（CallEnter）与子帧返回（CallReturn）检查点
            if outcome.depth_after > outcome.depth_before
                && let Some((fid, graph, _, ordinal)) = outcome.top_frame_after
                && let Some(node_id) = self.fast_vm.as_ref().and_then(|fast| fast.top_node_id())
            {
                let cursor = self.make_debug_cursor(
                    fid,
                    graph,
                    &node_id,
                    ordinal.saturating_add(1),
                    crate::DebugPhase::CallEnter,
                );
                match self.debug_checkpoint(cursor, false) {
                    Ok(true) => {
                        if let Some(fast) = self.fast_vm.as_mut() {
                            fast.set_state(self.state.clone());
                        }
                        return StepResult {
                            state: self.state.clone(),
                            steps_consumed: total_consumed,
                        };
                    }
                    Ok(false) => {}
                    Err(msg) => {
                        self.state = InvocationState::Faulted(msg);
                        return StepResult {
                            state: self.state.clone(),
                            steps_consumed: total_consumed,
                        };
                    }
                }
            } else if outcome.depth_after < outcome.depth_before
                && let Some((fid, graph, _, ordinal)) = outcome.top_frame_after
                && let Some(node_id) = self.fast_vm.as_ref().and_then(|fast| fast.top_node_id())
            {
                let cursor = self.make_debug_cursor(
                    fid,
                    graph,
                    &node_id,
                    ordinal.max(1),
                    crate::DebugPhase::CallReturn,
                );
                match self.debug_checkpoint(cursor, true) {
                    Ok(true) => {
                        if let Some(fast) = self.fast_vm.as_mut() {
                            fast.set_state(self.state.clone());
                        }
                        return StepResult {
                            state: self.state.clone(),
                            steps_consumed: total_consumed,
                        };
                    }
                    Ok(false) => {}
                    Err(msg) => {
                        self.state = InvocationState::Faulted(msg);
                        return StepResult {
                            state: self.state.clone(),
                            steps_consumed: total_consumed,
                        };
                    }
                }
            }

            if host.safe_point_required() {
                self.state = InvocationState::Yielded;
                if let Some(fast) = self.fast_vm.as_mut() {
                    fast.set_state(InvocationState::Yielded);
                }
                return StepResult {
                    state: self.state.clone(),
                    steps_consumed: total_consumed,
                };
            }
        }
    }
}
