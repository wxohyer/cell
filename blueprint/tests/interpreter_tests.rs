use std::sync::Mutex;

use blueprint::{
    DebugDecision, Debugger, ExecutionContext, Executor, Graph, Node, NodeId, NodeKind, Value,
    ValueType, build_sample_graph,
};

// 测试一：验证示例图的加法逻辑是否正确。
#[test]
fn executes_sample_add_graph() {
    let graph = build_sample_graph();
    let mut ctx = ExecutionContext::default();
    ctx.inputs.insert("a".into(), Value::Int(6));
    ctx.inputs.insert("b".into(), Value::Int(9));

    let mut executor = Executor::new(&graph);
    let output = executor.eval_node(&"n4".into(), &mut ctx).unwrap();

    assert_eq!(output, Value::Int(15));
    assert_eq!(ctx.outputs.get("result"), Some(&Value::Int(15)));
}

// 测试二：构造一个常量节点乘法链路，检查浮点运算结果。
#[test]
fn constant_multiplication_graph() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "c1",
        NodeKind::Const {
            value: Value::Float(1.5),
        },
    ));
    graph.add_node(Node::new(
        "c2",
        NodeKind::Const {
            value: Value::Float(2.0),
        },
    ));
    graph.add_node(Node::new("mul", NodeKind::Mul));
    graph.add_node(Node::new(
        "out",
        NodeKind::Output {
            name: "prod".into(),
            expected: ValueType::Any,
        },
    ));

    graph.connect("c1", "out", "mul", "lhs").unwrap();
    graph.connect("c2", "out", "mul", "rhs").unwrap();
    graph.connect("mul", "prod", "out", "in").unwrap();

    let mut ctx = ExecutionContext::default();
    let mut executor = Executor::new(&graph);
    let value = executor.eval_node(&"out".into(), &mut ctx).unwrap();

    assert_eq!(value, Value::Float(3.0));
    assert_eq!(ctx.outputs.get("prod"), Some(&Value::Float(3.0)));
}

// 测试三：设置断点并统计暂停次数，确保调试回调被触发。
#[test]
fn breakpoint_trigger_count() {
    struct CountDebugger {
        pauses: Mutex<u32>,
    }

    impl Debugger for CountDebugger {
        fn on_paused(&self, _node_id: &NodeId, _ctx: &ExecutionContext) -> DebugDecision {
            *self.pauses.lock().unwrap() += 1;
            DebugDecision::Continue
        }

        fn on_node_executed(&self, _node_id: &NodeId, _value: &Value) {}
    }

    let dbg = CountDebugger {
        pauses: Mutex::new(0),
    };

    let graph = build_sample_graph();
    let mut ctx = ExecutionContext::default();
    ctx.debug_mode = true;
    ctx.inputs.insert("a".into(), Value::Int(2));
    ctx.inputs.insert("b".into(), Value::Int(3));
    ctx.breakpoints.insert("n3".into());

    let mut executor = Executor::new(&graph).with_debugger(&dbg);
    let result = executor.eval_node(&"n4".into(), &mut ctx).unwrap();

    assert_eq!(result, Value::Int(5));
    assert_eq!(*dbg.pauses.lock().unwrap(), 1);
}

// 测试四：循环节点会按照指定次数返回最新体值。
#[test]
fn loop_node_returns_body_value() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "count",
        NodeKind::Const {
            value: Value::Int(4),
        },
    ));
    graph.add_node(Node::new(
        "body",
        NodeKind::Const {
            value: Value::Int(99),
        },
    ));
    graph.add_node(Node::new("loop", NodeKind::Loop));
    graph.add_node(Node::new(
        "out",
        NodeKind::Output {
            name: "result".into(),
            expected: ValueType::Any,
        },
    ));

    graph.connect("count", "out", "loop", "count").unwrap();
    graph.connect("body", "out", "loop", "body").unwrap();
    graph.connect("loop", "out", "out", "in").unwrap();

    let mut executor = Executor::new(&graph);
    let mut ctx = ExecutionContext::default();
    let value = executor.eval_node(&"out".into(), &mut ctx).unwrap();

    assert_eq!(value, Value::Int(99));
    assert_eq!(ctx.outputs.get("result"), Some(&Value::Int(99)));
}
