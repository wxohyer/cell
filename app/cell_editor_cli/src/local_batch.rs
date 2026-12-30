//! Declarative UI tree builder (`ui.apply_tree`) and symbolic command batcher
//! (`command.batch`) for local v3 document projects.
//!
//! Both tools open `ProjectDocumentSession` once, chain project/document revisions
//! automatically, and execute every mutation through the formal `ProjectCommand`
//! and `SemanticActionRequest` pipeline.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cell_editor_host::automation::protocol::{MAX_RESULT_BYTES, encode_bounded};
use cell_editor_host::automation::write_context::{
    DEFAULT_RETURN_PROJECTION, IdempotencyRegistry, IgnoredWriteNotice, NormalizedChange,
    ReturnProjection, compact_pins, derive_idempotent_uuid, extract_normalized_changes_from_result,
    filter_changes_by_intent_and_fields, fingerprint_request_payload, fold_diff_entries_for_range,
    fold_normalized_changes,
};
use cell_editor_host::automation::{BridgeError, Reply};
use cell_project::{
    DesktopProjectStoreProvider, DocumentRevisionDiffRange, ProjectAccessMode, ProjectChange,
    ProjectCommand, ProjectCommandId, ProjectCommandResult, ProjectCommandStatus,
    ProjectDocumentBaseline, ProjectDocumentProjectHandle, ProjectDomainQuery, ProjectEntryRef,
    ProjectLocator, ProjectRevision, ProjectStoreError, ProjectStoreProvider,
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
    pub replace_root: bool,
    pub stylesheet: Option<String>,
    pub tree: Option<UiTreeNode>,
    pub children: Option<Vec<UiTreeNode>>,
    pub idempotency_key: Option<String>,
    pub return_projection: ReturnProjection,
    pub response_mode_minimal: bool,
    pub payload_hash: String,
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
    pub bindings: Vec<Value>,
    pub children: Vec<UiTreeNode>,
}

#[derive(Debug)]
pub(crate) struct CommandBatchRequest {
    pub expected_revision: u64,
    pub atomic: bool,
    pub steps: Vec<CommandBatchStep>,
    pub idempotency_key: Option<String>,
    pub return_projection: ReturnProjection,
    pub payload_hash: String,
}

#[derive(Debug)]
pub(crate) struct DocumentDiffRequest {
    pub asset: AssetId,
    pub since_revision: u64,
    pub projection: ReturnProjection,
    pub intent: Option<String>,
    pub fields: Option<Vec<String>>,
    pub limit: usize,
    pub max_bytes: usize,
    pub cursor: Option<usize>,
}

impl DocumentDiffRequest {
    pub(crate) fn from_value(value: Value) -> Result<Self, BridgeError> {
        let mut obj = expect_object(value, "document.diff arguments")?;
        let asset_val = obj
            .remove("asset")
            .ok_or_else(|| invalid("`asset` is required"))?;
        let asset: AssetId = serde_json::from_value(asset_val)
            .map_err(|err| invalid(format!("invalid `asset`: {err}")))?;
        let since_revision = obj
            .remove("since_revision")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| invalid("`since_revision` non-negative integer is required"))?;
        let projection_raw = opt_string(&mut obj, "projection")?;
        let projection = ReturnProjection::parse(projection_raw.as_deref())?;
        let intent = opt_string(&mut obj, "intent")?;
        if let Some(ref i) = intent
            && !matches!(i.as_str(), "wiring" | "layout" | "rendering" | "inspect")
        {
            return Err(invalid(format!(
                "invalid `intent` `{i}`; expected wiring, layout, rendering, or inspect"
            )));
        }
        let fields = match obj.remove("fields") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let s = item
                        .as_str()
                        .ok_or_else(|| invalid("`fields` items must be strings"))?;
                    out.push(s.to_owned());
                }
                Some(out)
            }
            Some(_) => return Err(invalid("`fields` must be an array of strings")),
        };
        let limit = match obj.remove("limit") {
            None | Some(Value::Null) => 256,
            Some(v) => v
                .as_u64()
                .filter(|&n| (1..=4096).contains(&n))
                .ok_or_else(|| invalid("`limit` must be an integer in 1..=4096"))?
                as usize,
        };
        let max_bytes = match obj.remove("max_bytes") {
            None | Some(Value::Null) => 64 * 1024,
            Some(v) => v
                .as_u64()
                .filter(|&n| (512..=2 * 1024 * 1024).contains(&n))
                .ok_or_else(|| invalid("`max_bytes` must be an integer in 512..=2097152"))?
                as usize,
        };
        let cursor = match obj.remove("cursor") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                let offset = s
                    .strip_prefix("offset:")
                    .unwrap_or(&s)
                    .parse::<usize>()
                    .map_err(|_| invalid("invalid diff `cursor`"))?;
                Some(offset)
            }
            Some(_) => return Err(invalid("`cursor` must be a string or null")),
        };
        reject_extra_fields(obj, "document.diff")?;
        Ok(Self {
            asset,
            since_revision,
            projection,
            intent,
            fields,
            limit,
            max_bytes,
            cursor,
        })
    }
}

#[derive(Debug)]
pub(crate) struct CommandBatchStep {
    pub id: Option<String>,
    pub command_id: Option<ProjectCommandId>,
    pub command: Value,
}

impl UiApplyTreeRequest {
    pub(crate) fn from_value(value: Value) -> Result<Self, BridgeError> {
        let payload_hash = fingerprint_request_payload(&value);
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
        let replace_root = match obj.remove("replace_root") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => b,
            Some(_) => return Err(invalid("`replace_root` must be a boolean")),
        };
        if replace_root && parent.is_some() {
            return Err(invalid(
                "`replace_root: true` targets the UI root widget and cannot be combined with `parent`",
            ));
        }
        let replace_content = match obj.remove("replace_content") {
            None | Some(Value::Null) => replace_root,
            Some(Value::Bool(b)) => b || replace_root,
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
        let idempotency_key = opt_idempotency_key(&mut obj)?;
        let response_mode_raw = opt_string(&mut obj, "response_mode")?;
        let response_mode_minimal = match response_mode_raw.as_deref() {
            None | Some("full") | Some("standard") => false,
            Some("minimal") => true,
            Some(other) => {
                return Err(invalid(format!(
                    "invalid `response_mode` `{other}`; expected `minimal` or `full`"
                )));
            }
        };
        let projection_raw = opt_string(&mut obj, "return_projection")?;
        let return_projection = if response_mode_minimal && projection_raw.is_none() {
            ReturnProjection::Minimal
        } else {
            ReturnProjection::parse(projection_raw.as_deref())?
        };
        reject_extra_fields(obj, "ui.apply_tree")?;
        Ok(Self {
            asset,
            expected_revision,
            parent,
            replace_content,
            replace_root,
            stylesheet,
            tree,
            children,
            idempotency_key,
            return_projection,
            response_mode_minimal,
            payload_hash,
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
        let mut properties = match obj.remove("properties") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(Value::Object(map)) => map.into_iter().collect(),
            Some(_) => return Err(invalid("UI tree node `properties` must be an object")),
        };
        for top_key in ["surface", "effect", "concentric-padding", "style.classes", "class", "classes"] {
            if let Some(val) = obj.remove(top_key)
                && !val.is_null()
            {
                properties.entry(top_key.to_owned()).or_insert(val);
            }
        }
        let slot = obj.remove("slot").filter(|v| !v.is_null());
        let bindings = match obj.remove("bindings") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items,
            Some(_) => return Err(invalid("UI tree node `bindings` must be an array")),
        };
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
            bindings,
            children,
        })
    }
}

impl CommandBatchRequest {
    pub(crate) fn from_value(value: Value) -> Result<Self, BridgeError> {
        let payload_hash = fingerprint_request_payload(&value);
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
        let idempotency_key = opt_idempotency_key(&mut obj)?;
        let projection_raw = opt_string(&mut obj, "return_projection")?;
        let return_projection = ReturnProjection::parse(projection_raw.as_deref())?;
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
            idempotency_key,
            return_projection,
            payload_hash,
        })
    }
}

fn opt_idempotency_key(obj: &mut Map<String, Value>) -> Result<Option<String>, BridgeError> {
    let key = opt_string(obj, "idempotency_key")?;
    if let Some(ref k) = key
        && (k.trim().is_empty() || k.len() > 128)
    {
        return Err(invalid(
            "`idempotency_key` must be a non-empty string up to 128 bytes",
        ));
    }
    Ok(key)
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
            "replace_root": {
                "type": "boolean",
                "default": false,
                "description": "If true, replaces the UI asset root content atomically in-place (sets parent=root and replace_content=true) so iterative redraws leave zero orphan assets."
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
            },
            "idempotency_key": {
                "type": ["string", "null"],
                "minLength": 1,
                "maxLength": 128,
                "description": "Optional client idempotency key; replaying the same key with identical arguments returns the original response with zero duplicate widgets."
            },
            "return_projection": {
                "type": ["string", "null"],
                "enum": ["minimal", "standard", "bounds", null],
                "default": DEFAULT_RETURN_PROJECTION,
                "description": "Controls response detail level: minimal (refs + id_map), standard (default, full created/affected/ignored), or bounds (standard + laid-out widget bounds)."
            },
            "response_mode": {
                "type": ["string", "null"],
                "enum": ["minimal", "full", "standard", null],
                "description": "When set to \"minimal\", omits verbose created/affected tree echoes and returns only summary, node_count, modified_ids, aliases, revisions, and validation/diagnostics."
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
                        "description": "Plain key-value map of widget properties (e.g. {\"attribute.min\": -3, \"attribute.max\": 3, \"attribute.format\": \"%.2f\"}). Numbers/booleans/strings are auto-converted to SemanticValue wire format; null resets attribute.*."
                    },
                    "slot": {
                        "type": "object",
                        "description": "Optional typed StoredSlot object passed as ui.slot."
                    },
                    "bindings": {
                        "type": "array",
                        "items": { "type": "object" },
                        "description": "Optional declarative UiPropertyBinding entries for this widget (each expanded to a formal ui.property_binding_set command; `version`, `id`, and `target` are auto-filled if omitted)."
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
            "idempotency_key": {
                "type": ["string", "null"],
                "minLength": 1,
                "maxLength": 128,
                "description": "Optional client idempotency key; replaying the same key with identical arguments returns the original response with zero duplicate nodes."
            },
            "return_projection": {
                "type": ["string", "null"],
                "enum": ["minimal", "standard", "bounds", null],
                "default": DEFAULT_RETURN_PROJECTION,
                "description": "Controls write-context detail: minimal (compact refs + minimal `{id, name, direction}` pins on both top-level and `steps[].created/affected`, omits created_by_kind/fields/author_name/label), standard (default, full created+pins/affected/ignored), or bounds (standard + UI widget bounds)."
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

pub(crate) fn document_diff_input_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "asset": {
                "type": "string",
                "description": "Target asset ID (`asset:<uuid>`)."
            },
            "since_revision": {
                "type": "integer",
                "minimum": 0,
                "description": "Client's saved document_revision watermark. Returns only incremental changes since this revision, or explicit `revision_too_old` if evicted."
            },
            "projection": {
                "type": ["string", "null"],
                "enum": ["minimal", "standard", "bounds", null],
                "default": DEFAULT_RETURN_PROJECTION,
                "description": "Projection detail level for changed items."
            },
            "intent": {
                "type": ["string", "null"],
                "enum": ["wiring", "layout", "rendering", "inspect", null],
                "description": "Optional task-intent orthogonal filter (Projection x Diff)."
            },
            "fields": {
                "type": ["array", "null"],
                "items": {"type": "string"},
                "description": "Optional field whitelist applied to modified item fields."
            },
            "limit": {
                "type": ["integer", "null"],
                "minimum": 1,
                "maximum": 4096,
                "default": 256
            },
            "max_bytes": {
                "type": ["integer", "null"],
                "minimum": 512,
                "maximum": 2097152,
                "default": 65536
            },
            "cursor": {
                "type": ["string", "null"],
                "description": "Continuation cursor returned when `truncated` is true."
            }
        },
        "required": ["asset", "since_revision"],
        "additionalProperties": false
    })
}

/// Persistent writable `ProjectDocumentProjectHandle` cache owned by a long-lived
/// local MCP backend so in-memory `DocumentHistory`, `DocumentDiffJournal`, and
/// `IdempotencyRegistry` survive across calls.
pub(crate) struct LocalWriteSessionCache {
    session: std::sync::Mutex<Option<ProjectDocumentProjectHandle>>,
    idempotency: IdempotencyRegistry,
}

impl LocalWriteSessionCache {
    pub(crate) fn new() -> Self {
        Self {
            session: std::sync::Mutex::new(None),
            idempotency: IdempotencyRegistry::new(),
        }
    }

    /// Drops the cached writable handle before an external CLI command (such as
    /// `project.create` or `project.compact`) opens the store directly.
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
        let scope = format!("ui.apply_tree:{}", path.to_string_lossy());
        if let Some(key) = request.idempotency_key.as_deref()
            && let Some(cached) = self.idempotency.lookup(&scope, key, &request.payload_hash)?
        {
            return Ok(cached);
        }
        let key_owned = request.idempotency_key.clone();
        let hash = request.payload_hash.clone();
        let reply = self.with_session(path, |session| execute_ui_apply_tree(session, request))?;
        if let Some(key) = key_owned.as_deref() {
            self.idempotency.insert(&scope, key, hash, reply.clone());
        }
        Ok(reply)
    }

    pub(crate) fn run_command_batch(&self, path: &Path, request: CommandBatchRequest) -> Reply {
        validate_command_batch_request(&request)?;
        let scope = format!("command.batch:{}", path.to_string_lossy());
        if let Some(key) = request.idempotency_key.as_deref()
            && let Some(cached) = self.idempotency.lookup(&scope, key, &request.payload_hash)?
        {
            return Ok(cached);
        }
        let key_owned = request.idempotency_key.clone();
        let hash = request.payload_hash.clone();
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
        if let Some(key) = key_owned.as_deref() {
            self.idempotency.insert(&scope, key, hash, reply.clone());
        }
        Ok(reply)
    }

    pub(crate) fn run_command_execute(&self, path: &Path, arguments: Value) -> Reply {
        let payload_hash = fingerprint_request_payload(&arguments);
        let mut obj = expect_object(arguments, "command.execute arguments")?;
        let idempotency_key = opt_idempotency_key(&mut obj)?;
        let projection_raw = opt_string(&mut obj, "return_projection")?;
        let return_projection = ReturnProjection::parse(projection_raw.as_deref())?;
        let expected_revision = obj
            .remove("expected_revision")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| invalid("`expected_revision` non-negative integer is required"))?;
        let command_id_opt = match obj.remove("command_id") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                serde_json::from_value::<ProjectCommandId>(v)
                    .map_err(|err| invalid(format!("invalid `command_id`: {err}")))?,
            ),
        };
        let command_val = obj
            .remove("command")
            .ok_or_else(|| invalid("`command` object is required"))?;
        reject_extra_fields(obj, "command.execute")?;

        let scope = format!("command.execute:{}", path.to_string_lossy());
        if let Some(key) = idempotency_key.as_deref()
            && let Some(cached) = self.idempotency.lookup(&scope, key, &payload_hash)?
        {
            return Ok(cached);
        }
        let saved_clean = command_val.get("command").and_then(Value::as_str) == Some("save_all");
        let reply = self.with_session(path, |session| {
            execute_single_command_in_session(
                session,
                expected_revision,
                command_id_opt,
                command_val,
                idempotency_key.clone(),
                return_projection,
            )
        })?;
        if saved_clean && reply.get("dirty").and_then(Value::as_bool) == Some(false) {
            self.invalidate();
        }
        if let Some(key) = idempotency_key.as_deref() {
            self.idempotency
                .insert(&scope, key, payload_hash, reply.clone());
        }
        Ok(reply)
    }

    pub(crate) fn run_document_diff(
        &self,
        path: &Path,
        writable: bool,
        request: DocumentDiffRequest,
    ) -> Reply {
        if let Some(session) = self.cached_session() {
            let value = pollster::block_on(execute_document_diff(session, request))?;
            encode_bounded(&value, MAX_RESULT_BYTES)?;
            return Ok(value);
        }
        let mode = if writable {
            ProjectAccessMode::Writable
        } else {
            ProjectAccessMode::ReadOnly
        };
        let value = pollster::block_on(async {
            let provider = DesktopProjectStoreProvider::new();
            cell_editor_host::session_api::configure_product_provider(&provider)
                .map_err(document_store_error)?;
            let locator = ProjectLocator::DesktopPath(path.to_path_buf());
            let session = provider
                .open_document_project(locator, mode)
                .await
                .map_err(document_store_error)?;
            execute_document_diff(session, request).await
        })?;
        encode_bounded(&value, MAX_RESULT_BYTES)?;
        Ok(value)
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

/// Convert either a tagged `SemanticValue` JSON or plain JSON into a `SemanticValue`,
/// automatically prefixing bare object field keys (without a `.` namespace) with `"ui."`.
fn ui_namespace_json_to_semantic(value: &Value) -> Result<SemanticValue, BridgeError> {
    if let Some(obj) = value.as_object() {
        let tag_kind = obj.get("kind").and_then(Value::as_str);
        let is_tagged = tag_kind.is_some_and(|k| {
            matches!(
                k,
                "null"
                    | "boolean"
                    | "integer"
                    | "number"
                    | "text"
                    | "list"
                    | "object"
                    | "reference"
            )
        }) && (obj.contains_key("value") && obj.len() == 2
            || tag_kind == Some("null") && obj.len() == 1);
        if is_tagged {
            return match tag_kind.unwrap() {
                "object" => {
                    let inner = obj
                        .get("value")
                        .and_then(Value::as_object)
                        .ok_or_else(|| invalid("tagged SemanticValue object requires map value"))?;
                    let mut out = BTreeMap::new();
                    for (k, v) in inner {
                        let namespaced = if k.contains('.') {
                            k.clone()
                        } else {
                            format!("ui.{k}")
                        };
                        out.insert(
                            semantic_name(&namespaced)?,
                            ui_namespace_json_to_semantic(v)?,
                        );
                    }
                    Ok(SemanticValue::Object(out))
                }
                "list" => {
                    let items = obj
                        .get("value")
                        .and_then(Value::as_array)
                        .ok_or_else(|| invalid("tagged SemanticValue list requires array value"))?;
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        out.push(ui_namespace_json_to_semantic(item)?);
                    }
                    Ok(SemanticValue::List(out))
                }
                _ => serde_json::from_value(value.clone())
                    .map_err(|err| invalid(format!("invalid UI SemanticValue: {err}"))),
            };
        }
    }
    match value {
        Value::Null => Ok(SemanticValue::Null),
        Value::Bool(b) => Ok(SemanticValue::Bool(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(SemanticValue::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(SemanticValue::Number(f))
            } else {
                Err(invalid("unsupported JSON number in UI object"))
            }
        }
        Value::String(s) => Ok(SemanticValue::Text(s.clone())),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(ui_namespace_json_to_semantic(item)?);
            }
            Ok(SemanticValue::List(out))
        }
        Value::Object(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                let namespaced = if k.contains('.') {
                    k.clone()
                } else {
                    format!("ui.{k}")
                };
                out.insert(
                    semantic_name(&namespaced)?,
                    ui_namespace_json_to_semantic(v)?,
                );
            }
            Ok(SemanticValue::Object(out))
        }
    }
}

/// Allow callers to pass full semantic path strings (e.g. `"${var_a:/created/0/id}"`)
/// for typed ID fields inside `ui.binding` by extracting the trailing typed ID segment.
fn normalize_ui_binding_semantic_ids(sv: &mut SemanticValue) {
    fn strip_path_to_typed_id(val: &mut SemanticValue, prefixes: &[&str]) {
        if let SemanticValue::Text(s) = val
            && let Some(tail) = s.rsplit('/').next()
            && prefixes.iter().any(|p| tail.starts_with(p))
            && tail.len() < s.len()
        {
            *s = tail.to_owned();
        }
    }
    let SemanticValue::Object(map) = sv else {
        return;
    };
    if let Some(v) = map.get_mut("ui.target") {
        strip_path_to_typed_id(v, &["uinode:"]);
    }
    if let Some(v) = map.get_mut("ui.behavior_slot") {
        strip_path_to_typed_id(v, &["bpslot:"]);
    }
    if let Some(v) = map.get_mut("ui.definition") {
        strip_path_to_typed_id(v, &["bpdefinition:", "bpdef:"]);
    }
    if let Some(SemanticValue::Object(src)) = map.get_mut("ui.source") {
        if let Some(v) = src.get_mut("ui.variable") {
            strip_path_to_typed_id(v, &["bpvariable:", "bpvar:"]);
        }
        if let Some(v) = src.get_mut("ui.function") {
            strip_path_to_typed_id(v, &["bpexport:", "bpinterface:"]);
        }
        if let Some(v) = src.get_mut("ui.output") {
            strip_path_to_typed_id(v, &["bpport:", "bppin:"]);
        }
    }
}

fn normalize_ui_semantic_command_value(cmd_val: &mut Value) -> Result<(), BridgeError> {
    if cmd_val.get("command").and_then(Value::as_str) != Some("apply_semantic_action") {
        return Ok(());
    }
    let Some(req_obj) = cmd_val.get_mut("request").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let op = req_obj
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let Some(args_obj) = req_obj.get_mut("arguments").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    match op.as_str() {
        "ui.property_binding_set" => {
            if !args_obj.contains_key("ui.binding")
                && let Some(raw) = args_obj.remove("binding")
            {
                args_obj.insert("ui.binding".into(), raw);
            }
            if let Some(raw) = args_obj.get("ui.binding") {
                let mut sv = ui_namespace_json_to_semantic(raw)?;
                normalize_ui_binding_semantic_ids(&mut sv);
                let encoded =
                    serde_json::to_value(sv).map_err(|err| invalid(err.to_string()))?;
                args_obj.insert("ui.binding".into(), encoded);
            }
        }
        "ui.property_binding_remove" => {
            if !args_obj.contains_key("ui.binding")
                && let Some(raw) = args_obj.remove("binding")
            {
                args_obj.insert("ui.binding".into(), raw);
            }
            if let Some(Value::String(s)) = args_obj.get("ui.binding").cloned() {
                let encoded = serde_json::to_value(SemanticValue::Text(s))
                    .map_err(|err| invalid(err.to_string()))?;
                args_obj.insert("ui.binding".into(), encoded);
            }
        }
        "ui.plot_curve_create" | "ui.plot_curve_set" => {
            if !args_obj.contains_key("ui.curve")
                && let Some(raw) = args_obj.remove("curve")
            {
                args_obj.insert("ui.curve".into(), raw);
            }
            if let Some(raw) = args_obj.get("ui.curve") {
                let sv = ui_namespace_json_to_semantic(raw)?;
                let encoded =
                    serde_json::to_value(sv).map_err(|err| invalid(err.to_string()))?;
                args_obj.insert("ui.curve".into(), encoded);
            }
        }
        _ => {}
    }
    Ok(())
}

/// Normalize declarative eui1227 shorthand keys in `ui.apply_tree` properties into
/// the canonical semantic property keys persisted by `ui.property_set`.
/// Compress `aliases` from full `SemanticRef` JSON objects into bare `"uinode:<uuid>"`
/// strings for `response_mode: "minimal"` (typically cuts ~80 KB -> < 6 KB on 100+ nodes).
/// Strip verbose metadata and full pin schemas from a per-step summary for `return_projection: "minimal"`,
/// keeping `{id, name, direction}` on `created[].pins` and `affected[].pins`.
fn compact_step_summary_for_minimal(summary: &mut Value) {
    let Some(obj) = summary.as_object_mut() else {
        return;
    };
    obj.remove("created_by_kind");
    if let Some(arr) = obj.get_mut("created").and_then(Value::as_array_mut) {
        for entry in arr.iter_mut() {
            if let Some(eobj) = entry.as_object_mut() {
                eobj.remove("author_name");
                eobj.remove("label");
                eobj.remove("parent_ref");
                if let Some(pins) = eobj.get("pins").and_then(Value::as_array) {
                    let compacted = compact_pins(pins);
                    eobj.insert("pins".into(), Value::Array(compacted));
                }
            }
        }
    }
    if let Some(arr) = obj.get_mut("affected").and_then(Value::as_array_mut) {
        for entry in arr.iter_mut() {
            if let Some(eobj) = entry.as_object_mut() {
                eobj.remove("fields");
                eobj.remove("author_name");
                eobj.remove("parent_ref");
                if let Some(pins) = eobj.get("pins").and_then(Value::as_array) {
                    let compacted = compact_pins(pins);
                    eobj.insert("pins".into(), Value::Array(compacted));
                }
            }
        }
    }
}

fn compact_aliases_for_minimal(aliases: &Map<String, Value>) -> Map<String, Value> {
    aliases
        .iter()
        .map(|(k, v)| {
            let bare = v
                .get("id")
                .and_then(Value::as_str)
                .map(|id| {
                    let tail = id.rsplit('/').next().unwrap_or(id);
                    tail.strip_prefix("uinode:").unwrap_or(tail).to_owned()
                })
                .unwrap_or_else(|| v.to_string());
            (k.clone(), Value::String(bare))
        })
        .collect()
}

fn normalize_ui_tree_property(
    widget_tag: &str,
    raw_key: &str,
    raw_val: &Value,
) -> Result<(String, Value), BridgeError> {
    match raw_key {
        "surface" | "attribute.surface" => Ok(("attribute.surface".to_owned(), raw_val.clone())),
        "effect" | "attribute.effect" => Ok(("attribute.effect".to_owned(), raw_val.clone())),
        "concentric-padding" | "attribute.concentric-padding" => {
            Ok(("attribute.concentric-padding".to_owned(), raw_val.clone()))
        }
        "style.classes" | "class" | "classes" | "attribute.class" | "attribute.classes" => {
            let class_str = match raw_val {
                Value::String(s) => s.trim().to_owned(),
                Value::Array(items) => {
                    let mut parts = Vec::with_capacity(items.len());
                    for item in items {
                        let s = item.as_str().ok_or_else(|| {
                            invalid(format!(
                                "`{raw_key}` array items must be strings"
                            ))
                        })?;
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            parts.push(trimmed);
                        }
                    }
                    parts.join(" ")
                }
                Value::Null => String::new(),
                _ => {
                    return Err(invalid(format!(
                        "`{raw_key}` must be a string or array of strings"
                    )));
                }
            };
            Ok(("attribute.class".to_owned(), Value::String(class_str)))
        }
        "attribute.tex" if widget_tag == "MathFormula" => {
            Ok(("text".to_owned(), raw_val.clone()))
        }
        _ => Ok((raw_key.to_owned(), raw_val.clone())),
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

    let revision_before = project_rev.value();
    let document_revision_before = baseline.document_revision();
    let project_id = session.manifest().project_id;
    let idem_key = request.idempotency_key.clone();
    let return_projection = request.return_projection;
    let mut op_seq = 0usize;
    let mut next_ids = || -> (ProjectCommandId, SemanticRequestId) {
        let idx = op_seq;
        op_seq += 1;
        if let Some(key) = idem_key.as_deref() {
            let cmd_uuid = derive_idempotent_uuid("ui_tree_cmd", project_id, key, idx);
            let req_uuid = derive_idempotent_uuid("ui_tree_req", project_id, key, idx);
            (
                format!("projectcmd:{cmd_uuid}").parse().expect("valid cmd id"),
                format!("semreq:{req_uuid}").parse().expect("valid req id"),
            )
        } else {
            (next_command_id(), next_request_id())
        }
    };

    let mut aliases = Map::new();
    let mut pending_edits: Vec<(SemanticRef, String, SemanticValue)> = Vec::new();
    let mut pending_bindings: Vec<(SemanticRef, Value)> = Vec::new();
    let mut created_records: Vec<NormalizedChange> = Vec::new();
    let mut ignored: Vec<IgnoredWriteNotice> = Vec::new();
    let mut root_created_ref: Option<SemanticRef> = None;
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
        let step_index = created_widgets;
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
        let author_name = item
            .node
            .name
            .as_deref()
            .or(item.node.id.as_deref())
            .map(str::to_owned);
        if let Some(ref name) = author_name {
            args.insert(
                semantic_name("ui.name")?,
                SemanticValue::Text(name.clone()),
            );
        }
        if item.replace {
            if item.node.slot.is_some() {
                ignored.push(IgnoredWriteNotice {
                    step_index,
                    field: "slot".into(),
                    reason: "ignored_on_replace_content".into(),
                    requested: item.node.slot.clone(),
                    applied: None,
                });
            }
        } else if let Some(slot_val) = &item.node.slot {
            let slot_sv = slot_value_to_semantic(slot_val)?;
            args.insert(semantic_name("ui.slot")?, slot_sv);
        }

        let (cmd_id, req_id) = next_ids();
        let step_result = run_semantic_step_with_ids(
            &session,
            request.asset,
            baseline,
            item.parent.clone(),
            operation,
            args.clone(),
            cmd_id,
            req_id,
        )
        .await;
        let step_result = match step_result {
            Err(err)
                if item.replace
                    && request.replace_root
                    && err.message.contains("replacement requires a content container") =>
            {
                // Root is a multi-child container (not Single/OptionalSingle): clear its existing
                // direct children via ui.widget_delete (tracked in applied_steps for atomic rollback)
                // then mount the new root subtree via ui.widget_create.
                let mut child_refs = Vec::new();
                if let Ok(mut view_kinds) = Some(BTreeSet::new()).ok_or(()) {
                    view_kinds.insert(semantic_name("ui.widget")?);
                    let query = ProjectDomainQuery {
                        schema_version: SEMANTIC_SCHEMA_VERSION,
                        asset: request.asset,
                        query: SemanticQuery {
                            scope: Some(item.parent.clone()),
                            kinds: view_kinds,
                            include_descendants: false,
                            cursor: None,
                            limit: Some(256),
                        },
                    };
                    if let Ok(view) = session.query_document(baseline, query).await {
                        if let Some(parent_node) = view
                            .snapshot
                            .nodes
                            .iter()
                            .find(|n| n.reference == item.parent)
                            && let Some(prop) = parent_node
                                .properties
                                .iter()
                                .find(|(k, _)| k.as_str() == "ui.children")
                                .map(|(_, v)| v)
                            && let SemanticValue::List(items) = &prop.value
                        {
                            for child_item in items {
                                if let SemanticValue::Reference(child_ref) = child_item {
                                    child_refs.push(child_ref.as_ref().clone());
                                }
                            }
                        } else {
                            for node in view.snapshot.nodes {
                                if node.reference != item.parent {
                                    child_refs.push(node.reference);
                                }
                            }
                        }
                    }
                }
                for child_ref in child_refs {
                    let (del_cmd, del_req) = next_ids();
                    match run_semantic_step_with_ids(
                        &session,
                        request.asset,
                        baseline,
                        child_ref,
                        "ui.widget_delete",
                        BTreeMap::new(),
                        del_cmd,
                        del_req,
                    )
                    .await
                    {
                        Ok((res, nb)) => {
                            project_rev = res.revision;
                            baseline = nb;
                            ack_step(&session, res).await?;
                            applied_steps += 1;
                        }
                        Err(del_err) => {
                            let note = rollback_ui_tree(&session, baseline, applied_steps, &mut project_rev).await;
                            return Err(BridgeError::new(
                                &del_err.code,
                                format!(
                                    "ui.apply_tree replace_root failed clearing existing child at project_revision {}: {}{note}",
                                    project_rev.value(),
                                    del_err.message
                                ),
                            ));
                        }
                    }
                }
                let (create_cmd, create_req) = next_ids();
                run_semantic_step_with_ids(
                    &session,
                    request.asset,
                    baseline,
                    item.parent.clone(),
                    "ui.widget_create",
                    args.clone(),
                    create_cmd,
                    create_req,
                )
                .await
            }
            Err(err)
                if item.replace
                    && request.replace_root
                    && err.message.contains("duplicate name") =>
            {
                let mut retry_args = args;
                if let Some(base_name) = author_name.as_deref() {
                    let disambiguated = format!("{base_name}_r{}", baseline.document_revision());
                    retry_args.insert(
                        semantic_name("ui.name")?,
                        SemanticValue::Text(disambiguated),
                    );
                } else {
                    retry_args.remove(&semantic_name("ui.name")?);
                }
                let (retry_cmd_id, retry_req_id) = next_ids();
                run_semantic_step_with_ids(
                    &session,
                    request.asset,
                    baseline,
                    item.parent.clone(),
                    operation,
                    retry_args,
                    retry_cmd_id,
                    retry_req_id,
                )
                .await
            }
            other => other,
        };
        let (result, next_baseline) = match step_result {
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
        if root_created_ref.is_none() {
            root_created_ref = Some(created_ref.clone());
        }
        created_records.push(NormalizedChange {
            op: "added",
            step_index: Some(step_index),
            id: semantic_ref_id_string(&created_ref),
            reference: created_ref.clone(),
            kind: "ui.widget".into(),
            author_name: author_name.clone(),
            parent_ref: Some(item.parent.clone()),
            fields: BTreeMap::new(),
            pins: None,
            bounds: None,
        });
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
        let clamped_slider_val = if item.node.widget == "Slider" {
            clamp_numeric_range_property(&item.node.properties)
        } else {
            None
        };
        for (raw_prop_key, raw_prop_val) in &item.node.properties {
            let (prop_key_owned, prop_val_owned) =
                normalize_ui_tree_property(&item.node.widget, raw_prop_key, raw_prop_val)?;
            let prop_key = prop_key_owned.as_str();
            let prop_val = &prop_val_owned;
            if !cell_editor_host::automation::agent_discovery::is_allowed_ui_widget_property(
                &item.node.widget,
                prop_key,
            ) {
                ignored.push(IgnoredWriteNotice {
                    step_index,
                    field: raw_prop_key.clone(),
                    reason: "unknown_field".into(),
                    requested: Some(raw_prop_val.clone()),
                    applied: None,
                });
                continue;
            }
            if prop_key == "attribute.value"
                && let Some((requested_num, clamped_num)) = clamped_slider_val
            {
                ignored.push(IgnoredWriteNotice {
                    step_index,
                    field: prop_key.to_owned(),
                    reason: "clamped_to_range".into(),
                    requested: Some(json!(requested_num)),
                    applied: Some(json!(clamped_num)),
                });
                pending_edits.push((
                    created_ref.clone(),
                    prop_key.to_owned(),
                    SemanticValue::Text(clamped_num.to_string()),
                ));
                continue;
            }
            let sv = property_value_to_semantic(prop_key, prop_val)?;
            pending_edits.push((created_ref.clone(), prop_key.to_owned(), sv));
        }

        for binding_val in item.node.bindings {
            pending_bindings.push((created_ref.clone(), binding_val));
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
        let (cmd_id, req_id) = next_ids();
        let (result, next_baseline) = match run_semantic_step_with_ids(
            &session,
            request.asset,
            baseline,
            root_ref.clone(),
            "ui.properties_set",
            args,
            cmd_id,
            req_id,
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

    let mut applied_property_bindings = 0usize;
    for (node_ref, binding_val) in pending_bindings {
        if !binding_val.is_object() {
            let note = rollback_ui_tree(&session, baseline, applied_steps, &mut project_rev).await;
            return Err(invalid(format!(
                "ui.apply_tree binding entry must be a JSON object{note}"
            )));
        }
        let mut binding_sv = match ui_namespace_json_to_semantic(&binding_val) {
            Ok(sv) => sv,
            Err(err) => {
                let note =
                    rollback_ui_tree(&session, baseline, applied_steps, &mut project_rev).await;
                return Err(BridgeError::new(
                    &err.code,
                    format!("{}{note}", err.message),
                ));
            }
        };
        normalize_ui_binding_semantic_ids(&mut binding_sv);
        let mut args = BTreeMap::new();
        args.insert(semantic_name("ui.binding")?, binding_sv);
        let (cmd_id, req_id) = next_ids();
        let (result, next_baseline) = match run_semantic_step_with_ids(
            &session,
            request.asset,
            baseline,
            node_ref.clone(),
            "ui.property_binding_set",
            args,
            cmd_id,
            req_id,
        )
        .await
        {
            Ok(pair) => pair,
            Err(err) => {
                let note =
                    rollback_ui_tree(&session, baseline, applied_steps, &mut project_rev).await;
                return Err(BridgeError::new(
                    &err.code,
                    format!(
                        "ui.apply_tree failed applying property binding at project_revision {}: {}{note}",
                        project_rev.value(),
                        err.message
                    ),
                ));
            }
        };
        applied_steps += 1;
        applied_property_bindings += 1;
        project_rev = result.revision;
        baseline = next_baseline;
        ack_step(&session, result).await?;
    }

    let mut stylesheet_applied = false;
    if let Some(css) = request.stylesheet {
        let mut args = BTreeMap::new();
        args.insert(semantic_name("ui.stylesheet")?, SemanticValue::Text(css));
        let (cmd_id, req_id) = next_ids();
        let (result, next_baseline) = match run_semantic_step_with_ids(
            &session,
            request.asset,
            baseline,
            root_ref.clone(),
            "ui.stylesheet_set",
            args,
            cmd_id,
            req_id,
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

    if return_projection == ReturnProjection::Bounds {
        let bounds_map = compute_ui_bounds_map(&session, request.asset).await;
        attach_bounds_to_changes(&mut created_records, &bounds_map);
    }

    let state = session.state()?;
    if request.response_mode_minimal {
        let modified_ids: Vec<String> = created_records
            .iter()
            .map(|c| c.id.clone())
            .collect();
        return Ok(json!({
            "response_mode": "minimal",
            "project_revision": project_rev,
            "document_revision": baseline.document_revision(),
            "root_ref": root_created_ref.unwrap_or_else(|| parent_ref.clone()),
            "node_count": created_widgets,
            "modified_ids": modified_ids,
            "aliases": compact_aliases_for_minimal(&aliases),
            "replace_root": request.replace_root,
            "stylesheet_applied": stylesheet_applied,
            "validation": {
                "ok": ignored.is_empty(),
                "ignored_count": ignored.len(),
            },
            "ignored": ignored,
            "diagnostics": [],
            "dirty": state.dirty,
        }));
    }
    let created_json: Vec<Value> = created_records
        .iter()
        .map(|c| c.to_created_json(return_projection))
        .collect();
    let affected_json = vec![json!({
        "ref": parent_ref,
        "id": semantic_ref_id_string(&parent_ref),
        "kind": "ui.widget",
        "change": "modified",
    })];
    let id_map = Value::Object(aliases.clone());
    Ok(json!({
        "project": project_id,
        "asset": request.asset,
        "revision_before": revision_before,
        "revision_after": project_rev,
        "project_revision": project_rev,
        "document_revision_before": document_revision_before,
        "document_revision_after": baseline.document_revision(),
        "document_revision": baseline.document_revision(),
        "root_ref": root_created_ref.unwrap_or_else(|| parent_ref.clone()),
        "id_map": id_map,
        "aliases": aliases,
        "created_widgets": created_widgets,
        "applied_property_edits": applied_property_edits,
        "applied_property_bindings": applied_property_bindings,
        "stylesheet_applied": stylesheet_applied,
        "created": created_json,
        "affected": affected_json,
        "ignored": ignored,
        "diagnostics": [],
        "return_projection": return_projection.as_str(),
        "recovery_synced": state.recovery_synced,
        "saved_through": state.saved_through,
        "dirty": state.dirty,
    }))
}

fn pick_ui_root_ref(nodes: &[SemanticNode]) -> Option<SemanticRef> {
    let widget_nodes: Vec<&SemanticNode> = nodes
        .iter()
        .filter(|n| n.reference.kind.as_str() == "ui.widget")
        .collect();
    if widget_nodes.is_empty() {
        return None;
    }
    // 1. Exact root witness emitted by `layout_adapter/snapshot_and_validate.rs` only on `document.root`.
    if let Some(root) = widget_nodes.iter().find(|n| {
        n.properties
            .keys()
            .any(|k| matches!(k.as_str(), "ui.plot_curves" | "ui.public_slots"))
    }) {
        return Some(root.reference.clone());
    }
    // 2. Topological root: the unique `ui.widget` node not listed in any other node's `ui.children`.
    let mut children: BTreeSet<&SemanticRef> = BTreeSet::new();
    for node in &widget_nodes {
        if let Some(prop) = node
            .properties
            .iter()
            .find(|(k, _)| k.as_str() == "ui.children")
            .map(|(_, v)| v)
            && let SemanticValue::List(items) = &prop.value
        {
            for item in items {
                if let SemanticValue::Reference(child_ref) = item {
                    children.insert(child_ref.as_ref());
                }
            }
        }
    }
    widget_nodes
        .iter()
        .find(|n| !children.contains(&n.reference))
        .map(|n| n.reference.clone())
}

async fn find_ui_root_ref(
    session: &ProjectDocumentProjectHandle,
    baseline: ProjectDocumentBaseline,
    asset: AssetId,
) -> Result<SemanticRef, BridgeError> {
    let mut kinds = BTreeSet::new();
    kinds.insert(semantic_name("ui.widget.layout")?);
    let query = ProjectDomainQuery {
        schema_version: SEMANTIC_SCHEMA_VERSION,
        asset,
        query: SemanticQuery {
            scope: None,
            kinds,
            include_descendants: true,
            cursor: None,
            limit: None,
        },
    };
    let view = session.query_document(baseline, query).await?;
    pick_ui_root_ref(&view.snapshot.nodes)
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

#[allow(dead_code)]
async fn run_semantic_step(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) -> Result<(ProjectCommandResult, ProjectDocumentBaseline), BridgeError> {
    run_semantic_step_with_ids(
        session,
        asset,
        baseline,
        target,
        operation,
        arguments,
        next_command_id(),
        next_request_id(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_semantic_step_with_ids(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
    cmd_id: ProjectCommandId,
    req_id: SemanticRequestId,
) -> Result<(ProjectCommandResult, ProjectDocumentBaseline), BridgeError> {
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

fn parse_numeric_json(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64().filter(|v| v.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
        Value::Object(map) => map.get("value").and_then(parse_numeric_json),
        _ => None,
    }
}

fn clamp_numeric_range_property(props: &BTreeMap<String, Value>) -> Option<(f64, f64)> {
    let val = props.get("attribute.value").and_then(parse_numeric_json)?;
    let min = props.get("attribute.min").and_then(parse_numeric_json);
    let max = props.get("attribute.max").and_then(parse_numeric_json);
    let mut clamped = val;
    if let Some(lo) = min {
        clamped = clamped.max(lo);
    }
    if let Some(hi) = max {
        clamped = clamped.min(hi);
    }
    if (clamped - val).abs() > f64::EPSILON {
        Some((val, clamped))
    } else {
        None
    }
}

async fn compute_ui_bounds_map(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
) -> BTreeMap<String, Value> {
    let req = cell_editor_host::automation::headless_preview::HeadlessUiPreviewRequest {
        asset,
        width: None,
        height: None,
        theme: None,
        background: None,
        max_width: None,
        max_height: None,
        output_path: None,
        include_base64: Some(false),
        include_widgets: Some(true),
        node_ref: None,
        scale: None,
        padding: None,
        eval_initial: Some(false),
        include_diagnostics: Some(false),
    };
    let Ok(preview) = cell_editor_host::automation::headless_preview::render_session_ui_preview(
        session.as_ref(),
        cell_project::ProjectDocumentSource::Author,
        &req,
    )
    .await
    else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    if let Some(widgets) = preview.get("widgets").and_then(Value::as_array) {
        for w in widgets {
            if let (Some(id), Some(b)) = (w.get("id").and_then(Value::as_str), w.get("bounds"))
                && b.is_object()
            {
                let x = b.get("x").and_then(Value::as_f64).unwrap_or(0.0);
                let y = b.get("y").and_then(Value::as_f64).unwrap_or(0.0);
                let width = b.get("width").and_then(Value::as_f64).unwrap_or(0.0);
                let height = b.get("height").and_then(Value::as_f64).unwrap_or(0.0);
                out.insert(
                    id.to_owned(),
                    json!({ "x": x, "y": y, "w": width, "h": height, "width": width, "height": height }),
                );
            }
        }
    }
    out
}

fn attach_bounds_to_changes(changes: &mut [NormalizedChange], bounds_map: &BTreeMap<String, Value>) {
    if bounds_map.is_empty() {
        return;
    }
    for change in changes {
        if let SemanticIdentity::DocumentPath { path, .. } = &change.reference.identity
            && let Some(node_id) = path.as_str().strip_prefix("ui/widget/")
            && let Some(bounds) = bounds_map.get(node_id)
        {
            change.bounds = Some(bounds.clone());
        }
    }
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
                normalize_ui_semantic_command_value(&mut probe)?;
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

async fn lookup_ui_widget_tag(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    target: &SemanticRef,
) -> Option<String> {
    let query = ProjectDomainQuery {
        schema_version: SEMANTIC_SCHEMA_VERSION,
        asset,
        query: SemanticQuery {
            scope: Some(target.clone()),
            kinds: BTreeSet::new(),
            include_descendants: false,
            cursor: None,
            limit: Some(1),
        },
    };
    let view = session.query_document(baseline, query).await.ok()?;
    let node = view.snapshot.nodes.first()?;
    semantic_prop_text(node, "ui.widget_kind")
        .or_else(|| semantic_prop_text(node, "ui.tag"))
        .map(str::to_owned)
}

async fn sanitize_batch_ui_property_step(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    step_idx: usize,
    resolved_cmd: &mut Value,
    ignored: &mut Vec<IgnoredWriteNotice>,
) -> bool {
    let Some(req) = resolved_cmd.get_mut("request").and_then(Value::as_object_mut) else {
        return true;
    };
    let op = req
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if op != "ui.property_set" && op != "ui.properties_set" {
        return true;
    }
    if op == "ui.property_set" {
        let Some(target) = req
            .get("target")
            .and_then(|v| serde_json::from_value::<SemanticRef>(v.clone()).ok())
        else {
            return true;
        };
        let Some(tag) = lookup_ui_widget_tag(session, asset, baseline, &target).await else {
            return true;
        };
        let Some(args) = req.get_mut("arguments").and_then(Value::as_object_mut) else {
            return true;
        };
        let Some(prop_name) = args
            .get("ui.property_name")
            .and_then(|v| v.get("value"))
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return true;
        };
        if !cell_editor_host::automation::agent_discovery::is_allowed_ui_widget_property(
            &tag, &prop_name,
        ) {
            let requested = args.get("ui.property_value").cloned();
            ignored.push(IgnoredWriteNotice {
                step_index: step_idx,
                field: prop_name,
                reason: "unknown_field".into(),
                requested,
                applied: None,
            });
            return false;
        }
        return true;
    }

    // `ui.properties_set`: filter out unknown fields and clamp Slider value against min/max.
    let Some(edits) = req
        .get_mut("arguments")
        .and_then(|a| a.get_mut("ui.edits"))
        .and_then(|e| e.get_mut("value"))
        .and_then(Value::as_array_mut)
    else {
        return true;
    };
    let mut tag_cache: BTreeMap<String, String> = BTreeMap::new();
    // Pre-scan per-node min/max/value in this edit batch for Slider range clamping.
    let mut node_props_map: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    for entry in edits.iter() {
        if let Some(obj) = entry.get("value").and_then(Value::as_object)
            && let Some(node_ref) = obj
                .get("ui.node")
                .and_then(|v| v.get("value"))
                .and_then(|v| serde_json::from_value::<SemanticRef>(v.clone()).ok())
            && let Some(prop_name) = obj
                .get("ui.property_name")
                .and_then(|v| v.get("value"))
                .and_then(Value::as_str)
            && let Some(prop_val) = obj.get("ui.property_value")
        {
            node_props_map
                .entry(semantic_ref_id_string(&node_ref))
                .or_default()
                .insert(prop_name.to_owned(), prop_val.clone());
        }
    }

    let mut kept = Vec::with_capacity(edits.len());
    for mut entry in std::mem::take(edits) {
        let mut drop_entry = false;
        if let Some(obj) = entry.get_mut("value").and_then(Value::as_object_mut)
            && let Some(node_ref) = obj
                .get("ui.node")
                .and_then(|v| v.get("value"))
                .and_then(|v| serde_json::from_value::<SemanticRef>(v.clone()).ok())
            && let Some(prop_name) = obj
                .get("ui.property_name")
                .and_then(|v| v.get("value"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        {
            let nid = semantic_ref_id_string(&node_ref);
            let tag = if let Some(cached) = tag_cache.get(&nid) {
                Some(cached.clone())
            } else {
                let fetched = lookup_ui_widget_tag(session, asset, baseline, &node_ref).await;
                if let Some(ref t) = fetched {
                    tag_cache.insert(nid.clone(), t.clone());
                }
                fetched
            };
            if let Some(tag) = tag {
                if !cell_editor_host::automation::agent_discovery::is_allowed_ui_widget_property(
                    &tag, &prop_name,
                ) {
                    ignored.push(IgnoredWriteNotice {
                        step_index: step_idx,
                        field: prop_name,
                        reason: "unknown_field".into(),
                        requested: obj.get("ui.property_value").cloned(),
                        applied: None,
                    });
                    drop_entry = true;
                } else if tag == "Slider"
                    && prop_name == "attribute.value"
                    && let Some(props) = node_props_map.get(&nid)
                    && let Some((requested_num, clamped_num)) = clamp_numeric_range_property(props)
                {
                    ignored.push(IgnoredWriteNotice {
                        step_index: step_idx,
                        field: prop_name,
                        reason: "clamped_to_range".into(),
                        requested: Some(json!(requested_num)),
                        applied: Some(json!(clamped_num)),
                    });
                    obj.insert(
                        "ui.property_value".into(),
                        json!({"kind": "text", "value": clamped_num.to_string()}),
                    );
                }
            }
        }
        if !drop_entry {
            kept.push(entry);
        }
    }
    *edits = kept;
    !edits.is_empty()
}

const MAX_COALESCED_GRAPH_ACTIONS: usize = 256;

fn try_extract_coalesceable_pin_op(
    resolved_cmd: &Value,
) -> Option<(AssetId, SemanticRef, SemanticValue)> {
    if resolved_cmd.get("command").and_then(Value::as_str) != Some("apply_semantic_action") {
        return None;
    }
    let asset: AssetId = serde_json::from_value(resolved_cmd.get("asset")?.clone()).ok()?;
    let req_obj = resolved_cmd.get("request")?.as_object()?;
    if req_obj.get("dry_run").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    if req_obj
        .get("expected_revision")
        .is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let op = req_obj.get("operation")?.as_str()?;
    if !matches!(op, "blueprint.pin_connect" | "blueprint.pin_disconnect") {
        return None;
    }
    let pin_ref: SemanticRef = serde_json::from_value(req_obj.get("target")?.clone()).ok()?;
    if pin_ref.kind.as_str() != "blueprint.pin" {
        return None;
    }
    let SemanticIdentity::DocumentPath { document, path } = &pin_ref.identity else {
        return None;
    };
    let path_str = path.as_str();
    if !path_str.starts_with("behavior/") {
        return None;
    }
    let (graph_path, _) = path_str.split_once("/nodes/")?;
    let graph_ref = SemanticRef {
        kind: semantic_name("blueprint.graph").ok()?,
        identity: SemanticIdentity::DocumentPath {
            document: *document,
            path: cell_semantics::SemanticPath::new(graph_path).ok()?,
        },
    };
    let args: BTreeMap<cell_semantics::SemanticName, SemanticValue> =
        serde_json::from_value(req_obj.get("arguments")?.clone()).ok()?;
    let mut action_map = BTreeMap::new();
    action_map.insert(
        semantic_name("behavior.operation").ok()?,
        SemanticValue::Text(op.to_owned()),
    );
    action_map.insert(
        semantic_name("behavior.target").ok()?,
        SemanticValue::Reference(Box::new(pin_ref)),
    );
    action_map.insert(
        semantic_name("behavior.arguments").ok()?,
        SemanticValue::Object(args),
    );
    Some((asset, graph_ref, SemanticValue::Object(action_map)))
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

    let revision_before = project_rev.value();
    let project_id = session.manifest().project_id;
    let idem_key = request.idempotency_key.clone();
    let return_projection = request.return_projection;

    let mut baselines: BTreeMap<AssetId, ProjectDocumentBaseline> = BTreeMap::new();
    let mut doc_rev_before: Option<u64> = None;
    let mut doc_rev_after: Option<u64> = None;
    let mut outputs: BTreeMap<String, Value> = BTreeMap::new();
    let mut step_summaries: Vec<Value> = Vec::with_capacity(request.steps.len());
    let mut applied_doc_steps: Vec<AssetId> = Vec::new();
    let mut created_all: Vec<NormalizedChange> = Vec::new();
    let mut affected_batches: Vec<Vec<NormalizedChange>> = Vec::new();
    let mut ignored: Vec<IgnoredWriteNotice> = Vec::new();
    let mut touched_ui_assets: BTreeSet<AssetId> = BTreeSet::new();
    let mut coalesce_capable_assets: BTreeSet<AssetId> = BTreeSet::new();

    let steps = request.steps;
    let mut idx = 0usize;
    while idx < steps.len() {
        let step_label = steps[idx]
            .id
            .clone()
            .unwrap_or_else(|| format!("step_{idx}"));
        let mut resolved_cmd = resolve_step_value(&steps[idx].command, &outputs, idx)?;

        // Fast-path coalescing: fold consecutive `blueprint.pin_connect` / `blueprint.pin_disconnect`
        // steps targeting the same embedded `(asset, blueprint.graph)` into ONE transactional
        // `behavior.graph_actions` document command, eliminating N× per-wire persistence overhead.
        if steps[idx].command_id.is_none()
            && let Some((c_asset, c_graph_ref, first_action)) =
                try_extract_coalesceable_pin_op(&resolved_cmd)
        {
            let mut actions = vec![first_action];
            let mut end = idx + 1;
            while end < steps.len()
                && actions.len() < MAX_COALESCED_GRAPH_ACTIONS
                && steps[end].command_id.is_none()
            {
                let Ok(next_resolved) = resolve_step_value(&steps[end].command, &outputs, end)
                else {
                    break;
                };
                let Some((n_asset, n_graph_ref, next_action)) =
                    try_extract_coalesceable_pin_op(&next_resolved)
                else {
                    break;
                };
                if n_asset != c_asset || n_graph_ref != c_graph_ref {
                    break;
                }
                actions.push(next_action);
                end += 1;
            }
            if actions.len() >= 2 {
                let baseline = if let Some(b) = baselines.get(&c_asset).copied() {
                    b
                } else {
                    let doc = session.open_document(c_asset).await?;
                    if matches!(&doc.asset.kind, db::AssetKind::Custom(k) if k == "ui") {
                        touched_ui_assets.insert(c_asset);
                        coalesce_capable_assets.insert(c_asset);
                    } else if matches!(&doc.asset.kind, db::AssetKind::Scene) {
                        coalesce_capable_assets.insert(c_asset);
                    }
                    if doc_rev_before.is_none() {
                        doc_rev_before = Some(doc.baseline.document_revision());
                    }
                    baselines.insert(c_asset, doc.baseline);
                    doc.baseline
                };
                if coalesce_capable_assets.contains(&c_asset) {
                let req_id: cell_semantics::SemanticRequestId = if let Some(key) = idem_key.as_deref() {
                    format!(
                        "semreq:{}",
                        derive_idempotent_uuid("batch_req", project_id, key, idx)
                    )
                    .parse()
                    .expect("valid deterministic request id")
                } else {
                    next_request_id()
                };
                let cmd_id = if let Some(key) = idem_key.as_deref() {
                    format!(
                        "projectcmd:{}",
                        derive_idempotent_uuid("batch_cmd", project_id, key, idx)
                    )
                    .parse()
                    .expect("valid deterministic command id")
                } else {
                    next_command_id()
                };
                let def_id_hint = extract_def_id_from_ref(&c_graph_ref);
                let mut graph_args = BTreeMap::new();
                graph_args.insert(
                    semantic_name("behavior.actions")?,
                    SemanticValue::List(actions),
                );
                let coalesced_cmd = ProjectCommand::ApplySemanticAction {
                    asset: c_asset,
                    request: cell_semantics::SemanticActionRequest {
                        request_id: req_id,
                        target: c_graph_ref,
                        operation: semantic_name("behavior.graph_actions")?,
                        arguments: graph_args,
                        expected_revision: Some(baseline.document_revision()),
                        dry_run: false,
                    },
                };
                let exec_res: Result<(ProjectCommandResult, ProjectDocumentBaseline), BridgeError> =
                    match session
                        .prepare_document_command(baseline, cmd_id, coalesced_cmd)
                        .await
                    {
                        Ok(plan) => match session.apply_prepared_document_command(plan).await {
                            Ok(receipt) => Ok((receipt.result, receipt.baseline)),
                            Err(err) => Err(err.into()),
                        },
                        Err(err) => Err(err.into()),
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
                                    Ok(plan) => {
                                        match session.apply_prepared_document_command(plan).await {
                                            Ok(receipt) => {
                                                project_rev = receipt.result.revision;
                                                baselines.insert(undo_asset, receipt.baseline);
                                                let _ = ack_step(&session, receipt.result).await;
                                                rolled_back += 1;
                                            }
                                            Err(_) => break,
                                        }
                                    }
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
                                "command.batch coalesced pin steps `{step_label}`..index {} failed after {idx} completed step(s) at project_revision {}: {}{rollback_note}",
                                end - 1,
                                project_rev.value(),
                                err.message
                            ),
                        ));
                    }
                };
                project_rev = result.revision;
                baselines.insert(c_asset, next_baseline);
                applied_doc_steps.push(c_asset);
                doc_rev_after = Some(next_baseline.document_revision());

                let step_changes = extract_normalized_changes_from_result(
                    c_asset,
                    &result,
                    def_id_hint.as_deref(),
                    Some(idx),
                );
                let step_affected: Vec<NormalizedChange> =
                    step_changes.into_iter().filter(|c| c.op != "added").collect();
                if !step_affected.is_empty() {
                    affected_batches.push(step_affected);
                }
                ack_step(&session, result).await?;

                for j in idx..end {
                    let j_label = steps[j]
                        .id
                        .clone()
                        .unwrap_or_else(|| format!("step_{j}"));
                    let mut j_summary = json!({
                        "id": j_label,
                        "status": "applied",
                        "project_revision": project_rev,
                        "asset": c_asset,
                        "document_revision": next_baseline.document_revision(),
                        "created": [],
                    });
                    if return_projection != ReturnProjection::Minimal {
                        j_summary["created_by_kind"] = json!({});
                    }
                    if let Some(id) = steps[j].id.clone() {
                        outputs.insert(id, j_summary.clone());
                    }
                    step_summaries.push(j_summary);
                }
                idx = end;
                continue;
                }
            }
        }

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
                if matches!(&doc.asset.kind, db::AssetKind::Custom(k) if k == "ui") {
                    touched_ui_assets.insert(asset);
                    coalesce_capable_assets.insert(asset);
                } else if matches!(&doc.asset.kind, db::AssetKind::Scene) {
                    coalesce_capable_assets.insert(asset);
                }
                if doc_rev_before.is_none() {
                    doc_rev_before = Some(doc.baseline.document_revision());
                }
                baselines.insert(asset, doc.baseline);
                doc.baseline
            };

            // Detect unknown UI fields / clamped Slider values into `ignored` instead of silent drop.
            let should_execute = sanitize_batch_ui_property_step(
                &session,
                asset,
                baseline,
                idx,
                &mut resolved_cmd,
                &mut ignored,
            )
            .await;
            if !should_execute {
                let summary = json!({
                    "id": step_label,
                    "status": "ignored",
                    "project_revision": project_rev,
                    "asset": asset,
                    "document_revision": baseline.document_revision(),
                    "created": [],
                    "created_by_kind": {},
                });
                if let Some(id) = steps[idx].id.clone() {
                    outputs.insert(id, summary.clone());
                }
                step_summaries.push(summary);
                idx += 1;
                continue;
            }

            if let Some(req_obj) = resolved_cmd
                .get_mut("request")
                .and_then(Value::as_object_mut)
            {
                if !req_obj.contains_key("request_id") || req_obj["request_id"].is_null() {
                    let req_id = if let Some(key) = idem_key.as_deref() {
                        format!(
                            "semreq:{}",
                            derive_idempotent_uuid("batch_req", project_id, key, idx)
                        )
                    } else {
                        next_request_id().to_string()
                    };
                    req_obj.insert("request_id".into(), json!(req_id));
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
            normalize_ui_semantic_command_value(&mut resolved_cmd)?;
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
        let cmd_id = steps[idx].command_id.unwrap_or_else(|| {
            if let Some(key) = idem_key.as_deref() {
                format!(
                    "projectcmd:{}",
                    derive_idempotent_uuid("batch_cmd", project_id, key, idx)
                )
                .parse()
                .expect("valid deterministic command id")
            } else {
                next_command_id()
            }
        });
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
            doc_rev_after = Some(b.document_revision());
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

            // Single-source write-context extraction (identical reducer used by `document.diff`).
            let step_changes = extract_normalized_changes_from_result(
                asset,
                &result,
                def_id_hint.as_deref(),
                Some(idx),
            );
            let pins_by_id: BTreeMap<String, Vec<Value>> = summary
                .get("created")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| {
                            let id = e.get("id").and_then(Value::as_str)?.to_owned();
                            let pins = e.get("pins").and_then(Value::as_array)?.clone();
                            Some((id, pins))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut step_affected = Vec::new();
            for mut ch in step_changes {
                if ch.op == "added" {
                    if let Some(pins) = pins_by_id.get(&ch.id) {
                        ch.pins = Some(pins.clone());
                    }
                    created_all.push(ch);
                } else {
                    step_affected.push(ch);
                }
            }
            if !step_affected.is_empty() {
                let updated_pin_map = enrich_affected_blueprint_node_pins(
                    &session,
                    asset,
                    b,
                    &result,
                    def_id_hint.as_deref(),
                    &mut step_affected,
                )
                .await;
                if !updated_pin_map.is_empty() {
                    let affected_json: Vec<Value> = step_affected
                        .iter()
                        .filter(|c| c.pins.is_some())
                        .map(|c| c.to_affected_json(return_projection))
                        .collect();
                    if !affected_json.is_empty() {
                        summary["affected"] = Value::Array(affected_json);
                    }
                }
                affected_batches.push(step_affected);
            }
        }
        ack_step(&session, result).await?;
        if let Some(id) = steps[idx].id.clone() {
            outputs.insert(id, summary.clone());
        }
        if return_projection == ReturnProjection::Minimal {
            compact_step_summary_for_minimal(&mut summary);
        }
        step_summaries.push(summary);
        idx += 1;
    }

    let mut affected_all = fold_normalized_changes(affected_batches);
    // Remove newly created nodes from affected list so created and affected remain cleanly partitioned.
    let created_ids: BTreeSet<String> = created_all.iter().map(|c| c.id.clone()).collect();
    affected_all.retain(|c| !created_ids.contains(&c.id));

    if return_projection == ReturnProjection::Bounds {
        for asset in &touched_ui_assets {
            let bounds_map = compute_ui_bounds_map(&session, *asset).await;
            attach_bounds_to_changes(&mut created_all, &bounds_map);
            attach_bounds_to_changes(&mut affected_all, &bounds_map);
        }
    }

    let created_json: Vec<Value> = created_all
        .iter()
        .map(|c| c.to_created_json(return_projection))
        .collect();
    let affected_json: Vec<Value> = affected_all
        .iter()
        .map(|c| c.to_affected_json(return_projection))
        .collect();

    let state = session.state()?;
    let mut reply = json!({
        "project": project_id,
        "revision_before": revision_before,
        "revision_after": project_rev,
        "project_revision": project_rev,
        "completed_steps": step_summaries.len(),
        "created": created_json,
        "affected": affected_json,
        "ignored": ignored,
        "diagnostics": [],
        "return_projection": return_projection.as_str(),
        "steps": step_summaries,
        "outputs": outputs,
        "recovery_synced": state.recovery_synced,
        "saved_through": state.saved_through,
        "dirty": state.dirty,
    });
    if let Some(b) = doc_rev_before {
        reply["document_revision_before"] = json!(b);
    }
    if let Some(a) = doc_rev_after {
        reply["document_revision_after"] = json!(a);
    }
    Ok(reply)
}

async fn execute_single_command_in_session(
    session: ProjectDocumentProjectHandle,
    expected_revision: u64,
    command_id: Option<ProjectCommandId>,
    mut command_val: Value,
    idempotency_key: Option<String>,
    return_projection: ReturnProjection,
) -> Reply {
    let project_id = session.manifest().project_id;
    normalize_ui_semantic_command_value(&mut command_val)?;
    let command: ProjectCommand =
        serde_json::from_value(command_val).map_err(|err| invalid(err.to_string()))?;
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
        return Err(BridgeError::unsupported(
            "command unavailable for local document projects",
        ));
    }
    let revision = ProjectRevision::new(expected_revision);
    let cmd_id = command_id.unwrap_or_else(|| {
        if let Some(key) = idempotency_key.as_deref() {
            format!(
                "projectcmd:{}",
                derive_idempotent_uuid("exec_cmd", project_id, key, 0)
            )
            .parse()
            .expect("valid deterministic command id")
        } else {
            next_command_id()
        }
    });
    let ticket = session.project_command_result_ticket(revision, cmd_id, &command)?;
    let def_id_hint = match &command {
        ProjectCommand::ApplySemanticAction { request, .. } => {
            extract_def_id_from_ref(&request.target)
        }
        _ => None,
    };
    let mut doc_rev_before = None;
    let mut touched_ui_asset = None;
    let (result, baseline, semantic_asset) =
        if let ProjectCommand::ApplySemanticAction { asset, request } = command {
            if request.expected_revision.is_none() {
                return Err(invalid(
                    "semantic command requires the original document revision",
                ));
            }
            let doc = session.open_document(asset).await?;
            if doc.baseline.project_revision() != revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "document project revision changed",
                ));
            }
            doc_rev_before = Some(doc.baseline.document_revision());
            if matches!(&doc.asset.kind, db::AssetKind::Custom(k) if k == "ui") {
                touched_ui_asset = Some(asset);
            }
            let plan = session
                .prepare_document_command(
                    doc.baseline,
                    cmd_id,
                    ProjectCommand::ApplySemanticAction { asset, request },
                )
                .await?;
            let receipt = session.apply_prepared_document_command(plan).await?;
            (receipt.result, Some(receipt.baseline), Some(asset))
        } else {
            (
                session
                    .execute_project_command(revision, cmd_id, command)
                    .await?,
                None,
                None,
            )
        };

    let mut created_changes = Vec::new();
    let mut affected_changes = Vec::new();
    if let (Some(asset), Some(b)) = (semantic_asset, baseline) {
        let mut summary = build_step_output(
            "execute",
            &result,
            Some(asset),
            Some(b),
            def_id_hint.as_deref(),
        );
        enrich_created_blueprint_members(
            &session,
            asset,
            b,
            &result,
            def_id_hint.as_deref(),
            &mut summary,
        )
        .await;
        let pins_by_id: BTreeMap<String, Vec<Value>> = summary
            .get("created")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| {
                        let id = e.get("id").and_then(Value::as_str)?.to_owned();
                        let pins = e.get("pins").and_then(Value::as_array)?.clone();
                        Some((id, pins))
                    })
                    .collect()
            })
            .unwrap_or_default();
        for mut ch in extract_normalized_changes_from_result(
            asset,
            &result,
            def_id_hint.as_deref(),
            Some(0),
        ) {
            if ch.op == "added" {
                if let Some(pins) = pins_by_id.get(&ch.id) {
                    ch.pins = Some(pins.clone());
                }
                created_changes.push(ch);
            } else {
                affected_changes.push(ch);
            }
        }
        if !affected_changes.is_empty() {
            let _ = enrich_affected_blueprint_node_pins(
                &session,
                asset,
                b,
                &result,
                def_id_hint.as_deref(),
                &mut affected_changes,
            )
            .await;
        }
        if return_projection == ReturnProjection::Bounds
            && let Some(ui_asset) = touched_ui_asset
        {
            let bounds_map = compute_ui_bounds_map(&session, ui_asset).await;
            attach_bounds_to_changes(&mut created_changes, &bounds_map);
            attach_bounds_to_changes(&mut affected_changes, &bounds_map);
        }
    }

    let result_clone = result.clone();
    ack_step(&session, result).await?;
    let state = session.state()?;
    let mut value = json!({
        "project": project_id,
        "revision_before": expected_revision,
        "revision_after": result_clone.revision,
        "project_revision": result_clone.revision,
        "command": result_clone,
        "result_ticket": ticket,
        "created": created_changes.iter().map(|c| c.to_created_json(return_projection)).collect::<Vec<_>>(),
        "affected": affected_changes.iter().map(|c| c.to_affected_json(return_projection)).collect::<Vec<_>>(),
        "ignored": [],
        "diagnostics": [],
        "return_projection": return_projection.as_str(),
        "recovery_synced": state.recovery_synced,
        "saved_through": state.saved_through,
        "dirty": state.dirty,
    });
    if let Some(b) = baseline {
        value["asset"] = json!(b.asset());
        value["document_revision"] = json!(b.document_revision());
        value["document_revision_after"] = json!(b.document_revision());
    }
    if let Some(before) = doc_rev_before {
        value["document_revision_before"] = json!(before);
    }
    Ok(value)
}

async fn resolve_embedded_def_id_hint(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    entries: &[cell_project::DocumentRevisionDiffEntry],
) -> Option<String> {
    let touches_attachment = entries.iter().any(|entry| {
        entry.diff.changes.iter().any(|ch| match ch {
            SemanticChange::PropertyChanged {
                property,
                before,
                after,
                ..
            } if property.as_str() == "ui.authoring_record" => [after.as_ref(), before.as_ref()]
                .into_iter()
                .flatten()
                .any(|sv| {
                    matches!(sv, SemanticValue::Text(raw) if raw.contains("\"attachment\""))
                }),
            _ => false,
        })
    });
    if !touches_attachment {
        return None;
    }
    if let Ok(def_kind) = semantic_name("blueprint.definition") {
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
        if let Ok(view) = session.query_document(baseline, query).await
            && let Some(def_id) = view
                .snapshot
                .nodes
                .iter()
                .find_map(|node| extract_def_id_from_ref(&node.reference))
        {
            return Some(def_id);
        }
    }
    // Fallback: inspect raw attachment birth/death records inside entries if attachment is no longer live.
    for entry in entries {
        for ch in &entry.diff.changes {
            if let SemanticChange::PropertyChanged {
                property,
                before,
                after,
                ..
            } = ch
                && property.as_str() == "ui.authoring_record"
            {
                for sv in [after.as_ref(), before.as_ref()].into_iter().flatten() {
                    if let SemanticValue::Text(raw) = sv
                        && let Ok(parsed) = serde_json::from_str::<Value>(raw)
                        && let Some(def_id) = parsed
                            .pointer("/value/source/definition/id")
                            .and_then(Value::as_str)
                    {
                        return Some(def_id.to_owned());
                    }
                }
            }
        }
    }
    None
}

async fn execute_document_diff(
    session: ProjectDocumentProjectHandle,
    request: DocumentDiffRequest,
) -> Reply {
    let doc = session.open_document(request.asset).await?;
    let range = session.document_revision_diffs(request.asset, request.since_revision)?;
    match range {
        DocumentRevisionDiffRange::RevisionTooOld {
            requested_revision,
            earliest_available_revision,
            current_document_revision,
            current_project_revision,
        } => Err(BridgeError::new(
            "revision_too_old",
            format!(
                "requested since_revision {requested_revision} is outside retained diff window [{earliest_available_revision}..={current_document_revision}] (project_revision={}). Recovery: call `document.tree_summary` (or `agent.query` for targeted scope) to re-sync at revision {current_document_revision}, then resume `document.diff` from that watermark.",
                current_project_revision.value()
            ),
        )),
        DocumentRevisionDiffRange::UpToDate {
            current_document_revision,
            current_project_revision,
        } => {
            let mut reply = json!({
                "project": session.manifest().project_id,
                "asset": request.asset,
                "revision": current_document_revision,
                "document_revision": current_document_revision,
                "project_revision": current_project_revision,
                "base_revision": request.since_revision,
                "changes": [],
                "total_changes": 0,
                "truncated": false,
                "next_cursor": Value::Null,
            });
            let approx_bytes = serde_json::to_vec(&reply).map(|b| b.len()).unwrap_or(0);
            reply["approx_bytes"] = json!(approx_bytes);
            Ok(reply)
        }
        DocumentRevisionDiffRange::Entries {
            base_revision,
            current_document_revision,
            current_project_revision,
            entries,
        } => {
            let resolved_def_id = resolve_embedded_def_id_hint(&session, request.asset, doc.baseline, &entries).await;
            let mut changes = fold_diff_entries_for_range(
                request.asset,
                &entries,
                resolved_def_id.as_deref(),
            );
            // Attach pins for newly added blueprint nodes when projection != minimal.
            if request.projection != ReturnProjection::Minimal {
                let bp_refs: Vec<SemanticRef> = changes
                    .iter()
                    .filter(|c| c.op == "added" && c.kind == "blueprint.node")
                    .map(|c| c.reference.clone())
                    .collect();
                if !bp_refs.is_empty() {
                    let pins_by_node = fetch_pins_for_blueprint_nodes(
                        &session,
                        request.asset,
                        doc.baseline,
                        &bp_refs,
                    )
                    .await;
                    for ch in &mut changes {
                        if ch.op == "added"
                            && let Some(pins) = pins_by_node.get(&ch.id)
                        {
                            ch.pins = Some(pins.clone());
                        }
                    }
                }
            }
            if request.projection == ReturnProjection::Bounds
                && matches!(&doc.asset.kind, db::AssetKind::Custom(k) if k == "ui")
            {
                let bounds_map = compute_ui_bounds_map(&session, request.asset).await;
                attach_bounds_to_changes(&mut changes, &bounds_map);
            }
            changes = filter_changes_by_intent_and_fields(
                changes,
                request.intent.as_deref(),
                request.fields.as_deref(),
            );
            let total_changes = changes.len();
            let offset = request.cursor.unwrap_or(0);
            if offset > total_changes {
                return Err(invalid("diff cursor offset out of range"));
            }
            let mut page_items = Vec::new();
            let mut bytes = 256usize;
            for ch in changes.iter().skip(offset).take(request.limit) {
                let val = ch.to_diff_change_json(request.projection);
                let item_bytes = serde_json::to_vec(&val).map(|b| b.len()).unwrap_or(256);
                if !page_items.is_empty() && bytes + item_bytes > request.max_bytes {
                    break;
                }
                bytes += item_bytes;
                page_items.push(val);
            }
            let next_offset = offset + page_items.len();
            let truncated = next_offset < total_changes;
            let next_cursor = truncated.then(|| format!("offset:{next_offset}"));
            let mut reply = json!({
                "project": session.manifest().project_id,
                "asset": request.asset,
                "revision": current_document_revision,
                "document_revision": current_document_revision,
                "project_revision": current_project_revision,
                "base_revision": base_revision,
                "changes": page_items,
                "total_changes": total_changes,
                "truncated": truncated,
                "next_cursor": next_cursor,
            });
            let approx_bytes = serde_json::to_vec(&reply).map(|b| b.len()).unwrap_or(0);
            reply["approx_bytes"] = json!(approx_bytes);
            Ok(reply)
        }
    }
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
                            "author_name": node.label,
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
                    "author_name": widget.label,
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
                "author_name": member.label,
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
        .find(|seg| seg.starts_with("bpdefinition:") || seg.starts_with("bpdef:"))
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
                .find(|v| v.starts_with("bpdefinition:") || v.starts_with("bpdef:"))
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
                "local" => raw_id.as_array().and_then(|arr| {
                    let graph_id = arr.first()?.as_str()?;
                    let local_id = arr.get(1)?.as_str()?;
                    let label = value_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(local_id)
                        .to_owned();
                    Some(RawUiEmbeddedBlueprintMember {
                        sem_kind: "blueprint.local",
                        member_kind: "locals",
                        graph_id: Some(graph_id.to_owned()),
                        member_id: local_id.to_owned(),
                        label,
                    })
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
                "behavior/{def_id}/graphs/{graph_id}/{}/{}",
                member.member_kind, member.member_id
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
                        "behavior/{effective_def_id}/graphs/{graph_id}/{}/{}",
                        member.member_kind, member.member_id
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
                    "author_name": member.label,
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

    // Attach pins (ref, id, name, port_key, label, direction, type) for ALL created blueprint.node entries.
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
    if node_refs.is_empty() {
        return;
    }
    // Fast path: extract pins directly from ui.authoring_record in `result.diff` for both
    // dynamic-signature nodes (`dynamic_pins`) and static-signature nodes (`template` +
    // `format_text_arguments`) in O(1) without full-document snapshot rebuilds. Fall back
    // to query_document only for nodes whose pins are not present in the diff (e.g.
    // standalone blueprints or custom dynamic layouts).
    let mut pins_by_node = extract_pins_from_authoring_diff(asset, result, def_id_hint);
    let missing_refs: Vec<SemanticRef> = node_refs
        .iter()
        .filter(|r| !pins_by_node.contains_key(&semantic_ref_id_string(r)))
        .cloned()
        .collect();
    if !missing_refs.is_empty() {
        let fetched =
            fetch_pins_for_blueprint_nodes(session, asset, baseline, &missing_refs).await;
        for (k, v) in fetched {
            pins_by_node.entry(k).or_insert(v);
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

fn parent_node_ref_from_pin_ref(pin_ref: &SemanticRef) -> Option<SemanticRef> {
    let SemanticIdentity::DocumentPath { document, path } = &pin_ref.identity else {
        return None;
    };
    let (node_path, _) = path.as_str().rsplit_once("/pin/")?;
    let kind = SemanticName::new("blueprint.node").ok()?;
    let parsed_path = SemanticPath::new(node_path).ok()?;
    Some(SemanticRef::document_path(kind, *document, parsed_path))
}

/// Extract pin metadata directly from `ui.authoring_record` diff entries for both
/// dynamic-signature nodes (`dynamic_pins` + `pins`) and static-signature nodes
/// (`template` + `format_text_arguments` + `pins`), avoiding expensive full-document
/// `query_document` snapshot rebuilds during large `command.batch` writes.
fn extract_pins_from_authoring_diff(
    asset: AssetId,
    result: &ProjectCommandResult,
    def_id_hint: Option<&str>,
) -> BTreeMap<String, Vec<Value>> {
    let mut out = BTreeMap::new();
    let doc_id = asset.into_raw();
    for change in &result.diff.changes {
        let ProjectChange::Semantic { diff, .. } = change else {
            continue;
        };
        for sem in &diff.changes {
            let SemanticChange::PropertyChanged {
                property,
                after: Some(SemanticValue::Text(after_raw)),
                ..
            } = sem
            else {
                continue;
            };
            if property.as_str() != "ui.authoring_record" {
                continue;
            }
            let Ok(after_json) = serde_json::from_str::<Value>(after_raw) else {
                continue;
            };
            if after_json.pointer("/record/presence").and_then(Value::as_str) != Some("present") {
                continue;
            }
            let Some(path) = after_json.get("path").and_then(Value::as_array) else {
                continue;
            };
            if path
                .first()
                .and_then(|s| s.get("value"))
                .and_then(Value::as_str)
                != Some("attachment")
            {
                continue;
            }
            let Some(member_obj) = path
                .last()
                .and_then(|s| s.get("value"))
                .and_then(Value::as_object)
            else {
                continue;
            };
            let Some(node_arr) = member_obj.get("node").and_then(Value::as_array) else {
                continue;
            };
            let (Some(graph_id), Some(node_id)) = (
                node_arr.first().and_then(Value::as_str),
                node_arr.get(1).and_then(Value::as_str),
            ) else {
                continue;
            };
            let Some(def_id) = path
                .iter()
                .filter_map(|s| s.get("value").and_then(Value::as_str))
                .find(|v| v.starts_with("bpdefinition:") || v.starts_with("bpdef:"))
                .or(def_id_hint)
            else {
                continue;
            };
            let record_val = after_json.pointer("/record/value").unwrap_or(&Value::Null);
            let value_obj = record_val.get("value").unwrap_or(record_val);
            let Some(pin_ids) = value_obj.get("pins").and_then(Value::as_array) else {
                continue;
            };
            let dynamic_pins = value_obj.get("dynamic_pins").and_then(Value::as_array);
            let node_path = format!("behavior/{def_id}/graphs/{graph_id}/nodes/{node_id}");
            // Newly created unbound dynamic-signature nodes (e.g. GetVariable/SetVariable/GetLocal/SetLocal/CallFunction)
            // legitimately have zero pins until bound via `blueprint.property_set`. Record `[]` so the caller does not
            // fall back to a full-document `query_document` scan for every unbound node creation.
            if pin_ids.is_empty() && dynamic_pins.is_none_or(|dp| dp.is_empty()) {
                out.insert(format!("{doc_id}/{node_path}"), Vec::new());
                continue;
            }
            let mut pins = Vec::with_capacity(pin_ids.len());
            let mut valid = true;

            if let Some(dynamic_pins) = dynamic_pins.filter(|dp| !dp.is_empty()) {
                if pin_ids.len() != dynamic_pins.len() {
                    continue;
                }
                for (pid_val, dp_val) in pin_ids.iter().zip(dynamic_pins.iter()) {
                    let (Some(pid), Some(port_key), Some(dir), Some(ty_raw)) = (
                        pid_val.as_str(),
                        dp_val.get("id").and_then(Value::as_str),
                        dp_val.get("direction").and_then(Value::as_str),
                        dp_val.get("data_type").and_then(Value::as_str),
                    ) else {
                        valid = false;
                        break;
                    };
                    let (Ok(pin_kind), Ok(pin_path)) = (
                        SemanticName::new("blueprint.pin"),
                        SemanticPath::new(format!("{node_path}/pin/{pid}")),
                    ) else {
                        valid = false;
                        break;
                    };
                    let pin_ref = SemanticRef::document_path(pin_kind, doc_id, pin_path);
                    let label = dp_val
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or(port_key);
                    let wire_ty =
                        cell_editor_host::automation::agent_discovery::canonical_wire_type_name(
                            ty_raw,
                        );
                    pins.push(json!({
                        "id": semantic_ref_id_string(&pin_ref),
                        "ref": pin_ref,
                        "label": label,
                        "direction": dir,
                        "port_key": port_key,
                        "name": port_key,
                        "type": wire_ty,
                        "wire_type": wire_ty,
                    }));
                }
            } else {
                let Some(template_name) = value_obj.get("template").and_then(Value::as_str) else {
                    continue;
                };
                let format_args = value_obj
                    .get("format_text_arguments")
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as usize;
                let Some(static_pins) =
                    cell_editor_host::automation::agent_discovery::static_node_pins_for_template(
                        template_name,
                        format_args,
                    )
                else {
                    continue;
                };
                if pin_ids.len() != static_pins.len() {
                    continue;
                }
                for (pid_val, (port_key, label, dir, wire_ty)) in
                    pin_ids.iter().zip(static_pins.into_iter())
                {
                    let Some(pid) = pid_val.as_str() else {
                        valid = false;
                        break;
                    };
                    let (Ok(pin_kind), Ok(pin_path)) = (
                        SemanticName::new("blueprint.pin"),
                        SemanticPath::new(format!("{node_path}/pin/{pid}")),
                    ) else {
                        valid = false;
                        break;
                    };
                    let pin_ref = SemanticRef::document_path(pin_kind, doc_id, pin_path);
                    let effective_label = if label.is_empty() { port_key } else { label };
                    pins.push(json!({
                        "id": semantic_ref_id_string(&pin_ref),
                        "ref": pin_ref,
                        "label": effective_label,
                        "direction": dir,
                        "port_key": port_key,
                        "name": port_key,
                        "type": wire_ty,
                        "wire_type": wire_ty,
                    }));
                }
            }

            if valid && !pins.is_empty() {
                sort_pins_deterministically(&mut pins);
                out.insert(format!("{doc_id}/{node_path}"), pins);
            }
        }
    }
    out
}

/// For any modified `blueprint.node` (e.g. after `blueprint.property_set` updates
/// `blueprint.symbol`, `blueprint.expression`, or `blueprint.arguments`) or any
/// `blueprint.pin` change whose parent node is already tracked in `affected`,
/// fetch the node's refreshed pins and attach them directly so callers don't need
/// a follow-up `agent.query`.
async fn enrich_affected_blueprint_node_pins(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    result: &ProjectCommandResult,
    def_id_hint: Option<&str>,
    affected: &mut [NormalizedChange],
) -> BTreeMap<String, Vec<Value>> {
    let mut node_refs_by_id: BTreeMap<String, SemanticRef> = BTreeMap::new();
    for ch in affected.iter() {
        if ch.kind == "blueprint.node" && ch.op != "deleted" {
            node_refs_by_id
                .entry(ch.id.clone())
                .or_insert_with(|| ch.reference.clone());
        } else if ch.kind == "blueprint.pin"
            && let Some(parent_ref) = parent_node_ref_from_pin_ref(&ch.reference)
        {
            node_refs_by_id
                .entry(semantic_ref_id_string(&parent_ref))
                .or_insert(parent_ref);
        }
    }
    if node_refs_by_id.is_empty() {
        return BTreeMap::new();
    }
    let mut pins_by_node = extract_pins_from_authoring_diff(asset, result, def_id_hint);
    let missing_refs: Vec<SemanticRef> = node_refs_by_id
        .iter()
        .filter(|(id, _)| !pins_by_node.contains_key(*id))
        .map(|(_, r)| r.clone())
        .collect();
    if !missing_refs.is_empty() {
        let fetched =
            fetch_pins_for_blueprint_nodes(session, asset, baseline, &missing_refs).await;
        for (k, v) in fetched {
            pins_by_node.entry(k).or_insert(v);
        }
    }
    if pins_by_node.is_empty() {
        return pins_by_node;
    }
    for ch in affected.iter_mut() {
        if ch.kind == "blueprint.node"
            && let Some(pins) = pins_by_node.get(&ch.id)
        {
            ch.pins = Some(pins.clone());
        }
    }
    pins_by_node
}

fn parent_graph_ref_from_node_ref(node_ref: &SemanticRef) -> Option<SemanticRef> {
    let SemanticIdentity::DocumentPath { document, path } = &node_ref.identity else {
        return None;
    };
    let (graph_path, _) = path.as_str().rsplit_once("/nodes/")?;
    let kind = SemanticName::new("blueprint.graph").ok()?;
    let parsed_path = SemanticPath::new(graph_path).ok()?;
    Some(SemanticRef::document_path(kind, *document, parsed_path))
}

fn pin_node_to_json(pin: &SemanticNode) -> Value {
    let mut obj = Map::new();
    obj.insert("id".into(), json!(semantic_ref_id_string(&pin.reference)));
    obj.insert("ref".into(), json!(pin.reference));
    obj.insert("label".into(), json!(pin.label));
    if let Some(dir) = semantic_prop_text(pin, "blueprint.port_direction") {
        obj.insert("direction".into(), json!(dir));
    }
    if let Some(key) = semantic_prop_text(pin, "blueprint.port_key") {
        obj.insert("port_key".into(), json!(key));
        obj.insert("name".into(), json!(key));
    }
    if let Some(ty) = semantic_prop_text(pin, "blueprint.port_type") {
        let wire_ty = cell_editor_host::automation::agent_discovery::canonical_wire_type_name(ty);
        obj.insert("type".into(), json!(wire_ty));
        obj.insert("wire_type".into(), json!(wire_ty));
    }
    Value::Object(obj)
}

fn sort_pins_deterministically(pins: &mut [Value]) {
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
}

async fn fetch_pins_for_blueprint_nodes(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    baseline: ProjectDocumentBaseline,
    node_refs: &[SemanticRef],
) -> BTreeMap<String, Vec<Value>> {
    let mut pins_by_node: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    if node_refs.is_empty() {
        return pins_by_node;
    }

    // Note: pin SemanticNode.kind is type-specific (e.g. blueprint.pin.flow/data),
    // while pin.reference.kind is always "blueprint.pin", so keep `kinds` empty and
    // filter by `reference.kind == "blueprint.pin"`.
    // Group lookups by parent graph so a batch creating/updating N nodes in the same graph
    // issues 1 graph-scoped query per graph instead of N full-document snapshot rebuilds.
    let mut by_graph: BTreeMap<String, (SemanticRef, BTreeSet<String>)> = BTreeMap::new();
    let mut ungrouped: Vec<&SemanticRef> = Vec::new();
    for node_ref in node_refs {
        if let Some(graph_ref) = parent_graph_ref_from_node_ref(node_ref) {
            let gid = semantic_ref_id_string(&graph_ref);
            by_graph
                .entry(gid)
                .or_insert_with(|| (graph_ref, BTreeSet::new()))
                .1
                .insert(semantic_ref_id_string(node_ref));
        } else {
            ungrouped.push(node_ref);
        }
    }

    for (_, (graph_ref, wanted_ids)) in by_graph {
        // Single-node requests keep the narrowest node scope.
        let scope = if wanted_ids.len() == 1 {
            let target_id = wanted_ids.iter().next().expect("single wanted id");
            node_refs
                .iter()
                .find(|r| &semantic_ref_id_string(r) == target_id)
                .cloned()
                .unwrap_or(graph_ref)
        } else {
            graph_ref
        };
        let mut cursor: Option<String> = None;
        for _ in 0..8 {
            let query = ProjectDomainQuery {
                schema_version: SEMANTIC_SCHEMA_VERSION,
                asset,
                query: SemanticQuery {
                    scope: Some(scope.clone()),
                    kinds: BTreeSet::new(),
                    include_descendants: true,
                    cursor: cursor.clone(),
                    limit: Some(if wanted_ids.len() == 1 { 128 } else { 4096 }),
                },
            };
            let Ok(view) = session.query_document(baseline, query).await else {
                break;
            };
            for pin in &view.snapshot.nodes {
                if pin.reference.kind.as_str() != "blueprint.pin" {
                    continue;
                }
                if let Some(parent_ref) = parent_node_ref_from_pin_ref(&pin.reference) {
                    let parent_id = semantic_ref_id_string(&parent_ref);
                    if wanted_ids.contains(&parent_id) {
                        pins_by_node
                            .entry(parent_id)
                            .or_default()
                            .push(pin_node_to_json(pin));
                    }
                }
            }
            match view.snapshot.next_cursor {
                Some(next) if wanted_ids.len() > 1 => cursor = Some(next),
                _ => break,
            }
        }
    }

    for node_ref in ungrouped {
        let query = ProjectDomainQuery {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            asset,
            query: SemanticQuery {
                scope: Some(node_ref.clone()),
                kinds: BTreeSet::new(),
                include_descendants: true,
                cursor: None,
                limit: Some(128),
            },
        };
        let Ok(view) = session.query_document(baseline, query).await else {
            continue;
        };
        let pins: Vec<Value> = view
            .snapshot
            .nodes
            .iter()
            .filter(|n| n.reference.kind.as_str() == "blueprint.pin")
            .map(pin_node_to_json)
            .collect();
        if !pins.is_empty() {
            pins_by_node.insert(semantic_ref_id_string(node_ref), pins);
        }
    }

    for pins in pins_by_node.values_mut() {
        sort_pins_deterministically(pins);
    }
    pins_by_node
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

#[cfg(test)]
mod v6_followup_tests {
    use super::*;

    #[test]
    fn normalize_ui_tree_property_maps_eui1227_shorthands() {
        let (k, v) = normalize_ui_tree_property("Frame", "surface", &json!("card; radius=12")).unwrap();
        assert_eq!(k, "attribute.surface");
        assert_eq!(v, json!("card; radius=12"));

        let (k, v) = normalize_ui_tree_property("Frame", "effect", &json!("border-beam(#58a6ff, #bc8cff, 0.35)")).unwrap();
        assert_eq!(k, "attribute.effect");
        assert_eq!(v, json!("border-beam(#58a6ff, #bc8cff, 0.35)"));

        let (k, v) = normalize_ui_tree_property("VBox", "style.classes", &json!(["card", "elevated"])).unwrap();
        assert_eq!(k, "attribute.class");
        assert_eq!(v, json!("card elevated"));

        let (k, v) = normalize_ui_tree_property("MathFormula", "attribute.tex", &json!("x^2 + 1")).unwrap();
        assert_eq!(k, "text");
        assert_eq!(v, json!("x^2 + 1"));
    }

    #[test]
    fn pick_ui_root_ref_never_selects_leaf_label_before_real_root() {
        let asset: AssetId = serde_json::from_value(json!("asset:00000000-0000-4000-8000-000000000001")).unwrap();
        let root_ref = SemanticRef::document_path(
            semantic_name("ui.widget").unwrap(),
            asset.into_raw(),
            SemanticPath::new("ui/widget/uinode:ffffffff-ffff-4fff-8fff-ffffffffffff").unwrap(),
        );
        let label_ref = SemanticRef::document_path(
            semantic_name("ui.widget").unwrap(),
            asset.into_raw(),
            SemanticPath::new("ui/widget/uinode:00000000-0000-4000-8000-000000000001").unwrap(),
        );
        let mk_node = |reference: SemanticRef, label: &str, children: Vec<SemanticRef>| {
            let mut properties = BTreeMap::new();
            properties.insert(
                semantic_name("ui.children").unwrap(),
                cell_semantics::SemanticProperty {
                    value: SemanticValue::List(
                        children
                            .into_iter()
                            .map(|c| SemanticValue::Reference(Box::new(c)))
                            .collect(),
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
            SemanticNode {
                reference,
                kind: semantic_name("ui.widget").unwrap(),
                label: label.to_owned(),
                description: None,
                state: cell_semantics::SemanticState::default(),
                properties,
                relations: Vec::new(),
                affordances: Vec::new(),
                origin: None,
            }
        };
        // Simulate second replace_root where leaf `Label` sorts BEFORE the real root container.
        let nodes = vec![
            mk_node(label_ref.clone(), "Label", vec![]),
            mk_node(root_ref.clone(), "Frame", vec![label_ref.clone()]),
        ];
        assert_eq!(pick_ui_root_ref(&nodes), Some(root_ref.clone()));

        // Also verify root-witness property (`ui.plot_curves`) wins immediately.
        let mut root_with_witness = mk_node(root_ref.clone(), "Frame", vec![]);
        root_with_witness.properties.insert(
            semantic_name("ui.plot_curves").unwrap(),
            cell_semantics::SemanticProperty {
                value: SemanticValue::List(vec![]),
                mutable: false,
                sensitive: false,
            },
        );
        let nodes2 = vec![mk_node(label_ref, "Label", vec![]), root_with_witness];
        assert_eq!(pick_ui_root_ref(&nodes2), Some(root_ref));
    }

    #[test]
    fn compact_step_summary_for_minimal_trims_nested_pins_and_verbose_fields() {
        let mut step = json!({
            "id": "add_node",
            "status": "applied",
            "created_by_kind": { "blueprint.node": [{ "id": "bpnode:1" }] },
            "created": [{
                "id": "bpnode:1",
                "kind": "blueprint.node",
                "author_name": "Add",
                "label": "Add",
                "parent_ref": { "kind": "blueprint.graph" },
                "pins": [
                    {
                        "direction": "input",
                        "id": "bppin:10",
                        "label": "A",
                        "name": "a",
                        "port_key": "a",
                        "ref": { "kind": "blueprint.pin", "id": "bppin:10" },
                        "type": "number",
                        "wire_type": "Float64"
                    },
                    {
                        "direction": "output",
                        "id": "bppin:11",
                        "label": "Result",
                        "name": "result",
                        "port_key": "result",
                        "ref": { "kind": "blueprint.pin", "id": "bppin:11" },
                        "type": "number",
                        "wire_type": "Float64"
                    }
                ]
            }],
            "affected": [{
                "id": "bpnode:2",
                "fields": ["pins"],
                "author_name": "Out",
                "pins": [{
                    "direction": "input",
                    "id": "bppin:12",
                    "label": "Value",
                    "name": "value",
                    "port_key": "value",
                    "ref": { "kind": "blueprint.pin", "id": "bppin:12" },
                    "type": "number",
                    "wire_type": "Float64"
                }]
            }]
        });
        let full_bytes = serde_json::to_vec(&step).unwrap().len();
        compact_step_summary_for_minimal(&mut step);
        let minimal_bytes = serde_json::to_vec(&step).unwrap().len();
        println!("step summary bytes: full={full_bytes} B -> minimal={minimal_bytes} B");
        assert!(step.get("created_by_kind").is_none());
        let created_pins = step["created"][0]["pins"].as_array().unwrap();
        assert_eq!(created_pins.len(), 2);
        assert_eq!(
            created_pins[0],
            json!({ "id": "bppin:10", "name": "a", "direction": "input" })
        );
        assert_eq!(
            step["affected"][0]["pins"][0],
            json!({ "id": "bppin:12", "name": "value", "direction": "input" })
        );
        assert!(step["affected"][0].get("fields").is_none());
        assert!(minimal_bytes < full_bytes, "expected byte shrink: {full_bytes} -> {minimal_bytes}");
    }

    #[test]
    fn compact_aliases_for_minimal_shrinks_semantic_refs() {
        let mut aliases = Map::new();
        for i in 0..108 {
            aliases.insert(
                format!("node_{i}"),
                json!({
                    "schema_version": 1,
                    "asset": {"id": "asset:11111111-1111-1111-1111-111111111111"},
                    "kind": "ui.widget",
                    "id": format!("00000000-0000-4000-8000-{i:012}"),
                    "domain": "ui"
                }),
            );
        }
        let full_bytes = serde_json::to_vec(&aliases).unwrap().len();
        let compact = compact_aliases_for_minimal(&aliases);
        let compact_bytes = serde_json::to_vec(&compact).unwrap().len();
        println!("aliases bytes: full={full_bytes} B -> minimal={compact_bytes} B");
        assert!(compact_bytes * 2 < full_bytes, "expected >2x reduction even on minimal mock: {full_bytes} -> {compact_bytes}");
        assert_eq!(
            compact["node_0"],
            json!("00000000-0000-4000-8000-000000000000")
        );
    }
}
