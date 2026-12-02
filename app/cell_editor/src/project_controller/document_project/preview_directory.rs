//! Read one authorized directory page and its immutable preview metadata on the worker.
use super::*;

/// The author may stay at the same revision while SaveAll advances the Saved inventory.
pub(super) type DirectoryBasis = (ProjectRevision, u64);

pub(super) fn directory_basis(
    session: &dyn ProjectDocumentSessionPort,
) -> Result<DirectoryBasis, ProjectSessionPortError> {
    let state = session.state()?;
    Ok((ProjectRevision::new(state.author), state.saved_through))
}

pub(super) struct DirectoryPage {
    pub(super) basis: DirectoryBasis,
    pub(super) list: ProjectDocumentList,
    pub(super) revisions: Vec<db::AssetRevision>,
    pub(super) import_outputs: BTreeMap<AssetRevisionId, Vec<db::DependencyEdge>>,
    pub(super) warning: Option<String>,
}

// Imported model animation clips are associated through the import record's exact output
// pins. Project these reverse edges once per record revision, without fetching source files.
async fn read_import_outputs(
    session: &dyn ProjectDocumentSessionPort,
    project: ProjectId,
    asset: AssetId,
    revision: AssetRevisionId,
    generation: ProjectRevision,
    context: OperationContext,
) -> Result<Vec<db::DependencyEdge>, ProjectSessionPortError> {
    let source = session
        .read_document_blob(
            ProjectResourceBlobRequest {
                project,
                asset,
                revision,
                role: "content".into(),
                expected_project_revision: Some(generation),
                max_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
            },
            context,
        )
        .await?;
    let record = cell_3d::import_record::ImportRecord::decode(&source.bytes)
        .map_err(|cause| error(ProjectSessionErrorCode::InvalidTarget, cause.to_string()))?;
    Ok(record
        .references()
        .into_iter()
        .map(|output| db::DependencyEdge {
            source: asset,
            target: output.asset,
            pinned_revision: output.revision,
            role: "domain:cell.import_record".into(),
        })
        .collect())
}

fn interrupts_page(cause: &ProjectSessionPortError) -> bool {
    matches!(
        cause.code(),
        ProjectSessionErrorCode::RevisionConflict
            | ProjectSessionErrorCode::ExternalConflict
            | ProjectSessionErrorCode::Cancelled
            | ProjectSessionErrorCode::Busy
    )
}

// A Saved raw resource carries an authenticated descriptor and role inventory. A paged
// author document carries neither. Only the former becomes a disposable catalog version.
pub(super) async fn read_directory_page(
    session: &dyn ProjectDocumentSessionPort,
    source: ProjectDocumentSource,
    after: Option<AssetId>,
    cache: &DirectoryCache,
) -> Result<DirectoryPage, ProjectSessionPortError> {
    let basis = directory_basis(session)?;
    let generation = basis.0;
    let list = session.list_project_documents(source, after, 128).await?;
    let project = session.manifest().project_id;
    let mut revisions = Vec::new();
    let mut import_outputs = BTreeMap::new();
    let mut warning = None;
    for record in &list.assets {
        let Some(id) = record.current_revision else {
            continue;
        };
        if cache
            .lock()
            .map_err(|_| unavailable())?
            .revisions
            .get(&id)
            .is_some_and(|known| known.asset_id == record.id)
        {
            continue;
        }
        let context = OperationContext::default();
        let roles = cell_project::retry_immutable_session_read(
            &context,
            "read preview role inventory",
            || {
                session.raw_document_blob_manifest(
                    project,
                    record.id,
                    id,
                    generation,
                    context.clone(),
                )
            },
        )
        .await;
        match roles {
            Ok(Some(blobs)) => {
                if matches!(&record.kind, AssetKind::Custom(kind) if kind == cell_3d::import_record::IMPORT_RECORD_KIND)
                {
                    match cell_project::retry_immutable_session_read(
                        &context,
                        "read import outputs",
                        || {
                            read_import_outputs(
                                session,
                                project,
                                record.id,
                                id,
                                generation,
                                context.clone(),
                            )
                        },
                    )
                    .await
                    {
                        Ok(edges) => {
                            import_outputs.insert(id, edges);
                        }
                        Err(cause) if interrupts_page(&cause) => return Err(cause),
                        Err(cause) => {
                            warning.get_or_insert_with(|| {
                                format!("无法读取导入记录 {}：{cause}", record.path.as_str())
                            });
                        }
                    }
                }
                revisions.push(db::AssetRevision {
                    id,
                    asset_id: record.id,
                    parent: None,
                    // This is a private display projection, not historical authorship metadata.
                    author: cell_permission::PrincipalId::from_raw(project.into_raw()),
                    created_at: record.updated_at,
                    message: String::new(),
                    blobs,
                });
            }
            Ok(None) => {}
            Err(cause) if interrupts_page(&cause) => {
                return Err(cause);
            }
            Err(cause) => {
                warning.get_or_insert_with(|| {
                    format!("资源预览索引读取失败（{}）：{cause}", record.path.as_str())
                });
            }
        }
    }
    if directory_basis(session)? != basis {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "读取资源目录时工程已改变",
        ));
    }
    Ok(DirectoryPage {
        basis,
        list,
        revisions,
        import_outputs,
        warning,
    })
}
