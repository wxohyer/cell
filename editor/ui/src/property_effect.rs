//! Strict, reversible local UI property effects. Project owns installation/history.
use crate::{UiNodeId, layout_document::UiLayoutNode};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticRef, SemanticValue};
use db::AssetId;
use serde::{Deserialize, Serialize};

pub const UI_PROPERTY_RECORDS_SCHEMA: &str = "cell.ui.property_records";
pub(crate) fn invalid(message: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message.to_string())
}
pub(crate) fn budget(message: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message.to_string())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct PropertyEffect {
    pub target: SemanticRef,
    pub property: String,
    pub before: SemanticValue,
    pub after: SemanticValue,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PropertyBatch {
    pub schema_id: String,
    pub schema_version: u32,
    pub asset: AssetId,
    pub edits: Vec<PropertyEffect>,
}
/// Checked, allocation-free canonical spelling. The typed parser remains the
/// ID owner; reject aliases and malformed strings before constructing an error.
pub(crate) fn canonical_id<T: cell_id::TypedCellId>(value: &str) -> Option<T> {
    let (prefix, raw) = value.split_once(':')?;
    if prefix != T::PREFIX
        || raw.len() != 36
        || !raw.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
            }
        })
    {
        return None;
    }
    value.parse().ok()
}
pub(crate) fn widget_id(asset: AssetId, reference: &SemanticRef) -> Option<UiNodeId> {
    let cell_semantics::SemanticIdentity::DocumentPath { document, path } = &reference.identity
    else {
        return None;
    };
    if *document != asset.into_raw() || reference.kind.as_str() != "ui.widget" {
        return None;
    }
    canonical_id(path.as_str().strip_prefix("ui/widget/")?)
}
pub(crate) fn node_ref(
    asset: AssetId,
    reference: &SemanticRef,
) -> Result<UiNodeId, ProjectCommandError> {
    widget_id(asset, reference).ok_or_else(|| invalid("complete current UI WidgetRef required"))
}
pub(crate) fn read(
    node: &UiLayoutNode,
    property: &str,
) -> Result<SemanticValue, ProjectCommandError> {
    read_bounded(node, property, usize::MAX)
}
pub(crate) fn read_bounded(
    node: &UiLayoutNode,
    property: &str,
    max_text_bytes: usize,
) -> Result<SemanticValue, ProjectCommandError> {
    let text = match property {
        "name" => Some(&node.name),
        "text" => Some(&node.text),
        "visible" => return Ok(SemanticValue::Bool(node.visible)),
        key if key.starts_with("attribute.") => node.attributes.get(&key[10..]),
        _ => {
            return Err(invalid(format!(
                "unsupported ordinary UI field '{property}' (supported: name, text, visible, attribute.<key>)"
            )))
        }
    };
    match text {
        Some(text) if text.len() <= max_text_bytes => Ok(SemanticValue::Text(text.clone())),
        Some(_) => Err(invalid("UI property previous text extent differs")),
        None => Ok(SemanticValue::Null),
    }
}
pub(crate) fn is_source_field(key: &str) -> bool {
    key.starts_with("source")
        || matches!(key, "src" | "resource" | "asset" | "url" | "file" | "path")
}
pub(crate) fn validate_value(
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    if property
        .strip_prefix("attribute.")
        .is_some_and(is_source_field)
    {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "source fields require the complete owning adapter",
        ));
    }
    crate::author_commands::validate_property_value(property, value).map_err(|error| {
        ProjectCommandError::new(
            if error.code == cell_project::ProjectSessionErrorCode::BudgetExceeded {
                ProjectErrorCode::BudgetExceeded
            } else {
                ProjectErrorCode::InvalidRequest
            },
            error.message,
        )
    })?;
    // This codec-level check has no owning node. The shared planner checks
    // transport shape; write checks tag-specific attributes against the real
    // target, including enum size presets on TextInput/TimePicker/Switch.
    if property == "name" && matches!(value,SemanticValue::Text(name) if name.is_empty()) {
        return Err(invalid("UI names must be nonempty"));
    }
    Ok(())
}
pub(crate) fn write(
    node: &mut UiLayoutNode,
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    validate_value(property, value)?;
    if node.resource_instance.is_some() && !matches!(property, "name" | "visible") {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "resource body is readonly",
        ));
    }
    match (property, value) {
        ("name", SemanticValue::Text(value)) => node.name = value.clone(),
        ("text", SemanticValue::Text(value)) => node.text = value.clone(),
        ("visible", SemanticValue::Bool(value)) => node.visible = *value,
        (key, value) if key.starts_with("attribute.") => {
            let key = &key[10..];
            if crate::layout_document::bypass_attribute_for(&node.tag, key) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "reserved UI attribute",
                ));
            }
            if let SemanticValue::Text(value) = value {
                node.attributes.insert(key.into(), value.clone());
            } else {
                node.attributes.remove(key);
            }
        }
        _ => return Err(invalid("UI field type differs")),
    }
    Ok(())
}
pub(crate) fn text_len(node: &UiLayoutNode) -> usize {
    node.name.len()
        + node.tag.len()
        + node.text.len()
        + node
            .attributes
            .iter()
            .map(|(k, v)| k.len() + v.len())
            .sum::<usize>()
}
/// Exact variable-size canonical fields only. Topology and other node fields
/// are frozen, so no child/attachment traversal is needed for byte accounting.
pub(crate) fn json_len(node: &UiLayoutNode) -> Result<usize, ProjectCommandError> {
    let name = crate::author_codec::json_string_len(&node.name).map_err(invalid)?;
    let text = crate::author_codec::json_string_len(&node.text).map_err(invalid)?;
    let attributes = serde_json::to_vec_pretty(&node.attributes).map_err(invalid)?;
    // attributes is nested at document.nodes[].content.attributes: eight
    // additional spaces per continuation line versus standalone pretty JSON.
    name.checked_add(text)
        .and_then(|n| n.checked_add(if node.visible { 4 } else { 5 }))
        .and_then(|n| n.checked_add(attributes.len()))
        .and_then(|n| n.checked_add(attributes.iter().filter(|b| **b == b'\n').count() * 8))
        .ok_or_else(|| budget("UI node field byte overflow"))
}
