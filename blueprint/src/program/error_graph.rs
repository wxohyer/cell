//! 库函数错误分支与捕获图静态校验实现。

mod continuations;

use super::*;

fn capture_validation_work(work: &mut usize, count: usize) -> Result<(), String> {
    *work = work
        .checked_add(count)
        .filter(|n| *n <= 8_000_000)
        .ok_or("library capture validation exceeds work budget")?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum CaptureReturnSchema<'a> {
    Entry(&'a [EntryPort]),
    Legacy(&'a str, &'a ValueType),
}
impl CaptureReturnSchema<'_> {
    fn port_count(self) -> usize {
        match self {
            Self::Entry(ports) => ports.len(),
            Self::Legacy(..) => 1,
        }
    }
    fn text_bytes(self) -> usize {
        match self {
            Self::Entry(ports) => ports
                .iter()
                .fold(0usize, |n, p| n.saturating_add(p.name.len() + 64)),
            Self::Legacy(pin, _) => pin.len(),
        }
    }
    fn matches(self, outputs: &BTreeMap<String, ValueType>) -> bool {
        match self {
            Self::Entry(ports) => {
                outputs.len() == ports.len()
                    && ports
                        .iter()
                        .all(|port| outputs.get(&port.id.to_string()) == Some(&port.ty))
            }
            Self::Legacy(pin, ty) => outputs.len() == 1 && outputs.get(pin) == Some(ty),
        }
    }
}

pub(super) fn validate_library_error_graph<'a>(
    program: &'a CompiledProgram,
    graph: &'a Graph,
    roots: impl Iterator<Item = (&'a str, CaptureReturnSchema<'a>)> + Clone,
    depth: usize,
    work: &mut usize,
) -> Result<(), String> {
    if depth >= 64 {
        return Err("library capture validation exceeds graph depth".into());
    }
    capture_validation_work(work, graph.nodes.len())?;
    let capture = |node: &crate::Node| {
        matches!(&node.kind,
        crate::NodeKind::LibraryTask { call } | crate::NodeKind::LibraryFunction { call }
            if call.error_mode() == blueprint_definition::LibraryErrorMode::CaptureBusiness)
    };
    let has_capture = graph.nodes.values().any(capture);
    if has_capture {
        let limits = blueprint_definition::DefinitionLimits::default();
        let mut edges = 0usize;
        let mut pins = 0usize;
        let return_ports = roots.clone().fold(0usize, |n, (_, schema)| {
            n.saturating_add(schema.port_count())
        });
        let mut text = roots.clone().fold(0usize, |n, (root, schema)| {
            n.saturating_add(root.len())
                .saturating_add(schema.text_bytes())
        });
        for node in graph.nodes.values() {
            edges = edges
                .saturating_add(node.inputs.len())
                .saturating_add(node.execution_outputs.len());
            text = text.saturating_add(node.id.len());
            pins = pins
                .saturating_add(node.input_types.len())
                .saturating_add(node.output_types.len())
                .saturating_add(node.outputs.len());
            if let crate::NodeKind::FlowControl(flow) = &node.kind {
                let dynamic_outputs = match flow {
                    crate::FlowControl::SwitchOnInt { cases, .. } => cases.len(),
                    crate::FlowControl::SwitchOnString { cases, .. } => cases.len(),
                    crate::FlowControl::Sequence { outputs }
                    | crate::FlowControl::MultiGate { outputs } => outputs.len(),
                    _ => 0,
                };
                pins = pins.saturating_add(dynamic_outputs);
            }
            for pin in node
                .input_types
                .keys()
                .chain(node.output_types.keys())
                .chain(&node.outputs)
            {
                text = text.saturating_add(pin.len());
            }
            for (pin, (source, output)) in &node.inputs {
                text = text
                    .saturating_add(pin.len())
                    .saturating_add(source.len())
                    .saturating_add(output.len());
            }
            for (pin, target) in &node.execution_outputs {
                text = text.saturating_add(pin.len()).saturating_add(target.len());
            }
        }
        // Includes Graph::validate scratch, borrowed indexes, adjacency capacity,
        // and all per-call queues/state arrays. Reserve before constructing them.
        let scratch = graph
            .nodes
            .len()
            .checked_mul(1024)
            .and_then(|n| edges.checked_mul(128).and_then(|e| n.checked_add(e)))
            .and_then(|n| pins.checked_mul(512).and_then(|p| n.checked_add(p)))
            .and_then(|n| {
                roots
                    .clone()
                    .count()
                    .checked_mul(128)
                    .and_then(|r| n.checked_add(r))
            })
            .ok_or("library capture validation scratch overflow")?;
        if graph.nodes.len() > limits.nodes
            || edges > limits.connections
            || pins > limits.ports * 2
            || return_ports > limits.ports
            || text > limits.text_bytes
            || scratch > crate::MAX_PREPARED_SCRATCH_BYTES
        {
            return Err("library capture validation exceeds scratch/graph budget".into());
        }
        graph.validate()?;
        let nodes = graph.nodes.values().collect::<Vec<_>>();
        let index = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect::<HashMap<_, _>>();
        let implicit_exits = if return_ports != 0 {
            capture_validation_work(work, nodes.len() + edges + pins)?;
            Some(crate::graph::nodes_with_implicit_exit(graph))
        } else {
            None
        };
        let mut entry_roots = Vec::with_capacity(roots.clone().count());
        for (root, explicit_return) in roots.clone() {
            if explicit_return.port_count() != 0
                && implicit_exits.as_ref().is_some_and(|ends| ends.contains(root))
            {
                return Err("captured library entry outputs require an explicit Return on every terminal branch".into());
            }
            entry_roots.push((
                *index.get(root).ok_or("capture entry node is absent")?,
                explicit_return,
            ));
        }
        let mut data = vec![Vec::<(usize, &str)>::new(); nodes.len()];
        let mut flow = vec![Vec::<(&str, usize)>::new(); nodes.len()];
        for (i, node) in nodes.iter().enumerate() {
            for (source, output) in node.inputs.values() {
                data[*index
                    .get(source.as_str())
                    .ok_or("capture data source is absent")?]
                .push((i, output.as_str()));
            }
            for (pin, target) in &node.execution_outputs {
                flow[i].push((
                    pin.as_str(),
                    *index
                        .get(target.as_str())
                        .ok_or("capture flow target is absent")?,
                ));
            }
            if let crate::NodeKind::FlowControl(crate::FlowControl::Sequence { outputs }) = &node.kind
            {
                // 后续支路的捕获状态取决于顺序，不能使用 HashMap 的遍历顺序。
                flow[i].clear();
                for pin in outputs {
                    if let Some(target) = node.execution_outputs.get(pin) {
                        flow[i].push((pin.as_str(), index[target.as_str()]));
                    }
                }
            }
            if let crate::NodeKind::LibraryFunction { call }
            | crate::NodeKind::LibraryTask { call } = &node.kind
            {
                if let Some(target) = call.context_target() {
                    if program.required_bindings.get(&target)
                        != Some(&crate::CompiledBindingRequirement::Local {
                            object_kind: call
                                .spec()
                                .host_context
                                .ok_or("bound library context metadata is missing")?
                                .bound_object_kind()
                                .ok_or("expected bound object context")?,
                        })
                    {
                        return Err(
                            "bound library context differs from required local object kind".into(),
                        );
                    }
                }
                if let Some(import) = call.public_context_import() {
                    call.validate_public_signature(
                        program
                            .import_signatures
                            .get(&import)
                            .ok_or("public library import is missing")?,
                    )?;
                }
                let mut outputs = call.output_types();
                outputs.extend(call.error_output_types());
                if !program
                    .required_library_calls
                    .iter()
                    .any(|registered| Arc::ptr_eq(registered, call))
                    || call.is_task() != matches!(node.kind, crate::NodeKind::LibraryTask { .. })
                    || node.input_types.iter().collect::<BTreeMap<_, _>>()
                        != call.input_types().iter().collect::<BTreeMap<_, _>>()
                    || node.output_types.iter().collect::<BTreeMap<_, _>>()
                        != outputs.iter().collect::<BTreeMap<_, _>>()
                    || node.outputs.len() != outputs.len()
                    || node.outputs.iter().any(|pin| !outputs.contains_key(pin))
                    || node
                        .outputs
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != node.outputs.len()
                {
                    return Err("library capture node differs from frozen binding".into());
                }
            }
        }
        let has_continuations = nodes.iter().any(|node| {
            matches!(
                node.kind,
                crate::NodeKind::FlowControl(
                    crate::FlowControl::Sequence { .. }
                    | crate::FlowControl::ForLoop
                    | crate::FlowControl::ForLoopWithBreak
                    | crate::FlowControl::WhileLoop
                )
            )
        });
        let predecessors = has_continuations.then(|| {
            let mut reverse = vec![Vec::new(); nodes.len()];
            for (node, branches) in flow.iter().enumerate() {
                for &(pin, next) in branches {
                    if !nodes[node].execution_input_pins.contains_key(pin) {
                        reverse[next].push(node);
                    }
                }
            }
            reverse
        });
        for (call_index, node) in nodes.iter().enumerate().filter(|(_, node)| capture(node)) {
            let (crate::NodeKind::LibraryTask { call } | crate::NodeKind::LibraryFunction { call }) =
                &node.kind
            else {
                unreachable!()
            };
            let success = call.output_types();
            let errors = call.error_output_types();
            // Pure data propagation ends at an actual effect consumer. Explicit
            // Variable/Local storage retains its existing, separately checked semantics.
            let mut required = vec![0u8; nodes.len()];
            let mut data_queue = Vec::with_capacity(nodes.len() * 2);
            for &(consumer, output) in &data[call_index] {
                let mask = if success.contains_key(output) {
                    1
                } else if errors.contains_key(output) {
                    2
                } else {
                    return Err("capture output is not a declared branch port".into());
                };
                if required[consumer] & mask == 0 {
                    required[consumer] |= mask;
                    if !nodes[consumer].kind.is_effect() {
                        data_queue.push((consumer, mask));
                    }
                }
            }
            while let Some((source, mask)) = data_queue.pop() {
                capture_validation_work(work, 1 + data[source].len())?;
                for &(consumer, _) in &data[source] {
                    let added = mask & !required[consumer];
                    if added != 0 {
                        required[consumer] |= added;
                        if !nodes[consumer].kind.is_effect() {
                            data_queue.push((consumer, added));
                        }
                    }
                }
            }
            // U=1, success=2, failure=4. A new call visit retires its old result;
            // each outgoing edge establishes only the current visit's branch.
            let check_consumer = |i: usize, available: u8| -> Result<(), String> {
                if required[i] & 1 != 0 && available != 2 || required[i] & 2 != 0 && available != 4 {
                    return Err(format!(
                        "library capture branch does not dominate data consumer {}",
                        nodes[i].id
                    ));
                }
                Ok(())
            };
            let invalidation = predecessors
                .as_ref()
                .map(|reverse| {
                    continuations::invalidated_branches(&nodes, &flow, reverse, call_index, work)
                })
                .transpose()?;
            let mut states = vec![0u8; nodes.len()];
            let mut queue = Vec::with_capacity(nodes.len() * 3);
            for &(root, return_schema) in &entry_roots {
                capture_validation_work(work, nodes.len())?;
                states.fill(0);
                queue.clear();
                states[root] = 1;
                queue.push((root, 1));
                while let Some((i, state)) = queue.pop() {
                    capture_validation_work(work, 1 + flow[i].len())?;
                    let while_repeats_call = invalidation.as_ref().is_some_and(|v| v.while_condition[i]);
                    let available = if i == call_index || while_repeats_call { 1 } else { state };
                    check_consumer(i, available)?;
                    // An empty or wrong-schema Return is not proof: VM legacy
                    // return fallbacks could otherwise publish old error text.
                    if return_schema.port_count() != 0
                        && let crate::NodeKind::Return { outputs } = &nodes[i].kind
                    {
                        capture_validation_work(work, return_schema.port_count())?;
                        if !return_schema.matches(outputs) {
                            return Err("captured library Return differs from complete stable entry outputs".into());
                        }
                    }
                    for (edge, &(pin, next)) in flow[i].iter().enumerate() {
                        let next_state = if i == call_index {
                            match pin {
                                "completed" if call.is_task() => 2,
                                "then" if !call.is_task() => 2,
                                "failed" => 4,
                                _ => return Err("capture has a foreign branch".into()),
                            }
                        } else if invalidation.as_ref().is_some_and(|v| v.outgoing[i][edge]) {
                            1
                        } else {
                            state
                        };
                        // 命名控制入口能读取目标的数据输入，但会在更新状态后结束当前路径。
                        if nodes[i].execution_input_pins.contains_key(pin) {
                            check_consumer(next, next_state)?;
                        } else if states[next] & next_state == 0 {
                            states[next] |= next_state;
                            queue.push((next, next_state));
                        }
                    }
                }
            }
        }
    }
    // Legacy embedded graph entries are executable roots too. They cannot bypass
    // the same branch protection merely by living outside program.graphs.
    for node in graph.nodes.values() {
        if let crate::NodeKind::SubGraph {
            graph,
            entry,
            output_pin,
            output_ty,
            ..
        } = &node.kind
        {
            validate_library_error_graph(
                program,
                graph,
                std::iter::once((
                    entry.as_str(),
                    CaptureReturnSchema::Legacy(output_pin, output_ty),
                )),
                depth + 1,
                work,
            )?;
        }
    }
    Ok(())
}
