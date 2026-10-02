//! Definition-level declaration leases, independent of an optional canvas graph.
use super::*;
use blueprint_editor_frontend::author_members::DeclarationContext;
use cell_semantics::SemanticActionRequest;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeclarationLease {
    pub context: DeclarationContext,
    pub session_generation: u64,
    pub cursor: Option<cell_project::ProjectEditCursor>,
}
impl ProjectController {
    pub(crate) fn apply_declaration_request(
        &mut self,
        lease: DeclarationLease,
        request: SemanticActionRequest,
    ) -> ProjectControllerOutcome {
        let context = lease.context;
        let current = match self.behavior_author_source() {
            Ok(v) => v,
            Err(error) => return scene_port_outcome(error),
        };
        if let Err(error) = current.0.authorize_asset_views(
            context.project,
            &[context.asset],
            context.project_revision,
        ) {
            return scene_port_outcome(error);
        }
        let cursor = match current.0.author_cursor() {
            Ok(value) => value,
            Err(error) => return scene_port_outcome(error),
        };
        if current.1 != context.project_revision
            || current.2 != lease.session_generation
            || current.0.manifest().project_id != context.project
            || self.active_document().map(|v| v.0) != Some(context.asset)
            || cursor != lease.cursor
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "声明来源已过期，请重新读取",
            );
        }
        if !matches!(
            request.operation.as_str(),
            "behavior.function_create"
                | "behavior.task_create"
                | "behavior.interface_set"
                | "behavior.interface_delete"
                | "behavior.variable_create"
                | "behavior.variable_set"
                | "behavior.variable_delete"
                | "behavior.type_create"
                | "behavior.type_set"
                | "behavior.type_delete"
                | "behavior.local_create"
                | "behavior.local_set"
                | "behavior.local_delete"
        ) || !matches!(&request.target.identity,cell_semantics::SemanticIdentity::DocumentPath{document,..}if *document==context.asset.into_raw())
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "声明操作或目标身份无效",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "请等当前项目操作完成或检查写权限",
            );
        }
        let session = current.0;
        self.dispatch_task(
            move || async move {
                let result = async {
                    if session.author_cursor()? != lease.cursor {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "declaration prepare",
                            "作者游标已改变",
                        ));
                    }
                    let prepared = session
                        .prepare_command(
                            ProjectCommand::ApplySemanticAction {
                                asset: context.asset,
                                request,
                            },
                            "修改蓝图库声明".into(),
                            context.project_revision,
                        )
                        .await?;
                    if session.author_cursor()? != lease.cursor {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "declaration apply",
                            "声明准备期间作者游标已改变",
                        ));
                    }
                    session.apply_prepared(prepared).await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "修改蓝图库声明".into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在提交蓝图库声明…".into(),
        )
    }
}
