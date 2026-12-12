//! 带返回值的入口必须在结束前经过 Return。序列的一条支路结束后还会执行下一条支路。
use crate::{FlowControl, Graph, Node, NodeKind, Value};
use std::collections::{BTreeMap, BTreeSet};

enum Fallthrough<'a> {
    Never,
    Always,
    OneOf(Vec<&'a str>),
    AllOf(Vec<&'a str>),
}

fn routes(kind: &NodeKind) -> Fallthrough<'_> {
    use Fallthrough::*;
    match kind {
        NodeKind::Return { .. } => Never,
        NodeKind::Branch => OneOf(vec!["true", "false"]),
        NodeKind::FlowControl(flow) => match flow {
            FlowControl::SwitchOnInt {
                has_default: true,
                cases,
                ..
            } => OneOf(
                cases
                    .iter()
                    .map(String::as_str)
                    .chain(["default"])
                    .collect(),
            ),
            FlowControl::SwitchOnString {
                has_default: true,
                cases,
                ..
            } => OneOf(
                cases
                    .iter()
                    .map(|(role, _)| role.as_str())
                    .chain(["default"])
                    .collect(),
            ),
            FlowControl::Sequence { outputs } => {
                AllOf(outputs.iter().map(String::as_str).collect())
            }
            FlowControl::FlipFlop => OneOf(vec!["a", "b"]),
            // 循环体可能执行零次，只有完成路径能保证提供返回值。
            FlowControl::ForLoop | FlowControl::ForLoopWithBreak | FlowControl::WhileLoop => {
                OneOf(vec!["completed"])
            }
            // 开关可能未匹配，其他节点也可能因内部状态而停止。
            FlowControl::SwitchOnInt { .. }
            | FlowControl::SwitchOnString { .. }
            | FlowControl::MultiGate { .. }
            | FlowControl::DoN
            | FlowControl::DoOnce
            | FlowControl::Gate => Always,
        },
        _ => {
            let pins: Vec<_> = ["then", "completed", "failed"]
                .into_iter()
                .filter(|pin| kind.has_execution_output(pin))
                .collect();
            if pins.is_empty() { Always } else { OneOf(pins) }
        }
    }
}

/// 从能自然结束的叶子逆推，环和共享后继都只按实际连线计算，不展开执行路径。
pub fn nodes_with_implicit_exit(graph: &Graph) -> BTreeSet<&str> {
    implicit_exits(graph, |node| routes(&node.kind))
}

/// A literal inclusive range is the only ForLoop for which a nonempty first
/// pass can be proven without evaluating user data. Dynamic bounds may be empty.
pub fn literal_loop_nonempty(graph: &Graph, node: &Node) -> Option<bool> {
    let integer = |key: &str| {
        let (source, _) = node.inputs.get(key)?;
        match graph.nodes.get(source)?.kind {
            NodeKind::Const {
                value: Value::Int(n),
            } => Some(n),
            _ => None,
        }
    };
    Some(integer("first_index")? <= integer("last_index")?)
}

/// Determine which paths can hand control back to a surrounding Sequence
/// without first visiting `stop`. A pending Delay hands control back immediately.
pub fn implicit_exits_before<'a>(graph: &'a Graph, stop: &str) -> BTreeSet<&'a str> {
    implicit_exits(graph, |node| {
        if node.id == stop {
            return Fallthrough::Never;
        }
        match &node.kind {
            NodeKind::Delay => Fallthrough::Always,
            NodeKind::FlowControl(FlowControl::ForLoop | FlowControl::ForLoopWithBreak)
                if literal_loop_nonempty(graph, node) == Some(true) =>
            {
                Fallthrough::AllOf(vec!["loop_body", "completed"])
            }
            _ => routes(&node.kind),
        }
    })
}

fn implicit_exits<'a>(
    graph: &'a Graph,
    rule_for: impl Fn(&'a Node) -> Fallthrough<'a>,
) -> BTreeSet<&'a str> {
    let mut waiting = BTreeMap::new();
    let mut parents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut queue = Vec::new();
    for (id, node) in &graph.nodes {
        let rule = rule_for(node);
        let sequence = matches!(rule, Fallthrough::AllOf(_));
        let pins = match rule {
            Fallthrough::Never => continue,
            Fallthrough::Always => {
                queue.push(id.as_str());
                continue;
            }
            Fallthrough::OneOf(pins) | Fallthrough::AllOf(pins) => pins,
        };
        // 普通分支只需一条路径可自然结束；序列必须所有支路都可自然结束。
        let mut required = if sequence { pins.len() } else { 1 };
        for pin in pins {
            if let Some(target) = node.execution_outputs.get(pin)
                && !node.execution_input_pins.contains_key(pin)
            {
                parents.entry(target.as_str()).or_default().push(id.as_str());
            } else {
                // Reset、Open 和 Break 等输入的当前路径在更新状态后结束。
                required = required.saturating_sub(1);
            }
        }
        if required == 0 {
            queue.push(id.as_str());
        } else {
            waiting.insert(id.as_str(), required);
        }
    }
    let mut result = BTreeSet::new();
    while let Some(id) = queue.pop() {
        result.insert(id);
        for &parent in parents.get(id).into_iter().flatten() {
            if let Some(count) = waiting.get_mut(parent)
                && *count != 0
            {
                *count -= 1;
                if *count == 0 {
                    queue.push(parent);
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Node;

    #[test]
    fn sequence_can_fall_through_only_if_every_output_can_finish_without_returning() {
        let mut graph = Graph::new();
        graph.add_node(Node::new(
            "seq",
            NodeKind::FlowControl(FlowControl::Sequence {
                outputs: vec!["out_0".into(), "out_1".into()],
            }),
        ));
        graph.add_node(Node::new("gate", NodeKind::FlowControl(FlowControl::Gate)));
        graph.add_node(Node::new("branch", NodeKind::Branch));
        graph.add_node(Node::new(
            "return",
            NodeKind::Return {
                outputs: Default::default(),
            },
        ));
        graph
            .connect_execution_pin("seq", "out_0", "gate", "open")
            .unwrap();
        graph.connect_execution("seq", "out_1", "branch").unwrap();
        graph.connect_execution("branch", "true", "return").unwrap();
        assert!(nodes_with_implicit_exit(&graph).contains("seq"));
        graph.connect_execution("branch", "false", "return").unwrap();
        assert!(!nodes_with_implicit_exit(&graph).contains("seq"));
    }
}
