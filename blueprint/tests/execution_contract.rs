use blueprint::{
    ExecutionContext, Executor, FlowExecution, Graph, Node, NodeKind, Value, ValueType,
};
use std::time::Duration;

#[test]
fn cyclic_and_deep_data_graphs_fail_without_aborting() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("a", NodeKind::Add));
    graph.add_node(Node::new("b", NodeKind::Add));
    graph.connect("a", "sum", "b", "lhs").unwrap();
    graph.connect("b", "sum", "a", "lhs").unwrap();
    assert!(graph.validate().unwrap_err().contains("cycle"));
    let mut context = ExecutionContext::new();
    assert!(
        Executor::new(&graph)
            .eval_node(&"a".into(), &mut context)
            .is_err()
    );
    assert!(context.call_stack.is_empty());

    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "0",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    for index in 1..200 {
        graph.add_node(Node::new(index.to_string(), NodeKind::Add));
        let output = if index == 1 { "out" } else { "sum" };
        graph
            .connect(&(index - 1).to_string(), output, &index.to_string(), "lhs")
            .unwrap();
        graph
            .connect("0", "out", &index.to_string(), "rhs")
            .unwrap();
    }
    assert!(
        Executor::new(&graph)
            .eval_node(&"199".into(), &mut context)
            .unwrap_err()
            .contains("depth")
    );
    assert!(context.call_stack.is_empty());
}

#[test]
fn extreme_duration_is_a_domain_error() {
    let mut graph = Graph::new();
    graph.add_node(Node::new("delay", NodeKind::Delay));
    graph.add_node(Node::new(
        "seconds",
        NodeKind::Const {
            value: Value::Float(f64::MAX),
        },
    ));
    graph
        .connect("seconds", "out", "delay", "duration")
        .unwrap();
    assert!(
        Executor::new(&graph)
            .advance_flow(
                &mut FlowExecution::new("delay"),
                &mut ExecutionContext::new(),
                Duration::ZERO
            )
            .is_err()
    );
}

#[test]
fn pin_names_and_identity_casts_are_consistent() {
    for value in [
        Value::Vector([1.0, 2.0, 3.0]),
        Value::Object("asset".into()),
    ] {
        let mut graph = Graph::new();
        graph.add_node(Node::new(
            "value",
            NodeKind::Const {
                value: value.clone(),
            },
        ));
        graph.add_node(Node::new(
            "output",
            NodeKind::Output {
                name: "result".into(),
                expected: value.value_type(),
            },
        ));
        assert!(graph.connect("value", "missing", "output", "in").is_err());
        assert!(graph.connect("value", "out", "output", "missing").is_err());
        graph.connect("value", "out", "output", "in").unwrap();
        assert_eq!(
            Executor::new(&graph)
                .eval_node(&"output".into(), &mut ExecutionContext::new())
                .unwrap(),
            value
        );
    }
    assert!(ValueType::Vector.can_cast_from(ValueType::Vector));
}
