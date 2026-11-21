//! Compact widget records. Common fields and stable IDs use binary encoding.
//! Slot and resource payloads reuse their existing typed serialization contracts.
use super::{Result, WIDGETS_PER_GROUP};
use crate::layout_document::{ChildLink, LayoutBudget, UiLayoutNode};
use crate::property_effect::{budget, invalid};
use crate::resource_instance::{RESOURCE_INSTANCE_TAG, UiResourceInstance};
use crate::{UiNodeId, UiPublicSlotId};
use cell_id::{CellId, TypedCellId};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;

pub(super) fn encode_widget(node: &UiLayoutNode) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend(node.id.to_bytes());
    out.push(u8::from(node.visible) | (u8::from(node.resource_instance.is_some()) << 1));
    push_field(&mut out, node.name.as_bytes())?;
    if let Some(resource) = &node.resource_instance {
        push_json(&mut out, resource)?;
    } else {
        push_field(&mut out, node.tag.as_bytes())?;
        push_field(&mut out, node.text.as_bytes())?;
        push_count(
            &mut out,
            node.attributes.len(),
            LayoutBudget::default().max_attributes_per_node,
        )?;
        for (name, value) in &node.attributes {
            push_field(&mut out, name.as_bytes())?;
            push_field(&mut out, value.as_bytes())?;
        }
    }
    push_count(
        &mut out,
        node.children.len(),
        LayoutBudget::default().max_nodes,
    )?;
    for edge in &node.children {
        out.extend(edge.child.to_bytes());
        out.extend(edge.public_slot.map_or([0; 16], |id| id.to_bytes()));
        push_json(&mut out, &edge.slot)?;
    }
    Ok(out)
}

pub(super) fn encode_group(rows: &[(UiNodeId, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    push_count(&mut out, rows.len(), WIDGETS_PER_GROUP)?;
    for (_, bytes) in rows {
        if out.len() + bytes.len() > LayoutBudget::default().max_bytes {
            return Err(budget("UI widget group exceeds byte limit"));
        }
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

pub(super) fn decode_group(mut bytes: &[u8]) -> Result<Vec<UiLayoutNode>> {
    let count = count(&mut bytes, WIDGETS_PER_GROUP)?;
    let mut nodes = Vec::<UiLayoutNode>::with_capacity(count);
    for _ in 0..count {
        let node = read_widget(&mut bytes)?;
        if nodes.last().is_some_and(|previous| previous.id >= node.id) {
            return Err(invalid("UI widget IDs are duplicated or unordered"));
        }
        nodes.push(node);
    }
    if !bytes.is_empty() || nodes.is_empty() {
        return Err(invalid(
            "empty UI widget group or unexpected trailing bytes",
        ));
    }
    Ok(nodes)
}

fn read_widget(bytes: &mut &[u8]) -> Result<UiLayoutNode> {
    let id = read_id(bytes)?;
    let flags = fixed::<1>(bytes)?[0];
    if flags & !0b11 != 0 {
        return Err(invalid("unknown UI widget flags"));
    }
    let name = read_text(bytes)?;
    let visible = flags & 1 != 0;
    let mut attributes = BTreeMap::new();
    let (tag, text, resource_instance) = if flags & 0b10 != 0 {
        let resource: UiResourceInstance = read_json(bytes)?;
        (RESOURCE_INSTANCE_TAG.into(), String::new(), Some(resource))
    } else {
        let tag = read_text(bytes)?;
        let text = read_text(bytes)?;
        for _ in 0..count(bytes, LayoutBudget::default().max_attributes_per_node)? {
            let key = read_text(bytes)?;
            if attributes
                .last_key_value()
                .is_some_and(|(last, _)| *last >= key)
            {
                return Err(invalid("UI attribute keys are duplicated or unordered"));
            }
            attributes.insert(key, read_text(bytes)?);
        }
        (tag, text, None)
    };
    let children_count = count(bytes, LayoutBudget::default().max_nodes)?;
    if children_count > bytes.len() / 36 {
        return Err(invalid("UI child record count exceeds remaining page"));
    }
    let mut children = Vec::with_capacity(children_count);
    for _ in 0..children_count {
        let child = read_id(bytes)?;
        let slot_id = fixed::<16>(bytes)?;
        let public_slot = if slot_id == [0; 16] {
            None
        } else {
            Some(UiPublicSlotId::from_bytes(slot_id).map_err(invalid)?)
        };
        children.push(ChildLink {
            child,
            slot: read_json(bytes)?,
            public_slot,
        });
    }
    Ok(UiLayoutNode {
        id,
        name,
        visible,
        tag,
        text,
        attributes,
        children,
        resource_instance,
    })
}

fn push_count(out: &mut Vec<u8>, count: usize, maximum: usize) -> Result<()> {
    if count > maximum {
        return Err(budget("UI record exceeds item limit"));
    }
    out.extend(
        u16::try_from(count)
            .map_err(|_| budget("UI record count overflow"))?
            .to_le_bytes(),
    );
    Ok(())
}

fn count(bytes: &mut &[u8], maximum: usize) -> Result<usize> {
    let count = usize::from(u16::from_le_bytes(fixed(bytes)?));
    if count > maximum {
        return Err(budget("UI record exceeds item limit"));
    }
    Ok(count)
}

fn push_field(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    if out.len() + 4 + bytes.len() > LayoutBudget::default().max_bytes {
        return Err(budget("UI record exceeds byte limit"));
    }
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

fn push_json(out: &mut Vec<u8>, value: &impl Serialize) -> Result<()> {
    push_field(out, &serde_json::to_vec(value).map_err(invalid)?)
}

fn read_json<T: DeserializeOwned>(bytes: &mut &[u8]) -> Result<T> {
    serde_json::from_slice(field(bytes)?).map_err(invalid)
}

fn read_text(bytes: &mut &[u8]) -> Result<String> {
    let data = field(bytes)?;
    if data.len() > LayoutBudget::default().max_text_bytes {
        return Err(budget("UI record text exceeds byte limit"));
    }
    Ok(std::str::from_utf8(data).map_err(invalid)?.to_owned())
}

fn read_id<T: TypedCellId>(bytes: &mut &[u8]) -> Result<T> {
    let id = CellId::from_bytes(fixed(bytes)?).map_err(invalid)?;
    Ok(T::from_raw(id))
}

fn fixed<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N]> {
    let (value, rest) = bytes.split_first_chunk::<N>().ok_or_else(truncated)?;
    *bytes = rest;
    Ok(*value)
}

fn field<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8]> {
    let len = u32::from_le_bytes(fixed(bytes)?) as usize;
    let (value, rest) = bytes.split_at_checked(len).ok_or_else(truncated)?;
    *bytes = rest;
    Ok(value)
}

fn truncated() -> cell_project::ProjectCommandError {
    invalid("truncated UI author page")
}
