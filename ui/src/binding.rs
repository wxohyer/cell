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
            validate_binding_format(fmt)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NumericSpec {
    Float { signed: bool, precision: Option<usize> },
    Int { signed: bool },
}

fn parse_numeric_spec(bytes: &[u8], start: usize) -> Option<(NumericSpec, usize)> {
    // `bytes[start]` is `'%'`
    let mut i = start + 1;
    let signed = if i < bytes.len() && bytes[i] == b'+' {
        i += 1;
        true
    } else {
        false
    };
    if i < bytes.len() && bytes[i] == b'd' {
        return Some((NumericSpec::Int { signed }, i + 1));
    }
    let precision = if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let digit_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == digit_start {
            return None;
        }
        let prec: usize = std::str::from_utf8(&bytes[digit_start..i]).ok()?.parse().ok()?;
        Some(prec.min(12))
    } else {
        None
    };
    if i < bytes.len() && bytes[i] == b'f' {
        return Some((NumericSpec::Float { signed, precision }, i + 1));
    }
    None
}

/// Validate an optional printf-style numeric format template (e.g. `"%.2f"`, `"%+.2f"`,
/// `"v=%.2f"`, `"y = %+.2f m"`, `"%.0f%%"`). Empty / whitespace-only strings are allowed.
pub fn validate_binding_format(fmt: &str) -> Result<(), String> {
    if fmt.trim().is_empty() {
        return Ok(());
    }
    let bytes = fmt.as_bytes();
    let mut i = 0;
    let mut specs = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'%' {
                i += 2;
                continue;
            }
            if let Some((_, next)) = parse_numeric_spec(bytes, i) {
                specs += 1;
                i = next;
                continue;
            }
            return Err(format!(
                "invalid UI property binding format `{fmt}`: unsupported `%` specifier (expected e.g. `%.2f`, `%+.2f`, `%d`, or template `v=%.2f`; escape literal `%` as `%%`)"
            ));
        }
        i += 1;
    }
    if specs == 0 {
        return Err(format!(
            "invalid UI property binding format `{fmt}`: missing numeric format specifier (expected e.g. `%.2f`, `%+.2f`, or `v=%.2f`)"
        ));
    }
    Ok(())
}

/// Format a numeric value using an optional printf-style template (e.g. `"%.2f"`, `"%+.2f"`,
/// `"v=%.2f"`, `"x = %+.1f m"`, `"%.0f%%"`).
pub fn format_bound_number(value: f64, format: Option<&str>) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if let Some(fmt) = format.filter(|s| !s.trim().is_empty())
        && validate_binding_format(fmt).is_ok()
    {
        let bytes = fmt.as_bytes();
        let mut out = String::with_capacity(fmt.len() + 8);
        let mut i = 0;
        let mut lit_start = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                out.push_str(&fmt[lit_start..i]);
                if i + 1 < bytes.len() && bytes[i + 1] == b'%' {
                    out.push('%');
                    i += 2;
                    lit_start = i;
                    continue;
                }
                if let Some((spec, next)) = parse_numeric_spec(bytes, i) {
                    match spec {
                        NumericSpec::Float { signed, precision } => {
                            let prec = precision.unwrap_or(6);
                            let factor = 10f64.powi(prec as i32);
                            let rounded = (value * factor).round() / factor;
                            let clean = if rounded == 0.0 { 0.0 } else { rounded };
                            if signed {
                                out.push_str(&format!("{clean:+.prec$}"));
                            } else {
                                out.push_str(&format!("{clean:.prec$}"));
                            }
                        }
                        NumericSpec::Int { signed } => {
                            let rounded = value.round() as i64;
                            if signed {
                                out.push_str(&format!("{rounded:+}"));
                            } else {
                                out.push_str(&format!("{rounded}"));
                            }
                        }
                    }
                    i = next;
                    lit_start = i;
                    continue;
                }
            }
            i += 1;
        }
        out.push_str(&fmt[lit_start..]);
        return out;
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    clean.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bound_number_supports_precision_signed_and_prefix_suffix_templates() {
        assert_eq!(format_bound_number(2.5, Some("%.2f")), "2.50");
        assert_eq!(format_bound_number(-0.0001, Some("%.2f")), "0.00");
        assert_eq!(format_bound_number(3.14159, Some("%+.2f")), "+3.14");
        assert_eq!(format_bound_number(-3.14159, Some("%+.2f")), "-3.14");
        assert_eq!(format_bound_number(3.14159, Some("v=%.2f")), "v=3.14");
        assert_eq!(format_bound_number(2.5, Some("y = %+.1f m")), "y = +2.5 m");
        assert_eq!(format_bound_number(75.4, Some("%.0f%%")), "75%");
        assert_eq!(format_bound_number(-3.7, Some("n=%d")), "n=-4");
        assert!(validate_binding_format("v=%.2f").is_ok());
        assert!(validate_binding_format("no specifier").is_err());
        assert!(validate_binding_format("bad %q").is_err());
    }
}
