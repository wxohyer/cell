use super::*;
use crate::behavior::{UiBehaviorResource, UiBehaviorTarget};
use blueprint_definition::{BehaviorAttachment, BehaviorSource, DefinitionLimits};
use db::AssetKind;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResourceDocument {
    format_generation: String,
    schema_id: String,
    schema_version: u32,
    title: String,
    root: UiNodeId,
    nodes: Vec<ResourceNode>,
    stylesheet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachment: Option<BehaviorAttachment<UiBehaviorResource, UiBehaviorTarget>>,
    #[serde(default, deserialize_with = "crate::resource_instance::unique_map")]
    public_slots: BTreeMap<UiPublicSlotId, UiPublicSlot>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceNode {
    id: UiNodeId,
    name: String,
    visible: bool,
    children: Vec<ChildLink>,
    content: NodeContent,
}
impl From<&UiLayoutNode> for ResourceNode {
    fn from(n: &UiLayoutNode) -> Self {
        Self {
            id: n.id,
            name: n.name.clone(),
            visible: n.visible,
            children: n.children.clone(),
            content: if let Some(r) = &n.resource_instance {
                NodeContent::ResourceInstance {
                    instance: r.instance,
                    resource: r.resource.clone(),
                    properties: r.properties.clone(),
                }
            } else {
                NodeContent::Builtin {
                    tag: n.tag.clone(),
                    text: n.text.clone(),
                    attributes: n.attributes.clone(),
                }
            },
        }
    }
}
impl ResourceNode {
    pub(super) fn into_node(self) -> UiLayoutNode {
        let (tag, text, attributes, resource_instance) = match self.content {
            NodeContent::Builtin {
                tag,
                text,
                attributes,
            } => (tag, text, attributes, None),
            NodeContent::ResourceInstance {
                instance,
                resource,
                properties,
            } => (
                RESOURCE_INSTANCE_TAG.into(),
                String::new(),
                BTreeMap::new(),
                Some(UiResourceInstance {
                    instance,
                    resource,
                    properties,
                }),
            ),
        };
        UiLayoutNode {
            id: self.id,
            name: self.name,
            visible: self.visible,
            children: self.children,
            tag,
            text,
            attributes,
            resource_instance,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum NodeContent {
    Builtin {
        tag: String,
        text: String,
        #[serde(deserialize_with = "unique_attributes")]
        attributes: BTreeMap<String, String>,
    },
    ResourceInstance {
        instance: crate::UiInstanceId,
        resource: UiBehaviorResource,
        #[serde(default, deserialize_with = "crate::resource_instance::unique_map")]
        properties: BTreeMap<blueprint_definition::ExportId, UiConstructorProperty>,
    },
}

impl LayoutDocument {
    /// Each builtin part is lowered once with one topology validation and one
    /// source-key allocation. Caller forests partition the validated author tree.
    pub fn builtin_ir_parts(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<LoweredLayoutDocument>, LayoutError> {
        self.validate_tree(registry, budget)?;
        let keys = self.source_keys();
        let mut pending = vec![self.root];
        let mut parts = Vec::new();
        while let Some(root) = pending.pop() {
            let part = self.lower_root_with_keys(root, &keys);
            pending.extend(
                part.resource_mounts
                    .iter()
                    .flat_map(|m| m.contents.iter().map(|l| l.child)),
            );
            parts.push(part);
        }
        Ok(parts)
    }
    pub fn validate_public_slot_contents(
        &self,
        slot_id: UiPublicSlotId,
        contents: &[(ChildLink, &UiLayoutNode)],
        registry: &WidgetFactoryRegistry,
    ) -> Result<(), LayoutError> {
        let slot = self
            .public_slots
            .get(&slot_id)
            .ok_or_else(|| error("public_slot", "public slot is undeclared on referenced UI"))?;
        if slot.cardinality == UiSlotCardinality::Single && contents.len() > 1 {
            return Err(error(
                "public_slot",
                "single slot has more than one caller content",
            ));
        }
        let target = &self.nodes[&slot.target];
        let mut regions = BTreeSet::new();
        let mut cells = BTreeSet::new();
        let default_edges = if slot.cardinality == UiSlotCardinality::Multiple {
            target.children.as_slice()
        } else {
            &[]
        };
        for link in default_edges.iter().chain(contents.iter().map(|(l, _)| l)) {
            match link.slot {
                StoredSlot::Dock { region, .. } if !regions.insert(region) => {
                    return Err(error("public_slot", "Dock region already occupied"));
                }
                StoredSlot::Grid { row, column, .. } if !cells.insert((row, column)) => {
                    return Err(error("public_slot", "Grid cell already occupied"));
                }
                _ => {}
            }
        }
        for (link, child) in contents {
            if !slot.layout.accepts(link.slot) {
                return Err(error(
                    "public_slot",
                    "caller placement differs from declared public slot layout",
                ));
            }
            validate_slot_parent(
                registry,
                &target.tag,
                if child.resource_instance.is_some() {
                    "OverlayPanel"
                } else {
                    &child.tag
                },
                link.slot,
            )?;
        }
        Ok(())
    }
    pub(super) fn encode_resource_document(
        &self,
        budget: LayoutBudget,
    ) -> Result<Vec<u8>, LayoutError> {
        let stored = ResourceDocument {
            format_generation: UI_FORMAT_GENERATION.into(),
            schema_id: UI_SCHEMA_ID.into(),
            schema_version: LAYOUT_DOCUMENT_SCHEMA_VERSION,
            title: self.title.clone(),
            root: self.root,
            stylesheet: self.stylesheet.clone(),
            attachment: self.attachment.clone(),
            public_slots: self.public_slots.clone(),
            nodes: self
                .nodes
                .values()
                .map(|n| ResourceNode {
                    id: n.id,
                    name: n.name.clone(),
                    visible: n.visible,
                    children: n.children.clone(),
                    content: if let Some(r) = &n.resource_instance {
                        NodeContent::ResourceInstance {
                            instance: r.instance,
                            resource: r.resource.clone(),
                            properties: r.properties.clone(),
                        }
                    } else {
                        NodeContent::Builtin {
                            tag: n.tag.clone(),
                            text: n.text.clone(),
                            attributes: n.attributes.clone(),
                        }
                    },
                })
                .collect(),
        };
        let bytes =
            serde_json::to_vec_pretty(&stored).map_err(|e| error("codec", e.to_string()))?;
        if bytes.len() > budget.max_bytes {
            return Err(error("codec", "encoded byte budget exceeded"));
        }
        Ok(bytes)
    }
    pub(super) fn decode_resource_document(
        bytes: &[u8],
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        let stored: ResourceDocument =
            serde_json::from_slice(bytes).map_err(|e| error("codec", e.to_string()))?;
        if stored.format_generation != UI_FORMAT_GENERATION
            || stored.schema_id != UI_SCHEMA_ID
            || stored.schema_version != LAYOUT_DOCUMENT_SCHEMA_VERSION
            || stored.nodes.len() > budget.max_nodes
        {
            return Err(error("codec", "unsupported schema or node budget exceeded"));
        }
        let mut nodes = BTreeMap::new();
        for n in stored.nodes {
            let (tag, text, attributes, resource_instance) = match n.content {
                NodeContent::Builtin {
                    tag,
                    text,
                    attributes,
                } => (tag, text, attributes, None),
                NodeContent::ResourceInstance {
                    instance,
                    resource,
                    properties,
                } => (
                    RESOURCE_INSTANCE_TAG.into(),
                    String::new(),
                    BTreeMap::new(),
                    Some(UiResourceInstance {
                        instance,
                        resource,
                        properties,
                    }),
                ),
            };
            let node = UiLayoutNode {
                id: n.id,
                name: n.name,
                visible: n.visible,
                children: n.children,
                tag,
                text,
                attributes,
                resource_instance,
            };
            if nodes.insert(n.id, node).is_some() {
                return Err(error("nodes", "duplicate persistent node identity"));
            }
        }
        let document = Self {
            format_generation: stored.format_generation,
            schema_id: stored.schema_id,
            schema_version: stored.schema_version,
            title: stored.title,
            root: stored.root,
            stylesheet: stored.stylesheet,
            nodes,
            attachment: stored.attachment,
            public_slots: stored.public_slots,
        };
        document.validate_tree(registry, budget)?;
        Ok(document)
    }

    pub(super) fn validate_composition(
        &self,
        registry: &WidgetFactoryRegistry,
    ) -> Result<(), LayoutError> {
        if self.public_slots.len() > 256 {
            return Err(error(
                "public_slots",
                "public slot declaration budget exceeds 256",
            ));
        }
        let mut instances = BTreeSet::new();
        for node in self.nodes.values() {
            if let Some(r) = &node.resource_instance {
                if node.tag != RESOURCE_INSTANCE_TAG
                    || !node.text.is_empty()
                    || !node.attributes.is_empty()
                {
                    return Err(error(
                        "resource_instance",
                        "resource instance cannot contain builtin properties or copied resource body",
                    ));
                }
                if r.resource.expected_kind != Some(AssetKind::Custom("ui".into()))
                    || !instances.insert(r.instance)
                {
                    return Err(error(
                        "resource_instance",
                        "UI resource kind and unique persistent instance identity required",
                    ));
                }
                if r.properties.len() > 256 {
                    return Err(error("properties", "constructor property budget exceeded"));
                }
                for (id, property) in &r.properties {
                    if *id != property.signature.qualified.export
                        || property.signature.qualified.owner_asset != r.resource.asset.into_raw()
                        || property.signature.kind != blueprint_definition::InterfaceKind::Property
                        || property.signature.inputs.len() != 1
                    {
                        return Err(error(
                            "properties",
                            "constructor key/endpoint/signature must identify a writable public Property",
                        ));
                    }
                    property
                        .signature
                        .validate()
                        .map_err(|e| error("properties", e.to_string()))?;
                    if property.signature.declaration_source.is_none()
                        || matches!(
                            property.signature.inputs[0].data_type,
                            blueprint_definition::PinType::Handle
                                | blueprint_definition::PinType::Resource
                                | blueprint_definition::PinType::Object
                                | blueprint_definition::PinType::Any
                                | blueprint_definition::PinType::Flow
                        )
                    {
                        return Err(error(
                            "properties",
                            "constructor needs an exact declaration-source signature and persistent value type; runtime handles use runtime injection",
                        ));
                    }
                    // Handles and private binding references cannot be serialized constructor arguments.
                    validate_constructor_literal(&property.value)?;
                }
                if node.children.iter().any(|l| l.public_slot.is_none()) {
                    return Err(error(
                        "public_slot",
                        "every caller content edge must name a public slot",
                    ));
                }
            } else if node.tag == RESOURCE_INSTANCE_TAG {
                return Err(error(
                    "resource_instance",
                    "reserved resource tag requires typed resource payload",
                ));
            }
        }
        let mut names = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for (id, slot) in &self.public_slots {
            if *id != slot.id
                || slot.name.trim().is_empty()
                || slot.name.len() > 1024
                || !names.insert(&slot.name)
                || !targets.insert(slot.target)
            {
                return Err(error(
                    "public_slots",
                    "slot identity, name and target must be unique",
                ));
            }
            let target = self
                .nodes
                .get(&slot.target)
                .ok_or_else(|| error("public_slots", "target node missing"))?;
            if target.resource_instance.is_some() {
                return Err(error(
                    "public_slots",
                    "a public slot must target a local builtin container",
                ));
            }
            let desc = registry
                .descriptor(&target.tag)
                .ok_or_else(|| error("public_slots", "unknown slot container"))?;
            let layout = registry
                .layout_descriptor(&target.tag)
                .ok_or_else(|| error("public_slots", "missing slot layout"))?;
            let expected = match layout.child_slot {
                SlotParentKind::Anchor => UiSlotLayout::Anchor,
                SlotParentKind::Overlay => UiSlotLayout::Overlay,
                SlotParentKind::HorizontalLinear | SlotParentKind::VerticalLinear => {
                    UiSlotLayout::Linear
                }
                SlotParentKind::Grid => UiSlotLayout::Grid,
                SlotParentKind::Dock => UiSlotLayout::Dock,
                SlotParentKind::Wrap => UiSlotLayout::Wrap,
                SlotParentKind::None => UiSlotLayout::Content,
                SlotParentKind::Unsupported => {
                    return Err(error("public_slots", "unsupported container layout"));
                }
            };
            if slot.layout != expected {
                return Err(error(
                    "public_slots",
                    "declared slot layout differs from actual container contract",
                ));
            }
            match slot.cardinality {
                UiSlotCardinality::Single => {
                    if desc.child_policy != WidgetChildPolicy::Single
                        || target.children.len() != 1
                        || slot.layout != UiSlotLayout::Content
                    {
                        return Err(error(
                            "public_slots",
                            "single slot requires a real single-content container with its default child",
                        ));
                    }
                    let child = self
                        .nodes
                        .get(&target.children[0].child)
                        .ok_or_else(|| error("public_slots", "default content node missing"))?;
                    if child.resource_instance.is_some()
                        || !matches!(child.tag.as_str(), "AnchorPanel" | "OverlayPanel")
                        || !child.children.is_empty()
                        || !child.text.is_empty()
                        || !child.attributes.is_empty()
                    {
                        return Err(error(
                            "public_slots",
                            "single-slot default content must be an empty panel",
                        ));
                    }
                    let bound =
                        |targets: &BTreeMap<blueprint_definition::BindingId, UiBehaviorTarget>| {
                            targets.values().any(
                                |t| matches!(t,UiBehaviorTarget::Widget{node} if *node==child.id),
                            )
                        };
                    if self
                        .attachment
                        .as_ref()
                        .is_some_and(|a| bound(&a.slot.targets))
                    {
                        return Err(error(
                            "public_slots",
                            "replaceable default content cannot be a private behavior target",
                        ));
                    }
                }
                UiSlotCardinality::Multiple => {
                    if !matches!(
                        desc.child_policy,
                        WidgetChildPolicy::Multiple | WidgetChildPolicy::KeyedMultiple
                    ) {
                        return Err(error(
                            "public_slots",
                            "multiple slot requires a real multi-child container",
                        ));
                    }
                }
            }
        }
        if let Some(a) = &self.attachment {
            if let BehaviorSource::Shared { resource, .. } = &a.source
                && resource.expected_kind != Some(AssetKind::Custom("blueprint_library".into()))
            {
                return Err(error(
                    "attachment",
                    "shared source must have blueprint_library kind",
                ));
            }
            if let Some(def) = a.source.inline_definition() {
                a.validate_resolved(def, DefinitionLimits::default())
                    .map_err(|e| error("attachment", e.to_string()))?;
            }
        }
        Ok(())
    }

    /// Caller content lowers separately; resource bodies are never copied into this IR.
    pub fn lower_subtree_to_ir(
        &self,
        root: UiNodeId,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<LoweredLayoutDocument, LayoutError> {
        self.validate_tree(registry, budget)?;
        if !self.nodes.contains_key(&root) {
            return Err(error("root", "subtree root missing"));
        }
        Ok(self.lower_root_unchecked(root))
    }
}
fn validate_constructor_literal(
    value: &blueprint_definition::AuthorValue,
) -> Result<(), LayoutError> {
    use blueprint_definition::AuthorValue;
    let mut pending = vec![(value, 0usize)];
    let mut count = 0usize;
    while let Some((value, depth)) = pending.pop() {
        count += 1;
        if count > 4096 || depth > 32 {
            return Err(error(
                "properties",
                "constructor value exceeds 4096 items or depth 32",
            ));
        }
        match value {
            AuthorValue::Binding(_) | AuthorValue::None => {
                return Err(error(
                    "properties",
                    "constructor values cannot contain private binding handles",
                ));
            }
            AuthorValue::Number(n) if !n.is_finite() => {
                return Err(error("properties", "constructor number must be finite"));
            }
            AuthorValue::Array { items, .. } => {
                pending.extend(items.iter().map(|v| (v, depth + 1)));
            }
            AuthorValue::Struct { fields, .. } => {
                pending.extend(fields.values().map(|v| (v, depth + 1)));
            }
            AuthorValue::Color(v) if v.iter().any(|n| !n.is_finite()) => {
                return Err(error("properties", "constructor color must be finite"));
            }
            AuthorValue::Vector(v) if v.iter().any(|n| !n.is_finite()) => {
                return Err(error("properties", "constructor vector must be finite"));
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn resource_node() -> UiLayoutNode {
        let mut ids = SequenceIdGenerator::new(87_000_000);
        let mut node = UiLayoutNode::new(RESOURCE_INSTANCE_TAG);
        node.resource_instance = Some(UiResourceInstance {
            instance: ids.generate(),
            resource: cell_project::ProjectDomainAssetReference {
                asset: ids.generate(),
                expected_kind: Some(AssetKind::Custom("ui".into())),
                pinned_revision: Some(ids.generate()),
            },
            properties: BTreeMap::new(),
        });
        node
    }
    #[test]
    fn current_strict_resource_wire_roundtrips_without_expanding_child_asset() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut doc = LayoutDocument::new("Parent", UiLayoutNode::new("OverlayPanel"));
        let node = resource_node();
        let id = node.id;
        doc.add_node(
            doc.root,
            0,
            node,
            OverlaySlot::default().into(),
            &registry,
            budget,
        )
        .unwrap();
        let bytes = doc.encode(&registry, budget).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let stored = json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == serde_json::to_value(id).unwrap())
            .unwrap();
        assert_eq!(stored["content"]["kind"], "resource_instance");
        assert!(stored["content"].get("tag").is_none());
        assert_eq!(
            LayoutDocument::decode(&bytes, &registry, budget).unwrap(),
            doc
        );
        let compact = serde_json::to_vec(&json).unwrap();
        let reopened_compact = LayoutDocument::decode(&compact, &registry, budget).unwrap();
        assert_eq!(reopened_compact, doc);
        assert_eq!(reopened_compact.encode(&registry, budget).unwrap(), bytes);
        assert!(
            std::str::from_utf8(&bytes)
                .unwrap()
                .starts_with("{\n  \"format_generation\": \"cell-baseline-1\",")
        );
        assert!(
            doc.encode(
                &registry,
                LayoutBudget {
                    max_bytes: compact.len(),
                    ..budget
                }
            )
            .is_err()
        );
        let ir = doc.to_ir(&registry, budget).unwrap();
        assert_eq!(ir.resource_mounts.len(), 1);
        assert_eq!(ir.document.root.children[0].tag, "OverlayPanel");
        let mut malformed = json.clone();
        malformed["nodes"][0]["content"]["unknown"] = true.into();
        assert!(
            LayoutDocument::decode(&serde_json::to_vec(&malformed).unwrap(), &registry, budget)
                .is_err()
        );
        let mut legacy = doc.clone();
        legacy.schema_version = 4;
        assert!(legacy.encode(&registry, budget).is_err());
    }
    #[test]
    fn resource_fragments_preserve_source_and_freshen_instance_identity() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut doc = LayoutDocument::new("Parent", UiLayoutNode::new("OverlayPanel"));
        let n = resource_node();
        let id = n.id;
        doc.add_node(
            doc.root,
            0,
            n,
            OverlaySlot::default().into(),
            &registry,
            budget,
        )
        .unwrap();
        let before = doc.nodes[&id].resource_instance.clone().unwrap();
        let payload = doc
            .copy_fragment(&[id], &registry, budget)
            .unwrap()
            .encode(&registry, budget)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&payload).unwrap()["schema_version"],
            1
        );
        let fragment = LayoutFragment::decode(&payload, &registry, budget).unwrap();
        let root = doc.root;
        let pasted = doc
            .paste_fragment(&fragment, root, &registry, budget)
            .unwrap();
        let after = doc.nodes[&pasted[0]].resource_instance.as_ref().unwrap();
        assert_ne!(before.instance, after.instance);
        assert_eq!(before.resource, after.resource);
        let mut destination = LayoutDocument::new("Destination", UiLayoutNode::new("OverlayPanel"));
        let root = destination.root;
        assert!(
            destination
                .paste_fragment(&fragment, root, &registry, budget)
                .is_ok()
        );
    }
    #[test]
    fn single_public_slot_retains_real_required_content_and_rejects_private_binding() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut ids = SequenceIdGenerator::new(88_000_000);
        let mut doc = LayoutDocument::new("Child", UiLayoutNode::new("OverlayPanel"));
        let frame = UiLayoutNode::new("Frame");
        let target = frame.id;
        let default = UiLayoutNode::new("AnchorPanel");
        let default_id = default.id;
        doc.add_node_with_content(
            doc.root,
            0,
            crate::layout_document::UiContentContainer {
                node: frame,
                content: default,
            },
            OverlaySlot::default().into(),
            &registry,
            budget,
        )
        .unwrap();
        let slot = UiPublicSlot {
            id: ids.generate(),
            name: "content".into(),
            target,
            layout: UiSlotLayout::Content,
            cardinality: UiSlotCardinality::Single,
        };
        doc.public_slots.insert(slot.id, slot.clone());
        doc.validate_tree(&registry, budget).unwrap();
        let mut missing_default = doc.clone();
        missing_default.nodes.remove(&default_id);
        assert!(missing_default.validate_tree(&registry, budget).is_err());
        let mut malformed: serde_json::Value =
            serde_json::from_slice(&doc.encode(&registry, budget).unwrap()).unwrap();
        malformed["nodes"]
            .as_array_mut()
            .unwrap()
            .retain(|n| n["id"] != serde_json::to_value(default_id).unwrap());
        assert!(
            LayoutDocument::decode(&serde_json::to_vec(&malformed).unwrap(), &registry, budget)
                .is_err()
        );
        let caller = UiLayoutNode::new("Button");
        let edge = ChildLink {
            child: caller.id,
            slot: StoredSlot::Content {},
            public_slot: Some(slot.id),
        };
        doc.validate_public_slot_contents(slot.id, &[(edge, &caller)], &registry)
            .unwrap();
        assert!(
            doc.validate_public_slot_contents(
                slot.id,
                &[(edge, &caller), (edge, &caller)],
                &registry
            )
            .is_err()
        );
        let mut definition = blueprint_definition::BlueprintDefinition::new(ids.generate());
        let binding = ids.generate();
        definition
            .bindings
            .push(blueprint_definition::BindingDeclaration {
                id: binding,
                name: "private".into(),
                kind: blueprint_definition::BindingKind::LocalTarget,
            });
        let mut state = blueprint_definition::BehaviorSlot::default();
        state
            .targets
            .insert(binding, UiBehaviorTarget::Widget { node: default_id });
        doc.attachment = Some(BehaviorAttachment {
            slot_id: ids.generate(),
            source: BehaviorSource::Inline {
                definition: Box::new(definition),
            },
            slot: state,
        });
        assert!(doc.validate_tree(&registry, budget).is_err());
    }
    #[test]
    fn caller_content_is_not_in_parent_ir_and_can_lower_independently() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut ids = SequenceIdGenerator::new(89_000_000);
        let mut doc = LayoutDocument::new("Parent", UiLayoutNode::new("OverlayPanel"));
        let n = resource_node();
        let id = n.id;
        doc.add_node(
            doc.root,
            0,
            n,
            OverlaySlot::default().into(),
            &registry,
            budget,
        )
        .unwrap();
        let child = UiLayoutNode::new("Button");
        let child_id = child.id;
        doc.nodes.insert(child_id, child);
        doc.nodes.get_mut(&id).unwrap().children.push(ChildLink {
            child: child_id,
            slot: StoredSlot::Content {},
            public_slot: Some(ids.generate()),
        });
        let parent = doc.to_ir(&registry, budget).unwrap();
        assert!(!parent.sources.values().any(|id| *id == child_id));
        assert!(parent.document.root.children[0].children.is_empty());
        assert_eq!(parent.resource_mounts[0].contents.len(), 1);
        let caller = doc
            .lower_subtree_to_ir(child_id, &registry, budget)
            .unwrap();
        assert_eq!(caller.document.root.tag, "Button");
        assert_eq!(
            caller.sources.values().copied().collect::<Vec<_>>(),
            vec![child_id]
        );
    }
}
