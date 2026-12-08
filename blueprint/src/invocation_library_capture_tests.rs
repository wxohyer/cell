//! Checked capture mode and actual VM visits, including forged compiled payloads.
use super::*;
use blueprint_definition::{LibraryErrorMode, library_error_port_id};

fn error_port(key: &str) -> String {
    library_error_port_id(key).unwrap().to_string()
}
fn capture_call() -> Arc<CompiledLibraryCall> {
    Arc::new(
        (*binding(CallableEffect::Compute, CallableKind::Task))
            .clone()
            .with_error_mode(LibraryErrorMode::CaptureBusiness)
            .unwrap(),
    )
}
fn capture_fixture() -> (CompiledProgram, EntryKey, PortId, Arc<CompiledLibraryCall>) {
    let call = capture_call();
    let (mut p, key, result) = fixture(call.clone());
    let graph = Arc::make_mut(p.graphs.get_mut(&p.entries[&key].graph).unwrap());
    graph.add_node(Node::new("failure", NodeKind::ConsoleLog { prefix: None }));
    graph
        .connect("call", &error_port("code"), "failure", "in")
        .unwrap();
    constant(graph, "fallback", Value::Int(-1));
    graph.add_node(Node::new(
        "failure_return",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Int)]),
        },
    ));
    graph
        .connect("fallback", "out", "failure_return", &result.to_string())
        .unwrap();
    graph
        .connect_execution("call", "failed", "failure")
        .unwrap();
    graph
        .connect_execution("failure", "then", "failure_return")
        .unwrap();
    (p, key, result, call)
}
fn success_values(call: &CompiledLibraryCall, first: i64, second: i64) -> HostValues {
    call.outputs()
        .iter()
        .map(|(id, field)| {
            (
                id.to_string(),
                Value::Int(if field.key == "first" { first } else { second }),
            )
        })
        .collect()
}
fn business(field: Option<&str>) -> LibraryCallError {
    let mut error = LibraryCallError::new(
        LibraryCallErrorKind::Business,
        "test.library.rejected",
        "input was rejected",
    );
    error.field = field.map(str::to_owned);
    error
}
fn ticket(vm: &mut ProgramInvocation, host: &mut LibraryHost) -> HostTaskHandle {
    let InvocationState::Suspended(Suspension::HostTask { ticket }) = complete(vm, host, 1) else {
        panic!("capture did not await a real host ticket: {:?}", vm.state())
    };
    ticket
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_mode_checked_and_success_abi_does_not_grow() {
    let plain = binding(CallableEffect::Compute, CallableKind::Task);
    let captured = (*plain)
        .clone()
        .with_error_mode(LibraryErrorMode::CaptureBusiness)
        .unwrap();
    assert_eq!(plain.error_mode(), LibraryErrorMode::Propagate);
    assert_eq!(captured.spec(), plain.spec());
    assert_eq!(captured.outputs(), plain.outputs());
    assert_eq!(captured.output_types(), plain.output_types());
    assert_eq!(captured.error_output_types().len(), 3);
    for key in ["code", "message", "field"] {
        assert_eq!(
            captured.error_output_types()[&error_port(key)],
            ValueType::Str
        );
        assert!(!captured.output_types().contains_key(&error_port(key)));
    }
    for (effect, kind) in [
        (CallableEffect::Compute, CallableKind::Function),
        (CallableEffect::Write, CallableKind::Task),
        (CallableEffect::Query, CallableKind::Task),
    ] {
        assert!(
            (*binding(effect, kind))
                .clone()
                .with_error_mode(LibraryErrorMode::CaptureBusiness)
                .is_err()
        );
    }
    assert!(
        string_binding(false)
            .with_error_mode(LibraryErrorMode::CaptureBusiness)
            .is_err()
    );
    assert!(
        !Node::new("plain", NodeKind::LibraryTask { call: plain })
            .kind
            .has_execution_output("failed")
    );
    assert!(
        Node::new(
            "captured",
            NodeKind::LibraryTask {
                call: Arc::new(captured)
            }
        )
        .kind
        .has_execution_output("failed")
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_success_business_success_visits_replace_complete_output_sets() {
    let (mut p, key, _, call) = capture_fixture();
    p.entries.get_mut(&key).unwrap().outputs.clear();
    let graph = Arc::make_mut(p.graphs.get_mut(&p.entries[&key].graph).unwrap());
    graph.add_node(Node::new("success", NodeKind::ConsoleLog { prefix: None }));
    graph.connect("sum", "sum", "success", "in").unwrap();
    graph
        .connect_execution("call", "completed", "success")
        .unwrap();
    graph.connect_execution("success", "then", "call").unwrap();
    graph.connect_execution("failure", "then", "call").unwrap();
    let mut invocation = vm(p, key);
    let mut host = LibraryHost::default();
    for index in 0..4 {
        let ticket = ticket(&mut invocation, &mut host);
        assert_eq!(host.tasks, index + 1);
        assert!(
            !invocation
                .frames
                .last()
                .unwrap()
                .effects
                .contains_key("call"),
            "new visit must retire old outputs before waiting"
        );
        assert!(
            !invocation
                .frames
                .last()
                .unwrap()
                .cache
                .keys()
                .any(|(node, _)| node == "sum")
        );
        let result = if index % 2 == 0 {
            Ok(success_values(&call, 6 + index as i64, 10))
        } else {
            Err(business((index == 1).then_some("input")))
        };
        invocation
            .resume(ResumePayload::LibraryTask { ticket, result })
            .unwrap();
        assert!(invocation.library_error().is_none());
        let frame = invocation.frames.last().unwrap();
        let values = &frame.effects["call"].values;
        if index % 2 == 0 {
            assert_eq!(values.len(), 2);
            assert_eq!(values, &success_values(&call, 6 + index as i64, 10));
            assert!(
                values
                    .keys()
                    .all(|key| !call.error_output_types().contains_key(key))
            );
            assert_eq!(frame.next.as_deref(), Some("success"));
        } else {
            assert_eq!(values.len(), 3);
            assert_eq!(
                values[&error_port("code")],
                Value::Str("test.library.rejected".into())
            );
            assert_eq!(
                values[&error_port("field")],
                Value::Str(if index == 1 { "input" } else { "" }.into())
            );
            assert!(
                values
                    .keys()
                    .all(|key| !call.output_types().contains_key(key))
            );
            assert_eq!(frame.next.as_deref(), Some("failure"));
        }
    }
    let _ = ticket(&mut invocation, &mut host);
    assert_eq!(host.tasks, 5, "only explicit loop visits create new calls");
    assert!(
        invocation
            .frames
            .last()
            .unwrap()
            .effects
            .contains_key("success")
    );
    assert!(
        invocation
            .frames
            .last()
            .unwrap()
            .effects
            .contains_key("failure")
    );
    invocation.cancel(&mut host);
    assert_eq!(host.cancelled, 1);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_multi_output_success_and_business_paths_are_real_flow() {
    for fail in [false, true] {
        let (p, key, result, call) = capture_fixture();
        let mut invocation = vm(p, key);
        let mut host = LibraryHost::default();
        let ticket = ticket(&mut invocation, &mut host);
        invocation
            .resume(ResumePayload::LibraryTask {
                ticket,
                result: if fail {
                    Err(business(None))
                } else {
                    Ok(success_values(&call, 6, 10))
                },
            })
            .unwrap();
        assert_eq!(
            complete(&mut invocation, &mut host, 1),
            InvocationState::Completed(BTreeMap::from([(
                result,
                Value::Int(if fail { -1 } else { 16 })
            )]))
        );
        assert!(invocation.library_error().is_none());
        assert_eq!(host.tasks, 1);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_system_and_undeclared_business_errors_cannot_be_captured() {
    for kind in [
        LibraryCallErrorKind::Permission,
        LibraryCallErrorKind::Budget,
        LibraryCallErrorKind::Trap,
        LibraryCallErrorKind::Timeout,
        LibraryCallErrorKind::Cancelled,
        LibraryCallErrorKind::Input,
        LibraryCallErrorKind::Output,
        LibraryCallErrorKind::Protocol,
        LibraryCallErrorKind::Unavailable,
    ] {
        let (p, key, _, _) = capture_fixture();
        let mut invocation = vm(p, key);
        let mut host = LibraryHost::default();
        let ticket = ticket(&mut invocation, &mut host);
        assert!(
            invocation
                .resume(ResumePayload::LibraryTask {
                    ticket,
                    result: Err(LibraryCallError::new(
                        kind,
                        "cell.library.system",
                        "system failure"
                    )),
                })
                .is_err()
        );
        assert_eq!(invocation.library_error().unwrap().kind, kind);
        assert!(invocation.library_error().unwrap().reference.is_some());
        assert!(
            !invocation
                .frames
                .last()
                .unwrap()
                .effects
                .contains_key("call")
        );
        assert_eq!(host.tasks, 1);
    }
    for unknown_field in [false, true] {
        let (p, key, _, _) = capture_fixture();
        let mut invocation = vm(p, key);
        let mut host = LibraryHost::default();
        let ticket = ticket(&mut invocation, &mut host);
        let mut error = business(None);
        if unknown_field {
            error.field = Some("undeclared".into())
        } else {
            error.code = "test.library.unknown".into()
        }
        assert!(
            invocation
                .resume(ResumePayload::LibraryTask {
                    ticket,
                    result: Err(error)
                })
                .is_err()
        );
        assert_eq!(
            invocation.library_error().unwrap().kind,
            LibraryCallErrorKind::Protocol
        );
        assert_eq!(
            invocation.library_error().unwrap().code,
            "cell.library.undeclared_error"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_capture_single_value_budget_fails_before_publishing_error_outputs() {
    let (p, key, _, call) = capture_fixture();
    let mut invocation = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        ExecutionLimits {
            value_bytes: 1024,
            ..Default::default()
        },
    )
    .unwrap();
    let mut host = LibraryHost::default();
    let ticket = ticket(&mut invocation, &mut host);
    let mut rejected = business(None);
    rejected.message = "🙂".repeat(512);
    let error = invocation
        .resume(ResumePayload::LibraryTask {
            ticket,
            result: Err(rejected),
        })
        .unwrap_err();
    assert!(error.contains("budget"), "{error}");
    let structured = invocation.library_error().unwrap();
    assert_eq!(structured.kind, LibraryCallErrorKind::Budget);
    assert_eq!(structured.reference.as_ref(), Some(call.reference()));
    assert!(structured.source.as_ref().unwrap().node.is_some());
    assert!(
        !invocation
            .frames
            .last()
            .unwrap()
            .effects
            .contains_key("call")
    );
    assert_eq!(host.tasks, 1);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_capture_early_and_late_retained_budget_rejections_keep_actual_attribution() {
    let (p, key, _, call) = capture_fixture();
    let mut calibration = vm(p.clone(), key);
    let mut host = LibraryHost::default();
    let first_ticket = ticket(&mut calibration, &mut host);
    let before = calibration.retained_bytes();
    let error = || {
        let mut error = business(None);
        error.message = "bounded transport text ".repeat(170);
        error
    };
    calibration
        .resume(ResumePayload::LibraryTask {
            ticket: first_ticket,
            result: Err(error()),
        })
        .unwrap();
    let resume_cost = calibration.retained_bytes() - before;
    assert!(resume_cost > 1);
    // The successful boundary's measured public reservation provides two real
    // limits: refusal before construction, and one byte short of final commit.
    // No private budget counter is reset or pre-consumed to manufacture failure.
    for remaining in [1, resume_cost - 1] {
        let mut invocation = ProgramInvocation::new(
            Arc::new(p.clone()),
            key,
            scope(),
            Default::default(),
            ExecutionLimits {
                retained_bytes: before + remaining,
                ..Default::default()
            },
        )
        .unwrap();
        let mut host = LibraryHost::default();
        let next_ticket = ticket(&mut invocation, &mut host);
        assert_eq!(invocation.retained_bytes(), before);
        assert!(
            invocation
                .resume(ResumePayload::LibraryTask {
                    ticket: next_ticket,
                    result: Err(error())
                })
                .is_err()
        );
        let structured = invocation.library_error().unwrap();
        assert_eq!(structured.kind, LibraryCallErrorKind::Budget);
        assert_eq!(structured.reference.as_ref(), Some(call.reference()));
        assert!(structured.source.as_ref().unwrap().node.is_some());
        assert!(
            !invocation
                .frames
                .last()
                .unwrap()
                .effects
                .contains_key("call")
        );
        assert_eq!(host.tasks, 1);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_forged_branch_merge_entry_bypass_and_old_loop_result_are_rejected() {
    for mode in 0..4 {
        let (mut p, key, _, call) = capture_fixture();
        let gid = p.entries[&key].graph;
        let graph = Arc::make_mut(p.graphs.get_mut(&gid).unwrap());
        match mode {
            0 => {
                graph
                    .nodes
                    .get_mut("failure")
                    .unwrap()
                    .inputs
                    .insert("in".into(), ("sum".into(), "sum".into()));
            }
            1 => {
                graph
                    .connect_execution("failure", "then", "return")
                    .unwrap();
            }
            2 => {
                graph.add_node(Node::new("other", NodeKind::BeginPlay));
                graph.connect_execution("other", "then", "return").unwrap();
                let mut entry = p.entries[&key].clone();
                entry.node = "other".into();
                p.entries.insert(
                    EntryKey::Handler(cell_id::SystemIdGenerator.generate()),
                    entry,
                );
            }
            _ => {
                graph.connect_execution("failure", "then", "call").unwrap();
                graph.connect_execution("call", "failed", "return").unwrap();
            }
        }
        assert!(
            p.validate_library_error_branches().is_err(),
            "unsafe mode={mode}"
        );
        assert!(p.validate().is_err());
        assert!(PreparedProgram::prepare(Arc::new(p)).is_err());
        assert_eq!(call.error_mode(), LibraryErrorMode::CaptureBusiness);
    }
}

fn string_binding(declared_errors: bool) -> CompiledLibraryCall {
    let base = binding(CallableEffect::Compute, CallableKind::Task);
    let mut spec = base.spec().clone();
    spec.outputs.truncate(1);
    spec.outputs[0].value_type = ScalarType::String;
    if !declared_errors {
        spec.errors.clear();
    }
    let reference = base.reference().clone();
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: reference.identity.library.id.clone(),
        namespace: reference.identity.library.namespace,
        version: reference.identity.library.version.clone(),
        name: "String task".into(),
        description: String::new(),
        types: vec![],
        functions: vec![spec],
    };
    CompiledLibraryCall::new(
        reference.clone(),
        &library,
        &reference.identity.contract_digest,
        Default::default(),
    )
    .unwrap()
}
fn string_capture() -> Arc<CompiledLibraryCall> {
    Arc::new(
        string_binding(true)
            .with_error_mode(LibraryErrorMode::CaptureBusiness)
            .unwrap(),
    )
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_single_string_task_error_cannot_be_an_implicit_success_return() {
    let call = string_capture();
    let success = *call.outputs().keys().next().unwrap();
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "call",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    constant(&mut graph, "input", Value::Int(5));
    graph
        .connect("input", "out", "call", &port(&call, "input"))
        .unwrap();
    let (mut p, handler) = program(
        graph,
        "call",
        vec![EntryPort {
            id: success,
            name: success.to_string(),
            ty: ValueType::Str,
        }],
    );
    let entry = p.entries.remove(&handler).unwrap();
    let task = EntryKey::Task(cell_id::SystemIdGenerator.generate());
    p.entries.insert(task, entry);
    p.required_library_calls.push(call);
    assert!(
        p.validate_library_error_branches()
            .unwrap_err()
            .contains("explicit Return")
    );
    assert!(
        ProgramInvocation::new(
            Arc::new(p.clone()),
            task,
            scope(),
            Default::default(),
            Default::default()
        )
        .is_err()
    );
    for wrong_schema in [false, true] {
        let mut forged = p.clone();
        let graph = Arc::make_mut(forged.graphs.get_mut(&forged.entries[&task].graph).unwrap());
        let foreign = cell_id::SystemIdGenerator.generate::<PortId>().to_string();
        graph.add_node(Node::new(
            "fake_return",
            NodeKind::Return {
                outputs: if wrong_schema {
                    BTreeMap::from([(foreign.clone(), ValueType::Str)])
                } else {
                    BTreeMap::new()
                },
            },
        ));
        if wrong_schema {
            constant(graph, "unrelated", Value::Str("unrelated".into()));
            graph
                .connect("unrelated", "out", "fake_return", &foreign)
                .unwrap();
        }
        graph
            .connect_execution("call", "completed", "fake_return")
            .unwrap();
        graph
            .connect_execution("call", "failed", "fake_return")
            .unwrap();
        assert!(
            forged
                .validate_library_error_branches()
                .unwrap_err()
                .contains("complete stable entry outputs")
        );
        assert!(PreparedProgram::prepare(Arc::new(forged)).is_err());
    }
    // The identical task with no entry outputs is a legitimate void handler:
    // a captured failure may end it without fabricating a successful data value.
    p.entries.get_mut(&task).unwrap().outputs.clear();
    let mut invocation = vm(p, task);
    let mut host = LibraryHost::default();
    let ticket = ticket(&mut invocation, &mut host);
    invocation
        .resume(ResumePayload::LibraryTask {
            ticket,
            result: Err(business(None)),
        })
        .unwrap();
    assert_eq!(
        complete(&mut invocation, &mut host, 1),
        InvocationState::Completed(BTreeMap::new())
    );
    assert!(invocation.library_error().is_none());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_complete_explicit_string_returns_allow_deliberate_branch_fallback() {
    for fail in [false, true] {
        let call = string_capture();
        let output = *call.outputs().keys().next().unwrap();
        let mut graph = Graph::new();
        graph.add_node(Node::new(
            "call",
            NodeKind::LibraryTask { call: call.clone() },
        ));
        constant(&mut graph, "input", Value::Int(5));
        graph
            .connect("input", "out", "call", &port(&call, "input"))
            .unwrap();
        for node in ["success", "failure"] {
            graph.add_node(Node::new(
                node,
                NodeKind::Return {
                    outputs: BTreeMap::from([(output.to_string(), ValueType::Str)]),
                },
            ));
        }
        graph
            .connect("call", &output.to_string(), "success", &output.to_string())
            .unwrap();
        graph
            .connect("call", &error_port("code"), "failure", &output.to_string())
            .unwrap();
        graph
            .connect_execution("call", "completed", "success")
            .unwrap();
        graph
            .connect_execution("call", "failed", "failure")
            .unwrap();
        let (mut p, key) = program(
            graph,
            "call",
            vec![EntryPort {
                id: output,
                name: "text".into(),
                ty: ValueType::Str,
            }],
        );
        p.required_library_calls.push(call);
        let mut invocation = vm(p, key);
        let mut host = LibraryHost::default();
        let ticket = ticket(&mut invocation, &mut host);
        invocation
            .resume(ResumePayload::LibraryTask {
                ticket,
                result: if fail {
                    Err(business(None))
                } else {
                    Ok(BTreeMap::from([(
                        output.to_string(),
                        Value::Str("fresh success".into()),
                    )]))
                },
            })
            .unwrap();
        assert_eq!(
            complete(&mut invocation, &mut host, 1),
            InvocationState::Completed(BTreeMap::from([(
                output,
                Value::Str(
                    if fail {
                        "test.library.rejected"
                    } else {
                        "fresh success"
                    }
                    .into()
                )
            ),]))
        );
        assert!(invocation.library_error().is_none());
        assert_eq!(host.tasks, 1);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6a_legacy_nested_wrong_kind_and_implicit_return_cannot_bypass_capture_gate() {
    for wrong_kind in [false, true] {
        let call = string_capture();
        let success = port(&call, "first");
        let mut child = Graph::new();
        child.add_node(Node::new(
            "call",
            if wrong_kind {
                NodeKind::LibraryFunction { call: call.clone() }
            } else {
                NodeKind::LibraryTask { call: call.clone() }
            },
        ));
        constant(&mut child, "input", Value::Int(5));
        child
            .connect("input", "out", "call", &port(&call, "input"))
            .unwrap();
        let mut outer = Graph::new();
        outer.add_node(Node::new(
            "nested",
            NodeKind::SubGraph {
                graph: Arc::new(child),
                entry: "call".into(),
                output_pin: success,
                output_ty: ValueType::Str,
                input_map: HashMap::new(),
            },
        ));
        let result = cell_id::SystemIdGenerator.generate();
        let (mut p, _) = program(
            outer,
            "nested",
            vec![EntryPort {
                id: result,
                name: "out".into(),
                ty: ValueType::Str,
            }],
        );
        p.required_library_calls.push(call);
        assert!(
            p.validate_library_error_branches().is_err(),
            "wrong_kind={wrong_kind}"
        );
        assert!(PreparedProgram::prepare(Arc::new(p)).is_err());
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn captured_entry_checks_the_sequence_and_loop_continuation_before_implicit_return() {
    let (mut p, key, _, _) = capture_fixture();
    let gid = p.entries[&key].graph;
    let graph = Arc::make_mut(p.graphs.get_mut(&gid).unwrap());
    graph.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(crate::FlowControl::Sequence {
            outputs: vec!["out_0".into(), "out_1".into()],
        }),
    ));
    graph.add_node(Node::new(
        "loop",
        NodeKind::FlowControl(crate::FlowControl::ForLoop),
    ));
    graph
        .connect_execution("call", "completed", "seq")
        .unwrap();
    graph.connect_execution("seq", "out_1", "loop").unwrap();
    graph.connect_execution("loop", "completed", "return").unwrap();
    p.validate_library_error_branches().unwrap();

    // 无默认出口的 Switch 可在未匹配时结束，此路径必须有后续的显式返回。
    let graph = Arc::make_mut(p.graphs.get_mut(&gid).unwrap());
    graph.add_node(Node::new(
        "switch",
        NodeKind::FlowControl(crate::FlowControl::SwitchOnInt {
            start_index: 0,
            has_default: false,
            cases: vec!["case_0".into()],
        }),
    ));
    graph.connect_execution("loop", "completed", "switch").unwrap();
    graph.connect_execution("switch", "case_0", "return").unwrap();
    assert!(
        p.validate_library_error_branches()
            .unwrap_err()
            .contains("explicit Return")
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn a_later_sequence_arm_cannot_borrow_success_after_an_earlier_arm_revisits_the_call() {
    let (mut p, key, _, _) = capture_fixture();
    let entry = p.entries.get_mut(&key).unwrap();
    entry.outputs.clear();
    let graph = Arc::make_mut(p.graphs.get_mut(&entry.graph).unwrap());
    graph.add_node(Node::new(
        "seq",
        NodeKind::FlowControl(crate::FlowControl::Sequence {
            outputs: vec!["out_9".into(), "out_0".into()],
        }),
    ));
    graph
        .connect_execution("call", "completed", "seq")
        .unwrap();
    graph.connect_execution("seq", "out_9", "call").unwrap();
    graph.connect_execution("seq", "out_0", "return").unwrap();
    graph
        .nodes
        .get_mut("failure")
        .unwrap()
        .execution_outputs
        .clear();
    assert!(
        p.validate_library_error_branches()
            .unwrap_err()
            .contains("does not dominate")
    );
}
