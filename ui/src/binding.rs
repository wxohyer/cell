//! Declarative one-way UI property bindings (`UiPropertyBinding`), parallel to
//! `PlotCurveBinding`: binds a widget property (`text`, `value`, `visible`, `enabled`,
//! `class`) directly to an inline Blueprint variable or zero-argument pure function
//! without imperative refresh boilerplate.

use crate::{UiLayoutNode, UiNodeId};
use blueprint_definition::{BehaviorSlotId, DefinitionId, ExportId, PortId, VariableId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const UI_PROPERTY_BINDING_VERSION: u32 = 1;
pub const MAX_UI_PROPERTY_BINDINGS: usize = 256;
pub const MAX_BINDING_FORMAT_BYTES: usize = 64;

cell_id::define_id!(pub struct UiPropertyBindingId("uibind"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiBindableProperty {
    Text,
    Value,
    Visible,
    Enabled,
    Class,
}

impl UiBindableProperty {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Value => "value",
            Self::Visible => "visible",
            Self::Enabled => "enabled",
            Self::Class => "class",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "text" => Some(Self::Text),
            "value" => Some(Self::Value),
            "visible" => Some(Self::Visible),
            "enabled" => Some(Self::Enabled),
            "class" => Some(Self::Class),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiBindingSource {
    Variable { variable: VariableId },
    PureFunction { function: ExportId, output: PortId },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPropertyBinding {
    pub version: u32,
    pub id: UiPropertyBindingId,
    pub target: UiNodeId,
    pub property: UiBindableProperty,
    pub behavior_slot: BehaviorSlotId,
    pub definition: DefinitionId,
    pub source: UiBindingSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

pub fn validate_property_bindings<R>(
    bindings: &[UiPropertyBinding],
    nodes: &BTreeMap<UiNodeId, UiLayoutNode<R>>,
) -> Result<(), String> {
    if bindings.len() > MAX_UI_PROPERTY_BINDINGS {
        return Err(format!(
            "UI property binding count exceeds limit ({MAX_UI_PROPERTY_BINDINGS})"
        ));
    }
    let mut seen_ids = BTreeSet::new();
    let mut seen_targets = BTreeSet::new();
    for binding in bindings {
        if binding.version != UI_PROPERTY_BINDING_VERSION {
            return Err("unsupported UI property binding version".into());
        }
        if !seen_ids.insert(binding.id) {
            return Err("duplicate UI property binding id".into());
        }
        if !seen_targets.insert((binding.target, binding.property)) {
            return Err(format!(
                "duplicate UI property binding for ({}, {})",
                binding.target,
                binding.property.as_str()
            ));
        }
        if !nodes.contains_key(&binding.target) {
            return Err(format!(
                "UI property binding target {} does not exist",
                binding.target
            ));
        }
        if let Some(fmt) = &binding.format {
            if fmt.len() > MAX_BINDING_FORMAT_BYTES {
                return Err("UI property binding format exceeds 64 bytes".into());
            }
        }
    }
    Ok(())
}

/// Format a numeric value using an optional printf-style decimal format (e.g. `"%.2f"`).
pub fn format_bound_number(value: f64, format: Option<&str>) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if let Some(fmt) = format.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(rest) = fmt.strip_prefix("%.")
            && let Some(digits) = rest.strip_suffix('f')
            && let Ok(prec) = digits.parse::<usize>()
        {
            let prec = prec.min(12);
            let factor = 10f64.powi(prec as i32);
            let rounded = (value * factor).round() / factor;
            let clean = if rounded == 0.0 { 0.0 } else { rounded };
            return format!("{clean:.prec$}");
        }
        if let Some(rest) = fmt.strip_prefix("%+.")
            && let Some(digits) = rest.strip_suffix('f')
            && let Ok(prec) = digits.parse::<usize>()
        {
            let prec = prec.min(12);
            let factor = 10f64.powi(prec as i32);
            let rounded = (value * factor).round() / factor;
            let clean = if rounded == 0.0 { 0.0 } else { rounded };
            return format!("{clean:+.prec$}");
        }
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    clean.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bound_number_supports_precision_and_signed_specs() {
        assert_eq!(format_bound_number(2.5, Some("%.2f")), "2.50");
        assert_eq!(format_bound_number(-0.0001, Some("%.2f")), "0.00");
        assert_eq!(format_bound_number(3.14159, Some("%+.2f")), "+3.14");
        assert_eq!(format_bound_number(-3.14159, Some("%+.2f")), "-3.14");
    }
}
