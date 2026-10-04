#[path = "support/current.rs"]
mod current;
use blueprint_editor::{BlueprintEditor, BlueprintProjectAdapter, NodeTemplate as T};
use current::*;
use math::Vec2;

#[test]
fn flow_merge_data_replacement_and_flow_redirect_use_distinct_cardinality() {
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(T::BeginPlay, Vec2::ZERO);
    let b = graph.add_node(T::BeginPlay, Vec2::ZERO);
    let x = graph.add_node(T::Delay, Vec2::ZERO);
    let y = graph.add_node(T::Delay, Vec2::ZERO);
    graph.connect(a, 0, x, 0).unwrap();
    graph.connect(b, 0, x, 0).unwrap();
    assert_eq!(graph.connections.len(), 2);
    graph.connect(a, 0, x, 0).unwrap(); // Idempotent edge, no duplicate.
    assert_eq!(graph.connections.len(), 2);
    graph.connect(a, 0, y, 0).unwrap();
    assert_eq!(graph.connections.len(), 2);
    assert_eq!(
        graph
            .connections
            .iter()
            .filter(|e| e.from_node == a)
            .count(),
        1
    );
    assert!(
        graph
            .connections
            .iter()
            .any(|e| e.from_node == b && e.to_node == x)
    );
    graph.to_graph_data().unwrap();
    let lhs = graph.add_node(T::Float, Vec2::ZERO);
    let rhs = graph.add_node(T::Float, Vec2::ZERO);
    let sum = graph.add_node(T::Add, Vec2::ZERO);
    graph.connect(lhs, 0, sum, 0).unwrap();
    graph.connect(rhs, 0, sum, 0).unwrap();
    assert_eq!(
        graph
            .connections
            .iter()
            .filter(|e| e.to_node == sum && e.to_pin == 0)
            .count(),
        1
    );
    graph.connect(rhs, 0, sum, 1).unwrap(); // Data output can feed multiple inputs.
    assert_eq!(
        graph
            .connections
            .iter()
            .filter(|e| e.from_node == rhs)
            .count(),
        2
    );
    graph.to_graph_data().unwrap();
}

#[test]
fn stored_flow_fan_in_roundtrips_but_ambiguous_flow_and_data_are_rejected() {
    let adapter = BlueprintProjectAdapter::new();
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(T::BeginPlay, Vec2::ZERO);
    let b = graph.add_node(T::BeginPlay, Vec2::ZERO);
    let x = graph.add_node(T::Delay, Vec2::ZERO);
    let y = graph.add_node(T::Delay, Vec2::ZERO);
    graph.connect(a, 0, x, 0).unwrap();
    graph.connect(b, 0, x, 0).unwrap();
    let bytes = adapter.encode(&graph).unwrap();
    assert_eq!(
        adapter.decode(&bytes).unwrap().connections,
        graph.connections
    );
    let mut raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let mut fork =
        raw["attachment"]["source"]["definition"]["graphs"][0]["data"]["connections"][0].clone();
    fork["to_node"] = serde_json::to_value(y).unwrap();
    fork["to_pin"] = serde_json::to_value(graph.node(y).unwrap().pin_id(0).unwrap()).unwrap();
    raw["attachment"]["source"]["definition"]["graphs"][0]["data"]["connections"]
        .as_array_mut()
        .unwrap()
        .push(fork);
    assert!(adapter.decode(&serde_json::to_vec(&raw).unwrap()).is_err());
    let mut data = graph.to_graph_data().unwrap();
    let mut fork = data.connections[0].clone();
    fork.to_node = y;
    fork.to_pin = graph.node(y).unwrap().pin_id(0).unwrap();
    data.connections.push(fork);
    assert!(data.validate(Default::default()).is_err());
    graph.connections.push(graph.connections[0]);
    assert!(adapter.encode(&graph).is_err());
    assert!(graph.to_graph_data().is_err());
}

#[test]
fn data_multi_source_stored_image_is_rejected_without_losing_first_value() {
    let adapter = BlueprintProjectAdapter::new();
    let mut graph = BlueprintEditor::new();
    let a = graph.add_node(T::Float, Vec2::ZERO);
    let b = graph.add_node(T::Float, Vec2::ZERO);
    let sum = graph.add_node(T::Add, Vec2::ZERO);
    graph.connect(a, 0, sum, 0).unwrap();
    let mut data = graph.to_graph_data().unwrap();
    let mut duplicate = data.connections[0].clone();
    duplicate.from_node = b;
    duplicate.from_pin = graph.node(b).unwrap().pin_id(0).unwrap();
    data.connections.push(duplicate);
    assert!(data.validate(Default::default()).is_err());
    let bytes = adapter.encode(&graph).unwrap();
    let mut raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let mut duplicate =
        raw["attachment"]["source"]["definition"]["graphs"][0]["data"]["connections"][0].clone();
    duplicate["from_node"] = serde_json::to_value(b).unwrap();
    duplicate["from_pin"] =
        serde_json::to_value(graph.node(b).unwrap().pin_id(0).unwrap()).unwrap();
    raw["attachment"]["source"]["definition"]["graphs"][0]["data"]["connections"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    assert!(adapter.decode(&serde_json::to_vec(&raw).unwrap()).is_err());
    assert_eq!(
        adapter.decode(&bytes).unwrap().connections,
        graph.connections
    );
}

#[test]
fn execution_is_not_an_any_data_coercion() {
    use blueprint_editor::PinType;
    assert!(!PinType::Any.accepts(PinType::Flow));
    assert!(!PinType::Flow.accepts(PinType::Any));
    assert!(PinType::Flow.accepts(PinType::Flow));
    assert!(PinType::Any.accepts(PinType::Number));
}
