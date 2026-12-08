//! HDR 导入与提交确认的后台异步任务执行逻辑。

use super::*;

pub(super) async fn run_hdr_import(
    session: &ProjectSessionHandle,
    request: HdrTextureImportRequest,
    context: OperationContext,
) -> HdrReply {
    #[cfg(feature = "memory-authoring-test")]
    if let Some(cursor) = request.author_cursor {
        match session.edit_cursor() {
            Ok(current) if current == cursor => {}
            Ok(_) => {
                return HdrReply::Failed(HdrImportError::Session(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "import HDR Texture",
                    "HDR计划的作者游标已变化，未重新绑定基线",
                )));
            }
            Err(error) => return HdrReply::Failed(HdrImportError::Session(error)),
        }
    }
    let max_output_blocks = request.options.limits.max_output_blocks;
    let source_identity = request.options.source.clone();
    let source_sha = db::BlobId::for_bytes(&request.bytes);
    let source_len = request.bytes.len() as u64;
    let job = match ProjectHdrTextureImport::begin(
        session.as_ref(),
        request.options,
        request.target,
        request.revision,
        context,
    )
    .await
    {
        Ok(job) => job,
        Err(error) => return HdrReply::Failed(error),
    };
    let command = match job.prepare(session.as_ref(), &request.bytes).await {
        Ok(command) => command,
        Err(HdrImportError::Cleanup { error, cleanup }) => {
            return HdrReply::Retained {
                job: Box::new(job),
                command: None,
                message: format!("{error}; HDR暂存清理失败：{cleanup}"),
                unknown_write: false,
                witness: None,
                author_cursor: request.author_cursor,
                #[cfg(feature = "memory-authoring-test")]
                author_query: None,
            };
        }
        Err(error) => return HdrReply::Failed(error),
    };
    let command_id = command.preview().command_id;
    #[cfg(feature = "memory-authoring-test")]
    let author_query = command.author_result_query(1024 * 1024);
    let witness = HdrWitness::from_preview(
        command.preview(),
        source_identity,
        source_sha,
        source_len,
        max_output_blocks,
    );
    #[cfg(feature = "memory-authoring-test")]
    if let Some(cursor) = request.author_cursor {
        return match session.accept_prepared_session_edit(command, cursor).await {
            Ok(accepted)
                if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                HdrReply::SessionCompleted(accepted)
            }
            Ok(rejected)
                if rejected.diagnostics.iter().any(|diagnostic| {
                    matches!(
                        diagnostic.code,
                        ProjectErrorCode::RecoveryRequired | ProjectErrorCode::FaultedSession
                    )
                }) =>
            {
                HdrReply::Retained {
                    job: Box::new(job),
                    command: Some(command_id),
                    message: "HDR会话接受结果需要恢复，保留原作者会话、命令与暂存；未取消或重试"
                        .into(),
                    unknown_write: true,
                    witness,
                    author_cursor: Some(cursor),
                    author_query,
                }
            }
            Ok(rejected) => match job.cancel(session.as_ref()).await {
                Ok(()) => HdrReply::SessionCompleted(rejected),
                Err(error) => HdrReply::Retained {
                    job: Box::new(job),
                    command: Some(command_id),
                    message: format!("HDR未被会话接受，暂存清理失败：{error}"),
                    unknown_write: false,
                    witness,
                    author_cursor: Some(cursor),
                    author_query,
                },
            },
            Err(error) => HdrReply::Retained {
                job: Box::new(job),
                command: Some(command_id),
                message: format!(
                    "HDR会话接受结果未知：{error}；保留原作者会话、命令与暂存，未取消或重试"
                ),
                unknown_write: true,
                witness,
                author_cursor: Some(cursor),
                author_query,
            },
        };
    }
    let result = session.apply_prepared(command).await;
    finish_hdr_apply(
        session,
        job,
        command_id,
        witness,
        result,
        #[cfg(feature = "memory-authoring-test")]
        author_query,
    )
    .await
}
pub(super) async fn finish_hdr_apply(
    session: &ProjectSessionHandle,
    job: ProjectHdrTextureImport,
    command_id: cell_project::ProjectCommandId,
    witness: Option<HdrWitness>,
    result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    #[cfg(feature = "memory-authoring-test")] author_query: Option<
        cell_project::ProjectCommandResultQuery,
    >,
) -> HdrReply {
    let author_cursor = {
        #[cfg(feature = "memory-authoring-test")]
        {
            author_query
                .as_ref()
                .and_then(|query| match &query.original {
                    cell_project::ProjectCommandResultBinding::Author { request } => {
                        Some(request.expected)
                    }
                    _ => None,
                })
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            None
        }
    };
    match result {
        Ok(applied)
            if matches!(
                applied.status,
                ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
            ) =>
        {
            HdrReply::Completed(applied)
        }
        Ok(rejected) if recovery::apply_requires_recovery(session.as_ref(), &rejected) => {
            HdrReply::Retained {
                job: Box::new(job),
                command: Some(command_id),
                message: format!(
                    "HDR结果需要恢复（{:?}），不能据此认定未发布；保留原暂存与确切输出见证",
                    rejected.status
                ),
                unknown_write: true,
                witness,
                author_cursor,
                #[cfg(feature = "memory-authoring-test")]
                author_query,
            }
        }
        Ok(rejected) => match job.cancel(session.as_ref()).await {
            Ok(()) => HdrReply::NotApplied(rejected),
            Err(error) => HdrReply::Retained {
                job: Box::new(job),
                command: Some(command_id),
                message: format!("HDR未发布（{:?}），暂存清理失败：{error}", rejected.status),
                unknown_write: false,
                witness,
                author_cursor,
                #[cfg(feature = "memory-authoring-test")]
                author_query,
            },
        },
        // Publication may already be durable. Keep the original owner and receipt identity;
        // neither cancellation nor replay is justified by a transport/provider error.
        Err(error) => HdrReply::Retained {
            job: Box::new(job),
            command: Some(command_id),
            message: format!(
                "HDR发布结果未知：{error}；保留命令{command_id}和暂存恢复证据，未取消或重试"
            ),
            unknown_write: true,
            witness,
            author_cursor,
            #[cfg(feature = "memory-authoring-test")]
            author_query,
        },
    }
}

// Receipt-controller tests use the real HDR codecs/import validators. The product
// Texture/ImportRecord adapters do not yet expose a Reference persistence profile;
// this read-only Full fixture grants no production HDR or material-edit capability.
