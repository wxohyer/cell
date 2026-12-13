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
    CreateWithProfile {
        name: String,
        profile: String,
        #[serde(deserialize_with = "strict_optional_locator")]
        locator: Option<cell_project::ProjectLocator>,
        expected_session_generation: u64,
    },
    RecoverCreation {
        #[serde(deserialize_with = "strict_recovery_context")]
        context: cell_project::ProjectCreationRecoveryContext,
        expected_session_generation: u64,
    },
    Open {
        #[serde(deserialize_with = "strict_locator")]
        locator: cell_project::ProjectLocator,
        access: cell_project::ProjectAccessMode,
        expected_session_generation: u64,
    },
}
/// Actual Host operation facts, distinct from Core publication outcomes and
/// from an observer failing to look up an already accepted receipt.
#[derive(Clone)]
pub enum HostLifecycleOutcome {
    AuthorGuardRejected {
        error: Value,
    },
    ProviderOpenFailed {
        error: Value,
    },
    #[cfg(any(test, feature = "test-support", target_arch = "wasm32"))]
    AdmissionRejected {
        error: BridgeError,
    },
    ActivationFailed {
        error: Value,
    },
    ActivationUnknown {
        error: Value,
    },
}
impl HostLifecycleOutcome {
    pub fn value(&self) -> Value {
        match self {
            Self::AuthorGuardRejected { error } => {
                json!({"status":"host_rejected","outcome_class":"host_completion","retry_safe":false,
                "host_outcome":{"kind":"author_guard_rejected","phase":"author_state_guard","app_accepted":true,"host_task_dispatched":true,"core_create_dispatched":false,"provider_open_dispatched":false,"provider_session_returned":false,"error":error}})
            }
            Self::ProviderOpenFailed { error } => {
                json!({"status":"open_failed","outcome_class":"host_completion","retry_safe":false,
                "host_outcome":{"kind":"provider_open_failed","phase":"provider_open","app_accepted":true,"host_task_dispatched":true,"core_create_dispatched":false,"provider_open_dispatched":true,"provider_session_returned":false,"error":error}})
            }
            Self::ActivationFailed { error } => {
                json!({"status":"activation_failed","outcome_class":"host_completion","retry_safe":false,
                "host_outcome":{"kind":"activation_failed","phase":"session_activation","app_accepted":true,"host_task_dispatched":true,"core_create_dispatched":false,"provider_open_dispatched":true,"provider_session_returned":true,"error":error}})
            }
            Self::ActivationUnknown { error } => {
                json!({"status":"unknown","outcome_class":"host_completion","retry_safe":false,
                "host_outcome":{"kind":"activation_unknown","phase":"session_activation","app_accepted":true,"host_task_dispatched":true,"core_create_dispatched":false,"provider_open_dispatched":true,"provider_session_returned":true,"error":error}})
            }
            #[cfg(any(test, feature = "test-support", target_arch = "wasm32"))]
            Self::AdmissionRejected { error } => {
                json!({"status":"admission_rejected","outcome_class":"host_completion","retry_safe":false,
                "host_outcome":{"kind":"admission_rejected","phase":"ui_admission","app_accepted":false,"host_task_dispatched":false,"core_create_dispatched":false,"provider_open_dispatched":false,"provider_session_returned":false,"error":error}})
            }
        }
    }
    pub fn completion_value(
        &self,
        sequence: u64,
        intent: Option<&ProjectIntent>,
        request: Option<&cell_project::ProjectLifecycleRequest>,
        current: Option<db::ProjectId>,
        generation: u64,
        message: &str,
    ) -> Value {
        let mut value = self.value();
        // No accepted sequence or Core identity exists for initial admission.
        #[cfg(any(test, feature = "test-support", target_arch = "wasm32"))]
        if matches!(self, Self::AdmissionRejected { .. }) {
            return value;
        }
        value["sequence"] = json!(sequence);
        value["project"] = json!(current);
        value["current_project"] = json!(current);
        value["session_generation"] = json!(generation);
        value["source_session_generation"] = json!(intent.map(|intent| intent.generation()));
        value["command_id"] = json!(request.map(|request| request.command_id));
        value["original_intent"] = json!(intent);
        value["original_request"] = json!(request);
        value["message"] = json!(message);
        value["returned_session_record"] = Value::Null;
        value["target_installed"] = Value::Null;
        value
    }
    /// Only real queued operation failures can settle an accepted Pending.
    /// Initial admission failures are not retroactive facts for another flight.
    pub fn is_queued_terminal(value: &Value) -> bool {
        let fact = &value["host_outcome"];
        value["outcome_class"] == "host_completion"
            && value.get("core_outcome").is_none()
            && fact["app_accepted"] == true
            && fact["host_task_dispatched"] == true
            && fact["core_create_dispatched"] == false
            && ((fact["kind"] == "author_guard_rejected"
                && fact["phase"] == "author_state_guard"
                && fact["provider_open_dispatched"] == false
                && fact["provider_session_returned"] == false)
                || (fact["kind"] == "provider_open_failed"
                    && fact["phase"] == "provider_open"
                    && fact["provider_open_dispatched"] == true
                    && fact["provider_session_returned"] == false)
                || (fact["kind"] == "activation_failed"
                    && fact["phase"] == "session_activation"
                    && fact["provider_open_dispatched"] == true
                    && fact["provider_session_returned"] == true))
    }
    pub fn is_queued_unknown(value: &Value) -> bool {
        let fact = &value["host_outcome"];
        value["outcome_class"] == "host_completion"
            && value.get("core_outcome").is_none()
            && value["status"] == "unknown"
            && fact["kind"] == "activation_unknown"
            && fact["phase"] == "session_activation"
            && fact["app_accepted"] == true
            && fact["host_task_dispatched"] == true
            && fact["core_create_dispatched"] == false
            && fact["provider_open_dispatched"] == true
            && fact["provider_session_returned"] == true
    }
}
fn strict_recovery_context<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<cell_project::ProjectCreationRecoveryContext, D::Error> {
    crate::project_lifecycle_service::decode_creation_recovery_context(Value::deserialize(
        deserializer,
    )?)
    .map_err(serde::de::Error::custom)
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
fn strict_optional_locator<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<cell_project::ProjectLocator>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(None);
    }
    strict_locator(value)
        .map(Some)
        .map_err(serde::de::Error::custom)
}
impl ProjectIntent {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Create { .. } => "project.create",
            Self::CreateWithProfile { .. } => "project.create_with_profile",
            Self::RecoverCreation { .. } => "project.recover_creation",
            Self::Open { .. } => "project.open",
        }
    }
    pub fn generation(&self) -> u64 {
        match self {
            Self::Create {
                expected_session_generation,
                ..
            }
            | Self::CreateWithProfile {
                expected_session_generation,
                ..
            }
            | Self::RecoverCreation {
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
            Self::Create { name, .. } | Self::CreateWithProfile { name, .. } => {
                if name.trim().is_empty() || name.len() > 255 || name.chars().any(char::is_control)
                {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "project name must contain 1..255 valid bytes",
                    ));
                }
                if let Self::CreateWithProfile { profile, .. } = self {
                    if profile.is_empty()
                        || profile.len() > 128
                        || !profile
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                    {
                        return Err(BridgeError::new(
                            "invalid_request",
                            "invalid registered creation profile ID",
                        ));
                    }
                }
                match self {
                    Self::Create { locator, .. } => Some(locator),
                    Self::CreateWithProfile { locator, .. } => locator.as_ref(),
                    _ => unreachable!(),
                }
            }
            Self::RecoverCreation { context, .. } => {
                return crate::project_lifecycle_service::validate_creation_recovery_context(
                    context,
                )
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()));
            }
            Self::Open { locator, .. } => Some(locator),
        };
        let Some(locator) = locator else {
            return Ok(());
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
fn creation_recovery_context_schema(locator: Value) -> Value {
    use super::schema::{object, typed_id};
    let blob = json!({"type":"string","pattern":"^blob:[0-9a-fA-F]{64}$"});
    let publication = object(
        json!({
            "project":typed_id::<db::ProjectId>(), "publication":typed_id::<cell_project::ProjectCommandId>(),
            "plan":blob,"source_head":{"oneOf":[{"type":"null"},blob]},"intent_head":blob,"final_head":blob,
            "storage_generation":{"type":"integer","minimum":0}
        }),
        &[
            "project",
            "publication",
            "plan",
            "source_head",
            "intent_head",
            "final_head",
            "storage_generation",
        ],
    );
    let record = object(
        json!({"project_id":typed_id::<db::ProjectId>(),"name":{"type":"string","minLength":1,"maxLength":255},"locator":locator}),
        &["project_id", "name", "locator"],
    );
    let mut retained_locator = locator.clone();
    retained_locator["oneOf"][0]["properties"]["value"]["description"] = json!(
        "Normalized absolute UTF-8 retained workspace path; Provider validates staging ownership and original plan."
    );
    object(
        json!({"publication":publication,"stage":{"enum":["head_publication","workspace_staging_sync","workspace_rename","workspace_parent_sync","browser_notification","browser_index","open"]},"rename_confirmed":{"type":"boolean"},"target":record,"retained_locator":{"oneOf":[{"type":"null"},retained_locator]},"browser_database":{"oneOf":[{"type":"null"},{"type":"string","minLength":1,"maxLength":1024}]},"index_registered":{"type":"boolean"}}),
        &[
            "publication",
            "stage",
            "rename_confirmed",
            "target",
            "retained_locator",
            "browser_database",
            "index_registered",
        ],
    )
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
            "project.create_with_profile",
            "Create and open using an explicitly registered trusted Host template. Core allocates all Project/Asset IDs. locator is explicitly null for Web provider creation or an exact Native locator. Original generation, policy, author-state guards, task and Unknown receipt rules are identical to project.create; no caller bodies, adapters or raw seeds.",
            object(
                json!({"name":{"type":"string","minLength":1,"maxLength":255},"profile":{"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9._-]+$"},"locator":{"oneOf":[{"type":"null"},locator.clone()]},"expected_session_generation":{"type":"integer","minimum":0}}),
                &["name", "profile", "locator", "expected_session_generation"],
            ),
        ),
        (
            "project.recover_creation",
            "Recover only the original creation publication. Context is an untrusted locator hint, never an authority or permission; Provider validates original plan/identity under its writer lease. Exact current session generation and normal author-state guards apply. Unknown retains updated context; never submit Create as recovery.",
            object(
                json!({"context":creation_recovery_context_schema(locator.clone()),"expected_session_generation":{"type":"integer","minimum":0}}),
                &["context", "expected_session_generation"],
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
    fn explicit_profile_create_keeps_strict_inputs_and_provider_locator_boundary() {
        let args = json!({"name":"Pair", "profile":crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE,
            "locator":null, "expected_session_generation":7});
        let request = tool_request("project.create_with_profile", args.clone()).unwrap();
        let Request::Project { intent } = request else {
            panic!("expected typed lifecycle");
        };
        assert_eq!(intent.operation(), "project.create_with_profile");
        assert_eq!(intent.generation(), 7);
        assert!(matches!(
            intent,
            ProjectIntent::CreateWithProfile { locator: None, .. }
        ));
        let mut native = args.clone();
        native["locator"] = json!({"kind":"desktop_path","value":std::env::current_dir().unwrap().join("Pair.cell")});
        tool_request("project.create_with_profile", native.clone()).unwrap();
        native["locator"]["extra"] = json!(true);
        assert!(tool_request("project.create_with_profile", native).is_err());
        for field in ["profile", "locator", "expected_session_generation"] {
            let mut missing = args.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(
                tool_request("project.create_with_profile", missing).is_err(),
                "{field}"
            );
        }
        for field in ["principal", "adapters", "seed", "asset_id", "intent"] {
            let mut extra = args.clone();
            extra[field] = json!("caller-controlled");
            assert!(
                tool_request("project.create_with_profile", extra).is_err(),
                "{field}"
            );
        }
        for profile in ["", "bad/profile", " leading", "非ASCII"] {
            let mut invalid = args.clone();
            invalid["profile"] = json!(profile);
            assert!(tool_request("project.create_with_profile", invalid).is_err());
        }
        assert!(tool_request("project.create", args).is_err());
    }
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
