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
    #[serde(default)]
    pub intent: Option<String>,
    #[serde(default)]
    pub fields: Option<Vec<String>>,
    #[serde(default)]
    pub since_revision: Option<u64>,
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
                "properties":{"type":["array","null"],"items":name,"description":"Default [] requests no properties; pass null for all or list keys like [\"blueprint.port_direction\",\"blueprint.port_key\",\"blueprint.port_type\"]"},
                "include_schema":{"type":"boolean"},"schema_operation":{"type":["string","null"]},"schema_only":{"type":"boolean"},
                "include_affordances":{"type":"boolean"},"include_relations":{"type":"boolean","description":"Set true to include pin connection relations such as blueprint.connected_to"},"include_description":{"type":"boolean"},"include_origin":{"type":"boolean"},
                "max_bytes":{"type":"integer","minimum":1,"maximum":cell_project::DOMAIN_QUERY_MAX_BYTES,"default":32768,"description":"Complete Project projected payload budget; Agent/receipt/context overhead is additional"}
            }},
            "pagination":{"type":"object","additionalProperties":false,"properties":{"max_pages":{"type":"integer","minimum":1,"maximum":64,"default":1},"max_total_bytes":{"type":"integer","minimum":4096,"maximum":8388608,"default":4194304,"description":"Multi-page aggregate budget; reserve one projected page plus 8192 bytes"}}},
            "intent":{"type":["string","null"],"enum":["wiring","layout","rendering","inspect",null],"description":"Optional task-oriented projection filter (wiring|layout|rendering|inspect)."},
            "fields":{"type":["array","null"],"items":{"type":"string"},"description":"Optional explicit property whitelist."},
            "since_revision":{"type":["integer","null"],"minimum":0,"description":"Optional document revision watermark to return incremental diff changes instead of a full snapshot."}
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
    let include_affordances = view.coverage.projection.include_affordances;
    let include_schema = view.coverage.projection.include_schema;
    let mut value =
        serde_json::to_value(view).map_err(|e| BridgeError::new("internal", e.to_string()))?;
    if let Some(hash) = hash {
        value["schema_content_hash"] = json!(hash);
    }
    value["schema_cache_key"] = json!(cache_key);
    value["schema_visibility"] = json!({"read_only":force_read_only,"facade":"cli-domain-v1","source_ref_is_not_visible_hash":true,"grants_must_be_rechecked":true});
    enrich_projected_blueprint_nodes(&mut value);
    let _ = super::read_contract::normalize_document_query_value(
        &mut value,
        &super::read_contract::DocumentQueryProjectionOptions {
            include_affordances,
            include_schema,
            intent: None,
            fields: None,
            projection_level: "projected".into(),
        },
    );
    Ok(value)
}

/// Surface derived observability fields on `blueprint.handler` nodes (such as
/// `behavior.host_event`, `behavior.target`, and `blueprint.entry_node`) directly
/// at the agent query facade without altering core incremental byte budgets.
fn enrich_projected_blueprint_nodes(value: &mut Value) {
    let Some(nodes) = value.get_mut("nodes").and_then(Value::as_array_mut) else {
        return;
    };
    for node in nodes {
        let kind = node
            .pointer("/reference/kind")
            .or_else(|| node.get("kind"))
            .and_then(Value::as_str);
        if kind != Some("blueprint.handler") {
            continue;
        }
        let doc = node
            .pointer("/reference/identity/document")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let def_prefix = node
            .pointer("/reference/identity/path")
            .and_then(Value::as_str)
            .and_then(|p| p.split("/handlers/").next())
            .map(str::to_owned);
        let decl_raw = node
            .pointer("/properties/behavior.declaration/value/value")
            .or_else(|| node.pointer("/properties/behavior.declaration/value"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(decl_raw) = decl_raw else {
            continue;
        };
        let Ok(decl) = serde_json::from_str::<Value>(&decl_raw) else {
            continue;
        };
        let Some(props) = node.get_mut("properties").and_then(Value::as_object_mut) else {
            continue;
        };
        if !props.contains_key("behavior.host_event") {
            if let Some(host_event) = decl.get("host_event").and_then(Value::as_str) {
                props.insert(
                    "behavior.host_event".into(),
                    json!({
                        "value": {"kind": "text", "value": host_event},
                        "mutable": false,
                        "sensitive": false
                    }),
                );
            }
        }
        if let (Some(doc), Some(def_prefix)) = (doc, def_prefix) {
            if !props.contains_key("blueprint.entry_node") {
                if let (Some(graph), Some(entry)) = (
                    decl.get("graph").and_then(Value::as_str),
                    decl.get("entry").and_then(Value::as_str),
                ) {
                    props.insert(
                        "blueprint.entry_node".into(),
                        json!({
                            "value": {
                                "kind": "reference",
                                "value": {
                                    "kind": "blueprint.node",
                                    "identity": {
                                        "identity": "document_path",
                                        "document": doc,
                                        "path": format!("{def_prefix}/graphs/{graph}/nodes/{entry}")
                                    }
                                }
                            },
                            "mutable": false,
                            "sensitive": false
                        }),
                    );
                }
            }
            if !props.contains_key("behavior.target") {
                if let Some(target) = decl.get("target").and_then(Value::as_str) {
                    props.insert(
                        "behavior.target".into(),
                        json!({
                            "value": {
                                "kind": "reference",
                                "value": {
                                    "kind": "blueprint.binding",
                                    "identity": {
                                        "identity": "document_path",
                                        "document": doc,
                                        "path": format!("{def_prefix}/bindings/{target}")
                                    }
                                }
                            },
                            "mutable": false,
                            "sensitive": false
                        }),
                    );
                }
            }
        }
    }
}

/// Auto-generated catalog of built-in functions supported by `MathExpression`.
pub fn math_functions_catalog_value() -> Value {
    let functions: Vec<Value> = blueprint_definition::math_expression_builtins()
        .iter()
        .map(|spec| {
            json!({
                "name": spec.name,
                "aliases": spec.aliases,
                "arity": spec.arity,
                "category": spec.category,
                "signature": spec.signature,
            })
        })
        .collect();
    json!({
        "schema_version": 1,
        "count": functions.len(),
        "syntax_modes": {
            "expression": "Standard expression mode (e.g. `clamp(abs(x - h), 0, 10)` or `a * x^2 + b * x + c`). Supports all listed functions, multi-character identifiers, comparisons, and boolean operators.",
            "equation": r"Equation/LaTeX mode (e.g. `y = ax^2 + bx + c` or `y = \frac{1}{2}x^2`). Single-letter implicit multiplication applies; use expression mode when calling multi-letter functions like abs/min/max/clamp."
        },
        "functions": functions,
    })
}

/// Normalize any pin/property type name (`"Bool"`, `"布尔"`, `"Float"`, etc.) to the
/// canonical lowercase wire type vocabulary (`"boolean"`, `"number"`, `"integer"`, `"text"`, etc.).
pub fn canonical_wire_type_name(raw: &str) -> &str {
    if let Some(mapped) = blueprint_definition::PinType::wire_name_from_str(raw) {
        return mapped;
    }
    match raw {
        "Bool" | "bool" | "Boolean" => "boolean",
        "Text" | "String" => "text",
        "Int" | "Integer" => "integer",
        "Float" | "Number" => "number",
        "Object" => "object",
        "List" | "Array" => "list",
        "Reference" => "reference",
        "Null" => "null",
        other => other,
    }
}

/// Resolve static pin definitions `(port_key, label, direction, wire_type)` for a
/// `NodeTemplate` serialized in `snake_case` (e.g. `"add"`, `"branch"`, `"format_text"`).
/// Returns `None` for templates with dynamic signatures (which carry `dynamic_pins` in
/// `ui.authoring_record`) or unknown template names.
pub fn static_node_pins_for_template(
    template_snake_case: &str,
    format_text_arguments: usize,
) -> Option<Vec<(&'static str, &'static str, &'static str, &'static str)>> {
    let template: blueprint_definition::NodeTemplate =
        serde_json::from_value(Value::String(template_snake_case.to_owned())).ok()?;
    if template.has_dynamic_signature() {
        return None;
    }
    let pin_count = if template == blueprint_definition::NodeTemplate::FormatText {
        format_text_arguments.clamp(1, 8) + 2
    } else {
        template.pins().len()
    };
    let mut out = Vec::with_capacity(pin_count);
    for idx in 0..pin_count {
        let pin = blueprint_definition::node_pin(template, format_text_arguments, idx)?;
        let direction = match pin.direction {
            blueprint_definition::PinDirection::Input => "input",
            blueprint_definition::PinDirection::Output => "output",
        };
        out.push((
            pin.id.as_ref(),
            pin.label.as_ref(),
            direction,
            pin.data_type.wire_name(),
        ));
    }
    Some(out)
}

/// Auto-generated catalog of `NodeTemplate` entries with static pin signatures and canonical wire types.
pub fn blueprint_nodes_catalog_value() -> Value {
    let nodes: Vec<Value> = blueprint_definition::NodeTemplate::ALL
        .iter()
        .map(|&template| {
            let node_kind = blueprint_editor::blueprint_node_kind(template);
            let pins: Vec<Value> = template
                .pins()
                .iter()
                .filter(|pin| {
                    // FormatText defaults to 1 argument (`arg0`) until `blueprint.arguments` is increased (1..=8).
                    !(template == blueprint_definition::NodeTemplate::FormatText
                        && pin.id == "arg1")
                })
                .map(|pin| {
                    let direction = match pin.direction {
                        blueprint_definition::PinDirection::Input => "input",
                        blueprint_definition::PinDirection::Output => "output",
                    };
                    let wire_type = pin.data_type.wire_name();
                    let mut pin_obj = json!({
                        "id": pin.id,
                        "port_key": pin.id,
                        "name": pin.id,
                        "label": pin.label,
                        "type": wire_type,
                        "wire_type": wire_type,
                        "direction": direction,
                    });
                    if template == blueprint_definition::NodeTemplate::MathExpression
                        && pin.id == blueprint_definition::MATH_EXPRESSION_OUTPUT_PIN_ID
                    {
                        pin_obj["static_label"] = json!(pin.label);
                        pin_obj["label"] =
                            json!(blueprint_definition::MATH_EXPRESSION_OUTPUT_PIN_LABEL);
                        pin_obj["runtime_default_label"] =
                            json!(blueprint_definition::MATH_EXPRESSION_OUTPUT_PIN_LABEL);
                        pin_obj["runtime_label_note"] = json!(format!(
                            "Uses equation LHS when source contains '=', otherwise \"{}\".",
                            blueprint_definition::MATH_EXPRESSION_OUTPUT_PIN_LABEL
                        ));
                    }
                    pin_obj
                })
                .collect();
            let is_dynamic = template.has_dynamic_signature()
                || template == blueprint_definition::NodeTemplate::FormatText;
            let mut entry = json!({
                "node_kind": node_kind,
                "template": format!("{template:?}"),
                "title": template.title(),
                "category": format!("{:?}", template.category()),
                "description": template.description(),
                "dynamic_signature": is_dynamic,
                "requires_definition_context": template.requires_definition_context(),
                "is_event_entry": template.is_event_entry(),
                "pins": pins,
            });
            match template {
                blueprint_definition::NodeTemplate::HostCommand => {
                    entry["evaluation_note"] = json!(
                        "UI programmatic writes (`ui.set_value`, `ui.set_text`, `ui.set_class`, `ui.toggle_class`) are silent and never recursively re-emit `ui.value_changed`, so defensive `var_syncing` reentrancy flags are unnecessary. For coupled sliders, update derived readouts on `ui.value_changed` and normalize/snap on `ui.edit_confirmed`."
                    );
                }
                blueprint_definition::NodeTemplate::FormatText => {
                    entry["config_properties"] = json!(["blueprint.arguments"]);
                    entry["evaluation_note"] = json!(
                        "Starts with 1 argument pin (`arg0`, plus `format` input and `out` output); set `blueprint.arguments` (integer 1..=8) via `blueprint.property_set` to add `arg1`..`arg7` in order. Use `{0}`, `{1}`, ... placeholders in `format`."
                    );
                }
                blueprint_definition::NodeTemplate::Select => {
                    entry["evaluation_note"] = json!(
                        "Pure short-circuit ternary: evaluates `condition` first and ONLY evaluates the selected branch (`true_value` or `false_value`). Safe for divide-by-zero / NaN guards without faulting on the unselected branch."
                    );
                }
                blueprint_definition::NodeTemplate::SelectInt => {
                    entry["evaluation_note"] = json!(
                        "Pure short-circuit integer switch: evaluates `index` first and ONLY evaluates the matching connected `option_0`..`option_3` (falling back to `default` when out of range or unconnected)."
                    );
                }
                blueprint_definition::NodeTemplate::And => {
                    entry["evaluation_note"] = json!(
                        "Pure short-circuit logical AND: evaluates `lhs` first; when `lhs` is false, returns false without evaluating `rhs`."
                    );
                }
                blueprint_definition::NodeTemplate::Or => {
                    entry["evaluation_note"] = json!(
                        "Pure short-circuit logical OR: evaluates `lhs` first; when `lhs` is true, returns true without evaluating `rhs`."
                    );
                }
                blueprint_definition::NodeTemplate::NearlyEqual => {
                    entry["evaluation_note"] = json!(
                        "Pure float tolerance compare `|lhs - rhs| <= tolerance`. Optional `tolerance` defaults to 1e-4 when left unconnected."
                    );
                }
                blueprint_definition::NodeTemplate::Clamp => {
                    entry["evaluation_note"] = json!(
                        "Pure numeric clamp to `[min, max]` (handles swapped bounds safely). Optional `min`/`max` default to 0.0 / 1.0 when left unconnected."
                    );
                }
                blueprint_definition::NodeTemplate::GetVariable => {
                    entry["create_params"] = json!(["blueprint.variable"]);
                    entry["config_properties"] = json!(["blueprint.symbol"]);
                    entry["post_config_pins"] = json!([
                        {"port_key": "out", "label": "输出值", "direction": "output", "type": "<variable_type>"}
                    ]);
                    entry["evaluation_note"] = json!(
                        "Standalone Blueprint assets accept `blueprint.variable` on `blueprint.node_create` to bind in one step. UI-embedded Blueprints create the node first, then bind via `blueprint.property_set` with `blueprint.property_name=\"blueprint.symbol\"` (returns updated `pins` in `affected[]`). Pure node: re-evaluates lazily after each execution-flow step or SetVariable write. Use SetLocal/GetLocal frame locals to snapshot values before mutating variables."
                    );
                }
                blueprint_definition::NodeTemplate::SetVariable => {
                    entry["create_params"] = json!(["blueprint.variable"]);
                    entry["config_properties"] = json!(["blueprint.symbol"]);
                    entry["post_config_pins"] = json!([
                        {"port_key": "exec", "label": "执行", "direction": "input", "type": "flow"},
                        {"port_key": "value", "label": "值", "direction": "input", "type": "<variable_type>"},
                        {"port_key": "then", "label": "继续", "direction": "output", "type": "flow"},
                        {"port_key": "out", "label": "输出值", "direction": "output", "type": "<variable_type>"}
                    ]);
                    entry["evaluation_note"] = json!(
                        "Standalone Blueprint assets accept `blueprint.variable` on `blueprint.node_create` to bind in one step. UI-embedded Blueprints create the node first, then bind via `blueprint.property_set` with `blueprint.property_name=\"blueprint.symbol\"` (returns updated `pins` in `affected[]`)."
                    );
                }
                blueprint_definition::NodeTemplate::MathExpression => {
                    entry["config_properties"] = json!(["blueprint.math_expression"]);
                }
                blueprint_definition::NodeTemplate::GetLocal => {
                    entry["create_params"] = json!(["blueprint.variable"]);
                    entry["config_properties"] = json!(["blueprint.symbol"]);
                    entry["post_config_pins"] = json!([
                        {"port_key": "out", "label": "输出值", "direction": "output", "type": "<local_type>"}
                    ]);
                    entry["evaluation_note"] = json!(
                        "Frame-local register scoped to the current invocation; ideal for snapshotting pure inputs across sequential SetVariable steps. Standalone Blueprint assets accept `blueprint.variable` (full `blueprint.local` ref) on `blueprint.node_create`. UI-embedded Blueprints bind via `blueprint.property_set` with `blueprint.property_name=\"blueprint.symbol\"` (returns updated `pins` in `affected[]`)."
                    );
                }
                blueprint_definition::NodeTemplate::SetLocal => {
                    entry["create_params"] = json!(["blueprint.variable"]);
                    entry["config_properties"] = json!(["blueprint.symbol"]);
                    entry["post_config_pins"] = json!([
                        {"port_key": "exec", "label": "执行", "direction": "input", "type": "flow"},
                        {"port_key": "value", "label": "值", "direction": "input", "type": "<local_type>"},
                        {"port_key": "then", "label": "继续", "direction": "output", "type": "flow"},
                        {"port_key": "out", "label": "输出值", "direction": "output", "type": "<local_type>"}
                    ]);
                    entry["evaluation_note"] = json!(
                        "Frame-local register scoped to the current invocation; ideal for snapshotting pure inputs across sequential SetVariable steps. Standalone Blueprint assets accept `blueprint.variable` (full `blueprint.local` ref) on `blueprint.node_create`. UI-embedded Blueprints bind via `blueprint.property_set` with `blueprint.property_name=\"blueprint.symbol\"` (returns updated `pins` in `affected[]`)."
                    );
                }
                blueprint_definition::NodeTemplate::CallFunction
                | blueprint_definition::NodeTemplate::CallTask => {
                    entry["create_params"] = json!(["blueprint.interface"]);
                    entry["config_properties"] = json!(["blueprint.symbol"]);
                    entry["evaluation_note"] = json!(
                        "Standalone Blueprint assets accept `blueprint.interface` on `blueprint.node_create`. UI-embedded Blueprints bind via `blueprint.property_set` with `blueprint.property_name=\"blueprint.symbol\"`. Pin signatures mirror the referenced function/task ports and are returned in `created[].pins` / `affected[].pins`."
                    );
                }
                _ => {}
            }
            entry
        })
        .collect();
    json!({
        "schema_version": 1,
        "count": nodes.len(),
        "nodes": nodes,
    })
}

fn normalize_wire_type_fields(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(s)) = map.get_mut("wire_type") {
                let normalized = canonical_wire_type_name(s).to_owned();
                *s = normalized;
            }
            if let Some(Value::String(s)) = map.get_mut("reset_type") {
                let normalized = canonical_wire_type_name(s).to_owned();
                *s = normalized;
            }
            for v in map.values_mut() {
                normalize_wire_type_fields(v);
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize_wire_type_fields(item);
            }
        }
        _ => {}
    }
}

/// Check whether `prop_key` (`name`, `text`, `visible`, or `attribute.<key>`) is a formally
/// registered author property for `widget_tag` according to `cell_ui_eui::author_registry()`.
pub fn is_allowed_ui_widget_property(widget_tag: &str, prop_key: &str) -> bool {
    if matches!(prop_key, "name" | "text" | "visible") {
        return true;
    }
    if matches!(
        prop_key,
        "attribute.surface"
            | "attribute.effect"
            | "attribute.class"
            | "attribute.concentric-padding"
    ) {
        return true;
    }
    if widget_tag == "Label" && prop_key == "attribute.format" {
        return true;
    }
    if widget_tag == "MathFormula" && prop_key == "attribute.tex" {
        return true;
    }
    if !prop_key.starts_with("attribute.") {
        return false;
    }
    cell_ui_eui::with_author_registry(|registry| {
        let allowed = ui_editor::property_discovery::allowed_properties(registry, widget_tag);
        allowed["attributes"]
            .as_array()
            .is_some_and(|attrs| attrs.iter().any(|a| a["field"].as_str() == Some(prop_key)))
    })
}

fn unsupported_widget_guidance(
    tag: &str,
    child_policy: eui::WidgetChildPolicy,
    has_layout: bool,
) -> (&'static str, &'static str) {
    let reason = match tag {
        "SegmentedControl" | "TabView" | "Collapse" => "keyed_multiple_not_creatable_via_ui_widget",
        "Drawer" | "Tooltip" | "Badge" | "BadgeRibbon" | "Modal" => {
            "overlay_or_wrapper_not_creatable_via_ui_widget"
        }
        _ if child_policy == eui::WidgetChildPolicy::KeyedMultiple => {
            "keyed_multiple_not_creatable_via_ui_widget"
        }
        _ if !has_layout => "missing_slot_layout_descriptor",
        _ => "outside_ui_widget_kind_palette_contract",
    };
    let alternative = match tag {
        "SegmentedControl" => "Use `HBox` with `Button` or `ToggleButton` children and bind active state.",
        "TabView" => "Use `HBox` tab bar (`Button` items) + `VBox`/`Frame` content panels toggled via `visible`.",
        "Collapse" => "Use `VBox` with header `Button` + collapsible content `Frame`/`VBox` toggled via `visible`.",
        "Drawer" => "Use `AnchorPanel` or positioned `Frame` with `surface=\"floating_window\"` toggled via `visible`.",
        "Tooltip" => "Use `Label` hint text or declarative XML `<Tooltip>` wrapper.",
        "Badge" | "BadgeRibbon" => "Use `Tag` or styled `Label` inside an `HBox`/`AnchorPanel`.",
        "Modal" => "Use centered `AnchorPanel` / `Frame` overlay toggled via `visible`.",
        _ => "Use a supported container/leaf (`Frame`, `VBox`, `HBox`, `Button`, `Label`, `Tag`) or declarative XML authoring.",
    };
    (reason, alternative)
}

/// Metadata describing `eui1227` modern visual, motion, and typography capabilities
/// available via declarative attributes and `ui.apply_tree` / CSS authoring.
pub fn eui1227_capabilities_metadata() -> Value {
    json!({
        "surface": {
            "kind": "declarative_attribute_and_leaf_primitive",
            "attribute": "surface",
            "presets": ["none", "default", "card", "elevated", "floating_window", "glass", "soft"],
            "properties": ["radius", "fill", "stroke", "stroke-width", "opacity", "squircle", "frost"],
            "example": r#"<Frame surface="card; radius=12; squircle=0.6; fill=#1e2430" />"#,
            "notes": "Single-pass analytic SDF material layer rendered on the host node (no extra wrapper RT)."
        },
        "node_decorations_border_beam": {
            "kind": "node_decoration_modifier",
            "attribute": "effect",
            "syntax": "border-beam(<color_from>, <color_to>, <speed_rps>)",
            "example": r#"<Frame surface="card" effect="border-beam(#58a6ff, #bc8cff, 0.35)" />"#,
            "notes": "Preferred over legacy standalone <BorderBeam> widget; routed through Class C sparse BorderBeamOverlay batch."
        },
        "soft_ui_dual_shadow": {
            "kind": "node_decoration_effect",
            "attribute": "effect",
            "variants": ["soft-ui", "soft-ui-convex", "soft-ui-inset", "neumorphic-inset"],
            "inset_mode": {
                "convex": "soft-ui-convex / soft-ui (inset_mode = false)",
                "concave": "soft-ui-inset / neumorphic-inset (inset_mode = true)"
            },
            "example": r#"<Row surface="floating_window" effect="soft-ui-inset(0.9)" concentric-padding="8" />"#,
            "notes": "Maps to UiEffect::SoftUiDualShadow { intensity, inset_mode }."
        },
        "motion_spring": {
            "kind": "engine_motion_system",
            "types": ["MotionPreset", "MotionTheme", "SurfaceMotionPreset", "SpringParams", "SpringValue", "TransitionSpec"],
            "presets": ["Tool", "Expressive", "Reduced"],
            "notes": "Damped spring motion presets drive interactive Surface, Dropdown, and Switch animations while honoring reduced_motion."
        },
        "tabular_nums": {
            "kind": "typography_feature",
            "feature_tag": "tnum",
            "api": "TextLayoutOptions::default().with_tabular_nums(true)",
            "notes": "Used automatically by InputNumber and Slider numeric readouts to prevent horizontal jitter during live updates."
        }
    })
}

fn widget_authoring_note(tag: &str, single_child: bool) -> Option<&'static str> {
    if tag == "Label" {
        Some(
            "For numeric-bound Label widgets, explicitly set `attribute.format` (e.g. \"%.2f\") or provide decimal places in author text (e.g. \"1.00\") so runtime numeric updates preserve expected formatting.",
        )
    } else if tag == "MathFormula" {
        Some(
            "Set LaTeX formula source via the widget `text` property (and update dynamically via `HostCommand` `ui.set_text`); there is no `attribute.latex`.",
        )
    } else if single_child {
        Some(
            "Single-child container: use `ui.widget_replace_content` (or `ui.apply_tree` with 1 child) instead of appending multiple children.",
        )
    } else {
        None
    }
}

/// Compact index catalog served at `cell://catalog/ui-widgets` to minimize MCP token overhead.
/// Guarantees 0 false positives against `ui.widget_kind` by marking every widget `supported: true|false`.
pub fn ui_widgets_catalog_compact_value() -> Value {
    let registry = cell_ui_eui::author_registry();
    let creatable: std::collections::BTreeSet<String> =
        ui_editor::layout_document::author_widget_tags(&registry)
            .into_iter()
            .collect();
    let mut supported_count = 0usize;
    let mut unsupported_count = 0usize;
    let widgets: Vec<Value> = registry
        .descriptors()
        .into_iter()
        .map(|descriptor| {
            let allowed =
                ui_editor::property_discovery::allowed_properties(&registry, &descriptor.tag);
            let supported = creatable.contains(&descriptor.tag);
            if supported {
                supported_count += 1;
            } else {
                unsupported_count += 1;
            }
            let single_child = matches!(
                descriptor.child_policy,
                eui::WidgetChildPolicy::Single | eui::WidgetChildPolicy::OptionalSingle
            );
            let attribute_keys: Vec<String> = allowed["attributes"]
                .as_array()
                .map(|attrs| {
                    attrs
                        .iter()
                        .filter_map(|a| a["field"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let mut entry = json!({
                "widget": descriptor.tag,
                "supported": supported,
                "child_policy": format!("{:?}", descriptor.child_policy),
                "single_child": single_child,
                "attribute_keys": attribute_keys,
            });
            if !supported {
                let (reason, alternative) = unsupported_widget_guidance(
                    &descriptor.tag,
                    descriptor.child_policy,
                    registry.layout_descriptor(&descriptor.tag).is_some(),
                );
                entry["unsupported_reason"] = json!(reason);
                entry["alternative"] = json!(alternative);
            }
            if let Some(note) = widget_authoring_note(&descriptor.tag, single_child) {
                entry["authoring_note"] = json!(note);
            }
            entry
        })
        .collect();
    json!({
        "schema_version": 2,
        "mode": "index",
        "count": widgets.len(),
        "supported_count": supported_count,
        "unsupported_count": unsupported_count,
        "resources": {
            "index": "cell://catalog/ui-widgets",
            "full": "cell://catalog/ui-widgets/full",
            "per_widget": "cell://catalog/ui-widgets/<WidgetTag>"
        },
        "stylesheet_limits": {
            "disallowed_layout_properties": ["width", "min-width", "max-width", "height", "min-height", "max-height", "position", "left", "top", "right", "bottom"],
            "alternative": "Set layout sizes/constraints via `ui.layout_set` (`slot` / `stretch`) or widget attributes rather than CSS `stylesheet` rules."
        },
        "capabilities": eui1227_capabilities_metadata(),
        "widgets": widgets,
    })
}

/// Look up the full normalized schema for a single UI author widget by exact or case-insensitive tag.
pub fn ui_widget_detail_value(tag: &str) -> Option<Value> {
    let registry = cell_ui_eui::author_registry();
    let creatable: std::collections::BTreeSet<String> =
        ui_editor::layout_document::author_widget_tags(&registry)
            .into_iter()
            .collect();
    let descriptor = registry
        .descriptors()
        .into_iter()
        .find(|d| d.tag.eq_ignore_ascii_case(tag))?;
    let mut allowed =
        ui_editor::property_discovery::allowed_properties(&registry, &descriptor.tag);
    normalize_wire_type_fields(&mut allowed);
    let supported = creatable.contains(&descriptor.tag);
    let single_child = matches!(
        descriptor.child_policy,
        eui::WidgetChildPolicy::Single | eui::WidgetChildPolicy::OptionalSingle
    );
    let mut entry = json!({
        "schema_version": 2,
        "mode": "detail",
        "widget": descriptor.tag,
        "kind": "ui.widget",
        "builtin": descriptor.builtin,
        "supported": supported,
        "child_policy": format!("{:?}", descriptor.child_policy),
        "single_child": single_child,
        "author_fields": allowed["author_fields"],
        "attributes": allowed["attributes"],
    });
    if !supported {
        let (reason, alternative) = unsupported_widget_guidance(
            &descriptor.tag,
            descriptor.child_policy,
            registry.layout_descriptor(&descriptor.tag).is_some(),
        );
        entry["unsupported_reason"] = json!(reason);
        entry["alternative"] = json!(alternative);
    }
    if let Some(note) = widget_authoring_note(&descriptor.tag, single_child) {
        entry["authoring_note"] = json!(note);
    }
    Some(entry)
}

/// Auto-generated full catalog of all registered UI author widgets, child policies, and
/// `attribute.*` property contracts directly from `cell_ui_eui::author_registry()`
/// and `ui_editor::property_discovery::allowed_properties` (Single Source of Truth).
/// Shared `author_fields` are factored out once as `common_author_fields` to cut payload size.
pub fn ui_widgets_catalog_value() -> Value {
    let registry = cell_ui_eui::author_registry();
    let creatable: std::collections::BTreeSet<String> =
        ui_editor::layout_document::author_widget_tags(&registry)
            .into_iter()
            .collect();
    let mut common_author_fields: Option<Value> = None;
    let mut supported_count = 0usize;
    let mut unsupported_count = 0usize;
    let widgets: Vec<Value> = registry
        .descriptors()
        .into_iter()
        .map(|descriptor| {
            let mut allowed =
                ui_editor::property_discovery::allowed_properties(&registry, &descriptor.tag);
            normalize_wire_type_fields(&mut allowed);
            let supported = creatable.contains(&descriptor.tag);
            if supported {
                supported_count += 1;
            } else {
                unsupported_count += 1;
            }
            let child_policy = format!("{:?}", descriptor.child_policy);
            let single_child = matches!(
                descriptor.child_policy,
                eui::WidgetChildPolicy::Single | eui::WidgetChildPolicy::OptionalSingle
            );
            let mut entry = json!({
                "widget": descriptor.tag,
                "kind": "ui.widget",
                "builtin": descriptor.builtin,
                "supported": supported,
                "child_policy": child_policy,
                "single_child": single_child,
                "attributes": allowed["attributes"],
            });
            if let Some(ref common) = common_author_fields {
                if &allowed["author_fields"] != common {
                    entry["author_fields"] = allowed["author_fields"].clone();
                }
            } else {
                common_author_fields = Some(allowed["author_fields"].clone());
            }
            if !supported {
                let (reason, alternative) = unsupported_widget_guidance(
                    &descriptor.tag,
                    descriptor.child_policy,
                    registry.layout_descriptor(&descriptor.tag).is_some(),
                );
                entry["unsupported_reason"] = json!(reason);
                entry["alternative"] = json!(alternative);
            }
            if let Some(note) = widget_authoring_note(&descriptor.tag, single_child) {
                entry["authoring_note"] = json!(note);
            }
            entry
        })
        .collect();
    json!({
        "schema_version": 2,
        "mode": "full",
        "count": widgets.len(),
        "supported_count": supported_count,
        "unsupported_count": unsupported_count,
        "common_author_fields": common_author_fields.unwrap_or_else(|| json!([])),
        "stylesheet_limits": {
            "disallowed_layout_properties": ["width", "min-width", "max-width", "height", "min-height", "max-height", "position", "left", "top", "right", "bottom"],
            "alternative": "Set layout sizes/constraints via `ui.layout_set` (`slot` / `stretch`) or widget attributes rather than CSS `stylesheet` rules."
        },
        "capabilities": eui1227_capabilities_metadata(),
        "widgets": widgets,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_node_pins_for_template_resolves_static_and_format_text_and_skips_dynamic() {
        let add_pins = static_node_pins_for_template("add", 1).expect("add pins");
        assert_eq!(add_pins.len(), 3);
        assert_eq!(add_pins[0], ("a", "A", "input", "number"));
        assert_eq!(add_pins[1], ("b", "B", "input", "number"));
        assert_eq!(add_pins[2], ("result", "结果", "output", "number"));

        let fmt1 = static_node_pins_for_template("format_text", 1).expect("format_text 1");
        assert_eq!(fmt1.len(), 3);
        assert_eq!(fmt1[0].0, "format");
        assert_eq!(fmt1[1].0, "arg0");
        assert_eq!(fmt1[2].0, "out");

        let fmt3 = static_node_pins_for_template("format_text", 3).expect("format_text 3");
        assert_eq!(fmt3.len(), 5);
        assert_eq!(fmt3[3].0, "arg2");
        assert_eq!(fmt3[4].0, "out");

        assert!(static_node_pins_for_template("get_variable", 1).is_none());
        assert!(static_node_pins_for_template("math_expression", 1).is_none());
        assert!(static_node_pins_for_template("nonexistent_template", 1).is_none());
    }

    #[test]
    fn ui_widgets_catalog_aligns_with_widget_kind_and_compacts_index() {
        let index = ui_widgets_catalog_compact_value();
        let full = ui_widgets_catalog_value();
        let registry = cell_ui_eui::author_registry();
        let kind_values: std::collections::BTreeSet<String> =
            ui_editor::layout_document::author_widget_kind_values(&registry)
                .into_iter()
                .collect();

        let index_bytes = serde_json::to_vec(&index).unwrap().len();
        let full_bytes = serde_json::to_vec(&full).unwrap().len();
        assert!(
            index_bytes < full_bytes,
            "compact index ({index_bytes} B) should be smaller than full ({full_bytes} B)"
        );

        let widgets = index["widgets"].as_array().expect("widgets array");
        assert!(!widgets.is_empty());
        for w in widgets {
            let tag = w["widget"].as_str().expect("widget tag");
            let supported = w["supported"].as_bool().expect("supported bool");
            assert_eq!(
                supported,
                kind_values.contains(tag),
                "catalog supported flag must match ui.widget_kind for {tag}"
            );
            if !supported {
                assert!(w["unsupported_reason"].is_string());
                assert!(w["alternative"].is_string());
            }
        }

        // Verify eui1227 capabilities are documented
        let caps = &index["capabilities"];
        assert!(caps["surface"].is_object());
        assert!(caps["node_decorations_border_beam"].is_object());
        assert!(caps["soft_ui_dual_shadow"].is_object());
        assert!(caps["motion_spring"].is_object());
        assert!(caps["tabular_nums"].is_object());

        // Single-widget lookup returns full detail
        let label = ui_widget_detail_value("label").expect("case-insensitive lookup");
        assert_eq!(label["widget"], "Label");
        assert_eq!(label["supported"], true);
        assert!(label["attributes"].is_array());
        assert!(ui_widget_detail_value("NoSuchWidget").is_none());
    }
}
