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
    assert!(ValueType::Vector.can_cast_from(&ValueType::Vector));
}

#[test]
fn effectful_dependencies_repeat_and_input_changes_invalidate_cache() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "count",
        NodeKind::Const {
            value: Value::Int(3),
        },
    ));
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: "value".into(),
            ty: ValueType::Str,
        },
    ));
    graph.add_node(Node::new("log", NodeKind::ConsoleLog { prefix: None }));
    graph.add_node(Node::new("append", NodeKind::Append));
    graph.add_node(Node::new(
        "suffix",
        NodeKind::Const {
            value: Value::Str("!".into()),
        },
    ));
    graph.add_node(Node::new("loop", NodeKind::Loop));
    graph.connect("input", "out", "log", "in").unwrap();
    graph.connect("log", "out", "append", "a").unwrap();
    graph.connect("suffix", "out", "append", "b").unwrap();
    graph.connect("append", "out", "loop", "body").unwrap();
    graph.connect("count", "out", "loop", "count").unwrap();
    let mut ctx = ExecutionContext::new();
    ctx.inputs
        .insert("value".into(), Value::Str("first".into()));
    let mut executor = Executor::new(&graph);
    assert_eq!(
        executor.eval_node(&"loop".into(), &mut ctx).unwrap(),
        Value::Str("first!".into())
    );
    assert_eq!(ctx.console_messages, ["first", "first", "first"]);
    ctx.inputs
        .insert("value".into(), Value::Str("second".into()));
    assert_eq!(
        executor.eval_node(&"append".into(), &mut ctx).unwrap(),
        Value::Str("second!".into())
    );
    assert_eq!(ctx.console_messages.last().unwrap(), "second");
}

#[test]
fn consumed_events_and_async_values_are_not_reused() {
    for kind in [
        NodeKind::Event {
            name: "ready".into(),
            ty: ValueType::Int,
        },
        NodeKind::AsyncWait {
            key: "ready".into(),
            ty: ValueType::Int,
        },
    ] {
        let mut graph = Graph::new();
        graph.add_node(Node::new("read", kind));
        let mut ctx = ExecutionContext::new();
        ctx.push_event("ready", Value::Int(1));
        ctx.push_async_result("ready", Value::Int(1));
        let mut executor = Executor::new(&graph);
        assert_eq!(
            executor.eval_node(&"read".into(), &mut ctx).unwrap(),
            Value::Int(1)
        );
        assert!(executor.eval_node(&"read".into(), &mut ctx).is_err());
    }
}

fn loop_graph(count: i64, body: NodeKind) -> Graph {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "count",
        NodeKind::Const {
            value: Value::Int(count),
        },
    ));
    graph.add_node(Node::new("body", body));
    graph.add_node(Node::new("loop", NodeKind::Loop));
    graph.connect("count", "out", "loop", "count").unwrap();
    graph.connect("body", "out", "loop", "body").unwrap();
    graph
}
fn subgraph(graph: Graph, entry: &str) -> NodeKind {
    NodeKind::SubGraph {
        graph: std::sync::Arc::new(graph),
        entry: entry.into(),
        output_pin: "out".into(),
        output_ty: ValueType::Any,
        input_map: Default::default(),
    }
}

#[test]
fn subgraphs_share_step_depth_and_cancellation_limits() {
    let inner = loop_graph(
        1000,
        NodeKind::Const {
            value: Value::Int(1),
        },
    );
    let graph = loop_graph(1000, subgraph(inner, "loop"));
    let mut ctx = ExecutionContext::new();
    assert!(
        Executor::new(&graph)
            .eval_node(&"loop".into(), &mut ctx)
            .unwrap_err()
            .contains("budget")
    );
    assert!(ctx.call_stack.is_empty());
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "entry",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    for _ in 0..80 {
        let kind = subgraph(graph, "entry");
        graph = Graph::new();
        graph.add_node(Node::new("entry", kind));
    }
    assert!(
        Executor::new(&graph)
            .eval_node(&"entry".into(), &mut ExecutionContext::new())
            .unwrap_err()
            .contains("depth")
    );
    let mut cancelled = ExecutionContext::new();
    cancelled.budget.clone().cancel();
    assert!(
        Executor::new(&graph)
            .eval_node(&"entry".into(), &mut cancelled)
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
fn enlarged_runtime_handles_still_respect_depth_for_unary_legacy_chains() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "root",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    let mut previous = "root".to_owned();
    for index in 0..200 {
        let id = format!("cast{index}");
        graph.add_node(Node::new(&id, NodeKind::Cast { ty: ValueType::Int }));
        graph.connect(&previous, "out", &id, "in").unwrap();
        previous = id;
    }
    let mut context = ExecutionContext::new();
    let result = Executor::new(&graph).eval_node(&previous, &mut context);
    assert!(result.unwrap_err().contains("depth"));
    assert!(context.call_stack.is_empty());
}
