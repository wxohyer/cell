//! Single-source write-context reducer, idempotency registry, and revision-diff
//! folder shared across local and connected MCP backends.
//!
//! Both mutation write-back (Scheme A: `created` / `affected` / `ignored`) and
//! incremental revision diffs (Scheme B: `document.diff` / `since_revision`) derive
//! from the exact same `extract_normalized_changes_from_semantic_diff` reducer so
//! A and B remain semantically equivalent by construction.

use super::BridgeError;
use cell_project::{DocumentRevisionDiffEntry, ProjectChange, ProjectCommandResult};
use cell_semantics::{
    SemanticChange, SemanticDiff, SemanticIdentity, SemanticName, SemanticPath, SemanticRef,
    SemanticValue,
};
use db::{AssetId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Single-point default for mutation `return_projection` (Decision D2).
pub const DEFAULT_RETURN_PROJECTION: &str = "standard";

/// Bounded in-memory idempotency cache limits.
pub const IDEMPOTENCY_MAX_ENTRIES: usize = 512;
pub const IDEMPOTENCY_TTL: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReturnProjection {
    Minimal,
    #[default]
    Standard,
    Bounds,
}

impl ReturnProjection {
    pub fn parse(raw: Option<&str>) -> Result<Self, BridgeError> {
        match raw.unwrap_or(DEFAULT_RETURN_PROJECTION) {
            "minimal" => Ok(Self::Minimal),
            "standard" => Ok(Self::Standard),
            "bounds" => Ok(Self::Bounds),
            other => Err(BridgeError::new(
                "invalid_request",
                format!(
                    "invalid `return_projection` `{other}`; expected \"minimal\", \"standard\", or \"bounds\""
                ),
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Standard => "standard",
            Self::Bounds => "bounds",
        }
    }
}

/// Non-silently-dropped write field or clamped value notice reported in `ignored`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IgnoredWriteNotice {
    pub step_index: usize,
    pub field: String,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied: Option<Value>,
}

/// Canonical change record shared by mutation write-back (`created`/`affected`)
/// and revision-range diff (`changes`).
#[derive(Clone, Debug, PartialEq)]
pub struct NormalizedChange {
    pub op: &'static str, // "added" | "modified" | "deleted" | "moved" | "reparented"
    pub step_index: Option<usize>,
    pub reference: SemanticRef,
    pub id: String,
    pub kind: String,
    pub author_name: Option<String>,
    pub parent_ref: Option<SemanticRef>,
    pub fields: BTreeMap<String, Value>,
    pub pins: Option<Vec<Value>>,
    pub bounds: Option<Value>,
}

pub fn compact_pins(pins: &[Value]) -> Vec<Value> {
    pins.iter()
        .map(|pin| {
            let Some(obj) = pin.as_object() else {
                return pin.clone();
            };
            let mut out = Map::new();
            for key in ["id", "name", "direction"] {
                if let Some(val) = obj.get(key) {
                    out.insert(key.into(), val.clone());
                }
            }
            if out.is_empty() {
                pin.clone()
            } else {
                Value::Object(out)
            }
        })
        .collect()
}

impl NormalizedChange {
    pub fn to_created_json(&self, projection: ReturnProjection) -> Value {
        let mut obj = Map::new();
        if let Some(idx) = self.step_index {
            obj.insert("step_index".into(), json!(idx));
        }
        obj.insert("ref".into(), json!(self.reference));
        obj.insert("id".into(), json!(self.id));
        obj.insert("kind".into(), json!(self.kind));
        if projection != ReturnProjection::Minimal {
            obj.insert("author_name".into(), json!(self.author_name));
            if let Some(label) = &self.author_name {
                obj.insert("label".into(), json!(label));
            }
            if let Some(parent) = &self.parent_ref {
                obj.insert("parent_ref".into(), json!(parent));
            }
            if let Some(pins) = &self.pins {
                obj.insert("pins".into(), Value::Array(pins.clone()));
            }
        } else if let Some(pins) = &self.pins {
            obj.insert("pins".into(), Value::Array(compact_pins(pins)));
        }
        if projection == ReturnProjection::Bounds
            && let Some(bounds) = &self.bounds
        {
            obj.insert("bounds".into(), bounds.clone());
        }
        Value::Object(obj)
    }

    pub fn to_affected_json(&self, projection: ReturnProjection) -> Value {
        let mut obj = Map::new();
        obj.insert("ref".into(), json!(self.reference));
        obj.insert("id".into(), json!(self.id));
        obj.insert("kind".into(), json!(self.kind));
        obj.insert("change".into(), json!(self.op));
        if projection != ReturnProjection::Minimal {
            if let Some(author_name) = &self.author_name {
                obj.insert("author_name".into(), json!(author_name));
            }
            if let Some(parent) = &self.parent_ref {
                obj.insert("parent_ref".into(), json!(parent));
            }
            if !self.fields.is_empty() {
                obj.insert("fields".into(), json!(self.fields));
            }
            if let Some(pins) = &self.pins {
                obj.insert("pins".into(), Value::Array(pins.clone()));
            }
        } else if let Some(pins) = &self.pins {
            obj.insert("pins".into(), Value::Array(compact_pins(pins)));
        }
        if projection == ReturnProjection::Bounds
            && let Some(bounds) = &self.bounds
        {
            obj.insert("bounds".into(), bounds.clone());
        }
        Value::Object(obj)
    }

    pub fn to_diff_change_json(&self, projection: ReturnProjection) -> Value {
        let mut obj = Map::new();
        obj.insert("op".into(), json!(self.op));
        obj.insert("ref".into(), json!(self.reference));
        obj.insert("id".into(), json!(self.id));
        obj.insert("kind".into(), json!(self.kind));
        obj.insert("author_name".into(), json!(self.author_name));
        if let Some(parent) = &self.parent_ref {
            obj.insert("parent_ref".into(), json!(parent));
        }
        if !self.fields.is_empty() && projection != ReturnProjection::Minimal {
            obj.insert("fields".into(), json!(self.fields));
        }
        if let Some(pins) = &self.pins {
            if projection == ReturnProjection::Minimal {
                obj.insert("pins".into(), Value::Array(compact_pins(pins)));
            } else {
                obj.insert("pins".into(), Value::Array(pins.clone()));
            }
        }
        if projection == ReturnProjection::Bounds
            && let Some(bounds) = &self.bounds
        {
            obj.insert("bounds".into(), bounds.clone());
        }
        Value::Object(obj)
    }
}

pub fn semantic_ref_id_string(reference: &SemanticRef) -> String {
    match &reference.identity {
        SemanticIdentity::Persistent { id } => id.to_string(),
        SemanticIdentity::Runtime { session, local } => format!("{session}/{local}"),
        SemanticIdentity::DocumentPath { document, path } => {
            format!("{document}/{}", path.as_str())
        }
    }
}

fn ui_widget_ref(asset: AssetId, node_id: &str) -> Option<SemanticRef> {
    let kind = SemanticName::new("ui.widget").ok()?;
    let path = SemanticPath::new(format!("ui/widget/{node_id}")).ok()?;
    Some(SemanticRef::document_path(kind, asset.into_raw(), path))
}

fn plain_json_diff_fields(before: &Value, after: &Value) -> BTreeMap<String, Value> {
    let mut fields = BTreeMap::new();
    let (Some(b_obj), Some(a_obj)) = (before.as_object(), after.as_object()) else {
        if before != after {
            fields.insert("value".into(), after.clone());
        }
        return fields;
    };
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for k in b_obj.keys().chain(a_obj.keys()) {
        keys.insert(k.as_str());
    }
    for k in keys {
        let bv = b_obj.get(k);
        let av = a_obj.get(k);
        if bv == av {
            continue;
        }
        if k == "attributes" {
            let empty = Map::new();
            let b_attrs = bv.and_then(Value::as_object).unwrap_or(&empty);
            let a_attrs = av.and_then(Value::as_object).unwrap_or(&empty);
            let mut attr_keys: BTreeSet<&str> = BTreeSet::new();
            for ak in b_attrs.keys().chain(a_attrs.keys()) {
                attr_keys.insert(ak.as_str());
            }
            for ak in attr_keys {
                let bav = b_attrs.get(ak);
                let aav = a_attrs.get(ak);
                if bav != aav {
                    fields.insert(
                        format!("attribute.{ak}"),
                        aav.cloned().unwrap_or(Value::Null),
                    );
                }
            }
        } else {
            fields.insert(k.to_owned(), av.cloned().unwrap_or(Value::Null));
        }
    }
    fields
}

fn extract_ui_authoring_record_change(
    asset: AssetId,
    before_raw: &str,
    after_raw: &str,
    def_id_hint: Option<&str>,
    step_index: Option<usize>,
) -> Option<NormalizedChange> {
    let before_json: Value = serde_json::from_str(before_raw).ok()?;
    let after_json: Value = serde_json::from_str(after_raw).ok()?;
    let before_present =
        before_json.pointer("/record/presence").and_then(Value::as_str) == Some("present");
    let after_present =
        after_json.pointer("/record/presence").and_then(Value::as_str) == Some("present");
    let path = after_json
        .get("path")
        .or_else(|| before_json.get("path"))
        .and_then(Value::as_array)?;

    let op = match (before_present, after_present) {
        (false, true) => "added",
        (true, false) => "deleted",
        (true, true) => "modified",
        (false, false) => return None,
    };

    let before_val = before_json.pointer("/record/value").unwrap_or(&Value::Null);
    let after_val = after_json.pointer("/record/value").unwrap_or(&Value::Null);
    let active_val = if after_present { after_val } else { before_val };

    // Case 1a: UI widget node (`path = [{kind:"key", value:"nodes"}, {kind:"node", value:"uinode:..."}]`)
    if path.len() == 2
        && path[0].get("value").and_then(Value::as_str) == Some("nodes")
        && path[1].get("kind").and_then(Value::as_str) == Some("node")
    {
        let node_id = path[1].get("value").and_then(Value::as_str)?;
        let reference = ui_widget_ref(asset, node_id)?;
        let author_name = active_val
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let fields = if op == "modified" {
            plain_json_diff_fields(before_val, after_val)
        } else {
            BTreeMap::new()
        };
        return Some(NormalizedChange {
            op,
            step_index,
            id: semantic_ref_id_string(&reference),
            reference,
            kind: "ui.widget".into(),
            author_name,
            parent_ref: None,
            fields,
            pins: None,
            bounds: None,
        });
    }

    // Case 1b: Granular UI widget property patch (`path = [Key("nodes"), Node(id), ...]`)
    if path.len() >= 3
        && path[0].get("value").and_then(Value::as_str) == Some("nodes")
        && path[1].get("kind").and_then(Value::as_str) == Some("node")
    {
        let node_id = path[1].get("value").and_then(Value::as_str)?;
        let reference = ui_widget_ref(asset, node_id)?;
        let segs: Vec<&str> = path[2..]
            .iter()
            .filter_map(|s| s.get("value").and_then(Value::as_str))
            .collect();
        let field_name = match segs.as_slice() {
            ["name"] => "name".to_owned(),
            ["visible"] => "visible".to_owned(),
            ["content", "text"] => "text".to_owned(),
            ["content", "attributes", attr] => format!("attribute.{attr}"),
            other if !other.is_empty() => other.join("."),
            _ => return None,
        };
        let value = if after_present {
            after_val.clone()
        } else {
            Value::Null
        };
        let author_name = if field_name == "name" {
            value
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        } else {
            None
        };
        let mut fields = BTreeMap::new();
        fields.insert(field_name, value);
        return Some(NormalizedChange {
            op: "modified",
            step_index,
            id: semantic_ref_id_string(&reference),
            reference,
            kind: "ui.widget".into(),
            author_name,
            parent_ref: None,
            fields,
            pins: None,
            bounds: None,
        });
    }

    // Case 1c: UI widget parent/order placement edge (`path = [Key("nodes"), Child(id)]`)
    if path.len() == 2
        && path[0].get("value").and_then(Value::as_str) == Some("nodes")
        && path[1].get("kind").and_then(Value::as_str) == Some("child")
    {
        if !before_present || !after_present {
            // Pure edge creation/removal is paired with Case 1a node added/deleted;
            // parent_ref for created nodes is collected in the first pass.
            return None;
        }
        let child_id = path[1].get("value").and_then(Value::as_str)?;
        let reference = ui_widget_ref(asset, child_id)?;
        let before_parent = before_val.get("parent").and_then(Value::as_str);
        let after_parent = after_val.get("parent").and_then(Value::as_str);
        let op = if before_parent != after_parent {
            "reparented"
        } else {
            "moved"
        };
        let parent_ref = after_parent.and_then(|pid| ui_widget_ref(asset, pid));
        let mut fields = BTreeMap::new();
        if let Some(slot) = after_val
            .pointer("/link/public_slot")
            .filter(|v| !v.is_null())
        {
            fields.insert("slot".into(), slot.clone());
        }
        return Some(NormalizedChange {
            op,
            step_index,
            id: semantic_ref_id_string(&reference),
            reference,
            kind: "ui.widget".into(),
            author_name: None,
            parent_ref,
            fields,
            pins: None,
            bounds: None,
        });
    }

    // Case 2: UI document stylesheet
    if path.len() == 1 && path[0].get("value").and_then(Value::as_str) == Some("stylesheet") {
        let kind = SemanticName::new("ui.document").ok()?;
        let sem_path = SemanticPath::new("ui").ok()?;
        let reference = SemanticRef::document_path(kind, asset.into_raw(), sem_path);
        let mut fields = BTreeMap::new();
        fields.insert("ui.stylesheet".into(), after_val.clone());
        return Some(NormalizedChange {
            op: "modified",
            step_index,
            id: semantic_ref_id_string(&reference),
            reference,
            kind: "ui.document".into(),
            author_name: None,
            parent_ref: None,
            fields,
            pins: None,
            bounds: None,
        });
    }

    // Case 2b: UI Plot curve binding (`path = [Key("plot_curves"), Series(id)]`)
    if path.len() == 2
        && path[0].get("value").and_then(Value::as_str) == Some("plot_curves")
        && path[1].get("kind").and_then(Value::as_str) == Some("series")
    {
        let series_id = path[1].get("value").and_then(Value::as_str)?;
        let kind = SemanticName::new("ui.plot_curve").ok()?;
        let sem_path = SemanticPath::new(format!("ui/plot-curve/{series_id}")).ok()?;
        let reference = SemanticRef::document_path(kind, asset.into_raw(), sem_path);
        let curve_obj = active_val.get("curve").unwrap_or(active_val);
        let author_name = curve_obj
            .get("label")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let parent_ref = curve_obj
            .get("target")
            .and_then(Value::as_str)
            .and_then(|tid| ui_widget_ref(asset, tid));
        let mut fields = BTreeMap::new();
        if let Some(obj) = curve_obj.as_object() {
            for (k, v) in obj {
                fields.insert(k.clone(), v.clone());
            }
        }
        return Some(NormalizedChange {
            op,
            step_index,
            id: semantic_ref_id_string(&reference),
            reference,
            kind: "ui.plot_curve".into(),
            author_name,
            parent_ref,
            fields,
            pins: None,
            bounds: None,
        });
    }

    // Case 2c: UI property binding (`path = [Key("property_bindings"), PropertyBinding(id)]`)
    if path.len() == 2
        && path[0].get("value").and_then(Value::as_str) == Some("property_bindings")
        && path[1].get("kind").and_then(Value::as_str) == Some("property_binding")
    {
        let binding_id = path[1].get("value").and_then(Value::as_str)?;
        let kind = SemanticName::new("ui.property_binding").ok()?;
        let sem_path = SemanticPath::new(format!("ui/property-binding/{binding_id}")).ok()?;
        let reference = SemanticRef::document_path(kind, asset.into_raw(), sem_path);
        let binding_obj = active_val.get("binding").unwrap_or(active_val);
        let author_name = binding_obj
            .get("property")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let parent_ref = binding_obj
            .get("target")
            .and_then(Value::as_str)
            .and_then(|tid| ui_widget_ref(asset, tid));
        let mut fields = BTreeMap::new();
        if let Some(obj) = binding_obj.as_object() {
            for (k, v) in obj {
                fields.insert(k.clone(), v.clone());
            }
        }
        return Some(NormalizedChange {
            op,
            step_index,
            id: semantic_ref_id_string(&reference),
            reference,
            kind: "ui.property_binding".into(),
            author_name,
            parent_ref,
            fields,
            pins: None,
            bounds: None,
        });
    }

    // Case 3: Embedded Blueprint members under `attachment`
    if path.first().and_then(|s| s.get("value")).and_then(Value::as_str) == Some("attachment") {
        let value_obj = active_val.get("value").unwrap_or(active_val);
        if path.len() == 1 {
            let def_id = value_obj
                .pointer("/source/definition/id")
                .and_then(Value::as_str)
                .or(def_id_hint)?;
            let kind = SemanticName::new("blueprint.definition").ok()?;
            let sem_path = SemanticPath::new(format!("behavior/{def_id}")).ok()?;
            let reference = SemanticRef::document_path(kind, asset.into_raw(), sem_path);
            let mut fields = BTreeMap::new();
            if let Some(slot_id) = value_obj.get("slot_id") {
                fields.insert("slot_id".into(), slot_id.clone());
            }
            return Some(NormalizedChange {
                op,
                step_index,
                id: semantic_ref_id_string(&reference),
                reference,
                kind: "blueprint.definition".into(),
                author_name: value_obj
                    .pointer("/source/definition/name")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                parent_ref: None,
                fields,
                pins: None,
                bounds: None,
            });
        }
        let path_def_id = path
            .iter()
            .filter_map(|s| s.get("value").and_then(Value::as_str))
            .find(|v| v.starts_with("bpdefinition:") || v.starts_with("bpdef:"))
            .or(def_id_hint)?;
        let member_key = path.last()?.get("value")?.as_object()?;
        let (raw_kind, raw_id) = member_key.iter().next()?;
        let (sem_kind, sem_path, author_name) = match raw_kind.as_str() {
            "variable" => {
                let id = raw_id.as_str()?;
                (
                    "blueprint.variable",
                    format!("behavior/{path_def_id}/variables/{id}"),
                    value_obj.get("name").and_then(Value::as_str).map(str::to_owned),
                )
            }
            "event" => {
                let id = raw_id.as_str()?;
                (
                    "blueprint.event",
                    format!("behavior/{path_def_id}/events/{id}"),
                    value_obj.get("name").and_then(Value::as_str).map(str::to_owned),
                )
            }
            "handler" => {
                let id = raw_id.as_str()?;
                (
                    "blueprint.handler",
                    format!("behavior/{path_def_id}/handlers/{id}"),
                    value_obj
                        .get("host_event")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                )
            }
            "binding" => {
                let id = raw_id.as_str()?;
                (
                    "blueprint.binding",
                    format!("behavior/{path_def_id}/bindings/{id}"),
                    value_obj.get("name").and_then(Value::as_str).map(str::to_owned),
                )
            }
            "export" | "interface" => {
                let id = raw_id.as_str()?;
                (
                    "blueprint.interface",
                    format!("behavior/{path_def_id}/interfaces/{id}"),
                    value_obj.get("name").and_then(Value::as_str).map(str::to_owned),
                )
            }
            "graph" => {
                let id = raw_id.as_str()?;
                (
                    "blueprint.graph",
                    format!("behavior/{path_def_id}/graphs/{id}"),
                    value_obj.get("name").and_then(Value::as_str).map(str::to_owned),
                )
            }
            "local" => {
                let arr = raw_id.as_array()?;
                let graph_id = arr.first()?.as_str()?;
                let local_id = arr.get(1)?.as_str()?;
                (
                    "blueprint.local",
                    format!("behavior/{path_def_id}/graphs/{graph_id}/locals/{local_id}"),
                    value_obj.get("name").and_then(Value::as_str).map(str::to_owned),
                )
            }
            "node" => {
                let arr = raw_id.as_array()?;
                let graph_id = arr.first()?.as_str()?;
                let node_id = arr.get(1)?.as_str()?;
                let name = value_obj
                    .get("title")
                    .or_else(|| value_obj.get("template"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                (
                    "blueprint.node",
                    format!("behavior/{path_def_id}/graphs/{graph_id}/nodes/{node_id}"),
                    name,
                )
            }
            _ => return None,
        };
        let reference = SemanticRef::document_path(
            SemanticName::new(sem_kind).ok()?,
            asset.into_raw(),
            SemanticPath::new(sem_path).ok()?,
        );
        let fields = if op == "modified" {
            let bv = before_val.get("value").unwrap_or(before_val);
            let av = after_val.get("value").unwrap_or(after_val);
            plain_json_diff_fields(bv, av)
        } else {
            BTreeMap::new()
        };
        return Some(NormalizedChange {
            op,
            step_index,
            id: semantic_ref_id_string(&reference),
            reference,
            kind: sem_kind.into(),
            author_name,
            parent_ref: None,
            fields,
            pins: None,
            bounds: None,
        });
    }

    None
}

/// THE single-source change-set reducer converting a `SemanticDiff` into canonical
/// `NormalizedChange` records. Shared by mutation write-back (Scheme A) and
/// `document.diff` / `since_revision` (Scheme B).
pub fn extract_normalized_changes_from_semantic_diff(
    asset: AssetId,
    diff: &SemanticDiff,
    def_id_hint: Option<&str>,
    step_index: Option<usize>,
) -> Vec<NormalizedChange> {
    let mut out = Vec::new();
    let mut seen_refs: BTreeMap<String, usize> = BTreeMap::new();

    // First pass: collect parent links for newly created UI nodes from authoring_record children arrays
    // and Child edge placements.
    let mut parent_by_child_node_id: BTreeMap<String, SemanticRef> = BTreeMap::new();
    for sem in &diff.changes {
        if let SemanticChange::PropertyChanged {
            property,
            after: Some(SemanticValue::Text(after_raw)),
            ..
        } = sem
            && property.as_str() == "ui.authoring_record"
            && let Ok(after_json) = serde_json::from_str::<Value>(after_raw)
            && let Some(path) = after_json.get("path").and_then(Value::as_array)
            && path.len() == 2
            && path[0].get("value").and_then(Value::as_str) == Some("nodes")
        {
            if path[1].get("kind").and_then(Value::as_str) == Some("child")
                && after_json.pointer("/record/presence").and_then(Value::as_str)
                    == Some("present")
                && let Some(child_id) = path[1].get("value").and_then(Value::as_str)
                && let Some(parent_id) = after_json
                    .pointer("/record/value/parent")
                    .and_then(Value::as_str)
                && let Some(parent_ref) = ui_widget_ref(asset, parent_id)
            {
                parent_by_child_node_id.insert(child_id.to_owned(), parent_ref);
            } else if let Some(parent_node_id) = path[1].get("value").and_then(Value::as_str)
                && let Some(parent_ref) = ui_widget_ref(asset, parent_node_id)
                && let Some(children) = after_json
                    .pointer("/record/value/children")
                    .and_then(Value::as_array)
            {
                for child in children {
                    if let Some(cid) = child
                        .as_str()
                        .or_else(|| child.get("child").and_then(Value::as_str))
                        .or_else(|| child.get("id").and_then(Value::as_str))
                    {
                        parent_by_child_node_id.insert(cid.to_owned(), parent_ref.clone());
                    }
                }
            }
        }
    }

    for sem in &diff.changes {
        match sem {
            SemanticChange::NodeAdded { node } => {
                let id = semantic_ref_id_string(&node.reference);
                let parent_ref = node
                    .relations
                    .iter()
                    .find(|rel| rel.kind.as_str() == "semantic.contained_by")
                    .map(|rel| rel.target.clone());
                let author_name = (!node.label.trim().is_empty()).then(|| node.label.clone());
                let change = NormalizedChange {
                    op: "added",
                    step_index,
                    kind: node.reference.kind.as_str().to_owned(),
                    reference: node.reference.clone(),
                    id: id.clone(),
                    author_name,
                    parent_ref,
                    fields: BTreeMap::new(),
                    pins: None,
                    bounds: None,
                };
                if let Some(&idx) = seen_refs.get(&id) {
                    out[idx] = change;
                } else {
                    seen_refs.insert(id, out.len());
                    out.push(change);
                }
            }
            SemanticChange::NodeRemoved { target, .. } => {
                let id = semantic_ref_id_string(target);
                let change = NormalizedChange {
                    op: "deleted",
                    step_index,
                    kind: target.kind.as_str().to_owned(),
                    reference: target.clone(),
                    id: id.clone(),
                    author_name: None,
                    parent_ref: None,
                    fields: BTreeMap::new(),
                    pins: None,
                    bounds: None,
                };
                if let Some(&idx) = seen_refs.get(&id) {
                    out[idx] = change;
                } else {
                    seen_refs.insert(id, out.len());
                    out.push(change);
                }
            }
            SemanticChange::PropertyChanged {
                target,
                property,
                before,
                after,
            } => {
                if property.as_str() == "ui.authoring_record" {
                    if let (
                        Some(SemanticValue::Text(before_raw)),
                        Some(SemanticValue::Text(after_raw)),
                    ) = (before, after)
                        && let Some(mut change) = extract_ui_authoring_record_change(
                            asset,
                            before_raw,
                            after_raw,
                            def_id_hint,
                            step_index,
                        )
                    {
                        if change.parent_ref.is_none()
                            && let SemanticIdentity::DocumentPath { path, .. } =
                                &change.reference.identity
                            && let Some(nid) = path.as_str().strip_prefix("ui/widget/")
                            && let Some(parent) = parent_by_child_node_id.get(nid)
                        {
                            change.parent_ref = Some(parent.clone());
                        }
                        if let Some(&idx) = seen_refs.get(&change.id) {
                            merge_single_change(&mut out[idx], change);
                        } else {
                            seen_refs.insert(change.id.clone(), out.len());
                            out.push(change);
                        }
                    }
                    continue;
                }
                let id = semantic_ref_id_string(target);
                let mut fields = BTreeMap::new();
                fields.insert(
                    property.as_str().to_owned(),
                    after
                        .as_ref()
                        .and_then(|v| serde_json::to_value(v).ok())
                        .unwrap_or(Value::Null),
                );
                let change = NormalizedChange {
                    op: "modified",
                    step_index,
                    kind: target.kind.as_str().to_owned(),
                    reference: target.clone(),
                    id: id.clone(),
                    author_name: None,
                    parent_ref: None,
                    fields,
                    pins: None,
                    bounds: None,
                };
                if let Some(&idx) = seen_refs.get(&id) {
                    merge_single_change(&mut out[idx], change);
                } else {
                    seen_refs.insert(id, out.len());
                    out.push(change);
                }
            }
            SemanticChange::RelationAdded { relation }
                if relation.kind.as_str() == "semantic.contained_by" =>
            {
                let id = semantic_ref_id_string(&relation.source);
                let change = NormalizedChange {
                    op: "moved",
                    step_index,
                    kind: relation.source.kind.as_str().to_owned(),
                    reference: relation.source.clone(),
                    id: id.clone(),
                    author_name: None,
                    parent_ref: Some(relation.target.clone()),
                    fields: BTreeMap::new(),
                    pins: None,
                    bounds: None,
                };
                if let Some(&idx) = seen_refs.get(&id) {
                    merge_single_change(&mut out[idx], change);
                } else {
                    seen_refs.insert(id, out.len());
                    out.push(change);
                }
            }
            _ => {}
        }
    }

    out
}

fn merge_single_change(existing: &mut NormalizedChange, incoming: NormalizedChange) {
    match (existing.op, incoming.op) {
        ("added", "modified" | "moved" | "reparented") => {
            if incoming.author_name.is_some() {
                existing.author_name = incoming.author_name;
            }
            if incoming.parent_ref.is_some() {
                existing.parent_ref = incoming.parent_ref;
            }
            existing.fields.extend(incoming.fields);
            if incoming.pins.is_some() {
                existing.pins = incoming.pins;
            }
        }
        (_, "deleted") => {
            existing.op = "deleted";
            existing.fields.clear();
            existing.pins = None;
        }
        ("deleted", "added") => {
            *existing = incoming;
        }
        (_, "moved" | "reparented") => {
            existing.op = incoming.op;
            if incoming.parent_ref.is_some() {
                existing.parent_ref = incoming.parent_ref;
            }
            existing.fields.extend(incoming.fields);
        }
        _ => {
            if incoming.author_name.is_some() {
                existing.author_name = incoming.author_name;
            }
            if incoming.parent_ref.is_some() {
                existing.parent_ref = incoming.parent_ref;
            }
            existing.fields.extend(incoming.fields);
            if incoming.pins.is_some() {
                existing.pins = incoming.pins;
            }
        }
    }
}

/// Extract normalized changes directly from a `ProjectCommandResult` (for Scheme A).
pub fn extract_normalized_changes_from_result(
    asset: AssetId,
    result: &ProjectCommandResult,
    def_id_hint: Option<&str>,
    step_index: Option<usize>,
) -> Vec<NormalizedChange> {
    let mut batches = Vec::new();
    for change in &result.diff.changes {
        if let ProjectChange::Semantic {
            asset: changed_asset,
            diff,
            ..
        } = change
            && *changed_asset == asset
        {
            batches.push(extract_normalized_changes_from_semantic_diff(
                asset,
                diff,
                def_id_hint,
                step_index,
            ));
        }
    }
    fold_normalized_changes(batches)
}

/// Fold sequential change batches into one minimal net change list (preserving
/// explicit `"deleted"` tombstones and collapsing added+deleted pairs).
pub fn fold_normalized_changes(
    batches: impl IntoIterator<Item = Vec<NormalizedChange>>,
) -> Vec<NormalizedChange> {
    let mut order: Vec<String> = Vec::new();
    let mut by_id: BTreeMap<String, Option<NormalizedChange>> = BTreeMap::new();
    for batch in batches {
        for change in batch {
            let id = change.id.clone();
            match by_id.get_mut(&id) {
                Some(slot) => match slot {
                    Some(existing) => {
                        if existing.op == "added" && change.op == "deleted" {
                            *slot = None;
                        } else {
                            merge_single_change(existing, change);
                        }
                    }
                    None => {
                        *slot = Some(change);
                    }
                },
                None => {
                    order.push(id.clone());
                    by_id.insert(id, Some(change));
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|id| by_id.remove(&id).flatten())
        .collect()
}

/// Fold a range of `DocumentRevisionDiffEntry` records into net changes (Scheme B).
pub fn fold_diff_entries_for_range(
    asset: AssetId,
    entries: &[DocumentRevisionDiffEntry],
    def_id_hint: Option<&str>,
) -> Vec<NormalizedChange> {
    let batches = entries.iter().map(|entry| {
        extract_normalized_changes_from_semantic_diff(asset, &entry.diff, def_id_hint, None)
    });
    fold_normalized_changes(batches)
}

/// Orthogonal **Projection × Diff** filter: narrows changes by task `intent` and/or explicit `fields`.
pub fn filter_changes_by_intent_and_fields(
    mut changes: Vec<NormalizedChange>,
    intent: Option<&str>,
    fields: Option<&[String]>,
) -> Vec<NormalizedChange> {
    if let Some(intent) = intent {
        changes.retain(|c| match intent {
            "wiring" => {
                c.kind.starts_with("blueprint.")
                    || c.kind.starts_with("behavior.")
                    || c.op == "deleted"
            }
            "layout" => {
                c.kind.starts_with("ui.")
                    || c.op == "deleted"
                    || c.op == "moved"
                    || c.op == "reparented"
            }
            "rendering" => c.kind.starts_with("ui.") || c.op == "deleted",
            _ => true,
        });
        for c in &mut changes {
            match intent {
                "layout" => {
                    c.fields.retain(|k, _| {
                        matches!(
                            k.as_str(),
                            "children"
                                | "visible"
                                | "slot"
                                | "attribute.padding"
                                | "attribute.spacing"
                                | "attribute.gap"
                                | "attribute.row-spacing"
                                | "attribute.column-spacing"
                                | "attribute.width"
                                | "attribute.height"
                                | "attribute.min-width"
                                | "attribute.min-height"
                        )
                    });
                }
                "rendering" => {
                    c.fields.retain(|k, _| {
                        k == "text"
                            || k == "visible"
                            || k == "ui.stylesheet"
                            || k.starts_with("attribute.")
                    });
                }
                _ => {}
            }
        }
    }
    if let Some(whitelist) = fields {
        let allowed: BTreeSet<&str> = whitelist.iter().map(String::as_str).collect();
        for c in &mut changes {
            c.fields.retain(|k, _| allowed.contains(k.as_str()));
        }
    }
    changes
}

/// Deterministic UUID derivation from `(namespace, project_id, idempotency_key, step_index)`.
pub fn derive_idempotent_uuid(
    namespace: &str,
    project: ProjectId,
    key: &str,
    step_index: usize,
) -> uuid::Uuid {
    let mut input = Vec::new();
    input.extend_from_slice(b"cell-mcp-idempotency-v1\0");
    input.extend_from_slice(namespace.as_bytes());
    input.push(0);
    input.extend_from_slice(project.to_string().as_bytes());
    input.push(0);
    input.extend_from_slice(key.as_bytes());
    input.push(0);
    input.extend_from_slice(&(step_index as u64).to_le_bytes());
    let digest = BlobId::for_bytes(&input).to_string();
    let hex_part = digest.strip_prefix("blob:").unwrap_or(&digest);
    let mut bytes = [0u8; 16];
    for (i, slot) in bytes.iter_mut().enumerate() {
        let off = i * 2;
        if off + 2 <= hex_part.len() {
            *slot = u8::from_str_radix(&hex_part[off..off + 2], 16).unwrap_or(0);
        }
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x50; // version 5 shape
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
    uuid::Uuid::from_bytes(bytes)
}

pub fn fingerprint_request_payload(value: &Value) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    BlobId::for_bytes(&bytes).to_string()
}

struct IdempotencyEntry {
    key: (String, String),
    payload_hash: String,
    reply: Value,
    recorded_at: Instant,
}

/// Bounded in-memory idempotency registry for session/local MCP mutation replay safety.
#[derive(Default)]
pub struct IdempotencyRegistry {
    entries: Mutex<VecDeque<IdempotencyEntry>>,
}

impl IdempotencyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lookup(
        &self,
        scope: &str,
        key: &str,
        payload_hash: &str,
    ) -> Result<Option<Value>, BridgeError> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| BridgeError::new("internal", "idempotency registry lock poisoned"))?;
        let now = Instant::now();
        guard.retain(|entry| now.duration_since(entry.recorded_at) <= IDEMPOTENCY_TTL);
        if let Some(found) = guard
            .iter()
            .find(|entry| entry.key.0 == scope && entry.key.1 == key)
        {
            if found.payload_hash != payload_hash {
                return Err(BridgeError::new(
                    "idempotency_conflict",
                    format!(
                        "idempotency_key `{key}` was already used with different request arguments"
                    ),
                ));
            }
            let mut reply = found.reply.clone();
            if let Some(obj) = reply.as_object_mut() {
                obj.insert("idempotent_replay".into(), json!(true));
            }
            return Ok(Some(reply));
        }
        Ok(None)
    }

    pub fn insert(&self, scope: &str, key: &str, payload_hash: String, reply: Value) {
        if let Ok(mut guard) = self.entries.lock() {
            let now = Instant::now();
            guard.retain(|entry| {
                now.duration_since(entry.recorded_at) <= IDEMPOTENCY_TTL
                    && !(entry.key.0 == scope && entry.key.1 == key)
            });
            while guard.len() >= IDEMPOTENCY_MAX_ENTRIES {
                guard.pop_front();
            }
            guard.push_back(IdempotencyEntry {
                key: (scope.to_owned(), key.to_owned()),
                payload_hash,
                reply,
                recorded_at: now,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_projection_keeps_compact_pins_and_omits_verbose_fields() {
        let change = NormalizedChange {
            op: "modified".into(),
            step_index: Some(0),
            reference: SemanticRef {
                kind: cell_semantics::SemanticName::new("blueprint.node").unwrap(),
                identity: SemanticIdentity::Persistent {
                    id: cell_id::CellId::from_bytes([1; 16]).unwrap(),
                },
            },
            id: "bpnode:test".into(),
            kind: "blueprint.node".into(),
            author_name: Some("ReadA".into()),
            parent_ref: None,
            fields: BTreeMap::from([("blueprint.value".into(), json!(1.5))]),
            pins: Some(vec![json!({
                "id": "bpnode:test/pin/out",
                "name": "value",
                "direction": "output",
                "type": "number",
                "label": "Value",
                "extra_verbose": "drop-me"
            })]),
            bounds: None,
        };
        let created = change.to_created_json(ReturnProjection::Minimal);
        assert!(created.get("author_name").is_none());
        let pins = created["pins"].as_array().expect("compact pins present");
        assert_eq!(pins.len(), 1);
        assert_eq!(
            pins[0],
            json!({"id": "bpnode:test/pin/out", "name": "value", "direction": "output"})
        );
        let affected = change.to_affected_json(ReturnProjection::Minimal);
        assert!(affected.get("fields").is_none());
        assert_eq!(affected["pins"].as_array().unwrap().len(), 1);
    }
}
