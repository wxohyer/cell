//! 序列后续支路和循环下一轮可能观察到同一函数库调用的新一轮结果。
use super::capture_validation_work;
use crate::{FlowControl, Node, NodeKind};

pub(super) struct InvalidatedBranches {
    pub outgoing: Vec<Vec<bool>>,
    pub while_condition: Vec<bool>,
}

pub(super) fn invalidated_branches(
    nodes: &[&Node],
    flow: &[Vec<(&str, usize)>],
    predecessors: &[Vec<usize>],
    call: usize,
    work: &mut usize,
) -> Result<InvalidatedBranches, String> {
    // 求哪些执行路径会再次运行正在验证的调用。
    let mut reaches_call = vec![false; nodes.len()];
    let mut queue = vec![call];
    reaches_call[call] = true;
    while let Some(node) = queue.pop() {
        capture_validation_work(work, 1 + predecessors[node].len())?;
        for &parent in &predecessors[node] {
            if !reaches_call[parent] {
                reaches_call[parent] = true;
                queue.push(parent);
            }
        }
    }

    let mut delayed = vec![false; nodes.len()];
    let mut while_condition = vec![false; nodes.len()];
    let mut outgoing = Vec::with_capacity(nodes.len());
    for (i, branches) in flow.iter().enumerate() {
        capture_validation_work(work, 1 + branches.len())?;
        let can_invoke = |pin: &str, next: usize| {
            !nodes[i].execution_input_pins.contains_key(pin) && reaches_call[next]
        };
        let count = branches.iter().filter(|(pin, next)| can_invoke(pin, *next)).count();
        let mut invalidate = vec![false; branches.len()];
        match &nodes[i].kind {
            NodeKind::FlowControl(FlowControl::Sequence { .. }) if count != 0 => {
                let mut earlier_call = false;
                for (index, &(pin, next)) in branches.iter().enumerate() {
                    invalidate[index] = earlier_call;
                    if nodes[i].execution_input_pins.contains_key(pin) {
                        continue;
                    }
                    earlier_call |= reaches_call[next];
                    // 其它支路的调用也可能发生在当前支路的 Delay 恢复之前。
                    if count > usize::from(reaches_call[next]) && !delayed[next] {
                        delayed[next] = true;
                        queue.push(next);
                    }
                }
            }
            NodeKind::FlowControl(
                flow @ (FlowControl::ForLoop | FlowControl::ForLoopWithBreak | FlowControl::WhileLoop),
            ) if count != 0 => {
                let body_calls = branches
                    .iter()
                    .any(|(pin, next)| *pin == "loop_body" && can_invoke(pin, *next));
                invalidate.fill(body_calls);
                while_condition[i] = body_calls && matches!(flow, FlowControl::WhileLoop);
                for &(pin, next) in branches {
                    if !nodes[i].execution_input_pins.contains_key(pin)
                        && (body_calls || pin == "loop_body")
                        && !delayed[next]
                    {
                        delayed[next] = true;
                        queue.push(next);
                    }
                }
            }
            _ => {}
        }
        outgoing.push(invalidate);
    }
    while let Some(node) = queue.pop() {
        capture_validation_work(work, 1 + flow[node].len())?;
        if matches!(nodes[node].kind, NodeKind::Delay) {
            outgoing[node].fill(true);
        }
        for &(pin, next) in &flow[node] {
            if !nodes[node].execution_input_pins.contains_key(pin) && !delayed[next] {
                delayed[next] = true;
                queue.push(next);
            }
        }
    }
    Ok(InvalidatedBranches {
        outgoing,
        while_condition,
    })
}
