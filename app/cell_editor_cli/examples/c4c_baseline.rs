//! Create a small saved QA baseline through the same formal Provider/Session APIs.
//! Usage: c4c_baseline <new.cell> <user-state-directory> [project-name]
//! Read-only inspection: c4c_baseline inspect <saved.cell> <user-state-directory>
//! Both paths must stay under /Volumes/App/codex/Cell-editor-cli/c4/c4c.
//! This helper never writes author JSON, substitutes adapters, or runs a GUI.
use cell_editor::session_api::configure_product_session;
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectAssetQuery,
    ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandId, ProjectCommandStatus,
    ProjectCreateRequest, ProjectEntryRef, ProjectLifecycleCommands, ProjectLifecycleRequest,
    ProjectLocator, ProjectRevision, ProjectSessionEditStatus, ProjectStoreProvider,
};
use db::AssetKind;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

const ARTIFACT_ROOT: &str = "/Volumes/App/codex/Cell-editor-cli/c4/c4c";

fn command_id() -> ProjectCommandId {
    ProjectCommandId::from_bytes(uuid::Uuid::new_v4().into_bytes())
        .expect("a UUID v4 is a nonzero command identity")
}

fn controlled_path(value: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = Path::new(value);
    let artifact_root = Path::new(ARTIFACT_ROOT);
    if !path.is_absolute()
        || !path.starts_with(artifact_root)
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(format!("QA output must be an absolute path below {ARTIFACT_ROOT}").into());
    }
    let parent = path.parent().ok_or("QA output needs a parent directory")?;
    let name = path
        .file_name()
        .ok_or("QA output needs a file/directory name")?;
    std::fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    if !parent.starts_with(artifact_root.canonicalize()?) {
        return Err("QA output parent resolves outside the controlled artifact directory".into());
    }
    let resolved = parent.join(name);
    if resolved.exists() {
        let existing = resolved.canonicalize()?;
        if !existing.starts_with(artifact_root.canonicalize()?) {
            return Err(
                "existing QA output resolves outside the controlled artifact directory".into(),
            );
        }
        return Ok(existing);
    }
    if std::fs::symlink_metadata(&resolved).is_ok() {
        return Err("QA output is an unresolved existing filesystem entry".into());
    }
    Ok(resolved)
}

fn create_baseline(args: &[String]) -> Result<serde_json::Value, Box<dyn Error>> {
    if !(2..=3).contains(&args.len()) {
        return Err("usage: c4c_baseline <new.cell> <user-state-directory> [project-name]".into());
    }
    let project_path = controlled_path(&args[0])?;
    let user_state = controlled_path(&args[1])?;
    let name = args
        .get(2)
        .map(String::as_str)
        .unwrap_or("C4C semantic parity baseline");
    if project_path.exists() {
        return Err("baseline destination already exists; creation was not attempted".into());
    }
    let provider = DesktopProjectStoreProvider::with_user_state_root(&user_state);
    let create_request = ProjectLifecycleRequest::create(ProjectCreateRequest {
        name: name.into(),
        locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
    });
    let create_project_command = create_request.command_id;
    let session = pollster::block_on(async {
        // The formal lifecycle receipt distinguishes created-needs-open and
        // unknown outcomes. Never retry Create after either result.
        ProjectLifecycleCommands::trusted_local(&provider)
            .execute(create_request)
            .await
            .into_session()
    })?;
    configure_product_session(session.as_ref())?;
    let snapshot = session.current_explorer_snapshot()?;
    let project = snapshot.project_id;
    let revision = ProjectRevision::new(snapshot.generation);
    let initial = session.query_session_lifecycle(project, revision, session.edit_cursor()?)?;
    if !initial.fully_published {
        return Err("fresh formal project unexpectedly contains unpublished author state".into());
    }

    let definitions = baseline_definitions();
    let mut creation = Vec::new();
    for (role, display_name, kind) in &definitions {
        let before = session.query_session_lifecycle(project, revision, session.edit_cursor()?)?;
        let history = session.history_state()?;
        // Reviewed CreateAsset freezes its domain-factory initial body once.
        // Calling an adapter directly would not establish the formal baseline.
        let plan = pollster::block_on(session.prepare_session_edit(
            command_id(),
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: (*display_name).into(),
                kind: kind.clone(),
            },
            format!("C4C baseline create {role}"),
            revision,
            before.cursor,
        ))?;
        let preview = plan.preview().clone();
        if session.query_session_lifecycle(project, revision, before.cursor)? != before
            || session.history_state()? != history
        {
            return Err(format!("prepare for {role} changed author authority").into());
        }
        let accepted = pollster::block_on(session.apply_prepared_session_edit(plan))?;
        if accepted.status != ProjectSessionEditStatus::AcceptedInSession
            || accepted.published_revision != revision
            || accepted.from != before.cursor
            || accepted.to.session != before.cursor.session
            || accepted.to.seq
                != before
                    .cursor
                    .seq
                    .checked_add(1)
                    .ok_or("edit sequence overflow")?
            || accepted.history.undo_len != history.undo_len + 1
        {
            return Err(format!(
                "{role} creation did not accept exactly one author transaction: {accepted:?}"
            )
            .into());
        }
        creation.push(serde_json::json!({"role": role, "prepare": preview, "apply": accepted}));
    }

    let cursor = session.edit_cursor()?;
    let plan = pollster::block_on(session.prepare_session_save(
        command_id(),
        None,
        "C4C establish saved three-domain baseline".into(),
        revision,
        cursor,
    ))?;
    let saved = pollster::block_on(session.apply_prepared_session_save(plan))?;
    if saved.command.status != ProjectCommandStatus::Applied || saved.saved_through != cursor {
        return Err(format!("baseline was not fully saved: {saved:?}").into());
    }
    let published_revision = saved.command.revision;
    let lifecycle = session.query_session_lifecycle(project, published_revision, cursor)?;
    if !lifecycle.fully_published || lifecycle.unpublished {
        return Err("saved baseline did not obtain the formal full-published proof".into());
    }

    let mut assets = BTreeMap::new();
    let mut metadata = Vec::new();
    let mut seen = BTreeSet::new();
    let mut query = ProjectAssetQuery::new(project);
    query.expected_revision = Some(published_revision);
    query.limit = 4096;
    loop {
        let page = pollster::block_on(session.query_assets(query.clone()))?;
        if page.project != project || page.project_revision != published_revision {
            return Err("asset enumeration changed project or published baseline".into());
        }
        for entry in page.assets {
            if !seen.insert(entry.asset) {
                return Err("asset enumeration repeated an identity".into());
            }
            let Some((role, _, kind)) = definitions
                .iter()
                .find(|(_, name, _)| entry.display_name == *name)
            else {
                return Err("formal minimal baseline contains an unexpected asset".into());
            };
            if entry.kind != *kind || entry.saved_revision.is_none() {
                return Err(
                    format!("{role} lacks its expected type or saved AssetRevision").into(),
                );
            }
            if assets.insert(*role, entry.asset).is_some() {
                return Err("baseline role is not unique".into());
            }
            metadata.push(entry);
        }
        match page.next_cursor {
            Some(next) => query.cursor = Some(next),
            None => break,
        }
    }
    if assets.len() != definitions.len() || session.edit_cursor()? != cursor {
        return Err(
            "minimal baseline inventory/cursor does not match its three formal creates".into(),
        );
    }
    // No caller-owned recovery worker exists here. All writes were awaited and
    // their formal outcomes consumed before this exact full-published proof.
    if !session.session_is_fully_published(project, cursor)? {
        return Err("baseline authority became unsafe to release".into());
    }
    let report = serde_json::json!({
        "project_path": project_path, "user_state_path": user_state,
        "project": project, "create_project_command": create_project_command,
        "initial_revision": revision, "published_revision": published_revision,
        "initial_lifecycle": initial, "lifecycle": lifecycle, "assets": assets,
        "asset_metadata": metadata, "create_receipts": creation, "save": saved,
        "writer_released": true,
    });
    drop(session);
    drop(provider);
    Ok(report)
}

fn baseline_definitions() -> [(&'static str, &'static str, AssetKind); 3] {
    [
        ("blueprint", "C4C Blueprint", AssetKind::Blueprint),
        ("ui", "C4C UI", AssetKind::Custom("ui".into())),
        ("scene", "C4C Scene", AssetKind::Scene),
    ]
}

fn inspect_saved(args: &[String]) -> Result<serde_json::Value, Box<dyn Error>> {
    if args.len() != 2 {
        return Err("usage: c4c_baseline inspect <saved.cell> <user-state-directory>".into());
    }
    let project_path = controlled_path(&args[0])?;
    let user_state = controlled_path(&args[1])?;
    if !project_path.is_dir() {
        return Err("saved project does not exist".into());
    }
    let provider = DesktopProjectStoreProvider::with_user_state_root(&user_state);
    let session = pollster::block_on(provider.open_project(
        ProjectLocator::DesktopPath(project_path.clone()),
        ProjectAccessMode::ReadOnly,
    ))?;
    configure_product_session(session.as_ref())?;
    if session.access_mode()? != ProjectAccessMode::ReadOnly {
        return Err("inspection did not obtain a read-only Session".into());
    }
    let snapshot = session.current_explorer_snapshot()?;
    let project = snapshot.project_id;
    let revision = ProjectRevision::new(snapshot.generation);
    let cursor = session.edit_cursor()?;
    let lifecycle = session.query_session_lifecycle(project, revision, cursor)?;
    if !lifecycle.fully_published || lifecycle.unpublished {
        return Err("inspection requires a fully-published project after writer close; retained author state is not saved evidence".into());
    }
    let history = session.history_state()?;
    let definitions = baseline_definitions();
    let mut assets = BTreeMap::new();
    let mut documents = Vec::new();
    let mut seen = BTreeSet::new();
    let mut query = ProjectAssetQuery::new(project);
    query.expected_revision = Some(revision);
    query.limit = 4096;
    loop {
        let page = pollster::block_on(session.query_saved_assets(query.clone()))?;
        if page.project != project || page.project_revision != revision {
            return Err("saved enumeration changed project or revision".into());
        }
        for entry in page.assets {
            if !seen.insert(entry.asset) {
                return Err("saved enumeration repeated an asset identity".into());
            }
            let Some((role, _, kind)) = definitions
                .iter()
                .find(|(_, name, _)| entry.display_name == *name)
            else {
                return Err("saved minimal project contains an unexpected asset".into());
            };
            if entry.kind != *kind || entry.saved_revision.is_none() {
                return Err(format!("{role} is not an exact saved domain resource").into());
            }
            let author = pollster::block_on(session.read_author_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: entry.asset,
                    expected_project_revision: revision,
                    max_bytes: 64 * 1024 * 1024,
                },
                Default::default(),
            ))?;
            if author.project != project
                || author.project_revision != revision
                || author.asset != entry.asset
                || author.saved_revision != entry.saved_revision
                || author.document.dirty
            {
                return Err(
                    format!("{role} complete read is not the same clean saved version").into(),
                );
            }
            let body = std::str::from_utf8(author.document.bytes.as_slice())?.to_owned();
            let body_blob = db::BlobId::for_bytes(author.document.bytes.as_slice());
            if assets.insert(*role, entry.asset).is_some() {
                return Err("saved role is not unique".into());
            }
            documents.push(serde_json::json!({
                "role": role, "metadata": entry,
                "project": author.project, "project_revision": author.project_revision,
                "asset": author.asset, "saved_revision": author.saved_revision,
                "domain": author.document.domain, "document_revision": author.document.revision,
                "dirty": author.document.dirty, "references": author.references,
                "body_bytes": body.len(), "body_blob": body_blob, "body_utf8": body,
            }));
        }
        match page.next_cursor {
            Some(next) => query.cursor = Some(next),
            None => break,
        }
    }
    if assets.len() != definitions.len()
        || session.query_session_lifecycle(project, revision, cursor)? != lifecycle
        || session.history_state()? != history
    {
        return Err("saved inspection changed or truncated its original authority".into());
    }
    let report = serde_json::json!({
        "mode": "inspect-saved-read-only", "project_path": project_path,
        "user_state_path": user_state, "project": project, "published_revision": revision,
        "lifecycle": lifecycle, "history": history, "assets": assets, "documents": documents,
        "inspection_session_released": true,
    });
    drop(session);
    drop(provider);
    Ok(report)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let report = if args.first().is_some_and(|arg| arg == "inspect") {
        inspect_saved(&args[1..])?
    } else {
        create_baseline(&args)?
    };
    // Both branches release their original authority before reporting. This is
    // stdout-only QA evidence, never an author JSON input or persistence path.
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, &report)?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok(())
}
