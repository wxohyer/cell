//! Versioned local protocol. Values sent by a client cannot select a Principal.
use cell_project::{ProjectCommand, ProjectDomainQuery, ProjectRevision};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(feature = "memory-authoring-test")]
use serde_json::json;

pub const PROTOCOL_VERSION: u32 = 1;
pub const REQUEST_SCHEMA_ID: &str = "cell.automation_request";
pub const REPLY_SCHEMA_ID: &str = "cell.automation_reply";
pub const INSTANCE_SCHEMA_ID: &str = "cell.automation_instance";

pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_RESULT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_OPERATIONS: usize = 128;
pub const MAX_PREPARED: usize = 32;
pub const MAX_TOMBSTONES: usize = 4096;
/// Complete terminal-body window; reserved startup facts have no TTL.
pub const TOMBSTONE_TTL_SECONDS: u64 = 600;
pub const MAX_TOMBSTONE_SUMMARY_BYTES: usize = 1024;
pub const MAX_RECEIPT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PREPARED_BYTES: usize = 32 * 1024 * 1024;

/// Fail serialization before allocating beyond the negotiated budget.
pub fn encode_bounded(value: &impl Serialize, limit: usize) -> Result<Vec<u8>, BridgeError> {
    struct Buffer {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
                return Err(std::io::Error::other("serialized JSON exceeds budget"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut buffer = Buffer {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut buffer, value)
        .map_err(|e| BridgeError::new("budget_exceeded", e.to_string()))?;
    Ok(buffer.bytes)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub schema_id: String,
    pub version: u32,
    /// Caller-generated correlation only; duplicate IDs are rejected, never replayed.
    pub request_id: String,
    pub instance: String,
    pub grant: Option<String>,
    pub request: Request,
}
/// Exact source of one authorized author read. Clients must retain this value unchanged.
/// Host startup and binding generation disambiguate reopenings of the same ProjectId.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorContext {
    pub host_startup: String,
    pub session_generation: u64,
    pub project: db::ProjectId,
    pub published_revision: ProjectRevision,
    #[serde(deserialize_with = "required_author_cursor")]
    pub author_cursor: Option<cell_project::ProjectEditCursor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Exact caller context for declared author or saved-publication requests.
    /// A nested Checked or an ordinary query is not accepted here.
    Checked {
        expected_context: AuthorContext,
        request: Box<Request>,
    },
    FunctionPackagePrepare {
        path: String,
        #[serde(deserialize_with = "super::import_protocol::strict_destination")]
        destination: cell_project::ProjectEntryRef,
        resource_path: db::AssetPath,
        display_name: String,
        expected_revision: ProjectRevision,
    },
    FunctionPackageCancel {
        prepared: String,
    },
    FunctionPackageExecution {
        intent: crate::function_package_execution::FunctionPackageExecutionIntent,
    },
    FunctionPackageCatalog {
        project: db::ProjectId,
        expected_revision: ProjectRevision,
    },
    Breakpoints {
        intent: super::BreakpointIntent,
    },
    Import3dPrepare {
        path: String,
        #[serde(deserialize_with = "super::import_protocol::strict_destination")]
        destination: cell_project::ProjectEntryRef,
        label: String,
        expected_revision: cell_project::ProjectRevision,
    },
    Import3dCancel {
        prepared: String,
    },
    Project {
        intent: super::ProjectIntent,
    },
    HeadlessGraphTrial {
        selection: super::runtime_protocol::HeadlessTrialSelection,
    },
    Runtime {
        intent: super::RuntimeIntent,
    },
    EditorUiObserve {
        context: super::editor_ui_protocol::EditorUiContext,
        expected_generation: Option<String>,
    },
    EditorUiPerform {
        context: super::editor_ui_protocol::EditorUiContext,
        expected_generation: String,
        target: uuid::Uuid,
        action: super::editor_ui_protocol::EditorUiAction,
    },
    EditorUiSelectNode {
        context: super::editor_ui_protocol::EditorUiContext,
        #[serde(deserialize_with = "super::editor_ui_protocol::strict_node_ref")]
        target: cell_semantics::SemanticRef,
    },
    Attach,
    State,
    Capabilities,
    AgentCapabilities,
    AgentQuery {
        query: ProjectDomainQuery,
        projection: cell_project::ProjectDomainProjection,
    },
    Catalog {
        query: cell_project::ProjectAssetQuery,
    },
    Query {
        query: ProjectDomainQuery,
    },
    Discover {
        query: ProjectDomainQuery,
    },
    Prepare {
        command: ProjectCommand,
        label: String,
        expected_revision: ProjectRevision,
    },
    Apply {
        prepared: String,
    },
    /// Release an unconsumed ordinary author candidate. Never cancels an applied command.
    /// Exact author cursor is intentionally unnecessary; the Host/grant/session binding remains.
    CancelPrepared {
        prepared: String,
    },
    /// Read the original Core result; correlation UUIDs do not select a CID.
    #[cfg(feature = "memory-authoring-test")]
    SessionResult {
        query: cell_project::ProjectCommandResultQuery,
    },
    Operation {
        operation: String,
    },
    OperationAck {
        operation: String,
    },
    Entrypoint {
        query: cell_project::ProjectEntrypointQuery,
    },
    ValidateSaved {
        profile: crate::publication_service::PublicationProfile,
        expected_revision: ProjectRevision,
    },
    PublishSaved {
        profile: crate::publication_service::PublicationProfile,
        expected_revision: ProjectRevision,
        output: crate::publication_delivery::NativeOutput,
    },
    ProjectSettings {
        #[serde(deserialize_with = "strict_settings_query")]
        query: cell_project::ProjectSettingsQuery,
    },
    ProjectSettingsSource {
        #[serde(deserialize_with = "strict_settings_source_query")]
        query: cell_project::ProjectSettingsSourceQuery,
    },
    ProjectFoldersSource {
        #[serde(deserialize_with = "strict_folders_source_query")]
        query: cell_project::ProjectFoldersSourceQuery,
    },
    ProjectResourceArchiveSource {
        #[serde(deserialize_with = "strict_resource_archive_source_query")]
        query: cell_project::ProjectResourceArchiveSourceQuery,
    },
    ProjectAssetPathsSource {
        #[serde(deserialize_with = "strict_asset_paths_source_query")]
        query: cell_project::ProjectAssetPathsSourceQuery,
    },
    ResourcePackagePrepare {
        path: String,
        #[serde(deserialize_with = "super::import_protocol::strict_destination")]
        destination: cell_project::ProjectEntryRef,
        expected_revision: ProjectRevision,
    },
    ResourcePackageCancel {
        prepared: String,
    },
    ResourcePackageExport {
        #[serde(deserialize_with = "super::import_protocol::strict_selection")]
        selection: Vec<cell_project::ProjectEntryRef>,
        source: crate::resource_exchange_service::ResourcePackageSource,
        expected_revision: ProjectRevision,
        output: crate::resource_exchange_delivery::NativeOutput,
    },
    SessionStatus,
    RecoveryCandidates,
    SaveSettings {
        expected_revision: ProjectRevision,
    },
    DiscardAll {
        expected_revision: ProjectRevision,
    },
    SessionClose {
        expected_revision: ProjectRevision,
    },
    RecoveryRestore {
        candidate: RecoveryCandidateRef,
    },
    RecoveryReconcile {
        operation: String,
    },
    SaveAll {
        expected_revision: ProjectRevision,
    },
    SaveDocument {
        asset: db::AssetId,
        expected_revision: ProjectRevision,
    },
    History {
        redo: bool,
        expected_revision: ProjectRevision,
    },
    View {
        intent: ViewIntent,
    },
    PreviewObserve {
        expected_generation: Option<String>,
    },
    PreviewPerform {
        asset: db::AssetId,
        expected_generation: String,
        target: uuid::Uuid,
        action: PreviewAction,
    },
    ModelPreviewObserve {
        asset: Option<db::AssetId>,
    },
    ModelPreviewControl {
        asset: db::AssetId,
        action: super::ModelPreviewAction,
    },
    EditorScreenshot {
        request: super::ScreenshotRequest,
    },
}
fn strict_folders_source_query<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<cell_project::ProjectFoldersSourceQuery, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Query {
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: cell_project::ProjectEditCursor,
        source: cell_project::ProjectFoldersSource,
    }
    let query = Query::deserialize(deserializer)?;
    Ok(cell_project::ProjectFoldersSourceQuery {
        project: query.project,
        expected_revision: query.expected_revision,
        expected_cursor: query.expected_cursor,
        source: query.source,
    })
}

fn strict_resource_archive_source_query<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<cell_project::ProjectResourceArchiveSourceQuery, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Query {
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: cell_project::ProjectEditCursor,
        source: cell_project::ProjectResourceArchiveSource,
    }
    let query = Query::deserialize(deserializer)?;
    Ok(cell_project::ProjectResourceArchiveSourceQuery {
        project: query.project,
        expected_revision: query.expected_revision,
        expected_cursor: query.expected_cursor,
        source: query.source,
    })
}

fn strict_asset_paths_source_query<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<cell_project::ProjectAssetPathsSourceQuery, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Query {
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: cell_project::ProjectEditCursor,
        source: cell_project::ProjectAssetPathsSource,
    }
    let query = Query::deserialize(deserializer)?;
    Ok(cell_project::ProjectAssetPathsSourceQuery {
        project: query.project,
        expected_revision: query.expected_revision,
        expected_cursor: query.expected_cursor,
        source: query.source,
    })
}

fn strict_settings_source_query<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<cell_project::ProjectSettingsSourceQuery, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Query {
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: cell_project::ProjectEditCursor,
        source: cell_project::ProjectSettingsSource,
    }
    let query = Query::deserialize(deserializer)?;
    Ok(cell_project::ProjectSettingsSourceQuery {
        project: query.project,
        expected_revision: query.expected_revision,
        expected_cursor: query.expected_cursor,
        source: query.source,
    })
}

fn strict_settings_query<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<cell_project::ProjectSettingsQuery, D::Error> {
    struct QueryVisitor;
    impl<'de> serde::de::Visitor<'de> for QueryVisitor {
        type Value = cell_project::ProjectSettingsQuery;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("settings query object with exactly project and expected_revision")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut project = None;
            let mut revision = None;
            while let Some(key) = map.next_key::<String>()? {
                match key.as_str() {
                    "project" => {
                        if project.is_some() {
                            return Err(serde::de::Error::duplicate_field("project"));
                        }
                        project = Some(map.next_value()?);
                    }
                    "expected_revision" => {
                        if revision.is_some() {
                            return Err(serde::de::Error::duplicate_field("expected_revision"));
                        }
                        revision = Some(map.next_value()?);
                    }
                    _ => {
                        return Err(serde::de::Error::unknown_field(
                            &key,
                            &["project", "expected_revision"],
                        ));
                    }
                }
            }
            Ok(cell_project::ProjectSettingsQuery {
                project: project.ok_or_else(|| serde::de::Error::missing_field("project"))?,
                expected_revision: revision
                    .ok_or_else(|| serde::de::Error::missing_field("expected_revision"))?,
            })
        }
    }
    deserializer.deserialize_map(QueryVisitor)
}
fn required_author_cursor<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<cell_project::ProjectEditCursor>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(None);
    }
    let object = value
        .as_object()
        .ok_or_else(|| serde::de::Error::custom("author_cursor must be an object or null"))?;
    if object.len() != 2 || !object.contains_key("session") || !object.contains_key("seq") {
        return Err(serde::de::Error::custom(
            "author_cursor requires exactly session and seq",
        ));
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(serde::de::Error::custom)
}
/// Normalize named frontend arguments into the single strict wire request.
/// Does not query the Host or fill missing revisions/context from current state.
pub fn checked_request_value(mut value: Value) -> Result<Request, BridgeError> {
    let object = value
        .as_object_mut()
        .ok_or_else(|| BridgeError::new("invalid_request", "request must be an object"))?;
    if object.get("method").and_then(Value::as_str) != Some("checked") {
        if let Some(expected_context) = object.remove("expected_context") {
            value = serde_json::json!({"method":"checked", "expected_context":expected_context, "request":value});
        }
    }
    let request: Request = serde_json::from_value(value)
        .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
    Ok(request)
}

/// Exact selected recovery identity returned by the original Session discovery port.
/// These are project virtual paths, never native paths or an implicit latest selector.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryCandidateRef {
    pub session: cell_project::ProjectEditSessionId,
    pub base_head: db::BlobId,
    pub paths: Vec<String>,
    pub first_seq: u64,
    pub last_seq: u64,
    pub trailing_bytes: usize,
    pub base_matches_current_head: bool,
}
impl RecoveryCandidateRef {
    #[cfg(feature = "memory-authoring-test")]
    pub fn from_candidate(candidate: &cell_project::session_recovery::RecoveryCandidate) -> Self {
        Self {
            session: candidate.session,
            base_head: candidate.base_head,
            paths: candidate.paths.iter().map(ToString::to_string).collect(),
            first_seq: candidate.first_seq,
            last_seq: candidate.last_seq,
            trailing_bytes: candidate.trailing_bytes,
            base_matches_current_head: candidate.base_matches_current_head,
        }
    }
    pub fn validate(&self) -> Result<Vec<cell_storage::VirtualPath>, BridgeError> {
        if self.paths.is_empty()
            || self.paths.len() > 2048
            || self.paths.iter().map(String::len).sum::<usize>() > 64 * 1024
            || self.first_seq == 0
            || self.last_seq < self.first_seq
            || self.trailing_bytes > 64 * 1024 * 1024
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "selected recovery identity exceeds its bounds",
            ));
        }
        let root = format!(
            ".cell/recovery/{}/{}",
            self.session.as_raw(),
            self.base_head.hex()
        );
        let mut seen = std::collections::BTreeSet::new();
        self.paths
            .iter()
            .map(|path| {
                let parsed = path.parse::<cell_storage::VirtualPath>().map_err(|_| {
                    BridgeError::new("invalid_request", "invalid recovery virtual path")
                })?;
                if parsed.scheme() != cell_storage::StorageScheme::Project
                    || parsed.to_string() != *path
                    || parsed.parent().is_none_or(|parent| parent.path() != root)
                    || !parsed.path().ends_with(".rec")
                    || !seen.insert(parsed.clone())
                {
                    return Err(BridgeError::new(
                        "invalid_request",
                        "recovery paths must uniquely belong to the exact selected epoch",
                    ));
                }
                Ok(parsed)
            })
            .collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "snake_case", deny_unknown_fields)]
pub enum ViewIntent {
    /// Internal Host lifecycle callback; cannot be injected as a wire view intent.
    #[serde(skip)]
    SessionClose,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    #[serde(skip)]
    EditorUi {
        operation: String,
        source: super::editor_ui_protocol::FrozenEditorUiSource,
        intent: super::editor_ui_protocol::EditorUiHostIntent,
    },
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    #[serde(skip)]
    EditorUiPoll {
        operation: String,
        sequence: u64,
    },
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    #[serde(skip)]
    EditorUiRetire {
        operation: String,
        sequence: u64,
    },
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    #[serde(skip)]
    EditorUiReadback {
        expected_generation: String,
    },
    /// Internal verified delivery only; the wire decoder cannot construct a proof.
    #[serde(skip)]
    VerifiedFunctionPackageExecution {
        proof: crate::function_package_execution::VerifiedFunctionPackageExecution,
    },
    Breakpoints {
        control: super::BreakpointIntent,
    },
    Project {
        operation: String,
        control: super::ProjectIntent,
    },
    ProjectPoll {
        sequence: u64,
    },
    Runtime {
        operation: String,
        control: Box<super::RuntimeIntent>,
    },
    RuntimePoll {
        sequence: u64,
    },
    ActivateDocument {
        asset: db::AssetId,
    },
    SetMode {
        asset: db::AssetId,
        mode: EditorMode,
    },
    Fit {
        asset: db::AssetId,
    },
    SetZoom {
        asset: db::AssetId,
        factor: f32,
    },
    SelectWidgets {
        asset: db::AssetId,
        nodes: Vec<ui_editor::UiNodeId>,
    },
    SetLayoutBounds {
        asset: db::AssetId,
        enabled: bool,
    },
    SetCanvasSize {
        asset: db::AssetId,
        width: Option<u32>,
        height: Option<u32>,
    },
    PreviewObserve {
        expected_generation: Option<String>,
    },
    PreviewPerform {
        asset: db::AssetId,
        expected_generation: String,
        target: uuid::Uuid,
        action: PreviewAction,
    },
    ModelPreviewObserve {
        asset: Option<db::AssetId>,
    },
    ModelPreviewControl {
        asset: db::AssetId,
        action: super::ModelPreviewAction,
    },
    #[serde(skip)]
    EditorScreenshot {
        operation: String,
        request: super::ScreenshotRequest,
    },
    #[serde(skip)]
    EditorScreenshotPoll {
        sequence: u64,
    },
}
/// Runtime input only: never modifies author properties or installs business bindings.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum PreviewAction {
    Focus,
    Activate,
    SetValue { value: String },
    SetTextSelection { anchor: usize, focus: usize },
    ScrollIntoView,
}
impl std::fmt::Debug for PreviewAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SetValue { .. } => f.write_str("SetValue([redacted])"),
            Self::SetTextSelection { anchor, focus } => f
                .debug_struct("SetTextSelection")
                .field("anchor", anchor)
                .field("focus", focus)
                .finish(),
            Self::Focus => f.write_str("Focus"),
            Self::Activate => f.write_str("Activate"),
            Self::ScrollIntoView => f.write_str("ScrollIntoView"),
        }
    }
}
impl PreviewAction {
    pub fn validate(&self) -> Result<(), BridgeError> {
        if matches!(self,Self::SetValue{value} if value.len()>16*1024) {
            return Err(BridgeError::new(
                "budget_exceeded",
                "preview input exceeds 16 KiB",
            ));
        }
        Ok(())
    }
    pub fn into_semantics(self) -> eui::SemanticsAction {
        match self {
            Self::Focus => eui::SemanticsAction::Focus,
            Self::Activate => eui::SemanticsAction::Activate,
            Self::SetValue { value } => eui::SemanticsAction::SetValue(value),
            Self::SetTextSelection { anchor, focus } => {
                eui::SemanticsAction::SetTextSelection { anchor, focus }
            }
            Self::ScrollIntoView => eui::SemanticsAction::ScrollIntoView,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorMode {
    Design,
    Preview,
    Logic,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BridgeError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
}
impl BridgeError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            operation: None,
        }
    }
    pub fn with_operation(mut self, operation: String) -> Self {
        self.operation = Some(operation);
        self
    }
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("unsupported", message)
    }
}
impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for BridgeError {}
impl From<std::io::Error> for BridgeError {
    fn from(e: std::io::Error) -> Self {
        Self::new("transport", e.to_string())
    }
}
impl From<cell_project::ProjectSessionPortError> for BridgeError {
    fn from(e: cell_project::ProjectSessionPortError) -> Self {
        Self::new(
            serde_json::to_value(e.code())
                .unwrap()
                .as_str()
                .unwrap_or("internal"),
            e.provider_message(),
        )
    }
}
pub type Reply = Result<Value, BridgeError>;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponseEnvelope {
    pub schema_id: String,
    pub version: u32,
    pub request_id: Option<String>,
    pub reply: Reply,
}
impl ResponseEnvelope {
    pub fn new(request_id: Option<String>, reply: Reply) -> Self {
        Self {
            schema_id: REPLY_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id,
            reply,
        }
    }
    pub fn validate(&self, request_id: &str) -> Result<(), BridgeError> {
        if self.schema_id != REPLY_SCHEMA_ID || self.version != PROTOCOL_VERSION {
            return Err(BridgeError::unsupported("automation reply format mismatch"));
        }
        if self
            .request_id
            .as_deref()
            .is_some_and(|id| id != request_id)
            || (self.request_id.is_none() && self.reply.is_ok())
        {
            return Err(BridgeError::new(
                "transport",
                "automation reply correlation mismatch",
            ));
        }
        Ok(())
    }
}
impl Envelope {
    pub fn validate(&self) -> Result<(), BridgeError> {
        if self.schema_id != REQUEST_SCHEMA_ID || self.version != PROTOCOL_VERSION {
            return Err(BridgeError::unsupported(
                "automation request format mismatch",
            ));
        }
        Ok(())
    }
}
impl Instance {
    pub fn validate(&self) -> Result<(), BridgeError> {
        if self.schema_id != INSTANCE_SCHEMA_ID || self.protocol != PROTOCOL_VERSION {
            return Err(BridgeError::unsupported(
                "automation instance format mismatch",
            ));
        }
        match self.host_kind {
            HostKind::Gui if self.project.is_some() || self.writable.is_some() => {
                return Err(BridgeError::new(
                    "invalid_request",
                    "GUI registry cannot bind a headless project",
                ));
            }
            HostKind::HeadlessSession
                if self.project.is_none()
                    || self.writable.is_none()
                    || uuid::Uuid::parse_str(&self.instance).is_err() =>
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "headless registry requires an exact startup, project and access binding",
                ));
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKind {
    #[default]
    Gui,
    HeadlessSession,
}
impl HostKind {
    fn is_gui(&self) -> bool {
        *self == Self::Gui
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub schema_id: String,
    pub protocol: u32,
    pub instance: String,
    pub pid: u32,
    pub started_unix_ms: u64,
    pub executable: String,
    pub build: String,
    pub socket: String,
    /// Absent on the original GUI registry wire, preserving its strict v1 codec.
    #[serde(default, skip_serializing_if = "HostKind::is_gui")]
    pub host_kind: HostKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<db::ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writable: Option<bool>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum OperationState {
    Pending,
    Completed {
        result: Value,
    },
    Failed {
        error: BridgeError,
    },
    Acknowledged {
        summary: Value,
    },
    /// Body retired automatically; this does not claim a client ACK.
    PayloadExpired {
        summary: Value,
    },
    Unknown,
}
/// Shared Native / opt-in Browser presentation; no query, execution or authority.
#[cfg(feature = "memory-authoring-test")]
pub fn command_result_wire(state: cell_project::ProjectCommandResultState) -> Reply {
    use cell_project::{
        ProjectCommandResultDetails as Details, ProjectCommandResultState as State,
        ProjectSettledCommandOutcome as Outcome,
    };
    let proof = match &state {
        State::Unknown => {
            json!({"command":{"status":"unknown"},"retry_safe":false,"reconciliation_required":true})
        }
        State::Settled { fact, details } => {
            let (status, saved_through) = match fact.outcome {
                Outcome::AuthorAccepted => ("accepted_in_session", None),
                Outcome::PublicationApplied { saved_through } => ("applied", Some(saved_through)),
            };
            let mut proof = json!({"command":{"command_id":fact.command_id,"status":status,"published_revision":fact.published_revision,"from":fact.from,"to":fact.to},"saved_through":saved_through,"retry_safe":false});
            if matches!(details, Details::Expired) {
                proof["known_core_outcome"] = json!(true);
                proof["result_details_expired"] = json!(true);
                proof["result_body_omitted"] = json!(true);
                proof["complete_diff"] = json!(false);
                proof["wire_error"] = json!("result_body_unavailable");
            }
            proof
        }
    };
    // The fixed header and exact typed result cannot be replaced by proof fields.
    // Proofs never synthesize an empty historical Diff.
    let mut value = json!({
        "schema_id": "cell.command_result",
        "schema_version": 1,
        "command_result": serde_json::to_value(state)
            .map_err(|_| BridgeError::new("internal", "command result encoding failed"))?,
    });
    for key in [
        "command",
        "saved_through",
        "retry_safe",
        "reconciliation_required",
        "known_core_outcome",
        "result_details_expired",
        "result_body_omitted",
        "complete_diff",
        "wire_error",
    ] {
        if let Some(field) = proof.get(key) {
            value[key] = field.clone();
        }
    }
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

#[cfg(feature = "memory-authoring-test")]
pub fn queried_command_result_wire(
    query: &cell_project::ProjectCommandResultQuery,
    state: cell_project::ProjectCommandResultState,
) -> Reply {
    let mut value = command_result_wire(state)?;
    let command_id = match &query.original {
        cell_project::ProjectCommandResultBinding::Author { request } => request.command.command_id,
        cell_project::ProjectCommandResultBinding::Save { request, .. } => request.command_id,
    };
    value["queried_command_id"] = json!(command_id);
    value["project"] = json!(query.project);
    value["command"]["command_id"] = json!(command_id);
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub fn capabilities() -> Value {
    let mut value = serde_json::json!({"schema_id":"cell.automation_capabilities","protocol":PROTOCOL_VERSION,"transport":"same_user_unix_socket", "features":["resource.function_package.prepare","resource.function_package.cancel","function_package.execution.grant","function_package.execution.revoke","function_package.catalog","editor.state","editor.capabilities","project.catalog","document.query","capabilities.discover","command.prepare","command.apply","operation.get","operation.wait","operation.ack","project.entrypoint","project.save_all","document.save","history.undo","history.redo","editor.view_intent","preview.observe","preview.perform","resource.import3d.prepare","resource.import3d.cancel","project.create","project.create_with_profile","project.recover_creation","project.open","run.start","run.test_ui","run.cancel_start","run.pause","run.resume","run.stop","run.diagnostics.revoke","run.ui_value.revoke","run.scene_animator.revoke","run.public_number.revoke","run.observe","run.ui.observe","run.ui.perform","run.interfaces"],"limits":{"function_package_archive_bytes":16_u64*1024*1024,"function_package_catalog_libraries":32,"function_package_catalog_descriptor_bytes":16_u64*1024*1024,"import_staging_jobs":2,"import_staging_output_bytes":512_u64*1024*1024,"import3d_root_bytes":64_u64*1024*1024,"import3d_input_bytes":128_u64*1024*1024,"import3d_standard_output_bytes":128_u64*1024*1024,"request_bytes":MAX_MESSAGE_BYTES,"response_bytes":MAX_RESULT_BYTES,"operations":MAX_OPERATIONS,"tombstones":MAX_TOMBSTONES,"tombstone_ttl_seconds":null,"tombstone_summary_bytes":MAX_TOMBSTONE_SUMMARY_BYTES,"prepared":MAX_PREPARED,"receipt_bytes":MAX_RECEIPT_BYTES,"prepared_bytes":MAX_PREPARED_BYTES,"prepared_ttl_seconds":300,"receipt_ttl_seconds":600},"durable_deduplication":false,"binding_operations":true,"binding_operations_scope":"formal typed behavior commands; free author binding attributes are unavailable","typed_behavior_operations":"declared by the owner domain adapter; free behavior attributes remain unavailable"});
    value["features_semantics"] = serde_json::json!(
        "recognized_protocol_operations; current authoring support is in effective_authoring"
    );
    value["normal_project_ready"] = serde_json::json!(false);
    value["recognized_prepare_commands"] = serde_json::json!(super::schema::prepare_tags());
    value["supported_prepare_commands"] = serde_json::json!([]);
    if let Some(features) = value["features"].as_array_mut() {
        features.push(serde_json::json!("command.cancel"));
        features.push(serde_json::json!("agent.capabilities"));
        features.push(serde_json::json!("agent.query"));
        features.push(serde_json::json!("agent.schema"));
        features.push(serde_json::json!("project.settings"));
        features.push(serde_json::json!("project.settings_source"));
        features.push(serde_json::json!("project.folders_source"));
        features.push(serde_json::json!("project.asset_paths_source"));
        features.push(serde_json::json!("project.resource_archive_source"));
        features.push(serde_json::json!("resource.package.prepare"));
        features.push(serde_json::json!("resource.package.cancel"));
        features.push(serde_json::json!("resource.package.export"));
        features.push(serde_json::json!("publication.validate_saved"));
        features.push(serde_json::json!("publication.publish_saved"));
        for (name, ..) in super::editor_ui_protocol::inputs() {
            features.push(serde_json::json!(name));
        }
        for (name, ..) in super::breakpoint_protocol::inputs() {
            features.push(serde_json::json!(name));
        }
        for (name, ..) in super::schema::debug_inputs() {
            features.push(serde_json::json!(name));
        }
        for (name, ..) in super::model_preview_protocol::inputs() {
            features.push(serde_json::json!(name));
        }
        for (name, ..) in super::screenshot_protocol::inputs() {
            features.push(serde_json::json!(name));
        }
    }
    value["receipt_retention"] = serde_json::json!({"body_seconds":TOMBSTONE_TTL_SECONDS,"facts":"bounded for this Host startup; never TTL-deleted","fact_capacity":MAX_TOMBSTONES,"when_full":"reject new operations; existing queries and ACK remain available","durable_deduplication":false});
    #[cfg(feature = "memory-authoring-test")]
    {
        value["features"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!("session.result"));
        value["session_result"] = super::schema::session_result_input();
    }
    value["limits"]["editor_ui"] = super::editor_ui_protocol::limits();
    value["limits"]["project_folders"] = super::schema::project_folders_limits();
    value["project_folder_authoring"] = super::schema::project_folder_authoring_profile();
    value["project_asset_path_authoring"] = super::schema::project_asset_path_authoring_profile();
    value["project_asset_lifecycle_authoring"] =
        super::schema::project_asset_lifecycle_authoring_profile();
    value["project_resource_archive"] = serde_json::json!({"method":"project_resource_archive_source","sources":["author","selected_saved","published"],"coverage":"metadata_only","complete_archive":true,"complete_saved_explorer":false,"restore_discovery":true,"authorization":"current policy; reject complete result if any archived asset.view is denied"});
    value["project_asset_paths"] = serde_json::json!({"method":"project_asset_paths_source","sources":["author","selected_saved","published"],"coverage":"asset_paths_only","complete_saved_explorer":false,"legacy_asset_list_saved":"published","source_token":"path_projection_only","catalog_token":"exact_source_raw_catalog"});
    value["limits"]["debug_inspection"] =
        super::schema::debug_inspection_bundle()["limits"].clone();
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gui_instance_wire_is_unchanged_and_headless_binding_is_complete() {
        let wire = serde_json::json!({"schema_id":INSTANCE_SCHEMA_ID,"protocol":PROTOCOL_VERSION,"instance":"original-gui","pid":1,"started_unix_ms":0,"executable":"editor","build":"v1","socket":"/private/gui.sock"});
        let mut instance: Instance = serde_json::from_value(wire.clone()).unwrap();
        instance.validate().unwrap();
        assert_eq!(instance.host_kind, HostKind::Gui);
        assert_eq!(serde_json::to_value(&instance).unwrap(), wire);
        instance.host_kind = HostKind::HeadlessSession;
        assert!(instance.validate().is_err());
        instance.instance = uuid::Uuid::new_v4().to_string();
        instance.project = Some(cell_id::IdGeneratorExt::generate(
            &mut cell_id::SystemIdGenerator,
        ));
        assert!(instance.validate().is_err());
        instance.writable = Some(false);
        instance.validate().unwrap();
        let encoded = serde_json::to_value(&instance).unwrap();
        assert_eq!(encoded["host_kind"], "headless_session");
        assert_eq!(
            serde_json::from_value::<Instance>(encoded).unwrap(),
            instance
        );
        instance.host_kind = HostKind::Gui;
        assert!(instance.validate().is_err());
    }
    #[test]
    fn envelope_cannot_accept_self_reported_principal() {
        let input = serde_json::json!({"schema_id":REQUEST_SCHEMA_ID,"version":1,"instance":"instance","request_id":"id","grant":"grant","principal":"admin","request":{"method":"state"}});
        assert!(serde_json::from_value::<Envelope>(input).is_err());
    }
    #[test]
    fn schema_identity_is_required_for_requests_replies_and_instance_registry() {
        let request = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: "id".into(),
            instance: "startup".into(),
            grant: None,
            request: Request::State,
        };
        let reply =
            ResponseEnvelope::new(Some("id".into()), Ok(serde_json::json!({"state":"ready"})));
        let instance = Instance {
            schema_id: INSTANCE_SCHEMA_ID.into(),
            protocol: PROTOCOL_VERSION,
            instance: "startup".into(),
            pid: 0,
            started_unix_ms: 0,
            executable: String::new(),
            build: String::new(),
            socket: String::new(),
            host_kind: HostKind::Gui,
            project: None,
            writable: None,
        };
        request.validate().unwrap();
        reply.validate("id").unwrap();
        instance.validate().unwrap();
        for (kind, encoded) in [
            (0, serde_json::to_value(&request).unwrap()),
            (1, serde_json::to_value(&reply).unwrap()),
            (2, serde_json::to_value(&instance).unwrap()),
        ] {
            for field in ["schema_id", if kind == 2 { "protocol" } else { "version" }] {
                let mut old = encoded.clone();
                old.as_object_mut().unwrap().remove(field);
                let accepted = match kind {
                    0 => serde_json::from_value::<Envelope>(old).is_ok(),
                    1 => serde_json::from_value::<ResponseEnvelope>(old).is_ok(),
                    _ => serde_json::from_value::<Instance>(old).is_ok(),
                };
                assert!(!accepted, "missing {field} must reject format {kind}");
            }
        }
        let mut request = request;
        request.schema_id = "unknown.request".into();
        assert!(request.validate().is_err());
        let mut reply = reply;
        reply.schema_id = REQUEST_SCHEMA_ID.into();
        assert!(reply.validate("id").is_err());
        let mut instance = instance;
        instance.protocol = 2;
        assert!(instance.validate().is_err());
    }
    #[test]
    fn reply_correlations_and_removed_migration_methods_are_strict() {
        let reply = ResponseEnvelope::new(Some("original".into()), Ok(serde_json::json!({})));
        assert!(reply.validate("reader").is_err());
        assert!(
            ResponseEnvelope::new(None, Ok(serde_json::json!({})))
                .validate("reader")
                .is_err()
        );
        assert!(
            ResponseEnvelope::new(
                None,
                Err(BridgeError::new("invalid_request", "before acceptance"))
            )
            .validate("reader")
            .is_ok()
        );
        for method in ["migration_prepare", "migration_apply"] {
            assert!(
                serde_json::from_value::<Request>(serde_json::json!({"method":method})).is_err()
            );
        }
        let features = capabilities()["features"].clone();
        assert!(
            features
                .as_array()
                .unwrap()
                .iter()
                .all(|name| !name.as_str().unwrap().starts_with("domain.migration."))
        );
    }
    #[test]
    fn bounded_encoding_has_exact_budget() {
        assert_eq!(encode_bounded(&serde_json::json!({}), 2).unwrap(), b"{}");
        assert!(encode_bounded(&serde_json::json!("secret"), 3).is_err());
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    #[test]
    fn view_logic_mode_requires_exact_asset_and_rejects_unknown_wire_fields() {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let asset: db::AssetId = SystemIdGenerator.generate();
        for mode in ["design", "preview", "logic"] {
            let wire = serde_json::json!({"method":"view","intent":{"intent":"set_mode","asset":asset,"mode":mode}});
            let request: Request = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(serde_json::to_value(request).unwrap(), wire);
        }
        for intent in [
            serde_json::json!({"intent":"set_mode","mode":"logic"}),
            serde_json::json!({"intent":"set_mode","asset":asset,"mode":"layout"}),
            serde_json::json!({"intent":"set_mode","asset":asset,"mode":"logic","target":"other"}),
        ] {
            assert!(
                serde_json::from_value::<Request>(
                    serde_json::json!({"method":"view","intent":intent})
                )
                .is_err()
            );
        }
        let schema = super::super::schema::view_intent();
        assert_eq!(schema, super::super::schema::bundle()["view_intent"]);
        let tools = super::super::mcp::tools();
        let tool = tools
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "editor.view_intent")
            .unwrap();
        assert_eq!(tool["inputSchema"]["properties"]["intent"], schema);
        let mode = schema["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|variant| variant["properties"]["intent"]["const"] == "set_mode")
            .unwrap();
        assert_eq!(
            mode["properties"]["mode"]["enum"],
            serde_json::json!(["design", "preview", "logic"])
        );
        assert_eq!(
            mode["required"],
            serde_json::json!(["intent", "asset", "mode"])
        );
        assert_eq!(mode["additionalProperties"], false);
    }
    #[test]
    fn preview_action_debug_redacts_value_and_limits_input() {
        let action = PreviewAction::SetValue {
            value: "secret-password".into(),
        };
        assert!(!format!("{action:?}").contains("secret-password"));
        assert!(action.validate().is_ok());
        assert!(
            PreviewAction::SetValue {
                value: "x".repeat(16385)
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn preview_perform_requires_exact_observation_and_has_no_binding_action() {
        assert!(
            serde_json::from_value::<Request>(
                serde_json::json!({"method":"preview_perform","action":{"action":"activate"}})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<PreviewAction>(
                serde_json::json!({"action":"bind","command":"login"})
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod p4_version_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn private_history_does_not_bypass_envelope_schema_or_version() {
        let mut envelope = Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: "startup".into(),
            grant: Some("host-negotiated".into()),
            request: Request::Runtime {
                intent: super::super::RuntimeIntent::Debug {
                    control: super::super::DebugIntent::History {
                        run: SystemIdGenerator.generate(),
                        limit: 32,
                    },
                },
            },
        };
        envelope.validate().unwrap();
        envelope.version += 1;
        assert!(envelope.validate().is_err());
        envelope.version = PROTOCOL_VERSION;
        envelope.schema_id = "unknown.request".into();
        assert!(envelope.validate().is_err());
    }
}

#[cfg(test)]
mod strict_context_tests {
    use super::*;
    #[test]
    fn author_context_requires_explicit_nullable_cursor() {
        let project: db::ProjectId =
            cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
        let mut value = serde_json::json!({"host_startup":uuid::Uuid::new_v4().to_string(),"session_generation":0,"project":project,"published_revision":0});
        assert!(serde_json::from_value::<AuthorContext>(value.clone()).is_err());
        value["author_cursor"] = Value::Null;
        assert!(serde_json::from_value::<AuthorContext>(value.clone()).is_ok());
        value["extra"] = Value::Bool(true);
        assert!(serde_json::from_value::<AuthorContext>(value).is_err());
    }
}

#[cfg(test)]
mod publication_codec_tests {
    use super::*;
    use serde_json::json;
    fn native_publication_envelope() -> Value {
        let project: db::ProjectId =
            cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
        json!({"schema_id":REQUEST_SCHEMA_ID,"version":PROTOCOL_VERSION,"request_id":uuid::Uuid::new_v4().to_string(),"instance":uuid::Uuid::new_v4().to_string(),"grant":null,"request":{"method":"checked","expected_context":{"host_startup":"original","session_generation":1,"project":project,"published_revision":1,"author_cursor":null},"request":{"method":"publish_saved","profile":"native.raster","expected_revision":1,"output":{"path":"/tmp/NativeShape.cellapp","overwrite":false}}}})
    }
    fn native_decode(value: Value) -> Result<Envelope, BridgeError> {
        super::super::editor_ui_protocol::decode_envelope(&serde_json::to_vec(&value).unwrap())
    }
    #[test]
    fn native_publication_string_profile_and_object_output_are_accepted() {
        assert!(native_decode(native_publication_envelope()).is_ok());
    }
    #[test]
    fn native_publication_rejects_map_profile() {
        let mut value = native_publication_envelope();
        value["request"]["request"]["profile"] = json!({"native.raster":null});
        assert!(
            native_decode(value).is_err(),
            "Native decoder must require the canonical string profile"
        );
    }
    #[test]
    fn native_publication_rejects_duplicate_output_fields() {
        let canonical = serde_json::to_string(&native_publication_envelope()).unwrap();
        let duplicate_path = canonical.replace(
            "\"path\":\"/tmp/NativeShape.cellapp\"",
            "\"path\":\"/tmp/NativeShape.cellapp\",\"path\":\"/tmp/Other.cellapp\"",
        );
        let duplicate_overwrite = canonical.replace(
            "\"overwrite\":false",
            "\"overwrite\":false,\"overwrite\":true",
        );
        for duplicate in [duplicate_path, duplicate_overwrite] {
            assert_ne!(
                duplicate, canonical,
                "test must insert duplicate fields before decode"
            );
            assert!(
                super::super::editor_ui_protocol::decode_envelope(duplicate.as_bytes()).is_err(),
                "Native output duplicates must fail instead of last-wins"
            );
        }
    }
    #[test]
    fn native_publication_rejects_sequence_output() {
        let mut value = native_publication_envelope();
        value["request"]["request"]["output"] = json!(["/tmp/NativeShape.cellapp", false]);
        assert!(
            native_decode(value).is_err(),
            "Native decoder must require an output object"
        );
    }
    #[test]
    fn publication_profiles_and_output_are_closed_typed_inputs() {
        let value = json!({"method":"publish_saved","profile":"native.raster","expected_revision":1,"output":{"path":"/tmp/Cell.cellapp","overwrite":false}});
        let request: Request = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(request, Request::PublishSaved { .. }));
        let mut unknown = value.clone();
        unknown["profile"] = json!("custom.profile");
        assert!(serde_json::from_value::<Request>(unknown).is_err());
        let mut extra = value.clone();
        extra["output"]["permission"] = json!("write");
        assert!(serde_json::from_value::<Request>(extra).is_err());
        let mut absent = value;
        absent["output"]
            .as_object_mut()
            .unwrap()
            .remove("overwrite");
        assert!(serde_json::from_value::<Request>(absent).is_err());
    }
}

#[cfg(test)]
mod resource_codec_tests {
    use super::*;
    use serde_json::json;
    fn checked_envelope() -> Value {
        let project: db::ProjectId =
            cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
        json!({"schema_id":REQUEST_SCHEMA_ID,"version":PROTOCOL_VERSION,"request_id":uuid::Uuid::new_v4().to_string(),"instance":uuid::Uuid::new_v4().to_string(),"grant":null,"request":{"method":"checked","expected_context":{"host_startup":"original","session_generation":1,"project":project,"published_revision":1,"author_cursor":null},"request":{"method":"resource_package_export","selection":[{"entry":"project","id":project}],"source":"author","expected_revision":1,"output":{"path":"/tmp/Export.cellpack","overwrite":false}}}})
    }
    fn decode(value: Value) -> Result<Envelope, BridgeError> {
        super::super::editor_ui_protocol::decode_envelope(&serde_json::to_vec(&value).unwrap())
    }
    #[test]
    fn native_exchange_preserves_closed_entry_source_and_output_shapes() {
        let value = checked_envelope();
        assert!(decode(value.clone()).is_ok());
        for field in ["principal", "unknown"] {
            let mut bad = value.clone();
            bad["request"]["request"]["selection"][0][field] = json!("override");
            assert!(decode(bad).is_err());
        }
        let mut bad = value.clone();
        bad["request"]["request"]["selection"] = json!([]);
        assert!(decode(bad).is_err());
        let mut bad = value.clone();
        bad["request"]["request"]["selection"] = json!({"entry":"project"});
        assert!(decode(bad).is_err());
        let mut bad = value.clone();
        bad["request"]["request"]["source"] = json!({"author":null});
        assert!(decode(bad).is_err());
        let mut bad = value;
        bad["request"]["request"]["output"] = json!(["/tmp/Export.cellpack", false]);
        assert!(decode(bad).is_err());
    }
    #[test]
    fn native_exchange_selection_budget_accepts_2048_entries_and_rejects_2049_before_export() {
        let mut value = checked_envelope();
        let entry = value["request"]["request"]["selection"][0].clone();
        value["request"]["request"]["selection"] = json!(vec![entry.clone(); 2048]);
        assert!(
            decode(value.clone()).is_ok(),
            "2048 is a syntax budget only; this test never exports"
        );
        value["request"]["request"]["selection"]
            .as_array_mut()
            .unwrap()
            .push(entry);
        assert!(decode(value).is_err());
    }
    #[test]
    fn native_exchange_rejects_entry_sequences_and_unrecognized_source_labels() {
        let value = checked_envelope();
        let project = value["request"]["expected_context"]["project"].clone();
        let mut bad = value.clone();
        bad["request"]["request"]["selection"] = json!([["project", project]]);
        assert!(decode(bad).is_err());
        for source in ["latest", "confirmed", "Saved"] {
            let mut bad = value.clone();
            bad["request"]["request"]["source"] = json!(source);
            assert!(decode(bad).is_err());
        }
    }
    #[test]
    fn native_import_destination_and_export_entries_reject_raw_duplicate_identity_fields() {
        for destination in [false, true] {
            for field in ["entry", "id", "path"] {
                let mut value = checked_envelope();
                let project = value["request"]["expected_context"]["project"].clone();
                let entry = if field == "path" {
                    json!({"entry":"folder","path":"Assets"})
                } else {
                    json!({"entry":"project","id":project})
                };
                if destination {
                    value["request"]["request"] = json!({"method":"resource_package_prepare","path":"/tmp/Source.cellpack","destination":entry,"expected_revision":1});
                } else {
                    value["request"]["request"]["selection"] = json!([entry.clone()]);
                }
                assert!(decode(value.clone()).is_ok());
                let canonical = serde_json::to_string(&value).unwrap();
                let needle = format!(
                    "\"{field}\":{}",
                    serde_json::to_string(&entry[field]).unwrap()
                );
                let duplicate = canonical.replacen(&needle, &format!("{needle},{needle}"), 1);
                assert_ne!(duplicate, canonical, "must inject raw duplicate {field}");
                assert!(
                    super::super::editor_ui_protocol::decode_envelope(duplicate.as_bytes())
                        .is_err(),
                    "duplicate {field}, destination={destination}"
                );
            }
        }
    }
    #[test]
    fn native_import_destination_is_only_exact_project_or_folder_object() {
        let mut value = checked_envelope();
        let project = value["request"]["expected_context"]["project"].clone();
        value["request"]["request"] = json!({"method":"resource_package_prepare","path":"/tmp/Source.cellpack","destination":{"entry":"project","id":project},"expected_revision":1});
        assert!(decode(value.clone()).is_ok());
        for extra in ["principal", "unknown", "kind"] {
            let mut bad = value.clone();
            bad["request"]["request"]["destination"][extra] = json!("project");
            assert!(decode(bad).is_err());
        }
        let mut bad = value.clone();
        bad["request"]["request"]["destination"] = json!(["project", project]);
        assert!(decode(bad).is_err());
        let asset: db::AssetId = cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
        let mut bad = value;
        bad["request"]["request"]["destination"] = json!({"entry":"asset","id":asset});
        assert!(decode(bad).is_err());
    }
    #[test]
    fn native_settings_query_is_exact_object_and_rejects_unknown_identity_fields() {
        let mut value = checked_envelope();
        let project = value["request"]["expected_context"]["project"].clone();
        value["request"] =
            json!({"method":"project_settings","query":{"project":project,"expected_revision":1}});
        assert!(decode(value.clone()).is_ok());
        let mut bad = value.clone();
        bad["request"]["query"]["catalog"] = json!(true);
        assert!(decode(bad).is_err());
        let mut bad = value;
        bad["request"]["query"] = json!([project, 1]);
        assert!(decode(bad).is_err());
    }
}
