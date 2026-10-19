//! Reversible, typed property edits for an accepted current-baseline layout document.
//!
//! This is the first R1 building block. It records the old and new value once so a
//! caller can install or undo the same edit without reconstructing a full document
//! diff. It intentionally does not replace document validation or project publication.

#[allow(unused_imports)]
use crate::layout_document::IntoStoredSlot;
use eui::layout::LayoutError;

use crate::{UiNodeId, layout_document::LayoutDocument};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutProperty {
    Name,
    Text,
    Visible,
    Attribute(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutPropertyValue {
    Name(String),
    Text(String),
    Visible(bool),
    Attribute(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutPropertyDelta {
    pub target: UiNodeId,
    pub property: LayoutProperty,
    pub before: LayoutPropertyValue,
    pub after: LayoutPropertyValue,
}

impl LayoutPropertyDelta {
    pub fn prepare(
        document: &LayoutDocument,
        target: UiNodeId,
        property: LayoutProperty,
        after: LayoutPropertyValue,
    ) -> Result<Self, LayoutError> {
        let before = read(document, target, &property)?;
        validate_kind(&property, &after)?;
        Ok(Self {
            target,
            property,
            before,
            after,
        })
    }

    pub fn inverse(&self) -> Self {
        Self {
            target: self.target,
            property: self.property.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
        }
    }

    pub fn apply(&self, document: &mut LayoutDocument) -> Result<(), LayoutError> {
        let current = read(document, self.target, &self.property)?;
        if current != self.before {
            return Err(LayoutError::new(
                "property",
                "layout property delta has a stale before value",
            ));
        }
        write(document, self.target, &self.property, &self.after)
    }
}

fn validate_kind(
    property: &LayoutProperty,
    value: &LayoutPropertyValue,
) -> Result<(), LayoutError> {
    let valid = matches!(
        (property, value),
        (LayoutProperty::Name, LayoutPropertyValue::Name(_))
            | (LayoutProperty::Text, LayoutPropertyValue::Text(_))
            | (LayoutProperty::Visible, LayoutPropertyValue::Visible(_))
            | (
                LayoutProperty::Attribute(_),
                LayoutPropertyValue::Attribute(_)
            )
    );
    if valid {
        Ok(())
    } else {
        Err(LayoutError::new(
            "property",
            "property delta value does not match the target field",
        ))
    }
}

fn read(
    document: &LayoutDocument,
    target: UiNodeId,
    property: &LayoutProperty,
) -> Result<LayoutPropertyValue, LayoutError> {
    let node = document
        .nodes
        .get(&target)
        .ok_or_else(|| LayoutError::new("target", "widget does not exist"))?;
    Ok(match property {
        LayoutProperty::Name => LayoutPropertyValue::Name(node.name.clone()),
        LayoutProperty::Text => LayoutPropertyValue::Text(node.text.clone()),
        LayoutProperty::Visible => LayoutPropertyValue::Visible(node.visible),
        LayoutProperty::Attribute(key) => {
            LayoutPropertyValue::Attribute(node.attributes.get(key).cloned())
        }
    })
}

fn write(
    document: &mut LayoutDocument,
    target: UiNodeId,
    property: &LayoutProperty,
    value: &LayoutPropertyValue,
) -> Result<(), LayoutError> {
    validate_kind(property, value)?;
    let node = document
        .nodes
        .get_mut(&target)
        .ok_or_else(|| LayoutError::new("target", "widget does not exist"))?;
    match (property, value) {
        (LayoutProperty::Name, LayoutPropertyValue::Name(value)) => node.name = value.clone(),
        (LayoutProperty::Text, LayoutPropertyValue::Text(value)) => node.text = value.clone(),
        (LayoutProperty::Visible, LayoutPropertyValue::Visible(value)) => node.visible = *value,
        (LayoutProperty::Attribute(key), LayoutPropertyValue::Attribute(value)) => {
            if let Some(value) = value {
                node.attributes.insert(key.clone(), value.clone());
            } else {
                node.attributes.remove(key);
            }
        }
        _ => unreachable!("validate_kind checked the property/value pair"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_document::{LayoutBudget, UiLayoutNode};
    use eui::{WidgetFactoryRegistry, layout::AnchorSlot};

    fn fixture() -> (LayoutDocument, UiNodeId) {
        let registry = WidgetFactoryRegistry::new();
        let mut document = LayoutDocument::new("Delta", UiLayoutNode::new("AnchorPanel"));
        let target = document
            .add_node(
                document.root,
                0,
                UiLayoutNode::new("Label"),
                AnchorSlot::default().into_stored(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        (document, target)
    }

    #[test]
    fn property_delta_applies_and_restores_without_recomputing_before_value() {
        let (mut document, target) = fixture();
        let original = document.clone();
        let delta = LayoutPropertyDelta::prepare(
            &document,
            target,
            LayoutProperty::Text,
            LayoutPropertyValue::Text("updated".into()),
        )
        .unwrap();

        delta.apply(&mut document).unwrap();
        assert_eq!(document.nodes[&target].text, "updated");
        delta.inverse().apply(&mut document).unwrap();
        assert_eq!(document, original);
    }

    #[test]
    fn property_delta_rejects_stale_candidate_and_supports_attribute_removal() {
        let (mut document, target) = fixture();
        let delta = LayoutPropertyDelta::prepare(
            &document,
            target,
            LayoutProperty::Attribute("class".into()),
            LayoutPropertyValue::Attribute(Some("primary".into())),
        )
        .unwrap();
        document.nodes.get_mut(&target).unwrap().text = "changed".into();
        delta.apply(&mut document).unwrap();

        let remove = LayoutPropertyDelta::prepare(
            &document,
            target,
            LayoutProperty::Attribute("class".into()),
            LayoutPropertyValue::Attribute(None),
        )
        .unwrap();
        remove.apply(&mut document).unwrap();
        assert!(!document.nodes[&target].attributes.contains_key("class"));

        let stale = LayoutPropertyDelta {
            target,
            property: LayoutProperty::Text,
            before: LayoutPropertyValue::Text("wrong".into()),
            after: LayoutPropertyValue::Text("next".into()),
        };
        assert!(stale.apply(&mut document).is_err());
    }
}
