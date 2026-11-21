use super::*;
/// Read the complete current author set, not just the active editor or open tabs.
/// This read-only preflight never turns unsaved work into an implicit Save.
pub(super) async fn guard_author_state(
    session: Option<&dyn cell_project::ProjectSessionPort>,
) -> Result<(), ProjectTaskFailure> {
    let Some(session) = session else {
        return Ok(());
    };
    let project = session.manifest().project_id;
    let context = cell_storage::OperationContext::default();
    if cell_project::retry_immutable_session_read(&context, "project switch preflight", || {
        std::future::ready(session.has_unsaved_author_changes())
    })
    .await
    .map_err(ProjectTaskFailure::Session)?
    {
        return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
            ProjectSessionErrorCode::InvalidRequest,
            "project lifecycle",
            "项目存在未保存作者状态，请明确保存或处理后再切换",
        )));
    }
    #[cfg(not(target_arch = "wasm32"))]
    if session.document_session().is_some() {
        // The Core's root state covers all documents. A scoped Workbench view
        // must not traverse the directory or substitute its one visible asset.
        return Ok(());
    }

    let before =
        cell_project::retry_immutable_session_read(&context, "project switch preflight", || {
            std::future::ready(session.current_explorer_snapshot())
        })
        .await
        .map_err(ProjectTaskFailure::Session)?;
    let cursor =
        cell_project::retry_immutable_session_read(&context, "project switch preflight", || {
            std::future::ready(session.author_cursor())
        })
        .await
        .map_err(ProjectTaskFailure::Session)?;
    let catalog =
        cell_project::retry_immutable_session_read(&context, "project switch preflight", || {
            std::future::ready(session.current_catalog())
        })
        .await
        .map_err(ProjectTaskFailure::Session)?;
    if before.project_id != project || catalog.project_id != project {
        return Err(ProjectTaskFailure::Internal("项目会话身份已变化".into()));
    }
    if catalog.assets.len() > 4096 {
        return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
            ProjectSessionErrorCode::BudgetExceeded,
            "project lifecycle",
            "author-set guard exceeds 4096 assets",
        )));
    }
    let expected = cell_project::ProjectRevision::new(before.generation);
    let mut has_initial_documents = false;
    for asset in catalog.assets.values() {
        let read = cell_project::retry_immutable_session_read(
            &context,
            "project switch preflight",
            || {
                session.read_author_document(
                    cell_project::ProjectAuthorDocumentRequest {
                        project,
                        asset: asset.id,
                        expected_project_revision: expected,
                        max_bytes: 32 * 1024 * 1024,
                    },
                    context.clone(),
                )
            },
        )
        .await;
        match read {
            Ok(doc) if doc.document.dirty => {
                return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidRequest,
                    "project lifecycle",
                    "项目存在未保存作者状态，请明确保存或处理后再切换",
                )));
            }
            Ok(doc) => has_initial_documents |= doc.saved_revision.is_none(),
            Err(error)
                if error.code() == ProjectSessionErrorCode::Unsupported
                    && asset.current_revision.is_some() => {}
            Err(error) => return Err(ProjectTaskFailure::Session(error)),
        }
    }
    let after =
        cell_project::retry_immutable_session_read(&context, "project switch preflight", || {
            std::future::ready(session.current_explorer_snapshot())
        })
        .await
        .map_err(ProjectTaskFailure::Session)?;
    if after.project_id != project
        || after.generation != before.generation
        || cell_project::retry_immutable_session_read(&context, "project switch preflight", || {
            std::future::ready(session.author_cursor())
        })
        .await
        .map_err(ProjectTaskFailure::Session)?
            != cursor
    {
        return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            "project lifecycle",
            "切换前作者状态发生变化",
        )));
    }
    if has_initial_documents {
        // CreateAsset may publish catalog metadata without a content revision.
        // Its clean initial document is not itself an unsaved author edit, but
        // only the original session can prove that the complete accepted root
        // is published. A clean body alone cannot prove a new catalog entry safe.
        #[cfg(feature = "memory-first-authoring")]
        let initial_documents_are_published = match cursor {
            Some(cursor) => cell_project::retry_immutable_session_read(
                &context,
                "project switch preflight",
                || std::future::ready(session.session_is_fully_published(project, cursor)),
            )
            .await
            .map_err(ProjectTaskFailure::Session)?,
            None => false,
        };
        #[cfg(not(feature = "memory-first-authoring"))]
        let initial_documents_are_published = false;
        if !initial_documents_are_published {
            return Err(ProjectTaskFailure::Session(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidRequest,
                "project lifecycle",
                "项目存在未保存作者状态，请明确保存或处理后再切换",
            )));
        }
    }
    Ok(())
}
