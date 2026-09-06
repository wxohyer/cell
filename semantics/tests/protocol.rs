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

#[test]
fn complete_diff_roundtrips_metadata_properties_relations_and_identity() {
    use cell_semantics::{SemanticChange, SemanticDiff, SemanticRelation, diff_complete_snapshots};
    fn apply(snapshot: &mut SemanticSnapshot, diff: SemanticDiff) {
        for change in diff.changes {
            match change {
                SemanticChange::NodeAdded { node } => snapshot.nodes.push(*node),
                SemanticChange::NodeRemoved { target } => {
                    snapshot.nodes.retain(|node| node.reference != target)
                }
                SemanticChange::NodeUpdated { before, after } => {
                    let node = snapshot
                        .nodes
                        .iter_mut()
                        .find(|node| node.reference == before.reference)
                        .unwrap();
                    assert_eq!(*node, *before);
                    *node = *after;
                }
                SemanticChange::PropertyChanged {
                    target,
                    property,
                    before,
                    after,
                } => {
                    let node = snapshot
                        .nodes
                        .iter_mut()
                        .find(|node| node.reference == target)
                        .unwrap();
                    assert_eq!(
                        node.properties
                            .get(&property)
                            .map(|property| property.value.clone()),
                        before
                    );
                    match after {
                        Some(value) => node.properties.get_mut(&property).unwrap().value = value,
                        None => {
                            node.properties.remove(&property);
                        }
                    }
                }
                SemanticChange::RelationAdded { relation } => snapshot
                    .nodes
                    .iter_mut()
                    .find(|node| node.reference == relation.source)
                    .unwrap()
                    .relations
                    .push(relation),
                SemanticChange::RelationRemoved { relation } => snapshot
                    .nodes
                    .iter_mut()
                    .find(|node| node.reference == relation.source)
                    .unwrap()
                    .relations
                    .retain(|stored| stored != &relation),
            }
        }
        snapshot.canonicalize();
    }
    let mut ids = SequenceIdGenerator::new(100);
    let document = ids.next_raw();
    let reference = |path: &str| {
        SemanticRef::document_path(
            name("test.node"),
            document,
            SemanticPath::new(path).unwrap(),
        )
    };
    let node = SemanticNode {
        reference: reference("a"),
        kind: name("test.node"),
        label: "A".into(),
        description: None,
        state: SemanticState::default(),
        properties: BTreeMap::from([(
            name("test.value"),
            SemanticProperty {
                value: SemanticValue::Integer(1),
                mutable: true,
                sensitive: false,
            },
        )]),
        relations: vec![],
        affordances: vec![],
        origin: None,
    };
    let mut before = SemanticSnapshot::new(name("test.domain"), 0);
    before.nodes.push(node.clone());
    let mut after = before.clone();
    after.nodes[0].label = "renamed".into();
    after.nodes[0]
        .properties
        .get_mut(&name("test.value"))
        .unwrap()
        .sensitive = true;
    let mut added = node;
    added.reference = reference("b");
    after.nodes.push(added);
    let mut states = vec![before, after.clone()];
    after.nodes[0]
        .properties
        .get_mut(&name("test.value"))
        .unwrap()
        .value = SemanticValue::Integer(2);
    after.nodes[0].relations.push(SemanticRelation {
        kind: name("test.link"),
        source: reference("a"),
        target: reference("b"),
        label: None,
    });
    states.push(after.clone());
    after.nodes.remove(1);
    after.nodes[0].relations.clear();
    states.push(after);
    for pair in states.windows(2) {
        let mut projected = pair[0].clone();
        apply(
            &mut projected,
            diff_complete_snapshots(&pair[0], &pair[1]).unwrap(),
        );
        assert_eq!(projected, pair[1]);
        apply(
            &mut projected,
            diff_complete_snapshots(&pair[1], &pair[0]).unwrap(),
        );
        assert_eq!(projected, pair[0]);
    }
    let mut partial = states[0].clone();
    partial.next_cursor = Some("256".into());
    assert!(diff_complete_snapshots(&partial, &states[1]).is_err());
    let mut duplicate = states[0].clone();
    duplicate.nodes.push(duplicate.nodes[0].clone());
    assert!(diff_complete_snapshots(&duplicate, &states[1]).is_err());
}
