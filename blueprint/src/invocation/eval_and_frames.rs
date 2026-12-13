//! `ProgramInvocation` 的节点求值执行（`execute_evaluation`）与调用栈帧完成逻辑。

use super::*;

impl ProgramInvocation {
    pub(super) fn execute_evaluation(
        &mut self,
        pending: &mut Option<Evaluation>,
        host: &mut dyn Host,
    ) -> Result<(), String> {
        let evaluation = pending.as_ref().ok_or("evaluation is missing")?;
        let index = self.frames.len() - 1;
        let node = &evaluation.node;
        let pure_context = self.frames[index].pure_context;
        if pure_context
            && (node.kind.has_external_effect()
                || node.kind.can_suspend()
                || matches!(&node.kind, NodeKind::LibraryFunction { call }
                    if call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness)
                || matches!(
                    node.kind,
                    NodeKind::CallFunction {
                        purity: FunctionPurity::Impure,
                        ..
                    }
                )
                || matches!(
                    node.kind,
                    NodeKind::ForEach {
                        body: EntryKey::Task(_),
                        ..
                    }
                )
                || matches!(node.kind, NodeKind::ForEach { body: EntryKey::Function(id), .. }
                if self.program.function_purity(id) != FunctionPurity::Pure))
        {
            return Err(
                "pure function cannot produce external effects, suspend or call impure code".into(),
            );
        }
        self.last_source = self
            .program
            .sources
            .nodes
            .get(&(self.frames[index].graph_id, node.id.clone()))
            .cloned();
        let call = EffectCallId {
            invocation: self.scope.invocation,
            frame: self.frames[index].id,
            node: node.id.clone(),
            ordinal: evaluation.ordinal,
        };
        let mut values = HostValues::new();
        let mut messages = Vec::new();
        let flow_output;
        let mut next = "then";
        let mut changed = false;
        let mut output_precharged = false;
        match &node.kind {
            NodeKind::ArrayMake { .. }
            | NodeKind::ArrayGet { .. }
            | NodeKind::ArraySet { .. }
            | NodeKind::StructMake { .. }
            | NodeKind::StructGet { .. }
            | NodeKind::StructSet { .. }
            | NodeKind::EnumConst { .. }
            | NodeKind::EnumIs { .. } => {
                let result = self.compute_collection(node, &evaluation.inputs)?;
                // Collection validation, copy work and output retention are precharged before cloning inputs.
                output_precharged = true;
                values.insert("out".into(), result);
            }
            NodeKind::ForEach { ty, body } => {
                let Value::Array(array) = evaluation
                    .inputs
                    .get("array")
                    .ok_or("ForEach array missing")?
                else {
                    return Err("ForEach expects typed array".into());
                };
                if array.ty() != ty {
                    return Err("ForEach array exact type differs".into());
                }
                if self.frames[index].function && matches!(body, EntryKey::Task(_)) {
                    return Err("function cannot iterate a suspending task body".into());
                }
                self.budget
                    .retain(value_bytes(&Value::Array(array.clone())))?;
                self.frames[index].iteration = Some(IterationState {
                    array: array.clone(),
                    body: *body,
                    index: 0,
                    evaluation: pending.take().ok_or("evaluation is missing")?,
                });
                return Ok(());
            }

            NodeKind::FlowControl(flow) => {
                flow_output = self.route_flow(flow, evaluation, host, &mut values)?.to_owned();
                next = &flow_output;
            }
            NodeKind::Timeline(def) => {
                next = self.route_timeline(def, evaluation, host, &mut values)?;
            }
            NodeKind::BeginPlay => {}
            NodeKind::Branch => {
                let condition = evaluation
                    .inputs
                    .get("condition")
                    .ok_or("Branch condition missing")?;
                let flag = match condition {
                    Value::Bool(b) => *b,
                    other => cast(other.clone(), ValueType::Bool)? == Value::Bool(true),
                };
                next = if flag { "true" } else { "false" };
            }
            NodeKind::Delay => {
                if self.frames[index].function {
                    return Err("function cannot suspend on Delay".into());
                }
                let duration = crate::run_support::checked_duration(
                    evaluation
                        .inputs
                        .get("duration")
                        .and_then(Value::as_f64)
                        .ok_or("Delay expects numeric duration")?,
                )?;
                self.frames[index].route(node, "completed");
                if !duration.is_zero() {
                    if self.defer_delay(index, node, call.ordinal, duration, host)? {
                        return Ok(());
                    }
                    self.state = InvocationState::Suspended(Suspension::Delay(duration));
                    self.suspended_node = Some(node.id.clone());
                    self.suspended_outputs.clear();
                    self.capture_debug_wait(host, &call)?;
                    return Ok(());
                }
                next = "completed";
            }
            NodeKind::GetLocal { variable, ty } => {
                let value = self.frames[index]
                    .locals
                    .get(variable)
                    .ok_or("local is outside current frame graph")?
                    .clone();
                values.insert("out".into(), cast(value, ty.clone())?);
            }
            NodeKind::SetLocal { variable, ty } => {
                let raw = evaluation
                    .inputs
                    .get("value")
                    .ok_or("SetLocal value missing")?;
                let value = self
                    .canonical_borrowed_values(&[(ty, raw)])?
                    .pop()
                    .ok_or("SetLocal canonical value missing")?;
                let value = cast(value, ty.clone())?;
                if !self.frames[index].locals.contains_key(variable) {
                    return Err("local is outside current frame graph".into());
                }
                host.validate_local_value(&self.scope, &value)?;
                self.budget.retain(value_bytes(&value))?;
                let epoch = self.frames[index]
                    .local_epoch
                    .checked_add(1)
                    .ok_or("frame local epoch exhausted")?;
                self.frames[index].locals.insert(*variable, value.clone());
                self.frames[index].local_epoch = epoch;
                self.frames[index].cache.clear();
                values.insert("out".into(), value);
            }
            NodeKind::GetVariable { variable, ty } => {
                values.insert(
                    "out".into(),
                    cast(host.variable_get(&self.scope, *variable)?, ty.clone())?,
                );
            }
            NodeKind::SetVariable { variable, ty } => {
                let raw = evaluation
                    .inputs
                    .get("value")
                    .ok_or("SetVariable value missing")?;
                let value = self
                    .canonical_borrowed_values(&[(ty, raw)])?
                    .pop()
                    .ok_or("SetVariable canonical value missing")?;
                let value = cast(value, ty.clone())?;
                self.budget.retain(
                    clone_payload_bytes(&value)
                        .checked_add(std::mem::size_of::<Value>() + 64)
                        .ok_or("variable copy reservation overflow")?,
                )?;
                host.variable_set(&self.scope, *variable, value.clone())?;
                values.insert("out".into(), value);
                changed = true;
            }
            NodeKind::SelfValue => {
                values.insert("out".into(), host.self_value(&self.scope)?);
            }
            NodeKind::OwnerValue => {
                values.insert("out".into(), host.owner_value(&self.scope)?);
            }
            NodeKind::GetBinding { binding, ty } => {
                values.insert(
                    "out".into(),
                    cast(host.binding_get(&self.scope, *binding)?, ty.clone())?,
                );
            }
            NodeKind::GetPublicProperty { import, port, ty } => {
                let target = public_target(&evaluation.inputs)?;
                let value = host.get_public_property(&self.scope, &call, *import, target)?;
                validate_public_value(&value)?;
                values.insert(port.to_string(), cast(value, ty.clone())?);
            }
            NodeKind::SubscribePublicSignal { import, event } => {
                if self.frames[index].function {
                    return Err("synchronous function cannot subscribe across owners".into());
                }
                host.subscribe_public_signal(
                    &self.scope,
                    &call,
                    *import,
                    public_target(&evaluation.inputs)?,
                    *event,
                )?;
                changed = true;
            }
            NodeKind::PublicCall {
                import,
                inputs: _,
                outputs,
            } => {
                let target = public_target(&evaluation.inputs)?;
                let synchronous = host.public_call_is_synchronous(&self.scope, *import, target)?;
                if (self.frames[index].function || self.public_synchronous) && !synchronous {
                    return Err("function/public synchronous invocation cannot call a suspending public interface".into());
                }
                let public_arguments = &self.frames[index].layout.indexed[evaluation.node_idx]
                    .layout
                    .public_arguments;
                for (name, value) in &evaluation.inputs {
                    if name != "target" {
                        validate_public_value(value)?;
                        if !public_arguments.contains_key(name) {
                            return Err("public port must have stable PortId".into());
                        }
                    }
                }
                let args_values = self.canonical_borrowed_iter(
                    evaluation
                        .inputs
                        .iter()
                        .filter(|(name, _)| name.as_str() != "target")
                        .map(|(name, value)| {
                            (
                                node.input_types.get(name).expect("validated frozen input"),
                                value,
                            )
                        }),
                )?;
                let args = evaluation
                    .inputs
                    .keys()
                    .filter(|name| name.as_str() != "target")
                    .map(|name| {
                        self.frames[index].layout.indexed[evaluation.node_idx]
                            .layout
                            .public_arguments[name]
                    })
                    .zip(args_values)
                    .collect();
                host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                let ticket = if synchronous {
                    host.begin_synchronous_public_call(&self.scope, &call, *import, target, args)?
                } else {
                    host.begin_public_call(&self.scope, &call, *import, target, args)?
                };
                if ticket.instance != self.scope.instance {
                    return Err("public call returned a foreign caller ticket".into());
                }
                self.frames[index].route(node, "completed");
                self.suspended_node = Some(node.id.clone());
                self.suspended_outputs = outputs.clone();
                self.suspended_host_outputs = Some(
                    outputs
                        .iter()
                        .map(|(name, ty)| HostParameter {
                            name: name.clone(),
                            ty: ty.clone(),
                            object_kind: None,
                        })
                        .collect(),
                );
                self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                if synchronous {
                    self.record_debug_wait(&call);
                } else {
                    self.capture_debug_wait(host, &call)?;
                }
                return Ok(());
            }
            NodeKind::LibraryFunction { call: binding }
            | NodeKind::LibraryTask { call: binding } => {
                self.library_error = None;
                if binding.is_task() && self.frames[index].function {
                    return Err(self.record_library_error(
                        binding,
                        crate::LibraryCallError::new(
                            crate::LibraryCallErrorKind::Protocol,
                            "cell.library.wait_in_function",
                            "function cannot suspend on LibraryTask",
                        ),
                    ));
                }
                let public_target = if binding.public_context_import().is_some() {
                    match evaluation
                        .inputs
                        .get(blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN)
                    {
                        Some(Value::Handle(
                            target @ (RuntimeHandle::Owner(_) | RuntimeHandle::Instance(_)),
                        )) => Some(*target),
                        _ => {
                            return Err(self.record_library_error(
                                binding,
                                crate::LibraryCallError::new(
                                    crate::LibraryCallErrorKind::Input,
                                    "cell.library.public_target",
                                    "public_target requires an actual Owner or Instance handle",
                                ),
                            ));
                        }
                    }
                } else {
                    None
                };
                let mut raw_inputs: Vec<(&String, &Value)> = evaluation
                    .inputs
                    .iter()
                    .filter(|(key, _)| {
                        !(public_target.is_some()
                            && key.as_str() == blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN)
                    })
                    .collect();
                if raw_inputs.len() != binding.inputs().len() {
                    return Err("library input set differs from frozen ports".into());
                }
                raw_inputs.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
                let mut business_inputs = Vec::with_capacity(raw_inputs.len());
                for (key, value) in raw_inputs {
                    let id = key
                        .parse::<PortId>()
                        .map_err(|_| "library input requires stable PortId")?;
                    let ty = binding
                        .input_value_type(&id)
                        .ok_or("library input has unknown port")?;
                    business_inputs.push((id, ty, value));
                }
                for &(id, _, value) in &business_inputs {
                    binding
                        .validate_input_ref_in(
                            &self.program.types,
                            id,
                            value,
                            self.limits.value_bytes,
                        )
                        .map_err(|e| self.record_library_error(binding, e))?;
                }
                binding
                    .preflight_parameter_projection(&self.program.types, Default::default())
                    .map_err(|e| self.record_library_error(binding, e))?;
                self.budget.retain(binding.parameter_bytes()).map_err(|m| {
                    self.record_library_error(
                        binding,
                        crate::LibraryCallError::new(
                            crate::LibraryCallErrorKind::Budget,
                            "cell.library.parameter_budget",
                            m,
                        ),
                    )
                })?;
                let args_values = self.canonical_borrowed_iter(
                    business_inputs.iter().map(|&(_, ty, value)| (ty, value)),
                )?;
                let args = business_inputs
                    .iter()
                    .map(|&(id, _, _)| id)
                    .zip(args_values)
                    .collect();
                let args = binding
                    .validate_inputs_in(&self.program.types, args, self.limits.value_bytes)
                    .map_err(|e| self.record_library_error(binding, e))?;
                for value in args.values() {
                    // Each actual library invocation processes all input aliases.
                    self.budget.process_value(value)?;
                    self.budget.retain(value_bytes(value)).map_err(|m| {
                        self.record_library_error(
                            binding,
                            crate::LibraryCallError::new(
                                crate::LibraryCallErrorKind::Budget,
                                "cell.library.input_budget",
                                m,
                            ),
                        )
                    })?;
                }
                if binding.is_task() {
                    host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                    let ticket = match public_target {
                        Some(target) => host.begin_library_public_task(
                            &self.scope,
                            &call,
                            binding,
                            target,
                            args,
                        ),
                        None => host.begin_library_task(&self.scope, &call, binding, args),
                    }
                    .map_err(|e| self.record_library_error(binding, e))?;
                    if ticket.instance != self.scope.instance {
                        host.cancel_task(&self.scope, ticket);
                        return Err(self.record_library_error(
                            binding,
                            crate::LibraryCallError::new(
                                crate::LibraryCallErrorKind::Protocol,
                                "cell.library.ticket",
                                "library task returned a foreign instance",
                            ),
                        ));
                    }
                    self.frames[index].route(node, "completed");
                    self.suspended_node = Some(node.id.clone());
                    self.suspended_outputs = binding.output_types();
                    self.suspended_host_outputs = Some(
                        binding
                            .outputs()
                            .iter()
                            .map(|(id, _p)| HostParameter {
                                name: id.to_string(),
                                ty: binding.output_types()[&id.to_string()].clone(),
                                object_kind: None,
                            })
                            .collect(),
                    );
                    self.suspended_library = Some(binding.clone());
                    self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                    self.capture_debug_wait(host, &call)?;
                    return Ok(());
                }
                let diagnostic_credit = binding.sync_error_capture_bytes();
                if diagnostic_credit != 0 {
                    self.capture_budget_result(binding, self.budget.retain(diagnostic_credit))?;
                }
                let outputs = if binding.is_sync_number_wasm() {
                    let input = match args.values().next() {
                        Some(Value::Float(input)) if args.len() == 1 => *input,
                        _ => {
                            return Err(self.record_library_error(
                                binding,
                                crate::LibraryCallError::new(
                                    crate::LibraryCallErrorKind::Input,
                                    "cell.library.sync_input",
                                    "direct Number input is absent",
                                ),
                            ));
                        }
                    };
                    let meter = crate::LibrarySyncMeter::new_with_slice(
                        self.budget.clone(),
                        self.sync_tick_remaining,
                    )
                    .map_err(|e| self.record_library_error(binding, e))?;
                    let result =
                        host.library_sync_number(&self.scope, &call, binding, input, meter.clone());
                    self.sync_tick_used =
                        self.sync_tick_used.saturating_add(meter.slice_steps_used());
                    self.sync_tick_remaining = self
                        .sync_tick_remaining
                        .saturating_sub(meter.slice_steps_used());
                    let result = match result {
                        Ok(value) => {
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                meter.complete().map(|_| value)
                            }
                            #[cfg(target_arch = "wasm32")]
                            {
                                meter.complete_after_sdk("ok").map(|_| value)
                            }
                        }
                        Err(error) => {
                            // A typed business signal cannot conceal an earlier
                            // meter failure or omit actual guest accounting.
                            let result = if error.kind == crate::LibraryCallErrorKind::Business {
                                #[cfg(not(target_arch = "wasm32"))]
                                {
                                    meter.complete().and_then(|_| Err(error))
                                }
                                #[cfg(target_arch = "wasm32")]
                                {
                                    meter
                                        .complete_after_sdk("declared_business")
                                        .and_then(|_| Err(error))
                                }
                            } else {
                                Err(meter.failure().unwrap_or(error))
                            };
                            meter.close();
                            result
                        }
                    };
                    result.and_then(|value| {
                        if !value.is_finite() {
                            return Err(crate::LibraryCallError::new(
                                crate::LibraryCallErrorKind::Output,
                                "cell.library.sync_output",
                                "direct Number result must be finite",
                            ));
                        }
                        Ok([(
                            binding
                                .outputs()
                                .keys()
                                .next()
                                .expect("validated sync output")
                                .to_owned(),
                            Value::Float(if value == 0.0 { 0.0 } else { value }),
                        )]
                        .into_iter()
                        .collect())
                    })
                } else {
                    match public_target {
                        Some(target) => {
                            host.library_public_function(&self.scope, &call, binding, target, args)
                        }
                        None => host.library_function(&self.scope, &call, binding, args),
                    }
                };
                match outputs {
                    Ok(outputs) => {
                        let outputs = binding
                            .validate_outputs_in(
                                &self.program.types,
                                outputs,
                                self.limits.value_bytes,
                            )
                            .map_err(|e| self.record_library_error(binding, e))?;
                        for value in outputs.values() {
                            self.budget.process_value(value)?;
                            self.budget
                                .retain(value_bytes(value).saturating_add(node.id.len()))
                                .map_err(|m| {
                                    self.record_library_error(
                                        binding,
                                        crate::LibraryCallError::new(
                                            crate::LibraryCallErrorKind::Budget,
                                            "cell.library.output_budget",
                                            m,
                                        ),
                                    )
                                })?;
                        }
                        values = outputs
                            .into_iter()
                            .map(|(id, v)| (id.to_string(), v))
                            .collect();
                    }
                    Err(error) => {
                        // Sync errors have their own frozen-catalogue credit,
                        // prepaid before Host/guest entry, never the scalar 8B.
                        if diagnostic_credit == 0 {
                            return Err(self.record_library_error(binding, error));
                        }
                        let error = error.attributed(binding, self.last_source.clone());
                        // Profile validation applies to ordinary propagation too.
                        // Attribution/system failures keep their original priority.
                        if error.kind != crate::LibraryCallErrorKind::Business {
                            return Err(self.record_library_error(binding, error));
                        }
                        if error.field.is_some()
                            || !binding.spec().errors.iter().any(|declared| {
                                declared.code == error.code && declared.description == error.message
                            })
                        {
                            return Err(self.record_library_error(
                                binding,
                                crate::LibraryCallError::new(
                                    crate::LibraryCallErrorKind::Protocol,
                                    "cell.library.sync_error_catalog",
                                    "synchronous business error differs from the frozen catalogue",
                                ),
                            ));
                        }
                        if binding.error_mode()
                            != blueprint_definition::LibraryErrorMode::CaptureBusiness
                        {
                            return Err(self.record_library_error(binding, error));
                        }
                        if error.code.len() > self.limits.value_bytes
                            || error.message.len() > self.limits.value_bytes
                        {
                            return self.capture_budget_result(
                                binding,
                                Err("captured business error exceeds single-value budget".into()),
                            );
                        }
                        values = [
                            ("code", error.code),
                            ("message", error.message),
                            ("field", String::new()),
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
                        next = "failed";
                    }
                }
                output_precharged = true;
                changed = binding.is_write();
            }
            NodeKind::HostQuery {
                operation, outputs, ..
            }
            | NodeKind::HostCommand {
                operation, outputs, ..
            }
            | NodeKind::HostTask {
                operation, outputs, ..
            } => {
                let expected = if matches!(node.kind, NodeKind::HostQuery { .. }) {
                    HostOperationKind::Query
                } else if matches!(node.kind, NodeKind::HostTask { .. }) {
                    HostOperationKind::Task
                } else {
                    HostOperationKind::Command
                };
                let spec = host
                    .operation_spec(*operation)
                    .ok_or("host operation is not registered")?;
                if spec.kind != expected || !self.prepared.accepts_host_spec(&spec) {
                    return Err(
                        "host operation is not declared with the frozen version and call mode"
                            .into(),
                    );
                }
                if !self
                    .prepared
                    .accepts_node_host_spec(&self.frames[index].graph, &node.id, &spec)
                {
                    return Err("compiled host node signature differs from the catalog".into());
                }
                if evaluation.inputs.len() != spec.inputs.len() {
                    return Err("host input set differs from frozen schema".into());
                }
                for port in &spec.inputs {
                    if !evaluation.inputs.contains_key(&port.name) {
                        return Err("host input missing declared field".into());
                    }
                }
                let args_values = self.canonical_borrowed_iter(
                    spec.inputs
                        .iter()
                        .map(|port| (&port.ty, &evaluation.inputs[&port.name])),
                )?;
                let args: HostValues = spec
                    .inputs
                    .iter()
                    .map(|port| port.name.clone())
                    .zip(args_values)
                    .collect();
                validate_parameters(&args, &spec.inputs, self.limits.value_bytes)
                    .map_err(|error| self.host_parameter_error(error, Some(node), "arguments"))?;
                if expected == HostOperationKind::Task {
                    if self.frames[index].function {
                        return Err("function cannot suspend on HostTask".into());
                    }
                    host.invocation_retained_bytes(&self.scope, self.retained_bytes());
                    let ticket = host.begin_task(&self.scope, &call, *operation, args)?;
                    if ticket.instance != self.scope.instance {
                        return Err("host task returned a foreign generation or owner".into());
                    }
                    self.frames[index].route(node, "completed");
                    self.suspended_node = Some(node.id.clone());
                    self.suspended_outputs = outputs.clone();
                    self.suspended_host_outputs = Some(spec.outputs.clone());
                    self.state = InvocationState::Suspended(Suspension::HostTask { ticket });
                    self.capture_debug_wait(host, &call)?;
                    return Ok(());
                }
                values = if expected == HostOperationKind::Query {
                    host.query(&self.scope, &call, *operation, args)?
                } else {
                    changed = true;
                    host.command(&self.scope, &call, *operation, args)?
                };
                validate_parameters(&values, &spec.outputs, self.limits.value_bytes)
                    .map_err(|error| self.host_parameter_error(error, Some(node), "result"))?;
            }
            NodeKind::WaitEvent { event, outputs } => {
                if self.frames[index].function {
                    return Err("function cannot suspend on WaitEvent".into());
                }
                if !self.program.event_schemas.contains_key(event) {
                    return Err("wait event is undeclared".into());
                }
                let target = event_target(&evaluation.inputs, self.scope.instance)?;
                if target != self.scope.instance && !self.program.public_events.contains(event) {
                    return Err("cross-instance wait requires a public event interface".into());
                }
                self.frames[index].route(node, "completed");
                self.suspended_node = Some(node.id.clone());
                self.suspended_outputs = outputs.clone();
                self.state = InvocationState::Suspended(Suspension::WaitEvent {
                    event: *event,
                    target,
                });
                self.capture_debug_wait(host, &call)?;
                return Ok(());
            }
            NodeKind::EmitEvent { event, .. } => {
                let schema = self
                    .program
                    .event_schemas
                    .get(event)
                    .ok_or("emitted event is undeclared")?;
                for port in schema {
                    if event_input(&evaluation.inputs, port).is_none() {
                        return Err("emitted event argument missing".into());
                    }
                }
                let args_values = self.canonical_borrowed_iter(schema.iter().map(|port| {
                    (
                        &port.ty,
                        event_input(&evaluation.inputs, port).expect("validated event input"),
                    )
                }))?;
                let args = schema.iter().map(|port| port.id).zip(args_values).collect();
                let target = event_target(&evaluation.inputs, self.scope.instance)?;
                if target != self.scope.instance && !self.program.public_events.contains(event) {
                    return Err("cross-instance emit requires a public event interface".into());
                }
                host.emit_event(&self.scope, &call, *event, target, args)?;
                changed = true;
            }
            NodeKind::Yield => self.state = InvocationState::Yielded,
            NodeKind::CallFunction { export, .. } | NodeKind::CallTask { export, .. } => {
                let entry = if matches!(node.kind, NodeKind::CallFunction { .. }) {
                    EntryKey::Function(*export)
                } else {
                    if self.frames[index].function {
                        return Err("function cannot call a suspending task".into());
                    }
                    EntryKey::Task(*export)
                };
                let directory = self.prepared.entry_directory(entry)?;
                let compiled = directory.entry.clone();
                let argument_text = compiled.inputs.iter().try_fold(0usize, |total, port| {
                    total
                        .checked_add(port.name.len())
                        .ok_or("execution retained data budget exhausted")
                })?;
                self.budget
                    .retain(crate::run_support::private_rows_bytes::<(PortId, Value)>(
                        compiled.inputs.len(),
                        argument_text,
                    )?)?;
                let mut args = NamedValues::new();
                for (port, key) in compiled.inputs.iter().zip(&directory.input_keys) {
                    let value = evaluation
                        .inputs
                        .get(key)
                        .or_else(|| evaluation.inputs.get(&port.name))
                        .ok_or("called argument is missing")?;
                    self.budget.retain(
                        value_bytes(value)
                            .checked_add(512)
                            .ok_or("execution retained data budget exhausted")?,
                    )?;
                    args.insert(port.id, cast(value.clone(), port.ty.clone())?);
                }
                let graph = self
                    .program
                    .graphs
                    .get(&compiled.graph)
                    .ok_or("called graph is missing")?
                    .clone();
                if self.frames.len() >= self.limits.depth {
                    return Err("execution call depth exhausted".into());
                }
                let mut child = Frame::new(
                    Some(entry),
                    graph,
                    compiled,
                    matches!(entry, EntryKey::Function(_)) || self.frames[index].function,
                    self.frames[index].pure_context,
                    args,
                    self.budget.clone(),
                    &self.prepared,
                )?;
                let trace = self.trace_enabled().then(|| {
                    self.make_debug_cursor(
                        self.frames[index].id,
                        self.frames[index].graph_id,
                        &node.id,
                        evaluation.ordinal,
                        crate::DebugPhase::CallEnter,
                    )
                });
                child.return_evaluation = pending.take();
                self.frames.push(child);
                if let Some(cursor) = trace {
                    self.record_debug_trace(&cursor);
                }
                return Ok(());
            }
            NodeKind::SubGraph {
                graph,
                entry,
                output_pin,
                output_ty,
                input_map,
            } => {
                if self.frames.len() >= self.limits.depth {
                    return Err("execution call depth exhausted".into());
                }
                if input_map.len() > 256 {
                    return Err("legacy entry port budget exhausted".into());
                }
                let text = input_map.values().try_fold(
                    entry
                        .len()
                        .checked_add(output_pin.len())
                        .ok_or("execution retained data budget exhausted")?,
                    |total, name| {
                        total
                            .checked_add(name.len())
                            .ok_or("execution retained data budget exhausted")
                    },
                )?;
                let rows = crate::run_support::private_rows_bytes::<(EntryPort, PortId, Value)>(
                    input_map
                        .len()
                        .checked_add(1)
                        .ok_or("execution retained data budget exhausted")?,
                    text,
                )?;
                self.budget.retain(
                    rows.checked_add(std::mem::size_of::<CompiledEntry>() + 64)
                        .ok_or("execution retained data budget exhausted")?,
                )?;
                let mut args = NamedValues::new();
                let mut ports = Vec::new();
                for (local, remote) in input_map {
                    let id: PortId = cell_id::SystemIdGenerator.generate();
                    let value = evaluation
                        .inputs
                        .get(local)
                        .ok_or("subgraph argument is missing")?;
                    self.budget.retain(value_bytes(value))?;
                    args.insert(id, value.clone());
                    ports.push(EntryPort {
                        id,
                        name: remote.clone(),
                        ty: ValueType::Any,
                    });
                }
                let compiled = CompiledEntry {
                    graph: self.frames[index].graph_id,
                    node: entry.clone(),
                    inputs: ports,
                    outputs: vec![EntryPort {
                        id: cell_id::SystemIdGenerator.generate(),
                        name: output_pin.clone(),
                        ty: output_ty.clone(),
                    }],
                };
                let mut child = Frame::new(
                    None,
                    graph.clone(),
                    Arc::new(compiled),
                    self.frames[index].function,
                    self.frames[index].pure_context,
                    args,
                    self.budget.clone(),
                    &self.prepared,
                )?;
                let trace = self.trace_enabled().then(|| {
                    self.make_debug_cursor(
                        self.frames[index].id,
                        self.frames[index].graph_id,
                        &node.id,
                        evaluation.ordinal,
                        crate::DebugPhase::CallEnter,
                    )
                });
                child.return_evaluation = pending.take();
                self.frames.push(child);
                if let Some(cursor) = trace {
                    self.record_debug_trace(&cursor);
                }
                return Ok(());
            }
            NodeKind::Return { outputs } => {
                for (pin, ty) in outputs {
                    self.frames[index].context.outputs.insert(
                        pin.clone(),
                        cast(
                            evaluation
                                .inputs
                                .get(pin)
                                .ok_or("return output is missing")?
                                .clone(),
                            ty.clone(),
                        )?,
                    );
                }
                self.frames[index].next = None;
                return self.complete_frame();
            }
            NodeKind::Loop => {
                values.insert(evaluation.pin.clone(), evaluation.loop_last.clone());
            }
            _ => {
                let frame = &mut self.frames[index];
                self.budget.retain(
                    evaluation
                        .inputs
                        .iter()
                        .map(|(key, value)| key.len().saturating_add(value_bytes(value)))
                        .sum(),
                )?;
                let value = crate::value_compute::compute_resolved(
                    node,
                    &mut frame.context,
                    &self.budget,
                    &evaluation.inputs,
                )?;
                let screens = std::mem::take(&mut frame.context.screen_messages);
                let consoles = std::mem::take(&mut frame.context.console_messages);
                let source = self.last_source.clone().unwrap_or(SourceLocation {
                    owner: self.program.owner,
                    graph: frame.graph_id,
                    node: None,
                    pin: None,
                    port: None,
                });
                messages.reserve_exact(screens.len() + consoles.len());
                for message in screens {
                    messages.push(RuntimeMessage {
                        scope: self.scope,
                        call: call.clone(),
                        source: source.clone(),
                        channel: RuntimeMessageChannel::Screen,
                        text: message.text,
                        color: message.color,
                        duration: message.duration,
                        key: message.key,
                    });
                }
                for text in consoles {
                    messages.push(RuntimeMessage {
                        scope: self.scope,
                        call: call.clone(),
                        source: source.clone(),
                        channel: RuntimeMessageChannel::Console,
                        text,
                        color: [1.; 4],
                        duration: std::time::Duration::ZERO,
                        key: None,
                    });
                }
                let pin = node
                    .outputs
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "out".into());
                values.insert(pin, value);
            }
        }
        let values = if values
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
                    node.output_types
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
            validate_value(value, self.limits.value_bytes)?;
            if !output_precharged {
                self.budget
                    .retain(value_bytes(value).saturating_add(node.id.len()))?;
            }
        }
        if changed {
            self.invalidate();
            self.host_epoch = Some(host.state_epoch(&self.scope));
        }
        self.reserve_evaluation_aliases(&values)?;
        if !messages.is_empty() {
            let count = messages.len();
            if count > 2 || self.emitted_messages.saturating_add(count) > 4096 {
                return Err("runtime message count budget exhausted".into());
            }
            for message in &messages {
                message.validate()?;
            }
            // The visible effect and its data outputs share this acceptance boundary.
            host.invocation_retained_bytes(&self.scope, self.retained_bytes());
            host.publish_messages(&self.scope, &call, messages)?;
            self.emitted_messages += count;
        }
        let host_boundary = (matches!(node.kind, NodeKind::HostCommand { .. })
            || matches!(&node.kind, NodeKind::LibraryFunction { call } if call.is_write()))
            && host.safe_point_required();
        let debug_after = if node.kind.is_effect() {
            Some((
                self.frames[index].id,
                self.frames[index].graph_id,
                node.id.clone(),
                evaluation.ordinal,
            ))
        } else {
            None
        };
        Self::finish_evaluation(
            &mut self.frames[index],
            pending.take().ok_or("evaluation is missing")?,
            values,
            next,
        );
        if let Some((frame, graph, node, ordinal)) = debug_after {
            let install = if self.debug.is_some() {
                host.debug_install_identity(&self.scope, &call)?
            } else {
                None
            };
            if let Some(identity) = &install {
                self.validate_debug_install(identity, &call)?;
            }
            if let Some(debug) = &mut self.debug {
                debug.install = install.clone();
            }
            let phase = if install.is_some() {
                crate::DebugPhase::AwaitInstall
            } else {
                crate::DebugPhase::AfterEffect
            };
            let cursor = self.make_debug_cursor(frame, graph, &node, ordinal, phase);
            self.debug_checkpoint(cursor, true)?;
        }
        if host_boundary && matches!(self.state, InvocationState::Ready) {
            self.state = InvocationState::Yielded;
        }
        Ok(())
    }
    pub(super) fn reserve_evaluation_aliases(&self, values: &HostValues) -> Result<(), String> {
        let copy = values.values().try_fold(0usize, |sum, value| {
            sum.checked_add(
                clone_payload_bytes(value)
                    .checked_mul(3)
                    .ok_or("evaluation alias copy overflow")?,
            )
            .ok_or("evaluation alias copy overflow")
        })?;
        // Existing evaluation/layout reservations already cover these slots;
        // only actual additional String payload copies belong to this delta.
        self.budget.retain(copy)
    }
    pub(super) fn finish_evaluation(
        frame: &mut Frame,
        evaluation: Evaluation,
        values: HostValues,
        next: &str,
    ) {
        let value = values.get(&evaluation.pin).cloned().unwrap_or(Value::None);
        frame.last_value = value.clone();
        if evaluation.flow {
            if !frame.data_entry {
                frame.latest_outputs = values.clone();
                frame.effects.insert(
                    evaluation.node.id.clone(),
                    EffectResult {
                        ordinal: evaluation.ordinal,
                        values,
                    },
                );
                frame.route(&evaluation.node, next);
            } else {
                frame.context.outputs.extend(values);
                frame
                    .context
                    .outputs
                    .entry(evaluation.pin.clone())
                    .or_insert(value);
                frame.next = None;
            }
        } else {
            for (pin, value) in values {
                frame.cache.insert((evaluation.node.id.clone(), pin), value);
            }
            frame.result = Some(value);
        }
    }
    pub(super) fn complete_frame(&mut self) -> Result<(), String> {
        let frame = self.frames.last().ok_or("completed frame is missing")?;
        for (port, key) in frame
            .entry
            .outputs
            .iter()
            .zip(&frame.parameters.output_keys)
        {
            if frame
                .context
                .outputs
                .get(key)
                .or_else(|| frame.context.outputs.get(&port.name))
                .or_else(|| frame.latest_outputs.get(key))
                .or_else(|| frame.latest_outputs.get(&port.name))
                .or_else(|| (frame.entry.outputs.len() == 1).then_some(&frame.last_value))
                .is_none()
            {
                return Err("entry did not produce a declared output".into());
            }
        }
        let snapshot = frame
            .entry
            .outputs
            .iter()
            .zip(&frame.parameters.output_keys)
            .map(|(port, key)| {
                (
                    &port.ty,
                    frame
                        .context
                        .outputs
                        .get(key)
                        .or_else(|| frame.context.outputs.get(&port.name))
                        .or_else(|| frame.latest_outputs.get(key))
                        .or_else(|| frame.latest_outputs.get(&port.name))
                        .or_else(|| (frame.entry.outputs.len() == 1).then_some(&frame.last_value))
                        .expect("validated output"),
                )
            });
        let alias_copy = snapshot.clone().try_fold(0usize, |sum, (_, value)| {
            sum.checked_add(
                clone_payload_bytes(value)
                    .checked_mul(2)
                    .ok_or("return alias copy overflow")?,
            )
            .ok_or("return alias copy overflow")
        })?;
        self.budget.retain(
            alias_copy
                .checked_add(crate::run_support::private_rows_bytes::<(
                    PortId,
                    String,
                    Value,
                )>(
                    frame.entry.outputs.len() * 3,
                    frame.entry.outputs.iter().map(|p| p.name.len() + 64).sum(),
                )?)
                .ok_or("return alias reservation overflow")?,
        )?;
        let canonical = self.canonical_borrowed_iter(snapshot)?;
        let mut canonical = canonical.into_iter();
        let mut output = NamedValues::new();
        let mut values = HostValues::new();
        for (port, key) in frame
            .entry
            .outputs
            .iter()
            .zip(&frame.parameters.output_keys)
        {
            let value = canonical.next().expect("declared output snapshot");
            let value = cast(value, port.ty.clone())?;
            validate_value(&value, self.limits.value_bytes)?;
            // Returning a frame delivers its declared outputs, not intermediate cache slots.
            self.budget.process_value(&value)?;
            output.insert(port.id, value.clone());
            values.insert(key.clone(), value.clone());
            // A canonical output always wins over an equal display-name alias,
            // regardless of declaration order.
            values.entry(port.name.clone()).or_insert(value);
        }
        if let Some(evaluation) = &frame.return_evaluation
            && !(evaluation.flow && evaluation.node.kind.is_effect())
        {
            // Keep the returning frame and its evaluation available on a budget fault.
            for value in values.values() {
                self.budget.retain(value_bytes(value))?;
            }
            self.reserve_evaluation_aliases(&values)?;
        }
        let frame = self.frames.pop().ok_or("completed frame is missing")?;
        if let Some(debug) = &mut self.debug {
            debug
                .breakpoint_visits
                .retain(|(id, _, _), _| *id != frame.id);
        }
        if frame.iteration_return {
            let parent = self.frames.last_mut().ok_or("ForEach parent missing")?;
            let iteration = parent
                .iteration
                .as_mut()
                .ok_or("ForEach continuation missing")?;
            iteration.index = iteration
                .index
                .checked_add(1)
                .ok_or("ForEach index overflow")?;
            let (id, graph, node, ordinal) = (
                parent.id,
                parent.graph_id,
                iteration.evaluation.node.id.clone(),
                iteration.evaluation.ordinal,
            );
            let cursor =
                self.make_debug_cursor(id, graph, &node, ordinal, crate::DebugPhase::CallReturn);
            self.debug_checkpoint(cursor, false)?;
            return Ok(());
        }
        if let Some(evaluation) = frame.return_evaluation {
            let cursor_info = self.frames.last().map(|parent| {
                (
                    parent.id,
                    parent.graph_id,
                    evaluation.node.id.clone(),
                    evaluation.ordinal,
                )
            });
            let parent = self
                .frames
                .last_mut()
                .ok_or("call parent frame is missing")?;
            if evaluation.flow && evaluation.node.kind.is_effect() {
                parent.latest_outputs = values.clone();
                parent.effects.insert(
                    evaluation.node.id.clone(),
                    EffectResult {
                        ordinal: evaluation.ordinal,
                        values,
                    },
                );
                let pin = if matches!(evaluation.node.kind, NodeKind::CallTask { .. }) {
                    "completed"
                } else {
                    "then"
                };
                parent.route(&evaluation.node, pin);
                self.invalidate();
            } else {
                // Preserve the requested pin and all sibling outputs from this one call.
                // finish_evaluation also handles a data-entry root without a waiting parent.
                Self::finish_evaluation(parent, evaluation, values, "then");
            }
            if let Some((id, graph, node, ordinal)) = cursor_info {
                let cursor = self.make_debug_cursor(
                    id,
                    graph,
                    &node,
                    ordinal,
                    crate::DebugPhase::CallReturn,
                );
                self.debug_checkpoint(cursor, false)?;
            }
        } else {
            self.state = InvocationState::Completed(output);
        }
        Ok(())
    }
    /// Invocation-private cumulative reservation only; shared prepared indexes
    /// are separately charged once by Runtime and never reset this budget.
    pub fn retained_bytes(&self) -> usize {
        self.limits
            .retained_bytes
            .saturating_sub(self.budget.remaining_bytes())
    }
    pub(super) fn host_parameter_error(&self, error: String, node: Option<&Node>, direction: &str) -> String {
        if !error.starts_with("host object handle has the wrong declared category") {
            return error;
        }
        let Some(node) = node else {
            return error;
        };
        let operation = match node.kind {
            NodeKind::HostQuery { operation, .. }
            | NodeKind::HostCommand { operation, .. }
            | NodeKind::HostTask { operation, .. } => operation,
            _ => return error,
        };
        let mut message = format!(
            "{error}; operation={}; direction={direction}; runtime_node={}",
            operation.identifier(),
            node.id,
        );
        if let Some(author_node) = self.last_source.as_ref().and_then(|source| source.node) {
            message.push_str(&format!("; author_node={author_node}"));
        }
        message
    }
    pub fn steps_used(&self) -> u64 {
        self.limits
            .steps
            .saturating_sub(self.budget.remaining_steps() as u64)
    }
}
