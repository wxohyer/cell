//! Terminal native document-project commands. The selected provider and
//! ProjectDocumentSession own validation, author state and persistence.
use std::io::Read;
use std::path::Path;

use cell_editor::automation::protocol::{MAX_RESULT_BYTES, encode_bounded};
use cell_editor::automation::{BridgeError, Reply};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCommandId,
    ProjectCommandStatus, ProjectCreateRequest, ProjectDocumentProjectHandle,
    ProjectDocumentSource, ProjectDomainQuery, ProjectLifecycleCommands, ProjectLocator,
    ProjectRevision, ProjectStoreError, ProjectStoreProvider,
};
use db::AssetId;
use serde_json::{Map, Value, json};

use crate::args::{CliArgs, Command, ProjectSource};

enum Operation {
    Create(String),
    Info,
    List {
        after: Option<AssetId>,
        limit: usize,
    },
    Query(ProjectDomainQuery),
    Execute {
        revision: ProjectRevision,
        id: ProjectCommandId,
        command: ProjectCommand,
    },
}

pub(super) fn run(args: &CliArgs, stdin: &mut dyn Read) -> Reply {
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
        Command::DocumentExecute | Command::ProjectSave => {
            let mut input = into_object(crate::read_input(&args.input, stdin)?)?;
            let command = if args.command == Command::ProjectSave {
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
                    | ProjectCommand::SetEntrypoint { .. }
                    | ProjectCommand::SaveAll
                    | ProjectCommand::ApplySemanticAction { .. }
            ) {
                return Err(BridgeError::unsupported(
                    "command unavailable for terminal document projects",
                ));
            }
            let (revision, id) =
                serde_json::from_value::<(ProjectRevision, ProjectCommandId)>(json!([
                    input.remove("expected_revision"),
                    input.remove("command_id")
                ]))
                .map_err(|error| invalid(error.to_string()))?;
            require_consumed(input)?;
            Operation::Execute {
                revision,
                id,
                command,
            }
        }
        _ => {
            return Err(BridgeError::unsupported(
                "command unavailable for document projects",
            ));
        }
    };
    let provider = DesktopProjectStoreProvider::new();
    cell_editor::session_api::configure_product_provider(&provider)
        .map_err(document_store_error)?;
    let source = match args.source {
        ProjectSource::Author => ProjectDocumentSource::Author,
        ProjectSource::Saved => ProjectDocumentSource::Saved,
    };
    let value = pollster::block_on(execute(&provider, path, operation, source))?;
    encode_bounded(&value, MAX_RESULT_BYTES)?;
    Ok(value)
}

async fn execute(
    provider: &DesktopProjectStoreProvider,
    path: &Path,
    operation: Operation,
    source: ProjectDocumentSource,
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
    let mode = if matches!(operation, Operation::Execute { .. }) {
        ProjectAccessMode::Writable
    } else {
        ProjectAccessMode::ReadOnly
    };
    let session = provider
        .open_document_project(locator, mode)
        .await
        .map_err(document_store_error)?;
    match operation {
        Operation::Create(_) => unreachable!("creation has a dedicated lifecycle"),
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
        Operation::Execute {
            revision,
            id,
            command,
        } => {
            let result = if let ProjectCommand::ApplySemanticAction { asset, .. } = &command {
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
                session.apply_prepared_document_command(plan).await?.result
            } else {
                session
                    .execute_project_command(revision, id, command)
                    .await?
            };
            // A terminal writer keeps its lease until the original accepted
            // command crosses the recovery boundary.
            if result.status == ProjectCommandStatus::AcceptedInSession {
                session.flush_document_recovery().await?;
            }
            let state = session.state()?;
            Ok(json!({
                "project": session.manifest().project_id,
                "command": result,
                "recovery_synced": state.recovery_synced,
                "saved_through": state.saved_through,
                "dirty": state.dirty,
            }))
        }
    }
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
