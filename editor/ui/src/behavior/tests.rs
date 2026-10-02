use super::*;
use crate::layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode};
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use std::collections::BTreeMap;

fn name(value: &str) -> cell_semantics::SemanticName {
    value.parse().unwrap()
}
fn fixture() -> (crate::UiProjectAdapter, AssetId, LayoutDocument, UiNodeId) {
    let adapter = crate::UiProjectAdapter::behavior_authoring();
    let registry = WidgetFactoryRegistry::default();
    let mut ids = SequenceIdGenerator::new(780_000);
    let asset = ids.generate();
    let mut document =
        LayoutDocument::new_behavior_document("Embedded", UiLayoutNode::new("OverlayPanel"));
    let root = document.root;
    let label = document
        .add_node(
            root,
            0,
            UiLayoutNode::new("Label"),
            document.default_slot(root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let local: BindingId = ids.generate();
    let resource: BindingId = ids.generate();
    let variable: VariableId = ids.generate();
    document.behavior = Some(UiEmbeddedBehavior {
        definition: BlueprintDefinition {
            main_event_graph: None,
            types: Vec::new(),
            id: ids.generate(),
            graphs: vec![GraphDefinition {
                locals: Vec::new(),
                id: ids.generate(),
                name: "main".into(),
                data: GraphData {
                    nodes: vec![],
                    connections: vec![],
                },
            }],
            variables: vec![VariableDeclaration {
                id: variable,
                name: "greeting".into(),
                data_type: PinType::String,
                default: AuthorValue::String("hello".into()),
            }],
            events: vec![],
            imports: vec![],
            interfaces: vec![InterfaceDeclaration {
                id: ids.generate(),
                name: "greeting".into(),
                kind: InterfaceKind::Property,
                inputs: vec![],
                outputs: vec![],
                graph: None,
                variable: Some(variable),
                event: None,
            }],
            handlers: vec![],
            bindings: vec![
                BindingDeclaration {
                    id: local,
                    name: "label".into(),
                    kind: BindingKind::LocalTarget,
                },
                BindingDeclaration {
                    id: resource,
                    name: "external".into(),
                    kind: BindingKind::Resource,
                },
            ],
        },
        slot: BehaviorSlot {
            targets: BTreeMap::from([(local, UiBehaviorTarget::Widget { node: label })]),
            resources: BTreeMap::from([(
                resource,
                UiBehaviorResource {
                    asset: ids.generate(),
                    expected_kind: Some(db::AssetKind::Blueprint),
                    pinned_revision: Some(ids.generate()),
                },
            )]),
            initial_values: BTreeMap::from([(variable, AuthorValue::String("instance".into()))]),
        },
    });
    (adapter, asset, document, label)
}
fn property(
    asset: AssetId,
    node: UiNodeId,
    revision: u64,
    key: &str,
    value: SemanticValue,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(790_000).generate(),
        target: crate::project_adapter::widget_ref(asset, node),
        operation: name("ui.property_set"),
        arguments: BTreeMap::from([
            (name("ui.property_name"), SemanticValue::Text(key.into())),
            (name("ui.property_value"), value),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn behavior_bytes(document: &LayoutDocument) -> Vec<u8> {
    serde_json::to_vec(document.behavior.as_ref().unwrap()).unwrap()
}

#[test]
fn schema_four_is_explicit_and_creation_modes_keep_old_contracts() {
    let (adapter, asset, document, _) = fixture();
    let bytes = adapter.encode_layout(&document).unwrap();
    assert_eq!(adapter.decode_layout(&bytes).unwrap(), document);
    assert_eq!(adapter.minimum_document_epoch(&bytes).unwrap(), 8);
    assert_eq!(adapter.minimum_project_epoch(), 9);
    let legacy_layout = crate::UiProjectAdapter::layout_authoring();
    let old = legacy_layout.create_document(asset).unwrap();
    assert_eq!(legacy_layout.decode_layout(&old).unwrap().schema_version, 3);
    assert_eq!(adapter.minimum_document_epoch(&old).unwrap(), 3);
    assert_eq!(
        legacy_layout
            .migrate_document(asset, &old)
            .unwrap()
            .map(|m| m.to_schema),
        None
    );
    let migrated = adapter.migrate_document(asset, &old).unwrap().unwrap();
    assert_eq!((migrated.from_schema, migrated.to_schema), (3, 4));
    assert_eq!(
        adapter.decode_layout(&migrated.bytes).unwrap().root,
        legacy_layout.decode_layout(&old).unwrap().root
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(
            &crate::UiProjectAdapter::new()
                .create_document(asset)
                .unwrap()
        )
        .unwrap()["schema_version"],
        2
    );
    let mut denied = document.clone();
    denied.schema_version = 3;
    assert!(adapter.encode_layout(&denied).is_err());
}

#[test]
fn sparse_font_and_batch_properties_preserve_entire_behavior_image() {
    let (adapter, asset, document, label) = fixture();
    let before = behavior_bytes(&document);
    let bytes = adapter.encode_layout(&document).unwrap();
    let edited = adapter
        .apply_action(
            asset,
            &bytes,
            0,
            &property(
                asset,
                label,
                0,
                "attribute.font-size",
                SemanticValue::Text("24".into()),
            ),
        )
        .unwrap();
    let after = adapter.decode_layout(&edited.bytes).unwrap();
    assert_eq!(after.schema_version, 4);
    assert_eq!(behavior_bytes(&after), before);
    let stats = adapter.font_edit_stats();
    assert_eq!(stats.sparse_edits, 1);
    let plan = crate::author_commands::UiAuthorCommandPlan::properties_set(
        Some(asset),
        vec![crate::author_commands::UiPropertyEdit {
            node: label,
            property: "text".into(),
            value: SemanticValue::Text("edited".into()),
        }],
    )
    .unwrap();
    let request = SemanticActionRequest {
        request_id: SequenceIdGenerator::new(800_000).generate(),
        target: crate::project_adapter::widget_ref(asset, plan.target),
        operation: name(plan.operation),
        arguments: plan.arguments,
        expected_revision: Some(1),
        dry_run: false,
    };
    let batch = adapter
        .apply_action(asset, &edited.bytes, 1, &request)
        .unwrap();
    assert_eq!(
        behavior_bytes(&adapter.decode_layout(&batch.bytes).unwrap()),
        before
    );
    let slot = eui::OverlaySlot {
        horizontal: eui::Align::Center,
        ..Default::default()
    };
    let layout = crate::author_commands::UiAuthorCommandPlan::layout_set(
        Some(asset),
        vec![(label, slot.into())],
    )
    .unwrap();
    let layout_request = self::request(
        crate::project_adapter::widget_ref(asset, layout.target),
        2,
        layout.operation,
        layout.arguments,
    );
    let moved = adapter
        .apply_action(asset, &batch.bytes, 2, &layout_request)
        .unwrap();
    assert_eq!(
        behavior_bytes(&adapter.decode_layout(&moved.bytes).unwrap()),
        before
    );
    assert!(!moved.diff.changes.is_empty());
    let invalid = property(
        asset,
        label,
        2,
        "attribute.font-size",
        SemanticValue::Text("0".into()),
    );
    assert!(
        adapter
            .apply_action(asset, &batch.bytes, 2, &invalid)
            .is_err()
    );
    assert_eq!(
        behavior_bytes(&adapter.decode_layout(&batch.bytes).unwrap()),
        before
    );
}

#[test]
fn bound_subtrees_retire_only_target_maps_and_still_reject_appearance_copy() {
    let (adapter, _, mut document, label) = fixture();
    let before = document.clone();
    let registry = WidgetFactoryRegistry::default();
    assert!(
        document
            .copy_fragment(&[label], &registry, LayoutBudget::default())
            .is_err()
    );
    let root = document.root;
    assert!(
        document
            .clone_subtree(
                label,
                root,
                1,
                crate::layout_document::ReparentLayout::Preserve,
                &registry,
                LayoutBudget::default()
            )
            .is_err()
    );
    assert_eq!(document, before);
    document
        .delete_subtrees(vec![label], &registry, LayoutBudget::default())
        .unwrap();
    let retained = document.behavior.as_ref().unwrap();
    let original = before.behavior.as_ref().unwrap();
    assert!(retained.slot.targets.is_empty());
    assert_eq!(retained.definition, original.definition);
    assert_eq!(retained.slot.resources, original.slot.resources);
    assert_eq!(retained.slot.initial_values, original.slot.initial_values);
    assert_eq!(
        adapter
            .decode_layout(&adapter.encode_layout(&document).unwrap())
            .unwrap(),
        document
    );
    // Undo installs the original Project reverse candidate, including old IDs.
    assert_eq!(
        adapter
            .decode_layout(&adapter.encode_layout(&before).unwrap())
            .unwrap(),
        before
    );
}

#[test]
fn complete_resource_copy_remaps_local_ids_and_exact_pins_without_latest_fallback() {
    let (adapter, asset, document, label) = fixture();
    let bytes = adapter.encode_layout(&document).unwrap();
    let reference = document
        .behavior
        .as_ref()
        .unwrap()
        .slot
        .resources
        .values()
        .next()
        .unwrap();
    let mut ids = SequenceIdGenerator::new(810_000);
    let destination = ids.generate();
    let copied_asset = ids.generate();
    let copied_revision = ids.generate();
    let mut map = ProjectDocumentIdentityMap::default();
    map.assets.insert(asset, destination);
    map.assets.insert(reference.asset, copied_asset);
    assert!(
        adapter
            .duplicate_document_with_identities(asset, destination, &bytes, &map)
            .is_err()
    );
    map.revisions.insert(
        (reference.asset, reference.pinned_revision.unwrap()),
        copied_revision,
    );
    let copied = adapter
        .duplicate_document_with_identities(asset, destination, &bytes, &map)
        .unwrap();
    let context = cell_project::ImportDocumentContext {
        destination_project: None,
        identity: cell_project::ImportAssetIdentity {
            asset: destination,
            revision: None,
        },
        kind: &db::AssetKind::Custom("ui".into()),
        blobs: &[],
        bindings: &BTreeMap::new(),
    };
    let packaged = adapter
        .prepare_package_document_with_identities(asset, &bytes, &context, &map)
        .unwrap();
    assert_eq!(packaged, copied);
    assert_eq!(
        adapter.referenced_assets(&bytes).unwrap(),
        vec![reference.clone()]
    );
    let copied = adapter.decode_layout(&copied).unwrap();
    let behavior = copied.behavior.as_ref().unwrap();
    assert_ne!(
        behavior.definition.id,
        document.behavior.as_ref().unwrap().definition.id
    );
    assert!(
        copied
            .nodes
            .keys()
            .all(|node| !document.nodes.contains_key(node))
    );
    assert!(
        behavior
            .slot
            .targets
            .values()
            .all(|target| copied.nodes.contains_key(&target.node()) && target.node() != label)
    );
    assert_eq!(
        behavior.slot.resources.values().next().unwrap().asset,
        copied_asset
    );
    assert_eq!(
        behavior
            .slot
            .resources
            .values()
            .next()
            .unwrap()
            .pinned_revision,
        Some(copied_revision)
    );
    assert_eq!(
        behavior.slot.initial_values.values().next().unwrap(),
        &AuthorValue::String("instance".into())
    );
}

#[test]
fn event_schema_is_typed_and_based_on_real_widget_capabilities() {
    let (_, asset, mut document, label) = fixture();
    let host = UiBehaviorHost {
        asset: Some(asset),
        document: &document,
    };
    assert!(
        host.event_schema(
            "ui.activate",
            Some(&UiBehaviorTarget::Widget { node: label })
        )
        .is_err()
    );
    assert!(host.event_schema("unknown", None).is_err());
    assert!(host.event_schema("ui.mount", None).unwrap().is_empty());
    document.nodes.get_mut(&label).unwrap().tag = "TextInput".into();
    let host = UiBehaviorHost {
        asset: Some(asset),
        document: &document,
    };
    assert_eq!(
        host.event_schema(
            "ui.value_changed",
            Some(&UiBehaviorTarget::Widget { node: label })
        )
        .unwrap(),
        vec![EventParameterSpec {
            name: "value".into(),
            data_type: PinType::String
        }]
    );
}

fn request(
    target: SemanticRef,
    revision: u64,
    operation: &str,
    arguments: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(830_000).generate(),
        target,
        operation: name(operation),
        arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
#[test]
fn handler_ensure_is_atomic_idempotent_owner_scoped_and_completely_discovered() {
    let adapter = crate::UiProjectAdapter::behavior_authoring();
    let registry = WidgetFactoryRegistry::default();
    let asset: AssetId = SequenceIdGenerator::new(820_000).generate();
    let mut document =
        LayoutDocument::new_behavior_document("Events", UiLayoutNode::new("OverlayPanel"));
    let root = document.root;
    let button = document
        .add_node(
            root,
            0,
            UiLayoutNode::new("Button"),
            document.default_slot(root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let bytes = adapter.encode_layout(&document).unwrap();
    let args = BTreeMap::from([
        (
            name("behavior.host_event"),
            SemanticValue::Text("ui.activate".into()),
        ),
        (
            name("behavior.target"),
            SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(asset, button))),
        ),
    ]);
    let owner = blueprint_editor::behavior::behavior_owner_ref(asset.into_raw());
    let ensure = request(
        owner.clone(),
        0,
        "behavior.event_handler_ensure",
        args.clone(),
    );
    let result = adapter.apply_action(asset, &bytes, 0, &ensure).unwrap();
    let after = adapter.decode_layout(&result.bytes).unwrap();
    let behavior = after.behavior.as_ref().unwrap();
    assert_eq!(behavior.definition.handlers.len(), 1);
    assert_eq!(behavior.definition.events.len(), 1);
    assert_eq!(
        behavior.slot.targets.values().next(),
        Some(&UiBehaviorTarget::Widget { node: button })
    );
    assert!(!result.diff.changes.is_empty() && !result.reverse_diff.changes.is_empty());
    let snapshot = adapter.query_snapshot(asset, &result.bytes, 1).unwrap();
    assert!(
        snapshot
            .nodes
            .iter()
            .any(|node| node.reference.kind.as_str() == "blueprint.handler")
    );
    assert!(
        snapshot
            .nodes
            .iter()
            .any(|node| node.reference.kind.as_str() == "blueprint.node")
    );
    assert!(
        snapshot
            .nodes
            .iter()
            .any(|node| node.reference.kind.as_str() == "blueprint.binding")
    );
    let again = adapter
        .apply_action(
            asset,
            &result.bytes,
            1,
            &request(owner.clone(), 1, "behavior.event_handler_ensure", args),
        )
        .unwrap();
    assert_eq!(
        adapter.decode_layout(&again.bytes).unwrap().behavior,
        after.behavior
    );
    assert!(again.diff.changes.is_empty());
    let mut stale = ensure;
    stale.expected_revision = Some(0);
    assert!(
        adapter
            .apply_action(asset, &again.bytes, 2, &stale)
            .is_err()
    );
    let mut wrong = request(owner.clone(), 2, "behavior.ensure", BTreeMap::new());
    wrong.target = blueprint_editor::behavior::behavior_owner_ref(
        SequenceIdGenerator::new(840_000)
            .generate::<AssetId>()
            .into_raw(),
    );
    assert!(
        adapter
            .apply_action(asset, &again.bytes, 2, &wrong)
            .is_err()
    );
    let remove = adapter
        .apply_action(
            asset,
            &again.bytes,
            2,
            &request(owner, 2, "behavior.remove", BTreeMap::new()),
        )
        .unwrap();
    assert!(
        adapter
            .decode_layout(&remove.bytes)
            .unwrap()
            .behavior
            .is_none()
    );
    assert!(!remove.diff.changes.is_empty());
    let mut legacy = document;
    legacy.schema_version = 3;
    let legacy = adapter.encode_layout(&legacy).unwrap();
    assert!(
        adapter
            .apply_action(
                asset,
                &legacy,
                0,
                &request(
                    blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
                    0,
                    "behavior.ensure",
                    BTreeMap::new()
                )
            )
            .is_err()
    );
}

#[test]
fn unsupported_events_and_widget_capabilities_fail_without_creating_behavior() {
    let adapter = crate::UiProjectAdapter::behavior_authoring();
    let registry = WidgetFactoryRegistry::default();
    let asset: AssetId = SequenceIdGenerator::new(850_000).generate();
    let document = LayoutDocument::new_behavior_document("Invalid", UiLayoutNode::new("Label"));
    let bytes = adapter.encode_layout(&document).unwrap();
    for event in ["ui.activate", "ui.unknown", "ui.value_changed"] {
        let action = request(
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            0,
            "behavior.event_handler_ensure",
            BTreeMap::from([
                (
                    name("behavior.host_event"),
                    SemanticValue::Text(event.into()),
                ),
                (
                    name("behavior.target"),
                    SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(
                        asset,
                        document.root,
                    ))),
                ),
            ]),
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        assert!(adapter.decode_layout(&bytes).unwrap().behavior.is_none());
        assert!(
            adapter
                .decode_layout(&bytes)
                .unwrap()
                .validate_tree(&registry, LayoutBudget::default())
                .is_ok()
        );
    }
}

#[test]
fn schema_three_discovers_real_event_payloads_and_required_migration_before_writes() {
    let adapter = crate::UiProjectAdapter::behavior_authoring();
    let registry = WidgetFactoryRegistry::default();
    let asset: AssetId = SequenceIdGenerator::new(850_000).generate();
    let mut document = LayoutDocument::new("Legacy events", UiLayoutNode::new("OverlayPanel"));
    let root = document.root;
    let mut ids = Vec::new();
    for (index, tag) in ["Button", "TextInput", "Label"].into_iter().enumerate() {
        ids.push(
            document
                .add_node(
                    root,
                    index,
                    UiLayoutNode::new(tag),
                    document.default_slot(root, &registry).unwrap(),
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap(),
        );
    }
    let schema = adapter.operation_schema().unwrap();
    let handler = schema
        .operations
        .iter()
        .find(|operation| operation.action.operation.as_str() == "behavior.event_handler_ensure")
        .unwrap();
    let parameter = handler
        .action
        .parameters
        .iter()
        .find(|parameter| parameter.name.as_str() == "behavior.host_event")
        .unwrap();
    assert_eq!(
        parameter.schema.allowed,
        UI_HOST_EVENTS.map(|event| SemanticValue::Text(event.into()))
    );
    let bytes = adapter.encode_layout(&document).unwrap();
    let snapshot = adapter.query_snapshot(asset, &bytes, 7).unwrap();
    assert!(
        !snapshot
            .nodes
            .iter()
            .any(|node| node.reference.kind.as_str() == "behavior.owner")
    );
    let events =
        |node: UiNodeId, key: &str| -> Vec<BTreeMap<cell_semantics::SemanticName, SemanticValue>> {
            let node = snapshot
                .nodes
                .iter()
                .find(|entry| entry.reference == crate::project_adapter::widget_ref(asset, node))
                .unwrap();
            let property = &node.properties[&name(key)];
            assert!(!property.mutable && !property.sensitive);
            let SemanticValue::List(values) = &property.value else {
                panic!("event catalog must be a list")
            };
            values
                .iter()
                .map(|value| {
                    let SemanticValue::Object(value) = value else {
                        panic!("event metadata must be typed")
                    };
                    value.clone()
                })
                .collect()
        };
    let button = events(ids[0], "ui.behavior_events");
    assert_eq!(button.len(), 1);
    assert_eq!(
        button[0][&name("behavior.host_event")],
        SemanticValue::Text("ui.activate".into())
    );
    assert_eq!(
        button[0][&name("behavior.requires_target")],
        SemanticValue::Bool(true)
    );
    assert_eq!(
        button[0][&name("behavior.required_schema")],
        SemanticValue::Integer(4)
    );
    assert_eq!(
        button[0][&name("behavior.required_epoch")],
        SemanticValue::Integer(8)
    );
    assert_eq!(
        button[0][&name("behavior.needs_migration")],
        SemanticValue::Bool(true)
    );
    assert!(events(ids[2], "ui.behavior_events").is_empty());
    let input = events(ids[1], "ui.behavior_events");
    for event in ["ui.value_changed", "ui.submitted"] {
        let event = input
            .iter()
            .find(|entry| entry[&name("behavior.host_event")] == SemanticValue::Text(event.into()))
            .unwrap();
        assert_eq!(
            event[&name("behavior.inputs")],
            SemanticValue::List(vec![SemanticValue::Object(BTreeMap::from([
                (name("behavior.name"), SemanticValue::Text("value".into())),
                (name("behavior.type"), SemanticValue::Text("string".into()))
            ]))])
        );
    }
    let owner = events(root, "ui.behavior_owner_events");
    assert_eq!(owner.len(), 2);
    assert!(
        owner
            .iter()
            .all(|event| event[&name("behavior.requires_target")] == SemanticValue::Bool(false))
    );
    document.schema_version = 4;
    let upgraded = adapter.encode_layout(&document).unwrap();
    let snapshot = adapter.query_snapshot(asset, &upgraded, 8).unwrap();
    let owner = snapshot
        .nodes
        .iter()
        .find(|node| node.reference.kind.as_str() == "behavior.owner")
        .unwrap();
    let SemanticValue::List(events) = &owner.properties[&name("ui.behavior_events")].value else {
        panic!("missing lifecycle catalog")
    };
    assert!(events.iter().all(|event| matches!(event, SemanticValue::Object(fields) if fields[&name("behavior.needs_migration")] == SemanticValue::Bool(false))));
}

#[test]
fn unknown_embedded_fields_are_rejected_before_sparse_cache_accepts_the_image() {
    let (adapter, asset, document, label) = fixture();
    let bytes = adapter.encode_layout(&document).unwrap();
    for path in [
        "behavior",
        "definition",
        "graph",
        "slot",
        "variable",
        "target",
        "initial_value",
        "resource",
    ] {
        let mut image: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let value = match path {
            "behavior" => &mut image["behavior"],
            "definition" => &mut image["behavior"]["definition"],
            "graph" => &mut image["behavior"]["definition"]["graphs"][0],
            "slot" => &mut image["behavior"]["slot"],
            "variable" => &mut image["behavior"]["definition"]["variables"][0],
            "resource" => image["behavior"]["slot"]["resources"]
                .as_object_mut()
                .unwrap()
                .values_mut()
                .next()
                .unwrap(),
            "target" => image["behavior"]["slot"]["targets"]
                .as_object_mut()
                .unwrap()
                .values_mut()
                .next()
                .unwrap(),
            "initial_value" => image["behavior"]["slot"]["initial_values"]
                .as_object_mut()
                .unwrap()
                .values_mut()
                .next()
                .unwrap(),
            _ => unreachable!(),
        };
        value
            .as_object_mut()
            .unwrap()
            .insert("future_behavior_field".into(), serde_json::json!(true));
        let invalid = serde_json::to_vec(&image).unwrap();
        assert!(adapter.decode_layout(&invalid).is_err(), "{path}");
        assert!(
            adapter
                .apply_action(
                    asset,
                    &invalid,
                    0,
                    &property(
                        asset,
                        label,
                        0,
                        "attribute.font-size",
                        SemanticValue::Text("24".into())
                    )
                )
                .is_err(),
            "{path}"
        );
    }
    let accepted = adapter
        .apply_action(
            asset,
            &bytes,
            0,
            &property(
                asset,
                label,
                0,
                "attribute.font-size",
                SemanticValue::Text("24".into()),
            ),
        )
        .unwrap();
    assert_eq!(
        behavior_bytes(&adapter.decode_layout(&accepted.bytes).unwrap()),
        behavior_bytes(&document)
    );
}

#[test]
fn graph_variable_interface_and_initial_edits_delegate_to_shared_owner_reducer() {
    let (adapter, asset, document, _) = fixture();
    let original = adapter.encode_layout(&document).unwrap();
    let definition = document.behavior.as_ref().unwrap().definition.id;
    let root = blueprint_editor::behavior::definition_ref(asset.into_raw(), definition);
    let mut bytes = original.clone();
    for (revision, operation, arguments) in [
        (
            0,
            "behavior.graph_create",
            BTreeMap::from([(name("behavior.name"), SemanticValue::Text("login".into()))]),
        ),
        (
            1,
            "behavior.variable_create",
            BTreeMap::from([
                (name("behavior.name"), SemanticValue::Text("ready".into())),
                (name("behavior.type"), SemanticValue::Text("boolean".into())),
            ]),
        ),
    ] {
        let result = adapter
            .apply_action(
                asset,
                &bytes,
                revision,
                &request(root.clone(), revision, operation, arguments),
            )
            .unwrap();
        assert!(!result.diff.changes.is_empty() && !result.reverse_diff.changes.is_empty());
        bytes = result.bytes;
    }
    let current = adapter.decode_layout(&bytes).unwrap();
    let variable = current
        .behavior
        .as_ref()
        .unwrap()
        .definition
        .variables
        .iter()
        .find(|value| value.name == "ready")
        .unwrap()
        .id;
    let variable_ref =
        blueprint_editor::behavior::member_ref(asset.into_raw(), definition, "variables", variable);
    let boolean_value = SemanticValue::Object(BTreeMap::from([
        (name("behavior.kind"), SemanticValue::Text("boolean".into())),
        (name("behavior.value"), SemanticValue::Bool(true)),
    ]));
    bytes = adapter
        .apply_action(
            asset,
            &bytes,
            2,
            &request(
                variable_ref.clone(),
                2,
                "behavior.slot_initial_set",
                BTreeMap::from([(name("behavior.value"), boolean_value)]),
            ),
        )
        .unwrap()
        .bytes;
    let result = adapter
        .apply_action(
            asset,
            &bytes,
            3,
            &request(
                root.clone(),
                3,
                "behavior.interface_create",
                BTreeMap::from([
                    (name("behavior.name"), SemanticValue::Text("isReady".into())),
                    (
                        name("behavior.kind"),
                        SemanticValue::Text("property".into()),
                    ),
                    (
                        name("behavior.variable"),
                        SemanticValue::Reference(Box::new(variable_ref.clone())),
                    ),
                ]),
            ),
        )
        .unwrap();
    let current = adapter.decode_layout(&result.bytes).unwrap();
    assert_eq!(current.nodes, document.nodes);
    assert_eq!(current.stylesheet, document.stylesheet);
    let behavior = current.behavior.as_ref().unwrap();
    assert_eq!(
        behavior.slot.initial_values[&variable],
        AuthorValue::Boolean(true)
    );
    assert!(
        behavior
            .definition
            .graphs
            .iter()
            .any(|graph| graph.name == "login")
    );
    assert!(
        behavior
            .definition
            .interfaces
            .iter()
            .any(|export| export.name == "isReady" && export.variable == Some(variable))
    );
    let failed = adapter.apply_action(
        asset,
        &result.bytes,
        4,
        &request(variable_ref, 4, "behavior.variable_delete", BTreeMap::new()),
    );
    assert!(
        failed.is_err(),
        "exported variable deletion must not leave dangling interface"
    );
    assert_eq!(adapter.decode_layout(&result.bytes).unwrap(), current);
}

#[test]
fn runtime_event_capabilities_distinguish_protected_values_without_changing_ports() {
    fn runtime_flags(document: &LayoutDocument, target: UiNodeId) -> Vec<(String, bool, String)> {
        let SemanticValue::List(entries) = event_capabilities(document, Some(target)) else {
            panic!()
        };
        entries
            .into_iter()
            .map(|entry| {
                let SemanticValue::Object(props) = entry else {
                    panic!()
                };
                let SemanticValue::Text(event) = &props[&name("behavior.host_event")] else {
                    panic!()
                };
                let SemanticValue::Bool(supported) = props[&name("behavior.runtime_supported")]
                else {
                    panic!()
                };
                let SemanticValue::Text(note) = &props[&name("behavior.runtime_note")] else {
                    panic!()
                };
                (event.clone(), supported, note.clone())
            })
            .collect()
    }
    let (_, asset, mut document, node) = fixture();
    document.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    assert!(
        runtime_flags(&document, node)
            .iter()
            .all(|(_, supported, note)| *supported && note.is_empty())
    );
    for flag in ["true", "1", " YES "] {
        document
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("password".into(), flag.into());
        let flags = runtime_flags(&document, node);
        assert_eq!(flags.len(), 2);
        assert!(flags.iter().all(|(event, supported, note)| matches!(
            event.as_str(),
            "ui.value_changed" | "ui.submitted"
        ) && !supported
            && note.contains("安全宿主")));
        let host = UiBehaviorHost {
            asset: Some(asset),
            document: &document,
        };
        for event in ["ui.value_changed", "ui.submitted"] {
            assert_eq!(
                host.event_schema(event, Some(&UiBehaviorTarget::Widget { node }))
                    .unwrap(),
                vec![EventParameterSpec {
                    name: "value".into(),
                    data_type: PinType::String
                }]
            );
        }
    }
    document.nodes.get_mut(&node).unwrap().tag = "Button".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .remove("password");
    assert_eq!(
        runtime_flags(&document, node),
        vec![("ui.activate".into(), true, String::new())]
    );
}

#[test]
fn existing_password_string_handler_keeps_identity_ports_and_roundtrip() {
    let (adapter, asset, mut document, node) = fixture();
    document.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    let bytes = adapter.encode_layout(&document).unwrap();
    let ensure = request(
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        0,
        "behavior.event_handler_ensure",
        BTreeMap::from([
            (
                name("behavior.host_event"),
                SemanticValue::Text("ui.submitted".into()),
            ),
            (
                name("behavior.target"),
                SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(asset, node))),
            ),
        ]),
    );
    let result = adapter.apply_action(asset, &bytes, 0, &ensure).unwrap();
    let mut protected = adapter.decode_layout(&result.bytes).unwrap();
    let definition = protected.behavior.as_ref().unwrap().definition.clone();
    assert_eq!(
        definition.events[0].parameters[0].data_type,
        PinType::String
    );
    protected
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("password".into(), "true".into());
    let reopened = adapter
        .decode_layout(&adapter.encode_layout(&protected).unwrap())
        .unwrap();
    assert_eq!(reopened.behavior.as_ref().unwrap().definition, definition);
    assert_eq!(
        adapter.encode_layout(&reopened).unwrap(),
        adapter.encode_layout(&protected).unwrap()
    );
    assert_eq!(
        reopened.nodes[&node]
            .attributes
            .get("password")
            .map(String::as_str),
        Some("true")
    );
}

#[test]
fn same_event_reuse_and_unbind_preserve_entry_ports_and_logic() {
    let adapter = crate::UiProjectAdapter::main_event_authoring();
    let registry = WidgetFactoryRegistry::default();
    let asset: AssetId = SequenceIdGenerator::new(98200300).generate();
    let mut document = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    let a = document
        .add_node(
            document.root,
            0,
            UiLayoutNode::new("Button"),
            document.default_slot(document.root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let b = document
        .add_node(
            document.root,
            1,
            UiLayoutNode::new("Button"),
            document.default_slot(document.root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let owner = blueprint_editor::behavior::behavior_owner_ref(asset.into_raw());
    let arguments = |node| {
        BTreeMap::from([
            (
                name("behavior.host_event"),
                SemanticValue::Text("ui.activate".into()),
            ),
            (
                name("behavior.target"),
                SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(asset, node))),
            ),
        ])
    };
    let created = adapter
        .apply_action(
            asset,
            &adapter.encode_layout(&document).unwrap(),
            0,
            &request(
                owner.clone(),
                0,
                "behavior.event_handler_ensure",
                arguments(a),
            ),
        )
        .unwrap();
    let document = adapter.decode_layout(&created.bytes).unwrap();
    let def = document
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let original = def.handlers[0].clone();
    let events = def.events.clone();
    let graphs = def.graphs.clone();
    let original_ref =
        blueprint_editor::behavior::member_ref(asset.into_raw(), def.id, "handlers", original.id);
    let mut args = arguments(b);
    args.insert(
        name("behavior.handler"),
        SemanticValue::Reference(Box::new(original_ref)),
    );
    let bound = adapter
        .apply_action(
            asset,
            &created.bytes,
            1,
            &request(owner, 1, "behavior.event_handler_bind", args),
        )
        .unwrap();
    let document = adapter.decode_layout(&bound.bytes).unwrap();
    let def = document
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    assert_eq!(def.events, events);
    assert_eq!(def.graphs, graphs);
    assert_eq!(def.handlers.len(), 2);
    assert_eq!(def.handlers[1].entry, original.entry);
    assert_ne!(def.handlers[1].target, original.target);
    let remove = blueprint_editor::behavior::member_ref(
        asset.into_raw(),
        def.id,
        "handlers",
        def.handlers[1].id,
    );
    let unbound = adapter
        .apply_action(
            asset,
            &bound.bytes,
            2,
            &request(remove, 2, "behavior.handler_remove", BTreeMap::new()),
        )
        .unwrap();
    let document = adapter.decode_layout(&unbound.bytes).unwrap();
    let def = document
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    assert_eq!(def.handlers, vec![original]);
    assert_eq!(def.events, events);
    assert_eq!(def.graphs, graphs);
    let event = def.events[0].clone();
    let remaining = def.handlers[0].clone();
    let definition = def.id;
    let main = def.main_event_graph.unwrap();
    let remove = blueprint_editor::behavior::member_ref(
        asset.into_raw(),
        definition,
        "handlers",
        remaining.id,
    );
    let orphan = adapter
        .apply_action(
            asset,
            &unbound.bytes,
            3,
            &request(remove, 3, "behavior.handler_remove", BTreeMap::new()),
        )
        .unwrap();
    let orphan_doc = adapter.decode_layout(&orphan.bytes).unwrap();
    assert_eq!(
        event_reuse_paths(&orphan_doc, "ui.activate", Some(b)).len(),
        1
    );
    let mut args = arguments(b);
    args.insert(
        name("behavior.event"),
        SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
            asset.into_raw(),
            definition,
            "events",
            event.id,
        ))),
    );
    args.insert(
        name("behavior.entry"),
        SemanticValue::Reference(Box::new(blueprint_editor::node_semantic_ref(
            asset.into_raw(),
            blueprint_editor::GraphTarget::Definition {
                definition,
                graph: main,
            },
            event.entry.unwrap(),
        ))),
    );
    let rebound = adapter
        .apply_action(
            asset,
            &orphan.bytes,
            4,
            &request(
                blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
                4,
                "behavior.event_handler_bind",
                args,
            ),
        )
        .unwrap();
    let rebound_doc = adapter.decode_layout(&rebound.bytes).unwrap();
    let def = rebound_doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    assert_eq!(def.handlers.len(), 1);
    assert_eq!(def.handlers[0].event, event.id);
    assert_eq!(def.handlers[0].entry, event.entry.unwrap());
    assert_eq!(def.events[0].parameters, event.parameters);
    assert_eq!(def.graphs, graphs);
}

#[test]
fn owner_widget_getter_creates_complete_candidate_and_rejects_foreign_target() {
    let (adapter, asset, document, widget) = fixture();
    let behavior = document.behavior.as_ref().unwrap();
    let graph = blueprint_editor::GraphTarget::Definition {
        definition: behavior.definition.id,
        graph: behavior.definition.graphs[0].id,
    };
    let bytes = adapter.encode_layout(&document).unwrap();
    for operation in ["ui.get_value", "ui.get_text"] {
        let make = |target| {
            request(
                blueprint_editor::graph_semantic_ref(asset.into_raw(), graph),
                0,
                "behavior.host_node_create",
                BTreeMap::from([
                    (
                        name("behavior.operation"),
                        SemanticValue::Text(operation.into()),
                    ),
                    (
                        name("behavior.target"),
                        SemanticValue::Reference(Box::new(target)),
                    ),
                ]),
            )
        };
        let result = adapter
            .apply_action(
                asset,
                &bytes,
                0,
                &make(crate::project_adapter::widget_ref(asset, widget)),
            )
            .unwrap();
        let decoded = adapter.decode_layout(&result.bytes).unwrap();
        let behavior = decoded.behavior.as_ref().unwrap();
        let data = &behavior.definition.graphs[0].data;
        assert_eq!(data.nodes.len(), 2);
        assert_eq!(data.connections.len(), 1);
        assert_eq!(data.nodes[0].template, NodeTemplate::GetBinding);
        assert_eq!(data.nodes[1].template, NodeTemplate::HostQuery);
        assert_eq!(behavior.slot.targets.len(), 2);
        assert!(!result.diff.changes.is_empty());
        assert_eq!(
            adapter
                .decode_layout(&adapter.encode_layout(&decoded).unwrap())
                .unwrap(),
            decoded
        );
        let foreign = SequenceIdGenerator::new(997_000).generate();
        assert!(
            adapter
                .apply_action(
                    asset,
                    &bytes,
                    0,
                    &make(crate::project_adapter::widget_ref(foreign, widget))
                )
                .is_err()
        );
        assert_eq!(adapter.decode_layout(&bytes).unwrap(), document);
    }
}

#[test]
fn parameter_event_outputs_use_widget_types_and_legacy_ensure_stays_identical() {
    let adapter = crate::UiProjectAdapter::event_output_authoring();
    for (tag, ty) in [
        ("Slider", PinType::Number),
        ("Checkbox", PinType::Boolean),
        ("TextInput", PinType::String),
    ] {
        let asset: AssetId = SequenceIdGenerator::new(999_000).generate();
        let mut document = adapter
            .decode_layout(&adapter.create_document(asset).unwrap())
            .unwrap();
        let registry = WidgetFactoryRegistry::default();
        let root = document.root;
        let node = document
            .add_node(
                root,
                0,
                UiLayoutNode::new(tag),
                document.default_slot(root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let bytes = adapter.encode_layout(&document).unwrap();
        let mut args = BTreeMap::from([
            (
                name("behavior.host_event"),
                SemanticValue::Text("ui.value_changed".into()),
            ),
            (
                name("behavior.target"),
                SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(asset, node))),
            ),
        ]);
        let owner = blueprint_editor::behavior::behavior_owner_ref(asset.into_raw());
        let legacy = adapter
            .apply_action(
                asset,
                &bytes,
                0,
                &request(
                    owner.clone(),
                    0,
                    "behavior.event_handler_ensure",
                    args.clone(),
                ),
            )
            .unwrap();
        let legacy_doc = adapter.decode_layout(&legacy.bytes).unwrap();
        args.insert(name("behavior.event_outputs"), SemanticValue::Bool(true));
        let unchanged = adapter
            .apply_action(
                asset,
                &legacy.bytes,
                1,
                &request(
                    owner.clone(),
                    1,
                    "behavior.event_handler_ensure",
                    args.clone(),
                ),
            )
            .unwrap();
        assert_eq!(adapter.decode_layout(&unchanged.bytes).unwrap(), legacy_doc);
        assert!(unchanged.diff.changes.is_empty());
        let fresh = adapter
            .apply_action(
                asset,
                &bytes,
                0,
                &request(owner, 0, "behavior.event_handler_ensure", args),
            )
            .unwrap();
        let result = adapter.decode_layout(&fresh.bytes).unwrap();
        let definition = result
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        assert_eq!(blueprint_editor::required_behavior_epoch(definition), 13);
        let handler = &definition.handlers[0];
        let event = &definition.events[0];
        let entry = definition
            .graph(handler.graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == handler.entry)
            .unwrap();
        assert_eq!(entry.pin_count(), 2);
        let value = entry.pin(1).unwrap();
        assert_eq!(value.label, "Value");
        assert_eq!(value.data_type, ty);
        assert_eq!(value.port, Some(event.parameters[0].id));
        assert_eq!(
            adapter
                .decode_layout(&adapter.encode_layout(&result).unwrap())
                .unwrap(),
            result
        );
    }
}
#[test]
fn widget_getter_rejects_container_and_protected_value_without_changing_author() {
    let (adapter, asset, mut document, widget) = fixture();
    for protected in [false, true] {
        if protected {
            document.nodes.get_mut(&widget).unwrap().tag = "TextInput".into();
            document
                .nodes
                .get_mut(&widget)
                .unwrap()
                .attributes
                .insert("password".into(), "true".into());
        }
        let target = if protected { widget } else { document.root };
        let definition = &document.behavior.as_ref().unwrap().definition;
        let graph = blueprint_editor::GraphTarget::Definition {
            definition: definition.id,
            graph: definition.graphs[0].id,
        };
        let bytes = adapter.encode_layout(&document).unwrap();
        let action = request(
            blueprint_editor::graph_semantic_ref(asset.into_raw(), graph),
            0,
            "behavior.host_node_create",
            BTreeMap::from([
                (
                    name("behavior.operation"),
                    SemanticValue::Text("ui.get_value".into()),
                ),
                (
                    name("behavior.target"),
                    SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(
                        asset, target,
                    ))),
                ),
            ]),
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
        assert_eq!(adapter.decode_layout(&bytes).unwrap(), document);
    }
}

#[test]
fn protected_widget_getter_recognizes_eui_boolean_aliases() {
    let mut node = UiLayoutNode::new("TextInput");
    for value in ["true", "TRUE", "1", " yes "] {
        node.attributes.insert("password".into(), value.into());
        assert!(!widget_getter_supported(
            &node,
            blueprint_definition::HostOperation::UiGetValue
        ));
        assert!(!widget_getter_supported(
            &node,
            blueprint_definition::HostOperation::UiGetText
        ));
    }
}

#[test]
fn getter_reuses_exact_existing_binding_and_source_without_duplicate_reference() {
    let (adapter, asset, document, widget) = fixture();
    let definition = &document.behavior.as_ref().unwrap().definition;
    let graph = blueprint_editor::GraphTarget::Definition {
        definition: definition.id,
        graph: definition.graphs[0].id,
    };
    let original = adapter
        .apply_action(
            asset,
            &adapter.encode_layout(&document).unwrap(),
            0,
            &request(
                blueprint_editor::graph_semantic_ref(asset.into_raw(), graph),
                0,
                "behavior.host_node_create",
                BTreeMap::from([
                    (
                        name("behavior.operation"),
                        SemanticValue::Text("ui.get_value".into()),
                    ),
                    (
                        name("behavior.target"),
                        SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(
                            asset, widget,
                        ))),
                    ),
                ]),
            ),
        )
        .unwrap();
    let before = adapter.decode_layout(&original.bytes).unwrap();
    let behavior = before.behavior.as_ref().unwrap();
    let source = &behavior.definition.graphs[0].data.nodes[0];
    let NodeProperty::Binding(Some(binding)) = source.property else {
        panic!("GetBinding required")
    };
    let mut args = BTreeMap::from([
        (
            name("behavior.operation"),
            SemanticValue::Text("ui.get_text".into()),
        ),
        (
            name("behavior.binding"),
            SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                asset.into_raw(),
                definition.id,
                "bindings",
                binding,
            ))),
        ),
        (
            name("behavior.source_node"),
            SemanticValue::Reference(Box::new(blueprint_editor::node_semantic_ref(
                asset.into_raw(),
                graph,
                source.id,
            ))),
        ),
        (
            name("behavior.target"),
            SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(asset, widget))),
        ),
        (name("blueprint.position_x"), SemanticValue::Number(520.)),
        (name("blueprint.position_y"), SemanticValue::Number(-80.)),
    ]);
    let make = |args| {
        request(
            blueprint_editor::graph_semantic_ref(asset.into_raw(), graph),
            1,
            "behavior.host_node_create",
            args,
        )
    };
    let result = adapter
        .apply_action(asset, &original.bytes, 1, &make(args.clone()))
        .unwrap();
    let after = adapter.decode_layout(&result.bytes).unwrap();
    let retained = after.behavior.as_ref().unwrap();
    assert_eq!(retained.slot, behavior.slot);
    assert_eq!(retained.definition.bindings, behavior.definition.bindings);
    let data = &retained.definition.graphs[0].data;
    assert_eq!(
        &data.nodes[..2],
        &behavior.definition.graphs[0].data.nodes[..]
    );
    assert_eq!(data.nodes.len(), 3);
    assert_eq!(data.nodes[2].position, [520., -80.]);
    assert_eq!(data.connections.len(), 2);
    assert_eq!(
        data.connections[0],
        behavior.definition.graphs[0].data.connections[0]
    );
    assert_eq!(data.connections[1].from_node, source.id);
    assert_eq!(
        adapter
            .decode_layout(&adapter.encode_layout(&after).unwrap())
            .unwrap(),
        after
    );
    let foreign: AssetId = SequenceIdGenerator::new(1_010_000).generate();
    args.insert(
        name("behavior.target"),
        SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(
            foreign, widget,
        ))),
    );
    assert!(
        adapter
            .apply_action(asset, &original.bytes, 1, &make(args.clone()))
            .is_err()
    );
    args.remove(&name("behavior.target"));
    args.insert(
        name("behavior.source_node"),
        SemanticValue::Reference(Box::new(blueprint_editor::node_semantic_ref(
            asset.into_raw(),
            graph,
            behavior.definition.graphs[0].data.nodes[1].id,
        ))),
    );
    assert!(
        adapter
            .apply_action(asset, &original.bytes, 1, &make(args.clone()))
            .is_err()
    );
    args.remove(&name("behavior.source_node"));
    args.remove(&name("blueprint.position_y"));
    assert!(
        adapter
            .apply_action(asset, &original.bytes, 1, &make(args))
            .is_err()
    );
    assert_eq!(adapter.decode_layout(&original.bytes).unwrap(), before);
}

#[test]
fn deleting_widget_keeps_parameter_event_and_getter_ids_saveable_but_rejects_invalid_unbound_schema()
 {
    let adapter = crate::UiProjectAdapter::event_output_authoring();
    let asset: AssetId = SequenceIdGenerator::new(1_011_000).generate();
    let mut document = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    let registry = WidgetFactoryRegistry::default();
    let root = document.root;
    let widget = document
        .add_node(
            root,
            0,
            UiLayoutNode::new("Slider"),
            document.default_slot(root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let result = adapter
        .apply_action(
            asset,
            &adapter.encode_layout(&document).unwrap(),
            0,
            &request(
                blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
                0,
                "behavior.event_handler_ensure",
                BTreeMap::from([
                    (
                        name("behavior.host_event"),
                        SemanticValue::Text("ui.value_changed".into()),
                    ),
                    (name("behavior.event_outputs"), SemanticValue::Bool(true)),
                    (
                        name("behavior.target"),
                        SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(
                            asset, widget,
                        ))),
                    ),
                ]),
            ),
        )
        .unwrap();
    let with_event = adapter.decode_layout(&result.bytes).unwrap();
    let definition = with_event
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let graph = blueprint_editor::GraphTarget::Definition {
        definition: definition.id,
        graph: definition.graphs[0].id,
    };
    let result = adapter
        .apply_action(
            asset,
            &result.bytes,
            1,
            &request(
                blueprint_editor::graph_semantic_ref(asset.into_raw(), graph),
                1,
                "behavior.host_node_create",
                BTreeMap::from([
                    (
                        name("behavior.operation"),
                        SemanticValue::Text("ui.get_value".into()),
                    ),
                    (
                        name("behavior.target"),
                        SemanticValue::Reference(Box::new(crate::project_adapter::widget_ref(
                            asset, widget,
                        ))),
                    ),
                ]),
            ),
        )
        .unwrap();
    let mut document = adapter.decode_layout(&result.bytes).unwrap();
    let before = document.clone();
    document
        .delete_subtree(widget, &registry, LayoutBudget::default())
        .unwrap();
    assert_eq!(
        document.attachment.as_ref().unwrap().inline_definition(),
        before.attachment.as_ref().unwrap().inline_definition()
    );
    assert!(
        document
            .attachment
            .as_ref()
            .unwrap()
            .slot
            .targets
            .is_empty()
    );
    assert_eq!(
        adapter
            .decode_layout(&adapter.encode_layout(&document).unwrap())
            .unwrap(),
        document
    );
    let unbound = document.clone();
    // A retained declaration is not permission to invent a new host vocabulary.
    let definition = document
        .attachment
        .as_mut()
        .unwrap()
        .source
        .inline_definition_mut()
        .unwrap();
    definition.handlers[0].host_event = "ui.unknown".into();
    assert!(adapter.encode_layout(&document).is_err());
    document = unbound.clone();
    document
        .attachment
        .as_mut()
        .unwrap()
        .source
        .inline_definition_mut()
        .unwrap()
        .events[0]
        .parameters[0]
        .data_type = PinType::Color;
    assert!(adapter.encode_layout(&document).is_err());
    document = unbound;
    let binding = document
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .handlers[0]
        .target
        .unwrap();
    document
        .attachment
        .as_mut()
        .unwrap()
        .slot
        .targets
        .insert(binding, UiBehaviorTarget::Widget { node: widget });
    assert!(adapter.encode_layout(&document).is_err());
}

#[test]
fn replacing_content_retires_old_widget_target_without_changing_definition() {
    let (adapter, _, mut document, widget) = fixture();
    document.nodes.get_mut(&document.root).unwrap().tag = "ScrollView".into();
    document.nodes.get_mut(&document.root).unwrap().children[0].slot =
        crate::layout_document::StoredSlot::Content {};
    let definition = document.behavior.as_ref().unwrap().definition.clone();
    let registry = WidgetFactoryRegistry::default();
    let new_widget = document
        .replace_content(
            document.root,
            UiLayoutNode::new("Label"),
            None,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    assert_ne!(new_widget, widget);
    assert!(!document.nodes.contains_key(&widget));
    assert!(document.behavior.as_ref().unwrap().slot.targets.is_empty());
    assert_eq!(document.behavior.as_ref().unwrap().definition, definition);
    assert_eq!(
        adapter
            .decode_layout(&adapter.encode_layout(&document).unwrap())
            .unwrap(),
        document
    );
}

#[test]
fn unbound_submitted_schema_uses_actual_registered_widget_capabilities() {
    let (_, _, document, _) = fixture();
    let host = UiBehaviorHost {
        asset: None,
        document: &document,
    };
    let port = |data_type| {
        vec![PortDeclaration {
            id: SequenceIdGenerator::new(1_012_000).generate(),
            name: "value".into(),
            data_type,
        }]
    };
    // InputNumber declares Submitted as well as TextInput; preserve both shapes.
    assert!(
        host.validate_unbound_event("ui.submitted", &port(PinType::Number))
            .is_ok()
    );
    assert!(
        host.validate_unbound_event("ui.submitted", &port(PinType::String))
            .is_ok()
    );
    assert!(
        host.validate_unbound_event("ui.submitted", &port(PinType::Boolean))
            .is_err()
    );
    assert!(
        host.validate_unbound_event("ui.unknown", &port(PinType::Number))
            .is_err()
    );
    assert!(
        host.validate_unbound_event("ui.value_changed", &[])
            .is_err()
    );
}

#[test]
fn shared_required_local_mapping_can_be_unbound_but_existing_targets_stay_strict() {
    let (_, _, document, widget) = fixture();
    let host = UiBehaviorHost {
        asset: None,
        document: &document,
    };
    let behavior = document.behavior.as_ref().unwrap();
    let binding = *behavior.slot.targets.keys().next().unwrap();
    let mut attachment = BehaviorAttachment::from_inline(
        SequenceIdGenerator::new(1_013_000).generate(),
        behavior.clone(),
    );
    attachment.slot.resources.clear();
    attachment.slot.targets.clear();
    let requirements = LibraryRequirements {
        host_kind: LibraryHostKind::Ui,
        bindings: BTreeMap::from([(
            binding,
            BindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            },
        )]),
    };
    let descriptors = cell_project::ProjectDomainDescriptors::default();
    let check = |attachment: &BehaviorAttachment<UiBehaviorResource, UiBehaviorTarget>,
                 requirements| {
        blueprint_editor::attachment_authoring::validate_attachment_binding_requirements(
            attachment,
            requirements,
            &descriptors,
            &host,
            |resource| resource.clone(),
        )
    };
    assert_eq!(
        check(&attachment, &requirements).unwrap(),
        cell_project::ProjectDomainRelationCheck::Complete
    );
    attachment
        .slot
        .targets
        .insert(binding, UiBehaviorTarget::Widget { node: widget });
    assert_eq!(
        check(&attachment, &requirements).unwrap(),
        cell_project::ProjectDomainRelationCheck::Complete
    );
    let wrong_category = LibraryRequirements {
        host_kind: LibraryHostKind::Ui,
        bindings: BTreeMap::from([(
            binding,
            BindingRequirement::Local {
                object_kind: ObjectKind::Entity,
            },
        )]),
    };
    assert!(check(&attachment, &wrong_category).is_err());
    attachment.slot.targets.insert(
        binding,
        UiBehaviorTarget::Widget {
            node: SequenceIdGenerator::new(1_014_000).generate(),
        },
    );
    assert!(check(&attachment, &requirements).is_err());
}

#[test]
fn formal_local_reference_rejects_foreign_and_resource_private_anchor() {
    let (_, asset, mut document, widget) = fixture();
    let mut ids = SequenceIdGenerator::new(9_820_000);
    document.schema_version = 5;
    document.attachment = Some(BehaviorAttachment::from_inline(
        ids.generate(),
        document.behavior.take().unwrap(),
    ));
    let definition = document
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let graph = blueprint_editor::GraphTarget::Definition {
        definition: definition.id,
        graph: definition.graphs[0].id,
    };
    let mut resource = UiLayoutNode::new(crate::resource_instance::RESOURCE_INSTANCE_TAG);
    let anchor = resource.id;
    resource.resource_instance = Some(crate::resource_instance::UiResourceInstance {
        instance: ids.generate(),
        resource: cell_project::ProjectDomainAssetReference {
            asset: ids.generate(),
            expected_kind: Some(db::AssetKind::Custom("ui".into())),
            pinned_revision: None,
        },
        properties: BTreeMap::new(),
    });
    document
        .add_node(
            document.root,
            1,
            resource,
            eui::layout::OverlaySlot::default().into(),
            &WidgetFactoryRegistry::default(),
            LayoutBudget::default(),
        )
        .unwrap();
    let adapter = crate::UiProjectAdapter::composition_authoring();
    let bytes = adapter.encode_layout(&document).unwrap();
    let make = |target| {
        request(
            blueprint_editor::graph_semantic_ref(asset.into_raw(), graph),
            0,
            "behavior.local_reference_create",
            BTreeMap::from([
                (
                    name("behavior.name"),
                    SemanticValue::Text("引用控件".into()),
                ),
                (
                    name("behavior.target"),
                    SemanticValue::Reference(Box::new(target)),
                ),
                (name("blueprint.position_x"), SemanticValue::Number(40.)),
                (name("blueprint.position_y"), SemanticValue::Number(80.)),
            ]),
        )
    };
    let foreign: AssetId = ids.generate();
    for target in [
        crate::project_adapter::widget_ref(foreign, widget),
        crate::project_adapter::widget_ref(asset, anchor),
    ] {
        assert!(
            adapter
                .apply_action(asset, &bytes, 0, &make(target))
                .is_err()
        );
        assert_eq!(adapter.decode_layout(&bytes).unwrap(), document);
    }
    assert!(
        adapter
            .apply_action(
                asset,
                &bytes,
                0,
                &make(crate::project_adapter::widget_ref(asset, widget))
            )
            .is_ok()
    );
}
