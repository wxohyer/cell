//! Receipt-producing QA client for the document ProjectSession. All mutations
//! go through the same project/domain commands as the editor.
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn observed(
    ticket: ProjectDocumentCommandTicket,
    expected: ProjectRevision,
    result: ProjectCommandResult,
) -> Result<Value> {
    let confirmation = if result.revision > expected {
        Some(ticket.confirmation(&result)?)
    } else {
        None
    };
    Ok(json!({"receipt": result, "confirmation": confirmation}))
}

async fn request(session: &ProjectDocumentProjectHandle, input: Value) -> Result<Value> {
    let state = session.state()?;
    let project = session.manifest().project_id;
    let op = input["op"].as_str().ok_or("missing operation")?;
    match op {
        "state" => Ok(json!({"project": project, "author":state.author,
            "synced":state.recovery_synced, "saved":state.saved_through,"dirty":state.dirty})),
        "flush" => Ok(json!({"synced":session.flush_document_recovery().await?})),
        "command" => {
            let command: ProjectCommand = serde_json::from_value(input["command"].clone())?;
            let id = serde_json::from_value(input["command_id"].clone())?;
            let expected =
                ProjectRevision::new(input["revision"].as_u64().ok_or("missing revision")?);
            let target = match &command {
                ProjectCommand::ApplySemanticAction { asset, .. } => Some(*asset),
                ProjectCommand::Undo | ProjectCommand::Redo => {
                    Some(serde_json::from_value(input["asset"].clone())?)
                }
                _ => None,
            };
            let (ticket, result) = if let Some(asset) = target {
                let view = session.open_document(asset).await?;
                if view.baseline.project_revision() != expected {
                    return Err("stale document command context".into());
                }
                let ticket = session.document_command_result_ticket(view.baseline, id, &command)?;
                let plan = session
                    .prepare_document_command(view.baseline, id, command)
                    .await?;
                (
                    ticket,
                    session.apply_prepared_document_command(plan).await?.result,
                )
            } else {
                let ticket = session.project_command_result_ticket(expected, id, &command)?;
                (
                    ticket,
                    session
                        .execute_project_command(expected, id, command)
                        .await?,
                )
            };
            observed(ticket, expected, result)
        }
        "save" => {
            let expected =
                ProjectRevision::new(input["revision"].as_u64().ok_or("missing revision")?);
            let id = SystemIdGenerator.generate();
            let command = ProjectCommand::SaveAll;
            let ticket = session.project_command_result_ticket(expected, id, &command)?;
            let result = session
                .execute_project_command(expected, id, command)
                .await?;
            observed(ticket, expected, result)
        }
        "acknowledge" => {
            let confirmation = serde_json::from_value(input["confirmation"].clone())?;
            let status = session.acknowledge_command_result(confirmation).await?;
            Ok(json!({"status":status}))
        }
        "compact" => Ok(serde_json::to_value(
            session.maintain_document_storage().await?,
        )?),
        "document" | "saved_document" => {
            let asset = serde_json::from_value(input["asset"].clone())?;
            let view = if op == "document" {
                session.open_document(asset).await?
            } else {
                session.open_saved_document(asset).await?
            };
            let history = if op == "document" {
                Some(session.document_history(view.baseline)?)
            } else {
                None
            };
            let encoded = view.working.encode();
            Ok(
                json!({"baseline":view.baseline,"dirty":view.dirty,"history":history,
                "body":serde_json::from_slice::<Value>(&encoded)?,"hash":db::BlobId::for_bytes(&encoded)}),
            )
        }
        "close_view" => {
            let asset = serde_json::from_value(input["asset"].clone())?;
            session
                .close_document_view(session.current_open_document(asset)?.baseline)
                .await?;
            Ok(json!({"closed":asset}))
        }
        _ => Err("unknown QA request".into()),
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [root, user_state, mode] = args.as_slice() else {
        return Err("expected project user-state read|write".into());
    };
    let provider = DesktopProjectStoreProvider::with_user_state_root(PathBuf::from(user_state));
    provider.register_domain_adapters(vec![
        Arc::new(ui_editor::UiProjectAdapter::new()),
        Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
    ])?;
    let access = match mode.to_str() {
        Some("read") => ProjectAccessMode::ReadOnly,
        Some("write") => ProjectAccessMode::Writable,
        _ => return Err("unknown access mode".into()),
    };
    let session = pollster::block_on(
        provider.open_document_project(ProjectLocator::DesktopPath(PathBuf::from(root)), access),
    )?;
    let mut stdout = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let input = serde_json::from_str(&line?)?;
        match pollster::block_on(request(&session, input)) {
            Ok(reply) => writeln!(stdout, "{reply}")?,
            Err(error) => writeln!(stdout, "{}", json!({"error":error.to_string()}))?,
        }
        stdout.flush()?;
    }
    drop(session);
    writeln!(stdout, "{}", json!({"closed":true}))?;
    Ok(())
}
