//! Public Agent discovery is a projection of existing Host/Adapter capabilities.
use super::BridgeError;
use cell_project::ProjectDomainProjectedView;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// 协议类型与 producer 支持分开；该表只把原 Command tag 映射到 Host 委托操作。
/// 实际 producer、当前项目权限与字段约束始终由 Core 的能力查询提供。
pub fn command_host_operation(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "apply_semantic_action" => "command.prepare.semantic",
        "extract_domain_artifact" => "command.prepare.extract",
        "create_folder" | "create_asset" => "command.prepare.create",
        "rename_entry" => "command.prepare.rename",
        "move_entries" => "command.prepare.move",
        "duplicate_assets" => "command.prepare.duplicate",
        "delete_entries" => "command.prepare.delete",
        "restore_entries" => "command.prepare.restore",
        "set_entrypoint" => "command.prepare.set_entrypoint",
        "update_project_settings" => "command.prepare.settings",
        "save_all" => "project.save_all",
        "save_settings" => "project.save_settings",
        "commit_working_copy" => "document.save",
        "undo" => "history.undo",
        "redo" => "history.redo",
        _ => return None,
    })
}

/// Host 只进一步收窄原 Core 快照，不根据领域名或 schema 推断持久 producer。
pub fn effective_capabilities(
    mut core: cell_project::ProjectEffectiveCapabilities,
    authorize: impl Fn(&str) -> bool,
) -> Value {
    for command in &mut core.commands {
        if command.supported
            && !command_host_operation(&command.tag)
                .is_some_and(|operation| authorize(operation) && authorize("command.apply"))
        {
            command.supported = false;
            command.reason = Some("host_grant_denied".into());
        }
    }
    for operation in &mut core.domain_operations {
        if operation.supported
            && !(authorize("command.prepare.semantic") && authorize("command.apply"))
        {
            operation.supported = false;
            operation.reason = Some("host_grant_denied".into());
        }
    }
    let mut value = serde_json::to_value(core).expect("typed effective capabilities serialize");
    value["availability"] = json!("available");
    value["observation_only"] = json!(true);
    value["request_admission_required"] = json!(true);
    value["supported_prepare_commands"] = json!(supported_prepare_commands(&value));
    value["project_folder_authoring"] = super::schema::project_folder_authoring_profile();
    value["project_asset_path_authoring"] = super::schema::project_asset_path_authoring_profile();
    value["project_asset_lifecycle_authoring"] =
        super::schema::project_asset_lifecycle_authoring_profile();
    value
}

pub fn supported_prepare_commands(effective: &Value) -> Vec<String> {
    effective["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|command| command["supported"] == true)
        .filter_map(|command| command["tag"].as_str())
        .filter(|tag| super::schema::prepare_tags().contains(tag))
        .map(str::to_owned)
        .collect()
}

fn author_feature_reason(value: &Value, name: &str) -> Option<String> {
    let tag = match name {
        "history.undo" => Some("undo"),
        "history.redo" => Some("redo"),
        "project.save_all" => Some("save_all"),
        "project.save_settings" => Some("save_settings"),
        "document.save" => Some("commit_working_copy"),
        "command.prepare" | "command.apply" => None,
        _ => return None,
    };
    let effective = &value["effective_authoring"];
    if effective["availability"] != "available" {
        return Some("capability_observation_unavailable".into());
    }
    let Some(commands) = effective["commands"].as_array() else {
        return Some("capability_observation_unavailable".into());
    };
    if let Some(tag) = tag {
        let command = commands.iter().find(|command| command["tag"] == tag);
        if command.is_some_and(|command| command["supported"] == true) {
            None
        } else {
            Some(
                command
                    .and_then(|command| command["reason"].as_str())
                    .unwrap_or("no_producer")
                    .to_owned(),
            )
        }
    } else if commands.iter().any(|command| {
        command["supported"] == true
            && command["tag"]
                .as_str()
                .is_some_and(|tag| super::schema::prepare_tags().contains(&tag))
    }) {
        None
    } else {
        Some("requires_supported_command_or_asset_query".into())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentQueryInput {
    pub asset: db::AssetId,
    #[serde(default)]
    pub query: cell_semantics::SemanticQuery,
    #[serde(default)]
    pub projection: cell_project::ProjectDomainProjection,
    #[serde(default)]
    pub pagination: AgentPagination,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentPagination {
    pub max_pages: u16,
    pub max_total_bytes: usize,
}
impl Default for AgentPagination {
    fn default() -> Self {
        Self {
            max_pages: 1,
            max_total_bytes: 4 * 1024 * 1024,
        }
    }
}
impl AgentPagination {
    pub fn validate(&self) -> Result<(), BridgeError> {
        if self.max_pages == 0
            || self.max_pages > 64
            || self.max_total_bytes < 4096
            || self.max_total_bytes > 8 * 1024 * 1024
        {
            return Err(BridgeError::new(
                "invalid_request",
                "pagination requires 1..=64 max_pages and 4096..=8388608 max_total_bytes",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSchemaInput {
    pub asset: db::AssetId,
    #[serde(default)]
    pub operation: Option<cell_semantics::SemanticName>,
    #[serde(default)]
    pub max_bytes: Option<u32>,
}

/// No schema bundle is included. The CLI then intersects this with its own feature set.
pub fn compact_capabilities(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.remove("schemas");
        object.remove("format_registry");
        object.remove("binding_operations_scope");
        object.remove("typed_behavior_operations");
    }
    value["agent"] = json!({"profile":"cell.agent_reply","query_projection":true,"schema_on_demand":true,"schema_cache":"cache schema by source fingerprint and visible content hash; never cache grants as authorization","target_checks":"Host availability is not target authorization or admission; rechecked on execution"});
    value["agent"]["input_contract"] =
        json!("cell_editor_cli agent contract -> result.read_inputs / result.authoring_inputs");
    value
}

/// Offline syntax descriptions. Formal DTO codecs and Adapter validation still apply.
pub fn read_inputs() -> Value {
    let name = json!({"type":"string","pattern":"^[a-z][a-z0-9_]*(\\.[a-z][a-z0-9_]*)+$"});
    let asset = super::schema::typed_id::<db::AssetId>();
    json!({
        "agent.query":{"type":"object","additionalProperties":false,"required":["asset"],"properties":{
            "asset":asset,
            "query":{"type":"object","additionalProperties":false,"required":["kinds","include_descendants"],"description":"Omit query to use the original SemanticQuery default; an explicit query follows its required typed fields.","properties":{
                "scope":{"type":["object","null"],"description":"Exact complete SemanticRef; original Request codec validates full typed identity"},
                "kinds":{"type":"array","items":name},"include_descendants":{"type":"boolean"},"cursor":{"type":["string","null"]},"limit":{"type":["integer","null"],"minimum":1,"maximum":4096}
            }},
            "projection":{"type":"object","additionalProperties":false,"properties":{
                "properties":{"type":["array","null"],"items":name,"description":"Default [] requests no properties; null explicitly requests all"},
                "include_schema":{"type":"boolean"},"schema_operation":{"type":["string","null"]},"schema_only":{"type":"boolean"},
                "include_affordances":{"type":"boolean"},"include_relations":{"type":"boolean"},"include_description":{"type":"boolean"},"include_origin":{"type":"boolean"},
                "max_bytes":{"type":"integer","minimum":1,"maximum":cell_project::DOMAIN_QUERY_MAX_BYTES,"default":32768,"description":"Complete Project projected payload budget; Agent/receipt/context overhead is additional"}
            }},
            "pagination":{"type":"object","additionalProperties":false,"properties":{"max_pages":{"type":"integer","minimum":1,"maximum":64,"default":1},"max_total_bytes":{"type":"integer","minimum":4096,"maximum":8388608,"default":4194304,"description":"Multi-page aggregate budget; reserve one projected page plus 8192 bytes"}}}
        }},
        "agent.schema":{"type":"object","additionalProperties":false,"required":["asset"],"properties":{"asset":asset,"operation":{"type":["string","null"]},"max_bytes":{"type":"integer","minimum":1,"maximum":cell_project::DOMAIN_QUERY_MAX_BYTES}}},
        "schema_kind":"Domain schema parameters use the existing SemanticValueSchema descriptors; these are not an invented complete nested JSON Schema. Query getter values are not assumed valid setter arguments."
    })
}

/// Narrow the existing public bridge boundary before encoding, including read-only mode.
pub fn projected_value(
    mut view: ProjectDomainProjectedView,
    force_read_only: bool,
) -> Result<Value, BridgeError> {
    if view
        .coverage
        .projection
        .schema_operation
        .as_ref()
        .is_some_and(|operation| operation.as_str().starts_with("ui.binding"))
    {
        return Err(BridgeError::unsupported(
            "operation is outside the public domain facade",
        ));
    }
    let force_read_only = force_read_only || view.read_only;
    if force_read_only {
        view.read_only = true;
        for node in &mut view.nodes {
            node.state.read_only = true;
        }
    }
    if let Some(schema) = &mut view.schema {
        schema.operations.retain(|op| {
            !op.action.operation.as_str().starts_with("ui.binding") && !force_read_only
        });
    }
    for node in &mut view.nodes {
        if let Some(actions) = &mut node.affordances {
            actions.retain(|action| !action.as_str().starts_with("ui.binding") && !force_read_only);
        }
    }
    let hash = view
        .schema
        .as_ref()
        .map(|schema| serde_json::to_vec(schema).map(|bytes| db::BlobId::for_bytes(&bytes)))
        .transpose()
        .map_err(|e| BridgeError::new("internal", e.to_string()))?;
    let cache_key=db::BlobId::for_bytes(&serde_json::to_vec(&json!({"source":view.schema_ref,"read_only":force_read_only,"operation":view.coverage.projection.schema_operation,"facade":"cli-domain-v1"})).map_err(|e|BridgeError::new("internal",e.to_string()))?);
    let mut value =
        serde_json::to_value(view).map_err(|e| BridgeError::new("internal", e.to_string()))?;
    if let Some(hash) = hash {
        value["schema_content_hash"] = json!(hash);
    }
    value["schema_cache_key"] = json!(cache_key);
    value["schema_visibility"] = json!({"read_only":force_read_only,"facade":"cli-domain-v1","source_ref_is_not_visible_hash":true,"grants_must_be_rechecked":true});
    Ok(value)
}

/// The manifest records why known features are unavailable in this concrete client.
pub fn client_capabilities(mut value: Value, runtime: bool, closed_features: &[&str]) -> Value {
    let writable = value["write_enabled"] == true;
    let headless_without_runtime =
        value["headless_runtime"].is_null() && value["host_kind"] == "headless_session";
    let mut features = Vec::new();
    if let Some(names) = value["features"].as_array() {
        for name in names.iter().filter_map(Value::as_str) {
            let unsupported_view = !closed_features.contains(&name)
                || name == "editor.view_intent"
                || name.starts_with("preview.")
                || name.starts_with("editor.ui.")
                || name.starts_with("project.breakpoints.");
            let runtime_operation =
                name.starts_with("run.") || name.starts_with("function_package.execution.");
            let author_operation = name.starts_with("command.")
                || name.starts_with("history.")
                || matches!(name, "project.save_all" | "document.save")
                || name.ends_with(".prepare")
                || name.ends_with(".cancel");
            let grant = value["operation_grants"].get(name).and_then(Value::as_bool);
            let reason = if unsupported_view {
                Some("outside_cli_facade".to_owned())
            } else if runtime_operation && !runtime {
                Some("cli_runtime_feature_disabled".to_owned())
            } else if runtime_operation && headless_without_runtime {
                Some("host_runtime_feature_disabled".to_owned())
            } else if grant == Some(false) || author_operation && !writable {
                Some("host_grant_or_access_denied".to_owned())
            } else {
                author_feature_reason(&value, name)
            };
            features.push(json!({"name":name,"available":reason.is_none(),"reason":reason}));
        }
    }
    value["features"] = json!(features);
    value["features_semantics"] = json!(
        "current client facade intersected with observed Core producers and grants; request admission is rechecked"
    );
    if value["run_observation"].is_object() {
        let supported = value["run_observation"]["supported"] == true;
        value["run_observation"]["available_in_cli"] = json!(runtime && supported);
        value["run_observation"]["cli_runtime_feature"] = json!(runtime);
    }
    // Keep only grants for CLI-supported features; the full raw inventory remains separately available.
    if let Some(grants) = value["operation_grants"].as_object_mut() {
        grants.retain(|name, _| closed_features.contains(&name.as_str()));
    }
    value
}
