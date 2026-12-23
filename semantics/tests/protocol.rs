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
    assert!(json.contains("\"kind\": \"boolean\""), "{json}");
    assert!(!json.contains("\"kind\": \"bool\""), "{json}");
    assert!(
        serde_json::from_str::<SemanticValue>(r#"{"kind":"bool","value":true}"#).is_err()
    );
    assert_eq!(
        serde_json::from_str::<SemanticValue>(r#"{"kind":"boolean","value":true}"#).unwrap(),
        SemanticValue::Bool(true)
    );
    assert_eq!(
        serde_json::to_value(cell_semantics::SemanticValueKind::Bool).unwrap(),
        serde_json::json!("boolean")
    );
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
                SemanticChange::NodeEnabledChanged {
                    target,
                    before,
                    after,
                } => {
                    let node = snapshot
                        .nodes
                        .iter_mut()
                        .find(|node| node.reference == target)
                        .unwrap();
                    assert_eq!(node.state.enabled, before);
                    assert_ne!(before, after);
                    node.state.enabled = after;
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
    // Enabled alone preserves every outgoing relation; mixed changes still emit
    // their independent deltas instead of being swallowed by metadata handling.
    after.nodes[0].state.enabled = true;
    states.push(after.clone());
    after.nodes[0].state.enabled = false;
    after.nodes[0]
        .properties
        .get_mut(&name("test.value"))
        .unwrap()
        .value = SemanticValue::Integer(3);
    after.nodes[0].relations[0].label = Some("changed relation".into());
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

fn enabled_node() -> SemanticNode {
    let document = SequenceIdGenerator::new(800).next_raw();
    let reference = SemanticRef::document_path(
        name("test.node"),
        document,
        SemanticPath::new("node/a").unwrap(),
    );
    SemanticNode {
        reference: reference.clone(),
        kind: name("test.kind"),
        label: "node".into(),
        description: Some("retained".into()),
        state: SemanticState::default(),
        properties: BTreeMap::from([(
            name("test.value"),
            SemanticProperty {
                value: SemanticValue::Integer(1),
                mutable: true,
                sensitive: false,
            },
        )]),
        relations: vec![cell_semantics::SemanticRelation {
            kind: name("test.connected_to"),
            source: reference.clone(),
            target: reference,
            label: None,
        }],
        affordances: vec![],
        origin: None,
    }
}

#[test]
fn enabled_diff_is_narrow_and_metadata_or_descriptor_changes_keep_complete_rows() {
    use cell_semantics::{SemanticChange, diff_complete_snapshots};
    let mut before = SemanticSnapshot::new(name("test.domain"), 0);
    before.nodes.push(enabled_node());
    let mut after = before.clone();
    after.nodes[0].state.enabled = true;
    assert_eq!(
        diff_complete_snapshots(&before, &after).unwrap().changes,
        vec![SemanticChange::NodeEnabledChanged {
            target: before.nodes[0].reference.clone(),
            before: false,
            after: true
        }]
    );
    after.nodes[0]
        .properties
        .get_mut(&name("test.value"))
        .unwrap()
        .value = SemanticValue::Integer(2);
    after.nodes[0].relations.clear();
    let changes = diff_complete_snapshots(&before, &after).unwrap().changes;
    assert!(matches!(
        changes.as_slice(),
        [
            SemanticChange::NodeEnabledChanged { .. },
            SemanticChange::PropertyChanged { .. },
            SemanticChange::RelationRemoved { .. }
        ]
    ));
    for field in ["label", "selected", "descriptor"] {
        let mut metadata = after.clone();
        match field {
            "label" => metadata.nodes[0].label.push('!'),
            "selected" => metadata.nodes[0].state.selected = true,
            "descriptor" => {
                metadata.nodes[0]
                    .properties
                    .get_mut(&name("test.value"))
                    .unwrap()
                    .sensitive = true
            }
            _ => unreachable!(),
        }
        assert_eq!(
            diff_complete_snapshots(&before, &metadata).unwrap().changes,
            vec![SemanticChange::NodeUpdated {
                before: Box::new(before.nodes[0].clone()),
                after: Box::new(metadata.nodes[0].clone())
            }]
        );
    }
}

#[test]
fn semantic_diff_current_wire_has_strict_explicit_headers_and_exact_empty_golden() {
    use cell_semantics::SemanticDiff;
    let empty = r#"{"schema_id":"cell.semantic_diff","schema_version":1,"changes":[]}"#;
    assert_eq!(empty.len(), 66);
    assert_eq!(
        serde_json::to_string(&SemanticDiff::default()).unwrap(),
        empty
    );
    assert_eq!(
        serde_json::from_str::<SemanticDiff>(empty).unwrap(),
        SemanticDiff::default()
    );
    for invalid in [
        r#"{"changes":[]}"#,
        r#"{"schema_id":"cell.semantic_diff","changes":[]}"#,
        r#"{"schema_version":1,"changes":[]}"#,
        r#"{"schema_id":"cell.semantic_diff","schema_version":1}"#,
        r#"{"schema_id":"cell.semantic_diff","schema_version":2,"changes":[]}"#,
        r#"{"schema_id":"cell.semantic_snapshot","schema_version":1,"changes":[]}"#,
        r#"{"schema_id":"cell.semantic_diff","schema_version":1,"changes":[],"extra":null}"#,
        r#"{"schema_id":"cell.semantic_diff","schema_id":"cell.semantic_diff","schema_version":1,"changes":[]}"#,
        r#"{"schema_id":"cell.semantic_diff","schema_version":1,"schema_version":1,"changes":[]}"#,
        r#"{"schema_id":"cell.semantic_diff","schema_version":1,"changes":[],"changes":[]}"#,
        r#"["cell.semantic_diff",1,[]]"#,
        r#"null"#,
    ] {
        assert!(
            serde_json::from_str::<SemanticDiff>(invalid).is_err(),
            "accepted {invalid}"
        );
    }
    // Snapshot retains its own identity under the same 1.0 baseline.
    assert_eq!(
        SemanticSnapshot::new(name("test.domain"), 0).schema_version,
        1
    );
}

#[test]
fn enabled_change_wire_requires_changed_bools_and_rejects_unknown_or_duplicate_fields() {
    use cell_semantics::{SemanticChange, SemanticDiff};
    let target = enabled_node().reference;
    let delta = SemanticChange::NodeEnabledChanged {
        target: target.clone(),
        before: false,
        after: true,
    };
    let wire = serde_json::to_value(&delta).unwrap();
    assert_eq!(wire["change"], "node_enabled_changed");
    assert_eq!(
        serde_json::from_value::<SemanticChange>(wire.clone()).unwrap(),
        delta
    );
    let diff = SemanticDiff {
        changes: vec![delta],
    };
    assert_eq!(
        serde_json::from_slice::<SemanticDiff>(&serde_json::to_vec(&diff).unwrap()).unwrap(),
        diff
    );
    for field in ["before", "after", "target"] {
        let mut invalid = wire.clone();
        invalid.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<SemanticChange>(invalid).is_err());
    }
    for (field, value) in [
        ("before", serde_json::json!(null)),
        ("after", serde_json::json!(1)),
        ("after", serde_json::json!(false)),
        ("extra", serde_json::json!(true)),
    ] {
        let mut invalid = wire.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<SemanticChange>(invalid).is_err());
    }
    let invalid = SemanticChange::NodeEnabledChanged {
        target,
        before: true,
        after: true,
    };
    assert!(serde_json::to_vec(&invalid).is_err());
    assert!(
        serde_json::to_vec(&SemanticDiff {
            changes: vec![invalid]
        })
        .is_err()
    );
    let json = serde_json::to_string(&wire).unwrap();
    for field in ["before", "after", "target", "change"] {
        let value = serde_json::to_string(&wire[field]).unwrap();
        let duplicate = format!("{{\"{field}\":{value},{}", &json[1..]);
        assert!(
            serde_json::from_str::<SemanticChange>(&duplicate).is_err(),
            "accepted duplicate {field}"
        );
    }
    let mut previous = serde_json::to_value(SemanticChange::NodeAdded {
        node: Box::new(enabled_node()),
    })
    .unwrap();
    previous["extra"] = serde_json::json!(true);
    assert!(serde_json::from_value::<SemanticChange>(previous).is_err());
}

#[test]
fn enabled_target_strictly_decodes_all_identity_shapes_without_changing_wire() {
    use cell_semantics::SemanticChange;
    let reject_raw = |wire: &str| {
        assert!(
            serde_json::from_str::<SemanticChange>(wire).is_err(),
            "direct accepted {wire}"
        );
        let nested = format!(
            r#"{{"schema_id":"cell.semantic_diff","schema_version":1,"changes":[{wire}]}}"#
        );
        assert!(
            serde_json::from_str::<cell_semantics::SemanticDiff>(&nested).is_err(),
            "nested accepted {wire}"
        );
    };
    let reject = |value: &serde_json::Value| reject_raw(&serde_json::to_string(value).unwrap());
    let mut ids = SequenceIdGenerator::new(901);
    let targets = [
        SemanticRef::persistent(name("test.node"), ids.next_raw()),
        SemanticRef::runtime(
            name("test.node"),
            cell_id::IdGeneratorExt::generate(&mut ids),
            "local",
        ),
        enabled_node().reference,
    ];
    for target in targets {
        let change = SemanticChange::NodeEnabledChanged {
            target: target.clone(),
            before: false,
            after: true,
        };
        let current = serde_json::to_value(&change).unwrap();
        assert_eq!(current["target"], serde_json::to_value(&target).unwrap());
        assert_eq!(
            serde_json::from_value::<SemanticChange>(current.clone()).unwrap(),
            change
        );
        for nested in [false, true] {
            let object = if nested {
                &current["target"]["identity"]
            } else {
                &current["target"]
            };
            for key in object.as_object().unwrap().keys() {
                let mut invalid = current.clone();
                let object = if nested {
                    &mut invalid["target"]["identity"]
                } else {
                    &mut invalid["target"]
                };
                object.as_object_mut().unwrap().remove(key);
                reject(&invalid);
                // Preserve duplicate keys as raw JSON; Value cannot represent them.
                let json = serde_json::to_string(&current).unwrap();
                let object_json = serde_json::to_string(if nested {
                    &current["target"]["identity"]
                } else {
                    &current["target"]
                })
                .unwrap();
                let value = serde_json::to_string(
                    &if nested {
                        &current["target"]["identity"]
                    } else {
                        &current["target"]
                    }[key],
                )
                .unwrap();
                let duplicate = format!("{{\"{key}\":{value},{}", &object_json[1..]);
                reject_raw(&json.replacen(&object_json, &duplicate, 1));
            }
            let mut invalid = current.clone();
            let object = if nested {
                &mut invalid["target"]["identity"]
            } else {
                &mut invalid["target"]
            };
            object["unknown"] = serde_json::json!(true);
            reject(&invalid);
        }
        let mut invalid_identity = current.clone();
        // Preserve each declared field order so these are valid sequence forms
        // of the old derive, rather than accidentally malformed array controls.
        invalid_identity["target"]["identity"] = match &target.identity {
            SemanticIdentity::Persistent { id } => serde_json::json!(["persistent", id]),
            SemanticIdentity::Runtime { session, local } => {
                serde_json::json!(["runtime", session, local])
            }
            SemanticIdentity::DocumentPath { document, path } => {
                serde_json::json!(["document_path", document, path])
            }
        };
        reject(&invalid_identity);
        let mut invalid = current;
        invalid["target"] = serde_json::json!([target.kind, target.identity]);
        reject(&invalid);
    }
}

#[test]
fn enabled_variant_negative_cases_are_identical_directly_and_inside_current_diff() {
    use cell_semantics::{SemanticChange, SemanticDiff};
    let target = serde_json::to_string(&enabled_node().reference).unwrap();
    let current = format!(
        r#"{{"change":"node_enabled_changed","target":{target},"before":false,"after":true}}"#
    );
    let mut invalid = vec![
        current.replace(r#""after":true"#, r#""after":false"#),
        current.replace(r#""after":true"#, r#""after":null"#),
        current.replace(r#""after":true"#, r#""after":true,"after":true"#),
        current.replace(r#""before":false"#, r#""before":false,"unknown":0"#),
        current.replace(
            r#""kind":"test.node""#,
            r#""kind":"test.node","kind":"test.node""#,
        ),
        current.replace(
            r#""identity":"document_path""#,
            r#""identity":"document_path","unknown":true"#,
        ),
        format!(r#"["node_enabled_changed",{target},false,true]"#),
    ];
    // Build missing/null/wrong target shapes explicitly, preserving raw duplicate
    // cases separately above instead of round-tripping those through Value.
    for key in ["before", "after", "target"] {
        let mut value: serde_json::Value = serde_json::from_str(&current).unwrap();
        value.as_object_mut().unwrap().remove(key);
        invalid.push(serde_json::to_string(&value).unwrap());
    }
    for wire in invalid {
        assert!(
            serde_json::from_str::<SemanticChange>(&wire).is_err(),
            "direct accepted {wire}"
        );
        let nested = format!(
            r#"{{"schema_id":"cell.semantic_diff","schema_version":1,"changes":[{wire}]}}"#
        );
        assert!(
            serde_json::from_str::<SemanticDiff>(&nested).is_err(),
            "nested accepted {wire}"
        );
    }
}
