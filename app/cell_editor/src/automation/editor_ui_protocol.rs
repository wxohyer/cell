//! Inspector input is a separate, source-bound channel; it is not Runtime UI.
use super::protocol::{BridgeError, Reply, Request};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

pub const EDITOR_UI_OBSERVE_TTL: Duration = Duration::from_secs(30);
pub const EDITOR_UI_INPUT_TTL: Duration = Duration::from_secs(5);
pub const EDITOR_UI_RESULT_BYTES: usize = 256 * 1024;
pub const EDITOR_UI_VALUE_BYTES: usize = 4096;
pub const EDITOR_UI_GENERATION_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorUiContext {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    #[serde(deserialize_with = "strict_graph")]
    pub graph: blueprint_editor::GraphTarget,
    pub project_revision: cell_project::ProjectRevision,
    pub document_revision: u64,
}
impl EditorUiContext {
    pub(crate) fn to_edit_context(self) -> crate::blueprint_actions::BlueprintEditContext {
        crate::blueprint_actions::BlueprintEditContext {
            project: self.project,
            asset: self.asset,
            graph: self.graph,
            project_revision: self.project_revision,
            document_revision: self.document_revision,
        }
    }
}
impl From<crate::blueprint_actions::BlueprintEditContext> for EditorUiContext {
    fn from(c: crate::blueprint_actions::BlueprintEditContext) -> Self {
        Self {
            project: c.project,
            asset: c.asset,
            graph: c.graph,
            project_revision: c.project_revision,
            document_revision: c.document_revision,
        }
    }
}
fn strict_graph<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<blueprint_editor::GraphTarget, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    enum Graph {
        Definition {
            definition: blueprint_editor::DefinitionId,
            graph: blueprint_editor::GraphId,
        },
    }
    match Graph::deserialize(d).map_err(|_| serde::de::Error::custom("invalid editor UI graph"))? {
        Graph::Definition { definition, graph } => {
            Ok(blueprint_editor::GraphTarget::Definition { definition, graph })
        }
    }
}
pub(super) fn strict_node_ref<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<cell_semantics::SemanticRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ref {
        kind: cell_semantics::SemanticName,
        identity: Identity,
    }
    #[derive(Deserialize)]
    #[serde(tag = "identity", rename_all = "snake_case", deny_unknown_fields)]
    enum Identity {
        DocumentPath {
            document: cell_id::CellId,
            path: cell_semantics::SemanticPath,
        },
    }
    let r = Ref::deserialize(d)
        .map_err(|_| serde::de::Error::custom("invalid editor UI node reference"))?;
    let Identity::DocumentPath { document, path } = r.identity;
    let r = cell_semantics::SemanticRef::document_path(r.kind, document, path);
    if blueprint_editor::parse_node_target(&r).is_none() {
        return Err(serde::de::Error::custom(
            "complete editor UI node reference required",
        ));
    }
    Ok(r)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum EditorUiAction {
    Focus,
    Activate,
    SetValue { value: String },
}
impl std::fmt::Debug for EditorUiAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Focus => "Focus",
            Self::Activate => "Activate",
            Self::SetValue { .. } => "SetValue([redacted])",
        })
    }
}
impl EditorUiAction {
    pub fn validate(&self) -> Result<(), BridgeError> {
        if matches!(self,Self::SetValue{value} if value.len()>EDITOR_UI_VALUE_BYTES) {
            return Err(BridgeError::new(
                "budget_exceeded",
                "editor UI input exceeds its byte budget",
            ));
        }
        Ok(())
    }
    pub fn into_semantics(self) -> eui::SemanticsAction {
        match self {
            Self::Focus => eui::SemanticsAction::Focus,
            Self::Activate => eui::SemanticsAction::Activate,
            Self::SetValue { value } => eui::SemanticsAction::SetValue(value),
        }
    }
}
pub fn validate_generation(s: &str) -> Result<(), BridgeError> {
    if s.is_empty() || s.len() > EDITOR_UI_GENERATION_BYTES {
        Err(BridgeError::new(
            "invalid_request",
            "invalid editor UI observation generation",
        ))
    } else {
        Ok(())
    }
}
#[derive(Clone, Debug)]
/// Non-wire routing payload; it conveys no authority without the opaque Engine proof.
pub enum EditorUiHostIntent {
    Observe {
        context: EditorUiContext,
        expected_generation: Option<String>,
    },
    Perform {
        context: EditorUiContext,
        expected_generation: String,
        target: uuid::Uuid,
        action: EditorUiAction,
    },
    SelectNode {
        context: EditorUiContext,
        target: cell_semantics::SemanticRef,
    },
}
impl EditorUiHostIntent {
    pub(crate) fn context(&self) -> EditorUiContext {
        match self {
            Self::Observe { context, .. }
            | Self::Perform { context, .. }
            | Self::SelectNode { context, .. } => *context,
        }
    }
    pub(crate) fn operation(&self) -> &'static str {
        match self {
            Self::Observe { .. } => "editor.ui.observe",
            Self::Perform { .. } => "editor.ui.perform",
            Self::SelectNode { .. } => "editor.ui.select_node",
        }
    }
    pub(crate) fn validate(&self) -> Result<(), BridgeError> {
        match self {
            Self::Observe {
                expected_generation: Some(g),
                ..
            } => validate_generation(g),
            Self::Perform {
                expected_generation,
                action,
                ..
            } => {
                validate_generation(expected_generation)?;
                action.validate()
            }
            Self::SelectNode { context, target } => {
                let Some((owner, graph, _)) = blueprint_editor::parse_node_target(target) else {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "complete editor UI node reference required",
                    ));
                };
                if owner != context.asset.into_raw() || graph != context.graph {
                    return Err(BridgeError::new(
                        "invalid_target",
                        "editor UI target differs from its context",
                    ));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
/// Trusted Host callback adapter. Completed UI consumption never claims Project acceptance.
pub(crate) enum EditorUiHostReply {
    Pending { sequence: u64 },
    Complete { result: Value },
}
impl EditorUiHostReply {
    pub(crate) fn into_reply(self) -> Reply {
        Ok(match self {
            Self::Pending { sequence } => json!({"editor_ui_pending":true,"sequence":sequence}),
            Self::Complete { result } => result,
        })
    }
    pub(crate) fn ui_consumed() -> Self {
        Self::Complete {
            result: json!({"status":"ui_consumed","dispatched":true,"author_acceptance":"not_reported","retry_safe":false}),
        }
    }
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
pub use super::engine::FrozenEditorUiSource;
#[cfg(all(unix, not(target_arch = "wasm32")))]
#[derive(Clone)]
pub(crate) struct EditorUiGuardState {
    pub session: Option<cell_project::ProjectSessionHandle>,
    pub session_generation: u64,
    pub context: Option<EditorUiContext>,
    pub selected_node: Option<blueprint_editor::NodeId>,
    pub inspector_context: Option<crate::blueprint_actions::BlueprintEditContext>,
    pub inspector_node: Option<blueprint_editor::NodeId>,
    pub active_view: Option<EditorUiViewIdentity>,
    pub inspector_root: Option<eui::WidgetId>,
    pub inspector_owner_is_editor: bool,
    pub project_writable: bool,
    pub perform_authorized_now: bool,
    pub foreign_author_pending: bool,
    pub live: bool,
}
#[cfg(all(unix, not(target_arch = "wasm32")))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EditorUiViewIdentity {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub kind: crate::editor_registry::EditorKind,
    pub document_root: eui::WidgetId,
    pub group: Option<String>,
}

/// Transport scan allocates no value tree; new editor methods then use a
/// deliberately small seed before any owned Value/Host copy is produced.
#[derive(Clone, Copy)]
struct JsonLimits {
    depth: usize,
    nodes: usize,
    collection: usize,
    key: usize,
    string: usize,
    total: usize,
}
const UI_JSON: JsonLimits = JsonLimits {
    depth: 16,
    nodes: 256,
    collection: 32,
    key: 64,
    string: 4096,
    total: 16384,
};
const TRANSPORT_JSON: JsonLimits = JsonLimits {
    depth: 128,
    nodes: super::protocol::MAX_MESSAGE_BYTES,
    collection: super::protocol::MAX_MESSAGE_BYTES,
    key: super::protocol::MAX_MESSAGE_BYTES,
    string: super::protocol::MAX_MESSAGE_BYTES,
    total: super::protocol::MAX_MESSAGE_BYTES,
};
struct JsonState {
    limits: JsonLimits,
    nodes: usize,
    strings: usize,
    editor: bool,
}
#[derive(Clone, Copy)]
enum JsonPath {
    Root,
    Params,
    Request,
    Arguments,
    Context,
    Graph,
    GraphBody,
    NodeRef,
    Identity,
    Action,
    ToolName,
    Method,
    Other,
}
struct JsonSeed<'a> {
    state: &'a mut JsonState,
    depth: usize,
    build: bool,
    path: JsonPath,
}
struct KeySeed(usize);
impl<'de> serde::de::DeserializeSeed<'de> for KeySeed {
    type Value = String;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<String, D::Error> {
        struct K(usize);
        impl<'de> serde::de::Visitor<'de> for K {
            type Value = String;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("bounded key")
            }
            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<String, E> {
                if s.len() > self.0 {
                    return Err(E::custom("key budget"));
                }
                Ok(s.to_owned())
            }
        }
        d.deserialize_str(K(self.0))
    }
}
impl JsonState {
    fn charge<E: serde::de::Error>(&mut self, n: usize) -> Result<(), E> {
        self.strings = self
            .strings
            .checked_add(n)
            .filter(|v| *v <= self.limits.total)
            .ok_or_else(|| E::custom("string budget"))?;
        Ok(())
    }
}
impl<'de> serde::de::DeserializeSeed<'de> for JsonSeed<'_> {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        if self.depth > self.state.limits.depth {
            return Err(serde::de::Error::custom("depth budget"));
        }
        self.state.nodes = self
            .state
            .nodes
            .checked_add(1)
            .filter(|n| *n <= self.state.limits.nodes)
            .ok_or_else(|| serde::de::Error::custom("node budget"))?;
        struct V<'a>(JsonSeed<'a>);
        impl<'de> serde::de::Visitor<'de> for V<'_> {
            type Value = Value;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("bounded JSON")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Value, E> {
                Ok(if self.0.build { v.into() } else { Value::Null })
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Value, E> {
                Ok(if self.0.build { v.into() } else { Value::Null })
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Value, E> {
                Ok(if self.0.build { v.into() } else { Value::Null })
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Value, E> {
                let n = serde_json::Number::from_f64(v).ok_or_else(|| E::custom("number"))?;
                Ok(if self.0.build { n.into() } else { Value::Null })
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Value, E> {
                if v.len() > self.0.state.limits.string {
                    return Err(E::custom("string budget"));
                }
                self.0.state.charge::<E>(v.len())?;
                if (matches!(self.0.path, JsonPath::ToolName) && v.starts_with("editor.ui."))
                    || (matches!(self.0.path, JsonPath::Method) && v.starts_with("editor_ui_"))
                {
                    self.0.state.editor = true;
                }
                Ok(if self.0.build {
                    Value::String(v.to_owned())
                } else {
                    Value::Null
                })
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                if self.0.build {
                    return Err(serde::de::Error::custom("unexpected editor UI collection"));
                }
                let mut v = Vec::new();
                let mut count = 0usize;
                loop {
                    // A bounded one-element probe never constructs a tree past the limit.
                    let build = self.0.build && count < self.0.state.limits.collection;
                    let next = a.next_element_seed(JsonSeed {
                        state: self.0.state,
                        depth: self.0.depth + 1,
                        build,
                        path: JsonPath::Other,
                    })?;
                    let Some(x) = next else { break };
                    if count >= self.0.state.limits.collection {
                        return Err(serde::de::Error::custom("collection budget"));
                    }
                    count += 1;
                    if self.0.build {
                        v.push(x);
                    }
                }
                Ok(if self.0.build {
                    Value::Array(v)
                } else {
                    Value::Null
                })
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                let mut keys = std::collections::BTreeSet::new();
                let mut m = serde_json::Map::new();
                while let Some(k) = a.next_key_seed(KeySeed(self.0.state.limits.key))? {
                    if self.0.build {
                        let allowed: &[&str] = match self.0.path {
                            JsonPath::Root => &[
                                "schema_id",
                                "version",
                                "request_id",
                                "instance",
                                "grant",
                                "request",
                                "jsonrpc",
                                "id",
                                "method",
                                "params",
                                "context",
                                "expected_generation",
                                "target",
                                "action",
                            ],
                            JsonPath::Params => &["name", "arguments"],
                            JsonPath::Request => &[
                                "method",
                                "context",
                                "expected_generation",
                                "target",
                                "action",
                            ],
                            JsonPath::Arguments => {
                                &["context", "expected_generation", "target", "action"]
                            }
                            JsonPath::Context => &[
                                "project",
                                "asset",
                                "graph",
                                "project_revision",
                                "document_revision",
                            ],
                            JsonPath::Graph => &["Definition"],
                            JsonPath::GraphBody => &["definition", "graph"],
                            JsonPath::NodeRef => &["kind", "identity"],
                            JsonPath::Identity => &["identity", "document", "path"],
                            JsonPath::Action => &["action", "value"],
                            _ => &[],
                        };
                        if !allowed.contains(&k.as_str()) {
                            return Err(serde::de::Error::custom("unknown editor UI field"));
                        }
                    }
                    if keys.contains(&k) {
                        return Err(serde::de::Error::custom("duplicate field"));
                    }
                    if keys.len() >= self.0.state.limits.collection {
                        return Err(serde::de::Error::custom("map budget"));
                    }
                    self.0.state.charge::<A::Error>(k.len())?;
                    let path = match (self.0.path, k.as_str()) {
                        (JsonPath::Root, "params") => JsonPath::Params,
                        (JsonPath::Root, "request") => JsonPath::Request,
                        (JsonPath::Params, "name") => JsonPath::ToolName,
                        (JsonPath::Params, "arguments") => JsonPath::Arguments,
                        (JsonPath::Root | JsonPath::Request, "method") => JsonPath::Method,
                        (JsonPath::Root | JsonPath::Request | JsonPath::Arguments, "context") => {
                            JsonPath::Context
                        }
                        (JsonPath::Context, "graph") => JsonPath::Graph,
                        (JsonPath::Graph, "Definition") => JsonPath::GraphBody,
                        (JsonPath::Root | JsonPath::Request | JsonPath::Arguments, "target") => {
                            JsonPath::NodeRef
                        }
                        (JsonPath::NodeRef, "identity") => JsonPath::Identity,
                        (JsonPath::Root | JsonPath::Request | JsonPath::Arguments, "action") => {
                            JsonPath::Action
                        }
                        _ => JsonPath::Other,
                    };
                    keys.insert(k.clone());
                    let v = a.next_value_seed(JsonSeed {
                        state: self.0.state,
                        depth: self.0.depth + 1,
                        build: self.0.build,
                        path,
                    })?;
                    if self.0.build {
                        m.insert(k, v);
                    }
                }
                Ok(if self.0.build {
                    Value::Object(m)
                } else {
                    Value::Null
                })
            }
        }
        d.deserialize_any(V(self))
    }
}
fn json_pass(bytes: &[u8], limits: JsonLimits, build: bool) -> Result<(Value, bool), BridgeError> {
    use serde::de::DeserializeSeed;
    if bytes.len() > super::protocol::MAX_MESSAGE_BYTES {
        return Err(BridgeError::new(
            "budget_exceeded",
            "request exceeds transport budget",
        ));
    }
    let mut state = JsonState {
        limits,
        nodes: 0,
        strings: 0,
        editor: false,
    };
    let mut d = serde_json::Deserializer::from_slice(bytes);
    let v = JsonSeed {
        state: &mut state,
        depth: 0,
        build,
        path: JsonPath::Root,
    }
    .deserialize(&mut d)
    .and_then(|v| d.end().map(|_| v))
    .map_err(|e| {
        if e.to_string().contains("budget") {
            BridgeError::new("budget_exceeded", "request syntax budget exceeded")
        } else {
            BridgeError::new("invalid_request", "invalid request fields")
        }
    })?;
    Ok((v, state.editor))
}
pub fn strict_json_value(bytes: &[u8]) -> Result<Value, BridgeError> {
    let v = json_pass(bytes, UI_JSON, true)?.0;
    let m = v
        .as_object()
        .ok_or_else(|| BridgeError::new("invalid_request", "editor UI object required"))?;
    // Root has three transports, each with its own exact envelope. The seed's
    // union only allows us to identify that envelope without an unbounded tree.
    let allowed: &[&str] = if m.contains_key("jsonrpc") || m.contains_key("params") {
        if v["jsonrpc"] != "2.0" || v["method"] != "tools/call" {
            return Err(BridgeError::new(
                "invalid_request",
                "invalid editor UI RPC envelope",
            ));
        }
        &["jsonrpc", "id", "method", "params"]
    } else if m.contains_key("schema_id") || m.contains_key("request") {
        &[
            "schema_id",
            "version",
            "request_id",
            "instance",
            "grant",
            "request",
        ]
    } else if m.contains_key("method") {
        &[
            "method",
            "context",
            "expected_generation",
            "target",
            "action",
        ]
    } else {
        &["context", "expected_generation", "target", "action"]
    };
    if m.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(BridgeError::new(
            "invalid_request",
            "unknown editor UI envelope field",
        ));
    }
    Ok(v)
}
/// Preserve legacy payload limits while rejecting duplicate keys. For new UI
/// tools, the first pass only scans; the owned tree is built by the small seed.
pub fn transport_json_value(bytes: &[u8]) -> Result<Value, BridgeError> {
    let (_, editor) = json_pass(bytes, TRANSPORT_JSON, false)?;
    if editor {
        strict_json_value(bytes)
    } else {
        serde_json::from_slice(bytes)
            .map_err(|_| BridgeError::new("invalid_request", "invalid request"))
    }
}
pub(super) fn decode_envelope(bytes: &[u8]) -> Result<super::protocol::Envelope, BridgeError> {
    let (_, editor) = json_pass(bytes, TRANSPORT_JSON, false)?;
    if editor {
        serde_json::from_value(strict_json_value(bytes)?)
            .map_err(|_| BridgeError::new("invalid_request", "invalid editor UI request"))
    } else {
        serde_json::from_slice(bytes)
            .map_err(|_| BridgeError::new("invalid_request", "invalid request envelope"))
    }
}
pub fn tool_request(name: &str, args: Value) -> Result<Request, BridgeError> {
    let method = match name {
        "editor.ui.observe" => "editor_ui_observe",
        "editor.ui.perform" => "editor_ui_perform",
        "editor.ui.select_node" => "editor_ui_select_node",
        _ => return Err(BridgeError::unsupported("unknown editor UI operation")),
    };
    let mut m = args
        .as_object()
        .ok_or_else(|| BridgeError::new("invalid_request", "editor UI object required"))?
        .clone();
    if m.contains_key("method") {
        return Err(BridgeError::new(
            "invalid_request",
            "editor UI method is transport-owned",
        ));
    }
    m.insert("method".into(), method.into());
    serde_json::from_value(Value::Object(m))
        .map_err(|_| BridgeError::new("invalid_request", "invalid editor UI request"))
}

/// Shared discovery schema for native Request, CLI shorthand and MCP tools.
pub fn inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    use super::schema::{object, typed_id};
    let graph = object(
        json!({"Definition":object(json!({"definition":typed_id::<blueprint_editor::DefinitionId>(),"graph":typed_id::<blueprint_editor::GraphId>()}), &["definition","graph"])}),
        &["Definition"],
    );
    let context = object(
        json!({"project":typed_id::<db::ProjectId>(),"asset":typed_id::<db::AssetId>(),"graph":graph,"project_revision":{"type":"integer","minimum":0},"document_revision":{"type":"integer","minimum":0}}),
        &[
            "project",
            "asset",
            "graph",
            "project_revision",
            "document_revision",
        ],
    );
    let generation = json!({"type":"string","minLength":1,"maxLength":EDITOR_UI_GENERATION_BYTES});
    let action = json!({"oneOf":[object(json!({"action":{"enum":["focus","activate"]}}), &["action"]),object(json!({"action":{"const":"set_value"},"value":{"type":"string","maxLength":EDITOR_UI_VALUE_BYTES,"description":"UTF-8 byte length is also checked; values are never echoed."}}), &["action","value"])]});
    let node = object(
        json!({"kind":{"const":"blueprint.node"},"identity":object(json!({"identity":{"const":"document_path"},"document":{"type":"string","format":"uuid"},"path":{"type":"string","description":"Complete node path returned by document.query; formal parse_node_target validates owner, Definition, graph and node."}}), &["identity","document","path"])}),
        &["kind", "identity"],
    );
    vec![
        (
            "editor.ui.observe",
            "Read the current loaded same-graph library-call Inspector in a standalone Blueprint or the owning UI/Scene asset Logic surface. Layout, Prefab and other node kinds are unsupported. Returns an opaque 30-second observation generation; does not activate a view or change selection. Sensitive values/options are omitted and budget excess returns no partial tree.",
            object(
                json!({"context":context,"expected_generation":generation}),
                &["context"],
            ),
            true,
        ),
        (
            "editor.ui.perform",
            "Submit one source-bound Inspector input with a fresh write grant. Exact observed generation and widget target required. Pending is not dispatch; ui_consumed means the original EUI widget consumed input, not author acceptance. Read current author state after confirmation; never replay Unknown.",
            object(
                json!({"context":context,"expected_generation":generation,"target":{"type":"string","format":"uuid"},"action":action}),
                &["context", "expected_generation", "target", "action"],
            ),
            false,
        ),
        (
            "editor.ui.select_node",
            "Select a complete node SemanticRef in the already loaded current standalone Blueprint or owning UI/Scene Logic graph. View-only; no activation, author mutation or alternate write path. Returns an operation receipt after normal frame processing.",
            object(
                json!({"context":context,"target":node}),
                &["context", "target"],
            ),
            false,
        ),
    ]
}
pub fn limits() -> Value {
    json!({"observe_ttl_seconds":EDITOR_UI_OBSERVE_TTL.as_secs(),"input_ttl_seconds":EDITOR_UI_INPUT_TTL.as_secs(),"result_bytes":EDITOR_UI_RESULT_BYTES,"set_value_bytes":EDITOR_UI_VALUE_BYTES,"nodes":256,"depth":32,"options":64,"string_bytes":4096,"total_string_bytes":32768,"child_slots":1024,"input_lane":1,"wire_depth":UI_JSON.depth,"wire_nodes":UI_JSON.nodes,"wire_collection":UI_JSON.collection,"wire_key_bytes":UI_JSON.key,"wire_string_bytes":UI_JSON.string,"wire_total_string_bytes":UI_JSON.total})
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    fn context() -> EditorUiContext {
        EditorUiContext {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            graph: blueprint_editor::GraphTarget::Definition {
                definition: SystemIdGenerator.generate(),
                graph: SystemIdGenerator.generate(),
            },
            project_revision: cell_project::ProjectRevision::new(7),
            document_revision: 11,
        }
    }
    fn args() -> Value {
        json!({"context":context(),"expected_generation":"opaque-observe","target":uuid::Uuid::new_v4(),"action":{"action":"set_value","value":"private-input"}})
    }
    #[test]
    fn editor_ui_wire_complete_context_and_all_three_tools_roundtrip() {
        let c = context();
        for (name, args) in [
            ("editor.ui.observe", json!({"context":c})),
            ("editor.ui.perform", args()),
            (
                "editor.ui.select_node",
                json!({"context":c,"target":blueprint_editor::node_semantic_ref(c.asset.into_raw(),c.graph,SystemIdGenerator.generate())}),
            ),
        ] {
            let request = tool_request(name, args.clone()).unwrap();
            let bytes = serde_json::to_vec(&request).unwrap();
            let decoded: Request =
                serde_json::from_value(transport_json_value(&bytes).unwrap()).unwrap();
            assert_eq!(
                serde_json::to_value(decoded).unwrap(),
                serde_json::to_value(request).unwrap()
            );
        }
        assert_eq!(inputs().len(), 3);
        assert_eq!(limits()["observe_ttl_seconds"], 30);
        assert_eq!(limits()["input_ttl_seconds"], 5);
    }
    #[test]
    fn editor_ui_wire_rejects_unknown_fields_at_every_identity_layer() {
        let c = context();
        let node = blueprint_editor::node_semantic_ref(
            c.asset.into_raw(),
            c.graph,
            SystemIdGenerator.generate(),
        );
        let baseline = json!({"method":"editor_ui_select_node","context":c,"target":node});
        for pointer in [
            "",
            "/context",
            "/context/graph",
            "/context/graph/Definition",
            "/target",
            "/target/identity",
        ] {
            let mut value = baseline.clone();
            value
                .pointer_mut(pointer)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("private-extra".into(), json!({"do_not_echo":"secret"}));
            let error = transport_json_value(&serde_json::to_vec(&value).unwrap()).unwrap_err();
            assert!(!error.to_string().contains("secret"));
            assert!(!error.to_string().contains("private-extra"));
            assert!(
                serde_json::from_value::<Request>(value).is_err(),
                "{pointer}"
            );
        }
    }
    #[test]
    fn editor_ui_wire_duplicate_keys_fail_before_value_or_cli_mcp_conversion() {
        let raw=serde_json::to_string(&json!({"method":"editor_ui_perform","context":context(),"expected_generation":"old","target":uuid::Uuid::new_v4(),"action":{"action":"set_value","value":"secret"}})).unwrap();
        for modified in [
            raw.replacen(
                "\"method\":",
                "\"method\":\"editor_ui_observe\",\"method\":",
                1,
            ),
            raw.replace(
                "\"value\":\"secret\"",
                "\"value\":\"do-not-echo\",\"value\":\"secret\"",
            ),
            raw.replace(
                "\"document_revision\":11",
                "\"document_revision\":10,\"document_revision\":11",
            ),
        ] {
            assert_ne!(modified, raw);
            let error = transport_json_value(modified.as_bytes()).unwrap_err();
            assert!(!error.to_string().contains("secret"));
            assert!(!error.to_string().contains("do-not-echo"));
        }
        let mcp = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"editor.ui.perform","arguments":{}}}}}"#,
            serde_json::to_string(&args()).unwrap().replace(
                "\"value\":\"private-input\"",
                "\"value\":\"a\",\"value\":\"b\""
            )
        );
        assert!(transport_json_value(mcp.as_bytes()).is_err());
    }
    #[test]
    fn editor_ui_wire_uses_formal_full_node_parser_and_context_scope() {
        let c = context();
        let target = blueprint_editor::node_semantic_ref(
            c.asset.into_raw(),
            c.graph,
            SystemIdGenerator.generate(),
        );
        let valid = EditorUiHostIntent::SelectNode {
            context: c,
            target: target.clone(),
        };
        valid.validate().unwrap();
        let mut foreign = c;
        foreign.asset = SystemIdGenerator.generate();
        assert_eq!(
            EditorUiHostIntent::SelectNode {
                context: foreign,
                target: target.clone()
            }
            .validate()
            .unwrap_err()
            .code,
            "invalid_target"
        );
        let mut value = json!({"method":"editor_ui_select_node","context":c,"target":target});
        value["target"]["identity"]["path"] = json!(format!(
            "nodes/{}",
            SystemIdGenerator.generate::<blueprint_editor::NodeId>()
        ));
        assert!(serde_json::from_value::<Request>(value).is_err());
    }
    #[test]
    fn editor_ui_wire_seed_budget_precedes_owned_tree_and_error_is_private() {
        let mut legal = args();
        legal["action"]["value"] = json!("x".repeat(EDITOR_UI_VALUE_BYTES));
        let request = tool_request(
            "editor.ui.perform",
            strict_json_value(&serde_json::to_vec(&legal).unwrap()).unwrap(),
        )
        .unwrap();
        let Request::EditorUiPerform { action, .. } = request else {
            panic!()
        };
        action.validate().unwrap();
        let mut huge = legal;
        huge["action"]["value"] = json!("x".repeat(EDITOR_UI_VALUE_BYTES + 1));
        assert_eq!(
            strict_json_value(&serde_json::to_vec(&huge).unwrap())
                .unwrap_err()
                .code,
            "budget_exceeded"
        );
        for hostile in [
            r#"{"action":{"action":"set_value","value":[[[]]]}}"#.to_owned(),
            format!("{{\"unknown\":{}0{}}}", "[".repeat(40), "]".repeat(40)),
            format!("{{\"{}\":0}}", "k".repeat(65)),
        ] {
            assert!(strict_json_value(hostile.as_bytes()).is_err());
        }
        let mut state = JsonState {
            limits: UI_JSON,
            nodes: UI_JSON.nodes,
            strings: 0,
            editor: false,
        };
        use serde::de::DeserializeSeed;
        assert!(
            JsonSeed {
                state: &mut state,
                depth: 0,
                build: true,
                path: JsonPath::Root
            }
            .deserialize(&mut serde_json::Deserializer::from_slice(b"null"))
            .is_err()
        );
    }
    #[test]
    fn editor_ui_tools_and_discovery_publish_same_strict_schemas() {
        let tools = super::super::mcp::tools();
        let caps = super::super::protocol::capabilities();
        for (name, _, input, _) in inputs() {
            assert_eq!(input["additionalProperties"], false);
            let tool = tools
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["name"] == name)
                .unwrap();
            assert_eq!(tool["inputSchema"], input);
            assert!(caps["features"].as_array().unwrap().contains(&json!(name)));
        }
        assert_eq!(
            format!(
                "{:?}",
                EditorUiAction::SetValue {
                    value: "private-input".into()
                }
            ),
            "SetValue([redacted])"
        );
        assert!(
            serde_json::from_value::<super::super::protocol::ViewIntent>(
                json!({"intent":"editor_ui","action":"activate"})
            )
            .is_err()
        );
    }
}
