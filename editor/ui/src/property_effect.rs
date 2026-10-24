//! Strict, reversible local UI property effects. Project owns installation/history.
use crate::{UiNodeId, layout_document::UiLayoutNode};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::{SemanticChange, SemanticDiff, SemanticRef, SemanticValue};
use db::AssetId;
use serde::{Deserialize, Serialize};

pub const UI_PROPERTY_EFFECT_SCHEMA: &str = "cell.ui.property-effect.v1";
pub const UI_AUTHOR_CAPABILITY: &str = "cell.project.ui-author-delta.v1";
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
    pub asset: AssetId,
    pub edits: Vec<PropertyEffect>,
}
pub(crate) fn node_ref(
    asset: AssetId,
    reference: &SemanticRef,
) -> Result<UiNodeId, ProjectCommandError> {
    let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return Err(invalid("complete UI WidgetRef required"));
    };
    let id = path
        .as_str()
        .strip_prefix("ui/widget/")
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| invalid("complete UI WidgetRef required"))?;
    if *reference != crate::widget_ref(asset, id) {
        return Err(invalid("UI WidgetRef owner or kind differs"));
    }
    Ok(id)
}
pub(crate) fn read(
    node: &UiLayoutNode,
    property: &str,
) -> Result<SemanticValue, ProjectCommandError> {
    Ok(match property {
        "name" => SemanticValue::Text(node.name.clone()),
        "text" => SemanticValue::Text(node.text.clone()),
        "visible" => SemanticValue::Bool(node.visible),
        key if key.starts_with("attribute.") => node
            .attributes
            .get(&key[10..])
            .cloned()
            .map(SemanticValue::Text)
            .unwrap_or(SemanticValue::Null),
        _ => return Err(invalid("unsupported ordinary UI field")),
    })
}
pub(crate) fn validate_value(
    property: &str,
    value: &SemanticValue,
) -> Result<(), ProjectCommandError> {
    if property.strip_prefix("attribute.").is_some_and(|key| {
        key.starts_with("source")
            || matches!(key, "src" | "resource" | "asset" | "url" | "file" | "path")
    }) {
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
pub(crate) fn property_value(
    node: &UiLayoutNode,
    key: &str,
) -> Result<SemanticValue, ProjectCommandError> {
    if key == "attribute" {
        crate::project_adapter::query_projection_value(
            serde_json::to_value(&node.attributes).map_err(invalid)?,
        )
    } else {
        read(node, key)
    }
}
pub(crate) fn diff(
    asset: AssetId,
    before: &UiLayoutNode,
    after: &UiLayoutNode,
) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
    let mut changes = Vec::new();
    let mut reverse = Vec::new();
    for key in ["attribute", "name", "text", "visible"] {
        let a = property_value(before, key)?;
        let b = property_value(after, key)?;
        if a != b {
            let property: cell_semantics::SemanticName = if key == "attribute" {
                "ui.attributes".to_string()
            } else {
                format!("ui.{key}")
            }
            .parse()
            .unwrap();
            let target = crate::widget_ref(asset, before.id);
            changes.push(SemanticChange::PropertyChanged {
                target: target.clone(),
                property: property.clone(),
                before: Some(a.clone()),
                after: Some(b.clone()),
            });
            reverse.push(SemanticChange::PropertyChanged {
                target,
                property,
                before: Some(b),
                after: Some(a),
            });
        }
    }
    Ok((SemanticDiff { changes }, SemanticDiff { changes: reverse }))
}
