use super::*;
use crate::layout_document::IntoStoredSlot;
use crate::layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode};
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use eui::WidgetFactoryRegistry;

fn name(value: &str) -> cell_semantics::SemanticName {
    value.parse().unwrap()
}
fn fixture() -> (crate::UiProjectAdapter, AssetId, LayoutDocument, UiNodeId) {
    let adapter = crate::UiProjectAdapter::new();
    let mut document = LayoutDocument::new("Current UI", UiLayoutNode::new("OverlayPanel"));
    let node = UiLayoutNode::new("Label");
    let id = node.id;
    document
        .add_node(
            document.root,
            0,
            node,
            eui::OverlaySlot::default().into_stored(),
            &WidgetFactoryRegistry::default(),
            Default::default(),
        )
        .unwrap();
    (
        adapter,
        SequenceIdGenerator::new(780_000).generate(),
        document,
        id,
    )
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

#[test]
fn plot_point_dragged_requires_a_plot_and_preserves_the_unbound_signature() {
    let (_, _, mut document, node) = fixture();
    let event = "plot.point_dragged";
    let target = UiBehaviorTarget::Widget { node };
    let host = UiBehaviorHost {
        asset: None,
        document: &document,
    };
    assert!(host.event_schema(event, Some(&target)).is_err());
    document.nodes.get_mut(&node).unwrap().tag = "Plot".into();
    let host = UiBehaviorHost {
        asset: None,
        document: &document,
    };
    assert!(UI_HOST_EVENTS.contains(&event));
    assert!(host.event_schema(event, None).is_err());
    let schema = host.event_schema(event, Some(&target)).unwrap();
    assert_eq!(
        schema
            .iter()
            .map(|p| (p.name.as_str(), p.data_type))
            .collect::<Vec<_>>(),
        [
            ("id", PinType::String),
            ("x", PinType::Number),
            ("y", PinType::Number)
        ]
    );
    let mut ids = SequenceIdGenerator::new(1_024_000);
    let mut ports = schema
        .into_iter()
        .map(|p| PortDeclaration {
            id: ids.generate(),
            name: p.name,
            data_type: p.data_type,
        })
        .collect::<Vec<_>>();
    host.validate_unbound_event(event, &ports).unwrap();
    assert!(
        host.validate_unbound_event("plot.viewport_changed", &ports)
            .is_err()
    );
    ports[0].data_type = PinType::Name;
    assert!(host.validate_unbound_event(event, &ports).is_err());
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

fn author_request(
    _asset: AssetId,
    revision: u64,
    target: SemanticRef,
    operation: &str,
    args: Vec<(&str, SemanticValue)>,
) -> cell_semantics::SemanticActionRequest {
    cell_semantics::SemanticActionRequest {
        request_id: SequenceIdGenerator::new(790_000).generate(),
        target,
        operation: name(operation),
        arguments: args.into_iter().map(|(k, v)| (name(k), v)).collect(),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
#[test]
fn current_attachment_font_edits_preserve_full_image_and_reject_foreign_stale_refs() {
    use cell_project::ProjectDomainAdapter;
    let (adapter, asset, document, label) = fixture();
    let initial = adapter.encode_layout(&document).unwrap();
    let ensured = adapter
        .apply_action(
            asset,
            &initial,
            0,
            &author_request(
                asset,
                0,
                blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
                "behavior.ensure",
                vec![],
            ),
        )
        .unwrap();
    let document = adapter.decode_layout(&ensured.bytes).unwrap();
    let before = document.attachment.clone().unwrap();
    let request = author_request(
        asset,
        1,
        crate::widget_ref(asset, label),
        "ui.property_set",
        vec![
            (
                "ui.property_name",
                SemanticValue::Text("attribute.font-size".into()),
            ),
            ("ui.property_value", SemanticValue::Text("24".into())),
        ],
    );
    let edited = adapter
        .apply_action(asset, &ensured.bytes, 1, &request)
        .unwrap();
    let after = adapter.decode_layout(&edited.bytes).unwrap();
    assert_eq!(after.attachment, Some(before));
    assert_eq!(after.nodes[&label].attributes["font-size"], "24");
    assert_eq!(adapter.font_edit_stats().sparse_edits, 1);
    assert!(
        adapter
            .apply_action(asset, &edited.bytes, 2, &request)
            .is_err()
    );
    let mut foreign = request;
    foreign.expected_revision = Some(2);
    foreign.target = crate::widget_ref(SequenceIdGenerator::new(790_001).generate(), label);
    assert!(
        adapter
            .apply_action(asset, &edited.bytes, 2, &foreign)
            .is_err()
    );
    assert_eq!(adapter.encode_layout(&after).unwrap(), edited.bytes);
}
#[test]
fn current_event_handlers_use_shared_entry_and_deleting_target_retains_definition() {
    use cell_project::ProjectDomainAdapter;
    let (adapter, asset, mut document, button) = fixture();
    document.nodes.get_mut(&button).unwrap().tag = "Button".into();
    let initial = adapter.encode_layout(&document).unwrap();
    let request = author_request(
        asset,
        0,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.event_handler_ensure",
        vec![
            (
                "behavior.host_event",
                SemanticValue::Text("ui.activate".into()),
            ),
            (
                "behavior.target",
                SemanticValue::Reference(Box::new(crate::widget_ref(asset, button))),
            ),
        ],
    );
    let added = adapter.apply_action(asset, &initial, 0, &request).unwrap();
    let mut current = adapter.decode_layout(&added.bytes).unwrap();
    let attachment = current.attachment.clone().unwrap();
    let def = attachment.inline_definition().unwrap();
    assert_eq!(def.handlers.len(), 1);
    assert_eq!(Some(def.handlers[0].graph), def.main_event_graph);
    assert!(event_handler_entry(&current, "ui.activate", Some(button)).is_some());
    let mut repeated = request.clone();
    repeated.expected_revision = Some(1);
    let again = adapter
        .apply_action(asset, &added.bytes, 1, &repeated)
        .unwrap();
    assert_eq!(
        adapter.decode_layout(&again.bytes).unwrap().attachment,
        current.attachment
    );
    current
        .delete_subtree(
            button,
            &WidgetFactoryRegistry::default(),
            Default::default(),
        )
        .unwrap();
    let retired = current.attachment.as_ref().unwrap();
    assert!(retired.slot.targets.is_empty());
    assert_eq!(retired.inline_definition(), attachment.inline_definition());
    let saved = adapter.encode_layout(&current).unwrap();
    assert_eq!(adapter.decode_layout(&saved).unwrap(), current);
    let mut forged = request;
    forged.target = crate::widget_ref(asset, button);
    assert!(adapter.apply_action(asset, &initial, 0, &forged).is_err());
}
#[test]
fn sparse_font_candidate_preserves_public_slots_and_typed_resource_instances() {
    use crate::resource_instance::*;
    use cell_project::ProjectDomainAdapter;
    let (adapter, asset, mut document, label) = fixture();
    let mut ids = SequenceIdGenerator::new(798_000);
    let slot: crate::UiPublicSlotId = ids.generate();
    document.public_slots.insert(
        slot,
        UiPublicSlot {
            id: slot,
            name: "body".into(),
            target: document.root,
            layout: UiSlotLayout::Overlay,
            cardinality: UiSlotCardinality::Multiple,
        },
    );
    let mut resource = UiLayoutNode::new("OverlayPanel");
    resource.tag = RESOURCE_INSTANCE_TAG.into();
    resource.resource_instance = Some(UiResourceInstance {
        instance: ids.generate(),
        resource: UiBehaviorResource {
            asset: ids.generate(),
            expected_kind: Some(db::AssetKind::Custom("ui".into())),
            pinned_revision: Some(ids.generate()),
        },
        properties: Default::default(),
    });
    let resource_id = resource.id;
    document
        .add_node(
            document.root,
            1,
            resource,
            eui::OverlaySlot::default().into_stored(),
            &WidgetFactoryRegistry::default(),
            Default::default(),
        )
        .unwrap();
    let bytes = adapter.encode_layout(&document).unwrap();
    let req = author_request(
        asset,
        0,
        crate::widget_ref(asset, label),
        "ui.property_set",
        vec![
            (
                "ui.property_name",
                SemanticValue::Text("attribute.font-size".into()),
            ),
            ("ui.property_value", SemanticValue::Text("18".into())),
        ],
    );
    let next = adapter.apply_action(asset, &bytes, 0, &req).unwrap();
    let decoded = adapter.decode_layout(&next.bytes).unwrap();
    assert_eq!(decoded.public_slots, document.public_slots);
    assert_eq!(decoded.nodes[&resource_id], document.nodes[&resource_id]);
    assert_eq!(adapter.encode_layout(&decoded).unwrap(), next.bytes);
}

use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use cell_semantics::SemanticActionRequest;
fn attached_fixture() -> (crate::UiProjectAdapter, AssetId, LayoutDocument, UiNodeId) {
    let adapter = crate::UiProjectAdapter::new();
    let registry = WidgetFactoryRegistry::default();
    let mut ids = SequenceIdGenerator::new(780_000);
    let asset = ids.generate();
    let mut document = LayoutDocument::new("Embedded", UiLayoutNode::new("OverlayPanel"));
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
    let behavior = UiEmbeddedBehavior {
        definition: BlueprintDefinition {
            library_imports: Vec::new(),
            main_event_graph: None,
            types: Vec::new(),
            id: ids.generate(),
            graphs: vec![GraphDefinition {
                locals: Vec::new(),
                id: ids.generate(),
                name: "main".into(),
                data: GraphData {
                    presentation: Default::default(),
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
                purity: Default::default(),
                visibility: Default::default(),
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
    };
    document.attachment = Some(BehaviorAttachment::from_inline(ids.generate(), behavior));
    (adapter, asset, document, label)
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
    serde_json::to_vec(&embedded(document)).unwrap()
}

fn embedded(document: &LayoutDocument) -> UiEmbeddedBehavior {
    let attachment = document.attachment.as_ref().unwrap();
    UiEmbeddedBehavior {
        definition: attachment.inline_definition().unwrap().clone(),
        slot: attachment.slot.clone(),
    }
}
#[test]
fn sparse_font_and_batch_properties_preserve_entire_behavior_image() {
    let (adapter, asset, document, label) = attached_fixture();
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
    assert_eq!(
        after.schema_version,
        crate::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
    );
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
        vec![(label, slot.into_stored())],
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
    let (adapter, _, mut document, label) = attached_fixture();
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
    let retained = embedded(&document);
    let original = embedded(&before);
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
    let (adapter, asset, document, label) = attached_fixture();
    let bytes = adapter.encode_layout(&document).unwrap();
    let embedded_source = embedded(&document);
    let reference = embedded_source.slot.resources.values().next().unwrap();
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
    let behavior = embedded(&copied);
    assert_ne!(behavior.definition.id, embedded(&document).definition.id);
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
fn graph_variable_interface_and_initial_edits_delegate_to_shared_owner_reducer() {
    let (adapter, asset, document, _) = attached_fixture();
    let original = adapter.encode_layout(&document).unwrap();
    let definition = embedded(&document).definition.id;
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
    let variable = embedded(&current)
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
    let behavior = embedded(&current);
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
fn existing_password_string_handler_keeps_identity_ports_and_roundtrip() {
    let (adapter, asset, mut document, node) = attached_fixture();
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
    let definition = embedded(&protected).definition.clone();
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
    assert_eq!(embedded(&reopened).definition, definition);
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
fn owner_widget_getter_creates_complete_candidate_and_rejects_foreign_target() {
    let (adapter, asset, document, widget) = attached_fixture();
    let behavior = embedded(&document);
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
        let behavior = embedded(&decoded);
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
fn widget_getter_rejects_container_and_protected_value_without_changing_author() {
    let (adapter, asset, mut document, widget) = attached_fixture();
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
        let definition = &embedded(&document).definition;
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
    let (adapter, asset, document, widget) = attached_fixture();
    let definition = &embedded(&document).definition;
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
    let behavior = embedded(&before);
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
    let retained = embedded(&after);
    assert_eq!(retained.slot, behavior.slot);
    assert_eq!(retained.definition.bindings, behavior.definition.bindings);
    let data = &retained.definition.graphs[0].data;
    assert_eq!(
        &data.nodes[..2],
        &behavior.definition.graphs[0].data.nodes[..]
    );
    assert_eq!(data.nodes.len(), 3);
    assert_eq!(
        data.node_presentation(&data.nodes[2]).position,
        [520., -80.]
    );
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
fn replacing_content_retires_old_widget_target_without_changing_definition() {
    let (adapter, _, mut document, widget) = attached_fixture();
    document.nodes.get_mut(&document.root).unwrap().tag = "ScrollView".into();
    document.nodes.get_mut(&document.root).unwrap().children[0].slot =
        crate::layout_document::StoredSlot::Content {};
    let definition = embedded(&document).definition.clone();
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
    assert!(embedded(&document).slot.targets.is_empty());
    assert_eq!(embedded(&document).definition, definition);
    assert_eq!(
        adapter
            .decode_layout(&adapter.encode_layout(&document).unwrap())
            .unwrap(),
        document
    );
}

#[test]
fn shared_required_local_mapping_can_be_unbound_but_existing_targets_stay_strict() {
    let (_, _, document, widget) = attached_fixture();
    let host = UiBehaviorHost {
        asset: None,
        document: &document,
    };
    let behavior = embedded(&document);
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
    let (_, asset, mut document, widget) = attached_fixture();
    let mut ids = SequenceIdGenerator::new(9_820_000);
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
            eui::layout::OverlaySlot::default().into_stored(),
            &WidgetFactoryRegistry::default(),
            LayoutBudget::default(),
        )
        .unwrap();
    let adapter = crate::UiProjectAdapter::new();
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
