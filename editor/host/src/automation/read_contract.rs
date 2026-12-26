//! Unified MCP read-side response envelope, common node dictionary, default
//! affordances/schema stripping, progressive L0/L1 summaries, and intent projection.
//!
//! Shared across local (`LocalProjectMcpBackend`) and connected (`ConnectedMcpBackend`)
//! MCP layers so `document.query`, `agent.query`, `document.tree_summary`,
//! `project.basic_info`, `preview.observe`, and `run.ui.observe` speak one consistent
//! vocabulary without modifying core `.cell` v3 storage formats.

use super::BridgeError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const READ_ENVELOPE_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_TREE_SUMMARY_TEXT_MAX_CHARS: usize = 64;
pub const DEFAULT_TREE_SUMMARY_MAX_NODES: usize = 256;
pub const PROJECT_BASIC_INFO_MAX_BYTES: usize = 2048;

/// Validated projection options for `document.query` / `agent.query`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentQueryProjectionOptions {
    /// Default `false`: strip per-node `affordances` descriptors while preserving `affordance_kinds`.
    pub include_affordances: bool,
    /// Default `false` on `document.query`: omit ~250KB operation `schema` (use `capabilities.discover` or `include_schema: true` to fetch it).
    pub include_schema: bool,
    /// Optional task-oriented intent filter: `"wiring" | "layout" | "rendering" | "inspect"`.
    pub intent: Option<String>,
    /// Optional explicit property whitelist applied on top of `intent`.
    pub fields: Option<Vec<String>>,
    /// Projection level label surfaced in `meta.projection_level`.
    pub projection_level: String,
}

impl Default for DocumentQueryProjectionOptions {
    fn default() -> Self {
        Self {
            include_affordances: false,
            include_schema: false,
            intent: None,
            fields: None,
            projection_level: "L2".into(),
        }
    }
}

impl DocumentQueryProjectionOptions {
    pub fn validate(&self) -> Result<(), BridgeError> {
        validate_intent(self.intent.as_deref())
    }
}

pub fn validate_intent(intent: Option<&str>) -> Result<(), BridgeError> {
    if let Some(intent) = intent
        && !matches!(intent, "wiring" | "layout" | "rendering" | "inspect")
    {
        return Err(BridgeError::new(
            "invalid_request",
            format!(
                "invalid `intent` `{intent}`; expected \"wiring\", \"layout\", \"rendering\", or \"inspect\""
            ),
        ));
    }
    Ok(())
}

/// Narrow `ProjectDomainProjection.properties` before querying Core when an `intent` is
/// supplied without an explicit property list, avoiding ~22KB/widget `ui.allowed_properties`
/// blowups inside the 32KB `agent.query` page budget.
pub fn intent_default_projection_properties(
    intent: &str,
) -> Option<BTreeSet<cell_semantics::SemanticName>> {
    let keys: &[&str] = match intent {
        "wiring" => &[
            "ui.name",
            "ui.tag",
            "ui.widget_kind",
            "blueprint.name",
            "blueprint.title",
            "blueprint.template",
            "blueprint.port_key",
            "blueprint.port_direction",
            "blueprint.port_type",
            "behavior.declaration",
            "behavior.host_event",
            "behavior.target",
            "blueprint.entry_node",
        ],
        "layout" => &[
            "ui.name",
            "ui.tag",
            "ui.widget_kind",
            "ui.visible",
            "ui.slot",
            "ui.attributes",
        ],
        "rendering" => &[
            "ui.name",
            "ui.tag",
            "ui.widget_kind",
            "ui.text",
            "ui.visible",
            "ui.attributes",
            "ui.stylesheet",
        ],
        _ => return None,
    };
    Some(
        keys.iter()
            .filter_map(|k| cell_semantics::SemanticName::new(*k).ok())
            .collect(),
    )
}

/// Canonical `snake_case` action name used uniformly by `preview.observe`, `run.ui.observe`,
/// and `affordance_kinds` across read surfaces.
pub fn canonical_action_name(raw: &str) -> String {
    match raw {
        "Focus" | "focus" => "focus".into(),
        "Activate" | "activate" => "activate".into(),
        "SetText" | "set_text" => "set_text".into(),
        "Submit" | "submit" => "submit".into(),
        "Toggle" | "toggle" => "toggle".into(),
        "SetValue" | "set_value" => "set_value".into(),
        "SetTextSelection" | "set_text_selection" => "set_text_selection".into(),
        "ScrollIntoView" | "scroll_into_view" => "scroll_into_view".into(),
        "PointerDrag" | "pointer_drag" => "pointer_drag".into(),
        "PointerWheel" | "pointer_wheel" => "pointer_wheel".into(),
        other => other.to_owned(),
    }
}

fn ref_id_from_json(reference: &Value) -> Option<String> {
    let identity = reference.get("identity")?;
    match identity.get("identity").and_then(Value::as_str)? {
        "document_path" => {
            let doc = identity.get("document").and_then(Value::as_str)?;
            let path = identity.get("path").and_then(Value::as_str)?;
            Some(format!("{doc}/{path}"))
        }
        "persistent" => identity.get("id").and_then(Value::as_str).map(str::to_owned),
        "runtime" => {
            let session = identity.get("session").and_then(Value::as_str)?;
            let local = identity.get("local").and_then(Value::as_str)?;
            Some(format!("{session}/{local}"))
        }
        _ => None,
    }
}

fn raw_node_id_from_ref_json(reference: &Value) -> Option<String> {
    let identity = reference.get("identity")?;
    if let Some(path) = identity.get("path").and_then(Value::as_str) {
        return path.rsplit('/').next().map(str::to_owned);
    }
    identity.get("id").and_then(Value::as_str).map(str::to_owned)
}

fn unwrap_semantic_prop(prop: &Value) -> Option<&Value> {
    let inner = prop.get("value").unwrap_or(prop);
    if let Some(obj) = inner.as_object()
        && obj.contains_key("kind")
        && let Some(val) = obj.get("value")
    {
        return Some(val);
    }
    Some(inner)
}

fn prop_str<'a>(props: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    props.get(key).and_then(unwrap_semantic_prop).and_then(Value::as_str)
}

fn prop_bool(props: &Map<String, Value>, key: &str) -> Option<bool> {
    props
        .get(key)
        .and_then(unwrap_semantic_prop)
        .and_then(Value::as_bool)
}

fn extract_affordance_kinds(node: &Value) -> Vec<String> {
    let mut kinds = Vec::new();
    let Some(arr) = node.get("affordances").and_then(Value::as_array) else {
        return kinds;
    };
    for entry in arr {
        if let Some(s) = entry.as_str() {
            kinds.push(canonical_action_name(s));
        } else if let Some(op) = entry.get("operation").and_then(Value::as_str) {
            kinds.push(op.to_owned());
        } else if let Some(op) = entry.pointer("/action/operation").and_then(Value::as_str) {
            kinds.push(op.to_owned());
        }
    }
    kinds
}

fn extract_parent_id(node: &Value) -> Option<String> {
    let rels = node.get("relations").and_then(Value::as_array)?;
    for rel in rels {
        if rel.get("kind").and_then(Value::as_str) == Some("semantic.contained_by")
            && let Some(target) = rel.get("target")
        {
            return ref_id_from_json(target);
        }
    }
    None
}

fn node_matches_intent(kind: &str, props: Option<&Map<String, Value>>, intent: &str) -> bool {
    match intent {
        "wiring" => {
            if kind.starts_with("blueprint.")
                || kind.starts_with("behavior.")
                || kind == "ui.document"
            {
                return true;
            }
            if kind == "ui.widget" {
                return props.is_some_and(|p| {
                    p.keys()
                        .any(|k| k.starts_with("behavior.") || k.starts_with("blueprint."))
                });
            }
            false
        }
        "layout" | "rendering" => kind.starts_with("ui."),
        _ => true,
    }
}

fn property_matches_intent(key: &str, intent: &str) -> bool {
    match intent {
        "wiring" => {
            key.starts_with("blueprint.")
                || key.starts_with("behavior.")
                || matches!(key, "ui.name" | "ui.widget_kind" | "ui.tag")
        }
        "layout" => {
            matches!(
                key,
                "ui.name"
                    | "ui.widget_kind"
                    | "ui.tag"
                    | "ui.visible"
                    | "ui.slot"
                    | "ui.children"
                    | "ui.bounds"
                    | "ui.attributes"
                    | "attribute.padding"
                    | "attribute.spacing"
                    | "attribute.gap"
                    | "attribute.row-spacing"
                    | "attribute.column-spacing"
                    | "attribute.width"
                    | "attribute.height"
                    | "attribute.min-width"
                    | "attribute.min-height"
                    | "attribute.max-width"
                    | "attribute.max-height"
                    | "attribute.align"
                    | "attribute.justify"
            )
        }
        "rendering" => {
            matches!(
                key,
                "ui.name"
                    | "ui.widget_kind"
                    | "ui.tag"
                    | "ui.text"
                    | "ui.visible"
                    | "ui.stylesheet"
                    | "ui.attributes"
            ) || key.starts_with("attribute.")
        }
        _ => true,
    }
}

fn truncate_text_preview(text: &str, max_chars: usize) -> (String, bool) {
    let mut chars = text.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        if let Some(ch) = chars.next() {
            out.push(ch);
        } else {
            return (out, false);
        }
    }
    let truncated = chars.next().is_some();
    (out, truncated)
}

struct CommonNodeFields {
    id: String,
    node_id: Option<String>,
    kind: String,
    widget_kind: Option<String>,
    author_name: Option<String>,
    parent_id: Option<String>,
    text: Option<String>,
}

fn extract_node_common_fields(node: &Value) -> CommonNodeFields {
    let reference = node.get("reference").unwrap_or(&Value::Null);
    let id = ref_id_from_json(reference)
        .or_else(|| node.get("id").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    let node_id = raw_node_id_from_ref_json(reference);
    let kind = reference
        .get("kind")
        .and_then(Value::as_str)
        .or_else(|| node.get("kind").and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    let props = node.get("properties").and_then(Value::as_object);
    let widget_kind = props
        .and_then(|p| prop_str(p, "ui.widget_kind").or_else(|| prop_str(p, "ui.tag")))
        .map(str::to_owned);
    let author_name = props
        .and_then(|p| {
            prop_str(p, "ui.name")
                .or_else(|| prop_str(p, "blueprint.name"))
                .or_else(|| prop_str(p, "blueprint.title"))
        })
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            node.get("label")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
        });
    let parent_id = extract_parent_id(node);
    let text = props
        .and_then(|p| prop_str(p, "ui.text").or_else(|| prop_str(p, "blueprint.text")))
        .map(str::to_owned);
    CommonNodeFields {
        id,
        node_id,
        kind,
        widget_kind,
        author_name,
        parent_id,
        text,
    }
}

/// Normalize a `ProjectDomainView` (`document.query`) or `ProjectDomainProjectedView` (`agent.query`)
/// JSON value in place:
/// - Strips `schema` when `!opts.include_schema`
/// - Strips verbose per-node `affordances` when `!opts.include_affordances`, keeping `affordance_kinds`
/// - Attaches unified common node dictionary keys (`id`, `node_id`, `author_name`, `kind`, `widget_kind`, `parent_id`, `children_count`, `affordance_kinds`, `state`)
/// - Applies optional `intent` & `fields` filtering
/// - Adds top-level `schema_version`, `revision`, and `meta`
pub fn normalize_document_query_value(
    value: &mut Value,
    opts: &DocumentQueryProjectionOptions,
) -> Result<(), BridgeError> {
    opts.validate()?;

    let is_snapshot_envelope = value.pointer("/snapshot/nodes").is_some();

    if !opts.include_schema
        && value.get("schema").is_some()
        && let Some(obj) = value.as_object_mut()
    {
        obj.remove("schema");
        obj.insert("schema_omitted".into(), json!(true));
    }

    let document_revision = value
        .pointer("/snapshot/revision")
        .or_else(|| value.get("document_revision"))
        .and_then(Value::as_u64);

    let nodes_slice = if is_snapshot_envelope {
        value.pointer("/snapshot/nodes").and_then(Value::as_array)
    } else {
        value.get("nodes").and_then(Value::as_array)
    };

    // First pass: count children per parent_id across the returned nodes.
    let mut children_counts: BTreeMap<String, usize> = BTreeMap::new();
    let total_nodes = nodes_slice.map_or(0, Vec::len);
    if let Some(nodes) = nodes_slice {
        for node in nodes {
            if let Some(parent_id) = extract_parent_id(node) {
                *children_counts.entry(parent_id).or_insert(0) += 1;
            }
        }
    }

    let field_whitelist: Option<BTreeSet<&str>> = opts
        .fields
        .as_ref()
        .map(|f| f.iter().map(String::as_str).collect());

    let mut returned_nodes = 0usize;
    let nodes_mut = if is_snapshot_envelope {
        value
            .get_mut("snapshot")
            .and_then(Value::as_object_mut)
            .and_then(|s| s.get_mut("nodes"))
            .and_then(Value::as_array_mut)
    } else {
        value.get_mut("nodes").and_then(Value::as_array_mut)
    };

    if let Some(nodes) = nodes_mut {
        if let Some(intent) = opts.intent.as_deref() {
            nodes.retain(|node| {
                let kind = node
                    .pointer("/reference/kind")
                    .or_else(|| node.get("kind"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let props = node.get("properties").and_then(Value::as_object);
                node_matches_intent(kind, props, intent)
            });
        }

        for node in nodes.iter_mut() {
            let CommonNodeFields {
                id,
                node_id,
                kind,
                widget_kind,
                author_name,
                parent_id,
                text,
            } = extract_node_common_fields(node);
            let children_count = children_counts.get(&id).copied().unwrap_or(0);
            let affordance_kinds = extract_affordance_kinds(node);

            let visible = node
                .get("properties")
                .and_then(Value::as_object)
                .and_then(|p| prop_bool(p, "ui.visible"));

            if let Some(obj) = node.as_object_mut() {
                if !opts.include_affordances {
                    obj.remove("affordances");
                    // Strip duplicated per-widget discovery blob `ui.allowed_properties` (~20KB/widget)
                    // on full `document.query` (L2) unless explicitly requested via `include_schema=true`
                    // or `fields`. Projected `agent.query` calls already select explicit properties.
                    let explicitly_requested = field_whitelist
                        .as_ref()
                        .is_some_and(|wl| wl.contains("ui.allowed_properties"));
                    if opts.projection_level != "projected"
                        && !opts.include_schema
                        && !explicitly_requested
                        && let Some(props) =
                            obj.get_mut("properties").and_then(Value::as_object_mut)
                    {
                        props.remove("ui.allowed_properties");
                    }
                }

                // Filter properties by intent and/or explicit fields whitelist.
                if (opts.intent.is_some() || field_whitelist.is_some())
                    && let Some(props) = obj.get_mut("properties").and_then(Value::as_object_mut)
                {
                    props.retain(|k, _| {
                        let ok_intent = opts
                            .intent
                            .as_deref()
                            .is_none_or(|intent| property_matches_intent(k, intent));
                        let ok_field = field_whitelist
                            .as_ref()
                            .is_none_or(|wl| wl.contains(k.as_str()));
                        ok_intent && ok_field
                    });
                }

                // Populate unified common node dictionary fields while preserving existing fields.
                obj.insert("id".into(), json!(id));
                if let Some(nid) = node_id {
                    obj.insert("node_id".into(), json!(nid));
                }
                obj.insert("author_name".into(), json!(author_name));
                obj.insert("kind".into(), json!(kind));
                if let Some(wk) = widget_kind {
                    obj.insert("widget_kind".into(), json!(wk));
                }
                obj.insert("parent_id".into(), json!(parent_id));
                obj.insert("children_count".into(), json!(children_count));
                obj.insert("affordance_kinds".into(), json!(affordance_kinds));

                // Enrich `state` without losing existing flags such as `read_only`.
                let state_entry = obj
                    .entry("state")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(state_obj) = state_entry.as_object_mut() {
                    if let Some(vis) = visible {
                        state_obj.entry("visible").or_insert_with(|| json!(vis));
                    }
                    if let Some(t) = text {
                        state_obj.entry("text").or_insert_with(|| json!(t));
                    }
                }
            }
        }
        returned_nodes = nodes.len();
    }

    if let Some(obj) = value.as_object_mut() {
        obj.entry("schema_version")
            .or_insert_with(|| json!(READ_ENVELOPE_SCHEMA_VERSION));
        if let Some(rev) = document_revision {
            obj.insert("revision".into(), json!(rev));
        }
        let approx_bytes = serde_json::to_vec(&Value::Object(obj.clone()))
            .map(|b| b.len())
            .unwrap_or(0);
        obj.insert(
            "meta".into(),
            json!({
                "projection_level": opts.projection_level,
                "intent": opts.intent,
                "include_affordances": opts.include_affordances,
                "include_schema": opts.include_schema,
                "total_nodes": total_nodes,
                "returned_nodes": returned_nodes,
                "approx_bytes": approx_bytes,
            }),
        );
    }

    Ok(())
}

/// Build an L1 `document.tree_summary` compact response from a domain query snapshot value.
/// Returns ≤ 15% of a full `document.query` payload, truncates text at `text_preview_chars`
/// (default 64) with `truncated_text: true`, and exposes `revision` usable directly in `document.diff`.
pub fn build_tree_summary_from_domain_view(
    view: &Value,
    max_depth: Option<usize>,
    max_nodes: usize,
    text_preview_chars: usize,
    intent: Option<&str>,
    has_input_cursor: bool,
) -> Result<Value, BridgeError> {
    validate_intent(intent)?;

    let nodes = view
        .pointer("/snapshot/nodes")
        .or_else(|| view.get("nodes"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let asset = view
        .pointer("/snapshot/asset")
        .or_else(|| view.get("asset"))
        .cloned()
        .unwrap_or(Value::Null);
    let project = view.get("project").cloned().unwrap_or(Value::Null);
    let project_revision = view
        .get("project_revision")
        .and_then(Value::as_u64);
    let document_revision = view
        .pointer("/snapshot/revision")
        .or_else(|| view.get("document_revision"))
        .and_then(Value::as_u64)
        .unwrap_or(0);

    // Pre-pass: parent map & children_count per id.
    let mut parent_by_id: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut children_counts: BTreeMap<String, usize> = BTreeMap::new();
    for node in nodes {
        let CommonNodeFields { id, parent_id, .. } = extract_node_common_fields(node);
        if let Some(pid) = &parent_id {
            *children_counts.entry(pid.clone()).or_insert(0) += 1;
        }
        parent_by_id.insert(id, parent_id);
    }

    let compute_depth = |id: &str| -> usize {
        let mut depth = 0usize;
        let mut cur = id;
        let mut visited = BTreeSet::new();
        while let Some(Some(parent)) = parent_by_id.get(cur) {
            if !visited.insert(cur) || depth >= 64 {
                break;
            }
            depth += 1;
            cur = parent.as_str();
        }
        depth
    };

    let mut items = Vec::new();
    let mut truncated = false;
    let total_nodes = nodes.len();

    for node in nodes {
        let CommonNodeFields {
            id,
            node_id,
            kind,
            widget_kind,
            author_name,
            parent_id,
            text,
        } = extract_node_common_fields(node);
        if let Some(intent) = intent {
            let props = node.get("properties").and_then(Value::as_object);
            if !node_matches_intent(&kind, props, intent) {
                continue;
            }
        }
        let depth = compute_depth(&id);
        if let Some(limit_depth) = max_depth
            && depth > limit_depth
        {
            truncated = true;
            continue;
        }
        if items.len() >= max_nodes {
            truncated = true;
            break;
        }
        let children_count = children_counts.get(&id).copied().unwrap_or(0);
        let mut entry = Map::new();
        entry.insert("id".into(), json!(id));
        if let Some(nid) = node_id {
            entry.insert("node_id".into(), json!(nid));
        }
        entry.insert("author_name".into(), json!(author_name));
        entry.insert("kind".into(), json!(kind));
        if let Some(wk) = widget_kind {
            entry.insert("widget_kind".into(), json!(wk));
        }
        entry.insert("parent_id".into(), json!(parent_id));
        entry.insert("children_count".into(), json!(children_count));
        entry.insert("depth".into(), json!(depth));
        if let Some(raw_text) = text
            && !raw_text.is_empty()
        {
            let (preview, is_cut) = truncate_text_preview(&raw_text, text_preview_chars);
            entry.insert("text".into(), json!(preview));
            if is_cut {
                entry.insert("truncated_text".into(), json!(true));
            }
        }
        items.push(Value::Object(entry));
    }

    let upstream_next_cursor = view
        .pointer("/snapshot/next_cursor")
        .or_else(|| view.get("next_cursor"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if upstream_next_cursor.is_some() {
        truncated = true;
    }

    let returned_nodes = items.len();
    let mut envelope = json!({
        "schema_version": READ_ENVELOPE_SCHEMA_VERSION,
        "projection_level": "L1",
        "project": project,
        "asset": asset,
        "revision": document_revision,
        "project_revision": project_revision,
        "document_revision": document_revision,
        "truncated": truncated,
        "next_cursor": upstream_next_cursor,
        "items": items,
    });
    let approx_bytes = serde_json::to_vec(&envelope).map(|b| b.len()).unwrap_or(0);
    let total_nodes_exact = !has_input_cursor && upstream_next_cursor.is_none();
    envelope["meta"] = json!({
        "projection_level": "L1",
        "intent": intent,
        "page_nodes": total_nodes,
        "total_nodes": if total_nodes_exact { json!(total_nodes) } else { Value::Null },
        "total_nodes_exact": total_nodes_exact,
        "returned_nodes": returned_nodes,
        "approx_bytes": approx_bytes,
    });
    Ok(envelope)
}

/// Build an L0 `project.basic_info` response strictly bounded to ≤ 2 KB.
pub fn build_project_basic_info(
    project_id: &str,
    name: &str,
    project_revision: u64,
    source: &str,
    dirty: bool,
    entrypoints: Value,
    assets: &[Value],
) -> Value {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for a in assets {
        let kind = a
            .get("kind")
            .and_then(|k| {
                k.as_str()
                    .or_else(|| k.get("custom").and_then(Value::as_str))
                    .or_else(|| k.get("kind").and_then(Value::as_str))
            })
            .unwrap_or("unknown")
            .to_owned();
        *counts.entry(kind).or_insert(0) += 1;
    }

    let mut base = json!({
        "schema_version": READ_ENVELOPE_SCHEMA_VERSION,
        "projection_level": "L0",
        "project_id": project_id,
        "name": name,
        "project_revision": project_revision,
        "source": source,
        "dirty": dirty,
        "entrypoints": entrypoints,
        "total_assets": assets.len(),
        "asset_counts_by_kind": counts,
        "truncated": false,
        "assets": [],
    });

    // Reserve headroom for `meta` (~140 bytes) so final payload stays strictly <= 2048 bytes.
    let budget = PROJECT_BASIC_INFO_MAX_BYTES.saturating_sub(180);
    let mut compact_assets = Vec::new();
    let mut truncated = false;
    for a in assets {
        let kind_str = a
            .get("kind")
            .and_then(|k| {
                k.as_str()
                    .or_else(|| k.get("custom").and_then(Value::as_str))
            })
            .unwrap_or("unknown");
        let item = json!({
            "asset": a.get("id").or_else(|| a.get("asset")).cloned().unwrap_or(Value::Null),
            "path": a.get("path").cloned().unwrap_or(Value::Null),
            "kind": kind_str,
        });
        compact_assets.push(item);
        base["assets"] = Value::Array(compact_assets.clone());
        let len = serde_json::to_vec(&base).map(|b| b.len()).unwrap_or(usize::MAX);
        if len > budget {
            compact_assets.pop();
            truncated = true;
            break;
        }
    }
    base["assets"] = Value::Array(compact_assets.clone());
    base["truncated"] = json!(truncated);
    let approx_bytes = serde_json::to_vec(&base).map(|b| b.len()).unwrap_or(0) + 110;
    base["meta"] = json!({
        "projection_level": "L0",
        "total_assets": assets.len(),
        "returned_assets": compact_assets.len(),
        "approx_bytes": approx_bytes,
    });
    base
}

/// JSON Schema for `project.basic_info` (L0).
pub fn project_basic_info_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {}
    })
}

/// JSON Schema for `document.tree_summary` (L1).
pub fn document_tree_summary_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["asset"],
        "properties": {
            "asset": {
                "type": "string",
                "description": "Target asset id (`asset:<uuid>`)."
            },
            "max_depth": {
                "type": ["integer", "null"],
                "minimum": 0,
                "maximum": 64,
                "description": "Optional max tree depth from root."
            },
            "max_nodes": {
                "type": "integer",
                "minimum": 1,
                "maximum": 1024,
                "default": DEFAULT_TREE_SUMMARY_MAX_NODES
            },
            "text_preview_chars": {
                "type": "integer",
                "minimum": 8,
                "maximum": 512,
                "default": DEFAULT_TREE_SUMMARY_TEXT_MAX_CHARS
            },
            "intent": {
                "type": ["string", "null"],
                "enum": ["wiring", "layout", "rendering", "inspect", null]
            },
            "cursor": {
                "type": ["string", "null"],
                "description": "Optional pagination cursor returned as `next_cursor` from the previous truncated tree_summary call."
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_summary_last_page_marks_total_nodes_inexact_when_cursor_supplied() {
        let view = json!({
            "project": "project:00000000-0000-4000-8000-000000000001",
            "project_revision": 5,
            "snapshot": {
                "asset": "asset:00000000-0000-4000-8000-000000000002",
                "revision": 3,
                "next_cursor": null,
                "nodes": [
                    {
                        "reference": {
                            "kind": "ui.widget",
                            "identity": {
                                "identity": "document_path",
                                "document": "00000000-0000-4000-8000-000000000002",
                                "path": "ui/widget/uinode:00000000-0000-4000-8000-000000000010"
                            }
                        },
                        "properties": {
                            "ui.name": {"value": {"kind": "text", "value": "root"}}
                        }
                    }
                ]
            }
        });
        // Single-page (no input cursor, no next_cursor) -> exact total_nodes = 1
        let first_page =
            build_tree_summary_from_domain_view(&view, None, 256, 64, None, false).unwrap();
        assert_eq!(first_page["meta"]["page_nodes"], 1);
        assert_eq!(first_page["meta"]["total_nodes"], 1);
        assert_eq!(first_page["meta"]["total_nodes_exact"], true);

        // Final page of a paginated walk (input cursor present, next_cursor None) -> total_nodes_exact = false, total_nodes = null
        let last_page =
            build_tree_summary_from_domain_view(&view, None, 256, 64, None, true).unwrap();
        assert_eq!(last_page["meta"]["page_nodes"], 1);
        assert_eq!(last_page["meta"]["total_nodes"], Value::Null);
        assert_eq!(last_page["meta"]["total_nodes_exact"], false);
    }
}
