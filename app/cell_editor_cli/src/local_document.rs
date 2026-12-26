//! Terminal native document-project commands. The selected provider and
//! ProjectDocumentSession own validation, author state and persistence.
use std::io::Read;
use std::path::{Path, PathBuf};

use cell_editor_host::automation::protocol::{MAX_RESULT_BYTES, encode_bounded};
use cell_editor_host::automation::{BridgeError, Reply};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCommandId,
    ProjectCommandResult, ProjectCommandStatus, ProjectCreateRequest,
    ProjectDocumentCommandOutcome, ProjectDocumentCommandTicket, ProjectDocumentProjectHandle,
    ProjectDocumentResultConfirmation, ProjectDocumentSource, ProjectDomainQuery,
    ProjectLifecycleCommands, ProjectLocator, ProjectRevision, ProjectStoreError,
    ProjectStoreProvider,
};
use db::{AssetId, AssetPath};
use serde_json::{Map, Value, json};

use crate::args::{CliArgs, Command, ProjectSource};

enum Operation {
    Create(String),
    Info,
    RecoveryInfo,
    List {
        after: Option<AssetId>,
        limit: usize,
    },
    Query(ProjectDomainQuery),
    Execute(OriginalCommand),
    ImportGlb(GlbImportRequest),
    QueryResult(ResultLookup),
    AckResult(ProjectDocumentResultConfirmation),
    Compact,
}

struct GlbImportRequest {
    source_path: PathBuf,
    expected_revision: ProjectRevision,
    command_id: ProjectCommandId,
    destination: Option<AssetPath>,
}

struct OriginalCommand {
    revision: ProjectRevision,
    id: ProjectCommandId,
    command: ProjectCommand,
}

enum ResultLookup {
    Ticket(ProjectDocumentCommandTicket),
    Original(OriginalCommand),
    Glb(GlbImportRequest),
}

pub(super) struct Delivery {
    session: ProjectDocumentProjectHandle,
    result: ProjectCommandResult,
}

impl Delivery {
    pub(super) fn confirm(self) -> Result<(), BridgeError> {
        pollster::block_on(
            self.session
                .acknowledge_observed_command_result(self.result),
        )?;
        Ok(())
    }
}

pub(super) fn run(args: &CliArgs, stdin: &mut dyn Read, delivery: &mut Option<Delivery>) -> Reply {
    let path = args
        .project
        .as_ref()
        .ok_or_else(|| invalid("--project is required"))?;
    let operation = match &args.command {
        Command::ProjectCreate => {
            crate::require_empty_input(stdin)?;
            Operation::Create(
                args.name
                    .clone()
                    .ok_or_else(|| invalid("--name is required"))?,
            )
        }
        Command::ProjectInfo | Command::ProjectOpen => Operation::Info,
        Command::ProjectRecoveryInfo => {
            crate::require_empty_input(stdin)?;
            if args.write {
                return Err(invalid("project recovery-info is read-only"));
            }
            Operation::RecoveryInfo
        }
        Command::AssetList => {
            let input = crate::read_input_or_empty(&args.input, stdin, true)?;
            let mut input = into_object(input)?;
            let (after, limit) = serde_json::from_value::<(Option<AssetId>, usize)>(json!([
                input.remove("after"),
                input.remove("limit").unwrap_or(json!(64))
            ]))
            .map_err(|error| invalid(error.to_string()))?;
            require_consumed(input)?;
            Operation::List { after, limit }
        }
        Command::DocumentQuery => Operation::Query(
            serde_json::from_value(crate::read_input(&args.input, stdin)?)
                .map_err(|error| invalid(error.to_string()))?,
        ),
        Command::DocumentExecute | Command::ProjectSave => Operation::Execute(parse_command(
            crate::read_input(&args.input, stdin)?,
            args.command == Command::ProjectSave,
        )?),
        Command::Import3dGlb => {
            Operation::ImportGlb(parse_glb_request(crate::read_input(&args.input, stdin)?)?)
        }
        Command::DocumentResultGet => {
            let input = crate::read_input(&args.input, stdin)?;
            let lookup = if input.get("request_binding").is_some() {
                ResultLookup::Ticket(
                    serde_json::from_value(input).map_err(|error| invalid(error.to_string()))?,
                )
            } else if input.get("source_path").is_some() {
                ResultLookup::Glb(parse_glb_request(input)?)
            } else {
                ResultLookup::Original(parse_command(input, false)?)
            };
            Operation::QueryResult(lookup)
        }
        Command::DocumentResultAck => Operation::AckResult(
            serde_json::from_value(crate::read_input(&args.input, stdin)?)
                .map_err(|error| invalid(error.to_string()))?,
        ),
        Command::ProjectCompact => {
            crate::require_empty_input(stdin)?;
            Operation::Compact
        }
        _ => {
            return Err(BridgeError::unsupported(
                "command unavailable for document projects",
            ));
        }
    };
    let provider = DesktopProjectStoreProvider::new();
    cell_editor_host::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let source = match args.source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let value = pollster::block_on(execute(
        &provider, path, operation, source, args.write, delivery,
    ))?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

/// Run a lightweight projected domain query (`agent.query`) directly against a local
/// v3 document project through `ProjectDocumentSession::query_projected_document`,
/// omitting the ~250KB schema by default.
pub(super) fn run_projected_query(
    path: &Path,
    source: ProjectSource,
    write: bool,
    input: cell_editor_host::automation::agent_discovery::AgentQueryInput,
) -> Reply {
    input.pagination.validate()?;
    cell_editor_host::automation::read_contract::validate_intent(input.intent.as_deref())?;
    let provider = DesktopProjectStoreProvider::new();
    cell_editor_host::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let force_read_only = !(write && source == ProjectSource::Author);
    let value = pollster::block_on(async {
        let locator = ProjectLocator::DesktopPath(path.to_path_buf());
        let mode = if force_read_only {
            ProjectAccessMode::ReadOnly
        } else {
            ProjectAccessMode::Writable
        };
        let session = provider
            .open_document_project(locator, mode)
            .await
            .map_err(document_store_error)?;
        let snapshot = match doc_source {
            ProjectDocumentSource::Author => session.open_document(input.asset).await?,
            ProjectDocumentSource::Saved => {
                let saved = session.open_saved_document(input.asset).await?;
                session.recheck_saved_document(saved.baseline).await?;
                saved
            }
        };
        let domain_query = ProjectDomainQuery {
            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            asset: input.asset,
            query: input.query,
        };
        let include_affordances = input.projection.include_affordances;
        let include_schema = input.projection.include_schema;
        let mut projection = input.projection;
        if let Some(intent) = input.intent.as_deref()
            && projection
                .properties
                .as_ref()
                .is_none_or(|p| p.is_empty())
            && let Some(intent_props) =
                cell_editor_host::automation::read_contract::intent_default_projection_properties(
                    intent,
                )
        {
            projection.properties = Some(intent_props);
        }
        let view = session
            .query_projected_document(snapshot.baseline, domain_query, projection)
            .await?;
        let mut out =
            cell_editor_host::automation::agent_discovery::projected_value(view, force_read_only)?;
        if input.intent.is_some() || input.fields.is_some() {
            cell_editor_host::automation::read_contract::normalize_document_query_value(
                &mut out,
                &cell_editor_host::automation::read_contract::DocumentQueryProjectionOptions {
                    include_affordances,
                    include_schema,
                    intent: input.intent,
                    fields: input.fields,
                    projection_level: "projected".into(),
                },
            )?;
        }
        Ok::<Value, BridgeError>(out)
    })?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(crate) fn run_projected_query_with_session(
    session: &cell_project::ProjectDocumentProjectHandle,
    source: ProjectSource,
    write: bool,
    input: cell_editor_host::automation::agent_discovery::AgentQueryInput,
) -> Reply {
    input.pagination.validate()?;
    cell_editor_host::automation::read_contract::validate_intent(input.intent.as_deref())?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let force_read_only = !(write && source == ProjectSource::Author);
    let value = pollster::block_on(async {
        let snapshot = match doc_source {
            ProjectDocumentSource::Author => session.open_document(input.asset).await?,
            ProjectDocumentSource::Saved => {
                let saved = session.open_saved_document(input.asset).await?;
                session.recheck_saved_document(saved.baseline).await?;
                saved
            }
        };
        let domain_query = ProjectDomainQuery {
            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            asset: input.asset,
            query: input.query,
        };
        let include_affordances = input.projection.include_affordances;
        let include_schema = input.projection.include_schema;
        let mut projection = input.projection;
        if let Some(intent) = input.intent.as_deref()
            && projection
                .properties
                .as_ref()
                .is_none_or(|p| p.is_empty())
            && let Some(intent_props) =
                cell_editor_host::automation::read_contract::intent_default_projection_properties(
                    intent,
                )
        {
            projection.properties = Some(intent_props);
        }
        let view = session
            .query_projected_document(snapshot.baseline, domain_query, projection)
            .await?;
        let mut out =
            cell_editor_host::automation::agent_discovery::projected_value(view, force_read_only)?;
        if input.intent.is_some() || input.fields.is_some() {
            cell_editor_host::automation::read_contract::normalize_document_query_value(
                &mut out,
                &cell_editor_host::automation::read_contract::DocumentQueryProjectionOptions {
                    include_affordances,
                    include_schema,
                    intent: input.intent,
                    fields: input.fields,
                    projection_level: "projected".into(),
                },
            )?;
        }
        Ok::<Value, BridgeError>(out)
    })?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(crate) fn run_document_query_with_session(
    session: &cell_project::ProjectDocumentProjectHandle,
    source: ProjectSource,
    query: ProjectDomainQuery,
    opts: &cell_editor_host::automation::read_contract::DocumentQueryProjectionOptions,
) -> Reply {
    opts.validate()?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let mut value = pollster::block_on(async {
        let snapshot = match doc_source {
            ProjectDocumentSource::Author => session.open_document(query.asset).await?,
            ProjectDocumentSource::Saved => {
                let saved = session.open_saved_document(query.asset).await?;
                session.recheck_saved_document(saved.baseline).await?;
                saved
            }
        };
        let view = session.query_document(snapshot.baseline, query).await?;
        serde_json::to_value(view)
            .map_err(|error| BridgeError::new("internal", error.to_string()))
    })?;
    cell_editor_host::automation::read_contract::normalize_document_query_value(&mut value, opts)?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(crate) fn run_document_query(
    path: &Path,
    source: ProjectSource,
    query: ProjectDomainQuery,
    opts: &cell_editor_host::automation::read_contract::DocumentQueryProjectionOptions,
) -> Reply {
    opts.validate()?;
    let provider = DesktopProjectStoreProvider::new();
    cell_editor_host::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let session = pollster::block_on(
        provider.open_document_project(
            ProjectLocator::DesktopPath(path.to_path_buf()),
            ProjectAccessMode::ReadOnly,
        ),
    )
    .map_err(document_store_error)?;
    run_document_query_with_session(&session, source, query, opts)
}

pub(crate) fn run_project_basic_info_with_session(
    session: &cell_project::ProjectDocumentProjectHandle,
    source: ProjectSource,
) -> Reply {
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let manifest = session.project_manifest(doc_source)?;
    let state = session.state()?;
    let (source_label, revision) = match doc_source {
        ProjectDocumentSource::Author => ("author", state.author),
        ProjectDocumentSource::Saved => ("saved", state.saved_through),
    };
    let mut assets_json = Vec::new();
    let mut after: Option<AssetId> = None;
    for _ in 0..8 {
        let page = pollster::block_on(session.list_project_documents(doc_source, after, 64))?;
        for a in &page.assets {
            if let Ok(val) = serde_json::to_value(a) {
                assets_json.push(val);
            }
        }
        if let Some(next) = page.next_after {
            after = Some(next);
        } else {
            break;
        }
    }
    let entrypoints = serde_json::to_value(&manifest.entrypoints).unwrap_or(Value::Null);
    let value = cell_editor_host::automation::read_contract::build_project_basic_info(
        &manifest.project_id.to_string(),
        &manifest.name,
        revision,
        source_label,
        state.dirty,
        entrypoints,
        &assets_json,
    );
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(crate) fn run_project_basic_info(path: &Path, source: ProjectSource) -> Reply {
    let provider = DesktopProjectStoreProvider::new();
    cell_editor_host::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let session = pollster::block_on(
        provider.open_document_project(
            ProjectLocator::DesktopPath(path.to_path_buf()),
            ProjectAccessMode::ReadOnly,
        ),
    )
    .map_err(document_store_error)?;
    run_project_basic_info_with_session(&session, source)
}

pub(crate) fn run_document_tree_summary_with_session(
    session: &cell_project::ProjectDocumentProjectHandle,
    source: ProjectSource,
    asset: AssetId,
    max_depth: Option<usize>,
    max_nodes: usize,
    text_preview_chars: usize,
    intent: Option<&str>,
    cursor: Option<String>,
) -> Reply {
    cell_editor_host::automation::read_contract::validate_intent(intent)?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let has_input_cursor = cursor.is_some();
    let raw_view = pollster::block_on(async {
        let snapshot = match doc_source {
            ProjectDocumentSource::Author => session.open_document(asset).await?,
            ProjectDocumentSource::Saved => {
                let saved = session.open_saved_document(asset).await?;
                session.recheck_saved_document(saved.baseline).await?;
                saved
            }
        };
        let query = ProjectDomainQuery {
            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            asset,
            query: cell_semantics::SemanticQuery {
                scope: None,
                kinds: Default::default(),
                include_descendants: true,
                cursor,
                limit: Some(max_nodes.clamp(1, 1024) as u32),
            },
        };
        let view = session.query_document(snapshot.baseline, query).await?;
        serde_json::to_value(view)
            .map_err(|error| BridgeError::new("internal", error.to_string()))
    })?;
    let value = cell_editor_host::automation::read_contract::build_tree_summary_from_domain_view(
        &raw_view,
        max_depth,
        max_nodes,
        text_preview_chars,
        intent,
        has_input_cursor,
    )?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(crate) fn run_document_tree_summary(
    path: &Path,
    source: ProjectSource,
    asset: AssetId,
    max_depth: Option<usize>,
    max_nodes: usize,
    text_preview_chars: usize,
    intent: Option<&str>,
    cursor: Option<String>,
) -> Reply {
    cell_editor_host::automation::read_contract::validate_intent(intent)?;
    let provider = DesktopProjectStoreProvider::new();
    cell_editor_host::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let session = pollster::block_on(
        provider.open_document_project(
            ProjectLocator::DesktopPath(path.to_path_buf()),
            ProjectAccessMode::ReadOnly,
        ),
    )
    .map_err(document_store_error)?;
    run_document_tree_summary_with_session(
        &session,
        source,
        asset,
        max_depth,
        max_nodes,
        text_preview_chars,
        intent,
        cursor,
    )
}

pub(crate) fn run_headless_ui_preview_with_session(
    session: &cell_project::ProjectDocumentProjectHandle,
    source: ProjectSource,
    request: cell_editor_host::automation::headless_preview::HeadlessUiPreviewRequest,
) -> Reply {
    request.validate()?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let value = pollster::block_on(
        cell_editor_host::automation::headless_preview::render_session_ui_preview(
            session.as_ref(),
            doc_source,
            &request,
        ),
    )?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(crate) fn run_headless_ui_interact_with_session(
    session: &cell_project::ProjectDocumentProjectHandle,
    source: ProjectSource,
    request: cell_editor_host::automation::headless_preview::HeadlessUiInteractRequest,
) -> Reply {
    request.validate()?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let value = pollster::block_on(
        cell_editor_host::automation::headless_preview::interact_session_ui_preview(
            session.as_ref(),
            doc_source,
            &request,
        ),
    )?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(super) fn run_headless_ui_interact(
    path: &Path,
    source: ProjectSource,
    request: cell_editor_host::automation::headless_preview::HeadlessUiInteractRequest,
) -> Reply {
    request.validate()?;
    let provider = DesktopProjectStoreProvider::new();
    cell_editor_host::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let value = pollster::block_on(async {
        let locator = ProjectLocator::DesktopPath(path.to_path_buf());
        let session = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .map_err(document_store_error)?;
        cell_editor_host::automation::headless_preview::interact_session_ui_preview(
            session.as_ref(),
            doc_source,
            &request,
        )
        .await
    })?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

pub(crate) fn project_info_with_session(
    session: &cell_project::ProjectDocumentProjectHandle,
    path: &Path,
    source: ProjectSource,
) -> Reply {
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let value = project_info(session, path, doc_source)?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

/// Render a local `{"custom": "ui"}` asset completely offscreen via EUI's CPU rasterizer
/// without launching a GUI window, returning an MCP-ready PNG image payload + widget bounds.
pub(super) fn run_headless_ui_preview(
    path: &Path,
    source: ProjectSource,
    request: cell_editor_host::automation::headless_preview::HeadlessUiPreviewRequest,
) -> Reply {
    request.validate()?;
    let provider = DesktopProjectStoreProvider::new();
    cell_editor_host::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let doc_source = match source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let value = pollster::block_on(async {
        let locator = ProjectLocator::DesktopPath(path.to_path_buf());
        let session = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .map_err(document_store_error)?;
        cell_editor_host::automation::headless_preview::render_session_ui_preview(
            session.as_ref(),
            doc_source,
            &request,
        )
        .await
    })?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

async fn execute(
    provider: &DesktopProjectStoreProvider,
    path: &Path,
    operation: Operation,
    source: ProjectDocumentSource,
    write: bool,
    delivery: &mut Option<Delivery>,
) -> Reply {
    let locator = ProjectLocator::DesktopPath(path.to_path_buf());
    if let Operation::Create(name) = operation {
        let session = ProjectLifecycleCommands::trusted_local(provider)
            .create_empty_document_project(ProjectCreateRequest {
                name,
                locator: Some(locator),
            })
            .await
            .map_err(document_store_error)?;
        return project_info(&session, path, source);
    }
    if matches!(operation, Operation::RecoveryInfo) {
        let session = provider
            .open_document_recovery(locator)
            .await
            .map_err(document_store_error)?;
        let mut info = project_info(&session, path, source)?;
        info["selection"] = json!("previous_verified_commit");
        info["read_only"] = json!(true);
        return Ok(info);
    }
    let mode = if write {
        ProjectAccessMode::Writable
    } else {
        ProjectAccessMode::ReadOnly
    };
    let session = provider
        .open_document_project(locator, mode)
        .await
        .map_err(document_store_error)?;
    match operation {
        Operation::Create(_) | Operation::RecoveryInfo => unreachable!("dedicated lifecycle"),
        Operation::Info => project_info(&session, path, source),
        Operation::List { after, limit } => {
            let page = session.list_project_documents(source, after, limit).await?;
            Ok(json!({
                "project": session.manifest().project_id,
                "project_revision": page.revision,
                "assets": page.assets,
                "next_after": page.next_after,
            }))
        }
        Operation::Query(query) => {
            let snapshot = match source {
                ProjectDocumentSource::Author => session.open_document(query.asset).await?,
                ProjectDocumentSource::Saved => {
                    let saved = session.open_saved_document(query.asset).await?;
                    session.recheck_saved_document(saved.baseline).await?;
                    saved
                }
            };
            let view = session.query_document(snapshot.baseline, query).await?;
            serde_json::to_value(view)
                .map_err(|error| BridgeError::new("internal", error.to_string()))
        }
        Operation::Execute(OriginalCommand {
            revision,
            id,
            command,
        }) => {
            let ticket = session.project_command_result_ticket(revision, id, &command)?;
            let (result, baseline) =
                if let ProjectCommand::ApplySemanticAction { asset, .. } = &command {
                    let doc = session.open_document(*asset).await?;
                    if doc.baseline.project_revision() != revision {
                        return Err(BridgeError::new(
                            "revision_conflict",
                            "document project revision changed",
                        ));
                    }
                    let plan = session
                        .prepare_document_command(doc.baseline, id, command)
                        .await?;
                    let receipt = session.apply_prepared_document_command(plan).await?;
                    (receipt.result, Some(receipt.baseline))
                } else {
                    (
                        session
                            .execute_project_command(revision, id, command)
                            .await?,
                        None,
                    )
                };
            command_reply(session, path, result, ticket, baseline, delivery).await
        }
        Operation::ImportGlb(request) => {
            if session.current_revision()? != request.expected_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "document project revision changed",
                ));
            }
            let prepared = prepare_glb(&session, &request).await?;
            let (result, ticket) =
                match cell_editor_host::session_api::execute_document_resource_command(
                    session.as_ref(),
                    request.expected_revision,
                    request.command_id,
                    prepared.command,
                )
                .await
                {
                    Ok(pair) => pair,
                    Err(failure) => {
                        let error = BridgeError::from(failure.error);
                        return match failure.ticket {
                            Some(ticket) => Ok(
                                json!({"error": error.with_operation(ticket.command_id.to_string()), "result_ticket": ticket}),
                            ),
                            None => Err(error),
                        };
                    }
                };
            let accepted = matches!(
                result.status,
                ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
            );
            let mut value = command_reply(session, path, result, ticket, None, delivery).await?;
            if accepted {
                value["prefab"] = json!(prepared.prefab);
                value["assets"] = json!(prepared.assets);
            }
            Ok(value)
        }
        Operation::QueryResult(lookup) => {
            let ticket = match lookup {
                ResultLookup::Ticket(ticket) => ticket,
                ResultLookup::Original(original) => session.project_command_result_ticket(
                    original.revision,
                    original.id,
                    &original.command,
                )?,
                ResultLookup::Glb(request) => {
                    let prepared = prepare_glb(&session, &request).await?;
                    session.project_command_result_ticket(
                        request.expected_revision,
                        request.command_id,
                        &prepared.command,
                    )?
                }
            };
            let status = match session.query_command_result(ticket.clone()).await? {
                ProjectDocumentCommandOutcome::Synced { result } => {
                    let confirmation = ticket
                        .confirmation(&result)
                        .map_err(|error| invalid(error.to_string()))?;
                    return Ok(json!({
                        "status": "synced",
                        "result_ticket": ticket,
                        "result_confirmation": confirmation,
                        "command": result,
                    }));
                }
                ProjectDocumentCommandOutcome::Expired => "result_details_expired",
                ProjectDocumentCommandOutcome::AwaitingRecovery => "pending",
                ProjectDocumentCommandOutcome::NotCommitted => "not_committed",
                ProjectDocumentCommandOutcome::Unknown => "unknown",
            };
            Ok(json!({"status": status, "result_ticket": ticket}))
        }
        Operation::AckResult(confirmation) => {
            let acknowledgement = session.acknowledge_command_result(confirmation).await?;
            Ok(json!({"acknowledgement": acknowledgement}))
        }
        Operation::Compact => {
            let maintenance = session.maintain_document_storage().await?;
            Ok(json!({
                "examined_segments": maintenance.examined_segments,
                "removed_segments": maintenance.removed_segments,
                "removed_logical_bytes": maintenance.removed_logical_bytes,
                "deferred_for_readers": maintenance.deferred_for_readers,
                "reader_epoch": maintenance.reader_epoch,
                "dense_segment_bytes": maintenance.dense_segment_bytes,
                "compaction_budget_limited": maintenance.compaction_budget_limited,
            }))
        }
    }
}

async fn prepare_glb(
    session: &ProjectDocumentProjectHandle,
    request: &GlbImportRequest,
) -> Result<cell_editor_host::session_api::PreparedDocumentGltfImport, BridgeError> {
    cell_editor_host::session_api::prepare_native_document_gltf_import(
        &request.source_path,
        cell_editor_host::session_api::DocumentGltfImportTarget {
            project: session.manifest().project_id,
            command: request.command_id,
            directory: request.destination.clone(),
        },
    )
    .await
    .map_err(glb_error)
}

async fn command_reply(
    session: ProjectDocumentProjectHandle,
    path: &Path,
    result: ProjectCommandResult,
    ticket: ProjectDocumentCommandTicket,
    baseline: Option<cell_project::ProjectDocumentBaseline>,
    delivery: &mut Option<Delivery>,
) -> Reply {
    // A terminal writer keeps its lease until the accepted command is recoverable.
    if result.status == ProjectCommandStatus::AcceptedInSession {
        session.flush_document_recovery().await?;
    }
    let state = session.state()?;
    let mut value = json!({
        "project": session.manifest().project_id,
        "project_revision": result.revision,
        "command": result,
        "result_ticket": ticket,
        "recovery_synced": state.recovery_synced,
        "saved_through": state.saved_through,
        "dirty": state.dirty,
    });
    if let Some(baseline) = baseline {
        value["asset"] = json!(baseline.asset());
        value["document_revision"] = json!(baseline.document_revision());
    }
    if !state.dirty {
        if let Some(hint) = crate::local_batch::storage_hint_for_path(path) {
            value["storage_hint"] = json!(hint);
        }
    }
    if matches!(
        result.status,
        ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
    ) {
        *delivery = Some(Delivery { session, result });
    }
    Ok(value)
}

fn parse_glb_request(input: Value) -> Result<GlbImportRequest, BridgeError> {
    let mut input = into_object(input)?;
    let (source_path, expected_revision, command_id, destination) = serde_json::from_value::<(
        PathBuf,
        ProjectRevision,
        ProjectCommandId,
        Option<AssetPath>,
    )>(json!([
        input.remove("source_path"),
        input.remove("expected_revision"),
        input.remove("command_id"),
        input.remove("destination"),
    ]))
    .map_err(|error| invalid(error.to_string()))?;
    require_consumed(input)?;
    if !source_path.is_absolute() {
        return Err(invalid("source_path must be an absolute native path"));
    }
    Ok(GlbImportRequest {
        source_path,
        expected_revision,
        command_id,
        destination,
    })
}

fn glb_error(error: cell_editor_host::session_api::GltfImportError) -> BridgeError {
    cell_project::ProjectSessionPortError::new(
        error.error_code(),
        "convert GLB source",
        error.to_string(),
    )
    .into()
}

fn parse_command(input: Value, save: bool) -> Result<OriginalCommand, BridgeError> {
    let mut input = into_object(input)?;
    let command = if save {
        ProjectCommand::SaveAll
    } else {
        serde_json::from_value(
            input
                .remove("command")
                .ok_or_else(|| invalid("command is required"))?,
        )
        .map_err(|error| invalid(error.to_string()))?
    };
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
            "command unavailable for terminal document projects",
        ));
    }
    if let ProjectCommand::ApplySemanticAction { request, .. } = &command
        && request.expected_revision.is_none()
    {
        return Err(invalid(
            "semantic command requires the original document revision",
        ));
    }
    let (revision, id) = serde_json::from_value::<(ProjectRevision, ProjectCommandId)>(json!([
        input.remove("expected_revision"),
        input.remove("command_id")
    ]))
    .map_err(|error| invalid(error.to_string()))?;
    require_consumed(input)?;
    Ok(OriginalCommand {
        revision,
        id,
        command,
    })
}

fn project_info(
    session: &ProjectDocumentProjectHandle,
    path: &Path,
    source: ProjectDocumentSource,
) -> Reply {
    let manifest = session.project_manifest(source)?;
    let state = session.state()?;
    let (source, revision) = match source {
        ProjectDocumentSource::Author => ("author", state.author),
        ProjectDocumentSource::Saved => ("saved", state.saved_through),
    };
    let canonical_path = path.canonicalize().ok();
    Ok(json!({
        "project": manifest.project_id,
        "project_revision": revision,
        "source": source,
        "canonical_path": canonical_path.as_deref().and_then(Path::to_str),
        "manifest": manifest,
        "author": state.author,
        "recovery_synced": state.recovery_synced,
        "saved_through": state.saved_through,
        "dirty": state.dirty,
    }))
}

fn into_object(value: Value) -> Result<Map<String, Value>, BridgeError> {
    match value {
        Value::Object(object) => Ok(object),
        _ => Err(invalid("document project input must be an object")),
    }
}

fn require_consumed(input: Map<String, Value>) -> Result<(), BridgeError> {
    if let Some(field) = input.keys().next() {
        return Err(invalid(format!("unknown input field {field:?}")));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> BridgeError {
    BridgeError::new("invalid_request", message)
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
