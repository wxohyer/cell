//! Shared structural composition checks. EUI still owns widget/layout semantics.
use crate::runtime::{UiStructureError, error};
use crate::{RESOURCE_INSTANCE_TAG, UiLayoutNode, UiNodeId, UiPublicSlot, UiPublicSlotId};
use std::collections::{BTreeMap, BTreeSet};

pub fn validate_composition_values<R>(
    nodes: &BTreeMap<UiNodeId, UiLayoutNode<R>>,
    public_slots: &BTreeMap<UiPublicSlotId, UiPublicSlot>,
) -> Result<(), UiStructureError> {
    let mut instances = BTreeSet::new();
    for node in nodes.values() {
        for link in &node.children {
            if !link.slot.is_finite() {
                return Err(error("slot", "stored slot numbers must be finite"));
            }
        }
        if let Some(instance) = &node.resource_instance {
            if node.tag != RESOURCE_INSTANCE_TAG
                || !node.text.is_empty()
                || !node.attributes.is_empty()
            {
                return Err(error(
                    "resource_instance",
                    "resource instance cannot contain builtin properties or copied resource body",
                ));
            }
            if !instances.insert(instance.instance) {
                return Err(error(
                    "resource_instance",
                    "UI resource kind and unique persistent instance identity required",
                ));
            }
            if instance.properties.len() > 256 {
                return Err(error("properties", "constructor property budget exceeded"));
            }
            if node.children.iter().any(|l| l.public_slot.is_none()) {
                return Err(error(
                    "public_slot",
                    "every caller content edge must name a public slot",
                ));
            }
            for (id, property) in &instance.properties {
                if *id != property.signature.qualified.export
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
                validate_constructor_literal(&property.value)?;
            }
        } else if node.tag == RESOURCE_INSTANCE_TAG {
            return Err(error(
                "resource_instance",
                "reserved resource tag requires typed resource payload",
            ));
        }
    }
    validate_public_slot_shapes(nodes, public_slots)
}

pub fn validate_public_slot_shapes<R>(
    nodes: &BTreeMap<UiNodeId, UiLayoutNode<R>>,
    public_slots: &BTreeMap<UiPublicSlotId, UiPublicSlot>,
) -> Result<(), UiStructureError> {
    if public_slots.len() > 256 {
        return Err(error(
            "public_slots",
            "public slot declaration budget exceeds 256",
        ));
    }
    let mut names = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for (id, slot) in public_slots {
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
        let target = nodes
            .get(&slot.target)
            .ok_or_else(|| error("public_slots", "target node missing"))?;
        if target.resource_instance.is_some() {
            return Err(error(
                "public_slots",
                "a public slot must target a local builtin container",
            ));
        }
    }
    Ok(())
}
pub fn validate_constructor_literal(
    value: &blueprint_definition::AuthorValue,
) -> Result<(), UiStructureError> {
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
                if items.len() > 4096usize.saturating_sub(count + pending.len()) {
                    return Err(error(
                        "properties",
                        "constructor value exceeds 4096 items or depth 32",
                    ));
                }
                pending.extend(items.iter().map(|v| (v, depth + 1)));
            }
            AuthorValue::Struct { fields, .. } => {
                if fields.len() > 4096usize.saturating_sub(count + pending.len()) {
                    return Err(error(
                        "properties",
                        "constructor value exceeds 4096 items or depth 32",
                    ));
                }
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
