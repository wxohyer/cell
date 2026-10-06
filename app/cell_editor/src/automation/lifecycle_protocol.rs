//! Project lifecycle selectors are provider locators, never caller supplied Principals.
use super::{BridgeError, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectIntent {
    Create {
        name: String,
        #[serde(deserialize_with = "strict_locator")]
        locator: cell_project::ProjectLocator,
        expected_session_generation: u64,
    },
    Open {
        #[serde(deserialize_with = "strict_locator")]
        locator: cell_project::ProjectLocator,
        access: cell_project::ProjectAccessMode,
        expected_session_generation: u64,
    },
}
fn strict_locator<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<cell_project::ProjectLocator, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if !value.as_object().is_some_and(|object| {
        object.len() == 2 && object.contains_key("kind") && object.contains_key("value")
    }) {
        return Err(serde::de::Error::custom(
            "strict provider locator requires only kind and value",
        ));
    }
    serde_json::from_value(value).map_err(|_| serde::de::Error::custom("invalid provider locator"))
}
impl ProjectIntent {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Create { .. } => "project.create",
            Self::Open { .. } => "project.open",
        }
    }
    pub fn generation(&self) -> u64 {
        match self {
            Self::Create {
                expected_session_generation,
                ..
            }
            | Self::Open {
                expected_session_generation,
                ..
            } => *expected_session_generation,
        }
    }
    pub fn validate(&self) -> Result<(), BridgeError> {
        let locator = match self {
            Self::Create { name, locator, .. } => {
                if name.trim().is_empty() || name.len() > 255 || name.chars().any(char::is_control)
                {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "project name must contain 1..255 valid bytes",
                    ));
                }
                locator
            }
            Self::Open { locator, .. } => locator,
        };
        match locator {
            cell_project::ProjectLocator::DesktopPath(path) => {
                if !path.is_absolute()
                    || path
                        .to_str()
                        .is_none_or(|p| p.len() > 4096 || p.chars().any(char::is_control))
                    || path.components().any(|part| {
                        matches!(
                            part,
                            std::path::Component::ParentDir | std::path::Component::CurDir
                        )
                    })
                    || path.extension().is_none_or(|ext| ext != "cell")
                {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "Desktop locator must be a normalized absolute .cell path",
                    ));
                }
            }
            cell_project::ProjectLocator::RemoteProject(value)
                if value.is_empty()
                    || value.len() > 1024
                    || value.chars().any(char::is_control) =>
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "invalid remote project locator",
                ));
            }
            _ => {}
        }
        Ok(())
    }
}
pub fn inputs() -> Vec<(&'static str, &'static str, Value)> {
    use super::schema::object;
    let locator = json!({"oneOf":[object(json!({"kind":{"const":"desktop_path"},"value":{"type":"string","minLength":1,"maxLength":4096,"description":"Normalized absolute .cell path. Provider performs no-overwrite creation/lease checks."}}),&["kind","value"]),object(json!({"kind":{"const":"browser_project"},"value":super::schema::typed_id::<db::ProjectId>()}),&["kind","value"]),object(json!({"kind":{"const":"remote_project"},"value":{"type":"string","minLength":1,"maxLength":1024}}),&["kind","value"])]});
    vec![
        (
            "project.create",
            "Create and open a new project through the Host's existing ProjectStoreProvider and ProjectLifecycleCommands. Exact original session_generation required; rejects active author drafts/unsaved work/Run. No Principal selection or second writer. Receipt waits for actual creation/open; Unknown must never be retried.",
            object(
                json!({"name":{"type":"string","minLength":1,"maxLength":255},"locator":locator,"expected_session_generation":{"type":"integer","minimum":0}}),
                &["name", "locator", "expected_session_generation"],
            ),
        ),
        (
            "project.open",
            "Open an exact provider project locator in this window, preserving the sole Session authority. Exact original session_generation required; rejects pending/draft/unsaved author state and active Run. Expected lifecycle completion may transfer only its own minimal receipt to the new grant; reattach after the session changes.",
            object(
                json!({"locator":locator,"access":{"enum":["read_only","writable"]},"expected_session_generation":{"type":"integer","minimum":0}}),
                &["locator", "access", "expected_session_generation"],
            ),
        ),
    ]
}
pub fn tool_request(name: &str, args: Value) -> Result<Request, BridgeError> {
    if !inputs().iter().any(|(tool, ..)| *tool == name) {
        return Err(BridgeError::unsupported("unknown project lifecycle tool"));
    }
    let mut fields = args.as_object().cloned().ok_or_else(|| {
        BridgeError::new("invalid_request", "project arguments must be an object")
    })?;
    if fields.contains_key("intent") {
        return Err(BridgeError::new(
            "invalid_request",
            "intent is selected by the tool",
        ));
    }
    fields.insert(
        "intent".into(),
        json!(name.strip_prefix("project.").unwrap()),
    );
    let intent: ProjectIntent = serde_json::from_value(Value::Object(fields)).map_err(|_| {
        BridgeError::new(
            "invalid_request",
            "project arguments do not match the declared schema",
        )
    })?;
    intent.validate()?;
    Ok(Request::Project { intent })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_generation_and_provider_locators_are_required_without_impersonation() {
        let root = std::env::current_dir().unwrap();
        let locator = json!({
            "kind": "desktop_path",
            "value": root.join("AutomationQA.cell"),
        });
        tool_request(
            "project.create",
            json!({"name":"QA","locator":locator,"expected_session_generation":0}),
        )
        .unwrap();
        tool_request(
            "project.open",
            json!({"locator":locator,"access":"writable","expected_session_generation":0}),
        )
        .unwrap();
        assert!(tool_request("project.create", json!({"name":"QA","locator":locator})).is_err());
        assert!(
            tool_request(
                "project.open",
                json!({"locator":{"kind":"desktop_path","value":root.join("nested").join("..").join("wcr.cell")},"access":"writable","expected_session_generation":0})
            )
            .is_err()
        );
        assert!(
            tool_request(
                "project.open",
                json!({"locator":locator,"access":"writable","expected_session_generation":0,"principal":"admin"})
            )
            .is_err()
        );
    }
}
