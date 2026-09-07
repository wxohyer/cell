use blueprint::{ExecutionContext, Executor, Graph, Node, NodeKind, Value};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

// Covers the successful evaluation/log path that previously panicked in browsers.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn successful_evaluation_records_a_portable_timestamp() {
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: Value::Int(3),
        },
    ));
    let mut context = ExecutionContext::new();
    assert_eq!(
        Executor::new(&graph)
            .eval_node(&"value".into(), &mut context)
            .unwrap(),
        Value::Int(3)
    );
    let record = context
        .log
        .first()
        .expect("successful evaluation is recorded");
    assert_eq!(record.node_id, "value");
    assert_eq!(record.output, Value::Int(3));
    assert!(
        record
            .timestamp
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            > 0
    );
}
