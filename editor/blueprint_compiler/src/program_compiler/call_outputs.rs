//! Check reads in a single invocation. Ordinary variables already have a
//! default. Results of impure calls become available only after the call.
use super::{Graph, NodeKind, ProgramCompileError, error};
use blueprint::{
    FlowControl,
    graph::{implicit_exits_before, literal_loop_nonempty},
};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Work(usize);

impl Work {
    fn spend(&mut self, units: usize) -> Result<(), ProgramCompileError> {
        // Same aggregate bound as the library capture path analysis.
        self.0 = self
            .0
            .checked_add(units)
            .filter(|&n| n <= 8_000_000)
            .ok_or_else(|| error("蓝图函数返回值的执行路径检查超出工作量上限"))?;
        Ok(())
    }
}

/// Follow paths up to the first visit of the producer. A later visit cannot
/// make an already published result unavailable in this invocation. The pure
/// dependency walk stops at other effects, whose inputs are read on their own
/// execution paths. Neither walk expands loops or enumerates branch histories.
pub(super) fn read_before_call(
    graph: &Graph,
    entry: &str,
    call: &str,
    connected: bool,
    work: &mut Work,
) -> Result<bool, ProgramCompileError> {
    let mut pending = vec![(entry, false)];
    let mut visited = BTreeSet::new();
    let mut pure = BTreeSet::new();
    let mut data = Vec::new();
    let mut exits = None;
    while let Some((id, deferred)) = pending.pop() {
        if !visited.insert((id, deferred)) {
            continue;
        }
        let node = &graph.nodes[id];
        work.spend(1 + node.execution_outputs.len())?;
        data.push(node);
        while let Some(read) = data.pop() {
            work.spend(1 + read.inputs.len())?;
            for (source, _) in read.inputs.values() {
                if source == call {
                    return Ok(true);
                }
                let input = &graph.nodes[source];
                if !input.kind.is_effect() && pure.insert(source) {
                    data.push(input);
                }
            }
        }
        if id == call {
            continue;
        }
        // A deferred Delay can resume after a different branch publishes the
        // value. The VM checks the actual timer order. Still reject an entirely
        // disconnected producer, even downstream of such a timer.
        if connected && deferred && matches!(node.kind, NodeKind::Delay) {
            continue;
        }
        let ordinary = |pin: &str| {
            node.execution_outputs
                .get(pin)
                .filter(|_| !node.execution_input_pins.contains_key(pin))
        };
        let mut falls_through =
            |target: &str, work: &mut Work| -> Result<bool, ProgramCompileError> {
                if exits.is_none() {
                    work.spend(graph.nodes.len())?;
                    for item in graph.nodes.values() {
                        work.spend(item.execution_outputs.len() + item.outputs.len())?;
                    }
                    exits = Some(implicit_exits_before(graph, call));
                }
                Ok(exits.as_ref().unwrap().contains(target))
            };
        match &node.kind {
            NodeKind::FlowControl(FlowControl::Sequence { outputs }) => {
                work.spend(outputs.len())?;
                for (index, pin) in outputs.iter().enumerate() {
                    let Some(target) = ordinary(pin) else {
                        continue;
                    };
                    let later = index + 1 < outputs.len();
                    pending.push((target.as_str(), deferred || later));
                    if later && !falls_through(target, work)? {
                        break;
                    }
                }
            }
            NodeKind::FlowControl(
                FlowControl::ForLoop | FlowControl::ForLoopWithBreak | FlowControl::WhileLoop,
            ) => {
                let nonempty = literal_loop_nonempty(graph, node);
                if nonempty != Some(false)
                    && let Some(body) = ordinary("loop_body")
                {
                    pending.push((body.as_str(), true));
                    if nonempty == Some(true) && !falls_through(body, work)? {
                        continue;
                    }
                }
                if let Some(next) = ordinary("completed") {
                    pending.push((next.as_str(), deferred));
                }
            }
            _ => {
                for (pin, target) in &node.execution_outputs {
                    if !node.execution_input_pins.contains_key(pin) {
                        pending.push((target.as_str(), deferred));
                    }
                }
            }
        }
    }
    Ok(false)
}
