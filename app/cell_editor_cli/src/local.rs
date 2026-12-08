//! Independent read-only product Host and explicit closed-project lifecycle adapter.
//! Opening is lazy so rejected requests never touch a project. The Provider remains
//! the only session/storage authority; format writes use its lifecycle Commands.
use crate::args::ProjectSource;
use crate::backend::{ReadRequest, Transport};
use cell_editor_host::automation::protocol::{
    AuthorContext, INSTANCE_SCHEMA_ID, MAX_RESULT_BYTES, PROTOCOL_VERSION, encode_bounded,
};
use cell_editor_host::automation::{BridgeError, Instance, Reply, Request};
use cell_editor_host::{
    publication_delivery::{self, NativeOutput},
    publication_service::PublicationProfile,
};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectRevision, ProjectSessionHandle,
    ProjectStoreError, ProjectStoreProvider,
};
use serde_json::json;
use std::path::PathBuf;

/// One process-local, read-only binding. This is not an instance-discovery or
/// long-lived writer service and never drives recovery, saves or recent projects.
pub struct LocalTransport {
    path: PathBuf,
    source: ProjectSource,
    provider: DesktopProjectStoreProvider,
    binding: Option<Binding>,
    instance: Instance,
}

struct Binding {
    session: ProjectSessionHandle,
    canonical_path: PathBuf,
}

impl LocalTransport {
    pub fn new(path: impl Into<PathBuf>, source: ProjectSource) -> Self {
        let provider = DesktopProjectStoreProvider::new();
        cell_editor_host::session_api::configure_product_provider(&provider)
            .expect("fresh native provider accepts the formal product domain assembly");
        Self {
            path: path.into(),
            source,
            provider,
            binding: None,
            instance: Instance {
                schema_id: INSTANCE_SCHEMA_ID.into(),
                protocol: PROTOCOL_VERSION,
                instance: uuid::Uuid::new_v4().to_string(),
                pid: std::process::id(),
                started_unix_ms: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                executable: std::env::current_exe()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                build: env!("CARGO_PKG_VERSION").into(),
                socket: String::new(),
                host_kind: cell_editor_host::automation::protocol::HostKind::Gui,
                project: None,
                writable: None,
            },
        }
    }

    fn open(&mut self) -> Result<&Binding, BridgeError> {
        if self.binding.is_none() {
            let canonical_path = self.path.canonicalize().map_err(|error| {
                BridgeError::new(
                    if error.kind() == std::io::ErrorKind::NotFound {
                        "not_found"
                    } else {
                        "storage_unavailable"
                    },
                    format!("resolve project path: {error}"),
                )
            })?;
            let locator = cell_project::ProjectLocator::DesktopPath(canonical_path.clone());
            let is_document = std::fs::read(canonical_path.join("project.json"))
                .ok()
                .is_some_and(|b| db::DocumentStorageBootstrap::decode(&b).is_ok());
            let session = if is_document {
                let doc_source = match self.source {
                    ProjectSource::Author => cell_project::ProjectDocumentSource::Author,
                    ProjectSource::Saved => cell_project::ProjectDocumentSource::Saved,
                };
                let doc_session = pollster::block_on(
                    self.provider
                        .open_document_project(locator, ProjectAccessMode::ReadOnly),
                )
                .map_err(store_error)?;
                pollster::block_on(cell_editor_host::session_api::mount_document_session_port(
                    doc_session,
                    Some(canonical_path.clone()),
                    doc_source,
                ))?
            } else {
                let session = pollster::block_on(
                    self.provider
                        .open_project(locator, ProjectAccessMode::ReadOnly),
                )
                .map_err(store_error)?;
                require_read_only(&session)?;
                cell_editor_host::session_api::configure_product_session(session.as_ref())?;
                session
            };
            require_read_only(&session)?;
            self.binding = Some(Binding {
                session,
                canonical_path,
            });
        }
        Ok(self.binding.as_ref().expect("opened binding"))
    }

    fn execute(&mut self, instance: &Instance, request: Request) -> Reply {
        // Defense in depth: even a direct Transport caller cannot make opening
        // the project a side effect of a checked write or an operation query.
        if !matches!(
            request,
            Request::Attach
                | Request::State
                | Request::Capabilities
                | Request::AgentCapabilities
                | Request::AgentQuery { .. }
                | Request::Catalog { .. }
                | Request::Query { .. }
                | Request::Discover { .. }
                | Request::Entrypoint { .. }
                | Request::ProjectSettings { .. }
                | Request::ProjectSettingsSource { .. }
                | Request::ProjectResourceArchiveSource { .. }
                | Request::ProjectAssetPathsSource { .. }
                | Request::ProjectFoldersSource { .. }
        ) {
            return Err(local_unsupported());
        }
        if instance.instance != self.instance.instance {
            return Err(BridgeError::new(
                "instance_changed",
                "request belongs to another independent Host",
            ));
        }
        let startup = self.instance.instance.clone();
        let source = self.source;
        let binding = self.open()?;
        let context = capture_context(&binding.session, &startup)?;
        check_source(binding, &context)?;
        let session = &binding.session;
        let capability_asset = match &request {
            Request::Query { query }
            | Request::Discover { query }
            | Request::AgentQuery { query, .. } => Some(query.asset),
            _ => None,
        };
        let mut value = match request {
            Request::Attach | Request::State => project_info(&context, &binding.canonical_path),
            Request::Capabilities => capabilities(session, source, &context)?,
            Request::AgentCapabilities => {
                cell_editor_host::automation::agent_discovery::compact_capabilities(capabilities(
                    session, source, &context,
                )?)
            }
            Request::AgentQuery { query, projection } => {
                let view = pollster::block_on(match source {
                    ProjectSource::Author => session.query_projected_domain(query, projection),
                    ProjectSource::Saved => session.query_saved_projected_domain(query, projection),
                })?;
                check_result_source(view.project, view.project_revision, &context)?;
                cell_editor_host::automation::agent_discovery::projected_value(view, true)?
            }
            Request::ProjectSettings { query } => match source {
                ProjectSource::Author => {
                    let view = pollster::block_on(session.query_project_settings(query))?;
                    check_result_source(view.project, view.revision, &context)?;
                    serde_json::to_value(view).map_err(json_error)?
                }
                ProjectSource::Saved => settings_source(
                    session,
                    &context,
                    cell_project::ProjectSettingsSourceQuery {
                        project: query.project,
                        expected_revision: query.expected_revision,
                        expected_cursor: context.author_cursor.ok_or_else(|| {
                            BridgeError::unsupported(
                                "selected Saved settings require an author cursor",
                            )
                        })?,
                        source: cell_project::ProjectSettingsSource::SelectedSaved,
                    },
                )?,
            },
            Request::ProjectSettingsSource { query } => settings_source(session, &context, query)?,
            Request::ProjectFoldersSource { query } => folders_source(session, &context, query)?,
            Request::ProjectResourceArchiveSource { query } => {
                resource_archive_source(session, &context, query)?
            }
            Request::ProjectAssetPathsSource { query } => {
                asset_paths_source(session, &context, query)?
            }
            Request::Catalog { query } => {
                let page = pollster::block_on(match source {
                    ProjectSource::Author => session.query_assets(query),
                    ProjectSource::Saved => session.query_saved_assets(query),
                })?;
                check_result_source(page.project, page.project_revision, &context)?;
                serde_json::to_value(page).map_err(json_error)?
            }
            Request::Query { query } | Request::Discover { query } => {
                let mut view = pollster::block_on(match source {
                    ProjectSource::Author => session.query_domain(query),
                    ProjectSource::Saved => session.query_saved_domain(query),
                })?;
                check_result_source(view.project, view.project_revision, &context)?;
                // Adapter schemas remain useful as descriptive domain metadata;
                // this Host exposes no executable author operations/affordances.
                view.schema.operations.clear();
                for node in &mut view.snapshot.nodes {
                    node.affordances.clear();
                }
                serde_json::to_value(view).map_err(json_error)?
            }
            Request::Entrypoint { query } => {
                let view = pollster::block_on(match source {
                    ProjectSource::Author => session.query_entrypoint(query),
                    ProjectSource::Saved => session.query_saved_entrypoint(query),
                })?;
                check_result_source(view.project, view.project_revision, &context)?;
                serde_json::to_value(view).map_err(json_error)?
            }
            _ => unreachable!("closed read admission"),
        };
        if let Some(asset) = capability_asset {
            value["effective_authoring"] = effective_capabilities(session, &context, Some(asset));
        }
        check_source(binding, &context)?;
        let object = value
            .as_object_mut()
            .ok_or_else(|| BridgeError::new("internal", "read projection must return an object"))?;
        object.insert("context".into(), json!(context));
        object.insert("host_kind".into(), json!("headless_read_only"));
        object.insert("access".into(), json!("read_only"));
        // Access is independent of source: a read-only retained Session can
        // contain accepted author state. Never relabel it as saved/publication.
        object.insert("author_mode".into(), json!("read_only"));
        // 显式Settings/Folders来源保原三层source，不能被默认--source标签覆盖。
        object
            .entry("source")
            .or_insert_with(|| json!(source_name(source)));
        encode_bounded(&value, MAX_RESULT_BYTES)?;
        Ok(value)
    }
}

impl Transport for LocalTransport {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        Err(local_unsupported())
    }

    fn select_instance(&mut self, selected: Option<&str>) -> Result<Instance, BridgeError> {
        if selected.is_some() {
            return Err(BridgeError::new(
                "invalid_request",
                "an independent project cannot select an Editor instance",
            ));
        }
        // A token only. Admission still precedes Provider I/O in request().
        Ok(self.instance.clone())
    }

    fn local_resource_export(
        &mut self,
        selection: Vec<cell_project::ProjectEntryRef>,
        output: cell_editor_host::resource_exchange_delivery::NativeOutput,
    ) -> Reply {
        if self.source != ProjectSource::Saved {
            return Err(BridgeError::unsupported(
                "independent resource export requires CurrentSaved",
            ));
        }
        crate::validate_package_selection(&selection)?;
        output
            .validate()
            .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
        let binding = self.open()?;
        require_read_only(&binding.session)?;
        let value = cell_editor_host::resource_exchange_delivery::run_current_saved(
            &binding.session,
            &selection,
            Some(output),
        )?;
        encode_bounded(&value, MAX_RESULT_BYTES)?;
        Ok(value)
    }

    fn local_recover_creation(
        &mut self,
        request: cell_project::ProjectCreationRecoveryRequest,
    ) -> Reply {
        if self.binding.is_some() {
            return Err(BridgeError::new(
                "conflict",
                "creation recovery requires a closed project binding",
            ));
        }
        if request.context.target().locator
            != cell_project::ProjectLocator::DesktopPath(self.path.clone())
        {
            return Err(BridgeError::new(
                "invalid_request",
                "recovery target differs from the selected project",
            ));
        }
        let value = pollster::block_on(
            cell_editor_host::project_lifecycle_service::recover_creation_closed(
                &self.provider,
                request,
            ),
        );
        encode_bounded(&value, MAX_RESULT_BYTES)?;
        Ok(value)
    }

    fn local_create(&mut self, name: String) -> Reply {
        self.local_create_with_profile(name, None)
    }
    fn local_create_with_profile(&mut self, name: String, profile: Option<String>) -> Reply {
        let value = pollster::block_on(
            cell_editor_host::project_lifecycle_service::create_closed_with_profile(
                &self.provider,
                cell_project::ProjectCreateRequest {
                    name,
                    locator: Some(cell_project::ProjectLocator::DesktopPath(self.path.clone())),
                },
                profile,
            ),
        );
        encode_bounded(&value, MAX_RESULT_BYTES)?;
        Ok(value)
    }

    fn local_publication(
        &mut self,
        profile: PublicationProfile,
        output: Option<NativeOutput>,
    ) -> Reply {
        if self.source != ProjectSource::Saved {
            return Err(BridgeError::unsupported(
                "trusted one-shot publication requires CurrentSaved, not an author source",
            ));
        }
        if let Some(output) = &output {
            output
                .validate()
                .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
        }
        let binding = self.open()?;
        require_read_only(&binding.session)?;
        // The shared trusted driver captures once and owns the complete D5 /
        // delivery lifecycle. It cannot accept a client-supplied old context.
        let value = publication_delivery::run_current_saved(&binding.session, profile, output)?;
        encode_bounded(&value, MAX_RESULT_BYTES)?;
        Ok(value)
    }

    fn request(&mut self, instance: &Instance, request: ReadRequest) -> Reply {
        self.execute(instance, request.into_request())
    }

    fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
        Err(local_unsupported())
    }
}

fn require_read_only(session: &ProjectSessionHandle) -> Result<(), BridgeError> {
    if session.access_mode()? != ProjectAccessMode::ReadOnly {
        return Err(BridgeError::new(
            "read_only",
            "independent Host requires an actual read-only Provider binding",
        ));
    }
    Ok(())
}

fn project_info(context: &AuthorContext, canonical_path: &std::path::Path) -> serde_json::Value {
    // Native selectors and identity checks keep the original PathBuf. JSON can
    // represent only UTF-8 strings, so a lossy display must never masquerade as
    // a usable canonical path or be fed back into a later project selection.
    let mut value = json!({
        "project":context.project,
        "project_revision":context.published_revision,
        "canonical_path":canonical_path.to_str(),
    });
    if canonical_path.to_str().is_none() {
        value["canonical_path_display"] = json!(canonical_path.to_string_lossy());
        value["canonical_path_display_only"] = json!(true);
    }
    value
}

fn capture_context(
    session: &ProjectSessionHandle,
    startup: &str,
) -> Result<AuthorContext, BridgeError> {
    require_read_only(session)?;
    let snapshot = session.current_explorer_snapshot()?;
    if snapshot.project_id != session.manifest().project_id {
        return Err(BridgeError::new(
            "instance_changed",
            "project identity changed",
        ));
    }
    Ok(AuthorContext {
        host_startup: startup.into(),
        session_generation: 1,
        project: snapshot.project_id,
        published_revision: ProjectRevision::new(snapshot.generation),
        author_cursor: session.author_cursor()?,
    })
}

fn check_source(binding: &Binding, expected: &AuthorContext) -> Result<(), BridgeError> {
    let actual = capture_context(&binding.session, &expected.host_startup)?;
    if actual != *expected {
        return Err(BridgeError::new(
            "revision_conflict",
            "independent read source changed; discard the result",
        ));
    }
    // This formal query checks current project.view, exact project/revision,
    // publication/recovery and disk Head. No trusted Catalog is externalized.
    let root = pollster::block_on(
        binding
            .session
            .query_local_project_root(expected.project, expected.published_revision),
    )?;
    if root != binding.canonical_path {
        return Err(BridgeError::new(
            "instance_changed",
            "Provider returned a different project path",
        ));
    }
    if capture_context(&binding.session, &expected.host_startup)? != *expected {
        return Err(BridgeError::new("revision_conflict", "read source changed"));
    }
    Ok(())
}

fn check_result_source(
    project: db::ProjectId,
    revision: ProjectRevision,
    context: &AuthorContext,
) -> Result<(), BridgeError> {
    if project != context.project || revision != context.published_revision {
        return Err(BridgeError::new(
            "revision_conflict",
            "Provider result does not match the captured read source",
        ));
    }
    Ok(())
}

fn settings_source(
    session: &ProjectSessionHandle,
    context: &AuthorContext,
    query: cell_project::ProjectSettingsSourceQuery,
) -> Reply {
    if query.project != context.project
        || query.expected_revision != context.published_revision
        || Some(query.expected_cursor) != context.author_cursor
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "settings source query differs from original context",
        ));
    }
    let expected_source = query.source;
    let view = pollster::block_on(session.query_project_settings_source(query))?;
    check_result_source(view.project, view.revision, context)?;
    if Some(view.cursor) != context.author_cursor || view.source != expected_source {
        return Err(BridgeError::new(
            "revision_conflict",
            "settings source result differs from original context",
        ));
    }
    serde_json::to_value(view).map_err(json_error)
}

fn folders_source(
    session: &ProjectSessionHandle,
    context: &AuthorContext,
    query: cell_project::ProjectFoldersSourceQuery,
) -> Reply {
    if query.project != context.project
        || query.expected_revision != context.published_revision
        || Some(query.expected_cursor) != context.author_cursor
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "folders source query differs from original context",
        ));
    }
    let expected_source = query.source.clone();
    let view = pollster::block_on(session.query_project_folders_source(query))?;
    check_result_source(view.project, view.revision, context)?;
    if Some(view.cursor) != context.author_cursor
        || view.source != expected_source
        || view.coverage != cell_project::ProjectFoldersCoverage::FoldersOnly
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "folders source result differs from original context or coverage",
        ));
    }
    serde_json::to_value(view).map_err(json_error)
}

fn resource_archive_source(
    session: &ProjectSessionHandle,
    context: &AuthorContext,
    query: cell_project::ProjectResourceArchiveSourceQuery,
) -> Reply {
    if query.project != context.project
        || query.expected_revision != context.published_revision
        || Some(query.expected_cursor) != context.author_cursor
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "resource archive source query differs from original context",
        ));
    }
    let expected_source = query.source;
    let view = pollster::block_on(session.query_project_resource_archive_source(query))?;
    check_result_source(view.project, view.revision, context)?;
    if Some(view.cursor) != context.author_cursor
        || view.source != expected_source
        || view.coverage != cell_project::ProjectResourceArchiveCoverage::MetadataOnly
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "resource archive source result differs from original context or coverage",
        ));
    }
    let assets = view
        .entries
        .iter()
        .flat_map(|entry| entry.assets.iter().map(|row| row.asset))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    session.authorize_resource_archive_asset_views(view.project, &assets, view.revision)?;
    serde_json::to_value(view).map_err(json_error)
}

fn asset_paths_source(
    session: &ProjectSessionHandle,
    context: &AuthorContext,
    query: cell_project::ProjectAssetPathsSourceQuery,
) -> Reply {
    if query.project != context.project
        || query.expected_revision != context.published_revision
        || Some(query.expected_cursor) != context.author_cursor
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "asset paths source query differs from original context",
        ));
    }
    let expected_source = query.source;
    let view = pollster::block_on(session.query_project_asset_paths_source(query))?;
    check_result_source(view.project, view.revision, context)?;
    if Some(view.cursor) != context.author_cursor
        || view.source != expected_source
        || view.coverage != cell_project::ProjectAssetPathsCoverage::AssetPathsOnly
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "asset paths source result differs from original context or coverage",
        ));
    }
    serde_json::to_value(view).map_err(json_error)
}

fn effective_capabilities(
    session: &ProjectSessionHandle,
    context: &AuthorContext,
    asset: Option<db::AssetId>,
) -> serde_json::Value {
    let result = context
        .author_cursor
        .ok_or_else(|| {
            BridgeError::unsupported("effective authoring capabilities require an author cursor")
        })
        .and_then(|expected_cursor| {
            pollster::block_on(session.query_effective_capabilities(
                cell_project::ProjectEffectiveCapabilitiesQuery {
                    project: context.project,
                    expected_revision: context.published_revision,
                    expected_cursor,
                    asset,
                    create_kinds: Vec::new(),
                },
            ))
            .map_err(BridgeError::from)
        });
    match result {
        Ok(core) => {
            cell_editor_host::automation::agent_discovery::effective_capabilities(core, |_| false)
        }
        Err(error) => json!({
            "availability":"unavailable",
            "normal_project_ready":false,
            "error":error,
            "static_schema_is_not_support":true,
        }),
    }
}

fn capabilities(
    session: &ProjectSessionHandle,
    source: ProjectSource,
    context: &AuthorContext,
) -> Reply {
    // These describe the actual assembled Host. Domain operation schemas and
    // validation stay owned by each registered Adapter's query/discover API.
    Ok(json!({
        "schema_id":"cell.automation_capabilities",
        "protocol":PROTOCOL_VERSION,
        "transport":"independent_read_only",
        "features":["editor.state","editor.capabilities","agent.capabilities","agent.query","agent.schema","project.catalog","document.query","capabilities.discover","project.entrypoint","project.settings","project.settings_source","project.folders_source","project.asset_paths_source","project.resource_archive_source"],
        "domains":session.registered_domain_names()?,
        "write_enabled":false,
        "normal_project_ready":false,
        "recognized_prepare_commands":cell_editor_host::automation::schema::prepare_tags(),
        "supported_prepare_commands":[],
        "effective_authoring":effective_capabilities(session, context, None),
        "strict_author_context":false,
        "query_sources":["author","saved"],
        "legacy_asset_list_saved":"published",
        "project_asset_paths":{"method":"project_asset_paths_source","sources":["author","selected_saved","published"],"coverage":"asset_paths_only","complete_saved_explorer":false,"source_token":"path_projection_only","catalog_token":"exact_source_raw_catalog"},
        "project_asset_path_authoring":cell_editor_host::automation::schema::project_asset_path_authoring_profile(),
        "project_asset_lifecycle_authoring":cell_editor_host::automation::schema::project_asset_lifecycle_authoring_profile(),
        "project_resource_archive":{"method":"project_resource_archive_source","sources":["author","selected_saved","published"],"coverage":"metadata_only","complete_archive":true,"complete_saved_explorer":false,"authorization":"current policy, any archived asset.view denial rejects the complete result"},
        "project_settings":{"available":true,"source":if source==ProjectSource::Author {"author"}else{"selected_saved"},"saved_supported":true,"published":"explicit_project_settings_source_request_only"},
        "project_folders":{"source":if source==ProjectSource::Author {"author"}else{"selected_saved"},"coverage":"folders_only","complete_saved_explorer":false,"published":"explicit_project_folders_source_request_only"},
        "current_saved_publication":{
            "available":source==ProjectSource::Saved,
            "profiles":["native.raster","web.raster"],
            "project_write_enabled":false,
            "artifact_output_enabled":source==ProjectSource::Saved,
            "accepts_historical_context":false,
        },
        "limits":{
            "project_folders":cell_editor_host::automation::schema::project_folders_limits(),
            "response_bytes":MAX_RESULT_BYTES,
            "asset_query_bytes":cell_project::ASSET_QUERY_MAX_BYTES,
            "asset_query_limit":cell_project::ASSET_QUERY_MAX_LIMIT,
            "domain_query_bytes":cell_project::DOMAIN_QUERY_MAX_BYTES,
        },
        "validation":"document query/discover validates the selected authorized document through the registered adapter, references, relations and stored-object checks; it is not whole-project publication validation",
    }))
}

fn source_name(source: ProjectSource) -> &'static str {
    match source {
        ProjectSource::Author => "author",
        ProjectSource::Saved => "saved",
    }
}

pub(crate) fn store_error(error: ProjectStoreError) -> BridgeError {
    let code = serde_json::to_value(error.code())
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "internal".into());
    BridgeError::new(&code, error.to_string())
}

fn json_error(error: serde_json::Error) -> BridgeError {
    BridgeError::new("internal", error.to_string())
}

fn local_unsupported() -> BridgeError {
    BridgeError::unsupported(
        "independent read-only Host supports project info, capabilities, assets, document query/discover and entrypoint only",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_project::{
        AuthorizedAssetEntry, ProjectAssetPage, ProjectAssetQuery, ProjectCommand,
        ProjectCommandResult, ProjectDomainAdapter, ProjectEditCursor, ProjectExplorerSnapshot,
        ProjectHistoryState, ProjectSessionAdapterPort, ProjectSessionCommandPort,
        ProjectSessionErrorCode, ProjectSessionExternalPort, ProjectSessionFuture,
        ProjectSessionPortError, ProjectSessionQueryPort,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    #[test]
    fn local_publication_rejects_author_source_and_bad_output_before_provider_open() {
        let missing = "/Volumes/App/codex/Cell-editor-cli/c5a/no-such-local/Project.cell";
        let mut author = LocalTransport::new(missing, ProjectSource::Author);
        assert_eq!(
            author
                .local_publication(PublicationProfile::NativeRaster, None)
                .unwrap_err()
                .code,
            "unsupported"
        );
        assert!(author.binding.is_none());
        let mut saved = LocalTransport::new(missing, ProjectSource::Saved);
        let output = NativeOutput {
            path: "relative.cellapp".into(),
            overwrite: false,
        };
        assert_eq!(
            saved
                .local_publication(PublicationProfile::NativeRaster, Some(output))
                .unwrap_err()
                .code,
            "invalid_request"
        );
        assert!(saved.binding.is_none());
    }

    /// A retained Provider binding, not a second document implementation. The
    /// fake supplies deliberately different current/saved DTOs and rejects every
    /// author/history/raw-Catalog path, exercising the Host's source selection.
    struct Port {
        manifest: db::ProjectManifest,
        access: ProjectAccessMode,
        cursor: Mutex<ProjectEditCursor>,
        author_reads: AtomicUsize,
        saved_reads: AtomicUsize,
        settings_source_queries: Mutex<Vec<cell_project::ProjectSettingsSourceQuery>>,
        change_cursor: AtomicBool,
        revoke_permission: AtomicBool,
        project_view: AtomicBool,
        foreign_result: AtomicBool,
    }

    impl Port {
        fn new(access: ProjectAccessMode) -> Self {
            Self {
                manifest: db::ProjectManifest::new(
                    db::ProjectId::from_bytes([1; 16]).unwrap(),
                    "Retained",
                ),
                access,
                cursor: Mutex::new(ProjectEditCursor {
                    session: cell_project::ProjectEditSessionId::from_bytes([2; 16]).unwrap(),
                    seq: 7,
                }),
                author_reads: AtomicUsize::new(0),
                saved_reads: AtomicUsize::new(0),
                settings_source_queries: Mutex::new(Vec::new()),
                change_cursor: AtomicBool::new(false),
                revoke_permission: AtomicBool::new(false),
                project_view: AtomicBool::new(true),
                foreign_result: AtomicBool::new(false),
            }
        }

        fn page(&self, saved: bool) -> ProjectAssetPage {
            if saved {
                self.saved_reads.fetch_add(1, Ordering::SeqCst);
            } else {
                self.author_reads.fetch_add(1, Ordering::SeqCst);
            }
            if self.change_cursor.load(Ordering::SeqCst) {
                self.cursor.lock().unwrap().seq += 1;
            }
            if self.revoke_permission.load(Ordering::SeqCst) {
                self.project_view.store(false, Ordering::SeqCst);
            }
            ProjectAssetPage {
                schema_version: cell_project::ASSET_QUERY_SCHEMA_VERSION,
                project: if self.foreign_result.load(Ordering::SeqCst) {
                    db::ProjectId::from_bytes([3; 16]).unwrap()
                } else {
                    self.manifest.project_id
                },
                project_revision: ProjectRevision::new(4),
                assets: vec![AuthorizedAssetEntry {
                    asset: db::AssetId::from_bytes([4; 16]).unwrap(),
                    kind: db::AssetKind::Blueprint,
                    display_name: if saved { "Saved" } else { "Accepted author" }.into(),
                    relative_path: db::AssetPath::new("Blueprints/main.bp").unwrap(),
                    saved_revision: None,
                }],
                next_cursor: None,
            }
        }
    }

    impl ProjectSessionQueryPort for Port {
        fn manifest(&self) -> &db::ProjectManifest {
            &self.manifest
        }
        fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
            Ok(self.access)
        }
        fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
            Ok(Some(*self.cursor.lock().unwrap()))
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            Ok(ProjectExplorerSnapshot {
                project_id: self.manifest.project_id,
                generation: 4,
                entries: vec![],
            })
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            panic!("read-only Host must not touch history")
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            panic!("external read must use authorized projections")
        }
        fn query_local_project_root(
            &self,
            project: db::ProjectId,
            revision: ProjectRevision,
        ) -> ProjectSessionFuture<'_, PathBuf> {
            Box::pin(async move {
                assert_eq!(project, self.manifest.project_id);
                assert_eq!(revision, ProjectRevision::new(4));
                if !self.project_view.load(Ordering::SeqCst) {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::PermissionDenied,
                        "project root test",
                        "current project.view was revoked",
                    ));
                }
                Ok(test_path())
            })
        }
        fn query_project_settings(
            &self,
            query: cell_project::ProjectSettingsQuery,
        ) -> ProjectSessionFuture<'_, cell_project::ProjectSettingsView> {
            Box::pin(async move {
                assert_eq!(query.project, self.manifest.project_id);
                assert_eq!(query.expected_revision, ProjectRevision::new(4));
                self.author_reads.fetch_add(1, Ordering::SeqCst);
                Ok(cell_project::ProjectSettingsView {
                    project: self.manifest.project_id,
                    revision: ProjectRevision::new(4),
                    settings: db::ProjectSettings {
                        name: "Formal author settings".into(),
                        raytracing_enabled: false,
                        author: "".into(),
                        description: "".into(),
                        version: "1".into(),
                        icon: "".into(),
                        main: None,
                    },
                    read_only: true,
                    manifest_hash: db::BlobId::for_bytes(b"original-formal-settings"),
                    external_settings: None,
                })
            })
        }
        fn query_project_settings_source(
            &self,
            query: cell_project::ProjectSettingsSourceQuery,
        ) -> ProjectSessionFuture<'_, cell_project::ProjectSettingsSourceView> {
            Box::pin(async move {
                assert_eq!(query.project, self.manifest.project_id);
                assert_eq!(query.expected_revision, ProjectRevision::new(4));
                assert_eq!(query.expected_cursor, *self.cursor.lock().unwrap());
                assert_eq!(
                    query.source,
                    cell_project::ProjectSettingsSource::SelectedSaved
                );
                self.settings_source_queries
                    .lock()
                    .unwrap()
                    .push(query.clone());
                Ok(cell_project::ProjectSettingsSourceView {
                    project: query.project,
                    revision: query.expected_revision,
                    cursor: query.expected_cursor,
                    source: query.source,
                    source_token: db::BlobId::for_bytes(b"logical-selected-saved-settings"),
                    settings: db::ProjectSettings {
                        name: "Logical selected Saved settings".into(),
                        raytracing_enabled: true,
                        author: "Selected author".into(),
                        description: "Different from current Author and physical Published".into(),
                        version: "2".into(),
                        icon: "".into(),
                        main: None,
                    },
                    read_only: true,
                    author_dirty_vs_selected: true,
                })
            })
        }
        fn query_assets(&self, _: ProjectAssetQuery) -> ProjectSessionFuture<'_, ProjectAssetPage> {
            Box::pin(async move { Ok(self.page(false)) })
        }
        fn query_saved_assets(
            &self,
            _: ProjectAssetQuery,
        ) -> ProjectSessionFuture<'_, ProjectAssetPage> {
            Box::pin(async move { Ok(self.page(true)) })
        }
    }
    impl ProjectSessionAdapterPort for Port {
        fn register_domain_adapter(
            &self,
            _: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            panic!("retained test binding is already assembled")
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            Ok(1)
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            Ok(vec!["cell.blueprint".into()])
        }
    }
    impl ProjectSessionCommandPort for Port {
        fn execute_command<'a>(
            &'a self,
            _: ProjectCommand,
            _: String,
        ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
            panic!("independent read-only Host cannot execute commands")
        }
    }
    impl ProjectSessionExternalPort for Port {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            panic!("read cannot reload or replace its original binding")
        }
    }

    fn test_path() -> PathBuf {
        PathBuf::from("/Volumes/App/codex/Cell-editor-cli/c3/injected-read-only.cell")
    }

    fn retained(source: ProjectSource, port: &Arc<Port>) -> LocalTransport {
        let mut host = LocalTransport::new(test_path(), source);
        host.binding = Some(Binding {
            session: port.clone(),
            canonical_path: test_path(),
        });
        host
    }

    fn catalog(host: &mut LocalTransport, project: db::ProjectId) -> Reply {
        let instance = host.select_instance(None).unwrap();
        host.request(
            &instance,
            Request::Catalog {
                query: ProjectAssetQuery::new(project),
            }
            .try_into()
            .unwrap(),
        )
    }

    #[test]
    fn retained_read_only_author_is_not_relabelled_as_saved() {
        let port = Arc::new(Port::new(ProjectAccessMode::ReadOnly));
        let cursor = *port.cursor.lock().unwrap();
        let mut author = retained(ProjectSource::Author, &port);
        let result = catalog(&mut author, port.manifest.project_id).unwrap();
        assert_eq!(result["assets"][0]["display_name"], "Accepted author");
        assert_eq!(result["source"], "author");
        assert_eq!(result["access"], "read_only");
        assert_eq!(result["author_mode"], "read_only");
        assert_eq!(result["context"]["author_cursor"], json!(cursor));
        let mut saved = retained(ProjectSource::Saved, &port);
        let result = catalog(&mut saved, port.manifest.project_id).unwrap();
        assert_eq!(result["assets"][0]["display_name"], "Saved");
        assert_eq!(result["source"], "saved");
        assert_eq!(result["context"]["author_cursor"], json!(cursor));
        assert_eq!(port.author_reads.load(Ordering::SeqCst), 1);
        assert_eq!(port.saved_reads.load(Ordering::SeqCst), 1);
        assert_eq!(*port.cursor.lock().unwrap(), cursor);
    }

    #[test]
    fn author_settings_uses_formal_port_hash_and_same_context_without_catalog_or_file_reads() {
        let port = Arc::new(Port::new(ProjectAccessMode::ReadOnly));
        let cursor = *port.cursor.lock().unwrap();
        let mut host = retained(ProjectSource::Author, &port);
        let instance = host.select_instance(None).unwrap();
        let request = Request::ProjectSettings {
            query: cell_project::ProjectSettingsQuery {
                project: port.manifest.project_id,
                expected_revision: ProjectRevision::new(4),
            },
        };
        let result = host
            .request(&instance, ReadRequest::try_from(request).unwrap())
            .unwrap();
        assert_eq!(result["settings"]["name"], "Formal author settings");
        assert_eq!(
            result["manifest_hash"],
            json!(db::BlobId::for_bytes(b"original-formal-settings"))
        );
        assert_eq!(result["source"], "author");
        assert_eq!(result["context"]["author_cursor"], json!(cursor));
        assert_eq!(port.author_reads.load(Ordering::SeqCst), 1);
        assert_eq!(*port.cursor.lock().unwrap(), cursor);
    }

    #[test]
    fn saved_settings_uses_selected_source_with_original_context_and_token_without_author_reads() {
        let port = Arc::new(Port::new(ProjectAccessMode::ReadOnly));
        let cursor = *port.cursor.lock().unwrap();
        let mut host = retained(ProjectSource::Saved, &port);
        let instance = host.select_instance(None).unwrap();
        let context =
            capture_context(&host.binding.as_ref().unwrap().session, &instance.instance).unwrap();
        let request = Request::ProjectSettings {
            query: cell_project::ProjectSettingsQuery {
                project: port.manifest.project_id,
                expected_revision: ProjectRevision::new(4),
            },
        };
        let result = host
            .request(&instance, ReadRequest::try_from(request).unwrap())
            .unwrap();
        assert_eq!(
            result["settings"]["name"],
            "Logical selected Saved settings"
        );
        assert_eq!(result["source"], "selected_saved");
        assert_eq!(
            result["source_token"],
            json!(db::BlobId::for_bytes(b"logical-selected-saved-settings"))
        );
        assert_eq!(result["context"], json!(context));
        assert_eq!(result["cursor"], json!(cursor));
        assert_eq!(result["author_dirty_vs_selected"], true);
        assert_eq!(result["read_only"], true);
        assert!(result.get("manifest_hash").is_none());
        assert_eq!(
            *port.settings_source_queries.lock().unwrap(),
            vec![cell_project::ProjectSettingsSourceQuery {
                project: port.manifest.project_id,
                expected_revision: ProjectRevision::new(4),
                expected_cursor: cursor,
                source: cell_project::ProjectSettingsSource::SelectedSaved,
            }]
        );
        assert_eq!(port.author_reads.load(Ordering::SeqCst), 0);
        assert_eq!(port.saved_reads.load(Ordering::SeqCst), 0);
        assert_eq!(*port.cursor.lock().unwrap(), cursor);
        assert!(host.binding.is_some());
    }

    #[test]
    fn writable_binding_cannot_be_downgraded_by_host_labels() {
        let port = Arc::new(Port::new(ProjectAccessMode::Writable));
        let mut host = retained(ProjectSource::Author, &port);
        assert_eq!(
            catalog(&mut host, port.manifest.project_id)
                .unwrap_err()
                .code,
            "read_only"
        );
        assert_eq!(port.author_reads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn cursor_change_after_read_discards_result_without_replay() {
        let port = Arc::new(Port::new(ProjectAccessMode::ReadOnly));
        port.change_cursor.store(true, Ordering::SeqCst);
        let mut host = retained(ProjectSource::Author, &port);
        assert_eq!(
            catalog(&mut host, port.manifest.project_id)
                .unwrap_err()
                .code,
            "revision_conflict"
        );
        assert_eq!(port.author_reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn permission_revocation_after_read_cannot_release_dto() {
        let port = Arc::new(Port::new(ProjectAccessMode::ReadOnly));
        port.revoke_permission.store(true, Ordering::SeqCst);
        let mut host = retained(ProjectSource::Saved, &port);
        assert_eq!(
            catalog(&mut host, port.manifest.project_id)
                .unwrap_err()
                .code,
            "permission_denied"
        );
        assert_eq!(port.saved_reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn foreign_provider_result_is_rejected() {
        let port = Arc::new(Port::new(ProjectAccessMode::ReadOnly));
        port.foreign_result.store(true, Ordering::SeqCst);
        let mut host = retained(ProjectSource::Author, &port);
        assert_eq!(
            catalog(&mut host, port.manifest.project_id)
                .unwrap_err()
                .code,
            "revision_conflict"
        );
    }

    #[test]
    fn direct_unsupported_requests_and_foreign_host_fail_before_open() {
        let mut host = LocalTransport::new(test_path(), ProjectSource::Author);
        let mut instance = host.select_instance(None).unwrap();
        let checked = Request::Checked {
            expected_context: AuthorContext {
                host_startup: instance.instance.clone(),
                session_generation: 1,
                project: db::ProjectId::from_bytes([1; 16]).unwrap(),
                published_revision: ProjectRevision::new(4),
                author_cursor: None,
            },
            request: Box::new(Request::SaveAll {
                expected_revision: ProjectRevision::new(4),
            }),
        };
        assert_eq!(
            host.execute(&instance, checked).unwrap_err().code,
            "unsupported"
        );
        assert_eq!(
            host.execute(
                &instance,
                Request::Operation {
                    operation: "old".into()
                }
            )
            .unwrap_err()
            .code,
            "unsupported"
        );
        assert!(host.binding.is_none());
        instance.instance = "foreign".into();
        assert_eq!(
            host.execute(&instance, Request::State).unwrap_err().code,
            "instance_changed"
        );
        assert!(host.binding.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_project_path_serializes_as_explicit_display_only() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};

        let port = Arc::new(Port::new(ProjectAccessMode::ReadOnly));
        let session: ProjectSessionHandle = port;
        let context = capture_context(&session, "path-test").unwrap();
        let utf8_path = test_path();
        let utf8_result = project_info(&context, &utf8_path);
        assert_eq!(utf8_result["canonical_path"], utf8_path.to_str().unwrap());
        assert!(utf8_result.get("canonical_path_display_only").is_none());

        let native_bytes = b"/Volumes/App/codex/Cell-editor-cli/c3/native-\xff.cell";
        let native_path = PathBuf::from(std::ffi::OsString::from_vec(native_bytes.to_vec()));
        let result = project_info(&context, &native_path);
        let encoded = encode_bounded(&result, MAX_RESULT_BYTES).unwrap();
        let decoded: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert!(decoded["canonical_path"].is_null());
        assert_eq!(decoded["canonical_path_display_only"], true);
        assert_eq!(
            decoded["canonical_path_display"].as_str().unwrap(),
            native_path.to_string_lossy().as_ref()
        );
        assert_eq!(native_path.as_os_str().as_bytes(), native_bytes);
    }
}
