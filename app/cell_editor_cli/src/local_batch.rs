//! Declarative UI tree builder (`ui.apply_tree`) and symbolic command batcher
//! (`command.batch`) for local v3 document projects.
//!
//! Both tools open `ProjectDocumentSession` once, chain project/document revisions
//! automatically, and execute every mutation through the formal `ProjectCommand`
//! and `SemanticActionRequest` pipeline.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cell_editor_host::automation::protocol::{MAX_RESULT_BYTES, encode_bounded};
use cell_editor_host::automation::{BridgeError, Reply};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectChange, ProjectCommand,
    ProjectCommandId, ProjectCommandResult, ProjectCommandStatus, ProjectDocumentBaseline,
    ProjectDocumentProjectHandle, ProjectDomainQuery, ProjectEntryRef, ProjectLocator,
    ProjectRevision, ProjectStoreError, ProjectStoreProvider,
};
use cell_semantics::{
    SEMANTIC_SCHEMA_VERSION, SemanticActionRequest, SemanticChange, SemanticIdentity, SemanticName,
    SemanticNode, SemanticPath, SemanticQuery, SemanticRef, SemanticRequestId, SemanticValue,
};
use db::AssetId;
use serde_json::{Map, Value, json};

const MAX_UI_TREE_NODES: usize = 256;
const MAX_UI_TREE_DEPTH: usize = 32;
const MAX_COMMAND_BATCH_STEPS: usize = 64;

#[derive(Debug)]
pub(crate) struct UiApplyTreeRequest {
    pub asset: AssetId,
    pub expected_revision: u64,
    pub parent: Option<Value>,
    pub replace_content: bool,
    pub stylesheet: Option<String>,
    pub tree: Option<UiTreeNode>,
    pub children: Option<Vec<UiTreeNode>>,
}

#[derive(Debug)]
pub(crate) struct UiTreeNode {
    pub id: Option<String>,
    pub widget: String,
    pub name: Option<String>,
    pub text: Option<String>,
    pub visible: Option<bool>,
    pub properties: BTreeMap<String, Value>,
    pub slot: Option<Value>,
    pub children: Vec<UiTreeNode>,
}

#[derive(Debug)]
pub(crate) struct CommandBatchRequest {
    pub expected_revision: u64,
    pub atomic: bool,
    pub steps: Vec<CommandBatchStep>,
}

#[derive(Debug)]
pub(crate) struct CommandBatchStep {
    pub id: Option<String>,
    pub command_id: Option<ProjectCommandId>,
    pub command: Value,
}

impl UiApplyTreeRequest {
    pub(crate) fn from_value(value: Value) -> Result<Self, BridgeError> {
        let mut obj = expect_object(value, "ui.apply_tree arguments")?;
        let asset_val = obj
            .remove("asset")
            .ok_or_else(|| invalid("`asset` is required"))?;
        let asset: AssetId = serde_json::from_value(asset_val)
            .map_err(|err| invalid(format!("invalid `asset`: {err}")))?;
        let expected_revision = obj
            .remove("expected_revision")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| invalid("`expected_revision` non-negative integer is required"))?;
        let parent = obj.remove("parent").filter(|v| !v.is_null());
        let replace_content = match obj.remove("replace_content") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => b,
            Some(_) => return Err(invalid("`replace_content` must be a boolean")),
        };
        let stylesheet = match obj.remove("stylesheet") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s),
            Some(_) => return Err(invalid("`stylesheet` must be a string")),
        };
        let tree = match obj.remove("tree") {
            None | Some(Value::Null) => None,
            Some(v) => Some(UiTreeNode::from_value(v)?),
        };
        let children = match obj.remove("children") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) => {
                let mut parsed = Vec::with_capacity(items.len());
                for item in items {
                    parsed.push(UiTreeNode::from_value(item)?);
                }
                Some(parsed)
            }
            Some(_) => return Err(invalid("`children` must be an array of UI nodes")),
        };
        reject_extra_fields(obj, "ui.apply_tree")?;
        Ok(Self {
            asset,
            expected_revision,
            parent,
            replace_content,
            stylesheet,
            tree,
            children,
        })
    }
}

impl UiTreeNode {
    fn from_value(value: Value) -> Result<Self, BridgeError> {
        let mut obj = expect_object(value, "UI tree node")?;
        let id = opt_string(&mut obj, "id")?;
        let widget = obj
            .remove("widget")
            .and_then(|v| match v {
                Value::String(s) => Some(s),
                _ => None,
            })
            .ok_or_else(|| invalid("UI tree node requires string `widget`"))?;
        let name = opt_string(&mut obj, "name")?;
        let text = opt_string(&mut obj, "text")?;
        let visible = match obj.remove("visible") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(b),
            Some(_) => return Err(invalid("UI tree node `visible` must be a boolean")),
        };
        let properties = match obj.remove("properties") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::Object(map)) => map.into_iter().collect(),
            Some(_) => return Err(invalid("UI tree node `properties` must be an object")),
        };
        let slot = obj.remove("slot").filter(|v| !v.is_null());
        let children = match obj.remove("children") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => {
                let mut parsed = Vec::with_capacity(items.len());
                for item in items {
                    parsed.push(Self::from_value(item)?);
                }
                parsed
            }
            Some(_) => return Err(invalid("UI tree node `children` must be an array")),
        };
        reject_extra_fields(obj, "UI tree node")?;
        Ok(Self {
            id,
            widget,
            name,
            text,
            visible,
            properties,
            slot,
            children,
        })
    }
}

impl CommandBatchRequest {
    pub(crate) fn from_value(value: Value) -> Result<Self, BridgeError> {
        let mut obj = expect_object(value, "command.batch arguments")?;
        let expected_revision = obj
            .remove("expected_revision")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| invalid("`expected_revision` non-negative integer is required"))?;
        let atomic = match obj.remove("atomic") {
            None | Some(Value::Null) => true,
            Some(Value::Bool(b)) => b,
            Some(_) => return Err(invalid("`atomic` must be a boolean")),
        };
        let steps_raw = match obj.remove("steps") {
            Some(Value::Array(items)) => items,
            _ => return Err(invalid("`steps` array is required")),
        };
        let mut steps = Vec::with_capacity(steps_raw.len());
        for item in steps_raw {
            let mut step_obj = expect_object(item, "command.batch step")?;
            let id = opt_string(&mut step_obj, "id")?;
            let command_id = match step_obj.remove("command_id") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    serde_json::from_value(v)
                        .map_err(|err| invalid(format!("invalid `command_id`: {err}")))?,
                ),
            };
            let command = step_obj
                .remove("command")
                .ok_or_else(|| invalid("command.batch step requires `command`"))?;
            reject_extra_fields(step_obj, "command.batch step")?;
            steps.push(CommandBatchStep {
                id,
                command_id,
                command,
            });
        }
        reject_extra_fields(obj, "command.batch")?;
        Ok(Self {
            expected_revision,
            atomic,
            steps,
        })
    }
}

fn expect_object(value: Value, context: &str) -> Result<Map<String, Value>, BridgeError> {
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(invalid(format!("{context} must be a JSON object"))),
    }
}

fn opt_string(obj: &mut Map<String, Value>, key: &str) -> Result<Option<String>, BridgeError> {
    match obj.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(invalid(format!("`{key}` must be a string"))),
    }
}

fn reject_extra_fields(obj: Map<String, Value>, context: &str) -> Result<(), BridgeError> {
    if let Some(field) = obj.keys().next() {
        return Err(invalid(format!("unknown field `{field}` in {context}")));
    }
    Ok(())
}

pub(crate) fn ui_apply_tree_input_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "asset": {
                "type": "string",
                "description": "Target {\"custom\": \"ui\"} AssetId (e.g. \"asset:<uuid>\")."
            },
            "expected_revision": {
                "type": "integer",
                "minimum": 0,
                "description": "Current project_revision from project.info or the previous write reply."
            },
            "parent": {
                "description": "Optional target container widget (SemanticRef object or widget UUID string). Defaults to the UI root widget."
            },
            "replace_content": {
                "type": "boolean",
                "default": false,
                "description": "If true, uses ui.widget_replace_content on parent (for single-child containers like Frame/ScrollBox). Requires exactly 1 top-level node."
            },
            "stylesheet": {
                "type": "string",
                "description": "Optional complete local CSS stylesheet applied via ui.stylesheet_set in the same session."
            },
            "tree": {
                "$ref": "#/$defs/UiTreeNode",
                "description": "Single root widget subtree to create under parent (mutually exclusive with children)."
            },
            "children": {
                "type": "array",
                "items": { "$ref": "#/$defs/UiTreeNode" },
                "minItems": 1,
                "maxItems": MAX_UI_TREE_NODES,
                "description": "Multiple sibling widget subtrees to create under parent (mutually exclusive with tree)."
            }
        },
        "required": ["asset", "expected_revision"],
        "additionalProperties": false,
        "$defs": {
            "UiTreeNode": {
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional unique local alias returned in the response aliases map (also used as default ui.name if name is omitted)."
                    },
                    "widget": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Widget kind (e.g. VBox, HBox, Frame, ScrollBox, Typography, Label, MathFormula, Slider, Plot, Button, Grid). Note: HBox, VBox, and Panel default to padding: 12.0 and spacing: 8.0."
                    },
                    "name": {
                        "type": "string",
                        "description": "Optional author name for the widget."
                    },
                    "text": {
                        "type": "string",
                        "description": "Shorthand to set the widget's text property."
                    },
                    "visible": {
                        "type": "boolean",
                        "description": "Shorthand to set the widget's visible property."
                    },
                    "properties": {
                        "type": "object",
                        "description": "Plain key-value map of widget properties (e.g. {\"attribute.min\": -3, \"attribute.max\": 3, \"attribute.latex\": \"y=x^2\"}). Numbers/booleans/strings are auto-converted to SemanticValue wire format; null resets attribute.*."
                    },
                    "slot": {
                        "type": "object",
                        "description": "Optional typed StoredSlot object passed as ui.slot."
                    },
                    "children": {
                        "type": "array",
                        "items": { "$ref": "#/$defs/UiTreeNode" },
                        "description": "Nested child widgets. Single-child containers like Frame automatically use ui.widget_replace_content when given 1 child."
                    }
                },
                "required": ["widget"],
                "additionalProperties": false
            }
        }
    })
}

pub(crate) fn command_batch_input_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "expected_revision": {
                "type": "integer",
                "minimum": 0,
                "description": "Current project_revision before executing step 0."
            },
            "atomic": {
                "type": "boolean",
                "default": true,
                "description": "When true (default), automatically rolls back earlier document steps via ProjectCommand::Undo if a later step fails."
            },
            "steps": {
                "type": "array",
                "minItems": 1,
                "maxItems": MAX_COMMAND_BATCH_STEPS,
                "description": "Ordered sequence of local project commands executed in one session with automatic project_revision and document_revision chaining.",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {
                            "type": "string",
                            "minLength": 1,
                            "description": "Optional unique step alias so later steps can reference its outputs via {\"$ref\": \"<id>\", \"$path\": \"/created_by_kind/blueprint.variable/0/ref\"} or string interpolation \"${<id>:/created_by_kind/blueprint.variable/0/id}\"."
                        },
                        "command_id": {
                            "type": "string",
                            "description": "Optional explicit projectcmd:<uuid>; auto-generated if omitted."
                        },
                        "command": {
                            "type": "object",
                            "description": "LocalDocumentProjectCommand payload (same shape as command.execute.command: create_asset, apply_semantic_action, save_all, etc.). For apply_semantic_action, request.request_id and request.expected_revision are auto-filled if omitted."
                        }
                    },
                    "required": ["command"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["expected_revision", "steps"],
        "additionalProperties": false
    })
}

/// Persistent writable `ProjectDocumentProjectHandle` cache owned by a long-lived
/// local MCP backend so in-memory `DocumentHistory` survives across `ui.apply_tree`,
/// `command.batch`, `history.undo`, and `history.redo` calls.
pub(crate) struct LocalWriteSessionCache {
    session: std::sync::Mutex<Option<ProjectDocumentProjectHandle>>,
}

impl LocalWriteSessionCache {
    pub(crate) fn new() -> Self {
        Self {
            session: std::sync::Mutex::new(None),
        }
    }

    /// Drops the cached writable handle before an external CLI command (such as
    /// `project.create`, `command.execute`, `project.save`, or `project.compact`)
    /// opens the store directly, preventing stale revisions or lock conflicts.
    pub(crate) fn invalidate(&self) {
        if let Ok(mut guard) = self.session.lock() {
            *guard = None;
        }
    }

    pub(crate) fn cached_session(&self) -> Option<ProjectDocumentProjectHandle> {
        self.session
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(std::sync::Arc::clone))
    }

    fn with_session<F, Fut>(&self, path: &Path, f: F) -> Reply
    where
        F: FnOnce(ProjectDocumentProjectHandle) -> Fut,
        Fut: std::future::Future<Output = Reply>,
    {
        let mut guard = self
            .session
            .lock()
            .map_err(|_| BridgeError::new("internal", "local write session lock poisoned"))?;
        let value = pollster::block_on(async {
            if guard.is_none() {
                let provider = DesktopProjectStoreProvider::new();
                cell_editor_host::session_api::configure_product_provider(&provider)
                    .map_err(document_store_error)?;
                let locator = ProjectLocator::DesktopPath(path.to_path_buf());
                let opened = provider
                    .open_document_project(locator, ProjectAccessMode::Writable)
                    .await
                    .map_err(document_store_error)?;
                *guard = Some(opened);
            }
            let session = std::sync::Arc::clone(guard.as_ref().expect("cached writable session"));
            f(session).await
        })?;
        encode_bounded(&value, MAX_RESULT_BYTES)?;
        Ok(value)
    }

    pub(crate) fn run_ui_apply_tree(&self, path: &Path, request: UiApplyTreeRequest) -> Reply {
        validate_ui_tree_request(&request)?;
        self.with_session(path, |session| execute_ui_apply_tree(session, request))
    }

    pub(crate) fn run_command_batch(&self, path: &Path, request: CommandBatchRequest) -> Reply {
        validate_command_batch_request(&request)?;
        let saved_clean = request
            .steps
            .iter()
            .any(|s| s.command.get("command").and_then(Value::as_str) == Some("save_all"));
        let mut reply = self.with_session(path, |session| execute_command_batch(session, request))?;
        if saved_clean && reply.get("dirty").and_then(Value::as_bool) == Some(false) {
            // Release the cached writable handle after SaveAll leaves no dirty state so
            // document storage maintenance can run compact_clean when segment count >= 16.
            self.invalidate();
            if let Some(hint) = storage_hint_for_path(path) {
                reply["storage_hint"] = json!(hint);
            }
        }
        Ok(reply)
    }

    pub(crate) fn run_local_history_step(
        &self,
        path: &Path,
        asset: AssetId,
        expected_revision: Option<u64>,
        redo: bool,
    ) -> Reply {
        self.with_session(path, |session| {
            execute_local_history_step(session, asset, expected_revision, redo)
        })
    }
}

#[allow(dead_code)]
pub(crate) fn run_ui_apply_tree(path: &Path, request: UiApplyTreeRequest) -> Reply {
    LocalWriteSessionCache::new().run_ui_apply_tree(path, request)
}

#[allow(dead_code)]
pub(crate) fn run_command_batch(path: &Path, request: CommandBatchRequest) -> Reply {
    LocalWriteSessionCache::new().run_command_batch(path, request)
}

fn validate_ui_tree_request(request: &UiApplyTreeRequest) -> Result<(), BridgeError> {
    if request.tree.is_some() && request.children.is_some() {
        return Err(invalid("specify either `tree` or `children`, not both"));
    }
    let top_nodes: &[UiTreeNode] = match (&request.tree, &request.children) {
        (Some(node), None) => std::slice::from_ref(node),
        (None, Some(nodes)) => {
            if nodes.is_empty() {
                return Err(invalid("`children` must not be empty"));
            }
            nodes.as_slice()
        }
        (None, None) => {
            if request.stylesheet.is_none() {
                return Err(invalid(
                    "at least one of `tree`, `children`, or `stylesheet` is required",
                ));
            }
            &[]
        }
        (Some(_), Some(_)) => unreachable!(),
    };
    if request.replace_content && top_nodes.len() != 1 {
        return Err(invalid(
            "`replace_content: true` requires exactly 1 top-level node",
        ));
    }
    let mut total = 0usize;
    let mut aliases = BTreeSet::new();
    for node in top_nodes {
        validate_ui_tree_node(node, 1, &mut total, &mut aliases)?;
    }
    Ok(())
}

fn validate_ui_tree_node(
    node: &UiTreeNode,
    depth: usize,
    total: &mut usize,
    aliases: &mut BTreeSet<String>,
) -> Result<(), BridgeError> {
    if depth > MAX_UI_TREE_DEPTH {
        return Err(invalid(format!(
            "UI tree exceeds maximum nesting depth ({MAX_UI_TREE_DEPTH})"
        )));
    }
    *total += 1;
    if *total > MAX_UI_TREE_NODES {
        return Err(invalid(format!(
            "UI tree exceeds maximum node count ({MAX_UI_TREE_NODES})"
        )));
    }
    if node.widget.trim().is_empty() {
        return Err(invalid("every UI tree node requires a non-empty `widget`"));
    }
    if let Some(id) = &node.id {
        if id.trim().is_empty() {
            return Err(invalid("node `id` alias must not be empty"));
        }
        if !aliases.insert(id.clone()) {
            return Err(invalid(format!("duplicate UI tree node alias `{id}`")));
        }
    }
    for (key, value) in &node.properties {
        let _ = property_value_to_semantic(key, value)?;
    }
    for child in &node.children {
        validate_ui_tree_node(child, depth + 1, total, aliases)?;
    }
    Ok(())
}

fn slot_value_to_semantic(value: &Value) -> Result<SemanticValue, BridgeError> {
    if let Some(obj) = value.as_object() {
        let is_tagged = obj
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(|k| {
                matches!(
                    k,
                    "null" | "boolean" | "integer" | "number" | "text" | "list" | "object" | "reference"
                )
            })
            && (obj.contains_key("value") || obj.get("kind").and_then(Value::as_str) == Some("null"));
        if is_tagged {
            return serde_json::from_value(value.clone())
                .map_err(|err| invalid(format!("invalid `slot` SemanticValue: {err}")));
        }
    }
    plain_json_to_semantic(value)
}

fn plain_json_to_semantic(value: &Value) -> Result<SemanticValue, BridgeError> {
    match value {
        Value::Null => Ok(SemanticValue::Null),
        Value::Bool(b) => Ok(SemanticValue::Bool(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(SemanticValue::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(SemanticValue::Number(f))
            } else {
                Err(invalid("unsupported JSON number in `slot`"))
            }
        }
        Value::String(s) => Ok(SemanticValue::Text(s.clone())),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(plain_json_to_semantic(item)?);
            }
            Ok(SemanticValue::List(out))
        }
        Value::Object(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(semantic_name(k)?, plain_json_to_semantic(v)?);
            }
            Ok(SemanticValue::Object(out))
        }
    }
}

fn property_value_to_semantic(key: &str, value: &Value) -> Result<SemanticValue, BridgeError> {
    if key.trim().is_empty() {
        return Err(invalid("property name must not be empty"));
    }
    // Allow explicit SemanticValue objects if the caller already wrapped them.
    if let Some(obj) = value.as_object() {
        if obj.contains_key("kind") {
            return serde_json::from_value(value.clone()).map_err(|err| {
                invalid(format!(
                    "invalid SemanticValue for property `{key}`: {err}"
                ))
            });
        }
    }
    if key == "visible" {
        return match value {
            Value::Bool(flag) => Ok(SemanticValue::Bool(*flag)),
            _ => Err(invalid("property `visible` requires a boolean value")),
        };
    }
    match value {
        Value::Null => Ok(SemanticValue::Null),
        Value::String(text) => Ok(SemanticValue::Text(text.clone())),
        Value::Number(num) => Ok(SemanticValue::Text(num.to_string())),
        Value::Bool(flag) => Ok(SemanticValue::Text(flag.to_string())),
        _ => Err(invalid(format!(
            "property `{key}` must be a string, number, boolean, null, or SemanticValue"
        ))),
    }
}

async fn execute_ui_apply_tree(
    session: ProjectDocumentProjectHandle,
    request: UiApplyTreeRequest,
) -> Reply {
    let mut project_rev = session.current_revision()?;
    if project_rev != ProjectRevision::new(request.expected_revision) {
        return Err(BridgeError::new(
            "revision_conflict",
            format!(
                "expected project revision {}, but current revision is {}",
                request.expected_revision,
                project_rev.value()
            ),
        ));
    }

    let doc = session.open_document(request.asset).await?;
    let mut baseline = doc.baseline;
    let root_ref = find_ui_root_ref(&session, baseline, request.asset).await?;
    let parent_ref = match &request.parent {
        Some(raw) => parse_widget_ref(request.asset, raw)?,
        None => root_ref.clone(),
    };

    let top_nodes: Vec<UiTreeNode> = match (request.tree, request.children) {
        (Some(node), None) => vec![node],
        (None, Some(nodes)) => nodes,
        (None, None) => Vec::new(),
        (Some(_), Some(_)) => unreachable!(),
    };

    let mut aliases = Map::new();
    let mut pending_edits: Vec<(SemanticRef, String, SemanticValue)> = Vec::new();
    let mut created_widgets = 0usize;
    let mut applied_steps = 0usize;

    // Iterative stack avoids async recursion boxing while preserving exact pre-order traversal.
    struct QueueItem {
        parent: SemanticRef,
        replace: bool,
        node: UiTreeNode,
    }
    let mut stack: Vec<QueueItem> = top_nodes
        .into_iter()
        .rev()
        .map(|node| QueueItem {
            parent: parent_ref.clone(),
            replace: request.replace_content,
            node,
        })
        .collect();

    async fn rollback_ui_tree(
        session: &ProjectDocumentProjectHandle,
        mut baseline: ProjectDocumentBaseline,
        steps: usize,
        project_rev: &mut ProjectRevision,
    ) -> String {
        if steps == 0 {
            return String::new();
        }
        let mut rolled_back = 0usize;
        for _ in 0..steps {
            match session
                .prepare_document_command(baseline, next_command_id(), ProjectCommand::Undo)
                .await
            {
                Ok(plan) => match session.apply_prepared_document_command(plan).await {
                    Ok(receipt) => {
                        *project_rev = receipt.result.revision;
                        baseline = receipt.baseline;
                        let _ = ack_step(session, receipt.result).await;
                        rolled_back += 1;
                    }
                    Err(_) => break,
                },
                Err(_) => break,
            }
        }
        format!(
            " (atomic rollback reverted {rolled_back}/{steps} step(s) to project_revision {})",
            project_rev.value()
        )
    }

    while let Some(item) = stack.pop() {
        let operation = if item.replace {
            "ui.widget_replace_content"
        } else {
            "ui.widget_create"
        };
        let mut args = BTreeMap::new();
        args.insert(
            semantic_name("ui.widget_kind")?,
            SemanticValue::Text(item.node.widget.clone()),
        );
        if let Some(name) = item.node.name.as_deref().or(item.node.id.as_deref()) {
            args.insert(
                semantic_name("ui.name")?,
                SemanticValue::Text(name.to_owned()),
            );
        }
        if !item.replace {
            if let Some(slot_val) = &item.node.slot {
                let slot_sv = slot_value_to_semantic(slot_val)?;
                args.insert(semantic_name("ui.slot")?, slot_sv);
            }
        }

        let (result, next_baseline) = match run_semantic_step(
            &session,
            request.asset,
            baseline,
            item.parent.clone(),
            operation,
            args,
        )
        .await
        {
            Ok(pair) => pair,
            Err(err) => {
                let note = rollback_ui_tree(&session, baseline, applied_steps, &mut project_rev).await;
                let label = item.node.id.as_deref().unwrap_or(&item.node.widget);
                return Err(BridgeError::new(
                    &err.code,
                    format!(
                        "ui.apply_tree failed creating `{label}` ({}) after {created_widgets} widget(s) at project_revision {}: {}{note}",
                        item.node.widget,
                        project_rev.value(),
                        err.message
                    ),
                ));
            }
        };
        project_rev = result.revision;
        baseline = next_baseline;

        let (created_ref, has_default_child) =
            extract_created_widget_ref(request.asset, &result, &item.parent)?;
        ack_step(&session, result).await?;
        created_widgets += 1;
        applied_steps += 1;

        if let Some(alias) = &item.node.id {
            aliases.insert(
                alias.clone(),
                json!({
                    "id": semantic_ref_id_string(&created_ref),
                    "ref": created_ref,
                }),
            );
        }

        if let Some(text) = &item.node.text {
            pending_edits.push((
                created_ref.clone(),
                "text".to_owned(),
                SemanticValue::Text(text.clone()),
            ));
        }
        if let Some(visible) = item.node.visible {
            pending_edits.push((
                created_ref.clone(),
                "visible".to_owned(),
                SemanticValue::Bool(visible),
            ));
        }
        for (prop_key, prop_val) in &item.node.properties {
            let sv = property_value_to_semantic(prop_key, prop_val)?;
            pending_edits.push((created_ref.clone(), prop_key.clone(), sv));
        }

        if !item.node.children.is_empty() {
            if has_default_child && item.node.children.len() > 1 {
                let label = item.node.id.as_deref().unwrap_or(&item.node.widget);
                return Err(invalid(format!(
                    "single-child container `{label}` ({}) received {} children; wrap multiple children in a VBox or HBox",
                    item.node.widget,
                    item.node.children.len()
                )));
            }
            let replace_child = has_default_child && item.node.children.len() == 1;
            for child in item.node.children.into_iter().rev() {
                stack.push(QueueItem {
                    parent: created_ref.clone(),
                    replace: replace_child,
                    node: child,
                });
            }
        }
    }

    // Flush all collected property edits in byte-budgeted chunks (<= 44 KiB JSON and <= 64 edits)
    // so large UI trees never exceed the 64 KiB ui.properties_set command payload budget.
    const MAX_PROPERTY_CHUNK_ITEMS: usize = 64;
    const MAX_PROPERTY_CHUNK_BYTES: usize = 44 * 1024;
    let mut applied_property_edits = 0usize;
    let mut idx = 0usize;
    while idx < pending_edits.len() {
        let mut edits_list = Vec::new();
        let mut chunk_bytes = 256usize;
        while idx < pending_edits.len() && edits_list.len() < MAX_PROPERTY_CHUNK_ITEMS {
            let (node_ref, prop_name, prop_val) = &pending_edits[idx];
            let mut entry = BTreeMap::new();
            entry.insert(
                semantic_name("ui.node")?,
                SemanticValue::Reference(Box::new(node_ref.clone())),
            );
            entry.insert(
                semantic_name("ui.property_name")?,
                SemanticValue::Text(prop_name.clone()),
            );
            entry.insert(semantic_name("ui.property_value")?, prop_val.clone());
            let entry_val = SemanticValue::Object(entry);
            let est_bytes = serde_json::to_vec(&entry_val).map(|v| v.len()).unwrap_or(512);
            if !edits_list.is_empty() && chunk_bytes + est_bytes > MAX_PROPERTY_CHUNK_BYTES {
                break;
            }
            chunk_bytes += est_bytes;
            edits_list.push(entry_val);
            idx += 1;
        }
        let chunk_len = edits_list.len();
        let mut args = BTreeMap::new();
        args.insert(semantic_name("ui.edits")?, SemanticValue::List(edits_list));
        let (result, next_baseline) = match run_semantic_step(
            &session,
            request.asset,
            baseline,
            root_ref.clone(),
            "ui.properties_set",
            args,
        )
        .await
        {
            Ok(pair) => pair,
            Err(err) => {
                let note = rollback_ui_tree(&session, baseline, applied_steps, &mut project_rev).await;
                return Err(BridgeError::new(
                    &err.code,
                    format!(
                        "ui.apply_tree failed applying property batch after {created_widgets} widget(s) at project_revision {}: {}{note}",
                        project_rev.value(),
                        err.message
                    ),
                ));
            }
        };
        project_rev = result.revision;
        baseline = next_baseline;
        ack_step(&session, result).await?;
        applied_property_edits += chunk_len;
        applied_steps += 1;
    }

    let mut stylesheet_applied = false;
    if let Some(css) = request.stylesheet {
        let mut args = BTreeMap::new();
        args.insert(semantic_name("ui.stylesheet")?, SemanticValue::Text(css));
        let (result, next_baseline) = match run_semantic_step(
            &session,
            request.asset,
            baseline,
            root_ref.clone(),
            "ui.stylesheet_set",
            args,
        )
        .await
        {
            Ok(pair) => pair,
            Err(err) => {
                let note = rollback_ui_tree(&session, baseline, applied_steps, &mut project_rev).await;
                return Err(BridgeError::new(
                    &err.code,
                    format!(
                        "ui.apply_tree failed applying stylesheet after {created_widgets} widget(s) at project_revision {}: {}{note}",
                        project_rev.value(),
                        err.message
                    ),
                ));
            }
        };
        project_rev = result.revision;
        baseline = next_baseline;
        ack_step(&session, result).await?;
        stylesheet_applied = true;
    }
    let state = session.state()?;
    Ok(json!({
        "project": session.manifest().project_id,
        "asset": request.asset,
        "project_revision": project_rev,
        "document_revision": baseline.document_revision(),
        "created_widgets": created_widgets,
        "applied_property_edits": applied_property_edits,
        "stylesheet_applied": stylesheet_applied,
        "aliases": aliases,
        "recovery_synced": state.recovery_synced,
        "saved_through": state.saved_through,
        "dirty": state.dirty,
    }))
}

async fn find_ui_root_ref(
    session: &ProjectDocumentProjectHandle,
    baseline: ProjectDocumentBaseline,
    asset: AssetId,
) -> Result<SemanticRef, BridgeError> {
    let query = ProjectDomainQuery {
        schema_version: SEMANTIC_SCHEMA_VERSION,
        asset,
        query: SemanticQuery {
            scope: None,
            kinds: BTreeSet::new(),
            include_descendants: true,
            cursor: None,
            limit: Some(16),
        },
    };
    let view = session.query_document(baseline, query).await?;
    view.snapshot
        .nodes
        .into_iter()
        .find(|n| n.reference.kind.as_str() == "ui.widget")
        .map(|n| n.reference)
        .ok_or_else(|| invalid("UI asset has no root ui.widget node"))
}

fn parse_widget_ref(asset: AssetId, raw: &Value) -> Result<SemanticRef, BridgeError> {
    if let Some(id_str) = raw.as_str() {
        let path_str = if id_str.starts_with("ui/widget/") {
            id_str.to_owned()
        } else if id_str.starts_with("uinode:") {
            format!("ui/widget/{id_str}")
        } else {
            format!("ui/widget/uinode:{id_str}")
        };
        let path = SemanticPath::new(path_str)
            .map_err(|err| invalid(format!("invalid widget id `{id_str}`: {err}")))?;
        return Ok(SemanticRef::document_path(
            semantic_name("ui.widget")?,
            asset.into_raw(),
            path,
        ));
    }
    serde_json::from_value(raw.clone())
        .map_err(|err| invalid(format!("invalid `parent` SemanticRef: {err}")))
}

struct CreatedUiAuthoringWidget {
    node_id: String,
    reference: SemanticRef,
    label: String,
    children: Vec<String>,
}

fn extract_ui_authoring_created_widgets(
    asset: AssetId,
    result: &ProjectCommandResult,
) -> Vec<CreatedUiAuthoringWidget> {
    let Ok(widget_kind) = semantic_name("ui.widget") else {
        return Vec::new();
    };
    let mut created = Vec::new();
    for change in &result.diff.changes {
        let ProjectChange::Semantic { diff, .. } = change else {
            continue;
        };
        for sem in &diff.changes {
            let SemanticChange::PropertyChanged {
                property,
                before: Some(SemanticValue::Text(before_raw)),
                after: Some(SemanticValue::Text(after_raw)),
                ..
            } = sem
            else {
                continue;
            };
            if property.as_str() != "ui.authoring_record" {
                continue;
            }
            let (Ok(before_json), Ok(after_json)) = (
                serde_json::from_str::<Value>(before_raw),
                serde_json::from_str::<Value>(after_raw),
            ) else {
                continue;
            };
            if before_json.pointer("/record/presence").and_then(Value::as_str) != Some("missing")
                || after_json.pointer("/record/presence").and_then(Value::as_str) != Some("present")
            {
                continue;
            }
            let Some(path) = after_json.get("path").and_then(Value::as_array) else {
                continue;
            };
            if path.len() != 2
                || path[0].get("kind").and_then(Value::as_str) != Some("key")
                || path[0].get("value").and_then(Value::as_str) != Some("nodes")
                || path[1].get("kind").and_then(Value::as_str) != Some("node")
            {
                continue;
            }
            let Some(node_id) = path[1].get("value").and_then(Value::as_str) else {
                continue;
            };
            let Ok(sem_path) = SemanticPath::new(format!("ui/widget/{node_id}")) else {
                continue;
            };
            let record_val = after_json.pointer("/record/value").unwrap_or(&Value::Null);
            let label = record_val
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| record_val.get("tag").and_then(Value::as_str))
                .unwrap_or(node_id)
                .to_owned();
            let children = record_val
                .get("children")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            item.as_str()
                                .or_else(|| item.get("id").and_then(Value::as_str))
                                .map(str::to_owned)
                        })
                        .collect()
                })
                .unwrap_or_default();
            created.push(CreatedUiAuthoringWidget {
                node_id: node_id.to_owned(),
                reference: SemanticRef::document_path(
                    widget_kind.clone(),
                    asset.into_raw(),
                    sem_path,
                ),
                label,
                children,
            });
        }
    }
    if created.len() > 1 {
        // Put top-level newly created widget(s) first (not listed as a child of another newly created widget).
        let child_ids: BTreeSet<String> = created
            .iter()
            .flat_map(|w| w.children.iter().cloned())
            .collect();
        created.sort_by_key(|w| child_ids.contains(&w.node_id));
    }
    created
}

fn extract_created_widget_ref(
    asset: AssetId,
    result: &ProjectCommandResult,
    parent_ref: &SemanticRef,
) -> Result<(SemanticRef, bool), BridgeError> {
    let mut added_widgets: Vec<&SemanticNode> = Vec::new();
    for change in &result.diff.changes {
        if let ProjectChange::Semantic { diff, .. } = change {
            for sem in &diff.changes {
                if let SemanticChange::NodeAdded { node } = sem {
                    if node.reference.kind.as_str() == "ui.widget" {
                        added_widgets.push(node.as_ref());
                    }
                }
            }
        }
    }
    if !added_widgets.is_empty() {
        let has_default_child = added_widgets.len() > 1;
        if added_widgets.len() == 1 {
            return Ok((added_widgets[0].reference.clone(), false));
        }
        let added_refs: BTreeSet<&SemanticRef> =
            added_widgets.iter().map(|n| &n.reference).collect();
        if let Some(direct) = added_widgets.iter().find(|n| {
            n.relations
                .iter()
                .any(|rel| &rel.target == parent_ref || &rel.source == parent_ref)
        }) {
            return Ok((direct.reference.clone(), has_default_child));
        }
        if let Some(top) = added_widgets.iter().find(|n| {
            !n.relations
                .iter()
                .any(|rel| rel.target != n.reference && added_refs.contains(&rel.target))
        }) {
            return Ok((top.reference.clone(), has_default_child));
        }
        return Ok((added_widgets[0].reference.clone(), has_default_child));
    }
    let authoring_widgets = extract_ui_authoring_created_widgets(asset, result);
    if let Some(first) = authoring_widgets.first() {
        let has_default_child = authoring_widgets.len() > 1;
        return Ok((first.reference.clone(), has_default_child));
    }
    Err(BridgeError::new(
        "internal",
        "ui.widget_create succeeded but returned no added ui.widget in diff",
    ))
}

async fn run_semantic_step(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) -> Result<(ProjectCommandResult, ProjectDocumentBaseline), BridgeError> {
    let cmd_id = next_command_id();
    let req_id = next_request_id();
    let request = SemanticActionRequest {
        request_id: req_id,
        target,
        operation: semantic_name(operation)?,
        arguments,
        expected_revision: Some(baseline.document_revision()),
        dry_run: false,
    };
    let command = ProjectCommand::ApplySemanticAction { asset, request };
    let plan = session
        .prepare_document_command(baseline, cmd_id, command)
        .await?;
    let receipt = session.apply_prepared_document_command(plan).await?;
    if !matches!(
        receipt.result.status,
        ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
    ) {
        return Err(BridgeError::new(
            "invalid_request",
            format!(
                "operation `{operation}` did not apply (status: {:?})",
                receipt.result.status
            ),
        ));
    }
    Ok((receipt.result, receipt.baseline))
}

fn validate_command_batch_request(request: &CommandBatchRequest) -> Result<(), BridgeError> {
    if request.steps.is_empty() || request.steps.len() > MAX_COMMAND_BATCH_STEPS {
        return Err(invalid(format!(
            "`steps` must contain between 1 and {MAX_COMMAND_BATCH_STEPS} entries"
        )));
    }
    let mut seen_ids = BTreeSet::new();
    for (idx, step) in request.steps.iter().enumerate() {
        if !step.command.is_object() {
            return Err(invalid(format!("step[{idx}].command must be a JSON object")));
        }
        validate_step_refs(&step.command, &seen_ids, idx)?;
        if let Some(id) = &step.id {
            if id.trim().is_empty() {
                return Err(invalid(format!("step[{idx}].id must not be empty")));
            }
            if !seen_ids.insert(id.clone()) {
                return Err(invalid(format!("duplicate step id `{id}`")));
            }
        }
    }
    Ok(())
}

fn validate_step_refs(
    value: &Value,
    available_ids: &BTreeSet<String>,
    step_idx: usize,
) -> Result<(), BridgeError> {
    match value {
        Value::Object(map) => {
            if let Some(ref_val) = map.get("$ref") {
                if map.len() > 2 || (map.len() == 2 && !map.contains_key("$path")) {
                    return Err(invalid(format!(
                        "step[{step_idx}] `$ref` object may only contain `$ref` and optional `$path`"
                    )));
                }
                let step_id = ref_val.as_str().ok_or_else(|| {
                    invalid(format!("step[{step_idx}] `$ref` must be a step id string"))
                })?;
                if !available_ids.contains(step_id) {
                    return Err(invalid(format!(
                        "step[{step_idx}] references unknown or not-yet-executed step `{step_id}`"
                    )));
                }
                if let Some(path) = map.get("$path") {
                    if !path.is_string() {
                        return Err(invalid(format!(
                            "step[{step_idx}] `$path` must be a JSON Pointer string"
                        )));
                    }
                }
                return Ok(());
            }
            for v in map.values() {
                validate_step_refs(v, available_ids, step_idx)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                validate_step_refs(item, available_ids, step_idx)?;
            }
        }
        Value::String(text) => {
            let mut rest = text.as_str();
            while let Some(start) = rest.find("${") {
                let after = &rest[start + 2..];
                let Some(end) = after.find('}') else {
                    break;
                };
                let expr = &after[..end];
                let Some((step_id, pointer)) = expr.split_once(':') else {
                    return Err(invalid(format!(
                        "step[{step_idx}] interpolation `${{{expr}}}` must use `${{step_id:/json/pointer}}`"
                    )));
                };
                if !available_ids.contains(step_id) {
                    return Err(invalid(format!(
                        "step[{step_idx}] interpolation references unknown or not-yet-executed step `{step_id}`"
                    )));
                }
                if !pointer.is_empty() && !pointer.starts_with('/') {
                    return Err(invalid(format!(
                        "step[{step_idx}] interpolation pointer `{pointer}` must start with `/`"
                    )));
                }
                rest = &after[end + 1..];
            }
        }
        _ => {}
    }
    Ok(())
}

fn resolve_step_value(
    value: &Value,
    outputs: &BTreeMap<String, Value>,
    step_idx: usize,
) -> Result<Value, BridgeError> {
    match value {
        Value::Object(map) => {
            if let Some(step_id) = map.get("$ref").and_then(Value::as_str) {
                let pointer = map.get("$path").and_then(Value::as_str).unwrap_or("");
                let target = outputs.get(step_id).ok_or_else(|| {
                    invalid(format!(
                        "step[{step_idx}] `$ref` step `{step_id}` has no recorded output"
                    ))
                })?;
                let resolved = if pointer.is_empty() {
                    target
                } else {
                    target.pointer(pointer).ok_or_else(|| {
                        invalid(format!(
                            "step[{step_idx}] `$ref` `{step_id}` has no value at pointer `{pointer}`"
                        ))
                    })?
                };
                return Ok(resolved.clone());
            }
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), resolve_step_value(v, outputs, step_idx)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_step_value(item, outputs, step_idx)?);
            }
            Ok(Value::Array(out))
        }
        Value::String(text) => {
            if !text.contains("${") {
                return Ok(Value::String(text.clone()));
            }
            let mut rendered = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some(start) = rest.find("${") {
                rendered.push_str(&rest[..start]);
                let after = &rest[start + 2..];
                let Some(end) = after.find('}') else {
                    rendered.push_str(&rest[start..]);
                    return Ok(Value::String(rendered));
                };
                let expr = &after[..end];
                let (step_id, pointer) = expr.split_once(':').ok_or_else(|| {
                    invalid(format!(
                        "step[{step_idx}] invalid interpolation `${{{expr}}}`"
                    ))
                })?;
                let target = outputs.get(step_id).ok_or_else(|| {
                    invalid(format!(
                        "step[{step_idx}] interpolation step `{step_id}` has no output"
                    ))
                })?;
                let found = if pointer.is_empty() {
                    target
                } else {
                    target.pointer(pointer).ok_or_else(|| {
                        invalid(format!(
                            "step[{step_idx}] interpolation `{step_id}:{pointer}` did not match any field"
                        ))
                    })?
                };
                match found {
                    Value::String(s) => rendered.push_str(s),
                    Value::Number(n) => rendered.push_str(&n.to_string()),
                    Value::Bool(b) => rendered.push_str(&b.to_string()),
                    _ => {
                        return Err(invalid(format!(
                            "step[{step_idx}] interpolation `{step_id}:{pointer}` resolved to non-scalar JSON; use {{\"$ref\": \"{step_id}\", \"$path\": \"{pointer}\"}} instead"
                        )));
                    }
                }
                rest = &after[end + 1..];
            }
            rendered.push_str(rest);
            Ok(Value::String(rendered))
        }
        other => Ok(other.clone()),
    }
}

fn value_contains_step_ref(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.get("$ref").and_then(Value::as_str).is_some()
                || map.values().any(value_contains_step_ref)
        }
        Value::Array(items) => items.iter().any(value_contains_step_ref),
        Value::String(s) => s.contains("${"),
        _ => false,
    }
}

fn preflight_step_refs(
    value: &Value,
    prior_ids: &BTreeSet<String>,
    step_label: &str,
) -> Result<(), BridgeError> {
    match value {
        Value::Object(map) => {
            if let Some(target_id) = map.get("$ref").and_then(Value::as_str) {
                if !prior_ids.contains(target_id) {
                    return Err(invalid(format!(
                        "step `{step_label}` preflight failed: `$ref` target `{target_id}` does not match any earlier step id"
                    )));
                }
                return Ok(());
            }
            for v in map.values() {
                preflight_step_refs(v, prior_ids, step_label)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                preflight_step_refs(item, prior_ids, step_label)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn prevalidate_command_batch_steps(steps: &[CommandBatchStep]) -> Result<(), BridgeError> {
    if steps.len() > MAX_COMMAND_BATCH_STEPS {
        return Err(invalid(format!(
            "command.batch exceeds maximum step count: got={}, max={MAX_COMMAND_BATCH_STEPS}",
            steps.len()
        )));
    }
    let mut prior_ids: BTreeSet<String> = BTreeSet::new();
    for (idx, step) in steps.iter().enumerate() {
        let step_label = step
            .id
            .clone()
            .unwrap_or_else(|| format!("step_{idx}"));
        let cmd_name = step
            .command
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                invalid(format!(
                    "step `{step_label}` preflight failed: `command` object must have a string `command` field"
                ))
            })?;
        if !matches!(
            cmd_name,
            "create_asset"
                | "create_folder"
                | "rename_entry"
                | "delete_entries"
                | "set_entrypoint"
                | "update_project_settings"
                | "save_all"
                | "apply_semantic_action"
        ) {
            return Err(invalid(format!(
                "step `{step_label}` preflight failed: unsupported or unknown local command `{cmd_name}`"
            )));
        }
        preflight_step_refs(&step.command, &prior_ids, &step_label)?;
        if !value_contains_step_ref(&step.command) {
            let mut probe = step.command.clone();
            if cmd_name == "apply_semantic_action" {
                if let Some(req_obj) = probe.get_mut("request").and_then(Value::as_object_mut) {
                    if !req_obj.contains_key("request_id") || req_obj["request_id"].is_null() {
                        req_obj.insert("request_id".into(), json!(next_request_id()));
                    }
                    if !req_obj.contains_key("expected_revision")
                        || req_obj["expected_revision"].is_null()
                    {
                        req_obj.insert("expected_revision".into(), json!(0));
                    }
                    if !req_obj.contains_key("dry_run") {
                        req_obj.insert("dry_run".into(), json!(false));
                    }
                }
            }
            let _: ProjectCommand = serde_json::from_value(probe).map_err(|err| {
                invalid(format!(
                    "step `{step_label}` preflight failed before execution: {err}"
                ))
            })?;
        }
        if let Some(id) = &step.id {
            prior_ids.insert(id.clone());
        }
    }
    Ok(())
}

async fn execute_command_batch(
    session: ProjectDocumentProjectHandle,
    request: CommandBatchRequest,
) -> Reply {
    prevalidate_command_batch_steps(&request.steps)?;
    let mut project_rev = session.current_revision()?;
    if project_rev != ProjectRevision::new(request.expected_revision) {
        return Err(BridgeError::new(
            "revision_conflict",
            format!(
                "expected project revision {}, but current revision is {}",
                request.expected_revision,
                project_rev.value()
            ),
        ));
    }

    let mut baselines: BTreeMap<AssetId, ProjectDocumentBaseline> = BTreeMap::new();
    let mut outputs: BTreeMap<String, Value> = BTreeMap::new();
    let mut step_summaries: Vec<Value> = Vec::with_capacity(request.steps.len());
    let mut applied_doc_steps: Vec<AssetId> = Vec::new();

    for (idx, step) in request.steps.into_iter().enumerate() {
        let step_label = step
            .id
            .clone()
            .unwrap_or_else(|| format!("step_{idx}"));
        let mut resolved_cmd = resolve_step_value(&step.command, &outputs, idx)?;

        // For apply_semantic_action, auto-fill request_id and expected_revision if omitted.
        let mut semantic_asset: Option<AssetId> = None;
        if resolved_cmd.get("command").and_then(Value::as_str) == Some("apply_semantic_action") {
            let asset_val = resolved_cmd
                .get("asset")
                .cloned()
                .ok_or_else(|| invalid(format!("step `{step_label}` missing `asset`")))?;
            let asset: AssetId = serde_json::from_value(asset_val).map_err(|err| {
                invalid(format!("step `{step_label}` invalid `asset`: {err}"))
            })?;
            semantic_asset = Some(asset);
            let baseline = if let Some(b) = baselines.get(&asset).copied() {
                b
            } else {
                let doc = session.open_document(asset).await?;
                baselines.insert(asset, doc.baseline);
                doc.baseline
            };
            if let Some(req_obj) = resolved_cmd
                .get_mut("request")
                .and_then(Value::as_object_mut)
            {
                if !req_obj.contains_key("request_id") || req_obj["request_id"].is_null() {
                    req_obj.insert("request_id".into(), json!(next_request_id()));
                }
                if !req_obj.contains_key("expected_revision")
                    || req_obj["expected_revision"].is_null()
                {
                    req_obj.insert(
                        "expected_revision".into(),
                        json!(baseline.document_revision()),
                    );
                }
                if !req_obj.contains_key("dry_run") {
                    req_obj.insert("dry_run".into(), json!(false));
                }
            }
        }

        let command: ProjectCommand = serde_json::from_value(resolved_cmd).map_err(|err| {
            invalid(format!(
                "step `{step_label}` failed after {idx} completed step(s) at project_revision {}: {err}",
                project_rev.value()
            ))
        })?;
        if !matches!(
            command,
            ProjectCommand::CreateAsset { .. }
                | ProjectCommand::CreateFolder { .. }
                | ProjectCommand::RenameEntry { .. }
                | ProjectCommand::DeleteEntries { .. }
                | ProjectCommand::SetEntrypoint { .. }
                | ProjectCommand::UpdateProjectSettings { .. }
                | ProjectCommand::SaveAll
                | ProjectCommand::ApplySemanticAction { .. }
        ) {
            return Err(BridgeError::unsupported(format!(
                "step `{step_label}` uses a command unavailable in local document projects"
            )));
        }

        let def_id_hint = match &command {
            ProjectCommand::ApplySemanticAction { request, .. } => {
                extract_def_id_from_ref(&request.target)
            }
            _ => None,
        };
        let cmd_id = step.command_id.unwrap_or_else(next_command_id);
        let exec_res: Result<(ProjectCommandResult, Option<ProjectDocumentBaseline>), BridgeError> =
            if let ProjectCommand::ApplySemanticAction { asset, .. } = &command {
                let asset = *asset;
                let baseline = match baselines.get(&asset).copied() {
                    Some(b) => b,
                    None => session.open_document(asset).await?.baseline,
                };
                match session
                    .prepare_document_command(baseline, cmd_id, command)
                    .await
                {
                    Ok(plan) => match session.apply_prepared_document_command(plan).await {
                        Ok(receipt) => Ok((receipt.result, Some(receipt.baseline))),
                        Err(err) => Err(err.into()),
                    },
                    Err(err) => Err(err.into()),
                }
            } else {
                match session
                    .execute_project_command(project_rev, cmd_id, command)
                    .await
                {
                    Ok(res) => Ok((res, None)),
                    Err(err) => Err(err.into()),
                }
            };

        let (result, next_baseline) = match exec_res {
            Ok(ok) => ok,
            Err(err) => {
                let mut rollback_note = String::new();
                if request.atomic && !applied_doc_steps.is_empty() {
                    let mut rolled_back = 0usize;
                    for undo_asset in applied_doc_steps.into_iter().rev() {
                        let Some(cur_baseline) = baselines.get(&undo_asset).copied() else {
                            break;
                        };
                        match session
                            .prepare_document_command(
                                cur_baseline,
                                next_command_id(),
                                ProjectCommand::Undo,
                            )
                            .await
                        {
                            Ok(plan) => match session.apply_prepared_document_command(plan).await {
                                Ok(receipt) => {
                                    project_rev = receipt.result.revision;
                                    baselines.insert(undo_asset, receipt.baseline);
                                    let _ = ack_step(&session, receipt.result).await;
                                    rolled_back += 1;
                                }
                                Err(_) => break,
                            },
                            Err(_) => break,
                        }
                    }
                    rollback_note = format!(
                        " (atomic rollback reverted {rolled_back} document step(s) to project_revision {})",
                        project_rev.value()
                    );
                }
                return Err(BridgeError::new(
                    &err.code,
                    format!(
                        "command.batch step `{step_label}` (index {idx}) failed after {idx} completed step(s) at project_revision {}: {}{rollback_note}",
                        project_rev.value(),
                        err.message
                    ),
                ));
            }
        };

        project_rev = result.revision;
        if let (Some(asset), Some(b)) = (semantic_asset, next_baseline) {
            baselines.insert(asset, b);
            applied_doc_steps.push(asset);
        }
        let mut summary = build_step_output(
            &step_label,
            &result,
            semantic_asset,
            next_baseline,
            def_id_hint.as_deref(),
        );
        if let (Some(asset), Some(b)) = (semantic_asset, next_baseline) {
            enrich_created_blueprint_members(
                &session,
                asset,
                b,
                &result,
                def_id_hint.as_deref(),
                &mut summary,
            )
            .await;
        }
        ack_step(&session, result).await?;
        if let Some(id) = step.id {
            outputs.insert(id, summary.clone());
        }
        step_summaries.push(summary);
    }
    let state = session.state()?;
    Ok(json!({
        "project": session.manifest().project_id,
        "project_revision": project_rev,
        "completed_steps": step_summaries.len(),
        "steps": step_summaries,
        "outputs": outputs,
        "recovery_synced": state.recovery_synced,
        "saved_through": state.saved_through,
        "dirty": state.dirty,
    }))
}

fn build_step_output(
    step_label: &str,
    result: &ProjectCommandResult,
    semantic_asset: Option<AssetId>,
    baseline: Option<ProjectDocumentBaseline>,
    def_id_hint: Option<&str>,
) -> Value {
    let mut created = Vec::new();
    let mut created_by_kind: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut created_asset: Option<AssetId> = None;

    for change in &result.diff.changes {
        match change {
            ProjectChange::EntryCreated { entry } => {
                if let ProjectEntryRef::Asset { id } = entry.key {
                    created_asset = Some(id);
                }
            }
            ProjectChange::Semantic { diff, .. } => {
                for sem in &diff.changes {
                    if let SemanticChange::NodeAdded { node } = sem {
                        let kind = node.reference.kind.as_str().to_owned();
                        let entry = json!({
                            "kind": kind,
                            "id": semantic_ref_id_string(&node.reference),
                            "ref": node.reference,
                            "label": node.label,
                        });
                        created_by_kind
                            .entry(kind)
                            .or_default()
                            .push(entry.clone());
                        created.push(entry);
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(asset) = semantic_asset {
        if !created_by_kind.contains_key("ui.widget") {
            for widget in extract_ui_authoring_created_widgets(asset, result) {
                let entry = json!({
                    "kind": "ui.widget",
                    "id": widget.node_id,
                    "ref": widget.reference,
                    "label": widget.label,
                });
                created_by_kind
                    .entry("ui.widget".to_owned())
                    .or_default()
                    .push(entry.clone());
                created.push(entry);
            }
        }
        let existing_ids: BTreeSet<String> = created
            .iter()
            .filter_map(|e| e.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect();
        for member in extract_blueprint_authoring_created_members(asset, result, def_id_hint) {
            if existing_ids.contains(&member.id) {
                continue;
            }
            let entry = json!({
                "kind": member.kind,
                "id": member.id,
                "ref": member.reference,
                "label": member.label,
            });
            created_by_kind
                .entry(member.kind.clone())
                .or_default()
                .push(entry.clone());
            created.push(entry);
        }
    }

    let mut obj = Map::new();
    obj.insert("id".into(), json!(step_label));
    obj.insert("status".into(), json!(result.status));
    obj.insert("project_revision".into(), json!(result.revision));
    if let Some(asset) = semantic_asset.or(created_asset) {
        obj.insert("asset".into(), json!(asset));
    }
    if let Some(asset_id) = created_asset {
        obj.insert("created_asset".into(), json!(asset_id));
    }
    if let Some(b) = baseline {
        obj.insert("document_revision".into(), json!(b.document_revision()));
    }
    obj.insert("created".into(), Value::Array(created));
    obj.insert("created_by_kind".into(), json!(created_by_kind));
    Value::Object(obj)
}

async fn ack_step(
    session: &ProjectDocumentProjectHandle,
    result: ProjectCommandResult,
) -> Result<(), BridgeError> {
    if result.status == ProjectCommandStatus::AcceptedInSession {
        session.flush_document_recovery().await?;
    }
    if matches!(
        result.status,
        ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
    ) {
        session.acknowledge_observed_command_result(result).await?;
    }
    Ok(())
}

fn semantic_ref_id_string(reference: &SemanticRef) -> String {
    match &reference.identity {
        SemanticIdentity::Persistent { id } => id.to_string(),
        SemanticIdentity::Runtime { session, local } => format!("{session}/{local}"),
        SemanticIdentity::DocumentPath { document, path } => {
            format!("{document}/{}", path.as_str())
        }
    }
}

fn semantic_name(raw: &str) -> Result<SemanticName, BridgeError> {
    raw.parse()
        .map_err(|err| invalid(format!("invalid semantic name `{raw}`: {err}")))
}

pub(crate) fn next_command_id() -> ProjectCommandId {
    format!("projectcmd:{}", uuid::Uuid::new_v4())
        .parse()
        .expect("valid uuid command id")
}

fn next_request_id() -> SemanticRequestId {
    format!("semreq:{}", uuid::Uuid::new_v4())
        .parse()
        .expect("valid uuid request id")
}

fn invalid(message: impl Into<String>) -> BridgeError {
    BridgeError::new("invalid_request", message)
}

pub(crate) fn storage_hint_for_path(path: &Path) -> Option<String> {
    let seg_dir = path.join("document-storage").join("segments");
    let entries = std::fs::read_dir(seg_dir).ok()?;
    let mut count = 0usize;
    for entry in entries {
        if let Ok(entry) = entry {
            if entry.path().extension().and_then(|e| e.to_str()) == Some("dat") {
                count += 1;
                if count > 200 {
                    return Some(
                        "More than 200 document-storage segment files detected; call project.compact to reclaim disk space."
                            .into(),
                    );
                }
            }
        }
    }
    None
}

fn document_store_error(error: ProjectStoreError) -> BridgeError {
    match error {
        ProjectStoreError::OutcomeUnknown(_) => BridgeError::new("unknown", error.to_string()),
        ProjectStoreError::PublishedNeedsOpen { .. } => {
            BridgeError::new("recovery_required", error.to_string())
        }
        _ => crate::local::store_error(error),
    }
}

struct CreatedBlueprintMember {
    kind: String,
    id: String,
    reference: SemanticRef,
    label: String,
}

fn extract_def_id_from_ref(reference: &SemanticRef) -> Option<String> {
    let SemanticIdentity::DocumentPath { path, .. } = &reference.identity else {
        return None;
    };
    path.as_str()
        .split('/')
        .find(|seg| seg.starts_with("bpdef:"))
        .map(str::to_owned)
}

struct RawUiEmbeddedBlueprintMember {
    sem_kind: &'static str,
    member_kind: &'static str,
    graph_id: Option<String>,
    member_id: String,
    label: String,
}

fn collect_raw_ui_embedded_blueprint_members(
    result: &ProjectCommandResult,
) -> Vec<(Option<String>, RawUiEmbeddedBlueprintMember)> {
    let mut out = Vec::new();
    for change in &result.diff.changes {
        let ProjectChange::Semantic { diff, .. } = change else {
            continue;
        };
        for sem in &diff.changes {
            let SemanticChange::PropertyChanged {
                property,
                before: Some(SemanticValue::Text(before_raw)),
                after: Some(SemanticValue::Text(after_raw)),
                ..
            } = sem
            else {
                continue;
            };
            if property.as_str() != "ui.authoring_record" {
                continue;
            }
            let (Ok(before_json), Ok(after_json)) = (
                serde_json::from_str::<Value>(before_raw),
                serde_json::from_str::<Value>(after_raw),
            ) else {
                continue;
            };
            if before_json.pointer("/record/presence").and_then(Value::as_str) != Some("missing")
                || after_json.pointer("/record/presence").and_then(Value::as_str) != Some("present")
            {
                continue;
            }
            let Some(path) = after_json.get("path").and_then(Value::as_array) else {
                continue;
            };
            if path.first().and_then(|s| s.get("value")).and_then(Value::as_str)
                != Some("attachment")
            {
                continue;
            }
            let record_val = after_json.pointer("/record/value").unwrap_or(&Value::Null);
            let value_obj = record_val.get("value").unwrap_or(record_val);
            let path_def_id = path
                .iter()
                .filter_map(|s| s.get("value").and_then(Value::as_str))
                .find(|v| v.starts_with("bpdef:"))
                .map(str::to_owned);
            let Some(member_key) = path.last().and_then(|s| s.get("value")) else {
                continue;
            };
            let Some(member_map) = member_key.as_object() else {
                continue;
            };
            let Some((raw_kind, raw_id)) = member_map.iter().next() else {
                continue;
            };
            let parsed = match raw_kind.as_str() {
                "variable" => raw_id.as_str().map(|id| RawUiEmbeddedBlueprintMember {
                    sem_kind: "blueprint.variable",
                    member_kind: "variables",
                    graph_id: None,
                    member_id: id.to_owned(),
                    label: value_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .to_owned(),
                }),
                "event" => raw_id.as_str().map(|id| RawUiEmbeddedBlueprintMember {
                    sem_kind: "blueprint.event",
                    member_kind: "events",
                    graph_id: None,
                    member_id: id.to_owned(),
                    label: value_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .to_owned(),
                }),
                "handler" => raw_id.as_str().map(|id| RawUiEmbeddedBlueprintMember {
                    sem_kind: "blueprint.handler",
                    member_kind: "handlers",
                    graph_id: None,
                    member_id: id.to_owned(),
                    label: value_obj
                        .get("host_event")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .to_owned(),
                }),
                "binding" => raw_id.as_str().map(|id| RawUiEmbeddedBlueprintMember {
                    sem_kind: "blueprint.binding",
                    member_kind: "bindings",
                    graph_id: None,
                    member_id: id.to_owned(),
                    label: value_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .to_owned(),
                }),
                "export" | "interface" => {
                    raw_id.as_str().map(|id| RawUiEmbeddedBlueprintMember {
                        sem_kind: "blueprint.interface",
                        member_kind: "interfaces",
                        graph_id: None,
                        member_id: id.to_owned(),
                        label: value_obj
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or(id)
                            .to_owned(),
                    })
                }
                "graph" => raw_id.as_str().map(|id| RawUiEmbeddedBlueprintMember {
                    sem_kind: "blueprint.graph",
                    member_kind: "graphs",
                    graph_id: None,
                    member_id: id.to_owned(),
                    label: value_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .to_owned(),
                }),
                "node" => raw_id.as_array().and_then(|arr| {
                    let graph_id = arr.first()?.as_str()?;
                    let node_id = arr.get(1)?.as_str()?;
                    let label = value_obj
                        .get("title")
                        .or_else(|| value_obj.get("template"))
                        .and_then(Value::as_str)
                        .unwrap_or(node_id)
                        .to_owned();
                    Some(RawUiEmbeddedBlueprintMember {
                        sem_kind: "blueprint.node",
                        member_kind: "nodes",
                        graph_id: Some(graph_id.to_owned()),
                        member_id: node_id.to_owned(),
                        label,
                    })
                }),
                _ => None,
            };
            if let Some(member) = parsed {
                out.push((path_def_id, member));
            }
        }
    }
    out
}

fn extract_blueprint_authoring_created_members(
    asset: AssetId,
    result: &ProjectCommandResult,
    def_id_hint: Option<&str>,
) -> Vec<CreatedBlueprintMember> {
    let mut out = Vec::new();
    let doc_id = asset.into_raw();
    for (path_def_id, member) in collect_raw_ui_embedded_blueprint_members(result) {
        let Some(def_id) = path_def_id.as_deref().or(def_id_hint) else {
            continue;
        };
        let sem_path = if let Some(graph_id) = member.graph_id.as_deref() {
            format!(
                "behavior/{def_id}/graphs/{graph_id}/nodes/{}",
                member.member_id
            )
        } else {
            format!("behavior/{def_id}/{}/{}", member.member_kind, member.member_id)
        };
        let (Ok(kind_name), Ok(parsed_path)) =
            (SemanticName::new(member.sem_kind), SemanticPath::new(sem_path))
        else {
            continue;
        };
        let reference = SemanticRef::document_path(kind_name, doc_id, parsed_path);
        let id = semantic_ref_id_string(&reference);
        out.push(CreatedBlueprintMember {
            kind: member.sem_kind.to_owned(),
            id,
            reference,
            label: member.label,
        });
    }
    out
}

fn semantic_prop_text<'a>(node: &'a SemanticNode, key: &str) -> Option<&'a str> {
    node.properties.iter().find_map(|(name, prop)| {
        if name.as_str() == key {
            match &prop.value {
                SemanticValue::Text(s) => Some(s.as_str()),
                _ => None,
            }
        } else {
            None
        }
    })
}

async fn enrich_created_blueprint_members(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    result: &ProjectCommandResult,
    def_id_hint: Option<&str>,
    summary: &mut Value,
) {
    let raw_members = collect_raw_ui_embedded_blueprint_members(result);
    let need_def_lookup = raw_members
        .iter()
        .any(|(path_def_id, _)| path_def_id.is_none() && def_id_hint.is_none());

    let resolved_def_id = if need_def_lookup {
        let Ok(def_kind) = semantic_name("blueprint.definition") else {
            return;
        };
        let mut kinds = BTreeSet::new();
        kinds.insert(def_kind);
        let query = ProjectDomainQuery {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            asset,
            query: SemanticQuery {
                scope: None,
                kinds,
                include_descendants: true,
                cursor: None,
                limit: Some(4),
            },
        };
        session
            .query_document(baseline, query)
            .await
            .ok()
            .and_then(|view| {
                view.snapshot
                    .nodes
                    .iter()
                    .find_map(|node| extract_def_id_from_ref(&node.reference))
            })
    } else {
        None
    };

    if need_def_lookup {
        if let Some(def_id) = resolved_def_id.as_deref() {
            let doc_id = asset.into_raw();
            let existing_ids: BTreeSet<String> = summary
                .get("created")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| e.get("id").and_then(Value::as_str).map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let mut existing = existing_ids;
            for (path_def_id, member) in raw_members {
                let effective_def_id = path_def_id
                    .as_deref()
                    .or(def_id_hint)
                    .unwrap_or(def_id);
                let sem_path = if let Some(graph_id) = member.graph_id.as_deref() {
                    format!(
                        "behavior/{effective_def_id}/graphs/{graph_id}/nodes/{}",
                        member.member_id
                    )
                } else {
                    format!(
                        "behavior/{effective_def_id}/{}/{}",
                        member.member_kind, member.member_id
                    )
                };
                let (Ok(kind_name), Ok(parsed_path)) =
                    (SemanticName::new(member.sem_kind), SemanticPath::new(sem_path))
                else {
                    continue;
                };
                let reference = SemanticRef::document_path(kind_name, doc_id, parsed_path);
                let id = semantic_ref_id_string(&reference);
                if !existing.insert(id.clone()) {
                    continue;
                }
                let entry = json!({
                    "kind": member.sem_kind,
                    "id": id,
                    "ref": reference,
                    "label": member.label,
                });
                if let Some(arr) = summary.get_mut("created").and_then(Value::as_array_mut) {
                    arr.push(entry.clone());
                }
                if let Some(map) = summary
                    .get_mut("created_by_kind")
                    .and_then(Value::as_object_mut)
                {
                    map.entry(member.sem_kind.to_owned())
                        .or_insert_with(|| Value::Array(Vec::new()))
                        .as_array_mut()
                        .map(|arr| arr.push(entry));
                }
            }
        }
    }

    // Attach pins (ref, id, label, direction, port_key, type) for created blueprint.node entries.
    let node_refs: Vec<SemanticRef> = summary
        .get("created_by_kind")
        .and_then(|m| m.get("blueprint.node"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.get("ref").cloned())
                .filter_map(|v| serde_json::from_value::<SemanticRef>(v).ok())
                .collect()
        })
        .unwrap_or_default();
    if node_refs.is_empty() || node_refs.len() > 64 {
        return;
    }
    let Ok(pin_kind) = semantic_name("blueprint.pin") else {
        return;
    };
    let mut pins_by_node: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for node_ref in node_refs {
        let mut kinds = BTreeSet::new();
        kinds.insert(pin_kind.clone());
        let query = ProjectDomainQuery {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            asset,
            query: SemanticQuery {
                scope: Some(node_ref.clone()),
                kinds,
                include_descendants: false,
                cursor: None,
                limit: Some(64),
            },
        };
        let Ok(view) = session.query_document(baseline, query).await else {
            continue;
        };
        let mut pins: Vec<Value> = view
            .snapshot
            .nodes
            .iter()
            .filter(|n| n.reference.kind.as_str() == "blueprint.pin")
            .map(|pin| {
                let mut obj = Map::new();
                obj.insert("id".into(), json!(semantic_ref_id_string(&pin.reference)));
                obj.insert("ref".into(), json!(pin.reference));
                obj.insert("label".into(), json!(pin.label));
                if let Some(dir) = semantic_prop_text(pin, "blueprint.port_direction") {
                    obj.insert("direction".into(), json!(dir));
                }
                if let Some(key) = semantic_prop_text(pin, "blueprint.port_key") {
                    obj.insert("port_key".into(), json!(key));
                }
                if let Some(ty) = semantic_prop_text(pin, "blueprint.port_type") {
                    obj.insert("type".into(), json!(ty));
                }
                Value::Object(obj)
            })
            .collect();
        // Sort pins deterministically by (direction, port_key) so inputs/outputs are readable.
        pins.sort_by(|a, b| {
            let ka = (
                a.get("direction").and_then(Value::as_str).unwrap_or(""),
                a.get("port_key").and_then(Value::as_str).unwrap_or(""),
            );
            let kb = (
                b.get("direction").and_then(Value::as_str).unwrap_or(""),
                b.get("port_key").and_then(Value::as_str).unwrap_or(""),
            );
            ka.cmp(&kb)
        });
        if !pins.is_empty() {
            pins_by_node.insert(semantic_ref_id_string(&node_ref), pins);
        }
    }
    if pins_by_node.is_empty() {
        return;
    }
    if let Some(arr) = summary.get_mut("created").and_then(Value::as_array_mut) {
        for entry in arr.iter_mut() {
            if let Some(id) = entry.get("id").and_then(Value::as_str) {
                if let Some(pins) = pins_by_node.get(id) {
                    entry["pins"] = Value::Array(pins.clone());
                }
            }
        }
    }
    if let Some(arr) = summary
        .get_mut("created_by_kind")
        .and_then(|m| m.get_mut("blueprint.node"))
        .and_then(Value::as_array_mut)
    {
        for entry in arr.iter_mut() {
            if let Some(id) = entry.get("id").and_then(Value::as_str) {
                if let Some(pins) = pins_by_node.get(id) {
                    entry["pins"] = Value::Array(pins.clone());
                }
            }
        }
    }
}

async fn execute_local_history_step(
    session: ProjectDocumentProjectHandle,
    asset: AssetId,
    expected_revision: Option<u64>,
    redo: bool,
) -> Reply {
    let current_rev = session.current_revision()?;
    if let Some(expected) = expected_revision {
        if current_rev != ProjectRevision::new(expected) {
            return Err(BridgeError::new(
                "revision_conflict",
                format!(
                    "expected project revision {expected}, but current revision is {}",
                    current_rev.value()
                ),
            ));
        }
    }
    let doc = session.open_document(asset).await?;
    let command = if redo {
        ProjectCommand::Redo
    } else {
        ProjectCommand::Undo
    };
    let plan = session
        .prepare_document_command(doc.baseline, next_command_id(), command)
        .await?;
    let receipt = session.apply_prepared_document_command(plan).await?;
    let next_rev = receipt.result.revision;
    let status = receipt.result.status;
    let next_doc_rev = receipt.baseline.document_revision();
    let history = session.document_history(receipt.baseline).ok();
    ack_step(&session, receipt.result).await?;
    let state = session.state()?;
    let mut response = json!({
        "project": session.manifest().project_id,
        "asset": asset,
        "operation": if redo { "history.redo" } else { "history.undo" },
        "status": status,
        "project_revision": next_rev,
        "document_revision": next_doc_rev,
        "recovery_synced": state.recovery_synced,
        "dirty": state.dirty,
    });
    if let Some(hist) = history {
        response["history"] = json!({
            "can_undo": hist.can_undo,
            "can_redo": hist.can_redo,
            "undo_len": hist.undo_len,
            "redo_len": hist.redo_len,
        });
    }
    Ok(response)
}
