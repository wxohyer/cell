//! Current typed node signature fields projected from a borrowed wire image.
//! No NodeData, author JSON tree, overrides or Pin inventory is constructed.
use super::*;
use serde::Deserialize;
pub(super) fn field<'a>(
    value: &'a serde_json::Value,
    name: &str,
    index: usize,
) -> Option<&'a serde_json::Value> {
    value.get(name).or_else(|| value.as_array()?.get(index))
}
fn invalid() -> ProjectCommandError {
    failure("invalid current signature source image")
}
fn text(value: Option<&serde_json::Value>) -> Result<&str, ProjectCommandError> {
    value
        .and_then(serde_json::Value::as_str)
        .ok_or_else(invalid)
}
fn optional<T: std::str::FromStr>(
    value: Option<&serde_json::Value>,
) -> Result<Option<T>, ProjectCommandError> {
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => Ok(Some(
            value
                .as_str()
                .ok_or_else(invalid)?
                .parse()
                .map_err(|_| invalid())?,
        )),
    }
}
#[derive(Debug)]
struct InlineError;
impl std::fmt::Display for InlineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid current enum")
    }
}
impl std::error::Error for InlineError {}
impl serde::de::Error for InlineError {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self
    }
}
fn unit<'de, T: Deserialize<'de>>(text: &'de str) -> Result<T, ProjectCommandError> {
    T::deserialize(serde::de::value::BorrowedStrDeserializer::<InlineError>::new(text))
        .map_err(|_| invalid())
}
fn property(value: &serde_json::Value) -> Result<NodeProperty, ProjectCommandError> {
    let kind = text(field(value, "kind", 0))?;
    let payload = field(value, "value", 1);
    Ok(match kind {
        "none" => NodeProperty::None,
        "variable" => NodeProperty::Variable(optional(payload)?),
        "local" => NodeProperty::Local(optional(payload)?),
        "event" => NodeProperty::Event(optional(payload)?),
        "parameter" => NodeProperty::Parameter(optional(payload)?),
        "binding" => NodeProperty::Binding(optional(payload)?),
        "export" => NodeProperty::Export(optional(payload)?),
        "collection" => {
            let p = payload.ok_or_else(invalid)?;
            let ty = field(p, "ty", 0)
                .filter(|value| !value.is_null())
                .map(|value| pin_type_argument::parse_argument(SignatureArgument::Plain(value)))
                .transpose()?;
            NodeProperty::Collection(blueprint_definition::CollectionProperty {
                ty,
                field: optional(field(p, "field", 1))?,
                variant: optional(field(p, "variant", 2))?,
                body: optional(field(p, "body", 3))?,
                count: field(p, "count", 4)
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(invalid)?,
            })
        }
        "type" => NodeProperty::Type(pin_type_argument::parse_argument(
            SignatureArgument::Plain(payload.ok_or_else(invalid)?),
        )?),
        "comparison" => NodeProperty::Comparison(unit(text(payload)?)?),
        "host_call" => {
            let p = payload.ok_or_else(invalid)?;
            let operation = field(p, "operation", 0)
                .filter(|value| !value.is_null())
                .map(|value| unit(value.as_str().ok_or_else(invalid)?))
                .transpose()?;
            let version = field(p, "version", 1)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(invalid)?;
            NodeProperty::HostCall(HostCallProperty { operation, version })
        }
        "public_interface" => {
            let p = payload.ok_or_else(invalid)?;
            NodeProperty::PublicInterface(blueprint_definition::PublicInterfaceProperty {
                import: optional(field(p, "import", 0))?,
                event: optional(field(p, "event", 1))?,
            })
        }
        _ => return Err(invalid()),
    })
}
#[cfg(test)]
pub(super) fn with_projection<T>(
    node: &serde_json::Value,
    name: &str,
    value: &serde_json::Value,
    fold: impl FnOnce(blueprint_definition::SignatureNodeView<'_>) -> Result<T, ProjectCommandError>,
) -> Result<Option<T>, ProjectCommandError> {
    if signature_preserving_property(name) {
        return Ok(None);
    }
    with_views(node, name, value, |_, after| fold(after))
}
pub(super) fn with_views<T>(
    node: &serde_json::Value,
    name: &str,
    value: &serde_json::Value,
    fold: impl FnOnce(
        blueprint_definition::SignatureNodeView<'_>,
        blueprint_definition::SignatureNodeView<'_>,
    ) -> Result<T, ProjectCommandError>,
) -> Result<Option<T>, ProjectCommandError> {
    let id = text(field(node, "id", 0))?.parse().map_err(|_| invalid())?;
    let template = unit(text(field(node, "template", 1))?)?;
    let format_text_arguments = field(node, "format_text_arguments", 5)
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(invalid)?;
    // Format's domain recipe depends on its scalar count, not its text payload.
    let property = if name == "blueprint.arguments" {
        NodeProperty::None
    } else {
        property(field(node, "property", 4).ok_or_else(invalid)?)?
    };
    let current = blueprint_definition::SignatureNodeView {
        id,
        template,
        property: &property,
        format_text_arguments,
    };
    let projected = project_wire_signature_property(current, name, value)?;
    fold(current, projected.view(current)).map(Some)
}
