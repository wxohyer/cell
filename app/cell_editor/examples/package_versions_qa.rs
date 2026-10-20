//! Artifact-only QA proposal for a later cell_editor example, never a product endpoint.
//! Usage: package_versions_qa <closed.cell> <qa-user-state> <expected-project>
//!        <expected-project-revision> <asset-id> [<asset-id> ...]
//! Opens the formal ReadOnly Provider; reads ALL immutable revisions of the exact
//! selected assets, including images not reachable from a new package export.
use cell_editor::session_api::configure_product_session;
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectLocator, ProjectResourceBlobRequest,
    ProjectRevision, ProjectSavedAuthorDocumentRequest, ProjectStoreProvider,
};
use cell_storage::OperationContext;
use db::{AssetId, BlobId, ProjectId};
use std::collections::BTreeSet;
use std::error::Error;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

const QA_ROOT: &str = "/Volumes/App/codex/Cell-editor-cli/c5b";
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

fn controlled_existing_dir(value: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = Path::new(value);
    if !path.is_absolute()
        || !path.starts_with(QA_ROOT)
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("QA input must be an absolute controlled stage path".into());
    }
    let resolved = path.canonicalize()?;
    if !resolved.starts_with(Path::new(QA_ROOT).canonicalize()?) || !resolved.is_dir() {
        return Err("QA input must resolve to an existing controlled directory".into());
    }
    Ok(resolved)
}

fn add_bytes(total: &mut u64, len: usize) -> Result<(), Box<dyn Error>> {
    *total = total
        .checked_add(len as u64)
        .ok_or("QA byte counter overflow")?;
    if *total > MAX_TOTAL_BYTES {
        return Err("complete QA version evidence exceeds 512 MiB".into());
    }
    Ok(())
}

fn inspect(args: &[String]) -> Result<serde_json::Value, Box<dyn Error>> {
    if args.len() < 5 {
        return Err("usage: package_versions_qa <closed.cell> <existing-qa-user-state> <expected-project> <expected-project-revision> <asset-id> [...]".into());
    }
    let project_path = controlled_existing_dir(&args[0])?;
    let user_state = controlled_existing_dir(&args[1])?;
    let expected_project: ProjectId = args[2].parse()?;
    let expected_revision = ProjectRevision::new(args[3].parse()?);
    let selected: BTreeSet<AssetId> = args[4..]
        .iter()
        .map(|value| value.parse())
        .collect::<Result<_, _>>()?;
    if selected.is_empty() || selected.len() > 2048 || selected.len() != args.len() - 4 {
        return Err("QA asset selection must be nonempty, unique and at most 2048".into());
    }
    let provider = DesktopProjectStoreProvider::with_user_state_root(&user_state);
    let session = pollster::block_on(provider.open_project(
        ProjectLocator::DesktopPath(project_path.clone()),
        ProjectAccessMode::ReadOnly,
    ))?;
    configure_product_session(session.as_ref())?;
    if session.access_mode()? != ProjectAccessMode::ReadOnly {
        return Err("formal Provider did not return ReadOnly".into());
    }
    let explorer = session.current_explorer_snapshot()?;
    let catalog = session.current_catalog()?;
    let cursor = session.edit_cursor()?;
    let history = session.history_state()?;
    if explorer.project_id != expected_project
        || catalog.project_id != expected_project
        || ProjectRevision::new(explorer.generation) != expected_revision
        || selected
            .iter()
            .any(|asset| !catalog.assets.contains_key(asset))
    {
        return Err("closed QA project/PR/selected owner identity differs".into());
    }
    let lifecycle = session.query_session_lifecycle(expected_project, expected_revision, cursor)?;
    if !lifecycle.fully_published || lifecycle.unpublished {
        return Err("QA inspection requires a fully published closed baseline".into());
    }
    let saved = pollster::block_on(
        session.saved_publication_snapshot(expected_project, expected_revision),
    )?;
    if saved.catalog != catalog || saved.project_revision != expected_revision {
        return Err("ReadOnly current and formally verified Saved catalogs differ".into());
    }
    let selected_revisions: Vec<_> = catalog
        .revisions
        .values()
        .filter(|revision| selected.contains(&revision.asset_id))
        .collect();
    if selected_revisions.len() > 4096 {
        return Err("QA immutable image count exceeds 4096".into());
    }
    let context = OperationContext::default().with_budget(MAX_TOTAL_BYTES);
    let mut total = 0u64;
    let mut versions = Vec::new();
    for version in selected_revisions {
        let read = pollster::block_on(session.read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: expected_project,
                asset: version.asset_id,
                revision: version.id,
                expected_project_revision: expected_revision,
                max_bytes: cell_project::IMPORT_DESCRIPTOR_BYTES as u64,
            },
            context.clone(),
        ))?;
        let content: Vec<_> = version
            .blobs
            .iter()
            .filter(|blob| blob.role == "content")
            .collect();
        if content.len() != 1
            || read.project != expected_project
            || read.project_revision != expected_revision
            || read.asset != version.asset_id
            || read.revision != version.id
            || read.kind != catalog.assets[&version.asset_id].kind
            || read.hash != content[0].blob
            || BlobId::for_bytes(&read.bytes) != read.hash
            || read.bytes.len() as u64 != content[0].len
        {
            return Err("formal exact saved document identity/hash/length differs".into());
        }
        add_bytes(&mut total, read.bytes.len())?;
        let mut roles = BTreeSet::new();
        let mut auxiliary = Vec::new();
        for blob in &version.blobs {
            if !roles.insert(&blob.role) {
                return Err("duplicate exact revision role".into());
            }
            if blob.role == "content" {
                continue;
            }
            let block = pollster::block_on(session.read_resource_blob(
                ProjectResourceBlobRequest {
                    project: expected_project,
                    asset: version.asset_id,
                    revision: version.id,
                    role: blob.role.clone(),
                    max_bytes: blob.len.max(1),
                    expected_project_revision: Some(expected_revision),
                },
                context.clone(),
            ))?;
            if block.project != expected_project
                || block.project_revision != expected_revision
                || block.asset != version.asset_id
                || block.revision != version.id
                || block.role != blob.role
                || block.blob != blob.blob
                || block.bytes.len() as u64 != blob.len
                || BlobId::for_bytes(&block.bytes) != blob.blob
            {
                return Err("formal auxiliary role identity/hash/length differs".into());
            }
            add_bytes(&mut total, block.bytes.len())?;
            auxiliary.push(serde_json::json!({
                "role": block.role, "blob": block.blob, "len": block.bytes.len(),
                "bytes": block.bytes,
            }));
        }
        versions.push(serde_json::json!({
            "asset": read.asset, "revision": read.revision, "kind": read.kind,
            "is_current": catalog.assets[&read.asset].current_revision == Some(read.revision),
            "version_metadata": version, "content_hash": read.hash,
            "document_bytes": read.bytes, "references": read.references,
            "auxiliary": auxiliary,
        }));
    }
    let after_saved = pollster::block_on(
        session.saved_publication_snapshot(expected_project, expected_revision),
    )?;
    if session.current_explorer_snapshot()? != explorer
        || session.current_catalog()? != catalog
        || session.edit_cursor()? != cursor
        || session.history_state()? != history
        || session.query_session_lifecycle(expected_project, expected_revision, cursor)?
            != lifecycle
        || after_saved.project_revision != expected_revision
        || after_saved.catalog != catalog
        || after_saved.entrypoints != saved.entrypoints
    {
        return Err("exact authority changed during read-only immutable image inspection".into());
    }
    let report = serde_json::json!({
        "mode": "formal-readonly-all-selected-asset-revisions",
        "project_path": project_path, "user_state_path": user_state,
        "project": expected_project, "published_revision": expected_revision,
        "selected_assets": selected, "lifecycle_before_and_after": lifecycle,
        "cursor_before_and_after": cursor, "history_before_and_after": history,
        "catalog_before_and_after": catalog, "explorer_before_and_after": explorer,
        "authority_unchanged": true, "total_read_bytes": total, "versions": versions,
        "readonly_session_released_before_stdout": true,
    });
    drop(session);
    drop(provider);
    Ok(report)
}

fn main() -> Result<(), Box<dyn Error>> {
    let report = inspect(&std::env::args().skip(1).collect::<Vec<_>>())?;
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, &report)?;
    stdout.write_all(b"\n")?;
    Ok(())
}
