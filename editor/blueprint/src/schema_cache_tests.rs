//! Static descriptor reuse must not cache any author state or caller permissions.
use super::*;
use cell_id::IdGenerator;

#[test]
fn static_catalogs_are_borrowed_and_index_every_action() {
    let schema = behavior_operation_schema_ref();
    assert!(std::ptr::eq(schema, behavior_operation_schema_ref()));
    assert!(std::ptr::eq(
        crate::local_authoring::schema_ref(),
        crate::local_authoring::schema_ref(),
    ));
    assert!(std::ptr::eq(
        crate::type_authoring::schema_ref(),
        crate::type_authoring::schema_ref(),
    ));
    let unique = schema
        .operations
        .iter()
        .map(|operation| &operation.action.operation)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(unique.len(), schema.operations.len());
    for (index, operation) in schema.operations.iter().enumerate() {
        let indexed =
            crate::schema_environment::behavior_action(&operation.action.operation).unwrap();
        assert!(std::ptr::eq(indexed, &schema.operations[index].action));
    }
    let local = crate::local_authoring::schema_ref();
    assert_eq!(local.operations.len(), 3);
    for operation in &local.operations {
        let original = operation
            .action
            .operation
            .as_str()
            .replace("local_", "variable_");
        let base = behavior_operation_schema_base_ref()
            .operations
            .iter()
            .find(|op| op.action.operation.as_str() == original)
            .unwrap();
        assert_eq!(operation.action.parameters, base.action.parameters);
        assert_eq!(operation.action.permission, base.action.permission);
        let target = if original.ends_with("create") {
            "blueprint.graph"
        } else {
            "blueprint.local"
        };
        assert_eq!(operation.target_kinds, [name(target)].into());
    }
    assert_eq!(crate::type_authoring::schema_ref().operations.len(), 3);
}

#[test]
fn owned_discovery_changes_cannot_poison_static_descriptors() {
    let expected = behavior_operation_schema();
    let mut copy = behavior_operation_schema();
    copy.operations[0].action.parameters.clear();
    copy.operations[0].action.permission = None;
    copy.operations.clear();
    assert_eq!(behavior_operation_schema(), expected);
    let expected_local = crate::local_authoring::schema();
    let mut local = crate::local_authoring::schema();
    local.operations.clear();
    assert_eq!(crate::local_authoring::schema(), expected_local);
    let expected_type = crate::type_authoring::schema();
    let mut types = crate::type_authoring::schema();
    types.operations.clear();
    assert_eq!(crate::type_authoring::schema(), expected_type);
}

#[test]
fn normalization_clones_only_live_actions_and_retains_current_author_state() {
    let document = SystemIdGenerator.next_raw();
    let definition = SystemIdGenerator.generate();
    let reference = definition_ref(document, definition);
    let mut node = semantic_node(
        reference.clone(),
        "current label".into(),
        &["behavior.variable_set"],
    );
    let expected = node.affordances[0].clone();
    assert_eq!(expected.permission, Some(name("project.domain.edit")));
    node.state.selected = true;
    node.properties.insert(
        name("behavior.name"),
        property(SemanticValue::Text("current value".into())),
    );
    let properties = node.properties.clone();
    node.affordances[0].permission = None;
    node.affordances[0].parameters.clear();
    node.affordances[0].label = "stale descriptor".into();
    let mut foreign = expected.clone();
    foreign.operation = name("unknown.operation");
    node.affordances.push(foreign);
    normalize_graph_node(&mut node);
    assert_eq!(node.affordances, vec![expected]);
    assert_eq!(node.reference, reference);
    assert_eq!(node.label, "current label");
    assert_eq!(node.properties, properties);
    assert!(!node.state.selected);
}
