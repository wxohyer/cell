use super::*;
#[allow(unused_imports)]
use crate::layout_document::IntoStoredSlot;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn current_font_and_batch_keep_typed_resource_slots_and_attachment_without_cache_loss() {
    let mut ids = SequenceIdGenerator::new(94_000_000);
    let asset = ids.generate();
    let child_asset = ids.generate();
    let adapter = UiProjectAdapter::new();
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut doc = LayoutDocument::new("Parent", UiLayoutNode::new("OverlayPanel"));
    doc.root = doc.nodes.keys().next().copied().unwrap();
    let label = UiLayoutNode::new("Label");
    let label_id = label.id;
    doc.add_node(
        doc.root,
        0,
        label,
        eui::layout::OverlaySlot::default().into_stored(),
        &registry,
        budget,
    )
    .unwrap();
    let mut resource = UiLayoutNode::new(crate::resource_instance::RESOURCE_INSTANCE_TAG);
    let anchor = resource.id;
    resource.resource_instance = Some(crate::resource_instance::UiResourceInstance {
        instance: ids.generate(),
        resource: cell_project::ProjectDomainAssetReference {
            asset: child_asset,
            expected_kind: Some(AssetKind::Custom("ui".into())),
            pinned_revision: Some(ids.generate()),
        },
        properties: BTreeMap::new(),
    });
    doc.add_node(
        doc.root,
        1,
        resource,
        eui::layout::OverlaySlot::default().into_stored(),
        &registry,
        budget,
    )
    .unwrap();
    doc.attachment = Some(blueprint_definition::BehaviorAttachment {
        slot_id: ids.generate(),
        source: blueprint_definition::BehaviorSource::Inline {
            definition: Box::new(blueprint_definition::BlueprintDefinition::new(
                ids.generate(),
            )),
        },
        slot: Default::default(),
    });
    let before = adapter.encode_layout(&doc).unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: widget_ref(asset, label_id),
        operation: name("ui.property_set"),
        arguments: BTreeMap::from([
            (
                name("ui.property_name"),
                SemanticValue::Text("attribute.font-size".into()),
            ),
            (name("ui.property_value"), SemanticValue::Text("19".into())),
        ]),
        expected_revision: Some(7),
        dry_run: false,
    };
    let result = adapter.apply_action(asset, &before, 7, &request).unwrap();
    let after = adapter.decode_layout(&result.bytes).unwrap();
    assert_eq!(after.attachment, doc.attachment);
    assert_eq!(after.nodes[&anchor], doc.nodes[&anchor]);
    assert_eq!(
        after.schema_version,
        crate::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(adapter.font_edit_stats().sparse_edits, 1);
    assert_eq!(after.nodes[&label_id].attributes["font-size"], "19");
    let json: serde_json::Value = serde_json::from_slice(&result.bytes).unwrap();
    assert!(
        json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n.get("content").is_some())
    );
    assert_eq!(result.diff.changes.len(), 1);
    assert!(
        matches!(&result.diff.changes[0],SemanticChange::PropertyChanged {property,..} if property.as_str()=="ui.attributes")
    );
}

#[test]
fn copied_resource_instance_uses_complete_exact_pin_map_and_preserves_external_source() {
    let mut ids = SequenceIdGenerator::new(95_000_000);
    let asset = ids.generate();
    let child = ids.generate();
    let pin = ids.generate();
    let destination = ids.generate();
    let copied_child = ids.generate();
    let copied_pin = ids.generate();
    let adapter = UiProjectAdapter::new();
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut doc = LayoutDocument::new("Parent", UiLayoutNode::new("OverlayPanel"));
    let mut node = UiLayoutNode::new(crate::resource_instance::RESOURCE_INSTANCE_TAG);
    let old_node = node.id;
    let old_instance = ids.generate();
    node.resource_instance = Some(crate::resource_instance::UiResourceInstance {
        instance: old_instance,
        resource: cell_project::ProjectDomainAssetReference {
            asset: child,
            expected_kind: Some(AssetKind::Custom("ui".into())),
            pinned_revision: Some(pin),
        },
        properties: BTreeMap::new(),
    });
    doc.add_node(
        doc.root,
        0,
        node,
        eui::layout::OverlaySlot::default().into_stored(),
        &registry,
        budget,
    )
    .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let mut map = cell_project::ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(asset, destination), (child, copied_child)]),
        revisions: BTreeMap::new(),
    };
    assert!(
        adapter
            .duplicate_document_with_identities(asset, destination, &bytes, &map)
            .is_err()
    );
    map.revisions.insert((child, pin), copied_pin);
    let copied = adapter
        .decode_layout(
            &adapter
                .duplicate_document_with_identities(asset, destination, &bytes, &map)
                .unwrap(),
        )
        .unwrap();
    assert!(!copied.nodes.contains_key(&old_node));
    let instance = copied
        .nodes
        .values()
        .find_map(|n| n.resource_instance.as_ref())
        .unwrap();
    assert_ne!(instance.instance, old_instance);
    assert_eq!(instance.resource.asset, copied_child);
    assert_eq!(instance.resource.pinned_revision, Some(copied_pin));
    map.assets.remove(&child);
    let copied = adapter
        .decode_layout(
            &adapter
                .duplicate_document_with_identities(asset, destination, &bytes, &map)
                .unwrap(),
        )
        .unwrap();
    let external = copied
        .nodes
        .values()
        .find_map(|n| n.resource_instance.as_ref())
        .unwrap();
    assert_eq!(external.resource.asset, child);
    assert_eq!(external.resource.pinned_revision, Some(pin));
}

#[test]
fn constructor_struct_copy_uses_library_declaration_namespace_not_ui_endpoint() {
    use crate::resource_instance::*;
    use blueprint_definition::*;
    let mut ids = SequenceIdGenerator::new(96_000_000);
    let project: db::ProjectId = ids.generate();
    let parent = ids.generate();
    let child: AssetId = ids.generate();
    let library: AssetId = ids.generate();
    let library_pin: db::AssetRevisionId = ids.generate();
    let copy_parent = ids.generate();
    let copy_child: AssetId = ids.generate();
    let copy_library: AssetId = ids.generate();
    let copy_library_pin: db::AssetRevisionId = ids.generate();
    let ty = ids.generate();
    let field = ids.generate();
    let variable = ids.generate();
    let export = ids.generate();
    let named = PinType::NamedType(ty);
    let value = AuthorValue::Struct {
        ty: named,
        fields: BTreeMap::from([(field, AuthorValue::Number(42.))]),
    };
    let mut definition = BlueprintDefinition::new(ids.generate());
    definition.types.push(TypeDeclaration {
        id: ty,
        name: "Settings".into(),
        body: TypeDeclarationKind::Struct {
            fields: vec![StructFieldDeclaration {
                numeric: None,
                id: field,
                name: "value".into(),
                data_type: PinType::Number,
            }],
        },
    });
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "settings".into(),
        data_type: named,
        default: value.clone(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Settings".into(),
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: named,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: named,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let mut signature = public_interface_signature(
        &definition,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: child.into_raw(),
            definition: definition.id,
            export,
        },
    )
    .unwrap();
    signature.declaration_source = Some(DeclarationSource {
        project: project.into_raw(),
        asset: library.into_raw(),
        definition: definition.id,
        pinned_revision: Some(library_pin.into_raw()),
    });
    let property = UiConstructorProperty {
        signature: signature.clone(),
        value: value.clone(),
    };
    let encoded = UiProjectAdapter::constructor_property_value(&property).unwrap();
    assert_eq!(
        serde_json::from_value::<UiConstructorProperty>(semantic_json(&encoded).unwrap()).unwrap(),
        property
    );
    let adapter = UiProjectAdapter::new();
    let registry = WidgetFactoryRegistry::default();
    let mut doc = LayoutDocument::new("Parent", UiLayoutNode::new("OverlayPanel"));
    let mut node = UiLayoutNode::new(RESOURCE_INSTANCE_TAG);
    node.resource_instance = Some(UiResourceInstance {
        instance: ids.generate(),
        resource: cell_project::ProjectDomainAssetReference {
            asset: child,
            expected_kind: Some(AssetKind::Custom("ui".into())),
            pinned_revision: None,
        },
        properties: BTreeMap::from([(
            export,
            UiConstructorProperty {
                signature: signature.clone(),
                value: value.clone(),
            },
        )]),
    });
    doc.add_node(
        doc.root,
        0,
        node,
        eui::layout::OverlaySlot::default().into_stored(),
        &registry,
        LayoutBudget::default(),
    )
    .unwrap();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let mut map = cell_project::ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([
            (parent, copy_parent),
            (child, copy_child),
            (library, copy_library),
        ]),
        revisions: BTreeMap::new(),
    };
    assert!(
        adapter
            .duplicate_document_with_identities(parent, copy_parent, &bytes, &map)
            .is_err()
    );
    map.revisions
        .insert((library, library_pin), copy_library_pin);
    let copy = adapter
        .decode_layout(
            &adapter
                .duplicate_document_with_identities(parent, copy_parent, &bytes, &map)
                .unwrap(),
        )
        .unwrap();
    let instance = copy
        .nodes
        .values()
        .find_map(|n| n.resource_instance.as_ref())
        .unwrap();
    let property = instance.properties.values().next().unwrap();
    let ns = copy_library.into_raw();
    assert_eq!(
        property.signature.qualified.owner_asset,
        copy_child.into_raw()
    );
    assert_eq!(
        property.signature.qualified.definition,
        copied_behavior_identity(ns, "definition", definition.id)
    );
    assert_eq!(
        property.signature.qualified.export,
        copied_behavior_identity(ns, "export", export)
    );
    assert_eq!(
        property
            .signature
            .declaration_source
            .as_ref()
            .unwrap()
            .pinned_revision,
        Some(copy_library_pin.into_raw())
    );
    assert_eq!(
        property.value,
        AuthorValue::Struct {
            ty: PinType::NamedType(copied_behavior_identity(ns, "type", ty)),
            fields: BTreeMap::from([(
                copied_behavior_identity(ns, "field", field),
                AuthorValue::Number(42.)
            )])
        }
    );
    map.assets.remove(&library);
    let copy = adapter
        .decode_layout(
            &adapter
                .duplicate_document_with_identities(parent, copy_parent, &bytes, &map)
                .unwrap(),
        )
        .unwrap();
    let property = copy
        .nodes
        .values()
        .find_map(|n| n.resource_instance.as_ref())
        .unwrap()
        .properties
        .values()
        .next()
        .unwrap();
    assert_eq!(property.signature.qualified.definition, definition.id);
    assert_eq!(property.value, value);
    assert_eq!(
        property.signature.declaration_source,
        signature.declaration_source
    );
}
