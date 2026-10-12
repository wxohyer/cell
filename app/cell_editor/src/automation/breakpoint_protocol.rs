//! Offline personal breakpoint wire contract. Only stable author identities cross this port.
use super::{BridgeError, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A wire projection of the Controller's target, not a separate configuration model.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreakpointTargetRef {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub definition: blueprint_editor::DefinitionId,
    pub graph: blueprint_editor::GraphId,
    pub node: blueprint_editor::BlueprintNodeId,
}

impl From<BreakpointTargetRef> for crate::debug_breakpoints::BreakpointTarget {
    fn from(target: BreakpointTargetRef) -> Self {
        Self {
            project: target.project,
            asset: target.asset,
            definition: target.definition,
            graph: target.graph,
            node: target.node,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BreakpointRecordRef {
    pub target: BreakpointTargetRef,
    pub enabled: bool,
}

impl From<BreakpointRecordRef> for crate::debug_breakpoints::BreakpointRecord {
    fn from(record: BreakpointRecordRef) -> Self {
        Self {
            target: record.target.into(),
            enabled: record.enabled,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "snake_case", deny_unknown_fields)]
pub enum BreakpointIntent {
    List {
        project: db::ProjectId,
        expected_session_generation: u64,
        /// May be omitted only on the first page, when the caller learns the model generation.
        expected_config_generation: Option<u64>,
        offset: usize,
        limit: usize,
    },
    Set {
        project: db::ProjectId,
        expected_session_generation: u64,
        expected_config_generation: u64,
        record: BreakpointRecordRef,
    },
    Remove {
        project: db::ProjectId,
        expected_session_generation: u64,
        expected_config_generation: u64,
        target: BreakpointTargetRef,
    },
    Clear {
        project: db::ProjectId,
        expected_session_generation: u64,
        expected_config_generation: u64,
    },
}

impl BreakpointIntent {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::List { .. } => "project.debug.breakpoints.list",
            Self::Set { .. } => "project.debug.breakpoints.set",
            Self::Remove { .. } => "project.debug.breakpoints.remove",
            Self::Clear { .. } => "project.debug.breakpoints.clear",
        }
    }

    pub fn project(&self) -> db::ProjectId {
        match self {
            Self::List { project, .. }
            | Self::Set { project, .. }
            | Self::Remove { project, .. }
            | Self::Clear { project, .. } => *project,
        }
    }

    pub fn session_generation(&self) -> u64 {
        match self {
            Self::List {
                expected_session_generation,
                ..
            }
            | Self::Set {
                expected_session_generation,
                ..
            }
            | Self::Remove {
                expected_session_generation,
                ..
            }
            | Self::Clear {
                expected_session_generation,
                ..
            } => *expected_session_generation,
        }
    }

    pub fn validate(&self) -> Result<(), BridgeError> {
        let target = match self {
            Self::Set { record, .. } => Some(record.target),
            Self::Remove { target, .. } => Some(*target),
            Self::List {
                expected_config_generation,
                offset,
                limit,
                ..
            } => {
                if *limit == 0
                    || *limit > crate::debug_breakpoints::MAX_PAGE_RECORDS
                    || *offset > crate::debug_breakpoints::MAX_PROJECT_BREAKPOINTS
                    || (*offset != 0 && expected_config_generation.is_none())
                {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "bounded pagination requires a model generation after the first page",
                    ));
                }
                None
            }
            Self::Clear { .. } => None,
        };
        if target.is_some_and(|target| target.project != self.project()) {
            return Err(BridgeError::new(
                "project_mismatch",
                "target belongs to another project",
            ));
        }
        Ok(())
    }

    /// Both engine dispatch and the final Host handler reject retired project/session requests.
    pub(crate) fn validate_host(
        &self,
        project: Option<db::ProjectId>,
        generation: u64,
    ) -> Result<(), BridgeError> {
        self.validate()?;
        if project != Some(self.project()) || generation != self.session_generation() {
            return Err(BridgeError::new(
                "instance_changed",
                "breakpoint request belongs to a retired project or session",
            ));
        }
        Ok(())
    }
}

pub fn operation_readonly(operation: &str) -> Option<bool> {
    match operation {
        "project.debug.breakpoints.list" => Some(true),
        "project.debug.breakpoints.set"
        | "project.debug.breakpoints.remove"
        | "project.debug.breakpoints.clear" => Some(false),
        _ => None,
    }
}

pub fn inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    use super::schema::{object, typed_id};
    let target = object(
        json!({
            "project":typed_id::<db::ProjectId>(),
            "asset":typed_id::<db::AssetId>(),
            "definition":typed_id::<blueprint_editor::DefinitionId>(),
            "graph":typed_id::<blueprint_editor::GraphId>(),
            "node":typed_id::<blueprint_editor::BlueprintNodeId>()
        }),
        &["project", "asset", "definition", "graph", "node"],
    );
    let record = object(
        json!({"target":target,"enabled":{"type":"boolean"}}),
        &["target", "enabled"],
    );
    let generation = json!({"type":"integer","minimum":0});
    [
        ("list", "List personal breakpoint configuration without a live Run. First page may omit expected_config_generation; continuation pages must use the returned config_generation. Exact Host project and session generation required.", true),
        ("set", "Set one personal breakpoint through the GUI's ProjectController service. Explicit CELL_EDITOR_AUTOMATION_WRITE=1 required, author write permission not required. accepted/config_generation acknowledges configuration only, not durable persistence or runtime installation.", false),
        ("remove", "Remove one exact stable author breakpoint through ProjectController. Explicit CELL_EDITOR_AUTOMATION_WRITE=1 required. No ProjectCommand, author dirty state or history. Persistence phase and saved_generation are reported separately from acceptance.", false),
        ("clear", "Clear the Host project's personal breakpoints at the exact configuration generation. Explicit CELL_EDITOR_AUTOMATION_WRITE=1 required. accepted is not a durable save acknowledgement.", false),
    ]
    .into_iter()
    .map(|(suffix, description, readonly)| {
        let mut properties = json!({
            "project":typed_id::<db::ProjectId>(),
            "expected_session_generation":generation,
            "expected_config_generation":generation
        });
        let mut required = vec!["project", "expected_session_generation"];
        let name = match suffix {
            "list" => {
                properties["expected_config_generation"] = json!({"type":["integer","null"],"minimum":0});
                properties["offset"] = json!({"type":"integer","minimum":0,"maximum":crate::debug_breakpoints::MAX_PROJECT_BREAKPOINTS});
                properties["limit"] = json!({"type":"integer","minimum":1,"maximum":crate::debug_breakpoints::MAX_PAGE_RECORDS});
                required.extend(["offset", "limit"]);
                "project.debug.breakpoints.list"
            }
            "set" => {
                properties["record"] = record.clone();
                required.extend(["expected_config_generation", "record"]);
                "project.debug.breakpoints.set"
            }
            "remove" => {
                properties["target"] = target.clone();
                required.extend(["expected_config_generation", "target"]);
                "project.debug.breakpoints.remove"
            }
            _ => {
                required.push("expected_config_generation");
                "project.debug.breakpoints.clear"
            }
        };
        (name, description, object(properties, &required), readonly)
    })
    .collect()
}

pub fn tool_request(name: &str, args: Value) -> Result<Request, BridgeError> {
    if operation_readonly(name).is_none() {
        return Err(BridgeError::unsupported("unknown personal breakpoint tool"));
    }
    let mut fields = args.as_object().cloned().ok_or_else(|| {
        BridgeError::new("invalid_request", "breakpoint arguments must be an object")
    })?;
    if fields.contains_key("intent") {
        return Err(BridgeError::new(
            "invalid_request",
            "intent is selected by the tool",
        ));
    }
    fields.insert(
        "intent".into(),
        json!(name.strip_prefix("project.debug.breakpoints.").unwrap()),
    );
    let intent: BreakpointIntent = serde_json::from_value(Value::Object(fields)).map_err(|_| {
        BridgeError::new(
            "invalid_request",
            "breakpoint arguments do not match the declared schema",
        )
    })?;
    intent.validate()?;
    Ok(Request::Breakpoints { intent })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    fn target() -> BreakpointTargetRef {
        BreakpointTargetRef {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            definition: SystemIdGenerator.generate(),
            graph: SystemIdGenerator.generate(),
            node: SystemIdGenerator.generate(),
        }
    }

    fn set_arguments(target: BreakpointTargetRef) -> Value {
        json!({"project":target.project,"expected_session_generation":7,"expected_config_generation":3,"record":{"target":target,"enabled":true}})
    }

    #[test]
    fn complete_author_identity_and_explicit_generations_are_required() {
        let args = set_arguments(target());
        let request = tool_request("project.debug.breakpoints.set", args.clone()).unwrap();
        assert!(matches!(request, Request::Breakpoints { .. }));
        for key in [
            "project",
            "expected_session_generation",
            "expected_config_generation",
            "record",
        ] {
            let mut invalid = args.clone();
            invalid.as_object_mut().unwrap().remove(key);
            assert!(tool_request("project.debug.breakpoints.set", invalid).is_err());
        }
        for key in ["project", "asset", "definition", "graph", "node"] {
            let mut invalid = args.clone();
            invalid["record"]["target"]
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(tool_request("project.debug.breakpoints.set", invalid).is_err());
            let mut invalid = args.clone();
            invalid["record"]["target"][key] = json!(uuid::Uuid::new_v4().to_string());
            assert!(tool_request("project.debug.breakpoints.set", invalid).is_err());
        }
        for (key, value) in [
            (
                "run",
                json!(SystemIdGenerator.generate::<blueprint::RunId>()),
            ),
            (
                "instance",
                json!(SystemIdGenerator.generate::<blueprint::BehaviorInstanceId>()),
            ),
            ("principal", json!("admin")),
            ("intent", json!("clear")),
        ] {
            let mut invalid = args.clone();
            invalid[key] = value.clone();
            assert!(tool_request("project.debug.breakpoints.set", invalid).is_err());
            let mut invalid = args.clone();
            invalid["record"]["target"][key] = value;
            assert!(tool_request("project.debug.breakpoints.set", invalid).is_err());
        }
        let mut invalid = args.clone();
        invalid["record"]["target"]["node"] =
            json!(SystemIdGenerator.generate::<blueprint::BehaviorInstanceId>());
        assert!(tool_request("project.debug.breakpoints.set", invalid).is_err());
        let mut invalid = args;
        invalid["record"]["target"]["project"] =
            json!(SystemIdGenerator.generate::<db::ProjectId>());
        assert_eq!(
            tool_request("project.debug.breakpoints.set", invalid)
                .unwrap_err()
                .code,
            "project_mismatch"
        );
    }

    #[test]
    fn pagination_is_bounded_and_session_binding_survives_same_project_reopen() {
        let project = target().project;
        let first =
            json!({"project":project,"expected_session_generation":7,"offset":0,"limit":256});
        let Request::Breakpoints { intent } =
            tool_request("project.debug.breakpoints.list", first.clone()).unwrap()
        else {
            panic!()
        };
        intent.validate_host(Some(project), 7).unwrap();
        for (host_project, generation) in
            [(Some(project), 8), (Some(target().project), 7), (None, 7)]
        {
            assert_eq!(
                intent
                    .validate_host(host_project, generation)
                    .unwrap_err()
                    .code,
                "instance_changed"
            );
        }
        for (key, value) in [
            ("limit", 0),
            ("limit", 257),
            ("offset", 1),
            ("offset", 4097),
        ] {
            let mut invalid = first.clone();
            invalid[key] = json!(value);
            assert!(tool_request("project.debug.breakpoints.list", invalid).is_err());
        }
        let mut next = first;
        next["offset"] = json!(256);
        next["expected_config_generation"] = json!(3);
        tool_request("project.debug.breakpoints.list", next).unwrap();
    }

    #[test]
    fn remove_and_clear_cannot_downgrade_to_live_debug_or_omit_baseline() {
        let target = target();
        let args = json!({"project":target.project,"expected_session_generation":7,"expected_config_generation":3});
        tool_request("project.debug.breakpoints.clear", args.clone()).unwrap();
        let mut remove = args.clone();
        remove["target"] = json!(target);
        tool_request("project.debug.breakpoints.remove", remove.clone()).unwrap();
        for (name, mut args) in [
            ("project.debug.breakpoints.clear", args),
            ("project.debug.breakpoints.remove", remove),
        ] {
            args.as_object_mut()
                .unwrap()
                .remove("expected_config_generation");
            assert!(tool_request(name, args).is_err());
        }
        assert_eq!(operation_readonly("run.debug.breakpoints"), None);
        assert!(tool_request("run.debug.breakpoints", json!({})).is_err());
    }

    #[test]
    fn mcp_catalog_and_capabilities_expose_all_four_formal_tools() {
        let catalog = super::super::mcp::tools();
        let capabilities = super::super::protocol::capabilities();
        for (name, _, schema, readonly) in inputs() {
            let tool = catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap();
            assert_eq!(tool["inputSchema"], schema);
            assert_eq!(tool["annotations"]["readOnlyHint"], readonly);
            assert!(
                capabilities["features"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(name))
            );
        }
    }
}
