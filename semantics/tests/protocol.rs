use std::collections::BTreeMap;

use cell_id::{IdGenerator, SequenceIdGenerator};
use cell_semantics::{
    ActionRisk, SemanticActionDescriptor, SemanticIdentity, SemanticName, SemanticNode,
    SemanticPath, SemanticProperty, SemanticRef, SemanticSnapshot, SemanticState, SemanticValue,
};

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}

#[test]
fn references_and_snapshots_roundtrip_through_json() {
    let mut ids = SequenceIdGenerator::default();
    let document = ids.next_raw();
    let reference = SemanticRef::document_path(
        name("blueprint.node"),
        document,
        SemanticPath::new("graph/main/node/42").unwrap(),
    );
    let node = SemanticNode {
        reference: reference.clone(),
        kind: name("blueprint.flow_branch"),
        label: "根据条件选择路径".into(),
        description: Some("条件成立和不成立时走不同路径".into()),
        state: SemanticState {
            enabled: true,
            ..SemanticState::default()
        },
        properties: BTreeMap::from([(
            name("blueprint.condition"),
            SemanticProperty {
                value: SemanticValue::Bool(true),
                mutable: true,
                sensitive: false,
            },
        )]),
        relations: Vec::new(),
        affordances: vec![SemanticActionDescriptor {
            operation: name("blueprint.node_move"),
            label: "移动节点".into(),
            description: None,
            parameters: Vec::new(),
            permission: Some(name("blueprint.edit_structure")),
            risk: ActionRisk::Reversible,
            reversible: true,
        }],
        origin: None,
    };
    let mut snapshot = SemanticSnapshot::new(name("cell.blueprint"), 7);
    snapshot.nodes.push(node);

    let json = serde_json::to_string_pretty(&snapshot).unwrap();
    let restored: SemanticSnapshot = serde_json::from_str(&json).unwrap();

    assert_eq!(restored, snapshot);
    assert_eq!(restored.nodes[0].reference, reference);
    assert!(matches!(
        restored.nodes[0].reference.identity,
        SemanticIdentity::DocumentPath { .. }
    ));
}

#[test]
fn canonicalization_orders_nodes_and_affordances_by_stable_identity() {
    let mut ids = SequenceIdGenerator::default();
    let document = ids.next_raw();
    let node = |path: &str, operation: &str| SemanticNode {
        reference: SemanticRef::document_path(
            name("blueprint.node"),
            document,
            SemanticPath::new(path).unwrap(),
        ),
        kind: name("blueprint.data_constant"),
        label: path.into(),
        description: None,
        state: SemanticState::default(),
        properties: BTreeMap::new(),
        relations: Vec::new(),
        affordances: vec![SemanticActionDescriptor {
            operation: name(operation),
            label: operation.into(),
            description: None,
            parameters: Vec::new(),
            permission: None,
            risk: ActionRisk::ReadOnly,
            reversible: false,
        }],
        origin: None,
    };
    let mut snapshot = SemanticSnapshot::new(name("cell.blueprint"), 1);
    snapshot.nodes = vec![
        node("graph/main/node/2", "blueprint.node_explain"),
        node("graph/main/node/1", "blueprint.node_inspect"),
    ];

    snapshot.canonicalize();

    assert_eq!(snapshot.nodes[0].label, "graph/main/node/1");
    assert_eq!(snapshot.nodes[1].label, "graph/main/node/2");
}
