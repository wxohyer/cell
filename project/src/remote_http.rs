//! Versioned HTTP implementation of the remote project gateway.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::{ProjectId, ProjectManifest, ResourceCatalog};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::session_port::project_browser_query_port_error;
use crate::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandResult,
    ProjectCreateRequest, ProjectDomainAdapter, ProjectEntryRef, ProjectExplorerSnapshot,
    ProjectHistoryState, ProjectLocator, ProjectSessionAdapterPort, ProjectSessionCommandPort,
    ProjectSessionErrorCode, ProjectSessionExternalPort, ProjectSessionExternalState,
    ProjectSessionFuture, ProjectSessionHandle, ProjectSessionPortError, ProjectSessionQueryPort,
    ProjectStoreCapabilities, ProjectStoreError, ProjectStoreErrorCode, ProjectStoreFuture,
    ProjectStoreRecord, RemoteProjectGateway, RemoteProjectGatewayHandle,
    project_browser_snapshot_from_explorer_snapshot,
};

pub const REMOTE_PROJECT_API_VERSION: u32 = 1;

#[derive(Clone, Debug)]
pub struct HttpRemoteProjectConfig {
    base_url: Url,
    bearer_token: Option<String>,
    timeout: Duration,
    max_request_bytes: usize,
    max_response_bytes: usize,
}

impl HttpRemoteProjectConfig {
    pub fn new(base_url: &str) -> Result<Self, ProjectStoreError> {
        let mut base_url = Url::parse(base_url).map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "configure remote gateway",
                error,
            )
        })?;
        let secure = base_url.scheme() == "https";
        let local = base_url.scheme() == "http"
            && base_url
                .host_str()
                .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "::1"));
        if !secure && !local {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "configure remote gateway",
                "remote project endpoints require HTTPS except for loopback development",
            ));
        }
        base_url.set_query(None);
        base_url.set_fragment(None);
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }
        Ok(Self {
            base_url,
            bearer_token: None,
            timeout: Duration::from_secs(30),
            max_request_bytes: 2 * 1024 * 1024,
            max_response_bytes: 8 * 1024 * 1024,
        })
    }

    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        let token = token.into();
        self.bearer_token = (!token.trim().is_empty()).then_some(token);
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.max(Duration::from_millis(1));
        self
    }

    pub fn with_body_limits(mut self, request_bytes: usize, response_bytes: usize) -> Self {
        self.max_request_bytes = request_bytes;
        self.max_response_bytes = response_bytes;
        self
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteHttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteHttpRequest {
    pub method: RemoteHttpMethod,
    pub path: String,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteHttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub trait RemoteHttpTransport {
    fn execute(&self, request: RemoteHttpRequest) -> ProjectStoreFuture<'_, RemoteHttpResponse>;
}

#[cfg(not(target_arch = "wasm32"))]
pub type RemoteHttpTransportHandle = Arc<dyn RemoteHttpTransport + Send + Sync>;

#[cfg(target_arch = "wasm32")]
pub type RemoteHttpTransportHandle = std::rc::Rc<dyn RemoteHttpTransport>;

pub struct HttpRemoteProjectGateway {
    transport: RemoteHttpTransportHandle,
    request_ids: Mutex<SystemIdGenerator>,
}

impl HttpRemoteProjectGateway {
    pub fn new(config: HttpRemoteProjectConfig) -> Result<Self, ProjectStoreError> {
        Ok(Self {
            transport: default_transport(config)?,
            request_ids: Mutex::new(SystemIdGenerator),
        })
    }

    pub fn with_transport(transport: RemoteHttpTransportHandle) -> Self {
        Self {
            transport,
            request_ids: Mutex::new(SystemIdGenerator),
        }
    }

    fn next_request_id(&self) -> Result<ProjectCommandId, ProjectStoreError> {
        Ok(self
            .request_ids
            .lock()
            .map_err(|_| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Internal,
                    "create remote request ID",
                    "request ID generator poisoned",
                )
            })?
            .generate())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn http_remote_gateway_handle(gateway: HttpRemoteProjectGateway) -> RemoteProjectGatewayHandle {
    Arc::new(gateway)
}

#[cfg(target_arch = "wasm32")]
pub fn http_remote_gateway_handle(gateway: HttpRemoteProjectGateway) -> RemoteProjectGatewayHandle {
    std::rc::Rc::new(gateway)
}

impl RemoteProjectGateway for HttpRemoteProjectGateway {
    fn capabilities(&self) -> ProjectStoreCapabilities {
        ProjectStoreCapabilities {
            create: true,
            open: true,
            list: true,
            delete: true,
            persistent_user_state: true,
        }
    }

    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        Box::pin(async move {
            let response: RemoteProjectListResponse = request_store_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Get,
                "cell-baseline-1/v1/projects".into(),
                None::<&()>,
            )
            .await?;
            require_protocol(response.schema_version)?;
            Ok(response
                .projects
                .into_iter()
                .map(|project| ProjectStoreRecord {
                    project_id: project.project_id,
                    name: project.name,
                    locator: ProjectLocator::RemoteProject(project.remote_id),
                })
                .collect())
        })
    }

    fn create_project(
        &self,
        request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async move {
            let requested_remote_id = match request.locator {
                None => None,
                Some(ProjectLocator::RemoteProject(remote_id)) => Some(remote_id),
                Some(locator) => return Err(ProjectStoreError::InvalidLocator(locator)),
            };
            let body = RemoteCreateProjectRequest {
                format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                schema_version: REMOTE_PROJECT_API_VERSION,
                client_request_id: self.next_request_id()?,
                name: request.name,
                requested_remote_id,
            };
            let opened: RemoteOpenSessionResponse = request_store_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Post,
                "cell-baseline-1/v1/projects".into(),
                Some(&body),
            )
            .await?;
            remote_session_handle(self.transport.clone(), opened)
        })
    }

    fn open_project(
        &self,
        remote_id: String,
        access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async move {
            let body = RemoteOpenSessionRequest {
                format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                schema_version: REMOTE_PROJECT_API_VERSION,
                client_request_id: self.next_request_id()?,
                access_mode,
            };
            let opened: RemoteOpenSessionResponse = request_store_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Post,
                format!(
                    "cell-baseline-1/v1/projects/{}/sessions",
                    encode_segment(&remote_id)
                ),
                Some(&body),
            )
            .await?;
            remote_session_handle(self.transport.clone(), opened)
        })
    }

    fn delete_project(&self, remote_id: String) -> ProjectStoreFuture<'_, ()> {
        Box::pin(async move {
            request_store_empty(
                self.transport.as_ref(),
                RemoteHttpMethod::Delete,
                format!("cell-baseline-1/v1/projects/{}", encode_segment(&remote_id)),
            )
            .await
        })
    }

    fn read_user_state(
        &self,
        project: ProjectId,
        key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
        let key = key.to_owned();
        Box::pin(async move {
            let response: RemoteUserStateResponse = request_store_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Get,
                format!(
                    "cell-baseline-1/v1/projects/by-id/{}/user-state/{}",
                    project.as_raw(),
                    encode_segment(&key)
                ),
                None::<&()>,
            )
            .await?;
            require_protocol(response.schema_version)?;
            Ok(response.bytes)
        })
    }

    fn write_user_state(
        &self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()> {
        let key = key.to_owned();
        Box::pin(async move {
            let body = RemoteUserStateRequest {
                format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                schema_version: REMOTE_PROJECT_API_VERSION,
                bytes,
            };
            request_store_json::<_, RemoteEmptyResponse>(
                self.transport.as_ref(),
                RemoteHttpMethod::Put,
                format!(
                    "cell-baseline-1/v1/projects/by-id/{}/user-state/{}",
                    project.as_raw(),
                    encode_segment(&key)
                ),
                Some(&body),
            )
            .await?;
            Ok(())
        })
    }
}

struct HttpRemoteProjectSession {
    handle_id: cell_id::CellId,
    transport: RemoteHttpTransportHandle,
    session_id: String,
    manifest: ProjectManifest,
    state: RwLock<RemoteSessionState>,
    adapter_domains: Mutex<BTreeSet<String>>,
    command_ids: Mutex<SystemIdGenerator>,
}

impl ProjectSessionQueryPort for HttpRemoteProjectSession {
    fn query_domain(
        &self,
        request: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async move {
            let asset = request.asset;
            let response: crate::ProjectDomainView = request_session_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Post,
                format!(
                    "cell-baseline-1/v1/sessions/{}/domain-query",
                    encode_segment(&self.session_id)
                ),
                Some(&request),
            )
            .await?;
            if response.project != self.manifest.project_id
                || response.asset != asset
                || response.snapshot.schema_version != cell_semantics::SEMANTIC_SCHEMA_VERSION
                || response.schema.schema_version != cell_semantics::SEMANTIC_SCHEMA_VERSION
                || serde_json::to_vec(&response)
                    .map_err(|e| internal_session_error("query domain", e.to_string()))?
                    .len()
                    > crate::DOMAIN_QUERY_MAX_BYTES
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "query domain",
                    "remote domain identity, protocol or response budget mismatch",
                ));
            }
            Ok(response)
        })
    }

    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(self.read_state("read explorer snapshot")?.explorer.clone())
    }

    fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        let state = self.read_state("read browser snapshot")?;
        project_browser_snapshot_from_explorer_snapshot(&state.explorer, location)
            .map_err(project_browser_query_port_error)
    }

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.read_state("read history")?.history)
    }

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(self.read_state("read catalog")?.catalog.clone())
    }
}

impl ProjectSessionAdapterPort for HttpRemoteProjectSession {
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(self
            .adapter_domains
            .lock()
            .map_err(|_| {
                internal_session_error("list adapter domains", "adapter registry poisoned")
            })?
            .iter()
            .cloned()
            .collect())
    }

    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.adapter_domains
            .lock()
            .map_err(|_| internal_session_error("register adapter", "adapter registry poisoned"))?
            .insert(adapter.domain().as_str().to_owned());
        Ok(())
    }

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self
            .adapter_domains
            .lock()
            .map_err(|_| internal_session_error("count adapters", "adapter registry poisoned"))?
            .len())
    }
}

impl ProjectSessionCommandPort for HttpRemoteProjectSession {
    fn prepare_command(
        &self,
        command: ProjectCommand,
        label: String,
        expected_revision: crate::ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedCommand> {
        Box::pin(async move {
            if matches!(
                command,
                ProjectCommand::UpdateProjectSettings { .. }
                    | ProjectCommand::RefreshProjectSettings { .. }
            ) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "prepare project settings",
                    "remote provider has not declared the project settings publication protocol",
                ));
            }
            let request = RemotePrepareCommandRequest {
                format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
                command_id: SystemIdGenerator.generate(),
                expected_revision,
                command,
                label,
            };
            let response: RemotePrepareCommandResponse = request_session_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Post,
                format!(
                    "cell-baseline-1/v1/sessions/{}/prepared-commands",
                    encode_segment(&self.session_id)
                ),
                Some(&request),
            )
            .await?;
            let binding = db::BlobId::for_bytes(
                &serde_json::to_vec(&(&request, &response.preview))
                    .map_err(|e| internal_session_error("prepare command", e.to_string()))?,
            );
            if response.schema_version != cell_semantics::SEMANTIC_SCHEMA_VERSION
                || response.preview.command_id != request.command_id
                || response.preview.expected_revision != expected_revision
                || response.binding != binding
                || response.token.is_empty()
                || response.token.len() > 1024
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidRequest,
                    "prepare command",
                    "remote prepared response does not bind the reviewed request",
                ));
            }
            Ok(crate::ProjectPreparedCommand {
                preview: response.preview,
                body: crate::prepared::PreparedCommandBody::Remote {
                    session: self.handle_id.to_string(),
                    token: response.token,
                    binding,
                },
            })
        })
    }
    fn apply_prepared(
        &self,
        plan: crate::ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            let crate::prepared::PreparedCommandBody::Remote {
                session,
                token,
                binding,
            } = plan.body
            else {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidRequest,
                    "apply prepared command",
                    "plan belongs to another provider",
                ));
            };
            if session != self.handle_id.to_string() {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidRequest,
                    "apply prepared command",
                    "plan belongs to another session handle",
                ));
            }
            let request = RemoteApplyPreparedRequest {
                format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
                token,
                binding,
            };
            let response: RemoteCommandResponse = request_session_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Post,
                format!(
                    "cell-baseline-1/v1/sessions/{}/prepared-commands/apply",
                    encode_segment(&self.session_id)
                ),
                Some(&request),
            )
            .await?;
            require_session_protocol(response.schema_version, "apply prepared command")?;
            if response.result.command_id != plan.preview.command_id
                || (response.result.status == crate::ProjectCommandStatus::Applied
                    && response.result.diff.changes != plan.preview.changes)
            {
                return Err(internal_session_error(
                    "apply prepared command",
                    "remote command identity mismatch",
                ));
            }
            self.replace_state("apply prepared command", response.state)?;
            Ok(response.result)
        })
    }

    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        Box::pin(async move {
            if matches!(
                command,
                ProjectCommand::UpdateProjectSettings { .. }
                    | ProjectCommand::RefreshProjectSettings { .. }
            ) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "execute project settings",
                    "remote provider has not declared the project settings publication protocol",
                ));
            }
            let domains = self
                .adapter_domains
                .lock()
                .map_err(|_| {
                    internal_session_error("execute command", "adapter registry poisoned")
                })?
                .iter()
                .cloned()
                .collect();
            let client_command_id = self
                .command_ids
                .lock()
                .map_err(|_| {
                    internal_session_error("execute command", "command ID generator poisoned")
                })?
                .generate();
            let body = RemoteCommandRequest {
                format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                schema_version: REMOTE_PROJECT_API_VERSION,
                client_command_id,
                label,
                command,
                adapter_domains: domains,
            };
            let response: RemoteCommandResponse = request_session_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Post,
                format!(
                    "cell-baseline-1/v1/sessions/{}/commands",
                    encode_segment(&self.session_id)
                ),
                Some(&body),
            )
            .await?;
            require_session_protocol(response.schema_version, "execute command")?;
            self.replace_state("execute command", response.state)?;
            Ok(response.result)
        })
    }
}

impl ProjectSessionExternalPort for HttpRemoteProjectSession {
    fn poll_external_changes(
        &self,
    ) -> Result<ProjectSessionExternalState, ProjectSessionPortError> {
        Ok(self
            .read_state("poll external changes")?
            .external_changes
            .clone())
    }

    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            let response: RemoteStateResponse = request_session_json(
                self.transport.as_ref(),
                RemoteHttpMethod::Post,
                format!(
                    "cell-baseline-1/v1/sessions/{}/reload",
                    encode_segment(&self.session_id)
                ),
                Some(&RemoteEmptyRequest {
                    format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                    schema_version: REMOTE_PROJECT_API_VERSION,
                }),
            )
            .await?;
            require_session_protocol(response.schema_version, "reload external changes")?;
            self.replace_state("reload external changes", response.state)
        })
    }
}

impl HttpRemoteProjectSession {
    fn read_state(
        &self,
        operation: &'static str,
    ) -> Result<std::sync::RwLockReadGuard<'_, RemoteSessionState>, ProjectSessionPortError> {
        self.state
            .read()
            .map_err(|_| internal_session_error(operation, "remote session state poisoned"))
    }

    fn replace_state(
        &self,
        operation: &'static str,
        state: RemoteSessionState,
    ) -> Result<(), ProjectSessionPortError> {
        *self
            .state
            .write()
            .map_err(|_| internal_session_error(operation, "remote session state poisoned"))? =
            state;
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteProjectSummary {
    pub remote_id: String,
    pub project_id: ProjectId,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteProjectListResponse {
    pub format_generation: String,
    pub schema_version: u32,
    pub projects: Vec<RemoteProjectSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteCreateProjectRequest {
    pub format_generation: String,
    pub schema_version: u32,
    pub client_request_id: ProjectCommandId,
    pub name: String,
    pub requested_remote_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteOpenSessionRequest {
    pub format_generation: String,
    pub schema_version: u32,
    pub client_request_id: ProjectCommandId,
    pub access_mode: ProjectAccessMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteOpenSessionResponse {
    pub format_generation: String,
    pub schema_version: u32,
    pub session_id: String,
    pub remote_id: String,
    pub manifest: ProjectManifest,
    pub state: RemoteSessionState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteSessionState {
    pub explorer: ProjectExplorerSnapshot,
    pub history: ProjectHistoryState,
    pub catalog: ResourceCatalog,
    #[serde(default)]
    pub external_changes: ProjectSessionExternalState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteCommandRequest {
    pub format_generation: String,
    pub schema_version: u32,
    pub client_command_id: ProjectCommandId,
    pub label: String,
    pub command: ProjectCommand,
    pub adapter_domains: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteCommandResponse {
    pub format_generation: String,
    pub schema_version: u32,
    pub result: ProjectCommandResult,
    pub state: RemoteSessionState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteStateResponse {
    pub format_generation: String,
    pub schema_version: u32,
    pub state: RemoteSessionState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteUserStateRequest {
    pub format_generation: String,
    pub schema_version: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteUserStateResponse {
    pub format_generation: String,
    pub schema_version: u32,
    pub bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteEmptyRequest {
    pub format_generation: String,
    pub schema_version: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteEmptyResponse {
    pub format_generation: String,
    pub schema_version: u32,
}
impl Default for RemoteEmptyResponse {
    fn default() -> Self {
        Self {
            format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
            schema_version: REMOTE_PROJECT_API_VERSION,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
struct RemoteErrorEnvelope {
    code: Option<String>,
    message: Option<String>,
}

async fn request_store_json<B: Serialize + ?Sized, R: DeserializeOwned>(
    transport: &dyn RemoteHttpTransport,
    method: RemoteHttpMethod,
    path: String,
    body: Option<&B>,
) -> Result<R, ProjectStoreError> {
    let body = body
        .map(|value| {
            let mut encoded = serde_json::to_value(value)?;
            if let Some(object) = encoded.as_object_mut() {
                object.insert(
                    "format_generation".into(),
                    db::CELL_FORMAT_GENERATION.into(),
                );
            }
            serde_json::to_vec(&encoded)
        })
        .transpose()
        .map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::Internal,
                "encode remote request",
                error,
            )
        })?
        .unwrap_or_default();
    let response = transport
        .execute(RemoteHttpRequest { method, path, body })
        .await?;
    decode_store_response(response)
}

async fn request_store_empty(
    transport: &dyn RemoteHttpTransport,
    method: RemoteHttpMethod,
    path: String,
) -> Result<(), ProjectStoreError> {
    let response = transport
        .execute(RemoteHttpRequest {
            method,
            path,
            body: Vec::new(),
        })
        .await?;
    if (200..300).contains(&response.status) {
        Ok(())
    } else {
        Err(store_status_error(response))
    }
}

async fn request_session_json<B: Serialize + ?Sized, R: DeserializeOwned>(
    transport: &dyn RemoteHttpTransport,
    method: RemoteHttpMethod,
    path: String,
    body: Option<&B>,
) -> Result<R, ProjectSessionPortError> {
    let body = body
        .map(|value| {
            let mut encoded = serde_json::to_value(value)?;
            if let Some(object) = encoded.as_object_mut() {
                object.insert(
                    "format_generation".into(),
                    db::CELL_FORMAT_GENERATION.into(),
                );
            }
            serde_json::to_vec(&encoded)
        })
        .transpose()
        .map_err(|error| internal_session_error("encode remote request", error.to_string()))?
        .unwrap_or_default();
    let response = transport
        .execute(RemoteHttpRequest { method, path, body })
        .await
        .map_err(store_to_session_error)?;
    decode_session_response(response)
}

fn decode_store_response<R: DeserializeOwned>(
    response: RemoteHttpResponse,
) -> Result<R, ProjectStoreError> {
    if !(200..300).contains(&response.status) {
        return Err(store_status_error(response));
    }
    let header: serde_json::Value = serde_json::from_slice(&response.body).unwrap_or_default();
    if header["format_generation"] != db::CELL_FORMAT_GENERATION {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Unsupported,
            "decode remote response",
            "unsupported Cell format generation",
        ));
    }
    serde_json::from_slice(&response.body).map_err(|error| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Transport,
            "decode remote response",
            error,
        )
    })
}

fn decode_session_response<R: DeserializeOwned>(
    response: RemoteHttpResponse,
) -> Result<R, ProjectSessionPortError> {
    if !(200..300).contains(&response.status) {
        return Err(session_status_error(response));
    }
    let header: serde_json::Value = serde_json::from_slice(&response.body).unwrap_or_default();
    if header["format_generation"] != db::CELL_FORMAT_GENERATION {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            "decode remote response",
            "unsupported Cell format generation",
        ));
    }
    serde_json::from_slice(&response.body).map_err(|error| {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::Transport,
            "decode remote response",
            error.to_string(),
        )
    })
}

fn store_status_error(response: RemoteHttpResponse) -> ProjectStoreError {
    let envelope = serde_json::from_slice::<RemoteErrorEnvelope>(&response.body).ok();
    let code = envelope
        .as_ref()
        .and_then(|value| value.code.as_deref())
        .map(store_wire_code)
        .unwrap_or_else(|| store_status_code(response.status));
    let message = envelope
        .and_then(|value| value.message)
        .unwrap_or_else(|| format!("remote server returned HTTP {}", response.status));
    ProjectStoreError::provider_with_code(code, "remote request", message)
}

fn session_status_error(response: RemoteHttpResponse) -> ProjectSessionPortError {
    let envelope = serde_json::from_slice::<RemoteErrorEnvelope>(&response.body).ok();
    let code = envelope
        .as_ref()
        .and_then(|value| value.code.as_deref())
        .map(session_wire_code)
        .unwrap_or_else(|| session_status_code(response.status));
    let message = envelope
        .and_then(|value| value.message)
        .unwrap_or_else(|| format!("remote server returned HTTP {}", response.status));
    ProjectSessionPortError::new(code, "remote request", message)
}

fn store_wire_code(code: &str) -> ProjectStoreErrorCode {
    match code {
        "invalid_request" => ProjectStoreErrorCode::InvalidRequest,
        "not_found" => ProjectStoreErrorCode::NotFound,
        "already_exists" => ProjectStoreErrorCode::AlreadyExists,
        "lease_busy" => ProjectStoreErrorCode::LeaseBusy,
        "permission_denied" => ProjectStoreErrorCode::PermissionDenied,
        "authentication_required" => ProjectStoreErrorCode::AuthenticationRequired,
        "offline" => ProjectStoreErrorCode::Offline,
        "conflict" => ProjectStoreErrorCode::Conflict,
        "unsupported" => ProjectStoreErrorCode::Unsupported,
        _ => ProjectStoreErrorCode::Transport,
    }
}

fn session_wire_code(code: &str) -> ProjectSessionErrorCode {
    match code {
        "invalid_target" => ProjectSessionErrorCode::InvalidTarget,
        "budget_exceeded" => ProjectSessionErrorCode::BudgetExceeded,
        "cancelled" => ProjectSessionErrorCode::Cancelled,
        "invalid_request" => ProjectSessionErrorCode::InvalidRequest,
        "read_only" => ProjectSessionErrorCode::ReadOnly,
        "busy" => ProjectSessionErrorCode::Busy,
        "lease_busy" => ProjectSessionErrorCode::LeaseBusy,
        "not_found" => ProjectSessionErrorCode::NotFound,
        "revision_conflict" => ProjectSessionErrorCode::RevisionConflict,
        "permission_denied" => ProjectSessionErrorCode::PermissionDenied,
        "external_conflict" | "conflict" => ProjectSessionErrorCode::ExternalConflict,
        "authentication_required" => ProjectSessionErrorCode::AuthenticationRequired,
        "offline" => ProjectSessionErrorCode::Offline,
        "unsupported" => ProjectSessionErrorCode::Unsupported,
        "recovery_required" => ProjectSessionErrorCode::RecoveryRequired,
        "faulted_session" => ProjectSessionErrorCode::FaultedSession,
        _ => ProjectSessionErrorCode::Transport,
    }
}

fn store_status_code(status: u16) -> ProjectStoreErrorCode {
    match status {
        400 | 422 => ProjectStoreErrorCode::InvalidRequest,
        401 => ProjectStoreErrorCode::AuthenticationRequired,
        403 => ProjectStoreErrorCode::PermissionDenied,
        404 => ProjectStoreErrorCode::NotFound,
        409 => ProjectStoreErrorCode::Conflict,
        501 => ProjectStoreErrorCode::Unsupported,
        502..=504 => ProjectStoreErrorCode::Offline,
        _ => ProjectStoreErrorCode::Transport,
    }
}

fn session_status_code(status: u16) -> ProjectSessionErrorCode {
    match status {
        400 | 422 => ProjectSessionErrorCode::InvalidRequest,
        401 => ProjectSessionErrorCode::AuthenticationRequired,
        403 => ProjectSessionErrorCode::PermissionDenied,
        404 => ProjectSessionErrorCode::NotFound,
        409 => ProjectSessionErrorCode::ExternalConflict,
        423 => ProjectSessionErrorCode::LeaseBusy,
        501 => ProjectSessionErrorCode::Unsupported,
        502..=504 => ProjectSessionErrorCode::Offline,
        _ => ProjectSessionErrorCode::Transport,
    }
}

fn store_to_session_error(error: ProjectStoreError) -> ProjectSessionPortError {
    let code = match error.code() {
        ProjectStoreErrorCode::InvalidRequest | ProjectStoreErrorCode::InvalidLocator => {
            ProjectSessionErrorCode::InvalidRequest
        }
        ProjectStoreErrorCode::NotFound => ProjectSessionErrorCode::NotFound,
        ProjectStoreErrorCode::BudgetExceeded => ProjectSessionErrorCode::BudgetExceeded,
        ProjectStoreErrorCode::LeaseBusy => ProjectSessionErrorCode::LeaseBusy,
        ProjectStoreErrorCode::PermissionDenied => ProjectSessionErrorCode::PermissionDenied,
        ProjectStoreErrorCode::StorageUnavailable => ProjectSessionErrorCode::StorageUnavailable,
        ProjectStoreErrorCode::AuthenticationRequired => {
            ProjectSessionErrorCode::AuthenticationRequired
        }
        ProjectStoreErrorCode::Offline => ProjectSessionErrorCode::Offline,
        ProjectStoreErrorCode::Conflict | ProjectStoreErrorCode::AlreadyExists => {
            ProjectSessionErrorCode::ExternalConflict
        }
        ProjectStoreErrorCode::Transport => ProjectSessionErrorCode::Transport,
        ProjectStoreErrorCode::Unsupported => ProjectSessionErrorCode::Unsupported,
        ProjectStoreErrorCode::Internal => ProjectSessionErrorCode::Internal,
    };
    ProjectSessionPortError::new(code, "remote transport", error.to_string())
}

fn require_protocol(actual: u32) -> Result<(), ProjectStoreError> {
    if actual == REMOTE_PROJECT_API_VERSION {
        Ok(())
    } else {
        Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Unsupported,
            "validate remote protocol",
            format!("remote schema {actual} is unsupported; expected {REMOTE_PROJECT_API_VERSION}"),
        ))
    }
}

fn require_session_protocol(
    actual: u32,
    operation: &'static str,
) -> Result<(), ProjectSessionPortError> {
    if actual == REMOTE_PROJECT_API_VERSION {
        Ok(())
    } else {
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Unsupported,
            operation,
            format!("remote schema {actual} is unsupported; expected {REMOTE_PROJECT_API_VERSION}"),
        ))
    }
}

fn internal_session_error(
    operation: &'static str,
    message: impl Into<String>,
) -> ProjectSessionPortError {
    ProjectSessionPortError::new(ProjectSessionErrorCode::Internal, operation, message)
}

fn encode_segment(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

#[cfg(not(target_arch = "wasm32"))]
fn remote_session_handle(
    transport: RemoteHttpTransportHandle,
    opened: RemoteOpenSessionResponse,
) -> Result<ProjectSessionHandle, ProjectStoreError> {
    if opened.format_generation != db::CELL_FORMAT_GENERATION {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Unsupported,
            "open remote session",
            "unsupported Cell format generation",
        ));
    }
    require_protocol(opened.schema_version)?;
    let session: ProjectSessionHandle = Arc::new(HttpRemoteProjectSession {
        handle_id: cell_id::IdGenerator::next_raw(&mut SystemIdGenerator),
        transport,
        session_id: opened.session_id,
        manifest: opened.manifest,
        state: RwLock::new(opened.state),
        adapter_domains: Mutex::new(BTreeSet::new()),
        command_ids: Mutex::new(SystemIdGenerator),
    });
    Ok(session)
}

#[cfg(target_arch = "wasm32")]
fn remote_session_handle(
    transport: RemoteHttpTransportHandle,
    opened: RemoteOpenSessionResponse,
) -> Result<ProjectSessionHandle, ProjectStoreError> {
    if opened.format_generation != db::CELL_FORMAT_GENERATION {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Unsupported,
            "open remote session",
            "unsupported Cell format generation",
        ));
    }
    require_protocol(opened.schema_version)?;
    let session: ProjectSessionHandle = std::rc::Rc::new(HttpRemoteProjectSession {
        handle_id: cell_id::IdGenerator::next_raw(&mut SystemIdGenerator),
        transport,
        session_id: opened.session_id,
        manifest: opened.manifest,
        state: RwLock::new(opened.state),
        adapter_domains: Mutex::new(BTreeSet::new()),
        command_ids: Mutex::new(SystemIdGenerator),
    });
    Ok(session)
}

#[cfg(not(target_arch = "wasm32"))]
struct NativeRemoteHttpTransport {
    config: HttpRemoteProjectConfig,
    agent: ureq::Agent,
}

#[cfg(not(target_arch = "wasm32"))]
impl NativeRemoteHttpTransport {
    fn new(config: HttpRemoteProjectConfig) -> Self {
        let agent_config = ureq::Agent::config_builder()
            .timeout_global(Some(config.timeout))
            .http_status_as_error(false)
            .build();
        Self {
            config,
            agent: agent_config.into(),
        }
    }

    fn execute_blocking(
        &self,
        request: RemoteHttpRequest,
    ) -> Result<RemoteHttpResponse, ProjectStoreError> {
        check_body_limit(request.body.len(), self.config.max_request_bytes, true)?;
        let url = self.config.base_url.join(&request.path).map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "resolve remote URL",
                error,
            )
        })?;
        let method = match request.method {
            RemoteHttpMethod::Get => ureq::http::Method::GET,
            RemoteHttpMethod::Post => ureq::http::Method::POST,
            RemoteHttpMethod::Put => ureq::http::Method::PUT,
            RemoteHttpMethod::Delete => ureq::http::Method::DELETE,
        };
        let mut builder = ureq::http::Request::builder()
            .method(method)
            .uri(url.as_str())
            .header("Accept", "application/json")
            .header("Content-Type", "application/json");
        if let Some(token) = &self.config.bearer_token {
            builder = builder.header("Authorization", format!("Bearer {token}"));
        }
        let http_request = builder.body(request.body.as_slice()).map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidRequest,
                "build remote request",
                error,
            )
        })?;
        let mut response = self
            .agent
            .run(http_request)
            .map_err(native_transport_error)?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(self.config.max_response_bytes as u64)
            .read_to_vec()
            .map_err(native_transport_error)?;
        Ok(RemoteHttpResponse { status, body })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl RemoteHttpTransport for NativeRemoteHttpTransport {
    fn execute(&self, request: RemoteHttpRequest) -> ProjectStoreFuture<'_, RemoteHttpResponse> {
        Box::pin(async move { self.execute_blocking(request) })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn native_transport_error(error: ureq::Error) -> ProjectStoreError {
    let code = match error {
        ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
            ProjectStoreErrorCode::Offline
        }
        _ => ProjectStoreErrorCode::Transport,
    };
    ProjectStoreError::provider_with_code(code, "remote transport", error)
}

fn check_body_limit(length: usize, limit: usize, request: bool) -> Result<(), ProjectStoreError> {
    if length <= limit {
        return Ok(());
    }
    Err(ProjectStoreError::provider_with_code(
        if request {
            ProjectStoreErrorCode::InvalidRequest
        } else {
            ProjectStoreErrorCode::Transport
        },
        "remote body size limit",
        "body exceeds configured byte budget",
    ))
}

#[cfg(target_arch = "wasm32")]
struct FetchLifetime {
    window: web_sys::Window,
    controller: web_sys::AbortController,
    timer: i32,
    _callback: wasm_bindgen::closure::Closure<dyn FnMut()>,
}
#[cfg(target_arch = "wasm32")]
impl Drop for FetchLifetime {
    fn drop(&mut self) {
        self.window.clear_timeout_with_handle(self.timer);
        self.controller.abort();
    }
}

#[cfg(target_arch = "wasm32")]
struct WebRemoteHttpTransport {
    config: HttpRemoteProjectConfig,
}

#[cfg(target_arch = "wasm32")]
impl RemoteHttpTransport for WebRemoteHttpTransport {
    fn execute(&self, request: RemoteHttpRequest) -> ProjectStoreFuture<'_, RemoteHttpResponse> {
        Box::pin(async move {
            use js_sys::Uint8Array;
            use wasm_bindgen::{JsCast, closure::Closure};
            use wasm_bindgen_futures::JsFuture;
            use web_sys::{AbortController, Headers, Request, RequestInit, RequestMode, Response};

            check_body_limit(request.body.len(), self.config.max_request_bytes, true)?;
            let url = self.config.base_url.join(&request.path).map_err(|error| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidRequest,
                    "resolve remote URL",
                    error,
                )
            })?;
            let init = RequestInit::new();
            init.set_method(match request.method {
                RemoteHttpMethod::Get => "GET",
                RemoteHttpMethod::Post => "POST",
                RemoteHttpMethod::Put => "PUT",
                RemoteHttpMethod::Delete => "DELETE",
            });
            init.set_mode(RequestMode::Cors);
            let abort_controller = AbortController::new().map_err(web_transport_error)?;
            init.set_signal(Some(&abort_controller.signal()));
            let headers = Headers::new().map_err(web_transport_error)?;
            headers
                .set("Accept", "application/json")
                .map_err(web_transport_error)?;
            if !request.body.is_empty() {
                headers
                    .set("Content-Type", "application/json")
                    .map_err(web_transport_error)?;
            }
            if let Some(token) = &self.config.bearer_token {
                headers
                    .set("Authorization", &format!("Bearer {token}"))
                    .map_err(web_transport_error)?;
            }
            init.set_headers_headers(&headers);
            let body = Uint8Array::from(request.body.as_slice());
            if !request.body.is_empty() {
                init.set_body_opt_u8_array(Some(&body));
            }
            let request =
                Request::new_with_str_and_init(url.as_str(), &init).map_err(web_transport_error)?;
            let window = web_sys::window().ok_or_else(|| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Offline,
                    "remote transport",
                    "browser Window is unavailable",
                )
            })?;
            let timeout_controller = abort_controller.clone();
            let abort = Closure::<dyn FnMut()>::new(move || timeout_controller.abort());
            let timeout_ms = i32::try_from(self.config.timeout.as_millis()).unwrap_or(i32::MAX);
            let timeout_id = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(
                    abort.as_ref().unchecked_ref(),
                    timeout_ms,
                )
                .map_err(web_transport_error)?;
            let _lifetime = FetchLifetime {
                window: window.clone(),
                controller: abort_controller,
                timer: timeout_id,
                _callback: abort,
            };
            let response = JsFuture::from(window.fetch_with_request(&request))
                .await
                .map_err(web_transport_error)?
                .dyn_into::<Response>()
                .map_err(web_transport_error)?;
            let status = response.status();
            let mut body = Vec::new();
            if let Some(stream) = response.body() {
                let reader = stream
                    .get_reader()
                    .dyn_into::<web_sys::ReadableStreamDefaultReader>()
                    .map_err(|error| web_transport_error(error.into()))?;
                loop {
                    let chunk = JsFuture::from(reader.read())
                        .await
                        .map_err(web_transport_error)?;
                    let done = js_sys::Reflect::get(&chunk, &"done".into())
                        .map_err(web_transport_error)?
                        .as_bool()
                        .unwrap_or(false);
                    if done {
                        break;
                    }
                    let value = js_sys::Reflect::get(&chunk, &"value".into())
                        .map_err(web_transport_error)?;
                    let bytes = Uint8Array::new(&value);
                    check_body_limit(
                        body.len().saturating_add(bytes.length() as usize),
                        self.config.max_response_bytes,
                        false,
                    )?;
                    body.extend_from_slice(&bytes.to_vec());
                }
                reader.release_lock();
            }
            Ok(RemoteHttpResponse { status, body })
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn web_transport_error(error: wasm_bindgen::JsValue) -> ProjectStoreError {
    let name = js_sys::Reflect::get(&error, &wasm_bindgen::JsValue::from_str("name"))
        .ok()
        .and_then(|value| value.as_string());
    let code = if name.as_deref() == Some("AbortError") {
        ProjectStoreErrorCode::Offline
    } else {
        ProjectStoreErrorCode::Transport
    };
    ProjectStoreError::provider_with_code(
        code,
        "remote transport",
        error.as_string().unwrap_or_else(|| format!("{error:?}")),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn default_transport(
    config: HttpRemoteProjectConfig,
) -> Result<RemoteHttpTransportHandle, ProjectStoreError> {
    Ok(Arc::new(NativeRemoteHttpTransport::new(config)))
}

#[cfg(target_arch = "wasm32")]
fn default_transport(
    config: HttpRemoteProjectConfig,
) -> Result<RemoteHttpTransportHandle, ProjectStoreError> {
    Ok(std::rc::Rc::new(WebRemoteHttpTransport { config }))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemotePrepareCommandRequest {
    pub format_generation: String,
    pub schema_version: u32,
    pub command_id: crate::ProjectCommandId,
    pub expected_revision: crate::ProjectRevision,
    pub command: ProjectCommand,
    pub label: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemotePrepareCommandResponse {
    pub format_generation: String,
    pub schema_version: u32,
    pub token: String,
    pub binding: db::BlobId,
    pub preview: crate::ProjectCommandPreview,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteApplyPreparedRequest {
    pub format_generation: String,
    pub schema_version: u32,
    pub token: String,
    pub binding: db::BlobId,
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_arch = "wasm32"))]
    use std::collections::VecDeque;

    #[cfg(not(target_arch = "wasm32"))]
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    use super::*;

    #[test]
    fn caller_read_budget_keeps_its_session_error_category() {
        let error = store_to_session_error(ProjectStoreError::ReadAdmission(
            crate::ProjectReadAdmissionError::BudgetExceeded,
        ));
        assert_eq!(error.code(), ProjectSessionErrorCode::BudgetExceeded);
        let error = store_to_session_error(ProjectStoreError::ReadAdmission(
            crate::ProjectReadAdmissionError::Unavailable,
        ));
        assert_eq!(error.code(), ProjectSessionErrorCode::Unsupported);
    }

    #[cfg(not(target_arch = "wasm32"))]
    struct MockTransport {
        responses: Mutex<VecDeque<RemoteHttpResponse>>,
        requests: Mutex<Vec<RemoteHttpRequest>>,
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl MockTransport {
        fn new(responses: impl IntoIterator<Item = RemoteHttpResponse>) -> Self {
            Self {
                responses: Mutex::new(responses.into_iter().collect()),
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl RemoteHttpTransport for MockTransport {
        fn execute(
            &self,
            request: RemoteHttpRequest,
        ) -> ProjectStoreFuture<'_, RemoteHttpResponse> {
            Box::pin(async move {
                self.requests.lock().unwrap().push(request);
                self.responses.lock().unwrap().pop_front().ok_or_else(|| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::Transport,
                        "mock transport",
                        "no response queued",
                    )
                })
            })
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_transport_bounds_body_size_and_body_read_deadline() {
        use std::io::{Read, Write};
        for delayed in [false, true] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 4096];
                assert!(stream.read(&mut request).unwrap() > 0);
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 128\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                stream.flush().unwrap();
                if delayed {
                    std::thread::sleep(Duration::from_millis(200));
                }
                let _ = stream.write_all(&[b'x'; 128]);
            });
            let config = HttpRemoteProjectConfig::new(&format!("http://{address}/"))
                .unwrap()
                .with_timeout(Duration::from_millis(50))
                .with_body_limits(1024, if delayed { 1024 } else { 64 });
            let transport = NativeRemoteHttpTransport::new(config);
            let error = transport
                .execute_blocking(RemoteHttpRequest {
                    method: RemoteHttpMethod::Get,
                    path: "cell-baseline-1/v1/projects".into(),
                    body: Vec::new(),
                })
                .unwrap_err();
            assert_eq!(
                error.code(),
                if delayed {
                    ProjectStoreErrorCode::Offline
                } else {
                    ProjectStoreErrorCode::Transport
                }
            );
            server.join().unwrap();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn prepared_remote_contract_binds_request_preview_and_session_without_retry() {
        struct Transport {
            bad_binding: bool,
            requests: Mutex<Vec<RemoteHttpRequest>>,
        }
        impl RemoteHttpTransport for Transport {
            fn execute(
                &self,
                request: RemoteHttpRequest,
            ) -> ProjectStoreFuture<'_, RemoteHttpResponse> {
                Box::pin(async move {
                    self.requests.lock().unwrap().push(request.clone());
                    let request: RemotePrepareCommandRequest =
                        serde_json::from_slice(&request.body).unwrap();
                    let preview = crate::ProjectCommandPreview {
                        command_id: request.command_id,
                        expected_revision: request.expected_revision,
                        changes: vec![],
                        affected_assets: vec![],
                        imported_assets: Default::default(),
                        semantic_mapping: Vec::new(),
                    };
                    let binding =
                        db::BlobId::for_bytes(&serde_json::to_vec(&(&request, &preview)).unwrap());
                    Ok(RemoteHttpResponse {
                        status: 200,
                        body: serde_json::to_vec(&RemotePrepareCommandResponse {
                            format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            token: "one-use-server-plan".into(),
                            binding: if self.bad_binding {
                                db::BlobId::for_bytes(b"replaced request")
                            } else {
                                binding
                            },
                            preview,
                        })
                        .unwrap(),
                    })
                })
            }
        }
        fn session(transport: Arc<Transport>) -> HttpRemoteProjectSession {
            let mut ids = SequenceIdGenerator::new(90_000);
            let project = ids.generate();
            let manifest = ProjectManifest::new(project, "Remote prepared");
            let catalog = ResourceCatalog::new(project, "Remote prepared");
            HttpRemoteProjectSession {
                handle_id: cell_id::IdGenerator::next_raw(&mut SystemIdGenerator),
                transport,
                session_id: "same-server-session".into(),
                state: RwLock::new(RemoteSessionState {
                    explorer: crate::project_explorer_snapshot(
                        &manifest,
                        &catalog,
                        crate::ProjectRevision::INITIAL,
                        false,
                    ),
                    catalog,
                    history: Default::default(),
                    external_changes: Default::default(),
                }),
                manifest,
                adapter_domains: Default::default(),
                command_ids: Default::default(),
            }
        }
        pollster::block_on(async {
            let transport = Arc::new(Transport {
                bad_binding: false,
                requests: Default::default(),
            });
            let source = session(transport.clone());
            let other = session(transport.clone());
            let command = ProjectCommand::CreateFolder {
                parent: crate::ProjectEntryRef::Project {
                    id: source.manifest.project_id,
                },
                name: "Reviewed".into(),
            };
            let plan = source
                .prepare_command(
                    command.clone(),
                    "Reviewed".into(),
                    crate::ProjectRevision::INITIAL,
                )
                .await
                .unwrap();
            assert_eq!(transport.requests.lock().unwrap().len(), 1);
            assert_eq!(
                other.apply_prepared(plan).await.unwrap_err().code(),
                ProjectSessionErrorCode::InvalidRequest
            );
            assert_eq!(transport.requests.lock().unwrap().len(), 1);
            let bad = Arc::new(Transport {
                bad_binding: true,
                requests: Default::default(),
            });
            assert_eq!(
                session(bad.clone())
                    .prepare_command(command, "Reviewed".into(), crate::ProjectRevision::INITIAL)
                    .await
                    .err()
                    .unwrap()
                    .code(),
                ProjectSessionErrorCode::InvalidRequest
            );
            assert_eq!(bad.requests.lock().unwrap().len(), 1);
        });
    }

    #[test]
    fn endpoint_requires_https_except_for_loopback() {
        assert!(HttpRemoteProjectConfig::new("https://projects.example.com/").is_ok());
        assert!(HttpRemoteProjectConfig::new("http://127.0.0.1:8080/").is_ok());
        assert!(HttpRemoteProjectConfig::new("http://projects.example.com/").is_err());
    }

    #[test]
    fn path_segments_are_percent_encoded() {
        assert_eq!(encode_segment("team/项目"), "team%2F%E9%A1%B9%E7%9B%AE");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn gateway_lists_projects_and_preserves_remote_identity() {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let response = RemoteProjectListResponse {
            format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
            schema_version: REMOTE_PROJECT_API_VERSION,
            projects: vec![RemoteProjectSummary {
                remote_id: "tenant/cell".into(),
                project_id: project,
                name: "Remote Cell".into(),
            }],
        };
        let transport = Arc::new(MockTransport::new([RemoteHttpResponse {
            status: 200,
            body: serde_json::to_vec(&response).unwrap(),
        }]));
        let gateway = HttpRemoteProjectGateway::with_transport(transport.clone());
        let records = pollster::block_on(gateway.list_projects()).unwrap();
        assert_eq!(records[0].project_id, project);
        assert_eq!(
            records[0].locator,
            ProjectLocator::RemoteProject("tenant/cell".into())
        );
        assert_eq!(
            transport.requests.lock().unwrap()[0].path,
            "cell-baseline-1/v1/projects"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn structured_http_error_maps_to_stable_code() {
        let transport = Arc::new(MockTransport::new([RemoteHttpResponse {
            status: 423,
            body: br#"{"code":"lease_busy","message":"held elsewhere"}"#.to_vec(),
        }]));
        let gateway = HttpRemoteProjectGateway::with_transport(transport);
        let error = pollster::block_on(
            gateway.open_project("tenant/project".into(), ProjectAccessMode::Writable),
        )
        .err()
        .unwrap();
        assert_eq!(error.code(), ProjectStoreErrorCode::LeaseBusy);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn opened_remote_session_executes_commands_and_refreshes_cached_queries() {
        use crate::{
            ProjectCommandId, ProjectCommandStatus, ProjectDiff, ProjectRevision,
            project_explorer_snapshot,
        };

        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let manifest = ProjectManifest::new(project, "Remote Session");
        let catalog = ResourceCatalog::new(project, "Remote Session");
        let initial_state = RemoteSessionState {
            explorer: project_explorer_snapshot(
                &manifest,
                &catalog,
                ProjectRevision::INITIAL,
                false,
            ),
            history: ProjectHistoryState::default(),
            catalog: catalog.clone(),
            external_changes: ProjectSessionExternalState::Unchanged,
        };
        let applied_history = ProjectHistoryState {
            can_undo: true,
            undo_len: 1,
            ..ProjectHistoryState::default()
        };
        let applied_state = RemoteSessionState {
            explorer: project_explorer_snapshot(
                &manifest,
                &catalog,
                ProjectRevision::new(1),
                false,
            ),
            history: applied_history,
            catalog,
            external_changes: ProjectSessionExternalState::Unchanged,
        };
        let opened = RemoteOpenSessionResponse {
            format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
            schema_version: REMOTE_PROJECT_API_VERSION,
            session_id: "session-1".into(),
            remote_id: "tenant/cell".into(),
            manifest,
            state: initial_state,
        };
        let result = ProjectCommandResult {
            command_id: ids.generate::<ProjectCommandId>(),
            status: ProjectCommandStatus::Applied,
            revision: ProjectRevision::new(1),
            diff: ProjectDiff::empty(ProjectRevision::new(1), applied_history),
            history: applied_history,
            diagnostics: Vec::new(),
        };
        let transport = Arc::new(MockTransport::new([
            RemoteHttpResponse {
                status: 200,
                body: serde_json::to_vec(&opened).unwrap(),
            },
            RemoteHttpResponse {
                status: 200,
                body: serde_json::to_vec(&RemoteCommandResponse {
                    format_generation: db::CELL_FORMAT_GENERATION.to_owned(),
                    schema_version: REMOTE_PROJECT_API_VERSION,
                    result: result.clone(),
                    state: applied_state,
                })
                .unwrap(),
            },
        ]));
        let gateway = HttpRemoteProjectGateway::with_transport(transport.clone());
        let session = pollster::block_on(
            gateway.open_project("tenant/cell".into(), ProjectAccessMode::Writable),
        )
        .unwrap();
        let actual = pollster::block_on(session.execute_command(
            ProjectCommand::CreateCheckpoint {
                message: "remote save".into(),
            },
            "Save".into(),
        ))
        .unwrap();

        assert_eq!(actual, result);
        assert!(session.history_state().unwrap().can_undo);
        let requests = transport.requests.lock().unwrap();
        assert_eq!(
            requests[0].path,
            "cell-baseline-1/v1/projects/tenant%2Fcell/sessions"
        );
        assert_eq!(
            requests[1].path,
            "cell-baseline-1/v1/sessions/session-1/commands"
        );
        let command: RemoteCommandRequest = serde_json::from_slice(&requests[1].body).unwrap();
        assert_eq!(command.label, "Save");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn old_peer_cannot_receive_create_or_delete_on_its_legacy_routes() {
        struct OldPeer(std::sync::atomic::AtomicUsize);
        impl RemoteHttpTransport for OldPeer {
            fn execute(
                &self,
                request: RemoteHttpRequest,
            ) -> ProjectStoreFuture<'_, RemoteHttpResponse> {
                if request.path.starts_with("v1/")
                    && matches!(
                        request.method,
                        RemoteHttpMethod::Post | RemoteHttpMethod::Delete
                    )
                {
                    self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                Box::pin(async {
                    Ok(RemoteHttpResponse {
                        status: 404,
                        body: vec![],
                    })
                })
            }
        }
        let peer = Arc::new(OldPeer(std::sync::atomic::AtomicUsize::new(0)));
        let gateway = HttpRemoteProjectGateway::with_transport(peer.clone());
        assert!(
            pollster::block_on(gateway.create_project(ProjectCreateRequest {
                locator: None,
                name: "Fresh".into()
            }))
            .is_err()
        );
        assert!(pollster::block_on(gateway.delete_project("old-project".into())).is_err());
        assert_eq!(peer.0.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn numeric_v1_peer_response_without_baseline_is_rejected() {
        let peer = Arc::new(MockTransport::new([RemoteHttpResponse {
            status: 200,
            body: br#"{"schema_version":1,"projects":[]}"#.to_vec(),
        }]));
        let gateway = HttpRemoteProjectGateway::with_transport(peer);
        assert_eq!(
            pollster::block_on(gateway.list_projects())
                .unwrap_err()
                .code(),
            ProjectStoreErrorCode::Unsupported
        );
    }

    #[test]
    fn protocol_version_is_independent_from_project_session_schema() {
        assert_eq!(REMOTE_PROJECT_API_VERSION, 1);
        assert_eq!(crate::PROJECT_SESSION_SCHEMA_VERSION, 1);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn remote_authorization_explicitly_rejects_without_transport_or_cache_fallback() {
        let project = SequenceIdGenerator::new(99_100_000).generate();
        let manifest = ProjectManifest::new(project, "Remote authorization");
        let catalog = ResourceCatalog::new(project, "Remote authorization");
        let transport = Arc::new(MockTransport::new(Vec::<RemoteHttpResponse>::new()));
        let session = HttpRemoteProjectSession {
            handle_id: cell_id::IdGenerator::next_raw(&mut SystemIdGenerator),
            transport: transport.clone(),
            session_id: "remote-authorize".into(),
            state: RwLock::new(RemoteSessionState {
                explorer: crate::project_explorer_snapshot(
                    &manifest,
                    &catalog,
                    crate::ProjectRevision::INITIAL,
                    false,
                ),
                catalog,
                history: Default::default(),
                external_changes: Default::default(),
            }),
            manifest,
            adapter_domains: Default::default(),
            command_ids: Default::default(),
        };
        assert_eq!(
            session
                .authorize_asset_views(
                    project,
                    &[SystemIdGenerator.generate()],
                    crate::ProjectRevision::INITIAL
                )
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::Unsupported
        );
        assert!(transport.requests.lock().unwrap().is_empty());
    }
}
