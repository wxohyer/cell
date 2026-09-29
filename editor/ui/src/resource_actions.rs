//! Composition edits use the same candidate, validation and complete Diff as builtin edits.
use super::*;
use crate::resource_instance::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};

pub(super) fn apply_resource_request(
    asset: AssetId,
    document: &mut LayoutDocument,
    request: &SemanticActionRequest,
    registry: &WidgetFactoryRegistry,
    budget: LayoutBudget,
) -> Result<(), ProjectCommandError> {
    if document.schema_version != 5 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "UI resource composition requires explicit schema-5 migration",
        ));
    }
    let target = target_widget(request)?;
    match request.operation.as_str() {
        "ui.resource_instance_create" => {
            let resource = resource(request)?;
            let mut node = UiLayoutNode::new(RESOURCE_INSTANCE_TAG);
            node.name = unique_author_name(document, "resource", None);
            if let Some(SemanticValue::Text(n)) = request.arguments.get(&name("ui.name")) {
                node.name = n.clone();
            }
            node.resource_instance = Some(UiResourceInstance {
                instance: SystemIdGenerator.generate(),
                resource,
                properties: BTreeMap::new(),
            });
            let slot = if request.arguments.contains_key(&name("ui.slot")) {
                argument_slot(request)?
            } else {
                document
                    .default_slot(target, registry)
                    .map_err(adapter_error)?
            };
            document
                .add_node(
                    target,
                    document.nodes[&target].children.len(),
                    node,
                    slot,
                    registry,
                    budget,
                )
                .map_err(adapter_error)?;
        }
        "ui.resource_instance_rebind" => {
            let resource = resource(request)?;
            let node = document.nodes.get_mut(&target).unwrap();
            let instance = node
                .resource_instance
                .as_mut()
                .ok_or_else(|| invalid("target is not a resource instance"))?;
            if !node.children.is_empty() {
                return Err(invalid(
                    "detach caller slot content before rebinding to another resource",
                ));
            }
            *instance = UiResourceInstance {
                instance: SystemIdGenerator.generate(),
                resource,
                properties: BTreeMap::new(),
            };
        }
        "ui.constructor_property_set" => {
            let instance = document
                .nodes
                .get_mut(&target)
                .unwrap()
                .resource_instance
                .as_mut()
                .ok_or_else(|| invalid("target is not a resource instance"))?;
            let export_ref = argument_reference(request, "ui.export")?;
            let SemanticIdentity::DocumentPath {
                document: refdoc,
                path,
            } = &export_ref.identity
            else {
                return Err(invalid(
                    "constructor export requires full document reference",
                ));
            };
            if export_ref.kind.as_str() != "blueprint.interface"
                || *refdoc != instance.resource.asset.into_raw()
            {
                return Err(invalid(
                    "constructor property reference must identify the referenced UI endpoint",
                ));
            }
            let parts: Vec<_> = path.as_str().split('/').collect();
            if parts.len() != 4 || parts[0] != "behavior" || parts[2] != "interfaces" {
                return Err(invalid("constructor property reference path is invalid"));
            }
            let export = parts[3]
                .parse()
                .map_err(|_| invalid("constructor property export identity invalid"))?;
            let value = argument(request, "ui.value")?;
            if value == &SemanticValue::Null {
                instance.properties.remove(&export);
            } else {
                let property: UiConstructorProperty =
                    serde_json::from_value(semantic_json(value)?).map_err(adapter_error)?;
                if property.signature.qualified.export != export {
                    return Err(invalid(
                        "constructor typed reference differs from signature export",
                    ));
                }
                let expected = blueprint_editor::behavior::member_ref(
                    instance.resource.asset.into_raw(),
                    property.signature.qualified.definition,
                    "interfaces",
                    export,
                );
                if export_ref != &expected {
                    return Err(invalid(
                        "constructor full reference differs from cached signature identity",
                    ));
                }
                instance.properties.insert(export, property);
            }
        }
        "ui.public_slot_declare" => {
            let node = &document.nodes[&target];
            let layout = registry
                .layout_descriptor(&node.tag)
                .ok_or_else(|| invalid("public slot target is not a builtin container"))?;
            use eui::declarative::SlotParentKind;
            let slot_layout = match layout.child_slot {
                SlotParentKind::Anchor => UiSlotLayout::Anchor,
                SlotParentKind::Overlay => UiSlotLayout::Overlay,
                SlotParentKind::HorizontalLinear | SlotParentKind::VerticalLinear => {
                    UiSlotLayout::Linear
                }
                SlotParentKind::Grid => UiSlotLayout::Grid,
                SlotParentKind::Wrap => UiSlotLayout::Wrap,
                SlotParentKind::Dock => UiSlotLayout::Dock,
                SlotParentKind::None => UiSlotLayout::Content,
                _ => return Err(invalid("unsupported public slot layout")),
            };
            let cardinality = if registry
                .descriptor(&node.tag)
                .is_some_and(|d| d.child_policy == eui::WidgetChildPolicy::Single)
            {
                UiSlotCardinality::Single
            } else {
                UiSlotCardinality::Multiple
            };
            let id = SystemIdGenerator.generate();
            document.public_slots.insert(
                id,
                UiPublicSlot {
                    id,
                    name: argument_text(request, "ui.name")?.into(),
                    target,
                    layout: slot_layout,
                    cardinality,
                },
            );
        }
        "ui.public_slot_remove" => {
            let id = parse_slot_ref(argument_reference(request, "ui.public_slot")?, asset)?;
            if document.public_slots.remove(&id).is_none() {
                return Err(invalid("public slot no longer exists"));
            }
        }
        "ui.slot_content_attach" => {
            let resource = document.nodes[&target]
                .resource_instance
                .as_ref()
                .ok_or_else(|| invalid("target is not a resource instance"))?;
            let public_slot = parse_slot_ref(
                argument_reference(request, "ui.public_slot")?,
                resource.resource.asset,
            )?;
            let child_ref = argument_reference(request, "ui.child")?;
            validate_ref(asset, document, child_ref)?;
            let child = reference_widget(child_ref)?;
            if child == document.root || document.subtree_ids(child).contains(&target) {
                return Err(invalid(
                    "caller content cannot move the root or form a cycle",
                ));
            }
            let slot = argument_slot(request)?;
            slot.validate().map_err(adapter_error)?;
            for node in document.nodes.values_mut() {
                node.children.retain(|l| l.child != child);
            }
            document.nodes.get_mut(&target).unwrap().children.push(
                crate::layout_document::ChildLink {
                    child,
                    slot,
                    public_slot: Some(public_slot),
                },
            );
        }
        "ui.slot_content_detach" => {
            let child = target;
            let parent_ref = argument_reference(request, "ui.parent")?;
            validate_ref(asset, document, parent_ref)?;
            let parent = reference_widget(parent_ref)?;
            if child == document.root || document.subtree_ids(child).contains(&parent) {
                return Err(invalid(
                    "caller content cannot move the root or form a cycle",
                ));
            }
            let previous = document
                .parent_of(child)
                .ok_or_else(|| invalid("caller content parent missing"))?;
            if document.nodes[&previous].resource_instance.is_none() {
                return Err(invalid("target is not caller slot content"));
            }
            let slot = argument_slot(request)?;
            document
                .nodes
                .get_mut(&previous)
                .unwrap()
                .children
                .retain(|l| l.child != child);
            document.nodes.get_mut(&parent).unwrap().children.push(
                crate::layout_document::ChildLink {
                    child,
                    slot,
                    public_slot: None,
                },
            );
        }
        _ => return Err(invalid("unsupported composition action")),
    }
    document
        .validate_tree(registry, budget)
        .map_err(adapter_error)
}
fn resource(
    request: &SemanticActionRequest,
) -> Result<cell_project::ProjectDomainAssetReference, ProjectCommandError> {
    let value = argument(request, "ui.resource")?;
    let r: cell_project::ProjectDomainAssetReference =
        serde_json::from_value(semantic_json(value)?).map_err(adapter_error)?;
    if r.expected_kind != Some(AssetKind::Custom("ui".into())) {
        return Err(invalid("resource instance requires actual ui kind"));
    }
    Ok(r)
}
pub(super) fn parse_slot_ref(
    reference: &SemanticRef,
    asset: AssetId,
) -> Result<crate::UiPublicSlotId, ProjectCommandError> {
    let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
        return Err(invalid("slot requires complete document reference"));
    };
    if reference.kind.as_str() != "ui.public_slot" || *document != asset.into_raw() {
        return Err(invalid("public slot belongs to another UI resource"));
    }
    let id = path
        .as_str()
        .strip_prefix("ui/public-slot/")
        .ok_or_else(|| invalid("invalid public slot path"))?
        .parse()
        .map_err(|_| invalid("invalid public slot identity"))?;
    Ok(id)
}

pub(crate) fn is_resource_operation(operation: &str) -> bool {
    matches!(
        operation,
        "ui.resource_instance_create"
            | "ui.resource_instance_rebind"
            | "ui.constructor_property_set"
            | "ui.public_slot_declare"
            | "ui.public_slot_remove"
            | "ui.slot_content_attach"
            | "ui.slot_content_detach"
    )
}
