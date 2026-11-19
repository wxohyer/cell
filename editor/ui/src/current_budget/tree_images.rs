//! Author records selected by the original request. No full parent row, node
//! array, or document serialization is necessary to price one stable link.
use super::*;
use cell_semantics::SemanticValue as V;
use cell_ui::{ChildLink, StoredSlot};

fn edge_shape(link: ChildLink) -> Result<Shape, ProjectCommandError> {
    let link = Shape::from_value(&link)?;
    // A member can enter the middle on replay: include both non-null
    // sibling IDs and its parent in the exact placement envelope.
    link.checked_add(Shape {
        records: 0,
        compact_bytes: 224,
        objects: 1,
        fields: 4,
        strings: 7,
        ..Shape::default()
    })
}
pub(super) fn prospective(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
    source: &super::super::super::current_tree::TreeScope,
    input: u64,
) -> Result<Shape, ProjectCommandError> {
    let mut images = Shape::default();
    let target = root
        .local_property_node(&r.target)
        .ok_or_else(|| invalid("missing UI tree target"))?
        .id;
    if matches!(
        r.operation.as_str(),
        "ui.widget_delete" | "ui.widget_replace_content"
    ) {
        let mut take = |id| -> Result<(), ProjectCommandError> {
            images = images.checked_add(root.tree.retirement_image_shape(id)?)?;
            Ok(())
        };
        if r.operation.as_str() == "ui.widget_replace_content" {
            for l in root.tree.children(target) {
                take(l.child)?;
            }
        } else if let Some(V::List(list)) = r.arguments.get("ui.nodes") {
            for v in list {
                let V::Reference(id) = v else {
                    return Err(invalid("invalid tree selection"));
                };
                take(
                    root.local_property_node(id)
                        .ok_or_else(|| invalid("unknown UI member"))?
                        .id,
                )?;
            }
        } else {
            take(target)?;
        }
    }
    if matches!(
        r.operation.as_str(),
        "ui.widget_create" | "ui.widget_replace_content"
    ) {
        let Some(V::Text(kind)) = r.arguments.get("ui.widget_kind") else {
            return Err(invalid("missing widget kind"));
        };
        let mut birth = Shape::default();
        cell_ui_eui::with_author_registry(|reg| -> Result<(), ProjectCommandError> {
            let tag = crate::layout_document::author_widget_tag_ref(reg, kind)
                .ok_or_else(|| invalid("unavailable widget kind"))?;
            let single = reg
                .descriptor_ref(tag)
                .is_some_and(|d| d.child_policy == eui::declarative::WidgetChildPolicy::Single);
            let name = match r.arguments.get("ui.name") {
                Some(V::Text(s)) => s.len(),
                _ => tag.len() + 8,
            };
            for (index, (tag, name)) in [(tag, name), ("AnchorPanel", "content".len() + 8)]
                .into_iter()
                .take(1 + usize::from(single))
                .enumerate()
            {
                let payload =
                    crate::project_adapter::default_widget_text(tag).len() + tag.len() + name;
                birth = birth.checked_add(Shape {
                    records: 1,
                    objects: 3,
                    fields: 9,
                    strings: 14,
                    arrays: 1,
                    items: 0,
                    compact_bytes: 256 + 6 * payload as u64,
                })?;
                let slot = if index == 1 || r.operation.as_str() == "ui.widget_replace_content" {
                    StoredSlot::Content {}
                } else if r.arguments.contains_key("ui.slot") {
                    // Typed supplied Slot fields are all accounted by the
                    // borrowed request shape; add its owning edge envelope.
                    birth = birth.checked_add(Shape::request_values(r, input)?)?;
                    StoredSlot::Content {}
                } else {
                    crate::layout_document::default_slot(reg, &root.raw_node(target).unwrap().tag)
                        .map_err(validation_error)?
                };
                let mut edge = edge_shape(ChildLink {
                    child: target,
                    public_slot: None,
                    slot,
                })?;
                // Largest decimal default Grid cell / Dock side region.
                edge.compact_bytes += 64;
                birth = birth.checked_add(edge)?;
            }
            Ok(())
        })?;
        images = images.checked_add(birth)?;
    } else if r.operation.as_str() != "ui.widget_delete" {
        let mut changed = |id: UiNodeId| {
            let e = root
                .tree
                .placement(id)
                .ok_or_else(|| invalid("missing incoming UI link"))?;
            images = images.checked_add(edge_shape(e.link)?.scaled(2)?)?;
            Ok::<_, ProjectCommandError>(())
        };
        if let Some(V::List(edits)) = r.arguments.get("ui.edits") {
            for edit in edits {
                let V::Object(fields) = edit else {
                    return Err(invalid("invalid layout row"));
                };
                let Some(V::Reference(r)) = fields.get("ui.node") else {
                    return Err(invalid("missing layout target"));
                };
                changed(
                    root.local_property_node(r)
                        .ok_or_else(|| invalid("missing layout target"))?
                        .id,
                )?;
            }
        } else {
            changed(target)?;
        }
        // Preserve/reorder copy the prior Slot. Explicit replacements may
        // grow the normalized value; price their actual original structure.
        if r.arguments.contains_key("ui.slot") || r.arguments.contains_key("ui.edits") {
            images = images.checked_add(Shape::request_values(r, input)?)?;
        }
        if matches!(r.arguments.get("ui.layout_policy"),Some(V::Text(v)) if v=="reset") {
            let Some(V::Reference(parent)) = r.arguments.get("ui.parent") else {
                return Err(invalid("missing destination"));
            };
            let n = root
                .local_property_node(parent)
                .ok_or_else(|| invalid("missing destination"))?;
            let slot = cell_ui_eui::with_author_registry(|reg| {
                crate::layout_document::default_slot(reg, &n.tag)
            })
            .map_err(validation_error)?;
            images = images.checked_add(edge_shape(ChildLink {
                child: target,
                public_slot: None,
                slot,
            })?)?;
        }
    }
    // Selection overlaps may visit a retired subtree repeatedly. Sum is
    // conservative. The backing current closure is bounded by tree ownership.
    images.records = source.nodes + source.edges;
    Ok(images)
}

/// Only restored/born shells own dynamic payload in the resulting root.
/// Retired subtree images and the original request belong to history.
pub(super) fn installed_bytes(records: &Value, reverse: bool) -> Result<u64, ProjectCommandError> {
    let mut bytes = 0;
    let field = if reverse { "before" } else { "after" };
    for step in records
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("missing UI tree steps"))?
    {
        if step.get("kind").and_then(Value::as_str) != Some("node") {
            continue;
        }
        if ["before", "after"].iter().any(|k| {
            step.get(*k)
                .and_then(|n| n.get("resource_instance"))
                .is_some_and(|v| !v.is_null())
        }) {
            return Err(ProjectCommandError::new(
                cell_project::ProjectErrorCode::Unsupported,
                "resource instance membership needs source authorization",
            ));
        }
        let n = step
            .get(field)
            .ok_or_else(|| invalid("missing UI member image"))?;
        if n.is_null() {
            continue;
        }
        let text = |k| {
            n.get(k)
                .and_then(Value::as_str)
                .map(|s| s.len() as u64)
                .ok_or_else(|| invalid("missing UI member text"))
        };
        let attrs = n
            .get("attributes")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("missing UI attributes"))?;
        let mut strings = 2 * text("name")? + text("text")? + text("tag")? + 4 * 64;
        for (k, v) in attrs {
            strings = add(
                strings,
                k.len() as u64
                    + v.as_str()
                        .ok_or_else(|| invalid("invalid UI attribute"))?
                        .len() as u64
                    + 128,
            )?;
        }
        let maps = if attrs.is_empty() {
            0
        } else {
            1 + (attrs.len() - 1) / 5
        };
        let native = (size_of::<UiLayoutNode>() + 128) as u64
            + strings
            + maps as u64 * (22 * size_of::<String>() + 12 * size_of::<usize>() + 256) as u64;
        bytes = add(bytes, native)?;
    }
    Ok(bytes)
}

/// The creator chooses the first free name by probing base/base_2/... . The
/// candidate names are temporary strings; a supplied name bypasses the loop.
/// On replay a forged cause can claim any name, so bound the check against
/// the live source population instead of trusting a suffix in the wire.
pub(super) fn name_walk(
    root: &UiOwningWorking,
    tag_bytes: usize,
    scans: usize,
    added: usize,
) -> Result<Peak, ProjectCommandError> {
    if scans == 0 {
        return Ok(records::zero().peak);
    }
    let count = (root.names.len() + added + 1) as u64;
    let digits = u64::from(count.max(1).ilog10()) + 1;
    let one = tag_bytes as u64 + digits + 32;
    let stage = mul(mul(count, scans as u64)?, 2 * one)?;
    Ok(Peak {
        work_units: mul(stage, (root.names.height() + 1) as u64)?,
        staged_bytes: stage,
        resident_bytes: 4 * one,
    })
}
pub(super) fn creation_names(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
) -> Result<Peak, ProjectCommandError> {
    if !matches!(
        r.operation.as_str(),
        "ui.widget_create" | "ui.widget_replace_content"
    ) {
        return Ok(records::zero().peak);
    }
    let Some(V::Text(kind)) = r.arguments.get("ui.widget_kind") else {
        return Err(invalid("missing widget kind"));
    };
    cell_ui_eui::with_author_registry(|reg| {
        let tag = crate::layout_document::author_widget_tag_ref(reg, kind)
            .ok_or_else(|| invalid("unavailable widget type"))?;
        let single = reg
            .descriptor_ref(tag)
            .is_some_and(|d| d.child_policy == eui::declarative::WidgetChildPolicy::Single);
        name_walk(
            root,
            tag.len().max("content".len()),
            usize::from(single)
                + usize::from(!matches!(r.arguments.get("ui.name"), Some(V::Text(_)))),
            0,
        )
    })
}
